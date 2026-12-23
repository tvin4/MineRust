//! The scheduler ticks regions and applies the transfers they report
//! (ARCH-M4 §1, M4.3 A2/B).
//!
//! [`Scheduler::tick`] is the one place the tick meets the regions:
//!
//! * **inline** — no pool (`K = 0`) or at most one region: the scheduler
//!   thread ticks the region itself, exactly as M4.1/M4.2 did;
//! * **pooled** — `K >= 1` and more than one region: every region is moved
//!   to a worker ([`super::pool`]), the scheduler waits for all of them (the
//!   barrier is "collect as many results as were dispatched") and merges the
//!   outcomes in `region_id` order, never in completion order.
//!
//! After the barrier the scheduler applies every [`Transfer`] the regions
//! reported: the whole player moves by ownership from its source region to
//! its destination region and the `player_id → region_id` index is updated,
//! so the next tick routes the player to the new region.
//!
//! M4.3 ships the mechanism; `region_side = 0` (default) keeps the whole world
//! in [`SINGLE_REGION`], so the live server behaves as before.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use tracing::warn;

use crate::store::ChunkStore;

use super::grid::RegionGrid;
use super::messages::{PlayerId, PlayerJoin, ServerMessage};
use super::pool::{Job, Pool};
use super::region::{Kick, Player, Region, RegionId, TickOutcome};

/// First network id handed to a dropped item (Шаг 52c).
///
/// Player entity ids come from the connection counter that starts at `1`
/// ([`GameHandle::next_player_id`](super::GameHandle::next_player_id)) and is
/// shared by the whole server, so item ids start well above any plausible
/// number of connections. The two counters are separate because the player id
/// is drawn on the connection thread before the player reaches the scheduler;
/// unifying them would move the id draw into the game thread and is recorded
/// as debt (`docs/DECISIONS.md`). Ids are monotonic and never reused.
pub const ITEM_IDS_START: i32 = 1_000_000;

/// Seed of the dropped-item scatter/uuid stream (Шаг 52c). A fixed value keeps
/// runs reproducible; vanilla seeds it from the world seed, which is not
/// modelled (see [`super::rng::DropRng`]).
pub const DROP_RNG_SEED: u64 = 0x4D69_6E65_5275_7374;

/// Ticks between dropped-item motion updates (Шаг 54d): vanilla sends the
/// `set_entity_motion` + position pair once per second, i.e. every 20 ticks
/// (54d0b, proved by the `0.98²⁰` velocity ratio), plus one on landing.
pub const ITEM_UPDATE_INTERVAL: u32 = 20;

/// Full physics ticks between dropped-item merge checks (Шаг 56a): 10 physical
/// ticks, i.e. 40 game ticks for a resting item and 10 for a falling one (48c).
pub const MERGE_INTERVAL_TICKS: u32 = 10;

/// `Age` at which a dropped item despawns (Шаг 56b; 48c measured exactly 6000).
pub const ITEM_LIFETIME_TICKS: i32 = 6000;

/// Ticks in lava before a dropped item dies (Шаг 57a; 49c: the first lava tick
/// sets Health 1, the second removes it).
pub const LAVA_DEATH_TICKS: u32 = 2;

/// The `PickupDelay` "never pick up" sentinel (Шаг 69c).
///
/// Vanilla stores the delay as a short and skips its decrement when it is this
/// value, so such an item never becomes pickable and never merges
/// (`docs/audit/item-entities.md` §1).
pub const INFINITE_PICKUP_DELAY: i32 = 32767;

/// Sound played where an item dies in lava (49c `s49fluid`): `sound_id` 700,
/// source 8, volume 0.4. The pitch is one traced sample (`unverified`).
pub const LAVA_DEATH_SOUND_ID: i32 = 700;
pub const LAVA_DEATH_SOUND_SOURCE: i32 = 8;
pub const LAVA_DEATH_SOUND_VOLUME: f32 = 0.4;
pub const LAVA_DEATH_SOUND_PITCH: f32 = 2.2602763;

/// Ticks every region once per tick, inline or through the region pool, then
/// applies the transfers.
#[derive(Debug, Default)]
pub struct Scheduler {
    /// The regions, always sorted by id (binary-searchable, deterministic
    /// merge order).
    regions: Vec<Region>,
    /// `player_id → region_id`; authoritative for routing incoming messages
    /// and updated on every join, quit and transfer.
    owners: BTreeMap<PlayerId, RegionId>,
    pool: Option<Pool>,
    /// The chunk → region grid used to route joins and to detect transfers.
    grid: RegionGrid,
    /// Ready block snapshot used to derive swimming metadata.
    store: Option<std::sync::Arc<ChunkStore>>,
    /// Kelp blocks above a broken one, one per tick (Шаг 22).
    ///
    /// A break outside the tick loop (a queued action or a finished dig)
    /// queues the block directly above; [`Self::tick`] applies the entries
    /// whose tick arrived at its start, and each applied entry queues the next
    /// one, which is what makes the column fall one block per tick.
    pending_breaks: Vec<super::break_block::PendingBreak>,
    /// Number of the last **completed** tick. A break that arrives before
    /// tick `T` sees `T - 1` and queues the cascade for `T + 1`.
    current_tick: u64,
    /// Server-wide `global_index` of the last `player_chat` line (Шаг 25a).
    ///
    /// The S19 trace numbers every message of the run, not per sender, and the
    /// counter lives as long as the world.
    chat_index: i32,
    /// Last teleport id handed out by `/tp` (Шаг 25b). The join uses its own
    /// constant; later teleports count up so a late confirmation of an old
    /// teleport cannot match a new one.
    teleport_seq: i32,
    /// Tests measure the dispatch on a single region; production always
    /// ticks one region inline (the transfer costs more than it saves).
    #[cfg(test)]
    force_dispatch: bool,
    /// The shared world clock (Шаг 37b): `/time` reads and moves it, the game
    /// loop advances it. Set from `GameConfig` after construction.
    clock: std::sync::Arc<super::clock::WorldClock>,
    /// Network ids of dropped items (Шаг 52c). Handed out on the game thread in
    /// one deterministic order and never reused (Шаг 51b, `EntityIdAllocator`).
    /// Seeded above the connection id space ([`ITEM_IDS_START`]) so an item
    /// never shares an id with a player.
    entity_ids: super::entity_ids::EntityIdAllocator,
    /// Scatter/uuid stream of dropped items (Шаг 52c).
    drop_rng: super::rng::DropRng,
    /// Item stack sizes for pickup (Шаг 55a), from the items report; 64 for an
    /// unknown item.
    items: Option<std::sync::Arc<data::ItemInfo>>,
    /// Static registries (Шаг 58): item id → name, so a held tool can be
    /// classified. Set from `GameConfig` after construction.
    registries: Option<std::sync::Arc<data::RegistryIds>>,
    /// The `keep_inventory` rule (Шаг 59): with it a death keeps the inventory
    /// and spawns no dropped items. Default `false` (the s33/s59fall rule).
    keep_inventory: bool,
    /// Hashed world seed the respawn packet reports (Шаг 60c).
    hashed_seed: i64,
    /// `/tick freeze` (Шаг 61d): the world does not advance while set.
    frozen: bool,
    /// Ticks left to run while frozen (`/tick step N`).
    step_budget: u32,
    /// Which tool a block wants (Шаг 63a), from the block tags report.
    block_tools: Option<std::sync::Arc<data::BlockTools>>,
    /// `random_tick_speed` of the random-tick pilot (Шаг 66f): attempts per
    /// ticking chunk section per tick; `0` (the default) disables the pass.
    random_tick_speed: i32,
    /// The scheduled-tick queue (Шаг 77b): the game thread owns it, no lock.
    scheduled: super::scheduled::ScheduledTicks,
    /// Simulation distance in chunks: the radius of the chunks that tick.
    /// The random-tick pass visits the chunks this close to a player, the
    /// same set vanilla calls the block-ticking chunks.
    simulation_distance: i32,
}

impl Scheduler {
    /// A scheduler over the given regions, ticking inline (M4.1 behaviour).
    pub fn new(regions: Vec<Region>) -> Self {
        Self::with_grid(regions, RegionGrid::single(), 0)
    }

    /// A scheduler with `workers` region threads; `0` means no pool at all.
    ///
    /// A pool that cannot start is logged and skipped: the tick stays
    /// correct, only slower, which is the M4.2 behaviour.
    pub fn with_workers(regions: Vec<Region>, workers: usize) -> Self {
        Self::with_grid(regions, RegionGrid::single(), workers)
    }

