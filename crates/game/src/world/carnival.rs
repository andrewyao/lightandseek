//! A carnival on a lawn crossed by paths: great wheels whose gondolas
//! launch pads reach, climbing walls stepped a jump apart, big tops, open
//! pavilions to hide under, carousels, game booths, and food carts.

use super::{Aabb2, Builder, Material, Paint, Shape, Vec2, Vec3, paint};
use crate::physics::JUMP_APEX;

const FENCE: Paint = paint([214, 196, 160], Material::Wood);
const PATH: Paint = paint([196, 178, 146], Material::Concrete);
/// The wheel's frame, drawn whole by the client from one box the size of
/// the wheel's disc.
const FRAME: Paint = paint([235, 235, 240], Material::Metal);
const LEG: Paint = paint([200, 200, 206], Material::Metal);
const GONDOLAS: [Paint; 4] = [
    paint([220, 60, 60], Material::Fabric),
    paint([250, 200, 60], Material::Fabric),
    paint([70, 140, 220], Material::Fabric),
    paint([90, 190, 110], Material::Fabric),
];
const TENTS: [Paint; 3] = [
    paint([210, 50, 50], Material::Fabric),
    paint([60, 110, 200], Material::Fabric),
    paint([240, 170, 40], Material::Fabric),
];
const HOLDS: [Paint; 3] = [
    paint([150, 140, 128], Material::Stone),
    paint([168, 150, 132], Material::Stone),
    paint([132, 136, 142], Material::Stone),
];
const BOOTH: Paint = paint([180, 120, 70], Material::Wood);
const AWNINGS: [Paint; 3] = [
    paint([230, 70, 90], Material::Fabric),
    paint([60, 170, 170], Material::Fabric),
    paint([250, 210, 80], Material::Fabric),
];
const DECK: Paint = paint([170, 110, 70], Material::Wood);
const POLE: Paint = paint([230, 200, 90], Material::Metal);
const CART: Paint = paint([230, 230, 236], Material::Metal);
const BALE: Paint = paint([214, 180, 96], Material::Grass);

/// The great wheel: its hub this high, its gondolas this far out.
const HUB: f32 = 6.5;
const WHEEL_RADIUS: f32 = 5.0;
const GONDOLA_COUNT: usize = 8;
/// A climbing wall's steps rise by this much: one jump up each.
const CLIMB_STEP: f32 = JUMP_APEX * 0.85;

pub(super) fn build(b: &mut Builder) {
    b.perimeter(2.0, FENCE);
    let area = b.bounds;
    // A cross of paths through every `MIDWAY` square, running end to end.
    let span = area.max - area.min;
    let (xs, ys) = (midways(area.min.x, span.x), midways(area.min.y, span.y));
    let mut paths = Vec::new();
    for &x in &xs {
        b.deco(
            Shape::Box,
            Vec3::new(x, 0.006, area.center().y),
            Vec3::new(2.4, 0.01, span.y - 4.0),
            PATH,
        );
        paths.push(Aabb2::centered(
            Vec2::new(x, area.center().y),
            Vec2::new(1.2, span.y / 2.0),
        ));
    }
    for &y in &ys {
        b.deco(
            Shape::Box,
            Vec3::new(area.center().x, 0.005, y),
            Vec3::new(span.x - 4.0, 0.01, 2.4),
            PATH,
        );
        paths.push(Aabb2::centered(
            Vec2::new(area.center().x, y),
            Vec2::new(span.x / 2.0, 1.2),
        ));
    }
    // Keep the paths clear of the big pieces.
    let before = b.keep_out.len();
    let n = paths.len();
    b.keep_out.extend(paths);
    // A great wheel for every row of the midway.
    for _ in 0..ys.len() {
        let gondolas = wheel(b, area);
        b.pads_by(3, gondolas);
    }
    for _ in 0..b.dense(2, 2) {
        climbing_wall(b, area);
    }
    // Pads keep their own keep-out regions; only the paths open up.
    b.keep_out.drain(before..before + n);
    for _ in 0..b.dense(1, 2) {
        let r = b.rng.range(3.0, 3.8);
        if let Some(c) = b.place(area, Vec2::new(r, r), 1.6) {
            let finish = b.pick(&TENTS);
            b.pillar(c, r, 2.8, finish);
        }
    }
    for _ in 0..b.dense(2, 3) {
        pavilion(b, area);
    }
    for _ in 0..b.dense(1, 1) {
        carousel(b, area);
    }
    for _ in 0..b.dense(5, 7) {
        let half = b.oriented(2.4, 1.4);
        if let Some(c) = b.place(area, half, 1.2) {
            b.block(Aabb2::centered(c, half), 1.1, BOOTH);
            let awning = b.pick(&AWNINGS);
            b.deco(
                Shape::Box,
                Vec3::new(c.x, 2.05, c.y),
                Vec3::new(half.x * 2.0 + 0.3, 0.12, half.y * 2.0 + 0.3),
                awning,
            );
        }
    }
    for _ in 0..b.dense(3, 4) {
        let half = b.oriented(1.4, 0.8);
        if let Some(c) = b.place(area, half, 1.0) {
            b.block(Aabb2::centered(c, half), 1.0, CART);
        }
    }
    for _ in 0..b.dense(6, 9) {
        let half = b.oriented(1.2, 0.6);
        if let Some(c) = b.place(area, half, 0.8) {
            b.block(Aabb2::centered(c, half), 0.6, BALE);
        }
    }
}

