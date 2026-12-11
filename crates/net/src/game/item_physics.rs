//! Dropped-item physics (Шаг 54a–54c).
//!
//! The rules come from the vanilla `/tick step 1` series of Шаг 48a
//! (`docs/STEP40-VANILLA-TRACES.md` 7.1–7.6): one tick moves the item by its
//! velocity, resolves collisions against a `0.125 × 0.25` box, then applies
//! gravity and drag. The module is pure (no sockets, no regions): a [`World`]
//! answers the three cell queries the step needs, so the tests drive it with
//! hand-built worlds and the server plugs the chunk store in.
//!
//! Order of one active tick (derived from the 48a number series):
//! 1. vertical: air `my -= 0.04`, water `my = (my + 0.0005) * 0.98`;
//! 2. move `pos += motion`, resolving collisions axis by axis (Y, then X, then
//!    Z) against the item box;
//! 3. drag: ground `mh *= slipperiness * 0.98`, air `mh *= 0.98`, water
//!    `mh *= 0.9702`; vertical `my *= 0.98`, reset to `0` on landing.
//!
//! A resting item (`on_ground`, horizontal speed `< 0.003`) only runs the full
//! tick on `(age + entityId) % 4 == 0`; on the other ticks the position and the
//! drag stay frozen and only `my -= 0.04` runs (7.3). The phase makes the
//! network id part of the simulation (see `docs/DECISIONS.md`, Шаг 54.0).
//!
//! SOURCE: `s48phys`, `s48water`, `s48collide` (vanilla 26.3, `/data get`).

/// Half the item's width; the box is `0.25 × 0.25` across (`s48collide`).
pub const HALF_WIDTH: f64 = 0.125;
/// The item's height; the box is `0.25` tall (`s48collide`).
pub const HEIGHT: f64 = 0.25;
/// The horizontal speed below which a grounded item starts sleeping (7.3).
pub const REST_THRESHOLD: f64 = 0.003;
/// `|v|²` below which `move` does not move the item (7.3, `unverified` bound).
pub const STOP_THRESHOLD_SQ: f64 = 1e-7;

/// Air/vertical drag applied every tick.
const DRAG: f64 = 0.98;
/// Gravity per tick.
const GRAVITY: f64 = 0.04;
/// Horizontal drag in water (`0.98 * 0.99`, 7.5).
const WATER_DRAG: f64 = 0.9702;
/// Upward push in water (7.5).
const WATER_BUOY: f64 = 0.0005;
/// Default slipperiness of a block (grass/stone, 7.1).
pub const DEFAULT_SLIPPERINESS: f64 = 0.6;

/// The cell queries one physics step needs.
///
/// The store implements them; the tests implement them over a small map. Only
/// three questions are asked, once per tick and per moving item.
pub trait World {
    /// Whether the block at the cell is water.
    fn is_water(&self, x: i32, y: i32, z: i32) -> bool;
    /// Slipperiness of the block at the cell (grass/stone [`DEFAULT_SLIPPERINESS`]).
    fn slipperiness(&self, x: i32, y: i32, z: i32) -> f64;
    /// Whether the block at the cell has a collision box the item must stop
    /// against (stone, ice, a slab, ...). Air, water and plants answer `false`.
    fn is_solid(&self, x: i32, y: i32, z: i32) -> bool;
}

/// The chunk store answers the three queries from its blocks and reports.
impl World for crate::store::ChunkStore {
    fn is_water(&self, x: i32, y: i32, z: i32) -> bool {
        self.is_water_at(x, y, z)
    }

    fn slipperiness(&self, x: i32, y: i32, z: i32) -> f64 {
        self.item_slipperiness(x, y, z)
    }

    fn is_solid(&self, x: i32, y: i32, z: i32) -> bool {
        self.item_solid(x, y, z)
    }
}

/// One item's physics state for the step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    /// Network entity id: with `age` it sets the resting phase (7.3).
    pub id: i32,
    /// Position (feet).
    pub pos: [f64; 3],
    /// Velocity (absolute units).
    pub motion: [f64; 3],
    /// Whether the item rested on a block at the end of the previous tick.
    pub on_ground: bool,
    /// `Age` in ticks.
    pub age: i32,
}

