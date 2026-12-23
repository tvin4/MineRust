//! Neighbour updates and shape cascades (Шаг 77c).
//!
//! The vanilla write path announces the new block, then walks the six
//! neighbours (down, up, north, south, west, east) and lets every neighbour
//! whose shape depends on the change recompute it; a changed shape wakes its
//! own neighbours, up to a depth limit. Our version is that same rule with a
//! deterministic order: the frontier is a list filled in the vanilla direction
//! order, a position is visited once, and the depth follows vanilla's update
//! limit (8).
//!
//! Shapes covered now: **stairs** (the facing/half driven `shape` of
//! `placing.rs`) and **fences** (the four connection booleans). Walls are
//! written down in `docs/audit/neighbor-updates.md` and stay a documented gap.
//!
//! The "sturdy face" test a fence uses is approximated by the state's light
//! dampening being 15 (the solid-render flag from `reports/lightprops.json`),
//! with vanilla's exception list (leaves, barrier, pumpkin family, shulker
//! boxes); a slab or a stair is not sturdy and correctly does not connect.

use std::collections::BTreeSet;
use std::sync::Arc;

use data::{BlockStates, BlockTools, LightProps};
use protocol::Position;

use crate::store::ChunkStore;

use super::messages::ServerMessage;
use super::scheduler::Scheduler;

/// The six directions in the order vanilla walks them (Шаг 77a).
const DIRECTIONS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// The depth limit of a shape cascade (the vanilla update limit).
const CASCADE_LIMIT: usize = 8;

/// The six neighbours of `position` in the vanilla direction order.
fn neighbours(position: Position) -> Vec<Position> {
    DIRECTIONS
        .iter()
        .map(|(dx, dy, dz)| Position {
            x: position.x + dx,
            y: position.y + dy,
            z: position.z + dz,
        })
        .collect()
}

/// Whether a state's shape depends on its neighbours (the shapes we model).
pub fn is_shaped(blocks: &BlockStates, state: i32) -> bool {
    blocks.block_name(state).is_some_and(|name| {
        name.ends_with("_fence") || name.ends_with("_stairs") || name.ends_with("_wall")
    })
}

/// The state `position` should carry after its neighbours changed, or `None`
/// when the block there has no neighbour-driven shape.
pub fn shape_after(
    blocks: &BlockStates,
    tools: Option<&BlockTools>,
    light: Option<&LightProps>,
    store: &ChunkStore,
    position: Position,
    state: i32,
) -> Option<i32> {
    let name = blocks.block_name(state)?.to_owned();
    if name.ends_with("_stairs") {
        let (facing, half) = super::placing::stairs_facing_half(blocks, state)?;
        let lookup = |cell: Position| store.block(cell.x, cell.y, cell.z);
        let shape = super::placing::stair_shape(blocks, &lookup, position, facing, half);
        let properties = blocks.properties(state)?.clone();
        if properties.get("shape").map(String::as_str) == Some(shape) {
            return None;
        }
        let mut overrides = properties;
        overrides.insert("shape".to_owned(), shape.to_owned());
        return blocks.state_id(&name, Some(&overrides));
    }
    if name.ends_with("_fence") {
        let properties = blocks.properties(state)?.clone();
        let mut overrides = properties.clone();
        let mut changed = false;
        for (direction, key) in [
            ((0, 0, -1), "north"),
            ((0, 0, 1), "south"),
            ((-1, 0, 0), "west"),
            ((1, 0, 0), "east"),
        ] {
            let neighbour = Position {
                x: position.x + direction.0,
                y: position.y + direction.1,
                z: position.z + direction.2,
            };
            let Some(neighbour_state) = store.block(neighbour.x, neighbour.y, neighbour.z) else {
                continue;
            };
            let connects = fence_connects(blocks, tools, light, &name, neighbour_state, direction);
            let value = if connects { "true" } else { "false" };
            if properties.get(key).map(String::as_str) != Some(value) {
                overrides.insert(key.to_owned(), value.to_owned());
                changed = true;
            }
        }
        if !changed {
            return None;
        }
        return blocks.state_id(&name, Some(&overrides));
    }
    None
}

