//! Step-30a.3 helper: choose the light-probe cells for the live check from
//! the vanilla recording, so the coordinates are read from data instead of
//! being made up.
//!
//! ```text
//! cargo run -p parity --example light_points -- <vanilla.jsonl> <out.json> \
//!     [--near <x> <z>] [--radius <chunks>]
//! ```
//!
//! The input is a recorded `level_chunk_with_light` trace of the same world
//! the servers serve (`E:\MineRust-data`). For every chunk near `--near` (the
//! template spawn by default) the scanner rebuilds the block names and the
//! per-cell sky/block light, then picks one cell per probe category:
//!
//! * `open_sky` - the air cell above a solid surface, sky 15;
//! * `under_overhang` - air with a solid block inside the four cells above it
//!   and reduced sky light;
//! * `pit` - a surface at least three blocks lower than the highest of its
//!   four neighbours;
//! * `cave_near_spawn` - air with sky 0 and block 0, nearest to the spawn;
//! * `pond` - the air cell above a water surface cell;
//! * `shadowed_slope` - a surface cell with partial sky light and a
//!   neighbouring surface at a different height;
//! * `surface_above_cave` - a solid surface with sky-0 air two cells below.
//!
//! Every cell is a *reading point*: the client's `light` command returns the
//! sky/block light at exactly those coordinates, so the label only documents
//! why the cell was chosen. The chosen candidates are the nearest to the
//! spawn, which keeps the probes around the same zone for both servers.
//!
//! The output is a small JSON file (numbers and names only); the recording
//! itself stays the owner's file and is never committed.

use std::collections::BTreeMap;
use std::error::Error;

use parity::dump::read_rows;
use parity::from_base64;
use protocol::{LevelChunkWithLight, PacketReader, PaletteContainer};

type PointError = Box<dyn Error>;

/// Section height in blocks; the world bottom is Y = -64.
const SECTION: i32 = 16;
const MIN_Y: i32 = -64;
/// Nibbles per light array: one per cell of a 16³ section.
const CELLS: usize = 16 * 16 * 16;

/// One decoded chunk: block names and per-cell light, indexed by local cell.
struct Volume {
    /// Block name of each cell, or `None` for air.
    solid: Vec<bool>,
    /// The cell is a water block.
    water: Vec<bool>,
    /// Sky light 0..15; `None` above the delivered range.
    sky: Vec<Option<u8>>,
    /// Block light 0..15 (0 outside the delivered range).
    block: Vec<u8>,
}

/// Local cell index inside one section: `y*256 + z*16 + x`.
fn local_index(x: usize, y: usize, z: usize) -> usize {
    (y * 16 + z) * 16 + x
}

/// Expands one wire palette container into its cells (same rule as the A2
/// evidence helper: one word holds `64 / bits` big-endian cells).
fn cells(container: &PaletteContainer, count: usize) -> Option<Vec<i32>> {
    match container {
        PaletteContainer::Single(value) => Some(vec![*value; count]),
        PaletteContainer::Packed {
            bits,
            palette,
            data,
        } => {
            let bits = *bits as usize;
            let per_word = 64 / bits;
            let mask = (1_u64 << bits) - 1;
            let mut out = Vec::with_capacity(count);
            for cell in 0..count {
                let word = cell / per_word;
                let offset = (cell % per_word) * bits;
                let start = word * 8;
                let chunk: [u8; 8] = data.get(start..start + 8)?.try_into().ok()?;
                let value = u64::from_be_bytes(chunk);
                let id = ((value >> offset) & mask) as usize;
                out.push(if id < palette.len() {
                    palette[id]
                } else {
                    i32::try_from(id).ok()?
                });
            }
            Some(out)
        }
    }
}

/// The 4-bit value at `index` of a light array (low nibble first).
fn nibble(array: &[u8], index: usize) -> u8 {
    let byte = array[index / 2];
    if index.is_multiple_of(2) {
        byte & 0x0f
    } else {
        byte >> 4
    }
}

/// The array a mask bit points at: masks are written in ascending bit order.
fn array_for<'a>(arrays: &'a [Vec<u8>], mask: &[u8], bit: usize) -> Option<&'a Vec<u8>> {
    let position = protocol::set_bits(mask).iter().position(|b| *b == bit)?;
    arrays.get(position)
}

fn has_bit(mask: &[u8], bit: usize) -> bool {
    mask.get(bit / 8)
        .is_some_and(|byte| byte >> (bit % 8) & 1 == 1)
}

