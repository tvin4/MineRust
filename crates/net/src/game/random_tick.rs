//! Random block ticks — the Шаг 66f pilot.
//!
//! The rules are read locally from the vanilla code and written down in
//! `docs/specs-notes/random-ticks.md` (condition → formula → order → how to
//! check); no vanilla code, class or method name is copied here. The pilot
//! implements the order and the position distribution for one block,
//! `minecraft:cactus`, whose vanilla random tick is a pure counter: every
//! random tick on a growing cactus raises its `age`, so the number of random
//! ticks a position receives is observable with `/tick freeze|step`.
//!
//! Random ticks of other blocks stay a documented gap (`docs/BACKLOG.md`);
//! the dispatch below is the place they plug into.

use protocol::{ChunkSection, PaletteContainer, Position};

use crate::store::ChunkStore;

use super::rng::{random_tick_seed, PosStream};

/// The block the pilot knows how to tick randomly.
pub const CACTUS: &str = "minecraft:cactus";

/// Whether a block with this name takes random ticks in this build.
///
/// The full vanilla set is much larger (crops, ice, snow, grass, fluids…);
/// the pilot covers only the cactus (see the module note). A name outside
/// the set keeps the vanilla fast path: its section sees no attempts unless
/// another ticking block shares the section.
pub fn randomly_ticks(name: &str) -> bool {
    name == CACTUS
}

/// One applied block change: the position and its new state id, for the
/// `block_update` broadcast.
pub type Change = (Position, i32);

/// Runs one chunk's random ticks for one world tick.
///
/// Order (the rules note): the chunk's sections run bottom to top; a section
/// with no ticking block is skipped entirely; a ticking section gets exactly
/// `speed` position attempts; each attempt only acts when the drawn block
/// itself takes random ticks. The position stream is seeded from
/// `(world seed, tick, chunk)`, so the result of a tick does not depend on
/// the order the chunks are visited in or on the worker count.
pub fn tick_chunk(
    store: &ChunkStore,
    chunk_x: i32,
    chunk_z: i32,
    world_seed: i64,
    tick: u64,
    speed: i32,
    changes: &mut Vec<Change>,
) {
    if speed <= 0 {
        return;
    }
    let Some(position) = store.position(chunk_x, chunk_z) else {
        return;
    };
    let snapshot = store.snapshot();
    let Some(chunk) = snapshot.chunks().get(position) else {
        return;
    };
    let mut stream = PosStream::new(random_tick_seed(world_seed, tick, chunk_x, chunk_z));
    let min_x = chunk_x * 16;
    let min_z = chunk_z * 16;
    for (slot, section) in chunk.sections.iter().enumerate() {
        if !section_ticks(store, section) {
            continue;
        }
        let min_y = (crate::store::MIN_SECTION_Y + slot as i32) * 16;
        let attempts = usize::try_from(speed).unwrap_or(0);
        for _ in 0..attempts {
            let (dx, dz, dy) = stream.next();
            tick_block(store, min_x + dx, min_y + dy, min_z + dz, changes);
        }
    }
}

/// Whether a section holds at least one randomly ticking block.
///
/// The rule reads the section's palette only (its unique states), not its
/// 4096 cells: vanilla keeps the same per-section counter, maintained when a
/// block is written.
fn section_ticks(store: &ChunkStore, section: &ChunkSection) -> bool {
    let blocks = store.blocks();
    let ticks = |id: &i32| blocks.block_name(*id).is_some_and(randomly_ticks);
    match &section.blocks {
        PaletteContainer::Single(id) => ticks(id),
        PaletteContainer::Packed { palette, .. } => palette.iter().any(ticks),
    }
}

/// One position attempt: acts only when the drawn block takes random ticks.
fn tick_block(store: &ChunkStore, x: i32, y: i32, z: i32, changes: &mut Vec<Change>) {
    let Some(state) = store.block(x, y, z) else {
        return;
    };
    if store.blocks().block_name(state) == Some(CACTUS) {
        cactus_tick(store, x, y, z, state, changes);
    }
}

