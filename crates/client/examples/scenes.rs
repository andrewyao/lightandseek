//! Renders park, city, and kitchen with a few avatars and every weapon rack
//! to PNGs, from above and through the seeker's follow camera with a
//! rifle's aim cone, every dish, potion, and weapon rack close up beside an
//! avatar for scale, and a shooter with each weapon, aiming, with a shot of
//! each kind in flight.
//!
//! cargo run -p client --example scenes -- [out-dir] [scene]
//!
//! A scene, such as `sydney`, renders only that one's own pictures.

use std::path::PathBuf;

use client::draw;
use client::gait::{self, Gaits};
use game::geom::yaw_toward;
use game::rules::Tuning;
use game::{
    AvatarView, Body, Control, Dish, Flask, Food, PlayerId, Potion, Projectile, Rack, Role,
    SceneKind, Status, Weapon, World,
};
use glam::Vec3;
use lightrender::figure::Pose;
use lightrender::{Offscreen, OrbitCamera, write_png};

const SIZE: [u32; 2] = [960, 600];
const SEED: u64 = 11;
/// Stride phase and speed in metres per second for each placed avatar in
/// turn: the seeker mid-run, then hiders running, walking, and standing.
const POSES: [(f32, f32); 4] = [(0.25, 4.0), (0.75, 4.0), (0.15, 1.4), (0.0, 0.0)];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("target"), PathBuf::from);
    let mut off = Offscreen::new(art::installed(), SIZE)?;
    let only = std::env::args().nth(2).map(|s| s.to_lowercase());
    let wanted = |kind: &SceneKind| {
        only.as_ref()
            .is_none_or(|o| format!("{kind:?}").to_lowercase() == *o)
    };
    for kind in SceneKind::ALL.into_iter().filter(wanted) {
        let world = World::generate(kind, SEED);
        let avatars = place(&world);
        let gaits: Gaits = avatars
            .iter()
            .zip(POSES)
            .map(|(a, (phase, speed))| {
                (
                    a.id,
                    Pose {
                        phase,
                        speed,
                        ..Pose::default()
                    },
                )
            })
            .collect();
        let zone = game::rules::zone(&world, 0.7);
        let scene = draw::scene(&world, &avatars, None, &gaits)
            .with_supplies(Some(zone), &world.food, &world.flasks, &world.racks)
            .with_aim(avatars[0].body, Weapon::Rifle, Tuning::default());

        // A world bigger than the square is seen from farther off.
        let span = world.bounds.max - world.bounds.min;
        let reach = (span.x.max(span.y) / 40.0).max(1.0);
        let middle = world.bounds.center();
        let mut top = OrbitCamera::new(Vec3::new(middle.x, 0.0, middle.y));
        top.pitch = 1.4;
        top.distance = 62.0 * reach;
        let seeker = avatars[0].body;
        let mut wide = OrbitCamera::new(Vec3::new(0.0, 2.0, 0.0));
        wide.yaw = 0.7;
        wide.pitch = 0.32;
        wide.distance = 46.0 * reach.sqrt();
        // Seen from that far off, the fog starts where the ground does.
        let mut aloft = scene.clone();
        aloft.env.fog = aloft.env.fog.map(|f| f + top.distance);
        for (name, view, scene) in [
            ("top", top.view(off.aspect()), &aloft),
            ("wide", wide.view(off.aspect()), &scene),
            (
                "follow",
                draw::clipped(&world, draw::follow(seeker, seeker.yaw), off.aspect()),
                &scene,
            ),
        ] {
            let path = dir.join(format!("scene-{kind:?}-{name}.png").to_lowercase());
            write_png(&path, SIZE, &off.render(&view, &scene.draw()))?;
            println!("wrote {}", path.display());
        }
        // A bridge, from up the bank.
        let deck = world
            .solids
            .iter()
            .find(|s| kind == SceneKind::River && s.height == 0.2)
            .map(|s| s.shape.bounds().center());
        if let Some(c) = deck {
            let mut cam = OrbitCamera::new(Vec3::new(c.x, 0.5, c.y));
            (cam.yaw, cam.pitch, cam.distance) = (0.9, 0.4, 16.0);
            let path = dir.join("scene-river-bridge.png");
            let png = off.render(&cam.view(off.aspect()), &scene.draw());
            write_png(&path, SIZE, &png)?;
            println!("wrote {}", path.display());
        }
        if kind == SceneKind::Sydney {
            // Across the harbour to the Opera House and the quay, then the
            // bridge from over the quay.
            for (name, at, yaw, pitch, distance) in [
                ("harbour", Vec3::new(18.0, 6.0, -36.0), 2.7, 0.24, 62.0),
                ("bridge", Vec3::new(-10.0, 8.0, -60.0), 0.35, 0.2, 60.0),
            ] {
                let mut cam = OrbitCamera::new(at);
                (cam.yaw, cam.pitch, cam.distance) = (yaw, pitch, distance);
                let path = dir.join(format!("scene-sydney-{name}.png"));
                write_png(
                    &path,
                    SIZE,
                    &off.render(&cam.view(off.aspect()), &scene.draw()),
                )?;
                println!("wrote {}", path.display());
            }
        }
    }
    if only.is_some() {
        return Ok(());
    }
    for kind in SceneKind::ALL {
        let path = dir.join(format!("scene-scenery-{kind:?}.png").to_lowercase());
        write_png(&path, SIZE, &scenery(&mut off, kind))?;
        println!("wrote {}", path.display());
    }
    for (name, target, distance) in [
        ("dishes", Vec3::new(0.0, 0.2, 0.0), 8.5),
        ("dishes-left", Vec3::new(-2.4, 0.1, 0.3), 3.2),
        ("dishes-right", Vec3::new(1.9, 0.1, 0.3), 3.2),
        ("racks", Vec3::new(0.0, 0.0, 2.6), 4.0),
    ] {
        let path = dir.join(format!("scene-{name}.png"));
        write_png(&path, SIZE, &dishes(&mut off, target, distance))?;
        println!("wrote {}", path.display());
    }
    for (name, yaw) in [("side", 1.9), ("front", 0.6)] {
        let path = dir.join(format!("scene-archers-{name}.png"));
        write_png(&path, SIZE, &archers(&mut off, yaw))?;
        println!("wrote {}", path.display());
    }
    for (name, yaw, at, distance, fallen) in [
        ("side", 2.2, 0.0, 8.0, 0.0),
        ("back", 3.6, 0.0, 8.0, 0.0),
        ("people", 2.6, -2.6, 3.2, 0.0),
        ("crocodile", 2.4, 4.55, 2.6, 0.0),
        ("toppling", 2.2, 0.0, 8.0, 0.4),
        ("fallen", 2.2, 0.0, 8.0, 1.0),
        ("fallen-people", 2.6, -2.6, 3.6, 1.0),
    ] {
        let path = dir.join(format!("scene-costumes-{name}.png"));
        write_png(&path, SIZE, &costumes(&mut off, yaw, at, distance, fallen))?;
        println!("wrote {}", path.display());
    }
    Ok(())
}

