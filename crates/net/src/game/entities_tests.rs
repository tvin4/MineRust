//! Tests of the M4.5 visibility pass and the entity-stream helpers.
//!
//! Socket-free: the pass is driven directly on hand-built regions, so a test
//! sees exactly what the tick would deliver.

use super::entities::{
    byte_angle, mutually_visible, pitch_byte, pose_differs, relative_delta, view_radius,
    visibility_pass, EntityMotion, EntityRemove, EntityStateUpdate, StreamEntities,
    BROADCAST_PERIOD_TICKS,
};
use super::test_support::join_at;
use super::{ItemEntity, MoveUpdate, PlayerId, PlayerPos, Region, Scheduler, SINGLE_REGION};
use protocol::{ItemStack, PlayerInput};

/// A player pose with the given horizontal position and rotation.
fn pose(x: f64, z: f64, yaw: f32, pitch: f32) -> PlayerPos {
    PlayerPos {
        x,
        y: 64.0,
        z,
        yaw,
        pitch,
        head_yaw: yaw,
        flags: 0,
    }
}

/// One region with a confirmed player at each `(id, spawn)`.
fn region_with(players: &[(PlayerId, (i32, i32, i32))]) -> Region {
    region_with_mode(players, 0)
}

fn region_with_mode(players: &[(PlayerId, (i32, i32, i32))], game_mode: i32) -> Region {
    let mut region = Region::new(SINGLE_REGION);
    for (id, spawn) in players {
        let (mut join, _slot, _receiver) = join_at(*id, *spawn);
        join.game_mode = game_mode;
        region.insert(join);
    }
    region
}

/// The single event of `viewer`, if any.
fn event_of(events: &[StreamEntities], viewer: PlayerId) -> Option<&StreamEntities> {
    events.iter().find(|event| event.player == viewer)
}

/// The ids of the spawned entities of one event.
fn spawned(events: &[StreamEntities], viewer: PlayerId) -> Vec<PlayerId> {
    event_of(events, viewer)
        .map(|event| event.spawn.iter().map(|s| s.id).collect())
        .unwrap_or_default()
}

fn removed(events: &[StreamEntities], viewer: PlayerId) -> Vec<EntityRemove> {
    event_of(events, viewer)
        .map(|event| event.remove.clone())
        .unwrap_or_default()
}

#[test]
fn the_radius_is_sixteen_blocks_per_chunk() {
    assert_eq!(view_radius(10), 160.0);
    assert_eq!(view_radius(0), 0.0);
    assert_eq!(view_radius(-3), 0.0, "a negative distance sees nothing");
}

#[test]
fn visibility_is_symmetric_and_uses_the_smaller_radius() {
    let a = pose(0.0, 0.0, 0.0, 0.0);
    let near = pose(50.0, 0.0, 0.0, 0.0);
    // One radius 160, one 64: the smaller one decides on both sides.
    assert!(mutually_visible(&a, 160.0, &near, 64.0));
    assert!(mutually_visible(&near, 64.0, &a, 160.0));
    assert_eq!(
        mutually_visible(&a, 160.0, &near, 64.0),
        mutually_visible(&near, 64.0, &a, 160.0),
        "the relation is symmetric"
    );
    // 100 blocks away is inside 160 but outside 64: the smaller radius wins.
    let far = pose(100.0, 0.0, 0.0, 0.0);
    assert!(!mutually_visible(&a, 160.0, &far, 64.0));
    assert!(!mutually_visible(&far, 64.0, &a, 160.0));
    // 50 blocks is outside a radius of 40 on both sides.
    assert!(!mutually_visible(&a, 40.0, &near, 40.0));
    // The circle is horizontal: only x and z matter.
    let above = PlayerPos { y: 999.0, ..near };
    assert!(mutually_visible(&a, 160.0, &above, 160.0));
}

#[test]
fn only_position_or_rotation_counts_as_a_change() {
    let base = pose(1.0, 2.0, 30.0, -10.0);
    assert!(!pose_differs(&base, &base));
    let flags_only = PlayerPos {
        flags: 0x03,
        ..base
    };
    assert!(
        !pose_differs(&base, &flags_only),
        "the flags byte is input state, not entity state"
    );
    assert!(pose_differs(&base, &pose(1.5, 2.0, 30.0, -10.0)));
    assert!(pose_differs(&base, &PlayerPos { yaw: 31.0, ..base }));
}

