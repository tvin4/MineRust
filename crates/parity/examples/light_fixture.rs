//! Step-30c fixture extractor: the light masks of the vanilla
//! `level_chunk_with_light` recordings as plain numbers.
//!
//! ```text
//! cargo run -p parity --example light_fixture -- <out.json> [--limit N] <trace.jsonl>...
//! ```
//!
//! Only chunk coordinates and the four masks plus the two array counts are
//! written — the same facts the step-30c regression test compares our wire
//! builder against, and nothing the game's data could be reconstructed from.
//! The nearest `--limit` chunks to the origin are kept (default 24); the test
//! intersects them with the template world, so a small fixture is enough.
//!
//! The traces stay the owner's files (`E:\MineRust-data`); the extracted JSON
//! is committed under `crates/parity/tests/fixtures`.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use parity::dump::read_rows;
use parity::from_base64;
use protocol::{LevelChunkWithLight, LightData, PacketReader};
use serde_json::json;

type FixtureError = Box<dyn Error>;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn chunk_json(light: &LightData) -> serde_json::Value {
    json!({
        "skyMask": hex(&light.sky_mask),
        "blockMask": hex(&light.block_mask),
        "emptySkyMask": hex(&light.empty_sky_mask),
        "emptyBlockMask": hex(&light.empty_block_mask),
        "skyArrays": light.sky_arrays.len(),
        "blockArrays": light.block_arrays.len(),
    })
}

fn main() -> Result<(), FixtureError> {
    let mut out_path: Option<String> = None;
    let mut limit = 24_usize;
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
        out_path.ok_or("usage: light_fixture <out.json> [--limit N] <trace.jsonl>...")?;
    if traces.is_empty() {
        return Err("usage: light_fixture <out.json> [--limit N] <trace.jsonl>...".into());
    }

    let mut chunks: BTreeMap<(i32, i32), LightData> = BTreeMap::new();
    for trace in &traces {
        for row in read_rows(Path::new(trace))? {
            if row.state != "play"
                || row.dir != "clientbound"
                || row.name != "minecraft:level_chunk_with_light"
            {
                continue;
            }
            let bytes = from_base64(&row.b64).ok_or("bad base64 in trace row")?;
            let mut reader = PacketReader::new(&bytes);
            let chunk = LevelChunkWithLight::decode_payload(&mut reader)?;
            chunks.insert((chunk.chunk_x, chunk.chunk_z), chunk.light);
        }
    }

    // Nearest to the origin first: those are the chunks the template world
    // certainly carries, and a small fixture keeps the committed numbers few.
    let mut coords: Vec<(i32, i32)> = chunks.keys().copied().collect();
    coords.sort_by_key(|(x, z)| (x.abs() + z.abs(), *x, *z));
    coords.truncate(limit);

    let sources: Vec<String> = traces
        .iter()
        .map(|path| {
            Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone())
        })
        .collect();
    let rows: Vec<serde_json::Value> = coords
        .iter()
        .map(|coord| {
            let mut row = chunk_json(chunks.get(coord).expect("coord came from the map"));
            row["x"] = json!(coord.0);
            row["z"] = json!(coord.1);
            row
        })
        .collect();

    let fixture = json!({
        "source": sources,
        "note": "Step-30c light-mask fixture: numbers only, extracted from the vanilla \
                 level_chunk_with_light recordings by parity/examples/light_fixture.rs. \
                 The step-30c test rebuilds our wire light for the same chunks and allows \
                 the documented one-slot sky boundary.",
        "chunks": rows,
    });
    std::fs::write(&out_path, serde_json::to_string_pretty(&fixture)?)?;
    println!(
        "wrote {} chunk(s) to {out_path} (from {} trace(s))",
        coords.len(),
        sources.len()
    );
    Ok(())
}
