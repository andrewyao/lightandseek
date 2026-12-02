//! A walled deathmatch arena on three levels: a ring of walkways along the
//! walls over shadowed alcoves, corner bastions with sniper nests above
//! them, stairs and jump pads up, and a sunken atrium in the middle around
//! a spire whose top only pads reach. Columns, slabs, and crates break
//! every line of sight across the floor.

use super::{Aabb2, Builder, Material, PAD_CLEARANCE, Paint, Shape, Vec2, Vec3, paint};
use crate::physics::JUMP_APEX;

/// One jump up: a stair step, or from a bastion to its nest.
const RISE: f32 = JUMP_APEX * 0.85;
/// The walkways' and bastions' floor, three steps up.
const DECK: f32 = 3.0 * RISE;
const SLAB: f32 = 0.2;
/// How far a walkway reaches in from the wall, and a bastion's side.
const WALK_WIDE: f32 = 3.0;
const BASTION: f32 = 6.0;
const NEST: f32 = 3.2;
/// The atrium's parapet stands this far from the middle.
const ATRIUM: f32 = 7.5;
const SPIRE_TOP: f32 = 5.4;
const SPIRE_DISC: f32 = 2.6;
/// A stair step's depth and width.
const STEP_DEEP: f32 = 1.2;
const STEP_WIDE: f32 = 2.4;

const WALL: Paint = paint([92, 90, 98], Material::Concrete);
const BLOCKWORK: Paint = paint([122, 118, 122], Material::Concrete);
const STEEL: Paint = paint([96, 104, 116], Material::Metal);
const TRIM: Paint = paint([196, 92, 40], Material::Metal);
const COLUMN: Paint = paint([150, 146, 140], Material::Concrete);
const GRATE: Paint = paint([60, 64, 72], Material::Metal);
const CRATES: [Paint; 2] = [
    paint([120, 128, 92], Material::Metal),
    paint([140, 104, 70], Material::Metal),
];

pub(super) fn build(b: &mut Builder) {
    b.perimeter(4.5, WALL);
    let half = b.bounds.max.x;
    for corner in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        bastion(b, half, corner);
    }
    let mut sides = [0, 1, 2, 3];
    for i in (1..sides.len()).rev() {
        sides.swap(i, b.rng.below(i + 1));
    }
    for (k, side) in sides.into_iter().enumerate() {
        walkway(b, half, side);
        // Two sides climb by stairs, two by pads.
        let along = b.rng.range(-6.0, 6.0);
        if k < 2 {
            stairs(b, half, side, along);
        } else {
            let at = local(half, side, along, WALK_WIDE + PAD_GAP_OUT);
            b.pad(at, 0.0, DECK + PAD_CLEARANCE);
        }
    }
    atrium(b);
    let area = b.bounds;
    // The atrium and the alcoves under the walkways stay open floor.
    b.keep_out.push(Aabb2::centered(
        Vec2::ZERO,
        Vec2::new(ATRIUM + 1.6, ATRIUM + 1.6),
    ));
    for _ in 0..b.count(6, 8) {
        if let Some(c) = b.place(area, Vec2::new(0.55, 0.55), 2.2) {
            b.pillar(c, 0.55, 4.2, COLUMN);
        }
    }
    for _ in 0..b.count(3, 4) {
        let half = b.oriented(4.0, 0.6);
        if let Some(c) = b.place(area, half, 1.6) {
            b.block(Aabb2::centered(c, half), 2.2, BLOCKWORK);
        }
    }
    for _ in 0..b.count(6, 9) {
        let s = b.rng.range(0.6, 0.85);
        if let Some(c) = b.place(area, Vec2::new(s, s), 1.3) {
            let h = b.rng.range(0.9, 1.3);
            let finish = b.pick(&CRATES);
            b.block(Aabb2::centered(c, Vec2::new(s, s)), h, finish);
        }
    }
}

/// A pad's centre lies this far out from the edge of what it serves.
const PAD_GAP_OUT: f32 = 1.1;

/// The point `along` the wall of `side` and `inward` from it. Sides run
/// north, east, south, west.
fn local(half: f32, side: usize, along: f32, inward: f32) -> Vec2 {
    match side {
        0 => Vec2::new(along, half - inward),
        1 => Vec2::new(half - inward, along),
        2 => Vec2::new(along, -half + inward),
        _ => Vec2::new(-half + inward, along),
    }
}

/// The box spanning `along` and `inward` ranges on `side`.
fn span(half: f32, side: usize, along: (f32, f32), inward: (f32, f32)) -> Aabb2 {
    let a = local(half, side, along.0, inward.0);
    let b = local(half, side, along.1, inward.1);
    Aabb2 {
        min: Vec2::new(a.x.min(b.x), a.y.min(b.y)),
        max: Vec2::new(a.x.max(b.x), a.y.max(b.y)),
    }
}