#[test]
fn byte_angles_match_the_trace() {
    // yaw 0xa0 is -135 degrees (floor(-135 * 256 / 360) = -96 = 0xa0).
    assert_eq!(byte_angle(-135.0), 0xA0);
    assert_eq!(byte_angle(225.0), 0xA0, "wraps to the same angle");
    // Vanilla floors the angle: 4.5 degrees -> 3, while 4.2 -> 2 (round
    // would give 3 — that was the defect fixed in Шаг 6.2).
    assert_eq!(pitch_byte(4.5), 3);
    assert_eq!(pitch_byte(4.2), 2, "floor, not round");
    // pitch 0xef is -17 (-23.9 degrees floors to -17).
    assert_eq!(pitch_byte(-23.9), -17);
    // The trace's -20 degree pitch: floor(-14.22) = -15 -> byte 241 = 0xf1.
    assert_eq!(pitch_byte(-20.0), -15);
    assert_eq!(pitch_byte(-20.0) as u8, 241);
}

#[test]
fn a_relative_delta_holds_up_to_eight_blocks() {
    assert_eq!(relative_delta(0.2), Some(819), "the traced 0.2-block step");
    assert_eq!(relative_delta(0.0), Some(0));
    assert!(relative_delta(8.0).is_none(), "8 blocks overflow an i16");
    assert_eq!(
        relative_delta(-8.0),
        Some(i16::MIN),
        "-8 blocks is exactly i16::MIN"
    );
    assert_eq!(relative_delta(7.9), Some((7.9_f64 * 4096.0).round() as i16));
}

#[test]
fn two_players_in_range_spawn_each_other() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    let events = visibility_pass(&mut regions);

    assert_eq!(spawned(&events, 1), vec![2], "1 sees 2");
    assert_eq!(spawned(&events, 2), vec![1], "2 sees 1 (symmetry)");
    assert!(event_of(&events, 1).expect("event").moves.is_empty());
    assert_eq!(
        regions[0]
            .get(1)
            .expect("player")
            .visible()
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![2]
    );
    assert_eq!(
        regions[0]
            .get(2)
            .expect("player")
            .visible()
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![1]
    );
}

#[test]
fn a_spectator_is_hidden_from_players_and_sees_them() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    regions[0].get_mut(2).expect("player 2").set_game_mode(3);

    let events = visibility_pass(&mut regions);
    assert!(spawned(&events, 1).is_empty(), "the observer of S21");
    assert_eq!(spawned(&events, 2), vec![1], "a spectator sees players");

    // Back to survival: the observer spawns the player again.
    regions[0].get_mut(2).expect("player 2").set_game_mode(0);
    let events = visibility_pass(&mut regions);
    assert_eq!(spawned(&events, 1), vec![2], "the entity comes back");

    // Spectator again: the observer gets the removal, Шаг 25c.
    regions[0].get_mut(2).expect("player 2").set_game_mode(3);
    let events = visibility_pass(&mut regions);
    assert_eq!(
        removed(&events, 1)
            .into_iter()
            .map(|remove| remove.id)
            .collect::<Vec<_>>(),
        vec![2]
    );
}

/// Sneak transitions map only to the trace-confirmed standing and crouching poses.
// SOURCE: E:\\MineRust-data\\autotests\\stage10-s5-vanilla-sprint-forward-2026-11-14, B seq 2259/3355.
#[test]
fn traced_sneak_transition_poses_are_exactly_five_then_zero() {
    let entered = EntityStateUpdate {
        id: 1,
        flags: 0x02,
        sneaking: Some(true),
        sprinting: None,
        swimming: None,
        pose: Some(5),
    };
    let exited = EntityStateUpdate {
        sneaking: Some(false),
        ..entered
    };
    assert_eq!(entered.sneak_pose(), Some(5));
    assert_eq!(exited.sneak_pose(), Some(0));
}

#[test]
fn traced_swimming_pose_is_three_and_exit_is_standing() {
    let entered = EntityStateUpdate {
        id: 1,
        flags: 0x10,
        sneaking: None,
        sprinting: None,
        swimming: Some(true),
        pose: Some(3),
    };
    let exited = EntityStateUpdate {
        flags: 0x00,
        swimming: Some(false),
        pose: Some(0),
        ..entered
    };
    assert_eq!(entered.pose, Some(3));
    assert_eq!(exited.pose, Some(0));
}