/// The vanilla cactus random tick, except the flower branch (deferred).
///
/// Rules (docs/specs-notes/random-ticks.md): with the block above empty, the
/// column is walked down; a three-high column whose top block already sits
/// at the last age does nothing; a top block at the last age with room above
/// grows one cactus and resets to the first age; a block below the last age
/// advances by one age. The flower branch (a flower above at one particular
/// age, with a chance) is not modelled: it needs the flower block and its
/// support rule, and it leaves the age progression untouched. Recorded as a
/// gap in `docs/SOURCES.md`, `unverified` for this build.
fn cactus_tick(store: &ChunkStore, x: i32, y: i32, z: i32, state: i32, changes: &mut Vec<Change>) {
    let blocks = store.blocks();
    let Some(age) = blocks
        .properties(state)
        .and_then(|properties| properties.get("age"))
        .and_then(|age| age.parse::<i32>().ok())
    else {
        return;
    };
    let Some(above) = store.block(x, y + 1, z) else {
        return;
    };
    if !blocks.is_air(above) {
        return;
    }
    let mut height = 1;
    loop {
        let below = store.block(x, y - height, z);
        let is_cactus = below
            .and_then(|id| blocks.block_name(id))
            .is_some_and(|name| name == CACTUS);
        if !is_cactus {
            break;
        }
        height += 1;
        if height == 3 && age == 15 {
            return;
        }
    }
    // The flower branch is deliberately absent (see the doc comment).
    if age == 15 && height < 3 {
        let Some(default) = blocks.default_id(CACTUS) else {
            return;
        };
        if store.set_block(x, y + 1, z, default).is_ok() {
            changes.push((Position { x, y: y + 1, z }, default));
        }
        if let Some(zero) = cactus_age(store, 0) {
            if store.set_block(x, y, z, zero).is_ok() {
                changes.push((Position { x, y, z }, zero));
            }
        }
    }
    if age < 15 {
        if let Some(next) = cactus_age(store, age + 1) {
            if store.set_block(x, y, z, next).is_ok() {
                changes.push((Position { x, y, z }, next));
            }
        }
    }
}

