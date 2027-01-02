//! Hand-built models at an avatar's scale (one stands 0.98 tall): water
//! toys, food, and potions. Each is a list of instances in its own frame, which
//! `draw` places in the world.
//!
//! The players are children, so whatever the rules call a `Weapon` is drawn
//! as a toy: a bright plastic water gun or a water balloon, never anything
//! that could pass for real. A toy's frame has its grip at the origin, its
//! nozzle toward +X, and +Y up. A dish or bottle stands on the origin with +Y up.

use std::f32::consts::{FRAC_PI_2, PI};

use game::{Dish, Potion, Weapon};
use glam::{Mat4, Quat, Vec3};
use lightrender::scene::along;
use lightrender::{Instance, Material, Shape};

const NOZZLE: [f32; 3] = [1.0, 0.45, 0.05];
const LIME: [f32; 3] = [0.45, 0.85, 0.15];
const SKY: [f32; 3] = [0.1, 0.55, 0.95];
const PINK: [f32; 3] = [0.98, 0.3, 0.6];
const SUNNY: [f32; 3] = [1.0, 0.82, 0.1];
const TEAL: [f32; 3] = [0.05, 0.75, 0.7];
/// Water, in a tank, in a stream, or in a splash.
pub const WATER: [f32; 3] = [0.35, 0.75, 1.0];

const CASING: [f32; 3] = [0.16, 0.17, 0.2];
/// A torch's lit lens.
pub const LENS: [f32; 3] = [1.0, 0.95, 0.7];
/// The lettering on a seeker's shirt.
pub const INK: [f32; 3] = [0.98, 0.98, 0.95];

/// Each toy's glow: on its rack's rim, and on the toy.
pub fn accent(weapon: Weapon) -> [f32; 3] {
    match weapon {
        Weapon::Daggers => [0.85, 0.95, 1.0],
        Weapon::Bow => [1.0, 0.85, 0.2],
        Weapon::Pistol => [0.4, 1.0, 0.5],
        Weapon::Rifle => [0.35, 0.65, 1.0],
        Weapon::MachineGun => [1.0, 0.35, 0.25],
    }
}

fn part(shape: Shape, model: Mat4, color: [f32; 3], m: Material) -> Instance {
    Instance {
        model,
        ..Instance::new(shape, Vec3::ZERO, Vec3::ONE, 0.0, color).with_material(m)
    }
}

/// `shape` centred on `at`, `size` across, turned `turn`.
fn turned(
    shape: Shape,
    at: [f32; 3],
    size: [f32; 3],
    turn: Quat,
    color: [f32; 3],
    m: Material,
) -> Instance {
    part(
        shape,
        Mat4::from_scale_rotation_translation(Vec3::from(size), turn, Vec3::from(at)),
        color,
        m,
    )
}

/// A box tipped `angle` radians about Z: positive leans its top toward -X.
fn tilted(at: [f32; 3], size: [f32; 3], angle: f32, color: [f32; 3], m: Material) -> Instance {
    turned(Shape::Box, at, size, Quat::from_rotation_z(angle), color, m)
}

/// A round `shape` with its axis along X from `x0` to `x1` at height `y`,
/// `d` across. A cone's tip points toward `x1`.
fn bar(shape: Shape, x0: f32, x1: f32, y: f32, d: f32, color: [f32; 3], m: Material) -> Instance {
    let turn = Quat::from_rotation_z(if x1 >= x0 { -FRAC_PI_2 } else { FRAC_PI_2 });
    turned(
        shape,
        [(x0 + x1) / 2.0, y, 0.0],
        [d, (x1 - x0).abs(), d],
        turn,
        color,
        m,
    )
}

/// A ring around the X axis at `x`, `d` across.
fn collar(x: f32, y: f32, d: f32, thick: f32, color: [f32; 3], m: Material) -> Instance {
    turned(
        Shape::Ring,
        [x, y, 0.0],
        [d, thick / 0.08, d],
        Quat::from_rotation_z(-FRAC_PI_2),
        color,
        m,
    )
}

/// A small electric torch, in a toy's frame. It throws no beam.
pub fn torch() -> Vec<Instance> {
    use Material::{Glow, Plain};
    use Shape::Cylinder;
    vec![
        bar(Cylinder, -0.05, 0.08, 0.0, 0.034, SUNNY, Plain),
        bar(Cylinder, 0.08, 0.12, 0.0, 0.056, CASING, Plain),
        bar(Cylinder, 0.12, 0.124, 0.0, 0.046, LENS, Glow),
    ]
}

