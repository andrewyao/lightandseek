//! The scene: what blocks movement and sight, and what the engine draws.
//!
//! The server generates a `World` once per round and sends it whole in
//! `RoundStart`. Clients never run the generators, so native and wasm float
//! or RNG drift cannot desync the scene.

mod arena;
mod carnival;
mod city;
mod cornucopia;
mod forest;
mod kitchen;
mod living_room;
pub(crate) mod nav;
mod park;
mod river;
mod royale;
mod sydney;
mod warfront;

use serde::{Deserialize, Serialize};

use crate::geom::{Aabb2, Footprint, Vec2, Vec3, clip, finite};
use crate::model::SceneKind;
use crate::physics::{GRAVITY, RADIUS, STEP_UP, launch_speed};
use crate::rng::Rng;
use crate::rules::{MAX_FLASKS, MAX_FOOD, MAX_RACKS, Zone};
use crate::weapon::Weapon;
use nav::NavGrid;

/// Half the side of the square play area.
pub const HALF_EXTENT: f32 = 60.0;
/// Half the side of `World::open`'s field.
const OPEN_HALF: f32 = 20.0;
/// The side of the square whose cover `Builder::dense` counts are for.
const DENSITY_SIDE: f32 = 40.0;
/// Every world has this many spawn points, enough for a full room.
pub const SPAWNS: usize = 16;
/// The share of walkable cells that must be one connected region.
pub const MIN_CONNECTED: f32 = 0.85;
const MAX_ATTEMPTS: u64 = 32;
pub const PAD_RADIUS: f32 = 0.7;
/// Between a pad's rim and the solid it serves.
const PAD_GAP: f32 = 0.4;
/// How far above the top of its solid a pad's throw peaks.
const PAD_CLEARANCE: f32 = 3.0;
pub const SPRING_RADIUS: f32 = 1.0;
/// Springs sit within this share of the final zone's half width.
const SPRING_SPREAD: f32 = 0.6;
pub const FOOD_SPOTS: usize = 20;
/// Of `FOOD_SPOTS`, this many lie well inside the final zone.
pub const CENTRAL_FOOD: usize = 4;
/// The zone's ceiling clears the highest place feet can reach by this.
const HEADROOM: f32 = 40.0;
/// Spawns lie within this share of the world's half width, unless it has
/// camps.
const SPAWN_SPREAD: f32 = 0.5;
const WATER: Paint = paint([70, 150, 210], Material::Water);
/// No coordinate or size in a world reaches farther than this: the drawn
/// ground's edge. Scenery far outside the play area still fits.
pub const MAX_REACH: f32 = 400.0;
/// Caps on a world's lists, well above any generator's output.
pub const MAX_SOLIDS: usize = 8192;
pub const MAX_PROPS: usize = 8192;
pub const MAX_SPAWNS: usize = 256;
pub const MAX_PADS: usize = 64;
pub const MAX_SPRINGS: usize = 64;
pub const MAX_WATER: usize = 512;
/// The client draws one `Shape::BridgeArch` as several hundred beams.
pub const MAX_ARCHES: usize = 4;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    Box,
    Cylinder,
    /// Its base at the bottom of its size, its tip at the top.
    Cone,
    /// An ellipsoid filling its size.
    Sphere,
    /// A box with its edges rounded off, filling its size: a cushion, a
    /// toy, a present.
    Rounded,
    /// A lumpy ball filling its size: a sack, a fleece.
    Blob,
    /// The Christmas tree, its foot at the bottom of its size and its tip
    /// at the top, its boughs reaching out across the rest.
    Fir,
    /// A wedge: flat across the bottom of its size, rising to a ridge
    /// along Z at the top. A roof.
    Prism,
    /// One vault of an opera house, rising toward its +Z end.
    Shell,
    /// The two steel ribs of a bridge along Z.
    BridgeArch,
}

/// What a surface is made of. The renderer draws each as a pattern over
/// the prop's colour.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Material {
    Plain,
    Wood,
    Brick,
    Plaster,
    Concrete,
    Asphalt,
    Tile,
    Grass,
    Foliage,
    Fabric,
    Metal,
    Water,
    /// Rock: boulders, cliffs, climbing walls.
    Stone,
    /// Rough wood: a trunk, a log.
    Bark,
    /// Lit from within: fairy lights, a fire, the night through a window.
    Glow,
    /// A low building by the harbour: rows of windows, and a tin roof.
    Waterfront,
}

/// One drawable. `center` and `size` are world space with Y up. A cylinder's
/// `size.x` is its diameter. Colours are sRGB.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    pub shape: Shape,
    pub center: Vec3,
    pub size: Vec3,
    pub color: [u8; 3],
    pub material: Material,
    /// Turned about Y by this (`geom::facing`).
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
}

/// A colour on a material: how the generators name a finish.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Paint {
    color: [u8; 3],
    material: Material,
}

const fn paint(color: [u8; 3], material: Material) -> Paint {
    Paint { color, material }
}

/// Its footprint extruded from `base` to `height`. Blocks movement, sight,
/// and the camera inside that span; its top can be stood on.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Solid {
    pub shape: Footprint,
    #[serde(deserialize_with = "finite")]
    pub height: f32,
    #[serde(deserialize_with = "finite")]
    pub base: f32,
}

impl Solid {
    /// Standing on the ground, from y = 0 to `height`.
    pub fn ground(shape: Footprint, height: f32) -> Solid {
        Solid {
            shape,
            height,
            base: 0.0,
        }
    }
}

/// A glowing disc on a surface at height `y`. An avatar standing on it is
/// thrown upward at `boost` u/s.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pad {
    pub center: Vec2,
    #[serde(deserialize_with = "finite")]
    pub radius: f32,
    #[serde(deserialize_with = "finite")]
    pub y: f32,
    #[serde(deserialize_with = "finite")]
    pub boost: f32,
}

/// A kind of food. Each world grows its own menu; `rules` says how much
/// each fills and how long it takes to eat.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dish {
    Berries,
    Apple,
    Mushroom,
    Pretzel,
    Sandwich,
    Donut,
    Crumb,
    Grape,
    Cheese,
    Cookie,
    Popcorn,
    CandyApple,
    CornDog,
    Nuts,
    Banana,
    Mango,
    EnergyBar,
    Bread,
    Ration,
}

impl Dish {
    pub const ALL: [Dish; 19] = [
        Dish::Berries,
        Dish::Apple,
        Dish::Mushroom,
        Dish::Pretzel,
        Dish::Sandwich,
        Dish::Donut,
        Dish::Crumb,
        Dish::Grape,
        Dish::Cheese,
        Dish::Cookie,
        Dish::Popcorn,
        Dish::CandyApple,
        Dish::CornDog,
        Dish::Nuts,
        Dish::Banana,
        Dish::Mango,
        Dish::EnergyBar,
        Dish::Bread,
        Dish::Ration,
    ];

