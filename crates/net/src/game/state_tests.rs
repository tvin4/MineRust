//! Tests of the player state step 8 adds: input flags (sneak/sprint), swing
//! events and the head yaw, all socket-free (the slot is driven directly).

use std::sync::Arc;

use protocol::Position;

use super::messages::{MoveKind, MoveSlot, MoveState, PlayerConnection, PlayerJoin};
use super::{KickFlag, MoveUpdate, Player, Region, SINGLE_REGION};

/// A player with a fresh slot, registered in a region and teleported acked.
fn player(slot: &Arc<MoveSlot>) -> Player {
    let (outbound, _receiver) = tokio::sync::mpsc::channel(4);
    let join = PlayerJoin {
        id: 7,
        name: "state-test".to_owned(),
        view_distance: 10,
        spawn: Position::default(),
        game_mode: 0,
        op_level: 0,
        pose: None,
        health: 20.0,
        food: 20,
        saturation: 5.0,
        saved_inventory: Vec::new(),
        connection: PlayerConnection {
            outbound,
            kick: Arc::new(KickFlag::default()),
            last_move: Arc::clone(slot),
        },
    };
    let mut player = Player::new(join);
    player.confirm_teleport();
    player
}

/// The `player_input` byte drives sneak, the `player_command` action drives
/// sprint (Шаг 15): the two sources land in the player state independently.
#[test]
fn the_input_byte_sets_sneak_and_the_command_sets_sprint() {
    let slot = Arc::new(MoveSlot::default());
    let mut player = player(&slot);
    assert!(!player.sneak());
    assert!(!player.sprint());

    player.apply_input(protocol::PlayerInput::SNEAK);
    assert!(player.sneak());
    assert!(!player.sprint());

    // The sprint key bit alone does not set the flag (Шаг 15): the vanilla
    // server keeps sprinting after the key release until the stop action.
    player.apply_input(protocol::PlayerInput::SNEAK | protocol::PlayerInput::SPRINT);
    assert!(player.sneak());
    assert!(!player.sprint());

    player.apply_command(true);
    assert!(player.sprint());
    player.apply_command(false);
    assert!(!player.sprint());

    player.apply_input(0);
    assert!(!player.sneak());
    assert!(!player.sprint());
}

/// The slot keeps the newest input byte and the swing count independently of
/// movement: a tick without movement still applies them.
#[test]
fn the_slot_stores_input_and_swings_beside_movement() {
    let slot = Arc::new(MoveSlot::default());
    slot.store_input(protocol::PlayerInput::SNEAK);
    slot.store_swing();
    slot.store_swing();
    // A newer input byte wins, the swings accumulate.
    slot.store_input(protocol::PlayerInput::SPRINT);

    assert_eq!(slot.take_input(), Some(protocol::PlayerInput::SPRINT));
    assert_eq!(
        slot.take_input(),
        None,
        "the input entry is empty after take"
    );
    assert_eq!(slot.take_swings(), 2);
    assert_eq!(slot.take_swings(), 0, "the swing count is reset");
    assert_eq!(slot.take(), None, "movement is untouched by input/swings");
}

/// The `player_command` sprint toggle is its own slot entry (Шаг 15): it
/// survives unrelated packets, the newest action wins and it is taken once.
#[test]
fn the_slot_stores_the_sprint_command_separately() {
    let slot = Arc::new(MoveSlot::default());
    slot.store_input(protocol::PlayerInput::SNEAK);
    slot.store_command(true);
    slot.store(MoveState {
        kind: MoveKind::Pos,
        payload: Vec::new(),
    });
    slot.store_command(false); // a newer action wins

    assert_eq!(slot.take_command(), Some(false));
    assert_eq!(
        slot.take_command(),
        None,
        "the command entry is empty after take"
    );
    assert_eq!(slot.take_input(), Some(protocol::PlayerInput::SNEAK));
    assert!(
        slot.take().is_some(),
        "movement is untouched by the command"
    );
}

/// A movement packet does not swallow the pending input or swings (the
/// three categories are separate entries of the same slot).
#[test]
fn movement_does_not_swallow_the_other_categories() {
    let slot = Arc::new(MoveSlot::default());
    slot.store(MoveState {
        kind: MoveKind::Pos,
        payload: Vec::new(),
    });
    slot.store_input(protocol::PlayerInput::SPRINT);
    slot.store_swing();

    assert!(slot.take().is_some(), "the movement is still there");
    assert_eq!(slot.take_input(), Some(protocol::PlayerInput::SPRINT));
    assert_eq!(slot.take_swings(), 1);
}

