//! The `.mrchunk` document: one chunk's cells that differ from the template
//! and, from version 2, its calculated light (Шаг 22b, 34c.4).
//!
//! Layout (little-endian, `VarInt` = the protocol's unsigned LEB128):
//!
//! ```text
//! magic      4 bytes  "MRSV"
//! version    u8       2 (1 is still read and rewritten on the next autosave)
//! chunk_x    i32
//! chunk_z    i32
//! count      u32      number of changed cells
//! count ×    u32      flat cell index (section slot then the wire cell)
//!            VarInt   state id
//! light      u8       0 = no calculated light, 1 = two stored layers
//! light == 1:
//!   block_flags 24 × u8   0 = all 0x00, 1 = all 0xFF, 2 = 2048 raw bytes,
//!                         3 = VarInt length + RLE (Шаг 35)
//!   sky_flags   24 × u8   same
//!   payload     — one section per flag 2 (2048 raw bytes) or flag 3
//!                 (VarInt length then RLE bytes), block first then sky,
//!                 each ascending y
//! crc        u32      CRC-32 (IEEE) of every byte before it
//! ```
//!
//! The RLE codec is PackBits (Шаг 35): a control byte `c` with the high bit
//! clear is followed by `(c & 0x7F) + 1` literal bytes; with the high bit set
//! the next byte repeats `(c & 0x7F) + 2` times. A section is stored as raw
//! (flag 2) unless the RLE stream plus its length prefix is shorter than 2048
//! bytes.
//!
//! The cell index is section-major, not a world coordinate, so the file does
//! not repeat the chunk origin; `u32` rather than the plan's `u16` because
//! 24 sections × 4096 cells = 98304 cells do not fit 16 bits (deviation
//! recorded in `docs/WORLD-SAVE.md`).
//!
//! Version 1 has no `light` byte: it is still decoded, and the startup relight
//! turns it into version 2 without losing a cell (Шаг 34b, 34c.4).

use net::light::{ChunkLight, LIGHT_SECTIONS};
use thiserror::Error;

/// File magic of a chunk diff.
pub const MAGIC: [u8; 4] = *b"MRSV";

/// Current format version.
pub const VERSION: u8 = 2;

/// The first version: cells only, no light.
pub const VERSION_CELLS_ONLY: u8 = 1;

/// A section flag: the bytes are all zero.
const FLAG_ZERO: u8 = 0;

/// A section flag: the bytes are all `0xFF`.
const FLAG_FULL: u8 = 1;

/// A section flag: 2048 raw bytes follow.
const FLAG_RAW: u8 = 2;

/// A section flag: a `VarInt` byte count and a PackBits stream follow
/// (Шаг 35).
const FLAG_RLE: u8 = 3;

/// Bytes of one section's nibble array.
const SECTION_BYTES: usize = 2048;

/// Longest repeat or literal run an RLE control byte can carry.
const RLE_MAX_RUN: usize = 129;

/// Block cells one chunk payload holds: 24 sections of 4096.
pub const CELLS_PER_CHUNK: u32 = 24 * 4096;

/// Bytes before the first change record.
const HEADER: usize = 4 + 1 + 4 + 4 + 4;

/// Bytes of the trailing checksum.
const CHECKSUM: usize = 4;

/// One chunk's saved cells and calculated light.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkDiff {
    /// Chunk x coordinate.
    pub chunk_x: i32,
    /// Chunk z coordinate.
    pub chunk_z: i32,
    /// Changed cells, ascending: `(cell index, state id)`.
    pub changes: Vec<(u32, i32)>,
    /// Calculated block and sky light when it differs from the template
    /// (version 2 only; `None` means the document has no light layer).
    pub light: Option<ChunkLight>,
}

impl ChunkDiff {
    /// Whether nothing is left to store: the writer deletes the file instead
    /// of keeping an empty document.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.light.is_none()
    }
}