    /// What grows in a world of `kind`.
    pub fn menu(kind: SceneKind) -> &'static [Dish] {
        match kind {
            SceneKind::Park => &[Dish::Berries, Dish::Apple, Dish::Mushroom],
            SceneKind::City => &[Dish::Pretzel, Dish::Sandwich, Dish::Donut],
            SceneKind::Kitchen => &[Dish::Crumb, Dish::Grape, Dish::Cheese, Dish::Cookie],
            SceneKind::Carnival => &[Dish::Popcorn, Dish::CandyApple, Dish::CornDog],
            SceneKind::Forest => &[Dish::Berries, Dish::Mushroom, Dish::Nuts],
            SceneKind::River => &[Dish::Banana, Dish::Mango, Dish::Nuts],
            SceneKind::Arena => &[Dish::EnergyBar, Dish::Pretzel, Dish::Sandwich],
            SceneKind::Royale => &[Dish::Apple, Dish::Bread, Dish::Cheese, Dish::Berries],
            SceneKind::Warfront => &[Dish::Ration, Dish::Bread, Dish::Nuts],
            SceneKind::Cornucopia => &[Dish::Berries, Dish::Nuts, Dish::Mushroom],
            SceneKind::Sydney => &[Dish::Mango, Dish::Sandwich, Dish::Donut, Dish::Nuts],
            SceneKind::LivingRoom => &[Dish::Cookie, Dish::Nuts, Dish::CandyApple, Dish::Crumb],
        }
    }
}

/// A spot where `dish` grows, lying on the ground at `at`.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Food {
    pub at: Vec3,
    pub dish: Dish,
}

/// A rare bottle a hider drinks by walking over it. `rules` says what each
/// does and for how long.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Potion {
    /// Run faster.
    Swift,
    /// The other side cannot see you.
    Veil,
    /// Jump far higher.
    Leap,
}

impl Potion {
    pub const ALL: [Potion; 3] = [Potion::Swift, Potion::Veil, Potion::Leap];
}

/// A spot where a bottle of `potion` stands on the ground at `at`.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Flask {
    pub at: Vec3,
    pub potion: Potion,
}

/// A spot where a `weapon` lies on the ground at `at`.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rack {
    pub at: Vec3,
    pub weapon: Weapon,
}

/// What every world's racks hold, in some seeded order: each kind once, and
/// daggers twice.
const RACKS: [Weapon; MAX_RACKS] = [
    Weapon::Daggers,
    Weapon::Daggers,
    Weapon::Bow,
    Weapon::Pistol,
    Weapon::Rifle,
    Weapon::MachineGun,
];

/// A pool on the ground. A player who stops beside it drinks.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spring {
    pub center: Vec2,
    #[serde(deserialize_with = "finite")]
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct World {
    pub kind: SceneKind,
    /// Avatars are kept inside this box.
    pub bounds: Aabb2,
    pub solids: Vec<Solid>,
    pub props: Vec<Prop>,
    /// Walkable, mutually reachable, and spread apart. Index 0 is the seeker's.
    pub spawns: Vec<Vec2>,
    pub pads: Vec<Pad>,
    /// Pools to drink at. All lie well inside the final zone.
    pub springs: Vec<Spring>,
    /// Where food grows, at most `MAX_FOOD`. The first `CENTRAL_FOOD` lie
    /// inside the final zone. Which are ripe is round state, not world.
    pub food: Vec<Food>,
    /// Where potions stand, at most `MAX_FLASKS`, one of each kind. Which
    /// are full is round state.
    pub flasks: Vec<Flask>,
    /// The safe zone's starting ceiling, above anywhere one can stand.
    #[serde(deserialize_with = "finite")]
    pub ceiling: f32,
    /// Where weapons lie, at most `MAX_RACKS`. Which are stocked is round
    /// state.
    pub racks: Vec<Rack>,
    /// Open water at ground level, such as a river: walkers keep out of
    /// it and drink from its bank. At most `MAX_WATER`.
    pub water: Vec<Footprint>,
    /// Where a round that holds its players through a countdown stands
    /// them, at most `MAX_SPAWNS`. Empty in a world built without any,
    /// where the spawns serve.
    pub pedestals: Vec<Vec2>,
    /// Which solids lie near each spot, built when first asked for. Not
    /// sent: each side builds its own.
    #[serde(skip)]
    pub(crate) near: Nearby,
}

/// How far round a spot `World::solids_near` promises every solid: well past
/// an avatar and a step's travel.
pub(crate) const NEAR: f32 = 4.0;

/// A grid over the world, `NEAR` a cell, listing in each cell, in order,
/// the solids within `NEAR` of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Nearby(std::sync::OnceLock<Box<NearGrid>>);

/// Two worlds are alike whatever either has worked out about itself.
impl PartialEq for Nearby {
    fn eq(&self, _: &Nearby) -> bool {
        true
    }
}

#[derive(Clone, Debug)]
pub(crate) struct NearGrid {
    min: Vec2,
    w: usize,
    h: usize,
    /// The solids it was built over: if they have changed since, it is
    /// not used.
    count: usize,
    cells: Vec<Vec<u32>>,
}

impl NearGrid {
    fn new(world: &World) -> NearGrid {
        let area = world.bounds.grow(NEAR);
        let cols = |d: f32| ((d / NEAR).ceil().max(1.0) as usize).min(4096);
        let (w, h) = (cols(area.max.x - area.min.x), cols(area.max.y - area.min.y));
        let mut cells = vec![Vec::new(); w * h];
        for (i, s) in world.solids.iter().enumerate() {
            let b = s.shape.bounds().grow(2.0 * NEAR);
            let at =
                |v: f32, o: f32, n: usize| (((v - o) / NEAR).floor().max(0.0) as usize).min(n - 1);
            let (x0, x1) = (at(b.min.x, area.min.x, w), at(b.max.x, area.min.x, w));
            let (y0, y1) = (at(b.min.y, area.min.y, h), at(b.max.y, area.min.y, h));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    cells[y * w + x].push(i as u32);
                }
            }
        }
        NearGrid {
            min: area.min,
            w,
            h,
            count: world.solids.len(),
            cells,
        }
    }

    fn cell(&self, p: Vec2) -> Option<&[u32]> {
        let (x, y) = ((p.x - self.min.x) / NEAR, (p.y - self.min.y) / NEAR);
        let inside = x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h;
        inside.then(|| self.cells[y as usize * self.w + x as usize].as_slice())
    }
}

/// The solids `World::solids_near` gives, in the order `solids` holds them.
pub(crate) enum Near<'a> {
    Listed(std::slice::Iter<'a, u32>, &'a [Solid]),
    All(std::slice::Iter<'a, Solid>),
}

impl<'a> Iterator for Near<'a> {
    type Item = &'a Solid;

    fn next(&mut self) -> Option<&'a Solid> {
        match self {
            Near::Listed(ids, solids) => ids.find_map(|&i| solids.get(i as usize)),
            Near::All(all) => all.next(),
        }
    }
}