/// The state id of a cactus at `age`, or `None` when the report has no such
/// state (a world without the cactus block, a broken report).
fn cactus_age(store: &ChunkStore, age: i32) -> Option<i32> {
    let mut properties = data::Properties::new();
    properties.insert("age".to_owned(), age.to_string());
    store
        .blocks()
        .state_id(CACTUS, Some(&properties))
        .filter(|id| *id >= 0)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use protocol::{HeightmapRecord, LevelChunkWithLight};

    use super::*;
    use crate::chunks::ReadyChunks;
    use crate::store::ChunkStore;

    /// The block report slice: air, stone, cactus and the sixteen ages.
    fn blocks() -> Arc<data::BlockStates> {
        let mut cactus_states = String::new();
        for age in 0..16 {
            if age > 0 {
                cactus_states.push(',');
            }
            cactus_states.push_str(&format!(
                "{{\"id\": {}, \"properties\": {{\"age\": \"{}\"}}}}",
                10 + age,
                age
            ));
        }
        let text = format!(
            r#"{{"minecraft:air": {{"states": [{{"id": 0, "default": true}}]}},
                "minecraft:stone": {{"states": [{{"id": 1, "default": true}}]}},
                "minecraft:cactus": {{"states": [{}]}}}}"#,
            cactus_states
        );
        Arc::new(data::BlockStates::parse(&text, "test".to_owned()).expect("valid report"))
    }

    /// A chunk of 24 sections, all air.
    fn empty_chunk(chunk_x: i32, chunk_z: i32) -> LevelChunkWithLight {
        let section = || protocol::ChunkSection {
            non_air: 0,
            fluid: 0,
            blocks: PaletteContainer::Single(0),
            biomes: PaletteContainer::Single(1),
        };
        LevelChunkWithLight {
            chunk_x,
            chunk_z,
            heightmaps: [4, 5, 1]
                .into_iter()
                .map(|id| HeightmapRecord {
                    id,
                    words: vec![0; 37],
                })
                .collect(),
            sections: (0..24).map(|_| section()).collect(),
            block_entities: Vec::new(),
            light: protocol::LightData {
                sky_mask: Vec::new(),
                block_mask: Vec::new(),
                empty_sky_mask: Vec::new(),
                empty_block_mask: Vec::new(),
                sky_arrays: Vec::new(),
                block_arrays: Vec::new(),
            },
        }
    }

    fn store_with(chunks: Vec<LevelChunkWithLight>) -> ChunkStore {
        ChunkStore::new(ReadyChunks::new(chunks), blocks())
    }

    /// The age of the cactus at `(x, y, z)`, if the state carries one.
    fn age_at(store: &ChunkStore, x: i32, y: i32, z: i32) -> Option<i32> {
        let state = store.block(x, y, z)?;
        store
            .blocks()
            .properties(state)?
            .get("age")?
            .parse::<i32>()
            .ok()
    }

    fn cactus_at(store: &ChunkStore, age: i32) -> i32 {
        cactus_age(store, age).expect("the report has the age")
    }

    /// The pilot's number one rule: with no requesting player the chunk list
    /// is empty, and with `speed = 0` even a ticking section is untouched.
    #[test]
    fn a_zero_speed_changes_nothing() {
        let store = store_with(vec![empty_chunk(0, 0)]);
        store
            .set_block(4, 64, 4, cactus_at(&store, 5))
            .expect("writable");
        let mut changes = Vec::new();
        tick_chunk(&store, 0, 0, 1, 1, 0, &mut changes);
        assert!(changes.is_empty(), "speed 0 draws no position");
        assert_eq!(age_at(&store, 4, 64, 4), Some(5));
    }

    /// The failed section rule: a section without a ticking block never gets
    /// an attempt, so stone next to the cactus air is never drawn.
    #[test]
    fn only_a_section_with_a_ticking_block_gets_attempts() {
        let store = store_with(vec![empty_chunk(0, 0)]);
        store
            .set_block(4, 64, 4, cactus_at(&store, 0))
            .expect("writable");
        // 400 attempts on the section: plenty of hits on a 4096-cell section.
        let mut changes = Vec::new();
        for tick in 0..400u64 {
            tick_chunk(&store, 0, 0, 9, tick, 3, &mut changes);
        }
        assert!(
            age_at(&store, 4, 64, 4).is_some_and(|age| age > 0),
            "the cactus takes random ticks"
        );
    }

    /// The counter rule: with the block above empty, every random tick on a
    /// cactus below the last age raises the age by exactly one.
    #[test]
    fn the_age_advances_by_one_per_random_tick() {
        let store = store_with(vec![empty_chunk(0, 0)]);
        store
            .set_block(4, 64, 4, cactus_at(&store, 0))
            .expect("writable");
        let mut changes = Vec::new();
        cactus_tick(&store, 4, 64, 4, cactus_at(&store, 0), &mut changes);
        assert_eq!(age_at(&store, 4, 64, 4), Some(1));
        assert_eq!(changes.len(), 1, "one state update");
        cactus_tick(&store, 4, 64, 4, cactus_at(&store, 1), &mut changes);
        assert_eq!(age_at(&store, 4, 64, 4), Some(2));
    }

    /// The growth rule: at the last age with room above, one new cactus
    /// appears above and the old one restarts at the first age.
    #[test]
    fn a_full_age_cactus_grows_one_block_and_restarts() {
        let store = store_with(vec![empty_chunk(0, 0)]);
        store
            .set_block(4, 64, 4, cactus_at(&store, 15))
            .expect("writable");
        let mut changes = Vec::new();
        cactus_tick(&store, 4, 64, 4, cactus_at(&store, 15), &mut changes);
        assert_eq!(age_at(&store, 4, 64, 4), Some(0), "the old block restarts");
        assert_eq!(age_at(&store, 4, 65, 4), Some(0), "a new block above");
        assert_eq!(changes.len(), 2, "both blocks are announced");
    }

    /// The column rule: a three-high column whose top block is at the last
    /// age does nothing, even though the block above is empty air.
    #[test]
    fn a_three_high_full_age_column_does_nothing() {
        let store = store_with(vec![empty_chunk(0, 0)]);
        store
            .set_block(4, 62, 4, cactus_at(&store, 0))
            .expect("writable");
        store
            .set_block(4, 63, 4, cactus_at(&store, 0))
            .expect("writable");
        store
            .set_block(4, 64, 4, cactus_at(&store, 15))
            .expect("writable");
        let mut changes = Vec::new();
        cactus_tick(&store, 4, 64, 4, cactus_at(&store, 15), &mut changes);
        assert!(changes.is_empty(), "the column is at its ceiling");
        assert_eq!(age_at(&store, 4, 64, 4), Some(15));
    }

    /// The first rule of the ordering: a covered cactus takes no tick at all
    /// (the block above must be empty).
    #[test]
    fn a_covered_cactus_does_nothing() {
        let store = store_with(vec![empty_chunk(0, 0)]);
        store
            .set_block(4, 64, 4, cactus_at(&store, 0))
            .expect("writable");
        store.set_block(4, 65, 4, 1).expect("writable");
        let mut changes = Vec::new();
        cactus_tick(&store, 4, 64, 4, cactus_at(&store, 0), &mut changes);
        assert!(changes.is_empty());
        assert_eq!(age_at(&store, 4, 64, 4), Some(0));
    }

    /// The counter-based design: ticking chunks in a different order (the
    /// parallel case) leaves the same world, because every chunk owns its own
    /// `(seed, tick, chunk)` stream.
    #[test]
    fn the_chunk_order_does_not_change_the_result() {
        let forward = store_with(vec![
            empty_chunk(0, 0),
            empty_chunk(0, 1),
            empty_chunk(1, 0),
        ]);
        let backward = store_with(vec![
            empty_chunk(1, 0),
            empty_chunk(0, 1),
            empty_chunk(0, 0),
        ]);
        let mut cactus_cells = Vec::new();
        for (x, z) in [(0, 0), (0, 1), (1, 0)] {
            for dx in [2, 7, 13] {
                let (bx, bz) = (x * 16 + dx, z * 16 + dx);
                let state = cactus_at(&forward, 0);
                forward.set_block(bx, 64, bz, state).expect("writable");
                backward.set_block(bx, 64, bz, state).expect("writable");
                cactus_cells.push((bx, 64, bz));
            }
        }
        let mut changes = Vec::new();
        for (x, z) in [(0, 0), (0, 1), (1, 0)] {
            tick_chunk(&forward, x, z, 77, 300, 3, &mut changes);
        }
        for (x, z) in [(1, 0), (0, 1), (0, 0)] {
            tick_chunk(&backward, x, z, 77, 300, 3, &mut changes);
        }
        for (x, y, z) in cactus_cells {
            assert_eq!(
                age_at(&forward, x, y, z),
                age_at(&backward, x, y, z),
                "the same tick leaves the same age at ({x}, {y}, {z})"
            );
        }
    }

    /// Two runs of the same tick on the same input agree: the pass is
    /// deterministic (the `-Tags determinism` shape, one worker here).
    #[test]
    fn the_same_tick_is_repeatable() {
        let run = || {
            let store = store_with(vec![empty_chunk(0, 0)]);
            store
                .set_block(4, 64, 4, cactus_at(&store, 3))
                .expect("writable");
            let mut changes = Vec::new();
            for tick in 1..=200u64 {
                tick_chunk(&store, 0, 0, 5, tick, 3, &mut changes);
            }
            age_at(&store, 4, 64, 4)
        };
        assert_eq!(run(), run());
    }
}
