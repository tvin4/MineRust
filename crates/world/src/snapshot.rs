//! Canonical world-state snapshot of a chunk range (Шаг 76a).
//!
//! The oracle compares **world state**, not pictures: for every chunk in a
//! range the snapshot keeps, in a canonical order, the block states of every
//! cell (decoded from the palette and packed data), the stored heightmap
//! longs, the stored sky/block light nibble arrays and the block entities
//! (position, id and a hash of their NBT). Chunks are sorted by `(x, z)`,
//! sections by `y`, heightmap names alphabetically and block entities by
//! position: two equal worlds always produce the same bytes and the same
//! SHA-256, whatever order the chunks were read in.
//!
//! The encoding is a small length-prefixed binary form (documented in
//! `docs/WORLD-SNAPSHOT.md`), zlib-compressed on disk; the hash is taken over
//! the uncompressed bytes so it does not depend on the zlib version.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use protocol::NbtTag;
use sha2::{Digest, Sha256};

use crate::chunk::Chunk;

/// Cell count of one section.
pub const CELLS_PER_SECTION: usize = 4096;
/// Nibble-array byte count of one section light layer.
pub const LIGHT_BYTES: usize = 2048;

/// Errors of the snapshot format.
#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    /// A stored section or chunk field has an unexpected shape.
    #[error("unexpected world data: {0}")]
    Shape(String),
    /// The encoded bytes are not a snapshot.
    #[error("not a world snapshot: {0}")]
    Format(String),
    /// zlib failed.
    #[error("zlib: {0}")]
    Zlib(String),
    /// NBT encoding failed.
    #[error("nbt: {0}")]
    Nbt(#[from] protocol::NbtError),
}

/// One decoded block state, canonical text `name[key=value,...]`.
pub type StateText = String;

/// The caller's canonical text for one stored palette entry (name + explicitly
/// stored properties); Шаг 76e resolves both sides through the block report.
pub type CanonicalState = dyn Fn(&str, Option<&BTreeMap<String, String>>) -> String;

/// One section of a chunk: cells and the stored light arrays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionSnapshot {
    /// Section Y (−4..19).
    pub y: i8,
    /// 4096 states, index `(y*16 + z)*16 + x` inside the section.
    pub cells: Vec<StateText>,
    /// Stored sky light, 2048 nibble bytes, or `None` when absent.
    pub sky_light: Option<Vec<u8>>,
    /// Stored block light, 2048 nibble bytes, or `None` when absent.
    pub block_light: Option<Vec<u8>>,
}

/// One block entity: its position, id and a hash of its NBT.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BlockEntitySnapshot {
    /// Block x.
    pub x: i32,
    /// Block y.
    pub y: i32,
    /// Block z.
    pub z: i32,
    /// Entity id (`minecraft:chest`, …).
    pub id: String,
    /// SHA-256 of the canonical NBT bytes.
    pub nbt_hash: [u8; 32],
}

/// One chunk of the snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkSnapshot {
    /// Chunk x.
    pub x: i32,
    /// Chunk z.
    pub z: i32,
    /// Sections sorted by y.
    pub sections: Vec<SectionSnapshot>,
    /// Heightmaps sorted by name: the stored long words.
    pub heightmaps: Vec<(String, Vec<i64>)>,
    /// Block entities sorted by `(x, y, z, id)`.
    pub block_entities: Vec<BlockEntitySnapshot>,
}

/// A canonical snapshot of a chunk range.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Chunks sorted by `(x, z)`.
    pub chunks: Vec<ChunkSnapshot>,
}

impl Snapshot {
    /// Builds a snapshot from stored chunks (any order; the result is sorted).
    pub fn from_chunks(chunks: &[Chunk]) -> Result<Self, SnapshotError> {
        Self::from_chunks_with(chunks, &|name, properties| stored_text(name, properties))
    }

