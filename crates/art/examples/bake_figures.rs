//! Bakes the player figures into the compact `assets/figures.bin` that
//! `lightrender::figure` reads.
//!
//! cargo run -p art --example bake_figures -- \
//!     UAL1_Standard.glb UAL1_Standard_RM.glb Elf_Male.glb Elf_Female.glb \
//!     crates/art/assets/elves.bin
//!
//! The Quaternius Universal Animation Library supplies the clips: the
//! in-place file the poses, the root-motion (`_RM`) file how far each loop
//! travels. Each character file after them, from the Fantasy Races kit,
//! supplies a body, hair, and eyes rigged to the same 65 joints. They become
//! one mesh over one texture atlas, whose alpha marks what takes the
//! player's colour: the underwear and the hair. Everything is scaled to `AVATAR_HEIGHT`, joints
//! are ordered parent before child, and each clip is sampled at `RATE` with
//! every locomotion loop starting where the left foot is furthest forward.
//! See `figure.rs` for the byte layout.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;

use glam::{Mat4, Quat, Vec3};
use gltf::animation::Interpolation;
use gltf::animation::util::ReadOutputs;
use gltf::{Gltf, Node};

const RATE: f32 = 30.0;
const CLIPS: [&str; 5] = [
    "Idle_Loop",
    "Walk_Loop",
    "Jog_Fwd_Loop",
    "Sprint_Loop",
    "Jump_Loop",
];

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if let [flag, rest @ ..] = args.as_slice()
        && flag.as_os_str() == "--beasts"
    {
        return beasts(rest);
    }
    let [in_place, root_motion, characters @ .., out] = args.as_slice() else {
        return Err(USAGE.into());
    };
    if characters.is_empty() {
        return Err(USAGE.into());
    }
    let in_place = Gltf::from_slice(&std::fs::read(in_place)?)?;
    let root_motion = Gltf::from_slice(&std::fs::read(root_motion)?)?;

    let rig = Rig::read(&in_place)?;
    let mannequin = in_place
        .nodes()
        .find(|n| n.mesh().is_some() && n.skin().is_some())
        .ok_or("no skinned mesh")?;
    let scale =
        lightrender::AVATAR_HEIGHT / height(&read_mesh(&in_place, &rig, &[(mannequin, WHOLE)])?.0);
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
    for path in characters {
        let doc = Gltf::from_slice(&std::fs::read(path)?)?;
        let own = Rig::read(&doc)?;
        if own.names != rig.names || own.parents != rig.parents {
            return Err(format!("{} is not rigged like the clips", path.display()).into());
        }
        let (mesh, image) = read_character(&doc, &own)?;
        let own_scale = lightrender::AVATAR_HEIGHT / height(&mesh.0);
        // Hips higher or lower than the clips' take longer or shorter strides.
        let stride =
            own.rest[pelvis].1.length() * own_scale / (rig.rest[pelvis].1.length() * scale);
        println!(
            "{}: {} vertices, {} triangles, {} byte texture, stride x{stride:.3}",
            path.display(),
            mesh.0.len(),
            mesh.1.len() / 3,
            image.len()
        );
        bodies.push(Body {
            rig: own,
            mesh,
            scale: own_scale,
            stride,
            image,
        });
    }

    let bytes = write(&rig, scale, &clips, &bodies)?;
    std::fs::write(out, &bytes)?;
    println!("{} joints, {} bytes", rig.names.len(), bytes.len());
    Ok(())
}

const USAGE: &str = "usage: bake_figures <UAL1_Standard.glb> <UAL1_Standard_RM.glb> <Elf_Male.glb> <Elf_Female.glb> <out.bin>";

/// The top of the bind pose.
fn height(verts: &[Vertex]) -> f32 {
    verts.iter().map(|v| v.pos.y).fold(f32::MIN, f32::max)
}

/// The atlas's side in texels.
const ATLAS: u32 = 1024;

/// Linear luminance every dyed region is scaled to, so the shader turns a
/// dyed texel into the player's colour at `luma / DYE_LUMA`. It matches
/// `DYE_LUMA` in `shader.wgsl`.
const DYE_LUMA: f32 = 0.05;

/// A rectangle of the atlas, in texels.
#[derive(Copy, Clone)]
struct Region {
    at: [u32; 2],
    size: [u32; 2],
}

/// The whole of a texture, for a mesh drawn over it as it is.
const WHOLE: Region = Region {
    at: [0, 0],
    size: [ATLAS, ATLAS],
};

