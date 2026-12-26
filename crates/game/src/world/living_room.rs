//! A living room on Christmas Eve, seen by something the size of a toy:
//! 10 u to the metre, like the kitchen, so a 120 u play area is a 12 m
//! square room and an avatar stands about 10 cm tall. It is lightandxmas's
//! room, without that game's gifts to carry and tree to hang from.
//!
//! The Christmas tree stands in the middle on its skirt, ringed by
//! presents, with room to slip between them and under its boughs. Along
//! the walls, in an order the seed shuffles, are a fireplace with a
//! mantel, a sofa with room to crawl under it, a bookcase whose shelves
//! are a ladder of levels, and a window seat under a snowy window.
//! Gingerbread houses, armchairs, a coffee table, a rocking horse, toy
//! blocks, and sacks of gifts stand about the floor, with a crèche and
//! lambs, and Bible verses and pictures hang on the walls (`faith`).
//! Launch pads throw you onto the high places, and a garland of lights
//! runs round the top of the walls.

use std::f32::consts::TAU;

mod faith;

use super::{Aabb2, Builder, Footprint, Material, Paint, Shape, Vec2, Vec3, paint};

const WALL: Paint = paint([214, 196, 168], Material::Plaster);
const PLANK: [Paint; 2] = [
    paint([128, 84, 52], Material::Wood),
    paint([112, 72, 44], Material::Wood),
];
const TRIM: Paint = paint([244, 238, 226], Material::Wood);
const BRICK: Paint = paint([150, 62, 48], Material::Brick);
const HEARTH: Paint = paint([92, 88, 86], Material::Stone);
const SOOT: Paint = paint([26, 22, 22], Material::Plain);
const LOG: Paint = paint([96, 60, 36], Material::Bark);
const FIRE: [Paint; 2] = [
    paint([255, 140, 40], Material::Glow),
    paint([255, 210, 90], Material::Glow),
];
const DARK_WOOD: Paint = paint([84, 52, 34], Material::Wood);
const SOFA: Paint = paint([150, 34, 40], Material::Fabric);
const CUSHION: Paint = paint([232, 220, 196], Material::Fabric);
const PLAID: Paint = paint([40, 96, 60], Material::Fabric);
const NIGHT: Paint = paint([34, 52, 96], Material::Glow);
const SNOW: Paint = paint([240, 246, 255], Material::Glow);
const NEEDLES: [Paint; 2] = [
    paint([30, 92, 52], Material::Foliage),
    paint([24, 78, 44], Material::Foliage),
];
/// Multiplies the grown fir's painted needles.
const FIR: Paint = paint([70, 128, 74], Material::Foliage);
const SKIRT: Paint = paint([176, 30, 40], Material::Fabric);
const SKIRT_TRIM: Paint = paint([246, 244, 238], Material::Fabric);
const STAR: Paint = paint([255, 214, 90], Material::Glow);
const BULBS: [Paint; 5] = [
    paint([255, 70, 60], Material::Glow),
    paint([255, 196, 70], Material::Glow),
    paint([90, 220, 110], Material::Glow),
    paint([90, 150, 255], Material::Glow),
    paint([255, 120, 220], Material::Glow),
];
const BAUBLES: [Paint; 4] = [
    paint([200, 30, 40], Material::Metal),
    paint([220, 180, 60], Material::Metal),
    paint([40, 90, 180], Material::Metal),
    paint([210, 210, 220], Material::Metal),
];
const WRAP: [Paint; 5] = [
    paint([150, 78, 78], Material::Plain),
    paint([74, 104, 82], Material::Plain),
    paint([78, 94, 130], Material::Plain),
    paint([184, 172, 130], Material::Plain),
    paint([190, 188, 182], Material::Plain),
];
const RIBBON: [Paint; 3] = [
    paint([196, 176, 114], Material::Fabric),
    paint([168, 74, 74], Material::Fabric),
    paint([206, 204, 198], Material::Fabric),
];
const COOKIE: Paint = paint([156, 92, 46], Material::Plain);
const ICING: Paint = paint([250, 248, 240], Material::Plain);
const CANDY_DOOR: Paint = paint([176, 40, 48], Material::Wood);
const WINDOW: Paint = paint([255, 206, 110], Material::Glow);
const WELCOME: Paint = paint([255, 214, 120], Material::Glow);
const GUMDROPS: [Paint; 5] = [
    paint([236, 50, 60], Material::Plain),
    paint([60, 190, 90], Material::Plain),
    paint([250, 200, 50], Material::Plain),
    paint([150, 80, 220], Material::Plain),
    paint([60, 150, 240], Material::Plain),
];
/// A Gingerbread House's footprint, half a side; its walls' height; and
/// its roof's ridge.
const GINGER_HALF: f32 = 2.8;
const GINGER_WALL: f32 = 3.6;
const GINGER_RIDGE: f32 = 6.4;
/// How far in front of its wall a Gingerbread House's doormat lies.
const DOORSTEP: f32 = 1.0;
/// Gingerbread Houses this far apart, if they fit; any distance if not.
const HOUSE_SPREAD: f32 = 30.0;
const BOOKS: [Paint; 4] = [
    paint([150, 44, 40], Material::Fabric),
    paint([44, 76, 128], Material::Fabric),
    paint([210, 176, 90], Material::Fabric),
    paint([50, 110, 70], Material::Fabric),
];
const TOY: [Paint; 4] = [
    paint([220, 50, 50], Material::Wood),
    paint([60, 120, 210], Material::Wood),
    paint([250, 200, 60], Material::Wood),
    paint([70, 170, 90], Material::Wood),
];
const SACK: Paint = paint([176, 140, 96], Material::Fabric);

const WALL_HEIGHT: f32 = 40.0;
/// The mantel shelf's top.
const MANTEL: f32 = 12.0;
/// The bookcase's shelves, from the lowest; the last is its top.
const SHELVES: [f32; 3] = [6.0, 12.0, 18.0];
const SHELF_THICK: f32 = 0.4;
/// The sofa's seat and the top of its back.
const SEAT: f32 = 4.2;
const SOFA_BACK: f32 = 9.5;
/// The gap under the sofa and the armchairs: room to crawl.
const LEGS: f32 = 1.3;
const COFFEE_TABLE: f32 = 5.5;
const WINDOW_SEAT: f32 = 5.0;