/// Every costume in a row facing +Z: a person, a hunter with a rifle, a
/// river warrior with a bow, the four animals, and a crocodile. Walking,
/// or dead and `fallen` that far to the ground.
fn costumes(off: &mut Offscreen, yaw: f32, at: f32, distance: f32, fallen: f32) -> Vec<u8> {
    use game::{Beast, Costume};
    let world = World::open(SceneKind::Forest);
    let row = [
        (Costume::Person, None),
        (Costume::Hunter, Some(Weapon::Rifle)),
        (Costume::Warrior, Some(Weapon::Bow)),
        (Costume::Beast(Beast::Deer), None),
        (Costume::Beast(Beast::Stag), None),
        (Costume::Beast(Beast::Fox), None),
        (Costume::Beast(Beast::Wolf), None),
        (Costume::Crocodile, None),
    ];
    let x = |i: usize| (i as f32 - 3.5) * 1.3;
    let avatars: Vec<AvatarView> = row
        .iter()
        .enumerate()
        .map(|(i, &(costume, armed))| AvatarView {
            id: PlayerId(i as u32 + 1),
            body: Body {
                pos: game::Vec2::new(x(i), 0.0),
                ..Body::default()
            },
            role: if i == 1 { Role::Seeker } else { Role::Hider },
            status: if fallen > 0.0 {
                Status::Died(game::Cause::Zone)
            } else {
                Status::Active
            },
            control: Control::Human,
            armed,
            costume,
            district: None,
            busy: None,
        })
        .collect();
    let gaits: Gaits = avatars
        .iter()
        .map(|a| {
            (
                a.id,
                if fallen > 0.0 {
                    Pose {
                        fallen,
                        ..Pose::default()
                    }
                } else {
                    Pose {
                        phase: 0.3,
                        speed: 1.2,
                        ..Pose::default()
                    }
                },
            )
        })
        .collect();
    let scene = draw::scene(&world, &avatars, None, &gaits);
    let mut cam = OrbitCamera::new(Vec3::new(at, 0.5, 0.0));
    cam.yaw = yaw;
    cam.pitch = 0.3;
    cam.distance = distance;
    off.render(&cam.view(off.aspect()), &scene.draw())
}