/// Rebuilds the block names and light of one chunk payload.
fn decode_volume(chunk: &LevelChunkWithLight, blocks: &data::BlockStates) -> Option<Volume> {
    if chunk.sections.len() < 24 {
        return None;
    }
    let mut volume = Volume {
        solid: vec![false; 24 * CELLS],
        water: vec![false; 24 * CELLS],
        sky: vec![None; 24 * CELLS],
        block: vec![0; 24 * CELLS],
    };
    for (slot, section) in chunk.sections.iter().enumerate() {
        let names = cells(&section.blocks, CELLS)?;
        for (cell, id) in names.iter().enumerate() {
            // Air is `None`/`air`/`cave_air`/`void_air`; water is a `:water`.
            let name = blocks.block_name(*id).unwrap_or("minecraft:air");
            let is_air = matches!(
                name,
                "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
            );
            let base = slot * CELLS + cell;
            volume.solid[base] = !is_air;
            volume.water[base] = name == "minecraft:water";
        }
        // Sky light: an all-zero section carries no array, an all-15 section
        // carries a full one; a section above the delivered range is unknown.
        for cell in 0..CELLS {
            let base = slot * CELLS + cell;
            if has_bit(&chunk.light.empty_sky_mask, slot) {
                volume.sky[base] = Some(0);
            } else if let Some(array) =
                array_for(&chunk.light.sky_arrays, &chunk.light.sky_mask, slot)
            {
                volume.sky[base] = Some(nibble(array, cell));
            }
            // Block light: an absent array means zero (nothing emits there).
            if has_bit(&chunk.light.empty_block_mask, slot) {
                volume.block[base] = 0;
            } else if let Some(array) =
                array_for(&chunk.light.block_arrays, &chunk.light.block_mask, slot)
            {
                volume.block[base] = nibble(array, cell);
            }
        }
    }
    Some(volume)
}

/// One chosen probe.
#[derive(Clone)]
struct Probe {
    name: &'static str,
    x: i32,
    y: i32,
    z: i32,
    why: String,
}

/// Records a candidate when it is nearer the spawn than the stored one.
fn offer(best: &mut BTreeMap<&'static str, (i64, Probe)>, probe: Probe, distance: i64) {
    match best.get(probe.name) {
        Some((known, _)) if *known <= distance => {}
        _ => {
            best.insert(probe.name, (distance, probe));
        }
    }
}