/// The tree's core: it blocks out to here and up to `TREE_TOP`. Its boughs
/// are drawn wider and start at `BOUGHS`, so things fit under them.
const TREE_CORE: f32 = 2.2;
const TREE_TOP: f32 = 28.0;
const BOUGHS: f32 = 5.5;
const BOUGH_SPREAD: f32 = 9.0;
/// The fir's tip, where the star sits.
const FIR_TOP: f32 = 29.0;
/// The spiral of lights runs between these heights.
const HANG_LOW: f32 = 6.5;
const HANG_HIGH: f32 = 25.5;
/// The skirt's radius, and the presents' ring outside it.
const SKIRT_R: f32 = 9.5;
/// Furniture keeps this far from a pad's rim: anything nearer could stand
/// taller than the pad throws.
const PAD_BERTH: f32 = 1.0;
/// No furniture is placed nearer the middle than this.
const CLEARING: f32 = 15.0;

pub(super) fn build(b: &mut Builder) {
    b.perimeter(WALL_HEIGHT, WALL);
    let h = b.bounds.max.x;
    floor(b, h);
    trim(b, h);
    garland(b, h);
    tree(b);
    presents(b);

    // The four walls each get one piece, in a shuffled order.
    let mut pieces = [
        Piece::Fireplace,
        Piece::Sofa,
        Piece::Bookcase,
        Piece::WindowSeat,
    ];
    for i in (1..pieces.len()).rev() {
        pieces.swap(i, b.rng.below(i + 1));
    }
    for (turn, piece) in pieces.into_iter().enumerate() {
        let k = &mut Kit {
            b,
            turn: turn as u8,
        };
        let along = k.b.rng.range(-14.0, 14.0);
        match piece {
            Piece::Fireplace => fireplace(k, h, along),
            Piece::Sofa => sofa(k, h, along),
            Piece::Bookcase => bookcase(k, h, along),
            Piece::WindowSeat => window_seat(k, h, along),
        }
    }

    for turn in 0..4 {
        corner(&mut Kit { b, turn }, h);
        faith::walls(&mut Kit { b, turn }, h);
    }

    let k = &mut Kit { b, turn: 0 };
    let room = rect(-h + 10.0, -h + 10.0, h - 10.0, h - 10.0);
    gingerbread_houses(k, room);
    for _ in 0..k.b.count(2, 3) {
        if let Some(c) = k.scatter_clear(room, Vec2::new(4.5, 4.5), 2.0) {
            armchair(k, c);
        }
    }
    for _ in 0..k.b.count(1, 2) {
        // Room at each end for the pad beside it.
        if let Some(c) = k.scatter_clear(room, Vec2::new(9.0, 4.0), 2.0) {
            coffee_table(k, Aabb2::centered(c, Vec2::new(7.0, 4.0)));
        }
    }
    if let Some(c) = k.scatter_clear(room, Vec2::new(7.0, 5.5), 2.0) {
        faith::creche(k, c);
    }
    for _ in 0..k.b.count(2, 3) {
        if let Some(c) = k.scatter_clear(room, Vec2::new(1.8, 1.4), 1.2) {
            let face = if k.b.rng.chance(0.5) { 1.0 } else { -1.0 };
            faith::lamb(k, c, face, false);
        }
    }
    for _ in 0..k.b.count(2, 3) {
        if let Some(c) = k.scatter_clear(room, Vec2::new(3.0, 1.2), 1.5) {
            rocking_horse(k, c);
        }
    }

    for _ in 0..k.b.count(2, 4) {
        if let Some(c) = k.scatter_clear(room, Vec2::new(2.0, 2.0), 1.2) {
            gift_sack(k, c);
        }
    }
    // Toys and presents in every third of the room each way, so there is
    // cover to dash between wherever you are.
    for i in 0..3 {
        for j in 0..3 {
            let lo = Vec2::new(-h + 40.0 * i as f32, -h + 40.0 * j as f32);
            let area = rect(
                lo.x.max(room.min.x),
                lo.y.max(room.min.y),
                (lo.x + 40.0).min(room.max.x),
                (lo.y + 40.0).min(room.max.y),
            );
            for _ in 0..2 {
                if let Some(c) = k.scatter_clear(area, Vec2::new(2.4, 1.0), 1.2) {
                    toy_blocks(k, c);
                }
                if let Some(c) = k.scatter_clear(area, Vec2::new(2.6, 2.6), 1.2) {
                    present_pile(k, c);
                }
            }
        }
    }
}

#[derive(Copy, Clone, Debug)]
enum Piece {
    Fireplace,
    Sofa,
    Bookcase,
    WindowSeat,
}

/// Warm planks running east to west.
fn floor(b: &mut Builder, h: f32) {
    let wide = 3.0;
    let n = (2.0 * h / wide).ceil() as i32;
    for i in 0..n {
        let y = -h + i as f32 * wide;
        let r = rect(-h, y, h, (y + wide).min(h));
        let c = r.center();
        let p = PLANK[(i % 2) as usize];
        b.deco(
            Shape::Box,
            Vec3::new(c.x, 0.01, c.y),
            Vec3::new(r.max.x - r.min.x, 0.02, r.max.y - r.min.y - 0.05),
            p,
        );
    }
}

/// Skirting boards and a picture rail.
fn trim(b: &mut Builder, h: f32) {
    for (y0, y1) in [(0.0, 1.2), (26.0, 26.4)] {
        for r in [
            rect(-h, -h, h, -h + 0.1),
            rect(-h, h - 0.1, h, h),
            rect(-h, -h, -h + 0.1, h),
            rect(h - 0.1, -h, h, h),
        ] {
            let c = r.center();
            b.deco(
                Shape::Box,
                Vec3::new(c.x, (y0 + y1) / 2.0, c.y),
                Vec3::new(r.max.x - r.min.x, y1 - y0, r.max.y - r.min.y),
                TRIM,
            );
        }
    }
}

