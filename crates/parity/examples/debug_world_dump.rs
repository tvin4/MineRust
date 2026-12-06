//! Шаг 38c: dump a vanilla Debug World (`level-type=minecraft:debug_all_block_states`)
//! from its `.mca` files and report the `(x, z) -> block state` formula.
//!
//! ```text
//! cargo run -p parity --example debug_world_dump -- <region_dir> --blocks <blocks.json>
//! cargo run -p parity --example debug_world_dump -- <region_dir> --list
//! cargo run -p parity --example debug_world_dump -- <region_dir> --rect 0 0 16 16
//! ```
//!
//! Reads the owner's generated world with the project `world` crate; no server,
//! no network, no Mojang code. The debug world is a barrier floor at `y=60`
//! with one block state per odd `(x, z)` cell at `y=70`. The layout is
//! `state_id = col * rows + row`, `x = 1 + 2 * col`, `z = 1 + 2 * row`, where
//! `rows = ceil(sqrt(state_count))` and `cols = ceil(state_count / rows)`.
//! The exact `rows` is read from the game's `blocks.json`, never guessed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use protocol::NbtTag;
use world::{load_region, read_level_dat, read_world_document, Chunk};

/// One decoded palette entry: the block name and its (optional) properties.
type Entry = (String, Option<BTreeMap<String, String>>);

/// One section's decoded palette container.
struct Palette {
    entries: Vec<Entry>,
    data: Vec<i64>,
    bits: u32,
    single: bool,
}

impl Palette {
    /// The palette index at local `(x, y, z)` inside a section.
    ///
    /// Since 1.16 (20w17a) a packed long array stores `64 / bits` entries per
    /// long and never splits an entry across two longs; unused high bits are
    /// padding. Earlier versions used a contiguous bit stream.
    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        if self.single {
            return 0;
        }
        let cell = (y << 8) | (z << 4) | x;
        let bits = self.bits as usize;
        let per_long = 64 / bits;
        let long = cell / per_long;
        let offset = (cell % per_long) * bits;
        let Some(&word) = self.data.get(long) else {
            return 0;
        };
        ((word as u64 >> offset) & ((1u64 << bits) - 1)) as usize
    }

    fn entry(&self, x: usize, y: usize, z: usize) -> Option<&Entry> {
        self.entries.get(self.index(x, y, z))
    }
}

/// Renders an entry the way `blocks.json` keys look: `name[prop=value,...]`.
fn format_entry(entry: &Entry) -> String {
    match &entry.1 {
        None => entry.0.clone(),
        Some(props) => {
            let pairs: Vec<String> = props.iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!("{}[{}]", entry.0, pairs.join(","))
        }
    }
}

/// Decodes a section's `block_states` compound.
///
/// In 26.3 palette entries come in three shapes: a plain string (blocks without
/// properties), `{"": name}` (the block's default state, properties omitted) and
/// `{"id": name, "properties": {...}}` (any other state).
fn decode_palette(states: &NbtTag) -> Option<Palette> {
    let NbtTag::Compound(map) = states else {
        return None;
    };
    let Some(NbtTag::List(palette)) = map.get("palette") else {
        return None;
    };
    let entries: Vec<Entry> = palette
        .iter()
        .map(|entry| match entry {
            NbtTag::String(name) => (name.clone(), None),
            NbtTag::Compound(fields) => {
                if let Some(NbtTag::String(name)) = fields.get("Name") {
                    (name.clone(), read_props(fields.get("Properties")))
                } else if let Some(NbtTag::String(name)) = fields.get("id") {
                    (name.clone(), read_props(fields.get("properties")))
                } else if fields.len() == 1 {
                    match fields.values().next() {
                        Some(NbtTag::String(name)) => (name.clone(), None),
                        _ => ("?".to_owned(), None),
                    }
                } else {
                    ("?".to_owned(), None)
                }
            }
            _ => ("?".to_owned(), None),
        })
        .collect();
    let data = match map.get("data") {
        Some(NbtTag::LongArray(data)) => data.clone(),
        _ => Vec::new(),
    };
    let bits = if entries.len() <= 1 {
        0
    } else {
        let needed = usize::BITS - (entries.len() - 1).leading_zeros();
        needed.max(4)
    };
    Some(Palette {
        single: entries.len() <= 1,
        entries,
        data,
        bits,
    })
}

