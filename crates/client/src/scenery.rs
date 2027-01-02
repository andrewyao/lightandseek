//! How the world's props and pads look. The game describes a prop as a box
//! or cylinder with a material, which is all physics needs; here each is
//! dressed by what it is: a foliage cylinder up in the air is a tree's
//! crown, a wooden post in the park is its trunk, a pool of water gets a
//! bank, a city block gets windows. Only the look changes: everything
//! drawn stays within reach of the solid the game moves avatars around.

use std::f32::consts::TAU;

use art::Model;
use game::sights::{self, ArchPiece};
use game::{Prop, SceneKind};
use glam::{Mat4, Quat, Vec2, Vec3};
use lightrender::scene::along;
use lightrender::{Instance, Material, Placed, PointLight, Shape};

/// Seeded jitter: the same prop dresses the same way every frame and on
/// every client.
struct Dice(u32);

impl Dice {
    fn at(p: Vec3) -> Dice {
        let q = (p * 64.0).round().as_ivec3();
        let mut h = (q.x as u32).wrapping_mul(0x8da6_b343)
            ^ (q.y as u32).wrapping_mul(0xd816_3841)
            ^ (q.z as u32).wrapping_mul(0xcb1a_b31f);
        h ^= h >> 15;
        Dice(h)
    }

    /// Uniform in [0, 1).
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let mut h = self.0;
        h ^= h >> 16;
        h = h.wrapping_mul(0x7feb_352d);
        h ^= h >> 15;
        (h >> 8) as f32 / 16_777_216.0
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }

    fn chance(&mut self, p: f32) -> bool {
        self.next() < p
    }
}

fn shape(shape: Shape, at: Vec3, size: Vec3, yaw: f32, color: [f32; 3], m: Material) -> Instance {
    Instance::new(shape, at, size, yaw, color).with_material(m)
}

