//! Reading the frozen world template: Anvil region files and the chunk model.
//!
//! This crate turns the `dimensions/<dimension>/region/r.X.Z.mca` files of a
//! generated world into a [`Chunk`] model and converts it into the payload of
//! a `level_chunk_with_light` packet ([`Chunk::level_chunk`]); the byte
//! framing of that payload itself belongs to `protocol` (step 3.2). Running
//! the model under load is the job of the loader (step 3.3).
//!
//! The read path follows the public Anvil layout (4 KiB location header,
//! length-prefixed zlib/gzip/raw sector) and the NBT specification; the exact
//! field set of the stored chunk was observed from the owner's own world
//! template (`crates/parity` step 3.0, `world_inspect`). Anything outside
//! that observation is an explicit error — a format we do not recognise is
//! never guessed at.

mod chunk;
mod error;
mod level;
mod nbt;
mod region;
mod send;
mod snapshot;
mod wire;
mod wire_block_entity;
mod wire_light;
mod wire_section;

#[cfg(test)]
mod wire_fixture;

pub use chunk::{Chunk, ChunkNotReady, Section};
pub use error::WorldError;
pub use level::{
    read_level_dat, read_world_document, read_world_gen_settings, LevelDat, WorldGenSettings,
};
pub use region::{load_region, region_coords, ChunkPos, StoredChunk};
pub use send::{load_sendable_chunk, ChunkUnavailable};
pub use snapshot::{
    diff, entity_nbt_hash, heightmap_columns, BlockDiff, BlockEntitySnapshot, CanonicalState,
    ChunkSnapshot, Diff, SectionSnapshot, Snapshot, SnapshotError, StateText, CELLS_PER_SECTION,
    LIGHT_BYTES, WIRE_HEIGHTMAPS,
};
pub use wire::{WireError, WireRefs};
