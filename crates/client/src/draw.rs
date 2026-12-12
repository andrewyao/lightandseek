//! A frame of the game as the engine draws it: props and avatars as lit
//! shapes, the seeker's catch wedge, weapons on racks and in hand, a
//! shooter's aim cone and shots in flight, and each scene's sky and ground.
//!
//! `game::Vec2(x, y)` is world `(x, 0, y)`; both crates put yaw 0 on +Z.

use game::rules::{CATCH_DIST, CATCH_HALF_ANGLE, PEDESTAL_RADIUS, Tuning};
use game::{
    AvatarView, Beast, Body, Costume, Flask, Food, Hazard, Mode, Phase, PlayerId, Projectile, Rack,
    Role, SceneKind, Status, Vec2, ViewState, Weapon, World, Zone,
};
use glam::{Mat3, Mat4, Quat, Vec3};
use lightrender::figure::{self, Character, Figure, Joint, Outfit, Paint, Pose};
use lightrender::{
    Environment, FollowCamera, Grade, Instance, Material, Placed, SceneDraw, Shape, View, Wedge,
    facing,
};

use crate::gait::{self, Gaits};
use crate::models::{self, bottle, dish};
use crate::scenery;

pub const SEEKER: [f32; 3] = [0.9, 0.16, 0.12];
/// A frozen hider's colour, whoever it is.
pub const ICE: [f32; 3] = [0.55, 0.85, 1.0];
const WEDGE: [f32; 4] = [0.95, 0.05, 0.05, 0.8];
const AIM: [f32; 4] = [1.0, 0.85, 0.2, 0.22];
const BOW_WOOD: [f32; 3] = [0.5, 0.3, 0.13];
const BOW_STRING: [f32; 3] = [0.92, 0.9, 0.8];
const BOW_GRIP: [f32; 3] = [0.25, 0.14, 0.07];
const BOW_HORN: [f32; 3] = [0.9, 0.86, 0.74];
const SHAFT: [f32; 3] = [0.8, 0.68, 0.48];
const ARROW_TIP: [f32; 3] = [1.0, 0.85, 0.2];
const FLETCH: [f32; 3] = [0.85, 0.2, 0.15];
/// An arrow at an avatar's scale, tip to tail.
const ARROW_LENGTH: f32 = 0.55;
/// Arrows fly at chest height; they are drawn this much higher, where
/// the bow is held at full draw.
const ARROW_LIFT: f32 = 0.2;
/// The fading trail behind an arrow in flight, at its longest.
const TRAIL: f32 = 1.6;
const TRAIL_COLOR: [f32; 4] = [1.0, 0.95, 0.7, 0.4];
/// Where an arrow lands, a glowing puff this wide.
const PUFF: f32 = 0.3;
const PUFF_COLOR: [f32; 3] = [1.0, 0.95, 0.75];
/// A bow in hand, against one lying on the ground.
const HELD_BOW: f32 = 0.45;
/// A bow is a wooden arc this far from its grip to its tips, lying flat.
const BOW_RADIUS: f32 = 0.55;
const BOW_SPAN: f32 = 1.2;
const BOW_SEGMENTS: usize = 14;
/// A rack is a stone slab this wide, ringed in its weapon's glow.
const RACK: f32 = 1.1;
const RACK_RIM: f32 = 0.05;
const RACK_SLAB: [f32; 3] = [0.44, 0.43, 0.41];
/// A bullet in flight is a glowing streak this long.
const TRACER: f32 = 0.7;
/// A thrown dagger is drawn this much larger than one in hand, to read
/// in flight.
const THROWN: f32 = 1.6;
/// A player a shot has down is drawn at this share of its colour.
const DOWN_SHADE: f32 = 0.4;
const PAD: [f32; 3] = [0.25, 0.95, 1.0];
const EMBER: [f32; 3] = [1.0, 0.32, 0.05];
const FLAME: [f32; 3] = [1.0, 0.72, 0.12];
/// A flame stands every this far along a wall of fire, at most
/// `MAX_FLAMES` to a rank: the wall's length comes from the network.
const FLAME_STEP: f32 = 2.2;
const MAX_FLAMES: usize = 96;
const FLAME_LOW: f32 = 1.2;
const FLAME_HIGH: f32 = 3.0;
const FOG: [f32; 4] = [0.5, 0.74, 0.3, 0.2];
/// A fog bank is drawn as this many sheets, ground to `FOG_HEIGHT`.
const FOG_SHEETS: usize = 6;
const FOG_HEIGHT: f32 = 4.0;
const FLOOD: [f32; 3] = [0.2, 0.42, 0.6];
/// The ring a countdown draws on each pedestal.
const HELD: [f32; 4] = [1.0, 0.85, 0.3, 0.4];
const MAX_PEDESTALS: usize = 256;
const DANGER: [f32; 3] = [1.0, 0.12, 0.1];
/// The zone's edge is drawn as glowing strips this wide.
const EDGE_WIDTH: f32 = 0.15;
/// Rings rise off each pad, this many at once, each over this long.
const PAD_RINGS: usize = 3;
const RING_MS: f64 = 1200.0;
const RING_RISE: f32 = 2.5;

/// A war's hider side.
const SIDE: [f32; 3] = [0.2, 0.42, 0.95];

/// Hider colours, none of them close to the seeker's red.
const PALETTE: [[f32; 3]; 8] = [
    [0.22, 0.45, 0.95],
    [0.98, 0.8, 0.15],
    [0.2, 0.75, 0.35],
    [0.62, 0.35, 0.9],
    [0.98, 0.55, 0.1],
    [0.15, 0.8, 0.85],
    [0.95, 0.45, 0.75],
    [0.95, 0.95, 0.95],
];

/// A thin box from `a` to `b`, `across` wide (level) and tall.
fn rod(a: Vec3, b: Vec3, across: [f32; 2], color: [f32; 3]) -> Instance {
    let d = b - a;
    Instance {
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(across[0], across[1], d.length().max(1e-4)),
            Quat::from_rotation_arc(Vec3::Z, d.normalize_or(Vec3::Z)),
            (a + b) / 2.0,
        ),
        ..Instance::new(Shape::Box, Vec3::ZERO, Vec3::ONE, 0.0, color)
    }
}

/// An arrow `length` long with its tip at `tip`, pointing along `dir`: a
/// pale shaft, a glowing head, and two crossed fletches at its tail.
fn arrow(tip: Vec3, dir: Vec3, length: f32) -> Vec<Instance> {
    use scenery::along;
    let k = length / ARROW_LENGTH;
    let back = |d: f32| tip - dir * d * k;
    let tail = back(ARROW_LENGTH);
    vec![
        along(
            Shape::Cylinder,
            tail,
            back(0.07),
            0.016 * k,
            SHAFT,
            Material::Wood,
        ),
        along(
            Shape::Cone,
            back(0.09),
            tip,
            0.04 * k,
            ARROW_TIP,
            Material::Glow,
        ),
        along(
            Shape::Cylinder,
            back(0.095),
            back(0.07),
            0.026 * k,
            BOW_STRING,
            Material::Plain,
        ),
        rod(
            back(ARROW_LENGTH - 0.01),
            back(ARROW_LENGTH - 0.12),
            [0.055 * k, 0.006 * k],
            FLETCH,
        ),
        rod(
            back(ARROW_LENGTH - 0.01),
            back(ARROW_LENGTH - 0.12),
            [0.006 * k, 0.055 * k],
            FLETCH,
        ),
    ]
}

/// A strung bow's wooden arc at ground size, its grip at the origin, its
/// back toward +X where it shoots and its limbs reaching along ±Z.
fn limbs() -> impl Iterator<Item = Instance> {
    let step = 2.0 * BOW_SPAN / BOW_SEGMENTS as f32;
    let seg = 2.0 * BOW_RADIUS * (step / 2.0).sin() + 0.012;
    let arc = (0..BOW_SEGMENTS).map(move |i| {
        let phi = -BOW_SPAN + (i as f32 + 0.5) * step;
        let c = BOW_RADIUS * Vec3::new(phi.cos() - 1.0, 0.0, phi.sin());
        // Thick at the grip, tapering toward the tips.
        let taper = 1.0 - 0.5 * (phi.abs() / BOW_SPAN);
        // The arc's tangent at `phi` faces yaw `-phi`.
        Instance::new(
            Shape::Box,
            c,
            Vec3::new(0.075 * taper, 0.05, seg),
            -phi,
            BOW_WOOD,
        )
        .with_material(Material::Wood)
    });
    let grip = Instance::new(
        Shape::Cylinder,
        Vec3::ZERO,
        Vec3::new(0.09, 0.2, 0.09),
        0.0,
        BOW_GRIP,
    );
    let grip = Instance {
        model: Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2) * grip.model,
        ..grip.with_material(Material::Fabric)
    };
    let nocks = bow_tips().map(|t| {
        Instance::new(Shape::Sphere, t, Vec3::splat(0.04), 0.0, BOW_HORN)
            .with_material(Material::Plain)
    });
    arc.chain([grip]).chain(nocks)
}

/// Where the string meets each limb, in `limbs`' frame.
fn bow_tips() -> [Vec3; 2] {
    let (x, z) = (
        BOW_RADIUS * (BOW_SPAN.cos() - 1.0),
        BOW_RADIUS * BOW_SPAN.sin(),
    );
    [Vec3::new(x, 0.0, -z), Vec3::new(x, 0.0, z)]
}

/// A bow in `place`: its limbs, and its string from tip to tip through
/// `nock`, or straight across when `nock` is `None`.
fn strung(place: Mat4, nock: Option<Vec3>, thick: f32) -> Vec<Instance> {
    let mut out: Vec<Instance> = limbs()
        .map(|i| Instance {
            model: place * i.model,
            ..i
        })
        .collect();
    let [a, b] = bow_tips().map(|t| place.transform_point3(t));
    match nock {
        Some(n) => {
            out.push(rod(a, n, [thick; 2], BOW_STRING));
            out.push(rod(n, b, [thick; 2], BOW_STRING));
        }
        None => out.push(rod(a, b, [thick; 2], BOW_STRING)),
    }
    out
}