    /// A scheduler with the given chunk → region grid and `workers` threads.
    ///
    /// The regions are sorted by id and the `player_id → region_id` index is
    /// rebuilt from them, so a scheduler built over hand-made regions (tests)
    /// routes like one grown from joins.
    pub fn with_grid(mut regions: Vec<Region>, grid: RegionGrid, workers: usize) -> Self {
        regions.sort_by_key(Region::id);
        let mut owners = BTreeMap::new();
        for region in &regions {
            for id in region.player_ids() {
                owners.insert(id, region.id());
            }
        }
        let pool = if workers == 0 {
            None
        } else {
            match Pool::new(workers) {
                Ok(pool) => Some(pool),
                Err(err) => {
                    warn!(%err, workers, "could not start the region pool; ticking inline");
                    None
                }
            }
        };
        Self {
            regions,
            owners,
            pool,
            grid,
            store: None,
            pending_breaks: Vec::new(),
            current_tick: 0,
            chat_index: 0,
            teleport_seq: 0,
            #[cfg(test)]
            force_dispatch: false,
            clock: std::sync::Arc::new(super::clock::WorldClock::new(true)),
            entity_ids: super::entity_ids::EntityIdAllocator::new(ITEM_IDS_START),
            drop_rng: super::rng::DropRng::new(DROP_RNG_SEED),
            items: None,
            registries: None,
            keep_inventory: false,
            hashed_seed: 0,
            frozen: false,
            step_budget: 0,
            block_tools: None,
            random_tick_speed: 0,
            scheduled: super::scheduled::ScheduledTicks::new(),
            simulation_distance: 10,
        }
    }

    /// Installs the shared world clock (Шаг 37b); the game loop calls this
    /// once after construction.
    pub(crate) fn set_clock(&mut self, clock: std::sync::Arc<super::clock::WorldClock>) {
        self.clock = clock;
    }

    /// The shared world clock.
    pub(crate) fn clock(&self) -> &super::clock::WorldClock {
        &self.clock
    }

    /// Number of the last completed tick (see [`Self::tick`]).
    pub(crate) fn current_tick(&self) -> u64 {
        self.current_tick
    }

    /// Takes the next server-wide `player_chat` index (Шаг 25a).
    ///
    /// The S19 trace starts at `0` and counts every message of the world, so
    /// the value is returned before it is raised.
    pub(crate) fn next_chat_index(&mut self) -> i32 {
        let index = self.chat_index;
        self.chat_index = self.chat_index.saturating_add(1);
        index
    }

    /// Queues a kelp block above a broken one for its tick.
    pub(crate) fn push_pending_break(&mut self, pending: super::break_block::PendingBreak) {
        self.pending_breaks.push(pending);
    }

    /// Removes and returns the queued breaks due at `tick`, in insertion order.
    pub(crate) fn take_due_pending_breaks(
        &mut self,
        tick: u64,
    ) -> Vec<super::break_block::PendingBreak> {
        let mut due = Vec::new();
        let mut keep = Vec::with_capacity(self.pending_breaks.len());
        for pending in self.pending_breaks.drain(..) {
            if pending.due <= tick {
                due.push(pending);
            } else {
                keep.push(pending);
            }
        }
        self.pending_breaks = keep;
        due
    }

    /// The regions, in id order.
    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    /// The regions, mutable, in id order.
    ///
    /// The per-tick mining pass (Шаг 16a.3) walks the regions with exclusive
    /// access: no lock, each region stays owned by the game thread.
    pub fn regions_mut(&mut self) -> &mut [Region] {
        &mut self.regions
    }

    /// Looks a region up by id.
    pub fn region(&self, id: RegionId) -> Option<&Region> {
        self.regions.iter().find(|region| region.id() == id)
    }

    /// Looks a region up by id, mutably.
    pub fn region_mut(&mut self, id: RegionId) -> Option<&mut Region> {
        self.regions.iter_mut().find(|region| region.id() == id)
    }

    /// The region that owns a player, from the `player_id → region_id` index.
    pub fn region_of(&self, id: PlayerId) -> Option<RegionId> {
        if let Some(&region) = self.owners.get(&id) {
            return Some(region);
        }
        // Defensive fallback for a scheduler that was grown outside the
        // index (none today): scan the regions rather than lose the player.
        self.regions
            .iter()
            .find(|region| region.contains(id))
            .map(Region::id)
    }

    /// The chunk → region grid of this scheduler.
    pub fn grid(&self) -> RegionGrid {
        self.grid
    }