impl Clone for Near<'_> {
    fn clone(&self) -> Self {
        match self {
            Near::Listed(ids, solids) => Near::Listed(ids.clone(), solids),
            Near::All(all) => Near::All(all.clone()),
        }
    }
}

impl World {
    /// Every solid within `NEAR` of `p`, and maybe some farther, in the
    /// order `solids` holds them: what a body at `p` could touch.
    pub(crate) fn solids_near(&self, p: Vec2) -> Near<'_> {
        let grid = self.near.0.get_or_init(|| Box::new(NearGrid::new(self)));
        match grid.cell(p).filter(|_| grid.count == self.solids.len()) {
            Some(ids) => Near::Listed(ids.iter(), &self.solids),
            None => Near::All(self.solids.iter()),
        }
    }

    /// An empty 40 m field, for tests and tools.
    pub fn open(kind: SceneKind) -> World {
        World {
            kind,
            bounds: Aabb2::centered(Vec2::ZERO, Vec2::new(OPEN_HALF, OPEN_HALF)),
            solids: Vec::new(),
            props: Vec::new(),
            spawns: Vec::new(),
            pads: Vec::new(),
            springs: Vec::new(),
            food: Vec::new(),
            flasks: Vec::new(),
            ceiling: 10.0,
            racks: Vec::new(),
            water: Vec::new(),
            pedestals: Vec::new(),
            near: Nearby::default(),
        }
    }

    /// Where a countdown holds its players: the pedestals, or the spawns
    /// in a world with none.
    pub fn starts(&self) -> &[Vec2] {
        if self.pedestals.is_empty() {
            &self.spawns
        } else {
            &self.pedestals
        }
    }

    /// Deterministic in `(kind, seed)`. Retries with `seed + 1` until the
    /// walkable area is at least `MIN_CONNECTED` connected.
    pub fn generate(kind: SceneKind, seed: u64) -> World {
        generate_counted(kind, seed).0
    }

    /// Distance from `from` along the segment to `to` where it first enters a
    /// solid, each solid being its footprint extruded from its base to its
    /// height. `Some(0.0)` when `from` starts inside one. Grazing a surface
    /// is not a hit. The follow camera pulls in to this.
    pub fn ray_hit(&self, from: Vec3, to: Vec3) -> Option<f32> {
        let d = Vec3::new(to.x - from.x, to.y - from.y, to.z - from.z);
        let (p, flat) = (Vec2::new(from.x, from.z), Vec2::new(d.x, d.z));
        let nearest = self
            .solids
            .iter()
            .filter_map(|s| {
                let span = s.shape.line_span(p, flat)?;
                let span = clip(span, from.y, d.y, s.base, s.height)?;
                let span = (span.0.max(0.0), span.1.min(1.0));
                (span.0 < span.1).then_some(span.0)
            })
            .min_by(f32::total_cmp)?;
        Some(nearest * (d.x * d.x + d.y * d.y + d.z * d.z).sqrt())
    }

    /// Whether every size and place lies within `MAX_REACH` of the origin,
    /// and the lists within the counts the round state can index. A world
    /// from the network is checked before anything loops over its sizes.
    pub(crate) fn within_limits(&self) -> bool {
        let near = |v: f32| v.abs() <= MAX_REACH;
        let near2 = |p: Vec2| near(p.x) && near(p.y);
        let near3 = |p: Vec3| near(p.x) && near(p.y) && near(p.z);
        let size = |v: f32| (0.0..=MAX_REACH).contains(&v);
        let footprint = |f: &Footprint| match *f {
            Footprint::Aabb(a) => near2(a.min) && near2(a.max),
            Footprint::Circle { center, radius } => near2(center) && size(radius),
            Footprint::Segment { a, b, radius } => near2(a) && near2(b) && size(radius),
        };
        near2(self.bounds.min)
            && near2(self.bounds.max)
            && near(self.ceiling)
            && self.solids.len() <= MAX_SOLIDS
            && self.props.len() <= MAX_PROPS
            && self
                .props
                .iter()
                .filter(|p| p.shape == Shape::BridgeArch)
                .count()
                <= MAX_ARCHES
            && self.spawns.len() <= MAX_SPAWNS
            && self.pedestals.len() <= MAX_SPAWNS
            && self.pedestals.iter().all(|&p| near2(p))
            && self.pads.len() <= MAX_PADS
            && self.springs.len() <= MAX_SPRINGS
            && self.food.len() <= MAX_FOOD
            && self.flasks.len() <= MAX_FLASKS
            && self.racks.len() <= MAX_RACKS
            && self.water.len() <= MAX_WATER
            && self.water.iter().all(footprint)
            && self
                .solids
                .iter()
                .all(|s| footprint(&s.shape) && near(s.base) && near(s.height))
            && self
                .props
                .iter()
                .all(|p| near3(p.center) && size(p.size.x) && size(p.size.y) && size(p.size.z))
            && self.spawns.iter().all(|&p| near2(p))
            && self
                .pads
                .iter()
                .all(|p| near2(p.center) && size(p.radius) && near(p.y) && near(p.boost))
            && self
                .springs
                .iter()
                .all(|s| near2(s.center) && size(s.radius))
            && self.food.iter().all(|f| near3(f.at))
            && self.flasks.iter().all(|f| near3(f.at))
            && self.racks.iter().all(|r| near3(r.at))
    }

    /// All water, open or a spring.
    pub fn pools(&self) -> impl Iterator<Item = Footprint> + '_ {
        let springs = self.springs.iter().map(|s| Footprint::Circle {
            center: s.center,
            radius: s.radius,
        });
        self.water.iter().copied().chain(springs)
    }

    /// Whether feet at `p`, `y` up, are in water, not on a deck over it.
    pub fn in_water(&self, p: Vec2, y: f32) -> bool {
        y <= STEP_UP && self.water_near(p, y, 0.0).is_some()
    }

    /// Whether feet at `p`, `y` up, are close enough to water to drink.
    pub fn by_water(&self, p: Vec2, y: f32) -> bool {
        y <= STEP_UP
            && self
                .pools()
                .any(|w| w.distance(p) <= crate::rules::DRINK_REACH)
    }

    /// Water under or within `by` of feet at `p`, unless something they
    /// could stand on, `y` up, lies between.
    pub(crate) fn water_near(&self, p: Vec2, y: f32, by: f32) -> Option<Footprint> {
        let w = self.pools().find(|w| w.distance(p) <= by)?;
        let decked = self
            .solids_near(p)
            .any(|s| s.height > 0.0 && s.height <= y + STEP_UP && s.shape.distance(p) < RADIUS);
        (!decked).then_some(w)
    }

    /// Whether `p` on the ground is on a deck low enough to step onto.
    pub(crate) fn decked(&self, p: Vec2) -> bool {
        self.solids_near(p)
            .any(|s| s.height > 0.0 && s.height <= STEP_UP && s.shape.distance(p) <= 0.0)
    }

    /// Whether nothing stands or hangs over `p`.
    fn open_sky(&self, p: Vec2) -> bool {
        self.solids_near(p)
            .all(|s| s.height <= 0.0 || s.shape.distance(p) > RADIUS)
    }

    /// Whether a level ray at height `y` from `a` reaches `b`. Solids no
    /// taller than `y` do not block.
    pub fn ray_clear(&self, a: Vec2, b: Vec2, y: f32) -> bool {
        self.ray_hit(Vec3::new(a.x, y, a.y), Vec3::new(b.x, y, b.y))
            .is_none()
    }
}

