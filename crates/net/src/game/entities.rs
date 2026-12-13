//! Player visibility and the M4.5 entity stream (M4.5 Шаг 3).
//!
//! Visibility is a **horizontal circle** of radius `view_distance × 16` blocks
//! around each player, with **no hysteresis**, and it is **symmetric**: the
//! same decision is made for both members of a pair, using the smaller of the
//! two radii (`min(r_a, r_b)`). A player never sees itself.
//!
//! [`visibility_pass`] runs once per tick, after the scheduler applied this
//! tick's transfers, so it sees the final ownership and positions. It turns
//! the difference between last tick's visibility and this tick's into one
//! [`StreamEntities`] per viewer that has something to hear: entities to spawn,
//! entities to remove and movement updates. Which packets and in which order
//! is the connection's business; this module only says *what changed*.
//!
//! The spawn shape and the packet choices follow the two-bot vanilla trace
//! (С1–С4, `docs/ARCH-M4.md` §6). Where the trace does not establish a value
//! it is carried explicitly and marked «не установлено» — nothing is guessed.
//!
//! SOURCE: two-bot vanilla trace of 26.3 (byte layout observed), not wiki.

use std::collections::{BTreeMap, BTreeSet};

use protocol::{offline_uuid, Uuid};

use super::messages::PlayerId;
use super::region::{PlayerPos, Region, RegionId};

/// Vanilla item tracking range in chunks (Шаг 73c).
///
/// Items are registered with a 6-chunk client tracking range (96 blocks) and a
/// 20-tick update interval; the range is a distance around the item, and the
/// player must still track the item's chunk, so a smaller view distance wins.
/// SOURCE: the entity registry in the owner's jar (`ItemEntity` entry).
pub const ITEM_TRACKING_CHUNKS: i32 = 6;

/// Blocks of horizontal view radius per chunk of view distance.
pub const BLOCKS_PER_CHUNK: f64 = 16.0;

/// Server ticks between two pose broadcasts of one subject (M4.5 Шаг 6.2).
///
/// Vanilla updates a subject once per two ticks: 92/103 gaps between
/// consecutive updates are 2 B-ticks in С2 and 47/55 in С4.
// SOURCE: two-bot vanilla trace 26.3 (С2/С4), per-tick tables in §6.
pub const UPDATE_INTERVAL: u32 = 2;

/// Ticks without a pose change after which a zero-delta `move_entity_pos` is
/// broadcast (M4.5 Шаг 6.2).
///
/// С1 sends it every 2.98/3.00 s (about 60 ticks) and С2 also 2996 ms; С4 is
/// irregular, so the exact periodicity is «не установлено» and 60 is used.
// SOURCE: two-bot vanilla trace 26.3 (С1/С2), §6.
pub const BROADCAST_PERIOD_TICKS: u32 = 60;

/// Entity type id of a player in `add_entity`.
// SOURCE: two-bot vanilla trace 26.3 (C1–C4): type 159 for the traced player.
pub const PLAYER_ENTITY_TYPE: i32 = 159;

/// The horizontal radius a client with this view distance sees, in blocks.
pub fn view_radius(view_distance: i32) -> f64 {
    f64::from(view_distance.max(0)) * BLOCKS_PER_CHUNK
}

/// The item streaming radius of a player: the smaller of the chunk window and
/// the vanilla 6-chunk item tracking range (Шаг 73c).
pub fn item_tracking_radius(view_distance: i32) -> f64 {
    view_radius(view_distance).min(f64::from(ITEM_TRACKING_CHUNKS) * BLOCKS_PER_CHUNK)
}

/// Whether two players are mutually visible: the horizontal distance between
/// them is at most the **smaller** of the two view radii.
///
/// Using the smaller radius on both sides makes the relation symmetric by
/// construction, so `a` sees `b` exactly when `b` sees `a`.
pub fn mutually_visible(a: &PlayerPos, radius_a: f64, b: &PlayerPos, radius_b: f64) -> bool {
    let dx = a.x - b.x;
    let dz = a.z - b.z;
    let radius = radius_a.min(radius_b);
    dx * dx + dz * dz <= radius * radius
}

/// Whether two poses differ in position or rotation.
///
/// The flags byte is input state (on-ground), not entity state, so it is
/// ignored: a change of flags alone must not produce an entity packet.
pub fn pose_differs(a: &PlayerPos, b: &PlayerPos) -> bool {
    a.x != b.x || a.y != b.y || a.z != b.z || a.yaw != b.yaw || a.pitch != b.pitch
}

/// A yaw in degrees as the protocol's one-byte angle
/// (`floor(deg · 256 / 360)`).
///
/// Vanilla floors the angle in f64 (С2: floor 0/68 vs round 33/68; С4: 0/51 vs
/// 42/51); rounding was our earlier defect.
// SOURCE: two-bot vanilla trace 26.3 (С2/С4), §6.
pub fn byte_angle(degrees: f32) -> u8 {
    (f64::from(degrees) * (256.0 / 360.0)).floor() as i32 as u8
}

