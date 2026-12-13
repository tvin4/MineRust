//! The scheduled-tick queue (Шаг 77b).
//!
//! A scheduled tick is `(position, kind, due)`. Vanilla keeps one queue per
//! level (a priority queue per chunk) and pops every entry whose due tick is at
//! or before the current game time. Our queue is a `BTreeMap` keyed by
//! `(due, x, y, z, kind)`: the order is fully deterministic without sorting in
//! the tick's hot path, a repeated schedule of the same `(position, kind)`
//! replaces the old due (vanilla deduplicates the same way), and the queue
//! lives in the [`Scheduler`](super::scheduler::Scheduler) — the game thread
//! owns it, no lock is taken.
//!
//! SOURCE: the vanilla tick scheduler, read locally
//! (`docs/audit/neighbor-updates.md` §1.4); order, dedupe and the drain rule are
//! covered by the tests below.

use std::collections::BTreeMap;

use protocol::Position;

/// The kind of a scheduled tick (the vanilla fluid/block split, widened later).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TickKind {
    /// A block tick (`scheduledTick` of a block state).
    Block,
    /// A fluid tick.
    Fluid,
}

/// The map key of one pending tick: `(due, x, y, z, kind)`.
pub type TickKey = (u64, i32, i32, i32, TickKind);

/// The map key of one position and kind: `(x, y, z, kind)`.
pub type PositionKey = (i32, i32, i32, TickKind);

/// A deterministic queue of scheduled ticks.
#[derive(Debug, Clone, Default)]
pub struct ScheduledTicks {
    /// `(due, x, y, z, kind)` → the sequence number that made the entry, so a
    /// repeated schedule can be found and replaced.
    entries: BTreeMap<TickKey, u64>,
    /// `(x, y, z, kind)` → the current key, for the dedupe on schedule.
    by_position: BTreeMap<PositionKey, TickKey>,
    /// Monotonic counter of schedules (records the last writer).
    sequence: u64,
}

impl ScheduledTicks {
    /// An empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Schedules `kind` at `position` for `due`; a pending entry of the same
    /// position and kind is replaced (vanilla keeps the newest due).
    pub fn schedule(&mut self, due: u64, position: Position, kind: TickKind) {
        self.sequence = self.sequence.wrapping_add(1);
        let key: TickKey = (due, position.x, position.y, position.z, kind);
        let position_key: PositionKey = (position.x, position.y, position.z, kind);
        if let Some(old) = self.by_position.insert(position_key, key) {
            self.entries.remove(&old);
        }
        self.entries.insert(key, self.sequence);
    }

    /// Whether a tick for `position`/`kind` is pending (any due).
    pub fn is_scheduled(&self, position: Position, kind: TickKind) -> bool {
        self.by_position
            .contains_key(&(position.x, position.y, position.z, kind))
    }

    /// Removes and returns every entry due at or before `tick`, in the
    /// canonical order `(due, x, y, z, kind)`.
    pub fn take_due(&mut self, tick: u64) -> Vec<(Position, TickKind)> {
        let mut due = Vec::new();
        while let Some((&key, _)) = self.entries.iter().next() {
            if key.0 > tick {
                break;
            }
            self.entries.remove(&key);
            self.by_position.remove(&(key.1, key.2, key.3, key.4));
            due.push((
                Position {
                    x: key.1,
                    y: key.2,
                    z: key.3,
                },
                key.4,
            ));
        }
        due
    }

    /// How many entries are pending.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the queue is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(x: i32, y: i32, z: i32) -> Position {
        Position { x, y, z }
    }

    #[test]
    fn due_entries_come_out_in_the_canonical_order() {
        let mut queue = ScheduledTicks::new();
        queue.schedule(10, pos(5, 64, 5), TickKind::Block);
        queue.schedule(10, pos(1, 64, 1), TickKind::Fluid);
        queue.schedule(5, pos(9, 64, 9), TickKind::Block);
        queue.schedule(10, pos(1, 64, 1), TickKind::Block);
        let due = queue.take_due(10);
        let expected = vec![
            (pos(9, 64, 9), TickKind::Block),
            (pos(1, 64, 1), TickKind::Block),
            (pos(1, 64, 1), TickKind::Fluid),
            (pos(5, 64, 5), TickKind::Block),
        ];
        assert_eq!(due, expected);
        assert!(queue.is_empty());
    }

    #[test]
    fn a_future_entry_is_not_taken_early() {
        let mut queue = ScheduledTicks::new();
        queue.schedule(20, pos(2, 64, 2), TickKind::Block);
        assert!(queue.take_due(19).is_empty());
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.take_due(20), vec![(pos(2, 64, 2), TickKind::Block)]);
    }

    #[test]
    fn rescheduling_the_same_position_and_kind_replaces_the_due() {
        let mut queue = ScheduledTicks::new();
        queue.schedule(5, pos(3, 64, 3), TickKind::Block);
        queue.schedule(15, pos(3, 64, 3), TickKind::Block);
        assert_eq!(queue.len(), 1, "one pending entry per position and kind");
        assert!(queue.take_due(5).is_empty(), "the old due was replaced");
        assert_eq!(queue.take_due(15).len(), 1);
    }

    #[test]
    fn different_kinds_of_one_position_coexist() {
        let mut queue = ScheduledTicks::new();
        queue.schedule(7, pos(4, 64, 4), TickKind::Block);
        queue.schedule(7, pos(4, 64, 4), TickKind::Fluid);
        assert_eq!(queue.len(), 2);
        assert!(queue.is_scheduled(pos(4, 64, 4), TickKind::Block));
        assert!(queue.is_scheduled(pos(4, 64, 4), TickKind::Fluid));
        assert!(!queue.is_scheduled(pos(5, 64, 4), TickKind::Block));
    }
}
