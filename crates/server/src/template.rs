//! The saved world behind the loader: id tables and the batch reader.
//!
//! Two things live here: [`WireTables`], the [`world::WireRefs`] lookups
//! binding stored palette names to the numeric ids of the wire, and
//! [`TemplateWorld`], the [`net::ChunkSource`] that turns the region files
//! of a world save into `level_chunk_with_light` payloads on the loader
//! pool (`net::loader`). Both are built once at startup by `run`; nothing
//! here is shared mutably with a connection.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use data::{BlockStates, CollisionShapes, GameData, LightProps, RegistryIds};
use net::chunks::ReadyChunks;
use net::loader::LoadError;
use net::store::{ChunkStore, SavedChunk};
use protocol::LevelChunkWithLight;
use tracing::{debug, info, warn};
use world::{Chunk, ChunkNotReady, StoredChunk};

/// Registry whose position defines a block entity type id.
const BLOCK_ENTITY_REGISTRY: &str = "minecraft:block_entity_type";

/// Registry whose packet position defines a biome id.
const BIOME_REGISTRY: &str = "minecraft:worldgen/biome";

/// The three report lookups [`world::WireRefs`] asks for, bound to the
/// data of the user's game copy.
///
/// Sources of the ids (step 3.3c, decided in `docs/PROGRESS.md`):
/// block states from `reports/blocks.json`, block entity types from
/// `reports/registries.json`, biome ids from the index in the
/// `minecraft:worldgen/biome` registry of the loaded game data (the
/// Registry Data packet numbers entries by their position).
pub struct WireTables {
    /// Block name (+properties) → state id (`blocks.json`), shared with the
    /// [`net::ChunkStore`] so a block write can classify air and fluid by
    /// state id (Шаг 13a).
    blocks: Arc<BlockStates>,
    /// Built-in registry ids (`registries.json`).
    registries: RegistryIds,
    /// Loaded game data: synchronized registries and tags.
    game_data: Arc<GameData>,
    /// Collision-shape bottoms per state id (Шаг 15 п.5); empty when the
    /// server was started without `collision_report`.
    collisions: Arc<CollisionShapes>,
}

impl WireTables {
    /// Binds the tables to the loaded reports; an absent report leaves its
    /// table empty and the conversion names the entry it could not resolve
    /// (`WireError::UnknownBlock`, no invented id).
    pub fn new(
        blocks: BlockStates,
        registries: RegistryIds,
        game_data: Arc<GameData>,
        collisions: CollisionShapes,
    ) -> Self {
        Self {
            blocks: Arc::new(blocks),
            registries,
            game_data,
            collisions: Arc::new(collisions),
        }
    }
}

impl world::WireRefs for WireTables {
    fn block_state_id(
        &self,
        name: &str,
        properties: Option<&std::collections::BTreeMap<String, String>>,
    ) -> Option<i32> {
        self.blocks.state_id(name, properties)
    }

    fn block_entity_type_id(&self, name: &str) -> Option<i32> {
        self.registries.entry_id(BLOCK_ENTITY_REGISTRY, name)
    }

    fn biome_id(&self, name: &str) -> Option<i32> {
        self.game_data
            .registry(BIOME_REGISTRY)
            .and_then(|registry| registry.entry_id(name))
    }
}

/// The ready chunks of one world save, read from its region files.
pub struct TemplateWorld {
    /// `dimensions/minecraft/overworld/region` of the save.
    region_dir: PathBuf,
    /// `Data.DataVersion` read from `level.dat` at startup.
    data_version: i32,
    /// Id lookups of the wire conversion.
    refs: Arc<WireTables>,
    /// The saved diffs to lay over the template before the first chunk is
    /// sent (Шаг 22b). `None` keeps the template untouched: the parity stands
    /// read a world they did not create and must not inherit a save.
    saved: Option<Arc<worldsave::Store>>,
    /// Stage-1 block-light recalculation (Шаг 32c): the report and the
    /// per-edit cell budget. `None` (the default) leaves every light array
    /// exactly as stored.
    light: Option<(Arc<LightProps>, usize)>,
    /// The whole ready world, built once and then shared by every
    /// connection (`Arc`, first build wins the `OnceLock` slot). It carries
    /// the payloads and the `(x, z) -> position` index (M4.4 A), both built
    /// together at warm-up so a join resolves its window in O(1) and never
    /// scans the batch. Since Шаг 13a it is a [`ChunkStore`] rather than a
    /// bare [`ReadyChunks`]: the game thread changes blocks in it and every
    /// connection reads the newest snapshot.
    ///
    /// The reader used to re-read every region file and re-encode every
    /// chunk on each job: the owner's log showed `world batch built
    /// sent=729` once at the warm-up and again on every join (~2.4 s of
    /// work). The cache turns every later job into an `Arc` clone: a value
    /// whose snapshot pointer is swapped by the single writer and read by
    /// connections (docs/DECISIONS.md «Шаг 13a»).
    ready: OnceLock<Arc<ChunkStore>>,
}

