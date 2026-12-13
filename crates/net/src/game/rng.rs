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

/// The position stream of one chunk's random ticks (Шаг 66f).
///
/// The derivation of a position from the stream state is the vanilla rule,
/// read locally and written down in `docs/specs-notes/random-ticks.md`:
/// a 32-bit wrapping `state = state * 3 + 1013904223`, then `state >> 2` cut
/// into three 4-bit offsets — x from bits 2..5, z from bits 10..13, y from
/// bits 18..21. The initial state is ours (counter-based, see
/// [`random_tick_seed`]); vanilla seeds it from a thread-local random long,
/// so the exact series is not reproducible even across two vanilla runs.
#[derive(Debug, Clone, Default)]
pub struct PosStream {
    state: i32,
}

impl PosStream {
    /// A stream from a 32-bit initial state.
    pub fn new(seed: u32) -> Self {
        Self { state: seed as i32 }
    }

    /// The next `(dx, dz, dy)` offsets inside a 16×16×16 section.
    pub fn next(&mut self) -> (i32, i32, i32) {
        self.state = self.state.wrapping_mul(3).wrapping_add(1_013_904_223);
        let value = self.state >> 2;
        (value & 15, (value >> 8) & 15, (value >> 16) & 15)
    }
}

/// The stream seed of one chunk on one tick: counter-based, so the value
/// depends only on `(world seed, tick, chunk)` and never on which worker
/// ticks the chunk or in which order the chunks are visited (Шаг 66f).
pub fn random_tick_seed(world_seed: i64, tick: u64, chunk_x: i32, chunk_z: i32) -> u32 {
    let counter = (world_seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ tick.wrapping_mul(0xD1B5_4A32_D192_ED03)
        ^ ((chunk_x as u32 as u64) << 32)
        ^ (chunk_z as u32 as u64);
    mix64(counter) as u32
}

/// The SplitMix64 finaliser over one word.
fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two rules of a random-tick position stream (Шаг 66f): the same
    /// `(seed, tick, chunk)` always yields the same series, and a different
    /// tick or chunk yields a different one.
    #[test]
    fn the_same_counter_yields_the_same_position_series() {
        let mut a = PosStream::new(random_tick_seed(7, 100, 3, -4));
        let mut b = PosStream::new(random_tick_seed(7, 100, 3, -4));
        for _ in 0..64 {
            assert_eq!(a.next(), b.next());
        }
        let first = random_tick_seed(7, 100, 3, -4);
        assert_ne!(first, random_tick_seed(7, 101, 3, -4), "tick matters");
        assert_ne!(first, random_tick_seed(7, 100, 4, -4), "chunk x matters");
        assert_ne!(first, random_tick_seed(7, 100, 3, -3), "chunk z matters");
        assert_ne!(first, random_tick_seed(8, 100, 3, -4), "world seed matters");
    }

    /// The offsets stay inside the 16×16×16 section.
    #[test]
    fn position_offsets_stay_inside_the_section() {
        let mut stream = PosStream::new(12345);
        for _ in 0..10_000 {
            let (x, z, y) = stream.next();
            assert!((0..16).contains(&x), "x offset {x}");
            assert!((0..16).contains(&z), "z offset {z}");
            assert!((0..16).contains(&y), "y offset {y}");
        }
    }

    /// A χ² goodness-of-fit check of the per-chunk streams (Шаг 66f): one
    /// position drawn from each of 200 000 `(seed, tick, chunk)` counters,
    /// 16 bins per axis. The 0.1 % critical value of χ² with 15 degrees of
    /// freedom is 37.7; the bound below is 50, so a real bias fails the test.
    #[test]
    fn the_position_streams_are_uniform_in_every_axis() {
        const SAMPLES: usize = 200_000;
        let mut x_bins = [0usize; 16];
        let mut z_bins = [0usize; 16];
        let mut y_bins = [0usize; 16];
        for k in 0..SAMPLES {
            let tick = k as u64;
            let chunk_x = (k / 64) as i32;
            let chunk_z = (k % 4096) as i32;
            let mut stream = PosStream::new(random_tick_seed(12345, tick, chunk_x, chunk_z));
            let (x, z, y) = stream.next();
            x_bins[x as usize] += 1;
            z_bins[z as usize] += 1;
            y_bins[y as usize] += 1;
        }
        let expected = SAMPLES as f64 / 16.0;
        for (axis, bins) in [("x", x_bins), ("z", z_bins), ("y", y_bins)] {
            let chi2: f64 = bins
                .iter()
                .map(|count| {
                    let difference = *count as f64 - expected;
                    difference * difference / expected
                })
                .sum();
            assert!(chi2 < 50.0, "{axis} axis χ² = {chi2:.1}, expected < 50");
        }
    }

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
