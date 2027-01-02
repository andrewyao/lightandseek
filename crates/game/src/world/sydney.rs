//! Sydney round Circular Quay, from `lightcity`'s map: a model an eighth
//! the size, so an avatar is a giant about its streets, looking over the
//! wharves and shops and hidden by the towers. A square as wide as the
//! island's holds the city from the quay south to Martin Place and the
//! Opera House out on its point; the Harbour Bridge stands past the north
//! edge, its approach coming in overhead.
//!
//! `cityart`'s model, which the client lays under the props, draws the
//! ground and every building `lightcity::sydney::in_model` holds. Here are
//! what blocks, and the rest of what is drawn. The city never changes; the
//! seed picks its colours, what stands on the open ground in the middle,
//! and where the pads are.
//!
//! Map data © OpenStreetMap contributors, under the ODbL.

use std::sync::OnceLock;

use lightcity::sights::{self, Finish, Form, Part, Structure};
use lightcity::sydney::{CLEARING, SCALE, bridge_pylon, building_boxes, in_skyline};
use lightcity::{Ground, Landmark, Sight, Streets, Use, baked, boxes};

use super::{
    Aabb2, Builder, Footprint, Material, PAD_CLEARANCE, PAD_GAP, PAD_RADIUS, Paint, Shape, Solid,
    Vec2, Vec3, paint,
};

pub(super) const HALF: f32 = 80.0;
/// The turned sides of the Opera House and the bridge block as capsules no
/// wider than this, so their corners are not left open.
const CAPSULE: f32 = 1.8;
/// A shell's crown narrows, so it blocks only this far up.
const SHELL_BLOCKS: f32 = 0.7;
/// How many launch pads, at most, and how far apart they lie.
const PADS: usize = 14;
const PAD_SPREAD: f32 = 20.0;
/// The roofs pads throw to: high enough to be worth it, low enough to be
/// reached and hunted on.
const PAD_ROOFS: std::ops::RangeInclusive<f32> = 2.0..=8.0;
/// The smallest roof worth landing on, in square units.
const PAD_ROOF: f32 = 6.0;

const TRUNK: Paint = paint([104, 80, 58], Material::Wood);
const LEAVES: [Paint; 4] = [
    paint([62, 112, 70], Material::Foliage),
    paint([78, 128, 74], Material::Foliage),
    paint([92, 138, 84], Material::Foliage),
    paint([58, 104, 82], Material::Foliage),
];
const PLANTER: Paint = paint([188, 178, 160], Material::Concrete);
const HEDGE: Paint = paint([66, 118, 72], Material::Foliage);
const BENCH: Paint = paint([150, 108, 68], Material::Wood);
const KIOSK: [Paint; 3] = [
    paint([214, 92, 70], Material::Wood),
    paint([64, 128, 160], Material::Wood),
    paint([232, 190, 88], Material::Wood),
];
const KIOSK_ROOF: Paint = paint([238, 234, 222], Material::Metal);
/// The lamps that mark where the streets in play stop.
const EDGE_LAMP: Paint = paint([255, 214, 120], Material::Glow);

/// The colours a low building of each use may wear.
fn facades(kind: Use) -> &'static [[u8; 3]] {
    match kind {
        Use::Shop => &[[150, 70, 56], [196, 180, 150], [120, 124, 132]],
        Use::Hotel => &[[222, 206, 178], [170, 96, 72]],
        Use::Office | Use::TowerPart { .. } => &[[132, 150, 170], [150, 150, 156], [96, 110, 128]],
        Use::Home => &[
            [214, 186, 196],
            [186, 208, 214],
            [232, 214, 170],
            [164, 92, 72],
        ],
        Use::Church | Use::Civic => &[[200, 194, 180], [176, 168, 152]],
        Use::Plain => &[[184, 170, 150], [160, 100, 80], [206, 200, 188]],
    }
}

/// A building in play, in world units.
#[derive(Debug)]
struct Lot {
    kind: Use,
    base: f32,
    height: f32,
    parts: Vec<Aabb2>,
    /// In `cityart`'s model, so it only blocks here.
    baked: bool,
}

/// The city as every round has it, in world units.
#[derive(Debug)]
struct Layout {
    lots: Vec<Lot>,
    /// Low buildings past the edge, seen from afar: one box each.
    beyond: Vec<(Use, Aabb2, f32)>,
    /// Past the edge too: the ground has every tree's shade painted on it.
    trees: Vec<Vec2>,
    water: Vec<Aabb2>,
    sights: Vec<Structure>,
}