fn scale(c: [f32; 3], k: f32) -> [f32; 3] {
    c.map(|v| (v * k).min(1.0))
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

const BARK: [f32; 3] = [0.46, 0.36, 0.27];
const ROCK: [f32; 3] = [0.56, 0.55, 0.52];
const MUD: [f32; 3] = [0.24, 0.2, 0.14];
const REED: [f32; 3] = [0.42, 0.52, 0.22];
const LILY: [f32; 3] = [0.24, 0.5, 0.2];
const PETAL: [f32; 3] = [0.98, 0.78, 0.88];
const CURB: [f32; 3] = [0.7, 0.68, 0.64];
const GLASS: [f32; 3] = [0.24, 0.3, 0.36];
const SILL: [f32; 3] = [0.78, 0.76, 0.72];
const PLINTH: [f32; 3] = [0.42, 0.41, 0.4];
/// The most times one prop repeats a detail along its size: the world
/// comes from the network, and a size must not become a loop count.
const MAX_REPEAT: usize = 64;
/// The most floors, and bays per face, a building's windows run to:
/// windows multiply both.
const MAX_ROWS: usize = 16;

/// Appends what `p` looks like in a world of `kind`: shapes to `out`, and
/// hand-made models to `models`.
pub fn prop(kind: SceneKind, p: &Prop, out: &mut Vec<Instance>, models: &mut Vec<Placed>) {
    use game::Material as M;
    let c = Vec3::new(p.center.x, p.center.y, p.center.z);
    let size = Vec3::new(p.size.x, p.size.y, p.size.z);
    let color = p.color.map(|v| f32::from(v) / 255.0);
    let base = c.y - size.y / 2.0;
    let mut dice = Dice::at(c);
    let d = &mut dice;
    match (p.shape, p.material, kind) {
        (game::Shape::Fir, ..) => models.push(fir(c, size, color)),
        (game::Shape::Shell, ..) => {
            let foot = c - Vec3::Y * size.y / 2.0;
            models.push(Placed::new(Model::Shell, foot, p.yaw, size));
        }
        (game::Shape::BridgeArch, ..) => arch(c, size, p.yaw, color, out),
        (game::Shape::Cylinder, M::Foliage, SceneKind::Sydney) => {
            canopy_of_four(c, size, color, d, out)
        }
        // Sydney is built of parts already the shape of what they are, but
        // for its plants and pools.
        (_, material, SceneKind::Sydney) if !matches!(material, M::Foliage | M::Water) => {
            out.push(plain(p, c, size, color));
        }
        // The living room is built of small parts that are already the
        // shape of what they are.
        (_, material, SceneKind::LivingRoom) if material != M::Water => {
            out.push(plain(p, c, size, color));
        }
        (game::Shape::Cylinder, M::Foliage, SceneKind::River) if base > 2.0 && size.y < 0.6 => {
            fronds(c, size, color, d, out)
        }
        (game::Shape::Cylinder, M::Foliage, _) if base > 0.5 && size.y > 1.5 * size.x => {
            pine(c, size, color, d, out)
        }
        (game::Shape::Cylinder, M::Foliage, _) if base > 0.5 => crown(c, size, color, d, out),
        (game::Shape::Cylinder, M::Foliage, _) => {
            let flowers = kind == SceneKind::Park && d.chance(0.4);
            let model = if flowers {
                Model::FlowerBush
            } else {
                Model::Bush
            };
            // A little over the drum, so the leaves hide its edge, its
            // floor still on the drum's.
            let spread = size * BUSH_SPREAD;
            let lift = Vec3::Y * (spread.y - size.y) / 2.0;
            models.push(fit(model, c + lift, spread, d));
        }
        (game::Shape::Box, M::Foliage, _) => hedge(c, size, color, d, out),
        (
            game::Shape::Cylinder,
            M::Wood,
            SceneKind::Park
            | SceneKind::Forest
            | SceneKind::River
            | SceneKind::Warfront
            | SceneKind::Cornucopia,
        ) if size.x < 1.5 && base < 0.1 => trunk(c, size, d, out),
        (game::Shape::Box, M::Wood, SceneKind::River) if size.y < HULL_HIGH && base < 0.1 => {
            hull(c, size, color, out)
        }
        (game::Shape::Box, M::Wood, SceneKind::Forest | SceneKind::River)
            if size.y < 1.0 && base < 0.1 =>
        {
            log(c, size, d, out)
        }
        (game::Shape::Box, M::Fabric, SceneKind::River) if base > 1.0 => {
            thatch(c, size, color, out)
        }
        (game::Shape::Box, M::Tile, SceneKind::Royale) if base > 1.0 => roof(c, size, color, out),
        (game::Shape::Cylinder, M::Grass, SceneKind::Royale) => bale(c, size, color, out),
        (game::Shape::Cylinder, M::Stone, _) if size.x > PEAK_WIDE => peak(c, size, color, d, out),
        (game::Shape::Cylinder, M::Stone, _) => {
            let rocks = [Model::RockA, Model::RockB, Model::RockC];
            let model = rocks[(d.next() * rocks.len() as f32) as usize % rocks.len()];
            models.push(fit(model, c, size, d));
        }
        (game::Shape::Box, M::Stone, SceneKind::Carnival) => holds(c, size, color, d, out),
        (game::Shape::Box, M::Stone, _) => rock_face(c, size, color, d, out),
        (game::Shape::Cylinder, M::Fabric, SceneKind::Carnival) if base < 0.1 => {
            big_top(c, size, color, d, out)
        }
        (game::Shape::Cylinder, M::Fabric, SceneKind::Carnival) => canopy(c, size, color, out),
        (game::Shape::Box, M::Metal, SceneKind::Carnival) if size.y > 4.0 => {
            great_wheel(c, size, out)
        }
        (game::Shape::Box, M::Fabric, SceneKind::Carnival) if base > 0.5 && size.y < 0.5 => {
            gondola(c, size, color, out)
        }
        (game::Shape::Cylinder, M::Concrete, SceneKind::Arena) if base < 0.1 => {
            column(c, size, color, out)
        }
        (game::Shape::Box, M::Metal, SceneKind::Arena) if base < 0.1 && size.y < 1.5 => {
            crate_box(c, size, color, out)
        }
        (game::Shape::Box, M::Fabric, SceneKind::Warfront) if base < 0.1 => {
            sandbags(c, size, color, d, out)
        }
        (game::Shape::Box, M::Metal, SceneKind::Warfront) if size.x * size.z > 4.0 => {
            tank(c, size, color, d, out)
        }
        (game::Shape::Box, M::Metal, SceneKind::Warfront) => hedgehog(c, size, color, out),
        (game::Shape::Cylinder, M::Water, _) => pool(kind, c, size, color, d, out),
        (game::Shape::Box, M::Brick | M::Plaster | M::Concrete, SceneKind::City)
            if size.y >= 1.0 && base < 0.1 =>
        {
            wall(c, size, color, p.material, out)
        }
        _ => out.push(plain(p, c, size, color)),
    }
}

/// `p` as its own shape in its own material.
fn plain(p: &Prop, c: Vec3, size: Vec3, color: [f32; 3]) -> Instance {
    let s = match p.shape {
        game::Shape::Box => Shape::Box,
        game::Shape::Cylinder => Shape::Cylinder,
        // `prop` draws the fir as a model; a cone is its outline.
        game::Shape::Cone | game::Shape::Fir => Shape::Cone,
        game::Shape::Sphere => Shape::Sphere,
        game::Shape::Rounded => Shape::Rounded,
        game::Shape::Blob => Shape::Blob,
        game::Shape::Prism => Shape::Prism,
        // `prop` draws these in parts; a box is their outline.
        game::Shape::Shell | game::Shape::BridgeArch => Shape::Box,
    };
    let drawn = shape(s, c, size, p.yaw, color, crate::draw::material(p.material));
    match p.material {
        game::Material::Waterfront => drawn.with_surface(art::WATERFRONT),
        _ => drawn,
    }
}

/// A steel arch bridge's ribs and hangers, and the lamps along its top.
fn arch(c: Vec3, size: Vec3, yaw: f32, steel: [f32; 3], out: &mut Vec<Instance>) {
    let foot = c - Vec3::Y * size.y / 2.0;
    let turn = Quat::from_rotation_y(yaw);
    let v = |v: game::Vec3| Vec3::new(v.x, v.y, v.z);
    for piece in sights::arch(game::Vec3::new(size.x, size.y, size.z)) {
        out.push(match piece {
            ArchPiece::Beam { a, b, width } => {
                let (a, b) = (v(a), v(b));
                let d = b - a;
                // Run a little long, so the joints close.
                let beam = Vec3::new(width, width, d.length() + size.y * 0.003);
                let rotation = turn * Quat::from_rotation_arc(Vec3::Z, d.normalize_or(Vec3::Z));
                let at = foot + turn * ((a + b) * 0.5);
                Instance {
                    model: Mat4::from_scale_rotation_translation(beam, rotation, at),
                    ..shape(
                        Shape::Box,
                        Vec3::ZERO,
                        Vec3::ONE,
                        0.0,
                        steel,
                        Material::Metal,
                    )
                }
            }
            ArchPiece::Lamp { at, across } => shape(
                Shape::Sphere,
                foot + turn * v(at),
                Vec3::splat(across),
                0.0,
                [1.0, 0.73, 0.36],
                Material::Glow,
            ),
        });
    }
}

/// A street tree's leaves, in few enough shapes for hundreds of them.
fn canopy_of_four(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    let turn = d.range(0.0, TAU);
    for k in 0..4 {
        let a = turn + k as f32 * 1.7 + d.range(-0.3, 0.3);
        let r = size.x * 0.17;
        let y = c.y + size.y * (k as f32 * 0.1 - 0.18);
        out.push(shape(
            Shape::Blob,
            Vec3::new(c.x + a.cos() * r, y, c.z + a.sin() * r),
            Vec3::new(size.x * 0.78, size.y * 0.68, size.x * 0.78),
            a,
            scale(color, 0.82 + k as f32 * 0.1),
            Material::Foliage,
        ));
    }
}

/// The Christmas tree filling the box `size` across centred on `c`: its
/// foot at the bottom, its boughs reaching the sides, its needles tinted
/// `color`.
fn fir(c: Vec3, size: Vec3, color: [f32; 3]) -> Placed {
    let (lo, hi) = Model::Fir.crown();
    let wide = (hi.x - lo.x).max(hi.z - lo.z).max(f32::EPSILON);
    let tall = Model::Fir.height().max(f32::EPSILON);
    let foot = c - Vec3::Y * size.y / 2.0;
    let mut fir = Placed::new(Model::Fir, foot, 0.0, size / Vec3::new(wide, tall, wide));
    fir.tint = color;
    fir
}

/// The lamps of a world with a Christmas tree: the tree's lights, and the
/// fire, found as the tallest glowing cone: candle flames are short.
pub fn lights(world: &game::World) -> Vec<PointLight> {
    let Some(tree) = world.props.iter().find(|p| p.shape == game::Shape::Fir) else {
        return Vec::new();
    };
    let tree = PointLight {
        pos: Vec3::new(tree.center.x, 10.0, tree.center.z),
        radius: 34.0,
        color: [1.0, 0.78, 0.5],
        intensity: 2.2,
    };
    let fire = world
        .props
        .iter()
        .filter(|p| p.shape == game::Shape::Cone && p.material == game::Material::Glow)
        .max_by(|a, b| a.size.y.total_cmp(&b.size.y))
        .map(|p| PointLight {
            pos: Vec3::new(p.center.x, p.center.y + 1.5, p.center.z),
            radius: 30.0,
            color: [1.0, 0.55, 0.22],
            intensity: 3.0,
        });
    std::iter::once(tree).chain(fire).collect()
}

/// How much wider and taller than its drum a bush model is drawn.
const BUSH_SPREAD: f32 = 1.12;

/// `model` stretched to fill the box `size` across centred on `c`, turned
/// a random way about its upright axis.
fn fit(model: Model, c: Vec3, size: Vec3, d: &mut Dice) -> Placed {
    let (lo, hi) = model.crown();
    let extent = (hi - lo).max(Vec3::splat(1e-3));
    let scale = size / extent;
    let yaw = d.range(0.0, TAU);
    // The model's box centre, scaled and turned, lands on `c`; its lowest
    // point on the box's floor.
    let mid = (lo + hi) * 0.5 * scale;
    let turned = Quat::from_rotation_y(yaw) * Vec3::new(mid.x, 0.0, mid.z);
    let floor = c.y - size.y / 2.0 - lo.y * scale.y;
    Placed::new(
        model,
        Vec3::new(c.x - turned.x, floor, c.z - turned.z),
        yaw,
        scale,
    )
}

/// Leaves massed into a rounded, lumpy crown filling the drum `size`
/// across centred on `c`: one heart, a ring of clumps around it, and a
/// few on top, sunlit ones yellower.
fn crown(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    let (w, h) = (size.x, size.y);
    let (y0, y1) = (c.y - h / 2.0, c.y + h / 2.0);
    let leaf = |at: Vec3, s: Vec3, k: f32, sun: f32, d: &mut Dice| {
        let tone = mix(scale(color, k), [0.62, 0.72, 0.25], sun);
        shape(
            Shape::Blob,
            at,
            s,
            d.range(0.0, TAU),
            tone,
            Material::Foliage,
        )
    };
    out.push(leaf(
        c,
        Vec3::new(w * 0.88, h * 1.05, w * 0.88),
        0.85,
        0.0,
        d,
    ));
    let n = 7;
    let turn = d.range(0.0, TAU);
    for i in 0..n {
        let a = turn + i as f32 / n as f32 * TAU + d.range(-0.25, 0.25);
        let s = w * d.range(0.45, 0.58);
        let r = w * 0.5 - s * 0.42;
        let y = y0 + h * d.range(0.3, 0.55);
        let at = Vec3::new(c.x + a.sin() * r, y, c.z + a.cos() * r);
        let k = d.range(0.85, 1.12);
        out.push(leaf(at, Vec3::new(s, s * 0.8, s), k, 0.0, d));
    }
    for i in 0..3 {
        let a = turn + i as f32 / 3.0 * TAU + 0.5;
        let s = w * d.range(0.42, 0.52);
        let r = w * 0.17;
        let at = Vec3::new(c.x + a.sin() * r, y1 - s * 0.36, c.z + a.cos() * r);
        out.push(leaf(
            at,
            Vec3::new(s, s * 0.75, s),
            d.range(1.0, 1.15),
            0.12,
            d,
        ));
    }
}
/// A clipped hedge: flat-sided like a real one, with clumps of leaves
/// rounding its top so its outline is soft and uneven.
fn hedge(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    let core = Vec3::new(size.x - 0.1, size.y - 0.06, size.z - 0.1);
    out.push(shape(
        Shape::Box,
        c - Vec3::Y * 0.03,
        core,
        0.0,
        scale(color, 0.85),
        Material::Foliage,
    ));
    let long_x = size.x >= size.z;
    let (length, across) = if long_x {
        (size.x, size.z)
    } else {
        (size.z, size.x)
    };
    let axis = if long_x { Vec3::X } else { Vec3::Z };
    let n = ((length / 0.55).ceil().max(1.0) as usize).min(MAX_REPEAT);
    let step = length / n as f32;
    let top = c.y + size.y / 2.0;
    for i in 0..n {
        let t = -length / 2.0 + (i as f32 + d.range(0.3, 0.7)) * step;
        let along = c + axis * t;
        let s = step * d.range(1.3, 1.8);
        let crest = Vec3::new(s, d.range(0.18, 0.42), across * d.range(0.75, 0.95));
        let dims = |v: Vec3| if long_x { v } else { Vec3::new(v.z, v.y, v.x) };
        out.push(shape(
            Shape::Blob,
            Vec3::new(along.x, top - 0.14, along.z),
            dims(crest),
            // Half turns only: any other would swing it across the hedge.
            if d.chance(0.5) {
                0.0
            } else {
                std::f32::consts::PI
            },
            scale(color, d.range(0.8, 1.1)),
            Material::Foliage,
        ));
    }
}

/// A trunk on root flare, with limbs reaching up into the crown above it.
fn trunk(c: Vec3, size: Vec3, d: &mut Dice, out: &mut Vec<Instance>) {
    let (w, h) = (size.x, size.y);
    let bark = scale(BARK, d.range(0.85, 1.1));
    out.push(shape(
        Shape::Cylinder,
        c,
        Vec3::new(w * 0.82, h, w * 0.82),
        0.0,
        bark,
        Material::Bark,
    ));
    out.push(shape(
        Shape::Cone,
        Vec3::new(c.x, 0.28, c.z),
        Vec3::new(w * 1.7, 0.56, w * 1.7),
        d.range(0.0, TAU),
        bark,
        Material::Bark,
    ));
    // A slender trunk carries a pine's tiers, which hide no limbs.
    if w < 0.55 {
        return;
    }
    let fork = Vec3::new(c.x, h * 0.72, c.z);
    out.push(along(
        Shape::Cone,
        fork,
        fork + Vec3::new(d.range(-0.15, 0.15), 1.6, d.range(-0.15, 0.15)),
        w * 0.6,
        bark,
        Material::Bark,
    ));
    let turn = d.range(0.0, TAU);
    for i in 0..3 {
        let a = turn + i as f32 / 3.0 * TAU;
        let reach = Vec3::new(a.sin() * 0.85, d.range(0.8, 1.2), a.cos() * 0.85);
        let from = fork + Vec3::Y * (i as f32 * 0.12);
        out.push(along(
            Shape::Cone,
            from,
            from + reach,
            w * 0.38,
            bark,
            Material::Bark,
        ));
    }
}

/// A pool of water dressed for its world: a stony bank with reeds and
/// lilies in the park, a stone curb in the city, a spill on the floor
/// indoors.
fn pool(
    kind: SceneKind,
    c: Vec3,
    size: Vec3,
    color: [f32; 3],
    d: &mut Dice,
    out: &mut Vec<Instance>,
) {
    let r = size.x / 2.0;
    let surface = c.y + size.y / 2.0;
    let water = |at: Vec3, w: f32, depth: f32| {
        shape(
            Shape::Cylinder,
            at,
            Vec3::new(w, depth, w),
            0.0,
            color,
            Material::Water,
        )
    };
    match kind {
        SceneKind::Kitchen | SceneKind::LivingRoom => {
            out.push(water(c, size.x, size.y));
            for _ in 0..4 {
                let a = d.range(0.0, TAU);
                let w = size.x * d.range(0.35, 0.6);
                let off = r * 0.75;
                let at = Vec3::new(c.x + a.sin() * off, c.y - 0.004, c.z + a.cos() * off);
                out.push(water(at, w, size.y * 0.8));
            }
        }
        SceneKind::City | SceneKind::Carnival | SceneKind::Arena | SceneKind::Sydney => {
            out.push(water(c, size.x, size.y));
            let n = (((TAU * r) / 0.5).ceil() as usize).min(MAX_REPEAT);
            for i in 0..n {
                let a = i as f32 / n as f32 * TAU;
                let ring = r + 0.08;
                // Stagger the tops slightly where adjacent stones overlap.
                let top = 0.22 + 0.002 * (i % 3) as f32;
                let at = Vec3::new(c.x + a.sin() * ring, top / 2.0, c.z + a.cos() * ring);
                let span = TAU * ring / n as f32 + 0.03;
                out.push(shape(
                    Shape::Box,
                    at,
                    Vec3::new(span, top, 0.18),
                    a,
                    scale(CURB, d.range(0.94, 1.04)),
                    Material::Stone,
                ));
            }
        }
        SceneKind::Park
        | SceneKind::Forest
        | SceneKind::River
        | SceneKind::Royale
        | SceneKind::Warfront
        | SceneKind::Cornucopia => {
            out.push(shape(
                Shape::Cylinder,
                Vec3::new(c.x, 0.008, c.z),
                Vec3::new(size.x + 0.7, 0.016, size.x + 0.7),
                0.0,
                MUD,
                Material::Stone,
            ));
            out.push(water(c, size.x, size.y));
            let n = (((TAU * r) / 0.42).ceil() as usize).min(MAX_REPEAT);
            for i in 0..n {
                let a = i as f32 / n as f32 * TAU + d.range(-0.05, 0.05);
                let ring = r + d.range(-0.02, 0.1);
                let s = d.range(0.32, 0.55);
                let at = Vec3::new(c.x + a.sin() * ring, s * 0.12, c.z + a.cos() * ring);
                out.push(shape(
                    Shape::Blob,
                    at,
                    Vec3::new(s, s * d.range(0.4, 0.6), s * 0.8),
                    a + d.range(-0.4, 0.4),
                    scale(ROCK, d.range(0.75, 1.15)),
                    Material::Stone,
                ));
            }
            for _ in 0..3 {
                let a = d.range(0.0, TAU);
                let ring = r + 0.3;
                let root = Vec3::new(c.x + a.sin() * ring, 0.0, c.z + a.cos() * ring);
                for _ in 0..6 {
                    // Short enough that no one hides in them.
                    let tall = d.range(0.3, 0.5);
                    let at =
                        root + Vec3::new(d.range(-0.15, 0.15), tall / 2.0, d.range(-0.15, 0.15));
                    out.push(shape(
                        Shape::Cone,
                        at,
                        Vec3::new(0.035, tall, 0.035),
                        0.0,
                        scale(REED, d.range(0.8, 1.2)),
                        Material::Plain,
                    ));
                }
            }
            if r > 1.5 {
                for _ in 0..((r * 1.5) as usize).min(MAX_REPEAT) {
                    let a = d.range(0.0, TAU);
                    let off = r * d.range(0.25, 0.75);
                    let at = Vec3::new(c.x + a.sin() * off, surface + 0.004, c.z + a.cos() * off);
                    let w = d.range(0.3, 0.45);
                    out.push(shape(
                        Shape::Cylinder,
                        at,
                        Vec3::new(w, 0.008, w),
                        0.0,
                        LILY,
                        Material::Foliage,
                    ));
                    if d.chance(0.35) {
                        out.push(shape(
                            Shape::Blob,
                            at + Vec3::Y * 0.04,
                            Vec3::new(0.12, 0.08, 0.12),
                            a,
                            PETAL,
                            Material::Plain,
                        ));
                    }
                }
            }
        }
    }
}

/// A city wall or building: a dark stone plinth, a coping along its top,
/// and, on anything taller than a wall, rows of windows with sills.
fn wall(c: Vec3, size: Vec3, color: [f32; 3], m: game::Material, out: &mut Vec<Instance>) {
    let h = size.y;
    out.push(shape(
        Shape::Box,
        c,
        size,
        0.0,
        color,
        crate::draw::material(m),
    ));
    let plinth = (h * 0.08).clamp(0.2, 0.4);
    out.push(shape(
        Shape::Box,
        Vec3::new(c.x, plinth / 2.0, c.z),
        Vec3::new(size.x + 0.06, plinth, size.z + 0.06),
        0.0,
        PLINTH,
        Material::Stone,
    ));
    out.push(shape(
        Shape::Box,
        Vec3::new(c.x, h + 0.01, c.z),
        Vec3::new(size.x + 0.12, 0.14, size.z + 0.12),
        0.0,
        scale(color, 1.12),
        Material::Stone,
    ));
    if h < 4.0 {
        return;
    }
    const FLOOR: f32 = 1.5;
    const BAY: f32 = 1.3;
    let floors = (((h - 1.4) / FLOOR).floor() as usize).min(MAX_ROWS);
    // Each face: its outward normal, its width, and the axis along it.
    for (normal, width) in [
        (Vec3::X, size.z),
        (Vec3::NEG_X, size.z),
        (Vec3::Z, size.x),
        (Vec3::NEG_Z, size.x),
    ] {
        let across = Vec3::Y.cross(normal);
        let half = normal.abs().dot(size) / 2.0;
        let bays = (((width - 0.6) / BAY).floor().max(0.0) as usize).min(MAX_ROWS);
        if bays == 0 {
            continue;
        }
        let yaw = normal.x.atan2(normal.z);
        let spread = (bays as f32 - 1.0) * BAY;
        for f in 0..floors {
            let y = 0.9 + FLOOR * 0.5 + f as f32 * FLOOR;
            for b in 0..bays {
                let t = -spread / 2.0 + b as f32 * BAY;
                let face = Vec3::new(c.x, y, c.z) + normal * half + across * t;
                out.push(shape(
                    Shape::Box,
                    face + normal * 0.005,
                    Vec3::new(0.76, 0.98, 0.05),
                    yaw,
                    SILL,
                    Material::Stone,
                ));
                out.push(shape(
                    Shape::Box,
                    face + normal * 0.02,
                    Vec3::new(0.62, 0.85, 0.06),
                    yaw,
                    GLASS,
                    Material::Metal,
                ));
                out.push(shape(
                    Shape::Box,
                    face + normal * 0.04 - Vec3::Y * 0.46,
                    Vec3::new(0.78, 0.07, 0.12),
                    yaw,
                    SILL,
                    Material::Stone,
                ));
            }
        }
    }
}

/// A stone drum wider than this is a mountain on the horizon, not a rock.
const PEAK_WIDE: f32 = 12.0;
const SNOW: [f32; 3] = [0.94, 0.95, 0.98];
const MOSS: [f32; 3] = [0.3, 0.42, 0.2];
const HOLD: [[f32; 3]; 5] = [
    [0.95, 0.3, 0.25],
    [0.98, 0.8, 0.2],
    [0.25, 0.6, 0.95],
    [0.3, 0.8, 0.4],
    [0.75, 0.35, 0.85],
];
const TRIM: [f32; 3] = [0.97, 0.95, 0.9];
const STEEL: [f32; 3] = [0.9, 0.9, 0.93];
const BULB: [[f32; 3]; 3] = [[1.0, 0.85, 0.4], [1.0, 0.45, 0.5], [0.5, 0.8, 1.0]];

/// A conifer's crown filling the tall drum `size` across centred on `c`:
/// tiers of cones narrowing to a point at its top.
fn pine(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    const TIERS: usize = 4;
    let (w, h) = (size.x, size.y);
    let y0 = c.y - h / 2.0;
    let tier = h / (TIERS as f32 * 0.72 + 0.28);
    for i in 0..TIERS {
        let k = 1.0 - i as f32 / TIERS as f32 * 0.62;
        let bottom = y0 + i as f32 * tier * 0.72;
        out.push(shape(
            Shape::Cone,
            Vec3::new(c.x, bottom + tier / 2.0, c.z),
            Vec3::new(w * k, tier, w * k),
            d.range(0.0, TAU),
            scale(color, d.range(0.88, 1.1)),
            Material::Foliage,
        ));
    }
}

/// A palm's crown: drooping fronds fanned around a dark heart under the
/// drum `size` across centred on `c`.
fn fronds(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    const FRONDS: usize = 9;
    let reach = size.x / 2.0;
    let heart = Vec3::new(c.x, c.y - size.y / 2.0, c.z);
    out.push(shape(
        Shape::Sphere,
        heart,
        Vec3::splat(0.45),
        0.0,
        scale(BARK, 0.8),
        Material::Wood,
    ));
    let turn = d.range(0.0, TAU);
    for i in 0..FRONDS {
        let a = turn + i as f32 / FRONDS as f32 * TAU;
        let out_dir = Vec3::new(a.sin(), 0.0, a.cos());
        let tip = heart + out_dir * reach * d.range(0.85, 1.05) - Vec3::Y * d.range(0.5, 0.9);
        let mid = heart + out_dir * reach * 0.5 + Vec3::Y * 0.15;
        let tone = scale(color, d.range(0.85, 1.12));
        out.push(along(
            Shape::Blob,
            heart,
            mid,
            0.34,
            tone,
            Material::Foliage,
        ));
        out.push(along(Shape::Blob, mid, tip, 0.3, tone, Material::Foliage));
    }
}

/// Height under which a river boat's hull, not a log, is drawn.
const HULL_HIGH: f32 = 0.55;

/// A wrecked boat's hull, low in the water: planked sides, a pointed bow,
/// a bench across.
fn hull(c: Vec3, size: Vec3, color: [f32; 3], out: &mut Vec<Instance>) {
    let long_x = size.x >= size.z;
    let (length, beam) = if long_x {
        (size.x, size.z)
    } else {
        (size.z, size.x)
    };
    let yaw = if long_x {
        std::f32::consts::FRAC_PI_2
    } else {
        0.0
    };
    let axis = if long_x { Vec3::X } else { Vec3::Z };
    let side = if long_x { Vec3::Z } else { Vec3::X };
    let floor = c.y - size.y / 2.0;
    let dark = scale(color, 0.7);
    // The keel under the waterline, then each side and the bow.
    out.push(shape(
        Shape::Box,
        Vec3::new(c.x, floor + 0.08, c.z),
        Vec3::new(beam * 0.8, 0.16, length * 0.8),
        yaw,
        dark,
        Material::Wood,
    ));
    for s in [-1.0, 1.0] {
        out.push(shape(
            Shape::Box,
            Vec3::new(c.x, c.y, c.z) + side * (s * (beam / 2.0 - 0.06)),
            Vec3::new(0.12, size.y, length * 0.8),
            yaw,
            color,
            Material::Wood,
        ));
    }
    for s in [-1.0, 1.0] {
        out.push(along(
            Shape::Prism,
            Vec3::new(c.x, floor, c.z) + axis * (s * length * 0.4),
            Vec3::new(c.x, floor, c.z) + axis * (s * length / 2.0),
            beam * 0.8,
            color,
            Material::Wood,
        ));
    }
    out.push(shape(
        Shape::Box,
        Vec3::new(c.x, c.y + size.y * 0.3, c.z),
        Vec3::new(beam * 0.9, 0.08, 0.3),
        yaw,
        dark,
        Material::Wood,
    ));
}

/// A thatched roof over a stilt hut: a steep ridge of straw, a shaggy
/// fringe at the eaves.
fn thatch(c: Vec3, size: Vec3, color: [f32; 3], out: &mut Vec<Instance>) {
    out.push(shape(Shape::Prism, c, size, 0.0, color, Material::Fabric));
    out.push(shape(
        Shape::Box,
        Vec3::new(c.x, c.y - size.y / 2.0 - 0.06, c.z),
        Vec3::new(size.x + 0.1, 0.12, size.z + 0.1),
        0.0,
        scale(color, 0.78),
        Material::Fabric,
    ));
}

/// An arena column: a shaft on a square plinth under a capital, a band
/// of light round its neck.
fn column(c: Vec3, size: Vec3, color: [f32; 3], out: &mut Vec<Instance>) {
    let (w, h) = (size.x, size.y);
    let y0 = c.y - h / 2.0;
    out.push(shape(
        Shape::Cylinder,
        c,
        size,
        0.0,
        color,
        Material::Concrete,
    ));
    let collar = (w * 0.3).min(0.25);
    for (y, k) in [(y0 + collar / 2.0, 0.8), (y0 + h - collar / 2.0, 0.9)] {
        out.push(shape(
            Shape::Box,
            Vec3::new(c.x, y, c.z),
            Vec3::new(w * 1.12, collar, w * 1.12),
            0.0,
            scale(color, k),
            Material::Concrete,
        ));
    }
    out.push(shape(
        Shape::Cylinder,
        Vec3::new(c.x, y0 + h - collar * 1.8, c.z),
        Vec3::new(w * 1.02, 0.08, w * 1.02),
        0.0,
        ARENA_GLOW,
        Material::Glow,
    ));
}

/// A steel crate: a box with darker bands along every edge.
fn crate_box(c: Vec3, size: Vec3, color: [f32; 3], out: &mut Vec<Instance>) {
    out.push(shape(Shape::Box, c, size, 0.0, color, Material::Metal));
    let band = scale(color, 0.62);
    let t = 0.08;
    let half = size / 2.0;
    for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        out.push(shape(
            Shape::Box,
            c + Vec3::new(sx * (half.x - t / 2.0), 0.0, sz * (half.z - t / 2.0)),
            Vec3::new(t + 0.02, size.y, t + 0.02),
            0.0,
            band,
            Material::Metal,
        ));
    }
    for y in [-1.0, 1.0] {
        out.push(shape(
            Shape::Box,
            c + Vec3::Y * (y * (half.y - t / 2.0)),
            Vec3::new(size.x + 0.02, t, size.z + 0.02),
            0.0,
            band,
            Material::Metal,
        ));
    }
}

