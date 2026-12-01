//! Stage-1 block-light recalculation (Шаг 32c).
//!
//! The 32b experiment (`docs/MECHANICS.md`) proved the client recalculates
//! block light itself on `block_update`, but a client that loads the chunk
//! later trusts the light arrays of `level_chunk_with_light`. The server
//! therefore has to keep those arrays right for late joiners and for a
//! restart; it does **not** send `light_update` (32c.3 is deferred).
//!
//! The rules come from `reports/lightprops.json` (see [`data::LightProps`]):
//! light enters a cell only when the state is `permeable`, loses
//! `1 + dampening` per step and starts at the state's `emission`. The
//! propagation is the classic two-queue removal/addition walk:
//!
//! * removal clears every cell that was lit through the edited cell and
//!   collects the brighter border as re-light seeds (a cleared source is
//!   re-seeded at its own emission);
//! * addition grows light back from the new emission, the collected border
//!   and (when nothing was removed) the lit neighbours of the opened cell.
//!
//! **Stage-1 boundary:** the walk never leaves the chunk. Sky light
//! (stage 2) and cross-chunk propagation (stage 3) are deliberately out of
//! scope; a cell whose light comes from a neighbouring chunk is not restored
//! by this module. Both boundaries are marked in `docs/LIGHT-M5-PLAN.md`.
//!
//! SOURCE: the per-state numbers are `reports/lightprops.json` (30a.4); the
//! 1/2/4/8 falloff 14/13/11/7 and the opaque-neighbour result 0/11/9/5 are
//! the live vanilla S27a readings of step 32b, not memory.

use std::collections::VecDeque;

use data::LightProps;
use protocol::{LevelChunkWithLight, LightData, LIGHT_ARRAY_BYTES};

use crate::store::{cell_index, container_state, section_index};

/// One cell of the chunk in local coordinates: x and z inside the section
/// (0..=15), `y` the absolute chunk-local height (0..=sections·16), `level`
/// the light that cell carries through the walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pos {
    x: u8,
    y: u16,
    z: u8,
    level: u8,
}

impl Pos {
    fn new(x: u8, y: u16, z: u8, level: u8) -> Self {
        Self { x, y, z, level }
    }
}

/// What one [`LightJob::run`] step did: cells taken off the queues and cells
/// whose nibble actually changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LightRun {
    /// Queue entries processed (the budget unit).
    pub cells: usize,
    /// Cells whose block-light nibble changed.
    pub changed: usize,
}

/// A resumable within-chunk relight.
///
/// The job owns the payload it edits. A caller either finishes it in one
/// call or stores it and calls [`Self::run`] again next tick; the store
/// publishes the payload after every step.
#[derive(Debug, Clone)]
pub struct LightJob {
    chunk: LevelChunkWithLight,
    remove: VecDeque<Pos>,
    add: VecDeque<Pos>,
    changed: usize,
}

impl LightJob {
    /// The payload as it stands now (the caller publishes it).
    pub fn chunk(&self) -> &LevelChunkWithLight {
        &self.chunk
    }

    /// Consumes the job into its finished payload.
    pub fn into_chunk(self) -> LevelChunkWithLight {
        self.chunk
    }

    /// Whether both queues are empty: no further step will change light.
    pub fn done(&self) -> bool {
        self.remove.is_empty() && self.add.is_empty()
    }

    /// Cells whose light this job changed so far.
    pub fn changed(&self) -> usize {
        self.changed
    }

    /// Processes at most `budget` queue entries.
    pub fn run(&mut self, props: &LightProps, budget: usize) -> LightRun {
        let mut run = LightRun::default();
        while run.cells < budget {
            if let Some(pos) = self.remove.pop_front() {
                run.cells += 1;
                run.changed += self.step_remove(props, pos);
            } else if let Some(pos) = self.add.pop_front() {
                run.cells += 1;
                run.changed += self.step_add(props, pos);
            } else {
                break;
            }
        }
        self.changed += run.changed;
        run
    }

