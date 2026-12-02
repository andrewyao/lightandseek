//! A battlefield between two fortified camps, one at each end of a long
//! field. Each camp has a sandbag line facing the enemy, concrete bunkers,
//! watchtowers that pads reach, ammunition crates, and its flag. Between
//! them lies no-man's-land: zigzag trenches dug behind earth berms, shell
//! craters, wrecked tanks, steel hedgehogs, concrete barriers, a ruined
//! farmhouse, and blasted trees. Spawns lie in the camps, so a war's two
//! sides start in their own.

use super::{Aabb2, Builder, Material, PAD_CLEARANCE, Paint, Shape, Vec2, Vec3, paint};

/// Half the field's length and width.
pub(super) const HALF: Vec2 = Vec2::new(60.0, 28.0);
/// A camp reaches this far in from its end of the field.
pub(super) const CAMP: f32 = 18.0;
/// The sandbag line stands just in front of the camp.
const FRONT: f32 = CAMP + 2.0;
const SANDBAG_HIGH: f32 = 1.0;
const BUNKER_HIGH: f32 = 2.0;
const TOWER_DECK: f32 = 4.5;
const BERM_HIGH: f32 = 0.9;

const EARTH: Paint = paint([110, 96, 72], Material::Stone);
const SANDBAG: Paint = paint([176, 156, 112], Material::Fabric);
const CONCRETE: Paint = paint([148, 146, 138], Material::Concrete);
const SLAB: Paint = paint([122, 120, 114], Material::Concrete);
const GRAVEL: Paint = paint([128, 120, 100], Material::Concrete);
const MUD: Paint = paint([84, 68, 50], Material::Plain);
const SCORCH: Paint = paint([62, 56, 48], Material::Plain);
const CLOD: Paint = paint([104, 86, 62], Material::Stone);
const TIMBER: Paint = paint([108, 84, 60], Material::Wood);
const CRATE: Paint = paint([96, 104, 64], Material::Wood);
const HULL: [Paint; 2] = [
    paint([86, 92, 66], Material::Metal),
    paint([92, 84, 70], Material::Metal),
];
const STEEL: Paint = paint([70, 70, 74], Material::Metal);
const BRICK: Paint = paint([150, 104, 84], Material::Brick);
const DEAD_TREE: Paint = paint([84, 72, 60], Material::Wood);
const POLE: Paint = paint([200, 200, 206], Material::Metal);
/// West's colours, then east's.
const FLAGS: [Paint; 2] = [
    paint([196, 52, 44], Material::Fabric),
    paint([52, 92, 188], Material::Fabric),
];

pub(super) fn build(b: &mut Builder) {
    b.bounds = Aabb2::centered(Vec2::ZERO, HALF);
    b.perimeter(2.5, EARTH);
    for side in [-1.0, 1.0] {
        let camp = camp_area(side);
        b.camps.push(camp);
        fortify(b, side);
    }
    let field = Aabb2::centered(Vec2::ZERO, Vec2::new(HALF.x - FRONT - 1.5, HALF.y));
    for side in [-1.0, 1.0] {
        let x = side * b.rng.range(26.0, 32.0);
        trench(b, x);
    }
    farmhouse(b, field);
    for _ in 0..b.count(3, 4) {
        let half = b.oriented(4.6, 2.4);
        if let Some(c) = b.place(field, half, 1.5) {
            let finish = b.pick(&HULL);
            b.block(Aabb2::centered(c, half), 1.3, finish);
        }
    }
    for _ in 0..b.count(8, 12) {
        crater(b, field);
    }
    for _ in 0..b.count(8, 11) {
        let half = Vec2::new(0.6, 0.6);
        if let Some(c) = b.place(field, half, 1.2) {
            b.block(Aabb2::centered(c, half), 0.9, STEEL);
        }
    }
    for _ in 0..b.count(5, 7) {
        let half = b.oriented(3.0, 0.6);
        if let Some(c) = b.place(field, half, 1.2) {
            b.block(Aabb2::centered(c, half), 0.9, CONCRETE);
        }
    }
    for _ in 0..b.count(8, 12) {
        if let Some(c) = b.place(field, Vec2::new(0.35, 0.35), 1.2) {
            let tall = b.rng.range(2.4, 3.8);
            b.pillar(c, 0.3, tall, DEAD_TREE);
        }
    }
}

/// The camp at the west end (`side` -1) or the east (+1).
pub(super) fn camp_area(side: f32) -> Aabb2 {
    let (near, far) = (side * HALF.x, side * (HALF.x - CAMP));
    Aabb2 {
        min: Vec2::new(near.min(far), -HALF.y),
        max: Vec2::new(near.max(far), HALF.y),
    }
}

/// `x` measured from the field's end on `side`, `depth` toward the middle.
fn inward(side: f32, depth: f32) -> f32 {
    side * (HALF.x - depth)
}

