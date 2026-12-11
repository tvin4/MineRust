//! The dropped item entity (step 51c).
//!
//! `ItemEntity` is the server-side model of one `minecraft:item` entity
//! (protocol id 72): the network id, the uuid, the stack and the fields the
//! later steps move/tick. Step 51 only needs the model and its
//! `set_entity_data` metadata, so the movement rules stay in step 52.
//!
//! SOURCE: the s30/s47drop traces. The item metadata entry is observed as
//! `08 07` (index 8, type 7 = item stack) followed by the stack bytes and the
//! `0xFF` terminator; the stack itself is the `protocol::ItemStack` of 45b
//! (`01 01 00 00` for one stone). The block-drop measurement (51a2) gives the
//! random uuid and `PickupDelay=10`, `Age=0`.

use protocol::ItemStack;
use protocol::Uuid;

/// Metadata entry index of the item stack on an item entity (traces s30/s47drop).
pub const ITEM_STACK_METADATA_INDEX: u8 = 8;
/// Metadata entry type of an item stack (traces s30/s47drop).
pub const ITEM_STACK_METADATA_TYPE: u8 = 7;

/// One dropped item entity.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemEntity {
    /// Network entity id (deterministic allocator, step 51b).
    pub id: i32,
    /// Entity uuid; random per item (51a2: 20/20 unique).
    pub uuid: Uuid,
    /// The dropped stack with its components.
    pub stack: ItemStack,
    /// World position (feet).
    pub pos: [f64; 3],
    /// Velocity (absolute units).
    pub velocity: [f64; 3],
    /// `Age` in ticks; despawns at 6000 (48c).
    pub age: i32,
    /// `PickupDelay`; block drops start at 10 (51a), player drops at 40.
    pub pickup_delay: i32,
    /// Whether the item rested on a block at the end of the last physics tick
    /// (Шаг 54). A grounded item sleeps between its phase ticks.
    pub on_ground: bool,
    /// Ticks since the last motion update was sent to the viewers (Шаг 54d).
    /// Vanilla sends the pair once per 20 ticks (54d0b) and on landing.
    pub ticks_since_update: u32,
    /// Position the last motion update was measured from (Шаг 54d).
    pub last_update_pos: [f64; 3],
    /// Set by the physics pass when a motion update is due this tick; the
    /// visibility pass turns it into the packets and clears it.
    pub update_due: bool,
    /// Active physics ticks since the last merge check (Шаг 56a). A resting item
    /// ticks physics every 4 game ticks, so this reaches 10 after 40 game ticks;
    /// a falling item every game tick, so 10.
    pub merge_ticks: u32,
    /// Set by the physics pass when the merge check is due (Шаг 56a).
    pub merge_due: bool,
    /// Consecutive ticks the item has stood in lava (Шаг 57a); it dies at 2.
    pub lava_ticks: u32,
}

impl ItemEntity {
    /// The metadata entries of `set_entity_data` for this item, without the
    /// `0xFF` terminator.
    ///
    /// Layout observed in the traces: index byte, type byte, then the stack.
    pub fn metadata(&self) -> Vec<u8> {
        let mut out = vec![ITEM_STACK_METADATA_INDEX, ITEM_STACK_METADATA_TYPE];
        let mut writer = protocol::PacketWriter::new();
        self.stack.encode(&mut writer);
        out.extend_from_slice(&writer.into_bytes());
        out
    }

    /// The metadata bytes of `set_entity_data` for this item, `0xFF` terminator
    /// included (Шаг 55c partial pickup).
    pub fn metadata_with_terminator(&self) -> Vec<u8> {
        let mut metadata = self.metadata();
        metadata.push(0xff);
        metadata
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_uuid() -> Uuid {
        protocol::offline_uuid("Drop")
    }

    /// One stone: the metadata bytes match the recorded s47drop/s30 row.
    #[test]
    fn item_metadata_matches_the_recorded_bytes() {
        let item = ItemEntity {
            id: 551,
            uuid: sample_uuid(),
            stack: ItemStack::new(1, 1),
            pos: [100.5, 200.0, -49.5],
            velocity: [0.0, 0.0, 0.0],
            age: 0,
            pickup_delay: 10,
            on_ground: false,
            ticks_since_update: 0,
            last_update_pos: [0.0, 0.0, 0.0],
            update_due: false,
            merge_ticks: 0,
            merge_due: false,
            lava_ticks: 0,
        };
        assert_eq!(item.metadata(), vec![0x08, 0x07, 0x01, 0x01, 0x00, 0x00]);
        // Full set_entity_data payload: id, metadata, 0xFF.
        let packet = protocol::SetEntityData {
            entity_id: item.id,
            metadata: item.metadata(),
        };
        let encoded = packet.encode_payload().expect("encodable");
        assert_eq!(
            encoded,
            vec![0xa7, 0x04, 0x08, 0x07, 0x01, 0x01, 0x00, 0x00, 0xff]
        );
        let mut reader = protocol::PacketReader::new(&encoded);
        let decoded = protocol::SetEntityData::decode_payload(&mut reader).expect("decodable");
        assert_eq!(decoded, packet);
    }

    /// The stack survives a metadata round-trip through the wire codec.
    #[test]
    fn item_stack_roundtrips_through_metadata() {
        let item = ItemEntity {
            id: 7,
            uuid: sample_uuid(),
            stack: ItemStack::new(42, 64),
            pos: [0.0, 0.0, 0.0],
            velocity: [0.0, 0.0, 0.0],
            age: 0,
            pickup_delay: 10,
            on_ground: false,
            ticks_since_update: 0,
            last_update_pos: [0.0, 0.0, 0.0],
            update_due: false,
            merge_ticks: 0,
            merge_due: false,
            lava_ticks: 0,
        };
        let packet = protocol::SetEntityData {
            entity_id: item.id,
            metadata: item.metadata(),
        };
        let encoded = packet.encode_payload().expect("encodable");
        let mut reader = protocol::PacketReader::new(&encoded);
        let decoded = protocol::SetEntityData::decode_payload(&mut reader).expect("decodable");
        assert_eq!(decoded.metadata[..2], [0x08, 0x07]);
        let mut stack_reader = protocol::PacketReader::new(&decoded.metadata[2..]);
        let stack = ItemStack::decode_tail(&mut stack_reader, 1024).expect("stack");
        assert_eq!(stack, item.stack);
    }
}
