//! Step-28a analysis: derive the vanilla light-mask rule from recorded
//! `level_chunk_with_light` payloads.
//!
//! For every section of every chunk the tool pairs the four mask bits with
//! the section content (the wire's non-air/fluid headers) and with the array
//! content the mask implies (all `0xFF`, all `0x00`, mixed), so the rule is
//! read off the trace instead of assumed.
//!
//! ```text
//! cargo run -p parity --example light_masks -- <trace.jsonl> [<trace.jsonl> ...]
//! ```

use std::collections::BTreeMap;

use parity::dump::read_rows;
use parity::from_base64;
use protocol::{set_bits, LevelChunkWithLight, PacketReader};

/// Step-28a analysis error: message plus any underlying error text.
type AnalError = Box<dyn std::error::Error>;

/// Array content classes the masks can imply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Array {
    AllZero,
    AllFull,
    Mixed,
    Absent,
}

impl Array {
    fn of(bytes: &[u8]) -> Self {
        if bytes.iter().all(|byte| *byte == 0) {
            Self::AllZero
        } else if bytes.iter().all(|byte| *byte == 0xFF) {
            Self::AllFull
        } else {
            Self::Mixed
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::AllZero => "zero",
            Self::AllFull => "full",
            Self::Mixed => "mixed",
            Self::Absent => "absent",
        }
    }
}

/// Section content class from the wire's own headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Content {
    Air,
    Mixed,
    Full,
}

impl Content {
    fn label(self) -> &'static str {
        match self {
            Self::Air => "air",
            Self::Mixed => "mixed",
            Self::Full => "full",
        }
    }
}

/// One observed combination: sky/block mask classes plus section content.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    sky: Array,
    empty_sky: bool,
    block: Array,
    empty_block: bool,
    content: Content,
}

/// Per-file counters.
#[derive(Default)]
struct Acc {
    chunks: usize,
    sections: usize,
    masks: BTreeMap<Key, usize>,
    sky_mixed_positions: BTreeMap<bool, usize>,
    height_range: Option<(i32, i32)>,
    above_surface: BTreeMap<(Array, bool), usize>,
    top_relations: BTreeMap<(i32, i32), usize>,
    top_sky: BTreeMap<Array, usize>,
    top_block: BTreeMap<Array, usize>,
    tops: Vec<(i32, i32, i32, i32)>,
}

fn array_at(arrays: &[Vec<u8>], bit: usize, bits: &[usize]) -> Array {
    match bits.iter().position(|candidate| *candidate == bit) {
        Some(index) => arrays
            .get(index)
            .map_or(Array::Absent, |bytes| Array::of(bytes)),
        None => Array::Absent,
    }
}

/// Heightmap values of id `wanted` as the 9-bit cells the wire packs.
fn heights(chunk: &LevelChunkWithLight, wanted: i32) -> Option<Vec<i32>> {
    let record = chunk.heightmaps.iter().find(|map| map.id == wanted)?;
    let mut values = Vec::with_capacity(256);
    for cell in 0..256_usize {
        let word = record.words.get(cell / 7)?;
        let shift = (cell % 7) * 9;
        values.push(((*word as u64 >> shift) & 0x1FF) as i32);
    }
    Some(values)
}