/// How many spawns a world of `kind` has: room for its biggest room.
pub fn spawns_for(kind: SceneKind) -> usize {
    if kind.big() { BIG_SPAWNS } else { SPAWNS }
}

/// Spawns in a world big enough for `rules::MAX_BIG_BOTS` bots.
pub const BIG_SPAWNS: usize = 48;

fn square() -> Aabb2 {
    Aabb2::centered(Vec2::ZERO, Vec2::new(HALF_EXTENT, HALF_EXTENT))
}

/// The world and how many seeds it tried.
pub(crate) fn generate_counted(kind: SceneKind, seed: u64) -> (World, u64) {
    let mut best: Option<(f32, World)> = None;
    for attempt in 0..MAX_ATTEMPTS {
        let mut rng = Rng::new(seed.wrapping_add(attempt));
        let mut b = Builder::new(&mut rng);
        match kind {
            SceneKind::Park => park::build(&mut b),
            SceneKind::City => city::build(&mut b),
            SceneKind::Kitchen => kitchen::build(&mut b),
            SceneKind::Carnival => carnival::build(&mut b),
            SceneKind::Forest => forest::build(&mut b),
            SceneKind::River => river::build(&mut b),
            SceneKind::Arena => arena::build(&mut b),
            SceneKind::Royale => royale::build(&mut b),
            SceneKind::Warfront => warfront::build(&mut b),
            SceneKind::Cornucopia => cornucopia::build(&mut b),
            SceneKind::LivingRoom => living_room::build(&mut b),
            SceneKind::Sydney => sydney::build(&mut b),
        }
        let (bounds, solids, props, pads, water, camps, pedestals) = (
            b.bounds,
            b.solids,
            b.props,
            b.pads,
            b.water,
            b.camps,
            b.pedestals,
        );
        let rung = pedestals.len();
        let mut world = World {
            kind,
            bounds,
            solids,
            props,
            spawns: Vec::new(),
            pads,
            springs: Vec::new(),
            food: Vec::new(),
            flasks: Vec::new(),
            ceiling: 0.0,
            racks: Vec::new(),
            water,
            pedestals: Vec::new(),
            near: Nearby::default(),
        };
        world.ceiling = ceiling(&world);
        let grid = NavGrid::new(&world);
        let connected = grid.connectivity();
        let middle = Aabb2::centered(
            bounds.center(),
            (bounds.max - bounds.min) * (0.5 * SPAWN_SPREAD),
        );
        world.spawns = grid.spawns(&mut rng, spawns_for(kind), &camps, |p| {
            world.open_sky(p) && (!camps.is_empty() || middle.contains(p))
        });
        world.pedestals = whole_ring(pedestals, |p| grid.in_largest(p));
        match kind {
            SceneKind::Cornucopia => cornucopia::stock(&mut world, &grid, &mut rng),
            _ => supplies(&mut world, &grid, &mut rng),
        }
        let central = world.food.iter().take(CENTRAL_FOOD).count();
        // Once more with the springs in, which no one walks through.
        let connected = connected.min(NavGrid::new(&world).connectivity());
        if connected >= MIN_CONNECTED
            && world.spawns.len() == spawns_for(kind)
            && world.pedestals.len() == rung
            && !world.springs.is_empty()
            && central == CENTRAL_FOOD
        {
            return (world, attempt + 1);
        }
        if best.as_ref().is_none_or(|(c, _)| connected > *c) {
            best = Some((connected, world));
        }
    }
    let (_, world) = best.expect("MAX_ATTEMPTS > 0");
    (world, MAX_ATTEMPTS)
}

/// The pedestals if `reachable` holds for every one, else none, so the
/// countdown falls back to the spawns. A ring short of a pedestal would leave
/// a player seated off one, and stepping off one is fatal.
fn whole_ring(ring: Vec<Vec2>, reachable: impl Fn(Vec2) -> bool) -> Vec<Vec2> {
    if ring.iter().all(|&p| reachable(p)) {
        ring
    } else {
        Vec::new()
    }
}

/// The highest place feet can reach inside the play area, plus `HEADROOM`.
fn ceiling(world: &World) -> f32 {
    let tops = world
        .solids
        .iter()
        .filter(|s| world.bounds.contains(s.shape.bounds().center()))
        .map(|s| s.height);
    let apexes = world
        .pads
        .iter()
        .map(|d| d.y + d.boost * d.boost / (2.0 * GRAVITY));
    tops.chain(apexes).fold(0.0, f32::max) + HEADROOM
}

/// Places the springs, each drawn as a pool, the food spots, a flask of
/// each potion, and the weapon racks, on open reachable ground clear of spawns and
/// pads.
fn supplies(world: &mut World, grid: &NavGrid, rng: &mut Rng) {
    let safe = crate::rules::zone(world, 1.0);
    let near_middle = Zone {
        half: safe.half * SPRING_SPREAD,
        ..safe
    };
    let dry = |p: Vec2, r: f32| world.water.iter().all(|w| w.distance(p) > r);
    let clear_of = |p: Vec2, r: f32| {
        dry(p, r)
            && world.spawns.iter().all(|s| s.distance(p) > r + 0.5)
            && world
                .pads
                .iter()
                .all(|d| d.center.distance(p) > d.radius + r)
    };
    let open: Vec<Vec2> = grid
        .reachable()
        // Room to walk all the way round.
        .filter(|&i| grid.cover(i, 4) == 0)
        .map(|i| grid.center(i))
        .filter(|&p| near_middle.covers(p, 0.0) && clear_of(p, SPRING_RADIUS))
        .collect();
    let n = 2 + rng.below(2);
    world.springs = nav::spread(rng, &open, n, &[])
        .into_iter()
        .map(|center| Spring {
            center,
            radius: SPRING_RADIUS,
        })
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
    let springs = &world.springs;
    let ground: Vec<Vec2> = grid
        .reachable()
        .map(|i| grid.center(i))
        .filter(|&p| {
            clear_of(p, 0.3)
                && springs
                    .iter()
                    .all(|s| s.center.distance(p) > s.radius + 0.5)
        })
        .collect();
    let central: Vec<Vec2> = ground
        .iter()
        .copied()
        .filter(|&p| safe.covers(p, 1.0))
        .collect();
    let mut food = nav::spread(rng, &central, CENTRAL_FOOD, &[]);
    let rest = nav::spread(rng, &ground, FOOD_SPOTS.min(MAX_FOOD) - food.len(), &food);
    food.extend(rest);
    let flasks = nav::spread(rng, &ground, MAX_FLASKS, &food);
    let taken: Vec<Vec2> = food.iter().chain(&flasks).copied().collect();
    let mut kinds = RACKS;
    for i in (1..kinds.len()).rev() {
        kinds.swap(i, rng.below(i + 1));
    }
    world.racks = nav::spread(rng, &ground, MAX_RACKS, &taken)
        .into_iter()
        .zip(kinds)
        .map(|(p, weapon)| Rack {
            at: Vec3::new(p.x, 0.0, p.y),
            weapon,
        })
        .collect();
    world.flasks = flasks
        .into_iter()
        .zip(Potion::ALL)
        .map(|(p, potion)| Flask {
            at: Vec3::new(p.x, 0.0, p.y),
            potion,
        })
        .collect();
    let menu = Dish::menu(world.kind);
    world.food = food
        .into_iter()
        .map(|p| Food {
            at: Vec3::new(p.x, 0.0, p.y),
            dish: menu[rng.below(menu.len())],
        })
        .collect();
}