/// The state after one tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    /// New position.
    pub pos: [f64; 3],
    /// New velocity.
    pub motion: [f64; 3],
    /// Whether the item now rests on a block.
    pub on_ground: bool,
    /// Whether the position changed this tick (the sleeping ticks do not move).
    pub moved: bool,
    /// Whether this was a full physics tick (not a sleeping one). The merge
    /// cadence (Шаг 56a) counts only active ticks: 10 of them are 40 game ticks
    /// for a resting item and 10 for a falling one.
    pub active: bool,
}

/// Runs one physics tick of `body` against `world`.
pub fn step<W: World>(world: &W, body: &Body) -> Step {
    let horizontal = (body.motion[0] * body.motion[0] + body.motion[2] * body.motion[2]).sqrt();
    let resting = body.on_ground && horizontal < REST_THRESHOLD;
    let active = !resting || (body.age + body.id).rem_euclid(4) == 0;
    if !active {
        // The sleeping tick (7.3): the position and the drag stay, only the
        // vertical velocity loses gravity — without the drag multiply.
        let mut motion = body.motion;
        motion[1] -= GRAVITY;
        return Step {
            pos: body.pos,
            motion,
            on_ground: true,
            moved: false,
            active: false,
        };
    }

    let pos = body.pos;
    let in_water = world.is_water(
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    );
    let mut motion = body.motion;
    if in_water {
        // Buoyancy and vertical drag in one step (7.5). This applies even on
        // the bottom: a landed item keeps rising with the water formula.
        motion[1] = (motion[1] + WATER_BUOY) * DRAG;
    } else if !body.on_ground {
        // Gravity only in the air: a grounded item keeps its (zero) vertical
        // velocity, which is what makes the stop threshold below reachable.
        motion[1] -= GRAVITY;
    }

    // Move and resolve collisions. The stop threshold skips the position update
    // for a barely moving item; the drag below still runs (7.3). A grounded item
    // stays grounded unless it lands on something new this tick.
    let mut new_pos = pos;
    let mut on_ground = body.on_ground;
    let length_sq = motion[0] * motion[0] + motion[1] * motion[1] + motion[2] * motion[2];
    if length_sq >= STOP_THRESHOLD_SQ {
        // Y first: the ground the item lands on sets the reference for the
        // horizontal clamps (the 48a wall series lands in the same tick).
        resolve_axis(world, &mut new_pos, &mut motion, 1, &mut on_ground);
        resolve_axis(world, &mut new_pos, &mut motion, 0, &mut on_ground);
        resolve_axis(world, &mut new_pos, &mut motion, 2, &mut on_ground);
    }

    // Drag. In water the horizontal factor is the water drag; on the ground the
    // block's slipperiness times the air drag; in the air just the air drag.
    let horizontal_drag = if in_water {
        WATER_DRAG
    } else if on_ground {
        let below = (new_pos[1] - 0.05).floor() as i32;
        world.slipperiness(new_pos[0].floor() as i32, below, new_pos[2].floor() as i32) * DRAG
    } else {
        DRAG
    };
    motion[0] *= horizontal_drag;
    motion[2] *= horizontal_drag;
    if !in_water {
        motion[1] *= DRAG;
        if on_ground {
            motion[1] = 0.0;
        }
    }

    Step {
        pos: new_pos,
        motion,
        on_ground,
        moved: new_pos != pos,
        active: true,
    }
}

