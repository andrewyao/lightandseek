//! A kitchen seen by something the size of a beetle: 10 u to the metre,
//! so a 120 u play area is a 12 m square kitchen and an avatar stands
//! about 10 cm tall.
//!
//! Counters run round all four walls, broken by ranges under hoods, with
//! sinks under tall windows and wall cabinets above the rest. Fridges
//! fill two opposite corners. Islands, tables with chairs, and bins stand
//! about the floor, as many as its size holds, and the floor is littered
//! with things to hide behind and hop onto. Counters, islands, and tables
//! are a second level: launch pads on the floor throw you onto them, and
//! pads on the counters throw you onto the fridges and the wall cabinets.
//! Under every counter is a toe-kick slot just tall enough to crawl into.
//!
//! Each wall's run is laid out along the north wall and turned into
//! place, and the whole plan is then mirrored or turned by a random
//! symmetry of the square.

use super::{Aabb2, Builder, Footprint, Material, Paint, Shape, Vec2, Vec3, paint};

const WALL: Paint = paint([232, 224, 206], Material::Plaster);
const CABINET: Paint = paint([92, 128, 118], Material::Wood);
const STONE: Paint = paint([222, 220, 212], Material::Concrete);
const STEEL: Paint = paint([178, 182, 188], Material::Metal);
const DARK: Paint = paint([44, 44, 48], Material::Plain);
const GLASS: Paint = paint([168, 206, 228], Material::Plain);
const SKY: Paint = paint([196, 226, 246], Material::Plain);
const WOOD: Paint = paint([150, 100, 62], Material::Wood);
const LIGHT_WOOD: Paint = paint([196, 158, 112], Material::Wood);
const TILE: [Paint; 2] = [
    paint([236, 232, 224], Material::Tile),
    paint([96, 102, 112], Material::Tile),
];
const CERAMIC: [Paint; 3] = [
    paint([230, 96, 80], Material::Plain),
    paint([90, 140, 210], Material::Plain),
    paint([244, 240, 232], Material::Plain),
];
const CARDBOARD: Paint = paint([214, 170, 92], Material::Plain);
const SPONGE: Paint = paint([246, 214, 70], Material::Fabric);
const SCOURER: Paint = paint([60, 150, 80], Material::Fabric);
const SUGAR: Paint = paint([250, 250, 246], Material::Plain);
const BOOKS: [Paint; 3] = [
    paint([170, 60, 56], Material::Fabric),
    paint([52, 84, 140], Material::Fabric),
    paint([212, 180, 96], Material::Fabric),
];
const FRUIT: [Paint; 3] = [
    paint([214, 50, 40], Material::Plain),
    paint([250, 190, 40], Material::Plain),
    paint([120, 180, 60], Material::Plain),
];

pub(crate) const WALL_HEIGHT: f32 = 40.0;
/// Counter depth.
const DEPTH: f32 = 6.0;
/// The top of the counters and the island.
pub(crate) const COUNTER: f32 = 9.2;
/// The stone top's thickness.
const TOP: f32 = 0.6;
/// The toe-kick slot under every cabinet: this tall, and this deep.
pub(crate) const KICK: f32 = 1.2;
const KICK_DEPTH: f32 = 0.9;
pub(crate) const FRIDGE: f32 = 18.0;
/// Wall cabinets hang from here to `UPPER_TOP`, this deep.
const UPPER_BASE: f32 = 14.0;
pub(crate) const UPPER_TOP: f32 = 21.0;
const UPPER_DEPTH: f32 = 3.5;
const TABLE: f32 = 7.6;
const SEAT: f32 = 4.5;
/// How high above the floor the floor pads throw you, and the table's.
const FLOOR_PAD: f32 = COUNTER + 3.0;
const TABLE_PAD: f32 = TABLE + 2.5;
/// A fridge's and a range's width along the wall.
const FRIDGE_WIDE: f32 = 7.0;
const RANGE_WIDE: f32 = 7.0;

