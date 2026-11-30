//! Step-29a.4 evidence (offline): the light block our production path emits
//! for the world template against the vanilla recording of the same world.
//!
//! ```text
//! cargo run -p parity --example light_pin -- <vanilla.jsonl> [<server.toml>]
//! ```
//!
//! The vanilla side is a recorded `level_chunk_with_light` trace (the
//! `mcproxy` jsonl the stands write). Our side is built through the very
//! structs the server uses at warm-up: `server::TemplateWorld` +
//! `server::WireTables` (the 3x3 neighbourhood top included), so the
//! comparison is against what this server would send, not a test double.
//!
//! The trace paths come from `server.toml` (`world_dir`, `blocks_report`,
//! `registries_report`, `client_jar`); the default is the repository root.
//!
//! Only the light block is compared, chunk coordinate by chunk coordinate:
//! the four masks and the `2048`-byte arrays. This pins the step-28a mask
//! rule and the step-29a.4 off-by-one fix against vanilla pixels without a
//! live stand. The arrays that still differ are classified by layer and
//! chunk: the step-29a.4 note records the sky cluster (stale NBT sky against
//! vanilla's live recompute) and accepts it, per the owner's NBT decision.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use net::ChunkSource as _;
use parity::dump::read_rows;
use parity::from_base64;
use protocol::{LevelChunkWithLight, LightData, PacketReader};

type AnalError = Box<dyn std::error::Error + Send + Sync>;
type VanillaLight = BTreeMap<(i32, i32), LightData>;
type ChunkCoords = BTreeSet<(i32, i32)>;

/// The light block of every recorded `level_chunk_with_light`, by chunk
/// coordinate, plus the chunk coordinates the vanilla run later patched with
/// `light_update` (the final light of a chunk is chunk + updates).
fn load_vanilla(path: &str) -> Result<(VanillaLight, ChunkCoords), AnalError> {
    let rows = read_rows(Path::new(path))?;
    let mut out = BTreeMap::new();
    let mut updates = BTreeSet::new();
    for row in rows {
        if row.state != "play" || row.dir != "clientbound" {
            continue;
        }
        if row.name == "minecraft:light_update" {
            let bytes = from_base64(&row.b64).ok_or("bad base64 in trace row")?;
            let mut reader = PacketReader::new(&bytes);
            let chunk_x = reader.read_varint()?;
            let chunk_z = reader.read_varint()?;
            updates.insert((chunk_x, chunk_z));
            continue;
        }
        if row.name != "minecraft:level_chunk_with_light" {
            continue;
        }
        let bytes = from_base64(&row.b64).ok_or("bad base64 in trace row")?;
        let mut reader = PacketReader::new(&bytes);
        let chunk = LevelChunkWithLight::decode_payload(&mut reader)?;
        if reader.remaining() != 0 {
            return Err(format!("{} trailing bytes in chunk payload", reader.remaining()).into());
        }
        out.insert((chunk.chunk_x, chunk.chunk_z), chunk.light);
    }
    Ok((out, updates))
}

/// The light block our production path builds for the template world, by
/// chunk coordinate.
fn load_ours(server_toml: &Path) -> Result<BTreeMap<(i32, i32), LightData>, AnalError> {
    let config = server::load_config(server_toml)?;
    let world_dir = config
        .world_dir
        .as_deref()
        .ok_or("server.toml: world_dir is not set")?;
    let root = Path::new(world_dir);
    let region_dir = root.join("dimensions/minecraft/overworld/region");
    let level = world::read_level_dat(root.join("level.dat"))?;

    let blocks_path = config
        .blocks_report
        .as_deref()
        .ok_or("server.toml: blocks_report is not set")?;
    let registries_path = config
        .registries_report
        .as_deref()
        .ok_or("server.toml: registries_report is not set")?;
    let registries = data::load_registries_report(Path::new(registries_path))?;
    let game_data = data::load_from_jar(
        Path::new(&config.client_jar),
        Some(Path::new(registries_path)),
    )?;
    let tables = Arc::new(server::WireTables::new(
        data::BlockStates::load(Path::new(blocks_path))?,
        registries,
        Arc::new(game_data),
        data::CollisionShapes::default(),
    ));
    let world = server::TemplateWorld::new(region_dir, level.data_version, tables);
    let store = world.load_batch()?;
    let snapshot = store.snapshot();
    let mut out = BTreeMap::new();
    for chunk in snapshot.chunks() {
        out.insert((chunk.chunk_x, chunk.chunk_z), chunk.light.clone());
    }
    Ok(out)
}

