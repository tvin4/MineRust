//! Server-side block breaking (Шаг 13b, Шаг 14c, Шаг 16a.3).
//!
//! The client's `player_action` is what starts and finishes a dig. Шаг 16a.3
//! adds the survival timer on top: with the hardness report loaded, a start
//! records a [`DigState`](super::region::DigState), the tick advances it and
//! the observers see `block_destruction` stages (`super::dig`). The finish
//! stays the client's signal that removes the block — 16a.2 established that
//! the server never breaks by progress — but it must arrive plausibly on time
//! (see [`finish`]). Without `hardness_report` the timer stays off and the
//! client is trusted, exactly as before.
//!
//! What the client sees back is what the S3 trace records
//! (`docs/BLOCK-BREAKING.md` §1.2): every action is acknowledged with
//! `block_changed_ack` echoing its sequence; a break sends a `0xFF` crack
//! reset to the observers (timed digs only), then `level_event` (the
//! block-break effect) and `block_update` (the replacement state) to every
//! player, the digger included, and only then the ack. The break effect of the
//! **aimed** block excludes the digger (S3/S9/S14); a **cascade** part of the
//! break (Шаг 18) reaches the digger too — see [`super::break_block`].
//!
//! Шаг 18 adds two rules the S14 trace established:
//!
//! - an **instant** block (`hardness = 0`) is broken by the start itself, with
//!   no timer and no finish — the client sends only a start, the server sends
//!   the `level_event`/`block_update` and the ack;
//! - a break does not always leave air and does not always remove one block:
//!   the replacement and the cascade live in [`super::break_block`].
//!
//! In creative the start action already breaks the block (Шаг 14c): the
//! vanilla S9 trace shows the digger holding attack for ~900 ms and two
//! blocks gone, with no start/finish round trip per block. The timer and the
//! hardness rules never apply to creative.
//!
//! SOURCE: our vanilla S3 trace (`E:\MineRust-data\autotests\2026-11-14_1644\
//! mcproxy\proxy-conn-6.jsonl`), the S9 creative trace
//! (`docs/BLOCK-BREAKING.md` §1.5), the stage traces of §1.7, the S14 traces
//! of §1.12, the packet layout in `protocol` and the store in `net::store`.
//! Where the trace carries no denial case, the response is a **hypothesis**
//! and says so (see [`finish`]).

use std::sync::Arc;

use protocol::{PlayerAction, Position};
use tracing::{debug, warn};

use crate::store::ChunkStore;

use super::block_drop::DropRules;
use super::break_block;
use super::dig::{self, DigRules, PROGRESS_DIVISOR, TOOL_REQUIRED_DIVISOR};
use super::messages::{BlockAction, PlayerId, ServerMessage};
use super::region::DigState;
use super::replay::Replay;
use super::scheduler::Scheduler;

/// State id a broken block is set to when it leaves no water behind.
///
/// SOURCE: the S3 trace's `block_update` carries state varint `0`, and
/// `reports/blocks.json` gives `minecraft:air` the id `0`; the S14 trace keeps
/// the same id for short grass, leaf litter and a dandelion. The store's own
/// `is_air` classification agrees with the same report.
pub const AIR_STATE: i32 = 0;

/// Game mode id of creative.
///
/// SOURCE: `entity_packets` already encodes the creative login (the same
/// ordering across survival/creative/adventure/spectator).
pub const CREATIVE: i32 = 1;