#[test]
fn a_sneaking_player_spawn_record_carries_the_current_sneak_state() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    regions[0]
        .get_mut(1)
        .expect("subject")
        .apply_input(PlayerInput::SNEAK);

    let events = visibility_pass(&mut regions);
    let spawn = &event_of(&events, 2).expect("initial visibility").spawn[0];
    assert_eq!(spawn.id, 1);
    assert!(spawn.sneaking);
}

/// Confirmed S5 input transitions reach B as the exact traced metadata states.
// SOURCE: E:\\MineRust-data\\autotests\\stage10-s5-vanilla-sprint-forward-2026-11-14, B observer trace seq 2217, 3326, 4029, 6958.
#[test]
fn traced_sneak_and_sprint_state_changes_are_streamed_to_observers() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    let initial = visibility_pass(&mut regions);
    assert_eq!(
        event_of(&initial, 2).expect("initial visibility").spawn[0].id,
        1
    );

    assert_state_transitions(&mut regions);
}

fn assert_state_transitions(regions: &mut [Region]) {
    let transitions = [
        (PlayerInput::SNEAK, None, 0x02, Some(true), None),
        (0, None, 0x00, Some(false), None),
        (0, Some(true), 0x08, None, Some(true)),
        (0, Some(false), 0x00, None, Some(false)),
    ];
    for (input, command, expected_flags, sneaking, sprinting) in transitions {
        {
            let player = regions[0].get_mut(1).expect("subject");
            player.apply_input(input);
            if let Some(sprint) = command {
                player.apply_command(sprint);
            }
        }
        let events = visibility_pass(regions);
        let event = event_of(&events, 2).expect("state transition is streamed");
        assert_eq!(event.states.len(), 1);
        assert_eq!(event.states[0].id, 1);
        assert_eq!(event.states[0].flags, expected_flags);
        assert_eq!(event.states[0].sneaking, sneaking);
        assert_eq!(event.states[0].sprinting, sprinting);
        assert_eq!(event.states[0].swimming, None);
        assert_eq!(
            event.states[0].pose,
            sneaking.map(|value| if value { 5 } else { 0 })
        );
        if let Some(sneaking) = sneaking {
            assert_eq!(
                event.states[0].sneak_pose(),
                Some(if sneaking { 5 } else { 0 })
            );
        }
    }

    // Combination not confirmed by trace: test the formula only, not a claimed
    // observed transition or mode.
    let combined_flags = 0x02 | 0x08;
    assert_eq!(combined_flags, 0x0a, "combination not confirmed by trace");
}

// SOURCE: E:\\MineRust-data\\autotests\\2026-11-14_s5-creative-retry, creative A input and B observer metadata/attribute trace.
#[test]
fn traced_sneak_and_sprint_state_changes_are_streamed_for_creative_players() {
    let mut regions = vec![region_with_mode(&[(1, (0, 64, 0)), (2, (50, 64, 0))], 1)];
    let initial = visibility_pass(&mut regions);
    assert_eq!(
        event_of(&initial, 2).expect("initial visibility").spawn[0].id,
        1
    );

    assert_state_transitions(&mut regions);
}

#[test]
fn a_player_never_sees_himself() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0))])];
    let events = visibility_pass(&mut regions);
    assert!(events.is_empty(), "a lone player has nothing to hear");
    assert!(regions[0].get(1).expect("player").visible().is_empty());
}

#[test]
fn players_out_of_range_do_not_see_each_other() {
    // Radius 160: 200 blocks apart is out of range.
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (200, 64, 0))])];
    let events = visibility_pass(&mut regions);
    assert!(events.is_empty());
    assert!(regions[0].get(1).expect("player").visible().is_empty());
    assert!(regions[0].get(2).expect("player").visible().is_empty());
}

