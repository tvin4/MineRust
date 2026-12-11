//! Clientbound entity packets of the M4.5 visibility stream: add, remove and
//! tab-list removal.
//!
//! Every layout is taken from the two-bot vanilla trace (scenarios С1–С4,
//! `docs/ARCH-M4.md` §6) and each codec's test reproduces a recorded payload
//! byte for byte. Bytes whose meaning the trace does not establish are
//! carried explicitly and marked «не установлено» — nothing is guessed.
//!
//! SOURCE: two-bot vanilla trace of 26.3 (byte layout observed), not wiki.

use super::packet_impl::play_packet;
use super::read_count;
use crate::codec::{CodecError, PacketReader, PacketWriter, Uuid};

/// Add Entity: spawns one entity in the observer's world.
///
/// Observed payload (Шаг 43a, from the records): `VarInt` entity id, 16-byte
/// UUID, `VarInt` entity type, three `f64` coordinates, the velocity vector,
/// `u8 pitch`, `u8 yaw`, `u8 head yaw`, `VarInt data`.
///
/// The velocity is an [`LpVec3`](crate::encode_lp_vec3) (step 50a): a zero
/// vector is one `0x00` byte, otherwise six bytes plus an optional `VarInt`
/// continuation. That is why the zero-velocity payloads are 5 tail bytes
/// (`00`, three angles, `00`) while moving item spawns are 10.
///
/// The angle order is verified by the S1b player spawn, whose pitch/yaw match
/// the observer's `observe` reading (`00 40 45 45 00` with zero velocity:
/// pitch 0x40 = 90 deg, yaw 0x45 = 97.03 deg, head 0x45, data 0).
///
/// SOURCE: S1/S1b player spawns, s30/s33 item spawns and the s50vec sweep
/// (25 samples, zero threshold and continuation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AddEntity {
    /// Entity id assigned by the server for this connection.
    pub entity_id: i32,
    /// Offline UUID of the player.
    pub uuid: Uuid,
    /// Entity type id (159 for the traced player).
    pub entity_type: i32,
    /// X coordinate.
    pub x: f64,
    /// Y coordinate.
    pub y: f64,
    /// Z coordinate.
    pub z: f64,
    /// Velocity vector in the coded doubles (see [`crate::encode_lp_vec3`]).
    pub velocity: [f64; 3],
    /// Pitch angle byte (`u8`, 360/256 per unit).
    pub pitch: u8,
    /// Yaw angle byte (`u8`, 360/256 per unit).
    pub yaw: u8,
    /// Head yaw angle byte (`u8`, 360/256 per unit).
    pub head_yaw: u8,
    /// Entity-specific `VarInt`; `0` in every recorded spawn.
    pub data: i32,
}

impl AddEntity {
    /// Encodes the payload (packet id excluded).
    pub fn encode_payload(&self) -> Result<Vec<u8>, CodecError> {
        let mut writer = PacketWriter::new();
        writer.write_varint(self.entity_id);
        writer.write_uuid(self.uuid);
        writer.write_varint(self.entity_type);
        writer.write_f64(self.x);
        writer.write_f64(self.y);
        writer.write_f64(self.z);
        writer.write_bytes(&crate::encode_lp_vec3(self.velocity));
        writer.write_u8(self.pitch);
        writer.write_u8(self.yaw);
        writer.write_u8(self.head_yaw);
        writer.write_varint(self.data);
        Ok(writer.into_bytes())
    }

    /// Decodes the payload; the packet id must already be consumed.
    ///
    /// The velocity width is chosen from the remaining payload: the zero form
    /// is `0x00`, the moving form is six bytes. Both are tried; a payload that
    /// only one form consumes exactly is taken, and when both parse (the
    /// `unverified` corner above) the zero form wins. The last `VarInt data`
    /// closes the payload, so no trailing bytes are left.
    pub fn decode_payload(reader: &mut PacketReader<'_>) -> Result<Self, CodecError> {
        let entity_id = reader.read_varint()?;
        let uuid = reader.read_uuid()?;
        let entity_type = reader.read_varint()?;
        let x = reader.read_f64()?;
        let y = reader.read_f64()?;
        let z = reader.read_f64()?;
        let remaining = reader.remaining();
        let rest = reader.read_bytes(remaining)?.to_vec();
        let (velocity, pitch, yaw, head_yaw, data) = decode_tail(&rest)?;
        Ok(Self {
            entity_id,
            uuid,
            entity_type,
            x,
            y,
            z,
            velocity,
            pitch,
            yaw,
            head_yaw,
            data,
        })
    }
}