/// The head yaw follows the body yaw: no separate head source is
/// established, so a rotation movement updates both together.
#[test]
fn the_head_yaw_follows_the_body_yaw() {
    let slot = Arc::new(MoveSlot::default());
    let mut player = player(&slot);
    let update = MoveUpdate {
        x: None,
        y: None,
        z: None,
        yaw: Some(30.0),
        pitch: Some(-10.0),
        flags: 0,
    };
    player.apply_move(&update);
    let position = player.position();
    assert_eq!(position.yaw, 30.0);
    assert_eq!(position.head_yaw, 30.0, "the head follows the body");
    assert_eq!(position.pitch, -10.0);
}

/// The tick applies input and swings even when no movement packet arrived
/// (the region loop drains every category of the slot).
#[test]
fn the_tick_applies_input_without_movement() {
    let mut region = Region::new(SINGLE_REGION);
    let slot = Arc::new(MoveSlot::default());
    let (outbound, _receiver) = tokio::sync::mpsc::channel(4);
    let join = PlayerJoin {
        id: 3,
        name: "tick-test".to_owned(),
        view_distance: 10,
        spawn: Position::default(),
        game_mode: 0,
        op_level: 0,
        pose: None,
        health: 20.0,
        food: 20,
        saturation: 5.0,
        saved_inventory: Vec::new(),
        connection: PlayerConnection {
            outbound,
            kick: Arc::new(KickFlag::default()),
            last_move: Arc::clone(&slot),
        },
    };
    region.insert(join);
    region
        .get_mut(3)
        .expect("the player is registered")
        .confirm_teleport();

    slot.store_input(protocol::PlayerInput::SNEAK);
    slot.store_command(true);
    slot.store_swing();
    let outcome = region.tick(0, std::time::Instant::now(), super::RegionGrid::new(2));
    assert!(outcome.moves.is_empty(), "no movement was sent");

    let player = region.get(3).expect("the player is registered");
    assert!(player.sneak());
    assert!(player.sprint());
    // The punch of this tick was accepted: the swing is queued for the
    // visibility pass broadcast (M4.5 Шаг 11).
    assert_eq!(player.pending_swings(), 1);
    assert!(player.swinging());
}

/// Three punches in one tick all count as "just started": the rule accepts
/// every one of them (`swing_time < 0` after the first accept).
#[test]
fn three_punches_in_one_tick_produce_three_swings() {
    let slot = Arc::new(MoveSlot::default());
    let mut player = player(&slot);
    assert_eq!(player.apply_punches(3), 3);
    assert_eq!(player.pending_swings(), 3);
    assert!(player.swinging());
    assert_eq!(player.swing_time(), -1);
}

/// A punch during a young swing is dropped: the timer must reach
/// [`super::SWING_THRESHOLD_TICKS`] first.
#[test]
fn a_punch_during_a_young_swing_is_dropped() {
    let slot = Arc::new(MoveSlot::default());
    let mut player = player(&slot);
    assert_eq!(player.apply_punches(1), 1, "the first punch starts a swing");
    for expected in 0..super::SWING_THRESHOLD_TICKS {
        player.advance_swing();
        assert_eq!(player.swing_time(), expected);
        assert_eq!(
            player.apply_punches(1),
            0,
            "swing_time {expected} is below the threshold"
        );
    }
    // At the threshold the next punch is accepted again.
    player.advance_swing();
    assert_eq!(player.apply_punches(1), 1);
}

/// After the swing timer completes the swing ends and a punch is accepted
/// again without any threshold delay.
///
/// The timer starts at `-1` on the accept tick, so the reset at
/// [`super::SWING_DURATION_TICKS`] lands one advance later: the swing covers
/// the six ticks after the accept.
#[test]
fn a_punch_is_accepted_again_after_the_swing_ends() {
    let slot = Arc::new(MoveSlot::default());
    let mut player = player(&slot);
    assert_eq!(player.apply_punches(1), 1);
    for tick in 0..super::SWING_DURATION_TICKS {
        player.advance_swing();
        assert_eq!(
            player.swing_time(),
            tick,
            "the timer runs from 0 after the -1 start"
        );
    }
    // The next advance reaches the duration and resets the swing.
    player.advance_swing();
    assert!(!player.swinging(), "the swing ended when the timer reset");
    assert_eq!(player.swing_time(), 0, "the timer reset with the swing");
    assert_eq!(player.apply_punches(1), 1, "accepted immediately again");
}