/// Applies one `player_action` (41) for `id`.
///
/// The action is recorded on the replay journal like every other applied
/// message. A connection with no world store (`store == None`, e.g. a test
/// scheduler) is only acknowledged — nothing can change without a store.
pub(super) fn apply<W: std::io::Write>(
    scheduler: &mut Scheduler,
    replay: &mut Replay<W>,
    tick: u64,
    store: Option<&Arc<ChunkStore>>,
    rules: DigRules<'_>,
    drops: DropRules<'_>,
    action: BlockAction,
) {
    let BlockAction {
        id,
        action,
        position,
        sequence,
    } = action;
    let region_id = scheduler.region_of(id);
    replay.record(
        tick,
        region_id,
        id,
        "block_action",
        serde_json::json!({
            "action": action,
            "x": position.x,
            "y": position.y,
            "z": position.z,
            "sequence": sequence,
        }),
    );
    let Some(store) = store else {
        ack(scheduler, id, sequence);
        return;
    };
    let creative = game_mode(scheduler, id) == Some(CREATIVE);
    if creative
        && matches!(
            action,
            PlayerAction::ACTION_START | PlayerAction::ACTION_FINISH
        )
    {
        // The instant break, unchanged by the timer: a start is a finish.
        // Creative leaves no item, so the drop rules are suppressed.
        finish(
            scheduler,
            store,
            DigRules::trusting(),
            DropRules::none(),
            id,
            position,
            sequence,
        );
        return;
    }
    match action {
        PlayerAction::ACTION_START => start(scheduler, store, rules, drops, id, position, sequence),
        PlayerAction::ACTION_FINISH => {
            finish(scheduler, store, rules, drops, id, position, sequence)
        }
        PlayerAction::ACTION_ABORT => abort(scheduler, id, sequence),
        // Unknown actions only acknowledge; the traces carry no other value.
        _ => ack(scheduler, id, sequence),
    }
}

/// Starts a survival dig: an instant block is broken right away, everything
/// else starts the timer when the hardness data can describe it.
///
/// No timer starts — the action is only acknowledged, as before — when the
/// chunk is not loaded, the cell is air or water, the report is absent or does
/// not describe the state, or the block is unbreakable (`hardness < 0`; a
/// finish on it is refused by [`finish`]). A block the report marks **instant**
/// (`hardness = 0`) is removed by the start itself, exactly as the S14 trace
/// shows (Шаг 18): the client sends only a start and never a finish. A repeated
/// start on the block already timed keeps its progress, as vanilla does; a
/// start on another block first clears the old cracks.
fn start(
    scheduler: &mut Scheduler,
    store: &Arc<ChunkStore>,
    rules: DigRules<'_>,
    drops: DropRules<'_>,
    id: PlayerId,
    position: Position,
    sequence: i32,
) {
    let Some(state) = store.block(position.x, position.y, position.z) else {
        stop_dig(scheduler, id, None);
        ack(scheduler, id, sequence);
        return;
    };
    // Air and water are never dug: the client can only send such a start after
    // the block already changed (a second start of an instant break), and a
    // timer on a water source would broadcast cracks no trace shows.
    if store.is_air(state) || store.is_water(state) {
        stop_dig(scheduler, id, None);
        ack(scheduler, id, sequence);
        return;
    }
    if is_instant(rules, state) {
        // The instant break of Шаг 18: the start removes the block and
        // announces it, with no timer and no crack stages.
        stop_dig(scheduler, id, None);
        let effective = drops_for(scheduler, rules, store, state, id, drops);
        break_block::break_blocks(scheduler, store, id, position, state, effective);
        wear(scheduler, id);
        ack(scheduler, id, sequence);
        return;
    }
    let mining = store.blocks().block_name(state).map_or(
        super::tools::Mining {
            speed: 1.0,
            correct: false,
        },
        |name| scheduler.held_mining(id, name),
    );
    let Some(step) = step_per_tick(store, rules, position, mining) else {
        stop_dig(scheduler, id, None);
        ack(scheduler, id, sequence);
        return;
    };
    // Шаг 67c: vanilla also breaks on the *start* when one tick already
    // completes the block (`progress >= 1`), not only when the hardness is
    // zero: a fast tool on a soft block (e.g. 8/0.2/30 = 1.33) destroys it
    // with no crack timer, and the client sends no finish.
    if step >= 1.0 {
        stop_dig(scheduler, id, None);
        let effective = drops_for(scheduler, rules, store, state, id, drops);
        break_block::break_blocks(scheduler, store, id, position, state, effective);
        wear(scheduler, id);
        ack(scheduler, id, sequence);
        return;
    }
    if dig::current(scheduler, id).is_some_and(|dig| dig.position == position) {
        ack(scheduler, id, sequence);
        return;
    }
    dig::start(
        scheduler,
        id,
        DigState {
            position,
            progress: 0.0,
            step,
            stage: None,
            ticks: 0,
        },
    );
    ack(scheduler, id, sequence);
}