impl TemplateWorld {
    /// Points the reader at a save; `region_dir` is checked by `run`
    /// before anything binds a port.
    pub fn new(region_dir: PathBuf, data_version: i32, refs: Arc<WireTables>) -> Self {
        Self {
            region_dir,
            data_version,
            refs,
            saved: None,
            light: None,
            ready: OnceLock::new(),
        }
    }

    /// Lays the diffs of `store` over the template when the batch is built
    /// (Шаг 22b). The server sets this before [`net::ChunkSource::load_batch`];
    /// the parity stands leave it unset.
    pub fn with_saved(mut self, store: Arc<worldsave::Store>) -> Self {
        self.saved = Some(store);
        self
    }

    /// Turns on the stage-1 block-light recalculation of the shared store
    /// (Шаг 32c). Called after [`Self::with_saved`]: the startup relight of a
    /// chunk with a saved diff needs those diffs already applied.
    pub fn with_light(mut self, props: Arc<LightProps>, budget_cells: usize) -> Self {
        self.light = Some((props, budget_cells));
        self
    }

    /// All region files of the dimension, name-sorted so one batch has a
    /// deterministic send order (the recorded order still comes from the
    /// vanilla trace, reported by the 3.3f parity test).
    fn region_files(&self) -> Result<Vec<PathBuf>, LoadError> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&self.region_dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "mca") {
                files.push(path);
            }
        }
        files.sort();
        Ok(files)
    }

    /// One stored chunk under the ready rule: `Ok(None)` is the rule
    /// refusing the chunk by name — a chunk waiting for the generator (M6)
    /// is never sent. Every other failure is a data problem the caller must
    /// see (`LoadError`), never a silent default.
    fn decode_of(&self, stored: StoredChunk) -> Result<Option<Chunk>, LoadError> {
        let chunk = Chunk::from_stored(&stored)?;
        if let Err(reason) = chunk.check_sendable(self.data_version) {
            match &reason {
                ChunkNotReady::UnsupportedVersion { .. } => {
                    warn!(%reason, "chunk does not match level.dat")
                }
                ChunkNotReady::NotGenerated { .. } => debug!(%reason, "chunk waits for M6"),
                other => debug!(reason = %other, "chunk refused by the ready rule"),
            }
            return Ok(None);
        }
        Ok(Some(chunk))
    }

    /// The shared ready world: the first caller reads the world and stores
    /// it, every later caller only clones the `Arc`. The hand-over is
    /// `OnceLock`; the only lock on the path is the store's own snapshot
    /// lock (docs/DECISIONS.md «Шаг 13a»), and two racing first readers
    /// cost one wasted build at most, only while the cache is still empty
    /// (the warm-up fills it before any port binds).
    fn ready_batch(&self) -> Result<Arc<ChunkStore>, LoadError> {
        if let Some(cached) = self.ready.get() {
            return Ok(Arc::clone(cached));
        }
        let (payload, saved) = self.build_batch()?;
        let mut store = ChunkStore::with_saved(
            ReadyChunks::from_arcs(payload),
            Arc::clone(&self.refs.blocks),
            Arc::clone(&self.refs.collisions),
            saved,
        );
        if let Some((props, budget)) = &self.light {
            store = store.with_light(Arc::clone(props), *budget);
        }
        let built = Arc::new(store);
        Ok(Arc::clone(self.ready.get_or_init(|| built)))
    }

    /// Reads every region file once and converts the chunks that pass the
    /// ready rule. Region files are read as they are listed: one broken
    /// file fails the whole batch with its path in the error (a malformed
    /// world is a read error, never a hole in the terrain).
    ///
    /// The `world batch built` summary belongs here and only here: it used
    /// to print on every join — around 2.4 s of reading and encoding that
    /// this cache now does once at warm-up.
    ///
    /// When a save is attached, its diffs are laid over the batch here, before
    /// `warm_world` and before the port is bound (Шаг 22b). Only the chunks
    /// with a file are cloned: every other payload stays the template one.
    fn build_batch(&self) -> Result<(Vec<Arc<LevelChunkWithLight>>, Vec<SavedChunk>), LoadError> {
        let files = self.region_files()?;
        let mut decoded: Vec<Chunk> = Vec::new();
        let mut refused = 0_usize;
        for path in files {
            for stored in world::load_region(&path)? {
                match self.decode_of(stored)? {
                    Some(chunk) => decoded.push(chunk),
                    None => refused += 1,
                }
            }
        }
        // The step-28a light masks hang their full-15 boundary on the
        // highest non-air slot of the 3x3 neighbourhood (the trace table:
        // `top - max(top solid in 3x3)` = 2 in 1424/1442 S26b chunks).
        let tops: BTreeMap<(i32, i32), Option<usize>> = decoded
            .iter()
            .map(|chunk| ((chunk.x, chunk.z), chunk.solid_top_slot()))
            .collect();
        let mut payload: Vec<Arc<LevelChunkWithLight>> = Vec::with_capacity(decoded.len());
        for chunk in decoded {
            let top = neighbourhood_top(&tops, chunk.x, chunk.z);
            payload.push(Arc::new(
                chunk.level_chunk_with_top(self.refs.as_ref(), top)?,
            ));
        }
        let saved = match self.saved.as_deref() {
            Some(store) => store.apply(&mut payload, &self.refs.blocks)?,
            None => Vec::new(),
        };
        // A saved diff is a block edit replayed at startup: rebuild the maps of
        // the columns its cells touched, so a restart sends the same heightmaps
        // a live edit would (Шаг 34c.3).
        for chunk in &saved {
            let Some(index) = payload.iter().position(|payload| {
                (payload.chunk_x, payload.chunk_z) == (chunk.chunk_x, chunk.chunk_z)
            }) else {
                continue;
            };
            let mut applied = (*payload[index]).clone();
            net::heightmap::recompute_cells(
                &mut applied,
                &self.refs.blocks,
                &self.refs.collisions,
                chunk.cells.iter().map(|&(cell, _)| cell as usize),
            );
            payload[index] = Arc::new(applied);
        }
        info!(
            sent = payload.len(),
            refused,
            saved = saved.len(),
            self.data_version,
            "world batch built"
        );
        Ok((payload, saved))
    }
}