/// A pitch in degrees as the protocol's one signed-byte angle
/// (`floor(deg · 256 / 360)`, two's complement).
// SOURCE: two-bot vanilla trace 26.3 (С2/С4), §6.
pub fn pitch_byte(degrees: f32) -> i8 {
    (f64::from(degrees) * (256.0 / 360.0)).floor() as i32 as i8
}

/// A relative delta in 1/4096 blocks, or `None` when it does not fit an `i16`
/// (about ±8 blocks): such a jump needs [`EntityMotion::Sync`] instead.
pub fn relative_delta(delta: f64) -> Option<i16> {
    let scaled = (delta * 4096.0).round();
    if scaled >= f64::from(i16::MIN) && scaled <= f64::from(i16::MAX) {
        Some(scaled as i16)
    } else {
        None
    }
}

/// An entity a viewer starts seeing this tick.
#[derive(Debug, Clone, PartialEq)]
pub struct EntitySpawn {
    /// Entity (player) id.
    pub id: PlayerId,
    /// Name shown in the tab list.
    pub name: String,
    /// Offline UUID of the player.
    pub uuid: Uuid,
    /// Position at the moment it became visible.
    pub position: PlayerPos,
    /// Game mode of the spawned player (M4.5 Шаг 7.3): the tab-list entry's
    /// game mode and the mode-dependent metadata bytes come from it.
    pub game_mode: i32,
    /// Whether the player was sneaking when it became visible.
    pub sneaking: bool,
    /// Whether the player's feet were in water when it became visible.
    pub swimming: bool,
    /// The pose forced by the headroom when it became visible (Шаг 15 п.5).
    pub forced: Forced,
}

/// An entity a viewer stops seeing this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityRemove {
    /// Entity (player) id.
    pub id: PlayerId,
    /// Offline UUID, kept so the connection can drop the tab-list entry even
    /// after the player left the world.
    pub uuid: Uuid,
    /// Whether the player left the world entirely (then the tab list entry is
    /// removed too) rather than only leaving the view radius.
    pub left_world: bool,
}

/// How an entity's pose changed since the last broadcast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityMotion {
    /// A relative position move, in 1/4096 blocks; `rotated` also carries
    /// yaw and pitch.
    Position {
        /// X delta.
        dx: i16,
        /// Y delta.
        dy: i16,
        /// Z delta.
        dz: i16,
        /// Whether the body rotation changed as well.
        rotated: bool,
    },
    /// A rotation-only change.
    Rotation,
    /// No pose change for a whole broadcast period: a zero-delta
    /// `move_entity_pos`, sent so the client's position stays fresh (M4.5 Шаг
    /// 6.2).
    ZeroDelta,
    /// A jump too large for the relative packets; the absolute position is
    /// sent instead.
    Sync,
}

impl EntityMotion {
    /// Stable name for the transcript and logs.
    pub fn name(self) -> &'static str {
        match self {
            Self::Position { .. } => "position",
            Self::Rotation => "rotation",
            Self::ZeroDelta => "zero_delta",
            Self::Sync => "sync",
        }
    }

    /// Whether this motion also carries the body rotation.
    pub fn rotated(self) -> bool {
        matches!(self, Self::Position { rotated: true, .. })
    }
}

/// A movement update for one entity, as one viewer must receive it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityMove {
    /// Entity (player) id.
    pub id: PlayerId,
    /// The absolute position after the move.
    pub position: PlayerPos,
    /// What changed.
    pub motion: EntityMotion,
    /// Game mode of the moved player (M4.5 Шаг 7.3): the periodic zero-delta
    /// `move_entity_pos` header differs between spectator (C1 `02 02`) and the
    /// non-spectator traces (C5/C6 `03 02`).
    pub game_mode: i32,
}

/// A dropped item a viewer starts seeing this tick (Шаг 53a).
///
/// Items are entities too, but they are not players: the connection builds
/// `add_entity` (type 72) and `set_entity_data` from this record and never a
/// tab-list entry, `player_info` or `update_attributes`.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemSpawn {
    /// Network entity id (from [`super::EntityIdAllocator`]).
    pub id: i32,
    /// The item's uuid (random per item, Шаг 51a2).
    pub uuid: Uuid,
    /// The dropped stack.
    pub stack: protocol::ItemStack,
    /// Spawn position.
    pub pos: [f64; 3],
    /// Spawn velocity.
    pub velocity: [f64; 3],
}