/// Decodes the [`LpVec3`](crate::decode_lp_vec3) velocity, the three angle
/// bytes and the trailing `VarInt data`; see [`AddEntity::decode_payload`].
fn decode_tail(rest: &[u8]) -> Result<([f64; 3], u8, u8, u8, i32), CodecError> {
    let (velocity, consumed) = crate::decode_lp_vec3_slice(rest)?;
    let mut tail = PacketReader::new(&rest[consumed..]);
    let pitch = tail.read_u8()?;
    let yaw = tail.read_u8()?;
    let head_yaw = tail.read_u8()?;
    let data = tail.read_varint()?;
    tail.ensure_empty()?;
    Ok((velocity, pitch, yaw, head_yaw, data))
}

play_packet!(AddEntity, 0x01, "minecraft:add_entity");

/// Set Entity Motion (clientbound, play id 103): the velocity update for one
/// entity (step 50a).
///
/// Payload: `VarInt` entity id followed by an [`LpVec3`](crate::encode_lp_vec3)
/// velocity. SOURCE: s49vec/s50vec item motion packets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetEntityMotion {
    /// Entity whose velocity changes.
    pub entity_id: i32,
    /// New velocity in absolute units.
    pub velocity: [f64; 3],
}

impl SetEntityMotion {
    /// Encodes the payload (packet id excluded).
    pub fn encode_payload(&self) -> Result<Vec<u8>, CodecError> {
        let mut writer = PacketWriter::new();
        writer.write_varint(self.entity_id);
        writer.write_bytes(&crate::encode_lp_vec3(self.velocity));
        Ok(writer.into_bytes())
    }

    /// Decodes the payload; the packet id must already be consumed.
    pub fn decode_payload(reader: &mut PacketReader<'_>) -> Result<Self, CodecError> {
        let entity_id = reader.read_varint()?;
        let velocity = crate::decode_lp_vec3(reader)?;
        Ok(Self {
            entity_id,
            velocity,
        })
    }
}

play_packet!(SetEntityMotion, 0x67, "minecraft:set_entity_motion");

/// Remove Entities: drops entities from the client's world.
///
/// Observed payload (len 2 for one entity): `VarInt` count followed by that
/// many entity ids.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemoveEntities {
    /// Entity ids to remove.
    pub entity_ids: Vec<i32>,
}

impl RemoveEntities {
    /// Encodes the payload (packet id excluded).
    pub fn encode_payload(&self) -> Result<Vec<u8>, CodecError> {
        let mut writer = PacketWriter::new();
        writer.write_varint(self.entity_ids.len() as i32);
        for entity_id in &self.entity_ids {
            writer.write_varint(*entity_id);
        }
        Ok(writer.into_bytes())
    }

    /// Decodes the payload; the packet id must already be consumed.
    pub fn decode_payload(reader: &mut PacketReader<'_>) -> Result<Self, CodecError> {
        let count = read_count(reader)?;
        let mut entity_ids = Vec::with_capacity(count.min(64));
        for _ in 0..count {
            entity_ids.push(reader.read_varint()?);
        }
        Ok(Self { entity_ids })
    }
}

play_packet!(RemoveEntities, 0x4E, "minecraft:remove_entities");

/// Take Item Entity: a collector picks up an item entity.
///
/// Sent to **every** player tracking the item, not only the collector (7.8,
/// `s48pickup2`). Payload: `VarInt itemEntityId`, `VarInt collectorId`, `VarInt
/// count` (the size of the picked-up stack, not the number of entities).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TakeItemEntity {
    /// Item entity being picked up.
    pub item_entity_id: i32,
    /// Player that collected it.
    pub collector_id: i32,
    /// Size of the picked-up stack.
    pub count: i32,
}

impl TakeItemEntity {
    /// Encodes the payload (packet id excluded).
    pub fn encode_payload(&self) -> Result<Vec<u8>, CodecError> {
        let mut writer = PacketWriter::new();
        writer.write_varint(self.item_entity_id);
        writer.write_varint(self.collector_id);
        writer.write_varint(self.count);
        Ok(writer.into_bytes())
    }

    /// Decodes the payload; the packet id must already be consumed.
    pub fn decode_payload(reader: &mut PacketReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            item_entity_id: reader.read_varint()?,
            collector_id: reader.read_varint()?,
            count: reader.read_varint()?,
        })
    }
}

play_packet!(TakeItemEntity, 0x7F, "minecraft:take_item_entity");

/// Player Info Remove: removes players from the tab list.
///
/// Observed payload (len 17): `VarInt` count followed by that many UUIDs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayerInfoRemove {
    /// UUIDs to remove.
    pub uuids: Vec<Uuid>,
}