/// Half a bridge's width, how far it runs onto each bank, and how high its
/// deck is: low enough to step onto.
const SPAN: f32 = 1.3;
const LANDING: f32 = 1.2;
const PLANKS: f32 = 0.2;

/// The near and far edge, along y, of water made of circles, across a
/// bridge about `x`: wide enough that the ground beside a landing is dry.
fn banks(water: &[(Vec2, f32)], x: f32) -> Option<(f32, f32)> {
    water
        .iter()
        .filter_map(|&(c, r)| {
            let off = ((c.x - x).abs() - SPAN - LANDING).max(0.0);
            (off < r).then(|| (c.y, (r * r - off * off).sqrt()))
        })
        .map(|(y, half)| (y - half, y + half))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// Accumulates matching props and solids, and keeps placements apart.
struct Builder<'a> {
    rng: &'a mut Rng,
    /// The play area. The square unless a scene sets its own before placing
    /// anything.
    bounds: Aabb2,
    solids: Vec<Solid>,
    props: Vec<Prop>,
    pads: Vec<Pad>,
    /// Regions nothing may be placed in, such as doorways.
    keep_out: Vec<Aabb2>,
    /// `solids[..structure]` are walls. Furniture may sit flush against them.
    structure: usize,
    water: Vec<Footprint>,
    /// Where the spawns lie, shared out evenly, when a scene has sides.
    /// Empty for anywhere.
    camps: Vec<Aabb2>,
    /// Where a countdown stands its players, when a scene sets them out.
    pedestals: Vec<Vec2>,
}