/// The 22 `punch` moments of the vanilla S3 trace, run through the tick
/// model (phase 39.5 ms, delay 0, threshold 3), reproduce the observed
/// cluster structure `[1, 1, 1, 3, 3, 1, 1]` — 11 swings out of 22 punches.
///
/// The rule itself is a vanilla-memory hypothesis the trace confirms; the
/// threshold is **не определено трейсом** (3 and 4 both fit). Times are
/// relative to the first packet of A's connection, in ms; the model script
/// is `tools/trace-analyze/m45-step11-swing-model.py`.
// SOURCE: vanilla S3 trace (E:\\MineRust-data\\autotests\\2026-11-14_1644,
// mcproxy/proxy-conn-6.jsonl, 22 `punch` packets).
#[test]
fn the_s3_trace_punches_reproduce_the_cluster_structure() {
    const PUNCH_MS: [f64; 22] = [
        38579.1571, 39232.4664, 39880.8213, 40977.9975, 40979.1422, 41009.1126, 41084.9494,
        41085.2034, 41235.6302, 41236.3272, 41244.3545, 41278.7097, 41329.8760, 41383.9416,
        41430.5807, 41481.4416, 41527.0474, 41580.2678, 41624.9255, 41678.3446, 41732.5484,
        41781.4687,
    ];
    const PHASE_MS: f64 = 39.5;
    const TICK_MS: f64 = 50.0;

    // The punch moments mapped onto the tick grid, ascending.
    let first = ((PUNCH_MS[0] + PHASE_MS) / TICK_MS).floor() as i64;
    let last = ((PUNCH_MS[PUNCH_MS.len() - 1] + PHASE_MS) / TICK_MS).floor() as i64;
    let mut per_tick = vec![0u32; (last - first + 1) as usize];
    for punch in PUNCH_MS {
        let index = ((punch + PHASE_MS) / TICK_MS).floor() as i64 - first;
        per_tick[index as usize] += 1;
    }

    // The tick model: every tick runs, punch or not; the packets of the
    // tick are processed before the swing timer advances.
    let slot = Arc::new(MoveSlot::default());
    let mut player = player(&slot);
    let mut clusters: Vec<u32> = Vec::new();
    for count in per_tick {
        let accepted = player.apply_punches(count);
        if accepted > 0 {
            clusters.push(accepted);
        }
        player.advance_swing();
    }
    assert_eq!(clusters, vec![1, 1, 1, 3, 3, 1, 1], "accepted per tick");
    let total: u32 = clusters.iter().sum();
    assert_eq!(total, 11, "11 swings out of 22 punches");
}

/// A scheduler with one survival player at the default spawn, plus the
/// player's outbound receiver.
fn scheduler_with_player() -> (
    super::Scheduler,
    tokio::sync::mpsc::Receiver<super::ServerMessage>,
) {
    let slot = Arc::new(MoveSlot::default());
    let (outbound, receiver) = tokio::sync::mpsc::channel(64);
    let join = PlayerJoin {
        id: 1,
        name: "death-test".to_owned(),
        view_distance: 10,
        spawn: Position::default(),
        game_mode: 0,
        op_level: 0,
        pose: None,
        health: 20.0,
        food: 20,
        saturation: 5.0,
        saved_inventory: Vec::new(),
        connection: PlayerConnection {
            outbound,
            kick: Arc::new(KickFlag::default()),
            last_move: slot,
        },
    };
    let mut scheduler = super::Scheduler::new(vec![Region::new(SINGLE_REGION)]);
    scheduler.insert_player(join);
    scheduler.confirm_teleport(1);
    (scheduler, receiver)
}

