//! A wild arena round a golden horn. Its mouth opens east onto a pile of
//! weapons and food, on a bare plaza ringed by the pedestals everyone
//! starts on. Past the plaza: deep woods to the west, a lake to the east
//! with a stream running south from it, and open ground between, broken by
//! boulders, brush, and crags to climb. Food and water are thin out there:
//! a few ponds, and what grows wild.

use super::nav::{self, NavGrid};
use super::royale::woods;
use super::{
    Aabb2, Builder, Dish, Flask, Food, Footprint, LANDING, MAX_FLASKS, MAX_RACKS, Material,
    PAD_CLEARANCE, Paint, Potion, Prop, RACKS, Rack, Rng, SPAN, Shape, Spring, Vec2, Vec3, WATER,
    World, paint, spawns_for,
};
use crate::geom::facing;
use crate::model::SceneKind;

/// Half the arena's side.
pub(super) const HALF: f32 = 80.0;
/// The bare ground round the horn reaches this far from the middle.
pub(super) const PLAZA: f32 = 24.0;
/// The pedestals stand this far from the middle.
pub(super) const RING: f32 = 18.0;
/// The pile's food lies within this of the middle.
pub(super) const PILE: f32 = 11.0;
/// Food spots in the pile, and out in the wilds.
pub(super) const PILE_FOOD: usize = 12;
pub(super) const WILD_FOOD: usize = 12;
/// Nothing grows wild nearer the middle than this.
pub(super) const WILDS: f32 = 32.0;
/// Ponds out in the wilds, besides the plaza's one spring.
pub(super) const PONDS: usize = 4;
const POND_RADIUS: f32 = 2.5;
const PLAZA_SPRING: f32 = 1.2;
/// How far down the stream its bridges stand.
const BRIDGED: [f32; 2] = [0.25, 0.6];
/// The horn's roof, which its walls hold up.
const HORN_HIGH: f32 = 2.4;
const WALL: f32 = 0.35;
/// A crag's steps, each a jump above the last. The top clears any flood
/// or fire.
const CRAG: [f32; 3] = [1.0, 2.0, 3.2];

const CLIFF: Paint = paint([116, 110, 100], Material::Stone);
const GOLD: Paint = paint([214, 176, 62], Material::Metal);
const EARTH: Paint = paint([152, 134, 100], Material::Concrete);
const PEDESTAL: Paint = paint([196, 194, 186], Material::Concrete);
const CRATE: Paint = paint([150, 112, 70], Material::Wood);
const POST: Paint = paint([92, 70, 52], Material::Wood);
const BUSH: [Paint; 2] = [
    paint([70, 118, 50], Material::Foliage),
    paint([92, 132, 56], Material::Foliage),
];
const BOULDER: [Paint; 2] = [
    paint([132, 128, 120], Material::Stone),
    paint([112, 110, 104], Material::Stone),
];
/// What the pile holds: richer than anything that grows wild.
const FEAST: [Dish; 4] = [Dish::Bread, Dish::Ration, Dish::Cheese, Dish::Apple];

pub(super) fn build(b: &mut Builder) {
    b.bounds = Aabb2::centered(Vec2::ZERO, Vec2::new(HALF, HALF));
    b.perimeter(4.0, CLIFF);
    plaza(b);
    lake(b);
    let wilds = b.bounds.grow(-2.0);
    for _ in 0..b.count(3, 4) {
        crag(b, wilds);
    }
    let west = Aabb2 {
        min: wilds.min,
        max: Vec2::new(-PLAZA - 4.0, wilds.max.y),
    };
    woods(b, west, 150);
    woods(b, wilds, 60);
    for _ in 0..b.count(40, 52) {
        let r = b.rng.range(0.7, 1.8);
        if let Some(c) = b.place(wilds, Vec2::new(r, r), 1.4) {
            let h = b.rng.range(0.6, crate::physics::JUMP_APEX);
            let finish = b.pick(&BOULDER);
            b.pillar(c, r, h, finish);
        }
    }
    for _ in 0..b.count(70, 90) {
        let r = b.rng.range(0.6, 1.1);
        if let Some(c) = b.place(wilds, Vec2::new(r, r), 0.9) {
            let h = b.rng.range(0.8, 1.3);
            let finish = b.pick(&BUSH);
            b.pillar(c, r, h, finish);
        }
    }
}

