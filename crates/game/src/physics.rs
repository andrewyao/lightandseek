//! One fixed step of movement. The server, the bots, and `Replica`
//! prediction all run this same function, so prediction replays exactly what
//! the server does.
//!
//! An avatar is an upright cylinder: a circle of `RADIUS` on the ground
//! plane, from its feet at `Body::y` up to `HEIGHT`. A solid blocks it only
//! where their vertical spans meet, so it walks under anything higher than
//! its head and stands on anything lower than its feet.

use crate::geom::{Footprint, Vec2, facing, right};
use crate::model::{Body, Input};
use crate::rules::{DROP_HEIGHT, DT};
use crate::world::{Solid, World};

/// Avatars are circles of this radius on the ground plane.
pub const RADIUS: f32 = 0.3;
/// From an avatar's feet to the top of its head.
pub const HEIGHT: f32 = 0.98;
/// Downward acceleration, in u/s².
pub const GRAVITY: f32 = 24.0;
/// How high a jump from standing lifts the feet.
pub const JUMP_APEX: f32 = 1.0;
/// Falling never gets faster than this, in u/s.
const MAX_FALL: f32 = 40.0;
/// Ledges up to this far above the feet are walked onto, not into.
pub const STEP_UP: f32 = 0.25;
/// How far past contact a push-out lands, so float error cannot leave the
/// circle a hair inside.
const SKIN: f32 = 1e-3;
/// A walker keeps this far from water.
const SHORE: f32 = 0.1;
/// How fast an avatar dropped into a round sinks, in u/s.
pub const GLIDE_SPEED: f32 = 3.0;
/// Feet within this of the floor are standing on it.
const STANDING: f32 = 1e-3;
const SUBSTEPS: usize = 2;
const PUSH_ROUNDS: usize = 4;

/// How an avatar may move this step: its speed in u/s, and how high a jump
/// from standing lifts its feet.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Stride {
    pub speed: f32,
    pub jump: f32,
    /// Speed is multiplied by this in water. `None` keeps out of it.
    pub swim: Option<f32>,
    /// Whether a jump without steering carries ahead.
    pub leaps: bool,
}

impl Stride {
    /// At `speed`, with an ordinary jump, keeping out of water.
    pub const fn walk(speed: f32) -> Stride {
        Stride {
            speed,
            jump: JUMP_APEX,
            swim: None,
            leaps: true,
        }
    }
}

/// The upward speed that lifts the feet `apex` above where they leave.
pub fn launch_speed(apex: f32) -> f32 {
    (2.0 * GRAVITY * apex.max(0.0)).sqrt()
}

/// Whether `s` is in the way of an avatar whose feet are at `y`.
pub(crate) fn blocks(s: &Solid, y: f32) -> bool {
    s.base < y + HEIGHT && s.height > y + STEP_UP
}

/// Turns to `input.yaw`, moves `stride.speed * DT` along `input.mv`
/// (already clamped) sliding along whatever blocks at the avatar's height,
/// then falls, lands, or jumps `stride.jump` high. A jump begun with `mv`
/// at rest is a leap: it moves straight ahead whenever `mv` is at rest,
/// until it lands. Never ends inside a solid, nor over water unless it
/// swims or has a deck underfoot, at any height: a substep whose push-out
/// cannot settle slides along one axis, else keeps the previous position.
/// One that is in water already may walk out.
pub fn step(body: Body, input: &Input, stride: Stride, world: &World) -> Body {
    let yaw = input.yaw;
    let unsteered = input.mv == Vec2::ZERO;
    let mv = if body.leap && unsteered {
        Vec2::new(1.0, 0.0)
    } else {
        input.mv
    };
    let dir = facing(yaw) * mv.x + right(yaw) * mv.y;
    let wet = world.in_water(body.pos, body.y);
    let pace = stride.swim.filter(|_| wet).unwrap_or(1.0);
    let speed = stride.speed * pace;
    let dry = stride.swim.is_none() && !wet;
    let delta = dir * (speed * DT / SUBSTEPS as f32);
    let mut pos = body.pos;
    for _ in 0..SUBSTEPS {
        let ways = [delta, Vec2::new(delta.x, 0.0), Vec2::new(0.0, delta.y)];
        if let Some(next) = ways
            .into_iter()
            .find_map(|way| settle(pos + way, body.y, dry, world))
        {
            pos = next;
        }
    }
    let jump = input.jump.then_some(stride.jump);
    let (y, vy, jumped) = vertical(pos, &body, jump, world);
    let leap = vy != 0.0 && (body.leap || jumped && unsteered && stride.leaps);
    Body {
        pos,
        yaw,
        y,
        vy,
        leap,
        glide: body.glide && vy != 0.0,
    }
}