/// The drop rules a break may use (Шаг 67c).
///
/// Vanilla ties two things to the same flag (`hasCorrectToolForDrops`): the
/// `/30` divisor and whether the block drops at all. A bare hand on stone
/// therefore mines at `/100` *and* leaves nothing. A missing report keeps the
/// old trust (the drops are passed through).
fn drops_for<'a>(
    scheduler: &Scheduler,
    rules: DigRules<'_>,
    store: &ChunkStore,
    state: i32,
    id: PlayerId,
    drops: DropRules<'a>,
) -> DropRules<'a> {
    let Some(report) = rules.hardness else {
        return drops;
    };
    let Some(name) = store.blocks().block_name(state) else {
        return drops;
    };
    if report.requires_tool(state) && !scheduler.held_mining(id, name).correct {
        return DropRules::none();
    }
    drops
}

/// Whether the report marks `state` as an instant block (`hardness = 0`).
///
/// `false` when there is no report or it does not describe the state; a
/// positive hardness is timed and a negative one is unbreakable.
fn is_instant(rules: DigRules<'_>, state: i32) -> bool {
    rules.hardness.and_then(|report| report.hardness(state)) == Some(0.0)
}

/// Progress one tick of a bare-handed dig adds, or `None` when the block
/// cannot be timed (air, unloaded, missing from the report, instant or
/// unbreakable).
fn step_per_tick(
    store: &Arc<ChunkStore>,
    rules: DigRules<'_>,
    position: Position,
    mining: super::tools::Mining,
) -> Option<f32> {
    let state = store.block(position.x, position.y, position.z)?;
    if store.is_air(state) {
        return None;
    }
    let report = rules.hardness?;
    let hardness = report.hardness(state)?;
    if hardness <= 0.0 {
        // `hardness = 0` is instant (trust the finish); a negative value is
        // unbreakable and never gets a timer. A NaN hardness falls through and
        // is rejected by the finiteness check below.
        return None;
    }
    // Vanilla divides the progress by 30 when the item can harvest the block
    // and by 100 when it cannot (Шаг 17a). A block that requires no tool is
    // always harvestable; one that does needs the right tool kind (Шаг 58b).
    let can_harvest = !report.requires_tool(state) || mining.correct;
    let divisor = if can_harvest {
        PROGRESS_DIVISOR
    } else {
        TOOL_REQUIRED_DIVISOR
    };
    let step = mining.speed as f32 / hardness as f32 / divisor;
    (step.is_finite() && step > 0.0).then_some(step)
}

/// Wears the digger's held tool after a successful break and sends the
/// `container_set_slot` (Шаг 58b); a tool that reaches its max breaks (an empty
/// slot).
///
/// Creative breaks never wear the tool, and the instant (`hardness = 0`) break
/// of Шаг 18 does not either.
///
/// SOURCE: the `s63wear` vanilla trace (Шаг 63c): a survival stone break wore a
/// wooden pickaxe 5 → 6; a creative stone break left 5 → 5; a survival
/// short_grass (hardness 0) break left 5 → 5.
fn wear(scheduler: &mut Scheduler, id: PlayerId) {
    if game_mode(scheduler, id) == Some(CREATIVE) {
        return;
    }
    if let Some(message) = scheduler.wear_held_tool(id) {
        deliver(scheduler, id, message);
    }
}