/// The side of the square each cross of paths runs through.
const MIDWAY: f32 = 40.0;

/// Where paths run across a span `wide` from `lo`: through the middle of
/// each `MIDWAY` stretch of it, at least one.
fn midways(lo: f32, wide: f32) -> Vec<f32> {
    let n = (wide / MIDWAY).round().max(1.0) as usize;
    let pitch = wide / n as f32;
    (0..n).map(|i| lo + (i as f32 + 0.5) * pitch).collect()
}

/// A great wheel standing in a vertical plane: two legs up to its hub and
/// a ring of gondolas, each one a platform to stand on. Returns the
/// gondolas' solids.
fn wheel(b: &mut Builder, area: Aabb2) -> std::ops::Range<usize> {
    let along_x = b.rng.chance(0.5);
    let reach = WHEEL_RADIUS + 1.0;
    let half = if along_x {
        Vec2::new(reach, 1.4)
    } else {
        Vec2::new(1.4, reach)
    };
    let Some(c) = b.place(area, half, 2.0) else {
        return b.solids.len()..b.solids.len();
    };
    // The plane's direction, and across it.
    let (u, v) = if along_x {
        (Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0))
    } else {
        (Vec2::new(0.0, 1.0), Vec2::new(1.0, 0.0))
    };
    for side in [-1.0, 1.0] {
        let foot = c + v * (side * 1.0);
        b.block(Aabb2::centered(foot, Vec2::new(0.25, 0.25)), HUB, LEG);
    }
    let disc = 2.0 * WHEEL_RADIUS + 1.0;
    let size = if along_x {
        Vec3::new(disc, disc, 0.3)
    } else {
        Vec3::new(0.3, disc, disc)
    };
    b.deco(Shape::Box, Vec3::new(c.x, HUB, c.y), size, FRAME);
    let first = b.solids.len();
    for k in 0..GONDOLA_COUNT {
        let a = (k as f32 + 0.5) / GONDOLA_COUNT as f32 * std::f32::consts::TAU;
        let at = c + u * (WHEEL_RADIUS * a.sin());
        let floor = HUB - WHEEL_RADIUS * a.cos();
        let half = if along_x {
            Vec2::new(0.7, 0.6)
        } else {
            Vec2::new(0.6, 0.7)
        };
        let finish = GONDOLAS[k % GONDOLAS.len()];
        b.platform(
            Shape::Box,
            Aabb2::centered(at, half),
            floor - 0.12,
            floor,
            finish,
        );
    }
    first..b.solids.len()
}

/// A stepped climbing wall: a run of blocks each `CLIMB_STEP` higher than
/// the last, ending in a lookout.
fn climbing_wall(b: &mut Builder, area: Aabb2) {
    const STEPS: usize = 4;
    const DEPTH: f32 = 1.2;
    const WIDE: f32 = 2.6;
    let along_x = b.rng.chance(0.5);
    let length = STEPS as f32 * DEPTH;
    let half = if along_x {
        Vec2::new(length / 2.0, WIDE / 2.0)
    } else {
        Vec2::new(WIDE / 2.0, length / 2.0)
    };
    let Some(c) = b.place(area, half, 1.6) else {
        return;
    };
    let rising = if b.rng.chance(0.5) { 1.0 } else { -1.0 };
    let finish = b.pick(&HOLDS);
    for k in 0..STEPS {
        let offset = rising * (k as f32 + 0.5 - STEPS as f32 / 2.0) * DEPTH;
        let (at, step) = if along_x {
            (
                Vec2::new(c.x + offset, c.y),
                Vec2::new(DEPTH / 2.0, WIDE / 2.0),
            )
        } else {
            (
                Vec2::new(c.x, c.y + offset),
                Vec2::new(WIDE / 2.0, DEPTH / 2.0),
            )
        };
        b.block(
            Aabb2::centered(at, step),
            CLIMB_STEP * (k + 1) as f32,
            finish,
        );
    }
}

