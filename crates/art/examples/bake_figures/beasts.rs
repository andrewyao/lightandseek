//! The animals: `--beasts`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use glam::{Mat4, Quat, Vec3};
use gltf::Gltf;
use lightrender::figure::part;

use crate::{
    Body, Clip, RATE, Result, Rgba, Rig, Vertex, blob, height, quantise_weights, srgb, write,
};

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
pub fn bake(args: &[PathBuf]) -> Result<()> {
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
    write(2, &rig, scale, &baked, std::slice::from_ref(&body))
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
                    part: part::AS_IS,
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
    let mut image = Rgba::blank(PALETTE, PALETTE);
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