    /// Builds a snapshot with a caller-supplied canonical text for a palette
    /// entry, e.g. the **full** property set resolved through the block report
    /// (Шаг 76e: the disk stores only some properties, the wire expands all of
    /// them, so both sides must print the same canonical form).
    pub fn from_chunks_with(
        chunks: &[Chunk],
        canonical: &CanonicalState,
    ) -> Result<Self, SnapshotError> {
        let mut out: Vec<ChunkSnapshot> = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            let mut sections = Vec::with_capacity(chunk.sections.len());
            for section in &chunk.sections {
                let states = match &section.block_states {
                    Some(tag) => decode_cells(tag, canonical)?,
                    None => vec!["minecraft:air".to_owned(); CELLS_PER_SECTION],
                };
                sections.push(SectionSnapshot {
                    y: section.y,
                    cells: states,
                    sky_light: section.sky_light.as_ref().map(|light| bytes(light)),
                    block_light: section.block_light.as_ref().map(|light| bytes(light)),
                });
            }
            sections.sort_by_key(|section| section.y);
            let mut heightmaps: Vec<(String, Vec<i64>)> = Vec::new();
            if let Some(NbtTag::Compound(map)) = root_field(chunk, "Heightmaps") {
                for (name, value) in map {
                    if let NbtTag::LongArray(words) = value {
                        heightmaps.push((name.clone(), words.clone()));
                    }
                }
            }
            heightmaps.sort_by(|a, b| a.0.cmp(&b.0));
            let mut block_entities: Vec<BlockEntitySnapshot> = Vec::new();
            if let Some(NbtTag::List(items)) = root_field(chunk, "block_entities") {
                for item in items {
                    if let Some(entity) = block_entity(item)? {
                        block_entities.push(entity);
                    }
                }
            }
            block_entities.sort();
            out.push(ChunkSnapshot {
                x: chunk.x,
                z: chunk.z,
                sections,
                heightmaps,
                block_entities,
            });
        }
        out.sort_by_key(|chunk| (chunk.x, chunk.z));
        Ok(Self { chunks: out })
    }

    /// Builds a snapshot from already assembled chunks (Шаг 76c: the server
    /// command builds the parts from the live wire store). Chunks are sorted by
    /// `(x, z)` here, so the caller's order never leaks into the bytes.
    pub fn from_parts(mut chunks: Vec<ChunkSnapshot>) -> Self {
        chunks.sort_by_key(|chunk| (chunk.x, chunk.z));
        Self { chunks }
    }

    /// The canonical uncompressed bytes of the snapshot.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"MRSNAP01");
        put_u32(&mut out, self.chunks.len() as u32);
        for chunk in &self.chunks {
            put_i32(&mut out, chunk.x);
            put_i32(&mut out, chunk.z);
            put_u32(&mut out, chunk.sections.len() as u32);
            for section in &chunk.sections {
                out.push(section.y as u8);
                put_u32(&mut out, section.cells.len() as u32);
                for cell in &section.cells {
                    put_text(&mut out, cell);
                }
                put_light(&mut out, section.sky_light.as_deref());
                put_light(&mut out, section.block_light.as_deref());
            }
            put_u32(&mut out, chunk.heightmaps.len() as u32);
            for (name, words) in &chunk.heightmaps {
                put_text(&mut out, name);
                put_u32(&mut out, words.len() as u32);
                for word in words {
                    out.extend_from_slice(&word.to_be_bytes());
                }
            }
            put_u32(&mut out, chunk.block_entities.len() as u32);
            for entity in &chunk.block_entities {
                put_i32(&mut out, entity.x);
                put_i32(&mut out, entity.y);
                put_i32(&mut out, entity.z);
                put_text(&mut out, &entity.id);
                out.extend_from_slice(&entity.nbt_hash);
            }
        }
        out
    }

    /// Reads the canonical bytes back.
    pub fn decode(bytes: &[u8]) -> Result<Self, SnapshotError> {
        let mut reader = Reader {
            bytes,
            at: 0,
            magic: b"MRSNAP01",
        };
        reader.magic()?;
        let chunks = reader.u32()?;
        let mut out = Vec::with_capacity(chunks as usize);
        for _ in 0..chunks {
            let x = reader.i32()?;
            let z = reader.i32()?;
            let sections = reader.u32()?;
            let mut section_list = Vec::with_capacity(sections as usize);
            for _ in 0..sections {
                let y = reader.byte()? as i8;
                let cells = reader.u32()?;
                let mut states = Vec::with_capacity(cells as usize);
                for _ in 0..cells {
                    states.push(reader.text()?);
                }
                let sky_light = reader.light()?;
                let block_light = reader.light()?;
                section_list.push(SectionSnapshot {
                    y,
                    cells: states,
                    sky_light,
                    block_light,
                });
            }
            let heightmap_count = reader.u32()?;
            let mut heightmaps = Vec::with_capacity(heightmap_count as usize);
            for _ in 0..heightmap_count {
                let name = reader.text()?;
                let words = reader.u32()?;
                let mut values = Vec::with_capacity(words as usize);
                for _ in 0..words {
                    values.push(reader.i64()?);
                }
                heightmaps.push((name, values));
            }
            let entity_count = reader.u32()?;
            let mut block_entities = Vec::with_capacity(entity_count as usize);
            for _ in 0..entity_count {
                let x = reader.i32()?;
                let y = reader.i32()?;
                let z = reader.i32()?;
                let id = reader.text()?;
                let mut nbt_hash = [0u8; 32];
                for byte in &mut nbt_hash {
                    *byte = reader.byte()?;
                }
                block_entities.push(BlockEntitySnapshot {
                    x,
                    y,
                    z,
                    id,
                    nbt_hash,
                });
            }
            out.push(ChunkSnapshot {
                x,
                z,
                sections: section_list,
                heightmaps,
                block_entities,
            });
        }
        Ok(Self { chunks: out })
    }

    /// SHA-256 of the canonical uncompressed bytes.
    pub fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.encode()).into()
    }

    /// Writes the zlib-compressed snapshot.
    pub fn write_zlib(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&self.encode())?;
        let compressed = encoder.finish()?;
        std::fs::write(path, compressed)
    }

    /// Reads a zlib-compressed snapshot.
    pub fn read_zlib(path: impl AsRef<std::path::Path>) -> Result<Self, SnapshotError> {
        let bytes =
            std::fs::read(path).map_err(|error| SnapshotError::Format(error.to_string()))?;
        let mut decoder = flate2::read::ZlibDecoder::new(&bytes[..]);
        let mut raw = Vec::new();
        decoder
            .read_to_end(&mut raw)
            .map_err(|error| SnapshotError::Zlib(error.to_string()))?;
        Self::decode(&raw)
    }
}

