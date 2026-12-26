//! Bakes the player figures into the compact `assets/figures.bin` that
//! `lightrender::figure` reads.
//!
//! cargo run -p art --example bake_figures -- \
//!     UAL1_Standard.glb UAL1_Standard_RM.glb \
//!     "Universal Base Characters[Standard]" crates/art/assets/figures.bin
//!
//! The Quaternius Universal Animation Library supplies the clips: the
//! in-place file the poses, the root-motion (`_RM`) file how far each loop
//! travels. The Universal Base Characters kit supplies two bodies rigged to
//! the same 65 joints, their eyes and brows, and hairstyles bound to the
//! head, each moved onto the body's bind pose. `child` then gives both the
//! build of a six-year-old. All of a body's meshes share one texture atlas.
//! The skin and the hair are grey there, scaled so their mean is
//! `DYE_LUMA`, for the shader to tint; each vertex's `part` tells it which
//! tint, and whether the clothes painted over the body reach it (see
//! `figure::part`). Everything is scaled to `AVATAR_HEIGHT`, joints are
//! ordered parent before child, and each clip is sampled at `RATE` with
//! every locomotion loop starting where the left foot is furthest forward.
//! See `figure.rs` for the byte layout.
//!
//! `--beasts` bakes the animals instead: see `beasts`.

mod beasts;
mod child;

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

use glam::{Mat4, Quat, Vec3};
use gltf::animation::Interpolation;
use gltf::animation::util::ReadOutputs;
use gltf::{Gltf, Node, Primitive};
use lightrender::figure::part;

const RATE: f32 = 30.0;
const CLIPS: [&str; 5] = [
    "Idle_Loop",
    "Walk_Loop",
    "Jog_Fwd_Loop",
    "Sprint_Loop",
    "Jump_Loop",
];

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Each body's file in the kit and its light skin texture, the man's then
/// the woman's, in `figure::Character` order.
const BODIES: [(&str, &str); 2] = [
    (
        "Base Characters/Godot - UE/Superhero_Male_FullBody.gltf",
        "Base Characters/Textures/T_Superhero_Male_Ligh.png",
    ),
    (
        "Base Characters/Godot - UE/Superhero_Female_FullBody.gltf",
        "Base Characters/Textures/T_Superhero_Female_Light_BaseColor.png",
    ),
];

const HAIR_DIR: &str = "Hairstyles/Rigged to Head Bone/glTF (Godot -Unreal)";

/// Each body's hairstyles, in the order `Paint::hairdo` counts them.
const HAIRDOS: [[&str; part::HAIRDOS as usize]; 2] = [
    ["Hair_SimpleParted", "Hair_Buzzed", "Hair_Long"],
    ["Hair_Long", "Hair_Buns", "Hair_BuzzedFemale"],
];

/// The atlas's side in texels.
const ATLAS: u32 = 1024;

/// Where each texture goes in the atlas, by the file name the kit's
/// materials give it, the folder it is in, and whether the shader tints it.
/// "skin" is the body's own, from `BODIES`.
const TEXTURES: [(&str, &str, Region, Tint); 4] = [
    (
        "skin",
        "",
        Region {
            at: [0, 0],
            size: [768, 768],
            tiles: 1,
        },
        Tint::Each,
    ),
    (
        "T_Hair_1_BaseColor.png",
        HAIR_DIR,
        Region {
            at: [768, 0],
            size: [256, 256],
            tiles: 2,
        },
        Tint::Luma,
    ),
    (
        "T_Hair_2_BaseColor.png",
        HAIR_DIR,
        Region {
            at: [768, 256],
            size: [256, 256],
            tiles: 2,
        },
        Tint::Luma,
    ),
    (
        "T_Eye_Brown.png",
        "Base Characters/Godot - UE",
        Region {
            at: [768, 512],
            size: [256, 256],
            tiles: 2,
        },
        Tint::None,
    ),
];

/// How a texture is made ready for the shader's tint.
#[derive(Copy, Clone, PartialEq)]
enum Tint {
    /// Kept as it is.
    None,
    /// Grey, its mean luminance `DYE_LUMA`: the hair.
    Luma,
    /// Each channel scaled so the skin's mean is `DYE_LUMA`, so lips and
    /// cheeks keep their warmth under any skin tone.
    Each,
}