/// A solid corner block at walkway height joining two walkways, with a
/// nest a jump higher in its very corner and a lip of trim along its edge.
fn bastion(b: &mut Builder, half: f32, (sx, sz): (f32, f32)) {
    let corner = Vec2::new(sx * half, sz * half);
    let inner = Vec2::new(sx * (half - BASTION), sz * (half - BASTION));
    let bound = |p: Vec2, q: Vec2| Aabb2 {
        min: Vec2::new(p.x.min(q.x), p.y.min(q.y)),
        max: Vec2::new(p.x.max(q.x), p.y.max(q.y)),
    };
    b.block(bound(corner, inner), DECK, BLOCKWORK);
    let nest = Vec2::new(sx * (half - NEST), sz * (half - NEST));
    b.block(bound(corner, nest), DECK + RISE, STEEL);
    b.deco(
        Shape::Box,
        Vec3::new(inner.x + sx * 0.05, DECK + 0.05, (corner.y + inner.y) / 2.0),
        Vec3::new(0.1, 0.1, BASTION),
        TRIM,
    );
    b.deco(
        Shape::Box,
        Vec3::new((corner.x + inner.x) / 2.0, DECK + 0.05, inner.y + sz * 0.05),
        Vec3::new(BASTION, 0.1, 0.1),
        TRIM,
    );
}

/// A walkway along the wall of `side` between two bastions: a steel deck
/// on a row of columns, with open alcoves under it.
fn walkway(b: &mut Builder, half: f32, side: usize) {
    let reach = half - BASTION;
    let deck = span(half, side, (-reach, reach), (0.0, WALK_WIDE));
    b.platform(Shape::Box, deck, DECK - SLAB, DECK, STEEL);
    let trim = span(half, side, (-reach, reach), (WALK_WIDE - 0.1, WALK_WIDE));
    let c = trim.center();
    b.deco(
        Shape::Box,
        Vec3::new(c.x, DECK + 0.05, c.y),
        Vec3::new(trim.max.x - trim.min.x, 0.1, trim.max.y - trim.min.y),
        TRIM,
    );
    let n = 5;
    for i in 0..=n {
        let along = -reach + 2.0 * reach * i as f32 / n as f32;
        let at = local(half, side, along, WALK_WIDE - 0.35);
        b.pillar(at, 0.25, DECK - SLAB, COLUMN);
    }
}

/// Two steps up from the floor to the walkway on `side`, centred `along`
/// it: one jump each, and one more onto the deck.
fn stairs(b: &mut Builder, half: f32, side: usize, along: f32) {
    let w = STEP_WIDE / 2.0;
    for k in 0..2 {
        let near = WALK_WIDE + STEP_DEEP * k as f32;
        let step = span(half, side, (along - w, along + w), (near, near + STEP_DEEP));
        b.block(step, RISE * (2 - k) as f32, BLOCKWORK);
    }
    let foot = span(
        half,
        side,
        (along - w, along + w),
        (
            WALK_WIDE + 2.0 * STEP_DEEP,
            WALK_WIDE + 2.0 * STEP_DEEP + 1.2,
        ),
    );
    b.keep_out.push(foot);
}

/// The atrium: a grated floor ringed by four low parapets with open
/// corners, around a spire whose disc four pads reach.
fn atrium(b: &mut Builder) {
    b.deco(
        Shape::Cylinder,
        Vec3::new(0.0, 0.01, 0.0),
        Vec3::new(2.0 * ATRIUM, 0.02, 2.0 * ATRIUM),
        GRATE,
    );
    let run = 2.6;
    for (dx, dz) in [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)] {
        let c = Vec2::new(dx, dz) * ATRIUM;
        let half = if dx == 0.0 {
            Vec2::new(run, 0.3)
        } else {
            Vec2::new(0.3, run)
        };
        b.block(Aabb2::centered(c, half), 1.0, STEEL);
    }
    b.pillar(Vec2::ZERO, 0.9, SPIRE_TOP - SLAB, COLUMN);
    b.platform(
        Shape::Cylinder,
        Aabb2::centered(Vec2::ZERO, Vec2::new(SPIRE_DISC, SPIRE_DISC)),
        SPIRE_TOP - SLAB,
        SPIRE_TOP,
        STEEL,
    );
    let out = SPIRE_DISC + PAD_GAP_OUT;
    for (dx, dz) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
        let at = Vec2::new(dx, dz) * (out / std::f32::consts::SQRT_2);
        b.pad(at, 0.0, SPIRE_TOP + PAD_CLEARANCE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SceneKind;
    use crate::world::World;

    #[test]
    fn an_arena_has_walkways_bastions_and_a_spire_pads_reach() {
        for seed in 0..20 {
            let w = World::generate(SceneKind::Arena, seed);
            let decks = w
                .solids
                .iter()
                .filter(|s| s.base > 2.0 && (s.height - DECK).abs() < 1e-3)
                .count();
            assert_eq!(decks, 4, "seed {seed}: a walkway on every side");
            let spire = w.solids.iter().filter(|s| s.height == SPIRE_TOP).count();
            assert_eq!(spire, 1, "seed {seed}");
            let to_spire = w
                .pads
                .iter()
                .filter(|d| d.center.length() < SPIRE_DISC + 2.0)
                .count();
            assert_eq!(to_spire, 4, "seed {seed}: pads ring the spire");
            assert_eq!(w.pads.len(), 6, "seed {seed}: two more up to walkways");
        }
    }
}