/// An open-sided tent: a canopy on four poles, high enough to hide under.
fn pavilion(b: &mut Builder, area: Aabb2) {
    let r = b.rng.range(2.0, 2.6);
    let Some(c) = b.place(area, Vec2::new(r, r), 1.4) else {
        return;
    };
    let finish = b.pick(&TENTS);
    b.platform(
        Shape::Cylinder,
        Aabb2::centered(c, Vec2::new(r, r)),
        2.1,
        2.35,
        finish,
    );
    let inset = r * 0.62;
    for (dx, dy) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
        b.pillar(c + Vec2::new(dx * inset, dy * inset), 0.08, 2.1, POLE);
    }
}

/// A carousel: a deck you jump onto, a centre pole, and a canopy over it.
fn carousel(b: &mut Builder, area: Aabb2) {
    let r = 2.6;
    let Some(c) = b.place(area, Vec2::new(r, r), 1.6) else {
        return;
    };
    b.pillar(c, r - 0.2, 0.45, DECK);
    b.pillar(c, 0.25, 2.7, POLE);
    let finish = b.pick(&TENTS);
    b.platform(
        Shape::Cylinder,
        Aabb2::centered(c, Vec2::new(r, r)),
        2.7,
        2.95,
        finish,
    );
    for k in 0..8 {
        let a = k as f32 / 8.0 * std::f32::consts::TAU;
        let at = c + Vec2::new(a.sin(), a.cos()) * (r * 0.7);
        b.deco(
            Shape::Cylinder,
            Vec3::new(at.x, 1.575, at.y),
            Vec3::new(0.06, 2.25, 0.06),
            POLE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SceneKind;
    use crate::world::World;

    #[test]
    fn every_carnival_has_a_wheel_per_row_whose_gondolas_pads_reach() {
        for seed in 0..40 {
            let w = World::generate(SceneKind::Carnival, seed);
            let rows = midways(w.bounds.min.y, w.bounds.max.y - w.bounds.min.y).len();
            let wheels: Vec<_> = w
                .props
                .iter()
                .filter(|p| p.material == Material::Metal && p.size.y > 2.0 * WHEEL_RADIUS)
                .collect();
            assert_eq!(wheels.len(), rows, "seed {seed}: a wheel a row");
            let gondolas: Vec<_> = w
                .solids
                .iter()
                .filter(|s| s.base > 1.0 && s.height - s.base < 0.2)
                .collect();
            assert_eq!(gondolas.len(), rows * GONDOLA_COUNT, "seed {seed}");
            let top = gondolas.iter().map(|s| s.height).fold(0.0, f32::max);
            assert!(top > HUB + WHEEL_RADIUS * 0.8, "seed {seed}: {top}");
            for wheel in wheels {
                let hub = Vec2::new(wheel.center.x, wheel.center.z);
                assert!(
                    w.pads.iter().any(|d| gondolas.iter().any(|s| {
                        s.shape.distance(hub) < WHEEL_RADIUS + 1.0
                            && s.shape.distance(d.center) < d.radius + 1.0
                    })),
                    "seed {seed}: a pad by a gondola of the wheel at {hub:?}"
                );
            }
        }
    }

    #[test]
    fn paths_cross_through_every_forty_metres() {
        assert_eq!(midways(-20.0, 40.0), vec![0.0]);
        assert_eq!(midways(-60.0, 120.0), vec![-40.0, 0.0, 40.0]);
    }

    #[test]
    fn climbing_walls_rise_by_less_than_a_jump_per_step() {
        for seed in 0..40 {
            let w = World::generate(SceneKind::Carnival, seed);
            let mut steps: Vec<f32> = w
                .solids
                .iter()
                .filter(|s| s.base == 0.0)
                .filter(|s| {
                    w.props.iter().any(|p| {
                        p.material == Material::Stone
                            && (p.size.y - s.height).abs() < 1e-4
                            && s.shape.bounds().contains(Vec2::new(p.center.x, p.center.z))
                    })
                })
                .map(|s| s.height)
                .collect();
            steps.sort_by(f32::total_cmp);
            assert!(!steps.is_empty(), "seed {seed}: a climbing wall");
            assert!(steps[0] < JUMP_APEX, "seed {seed}: the first step");
            for pair in steps.windows(2) {
                assert!(pair[1] - pair[0] < JUMP_APEX, "seed {seed}: {pair:?}");
            }
        }
    }
}