/// A bow lying flat around `at`, turned `turn` about +Y, with an arrow
/// nocked whose glowing tip reads from far off.
fn bow(at: Vec3, turn: f32) -> Vec<Instance> {
    let rot = Quat::from_rotation_y(turn);
    let grip = at + Vec3::Y * 0.04 + rot * Vec3::X * BOW_RADIUS;
    let place = Mat4::from_rotation_translation(rot, grip);
    let mut out = strung(place, None, 0.02);
    let nock = place.transform_point3(bow_tips()[0] * Vec3::X);
    let dir = rot * Vec3::X;
    out.extend(arrow(
        nock + dir * (BOW_RADIUS + 0.35),
        dir,
        BOW_RADIUS + 0.35,
    ));
    out
}

/// The bow `figure` holds in its left hand, upright and facing its yaw.
/// As it draws, the string comes back to its right hand with an arrow
/// nocked.
fn held_bow(figure: &Figure) -> Vec<Instance> {
    let at = |j: Joint| joint_at(figure, j);
    let (grip, hand) = (at(Joint::LeftHand), at(Joint::RightHand));
    let ahead = facing(figure.yaw);
    let turn = Mat3::from_cols(ahead, Vec3::Y.cross(ahead), Vec3::Y);
    let place = Mat4::from_translation(grip)
        * Mat4::from_mat3(turn)
        * Mat4::from_scale(Vec3::splat(HELD_BOW));
    let aim = gait::aim(&figure.pose).clamp(0.0, 1.0);
    let rest = place.transform_point3(bow_tips()[0] * Vec3::X);
    let nock = rest.lerp(hand, aim);
    let mut out = strung(place, Some(nock), 0.012);
    if aim > 0.2 {
        let dir = (grip - nock).normalize_or(ahead);
        out.extend(arrow(nock + dir * ARROW_LENGTH, dir, ARROW_LENGTH));
    }
    out
}

/// `parts` moved into `place`.
fn placed(place: Mat4, parts: Vec<Instance>) -> impl Iterator<Item = Instance> {
    parts.into_iter().map(move |i| Instance {
        model: place * i.model,
        ..i
    })
}

/// The frame at `at` whose +X points along `dir` and whose +Y is as near
/// up as that allows.
fn aimed(at: Vec3, dir: Vec3) -> Mat4 {
    let dir = dir.normalize_or(Vec3::Z);
    let side = dir.cross(Vec3::Y).normalize_or(Vec3::X);
    Mat4::from_translation(at) * Mat4::from_mat3(Mat3::from_cols(dir, side.cross(dir), side))
}

/// A rack at `at`, turned `turn` about +Y: a stone slab ringed in the
/// weapon's glow, and the weapon lying flat on it. Daggers lie as a
/// crossed pair.
fn rack(at: Vec3, turn: f32, weapon: Weapon) -> Vec<Instance> {
    let mut out = vec![
        Instance::new(
            Shape::Ring,
            at + Vec3::Y * 0.03,
            Vec3::new(RACK, 0.6, RACK),
            0.0,
            models::accent(weapon),
        )
        .with_material(Material::Glow),
        Instance::new(
            Shape::Cylinder,
            at + Vec3::Y * 0.025,
            Vec3::new(RACK - 2.0 * RACK_RIM, 0.05, RACK - 2.0 * RACK_RIM),
            0.0,
            RACK_SLAB,
        )
        .with_material(Material::Stone),
    ];
    let top = at + Vec3::Y * 0.05;
    let flat = |turn: f32, shift: Vec3| {
        let ahead = Quat::from_rotation_y(turn) * Vec3::Z;
        let lie = Mat3::from_cols(ahead, Vec3::Y.cross(ahead), Vec3::Y);
        Mat4::from_translation(top + shift) * Mat4::from_mat3(lie)
    };
    match weapon {
        Weapon::Bow => out.extend(bow(top, turn)),
        Weapon::Daggers => {
            for (t, dx) in [(turn, -0.08), (turn + 0.7, 0.08)] {
                out.extend(placed(
                    flat(t, Vec3::new(dx, 0.0, -0.1)),
                    models::arm(weapon),
                ));
            }
        }
        _ => {
            let length = match weapon {
                Weapon::Pistol => 0.25,
                _ => 0.6,
            };
            let back = Quat::from_rotation_y(turn) * Vec3::Z * -length * 0.4;
            out.extend(placed(flat(turn, back), models::arm(weapon)));
        }
    }
    out
}

/// Where `joint` of `figure` is, or its feet if its body has no such
/// joint.
fn joint_at(figure: &Figure, joint: Joint) -> Vec3 {
    figure::joint(figure, joint).map_or(figure.feet, |j| j.translation.into())
}

/// What `figure` holds. The bow in its left hand; anything else in its
/// right, pointing ahead, and as it aims, along the line from its right
/// hand to its outstretched left. A body without hands holds nothing.
fn held(figure: &Figure, weapon: Weapon) -> Vec<Instance> {
    if !figure.character.has_hands() {
        return Vec::new();
    }
    if weapon == Weapon::Bow {
        return held_bow(figure);
    }
    let at = |j: Joint| joint_at(figure, j);
    let (hand, reach) = (at(Joint::RightHand), at(Joint::LeftHand));
    let ahead = facing(figure.yaw);
    let aim = gait::aim(&figure.pose).clamp(0.0, 1.0);
    let dir = ahead.lerp((reach - hand).normalize_or(ahead), aim);
    placed(aimed(hand, dir), models::arm(weapon)).collect()
}

/// A player's colour for this round: red when seeking, else fixed by id.
pub fn color(id: PlayerId, role: Role) -> [f32; 3] {
    match role {
        Role::Seeker => SEEKER,
        Role::Hider => PALETTE[id.0 as usize % PALETTE.len()],
    }
}

/// Which body a player in `costume` wears: its animal, or else, fixed by
/// id, men and women in turn. A crocodile, drawn from shapes, strides
/// like the wolf.
pub fn character(id: PlayerId, costume: Costume) -> Character {
    match costume {
        Costume::Beast(Beast::Deer) => Character::Deer,
        Costume::Beast(Beast::Stag) => Character::Stag,
        Costume::Beast(Beast::Fox) => Character::Fox,
        Costume::Beast(Beast::Wolf) | Costume::Crocodile => Character::Wolf,
        Costume::Person | Costume::Hunter | Costume::Warrior => {
            Character::HUMANS[id.0 as usize % Character::HUMANS.len()]
        }
    }
}

const BLAZE: [f32; 3] = [1.0, 0.42, 0.04];
const CANVAS: [f32; 3] = [0.42, 0.33, 0.2];
const FIBRE: [f32; 3] = [0.74, 0.6, 0.38];
const WEAVE: [[f32; 3]; 2] = [[0.58, 0.22, 0.12], [0.14, 0.36, 0.38]];

/// What a costume adds to `figure`: a hunter's blaze-orange cap and pack
/// with a bedroll, a river warrior's woven shoulder bag on its strap.
fn gear(figure: &Figure, costume: Costume) -> Vec<Instance> {
    let ahead = facing(figure.yaw);
    let left = Vec3::Y.cross(ahead);
    let yaw = figure.yaw;
    let head = joint_at(figure, Joint::Head);
    let chest = joint_at(figure, Joint::Chest);
    let hips = joint_at(figure, Joint::Hips);
    match costume {
        Costume::Hunter => vec![
            Instance::new(
                Shape::Sphere,
                head + Vec3::Y * 0.1 - ahead * 0.005,
                Vec3::new(0.2, 0.13, 0.21),
                yaw,
                BLAZE,
            )
            .with_material(Material::Fabric),
            Instance::new(
                Shape::Cylinder,
                head + Vec3::Y * 0.1 + ahead * 0.08,
                Vec3::new(0.17, 0.012, 0.14),
                yaw,
                BLAZE,
            )
            .with_material(Material::Fabric),
            Instance::new(
                Shape::Box,
                chest - ahead * 0.13 - Vec3::Y * 0.06,
                Vec3::new(0.22, 0.26, 0.11),
                yaw,
                CANVAS,
            )
            .with_material(Material::Fabric),
            scenery::along(
                Shape::Cylinder,
                chest - ahead * 0.13 + Vec3::Y * 0.09 + left * 0.13,
                chest - ahead * 0.13 + Vec3::Y * 0.09 - left * 0.13,
                0.08,
                BLAZE,
                Material::Fabric,
            ),
        ],
        Costume::Warrior => {
            let bag = hips - left * 0.17 + ahead * 0.02 - Vec3::Y * 0.02;
            let mut out = vec![
                Instance::new(Shape::Box, bag, Vec3::new(0.05, 0.17, 0.2), yaw, FIBRE)
                    .with_material(Material::Fabric),
                scenery::along(
                    Shape::Box,
                    chest + left * 0.1 + Vec3::Y * 0.08 + ahead * 0.06,
                    bag + Vec3::Y * 0.08,
                    0.025,
                    FIBRE,
                    Material::Fabric,
                ),
            ];
            for (k, c) in WEAVE.iter().enumerate() {
                let y = 0.035 - 0.05 * k as f32;
                out.push(
                    Instance::new(
                        Shape::Box,
                        bag + Vec3::Y * y - left * 0.006,
                        Vec3::new(0.05, 0.022, 0.205),
                        yaw,
                        *c,
                    )
                    .with_material(Material::Fabric),
                );
            }
            out
        }
        _ => Vec::new(),
    }
}