pub(super) fn build(b: &mut Builder) {
    b.perimeter(WALL_HEIGHT, WALL);
    let h = b.bounds.max.x;
    let sym = Sym::random(b);
    let k = &mut Kit { b, sym, turn: 0 };

    floor(k, h);
    baseboards(k, h);
    // Each wall's run is the north one turned a quarter more, so the four
    // pinwheel round the room and each corner belongs to one run. Fridges
    // stand in two opposite corners.
    for turn in 0..4 {
        k.turn = turn;
        wall_run(k, h, turn % 2 == 0);
    }
    k.turn = 0;

    let room = rect(
        -h + DEPTH + 3.0,
        -h + DEPTH + 3.0,
        h - DEPTH - 3.0,
        h - DEPTH - 3.0,
    );
    for _ in 0..k.b.dense(1, 1) {
        let Some(c) = k.scatter(room, Vec2::new(6.4, 3.4), 3.0) else {
            continue;
        };
        let island = Aabb2::centered(c, Vec2::new(6.0, 3.0));
        k.island(island);
        k.pad(
            Vec2::new(island.center().x - 3.0, island.max.y + 1.6),
            0.0,
            FLOOR_PAD,
        );
    }
    for _ in 0..k.b.dense(1, 1) {
        // The table, its chairs, and the pad beside it.
        let Some(c) = k.scatter(room, Vec2::new(9.0, 7.0), 1.5) else {
            continue;
        };
        let table = Aabb2::centered(c, Vec2::new(6.0, 4.0));
        k.table(table);
        k.pad(
            Vec2::new(table.max.x + 1.6, table.min.y + 1.0),
            0.0,
            TABLE_PAD,
        );
    }
    for _ in 0..k.b.dense(1, 1) {
        if let Some(c) = k.scatter(room, Vec2::new(1.6, 1.6), 1.5) {
            k.bin(c);
        }
    }
    for _ in 0..k.b.dense(1, 1) {
        clutter(k, room);
    }
}

/// Along the north wall from its west corner to `DEPTH` short of its east
/// one, where the next run begins: counters broken by ranges, a fridge at
/// the start if `fridge`, sinks under windows, wall cabinets over the rest,
/// and pads onto the counters and up from them.
fn wall_run(k: &mut Kit, h: f32, fridge: bool) {
    let (y0, y1) = (-h, -h + DEPTH);
    let end = h - DEPTH;
    let mut x = -h;
    if fridge {
        let r = rect(x, y0, x + FRIDGE_WIDE, y1);
        k.fridge(r);
        // On the counter beside the fridge, high enough for the fridge and
        // the wall cabinets alike.
        k.pad(
            Vec2::new(r.max.x + 1.4, y1 - 1.4),
            COUNTER,
            UPPER_TOP - COUNTER + 3.0,
        );
        x = r.max.x;
    }
    let mut by_fridge = fridge;
    loop {
        let long = k.range(10.0, 18.0);
        let last = x + long + RANGE_WIDE + 8.0 > end;
        let stop = if last { end } else { x + long };
        counter_run(k, x, stop, y0, by_fridge);
        by_fridge = false;
        if last {
            break;
        }
        k.stove(rect(stop, y0, stop + RANGE_WIDE, y1));
        x = stop + RANGE_WIDE;
    }
}