/// A camp: gravel underfoot, a sandbag line with gaps facing the enemy,
/// two bunkers, two watchtowers, crates, and a flag at the back.
fn fortify(b: &mut Builder, side: f32) {
    let camp = camp_area(side);
    let c = camp.center();
    b.deco(
        Shape::Box,
        Vec3::new(c.x, 0.006, c.y),
        Vec3::new(camp.max.x - camp.min.x, 0.01, camp.max.y - camp.min.y),
        GRAVEL,
    );
    let x = inward(side, FRONT);
    let mut z = -HALF.y + 2.0;
    while z < HALF.y - 2.0 {
        let long = b.rng.range(5.0, 8.0).min(HALF.y - 2.0 - z);
        if long > 1.5 {
            b.block(
                Aabb2 {
                    min: Vec2::new(x - 0.4, z),
                    max: Vec2::new(x + 0.4, z + long),
                },
                SANDBAG_HIGH,
                SANDBAG,
            );
        }
        z += long + b.rng.range(2.6, 3.6);
    }
    for dz in [-1.0, 1.0] {
        let at = Vec2::new(inward(side, CAMP - 4.0), dz * b.rng.range(8.0, 14.0));
        bunker(b, at, side);
    }
    for dz in [-1.0, 1.0] {
        let at = Vec2::new(inward(side, 5.0), dz * (HALF.y - 5.0));
        tower(b, at, side);
    }
    let rear = Aabb2::centered(
        Vec2::new(inward(side, 7.0), 0.0),
        Vec2::new(4.0, HALF.y - 10.0),
    );
    for _ in 0..b.count(4, 6) {
        let half = b.oriented(1.2, 0.8);
        if let Some(at) = b.place(rear, half, 1.0) {
            b.block(Aabb2::centered(at, half), 0.8, CRATE);
        }
    }
    let flag = Vec2::new(inward(side, 2.0), 0.0);
    b.pillar(flag, 0.08, 5.0, POLE);
    let cloth = FLAGS[usize::from(side > 0.0)];
    b.deco(
        Shape::Box,
        Vec3::new(flag.x, 4.4, flag.y + 0.8),
        Vec3::new(0.05, 1.0, 1.5),
        cloth,
    );
}

/// A concrete bunker: three walls and a slab roof, its open back to its
/// own camp, its long front wall to the enemy.
fn bunker(b: &mut Builder, c: Vec2, side: f32) {
    let half = Vec2::new(2.0, 3.0);
    let t = 0.4;
    let front = c.x - side * (half.x - t / 2.0);
    b.block(
        Aabb2::centered(Vec2::new(front, c.y), Vec2::new(t / 2.0, half.y)),
        BUNKER_HIGH,
        CONCRETE,
    );
    for dz in [-1.0, 1.0] {
        let at = Vec2::new(c.x, c.y + dz * (half.y - t / 2.0));
        b.block(
            Aabb2::centered(at, Vec2::new(half.x, t / 2.0)),
            BUNKER_HIGH,
            CONCRETE,
        );
    }
    let roof = Aabb2::centered(c, half + Vec2::new(0.2, 0.2));
    b.platform(Shape::Box, roof, BUNKER_HIGH, BUNKER_HIGH + 0.4, SLAB);
    b.keep_out.push(roof.grow(1.0));
}

/// A timber watchtower: a deck on four legs, a sandbag rim, a roof, and a
/// pad on the camp side.
fn tower(b: &mut Builder, c: Vec2, side: f32) {
    let half = 1.5;
    for (dx, dz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let at = c + Vec2::new(dx, dz) * (half - 0.15);
        b.block(
            Aabb2::centered(at, Vec2::new(0.15, 0.15)),
            TOWER_DECK - 0.2,
            TIMBER,
        );
    }
    let deck = Aabb2::centered(c, Vec2::new(half, half));
    b.platform(Shape::Box, deck, TOWER_DECK - 0.2, TOWER_DECK, TIMBER);
    for (dx, dz, sx, sz) in [
        (1.0, 0.0, 0.3, 2.0 * half),
        (-1.0, 0.0, 0.3, 2.0 * half),
        (0.0, 1.0, 2.0 * half, 0.3),
        (0.0, -1.0, 2.0 * half, 0.3),
    ] {
        b.deco(
            Shape::Box,
            Vec3::new(
                c.x + dx * (half - 0.15),
                TOWER_DECK + 0.35,
                c.y + dz * (half - 0.15),
            ),
            Vec3::new(sx, 0.7, sz),
            SANDBAG,
        );
    }
    b.deco(
        Shape::Box,
        Vec3::new(c.x, TOWER_DECK + 2.3, c.y),
        Vec3::new(2.0 * half + 0.4, 0.15, 2.0 * half + 0.4),
        TIMBER,
    );
    for (dx, dz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        b.deco(
            Shape::Box,
            Vec3::new(
                c.x + dx * (half - 0.1),
                TOWER_DECK + 1.1,
                c.y + dz * (half - 0.1),
            ),
            Vec3::new(0.1, 2.2, 0.1),
            TIMBER,
        );
    }
    let pad = c + Vec2::new(-side * (half + 1.1), 0.0);
    b.pad(pad, 0.0, TOWER_DECK + PAD_CLEARANCE);
    b.keep_out.push(deck.grow(1.0));
}

