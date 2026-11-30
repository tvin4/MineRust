//! Real-trace checks for `trace-dump`.
//!
//! The payloads in `parity::dump`'s unit tests are copied from real runs; this
//! test additionally scans a whole recording when the owner points
//! `MINERUST_TRACE_DIR` at a directory of `proxy-conn-*.jsonl` files (for
//! example an autotest run's `mcproxy` folder). It is skipped without the
//! variable so CI and machines without the data stay green.

use parity::dump::{decode_fields, read_rows};
use parity::from_base64;

/// The packet names `trace-dump` has codecs for.
const DECODED: &[&str] = &[
    "minecraft:player_position",
    "minecraft:accept_teleportation",
    "minecraft:use_item_on",
    "minecraft:block_update",
    "minecraft:block_changed_ack",
    "minecraft:player_action",
    "minecraft:block_destruction",
    "minecraft:level_event",
    "minecraft:move_player_pos",
    "minecraft:move_player_pos_rot",
    "minecraft:move_player_rot",
    "minecraft:move_player_status_only",
];

#[test]
fn every_decoded_packet_in_a_real_trace_consumes_its_payload() {
    let Ok(dir) = std::env::var("MINERUST_TRACE_DIR") else {
        eprintln!("MINERUST_TRACE_DIR not set; skipping the real-trace scan");
        return;
    };
    let mut checked = 0usize;
    let mut files = 0usize;
    for entry in std::fs::read_dir(&dir).expect("trace directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
            continue;
        }
        files += 1;
        for row in read_rows(&path).expect("trace row") {
            if !DECODED.contains(&row.name.as_str()) {
                continue;
            }
            let payload = from_base64(&row.b64).expect("valid base64 in the trace");
            let fields = decode_fields(&row.name, &payload)
                .unwrap_or_else(|| panic!("{}: codec does not match the payload", row.name));
            assert_eq!(
                fields.trailing,
                None,
                "{} at seq {}: {} bytes left after the codec",
                row.name,
                row.seq,
                fields.trailing.unwrap_or_default()
            );
            checked += 1;
        }
    }
    assert!(files > 0, "no proxy-conn-*.jsonl under {dir}");
    assert!(checked > 0, "no decodable packets under {dir}");
    eprintln!("decoded {checked} packets from {files} trace file(s)");
}
