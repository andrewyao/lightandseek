//! Trees with canopies you can climb into from a launch pad, bushes,
//! hedges, benches, and ponds to drink from, as many of each as the
//! park's size holds.

use super::{Aabb2, Builder, Material, Paint, Shape, Vec2, paint};

const TRUNK: Paint = paint([110, 78, 52], Material::Wood);
const LEAVES: [Paint; 3] = [
    paint([58, 128, 60], Material::Foliage),
    paint([74, 142, 58], Material::Foliage),
    paint([46, 110, 70], Material::Foliage),
];
const BUSH: [Paint; 2] = [
    paint([64, 120, 48], Material::Foliage),
    paint([88, 140, 64], Material::Foliage),
];
const HEDGE: Paint = paint([52, 104, 52], Material::Foliage);
const BENCH: Paint = paint([150, 104, 64], Material::Wood);

pub(super) fn build(b: &mut Builder) {
    b.perimeter(1.4, HEDGE);
    let area = b.bounds;
    for _ in 0..b.dense(1, 1) {
        let r = b.rng.range(2.5, 4.0);
        let Some(pond) = b.place(area, Vec2::new(r, r), 3.0) else {
            continue;
        };
        b.water.push(super::Footprint::Circle {
            center: pond,
            radius: r,
        });
        b.keep_out
            .push(Aabb2::centered(pond, Vec2::new(r, r)).grow(1.0));
    }

    for _ in 0..b.dense(4, 6) {
        let long = b.rng.range(4.0, 8.0);
        let half = b.oriented(long, 0.6);
        if let Some(c) = b.place(area, half, 1.4) {
            b.block(Aabb2::centered(c, half), 1.4, HEDGE);
        }
    }
    let trees = b.solids.len();
    for _ in 0..b.dense(12, 16) {
        let canopy = b.rng.range(1.2, 1.8);
        if let Some(c) = b.place(area, Vec2::new(0.3, 0.3), 1.4) {
            b.pillar(c, 0.3, 1.8, TRUNK);
            let leaves = b.pick(&LEAVES);
            let crown = Aabb2::centered(c, Vec2::new(canopy, canopy));
            b.platform(Shape::Cylinder, crown, 1.8, 3.4, leaves);
        }
    }
    let pads = b.dense(4, 4);
    b.pads_by(pads, trees..b.solids.len());
    for _ in 0..b.dense(12, 18) {
        let r = b.rng.range(0.6, 1.0);
        if let Some(c) = b.place(area, Vec2::new(r, r), 1.2) {
            let h = b.rng.range(0.9, 1.2);
            let finish = b.pick(&BUSH);
            b.pillar(c, r, h, finish);
        }
    }
    for _ in 0..b.dense(4, 6) {
        let half = b.oriented(1.6, 0.5);
        if let Some(c) = b.place(area, half, 1.2) {
            b.block(Aabb2::centered(c, half), 0.45, BENCH);
        }
    }
}