/// A shooter with each weapon facing +Z, all but the last aiming, a shot
/// of each kind in flight ahead of them, seen from `yaw`.
fn archers(off: &mut Offscreen, yaw: f32) -> Vec<u8> {
    let world = World::open(SceneKind::Park);
    let x = |i: usize| (i as f32 - 2.0) * 1.1;
    let avatars: Vec<AvatarView> = Weapon::ALL
        .iter()
        .enumerate()
        .map(|(i, &weapon)| AvatarView {
            id: PlayerId(i as u32 + 1),
            body: Body {
                pos: game::Vec2::new(x(i), 0.0),
                ..Body::default()
            },
            role: if i == 0 { Role::Seeker } else { Role::Hider },
            status: Status::Active,
            control: Control::Human,
            armed: Some(weapon),
            costume: game::Costume::Person,
            district: None,
            busy: None,
        })
        .collect();
    let full = Pose {
        hands: gait::drawing(1.0),
        ..Pose::default()
    };
    let gaits: Gaits = avatars
        .iter()
        .take(Weapon::ALL.len() - 1)
        .map(|a| (a.id, full))
        .collect();
    let eye = game::rules::EYE_Y;
    let flights: Vec<Projectile> = Weapon::ALL
        .iter()
        .enumerate()
        .map(|(i, &weapon)| Projectile {
            id: i as u32,
            by: PlayerId(i as u32 + 1),
            weapon,
            from: game::Vec3::new(x(i), eye, 0.0),
            at: game::Vec3::new(x(i), eye, 2.6),
            yaw: 0.0,
            landed: false,
        })
        .collect();
    let scene = draw::scene(&world, &avatars, None, &gaits).with_flights(&flights);
    let mut cam = OrbitCamera::new(Vec3::new(0.0, 0.6, 0.8));
    cam.yaw = yaw;
    cam.pitch = 0.25;
    cam.distance = 5.5;
    off.render(&cam.view(off.aspect()), &scene.draw())
}

