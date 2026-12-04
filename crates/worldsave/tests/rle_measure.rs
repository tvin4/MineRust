//! Size of `.mrchunk` documents with and without the PackBits section RLE
//! added in Шаг 35 (ignored: run on demand).
//!
//! `cargo test -p worldsave --release --test rle_measure -- --ignored --nocapture`
//!
//! With `MRSV_MEASURE_DIR` pointing at a `chunks/` directory (for example the
//! S27b run `E:/MineRust-data/autotests/2026-12-01_s27b-ours-step34c-r4/save/chunks`),
//! every `.mrchunk` is decoded with the current reader and re-encoded, and the
//! before/after sizes are printed. Without the variable, a synthetic
//! S27b-shaped light block is measured instead. The files stay outside the
//! repository; this test only reads them.

use std::fs;
use std::path::Path;

use net::light::{ChunkLight, LIGHT_SECTIONS};
use worldsave::format::{decode, encode, ChunkDiff};

/// Nibble-array bytes of one section.
const SECTION_BYTES: usize = 2048;

/// Reads every `.mrchunk` under `MRSV_MEASURE_DIR` and reports the size the
/// current encoding gives the same decoded content.
#[test]
#[ignore]
fn report_rle_sizes() {
    if let Ok(dir) = std::env::var("MRSV_MEASURE_DIR") {
        measure_directory(Path::new(&dir));
    }
    measure_synthetic();
}

/// Measures a directory of saved chunk diffs, before (on disk) and after
/// (re-encoded).
fn measure_directory(dir: &Path) {
    let mut files: Vec<_> = match fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "mrchunk"))
            .collect(),
        Err(err) => {
            println!("cannot read {dir:?}: {err}");
            return;
        }
    };
    files.sort();
    let (mut before, mut after) = (0_usize, 0_usize);
    for path in &files {
        let Ok(bytes) = fs::read(path) else {
            println!("cannot read {path:?}");
            continue;
        };
        let diff = match decode(&bytes) {
            Ok(diff) => diff,
            Err(err) => {
                println!("{:?}: not decodable: {err}", path.file_name());
                continue;
            }
        };
        let encoded = encode(&diff);
        before += bytes.len();
        after += encoded.len();
        println!(
            "{:>16}: {} -> {} bytes",
            path.file_name().unwrap_or_default().to_string_lossy(),
            bytes.len(),
            encoded.len()
        );
    }
    if !files.is_empty() {
        println!("total: {before} -> {after} bytes ({} files)", files.len());
    }
}

/// Builds a light block shaped like the S27b fixture: mostly open sky with a
/// lit pocket, a ceiling and a shadowed column, then reports the size of the
/// whole document.
fn measure_synthetic() {
    let mut block = vec![0_u8; LIGHT_SECTIONS * SECTION_BYTES];
    let mut sky = vec![0u8; LIGHT_SECTIONS * SECTION_BYTES];
    // Sky: the top sections are open (all 0xFF), the ones around the fixture
    // carry a ceiling (half 0xFF, half 0x00) that is not uniform.
    for slot in 15..LIGHT_SECTIONS {
        sky[slot * SECTION_BYTES..][..SECTION_BYTES].fill(0xFF);
    }
    for slot in 10..15 {
        let section = &mut sky[slot * SECTION_BYTES..][..SECTION_BYTES];
        section[..SECTION_BYTES / 2].fill(0xFF);
    }
    // Block light: one section with a glowing pocket that decays outwards.
    let pocket = &mut block[10 * SECTION_BYTES..][..SECTION_BYTES];
    for (index, value) in pocket.iter_mut().enumerate() {
        *value = (7 - (index % 8) as i32).max(0) as u8;
    }
    let light = ChunkLight::from_flat(block, sky).expect("two full layers");
    let cells = vec![(40 * 4096 + 5, 1), (40 * 4096 + 6, 1)];
    let no_light = ChunkDiff {
        chunk_x: 8,
        chunk_z: -3,
        changes: cells.clone(),
        light: None,
    };
    let with_light = ChunkDiff {
        chunk_x: 8,
        chunk_z: -3,
        changes: cells,
        light: Some(light),
    };
    println!(
        "synthetic: cells only {} bytes, with light {} bytes",
        encode(&no_light).len(),
        encode(&with_light).len()
    );
}
