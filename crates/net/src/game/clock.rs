//! The shared world clock (Шаг 37b).
//!
//! One clock per running world, shared between the game thread (which advances
//! it every tick and broadcasts `set_time`), the join path (which reads a
//! snapshot) and `/time` (which reads and moves it). Atomics only: the tick
//! must not take a `Mutex` (AGENTS.md).
//!
//! SOURCE: the live probe `crates/parity/tests/step37_time_probe.rs`
//! (`target/parity/step37-time-*.json`): `game_time` is the world age and grows
//! every tick regardless of `advance_time`; the day clock (`day_ticks`, sent as
//! `ClockUpdate::total_ticks`) grows only while `advance_time` is on and freezes
//! at `rate = 0.0` otherwise. `docs/TESTING.md` §3.9.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// One read of the clock, copied for a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockSnapshot {
    /// World age in ticks (`SetTime::game_time`).
    pub game_time: i64,
    /// Day-clock total ticks (`ClockUpdate::total_ticks`); frozen when
    /// `advance_time` is off.
    pub day_ticks: i64,
    /// Whether one tick moves `day_ticks`.
    pub advance_time: bool,
}

/// The world age and the day clock.
#[derive(Debug)]
pub struct WorldClock {
    game_time: AtomicU64,
    day_ticks: AtomicU64,
    advance_time: AtomicBool,
}

impl WorldClock {
    /// A clock starting at zero, advancing (or not) according to the config.
    pub fn new(advance_time: bool) -> Self {
        Self {
            game_time: AtomicU64::new(0),
            day_ticks: AtomicU64::new(0),
            advance_time: AtomicBool::new(advance_time),
        }
    }

    /// A clock restored from a save (`game_time`, `day_ticks`).
    pub fn restored(game_time: i64, day_ticks: i64, advance_time: bool) -> Self {
        Self {
            game_time: AtomicU64::new(game_time.max(0) as u64),
            day_ticks: AtomicU64::new(day_ticks.max(0) as u64),
            advance_time: AtomicBool::new(advance_time),
        }
    }

    /// Advances one tick: the world age always, the day clock only when
    /// `advance_time` is on.
    pub fn advance(&self) {
        self.game_time.fetch_add(1, Ordering::Relaxed);
        if self.advance_time.load(Ordering::Relaxed) {
            self.day_ticks.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Reads the clock for a packet.
    pub fn snapshot(&self) -> ClockSnapshot {
        ClockSnapshot {
            game_time: self.game_time.load(Ordering::Relaxed) as i64,
            day_ticks: self.day_ticks.load(Ordering::Relaxed) as i64,
            advance_time: self.advance_time.load(Ordering::Relaxed),
        }
    }

    /// The world age only (for `/time query gametime`).
    pub fn game_time(&self) -> i64 {
        self.game_time.load(Ordering::Relaxed) as i64
    }

    /// The day-clock total ticks (for `/time query time`).
    pub fn day_ticks(&self) -> i64 {
        self.day_ticks.load(Ordering::Relaxed) as i64
    }

    /// Replaces the day clock (`/time set`).
    pub fn set_day_ticks(&self, ticks: i64) {
        self.day_ticks.store(ticks.max(0) as u64, Ordering::Relaxed);
    }

    /// Moves the day clock forward (`/time add`).
    pub fn add_day_ticks(&self, ticks: i64) {
        if ticks >= 0 {
            self.day_ticks.fetch_add(ticks as u64, Ordering::Relaxed);
        } else {
            let back = ticks.unsigned_abs();
            let current = self.day_ticks.load(Ordering::Relaxed);
            self.day_ticks
                .store(current.saturating_sub(back), Ordering::Relaxed);
        }
    }

    /// Whether the day clock advances.
    pub fn advance_time(&self) -> bool {
        self.advance_time.load(Ordering::Relaxed)
    }

    /// Turns the day clock on or off.
    pub fn set_advance_time(&self, on: bool) {
        self.advance_time.store(on, Ordering::Relaxed);
    }
}

impl Default for WorldClock {
    fn default() -> Self {
        Self::new(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_age_always_grows_but_the_day_clock_freezes() {
        let clock = WorldClock::new(true);
        for _ in 0..20 {
            clock.advance();
        }
        assert_eq!(clock.snapshot().game_time, 20);
        assert_eq!(clock.day_ticks(), 20);

        clock.set_advance_time(false);
        for _ in 0..5 {
            clock.advance();
        }
        let snapshot = clock.snapshot();
        assert_eq!(snapshot.game_time, 25, "the world age keeps growing");
        assert_eq!(snapshot.day_ticks, 20, "the day clock froze");
        assert!(!snapshot.advance_time);
    }

    #[test]
    fn set_and_add_move_the_day_clock() {
        let clock = WorldClock::new(true);
        clock.set_day_ticks(25_000);
        assert_eq!(clock.day_ticks(), 25_000);
        clock.add_day_ticks(1_000);
        assert_eq!(clock.day_ticks(), 26_000);
        clock.add_day_ticks(-1_000);
        assert_eq!(clock.day_ticks(), 25_000);
        clock.add_day_ticks(-100_000);
        assert_eq!(clock.day_ticks(), 0, "never negative");
    }

    #[test]
    fn restored_keeps_values_and_advance_flag() {
        let clock = WorldClock::restored(1_417, 1_371, false);
        let snapshot = clock.snapshot();
        assert_eq!(snapshot.game_time, 1_417);
        assert_eq!(snapshot.day_ticks, 1_371);
        assert!(!snapshot.advance_time);
    }
}