/// Moves the box along `axis` and, when it overlaps a solid cell, clamps it to
/// the face and zeroes that motion component. A downward Y hit also lands the
/// item (`on_ground`).
fn resolve_axis<W: World>(
    world: &W,
    pos: &mut [f64; 3],
    motion: &mut [f64; 3],
    axis: usize,
    on_ground: &mut bool,
) {
    let delta = motion[axis];
    if delta == 0.0 {
        return;
    }
    pos[axis] += delta;

    // The box after this axis' move.
    let (min_x, max_x) = (pos[0] - HALF_WIDTH, pos[0] + HALF_WIDTH);
    let (min_y, max_y) = (pos[1], pos[1] + HEIGHT);
    let (min_z, max_z) = (pos[2] - HALF_WIDTH, pos[2] + HALF_WIDTH);
    let x0 = min_x.floor() as i32;
    let x1 = (max_x - f64::EPSILON).floor() as i32;
    let y0 = min_y.floor() as i32;
    let y1 = (max_y - f64::EPSILON).floor() as i32;
    let z0 = min_z.floor() as i32;
    let z1 = (max_z - f64::EPSILON).floor() as i32;

    // The face this move approaches: the leading cells along `axis`.
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                if !world.is_solid(x, y, z) {
                    continue;
                }
                match axis {
                    1 if delta > 0.0 => {
                        // Ceiling: the box top hits the cell base.
                        pos[1] = f64::from(y) - HEIGHT;
                        motion[1] = 0.0;
                    }
                    1 => {
                        // Floor: the box bottom hits the cell top.
                        pos[1] = f64::from(y) + 1.0;
                        motion[1] = 0.0;
                        *on_ground = true;
                    }
                    0 if delta > 0.0 => {
                        pos[0] = f64::from(x) - HALF_WIDTH;
                        motion[0] = 0.0;
                    }
                    0 => {
                        pos[0] = f64::from(x) + 1.0 + HALF_WIDTH;
                        motion[0] = 0.0;
                    }
                    2 if delta > 0.0 => {
                        pos[2] = f64::from(z) - HALF_WIDTH;
                        motion[2] = 0.0;
                    }
                    _ => {
                        pos[2] = f64::from(z) + 1.0 + HALF_WIDTH;
                        motion[2] = 0.0;
                    }
                }
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// A hand-built world: a set of solid cells, a set of water cells and a
    /// per-cell slipperiness (default 0.6).
    #[derive(Default)]
    struct TestWorld {
        solid: BTreeSet<(i32, i32, i32)>,
        water: BTreeSet<(i32, i32, i32)>,
        friction: BTreeMap<(i32, i32, i32), f64>,
    }

    impl TestWorld {
        /// A world with a solid floor cell at `y` under the origin.
        fn with_floor(y: i32, friction: f64) -> Self {
            let mut world = Self::default();
            world.solid.insert((0, y, 0));
            world.friction.insert((0, y, 0), friction);
            world
        }
    }

    impl World for TestWorld {
        fn is_water(&self, x: i32, y: i32, z: i32) -> bool {
            self.water.contains(&(x, y, z))
        }

        fn slipperiness(&self, x: i32, y: i32, z: i32) -> f64 {
            self.friction
                .get(&(x, y, z))
                .copied()
                .unwrap_or(DEFAULT_SLIPPERINESS)
        }

        fn is_solid(&self, x: i32, y: i32, z: i32) -> bool {
            self.solid.contains(&(x, y, z))
        }
    }

    /// A grounded item at the origin top of a floor cell `y`.
    fn grounded(motion: [f64; 3], id: i32, age: i32) -> Body {
        Body {
            id,
            pos: [0.0, 200.0, 0.0],
            motion,
            on_ground: true,
            age,
        }
    }

    fn close(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() < tolerance
    }

    /// The step under test, wrapped so a local `let step = …` binding does not
    /// shadow the function for the next call in the same test.
    fn run(world: &TestWorld, body: &Body) -> Step {
        super::step(world, body)
    }

    /// 7.1: ground friction is `slipperiness * 0.98` and does not depend on the
    /// speed. The first two rows of the stone series.
    #[test]
    fn ground_friction_is_the_traced_ratio() {
        let world = TestWorld::with_floor(199, 0.6);
        let mut body = grounded([1.0, 0.0, 0.0], 0, 1);
        let mut series = Vec::new();
        for _ in 0..3 {
            let step = run(&world, &body);
            body = Body {
                pos: step.pos,
                motion: step.motion,
                on_ground: step.on_ground,
                ..body
            };
            series.push(step.motion[0]);
        }
        assert!(close(series[0], 0.588, 1e-12));
        assert!(close(series[1], 0.588 * 0.588, 1e-9));
    }

    /// 7.1 (independent `friction-stone-02` row, x=0.2): same ratio at a lower
    /// speed.
    #[test]
    fn ground_friction_is_speed_independent() {
        let world = TestWorld::with_floor(199, 0.6);
        let body = grounded([0.2, 0.0, 0.0], 0, 1);
        let step = run(&world, &body);
        assert!(close(step.motion[0], 0.2 * 0.588, 1e-12));
    }

    /// 7.2: the vertical air series `0, -0.0392, -0.077616, -0.1152637, ...`.
    #[test]
    fn the_air_vertical_series_matches() {
        let world = TestWorld::default();
        let mut body = Body {
            id: 0,
            pos: [0.0, 200.0, 0.0],
            motion: [0.0, 0.0, 0.0],
            on_ground: false,
            age: 1,
        };
        let expected = [-0.0392, -0.077616, -0.11526368, -0.15215840_f64];
        for want in expected {
            let step = run(&world, &body);
            assert!(
                close(step.motion[1], want, 1e-7),
                "{} != {want}",
                step.motion[1]
            );
            body = Body {
                pos: step.pos,
                motion: step.motion,
                on_ground: step.on_ground,
                ..body
            };
        }
    }

    /// 7.2: an item landing on a floor clamps to the block top, zeroes `my` and
    /// reports `on_ground`.
    #[test]
    fn landing_clamps_to_the_floor_and_zeroes_my() {
        let world = TestWorld::with_floor(199, 0.6);
        let body = Body {
            id: 0,
            pos: [0.0, 200.04, 0.0],
            motion: [0.0, -0.2, 0.0],
            on_ground: false,
            age: 1,
        };
        let step = run(&world, &body);
        assert_eq!(step.pos[1], 200.0);
        assert_eq!(step.motion[1], 0.0);
        assert!(step.on_ground);
    }

    /// 7.5: the water series for the horizontal and both vertical directions.
    #[test]
    fn the_water_series_matches() {
        let mut world = TestWorld::with_floor(199, 0.6);
        for x in -8..=16 {
            for y in 200..=202 {
                for z in -8..=8 {
                    world.water.insert((x, y, z));
                }
            }
        }

        // Horizontal: 1.0 -> 0.9702 -> 0.941288 -> 0.913238.
        let mut body = Body {
            id: 0,
            pos: [0.0, 200.5, 0.0],
            motion: [1.0, 0.0, 0.0],
            on_ground: false,
            age: 1,
        };
        let want = [0.9702, 0.9412879, 0.9132379_f64];
        for w in want {
            let step = run(&world, &body);
            assert!(close(step.motion[0], w, 1e-6), "{} != {w}", step.motion[0]);
            body = Body {
                pos: step.pos,
                motion: step.motion,
                on_ground: step.on_ground,
                ..body
            };
        }

        // Vertical from 0: 0.00049, 0.0009702, 0.0014408.
        let mut body = Body {
            id: 0,
            pos: [0.0, 200.5, 0.0],
            motion: [0.0, 0.0, 0.0],
            on_ground: false,
            age: 1,
        };
        let want = [0.00049, 0.0009702, 0.0014408_f64];
        for w in want {
            let step = run(&world, &body);
            assert!(close(step.motion[1], w, 1e-7), "{} != {w}", step.motion[1]);
            body = Body {
                pos: step.pos,
                motion: step.motion,
                on_ground: step.on_ground,
                ..body
            };
        }

        // Vertical from -0.5: -0.48951, -0.4792298, -0.4691552.
        let body = Body {
            id: 0,
            pos: [0.0, 200.5, 0.0],
            motion: [0.0, -0.5, 0.0],
            on_ground: false,
            age: 1,
        };
        let step = run(&world, &body);
        assert!(close(step.motion[1], -0.48951, 1e-9));
    }

    /// 7.3: a resting item only runs the full tick on `(age + id) % 4 == 0`;
    /// between them the position is frozen and `my` loses exactly `0.04`.
    #[test]
    fn a_resting_item_sleeps_between_its_phase_ticks() {
        let world = TestWorld::with_floor(199, 0.6);
        // id 0, age 1: (1 + 0) % 4 != 0 -> sleeping.
        let mut body = Body {
            id: 0,
            pos: [0.0, 200.0, 0.0],
            motion: [0.001, 0.0, 0.0],
            on_ground: true,
            age: 1,
        };
        let sleep = run(&world, &body);
        assert!(!sleep.moved, "the position is frozen while sleeping");
        assert_eq!(sleep.pos, body.pos);
        assert!(close(sleep.motion[1], -0.04, 1e-12), "{}", sleep.motion[1]);
        assert!(close(sleep.motion[0], 0.001, 1e-12), "the drag is skipped");

        // The phase tick (age 3, id 1 -> (3+1)%4 == 0) runs the full tick.
        body = Body {
            id: 1,
            age: 3,
            pos: [0.0, 200.0, 0.0],
            motion: [0.001, 0.0, 0.0],
            on_ground: true,
        };
        let active = run(&world, &body);
        assert!(active.moved);
        assert!(close(active.motion[0], 0.001 * 0.588, 1e-12));
    }

    /// The threshold 7.3: `0.003` is still active, `0.0025` sleeps.
    #[test]
    fn the_rest_threshold_is_003() {
        let world = TestWorld::with_floor(199, 0.6);
        // id 1, age 0: (0 + 1) % 4 != 0, so a sleeping item would not move.
        let active = step(
            &world,
            &Body {
                id: 1,
                age: 0,
                pos: [0.0, 200.0, 0.0],
                motion: [0.003, 0.0, 0.0],
                on_ground: true,
            },
        );
        assert!(active.moved, "0.003 is still active");
        let sleeping = step(
            &world,
            &Body {
                id: 1,
                age: 0,
                pos: [0.0, 200.0, 0.0],
                motion: [0.0025, 0.0, 0.0],
                on_ground: true,
            },
        );
        assert!(!sleeping.moved, "0.0025 sleeps");
    }

    /// 7.6: the four collision cases of `s48collide`.
    #[test]
    fn collisions_match_the_s48collide_cases() {
        // Wall at cell x=1 (x 1..2), item at x=0.5 moving +0.5: it reaches the
        // wall face and clamps to `1 - half` in the same tick.
        let mut world = TestWorld::with_floor(199, 0.6);
        world.solid.insert((1, 200, 0));
        world.solid.insert((1, 201, 0));
        let body = Body {
            id: 0,
            pos: [0.5, 200.0, 0.0],
            motion: [0.5, 0.0, 0.0],
            on_ground: true,
            age: 1,
        };
        let step = run(&world, &body);
        assert!(
            close(step.pos[0], 1.0 - HALF_WIDTH, 1e-12),
            "x {}",
            step.pos[0]
        );
        assert_eq!(step.motion[0], 0.0);
        assert!(step.on_ground, "the wall hit already lands the item");

        // Ceiling at cell y=201, item top reaching it: clamp to `201 - height`.
        let mut world = TestWorld::with_floor(199, 0.6);
        world.solid.insert((0, 201, 0));
        let body = Body {
            id: 0,
            pos: [0.0, 200.5, 0.0],
            motion: [0.0, 0.6, 0.0],
            on_ground: false,
            age: 1,
        };
        let step = run(&world, &body);
        assert!(close(step.pos[1], 200.75, 1e-12), "{}", step.pos[1]);
        assert_eq!(step.motion[1], 0.0);

        // A gap: a wall at x=2, item at x=1.5 moving +0.5 -> clamped at 1.875.
        let mut world = TestWorld::with_floor(199, 0.6);
        world.solid.insert((2, 200, 0));
        world.solid.insert((2, 201, 0));
        let body = Body {
            id: 0,
            pos: [1.5, 200.0, 0.0],
            motion: [0.5, 0.0, 0.0],
            on_ground: true,
            age: 1,
        };
        let step = run(&world, &body);
        assert!(close(step.pos[0], 1.875, 1e-12), "{}", step.pos[0]);
    }

    /// 7.6 corner: two walls clamp both horizontal axes.
    #[test]
    fn a_corner_clamps_both_horizontal_axes() {
        let mut world = TestWorld::with_floor(199, 0.6);
        world.solid.insert((1, 200, 0));
        world.solid.insert((1, 201, 0));
        world.solid.insert((0, 200, 1));
        world.solid.insert((0, 201, 1));
        let body = Body {
            id: 0,
            pos: [0.5, 200.0, 0.5],
            motion: [0.5, 0.0, 0.5],
            on_ground: true,
            age: 1,
        };
        let step = run(&world, &body);
        assert!(
            close(step.pos[0], 1.0 - HALF_WIDTH, 1e-12),
            "x {}",
            step.pos[0]
        );
        assert!(
            close(step.pos[2], 1.0 - HALF_WIDTH, 1e-12),
            "z {}",
            step.pos[2]
        );
        assert_eq!(step.motion[0], 0.0);
        assert_eq!(step.motion[2], 0.0);
    }

    /// 7.3 stop threshold: `|v|² < 1e-7` does not move the position; the drag
    /// still applies. The phase must be active so the sleeping path is not what
    /// freezes the item.
    #[test]
    fn a_sub_threshold_item_does_not_move() {
        let world = TestWorld::with_floor(199, 0.6);
        let body = Body {
            id: 1,
            age: 3,
            pos: [0.0, 200.0, 0.0],
            motion: [2.0e-4, 0.0, 0.0],
            on_ground: true,
        };
        let step = run(&world, &body);
        assert_eq!(step.pos, body.pos, "no position update below the threshold");
    }

    /// 54e timing probe over hundreds of items. Run with
    /// `cargo test -p net --lib benchmarks_hundreds_of_items -- --ignored --nocapture`.
    ///
    /// Not a gate: it prints `µs/tick` so the number can be recorded. The
    /// resting items make 3 of every 4 ticks take the cheap sleep path (no
    /// collision scan), which is the budget the prompt asks to measure; a
    /// criterion bench in `crates/bench` is deferred (no criterion dependency
    /// in the workspace).
    #[test]
    #[ignore]
    fn benchmarks_hundreds_of_items() {
        // A wide floor so the items rest instead of falling off it.
        let mut world = TestWorld::default();
        for x in -16..=1024 {
            for z in -16..=16 {
                world.solid.insert((x, 199, z));
                world.friction.insert((x, 199, z), 0.6);
            }
        }
        const COUNT: usize = 500;
        const TICKS: u32 = 200;
        let mut bodies: Vec<Body> = (0..COUNT)
            .map(|i| Body {
                id: i as i32 + 1_000_000,
                pos: [i as f64 * 2.0, 200.0, 0.0],
                // A slow drift: the resting threshold, so 3/4 ticks sleep.
                motion: [0.001, 0.0, 0.0],
                on_ground: true,
                age: 0,
            })
            .collect();
        let start = std::time::Instant::now();
        for _ in 0..TICKS {
            for body in &mut bodies {
                let stepped = super::step(&world, body);
                body.pos = stepped.pos;
                body.motion = stepped.motion;
                body.on_ground = stepped.on_ground;
                body.age += 1;
            }
        }
        let elapsed = start.elapsed();
        let per_tick_us = elapsed.as_secs_f64() * 1e6 / f64::from(TICKS);
        let per_item_ns = elapsed.as_secs_f64() * 1e9 / (f64::from(TICKS) * COUNT as f64);
        println!(
            "items bench: {COUNT} items x {TICKS} ticks = {:.2} µs/tick, {:.1} ns/item",
            per_tick_us, per_item_ns
        );
    }
}
