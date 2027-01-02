//! A frame of the game as the engine draws it: props and avatars as lit
//! shapes, the seeker's torch and lettered shirt, water toys on racks and in hand, a
//! shooter's aim cone and shots in flight, and each scene's sky and ground.
//!
//! `game::Vec2(x, y)` is world `(x, 0, y)`; both crates put yaw 0 on +Z.

use game::rules::{PEDESTAL_RADIUS, Tuning};
use game::{
    AvatarView, Beast, Body, Busy, Costume, Flask, Food, Hazard, Mode, Phase, PlayerId, Projectile,
    Rack, Role, SceneKind, Status, Vec2, ViewState, Weapon, World, Zone,
};
use glam::{Mat3, Mat4, Quat, Vec3};
use lightrender::figure::{self, Character, Cut, Figure, Joint, Outfit, Paint, Pose};
use lightrender::scene::{aimed, along, placed, rod};
use lightrender::{
    Environment, FollowCamera, Grade, Instance, Material, Placed, PointLight, SceneDraw, Shape,
    Veil, View, Wedge, facing,
};

use crate::gait::{self, Gaits};
use crate::models::{self, bottle, dish};
use crate::scenery;

pub const SEEKER: [f32; 3] = [0.9, 0.16, 0.12];
/// A frozen hider's colour, whoever it is.
pub const ICE: [f32; 3] = [0.15, 0.55, 0.95];
const AIM: [f32; 4] = [1.0, 0.85, 0.2, 0.22];
/// Shots fly at chest height; they are drawn this much higher, where the
/// toy is held as it is aimed.
const SHOT_LIFT: f32 = 0.2;
/// The fading spray behind a shot in flight, at its longest.
const TRAIL: f32 = 1.6;
const TRAIL_COLOR: [f32; 4] = [0.6, 0.85, 1.0, 0.4];
/// Where a shot lands, a splash this wide throws this many drops.
const SPLASH: f32 = 0.3;
const DROPS: usize = 6;
/// A rack is a stone slab this wide, ringed in its weapon's glow.
const RACK: f32 = 1.1;
const RACK_RIM: f32 = 0.05;
const RACK_SLAB: [f32; 3] = [0.44, 0.43, 0.41];
/// Water in flight is a stream this long.
const STREAM: f32 = 0.7;
/// A thrown balloon is drawn this much larger than one in hand, to read
/// in flight.
const THROWN: f32 = 1.6;
/// A player a splash has down is drawn at this share of its colour.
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
/// Its sides and ceiling are filled with this much of the same red.
const EDGE_FILL: f32 = 0.35;
/// The fill hangs this far inside the edge. Until the zone starts to close
/// its edge is the world's own walls, and a fill level with them flickers.
const EDGE_INSET: f32 = 0.05;
/// A dish wider than this across is held this wide, to see its eater past.
const HANDFUL: f32 = 0.26;
/// How far down a dish is eaten by its last bite.
const LEFTOVER: f32 = 0.5;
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

/// Water bursting at `at`: a round splash and a crown of drops.
fn splash(at: Vec3) -> impl Iterator<Item = Instance> {
    let drop = |at, size: f32| {
        Instance::new(Shape::Sphere, at, Vec3::splat(size), 0.0, models::WATER)
            .with_material(Material::Glow)
    };
    let crown = (0..DROPS).map(move |i| {
        let round = i as f32 / DROPS as f32 * std::f32::consts::TAU;
        drop(at + (facing(round) + Vec3::Y * 0.6) * SPLASH * 0.8, 0.07)
    });
    std::iter::once(drop(at, SPLASH)).chain(crown)
}