const ARENA_GLOW: [f32; 3] = [1.0, 0.55, 0.2];

/// A wall of sandbags: courses of plump bags along its long side, each
/// course offset half a bag from the one below.
fn sandbags(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    let long_x = size.x >= size.z;
    let (length, thick) = if long_x {
        (size.x, size.z)
    } else {
        (size.z, size.x)
    };
    let (axis, across) = if long_x {
        (Vec3::X, Vec3::Z)
    } else {
        (Vec3::Z, Vec3::X)
    };
    let y0 = c.y - size.y / 2.0;
    let courses = ((size.y / 0.24).round().max(1.0) as usize).min(MAX_ROWS);
    let rise = size.y / courses as f32;
    let per = ((length / 0.62).round().max(1.0) as usize).min(MAX_REPEAT);
    let bag = length / per as f32;
    for k in 0..courses {
        let y = y0 + (k as f32 + 0.5) * rise;
        let offset = if k % 2 == 0 { 0.0 } else { bag / 2.0 };
        let n = if k % 2 == 0 {
            per
        } else {
            per.saturating_sub(1).max(1)
        };
        // Two rows of bags through the wall's thickness.
        for (i, row) in (0..n).flat_map(|i| [(i, -1.0), (i, 1.0)]) {
            let t = -length / 2.0 + offset + (i as f32 + 0.5) * bag;
            let at = Vec3::new(c.x, y, c.z) + axis * t + across * (row * thick / 4.0);
            let dims = Vec3::new(bag * 1.04, rise * 1.2, thick * 0.5);
            let dims = if long_x {
                dims
            } else {
                Vec3::new(dims.z, dims.y, dims.x)
            };
            out.push(shape(
                Shape::Blob,
                at,
                dims,
                if d.chance(0.5) {
                    0.0
                } else {
                    std::f32::consts::PI
                },
                scale(color, d.range(0.86, 1.06)),
                Material::Fabric,
            ));
        }
    }
}