/// Why a document cannot be read.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum FormatError {
    /// The file ends inside its fixed header or its checksum.
    #[error("the document is {len} bytes, shorter than its {need}-byte frame")]
    TooShort {
        /// Actual length.
        len: usize,
        /// Smallest valid length.
        need: usize,
    },
    /// The first four bytes are not [`MAGIC`].
    #[error("the document does not start with the MRSV magic")]
    Magic,
    /// The version byte is not [`VERSION`].
    #[error("format version {0} is not supported (expected {VERSION})")]
    Version(u8),
    /// The stored CRC-32 does not match the body.
    #[error("the document checksum does not match its contents")]
    Checksum,
    /// A cell index is outside [`CELLS_PER_CHUNK`].
    #[error("cell index {index} is outside the chunk")]
    Cell {
        /// The offending index.
        index: u32,
    },
    /// Two records are not in ascending cell order.
    #[error("cell records are not in ascending order at {index}")]
    Order {
        /// The cell that repeats or goes back.
        index: u32,
    },
    /// The document ends before the declared number of changes.
    #[error("the document ends before its declared {declared} changes")]
    Truncated {
        /// Number of changes the header declares.
        declared: u32,
    },
    /// Bytes remain after the last declared change.
    #[error("the document carries {extra} trailing bytes")]
    Trailing {
        /// How many bytes are left over.
        extra: usize,
    },
    /// A state id does not fit the signed 32-bit range.
    #[error("a state id does not fit the format")]
    State,
    /// The `light` marker is neither 0 nor 1.
    #[error("the light marker {0} is not 0 or 1")]
    LightMarker(u8),
    /// A section's light flag is outside 0, 1, 2, 3.
    #[error("light flag {flag} of section {slot} is not 0, 1, 2 or 3")]
    LightFlag {
        /// Section slot.
        slot: usize,
        /// The offending flag.
        flag: u8,
    },
    /// The document ends inside the light block.
    #[error("the document ends inside its {0} light block")]
    LightTruncated(&'static str),
    /// A section's RLE stream is malformed.
    #[error("an RLE light section is malformed: {0}")]
    LightRle(&'static str),
    /// The document names another chunk than its file name.
    #[error(
        "the document names chunk ({found_x}, {found_z}) but the file names ({expected_x}, {expected_z})"
    )]
    Coordinate {
        /// Chunk x stored in the document.
        found_x: i32,
        /// Chunk z stored in the document.
        found_z: i32,
        /// Chunk x of the file name.
        expected_x: i32,
        /// Chunk z of the file name.
        expected_z: i32,
    },
}

/// Encodes one chunk diff, checksum included.
pub fn encode(diff: &ChunkDiff) -> Vec<u8> {
    let mut capacity = HEADER + diff.changes.len() * 6 + CHECKSUM;
    if diff.light.is_some() {
        capacity += 1 + 2 * LIGHT_SECTIONS + 2 * LIGHT_SECTIONS * 2048;
    }
    let mut out = Vec::with_capacity(capacity);
    out.extend_from_slice(&MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&diff.chunk_x.to_le_bytes());
    out.extend_from_slice(&diff.chunk_z.to_le_bytes());
    out.extend_from_slice(&(diff.changes.len() as u32).to_le_bytes());
    for &(cell, state) in &diff.changes {
        out.extend_from_slice(&cell.to_le_bytes());
        write_varint(&mut out, state as u32);
    }
    match &diff.light {
        None => out.push(0),
        Some(light) => {
            out.push(1);
            let mut block_flags = Vec::with_capacity(LIGHT_SECTIONS);
            let mut sky_flags = Vec::with_capacity(LIGHT_SECTIONS);
            let mut payloads: Vec<(u8, Vec<u8>)> = Vec::new();
            for slot in 0..LIGHT_SECTIONS {
                let (flag, payload) = encode_section(light.block_slot(slot));
                block_flags.push(flag);
                if let Some(bytes) = payload {
                    payloads.push((flag, bytes));
                }
            }
            for slot in 0..LIGHT_SECTIONS {
                let (flag, payload) = encode_section(light.sky_slot(slot));
                sky_flags.push(flag);
                if let Some(bytes) = payload {
                    payloads.push((flag, bytes));
                }
            }
            out.extend_from_slice(&block_flags);
            out.extend_from_slice(&sky_flags);
            for (flag, bytes) in payloads {
                if flag == FLAG_RLE {
                    write_varint(&mut out, bytes.len() as u32);
                }
                out.extend_from_slice(&bytes);
            }
        }
    }
    let crc = crc32(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

/// Chooses a section's flag and, for flags 2 and 3, the payload to store.
///
/// All-zero and all-`0xFF` sections take one flag byte. Otherwise RLE is used
/// when its length prefix plus bytes is smaller than the raw section, so the
/// worst case never grows (Шаг 35).
fn encode_section(bytes: &[u8]) -> (u8, Option<Vec<u8>>) {
    if bytes.iter().all(|byte| *byte == 0) {
        return (FLAG_ZERO, None);
    }
    if bytes.iter().all(|byte| *byte == 0xFF) {
        return (FLAG_FULL, None);
    }
    let rle = rle_encode(bytes);
    if varint_len(rle.len() as u32) + rle.len() < SECTION_BYTES {
        (FLAG_RLE, Some(rle))
    } else {
        (FLAG_RAW, Some(bytes.to_vec()))
    }
}

/// PackBits-encodes one section (Шаг 35).
///
/// A control byte with the high bit clear is followed by `(c & 0x7F) + 1`
/// literal bytes; with the high bit set the next byte repeats
/// `(c & 0x7F) + 2` times. Runs shorter than three are folded into the literal
/// run, so the output is never more than one byte per 128 input bytes larger
/// than the input.
fn rle_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let mut run = 1;
        while run < RLE_MAX_RUN && at + run < data.len() && data[at + run] == data[at] {
            run += 1;
        }
        if run >= 3 {
            out.push(0x80 | (run as u8 - 2));
            out.push(data[at]);
            at += run;
            continue;
        }
        let start = at;
        while at < data.len() && at - start < 128 {
            // Stop before a run of three or more so it gets its own op.
            if at + 2 < data.len() && data[at] == data[at + 1] && data[at + 1] == data[at + 2] {
                break;
            }
            at += 1;
        }
        out.push((at - start - 1) as u8);
        out.extend_from_slice(&data[start..at]);
    }
    out
}