/// A side of a shirt in its wearer's chest frame, +Z ahead: an upright
/// curve round the body.
#[derive(Copy, Clone, Debug)]
pub struct Side {
    /// 1 on the chest, -1 on the back.
    ahead: f32,
    /// The middle of the word, up from the chest joint.
    y: f32,
    /// How far out the cloth is at the middle.
    out: f32,
    /// How fast it falls away to the sides.
    curve: f32,
}

pub const CHEST: Side = Side {
    ahead: 1.0,
    y: 0.0,
    out: 0.058,
    curve: 3.0,
};
pub const BACK: Side = Side {
    ahead: -1.0,
    y: 0.0,
    out: 0.057,
    curve: 3.0,
};

type Stroke = [[f32; 2]; 2];
/// Letters as strokes on a grid 2 wide and 4 tall, from the bottom left.
const S: &[Stroke] = &[
    [[0.0, 4.0], [2.0, 4.0]],
    [[0.0, 4.0], [0.0, 2.0]],
    [[0.0, 2.0], [2.0, 2.0]],
    [[2.0, 2.0], [2.0, 0.0]],
    [[2.0, 0.0], [0.0, 0.0]],
];
const E: &[Stroke] = &[
    [[0.0, 0.0], [0.0, 4.0]],
    [[0.0, 4.0], [2.0, 4.0]],
    [[0.0, 2.0], [1.7, 2.0]],
    [[0.0, 0.0], [2.0, 0.0]],
];
const K: &[Stroke] = &[
    [[0.0, 0.0], [0.0, 4.0]],
    [[0.0, 1.7], [2.0, 4.0]],
    [[0.6, 2.4], [2.0, 0.0]],
];
const R: &[Stroke] = &[
    [[0.0, 0.0], [0.0, 4.0]],
    [[0.0, 4.0], [2.0, 4.0]],
    [[2.0, 4.0], [2.0, 2.0]],
    [[2.0, 2.0], [0.0, 2.0]],
    [[0.8, 2.0], [2.0, 0.0]],
];
const WORD: [&[Stroke]; 6] = [S, E, E, K, E, R];
/// From one letter to the next, in grid squares, and a square's size.
const PITCH: f32 = 3.2;
const SQUARE: [f32; 2] = [0.005, 0.009];
const PEN: f32 = 0.0042;

/// "SEEKER" printed on `side` of a shirt.
pub fn seeker(side: Side) -> Vec<Instance> {
    let wide = PITCH * (WORD.len() - 1) as f32 + 2.0;
    let spot = |[x, y]: [f32; 2]| {
        let x = (x - wide / 2.0) * SQUARE[0];
        let z = side.out - side.curve * x * x;
        Vec3::new(
            x * side.ahead,
            side.y + (y - 2.0) * SQUARE[1],
            z * side.ahead,
        )
    };
    WORD.iter()
        .enumerate()
        .flat_map(|(i, letter)| {
            let at = move |[x, y]: [f32; 2]| [x + PITCH * i as f32, y];
            letter.iter().map(move |&[a, b]| (at(a), at(b)))
        })
        .map(|(a, b)| along(Shape::Box, spot(a), spot(b), PEN, INK, Material::Fabric))
        .collect()
}

