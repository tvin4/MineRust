//! Шаг 38c: dump a vanilla Debug World (`level-type=minecraft:debug_all_block_states`)
//! from its `.mca` files and print the `(x,z) -> block state` layout.
//!
//! ```text
//! cargo run -p parity --example debug_world_dump -- <region_dir> [x0 z0 x1 z1]
//! ```
//!
//! Reads the owner's generated world with the project `world` crate; prints,
//! per chunk, the sections that carry blocks, their palette, and a sample grid
//! (block state name per `(x,z)` for the requested rectangle). No server, no
//! network, no Mojang code.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use protocol::NbtTag;
use world::{load_region, Chunk};

/// One section's decoded palette container.
struct Palette {
    names: Vec<String>,
    data: Vec<i64>,
    bits: u32,
    single: bool,
}

impl Palette {
    /// The palette index at local `(x, y, z)` inside a section.
    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        if self.single {
            return 0;
        }
        let cell = (y << 8) | (z << 4) | x;
        let bits = self.bits as usize;
        let word = cell * bits;
        let long = word / 64;
        let offset = word % 64;
        let Some(&lo) = self.data.get(long) else {
            return 0;
        };
        let mut value = (lo as u64) >> offset;
        if offset + bits > 64 {
            if let Some(&hi) = self.data.get(long + 1) {
                value |= (hi as u64) << (64 - offset);
            }
        }
        (value & ((1u64 << bits) - 1)) as usize
    }

    fn name(&self, x: usize, y: usize, z: usize) -> &str {
        let index = self.index(x, y, z);
        self.names.get(index).map(String::as_str).unwrap_or("?")
    }
}

fn decode_palette(states: &NbtTag) -> Option<Palette> {
    let NbtTag::Compound(map) = states else {
        return None;
    };
    let Some(NbtTag::List(palette)) = map.get("palette") else {
        return None;
    };
    let names: Vec<String> = palette
        .iter()
        .map(|entry| match entry {
            NbtTag::Compound(fields) => {
                let name = match fields.get("Name") {
                    Some(NbtTag::String(name)) => name.clone(),
                    _ => "?".to_owned(),
                };
                let mut props = Vec::new();
                if let Some(NbtTag::Compound(list)) = fields.get("Properties") {
                    for (key, value) in list {
                        if let NbtTag::String(value) = value {
                            props.push(format!("{key}={value}"));
                        }
                    }
                }
                if props.is_empty() {
                    name
                } else {
                    format!("{name}[{}]", props.join(","))
                }
            }
            _ => "?".to_owned(),
        })
        .collect();
    let data = match map.get("data") {
        Some(NbtTag::LongArray(data)) => data.clone(),
        _ => Vec::new(),
    };
    let bits = if names.len() <= 1 {
        0
    } else {
        let needed = (usize::BITS - (names.len() - 1).leading_zeros()) as u32;
        needed.max(4)
    };
    Some(Palette {
        single: names.len() <= 1,
        names,
        data,
        bits,
    })
}

fn region_paths(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("mca"))
        .collect();
    files.sort();
    files
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(dir) = args.first() else {
        return Err("usage: debug_world_dump <region_dir> [x0 z0 x1 z1]".into());
    };
    let rect: Option<(i32, i32, i32, i32)> = if args.len() >= 5 {
        Some((
            args[1].parse()?,
            args[2].parse()?,
            args[3].parse()?,
            args[4].parse()?,
        ))
    } else {
        None
    };

    let mut chunks: Vec<Chunk> = Vec::new();
    for path in region_paths(Path::new(dir)) {
        for stored in load_region(&path)? {
            chunks.push(Chunk::from_stored(&stored)?);
        }
    }
    chunks.sort_by_key(|chunk| (chunk.x, chunk.z));
    println!("chunks: {}", chunks.len());

    // Per-section summary: which sections carry blocks and how many states.
    let mut layouts: BTreeMap<String, usize> = BTreeMap::new();
    for chunk in &chunks {
        for section in &chunk.sections {
            let Some(states) = section.block_states.as_ref() else {
                continue;
            };
            let Some(palette) = decode_palette(states) else {
                continue;
            };
            let air_only = palette
                .names
                .iter()
                .all(|name| name == "minecraft:air" || name == "minecraft:cave_air");
            if air_only {
                continue;
            }
            println!(
                "chunk ({},{}) section y={} palette={} data_longs={}",
                chunk.x,
                chunk.z,
                section.y,
                palette.names.len(),
                palette.data.len()
            );
            for name in palette.names.iter().take(8) {
                *layouts.entry(name.clone()).or_default() += 1;
            }
        }
    }
    println!("distinct states in the first 8 palette slots: {}", layouts.len());

    // Sample grid: for every (x,z) inside the rectangle, print the top-most
    // non-air block state in the column (the debug world is one flat layer).
    if let Some((x0, z0, x1, z1)) = rect {
        for z in z0..=z1 {
            for x in x0..=x1 {
                let (cx, lx) = (x >> 4, x.rem_euclid(16) as usize);
                let (cz, lz) = (z >> 4, z.rem_euclid(16) as usize);
                let Some(chunk) = chunks.iter().find(|c| c.x == cx && c.z == cz) else {
                    print!("<no chunk>  ");
                    continue;
                };
                let mut found = None;
                for section in chunk.sections.iter().rev() {
                    let Some(states) = section.block_states.as_ref() else {
                        continue;
                    };
                    let Some(palette) = decode_palette(states) else {
                        continue;
                    };
                    for ly in (0..16).rev() {
                        let name = palette.name(lx, ly, lz);
                        if name != "minecraft:air" && name != "minecraft:cave_air" {
                            found = Some((section.y as i32 * 16 + ly as i32, name.to_owned()));
                            break;
                        }
                    }
                    if found.is_some() {
                        break;
                    }
                }
                match found {
                    Some((y, name)) => print!("{name}@{y}  "),
                    None => print!("<air>  "),
                }
            }
            println!();
        }
    }
    Ok(())
}