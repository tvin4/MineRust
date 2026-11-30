//! The light block of the chunk payload.
//!
//! SOURCE: the light masks of the vanilla 26.3 recordings, derived in step
//! 28a by `parity/examples/light_masks.rs` over S22 (609 chunks), S26b
//! (1442) and S17 (1164):
//!
//! * the light engine covers the slots from the bottom of the dimension up
//!   to `highest non-air section + 2`; the step-28a trace table shows the
//!   top delivered section is `top solid + 2` in 92-99% of chunks, and
//!   `max(top solid in the 3x3 neighbourhood) + 2` in 1424/1442 (S26b) and
//!   1110/1164 (S17) chunks — the remaining ones are batch borders. The
//!   conversion gets the top from the caller: `TemplateWorld` passes the
//!   highest non-air slot of the loaded 3x3 neighbourhood, `Chunk::
//!   level_chunk` falls back to this chunk's own highest non-air section.
//!   Sections above it are left out of every mask;
//! * inside that range a sky section with any non-zero nibble carries an
//!   array (all-`0xFF` included), an all-zero sky section is marked in
//!   `empty_sky` and sends no array; the block layer works the same way;
//! * a section without stored `SkyLight` that is inside the range and has no
//!   non-air cell is sky 15 (the vanilla engine's full-15 boundary array,
//!   typically the single slot above the solid top); a section without
//!   stored `BlockLight` is block 0.
//!
//! The client keeps its default (sky 15 / block 0) for a section outside
//! every mask; the step-28a.3 client check measures that
//! (`tools/testclient` light command), it is not assumed here.
//!
//! The four masks index the light sections bottom-up with one padding
//! section below the world: a world section index `i` (0 = the section at
//! Y=-64) is bit `i + 1`. Step 29a.4 pinned this against the template NBT:
//! chunk (-5,-8) stores `SkyLight` at Y=3/Y=4 and the vanilla wire carries
//! bits 8/9, `BlockLight` at Y=-3,-2,0,1 = bits 2,3,5,6. The last template
//! section (Y=19, bit 24) is outside the three mask bytes and carries no
//! stored light in the template.
//!
//! This replaces the temporary §141 rule (every section got a synthesized
//! all-`0xFF` sky array), which made the chunk payload twice the vanilla
//! size; see `docs/MECHANICS.md` "28a".

use protocol::{LightData, LIGHT_ARRAY_BYTES};

use crate::chunk::{Chunk, Section};
use crate::wire::WireError;
use crate::wire_section::{Prepared, SLOT_COUNT};

/// Bytes of one mask: 24 template slots = 3 bytes.
const MASK_BYTES: usize = 3;

/// Slots above the highest non-air section that still carry the engine's
/// full-15 sky layer. In mask-bit terms the top is `top_solid + 2`; because a
/// world section `i` is bit `i + 1`, that is one section above the solid top.
const FULL_SKY_SLOTS: usize = 2;

/// Builds the light block of this ready-checked chunk from the prepared
/// section records (their `non_air` header gives the solid top).
pub(crate) fn light(
    chunk: &Chunk,
    sections: &[Prepared],
    top_solid: Option<usize>,
) -> Result<LightData, WireError> {
    let top = top_solid.map(engine_top);
    let mut masks = (
        vec![0_u8; MASK_BYTES],
        vec![0_u8; MASK_BYTES],
        vec![0_u8; MASK_BYTES],
        vec![0_u8; MASK_BYTES],
    );
    // The padding light section below the world (bit 0) is inside every
    // engine range that has a top at all and never stores light, so both
    // layers mark it empty. Step 29a.4 pinned this against the vanilla wire:
    // chunk (-5,-8) carries empty sky `0..=7` and empty block `0,1,4,7,8,9`
    // (both include bit 0), while a section `i` is bit `i + 1` above it.
    if top.is_some() {
        set_bit(&mut masks.2, 0);
        set_bit(&mut masks.3, 0);
    }
    let mut sky_arrays: Vec<(usize, Vec<u8>)> = Vec::with_capacity(SLOT_COUNT);
    let mut block_arrays: Vec<(usize, Vec<u8>)> = Vec::with_capacity(SLOT_COUNT);
    for (index, prepared) in sections.iter().enumerate() {
        let bit = index + 1;
        if bit >= MASK_BYTES * 8 {
            // The padding offset puts the last world section (Y=19, index 23)
            // at bit 24, outside the 24-bit masks. The template stores no
            // light there and the client default (sky 15) is correct above
            // the world; drop it rather than emit a 4-byte mask.
            continue;
        }
        let section = stored_at(chunk, prepared.y)?;
        let sky = stored(chunk, prepared.y, &section.sky_light, "SkyLight")?;
        place_sky(
            bit,
            top,
            prepared.record.non_air > 0,
            sky,
            &mut masks,
            &mut sky_arrays,
        );
        let block = stored(chunk, prepared.y, &section.block_light, "BlockLight")?;
        place_block(bit, top, block, &mut masks, &mut block_arrays);
    }
    Ok(LightData {
        sky_mask: trimmed(masks.0),
        block_mask: trimmed(masks.1),
        empty_sky_mask: trimmed(masks.2),
        empty_block_mask: trimmed(masks.3),
        sky_arrays: in_bit_order(sky_arrays),
        block_arrays: in_bit_order(block_arrays),
    })
}