fn main() -> Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if let [flag, rest @ ..] = args.as_slice()
        && flag.as_os_str() == "--beasts"
    {
        return beasts::bake(rest);
    }
    let [in_place, root_motion, kit, out] = args.as_slice() else {
        return Err(USAGE.into());
    };
    let in_place = Gltf::from_slice(&std::fs::read(in_place)?)?;
    let root_motion = Gltf::from_slice(&std::fs::read(root_motion)?)?;

    let rig = Rig::read(&in_place)?;
    let mannequin = in_place
        .nodes()
        .find(|n| n.mesh().is_some() && n.skin().is_some())
        .ok_or("no skinned mesh")?;
    let whole: Vec<_> = mannequin
        .mesh()
        .ok_or("no mesh")?
        .primitives()
        .map(|p| (p, WHOLE, part::AS_IS))
        .collect();
    let scale = lightrender::AVATAR_HEIGHT / height(&read_mesh(&in_place, &rig, &whole, None)?.0);
    let mut clips = Vec::new();
    for name in CLIPS {
        let mut clip = rig.sample(&in_place, name)?;
        let travel = rig.travel(&root_motion, name)?;
        // The in-place file should not move its root, but make sure.
        for frame in &mut clip.frames {
            for &r in &rig.roots {
                frame[r].1.x = rig.rest[r].1.x;
                frame[r].1.z = rig.rest[r].1.z;
            }
        }
        if travel > 0.0 {
            clip.align(&rig, "foot_l", "foot_r")?;
        }
        println!(
            "{name}: {} frames over {:.3} s, {:.3} m per loop",
            clip.frames.len(),
            clip.duration,
            travel * scale
        );
        clips.push((name, clip, travel * scale));
    }

    let pelvis = rig.joint("pelvis")?;
    let mut bodies = Vec::new();
    for ((file, skin), hairdos) in BODIES.iter().zip(&HAIRDOS) {
        let path = kit.join(file);
        let doc = open(&path)?;
        let mut own = Rig::read(&doc)?;
        if own.names != rig.names || own.parents != rig.parents {
            return Err(format!("{} is not rigged like the clips", path.display()).into());
        }
        let mut atlas = Rgba::blank(ATLAS, ATLAS);
        for (name, dir, region, tint) in TEXTURES {
            let from = if name == "skin" {
                kit.join(skin)
            } else {
                kit.join(dir).join(name)
            };
            let tile = region.size.map(|s| s / region.tiles);
            let mut texture = resample(&decode_png(&std::fs::read(&from)?)?, tile);
            prepare(&mut texture, tint);
            for y in 0..region.tiles {
                for x in 0..region.tiles {
                    atlas.paste(
                        &texture,
                        [region.at[0] + x * tile[0], region.at[1] + y * tile[1]],
                    );
                }
            }
        }
        let (mut verts, mut indices) = read_body(&doc, &own)?;
        for (k, hairdo) in hairdos.iter().enumerate() {
            let hair = open(&kit.join(HAIR_DIR).join(format!("{hairdo}.gltf")))?;
            let theirs = Rig::read(&hair)?;
            if theirs.names != rig.names || theirs.parents != rig.parents {
                return Err(format!("{hairdo} is not rigged like the clips").into());
            }
            // A vertex bound to a joint in the hair's bind pose keeps its
            // place relative to that joint in the body's.
            let fit: Vec<Mat4> = own
                .inverse_bind
                .iter()
                .zip(&theirs.inverse_bind)
                .map(|(ours, theirs)| ours.inverse() * *theirs)
                .collect();
            let code = part::HAIR + u8::try_from(k)?;
            let (v, i) = read_mesh(&hair, &theirs, &tagged(&hair, code)?, Some(&fit))?;
            let base = u16::try_from(verts.len())?;
            verts.extend(v);
            for i in i {
                indices.push(base.checked_add(i).ok_or("over 65535 vertices")?);
            }
        }
        child::shape(&mut own, &mut verts, &indices)?;
        let own_scale = lightrender::AVATAR_HEIGHT / height(&verts);
        // Hips higher or lower than the clips' take longer or shorter strides.
        let stride =
            own.rest[pelvis].1.length() * own_scale / (rig.rest[pelvis].1.length() * scale);
        println!(
            "{}: {} vertices, {} triangles, stride x{stride:.3}",
            path.display(),
            verts.len(),
            indices.len() / 3,
        );
        for name in [
            "pelvis",
            "spine_03",
            "neck_01",
            "upperarm_l",
            "lowerarm_l",
            "hand_l",
            "thigh_l",
            "calf_l",
            "foot_l",
        ] {
            let at = own.inverse_bind[own.joint(name)?]
                .inverse()
                .w_axis
                .truncate()
                * own_scale;
            println!("  {name:<10} {:>6.3} {:>6.3} {:>6.3}", at.x, at.y, at.z);
        }
        let image = atlas.png()?;
        println!("  {} byte texture", image.len());
        bodies.push(Body {
            rig: own,
            mesh: (verts, indices),
            scale: own_scale,
            stride,
            image,
        });
    }

    let bytes = write(4, &rig, scale, &clips, &bodies)?;
    std::fs::write(out, &bytes)?;
    println!("{} joints, {} bytes", rig.names.len(), bytes.len());
    Ok(())
}

const USAGE: &str = "usage: bake_figures <UAL1_Standard.glb> <UAL1_Standard_RM.glb> <Universal Base Characters dir> <out.bin>";

/// The whole of a texture, for a mesh drawn over it as it is.
const WHOLE: Region = Region {
    at: [0, 0],
    size: [ATLAS, ATLAS],
    tiles: 1,
};

/// Where `name`'s texture lies in the atlas.
fn region(name: &str) -> Result<Region> {
    TEXTURES
        .iter()
        .find(|(n, ..)| *n == name)
        .map(|(_, _, r, _)| *r)
        .ok_or_else(|| format!("no place in the atlas for {name}").into())
}

/// Each skinned primitive of `doc`, in its texture's atlas region, every
/// vertex tagged `code`.
fn tagged(doc: &Gltf, code: u8) -> Result<Vec<(Primitive<'_>, Region, u8)>> {
    let mut out = Vec::new();
    for node in doc.nodes().filter(|n| n.skin().is_some()) {
        for prim in node
            .mesh()
            .ok_or("a skinned node with no mesh")?
            .primitives()
        {
            out.push((prim.clone(), region(&texture_name(&prim)?)?, code));
        }
    }
    Ok(out)
}