/// An avatar high over `pos`, about to drift down to it.
pub fn dropped(pos: Vec2) -> Body {
    Body {
        pos,
        y: DROP_HEIGHT,
        vy: -GLIDE_SPEED,
        glide: true,
        ..Body::default()
    }
}

/// One step for an avatar that may not move: it keeps its yaw and only
/// falls until it lands.
pub fn fall(body: Body, world: &World) -> Body {
    let input = Input {
        yaw: body.yaw,
        ..Input::default()
    };
    let held = Stride {
        swim: Some(1.0),
        ..Stride::walk(0.0)
    };
    step(body, &input, held, world)
}

/// The circle at `p` overlaps `s`'s footprint.
fn over(s: &Solid, p: Vec2) -> bool {
    s.shape.distance(p) < RADIUS
}

/// `jump` is the apex of a jump asked for this step, if one is. Returns the
/// height, the vertical speed, and whether that jump took off.
fn vertical(p: Vec2, body: &Body, jump: Option<f32>, world: &World) -> (f32, f32, bool) {
    let Body { y, vy, glide, .. } = *body;
    let under = world.solids_near(p).filter(|s| over(s, p));
    let floor = under
        .clone()
        .filter(|s| s.height <= y + STEP_UP)
        .map(|s| s.height)
        .fold(0.0, f32::max);
    let ceiling = under
        .filter(|s| s.base > y + STEP_UP)
        .map(|s| s.base - HEIGHT)
        .fold(f32::INFINITY, f32::min);
    let mut vy = vy;
    let mut jumped = false;
    if y <= floor + STANDING && vy <= 0.0 {
        let pad = world
            .pads
            .iter()
            .find(|d| (d.y - floor).abs() < STANDING && d.center.distance(p) < d.radius);
        vy = match pad {
            Some(d) => d.boost,
            None => match jump {
                Some(apex) => {
                    jumped = true;
                    launch_speed(apex)
                }
                None => return (floor, 0.0, false),
            },
        };
    }
    let mut y = y;
    if glide {
        vy = -GLIDE_SPEED;
        y += vy * DT;
    } else {
        // Exact for constant gravity, so the apex is the same at any tick
        // rate.
        y += vy * DT - 0.5 * GRAVITY * DT * DT;
        vy = (vy - GRAVITY * DT).max(-MAX_FALL);
    }
    if y > ceiling {
        (y, vy) = (ceiling.max(floor), vy.min(0.0));
    }
    if y <= floor {
        (y, vy) = (floor, 0.0);
    }
    (y, vy, jumped)
}

/// Where a circle meant for `p` comes to rest clear of solids and, when
/// `dry`, of water.
fn settle(mut p: Vec2, y: f32, dry: bool, world: &World) -> Option<Vec2> {
    let r = Vec2::new(RADIUS, RADIUS);
    let (lo, hi) = (world.bounds.min + r, world.bounds.max - r);
    let solids = |p: Vec2| world.solids_near(p).filter(|s| blocks(s, y));
    p = p.clamp(lo, hi);
    for _ in 0..PUSH_ROUNDS {
        let mut pushed = false;
        for s in solids(p) {
            if let Some(v) = push_out(&s.shape, p) {
                p = (p + v).clamp(lo, hi);
                pushed = true;
            }
        }
        if dry && let Some(shore) = world.water_near(p, y, SHORE) {
            let out = shore.clear(p, SHORE + SKIN);
            // Off the side of a deck the bank is far away: no way to go.
            if out.distance(p) > RADIUS {
                return None;
            }
            p = out.clamp(lo, hi);
            pushed = true;
        }
        if !pushed {
            return Some(p);
        }
    }
    let clear = solids(p).all(|s| s.shape.distance(p) >= RADIUS)
        && !(dry && world.water_near(p, y, SHORE).is_some());
    clear.then_some(p)
}

