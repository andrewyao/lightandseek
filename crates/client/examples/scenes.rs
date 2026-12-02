//! Renders park, city, and kitchen with a few avatars to PNGs, from above
//! and through the seeker's follow camera with its aim line, and every
//! dish, potion, and a bow close up beside an avatar for scale.
//!
//! cargo run -p client --example scenes -- [out-dir]

use std::path::PathBuf;

use client::draw;
use client::gait::Gaits;
use engine::figure::Pose;
use engine::{Offscreen, OrbitCamera, write_png};
use game::geom::yaw_toward;
use game::{
    AvatarView, Body, Control, Dish, Flask, Food, PlayerId, Potion, Role, SceneKind, Status, World,
};
use glam::Vec3;

const SIZE: [u32; 2] = [960, 600];
const SEED: u64 = 11;
/// Stride phase and speed in metres per second for each placed avatar in
/// turn: the seeker mid-run, then hiders running, walking, and standing.
const POSES: [(f32, f32); 4] = [(0.25, 4.0), (0.75, 4.0), (0.15, 1.4), (0.0, 0.0)];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("target"), PathBuf::from);
    let mut off = Offscreen::new(SIZE)?;
    for kind in SceneKind::ALL {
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
            .with_supplies(Some(zone), &world.food, &world.flasks, &world.bows)
            .with_aim(avatars[0].body, game::rules::CATCH_DIST);

        let mut top = OrbitCamera::new(Vec3::ZERO);
        top.pitch = 1.4;
        top.distance = 62.0;
        let seeker = avatars[0].body;
        for (name, view) in [
            ("top", top.view(off.aspect())),
            (
                "follow",
                draw::clipped(&world, draw::follow(seeker, seeker.yaw), off.aspect()),
            ),
        ] {
            let path = dir.join(format!("scene-{kind:?}-{name}.png").to_lowercase());
            write_png(&path, SIZE, &off.render(&view, &scene.draw()))?;
            println!("wrote {}", path.display());
        }
    }
    let path = dir.join("scene-dishes.png");
    write_png(&path, SIZE, &dishes(&mut off))?;
    println!("wrote {}", path.display());
    Ok(())
}

/// Every dish in a row on open ground, a hider standing at one end.
fn dishes(off: &mut Offscreen) -> Vec<u8> {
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
    };
    let bows = [game::Vec3::new(x(8), 0.0, 1.4)];
    let scene = draw::scene(&world, &[hider], None, &Gaits::default())
        .with_supplies(None, &food, &flasks, &bows);
    let mut cam = OrbitCamera::new(Vec3::new(0.0, 0.2, 0.0));
    cam.pitch = 0.45;
    cam.distance = 7.5;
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