/// A movement update for one dropped item, as one viewer must receive it
/// (Шаг 54d): `set_entity_motion` with the new velocity and a position packet.
///
/// Vanilla sends this pair once per 20 ticks (1 s, 54d0b) and on landing; the
/// item's velocity lets the client extrapolate between updates. The position is
/// a relative `move_entity_pos` (1/4096 blocks) while the delta fits `i16`
/// (±8 blocks per axis) and an absolute `entity_position_sync` otherwise
/// (54d0b).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemMove {
    /// Item network id.
    pub id: i32,
    /// The item's velocity after this tick.
    pub velocity: [f64; 3],
    /// Absolute position, used by `entity_position_sync`.
    pub pos: [f64; 3],
    /// Whether the item rests on a block (the sync packet's last flag).
    pub on_ground: bool,
    /// Relative delta since the last sent position, in 1/4096 blocks, or `None`
    /// when it does not fit `i16` (then the absolute sync is sent).
    pub position: Option<[i16; 3]>,
}

/// Everything one viewer must be told about other players this tick.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamEntities {
    /// Region that owns the viewer after this tick's transfers.
    pub region: RegionId,
    /// The viewer the packets go to.
    pub player: PlayerId,
    /// Order of the event inside the region; the transcript uses
    /// [`u32::MAX`] so entity events sort after the tick's own results.
    pub seq: u32,
    /// Entities to spawn, in ascending id.
    pub spawn: Vec<EntitySpawn>,
    /// Metadata-state transitions, in ascending entity id.
    pub states: Vec<EntityStateUpdate>,
    /// Entities to remove, in ascending id.
    pub remove: Vec<EntityRemove>,
    /// Movement updates, in ascending id.
    pub moves: Vec<EntityMove>,
    /// This tick's swing broadcasts (M4.5 Шаг 11): one entry per packet, in
    /// ascending subject id — a subject with three accepted swings appears
    /// three times. Every current viewer of the subject receives each entry.
    pub swings: Vec<PlayerId>,
    /// Dropped items the viewer starts seeing this tick, in ascending id
    /// (Шаг 53a).
    pub item_spawn: Vec<ItemSpawn>,
    /// Dropped item ids the viewer stops seeing this tick, in ascending id
    /// (Шаг 53a).
    pub item_remove: Vec<i32>,
    /// Dropped-item movement updates, in ascending id (Шаг 54d).
    pub item_moves: Vec<ItemMove>,
}

/// Entity metadata flags of the confirmed sneak/sprint/swim state.
///
/// The value is the OR of the two bits the S5 trace shows separately (sneak
/// `0x02`, sprint `0x08`, swimming `0x10`. Combined values are the OR of
/// these state bits; see `docs/SWIMMING.md` for the observed S8 sequence and
/// its initial idle-water discrepancy.
// SOURCE: owner's S5 and S8 traces, transition metadata payloads.
pub fn state_flags(sneak: bool, sprint: bool, swimming: bool) -> u8 {
    (if sneak { 0x02 } else { 0 })
        | (if sprint { 0x08 } else { 0 })
        | if swimming { 0x10 } else { 0 }
}

/// Height of the eyes above the feet while standing, in blocks.
///
/// SOURCE: the value the S10 analysis tool uses to build its `eye_water`
/// column (`tools/trace-analyze/s10-swim-table.py`). The crouching offset is
/// not measured on this project's traces (a crouching player cannot sprint in
/// vanilla, so the start gate below never sees it in practice); see the TODO in
/// `docs/SWIMMING.md` §2.1.
pub const STANDING_EYE_HEIGHT: f64 = 1.62;

/// The *maintaining* half of the swimming rule: an already swimming player
/// keeps the state exactly while sprinting with the feet in water.
///
/// SOURCE: the S10 vanilla trace (2026-11-16, r3), 68 flags transitions across
/// the sixteen geometries — `state_flags` composed with this rule reproduces
/// 52/68 exactly and 68/68 within one event; see the oracle test `swim_tests`.
/// The residuals are sprint-flag transients at a geometry teleport.
pub fn is_swimming(feet_in_water: bool, sprint: bool) -> bool {
    feet_in_water && sprint
}

/// The *entering* half of the swimming rule: a player only starts swimming
/// once the eyes are under water, then [`is_swimming`] takes over.
///
/// SOURCE: the S10 r3 trace cannot separate this shape from [`is_swimming`]
/// alone — all three candidates score 52/68 exact and 68/68 within one event
/// (`tools/trace-analyze/s10-rule-search.py`, candidates simple/eye/hyst).
/// The owner's live two-client check of 2026-11-16 showed the swim animation
/// restarting while a player moved through shallow/surface water with the
/// simple rule, so the hysteresis shape was chosen; it is still
/// **[hypothesis]** against vanilla live. The S10 rows that start a swim all
/// have the eyes submerged, so this does not change the oracle.
pub fn starts_swimming(eyes_in_water: bool, sprint: bool) -> bool {
    eyes_in_water && sprint
}

/// The pose metadata value for the confirmed sneak/swim state.
///
/// Swimming wins over sneaking: a swimming player is pose 3 even with the
/// sneak key held (the S10 trace never shows sneak and swim together, so the
/// precedence is the simplest consistent choice).
// SOURCE: S10 r3 vanilla trace; the S8 trace for the sneak/swim poses.
pub fn pose_of(sneak: bool, swimming: bool) -> u8 {
    if swimming {
        3
    } else if sneak {
        5
    } else {
        0
    }
}