fn bits(mask: &[u8]) -> BTreeSet<usize> {
    let mut set = BTreeSet::new();
    for (byte_index, byte) in mask.iter().enumerate() {
        for bit in 0..8 {
            if (byte >> bit) & 1 == 1 {
                set.insert(byte_index * 8 + bit);
            }
        }
    }
    set
}

fn array_for<'a>(
    arrays: &'a [Vec<u8>],
    mask: &BTreeSet<usize>,
    slot: usize,
) -> Option<&'a Vec<u8>> {
    let index = mask.iter().position(|bit| *bit == slot)?;
    arrays.get(index)
}

#[derive(Default)]
struct Diff {
    mask_only_vanilla: usize,
    mask_only_ours: usize,
    array_equal: usize,
    array_differs: usize,
    array_only_vanilla: usize,
    array_only_ours: usize,
    shape_differs: Vec<(i32, i32)>,
    array_diff_chunks: std::collections::BTreeSet<(i32, i32)>,
    array_diff_sample: Vec<String>,
    sky_diff_sample: Vec<String>,
    sky_diff_chunks: BTreeSet<(i32, i32)>,
    sky_differs: usize,
    block_differs: usize,
    block_slots: BTreeMap<usize, usize>,
    sky_max_delta: u8,
    block_max_delta: u8,
}

fn max_nibble_delta(a: &[u8], b: &[u8]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(x, y)| {
            let low = (x & 0xF).abs_diff(y & 0xF);
            let high = (x >> 4).abs_diff(y >> 4);
            low.max(high)
        })
        .max()
        .unwrap_or(0)
}

fn nibble_sum(array: &[u8]) -> u32 {
    array
        .iter()
        .map(|byte| u32::from(byte & 0xF) + u32::from(byte >> 4))
        .sum()
}

fn first_byte_diff(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len())
}

fn compare_chunk(vanilla: &LightData, ours: &LightData, acc: &mut Diff, coord: (i32, i32)) {
    let shape_differs = vanilla.sky_mask != ours.sky_mask
        || vanilla.block_mask != ours.block_mask
        || vanilla.empty_sky_mask != ours.empty_sky_mask
        || vanilla.empty_block_mask != ours.empty_block_mask;
    if shape_differs {
        acc.shape_differs.push(coord);
    }
    for (kind, v_mask, o_mask, v_arrays, o_arrays) in [
        (
            "sky",
            &vanilla.sky_mask,
            &ours.sky_mask,
            &vanilla.sky_arrays,
            &ours.sky_arrays,
        ),
        (
            "block",
            &vanilla.block_mask,
            &ours.block_mask,
            &vanilla.block_arrays,
            &ours.block_arrays,
        ),
    ] {
        let vs = bits(v_mask);
        let os = bits(o_mask);
        for slot in vs.union(&os) {
            match (vs.contains(slot), os.contains(slot)) {
                (true, false) => acc.mask_only_vanilla += 1,
                (false, true) => acc.mask_only_ours += 1,
                (true, true) => match (
                    array_for(v_arrays, &vs, *slot),
                    array_for(o_arrays, &os, *slot),
                ) {
                    (Some(a), Some(b)) if a == b => acc.array_equal += 1,
                    (Some(a), Some(b)) => {
                        acc.array_differs += 1;
                        acc.array_diff_chunks.insert(coord);
                        if kind == "sky" {
                            acc.sky_differs += 1;
                            acc.sky_diff_chunks.insert(coord);
                            acc.sky_max_delta = acc.sky_max_delta.max(max_nibble_delta(a, b));
                            if acc.sky_diff_sample.len() < 12 {
                                acc.sky_diff_sample.push(format!(
                                    "({},{}) {kind} slot {slot}: nibble v={} o={} max-delta {} first-diff-byte {} v={:#04x} o={:#04x}",
                                    coord.0,
                                    coord.1,
                                    nibble_sum(a),
                                    nibble_sum(b),
                                    max_nibble_delta(a, b),
                                    first_byte_diff(a, b),
                                    a[first_byte_diff(a, b)],
                                    b[first_byte_diff(a, b)],
                                ));
                            }
                        } else {
                            acc.block_differs += 1;
                            *acc.block_slots.entry(*slot).or_default() += 1;
                            acc.block_max_delta = acc.block_max_delta.max(max_nibble_delta(a, b));
                        }
                        if acc.array_diff_sample.len() < 12 {
                            acc.array_diff_sample.push(format!(
                                "({},{}) {kind} slot {slot}: nibble v={} o={} first-diff-byte {} v={:#04x} o={:#04x}",
                                coord.0,
                                coord.1,
                                nibble_sum(a),
                                nibble_sum(b),
                                first_byte_diff(a, b),
                                a[first_byte_diff(a, b)],
                                b[first_byte_diff(a, b)],
                            ));
                        }
                    }
                    (Some(_), None) => acc.array_only_vanilla += 1,
                    (None, Some(_)) => acc.array_only_ours += 1,
                    (None, None) => {}
                },
                (false, false) => {}
            }
        }
    }
}