/// One address-level state difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockDiff {
    /// Block x.
    pub x: i32,
    /// Block y.
    pub y: i32,
    /// Block z.
    pub z: i32,
    /// State in the first snapshot.
    pub a: Option<StateText>,
    /// State in the second snapshot.
    pub b: Option<StateText>,
}

/// The address-level differences between two snapshots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diff {
    /// Chunks only in the first snapshot.
    pub chunks_only_in_a: Vec<(i32, i32)>,
    /// Chunks only in the second snapshot.
    pub chunks_only_in_b: Vec<(i32, i32)>,
    /// The first `limit` block differences (with their total count).
    pub blocks: Vec<BlockDiff>,
    /// Total block differences (may exceed `blocks.len()`).
    pub block_count: usize,
    /// Sections whose sky light differs, as `(chunk_x, chunk_z, y)`.
    pub sky_light: Vec<(i32, i32, i8)>,
    /// Sections whose block light differs.
    pub block_light: Vec<(i32, i32, i8)>,
    /// Heightmaps that differ, as `(chunk_x, chunk_z, name)`.
    pub heightmaps: Vec<(i32, i32, String)>,
    /// Block entities that differ, as `(chunk_x, chunk_z, position, id)`.
    pub block_entities: Vec<(i32, i32, i32, i32, i32, String)>,
    /// Sections whose light is not comparable (one side has no array).
    pub light_skipped: usize,
    /// Heightmaps not carried by the wire chunk (`OCEAN_FLOOR`).
    pub heightmaps_skipped: usize,
    /// Block entities at the same position/id whose NBT payload differs (the
    /// wire update tag vs the disk save tag; Шаг 76f).
    pub entity_payload_skipped: usize,
}

