//! An island ringed by shallow sea and sandy beach: villages of small
//! houses to search room by room, farms with barns, silos, and fields of
//! round bales, woods of oaks and pines, boulders, a pier, and a lookout
//! tower in the middle that pads reach. The biggest world, for big rooms.

use super::{Aabb2, Builder, Footprint, Material, PAD_CLEARANCE, Paint, Shape, Vec2, Vec3, paint};

/// Half the island's side, sea included.
pub(super) const HALF: f32 = 80.0;
/// The open sea reaches this far in from each edge.
const SEA: f32 = 10.0;
/// And the beach this far beyond it.
const BEACH: f32 = 8.0;
/// Coves bite into the beach this often along each shore.
const COVE_STEP: f32 = 6.0;
/// A house's walls, and the floor of the lookout's deck.
const STOREY: f32 = 2.6;
const WALL: f32 = 0.3;
const DOOR: f32 = 1.6;
const LOOKOUT: f32 = 7.0;

const OCEAN: Paint = paint([46, 120, 160], Material::Water);
const SAND: Paint = paint([222, 202, 152], Material::Concrete);
const DIRT: Paint = paint([150, 120, 84], Material::Concrete);
const SOIL: Paint = paint([108, 82, 56], Material::Plain);
const CROPS: [Paint; 2] = [
    paint([206, 176, 78], Material::Grass),
    paint([112, 150, 60], Material::Grass),
];
const HAY: Paint = paint([214, 180, 96], Material::Grass);
const WALLS: [Paint; 3] = [
    paint([226, 218, 196], Material::Plaster),
    paint([206, 190, 160], Material::Plaster),
    paint([170, 128, 92], Material::Wood),
];
const BARN: Paint = paint([160, 54, 44], Material::Wood);
const CEILING: Paint = paint([120, 96, 70], Material::Wood);
const ROOFS: [Paint; 3] = [
    paint([170, 74, 54], Material::Tile),
    paint([96, 92, 98], Material::Tile),
    paint([132, 84, 60], Material::Tile),
];
const CRATE: Paint = paint([150, 112, 70], Material::Wood);
const TABLE: Paint = paint([120, 86, 58], Material::Wood);
const SILO: Paint = paint([200, 204, 210], Material::Metal);
const WELL: Paint = paint([150, 146, 136], Material::Concrete);
const TIMBER: Paint = paint([110, 82, 56], Material::Wood);
const TRUNK: Paint = paint([96, 72, 52], Material::Wood);
const OAK: [Paint; 2] = [
    paint([66, 120, 52], Material::Foliage),
    paint([82, 132, 50], Material::Foliage),
];
const PINE: [Paint; 2] = [
    paint([38, 88, 54], Material::Foliage),
    paint([46, 100, 60], Material::Foliage),
];
const BUSH: [Paint; 2] = [
    paint([64, 124, 52], Material::Foliage),
    paint([84, 138, 58], Material::Foliage),
];
const BOULDER: [Paint; 2] = [
    paint([132, 128, 120], Material::Stone),
    paint([112, 110, 104], Material::Stone),
];

pub(super) fn build(b: &mut Builder) {
    b.bounds = Aabb2::centered(Vec2::ZERO, Vec2::new(HALF, HALF));
    // Too low to see: the sea itself is the edge.
    b.perimeter(0.05, OCEAN);
    shore(b);
    let inland = b.bounds.grow(-(SEA + BEACH));
    roads(b, inland);
    let middle = Aabb2::centered(Vec2::ZERO, Vec2::new(16.0, 16.0));
    lookout(b, middle);
    for _ in 0..b.count(2, 3) {
        farm(b, inland);
    }
    for _ in 0..b.count(4, 5) {
        village(b, inland);
    }
    for _ in 0..b.count(3, 4) {
        let half = Vec2::new(13.0, 13.0);
        if let Some(c) = b.place(inland, half, 2.0) {
            let n = b.count(16, 22);
            woods(b, Aabb2::centered(c, half), n);
        }
    }
    woods(b, inland, 24);
    for _ in 0..b.count(26, 34) {
        let r = b.rng.range(0.6, 1.6);
        if let Some(c) = b.place(inland, Vec2::new(r, r), 1.4) {
            let h = b.rng.range(0.7, 1.8);
            let finish = b.pick(&BOULDER);
            b.pillar(c, r, h, finish);
        }
    }
    for _ in 0..b.count(50, 64) {
        let r = b.rng.range(0.6, 1.0);
        if let Some(c) = b.place(inland, Vec2::new(r, r), 0.9) {
            let h = b.rng.range(0.8, 1.2);
            let finish = b.pick(&BUSH);
            b.pillar(c, r, h, finish);
        }
    }
}