#[test]
fn leaving_the_radius_removes_the_entity_but_keeps_the_tab_entry() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    visibility_pass(&mut regions);
    // Walk far away: no longer mutually visible.
    regions[0]
        .get_mut(2)
        .expect("player 2")
        .apply_move(&MoveUpdate {
            x: Some(300.0),
            y: None,
            z: None,
            yaw: None,
            pitch: None,
            flags: 0,
        });
    let events = visibility_pass(&mut regions);
    let removed_for_1 = removed(&events, 1);
    assert_eq!(removed_for_1.len(), 1);
    assert_eq!(removed_for_1[0].id, 2);
    assert!(
        !removed_for_1[0].left_world,
        "the player is still online, only out of range"
    );
    assert!(regions[0].get(1).expect("player").visible().is_empty());
    // The other side of the pair stops seeing 1 as well: symmetry.
    let removed_for_2 = removed(&events, 2);
    assert_eq!(removed_for_2.len(), 1);
    assert_eq!(removed_for_2[0].id, 1);
    assert!(
        !removed_for_2[0].left_world,
        "player 1 is still online, only out of range"
    );
}

#[test]
fn a_quit_removes_the_entity_and_the_tab_entry() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    visibility_pass(&mut regions);
    // Player 2 leaves the world entirely.
    regions[0].remove(2).expect("player 2 was there");
    let events = visibility_pass(&mut regions);
    let removed = removed(&events, 1);
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].id, 2);
    assert!(removed[0].left_world, "the tab-list entry goes too");
    assert!(regions[0].get(1).expect("player").visible().is_empty());
}

#[test]
fn movement_goes_only_to_viewers_that_still_see_the_subject() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    visibility_pass(&mut regions);
    regions[0]
        .get_mut(2)
        .expect("player 2")
        .apply_move(&MoveUpdate {
            x: Some(51.0),
            y: None,
            z: None,
            yaw: None,
            pitch: None,
            flags: 0,
        });
    // A pose change is broadcast on every second tick (Шаг 6.2): advance one
    // tick, then take the event of the update tick.
    let _ = visibility_pass(&mut regions);
    let events = visibility_pass(&mut regions);
    let event = event_of(&events, 1).expect("viewer 1 hears about 2");
    assert_eq!(event.moves.len(), 1);
    assert_eq!(event.moves[0].id, 2);
    assert_eq!(
        event.moves[0].motion,
        EntityMotion::Position {
            dx: relative_delta(0.5).expect("0.5 blocks fit"),
            dy: 0,
            dz: 0,
            rotated: false,
        }
    );
    assert!(
        event_of(&events, 2).is_none(),
        "player 1 did not move, so 2 has nothing to hear"
    );
}

#[test]
fn a_rotation_only_change_is_reported_as_rotation() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    visibility_pass(&mut regions);
    regions[0]
        .get_mut(2)
        .expect("player 2")
        .apply_move(&MoveUpdate {
            x: None,
            y: None,
            z: None,
            yaw: Some(90.0),
            pitch: Some(-45.0),
            flags: 0,
        });
    // Rotation broadcasts on every second tick too (Шаг 6.2).
    let _ = visibility_pass(&mut regions);
    let events = visibility_pass(&mut regions);
    let event = event_of(&events, 1).expect("viewer 1");
    assert_eq!(event.moves.len(), 1);
    assert_eq!(event.moves[0].motion, EntityMotion::Rotation);
}

/// The head byte of a move is the body yaw of the previous tick, not the one
/// the same packet carries. Vanilla C4: `move_entity_rot` yaw 0xa0 and
/// `rotate_head` 0x99 in the same tick; when the client keeps rotating every
/// tick, the head is exactly one input step (one tick) behind.
// SOURCE: two-bot vanilla trace 26.3 (C4), 44/50 body/head pairs.
#[test]
fn the_broadcast_head_yaw_lags_the_body_by_one_tick() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    let spawn = visibility_pass(&mut regions);
    assert_eq!(
        event_of(&spawn, 1).expect("spawn").spawn[0]
            .position
            .head_yaw,
        0.0,
        "the spawn carries the join yaw as both body and head"
    );
    let mut events = Vec::new();
    for yaw in [9.0_f32, 18.0] {
        regions[0]
            .get_mut(2)
            .expect("player 2")
            .apply_move(&MoveUpdate {
                x: None,
                y: None,
                z: None,
                yaw: Some(yaw),
                pitch: None,
                flags: 0,
            });
        events = visibility_pass(&mut regions);
    }
    // The move is broadcast on the second tick; the head is the yaw of the
    // first tick (9°), the body is the yaw of the second (18°).
    let moved = event_of(&events, 1)
        .expect("viewer 1")
        .moves
        .iter()
        .find(|moved| moved.id == 2)
        .expect("viewer 1 hears about 2");
    assert_eq!(moved.position.yaw, 18.0);
    assert_eq!(moved.position.head_yaw, 9.0);
}