fn add(path: &str, acc: &mut Acc) -> Result<(), AnalError> {
    let rows = read_rows(std::path::Path::new(path))?;
    for row in rows {
        if row.state != "play"
            || row.dir != "clientbound"
            || row.name != "minecraft:level_chunk_with_light"
        {
            continue;
        }
        let bytes = from_base64(&row.b64).ok_or("bad base64 in trace row")?;
        let mut reader = PacketReader::new(&bytes);
        let chunk = LevelChunkWithLight::decode_payload(&mut reader)?;
        if reader.remaining() != 0 {
            return Err(format!("{} trailing bytes in chunk payload", reader.remaining()).into());
        }
        let sky_bits = set_bits(&chunk.light.sky_mask);
        let block_bits = set_bits(&chunk.light.block_mask);
        let empty_sky = set_bits(&chunk.light.empty_sky_mask);
        let empty_block = set_bits(&chunk.light.empty_block_mask);
        let surface = heights(&chunk, 1).or_else(|| heights(&chunk, 4));
        if let Some(values) = &surface {
            let min = *values.iter().min().unwrap_or(&0);
            let max = *values.iter().max().unwrap_or(&0);
            acc.height_range = Some(match acc.height_range {
                None => (min, max),
                Some((old_min, old_max)) => (old_min.min(min), old_max.max(max)),
            });
        }
        if acc.chunks == 0 && std::env::var_os("LIGHT_MASKS_FIRST").is_some() {
            println!(
                "first chunk {}-{} sections={}",
                chunk.chunk_x,
                chunk.chunk_z,
                chunk.sections.len()
            );
            if let Some(values) = &surface {
                println!(
                    "  surface min={:?} max={:?}",
                    values.iter().min(),
                    values.iter().max()
                );
                let mut per_section = vec![0_usize; chunk.sections.len()];
                for value in values.iter().filter(|value| **value > 0) {
                    let slot = ((value - 1) / 16) as usize;
                    if let Some(cell) = per_section.get_mut(slot) {
                        *cell += 1;
                    }
                }
                println!("  columns whose height falls in each section: {per_section:?}");
            }
        }
        for (index, section) in chunk.sections.iter().enumerate() {
            // Bit i+1: the light masks carry one padding section below the
            // world (step 29a.4).
            let bit = index + 1;
            let sky = array_at(&chunk.light.sky_arrays, bit, &sky_bits);
            let block = array_at(&chunk.light.block_arrays, bit, &block_bits);
            let content = match section.non_air {
                0 => Content::Air,
                4096 => Content::Full,
                _ => Content::Mixed,
            };
            let key = Key {
                sky,
                empty_sky: empty_sky.contains(&bit),
                block,
                empty_block: empty_block.contains(&bit),
                content,
            };
            *acc.masks.entry(key).or_insert(0) += 1;
            acc.sections += 1;
            if acc.chunks == 0 && std::env::var_os("LIGHT_MASKS_FIRST").is_some() {
                println!(
                    "  slot {index:>2} y={:>3} non_air={:>4} fluid={:>4} sky={:<5} emptyS={:<5} block={:<5} emptyB={}",
                    -64 + index as i32 * 16,
                    section.non_air,
                    section.fluid,
                    sky.label(),
                    empty_sky.contains(&bit),
                    block.label(),
                    empty_block.contains(&bit),
                );
            }
            if sky == Array::Mixed {
                *acc.sky_mixed_positions.entry(bit > 3).or_insert(0) += 1;
            }
            if let Some(values) = &surface {
                // Heightmap words are y+64+1 (the cell above the surface);
                // section base is the block y.
                let base = -64 + index as i32 * 16;
                let top = base + 15;
                let columns = values.iter().filter(|v| **v > 0).count();
                let above = values.iter().filter(|v| **v > 0 && **v - 65 > top).count();
                let key = (sky, columns == 0 || above == columns);
                *acc.above_surface.entry(key).or_insert(0) += 1;
            }
        }
        let top_solid = chunk
            .sections
            .iter()
            .rposition(|section| section.non_air > 0)
            .map(|index| index as i32)
            .unwrap_or(-1);
        let top_sky = (0..chunk.sections.len())
            .rev()
            .find(|bit| sky_bits.contains(bit) || empty_sky.contains(bit))
            .map(|bit| bit as i32)
            .unwrap_or(-1);
        let top_block = (0..chunk.sections.len())
            .rev()
            .find(|bit| block_bits.contains(bit) || empty_block.contains(bit))
            .map(|bit| bit as i32)
            .unwrap_or(-1);
        *acc.top_relations
            .entry((top_sky - top_solid, top_block - top_solid))
            .or_insert(0) += 1;
        acc.tops
            .push((chunk.chunk_x, chunk.chunk_z, top_solid, top_sky));
        if top_sky >= 0 {
            let bit = top_sky as usize;
            *acc.top_sky
                .entry(array_at(&chunk.light.sky_arrays, bit, &sky_bits))
                .or_insert(0) += 1;
        }
        if top_block >= 0 {
            let bit = top_block as usize;
            *acc.top_block
                .entry(array_at(&chunk.light.block_arrays, bit, &block_bits))
                .or_insert(0) += 1;
        }
        acc.chunks += 1;
    }
    Ok(())
}

fn report(path: &str, acc: &Acc) {
    println!(
        "=== {path}: {} chunks, {} sections ===",
        acc.chunks, acc.sections
    );
    println!(
        "heightmap raw range: {:?} (0 means no block in the column)",
        acc.height_range
    );
    println!(
        "top present minus top solid (sky, block): {:?}",
        acc.top_relations
    );
    println!("top sky array class: {:?}", acc.top_sky);
    println!("top block array class: {:?}", acc.top_block);
    let mut neighbor = BTreeMap::new();
    for (x, z, _solid, sky) in &acc.tops {
        let near = acc
            .tops
            .iter()
            .filter(|(ox, oz, _, _)| (ox - x).abs() <= 1 && (oz - z).abs() <= 1)
            .map(|(_, _, solid, _)| *solid)
            .max()
            .unwrap_or(-1);
        *neighbor.entry(sky - near).or_insert(0) += 1;
    }
    println!("top sky minus max top solid in 3x3: {neighbor:?}");
    println!(
        "sky row index > 3 (mixed arrays): {:?}",
        acc.sky_mixed_positions
    );
    println!(
        "(sky mask, whole section above all columns): {:?}",
        acc.above_surface
    );
    println!(
        "{:<7} {:<6} {:<7} {:<7} {:<7} {:>8}",
        "sky", "emptyS", "block", "emptyB", "content", "sections"
    );
    for (key, count) in &acc.masks {
        println!(
            "{:<7} {:<6} {:<7} {:<7} {:<7} {:>8}",
            key.sky.label(),
            key.empty_sky,
            key.block.label(),
            key.empty_block,
            key.content.label(),
            count
        );
    }
    println!();
}

fn main() -> Result<(), AnalError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: light_masks <trace.jsonl> [<trace.jsonl> ...]");
        std::process::exit(2);
    }
    for path in &args {
        let mut acc = Acc::default();
        add(path, &mut acc)?;
        report(path, &acc);
    }
    Ok(())
}
