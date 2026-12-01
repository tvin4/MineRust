//! Step-30d regression: the `light_update` codec against committed vanilla
//! payloads.
//!
//! `cargo test -p parity --test light_update_fixture`
//!
//! The fixture (`tests/fixtures/light_updates.json`) holds raw vanilla
//! `minecraft:light_update` payloads (hex) plus the coordinates and masks they
//! decode to, extracted from the owner's S22/S26b recordings by
//! `parity/examples/light_update_fixture.rs`. The extractor already proved each
//! packet round-trips; this test repeats the proof in the repository so a
//! change to [`protocol::LightUpdate`] or the shared light framing fails
//! against real vanilla bytes, not against our own encoder.
//!
//! The fixture is data only (no game assets) and the test needs no world, so
//! it runs in every `cargo test --workspace`.

use protocol::{set_bits, LightUpdate, PacketReader, LIGHT_ARRAY_BYTES};

/// The committed fixture (raw payloads in hex).
const FIXTURE: &str = include_str!("fixtures/light_updates.json");

/// Decodes a hex string into bytes.
fn hex_bytes(text: &str) -> Vec<u8> {
    let text = text.trim();
    assert!(
        text.len().is_multiple_of(2),
        "hex string has an odd length: {text}"
    );
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).expect("hex pair"))
        .collect()
}

fn int(entry: &serde_json::Value, field: &str) -> i32 {
    entry[field]
        .as_i64()
        .unwrap_or_else(|| panic!("fixture {field}"))
        .try_into()
        .unwrap_or_else(|_| panic!("fixture {field} out of range"))
}

fn count(entry: &serde_json::Value, field: &str) -> usize {
    usize::try_from(
        entry[field]
            .as_u64()
            .unwrap_or_else(|| panic!("fixture {field}")),
    )
    .expect("count fits usize")
}

#[test]
fn vanilla_light_update_payloads_round_trip() {
    let fixture: serde_json::Value =
        serde_json::from_str(FIXTURE).expect("the light_update fixture is valid JSON");
    let packets = fixture["packets"].as_array().expect("fixture packets");
    assert!(
        packets.len() >= 8,
        "the fixture needs at least 8 packets, has {}",
        packets.len()
    );

    let mut block_only = 0_usize;
    let mut sky_bearing = 0_usize;
    let mut total_bytes = 0_usize;
    for entry in packets {
        let payload = hex_bytes(entry["payload"].as_str().expect("payload"));
        total_bytes += payload.len();
        let mut reader = PacketReader::new(&payload);
        let update = LightUpdate::decode_payload(&mut reader).expect("decode a vanilla payload");
        reader
            .ensure_empty()
            .expect("a vanilla payload has no trailing byte");

        let (x, z) = (int(entry, "chunkX"), int(entry, "chunkZ"));
        assert_eq!(
            (update.chunk_x, update.chunk_z),
            (x, z),
            "chunk coordinates"
        );
        assert_eq!(
            update.light.sky_mask,
            hex_bytes(entry["skyMask"].as_str().expect("skyMask")),
            "({x},{z}): sky mask"
        );
        assert_eq!(
            update.light.block_mask,
            hex_bytes(entry["blockMask"].as_str().expect("blockMask")),
            "({x},{z}): block mask"
        );
        assert_eq!(
            update.light.empty_sky_mask,
            hex_bytes(entry["emptySkyMask"].as_str().expect("emptySkyMask")),
            "({x},{z}): empty sky mask"
        );
        assert_eq!(
            update.light.empty_block_mask,
            hex_bytes(entry["emptyBlockMask"].as_str().expect("emptyBlockMask")),
            "({x},{z}): empty block mask"
        );
        assert_eq!(
            update.light.sky_arrays.len(),
            count(entry, "skyArrays"),
            "({x},{z}): sky array count"
        );
        assert_eq!(
            update.light.block_arrays.len(),
            count(entry, "blockArrays"),
            "({x},{z}): block array count"
        );

        // The arrays follow the mask bits, bottom-up, one full nibble array each.
        assert_eq!(
            set_bits(&update.light.sky_mask).len(),
            update.light.sky_arrays.len(),
            "({x},{z}): one sky array per mask bit"
        );
        assert_eq!(
            set_bits(&update.light.block_mask).len(),
            update.light.block_arrays.len(),
            "({x},{z}): one block array per mask bit"
        );
        for array in update
            .light
            .sky_arrays
            .iter()
            .chain(update.light.block_arrays.iter())
        {
            assert_eq!(array.len(), LIGHT_ARRAY_BYTES, "({x},{z}): array length");
        }

        let encoded = update.encode_payload().expect("encode");
        assert_eq!(
            encoded, payload,
            "({x},{z}): re-encoded payload differs from the vanilla bytes"
        );

        if update.light.sky_mask.is_empty() {
            block_only += 1;
        } else {
            sky_bearing += 1;
        }
    }

    eprintln!(
        "light_update fixture: {} packet(s), {total_bytes} payload bytes, {block_only} block-only, \
         {sky_bearing} with sky",
        packets.len()
    );
    assert!(block_only >= 1, "the fixture has no block-only packet");
    assert!(sky_bearing >= 1, "the fixture has no packet with sky light");
}