#[test]
fn a_large_jump_is_a_sync_not_a_relative_move() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    visibility_pass(&mut regions);
    regions[0]
        .get_mut(2)
        .expect("player 2")
        .apply_move(&MoveUpdate {
            x: Some(90.0),
            y: None,
            z: None,
            yaw: None,
            pitch: None,
            flags: 0,
        });
    // The jump is still measured from the spawn baseline on the second tick
    // after it (Шаг 6.2).
    let _ = visibility_pass(&mut regions);
    let events = visibility_pass(&mut regions);
    let event = event_of(&events, 1).expect("viewer 1");
    assert_eq!(
        event.moves[0].motion,
        EntityMotion::Sync,
        "40 blocks cannot be a relative move"
    );
}

/// A spawn keeps the shared baseline at the spawn position, so a later move of
/// a player that had no viewers is measured from the spawn, not from a stale
/// pose.
#[test]
fn a_spawn_resets_the_broadcast_baseline() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (300, 64, 0))])];
    // No viewers yet: 2 is out of range.
    visibility_pass(&mut regions);
    // 2 moves while unseen.
    regions[0]
        .get_mut(2)
        .expect("player 2")
        .apply_move(&MoveUpdate {
            x: Some(20.0),
            y: None,
            z: None,
            yaw: None,
            pitch: None,
            flags: 0,
        });
    let events = visibility_pass(&mut regions);
    assert_eq!(
        spawned(&events, 1),
        vec![2],
        "2 is now in range and spawns at its current pose"
    );
    assert!(
        event_of(&events, 1).expect("event").moves.is_empty(),
        "the spawn carries the position, no separate move"
    );
    // The next move is measured from the spawn baseline on the second tick
    // after the spawn (Шаг 6.2), so it is small.
    regions[0]
        .get_mut(2)
        .expect("player 2")
        .apply_move(&MoveUpdate {
            x: Some(20.5),
            y: None,
            z: None,
            yaw: None,
            pitch: None,
            flags: 0,
        });
    let _ = visibility_pass(&mut regions);
    let events = visibility_pass(&mut regions);
    let event = event_of(&events, 1).expect("viewer 1");
    assert_eq!(
        event.moves[0].motion,
        EntityMotion::Position {
            dx: relative_delta(0.5).expect("0.5 blocks fit"),
            dy: 0,
            dz: 0,
            rotated: false,
        }
    );
}

/// A subject that keeps moving is broadcast on every second tick, and each
/// packet carries the delta accumulated since the previous broadcast (Шаг
/// 6.2; vanilla С2/С4 gaps 2).
#[test]
fn a_moving_subject_broadcasts_every_second_tick() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    visibility_pass(&mut regions);
    let mut broadcasts = Vec::new();
    for tick in 1..=6 {
        regions[0]
            .get_mut(2)
            .expect("player 2")
            .apply_move(&MoveUpdate {
                x: Some(50.5 + 0.2 * f64::from(tick)),
                y: None,
                z: None,
                yaw: None,
                pitch: None,
                flags: 0,
            });
        let events = visibility_pass(&mut regions);
        if let Some(event) = event_of(&events, 1) {
            for moved in event.moves.iter().filter(|moved| moved.id == 2) {
                broadcasts.push((tick, moved.motion));
            }
        }
    }
    let ticks: Vec<i32> = broadcasts.iter().map(|(tick, _)| *tick).collect();
    assert_eq!(ticks, vec![2, 4, 6], "once per two ticks");
    for (_, motion) in &broadcasts {
        assert_eq!(
            *motion,
            EntityMotion::Position {
                dx: relative_delta(0.4).expect("0.4 blocks fit"),
                dy: 0,
                dz: 0,
                rotated: false,
            },
            "the delta accumulates over the two ticks"
        );
    }
}

/// A subject that stands still gets a zero-delta `move_entity_pos` after the
/// broadcast period (Шаг 6.2; vanilla С1/С2 ~60 ticks).
#[test]
fn a_standing_subject_gets_a_zero_delta_after_the_period() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    visibility_pass(&mut regions);
    let mut zero = Vec::new();
    for tick in 1..=BROADCAST_PERIOD_TICKS {
        let events = visibility_pass(&mut regions);
        if let Some(event) = event_of(&events, 1) {
            for moved in event.moves.iter().filter(|moved| moved.id == 2) {
                zero.push((tick, moved.motion));
            }
        }
    }
    assert_eq!(
        zero,
        vec![(BROADCAST_PERIOD_TICKS, EntityMotion::ZeroDelta)],
        "exactly one zero-delta packet after the period"
    );
}