/// The bare plaza: the horn in its middle, crates before its mouth, and
/// the ring of pedestals. Nothing else is built on it.
fn plaza(b: &mut Builder) {
    b.deco(
        Shape::Cylinder,
        Vec3::new(0.0, 0.005, 0.0),
        Vec3::new(2.0 * PLAZA, 0.01, 2.0 * PLAZA),
        EARTH,
    );
    horn(b);
    let n = spawns_for(SceneKind::Cornucopia);
    for i in 0..n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let at = Vec2::new(a.cos(), a.sin()) * RING;
        b.deco(
            Shape::Cylinder,
            Vec3::new(at.x, 0.04, at.y),
            Vec3::new(1.6, 0.08, 1.6),
            PEDESTAL,
        );
        b.pedestals.push(at);
    }
    let front = Aabb2 {
        min: Vec2::new(4.0, -9.0),
        max: Vec2::new(13.0, 9.0),
    };
    for _ in 0..b.count(4, 6) {
        let half = Vec2::new(0.5, 0.5);
        if let Some(c) = b.place(front, half, 1.6) {
            b.block(Aabb2::centered(c, half), 1.0, CRATE);
        }
    }
    b.keep_out
        .push(Aabb2::centered(Vec2::ZERO, Vec2::new(PLAZA, PLAZA)));
}

/// The horn: a golden hall open to the east under a roof to stand on,
/// narrowing westward into a tail of lower and lower blocks that climb to
/// it like steps.
fn horn(b: &mut Builder) {
    let (west, east, half) = (-4.0, 3.5, 2.8);
    for z in [-half, half - WALL] {
        b.block(
            Aabb2 {
                min: Vec2::new(west, z),
                max: Vec2::new(east, z + WALL),
            },
            HORN_HIGH,
            GOLD,
        );
    }
    b.block(
        Aabb2 {
            min: Vec2::new(west, -half + WALL),
            max: Vec2::new(west + WALL, half - WALL),
        },
        HORN_HIGH,
        GOLD,
    );
    let roof = Aabb2 {
        min: Vec2::new(west, -half),
        max: Vec2::new(east, half),
    };
    b.platform(Shape::Box, roof, HORN_HIGH, HORN_HIGH + 0.25, GOLD);
    for (k, high) in [1.8, 1.0, 0.5].into_iter().enumerate() {
        let k = k as f32;
        let (x1, w) = (west - 1.6 * k, 2.2 - 0.6 * k);
        b.block(
            Aabb2 {
                min: Vec2::new(x1 - 1.6, -w),
                max: Vec2::new(x1, w),
            },
            high,
            GOLD,
        );
    }
}

/// A lake east of the plaza and a stream winding from it to the south
/// wall, with bridges over it. Nothing else is built on either.
fn lake(b: &mut Builder) {
    let c = Vec2::new(50.0 + b.rng.range(-3.0, 3.0), 12.0 + b.rng.range(-5.0, 5.0));
    for (off, radius) in [
        (Vec2::ZERO, 14.0),
        (Vec2::new(-7.0, 11.0), 8.0),
        (Vec2::new(8.0, -9.0), 9.0),
    ] {
        b.water.push(Footprint::Circle {
            center: c + off,
            radius,
        });
    }
    b.keep_out.push(Aabb2::centered(c, Vec2::new(19.0, 20.0)));
    let mut at = c + Vec2::new(-4.0, -15.0);
    let mut drift = b.rng.range(-0.5, 0.5);
    let top = at.y;
    let mut stream = Vec::new();
    while at.y > -HALF {
        b.water.push(Footprint::Circle {
            center: at,
            radius: 2.2,
        });
        // Its course southward, for a bridge running east.
        stream.push((Vec2::new(at.y, at.x), 2.2));
        b.keep_out.push(Aabb2::centered(at, Vec2::new(2.6, 2.6)));
        drift = (drift + b.rng.range(-0.35, 0.35)).clamp(-0.8, 0.8);
        at = at + Vec2::new(drift - 0.35, -1.0) * 3.2;
        at.x = at.x.clamp(PLAZA + 4.0, HALF - 6.0);
    }
    for share in BRIDGED {
        let z = top + (-HALF - top) * share;
        if let Some((west, east)) = super::banks(&stream, z) {
            let deck = Aabb2 {
                min: Vec2::new(west - LANDING, z - SPAN),
                max: Vec2::new(east + LANDING, z + SPAN),
            };
            b.bridge(deck, CRATE, POST);
        }
    }
}

