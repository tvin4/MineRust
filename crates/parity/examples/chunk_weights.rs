//! Step-27e analysis: decompose `level_chunk_with_light` payloads into wire
//! components and compare vanilla vs ours (evidence for the chunk-weight
//! gap). Run with the two recorded traces:
//!
//! ```text
//! cargo run -p parity --example chunk_weights -- <vanilla.jsonl> <ours.jsonl>
//! ```
//!
//! Component sizes follow the layout in `crates/protocol/src/packets/`
//! `chunk_payload.rs` and are checked against the real payload length, so the
//! arithmetic cannot silently drift from the codec.

use std::collections::BTreeMap;

use parity::dump::read_rows;
use parity::from_base64;
use protocol::{LevelChunkWithLight, PacketReader, PaletteContainer};

const LIGHT_ARRAY_BYTES: usize = 2048;

/// Byte length of a VarInt encoding of a non-negative value.
fn varint_len(value: i64) -> usize {
    let mut value = value as u32;
    let mut len = 1;
    while value >= 0x80 {
        value >>= 7;
        len += 1;
    }
    len
}

fn container_len(container: &PaletteContainer) -> usize {
    match container {
        PaletteContainer::Single(value) => varint_len(0) + varint_len(*value as i64),
        PaletteContainer::Packed {
            bits,
            palette,
            data,
        } => {
            varint_len(*bits as i64)
                + varint_len(palette.len() as i64)
                + palette
                    .iter()
                    .map(|id| varint_len(*id as i64))
                    .sum::<usize>()
                + data.len()
        }
    }
}

fn bitset_len(mask: &[u8]) -> usize {
    varint_len(mask.len() as i64) + mask.len()
}

fn arrays_len(arrays: &[Vec<u8>]) -> usize {
    varint_len(arrays.len() as i64)
        + arrays
            .iter()
            .map(|array| varint_len(LIGHT_ARRAY_BYTES as i64) + array.len())
            .sum::<usize>()
}

/// Set bits of a Java `BitSet.toByteArray`, least significant bit first.
fn mask_bits(mask: &[u8]) -> usize {
    mask.iter().map(|byte| byte.count_ones() as usize).sum()
}

#[derive(Default)]
struct LightStats {
    arrays: usize,
    all_ff: usize,
    all_zero: usize,
    mixed: usize,
}

impl LightStats {
    fn add(&mut self, array: &[u8]) {
        self.arrays += 1;
        if array.iter().all(|b| *b == 0xFF) {
            self.all_ff += 1;
        } else if array.iter().all(|b| *b == 0) {
            self.all_zero += 1;
        } else {
            self.mixed += 1;
        }
    }
}

/// Per-component byte totals plus the counters the report needs.
#[derive(Default)]
struct Acc {
    chunks: usize,
    total: usize,
    coords: usize,
    heightmaps: usize,
    sections: usize,
    section_prefix: usize,
    blocks: usize,
    biomes: usize,
    block_entities: usize,
    light: usize,
    light_masks: usize,
    sky: LightStats,
    block: LightStats,
    sky_mask_bits: usize,
    empty_sky_mask_bits: usize,
    block_mask_bits: usize,
    empty_block_mask_bits: usize,
    packed_sections: usize,
    single_sections: usize,
    section_count: usize,
    sections_max: usize,
    chunk_min: usize,
    chunk_max: usize,
    heightmap_shapes: BTreeMap<String, usize>,
    buckets: BTreeMap<usize, usize>,
}