#[derive(Copy, Clone, PartialEq)]
enum Dye {
    /// Keeps its own colour.
    None,
    /// The dark brown underwear on a body texture.
    Underwear,
    /// All of it.
    Whole,
}

/// The parts of a Fantasy Races character, found by the end of their mesh
/// node's name, and where each goes in the atlas. Anything else, such as
/// the horns, is left out.
const PARTS: [(&str, Region, Dye); 3] = [
    (
        "_Body",
        Region {
            at: [0, 0],
            size: [ATLAS, ATLAS * 3 / 4],
        },
        Dye::Underwear,
    ),
    (
        "_Hair",
        Region {
            at: [0, ATLAS * 3 / 4],
            size: [ATLAS / 2, ATLAS / 4],
        },
        Dye::Whole,
    ),
    (
        "_Eyes",
        Region {
            at: [ATLAS / 2, ATLAS * 3 / 4],
            size: [ATLAS / 4, ATLAS / 4],
        },
        Dye::None,
    ),
];

/// A character's parts as one mesh over one atlas, and the atlas as PNG.
fn read_character(doc: &Gltf, rig: &Rig) -> Result<(Mesh, Vec<u8>)> {
    let mut atlas = Rgba {
        width: ATLAS,
        height: ATLAS,
        pixels: vec![0; (ATLAS * ATLAS * 4) as usize],
    };
    let mut parts = Vec::new();
    for (suffix, region, dye) in PARTS {
        let node = doc
            .nodes()
            .find(|n| n.skin().is_some() && n.name().is_some_and(|m| m.ends_with(suffix)))
            .ok_or_else(|| format!("no mesh named *{suffix}"))?;
        let mesh = node.mesh().ok_or("a part with no mesh")?;
        let prim = mesh.primitives().next().ok_or("a part with no primitive")?;
        let texture = prim
            .material()
            .pbr_metallic_roughness()
            .base_color_texture()
            .ok_or_else(|| format!("*{suffix} has no base colour texture"))?
            .texture()
            .source();
        let mut part = resample(&decode_png(embedded(doc, texture)?)?, region.size);
        mark_dye(&mut part, dye);
        atlas.paste(&part, region.at);
        parts.push((node, region));
    }
    Ok((read_mesh(doc, rig, &parts)?, atlas.png()?))
}

/// The bytes of an image stored in the GLB's binary chunk.
fn embedded<'a>(doc: &'a Gltf, image: gltf::Image<'_>) -> Result<&'a [u8]> {
    let gltf::image::Source::View { view, mime_type } = image.source() else {
        return Err("the texture is not embedded".into());
    };
    if mime_type != "image/png" {
        return Err(format!("a {mime_type} texture, not PNG").into());
    }
    let bin = doc.blob.as_deref().ok_or("no binary chunk")?;
    Ok(bin
        .get(view.offset()..view.offset() + view.length())
        .ok_or("texture out of range")?)
}