/// The file name of a primitive's base colour texture, or "skin" for the
/// body's own, which the kit gives in its dark tone.
fn texture_name(prim: &Primitive<'_>) -> Result<String> {
    let material = prim.material();
    if material
        .name()
        .is_some_and(|n| n.starts_with("MI_Superhero"))
    {
        return Ok("skin".into());
    }
    let image = material
        .pbr_metallic_roughness()
        .base_color_texture()
        .ok_or("a material with no base colour texture")?
        .texture()
        .source();
    let gltf::image::Source::Uri { uri, .. } = image.source() else {
        return Err("a texture not in its own file".into());
    };
    // The kit's body files name some copies `*_png.png`.
    Ok(uri.replace("_png.png", ".png"))
}

/// A body file's meshes as one: the body, its arms told apart, the brows
/// to take the hair's colour, the eyes as they are.
fn read_body(doc: &Gltf, rig: &Rig) -> Result<Mesh> {
    let mut parts = Vec::new();
    for (prim, region, _) in tagged(doc, part::AS_IS)? {
        let name = prim.material().name().unwrap_or("").to_string();
        let code = if name.starts_with("MI_Superhero") {
            part::BODY
        } else if name.starts_with("MI_Hair") {
            part::BROWS
        } else {
            part::AS_IS
        };
        parts.push((prim, region, code));
    }
    let (mut verts, indices) = read_mesh(doc, rig, &parts, None)?;
    let arm = rig.below(&["upperarm_l", "upperarm_r"])?;
    for v in verts.iter_mut().filter(|v| v.part == part::BODY) {
        let heaviest = (0..4).max_by_key(|&i| v.weights[i]).ok_or("no weights")?;
        if arm[usize::from(v.joints[heaviest])] {
            v.part = part::ARM;
        }
    }
    lean(&mut verts, &indices, rig, &LEAN_JOINTS, LEAN_ROUNDS)?;
    lean(&mut verts, &indices, rig, &SHOE_JOINTS, SHOE_ROUNDS)?;
    Ok((verts, indices))
}

/// The joints whose skin `lean` smooths: the trunk and the limbs, not the
/// face, hands, or feet, whose detail is features, not muscle.
const LEAN_JOINTS: [&str; 15] = [
    "pelvis",
    "spine_01",
    "spine_02",
    "spine_03",
    "clavicle_l",
    "clavicle_r",
    "upperarm_l",
    "upperarm_r",
    "lowerarm_l",
    "lowerarm_r",
    "thigh_l",
    "thigh_r",
    "calf_l",
    "calf_r",
    "neck_01",
];
/// The clothes are painted on, so a shoe is a foot smoothed until its toes
/// are gone.
const SHOE_JOINTS: [&str; 6] = [
    "foot_l",
    "foot_r",
    "ball_l",
    "ball_r",
    "ball_leaf_l",
    "ball_leaf_r",
];
const SHOE_ROUNDS: usize = 60;
/// Rounds of smoothing, each moving every point half way to the mean of
/// its neighbours: bulges sink and grooves fill, so the sculpted muscle
/// goes, and the limbs thin a little with it (`Paint::girth` gives that
/// back).
const LEAN_ROUNDS: usize = 10;
const LEAN_STEP: f32 = 0.5;

/// The kit's bodies are grown superheroes, every muscle cut into the
/// mesh. Smooths the skin `joints` carry, and gives it normals to match. Vertices split along a seam move
/// as one.
fn lean(
    verts: &mut [Vertex],
    indices: &[u16],
    rig: &Rig,
    joints: &[&str],
    rounds: usize,
) -> Result<()> {
    let mut soft = vec![false; rig.names.len()];
    for name in joints {
        soft[rig.joint(name)?] = true;
    }
    // One point per place, so a seam's copies move together.
    let mut point_of = Vec::with_capacity(verts.len());
    let mut points: Vec<Vec3> = Vec::new();
    let mut moves: Vec<bool> = Vec::new();
    let mut at: BTreeMap<[i32; 3], usize> = BTreeMap::new();
    for v in verts.iter() {
        let key = (v.pos * 1e5).round().as_ivec3().to_array();
        let p = *at.entry(key).or_insert_with(|| {
            points.push(v.pos);
            moves.push(true);
            points.len() - 1
        });
        let heaviest = (0..4).max_by_key(|&i| v.weights[i]).ok_or("no weights")?;
        let skin = matches!(v.part, part::BODY | part::ARM);
        moves[p] &= skin && soft[usize::from(v.joints[heaviest])];
        point_of.push(p);
    }
    let mut near: Vec<Vec<usize>> = vec![Vec::new(); points.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|k| point_of[usize::from(t[k])]);
        for (x, y) in [(a, b), (b, c), (c, a)] {
            if !near[x].contains(&y) {
                near[x].push(y);
            }
            if !near[y].contains(&x) {
                near[y].push(x);
            }
        }
    }
    for _ in 0..rounds {
        let was = points.clone();
        for (p, n) in near.iter().enumerate() {
            if moves[p] && !n.is_empty() {
                let mean = n.iter().map(|&q| was[q]).sum::<Vec3>() / n.len() as f32;
                points[p] += (mean - was[p]) * LEAN_STEP;
            }
        }
    }
    // Each point's normal from the faces round it, weighted by their area.
    let mut normals = vec![Vec3::ZERO; points.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|k| point_of[usize::from(t[k])]);
        let face = (points[b] - points[a]).cross(points[c] - points[a]);
        for p in [a, b, c] {
            normals[p] += face;
        }
    }
    for (v, &p) in verts.iter_mut().zip(&point_of) {
        if moves[p] {
            v.pos = points[p];
            v.normal = normals[p].normalize_or(v.normal);
        }
    }
    Ok(())
}

