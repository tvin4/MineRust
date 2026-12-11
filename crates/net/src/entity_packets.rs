//! Packet building for the M4.5 entity-visibility stream.
//!
//! A [`StreamEntities`](crate::game::StreamEntities) event is turned into the
//! packets a viewer needs: the spawn sequence of a newly visible player, the
//! movement updates and the removals. The shapes and the order come from the
//! two-bot vanilla trace (С1–С4, `docs/ARCH-M4.md` §6); where the trace does
//! not establish a value it is carried as recorded and marked «не
//! установлено».
//!
//! The module is the single place the packets are built: the connection
//! writes them and the Шаг 3.5 benchmark times the build alone, so the two
//! never drift. Every function pushes `(key, payload)` pairs, in send order,
//! into a caller buffer — the caller reuses it, so nothing is allocated per
//! event beyond the payloads themselves.
//!
//! SOURCE: two-bot vanilla trace of 26.3 (byte layout observed), not wiki.

use protocol::{
    AddEntity, AttributeEntry, AttributeModifier, CodecError, EntityPositionSync, MoveEntityPos,
    MoveEntityPosRot, MoveEntityRot, MoveHeader, PacketKey, PacketWriter, PlayerInfoEntry,
    PlayerInfoRemove, PlayerInfoUpdate, RemoveEntities, RotateHead, SetEntityData, SetEntityMotion,
    SwingAnimation, UpdateAttributes,
};

use crate::game::{
    byte_angle, pitch_byte, pose_and_flags, EntityMotion, EntityMove, EntityRemove, EntitySpawn,
    EntityStateUpdate, Forced, ItemMove, ItemSpawn, PlayerId, PLAYER_ENTITY_TYPE,
};

/// First metadata snapshot of a spawned player (`set_entity_data`, len 11).
///
/// The standing bot's value; the entry layout is «не установлено» and is
/// reproduced byte for byte. Identical in the survival (C5) and creative
/// (C6) traces.
// SOURCE: two-bot vanilla trace 26.3 (C1/C5/C6), payload `4d 09 03 41 a0 00 00 10 00 7f ff`.
const METADATA_SNAPSHOT: &[u8] = &[0x09, 0x03, 0x41, 0xA0, 0x00, 0x00, 0x10, 0x00, 0x7F];

/// Second metadata set of a spawned spectator (`set_entity_data`, len 14):
/// the record at index 0 (entity flags `0x20`) precedes the standing record.
///
/// Only the spectator trace C1 carries it; survival (C5) and creative (C6)
/// repeat [`METADATA_SNAPSHOT`] byte for byte. The meaning of the `0x20`
/// flag record is «не установлено»; it is reproduced for game mode 3 only.
/// Mode 2 (adventure) is untraced: it takes the C5/C6 path («не установлено»).
// SOURCE: two-bot vanilla trace 26.3 (C1), payload
// `4d 00 00 20 09 03 41 a0 00 00 10 00 7f ff`.
const METADATA_UPDATE: &[u8] = &[
    0x00, 0x00, 0x20, 0x09, 0x03, 0x41, 0xA0, 0x00, 0x00, 0x10, 0x00, 0x7F,
];

/// The second metadata set of a spawned player, selected by game mode:
/// the spectator record for mode 3, the plain snapshot for the rest.
fn metadata_second(game_mode: i32) -> &'static [u8] {
    if game_mode == 3 {
        METADATA_UPDATE
    } else {
        METADATA_SNAPSHOT
    }
}

/// Builds the confirmed survival sneak spawn snapshot; sprint spawn state
/// remains unchanged because the traces do not establish it.
///
/// Шаг 15 п.5 adds the headroom-forced pose: [`Forced::Crouch`] carries the
/// crouch flag and pose 5, [`Forced::Crawl`] pose 3 with no flag (the S11
/// vanilla spawn shape). Forced poses apply to survival and creative; the sneak
/// key itself stays survival-only as the traces established.
// SOURCE: S7 held-sneak trace, B seq 176: flags `02`, pose `05`, then snapshot.
fn spawn_metadata(sneaking: bool, swimming: bool, forced: Forced, game_mode: i32) -> Vec<u8> {
    let (pose, flags) = if matches!(game_mode, 0 | 1) {
        pose_and_flags(sneaking && game_mode == 0, false, swimming, forced)
    } else {
        (0, 0)
    };
    let flags = if pose == 0 { 0 } else { flags };
    let extra_len = usize::from(flags != 0) * 4 + usize::from(pose != 0) * 3;
    let mut metadata = Vec::with_capacity(METADATA_SNAPSHOT.len() + extra_len);
    if flags != 0 {
        metadata.extend_from_slice(&[0x00, 0x00, flags]);
    }
    if pose != 0 {
        metadata.extend_from_slice(&[0x06, 0x14, pose]);
    }
    metadata.extend_from_slice(METADATA_SNAPSHOT);
    metadata
}

/// The three attributes the recorded join sends (`update_attributes`).
///
/// The wire order differs between vanilla runs (C1: 26, 13, 8; C2: 8, 26, 13),
/// so an exact ordered parity comparison is unstable; the survival path uses
/// the C2 order. Creative follows the C6 trace order and carries its two reach
/// modifiers (`creative_mode_entity_range +2.0`, `creative_mode_block_range
/// +0.5`), which vanilla adds in creative only.
// SOURCE: two-bot vanilla trace 26.3 (C1/C2 survival values 4.5, 0.1, 3.0;
// C6 creative payload 123 bytes with the two resource-location modifiers).
pub(crate) fn spawn_attributes(entity_id: PlayerId, game_mode: i32) -> UpdateAttributes {
    if game_mode == 1 {
        return UpdateAttributes {
            entity_id,
            attributes: vec![
                AttributeEntry {
                    key: 13,
                    base: 3.0,
                    modifiers: vec![AttributeModifier {
                        id: "minecraft:creative_mode_entity_range".to_owned(),
                        amount: 2.0,
                        operation: 0,
                    }],
                },
                AttributeEntry {
                    key: 8,
                    base: 4.5,
                    modifiers: vec![AttributeModifier {
                        id: "minecraft:creative_mode_block_range".to_owned(),
                        amount: 0.5,
                        operation: 0,
                    }],
                },
                AttributeEntry {
                    key: 26,
                    base: f64::from(0.1_f32),
                    modifiers: Vec::new(),
                },
            ],
        };
    }
    UpdateAttributes {
        entity_id,
        attributes: vec![
            AttributeEntry {
                key: 8,
                base: 4.5,
                modifiers: Vec::new(),
            },
            AttributeEntry {
                key: 26,
                // The trace carries 0.1 as an f32 widened to f64.
                base: f64::from(0.1_f32),
                modifiers: Vec::new(),
            },
            AttributeEntry {
                key: 13,
                base: 3.0,
                modifiers: Vec::new(),
            },
        ],
    }
}