    /// Looks a player up by id through the `player_id → region_id` index
    /// (persistence, diagnostics).
    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        let region_id = self.region_of(id)?;
        self.region(region_id)?.get(id)
    }

    /// Looks a player up, mutable (Шаг 24a: inventory writes and the selected
    /// hotbar slot). The game thread still owns the region exclusively, so this
    /// is the same single-owner access as the immutable lookup.
    pub fn player_mut(&mut self, id: PlayerId) -> Option<&mut Player> {
        let region_id = self.region_of(id)?;
        self.region_mut(region_id)?.get_mut(id)
    }

    /// Hands out the next dropped-item network id (Шаг 52c).
    pub(crate) fn allocate_entity_id(&mut self) -> i32 {
        self.entity_ids.allocate()
    }

    /// The dropped-item scatter/uuid stream (Шаг 52c).
    pub(crate) fn drop_rng(&mut self) -> &mut super::rng::DropRng {
        &mut self.drop_rng
    }

    /// Adds an item to the region that owns its chunk (Шаг 52c) and returns
    /// that region's id. The region comes from the same grid that routes
    /// joins, so an item lands where a player standing there would.
    pub(crate) fn insert_item(&mut self, item: super::item_entity::ItemEntity) -> RegionId {
        let region_id = self
            .grid
            .region_of_block(item.pos[0].floor() as i32, item.pos[2].floor() as i32);
        self.region_or_create(region_id).insert_item(item);
        region_id
    }

    /// Every online player across all regions, in region then id order
    /// (autosave, diagnostics).
    pub fn players(&self) -> impl Iterator<Item = &Player> {
        self.regions.iter().flat_map(Region::players)
    }

    /// Attaches the ready chunk snapshot used by the swimming state pass.
    pub fn set_store(&mut self, store: Option<std::sync::Arc<ChunkStore>>) {
        self.store = store;
    }

    /// Registers a joining player in the region of its spawn chunk and returns
    /// that region id.
    pub fn insert_player(&mut self, join: PlayerJoin) -> RegionId {
        let id = join.id;
        let region_id = self.grid.region_of_block(join.spawn.x, join.spawn.z);
        if self.region_or_create(region_id).insert(join).is_some() {
            // The replaced player kept the same id, so the index entry below
            // is still correct for the new one.
            warn!(player = id, "a join reused an id that was still online");
        }
        self.owners.insert(id, region_id);
        region_id
    }

    /// Registers an already built player in the region of its spawn chunk
    /// (Шаг 24a: the join restores the saved hotbar before registration).
    pub fn insert_built(&mut self, player: Player) -> RegionId {
        let id = player.id();
        let spawn = player.spawn();
        let region_id = self.grid.region_of_block(spawn.x, spawn.z);
        if self.region_or_create(region_id).put(player).is_some() {
            warn!(player = id, "a join reused an id that was still online");
        }
        self.owners.insert(id, region_id);
        region_id
    }

    /// The next teleport id for `/tp` (Шаг 25b).
    ///
    /// The counter starts above the join teleport
    /// ([`crate::connection::play::JOIN_TELEPORT_ID`] is private to the
    /// connection, so only "not 1" matters here) and grows per command.
    pub fn next_teleport_id(&mut self) -> i32 {
        self.teleport_seq = self.teleport_seq.saturating_add(1);
        self.teleport_seq + 1
    }

    /// Marks a player's entry teleport as confirmed; returns its region.
    pub fn confirm_teleport(&mut self, id: PlayerId) -> Option<RegionId> {
        let region_id = self.region_of(id)?;
        match self
            .region_mut(region_id)
            .and_then(|region| region.get_mut(id))
        {
            Some(player) => {
                player.confirm_teleport();
                Some(region_id)
            }
            None => None,
        }
    }

    /// Removes a player from its owner region and the index; returns the
    /// region that owned it.
    pub fn remove_player(&mut self, id: PlayerId) -> Option<RegionId> {
        let region_id = self.region_of(id)?;
        let removed = self
            .region_mut(region_id)
            .and_then(|region| region.remove(id));
        if removed.is_some() {
            self.owners.remove(&id);
            Some(region_id)
        } else {
            None
        }
    }

    /// Sends a message to a player's current owner region, never blocking the
    /// tick (M4.4 B).
    ///
    /// The owner comes from the `player_id → region_id` index **after** the
    /// transfers of this tick, so a player that crossed a boundary receives
    /// the message in the region that owns it from now on. Delivery is the
    /// same `try_send` policy as every other tick → connection message: when
    /// the queue is full the player is kicked ([`Region::deliver`]).
    pub fn deliver(&mut self, id: PlayerId, message: ServerMessage) -> Option<Kick> {
        let region_id = self.region_of(id)?;
        self.region_mut(region_id)?.deliver(id, message)
    }

    /// Total number of players across all regions (log/diagnostics only).
    pub fn player_count(&self) -> usize {
        self.regions.iter().map(Region::player_count).sum()
    }

    /// Number of pool workers, `0` without a pool (diagnostics/tests).
    pub fn worker_count(&self) -> usize {
        self.pool.as_ref().map_or(0, Pool::workers)
    }

    /// Ticks every region once, applies the boundary crossings the tick
    /// reported and computes this tick's entity-visibility events.
    ///
    /// [`Self::tick_core`] plus [`Self::refresh_entities`]; the split exists so
    /// the Шаг 3.5 benchmark can time the visibility pass apart from the rest
    /// of the tick.
    pub fn tick(&mut self, tick: u64, now: Instant) -> TickOutcome {
        // `/tick freeze` (Шаг 61d): with no step budget the world stands still
        // — no region ticks, no physics, no visibility. Commands still arrive
        // because the game loop applies them before this call.
        if self.frozen {
            if self.step_budget == 0 {
                return TickOutcome::default();
            }
            self.step_budget -= 1;
        }
        // The delayed kelp cascade is minecraft world state: it runs before the
        // regions so a block that breaks now is the one the tick broadcasts.
        super::break_block::tick_pending(self, tick);
        let mut outcome = self.tick_core(tick, now);
        // Шаг 66f: the random-tick pilot runs after the region ticks, so a
        // block it changes this tick is what the visibility pass broadcasts.
        self.random_ticks(tick);
        // Шаг 77b: drain the scheduled ticks due at this tick. No mechanic
        // consumes them yet (fluids/growth/pistons land next); the drain keeps
        // the queue's contract and the order deterministic.
        let due = self.scheduled.take_due(tick);
        if !due.is_empty() {
            tracing::debug!(count = due.len(), "scheduled ticks are due");
        }
        // M4.5 Шаг 3: the visibility pass sees the final owner and positions,
        // so a player that crossed a boundary this tick is already in its new
        // region. Entity streaming is transport state: it never touches the
        // replay journal.
        self.update_swimming();
        self.apply_fall_damage();
        self.apply_environment_damage();
        self.step_items();
        self.damage_items();
        self.maintain_items();
        self.pickup_items();
        outcome.entities = self.refresh_entities();
        self.current_tick = tick;
        outcome
    }

    /// Recomputes the swimming bit and the headroom-forced pose from the current
    /// immutable chunk snapshot.
    ///
    /// Шаг 14e: the swim bit follows the rule derived from the S10 vanilla trace
    /// (`docs/SWIMMING.md` §4) — a swimming player stays swimming while
    /// sprinting with the feet in water, and a player starts only once the eyes
    /// are under water. Two changes from the Шаг 14d pass: the feet check reads
    /// the *fluid surface* of the feet block (`ChunkStore::feet_in_water`) so a
    /// waterlogged block the player stands on top of no longer counts, and the
    /// sprint requirement is now the confirmed rule rather than the temporary
    /// 14e gate. The eye start gate is the hysteresis shape the S10 trace
    /// cannot separate from the simple rule; the owner's live check of
    /// 2026-11-16 selected it (the simple rule restarted the swim animation in
    /// shallow/surface water).
    ///
    /// Шаг 15 п.5: the same pass reads the free headroom above the feet
    /// (`ChunkStore::free_headroom`). A player that no longer fits standing is
    /// forced to crouch, one that does not fit crouching either is forced to
    /// crawl — the poses the vanilla S11 run showed for a full block and a top
    /// slab at the head cell. The pose and flags follow from both bits in the
    /// visibility pass (`entities::pose_and_flags`).
    fn update_swimming(&mut self) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        for region in &mut self.regions {
            let ids: Vec<_> = region.player_ids().collect();
            for id in ids {
                if let Some(player) = region.get_mut(id) {
                    // The feet block is `floor(y)`: the block the player's
                    // bounding box starts in, so a swimmer on the bottom of a
                    // pond samples water, not the floor below (the bug the 14d
                    // live run hit with `y - 0.1`). The fractional part against
                    // the fluid surface decides whether the feet are inside.
                    let position = player.position();
                    let feet_in_water = store.feet_in_water(
                        position.x.floor() as i32,
                        position.y,
                        position.z.floor() as i32,
                    );
                    // Vanilla-shaped entry/exit asymmetry (Шаг 15, live
                    // 2026-11-16): enter only with the eyes under water, stay
                    // while the feet are.
                    let was_swimming = player.swimming();
                    let swimming = if was_swimming {
                        super::entities::is_swimming(feet_in_water, player.sprint())
                    } else {
                        let eyes_in_water = store.point_in_water(
                            position.x.floor() as i32,
                            position.y + super::entities::STANDING_EYE_HEIGHT,
                            position.z.floor() as i32,
                        );
                        super::entities::starts_swimming(eyes_in_water, player.sprint())
                    };
                    player.set_swimming(swimming);
                    let headroom = store.free_headroom(position.x, position.y, position.z);
                    player.set_forced(super::entities::Forced::from_headroom(headroom));
                }
            }
        }
    }

    /// Runs one random-tick pass over the chunks that tick around players
    /// (Шаг 66f).
    ///
    /// The chunk list is a sorted set, so the pass is deterministic; the
    /// per-chunk position stream is counter-based, so the result does not
    /// depend on the order the chunks are visited in. Every block change
    /// goes out as a `block_update` to all players, like a break does.
    fn random_ticks(&mut self, tick: u64) {
        if self.random_tick_speed <= 0 {
            return;
        }
        let Some(store) = self.store.clone() else {
            return;
        };
        let mut changes = Vec::new();
        for (chunk_x, chunk_z) in self.ticking_chunks(&store) {
            super::random_tick::tick_chunk(
                &store,
                chunk_x,
                chunk_z,
                self.hashed_seed,
                tick,
                self.random_tick_speed,
                &mut changes,
            );
        }
        if changes.is_empty() {
            return;
        }
        let ids: Vec<PlayerId> = self.regions.iter().flat_map(Region::player_ids).collect();
        for (position, state) in changes {
            for id in &ids {
                let _ = self.deliver(*id, ServerMessage::BlockUpdate { position, state });
            }
        }
    }

    /// The chunks close enough to a player to tick, sorted by `(x, z)`.
    ///
    /// The radius is the simulation distance, the same set the vanilla rule
    /// calls its block-ticking chunks; a chunk that is not in the store
    /// (outside the loaded world) is skipped.
    fn ticking_chunks(&self, store: &ChunkStore) -> Vec<(i32, i32)> {
        let radius = self.simulation_distance;
        let mut chunks = BTreeSet::new();
        for region in &self.regions {
            for id in region.player_ids() {
                let Some(player) = region.get(id) else {
                    continue;
                };
                let position = player.position();
                let center_x = (position.x.floor() as i32) >> 4;
                let center_z = (position.z.floor() as i32) >> 4;
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        let (chunk_x, chunk_z) = (center_x + dx, center_z + dz);
                        if store.position(chunk_x, chunk_z).is_some() {
                            chunks.insert((chunk_x, chunk_z));
                        }
                    }
                }
            }
        }
        chunks.into_iter().collect()
    }

    /// Steps every dropped item's physics once (Шаг 54a–54c).
    ///
    /// Runs after the region ticks and before the visibility pass, so the
    /// packets of this tick carry the already-stepped position and velocity.
    /// The store is the world; without it items stay where they were spawned.
    /// A resting item's `step` is cheap (its phase ticks still run, but the
    /// collision scan is skipped under the stop threshold).
    fn step_items(&mut self) {
        let Some(store) = self.store.clone() else {
            return;
        };
        for region in &mut self.regions {
            let ids: Vec<i32> = region.items().map(|item| item.id).collect();
            for id in ids {
                let Some(item) = region.item_mut(id) else {
                    continue;
                };
                let body = super::item_physics::Body {
                    id: item.id,
                    pos: item.pos,
                    motion: item.velocity,
                    on_ground: item.on_ground,
                    age: item.age,
                };
                let was_on_ground = item.on_ground;
                let stepped = super::item_physics::step(store.as_ref(), &body);
                item.pos = stepped.pos;
                item.velocity = stepped.motion;
                item.on_ground = stepped.on_ground;
                item.age = item.age.saturating_add(1);
                // Vanilla sends the motion + position pair once per 20 ticks and
                // on landing (54d0b); the visibility pass turns the flag into
                // the packets and resets the baseline.
                item.ticks_since_update = item.ticks_since_update.saturating_add(1);
                let landed = stepped.on_ground && !was_on_ground;
                if item.ticks_since_update >= ITEM_UPDATE_INTERVAL || landed {
                    item.ticks_since_update = 0;
                    item.update_due = true;
                }
                // The merge check counts only full physics ticks (Шаг 56a): a
                // resting item reaches 10 after 40 game ticks, a falling one
                // after 10.
                if stepped.active {
                    item.merge_ticks = item.merge_ticks.saturating_add(1);
                    if item.merge_ticks >= MERGE_INTERVAL_TICKS {
                        item.merge_ticks = 0;
                        item.merge_due = true;
                    }
                }
            }
        }
    }

    /// Attaches the item stats report item pickup reads for stack sizes
    /// (Шаг 55a); without it every item is treated as a 64-stack.
    pub(crate) fn set_items(&mut self, items: Option<std::sync::Arc<data::ItemInfo>>) {
        self.items = items;
    }

    /// Attaches the static registries so a held item id can be named (Шаг 58).
    pub(crate) fn set_registries(&mut self, registries: Option<std::sync::Arc<data::RegistryIds>>) {
        self.registries = registries;
    }

    /// Sets the `keep_inventory` rule (Шаг 59).
    pub(crate) fn set_keep_inventory(&mut self, keep_inventory: bool) {
        self.keep_inventory = keep_inventory;
    }

    /// Sets the hashed world seed the respawn packet reports (Шаг 60c).
    pub(crate) fn set_hashed_seed(&mut self, hashed_seed: i64) {
        self.hashed_seed = hashed_seed;
    }

    /// Attaches the block tags report (Шаг 63a): which tool a block wants.
    pub(crate) fn set_block_tools(
        &mut self,
        block_tools: Option<std::sync::Arc<data::BlockTools>>,
    ) {
        self.block_tools = block_tools;
    }

    /// Schedules a tick of `kind` at `position` for `due` (Шаг 77b). The
    /// mechanics that use it (fluids, growth, piston/redstone) land in the
    /// following steps; the queue itself is deterministic and tested.
    pub fn schedule_tick(
        &mut self,
        due: u64,
        position: protocol::Position,
        kind: super::scheduled::TickKind,
    ) {
        self.scheduled.schedule(due, position, kind);
    }

    /// How many scheduled ticks are pending (metrics and tests).
    pub fn scheduled_len(&self) -> usize {
        self.scheduled.len()
    }

    /// Sets the random-tick pilot parameters (Шаг 66f): the rule value and
    /// the chunk radius that ticks around every player.
    pub(crate) fn set_random_ticks(&mut self, speed: i32, simulation_distance: i32) {
        self.random_tick_speed = speed;
        self.simulation_distance = simulation_distance.max(0);
    }

    /// Whether the world is frozen by `/tick freeze` (Шаг 61d).
    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    /// The live chunk store, for the dev commands that read or edit blocks
    /// (Шаг 76c: `/snapshot`, `/setblock`, `/fill`).
    pub(crate) fn chunk_store(&self) -> Option<&std::sync::Arc<ChunkStore>> {
        self.store.as_ref()
    }

    /// The item/block registry ids, for a `/snapshot` block-entity name.
    pub(crate) fn registries(&self) -> Option<&std::sync::Arc<data::RegistryIds>> {
        self.registries.as_ref()
    }

    /// The block tags report (Шаг 77c: the shape rules ask for fences/gates).
    pub(crate) fn block_tools(&self) -> Option<&std::sync::Arc<data::BlockTools>> {
        self.block_tools.as_ref()
    }

    /// Whether the next tick is paused (frozen with no step budget left).
    /// The game loop reads this **before** [`Self::tick`] to skip the world
    /// clock and the mining timer on the same ticks.
    pub fn tick_paused(&self) -> bool {
        self.frozen && self.step_budget == 0
    }

    /// Freezes or unfreezes the world (`/tick freeze|unfreeze`); freezing
    /// cancels a pending step (Шаг 61d).
    pub(crate) fn set_frozen(&mut self, frozen: bool) {
        self.frozen = frozen;
        self.step_budget = 0;
    }

    /// Runs exactly `ticks` more ticks while frozen (`/tick step N`), then
    /// freezes again (Шаг 61d).
    pub(crate) fn step_ticks(&mut self, ticks: u32) {
        self.frozen = true;
        self.step_budget = ticks;
    }

    /// Ticks still queued by `/tick step` (`/tick query`).
    pub fn step_budget(&self) -> u32 {
        self.step_budget
    }

    /// The numeric item id of a namespaced item name (Шаг 58c `/give`).
    pub(crate) fn item_id(&self, name: &str) -> Option<i32> {
        self.registries.as_deref()?.entry_id("minecraft:item", name)
    }

    /// The max stack size of an item (Шаг 58c `/give`); 64 when unknown.
    pub(crate) fn item_max_stack(&self, item: i32) -> i32 {
        self.items.as_ref().map_or(64, |info| info.max_stack(item))
    }

    /// The identifier of the item a player holds (`minecraft:diamond_pickaxe`).
    fn held_item_name(&self, player: PlayerId) -> Option<String> {
        let registries = self.registries.as_deref()?;
        let held = self.player(player)?.inventory().held();
        if held.is_empty() {
            return None;
        }
        registries
            .entry_name("minecraft:item", held.item)
            .map(str::to_owned)
    }

    /// The mining contribution of the player's held item on `block_name`: the
    /// tier speed and whether the item is the kind the block wants (Шаг 58b).
    pub(crate) fn held_mining(&self, player: PlayerId, block_name: &str) -> super::tools::Mining {
        let (required, min_tier) = match self.block_tools.as_deref() {
            Some(tools) => (tools.tool(block_name), tools.min_tier(block_name)),
            None => (None, None),
        };
        super::tools::mining(self.held_item_name(player).as_deref(), required, min_tier)
    }

    /// Wears the held tool by one use and returns the `container_set_slot` the
    /// digger must receive (Шаг 58b), or `None` for a non-damageable/empty
    /// hand. A tool whose damage reaches its max breaks: the slot is emptied.
    ///
    /// SOURCE: the s32 trace (step 40b): each break raises `minecraft:damage` by
    /// one (`57 → 58`) and a break that reaches the max leaves the slot empty.
    pub(crate) fn wear_held_tool(&mut self, player: PlayerId) -> Option<ServerMessage> {
        let items = self.items.clone()?;
        let held = self.player(player)?.inventory().held().clone();
        if held.is_empty() {
            return None;
        }
        let max = items.max_damage(held.item);
        let current = super::inventory::stack_damage(&held).unwrap_or(0);
        let (damage, breaks) = super::tools::wear(current, max)?;
        let slot =
            super::inventory::HOTBAR_START + self.player(player)?.inventory().selected() as i16;
        let new_stack = if breaks {
            protocol::ItemStack::empty()
        } else {
            super::inventory::stack_with_damage(&held, damage)
        };
        let state_id = self
            .player_mut(player)?
            .inventory_mut()
            .set_slot_state(slot, new_stack.clone())?;
        Some(ServerMessage::ContainerSetSlot {
            state_id,
            slot,
            item: new_stack,
        })
    }

    /// Fall damage pass (Шаг 59b): consumes the distance banked on each
    /// landing and applies `ceil(distance - 3)` to the player.
    ///
    /// SOURCE: the s59fall trace (falls from full health): heights
    /// 4/5/6/7/8/10/13/20 gave damage 1/2/3/4/5/7/10/17, i.e. `h - 3`.
    fn apply_fall_damage(&mut self) {
        let mut hits: Vec<(PlayerId, f32)> = Vec::new();
        for region in &mut self.regions {
            let ids: Vec<PlayerId> = region.player_ids().collect();
            for id in ids {
                let Some(fall) = region.get_mut(id).and_then(Player::take_fall_damage) else {
                    continue;
                };
                let damage = (fall - 3.0).ceil();
                if damage > 0.0 {
                    hits.push((id, damage));
                }
            }
        }
        for (id, damage) in hits {
            self.damage_player(id, damage);
        }
    }

    /// Environment damage on a 10-tick cadence (Шаг 64b): lava (4), fire (1),
    /// void (4 below the world). Lava also sets the 15 s fire timer.
    ///
    /// SOURCE: the s64dmg trace — lava 12→8→4→0 and void 20→16→12→…→0 are 4
    /// damage per 0.5 s, fire drops ≈1 per 0.5 s; death keys
    /// `death.attack.lava` / `death.attack.inFire` / `death.attack.outOfWorld`.
    fn apply_environment_damage(&mut self) {
        const MIN_Y: i32 = -64;
        let Some(store) = self.store.clone() else {
            return;
        };
        let mut hits: Vec<(PlayerId, f32, &'static str)> = Vec::new();
        for region in &mut self.regions {
            let ids: Vec<PlayerId> = region.player_ids().collect();
            for id in ids {
                let Some(player) = region.get_mut(id) else {
                    continue;
                };
                if player.is_dead() {
                    continue;
                }
                let position = player.position();
                let (x, z) = (position.x.floor() as i32, position.z.floor() as i32);
                let feet_y = position.y.floor() as i32;
                let head_y = (position.y + 1.62).floor() as i32;
                let in_lava = store.is_lava_at(x, feet_y, z) || store.is_lava_at(x, head_y, z);
                let in_fire = is_named(&store, x, feet_y, z, "minecraft:fire");
                let in_cactus = touches_cactus(&store, position);
                if in_lava {
                    player.set_fire_ticks(300);
                } else if player.fire_ticks() > 0 {
                    player.set_fire_ticks(player.fire_ticks() - 1);
                }
                let burning = in_fire || player.fire_ticks() > 0;
                let due = player.hazard_due();
                if !due {
                    continue;
                }
                if in_lava {
                    hits.push((id, 4.0, "death.attack.lava"));
                } else if burning {
                    hits.push((id, 1.0, "death.attack.inFire"));
                } else if in_cactus {
                    // Contact damage; the captured series (~1 per 0.4 s) does not
                    // name a death key, so `death.attack.cactus` is `unverified`.
                    hits.push((id, 1.0, "death.attack.cactus"));
                } else if position.y < f64::from(MIN_Y) {
                    hits.push((id, 4.0, "death.attack.outOfWorld"));
                }
            }
        }
        for (id, damage, key) in hits {
            self.damage_player_with(id, damage, key);
        }
    }

    /// Applies `amount` survival damage to a player (Шаг 59b/c): lowers the
    /// health, sends `set_health` to that player and starts the death at zero.
    ///
    /// Creative (`1`) and spectator (`3`) players take no damage — the s33
    /// trace only covers survival.
    pub(crate) fn damage_player(&mut self, id: PlayerId, amount: f32) {
        self.damage_player_with(id, amount, "death.attack.generic");
    }

    /// Like [`Self::damage_player`] but names the death message key (Шаг 64b:
    /// `death.attack.lava`, `death.attack.inFire`, `death.attack.outOfWorld`).
    pub(crate) fn damage_player_with(&mut self, id: PlayerId, amount: f32, key: &str) {
        let Some(region_id) = self.region_of(id) else {
            return;
        };
        let (health, food, saturation) = {
            let Some(player) = self
                .region_mut(region_id)
                .and_then(|region| region.get_mut(id))
            else {
                return;
            };
            if player.is_dead() || matches!(player.game_mode(), 1 | 3) {
                return;
            }
            let health = (player.health() - amount).max(0.0);
            player.set_health(health);
            (health, player.food(), player.saturation())
        };
        let _ = self.deliver(
            id,
            ServerMessage::SetHealth(protocol::SetHealth {
                health,
                food,
                saturation,
            }),
        );
        if health <= 0.0 {
            self.die(id, region_id, key);
        }
    }

    /// The death effects (Шаг 59c): the death animation to the player and the
    /// same-region observers, then the inventory drop when `keep_inventory` is
    /// off. The dead flag itself is set by [`Player::set_health`].
    fn die(&mut self, id: PlayerId, region_id: RegionId, key: &str) {
        let keep_inventory = self.keep_inventory;
        let (position, drops, name, uuid) = {
            let Some(player) = self
                .region_mut(region_id)
                .and_then(|region| region.get_mut(id))
            else {
                return;
            };
            let position = player.position();
            let name = player.name().to_owned();
            let uuid = player.uuid();
            player.set_death_position(protocol::Position {
                x: position.x.floor() as i32,
                y: position.y.floor() as i32,
                z: position.z.floor() as i32,
            });
            let drops: Vec<protocol::ItemStack> = if keep_inventory {
                Vec::new()
            } else {
                let drops = player
                    .inventory()
                    .slots()
                    .iter()
                    .filter(|stack| !stack.is_empty())
                    .cloned()
                    .collect();
                let slots = player.inventory().slots().len() as i16;
                for slot in 0..slots {
                    player
                        .inventory_mut()
                        .set_creative(slot, protocol::ItemStack::empty());
                }
                drops
            };
            (position, drops, name, uuid)
        };

        // The death line first, as the trace orders it (s33: `system_chat`
        // then `entity_event` 3). SOURCE: 59a, the recorded
        // `death.attack.generic` component.
        let death_line = protocol::SystemChat::death(&name, uuid, key);
        let recipients: Vec<PlayerId> = self.players().map(|player| player.id()).collect();
        for recipient in recipients {
            let _ = self.deliver(recipient, ServerMessage::SystemChat(death_line.clone()));
        }

        let event = protocol::EntityEvent {
            entity_id: id,
            event: protocol::EntityEvent::EVENT_DEATH,
        };
        let _ = self.deliver(id, ServerMessage::EntityEvent(event));
        let observers: Vec<PlayerId> = self
            .region(region_id)
            .map(|region| region.player_ids().filter(|other| *other != id).collect())
            .unwrap_or_default();
        for other in observers {
            let _ = self.deliver(other, ServerMessage::EntityEvent(event));
        }
        for stack in drops {
            self.spawn_death_drop(stack, position);
        }
    }

    /// Spawns one inventory stack at the death position (Шаг 59c): the s33
    /// death drops carry `PickupDelay 40` and `Motion ≈ (±0.1, 0.2, ±0.1)`.
    fn spawn_death_drop(&mut self, stack: protocol::ItemStack, position: super::region::PlayerPos) {
        let id = self.allocate_entity_id();
        let (px, pz) = {
            let rng = self.drop_rng();
            (rng.signed() * 0.25, rng.signed() * 0.25)
        };
        let (vx, vz) = {
            let rng = self.drop_rng();
            (rng.signed() * 0.1, rng.signed() * 0.1)
        };
        let uuid = self.drop_rng().fill_uuid();
        let pos = [position.x + px, position.y + 0.2, position.z + pz];
        let item = super::item_entity::ItemEntity {
            id,
            uuid,
            stack,
            pos,
            velocity: [vx, 0.2, vz],
            age: 0,
            pickup_delay: 40,
            on_ground: false,
            ticks_since_update: 0,
            last_update_pos: pos,
            update_due: false,
            merge_ticks: 0,
            merge_due: false,
            lava_ticks: 0,
        };
        self.insert_item(item);
    }

    /// Respawns a dead player (Шаг 59c): resets the vitals, moves to the world
    /// spawn and sends the trace's respawn sequence — `respawn`,
    /// `player_position`, `game_event` 13, `entity_event` 24,
    /// `container_set_content` and `set_health`.
    ///
    /// SOURCE: the s33/s59fall respawn (serverbound `client_command 0`):
    /// `respawn` → `player_position` → … → `game_event 13` → `entity_event 24`
    /// → `container_set_content` → `set_health` (health 20, food 20, sat 5).
    pub(crate) fn respawn(&mut self, id: PlayerId) {
        let Some(region_id) = self.region_of(id) else {
            return;
        };
        let (spawn, game_mode, death, state_id, items) = {
            let Some(player) = self
                .region_mut(region_id)
                .and_then(|region| region.get_mut(id))
            else {
                return;
            };
            if !player.is_dead() {
                return;
            }
            let spawn = player.spawn();
            let game_mode = player.game_mode();
            let death = player.death_position();
            player.set_health(20.0);
            player.set_food(20);
            player.set_saturation(5.0);
            player.set_dead(false);
            player.reset_fall();
            player.reset_hazards();
            player.teleport(
                f64::from(spawn.x) + 0.5,
                f64::from(spawn.y),
                f64::from(spawn.z) + 0.5,
            );
            let state_id = player.inventory().state_id();
            let items = player.inventory().slots().to_vec();
            (spawn, game_mode, death, state_id, items)
        };

        let respawn = protocol::Respawn {
            dimension_type: 0,
            dimension: "minecraft:overworld".to_owned(),
            // The hashed seed `LoginPlay` carries (Шаг 60c; the s33 respawn payload
            // has the same 8 bytes as `hashed_seed(12345)`).
            seed: self.hashed_seed,
            game_mode: game_mode as u8,
            previous_game_mode: game_mode as i8,
            is_debug: false,
            is_flat: false,
            death_location: death.map(|position| ("minecraft:overworld".to_owned(), position)),
            portal_cooldown: 0,
            sea_level: 63,
            data_to_keep: 0,
        };
        let teleport_id = self.next_teleport_id();
        let _ = self.deliver(id, ServerMessage::Respawn(respawn));
        let _ = self.deliver(
            id,
            ServerMessage::PlayerPosition {
                teleport_id,
                x: f64::from(spawn.x) + 0.5,
                y: f64::from(spawn.y),
                z: f64::from(spawn.z) + 0.5,
                yaw: 0.0,
                pitch: 0.0,
            },
        );
        let _ = self.deliver(
            id,
            ServerMessage::GameEvent(protocol::GameEvent {
                event: 13,
                value: 0.0,
            }),
        );
        let _ = self.deliver(
            id,
            ServerMessage::EntityEvent(protocol::EntityEvent {
                entity_id: id,
                event: 24,
            }),
        );
        let _ = self.deliver(
            id,
            ServerMessage::ContainerSetContent {
                state_id,
                items,
                carried: protocol::ItemStack::empty(),
            },
        );
        let _ = self.deliver(
            id,
            ServerMessage::SetHealth(protocol::SetHealth {
                health: 20.0,
                food: 20,
                saturation: 5.0,
            }),
        );
        // The client dropped its level on `respawn`; push the whole window
        // around the spawn again (Шаг 60a).
        let _ = self.deliver(
            id,
            ServerMessage::ResyncChunks {
                center: (spawn.x >> 4, spawn.z >> 4),
            },
        );
    }

    /// Destroys dropped items that stand in lava (Шаг 57a).
    ///
    /// SOURCE: the 49c `s49fluid` trace: the item's NBT goes `Health 5` → `1`
    /// with `Fire 300` on the first lava tick and it is gone on the second. The
    /// wire carries **no** Health/Fire metadata for the item (the trace only has
    /// the item-stack `set_entity_data` the spawn sends); the death is one
    /// `remove_entities` for the item followed by the `sound` packet at its
    /// position (id 700, source 8, volume 0.4, pitch from the one traced sample).
    fn damage_items(&mut self) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let mut deaths: Vec<(RegionId, i32, [f64; 3])> = Vec::new();
        for region in &mut self.regions {
            let region_id = region.id();
            let ids: Vec<i32> = region.items().map(|item| item.id).collect();
            for id in ids {
                let Some(pos) = region.item(id).map(|item| item.pos) else {
                    continue;
                };
                let in_lava = store.is_lava_at(
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                );
                let Some(item) = region.item_mut(id) else {
                    continue;
                };
                if in_lava {
                    item.lava_ticks = item.lava_ticks.saturating_add(1);
                    if item.lava_ticks >= LAVA_DEATH_TICKS {
                        deaths.push((region_id, id, item.pos));
                    }
                } else {
                    item.lava_ticks = 0;
                }
            }
        }

        for (region, id, pos) in deaths {
            if let Some(region) = self.region_mut(region) {
                region.remove_item(id);
            }
            self.forget_item(region, id);
            let viewers: Vec<PlayerId> = self.players().map(|player| player.id()).collect();
            for viewer in &viewers {
                self.deliver(*viewer, ServerMessage::RemoveEntities { ids: vec![id] });
            }
            let seed = self.drop_rng.next_u64() as i64;
            let sound = protocol::Sound {
                sound_id: LAVA_DEATH_SOUND_ID,
                source: LAVA_DEATH_SOUND_SOURCE,
                x: pos[0],
                y: pos[1],
                z: pos[2],
                volume: LAVA_DEATH_SOUND_VOLUME,
                pitch: LAVA_DEATH_SOUND_PITCH,
                seed,
            };
            for viewer in viewers {
                self.deliver(viewer, ServerMessage::Sound(sound));
            }
        }
    }

    /// Merges compatible items and despawns the aged ones (Шаг 56a/56b).
    ///
    /// Runs after the physics. An item whose merge check is due (every 10
    /// physical ticks) merges into the nearest compatible item within 1.0 block
    /// (the traced threshold is in `(0.95, 1.0]`) when the summed stack fits the
    /// item's max size (64/16/1) and neither has `PickupDelay = 32767`; the
    /// absorbed item is removed and the survivor's `set_entity_data` carries the
    /// new count. An item at `Age >= 6000` despawns. Both send one
    /// `remove_entities` for the gone id.
    fn maintain_items(&mut self) {
        let items = self.items.clone();
        struct Snap {
            id: i32,
            pos: [f64; 3],
            count: i32,
            item: i32,
            components: Vec<u8>,
            pd: i32,
            due: bool,
        }
        // (region, survivor id, absorbed id, merged count, item id)
        let mut merges: Vec<(RegionId, i32, i32, i32, i32)> = Vec::new();
        let mut expired: Vec<(RegionId, i32)> = Vec::new();

        for region in self.regions.iter_mut() {
            let region_id = region.id();
            let snap: Vec<Snap> = region
                .items()
                .map(|it| Snap {
                    id: it.id,
                    pos: it.pos,
                    count: it.stack.count,
                    item: it.stack.item,
                    components: it.stack.components.clone(),
                    pd: it.pickup_delay,
                    due: it.merge_due,
                })
                .collect();
            let mut removed: std::collections::BTreeSet<i32> = region
                .items()
                .filter(|it| it.age >= ITEM_LIFETIME_TICKS)
                .map(|it| it.id)
                .collect();
            for id in &removed {
                expired.push((region_id, *id));
            }
            for a in &snap {
                if !a.due || removed.contains(&a.id) {
                    continue;
                }
                let max = items.as_ref().map_or(64, |info| info.max_stack(a.item));
                let mut best: Option<(i32, f64, i32)> = None;
                for b in &snap {
                    if b.id == a.id || removed.contains(&b.id) {
                        continue;
                    }
                    if b.item != a.item || b.components != a.components {
                        continue;
                    }
                    if a.pd == INFINITE_PICKUP_DELAY || b.pd == INFINITE_PICKUP_DELAY {
                        continue;
                    }
                    let sum = a.count + b.count;
                    if sum > max {
                        continue;
                    }
                    let dx = a.pos[0] - b.pos[0];
                    let dy = a.pos[1] - b.pos[1];
                    let dz = a.pos[2] - b.pos[2];
                    let dist_sq = dx * dx + dy * dy + dz * dz;
                    if dist_sq >= 1.0 {
                        continue;
                    }
                    if best.is_none_or(|(_, best_sq, _)| dist_sq < best_sq) {
                        best = Some((b.id, dist_sq, sum));
                    }
                }
                if let Some((absorbed, _, sum)) = best {
                    removed.insert(absorbed);
                    merges.push((region_id, a.id, absorbed, sum, a.item));
                }
            }
            for id in &removed {
                region.remove_item(*id);
            }
            for (_, survivor, _, sum, item) in merges.iter().filter(|(r, ..)| *r == region_id) {
                if let Some(entity) = region.item_mut(*survivor) {
                    entity.stack = protocol::ItemStack::new(*item, *sum);
                    entity.merge_due = false;
                }
            }
        }

        let viewers: Vec<PlayerId> = self.players().map(|player| player.id()).collect();
        for (region, survivor, absorbed, sum, item) in merges {
            // Drop the absorbed id from the viewers' remembered sets so the
            // visibility pass does not send a second remove_entities.
            self.forget_item(region, absorbed);
            let metadata = {
                let mut writer = protocol::PacketWriter::new();
                protocol::ItemStack::new(item, sum).encode(&mut writer);
                let mut head = vec![
                    super::item_entity::ITEM_STACK_METADATA_INDEX,
                    super::item_entity::ITEM_STACK_METADATA_TYPE,
                ];
                head.extend_from_slice(&writer.into_bytes());
                head.push(0xff);
                head
            };
            for viewer in &viewers {
                self.deliver(
                    *viewer,
                    ServerMessage::SetEntityData {
                        entity_id: survivor,
                        metadata: metadata.clone(),
                    },
                );
            }
            for viewer in &viewers {
                self.deliver(
                    *viewer,
                    ServerMessage::RemoveEntities {
                        ids: vec![absorbed],
                    },
                );
            }
        }
        for (region, id) in expired {
            self.forget_item(region, id);
            for viewer in &viewers {
                self.deliver(*viewer, ServerMessage::RemoveEntities { ids: vec![id] });
            }
        }
    }

    /// Removes an item id from every player's remembered visible set, so the
    /// visibility pass does not send a second `remove_entities` for an id the
    /// merge/despawn/pickup already removed.
    fn forget_item(&mut self, _region: RegionId, id: i32) {
        for region in &mut self.regions {
            let ids: Vec<PlayerId> = region.player_ids().collect();
            for pid in ids {
                if let Some(player) = region.get_mut(pid) {
                    player.visible_items_mut().remove(&id);
                }
            }
        }
    }

    /// Picks up the items a nearby player can take (Шаг 55a/55b).
    ///
    /// Runs after the physics and before the visibility pass: an item a player
    /// stands on is collected the same tick. The collector is the nearest
    /// non-spectator player within `1.4` blocks of the item center; a whole
    /// stack is added to the inventory (`Inventory::add_stack`), the item is
    /// removed and the messages go out in the traced order: `take_item_entity`
    /// to every viewer, `container_set_slot` to the collector, then
    /// `remove_entities` to every viewer (7.8). A stack that does not fit whole
    /// picks up nothing yet (partial pickup is Шаг 55c).
    fn pickup_items(&mut self) {
        // Every item is treated as a 64-stack without the items report.
        let items = self.items.clone();
        // The pickup delay ticks down first: PD 0 is taken immediately, PD 40
        // on the 40th tick, PD 32767 effectively never (7.8).
        for region in &mut self.regions {
            let ids: Vec<i32> = region.items().map(|item| item.id).collect();
            for id in ids {
                if let Some(item) = region.item_mut(id) {
                    if item.pickup_delay > 0 && item.pickup_delay != INFINITE_PICKUP_DELAY {
                        item.pickup_delay -= 1;
                    }
                }
            }
        }

        enum Pickup {
            /// The whole stack was taken: take, slot, remove.
            Full {
                region: RegionId,
                item: i32,
                collector: PlayerId,
                slot: i16,
                state: i32,
                stack: protocol::ItemStack,
            },
            /// Only part of the stack fit: slots + the reduced item (7.8).
            Partial {
                region: RegionId,
                item: i32,
                collector: PlayerId,
                changed: Vec<(i16, i32, protocol::ItemStack)>,
                accepted: i32,
            },
        }
        let mut pickups: Vec<Pickup> = Vec::new();
        for region in &mut self.regions {
            let region_id = region.id();
            let item_ids: Vec<i32> = region.items().map(|item| item.id).collect();
            let player_ids: Vec<PlayerId> = region.player_ids().collect();
            for item_id in item_ids {
                let Some((item_pos, stack, delay)) = region
                    .item(item_id)
                    .map(|item| (item.pos, item.stack.clone(), item.pickup_delay))
                else {
                    continue;
                };
                if delay != 0 || stack.is_empty() {
                    continue;
                }
                // The nearest non-spectator player within 1.4 blocks of the
                // item center; ties break by ascending id for determinism.
                let mut candidates: Vec<(PlayerId, f64)> = Vec::new();
                for pid in &player_ids {
                    let Some(player) = region.get(*pid) else {
                        continue;
                    };
                    if player.game_mode() == 3 {
                        continue;
                    }
                    let pose = player.position();
                    let dx = pose.x - item_pos[0];
                    let dy = pose.y + 0.9 - (item_pos[1] + 0.125);
                    let dz = pose.z - item_pos[2];
                    let dist_sq = dx * dx + dy * dy + dz * dz;
                    if dist_sq <= 1.4 * 1.4 {
                        candidates.push((*pid, dist_sq));
                    }
                }
                candidates.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
                let max_stack = items.as_ref().map_or(64, |info| info.max_stack(stack.item));
                for (pid, _) in candidates {
                    let Some(player) = region.get_mut(pid) else {
                        continue;
                    };
                    let inventory = player.inventory_mut();
                    if let Some((slot, state)) = inventory.add_stack(&stack, max_stack) {
                        pickups.push(Pickup::Full {
                            region: region_id,
                            item: item_id,
                            collector: pid,
                            slot,
                            state,
                            stack,
                        });
                        break;
                    }
                    // Partial: fill what existing stacks can take (7.8).
                    let (accepted, changed) = inventory.add_partial(&stack, max_stack);
                    if accepted > 0 {
                        pickups.push(Pickup::Partial {
                            region: region_id,
                            item: item_id,
                            collector: pid,
                            changed,
                            accepted,
                        });
                        break;
                    }
                }
            }
        }

        for pickup in pickups {
            match pickup {
                Pickup::Full {
                    region,
                    item,
                    collector,
                    slot,
                    state,
                    stack,
                } => {
                    if let Some(region) = self.region_mut(region) {
                        region.remove_item(item);
                    }
                    // The pickup sends the removal itself: drop the id from the
                    // viewers' remembered sets so the visibility pass of this
                    // tick does not send a second `remove_entities`.
                    for region in &mut self.regions {
                        let ids: Vec<PlayerId> = region.player_ids().collect();
                        for pid in ids {
                            if let Some(player) = region.get_mut(pid) {
                                player.visible_items_mut().remove(&item);
                            }
                        }
                    }
                    let viewers: Vec<PlayerId> = self.players().map(|player| player.id()).collect();
                    for viewer in &viewers {
                        self.deliver(
                            *viewer,
                            ServerMessage::TakeItem {
                                item_entity_id: item,
                                collector_id: collector,
                                count: stack.count,
                            },
                        );
                    }
                    self.deliver(
                        collector,
                        ServerMessage::ContainerSetSlot {
                            state_id: state,
                            slot,
                            item: stack,
                        },
                    );
                    for viewer in viewers {
                        self.deliver(viewer, ServerMessage::RemoveEntities { ids: vec![item] });
                    }
                }
                Pickup::Partial {
                    region,
                    item,
                    collector,
                    changed,
                    accepted,
                } => {
                    // The item keeps the remainder; the reduced stack goes to
                    // every viewer as `set_entity_data`, the slots to the
                    // collector, and no `take_item_entity` is sent (7.8).
                    let Some((remaining_id, metadata)) = self
                        .region_mut(region)
                        .and_then(|region| region.item_mut(item))
                        .map(|item| {
                            item.stack.count -= accepted;
                            (item.id, item.metadata_with_terminator())
                        })
                    else {
                        continue;
                    };
                    for (slot, state, slot_stack) in changed {
                        self.deliver(
                            collector,
                            ServerMessage::ContainerSetSlot {
                                state_id: state,
                                slot,
                                item: slot_stack,
                            },
                        );
                    }
                    let viewers: Vec<PlayerId> = self.players().map(|player| player.id()).collect();
                    for viewer in viewers {
                        self.deliver(
                            viewer,
                            ServerMessage::SetEntityData {
                                entity_id: remaining_id,
                                metadata: metadata.clone(),
                            },
                        );
                    }
                }
            }
        }
    }

    /// The part of the tick before the visibility pass: ticks every region
    /// once, merges what they produced and applies the boundary crossings.
    ///
    /// With a pool and more than one region the results are merged by
    /// `region_id`, so the replay order does not depend on which worker
    /// finished first. Transfers are applied after that barrier, in
    /// `(from, seq)` order — the canonical, deterministic order of a tick.
    pub fn tick_core(&mut self, tick: u64, now: Instant) -> TickOutcome {
        let mut outcome = if self.dispatch() {
            self.tick_pooled(tick, now)
        } else {
            self.tick_inline(tick, now)
        };
        self.apply_transfers(&mut outcome);
        outcome
    }

    /// Computes this tick's entity-visibility difference for every region,
    /// updating the players' remembered visible sets and broadcast baselines.
    ///
    /// Separated from [`Self::tick_core`] so the Шаг 3.5 benchmark times the
    /// pass alone; the live loop reaches it through [`Self::tick`].
    pub fn refresh_entities(&mut self) -> Vec<super::entities::StreamEntities> {
        let player_events = super::entities::visibility_pass(&mut self.regions);
        let item_events = super::entities::item_visibility_pass(&mut self.regions);
        merge_entity_events(player_events, item_events)
    }

    /// Whether this tick goes through the pool; one region stays inline.
    fn dispatch(&self) -> bool {
        if self.pool.is_none() {
            return false;
        }
        #[cfg(test)]
        {
            self.force_dispatch || self.regions.len() > 1
        }
        #[cfg(not(test))]
        {
            self.regions.len() > 1
        }
    }

    /// The M4.1/M4.2 path: tick the regions here, in order.
    fn tick_inline(&mut self, tick: u64, now: Instant) -> TickOutcome {
        let mut outcome = TickOutcome::default();
        let grid = self.grid;
        for region in &mut self.regions {
            let produced = region.tick(tick, now, grid);
            outcome.moves.extend(produced.moves);
            outcome.kicks.extend(produced.kicks);
            outcome.transfers.extend(produced.transfers);
            outcome.streams.extend(produced.streams);
        }
        outcome
    }

    /// The pooled path: hand every region out, collect all of them back
    /// (the barrier) and merge by `region_id`.
    fn tick_pooled(&mut self, tick: u64, now: Instant) -> TickOutcome {
        let regions = std::mem::take(&mut self.regions);
        let total = regions.len();
        let grid = self.grid;
        let mut returned: Vec<(Region, TickOutcome)> = Vec::with_capacity(total);
        let mut inline: Vec<Region> = Vec::new();
        if let Some(pool) = self.pool.as_ref() {
            let workers = pool.workers().max(1);
            for (slot, region) in regions.into_iter().enumerate() {
                match pool.send(
                    slot % workers,
                    Job {
                        region,
                        tick,
                        now,
                        grid,
                    },
                ) {
                    Ok(()) => {}
                    // The worker is gone: tick this region here instead of
                    // losing it.
                    Err(error) => inline.push(error.0.region),
                }
            }
            let dispatched = total.saturating_sub(inline.len());
            for _ in 0..dispatched {
                match pool.collect() {
                    Some(done) => returned.push((done.region, done.outcome)),
                    None => break,
                }
            }
        } else {
            inline = regions;
        }
        for mut region in inline {
            let outcome = region.tick(tick, now, grid);
            returned.push((region, outcome));
        }
        // The merge order is the region id, not the completion order.
        returned.sort_by_key(|(region, _)| region.id());
        let mut merged = TickOutcome::default();
        for (region, outcome) in returned {
            merged.moves.extend(outcome.moves);
            merged.kicks.extend(outcome.kicks);
            merged.transfers.extend(outcome.transfers);
            merged.streams.extend(outcome.streams);
            self.regions.push(region);
        }
        if self.regions.len() != total {
            warn!(
                expected = total,
                returned = self.regions.len(),
                "the region pool lost a region; the tick is incomplete"
            );
        }
        merged
    }

    /// Moves every transferred player, whole, from its source region to its
    /// destination and updates the owner index.
    ///
    /// The order is `(from, seq)` with the player id as the final tie-break,
    /// so applying the same tick twice moves the players in the same order.
    fn apply_transfers(&mut self, outcome: &mut TickOutcome) {
        if outcome.transfers.is_empty() {
            return;
        }
        outcome
            .transfers
            .sort_by_key(|transfer| (transfer.from, transfer.seq, transfer.player));
        for transfer in &outcome.transfers {
            let player = self
                .region_mut(transfer.from)
                .and_then(|region| region.remove(transfer.player));
            let Some(player) = player else {
                warn!(
                    player = transfer.player,
                    from = transfer.from,
                    "a transfer found no player in its source region"
                );
                continue;
            };
            if self.region_or_create(transfer.to).put(player).is_some() {
                warn!(
                    player = transfer.player,
                    to = transfer.to,
                    "a transfer overwrote a player in its destination"
                );
            }
            self.owners.insert(transfer.player, transfer.to);
        }
    }

    /// The region with this id, created (in id order) when it does not exist.
    fn region_or_create(&mut self, id: RegionId) -> &mut Region {
        let index = match self.regions.binary_search_by_key(&id, Region::id) {
            Ok(index) => index,
            Err(index) => {
                self.regions.insert(index, Region::new(id));
                index
            }
        };
        &mut self.regions[index]
    }

    /// Forces the pooled path even for a single region (measurement only).
    #[cfg(test)]
    pub(crate) fn force_dispatch(&mut self) {
        self.force_dispatch = true;
    }
}

