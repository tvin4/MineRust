//! `LpVec3`: the low-precision velocity vector of 26.3 `add_entity` and
//! `set_entity_motion` (step 50a).
//!
//! SOURCE: vanilla traces s50vec (25+ samples, thresholds and continuation)
//! and the 49b table. The format was reconstructed from those recordings, not
//! from vanilla code:
//!
//! - a zero vector is the single byte `0x00`;
//! - otherwise six bytes: `v = b0 | b1 << 8 | u32_be(b2..b5) << 16`, with
//!   `base = v & 3` (1..3), `continuation = (v >> 2) & 1`,
//!   `x = (v >> 3) & 0x7fff`, `y = (v >> 18) & 0x7fff`,
//!   `z = (v >> 33) & 0x7fff`;
//! - component `= (raw * 2 / 32766 - 1) * scale`, where `scale = base` or,
//!   when the continuation bit is set, `scale = (extra << 2) | base` with
//!   `extra` a `VarInt` right after the six bytes.
//!
//! The zero threshold is the squared length `< 1e-9` (samples: 3e-5 is zero,
//! 6e-5 is not) — `unverified` boundary between 3e-5 and 6e-5.
//!
//! Encoding picks `scale = max(1, ceil(max|c|))`, clamps the raw component to
//! `0..=32766` and writes the continuation `VarInt` when `scale > 3`.

use crate::codec::{CodecError, PacketReader};

/// Squared length below which the vector is written as the one-byte zero.
pub const LP_VEC3_ZERO_SQUARED: f64 = 1e-9;

/// The largest raw component the 15-bit fields hold.
const LP_VEC3_MAX_RAW: f64 = 32766.0;

/// Encodes a velocity vector (step 50a).
pub fn encode_lp_vec3(v: [f64; 3]) -> Vec<u8> {
    if v[0] * v[0] + v[1] * v[1] + v[2] * v[2] < LP_VEC3_ZERO_SQUARED {
        return vec![0];
    }
    let max = v[0].abs().max(v[1].abs()).max(v[2].abs());
    let scale = (max.ceil() as i64).max(1) as u32;
    let base = scale & 3;
    let extra = scale >> 2;
    let raw = |c: f64| -> u64 {
        let fraction = (c / f64::from(scale) + 1.0) / 2.0 * LP_VEC3_MAX_RAW;
        fraction.round().clamp(0.0, LP_VEC3_MAX_RAW) as u64
    };
    let mut packed: u64 = u64::from(base);
    if extra > 0 {
        packed |= 1 << 2;
    }
    packed |= raw(v[0]) << 3;
    packed |= raw(v[1]) << 18;
    packed |= raw(v[2]) << 33;
    let mut out = Vec::with_capacity(7);
    out.push((packed & 0xff) as u8);
    out.push(((packed >> 8) & 0xff) as u8);
    out.extend_from_slice(&((packed >> 16) as u32).to_be_bytes());
    if extra > 0 {
        let mut extra_bytes = Vec::new();
        crate::codec::encode_varint(extra as i32, &mut extra_bytes);
        out.extend_from_slice(&extra_bytes);
    }
    out
}

/// Decodes a velocity vector from the reader (step 50a).
pub fn decode_lp_vec3(reader: &mut PacketReader<'_>) -> Result<[f64; 3], CodecError> {
    let first = reader.read_u8()?;
    if first == 0 {
        return Ok([0.0, 0.0, 0.0]);
    }
    let rest = reader.read_bytes(5)?;
    let mut bytes = [0u8; 6];
    bytes[0] = first;
    bytes[1..].copy_from_slice(rest);
    decode_lp_vec3_bytes_inner(&bytes, reader)
}

/// Decodes a vector from a standalone slice, returning the bytes consumed.
///
/// Used by the `add_entity` tail, where the vector sits inside a larger blob.
pub fn decode_lp_vec3_slice(bytes: &[u8]) -> Result<([f64; 3], usize), CodecError> {
    if bytes.is_empty() {
        return Err(CodecError::UnexpectedEof);
    }
    if bytes[0] == 0 {
        return Ok(([0.0, 0.0, 0.0], 1));
    }
    if bytes.len() < 6 {
        return Err(CodecError::UnexpectedEof);
    }
    let mut head = [0u8; 6];
    head.copy_from_slice(&bytes[..6]);
    let mut fake = PacketReader::new(&bytes[6..]);
    let vector = decode_lp_vec3_bytes_inner(&head, &mut fake)?;
    let consumed = 6 + (bytes.len() - 6) - fake.remaining();
    Ok((vector, consumed))
}