/// A counter from `x0` to `x1` along the north wall at `y0`: a sink under a
/// window or things on its top, wall cabinets over it unless a window is
/// there, and pads onto it and up from it. A counter `by_fridge` starts at
/// the fridge, whose pad serves its wall cabinets, so it has no sink and
/// no pad of its own up.
fn counter_run(k: &mut Kit, x0: f32, x1: f32, y0: f32, by_fridge: bool) {
    let r = rect(x0, y0, x1, y0 + DEPTH);
    k.counter(r);
    let mid = (x0 + x1) / 2.0;
    let front = r.max.y;
    // Clear of the run along the west wall, which in a square stands at
    // x = y0.
    let west = y0 + DEPTH + 2.5;
    k.pad(Vec2::new(mid.max(west), front + 1.6), 0.0, FLOOR_PAD);
    let top = y0 + DEPTH / 2.0;
    if !by_fridge && x1 - x0 >= 12.0 && k.b.rng.chance(0.5) {
        k.sink(Vec2::new(mid, top));
        k.window(mid, y0);
        return;
    }
    let lo = x0 + 1.0;
    k.uppers(rect(lo, y0, x1 - 1.0, y0 + UPPER_DEPTH));
    if !by_fridge && k.b.rng.chance(0.5) {
        k.pad(
            Vec2::new((lo + x1 - 1.0) / 2.0, front - 1.2),
            COUNTER,
            UPPER_TOP - COUNTER + 3.0,
        );
    }
    // Things along the back of the top, clear of the pads.
    let mut x = lo + 1.0;
    while x < x1 - 2.0 {
        let gap = if k.b.rng.chance(0.3) {
            let jar = k.pick(&CERAMIC);
            let tall = k.range(1.2, 2.2);
            k.raised_disc(Vec2::new(x, y0 + 1.0), 0.6, tall, jar);
            1.6
        } else if k.b.rng.chance(0.3) {
            k.raised(rect(x - 0.6, y0 + 0.6, x + 0.6, y0 + 1.8), 2.6, WOOD);
            1.8
        } else if k.b.rng.chance(0.3) {
            k.raised(rect(x - 1.5, y0 + 0.4, x + 1.5, y0 + 2.4), 2.2, STEEL);
            k.slab(
                rect(x - 1.0, y0 + 1.1, x + 1.0, y0 + 1.7),
                COUNTER + 2.2,
                COUNTER + 2.25,
                DARK,
            );
            3.6
        } else if k.b.rng.chance(0.3) && x + 4.0 < x1 - 2.0 {
            fruit_bowl(k, Vec2::new(x + 1.5, y0 + 1.8));
            4.5
        } else {
            1.4
        };
        x += gap;
    }
}

/// A bowl of fruit on the counter top at `c`.
fn fruit_bowl(k: &mut Kit, c: Vec2) {
    k.raised_disc(c, 1.5, 0.6, CERAMIC[1]);
    for (dx, dy) in [(-0.5, -0.3), (0.5, 0.0), (0.0, 0.6)] {
        let f = k.pick(&FRUIT);
        k.disc(c + Vec2::new(dx, dy), 0.45, COUNTER + 0.6, COUNTER + 1.3, f);
    }
}

/// Big checkered tiles.
fn floor(k: &mut Kit, h: f32) {
    k.slab(rect(-h, -h, h, h), 0.0, 0.02, TILE[0]);
    let cell = 6.0;
    let n = (2.0 * h / cell).ceil() as i32;
    for i in 0..n {
        for j in 0..n {
            if (i + j) % 2 == 0 {
                let (x, y) = (-h + i as f32 * cell, -h + j as f32 * cell);
                let t = rect(x, y, (x + cell).min(h), (y + cell).min(h));
                k.slab(t, 0.02, 0.03, TILE[1]);
            }
        }
    }
}

fn baseboards(k: &mut Kit, h: f32) {
    let board = paint([250, 248, 240], Material::Wood);
    for r in [
        rect(-h, -h, h, -h + 0.08),
        rect(-h, h - 0.08, h, h),
        rect(-h, -h, -h + 0.08, h),
        rect(h - 0.08, -h, h, h),
    ] {
        k.slab(r, 0.0, 1.0, board);
    }
}