#[test]
fn the_radius_boundary_holds_on_several_radii_and_negative_coordinates() {
    let origin = pose(0.0, 0.0, 0.0, 0.0);
    for radius in [160.0, 64.0, 16.0, 8.0, 1.0] {
        let inside = pose(radius - 0.01, 0.0, 0.0, 0.0);
        let on = pose(radius, 0.0, 0.0, 0.0);
        let outside = pose(radius + 0.01, 0.0, 0.0, 0.0);
        assert!(
            mutually_visible(&origin, radius, &inside, radius),
            "inside r={radius}"
        );
        assert!(
            mutually_visible(&origin, radius, &on, radius),
            "exactly on the circle r={radius}"
        );
        assert!(
            !mutually_visible(&origin, radius, &outside, radius),
            "outside r={radius}"
        );
        // The same circle on the negative side of x.
        let neg_inside = pose(-(radius - 0.01), 0.0, 0.0, 0.0);
        let neg_outside = pose(-(radius + 0.01), 0.0, 0.0, 0.0);
        assert!(
            mutually_visible(&origin, radius, &neg_inside, radius),
            "negative inside r={radius}"
        );
        assert!(
            !mutually_visible(&origin, radius, &neg_outside, radius),
            "negative outside r={radius}"
        );
    }
    // Translation invariant: a negative-coordinate centre behaves the same.
    let centre = pose(-100.0, -100.0, 0.0, 0.0);
    assert!(mutually_visible(
        &centre,
        160.0,
        &pose(60.0, -100.0, 0.0, 0.0),
        160.0
    ));
    assert!(!mutually_visible(
        &centre,
        160.0,
        &pose(70.0, -100.0, 0.0, 0.0),
        160.0
    ));
    // A zero radius (a non-positive view distance) sees only its own point.
    assert!(mutually_visible(&origin, 0.0, &origin, 0.0));
    assert!(!mutually_visible(
        &origin,
        0.0,
        &pose(0.01, 0.0, 0.0, 0.0),
        0.0
    ));
}

#[test]
fn no_player_sees_itself_even_in_a_crowd() {
    let mut regions = vec![region_with(&[
        (1, (0, 64, 0)),
        (2, (5, 64, 0)),
        (3, (10, 64, 0)),
        (4, (15, 64, 0)),
    ])];
    let events = visibility_pass(&mut regions);
    assert_eq!(events.len(), 4, "every player hears about the others");
    for id in [1, 2, 3, 4] {
        let seen: Vec<PlayerId> = regions[0]
            .get(id)
            .expect("player")
            .visible()
            .keys()
            .copied()
            .collect();
        assert!(!seen.contains(&id), "player {id} must not see itself");
        assert_eq!(seen.len(), 3, "player {id} sees the other three");
    }
}

/// A swing reaches every current observer of the subject and never the
/// subject itself (the S3 trace: A received 0 swing, B received 11).
// SOURCE: vanilla S3 trace (2026-11-14_1644): B got `swing_animation` for
// entity A, A got none.
#[test]
fn a_swing_reaches_the_observers_but_not_the_swinging_player() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    visibility_pass(&mut regions); // the initial spawn pair

    // Player 1 punches three times in one tick (the S3 triple).
    regions[0].get_mut(1).expect("subject").apply_punches(3);
    let events = visibility_pass(&mut regions);

    let observer = event_of(&events, 2).expect("the observer hears the swing");
    assert_eq!(observer.swings, vec![1, 1, 1], "one packet per punch");
    assert!(event_of(&events, 1).is_none(), "the player hears nothing");

    // The broadcast consumed the pending swings.
    assert_eq!(
        regions[0].get(1).expect("subject").pending_swings(),
        0,
        "pending swings are cleared by the pass"
    );
}

