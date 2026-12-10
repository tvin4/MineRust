//! Block-break item spawn helpers (step 51d).
//!
//! The position/velocity formulas come from the s47drop/s51drop records
//! (`docs/STEP40-VANILLA-TRACES.md` 7.13) and the LpVec3 wire velocity from
//! 50a. The block→item mapping and the region ownership are *not* here: the
//! item protocol-id registry is not wired into the server yet, and the item
//! visibility/stream layer is step 52. This module is the tested packet layer
//! the later wiring calls.
//!
//! SOURCE: 20 block breaks at (100,200,-50) with the player three blocks away
//! (s51drop): x/z = block centre ±0.25, y = block.y + 0.4 ±0.25 (the +0.4 is
//! `unverified`, the ±0.25 is measured); spawn velocity (±0.1, +0.2, ±0.1)
//! and `PickupDelay=10`, `Age=0` are the s47drop rows.

use protocol::{AddEntity, ItemStack, SetEntityData, Uuid};

/// Protocol id of `minecraft:item` in 26.3 (`add_entity`, s30/s47drop).
pub const ITEM_ENTITY_TYPE: i32 = 72;

/// Spawn position of a block drop: block centre, ±0.25 horizontal, +0.4
/// vertical (the vertical constant is `unverified`, see the module docs).
pub fn drop_position(block: [i32; 3], rx: f64, ry: f64, rz: f64) -> [f64; 3] {
    [
        f64::from(block[0]) + 0.5 + rx.clamp(-0.25, 0.25),
        f64::from(block[1]) + 0.4 + ry.clamp(-0.25, 0.25),
        f64::from(block[2]) + 0.5 + rz.clamp(-0.25, 0.25),
    ]
}

/// Spawn velocity of a block drop: `(±0.1, +0.2, ±0.1)` from two independent
/// uniforms in `-0.1..0.1` (s47drop: `Motion` x/z random, y = +0.2).
pub fn drop_velocity(rx: f64, _ry: f64, rz: f64) -> [f64; 3] {
    let unit = |v: f64| (v * 0.5).clamp(-0.1, 0.1);
    [unit(rx), 0.2, unit(rz)]
}

/// Builds the two packets a break sends for one dropped item, in trace order:
/// `add_entity` (type 72, LpVec3 velocity) then `set_entity_data` (the stack).
pub fn spawn_item(
    id: i32,
    uuid: Uuid,
    stack: ItemStack,
    position: [f64; 3],
    velocity: [f64; 3],
) -> (AddEntity, SetEntityData) {
    let add = AddEntity {
        entity_id: id,
        uuid,
        entity_type: ITEM_ENTITY_TYPE,
        x: position[0],
        y: position[1],
        z: position[2],
        velocity,
        // The traces show pitch/yaw/head 0 for item spawns.
        pitch: 0,
        yaw: 0,
        head_yaw: 0,
        data: 0,
    };
    // The stack bytes are the metadata tail; keep the caller's stack.
    let mut head = vec![0x08u8, 0x07];
    let mut writer = protocol::PacketWriter::new();
    stack.encode(&mut writer);
    head.extend_from_slice(&writer.into_bytes());
    (
        add,
        SetEntityData {
            entity_id: id,
            metadata: head,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_position_uses_the_recorded_offset() {
        let p = drop_position([100, 200, -50], 0.0, 0.0, 0.0);
        assert_eq!(p, [100.5, 200.4, -49.5]);
        let clamped = drop_position([100, 200, -50], 9.0, -9.0, 0.5);
        assert_eq!(clamped, [100.75, 200.15, -49.25]);
    }

    #[test]
    fn drop_velocity_is_the_recorded_shape() {
        assert_eq!(drop_velocity(0.0, 0.0, 0.0), [0.0, 0.2, 0.0]);
        let v = drop_velocity(0.2, 0.0, 0.2);
        assert!((v[0] - 0.1).abs() < 1e-12);
        assert_eq!(v[1], 0.2);
        assert!((v[2] - 0.1).abs() < 1e-12);
    }

    #[test]
    fn spawn_packets_match_the_recorded_item_metadata() {
        let (add, data) = spawn_item(
            551,
            protocol::offline_uuid("Drop"),
            ItemStack::new(1, 1),
            [100.5, 200.4, -49.5],
            [0.0, 0.2, 0.0],
        );
        assert_eq!(add.entity_type, ITEM_ENTITY_TYPE);
        assert_eq!(data.metadata, vec![0x08, 0x07, 0x01, 0x01, 0x00, 0x00]);
        // add_entity round-trips through the LpVec3 codec and keeps the id.
        let encoded = add.encode_payload().expect("encodable");
        let mut reader = protocol::PacketReader::new(&encoded);
        let decoded = AddEntity::decode_payload(&mut reader).expect("decodable");
        assert_eq!(decoded.entity_id, 551);
        assert_eq!(decoded.entity_type, ITEM_ENTITY_TYPE);
        assert!((decoded.velocity[1] - 0.2).abs() < 1e-3);
        assert_eq!(data.encode_payload().expect("encodable"), {
            let mut w = vec![0xa7, 0x04];
            w.extend_from_slice(&[0x08, 0x07, 0x01, 0x01, 0x00, 0x00, 0xff]);
            w
        });
    }
}