/// How much of the skin's drawn-on detail is kept: a grown face's make-up
/// and a muscle's shading fade into the skin round them.
const SKIN_DETAIL: f32 = 0.4;

/// Makes a texture ready for `tint`.
fn prepare(image: &mut Rgba, tint: Tint) {
    let texels = image.pixels.as_chunks::<4>().0.iter();
    match tint {
        Tint::None => {}
        Tint::Luma => {
            let n = texels.len().max(1) as f32;
            let mean = texels.map(|t| luma([t[0], t[1], t[2], 255])).sum::<f32>() / n;
            let k = DYE_LUMA / mean.max(1e-4);
            for t in image.pixels.as_chunks_mut::<4>().0 {
                let g = srgb(luma([t[0], t[1], t[2], 255]) * k);
                t[..3].copy_from_slice(&[g; 3]);
                t[3] = 255;
            }
        }
        Tint::Each => {
            // Skin is warm; the grey underwear and the gaps between the
            // texture's islands are not, and stay out of the mean.
            let skin: Vec<[f32; 3]> = texels
                .filter(|t| t[0] > t[2].saturating_add(30))
                .map(|t| [linear(t[0]), linear(t[1]), linear(t[2])])
                .collect();
            let n = skin.len().max(1) as f32;
            let mut k = [0.0; 3];
            for (c, k) in k.iter_mut().enumerate() {
                *k = DYE_LUMA / (skin.iter().map(|s| s[c]).sum::<f32>() / n).max(1e-4);
            }
            for t in image.pixels.as_chunks_mut::<4>().0 {
                for c in 0..3 {
                    let even = linear(t[c]) * k[c];
                    t[c] = srgb(DYE_LUMA + (even - DYE_LUMA) * SKIN_DETAIL);
                }
                t[3] = 255;
            }
        }
    }
}

/// One body: its own rest pose and bind, its mesh, and its texture.
struct Body {
    rig: Rig,
    mesh: Mesh,
    scale: f32,
    stride: f32,
    image: Vec<u8>,
}

/// The top of the bind pose.
fn height(verts: &[Vertex]) -> f32 {
    verts.iter().map(|v| v.pos.y).fold(f32::MIN, f32::max)
}

/// Linear luminance every dyed region is scaled to, so the shader turns a
/// dyed texel into the player's colour at `luma / DYE_LUMA`. It matches
/// `DYE_LUMA` in `shader.wgsl`.
const DYE_LUMA: f32 = 0.05;

/// A rectangle of the atlas, in texels.
#[derive(Copy, Clone)]
struct Region {
    at: [u32; 2],
    size: [u32; 2],
    /// How many times the texture repeats across it each way, for meshes
    /// whose coordinates run past 1 over a texture that tiles.
    tiles: u32,
}

/// A glTF file, its one buffer read into `blob` as a GLB's would be.
fn open(path: &Path) -> Result<Gltf> {
    let mut doc = Gltf::from_slice(&std::fs::read(path)?)?;
    if doc.blob.is_none() {
        let mut buffers = doc.buffers();
        let (Some(only), None) = (buffers.next(), buffers.next()) else {
            return Err(format!("{}: not one buffer", path.display()).into());
        };
        let gltf::buffer::Source::Uri(uri) = only.source() else {
            return Err(format!("{}: no buffer file", path.display()).into());
        };
        let bin = path.with_file_name(uri);
        doc.blob = Some(std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?);
    }
    Ok(doc)
}

/// An sRGB image, four bytes a texel.
#[derive(Clone)]
struct Rgba {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Rgba {
    fn blank(width: u32, height: u32) -> Rgba {
        Rgba {
            width,
            height,
            pixels: vec![0; (width * height * 4) as usize],
        }
    }

    fn texel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    fn paste(&mut self, part: &Rgba, at: [u32; 2]) {
        for y in 0..part.height {
            let from = (y * part.width * 4) as usize;
            let to = (((at[1] + y) * self.width + at[0]) * 4) as usize;
            let row = (part.width * 4) as usize;
            self.pixels[to..to + row].copy_from_slice(&part.pixels[from..from + row]);
        }
    }

    fn png(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::High);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.pixels)?;
        writer.finish()?;
        Ok(out)
    }
}

fn decode_png(bytes: &[u8]) -> Result<Rgba> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("an image too large")?];
    let info = reader.next_frame(&mut buf)?;
    let texels = (info.width * info.height) as usize;
    let pixels = match info.color_type {
        png::ColorType::Rgba => buf[..texels * 4].to_vec(),
        png::ColorType::Rgb => buf[..texels * 3]
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::Grayscale => buf[..texels].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..texels * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        other => return Err(format!("a {other:?} texture").into()),
    };
    Ok(Rgba {
        width: info.width,
        height: info.height,
        pixels,
    })
}