/// The pose the free headroom above the feet forces (Шаг 15 п.5).
///
/// The vanilla S11 run: a full block at the head cell leaves `1.0` block, a top
/// slab leaves `1.5`; `1.0` makes the player crawl (pose SWIMMING, measured
/// hitbox `0.6`, no swimming flag), `1.5` makes it crouch (pose CROUCHING, hitbox
/// `1.5`, crouch flag). Nothing above the head leaves the input-driven pose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forced {
    /// The store could not decide (no collision report) or the player fits
    /// standing.
    None,
    /// Standing does not fit but crouching does: pose 5, crouch flag.
    Crouch,
    /// Not even crouching fits: pose 3 (the same pose value vanilla uses for
    /// swimming), no swim flag.
    Crawl,
}

/// Hitbox heights of the three poses, measured in the vanilla S11 run
/// (`docs/SWIMMING.md` §5): the observer's `bbHeight` reads 1.8 standing,
/// 1.5 crouching and 0.6 crawling (pose value 3). Not from memory.
pub const STANDING_HEIGHT: f64 = 1.8;
/// See [`STANDING_HEIGHT`]: the crouching hitbox.
pub const CROUCHING_HEIGHT: f64 = 1.5;
/// See [`STANDING_HEIGHT`]: the crawling (pose 3) hitbox.
pub const CRAWLING_HEIGHT: f64 = 0.6;

impl Forced {
    /// Maps the free headroom to the pose it forces.
    ///
    /// `None` (no collision report) leaves the pose alone. The thresholds are
    /// the measured heights above: less than 1.5 means crouching does not fit
    /// (crawl); 1.5 up to 1.8 means only crouching fits; 1.8 or more fits
    /// standing. The S11 run confirms 1.0 → crawl and 1.5 → crouch.
    pub fn from_headroom(headroom: Option<f64>) -> Self {
        match headroom {
            Some(height) if height < CROUCHING_HEIGHT => Forced::Crawl,
            Some(height) if height < STANDING_HEIGHT => Forced::Crouch,
            _ => Forced::None,
        }
    }
}

/// Pose and flags for one tick's state (Шаг 15 п.5).
///
/// `crouch` covers both the sneak key and [`Forced::Crouch`]; [`Forced::Crawl`]
/// forces pose 3 and leaves the swimming flag to the water rule (a forced crawl
/// on dry land sets no flag, exactly as the S11 trace shows).
// SOURCE: the S11 vanilla timeline (`docs/SWIMMING.md` §5).
pub fn pose_and_flags(sneak: bool, sprint: bool, swimming: bool, forced: Forced) -> (u8, u8) {
    let crawl = swimming || forced == Forced::Crawl;
    let crouch = !crawl && (sneak || forced == Forced::Crouch);
    let pose = if crawl {
        3
    } else if crouch {
        5
    } else {
        0
    };
    let flags = (if crouch { 0x02 } else { 0 })
        | (if sprint { 0x08 } else { 0 })
        | if swimming { 0x10 } else { 0 };
    (pose, flags)
}

/// A traced sneak/sprint/swim metadata transition for a survival or creative player.
///
/// Combined flag values such as `0x0a` are the OR of confirmed bits but the
/// combination is not confirmed by trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityStateUpdate {
    /// Entity id.
    pub id: PlayerId,
    /// OR of the trace-confirmed metadata flags: sneak `0x02`, sprint `0x08`.
    /// The combined value `0x0a` is formula-derived; a combined sneak+sprint
    /// state was not observed in the trace.
    pub flags: u8,
    /// Whether the sneak pose should be emitted: `Some(true)` for pose 5,
    /// `Some(false)` for pose 0, and `None` when sneak did not change.
    pub sneaking: Option<bool>,
    /// Sprint transition, which also changes the traced sprinting attribute.
    pub sprinting: Option<bool>,
    /// Swimming transition, which changes pose metadata to/from SWIMMING.
    pub swimming: Option<bool>,
    /// Resulting pose value when sneak or swimming changes.
    pub pose: Option<u8>,
}

impl EntityStateUpdate {
    /// Returns the confirmed pose metadata value for a sneak transition.
    pub fn sneak_pose(&self) -> Option<u8> {
        self.sneaking.map(|sneaking| if sneaking { 5 } else { 0 })
    }

    /// Returns the pose value for a swimming transition (3 or standing 0).
    pub fn swim_pose(&self) -> Option<u8> {
        self.swimming.map(|swimming| if swimming { 3 } else { 0 })
    }
}

impl StreamEntities {
    /// Whether this event carries nothing and can be skipped.
    pub fn is_empty(&self) -> bool {
        self.spawn.is_empty()
            && self.states.is_empty()
            && self.remove.is_empty()
            && self.moves.is_empty()
            && self.swings.is_empty()
            && self.item_spawn.is_empty()
            && self.item_remove.is_empty()
            && self.item_moves.is_empty()
    }
}