/// Applies an airborne fall of `height` blocks starting at `from_y`, ending
/// with the `on_ground` packet the server reads as a landing.
fn air_fall(scheduler: &mut super::Scheduler, from_y: f64, height: f64) {
    let player = scheduler
        .region_mut(SINGLE_REGION)
        .expect("the region")
        .get_mut(1)
        .expect("the player");
    // Start at the fall height without letting the jump count as a fall.
    player.teleport(0.5, from_y, 0.5);
    player.apply_move(&MoveUpdate {
        x: Some(0.5),
        y: Some(from_y),
        z: Some(0.5),
        yaw: None,
        pitch: None,
        flags: 0,
    });
    let mut y = from_y;
    while y > from_y - height {
        y -= 1.0;
        player.apply_move(&MoveUpdate {
            x: None,
            y: Some(y),
            z: None,
            yaw: None,
            pitch: None,
            flags: 0,
        });
    }
    player.apply_move(&MoveUpdate {
        x: None,
        y: Some(y),
        z: None,
        yaw: None,
        pitch: None,
        flags: MoveUpdate::ON_GROUND,
    });
}

/// Fall damage is `ceil(distance - 3)`. SOURCE: the s59fall trace (heights
/// 4/5/6/7/8/10/13/20 gave 1/2/3/4/5/7/10/17).
#[test]
fn fall_damage_is_ceil_distance_minus_three() {
    let (mut scheduler, _receiver) = scheduler_with_player();
    air_fall(&mut scheduler, 220.0, 20.0);
    scheduler.tick(1, std::time::Instant::now());
    assert_eq!(
        scheduler.player(1).expect("the player").health(),
        3.0,
        "20 blocks: 17 damage from full health"
    );
    assert!(!scheduler.player(1).expect("the player").is_dead());

    scheduler
        .region_mut(SINGLE_REGION)
        .expect("the region")
        .get_mut(1)
        .expect("the player")
        .set_health(20.0);
    air_fall(&mut scheduler, 10.0, 4.0);
    scheduler.tick(2, std::time::Instant::now());
    assert_eq!(
        scheduler.player(1).expect("the player").health(),
        19.0,
        "4 blocks: 1 damage"
    );
}

/// A lethal fall reaches health 0, marks the player dead and records the
/// death position for the respawn packet.
#[test]
fn a_lethal_fall_kills_the_player() {
    let (mut scheduler, _receiver) = scheduler_with_player();
    air_fall(&mut scheduler, 250.0, 30.0);
    scheduler.tick(1, std::time::Instant::now());
    let player = scheduler.player(1).expect("the player");
    assert_eq!(player.health(), 0.0);
    assert!(player.is_dead());
    assert_eq!(
        player.death_position(),
        Some(Position { x: 0, y: 220, z: 0 })
    );
}

/// `respawn` clears the death, restores the fresh vitals and moves the player
/// to the spawn block's centre.
#[test]
fn respawn_restores_the_vitals_and_the_spawn() {
    let (mut scheduler, _receiver) = scheduler_with_player();
    scheduler.damage_player(1, 30.0);
    assert!(scheduler.player(1).expect("the player").is_dead());

    scheduler.respawn(1);
    let player = scheduler.player(1).expect("the player");
    assert_eq!(player.health(), 20.0);
    assert_eq!(player.food(), 20);
    assert!(!player.is_dead());
    let position = player.position();
    assert_eq!((position.x, position.y, position.z), (0.5, 0.0, 0.5));
}

/// `keep_inventory = true` keeps the stacks and spawns no dropped item.
#[test]
fn keep_inventory_keeps_the_items_on_death() {
    let (mut scheduler, _receiver) = scheduler_with_player();
    scheduler.set_keep_inventory(true);
    scheduler
        .region_mut(SINGLE_REGION)
        .expect("the region")
        .get_mut(1)
        .expect("the player")
        .inventory_mut()
        .set_creative(36, protocol::ItemStack::new(1, 3));

    scheduler.damage_player(1, 30.0);
    let player = scheduler.player(1).expect("the player");
    assert!(!player.inventory().slots()[36].is_empty());
    assert_eq!(
        scheduler
            .region(SINGLE_REGION)
            .expect("the region")
            .item_count(),
        0
    );
    scheduler.respawn(1);
    assert!(!scheduler.player(1).expect("the player").inventory().slots()[36].is_empty());
}