/// `image` scaled to `size`, each texel the average of the area it covers.
fn resample(image: &Rgba, size: [u32; 2]) -> Rgba {
    // One axis at a time: each output texel weighs the input texels its
    // span overlaps by how much of them it covers.
    fn axis(from: u32, to: u32) -> Vec<Vec<(u32, f32)>> {
        let step = from as f32 / to as f32;
        (0..to)
            .map(|o| {
                let (a, b) = (o as f32 * step, (o + 1) as f32 * step);
                (a.floor() as u32..(b.ceil() as u32).min(from))
                    .map(|i| {
                        let cover = (b.min(i as f32 + 1.0) - a.max(i as f32)) / step;
                        (i, cover)
                    })
                    .collect()
            })
            .collect()
    }
    let (xs, ys) = (axis(image.width, size[0]), axis(image.height, size[1]));
    let mut pixels = Vec::with_capacity((size[0] * size[1] * 4) as usize);
    for row in &ys {
        for col in &xs {
            let mut sum = [0.0f32; 4];
            for &(y, wy) in row {
                for &(x, wx) in col {
                    let t = image.texel(x, y);
                    for c in 0..4 {
                        sum[c] += f32::from(t[c]) * wx * wy;
                    }
                }
            }
            pixels.extend(sum.map(|s| s.round().clamp(0.0, 255.0) as u8));
        }
    }
    Rgba {
        width: size[0],
        height: size[1],
        pixels,
    }
}

fn linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

fn luma(t: [u8; 4]) -> f32 {
    0.2126 * linear(t[0]) + 0.7152 * linear(t[1]) + 0.0722 * linear(t[2])
}

/// The skinned skeleton in parent-before-child order.
#[derive(Clone)]
struct Rig {
    names: Vec<String>,
    /// glTF node index of each joint.
    nodes: Vec<usize>,
    parents: Vec<Option<usize>>,
    /// Joints with no joint above them.
    roots: Vec<usize>,
    /// Each root's non-joint ancestors, folded into its local transform.
    prefix: Vec<Mat4>,
    /// Rest local rotation and translation.
    rest: Vec<(Quat, Vec3)>,
    inverse_bind: Vec<Mat4>,
    /// From the skin's joint index to ours.
    from_skin: Vec<usize>,
}

impl Rig {
    fn read(doc: &Gltf) -> Result<Rig> {
        let skin = doc.skins().next().ok_or("no skin")?;
        let skin_nodes: Vec<usize> = skin.joints().map(|n| n.index()).collect();
        let mut parent_node = BTreeMap::new();
        for n in doc.nodes() {
            for c in n.children() {
                parent_node.insert(c.index(), n.index());
            }
        }
        let scene = doc
            .default_scene()
            .or_else(|| doc.scenes().next())
            .ok_or("no scene")?;
        let mut order = Vec::new();
        fn visit(n: Node<'_>, joints: &[usize], order: &mut Vec<usize>) {
            if joints.contains(&n.index()) {
                order.push(n.index());
            }
            for c in n.children() {
                visit(c, joints, order);
            }
        }
        for n in scene.nodes() {
            visit(n, &skin_nodes, &mut order);
        }
        if order.len() != skin_nodes.len() {
            return Err("some joints are not in the scene".into());
        }
        let node = |i: usize| doc.nodes().nth(i).ok_or("bad node index");
        let mut names = Vec::new();
        let mut parents = Vec::new();
        let mut roots = Vec::new();
        let mut prefix = Vec::new();
        let mut rest = Vec::new();
        for (j, &n) in order.iter().enumerate() {
            names.push(node(n)?.name().unwrap_or("").to_string());
            let joint_parent = parent_node
                .get(&n)
                .and_then(|p| order.iter().position(|o| o == p));
            parents.push(joint_parent);
            let mut above = Mat4::IDENTITY;
            if joint_parent.is_none() {
                roots.push(j);
                let mut at = parent_node.get(&n).copied();
                while let Some(p) = at {
                    above = Mat4::from_cols_array_2d(&node(p)?.transform().matrix()) * above;
                    at = parent_node.get(&p).copied();
                }
            }
            prefix.push(above);
            let (t, r, _) = node(n)?.transform().decomposed();
            rest.push(fold(above, Quat::from_array(r), Vec3::from_array(t)));
        }
        let ibm: Vec<Mat4> = skin
            .reader(|b| blob(doc, b))
            .read_inverse_bind_matrices()
            .ok_or("no inverse bind matrices")?
            .map(|m| Mat4::from_cols_array_2d(&m))
            .collect();
        let from_skin: Vec<usize> = skin_nodes
            .iter()
            .map(|n| order.iter().position(|o| o == n).ok_or("joint lost"))
            .collect::<std::result::Result<_, _>>()?;
        let mut inverse_bind = vec![Mat4::IDENTITY; order.len()];
        for (s, &j) in from_skin.iter().enumerate() {
            inverse_bind[j] = *ibm.get(s).ok_or("too few inverse bind matrices")?;
        }
        Ok(Rig {
            names,
            nodes: order,
            parents,
            roots,
            prefix,
            rest,
            inverse_bind,
            from_skin,
        })
    }