/// An sRGB image, four bytes a texel.
struct Rgba {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Rgba {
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

/// Whether a body texel is the underwear's dark brown rather than skin:
/// darker than any skin, and still a warm brown rather than a shadow.
fn underwear(t: [u8; 4]) -> bool {
    let [r, g, b, _] = t.map(f32::from);
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    let saturation = (hi - lo) / hi.max(1.0);
    hi < 120.0 && saturation > 0.5 && r >= g && g >= b
}

/// Sets alpha to 255 where `dye` takes the player's colour and 0 elsewhere,
/// and scales the dyed texels so their mean luminance is `DYE_LUMA`.
fn mark_dye(image: &mut Rgba, dye: Dye) {
    let mut dyed = Vec::new();
    for (i, t) in image.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let texel = [t[0], t[1], t[2], t[3]];
        let on = match dye {
            Dye::None => false,
            Dye::Underwear => underwear(texel),
            Dye::Whole => true,
        };
        t[3] = if on { 255 } else { 0 };
        if on {
            dyed.push(i);
        }
    }
    if dyed.is_empty() {
        return;
    }
    let texel = |p: &[u8], i: usize| [p[i * 4], p[i * 4 + 1], p[i * 4 + 2], p[i * 4 + 3]];
    let mean = dyed
        .iter()
        .map(|&i| luma(texel(&image.pixels, i)))
        .sum::<f32>()
        / dyed.len() as f32;
    let k = DYE_LUMA / mean.max(1e-4);
    for &i in &dyed {
        for c in 0..3 {
            let v = &mut image.pixels[i * 4 + c];
            *v = srgb(linear(*v) * k);
        }
    }
    println!(
        "  dyed {} of {} texels, mean luminance {mean:.3}",
        dyed.len(),
        image.pixels.len() / 4
    );
}

/// One character: its own rest pose and bind, mesh, and texture.
struct Body {
    rig: Rig,
    mesh: Mesh,
    scale: f32,
    stride: f32,
    image: Vec<u8>,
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

struct Vertex {
    pos: Vec3,
    normal: Vec3,
    uv: [f32; 2],
    joints: [u8; 4],
    weights: [u8; 4],
}

/// Every vertex of the skinned meshes `parts` names, welded, and their
/// triangles, each part's texture coordinates moved into its atlas region.
fn read_mesh(doc: &Gltf, rig: &Rig, parts: &[(Node<'_>, Region)]) -> Result<Mesh> {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let mut seen: BTreeMap<Vec<u8>, u16> = BTreeMap::new();
    for (node, region) in parts {
        let mesh = node.mesh().ok_or("no mesh")?;
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| blob(doc, b));
            let pos: Vec<[f32; 3]> = reader.read_positions().ok_or("no positions")?.collect();
            let nrm: Vec<[f32; 3]> = reader.read_normals().ok_or("no normals")?.collect();
            let uvs: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
                Some(t) => t.into_f32().collect(),
                None => vec![[0.0; 2]; pos.len()],
            };
            if uvs.iter().flatten().any(|c| !(0.0..=1.0).contains(c)) {
                return Err("texture coordinates outside [0, 1]".into());
            }
            let place = |[u, v]: [f32; 2]| {
                let s = ATLAS as f32;
                [
                    (region.at[0] as f32 + u * region.size[0] as f32) / s,
                    (region.at[1] as f32 + v * region.size[1] as f32) / s,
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
                let v = Vertex {
                    pos: Vec3::from_array(pos[i]),
                    normal: Vec3::from_array(nrm[i]).normalize_or(Vec3::Y),
                    joints,
                    uv: place(uvs[i]),
                    weights: quantise_weights(wts[i])?,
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
    b.push(0);
    for c in v.uv {
        b.extend(((c * 65535.0).round() as u16).to_le_bytes());
    }
    b.extend(v.joints);
    b.extend(v.weights);
    b
}

fn blob<'a>(doc: &'a Gltf, b: gltf::Buffer<'_>) -> Option<&'a [u8]> {
    match b.source() {
        gltf::buffer::Source::Bin => doc.blob.as_deref(),
        gltf::buffer::Source::Uri(_) => None,
    }
}

fn write(rig: &Rig, scale: f32, clips: &[(&str, Clip, f32)], bodies: &[Body]) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    b.extend(b"LSFG");
    b.extend(2u32.to_le_bytes());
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

/// The clips a beast plays, in `lightrender::figure`'s order: idle, walk, the
/// two faster gaits (one gallop serves both), and the airborne loop.
const BEAST_CLIPS: [&str; 4] = ["Idle", "Walk", "Gallop", "Gallop_Jump"];
/// The lower leg joints the feet hang from, front then back.
const BEAST_FEET: [&str; 4] = [
    "FrontLowerLeg.L",
    "FrontLowerLeg.R",
    "BackLowerLeg.L",
    "BackLowerLeg.R",
];
/// The palette texture: one `CELL`-texel square of flat colour per
/// material, so mips stay flat down to `CELL` = 1.
const PALETTE: u32 = 128;
const CELL: u32 = 8;

/// Bakes `--beasts Deer.glb=1.35 Fox.glb=0.6 ... out.bin`: each animal
/// from Quaternius's Ultimate Animated Animal Pack as its own skeleton,
/// clips, and body, in a file of `LSFG` blobs:
///
/// ```text
/// "LSBS" u8 count, each: u32 length, then an LSFG file of one body
/// ```
///
/// Each is turned to face +Z with its feet on y = 0, and scaled so its
/// bind pose stands the given number of metres tall.
fn beasts(args: &[PathBuf]) -> Result<()> {
    let [inputs @ .., out] = args else {
        return Err(BEAST_USAGE.into());
    };
    if inputs.is_empty() {
        return Err(BEAST_USAGE.into());
    }
    let mut file = Vec::new();
    file.extend(b"LSBS");
    file.push(u8::try_from(inputs.len())?);
    for input in inputs {
        let spec = input.to_str().ok_or("a path that is not UTF-8")?;
        let (path, tall) = spec.rsplit_once('=').ok_or(BEAST_USAGE)?;
        let tall: f32 = tall.parse()?;
        let blob = beast(&std::fs::read(path)?, tall).map_err(|e| format!("{path}: {e}"))?;
        println!("{path}: {} bytes", blob.len());
        file.extend(u32::try_from(blob.len())?.to_le_bytes());
        file.extend(blob);
    }
    std::fs::write(out, &file)?;
    println!("{} bytes", file.len());
    Ok(())
}

const BEAST_USAGE: &str = "usage: bake_figures --beasts <Animal.glb=metres tall>... <out.bin>";

/// One animal as an LSFG file.
fn beast(bytes: &[u8], tall: f32) -> Result<Vec<u8>> {
    let doc = Gltf::from_slice(bytes)?;
    let mut rig = Rig::read(&doc)?;
    // The body is the root that matters; IK targets are roots of their own
    // under the same armature.
    let root = rig.joint("Body")?;
    let roots = rig.roots.clone();
    if !roots.contains(&root) || roots.iter().any(|&r| rig.prefix[r] != rig.prefix[root]) {
        return Err("the roots hang from different armatures".into());
    }
    // The armature is scaled (by 100 in these files). Folding it into the
    // root drops the scale, so carry it in every other joint's offset: a
    // uniform scale above the root is the same as scaling every bone.
    let (s3, _, _) = rig.prefix[root].to_scale_rotation_translation();
    if (s3.x - s3.y).abs() > 1e-3 * s3.x || (s3.x - s3.z).abs() > 1e-3 * s3.x {
        return Err(format!("the armature scales unevenly: {s3}").into());
    }
    let s = s3.x;
    let unscale = |frame: &mut [(Quat, Vec3)]| {
        for (j, f) in frame.iter_mut().enumerate() {
            if !roots.contains(&j) {
                f.1 *= s;
            }
        }
    };
    // Sample first: joints a clip leaves alone keep the file's rest.
    let mut clips = Vec::new();
    for name in BEAST_CLIPS {
        let mut clip = rig.sample(&doc, name)?;
        for f in &mut clip.frames {
            unscale(f);
        }
        clips.push((name, clip));
    }
    unscale(&mut rig.rest);
    let rest_world = rig.world(&rig.rest);
    // The skinned mesh's place in the world is its bind pose; each joint's
    // inverse bind says where the joint stood then. The node rest is just
    // whatever pose the file was saved in.
    let skinned = doc
        .nodes()
        .find(|n| n.mesh().is_some() && n.skin().is_some())
        .ok_or("no skinned mesh")?;
    let bind = global(&doc, skinned.index())?;
    let unit = Mat4::from_scale(Vec3::splat(1.0 / s));
    let mut joint_bind: Vec<Mat4> = rig
        .inverse_bind
        .iter()
        .map(|ibm| bind * ibm.inverse() * unit)
        .collect();
    for (j, m) in joint_bind.iter().enumerate() {
        let (sc, _, _) = m.to_scale_rotation_translation();
        if (sc - Vec3::ONE).abs().max_element() > 1e-2 {
            return Err(format!("joint {} binds at scale {sc}", rig.names[j]).into());
        }
    }

    let (mut verts, indices, image) = beast_mesh(&doc, &rig, bind, s, &joint_bind)?;

    // Face +Z: the head ahead of the body.
    let ahead = (rest_world[rig.joint("Head")?].w_axis - rest_world[root].w_axis).truncate();
    let turn = Quat::from_rotation_y(-ahead.x.atan2(ahead.z));
    // Feet on the ground.
    let ground = verts
        .iter()
        .map(|v| (turn * v.pos).y)
        .fold(f32::INFINITY, f32::min);
    let place = |(r, t): (Quat, Vec3)| (turn * r, turn * t - Vec3::Y * ground);
    for &r in &roots {
        rig.rest[r] = place(rig.rest[r]);
        for (_, clip) in &mut clips {
            for f in &mut clip.frames {
                f[r] = place(f[r]);
            }
        }
    }
    for v in &mut verts {
        v.pos = turn * v.pos - Vec3::Y * ground;
        v.normal = (turn * v.normal).normalize_or(Vec3::Y);
    }
    let moved = Mat4::from_translation(-Vec3::Y * ground) * Mat4::from_quat(turn);
    for m in &mut joint_bind {
        *m = moved * *m;
    }
    rig.inverse_bind = joint_bind.iter().map(|m| m.inverse()).collect();
    let scale = tall / height(&verts);

    // Pin the root over its rest spot, measuring any drift as travel.
    // Each hoof is the lowest bind vertex its leg carries.
    let mut hooves = Vec::new();
    for name in BEAST_FEET {
        let j = rig.joint(name)?;
        let low = verts
            .iter()
            .filter(|v| v.joints[0] == j as u8 && v.weights[0] > 200)
            .map(|v| v.pos)
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .ok_or_else(|| format!("nothing hangs from {name}"))?;
        hooves.push((j, rig.inverse_bind[j].transform_point3(low)));
    }
    let mut baked = Vec::new();
    for (name, mut clip) in clips {
        let (Some(first), Some(last)) = (clip.frames.first(), clip.frames.last()) else {
            return Err("empty clip".into());
        };
        let drift = (last[root].1 - first[root].1).with_y(0.0).length();
        for f in &mut clip.frames {
            f[root].1.x = rig.rest[root].1.x;
            f[root].1.z = rig.rest[root].1.z;
        }
        let travel = if name == "Walk" || name == "Gallop" {
            // A loop that carries its root forward says how far; one in
            // place says it by how far a planted foot slides back.
            let stride = if drift > 0.05 * tall / scale {
                drift
            } else {
                stance(&rig, &clip, &hooves)
            };
            clip.align(&rig, BEAST_FEET[0], BEAST_FEET[1])?;
            stride
        } else {
            0.0
        };
        println!(
            "  {name}: {} frames over {:.3} s, {:.3} m per loop",
            clip.frames.len(),
            clip.duration,
            travel * scale
        );
        baked.push((name, clip, travel * scale));
    }
    println!(
        "  {} joints, {} vertices, {} triangles, x{scale:.3}",
        rig.names.len(),
        verts.len(),
        indices.len() / 3
    );
    let body = Body {
        rig: rig.clone(),
        mesh: (verts, indices),
        scale,
        stride: 1.0,
        image,
    };
    write(&rig, scale, &baked, std::slice::from_ref(&body))
}

/// The ground a loop covers: how fast a hoof on the ground slides back,
/// the mean over `hooves`, times the loop's length. Each hoof is a joint
/// and a point in its frame.
fn stance(rig: &Rig, clip: &Clip, hooves: &[(usize, Vec3)]) -> f32 {
    let at: Vec<Vec<Vec3>> = clip
        .frames
        .iter()
        .map(|f| {
            let w = rig.world(f);
            hooves
                .iter()
                .map(|&(j, p)| w[j].transform_point3(p))
                .collect()
        })
        .collect();
    let mut speed = 0.0;
    for k in 0..hooves.len() {
        let (lo, hi) = at.iter().fold((f32::INFINITY, f32::MIN), |(a, b), f| {
            (a.min(f[k].y), b.max(f[k].y))
        });
        let down = |f: &Vec<Vec3>| f[k].y <= lo + 0.1 * (hi - lo);
        let (mut back, mut frames) = (0.0, 0.0);
        for w in at.windows(2) {
            if down(&w[0]) && down(&w[1]) {
                back += w[0][k].z - w[1][k].z;
                frames += 1.0;
            }
        }
        if frames > 0.0 {
            speed += back / frames * RATE;
        }
    }
    (speed / hooves.len() as f32 * clip.duration).max(0.0)
}

/// The animal's meshes in the world's bind pose: the skinned body, and any
/// mesh hung rigidly off a joint (the stag's antlers) weighted wholly to
/// it. Each material becomes one flat cell of a palette texture.
fn beast_mesh(
    doc: &Gltf,
    rig: &Rig,
    bind: Mat4,
    s: f32,
    joint_bind: &[Mat4],
) -> Result<(Vec<Vertex>, Vec<u16>, Vec<u8>)> {
    let mut verts: Vec<Vertex> = Vec::new();
    let mut indices = Vec::new();
    let mut colours: Vec<[u8; 4]> = Vec::new();
    let mut parent_of = BTreeMap::new();
    for n in doc.nodes() {
        for c in n.children() {
            parent_of.insert(c.index(), n.index());
        }
    }
    for node in doc.nodes() {
        let Some(mesh) = node.mesh() else { continue };
        // Skinned meshes are placed by their joints; a rigid one by the
        // joint it hangs from.
        let (to_world, rigid) = if node.skin().is_some() {
            (bind, None)
        } else {
            let p = parent_of.get(&node.index()).ok_or("a loose mesh")?;
            let j = rig
                .nodes
                .iter()
                .position(|n| n == p)
                .ok_or("a mesh under no joint")?;
            let local = Mat4::from_cols_array_2d(&node.transform().matrix());
            (
                joint_bind[j] * Mat4::from_scale(Vec3::splat(s)) * local,
                Some(j),
            )
        };
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| blob(doc, b));
            let pos: Vec<[f32; 3]> = reader.read_positions().ok_or("no positions")?.collect();
            let nrm: Vec<[f32; 3]> = reader.read_normals().ok_or("no normals")?.collect();
            let colour = prim.material().pbr_metallic_roughness().base_color_factor();
            let rgba = [srgb(colour[0]), srgb(colour[1]), srgb(colour[2]), 0];
            let cell = match colours.iter().position(|&c| c == rgba) {
                Some(i) => i,
                None => {
                    colours.push(rgba);
                    colours.len() - 1
                }
            };
            let per_row = (PALETTE / CELL) as usize;
            if cell >= per_row * per_row {
                return Err("too many materials".into());
            }
            let uv = [
                ((cell % per_row) as f32 + 0.5) / per_row as f32,
                ((cell / per_row) as f32 + 0.5) / per_row as f32,
            ];
            let skin: Option<Skin> = match rigid {
                Some(_) => None,
                None => Some((
                    reader
                        .read_joints(0)
                        .ok_or("no joints")?
                        .into_u16()
                        .collect(),
                    reader
                        .read_weights(0)
                        .ok_or("no weights")?
                        .into_f32()
                        .collect(),
                )),
            };
            let base = verts.len();
            for i in 0..pos.len() {
                let (joints, weights) = match (&skin, rigid) {
                    (Some((jts, wts)), _) => {
                        let mut joints = [0u8; 4];
                        for (o, &k) in joints.iter_mut().zip(&jts[i]) {
                            let j = *rig
                                .from_skin
                                .get(usize::from(k))
                                .ok_or("joint out of range")?;
                            *o = u8::try_from(j)?;
                        }
                        (joints, quantise_weights(wts[i])?)
                    }
                    (None, Some(j)) => ([u8::try_from(j)?, 0, 0, 0], [255, 0, 0, 0]),
                    (None, None) => return Err("unreachable: rigid without a joint".into()),
                };
                verts.push(Vertex {
                    pos: to_world.transform_point3(Vec3::from_array(pos[i])),
                    normal: to_world
                        .transform_vector3(Vec3::from_array(nrm[i]))
                        .normalize_or(Vec3::Y),
                    uv,
                    joints,
                    weights,
                });
            }
            for i in reader.read_indices().ok_or("no indices")?.into_u32() {
                let at = base + i as usize;
                if at >= verts.len() {
                    return Err("index out of range".into());
                }
                indices.push(u16::try_from(at)?);
            }
        }
    }
    let mut image = Rgba {
        width: PALETTE,
        height: PALETTE,
        pixels: vec![0; (PALETTE * PALETTE * 4) as usize],
    };
    let per_row = PALETTE / CELL;
    for (i, c) in colours.iter().enumerate() {
        let (cx, cy) = (i as u32 % per_row * CELL, i as u32 / per_row * CELL);
        for y in cy..cy + CELL {
            for x in cx..cx + CELL {
                let at = ((y * PALETTE + x) * 4) as usize;
                image.pixels[at..at + 4].copy_from_slice(c);
            }
        }
    }
    Ok((verts, indices, image.png()?))
}

/// Each vertex's four joints and weights, as the file has them.
type Skin = (Vec<[u16; 4]>, Vec<[f32; 4]>);

/// Node `index`'s transform in the scene.
fn global(doc: &Gltf, index: usize) -> Result<Mat4> {
    let mut parent_of = BTreeMap::new();
    for n in doc.nodes() {
        for c in n.children() {
            parent_of.insert(c.index(), n.index());
        }
    }
    let mut m = Mat4::IDENTITY;
    let mut at = Some(index);
    while let Some(i) = at {
        let node = doc.nodes().nth(i).ok_or("bad node index")?;
        m = Mat4::from_cols_array_2d(&node.transform().matrix()) * m;
        at = parent_of.get(&i).copied();
    }
    Ok(m)
}