fn main() -> Result<(), PointError> {
    let mut args = std::env::args().skip(1);
    let trace = args.next().ok_or(usage())?;
    let out = args.next().ok_or(usage())?;
    let mut near: Option<(i32, i32)> = None;
    let mut radius = 2_i32;
    let rest: Vec<String> = args.collect();
    let mut index = 0;
    while index < rest.len() {
        match rest[index].as_str() {
            "--near" => {
                let x = rest.get(index + 1).ok_or("--near needs x z")?.parse()?;
                let z = rest.get(index + 2).ok_or("--near needs x z")?.parse()?;
                near = Some((x, z));
                index += 3;
            }
            "--radius" => {
                radius = rest
                    .get(index + 1)
                    .ok_or("--radius needs a number")?
                    .parse()?;
                index += 2;
            }
            other => return Err(format!("unknown argument {other}\n{}", usage()).into()),
        }
    }

    let env = parity::load_parity_env()?;
    let blocks_path = env
        .config
        .blocks_report
        .as_deref()
        .ok_or("blocks_report is not set in server.toml")?;
    let blocks = data::BlockStates::load(std::path::Path::new(blocks_path))?;

    let (near_x, near_z) = match near {
        Some(chunk) => chunk,
        None => {
            let level = world::read_level_dat(env.world_template.join("level.dat"))?;
            (level.spawn.x >> 4, level.spawn.z >> 4)
        }
    };
    eprintln!("scan: chunks within {radius} of ({near_x},{near_z})");

    let mut volumes: BTreeMap<(i32, i32), Volume> = BTreeMap::new();
    let mut skipped = 0_usize;
    for row in read_rows(std::path::Path::new(&trace))? {
        if row.state != "play"
            || row.dir != "clientbound"
            || row.name != "minecraft:level_chunk_with_light"
        {
            continue;
        }
        let bytes = from_base64(&row.b64).ok_or("bad base64 in trace row")?;
        let mut reader = PacketReader::new(&bytes);
        let chunk = LevelChunkWithLight::decode_payload(&mut reader)?;
        if (chunk.chunk_x - near_x).abs() > radius || (chunk.chunk_z - near_z).abs() > radius {
            continue;
        }
        match decode_volume(&chunk, &blocks) {
            Some(volume) => {
                volumes.insert((chunk.chunk_x, chunk.chunk_z), volume);
            }
            None => skipped += 1,
        }
    }
    if volumes.is_empty() {
        return Err(
            format!("no decodable chunks near ({near_x},{near_z}); {skipped} skipped").into(),
        );
    }
    eprintln!(
        "scan: {} chunk(s) decoded, {skipped} skipped",
        volumes.len()
    );

    // World-space accessor over the decoded chunks.
    let solid_at = |x: i32, y: i32, z: i32| -> Option<bool> {
        let volume = volumes.get(&(x >> 4, z >> 4))?;
        let slot = usize::try_from((y - MIN_Y) / SECTION).ok()?;
        if slot >= 24 {
            return None;
        }
        let local = local_index((x & 15) as usize, (y & 15) as usize, (z & 15) as usize);
        Some(volume.solid[slot * CELLS + local])
    };
    let water_at = |x: i32, y: i32, z: i32| -> Option<bool> {
        let volume = volumes.get(&(x >> 4, z >> 4))?;
        let slot = usize::try_from((y - MIN_Y) / SECTION).ok()?;
        if slot >= 24 {
            return None;
        }
        let local = local_index((x & 15) as usize, (y & 15) as usize, (z & 15) as usize);
        Some(volume.water[slot * CELLS + local])
    };
    let sky_at = |x: i32, y: i32, z: i32| -> Option<u8> {
        let volume = volumes.get(&(x >> 4, z >> 4))?;
        let slot = usize::try_from((y - MIN_Y) / SECTION).ok()?;
        if slot >= 24 {
            return None;
        }
        let local = local_index((x & 15) as usize, (y & 15) as usize, (z & 15) as usize);
        volume.sky[slot * CELLS + local]
    };
    let block_at = |x: i32, y: i32, z: i32| -> Option<u8> {
        let volume = volumes.get(&(x >> 4, z >> 4))?;
        let slot = usize::try_from((y - MIN_Y) / SECTION).ok()?;
        if slot >= 24 {
            return None;
        }
        let local = local_index((x & 15) as usize, (y & 15) as usize, (z & 15) as usize);
        Some(volume.block[slot * CELLS + local])
    };

    // The highest solid cell of a column, or `None` for an all-air column.
    let surface = |x: i32, z: i32| -> Option<i32> {
        (MIN_Y..MIN_Y + 24 * SECTION)
            .rev()
            .find(|y| solid_at(x, *y, z) == Some(true))
    };

    let spawn = (near_x * 16 + 8, near_z * 16 + 8);
    let distance = |x: i32, z: i32| {
        let dx = (x - spawn.0) as i64;
        let dz = (z - spawn.1) as i64;
        dx * dx + dz * dz
    };

    let mut probes: Vec<Probe> = Vec::new();
    // Keep only the nearest candidate per category (memory stays flat even
    // when a category matches thousands of cells).
    let mut best: BTreeMap<&'static str, (i64, Probe)> = BTreeMap::new();

    // Collect candidates per category over the scanned chunks.
    for cx in (near_x - radius)..=(near_x + radius) {
        for cz in (near_z - radius)..=(near_z + radius) {
            if !volumes.contains_key(&(cx, cz)) {
                continue;
            }
            for lx in 0..16 {
                for lz in 0..16 {
                    let (x, z) = (cx * 16 + lx, cz * 16 + lz);
                    let Some(surface_y) = surface(x, z) else {
                        continue;
                    };
                    let above = surface_y + 1;
                    let distance_here = distance(x, z);
                    let neighbours = [
                        surface(x + 1, z),
                        surface(x - 1, z),
                        surface(x, z + 1),
                        surface(x, z - 1),
                    ];

                    // solid-surface categories: pond and shadowed slope.
                    if water_at(x, surface_y, z) == Some(true)
                        && !solid_at(x, above, z).unwrap_or(true)
                    {
                        offer(
                            &mut best,
                            Probe {
                                name: "pond",
                                x,
                                y: above,
                                z,
                                why: format!("water surface {surface_y}"),
                            },
                            distance_here,
                        );
                    }
                    if !solid_at(x, above, z).unwrap_or(true) {
                        if let Some(sky) = sky_at(x, above, z) {
                            let sloped = neighbours
                                .iter()
                                .flatten()
                                .any(|height| *height != surface_y);
                            if (1..15).contains(&sky) && sloped && block_at(x, above, z) == Some(0)
                            {
                                offer(
                                    &mut best,
                                    Probe {
                                        name: "shadowed_slope",
                                        x,
                                        y: above,
                                        z,
                                        why: format!("surface {surface_y}, sky {sky}, sloped"),
                                    },
                                    distance_here,
                                );
                            }
                        }
                    }

                    // pit: a surface at least three below the highest
                    // neighbouring surface, with room to stand.
                    if let Some(highest) = neighbours.iter().flatten().copied().max() {
                        if highest - surface_y >= 3
                            && !solid_at(x, above, z).unwrap_or(true)
                            && !solid_at(x, above + 1, z).unwrap_or(true)
                        {
                            offer(
                                &mut best,
                                Probe {
                                    name: "pit",
                                    x,
                                    y: above,
                                    z,
                                    why: format!(
                                        "surface {surface_y}, neighbour surface {highest}"
                                    ),
                                },
                                distance_here,
                            );
                        }
                    }

                    // surface_above_cave: open-sky surface air with an air pocket at least
                    // two solid layers below the surface (structural, not stored
                    // light: the client re-propagates sky light on load).
                    let first_air_below = (1..=200).find(|d| {
                        surface_y - d > MIN_Y && !solid_at(x, surface_y - d, z).unwrap_or(true)
                    });
                    if !solid_at(x, above, z).unwrap_or(true)
                        && first_air_below.is_some_and(|depth| depth >= 10)
                    {
                        offer(
                            &mut best,
                            Probe {
                                name: "surface_above_cave",
                                x,
                                y: above,
                                z,
                                why: format!(
                                    "surface {surface_y}, air pocket {} below",
                                    first_air_below.unwrap_or(0)
                                ),
                            },
                            distance_here,
                        );
                    }

                    // Air-cell categories: open sky, a ceiling above, cave.
                    for y in (MIN_Y + 1)..(MIN_Y + 24 * SECTION - 1) {
                        if solid_at(x, y, z).unwrap_or(true) {
                            continue;
                        }
                        let sky = sky_at(x, y, z);
                        let block = block_at(x, y, z);

                        if y == above && sky == Some(15) && block == Some(0) {
                            offer(
                                &mut best,
                                Probe {
                                    name: "open_sky",
                                    x,
                                    y,
                                    z,
                                    why: format!("surface {surface_y}, sky 15, block 0"),
                                },
                                distance_here,
                            );
                        }

                        // The nearest solid cell above this air cell.
                        let gap = (1..=12).find(|d| solid_at(x, y + d, z) == Some(true));
                        let Some(gap) = gap else { continue };
                        if let Some(sky) = sky {
                            // under_overhang: partial sky light under a roof
                            // (sky 0 is a cave, classified separately).
                            if (1..15).contains(&sky) && block == Some(0) {
                                offer(
                                    &mut best,
                                    Probe {
                                        name: "under_overhang",
                                        x,
                                        y,
                                        z,
                                        why: format!("ceiling {gap} above, sky {sky}"),
                                    },
                                    distance_here,
                                );
                            }
                            // cave_near_spawn: air well below the surface with a roof. The
                            // stored light is not the value the client engine ends up
                            // with (it re-propagates sky light on load), so the cell is
                            // chosen structurally: at least six blocks under the
                            // surface and a solid cell within six above it.
                            if sky == 0 && block == Some(0) && y <= surface_y - 6 && gap <= 6 {
                                offer(
                                    &mut best,
                                    Probe {
                                        name: "cave_near_spawn",
                                        x,
                                        y,
                                        z,
                                        why: format!(
                                            "surface {surface_y}, depth {}, ceiling {gap}",
                                            surface_y - y
                                        ),
                                    },
                                    distance_here,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    let order = [
        "open_sky",
        "under_overhang",
        "pit",
        "cave_near_spawn",
        "pond",
        "shadowed_slope",
        "surface_above_cave",
    ];
    for name in order {
        if let Some((_, probe)) = best.get(name) {
            probes.push(probe.clone());
        } else {
            eprintln!("scan: no cell found for '{name}'");
        }
    }

    let entries: Vec<serde_json::Value> = probes
        .iter()
        .map(|probe| {
            serde_json::json!({
                "name": probe.name,
                "x": probe.x,
                "y": probe.y,
                "z": probe.z,
                "why": probe.why,
            })
        })
        .collect();
    let document = serde_json::json!({
        "note": "Step-30a.3 light-probe cells: chosen from the vanilla recording by \
                 parity/examples/light_points.rs; numbers and reasons only.",
        "chunks": volumes.len(),
        "points": entries,
    });
    std::fs::write(&out, serde_json::to_string_pretty(&document)?)?;
    println!(
        "wrote {} probe(s) to {out} ({} chunk(s) scanned)",
        probes.len(),
        volumes.len()
    );
    for probe in &probes {
        println!(
            "  {:<18} ({},{},{})  {}",
            probe.name, probe.x, probe.y, probe.z, probe.why
        );
    }
    Ok(())
}

fn usage() -> String {
    "usage: light_points <vanilla.jsonl> <out.json> [--near <cx> <cz>] [--radius <n>]".to_owned()
}