/// A toy at an avatar's scale. A balloon has every part on the X axis's
/// vertical plane, so one thrown flies true along its line.
pub fn arm(weapon: Weapon) -> Vec<Instance> {
    use Material::{Glow, Plain};
    use Shape::{Cone, Cylinder, Sphere};
    let glow = accent(weapon);
    let ball = |at, size, color| turned(Sphere, at, size, Quat::IDENTITY, color, Plain);
    match weapon {
        // A water balloon, its knot at the back.
        Weapon::Daggers => vec![
            ball([0.04, 0.0, 0.0], [0.12, 0.11, 0.11], PINK),
            bar(Cone, -0.045, 0.0, 0.0, 0.035, PINK, Plain),
            collar(-0.03, 0.0, 0.034, 0.01, glow, Glow),
        ],
        // A pump squirter: one hand holds the tube, the other the plunger.
        Weapon::Bow => vec![
            ball([0.0, 0.0, 0.0], [0.06; 3], NOZZLE),
            bar(Cylinder, 0.0, 0.12, 0.0, 0.025, SUNNY, Plain),
            bar(Cylinder, 0.12, 0.44, 0.0, 0.075, TEAL, Plain),
            collar(0.13, 0.0, 0.09, 0.02, NOZZLE, Plain),
            collar(0.28, 0.0, 0.085, 0.02, glow, Glow),
            bar(Cylinder, 0.44, 0.48, 0.0, 0.04, NOZZLE, Plain),
        ],
        Weapon::Pistol => vec![
            bar(Cylinder, -0.03, 0.13, 0.05, 0.06, LIME, Plain),
            ball([0.03, 0.11, 0.0], [0.11, 0.09, 0.09], WATER),
            bar(Cylinder, 0.13, 0.17, 0.05, 0.035, NOZZLE, Plain),
            ball([0.175, 0.05, 0.0], [0.045; 3], NOZZLE),
            tilted([-0.01, -0.02, 0.0], [0.045, 0.1, 0.04], 0.25, SUNNY, Plain),
            collar(0.1, 0.05, 0.07, 0.014, glow, Glow),
        ],
        // A blaster with one long tank on top and a pump under the barrel.
        Weapon::Rifle => vec![
            bar(Cylinder, -0.02, 0.2, 0.04, 0.075, SKY, Plain),
            ball([-0.02, 0.04, 0.0], [0.075; 3], SKY),
            bar(Cylinder, 0.08, 0.2, 0.11, 0.08, WATER, Plain),
            ball([0.08, 0.11, 0.0], [0.08; 3], WATER),
            ball([0.2, 0.11, 0.0], [0.08; 3], WATER),
            bar(Cylinder, 0.2, 0.34, 0.05, 0.045, SUNNY, Plain),
            bar(Cylinder, 0.19, 0.31, 0.0, 0.055, NOZZLE, Plain),
            ball([0.35, 0.05, 0.0], [0.065; 3], NOZZLE),
            tilted([-0.01, -0.03, 0.0], [0.05, 0.1, 0.045], 0.25, SUNNY, Plain),
            collar(0.16, 0.04, 0.1, 0.018, glow, Glow),
        ],
        // A soaker: a tank each side and three nozzles.
        Weapon::MachineGun => {
            let mut parts = vec![
                bar(Cylinder, -0.01, 0.22, 0.03, 0.08, PINK, Plain),
                ball([-0.01, 0.03, 0.0], [0.08; 3], PINK),
                bar(Cylinder, 0.22, 0.27, 0.03, 0.12, SUNNY, Plain),
                tilted([-0.01, -0.05, 0.0], [0.05, 0.1, 0.045], 0.25, SUNNY, Plain),
                collar(0.2, 0.03, 0.1, 0.02, glow, Glow),
            ];
            for z in [-0.06, 0.06] {
                parts.push(ball([0.12, 0.05, z], [0.15, 0.08, 0.07], WATER));
            }
            for (y, z) in [(0.06, 0.0), (0.01, -0.03), (0.01, 0.03)] {
                parts.push(ball([0.29, y, z], [0.06, 0.045, 0.045], NOZZLE));
            }
            parts
        }
    }
}

const LEAF: [f32; 3] = [0.25, 0.5, 0.16];
const STALK: [f32; 3] = [0.35, 0.24, 0.12];
const BREAD: [f32; 3] = [0.92, 0.78, 0.55];
const CRUST: [f32; 3] = [0.7, 0.45, 0.2];
const CHOCOLATE: [f32; 3] = [0.24, 0.13, 0.06];

fn at(shape: Shape, p: [f32; 3], size: [f32; 3], color: [f32; 3]) -> Instance {
    Instance::new(shape, Vec3::from(p), Vec3::from(size), 0.0, color)
}

fn spun(shape: Shape, p: [f32; 3], size: [f32; 3], yaw: f32, color: [f32; 3]) -> Instance {
    Instance::new(shape, Vec3::from(p), Vec3::from(size), yaw, color)
}

/// A round glass bottle with a cork, its draught glowing its colour, its
/// glass a pale shell around it.
pub fn bottle(potion: Potion) -> Vec<Instance> {
    let draught = match potion {
        Potion::Swift => [0.55, 1.0, 0.25],
        Potion::Veil => [0.75, 0.45, 1.0],
        Potion::Leap => [0.25, 0.85, 1.0],
    };
    let glass = [0.82, 0.9, 0.92];
    vec![
        at(Shape::Sphere, [0.0, 0.17, 0.0], [0.34; 3], draught).with_material(Material::Glow),
        at(Shape::Cylinder, [0.0, 0.36, 0.0], [0.11, 0.1, 0.11], glass)
            .with_material(Material::Metal),
        at(Shape::Torus, [0.0, 0.41, 0.0], [0.13, 0.12, 0.13], glass)
            .with_material(Material::Metal),
        at(
            Shape::Cylinder,
            [0.0, 0.45, 0.0],
            [0.085, 0.08, 0.085],
            [0.62, 0.44, 0.26],
        )
        .with_material(Material::Wood),
        at(Shape::Cylinder, [0.0, 0.01, 0.0], [0.24, 0.02, 0.24], glass)
            .with_material(Material::Metal),
    ]
}