fn decode_lp_vec3_bytes_inner(
    bytes: &[u8; 6],
    reader: &mut PacketReader<'_>,
) -> Result<[f64; 3], CodecError> {
    let packed = u64::from(bytes[0])
        | (u64::from(bytes[1]) << 8)
        | (u64::from(u32::from_be_bytes([bytes[2], bytes[3], bytes[4], bytes[5]])) << 16);
    let base = (packed & 3) as u32;
    let continuation = (packed >> 2) & 1;
    let mut scale = base;
    if continuation == 1 {
        let extra = reader.read_varint()?;
        if extra < 0 {
            return Err(CodecError::NegativeLength(extra));
        }
        scale |= (extra as u32) << 2;
    }
    let component =
        |raw: u64| -> f64 { (raw as f64 * 2.0 / LP_VEC3_MAX_RAW - 1.0) * f64::from(scale) };
    Ok([
        component((packed >> 3) & 0x7fff),
        component((packed >> 18) & 0x7fff),
        component((packed >> 33) & 0x7fff),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len() / 2)
            .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).expect("hex"))
            .collect()
    }

    /// Byte samples from the 49b table and the s50vec sweep (step 50a):
    /// thresholds, scales 1..3 and continuation samples (scale > 3).
    const SAMPLES: &[(&str, [f64; 3])] = &[
        ("00", [0.0, 0.0, 0.0]),
        ("01007ffefffe", [0.00006, 0.0, 0.0]),
        ("f1ff7ffefffd", [-0.00006, 0.0, 0.0]),
        ("09007ffefffe", [0.0001, 0.0, 0.0]),
        ("2933a6653332", [0.1, 0.2, 0.3]),
        ("c9ccb3310cc9", [-0.1, 0.05, 0.4]),
        ("f9ff7ffefffe", [0.5, 0.0, 0.0]),
        ("f9ff7ffeb331", [0.0, -0.3, 0.0]),
        ("f9ffbffefffd", [0.0, 0.0, 0.5]),
        ("f1ff7ffeffff", [1.0, 0.0, 0.0]),
        ("f27f7ffeffff", [1.5, 0.0, 0.0]),
        ("f2ff7ffeffff", [2.0, 0.0, 0.0]),
        ("a3aa7ffeffff", [2.5, 0.0, 0.0]),
        ("f3ff7ffeffff", [3.0, 0.0, 0.0]),
        ("f1fffffdfffb", [1.0, 1.0, 1.0]),
        ("81018041003e", [0.003, 0.001, 0.002]),
        ("4b5595540003", [2.0, -3.0, 0.5]),
        ("010020013ffd", [-0.5, 0.25, -0.75]),
        ("71ff7ffeffff", [0.999, 0.0, 0.0]),
        ("f4bf7ffeffff01", [3.5, 0.0, 0.0]),
        ("f5ff7ffeffff01", [5.0, 0.0, 0.0]),
        ("f6ff7ffeffff02", [10.0, 0.0, 0.0]),
        ("05007ffefffc01", [-5.0, 0.0, 0.0]),
        ("06007ffefffc02", [-10.0, 0.0, 0.0]),
        ("feff7ffe000102", [0.0, -10.0, 0.0]),
    ];

    #[test]
    fn decoded_samples_match_the_vanilla_motion() {
        for (raw, want) in SAMPLES {
            let (got, consumed) = decode_lp_vec3_slice(&hex(raw)).expect("decodable");
            assert_eq!(consumed, raw.len() / 2, "consumed {raw}");
            for k in 0..3 {
                assert!(
                    (got[k] - want[k]).abs() < 3e-4,
                    "{raw}: component {k} got {} want {}",
                    got[k],
                    want[k]
                );
            }
        }
    }

    #[test]
    fn encode_roundtrips_and_reproduces_the_recorded_bytes() {
        for (raw, want) in SAMPLES {
            let bytes = hex(raw);
            let (decoded, _) = decode_lp_vec3_slice(&bytes).expect("decodable");
            assert_eq!(encode_lp_vec3(decoded), bytes, "re-encode {raw}");
            assert_eq!(encode_lp_vec3(*want), bytes, "encode {raw}");
        }
    }
}
