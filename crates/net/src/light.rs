//! Block-light recalculation (Шаги 32c and 33b).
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
//! **Cross-chunk (Шаг 33b).** A job holds the immutable snapshot it started
//! from plus a working set of the chunks it edits. The walk is in world
//! coordinates, so it crosses the four side borders; vertical borders were
//! already inside one chunk. A chunk that is only read is taken from the
//! snapshot; the first write promotes it into the working set. A neighbour
//! that is not in the snapshot at all is the edge of the ready zone: the walk
//! stops there and counts an `edge_hits` marker.
//!
//! Sky light (stage 2) is still out of scope; both boundaries are marked in
//! `docs/LIGHT-M5-PLAN.md`.
//!
//! SOURCE: the per-state numbers are `reports/lightprops.json` (30a.4); the
//! 1/2/4/8 falloff 14/13/11/7 and the opaque-neighbour result 0/11/9/5 are
//! the live vanilla S27a readings of step 32b, not memory.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use data::LightProps;
use protocol::{LevelChunkWithLight, LightData, LIGHT_ARRAY_BYTES};

use crate::chunks::ReadyChunks;
use crate::store::{cell_index, container_state, section_index};

/// One world-space cell with the light level it carries through the walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pos {
    x: i32,
    y: i32,
    z: i32,
    level: u8,
}