/// A rack at `at`, turned `turn` about +Y: a stone slab ringed in the
/// toy's glow, and the toy lying flat on it, or a few balloons.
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
        Weapon::Daggers => {
            for (t, [dx, dz]) in [
                (turn, [-0.1, -0.06]),
                (turn + 0.7, [0.1, -0.06]),
                (turn - 0.7, [0.0, 0.1]),
            ] {
                out.extend(placed(
                    flat(t, Vec3::new(dx, 0.02, dz)),
                    models::arm(weapon),
                ));
            }
        }
        _ => {
            let length = match weapon {
                Weapon::Pistol => 0.25,
                _ => 0.4,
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

/// `toy` in `figure`'s right hand, pointing ahead, and as it aims, along
/// the line from there to its outstretched left. A body without hands holds
/// nothing.
fn held(figure: &Figure, toy: Vec<Instance>) -> Vec<Instance> {
    if !figure.character.has_hands() {
        return Vec::new();
    }
    let at = |j: Joint| joint_at(figure, j);
    let (hand, reach) = (at(Joint::RightHand), at(Joint::LeftHand));
    let ahead = facing(figure.yaw);
    let aim = gait::aim(&figure.pose).clamp(0.0, 1.0);
    let dir = ahead.lerp((reach - hand).normalize_or(ahead), aim);
    placed(aimed(hand, dir), toy).collect()
}

/// A player's colour for this round: red when seeking, else fixed by id.
pub fn color(id: PlayerId, role: Role) -> [f32; 3] {
    match role {
        Role::Seeker => SEEKER,
        Role::Hider => PALETTE[id.0 as usize % PALETTE.len()],
    }
}

/// Skin and hair, as they go together.
const LOOKS: [[[f32; 3]; 2]; 7] = [
    [[0.93, 0.7, 0.56], [0.52, 0.34, 0.18]],
    [[0.46, 0.31, 0.21], [0.08, 0.06, 0.05]],
    [[0.86, 0.62, 0.47], [0.86, 0.7, 0.42]],
    [[0.76, 0.56, 0.41], [0.08, 0.06, 0.05]],
    [[0.93, 0.7, 0.56], [0.66, 0.26, 0.12]],
    [[0.33, 0.22, 0.15], [0.12, 0.08, 0.06]],
    [[0.63, 0.44, 0.31], [0.3, 0.19, 0.11]],
];
const BOTTOMS: [[f32; 3]; 4] = [
    [0.2, 0.28, 0.46],
    [0.3, 0.31, 0.34],
    [0.36, 0.5, 0.66],
    [0.25, 0.36, 0.3],
];
const TRAINERS: [f32; 3] = [0.88, 0.88, 0.86];
/// Knee-length shorts or long trousers, under a T-shirt or long sleeves.
const CUTS: [Cut; 3] = [
    Cut {
        sleeve: 0.6,
        leg: 0.95,
        waist: 0.1,
        collar: 0.1,
    },
    Cut {
        sleeve: 0.6,
        leg: 1.9,
        waist: 0.1,
        collar: 0.1,
    },
    Cut {
        sleeve: 1.9,
        leg: 1.9,
        waist: 0.0,
        collar: 0.2,
    },
];

/// How player `id` looks in a top of colour `top`: always fully dressed,
/// the rest of it fixed by id.
fn dressed(id: PlayerId, top: [f32; 3]) -> Paint {
    // Each choice steps at its own pace, so neighbours differ in several.
    let n = id.0 as usize;
    let [skin, hair] = LOOKS[n % LOOKS.len()];
    Paint {
        skin,
        hair,
        top,
        bottom: BOTTOMS[n / 2 % BOTTOMS.len()],
        shoes: TRAINERS,
        cut: CUTS[n % CUTS.len()],
        hairdo: (n / 2 % 2) as u8,
        ..Paint::default()
    }
}

/// `a`'s clothes, its top dimmed while it is out of action.
fn dim(a: &AvatarView) -> Paint {
    dressed(a.id, color(a.id, a.role).map(|c| c * DOWN_SHADE))
}

/// What `id` wears while frozen: the same clothes, each iced its own shade
/// so they still read as clothes.
fn iced(id: PlayerId) -> Paint {
    Paint {
        skin: [0.8, 0.93, 1.0],
        hair: [0.68, 0.84, 0.95],
        bottom: [0.08, 0.2, 0.5],
        shoes: [0.95, 0.98, 1.0],
        ..dressed(id, ICE)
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
    let chest = joint_at(figure, Joint::Chest);
    let hips = joint_at(figure, Joint::Hips);
    match costume {
        Costume::Hunter => {
            let pack = chest - ahead * 0.1 - Vec3::Y * 0.05;
            let roll = pack + Vec3::Y * 0.11;
            // The cap tips and turns with the head.
            let head = figure::joint(figure, Joint::Head).map_or(Mat4::IDENTITY, Mat4::from);
            let cap = [
                Instance::new(
                    Shape::Sphere,
                    Vec3::new(0.0, 0.185, 0.0),
                    Vec3::new(0.25, 0.18, 0.27),
                    0.0,
                    BLAZE,
                ),
                Instance::new(
                    Shape::Cylinder,
                    Vec3::new(0.0, 0.18, 0.12),
                    Vec3::new(0.17, 0.012, 0.16),
                    0.0,
                    BLAZE,
                ),
            ];
            let mut out: Vec<Instance> = placed(
                head,
                cap.map(|i| i.with_material(Material::Fabric)).to_vec(),
            )
            .collect();
            out.push(
                Instance::new(Shape::Box, pack, Vec3::new(0.16, 0.18, 0.08), yaw, CANVAS)
                    .with_material(Material::Fabric),
            );
            out.push(along(
                Shape::Cylinder,
                roll + left * 0.095,
                roll - left * 0.095,
                0.06,
                BLAZE,
                Material::Fabric,
            ));
            out
        }
        Costume::Warrior => {
            let bag = hips - left * 0.135 + ahead * 0.01;
            let mut out = vec![
                Instance::new(Shape::Box, bag, Vec3::new(0.04, 0.12, 0.14), yaw, FIBRE)
                    .with_material(Material::Fabric),
                along(
                    Shape::Box,
                    chest + left * 0.07 + Vec3::Y * 0.06 + ahead * 0.06,
                    bag + Vec3::Y * 0.055,
                    0.018,
                    FIBRE,
                    Material::Fabric,
                ),
            ];
            for (k, c) in WEAVE.iter().enumerate() {
                let y = 0.025 - 0.035 * k as f32;
                out.push(
                    Instance::new(
                        Shape::Box,
                        bag + Vec3::Y * y - left * 0.006,
                        Vec3::new(0.04, 0.015, 0.145),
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

/// "SEEKER" across the chest of `figure`'s shirt, and across its back
/// unless a hunter's pack covers it. An animal wears no shirt.
fn lettered(figure: &Figure, costume: Costume) -> Vec<Instance> {
    let Some(chest) = figure::joint(figure, Joint::Chest) else {
        return Vec::new();
    };
    let sides = [
        (models::CHEST, true),
        (models::BACK, costume != Costume::Hunter),
    ];
    sides
        .into_iter()
        .filter(|&(_, bare)| bare)
        .flat_map(|(side, _)| placed(Mat4::from(chest), models::seeker(side)))
        .collect()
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
        out.push(along(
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
        out.push(along(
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

/// How long a person's leg is, from hip to ankle.
const LEG: f32 = 0.45;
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

/// Each scene's sky, ground, sun, fog, and grade. Sunlight and horizon
/// haze are lightrender's defaults, the same in every scene.
pub fn environment(kind: SceneKind) -> Environment {
    let sun = Vec3::new(0.45, 1.0, 0.3);
    match kind {
        SceneKind::Park => Environment {
            sky: [0.6, 0.78, 0.95],
            ground: [0.31, 0.45, 0.22],
            sun,
            ground_material: Material::Grass,
            fog: [30.0, 95.0],
            // Fresh and green, the shade a touch cool.
            grade: Grade {
                gain: [1.03, 1.0, 0.96],
                saturation: 1.08,
                contrast: 1.05,
                shadows: [0.94, 0.98, 1.06],
                ..Grade::NONE
            },
            ..Environment::default()
        },
        SceneKind::City => Environment {
            sky: [0.72, 0.75, 0.8],
            ground: [0.3, 0.31, 0.34],
            sun: Vec3::new(-0.5, 1.0, 0.25),
            ground_material: Material::Asphalt,
            fog: [25.0, 85.0],
            // Cool and muted concrete, firm contrast.
            grade: Grade {
                gain: [0.97, 1.0, 1.04],
                saturation: 0.85,
                contrast: 1.1,
                shadows: [0.92, 0.95, 1.05],
                ..Grade::NONE
            },
            ..Environment::default()
        },
        SceneKind::Kitchen => Environment {
            // Ambient light mixes sky and ground, so a bright ceiling-cream
            // sky keeps the shaded side of the walls from going brown.
            sky: [0.8, 0.74, 0.66],
            ground: [0.74, 0.74, 0.72],
            // Near overhead, so 40 u walls do not shade the whole floor.
            sun: Vec3::new(0.1, 1.0, 0.15),
            ground_material: Material::Concrete,
            fog: [60.0, 140.0],
            // Warm indoor light, soft contrast.
            grade: Grade {
                gain: [1.05, 1.0, 0.92],
                saturation: 1.0,
                contrast: 0.98,
                shadows: [1.0, 0.96, 0.9],
                ..Grade::NONE
            },
            ..Environment::default()
        },
        SceneKind::LivingRoom => Environment {
            // Ambient light mixes sky and ground; a warm, dimmer ceiling
            // keeps the room lamplit without going muddy.
            sky: [0.62, 0.5, 0.4],
            ground: [0.5, 0.36, 0.26],
            // Near overhead, so 40 u walls do not shade the whole floor.
            sun: Vec3::new(0.15, 1.0, 0.2),
            sun_color: [1.0, 0.84, 0.62],
            haze: [0.9, 0.7, 0.5, 0.08],
            ground_material: Material::Wood,
            fog: [150.0, 320.0],
            grade: Grade {
                gain: [1.08, 0.98, 0.86],
                saturation: 1.08,
                contrast: 1.05,
                shadows: [0.9, 0.9, 1.04],
                ..Grade::NONE
            },
            // Built 10 u to the metre, so bricks, grain, and weave are
            // drawn the size they would be in a real room.
            metres_per_unit: 0.1,
        },
        SceneKind::Sydney => Environment {
            // The harbour late in the day. The ground is the harbour: the
            // city's own ground lies over it.
            sky: [0.22, 0.4, 0.62],
            ground: [0.11, 0.6, 0.65],
            ground_material: Material::Water,
            sun: Vec3::new(0.68, 0.87, -0.32),
            sun_color: [1.0, 0.79, 0.62],
            haze: [0.94, 0.72, 0.59, 0.21],
            fog: [105.0, 365.0],
            metres_per_unit: 1.0 / game::SYDNEY_SCALE,
            grade: Grade {
                saturation: 1.08,
                contrast: 1.04,
                ..Grade::NONE
            },
        },
        SceneKind::Carnival => Environment {
            // A warm, late afternoon.
            sky: [0.7, 0.8, 0.94],
            ground: [0.34, 0.47, 0.22],
            sun: Vec3::new(-0.6, 0.75, 0.4),
            ground_material: Material::Grass,
            fog: [35.0, 110.0],
            // Golden light, rich colour, violet shade.
            grade: Grade {
                gain: [1.08, 1.0, 0.88],
                saturation: 1.05,
                contrast: 1.06,
                shadows: [0.94, 0.9, 1.06],
                ..Grade::NONE
            },
            ..Environment::default()
        },
        SceneKind::Forest => Environment {
            // Cool mountain air, clear enough to see the peaks.
            sky: [0.58, 0.7, 0.84],
            ground: [0.22, 0.3, 0.16],
            sun: Vec3::new(0.55, 0.85, -0.3),
            ground_material: Material::Grass,
            fog: [30.0, 150.0],
            // Crisp alpine air, blue in the shade.
            grade: Grade {
                gain: [0.97, 1.0, 1.03],
                saturation: 1.0,
                contrast: 1.08,
                shadows: [0.9, 0.97, 1.06],
                ..Grade::NONE
            },
            ..Environment::default()
        },
        SceneKind::River => Environment {
            // Humid jungle haze under a high sun.
            sky: [0.68, 0.78, 0.82],
            ground: [0.26, 0.36, 0.16],
            sun: Vec3::new(0.3, 1.0, 0.45),
            ground_material: Material::Grass,
            fog: [28.0, 105.0],
            // Humid: soft contrast, green-tinged shade.
            grade: Grade {
                gain: [1.02, 1.02, 0.95],
                saturation: 1.05,
                contrast: 0.95,
                shadows: [0.95, 1.02, 0.97],
                ..Grade::NONE
            },
            ..Environment::default()
        },
        SceneKind::Arena => Environment {
            // Floodlit dusk over dark slate.
            sky: [0.5, 0.52, 0.64],
            ground: [0.36, 0.36, 0.38],
            sun: Vec3::new(-0.35, 0.9, -0.5),
            ground_material: Material::Concrete,
            fog: [40.0, 120.0],
            // Hard floodlit dusk, cold shade.
            grade: Grade {
                gain: [1.0, 0.98, 1.03],
                saturation: 0.92,
                contrast: 1.15,
                shadows: [0.88, 0.9, 1.08],
                ..Grade::NONE
            },
            ..Environment::default()
        },
        SceneKind::Royale => Environment {
            // A bright island morning with a sea breeze clearing the haze.
            sky: [0.62, 0.8, 0.96],
            ground: [0.36, 0.5, 0.24],
            sun: Vec3::new(0.5, 0.9, 0.2),
            ground_material: Material::Grass,
            fog: [38.0, 120.0],
            // Clear morning, bright and vivid.
            grade: Grade {
                gain: [1.02, 1.0, 0.98],
                saturation: 1.1,
                contrast: 1.04,
                shadows: [0.95, 0.99, 1.05],
                ..Grade::NONE
            },
            ..Environment::default()
        },
        SceneKind::Warfront => Environment {
            // Overcast, smoky, over churned ground.
            sky: [0.62, 0.64, 0.66],
            ground: [0.36, 0.38, 0.24],
            sun: Vec3::new(-0.4, 0.8, 0.35),
            ground_material: Material::Grass,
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
            ..Environment::default()
        },
        SceneKind::Cornucopia => Environment {
            sky: [0.56, 0.74, 0.94],
            ground: [0.3, 0.44, 0.2],
            sun: Vec3::new(0.25, 1.0, -0.35),
            ground_material: Material::Grass,
            fog: [42.0, 130.0],
            // Summer gold over the meadow.
            grade: Grade {
                gain: [1.03, 1.0, 0.95],
                saturation: 1.1,
                contrast: 1.05,
                shadows: [0.94, 0.97, 1.05],
                ..Grade::NONE
            },
            ..Environment::default()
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
        game::Material::Bark => Material::Bark,
        game::Material::Glow => Material::Glow,
        // `scenery` lays `art::WATERFRONT` over it.
        game::Material::Waterfront => Material::Plaster,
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
    pub veils: Vec<Veil>,
    /// Food in someone's hand, so no longer on the ground.
    pub carried: Vec<Food>,
    pub lights: Vec<PointLight>,
    pub env: Environment,
    /// The clock water ripples by, in seconds.
    pub seconds: f32,
}

impl Scene {
    /// Adds ripe `food`, full `flasks`, stocked `racks`, and the edge of
    /// `zone`: its sides and ceiling filled with translucent red, framed by
    /// red strips on the ground and round the ceiling.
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
        for f in food.iter().filter(|f| !self.carried.contains(f)) {
            self.instances
                .extend(served(f, Vec3::new(f.at.x, f.at.y, f.at.z), 1.0));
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
        let inside = |d: f32| (d - EDGE_INSET).max(0.0);
        let (wx, wz, top) = (inside(hx), inside(hz), inside(z.ceiling));
        let corner = |x: f32, y: f32, z: f32| Vec3::new(cx + x * wx, y, cz + z * wz);
        let around = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        let side = |i: usize| {
            let ([ax, az], [bx, bz]) = (around[i], around[(i + 1) % 4]);
            [
                corner(ax, 0.0, az),
                corner(bx, 0.0, bz),
                corner(bx, top, bz),
                corner(ax, top, az),
            ]
        };
        let lid = around.map(|[x, z]| corner(x, top, z));
        let [r, g, b] = DANGER;
        for [p, q, s, t] in (0..4).map(side).chain([lid]) {
            self.veils
                .extend([[p, q, s], [p, s, t]].map(|corners| Veil {
                    corners,
                    color: [r, g, b, EDGE_FILL],
                }));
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
                        game::Footprint::Aabb(_) | game::Footprint::Segment { .. } => {
                            let a = w.bounds().grow(rise);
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

    /// Fits the scene to `mode`. In a war every hider wears its side's blue
    /// against the seekers' red.
    pub fn with_mode(mut self, mode: Mode) -> Scene {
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
            let tip = Vec3::new(a.at.x, a.at.y + SHOT_LIFT, a.at.z);
            if a.landed {
                self.instances.extend(splash(tip));
                continue;
            }
            let dir = facing(a.yaw);
            let flown = Vec2::new(a.at.x - a.from.x, a.at.z - a.from.z).length();
            let length = match a.weapon {
                Weapon::Daggers => {
                    let reach = 0.125 * THROWN;
                    let place =
                        aimed(tip - dir * reach, dir) * Mat4::from_scale(Vec3::splat(THROWN));
                    self.instances.extend(placed(place, models::arm(a.weapon)));
                    reach + 0.045 * THROWN
                }
                Weapon::Bow | Weapon::Pistol | Weapon::Rifle | Weapon::MachineGun => {
                    let streak = STREAM.min(flown.max(0.05));
                    self.instances.push(rod(
                        tip - dir * streak,
                        tip,
                        [0.05; 2],
                        models::WATER,
                        Material::Glow,
                    ));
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
            veils: &self.veils,
            lights: &self.lights,
            env: self.env,
            seconds: self.seconds,
        }
    }
}

/// `food` standing at `at`, `size` times as big as it grows. Each
/// spot's is turned its own way, fixed by where it lies.
fn served(food: &Food, at: Vec3, size: f32) -> impl Iterator<Item = Instance> {
    let yaw = (food.at.x * 12.9898 + food.at.z * 78.233).sin() * std::f32::consts::PI;
    let turn = Quat::from_rotation_y(yaw);
    placed(
        Mat4::from_scale_rotation_translation(Vec3::splat(size), turn, at),
        dish(food.dish),
    )
}

/// How far across `food` is on the ground.
fn across(food: &Food) -> f32 {
    let reach = |i: &Instance| {
        let half = i.model.transform_vector3(Vec3::splat(0.5)).abs();
        let at = i.model.w_axis.truncate().abs() + half;
        at.x.max(at.z)
    };
    2.0 * dish(food.dish).iter().map(reach).fold(0.0, f32::max)
}

/// What `a` is eating as `figure`, once `gaits` has it in hand: the food,
/// where it is on its way from the ground to the mouth, and how much is left.
fn morsel(
    world: &World,
    a: &AvatarView,
    figure: &Figure,
    gaits: &Gaits,
) -> Option<(Food, Vec3, f32)> {
    let Some(Busy::Eating { spot }) = a.busy else {
        return None;
    };
    let food = *world.food.get(usize::from(spot))?;
    let (seconds, lift) = gaits.meal(a.id)?;
    let hand = figure::joint(figure, Joint::LeftHand)?;
    let ground = Vec3::new(food.at.x, food.at.y, food.at.z);
    let meal = food.dish.eat_ticks() as f32 * game::rules::DT;
    let held = (HANDFUL / across(&food)).min(1.0);
    let size = 1.0 + (held - 1.0) * lift;
    let eaten = (seconds / meal).clamp(0.0, 1.0);
    Some((
        food,
        ground.lerp(hand.translation.into(), lift),
        size * (1.0 - (1.0 - LEFTOVER) * eaten),
    ))
}

/// Every avatar in `view`: yours, predicted, then everyone else.
pub fn avatars(view: &ViewState<'_>) -> Vec<AvatarView> {
    view.me.iter().chain(&view.others).copied().collect()
}

/// `world` with `avatars` standing in it, each mid-stride as `gaits` has
/// it. The downed and dead lie where they fell, and the caught sit where
/// they were caught; those out that `gaits` does not follow are not drawn,
/// and neither is `hidden`'s figure. Frozen hiders stand in ice. A seeker's
/// shirt says so, and one on the hunt with nothing else in hand carries a
/// torch.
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
    if world.kind == SceneKind::Sydney {
        // Over the harbour, and under every ring and pool on the ground.
        models.push(Placed::new(
            art::Model::Sydney,
            Vec3::Y * 0.012,
            0.0,
            Vec3::splat(game::SYDNEY_SCALE),
        ));
    } else {
        scenery::river(world.kind, &world.water, &mut instances);
    }
    let mut wedges = Vec::new();
    for d in &world.pads {
        let at = Vec3::new(d.center.x, d.y, d.center.y);
        scenery::pad(at, d.radius, PAD, &mut instances);
        wedges.extend(pad_rings(at, d.radius, gaits.at_ms()));
    }
    let mut figures = Vec::new();
    let mut carried = Vec::new();
    for a in avatars {
        let pose = gaits.pose(a.id);
        if a.status.is_out() && !gaits.follows(a.id) {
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
            instances.extend(placed(roll, crocodile(at, a.body.yaw, pose)));
        } else if hidden != Some(a.id) {
            let figure = Figure {
                character: character(a.id, a.costume),
                feet: feet - Vec3::Y * gaits.seat(a.id) * LEG,
                yaw: a.body.yaw,
                paint: match a.status {
                    Status::Frozen => iced(a.id),
                    Status::Down { .. } => dim(a),
                    Status::Caught if pose.fallen == 0.0 => dim(a),
                    _ => dressed(a.id, color(a.id, a.role)),
                },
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
                instances.extend(placed(drop, held(&upright, models::arm(weapon))));
            } else if a.role == Role::Seeker && a.status == Status::Active {
                instances.extend(held(&upright, models::torch()));
            }
            if a.body.glide {
                let hand = joint_at(&figure, Joint::RightHand);
                instances.extend(umbrella(hand, color(a.id, a.role)));
            }
            if a.role == Role::Seeker {
                instances.extend(placed(fall, lettered(&upright, a.costume)));
            }
            instances.extend(placed(fall, gear(&upright, a.costume)));
            if let Some((food, at, size)) = morsel(world, a, &figure, gaits)
                && !carried.contains(&food)
            {
                instances.extend(served(&food, at, size));
                carried.push(food);
            }
            figures.push(figure);
        }
    }
    Scene {
        instances,
        models,
        figures,
        wedges,
        veils: Vec::new(),
        carried,
        lights: scenery::lights(world),
        env: environment(world.kind),
        // Wrapped, so f32 keeps sub-frame precision in a long session.
        seconds: (gaits.at_ms() / 1000.0 % 3600.0) as f32,
    }
}

/// The open umbrella a player drifts down under, its handle in `hand`.
fn umbrella(hand: Vec3, color: [f32; 3]) -> Vec<Instance> {
    let part =
        |shape, up: f32, size, color| Instance::new(shape, hand + Vec3::Y * up, size, 0.0, color);
    let pale = color.map(|c| c + (1.0 - c) * 0.6);
    vec![
        part(Shape::Cylinder, 0.4, Vec3::new(0.03, 0.95, 0.03), WOODEN),
        part(Shape::Cone, 0.88, Vec3::new(1.5, 0.4, 1.5), color),
        part(Shape::Cone, 0.99, Vec3::new(0.75, 0.2, 0.75), pale),
        part(Shape::Sphere, 1.1, Vec3::splat(0.07), WOODEN),
    ]
}

const WOODEN: [f32; 3] = [0.45, 0.3, 0.18];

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
            busy: None,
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
            yaw: 0.0,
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
    fn the_seeker_is_red_with_nothing_drawn_on_the_ground_ahead() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::City);
        let seeker = avatar(1, Role::Seeker, Status::Active, Vec2::new(2.0, -1.0));
        let hider = avatar(2, Role::Hider, Status::Active, Vec2::new(5.0, 5.0));
        let s = scene(&world, &[seeker, hider], None, &Gaits::default());

        assert_eq!(s.figures.len(), 2);
        assert_eq!(s.figures[0].paint.top, SEEKER);
        assert_eq!(s.figures[0].feet, Vec3::new(2.0, 0.0, -1.0));
        assert_eq!(s.figures[0].yaw, 0.5);
        assert_ne!(s.figures[1].paint.top, SEEKER);
        assert_ne!(
            s.figures[0].character, s.figures[1].character,
            "neighbouring ids wear different bodies"
        );

        assert!(s.wedges.is_empty());
    }

    #[test]
    fn the_caught_sit_on_the_ground_dimmed_and_caught_animals_are_not_drawn() {
        art::installed();
        let world = World::open(SceneKind::City);
        let caught = avatar(3, Role::Hider, Status::Caught, Vec2::new(-5.0, 0.0));
        let mut deer = avatar(4, Role::Hider, Status::Caught, Vec2::ZERO);
        deer.costume = Costume::Beast(Beast::Deer);
        let mut gaits = Gaits::default();
        gaits.update(&[caught, deer], Mode::Classic, 0.0);
        let s = scene(&world, &[caught, deer], None, &gaits);
        assert_eq!(s.figures.len(), 1, "the kid, not the deer");
        let f = &s.figures[0];
        let up = color(caught.id, Role::Hider);
        assert_eq!(f.paint.top, up.map(|c| c * DOWN_SHADE));
        let hips = joint_at(f, Joint::Hips).y;
        assert!((0.03..0.15).contains(&hips), "hips at {hips}");
        for foot in [Joint::LeftFoot, Joint::RightFoot] {
            let y = joint_at(f, foot).y;
            assert!((0.0..0.12).contains(&y), "{foot:?} at {y}");
        }
    }

    #[test]
    fn food_being_eaten_leaves_the_ground_for_the_hand() {
        art::installed();
        let mut world = World::open(SceneKind::Park);
        let food = |x| Food {
            at: game::Vec3::new(x, 0.0, 0.3),
            dish: Dish::Cookie,
        };
        world.food = vec![food(0.0), food(9.0)];
        let start = avatar(1, Role::Hider, Status::Active, Vec2::ZERO);
        let drawn = |busy: Option<Busy>| {
            let a = AvatarView { busy, ..start };
            let mut gaits = Gaits::default();
            gaits.update(&[start], Mode::Classic, 0.0);
            for f in 1..=60 {
                gaits.update(&[a], Mode::Classic, f64::from(f) * 1000.0 / 60.0);
            }
            scene(&world, &[a], None, &gaits).with_supplies(None, &world.food, &[], &[])
        };
        let parts = dish(Dish::Cookie).len();
        let near = |s: &Scene| -> Vec<f32> {
            let here = s.instances.iter().map(centre).filter(|c| c.x < 5.0);
            here.map(|c| c.y).collect()
        };
        let left = near(&drawn(None));
        assert_eq!(left.len(), parts);
        assert!(left.iter().all(|&y| y < 0.2), "on the ground: {left:?}");
        let held = near(&drawn(Some(Busy::Eating { spot: 0 })));
        assert_eq!(held.len(), parts, "in one place, not two");
        assert!(held.iter().all(|&y| y > 0.25), "in hand: {held:?}");
        let nowhere = near(&drawn(Some(Busy::Eating { spot: 200 })));
        assert_eq!(nowhere, left, "a spot that does not exist");
    }

    #[test]
    fn the_zone_is_filled_on_every_side_and_across_the_top() {
        let world = World::open(SceneKind::Park);
        let zone = Zone {
            center: game::Vec2::new(10.0, -4.0),
            half: game::Vec2::new(30.0, 6.0),
            ceiling: 5.0,
        };
        let base = scene(&world, &[], None, &Gaits::default());
        let s = base.clone().with_supplies(Some(zone), &[], &[], &[]);
        let area = |on: &dyn Fn(Vec3) -> bool| -> f32 {
            let face = s.veils.iter().filter(|v| v.corners.iter().all(|&c| on(c)));
            face.map(|v| {
                let [a, b, c] = v.corners;
                (b - a).cross(c - a).length() / 2.0
            })
            .sum()
        };
        let near = |a: f32, b: f32| (a - b).abs() < 0.1;
        for (name, got, want) in [
            ("west", area(&|c| near(c.x, -20.0)), 60.0),
            ("east", area(&|c| near(c.x, 40.0)), 60.0),
            ("south", area(&|c| near(c.z, -10.0)), 300.0),
            ("north", area(&|c| near(c.z, 2.0)), 300.0),
            ("top", area(&|c| near(c.y, 5.0)), 720.0),
            ("ground", area(&|c| near(c.y, 0.0)), 0.0),
        ] {
            assert!((got - want).abs() <= 0.03 * want, "{name}: {got} of {want}");
        }
        assert!(s.veils.iter().all(|v| (0.2..0.6).contains(&v.color[3])));
        let lobby = base.with_supplies(Some(Zone::EVERYWHERE), &[], &[], &[]);
        assert!(lobby.veils.is_empty(), "nowhere is dangerous");
    }

    #[test]
    fn the_zone_fill_hangs_clear_of_the_worlds_own_walls() {
        for kind in SceneKind::ALL {
            let world = World::open(kind);
            let zone = game::rules::zone(&world, 0.0);
            let s = scene(&world, &[], None, &Gaits::default());
            let s = s.with_supplies(Some(zone), &[], &[], &[]);
            assert!(!s.veils.is_empty());
            for c in s.veils.iter().flat_map(|v| v.corners) {
                let gap = (world.bounds.max.x - c.x)
                    .min(c.x - world.bounds.min.x)
                    .min(world.bounds.max.y - c.z)
                    .min(c.z - world.bounds.min.y)
                    .min(world.ceiling - c.y);
                assert!(gap > 0.02, "{kind:?}: {c} is {gap} from a wall");
            }
        }
    }

    #[test]
    fn frozen_hiders_stand_in_ice_and_turning_seekers_carry_no_torch_yet() {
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
        assert!(!s.instances.iter().any(is_lens));
    }

    fn is_lens(i: &Instance) -> bool {
        i.color == models::LENS && i.material == Material::Glow
    }

    #[test]
    fn a_seeker_on_the_hunt_carries_a_torch_in_an_empty_hand() {
        art::installed();
        let world = World::open(SceneKind::Park);
        let lenses = |role, armed, costume| {
            let a = AvatarView {
                armed,
                costume,
                ..avatar(1, role, Status::Active, Vec2::ZERO)
            };
            let s = scene(&world, &[a], None, &Gaits::default());
            let lit = s.instances.iter().filter(|i| is_lens(i));
            lit.map(centre).collect::<Vec<_>>()
        };
        let person = Costume::Person;
        let torch = lenses(Role::Seeker, None, person);
        assert_eq!(torch.len(), 1);
        assert!(torch[0].dot(facing(0.5)) > 0.0, "ahead: {torch:?}");
        assert!((0.2..0.8).contains(&torch[0].y), "in hand: {torch:?}");
        assert!(lenses(Role::Seeker, Some(Weapon::Pistol), person).is_empty());
        assert!(lenses(Role::Hider, None, person).is_empty());
        let wolf = Costume::Beast(Beast::Wolf);
        assert!(lenses(Role::Seeker, None, wolf).is_empty());
    }

    #[test]
    fn a_seekers_shirt_is_lettered_front_and_back_and_no_one_elses_is() {
        art::installed();
        let world = World::open(SceneKind::Park);
        // How far ahead of the body's middle each stroke lies.
        let strokes = |role, costume| -> Vec<f32> {
            let a = AvatarView {
                costume,
                ..avatar(1, role, Status::Active, Vec2::ZERO)
            };
            let s = scene(&world, &[a], None, &Gaits::default());
            let ink = s.instances.iter().filter(|i| i.color == models::INK);
            ink.map(|i| centre(i).dot(facing(0.5))).collect()
        };
        let person = strokes(Role::Seeker, Costume::Person);
        let front = person.iter().filter(|&&d| d > 0.0).count();
        assert!(front > 0);
        assert_eq!(person.len(), 2 * front, "the same word on the back");
        let hunter = strokes(Role::Seeker, Costume::Hunter);
        assert_eq!(hunter.len(), front, "a pack covers the back");
        assert!(hunter.iter().all(|&d| d > 0.0));
        assert!(strokes(Role::Hider, Costume::Person).is_empty());
        assert!(strokes(Role::Seeker, Costume::Beast(Beast::Wolf)).is_empty());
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
        let base = scene(&world, &[seeker], None, &Gaits::default());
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
        for weapon in [
            Weapon::Bow,
            Weapon::Pistol,
            Weapon::Rifle,
            Weapon::MachineGun,
        ] {
            let stream = parts(weapon);
            assert_eq!(stream.len(), 1, "{weapon:?}: one stream");
            assert_eq!(stream[0].color, models::WATER, "{weapon:?}");
            let c = centre(&stream[0]);
            assert!((c.z - (6.0 - STREAM / 2.0)).abs() < 1e-4, "behind its tip");
        }
        let balloon = parts(Weapon::Daggers);
        assert_eq!(balloon.len(), models::arm(Weapon::Daggers).len());
        for i in &balloon {
            let c = centre(i);
            assert!((c.x - 2.0).abs() < 1e-4 && c.z <= 6.0 + 1e-4, "{c:?}");
        }
    }

    #[test]
    fn a_stream_trails_what_it_has_flown_and_lands_in_a_splash() {
        let world = World::open(SceneKind::Park);
        let base = scene(&world, &[], None, &Gaits::default());
        let s = base.clone().with_flights(&[flight(0.0, 6.0, false)]);
        for i in &s.instances[base.instances.len()..] {
            let c = centre(i);
            assert!((c.x - 2.0).abs() < 1e-4, "{c:?} along its yaw");
            assert!((c.y - EYE_Y - SHOT_LIFT).abs() < 1e-4, "{c:?} level");
        }
        let trail = s.wedges.last().copied().expect("a trail");
        assert_eq!(trail.radius, TRAIL);
        assert!((trail.center.z + TRAIL - (6.0 - STREAM)).abs() < 1e-4);

        let young = base.clone().with_flights(&[flight(0.0, 1.0, false)]);
        let trail = young.wedges.last().copied().expect("a short trail");
        assert!(
            (trail.radius - (1.0 - STREAM)).abs() < 1e-5,
            "only what it flew"
        );

        let landed = base.clone().with_flights(&[flight(0.0, 6.0, true)]);
        let splash = &landed.instances[base.instances.len()..];
        assert_eq!(splash.len(), 1 + DROPS, "a splash, no stream");
        assert!(splash.iter().all(|i| i.shape == Shape::Sphere));
        assert_eq!(landed.wedges.len(), base.wedges.len(), "and no trail");
    }

    #[test]
    fn a_player_holds_its_water_gun_in_the_right_hand_pointing_ahead() {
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
            .expect("a glowing band");
        let ahead = (centre(sight) - hand).dot(facing(gunner.body.yaw));
        assert!(ahead > 0.0, "pointing ahead: {ahead}");
        for i in parts {
            assert!(centre(i).distance(hand) < 0.8, "{:?} in hand", centre(i));
        }
    }

    #[test]
    fn a_pump_squirter_is_aimed_from_the_plunger_hand_past_the_other() {
        art::installed();
        art::installed();
        let world = World::open(SceneKind::Park);
        let mut player = avatar(1, Role::Hider, Status::Active, Vec2::new(3.0, 1.0));
        let bare = scene(&world, &[player], None, &Gaits::default());
        player.armed = Some(Weapon::Bow);
        let aiming: Gaits = [(
            player.id,
            Pose {
                hands: gait::drawing(1.0),
                ..Pose::default()
            },
        )]
        .into_iter()
        .collect();
        let s = scene(&world, &[player], None, &aiming);
        let hand = |j| Vec3::from(figure::joint(&s.figures[0], j).unwrap().translation);
        let (plunger, tube) = (hand(Joint::RightHand), hand(Joint::LeftHand));
        let along = (tube - plunger).normalize();
        for i in &s.instances[bare.instances.len()..] {
            let from = centre(i) - plunger;
            assert!(
                from.cross(along).length() < 0.01 && from.dot(along) > -0.01,
                "{from:?} on the line between the hands"
            );
        }
    }

    #[test]
    fn every_person_is_dressed_and_a_frozen_one_is_icy_all_over() {
        art::installed();
        let world = World::open(SceneKind::Park);
        for id in 0..40 {
            let look = |status| {
                let a = avatar(id, Role::Hider, status, Vec2::ZERO);
                scene(&world, &[a], None, &Gaits::default()).figures[0].paint
            };
            let p = look(Status::Active);
            assert_eq!(p.top, color(PlayerId(id), Role::Hider));
            for cloth in [p.top, p.bottom, p.shoes] {
                assert_ne!(cloth, p.skin, "player {id} is dressed");
            }
            // Skin is far redder than it is blue, in any light.
            let warmth = |c: [f32; 3]| c[0] / c[2];
            assert!(
                warmth(p.skin) > 1.5 && warmth(p.bottom) < 1.0,
                "player {id}: trousers {:?} could be taken for skin {:?}",
                p.bottom,
                p.skin
            );
            let ice = look(Status::Frozen);
            for c in [ice.skin, ice.hair, ice.top, ice.bottom, ice.shoes] {
                assert!(c[2] > c[0], "player {id}: {c:?} is icy");
            }
            let apart = |a: [f32; 3], b: [f32; 3]| Vec3::from(a).distance(Vec3::from(b));
            assert!(
                apart(ice.top, ice.skin) > 0.4
                    && apart(ice.bottom, ice.skin) > 0.4
                    && apart(ice.top, ice.bottom) > 0.4,
                "player {id}: clothes stand out from skin when frozen"
            );
            assert_eq!(ice.cut, p.cut, "player {id} keeps the same clothes on");
        }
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
        assert!(!s.instances.iter().any(is_lens), "it drops its torch");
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

    /// How much of the screen's height the first figure's head fills, as a
    /// ball 0.26 across just under the top of the figure, if one is drawn.
    fn head_size(view: &View, scene: &Scene) -> Option<f32> {
        let figure = scene.figures.first()?;
        let radius = 0.13;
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