/// Fir garland in swags along the top of every wall, a light at each dip.
fn garland(b: &mut Builder, h: f32) {
    let top = 30.0;
    let swag = 12.0;
    let n = (2.0 * h / swag) as i32;
    for side in 0..4 {
        for i in 0..n {
            for j in 0..4 {
                let t = (i as f32 + j as f32 / 4.0) * swag - h + swag / 8.0;
                let sag = (std::f32::consts::PI * j as f32 / 4.0).sin() * 2.0;
                let along = Vec2::new(t, -h + 0.8);
                let p = turned(along, side);
                b.deco(
                    Shape::Blob,
                    Vec3::new(p.x, top - sag, p.y),
                    Vec3::new(3.0, 1.8, 1.8),
                    NEEDLES[(j % 2) as usize],
                );
                if j == 2 {
                    let bulb = BULBS[((i + side) as usize) % BULBS.len()];
                    b.deco(
                        Shape::Sphere,
                        Vec3::new(p.x, top - sag - 1.0, p.y),
                        ball(0.6),
                        bulb,
                    );
                }
            }
        }
    }
}

/// The tree: a grown fir in a red stand, a spiral of lights and baubles
/// round it, and a star on top, over a skirt.
fn tree(b: &mut Builder) {
    let o = Vec2::ZERO;
    b.deco(
        Shape::Cylinder,
        Vec3::new(0.0, 0.03, 0.0),
        Vec3::new(SKIRT_R * 2.0, 0.06, SKIRT_R * 2.0),
        SKIRT,
    );
    b.deco(
        Shape::Cylinder,
        Vec3::new(0.0, 0.02, 0.0),
        Vec3::new(SKIRT_R * 2.0 + 0.8, 0.04, SKIRT_R * 2.0 + 0.8),
        SKIRT_TRIM,
    );
    // The core blocks movement and sight, too tall to be thrown onto.
    b.solid(
        Footprint::Circle {
            center: o,
            radius: TREE_CORE,
        },
        TREE_TOP,
    );
    b.deco(
        Shape::Rounded,
        Vec3::new(0.0, 0.8, 0.0),
        Vec3::new(3.2, 1.6, 3.2),
        SKIRT,
    );
    b.deco(
        Shape::Fir,
        Vec3::new(0.0, FIR_TOP / 2.0, 0.0),
        Vec3::new(BOUGH_SPREAD * 2.0, FIR_TOP, BOUGH_SPREAD * 2.0),
        FIR,
    );
    // Lights and baubles in a spiral from the lowest boughs to the top,
    // each just inside the cone the boughs' tips make.
    let n = 40;
    for i in 0..n {
        let t = (i as f32 + 0.5) / n as f32;
        let y = HANG_LOW + (HANG_HIGH - HANG_LOW) * t;
        let a = i as f32 * 2.399_963;
        let r = cone_at(y) * 0.82;
        let p = Vec2::new(a.cos(), a.sin()) * r;
        if i % 2 == 0 {
            let bulb = BULBS[(i / 2) % BULBS.len()];
            b.deco(Shape::Sphere, Vec3::new(p.x, y, p.y), ball(0.55), bulb);
        } else {
            let bauble = BAUBLES[(i / 2) % BAUBLES.len()];
            b.deco(
                Shape::Sphere,
                Vec3::new(p.x, y - 0.4, p.y),
                ball(1.0),
                bauble,
            );
        }
    }
    for size in [Vec3::new(1.0, 2.6, 1.0), Vec3::new(2.6, 1.0, 1.0)] {
        b.deco(
            Shape::Rounded,
            Vec3::new(0.0, FIR_TOP + 0.8, 0.0),
            size,
            STAR,
        );
    }
    b.deco(
        Shape::Sphere,
        Vec3::new(0.0, FIR_TOP + 0.8, 0.0),
        ball(1.4),
        STAR,
    );
}

/// How far the fir's boughs reach out at height `y`: a cone from
/// `BOUGH_SPREAD` at the lowest boughs to nothing at its tip.
fn cone_at(y: f32) -> f32 {
    let t = ((y - BOUGHS) / (FIR_TOP - BOUGHS)).clamp(0.0, 1.0);
    BOUGH_SPREAD * (1.0 - t)
}

/// Wrapped boxes round the skirt, some stacked
/// into stairs, with gaps between them to slip through to the tree.
fn presents(b: &mut Builder) {
    let n = 9;
    for i in 0..n {
        let a = (i as f32 + b.rng.range(-0.2, 0.2)) / n as f32 * TAU;
        let r = SKIRT_R + b.rng.range(0.5, 2.5);
        let c = Vec2::new(a.cos(), a.sin()) * r;
        let half = Vec2::new(b.rng.range(1.2, 2.2), b.rng.range(1.2, 2.2));
        let tall = b.rng.range(1.4, 3.4);
        let wrap = b.pick(&WRAP);
        let ribbon = b.pick(&RIBBON);
        let box_ = Aabb2::centered(c, half);
        b.platform(Shape::Rounded, box_, 0.0, tall, wrap);
        ribbons(b, box_, 0.0, tall, ribbon);
        if i % 3 == 0 {
            // A smaller one on top, a step up.
            let top = Aabb2::centered(c, half * 0.6);
            let more = tall + b.rng.range(1.0, 1.8);
            let wrap = b.pick(&WRAP);
            b.platform(Shape::Rounded, top, tall, more, wrap);
            ribbons(b, top, tall, more, ribbon);
        }
    }
}

/// A ribbon round `r` each way from `y0` to `y1`, and a bow on top.
fn ribbons(b: &mut Builder, r: Aabb2, y0: f32, y1: f32, ribbon: Paint) {
    let c = r.center();
    let (w, d) = (r.max.x - r.min.x, r.max.y - r.min.y);
    let mid = Vec3::new(c.x, (y0 + y1) / 2.0, c.y);
    let tall = y1 - y0 + 0.04;
    b.deco(
        Shape::Rounded,
        mid,
        Vec3::new(w + 0.06, tall + 0.02, 0.3),
        ribbon,
    );
    b.deco(
        Shape::Rounded,
        mid,
        Vec3::new(0.3, tall + 0.02, d + 0.06),
        ribbon,
    );
    for dx in [-0.35, 0.35] {
        b.deco(
            Shape::Sphere,
            Vec3::new(c.x + dx, y1 + 0.2, c.y),
            Vec3::new(0.6, 0.4, 0.4),
            ribbon,
        );
    }
}