    /// One removal step: clear the dimmer neighbours and collect the border.
    fn step_remove(&mut self, props: &LightProps, pos: Pos) -> usize {
        let mut changed = 0;
        for (x, y, z) in neighbours(pos) {
            let level = self.light_at(x, y, z);
            if level == 0 {
                continue;
            }
            if level < pos.level {
                self.set_light_at(x, y, z, 0);
                changed += 1;
                // A cleared cell that is a source must light itself again.
                if let Some(state) = self.state_at(x, y, z) {
                    let emission = props.emission(state).unwrap_or(0);
                    if emission > 0 && emission > self.light_at(x, y, z) {
                        self.set_light_at(x, y, z, emission);
                        changed += 1;
                    }
                    if emission > 0 {
                        self.add.push_back(Pos::new(x, y, z, emission));
                    }
                }
                self.remove.push_back(Pos::new(x, y, z, level));
            } else {
                // The border keeps its own level; it becomes a new seed.
                self.add.push_back(Pos::new(x, y, z, level));
            }
        }
        changed
    }

    /// One addition step: push this level into every permeable neighbour.
    fn step_add(&mut self, props: &LightProps, pos: Pos) -> usize {
        let mut changed = 0;
        for (x, y, z) in neighbours(pos) {
            let Some(state) = self.state_at(x, y, z) else {
                continue;
            };
            if !props.permeable(state).unwrap_or(false) {
                continue;
            }
            let loss = props.dampening(state).unwrap_or(15).saturating_add(1);
            let target = pos.level.saturating_sub(loss);
            if target > self.light_at(x, y, z) {
                self.set_light_at(x, y, z, target);
                changed += 1;
                if target > 1 {
                    self.add.push_back(Pos::new(x, y, z, target));
                }
            }
        }
        changed
    }

    /// The state id at a local cell, or `None` outside the chunk / on a
    /// malformed container.
    fn state_at(&self, x: u8, y: u16, z: u8) -> Option<i32> {
        let slot = usize::from(y >> 4);
        let section = self.chunk.sections.get(slot)?;
        let cell = (((y & 15) << 8) | (u16::from(z) << 4) | u16::from(x)) as usize;
        container_state(&section.blocks, cell)
    }

    fn light_at(&self, x: u8, y: u16, z: u8) -> u8 {
        block_light_nibble(
            &self.chunk.light,
            usize::from(y >> 4),
            (((y & 15) << 8) | (u16::from(z) << 4) | u16::from(x)) as usize,
        )
    }

    fn set_light_at(&mut self, x: u8, y: u16, z: u8, value: u8) {
        set_block_light_nibble(
            &mut self.chunk.light,
            usize::from(y >> 4),
            (((y & 15) << 8) | (u16::from(z) << 4) | u16::from(x)) as usize,
            value,
        );
    }
}

/// Builds the job for one edited cell of `chunk` (the payload already holds
/// the new state id; its light arrays still hold the pre-edit light).
///
/// `None` when the cell is outside the payload or its container does not
/// decode: a malformed chunk is never relit on a guess.
pub fn after_edit(
    chunk: &LevelChunkWithLight,
    props: &LightProps,
    x: i32,
    y: i32,
    z: i32,
) -> Option<LightJob> {
    let slot = section_index(y).ok()?;
    if slot >= chunk.sections.len() {
        return None;
    }
    let cell = cell_index(x, y, z);
    let local_y = local_y(y)?;
    let state = container_state(&chunk.sections.get(slot)?.blocks, cell)?;
    let old_level = block_light_nibble(&chunk.light, slot, cell);
    let mut job = LightJob {
        chunk: chunk.clone(),
        remove: VecDeque::new(),
        add: VecDeque::new(),
        changed: 0,
    };
    let origin = Pos::new((x & 15) as u8, local_y, (z & 15) as u8, old_level);
    if old_level > 0 {
        job.set_light_at(origin.x, origin.y, origin.z, 0);
        job.changed += 1;
        job.remove.push_back(origin);
    } else {
        // Nothing was removed, so the light of an opened cell can only come
        // from its lit neighbours; seed them to pull it in.
        for (x, y, z) in neighbours(origin) {
            let level = job.light_at(x, y, z);
            if level > 0 {
                job.add.push_back(Pos::new(x, y, z, level));
            }
        }
    }
    let emission = props.emission(state).unwrap_or(0);
    if emission > job.light_at(origin.x, origin.y, origin.z) {
        job.set_light_at(origin.x, origin.y, origin.z, emission);
        job.changed += 1;
    }
    if emission > 0 {
        job.add
            .push_back(Pos::new(origin.x, origin.y, origin.z, emission));
    }
    Some(job)
}