fn read_props(tag: Option<&NbtTag>) -> Option<BTreeMap<String, String>> {
    let Some(NbtTag::Compound(map)) = tag else {
        return None;
    };
    let mut out = BTreeMap::new();
    for (key, value) in map {
        if let NbtTag::String(value) = value {
            out.insert(key.clone(), value.clone());
        }
    }
    Some(out)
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

fn ceil_sqrt(n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    let mut root = (n as f64).sqrt() as usize;
    while root * root < n {
        root += 1;
    }
    while root > 0 && (root - 1) * (root - 1) >= n {
        root -= 1;
    }
    root
}

/// `id -> (name, properties)` from the game's `blocks.json`.
fn load_blocks(path: &Path) -> Result<BTreeMap<u32, Entry>, Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(path)?;
    let root: serde_json::Value = serde_json::from_str(&text)?;
    let mut by_id = BTreeMap::new();
    let Some(blocks) = root.as_object() else {
        return Err("blocks.json is not an object".into());
    };
    for (name, info) in blocks {
        let Some(states) = info.get("states").and_then(|s| s.as_array()) else {
            continue;
        };
        for state in states {
            let Some(id) = state.get("id").and_then(|v| v.as_u64()) else {
                continue;
            };
            let props = state
                .get("properties")
                .and_then(|p| p.as_object())
                .map(|map| {
                    map.iter()
                        .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned()))
                        .collect()
                });
            by_id.insert(id as u32, (name.clone(), props));
        }
    }
    Ok(by_id)
}

/// Grid geometry derived from the state count.
struct Grid {
    rows: usize,
    cols: usize,
}

impl Grid {
    fn from_count(count: usize) -> Self {
        let rows = ceil_sqrt(count);
        let cols = if rows == 0 { 0 } else { count.div_ceil(rows) };
        Self { rows, cols }
    }