/// The sea all round, wadeable, with coves biting into a sandy beach,
/// open ocean drawn beyond the edge, a pier, and rocks on the sand. Then
/// nothing more is built on the shore.
fn shore(b: &mut Builder) {
    let area = b.bounds;
    let far = super::MAX_REACH / 2.0;
    for (lo, hi) in [
        (Vec2::new(-far, -far), Vec2::new(far, -HALF)),
        (Vec2::new(-far, HALF), Vec2::new(far, far)),
        (Vec2::new(-far, -HALF), Vec2::new(-HALF, HALF)),
        (Vec2::new(HALF, -HALF), Vec2::new(far, HALF)),
    ] {
        let c = (lo + hi) * 0.5;
        b.deco(
            Shape::Box,
            Vec3::new(c.x, 0.02, c.y),
            Vec3::new(hi.x - lo.x, 0.04, hi.y - lo.y),
            OCEAN,
        );
    }
    let sand = SEA + BEACH;
    for side in 0..4 {
        let band = edge_band(area, side, sand);
        let c = band.center();
        b.deco(
            Shape::Box,
            Vec3::new(c.x, 0.004, c.y),
            Vec3::new(band.max.x - band.min.x, 0.008, band.max.y - band.min.y),
            SAND,
        );
        b.water.push(Footprint::Aabb(edge_band(area, side, SEA)));
        let mut along = -HALF + SEA;
        while along < HALF - SEA {
            let radius = b.rng.range(2.5, 5.5);
            let inward = SEA + b.rng.range(-2.0, 1.5);
            b.water.push(Footprint::Circle {
                center: on_edge(side, along, inward),
                radius,
            });
            along += COVE_STEP + b.rng.range(-1.5, 1.5);
        }
    }
    pier(b, area);
    for _ in 0..b.count(6, 9) {
        let side = b.rng.below(4);
        let along = b.rng.range(-HALF + sand, HALF - sand);
        let at = on_edge(side, along, SEA + BEACH - 2.0);
        let r = b.rng.range(0.8, 1.5);
        if b.fits(Aabb2::centered(at, Vec2::new(r, r)), 1.0) {
            let finish = b.pick(&BOULDER);
            let h = b.rng.range(0.6, 1.3);
            b.pillar(at, r, h, finish);
        }
    }
    for side in 0..4 {
        b.keep_out.push(edge_band(area, side, sand));
    }
}

/// The strip `depth` deep along `side` of `area`: south, north, west,
/// east.
fn edge_band(area: Aabb2, side: usize, depth: f32) -> Aabb2 {
    let (lo, hi) = (area.min, area.max);
    match side {
        0 => Aabb2 {
            min: lo,
            max: Vec2::new(hi.x, lo.y + depth),
        },
        1 => Aabb2 {
            min: Vec2::new(lo.x, hi.y - depth),
            max: hi,
        },
        2 => Aabb2 {
            min: lo,
            max: Vec2::new(lo.x + depth, hi.y),
        },
        _ => Aabb2 {
            min: Vec2::new(hi.x - depth, lo.y),
            max: hi,
        },
    }
}

/// The point `along` the shore of `side` and `inward` from the edge.
fn on_edge(side: usize, along: f32, inward: f32) -> Vec2 {
    match side {
        0 => Vec2::new(along, -HALF + inward),
        1 => Vec2::new(along, HALF - inward),
        2 => Vec2::new(-HALF + inward, along),
        _ => Vec2::new(HALF - inward, along),
    }
}

/// A plank pier from the beach out over the sea, a step up from the sand.
fn pier(b: &mut Builder, area: Aabb2) {
    let side = b.rng.below(4);
    let along = b.rng.range(-HALF * 0.5, HALF * 0.5);
    let (from, to) = (on_edge(side, along, SEA + 4.0), on_edge(side, along, 2.0));
    let half = Vec2::new(
        ((to.x - from.x).abs() / 2.0).max(1.0),
        ((to.y - from.y).abs() / 2.0).max(1.0),
    );
    let deck = Aabb2::centered((from + to) * 0.5, half);
    if area.contains(deck.min) && area.contains(deck.max) {
        b.block(deck, 0.4, TIMBER);
    }
}

