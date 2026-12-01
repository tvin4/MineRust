//! Heightmap recalculation for an edited chunk (Шаг 34c.3).
//!
//! `level_chunk_with_light` carries three heightmaps: `WORLD_SURFACE` (the
//! highest non-air block), `MOTION_BLOCKING` (the highest block that blocks
//! motion or holds a fluid) and `MOTION_BLOCKING_NO_LEAVES` (the same without
//! leaves). Each stores one 9-bit cell per column, LSB-first, seven cells to a
//! `long`, indexed `x + 16*z`; the value is `top_y + 1 - min_y` — `265` for a
//! block at `y=200` (`docs/MECHANICS.md`, Шаг 34a).
//!
//! The wire template already carries the maps of the loaded world. A block
//! edit changes exactly one column, so [`recompute_column`] rewrites that
//! column's three cells in place on the payload the store already cloned; a
//! replayed saved diff at startup touches the columns its cells name
//! ([`recompute_cells`]), so a restart sends the same maps a live edit would.

use std::collections::BTreeSet;

use data::{BlockStates, CollisionShapes};
use protocol::{LevelChunkWithLight, BLOCK_CELLS};

use crate::store::{cell_index, container_state, MIN_SECTION_Y};

/// The `WORLD_SURFACE` heightmap id the recorded payloads carry.
const WORLD_SURFACE: i32 = 1;
/// The `MOTION_BLOCKING` heightmap id.
const MOTION_BLOCKING: i32 = 4;
/// The `MOTION_BLOCKING_NO_LEAVES` heightmap id.
const MOTION_BLOCKING_NO_LEAVES: i32 = 5;

/// The dimension minimum the stored value is offset by (`top_y + 1 - min_y`).
const MIN_Y: i32 = -64;
/// Bits one heightmap cell holds.
const BITS: usize = 9;
/// Cells one `long` holds.
const PER_LONG: usize = 64 / BITS;
/// The 9-bit cell mask.
const CELL_MASK: u64 = (1 << BITS) - 1;

/// Recomputes every heightmap cell of one chunk.
pub fn recompute(
    chunk: &mut LevelChunkWithLight,
    blocks: &BlockStates,
    collisions: &CollisionShapes,
) {
    for local_z in 0..16 {
        for local_x in 0..16 {
            recompute_column(chunk, blocks, collisions, local_x, local_z);
        }
    }
}

/// Recomputes the heightmap columns named by `cells`, where `cells` uses the
/// payload cell index (`slot * BLOCK_CELLS + local`).
///
/// The startup path replays a saved diff cell by cell; recomputing only the
/// columns those cells sit in keeps a restart proportional to the diff.
pub fn recompute_cells(
    chunk: &mut LevelChunkWithLight,
    blocks: &BlockStates,
    collisions: &CollisionShapes,
    cells: impl IntoIterator<Item = usize>,
) {
    let mut columns = BTreeSet::new();
    for cell in cells {
        let local = cell % BLOCK_CELLS;
        let local_x = (local & 15) as i32;
        let local_z = ((local >> 4) & 15) as i32;
        columns.insert((local_x, local_z));
    }
    for (local_x, local_z) in columns {
        recompute_column(chunk, blocks, collisions, local_x, local_z);
    }
}

/// Recomputes the three heightmap cells of the column `(local_x, local_z)`.
///
/// `chunk` must already carry the new block state. A map the payload does not
/// list is left untouched: the wire template always lists all three, and a
/// payload without heightmaps is a different defect.
pub fn recompute_column(
    chunk: &mut LevelChunkWithLight,
    blocks: &BlockStates,
    collisions: &CollisionShapes,
    local_x: i32,
    local_z: i32,
) {
    let (world, motion, motion_no_leaves) =
        column_tops(chunk, blocks, collisions, local_x, local_z);
    let cell = (local_x + 16 * local_z) as usize;
    for record in &mut chunk.heightmaps {
        let value = match record.id {
            WORLD_SURFACE => world,
            MOTION_BLOCKING => motion,
            MOTION_BLOCKING_NO_LEAVES => motion_no_leaves,
            _ => continue,
        };
        set_cell(&mut record.words, cell, value);
    }
}