/// A trench zigzagging across the field at `x`: runs of muddy floor
/// between two earth berms, each run stepped aside from the last, with
/// gaps to cross between them.
fn trench(b: &mut Builder, x: f32) {
    let wide = 1.1;
    let mut z = -HALF.y + 1.0;
    let mut shift = 0.0;
    while z < HALF.y - 3.0 {
        let long = b.rng.range(6.0, 9.0).min(HALF.y - 1.0 - z);
        let mid = x + shift;
        let floor = Aabb2 {
            min: Vec2::new(mid - wide, z),
            max: Vec2::new(mid + wide, z + long),
        };
        let c = floor.center();
        b.deco(
            Shape::Box,
            Vec3::new(c.x, 0.008, c.y),
            Vec3::new(2.0 * wide, 0.01, long),
            MUD,
        );
        for dx in [-1.0, 1.0] {
            let berm = Aabb2 {
                min: Vec2::new(mid + dx * wide - 0.35, z),
                max: Vec2::new(mid + dx * wide + 0.35, z + long),
            };
            b.block(berm, BERM_HIGH, EARTH);
        }
        b.keep_out.push(floor.grow(0.6));
        z += long + b.rng.range(2.4, 3.2);
        shift = if shift == 0.0 {
            b.pick(&[-2.0, 2.0])
        } else {
            0.0
        };
    }
}

/// A shell crater: a scorched disc ringed by thrown clods, with gaps to
/// walk in through.
fn crater(b: &mut Builder, field: Aabb2) {
    let r = b.rng.range(2.0, 3.4);
    let Some(c) = b.place(field, Vec2::new(r + 0.6, r + 0.6), 0.8) else {
        return;
    };
    b.deco(
        Shape::Cylinder,
        Vec3::new(c.x, 0.01, c.y),
        Vec3::new(2.0 * r, 0.02, 2.0 * r),
        SCORCH,
    );
    let n = b.count(4, 6);
    let turn = b.rng.range(0.0, std::f32::consts::TAU);
    for k in 0..n {
        let a = turn + k as f32 / n as f32 * std::f32::consts::TAU;
        let at = c + Vec2::new(a.sin(), a.cos()) * r;
        let size = b.rng.range(0.4, 0.6);
        let high = b.rng.range(0.35, 0.6);
        b.pillar(at, size, high, CLOD);
    }
    b.keep_out
        .push(Aabb2::centered(c, Vec2::new(r + 0.6, r + 0.6)));
}

/// What is left of a farmhouse in the middle: two broken brick walls in
/// an L, one taller than the other.
fn farmhouse(b: &mut Builder, field: Aabb2) {
    let middle = Aabb2::centered(field.center(), Vec2::new(10.0, 10.0));
    let half = Vec2::new(4.0, 3.0);
    let Some(c) = b.place(middle, half, 1.0) else {
        return;
    };
    let sx = b.pick(&[-1.0, 1.0]);
    let sz = b.pick(&[-1.0, 1.0]);
    let t = 0.3;
    let x_wall = Aabb2::centered(
        Vec2::new(c.x, c.y + sz * (half.y - t / 2.0)),
        Vec2::new(half.x, t / 2.0),
    );
    b.block(x_wall, 2.6, BRICK);
    let z_wall = Aabb2::centered(
        Vec2::new(c.x + sx * (half.x - t / 2.0), c.y - sz * 0.6),
        Vec2::new(t / 2.0, half.y - 0.6),
    );
    b.block(z_wall, 1.6, BRICK);
    b.keep_out.push(Aabb2::centered(c, half).grow(0.5));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SceneKind;
    use crate::world::{World, spawns_for};

    #[test]
    fn a_warfront_spawns_half_in_each_camp_with_open_ground_between() {
        for seed in 0..30 {
            let w = World::generate(SceneKind::Warfront, seed);
            assert_eq!(w.bounds, Aabb2::centered(Vec2::ZERO, HALF));
            let n = spawns_for(SceneKind::Warfront);
            let [west, east] = [-1.0, 1.0].map(|side| {
                let camp = camp_area(side);
                w.spawns.iter().filter(|&&s| camp.contains(s)).count()
            });
            assert_eq!((west, east), (n / 2, n / 2), "seed {seed}");
            let towers = w.solids.iter().filter(|s| s.height == TOWER_DECK).count();
            assert_eq!(towers, 4, "seed {seed}: two towers a camp");
            assert_eq!(w.pads.len(), 4, "seed {seed}: a pad to each");
        }
    }
}
