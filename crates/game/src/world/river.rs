//! A wide jungle river winding the length of a long valley: plank bridges
//! over it and a sunken boat in it, banks of palms, giant trees whose crowns pads
//! reach, undergrowth and fallen logs, stilt huts, and a stepped temple
//! ruin, all walled in by jungle. Four times the ground of the other
//! scenes, for big rooms.

use super::{Aabb2, Builder, Footprint, LANDING, Material, Paint, SPAN, Shape, Vec2, Vec3, paint};
use crate::physics::JUMP_APEX;

/// Half the valley's length and width.
pub(super) const HALF: Vec2 = Vec2::new(80.0, 40.0);
/// Water circles along the course, this far apart.
const STEP: f32 = 2.0;
/// The river's half-width swings between these.
const NARROW: f32 = 4.0;
const WIDE: f32 = 6.0;
/// A tier of the temple, or a step up to a hut, is this much higher than
/// the last: a jump clears it.
const RISE: f32 = JUMP_APEX * 0.85;
/// Bridges, one in each equal length of the valley.
const BRIDGES: usize = 5;

const JUNGLE: Paint = paint([34, 78, 40], Material::Foliage);
const TRUNK: Paint = paint([92, 70, 52], Material::Wood);
const PALM_TRUNK: Paint = paint([124, 100, 70], Material::Wood);
const CANOPY: [Paint; 3] = [
    paint([44, 112, 46], Material::Foliage),
    paint([58, 128, 42], Material::Foliage),
    paint([36, 98, 56], Material::Foliage),
];
const FROND: Paint = paint([62, 136, 52], Material::Foliage);
const BUSH: [Paint; 2] = [
    paint([50, 120, 48], Material::Foliage),
    paint([70, 136, 50], Material::Foliage),
];
const LOG: Paint = paint([98, 76, 56], Material::Wood);
const BOULDER: [Paint; 2] = [
    paint([112, 110, 98], Material::Stone),
    paint([96, 98, 88], Material::Stone),
];
const TEMPLE: Paint = paint([150, 142, 116], Material::Stone);
const DECK: Paint = paint([128, 96, 64], Material::Wood);
const STILT: Paint = paint([96, 72, 50], Material::Wood);
const THATCH: Paint = paint([196, 164, 96], Material::Fabric);
const HULL: Paint = paint([104, 78, 54], Material::Wood);

pub(super) fn build(b: &mut Builder) {
    b.bounds = Aabb2::centered(Vec2::ZERO, HALF);
    b.perimeter(5.0, JUNGLE);
    let area = b.bounds;
    let course = river(b, area);
    let bridges = bridges(b, area, &course);
    boat(b, &course, &bridges);
    // Nothing but these stands in the water.
    let banks: Vec<Aabb2> = course
        .iter()
        .map(|&(c, r)| Aabb2::centered(c, Vec2::new(r + 0.8, r + 0.8)))
        .collect();
    b.keep_out.extend(banks);
    temple(b, area);
    for _ in 0..b.count(5, 7) {
        hut(b, area);
    }
    for _ in 0..b.count(24, 32) {
        let r = b.rng.range(0.6, 1.4);
        if let Some(c) = b.place(area, Vec2::new(r, r), 1.3) {
            let h = b.rng.range(0.7, 1.5);
            let finish = b.pick(&BOULDER);
            b.pillar(c, r, h, finish);
        }
    }
    for _ in 0..b.count(14, 20) {
        let long = b.rng.range(3.0, 5.5);
        let half = b.oriented(long, 0.6);
        if let Some(c) = b.place(area, half, 1.2) {
            b.block(Aabb2::centered(c, half), 0.6, LOG);
        }
    }
    let giants = b.solids.len();
    for _ in 0..b.count(14, 18) {
        let canopy = b.rng.range(2.2, 3.0);
        if let Some(c) = b.place(area, Vec2::new(0.6, 0.6), 2.0) {
            b.pillar(c, 0.6, 3.0, TRUNK);
            let leaves = b.pick(&CANOPY);
            let crown = Aabb2::centered(c, Vec2::new(canopy, canopy));
            b.platform(Shape::Cylinder, crown, 3.0, 4.6, leaves);
        }
    }
    b.pads_by(6, giants..b.solids.len());
    let clear: Vec<Aabb2> = b
        .pads
        .iter()
        .map(|d| Aabb2::centered(d.center, Vec2::new(d.radius + 1.1, d.radius + 1.1)))
        .collect();
    b.keep_out.extend(clear);
    // Palms: a slender trunk, and fronds high overhead that block nothing.
    for _ in 0..b.count(70, 90) {
        if let Some(c) = b.place(area, Vec2::new(0.25, 0.25), 0.8) {
            let tall = b.rng.range(3.6, 5.2);
            b.pillar(c, 0.2, tall, PALM_TRUNK);
            let spread = b.rng.range(1.6, 2.2);
            b.deco(
                Shape::Cylinder,
                Vec3::new(c.x, tall + 0.2, c.y),
                Vec3::new(spread * 2.0, 0.4, spread * 2.0),
                FROND,
            );
        }
    }
    for _ in 0..b.count(60, 80) {
        let r = b.rng.range(0.6, 1.1);
        if let Some(c) = b.place(area, Vec2::new(r, r), 0.9) {
            let h = b.rng.range(0.8, 1.3);
            let finish = b.pick(&BUSH);
            b.pillar(c, r, h, finish);
        }
    }
}