/// The three column tops, as stored heightmap values.
fn column_tops(
    chunk: &LevelChunkWithLight,
    blocks: &BlockStates,
    collisions: &CollisionShapes,
    local_x: i32,
    local_z: i32,
) -> (u16, u16, u16) {
    let mut world = 0_u16;
    let mut motion = 0_u16;
    let mut motion_no_leaves = 0_u16;
    for (slot, section) in chunk.sections.iter().enumerate() {
        let base = (MIN_SECTION_Y + slot as i32) * 16;
        for local_y in 0..16_i32 {
            let y = base + local_y;
            let cell = cell_index(local_x, y, local_z);
            let Some(state) = container_state(&section.blocks, cell) else {
                continue;
            };
            let value = height_of(y);
            if !blocks.is_air(state) {
                world = world.max(value);
            }
            if blocks_motion(blocks, collisions, state) {
                motion = motion.max(value);
                if !is_leaves(blocks, state) {
                    motion_no_leaves = motion_no_leaves.max(value);
                }
            }
        }
    }
    (world, motion, motion_no_leaves)
}

/// The stored value of a top block at `y`: `y + 1 - min_y`.
fn height_of(y: i32) -> u16 {
    u16::try_from(y + 1 - MIN_Y).unwrap_or(0)
}

/// Whether a state counts toward `MOTION_BLOCKING`: a non-empty collision
/// shape or a fluid.
///
/// SOURCE: vanilla `Heightmap.Types.MOTION_BLOCKING` is
/// `blocksMotion() || !getFluidState().isEmpty()`; the collision report omits
/// states with an empty shape, so a missing bottom means "does not block
/// motion". The fluid rule is the same `is_fluid` the section header uses.
fn blocks_motion(blocks: &BlockStates, collisions: &CollisionShapes, state: i32) -> bool {
    collisions.bottom(state).is_some() || blocks.is_fluid(state)
}

/// Whether a state is a leaves block, the one name `MOTION_BLOCKING_NO_LEAVES`
/// drops.
fn is_leaves(blocks: &BlockStates, state: i32) -> bool {
    blocks
        .block_name(state)
        .is_some_and(|name| name.ends_with("_leaves"))
}

/// Writes `value` into the 9-bit heightmap cell `cell`.
///
/// The word index is `cell / 7` and the shift `(cell % 7) * 9` (LSB-first);
/// a record shorter than the density implies is left untouched.
fn set_cell(words: &mut [i64], cell: usize, value: u16) {
    let word = cell / PER_LONG;
    let shift = (cell % PER_LONG) * BITS;
    let Some(slot) = words.get_mut(word) else {
        return;
    };
    let mask = CELL_MASK << shift;
    let bits = (*slot as u64 & !mask) | ((u64::from(value) & CELL_MASK) << shift);
    *slot = bits as i64;
}

#[cfg(test)]
mod tests {
    use protocol::{ChunkSection, HeightmapRecord, LightData, PaletteContainer};

    use super::*;

    const AIR: i32 = 0;
    const STONE: i32 = 1;
    const WATER: i32 = 2;
    const LEAVES: i32 = 3;