/// The entity motion between two poses; only called when they differ.
fn motion_from(previous: &PlayerPos, now: &PlayerPos) -> EntityMotion {
    let dx = now.x - previous.x;
    let dy = now.y - previous.y;
    let dz = now.z - previous.z;
    if dx == 0.0 && dy == 0.0 && dz == 0.0 {
        return EntityMotion::Rotation;
    }
    let rotated = now.yaw != previous.yaw || now.pitch != previous.pitch;
    match (relative_delta(dx), relative_delta(dy), relative_delta(dz)) {
        (Some(dx), Some(dy), Some(dz)) => EntityMotion::Position {
            dx,
            dy,
            dz,
            rotated,
        },
        _ => EntityMotion::Sync,
    }
}

/// The spawn record of a newly visible player: its name and offline UUID are
/// read from the player state only when a player actually becomes visible,
/// never per tick for everyone.
fn spawn_of(region: &Region, id: PlayerId, position: PlayerPos) -> EntitySpawn {
    // The id is in this tick's snapshot, so the player exists; the fallback is
    // defensive only and is never hit.
    let (name, uuid, game_mode, sneaking, swimming, forced) = match region.get(id) {
        Some(player) => (
            player.name().to_owned(),
            offline_uuid(player.name()),
            player.game_mode(),
            player.sneak(),
            player.swimming(),
            player.forced(),
        ),
        None => (
            String::new(),
            Uuid::default(),
            0,
            false,
            false,
            Forced::None,
        ),
    };
    EntitySpawn {
        id,
        name,
        uuid,
        position,
        game_mode,
        sneaking,
        swimming,
        forced,
    }
}

