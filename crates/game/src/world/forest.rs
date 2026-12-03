//! A dense wood in a mountain valley: tall conifers and broad oaks whose
//! crowns pads reach, boulders, fallen logs, ferns, rocky terraces stepped
//! a jump apart, and cliffs all round under distant peaks.

use super::{Aabb2, Builder, Material, Paint, Shape, Vec2, Vec3, paint};
use crate::physics::JUMP_APEX;

const CLIFF: Paint = paint([118, 112, 104], Material::Stone);
const TRUNK: Paint = paint([96, 70, 50], Material::Wood);
const PINE: [Paint; 2] = [
    paint([34, 82, 52], Material::Foliage),
    paint([42, 96, 58], Material::Foliage),
];
const OAK: [Paint; 2] = [
    paint([62, 118, 50], Material::Foliage),
    paint([78, 128, 48], Material::Foliage),
];
const FERN: [Paint; 2] = [
    paint([58, 112, 46], Material::Foliage),
    paint([76, 126, 56], Material::Foliage),
];
const BOULDER: [Paint; 2] = [
    paint([128, 124, 118], Material::Stone),
    paint([108, 106, 102], Material::Stone),
];
const LOG: Paint = paint([104, 80, 58], Material::Wood);
const LEDGE: Paint = paint([136, 128, 118], Material::Stone);
/// Peaks beyond the valley: drawn only, far outside the play area.
const PEAK: Paint = paint([112, 116, 124], Material::Stone);

pub(super) fn build(b: &mut Builder) {
    b.perimeter(4.0, CLIFF);
    let area = b.bounds;
    peaks(b, area);
    for _ in 0..b.dense(2, 3) {
        terrace(b, area);
    }
    for _ in 0..b.dense(5, 8) {
        let r = b.rng.range(0.7, 1.5);
        if let Some(c) = b.place(area, Vec2::new(r, r), 1.3) {
            let h = b.rng.range(0.7, 1.6);
            let finish = b.pick(&BOULDER);
            b.pillar(c, r, h, finish);
        }
    }
    for _ in 0..b.dense(4, 6) {
        let long = b.rng.range(3.0, 5.0);
        let half = b.oriented(long, 0.6);
        if let Some(c) = b.place(area, half, 1.2) {
            b.block(Aabb2::centered(c, half), 0.6, LOG);
        }
    }
    let oaks = b.solids.len();
    for _ in 0..b.dense(8, 11) {
        let canopy = b.rng.range(1.3, 1.9);
        if let Some(c) = b.place(area, Vec2::new(0.3, 0.3), 1.4) {
            b.pillar(c, 0.3, 1.9, TRUNK);
            let leaves = b.pick(&OAK);
            let crown = Aabb2::centered(c, Vec2::new(canopy, canopy));
            b.platform(Shape::Cylinder, crown, 1.9, 3.5, leaves);
        }
    }
    let pads = b.dense(4, 4);
    b.pads_by(pads, oaks..b.solids.len());
    // Leave room overhead around each pad: a pine beside one would catch
    // whoever it throws.
    let clear: Vec<Aabb2> = b
        .pads
        .iter()
        .map(|d| Aabb2::centered(d.center, Vec2::new(d.radius + 1.1, d.radius + 1.1)))
        .collect();
    b.keep_out.extend(clear);
    // Pines are tall and narrow: the client draws a crown taller than wide
    // as tiers of cones. No pad reaches their pointed tops, and each is
    // placed by its whole crown so none overhangs a pad.
    for _ in 0..b.dense(26, 34) {
        let w = b.rng.range(1.0, 1.3);
        if let Some(c) = b.place(area, Vec2::new(w, w), 0.4) {
            let top = b.rng.range(5.0, 7.0);
            b.pillar(c, 0.25, 1.5, TRUNK);
            let finish = b.pick(&PINE);
            b.platform(
                Shape::Cylinder,
                Aabb2::centered(c, Vec2::new(w, w)),
                1.5,
                top,
                finish,
            );
        }
    }
    for _ in 0..b.dense(12, 16) {
        let r = b.rng.range(0.5, 0.8);
        if let Some(c) = b.place(area, Vec2::new(r, r), 0.9) {
            let h = b.rng.range(0.8, 1.1);
            let finish = b.pick(&FERN);
            b.pillar(c, r, h, finish);
        }
    }
}