/// A wrecked tank: a hull between two tracks, a turret knocked askew, and
/// its gun drooping.
fn tank(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    let long_x = size.x >= size.z;
    let (length, beam) = if long_x {
        (size.x, size.z)
    } else {
        (size.z, size.x)
    };
    let axis = if long_x { Vec3::X } else { Vec3::Z };
    let side = if long_x { Vec3::Z } else { Vec3::X };
    let flat = |along: f32, across: f32| axis * along + side * across;
    let dims = |along: f32, up: f32, across: f32| {
        if long_x {
            Vec3::new(along, up, across)
        } else {
            Vec3::new(across, up, along)
        }
    };
    let y0 = c.y - size.y / 2.0;
    let dark = scale(color, 0.55);
    for s in [-1.0, 1.0] {
        out.push(shape(
            Shape::Box,
            Vec3::new(c.x, y0 + 0.3, c.z) + flat(0.0, s * (beam / 2.0 - 0.3)),
            dims(length, 0.6, 0.6),
            0.0,
            dark,
            Material::Metal,
        ));
    }
    out.push(shape(
        Shape::Box,
        Vec3::new(c.x, y0 + 0.75, c.z),
        dims(length * 0.94, 0.6, beam - 1.0),
        0.0,
        color,
        Material::Metal,
    ));
    let turret = Vec3::new(c.x, y0 + size.y - 0.25, c.z) + flat(-length * 0.08, 0.0);
    out.push(shape(
        Shape::Cylinder,
        turret,
        Vec3::new(beam * 0.55, 0.5, beam * 0.55),
        d.range(0.0, TAU),
        scale(color, 0.9),
        Material::Metal,
    ));
    let swing = d.range(-0.5, 0.5);
    let muzzle = turret + flat(length * 0.55 * swing.cos(), length * 0.55 * swing.sin())
        - Vec3::Y * d.range(0.1, 0.35);
    out.push(along(
        Shape::Cylinder,
        turret + Vec3::Y * 0.05,
        muzzle,
        0.14,
        dark,
        Material::Metal,
    ));
}