fn area() -> Aabb2 {
    Aabb2::centered(Vec2::ZERO, Vec2::new(HALF, HALF))
}

fn layout() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(|| {
        let map = Streets::decode(baked(Landmark::Sydney))
            .expect("lightcity tests that every map it embeds decodes");
        Layout::new(&map)
    })
}

impl Layout {
    fn new(map: &Streets) -> Layout {
        let city = map.scaled(SCALE, SCALE);
        let play = area();
        let (mut lots, mut beyond) = (Vec::new(), Vec::new());
        // `raw` in metres, for the questions the baker asks of it.
        for (raw, b) in map.buildings.iter().zip(&city.buildings) {
            let parts = building_boxes(&b.outline);
            if bridge_pylon(raw) || parts.is_empty() {
                continue;
            }
            if parts.iter().any(|p| play.overlaps(p)) {
                lots.push(Lot {
                    kind: b.kind,
                    base: raw.base() * SCALE,
                    height: b.height,
                    parts,
                    baked: in_skyline(raw),
                });
            } else if !in_skyline(raw) {
                beyond.push((b.kind, squared(&b.outline), b.height));
            }
        }
        let water = city
            .areas
            .iter()
            .filter(|a| a.kind == Ground::Water)
            .flat_map(|a| boxes(&a.outline, 1.0, 0.25))
            .filter(|w| play.overlaps(w))
            .map(|w| Aabb2 {
                min: w.min.clamp(play.min, play.max),
                max: w.max.clamp(play.min, play.max),
            })
            .collect();
        let trees = city
            .trees
            .iter()
            .copied()
            .filter(|&p| p.length() > CLEARING)
            .collect();
        let sights = city
            .icons
            .iter()
            .map(|i| match i.sight {
                Sight::OperaHouse => sights::opera_house(i.a, i.b, SCALE),
                Sight::ArchBridge => sights::arch_bridge(i.a, i.b, SCALE),
            })
            .collect();
        Layout {
            lots,
            beyond,
            trees,
            water,
            sights,
        }
    }
}

/// A box about the middle of `outline` with as much ground as it, in the
/// proportions of its bounds: near enough for a building seen from afar.
fn squared(outline: &[Vec2]) -> Aabb2 {
    let far = Vec2::new(f32::MAX, f32::MAX);
    let (lo, hi) = outline.iter().fold((far, far * -1.0), |(lo, hi), p| {
        (
            Vec2::new(lo.x.min(p.x), lo.y.min(p.y)),
            Vec2::new(hi.x.max(p.x), hi.y.max(p.y)),
        )
    });
    let twice: f32 = outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .map(|(a, b)| a.x * b.y - a.y * b.x)
        .sum();
    let bounds = Aabb2 { min: lo, max: hi };
    let half = (hi - lo) * 0.5;
    let share = (twice.abs() / 2.0) / (4.0 * half.x * half.y).max(f32::EPSILON);
    Aabb2::centered(bounds.center(), half * share.clamp(0.0, 1.0).sqrt())
}

pub(super) fn build(b: &mut Builder) {
    let city = layout();
    b.bounds = area();
    b.water
        .extend(city.water.iter().map(|&w| Footprint::Aabb(w)));
    edge(b);
    for lot in &city.lots {
        let wall = facade(b, lot.kind);
        for &r in &lot.parts {
            let inside = b.bounds.overlaps(&r);
            if inside {
                b.solids.push(Solid {
                    shape: Footprint::Aabb(r),
                    height: lot.height,
                    base: lot.base,
                });
            }
            if !lot.baked {
                stand(b, r, lot.height, wall);
            }
        }
    }
    for &(kind, r, height) in &city.beyond {
        let wall = facade(b, kind);
        stand(b, r, height, wall);
    }
    for s in &city.sights {
        sight(b, s);
    }
    for &p in &city.trees {
        tree(b, p);
    }
    plaza(b);
    pads(b, &city.lots);
}

fn facade(b: &mut Builder, kind: Use) -> Paint {
    paint(b.pick(facades(kind)), Material::Waterfront)
}

fn stand(b: &mut Builder, r: Aabb2, height: f32, wall: Paint) {
    let c = r.center();
    b.deco(
        Shape::Box,
        Vec3::new(c.x, height / 2.0, c.y),
        Vec3::new(r.max.x - r.min.x, height, r.max.y - r.min.y),
        wall,
    );
}

