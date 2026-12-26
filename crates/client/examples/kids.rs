//! Renders contact sheets of the players: six of them standing, walking,
//! running, jumping, frozen, and in costume, each from the front, the side,
//! and the back, and a sheet of faces.
//!
//! cargo run -p client --example kids -- [out-dir] [figures.bin]

use std::f32::consts::{FRAC_PI_2, PI};
use std::path::PathBuf;

use client::draw;
use client::gait::{self, Gaits};
use game::{
    AvatarView, Body, Control, Costume, PlayerId, Role, SceneKind, Status, Vec2, Weapon, World,
};
use glam::Vec3;
use lightrender::figure::Pose;
use lightrender::{Offscreen, OrbitCamera, write_png};

const SIZE: [u32; 2] = [1500, 460];
const COUNT: usize = 6;
const APART: f32 = 0.62;

struct Row {
    name: &'static str,
    pose: Pose,
    status: Status,
    costume: Costume,
    armed: Option<Weapon>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let dir = args.next().unwrap_or_else(|| "target/kids".into());
    std::fs::create_dir_all(&dir)?;
    let installed = match args.next() {
        Some(path) => art::install(art::Files {
            figures: &std::fs::read(path)?,
            ..art::EMBEDDED
        })
        .map_err(|e| format!("{e:?}"))?,
        None => art::installed(),
    };
    let mut off = Offscreen::new(installed, SIZE)?;
    let moving = |phase, speed| Pose {
        phase,
        speed,
        ..Pose::default()
    };
    let row = |name, pose| Row {
        name,
        pose,
        status: Status::Active,
        costume: Costume::Person,
        armed: None,
    };
    let aiming = |name, weapon| Row {
        armed: Some(weapon),
        ..row(
            name,
            Pose {
                hands: gait::drawing(1.0),
                ..Pose::default()
            },
        )
    };
    let rows = [
        row("standing", Pose::default()),
        row("walking", moving(0.1, 1.2)),
        row("running", moving(0.3, 4.0)),
        row(
            "jumping",
            Pose {
                air: 1.0,
                ..moving(0.0, 3.0)
            },
        ),
        Row {
            status: Status::Frozen,
            ..row("frozen", Pose::default())
        },
        aiming("balloon", Weapon::Daggers),
        aiming("squirter", Weapon::Pistol),
        aiming("soaker", Weapon::MachineGun),
        Row {
            costume: Costume::Hunter,
            armed: Some(Weapon::Rifle),
            ..row("hunter", moving(0.1, 1.2))
        },
        Row {
            costume: Costume::Warrior,
            ..aiming("warrior", Weapon::Bow)
        },
    ];
    let world = World::open(SceneKind::Park);
    let mut shoot = |row: &Row, yaw: f32, at: Vec3, distance: f32| {
        let avatars: Vec<AvatarView> = (0..COUNT)
            .map(|i| AvatarView {
                id: PlayerId(i as u32 + 1),
                body: Body {
                    pos: Vec2::new((i as f32 - (COUNT - 1) as f32 / 2.0) * APART, 0.0),
                    yaw,
                    ..Body::default()
                },
                role: Role::Hider,
                status: row.status,
                control: Control::Human,
                armed: row.armed,
                costume: row.costume,
                district: None,
            })
            .collect();
        let gaits: Gaits = avatars.iter().map(|a| (a.id, row.pose)).collect();
        let scene = draw::scene(&world, &avatars, None, &gaits);
        let mut cam = OrbitCamera::new(at);
        cam.yaw = 0.0;
        cam.pitch = 0.08;
        cam.distance = distance;
        off.render(&cam.view(off.aspect()), &scene.draw())
    };
    for r in &rows {
        let sheet: Vec<u8> = [PI, FRAC_PI_2, 0.0]
            .into_iter()
            .flat_map(|yaw| shoot(r, yaw, Vec3::new(0.0, 0.52, 0.0), 1.75))
            .collect();
        let path = dir.join(format!("kids-{}.png", r.name));
        write_png(&path, [SIZE[0], SIZE[1] * 3], &sheet)?;
        println!("wrote {}", path.display());
    }
    let faces = [1.0, -1.0]
        .into_iter()
        .flat_map(|x| shoot(&rows[0], 3.1, Vec3::new(x, 0.74, 0.0), 0.95))
        .collect::<Vec<u8>>();
    write_png(&dir.join("kids-faces.png"), [SIZE[0], SIZE[1] * 2], &faces)?;
    Ok(())
}