/// Java `BitSet.toByteArray` keeps no trailing zero bytes, and the vanilla
/// wire sends exactly that: chunk (-5,-8) carries a 2-byte sky mask (bits
/// 8,9) and a 1-byte block mask (bits 2,3,5,6), not the fixed 3 the template
/// slots would allow. Step 29a.4 pinned this by comparing the raw mask
/// lengths, not only the set bits.
fn trimmed(mut mask: Vec<u8>) -> Vec<u8> {
    while mask.last() == Some(&0) {
        mask.pop();
    }
    mask
}

/// Highest slot the light engine covers: the highest non-air slot plus the
/// two full-sky slots, clamped to the last slot.
fn engine_top(top_solid: usize) -> usize {
    (top_solid + FULL_SKY_SLOTS).min(SLOT_COUNT - 1)
}

/// Places one section's sky entry according to the traced mask rule.
fn place_sky(
    bit: usize,
    top: Option<usize>,
    solid: bool,
    stored: Option<Vec<u8>>,
    masks: &mut (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>),
    arrays: &mut Vec<(usize, Vec<u8>)>,
) {
    let in_range = top.is_some_and(|top| bit <= top);
    match stored {
        Some(bytes) if bytes.iter().all(|byte| *byte == 0) => {
            if in_range && set_bit(&mut masks.2, bit) {}
        }
        Some(bytes) if bytes.iter().all(|byte| *byte == 0xFF) => {
            if in_range {
                set_bit(&mut masks.0, bit);
                arrays.push((bit, bytes));
            }
        }
        Some(bytes) => {
            set_bit(&mut masks.0, bit);
            arrays.push((bit, bytes));
        }
        None if in_range && !solid => {
            set_bit(&mut masks.0, bit);
            arrays.push((bit, vec![0xFF; LIGHT_ARRAY_BYTES]));
        }
        None => if in_range && set_bit(&mut masks.2, bit) {},
    }
}

/// Places one section's block-light entry: an array for any non-zero
/// nibble, `empty_block` inside the engine range, no mask above it.
fn place_block(
    bit: usize,
    top: Option<usize>,
    stored: Option<Vec<u8>>,
    masks: &mut (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>),
    arrays: &mut Vec<(usize, Vec<u8>)>,
) {
    let in_range = top.is_some_and(|top| bit <= top);
    match stored {
        Some(bytes) if bytes.iter().all(|byte| *byte == 0) => {
            if in_range && set_bit(&mut masks.3, bit) {}
        }
        Some(bytes) => {
            set_bit(&mut masks.1, bit);
            arrays.push((bit, bytes));
        }
        None => if in_range && set_bit(&mut masks.3, bit) {},
    }
}

/// The stored section at `y` (the prepared records and the stored list cover
/// the same slots; a missing one is a data error named by the caller's
/// preparation, never defaulted here).
fn stored_at(chunk: &Chunk, y: i8) -> Result<&Section, WireError> {
    chunk
        .sections
        .iter()
        .find(|section| section.y == y)
        .ok_or(WireError::MissingSection {
            x: chunk.x,
            z: chunk.z,
            y,
        })
}

/// One stored light array as wire bytes; `None` when the section stores no
/// array of that kind (the caller applies the traced mask rule to it).
fn stored(
    chunk: &Chunk,
    y: i8,
    bytes: &Option<Vec<i8>>,
    field: &'static str,
) -> Result<Option<Vec<u8>>, WireError> {
    let Some(bytes) = bytes else {
        return Ok(None);
    };
    if bytes.len() != LIGHT_ARRAY_BYTES {
        return Err(WireError::LightLength {
            x: chunk.x,
            z: chunk.z,
            y,
            field,
            bytes: bytes.len(),
        });
    }
    Ok(Some(bytes.iter().map(|byte| *byte as u8).collect()))
}

/// Sets one mask bit: byte `bit / 8`, branch `bit % 8` (Java BitSet order).
fn set_bit(mask: &mut [u8], bit: usize) -> bool {
    mask[bit / 8] |= 1_u8 << (bit % 8);
    true
}