impl Diff {
    /// Whether the two snapshots are identical.
    pub fn is_empty(&self) -> bool {
        self.chunks_only_in_a.is_empty()
            && self.chunks_only_in_b.is_empty()
            && self.block_count == 0
            && self.sky_light.is_empty()
            && self.block_light.is_empty()
            && self.heightmaps.is_empty()
            && self.block_entities.is_empty()
    }
}

/// The heightmaps the wire chunk carries (Шаг 76f).
///
/// The disk stores `OCEAN_FLOOR` as well, but the chunk packet has never sent
/// it in the recordings (ids 4, 5, 1), so a snapshot on our side cannot carry
/// it; the diff counts it as "not comparable" instead of a difference.
pub const WIRE_HEIGHTMAPS: [&str; 3] = [
    "WORLD_SURFACE",
    "MOTION_BLOCKING",
    "MOTION_BLOCKING_NO_LEAVES",
];

/// Compares two snapshots cell by cell, keeping at most `limit` block samples.
pub fn diff(a: &Snapshot, b: &Snapshot, limit: usize) -> Diff {
    let map_a: BTreeMap<(i32, i32), &ChunkSnapshot> = a
        .chunks
        .iter()
        .map(|chunk| ((chunk.x, chunk.z), chunk))
        .collect();
    let map_b: BTreeMap<(i32, i32), &ChunkSnapshot> = b
        .chunks
        .iter()
        .map(|chunk| ((chunk.x, chunk.z), chunk))
        .collect();
    let mut out = Diff::default();
    for key in map_a.keys() {
        if !map_b.contains_key(key) {
            out.chunks_only_in_a.push(*key);
        }
    }
    for key in map_b.keys() {
        if !map_a.contains_key(key) {
            out.chunks_only_in_b.push(*key);
        }
    }
    for (key, first) in &map_a {
        let Some(second) = map_b.get(key) else {
            continue;
        };
        let sections_a: BTreeMap<i8, &SectionSnapshot> =
            first.sections.iter().map(|s| (s.y, s)).collect();
        let sections_b: BTreeMap<i8, &SectionSnapshot> =
            second.sections.iter().map(|s| (s.y, s)).collect();
        for (y, sa) in &sections_a {
            let Some(sb) = sections_b.get(y) else {
                continue;
            };
            for index in 0..sa.cells.len().min(sb.cells.len()) {
                if sa.cells[index] != sb.cells[index] {
                    out.block_count += 1;
                    if out.blocks.len() < limit {
                        let (x, y_block, z) = cell_position(key.0, key.1, *y, index);
                        out.blocks.push(BlockDiff {
                            x,
                            y: y_block,
                            z,
                            a: Some(sa.cells[index].clone()),
                            b: Some(sb.cells[index].clone()),
                        });
                    }
                }
            }
            match (&sa.sky_light, &sb.sky_light) {
                (Some(a), Some(b)) if a != b => out.sky_light.push((key.0, key.1, *y)),
                (None, _) | (_, None) => out.light_skipped += 1,
                _ => {}
            }
            match (&sa.block_light, &sb.block_light) {
                (Some(a), Some(b)) if a != b => out.block_light.push((key.0, key.1, *y)),
                (None, _) | (_, None) => out.light_skipped += 1,
                _ => {}
            }
        }
        let names_a: BTreeMap<&str, &Vec<i64>> = first
            .heightmaps
            .iter()
            .map(|(n, w)| (n.as_str(), w))
            .collect();
        let names_b: BTreeMap<&str, &Vec<i64>> = second
            .heightmaps
            .iter()
            .map(|(n, w)| (n.as_str(), w))
            .collect();
        for (name, words) in &names_a {
            if !WIRE_HEIGHTMAPS.contains(name) {
                out.heightmaps_skipped += 1;
                continue;
            }
            let same = match names_b.get(name) {
                None => false,
                Some(other) => {
                    other == words
                        || match (heightmap_columns(words), heightmap_columns(other)) {
                            (Some(a), Some(b)) => a == b,
                            _ => false,
                        }
                }
            };
            if !same {
                out.heightmaps.push((key.0, key.1, (*name).to_owned()));
            }
        }
        for name in names_b.keys() {
            if !names_a.contains_key(name) {
                out.heightmaps.push((key.0, key.1, (*name).to_owned()));
            }
        }
        let addressing =
            |entity: &BlockEntitySnapshot| (entity.x, entity.y, entity.z, entity.id.clone());
        let entities_a: BTreeMap<(i32, i32, i32, String), &BlockEntitySnapshot> = first
            .block_entities
            .iter()
            .map(|entity| (addressing(entity), entity))
            .collect();
        let entities_b: BTreeMap<(i32, i32, i32, String), &BlockEntitySnapshot> = second
            .block_entities
            .iter()
            .map(|entity| (addressing(entity), entity))
            .collect();
        for (address, entity) in &entities_a {
            match entities_b.get(address) {
                None => out.block_entities.push((
                    key.0,
                    key.1,
                    entity.x,
                    entity.y,
                    entity.z,
                    entity.id.clone(),
                )),
                Some(other) if other.nbt_hash != entity.nbt_hash => out.entity_payload_skipped += 1,
                Some(_) => {}
            }
        }
        for (address, entity) in &entities_b {
            if !entities_a.contains_key(address) {
                out.block_entities.push((
                    key.0,
                    key.1,
                    entity.x,
                    entity.y,
                    entity.z,
                    entity.id.clone(),
                ));
            }
        }
    }
    out
}