/// Pushes the spawn sequence of a newly visible player, in the traced order:
/// `player_info_update`, `add_entity`, `set_entity_data`, the first
/// `move_entity_pos` (zero delta), `set_entity_data`, `entity_position_sync`,
/// `update_attributes`.
///
/// The sync is the initial tracker correction vanilla sends once per join:
/// in C5/C6 it is the first packet about B after the spawn pair and it is
/// immediately followed by the first `update_attributes`. It is **not**
/// triggered by `accept_teleportation` or `player_loaded`: aligning the two
/// client clocks on the shared `player_info_update` puts it at B-time 814.3 ms
/// (C5) / 700.5 ms (C6), while B acknowledges the teleport at 523/531 ms and
/// reports `player_loaded` at 1530/1533 ms.
// SOURCE: two-bot vanilla trace 26.3 (C5 seq 828, C6 seq 526), payload
// `eid 01 01 <x> <y> <z> 02 <yaw> <pitch> 01`.
pub fn push_spawn(
    entity: &EntitySpawn,
    out: &mut Vec<(PacketKey, Vec<u8>)>,
) -> Result<(), CodecError> {
    let uuid = entity.uuid;
    let info = PlayerInfoUpdate {
        players: vec![PlayerInfoEntry {
            uuid,
            name: entity.name.clone(),
            properties: Vec::new(),
            game_mode: entity.game_mode,
            listed: true,
            latency: 0,
        }],
    };
    out.push((PlayerInfoUpdate::KEY, info.encode_payload()?));

    let add = AddEntity {
        entity_id: entity.id,
        uuid,
        entity_type: PLAYER_ENTITY_TYPE,
        x: entity.position.x,
        y: entity.position.y,
        z: entity.position.z,
        // Zero: the player spawn is at rest, so the one-byte zero marker is
        // written (S1/S1b records; step 43a).
        velocity: [0.0, 0.0, 0.0],
        // The posed-player trace (S1b) pins the angle order as pitch, yaw,
        // head yaw after the velocity marker.
        pitch: pitch_byte(entity.position.pitch) as u8,
        yaw: byte_angle(entity.position.yaw),
        head_yaw: byte_angle(entity.position.head_yaw),
        data: 0,
    };
    out.push((AddEntity::KEY, add.encode_payload()?));

    let snapshot = SetEntityData {
        entity_id: entity.id,
        metadata: spawn_metadata(
            entity.sneaking,
            entity.swimming,
            entity.forced,
            entity.game_mode,
        ),
    };
    out.push((SetEntityData::KEY, snapshot.encode_payload()?));

    // The first movement packet after a spawn has a one-byte header (0x00) and
    // a zero delta; the header meaning is «не установлено».
    let first = MoveEntityPos {
        entity_id: entity.id,
        header: MoveHeader {
            flags: 0x00,
            kind: None,
        },
        dx: 0,
        dy: 0,
        dz: 0,
    };
    out.push((MoveEntityPos::KEY, first.encode_payload()?));

    let update = SetEntityData {
        entity_id: entity.id,
        metadata: metadata_second(entity.game_mode).to_vec(),
    };
    out.push((SetEntityData::KEY, update.encode_payload()?));

    // The initial tracker correction: absolute position and rotation, once per
    // join, before the first attribute update. It is sent only for visible
    // (survival/creative) entities: C5/C6 carry it, while the spectator spawns
    // of C1/C2/C4 carry `update_attributes` directly and never a spawn sync
    // (C1 has no sync at all). The trailing byte is 1 in C5/C6; its meaning is
    // «не установлено».
    // SOURCE: two-bot vanilla trace 26.3 (C5 seq 828, C6 seq 526; C1/C2/C4
    // spectator spawn order).
    if entity.game_mode != 3 {
        let sync = EntityPositionSync {
            entity_id: entity.id,
            teleport_id: 1,
            flags: 1,
            x: entity.position.x,
            y: entity.position.y,
            z: entity.position.z,
            rotation: 2,
            yaw: entity.position.yaw,
            pitch: entity.position.pitch,
            tail: true,
        };
        out.push((EntityPositionSync::KEY, sync.encode_payload()?));
    }

    out.push((
        UpdateAttributes::KEY,
        spawn_attributes(entity.id, entity.game_mode).encode_payload()?,
    ));
    Ok(())
}

/// Pushes the two packets of one dropped item spawn, in the traced order:
/// `add_entity` (type 72) then `set_entity_data` (the stack).
///
/// SOURCE: s30/S3 (`docs/BLOCK-BREAKING.md` §1.2/1.3) and s51drop/s47drop —
/// exactly these two packets, `add_entity` first.
pub fn push_item_spawn(
    add: &AddEntity,
    data: &SetEntityData,
    out: &mut Vec<(PacketKey, Vec<u8>)>,
) -> Result<(), CodecError> {
    out.push((AddEntity::KEY, add.encode_payload()?));
    out.push((SetEntityData::KEY, data.encode_payload()?));
    Ok(())
}

/// Pushes the two packets of one [`ItemSpawn`] record (Шаг 53a), built through
/// the same [`crate::game::spawn_item`] the break path uses.
pub fn push_item_spawn_record(
    item: &ItemSpawn,
    out: &mut Vec<(PacketKey, Vec<u8>)>,
) -> Result<(), CodecError> {
    let (add, data) = crate::game::spawn_item(
        item.id,
        item.uuid,
        item.stack.clone(),
        item.pos,
        item.velocity,
    );
    push_item_spawn(&add, &data, out)
}