impl<'a> Builder<'a> {
    fn new(rng: &'a mut Rng) -> Builder<'a> {
        Builder {
            rng,
            bounds: square(),
            solids: Vec::new(),
            props: Vec::new(),
            pads: Vec::new(),
            keep_out: Vec::new(),
            structure: 0,
            water: Vec::new(),
            camps: Vec::new(),
            pedestals: Vec::new(),
        }
    }

    /// A low plank bridge the long way of `deck`, with a post-and-rail
    /// fence down both sides, drawn only: the water already stops anyone
    /// stepping off. Keeps other things off it and its landings.
    fn bridge(&mut self, deck: Aabb2, planks: Paint, posts: Paint) {
        self.platform(Shape::Box, deck, PLANKS / 2.0, PLANKS, planks);
        let (c, half) = (deck.center(), (deck.max - deck.min) * 0.5);
        let along_x = half.x > half.y;
        // From along and across the bridge to the ground.
        let turn = |along: f32, across: f32| {
            if along_x {
                Vec2::new(along, across)
            } else {
                Vec2::new(across, along)
            }
        };
        let long = half.x.max(half.y) - 0.08;
        let n = long.ceil().max(1.0) as usize;
        for side in [-1.0, 1.0] {
            let edge = side * (half.x.min(half.y) - 0.08);
            for i in 0..=n {
                let at = c + turn(long * (2.0 * i as f32 / n as f32 - 1.0), edge);
                let size = Vec3::new(0.12, 0.9, 0.12);
                self.deco(Shape::Box, Vec3::new(at.x, 0.65, at.y), size, posts);
            }
            let (at, rail) = (c + turn(0.0, edge), turn(2.0 * long, 0.07));
            for y in [0.6, 1.0] {
                let size = Vec3::new(rail.x, 0.07, rail.y);
                self.deco(Shape::Box, Vec3::new(at.x, y, at.y), size, planks);
            }
        }
        self.keep_out.push(deck.grow(1.5));
    }

    /// Marks every solid so far as a wall.
    fn structural(&mut self) {
        self.structure = self.solids.len();
    }

    /// A box that blocks, drawn from the ground to `height`.
    fn block(&mut self, b: Aabb2, height: f32, paint: Paint) {
        let c = b.center();
        self.solids.push(Solid::ground(Footprint::Aabb(b), height));
        self.props.push(Prop {
            shape: Shape::Box,
            center: Vec3::new(c.x, height / 2.0, c.y),
            size: Vec3::new(b.max.x - b.min.x, height, b.max.y - b.min.y),
            color: paint.color,
            material: paint.material,
            yaw: 0.0,
        });
    }

    /// A cylinder that blocks, drawn from the ground to `height`.
    fn pillar(&mut self, center: Vec2, radius: f32, height: f32, paint: Paint) {
        self.solids
            .push(Solid::ground(Footprint::Circle { center, radius }, height));
        self.props.push(Prop {
            shape: Shape::Cylinder,
            center: Vec3::new(center.x, height / 2.0, center.y),
            size: Vec3::new(radius * 2.0, height, radius * 2.0),
            color: paint.color,
            material: paint.material,
            yaw: 0.0,
        });
    }

    /// A box that blocks from `y0` to `y1`, drawn there: a table top, a
    /// shelf, a tree canopy. Avatars walk under it if `y0` clears their heads.
    fn platform(&mut self, shape: Shape, b: Aabb2, y0: f32, y1: f32, paint: Paint) {
        let c = b.center();
        let footprint = match shape {
            Shape::Box | Shape::Rounded | Shape::Prism | Shape::Shell | Shape::BridgeArch => {
                Footprint::Aabb(b)
            }
            Shape::Cylinder | Shape::Cone | Shape::Sphere | Shape::Blob | Shape::Fir => {
                Footprint::Circle {
                    center: c,
                    radius: (b.max.x - b.min.x) / 2.0,
                }
            }
        };
        self.solids.push(Solid {
            shape: footprint,
            height: y1,
            base: y0,
        });
        self.deco(
            shape,
            Vec3::new(c.x, (y0 + y1) / 2.0, c.y),
            Vec3::new(b.max.x - b.min.x, y1 - y0, b.max.y - b.min.y),
            paint,
        );
    }

    /// A launch pad on the surface at `y` that throws feet `apex` above it.
    /// Keeps other things off it.
    fn pad(&mut self, center: Vec2, y: f32, apex: f32) {
        self.pads.push(Pad {
            center,
            radius: PAD_RADIUS,
            y,
            boost: launch_speed(apex),
        });
        self.keep_out
            .push(Aabb2::centered(center, Vec2::new(PAD_RADIUS, PAD_RADIUS)));
    }

    /// A ground pad beside each of up to `n` of the tallest solids in
    /// `candidates`, each throwing high enough to land on top of its solid.
    fn pads_by(&mut self, n: usize, candidates: std::ops::Range<usize>) {
        let mut tall: Vec<usize> = candidates.filter(|&i| i >= self.structure).collect();
        tall.sort_by(|&a, &b| self.solids[b].height.total_cmp(&self.solids[a].height));
        let mut placed = 0;
        for i in tall {
            if placed == n {
                break;
            }
            let s = self.solids[i];
            let half = Vec2::new(PAD_RADIUS, PAD_RADIUS);
            let b = s.shape.bounds();
            let c = b.center();
            let off = PAD_RADIUS + PAD_GAP;
            let sides = [
                Vec2::new(c.x, b.min.y - off),
                Vec2::new(c.x, b.max.y + off),
                Vec2::new(b.min.x - off, c.y),
                Vec2::new(b.max.x + off, c.y),
            ];
            let start = self.rng.below(sides.len());
            let spot = (0..sides.len())
                .map(|k| sides[(start + k) % sides.len()])
                .find(|&p| self.fits(Aabb2::centered(p, half), 0.3));
            if let Some(p) = spot {
                self.pad(p, 0.0, s.height + PAD_CLEARANCE);
                placed += 1;
            }
        }
    }

    /// Blocks without a prop of its own. The caller draws it in parts.
    fn solid(&mut self, shape: Footprint, height: f32) {
        self.solids.push(Solid::ground(shape, height));
    }

    /// Drawn only. Canopies, roofs, shelves above head height.
    fn deco(&mut self, shape: Shape, center: Vec3, size: Vec3, paint: Paint) {
        self.turned(shape, center, size, 0.0, paint);
    }

    /// Drawn only, turned about Y by `yaw`.
    fn turned(&mut self, shape: Shape, center: Vec3, size: Vec3, yaw: f32, paint: Paint) {
        self.props.push(Prop {
            shape,
            center,
            size,
            color: paint.color,
            material: paint.material,
            yaw,
        });
    }

    /// Whether `b` lies inside the play area, clear of walls and keep-out
    /// regions, and at least `gap` from every other solid.
    fn fits(&self, b: Aabb2, gap: f32) -> bool {
        let area = self.bounds;
        let grown = b.grow(gap);
        let (walls, rest) = self.solids.split_at(self.structure);
        area.contains(b.min)
            && area.contains(b.max)
            && !self.keep_out.iter().any(|k| k.overlaps(&b))
            && !walls.iter().any(|s| s.shape.bounds().overlaps(&b))
            && !rest.iter().any(|s| s.shape.bounds().overlaps(&grown))
    }

    /// A random center in `region` where a box of `half` extents fits.
    fn place(&mut self, region: Aabb2, half: Vec2, gap: f32) -> Option<Vec2> {
        for _ in 0..40 {
            let c = Vec2::new(
                self.rng.range(region.min.x + half.x, region.max.x - half.x),
                self.rng.range(region.min.y + half.y, region.max.y - half.y),
            );
            if self.fits(Aabb2::centered(c, half), gap) {
                return Some(c);
            }
        }
        None
    }

    /// Half extents of a `long` by `thick` box, turned along x or y at random.
    fn oriented(&mut self, long: f32, thick: f32) -> Vec2 {
        if self.rng.chance(0.5) {
            Vec2::new(long / 2.0, thick / 2.0)
        } else {
            Vec2::new(thick / 2.0, long / 2.0)
        }
    }

    fn count(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.rng.below(hi - lo + 1)
    }

    /// Between `lo` and `hi` for each `DENSITY_SIDE` square of the play
    /// area, so scattered cover keeps its density on any size of world.
    fn dense(&mut self, lo: usize, hi: usize) -> usize {
        let span = self.bounds.max - self.bounds.min;
        let squares = span.x * span.y / (DENSITY_SIDE * DENSITY_SIDE);
        let scaled = |n: usize| (n as f32 * squares).round() as usize;
        self.count(scaled(lo), scaled(hi))
    }

    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.rng.below(xs.len())]
    }

    /// Walls just outside the play area, so the camera and sight stop there.
    fn perimeter(&mut self, height: f32, paint: Paint) {
        let (lo, hi, t) = (self.bounds.min, self.bounds.max, 0.5);
        for b in [
            Aabb2 {
                min: Vec2::new(lo.x - t, lo.y - t),
                max: Vec2::new(hi.x + t, lo.y),
            },
            Aabb2 {
                min: Vec2::new(lo.x - t, hi.y),
                max: Vec2::new(hi.x + t, hi.y + t),
            },
            Aabb2 {
                min: Vec2::new(lo.x - t, lo.y),
                max: Vec2::new(lo.x, hi.y),
            },
            Aabb2 {
                min: Vec2::new(hi.x, lo.y),
                max: Vec2::new(hi.x + t, hi.y),
            },
        ] {
            self.block(b, height, paint);
        }
        self.structural();
    }
}

#[cfg(test)]
mod tests {
    /// `n` seeds of a small world, a tenth as many of the big one, which
    /// takes far longer to build unoptimised.
    fn seeds(kind: SceneKind, n: u64) -> u64 {
        if spawns_for(kind) > SPAWNS { n / 10 } else { n }
    }
    use super::*;
    use crate::physics::blocks;

    #[test]
    fn solids_near_finds_every_solid_within_reach_in_order_and_notices_new_ones() {
        let mut world = World::generate(SceneKind::City, 3);
        let mut rng = Rng::new(9);
        let span = world.bounds.max - world.bounds.min;
        for _ in 0..400 {
            let p = world.bounds.min
                + Vec2::new(rng.range(-0.1, 1.1) * span.x, rng.range(-0.1, 1.1) * span.y);
            let near: Vec<&Solid> = world.solids_near(p).collect();
            let within: Vec<&Solid> = world
                .solids
                .iter()
                .filter(|s| s.shape.distance(p) <= NEAR)
                .collect();
            let kept: Vec<&Solid> = near
                .iter()
                .copied()
                .filter(|s| s.shape.distance(p) <= NEAR)
                .collect();
            assert_eq!(kept, within, "at {p:?}");
            let order: Vec<usize> = near
                .iter()
                .filter_map(|n| world.solids.iter().position(|s| std::ptr::eq(s, *n)))
                .collect();
            assert!(order.windows(2).all(|w| w[0] < w[1]), "in order at {p:?}");
        }
        // A solid added after the grid is built is still found.
        let p = Vec2::new(1.0, 1.0);
        world.solids_near(p).count();
        world.solids.push(Solid::ground(
            Footprint::Circle {
                center: p,
                radius: 0.5,
            },
            1.0,
        ));
        assert!(world.solids_near(p).any(|s| s.shape.distance(p) == 0.0));
    }