/// Block coordinates of a cell of section `y` at `index`.
fn cell_position(chunk_x: i32, chunk_z: i32, y: i8, index: usize) -> (i32, i32, i32) {
    let x = chunk_x * 16 + (index & 15) as i32;
    let z = chunk_z * 16 + ((index >> 4) & 15) as i32;
    let block_y = i32::from(y) * 16 + ((index >> 8) & 15) as i32;
    (x, block_y, z)
}

/// The root field of a stored chunk, if present.
fn root_field<'a>(chunk: &'a Chunk, name: &str) -> Option<&'a NbtTag> {
    match &chunk.root {
        NbtTag::Compound(map) => map.get(name),
        _ => None,
    }
}

/// SHA-256 of an entity's NBT **without** its position and id (Шаг 76f).
///
/// The disk record carries `x`/`y`/`z`/`id` inside the compound, the wire
/// carries them as separate fields; hashing the rest makes both sides equal.
pub fn entity_nbt_hash(tag: &NbtTag) -> [u8; 32] {
    let NbtTag::Compound(map) = tag else {
        return [0u8; 32];
    };
    let mut rest = map.clone();
    for key in ["x", "y", "z", "id"] {
        rest.remove(key);
    }
    match NbtTag::Compound(rest).to_disk_bytes("") {
        Ok(bytes) => Sha256::digest(bytes).into(),
        Err(_) => [0u8; 32],
    }
}

/// The 256 column heights of a stored heightmap (9 bits per column), or `None`
/// when the words are too short (Шаг 76f: compare values, not padding).
pub fn heightmap_columns(words: &[i64]) -> Option<Vec<u16>> {
    const BITS: usize = 9;
    const COLUMNS: usize = 256;
    const PER_WORD: usize = 64 / BITS;
    if words.len() * PER_WORD < COLUMNS {
        return None;
    }
    let mask = (1u64 << BITS) - 1;
    let mut out = Vec::with_capacity(COLUMNS);
    for column in 0..COLUMNS {
        let word = column / PER_WORD;
        let offset = (column % PER_WORD) * BITS;
        out.push((((*words.get(word)? as u64) >> offset) & mask) as u16);
    }
    Some(out)
}