/// Small lamps along the edge, leaving the harbour open between them.
fn edge(b: &mut Builder) {
    const SIDE: i32 = 20;
    for i in 0..SIDE {
        let t = (2.0 * i as f32 / SIDE as f32 - 1.0) * HALF;
        for (x, z) in [(t, HALF), (HALF, -t), (-t, -HALF), (-HALF, t)] {
            b.deco(
                Shape::Cylinder,
                Vec3::new(x, 0.11, z),
                Vec3::new(0.42, 0.22, 0.42),
                EDGE_LAMP,
            );
        }
    }
}

fn finish(f: Finish) -> Paint {
    let material = match f {
        Finish::Sails => Material::Tile,
        Finish::Podium | Finish::Granite => Material::Stone,
        Finish::Bronze | Finish::Girder => Material::Metal,
        Finish::Deck => Material::Concrete,
    };
    paint(f.color(), material)
}

/// Draws every part of `s`, and blocks with those in play big enough to
/// stop an avatar.
fn sight(b: &mut Builder, s: &Structure) {
    for p in &s.parts {
        let shape = match p.form {
            Form::Box => Shape::Box,
            Form::Shell => Shape::Shell,
            Form::Arch => Shape::BridgeArch,
        };
        b.turned(shape, p.center, p.size, p.yaw, finish(p.finish));
        let (lo, hi) = (p.center.y - p.size.y / 2.0, p.center.y + p.size.y / 2.0);
        let (widest, top) = match p.form {
            Form::Box => (CAPSULE, hi),
            Form::Shell => (f32::INFINITY, lo + p.size.y * SHELL_BLOCKS),
            Form::Arch => continue,
        };
        if trim(p) {
            continue;
        }
        for shape in p.footprints(widest) {
            if b.bounds.overlaps(&shape.bounds()) {
                b.solids.push(Solid {
                    shape,
                    height: top,
                    base: lo.max(0.0),
                });
            }
        }
    }
}

/// Whether `p` only dresses a part that already blocks: a strip, a
/// mullion, or a parapet.
fn trim(p: &Part) -> bool {
    p.form == Form::Box && p.center.y - p.size.y / 2.0 > 0.1 && p.finish != Finish::Deck
}

fn tree(b: &mut Builder, p: Vec2) {
    let tall = b.rng.range(1.5, 2.3);
    let leaves = b.pick(&LEAVES);
    if b.bounds.contains(p) {
        b.solid(
            Footprint::Circle {
                center: p,
                radius: 0.2,
            },
            tall,
        );
    }
    let bole = tall * 0.6;
    b.deco(
        Shape::Cylinder,
        Vec3::new(p.x, bole / 2.0, p.y),
        Vec3::new(0.16, bole, 0.16),
        TRUNK,
    );
    let foot = tall * 0.4;
    b.deco(
        Shape::Cylinder,
        Vec3::new(p.x, (foot + tall) / 2.0, p.y),
        Vec3::new(tall * 0.62, tall - foot, tall * 0.62),
        leaves,
    );
}

/// Somewhere to hide on the open ground at the head of the quay, which the
/// map leaves bare: kiosks, planters, hedges, and benches.
fn plaza(b: &mut Builder) {
    let reach = CLEARING - 0.5;
    let square = Aabb2::centered(Vec2::ZERO, Vec2::new(reach, reach));
    let kiosks = b.count(3, 4);
    for _ in 0..kiosks {
        let half = b.oriented(2.6, 2.0);
        if let Some(c) = ashore(b, square, half, 1.6) {
            let walls = b.pick(&KIOSK);
            b.block(Aabb2::centered(c, half), 2.3, walls);
            b.deco(
                Shape::Box,
                Vec3::new(c.x, 2.37, c.y),
                Vec3::new(half.x * 2.0 + 0.5, 0.14, half.y * 2.0 + 0.5),
                KIOSK_ROOF,
            );
        }
    }
    let planters = b.count(5, 7);
    for _ in 0..planters {
        let r = b.rng.range(0.7, 1.0);
        if let Some(c) = ashore(b, square, Vec2::new(r, r), 1.2) {
            b.solid(
                Footprint::Circle {
                    center: c,
                    radius: r,
                },
                2.0,
            );
            b.deco(
                Shape::Cylinder,
                Vec3::new(c.x, 0.3, c.y),
                Vec3::new(r * 2.0, 0.6, r * 2.0),
                PLANTER,
            );
            let leaves = b.pick(&LEAVES);
            b.deco(
                Shape::Blob,
                Vec3::new(c.x, 1.25, c.y),
                Vec3::new(r * 2.0, 1.5, r * 2.0),
                leaves,
            );
        }
    }
    let hedges = b.count(4, 6);
    for _ in 0..hedges {
        let long = b.rng.range(3.0, 5.0);
        let half = b.oriented(long, 0.7);
        if let Some(c) = ashore(b, square, half, 1.4) {
            b.block(Aabb2::centered(c, half), 2.0, HEDGE);
        }
    }
    for _ in 0..4 {
        let half = b.oriented(1.6, 0.5);
        if let Some(c) = ashore(b, square, half, 1.2) {
            b.block(Aabb2::centered(c, half), 0.45, BENCH);
        }
    }
}

