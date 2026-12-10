//! Deterministic entity-id allocation (step 51b).
//!
//! The resting-item physics phase is `(age + entityId) % 4`
//! (`docs/SIMULATION-DESIGN.md`), so the wire id is part of the simulation: it
//! must be handed out in one deterministic order, never from a counter that
//! several region workers touch in scheduler order. This allocator is the one
//! place that issues ids; the game thread owns it and never reuses an id after
//! an entity is removed (vanilla 26.3 does not reuse them either — measured in
//! 49b: summon/kill/summon went 588..607 with a +1 step).
//!
//! `uuid` is *not* allocated here: the block-drop measurement (51a2) shows a
//! fresh random UUID per item, so the uuid is generated when the entity is
//! created and the id only orders the simulation.

/// Monotonic network entity-id allocator.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntityIdAllocator {
    next: i32,
}

impl EntityIdAllocator {
    /// Starts at `first` (the first id handed out).
    pub fn new(first: i32) -> Self {
        Self { next: first }
    }

    /// The id the next `allocate` returns.
    pub fn peek(&self) -> i32 {
        self.next
    }

    /// Hands out the next id and advances. Ids are never reused after this
    /// point, so a removed entity's id is gone for good.
    pub fn allocate(&mut self) -> i32 {
        let id = self.next;
        self.next += 1;
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The same starting point always yields the same series.
    #[test]
    fn the_same_input_yields_the_same_id_series() {
        let mut a = EntityIdAllocator::new(1);
        let mut b = EntityIdAllocator::new(1);
        let left: Vec<i32> = (0..16).map(|_| a.allocate()).collect();
        let right: Vec<i32> = (0..16).map(|_| b.allocate()).collect();
        assert_eq!(left, right);
        assert_eq!(left[0], 1);
        assert_eq!(left[15], 16);
    }

    /// Removing entities does not recycle ids: a long series has no repeats,
    /// even when every other id is conceptually "freed".
    #[test]
    fn ids_are_never_reused_after_removal() {
        let mut allocator = EntityIdAllocator::new(10);
        let mut alive = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for _ in 0..1000 {
            let id = allocator.allocate();
            assert!(seen.insert(id), "id {id} was handed out twice");
            alive.insert(id);
            // Every second entity leaves the world immediately.
            if id % 2 == 0 {
                alive.remove(&id);
            }
        }
        assert_eq!(seen.len(), 1000);
        assert_eq!(allocator.peek(), 1010, "the counter never goes back");
    }
}