/// The river: water circles along a winding course down the valley's
/// length, from wall to wall. Returns each circle's centre and radius.
fn river(b: &mut Builder, area: Aabb2) -> Vec<(Vec2, f32)> {
    let tau = std::f32::consts::TAU;
    let (p1, p2, p3) = (
        b.rng.range(0.0, tau),
        b.rng.range(0.0, tau),
        b.rng.range(0.0, tau),
    );
    let (a1, a2) = (b.rng.range(10.0, 15.0), b.rng.range(3.0, 6.0));
    let (l1, l2) = (b.rng.range(60.0, 80.0), b.rng.range(25.0, 35.0));
    let limit = area.max.y - WIDE - 8.0;
    let mut course = Vec::new();
    let mut x = area.min.x - WIDE;
    while x <= area.max.x + WIDE {
        let z =
            (a1 * (tau * x / l1 + p1).sin() + a2 * (tau * x / l2 + p2).sin()).clamp(-limit, limit);
        let r = NARROW + (WIDE - NARROW) * 0.5 * (1.0 + (tau * x / 47.0 + p3).sin());
        let c = Vec2::new(x, z);
        b.water.push(Footprint::Circle {
            center: c,
            radius: r,
        });
        course.push((c, r));
        x += STEP;
    }
    course
}

/// Low plank bridges from bank to bank, each where its stretch of the river
/// is quickest to cross. Returns their decks.
fn bridges(b: &mut Builder, area: Aabb2, course: &[(Vec2, f32)]) -> Vec<Aabb2> {
    let stretch = (area.max.x - area.min.x) / BRIDGES as f32;
    let mut decks = Vec::new();
    for k in 0..BRIDGES {
        let from = area.min.x + stretch * k as f32;
        // Neighbours keep clear of each other and of the valley's ends.
        let shortest = (4..stretch as usize - 3)
            .filter_map(|i| {
                let x = from + i as f32;
                super::banks(course, x).map(|(lo, hi)| (x, lo, hi))
            })
            .min_by(|a, b| (a.2 - a.1).total_cmp(&(b.2 - b.1)));
        let Some((x, lo, hi)) = shortest else {
            continue;
        };
        let deck = Aabb2 {
            min: Vec2::new(x - SPAN, lo - LANDING),
            max: Vec2::new(x + SPAN, hi + LANDING),
        };
        b.bridge(deck, DECK, STILT);
        decks.push(deck);
    }
    decks
}

/// A wrecked boat half sunk mid-river, clear of the `bridges`: a low hull
/// and a leaning mast.
fn boat(b: &mut Builder, course: &[(Vec2, f32)], bridges: &[Aabb2]) {
    let pick = b.rng.range(0.3, 0.7);
    let half = Vec2::new(1.9, 0.75);
    let first = (course.len() as f32 * pick) as usize;
    let Some(&(c, _)) = course.iter().skip(first).find(|(c, _)| {
        let hull = Aabb2::centered(*c, half).grow(1.0);
        !bridges.iter().any(|d| d.overlaps(&hull))
    }) else {
        return;
    };
    b.block(Aabb2::centered(c, half), 0.5, HULL);
    b.deco(
        Shape::Cylinder,
        Vec3::new(c.x + 0.4, 1.7, c.y),
        Vec3::new(0.12, 2.4, 0.12),
        STILT,
    );
}

/// A stepped temple ruin: three tiers, each a jump above the last, with a
/// shrine of four columns and a roof on top, and broken columns around.
fn temple(b: &mut Builder, area: Aabb2) {
    let base = 5.0;
    let Some(c) = b.place(area, Vec2::new(base + 1.5, base + 1.5), 2.0) else {
        return;
    };
    for k in 0..3 {
        let half = base - 1.4 * k as f32;
        b.block(
            Aabb2::centered(c, Vec2::new(half, half)),
            RISE * (k + 1) as f32,
            TEMPLE,
        );
    }
    let top = RISE * 3.0;
    let shrine = base - 2.8 - 0.4;
    for (dx, dz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let at = c + Vec2::new(dx, dz) * shrine;
        b.platform(
            Shape::Cylinder,
            Aabb2::centered(at, Vec2::new(0.3, 0.3)),
            top,
            top + 2.2,
            TEMPLE,
        );
    }
    b.platform(
        Shape::Box,
        Aabb2::centered(c, Vec2::new(shrine + 0.5, shrine + 0.5)),
        top + 2.2,
        top + 2.6,
        TEMPLE,
    );
    for _ in 0..b.count(3, 5) {
        let a = b.rng.range(0.0, std::f32::consts::TAU);
        let at = c + Vec2::new(a.sin(), a.cos()) * (base + 1.2);
        if b.fits(Aabb2::centered(at, Vec2::new(0.4, 0.4)), 0.3) {
            let h = b.rng.range(0.6, 2.2);
            b.pillar(at, 0.35, h, TEMPLE);
        }
    }
}