impl Pos {
    fn new(x: i32, y: i32, z: i32, level: u8) -> Self {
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

/// A resumable block-light relight over one or more chunks (Шаг 33b).
///
/// The job owns the working set it edits. A caller either finishes it in one
/// call or stores it and calls [`Self::run`] again next tick; the store
/// publishes every touched chunk after each step.
#[derive(Clone)]
pub struct LightJob {
    /// The snapshot the job reads untouched neighbour chunks from. It is the
    /// pre-edit snapshot, so no cell outside the working set is stale: the
    /// game thread flushes every pending job before the next block edit.
    base: Arc<ReadyChunks>,
    /// Chunks this job seeded or wrote to. A read-only neighbour stays out of
    /// here and is served from `base`.
    working: HashMap<(i32, i32), LevelChunkWithLight>,
    remove: VecDeque<Pos>,
    add: VecDeque<Pos>,
    changed: usize,
    /// Cross-border cells the walk could not enter because their chunk is not
    /// in the ready snapshot (the edge of the loaded zone).
    edge_hits: usize,
}

impl LightJob {
    /// A job over `base` with no chunk touched yet.
    pub fn new(base: Arc<ReadyChunks>) -> Self {
        Self {
            base,
            working: HashMap::new(),
            remove: VecDeque::new(),
            add: VecDeque::new(),
            changed: 0,
            edge_hits: 0,
        }
    }

    /// The chunks this job seeded or wrote to (the store publishes them).
    pub fn chunks(&self) -> impl Iterator<Item = &LevelChunkWithLight> {
        self.working.values()
    }

    /// Consumes the job into the chunks it touched.
    pub fn into_chunks(self) -> impl Iterator<Item = LevelChunkWithLight> {
        self.working.into_values()
    }

    /// The payload this job produced for one coordinate, if it touched it.
    pub fn chunk(&self, chunk_x: i32, chunk_z: i32) -> Option<&LevelChunkWithLight> {
        self.working.get(&(chunk_x, chunk_z))
    }

    /// Whether both queues are empty: no further step will change light.
    pub fn done(&self) -> bool {
        self.remove.is_empty() && self.add.is_empty()
    }

    /// Cells whose light this job changed so far.
    pub fn changed(&self) -> usize {
        self.changed
    }

    /// Cross-border cells skipped because their chunk is outside the ready
    /// snapshot (the marker of the stage-3 boundary).
    pub fn edge_hits(&self) -> usize {
        self.edge_hits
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

    /// Zeros one saved chunk and seeds the walk with all of its emitters.
    ///
    /// Used at startup for a chunk whose saved block diff made its stored
    /// light stale. Sections whose block container is one non-emitting value
    /// (air, stone, ...) are skipped without scanning their 4096 cells.
    pub fn seed_full_chunk(&mut self, mut chunk: LevelChunkWithLight, props: &LightProps) {
        for array in &mut chunk.light.block_arrays {
            array.fill(0);
        }
        let (chunk_x, chunk_z) = (chunk.chunk_x, chunk.chunk_z);
        let mut seeds: Vec<(i32, i32, i32, u8)> = Vec::new();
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
                let y =
                    (crate::store::MIN_SECTION_Y + slot as i32) * 16 + ((cell >> 8) & 15) as i32;
                seeds.push(((cell & 15) as i32, y, ((cell >> 4) & 15) as i32, emission));
            }
        }
        self.working.insert((chunk_x, chunk_z), chunk);
        for (local_x, y, local_z, emission) in seeds {
            let x = chunk_x * 16 + local_x;
            let z = chunk_z * 16 + local_z;
            self.set_light_at(x, y, z, emission);
            self.changed += 1;
            self.add.push_back(Pos::new(x, y, z, emission));
        }
    }

    /// Seeds the job with one edited cell. The payload must already hold the
    /// new block state; its light arrays still hold the pre-edit light.
    ///
    /// Returns the payload back when the cell cannot be relit (outside the
    /// payload or a malformed container): a malformed chunk is never relit on
    /// a guess, and the caller still owns the edit to publish.
    pub fn seed_edit(
        &mut self,
        chunk: LevelChunkWithLight,
        props: &LightProps,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<(), Box<LevelChunkWithLight>> {
        let Ok(slot) = section_index(y) else {
            return Err(Box::new(chunk));
        };
        if slot >= chunk.sections.len() {
            return Err(Box::new(chunk));
        }
        let cell = cell_index(x, y, z);
        let Some(state) = chunk
            .sections
            .get(slot)
            .and_then(|section| container_state(&section.blocks, cell))
        else {
            return Err(Box::new(chunk));
        };
        let old_level = block_light_nibble(&chunk.light, slot, cell);
        let (chunk_x, chunk_z) = (chunk.chunk_x, chunk.chunk_z);
        self.working.insert((chunk_x, chunk_z), chunk);

        if old_level > 0 {
            self.set_light_at(x, y, z, 0);
            self.changed += 1;
            self.remove.push_back(Pos::new(x, y, z, old_level));
        } else {
            // Nothing was removed, so the light of an opened cell can only
            // come from its lit neighbours; seed them to pull it in.
            for (nx, ny, nz) in neighbours(Pos::new(x, y, z, 0)) {
                if let Some(level) = self.light_at(nx, ny, nz) {
                    if level > 0 {
                        self.add.push_back(Pos::new(nx, ny, nz, level));
                    }
                }
            }
        }
        let emission = props.emission(state).unwrap_or(0);
        if emission > self.light_at(x, y, z).unwrap_or(0) {
            self.set_light_at(x, y, z, emission);
            self.changed += 1;
        }
        if emission > 0 {
            self.add.push_back(Pos::new(x, y, z, emission));
        }
        Ok(())
    }

    /// One removal step: clear the dimmer neighbours and collect the border.
    fn step_remove(&mut self, props: &LightProps, pos: Pos) -> usize {
        let mut changed = 0;
        for (x, y, z) in neighbours(pos) {
            if section_index(y).is_err() {
                continue;
            }
            let Some(level) = self.light_at(x, y, z) else {
                self.edge_hits += 1;
                continue;
            };
            if level == 0 {
                continue;
            }
            if level < pos.level {
                self.set_light_at(x, y, z, 0);
                changed += 1;
                // A cleared cell that is a source must light itself again.
                if let Some(state) = self.state_at(x, y, z) {
                    let emission = props.emission(state).unwrap_or(0);
                    if emission > 0 && emission > self.light_at(x, y, z).unwrap_or(0) {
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
            if section_index(y).is_err() {
                continue;
            }
            let Some(state) = self.state_at(x, y, z) else {
                self.edge_hits += 1;
                continue;
            };
            if !props.permeable(state).unwrap_or(false) {
                continue;
            }
            let loss = props.dampening(state).unwrap_or(15).saturating_add(1);
            let target = pos.level.saturating_sub(loss);
            if target > self.light_at(x, y, z).unwrap_or(0) {
                self.set_light_at(x, y, z, target);
                changed += 1;
                if target > 1 {
                    self.add.push_back(Pos::new(x, y, z, target));
                }
            }
        }
        changed
    }

    /// A chunk from the working set, or the base snapshot.
    fn chunk_payload(&self, chunk_x: i32, chunk_z: i32) -> Option<&LevelChunkWithLight> {
        if let Some(chunk) = self.working.get(&(chunk_x, chunk_z)) {
            return Some(chunk);
        }
        let position = self.base.position(chunk_x, chunk_z)?;
        self.base.chunks().get(position).map(|arc| arc.as_ref())
    }

    /// A mutable chunk: a first write promotes it from the snapshot into the
    /// working set. `None` when the coordinate is outside the ready zone.
    fn chunk_mut(&mut self, chunk_x: i32, chunk_z: i32) -> Option<&mut LevelChunkWithLight> {
        if !self.working.contains_key(&(chunk_x, chunk_z)) {
            let cloned = {
                let position = self.base.position(chunk_x, chunk_z)?;
                let source = self.base.chunks().get(position)?;
                source.as_ref().clone()
            };
            self.working.insert((chunk_x, chunk_z), cloned);
        }
        self.working.get_mut(&(chunk_x, chunk_z))
    }

    /// The block state at a world cell, or `None` outside the ready zone.
    fn state_at(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        let slot = section_index(y).ok()?;
        let chunk = self.chunk_payload(x >> 4, z >> 4)?;
        let section = chunk.sections.get(slot)?;
        container_state(&section.blocks, cell_index(x, y, z))
    }

    fn light_at(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        let slot = section_index(y).ok()?;
        let chunk = self.chunk_payload(x >> 4, z >> 4)?;
        if slot >= chunk.sections.len() {
            return None;
        }
        Some(block_light_nibble(&chunk.light, slot, cell_index(x, y, z)))
    }

    fn set_light_at(&mut self, x: i32, y: i32, z: i32, value: u8) {
        let Ok(slot) = section_index(y) else {
            return;
        };
        let Some(chunk) = self.chunk_mut(x >> 4, z >> 4) else {
            return;
        };
        if slot >= chunk.sections.len() {
            return;
        }
        set_block_light_nibble(&mut chunk.light, slot, cell_index(x, y, z), value);
    }
}

/// Builds the job for one edited cell of `chunk` (the payload already holds
/// the new state id; its light arrays still hold the pre-edit light).
///
/// `None` when the cell is outside the payload or its container does not
/// decode: a malformed chunk is never relit on a guess. The store calls
/// [`LightJob::seed_edit`] directly so it keeps the edit even then.
pub fn after_edit(
    base: Arc<ReadyChunks>,
    chunk: LevelChunkWithLight,
    props: &LightProps,
    x: i32,
    y: i32,
    z: i32,
) -> Option<LightJob> {
    let mut job = LightJob::new(base);
    job.seed_edit(chunk, props, x, y, z).ok()?;
    Some(job)
}

/// A full relight of one chunk: zeros its stored block-light arrays and grows
/// light from every emitting cell, crossing into the neighbours of `base`.
pub fn full_relight(
    base: Arc<ReadyChunks>,
    chunk: LevelChunkWithLight,
    props: &LightProps,
) -> LightJob {
    let mut job = LightJob::new(base);
    job.seed_full_chunk(chunk, props);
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

/// The sky-light nibble of one cell of a chunk payload, or `None` when
/// `(x, y, z)` is outside every section.
pub fn sky_light_at(chunk: &LevelChunkWithLight, x: i32, y: i32, z: i32) -> Option<u8> {
    let slot = section_index(y).ok()?;
    if slot >= chunk.sections.len() {
        return None;
    }
    Some(sky_light_nibble(&chunk.light, slot, cell_index(x, y, z)))
}

/// The nibble at one section cell; 0 when the section carries no array.
fn block_light_nibble(light: &LightData, slot: usize, cell: usize) -> u8 {
    nibble(&light.block_mask, &light.block_arrays, slot, cell)
}

/// The sky nibble at one section cell; 0 when the section carries no array.
fn sky_light_nibble(light: &LightData, slot: usize, cell: usize) -> u8 {
    nibble(&light.sky_mask, &light.sky_arrays, slot, cell)
}

/// The nibble of `slot`/`cell` under one mask and its arrays.
fn nibble(mask: &[u8], arrays: &[Vec<u8>], slot: usize, cell: usize) -> u8 {
    let bit = slot + 1;
    if !bit_set(mask, bit) {
        return 0;
    }
    let index = array_index(mask, bit);
    let Some(array) = arrays.get(index) else {
        return 0;
    };
    let Some(byte) = array.get(cell >> 1) else {
        return 0;
    };
    (byte >> ((cell & 1) * 4)) & 0x0F
}

/// Writes one block-light nibble, creating the section's array (and mask bit)
/// when the cell becomes lit. A zero write keeps the array; masks are never
/// trimmed after an edit, so the light block only ever grows within one
/// session.
fn set_block_light_nibble(light: &mut LightData, slot: usize, cell: usize, value: u8) {
    set_nibble(
        &mut light.block_mask,
        &mut light.block_arrays,
        &mut light.empty_block_mask,
        slot,
        cell,
        value,
    );
}

/// Writes one sky-light nibble with the same array/mask rules as the block
/// side. Visible to the store tests so they can build a payload with stored
/// sky light without a world.
pub(crate) fn set_sky_light_nibble(light: &mut LightData, slot: usize, cell: usize, value: u8) {
    set_nibble(
        &mut light.sky_mask,
        &mut light.sky_arrays,
        &mut light.empty_sky_mask,
        slot,
        cell,
        value,
    );
}

fn set_nibble(
    mask: &mut Vec<u8>,
    arrays: &mut Vec<Vec<u8>>,
    empty_mask: &mut [u8],
    slot: usize,
    cell: usize,
    value: u8,
) {
    let bit = slot + 1;
    if value == 0 {
        if !bit_set(mask, bit) {
            return;
        }
        let index = array_index(mask, bit);
        let Some(array) = arrays.get_mut(index) else {
            return;
        };
        let Some(byte) = array.get_mut(cell >> 1) else {
            return;
        };
        let shift = (cell & 1) * 4;
        *byte = (*byte & !(0x0F << shift)) | (value << shift);
        return;
    }
    if !bit_set(mask, bit) {
        let index = array_index(mask, bit);
        set_mask_bit(mask, bit);
        arrays.insert(index, vec![0; LIGHT_ARRAY_BYTES]);
    }
    clear_mask_bit(empty_mask, bit);
    let index = array_index(mask, bit);
    let Some(array) = arrays.get_mut(index) else {
        return;
    };
    let Some(byte) = array.get_mut(cell >> 1) else {
        return;
    };
    let shift = (cell & 1) * 4;
    *byte = (*byte & !(0x0F << shift)) | ((value & 0x0F) << shift);
}

/// The six axial neighbours of `pos` in world coordinates. The chunk always
/// carries the 24 template slots (Y −64..319), so the caller bounds `y`
/// through [`section_index`]; `x`/`z` may cross a chunk border.
fn neighbours(pos: Pos) -> impl Iterator<Item = (i32, i32, i32)> {
    const OX: [i32; 6] = [1, -1, 0, 0, 0, 0];
    const OY: [i32; 6] = [0, 0, 1, -1, 0, 0];
    const OZ: [i32; 6] = [0, 0, 0, 0, 1, -1];
    (0..6).map(move |index| (pos.x + OX[index], pos.y + OY[index], pos.z + OZ[index]))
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

    fn chunk_at(chunk_x: i32, chunk_z: i32) -> LevelChunkWithLight {
        LevelChunkWithLight {
            chunk_x,
            chunk_z,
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

    fn world(chunks: Vec<LevelChunkWithLight>) -> Arc<ReadyChunks> {
        Arc::new(ReadyChunks::new(chunks))
    }

    fn put(chunk: &mut LevelChunkWithLight, x: i32, y: i32, z: i32, state: i32) {
        let flat = (crate::store::section_index(y).expect("inside") * protocol::BLOCK_CELLS
            + cell_index(x, y, z)) as u32;
        crate::store::set_chunk_cell(chunk, flat, state, &blocks()).expect("writable");
    }

    /// Runs a job to completion.
    fn finish(mut job: LightJob, budget: usize) -> LightJob {
        while !job.done() {
            job.run(&props(), budget);
        }
        job
    }

    /// Applies one edit to the chunk that owns `(x, y, z)` and finishes it.
    fn edit(
        chunks: Vec<LevelChunkWithLight>,
        x: i32,
        y: i32,
        z: i32,
        state: i32,
        budget: usize,
    ) -> LightJob {
        let base = world(chunks);
        let position = base.position(x >> 4, z >> 4).expect("chunk loaded");
        let mut chunk = base
            .chunks()
            .get(position)
            .expect("payload")
            .as_ref()
            .clone();
        put(&mut chunk, x, y, z, state);
        let job = after_edit(Arc::clone(&base), chunk, &props(), x, y, z).expect("editable cell");
        finish(job, budget)
    }

    /// The finished chunk for one coordinate (a test helper).
    fn only_chunk(job: &LightJob, chunk_x: i32, chunk_z: i32) -> &LevelChunkWithLight {
        job.chunk(chunk_x, chunk_z)
            .expect("chunk in the working set")
    }

    /// The light the job left at a world cell, reading the working set first
    /// and the base snapshot otherwise.
    fn level(job: &LightJob, x: i32, y: i32, z: i32) -> Option<u8> {
        job.chunk_payload(x >> 4, z >> 4)
            .and_then(|chunk| block_light_at(chunk, x, y, z))
    }

    fn levels(job: &LightJob, xs: &[i32], y: i32, z: i32) -> Vec<Option<u8>> {
        xs.iter().map(|x| level(job, *x, y, z)).collect()
    }

    #[test]
    fn a_glowstone_lights_its_air_neighbours() {
        let lit = edit(vec![chunk_at(0, 0)], 4, 64, 8, GLOWSTONE, 10_000);
        assert_eq!(
            levels(&lit, &[4, 5, 6, 8, 12], 64, 8),
            vec![Some(15), Some(14), Some(13), Some(11), Some(7)],
            "the live vanilla S27a falloff 14/13/11/7"
        );
    }

    #[test]
    fn an_opaque_neighbour_matches_the_live_vanilla_shape() {
        let lit = edit(vec![chunk_at(0, 0)], 4, 64, 8, GLOWSTONE, 10_000);
        assert_eq!(levels(&lit, &[5, 12], 64, 8), vec![Some(14), Some(7)]);
        let blocked = edit(
            vec![only_chunk(&lit, 0, 0).clone()],
            5,
            64,
            8,
            STONE,
            10_000,
        );
        assert_eq!(
            levels(&blocked, &[5, 6, 8, 12], 64, 8),
            vec![Some(0), Some(11), Some(9), Some(5)],
            "the live vanilla S27a result 0/11/9/5"
        );
    }

    #[test]
    fn breaking_the_opaque_neighbour_restores_the_falloff() {
        let lit = edit(vec![chunk_at(0, 0)], 4, 64, 8, GLOWSTONE, 10_000);
        let blocked = edit(
            vec![only_chunk(&lit, 0, 0).clone()],
            5,
            64,
            8,
            STONE,
            10_000,
        );
        let after = edit(
            vec![only_chunk(&blocked, 0, 0).clone()],
            5,
            64,
            8,
            AIR,
            10_000,
        );
        assert_eq!(
            levels(&after, &[5, 6, 8, 12], 64, 8),
            vec![Some(14), Some(13), Some(11), Some(7)]
        );
    }

    #[test]
    fn breaking_the_source_clears_the_region() {
        let lit = edit(vec![chunk_at(0, 0)], 4, 64, 8, GLOWSTONE, 10_000);
        assert_eq!(levels(&lit, &[5], 64, 8), vec![Some(14)]);
        let dark = edit(vec![only_chunk(&lit, 0, 0).clone()], 4, 64, 8, AIR, 10_000);
        assert_eq!(
            levels(&dark, &[5, 6, 8, 12], 64, 8),
            vec![Some(0), Some(0), Some(0), Some(0)]
        );
    }

    #[test]
    fn a_tiny_budget_gives_the_same_final_light() {
        let one = edit(vec![chunk_at(0, 0)], 4, 64, 8, GLOWSTONE, 1);
        let many = edit(vec![chunk_at(0, 0)], 4, 64, 8, GLOWSTONE, 10_000);
        assert_eq!(
            levels(&one, &[5, 6, 8, 12], 64, 8),
            levels(&many, &[5, 6, 8, 12], 64, 8)
        );
    }

    #[test]
    fn a_full_relight_finds_a_source_written_straight_into_the_blocks() {
        let mut chunk = chunk_at(0, 0);
        put(&mut chunk, 4, 64, 8, GLOWSTONE);
        let job = full_relight(world(vec![chunk_at(0, 0)]), chunk, &props());
        assert!(job.changed() > 0, "the source seeds light");
        let lit = finish(job, 10_000);
        assert_eq!(
            levels(&lit, &[5, 6, 8, 12], 64, 8),
            vec![Some(14), Some(13), Some(11), Some(7)]
        );
    }

    #[test]
    fn light_crosses_section_borders_inside_the_chunk() {
        let lit = edit(vec![chunk_at(0, 0)], 8, 79, 8, GLOWSTONE, 10_000);
        assert_eq!(level(&lit, 8, 80, 8), Some(14), "next section up");
        assert_eq!(level(&lit, 8, 78, 8), Some(14), "next section down");
    }

    #[test]
    fn an_edited_cell_becomes_an_array_and_a_mask_bit() {
        let lit = edit(vec![chunk_at(0, 0)], 4, 64, 8, GLOWSTONE, 10_000);
        let chunk = only_chunk(&lit, 0, 0);
        assert!(
            bit_set(&chunk.light.block_mask, 9),
            "section slot 8 → bit 9"
        );
        assert!(
            !bit_set(&chunk.light.empty_block_mask, 9),
            "a lit section is not reported empty"
        );
    }

    #[test]
    fn a_cell_outside_the_payload_has_no_job() {
        let chunk = chunk_at(0, 0);
        let base = world(vec![chunk_at(0, 0)]);
        assert!(after_edit(base, chunk, &props(), 8, 400, 8).is_none());
        assert!(block_light_at(&chunk_at(0, 0), 8, 400, 8).is_none());
    }

    #[test]
    fn light_crosses_the_x_border_into_the_next_chunk() {
        let lit = edit(
            vec![chunk_at(0, 0), chunk_at(1, 0)],
            14,
            64,
            8,
            GLOWSTONE,
            10_000,
        );
        assert_eq!(level(&lit, 15, 64, 8), Some(14));
        assert_eq!(level(&lit, 16, 64, 8), Some(13), "inside chunk (1, 0)");
        assert_eq!(level(&lit, 17, 64, 8), Some(12));
        assert!(
            lit.chunk(1, 0).is_some(),
            "the written neighbour is in the working set"
        );
    }

    #[test]
    fn light_crosses_the_z_border_into_the_next_chunk() {
        let lit = edit(
            vec![chunk_at(0, 0), chunk_at(0, 1)],
            8,
            64,
            14,
            GLOWSTONE,
            10_000,
        );
        assert_eq!(level(&lit, 8, 64, 15), Some(14));
        assert_eq!(level(&lit, 8, 64, 16), Some(13), "inside chunk (0, 1)");
    }

    #[test]
    fn light_reaches_the_diagonal_corner_chunk() {
        let lit = edit(
            vec![
                chunk_at(0, 0),
                chunk_at(1, 0),
                chunk_at(0, 1),
                chunk_at(1, 1),
            ],
            14,
            64,
            14,
            GLOWSTONE,
            10_000,
        );
        assert_eq!(level(&lit, 15, 64, 15), Some(13));
        assert_eq!(level(&lit, 16, 64, 15), Some(12));
        assert_eq!(level(&lit, 15, 64, 16), Some(12));
        assert_eq!(level(&lit, 16, 64, 16), Some(11), "the diagonal chunk");
    }

    #[test]
    fn an_opaque_shell_keeps_the_light_out_of_the_neighbour() {
        let mut sealed = chunk_at(0, 0);
        for (dx, dy, dz) in [
            (-1, 0, 0),
            (1, 0, 0),
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
        ] {
            put(&mut sealed, 14 + dx, 64 + dy, 8 + dz, STONE);
        }
        let lit = edit(vec![sealed, chunk_at(1, 0)], 14, 64, 8, GLOWSTONE, 10_000);
        assert_eq!(level(&lit, 14, 64, 8), Some(15), "the sealed source");
        assert_eq!(
            level(&lit, 16, 64, 8),
            Some(0),
            "the opaque shell stops the border"
        );
    }

    #[test]
    fn two_sources_take_the_maximum_not_the_sum() {
        let mut left = chunk_at(0, 0);
        put(&mut left, 14, 64, 8, GLOWSTONE);
        let mut right = chunk_at(1, 0);
        put(&mut right, 16, 64, 8, GLOWSTONE);
        let base = world(vec![chunk_at(0, 0), chunk_at(1, 0)]);
        let mut job = LightJob::new(base);
        job.seed_full_chunk(left, &props());
        job.seed_full_chunk(right, &props());
        let lit = finish(job, 10_000);
        assert_eq!(level(&lit, 15, 64, 8), Some(14));
        assert_eq!(level(&lit, 13, 64, 8), Some(14));
        assert_eq!(level(&lit, 16, 64, 8), Some(15));
        assert_eq!(level(&lit, 17, 64, 8), Some(14));
    }

    #[test]
    fn breaking_a_source_on_the_border_clears_both_chunks() {
        let lit = edit(
            vec![chunk_at(0, 0), chunk_at(1, 0)],
            15,
            64,
            8,
            GLOWSTONE,
            10_000,
        );
        assert_eq!(level(&lit, 14, 64, 8), Some(14));
        assert_eq!(level(&lit, 16, 64, 8), Some(14));
        let cleared = edit(
            vec![
                only_chunk(&lit, 0, 0).clone(),
                only_chunk(&lit, 1, 0).clone(),
            ],
            15,
            64,
            8,
            AIR,
            10_000,
        );
        assert_eq!(level(&cleared, 15, 64, 8), Some(0));
        assert_eq!(level(&cleared, 14, 64, 8), Some(0));
        assert_eq!(
            level(&cleared, 16, 64, 8),
            Some(0),
            "the neighbour clears too"
        );
    }

    #[test]
    fn the_edge_of_the_ready_zone_is_marked_not_crossed() {
        let lit = edit(vec![chunk_at(0, 0)], 15, 64, 8, GLOWSTONE, 10_000);
        assert_eq!(level(&lit, 14, 64, 8), Some(14));
        assert!(lit.edge_hits() > 0, "the missing neighbour is marked");
        assert!(lit.chunk(1, 0).is_none(), "no payload outside the zone");
    }
}