/// A brick chimney breast on the north wall at `along`: a hearth you can
/// walk into with a fire in it, a mantel above with candles, and stockings
/// hung from its front.
fn fireplace(k: &mut Kit, h: f32, along: f32) {
    let wall = -h;
    let (half, deep) = (13.0, 5.0);
    let (x0, x1) = (along - half, along + half);
    let open = 5.0;
    let open_top = 8.0;
    // The breast either side of the opening, and over it.
    k.block(
        rect(x0, wall, along - open, wall + deep),
        MANTEL - 1.0,
        BRICK,
    );
    k.block(
        rect(along + open, wall, x1, wall + deep),
        MANTEL - 1.0,
        BRICK,
    );
    k.platform(
        rect(along - open, wall, along + open, wall + deep),
        open_top,
        MANTEL - 1.0,
        BRICK,
    );
    k.platform(
        rect(x0 + 1.0, wall, x1 - 1.0, wall + deep - 0.8),
        MANTEL,
        WALL_HEIGHT,
        BRICK,
    );
    // The firebox's sooty back, and the fire.
    k.slab(
        rect(along - open, wall, along + open, wall + 0.5),
        0.0,
        open_top,
        SOOT,
    );
    for dx in [-2.0, 0.0, 2.0] {
        k.soft_slab(
            rect(along + dx - 1.6, wall + 1.6, along + dx + 1.6, wall + 2.4),
            0.0,
            0.8,
            LOG,
        );
    }
    for (i, dx) in [-1.8, -0.6, 0.6, 1.8].into_iter().enumerate() {
        let tall = [2.6, 3.6, 3.2, 2.2][i];
        k.cone(
            Vec2::new(along + dx, wall + 2.0),
            1.0,
            0.6,
            0.6 + tall,
            FIRE[i % 2],
        );
    }
    // The hearth stone in front, and the mantel shelf.
    k.slab(
        rect(x0 - 1.0, wall + deep, x1 + 1.0, wall + deep + 4.0),
        0.0,
        0.25,
        HEARTH,
    );
    k.platform(
        rect(x0 - 1.0, wall, x1 + 1.0, wall + deep + 1.5),
        MANTEL - 1.0,
        MANTEL,
        DARK_WOOD,
    );
    // Candles on the mantel.
    for dx in [-10.0, -7.5, 7.5, 10.0] {
        k.pillar_on(
            Vec2::new(along + dx, wall + 3.0),
            0.4,
            MANTEL,
            MANTEL + 2.0,
            CUSHION,
        );
        k.cone(
            Vec2::new(along + dx, wall + 3.0),
            0.25,
            MANTEL + 2.0,
            MANTEL + 2.7,
            FIRE[1],
        );
    }
    // Stockings hung from the mantel's front, either side of the fire.
    let front = wall + deep + 1.6;
    for (i, dx) in [-10.5, -7.5, 7.5, 10.5].into_iter().enumerate() {
        let x = along + dx;
        let red = if i % 2 == 0 { SOFA } else { PLAID };
        k.soft_slab(
            rect(x - 0.7, front, x + 0.7, front + 0.6),
            MANTEL - 5.0,
            MANTEL - 1.6,
            red,
        );
        k.soft_slab(
            rect(x - 0.7, front, x + 1.6, front + 0.6),
            MANTEL - 5.8,
            MANTEL - 4.6,
            red,
        );
        k.soft_slab(
            rect(x - 0.8, front - 0.05, x + 0.8, front + 0.7),
            MANTEL - 2.4,
            MANTEL - 1.2,
            CUSHION,
        );
    }
    // A pad to the mantel from the floor beside the hearth, clear of it.
    k.pad(Vec2::new(x1 + 2.3, wall + deep), 0.0, MANTEL + 3.0);
}

/// A sofa against the north wall at `along`, on legs with room to crawl
/// under it, cushions on its seat, a throw over one arm, and pads up onto
/// its seat and its back.
fn sofa(k: &mut Kit, h: f32, along: f32) {
    let wall = -h;
    let (half, deep) = (15.0, 9.0);
    let r = rect(along - half, wall + 0.5, along + half, wall + 0.5 + deep);
    for (x, y) in [
        (r.min.x + 0.8, r.min.y + 0.8),
        (r.max.x - 0.8, r.min.y + 0.8),
        (r.min.x + 0.8, r.max.y - 0.8),
        (r.max.x - 0.8, r.max.y - 0.8),
    ] {
        k.pillar(Vec2::new(x, y), 0.4, LEGS, DARK_WOOD);
    }
    k.soft_platform(r, LEGS, SEAT, SOFA);
    let back = rect(r.min.x, r.min.y, r.max.x, r.min.y + 2.6);
    k.soft_platform(back, SEAT - 0.6, SOFA_BACK, SOFA);
    for x in [r.min.x, r.max.x - 2.2] {
        k.soft_platform(
            rect(x, r.min.y, x + 2.2, r.max.y),
            SEAT - 0.6,
            SEAT + 3.0,
            SOFA,
        );
    }
    for i in 0..3 {
        let x = r.min.x + 2.6 + i as f32 * 8.6;
        k.soft_slab(
            rect(x, r.min.y + 2.6, x + 8.4, r.max.y - 0.2),
            SEAT - 0.3,
            SEAT + 0.8,
            CUSHION,
        );
    }
    k.soft_slab(
        rect(r.max.x - 2.3, r.min.y + 2.0, r.max.x + 0.1, r.max.y + 0.1),
        SEAT,
        SEAT + 3.1,
        PLAID,
    );
    k.pad(
        Vec2::new(along - half * 0.4, r.max.y + 1.3),
        0.0,
        SEAT + 3.0,
    );
    k.pad(
        Vec2::new(along + half * 0.4, r.min.y + 3.6),
        SEAT,
        SOFA_BACK + 3.0,
    );
}