/// Merges the player and item visibility events into one list per viewer, in
/// `(region, player id)` order (Шаг 53a).
///
/// The player pass emits an event only for a viewer whose player set changed
/// and the item pass only for a viewer whose item set changed, so a viewer may
/// appear in one list, the other, or both. Both lists are already in
/// `(region, player id)` order, so a merge by that key is enough; a viewer in
/// both gets the item fields appended to its player event.
fn merge_entity_events(
    mut player_events: Vec<super::entities::StreamEntities>,
    mut item_events: Vec<super::entities::StreamEntities>,
) -> Vec<super::entities::StreamEntities> {
    if item_events.is_empty() {
        return player_events;
    }
    let key = |event: &super::entities::StreamEntities| (event.region, event.player);
    player_events.sort_by_key(key);
    item_events.sort_by_key(key);
    let mut players = player_events.into_iter();
    let mut items = item_events.into_iter();
    let mut player = players.next();
    let mut item = items.next();
    let mut merged = Vec::new();
    loop {
        match (player.as_ref().map(key), item.as_ref().map(key)) {
            (Some(pk), Some(ik)) if pk < ik => {
                if let Some(event) = player.take() {
                    merged.push(event);
                }
                player = players.next();
            }
            (Some(pk), Some(ik)) if pk > ik => {
                if let Some(event) = item.take() {
                    merged.push(event);
                }
                item = items.next();
            }
            (Some(_), Some(_)) => {
                if let Some(mut event) = player.take() {
                    if let Some(item) = item.take() {
                        event.item_spawn = item.item_spawn;
                        event.item_remove = item.item_remove;
                        event.item_moves = item.item_moves;
                    }
                    merged.push(event);
                }
                player = players.next();
                item = items.next();
            }
            (Some(_), None) => {
                if let Some(event) = player.take() {
                    merged.push(event);
                }
                player = players.next();
            }
            (None, Some(_)) => {
                if let Some(event) = item.take() {
                    merged.push(event);
                }
                item = items.next();
            }
            (None, None) => break,
        }
    }
    merged
}