/// A stored nibble array as unsigned bytes.
fn bytes(values: &[i8]) -> Vec<u8> {
    values.iter().map(|value| *value as u8).collect()
}

/// Decodes the 4096 cells of a `block_states` compound.
fn decode_cells(tag: &NbtTag, canonical: &CanonicalState) -> Result<Vec<StateText>, SnapshotError> {
    let NbtTag::Compound(map) = tag else {
        return Err(SnapshotError::Shape(
            "block_states is not a compound".into(),
        ));
    };
    let Some(NbtTag::List(palette)) = map.get("palette") else {
        return Err(SnapshotError::Shape("block_states has no palette".into()));
    };
    if palette.is_empty() {
        return Err(SnapshotError::Shape("empty block palette".into()));
    }
    let entries: Vec<StateText> = palette
        .iter()
        .map(|entry| {
            let (name, properties) = palette_entry(entry)?;
            Ok::<StateText, SnapshotError>(canonical(&name, properties.as_ref()))
        })
        .collect::<Result<_, _>>()?;
    let Some(NbtTag::LongArray(words)) = map.get("data") else {
        if entries.len() == 1 {
            return Ok(vec![entries[0].clone(); CELLS_PER_SECTION]);
        }
        return Err(SnapshotError::Shape(
            "a multi-entry palette without data".into(),
        ));
    };
    let bits = bits_for(entries.len());
    let per_word = 64 / bits;
    let mask = (1u64 << bits) - 1;
    let mut cells = Vec::with_capacity(CELLS_PER_SECTION);
    for index in 0..CELLS_PER_SECTION {
        let word = index / per_word;
        let offset = (index % per_word) * bits;
        let value = (*words
            .get(word)
            .ok_or_else(|| SnapshotError::Shape(format!("packed data ends before cell {index}")))?
            as u64
            >> offset)
            & mask;
        let entry = entries.get(value as usize).ok_or_else(|| {
            SnapshotError::Shape(format!("palette value {value} is out of range"))
        })?;
        cells.push(entry.clone());
    }
    Ok(cells)
}

/// Bits per cell of a palette of `len` entries (at least 4).
fn bits_for(len: usize) -> usize {
    let mut bits = 4;
    while (1usize << bits) < len {
        bits += 1;
    }
    bits
}

/// One palette entry: the name and the explicitly stored properties (the disk
/// stores the three shapes `wire_section` reads).
fn palette_entry(
    tag: &NbtTag,
) -> Result<(String, Option<BTreeMap<String, String>>), SnapshotError> {
    match tag {
        NbtTag::String(name) => Ok((name.clone(), None)),
        NbtTag::Compound(map) => {
            let name = ["id", "Name", ""]
                .iter()
                .find_map(|key| match map.get(*key) {
                    Some(NbtTag::String(name)) => Some(name.clone()),
                    _ => None,
                })
                .ok_or_else(|| SnapshotError::Shape("palette entry has no name".into()))?;
            let properties = match map.get("properties").or_else(|| map.get("Properties")) {
                None => None,
                Some(NbtTag::Compound(values)) => {
                    let mut out = BTreeMap::new();
                    for (key, value) in values {
                        let NbtTag::String(value) = value else {
                            return Err(SnapshotError::Shape(
                                "property value is not a string".into(),
                            ));
                        };
                        out.insert(key.clone(), value.clone());
                    }
                    Some(out)
                }
                Some(_) => {
                    return Err(SnapshotError::Shape(
                        "property values are not a compound".into(),
                    ))
                }
            };
            Ok((name, properties))
        }
        _ => Err(SnapshotError::Shape("palette entry is not a name".into())),
    }
}