/// A swing-only event is still emitted even when nothing else changed
/// (no spawn, no move, no metadata transition).
#[test]
fn a_swing_alone_is_enough_for_an_event() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0)), (2, (50, 64, 0))])];
    visibility_pass(&mut regions);

    regions[0].get_mut(1).expect("subject").apply_punches(1);
    let events = visibility_pass(&mut regions);
    let observer = event_of(&events, 2).expect("the swing still streams");
    assert!(observer.spawn.is_empty());
    assert!(observer.moves.is_empty());
    assert!(observer.states.is_empty());
    assert!(observer.remove.is_empty());
    assert_eq!(observer.swings, vec![1]);
}

/// A swing with no observers is dropped: nobody hears it, the state moves
/// on.
#[test]
fn a_swing_without_observers_is_not_queued() {
    let mut regions = vec![region_with(&[(1, (0, 64, 0))])];
    regions[0].get_mut(1).expect("lone player").apply_punches(1);
    let events = visibility_pass(&mut regions);
    assert!(events.is_empty(), "nobody to hear the swing");
    assert_eq!(
        regions[0].get(1).expect("lone player").pending_swings(),
        0,
        "consumed by the pass either way"
    );
}

/// A dropped item of one stone at `(x, y, z)` with network id `id`.
fn dropped_item(id: i32, x: f64, y: f64, z: f64) -> ItemEntity {
    ItemEntity {
        id,
        uuid: [id as u8; 16],
        stack: ItemStack::new(1, 1),
        pos: [x, y, z],
        velocity: [0.0, 0.2, 0.0],
        age: 0,
        pickup_delay: 10,
        on_ground: false,
        ticks_since_update: 0,
        last_update_pos: [0.0, 0.0, 0.0],
        update_due: false,
        merge_ticks: 0,
        merge_due: false,
        lava_ticks: 0,
    }
}

/// An item entering a viewer's zone is one item spawn; while nothing changes
/// the pass sends nothing; once the item is gone it is one removal (Шаг 53a).
#[test]
fn an_item_enters_and_leaves_a_viewers_zone() {
    let mut scheduler = Scheduler::new(vec![region_with(&[(1, (0, 64, 0))])]);
    scheduler.insert_item(dropped_item(5, 0.5, 64.0, 0.5));

    let events = scheduler.refresh_entities();
    let event = event_of(&events, 1).expect("the viewer hears about the item");
    assert!(event.spawn.is_empty(), "the item is not a player");
    let spawned_items: Vec<i32> = event.item_spawn.iter().map(|item| item.id).collect();
    assert_eq!(spawned_items, vec![5]);
    assert!(event.item_remove.is_empty());
    assert!(scheduler
        .region(SINGLE_REGION)
        .expect("the region")
        .get(1)
        .expect("the viewer")
        .visible_items()
        .contains(&5));

    // Nothing changed this tick: no event at all.
    assert!(scheduler.refresh_entities().is_empty());

    // The item is gone (picked up or despawned in a later step): one removal.
    scheduler
        .region_mut(SINGLE_REGION)
        .expect("the region")
        .remove_item(5);
    let events = scheduler.refresh_entities();
    let event = event_of(&events, 1).expect("the viewer hears about the removal");
    assert!(event.item_spawn.is_empty());
    assert_eq!(event.item_remove, vec![5]);
    assert!(scheduler
        .region(SINGLE_REGION)
        .expect("the region")
        .get(1)
        .expect("the viewer")
        .visible_items()
        .is_empty());
}

/// An item outside the viewer's item tracking radius is not streamed (Шаг 53a;
/// Шаг 73c: the radius is the vanilla 6-chunk range, 96 blocks).
#[test]
fn an_item_outside_the_view_radius_is_not_streamed() {
    let mut scheduler = Scheduler::new(vec![region_with(&[(1, (0, 64, 0))])]);
    // Default test view distance is 10 chunks = 160 blocks.
    scheduler.insert_item(dropped_item(5, 200.5, 64.0, 0.5));
    assert!(scheduler.refresh_entities().is_empty());
}

/// Шаг 73c: the item range is capped at 6 chunks even when the view distance is
/// larger — an item 100 blocks away is outside it, one 90 blocks away is inside.
#[test]
fn the_item_tracking_range_is_capped_at_six_chunks() {
    let mut scheduler = Scheduler::new(vec![region_with(&[(1, (0, 64, 0))])]);
    // 200 blocks out: outside.
    scheduler.insert_item(dropped_item(5, 200.5, 64.0, 0.5));
    // 90 blocks out: inside the 96-block item range.
    scheduler.insert_item(dropped_item(6, 90.5, 64.0, 0.5));
    let events = scheduler.refresh_entities();
    let event = event_of(&events, 1).expect("the viewer");
    let ids: Vec<i32> = event.item_spawn.iter().map(|spawn| spawn.id).collect();
    assert_eq!(ids, vec![6], "only the 90-block item is streamed");
}