/// Two dirt tracks crossing the island.
fn roads(b: &mut Builder, inland: Aabb2) {
    let span = inland.max - inland.min;
    let z = b.rng.range(-20.0, 20.0);
    let x = b.rng.range(-20.0, 20.0);
    b.deco(
        Shape::Box,
        Vec3::new(0.0, 0.006, z),
        Vec3::new(span.x, 0.01, 3.0),
        DIRT,
    );
    b.deco(
        Shape::Box,
        Vec3::new(x, 0.007, 0.0),
        Vec3::new(3.0, 0.01, span.y),
        DIRT,
    );
}

/// A timber lookout near the middle: a deck on four legs under a roof,
/// with a pad either side to reach it.
fn lookout(b: &mut Builder, region: Aabb2) {
    let half = 1.8;
    let reach = half + 1.1 + super::PAD_RADIUS;
    let Some(c) = b.place(region, Vec2::new(reach, reach), 1.5) else {
        return;
    };
    for (dx, dz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let at = c + Vec2::new(dx, dz) * (half - 0.15);
        b.block(
            Aabb2::centered(at, Vec2::new(0.15, 0.15)),
            LOOKOUT - 0.2,
            TIMBER,
        );
    }
    let deck = Aabb2::centered(c, Vec2::new(half, half));
    b.platform(Shape::Box, deck, LOOKOUT - 0.2, LOOKOUT, TIMBER);
    for (dx, dz, sx, sz) in [
        (0.0, 1.0, 2.0, 0.1),
        (0.0, -1.0, 2.0, 0.1),
        (1.0, 0.0, 0.1, 2.0),
        (-1.0, 0.0, 0.1, 2.0),
    ] {
        b.deco(
            Shape::Box,
            Vec3::new(
                c.x + dx * (half - 0.05),
                LOOKOUT + 0.5,
                c.y + dz * (half - 0.05),
            ),
            Vec3::new(sx * half, 0.08, sz * half),
            TIMBER,
        );
    }
    for (dx, dz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        b.deco(
            Shape::Box,
            Vec3::new(
                c.x + dx * (half - 0.1),
                LOOKOUT + 1.0,
                c.y + dz * (half - 0.1),
            ),
            Vec3::new(0.12, 2.0, 0.12),
            TIMBER,
        );
    }
    let roof = b.pick(&ROOFS);
    b.deco(
        Shape::Box,
        Vec3::new(c.x, LOOKOUT + 2.5, c.y),
        Vec3::new(2.0 * half + 0.6, 1.0, 2.0 * half + 0.6),
        roof,
    );
    for dx in [-1.0, 1.0] {
        let at = c + Vec2::new(dx * (half + 1.1), 0.0);
        b.pad(at, 0.0, LOOKOUT + PAD_CLEARANCE);
    }
}