/// Whether a fence at `self_name` connects toward `direction` to the state
/// `neighbour_state` (vanilla's `connectsTo`).
fn fence_connects(
    blocks: &BlockStates,
    tools: Option<&BlockTools>,
    light: Option<&LightProps>,
    self_name: &str,
    neighbour_state: i32,
    direction: (i32, i32, i32),
) -> bool {
    let Some(neighbour_name) = blocks.block_name(neighbour_state) else {
        return false;
    };
    let tag_contains =
        |tag: &str, block: &str| tools.is_some_and(|tools| tools.tag_contains(tag, block));
    let wooden = tag_contains("minecraft:wooden_fences", self_name);
    let same_fence = tag_contains("minecraft:fences", neighbour_name)
        && tag_contains("minecraft:wooden_fences", neighbour_name) == wooden;
    let gate = tag_contains("minecraft:fence_gates", neighbour_name)
        && gate_connects(blocks, neighbour_state, direction);
    let exception = is_connection_exception(tools, neighbour_name);
    let face_solid = light.is_some_and(|light| light.dampening(neighbour_state) == Some(15));
    (!exception && face_solid) || same_fence || gate
}

/// Vanilla's `connectsToDirection`: the gate's facing axis is the axis the
/// neighbour sees clockwise from its own direction (Шаг 77a).
fn gate_connects(blocks: &BlockStates, gate_state: i32, direction: (i32, i32, i32)) -> bool {
    let Some(facing) = blocks
        .properties(gate_state)
        .and_then(|properties| properties.get("facing"))
    else {
        return false;
    };
    let axis_of = |value: &str| match value {
        "north" | "south" => 'z',
        _ => 'x',
    };
    // The direction from the gate toward us is the opposite of `direction`.
    let toward = (-direction.0, -direction.1, -direction.2);
    let clockwise = match toward {
        (0, 0, -1) => (1, 0, 0),
        (1, 0, 0) => (0, 0, 1),
        (0, 0, 1) => (-1, 0, 0),
        (-1, 0, 0) => (0, 0, -1),
        _ => return false,
    };
    let clockwise_name = match clockwise {
        (0, 0, -1) => "north",
        (0, 0, 1) => "south",
        (-1, 0, 0) => "west",
        _ => "east",
    };
    axis_of(facing) == axis_of(clockwise_name)
}

/// Vanilla's `isExceptionForConnection`: leaves/pumpkin family/shulker boxes/
/// barrier never make a sturdy-face connection.
fn is_connection_exception(tools: Option<&BlockTools>, name: &str) -> bool {
    name.ends_with("_leaves")
        || matches!(
            name,
            "minecraft:barrier"
                | "minecraft:carved_pumpkin"
                | "minecraft:jack_o_lantern"
                | "minecraft:melon"
                | "minecraft:pumpkin"
        )
        || tools.is_some_and(|tools| tools.tag_contains("minecraft:shulker_boxes", name))
}

/// Runs the cascade after `origin` changed: every shaped neighbour recomputes
/// its state, writes it and wakes its own neighbours, up to [`CASCADE_LIMIT`]
/// levels.
pub(crate) fn after_edit(scheduler: &mut Scheduler, store: &Arc<ChunkStore>, origin: Position) {
    let tools = scheduler.block_tools().cloned();
    let light = store.light().cloned();
    let mut frontier = neighbours(origin);
    let mut seen: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
    for _ in 0..CASCADE_LIMIT {
        if frontier.is_empty() {
            return;
        }
        let mut next = Vec::new();
        for position in frontier {
            if !seen.insert((position.x, position.y, position.z)) {
                continue;
            }
            let Some(state) = store.block(position.x, position.y, position.z) else {
                continue;
            };
            if !is_shaped(store.blocks(), state) {
                continue;
            }
            let Some(new_state) = shape_after(
                store.blocks(),
                tools.as_deref(),
                light.as_deref(),
                store,
                position,
                state,
            ) else {
                continue;
            };
            if store
                .set_block(position.x, position.y, position.z, new_state)
                .is_err()
            {
                continue;
            }
            announce(scheduler, position, new_state);
            next.extend(neighbours(position));
        }
        frontier = next;
    }
}

/// Sends the `block_update` of a shape change to every player.
fn announce(scheduler: &mut Scheduler, position: Position, state: i32) {
    let ids: Vec<_> = scheduler
        .regions()
        .iter()
        .flat_map(|region| region.player_ids())
        .collect();
    for id in ids {
        let _ = scheduler.deliver(id, ServerMessage::BlockUpdate { position, state });
    }
}