    /// Per joint, whether it is one of `roots` or below one.
    fn below(&self, roots: &[&str]) -> Result<Vec<bool>> {
        let mut out = vec![false; self.names.len()];
        for r in roots {
            out[self.joint(r)?] = true;
        }
        // Parents come before children.
        for j in 0..out.len() {
            if let Some(p) = self.parents[j] {
                out[j] |= out[p];
            }
        }
        Ok(out)
    }

    fn joint(&self, name: &str) -> Result<usize> {
        self.names
            .iter()
            .position(|n| n == name)
            .ok_or_else(|| format!("no joint {name}").into())
    }

    /// Clip `name` sampled at `RATE`, the last frame repeating the first.
    fn sample(&self, doc: &Gltf, name: &str) -> Result<Clip> {
        let anim = doc
            .animations()
            .find(|a| a.name() == Some(name))
            .ok_or_else(|| format!("no clip {name}"))?;
        let mut rot: Vec<Option<Track<Quat>>> = (0..self.nodes.len()).map(|_| None).collect();
        let mut pos: Vec<Option<Track<Vec3>>> = (0..self.nodes.len()).map(|_| None).collect();
        let mut duration = 0.0f32;
        for ch in anim.channels() {
            let Some(j) = self
                .nodes
                .iter()
                .position(|&n| n == ch.target().node().index())
            else {
                continue;
            };
            let step = match ch.sampler().interpolation() {
                Interpolation::Linear => false,
                Interpolation::Step => true,
                Interpolation::CubicSpline => return Err("cubic spline clips".into()),
            };
            let reader = ch.reader(|b| blob(doc, b));
            let times: Vec<f32> = reader.read_inputs().ok_or("no key times")?.collect();
            duration = duration.max(times.last().copied().unwrap_or(0.0));
            match reader.read_outputs().ok_or("no key values")? {
                ReadOutputs::Rotations(r) => {
                    let values = r.into_f32().map(Quat::from_array).collect();
                    rot[j] = Some(Track {
                        times,
                        values,
                        step,
                    });
                }
                ReadOutputs::Translations(t) => {
                    let values = t.map(Vec3::from_array).collect();
                    pos[j] = Some(Track {
                        times,
                        values,
                        step,
                    });
                }
                ReadOutputs::Scales(s) => {
                    let off = s.flatten().map(|v| (v - 1.0).abs()).fold(0.0f32, f32::max);
                    if off > 1e-3 {
                        return Err(format!(
                            "{name} scales joint {} by up to {off}",
                            self.names[j]
                        )
                        .into());
                    }
                }
                ReadOutputs::MorphTargetWeights(_) => {}
            }
        }
        let n = (duration * RATE).round().max(1.0) as usize;
        let frames = (0..=n)
            .map(|i| {
                let t = (i as f32 / RATE).min(duration);
                (0..self.nodes.len())
                    .map(|j| {
                        let (r0, t0) = self.local_rest(j);
                        let r = rot[j].as_ref().map_or(r0, |k| k.at(t, Quat::slerp));
                        let p = pos[j].as_ref().map_or(t0, |k| k.at(t, Vec3::lerp));
                        fold(self.prefix[j], r, p)
                    })
                    .collect()
            })
            .collect();
        Ok(Clip {
            duration: n as f32 / RATE,
            frames,
        })
    }

    /// The rest pose before folding in `prefix`.
    fn local_rest(&self, j: usize) -> (Quat, Vec3) {
        let (r, t) = self.rest[j];
        let m = self.prefix[j].inverse() * Mat4::from_rotation_translation(r, t);
        let (_, r, t) = m.to_scale_rotation_translation();
        (r, t)
    }

    /// How far clip `name` carries its root over a loop, in source units,
    /// and only if that is forward along +Z.
    fn travel(&self, doc: &Gltf, name: &str) -> Result<f32> {
        let clip = self.sample(doc, name)?;
        let (Some(first), Some(last)) = (clip.frames.first(), clip.frames.last()) else {
            return Err("empty clip".into());
        };
        let &root = self.roots.first().ok_or("no root")?;
        let d = last[root].1 - first[root].1;
        let flat = Vec3::new(d.x, 0.0, d.z);
        if flat.length() < 1e-3 {
            return Ok(0.0);
        }
        if flat.z < 0.95 * flat.length() {
            return Err(format!("{name} travels {flat}, not toward +Z").into());
        }
        Ok(flat.length())
    }

    /// World transforms of `frame`.
    fn world(&self, frame: &[(Quat, Vec3)]) -> Vec<Mat4> {
        let mut world: Vec<Mat4> = Vec::with_capacity(frame.len());
        for (j, &(r, t)) in frame.iter().enumerate() {
            let local = Mat4::from_rotation_translation(r, t);
            let w = self.parents[j]
                .and_then(|p| world.get(p))
                .map_or(local, |p| *p * local);
            world.push(w);
        }
        world
    }
}

/// `prefix` times a local rotation and translation, as a rotation and
/// translation again.
fn fold(prefix: Mat4, r: Quat, t: Vec3) -> (Quat, Vec3) {
    let (_, r, t) =
        (prefix * Mat4::from_rotation_translation(r, t)).to_scale_rotation_translation();
    (r, t)
}