/// Decodes a PackBits stream into exactly `expected` bytes.
fn rle_decode(data: &[u8], expected: usize) -> Result<Vec<u8>, FormatError> {
    let mut out = Vec::with_capacity(expected);
    let mut at = 0;
    while out.len() < expected {
        let Some(&control) = data.get(at) else {
            return Err(FormatError::LightRle("the stream ends early"));
        };
        at += 1;
        if control & 0x80 == 0 {
            let count = usize::from(control & 0x7F) + 1;
            let Some(literal) = data.get(at..at + count) else {
                return Err(FormatError::LightRle("a literal run is cut short"));
            };
            if out.len() + count > expected {
                return Err(FormatError::LightRle("a literal run overruns the section"));
            }
            out.extend_from_slice(literal);
            at += count;
        } else {
            let count = usize::from(control & 0x7F) + 2;
            let Some(&value) = data.get(at) else {
                return Err(FormatError::LightRle("a repeat run is cut short"));
            };
            at += 1;
            if out.len() + count > expected {
                return Err(FormatError::LightRle("a repeat run overruns the section"));
            }
            out.resize(out.len() + count, value);
        }
    }
    if at != data.len() {
        return Err(FormatError::LightRle("the stream carries trailing bytes"));
    }
    Ok(out)
}

/// Bytes the same value takes as an unsigned LEB128 `VarInt`.
fn varint_len(value: u32) -> usize {
    let mut value = value;
    let mut len = 1;
    while value >= 0x80 {
        value >>= 7;
        len += 1;
    }
    len
}

