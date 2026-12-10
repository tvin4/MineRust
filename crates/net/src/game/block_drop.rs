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

use super::block_action::deliver;
use super::item_entity::ItemEntity;
use super::messages::{PlayerId, ServerMessage};
use super::scheduler::Scheduler;
use crate::store::ChunkStore;

/// Protocol id of `minecraft:item` in 26.3 (`add_entity`, s30/s47drop).
pub const ITEM_ENTITY_TYPE: i32 = 72;

/// The data a break needs to turn a block state into a dropped item (Шаг 52c).
///
/// `loot` names the drop item of a block (Шаг 52a) and `registries` resolves
/// that name to the item protocol id. Either being `None` (or a block missing
/// from either) means no drop — a missing report never invents an item. In
/// creative the caller passes [`DropRules::none`], since vanilla leaves no
/// item.
#[derive(Debug, Clone, Copy, Default)]
pub struct DropRules<'a> {
    /// Block → primary survival drop item name (Шаг 52a).
    pub loot: Option<&'a data::LootTables>,
    /// `minecraft:item` name → protocol id (the registries report).
    pub registries: Option<&'a data::RegistryIds>,
}

impl DropRules<'_> {
    /// Rules that resolve no drop.
    pub fn none() -> Self {
        Self::default()
    }
}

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

/// Spawns the item a broken block leaves and sends the two packets to every
/// player of the scheduler, in trace order (`add_entity`, then
/// `set_entity_data`).
///
/// Returns the spawned item's network id, or `None` when nothing drops: no
/// drop report, a block missing from the loot table, or a drop name the
/// registries do not know. A missing report never invents an item.
///
/// The audience is every online player — the same one `block_update` gets
/// until proper item visibility arrives in Шаг 53; a client that cannot see
/// the chunk simply ignores the ids. The item is inserted into the region that
/// owns its chunk and its velocity/age stay server-side (the client only reads
/// the spawn position until the physics of Шаг 54 moves it).
pub(super) fn spawn_block_drop(
    scheduler: &mut Scheduler,
    drops: DropRules<'_>,
    store: &ChunkStore,
    state: i32,
    position: protocol::Position,
) -> Option<i32> {
    let loot = drops.loot?;
    let registries = drops.registries?;
    let block_name = store.blocks().block_name(state)?;
    let drop_name = loot.drop_item(block_name)?;
    let item_id = registries.entry_id("minecraft:item", drop_name)?;

    let id = scheduler.allocate_entity_id();
    // The scatter is uniform in ±0.25 (position) and ±0.1 (velocity): scale
    // the signed stream before the helper's own clamp, so the clamp is only a
    // safety net instead of flattening the distribution's tails.
    let block = [position.x, position.y, position.z];
    let (px, py, pz) = {
        let rng = scheduler.drop_rng();
        (
            rng.signed() * 0.25,
            rng.signed() * 0.25,
            rng.signed() * 0.25,
        )
    };
    let (vx, vz) = {
        let rng = scheduler.drop_rng();
        (rng.signed() * 0.2, rng.signed() * 0.2)
    };
    let uuid = scheduler.drop_rng().fill_uuid();
    let pos = drop_position(block, px, py, pz);
    let velocity = drop_velocity(vx, 0.0, vz);
    let stack = ItemStack::new(item_id, 1);

    let item = ItemEntity {
        id,
        uuid,
        stack: stack.clone(),
        pos,
        velocity,
        age: 0,
        pickup_delay: 10,
    };
    let (add, data) = spawn_item(id, uuid, stack, pos, velocity);
    scheduler.insert_item(item);

    let recipients: Vec<PlayerId> = scheduler
        .regions()
        .iter()
        .flat_map(|region| region.player_ids())
        .collect();
    for player in recipients {
        deliver(
            scheduler,
            player,
            ServerMessage::SpawnItem {
                add,
                data: data.clone(),
            },
        );
    }
    Some(id)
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