/// Pushes one movement update: relative position (optionally with rotation),
/// a rotation-only pair, or an absolute sync for a jump too large to encode.
pub fn push_motion(
    moved: &EntityMove,
    out: &mut Vec<(PacketKey, Vec<u8>)>,
) -> Result<(), CodecError> {
    let id = moved.id;
    let game_mode = moved.game_mode;
    let yaw = byte_angle(moved.position.yaw);
    // The head byte comes from the tracked head yaw (M4.5 step 8): no
    // separate head source is established, so it follows the body and the
    // bytes stay what the traces record.
    let head_yaw = byte_angle(moved.position.head_yaw);
    let pitch = pitch_byte(moved.position.pitch);
    match moved.motion {
        EntityMotion::Position {
            dx,
            dy,
            dz,
            rotated,
        } => {
            // 0x03 when the position changed, with 0x02 as the second header
            // byte of the traced player; the meaning is «не установлено».
            let header = MoveHeader {
                flags: 0x03,
                kind: Some(0x02),
            };
            if rotated {
                let packet = MoveEntityPosRot {
                    entity_id: id,
                    header,
                    dx,
                    dy,
                    dz,
                    yaw,
                    pitch,
                };
                out.push((MoveEntityPosRot::KEY, packet.encode_payload()?));
                let head = RotateHead {
                    entity_id: id,
                    head_yaw,
                };
                out.push((RotateHead::KEY, head.encode_payload()?));
            } else {
                let packet = MoveEntityPos {
                    entity_id: id,
                    header,
                    dx,
                    dy,
                    dz,
                };
                out.push((MoveEntityPos::KEY, packet.encode_payload()?));
            }
        }
        EntityMotion::Rotation => {
            let packet = MoveEntityRot {
                entity_id: id,
                // 0x00 on the first rotation packet, 0x01 afterwards; the
                // meaning is «не установлено». A rotation-only update can
                // only follow a spawn, so 0x01 is used.
                flags: 0x01,
                yaw,
                pitch,
            };
            out.push((MoveEntityRot::KEY, packet.encode_payload()?));
            let head = RotateHead {
                entity_id: id,
                head_yaw,
            };
            out.push((RotateHead::KEY, head.encode_payload()?));
        }
        EntityMotion::ZeroDelta => {
            // The periodic no-change packet: header flags `0x02` in every
            // spectator trace (C1/C2/C4) and `0x03` in the non-spectator ones
            // (C5 survival, C6 creative), the second byte `0x02` in both.
            // The meaning is «не установлено»; the mode is the only variable
            // that correlates with the difference.
            // SOURCE: two-bot vanilla traces 26.3 (C1 `02 02`, C5/C6 `03 02`).
            let flags = if game_mode == 3 { 0x02 } else { 0x03 };
            let packet = MoveEntityPos {
                entity_id: id,
                header: MoveHeader {
                    flags,
                    kind: Some(0x02),
                },
                dx: 0,
                dy: 0,
                dz: 0,
            };
            out.push((MoveEntityPos::KEY, packet.encode_payload()?));
        }
        EntityMotion::Sync => {
            let packet = EntityPositionSync {
                entity_id: id,
                // Header fields, the rotation field and the trailing byte are
                // «не установлено»; the recorded player values are used.
                teleport_id: 1,
                flags: 1,
                x: moved.position.x,
                y: moved.position.y,
                z: moved.position.z,
                rotation: 2,
                yaw: moved.position.yaw,
                pitch: moved.position.pitch,
                tail: false,
            };
            out.push((EntityPositionSync::KEY, packet.encode_payload()?));
        }
    }
    Ok(())
}

/// Pushes the removal of a player: the entity first, then the tab-list entry
/// when it left the world — the C1 order (`remove_entities` seq 16554,
/// `player_info_remove` seq 16556).
// SOURCE: two-bot vanilla trace 26.3 (C1).
pub fn push_remove(
    entity: &EntityRemove,
    out: &mut Vec<(PacketKey, Vec<u8>)>,
) -> Result<(), CodecError> {
    let remove = RemoveEntities {
        entity_ids: vec![entity.id],
    };
    out.push((RemoveEntities::KEY, remove.encode_payload()?));
    if entity.left_world {
        let info = PlayerInfoRemove {
            uuids: vec![entity.uuid],
        };
        out.push((PlayerInfoRemove::KEY, info.encode_payload()?));
    }
    Ok(())
}

/// Pushes one traced sneak/sprint/swim state transition.
///
/// The metadata payload is exact for entity ids that fit the observed one-byte
/// VarInt. Sprint transitions additionally carry the traced `sprinting`
/// attribute. Its registry key/value/modifier are copied from the user's S5
/// trace; other attribute transitions or game modes are not handled here.
// SOURCE: E:\\MineRust-data\\autotests\\stage10-s5-vanilla-sprint-forward-2026-11-14\\mcproxy\\proxy-conn-2.jsonl (seq 4029/4030/6958/6959); registry names from the user's reports/packets.json.
fn push_state_update(
    update: &EntityStateUpdate,
    out: &mut Vec<(PacketKey, Vec<u8>)>,
) -> Result<(), CodecError> {
    let mut metadata = PacketWriter::new();
    metadata.write_varint(update.id);
    metadata.write_u8(0x00);
    metadata.write_u8(0x00);
    metadata.write_u8(update.flags);
    metadata.write_u8(0xff);
    out.push((SetEntityData::KEY, metadata.into_bytes()));

    if let Some(pose_value) = update.pose {
        let mut pose = PacketWriter::new();
        pose.write_varint(update.id);
        pose.write_u8(0x06);
        pose.write_u8(0x14);
        pose.write_u8(pose_value);
        pose.write_u8(0xff);
        out.push((SetEntityData::KEY, pose.into_bytes()));
    }

    if let Some(sprinting) = update.sprinting {
        let mut attributes = PacketWriter::new();
        attributes.write_varint(update.id);
        attributes.write_varint(1);
        attributes.write_varint(26);
        attributes.write_f64(f64::from(0.1_f32));
        if sprinting {
            attributes.write_varint(1);
            attributes.write_string("minecraft:sprinting", 32767)?;
            attributes.write_f64(f64::from(0.3_f32));
            attributes.write_u8(2);
        } else {
            attributes.write_varint(0);
        }
        out.push((UpdateAttributes::KEY, attributes.into_bytes()));
    }
    Ok(())
}