/// Decodes one chunk diff, verifying the checksum, every index and the light
/// block when version 2 carries one.
pub fn decode(bytes: &[u8]) -> Result<ChunkDiff, FormatError> {
    if bytes.len() < HEADER + CHECKSUM {
        return Err(FormatError::TooShort {
            len: bytes.len(),
            need: HEADER + CHECKSUM,
        });
    }
    let (body, tail) = bytes.split_at(bytes.len() - CHECKSUM);
    let stored = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
    if crc32(body) != stored {
        return Err(FormatError::Checksum);
    }
    if body[0..4] != MAGIC {
        return Err(FormatError::Magic);
    }
    let version = body[4];
    if version != VERSION && version != VERSION_CELLS_ONLY {
        return Err(FormatError::Version(version));
    }
    let chunk_x = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let chunk_z = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
    let declared = u32::from_le_bytes([body[13], body[14], body[15], body[16]]);
    let mut at = HEADER;
    let mut changes = Vec::new();
    let mut last = None;
    for _ in 0..declared {
        let Some(cell_bytes) = body.get(at..at + 4) else {
            return Err(FormatError::Truncated { declared });
        };
        let cell = u32::from_le_bytes([cell_bytes[0], cell_bytes[1], cell_bytes[2], cell_bytes[3]]);
        at += 4;
        let (state, next) = read_varint(body, at).ok_or(FormatError::Truncated { declared })?;
        at = next;
        if cell >= CELLS_PER_CHUNK {
            return Err(FormatError::Cell { index: cell });
        }
        if last.is_some_and(|previous| cell <= previous) {
            return Err(FormatError::Order { index: cell });
        }
        last = Some(cell);
        let state = i32::try_from(state).map_err(|_| FormatError::State)?;
        changes.push((cell, state));
    }
    let light = if version == VERSION_CELLS_ONLY {
        None
    } else {
        read_light(body, &mut at)?
    };
    if at != body.len() {
        return Err(FormatError::Trailing {
            extra: body.len() - at,
        });
    }
    Ok(ChunkDiff {
        chunk_x,
        chunk_z,
        changes,
        light,
    })
}

/// Reads the version-2 light block and moves `at` past it.
fn read_light(body: &[u8], at: &mut usize) -> Result<Option<ChunkLight>, FormatError> {
    let Some(&marker) = body.get(*at) else {
        return Err(FormatError::LightTruncated("marker"));
    };
    *at += 1;
    match marker {
        0 => Ok(None),
        1 => {
            let Some(flags) = body.get(*at..*at + 2 * LIGHT_SECTIONS) else {
                return Err(FormatError::LightTruncated("flags"));
            };
            *at += 2 * LIGHT_SECTIONS;
            let block_flags = &flags[..LIGHT_SECTIONS];
            let sky_flags = &flags[LIGHT_SECTIONS..];
            let block = read_layer(body, at, block_flags)?;
            let sky = read_layer(body, at, sky_flags)?;
            ChunkLight::from_flat(block, sky)
                .map(Some)
                .ok_or(FormatError::LightTruncated("arrays"))
        }
        other => Err(FormatError::LightMarker(other)),
    }
}

/// Reads one layer's flags and section payloads.
fn read_layer(body: &[u8], at: &mut usize, flags: &[u8]) -> Result<Vec<u8>, FormatError> {
    let mut out = vec![0_u8; LIGHT_SECTIONS * SECTION_BYTES];
    for (slot, &flag) in flags.iter().enumerate() {
        let target = &mut out[slot * SECTION_BYTES..][..SECTION_BYTES];
        match flag {
            FLAG_ZERO => {}
            FLAG_FULL => target.fill(0xFF),
            FLAG_RAW => {
                let Some(raw) = body.get(*at..*at + SECTION_BYTES) else {
                    return Err(FormatError::LightTruncated("arrays"));
                };
                target.copy_from_slice(raw);
                *at += SECTION_BYTES;
            }
            FLAG_RLE => {
                let (len, next) = read_varint(body, *at)
                    .ok_or(FormatError::LightRle("the length is cut short"))?;
                *at = next;
                let len = len as usize;
                let Some(stream) = body.get(*at..*at + len) else {
                    return Err(FormatError::LightRle("the stream is cut short"));
                };
                *at += len;
                let decoded = rle_decode(stream, SECTION_BYTES)?;
                target.copy_from_slice(&decoded);
            }
            other => return Err(FormatError::LightFlag { slot, flag: other }),
        }
    }
    Ok(out)
}

/// Appends `value` as an unsigned LEB128 VarInt.
fn write_varint(out: &mut Vec<u8>, value: u32) {
    let mut value = value;
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Reads an unsigned LEB128 VarInt at `at`; `None` on a short or overlong one.
fn read_varint(bytes: &[u8], mut at: usize) -> Option<(u32, usize)> {
    let mut value = 0_u32;
    let mut shift = 0;
    loop {
        let byte = *bytes.get(at)?;
        at += 1;
        if shift == 28 && byte > 0x0F {
            return None;
        }
        value |= u32::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some((value, at));
        }
        shift += 7;
        if shift > 28 {
            return None;
        }
    }
}