/// A full within-chunk relight: zeros every stored block-light array and
/// grows light from every emitting cell of the chunk.
///
/// Used at startup for chunks whose saved block diff makes the stored light
/// stale (`ChunkStore::with_saved`). Sections whose block container is one
/// non-emitting value (air, stone, ...) are skipped without scanning their
/// 4096 cells.
pub fn full_relight(chunk: &LevelChunkWithLight, props: &LightProps) -> LightJob {
    let mut job = LightJob {
        chunk: chunk.clone(),
        remove: VecDeque::new(),
        add: VecDeque::new(),
        changed: 0,
    };
    for array in &mut job.chunk.light.block_arrays {
        array.fill(0);
    }
    for (slot, section) in chunk.sections.iter().enumerate() {
        if let protocol::PaletteContainer::Single(state) = &section.blocks {
            if props.emission(*state).unwrap_or(0) == 0 {
                continue;
            }
        }
        for cell in 0..protocol::BLOCK_CELLS {
            let Some(state) = container_state(&section.blocks, cell) else {
                continue;
            };
            let emission = props.emission(state).unwrap_or(0);
            if emission == 0 {
                continue;
            }
            let local_y = (slot as u16) * 16 + ((cell >> 8) & 15) as u16;
            let pos = Pos::new(
                (cell & 15) as u8,
                local_y,
                ((cell >> 4) & 15) as u8,
                emission,
            );
            set_block_light_nibble(&mut job.chunk.light, slot, cell, emission);
            job.changed += 1;
            job.add.push_back(pos);
        }
    }
    job
}

/// The block-light nibble of one cell of a chunk payload, or `None` when
/// `(x, y, z)` is outside every section.
pub fn block_light_at(chunk: &LevelChunkWithLight, x: i32, y: i32, z: i32) -> Option<u8> {
    let slot = section_index(y).ok()?;
    if slot >= chunk.sections.len() {
        return None;
    }
    Some(block_light_nibble(&chunk.light, slot, cell_index(x, y, z)))
}

/// The nibble at one section cell; 0 when the section carries no array.
fn block_light_nibble(light: &LightData, slot: usize, cell: usize) -> u8 {
    let bit = slot + 1;
    if !bit_set(&light.block_mask, bit) {
        return 0;
    }
    let index = array_index(&light.block_mask, bit);
    let Some(array) = light.block_arrays.get(index) else {
        return 0;
    };
    let Some(byte) = array.get(cell >> 1) else {
        return 0;
    };
    (byte >> ((cell & 1) * 4)) & 0x0F
}

/// Writes one nibble, creating the section's array (and mask bit) when the
/// cell becomes lit. A zero write keeps the array; masks are never trimmed
/// after an edit, so the light block only ever grows within one session.
fn set_block_light_nibble(light: &mut LightData, slot: usize, cell: usize, value: u8) {
    let bit = slot + 1;
    if value == 0 {
        if !bit_set(&light.block_mask, bit) {
            return;
        }
        let index = array_index(&light.block_mask, bit);
        let Some(array) = light.block_arrays.get_mut(index) else {
            return;
        };
        let Some(byte) = array.get_mut(cell >> 1) else {
            return;
        };
        let shift = (cell & 1) * 4;
        *byte = (*byte & !(0x0F << shift)) | (value << shift);
        return;
    }
    if !bit_set(&light.block_mask, bit) {
        let index = array_index(&light.block_mask, bit);
        set_mask_bit(&mut light.block_mask, bit);
        light.block_arrays.insert(index, vec![0; LIGHT_ARRAY_BYTES]);
    }
    clear_mask_bit(&mut light.empty_block_mask, bit);
    let index = array_index(&light.block_mask, bit);
    let Some(array) = light.block_arrays.get_mut(index) else {
        return;
    };
    let Some(byte) = array.get_mut(cell >> 1) else {
        return;
    };
    let shift = (cell & 1) * 4;
    *byte = (*byte & !(0x0F << shift)) | ((value & 0x0F) << shift);
}

/// Chunk-local absolute y of a world y, or `None` above/below the slots.
fn local_y(y: i32) -> Option<u16> {
    u16::try_from(y - crate::store::MIN_SECTION_Y * 16).ok()
}