/// Things on the floor of `room`: a fallen cereal box, a mug, a pet bowl,
/// a sponge, a spoon, a pile of cookbooks reached by a stair of sugar
/// cubes, and crumbs. Each lands somewhere clear, if it can.
fn clutter(k: &mut Kit, room: Aabb2) {
    if let Some(c) = k.scatter(room, Vec2::new(3.0, 1.0), 1.2) {
        k.block(Aabb2::centered(c, Vec2::new(3.0, 1.0)), 2.0, CARDBOARD);
        k.slab(
            Aabb2::centered(c + Vec2::new(0.6, 0.0), Vec2::new(1.4, 1.02)),
            0.6,
            1.4,
            CERAMIC[0],
        );
    }
    if let Some(c) = k.scatter(room, Vec2::new(0.8, 0.5), 1.2) {
        let mug = k.pick(&CERAMIC);
        k.pillar(c, 0.5, 1.0, mug);
        k.slab(
            Aabb2::centered(c + Vec2::new(0.6, 0.0), Vec2::new(0.12, 0.08)),
            0.25,
            0.75,
            mug,
        );
    }
    if let Some(c) = k.scatter(room, Vec2::new(1.1, 1.1), 1.2) {
        k.pillar(c, 1.1, 0.5, CERAMIC[1]);
    }
    if let Some(c) = k.scatter(room, Vec2::new(0.9, 0.6), 1.0) {
        k.block(Aabb2::centered(c, Vec2::new(0.9, 0.6)), 0.4, SPONGE);
        k.slab(Aabb2::centered(c, Vec2::new(0.9, 0.6)), 0.4, 0.55, SCOURER);
    }
    if let Some(c) = k.scatter(room, Vec2::new(2.2, 0.5), 1.0) {
        k.slab(Aabb2::centered(c, Vec2::new(1.4, 0.12)), 0.0, 0.1, STEEL);
        k.disc(c + Vec2::new(1.7, 0.0), 0.45, 0.0, 0.12, STEEL);
    }
    if let Some(c) = k.scatter(room, Vec2::new(3.5, 2.0), 1.2) {
        // Three cubes, each a jump higher than the last, up to the books.
        for (i, step) in [0.7, 1.4, 2.1].into_iter().enumerate() {
            let x = c.x - 3.5 + i as f32;
            k.block(rect(x, c.y - 0.5, x + 1.0, c.y + 0.5), step, SUGAR);
        }
        let books = rect(c.x - 0.5, c.y - 2.0, c.x + 3.5, c.y + 2.0);
        let mut y0 = 0.0;
        for (i, finish) in BOOKS.into_iter().enumerate() {
            let y1 = y0 + 0.7;
            k.slab(books.grow(-0.15 * i as f32), y0, y1, finish);
            y0 = y1;
        }
        k.b.solid(Footprint::Aabb(k.rect(books)), y0);
    }
    for _ in 0..12 {
        if let Some(c) = k.scatter(room, Vec2::new(0.2, 0.2), 0.5) {
            k.slab(
                Aabb2::centered(c, Vec2::new(0.15, 0.1)),
                0.0,
                0.12,
                CARDBOARD,
            );
        }
    }
}

/// One of the square's eight symmetries.
#[derive(Copy, Clone, Debug)]
struct Sym {
    swap: bool,
    flip_x: bool,
    flip_y: bool,
}

impl Sym {
    fn random(b: &mut Builder) -> Sym {
        let n = b.rng.below(8);
        Sym {
            swap: n & 1 != 0,
            flip_x: n & 2 != 0,
            flip_y: n & 4 != 0,
        }
    }

    fn pt(self, p: Vec2) -> Vec2 {
        let p = if self.swap { Vec2::new(p.y, p.x) } else { p };
        Vec2::new(
            if self.flip_x { -p.x } else { p.x },
            if self.flip_y { -p.y } else { p.y },
        )
    }
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Aabb2 {
    Aabb2 {
        min: Vec2::new(x0.min(x1), y0.min(y1)),
        max: Vec2::new(x0.max(x1), y0.max(y1)),
    }
}

/// Places furniture in plan coordinates, turned `turn` quarters
/// anticlockwise and then through the layout's symmetry.
struct Kit<'a, 'b> {
    b: &'a mut Builder<'b>,
    sym: Sym,
    turn: u8,
}

impl Kit<'_, '_> {
    fn pt(&self, p: Vec2) -> Vec2 {
        let turned = (0..self.turn).fold(p, |p, _| Vec2::new(-p.y, p.x));
        self.sym.pt(turned)
    }

    fn rect(&self, r: Aabb2) -> Aabb2 {
        let (a, b) = (self.pt(r.min), self.pt(r.max));
        rect(a.x, a.y, b.x, b.y)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        self.b.rng.range(lo, hi)
    }

    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        self.b.pick(xs)
    }

    fn block(&mut self, r: Aabb2, height: f32, paint: Paint) {
        self.b.block(self.rect(r), height, paint);
    }

    fn pillar(&mut self, c: Vec2, radius: f32, height: f32, paint: Paint) {
        self.b.pillar(self.pt(c), radius, height, paint);
    }

    /// A box that blocks from `y0` to `y1`.
    fn platform(&mut self, r: Aabb2, y0: f32, y1: f32, paint: Paint) {
        self.b.platform(Shape::Box, self.rect(r), y0, y1, paint);
    }

    /// A box standing on the counter top, `tall` high.
    fn raised(&mut self, r: Aabb2, tall: f32, paint: Paint) {
        self.platform(r, COUNTER, COUNTER + tall, paint);
    }