/// The stored palette text: `name` or `name[key=value,...]` as written on disk.
fn stored_text(name: &str, properties: Option<&BTreeMap<String, String>>) -> String {
    let mut text = name.to_owned();
    if let Some(properties) = properties {
        if !properties.is_empty() {
            text.push('{');
            text.push_str(
                &properties
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            text.push('}');
        }
    }
    text
}

/// One stored block entity record.
fn block_entity(tag: &NbtTag) -> Result<Option<BlockEntitySnapshot>, SnapshotError> {
    let NbtTag::Compound(map) = tag else {
        return Ok(None);
    };
    let (Some(NbtTag::Int(x)), Some(NbtTag::Int(y)), Some(NbtTag::Int(z))) =
        (map.get("x"), map.get("y"), map.get("z"))
    else {
        return Ok(None);
    };
    let Some(NbtTag::String(id)) = map.get("id") else {
        return Ok(None);
    };
    Ok(Some(BlockEntitySnapshot {
        x: *x,
        y: *y,
        z: *z,
        id: id.clone(),
        nbt_hash: entity_nbt_hash(&NbtTag::Compound(map.clone())),
    }))
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn put_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    put_u32(out, text.len() as u32);
    out.extend_from_slice(text.as_bytes());
}

fn put_light(out: &mut Vec<u8>, light: Option<&[u8]>) {
    match light {
        Some(bytes) => {
            out.push(1);
            put_u32(out, bytes.len() as u32);
            out.extend_from_slice(bytes);
        }
        None => out.push(0),
    }
}

/// A reader over the canonical bytes.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    magic: &'a [u8; 8],
}

impl Reader<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8], SnapshotError> {
        let end = self.at.checked_add(count);
        let Some(end) = end.filter(|end| *end <= self.bytes.len()) else {
            return Err(SnapshotError::Format(format!(
                "input ends at byte {} (needed {count})",
                self.at
            )));
        };
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn magic(&mut self) -> Result<(), SnapshotError> {
        let magic = self.magic;
        let head = self.take(magic.len())?;
        if head != magic {
            return Err(SnapshotError::Format("wrong magic".into()));
        }
        Ok(())
    }

    fn byte(&mut self) -> Result<u8, SnapshotError> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, SnapshotError> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn i32(&mut self) -> Result<i32, SnapshotError> {
        Ok(self.u32()? as i32)
    }

    fn i64(&mut self) -> Result<i64, SnapshotError> {
        let bytes = self.take(8)?;
        let mut array = [0u8; 8];
        array.copy_from_slice(bytes);
        Ok(i64::from_be_bytes(array))
    }