    fn blocks() -> BlockStates {
        let report = r#"{
            "minecraft:air": {"states": [{"id": 0, "default": true}]},
            "minecraft:stone": {"states": [{"id": 1, "default": true}]},
            "minecraft:water": {"states": [
                {"id": 2, "default": true, "properties": {"level": "0"}}
            ]},
            "minecraft:oak_leaves": {"states": [{"id": 3, "default": true}]}
        }"#;
        BlockStates::parse(report, "test".to_owned()).expect("valid block report")
    }

    fn collisions() -> CollisionShapes {
        // Stone and leaves carry a full-cell shape; air and water have none.
        let report = r#"{"shapes": {"1": 0.0, "3": 0.0}}"#;
        CollisionShapes::parse(report, "test".to_owned()).expect("valid collision report")
    }

    /// A chunk with all 24 slots, air everywhere and the three maps in the
    /// recorded order (4, 5, 1), each the full 37 longs.
    fn chunk() -> LevelChunkWithLight {
        LevelChunkWithLight {
            chunk_x: 0,
            chunk_z: 0,
            heightmaps: vec![
                HeightmapRecord {
                    id: 4,
                    words: vec![0; 37],
                },
                HeightmapRecord {
                    id: 5,
                    words: vec![0; 37],
                },
                HeightmapRecord {
                    id: 1,
                    words: vec![0; 37],
                },
            ],
            sections: (0..24).map(|_| section(&[])).collect(),
            block_entities: Vec::new(),
            light: LightData {
                sky_mask: Vec::new(),
                block_mask: Vec::new(),
                empty_sky_mask: Vec::new(),
                empty_block_mask: Vec::new(),
                sky_arrays: Vec::new(),
                block_arrays: Vec::new(),
            },
        }
    }

    /// One air section with `entries` (`local_x, local_y, local_z, state`) set.
    fn section(entries: &[(i32, i32, i32, i32)]) -> ChunkSection {
        let mut cells = vec![0_usize; BLOCK_CELLS];
        let mut palette = vec![AIR];
        for &(x, y, z, state) in entries {
            let index = match palette.iter().position(|&known| known == state) {
                Some(index) => index,
                None => {
                    palette.push(state);
                    palette.len() - 1
                }
            };
            let cell = cell_index(x, y, z);
            cells[cell] = index;
        }
        ChunkSection {
            non_air: 0,
            fluid: 0,
            blocks: PaletteContainer::Packed {
                bits: 4,
                palette,
                data: pack4(&cells),
            },
            biomes: PaletteContainer::Single(1),
        }
    }

    /// Packs 4-bit cells into big-endian words, the wire order.
    fn pack4(cells: &[usize]) -> Vec<u8> {
        let per_word = 16;
        let mut words = vec![0_u64; cells.len().div_ceil(per_word)];
        for (index, &value) in cells.iter().enumerate() {
            words[index / per_word] |= (value as u64) << ((index % per_word) * 4);
        }
        words.iter().flat_map(|word| word.to_be_bytes()).collect()
    }

    /// The stored cell of one map by id.
    fn cell(chunk: &LevelChunkWithLight, id: i32, local_x: i32, local_z: i32) -> u16 {
        let record = chunk
            .heightmaps
            .iter()
            .find(|record| record.id == id)
            .expect("the map is present");
        let index = (local_x + 16 * local_z) as usize;
        let word = record.words[index / PER_LONG] as u64;
        ((word >> ((index % PER_LONG) * BITS)) & CELL_MASK) as u16
    }

    fn set_slot(chunk: &mut LevelChunkWithLight, entries: &[(i32, i32, i32, i32)]) {
        let slot = (200 >> 4) + 4;
        chunk.sections[slot as usize] = section(entries);
    }

    #[test]
    fn the_platform_roof_and_water_match_the_vanilla_values() {
        let (blocks, collisions) = (blocks(), collisions());
        let mut chunk = chunk();

        // The flat stone platform at y=200: cell value 200 + 65.
        set_slot(&mut chunk, &[(8, 200, 8, STONE)]);
        recompute_column(&mut chunk, &blocks, &collisions, 8, 8);
        assert_eq!(cell(&chunk, WORLD_SURFACE, 8, 8), 265);
        assert_eq!(cell(&chunk, MOTION_BLOCKING, 8, 8), 265);
        assert_eq!(cell(&chunk, MOTION_BLOCKING_NO_LEAVES, 8, 8), 265);

        // The roof at y=202: 267.
        set_slot(&mut chunk, &[(8, 200, 8, STONE), (8, 202, 8, STONE)]);
        recompute_column(&mut chunk, &blocks, &collisions, 8, 8);
        assert_eq!(cell(&chunk, WORLD_SURFACE, 8, 8), 267);
        assert_eq!(cell(&chunk, MOTION_BLOCKING, 8, 8), 267);

        // The top water block at y=204: 269 in all three maps (water is not
        // air and carries a fluid, so both surface maps count it).
        set_slot(
            &mut chunk,
            &[
                (8, 200, 8, STONE),
                (8, 201, 8, WATER),
                (8, 202, 8, WATER),
                (8, 203, 8, WATER),
                (8, 204, 8, WATER),
            ],
        );
        recompute_column(&mut chunk, &blocks, &collisions, 8, 8);
        assert_eq!(cell(&chunk, WORLD_SURFACE, 8, 8), 269);
        assert_eq!(cell(&chunk, MOTION_BLOCKING, 8, 8), 269);
        assert_eq!(cell(&chunk, MOTION_BLOCKING_NO_LEAVES, 8, 8), 269);
    }

    #[test]
    fn leaves_count_for_motion_but_not_for_motion_without_leaves() {
        let (blocks, collisions) = (blocks(), collisions());
        let mut chunk = chunk();
        set_slot(&mut chunk, &[(8, 200, 8, STONE), (8, 202, 8, LEAVES)]);
        recompute_column(&mut chunk, &blocks, &collisions, 8, 8);
        assert_eq!(cell(&chunk, WORLD_SURFACE, 8, 8), 267);
        assert_eq!(cell(&chunk, MOTION_BLOCKING, 8, 8), 267);
        assert_eq!(
            cell(&chunk, MOTION_BLOCKING_NO_LEAVES, 8, 8),
            265,
            "the leaves are skipped, the platform below stays"
        );
    }

    #[test]
    fn only_the_edited_column_changes() {
        let (blocks, collisions) = (blocks(), collisions());
        let mut chunk = chunk();
        set_slot(
            &mut chunk,
            &[(8, 200, 8, STONE), (0, 200, 0, STONE), (15, 200, 15, STONE)],
        );
        recompute_column(&mut chunk, &blocks, &collisions, 8, 8);
        assert_eq!(cell(&chunk, WORLD_SURFACE, 8, 8), 265);
        assert_eq!(
            cell(&chunk, WORLD_SURFACE, 9, 8),
            0,
            "a neighbour column is untouched"
        );
        recompute_column(&mut chunk, &blocks, &collisions, 0, 0);
        recompute_column(&mut chunk, &blocks, &collisions, 15, 15);
        assert_eq!(cell(&chunk, WORLD_SURFACE, 0, 0), 265, "cell 0");
        assert_eq!(cell(&chunk, WORLD_SURFACE, 15, 15), 265, "cell 255");
    }

    #[test]
    fn an_empty_column_is_zero() {
        let (blocks, collisions) = (blocks(), collisions());
        let mut chunk = chunk();
        set_slot(&mut chunk, &[(8, 200, 8, STONE)]);
        recompute_column(&mut chunk, &blocks, &collisions, 8, 8);
        recompute_column(&mut chunk, &blocks, &collisions, 9, 9);
        assert_eq!(cell(&chunk, WORLD_SURFACE, 9, 9), 0);
        assert_eq!(cell(&chunk, MOTION_BLOCKING, 9, 9), 0);
    }

    #[test]
    fn recompute_cells_rebuilds_the_named_columns() {
        let (blocks, collisions) = (blocks(), collisions());
        let mut chunk = chunk();
        set_slot(&mut chunk, &[(8, 200, 8, STONE), (2, 200, 3, STONE)]);
        let slot = ((200 >> 4) + 4) as usize;
        let first = slot * BLOCK_CELLS + cell_index(8, 200, 8);
        let second = slot * BLOCK_CELLS + cell_index(2, 200, 3);
        recompute_cells(&mut chunk, &blocks, &collisions, [first, second]);
        assert_eq!(cell(&chunk, WORLD_SURFACE, 8, 8), 265);
        assert_eq!(cell(&chunk, WORLD_SURFACE, 2, 3), 265);
        assert_eq!(cell(&chunk, WORLD_SURFACE, 0, 0), 0);
    }
}