/// Computes this tick's visibility difference for every region and updates the
/// players' remembered visible sets and broadcast baselines.
///
/// Runs after the transfers, so `regions` is the final owner of every player.
/// The result is one event per viewer that has something to hear, ordered by
/// region then viewer id; empty events are dropped.
///
/// Cost is O(P²) pairwise comparisons plus O(P + visible pairs) work for the
/// events and the write-back: the positions, radii and baselines are snapshotted
/// into `Vec`s once, the pairwise loop and the per-viewer set operations touch
/// only those `Vec`s (no `BTreeMap` inside a hot loop), and every player's
/// visible set is updated in place rather than rebuilt. Names and UUIDs are
/// read only for the players that actually become visible.
pub(crate) fn visibility_pass(regions: &mut [Region]) -> Vec<StreamEntities> {
    // Snapshot everything once, in (region, player id) order — the order the
    // events are emitted in. `index` maps an id to its dense snapshot index;
    // `sorted` lists the indices in ascending `PlayerId`, so the pairwise loop
    // and the merged set operations stay in ascending-id order.
    let mut ids: Vec<PlayerId> = Vec::new();
    let mut position: Vec<PlayerPos> = Vec::new();
    let mut radius: Vec<f64> = Vec::new();
    let mut owner: Vec<RegionId> = Vec::new();
    let mut owner_region: Vec<usize> = Vec::new();
    let mut baseline: Vec<Option<PlayerPos>> = Vec::new();
    let mut ticks: Vec<u32> = Vec::new();
    let mut game_mode: Vec<i32> = Vec::new();
    let mut state: Vec<(bool, bool, bool, Forced)> = Vec::new();
    let mut broadcast_state: Vec<Option<(bool, bool, bool, Forced)>> = Vec::new();
    let mut swings: Vec<u32> = Vec::new();
    let mut before: Vec<Vec<PlayerId>> = Vec::new();
    let mut index: BTreeMap<PlayerId, usize> = BTreeMap::new();
    for (region_index, region) in regions.iter().enumerate() {
        for id in region.player_ids() {
            let Some(player) = region.get(id) else {
                continue;
            };
            index.insert(id, ids.len());
            ids.push(id);
            // The head yaw the packets carry is the body yaw of the previous
            // server tick (C4); the applied pose keeps the current one.
            let mut pose = player.position();
            pose.head_yaw = player.previous_yaw();
            position.push(pose);
            radius.push(view_radius(player.view_distance()));
            owner.push(region.id());
            owner_region.push(region_index);
            baseline.push(player.last_broadcast());
            ticks.push(player.ticks_since_broadcast());
            game_mode.push(player.game_mode());
            state.push((
                player.sneak(),
                player.sprint(),
                player.swimming(),
                player.forced(),
            ));
            broadcast_state.push(player.broadcast_state());
            swings.push(player.pending_swings());
            before.push(player.visible().keys().copied().collect());
        }
    }
    if ids.is_empty() {
        return Vec::new();
    }
    let sorted: Vec<usize> = index.values().copied().collect();

    // The symmetric target: `a` sees `b` iff the distance is within the
    // smaller radius. Self is never included. `target[a]` is ascending by id.
    //
    // Spectators (Шаг 25c) are invisible to every non-spectator while a
    // spectator itself keeps seeing everyone; the spectator trace shows the
    // actor removed from the observer's stream and re-added on the way back
    // (S21 l2: `remove_entities`, then `add_entity`).
    // SOURCE: 2026-11-18_s21-l2-vanilla-step25-r2, conn-2 around the
    // spectator switch.
    let spectator = |index: usize| game_mode[index] == 3;
    let mut target: Vec<Vec<usize>> = vec![Vec::new(); ids.len()];
    for &a in &sorted {
        let pose_a = position[a];
        let radius_a = radius[a];
        let watcher_is_spectator = spectator(a);
        let seen = &mut target[a];
        for &b in &sorted {
            if a == b {
                continue;
            }
            if !watcher_is_spectator && spectator(b) {
                continue;
            }
            if mutually_visible(&pose_a, radius_a, &position[b], radius[b]) {
                seen.push(b);
            }
        }
    }

    // Movement of every subject, shared by all its viewers. Vanilla broadcasts
    // a subject once per `UPDATE_INTERVAL` ticks and a zero-delta position
    // packet after `BROADCAST_PERIOD_TICKS` without a change (Шаг 6.2). A moved
    // subject resets the baseline every viewer measures the next move from, and
    // so does a subject that just became visible (its spawn carries the
    // position).
    let mut motion: Vec<Option<EntityMotion>> = vec![None; ids.len()];
    let mut next_baseline = baseline.clone();
    let mut next_broadcast_state = broadcast_state.clone();
    let mut next_ticks: Vec<u32> = ticks.clone();
    for &subject in &sorted {
        let counter = ticks[subject].saturating_add(1);
        next_ticks[subject] = counter;
        let Some(previous) = baseline[subject] else {
            continue;
        };
        let now = position[subject];
        if pose_differs(&previous, &now) {
            if counter >= UPDATE_INTERVAL {
                motion[subject] = Some(motion_from(&previous, &now));
                next_baseline[subject] = Some(now);
                next_ticks[subject] = 0;
            }
        } else if counter >= BROADCAST_PERIOD_TICKS {
            motion[subject] = Some(EntityMotion::ZeroDelta);
            next_ticks[subject] = 0;
        }
    }

    // One event per viewer, in snapshot order. `target[i]` (new) and
    // `before[i]` (old) are both ascending by id, so a two-pointer merge gives
    // spawn, remove and moves without any set or map lookup. The spawned
    // entries are also kept for the in-place write-back below.
    let mut events = Vec::new();
    let mut spawn_delta: Vec<Vec<(PlayerId, Uuid)>> = vec![Vec::new(); ids.len()];
    let mut remove_delta: Vec<Vec<PlayerId>> = vec![Vec::new(); ids.len()];
    for i in 0..ids.len() {
        let now = &target[i];
        let old = &before[i];
        let mut spawn = Vec::new();
        let mut states = Vec::new();
        let mut remove = Vec::new();
        let mut moves = Vec::new();
        // This tick's accepted swings of the subjects the viewer still sees
        // (M4.5 Шаг 11): one packet per accepted punch, in ascending subject
        // id. They are encoded before the movement packets — the punch is
        // processed at the start of the tick, the movement broadcast runs
        // later (hypothesis; the S3 trace has no move packets around the
        // swings to pin the order).
        let mut swings_now = Vec::new();
        for &subject in now {
            for _ in 0..swings[subject] {
                swings_now.push(ids[subject]);
            }
        }
        let (mut n, mut o) = (0usize, 0usize);
        while n < now.len() || o < old.len() {
            let now_id = now.get(n).map(|&j| ids[j]);
            let old_id = old.get(o).copied();
            match (now_id, old_id) {
                (Some(left), Some(right)) if left == right => {
                    let subject = now[n];
                    if matches!(game_mode[subject], 0 | 1) {
                        if let Some(previous) = broadcast_state[subject] {
                            if previous != state[subject] {
                                let old =
                                    pose_and_flags(previous.0, previous.1, previous.2, previous.3);
                                let now = pose_and_flags(
                                    state[subject].0,
                                    state[subject].1,
                                    state[subject].2,
                                    state[subject].3,
                                );
                                states.push(EntityStateUpdate {
                                    id: left,
                                    flags: now.1,
                                    sneaking: (previous.0 != state[subject].0)
                                        .then_some(state[subject].0),
                                    sprinting: (previous.1 != state[subject].1)
                                        .then_some(state[subject].1),
                                    swimming: (previous.2 != state[subject].2)
                                        .then_some(state[subject].2),
                                    pose: (old.0 != now.0).then_some(now.0),
                                });
                                next_broadcast_state[subject] = Some(state[subject]);
                            }
                        }
                    }
                    // Still visible: a move only if the subject moved.
                    if let Some(motion) = motion[now[n]] {
                        moves.push(EntityMove {
                            id: left,
                            position: position[now[n]],
                            motion,
                            game_mode: game_mode[now[n]],
                        });
                    }
                    n += 1;
                    o += 1;
                }
                (Some(left), Some(right)) if left < right => {
                    let j = now[n];
                    let record = spawn_of(&regions[owner_region[j]], ids[j], position[j]);
                    spawn_delta[i].push((left, record.uuid));
                    spawn.push(record);
                    next_baseline[j] = Some(position[j]);
                    next_broadcast_state[j] = Some(state[j]);
                    next_ticks[j] = 0;
                    n += 1;
                }
                (Some(_), Some(_)) => {
                    let gone = old[o];
                    let uuid = regions[owner_region[i]]
                        .get(ids[i])
                        .and_then(|player| player.visible().get(&gone).copied())
                        .unwrap_or_default();
                    remove.push(EntityRemove {
                        id: gone,
                        uuid,
                        left_world: !index.contains_key(&gone),
                    });
                    remove_delta[i].push(gone);
                    o += 1;
                }
                (Some(_), None) => {
                    let j = now[n];
                    let record = spawn_of(&regions[owner_region[j]], ids[j], position[j]);
                    spawn_delta[i].push((ids[j], record.uuid));
                    spawn.push(record);
                    next_baseline[j] = Some(position[j]);
                    next_broadcast_state[j] = Some(state[j]);
                    next_ticks[j] = 0;
                    n += 1;
                }
                (None, Some(_)) => {
                    let gone = old[o];
                    let uuid = regions[owner_region[i]]
                        .get(ids[i])
                        .and_then(|player| player.visible().get(&gone).copied())
                        .unwrap_or_default();
                    remove.push(EntityRemove {
                        id: gone,
                        uuid,
                        left_world: !index.contains_key(&gone),
                    });
                    remove_delta[i].push(gone);
                    o += 1;
                }
                (None, None) => break,
            }
        }
        if spawn.is_empty() && states.is_empty() && remove.is_empty() && moves.is_empty() {
            // A swing-only event still goes out (M4.5 Шаг 11).
            if swings_now.is_empty() {
                continue;
            }
        }
        events.push(StreamEntities {
            region: owner[i],
            player: ids[i],
            // The entity pass runs after the tick's own events; `u32::MAX`
            // sorts it after them inside the region (see `TickOutcome`).
            seq: u32::MAX,
            spawn,
            states,
            remove,
            moves,
            swings: swings_now,
            item_spawn: Vec::new(),
            item_remove: Vec::new(),
            item_moves: Vec::new(),
        });
    }

    // Write the new visible sets and observer-state baselines back in place:
    // drop gone entries, add newly visible UUIDs, and record only transitions
    // queued above. Stable entries are left untouched.
    for region in regions.iter_mut() {
        let region_ids: Vec<PlayerId> = region.player_ids().collect();
        for id in region_ids {
            let Some(&i) = index.get(&id) else {
                continue;
            };
            let Some(player) = region.get_mut(id) else {
                continue;
            };
            let visible = player.visible_mut();
            for gone in &remove_delta[i] {
                visible.remove(gone);
            }
            for (new_id, uuid) in &spawn_delta[i] {
                visible.insert(*new_id, *uuid);
            }
            player.set_last_broadcast(next_baseline[i]);
            player.set_ticks_since_broadcast(next_ticks[i]);
            player.set_broadcast_state(next_broadcast_state[i]);
            // One tick of head lag: what this tick carried becomes the head
            // source of the next one.
            player.set_previous_yaw(player.position().yaw);
            // The swings were snapshotted above; consumed whether or not a
            // viewer heard them — a swing without observers is simply not
            // broadcast (M4.5 Шаг 11).
            player.set_pending_swings(0);
        }
    }
    events
}