    #[test]
    fn a_pedestal_ring_short_of_one_is_dropped_whole() {
        let ring = vec![Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0)];
        assert_eq!(whole_ring(ring.clone(), |_| true), ring);
        assert_eq!(whole_ring(ring, |p| p.x > 0.0), Vec::new());
    }

    #[test]
    fn dense_cover_grows_with_the_play_area() {
        let mut rng = Rng::new(1);
        let mut b = Builder::new(&mut rng);
        b.bounds = Aabb2::centered(Vec2::ZERO, Vec2::new(20.0, 20.0));
        assert_eq!(b.dense(4, 4), 4);
        b.bounds = Aabb2::centered(Vec2::ZERO, Vec2::new(60.0, 60.0));
        assert_eq!(b.dense(4, 4), 36, "nine times the ground");
        for _ in 0..50 {
            let n = b.dense(2, 3);
            assert!((18..=27).contains(&n), "{n}");
        }
        b.bounds = Aabb2::centered(Vec2::ZERO, Vec2::new(60.0, 20.0));
        assert_eq!(b.dense(4, 4), 12, "three times the ground");
    }

    #[test]
    fn the_square_maps_are_120_m_across_with_cover_in_every_40_m_square() {
        let square = [
            SceneKind::Park,
            SceneKind::City,
            SceneKind::Kitchen,
            SceneKind::Carnival,
            SceneKind::Forest,
            SceneKind::Arena,
            SceneKind::LivingRoom,
        ];
        for kind in square {
            for seed in 0..3 {
                let w = World::generate(kind, seed);
                assert_eq!(w.bounds, Aabb2::centered(Vec2::ZERO, Vec2::new(60.0, 60.0)));
                for i in 0..3 {
                    for j in 0..3 {
                        let min = w.bounds.min + Vec2::new(i as f32, j as f32) * 40.0;
                        let tile = Aabb2 {
                            min,
                            max: min + Vec2::new(40.0, 40.0),
                        };
                        let cover = w
                            .solids
                            .iter()
                            .filter(|s| tile.contains(s.shape.bounds().center()))
                            .count();
                        assert!(cover >= 12, "{kind:?} {seed}: {cover} in {tile:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_world_navigates_spawns_and_zones_across_its_whole_length() {
        let mut rng = Rng::new(5);
        let mut b = Builder::new(&mut rng);
        b.bounds = Aabb2 {
            min: Vec2::new(-60.0, -15.0),
            max: Vec2::new(70.0, 15.0),
        };
        b.perimeter(2.0, paint([1, 2, 3], Material::Plain));
        let mut world = World::open(SceneKind::Park);
        world.bounds = b.bounds;
        world.solids = b.solids;
        let grid = NavGrid::new(&world);
        assert!(grid.connectivity() > 0.99);
        let (west, east) = (Vec2::new(-58.0, 13.0), Vec2::new(68.0, -13.0));
        assert!(grid.in_largest(west) && grid.in_largest(east));
        let goal = grid.cell(east).expect("east is on the grid");
        let path = grid.path(west, goal).expect("end to end");
        assert!(path.last().is_some_and(|p| p.distance(east) < 0.5));
        let spawns = grid.spawns(&mut Rng::new(1), SPAWNS, &[], |_| true);
        assert_eq!(spawns.len(), SPAWNS);
        let xs = spawns.iter().map(|p| p.x);
        let (lo, hi) = xs.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
        assert!(lo < -50.0 && hi > 60.0, "spread end to end: {lo}..{hi}");
        let whole = crate::rules::zone(&world, 0.0);
        assert_eq!(whole.center, Vec2::new(5.0, 0.0));
        assert_eq!(whole.half, Vec2::new(65.0, 15.0));
        let last = crate::rules::zone(&world, 1.0);
        assert!(last.covers(Vec2::new(5.0, 0.0), 1.0) && !last.covers(west, 0.0));
    }

    #[test]
    fn every_kind_is_deterministic_connected_and_spawnable_across_200_seeds() {
        for kind in SceneKind::ALL {
            let mut worst_attempts = 0;
            for seed in 0..seeds(kind, 200) {
                let (world, attempts) = generate_counted(kind, seed);
                worst_attempts = worst_attempts.max(attempts);
                assert!(
                    attempts < MAX_ATTEMPTS,
                    "{kind:?} seed {seed} never connected"
                );
                assert_eq!(world, World::generate(kind, seed), "{kind:?} seed {seed}");

                let grid = NavGrid::new(&world);
                assert!(
                    grid.connectivity() >= MIN_CONNECTED,
                    "{kind:?} seed {seed}: {}",
                    grid.connectivity()
                );
                assert_eq!(world.spawns.len(), spawns_for(kind));
                for (i, s) in world.spawns.iter().enumerate() {
                    assert!(grid.in_largest(*s), "{kind:?} {seed} spawn {i} reachable");
                    assert!(
                        world
                            .solids
                            .iter()
                            .filter(|x| blocks(x, 0.0))
                            .all(|x| x.shape.distance(*s) > RADIUS),
                        "{kind:?} {seed} spawn {i} clear"
                    );
                }
            }
            assert!(
                worst_attempts <= 4,
                "{kind:?} needed {worst_attempts} attempts"
            );
        }
    }

    #[test]
    fn spawns_are_spread_and_the_seekers_is_far_from_every_other() {
        for kind in SceneKind::ALL {
            for seed in 0..seeds(kind, 100) {
                let s = World::generate(kind, seed).spawns;
                for i in 0..s.len() {
                    for j in i + 1..s.len() {
                        let d = s[i].distance(s[j]);
                        let want = if i == 0 { 8.0 } else { 6.0 };
                        assert!(d >= want, "{kind:?} seed {seed}: spawns {i}-{j} {d}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_world_has_pads_that_reach_the_top_of_what_they_stand_by() {
        for kind in SceneKind::ALL {
            for seed in 0..seeds(kind, 60) {
                let w = World::generate(kind, seed);
                assert!(w.pads.len() >= 3, "{kind:?} {seed}: {} pads", w.pads.len());
                for d in &w.pads {
                    assert!(
                        w.solids
                            .iter()
                            .filter(|s| blocks(s, d.y))
                            .all(|s| s.shape.distance(d.center) >= d.radius),
                        "{kind:?} {seed}: pad at {:?} is clear",
                        d.center
                    );
                    let apex = d.y + d.boost * d.boost / (2.0 * GRAVITY);
                    let beside = w
                        .solids
                        .iter()
                        .filter(|s| s.shape.distance(d.center) < d.radius + 1.0)
                        .map(|s| s.height)
                        .fold(0.0, f32::max);
                    assert!(beside > d.y, "{kind:?} {seed}: pad stands by something");
                    assert!(
                        apex > beside + 1.0,
                        "{kind:?} {seed}: apex {apex} over {beside}"
                    );
                }
                for s in &w.spawns {
                    assert!(
                        w.pads.iter().all(|d| d.center.distance(*s) > d.radius),
                        "{kind:?} {seed}: spawn {s:?} on a pad"
                    );
                }
            }
        }
    }

    #[test]
    fn every_world_has_water_and_food_safe_from_the_final_zone() {
        let stocks_itself = |kind: &SceneKind| *kind == SceneKind::Cornucopia;
        for kind in SceneKind::ALL.into_iter().filter(|k| !stocks_itself(k)) {
            for seed in 0..seeds(kind, 100) {
                let w = World::generate(kind, seed);
                let safe = crate::rules::zone(&w, 1.0);
                let grid = NavGrid::new(&w);
                assert!(
                    (2..=3).contains(&w.springs.len()),
                    "{kind:?} {seed}: {} springs",
                    w.springs.len()
                );
                for s in &w.springs {
                    assert!(
                        safe.covers(s.center, s.radius),
                        "{kind:?} {seed}: spring {s:?} in the final zone"
                    );
                    for k in 0..8 {
                        let way = crate::geom::facing(k as f32 * std::f32::consts::FRAC_PI_4);
                        let bank = s.center + way * (s.radius + 0.7);
                        assert!(
                            grid.in_largest(bank),
                            "{kind:?} {seed}: spring reached from every side"
                        );
                    }
                    assert!(
                        w.solids
                            .iter()
                            .filter(|x| blocks(x, 0.0))
                            .all(|x| x.shape.distance(s.center) > s.radius),
                        "{kind:?} {seed}: spring {s:?} clear of solids"
                    );
                    assert!(
                        w.pads
                            .iter()
                            .all(|d| d.center.distance(s.center) > d.radius + s.radius),
                        "{kind:?} {seed}: spring clear of pads"
                    );
                }
                assert_eq!(w.food.len(), FOOD_SPOTS, "{kind:?} {seed}");
                let central = w.food[..CENTRAL_FOOD]
                    .iter()
                    .filter(|f| safe.covers(Vec2::new(f.at.x, f.at.z), 0.0))
                    .count();
                assert_eq!(central, CENTRAL_FOOD, "{kind:?} {seed}: central food");
                for f in &w.food {
                    assert!(
                        grid.in_largest(Vec2::new(f.at.x, f.at.z)),
                        "{kind:?} {seed}: food {f:?} reachable"
                    );
                    assert!(
                        Dish::menu(kind).contains(&f.dish),
                        "{kind:?} {seed}: food {f:?} reachable"
                    );
                }
                let highest = w
                    .solids
                    .iter()
                    .filter(|s| w.bounds.contains(s.shape.bounds().center()))
                    .map(|s| s.height)
                    .fold(0.0, f32::max);
                assert!(
                    w.ceiling > highest,
                    "{kind:?} {seed}: ceiling over every top"
                );
            }
        }
    }

    #[test]
    fn every_world_racks_every_weapon_on_reachable_ground_away_from_food_and_flasks() {
        let mut orders = std::collections::BTreeSet::new();
        for kind in SceneKind::ALL {
            for seed in 0..seeds(kind, 50) {
                let w = World::generate(kind, seed);
                let grid = NavGrid::new(&w);
                assert_eq!(w.racks.len(), MAX_RACKS, "{kind:?} {seed}");
                let mut held: Vec<Weapon> = w.racks.iter().map(|r| r.weapon).collect();
                orders.insert(held.clone());
                held.sort();
                assert_eq!(held, RACKS, "{kind:?} {seed}: every kind, daggers twice");
                let flat = |v: Vec3| Vec2::new(v.x, v.z);
                for (i, r) in w.racks.iter().enumerate() {
                    let b = r.at;
                    assert!(grid.in_largest(flat(b)), "{kind:?} {seed}: rack reachable");
                    let others = w
                        .food
                        .iter()
                        .map(|f| f.at)
                        .chain(w.flasks.iter().map(|f| f.at))
                        .chain(w.racks.iter().take(i).map(|r| r.at));
                    for o in others {
                        assert!(
                            flat(o).distance(flat(b)) > 1.0,
                            "{kind:?} {seed}: rack {b:?} on top of {o:?}"
                        );
                    }
                }
                assert_eq!(w.racks, World::generate(kind, seed).racks, "deterministic");
            }
        }
        assert!(orders.len() > 10, "the seed shuffles which kind lies where");
    }

    #[test]
    fn kinds_and_seeds_produce_different_scenes() {
        let park = World::generate(SceneKind::Park, 1);
        assert_ne!(park, World::generate(SceneKind::Park, 2));
        assert_ne!(park.solids, World::generate(SceneKind::City, 1).solids);
        for kind in SceneKind::ALL {
            let w = World::generate(kind, 3);
            assert!(w.solids.len() > 10, "{kind:?} has obstacles");
            assert!(w.props.len() >= w.solids.len(), "every solid is drawn");
        }
    }

    #[test]
    fn no_jump_pad_or_potion_ever_reaches_the_zones_ceiling() {
        use crate::physics::JUMP_APEX;
        use crate::rules::{DROP_HEIGHT, LEAP_HEIGHT};
        for kind in SceneKind::ALL {
            let w = World::generate(kind, 5);
            let last = crate::rules::zone(&w, 1.0).ceiling;
            let inside = |s: &&Solid| w.bounds.contains(s.shape.bounds().center());
            let tops = w.solids.iter().filter(inside).map(|s| s.height);
            let highest = tops.fold(DROP_HEIGHT, f32::max) + JUMP_APEX * LEAP_HEIGHT;
            let thrown = w
                .pads
                .iter()
                .map(|d| d.y + d.boost * d.boost / (2.0 * GRAVITY))
                .fold(0.0, f32::max);
            let room = last - highest.max(thrown);
            assert!(room > 20.0, "{kind:?}: {room} to spare under {last}");
            assert!(w.within_limits(), "{kind:?}");
        }
    }

    #[test]
    fn spawns_lie_in_the_middle_under_open_sky_and_off_the_water() {
        for kind in SceneKind::ALL {
            let w = World::generate(kind, 5);
            let half = (w.bounds.max - w.bounds.min) * 0.5;
            for s in &w.spawns {
                assert!(w.open_sky(*s), "{kind:?}: {s:?}");
                assert!(w.pools().all(|p| p.distance(*s) > 0.0), "{kind:?}");
                let off = (*s - w.bounds.center()).abs();
                assert!(
                    kind == SceneKind::Warfront || off.x <= half.x * 0.5 && off.y <= half.y * 0.5,
                    "{kind:?}: {s:?}"
                );
            }
        }
    }
}
