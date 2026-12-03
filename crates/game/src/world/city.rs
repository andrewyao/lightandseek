//! Building blocks on a street grid as wide as the city holds, 3 by 3 on
//! a 40 m square, with cars, dumpsters, and bus stops in the streets.

use super::{Aabb2, Builder, Material, Paint, Shape, Vec2, Vec3, paint};

const WALL: [Paint; 4] = [
    paint([176, 168, 156], Material::Concrete),
    paint([150, 140, 132], Material::Brick),
    paint([196, 176, 150], Material::Plaster),
    paint([128, 132, 140], Material::Concrete),
];
const CAR: [Paint; 4] = [
    paint([200, 60, 50], Material::Metal),
    paint([50, 90, 170], Material::Metal),
    paint([230, 200, 70], Material::Metal),
    paint([90, 90, 96], Material::Metal),
];
const DUMPSTER: Paint = paint([40, 100, 60], Material::Metal);
const SHELTER: Paint = paint([120, 150, 170], Material::Metal);
const FENCE: Paint = paint([120, 120, 124], Material::Concrete);

/// Blocks repeat this far apart, leaving streets between.
const BLOCK_PITCH: f32 = 13.0;
const BLOCK_HALF: f32 = 4.5;
/// The street along the city's edge, outside the outermost blocks.
const EDGE_STREET: f32 = 2.5;

pub(super) fn build(b: &mut Builder) {
    b.perimeter(3.0, FENCE);
    let area = b.bounds;
    let (xs, ys) = (
        block_centers(area.min.x, area.max.x),
        block_centers(area.min.y, area.max.y),
    );
    for &bx in &xs {
        for &by in &ys {
            let lot = Aabb2::centered(Vec2::new(bx, by), Vec2::new(BLOCK_HALF, BLOCK_HALF));
            building_lot(b, lot);
        }
    }
    let pads = b.dense(4, 4);
    b.pads_by(pads, b.structure..b.solids.len());
    for _ in 0..b.dense(6, 10) {
        let half = b.oriented(1.9, 0.9);
        if let Some(c) = b.place(area, half, 1.0) {
            let finish = b.pick(&CAR);
            b.block(Aabb2::centered(c, half), 0.8, finish);
            let cabin = Vec2::new(half.x * 0.8, half.y * 0.8);
            b.deco(
                Shape::Box,
                Vec3::new(c.x, 1.0, c.y),
                Vec3::new(cabin.x * 1.4, 0.4, cabin.y * 1.4),
                finish,
            );
        }
    }
    for _ in 0..b.dense(3, 5) {
        let half = b.oriented(1.4, 0.9);
        if let Some(c) = b.place(area, half, 1.0) {
            b.block(Aabb2::centered(c, half), 1.0, DUMPSTER);
        }
    }
    for _ in 0..b.dense(2, 2) {
        let half = b.oriented(2.4, 0.2);
        if let Some(c) = b.place(area, half, 1.2) {
            b.block(Aabb2::centered(c, half), 1.8, SHELTER);
            b.deco(
                Shape::Box,
                Vec3::new(c.x, 1.9, c.y),
                Vec3::new(half.x * 2.0 + 0.6, 0.1, half.y * 2.0 + 0.6),
                SHELTER,
            );
        }
    }
}

/// Centres of as many blocks as fit between `lo` and `hi`, `BLOCK_PITCH`
/// apart and centred, each clear of the edge by `EDGE_STREET`.
fn block_centers(lo: f32, hi: f32) -> Vec<f32> {
    let room = hi - lo - 2.0 * (BLOCK_HALF + EDGE_STREET);
    let n = (room / BLOCK_PITCH).floor().max(0.0) as usize + 1;
    let middle = (lo + hi) / 2.0;
    (0..n)
        .map(|i| middle + (i as f32 - (n - 1) as f32 / 2.0) * BLOCK_PITCH)
        .collect()
}

/// One building, two with an alley between, or an open plaza.
fn building_lot(b: &mut Builder, lot: Aabb2) {
    if b.rng.chance(0.2) {
        return;
    }
    let inset = b.rng.range(0.0, 1.0);
    let lot = lot.grow(-inset);
    let mut parts = vec![lot];
    if b.rng.chance(0.5) {
        let alley = 0.9;
        let c = lot.center();
        parts = if b.rng.chance(0.5) {
            vec![
                Aabb2 {
                    min: lot.min,
                    max: Vec2::new(c.x - alley, lot.max.y),
                },
                Aabb2 {
                    min: Vec2::new(c.x + alley, lot.min.y),
                    max: lot.max,
                },
            ]
        } else {
            vec![
                Aabb2 {
                    min: lot.min,
                    max: Vec2::new(lot.max.x, c.y - alley),
                },
                Aabb2 {
                    min: Vec2::new(lot.min.x, c.y + alley),
                    max: lot.max,
                },
            ]
        };
    }
    for part in parts {
        let h = b.rng.range(4.0, 10.0);
        let finish = b.pick(&WALL);
        b.block(part, h, finish);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_fill_the_city_three_to_forty_metres() {
        assert_eq!(block_centers(-20.0, 20.0), vec![-13.0, 0.0, 13.0]);
        let wide = block_centers(-60.0, 60.0);
        assert_eq!(wide.len(), 9);
        assert_eq!((wide[0], wide[8]), (-52.0, 52.0));
        assert!(wide[0] - BLOCK_HALF >= -60.0 + EDGE_STREET);
    }
}