/// The shortest move that takes a circle at `p` out of `shape`.
fn push_out(shape: &Footprint, p: Vec2) -> Option<Vec2> {
    (shape.distance(p) < RADIUS).then(|| shape.clear(p, RADIUS + SKIN) - p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Aabb2;
    use crate::model::{SceneKind, Tick};
    use crate::rng::Rng;
    use crate::rules::{HIDER_SPEED, SEEKER_SPEED};

    fn walk(mv: Vec2, yaw: f32) -> Input {
        Input {
            tick: Tick(0),
            mv,
            yaw,
            jump: false,
            shoot: false,
        }
    }

    fn jump() -> Input {
        Input {
            jump: true,
            ..Input::default()
        }
    }

    fn slab(world: &mut World, b: Aabb2, base: f32, height: f32) {
        world.solids.push(Solid {
            shape: Footprint::Aabb(b),
            height,
            base,
        });
    }

    /// A 4 u wide slab from y = 1 to y = 3 (in plan), `base` to `height`.
    fn ahead(base: f32, height: f32) -> World {
        let mut world = World::open(SceneKind::Park);
        let b = Aabb2 {
            min: Vec2::new(-2.0, 1.0),
            max: Vec2::new(2.0, 3.0),
        };
        slab(&mut world, b, base, height);
        world
    }

    /// Feet heights for `ticks` steps of `input`, from `body`.
    fn heights(mut body: Body, input: &Input, ticks: usize, world: &World) -> Vec<Body> {
        (0..ticks)
            .map(|_| {
                body = step(body, input, Stride::walk(HIDER_SPEED), world);
                body
            })
            .collect()
    }

    fn touches_blocking(world: &World, body: Body) -> Option<Solid> {
        world
            .solids
            .iter()
            .find(|s| blocks(s, body.y) && s.shape.distance(body.pos) < RADIUS - 1e-4)
            .copied()
    }

    #[test]
    fn random_walks_and_jumps_never_end_inside_a_solid_and_still_get_somewhere() {
        for kind in SceneKind::ALL {
            let world = World::generate(kind, 11);
            let mut rng = Rng::new(5);
            let mut travelled = 0.0;
            let mut highest: f32 = 0.0;
            for spawn in &world.spawns {
                let mut body = Body {
                    pos: *spawn,
                    ..Body::default()
                };
                let start = body.pos;
                for t in 0..400 {
                    if t % 20 == 0 {
                        body.yaw = rng.range(-4.0, 4.0);
                    }
                    let input = Input {
                        jump: rng.chance(0.1),
                        ..walk(Vec2::new(1.0, rng.range(-1.0, 1.0)), body.yaw)
                    }
                    .clamped();
                    body = step(body, &input, Stride::walk(SEEKER_SPEED), &world);
                    assert_eq!(touches_blocking(&world, body), None, "{kind:?} at {body:?}");
                    assert!(body.y >= 0.0, "{kind:?} under the floor: {body:?}");
                    assert!(world.bounds.grow(-RADIUS + 1e-4).contains(body.pos));
                    highest = highest.max(body.y);
                }
                travelled += body.pos.distance(start);
            }
            assert!(travelled > 50.0, "{kind:?} avatars moved {travelled}");
            assert!(highest > 0.5, "{kind:?} avatars jumped");
        }
    }

    #[test]
    fn a_jump_from_rest_rises_its_apex_and_lands_at_the_height_it_left() {
        let world = World::open(SceneKind::Park);
        let path = heights(Body::default(), &jump(), 1, &world);
        let rest = heights(path[0], &Input::default(), 40, &world);
        let apex = rest.iter().map(|b| b.y).fold(path[0].y, f32::max);
        assert!((apex - JUMP_APEX).abs() < 0.05, "apex {apex}");
        let last = rest[39];
        assert_eq!((last.y, last.vy), (0.0, 0.0), "landed");
    }

    #[test]
    fn a_jump_without_steering_carries_ahead_and_a_steered_one_goes_where_it_is_steered() {
        let world = World::open(SceneKind::Park);
        let stride = Stride::walk(HIDER_SPEED);
        let fly = |mv: Vec2, stride: Stride| {
            let mut body = step(
                Body::default(),
                &Input {
                    jump: true,
                    ..walk(mv, 0.0)
                },
                stride,
                &world,
            );
            while body.vy != 0.0 {
                body = step(body, &walk(mv, 0.0), stride, &world);
            }
            let landed = body;
            assert!(!landed.leap, "the leap ends on landing");
            assert_eq!(
                step(landed, &Input::default(), stride, &world),
                landed,
                "and stops there"
            );
            landed.pos
        };
        let ahead = fly(Vec2::ZERO, stride);
        assert!(ahead.x.abs() < 1e-4 && ahead.y > 1.5, "ahead: {ahead:?}");
        let back = fly(Vec2::new(-1.0, 0.0), stride);
        assert!(back.y < -1.5, "steered back: {back:?}");
        let held = Stride {
            leaps: false,
            ..stride
        };
        assert_eq!(
            fly(Vec2::ZERO, held),
            Vec2::ZERO,
            "straight up where leaps are held"
        );
    }

    #[test]
    fn only_a_jump_leaps_not_a_pad_or_a_fall() {
        let mut world = World::open(SceneKind::Park);
        world.pads.push(crate::world::Pad {
            center: Vec2::ZERO,
            radius: 0.7,
            y: 0.0,
            boost: 10.0,
        });
        let high = Body {
            pos: Vec2::new(5.0, 0.0),
            y: 3.0,
            ..Body::default()
        };
        for (from, input) in [(Body::default(), jump()), (high, Input::default())] {
            for b in heights(from, &input, 10, &world) {
                assert_eq!(b.pos, from.pos, "straight up and down");
            }
        }
    }

    #[test]
    fn a_stride_with_a_higher_jump_peaks_that_high() {
        let world = World::open(SceneKind::Park);
        let leap = Stride {
            jump: 3.5,
            ..Stride::walk(HIDER_SPEED)
        };
        let mut body = step(Body::default(), &jump(), leap, &world);
        let mut apex = body.y;
        for _ in 0..60 {
            body = step(body, &Input::default(), leap, &world);
            apex = apex.max(body.y);
        }
        assert!((apex - 3.5).abs() < 0.1, "apex {apex}");
    }

    #[test]
    fn holding_jump_in_the_air_does_not_jump_again_until_landing() {
        let world = World::open(SceneKind::Park);
        let path = heights(Body::default(), &jump(), 60, &world);
        let takeoffs = path
            .windows(2)
            .filter(|w| w[0].vy <= 0.0 && w[1].vy > 0.0)
            .count();
        let airtime = path.iter().take_while(|b| b.y > 0.0).count();
        assert!(airtime > 8, "one jump lasts {airtime} ticks");
        assert!(takeoffs <= 60 / airtime, "{takeoffs} hops in 60 ticks");
        let apex = path.iter().map(|b| b.y).fold(0.0, f32::max);
        assert!(apex < JUMP_APEX + 0.05, "no double jump: {apex}");
    }

    #[test]
    fn a_jump_lands_on_a_knee_high_ledge_but_not_a_head_high_one() {
        for (height, lands) in [(0.8, true), (1.5, false)] {
            let world = ahead(0.0, height);
            let mut body = Body::default();
            // 12 ticks at 4 u/s ends 2.4 u ahead, on the ledge's far half.
            for t in 0..12 {
                let input = Input {
                    jump: t == 0,
                    ..walk(Vec2::new(1.0, 0.0), 0.0)
                };
                body = step(body, &input, Stride::walk(HIDER_SPEED), &world);
            }
            if lands {
                assert_eq!(body.y, height, "on top: {body:?}");
                assert!(body.pos.y > 1.0 + RADIUS, "over the ledge: {body:?}");
            } else {
                assert_eq!(body.y, 0.0, "still on the floor: {body:?}");
                assert!(body.pos.y < 1.0 - RADIUS + 0.01, "stopped at it: {body:?}");
            }
        }
    }

    #[test]
    fn a_low_step_is_walked_onto_and_walking_off_a_ledge_falls() {
        let world = ahead(0.0, STEP_UP * 0.8);
        let mut body = Body::default();
        let fwd = walk(Vec2::new(1.0, 0.0), 0.0);
        for _ in 0..10 {
            body = step(body, &fwd, Stride::walk(HIDER_SPEED), &world);
        }
        assert_eq!(body.y, STEP_UP * 0.8, "stepped up: {body:?}");
        let world = ahead(0.0, 2.0);
        let mut body = Body {
            pos: Vec2::new(0.0, 2.5),
            y: 2.0,
            ..Body::default()
        };
        let path = heights(body, &fwd, 30, &world);
        body = path[29];
        assert!(body.pos.y > 3.0 + RADIUS, "walked off: {body:?}");
        assert_eq!(body.y, 0.0, "fell to the floor: {body:?}");
        assert!(
            path.iter().any(|b| b.y > 0.0 && b.y < 2.0),
            "fell, not teleported"
        );
    }

    #[test]
    fn avatars_walk_under_a_high_platform_but_not_a_low_one() {
        for (base, passes) in [(1.2, true), (0.6, false)] {
            let world = ahead(base, base + 0.5);
            let path = heights(Body::default(), &walk(Vec2::new(1.0, 0.0), 0.0), 30, &world);
            let end = path[29].pos.y;
            assert_eq!(end > 3.0, passes, "base {base}: ended at {end}");
            assert!(
                path.iter().all(|b| b.y == 0.0),
                "base {base} stays on the floor"
            );
        }
    }

    #[test]
    fn jumping_under_a_platform_bumps_the_head_and_falls_back() {
        let base = 1.6;
        let world = ahead(base, 2.0);
        let start = Body {
            pos: Vec2::new(0.0, 2.0),
            ..Body::default()
        };
        let first = step(start, &jump(), Stride::walk(HIDER_SPEED), &world);
        let path = heights(first, &Input::default(), 30, &world);
        let top = path.iter().map(|b| b.y).fold(first.y, f32::max);
        assert!(top + HEIGHT <= base + 1e-4, "head stays under: {top}");
        assert!(top > base - HEIGHT - 0.1, "reached the underside: {top}");
        assert_eq!(path[29].y, 0.0);
    }

    #[test]
    fn a_pad_throws_an_avatar_to_its_apex_and_lands_it_on_a_counter() {
        let mut world = ahead(0.0, 9.0);
        world.pads.push(crate::world::Pad {
            center: Vec2::new(0.0, 0.0),
            radius: 0.7,
            y: 0.0,
            boost: launch_speed(12.0),
        });
        let still = heights(Body::default(), &Input::default(), 30, &world);
        let apex = still.iter().map(|b| b.y).fold(0.0, f32::max);
        assert!((apex - 12.0).abs() < 0.6, "apex {apex}");

        let mut body = Body::default();
        let mut top = Body::default();
        for t in 0..60 {
            // Rise clear of the counter's face, then steer over its middle.
            let fwd = if t > 3 && body.pos.y < 2.0 { 1.0 } else { 0.0 };
            body = step(
                body,
                &walk(Vec2::new(fwd, 0.0), 0.0),
                Stride::walk(HIDER_SPEED),
                &world,
            );
            if body.y == 9.0 && body.vy == 0.0 {
                top = body;
                break;
            }
        }
        assert_eq!(top.y, 9.0, "landed on the counter: {body:?}");
        assert!((1.0..3.0).contains(&top.pos.y), "on top of it: {top:?}");
    }

    #[test]
    fn walking_diagonally_into_a_wall_slides_along_it() {
        let mut world = World::open(SceneKind::Park);
        world.solids.push(Solid::ground(
            Footprint::Aabb(Aabb2 {
                min: Vec2::new(-10.0, 1.0),
                max: Vec2::new(10.0, 2.0),
            }),
            2.0,
        ));
        let mut body = Body::default();
        let yaw = std::f32::consts::FRAC_PI_4;
        for _ in 0..40 {
            body = step(
                body,
                &walk(Vec2::new(1.0, 0.0), yaw),
                Stride::walk(HIDER_SPEED),
                &world,
            );
        }
        assert!(
            (body.pos.y - (1.0 - RADIUS)).abs() < 0.01,
            "pressed against the wall: {body:?}"
        );
        assert!(body.pos.x > 4.0, "slid along it: {body:?}");
    }

    #[test]
    fn seeker_covers_exactly_1_1_times_the_hider_distance() {
        let world = World::open(SceneKind::Park);
        let input = walk(Vec2::new(1.0, 0.0), 0.0);
        let (mut h, mut s) = (Body::default(), Body::default());
        for _ in 0..20 {
            h = step(h, &input, Stride::walk(HIDER_SPEED), &world);
            s = step(s, &input, Stride::walk(SEEKER_SPEED), &world);
        }
        assert!((h.pos.y - 4.0).abs() < 1e-4, "hider makes 4 u/s: {h:?}");
        assert!((s.pos.y / h.pos.y - 1.1).abs() < 1e-5, "{s:?} vs {h:?}");
        assert_eq!(SEEKER_SPEED / HIDER_SPEED, 1.1);
    }

    #[test]
    fn diagonal_input_is_no_faster_than_straight() {
        let world = World::open(SceneKind::Park);
        let diag = walk(Vec2::new(1.0, 1.0), 0.3).clamped();
        let straight = walk(Vec2::new(1.0, 0.0), 0.3);
        let a = step(Body::default(), &diag, Stride::walk(HIDER_SPEED), &world);
        let b = step(
            Body::default(),
            &straight,
            Stride::walk(HIDER_SPEED),
            &world,
        );
        assert!((a.pos.length() - b.pos.length()).abs() < 1e-5);
    }

    /// A strip of water across the way north, with a low deck over it at
    /// the origin.
    fn stream() -> World {
        let mut world = World::open(SceneKind::River);
        let strip = Aabb2::centered(Vec2::new(0.0, 5.0), Vec2::new(18.0, 2.0));
        world.water.push(Footprint::Aabb(strip));
        let deck = Aabb2::centered(Vec2::new(0.0, 5.0), Vec2::new(1.3, 3.2));
        world.solids.push(Solid::ground(Footprint::Aabb(deck), 0.2));
        world
    }

    #[test]
    fn a_walker_never_gets_over_water_but_by_the_deck_and_a_swimmer_does() {
        let world = stream();
        let stride = Stride::walk(HIDER_SPEED);
        let mut rng = Rng::new(4);
        for from in [Body::default(), dropped(Vec2::new(8.0, 0.0))] {
            let mut body = from;
            for t in 0..6000 {
                let input = Input {
                    jump: rng.chance(0.2),
                    ..walk(
                        Vec2::new(rng.range(-0.2, 1.0), rng.range(-1.0, 1.0)),
                        if (t / 200) % 2 == 0 {
                            0.0
                        } else {
                            std::f32::consts::PI
                        },
                    )
                };
                body = step(body, &input, stride, &world);
                assert!(!world.in_water(body.pos, 0.0), "tick {t}: {body:?}");
            }
        }
        let go = |x: f32, stride: Stride| {
            let mut body = Body {
                pos: Vec2::new(x, 0.0),
                ..Body::default()
            };
            for _ in 0..80 {
                body = step(body, &walk(Vec2::new(1.0, 0.0), 0.0), stride, &world);
            }
            body.pos.y
        };
        assert!(go(0.0, stride) > 8.0, "over the deck");
        assert!((2.5..3.0).contains(&go(8.0, stride)), "stopped at the bank");
        let swimmer = Stride {
            swim: Some(1.0),
            ..stride
        };
        assert!(go(8.0, swimmer) > 8.0, "swims");
    }

    #[test]
    fn a_deck_side_is_slid_along_not_stuck_to() {
        let world = stream();
        let mut body = Body {
            pos: Vec2::new(0.0, 4.0),
            y: 0.2,
            ..Body::default()
        };
        for _ in 0..80 {
            let input = walk(Vec2::new(0.7, 0.7), 0.0);
            body = step(body, &input, Stride::walk(HIDER_SPEED), &world);
        }
        assert!(body.pos.y > 8.0, "{body:?}");
    }

    #[test]
    fn a_dropped_avatar_sinks_at_an_even_pace_steers_and_then_walks_and_jumps() {
        let world = World::open(SceneKind::Park);
        let stride = Stride::walk(HIDER_SPEED);
        let ahead = walk(Vec2::new(1.0, 0.0), 0.0);
        let mut body = dropped(Vec2::ZERO);
        let mut ticks = 0;
        while body.glide {
            let next = step(body, &ahead, stride, &world);
            assert!(body.y - next.y <= GLIDE_SPEED * DT + 1e-4);
            body = next;
            ticks += 1;
        }
        let secs = ticks as f32 * DT;
        assert!((3.5..4.5).contains(&secs), "{secs} s");
        assert_eq!((body.y, body.vy), (0.0, 0.0));
        assert!(body.pos.y > 10.0, "steered: {body:?}");
        let up = step(body, &jump(), stride, &world);
        assert!(up.y > 0.0 && !up.glide, "an ordinary jump again");
    }
}