/// Up close in an open world of `kind`, with a hider for scale: a spring
/// and a jump pad, and in the park a tree, a bush, a hedge, and a pond,
/// in the city a building with a wall beside it.
fn scenery(off: &mut Offscreen, kind: SceneKind) -> Vec<u8> {
    use game::{Material as M, Shape as S};
    let mut world = World::open(kind);
    let mut add = |shape, center: [f32; 3], size: [f32; 3], color, material| {
        world.props.push(game::Prop {
            shape,
            center: game::Vec3::new(center[0], center[1], center[2]),
            size: game::Vec3::new(size[0], size[1], size[2]),
            color,
            material,
            yaw: 0.0,
        });
    };
    add(
        S::Cylinder,
        [-1.5, 0.02, 0.5],
        [2.0, 0.04, 2.0],
        [70, 150, 210],
        M::Water,
    );
    match kind {
        SceneKind::Park => {
            add(
                S::Cylinder,
                [2.0, 0.9, -1.0],
                [0.6, 1.8, 0.6],
                [110, 78, 52],
                M::Wood,
            );
            add(
                S::Cylinder,
                [2.0, 2.6, -1.0],
                [3.2, 1.6, 3.2],
                [58, 128, 60],
                M::Foliage,
            );
            add(
                S::Cylinder,
                [0.6, 0.55, 1.8],
                [1.6, 1.1, 1.6],
                [88, 140, 64],
                M::Foliage,
            );
            add(
                S::Box,
                [-1.0, 0.7, -3.0],
                [6.0, 1.4, 1.2],
                [52, 104, 52],
                M::Foliage,
            );
            add(
                S::Cylinder,
                [-5.0, 0.025, 1.0],
                [5.0, 0.05, 5.0],
                [70, 130, 190],
                M::Water,
            );
        }
        SceneKind::City => {
            add(
                S::Box,
                [1.5, 3.5, -6.0],
                [6.0, 7.0, 4.0],
                [150, 140, 132],
                M::Brick,
            );
            add(
                S::Box,
                [-4.0, 1.5, -4.0],
                [4.0, 3.0, 0.5],
                [120, 120, 124],
                M::Concrete,
            );
        }
        SceneKind::Kitchen | SceneKind::LivingRoom | SceneKind::Sydney => {}
        SceneKind::Cornucopia => {
            add(
                S::Cylinder,
                [1.5, 0.06, -1.0],
                [1.8, 0.12, 1.8],
                [196, 194, 186],
                M::Concrete,
            );
            add(
                S::Box,
                [-3.5, 0.45, -2.0],
                [0.9, 0.9, 0.9],
                [150, 112, 70],
                M::Wood,
            );
            add(
                S::Cylinder,
                [3.6, 0.6, -2.6],
                [1.6, 1.2, 1.6],
                [132, 128, 120],
                M::Stone,
            );
            add(
                S::Cylinder,
                [-1.0, 1.4, -4.0],
                [0.6, 2.8, 0.6],
                [110, 78, 52],
                M::Wood,
            );
            add(
                S::Cylinder,
                [-1.0, 3.6, -4.0],
                [3.0, 2.4, 3.0],
                [70, 118, 50],
                M::Foliage,
            );
        }
        SceneKind::Carnival => {
            add(
                S::Cylinder,
                [4.0, 1.4, -4.0],
                [6.0, 2.8, 6.0],
                [210, 50, 50],
                M::Fabric,
            );
            add(
                S::Cylinder,
                [-4.0, 2.225, -2.5],
                [4.4, 0.25, 4.4],
                [60, 110, 200],
                M::Fabric,
            );
            for (x, h) in [(-0.5, 0.85), (0.7, 1.7), (1.9, 2.55)] {
                add(
                    S::Box,
                    [x, h / 2.0, -5.0],
                    [1.2, h, 2.6],
                    [150, 140, 128],
                    M::Stone,
                );
            }
            add(
                S::Box,
                [0.0, 6.5, -9.0],
                [11.0, 11.0, 0.3],
                [235, 235, 240],
                M::Metal,
            );
            add(
                S::Box,
                [1.9, 1.82, -9.0],
                [1.4, 0.12, 1.2],
                [250, 200, 60],
                M::Fabric,
            );
        }
        SceneKind::Forest => {
            add(
                S::Cylinder,
                [2.5, 0.75, -1.5],
                [0.5, 1.5, 0.5],
                [96, 70, 50],
                M::Wood,
            );
            add(
                S::Cylinder,
                [2.5, 3.75, -1.5],
                [2.4, 4.5, 2.4],
                [34, 82, 52],
                M::Foliage,
            );
            add(
                S::Box,
                [-2.5, 0.3, -2.0],
                [4.0, 0.6, 0.6],
                [104, 80, 58],
                M::Wood,
            );
            add(
                S::Cylinder,
                [-1.0, 0.6, -4.5],
                [2.2, 1.2, 2.2],
                [128, 124, 118],
                M::Stone,
            );
            add(
                S::Box,
                [-6.0, 1.2, -4.0],
                [4.0, 2.4, 2.8],
                [136, 128, 118],
                M::Stone,
            );
            add(
                S::Cylinder,
                [10.0, 15.0, -60.0],
                [50.0, 30.0, 50.0],
                [112, 116, 124],
                M::Stone,
            );
        }
        SceneKind::River => {
            // A palm, a stilt hut under thatch, a hull, a temple tier.
            add(
                S::Cylinder,
                [3.0, 2.2, -1.0],
                [0.4, 4.4, 0.4],
                [124, 100, 70],
                M::Wood,
            );
            add(
                S::Cylinder,
                [3.0, 4.6, -1.0],
                [3.8, 0.4, 3.8],
                [62, 136, 52],
                M::Foliage,
            );
            for (x, z) in [(-7.5, -10.5), (-4.5, -10.5), (-7.5, -7.5), (-4.5, -7.5)] {
                add(S::Box, [x, 0.8, z], [0.2, 1.6, 0.2], [96, 72, 50], M::Wood);
            }
            add(
                S::Box,
                [-6.0, 1.7, -9.0],
                [3.2, 0.2, 3.2],
                [128, 96, 64],
                M::Wood,
            );
            add(
                S::Box,
                [-6.0, 3.6, -9.0],
                [3.8, 1.0, 3.8],
                [196, 164, 96],
                M::Fabric,
            );
            add(
                S::Box,
                [1.5, 0.25, 2.5],
                [3.8, 0.5, 1.5],
                [104, 78, 54],
                M::Wood,
            );
            add(
                S::Box,
                [7.0, 0.5, -9.0],
                [6.0, 1.0, 6.0],
                [150, 142, 116],
                M::Stone,
            );
            world.water.push(game::Footprint::Circle {
                center: game::Vec2::new(1.5, 2.5),
                radius: 4.0,
            });
        }
        SceneKind::Arena => {
            // A column, a walkway deck on posts, a slab, and a crate.
            add(
                S::Cylinder,
                [3.0, 2.1, -2.0],
                [1.1, 4.2, 1.1],
                [150, 146, 140],
                M::Concrete,
            );
            add(
                S::Box,
                [-3.0, 2.45, 9.0],
                [8.0, 0.2, 3.0],
                [96, 104, 116],
                M::Metal,
            );
            for x in [-6.5, -3.0, 0.5] {
                add(
                    S::Cylinder,
                    [x, 1.175, 7.85],
                    [0.5, 2.35, 0.5],
                    [150, 146, 140],
                    M::Concrete,
                );
            }
            add(
                S::Box,
                [-5.0, 1.1, 3.5],
                [4.0, 2.2, 0.6],
                [122, 118, 122],
                M::Concrete,
            );
            add(
                S::Box,
                [2.5, 0.55, 2.5],
                [1.4, 1.1, 1.4],
                [120, 128, 92],
                M::Metal,
            );
        }
        SceneKind::Royale => {
            // A cottage under a tiled roof, a hay bale, and the sea.
            for (center, size) in [
                ([4.0, 1.3, -8.0], [6.0, 2.6, 0.3]),
                ([4.0, 1.3, -3.15], [6.0, 2.6, 0.3]),
                ([1.15, 1.3, -5.6], [0.3, 2.6, 4.6]),
            ] {
                add(S::Box, center, size, [226, 218, 196], M::Plaster);
            }
            add(
                S::Box,
                [4.0, 2.7, -5.6],
                [6.0, 0.2, 5.1],
                [120, 96, 70],
                M::Wood,
            );
            add(
                S::Box,
                [4.0, 3.5, -5.6],
                [6.5, 1.4, 5.6],
                [170, 74, 54],
                M::Tile,
            );
            add(
                S::Cylinder,
                [-3.0, 0.8, -3.0],
                [1.8, 1.6, 1.8],
                [214, 180, 96],
                M::Grass,
            );
            world.water.push(game::Footprint::Aabb(game::Aabb2 {
                min: game::Vec2::new(-12.0, 3.0),
                max: game::Vec2::new(12.0, 12.0),
            }));
        }
        SceneKind::Warfront => {
            // A sandbag wall, a wrecked tank, a hedgehog, and a dead tree.
            add(
                S::Box,
                [-3.0, 0.5, 3.0],
                [5.0, 1.0, 0.8],
                [176, 156, 112],
                M::Fabric,
            );
            add(
                S::Box,
                [4.0, 0.65, -4.0],
                [2.4, 1.3, 4.6],
                [86, 92, 66],
                M::Metal,
            );
            add(
                S::Box,
                [-1.5, 0.45, -3.5],
                [1.2, 0.9, 1.2],
                [70, 70, 74],
                M::Metal,
            );
            add(
                S::Cylinder,
                [-5.0, 1.6, -2.0],
                [0.6, 3.2, 0.6],
                [84, 72, 60],
                M::Wood,
            );
        }
    }
    world.pads.push(game::Pad {
        center: game::Vec2::new(1.2, 2.2),
        radius: 0.7,
        y: 0.0,
        boost: 10.0,
    });
    let hider = AvatarView {
        id: PlayerId(2),
        body: Body {
            pos: game::Vec2::new(0.0, 0.6),
            yaw: 2.5,
            ..Body::default()
        },
        role: Role::Hider,
        status: Status::Active,
        control: Control::Human,
        armed: Some(Weapon::Rifle),
        costume: game::Costume::Person,
        district: None,
        busy: None,
    };
    let scene = draw::scene(&world, &[hider], None, &Gaits::default());
    let mut cam = OrbitCamera::new(Vec3::new(-0.5, 0.8, 0.0));
    cam.yaw = 0.35;
    cam.pitch = 0.32;
    cam.distance = match kind {
        SceneKind::City | SceneKind::Carnival => 15.0,
        _ => 9.0,
    };
    off.render(&cam.view(off.aspect()), &scene.draw())
}

