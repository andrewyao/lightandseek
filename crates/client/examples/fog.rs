//! How much of each scene fog leaves out: with a player on every spawn,
//! what the renderer culls seen through the follow camera on the seeker's
//! spawn, and on average over every spawn.
//!
//! cargo run -p client --example fog

use client::draw;
use client::gait::Gaits;
use game::{AvatarView, Body, Control, PlayerId, Role, SceneKind, Status, World};
use glam::Vec3;
use lightrender::SceneDraw;

const SEED: u64 = 11;

fn main() {
    art::installed();
    println!("scene      fog      instances  culled  mean   figures  culled  mean");
    for kind in SceneKind::ALL {
        let world = World::generate(kind, SEED);
        let avatars: Vec<AvatarView> = world
            .spawns
            .iter()
            .enumerate()
            .map(|(i, &pos)| {
                let id = PlayerId(i as u32 + 1);
                let role = if i == 0 { Role::Seeker } else { Role::Hider };
                AvatarView {
                    id,
                    body: Body {
                        pos,
                        ..Body::default()
                    },
                    role,
                    status: Status::Active,
                    control: Control::Human,
                    armed: None,
                    costume: game::rules::costume(kind, game::Mode::Classic, role, id),
                    district: None,
                    busy: None,
                }
            })
            .collect();
        let scene = draw::scene(&world, &avatars, None, &Gaits::default());
        let d = scene.draw();
        // Fog depends on distance alone, so neither the aspect nor the way
        // the camera faces matters.
        let eyes: Vec<Vec3> = avatars
            .iter()
            .map(|a| draw::clipped(&world, draw::follow(a.body, 0.0), 1.6).eye)
            .collect();
        let culled: Vec<[usize; 2]> = eyes.iter().map(|&eye| culled(&d, eye)).collect();
        let mean =
            |k: usize| culled.iter().map(|c| c[k]).sum::<usize>() as f32 / culled.len() as f32;
        println!(
            "{:<10} {:>2}-{:<5} {:>9} {:>7} {:>5.0} {:>9} {:>7} {:>5.1}",
            format!("{kind:?}"),
            d.env.fog[0],
            d.env.fog[1],
            d.instances.len(),
            culled[0][0],
            mean(0),
            d.figures.len(),
            culled[0][1],
            mean(1),
        );
    }
}

/// How many instances and figures fog hides from `eye`.
fn culled(d: &SceneDraw<'_>, eye: Vec3) -> [usize; 2] {
    let cut = d.env.fog_cut(eye);
    [
        d.instances.iter().filter(|i| i.hidden_by_fog(&cut)).count(),
        d.figures.iter().filter(|f| f.hidden_by_fog(&cut)).count(),
    ]
}