/// A crag: stone blocks side by side, each a jump higher than the last,
/// with a pad beside the tallest.
fn crag(b: &mut Builder, region: Aabb2) {
    let half = Vec2::new(6.0, 3.0);
    let room = half + Vec2::new(2.5, 1.5);
    let Some(c) = b.place(region, room, 1.5) else {
        return;
    };
    for (k, high) in CRAG.into_iter().enumerate() {
        let x = c.x - half.x + 2.0 + 4.0 * k as f32;
        b.block(
            Aabb2::centered(Vec2::new(x, c.y), Vec2::new(2.0, half.y)),
            high,
            CLIFF,
        );
    }
    b.pad(
        Vec2::new(c.x + half.x + 1.3, c.y),
        0.0,
        CRAG[2] + PAD_CLEARANCE,
    );
    b.keep_out.push(Aabb2::centered(c, room));
}

/// Stocks the arena: every rack in and before the horn's mouth, a feast
/// piled round it, a spring on the plaza, and out in the wilds only a few
/// ponds, a little wild food, and the flasks.
pub(super) fn stock(world: &mut World, grid: &NavGrid, rng: &mut Rng) {
    let from_middle = |p: Vec2| p.length();
    let stood: Vec<Vec2> = world
        .spawns
        .iter()
        .chain(&world.pedestals)
        .copied()
        .collect();
    let pads = world.pads.clone();
    let clear_of = |p: Vec2, r: f32| {
        stood.iter().all(|s| s.distance(p) > r + 1.0)
            && pads.iter().all(|d| d.center.distance(p) > d.radius + r)
    };
    let water = world.water.clone();
    let dry = |p: Vec2, r: f32| water.iter().all(|w| w.distance(p) > r);
    let banks: Vec<Vec2> = grid
        .reachable()
        .filter(|&i| grid.cover(i, 8) == 0)
        .map(|i| grid.center(i))
        .filter(|&p| (WILDS + 8.0..HALF - 12.0).contains(&from_middle(p)))
        .filter(|&p| dry(p, POND_RADIUS + 4.0) && clear_of(p, POND_RADIUS))
        .collect();
    // On the plaza, off anyone's spawn and with room to walk all round.
    let on_plaza = |k: u8| facing(f32::from(k) * std::f32::consts::TAU / 24.0) * 9.0;
    let free = |p: &Vec2| {
        clear_of(*p, PLAZA_SPRING) && grid.cell(*p).is_some_and(|i| grid.cover(i, 4) == 0)
    };
    let spring = Spring {
        center: (0..24).map(on_plaza).find(free).unwrap_or(on_plaza(0)),
        radius: PLAZA_SPRING,
    };
    let ponds = nav::spread(rng, &banks, PONDS, &[]);
    world.springs = std::iter::once(spring)
        .chain(ponds.into_iter().map(|center| Spring {
            center,
            radius: POND_RADIUS,
        }))
        .collect();
    for s in &world.springs {
        world.props.push(Prop {
            shape: Shape::Cylinder,
            center: Vec3::new(s.center.x, 0.02, s.center.y),
            size: Vec3::new(2.0 * s.radius, 0.04, 2.0 * s.radius),
            color: WATER.color,
            material: WATER.material,
            yaw: 0.0,
        });
    }
    let springs = world.springs.clone();
    let ground: Vec<Vec2> = grid
        .reachable()
        .map(|i| grid.center(i))
        .filter(|&p| {
            dry(p, 0.5)
                && clear_of(p, 0.3)
                && springs
                    .iter()
                    .all(|s| s.center.distance(p) > s.radius + 0.5)
        })
        .collect();
    let mouth = Aabb2 {
        min: Vec2::new(-3.0, -2.0),
        max: Vec2::new(9.0, 2.0),
    };
    let at_mouth: Vec<Vec2> = ground
        .iter()
        .copied()
        .filter(|&p| mouth.contains(p))
        .collect();
    let mut kinds = RACKS;
    for i in (1..kinds.len()).rev() {
        kinds.swap(i, rng.below(i + 1));
    }
    let racks = nav::spread(rng, &at_mouth, MAX_RACKS, &[]);
    let pile: Vec<Vec2> = ground
        .iter()
        .copied()
        .filter(|&p| (3.5..PILE).contains(&from_middle(p)) && !mouth.grow(1.0).contains(p))
        .collect();
    let feast = nav::spread(rng, &pile, PILE_FOOD, &racks);
    let wild: Vec<Vec2> = ground
        .iter()
        .copied()
        .filter(|&p| from_middle(p) > WILDS)
        .collect();
    let forage = nav::spread(rng, &wild, WILD_FOOD, &feast);
    let taken: Vec<Vec2> = feast.iter().chain(&forage).copied().collect();
    let flasks = nav::spread(rng, &wild, MAX_FLASKS, &taken);
    let on_ground = |p: Vec2| Vec3::new(p.x, 0.0, p.y);
    world.racks = racks
        .into_iter()
        .zip(kinds)
        .map(|(p, weapon)| Rack {
            at: on_ground(p),
            weapon,
        })
        .collect();
    world.flasks = flasks
        .into_iter()
        .zip(Potion::ALL)
        .map(|(p, potion)| Flask {
            at: on_ground(p),
            potion,
        })
        .collect();
    let wild_menu = Dish::menu(world.kind);
    let feast = feast.into_iter().map(|p| (p, &FEAST[..]));
    let forage = forage.into_iter().map(|p| (p, wild_menu));
    world.food = feast
        .chain(forage)
        .map(|(p, menu)| Food {
            at: on_ground(p),
            dish: menu[rng.below(menu.len())],
        })
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{RADIUS, blocks};
    use crate::rules::Closing;
    use crate::world::CENTRAL_FOOD;

    fn flat(p: Vec3) -> Vec2 {
        Vec2::new(p.x, p.z)
    }

    #[test]
    fn the_pedestals_ring_the_horn_on_open_ground_a_step_apart() {
        for seed in 0..4 {
            let w = World::generate(SceneKind::Cornucopia, seed);
            assert_eq!(w.bounds, Aabb2::centered(Vec2::ZERO, Vec2::new(HALF, HALF)));
            assert_eq!(w.pedestals.len(), spawns_for(SceneKind::Cornucopia));
            assert_eq!(w.starts(), w.pedestals);
            for (i, p) in w.pedestals.iter().enumerate() {
                assert!((p.length() - RING).abs() < 1e-3, "seed {seed}: on the ring");
                let open = w
                    .solids
                    .iter()
                    .filter(|s| blocks(s, 0.0))
                    .all(|s| s.shape.distance(*p) > RADIUS);
                assert!(open, "seed {seed}: {p:?} is open");
                let next = w.pedestals[(i + 1) % w.pedestals.len()];
                let apart = p.distance(next);
                assert!(
                    apart > 2.0 * crate::rules::PEDESTAL_RADIUS + 0.4,
                    "seed {seed}: pedestals {apart} apart do not touch"
                );
            }
            let roof = w
                .solids
                .iter()
                .filter(|s| s.base == HORN_HIGH && s.shape.distance(Vec2::ZERO) <= 0.0)
                .count();
            assert_eq!(roof, 1, "seed {seed}: the horn stands over the middle");
        }
    }

    #[test]
    fn the_pile_holds_every_weapon_and_a_feast_and_the_wilds_little() {
        for seed in 0..4 {
            let w = World::generate(SceneKind::Cornucopia, seed);
            assert_eq!(w.racks.len(), MAX_RACKS, "seed {seed}");
            for r in &w.racks {
                assert!(
                    flat(r.at).length() < 10.0,
                    "seed {seed}: a rack at the mouth"
                );
            }
            let (pile, wild): (Vec<&Food>, Vec<&Food>) =
                w.food.iter().partition(|f| flat(f.at).length() < PILE);
            assert_eq!((pile.len(), wild.len()), (PILE_FOOD, WILD_FOOD));
            assert!(pile.iter().all(|f| FEAST.contains(&f.dish)));
            assert!(wild.iter().all(|f| flat(f.at).length() > WILDS));
            assert!(
                wild.iter().all(|f| !FEAST.contains(&f.dish)),
                "seed {seed}: only poor fare grows wild"
            );
            let to = Closing::hunger(&w).to;
            assert!(
                w.food
                    .iter()
                    .take(CENTRAL_FOOD)
                    .all(|f| to.covers(flat(f.at), 0.0)),
                "seed {seed}: the last zone holds food"
            );
            assert!(to.covers(w.springs[0].center, 0.0), "and water");
            assert_eq!(w.springs.len(), 1 + PONDS, "seed {seed}");
            for s in &w.springs[1..] {
                assert!(s.center.length() > WILDS, "seed {seed}: a pond out wild");
            }
            assert_eq!(w.flasks.len(), MAX_FLASKS);
        }
    }

    #[test]
    fn a_lake_lies_east_with_a_stream_south_and_woods_west() {
        for seed in 0..4 {
            let w = World::generate(SceneKind::Cornucopia, seed);
            let wet = |x0: f32, x1: f32, z0: f32, z1: f32| {
                let mut n = 0;
                for i in 0..40 {
                    for k in 0..40 {
                        let p = Vec2::new(
                            x0 + (x1 - x0) * i as f32 / 39.0,
                            z0 + (z1 - z0) * k as f32 / 39.0,
                        );
                        n += usize::from(w.water.iter().any(|f| f.distance(p) <= 0.0));
                    }
                }
                n
            };
            assert!(wet(30.0, 70.0, -10.0, 34.0) > 300, "seed {seed}: a lake");
            assert!(wet(24.0, 78.0, -78.0, -20.0) > 10, "seed {seed}: a stream");
            assert_eq!(wet(-78.0, -26.0, -78.0, 78.0), 0, "seed {seed}: dry woods");
            assert!(!w.in_water(Vec2::ZERO, 0.0));
            let decks = w.solids.iter().filter(|s| s.height == super::super::PLANKS);
            assert_eq!(decks.count(), BRIDGED.len(), "seed {seed}: bridged");
            let canopy = |s: &&crate::world::Solid| s.base > 1.0 && s.base < HORN_HIGH;
            let trees = |west: bool| {
                w.solids
                    .iter()
                    .filter(canopy)
                    .filter(|s| (s.shape.bounds().center().x < -PLAZA) == west)
                    .count()
            };
            assert!(
                trees(true) > 2 * trees(false),
                "seed {seed}: deep woods west"
            );
            assert!(trees(false) > 10, "seed {seed}: and trees elsewhere");
            let on_plaza = w
                .solids
                .iter()
                .filter(canopy)
                .filter(|s| s.shape.bounds().center().length() < RING + 2.0)
                .count();
            assert_eq!(on_plaza, 0, "seed {seed}: a bare plaza");
            let size = crate::wire::encode(&w).len();
            assert!(size < 64 * 1024, "seed {seed}: {size} bytes");
        }
    }
}