/// The six axial neighbours of `pos`, dropping the ones outside the chunk.
///
/// The chunk always carries the 24 template slots (Y −64..319), so the local
/// height bound is 384.
fn neighbours(pos: Pos) -> impl Iterator<Item = (u8, u16, u8)> {
    const OX: [i8; 6] = [1, -1, 0, 0, 0, 0];
    const OY: [i8; 6] = [0, 0, 1, -1, 0, 0];
    const OZ: [i8; 6] = [0, 0, 0, 0, 1, -1];
    let mut out = [None; 6];
    for (index, slot) in out.iter_mut().enumerate() {
        let x = i16::from(pos.x) + i16::from(OX[index]);
        let y = i32::from(pos.y) + i32::from(OY[index]);
        let z = i16::from(pos.z) + i16::from(OZ[index]);
        if (0..16).contains(&x) && (0..384).contains(&y) && (0..16).contains(&z) {
            *slot = Some((x as u8, y as u16, z as u8));
        }
    }
    out.into_iter().flatten()
}

fn bit_set(mask: &[u8], bit: usize) -> bool {
    mask.get(bit / 8)
        .is_some_and(|byte| byte & (1 << (bit % 8)) != 0)
}

fn set_mask_bit(mask: &mut Vec<u8>, bit: usize) {
    if mask.len() <= bit / 8 {
        mask.resize(bit / 8 + 1, 0);
    }
    mask[bit / 8] |= 1 << (bit % 8);
}

fn clear_mask_bit(mask: &mut [u8], bit: usize) {
    if let Some(byte) = mask.get_mut(bit / 8) {
        *byte &= !(1 << (bit % 8));
    }
}

