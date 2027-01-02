//! Renders contact sheets of the players: six of them standing, walking,
//! running, jumping, drifting down, frozen, caught, drinking, eating, seeking, and in costume, each from the
//! front, the side, and the back, and sheets of faces and of seekers' shirts.
//!
//! cargo run -p client --example kids -- [out-dir] [figures.bin]

use std::f32::consts::{FRAC_PI_2, PI};
use std::path::PathBuf;

use client::draw;
use client::gait::{self, Gaits};
use game::{
    AvatarView, Body, Busy, Control, Costume, Dish, Food, Mode, PlayerId, Role, SceneKind, Status,
    Vec2, Weapon, World,
};
use glam::Vec3;
use lightrender::figure::Pose;
use lightrender::{Offscreen, OrbitCamera, write_png};

const SIZE: [u32; 2] = [1500, 460];
const COUNT: usize = 6;
const APART: f32 = 0.62;

struct Row {
    name: &'static str,
    role: Role,
    pose: Pose,
    status: Status,
    costume: Costume,
    armed: Option<Weapon>,
    busy: Option<Busy>,
    /// Drifting down into the round.
    glide: bool,
    /// Seconds it has been at it. `None` holds `pose`.
    after: Option<f64>,
}

const DISHES: [Dish; COUNT] = [
    Dish::Apple,
    Dish::Sandwich,
    Dish::Cookie,
    Dish::Banana,
    Dish::Berries,
    Dish::Donut,
];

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
        role: Role::Hider,
        pose,
        status: Status::Active,
        costume: Costume::Person,
        armed: None,
        busy: None,
        glide: false,
        after: None,
    };
    let busy = |name, busy, after| Row {
        busy: Some(busy),
        after: Some(after),
        ..row(name, Pose::default())
    };
    let eating = Busy::Eating { spot: 0 };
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
    let seeker = |name, pose| Row {
        role: Role::Seeker,
        ..row(name, pose)
    };
    let rows = [
        seeker("seeker", Pose::default()),
        seeker("seeker-running", moving(0.3, 4.0)),
        Row {
            status: Status::Caught,
            after: Some(1.0),
            ..seeker("seeker-caught", Pose::default())
        },
        seeker(
            "seeker-toppling",
            Pose {
                fallen: 0.5,
                ..Pose::default()
            },
        ),
        Row {
            costume: Costume::Hunter,
            ..seeker("seeker-hunter", Pose::default())
        },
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
            glide: true,
            after: Some(1.0),
            ..row("gliding", Pose::default())
        },
        Row {
            status: Status::Frozen,
            ..row("frozen", Pose::default())
        },
        Row {
            status: Status::Caught,
            after: Some(1.0),
            ..row("caught", Pose::default())
        },
        busy("scooping", Busy::Drinking, 0.8),
        busy("drinking", Busy::Drinking, 1.2),
        busy("reaching", eating, 0.15),
        busy("eating", eating, 0.5),
        Row {
            armed: Some(Weapon::MachineGun),
            ..busy("eating-armed", eating, 1.0)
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
    let mut world = World::open(SceneKind::Park);
    let mut shoot = |row: &Row, yaw: f32, at: Vec3, distance: f32| {
        let avatars: Vec<AvatarView> = (0..COUNT)
            .map(|i| AvatarView {
                id: PlayerId(i as u32 + 1),
                body: Body {
                    pos: Vec2::new((i as f32 - (COUNT - 1) as f32 / 2.0) * APART, 0.0),
                    yaw,
                    glide: row.glide,
                    ..Body::default()
                },
                role: row.role,
                status: row.status,
                control: Control::Human,
                armed: row.armed,
                costume: row.costume,
                district: None,
                busy: match row.busy {
                    Some(Busy::Eating { .. }) => Some(Busy::Eating { spot: i as u8 }),
                    other => other,
                },
            })
            .collect();
        let mut gaits: Gaits = avatars.iter().map(|a| (a.id, row.pose)).collect();
        world.food.clear();
        if let Some(after) = row.after {
            gaits = Gaits::default();
            let still = avatars.iter().map(|a| AvatarView {
                status: Status::Active,
                busy: None,
                ..*a
            });
            gaits.update(&still.collect::<Vec<_>>(), Mode::Classic, 0.0);
            for frame in 1..=(after * 60.0).round() as u32 {
                gaits.update(&avatars, Mode::Classic, f64::from(frame) * 1000.0 / 60.0);
            }
            if matches!(row.busy, Some(Busy::Eating { .. })) {
                let ahead = lightrender::facing(yaw) * 0.3;
                world
                    .food
                    .extend(avatars.iter().zip(DISHES).map(|(a, dish)| Food {
                        at: game::Vec3::new(a.body.pos.x + ahead.x, 0.0, a.body.pos.y + ahead.z),
                        dish,
                    }));
            }
        }
        let scene =
            draw::scene(&world, &avatars, None, &gaits).with_supplies(None, &world.food, &[], &[]);
        let mut cam = OrbitCamera::new(at);
        cam.yaw = 0.0;
        cam.pitch = 0.08;
        cam.distance = distance;
        off.render(&cam.view(off.aspect()), &scene.draw())
    };
    for r in &rows {
        let sheet: Vec<u8> = [PI, FRAC_PI_2, 0.0]
            .into_iter()
            .flat_map(|yaw| match r.glide {
                true => shoot(r, yaw, Vec3::new(0.0, 0.9, 0.0), 3.2),
                false => shoot(r, yaw, Vec3::new(0.0, 0.52, 0.0), 1.75),
            })
            .collect();
        let path = dir.join(format!("kids-{}.png", r.name));
        write_png(&path, [SIZE[0], SIZE[1] * 3], &sheet)?;
        println!("wrote {}", path.display());
    }
    let standing = row("standing", Pose::default());
    let faces = [1.0, -1.0]
        .into_iter()
        .flat_map(|x| shoot(&standing, 3.1, Vec3::new(x, 0.74, 0.0), 0.95))
        .collect::<Vec<u8>>();
    write_png(&dir.join("kids-faces.png"), [SIZE[0], SIZE[1] * 2], &faces)?;
    let shirts = [PI, PI - 0.7, 0.7, 0.0]
        .into_iter()
        .flat_map(|yaw| shoot(&rows[0], yaw, Vec3::new(0.31, 0.6, 0.0), 0.6))
        .collect::<Vec<u8>>();
    write_png(
        &dir.join("kids-shirts.png"),
        [SIZE[0], SIZE[1] * 4],
        &shirts,
    )?;
    Ok(())
}
