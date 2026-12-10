//! Small deterministic random stream for block-drop scatter (Шаг 52c).
//!
//! A dropped item's scatter — the ±0.25 of its position and the ±0.1 of its
//! velocity (Шаг 51a2/51d) — and its uuid are random in vanilla. Here they come
//! from a SplitMix64 stream owned by the scheduler: the same seed always draws
//! the same series, so the replay journal and the byte tests stay reproducible,
//! while two items still get two different offsets and uuids.
//!
//! Vanilla draws these from the level's `RandomSource`, seeded by the world
//! seed; matching that stream is **not** attempted and is recorded as debt
//! (`docs/STEP40-VANILLA-TRACES.md` 7.13). Determinism, not vanilla parity of
//! the scatter, is what this module gives.

use protocol::Uuid;

/// SplitMix64 stream.
#[derive(Debug, Clone, Default)]
pub struct DropRng {
    state: u64,
}

impl DropRng {
    /// A stream from `seed`; the same seed always yields the same series.
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The next 64 random bits (SplitMix64).
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A uniform value in `[-1, 1)` (53 random mantissa bits).
    pub fn signed(&mut self) -> f64 {
        let unit = (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        unit * 2.0 - 1.0
    }

    /// A fresh uuid with the version-4 and variant bits set, so it looks like
    /// a random uuid on the wire.
    pub fn fill_uuid(&mut self) -> Uuid {
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&self.next_u64().to_be_bytes());
        bytes[8..].copy_from_slice(&self.next_u64().to_be_bytes());
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_yields_the_same_series() {
        let mut a = DropRng::new(42);
        let mut b = DropRng::new(42);
        for _ in 0..16 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut a = DropRng::new(42);
        let mut b = DropRng::new(43);
        assert_ne!(a.next_u64(), b.next_u64());
    }

    #[test]
    fn signed_values_stay_in_range() {
        let mut rng = DropRng::new(7);
        for _ in 0..1000 {
            let value = rng.signed();
            assert!((-1.0..1.0).contains(&value), "out of range: {value}");
        }
    }

    #[test]
    fn uuids_are_distinct_and_well_formed() {
        let mut rng = DropRng::new(1);
        let first = rng.fill_uuid();
        let second = rng.fill_uuid();
        assert_ne!(first, second);
        assert_eq!(first[6] & 0xf0, 0x40, "version 4 nibble");
        assert_eq!(first[8] & 0xc0, 0x80, "variant bits");
    }
}