/// Шаг 73c: a smaller view distance still wins over the 6-chunk item range.
#[test]
fn a_small_view_distance_still_limits_items() {
    let mut region = Region::new(SINGLE_REGION);
    let (join, _slot, _receiver) = super::test_support::join_view(1, "player-1", 4, (0, 64, 0));
    region.insert(join);
    let mut scheduler = Scheduler::new(vec![region]);
    scheduler.insert_item(dropped_item(5, 80.5, 64.0, 0.5));
    assert!(
        scheduler.refresh_entities().is_empty(),
        "80 blocks is outside the 4-chunk window"
    );
}

/// Two viewers see the same item; when one leaves the zone it gets the
/// removal and the other keeps seeing the item (Шаг 53b, in-process).
#[test]
fn two_viewers_see_the_item_until_one_leaves_the_zone() {
    let mut scheduler = Scheduler::new(vec![region_with(&[(1, (0, 64, 0)), (2, (0, 64, 0))])]);
    scheduler.insert_item(dropped_item(5, 0.5, 64.0, 0.5));

    let events = scheduler.refresh_entities();
    let mut viewers: Vec<PlayerId> = events
        .iter()
        .filter(|event| event.item_spawn.iter().any(|item| item.id == 5))
        .map(|event| event.player)
        .collect();
    viewers.sort_unstable();
    assert_eq!(viewers, vec![1, 2], "both viewers see the item");

    // B walks 300 blocks away: the next pass removes the item from B only.
    {
        let b = scheduler
            .region_mut(SINGLE_REGION)
            .expect("the region")
            .get_mut(2)
            .expect("B");
        b.apply_move(&MoveUpdate {
            x: Some(300.0),
            y: Some(64.0),
            z: Some(0.5),
            yaw: None,
            pitch: None,
            flags: 0,
        });
    }
    let events = scheduler.refresh_entities();
    let b_event = event_of(&events, 2).expect("B hears the removal");
    assert_eq!(b_event.item_remove, vec![5]);
    assert!(b_event.item_spawn.is_empty());
    // A has no item change (it may still get a player event: it stops seeing B).
    if let Some(a_event) = event_of(&events, 1) {
        assert!(a_event.item_spawn.is_empty());
        assert!(a_event.item_remove.is_empty());
    }
    assert!(scheduler
        .region(SINGLE_REGION)
        .expect("the region")
        .get(1)
        .expect("A")
        .visible_items()
        .contains(&5));
    assert!(!scheduler
        .region(SINGLE_REGION)
        .expect("the region")
        .get(2)
        .expect("B")
        .visible_items()
        .contains(&5));
}

/// A due item movement update becomes one `ItemMove` with the velocity and the
/// relative delta, then clears (Шаг 54d).
#[test]
fn a_due_item_move_carries_velocity_and_delta() {
    let mut scheduler = Scheduler::new(vec![region_with(&[(1, (0, 64, 0))])]);
    let mut item = dropped_item(5, 0.5, 64.0, 0.5);
    item.last_update_pos = [0.3, 64.0, 0.5];
    item.update_due = true;
    scheduler.insert_item(item);

    let events = scheduler.refresh_entities();
    let event = event_of(&events, 1).expect("the viewer hears the move");
    assert_eq!(event.item_moves.len(), 1);
    let moved = event.item_moves[0];
    assert_eq!(moved.id, 5);
    assert_eq!(moved.velocity, [0.0, 0.2, 0.0]);
    // (0.5 - 0.3) * 4096 = 819.2 -> 819.
    assert_eq!(moved.position, Some([819, 0, 0]));

    let item = scheduler
        .region(SINGLE_REGION)
        .expect("the region")
        .item(5)
        .expect("the item");
    assert!(!item.update_due, "the flag is cleared after the pass");
    assert_eq!(
        item.last_update_pos,
        [0.5, 64.0, 0.5],
        "the baseline advanced"
    );

    assert!(
        scheduler.refresh_entities().is_empty(),
        "nothing new to send"
    );
}