/// A hut on stilts: a deck a little above head height on four posts,
/// reached by a step, under a thatched roof.
fn hut(b: &mut Builder, area: Aabb2) {
    let deck = 1.6;
    let half = Vec2::new(1.6, 1.6);
    let Some(c) = b.place(area, half + Vec2::new(1.2, 0.0), 1.0) else {
        return;
    };
    for (dx, dz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let at = c + Vec2::new(dx, dz) * (half.x - 0.15);
        b.block(Aabb2::centered(at, Vec2::new(0.1, 0.1)), deck, STILT);
    }
    b.platform(Shape::Box, Aabb2::centered(c, half), deck, deck + 0.2, DECK);
    let step = Vec2::new(c.x + half.x + 0.6, c.y);
    b.block(Aabb2::centered(step, Vec2::new(0.6, 0.6)), RISE, DECK);
    b.deco(
        Shape::Box,
        Vec3::new(c.x, deck + 2.0, c.y),
        Vec3::new(half.x * 2.0 + 0.6, 1.0, half.y * 2.0 + 0.6),
        THATCH,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SceneKind;
    use crate::world::{World, spawns_for};

    #[test]
    fn a_river_runs_the_valley_length_with_room_for_a_big_crowd() {
        for seed in 0..12 {
            let w = World::generate(SceneKind::River, seed);
            assert_eq!(w.bounds, Aabb2::centered(Vec2::ZERO, HALF));
            assert_eq!(w.spawns.len(), spawns_for(SceneKind::River));
            let river = |p: Vec2| w.water.iter().any(|f| f.distance(p) <= 0.0);
            let wet = |x: f32| (-40..=40).any(|z| river(Vec2::new(x, z as f32)));
            for x in [-78.0, -40.0, 0.0, 40.0, 78.0] {
                assert!(wet(x), "seed {seed}: no river at x {x}");
            }
            assert!(w.in_water(Vec2::ZERO, 0.0) || !w.in_water(Vec2::ZERO, 2.0));
            assert!(!w.spawns.iter().all(|&s| w.in_water(s, 0.0)));
            let temple = w
                .solids
                .iter()
                .filter(|s| s.height > 2.0 && s.height < 2.7 && s.base == 0.0)
                .count();
            assert!(temple >= 1, "seed {seed}: no temple top");
            let size = crate::wire::encode(&w).len();
            assert!(size < 64 * 1024, "seed {seed}: {size} bytes");
        }
    }

    #[test]
    fn bridges_join_the_banks_and_can_be_walked_from_end_to_end() {
        use crate::model::{Body, Input};
        use crate::physics::{Stride, step};
        use crate::world::nav::NavGrid;
        for seed in 0..12 {
            let w = World::generate(SceneKind::River, seed);
            let safe = crate::rules::zone(&w, 1.0);
            let grid = NavGrid::new(&w);
            let decks: Vec<Aabb2> = w
                .solids
                .iter()
                .filter(|s| s.height == super::super::PLANKS)
                .map(|s| s.shape.bounds())
                .collect();
            assert_eq!(decks.len(), BRIDGES, "seed {seed}");
            assert!(
                decks
                    .iter()
                    .filter(|d| safe.covers(d.center(), 0.0))
                    .count()
                    >= 3
            );
            for d in decks {
                let x = d.center().x;
                let (south, north) = (Vec2::new(x, d.min.y - 0.5), Vec2::new(x, d.max.y + 0.5));
                assert!(grid.in_largest(south) && grid.in_largest(north), "{seed}");
                let mut body = Body {
                    pos: south,
                    ..Body::default()
                };
                let ahead = Input {
                    mv: Vec2::new(1.0, 0.0),
                    ..Input::default()
                };
                for _ in 0..400 {
                    body = step(body, &ahead, Stride::walk(4.0), &w);
                    if body.pos.y > d.max.y {
                        break;
                    }
                }
                assert!(body.pos.y > d.max.y, "seed {seed}: over {d:?}, at {body:?}");
            }
        }
    }
}