impl PlayerInfoRemove {
    /// Encodes the payload (packet id excluded).
    pub fn encode_payload(&self) -> Result<Vec<u8>, CodecError> {
        let mut writer = PacketWriter::new();
        writer.write_varint(self.uuids.len() as i32);
        for uuid in &self.uuids {
            writer.write_uuid(*uuid);
        }
        Ok(writer.into_bytes())
    }

    /// Decodes the payload; the packet id must already be consumed.
    pub fn decode_payload(reader: &mut PacketReader<'_>) -> Result<Self, CodecError> {
        let count = read_count(reader)?;
        let mut uuids = Vec::with_capacity(count.min(64));
        for _ in 0..count {
            uuids.push(reader.read_uuid()?);
        }
        Ok(Self { uuids })
    }
}

play_packet!(PlayerInfoRemove, 0x46, "minecraft:player_info_remove");

/// Swing Animation: replays the arm-swing animation of an entity for its
/// observers.
///
/// Observed payload (len 5): `VarInt` entity id, then three constant bytes
/// `00 01 06`. The meaning of the tail is «не установлено»; no other hand or
/// animation was observed, so only these bytes are reproduced.
// SOURCE: vanilla S3 trace (2026-11-14_1644, B seq 3130..5393): all 11
// payloads are identical, `8a 08 00 01 06` for entity 1034.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwingAnimation {
    /// Entity id.
    pub entity_id: i32,
    /// The constant tail `00 01 06`, carried as recorded («не установлено»).
    pub tail: [u8; 3],
}

impl SwingAnimation {
    /// The tail bytes every observed payload carries.
    pub const TRACED_TAIL: [u8; 3] = [0x00, 0x01, 0x06];

    /// Encodes the payload (packet id excluded).
    pub fn encode_payload(&self) -> Result<Vec<u8>, CodecError> {
        let mut writer = PacketWriter::new();
        writer.write_varint(self.entity_id);
        writer.write_bytes(&self.tail);
        Ok(writer.into_bytes())
    }

    /// Decodes the payload; the packet id must already be consumed.
    pub fn decode_payload(reader: &mut PacketReader<'_>) -> Result<Self, CodecError> {
        let entity_id = reader.read_varint()?;
        let bytes = reader.read_bytes(3)?;
        Ok(Self {
            entity_id,
            tail: [bytes[0], bytes[1], bytes[2]],
        })
    }
}