/// A dish at an avatar's scale, standing on the origin.
pub fn dish(d: Dish) -> Vec<Instance> {
    use Shape::{Blob, Box, Capsule, Cone, Cylinder, Prism, Sphere, Torus};
    let leafy = |i: Instance| i.with_material(Material::Foliage);
    match d {
        Dish::Berries => {
            let mut parts = vec![
                leafy(spun(Blob, [0.0, 0.012, 0.0], [0.36, 0.03, 0.24], 0.3, LEAF)),
                leafy(spun(
                    Blob,
                    [0.05, 0.016, 0.07],
                    [0.2, 0.025, 0.12],
                    1.2,
                    LEAF,
                )),
            ];
            for (i, (x, z)) in [
                (0.05, 0.0),
                (-0.05, 0.03),
                (0.0, -0.05),
                (-0.02, 0.06),
                (0.08, 0.05),
                (-0.08, -0.03),
            ]
            .into_iter()
            .enumerate()
            {
                let tone = if i % 3 == 2 {
                    [0.45, 0.08, 0.2]
                } else {
                    [0.2, 0.16, 0.48]
                };
                let y = 0.055 + if i < 3 { 0.0 } else { 0.03 };
                parts.push(at(Sphere, [x, y, z], [0.085; 3], tone));
                parts.push(at(
                    Sphere,
                    [x, y + 0.04, z],
                    [0.02, 0.012, 0.02],
                    [0.15, 0.1, 0.12],
                ));
            }
            parts
        }
        Dish::Apple => vec![
            at(
                Sphere,
                [0.0, 0.15, 0.0],
                [0.32, 0.29, 0.32],
                [0.72, 0.08, 0.06],
            ),
            // A sun-warmed blush bleeding through on one side.
            at(
                Sphere,
                [0.012, 0.152, 0.012],
                [0.3, 0.28, 0.3],
                [0.85, 0.42, 0.12],
            ),
            at(
                Cone,
                [0.0, 0.282, 0.0],
                [0.07, 0.03, 0.07],
                [0.35, 0.08, 0.05],
            ),
            Instance {
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(0.018, 0.08, 0.018),
                    Quat::from_rotation_z(0.25),
                    Vec3::new(-0.008, 0.33, 0.0),
                ),
                ..at(Cylinder, [0.0; 3], [1.0; 3], STALK)
            },
            leafy(spun(
                Blob,
                [0.045, 0.34, 0.0],
                [0.1, 0.012, 0.045],
                0.4,
                LEAF,
            )),
        ],
        Dish::Mushroom => {
            let stem = [0.94, 0.9, 0.82];
            let spot = [0.98, 0.96, 0.92];
            let mut parts = vec![
                at(Cylinder, [0.0, 0.09, 0.0], [0.085, 0.18, 0.085], stem),
                at(Cone, [0.0, 0.02, 0.0], [0.13, 0.04, 0.13], stem),
                at(Torus, [0.0, 0.14, 0.0], [0.12, 0.08, 0.12], stem),
                at(
                    Cylinder,
                    [0.0, 0.185, 0.0],
                    [0.28, 0.02, 0.28],
                    [0.86, 0.76, 0.62],
                ),
                at(
                    Sphere,
                    [0.0, 0.2, 0.0],
                    [0.32, 0.16, 0.32],
                    [0.78, 0.1, 0.07],
                ),
            ];
            for (x, z, s) in [
                (0.07, 0.03, 0.05),
                (-0.05, -0.06, 0.04),
                (-0.03, 0.07, 0.04),
                (0.02, -0.02, 0.035),
                (0.1, -0.06, 0.03),
            ] {
                let y = 0.2 + 0.08 * (1.0 - (x * x + z * z) / 0.025f32).max(0.0).sqrt();
                parts.push(at(Blob, [x, y - 0.006, z], [s, 0.012, s], spot));
            }
            parts
        }
        Dish::Pretzel => {
            let crust = [0.5, 0.24, 0.07];
            let salt = [0.97, 0.97, 0.95];
            let mut parts = vec![
                at(Torus, [-0.065, 0.03, -0.015], [0.2, 0.2, 0.18], crust),
                at(Torus, [0.065, 0.03, -0.015], [0.2, 0.2, 0.18], crust),
                Instance {
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::new(0.03, 0.12, 0.03),
                        Quat::from_rotation_x(FRAC_PI_2) * Quat::from_rotation_z(0.6),
                        Vec3::new(0.0, 0.03, 0.06),
                    ),
                    ..at(Capsule, [0.0; 3], [1.0; 3], crust)
                },
            ];
            for (x, z) in [
                (-0.1, -0.06),
                (0.08, 0.04),
                (0.12, -0.07),
                (-0.04, 0.05),
                (0.02, -0.1),
            ] {
                parts.push(spun(
                    Box,
                    [x, 0.06, z],
                    [0.016, 0.012, 0.016],
                    x * 40.0,
                    salt,
                ));
            }
            parts
        }
        Dish::Sandwich => vec![
            at(Box, [0.0, 0.03, 0.0], [0.36, 0.06, 0.28], BREAD),
            at(Box, [0.0, 0.03, 0.0], [0.37, 0.05, 0.29], CRUST),
            leafy(spun(
                Blob,
                [0.0, 0.072, 0.0],
                [0.42, 0.03, 0.33],
                0.2,
                [0.45, 0.72, 0.22],
            )),
            at(
                Cylinder,
                [0.07, 0.09, 0.05],
                [0.12, 0.018, 0.12],
                [0.85, 0.15, 0.1],
            ),
            at(
                Cylinder,
                [-0.08, 0.09, -0.04],
                [0.12, 0.018, 0.12],
                [0.85, 0.15, 0.1],
            ),
            spun(
                Box,
                [0.01, 0.105, 0.0],
                [0.3, 0.012, 0.3],
                0.35,
                [0.98, 0.78, 0.2],
            ),
            at(
                Box,
                [0.0, 0.125, 0.0],
                [0.34, 0.025, 0.26],
                [0.82, 0.42, 0.38],
            ),
            at(Box, [0.0, 0.17, 0.0], [0.36, 0.06, 0.28], BREAD),
            at(Box, [0.0, 0.172, 0.0], [0.37, 0.058, 0.29], CRUST),
            at(Blob, [0.0, 0.2, 0.0], [0.35, 0.02, 0.27], CRUST),
        ],
        Dish::Donut => {
            let mut parts = vec![
                at(
                    Torus,
                    [0.0, 0.05, 0.0],
                    [0.34, 0.33, 0.34],
                    [0.78, 0.52, 0.26],
                ),
                at(
                    Torus,
                    [0.0, 0.068, 0.0],
                    [0.32, 0.22, 0.32],
                    [0.95, 0.5, 0.68],
                ),
            ];
            let sprinkles = [
                [0.3, 0.6, 0.95],
                [0.98, 0.9, 0.3],
                [0.3, 0.85, 0.4],
                [0.98, 0.98, 0.98],
            ];
            for i in 0..12 {
                let a = i as f32 * 2.4;
                let r = 0.11 + 0.025 * ((i * 7 % 5) as f32 / 4.0 - 0.5);
                parts.push(spun(
                    Box,
                    [a.sin() * r, 0.1, a.cos() * r],
                    [0.028, 0.008, 0.008],
                    a * 1.7,
                    sprinkles[i % sprinkles.len()],
                ));
            }
            parts
        }
        Dish::Crumb => vec![
            spun(Blob, [0.0, 0.05, 0.0], [0.18, 0.11, 0.14], 0.4, BREAD),
            spun(Blob, [0.03, 0.07, 0.0], [0.15, 0.07, 0.12], 1.4, CRUST),
            spun(
                Blob,
                [0.11, 0.03, 0.06],
                [0.08, 0.06, 0.07],
                2.0,
                [0.72, 0.5, 0.26],
            ),
        ],
        Dish::Grape => vec![
            at(
                Sphere,
                [0.0, 0.24, 0.0],
                [0.42, 0.48, 0.42],
                [0.36, 0.12, 0.38],
            ),
            // A dusty bloom over the skin.
            at(
                Sphere,
                [0.0, 0.242, 0.0],
                [0.4, 0.47, 0.4],
                [0.5, 0.36, 0.55],
            ),
            at(
                Cylinder,
                [0.0, 0.5, 0.0],
                [0.03, 0.06, 0.03],
                [0.45, 0.4, 0.2],
            )
            .with_material(Material::Wood),
            at(
                Cylinder,
                [0.0, 0.47, 0.0],
                [0.06, 0.02, 0.06],
                [0.45, 0.4, 0.2],
            ),
        ],
        Dish::Cheese => {
            let rind = [0.95, 0.72, 0.2];
            let paste = [0.99, 0.85, 0.42];
            let hole = [0.82, 0.62, 0.2];
            // A wedge lying on its side: the prism's triangle flat on the
            // ground, its ridge the point.
            let lie = Quat::from_rotation_x(-FRAC_PI_2) * Quat::from_rotation_z(PI);
            let mut parts = vec![
                Instance {
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::new(0.6, 0.5, 0.36),
                        Quat::from_rotation_y(FRAC_PI_2) * lie,
                        Vec3::new(0.0, 0.18, 0.0),
                    ),
                    ..at(Prism, [0.0; 3], [1.0; 3], paste)
                },
                at(Box, [-0.25, 0.18, 0.0], [0.02, 0.36, 0.6], rind),
            ];
            for (x, z, s) in [
                (-0.1, 0.1, 0.09),
                (0.0, -0.08, 0.07),
                (-0.15, -0.15, 0.06),
                (0.08, 0.03, 0.05),
            ] {
                parts.push(at(Sphere, [x, 0.36, z], [s, 0.02, s], hole));
            }
            parts
        }
        Dish::Cookie => {
            let dough = [0.82, 0.58, 0.3];
            let mut parts = vec![
                at(Cylinder, [0.0, 0.04, 0.0], [0.82, 0.08, 0.82], dough),
                at(
                    Blob,
                    [0.0, 0.08, 0.0],
                    [0.78, 0.08, 0.78],
                    [0.86, 0.62, 0.32],
                ),
                at(
                    Torus,
                    [0.0, 0.045, 0.0],
                    [0.84, 0.3, 0.84],
                    [0.68, 0.42, 0.18],
                ),
            ];
            for (x, z) in [
                (0.2, 0.1),
                (-0.15, 0.2),
                (-0.05, -0.22),
                (0.12, -0.12),
                (-0.22, -0.04),
                (0.05, 0.25),
                (0.25, -0.05),
            ] {
                parts.push(spun(
                    Blob,
                    [x, 0.115, z],
                    [0.08, 0.045, 0.07],
                    x * 9.0,
                    CHOCOLATE,
                ));
            }
            parts
        }
        Dish::Popcorn => {
            // A striped paper tub heaped with kernels.
            let mut parts = vec![
                at(
                    Cone,
                    [0.0, 0.11, 0.0],
                    [0.26, 0.22, 0.26],
                    [0.95, 0.94, 0.9],
                ),
                at(
                    Cylinder,
                    [0.0, 0.12, 0.0],
                    [0.2, 0.24, 0.2],
                    [0.95, 0.94, 0.9],
                ),
            ];
            for k in 0..6 {
                let a = k as f32 / 6.0 * std::f32::consts::TAU;
                parts.push(spun(
                    Box,
                    [a.sin() * 0.1, 0.12, a.cos() * 0.1],
                    [0.035, 0.235, 0.004],
                    a,
                    [0.85, 0.15, 0.15],
                ));
            }
            for (x, y, z) in [
                (0.0, 0.27, 0.0),
                (0.06, 0.255, 0.03),
                (-0.05, 0.26, 0.04),
                (0.03, 0.26, -0.06),
                (-0.04, 0.25, -0.04),
                (0.0, 0.3, 0.03),
                (0.02, 0.29, -0.02),
            ] {
                parts.push(spun(
                    Blob,
                    [x, y, z],
                    [0.06, 0.05, 0.055],
                    x * 31.0,
                    [0.99, 0.93, 0.7],
                ));
            }
            parts
        }
        Dish::CandyApple => vec![
            at(
                Sphere,
                [0.0, 0.14, 0.0],
                [0.28, 0.26, 0.28],
                [0.75, 0.04, 0.06],
            )
            .with_material(Material::Metal),
            at(
                Cylinder,
                [0.0, 0.015, 0.0],
                [0.3, 0.03, 0.3],
                [0.8, 0.1, 0.1],
            )
            .with_material(Material::Metal),
            at(
                Cylinder,
                [0.0, 0.34, 0.0],
                [0.02, 0.24, 0.02],
                [0.82, 0.68, 0.48],
            )
            .with_material(Material::Wood),
        ],
        Dish::CornDog => vec![
            Instance {
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(0.1, 0.3, 0.1),
                    Quat::from_rotation_z(1.3),
                    Vec3::new(0.0, 0.07, 0.0),
                ),
                ..at(Capsule, [0.0; 3], [1.0; 3], [0.78, 0.5, 0.18])
            },
            Instance {
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(0.018, 0.16, 0.018),
                    Quat::from_rotation_z(1.3),
                    Vec3::new(0.2, 0.1, 0.0),
                ),
                ..at(Cylinder, [0.0; 3], [1.0; 3], [0.86, 0.74, 0.54])
            }
            .with_material(Material::Wood),
            spun(
                Box,
                [-0.02, 0.125, 0.0],
                [0.16, 0.012, 0.03],
                0.1,
                [0.95, 0.8, 0.1],
            ),
        ],
        Dish::Nuts => {
            // Acorns and a hazelnut in a nest of leaves.
            let shell = [0.55, 0.36, 0.16];
            let cap = [0.42, 0.32, 0.2];
            let mut parts = vec![leafy(at(
                Blob,
                [0.0, 0.015, 0.0],
                [0.34, 0.03, 0.3],
                [0.55, 0.45, 0.2],
            ))];
            for (x, z, s) in [(0.06, 0.02, 1.0), (-0.06, 0.04, 0.9), (0.0, -0.07, 0.85)] {
                parts.push(at(
                    Sphere,
                    [x, 0.06 * s, z],
                    [0.09 * s, 0.11 * s, 0.09 * s],
                    shell,
                ));
                parts.push(at(
                    Sphere,
                    [x, 0.1 * s, z],
                    [0.1 * s, 0.05 * s, 0.1 * s],
                    cap,
                ));
            }
            parts.push(at(
                Sphere,
                [-0.1, 0.05, -0.08],
                [0.08, 0.08, 0.08],
                [0.62, 0.42, 0.2],
            ));
            parts
        }
        Dish::Banana => {
            // A hand of four bananas curving up from a shared stem, on a
            // torn leaf.
            let peel = [0.95, 0.82, 0.22];
            let tip = [0.32, 0.26, 0.12];
            let mut parts = vec![leafy(spun(
                Blob,
                [0.0, 0.01, 0.0],
                [0.44, 0.02, 0.2],
                0.2,
                LEAF,
            ))];
            let stem = Vec3::new(-0.12, 0.06, 0.0);
            for (i, z) in [-0.06, -0.02, 0.02, 0.06].into_iter().enumerate() {
                let lift = 0.02 * (i % 2) as f32;
                let mid = Vec3::new(0.02, 0.05 + lift, z * 1.2);
                let end = Vec3::new(0.15, 0.1 + lift, z * 1.5);
                parts.push(lightrender::scene::along(
                    Capsule,
                    stem,
                    mid,
                    0.06,
                    peel,
                    Material::Plain,
                ));
                parts.push(lightrender::scene::along(
                    Capsule,
                    mid,
                    end,
                    0.055,
                    peel,
                    Material::Plain,
                ));
                parts.push(at(Sphere, end.to_array(), [0.025; 3], tip));
            }
            parts.push(at(
                Cylinder,
                stem.to_array(),
                [0.05, 0.06, 0.05],
                [0.42, 0.4, 0.18],
            ));
            parts
        }
        Dish::Ration => {
            // An olive tin with a rolled rim and a key on its lid.
            let tin = [0.42, 0.46, 0.28];
            let rim = [0.62, 0.64, 0.6];
            vec![
                at(Cylinder, [0.0, 0.08, 0.0], [0.3, 0.16, 0.3], tin)
                    .with_material(Material::Metal),
                at(Torus, [0.0, 0.16, 0.0], [0.31, 0.12, 0.31], rim).with_material(Material::Metal),
                at(Torus, [0.0, 0.005, 0.0], [0.31, 0.12, 0.31], rim)
                    .with_material(Material::Metal),
                spun(Box, [0.05, 0.17, 0.0], [0.14, 0.015, 0.03], 0.6, rim)
                    .with_material(Material::Metal),
            ]
        }
        Dish::Bread => {
            // A round country loaf, its top scored in a cross.
            let mut parts = vec![
                at(Sphere, [0.0, 0.1, 0.0], [0.42, 0.24, 0.42], CRUST),
                at(
                    Cylinder,
                    [0.0, 0.03, 0.0],
                    [0.4, 0.06, 0.4],
                    [0.6, 0.38, 0.17],
                ),
            ];
            for yaw in [0.3, 0.3 + FRAC_PI_2] {
                parts.push(spun(
                    Box,
                    [0.0, 0.215, 0.0],
                    [0.26, 0.02, 0.035],
                    yaw,
                    BREAD,
                ));
            }
            parts
        }
        Dish::EnergyBar => {
            // A foil-wrapped bar with crimped ends, a stripe across its
            // middle.
            let foil = [0.78, 0.8, 0.84];
            let band = [0.92, 0.42, 0.12];
            vec![
                spun(Box, [0.0, 0.05, 0.0], [0.4, 0.1, 0.16], 0.4, foil)
                    .with_material(Material::Metal),
                spun(Box, [0.0, 0.052, 0.0], [0.14, 0.106, 0.165], 0.4, band),
                spun(
                    Box,
                    [0.2 * 0.921, 0.05, -0.2 * 0.389],
                    [0.04, 0.06, 0.18],
                    0.4,
                    foil,
                )
                .with_material(Material::Metal),
                spun(
                    Box,
                    [-0.2 * 0.921, 0.05, 0.2 * 0.389],
                    [0.04, 0.06, 0.18],
                    0.4,
                    foil,
                )
                .with_material(Material::Metal),
            ]
        }
        Dish::Mango => vec![
            leafy(spun(Blob, [0.0, 0.01, 0.0], [0.34, 0.02, 0.18], 0.9, LEAF)),
            // Kidney-shaped, green at the stem and blushing red to gold.
            at(
                Sphere,
                [0.0, 0.1, 0.0],
                [0.26, 0.2, 0.19],
                [0.92, 0.62, 0.14],
            ),
            at(
                Sphere,
                [0.03, 0.11, 0.01],
                [0.2, 0.17, 0.17],
                [0.86, 0.3, 0.14],
            ),
            at(
                Sphere,
                [-0.06, 0.13, -0.01],
                [0.13, 0.12, 0.13],
                [0.45, 0.6, 0.18],
            ),
            at(Cylinder, [-0.1, 0.2, 0.0], [0.02, 0.05, 0.02], STALK),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn centre(i: &Instance) -> Vec3 {
        i.model.transform_point3(Vec3::ZERO)
    }

    #[test]
    fn every_dish_and_bottle_stands_on_its_spot_within_a_hands_breadth() {
        let models = Dish::ALL
            .iter()
            .map(|&d| (format!("{d:?}"), dish(d)))
            .chain(Potion::ALL.iter().map(|&p| (format!("{p:?}"), bottle(p))));
        for (name, parts) in models {
            for i in &parts {
                let c = centre(i);
                assert!(c.x.hypot(c.z) < 0.3, "{name}: {c} on the spot");
                assert!((0.0..0.55).contains(&c.y), "{name}: {c} on the ground");
            }
        }
    }

    #[test]
    fn a_water_balloon_lies_in_one_plane_so_it_flies_straight() {
        for i in arm(Weapon::Daggers) {
            assert!(centre(&i).z.abs() < 1e-6, "{:?} off its plane", i.shape);
        }
    }

    #[test]
    fn every_water_gun_points_its_nozzle_ahead_of_the_grip_and_glows_somewhere() {
        for w in [
            Weapon::Bow,
            Weapon::Pistol,
            Weapon::Rifle,
            Weapon::MachineGun,
        ] {
            let parts = arm(w);
            let front = parts.iter().map(|i| centre(i).x).fold(f32::MIN, f32::max);
            let back = parts.iter().map(|i| centre(i).x).fold(f32::MAX, f32::min);
            assert!(
                front > -back * 0.5,
                "{w:?}: more ahead of the hand than behind"
            );
            assert!(parts.iter().any(|i| i.material == Material::Glow), "{w:?}");
        }
    }

    #[test]
    fn every_toy_is_bright_plastic_that_could_not_pass_for_a_weapon() {
        for w in Weapon::ALL {
            for i in arm(w) {
                assert!(
                    matches!(i.material, Material::Plain | Material::Glow),
                    "{w:?}: {:?} is not plastic",
                    i.material
                );
                let high = i.color.into_iter().fold(0.0, f32::max);
                let low = i.color.into_iter().fold(1.0, f32::min);
                assert!(high > 0.7, "{w:?}: {:?} is dark", i.color);
                assert!(
                    i.material == Material::Glow || high - low > 0.4,
                    "{w:?}: {:?} is grey",
                    i.color
                );
            }
        }
    }
}