/// A hollow house `half` in extent at `c`: four walls with a door gap in
/// one, a ceiling to stand on, and a pitched roof drawn above. Things
/// built later keep out of it and its doorway.
fn house(b: &mut Builder, c: Vec2, half: Vec2, walls: Paint, door: f32) {
    let (lo, hi) = (c - half, c + half);
    let side = b.rng.below(4);
    let room = |b: &mut Builder, min: Vec2, max: Vec2| {
        b.block(Aabb2 { min, max }, STOREY, walls);
    };
    let gap = |b: &mut Builder, from: f32, to: f32| -> (f32, f32) {
        let slack = ((to - from) / 2.0 - door / 2.0 - 0.6).max(0.0);
        let mid = (from + to) / 2.0 + b.rng.range(-slack, slack.max(1e-3));
        (mid - door / 2.0, mid + door / 2.0)
    };
    // South and north walls run the full width; east and west fit between.
    for (k, z0, z1) in [(0, lo.y, lo.y + WALL), (1, hi.y - WALL, hi.y)] {
        if side == k {
            let (a, d) = gap(b, lo.x, hi.x);
            room(b, Vec2::new(lo.x, z0), Vec2::new(a, z1));
            room(b, Vec2::new(d, z0), Vec2::new(hi.x, z1));
            let out = if k == 0 { -1.0 } else { 1.0 };
            let step = Vec2::new((a + d) / 2.0, if k == 0 { lo.y } else { hi.y });
            b.keep_out.push(Aabb2::centered(
                step + Vec2::new(0.0, out * 1.2),
                Vec2::new(door / 2.0 + 0.4, 1.2),
            ));
        } else {
            room(b, Vec2::new(lo.x, z0), Vec2::new(hi.x, z1));
        }
    }
    for (k, x0, x1) in [(2, lo.x, lo.x + WALL), (3, hi.x - WALL, hi.x)] {
        let (z0, z1) = (lo.y + WALL, hi.y - WALL);
        if side == k {
            let (a, d) = gap(b, z0, z1);
            room(b, Vec2::new(x0, z0), Vec2::new(x1, a));
            room(b, Vec2::new(x0, d), Vec2::new(x1, z1));
            let out = if k == 2 { -1.0 } else { 1.0 };
            let step = Vec2::new(if k == 2 { lo.x } else { hi.x }, (a + d) / 2.0);
            b.keep_out.push(Aabb2::centered(
                step + Vec2::new(out * 1.2, 0.0),
                Vec2::new(1.2, door / 2.0 + 0.4),
            ));
        } else {
            room(b, Vec2::new(x0, z0), Vec2::new(x1, z1));
        }
    }
    let ceiling = Aabb2 { min: lo, max: hi };
    b.platform(Shape::Box, ceiling, STOREY, STOREY + 0.2, CEILING);
    let roof = b.pick(&ROOFS);
    let rise = (half.x.min(half.y) * 0.55).clamp(1.0, 2.2);
    b.deco(
        Shape::Box,
        Vec3::new(c.x, STOREY + 0.2 + rise / 2.0, c.y),
        Vec3::new(2.0 * half.x + 0.5, rise, 2.0 * half.y + 0.5),
        roof,
    );
    b.keep_out.push(ceiling.grow(0.6));
}

/// A cluster of houses round a well, each with a table or crates inside.
fn village(b: &mut Builder, inland: Aabb2) {
    let half = Vec2::new(13.0, 13.0);
    let Some(c) = b.place(inland, half, 2.0) else {
        return;
    };
    let square = Aabb2::centered(c, half);
    b.pillar(c, 0.8, 0.9, WELL);
    b.keep_out.push(Aabb2::centered(c, Vec2::new(2.5, 2.5)));
    for _ in 0..b.count(4, 6) {
        let size = b.pick(&[
            Vec2::new(3.0, 2.5),
            Vec2::new(3.5, 2.5),
            Vec2::new(2.5, 3.5),
            Vec2::new(2.5, 2.5),
        ]);
        let Some(at) = b.place(square, size, 2.2) else {
            continue;
        };
        if b.rng.chance(0.6) {
            let s = Vec2::new(0.6, 0.45);
            b.block(Aabb2::centered(at, s), 0.75, TABLE);
        } else {
            let s = Vec2::new(0.45, 0.45);
            let corner = at - size + Vec2::new(WALL + 0.6, WALL + 0.6);
            b.block(Aabb2::centered(corner, s), 0.9, CRATE);
        }
        let walls = b.pick(&WALLS);
        house(b, at, size, walls, DOOR);
    }
    b.keep_out.push(square);
}

