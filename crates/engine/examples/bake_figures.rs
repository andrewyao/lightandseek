//! Bakes the player figures into the compact `assets/figures.bin` that
//! `engine::figure` reads.
//!
//! cargo run -p engine --example bake_figures -- \
//!     UAL1_Standard.glb UAL1_Standard_RM.glb man.glb woman.glb \
//!     crates/engine/assets/figures.bin
//!
//! The Quaternius Universal Animation Library supplies the clips: the
//! in-place file the poses, the root-motion (`_RM`) file how far each loop
//! travels. Each character file after them supplies a textured mesh rigged
//! to the same 65 joints. Everything is scaled to `AVATAR_HEIGHT`, joints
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
    let [in_place, root_motion, characters @ .., out] = args.as_slice() else {
        return Err(USAGE.into());
    };
    if characters.is_empty() {
        return Err(USAGE.into());
    }
    let in_place = Gltf::from_slice(&std::fs::read(in_place)?)?;
    let root_motion = Gltf::from_slice(&std::fs::read(root_motion)?)?;

    let rig = Rig::read(&in_place)?;
    let scale = engine::AVATAR_HEIGHT / height(&read_mesh(&in_place, &rig)?.0);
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
            clip.align(&rig)?;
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
        let mesh = read_mesh(&doc, &own)?;
        let own_scale = engine::AVATAR_HEIGHT / height(&mesh.0);
        // Hips higher or lower than the clips' take longer or shorter strides.
        let stride =
            own.rest[pelvis].1.length() * own_scale / (rig.rest[pelvis].1.length() * scale);
        let image = albedo(&doc)?;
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

const USAGE: &str =
    "usage: bake_figures <UAL1_Standard.glb> <UAL1_Standard_RM.glb> <character.glb>... <out.bin>";

/// The top of the bind pose.
fn height(verts: &[Vertex]) -> f32 {
    verts.iter().map(|v| v.pos.y).fold(f32::MIN, f32::max)
}

/// The PNG bytes of a character's base colour texture, as stored.
fn albedo(doc: &Gltf) -> Result<Vec<u8>> {
    let image = doc.images().next().ok_or("no texture")?;
    let gltf::image::Source::View { view, mime_type } = image.source() else {
        return Err("the texture is not embedded".into());
    };
    if mime_type != "image/png" {
        return Err(format!("a {mime_type} texture, not PNG").into());
    }
    let bin = doc.blob.as_deref().ok_or("no binary chunk")?;
    let bytes = bin
        .get(view.offset()..view.offset() + view.length())
        .ok_or("texture out of range")?;
    Ok(bytes.to_vec())
}

/// One character: its own rest pose and bind, mesh, and texture.
struct Body {
    rig: Rig,
    mesh: (Vec<Vertex>, Vec<u16>),
    scale: f32,
    stride: f32,
    image: Vec<u8>,
}

/// The skinned skeleton in parent-before-child order.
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
    fn align(&mut self, rig: &Rig) -> Result<()> {
        let (l, r) = (rig.joint("foot_l")?, rig.joint("foot_r")?);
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

struct Vertex {
    pos: Vec3,
    normal: Vec3,
    uv: [f32; 2],
    joints: [u8; 4],
    weights: [u8; 4],
}

/// Every vertex of the skinned mesh, welded, and its triangles.
fn read_mesh(doc: &Gltf, rig: &Rig) -> Result<(Vec<Vertex>, Vec<u16>)> {
    let node = doc
        .nodes()
        .find(|n| n.mesh().is_some() && n.skin().is_some())
        .ok_or("no skinned mesh")?;
    let mesh = node.mesh().ok_or("no mesh")?;
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let mut seen: BTreeMap<Vec<u8>, u16> = BTreeMap::new();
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
                uv: uvs[i],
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
    b.extend(1u32.to_le_bytes());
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