/// Every dish in a row on open ground, the potions and a rack of each
/// weapon behind, and a hider standing at one end, seen from `distance`
/// away looking down at `target`.
fn dishes(off: &mut Offscreen, target: Vec3, distance: f32) -> Vec<u8> {
    let all = [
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
    ];
    let world = World::open(SceneKind::Park);
    let x = |i: usize| (i as f32 - 4.5) * 0.9;
    let food: Vec<Food> = all
        .iter()
        .enumerate()
        .map(|(i, &dish)| Food {
            at: game::Vec3::new(x(i), 0.0, 0.0),
            dish,
        })
        .collect();
    let flasks: Vec<Flask> = Potion::ALL
        .iter()
        .enumerate()
        .map(|(i, &potion)| Flask {
            at: game::Vec3::new(x(i * 2 + 2), 0.0, 1.2),
            potion,
        })
        .collect();
    let hider = AvatarView {
        id: PlayerId(2),
        body: Body {
            pos: game::Vec2::new(x(0) - 1.0, 0.4),
            ..Body::default()
        },
        role: Role::Hider,
        status: Status::Active,
        control: Control::Human,
        armed: None,
        costume: game::Costume::Person,
        district: None,
        busy: None,
    };
    let racks: Vec<Rack> = Weapon::ALL
        .iter()
        .enumerate()
        .map(|(i, &weapon)| Rack {
            at: game::Vec3::new(x(i * 2 + 1), 0.0, 2.6),
            weapon,
        })
        .collect();
    let scene = draw::scene(&world, &[hider], None, &Gaits::default())
        .with_supplies(None, &food, &flasks, &racks);
    let mut cam = OrbitCamera::new(target);
    cam.pitch = 0.5;
    cam.distance = distance;
    off.render(&cam.view(off.aspect()), &scene.draw())
}

/// The seeker on spawn 0 facing the nearest hider, hiders on the next
/// three spawns, and one caught hider who must not show.
fn place(world: &World) -> Vec<AvatarView> {
    let at = |i: usize, role, status, yaw| AvatarView {
        id: PlayerId(i as u32 + 1),
        body: Body {
            pos: world.spawns[i],
            yaw,
            ..Body::default()
        },
        role,
        status,
        control: Control::Human,
        armed: (role == Role::Seeker).then_some(Weapon::Rifle),
        costume: game::rules::costume(
            world.kind,
            game::Mode::Classic,
            role,
            PlayerId(i as u32 + 1),
        ),
        district: None,
        busy: None,
    };
    let seeker = world.spawns[0];
    let near = world.spawns[1..4]
        .iter()
        .copied()
        .min_by(|a, b| a.distance(seeker).total_cmp(&b.distance(seeker)))
        .expect("spawns");
    let mut out = vec![at(
        0,
        Role::Seeker,
        Status::Active,
        yaw_toward(near - seeker),
    )];
    for i in 1..4 {
        out.push(at(i, Role::Hider, Status::Active, i as f32));
    }
    out.push(at(4, Role::Hider, Status::Caught, 0.0));
    out
}