/// A finish: removes the block and its cascade if the timer allows it, then
/// acknowledges.
///
/// The success path follows the trace: the `0xFF` crack reset to the
/// observers, `level_event` (the block-break effect, `data` = the state id the
/// block had before removal) — the aimed block to the observers only, a
/// cascade part to everyone (Шаг 18, [`super::break_block`]) — then
/// `block_update` of the replacement to every player (the digger included),
/// then `block_changed_ack` to the digger. The replacement — water for a
/// waterlogged or water-plant block, air otherwise — and the cascade (the
/// other `tall_seagrass` half, the kelp above) are [`super::break_block`]'s
/// (Шаг 18).
///
/// Two refusals are **hypotheses** (the traces never show one), both answered
/// with the real state to the digger so its prediction is corrected and with
/// the crack reset to the observers:
///
/// - a block the report marks unbreakable (`hardness < 0`) is never removed;
/// - a finish that arrives while the timer is more than
///   [`DigRules::tolerance_ticks`] before `1.0` (the soft tolerance of the
///   plan §6 п.8: the traces show progress 0.94…1.36 at the reset).
///
/// The time check is skipped while the digger is in a state the bare-hand
/// ground model does not describe — airborne or standing in water
/// ([`steady_state`]). The check is a *lower* bound on the elapsed time, so a
/// client that is slower there (vanilla divides its mining speed by five) would
/// pass it anyway; the skip is a safety net against the opposite error, a
/// client whose tick catch-up compresses the finish below the bound (observed
/// live in the 2026-11-17_0131 run). Trusting the client in those states is the
/// plan's option (b). The real divergence is the **stage cadence**: we keep
/// broadcasting at the ground `speed/hardness/30` while vanilla's crack is up
/// to five times slower there, and this is recorded as debt.
///
/// A finish for a block with no timed dig (no report, unknown state, instant
/// block, or a different position) falls back to the pre-16a.3 trust path.
fn finish(
    scheduler: &mut Scheduler,
    store: &Arc<ChunkStore>,
    rules: DigRules<'_>,
    drops: DropRules<'_>,
    id: PlayerId,
    position: Position,
    sequence: i32,
) {
    let Some(state) = store.block(position.x, position.y, position.z) else {
        // The chunk is not loaded (or y is outside the slots): no state
        // exists to send back, so only the ack goes out.
        stop_dig(scheduler, id, None);
        ack(scheduler, id, sequence);
        return;
    };
    if rules
        .hardness
        .is_some_and(|report| report.is_unbreakable(state))
    {
        refuse(scheduler, id, position, state, sequence);
        return;
    }
    if store.is_air(state) || store.is_water(state) {
        // Already air or water: nothing changes; the digger is told the real
        // state. Water is never dug, so such a finish is a leftover of an
        // instant break that already ran on the start (Шаг 18).
        refuse(scheduler, id, position, state, sequence);
        return;
    }
    let dig = dig::take(scheduler, id);
    if let Some(dig) = dig {
        dig::reset(scheduler, id, dig.position);
        // A dig made airborne or in water is not judged by the ground step:
        // the client is slower there, so its answer would pass anyway, but a
        // tick catch-up can also compress it below the bound (see above).
        let steady = steady_state(scheduler, id, store);
        let too_early = rules.tolerance_ticks.is_some_and(|tolerance| {
            steady && dig.position == position && dig.progress + tolerance as f32 * dig.step < 1.0
        });
        if too_early {
            debug!(
                player = id,
                x = position.x,
                y = position.y,
                z = position.z,
                progress = dig.progress,
                ticks = dig.ticks,
                "finish refused: the timer is not at the expected time"
            );
            deliver(
                scheduler,
                id,
                ServerMessage::BlockUpdate { position, state },
            );
            ack(scheduler, id, sequence);
            return;
        }
    }
    let effective = drops_for(scheduler, rules, store, state, id, drops);
    break_block::break_blocks(scheduler, store, id, position, state, effective);
    wear(scheduler, id);
    ack(scheduler, id, sequence);
}