struct Track<T> {
    times: Vec<f32>,
    values: Vec<T>,
    step: bool,
}

impl<T: Copy> Track<T> {
    fn at(&self, t: f32, lerp: impl Fn(T, T, f32) -> T) -> T {
        let i = self.times.partition_point(|&k| k <= t);
        let last = self.values.len().saturating_sub(1);
        let (a, b) = (i.saturating_sub(1).min(last), i.min(last));
        let (ta, tb) = (self.times[a], self.times[b]);
        if self.step || a == b || tb <= ta {
            return self.values[a];
        }
        lerp(self.values[a], self.values[b], (t - ta) / (tb - ta))
    }
}

struct Clip {
    duration: f32,
    /// Per frame, per joint: local rotation and translation.
    frames: Vec<Vec<(Quat, Vec3)>>,
}

impl Clip {
    /// Rotates the loop so it starts with the left foot furthest ahead of
    /// the right, so every locomotion clip blends in step.
    fn align(&mut self, rig: &Rig, left: &str, right: &str) -> Result<()> {
        let (l, r) = (rig.joint(left)?, rig.joint(right)?);
        let lead: Vec<f32> = self
            .frames
            .iter()
            .map(|f| {
                let w = rig.world(f);
                (w[l].w_axis - w[r].w_axis).z
            })
            .collect();
        let loop_len = self.frames.len() - 1;
        let start = (0..loop_len)
            .max_by(|&a, &b| lead[a].total_cmp(&lead[b]))
            .ok_or("empty clip")?;
        self.frames.truncate(loop_len);
        self.frames.rotate_left(start);
        let first = self.frames[0].clone();
        self.frames.push(first);
        Ok(())
    }
}

/// Welded vertices and their triangles.
type Mesh = (Vec<Vertex>, Vec<u16>);

#[derive(Clone)]
struct Vertex {
    pos: Vec3,
    normal: Vec3,
    uv: [f32; 2],
    joints: [u8; 4],
    weights: [u8; 4],
    /// What it is part of: see `figure::part`.
    part: u8,
}

/// Every vertex of the skinned primitives `parts`, welded, and their
/// triangles, each part's texture coordinates moved into its atlas region
/// and its vertices tagged with its part code.
/// With `fit`, each vertex moves as the blend of its joints' `fit`.
fn read_mesh(
    doc: &Gltf,
    rig: &Rig,
    parts: &[(Primitive<'_>, Region, u8)],
    fit: Option<&[Mat4]>,
) -> Result<Mesh> {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let mut seen: BTreeMap<Vec<u8>, u16> = BTreeMap::new();
    for (prim, region, code) in parts {
        let reader = prim.reader(|b| blob(doc, b));
        let pos: Vec<[f32; 3]> = reader.read_positions().ok_or("no positions")?.collect();
        let nrm: Vec<[f32; 3]> = reader.read_normals().ok_or("no normals")?.collect();
        let uvs: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
            Some(t) => t.into_f32().collect(),
            None => vec![[0.0; 2]; pos.len()],
        };
        let (lo, hi) = uvs
            .iter()
            .flatten()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &c| (lo.min(c), hi.max(c)));
        let tiles = region.tiles as f32;
        if lo < 0.0 || hi > tiles {
            let what = prim.material().name().unwrap_or("?").to_string();
            return Err(format!(
                "{what}: texture coordinates from {lo} to {hi}, outside [0, {tiles}]"
            )
            .into());
        }
        let place = |[u, v]: [f32; 2]| {
            let s = ATLAS as f32;
            [
                (region.at[0] as f32 + u / tiles * region.size[0] as f32) / s,
                (region.at[1] as f32 + v / tiles * region.size[1] as f32) / s,
            ]
        };
        let jts: Vec<[u16; 4]> = reader
            .read_joints(0)
            .ok_or("no joints")?
            .into_u16()
            .collect();
        let wts: Vec<[f32; 4]> = reader
            .read_weights(0)
            .ok_or("no weights")?
            .into_f32()
            .collect();
        let mut local = Vec::with_capacity(pos.len());
        for i in 0..pos.len() {
            let mut joints = [0u8; 4];
            for (o, &s) in joints.iter_mut().zip(&jts[i]) {
                let j = *rig
                    .from_skin
                    .get(usize::from(s))
                    .ok_or("joint index out of range")?;
                *o = u8::try_from(j)?;
            }
            let (mut p, mut n) = (Vec3::from_array(pos[i]), Vec3::from_array(nrm[i]));
            if let Some(fit) = fit {
                let sum: f32 = wts[i].iter().sum();
                let blend = joints
                    .iter()
                    .zip(wts[i])
                    .map(|(&j, w)| fit[usize::from(j)] * (w / sum))
                    .fold(Mat4::ZERO, |a, m| a + m);
                p = blend.transform_point3(p);
                n = blend.transform_vector3(n);
            }
            let v = Vertex {
                pos: p,
                normal: n.normalize_or(Vec3::Y),
                joints,
                uv: place(uvs[i]),
                weights: quantise_weights(wts[i])?,
                part: *code,
            };
            let key = vertex_bytes(&v, 1.0);
            let at = match seen.get(&key) {
                Some(&at) => at,
                None => {
                    let at = u16::try_from(verts.len())?;
                    seen.insert(key, at);
                    verts.push(v);
                    at
                }
            };
            local.push(at);
        }
        for i in reader.read_indices().ok_or("no indices")?.into_u32() {
            indices.push(*local.get(i as usize).ok_or("index out of range")?);
        }
    }
    Ok((verts, indices))
}