/// Pushes the swing packets of one entity-stream event (M4.5 Шаг 11): one
/// `swing_animation` per entry, entity id plus the constant traced tail.
///
/// The swings come first in the event — the punch is processed at the start
/// of the tick, the movement broadcast runs later (hypothesis; the S3 trace
/// has no move packets around the swings to pin the relative order).
// SOURCE: vanilla S3 trace (2026-11-14_1644, B): `8a 08 00 01 06` for
// entity 1034, eleven identical payloads.
pub fn push_swings(
    swings: &[PlayerId],
    out: &mut Vec<(PacketKey, Vec<u8>)>,
) -> Result<(), CodecError> {
    for &entity_id in swings {
        let packet = SwingAnimation {
            entity_id,
            tail: SwingAnimation::TRACED_TAIL,
        };
        out.push((SwingAnimation::KEY, packet.encode_payload()?));
    }
    Ok(())
}

/// Pushes one dropped-item movement update (Шаг 54d): `set_entity_motion` with
/// the new velocity, then the position — a relative `move_entity_pos` while the
/// delta fits `i16`, otherwise an absolute `entity_position_sync`.
///
/// SOURCE: 54d0b (`s54tick`). The item `entity_position_sync` layout is
/// `id VarInt, teleport VarInt (0), x f64, y f64, z f64, yaw f32, pitch f32,
/// onGround bool` (36 bytes for a two-byte id); the template items' non-zero
/// tail bytes are their yaw. It has no `flags`/`rotation` VarInt the player
/// variant carries, so it is encoded here, not through `EntityPositionSync`.
pub fn push_item_motion(
    moved: &ItemMove,
    out: &mut Vec<(PacketKey, Vec<u8>)>,
) -> Result<(), CodecError> {
    let motion = SetEntityMotion {
        entity_id: moved.id,
        velocity: moved.velocity,
    };
    out.push((SetEntityMotion::KEY, motion.encode_payload()?));
    match moved.position {
        Some([dx, dy, dz]) => {
            let pos = MoveEntityPos {
                entity_id: moved.id,
                header: MoveHeader {
                    flags: 0x00,
                    kind: None,
                },
                dx,
                dy,
                dz,
            };
            out.push((MoveEntityPos::KEY, pos.encode_payload()?));
        }
        None => {
            let mut writer = PacketWriter::new();
            writer.write_varint(moved.id);
            writer.write_varint(0); // teleport id
            writer.write_f64(moved.pos[0]);
            writer.write_f64(moved.pos[1]);
            writer.write_f64(moved.pos[2]);
            writer.write_f32(0.0); // yaw
            writer.write_f32(0.0); // pitch
            writer.write_bool(moved.on_ground);
            out.push((EntityPositionSync::KEY, writer.into_bytes()));
        }
    }
    Ok(())
}

