//! Step-29a.4 evidence: compare the chunk light block of two recordings per
//! chunk coordinate (vanilla vs ours on the same world), so the remaining
//! chunk-weight gap can be attributed to concrete sections instead of runs
//! that cover different chunk sets.
//!
//! ```text
//! cargo run -p parity --example light_compare -- <vanilla.jsonl> <ours.jsonl>
//! ```
//!
//! For every chunk coordinate both traces carry:
//! - the mask bits per section (sky/block/empty_sky/empty_block),
//! - whether both sides send an array for a section and whether the 2048
//!   bytes agree.
//!
//! `light_update` is not part of this comparison; it only looks at the light
//! block of `level_chunk_with_light`.

use std::collections::{BTreeMap, BTreeSet};

use parity::dump::read_rows;
use parity::from_base64;
use protocol::{LevelChunkWithLight, LightData, PacketReader};

type AnalError = Box<dyn std::error::Error>;

fn load(path: &str) -> Result<BTreeMap<(i32, i32), LightData>, AnalError> {
    let rows = read_rows(std::path::Path::new(path))?;
    let mut out = BTreeMap::new();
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
        out.insert((chunk.chunk_x, chunk.chunk_z), chunk.light);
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
    array_only_vanilla: usize,
    array_only_ours: usize,
    array_equal: usize,
    array_differs: usize,
    /// Sections where the vanilla mask has the bit and ours does not (or the
    /// reverse), split by sky/block.
    sky_bits_vanilla: usize,
    sky_bits_ours: usize,
    block_bits_vanilla: usize,
    block_bits_ours: usize,
    empty_sky_bits_vanilla: usize,
    empty_sky_bits_ours: usize,
    empty_block_bits_vanilla: usize,
    empty_block_bits_ours: usize,
}

fn compare_chunk(vanilla: &LightData, ours: &LightData, acc: &mut Diff) {
    let vs = bits(&vanilla.sky_mask);
    let os = bits(&ours.sky_mask);
    let vb = bits(&vanilla.block_mask);
    let ob = bits(&ours.block_mask);
    let ves = bits(&vanilla.empty_sky_mask);
    let oes = bits(&ours.empty_sky_mask);
    let veb = bits(&vanilla.empty_block_mask);
    let oeb = bits(&ours.empty_block_mask);

    acc.sky_bits_vanilla += vs.len();
    acc.sky_bits_ours += os.len();
    acc.block_bits_vanilla += vb.len();
    acc.block_bits_ours += ob.len();
    acc.empty_sky_bits_vanilla += ves.len();
    acc.empty_sky_bits_ours += oes.len();
    acc.empty_block_bits_vanilla += veb.len();
    acc.empty_block_bits_ours += oeb.len();

    for slot in vs.union(&os) {
        let v = vs.contains(slot);
        let o = os.contains(slot);
        match (v, o) {
            (true, false) => {
                acc.mask_only_vanilla += 1;
            }
            (false, true) => {
                acc.mask_only_ours += 1;
            }
            (true, true) => match (
                array_for(&vanilla.sky_arrays, &vs, *slot),
                array_for(&ours.sky_arrays, &os, *slot),
            ) {
                (Some(a), Some(b)) if a == b => acc.array_equal += 1,
                (Some(_), Some(_)) => acc.array_differs += 1,
                _ => {}
            },
            (false, false) => {}
        }
    }
    for slot in vb.union(&ob) {
        let v = vb.contains(slot);
        let o = ob.contains(slot);
        match (v, o) {
            (true, false) => {
                acc.mask_only_vanilla += 1;
            }
            (false, true) => {
                acc.mask_only_ours += 1;
            }
            (true, true) => match (
                array_for(&vanilla.block_arrays, &vb, *slot),
                array_for(&ours.block_arrays, &ob, *slot),
            ) {
                (Some(a), Some(b)) if a == b => acc.array_equal += 1,
                (Some(_), Some(_)) => acc.array_differs += 1,
                _ => acc.array_only_vanilla += 1,
            },
            (false, false) => {}
        }
    }
}

fn main() -> Result<(), AnalError> {
    let mut args = std::env::args().skip(1);
    let vanilla_path = args
        .next()
        .ok_or("usage: light_compare <vanilla.jsonl> <ours.jsonl>")?;
    let ours_path = args
        .next()
        .ok_or("usage: light_compare <vanilla.jsonl> <ours.jsonl>")?;

    let vanilla = load(&vanilla_path)?;
    let ours = load(&ours_path)?;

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
    let mut differing_chunks = Vec::new();
    for key in &common {
        let before =
            acc.array_differs + acc.array_equal + acc.array_only_vanilla + acc.array_only_ours;
        compare_chunk(&vanilla[key], &ours[key], &mut acc);
        let after =
            acc.array_differs + acc.array_equal + acc.array_only_vanilla + acc.array_only_ours;
        let shape_differs = vanilla[key].sky_mask != ours[key].sky_mask
            || vanilla[key].block_mask != ours[key].block_mask
            || vanilla[key].empty_sky_mask != ours[key].empty_sky_mask
            || vanilla[key].empty_block_mask != ours[key].empty_block_mask;
        if shape_differs || after != before {
            differing_chunks.push(*key);
        }
    }

    println!("\n== per-section totals over common chunks ==");
    println!(
        "sky mask bits:          vanilla={} ours={}",
        acc.sky_bits_vanilla, acc.sky_bits_ours
    );
    println!(
        "empty_sky mask bits:    vanilla={} ours={}",
        acc.empty_sky_bits_vanilla, acc.empty_sky_bits_ours
    );
    println!(
        "block mask bits:        vanilla={} ours={}",
        acc.block_bits_vanilla, acc.block_bits_ours
    );
    println!(
        "empty_block mask bits:  vanilla={} ours={}",
        acc.empty_block_bits_vanilla, acc.empty_block_bits_ours
    );
    println!("mask bit only vanilla:  {}", acc.mask_only_vanilla);
    println!("mask bit only ours:     {}", acc.mask_only_ours);
    println!("arrays equal:           {}", acc.array_equal);
    println!("arrays differ:          {}", acc.array_differs);
    println!("array only vanilla:     {}", acc.array_only_vanilla);
    println!("array only ours:        {}", acc.array_only_ours);
    println!(
        "chunks with any diff:   {} / {}",
        differing_chunks.len(),
        common.len()
    );

    for key in differing_chunks.iter().take(20) {
        let v = &vanilla[key];
        let o = &ours[key];
        println!(
            "  ({},{}): sky v/o {}~{} vs {}~{} | block v/o {}~{} vs {}~{} | empty sky v/o {} vs {} | empty block v/o {} vs {}",
            key.0,
            key.1,
            bits(&v.sky_mask).len(),
            v.sky_arrays.len(),
            bits(&o.sky_mask).len(),
            o.sky_arrays.len(),
            bits(&v.block_mask).len(),
            v.block_arrays.len(),
            bits(&o.block_mask).len(),
            o.block_arrays.len(),
            bits(&v.empty_sky_mask).len(),
            bits(&o.empty_sky_mask).len(),
            bits(&v.empty_block_mask).len(),
            bits(&o.empty_block_mask).len(),
        );
    }

    Ok(())
}