fn main() -> Result<(), AnalError> {
    let mut args = std::env::args().skip(1);
    let vanilla_path = args
        .next()
        .ok_or("usage: light_pin <vanilla.jsonl> [<server.toml>]")?;
    let server_toml = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("server.toml"));

    let (vanilla, updates) = load_vanilla(&vanilla_path)?;
    let ours = load_ours(&server_toml)?;

    let common: Vec<(i32, i32)> = vanilla
        .keys()
        .filter(|key| ours.contains_key(key))
        .copied()
        .collect();
    let vanilla_only = vanilla.keys().filter(|k| !ours.contains_key(k)).count();
    let ours_only = ours.keys().filter(|k| !vanilla.contains_key(k)).count();

    println!("vanilla chunks: {}", vanilla.len());
    println!("ours chunks:    {}", ours.len());
    println!("common chunks:  {}", common.len());
    println!("vanilla only:   {vanilla_only}");
    println!("ours only:      {ours_only}");

    let mut acc = Diff::default();
    for key in &common {
        compare_chunk(&vanilla[key], &ours[key], &mut acc, *key);
    }

    println!("\n== light block over common chunks ==");
    println!("mask bit only vanilla:  {}", acc.mask_only_vanilla);
    println!("mask bit only ours:     {}", acc.mask_only_ours);
    println!("arrays equal:           {}", acc.array_equal);
    println!("arrays differ:          {}", acc.array_differs);
    println!("array only vanilla:     {}", acc.array_only_vanilla);
    println!("array only ours:        {}", acc.array_only_ours);
    println!(
        "chunks with mask diff:  {} / {}",
        acc.shape_differs.len(),
        common.len()
    );
    println!(
        "chunks with array diff:  {} / {}",
        acc.array_diff_chunks.len(),
        common.len()
    );
    println!(
        "array diffs by layer:   sky {} (max delta {}) / block {} (max delta {})",
        acc.sky_differs, acc.sky_max_delta, acc.block_differs, acc.block_max_delta
    );
    let slots: Vec<String> = acc
        .block_slots
        .iter()
        .map(|(slot, count)| format!("{slot}:{count}"))
        .collect();
    println!("block diff slots:       {}", slots.join(" "));
    let patched = acc
        .array_diff_chunks
        .iter()
        .filter(|coord| updates.contains(coord))
        .count();
    println!(
        "diff chunks with light_update: {patched} / {} (light_update chunks in trace: {})",
        acc.array_diff_chunks.len(),
        updates.len()
    );
    let sky_coords: Vec<String> = acc
        .sky_diff_chunks
        .iter()
        .map(|coord| format!("({},{})", coord.0, coord.1))
        .collect();
    println!(
        "sky diff chunks ({}): {}",
        acc.sky_diff_chunks.len(),
        sky_coords.join(" ")
    );
    let update_coords: Vec<String> = updates
        .iter()
        .map(|coord| format!("({},{})", coord.0, coord.1))
        .collect();
    println!(
        "light_update coords: {}",
        update_coords
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    );
    for line in &acc.array_diff_sample {
        println!("  array diff {line}");
    }
    for line in &acc.sky_diff_sample {
        println!("  sky diff {line}");
    }
    for key in acc.shape_differs.iter().take(20) {
        let v = &vanilla[key];
        let o = &ours[key];
        println!(
            "  ({},{}): sky bits v={:?} o={:?} (len {}/{}) | block bits v={:?} o={:?} (len {}/{}) | empty sky v={:?} o={:?} | empty block v={:?} o={:?}",
            key.0,
            key.1,
            bits(&v.sky_mask),
            bits(&o.sky_mask),
            v.sky_mask.len(),
            o.sky_mask.len(),
            bits(&v.block_mask),
            bits(&o.block_mask),
            v.block_mask.len(),
            o.block_mask.len(),
            bits(&v.empty_sky_mask),
            bits(&o.empty_sky_mask),
            bits(&v.empty_block_mask),
            bits(&o.empty_block_mask),
        );
    }
    Ok(())
}