/// A bookcase against the north wall at `along`: three shelves of books,
/// and floor pads that throw past them all, so you steer in on the way
/// down to the one you want.
fn bookcase(k: &mut Kit, h: f32, along: f32) {
    let wall = -h;
    let (half, deep) = (12.0, 4.5);
    let r = rect(along - half, wall, along + half, wall + deep);
    k.block(
        rect(r.min.x, r.min.y, r.min.x + 0.8, r.max.y),
        SHELVES[2],
        DARK_WOOD,
    );
    k.block(
        rect(r.max.x - 0.8, r.min.y, r.max.x, r.max.y),
        SHELVES[2],
        DARK_WOOD,
    );
    k.slab(
        rect(r.min.x, r.min.y, r.max.x, r.min.y + 0.3),
        0.0,
        SHELVES[2],
        DARK_WOOD,
    );
    let mut below = 0.0;
    for y in SHELVES {
        k.platform(
            rect(r.min.x + 0.8, r.min.y, r.max.x - 0.8, r.max.y),
            y - SHELF_THICK,
            y,
            DARK_WOOD,
        );
        // Books along the back of the level below, with gaps to hide in.
        let mut x = r.min.x + 1.0;
        while x < r.max.x - 2.0 {
            let w = k.b.rng.range(0.4, 0.9);
            if k.b.rng.chance(0.12) {
                x += 2.6;
                continue;
            }
            let tall = k.b.rng.range(3.0, 4.8).min(y - SHELF_THICK - below - 0.2);
            let book = k.b.pick(&BOOKS);
            k.soft_slab(
                rect(x, r.min.y + 0.3, x + w, r.min.y + 3.2),
                below,
                below + tall,
                book,
            );
            x += w + 0.05;
        }
        below = y;
    }
    // Pads on a shelf would throw into the shelf above, so both stand on
    // the floor in front.
    for side in [-1.0, 1.0] {
        k.pad(
            Vec2::new(along + side * half * 0.55, r.max.y + 1.3),
            0.0,
            SHELVES[2] + 3.0,
        );
    }
}

/// A cushioned seat under a tall window on the north wall at `along`,
/// snow falling past the night outside.
fn window_seat(k: &mut Kit, h: f32, along: f32) {
    let wall = -h;
    let (half, deep) = (12.0, 6.0);
    let r = rect(along - half, wall, along + half, wall + deep);
    k.block(r, WINDOW_SEAT - 0.8, TRIM);
    k.soft_platform(r, WINDOW_SEAT - 0.8, WINDOW_SEAT, PLAID);
    for x in [along - half + 2.5, along + half - 2.5] {
        k.soft_slab(
            rect(x - 1.6, wall + 0.4, x + 1.6, wall + 1.6),
            WINDOW_SEAT,
            WINDOW_SEAT + 3.0,
            CUSHION,
        );
    }
    let (w0, w1) = (along - half + 1.0, along + half - 1.0);
    let (y0, y1) = (WINDOW_SEAT + 3.0, 26.0);
    k.slab(rect(w0, wall, w1, wall + 0.05), y0, y1, NIGHT);
    for i in 0..40 {
        let x = k.b.rng.range(w0 + 0.4, w1 - 0.4);
        let y = k.b.rng.range(y0 + 0.4, y1 - 0.4);
        let s = if i % 5 == 0 { 0.35 } else { 0.2 };
        k.ball(Vec3::new(x, y, wall + 0.1), s, SNOW);
    }
    // Snow piled on the sill outside, then the frame.
    k.slab(rect(w0, wall, w1, wall + 0.08), y0, y0 + 1.0, SNOW);
    for x in [w0 - 0.4, along - 0.2, w1] {
        k.slab(rect(x, wall, x + 0.4, wall + 0.3), y0, y1, TRIM);
    }
    for y in [y0 - 0.4, (y0 + y1) / 2.0, y1] {
        k.slab(rect(w0 - 0.4, wall, w1 + 0.4, wall + 0.3), y, y + 0.4, TRIM);
    }
    k.pad(Vec2::new(along, r.max.y + 1.3), 0.0, WINDOW_SEAT + 3.0);
}

/// A deep armchair on short legs, its back to the room's nearer wall.
fn armchair(k: &mut Kit, c: Vec2) {
    let r = Aabb2::centered(c, Vec2::new(4.5, 4.5));
    for (x, y) in [
        (r.min.x + 0.6, r.min.y + 0.6),
        (r.max.x - 0.6, r.min.y + 0.6),
        (r.min.x + 0.6, r.max.y - 0.6),
        (r.max.x - 0.6, r.max.y - 0.6),
    ] {
        k.pillar(Vec2::new(x, y), 0.35, LEGS, DARK_WOOD);
    }
    k.soft_platform(r, LEGS, SEAT, PLAID);
    let out = if c.y.abs() > c.x.abs() {
        Vec2::new(0.0, c.y.signum())
    } else {
        Vec2::new(c.x.signum(), 0.0)
    };
    let back_c = c + out * 3.6;
    let span = if out.x == 0.0 {
        Vec2::new(4.5, 0.9)
    } else {
        Vec2::new(0.9, 4.5)
    };
    k.soft_platform(Aabb2::centered(back_c, span), SEAT - 0.6, SEAT + 5.0, PLAID);
    k.soft_slab(
        Aabb2::centered(c - out * 0.6, Vec2::new(3.0, 3.0)),
        SEAT - 0.3,
        SEAT + 0.6,
        CUSHION,
    );
}

/// A low table on four legs, a bowl of candy canes on it.
fn coffee_table(k: &mut Kit, r: Aabb2) {
    k.soft_platform(r, COFFEE_TABLE - 0.5, COFFEE_TABLE, DARK_WOOD);
    for (x, y) in [
        (r.min.x + 0.6, r.min.y + 0.6),
        (r.max.x - 0.6, r.min.y + 0.6),
        (r.min.x + 0.6, r.max.y - 0.6),
        (r.max.x - 0.6, r.max.y - 0.6),
    ] {
        k.pillar(Vec2::new(x, y), 0.3, COFFEE_TABLE - 0.5, DARK_WOOD);
    }
    let c = r.center();
    k.disc(c, 1.6, COFFEE_TABLE, COFFEE_TABLE + 0.6, CUSHION);
    for (i, dx) in [-0.6, 0.0, 0.6].into_iter().enumerate() {
        let p = if i % 2 == 0 { RIBBON[1] } else { RIBBON[2] };
        k.soft_slab(
            Aabb2::centered(c + Vec2::new(dx, 0.0), Vec2::new(0.15, 0.15)),
            COFFEE_TABLE + 0.6,
            COFFEE_TABLE + 2.0,
            p,
        );
    }
    k.pad(Vec2::new(r.max.x + 1.3, c.y), 0.0, COFFEE_TABLE + 3.0);
}