    /// A cylinder standing on the counter top, `tall` high.
    fn raised_disc(&mut self, c: Vec2, radius: f32, tall: f32, paint: Paint) {
        let r = Aabb2::centered(self.pt(c), Vec2::new(radius, radius));
        self.b
            .platform(Shape::Cylinder, r, COUNTER, COUNTER + tall, paint);
    }

    fn pad(&mut self, c: Vec2, y: f32, apex: f32) {
        self.b.pad(self.pt(c), y, apex);
    }

    /// A drawn box over `r` from `y0` to `y1`.
    fn slab(&mut self, r: Aabb2, y0: f32, y1: f32, paint: Paint) {
        let r = self.rect(r);
        let c = r.center();
        self.b.deco(
            Shape::Box,
            Vec3::new(c.x, (y0 + y1) / 2.0, c.y),
            Vec3::new(r.max.x - r.min.x, y1 - y0, r.max.y - r.min.y),
            paint,
        );
    }

    /// A drawn cylinder from `y0` to `y1`.
    fn disc(&mut self, c: Vec2, radius: f32, y0: f32, y1: f32, paint: Paint) {
        let c = self.pt(c);
        self.b.deco(
            Shape::Cylinder,
            Vec3::new(c.x, (y0 + y1) / 2.0, c.y),
            Vec3::new(radius * 2.0, y1 - y0, radius * 2.0),
            paint,
        );
    }

    /// A centre in `room` where a box of `half` extents stays `gap` from
    /// everything else, if one turns up.
    fn scatter(&mut self, room: Aabb2, half: Vec2, gap: f32) -> Option<Vec2> {
        for _ in 0..40 {
            let c = Vec2::new(
                self.range(room.min.x + half.x, room.max.x - half.x),
                self.range(room.min.y + half.y, room.max.y - half.y),
            );
            if self.b.fits(self.rect(Aabb2::centered(c, half)), gap) {
                return Some(c);
            }
        }
        None
    }

    /// A base cabinet over a plinth set back from its south front, under a
    /// stone top. Doors and handles on the face.
    fn counter(&mut self, r: Aabb2) {
        let plinth = rect(r.min.x, r.min.y, r.max.x, r.max.y - KICK_DEPTH);
        self.block(plinth, KICK, DARK);
        self.platform(r, KICK, COUNTER - TOP, CABINET);
        self.platform(r, COUNTER - TOP, COUNTER, STONE);
        self.fronts(r, KICK, COUNTER - TOP);
    }

    /// Door seams and handles every few units along a cabinet's south face.
    fn fronts(&mut self, r: Aabb2, y0: f32, y1: f32) {
        let (lo, hi) = (r.min.x, r.max.x);
        let doors = ((hi - lo) / 4.5).round().max(1.0) as i32;
        let w = (hi - lo) / doors as f32;
        let face = |s0: f32, s1: f32, out: f32| rect(s0, r.max.y, s1, r.max.y + out);
        for i in 0..doors {
            let a = lo + i as f32 * w;
            self.slab(face(a, a + 0.08, 0.04), y0, y1, DARK);
            let mid = a + w / 2.0;
            self.slab(face(mid - 0.8, mid + 0.8, 0.15), y1 - 1.2, y1 - 0.9, STEEL);
        }
    }

    /// A steel range in the run: burners, an oven door, and a hood above
    /// whose top can be stood on.
    fn stove(&mut self, r: Aabb2) {
        self.block(r, COUNTER, STEEL);
        let c = r.center();
        for (dx, dy) in [(-1.6, -1.2), (1.6, -1.2), (-1.6, 1.2), (1.6, 1.2)] {
            let at = Vec2::new(c.x + dx, c.y + dy);
            self.disc(at, 1.0, COUNTER, COUNTER + 0.15, DARK);
        }
        self.slab(
            rect(r.min.x + 0.6, r.max.y, r.max.x - 0.6, r.max.y + 0.06),
            1.0,
            6.5,
            DARK,
        );
        self.slab(
            rect(r.min.x + 1.0, r.max.y, r.max.x - 1.0, r.max.y + 0.3),
            6.9,
            7.3,
            STEEL,
        );
        self.platform(
            rect(r.min.x - 0.3, r.min.y, r.max.x + 0.3, r.min.y + 4.5),
            16.0,
            18.5,
            STEEL,
        );
        self.slab(
            rect(c.x - 1.5, r.min.y, c.x + 1.5, r.min.y + 2.5),
            18.5,
            WALL_HEIGHT,
            STEEL,
        );
    }