/// CRC-32 (IEEE 802.3, the `crc32fast`/zlib polynomial), bitwise.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The standard CRC-32 check value; a wrong polynomial or reflection
    /// cannot pass it.
    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    /// A diff round-trips, including negative chunk coordinates and the
    /// highest cell of the chunk.
    #[test]
    fn a_diff_roundtrips() {
        let diff = ChunkDiff {
            chunk_x: -1,
            chunk_z: -2,
            changes: vec![(0, 0), (32872, 18445), (CELLS_PER_CHUNK - 1, 1)],
            light: None,
        };
        assert_eq!(decode(&encode(&diff)).expect("decodable"), diff);
    }

    /// A version-2 document keeps the two light layers, including the
    /// all-zero and all-`0xFF` section flags.
    #[test]
    fn a_diff_with_light_roundtrips() {
        let mut block = vec![0_u8; LIGHT_SECTIONS * 2048];
        block[..2048].fill(0xFF);
        block[2048..4096].fill(0x42);
        let mut sky = vec![0_u8; LIGHT_SECTIONS * 2048];
        sky[2 * 2048..3 * 2048].fill(0x0F);
        let light = ChunkLight::from_flat(block, sky).expect("two full layers");
        let diff = ChunkDiff {
            chunk_x: 4,
            chunk_z: -5,
            changes: vec![(9, 1)],
            light: Some(light),
        };
        let bytes = encode(&diff);
        assert_eq!(
            bytes[HEADER + 5],
            1,
            "the marker follows the one change record"
        );
        assert_eq!(decode(&bytes).expect("decodable"), diff);
    }

    /// A version-1 document (cells only) is still read; its missing light is
    /// the migration input, not an error.
    #[test]
    fn a_version_one_document_is_still_read() {
        let diff = ChunkDiff {
            chunk_x: 1,
            chunk_z: 2,
            changes: vec![(3, 1)],
            light: None,
        };
        let mut bytes = encode(&diff);
        // Rebuild it as v1: header, one record, checksum, no light marker.
        let record = bytes[HEADER..HEADER + 5].to_vec();
        let mut v1 = Vec::new();
        v1.extend_from_slice(&bytes[..4]);
        v1.push(VERSION_CELLS_ONLY);
        v1.extend_from_slice(&bytes[5..HEADER]);
        v1.extend_from_slice(&record);
        let crc = crc32(&v1);
        v1.extend_from_slice(&crc.to_le_bytes());
        bytes = v1;
        assert_eq!(decode(&bytes).expect("v1 is readable"), diff);
    }

    /// An empty diff (a chunk back at the template) is a valid version-2
    /// document with only the "no light" marker.
    #[test]
    fn an_empty_diff_roundtrips() {
        let diff = ChunkDiff {
            chunk_x: 3,
            chunk_z: -4,
            changes: Vec::new(),
            light: None,
        };
        let bytes = encode(&diff);
        assert_eq!(bytes.len(), HEADER + 1 + CHECKSUM);
        assert_eq!(decode(&bytes).expect("decodable"), diff);
        assert!(diff.is_empty());
    }

    /// A flipped byte is caught by the checksum, not applied.
    #[test]
    fn a_damaged_document_is_refused() {
        let diff = ChunkDiff {
            chunk_x: 0,
            chunk_z: 0,
            changes: vec![(7, 1)],
            light: None,
        };
        let mut bytes = encode(&diff);
        bytes[HEADER] ^= 0x01;
        assert_eq!(decode(&bytes), Err(FormatError::Checksum));
    }

    /// Another magic and another version are named, not guessed.
    #[test]
    fn a_foreign_magic_or_version_is_named() {
        let diff = ChunkDiff {
            chunk_x: 0,
            chunk_z: 0,
            changes: Vec::new(),
            light: None,
        };
        let mut bytes = encode(&diff);
        bytes[0] = b'X';
        let crc = crc32(&bytes[..bytes.len() - CHECKSUM]);
        let len = bytes.len();
        bytes[len - CHECKSUM..].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode(&bytes), Err(FormatError::Magic));

        let mut bytes = encode(&diff);
        bytes[4] = 9;
        let crc = crc32(&bytes[..bytes.len() - CHECKSUM]);
        let len = bytes.len();
        bytes[len - CHECKSUM..].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode(&bytes), Err(FormatError::Version(9)));
    }

    /// Records must ascend, and a cell outside the chunk is refused.
    #[test]
    fn a_bad_cell_record_is_refused() {
        let diff = ChunkDiff {
            chunk_x: 0,
            chunk_z: 0,
            changes: vec![(8, 1), (7, 2)],
            light: None,
        };
        assert_eq!(decode(&encode(&diff)), Err(FormatError::Order { index: 7 }));

        let diff = ChunkDiff {
            chunk_x: 0,
            chunk_z: 0,
            changes: vec![(CELLS_PER_CHUNK, 1)],
            light: None,
        };
        assert_eq!(
            decode(&encode(&diff)),
            Err(FormatError::Cell {
                index: CELLS_PER_CHUNK
            })
        );
    }

    /// A bad light marker, flag byte or a short raw section is named, not
    /// guessed from the rest of the document.
    #[test]
    fn a_bad_light_block_is_refused() {
        let diff = ChunkDiff {
            chunk_x: 0,
            chunk_z: 0,
            changes: Vec::new(),
            light: Some(ChunkLight::zeroed()),
        };
        let bytes = encode(&diff);
        let marker = HEADER;

        let mut bad = bytes.clone();
        bad[marker] = 7;
        let crc = crc32(&bad[..bad.len() - CHECKSUM]);
        let len = bad.len();
        bad[len - CHECKSUM..].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(decode(&bad), Err(FormatError::LightMarker(7)));

        let mut bad = bytes.clone();
        bad[marker + 1] = 4;
        let crc = crc32(&bad[..bad.len() - CHECKSUM]);
        let len = bad.len();
        bad[len - CHECKSUM..].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(
            decode(&bad),
            Err(FormatError::LightFlag { slot: 0, flag: 4 })
        );

        let mut short = bytes;
        short.truncate(short.len() - CHECKSUM);
        short.truncate(short.len() - 2);
        let crc = crc32(&short);
        short.extend_from_slice(&crc.to_le_bytes());
        assert!(matches!(
            decode(&short),
            Err(FormatError::LightTruncated(_))
        ));
    }

    /// The RLE codec round-trips every pattern shape and never grows a section
    /// beyond one control byte per 128 input bytes.
    #[test]
    fn the_rle_codec_roundtrips_every_pattern() {
        let patterns: Vec<Vec<u8>> = vec![
            vec![0x00; SECTION_BYTES],
            vec![0xFF; SECTION_BYTES],
            (0..SECTION_BYTES).map(|i| (i % 7) as u8).collect(),
            (0..SECTION_BYTES)
                .map(|i| if i < 1000 { 0x0F } else { 0x00 })
                .collect(),
            (0..SECTION_BYTES)
                .map(|i| ((i * 31 + i / 5) % 256) as u8)
                .collect(),
            (0..SECTION_BYTES)
                .map(|i| if i % 2 == 0 { 0xAA } else { 0x55 })
                .collect(),
        ];
        for pattern in patterns {
            let encoded = rle_encode(&pattern);
            assert!(
                encoded.len() <= pattern.len() + pattern.len() / 128 + 1,
                "the codec grew a {}-byte section to {}",
                pattern.len(),
                encoded.len()
            );
            assert_eq!(
                rle_decode(&encoded, pattern.len()).expect("decodable"),
                pattern
            );
        }
    }

    /// A malformed RLE stream is named, not guessed: a short run, a run that
    /// overruns the section and trailing bytes.
    #[test]
    fn a_malformed_rle_stream_is_refused() {
        assert_eq!(
            rle_decode(&[0x00], 4),
            Err(FormatError::LightRle("a literal run is cut short"))
        );
        assert_eq!(
            rle_decode(&[0xFF, 0x00], 1),
            Err(FormatError::LightRle("a repeat run overruns the section"))
        );
        assert_eq!(
            rle_decode(&[0x00, 0xAA, 0x00], 1),
            Err(FormatError::LightRle("the stream carries trailing bytes"))
        );
    }

    /// A compressible section is stored as RLE and makes the document smaller
    /// than the raw variant would be.
    #[test]
    fn a_compressible_section_uses_rle() {
        let mut block = vec![0_u8; LIGHT_SECTIONS * SECTION_BYTES];
        for (i, byte) in block[..SECTION_BYTES].iter_mut().enumerate() {
            *byte = if i < 1000 { 0x0F } else { 0x00 };
        }
        let light = ChunkLight::from_flat(block, vec![0_u8; LIGHT_SECTIONS * SECTION_BYTES])
            .expect("two full layers");
        let diff = ChunkDiff {
            chunk_x: 0,
            chunk_z: 0,
            changes: Vec::new(),
            light: Some(light),
        };
        let bytes = encode(&diff);
        // With no changes, the marker sits at HEADER and the block flags drop
        // right after it.
        assert_eq!(bytes[HEADER], 1, "the light marker");
        assert_eq!(bytes[HEADER + 1], FLAG_RLE, "section 0 is RLE");
        assert!(
            bytes.len() < HEADER + 1 + 2 * LIGHT_SECTIONS + SECTION_BYTES + CHECKSUM,
            "RLE must beat one raw section"
        );
        assert_eq!(decode(&bytes).expect("decodable"), diff);
    }

    /// An old version-2 document that stored a compressible section raw is
    /// read without loss and re-encodes as RLE on the next write (the
    /// migration rule of Шаг 34b/35).
    #[test]
    fn a_raw_section_from_an_old_document_is_rewritten_as_rle() {
        let section: Vec<u8> = vec![0x0F; SECTION_BYTES];
        let old = raw_v2_document(&section);
        let diff = decode(&old).expect("the old document still decodes");
        assert_eq!(
            diff.light.as_ref().expect("light").block_slot(0),
            &section[..]
        );
        let new = encode(&diff);
        assert!(new.len() < old.len(), "RLE shrinks the re-encoded document");
        assert_eq!(new[HEADER + 1], FLAG_RLE);
        assert_eq!(decode(&new).expect("decodable"), diff);
    }

    /// A version-2 document with a flag-3 section whose stream is short is
    /// refused at the document level too.
    #[test]
    fn a_document_with_a_broken_rle_section_is_refused() {
        let bytes = rle_v2_document(&[0x00]);
        assert_eq!(
            decode(&bytes),
            Err(FormatError::LightRle("a literal run is cut short"))
        );
    }

    /// Builds a version-2 document whose block layer stores `section` raw
    /// (flag 2), the way the pre-RLE writer did.
    fn raw_v2_document(section: &[u8]) -> Vec<u8> {
        let mut block_flags = [FLAG_ZERO; LIGHT_SECTIONS];
        block_flags[0] = FLAG_RAW;
        let mut bytes = v2_frame(&block_flags);
        bytes.extend_from_slice(section);
        finish(bytes)
    }

    /// Builds a version-2 document whose block layer stores `stream` as RLE
    /// (flag 3).
    fn rle_v2_document(stream: &[u8]) -> Vec<u8> {
        let mut block_flags = [FLAG_ZERO; LIGHT_SECTIONS];
        block_flags[0] = FLAG_RLE;
        let mut bytes = v2_frame(&block_flags);
        write_varint(&mut bytes, stream.len() as u32);
        bytes.extend_from_slice(stream);
        finish(bytes)
    }

    /// Header, marker and both flag arrays for a light document with no
    /// changes.
    fn v2_frame(block_flags: &[u8; LIGHT_SECTIONS]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&MAGIC);
        bytes.push(VERSION);
        bytes.extend_from_slice(&0_i32.to_le_bytes());
        bytes.extend_from_slice(&0_i32.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.push(1);
        bytes.extend_from_slice(block_flags);
        bytes.extend_from_slice(&[FLAG_ZERO; LIGHT_SECTIONS]);
        bytes
    }

    /// Appends the checksum.
    fn finish(mut bytes: Vec<u8>) -> Vec<u8> {
        let crc = crc32(&bytes);
        bytes.extend_from_slice(&crc.to_le_bytes());
        bytes
    }
}