/// A steel hedgehog: three beams crossed at the middle, each corner to
/// corner of its box.
fn hedgehog(c: Vec3, size: Vec3, color: [f32; 3], out: &mut Vec<Instance>) {
    let h = size / 2.0;
    for (a, b) in [
        (Vec3::new(-h.x, -h.y, -h.z), Vec3::new(h.x, h.y, h.z)),
        (Vec3::new(h.x, -h.y, -h.z), Vec3::new(-h.x, h.y, h.z)),
        (Vec3::new(-h.x, -h.y, h.z), Vec3::new(h.x, h.y, -h.z)),
    ] {
        out.push(along(
            Shape::Box,
            c + a,
            c + b,
            0.14,
            color,
            Material::Metal,
        ));
    }
}

/// A pitched roof over a house: tiles rising to a ridge along its long
/// side, a darker eave below.
fn roof(c: Vec3, size: Vec3, color: [f32; 3], out: &mut Vec<Instance>) {
    let along_x = size.x > size.z;
    let yaw = if along_x {
        std::f32::consts::FRAC_PI_2
    } else {
        0.0
    };
    let (across, length) = if along_x {
        (size.z, size.x)
    } else {
        (size.x, size.z)
    };
    out.push(shape(
        Shape::Prism,
        c,
        Vec3::new(across, size.y, length),
        yaw,
        color,
        Material::Tile,
    ));
    out.push(shape(
        Shape::Box,
        Vec3::new(c.x, c.y - size.y / 2.0 + 0.04, c.z),
        Vec3::new(size.x, 0.08, size.z),
        0.0,
        scale(color, 0.7),
        Material::Wood,
    ));
}

/// A round hay bale standing on end, its rolled face on top.
fn bale(c: Vec3, size: Vec3, color: [f32; 3], out: &mut Vec<Instance>) {
    out.push(shape(Shape::Cylinder, c, size, 0.0, color, Material::Grass));
    out.push(shape(
        Shape::Torus,
        Vec3::new(c.x, c.y + size.y / 2.0, c.z),
        Vec3::new(size.x * 0.7, 0.12, size.z * 0.7),
        0.0,
        scale(color, 0.82),
        Material::Grass,
    ));
}

/// Open water at ground level: each circle a bank under a water surface,
/// rippling in the shader. The island's sea lies on sand.
pub fn river(kind: SceneKind, water: &[game::Footprint], out: &mut Vec<Instance>) {
    let (bank, surface) = match kind {
        SceneKind::Royale => (SHORE_SAND, SEA),
        _ => (MUD, RIVER),
    };
    for w in water.iter().take(game::MAX_WATER) {
        let (center, half) = match *w {
            game::Footprint::Circle { center, radius } => (center, Vec2::new(radius, radius)),
            game::Footprint::Aabb(_) | game::Footprint::Segment { .. } => {
                let b = w.bounds();
                (
                    b.center(),
                    Vec2::new(b.max.x - b.min.x, b.max.y - b.min.y) / 2.0,
                )
            }
        };
        let shape_of = match w {
            game::Footprint::Circle { .. } => Shape::Cylinder,
            game::Footprint::Aabb(_) | game::Footprint::Segment { .. } => Shape::Box,
        };
        out.push(shape(
            shape_of,
            Vec3::new(center.x, 0.006, center.y),
            Vec3::new(half.x * 2.0 + 1.2, 0.012, half.y * 2.0 + 1.2),
            0.0,
            bank,
            Material::Stone,
        ));
        out.push(shape(
            shape_of,
            Vec3::new(center.x, 0.03, center.y),
            Vec3::new(half.x * 2.0, 0.02, half.y * 2.0),
            0.0,
            surface,
            Material::Water,
        ));
    }
}

const RIVER: [f32; 3] = [0.3, 0.38, 0.26];
const SEA: [f32; 3] = [0.2, 0.5, 0.62];
const SHORE_SAND: [f32; 3] = [0.8, 0.74, 0.56];

/// A fallen trunk along the long side of `size`, its cut ends paler,
/// moss along its back.
fn log(c: Vec3, size: Vec3, d: &mut Dice, out: &mut Vec<Instance>) {
    let long_x = size.x >= size.z;
    let (length, thick) = if long_x {
        (size.x, size.z.min(size.y))
    } else {
        (size.z, size.x.min(size.y))
    };
    let axis = if long_x { Vec3::X } else { Vec3::Z };
    let mid = Vec3::new(c.x, c.y - size.y / 2.0 + thick / 2.0, c.z);
    let (a, b) = (mid - axis * (length / 2.0), mid + axis * (length / 2.0));
    let bark = scale(BARK, d.range(0.8, 1.0));
    out.push(along(Shape::Cylinder, a, b, thick, bark, Material::Bark));
    for end in [a, b] {
        let inward = (mid - end).normalize_or(Vec3::Y) * 0.02;
        out.push(along(
            Shape::Cylinder,
            end,
            end + inward,
            thick * 0.92,
            [0.78, 0.64, 0.45],
            Material::Wood,
        ));
    }
    out.push(along(
        Shape::Cylinder,
        a.lerp(b, 0.2) + Vec3::Y * (thick * 0.38),
        a.lerp(b, 0.75) + Vec3::Y * (thick * 0.38),
        thick * 0.5,
        MOSS,
        Material::Foliage,
    ));
}
/// A mountain on the horizon: a broad stone cone under a cap of snow, with
/// shoulders to either side.
fn peak(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    let (w, h) = (size.x, size.y);
    let y0 = c.y - h / 2.0;
    let cone = |at: Vec3, w: f32, h: f32, color, m| {
        shape(Shape::Cone, at, Vec3::new(w, h, w), 0.0, color, m)
    };
    out.push(cone(
        Vec3::new(c.x, y0 + h / 2.0, c.z),
        w,
        h,
        color,
        Material::Stone,
    ));
    // The top share of the same cone, a hair larger, in snow.
    let cap = 0.3;
    out.push(cone(
        Vec3::new(c.x, y0 + h * (1.0 - cap / 2.0), c.z),
        w * cap * 1.02,
        h * cap,
        SNOW,
        Material::Plain,
    ));
    let turn = d.range(0.0, TAU);
    for side in [0.0, std::f32::consts::PI] {
        let a = turn + side + d.range(-0.4, 0.4);
        let sw = w * d.range(0.45, 0.6);
        let sh = h * d.range(0.45, 0.6);
        let at = Vec3::new(
            c.x + a.sin() * w * 0.35,
            y0 + sh / 2.0,
            c.z + a.cos() * w * 0.35,
        );
        out.push(cone(at, sw, sh, scale(color, 0.9), Material::Stone));
    }
}

/// A climbing wall's block, studded with bright holds on every side.
fn holds(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    out.push(shape(Shape::Box, c, size, 0.0, color, Material::Stone));
    let y0 = c.y - size.y / 2.0;
    for (normal, width) in [
        (Vec3::X, size.z),
        (Vec3::NEG_X, size.z),
        (Vec3::Z, size.x),
        (Vec3::NEG_Z, size.x),
    ] {
        let across = Vec3::Y.cross(normal);
        let half = normal.abs().dot(size) / 2.0;
        let n = ((width * size.y * 1.5) as usize).clamp(1, MAX_REPEAT);
        for _ in 0..n {
            let at = c
                + normal * half
                + across * (d.range(-0.45, 0.45) * width)
                + Vec3::Y * (y0 + d.range(0.1, 0.92) * size.y - c.y);
            let s = d.range(0.09, 0.15);
            let tint = HOLD[(d.next() * HOLD.len() as f32) as usize % HOLD.len()];
            out.push(shape(
                Shape::Blob,
                at,
                Vec3::new(s, s * 0.8, s * 0.7),
                d.range(0.0, TAU),
                tint,
                Material::Plain,
            ));
        }
    }
}