/// Weights as bytes summing to exactly 255.
fn quantise_weights(w: [f32; 4]) -> Result<[u8; 4]> {
    let sum: f32 = w.iter().sum();
    if sum <= 0.0 {
        return Err("a vertex with no weight".into());
    }
    let mut q = w.map(|x| (x / sum * 255.0).round().clamp(0.0, 255.0) as i32);
    let heaviest = (0..4).max_by_key(|&i| q[i]).ok_or("no weights")?;
    q[heaviest] += 255 - q.iter().sum::<i32>();
    Ok(q.map(|x| x.clamp(0, 255) as u8))
}

fn vertex_bytes(v: &Vertex, scale: f32) -> Vec<u8> {
    let mut b = Vec::with_capacity(28);
    for c in (v.pos * scale).to_array() {
        b.extend(c.to_le_bytes());
    }
    for c in v.normal.to_array() {
        b.push(((c * 127.0).round() as i8) as u8);
    }
    b.push(v.part);
    for c in v.uv {
        b.extend(((c * 65535.0).round() as u16).to_le_bytes());
    }
    b.extend(v.joints);
    b.extend(v.weights);
    b
}

/// A buffer's bytes: a GLB's binary chunk, or the one file `open` read
/// for a .gltf.
fn blob<'a>(doc: &'a Gltf, _: gltf::Buffer<'_>) -> Option<&'a [u8]> {
    doc.blob.as_deref()
}

/// An LSFG file of `version`: one mesh per body.
fn write(
    version: u32,
    rig: &Rig,
    scale: f32,
    clips: &[(&str, Clip, f32)],
    bodies: &[Body],
) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    b.extend(b"LSFG");
    b.extend(version.to_le_bytes());
    b.extend(u16::try_from(rig.names.len())?.to_le_bytes());
    for j in 0..rig.names.len() {
        name(&mut b, &rig.names[j])?;
        b.push(rig.parents[j].map_or(Ok(u8::MAX), u8::try_from)?);
        rest(&mut b, rig.rest[j], scale);
    }
    b.push(u8::try_from(clips.len())?);
    for (clip_name, clip, travel) in clips {
        name(&mut b, clip_name)?;
        b.extend(clip.duration.to_le_bytes());
        b.extend(travel.to_le_bytes());
        b.extend(u16::try_from(clip.frames.len())?.to_le_bytes());
        let first = clip.frames.first().ok_or("empty clip")?;
        let moves: Vec<bool> = (0..rig.names.len())
            .map(|j| {
                clip.frames
                    .iter()
                    .any(|f| f[j].1.distance(first[j].1) > 1e-5)
            })
            .collect();
        b.extend(moves.iter().map(|&m| u8::from(m)));
        for frame in &clip.frames {
            for &(r, _) in frame {
                // One hemisphere, so neighbouring frames never flip sign.
                let r = if r.w < 0.0 { -r } else { r };
                for c in r.normalize().to_array() {
                    b.extend(((c * 32767.0).round() as i16).to_le_bytes());
                }
            }
        }
        for (j, &m) in moves.iter().enumerate() {
            let frames = if m {
                &clip.frames[..]
            } else {
                &clip.frames[..1]
            };
            for f in frames {
                for c in (f[j].1 * scale).to_array() {
                    b.extend(c.to_le_bytes());
                }
            }
        }
    }
    b.push(u8::try_from(bodies.len())?);
    for body in bodies {
        b.extend(body.stride.to_le_bytes());
        for j in 0..rig.names.len() {
            rest(&mut b, body.rig.rest[j], body.scale);
            let mut ibm = body.rig.inverse_bind[j];
            ibm.w_axis = (ibm.w_axis.truncate() * body.scale).extend(1.0);
            for row in 0..3 {
                for c in ibm.row(row).to_array() {
                    b.extend(c.to_le_bytes());
                }
            }
        }
        let (verts, indices) = &body.mesh;
        b.extend(u32::try_from(verts.len())?.to_le_bytes());
        for v in verts {
            b.extend(vertex_bytes(v, body.scale));
        }
        b.extend(u32::try_from(indices.len())?.to_le_bytes());
        for i in indices {
            b.extend(i.to_le_bytes());
        }
        b.extend(u32::try_from(body.image.len())?.to_le_bytes());
        b.extend(&body.image);
    }
    Ok(b)
}

/// A rest rotation and translation, the translation scaled.
fn rest(b: &mut Vec<u8>, (r, t): (Quat, Vec3), scale: f32) {
    for c in r.normalize().to_array() {
        b.extend(c.to_le_bytes());
    }
    for c in (t * scale).to_array() {
        b.extend(c.to_le_bytes());
    }
}

fn name(b: &mut Vec<u8>, s: &str) -> Result<()> {
    b.push(u8::try_from(s.len())?);
    b.extend(s.as_bytes());
    Ok(())
}