/// Whether the digger is in the state the bare-hand ground model describes:
/// on the ground and not standing in water.
///
/// Vanilla's `Player.getDestroySpeed` divides the mining speed by five while
/// the player is airborne and again while it is in water, so a dig there takes
/// up to `5 × 30·hardness` ticks. The five vanilla digs of 2026-11-14 are all
/// on dry ground (`docs/BLOCK-BREAKING.md` §1.7), so no trace measures that
/// penalty yet. A slower dig passes the lower-bound check by itself; skipping
/// it in those states (plan §6 п.8, option b) protects against a client tick
/// catch-up that compresses the finish. The stages still follow the ground
/// cadence, which is the actual **debt**, not parity.
///
/// The state comes from the last movement packet the client sent
/// ([`PlayerPos::on_ground`](super::region::PlayerPos::on_ground)) and the
/// store's fluid surface at the feet ([`ChunkStore::feet_in_water`]) — the same
/// pair the swimming gate uses. A player missing from the regions (already
/// disconnected) counts as steady, so the check stays on; the dig is dropped
/// with the player anyway.
fn steady_state(scheduler: &Scheduler, id: PlayerId, store: &ChunkStore) -> bool {
    let position = scheduler
        .region_of(id)
        .and_then(|region| scheduler.region(region))
        .and_then(|region| region.get(id))
        .map(|player| player.position());
    let Some(position) = position else {
        return true;
    };
    position.on_ground()
        && !store.feet_in_water(
            position.x.floor() as i32,
            position.y,
            position.z.floor() as i32,
        )
}

/// Aborts the survival dig: clears the cracks and acknowledges.
///
/// The trace shows no abort packet itself (its value `0x02` is inferred), but
/// the reset `0xFF` on an interrupted dig is traced (§1.7).
fn abort(scheduler: &mut Scheduler, id: PlayerId, sequence: i32) {
    stop_dig(scheduler, id, None);
    ack(scheduler, id, sequence);
}

/// Stops any dig `id` was timing and clears its cracks on the observers.
///
/// `keep` names the block a repeated start continues: only the *other* block's
/// cracks are cleared.
fn stop_dig(scheduler: &mut Scheduler, id: PlayerId, keep: Option<Position>) {
    if let Some(dig) = dig::take(scheduler, id) {
        if Some(dig.position) != keep {
            dig::reset(scheduler, id, dig.position);
        }
    }
}

/// Refuses a finish: clears the cracks, sends the real state to the digger and
/// acknowledges. The observers get nothing but the reset — they never saw the
/// block change.
fn refuse(scheduler: &mut Scheduler, id: PlayerId, position: Position, state: i32, sequence: i32) {
    stop_dig(scheduler, id, None);
    deliver(
        scheduler,
        id,
        ServerMessage::BlockUpdate { position, state },
    );
    ack(scheduler, id, sequence);
}

/// The player's game mode, `None` for an id outside the regions.
fn game_mode(scheduler: &Scheduler, id: PlayerId) -> Option<i32> {
    scheduler
        .regions()
        .iter()
        .find(|region| region.player_ids().any(|player| player == id))
        .and_then(|region| region.get(id))
        .map(|player| player.game_mode())
}

/// Sends one `block_changed_ack` to the digger.
fn ack(scheduler: &mut Scheduler, id: PlayerId, sequence: i32) {
    deliver(scheduler, id, ServerMessage::BlockChangedAck { sequence });
}

/// Delivers one message with the shared tick policy, warning on a kick.
///
/// Shared with [`super::break_block`], which announces a broken block's
/// `level_event` and replacement `block_update` the same way.
pub(super) fn deliver(scheduler: &mut Scheduler, id: PlayerId, message: ServerMessage) {
    if let Some(kick) = scheduler.deliver(id, message) {
        warn!(
            player = kick.id,
            reason = kick.reason.message(),
            "kicking a slow player"
        );
    }
}