/// A rocky block: the box itself in stone, and rough rocks broken along
/// its top so its outline is not ruled straight.
fn rock_face(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    out.push(shape(Shape::Box, c, size, 0.0, color, Material::Stone));
    let long_x = size.x >= size.z;
    let (length, across) = if long_x {
        (size.x, size.z)
    } else {
        (size.z, size.x)
    };
    let axis = if long_x { Vec3::X } else { Vec3::Z };
    let n = ((length / 1.6).ceil().max(1.0) as usize).min(MAX_REPEAT);
    let step = length / n as f32;
    let top = c.y + size.y / 2.0;
    for i in 0..n {
        let t = -length / 2.0 + (i as f32 + d.range(0.3, 0.7)) * step;
        let s = step * d.range(0.9, 1.3);
        let rock = Vec3::new(s, d.range(0.25, 0.5), across * d.range(0.9, 1.2));
        let dims = if long_x {
            rock
        } else {
            Vec3::new(rock.z, rock.y, rock.x)
        };
        out.push(shape(
            Shape::Blob,
            c + axis * t + Vec3::Y * (top - c.y - 0.05),
            dims,
            if d.chance(0.5) {
                0.0
            } else {
                std::f32::consts::PI
            },
            scale(color, d.range(0.85, 1.12)),
            Material::Stone,
        ));
    }
}

/// A big top: its drum walled in its colour with a door, a striped cone of
/// a roof, a scalloped trim, and a pennant on a pole.
fn big_top(c: Vec3, size: Vec3, color: [f32; 3], d: &mut Dice, out: &mut Vec<Instance>) {
    let (w, h) = (size.x, size.y);
    let y0 = c.y - h / 2.0;
    out.push(shape(
        Shape::Cylinder,
        c,
        size,
        0.0,
        color,
        Material::Fabric,
    ));
    let roof = w * 0.42;
    out.push(shape(
        Shape::Cone,
        Vec3::new(c.x, y0 + h + roof / 2.0, c.z),
        Vec3::new(w * 1.06, roof, w * 1.06),
        0.0,
        color,
        Material::Fabric,
    ));
    // White panels down the roof between coloured ones.
    let panels = 8;
    for k in 0..panels {
        let a = k as f32 / panels as f32 * TAU;
        let rim = Vec3::new(
            c.x + a.sin() * w * 0.52,
            y0 + h + 0.02,
            c.z + a.cos() * w * 0.52,
        );
        let tip = Vec3::new(c.x, y0 + h + roof, c.z);
        out.push(along(
            Shape::Prism,
            rim,
            tip,
            w * 0.12,
            TRIM,
            Material::Fabric,
        ));
    }
    out.push(shape(
        Shape::Torus,
        Vec3::new(c.x, y0 + h, c.z),
        Vec3::new(w * 1.08, 0.5, w * 1.08),
        0.0,
        TRIM,
        Material::Fabric,
    ));
    let door = d.range(0.0, TAU);
    out.push(shape(
        Shape::Box,
        Vec3::new(
            c.x + door.sin() * w * 0.5,
            y0 + 0.9,
            c.z + door.cos() * w * 0.5,
        ),
        Vec3::new(1.2, 1.8, 0.06),
        door,
        [0.08, 0.06, 0.06],
        Material::Fabric,
    ));
    let pole = Vec3::new(c.x, y0 + h + roof, c.z);
    out.push(along(
        Shape::Cylinder,
        pole,
        pole + Vec3::Y * 1.2,
        0.05,
        STEEL,
        Material::Metal,
    ));
    out.push(shape(
        Shape::Prism,
        pole + Vec3::new(0.3, 1.0, 0.0),
        Vec3::new(0.25, 0.6, 0.02),
        0.0,
        HOLD[(d.next() * HOLD.len() as f32) as usize % HOLD.len()],
        Material::Fabric,
    ));
}

/// A canopy over a pavilion or carousel: the drum `size` across, a low
/// cone of a roof over it, a scalloped hem, and a gold finial.
fn canopy(c: Vec3, size: Vec3, color: [f32; 3], out: &mut Vec<Instance>) {
    let (w, h) = (size.x, size.y);
    let top = c.y + h / 2.0;
    out.push(shape(
        Shape::Cylinder,
        c,
        size,
        0.0,
        color,
        Material::Fabric,
    ));
    let roof = w * 0.28;
    out.push(shape(
        Shape::Cone,
        Vec3::new(c.x, top + roof / 2.0, c.z),
        Vec3::new(w * 1.04, roof, w * 1.04),
        0.0,
        color,
        Material::Fabric,
    ));
    out.push(shape(
        Shape::Torus,
        Vec3::new(c.x, c.y - h / 2.0, c.z),
        Vec3::new(w * 1.02, 0.4, w * 1.02),
        0.0,
        TRIM,
        Material::Fabric,
    ));
    out.push(shape(
        Shape::Sphere,
        Vec3::new(c.x, top + roof + 0.08, c.z),
        Vec3::splat(0.2),
        0.0,
        [0.95, 0.78, 0.3],
        Material::Metal,
    ));
}

/// A great wheel standing in the plane of the box `size` (thin along X or
/// Z): twin rims, spokes from the hub, struts down to the ground, and
/// bulbs around the rim.
fn great_wheel(c: Vec3, size: Vec3, out: &mut Vec<Instance>) {
    let in_x = size.z <= size.x;
    let r = (size.y / 2.0 - 0.5).max(0.5);
    // `u` runs along the wheel's plane, `v` through its axle.
    let (u, v) = if in_x {
        (Vec3::X, Vec3::Z)
    } else {
        (Vec3::Z, Vec3::X)
    };
    // Rims as runs of short tubes: a scaled `Ring` would thicken with its
    // diameter.
    const ARCS: usize = 32;
    let on_rim = |radius: f32, k: usize| {
        let a = k as f32 / ARCS as f32 * TAU;
        u * (a.sin() * radius) - Vec3::Y * (a.cos() * radius)
    };
    for side in [-0.35, 0.35] {
        for (radius, tube) in [(r, 0.14), (r * 0.55, 0.09)] {
            for k in 0..ARCS {
                out.push(along(
                    Shape::Cylinder,
                    c + v * side + on_rim(radius, k),
                    c + v * side + on_rim(radius, k + 1),
                    tube,
                    STEEL,
                    Material::Metal,
                ));
            }
        }
    }
    out.push(along(
        Shape::Cylinder,
        c - v * 0.6,
        c + v * 0.6,
        0.5,
        STEEL,
        Material::Metal,
    ));
    const SPOKES: usize = 16;
    for k in 0..SPOKES {
        let a = k as f32 / SPOKES as f32 * TAU;
        let rim = u * (a.sin() * r) - Vec3::Y * (a.cos() * r);
        for side in [-0.35, 0.35] {
            out.push(along(
                Shape::Cylinder,
                c + v * side,
                c + v * side + rim,
                0.06,
                STEEL,
                Material::Metal,
            ));
        }
        out.push(shape(
            Shape::Sphere,
            c + rim * 1.0 + v * 0.42,
            Vec3::splat(0.16),
            0.0,
            BULB[k % BULB.len()],
            Material::Glow,
        ));
    }
    let ground = Vec3::new(c.x, 0.0, c.z);
    for side in [-1.0, 1.0] {
        for lean in [-1.0, 1.0] {
            out.push(along(
                Shape::Cylinder,
                c + v * (side * 0.6),
                ground + v * (side * 1.6) + u * (lean * r * 0.45),
                0.18,
                STEEL,
                Material::Metal,
            ));
        }
    }
}

/// A gondola cabin on its floor `size` across: rails at knee height and a
/// roof on corner posts, high enough to stand under.
fn gondola(c: Vec3, size: Vec3, color: [f32; 3], out: &mut Vec<Instance>) {
    out.push(shape(Shape::Box, c, size, 0.0, color, Material::Metal));
    let floor = c.y + size.y / 2.0;
    let (hx, hz) = (size.x / 2.0 - 0.04, size.z / 2.0 - 0.04);
    for (dx, dz) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
        let at = Vec3::new(c.x + dx * hx, floor, c.z + dz * hz);
        out.push(along(
            Shape::Cylinder,
            at,
            at + Vec3::Y * 1.45,
            0.05,
            STEEL,
            Material::Metal,
        ));
    }
    for (center, dims) in [
        (
            Vec3::new(c.x, floor + 0.4, c.z + hz),
            Vec3::new(size.x, 0.05, 0.05),
        ),
        (
            Vec3::new(c.x, floor + 0.4, c.z - hz),
            Vec3::new(size.x, 0.05, 0.05),
        ),
        (
            Vec3::new(c.x + hx, floor + 0.4, c.z),
            Vec3::new(0.05, 0.05, size.z),
        ),
        (
            Vec3::new(c.x - hx, floor + 0.4, c.z),
            Vec3::new(0.05, 0.05, size.z),
        ),
    ] {
        out.push(shape(Shape::Box, center, dims, 0.0, STEEL, Material::Metal));
    }
    out.push(shape(
        Shape::Box,
        Vec3::new(c.x, floor + 1.5, c.z),
        Vec3::new(size.x + 0.12, 0.1, size.z + 0.12),
        0.0,
        color,
        Material::Fabric,
    ));
}

