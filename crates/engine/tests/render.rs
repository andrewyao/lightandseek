//! Headless renders, read back pixel by pixel.

use std::f32::consts::{FRAC_PI_6, PI};

use engine::{
    Environment, Grade, Instance, Material, Model, Offscreen, OrbitCamera, Placed, SceneDraw,
    Shape, View, Wedge,
};
use glam::Vec3;

const SIZE: [u32; 2] = [160, 120];
const BLUE: [f32; 3] = [0.2, 0.35, 0.95];
const RED: [f32; 3] = [0.95, 0.1, 0.1];

fn render(off: &mut Offscreen, view: &View, instances: &[Instance], wedges: &[Wedge]) -> Vec<u8> {
    off.render(
        view,
        &SceneDraw {
            instances,
            models: &[],
            figures: &[],
            wedges,
            env: Environment::default(),
            seconds: 0.0,
        },
    )
}

fn pixel(rgba: &[u8], view: &View, p: Vec3) -> [u8; 3] {
    let [x, y] = view.project(p, SIZE).expect("in front of the eye");
    let i = (y as usize * SIZE[0] as usize + x as usize) * 4;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

#[test]
fn a_wedge_tints_the_ground_it_opens_toward_and_nothing_behind() {
    let mut off = Offscreen::new(SIZE).unwrap();
    let mut cam = OrbitCamera::new(Vec3::ZERO);
    cam.pitch = 1.2;
    cam.distance = 8.0;
    let view = cam.view(off.aspect());
    let wedge = Wedge {
        center: Vec3::ZERO,
        yaw: 0.0,
        half_angle: FRAC_PI_6,
        radius: 2.0,
        color: [1.0, 0.0, 0.0, 0.6],
    };
    let ahead = Vec3::new(0.0, 0.0, 1.5);
    let behind = Vec3::new(0.0, 0.0, -1.5);
    let beside = Vec3::new(1.5, 0.0, 0.0);

    let with = render(&mut off, &view, &[], &[wedge]);
    let without = render(&mut off, &view, &[], &[]);

    let [r, g, _] = pixel(&with, &view, ahead);
    assert!(r > g, "red over the grass ahead: {:?}", [r, g]);
    let [r0, g0, _] = pixel(&without, &view, ahead);
    assert!(g0 > r0, "bare grass is green: {:?}", [r0, g0]);
    for p in [behind, beside] {
        assert_eq!(pixel(&with, &view, p), pixel(&without, &view, p), "{p}");
    }
}

#[test]
fn a_tall_box_shades_the_ground_away_from_the_sun_and_only_there() {
    let mut off = Offscreen::new(SIZE).unwrap();
    // Bloom spreads the tower's light a little way: not a shadow.
    off.set_bloom(false);
    let mut cam = OrbitCamera::new(Vec3::ZERO);
    cam.pitch = 1.2;
    cam.distance = 9.0;
    let view = cam.view(off.aspect());
    let tower = Instance::new(
        Shape::Box,
        Vec3::new(0.0, 1.5, 0.0),
        Vec3::new(1.0, 3.0, 1.0),
        0.0,
        RED,
    );
    // The default sun is (0.45, 1, 0.3): the tower's shadow falls toward
    // -x, -z, reaching (-1.35, 0, -0.9) from its top.
    let shaded = Vec3::new(-0.9, 0.0, -0.6);
    let sunlit = Vec3::new(1.5, 0.0, -0.5);

    let with = render(&mut off, &view, &[tower], &[]);
    let without = render(&mut off, &view, &[], &[]);

    let dark = pixel(&with, &view, shaded);
    let bare = pixel(&without, &view, shaded);
    let sum = |c: [u8; 3]| c.iter().map(|&v| u32::from(v)).sum::<u32>();
    assert!(
        sum(dark) * 10 < sum(bare) * 8,
        "the shadow darkens the ground: {dark:?} vs {bare:?}"
    );
    assert_eq!(pixel(&with, &view, sunlit), pixel(&without, &view, sunlit));
}

#[test]
fn a_brick_wall_varies_across_its_face_where_a_plain_one_does_not() {
    let mut off = Offscreen::new(SIZE).unwrap();
    let mut cam = OrbitCamera::new(Vec3::new(0.0, 1.0, 0.0));
    cam.yaw = PI;
    cam.pitch = 0.0;
    // Near enough that a mortar joint spans about a pixel.
    cam.distance = 1.2;
    let view = cam.view(off.aspect());
    let wall = Instance::new(
        Shape::Box,
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(3.0, 2.0, 0.2),
        0.0,
        [0.6, 0.3, 0.2],
    );
    // A band across the middle of the face the camera sees.
    let spread = |rgba: &[u8]| {
        let lum: Vec<f32> = (0..40)
            .map(|i| {
                let p = Vec3::new(-0.6 + 0.03 * i as f32, 0.8 + 0.01 * i as f32, 0.1);
                let [r, g, b] = pixel(rgba, &view, p);
                f32::from(r) + f32::from(g) + f32::from(b)
            })
            .collect();
        let mean = lum.iter().sum::<f32>() / lum.len() as f32;
        lum.iter().map(|l| (l - mean).abs()).sum::<f32>() / lum.len() as f32
    };

    let plain = spread(&render(&mut off, &view, &[wall], &[]));
    let brick = spread(&render(
        &mut off,
        &view,
        &[wall.with_material(Material::Brick)],
        &[],
    ));
    assert!(plain < 2.0, "a plain face is flat: {plain}");
    assert!(brick > 10.0, "bricks and mortar vary: {brick}");
}

#[test]
fn a_figure_wears_its_colour_keeps_its_skin_and_shades_the_ground_behind_it() {
    use engine::figure::{Character, Figure, Pose};
    let mut off = Offscreen::new(SIZE).unwrap();
    let mut cam = OrbitCamera::new(Vec3::new(0.0, 0.5, 0.0));
    cam.yaw = PI;
    cam.pitch = 0.3;
    cam.distance = 1.6;
    let view = cam.view(off.aspect());
    let figure = Figure {
        character: Character::Man,
        feet: Vec3::ZERO,
        yaw: 0.0,
        color: BLUE,
        pose: Pose::default(),
    };
    let draw = |off: &mut Offscreen, figures: &[Figure]| {
        off.render(
            &view,
            &SceneDraw {
                instances: &[],
                models: &[],
                figures,
                wedges: &[],
                env: Environment::default(),
                seconds: 0.0,
            },
        )
    };
    let with = draw(&mut off, &[figure]);
    let without = draw(&mut off, &[]);
    let [r, g, b] = pixel(&with, &view, Vec3::new(0.0, 0.5, 0.0));
    assert!(
        b > 100 && b > r + 40 && b > g + 30,
        "blue shorts: {:?}",
        [r, g, b]
    );
    let [r, g, b] = pixel(&with, &view, Vec3::new(0.0, 0.72, 0.0));
    assert!(r > b + 30 && r > g, "a bare chest: {:?}", [r, g, b]);
    // The default sun is (0.45, 1, 0.3): the body's shadow falls toward -x, -z.
    let shaded = Vec3::new(-0.27, 0.0, -0.18);
    let sum = |c: [u8; 3]| c.iter().map(|&v| u32::from(v)).sum::<u32>();
    let (dark, bare) = (pixel(&with, &view, shaded), pixel(&without, &view, shaded));
    assert!(
        sum(dark) * 10 < sum(bare) * 9,
        "shadowed: {dark:?} vs {bare:?}"
    );
}

#[test]
fn what_lies_wholly_past_the_fog_is_left_out_and_what_reaches_in_is_drawn() {
    let mut off = Offscreen::new(SIZE).unwrap();
    let view = View::look(
        Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(0.0, 12.0, 100.0),
        off.aspect(),
    );
    let end = Environment::default().fog_end();
    let empty = render(&mut off, &view, &[], &[]);
    let tower = |center: Vec3, size: Vec3| Instance::new(Shape::Box, center, size, 0.0, RED);
    // Wholly past the fog's end, so nothing of it is drawn.
    let past = tower(
        Vec3::new(0.0, 20.0, end + 40.0),
        Vec3::new(10.0, 40.0, 10.0),
    );
    assert!(
        render(&mut off, &view, &[past], &[]) == empty,
        "drawn past the fog"
    );
    // Centred past the end, but its near face is inside the fog.
    let near_face = Vec3::new(0.0, 10.0, end - 5.0);
    let deep = tower(
        Vec3::new(0.0, 20.0, end + 40.0),
        Vec3::new(10.0, 40.0, 90.0),
    );
    let drawn = render(&mut off, &view, &[deep], &[]);
    assert_ne!(
        pixel(&drawn, &view, near_face),
        pixel(&empty, &view, near_face)
    );
}

#[test]
fn figures_wholly_past_the_fog_are_left_out() {
    use engine::figure::{Character, FIGURE_REACH, Figure, Pose};
    let mut off = Offscreen::new(SIZE).unwrap();
    let eye = Vec3::new(0.0, 2.0, 0.0);
    let view = View::look(eye, Vec3::new(0.0, 22.0, 100.0), off.aspect());
    let end = Environment::default().fog_end();
    // A crowd high above the eye, where a figure's fogged face differs from
    // the sky behind it, its feet `far` from the eye.
    let crowd = |far: f32| -> Vec<Figure> {
        (0..40)
            .map(|i| {
                let up = Vec3::new((i % 8) as f32 * 0.4 - 1.4, (i / 8) as f32 * 0.4 + 0.4, 1.0);
                Figure {
                    character: Character::Man,
                    feet: eye + up.normalize() * far,
                    yaw: 0.0,
                    color: BLUE,
                    pose: Pose::default(),
                }
            })
            .collect()
    };
    let draw = |off: &mut Offscreen, figures: &[Figure]| {
        off.render(
            &view,
            &SceneDraw {
                instances: &[],
                models: &[],
                figures,
                wedges: &[],
                env: Environment::default(),
                seconds: 0.0,
            },
        )
    };
    let empty = draw(&mut off, &[]);
    assert!(
        draw(&mut off, &crowd(end + FIGURE_REACH - 0.5)) != empty,
        "a crowd reaching into the fog shows"
    );
    assert!(
        draw(&mut off, &crowd(end + FIGURE_REACH + 0.5)) == empty,
        "a crowd past the fog is left out"
    );
}

#[test]
fn a_face_deep_in_the_fog_is_the_sky_behind_it_so_leaving_it_out_shows_no_pop() {
    let mut off = Offscreen::new(SIZE).unwrap();
    let view = View::look(
        Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(0.0, 12.0, 100.0),
        off.aspect(),
    );
    let end = Environment::default().fog_end();
    let empty = render(&mut off, &view, &[], &[]);
    // Its foot is inside the fog, so it is drawn; high on its face, the fog
    // is total and the sky behind is well above the horizon.
    let tower = Instance::new(
        Shape::Box,
        Vec3::new(0.0, 30.0, end + 4.0),
        Vec3::new(10.0, 60.0, 10.0),
        0.0,
        RED,
    );
    let drawn = render(&mut off, &view, &[tower], &[]);
    let high = Vec3::new(0.0, 50.0, end - 1.0);
    let [a, b] = [pixel(&drawn, &view, high), pixel(&empty, &view, high)];
    let off_by = a
        .iter()
        .zip(b)
        .map(|(x, y)| x.abs_diff(y))
        .max()
        .unwrap_or(0);
    assert!(off_by <= 3, "fogged face {a:?} vs sky {b:?}");
}

#[test]
fn a_tower_past_the_fog_still_throws_its_shadow_back_into_view() {
    let mut off = Offscreen::new(SIZE).unwrap();
    let view = View::look(
        Vec3::new(0.0, 8.0, 0.0),
        Vec3::new(0.0, 0.0, 60.0),
        off.aspect(),
    );
    // A low sun beyond the tower: its shadow stretches twice its height
    // back toward the eye.
    let env = Environment {
        sun: Vec3::new(0.0, 1.0, 2.0),
        ..Environment::default()
    };
    let end = env.fog_end();
    let tower = Instance::new(
        Shape::Box,
        Vec3::new(0.0, 20.0, end + 42.0),
        Vec3::new(6.0, 40.0, 6.0),
        0.0,
        RED,
    );
    let draw = |off: &mut Offscreen, instances: &[Instance]| {
        off.render(
            &view,
            &SceneDraw {
                instances,
                models: &[],
                figures: &[],
                wedges: &[],
                env,
                seconds: 0.0,
            },
        )
    };
    let empty = draw(&mut off, &[]);
    let drawn = draw(&mut off, &[tower]);
    let ground = Vec3::new(0.0, 0.0, 60.0);
    let [lit, shaded] = [pixel(&empty, &view, ground), pixel(&drawn, &view, ground)];
    assert!(
        shaded.iter().zip(lit).all(|(s, l)| s < &l),
        "its shadow on the ground: {shaded:?} vs {lit:?}"
    );
}

#[test]
fn the_hdr_target_and_the_direct_fallback_draw_the_same_scene() {
    let mut hdr = Offscreen::new(SIZE).unwrap();
    // The fallback has none.
    hdr.set_bloom(false);
    let mut direct = Offscreen::with_hdr(SIZE, false).unwrap();
    let mut cam = OrbitCamera::new(Vec3::ZERO);
    cam.pitch = 0.6;
    cam.distance = 9.0;
    let view = cam.view(hdr.aspect());
    let tower = Instance::new(
        Shape::Box,
        Vec3::new(0.0, 1.5, 0.0),
        Vec3::new(1.0, 3.0, 1.0),
        0.0,
        BLUE,
    );
    let wedge = Wedge {
        center: Vec3::new(0.0, 0.0, 1.0),
        yaw: 0.0,
        half_angle: FRAC_PI_6,
        radius: 2.5,
        color: [1.0, 0.0, 0.0, 0.6],
    };
    let a = render(&mut hdr, &view, &[tower], &[wedge]);
    let b = render(&mut direct, &view, &[tower], &[wedge]);

    let diffs: Vec<u32> = a
        .iter()
        .zip(&b)
        .map(|(&x, &y)| u32::from(x.abs_diff(y)))
        .collect();
    let mean = diffs.iter().sum::<u32>() as f32 / diffs.len() as f32;
    let worst = diffs.iter().max().copied().unwrap_or(0);
    // Only the post pass's dither tells them apart: a level either way.
    assert!(mean < 0.5, "mean difference {mean}");
    assert!(worst <= 2, "worst difference {worst}");
    let ahead = Vec3::new(0.0, 0.0, 2.5);
    let [r, g, _] = pixel(&a, &view, ahead);
    assert!(r > g, "the wedge still shows red: {:?}", [r, g]);
}

#[test]
fn bloom_spreads_a_glow_onto_what_is_around_it_and_not_far() {
    let mut off = Offscreen::new(SIZE).unwrap();
    let mut cam = OrbitCamera::new(Vec3::ZERO);
    cam.pitch = 1.2;
    cam.distance = 9.0;
    let view = cam.view(off.aspect());
    let lamp = Instance::new(
        Shape::Box,
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::new(1.0, 1.0, 1.0),
        0.0,
        [1.0, 0.1, 0.05],
    )
    .with_material(Material::Glow);
    // Ground a tenth of a metre off the lamp's side.
    let beside = Vec3::new(-0.6, 0.0, 0.0);
    let far = Vec3::new(3.5, 0.0, -2.5);

    let bloomed = render(&mut off, &view, &[lamp], &[]);
    off.set_bloom(false);
    let plain = render(&mut off, &view, &[lamp], &[]);

    let [r, g, _] = pixel(&bloomed, &view, beside);
    let [r0, g0, _] = pixel(&plain, &view, beside);
    assert!(
        i32::from(r) - i32::from(g) >= i32::from(r0) - i32::from(g0) + 6,
        "the ground beside the lamp reddens: {:?} vs {:?}",
        [r, g],
        [r0, g0]
    );
    let (x, y) = (pixel(&bloomed, &view, far), pixel(&plain, &view, far));
    let close = x.iter().zip(&y).all(|(&u, &v)| u.abs_diff(v) <= 6);
    assert!(close, "far ground keeps its colour: {x:?} vs {y:?}");
}

#[test]
fn a_shadow_lands_a_hundred_metres_out_on_a_large_map() {
    let mut off = Offscreen::new(SIZE).unwrap();
    off.set_bloom(false);
    // High up, looking at ground 100 m out.
    let view = View::look(
        Vec3::new(0.0, 30.0, 0.0),
        Vec3::new(0.0, 0.0, 100.0),
        off.aspect(),
    );
    // A high sun from the side: a low one would stretch the maps' reach
    // along its light. Late fog leaves the ground out there in view.
    let env = Environment {
        sun: Vec3::new(1.0, 3.0, 0.0),
        fog: [60.0, 150.0],
        ..Environment::default()
    };
    // Its shadow falls 10 m toward -x, across the ground straight ahead.
    let tower = Instance::new(
        Shape::Box,
        Vec3::new(8.0, 15.0, 100.0),
        Vec3::new(4.0, 30.0, 8.0),
        0.0,
        RED,
    );
    let draw = |off: &mut Offscreen, instances: &[Instance]| {
        off.render(
            &view,
            &SceneDraw {
                instances,
                models: &[],
                figures: &[],
                wedges: &[],
                env,
                seconds: 0.0,
            },
        )
    };
    let empty = draw(&mut off, &[]);
    let drawn = draw(&mut off, &[tower]);
    let ground = Vec3::new(0.0, 0.0, 100.0);
    let [lit, shaded] = [pixel(&empty, &view, ground), pixel(&drawn, &view, ground)];
    let sum = |c: [u8; 3]| c.iter().map(|&v| u32::from(v)).sum::<u32>();
    assert!(
        sum(shaded) + 30 < sum(lit),
        "its shadow on the ground: {shaded:?} vs {lit:?}"
    );
}

#[test]
fn a_grade_recolours_the_scene_alike_through_either_target() {
    let mut hdr = Offscreen::new(SIZE).unwrap();
    hdr.set_bloom(false);
    let mut direct = Offscreen::with_hdr(SIZE, false).unwrap();
    let mut cam = OrbitCamera::new(Vec3::ZERO);
    cam.pitch = 0.9;
    cam.distance = 7.0;
    let view = cam.view(hdr.aspect());
    let block = Instance::new(
        Shape::Box,
        Vec3::new(0.0, 0.75, 0.0),
        Vec3::splat(1.5),
        0.0,
        RED,
    );
    let draw = |off: &mut Offscreen, grade: Grade| {
        off.render(
            &view,
            &SceneDraw {
                instances: &[block],
                models: &[],
                figures: &[],
                wedges: &[],
                env: Environment {
                    grade,
                    ..Environment::default()
                },
                seconds: 0.0,
            },
        )
    };
    let grey = Grade {
        saturation: 0.0,
        ..Grade::NONE
    };
    let face = Vec3::new(0.0, 1.5, 0.0);
    let [r, g, b] = pixel(&draw(&mut hdr, grey), &view, face);
    assert!(
        r.abs_diff(g) <= 2 && g.abs_diff(b) <= 2,
        "grey: {:?}",
        [r, g, b]
    );

    let warm = Grade {
        gain: [1.2, 1.0, 0.8],
        saturation: 1.2,
        contrast: 1.15,
        shadows: [0.8, 0.85, 1.1],
    };
    let a = draw(&mut hdr, warm);
    let b = draw(&mut direct, warm);
    let worst = a
        .iter()
        .zip(&b)
        .map(|(&x, &y)| x.abs_diff(y))
        .max()
        .unwrap_or(0);
    assert!(worst <= 2, "the targets differ by {worst}");
    let plain = draw(&mut hdr, Grade::NONE);
    let ground = Vec3::new(2.5, 0.0, 2.5);
    let ([wr, _, wb], [pr, _, pb]) = (pixel(&a, &view, ground), pixel(&plain, &view, ground));
    assert!(
        i32::from(wr) - i32::from(wb) > i32::from(pr) - i32::from(pb) + 10,
        "the warm grade warms the ground: {:?} vs {:?}",
        pixel(&a, &view, ground),
        pixel(&plain, &view, ground)
    );
}

#[test]
fn ground_seen_between_a_trees_leaves_is_sunlit_from_where_the_sun_is() {
    const BIG: [u32; 2] = [480, 480];
    let mut off = Offscreen::new(BIG).unwrap();
    off.set_bloom(false);
    // An orthographic eye looking along the sunlight: whatever it sees
    // between the leaves, the sun reaches too, unless the cards' clear
    // margins cast shadow.
    let sun = Vec3::new(0.4, 1.0, 0.3);
    let crown = Vec3::new(0.0, 4.0, 0.0);
    let eye = crown + sun.normalize() * 40.0;
    let half = 4.0;
    let view = View {
        eye,
        view: glam::camera::rh::view::look_to_mat4(eye, -sun.normalize(), Vec3::Y),
        // Reversed depth, as the renderer draws: near maps to 1.
        proj: glam::camera::rh::proj::directx::orthographic(-half, half, -half, half, 100.0, 1.0),
    };
    let env = Environment {
        sun,
        // Red, so ground and leaves tell apart.
        ground: [0.8, 0.15, 0.1],
        fog: [200.0, 300.0],
        ..Environment::default()
    };
    let pine = Placed::new(Model::PineB, Vec3::ZERO, 0.0, Vec3::ONE);
    let mut draw = |models: &[Placed]| {
        off.render(
            &view,
            &SceneDraw {
                instances: &[],
                models,
                figures: &[],
                wedges: &[],
                env,
                seconds: 0.0,
            },
        )
    };
    let bare = draw(&[]);
    let with = draw(&[pine]);
    if let Some(dir) = std::env::var_os("LIGHTSEEK_DUMP") {
        engine::write_png(&std::path::Path::new(&dir).join("tree.png"), BIG, &with).unwrap();
    }
    let (mut leaves, mut ground, mut shaded) = (0, 0, 0);
    for (w, b) in with.chunks_exact(4).zip(bare.chunks_exact(4)) {
        // Bare ground, lit or shaded, is as red as this; bark and leaf
        // edges are not.
        let red = u32::from(w[1]).max(u32::from(w[2])) * 3 < u32::from(w[0]);
        if w[1] > w[0] {
            leaves += 1;
        } else if !red {
            continue;
        } else if i32::from(w[0]) < i32::from(b[0]) - 40 {
            shaded += 1;
        } else {
            ground += 1;
        }
    }
    assert!(leaves > 20_000, "the pine shows {leaves} pixels of needles");
    // Without the cutout in the shadow pass, the cards' clear margins
    // shade some 6000 pixels of what shows between the needles.
    assert!(
        shaded * 100 < leaves,
        "{shaded} pixels of ground seen between the needles are shaded, {ground} lit"
    );
}