/// How many set bits precede `bit`: the array index of that section.
fn array_index(mask: &[u8], bit: usize) -> usize {
    (0..bit).filter(|index| bit_set(mask, *index)).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use data::BlockStates;
    use protocol::{ChunkSection, PaletteContainer};

    const AIR: i32 = 0;
    const STONE: i32 = 1;
    const GLOWSTONE: i32 = 2;

    fn blocks() -> BlockStates {
        let report = r#"{
            "minecraft:air": {"states": [{"id": 0, "default": true}]},
            "minecraft:stone": {"states": [{"id": 1, "default": true}]},
            "minecraft:glowstone": {"states": [{"id": 2, "default": true}]}
        }"#;
        BlockStates::parse(report, "test".to_owned()).expect("valid blocks report")
    }

    fn props() -> LightProps {
        let report = r#"{"statesById": {
            "0": {"emission": 0, "dampening": 0, "permeable": true},
            "1": {"emission": 0, "dampening": 15, "permeable": false},
            "2": {"emission": 15, "dampening": 15, "permeable": false}
        }}"#;
        LightProps::parse(report, "test".to_owned()).expect("valid light report")
    }

    fn chunk() -> LevelChunkWithLight {
        LevelChunkWithLight {
            chunk_x: 0,
            chunk_z: 0,
            heightmaps: Vec::new(),
            sections: (0..24)
                .map(|_| ChunkSection {
                    non_air: 0,
                    fluid: 0,
                    blocks: PaletteContainer::Single(AIR),
                    biomes: PaletteContainer::Single(0),
                })
                .collect(),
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

    fn put(chunk: &mut LevelChunkWithLight, x: i32, y: i32, z: i32, state: i32) {
        let flat = (crate::store::section_index(y).expect("inside") * protocol::BLOCK_CELLS
            + cell_index(x, y, z)) as u32;
        crate::store::set_chunk_cell(chunk, flat, state, &blocks()).expect("writable");
    }

    /// Runs a job to completion and returns the finished chunk.
    fn finish(mut job: LightJob, budget: usize) -> LevelChunkWithLight {
        while !job.done() {
            job.run(&props(), budget);
        }
        job.into_chunk()
    }

    fn edit(
        chunk: &mut LevelChunkWithLight,
        x: i32,
        y: i32,
        z: i32,
        state: i32,
        budget: usize,
    ) -> LevelChunkWithLight {
        put(chunk, x, y, z, state);
        let job = after_edit(chunk, &props(), x, y, z).expect("editable cell");
        finish(job, budget)
    }

    fn levels(chunk: &LevelChunkWithLight, xs: &[i32], y: i32, z: i32) -> Vec<Option<u8>> {
        xs.iter().map(|x| block_light_at(chunk, *x, y, z)).collect()
    }

    #[test]
    fn a_glowstone_lights_its_air_neighbours() {
        let mut chunk = chunk();
        let lit = edit(&mut chunk, 4, 64, 8, GLOWSTONE, 10_000);
        assert_eq!(
            levels(&lit, &[4, 5, 6, 8, 12], 64, 8),
            vec![Some(15), Some(14), Some(13), Some(11), Some(7)],
            "the live vanilla S27a falloff 14/13/11/7"
        );
    }

    #[test]
    fn an_opaque_neighbour_matches_the_live_vanilla_shape() {
        let mut seeded = chunk();
        let lit = edit(&mut seeded, 4, 64, 8, GLOWSTONE, 10_000);
        assert_eq!(levels(&lit, &[5, 12], 64, 8), vec![Some(14), Some(7)]);
        let mut with_stone = lit.clone();
        let blocked = edit(&mut with_stone, 5, 64, 8, STONE, 10_000);
        assert_eq!(
            levels(&blocked, &[5, 6, 8, 12], 64, 8),
            vec![Some(0), Some(11), Some(9), Some(5)],
            "the live vanilla S27a result 0/11/9/5"
        );
    }

    #[test]
    fn breaking_the_opaque_neighbour_restores_the_falloff() {
        let mut seeded = chunk();
        let lit = edit(&mut seeded, 4, 64, 8, GLOWSTONE, 10_000);
        let mut with_stone = lit.clone();
        let blocked = edit(&mut with_stone, 5, 64, 8, STONE, 10_000);
        let mut with_air = blocked.clone();
        let after = edit(&mut with_air, 5, 64, 8, AIR, 10_000);
        assert_eq!(
            levels(&after, &[5, 6, 8, 12], 64, 8),
            vec![Some(14), Some(13), Some(11), Some(7)]
        );
    }

    #[test]
    fn breaking_the_source_clears_the_region() {
        let mut seeded = chunk();
        let lit = edit(&mut seeded, 4, 64, 8, GLOWSTONE, 10_000);
        assert_eq!(levels(&lit, &[5], 64, 8), vec![Some(14)]);
        let mut with_source = lit.clone();
        let dark = edit(&mut with_source, 4, 64, 8, AIR, 10_000);
        assert_eq!(
            levels(&dark, &[5, 6, 8, 12], 64, 8),
            vec![Some(0), Some(0), Some(0), Some(0)]
        );
    }

    #[test]
    fn a_tiny_budget_gives_the_same_final_light() {
        let one = {
            let mut single = chunk();
            put(&mut single, 4, 64, 8, GLOWSTONE);
            let job = after_edit(&single, &props(), 4, 64, 8).expect("editable");
            finish(job, 1)
        };
        let mut fresh = chunk();
        let many = edit(&mut fresh, 4, 64, 8, GLOWSTONE, 10_000);
        assert_eq!(
            levels(&one, &[5, 6, 8, 12], 64, 8),
            levels(&many, &[5, 6, 8, 12], 64, 8)
        );
    }

    #[test]
    fn a_full_relight_finds_a_source_written_straight_into_the_blocks() {
        let mut chunk = chunk();
        put(&mut chunk, 4, 64, 8, GLOWSTONE);
        let job = full_relight(&chunk, &props());
        assert!(job.changed() > 0, "the source seeds light");
        let lit = finish(job, 10_000);
        assert_eq!(
            levels(&lit, &[5, 6, 8, 12], 64, 8),
            vec![Some(14), Some(13), Some(11), Some(7)]
        );
    }

    #[test]
    fn light_crosses_section_borders_inside_the_chunk() {
        let mut chunk = chunk();
        let lit = edit(&mut chunk, 8, 79, 8, GLOWSTONE, 10_000);
        assert_eq!(block_light_at(&lit, 8, 80, 8), Some(14), "next section up");
        assert_eq!(
            block_light_at(&lit, 8, 78, 8),
            Some(14),
            "next section down"
        );
    }

    #[test]
    fn an_edited_cell_becomes_an_array_and_a_mask_bit() {
        let mut chunk = chunk();
        let lit = edit(&mut chunk, 4, 64, 8, GLOWSTONE, 10_000);
        assert!(bit_set(&lit.light.block_mask, 9), "section slot 8 → bit 9");
        assert!(
            !bit_set(&lit.light.empty_block_mask, 9),
            "a lit section is not reported empty"
        );
    }

    #[test]
    fn a_cell_outside_the_payload_has_no_job() {
        let chunk = chunk();
        assert!(after_edit(&chunk, &props(), 8, 400, 8).is_none());
        assert!(block_light_at(&chunk, 8, 400, 8).is_none());
    }
}