const PAD_BASE: [f32; 3] = [0.2, 0.21, 0.23];
const PAD_COIL: [f32; 3] = [0.55, 0.57, 0.6];
const PAD_TOP: [f32; 3] = [0.34, 0.36, 0.4];

/// A jump pad `radius` across at `at`: a steel plate sprung on a coil over
/// a heavy base, its rim and a target at its heart lit `glow`.
pub fn pad(at: Vec3, radius: f32, glow: [f32; 3], out: &mut Vec<Instance>) {
    let d = 2.0 * radius;
    out.push(shape(
        Shape::Cylinder,
        at + Vec3::Y * 0.12,
        Vec3::new(d * 0.98, 0.04, d * 0.98),
        0.0,
        PAD_TOP,
        Material::Metal,
    ));
    out.push(shape(
        Shape::Ring,
        at + Vec3::Y * 0.135,
        Vec3::new(d, 0.9, d),
        0.0,
        glow,
        Material::Glow,
    ));
    out.push(shape(
        Shape::Cylinder,
        at + Vec3::Y * 0.142,
        Vec3::new(d * 0.32, 0.01, d * 0.32),
        0.0,
        glow,
        Material::Glow,
    ));
    out.push(shape(
        Shape::Cylinder,
        at + Vec3::Y * 0.025,
        Vec3::new(d * 1.04, 0.05, d * 1.04),
        0.0,
        PAD_BASE,
        Material::Metal,
    ));
    for k in 0..2 {
        out.push(shape(
            Shape::Ring,
            at + Vec3::Y * (0.055 + 0.025 * k as f32),
            Vec3::new(d * 0.7, 0.35, d * 0.7),
            0.0,
            PAD_COIL,
            Material::Metal,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn centre(i: &Instance) -> Vec3 {
        i.model.transform_point3(Vec3::ZERO)
    }

    /// The farthest any corner of `i`'s unit cube reaches from its centre,
    /// on the ground plane and up.
    fn reach(i: &Instance) -> (f32, f32) {
        let mut flat: f32 = 0.0;
        let mut top = f32::MIN;
        for x in [-0.5f32, 0.5] {
            for y in [-0.5f32, 0.5] {
                for z in [-0.5f32, 0.5] {
                    let p = i.model.transform_point3(Vec3::new(x, y, z));
                    flat = flat.max(p.x.abs().max(p.z.abs()));
                    top = top.max(p.y);
                }
            }
        }
        (flat, top)
    }

    fn prop(
        shape: game::Shape,
        center: [f32; 3],
        size: [f32; 3],
        material: game::Material,
    ) -> Prop {
        Prop {
            shape,
            center: game::Vec3::new(center[0], center[1], center[2]),
            size: game::Vec3::new(size[0], size[1], size[2]),
            color: [60, 130, 60],
            material,
            yaw: 0.0,
        }
    }

    fn dressed(kind: SceneKind, p: &Prop) -> Vec<Instance> {
        dressed_all(kind, p).0
    }

    fn dressed_all(kind: SceneKind, p: &Prop) -> (Vec<Instance>, Vec<Placed>) {
        let (mut out, mut models) = (Vec::new(), Vec::new());
        super::prop(kind, p, &mut out, &mut models);
        (out, models)
    }

    /// The box `m`'s crown fills once placed, turned back square: its
    /// centre and size.
    fn placed_box(m: &Placed) -> (Vec3, Vec3) {
        let (lo, hi) = m.model.crown();
        let turn = m.turn;
        let mid = m.at + turn * ((lo + hi) * 0.5 * m.scale);
        (mid, (hi - lo) * m.scale)
    }

    #[test]
    fn a_bush_or_boulder_is_a_model_filling_its_drum() {
        art::installed();
        art::installed();
        for (material, spread, y, size) in [
            (game::Material::Foliage, BUSH_SPREAD, 0.5, [1.6, 1.0, 1.6]),
            (game::Material::Stone, 1.0, 0.6, [2.0, 1.2, 1.4]),
        ] {
            let p = prop(game::Shape::Cylinder, [3.0, y, -2.0], size, material);
            let (shapes, models) = dressed_all(SceneKind::Forest, &p);
            assert!(shapes.is_empty() && models.len() == 1, "{material:?}");
            let (mid, extent) = placed_box(&models[0]);
            let want = Vec3::from(size) * spread;
            assert!(
                extent.abs_diff_eq(want, 1e-3),
                "{material:?}: {extent} not {want}"
            );
            // Centred over the drum, its floor on the drum's floor.
            assert!(Vec2::new(mid.x - 3.0, mid.z + 2.0).length() < 1e-3, "{mid}");
            let floor = mid.y - extent.y / 2.0;
            assert!((floor - (y - size[1] / 2.0)).abs() < 1e-3, "floor {floor}");
        }
    }

    #[test]
    fn a_crown_is_leafy_clumps_that_stay_over_its_drum_and_under_its_top() {
        let p = prop(
            game::Shape::Cylinder,
            [0.0, 2.6, 0.0],
            [3.0, 1.6, 3.0],
            game::Material::Foliage,
        );
        let leaves = dressed(SceneKind::Park, &p);
        assert!(leaves.len() >= 8, "{} clumps", leaves.len());
        for i in &leaves {
            assert_eq!((i.shape, i.material), (Shape::Blob, Material::Foliage));
            let c = centre(i);
            assert!(c.x.hypot(c.z) < 1.5, "{c} over the drum");
            assert!(c.y > 1.8 && c.y < 3.4, "{c} inside its height");
        }
        let top = leaves.iter().map(|i| reach(i).1).fold(f32::MIN, f32::max);
        assert!(top < 3.4 + 0.6, "top {top}: an avatar on it is not buried");
    }

    #[test]
    fn the_same_prop_dresses_the_same_way_every_time() {
        art::installed();
        art::installed();
        let p = prop(
            game::Shape::Cylinder,
            [4.0, 0.5, -2.0],
            [1.6, 1.0, 1.6],
            game::Material::Foliage,
        );
        assert_eq!(
            dressed_all(SceneKind::Park, &p),
            dressed_all(SceneKind::Park, &p)
        );
        let q = prop(
            game::Shape::Cylinder,
            [-4.0, 0.5, 2.0],
            [1.6, 1.0, 1.6],
            game::Material::Foliage,
        );
        assert_ne!(
            dressed_all(SceneKind::Park, &p),
            dressed_all(SceneKind::Park, &q),
            "two bushes differ"
        );
    }

    #[test]
    fn a_hedge_covers_its_whole_length_without_spilling_far_past_it() {
        let p = prop(
            game::Shape::Box,
            [0.0, 0.7, 0.0],
            [6.0, 1.4, 1.2],
            game::Material::Foliage,
        );
        let parts = dressed(SceneKind::Park, &p);
        let xs: Vec<f32> = parts.iter().map(|i| centre(i).x).collect();
        assert!(
            xs.iter().any(|&x| x < -2.5) && xs.iter().any(|&x| x > 2.5),
            "end to end"
        );
        for i in &parts {
            let c = centre(i);
            assert!(c.x.abs() < 3.2 && c.z.abs() < 0.2, "{c} along it");
            assert!(reach(i).1 < 1.4 + 0.3, "no taller than it, give or take");
        }
    }

    #[test]
    fn a_park_trunk_is_bark_on_a_flare_and_other_wood_is_left_alone() {
        let post = prop(
            game::Shape::Cylinder,
            [0.0, 0.9, 0.0],
            [0.6, 1.8, 0.6],
            game::Material::Wood,
        );
        let tree = dressed(SceneKind::Park, &post);
        assert!(tree.len() > 2);
        assert!(tree.iter().all(|i| i.material == Material::Bark));
        assert!(
            tree.iter().any(|i| i.shape == Shape::Cone),
            "a flare and limbs"
        );
        let leg = dressed(SceneKind::Kitchen, &post);
        assert_eq!(leg.len(), 1);
        assert_eq!(
            (leg[0].shape, leg[0].material),
            (Shape::Cylinder, Material::Wood)
        );
    }

    #[test]
    fn the_living_room_draws_one_fir_filling_its_size_lit_by_tree_and_fire() {
        art::installed();
        let world = game::World::generate(SceneKind::LivingRoom, 3);
        let (mut out, mut models) = (Vec::new(), Vec::new());
        for p in &world.props {
            super::prop(world.kind, p, &mut out, &mut models);
        }
        let [fir] = models.as_slice() else {
            panic!("one model, not {}", models.len());
        };
        assert_eq!(fir.model, Model::Fir.into());
        assert!(fir.at.abs_diff_eq(Vec3::ZERO, 1e-4), "{}", fir.at);
        let tall = fir.scale.y * Model::Fir.height();
        assert!((tall - 29.0).abs() < 1e-3, "{tall}");
        assert_eq!(lights(&world).len(), 2, "tree and fire");
        let kitchen = game::World::generate(SceneKind::Kitchen, 3);
        assert!(lights(&kitchen).is_empty());
    }

    #[test]
    fn sydneys_shells_and_bridge_are_drawn_turned_as_the_world_has_them() {
        art::installed();
        let world = game::World::generate(SceneKind::Sydney, 3);
        let (mut out, mut models) = (Vec::new(), Vec::new());
        for p in &world.props {
            super::prop(world.kind, p, &mut out, &mut models);
        }
        let shells = models.iter().filter(|m| m.model == Model::Shell.into());
        assert_eq!(shells.count(), 12);
        assert!(models.iter().all(|m| m.model != Model::Fir.into()));
        assert!(out.len() < 16_000, "{} shapes", out.len());
        assert!(lights(&world).is_empty(), "no Christmas lamps");

        // A plain turned box keeps its turn: its long side runs along X.
        let mut plank = prop(
            game::Shape::Box,
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 6.0],
            game::Material::Stone,
        );
        plank.yaw = std::f32::consts::FRAC_PI_2;
        let drawn = dressed(SceneKind::Sydney, &plank);
        let end = drawn[0].model.transform_point3(Vec3::new(0.0, 0.0, 0.5));
        assert!((end.x.abs() - 3.0).abs() < 1e-4, "{end}");
    }

    #[test]
    fn curb_stones_run_along_the_pool_edge() {
        let pool = prop(
            game::Shape::Cylinder,
            [0.0, 0.02, 0.0],
            [2.0, 0.04, 2.0],
            game::Material::Water,
        );
        let parts = dressed(SceneKind::City, &pool);
        assert!(parts.len() > 1);
        for stone in parts.iter().filter(|i| i.material == Material::Stone) {
            let radial = centre(stone) * Vec3::new(1.0, 0.0, 1.0);
            assert!(stone.model.x_axis.truncate().dot(radial).abs() < 1e-5);
        }
    }

    #[test]
    fn every_pool_keeps_its_water_where_the_spring_is_and_its_bank_low() {
        let p = prop(
            game::Shape::Cylinder,
            [2.0, 0.02, 3.0],
            [2.0, 0.04, 2.0],
            game::Material::Water,
        );
        for kind in SceneKind::ALL {
            let parts = dressed(kind, &p);
            let water: Vec<&Instance> = parts
                .iter()
                .filter(|i| i.material == Material::Water)
                .collect();
            assert!(
                water
                    .iter()
                    .any(|i| centre(i).abs_diff_eq(Vec3::new(2.0, 0.02, 3.0), 1e-5)),
                "{kind:?}: the spring itself"
            );
            for i in &parts {
                assert!(
                    reach(i).1 < 0.6,
                    "{kind:?}: {:?} low enough to see over",
                    i.shape
                );
            }
        }
    }

    #[test]
    fn a_city_building_has_windows_on_every_side_but_a_low_wall_does_not() {
        let tower = prop(
            game::Shape::Box,
            [0.0, 4.0, 0.0],
            [6.0, 8.0, 4.0],
            game::Material::Brick,
        );
        let parts = dressed(SceneKind::City, &tower);
        let glass: Vec<Vec3> = parts
            .iter()
            .filter(|i| i.color == GLASS)
            .map(centre)
            .collect();
        for (side, hit) in [
            ("east", glass.iter().any(|c| c.x > 3.0)),
            ("west", glass.iter().any(|c| c.x < -3.0)),
            ("north", glass.iter().any(|c| c.z > 2.0)),
            ("south", glass.iter().any(|c| c.z < -2.0)),
        ] {
            assert!(hit, "windows on the {side}");
        }
        assert!(
            glass.iter().all(|c| c.y > 0.5 && c.y < 8.0),
            "between plinth and roof"
        );
        let fence = prop(
            game::Shape::Box,
            [0.0, 1.5, 0.0],
            [10.0, 3.0, 0.5],
            game::Material::Concrete,
        );
        assert!(
            dressed(SceneKind::City, &fence)
                .iter()
                .all(|i| i.color != GLASS)
        );
    }

    #[test]
    fn a_tall_crown_is_a_pine_of_cones_inside_its_drum() {
        let p = prop(
            game::Shape::Cylinder,
            [0.0, 3.75, 0.0],
            [2.4, 4.5, 2.4],
            game::Material::Foliage,
        );
        let tiers = dressed(SceneKind::Forest, &p);
        assert!(tiers.len() >= 3);
        for i in &tiers {
            assert_eq!(i.shape, Shape::Cone);
            let c = centre(i);
            let flat = c.x.hypot(c.z) + i.model.x_axis.truncate().length() / 2.0;
            let top = reach(i).1;
            assert!(flat <= 1.2 + 1e-4, "{flat} within the drum");
            assert!(top <= 6.0 + 1e-4, "{top} under the drum's top");
        }
        let trunk = prop(
            game::Shape::Cylinder,
            [0.0, 0.75, 0.0],
            [0.5, 1.5, 0.5],
            game::Material::Wood,
        );
        assert!(
            dressed(SceneKind::Forest, &trunk)
                .iter()
                .all(|i| centre(i).y < 1.0),
            "a pine's trunk grows no limbs"
        );
    }

    #[test]
    fn the_great_wheel_stands_in_its_plane_around_its_hub() {
        for (size, thin_x) in [([11.0, 11.0, 0.3], false), ([0.3, 11.0, 11.0], true)] {
            let p = prop(
                game::Shape::Box,
                [2.0, 6.5, -3.0],
                size,
                game::Material::Metal,
            );
            let parts = dressed(SceneKind::Carnival, &p);
            assert!(parts.len() > 30, "rims, spokes, and bulbs");
            for i in parts.iter().filter(|i| i.material == Material::Glow) {
                let c = centre(i) - Vec3::new(2.0, 6.5, -3.0);
                let (across, inplane) = if thin_x { (c.x, c.z) } else { (c.z, c.x) };
                assert!(across.abs() < 0.6, "{c}: bulbs on the rim's plane");
                assert!((inplane.hypot(c.y) - 5.0).abs() < 0.1, "{c}: on the rim");
            }
            assert!(
                parts.iter().all(|i| centre(i).y > -0.01),
                "nothing below the ground"
            );
        }
    }

    #[test]
    fn a_big_tops_roof_and_canopies_rise_only_above_their_drums() {
        let tent = prop(
            game::Shape::Cylinder,
            [0.0, 1.4, 0.0],
            [6.0, 2.8, 6.0],
            game::Material::Fabric,
        );
        let parts = dressed(SceneKind::Carnival, &tent);
        assert!(parts.iter().any(|i| i.shape == Shape::Cone), "a roof");
        for i in &parts {
            assert!(reach(i).0 < 3.6, "{:?} stays over the tent", i.shape);
        }
        let canopy = prop(
            game::Shape::Cylinder,
            [0.0, 2.225, 0.0],
            [4.4, 0.25, 4.4],
            game::Material::Fabric,
        );
        let parts = dressed(SceneKind::Carnival, &canopy);
        // How far below its centre each unit shape reaches.
        let below = |s: Shape| match s {
            Shape::Torus => 0.15,
            Shape::Ring => 0.04,
            _ => 0.5,
        };
        let lowest = parts
            .iter()
            .map(|i| {
                i.model
                    .transform_point3(Vec3::new(0.0, -below(i.shape), 0.0))
                    .y
            })
            .fold(f32::MAX, f32::min);
        assert!(lowest > 1.9, "{lowest}: room to hide underneath");
    }

    #[test]
    fn a_vast_prop_dresses_in_a_bounded_number_of_shapes() {
        let vast = [1e6, 1e6, 1e6];
        for (shape, material) in [
            (game::Shape::Cylinder, game::Material::Water),
            (game::Shape::Box, game::Material::Foliage),
            (game::Shape::Box, game::Material::Brick),
        ] {
            for kind in SceneKind::ALL {
                let parts = dressed(kind, &prop(shape, [0.0, 5e5, 0.0], vast, material));
                assert!(parts.len() < 4000, "{kind:?} {material:?}: {}", parts.len());
            }
        }
    }

    #[test]
    fn a_pad_sits_on_its_surface_with_a_glowing_rim_and_heart() {
        let mut out = Vec::new();
        pad(Vec3::new(3.0, 1.5, -2.0), 0.7, [0.2, 0.9, 1.0], &mut out);
        let glows: Vec<&Instance> = out
            .iter()
            .filter(|i| i.material == Material::Glow)
            .collect();
        assert_eq!(glows.len(), 2, "rim and heart");
        for i in &out {
            let c = centre(i);
            assert!(
                Vec3::new(c.x - 3.0, 0.0, c.z + 2.0).length() < 1e-5,
                "{c} centred"
            );
            assert!(c.y >= 1.5 && c.y < 1.7, "{c} on the surface");
        }
    }
}