    /// `(x, z) -> id` for an odd grid cell.
    fn id_at(&self, x: i32, z: i32) -> Option<usize> {
        if x < 1 || z < 1 || x % 2 != 1 || z % 2 != 1 {
            return None;
        }
        let col = ((x - 1) / 2) as usize;
        let row = ((z - 1) / 2) as usize;
        if col >= self.cols || row >= self.rows {
            return None;
        }
        Some(col * self.rows + row)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(dir) = args.first().filter(|a| !a.starts_with("--")) else {
        return Err(
            "usage: debug_world_dump <region_dir> [--blocks <blocks.json>] [--list] [--rect x0 z0 x1 z1]"
                .into(),
        );
    };
    let mut blocks_path: Option<PathBuf> = None;
    let mut list = false;
    let mut rect: Option<(i32, i32, i32, i32)> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--blocks" => {
                i += 1;
                blocks_path = args.get(i).map(PathBuf::from);
            }
            "--list" => list = true,
            "--rect" => {
                if i + 4 < args.len() {
                    rect = Some((
                        args[i + 1].parse()?,
                        args[i + 2].parse()?,
                        args[i + 3].parse()?,
                        args[i + 4].parse()?,
                    ));
                    i += 4;
                }
            }
            other => return Err(format!("unknown argument: {other}").into()),
        }
        i += 1;
    }

    let mut chunks: Vec<Chunk> = Vec::new();
    for path in region_paths(Path::new(dir)) {
        for stored in load_region(&path)? {
            chunks.push(Chunk::from_stored(&stored)?);
        }
    }
    chunks.sort_by_key(|chunk| (chunk.x, chunk.z));
    println!("chunks: {}", chunks.len());

    // Collect every non-air placement. The debug world is a barrier floor plus
    // the block-state grid one layer up; the analysis needs all of it.
    let mut placements: Vec<(i32, i32, i32, Entry)> = Vec::new();
    for chunk in &chunks {
        for section in &chunk.sections {
            let Some(states) = section.block_states.as_ref() else {
                continue;
            };
            let Some(palette) = decode_palette(states) else {
                continue;
            };
            for ly in 0..16 {
                for lz in 0..16 {
                    for lx in 0..16 {
                        let Some(entry) = palette.entry(lx, ly, lz) else {
                            continue;
                        };
                        if entry.0 != "minecraft:air" && entry.0 != "minecraft:cave_air" {
                            placements.push((
                                chunk.x * 16 + lx as i32,
                                chunk.z * 16 + lz as i32,
                                section.y as i32 * 16 + ly as i32,
                                entry.clone(),
                            ));
                        }
                    }
                }
            }
        }
    }

    let barriers = placements
        .iter()
        .filter(|(_, _, _, entry)| entry.0 == "minecraft:barrier")
        .count();
    let blocks: Vec<&(i32, i32, i32, Entry)> = placements
        .iter()
        .filter(|(_, _, _, entry)| entry.0 != "minecraft:barrier")
        .collect();
    let mut distinct: BTreeMap<String, usize> = BTreeMap::new();
    for (_, _, _, entry) in &blocks {
        *distinct.entry(format_entry(entry)).or_default() += 1;
    }
    let ys: Vec<i32> = placements.iter().map(|p| p.2).collect();
    println!(
        "placements: {} (barrier {}, blocks {}, distinct block states {})",
        placements.len(),
        barriers,
        blocks.len(),
        distinct.len()
    );
    println!(
        "y levels: blocks {:?}, barrier {:?}, all {:?}",
        unique(&blocks.iter().map(|p| p.2).collect::<Vec<_>>()),
        unique(
            &placements
                .iter()
                .filter(|p| p.3 .0 == "minecraft:barrier")
                .map(|p| p.2)
                .collect::<Vec<_>>()
        ),
        unique(&ys)
    );

    if let (Some(x0), Some(x1), Some(z0), Some(z1)) = (
        blocks.iter().map(|p| p.0).min(),
        blocks.iter().map(|p| p.0).max(),
        blocks.iter().map(|p| p.1).min(),
        blocks.iter().map(|p| p.1).max(),
    ) {
        println!("loaded block bounds: x {x0}..{x1}, z {z0}..{z1}");
    }

    // Spawn and world border from `level.dat` (four directories above `region`).
    if let Some(world_dir) = Path::new(dir).ancestors().nth(4) {
        let level = world_dir.join("level.dat");
        if level.exists() {
            if let Ok(level) = read_level_dat(&level) {
                println!(
                    "spawn: ({}, {}, {}), DataVersion {}",
                    level.spawn.x, level.spawn.y, level.spawn.z, level.data_version
                );
            }
            if let Ok(document) = read_world_document(&level) {
                println!("world border: {}", border_of(&document));
            }
        }
    }

    let Some(blocks_path) = blocks_path else {
        if list {
            for (x, z, y, entry) in &blocks {
                println!("{x} {z} {y} {}", format_entry(entry));
            }
        }
        return Ok(());
    };

    let by_id = load_blocks(&blocks_path)?;
    let grid = Grid::from_count(by_id.len());
    println!(
        "formula: state_id = col*{rows} + row, x = 1 + 2*col, z = 1 + 2*row (rows={rows} cols={cols}, count={count})",
        rows = grid.rows,
        cols = grid.cols,
        count = by_id.len()
    );

    let mut matched = 0usize;
    let mut mismatch: Vec<String> = Vec::new();
    for (x, z, _, entry) in &blocks {
        let Some(id) = grid.id_at(*x, *z) else {
            if mismatch.len() < 10 {
                mismatch.push(format!("({x},{z}) is off the grid"));
            }
            continue;
        };
        match by_id.get(&(id as u32)) {
            Some(expected) if same_state(entry, expected) => matched += 1,
            Some(expected) => {
                if mismatch.len() < 10 {
                    mismatch.push(format!(
                        "({x},{z}) id={id} world={} json={}",
                        format_entry(entry),
                        format_entry(expected)
                    ));
                }
            }
            None => {
                if mismatch.len() < 10 {
                    mismatch.push(format!("({x},{z}) id={id} is outside blocks.json"));
                }
            }
        }
    }
    println!(
        "blocks.json check: matched {matched}/{} blocks, {} mismatches",
        blocks.len(),
        blocks.len() - matched
    );
    for line in &mismatch {
        println!("  {line}");
    }

    // Which of the game's states are not physically placed? Count every grid cell
    // at the block layer (including barrier cells), so only truly empty air
    // states remain. The barrier floor sits one layer lower and is ignored.
    let block_y = ys.iter().copied().max().unwrap_or(70);
    let mut placed_ids: BTreeSet<u32> = BTreeSet::new();
    for (x, z, y, entry) in &placements {
        if *y != block_y || entry.0 == "minecraft:air" || entry.0 == "minecraft:cave_air" {
            continue;
        }
        if let Some(id) = grid.id_at(*x, *z) {
            placed_ids.insert(id as u32);
        }
    }
    let missing: Vec<String> = by_id
        .iter()
        .filter(|(id, _)| !placed_ids.contains(id))
        .map(|(id, entry)| format!("{id}:{}", format_entry(entry)))
        .collect();
    println!(
        "states not placed: {} {:?}",
        missing.len(),
        &missing[..missing.len().min(8)]
    );

    if list {
        for (x, z, y, entry) in &blocks {
            let id = grid.id_at(*x, *z);
            println!("{x} {z} {y} {id:?} {}", format_entry(entry));
        }
    }
    if let Some((x0, z0, x1, z1)) = rect {
        for z in z0..=z1 {
            for x in x0..=x1 {
                let name = blocks
                    .iter()
                    .find(|p| p.0 == x && p.1 == z)
                    .map(|p| format_entry(&p.3))
                    .unwrap_or_else(|| "<air>".to_owned());
                println!("({x},{z}) {name}");
            }
        }
    }
    Ok(())
}