const SCALES: [f32; 3] = [0.27, 0.34, 0.17];
const BELLY: [f32; 3] = [0.62, 0.6, 0.38];
const SCUTE: [f32; 3] = [0.2, 0.25, 0.12];
const CROC_EYE: [f32; 3] = [0.85, 0.7, 0.15];
/// How far each tail segment swings at full stride, in radians.
const TAIL_SWAY: f32 = 0.28;

/// A crocodile at `feet` facing `yaw`, built from shapes: a low body, a
/// long snout with eyes atop it, four splayed legs paddling with the
/// stride, and a tail of tapering segments swinging behind.
fn crocodile(feet: Vec3, yaw: f32, pose: lightrender::figure::Pose) -> Vec<Instance> {
    let turn = Quat::from_rotation_y(yaw);
    let lift = Vec3::Y * 0.35 * pose.air.clamp(0.0, 1.0);
    let at = |p: Vec3| feet + lift + turn * p;
    let swing = (pose.speed / 2.0).clamp(0.15, 1.0);
    let wave = |k: f32| (pose.phase * std::f32::consts::TAU + k).sin() * swing;
    // A capsule lying along +Z in the crocodile's frame.
    let lying = |shape: Shape, centre: Vec3, size: Vec3, heading: Quat, color: [f32; 3]| Instance {
        model: Mat4::from_scale_rotation_translation(
            size,
            turn * heading * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            at(centre),
        ),
        ..Instance::new(shape, Vec3::ZERO, Vec3::ONE, 0.0, color)
    };
    let mut out = vec![
        lying(
            Shape::Capsule,
            Vec3::new(0.0, 0.19, 0.05),
            Vec3::new(0.42, 0.45, 0.18),
            Quat::IDENTITY,
            SCALES,
        ),
        lying(
            Shape::Capsule,
            Vec3::new(0.0, 0.13, 0.05),
            Vec3::new(0.36, 0.42, 0.12),
            Quat::IDENTITY,
            BELLY,
        ),
        // The head and the long snout, overlapping so they read as one.
        lying(
            Shape::Capsule,
            Vec3::new(0.0, 0.19, 0.58),
            Vec3::new(0.26, 0.16, 0.14),
            Quat::IDENTITY,
            SCALES,
        ),
        lying(
            Shape::Capsule,
            Vec3::new(0.0, 0.16, 0.88),
            Vec3::new(0.16, 0.2, 0.09),
            Quat::IDENTITY,
            SCALES,
        ),
    ];
    for side in [-1.0f32, 1.0] {
        out.push(Instance::new(
            Shape::Sphere,
            at(Vec3::new(side * 0.075, 0.26, 0.6)),
            Vec3::splat(0.06),
            yaw,
            CROC_EYE,
        ));
    }
    // Scutes down the back.
    for k in 0..6 {
        let z = 0.42 - 0.15 * k as f32;
        for side in [-1.0f32, 1.0] {
            out.push(
                Instance::new(
                    Shape::Cone,
                    at(Vec3::new(side * 0.07, 0.31, z)),
                    Vec3::new(0.06, 0.06, 0.08),
                    yaw,
                    SCUTE,
                )
                .with_material(Material::Stone),
            );
        }
    }
    // Legs: diagonal pairs paddle together.
    for (x, z, k) in [
        (1.0f32, 0.32, 0.0),
        (-1.0, -0.25, 0.0),
        (-1.0, 0.32, std::f32::consts::PI),
        (1.0, -0.25, std::f32::consts::PI),
    ] {
        let hip = Vec3::new(x * 0.17, 0.14, z);
        let reach = 0.08 * wave(k);
        let foot = Vec3::new(x * 0.27, 0.03, z + reach);
        out.push(scenery::along(
            Shape::Capsule,
            at(hip),
            at(foot),
            0.1,
            SCALES,
            Material::Plain,
        ));
    }
    // The tail: each segment turns a little more, rippling back.
    let mut joint = Vec3::new(0.0, 0.18, -0.36);
    let mut heading = 0.0f32;
    for k in 0..5 {
        heading += TAIL_SWAY * wave(1.0 + 0.9 * k as f32) * (0.5 + 0.2 * k as f32);
        let length = 0.24 - 0.02 * k as f32;
        let dir = Quat::from_rotation_y(heading) * -Vec3::Z;
        let end = joint + dir * length - Vec3::Y * 0.025;
        let thick = 0.2 - 0.035 * k as f32;
        out.push(scenery::along(
            Shape::Capsule,
            at(joint),
            at(end),
            thick,
            SCALES,
            Material::Plain,
        ));
        joint = end;
    }
    out
}

pub fn ground(p: Vec2) -> Vec3 {
    Vec3::new(p.x, 0.0, p.y)
}

/// Where `body`'s feet are in world space.
pub fn feet(body: Body) -> Vec3 {
    Vec3::new(body.pos.x, body.y, body.pos.y)
}

/// How deep a crocodile lies in water.
const SUNK: f32 = 0.22;
/// A dead crocodile rolls belly-up about its middle, this high off its
/// feet, so its back comes to rest on the ground.
const CROC_MIDDLE: f32 = 0.18;
/// How high off the ground a dropped weapon's grip lies.
const DROPPED: f32 = 0.05;

/// How a crocodile at `at` facing `yaw` rolls as it falls: `fallen` 1 is
/// belly-up.
fn belly_up(at: Vec3, yaw: f32, fallen: f32) -> Mat4 {
    let pivot = at + Vec3::Y * CROC_MIDDLE;
    let angle = fallen.clamp(0.0, 1.0) * std::f32::consts::PI;
    Mat4::from_translation(pivot)
        * Mat4::from_axis_angle(facing(yaw), angle)
        * Mat4::from_translation(-pivot)
}

/// Where a weapon held by `figure` standing goes as it falls by `fallen`:
/// out of its hand, rolled flat onto the ground where the hand was.
fn dropped(figure: &Figure, fallen: f32) -> Mat4 {
    let fallen = fallen.clamp(0.0, 1.0);
    let hand = joint_at(figure, Joint::RightHand);
    let ground = Vec3::new(hand.x, figure.feet.y + DROPPED, hand.z);
    Mat4::from_translation(hand.lerp(ground, fallen))
        * Mat4::from_axis_angle(facing(figure.yaw), fallen * std::f32::consts::FRAC_PI_2)
        * Mat4::from_translation(-hand)
}

/// `instances`, each carried by `by`.
fn moved(instances: Vec<Instance>, by: Mat4) -> impl Iterator<Item = Instance> {
    instances.into_iter().map(move |i| Instance {
        model: by * i.model,
        ..i
    })
}

/// Every scene's sunlight: warm white.
const SUN_COLOR: [f32; 3] = [1.0, 0.94, 0.84];
/// Every scene's sky pales a quarter of the way to warm white at the
/// horizon.
const HAZE: [f32; 4] = [1.0, 0.98, 0.95, 0.25];