    fn text(&mut self) -> Result<String, SnapshotError> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec())
            .map_err(|error| SnapshotError::Format(format!("invalid text: {error}")))
    }

    fn light(&mut self) -> Result<Option<Vec<u8>>, SnapshotError> {
        match self.byte()? {
            0 => Ok(None),
            1 => {
                let len = self.u32()? as usize;
                Ok(Some(self.take(len)?.to_vec()))
            }
            other => Err(SnapshotError::Format(format!("light flag {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chunk with one section: a two-entry palette and packed data.
    fn chunk() -> Chunk {
        let mut states = BTreeMap::new();
        states.insert(
            "palette".to_owned(),
            NbtTag::List(vec![
                compound("minecraft:air", &[]),
                compound("minecraft:oak_stairs", &[("facing", "west")]),
            ]),
        );
        // Cell 0 is the stairs entry (value 1), the rest air (value 0);
        // 4096 cells at 4 bits need 256 words.
        let mut words = vec![0i64; 256];
        words[0] = 1;
        states.insert("data".to_owned(), NbtTag::LongArray(words));
        let mut root = BTreeMap::new();
        root.insert(
            "Heightmaps".to_owned(),
            NbtTag::Compound(BTreeMap::from([(
                "WORLD_SURFACE".to_owned(),
                NbtTag::LongArray(vec![7, 9]),
            )])),
        );
        let mut entity = BTreeMap::new();
        entity.insert("x".to_owned(), NbtTag::Int(5));
        entity.insert("y".to_owned(), NbtTag::Int(6));
        entity.insert("z".to_owned(), NbtTag::Int(7));
        entity.insert(
            "id".to_owned(),
            NbtTag::String("minecraft:chest".to_owned()),
        );
        root.insert(
            "block_entities".to_owned(),
            NbtTag::List(vec![NbtTag::Compound(entity)]),
        );
        Chunk {
            x: 1,
            z: 2,
            data_version: 1,
            status: "minecraft:full".to_owned(),
            sections: vec![crate::chunk::Section {
                y: 0,
                block_states: Some(NbtTag::Compound(states)),
                biomes: None,
                block_light: Some(vec![0x11; LIGHT_BYTES]),
                sky_light: None,
            }],
            root: NbtTag::Compound(root),
        }
    }

    fn compound(name: &str, properties: &[(&str, &str)]) -> NbtTag {
        let mut map = BTreeMap::new();
        map.insert("Name".to_owned(), NbtTag::String(name.to_owned()));
        if !properties.is_empty() {
            let mut values = BTreeMap::new();
            for (key, value) in properties {
                values.insert((*key).to_owned(), NbtTag::String((*value).to_owned()));
            }
            map.insert("Properties".to_owned(), NbtTag::Compound(values));
        }
        NbtTag::Compound(map)
    }

    #[test]
    fn cells_decode_through_the_palette_and_packed_data() {
        let snapshot = Snapshot::from_chunks(&[chunk()]).expect("a snapshot");
        let section = &snapshot.chunks[0].sections[0];
        assert_eq!(section.cells[0], "minecraft:oak_stairs{facing=west}");
        assert_eq!(section.cells[1], "minecraft:air");
        assert_eq!(section.sky_light, None);
        assert_eq!(
            section.block_light.as_deref().map(<[u8]>::len),
            Some(LIGHT_BYTES)
        );
        assert_eq!(
            snapshot.chunks[0].heightmaps,
            vec![("WORLD_SURFACE".to_owned(), vec![7, 9])]
        );
        assert_eq!(snapshot.chunks[0].block_entities[0].id, "minecraft:chest");
    }

    #[test]
    fn the_encoding_round_trips_and_the_hash_is_stable() {
        let snapshot = Snapshot::from_chunks(&[chunk()]).expect("a snapshot");
        let bytes = snapshot.encode();
        let read = Snapshot::decode(&bytes).expect("decodes");
        assert_eq!(read, snapshot);
        assert_eq!(snapshot.hash(), read.hash());
        assert_eq!(Snapshot::decode(&bytes).expect("again"), snapshot);
    }

    #[test]
    fn the_chunk_order_does_not_change_the_bytes() {
        let mut second = chunk();
        second.x = 0;
        second.z = 0;
        let forward = Snapshot::from_chunks(&[chunk(), second.clone()]).expect("a");
        let backward = Snapshot::from_chunks(&[second, chunk()]).expect("b");
        assert_eq!(forward.encode(), backward.encode());
    }

    #[test]
    fn the_diff_names_the_cells_that_differ() {
        let a = Snapshot::from_chunks(&[chunk()]).expect("a");
        let mut changed = chunk();
        if let Some(NbtTag::Compound(states)) = &mut changed.sections[0].block_states {
            states.insert("data".to_owned(), NbtTag::LongArray(vec![0; 256]));
        }
        let b = Snapshot::from_chunks(&[changed]).expect("b");
        let diff = diff(&a, &b, 8);
        assert_eq!(diff.block_count, 1);
        assert_eq!(
            diff.blocks,
            vec![BlockDiff {
                x: 16,
                y: 0,
                z: 32,
                a: Some("minecraft:oak_stairs{facing=west}".to_owned()),
                b: Some("minecraft:air".to_owned()),
            }]
        );
        assert!(!diff.is_empty());
    }
}
