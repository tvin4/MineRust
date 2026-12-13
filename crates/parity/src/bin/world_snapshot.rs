//! `world-snapshot`: the canonical world-state snapshot of a region directory
//! (Шаг 76a/76b), and the diff of two snapshots (Шаг 76d).
//!
//! Usage:
//!   world-snapshot --region <dir> [--from X Z] [--to X Z] --out <file>
//!   world-snapshot diff <a.snap> <b.snap> [--limit N]
//!
//! `--region` points at the `region` directory of a dimension (a vanilla world
//! after `save-all flush` or the template's
//! `dimensions/minecraft/overworld/region`); the default range is `-2..2` in
//! both axes. The file is the zlib-compressed canonical snapshot; the hash is
//! printed for the report and for golden comparison.

use std::path::PathBuf;

use data::BlockStates;
use world::{diff, load_region, Chunk, Snapshot};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = if args.first().map(String::as_str) == Some("diff") {
        diff_mode(&args[1..])
    } else {
        snapshot_mode(&args)
    };
    if let Err(error) = result {
        eprintln!("world-snapshot: {error}");
        std::process::exit(2);
    }
}

/// `--region <dir> [--from X Z] [--to X Z] --out <file> [--blocks <report>]`.
fn snapshot_mode(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut region: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut blocks_report: Option<PathBuf> = None;
    let mut from = (-2, -2);
    let mut to = (2, 2);
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--region" => {
                region = Some(PathBuf::from(take(args, &mut index)?));
            }
            "--out" => {
                out = Some(PathBuf::from(take(args, &mut index)?));
            }
            "--blocks" => {
                blocks_report = Some(PathBuf::from(take(args, &mut index)?));
            }
            "--from" => {
                from = (number(args, &mut index)?, number(args, &mut index)?);
            }
            "--to" => {
                to = (number(args, &mut index)?, number(args, &mut index)?);
            }
            other => return Err(format!("unknown argument {other}").into()),
        }
        index += 1;
    }
    let region = region.ok_or("--region is required")?;
    let out = out.ok_or("--out is required")?;
    let canonical = match &blocks_report {
        Some(path) => Some(canonicaliser(path)?),
        None => None,
    };
    let chunks = load_chunks(&region, from, to)?;
    if chunks.is_empty() {
        return Err(format!("no chunks in {region:?} for {from:?}..={to:?}").into());
    }
    let snapshot = match &canonical {
        Some(canonical) => Snapshot::from_chunks_with(&chunks, canonical.as_ref())?,
        None => Snapshot::from_chunks(&chunks)?,
    };
    snapshot.write_zlib(&out)?;
    let hash = hex(&snapshot.hash());
    let cells: usize = snapshot
        .chunks
        .iter()
        .flat_map(|chunk| chunk.sections.iter())
        .map(|section| section.cells.len())
        .sum();
    println!(
        "snapshot: chunks={} cells={} block_entities={} hash={} out={}",
        snapshot.chunks.len(),
        cells,
        snapshot
            .chunks
            .iter()
            .map(|chunk| chunk.block_entities.len())
            .sum::<usize>(),
        hash,
        out.display()
    );
    Ok(())
}

/// `diff <a> <b> [--limit N]`.
fn diff_mode(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    if args.len() < 2 {
        return Err("diff needs two snapshot files".into());
    }
    let limit = match args.iter().position(|arg| arg == "--limit") {
        Some(index) => args
            .get(index + 1)
            .ok_or("--limit needs a number")?
            .parse::<usize>()?,
        None => 32,
    };
    let a = Snapshot::read_zlib(&args[0])?;
    let b = Snapshot::read_zlib(&args[1])?;
    let result = diff(&a, &b, limit);
    println!(
        "diff: a={} b={} blocks={} (shown {}) sky_sections={} block_sections={} heightmaps={} entities={}",
        hex(&a.hash()),
        hex(&b.hash()),
        result.block_count,
        result.blocks.len(),
        result.sky_light.len(),
        result.block_light.len(),
        result.heightmaps.len(),
        result.block_entities.len()
    );
    for chunk in &result.chunks_only_in_a {
        println!("chunk only in a: {chunk:?}");
    }
    for chunk in &result.chunks_only_in_b {
        println!("chunk only in b: {chunk:?}");
    }
    for block in &result.blocks {
        println!(
            "block ({}, {}, {}): a={:?} b={:?}",
            block.x, block.y, block.z, block.a, block.b
        );
    }
    for section in &result.sky_light {
        println!("sky light differs: chunk {section:?}");
    }
    for section in &result.block_light {
        println!("block light differs: chunk {section:?}");
    }
    for heightmap in &result.heightmaps {
        println!("heightmap differs: {heightmap:?}");
    }
    for entity in &result.block_entities {
        println!("block entity differs: {entity:?}");
    }
    if result.is_empty() {
        println!("worlds match");
    }
    Ok(())
}

/// A canonicaliser that prints the **full** property set of a stored palette
/// entry, resolved through the block report (Шаг 76e: the disk stores only some
/// properties, the wire expands all of them).
fn canonicaliser(
    report: &PathBuf,
) -> Result<Box<world::CanonicalState>, Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(report)?;
    let blocks = BlockStates::parse(&text, report.display().to_string())?;
    let closure = move |name: &str, stored: Option<&std::collections::BTreeMap<String, String>>| {
        let overrides = stored.cloned().unwrap_or_default();
        let id = blocks.state_id_with_overrides(name, &overrides);
        let Some(properties) = id.and_then(|id| blocks.properties(id)) else {
            return stored_text(name, stored);
        };
        let mut out = name.to_owned();
        if !properties.is_empty() {
            out.push('{');
            out.push_str(
                &properties
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            out.push('}');
        }
        out
    };
    Ok(Box::new(closure))
}

/// The stored text, used when the report does not know the entry.
fn stored_text(
    name: &str,
    properties: Option<&std::collections::BTreeMap<String, String>>,
) -> String {
    let mut text = name.to_owned();
    if let Some(properties) = properties {
        if !properties.is_empty() {
            text.push('{');
            text.push_str(
                &properties
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            text.push('}');
        }
    }
    text
}

/// Loads and filters the chunks of `region` in `from..=to`.
fn load_chunks(
    region: &PathBuf,
    from: (i32, i32),
    to: (i32, i32),
) -> Result<Vec<Chunk>, Box<dyn std::error::Error>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(region)?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "mca"))
        .collect();
    files.sort();
    let mut chunks = Vec::new();
    for path in files {
        for stored in load_region(&path)? {
            if stored.x < from.0 || stored.x > to.0 || stored.z < from.1 || stored.z > to.1 {
                continue;
            }
            chunks.push(Chunk::from_stored(&stored)?);
        }
    }
    Ok(chunks)
}

/// The next argument as text.
fn take<'a>(args: &'a [String], index: &mut usize) -> Result<&'a str, Box<dyn std::error::Error>> {
    *index += 1;
    args.get(*index)
        .map(String::as_str)
        .ok_or_else(|| "missing argument value".into())
}

/// The next argument as a number.
fn number(args: &[String], index: &mut usize) -> Result<i32, Box<dyn std::error::Error>> {
    Ok(take(args, index)?.parse::<i32>()?)
}

/// Lower-case hex of a hash.
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}
