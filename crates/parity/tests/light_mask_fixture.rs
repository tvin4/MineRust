//! Step-30c regression: our wire-light masks against the committed vanilla
//! fixture.
//!
//! `cargo test -p parity --test light_mask_fixture`
//!
//! The fixture (`tests/fixtures/light_masks.json`) holds numbers only:
//! per chunk the four masks and the two array counts, extracted from the
//! owner's vanilla `level_chunk_with_light` recordings by
//! `parity/examples/light_fixture.rs`. This test rebuilds our light block for
//! the same chunks through the production path (`server::TemplateWorld`, the
//! 3x3 neighbourhood top included, exactly as `light_pin` does) and compares:
//!
//! * `block_mask` / `empty_block_mask` / `empty_sky_mask` byte for byte;
//! * `sky_mask` byte for byte, with the one documented tolerance: our engine
//!   top is `3x3 highest non-air + 2`, so at a batch border it can carry one
//!   extra full-15 sky slot above vanilla's (`sky_mask` gains exactly
//!   `vanilla top + 1` and that slot's array is all `0xFF`). This is the
//!   47-of-601 difference step 29a.4 recorded and accepted;
//! * the array counts: at most vanilla + 1 (block arrays are asserted equal,
//!   the count that step 29a.4 found identical in 6158 arrays).
//!
//! The test skips (returns) when the owner's `server.toml`, world template or
//! report files are not present, so `cargo test --workspace` stays green on a
//! checkout without the game data.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use net::ChunkSource as _;
use protocol::LightData;

/// The committed fixture (numbers only).
const FIXTURE: &str = include_str!("fixtures/light_masks.json");

/// Decodes a hex mask string into bytes.
fn hex_bytes(text: &str) -> Vec<u8> {
    let text = text.trim();
    assert!(
        text.len().is_multiple_of(2),
        "hex mask has an odd length: {text}"
    );
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).expect("hex mask"))
        .collect()
}

/// The set bits of a mask (byte `i` holds bits `8i..8i+7`).
fn bits(mask: &[u8]) -> Vec<usize> {
    let mut set = Vec::new();
    for (byte_index, byte) in mask.iter().enumerate() {
        for branch in 0..8 {
            if (byte >> branch) & 1 == 1 {
                set.push(byte_index * 8 + branch);
            }
        }
    }
    set
}

/// True when `ours` equals `vanilla`, or is vanilla plus the single
/// documented full-15 sky slot directly above vanilla's highest bit.
fn sky_mask_within_tolerance(vanilla: &[u8], ours: &[u8]) -> bool {
    let v = bits(vanilla);
    let o = bits(ours);
    if v == o {
        return true;
    }
    let Some(top) = v.last() else {
        return false;
    };
    let mut tolerated = v.clone();
    tolerated.push(top + 1);
    o == tolerated
}

/// The index of a mask bit in the array vector (arrays are in ascending bit
/// order), or `None`.
fn array_for<'a>(arrays: &'a [Vec<u8>], mask: &[u8], bit: usize) -> Option<&'a Vec<u8>> {
    let index = bits(mask).iter().position(|candidate| *candidate == bit)?;
    arrays.get(index)
}

/// Loads our production light block for the template world, by chunk.
fn load_ours(server_toml: &Path) -> Option<BTreeMap<(i32, i32), LightData>> {
    let config = server::load_config(server_toml).ok()?;
    let world_dir = config.world_dir.as_deref()?;
    let region_dir = Path::new(world_dir).join("dimensions/minecraft/overworld/region");
    let level_dat = Path::new(world_dir).join("level.dat");
    let blocks_path = config.blocks_report.as_deref()?;
    let registries_path = config.registries_report.as_deref()?;
    for path in [
        &region_dir,
        Path::new(blocks_path),
        Path::new(registries_path),
    ] {
        if !path.exists() {
            eprintln!("skip: {} is missing", path.display());
            return None;
        }
    }
    let level = world::read_level_dat(&level_dat).ok()?;
    let registries = data::load_registries_report(Path::new(registries_path)).ok()?;
    let game_data = data::load_from_jar(
        Path::new(&config.client_jar),
        Some(Path::new(registries_path)),
    )
    .ok()?;
    let tables = Arc::new(server::WireTables::new(
        data::BlockStates::load(Path::new(blocks_path)).ok()?,
        registries,
        Arc::new(game_data),
        data::CollisionShapes::default(),
    ));
    let world = server::TemplateWorld::new(region_dir, level.data_version, tables);
    let store = world.load_batch().ok()?;
    let snapshot = store.snapshot();
    let mut out = BTreeMap::new();
    for chunk in snapshot.chunks() {
        out.insert((chunk.chunk_x, chunk.chunk_z), chunk.light.clone());
    }
    Some(out)
}

