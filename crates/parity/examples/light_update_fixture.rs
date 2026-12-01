//! Step-30d fixture extractor: raw vanilla `minecraft:light_update` payloads.
//!
//! ```text
//! cargo run -p parity --example light_update_fixture -- <out.json> [--limit N] <trace.jsonl>...
//! ```
//!
//! Every recorded payload is decoded with [`protocol::LightUpdate`] and
//! encoded back; the extractor refuses a packet that does not round-trip byte
//! for byte, so the committed fixture is known to be a faithful product of the
//! codec. One packet per distinct mask/array signature is kept (default 10),
//! which keeps the committed file small while covering the S22 and S26b shapes
//! (block-only, sky-only, empty masks, several arrays).
//!
//! The traces stay the owner's files (`E:\MineRust-data`); the extracted JSON
//! is committed under `crates/parity/tests/fixtures` as plain hex.

use std::collections::BTreeSet;
use std::error::Error;
use std::path::Path;

use parity::dump::read_rows;
use parity::from_base64;
use protocol::{LightUpdate, PacketReader};
use serde_json::json;

type FixtureError = Box<dyn Error>;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Coarse shape of one packet: what the masks and array groups look like.
fn signature(packet: &LightUpdate) -> (Vec<u8>, Vec<u8>, usize, usize) {
    (
        packet.light.sky_mask.clone(),
        packet.light.block_mask.clone(),
        packet.light.empty_sky_mask.len(),
        packet.light.block_arrays.len(),
    )
}

fn main() -> Result<(), FixtureError> {
    let mut out_path: Option<String> = None;
    let mut limit = 10_usize;
    let mut traces: Vec<String> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--limit" => {
                let value = args.next().ok_or("--limit needs a number")?;
                limit = value.parse()?;
            }
            _ if out_path.is_none() => out_path = Some(arg),
            _ => traces.push(arg),
        }
    }
    let out_path =
        out_path.ok_or("usage: light_update_fixture <out.json> [--limit N] <trace.jsonl>...")?;
    if traces.is_empty() {
        return Err("usage: light_update_fixture <out.json> [--limit N] <trace.jsonl>...".into());
    }

    let mut seen: BTreeSet<(Vec<u8>, Vec<u8>, usize, usize)> = BTreeSet::new();
    let mut candidates: Vec<(LightUpdate, Vec<u8>)> = Vec::new();
    let mut examined = 0_usize;
    for trace in &traces {
        for row in read_rows(Path::new(trace))? {
            if row.state != "play"
                || row.dir != "clientbound"
                || row.name != "minecraft:light_update"
            {
                continue;
            }
            let bytes = from_base64(&row.b64).ok_or("bad base64 in trace row")?;
            let mut reader = PacketReader::new(&bytes);
            let packet = LightUpdate::decode_payload(&mut reader)?;
            reader.ensure_empty()?;
            let encoded = packet.encode_payload()?;
            if encoded != bytes {
                return Err(format!(
                    "light_update at trace offset {} does not round-trip ({} -> {} bytes)",
                    row.seq,
                    bytes.len(),
                    encoded.len()
                )
                .into());
            }
            examined += 1;
            if seen.insert(signature(&packet)) {
                candidates.push((packet, bytes));
            }
        }
    }

    // Cover both shapes: at least a third of the fixture carries sky light
    // (the S22 breaking cases), the rest is block-only (the S26b placements).
    let sky: Vec<&(LightUpdate, Vec<u8>)> = candidates
        .iter()
        .filter(|(packet, _)| !packet.light.sky_mask.is_empty())
        .collect();
    let block: Vec<&(LightUpdate, Vec<u8>)> = candidates
        .iter()
        .filter(|(packet, _)| packet.light.sky_mask.is_empty())
        .collect();
    let mut chosen: Vec<&(LightUpdate, Vec<u8>)> = Vec::new();
    let sky_quota = if sky.is_empty() {
        0
    } else {
        limit.div_ceil(3).max(1).min(sky.len()).min(limit)
    };
    chosen.extend(sky.iter().take(sky_quota));
    let block_quota = limit.saturating_sub(chosen.len());
    chosen.extend(block.iter().take(block_quota));
    if chosen.len() < limit {
        chosen.extend(block.iter().skip(block_quota));
        chosen.extend(sky.iter().skip(sky_quota));
        chosen.truncate(limit);
    }

    let mut kept_bytes = 0_usize;
    let mut rows: Vec<serde_json::Value> = Vec::new();
    for (packet, bytes) in &chosen {
        kept_bytes += bytes.len();
        rows.push(json!({
            "chunkX": packet.chunk_x,
            "chunkZ": packet.chunk_z,
            "skyMask": hex(&packet.light.sky_mask),
            "blockMask": hex(&packet.light.block_mask),
            "emptySkyMask": hex(&packet.light.empty_sky_mask),
            "emptyBlockMask": hex(&packet.light.empty_block_mask),
            "skyArrays": packet.light.sky_arrays.len(),
            "blockArrays": packet.light.block_arrays.len(),
            "payload": hex(bytes),
        }));
    }

    let sources: Vec<String> = traces
        .iter()
        .map(|path| {
            Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone())
        })
        .collect();
    let kept = rows.len();
    let source_count = sources.len();
    let fixture = json!({
        "source": sources,
        "note": "Step-30d light_update fixture: raw vanilla payloads (hex), extracted by \
                 parity/examples/light_update_fixture.rs after proving each one decodes and \
                 re-encodes byte for byte. The step-30d test repeats that round trip.",
        "packets": rows,
    });
    std::fs::write(&out_path, serde_json::to_string_pretty(&fixture)?)?;
    println!(
        "wrote {} packet(s), {kept_bytes} payload bytes, to {out_path} (examined {examined} in {} trace(s))",
        kept,
        source_count
    );
    Ok(())
}