/// Computes this tick's item-visibility difference for every player and
/// updates each player's remembered visible-item set (Шаг 53a).
///
/// Items are seated in the region that owns their chunk, so they are snapshotted
/// in `(region, id)` order and sorted by id: the output order is deterministic.
/// An item is visible to a player while it is within that player's item
/// tracking radius — `min(view distance, 6 chunks)` (Шаг 73c: the vanilla item
/// entity tracks at 6 chunks = 96 blocks, independent of the view distance;
/// the chunk window still has to contain the item's chunk, so a smaller view
/// distance wins). The s50 scenario checks the composition and order of the
/// packets; the range itself is now the registry value, not a hypothesis.
///
/// The returned events carry only the `item_spawn`/`item_remove` fields; the
/// caller merges them with the player pass by viewer. Unlike the player pass
/// this one is deliberately simple (no pairwise matrix): a handful of items per
/// area does not need the O(P²) machinery.
pub(crate) fn item_visibility_pass(regions: &mut [Region]) -> Vec<StreamEntities> {
    // Snapshot every item, in (region, id) order, then by id. Besides the spawn
    // record each entry carries what a movement update needs (Шаг 54d).
    struct Snap {
        spawn: ItemSpawn,
        last: [f64; 3],
        due: bool,
        on_ground: bool,
    }
    let mut items: Vec<Snap> = Vec::new();
    for region in regions.iter() {
        for item in region.items() {
            items.push(Snap {
                spawn: ItemSpawn {
                    id: item.id,
                    uuid: item.uuid,
                    stack: item.stack.clone(),
                    pos: item.pos,
                    velocity: item.velocity,
                },
                last: item.last_update_pos,
                due: item.update_due,
                on_ground: item.on_ground,
            });
        }
    }
    items.sort_by_key(|snap| snap.spawn.id);

    // The movement updates due this tick, one per item, shared by all viewers.
    // A delta that fits `i16` (±8 blocks per axis) becomes `move_entity_pos`;
    // otherwise only the velocity goes out (the item `entity_position_sync`
    // layout is not decoded yet, 54d0b).
    let due: Vec<(i32, ItemMove)> = items
        .iter()
        .filter(|snap| snap.due)
        .map(|snap| {
            let quantize = |delta: f64| (delta * 4096.0).round();
            let dx = quantize(snap.spawn.pos[0] - snap.last[0]);
            let dy = quantize(snap.spawn.pos[1] - snap.last[1]);
            let dz = quantize(snap.spawn.pos[2] - snap.last[2]);
            let fits = [dx, dy, dz]
                .iter()
                .all(|value| *value >= -32768.0 && *value <= 32767.0);
            let position = fits.then_some([dx as i16, dy as i16, dz as i16]);
            (
                snap.spawn.id,
                ItemMove {
                    id: snap.spawn.id,
                    velocity: snap.spawn.velocity,
                    pos: snap.spawn.pos,
                    on_ground: snap.on_ground,
                    position,
                },
            )
        })
        .collect();

    // Snapshot every viewer with its radius, position and remembered set.
    let mut viewer_id: Vec<PlayerId> = Vec::new();
    let mut viewer_region: Vec<RegionId> = Vec::new();
    let mut viewer_radius: Vec<f64> = Vec::new();
    let mut viewer_pos: Vec<PlayerPos> = Vec::new();
    let mut before: Vec<BTreeSet<i32>> = Vec::new();
    for region in regions.iter() {
        for id in region.player_ids() {
            let Some(player) = region.get(id) else {
                continue;
            };
            viewer_id.push(id);
            viewer_region.push(region.id());
            viewer_radius.push(item_tracking_radius(player.view_distance()));
            viewer_pos.push(player.position());
            before.push(player.visible_items().clone());
        }
    }
    if viewer_id.is_empty() {
        return Vec::new();
    }

    let mut events = Vec::new();
    let mut now_sets: Vec<BTreeSet<i32>> = Vec::with_capacity(viewer_id.len());
    for i in 0..viewer_id.len() {
        let pose = viewer_pos[i];
        let radius = viewer_radius[i];
        let radius_sq = radius * radius;
        let mut now = BTreeSet::new();
        let mut spawn = Vec::new();
        let mut moves = Vec::new();
        for snap in &items {
            let item = &snap.spawn;
            let (dx, dy, dz) = (
                item.pos[0] - pose.x,
                item.pos[1] - pose.y,
                item.pos[2] - pose.z,
            );
            if dx * dx + dy * dy + dz * dz <= radius_sq {
                now.insert(item.id);
                if !before[i].contains(&item.id) {
                    spawn.push(item.clone());
                }
                if let Some((_, moved)) = due.iter().find(|(id, _)| *id == item.id) {
                    moves.push(*moved);
                }
            }
        }
        let remove: Vec<i32> = before[i]
            .iter()
            .copied()
            .filter(|id| !now.contains(id))
            .collect();
        if !spawn.is_empty() || !remove.is_empty() || !moves.is_empty() {
            events.push(StreamEntities {
                region: viewer_region[i],
                player: viewer_id[i],
                seq: u32::MAX,
                spawn: Vec::new(),
                states: Vec::new(),
                remove: Vec::new(),
                moves: Vec::new(),
                swings: Vec::new(),
                item_spawn: spawn,
                item_remove: remove,
                item_moves: moves,
            });
        }
        now_sets.push(now);
    }

    // Write the new sets back in place, in the same (region, id) order.
    let mut viewer_index = 0usize;
    for region in regions.iter_mut() {
        let ids: Vec<PlayerId> = region.player_ids().collect();
        for id in ids {
            let Some(player) = region.get_mut(id) else {
                continue;
            };
            let now = std::mem::take(&mut now_sets[viewer_index]);
            *player.visible_items_mut() = now;
            viewer_index += 1;
        }
        // The due updates were carried above: reset the baseline and the flag.
        let item_ids: Vec<i32> = region.items().map(|item| item.id).collect();
        for id in item_ids {
            let Some(item) = region.item_mut(id) else {
                continue;
            };
            if item.update_due {
                item.update_due = false;
                item.last_update_pos = item.pos;
            }
        }
    }
    events
}