/// A rocky shelf climbed in jumps: three blocks, each a jump above the
/// last.
fn terrace(b: &mut Builder, area: Aabb2) {
    const DEPTH: f32 = 1.4;
    let wide = b.rng.range(2.5, 4.0);
    let along_x = b.rng.chance(0.5);
    let length = 3.0 * DEPTH;
    let half = if along_x {
        Vec2::new(length / 2.0, wide / 2.0)
    } else {
        Vec2::new(wide / 2.0, length / 2.0)
    };
    let Some(c) = b.place(area, half, 1.4) else {
        return;
    };
    let rising = if b.rng.chance(0.5) { 1.0 } else { -1.0 };
    for k in 0..3 {
        let offset = rising * (k as f32 - 1.0) * DEPTH;
        let (at, step) = if along_x {
            (
                Vec2::new(c.x + offset, c.y),
                Vec2::new(DEPTH / 2.0, wide / 2.0),
            )
        } else {
            (
                Vec2::new(c.x, c.y + offset),
                Vec2::new(wide / 2.0, DEPTH / 2.0),
            )
        };
        b.block(
            Aabb2::centered(at, step),
            JUMP_APEX * 0.85 * (k + 1) as f32,
            LEDGE,
        );
    }
}

/// A ring of mountains well outside the valley, drawn as broad stone
/// drums the client shapes into peaks.
fn peaks(b: &mut Builder, area: Aabb2) {
    let middle = area.center();
    let half = (area.max - area.min) * 0.5;
    // Tuned round a 40 m valley. Round a wider one they stand as far out
    // from its edge, more of them to ring it, and taller to look as tall.
    let reach = half.x.max(half.y);
    let scale = (reach + 65.0) / 85.0;
    let n = (b.count(9, 12) as f32 * scale).round() as usize;
    let turn = b.rng.range(0.0, std::f32::consts::TAU);
    for k in 0..n {
        let a = turn + k as f32 / n as f32 * std::f32::consts::TAU + b.rng.range(-0.2, 0.2);
        let far = reach + b.rng.range(50.0, 80.0);
        let wide = b.rng.range(45.0, 75.0);
        let tall = scale * b.rng.range(22.0, 40.0);
        let at = middle + Vec2::new(a.sin(), a.cos()) * far;
        b.deco(
            Shape::Cylinder,
            Vec3::new(at.x, tall / 2.0, at.y),
            Vec3::new(wide, tall, wide),
            PEAK,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SceneKind;
    use crate::world::World;

    #[test]
    fn a_forest_is_dense_with_pines_under_peaks_beyond_its_bounds() {
        for seed in 0..30 {
            let w = World::generate(SceneKind::Forest, seed);
            let pines = w
                .props
                .iter()
                .filter(|p| p.material == Material::Foliage && p.size.y > 1.5 * p.size.x)
                .count();
            assert!(pines >= 18, "seed {seed}: {pines} pines");
            let peaks: Vec<_> = w
                .props
                .iter()
                .filter(|p| {
                    p.shape == Shape::Cylinder && p.material == Material::Stone && p.size.x > 20.0
                })
                .collect();
            assert!(peaks.len() >= 9, "seed {seed}");
            for p in peaks {
                let at = Vec2::new(p.center.x, p.center.z);
                assert!(
                    !w.bounds.grow(5.0).contains(at),
                    "seed {seed}: peak {at:?} beyond the valley"
                );
            }
            assert!(
                w.solids.iter().all(|s| s.height < 20.0),
                "seed {seed}: peaks are not solid"
            );
        }
    }
}