/// Highest solid slot among the chunks sent around `(x, z)` (3x3 window);
/// `None` when the window holds no non-air section at all.
fn neighbourhood_top(tops: &BTreeMap<(i32, i32), Option<usize>>, x: i32, z: i32) -> Option<usize> {
    let mut top = None;
    for dx in -1..=1 {
        for dz in -1..=1 {
            if let Some(slot) = tops.get(&(x + dx, z + dz)).copied().flatten() {
                top = Some(top.map_or(slot, |old: usize| old.max(slot)));
            }
        }
    }
    top
}

impl net::ChunkSource for TemplateWorld {
    /// Every ready chunk of the save as a wire payload behind the shared
    /// `Arc`: the first call builds the batch and its index (the warm-up
    /// owns it), later calls return the same [`ChunkStore`] out of
    /// [`Self::ready_batch`]. A join clones the pointer — never the
    /// payloads — and the game thread writes blocks into the same store.
    fn load_batch(&self) -> Result<Arc<ChunkStore>, LoadError> {
        self.ready_batch()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use net::ChunkSource as _;

    /// Part A 2: the first read owns the disk, every later read is served
    /// from the immutable cache. The proof is the missing directory — a
    /// rebuild would fail with an I/O error here, the cached batch does
    /// not notice that the world it came from is gone.
    #[test]
    fn the_batch_is_built_once_and_then_served_from_the_cache() {
        let region_dir = std::env::temp_dir().join("minerust-batch-cache");
        let _ = std::fs::remove_dir_all(&region_dir);
        std::fs::create_dir_all(&region_dir).expect("region dir");
        let world = TemplateWorld::new(
            region_dir.clone(),
            5023,
            Arc::new(WireTables::new(
                BlockStates::default(),
                RegistryIds::default(),
                Arc::new(GameData::default()),
                CollisionShapes::default(),
            )),
        );

        let first = world.load_batch().expect("first read of the empty save");
        assert!(first.is_empty(), "an empty region holds no chunks");

        // The disk goes away: without the cache this would be an error.
        std::fs::remove_dir_all(&region_dir).expect("region dir removed");
        let second = world.load_batch().expect("second read from the cache");
        assert_eq!(second.len(), first.len(), "the very same batch");

        let cached = world.ready.get().expect("the batch was stored");
        assert_eq!(cached.len(), first.len(), "the cache holds the batch");
        let _ = std::fs::remove_dir_all(&region_dir);
    }
}