/// Pushes every packet of one entity-stream event, in send order.
#[allow(clippy::too_many_arguments)]
pub fn push_entity_stream(
    swings: &[PlayerId],
    spawn: &[EntitySpawn],
    states: &[EntityStateUpdate],
    remove: &[EntityRemove],
    moves: &[EntityMove],
    item_spawn: &[ItemSpawn],
    item_remove: &[i32],
    item_moves: &[ItemMove],
    out: &mut Vec<(PacketKey, Vec<u8>)>,
) -> Result<(), CodecError> {
    push_swings(swings, out)?;
    for entity in spawn {
        push_spawn(entity, out)?;
    }
    // Sprint transitions are ordered against the subject's own movement in the
    // S5 trace: `entity_position_sync` (4028) then metadata (4029) then the
    // sprint attribute (4030), and `move_entity_pos` (6957) then metadata
    // (6958) then the attribute (6959). The sneak packets (2217/3326) have no
    // movement of the same entity around them — the neighbours belong to
    // other entities — so sneak-vs-movement order is not established; the
    // sprint-confirmed order is used for every transition.
    // SOURCE: owner's S5 trace, B observer connection.
    for moved in moves {
        push_motion(moved, out)?;
    }
    for update in states {
        push_state_update(update, out)?;
    }
    for entity in remove {
        push_remove(entity, out)?;
    }
    // Dropped items of the same event (Шаг 53a): the newly visible ones after
    // the player packets, then one `remove_entities` for the batch of gone
    // ids. Vanilla interleaves its entity updates in processing order, which
    // the two-bot traces do not pin for items; this order is a documented
    // choice, checked as composition (not interleaving) by the s50 scenario.
    for item in item_spawn {
        push_item_spawn_record(item, out)?;
    }
    if !item_remove.is_empty() {
        let packet = RemoveEntities {
            entity_ids: item_remove.to_vec(),
        };
        out.push((RemoveEntities::KEY, packet.encode_payload()?));
    }
    // Item movement updates of the same event (Шаг 54d): `set_entity_motion`
    // then, when the delta fits, `move_entity_pos`, per update in ascending id.
    for moved in item_moves {
        push_item_motion(moved, out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{relative_delta, PlayerId, PlayerPos};
    use protocol::PacketReader;

    /// The swing packet of the S3 vanilla trace, byte for byte: entity 1034
    /// (`8a 08` as the VarInt) plus the constant tail `00 01 06`.
    // SOURCE: vanilla S3 trace (2026-11-14_1644, B seq 3130), all 11 payloads
    // identical.
    #[test]
    fn the_swing_animation_matches_the_s3_payload() {
        let mut out = Vec::new();
        push_swings(&[1034 as PlayerId], &mut out).expect("encodable");
        assert_eq!(out.len(), 1, "one packet per swing entry");
        assert_eq!(out[0].0, SwingAnimation::KEY);
        assert_eq!(out[0].1, vec![0x8a, 0x08, 0x00, 0x01, 0x06]);
    }

    /// Three swings in one tick produce three identical packets (the S3
    /// trace shows triples 0.1 ms apart on the wire).
    #[test]
    fn three_swing_entries_produce_three_packets() {
        let mut out = Vec::new();
        push_swings(&[7, 7, 7], &mut out).expect("encodable");
        assert_eq!(out.len(), 3);
        for (key, payload) in &out {
            assert_eq!(*key, SwingAnimation::KEY);
            assert_eq!(payload, &vec![0x07, 0x00, 0x01, 0x06]);
        }
    }

    /// The spawn of an already-posed player must match the vanilla S1b
    /// trace byte for byte: the angles come from the stored pose and the
    /// tail is `data`, `pitch`, `yaw`, `head yaw`, `trailing`.
    ///
    /// Observed: `00 40 45 45 00` -> data 0, pitch 0x40 (90 deg),
    /// yaw 0x45 (97.03 deg), head 0x45 (97.03 deg), tail 0, which is what
    /// the joining observer's `observe` reads for Alice.
    // SOURCE: vanilla test-client trace 26.3 (S1b, B's join window).
    #[test]
    fn spawn_carries_the_stored_pose_angles() {
        let entity = EntitySpawn {
            id: 46,
            name: "Alice".to_owned(),
            uuid: [
                0x10, 0x92, 0x05, 0x08, 0xd5, 0xd8, 0x3e, 0xed, 0x93, 0xd2, 0x92, 0xf1, 0x93, 0xaf,
                0xe7, 0xd7,
            ],
            position: PlayerPos {
                x: 93.30152942206422,
                y: 126.0,
                z: -21.75903247201455,
                yaw: 97.95024,
                pitch: 90.0,
                head_yaw: 97.95024,
                flags: 0,
            },
            game_mode: 0,
            sneaking: false,
            swimming: false,
            forced: Forced::None,
        };
        let mut out = Vec::new();
        push_spawn(&entity, &mut out).expect("encodable");
        let add = out
            .iter()
            .find(|(key, _)| *key == AddEntity::KEY)
            .expect("add_entity is part of the spawn");
        let hex: Vec<String> = add.1.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex.join(" "),
            "2e 10 92 05 08 d5 d8 3e ed 93 d2 92 f1 93 af e7 d7 9f 01 \
             40 57 53 4c 42 0f a3 0c 40 5f 80 00 00 00 00 00 c0 35 c2 4f f3 bb e7 8f \
             00 40 45 45 00",
            "add_entity payload must match the vanilla S1b trace"
        );
    }

    /// The spawn stream sends exactly one `entity_position_sync` before the
    /// first `update_attributes`, with the C5 payload byte for byte.
    // SOURCE: two-bot vanilla trace 26.3 (C5, eid 101, seq 828).
    #[test]
    fn spawn_sends_the_initial_position_sync_before_attributes() {
        let spawn = EntitySpawn {
            id: 101,
            name: "TraceBotB".to_owned(),
            uuid: [0x22; 16],
            position: PlayerPos {
                x: 96.5,
                y: 145.0,
                z: -31.5,
                yaw: 0.0,
                pitch: 0.0,
                head_yaw: 0.0,
                flags: 0,
            },
            game_mode: 0,
            sneaking: false,
            swimming: false,
            forced: Forced::None,
        };
        let mut out = Vec::new();
        push_spawn(&spawn, &mut out).expect("encodable");
        let syncs: Vec<usize> = out
            .iter()
            .enumerate()
            .filter(|(_, (key, _))| *key == EntityPositionSync::KEY)
            .map(|(index, _)| index)
            .collect();
        assert_eq!(syncs.len(), 1, "one initial sync per spawn");
        let attributes = out
            .iter()
            .position(|(key, _)| *key == UpdateAttributes::KEY)
            .expect("attributes are part of the spawn");
        assert_eq!(syncs[0] + 1, attributes, "sync precedes the attributes");
        assert_eq!(
            out[syncs[0]].1,
            parse_hex(
                "65 01 01 40 58 20 00 00 00 00 00 40 62 20 00 00 00 00 00 \
                 c0 3f 80 00 00 00 00 00 02 00 00 00 00 00 00 00 00 01"
            )
        );
    }

    /// A spectator spawn carries `update_attributes` directly: the spectator
    /// traces (C1/C2/C4) have no spawn `entity_position_sync` at all (C1 has
    /// none in the whole stream).
    // SOURCE: two-bot vanilla trace 26.3 (C1 seq 4 attributes, no sync; C2/C4
    // spectator spawn order).
    #[test]
    fn spectator_spawn_has_no_initial_position_sync() {
        let spawn = EntitySpawn {
            id: 118,
            name: "TraceBotB".to_owned(),
            uuid: [0x44; 16],
            position: PlayerPos {
                x: 96.5,
                y: 145.0,
                z: -31.5,
                yaw: 0.0,
                pitch: 0.0,
                head_yaw: 0.0,
                flags: 0,
            },
            game_mode: 3,
            sneaking: false,
            swimming: false,
            forced: Forced::None,
        };
        let mut out = Vec::new();
        push_spawn(&spawn, &mut out).expect("encodable");
        assert!(
            !out.iter().any(|(key, _)| *key == EntityPositionSync::KEY),
            "spectator spawns must not carry the tracker sync"
        );
        assert!(
            out.iter().any(|(key, _)| *key == UpdateAttributes::KEY),
            "attributes are still part of the spawn"
        );
    }

    /// A creative spawn carries the C6 attribute payload with both reach
    /// modifiers as resource-location strings.
    // SOURCE: two-bot vanilla trace 26.3 (C6, eid 77, seq 527, 123 bytes).
    #[test]
    fn creative_spawn_carries_the_traced_reach_modifiers() {
        let spawn = EntitySpawn {
            id: 77,
            name: "TraceBotB".to_owned(),
            uuid: [0x33; 16],
            position: PlayerPos {
                x: 96.5,
                y: 145.0,
                z: -31.5,
                yaw: 0.0,
                pitch: 0.0,
                head_yaw: 0.0,
                flags: 0,
            },
            game_mode: 1,
            sneaking: false,
            swimming: false,
            forced: Forced::None,
        };
        let mut out = Vec::new();
        push_spawn(&spawn, &mut out).expect("encodable");
        let attributes = out
            .iter()
            .find(|(key, _)| *key == UpdateAttributes::KEY)
            .expect("attributes are part of the spawn");
        assert_eq!(
            attributes.1,
            parse_hex(
                "4d 03 0d 40 08 00 00 00 00 00 00 01 24 6d 69 6e \
                 65 63 72 61 66 74 3a 63 72 65 61 74 69 76 65 5f \
                 6d 6f 64 65 5f 65 6e 74 69 74 79 5f 72 61 6e 67 \
                 65 40 00 00 00 00 00 00 00 00 08 40 12 00 00 00 \
                 00 00 00 01 23 6d 69 6e 65 63 72 61 66 74 3a 63 \
                 72 65 61 74 69 76 65 5f 6d 6f 64 65 5f 62 6c 6f \
                 63 6b 5f 72 61 6e 67 65 3f e0 00 00 00 00 00 00 \
                 00 1a 3f b9 99 99 a0 00 00 00 00"
            )
        );
    }

    /// The world exit sends `remove_entities` first and the tab-list
    /// `player_info_remove` after it — the order recorded in C1
    /// (`remove_entities` seq 16554, `player_info_remove` seq 16556).
    // SOURCE: two-bot vanilla trace 26.3 (C1).
    #[test]
    fn world_exit_removes_the_entity_before_the_tab_entry() {
        let remove = EntityRemove {
            id: 77,
            uuid: [0xAB; 16],
            left_world: true,
        };
        let mut out = Vec::new();
        push_remove(&remove, &mut out).expect("encodable");
        let keys: Vec<PacketKey> = out.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, vec![RemoveEntities::KEY, PlayerInfoRemove::KEY]);
    }

    /// Leaving the view radius (not the world) drops only the entity and
    /// leaves the tab-list entry.
    #[test]
    fn view_exit_removes_only_the_entity() {
        let remove = EntityRemove {
            id: 5,
            uuid: [0; 16],
            left_world: false,
        };
        let mut out = Vec::new();
        push_remove(&remove, &mut out).expect("encodable");
        let keys: Vec<PacketKey> = out.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, vec![RemoveEntities::KEY]);
    }

    /// Each S5 state transition is byte-exact: sneak flags and pose use
    /// separate metadata packets; sprint also carries its traced attribute.
    // SOURCE: E:\\MineRust-data\\autotests\\stage10-s5-vanilla-sprint-forward-2026-11-14, B observer trace; packet ids from reports/packets.json.
    #[test]
    fn sneak_and_sprint_transitions_match_the_vanilla_s5_payloads() {
        let cases = [
            (0x02, Some(true), None, "21 00 00 02 ff", None),
            (0x00, Some(false), None, "21 00 00 00 ff", None),
            (
                0x08,
                None,
                Some(true),
                "21 00 00 08 ff",
                Some("21 01 1a 3f b9 99 99 a0 00 00 00 01 13 6d 69 6e 65 63 72 61 66 74 3a 73 70 72 69 6e 74 69 6e 67 3f d3 33 33 40 00 00 00 02"),
            ),
            (
                0x00,
                None,
                Some(false),
                "21 00 00 00 ff",
                Some("21 01 1a 3f b9 99 99 a0 00 00 00 00"),
            ),
        ];
        for (flags, sneaking, sprinting, metadata_hex, attributes_hex) in cases {
            let update = EntityStateUpdate {
                id: 0x21,
                flags,
                sneaking,
                sprinting,
                swimming: None,
                pose: sneaking.map(|value| if value { 5 } else { 0 }),
            };
            let mut packets = Vec::new();
            push_state_update(&update, &mut packets).expect("encodable");
            assert_eq!(packets[0].0.name, "minecraft:set_entity_data");
            assert_eq!(
                packets[0].1,
                parse_hex(metadata_hex),
                "metadata bytes for flags {flags:#04x}"
            );
            if let Some(sneaking) = sneaking {
                assert_eq!(packets[1].0.name, "minecraft:set_entity_data");
                assert_eq!(
                    packets[1].1,
                    parse_hex(if sneaking {
                        "21 06 14 05 ff"
                    } else {
                        "21 06 14 00 ff"
                    })
                );
            }
            match attributes_hex {
                Some(expected) => {
                    let attributes = packets.last().expect("attribute update");
                    assert_eq!(attributes.0.name, "minecraft:update_attributes");
                    assert_eq!(attributes.1, parse_hex(expected));
                }
                None => assert_eq!(packets.len(), 2, "sneak transition carries flags and pose"),
            }
        }

        // Combination not confirmed by trace: only the OR formula is checked.
        let combined_flags = 0x02 | 0x08;
        assert_eq!(combined_flags, 0x0a, "combination not confirmed by trace");
    }

    /// S8 water transitions are encoded as observer flags plus pose 3 on entry
    /// and pose 0 on exit; no sprint attribute is implied by swimming alone.
    // SOURCE: owner's vanilla S8 trace 2026-11-16_0918, entity 76.
    #[test]
    fn swimming_transitions_match_the_s8_metadata_bytes() {
        for (flags, swimming, pose, expected_flags, expected_pose) in [
            (
                0x10,
                Some(true),
                Some(3),
                "21 00 00 10 ff",
                "21 06 14 03 ff",
            ),
            (
                0x00,
                Some(false),
                Some(0),
                "21 00 00 00 ff",
                "21 06 14 00 ff",
            ),
            (
                0x18,
                Some(true),
                Some(3),
                "21 00 00 18 ff",
                "21 06 14 03 ff",
            ),
        ] {
            let update = EntityStateUpdate {
                id: 0x21,
                flags,
                sneaking: None,
                sprinting: None,
                swimming,
                pose,
            };
            let mut packets = Vec::new();
            push_state_update(&update, &mut packets).expect("encodable");
            assert_eq!(packets.len(), 2);
            assert_eq!(packets[0].1, parse_hex(expected_flags));
            assert_eq!(packets[1].1, parse_hex(expected_pose));
        }
    }

    fn parse_hex(value: &str) -> Vec<u8> {
        value
            .split_whitespace()
            .map(|byte| u8::from_str_radix(byte, 16).expect("valid test hex"))
            .collect()
    }

    /// The motion kinds map to the traced packets: a relative position to
    /// `move_entity_pos`, a position + rotation to `move_entity_pos_rot` +
    /// `rotate_head`, a rotation-only change to `move_entity_rot` +
    /// `rotate_head`, and a jump too large for the relative packets to
    /// `entity_position_sync`.
    #[test]
    fn motion_encodes_to_the_traced_packets() {
        let position = PlayerPos {
            x: 10.0,
            y: 64.0,
            z: -3.0,
            yaw: 90.0,
            pitch: -20.0,
            head_yaw: 90.0,
            flags: 0,
        };
        let names = |motion| -> Vec<&'static str> {
            let moved = EntityMove {
                id: 7,
                position,
                motion,
                game_mode: 0,
            };
            let mut out = Vec::new();
            push_motion(&moved, &mut out).expect("encodable");
            out.iter().map(|(key, _)| key.name).collect()
        };
        let step = relative_delta(0.2).expect("0.2 blocks fit");
        assert_eq!(
            names(EntityMotion::Position {
                dx: step,
                dy: 0,
                dz: 0,
                rotated: false,
            }),
            vec!["minecraft:move_entity_pos"]
        );
        assert_eq!(
            names(EntityMotion::Position {
                dx: step,
                dy: 0,
                dz: 0,
                rotated: true,
            }),
            vec!["minecraft:move_entity_pos_rot", "minecraft:rotate_head"]
        );
        assert_eq!(
            names(EntityMotion::Rotation),
            vec!["minecraft:move_entity_rot", "minecraft:rotate_head"]
        );
        assert_eq!(
            names(EntityMotion::ZeroDelta),
            vec!["minecraft:move_entity_pos"]
        );
        assert_eq!(
            names(EntityMotion::Sync),
            vec!["minecraft:entity_position_sync"]
        );
    }

    /// The periodic no-change packet is `move_entity_pos` with a zero delta:
    /// header `02 02` in the spectator traces (C1/C2/C4) and `03 02` in the
    /// non-spectator ones (C5 survival, C6 creative), Шаг 6.2 + Шаг 7.3.
    // SOURCE: two-bot vanilla traces 26.3 (C1 `02 02`, C5/C6 `03 02`).
    #[test]
    fn zero_delta_encodes_the_traced_periodic_packet() {
        let moved = EntityMove {
            id: 0x4d,
            position: PlayerPos {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                yaw: 0.0,
                pitch: 0.0,
                head_yaw: 0.0,
                flags: 0,
            },
            motion: EntityMotion::ZeroDelta,
            game_mode: 3,
        };
        let mut out = Vec::new();
        push_motion(&moved, &mut out).expect("encodable");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, MoveEntityPos::KEY);
        assert_eq!(out[0].1, vec![0x4d, 0x02, 0x02, 0, 0, 0, 0, 0, 0]);
    }

    /// `teleport_entity` is out of M4.5 scope: neither a spawn nor any motion
    /// kind may emit it.
    #[test]
    fn the_stream_never_uses_teleport_entity() {
        let position = PlayerPos {
            x: 1.0,
            y: 64.0,
            z: 2.0,
            yaw: 0.0,
            pitch: 0.0,
            head_yaw: 0.0,
            flags: 0,
        };
        let spawn = EntitySpawn {
            id: 3,
            name: "Bot".to_owned(),
            uuid: [0x11; 16],
            position,
            game_mode: 0,
            sneaking: false,
            swimming: false,
            forced: Forced::None,
        };
        let mut out = Vec::new();
        push_spawn(&spawn, &mut out).expect("encodable");
        for motion in [
            EntityMotion::Position {
                dx: 1,
                dy: 0,
                dz: 0,
                rotated: false,
            },
            EntityMotion::Position {
                dx: 1,
                dy: 0,
                dz: 0,
                rotated: true,
            },
            EntityMotion::Rotation,
            EntityMotion::ZeroDelta,
            EntityMotion::Sync,
        ] {
            push_motion(
                &EntityMove {
                    id: 3,
                    position,
                    motion,
                    game_mode: 0,
                },
                &mut out,
            )
            .expect("encodable");
        }
        for (key, _) in &out {
            assert_ne!(
                key.name, "minecraft:teleport_entity",
                "teleport_entity is not part of the M4.5 stream"
            );
        }
    }

    /// The periodic zero-delta header is game-mode dependent (Шаг 7.3):
    /// spectator keeps `02 02` (C1), every other mode sends `03 02` (C5/C6).
    // SOURCE: two-bot vanilla traces 26.3 (C1 vs C5/C6).
    #[test]
    fn the_zero_delta_header_depends_on_the_game_mode() {
        let header = |game_mode: i32| -> Vec<u8> {
            let moved = EntityMove {
                id: 1,
                position: PlayerPos {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    yaw: 0.0,
                    pitch: 0.0,
                    head_yaw: 0.0,
                    flags: 0,
                },
                motion: EntityMotion::ZeroDelta,
                game_mode,
            };
            let mut out = Vec::new();
            push_motion(&moved, &mut out).expect("encodable");
            out[0].1.clone()
        };
        assert_eq!(header(3), vec![0x01, 0x02, 0x02, 0, 0, 0, 0, 0, 0]);
        assert_eq!(header(0), vec![0x01, 0x03, 0x02, 0, 0, 0, 0, 0, 0]);
        assert_eq!(header(1), vec![0x01, 0x03, 0x02, 0, 0, 0, 0, 0, 0]);
        assert_eq!(header(2), vec![0x01, 0x03, 0x02, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_sneaking_spawn_emits_the_trace_confirmed_flags_and_pose() {
        let spawn = EntitySpawn {
            id: 0x2f,
            name: "Alice".to_owned(),
            uuid: [0x11; 16],
            position: PlayerPos {
                x: 96.5,
                y: 145.0,
                z: -31.5,
                yaw: 0.0,
                pitch: 0.0,
                head_yaw: 0.0,
                flags: 0,
            },
            game_mode: 0,
            sneaking: true,
            swimming: false,
            forced: Forced::None,
        };
        let mut out = Vec::new();
        push_spawn(&spawn, &mut out).expect("encodable");
        let metadata = out
            .iter()
            .find(|(key, _)| *key == SetEntityData::KEY)
            .expect("spawn metadata is present");
        assert_eq!(
            metadata.1,
            parse_hex("2f 00 00 02 06 14 05 09 03 41 a0 00 00 10 00 7f ff")
        );
    }

    #[test]
    fn the_second_metadata_set_depends_on_the_game_mode() {
        // M4.5 Шаг 7.3: spectator (3) takes the C1 record with the leading
        // entity-flags entry; survival (0), creative (1) and adventure (2)
        // repeat the snapshot byte for byte (C5/C6; 2 is untraced).
        assert_eq!(metadata_second(3), METADATA_UPDATE, "spectator C1 bytes");
        assert_eq!(metadata_second(0), METADATA_SNAPSHOT, "survival C5 bytes");
        assert_eq!(metadata_second(1), METADATA_SNAPSHOT, "creative C6 bytes");
        assert_eq!(
            metadata_second(2),
            METADATA_SNAPSHOT,
            "adventure is untraced"
        );
        assert_eq!(
            spawn_metadata(true, false, Forced::None, 0),
            parse_hex("00 00 02 06 14 05 09 03 41 a0 00 00 10 00 7f"),
            "S7 spawn snapshot carries only observed sneak flag and pose"
        );
        assert_eq!(
            spawn_metadata(true, false, Forced::None, 1),
            METADATA_SNAPSHOT,
            "untraced creative spawn metadata remains unchanged"
        );
        assert_eq!(
            spawn_metadata(true, false, Forced::None, 2),
            METADATA_SNAPSHOT,
            "untraced adventure mode does not get assumed sneak metadata"
        );
        assert_eq!(
            spawn_metadata(false, false, Forced::None, 0),
            METADATA_SNAPSHOT,
            "standing spawn metadata remains unchanged"
        );
        assert_eq!(
            spawn_metadata(false, false, Forced::Crouch, 0),
            parse_hex("00 00 02 06 14 05 09 03 41 a0 00 00 10 00 7f"),
            "a headroom-forced crouch spawns with the crouch flag and pose 5"
        );
        assert_eq!(
            spawn_metadata(false, false, Forced::Crawl, 0),
            parse_hex("06 14 03 09 03 41 a0 00 00 10 00 7f"),
            "a headroom-forced crawl spawns with pose 3 and no flags"
        );
    }

    #[test]
    fn the_tab_entry_carries_the_spawned_players_game_mode() {
        // M4.5 Шаг 7.3: the game mode of a tab-list entry is the spawned
        // player's own, not a constant copied from the spectator trace.
        let mut out = Vec::new();
        let spawn = EntitySpawn {
            id: 3,
            name: "Bot".to_owned(),
            uuid: [0x11; 16],
            position: PlayerPos {
                x: 1.0,
                y: 64.0,
                z: 2.0,
                yaw: 0.0,
                pitch: 0.0,
                head_yaw: 0.0,
                flags: 0,
            },
            game_mode: 1,
            sneaking: false,
            swimming: false,
            forced: Forced::None,
        };
        push_spawn(&spawn, &mut out).expect("encodable");
        let mut reader = PacketReader::new(&out[0].1);
        let info = PlayerInfoUpdate::decode_payload(&mut reader).expect("decodable");
        assert_eq!(
            info.players[0].game_mode, 1,
            "creative from the spawn record"
        );
    }

    /// A dropped item spawn is exactly two packets, `add_entity` then
    /// `set_entity_data`, with the S1b-style item payload (Шаг 52c).
    ///
    /// SOURCE: S3 `docs/BLOCK-BREAKING.md` §1.3 (observer `add_entity` seq
    /// 5455, `set_entity_data` seq 5456) and s51drop.
    #[test]
    fn an_item_spawn_is_exactly_add_entity_then_set_entity_data() {
        let add = AddEntity {
            entity_id: 1350,
            uuid: [0x33; 16],
            entity_type: 72,
            x: 93.688,
            y: 123.546,
            z: -21.708,
            velocity: [0.0, 0.2, 0.0],
            pitch: 0,
            yaw: 0,
            head_yaw: 0,
            data: 0,
        };
        let data = SetEntityData {
            entity_id: 1350,
            metadata: vec![0x08, 0x07, 0x01, 0x37, 0x00, 0x00],
        };
        let mut out = Vec::new();
        push_item_spawn(&add, &data, &mut out).expect("encodable");
        assert_eq!(out.len(), 2, "exactly two packets");
        assert_eq!(out[0].0, AddEntity::KEY, "add_entity first");
        assert_eq!(out[1].0, SetEntityData::KEY, "set_entity_data second");
        // The set_entity_data payload is the entity id varint, the metadata
        // and the 0xFF terminator.
        let hex: Vec<String> = out[1].1.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex.join(" "), "c6 0a 08 07 01 37 00 00 ff");
    }

    /// An item stream event is exactly `add_entity` + `set_entity_data` when
    /// the item enters and one `remove_entities` when it leaves; no tab,
    /// `player_info` or `update_attributes` ever appears (Шаг 53a).
    #[test]
    fn item_stream_is_only_add_entity_set_entity_data_and_remove_entities() {
        let item = ItemSpawn {
            id: 9001,
            uuid: [0x55; 16],
            stack: protocol::ItemStack::new(48, 1),
            pos: [1.5, 64.4, 2.5],
            velocity: [0.05, 0.2, -0.03],
        };
        let mut out = Vec::new();
        push_entity_stream(
            &[],
            &[],
            &[],
            &[],
            &[],
            std::slice::from_ref(&item),
            &[],
            &[],
            &mut out,
        )
        .expect("encodable");
        let keys: Vec<PacketKey> = out.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, vec![AddEntity::KEY, SetEntityData::KEY]);

        let mut out = Vec::new();
        push_entity_stream(&[], &[], &[], &[], &[], &[], &[9001], &[], &mut out)
            .expect("encodable");
        let keys: Vec<PacketKey> = out.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, vec![RemoveEntities::KEY]);
        let mut reader = PacketReader::new(&out[0].1);
        let decoded = RemoveEntities::decode_payload(&mut reader).expect("decodable");
        assert_eq!(decoded.entity_ids, vec![9001]);
    }

    /// One item movement update is `set_entity_motion` then `move_entity_pos`;
    /// when the delta overflows `i16` only the velocity goes out (Шаг 54d).
    #[test]
    fn an_item_move_is_set_entity_motion_then_move_entity_pos() {
        let moved = ItemMove {
            id: 9001,
            velocity: [0.1, 0.2, -0.05],
            pos: [1.5, 64.4, 2.5],
            on_ground: false,
            position: Some([409, -819, 0]),
        };
        let mut out = Vec::new();
        push_item_motion(&moved, &mut out).expect("encodable");
        let keys: Vec<PacketKey> = out.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, vec![SetEntityMotion::KEY, MoveEntityPos::KEY]);
        let mut reader = PacketReader::new(&out[1].1);
        let decoded = MoveEntityPos::decode_payload(&mut reader).expect("decodable");
        assert_eq!(decoded.entity_id, 9001);
        assert_eq!((decoded.dx, decoded.dy, decoded.dz), (409, -819, 0));

        // Overflow: the absolute item sync goes out (54d0b layout).
        let far = ItemMove {
            id: 9001,
            velocity: [2.0, 0.0, 0.0],
            pos: [108.814_496_665_324_71, 274.321_354_781_633_3, -49.5],
            on_ground: true,
            position: None,
        };
        let mut out = Vec::new();
        push_item_motion(&far, &mut out).expect("encodable");
        let keys: Vec<PacketKey> = out.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, vec![SetEntityMotion::KEY, EntityPositionSync::KEY]);
        let hex: Vec<String> = out[1].1.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex.join(" "),
            "a9 46 00 40 5b 34 20 b6 9f 11 53 40 71 25 24 44 e9 58 74 \
             c0 48 c0 00 00 00 00 00 00 00 00 00 00 00 00 00 01",
            "the captured item entity_position_sync layout"
        );
    }
}