    /// A basin and a tall tap at `c` on the counter top.
    fn sink(&mut self, c: Vec2) {
        let basin = Aabb2::centered(c + Vec2::new(0.0, 0.4), Vec2::new(3.0, 1.8));
        self.slab(basin, COUNTER, COUNTER + 0.04, STEEL);
        self.slab(basin.grow(-0.3), COUNTER + 0.04, COUNTER + 0.06, DARK);
        let tap = c + Vec2::new(0.0, -2.2);
        let r = Aabb2::centered(self.pt(tap), Vec2::new(0.3, 0.3));
        self.b
            .platform(Shape::Cylinder, r, COUNTER, COUNTER + 4.0, STEEL);
        self.slab(
            Aabb2::centered(tap + Vec2::new(0.0, 1.0), Vec2::new(0.2, 1.2)),
            COUNTER + 3.6,
            COUNTER + 4.0,
            STEEL,
        );
    }

    /// A tall window at `x` on the north wall at `y`.
    fn window(&mut self, x: f32, y: f32) {
        self.slab(rect(x - 5.0, y, x + 5.0, y + 0.05), 13.0, 32.0, SKY);
        for (x0, x1) in [(x - 5.4, x - 5.0), (x - 0.2, x + 0.2), (x + 5.0, x + 5.4)] {
            self.slab(rect(x0, y, x1, y + 0.3), 12.6, 32.4, WALL);
        }
        for (y0, y1) in [(12.6, 13.0), (22.3, 22.7), (32.0, 32.4)] {
            self.slab(rect(x - 5.4, y, x + 5.4, y + 0.3), y0, y1, WALL);
        }
        self.slab(rect(x - 5.4, y, x + 5.4, y + 1.0), 12.4, 12.6, GLASS);
    }

    fn fridge(&mut self, r: Aabb2) {
        self.block(r, FRIDGE, STEEL);
        let front = r.max.y;
        self.slab(
            rect(r.min.x, front, r.max.x, front + 0.05),
            11.8,
            12.0,
            DARK,
        );
        for (y0, y1) in [(5.0, 11.0), (12.8, 16.5)] {
            self.slab(
                rect(r.min.x + 0.8, front, r.min.x + 1.1, front + 0.4),
                y0,
                y1,
                DARK,
            );
        }
    }

    /// Wall cabinets: they block from `UPPER_BASE` to `UPPER_TOP`, and their
    /// tops can be stood on.
    fn uppers(&mut self, r: Aabb2) {
        if r.max.x <= r.min.x || r.max.y <= r.min.y {
            return;
        }
        self.platform(r, UPPER_BASE, UPPER_TOP, CABINET);
    }

    /// Cabinet and stone like a counter, with a toe kick all round.
    fn island(&mut self, r: Aabb2) {
        self.block(r.grow(-KICK_DEPTH), KICK, DARK);
        self.platform(r, KICK, COUNTER - TOP, CABINET);
        self.platform(r.grow(0.4), COUNTER - TOP, COUNTER, STONE);
        self.fronts(r, KICK, COUNTER - TOP);
    }

    /// A table on four legs, with a chair on every side.
    fn table(&mut self, r: Aabb2) {
        self.platform(r, TABLE - 0.4, TABLE, WOOD);
        let inset = 0.6;
        for (x, y) in [
            (r.min.x + inset, r.min.y + inset),
            (r.max.x - inset, r.min.y + inset),
            (r.min.x + inset, r.max.y - inset),
            (r.max.x - inset, r.max.y - inset),
        ] {
            self.pillar(Vec2::new(x, y), 0.35, TABLE - 0.4, WOOD);
        }
        let c = r.center();
        let across = (r.max.x - r.min.x) / 2.0;
        let deep = (r.max.y - r.min.y) / 2.0;
        for out in [
            Vec2::new(0.0, -1.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(-1.0, 0.0),
            Vec2::new(1.0, 0.0),
        ] {
            let edge = if out.x == 0.0 { deep } else { across };
            self.chair(c + out * (edge + 1.2), out);
        }
    }

    /// A seat on four legs with its back on the `out` side.
    fn chair(&mut self, at: Vec2, out: Vec2) {
        let half = 1.8;
        let seat = Aabb2::centered(at, Vec2::new(half, half));
        self.platform(seat, SEAT - 0.4, SEAT, LIGHT_WOOD);
        for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let leg = at + Vec2::new(dx, dy) * (half - 0.3);
            self.pillar(leg, 0.2, SEAT - 0.4, LIGHT_WOOD);
        }
        let back = at + out * (half - 0.2);
        let span = if out.x != 0.0 {
            Vec2::new(0.2, half)
        } else {
            Vec2::new(half, 0.2)
        };
        self.platform(Aabb2::centered(back, span), SEAT, SEAT + 4.5, LIGHT_WOOD);
    }