fn unique(values: &[i32]) -> Vec<i32> {
    let mut out: Vec<i32> = values.to_vec();
    out.sort_unstable();
    out.dedup();
    out
}

/// Compares a world entry with a `blocks.json` entry. A world entry without
/// properties means "the block's default state", so only the name is compared.
fn same_state(world: &Entry, json: &Entry) -> bool {
    if world.0 != json.0 {
        return false;
    }
    match &world.1 {
        None => true,
        Some(props) => json.1.as_ref() == Some(props),
    }
}

fn border_of(document: &NbtTag) -> String {
    let NbtTag::Compound(root) = document else {
        return "absent (default 29999984)".to_owned();
    };
    let Some(NbtTag::Compound(data)) = root.get("Data") else {
        return "absent (default 29999984)".to_owned();
    };
    let Some(NbtTag::Compound(border)) = data.get("WorldBorder") else {
        return "absent (default 29999984)".to_owned();
    };
    let field = |name: &str| match border.get(name) {
        Some(NbtTag::Double(v)) => format!("{v}"),
        Some(NbtTag::Int(v)) => format!("{v}"),
        Some(NbtTag::Long(v)) => format!("{v}"),
        _ => "?".to_owned(),
    };
    format!(
        "center=({},{}) size={}",
        field("center_x"),
        field("center_z"),
        field("size")
    )
}