#[test]
fn our_light_masks_match_the_vanilla_fixture() {
    let server_toml = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("server.toml");
    let Some(ours) = load_ours(&server_toml) else {
        eprintln!("skip: the owner's world template is not configured");
        return;
    };

    let fixture: serde_json::Value =
        serde_json::from_str(FIXTURE).expect("the light fixture is valid JSON");
    let chunks = fixture["chunks"].as_array().expect("fixture chunks");

    let mut checked = 0_usize;
    let mut tolerated = 0_usize;
    for entry in chunks {
        let x = entry["x"].as_i64().expect("fixture x") as i32;
        let z = entry["z"].as_i64().expect("fixture z") as i32;
        let Some(light) = ours.get(&(x, z)) else {
            // A fixture chunk the template happens not to carry is fine: the
            // test needs eight common chunks, not the whole fixture.
            eprintln!("  ({x},{z}): not in the template, skipped");
            continue;
        };
        let want_sky = hex_bytes(entry["skyMask"].as_str().expect("skyMask"));
        let want_block = hex_bytes(entry["blockMask"].as_str().expect("blockMask"));
        let want_empty_sky = hex_bytes(entry["emptySkyMask"].as_str().expect("emptySkyMask"));
        let want_empty_block = hex_bytes(entry["emptyBlockMask"].as_str().expect("emptyBlockMask"));
        let want_sky_arrays = entry["skyArrays"].as_u64().expect("skyArrays") as usize;
        let want_block_arrays = entry["blockArrays"].as_u64().expect("blockArrays") as usize;

        assert_eq!(
            light.block_mask, want_block,
            "({x},{z}): block mask differs from the vanilla fixture"
        );
        assert_eq!(
            light.empty_block_mask, want_empty_block,
            "({x},{z}): empty block mask differs from the vanilla fixture"
        );
        assert_eq!(
            light.empty_sky_mask, want_empty_sky,
            "({x},{z}): empty sky mask differs from the vanilla fixture"
        );
        assert!(
            sky_mask_within_tolerance(&want_sky, &light.sky_mask),
            "({x},{z}): sky mask {:02x?} is not the vanilla {:02x?} plus at \
             most one top slot",
            light.sky_mask,
            want_sky
        );
        if light.sky_mask != want_sky {
            tolerated += 1;
            // The single allowed extra bit must carry the full-15 array the
            // boundary rule synthesizes.
            let ours_bits = bits(&light.sky_mask);
            let extra = *ours_bits.last().expect("a tolerated mask has bits");
            let array = array_for(&light.sky_arrays, &light.sky_mask, extra)
                .unwrap_or_else(|| panic!("({x},{z}): tolerated bit {extra} has no array"));
            assert!(
                array.iter().all(|byte| *byte == 0xFF),
                "({x},{z}): the tolerated top slot {extra} is not all 0xFF"
            );
        }
        assert_eq!(
            light.block_arrays.len(),
            want_block_arrays,
            "({x},{z}): block array count differs from the vanilla fixture"
        );
        assert!(
            light.sky_arrays.len() <= want_sky_arrays + 1,
            "({x},{z}): sky arrays {} exceed the vanilla {want_sky_arrays} + 1",
            light.sky_arrays.len()
        );
        checked += 1;
    }

    eprintln!(
        "light fixture: {checked} chunk(s) compared, {tolerated} at the documented \
         one-slot sky boundary"
    );
    assert!(
        checked >= 8,
        "only {checked} fixture chunks are in the template; the fixture needs at least 8"
    );
}