pub fn environment(kind: SceneKind) -> Environment {
    let sun = Vec3::new(0.45, 1.0, 0.3);
    match kind {
        SceneKind::Park => Environment {
            sky: [0.6, 0.78, 0.95],
            ground: [0.31, 0.45, 0.22],
            sun,
            ground_material: Material::Grass,
            sun_color: SUN_COLOR,
            haze: HAZE,
            fog: [30.0, 95.0],
            // Fresh and green, the shade a touch cool.
            grade: Grade {
                gain: [1.03, 1.0, 0.96],
                saturation: 1.08,
                contrast: 1.05,
                shadows: [0.94, 0.98, 1.06],
                ..Grade::NONE
            },
        },
        SceneKind::City => Environment {
            sky: [0.72, 0.75, 0.8],
            ground: [0.3, 0.31, 0.34],
            sun: Vec3::new(-0.5, 1.0, 0.25),
            ground_material: Material::Asphalt,
            sun_color: SUN_COLOR,
            haze: HAZE,
            fog: [25.0, 85.0],
            // Cool and muted concrete, firm contrast.
            grade: Grade {
                gain: [0.97, 1.0, 1.04],
                saturation: 0.85,
                contrast: 1.1,
                shadows: [0.92, 0.95, 1.05],
                ..Grade::NONE
            },
        },
        SceneKind::Kitchen => Environment {
            // Ambient light mixes sky and ground, so a bright ceiling-cream
            // sky keeps the shaded side of the walls from going brown.
            sky: [0.8, 0.74, 0.66],
            ground: [0.74, 0.74, 0.72],
            // Near overhead, so 40 u walls do not shade the whole floor.
            sun: Vec3::new(0.1, 1.0, 0.15),
            ground_material: Material::Concrete,
            sun_color: SUN_COLOR,
            haze: HAZE,
            fog: [60.0, 140.0],
            // Warm indoor light, soft contrast.
            grade: Grade {
                gain: [1.05, 1.0, 0.92],
                saturation: 1.0,
                contrast: 0.98,
                shadows: [1.0, 0.96, 0.9],
                ..Grade::NONE
            },
        },
        SceneKind::Carnival => Environment {
            // A warm, late afternoon.
            sky: [0.7, 0.8, 0.94],
            ground: [0.34, 0.47, 0.22],
            sun: Vec3::new(-0.6, 0.75, 0.4),
            ground_material: Material::Grass,
            sun_color: SUN_COLOR,
            haze: HAZE,
            fog: [35.0, 110.0],
            // Golden light, rich colour, violet shade.
            grade: Grade {
                gain: [1.08, 1.0, 0.88],
                saturation: 1.05,
                contrast: 1.06,
                shadows: [0.94, 0.9, 1.06],
                ..Grade::NONE
            },
        },
        SceneKind::Forest => Environment {
            // Cool mountain air, clear enough to see the peaks.
            sky: [0.58, 0.7, 0.84],
            ground: [0.22, 0.3, 0.16],
            sun: Vec3::new(0.55, 0.85, -0.3),
            ground_material: Material::Grass,
            sun_color: SUN_COLOR,
            haze: HAZE,
            fog: [30.0, 150.0],
            // Crisp alpine air, blue in the shade.
            grade: Grade {
                gain: [0.97, 1.0, 1.03],
                saturation: 1.0,
                contrast: 1.08,
                shadows: [0.9, 0.97, 1.06],
                ..Grade::NONE
            },
        },
        SceneKind::River => Environment {
            // Humid jungle haze under a high sun.
            sky: [0.68, 0.78, 0.82],
            ground: [0.26, 0.36, 0.16],
            sun: Vec3::new(0.3, 1.0, 0.45),
            ground_material: Material::Grass,
            sun_color: SUN_COLOR,
            haze: HAZE,
            fog: [28.0, 105.0],
            // Humid: soft contrast, green-tinged shade.
            grade: Grade {
                gain: [1.02, 1.02, 0.95],
                saturation: 1.05,
                contrast: 0.95,
                shadows: [0.95, 1.02, 0.97],
                ..Grade::NONE
            },
        },
        SceneKind::Arena => Environment {
            // Floodlit dusk over dark slate.
            sky: [0.5, 0.52, 0.64],
            ground: [0.36, 0.36, 0.38],
            sun: Vec3::new(-0.35, 0.9, -0.5),
            ground_material: Material::Concrete,
            sun_color: SUN_COLOR,
            haze: HAZE,
            fog: [40.0, 120.0],
            // Hard floodlit dusk, cold shade.
            grade: Grade {
                gain: [1.0, 0.98, 1.03],
                saturation: 0.92,
                contrast: 1.15,
                shadows: [0.88, 0.9, 1.08],
                ..Grade::NONE
            },
        },
        SceneKind::Royale => Environment {
            // A bright island morning with a sea breeze clearing the haze.
            sky: [0.62, 0.8, 0.96],
            ground: [0.36, 0.5, 0.24],
            sun: Vec3::new(0.5, 0.9, 0.2),
            ground_material: Material::Grass,
            sun_color: SUN_COLOR,
            haze: HAZE,
            fog: [38.0, 120.0],
            // Clear morning, bright and vivid.
            grade: Grade {
                gain: [1.02, 1.0, 0.98],
                saturation: 1.1,
                contrast: 1.04,
                shadows: [0.95, 0.99, 1.05],
                ..Grade::NONE
            },
        },
        SceneKind::Warfront => Environment {
            // Overcast, smoky, over churned ground.
            sky: [0.62, 0.64, 0.66],
            ground: [0.36, 0.38, 0.24],
            sun: Vec3::new(-0.4, 0.8, 0.35),
            ground_material: Material::Grass,
            sun_color: SUN_COLOR,
            haze: HAZE,
            fog: [40.0, 125.0],
            // Washed out, olive and grim, but not so grey that the danger
            // line loses its red.
            grade: Grade {
                gain: [1.0, 0.98, 0.9],
                saturation: 0.85,
                contrast: 1.12,
                shadows: [0.95, 0.94, 0.88],
                ..Grade::NONE
            },
        },
        SceneKind::Cornucopia => Environment {
            sky: [0.56, 0.74, 0.94],
            ground: [0.3, 0.44, 0.2],
            sun: Vec3::new(0.25, 1.0, -0.35),
            ground_material: Material::Grass,
            sun_color: SUN_COLOR,
            haze: HAZE,
            fog: [42.0, 130.0],
            // Summer gold over the meadow.
            grade: Grade {
                gain: [1.03, 1.0, 0.95],
                saturation: 1.1,
                contrast: 1.05,
                shadows: [0.94, 0.97, 1.05],
                ..Grade::NONE
            },
        },
    }
}

pub(crate) fn material(m: game::Material) -> Material {
    match m {
        game::Material::Plain => Material::Plain,
        game::Material::Wood => Material::Wood,
        game::Material::Brick => Material::Brick,
        game::Material::Plaster => Material::Plaster,
        game::Material::Concrete => Material::Concrete,
        game::Material::Asphalt => Material::Asphalt,
        game::Material::Tile => Material::Tile,
        game::Material::Grass => Material::Grass,
        game::Material::Foliage => Material::Foliage,
        game::Material::Fabric => Material::Fabric,
        game::Material::Metal => Material::Metal,
        game::Material::Water => Material::Water,
        game::Material::Stone => Material::Stone,
    }
}

/// Owned instances, figures, and wedges, so a frame can borrow them as a
/// `SceneDraw`.
#[derive(Clone, Debug)]
pub struct Scene {
    pub instances: Vec<Instance>,
    pub models: Vec<Placed>,
    pub figures: Vec<Figure>,
    pub wedges: Vec<Wedge>,
    pub env: Environment,
    /// The clock water ripples by, in seconds.
    pub seconds: f32,
}

impl Scene {
    /// Adds ripe `food`, full `flasks`, stocked `racks`, and the edge of
    /// `zone`: red strips on the ground along its sides and a red frame at
    /// its ceiling.
    pub fn with_supplies(
        mut self,
        zone: Option<Zone>,
        food: &[Food],
        flasks: &[Flask],
        racks: &[Rack],
    ) -> Scene {
        for r in racks {
            let at = Vec3::new(r.at.x, r.at.y, r.at.z);
            let turn = (at.x * 39.346 + at.z * 11.135).sin() * std::f32::consts::PI;
            self.instances.extend(rack(at, turn, r.weapon));
        }
        for f in flasks {
            let at = Vec3::new(f.at.x, f.at.y, f.at.z);
            self.instances
                .extend(placed(Mat4::from_translation(at), bottle(f.potion)));
        }
        for f in food {
            let at = Vec3::new(f.at.x, f.at.y, f.at.z);
            // Each spot turned its own way, fixed by where it lies.
            let yaw = (at.x * 12.9898 + at.z * 78.233).sin() * std::f32::consts::PI;
            let place = Mat4::from_rotation_translation(Quat::from_rotation_y(yaw), at);
            self.instances.extend(placed(place, dish(f.dish)));
        }
        let Some(z) = zone.filter(|z| !z.is_whole()) else {
            return self;
        };
        let ([cx, cz], [hx, hz], w) = ([z.center.x, z.center.y], [z.half.x, z.half.y], EDGE_WIDTH);
        for y in [0.03, z.ceiling] {
            for (dx, dz, size) in [
                (0.0, hz, Vec3::new(2.0 * hx, w, w)),
                (0.0, -hz, Vec3::new(2.0 * hx, w, w)),
                (hx, 0.0, Vec3::new(w, w, 2.0 * hz)),
                (-hx, 0.0, Vec3::new(w, w, 2.0 * hz)),
            ] {
                let center = Vec3::new(cx + dx, y, cz + dz);
                self.instances.push(
                    Instance::new(Shape::Box, center, size, 0.0, DANGER)
                        .with_material(Material::Glow),
                );
            }
        }
        self
    }

    /// Adds the arena's `hazard` as it lies now: a wall of fire as a
    /// glowing strip under two ranks of leaping flames, a fog bank as
    /// stacked sheets of haze, a flood as every water and spring of
    /// `world` swollen past its banks.
    pub fn with_hazard(mut self, hazard: Option<Hazard>, world: &World) -> Scene {
        match hazard {
            None => {}
            Some(Hazard::Fire { band }) => {
                let (c, size) = (band.center(), band.max - band.min);
                self.instances.push(
                    Instance::new(
                        Shape::Box,
                        Vec3::new(c.x, 0.05, c.y),
                        Vec3::new(size.x, 0.1, size.y),
                        0.0,
                        EMBER,
                    )
                    .with_material(Material::Glow),
                );
                let along_x = size.x >= size.y;
                let (long, deep) = if along_x {
                    (size.x, size.y)
                } else {
                    (size.y, size.x)
                };
                let n = ((long / FLAME_STEP) as usize).min(MAX_FLAMES);
                let step = long / n.max(1) as f32;
                for rank in [0.25, 0.75] {
                    for i in 0..n {
                        let seed = i as f32 * 1.7 + rank * 9.0;
                        let leap = 0.5 + 0.5 * (self.seconds * 7.0 + seed).sin();
                        let high = FLAME_LOW + (FLAME_HIGH - FLAME_LOW) * leap;
                        let a = (i as f32 + 0.5 + 0.3 * seed.sin()) * step;
                        let d = deep * rank;
                        let at = if along_x {
                            Vec2::new(band.min.x + a, band.min.y + d)
                        } else {
                            Vec2::new(band.min.x + d, band.min.y + a)
                        };
                        let wide = deep.min(1.1);
                        self.instances.push(
                            Instance::new(
                                Shape::Box,
                                Vec3::new(at.x, high / 2.0, at.y),
                                Vec3::new(wide, high, wide),
                                seed,
                                if i % 2 == 0 { FLAME } else { EMBER },
                            )
                            .with_material(Material::Glow),
                        );
                    }
                }
            }
            Some(Hazard::Fog { center, radius }) => {
                for k in 0..FOG_SHEETS {
                    let t = k as f32 / (FOG_SHEETS - 1) as f32;
                    self.wedges.push(Wedge {
                        center: Vec3::new(center.x, 0.25 + t * (FOG_HEIGHT - 0.4), center.y),
                        yaw: 0.0,
                        half_angle: std::f32::consts::PI,
                        radius: radius * (1.0 - 0.06 * t),
                        color: FOG,
                    });
                }
            }
            Some(Hazard::Flood { rise }) => {
                let water = world.water.iter().take(game::MAX_WATER).copied();
                let springs = world.springs.iter().map(|s| game::Footprint::Circle {
                    center: s.center,
                    radius: s.radius,
                });
                for w in water.chain(springs) {
                    let (shape, c, size) = match w {
                        game::Footprint::Circle { center, radius } => {
                            let d = 2.0 * (radius + rise);
                            (Shape::Cylinder, center, Vec2::new(d, d))
                        }
                        game::Footprint::Aabb(a) => {
                            let a = a.grow(rise);
                            (Shape::Box, a.center(), a.max - a.min)
                        }
                    };
                    self.instances.push(
                        Instance::new(
                            shape,
                            Vec3::new(c.x, 0.06, c.y),
                            Vec3::new(size.x, 0.05, size.y),
                            0.0,
                            FLOOD,
                        )
                        .with_material(Material::Water),
                    );
                }
            }
        }
        self
    }