/// Whether the block at `(x, y, z)` has the given name (Шаг 64b).
fn is_named(store: &ChunkStore, x: i32, y: i32, z: i32, name: &str) -> bool {
    store
        .block(x, y, z)
        .and_then(|state| store.blocks().block_name(state))
        .is_some_and(|block| block == name)
}

/// Whether the player's 0.6-wide box overlaps a `minecraft:cactus` cell
/// (Шаг 65b): the box half-width is 0.3, so a neighbouring cell only counts
/// when the fractional position is within 0.3 of that border.
fn touches_cactus(store: &ChunkStore, position: super::region::PlayerPos) -> bool {
    let fx = position.x - position.x.floor();
    let fz = position.z - position.z.floor();
    let x = position.x.floor() as i32;
    let z = position.z.floor() as i32;
    let feet = position.y.floor() as i32;
    let candidates = [
        (fx > 0.7, x + 1, z),
        (fx < 0.3, x - 1, z),
        (fz > 0.7, x, z + 1),
        (fz < 0.3, x, z - 1),
    ];
    candidates.iter().any(|&(overlap, nx, nz)| {
        overlap
            && (is_named(store, nx, feet, nz, "minecraft:cactus")
                || is_named(store, nx, feet + 1, nz, "minecraft:cactus"))
    })
}