/// Error type of the analysis: a message plus any underlying error text.
type AnalError = Box<dyn std::error::Error>;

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

        let coords = 8;
        let heightmaps = varint_len(chunk.heightmaps.len() as i64)
            + chunk
                .heightmaps
                .iter()
                .map(|map| {
                    varint_len(map.id as i64)
                        + varint_len(map.words.len() as i64)
                        + 8 * map.words.len()
                })
                .sum::<usize>();

        let mut blob = 0usize;
        let mut blocks = 0usize;
        let mut biomes = 0usize;
        for section in &chunk.sections {
            let block_len = container_len(&section.blocks);
            let biome_len = container_len(&section.biomes);
            blocks += block_len;
            biomes += biome_len;
            // Two `u16` headers (non-air and fluid) precede the containers.
            blob += 4 + block_len + biome_len;
            match &section.blocks {
                PaletteContainer::Single(_) => acc.single_sections += 1,
                PaletteContainer::Packed { .. } => acc.packed_sections += 1,
            }
        }
        let section_prefix = varint_len(blob as i64);
        let sections = section_prefix + blob;
        acc.section_count += chunk.sections.len();
        acc.sections_max = acc.sections_max.max(chunk.sections.len());

        let block_entities = varint_len(chunk.block_entities.len() as i64)
            + chunk
                .block_entities
                .iter()
                .map(|entity| 3 + varint_len(entity.type_id as i64) + entity.nbt.len())
                .sum::<usize>();

        let light_masks = bitset_len(&chunk.light.sky_mask)
            + bitset_len(&chunk.light.block_mask)
            + bitset_len(&chunk.light.empty_sky_mask)
            + bitset_len(&chunk.light.empty_block_mask);
        let light = light_masks
            + arrays_len(&chunk.light.sky_arrays)
            + arrays_len(&chunk.light.block_arrays);

        for array in &chunk.light.sky_arrays {
            acc.sky.add(array);
        }
        for array in &chunk.light.block_arrays {
            acc.block.add(array);
        }
        acc.sky_mask_bits += mask_bits(&chunk.light.sky_mask);
        acc.empty_sky_mask_bits += mask_bits(&chunk.light.empty_sky_mask);
        acc.block_mask_bits += mask_bits(&chunk.light.block_mask);
        acc.empty_block_mask_bits += mask_bits(&chunk.light.empty_block_mask);

        let sum = coords + heightmaps + sections + block_entities + light;
        if sum != bytes.len() {
            return Err(format!(
                "component arithmetic {sum} != payload length {}",
                bytes.len()
            )
            .into());
        }

        acc.chunks += 1;
        acc.total += bytes.len();
        acc.coords += coords;
        acc.heightmaps += heightmaps;
        acc.sections += sections;
        acc.blocks += blocks;
        acc.section_prefix += section_prefix;
        acc.biomes += biomes;
        acc.block_entities += block_entities;
        acc.light += light;
        acc.light_masks += light_masks;
        if acc.chunks == 1 {
            acc.chunk_min = bytes.len();
        }
        acc.chunk_max = acc.chunk_max.max(bytes.len());
        *acc.buckets.entry(bytes.len() / 1024).or_insert(0) += 1;

        let ids = chunk
            .heightmaps
            .iter()
            .map(|map| format!("{}:{}", map.id, map.words.len()))
            .collect::<Vec<_>>()
            .join(",");
        *acc.heightmap_shapes.entry(ids).or_insert(0) += 1;
    }
    Ok(())
}

fn pct(part: usize, total: usize) -> f64 {
    100.0 * part as f64 / total.max(1) as f64
}

fn light_line(label: &str, stats: &LightStats, chunks: usize) -> String {
    format!(
        "{label}: {} arrays ({:.2}/chunk) all-FF(15)={} all-00={} mixed={}",
        stats.arrays,
        stats.arrays as f64 / chunks.max(1) as f64,
        stats.all_ff,
        stats.all_zero,
        stats.mixed
    )
}

fn report(label: &str, a: &Acc) {
    println!("=== {label}: {} chunks ===", a.chunks);
    println!(
        "total={} avg={:.0} min={} max={}",
        a.total,
        a.total as f64 / a.chunks.max(1) as f64,
        a.chunk_min,
        a.chunk_max
    );
    let rows = [
        ("coords", a.coords),
        ("heightmaps", a.heightmaps),
        ("sections", a.sections),
        ("  section prefix", a.section_prefix),
        ("  blocks", a.blocks),
        ("  biomes", a.biomes),
        ("block_entities", a.block_entities),
        ("light", a.light),
        ("  light masks", a.light_masks),
    ];
    for (name, value) in rows {
        println!("  {name:<18} {value:>10}  {:>5.1}%", pct(value, a.total));
    }
    println!(
        "  light arrays bytes={} avg/chunk={:.2}",
        (a.sky.arrays + a.block.arrays) * (LIGHT_ARRAY_BYTES + 2),
        (a.sky.arrays + a.block.arrays) as f64 / a.chunks.max(1) as f64
    );
    println!("  {}", light_line("sky", &a.sky, a.chunks));
    println!("  {}", light_line("block", &a.block, a.chunks));
    println!(
        "  mask bits/chunk: sky={:.2} empty_sky={:.2} block={:.2} empty_block={:.2}",
        a.sky_mask_bits as f64 / a.chunks.max(1) as f64,
        a.empty_sky_mask_bits as f64 / a.chunks.max(1) as f64,
        a.block_mask_bits as f64 / a.chunks.max(1) as f64,
        a.empty_block_mask_bits as f64 / a.chunks.max(1) as f64
    );
    println!(
        "  sections: max={} count={} single={} packed={}",
        a.sections_max, a.section_count, a.single_sections, a.packed_sections
    );
    println!("  heightmap shapes: {:?}", a.heightmap_shapes);
    let mut buckets: Vec<_> = a.buckets.iter().collect();
    buckets.sort();
    println!(
        "  payload KiB buckets: {:?}",
        buckets
            .iter()
            .map(|(k, v)| format!("{k}x{v}"))
            .collect::<Vec<_>>()
    );
    println!();
}

fn main() -> Result<(), AnalError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("usage: chunk_weights <vanilla.jsonl> <ours.jsonl>");
        std::process::exit(2);
    }
    let mut vanilla = Acc::default();
    let mut ours = Acc::default();
    add(&args[0], &mut vanilla)?;
    add(&args[1], &mut ours)?;
    report("vanilla", &vanilla);
    report("ours", &ours);
    Ok(())
}