    /// Rings every pedestal of `world` while `mode` holds its players on
    /// them through the hide, so anyone can see how far is too far.
    pub fn with_pedestals(mut self, world: &World, mode: Mode, phase: Phase) -> Scene {
        if mode.held(phase) {
            for p in world.starts().iter().take(MAX_PEDESTALS) {
                self.wedges.push(Wedge {
                    center: Vec3::new(p.x, 0.1, p.y),
                    yaw: 0.0,
                    half_angle: std::f32::consts::PI,
                    radius: PEDESTAL_RADIUS,
                    color: HELD,
                });
            }
        }
        self
    }

    /// Stretches every seeker's catch wedge to `catch_dist`, the round's
    /// real reach under the lobby's balance.
    pub fn with_reach(mut self, catch_dist: f32) -> Scene {
        for w in self.wedges.iter_mut().filter(|w| w.color == WEDGE) {
            w.radius = catch_dist;
        }
        self
    }

    /// Fits the scene to `mode`. Nobody catches by hand in a combat mode,
    /// so no catch wedges. In a war every hider wears its side's blue
    /// against the seekers' red.
    pub fn with_mode(mut self, mode: Mode) -> Scene {
        if mode.combat() {
            self.wedges.retain(|w| w.color != WEDGE);
        }
        if mode == Mode::Warfront {
            let red = [SEEKER, SEEKER.map(|c| c * DOWN_SHADE)];
            for f in self
                .figures
                .iter_mut()
                .filter(|f| !red.contains(&f.paint.top))
            {
                f.paint.top = SIDE;
            }
        }
        self
    }

    /// Lays the cone a `weapon` covers from `body` along the ground under
    /// `tuning`: as long as its range, and at its end as wide across as a
    /// shot that has flown that far strikes.
    pub fn with_aim(mut self, body: Body, weapon: Weapon, tuning: Tuning) -> Scene {
        let spec = weapon.spec();
        let radius = spec.range(tuning).max(0.1);
        self.wedges.push(Wedge {
            center: feet(body) + Vec3::Y * 0.03,
            yaw: body.yaw,
            half_angle: (spec.radius_at(radius) / radius).atan(),
            radius,
            color: AIM,
        });
        self
    }

    /// Adds each shot in `flights` as its weapon throws it: an arrow, a
    /// thrown dagger, or a bullet's glowing streak, in flight with a
    /// fading trail as long as it has flown, and one that just landed as a
    /// puff.
    pub fn with_flights(mut self, flights: &[Projectile]) -> Scene {
        for a in flights {
            let tip = Vec3::new(a.at.x, a.at.y + ARROW_LIFT, a.at.z);
            if a.landed {
                self.instances.push(
                    Instance::new(Shape::Sphere, tip, Vec3::splat(PUFF), 0.0, PUFF_COLOR)
                        .with_material(Material::Glow),
                );
                continue;
            }
            let dir = facing(a.yaw);
            let flown = Vec2::new(a.at.x - a.from.x, a.at.z - a.from.z).length();
            let length = match a.weapon {
                Weapon::Bow => {
                    self.instances.extend(arrow(tip, dir, ARROW_LENGTH));
                    ARROW_LENGTH
                }
                Weapon::Daggers => {
                    let reach = 0.255 * THROWN;
                    let place =
                        aimed(tip - dir * reach, dir) * Mat4::from_scale(Vec3::splat(THROWN));
                    self.instances.extend(placed(place, models::arm(a.weapon)));
                    reach + 0.12 * THROWN
                }
                Weapon::Pistol | Weapon::Rifle | Weapon::MachineGun => {
                    let streak = TRACER.min(flown.max(0.05));
                    self.instances.push(
                        rod(tip - dir * streak, tip, [0.04; 2], models::accent(a.weapon))
                            .with_material(Material::Glow),
                    );
                    streak
                }
            };
            let trail = (flown - length).clamp(0.0, TRAIL);
            if trail > 0.0 {
                self.wedges.push(Wedge {
                    center: tip - dir * (length + trail),
                    yaw: a.yaw,
                    half_angle: (0.03 / trail).atan(),
                    radius: trail,
                    color: TRAIL_COLOR,
                });
            }
        }
        self
    }

    pub fn draw(&self) -> SceneDraw<'_> {
        SceneDraw {
            instances: &self.instances,
            models: &self.models,
            figures: &self.figures,
            wedges: &self.wedges,
            veils: &[],
            lights: &[],
            env: self.env,
            seconds: self.seconds,
        }
    }
}

/// Every avatar in `view`: yours, predicted, then everyone else.
pub fn avatars(view: &ViewState<'_>) -> Vec<AvatarView> {
    view.me.iter().chain(&view.others).copied().collect()
}

/// `world` with `avatars` standing in it, each mid-stride as `gaits` has
/// it. The downed and dead lie where they fell; the caught who left are not
/// drawn, and neither is `hidden`'s figure, though a seeker's wedge still
/// is. Frozen hiders stand in ice, and only seekers on the hunt carry a
/// wedge.
pub fn scene(
    world: &World,
    avatars: &[AvatarView],
    hidden: Option<PlayerId>,
    gaits: &Gaits,
) -> Scene {
    let mut instances: Vec<Instance> = Vec::with_capacity(world.props.len() * 8);
    let mut models = Vec::new();
    for p in &world.props {
        scenery::prop(world.kind, p, &mut instances, &mut models);
    }
    scenery::river(world.kind, &world.water, &mut instances);
    let mut wedges = Vec::new();
    for d in &world.pads {
        let at = Vec3::new(d.center.x, d.y, d.center.y);
        scenery::pad(at, d.radius, PAD, &mut instances);
        wedges.extend(pad_rings(at, d.radius, gaits.at_ms()));
    }
    let mut figures = Vec::new();
    for a in avatars {
        let pose = gaits.pose(a.id);
        if a.status.is_out() && pose.fallen == 0.0 {
            continue;
        }
        let feet = feet(a.body);
        if hidden != Some(a.id) && a.costume == Costume::Crocodile {
            // In water only its back and eyes show.
            let sunk = if world.in_water(a.body.pos, a.body.y) {
                SUNK
            } else {
                0.0
            };
            let at = feet - Vec3::Y * sunk;
            let roll = belly_up(at, a.body.yaw, pose.fallen);
            instances.extend(moved(crocodile(at, a.body.yaw, pose), roll));
        } else if hidden != Some(a.id) {
            let figure = Figure {
                character: character(a.id, a.costume),
                feet,
                yaw: a.body.yaw,
                paint: Paint::suit(match a.status {
                    Status::Frozen => ICE,
                    Status::Down { .. } => color(a.id, a.role).map(|c| c * DOWN_SHADE),
                    _ => color(a.id, a.role),
                }),
                pose,
                outfit: Outfit::Bare,
                scale: 1.0,
            };
            // What it wears is placed on it standing, then falls with it.
            let upright = Figure {
                pose: Pose {
                    fallen: 0.0,
                    ..pose
                },
                ..figure
            };
            let fall = Mat4::from(figure::toppled(&figure));
            if let Some(weapon) = a.armed {
                let drop = dropped(&upright, pose.fallen);
                instances.extend(moved(held(&upright, weapon), drop));
            }
            instances.extend(moved(gear(&upright, a.costume), fall));
            figures.push(figure);
        }
        if a.role == Role::Seeker && a.status == Status::Active {
            wedges.push(Wedge {
                center: feet + Vec3::Y * 0.02,
                yaw: a.body.yaw,
                half_angle: CATCH_HALF_ANGLE,
                radius: CATCH_DIST,
                color: WEDGE,
            });
        }
    }
    Scene {
        instances,
        models,
        figures,
        wedges,
        env: environment(world.kind),
        // Wrapped, so f32 keeps sub-frame precision in a long session.
        seconds: (gaits.at_ms() / 1000.0 % 3600.0) as f32,
    }
}

/// Translucent rings rising off a pad at `at` and fading as they go.
fn pad_rings(at: Vec3, radius: f32, now_ms: f64) -> impl Iterator<Item = Wedge> {
    (0..PAD_RINGS).map(move |i| {
        let t = ((now_ms / RING_MS + i as f64 / PAD_RINGS as f64).fract()) as f32;
        let [r, g, b] = PAD;
        Wedge {
            center: at + Vec3::Y * (0.05 + t * RING_RISE),
            yaw: 0.0,
            half_angle: std::f32::consts::PI,
            radius: radius * (1.0 - 0.3 * t),
            color: [r, g, b, 0.45 * (1.0 - t)],
        }
    })
}

/// Third person behind `body`, looking along `yaw`.
pub fn follow(body: Body, yaw: f32) -> FollowCamera {
    FollowCamera::new(feet(body), yaw)
}

/// A spectator's camera: higher and further back than `follow`, circling
/// `body` at `yaw`.
pub fn orbit(body: Body, yaw: f32) -> FollowCamera {
    FollowCamera {
        pitch: 0.6,
        distance: 9.0,
        ..FollowCamera::new(feet(body), yaw)
    }
}

/// How far back `cam` can sit without a solid between the eye and the
/// watched avatar.
pub fn free_distance(world: &World, cam: &FollowCamera) -> f32 {
    cam.free_distance(|from, to| {
        let g = |v: Vec3| game::Vec3::new(v.x, v.y, v.z);
        world.ray_hit(g(from), g(to)).unwrap_or(f32::INFINITY)
    })
}