/// Without `keep_inventory` the death empties the inventory and spawns the
/// stacks as items with `PickupDelay 40`. SOURCE: s33/s59fall death drops.
#[test]
fn a_death_drops_the_inventory_with_pickup_delay_40() {
    let (mut scheduler, _receiver) = scheduler_with_player();
    scheduler
        .region_mut(SINGLE_REGION)
        .expect("the region")
        .get_mut(1)
        .expect("the player")
        .inventory_mut()
        .set_creative(36, protocol::ItemStack::new(1, 3));

    scheduler.damage_player(1, 30.0);
    let player = scheduler.player(1).expect("the player");
    assert!(player.inventory().slots()[36].is_empty());
    let region = scheduler.region(SINGLE_REGION).expect("the region");
    assert_eq!(region.item_count(), 1);
    let dropped = region.items().next().expect("the dropped stack");
    assert_eq!(dropped.stack.count, 3);
    assert_eq!(dropped.pickup_delay, 40);
}

/// The death broadcasts the recorded `death.attack.generic` line (Шаг 60b).
#[test]
fn a_death_sends_the_death_message() {
    let (mut scheduler, mut receiver) = scheduler_with_player();
    scheduler.damage_player(1, 30.0);
    let mut saw = false;
    while let Ok(message) = receiver.try_recv() {
        if let super::ServerMessage::SystemChat(line) = message {
            if format!("{:?}", line.component).contains("death.attack.generic") {
                saw = true;
            }
        }
    }
    assert!(saw, "the death message is sent");
}

/// The hazard cadence is 10 ticks and the fire timer is capped at 300
/// (Шаг 64b).
#[test]
fn the_hazard_cadence_and_fire_timer() {
    let (mut scheduler, _receiver) = scheduler_with_player();
    let player = scheduler
        .region_mut(SINGLE_REGION)
        .expect("the region")
        .get_mut(1)
        .expect("the player");
    let mut due = 0;
    for _ in 0..10 {
        if player.hazard_due() {
            due += 1;
        }
    }
    assert_eq!(due, 1, "one application per ten ticks");
    player.set_fire_ticks(500);
    assert_eq!(player.fire_ticks(), 300, "lava's 15 s cap");
    player.set_fire_ticks(-5);
    assert_eq!(player.fire_ticks(), 0, "never negative");
}

/// A lava death names `death.attack.lava` (Шаг 64b).
#[test]
fn a_lava_death_names_the_lava_key() {
    let (mut scheduler, mut receiver) = scheduler_with_player();
    scheduler.damage_player_with(1, 30.0, "death.attack.lava");
    let mut saw = false;
    while let Ok(message) = receiver.try_recv() {
        if let super::ServerMessage::SystemChat(line) = message {
            if format!("{:?}", line.component).contains("death.attack.lava") {
                saw = true;
            }
        }
    }
    assert!(saw, "the death message carries the lava key");
}

/// `respawn` clears the fire timer, so a lava death does not keep burning the
/// fresh player (Шаг 64b).
#[test]
fn respawn_clears_the_fire_timer() {
    let (mut scheduler, _receiver) = scheduler_with_player();
    scheduler
        .region_mut(SINGLE_REGION)
        .expect("the region")
        .get_mut(1)
        .expect("the player")
        .set_fire_ticks(200);
    scheduler.damage_player(1, 30.0);
    scheduler.respawn(1);
    assert_eq!(
        scheduler.player(1).expect("the player").fire_ticks(),
        0,
        "the fire timer is cleared on respawn"
    );
}

/// `respawn` reports the configured hashed seed and asks for the chunk window
/// to be re-sent (Шаги 60a/60c).
#[test]
fn respawn_reports_the_seed_and_resyncs_the_chunks() {
    let (mut scheduler, mut receiver) = scheduler_with_player();
    scheduler.set_hashed_seed(0x0413_9124_5135_54E1);
    scheduler.damage_player(1, 30.0);
    while receiver.try_recv().is_ok() {}

    scheduler.respawn(1);
    let mut seed = None;
    let mut resync = false;
    while let Ok(message) = receiver.try_recv() {
        match message {
            super::ServerMessage::Respawn(packet) => seed = Some(packet.seed),
            super::ServerMessage::ResyncChunks { .. } => resync = true,
            _ => {}
        }
    }
    assert_eq!(seed, Some(0x0413_9124_5135_54E1));
    assert!(resync, "the respawn asks for the chunk window again");
}