/// A farm: a field of crop rows with round bales on it, a barn with a
/// wide door, a silo a pad reaches, and crates by the barn.
fn farm(b: &mut Builder, inland: Aabb2) {
    let half = Vec2::new(16.0, 12.0);
    let Some(c) = b.place(inland, half, 2.0) else {
        return;
    };
    let flip = if b.rng.chance(0.5) { 1.0 } else { -1.0 };
    let field = Aabb2::centered(c + Vec2::new(-5.0 * flip, 0.0), Vec2::new(10.0, 11.0));
    for _ in 0..b.count(4, 7) {
        let r = b.rng.range(0.8, 1.0);
        if let Some(at) = b.place(field, Vec2::new(r, r), 1.6) {
            b.pillar(at, r, 1.6, HAY);
        }
    }
    let rows = 10;
    let crop = b.pick(&CROPS);
    let span = field.max - field.min;
    let pitch = span.x / rows as f32;
    b.deco(
        Shape::Box,
        Vec3::new(field.center().x, 0.01, field.center().y),
        Vec3::new(span.x, 0.02, span.y),
        SOIL,
    );
    for k in 0..rows {
        let x = field.min.x + (k as f32 + 0.5) * pitch;
        b.deco(
            Shape::Box,
            Vec3::new(x, 0.2, field.center().y),
            Vec3::new(pitch * 0.55, 0.4, span.y - 0.6),
            crop,
        );
    }
    b.keep_out.push(field);
    let barn = c + Vec2::new(10.0 * flip, 4.0);
    let barn_half = Vec2::new(4.5, 3.5);
    if b.fits(Aabb2::centered(barn, barn_half), 0.5) {
        house(b, barn, barn_half, BARN, 3.0);
    }
    let silo = c + Vec2::new(10.0 * flip, -6.5);
    let first = b.solids.len();
    if b.fits(Aabb2::centered(silo, Vec2::new(1.5, 1.5)), 0.5) {
        b.pillar(silo, 1.5, 6.5, SILO);
        b.deco(
            Shape::Cylinder,
            Vec3::new(silo.x, 6.7, silo.y),
            Vec3::new(3.2, 0.4, 3.2),
            SILO,
        );
    }
    b.pads_by(1, first..b.solids.len());
    let yard = Aabb2::centered(c + Vec2::new(10.0 * flip, -1.5), Vec2::new(5.0, 2.0));
    for _ in 0..b.count(2, 4) {
        if let Some(at) = b.place(yard, Vec2::new(0.5, 0.5), 0.3) {
            b.block(Aabb2::centered(at, Vec2::new(0.5, 0.5)), 1.0, CRATE);
        }
    }
    b.keep_out.push(Aabb2::centered(c, half));
}

/// `n` trees in `region`, oaks and pines mixed.
pub(super) fn woods(b: &mut Builder, region: Aabb2, n: usize) {
    for _ in 0..n {
        if b.rng.chance(0.5) {
            let canopy = b.rng.range(1.6, 2.4);
            if let Some(c) = b.place(region, Vec2::new(canopy, canopy), 0.6) {
                b.pillar(c, 0.35, 2.3, TRUNK);
                let leaves = b.pick(&OAK);
                let crown = Aabb2::centered(c, Vec2::new(canopy, canopy));
                b.platform(Shape::Cylinder, crown, 2.3, 4.2, leaves);
            }
        } else {
            let w = b.rng.range(1.0, 1.4);
            if let Some(c) = b.place(region, Vec2::new(w, w), 0.5) {
                let top = b.rng.range(5.5, 7.5);
                b.pillar(c, 0.25, 1.5, TRUNK);
                let leaves = b.pick(&PINE);
                b.platform(
                    Shape::Cylinder,
                    Aabb2::centered(c, Vec2::new(w, w)),
                    1.5,
                    top,
                    leaves,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SceneKind;
    use crate::world::{World, spawns_for};

    #[test]
    fn an_island_is_ringed_by_sea_with_villages_and_a_lookout_inland() {
        for seed in 0..8 {
            let w = World::generate(SceneKind::Royale, seed);
            assert_eq!(w.bounds, Aabb2::centered(Vec2::ZERO, Vec2::new(HALF, HALF)));
            assert_eq!(w.spawns.len(), spawns_for(SceneKind::Royale));
            for p in [
                Vec2::new(-HALF + 1.0, 0.0),
                Vec2::new(HALF - 1.0, 5.0),
                Vec2::new(0.0, -HALF + 1.0),
                Vec2::new(-7.0, HALF - 1.0),
            ] {
                assert!(w.in_water(p, 0.0), "seed {seed}: sea at {p:?}");
            }
            assert!(!w.in_water(Vec2::ZERO, 0.0), "seed {seed}: dry inland");
            let houses = w
                .solids
                .iter()
                .filter(|s| s.base == STOREY && s.height > STOREY)
                .count();
            assert!(houses >= 12, "seed {seed}: {houses} houses");
            let lookout = w.solids.iter().filter(|s| s.height == LOOKOUT).count();
            assert_eq!(lookout, 1, "seed {seed}: a lookout");
            let size = crate::wire::encode(&w).len();
            assert!(size < 64 * 1024, "seed {seed}: {size} bytes");
        }
    }
}