/// `cam` as far back as `world` lets it, with no easing.
pub fn clipped(world: &World, cam: FollowCamera, aspect: f32) -> View {
    cam.view_at(free_distance(world, &cam), aspect)
}

/// How long the eye takes to get about two thirds of the way back out after
/// a wall stops pulling it in.
const EASE_OUT_MS: f64 = 350.0;

/// The eye's distance from the followed avatar across frames. A wall pulls
/// it in at once, so the eye never sees through it; once the way clears it
/// eases back out, so passing a pole does not make it pop.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Zoom {
    pub distance: f32,
    at_ms: f64,
}

impl Zoom {
    /// This frame's distance, given `free_distance` now.
    pub fn next(prev: Option<Zoom>, free: f32, now_ms: f64) -> Zoom {
        let distance = match prev {
            Some(z) if z.distance < free => {
                let dt = (now_ms - z.at_ms).max(0.0);
                let k = 1.0 - (-dt / EASE_OUT_MS).exp() as f32;
                z.distance + (free - z.distance) * k
            }
            _ => free,
        };
        Zoom {
            distance,
            at_ms: now_ms,
        }
    }
}

/// What `cam` sees at `zoom`'s distance. `own` is your avatar when `cam`
/// follows it, left out when the eye is too close to it.
pub fn shot(
    world: &World,
    avatars: &[AvatarView],
    cam: &FollowCamera,
    zoom: Zoom,
    own: Option<PlayerId>,
    aspect: f32,
    gaits: &Gaits,
) -> (View, Scene) {
    let hidden = own.filter(|_| zoom.distance < lightrender::camera::CLOSE);
    (
        cam.view_at(zoom.distance, aspect),
        scene(world, avatars, hidden, gaits),
    )
}

#[cfg(test)]
mod tests {
    use game::rules::EYE_Y;
    use game::{Body, Control, Dish, Potion, Prop, SceneKind};

    use super::*;