/// A painted rocking horse on its rockers: the body blocks, low enough to
/// hop onto from a toy block.
fn rocking_horse(k: &mut Kit, c: Vec2) {
    let paint_ = k.b.pick(&TOY);
    k.soft_block(Aabb2::centered(c, Vec2::new(2.6, 0.6)), 0.5, DARK_WOOD);
    k.soft_platform(Aabb2::centered(c, Vec2::new(2.0, 0.6)), 1.6, 3.0, paint_);
    for dx in [-1.4, 1.4] {
        k.soft_slab(
            Aabb2::centered(c + Vec2::new(dx, 0.0), Vec2::new(0.2, 0.3)),
            0.5,
            1.6,
            paint_,
        );
    }
    k.soft_slab(
        Aabb2::centered(c + Vec2::new(2.0, 0.0), Vec2::new(0.5, 0.45)),
        3.0,
        5.0,
        paint_,
    );
    k.soft_slab(
        Aabb2::centered(c + Vec2::new(2.6, 0.0), Vec2::new(0.6, 0.4)),
        4.2,
        5.0,
        paint_,
    );
    k.soft_slab(
        Aabb2::centered(c + Vec2::new(-2.2, 0.0), Vec2::new(0.4, 0.15)),
        1.8,
        3.0,
        CUSHION,
    );
    let step = k.b.pick(&TOY);
    k.soft_block(
        Aabb2::centered(c + Vec2::new(0.0, 2.0), Vec2::new(0.7, 0.7)),
        1.4,
        step,
    );
}

/// Wooden letter blocks: a stair of three.
fn toy_blocks(k: &mut Kit, c: Vec2) {
    for (i, tall) in [1.2, 2.4].into_iter().enumerate() {
        let x = c.x - 1.6 + i as f32 * 1.6;
        let p = k.b.pick(&TOY);
        k.soft_block(rect(x - 0.7, c.y - 0.7, x + 0.7, c.y + 0.7), tall, p);
    }
    let p = k.b.pick(&TOY);
    k.soft_block(rect(c.x + 1.0, c.y - 0.7, c.x + 2.4, c.y + 0.7), 1.2, p);
}

/// The north-west corner: a poinsettia in a pot tucked in it, and a toy
/// chest with a gap behind it, stood on by way of a toy block.
fn corner(k: &mut Kit, h: f32) {
    let pot = Vec2::new(-h + 3.0, -h + 3.0);
    k.pillar(pot, 2.0, 3.5, BRICK);
    for i in 0..7 {
        let a = i as f32 / 7.0 * TAU;
        let leaf = pot + Vec2::new(a.cos(), a.sin()) * 1.6;
        let red = if i % 2 == 0 { SOFA } else { SKIRT };
        k.ball(Vec3::new(leaf.x, 4.4, leaf.y), 1.8, red);
    }
    k.ball(Vec3::new(pot.x, 4.8, pot.y), 2.4, NEEDLES[0]);
    let chest = rect(-h + 8.0, -h + 1.5, -h + 16.0, -h + 6.5);
    let wood = k.b.pick(&TOY);
    k.soft_block(chest, 4.5, wood);
    k.soft_slab(chest.grow(0.15), 4.3, 5.0, DARK_WOOD);
    let c = chest.center();
    k.soft_block(
        Aabb2::centered(Vec2::new(c.x, chest.max.y + 1.5), Vec2::new(0.8, 0.8)),
        2.4,
        wood,
    );
}

/// Two or three wrapped boxes leaning together, a gap behind them.
fn present_pile(k: &mut Kit, c: Vec2) {
    let n = 2 + k.b.rng.below(2);
    for i in 0..n {
        let a = i as f32 / n as f32 * TAU + k.b.rng.range(0.0, 1.0);
        let at = c + Vec2::new(a.cos(), a.sin()) * 1.2;
        let half = Vec2::new(k.b.rng.range(0.7, 1.3), k.b.rng.range(0.7, 1.3));
        let tall = k.b.rng.range(1.2, 2.6);
        let wrap = k.b.pick(&WRAP);
        let ribbon = k.b.pick(&RIBBON);
        let r = Aabb2::centered(at, half);
        k.soft_block(r, tall, wrap);
        ribbons(k.b, k.rect(r), 0.0, tall, ribbon);
    }
}

/// A sack of gifts, tied at the neck, presents poking out.
fn gift_sack(k: &mut Kit, c: Vec2) {
    k.b.solid(
        Footprint::Circle {
            center: c,
            radius: 1.8,
        },
        3.2,
    );
    k.lump(Vec3::new(c.x, 1.6, c.y), 3.6, SACK);
    k.lump(Vec3::new(c.x, 3.4, c.y), 1.2, SACK);
    let wrap = k.b.pick(&WRAP);
    k.soft_slab(
        Aabb2::centered(c + Vec2::new(0.4, 0.0), Vec2::new(0.5, 0.5)),
        3.2,
        4.2,
        wrap,
    );
}

/// Two Gingerbread Houses about `room`, spread apart if they fit, each
/// door facing the tree.
fn gingerbread_houses(k: &mut Kit, room: Aabb2) {
    let reach = GINGER_HALF + DOORSTEP + 0.8;
    let half = Vec2::new(reach, reach);
    let Some(first) = k.scatter_clear(room, half, 2.0) else {
        return;
    };
    gingerbread_house(k.b, first);
    let mut spot = None;
    for _ in 0..4 {
        let Some(c) = k.scatter_clear(room, half, 2.0) else {
            break;
        };
        spot = Some(c);
        if c.distance(first) > HOUSE_SPREAD {
            break;
        }
    }
    if let Some(c) = spot {
        gingerbread_house(k.b, c);
    }
}

fn at3(p: Vec2, y: f32) -> Vec3 {
    Vec3::new(p.x, y, p.y)
}