/// Collects arrays in ascending bit order, which is the order the masks
/// list them.
fn in_bit_order(mut arrays: Vec<(usize, Vec<u8>)>) -> Vec<Vec<u8>> {
    arrays.sort_by_key(|(bit, _)| *bit);
    arrays.into_iter().map(|(_, bytes)| bytes).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire_fixture;
    use crate::wire_section;

    fn prepared(chunk: &Chunk) -> Vec<Prepared> {
        wire_section::prepare(chunk, &wire_fixture::TestRefs).expect("fixture prepares")
    }

    /// Frames the fixture with its own solid top, like `Chunk::level_chunk`.
    fn frame(chunk: &Chunk) -> LightData {
        let sections = prepared(chunk);
        let top = wire_section::highest_non_air(&sections);
        light(chunk, &sections, top).expect("fixture converts")
    }

    #[test]
    fn an_all_air_chunk_sends_no_light_masks() {
        let chunk = wire_fixture::chunk();
        let light = frame(&chunk);
        assert!(light.sky_mask.is_empty());
        assert!(light.empty_sky_mask.is_empty());
        assert!(light.block_mask.is_empty());
        assert!(light.empty_block_mask.is_empty());
        assert!(light.sky_arrays.is_empty());
        assert!(light.block_arrays.is_empty());
    }

    #[test]
    fn the_solid_top_gets_one_full_sky_slot_and_empty_sky_below() {
        let chunk = wire_fixture::packed_chunk();
        let light = frame(&chunk);
        // Bottom section is solid (two non-air cells): its own bit is 1
        // (one padding light section below the world), the full-15 section
        // above it is bit 2, and bit 0 (the padding section) is empty.
        assert_eq!(
            light.empty_sky_mask,
            vec![0x03],
            "padding + solid top are sky 0"
        );
        assert_eq!(light.sky_mask, vec![0x04], "one full-15 slot above");
        assert_eq!(light.sky_arrays.len(), 1, "one array per full-15 slot");
        assert!(light
            .sky_arrays
            .iter()
            .all(|array| array == &vec![0xFF; LIGHT_ARRAY_BYTES]));
        // Block light: empty inside the range (padding included), outside
        // every mask above it.
        assert_eq!(light.empty_block_mask, vec![0x07]);
        assert!(light.block_arrays.is_empty());
    }

    #[test]
    fn stored_arrays_win_over_the_synthesized_sky() {
        let mut chunk = wire_fixture::packed_chunk();
        chunk.sections[0].sky_light = Some(vec![0x42_i8; LIGHT_ARRAY_BYTES]);
        chunk.sections[0].block_light = Some(vec![0x11_i8; LIGHT_ARRAY_BYTES]);
        let light = frame(&chunk);
        assert_eq!(light.sky_mask, vec![0x06], "stored + one full slot");
        assert_eq!(light.sky_arrays[0], vec![0x42_u8; LIGHT_ARRAY_BYTES]);
        assert_eq!(light.block_mask, vec![0x02]);
        assert_eq!(light.block_arrays, vec![vec![0x11_u8; LIGHT_ARRAY_BYTES]]);
    }

    #[test]
    fn a_zero_stored_array_becomes_empty_sky_not_an_array() {
        let mut chunk = wire_fixture::packed_chunk();
        chunk.sections[0].sky_light = Some(vec![0_i8; LIGHT_ARRAY_BYTES]);
        let light = frame(&chunk);
        assert_eq!(light.sky_mask, vec![0x04], "only the full-15 slot");
        assert_eq!(light.empty_sky_mask, vec![0x03], "padding + zero slot");
        assert_eq!(light.sky_arrays.len(), 1);
    }

    #[test]
    fn a_mixed_array_above_the_engine_top_is_still_sent() {
        let mut chunk = wire_fixture::chunk();
        chunk.sections[10].sky_light = Some(vec![0x01_i8; LIGHT_ARRAY_BYTES]);
        let light = frame(&chunk);
        assert_eq!(light.sky_mask, vec![0x00, 0x08], "bit 11 stays");
        assert_eq!(light.sky_arrays.len(), 1, "real light is never dropped");
    }

    #[test]
    fn a_stored_full_array_is_real_light_and_stays() {
        let mut chunk = wire_fixture::packed_chunk();
        chunk.sections[0].sky_light = Some(vec![-1_i8; LIGHT_ARRAY_BYTES]);
        chunk.sections[0].block_light = Some(vec![-1_i8; LIGHT_ARRAY_BYTES]);
        let light = frame(&chunk);
        // The solid slot carries the stored full-15 sky and full-15 block
        // arrays: real light is never replaced by a synthesized value.
        assert_eq!(light.sky_mask, vec![0x06]);
        assert_eq!(light.block_mask, vec![0x02]);
        assert_eq!(light.sky_arrays[0], vec![0xFF_u8; LIGHT_ARRAY_BYTES]);
        assert_eq!(light.block_arrays[0], vec![0xFF_u8; LIGHT_ARRAY_BYTES]);
    }

    #[test]
    fn a_stored_array_of_the_wrong_length_is_named() {
        let mut chunk = wire_fixture::chunk();
        chunk.sections[0].sky_light = Some(vec![0; 10]);
        let sections = prepared(&chunk);
        let error = light(&chunk, &sections, Some(0)).expect_err("10 bytes instead of 2048");
        assert!(
            matches!(
                error,
                WireError::LightLength {
                    y: -4,
                    field: "SkyLight",
                    bytes: 10,
                    ..
                }
            ),
            "{error}"
        );
    }
}