    fn avatar(id: u32, role: Role, status: Status, pos: Vec2) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos,
                yaw: 0.5,
                ..Body::default()
            },
            role,
            status,
            control: Control::Human,
            armed: None,
            costume: Costume::Person,
            district: None,
        }
    }

    fn centre(i: &Instance) -> Vec3 {
        i.model.transform_point3(Vec3::ZERO)
    }

    #[test]
    fn props_become_instances_with_their_colour_material_and_place() {
        let mut world = World::open(SceneKind::Park);
        world.props.push(Prop {
            shape: game::Shape::Cylinder,
            center: game::Vec3::new(1.0, 2.0, 3.0),
            size: game::Vec3::new(0.5, 4.0, 0.5),
            color: [255, 0, 51],
            material: game::Material::Brick,
        });
        let s = scene(&world, &[], None, &Gaits::default());
        assert_eq!(s.instances.len(), 1);
        let i = s.instances[0];
        assert_eq!(i.shape, Shape::Cylinder);
        assert_eq!(i.color, [1.0, 0.0, 0.2]);
        assert_eq!(i.material, Material::Brick);
        assert!(centre(&i).abs_diff_eq(Vec3::new(1.0, 2.0, 3.0), 1e-6));
        assert!(s.wedges.is_empty());
    }

    #[test]
    fn pads_glow_and_send_up_rings_that_fade_as_they_rise() {
        let mut world = World::open(SceneKind::Park);
        world.pads.push(game::Pad {
            center: Vec2::new(3.0, -2.0),
            radius: 0.7,
            y: 1.5,
            boost: 10.0,
        });
        let mut gaits = Gaits::default();
        gaits.update(&[], game::Mode::Classic, 400.0);
        let s = scene(&world, &[], None, &gaits);
        assert!(
            s.instances
                .iter()
                .any(|i| i.material == Material::Glow && i.color == PAD),
            "it glows"
        );
        assert_eq!(s.wedges.len(), PAD_RINGS);
        let mut rings = s.wedges.clone();
        rings.sort_by(|a, b| a.center.y.total_cmp(&b.center.y));
        assert!(rings.iter().all(|w| w.center.y > 1.5), "above the pad");
        assert!(
            rings.windows(2).all(|w| w[0].color[3] > w[1].color[3]),
            "higher rings are fainter"
        );
        gaits.update(&[], game::Mode::Classic, 700.0);
        let later = scene(&world, &[], None, &gaits);
        assert_ne!(later.wedges[0].center.y, s.wedges[0].center.y, "they move");
    }

    #[test]
    fn the_dead_lie_where_they_fell_with_what_they_carried() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::City);
        let props = scene(&world, &[], None, &Gaits::default()).instances.len();
        let at = Vec2::new(-5.0, 0.0);
        let mut dead = avatar(3, Role::Hider, Status::Died(game::Cause::Zone), at);
        dead.armed = Some(Weapon::Rifle);
        dead.costume = Costume::Hunter;
        let mut croc = avatar(4, Role::Seeker, Status::Caught, Vec2::new(5.0, 0.0));
        croc.costume = Costume::Crocodile;
        let mut gaits = Gaits::default();
        gaits.update(&[dead, croc], game::Mode::Royale, 0.0);
        let s = scene(&world, &[dead, croc], None, &gaits);
        assert_eq!(s.figures.len(), 1, "the dead hunter is drawn");
        assert_eq!(s.figures[0].pose.fallen, 1.0);
        let carried = &s.instances[props..];
        assert!(!carried.is_empty(), "rifle, gear, and crocodile");
        for i in carried {
            let y = i.model.w_axis.y;
            assert!(y < 0.45, "lying low, not {:?} at {y}", i.shape);
        }
        gaits.update(&[], game::Mode::Royale, 100.0);
        let gone = scene(&world, &[dead, croc], None, &gaits);
        assert!(gone.figures.is_empty(), "the caught who left are not drawn");
    }

    #[test]
    fn the_seeker_is_red_with_a_catch_wedge_and_the_caught_are_not_drawn() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::City);
        let seeker = avatar(1, Role::Seeker, Status::Active, Vec2::new(2.0, -1.0));
        let hider = avatar(2, Role::Hider, Status::Active, Vec2::new(5.0, 5.0));
        let caught = avatar(3, Role::Hider, Status::Caught, Vec2::new(-5.0, 0.0));
        let s = scene(&world, &[seeker, hider, caught], None, &Gaits::default());

        assert_eq!(s.figures.len(), 2, "no caught figure");
        assert_eq!(s.figures[0].paint.top, SEEKER);
        assert_eq!(s.figures[0].feet, Vec3::new(2.0, 0.0, -1.0));
        assert_eq!(s.figures[0].yaw, 0.5);
        assert_ne!(s.figures[1].paint.top, SEEKER);
        assert_ne!(
            s.figures[0].character, s.figures[1].character,
            "neighbouring ids wear different bodies"
        );

        assert_eq!(s.wedges.len(), 1);
        let w = s.wedges[0];
        assert_eq!(
            (w.radius, w.half_angle, w.yaw),
            (CATCH_DIST, CATCH_HALF_ANGLE, 0.5)
        );
        assert!(w.center.x == 2.0 && w.center.z == -1.0);
        assert!(w.color[0] > 0.9 && w.color[1] < 0.1);
    }

    #[test]
    fn frozen_hiders_stand_in_ice_and_turning_seekers_carry_no_wedge_yet() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::City);
        let frozen = avatar(2, Role::Hider, Status::Frozen, Vec2::new(5.0, 5.0));
        let turning = avatar(
            3,
            Role::Seeker,
            Status::Turning {
                until: game::Tick(9),
            },
            Vec2::ZERO,
        );
        let s = scene(&world, &[frozen, turning], None, &Gaits::default());
        assert_eq!(s.figures.len(), 2);
        assert_eq!(s.figures[0].paint.top, ICE);
        assert_eq!(s.figures[1].paint.top, SEEKER);
        assert!(s.wedges.is_empty());
    }

    #[test]
    fn the_catch_wedge_reaches_as_far_as_the_balance_lets_seekers_catch() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::Park);
        let seeker = avatar(1, Role::Seeker, Status::Active, Vec2::ZERO);
        let s = scene(&world, &[seeker], None, &Gaits::default()).with_reach(2.4);
        let radii: Vec<f32> = s.wedges.iter().map(|w| w.radius).collect();
        let rings = s.wedges.iter().filter(|w| w.color != WEDGE).count();
        assert_eq!(radii.iter().filter(|&&r| r == 2.4).count(), 1, "{radii:?}");
        assert_eq!(rings + 1, s.wedges.len(), "pad rings keep their size");
    }

    #[test]
    fn hider_colours_are_fixed_per_player_and_never_red() {
        for id in 0..16 {
            let c = color(PlayerId(id), Role::Hider);
            assert_eq!(c, color(PlayerId(id), Role::Hider));
            assert_ne!(c, SEEKER);
        }
        assert_ne!(
            color(PlayerId(1), Role::Hider),
            color(PlayerId(2), Role::Hider)
        );
    }

    fn on_rack(weapon: Weapon) -> Rack {
        Rack {
            at: game::Vec3::new(6.0, 0.0, -3.0),
            weapon,
        }
    }

    #[test]
    fn every_rack_lies_on_its_glowing_disc_and_each_kind_looks_its_own() {
        let world = World::open(SceneKind::Park);
        let base = scene(&world, &[], None, &Gaits::default());
        let mut looks = Vec::new();
        for weapon in Weapon::ALL {
            let s = base
                .clone()
                .with_supplies(None, &[], &[], &[on_rack(weapon)]);
            let added = &s.instances[base.instances.len()..];
            assert!(added.len() > 3, "{weapon:?}: a disc and a weapon");
            for i in added {
                let c = centre(i);
                assert!(c.y < 0.15, "{weapon:?}: {c:?} lies on the ground");
                assert!(
                    Vec2::new(c.x - 6.0, c.z + 3.0).length() < RACK,
                    "{weapon:?}: {c:?} on its rack"
                );
            }
            let rim = added[0];
            assert_eq!(rim.material, Material::Glow);
            assert_eq!(rim.color, models::accent(weapon));
            let mut shape: Vec<(Shape, [i32; 3])> = added
                .iter()
                .map(|i| {
                    let size = i.model.to_scale_rotation_translation().0;
                    (i.shape, (size * 1000.0).round().as_ivec3().to_array())
                })
                .collect();
            shape.sort_by_key(|(s, k)| (format!("{s:?}"), *k));
            looks.push(shape);
        }
        for (i, a) in looks.iter().enumerate() {
            for b in &looks[i + 1..] {
                assert_ne!(a, b, "two kinds look alike");
            }
        }
    }

    #[test]
    fn the_aim_cone_runs_as_far_as_a_shot_flies_and_opens_as_wide_as_it_strikes() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::Park);
        let seeker = avatar(1, Role::Seeker, Status::Active, Vec2::ZERO);
        let base = scene(&world, &[seeker], None, &Gaits::default()).with_reach(2.0);
        let tuning = Tuning::default();
        let cone = |weapon| {
            let aimed = base.clone().with_aim(seeker.body, weapon, tuning);
            aimed.wedges.last().copied().expect("an aim cone")
        };
        for weapon in Weapon::ALL {
            let spec = weapon.spec();
            let aim = cone(weapon);
            assert_eq!(aim.radius, spec.range(tuning), "{weapon:?}");
            let half = aim.radius * aim.half_angle.tan();
            let want = spec.radius + spec.range(tuning) * spec.half_angle.tan();
            assert!((half - want).abs() < 1e-4, "{weapon:?}: {half} not {want}");
        }
        assert!(cone(Weapon::Rifle).half_angle > cone(Weapon::Pistol).half_angle);
        assert_eq!(
            base.clone()
                .with_aim(seeker.body, Weapon::Bow, Tuning::new(100))
                .wedges
                .last()
                .map(|w| w.radius),
            Some(Weapon::Bow.spec().range(Tuning::new(100))),
            "balance stretches it"
        );
    }

    fn flight(from: f32, at: f32, landed: bool) -> Projectile {
        fired(Weapon::Bow, from, at, landed)
    }

    fn fired(weapon: Weapon, from: f32, at: f32, landed: bool) -> Projectile {
        Projectile {
            id: 1,
            by: PlayerId(1),
            weapon,
            from: game::Vec3::new(2.0, EYE_Y, from),
            at: game::Vec3::new(2.0, EYE_Y, at),
            yaw: 0.0,
            landed,
        }
    }

    #[test]
    fn each_kind_of_shot_flies_its_own_shape_along_its_line() {
        let world = World::open(SceneKind::Park);
        let base = scene(&world, &[], None, &Gaits::default());
        let parts = |weapon| {
            let s = base.clone().with_flights(&[fired(weapon, 0.0, 6.0, false)]);
            s.instances[base.instances.len()..].to_vec()
        };
        let tracer = parts(Weapon::Rifle);
        assert_eq!(tracer.len(), 1, "a bullet is one streak");
        assert_eq!(tracer[0].material, Material::Glow);
        let c = centre(&tracer[0]);
        assert!((c.z - (6.0 - TRACER / 2.0)).abs() < 1e-4, "behind its tip");
        let dagger = parts(Weapon::Daggers);
        let steel = |p: &[Instance]| p.iter().any(|i| i.material == Material::Metal);
        assert!(steel(&dagger), "a steel blade");
        assert!(!steel(&parts(Weapon::Bow)), "unlike an arrow");
        for i in &dagger {
            let c = centre(i);
            assert!((c.x - 2.0).abs() < 1e-4 && c.z <= 6.0 + 1e-4, "{c:?}");
        }
    }

    #[test]
    fn an_arrow_in_flight_points_its_way_trailing_what_it_has_flown() {
        let world = World::open(SceneKind::Park);
        let base = scene(&world, &[], None, &Gaits::default());
        let s = base.clone().with_flights(&[flight(0.0, 6.0, false)]);
        let parts = &s.instances[base.instances.len()..];
        assert!(parts.iter().any(|i| i.material == Material::Glow), "a head");
        let zs: Vec<f32> = parts.iter().map(|i| centre(i).z).collect();
        let (back, front) = zs
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &z| (lo.min(z), hi.max(z)));
        assert!(
            front <= 6.0 && back >= 6.0 - ARROW_LENGTH,
            "{back}..{front}"
        );
        for i in parts {
            let c = centre(i);
            assert!((c.x - 2.0).abs() < 1e-4, "{c:?} along its yaw");
            assert!((c.y - EYE_Y - ARROW_LIFT).abs() < 1e-4, "{c:?} level");
        }
        let trail = s.wedges.last().copied().expect("a trail");
        assert_eq!(trail.radius, TRAIL);
        assert!((trail.center.z + TRAIL - (6.0 - ARROW_LENGTH)).abs() < 1e-4);

        let young = base.clone().with_flights(&[flight(0.0, 1.0, false)]);
        let trail = young.wedges.last().copied().expect("a short trail");
        assert!(
            (trail.radius - (1.0 - ARROW_LENGTH)).abs() < 1e-5,
            "only what it flew"
        );

        let landed = base.clone().with_flights(&[flight(0.0, 6.0, true)]);
        let puff = &landed.instances[base.instances.len()..];
        assert_eq!(puff.len(), 1, "a puff, no arrow");
        assert_eq!(puff[0].shape, Shape::Sphere);
        assert_eq!(landed.wedges.len(), base.wedges.len(), "and no trail");
    }

    #[test]
    fn a_gunner_holds_its_gun_in_the_right_hand_pointing_ahead() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::Park);
        let mut gunner = avatar(1, Role::Hider, Status::Active, Vec2::new(3.0, 1.0));
        let bare = scene(&world, &[gunner], None, &Gaits::default());
        gunner.armed = Some(Weapon::Rifle);
        let s = scene(&world, &[gunner], None, &Gaits::default());
        let parts = &s.instances[bare.instances.len()..];
        assert_eq!(parts.len(), models::arm(Weapon::Rifle).len());
        let hand = Vec3::from(
            figure::joint(&s.figures[0], Joint::RightHand)
                .unwrap()
                .translation,
        );
        let sight = parts
            .iter()
            .find(|i| i.material == Material::Glow)
            .expect("a glowing sight");
        let ahead = (centre(sight) - hand).dot(facing(gunner.body.yaw));
        assert!(ahead > 0.0, "pointing ahead: {ahead}");
        for i in parts {
            assert!(centre(i).distance(hand) < 0.8, "{:?} in hand", centre(i));
        }
    }

    #[test]
    fn an_armed_player_holds_a_bow_in_the_left_hand_and_nocks_an_arrow_to_draw() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::Park);
        let mut archer = avatar(1, Role::Seeker, Status::Active, Vec2::new(3.0, 1.0));
        let bare = scene(&world, &[archer], None, &Gaits::default());
        archer.armed = Some(Weapon::Bow);
        let rest = scene(&world, &[archer], None, &Gaits::default());
        let held = &rest.instances[bare.instances.len()..];
        assert!(held.len() > BOW_SEGMENTS, "a bow and its string");
        let hand = figure::joint(&rest.figures[0], Joint::LeftHand)
            .unwrap()
            .translation;
        for i in held {
            assert!(
                centre(i).distance(hand.into()) < BOW_RADIUS * HELD_BOW * 1.2,
                "{:?} by the left hand",
                centre(i)
            );
        }
        assert!(
            !held.iter().any(|i| i.material == Material::Glow),
            "no arrow at rest"
        );

        let drawing: Gaits = [(
            archer.id,
            lightrender::figure::Pose {
                hands: gait::drawing(1.0),
                ..Default::default()
            },
        )]
        .into_iter()
        .collect();
        let drawn = scene(&world, &[archer], None, &drawing);
        let parts = &drawn.instances[bare.instances.len()..];
        let head = parts
            .iter()
            .find(|i| i.material == Material::Glow)
            .expect("an arrow nocked");
        let ahead = (centre(head) - feet(archer.body)).dot(facing(archer.body.yaw));
        assert!(ahead > 0.2, "pointing ahead: {ahead}");
    }

    #[test]
    fn a_downed_player_is_drawn_dim() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::Park);
        let down = avatar(
            1,
            Role::Seeker,
            Status::Down {
                until: game::Tick(9),
            },
            Vec2::ZERO,
        );
        let s = scene(&world, &[down], None, &Gaits::default());
        assert_eq!(s.figures[0].paint.top, SEEKER.map(|c| c * DOWN_SHADE));
        assert!(s.wedges.is_empty(), "a downed seeker catches no one");
    }

    #[test]
    fn a_full_flask_glows_where_it_stands() {
        let world = World::open(SceneKind::Park);
        let base = scene(&world, &[], None, &Gaits::default());
        let flask = Flask {
            at: game::Vec3::new(-4.0, 0.0, 1.0),
            potion: Potion::Veil,
        };
        let s = base.clone().with_supplies(None, &[], &[flask], &[]);
        let added = &s.instances[base.instances.len()..];
        assert_eq!(added.len(), bottle(Potion::Veil).len());
        assert!(
            added.iter().any(|i| i.material == Material::Glow),
            "the draught glows"
        );
        for i in added {
            let c = centre(i);
            assert!(
                Vec2::new(c.x + 4.0, c.z - 1.0).length() < 1e-4,
                "{c:?} upright on the spot"
            );
        }
    }

    #[test]
    fn an_off_centre_oblong_zone_is_edged_where_it_lies() {
        let world = World::open(SceneKind::Park);
        let base = scene(&world, &[], None, &Gaits::default());
        let zone = Zone {
            center: game::Vec2::new(10.0, -4.0),
            half: game::Vec2::new(30.0, 6.0),
            ceiling: 5.0,
        };
        let s = base.clone().with_supplies(Some(zone), &[], &[], &[]);
        let strips: Vec<Vec3> = s.instances[base.instances.len()..]
            .iter()
            .map(centre)
            .collect();
        for want in [
            Vec3::new(10.0, 0.03, 2.0),
            Vec3::new(10.0, 0.03, -10.0),
            Vec3::new(40.0, 0.03, -4.0),
            Vec3::new(-20.0, 0.03, -4.0),
        ] {
            assert!(
                strips.iter().any(|c| c.abs_diff_eq(want, 1e-4)),
                "a strip at {want}"
            );
        }
    }

    #[test]
    fn ripe_food_sits_on_its_spot_and_the_zone_edge_is_drawn_on_the_ground_and_at_its_ceiling() {
        let world = World::open(SceneKind::Park);
        let base = scene(&world, &[], None, &Gaits::default());
        let food = [Food {
            at: game::Vec3::new(3.0, 0.0, -2.0),
            dish: Dish::Apple,
        }];
        let zone = Zone {
            center: game::Vec2::ZERO,
            half: game::Vec2::new(15.0, 15.0),
            ceiling: 6.0,
        };
        let s = base.clone().with_supplies(Some(zone), &food, &[], &[]);
        let added = &s.instances[base.instances.len()..];
        let parts = dish(Dish::Apple).len();
        assert_eq!(added.len(), parts + 8, "an apple, four strips twice");
        for p in &added[..parts] {
            let c = centre(p);
            assert!(
                Vec2::new(c.x - 3.0, c.z + 2.0).length() < 0.3,
                "{c:?} on the spot"
            );
            assert!((0.0..0.5).contains(&c.y), "{c:?} on the ground");
            assert_ne!(p.material, Material::Glow, "food is not a light");
        }
        let edge = &added[parts..];
        assert!(edge.iter().all(|i| i.material == Material::Glow));
        let heights: Vec<f32> = edge.iter().map(|i| centre(i).y).collect();
        assert!(heights.contains(&6.0) && heights.contains(&0.03));
        assert!(
            edge.iter()
                .all(|i| centre(i).x.abs().max(centre(i).z.abs()) == 15.0)
        );

        let lobby = base
            .clone()
            .with_supplies(Some(Zone::EVERYWHERE), &[], &[], &[]);
        assert_eq!(
            lobby.instances.len(),
            base.instances.len(),
            "no edge to draw"
        );
    }

    #[test]
    fn each_scene_has_its_own_environment() {
        let all = SceneKind::ALL.map(environment);
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(a != b, "every scene has its own look");
            }
        }
    }

    #[test]
    fn a_jumping_avatar_is_drawn_and_followed_at_its_height() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::Park);
        let mut a = avatar(1, Role::Seeker, Status::Active, Vec2::ZERO);
        a.body.y = 2.0;
        let s = scene(&world, &[a], None, &Gaits::default());
        assert_eq!(s.figures[0].feet.y, 2.0, "figure stands at y = 2");
        assert!((s.wedges[0].center.y - 2.02).abs() < 1e-5, "wedge too");
        let cam = follow(a.body, 0.0);
        assert_eq!(cam.target.y, 2.0);
    }

    #[test]
    fn the_avatar_figure_is_as_tall_as_the_physics_body() {
        assert_eq!(lightrender::AVATAR_HEIGHT, game::physics::HEIGHT);
    }

    #[test]
    fn the_follow_camera_stays_on_the_near_side_of_a_wall() {
        let mut world = World::generate(SceneKind::Kitchen, 3);
        world.solids.clear();
        let open = clipped(&world, follow(Body::default(), 0.0), 1.5);
        world.solids.push(game::Solid {
            shape: game::Footprint::Aabb(game::Aabb2::centered(
                Vec2::new(0.0, -2.0),
                Vec2::new(5.0, 0.2),
            )),
            height: 3.0,
            base: 0.0,
        });
        let walled = clipped(&world, follow(Body::default(), 0.0), 1.5);
        assert!(open.eye.z < -2.5, "behind the avatar: {}", open.eye);
        assert!(
            walled.eye.z > -1.8,
            "pulled in front of the wall: {}",
            walled.eye
        );
    }

    /// Your avatar's head as a share of the screen height: its projected
    /// radius. None when it is not drawn.
    /// How much of the screen's height the first figure's head fills, as a
    /// ball 0.2 across just under the top of the figure, if one is drawn.
    fn head_size(view: &View, scene: &Scene) -> Option<f32> {
        let figure = scene.figures.first()?;
        let radius = 0.1;
        let skull = figure.feet + Vec3::Y * (lightrender::AVATAR_HEIGHT - radius);
        let dist = skull.distance(view.eye);
        if dist <= radius {
            return Some(f32::INFINITY);
        }
        let angle = (radius / dist).asin();
        Some(angle.tan() / (lightrender::camera::FOV_Y / 2.0).tan() / 2.0)
    }

    fn backed_against_a_wall(gap: f32) -> World {
        let mut world = World::generate(SceneKind::City, 3);
        world.solids.clear();
        world.props.clear();
        world.pads.clear();
        world.solids.push(game::Solid {
            shape: game::Footprint::Aabb(game::Aabb2::centered(
                Vec2::new(0.0, -gap - 0.5),
                Vec2::new(6.0, 0.5),
            )),
            height: 12.0,
            base: 0.0,
        });
        world
    }

    #[test]
    fn backed_against_a_wall_your_own_head_never_fills_the_view() {
        art::installed();
        art::installed();
        let mut me = avatar(1, Role::Seeker, Status::Active, Vec2::ZERO);
        me.body.yaw = 0.0;
        let cam = follow(me.body, 0.0);
        let mut drawn_at = Vec::new();
        for gap in [0.3, 0.6, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 6.0] {
            let world = backed_against_a_wall(gap);
            let zoom = Zoom::next(None, free_distance(&world, &cam), 0.0);
            let (view, scene) = shot(
                &world,
                &[me],
                &cam,
                zoom,
                Some(me.id),
                1.6,
                &Gaits::default(),
            );
            assert!(view.eye.z > -gap, "gap {gap}: eye {} in the wall", view.eye);
            assert_eq!(scene.wedges.len(), 1, "gap {gap}: your wedge still shows");
            if let Some(size) = head_size(&view, &scene) {
                assert!(size < 0.1, "gap {gap}: head is {size} of the screen");
                drawn_at.push(gap);
            }
        }
        assert!(
            drawn_at.contains(&6.0),
            "with room behind you, you are drawn"
        );
    }

    #[test]
    fn the_eye_snaps_in_at_once_and_eases_back_out() {
        let z = Zoom::next(None, 4.5, 0.0);
        let z = Zoom::next(Some(z), 0.8, 16.0);
        assert_eq!(z.distance, 0.8, "never lags behind a wall");
        let z = Zoom::next(Some(z), 4.5, 32.0);
        assert!(z.distance > 0.8 && z.distance < 1.2, "{}", z.distance);
        let z = Zoom::next(Some(z), 4.5, 1500.0);
        assert!(z.distance > 4.4, "{}", z.distance);
    }

    #[test]
    fn every_distance_the_eye_eases_out_through_is_clear_of_walls() {
        let g = |v: Vec3| game::Vec3::new(v.x, v.y, v.z);
        let cam = follow(Body::default(), 0.0);
        for height in [0.9, 1.3, 1.6, 2.5] {
            for gap in [0.2, 0.3, 0.5, 0.8, 1.5] {
                let mut world = backed_against_a_wall(gap);
                world.solids[0].height = height;
                let free = free_distance(&world, &cam);
                let blocked = (1..)
                    .map(|i| i as f32 * 0.02)
                    .take_while(|&d| d < free)
                    .find(|&d| {
                        world
                            .ray_hit(g(cam.pivot()), g(cam.view_at(d, 1.0).eye))
                            .is_some()
                    });
                assert_eq!(blocked, None, "{height} tall, {gap} behind, free to {free}");
            }
        }
    }

    #[test]
    fn an_animal_is_its_own_figure_and_holds_nothing_and_a_crocodile_is_shapes() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::Forest);
        let mut deer = avatar(1, Role::Hider, Status::Active, Vec2::ZERO);
        deer.costume = Costume::Beast(Beast::Deer);
        deer.armed = Some(Weapon::Rifle);
        let bare = scene(&world, &[], None, &Gaits::default());
        let s = scene(&world, &[deer], None, &Gaits::default());
        assert_eq!(s.figures.len(), 1);
        assert_eq!(s.figures[0].character, Character::Deer);
        assert_eq!(s.instances.len(), bare.instances.len(), "no rifle, no gear");

        let mut hunter = avatar(2, Role::Seeker, Status::Active, Vec2::ZERO);
        hunter.costume = Costume::Hunter;
        let s = scene(&world, &[hunter], None, &Gaits::default());
        assert!(s.figures[0].character.has_hands());
        assert!(
            s.instances.iter().any(|i| i.color == BLAZE),
            "a hunter wears blaze orange"
        );

        let mut croc = avatar(3, Role::Seeker, Status::Active, Vec2::new(2.0, 1.0));
        croc.costume = Costume::Crocodile;
        let s = scene(&world, &[croc], None, &Gaits::default());
        assert!(s.figures.is_empty());
        let body: Vec<_> = s.instances[bare.instances.len()..].to_vec();
        assert!(body.len() > 10);
        for i in &body {
            let at = i.model.w_axis.truncate();
            assert!(
                Vec2::new(at.x - 2.0, at.z - 1.0).length() < 1.6 && at.y < 0.5,
                "a part of the crocodile strays to {at}"
            );
        }
    }
}