    fn bin(&mut self, at: Vec2) {
        self.pillar(at, 1.5, 6.0, STEEL);
        self.disc(at, 1.6, 6.0, 6.3, DARK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Body, Input, SceneKind};
    use crate::physics::{GRAVITY, HEIGHT, RADIUS, blocks, step};
    use crate::world::World;

    const _: () = assert!(COUNTER >= 8.0 * HEIGHT, "counters tower over avatars");

    fn kitchens() -> impl Iterator<Item = World> {
        (0..30).map(|seed| World::generate(SceneKind::Kitchen, seed))
    }

    fn apex(d: &crate::world::Pad) -> f32 {
        d.y + d.boost * d.boost / (2.0 * GRAVITY)
    }

    #[test]
    fn the_walls_tower_and_the_counters_stand_eight_avatars_tall() {
        for w in kitchens() {
            let top = w.solids.iter().map(|s| s.height).fold(0.0, f32::max);
            assert!(top >= 35.0, "walls {top}");
            assert!(
                w.solids.iter().any(|s| s.height == COUNTER),
                "a counter top"
            );
            assert!(w.solids.iter().any(|s| s.height == FRIDGE), "a fridge");
        }
    }

    #[test]
    fn some_pad_reaches_the_counter_the_fridge_and_the_wall_cabinets() {
        for w in kitchens() {
            for (top, what) in [
                (COUNTER, "counter"),
                (FRIDGE, "fridge"),
                (UPPER_TOP, "wall cabinets"),
            ] {
                let reaches = w.pads.iter().any(|d| {
                    apex(d) > top + 1.0
                        && w.solids
                            .iter()
                            .any(|s| s.height == top && s.shape.distance(d.center) < d.radius + 1.0)
                });
                assert!(reaches, "no pad onto the {what}");
            }
            let floor_pads = w.pads.iter().filter(|d| d.y == 0.0).count();
            assert!(floor_pads >= 3, "{floor_pads} floor pads");
        }
    }

    #[test]
    fn there_is_room_to_crawl_under_the_counters() {
        for w in kitchens() {
            let mut slot = None;
            'search: for over in w.solids.iter().filter(|s| s.base == KICK) {
                let b = over.shape.bounds();
                let near: Vec<_> = w
                    .solids
                    .iter()
                    .filter(|s| blocks(s, 0.0) && s.shape.bounds().overlaps(&b.grow(1.0)))
                    .collect();
                let steps = |lo: f32, hi: f32| {
                    (0..=((hi - lo) / 0.1) as i32).map(move |i| lo + i as f32 * 0.1)
                };
                for x in steps(b.min.x, b.max.x) {
                    for y in steps(b.min.y, b.max.y) {
                        let p = Vec2::new(x, y);
                        let overhead = over.shape.distance(p) == 0.0;
                        let clear = near.iter().all(|s| s.shape.distance(p) >= RADIUS + 0.01);
                        if overhead && clear {
                            slot = Some(p);
                            break 'search;
                        }
                    }
                }
            }
            let Some(p) = slot else {
                panic!("no toe-kick slot");
            };
            let body = Body {
                pos: p,
                ..Body::default()
            };
            let after = step(
                body,
                &Input::default(),
                crate::physics::Stride::walk(0.0),
                &w,
            );
            assert_eq!((after.pos, after.y), (p, 0.0), "an avatar fits at {p:?}");
        }
    }
}