/// A Gingerbread House on `c`: cookie walls with icing at the corners and
/// eaves, an iced roof with gumdrops along the ridge, glowing windows, a
/// candy door on the side that faces the tree, and a glowing mat before
/// it.
fn gingerbread_house(b: &mut Builder, c: Vec2) {
    let (g, w, ridge) = (GINGER_HALF, GINGER_WALL, GINGER_RIDGE);
    // The door faces whichever side looks most toward the tree.
    let out = if c.x.abs() > c.y.abs() {
        Vec2::new(-c.x.signum(), 0.0)
    } else {
        Vec2::new(0.0, -c.y.signum())
    };
    let side = Vec2::new(-out.y, out.x);
    b.solid(
        Footprint::Aabb(Aabb2::centered(c, Vec2::new(g, g))),
        ridge - 0.8,
    );
    b.deco(
        Shape::Box,
        at3(c, w / 2.0),
        Vec3::new(2.0 * g, w, 2.0 * g),
        COOKIE,
    );
    b.deco(
        Shape::Prism,
        at3(c, (w + ridge) / 2.0),
        Vec3::new(2.0 * g + 0.8, ridge - w, 2.0 * g + 0.8),
        ICING,
    );
    // Icing down every corner and round the eaves.
    for (x, z) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
        b.deco(
            Shape::Rounded,
            at3(c + Vec2::new(x * g, z * g), w / 2.0),
            Vec3::new(0.4, w, 0.4),
            ICING,
        );
    }
    let long = 2.0 * g + 0.6;
    for k in [-1.0, 1.0] {
        b.deco(
            Shape::Rounded,
            at3(c + Vec2::new(k * g, 0.0), w),
            Vec3::new(0.35, 0.3, long),
            ICING,
        );
        b.deco(
            Shape::Rounded,
            at3(c + Vec2::new(0.0, k * g), w),
            Vec3::new(long, 0.3, 0.35),
            ICING,
        );
    }
    // Gumdrops along the ridge, which runs along Z.
    for i in 0..5 {
        let at = c + Vec2::new(0.0, (i as f32 - 2.0) / 2.0 * (g + 0.2));
        let drop = b.pick(&GUMDROPS);
        b.deco(
            Shape::Sphere,
            at3(at, ridge - 0.1),
            Vec3::new(0.6, 0.5, 0.6),
            drop,
        );
    }
    // And round the foot of the walls.
    for i in 0..8 {
        let a = i as f32 / 8.0 * TAU + 0.4;
        let ring = c + Vec2::new(a.cos(), a.sin()) * (g * 1.12);
        let at = Vec2::new(
            ring.x.clamp(c.x - g - 0.25, c.x + g + 0.25),
            ring.y.clamp(c.y - g - 0.25, c.y + g + 0.25),
        );
        let drop = b.pick(&GUMDROPS);
        b.deco(
            Shape::Sphere,
            at3(at, 0.2),
            Vec3::new(0.45, 0.4, 0.45),
            drop,
        );
    }
    // The door in its icing frame, and a glowing window either side, all
    // flat against the wall that faces out.
    let panel =
        |b: &mut Builder, at: Vec2, y: f32, across: f32, tall: f32, proud: f32, p: Paint| {
            let thick = 0.06;
            let size = Vec2::new(
                side.x.abs() * across + out.x.abs() * thick,
                side.y.abs() * across + out.y.abs() * thick,
            );
            let shape = if p.material == Material::Glow {
                Shape::Box
            } else {
                Shape::Rounded
            };
            b.deco(
                shape,
                at3(at + out * (g + proud), y),
                Vec3::new(size.x, tall, size.y),
                p,
            );
        };
    panel(b, c, 1.15, 1.7, 2.3, 0.02, ICING);
    panel(b, c, 1.0, 1.3, 2.0, 0.06, CANDY_DOOR);
    for k in [-1.0, 1.0] {
        let at = c + side * (k * 1.6);
        panel(b, at, 2.2, 0.95, 0.95, 0.02, ICING);
        panel(b, at, 2.2, 0.7, 0.7, 0.06, WINDOW);
    }
    let door = c + out * (g + DOORSTEP);
    b.deco(
        Shape::Cylinder,
        at3(door, 0.03),
        Vec3::new(1.6, 0.04, 1.6),
        WELCOME,
    );
    b.keep_out.push(Aabb2::centered(
        door,
        Vec2::new(DOORSTEP + 0.6, DOORSTEP + 0.6),
    ));
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Aabb2 {
    Aabb2 {
        min: Vec2::new(x0.min(x1), y0.min(y1)),
        max: Vec2::new(x0.max(x1), y0.max(y1)),
    }
}

/// `p` turned `turn` quarters anticlockwise about the middle.
fn turned(p: Vec2, turn: i32) -> Vec2 {
    (0..turn).fold(p, |p, _| Vec2::new(-p.y, p.x))
}

/// Places furniture in plan coordinates, laid out along the north wall and
/// turned `turn` quarters anticlockwise into place.
struct Kit<'a, 'b> {
    b: &'a mut Builder<'b>,
    turn: u8,
}

impl Kit<'_, '_> {
    fn pt(&self, p: Vec2) -> Vec2 {
        turned(p, i32::from(self.turn))
    }