#[cfg(test)]
mod tests {
    use data::{BlockStates, BlockTools, LightProps};
    use protocol::Position;

    use super::*;

    /// air, stone, oak fence, oak fence gate, leaves; and the tags the fence
    /// rule reads.
    fn fixtures() -> (BlockStates, BlockTools, LightProps) {
        let blocks = BlockStates::parse(
            r#"{
              "minecraft:air": {"states": [{"id": 0, "default": true}]},
              "minecraft:stone": {"states": [{"id": 1, "default": true}]},
              "minecraft:oak_leaves": {"states": [{"id": 2, "default": true}]},
              "minecraft:oak_fence": {"states": [{"id": 100, "default": true,
                "properties": {"east": "false", "north": "false", "south": "false", "waterlogged": "false", "west": "false"}}]},
              "minecraft:oak_fence_gate": {"states": [{"id": 300, "default": true,
                "properties": {"facing": "north", "in_wall": "false", "open": "false", "powered": "false"}}]}
            }"#,
            "test".to_owned(),
        )
        .expect("valid blocks");
        let tools = BlockTools::parse(
            r#"{"source": "test", "tags": {
                "minecraft:fences": {"values": ["minecraft:oak_fence"]},
                "minecraft:wooden_fences": {"values": ["minecraft:oak_fence"]},
                "minecraft:fence_gates": {"values": ["minecraft:oak_fence_gate"]}
            }}"#,
            "test".to_owned(),
        )
        .expect("valid tags");
        let light = LightProps::parse(
            r#"{"statesById": {
                "0": {"emission": 0, "dampening": 0, "permeable": true},
                "1": {"emission": 0, "dampening": 15, "permeable": false},
                "2": {"emission": 0, "dampening": 15, "permeable": false},
                "100": {"emission": 0, "dampening": 0, "permeable": true},
                "300": {"emission": 0, "dampening": 0, "permeable": true}
            }}"#,
            "test".to_owned(),
        )
        .expect("valid light");
        (blocks, tools, light)
    }

    #[test]
    fn a_fence_connects_to_its_own_kind_and_to_a_solid_face() {
        let (blocks, tools, light) = fixtures();
        // Another oak fence: same wooden-ness.
        assert!(fence_connects(
            &blocks,
            Some(&tools),
            Some(&light),
            "minecraft:oak_fence",
            100,
            (0, 0, 1)
        ));
        // Stone: solid render (dampening 15) and no exception.
        assert!(fence_connects(
            &blocks,
            Some(&tools),
            Some(&light),
            "minecraft:oak_fence",
            1,
            (0, 0, 1)
        ));
        // Leaves are the vanilla connection exception even though opaque.
        assert!(!fence_connects(
            &blocks,
            Some(&tools),
            Some(&light),
            "minecraft:oak_fence",
            2,
            (0, 0, 1)
        ));
        // Air: no face, no fence, no gate.
        assert!(!fence_connects(
            &blocks,
            Some(&tools),
            Some(&light),
            "minecraft:oak_fence",
            0,
            (0, 0, 1)
        ));
    }

    #[test]
    fn a_fence_connects_to_a_gate_on_its_axis() {
        let (blocks, tools, light) = fixtures();
        // The gate faces north/south (Z). A neighbour to the north (direction
        // `north`) sees the gate to its south; the gate's clockwise axis from
        // `south` is X, so it does not connect; from `east`/`west` it does.
        assert!(fence_connects(
            &blocks,
            Some(&tools),
            Some(&light),
            "minecraft:oak_fence",
            300,
            (1, 0, 0)
        ));
        assert!(!fence_connects(
            &blocks,
            Some(&tools),
            Some(&light),
            "minecraft:oak_fence",
            300,
            (0, 0, -1)
        ));
    }

    #[test]
    fn the_six_directions_are_walked_in_the_vanilla_order() {
        let position = Position { x: 0, y: 64, z: 0 };
        let walked = neighbours(position);
        let coords: Vec<(i32, i32, i32)> = walked.iter().map(|p| (p.x, p.y, p.z)).collect();
        assert_eq!(
            coords,
            vec![
                (0, 63, 0),
                (0, 65, 0),
                (0, 64, -1),
                (0, 64, 1),
                (-1, 64, 0),
                (1, 64, 0)
            ]
        );
    }
}
