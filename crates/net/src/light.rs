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
//! `max(1, dampening)` per step and starts at the state's `emission`. Sky
//! light (stage 2, Шаг 34c) is seeded from the world top at level 15 and
//! keeps 15 while it goes **down** into a state that propagates sky; every
//! other step loses `max(1, dampening)` too. The propagation is the classic
//! two-queue removal/addition walk:
//!
//! * removal clears every cell that was lit through the edited cell and
//!   collects the brighter border as re-light seeds (a cleared source is
//!   re-seeded at its own emission);
//! * addition grows light back from the new emission, the collected border
//!   and (when nothing was removed) the lit neighbours of the opened cell.
//!
//! **Sky downward.** A 15-column keeps its level through sky-propagating
//! states, so a roof placed over it does not clear the cells below with the
//! strict `<` rule of block light: sky removal clears the cell **directly
//! below** at an equal level as well. A real lateral source re-adds it in the
//! same job, so this only removes the vertical support the roof took away.
//!
//! **Cross-chunk (Шаг 33b).** A job holds the immutable snapshot it started
//! from plus a working set of the chunks it edits. The walk is in world
//! coordinates, so it crosses the four side borders; vertical borders were
//! already inside one chunk. A chunk that is only read is taken from the
//! snapshot; the first write promotes it into the working set. A neighbour
//! that is not in the snapshot at all is the edge of the ready zone: the walk
//! stops there and counts an `edge_hits` marker.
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
    /// Cells whose block-light or sky-light nibble changed.
    pub changed: usize,
    /// Cells whose sky-light nibble changed (a subset of `changed`).
    pub sky_changed: usize,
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
    remove_sky: VecDeque<Pos>,
    add_sky: VecDeque<Pos>,
    changed: usize,
    sky_changed: usize,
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
            remove_sky: VecDeque::new(),
            add_sky: VecDeque::new(),
            changed: 0,
            sky_changed: 0,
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

    /// The pre-job payload of one chunk, used as the light baseline when a
    /// changed chunk is recorded for the world save (Шаг 34c.4).
    pub fn base_chunk(&self, chunk_x: i32, chunk_z: i32) -> Option<&LevelChunkWithLight> {
        let position = self.base.position(chunk_x, chunk_z)?;
        self.base.chunks().get(position).map(|chunk| chunk.as_ref())
    }

    /// Whether both queues are empty: no further step will change light.
    pub fn done(&self) -> bool {
        self.remove.is_empty()
            && self.add.is_empty()
            && self.remove_sky.is_empty()
            && self.add_sky.is_empty()
    }

    /// Cells whose light this job changed so far.
    pub fn changed(&self) -> usize {
        self.changed
    }

    /// Cells whose sky light this job changed so far.
    pub fn sky_changed(&self) -> usize {
        self.sky_changed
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
            } else if let Some(pos) = self.remove_sky.pop_front() {
                run.cells += 1;
                let changed = self.step_remove_sky(props, pos);
                run.changed += changed;
                run.sky_changed += changed;
            } else if let Some(pos) = self.add_sky.pop_front() {
                run.cells += 1;
                let changed = self.step_add_sky(props, pos);
                run.changed += changed;
                run.sky_changed += changed;
            } else {
                break;
            }
        }
        self.changed += run.changed;
        self.sky_changed += run.sky_changed;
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
        for array in &mut chunk.light.sky_arrays {
            array.fill(0);
        }
        // A full relight starts from darkness. A sky slot in neither mask reads
        // as the open sky (15), so mark it explicitly empty before the walk
        // seeds the top; otherwise the untouched cells would look already lit.
        for slot in 0..chunk.sections.len().min(LIGHT_SECTIONS) {
            let bit = slot + 1;
            if !bit_set(&chunk.light.sky_mask, bit) && !bit_set(&chunk.light.empty_sky_mask, bit) {
                set_mask_bit(&mut chunk.light.empty_sky_mask, bit);
            }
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
        // Sky (Шаг 34c.2): the world top above y=319 is 15 everywhere, so one
        // seed per column at the top cell is enough. The walk applies the
        // downward rule and spreads sideways into caves and under overhangs.
        let mut sky_seeds: Vec<(i32, i32, i32, u8)> = Vec::new();
        if let Some(top_slot) = chunk.sections.len().checked_sub(1) {
            let top_y = (crate::store::MIN_SECTION_Y + top_slot as i32) * 16 + 15;
            for local_x in 0..16_i32 {
                for local_z in 0..16_i32 {
                    let Some(section) = chunk.sections.get(top_slot) else {
                        continue;
                    };
                    let Some(state) = container_state(
                        &section.blocks,
                        crate::store::cell_index(local_x, top_y, local_z),
                    ) else {
                        continue;
                    };
                    if !props.permeable(state).unwrap_or(false) {
                        continue;
                    }
                    let level = sky_seed_level(props, state);
                    if level > 0 {
                        sky_seeds.push((local_x, top_y, local_z, level));
                    }
                }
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
        for (local_x, y, local_z, level) in sky_seeds {
            let x = chunk_x * 16 + local_x;
            let z = chunk_z * 16 + local_z;
            self.set_sky_light_at(x, y, z, level);
            self.changed += 1;
            self.sky_changed += 1;
            self.add_sky.push_back(Pos::new(x, y, z, level));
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
        let old_sky = sky_light_nibble(&chunk.light, slot, cell);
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
        // Sky (Шаг 34c.2): the same two-queue shape, with no emission. The
        // payload still holds the pre-edit nibble, so the old contribution is
        // removed; an opened dark cell pulls light in from its neighbours.
        if old_sky > 0 {
            self.set_sky_light_at(x, y, z, 0);
            self.changed += 1;
            self.sky_changed += 1;
            self.remove_sky.push_back(Pos::new(x, y, z, old_sky));
        } else {
            for (nx, ny, nz) in neighbours(Pos::new(x, y, z, 0)) {
                if let Some(level) = self.sky_light_at(nx, ny, nz) {
                    if level > 0 {
                        self.add_sky.push_back(Pos::new(nx, ny, nz, level));
                    }
                }
            }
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
            let loss = props.dampening(state).unwrap_or(15).max(1);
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

    /// One sky removal step. Unlike block light, the cell **directly below**
    /// is cleared at an equal level too: a 15-column supports the cell below
    /// through the downward shortcut, so a roof over it takes that support
    /// away even though both nibbles are 15 (see the module docs).
    fn step_remove_sky(&mut self, _props: &LightProps, pos: Pos) -> usize {
        let mut changed = 0;
        for (dx, dy, dz) in OFFSETS {
            let (x, y, z) = (pos.x + dx, pos.y + dy, pos.z + dz);
            if section_index(y).is_err() {
                continue;
            }
            let Some(level) = self.sky_light_at(x, y, z) else {
                self.edge_hits += 1;
                continue;
            };
            if level == 0 {
                continue;
            }
            let clears = if dy == -1 {
                level <= pos.level
            } else {
                level < pos.level
            };
            if clears {
                self.set_sky_light_at(x, y, z, 0);
                changed += 1;
                self.remove_sky.push_back(Pos::new(x, y, z, level));
            } else {
                // The border keeps its level; it becomes a new seed.
                self.add_sky.push_back(Pos::new(x, y, z, level));
            }
        }
        changed
    }

    /// One sky addition step. Straight down from level 15 through a state
    /// that propagates sky keeps 15 (the vanilla downward shortcut); every
    /// other step loses `max(1, dampening)`.
    fn step_add_sky(&mut self, props: &LightProps, pos: Pos) -> usize {
        let mut changed = 0;
        for (dx, dy, dz) in OFFSETS {
            let (x, y, z) = (pos.x + dx, pos.y + dy, pos.z + dz);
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
            let loss = if dy == -1 && pos.level == 15 && propagates_sky(props, state) {
                0
            } else {
                props.dampening(state).unwrap_or(15).max(1)
            };
            let target = pos.level.saturating_sub(loss);
            if target > self.sky_light_at(x, y, z).unwrap_or(0) {
                self.set_sky_light_at(x, y, z, target);
                changed += 1;
                if target > 1 {
                    self.add_sky.push_back(Pos::new(x, y, z, target));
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

    fn sky_light_at(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        let slot = section_index(y).ok()?;
        let chunk = self.chunk_payload(x >> 4, z >> 4)?;
        if slot >= chunk.sections.len() {
            return None;
        }
        Some(sky_light_nibble(&chunk.light, slot, cell_index(x, y, z)))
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

    fn set_sky_light_at(&mut self, x: i32, y: i32, z: i32, value: u8) {
        let Ok(slot) = section_index(y) else {
            return;
        };
        let Some(chunk) = self.chunk_mut(x >> 4, z >> 4) else {
            return;
        };
        if slot >= chunk.sections.len() {
            return;
        }
        set_sky_light_nibble(&mut chunk.light, slot, cell_index(x, y, z), value);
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

/// Sections one chunk payload's light block covers: Y −4..19 (Шаг 34c.4).
pub const LIGHT_SECTIONS: usize = 24;

/// The calculated light of one chunk, independent of the wire masks.
///
/// Both layers are flat `LIGHT_SECTIONS × LIGHT_ARRAY_BYTES` nibble arrays in
/// section order, so the world save can store exactly what the running
/// engine computed (Шаг 34b/34c.4). The wire masks depend on the engine top
/// and are rebuilt from the template when the arrays are applied back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkLight {
    /// Block-light nibbles, one 2048-byte section after another.
    block: Vec<u8>,
    /// Sky-light nibbles, in the same layout.
    sky: Vec<u8>,
}

impl ChunkLight {
    /// An all-zero light block.
    pub fn zeroed() -> Self {
        Self {
            block: vec![0; LIGHT_SECTIONS * LIGHT_ARRAY_BYTES],
            sky: vec![0; LIGHT_SECTIONS * LIGHT_ARRAY_BYTES],
        }
    }

    /// Builds a light block from two flat arrays, or `None` when their length
    /// is not [`LIGHT_SECTIONS`] × [`LIGHT_ARRAY_BYTES`].
    pub fn from_flat(block: Vec<u8>, sky: Vec<u8>) -> Option<Self> {
        let expected = LIGHT_SECTIONS * LIGHT_ARRAY_BYTES;
        if block.len() == expected && sky.len() == expected {
            Some(Self { block, sky })
        } else {
            None
        }
    }

    /// Block-light bytes of one section.
    pub fn block_slot(&self, slot: usize) -> &[u8] {
        &self.block[slot * LIGHT_ARRAY_BYTES..][..LIGHT_ARRAY_BYTES]
    }

    /// Sky-light bytes of one section.
    pub fn sky_slot(&self, slot: usize) -> &[u8] {
        &self.sky[slot * LIGHT_ARRAY_BYTES..][..LIGHT_ARRAY_BYTES]
    }

    /// Reads every section's arrays out of a chunk payload.
    pub fn from_chunk(chunk: &LevelChunkWithLight) -> Self {
        let mut out = Self::zeroed();
        let slots = chunk.sections.len().min(LIGHT_SECTIONS);
        for slot in 0..slots {
            copy_slot(
                &chunk.light.block_mask,
                &chunk.light.block_arrays,
                &chunk.light.empty_block_mask,
                slot,
                &mut out.block[slot * LIGHT_ARRAY_BYTES..][..LIGHT_ARRAY_BYTES],
                0,
            );
            copy_slot(
                &chunk.light.sky_mask,
                &chunk.light.sky_arrays,
                &chunk.light.empty_sky_mask,
                slot,
                &mut out.sky[slot * LIGHT_ARRAY_BYTES..][..LIGHT_ARRAY_BYTES],
                15,
            );
        }
        out
    }

    /// Writes both layers back into a payload, leaving the template's empty
    /// masks (the engine's top range) alone for zero sections.
    pub fn apply_to(&self, light: &mut LightData) {
        apply_layer(
            &mut light.block_mask,
            &mut light.block_arrays,
            &mut light.empty_block_mask,
            &self.block,
            0,
        );
        apply_layer(
            &mut light.sky_mask,
            &mut light.sky_arrays,
            &mut light.empty_sky_mask,
            &self.sky,
            15,
        );
    }

    /// Whether both layers are all zero.
    pub fn is_zero(&self) -> bool {
        self.block.iter().all(|byte| *byte == 0) && self.sky.iter().all(|byte| *byte == 0)
    }
}

/// Copies one section's nibble array out of a masked array list.
///
/// `missing` is the level of a slot that is in neither mask: block light 0, and
/// sky light 15 (the open sky above the chunk's light engine top). Such a slot
/// takes `missing`; an explicitly empty one stays 0 (the output is zeroed).
fn copy_slot(
    mask: &[u8],
    arrays: &[Vec<u8>],
    empty: &[u8],
    slot: usize,
    out: &mut [u8],
    missing: u8,
) {
    let bit = slot + 1;
    if !bit_set(mask, bit) {
        if !bit_set(empty, bit) {
            // Both cells of a byte read `missing`, so the packed byte is
            // `missing * 0x11` (0x00 for block light, 0xFF for open sky).
            out.fill(missing * 0x11);
        }
        return;
    }
    let index = array_index(mask, bit);
    let Some(array) = arrays.get(index) else {
        return;
    };
    let copy = array.len().min(out.len());
    out[..copy].copy_from_slice(&array[..copy]);
}

/// Replaces a whole layer's arrays in a payload, one section at a time.
///
/// `rest` is the level a slot in neither mask reads (0 for block light, 15 for
/// the open sky above the engine top). Such a slot keeps its compact "missing"
/// form while its calculated data equals `rest`, and an all-zero section
/// becomes explicitly empty, so a reload reads the same light without writing
/// a 2048-byte array into the payload.
fn apply_layer(
    mask: &mut Vec<u8>,
    arrays: &mut Vec<Vec<u8>>,
    empty: &mut Vec<u8>,
    data: &[u8],
    rest: u8,
) {
    let rest_byte = rest * 0x11;
    for slot in 0..LIGHT_SECTIONS {
        let bit = slot + 1;
        let bytes = &data[slot * LIGHT_ARRAY_BYTES..][..LIGHT_ARRAY_BYTES];
        let all_zero = bytes.iter().all(|byte| *byte == 0);
        let all_rest = bytes.iter().all(|byte| *byte == rest_byte);
        if !bit_set(mask, bit) {
            // Reads `rest` while missing and 0 while explicitly empty.
            if all_zero {
                if rest != 0 && !bit_set(empty, bit) {
                    set_mask_bit(empty, bit);
                }
                continue;
            }
            if all_rest {
                clear_mask_bit(empty, bit);
                continue;
            }
            let index = array_index(mask, bit);
            set_mask_bit(mask, bit);
            clear_mask_bit(empty, bit);
            arrays.insert(index, bytes.to_vec());
            continue;
        }
        if all_zero {
            remove_slot(mask, arrays, bit);
            set_mask_bit(empty, bit);
            continue;
        }
        let index = array_index(mask, bit);
        if let Some(array) = arrays.get_mut(index) {
            array.copy_from_slice(bytes);
        }
    }
}

/// Drops one section's array and mask bit after it became all zero.
fn remove_slot(mask: &mut [u8], arrays: &mut Vec<Vec<u8>>, bit: usize) {
    if !bit_set(mask, bit) {
        return;
    }
    let index = array_index(mask, bit);
    clear_mask_bit(mask, bit);
    if index < arrays.len() {
        arrays.remove(index);
    }
}

/// The block-light nibble at one section cell; 0 when the section carries no
/// array (block light is dark above the terrain).
fn block_light_nibble(light: &LightData, slot: usize, cell: usize) -> u8 {
    let bit = slot + 1;
    if !bit_set(&light.block_mask, bit) {
        return 0;
    }
    array_nibble(&light.block_mask, &light.block_arrays, bit, cell)
}

/// The sky nibble at one section cell.
///
/// A section in neither wire mask was never sent: above the chunk's light
/// engine top the real light is the open sky, level 15. Reading it as 0 (the
/// old rule) made an edit above the template terrain start from darkness and
/// pull sky sideways from the in-range neighbours (step 34c.5). A section with
/// the empty bit set is genuinely dark (solid or a covered cave).
fn sky_light_nibble(light: &LightData, slot: usize, cell: usize) -> u8 {
    let bit = slot + 1;
    if bit_set(&light.sky_mask, bit) {
        array_nibble(&light.sky_mask, &light.sky_arrays, bit, cell)
    } else if bit_set(&light.empty_sky_mask, bit) {
        0
    } else {
        15
    }
}

/// The 2048 nibble bytes of one section's effective block light (Шаг 76c).
///
/// The world snapshot stores the same per-section arrays the disk carries; the
/// server reads them through the light engine so a section the wire omits
/// follows the engine's rule (dark below the terrain for block light, open sky
/// above it for sky light) instead of becoming an accidental zero.
pub fn block_light_bytes(chunk: &LevelChunkWithLight, slot: usize) -> Vec<u8> {
    nibble_bytes(chunk, slot, false)
}

/// The 2048 nibble bytes of one section's effective sky light (Шаг 76c).
pub fn sky_light_bytes(chunk: &LevelChunkWithLight, slot: usize) -> Vec<u8> {
    nibble_bytes(chunk, slot, true)
}

/// Packs the 4096 nibbles of one section into 2048 bytes.
fn nibble_bytes(chunk: &LevelChunkWithLight, slot: usize, sky: bool) -> Vec<u8> {
    let mut bytes = vec![0u8; LIGHT_ARRAY_BYTES];
    for cell in 0..4096 {
        let nibble = if sky {
            sky_light_nibble(&chunk.light, slot, cell)
        } else {
            block_light_nibble(&chunk.light, slot, cell)
        };
        bytes[cell >> 1] |= nibble << (((cell & 1) as u8) * 4);
    }
    bytes
}

/// The nibble of `bit`/`cell` in the array list of a mask whose bit is set.
fn array_nibble(mask: &[u8], arrays: &[Vec<u8>], bit: usize, cell: usize) -> u8 {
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
        0,
    );
}

/// Writes one sky-light nibble. A section in neither mask holds the open-sky
/// value 15, so materialising it fills 15 first: writing 0 into it (a roof)
/// keeps its untouched cells at 15, and an untouched 15 write is a no-op.
/// Visible to the store tests so they can build a payload with stored sky light
/// without a world.
pub(crate) fn set_sky_light_nibble(light: &mut LightData, slot: usize, cell: usize, value: u8) {
    set_nibble(
        &mut light.sky_mask,
        &mut light.sky_arrays,
        &mut light.empty_sky_mask,
        slot,
        cell,
        value,
        15,
    );
}

fn set_nibble(
    mask: &mut Vec<u8>,
    arrays: &mut Vec<Vec<u8>>,
    empty_mask: &mut [u8],
    slot: usize,
    cell: usize,
    value: u8,
    missing: u8,
) {
    let bit = slot + 1;
    if !bit_set(mask, bit) {
        // The section has no array yet. `missing` is the level every cell of it
        // currently holds (0 for block light, 15 for the open sky above the
        // engine top). A write of that same level leaves the section as it is.
        let current = if bit_set(empty_mask, bit) { 0 } else { missing };
        if value == current {
            return;
        }
        let index = array_index(mask, bit);
        set_mask_bit(mask, bit);
        clear_mask_bit(empty_mask, bit);
        // Both nibbles of every byte hold `current`, so the packed byte is
        // `current * 0x11` (0x00 for block light, 0xFF for open sky).
        arrays.insert(index, vec![current * 0x11; LIGHT_ARRAY_BYTES]);
    }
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

/// The six axial direction offsets shared by the sky walk.
const OFFSETS: [(i32, i32, i32); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
];

/// Whether a column of `state` stays fully open to the sky.
///
/// The report writes `propagatesSky` for every state; a report without it
/// (an old fixture) falls back to the report's own invariant
/// `propagatesSky == (dampening == 0)`.
fn propagates_sky(props: &LightProps, state: i32) -> bool {
    props
        .propagates_sky(state)
        .unwrap_or_else(|| props.dampening(state) == Some(0))
}

/// The level a top-of-world cell holds: 15 for a sky-propagating state,
/// otherwise 15 minus its first downward step.
fn sky_seed_level(props: &LightProps, state: i32) -> u8 {
    if propagates_sky(props, state) {
        15
    } else {
        15_u8.saturating_sub(props.dampening(state).unwrap_or(15).max(1))
    }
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
    const WATER: i32 = 3;
    const LEAVES: i32 = 4;
    const GLASS: i32 = 5;
    const ICE: i32 = 6;

    fn blocks() -> BlockStates {
        let report = r#"{
            "minecraft:air": {"states": [{"id": 0, "default": true}]},
            "minecraft:stone": {"states": [{"id": 1, "default": true}]},
            "minecraft:glowstone": {"states": [{"id": 2, "default": true}]},
            "minecraft:water": {"states": [{"id": 3, "default": true}]},
            "minecraft:oak_leaves": {"states": [{"id": 4, "default": true}]},
            "minecraft:glass": {"states": [{"id": 5, "default": true}]},
            "minecraft:ice": {"states": [{"id": 6, "default": true}]}
        }"#;
        BlockStates::parse(report, "test".to_owned()).expect("valid blocks report")
    }

    fn props() -> LightProps {
        let report = r#"{"statesById": {
            "0": {"emission": 0, "dampening": 0, "permeable": true, "propagatesSky": true},
            "1": {"emission": 0, "dampening": 15, "permeable": false, "propagatesSky": false},
            "2": {"emission": 15, "dampening": 15, "permeable": false, "propagatesSky": false},
            "3": {"emission": 0, "dampening": 1, "permeable": true, "propagatesSky": false},
            "4": {"emission": 0, "dampening": 1, "permeable": true, "propagatesSky": false},
            "5": {"emission": 0, "dampening": 0, "permeable": true, "propagatesSky": true},
            "6": {"emission": 0, "dampening": 1, "permeable": true, "propagatesSky": false}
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

    /// The sky light a job left at a world cell.
    fn sky(job: &LightJob, x: i32, y: i32, z: i32) -> Option<u8> {
        job.chunk_payload(x >> 4, z >> 4)
            .and_then(|chunk| sky_light_at(chunk, x, y, z))
    }

    /// A chunk carrying `edits` as its block state, fully relit.
    fn relit(
        mut chunk: LevelChunkWithLight,
        edits: &[(i32, i32, i32, i32)],
        budget: usize,
    ) -> LightJob {
        for &(x, y, z, state) in edits {
            put(&mut chunk, x, y, z, state);
        }
        let base = world(vec![chunk_at(chunk.chunk_x, chunk.chunk_z)]);
        finish(full_relight(base, chunk, &props()), budget)
    }

    #[test]
    fn an_open_column_is_fifteen_to_the_bottom() {
        let lit = relit(chunk_at(0, 0), &[(8, 200, 8, STONE)], 1_000_000);
        assert_eq!(sky(&lit, 8, 319, 8), Some(15), "the world top");
        assert_eq!(sky(&lit, 8, 201, 8), Some(15), "above the platform");
        assert_eq!(sky(&lit, 8, 200, 8), Some(0), "the platform itself");
    }

    #[test]
    fn a_roof_takes_the_column_under_it_down_to_the_side_level() {
        // The equal-level downward support of a 15-column must be removed,
        // otherwise the cell under the roof would stay 15 (live S27b A).
        let open = relit(chunk_at(0, 0), &[], 1_000_000);
        let covered = edit(
            vec![only_chunk(&open, 0, 0).clone()],
            8,
            202,
            8,
            STONE,
            1_000_000,
        );
        assert_eq!(sky(&covered, 8, 202, 8), Some(0), "the roof");
        assert_eq!(
            sky(&covered, 8, 201, 8),
            Some(14),
            "lateral 15 through one step"
        );
        assert_eq!(sky(&covered, 8, 203, 8), Some(15), "above the roof");

        let opened = edit(
            vec![only_chunk(&covered, 0, 0).clone()],
            8,
            202,
            8,
            AIR,
            1_000_000,
        );
        assert_eq!(sky(&opened, 8, 201, 8), Some(15), "the column is back");
    }

    /// Шаг 34c.5 regression: a template chunk carries no sky array for the
    /// sections above its engine top (the world in the live run does exactly
    /// that). Those slots read as the open sky, so an edit up there must not
    /// start from darkness and pull sky sideways (the live gradient).
    #[test]
    fn an_edit_in_a_chunk_without_stored_sky_arrays_starts_from_the_open_sky() {
        let base = chunk_at(0, 0);
        assert_eq!(
            sky_light_at(&base, 8, 250, 8),
            Some(15),
            "a slot in neither mask is open sky"
        );
        let covered = edit(vec![base], 8, 202, 8, STONE, 1_000_000);
        assert_eq!(sky(&covered, 8, 202, 8), Some(0), "the roof");
        assert_eq!(sky(&covered, 8, 201, 8), Some(14), "lateral 15");
        assert_eq!(sky(&covered, 8, 203, 8), Some(15), "above the roof");
    }

    #[test]
    fn a_section_marked_empty_reads_dark_not_open() {
        let mut chunk = chunk_at(0, 0);
        set_mask_bit(&mut chunk.light.empty_sky_mask, 13);
        assert_eq!(sky_light_at(&chunk, 8, 130, 8), Some(0), "explicitly empty");
        assert_eq!(
            sky_light_at(&chunk, 8, 146, 8),
            Some(15),
            "the next slot is still missing"
        );
    }

    #[test]
    fn a_roof_written_into_a_missing_sky_section_keeps_the_rest_open() {
        let mut chunk = chunk_at(0, 0);
        set_sky_light_nibble(&mut chunk.light, 12, cell_index(8, 130, 8), 0);
        assert_eq!(sky_light_at(&chunk, 8, 130, 8), Some(0));
        assert_eq!(sky_light_at(&chunk, 8, 131, 8), Some(15));
        assert_eq!(sky_light_at(&chunk, 8, 130, 9), Some(15));
        // The materialised section fills both nibbles of every byte with the
        // missing level, so an odd in-section index stays 15 too (34c.5: the
        // live a_above=14 came from filling 0x0F instead of 0xFF).
        assert_eq!(sky_light_at(&chunk, 8, 130, 7), Some(15));
        assert_eq!(sky_light_at(&chunk, 7, 130, 8), Some(15));
    }

    #[test]
    fn an_open_chunk_round_trips_without_materialising_sky_arrays() {
        let mut chunk = chunk_at(0, 0);
        let light = ChunkLight::from_chunk(&chunk);
        assert_eq!(light.sky_slot(12)[0], 0xFF, "missing reads as open sky");
        light.apply_to(&mut chunk.light);
        assert!(chunk.light.sky_mask.is_empty(), "no sky arrays appear");
        assert!(chunk.light.empty_sky_mask.is_empty());
        assert_eq!(sky_light_at(&chunk, 8, 250, 8), Some(15));
    }

    #[test]
    fn a_shaft_carries_fifteen_to_the_cells_below() {
        let mut edits = Vec::new();
        for x in 6..=10 {
            for z in 6..=10 {
                if (x, z) != (8, 8) {
                    edits.push((x, 202, z, STONE));
                }
            }
        }
        let lit = relit(chunk_at(0, 0), &edits, 1_000_000);
        assert_eq!(sky(&lit, 8, 202, 8), Some(15), "the shaft cell");
        assert_eq!(sky(&lit, 8, 201, 8), Some(15), "straight down");
        assert_eq!(sky(&lit, 8, 150, 8), Some(15), "to the chunk bottom");
        assert_eq!(sky(&lit, 9, 201, 8), Some(14), "one step from the shaft");
    }

    #[test]
    fn a_side_opening_falls_off_like_the_vanilla_s27b_values() {
        // Chamber C: floor y=200, air y=201 x=2..10 z=2..4, roof y=202
        // x=1..10, west wall x=1 and side walls z=1/5; east x=11 is open.
        let mut edits = Vec::new();
        for x in 1..=11 {
            for z in 1..=5 {
                edits.push((x, 200, z, STONE));
            }
        }
        for x in 1..=10 {
            for z in 1..=5 {
                edits.push((x, 202, z, STONE));
            }
        }
        for z in 1..=5 {
            edits.push((1, 201, z, STONE));
        }
        for x in 1..=10 {
            edits.push((x, 201, 1, STONE));
            edits.push((x, 201, 5, STONE));
        }
        let lit = relit(chunk_at(0, 0), &edits, 1_000_000);
        assert_eq!(sky(&lit, 11, 201, 3), Some(15), "the opening");
        assert_eq!(sky(&lit, 10, 201, 3), Some(14), "c_1");
        assert_eq!(sky(&lit, 9, 201, 3), Some(13), "c_2");
        assert_eq!(sky(&lit, 7, 201, 3), Some(11), "c_4");
        assert_eq!(sky(&lit, 5, 201, 3), Some(9), "c_6");
        assert_eq!(sky(&lit, 3, 201, 3), Some(7), "c_8");
    }

    #[test]
    fn a_water_column_falls_off_by_one_per_cell() {
        // The D chamber: a 3x3 stone tube with water in the centre at y=201..204.
        let mut edits = Vec::new();
        for y in 200..=204 {
            for x in 7..=9 {
                for z in 7..=9 {
                    edits.push((x, y, z, STONE));
                }
            }
            if y >= 201 {
                edits.push((8, y, 8, WATER));
            }
        }
        let lit = relit(chunk_at(0, 0), &edits, 1_000_000);
        assert_eq!(sky(&lit, 8, 201, 8), Some(11));
        assert_eq!(sky(&lit, 8, 202, 8), Some(12));
        assert_eq!(sky(&lit, 8, 203, 8), Some(13));
        assert_eq!(sky(&lit, 8, 204, 8), Some(14));
        assert_eq!(sky(&lit, 8, 205, 8), Some(15));
    }

    #[test]
    fn leaves_and_ice_lose_one_at_the_first_cell_and_one_below() {
        // The D chamber: only the centre column is open, so the side light of
        // the open air cannot hide the vertical falloff.
        fn capped(centre: i32) -> LightJob {
            let mut edits = Vec::new();
            for x in 7..=9 {
                for z in 7..=9 {
                    edits.push((x, 202, z, STONE));
                }
            }
            for (x, z) in [(7, 8), (9, 8), (8, 7), (8, 9)] {
                edits.push((x, 201, z, STONE));
            }
            edits.push((8, 202, 8, centre));
            relit(chunk_at(0, 0), &edits, 1_000_000)
        }

        let leaves = capped(LEAVES);
        assert_eq!(sky(&leaves, 8, 202, 8), Some(14));
        assert_eq!(sky(&leaves, 8, 201, 8), Some(13));

        let ice = capped(ICE);
        assert_eq!(sky(&ice, 8, 202, 8), Some(14));
        assert_eq!(sky(&ice, 8, 201, 8), Some(13));

        let glass = capped(GLASS);
        assert_eq!(sky(&glass, 8, 202, 8), Some(15), "glass keeps the column");
        assert_eq!(sky(&glass, 8, 201, 8), Some(15));
    }

    #[test]
    fn sky_crosses_the_chunk_border_into_a_neighbour() {
        // A roof over both chunks with one hole in the second chunk: the dark
        // cells of chunk (0, 0) are lit only through the border.
        let mut left = chunk_at(0, 0);
        let mut right = chunk_at(1, 0);
        for x in 10..=15 {
            for z in 6..=10 {
                put(&mut left, x, 202, z, STONE);
            }
        }
        for x in 16..=20 {
            for z in 6..=10 {
                if (x, z) != (16, 8) {
                    put(&mut right, x, 202, z, STONE);
                }
            }
        }
        let base = world(vec![chunk_at(0, 0), chunk_at(1, 0)]);
        let mut job = full_relight(Arc::clone(&base), left, &props());
        job.seed_full_chunk(right, &props());
        let lit = finish(job, 1_000_000);
        assert_eq!(sky(&lit, 16, 202, 8), Some(15), "the hole");
        assert_eq!(sky(&lit, 15, 201, 8), Some(14), "one step across");
        assert_eq!(sky(&lit, 14, 201, 8), Some(13), "two steps across");
        assert!(lit.chunk(0, 0).is_some(), "the border wrote chunk (0, 0)");
    }

    #[test]
    fn a_tiny_sky_budget_gives_the_same_final_sky() {
        let one = relit(chunk_at(0, 0), &[(8, 200, 8, STONE)], 1);
        let many = relit(chunk_at(0, 0), &[(8, 200, 8, STONE)], 1_000_000);
        assert_eq!(sky(&one, 8, 201, 8), sky(&many, 8, 201, 8));
        assert_eq!(sky(&one, 8, 319, 8), sky(&many, 8, 319, 8));
    }
}