    fn rect(&self, r: Aabb2) -> Aabb2 {
        let (a, b) = (self.pt(r.min), self.pt(r.max));
        rect(a.x, a.y, b.x, b.y)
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

    /// A cylinder that blocks from `y0` to `y1`.
    fn pillar_on(&mut self, c: Vec2, radius: f32, y0: f32, y1: f32, paint: Paint) {
        let r = Aabb2::centered(self.pt(c), Vec2::new(radius, radius));
        self.b.platform(Shape::Cylinder, r, y0, y1, paint);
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

    /// A rounded box that blocks from the ground to `height`.
    fn soft_block(&mut self, r: Aabb2, height: f32, paint: Paint) {
        self.soft_platform(r, 0.0, height, paint);
    }

    /// A rounded box that blocks from `y0` to `y1`.
    fn soft_platform(&mut self, r: Aabb2, y0: f32, y1: f32, paint: Paint) {
        self.b.platform(Shape::Rounded, self.rect(r), y0, y1, paint);
    }

    /// A drawn rounded box over `r` from `y0` to `y1`.
    fn soft_slab(&mut self, r: Aabb2, y0: f32, y1: f32, paint: Paint) {
        let r = self.rect(r);
        let c = r.center();
        self.b.deco(
            Shape::Rounded,
            Vec3::new(c.x, (y0 + y1) / 2.0, c.y),
            Vec3::new(r.max.x - r.min.x, y1 - y0, r.max.y - r.min.y),
            paint,
        );
    }

    /// A drawn lumpy ball `size` across, centred on `at` in plan
    /// coordinates.
    fn lump(&mut self, at: Vec3, size: f32, paint: Paint) {
        let p = self.pt(Vec2::new(at.x, at.z));
        self.b
            .deco(Shape::Blob, Vec3::new(p.x, at.y, p.y), ball(size), paint);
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

    /// A drawn cone from its base at `y0` to its tip at `y1`.
    fn cone(&mut self, c: Vec2, radius: f32, y0: f32, y1: f32, paint: Paint) {
        let c = self.pt(c);
        self.b.deco(
            Shape::Cone,
            Vec3::new(c.x, (y0 + y1) / 2.0, c.y),
            Vec3::new(radius * 2.0, y1 - y0, radius * 2.0),
            paint,
        );
    }

    /// A drawn ball `size` across, centred on `at` in plan coordinates.
    fn ball(&mut self, at: Vec3, size: f32, paint: Paint) {
        let p = self.pt(Vec2::new(at.x, at.z));
        self.b
            .deco(Shape::Sphere, Vec3::new(p.x, at.y, p.y), ball(size), paint);
    }

    /// A centre in `room`, outside the clearing round the tree, where a box
    /// of `half` extents stays `gap` from everything else and out of the way
    /// of every pad's throw, if one turns up.
    fn scatter_clear(&mut self, room: Aabb2, half: Vec2, gap: f32) -> Option<Vec2> {
        for _ in 0..60 {
            let c = Vec2::new(
                self.b.rng.range(room.min.x + half.x, room.max.x - half.x),
                self.b.rng.range(room.min.y + half.y, room.max.y - half.y),
            );
            let r = self.rect(Aabb2::centered(c, half));
            let off_pads = self
                .b
                .pads
                .iter()
                .all(|d| Footprint::Aabb(r).distance(d.center) > d.radius + PAD_BERTH);
            if c.length() > CLEARING + half.length() && off_pads && self.b.fits(r, gap) {
                return Some(c);
            }
        }
        None
    }
}

/// A size `d` across every way.
fn ball(d: f32) -> Vec3 {
    Vec3::new(d, d, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Body, Input, SceneKind};
    use crate::physics::{HEIGHT, RADIUS, Stride, launch_speed, step};
    use crate::world::{MAX_PROPS, MAX_SOLIDS, Pad, World};

    fn rooms() -> impl Iterator<Item = World> {
        (0..30).map(|seed| World::generate(SceneKind::LivingRoom, seed))
    }

    /// Whether a floor pad that throws feet to `apex` can set them down on
    /// a surface at `top`, steering one way from some moment of the flight.
    fn lands_on(w: &World, apex: f32, top: f32) -> bool {
        let lands = |d: &Pad, turn: i32, wait: i32| {
            let mut body = Body {
                pos: d.center,
                ..Body::default()
            };
            for tick in 0..120 {
                let go = if tick >= wait { 1.0 } else { 0.0 };
                let input = Input {
                    yaw: turn as f32 * TAU / 4.0,
                    mv: Vec2::new(go, 0.0),
                    ..Input::default()
                };
                body = step(body, &input, Stride::walk(4.0), w);
                if body.vy == 0.0 && body.y > 0.0 {
                    return body.y == top;
                }
            }
            false
        };
        w.pads
            .iter()
            .filter(|d| d.y == 0.0 && (d.boost - launch_speed(apex)).abs() < 1e-3)
            .any(|d| (0..4).any(|turn| (0..60).step_by(3).any(|wait| lands(d, turn, wait))))
    }

    #[test]
    fn pads_reach_the_mantel_the_sofa_the_window_seat_and_every_shelf() {
        for w in rooms().take(4) {
            let shelves = SHELVES.map(|top| (SHELVES[2] + 3.0, top));
            let rest = [
                (MANTEL + 3.0, MANTEL),
                (SEAT + 3.0, SEAT),
                (WINDOW_SEAT + 3.0, WINDOW_SEAT),
            ];
            for (apex, top) in shelves.into_iter().chain(rest) {
                assert!(lands_on(&w, apex, top), "no landing at {top}");
            }
        }
    }

    #[test]
    fn the_tree_stands_in_the_middle_of_every_room() {
        for w in rooms() {
            let trees: Vec<_> = w.props.iter().filter(|p| p.shape == Shape::Fir).collect();
            assert_eq!(trees.len(), 1);
            assert_eq!((trees[0].center.x, trees[0].center.z), (0.0, 0.0));
            let boughs = Vec2::new(TREE_CORE + 1.0, 0.0);
            assert!(
                w.solids
                    .iter()
                    .all(|s| s.shape.distance(boughs) >= RADIUS || s.base > HEIGHT),
                "room to hide against the trunk"
            );
        }
    }

    /// Lettering and pictures are many small props: the room must still
    /// pass the check every client makes of a world off the wire.
    #[test]
    fn a_room_is_well_within_what_a_client_accepts() {
        for w in rooms() {
            assert!(w.within_limits());
            assert!(w.props.len() < MAX_PROPS / 2, "{} props", w.props.len());
            assert!(w.solids.len() < MAX_SOLIDS / 2);
        }
    }

    /// Seeds 108 and 195 once stood an armchair beside a sofa's pad.
    #[test]
    fn nothing_beside_a_pad_stands_taller_than_it_throws() {
        for seed in [108, 195].into_iter().chain(0..30) {
            let w = World::generate(SceneKind::LivingRoom, seed);
            for d in &w.pads {
                let apex = d.y + d.boost * d.boost / (2.0 * crate::physics::GRAVITY);
                let beside = w
                    .solids
                    .iter()
                    .filter(|s| s.shape.distance(d.center) < d.radius + 1.0)
                    .map(|s| s.height)
                    .fold(0.0, f32::max);
                assert!(apex > beside + 1.0, "seed {seed}: {apex} over {beside}");
            }
        }
    }

    #[test]
    fn there_is_room_to_crawl_under_the_sofa() {
        const _: () = assert!(LEGS > HEIGHT);
        for w in rooms() {
            assert!(
                w.solids
                    .iter()
                    .any(|s| s.base == LEGS && s.height == SEAT && {
                        let c = s.shape.bounds().center();
                        w.solids
                            .iter()
                            .filter(|o| o.base < HEIGHT)
                            .all(|o| o.shape.distance(c) >= RADIUS)
                    }),
                "clear floor under a seat"
            );
        }
    }
}