play_packet!(SwingAnimation, 0x7B, "minecraft:swing_animation");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::test_support::{check, hex, uuid};
    use crate::packets::PlayerInfoEntry;

    #[test]
    fn add_entity_matches_the_recorded_join_packet() {
        check(
            AddEntity {
                entity_id: 77,
                uuid: uuid("b3b03a004714337e810352c60a6c836f"),
                entity_type: 159,
                x: 96.5,
                y: 145.0,
                z: -31.5,
                velocity: [0.0, 0.0, 0.0],
                pitch: 0,
                yaw: 0,
                head_yaw: 0,
                data: 0,
            },
            "4db3b03a004714337e810352c60a6c836f9f0140582000000000004062200000000000c03f8000000000000000000000",
            AddEntity::encode_payload,
            AddEntity::decode_payload,
        );
    }

    /// The S1b vanilla trace's spawn of the posed player, byte for byte.
    ///
    /// With zero velocity the bytes are `00` (zero vehicle), `pitch`, `yaw`,
    /// `head yaw`, `data`; the values match the observer's own `observe`
    /// reading for Alice (yaw 97.03 deg, pitch 90 deg):
    /// `00 40 45 45 00`.
    #[test]
    fn add_entity_tail_order_matches_the_pose_trace() {
        check(
            AddEntity {
                entity_id: 46,
                uuid: uuid("10920508d5d83eed93d292f193afe7d7"),
                entity_type: 159,
                x: 93.30152942206422,
                y: 126.0,
                z: -21.75903247201455,
                velocity: [0.0, 0.0, 0.0],
                pitch: 0x40,
                yaw: 0x45,
                head_yaw: 0x45,
                data: 0,
            },
            "2e10920508d5d83eed93d292f193afe7d79f014057534c420fa30c405f800000000000c035c24ff3bbe78f0040454500",
            AddEntity::encode_payload,
            AddEntity::decode_payload,
        );
    }

    #[test]
    fn add_entity_items_match_the_s30_records() {
        // SOURCE: s30 vanilla trace (step 40). Zero-velocity items carry the
        // one-byte zero marker; moving items carry three i16 (the same values
        // their set_entity_motion rows repeat).
        for (raw, id, uuid_hex, x, y, z, velocity, yaw) in [
            (
                "048c4e8adee72e488594e49f87fdd665b3484052b0936f508fbdc044800000000000c053df2bf653452a0000690000",
                4,
                "8c4e8adee72e488594e49f87fdd665b3",
                74.75899870745975,
                -41.0,
                -79.4870582402406,
                [0.0, 0.0, 0.0],
                0x69u8,
            ),
            (
                "14040e045975a040718b778d2fe580ceed484062702b104c4659bff00000000000003fec0000000000000000700000",
                20,
                "040e045975a040718b778d2fe580ceed",
                147.5052567949049,
                -1.0,
                0.875,
                [0.0, 0.0, 0.0],
                0x70u8,
            ),
            (
                "1aa62bec956acb4d5c92b7cbeb30a4bf4f4840626988c203dd2bbff00000000000003fec000000000000f9ff7ffef5c100c40000",
                26,
                "a62bec956acb4d5c92b7cbeb30a4bf4f",
                147.29794407610584,
                -1.0,
                0.875,
                [0.0, -0.039980467557834354, 0.0],
                0xc4,
            ),
            (
                "17a424c8c2f7ae4f4ea02e327099d8cf6348406347a11a512952402c00000000000040037e7a176328e3f9ff7ffeeb8100aa0000",
                23,
                "a424c8c2f7ae4f4ea02e327099d8cf63",
                154.23841586925352,
                14.0,
                2.4367563082824844,
                [0.0, -0.08002197399743638, 0.0],
                0xaa,
            ),
        ] {
            let bytes = hex(raw);
            let mut reader = PacketReader::new(&bytes);
            let packet = AddEntity::decode_payload(&mut reader).expect("decodable item");
            reader.ensure_empty().expect("the whole item add_entity");
            assert_eq!(packet.entity_id, id);
            assert_eq!(packet.entity_type, 72);
            assert_eq!(packet.uuid, uuid(uuid_hex));
            assert_eq!(packet.x, x);
            assert_eq!(packet.y, y);
            assert_eq!(packet.z, z);
            for (got, want) in packet.velocity.iter().zip(velocity.iter()) {
                assert!((got - want).abs() < 1e-6, "velocity {got} vs {want}");
            }
            assert_eq!(packet.data, 0);
            assert_eq!(packet.pitch, 0);
            assert_eq!(packet.yaw, yaw);
            assert_eq!(packet.head_yaw, 0);
            assert_eq!(packet.encode_payload().expect("encodable"), bytes);
        }
    }

    #[test]
    fn remove_entities_matches_the_recorded_leave() {
        check(
            RemoveEntities {
                entity_ids: vec![77],
            },
            "014d",
            RemoveEntities::encode_payload,
            RemoveEntities::decode_payload,
        );
    }

    #[test]
    fn player_info_remove_matches_the_recorded_uuid() {
        check(
            PlayerInfoRemove {
                uuids: vec![uuid("b3b03a004714337e810352c60a6c836f")],
            },
            "01b3b03a004714337e810352c60a6c836f",
            PlayerInfoRemove::encode_payload,
            PlayerInfoRemove::decode_payload,
        );
    }

    /// The S3 vanilla swing payload, byte for byte: entity 1034 (`8a 08`)
    /// plus the constant tail `00 01 06`.
    // SOURCE: vanilla S3 trace (2026-11-14_1644, B seq 3130), all 11 payloads
    // identical.
    #[test]
    fn swing_animation_matches_the_recorded_s3_payload() {
        check(
            SwingAnimation {
                entity_id: 1034,
                tail: SwingAnimation::TRACED_TAIL,
            },
            "8a08000106",
            SwingAnimation::encode_payload,
            SwingAnimation::decode_payload,
        );
    }

    #[test]
    fn player_info_update_matches_the_recorded_other_player() {
        use crate::packets::PlayerInfoUpdate;

        // The join stream of another player, exactly as recorded for B.
        let packet = PlayerInfoUpdate {
            players: vec![PlayerInfoEntry {
                uuid: uuid("b3b03a004714337e810352c60a6c836f"),
                name: "TraceBotB".to_owned(),
                properties: Vec::new(),
                game_mode: 3,
                listed: true,
                latency: 0,
            }],
        };
        let expected = crate::packets::test_support::hex(
            "ff01b3b03a004714337e810352c60a6c836f095472616365426f74420000030100000001",
        );
        assert_eq!(packet.encode_payload().expect("encodable"), expected);
        let mut reader = PacketReader::new(&expected);
        let decoded = PlayerInfoUpdate::decode_payload(&mut reader).expect("decodable");
        assert_eq!(decoded, packet);
        reader.ensure_empty().expect("no trailing bytes");
    }
}