/// `Builder::place`, on dry ground.
fn ashore(b: &mut Builder, region: Aabb2, half: Vec2, gap: f32) -> Option<Vec2> {
    (0..8).find_map(|_| {
        b.place(region, half, gap)
            .filter(|&c| dry(b, Aabb2::centered(c, half)))
    })
}

fn dry(b: &Builder, r: Aabb2) -> bool {
    b.water.iter().all(|w| !w.bounds().overlaps(&r))
}

/// Pads beside `lots` with a roof worth landing on, spread over the city.
/// `Builder::pads_by` would pick the towers.
fn pads(b: &mut Builder, lots: &[Lot]) {
    let ground = |r: &Aabb2| (r.max.x - r.min.x) * (r.max.y - r.min.y);
    let mut walls: Vec<(Aabb2, f32)> = lots
        .iter()
        .filter(|l| l.base == 0.0 && PAD_ROOFS.contains(&l.height))
        .filter(|l| l.parts.iter().map(ground).sum::<f32>() >= PAD_ROOF)
        .flat_map(|l| l.parts.iter().map(|&r| (r, l.height)))
        .collect();
    for i in (1..walls.len()).rev() {
        walls.swap(i, b.rng.below(i + 1));
    }
    for (r, height) in walls {
        if b.pads.len() == PADS {
            return;
        }
        let (c, off) = (r.center(), PAD_RADIUS + PAD_GAP);
        let spot = [
            Vec2::new(c.x, r.min.y - off),
            Vec2::new(c.x, r.max.y + off),
            Vec2::new(r.min.x - off, c.y),
            Vec2::new(r.max.x + off, c.y),
        ]
        .into_iter()
        .find(|&p| {
            let plate = Aabb2::centered(p, Vec2::new(PAD_RADIUS, PAD_RADIUS));
            b.pads.iter().all(|d| d.center.distance(p) >= PAD_SPREAD)
                && dry(b, plate)
                && b.fits(plate, 0.3)
                // Nothing beside it stands taller than the roof it serves,
                // or it would throw an avatar into a wall.
                && b.solids
                    .iter()
                    .filter(|o| o.shape.distance(p) < PAD_RADIUS + 1.0)
                    .all(|o| o.height <= height)
        });
        if let Some(p) = spot {
            b.pad(p, 0.0, height + PAD_CLEARANCE);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use lightcity::sydney::SKYLINE;

    use super::*;
    use crate::model::SceneKind;
    use crate::world::{MAX_PROPS, MAX_SOLIDS, MAX_WATER, World, nav::NavGrid};

    fn cities() -> impl Iterator<Item = World> {
        (0..6).map(|seed| World::generate(SceneKind::Sydney, seed))
    }

    #[test]
    fn the_city_fits_the_caps_with_room_to_spare() {
        for w in cities() {
            assert!(w.within_limits());
            println!(
                "{} solids, {} props, {} water, {} pads, connected {:.3}",
                w.solids.len(),
                w.props.len(),
                w.water.len(),
                w.pads.len(),
                NavGrid::new(&w).connectivity(),
            );
            assert!(w.solids.len() < MAX_SOLIDS * 9 / 10);
            assert!(w.props.len() < MAX_PROPS * 9 / 10);
            assert!(w.water.len() < MAX_WATER / 2);
            assert!(w.pads.len() >= 8, "{} pads", w.pads.len());
        }
    }

    #[test]
    fn the_opera_house_and_the_bridge_stand_and_nothing_of_christmas_does() {
        for w in cities() {
            let count = |s: Shape| w.props.iter().filter(|p| p.shape == s).count();
            assert_eq!((count(Shape::Shell), count(Shape::BridgeArch)), (12, 1));
            assert_eq!(count(Shape::Fir), 0);
            // Salesforce Tower, 263 m.
            assert!(w.solids.iter().any(|s| s.height == 263.0 * SCALE));
        }
    }

    #[test]
    fn food_water_potions_and_weapons_lie_ashore() {
        for w in cities() {
            let things = w
                .food
                .iter()
                .map(|f| f.at)
                .chain(w.flasks.iter().map(|f| f.at))
                .chain(w.racks.iter().map(|r| r.at))
                .map(|v| Vec2::new(v.x, v.z))
                .chain(w.springs.iter().map(|s| s.center))
                .chain(w.pads.iter().map(|d| d.center));
            for p in things {
                assert!(
                    w.water.iter().all(|h| h.distance(p) > 0.0),
                    "{p:?} is in the harbour"
                );
            }
        }
    }

    #[test]
    fn every_low_building_in_play_blocks_where_it_is_drawn() {
        let w = World::generate(SceneKind::Sydney, 1);
        let drawn = w.props.iter().filter(|p| {
            p.material == Material::Waterfront
                && w.bounds.contains(Vec2::new(p.center.x, p.center.z))
        });
        let mut n = 0;
        for p in drawn {
            n += 1;
            assert!(p.size.y < SKYLINE * SCALE, "towers are the model's");
            let c = Vec2::new(p.center.x, p.center.z);
            assert!(
                w.solids
                    .iter()
                    .any(|s| s.shape.distance(c) <= 0.0 && s.height == p.size.y),
                "{p:?}"
            );
        }
        assert!(n > 1000, "{n}");
    }

    #[test]
    fn an_avatar_cannot_walk_through_a_corner_of_the_opera_house() {
        let w = World::generate(SceneKind::Sydney, 1);
        let podium = w
            .props
            .iter()
            .filter(|p| {
                p.material == Material::Stone
                    && w.bounds.contains(Vec2::new(p.center.x, p.center.z))
            })
            .max_by(|a, b| (a.size.x * a.size.z).total_cmp(&(b.size.x * b.size.z)))
            .expect("a podium");
        let (sin, cos) = podium.yaw.sin_cos();
        for (u, v) in [(-0.44, -0.44), (0.44, -0.44), (0.44, 0.44), (-0.44, 0.44)] {
            let (x, z) = (u * podium.size.x, v * podium.size.z);
            let p = Vec2::new(
                podium.center.x + x * cos + z * sin,
                podium.center.z - x * sin + z * cos,
            );
            assert!(w.solids.iter().any(|s| s.shape.distance(p) <= 0.0), "{p:?}");
        }
    }

    #[test]
    fn every_tree_whose_shade_is_painted_on_the_ground_stands() {
        let map = Streets::decode(baked(Landmark::Sydney)).expect("decodes");
        let w = World::generate(SceneKind::Sydney, 1);
        let trunks: Vec<Vec2> = w
            .props
            .iter()
            .filter(|p| p.material == Material::Wood && p.shape == Shape::Cylinder)
            .map(|p| Vec2::new(p.center.x, p.center.z))
            .collect();
        for p in map.scaled(SCALE, SCALE).trees {
            if p.length() > CLEARING {
                assert!(trunks.contains(&p), "no tree at {p:?}");
            }
        }
    }

    #[test]
    fn the_way_round_the_opera_house_stays_in_the_final_zone() {
        let w = World::generate(SceneKind::Sydney, 2);
        let zone = crate::rules::zone(&w, 1.0);
        let podium = |s: &&Solid| {
            matches!(s.shape, Footprint::Segment { .. }) && s.base == 0.0 && s.height < 2.0
        };
        let tip = w
            .solids
            .iter()
            .filter(podium)
            .map(|s| s.shape.bounds().min.y)
            .fold(0.0, f32::min);
        let room = 2.0 * crate::physics::RADIUS;
        assert!(tip - room > zone.center.y - zone.half.y, "{tip} {zone:?}");
    }

    #[test]
    fn squaring_keeps_a_turned_buildings_ground() {
        let turned: Vec<Vec2> = (0..4)
            .map(|k| {
                let a = k as f32 * TAU / 4.0;
                Vec2::new(5.0 + 2.0 * a.cos(), 2.0 * a.sin())
            })
            .collect();
        let r = squared(&turned);
        let size = r.max - r.min;
        assert!((size.x * size.y - 8.0).abs() < 1e-3);
        assert!(r.center().distance(Vec2::new(5.0, 0.0)) < 1e-4);
    }
}
