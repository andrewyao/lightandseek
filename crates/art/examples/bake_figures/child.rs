//! Gives a grown body the build of a six-year-old: a big head on a thin
//! neck, narrow shoulders, short limbs, and a straight trunk that is the
//! same for a boy and a girl.
//!
//! The kit binds its bodies standing with the arms straight out along x,
//! so a joint's skin scales along and across its bone on the plain axes.

use glam::{Mat4, Quat, Vec3};
use lightrender::figure::part;

use crate::{LEAN_JOINTS, Result, Rig, Vertex, height, lean};

/// How a joint and the skin it carries change.
struct Change {
    /// Its name, without the side.
    joint: &'static str,
    /// Its distance from its parent, as a multiple.
    out: f32,
    /// Its skin's size about it, as multiples: across, up, and ahead.
    skin: [f32; 3],
}

const fn change(joint: &'static str, out: f32, skin: [f32; 3]) -> Change {
    Change { joint, out, skin }
}

const HEAD: f32 = 1.72;
const HAND: f32 = 0.86;
const FOOT: f32 = 1.12;
/// How thick a shoe is round the foot, as a share of the body's height.
const SHOE: f32 = 0.009;
/// How long each stretch of the body is next to a grown one's.
const LEG: f32 = 0.7;
const ARM: f32 = 0.76;
const TRUNK: f32 = 0.92;

/// Joints not named here keep their distance and their skin.
const CHANGES: [Change; 14] = [
    change("spine_01", TRUNK, [1.0, TRUNK, 1.0]),
    change("spine_02", TRUNK, [1.0, TRUNK, 1.0]),
    change("spine_03", TRUNK, [0.9, TRUNK, 1.0]),
    change("neck_01", TRUNK, [0.72, 0.75, 0.78]),
    change("Head", 0.75, [HEAD, HEAD, HEAD]),
    change("clavicle", 0.9, [0.8, 0.9, 0.9]),
    change("upperarm", 0.8, [ARM, 0.98, 0.98]),
    change("lowerarm", ARM, [ARM, 1.05, 1.05]),
    change("hand", ARM, [HAND, HAND, HAND]),
    change("thigh", 0.9, [0.95, LEG, 0.92]),
    change("calf", LEG, [1.02, LEG, 1.0]),
    change("foot", LEG, [FOOT, FOOT, FOOT]),
    change("ball", FOOT, [FOOT, FOOT, FOOT]),
    change("ball_leaf", FOOT, [FOOT, FOOT, FOOT]),
];

/// The trunk's half width and half depth, as shares of the body's height,
/// at the hips, the waist, and the chest.
const GIRTH: [[f32; 2]; 3] = [[0.092, 0.068], [0.088, 0.068], [0.088, 0.056]];
/// How square its cross-section is: 2 is an ellipse.
const SQUARE: f32 = 2.4;

/// Reshapes `verts`, bound to `rig`, and `rig` with them. The soles stay on
/// the ground; the caller scales the whole to its height.
pub fn shape(rig: &mut Rig, verts: &mut [Vertex], indices: &[u16]) -> Result<()> {
    let n = rig.names.len();
    let was: Vec<Mat4> = rig.inverse_bind.iter().map(|m| m.inverse()).collect();
    let at = |m: &Mat4| m.w_axis.truncate();
    let mut out = vec![1.0; n];
    let mut skin = vec![Vec3::ONE; n];
    for (j, name) in rig.names.iter().enumerate() {
        let base = name.trim_end_matches("_l").trim_end_matches("_r");
        if let Some(c) = CHANGES.iter().find(|c| c.joint == base) {
            (out[j], skin[j]) = (c.out, Vec3::from_array(c.skin));
        }
    }
    let hand = rig.below(&["hand_l", "hand_r"])?;
    for j in 0..n {
        let finger = hand[j] && rig.parents[j].is_some_and(|p| hand[p]);
        if finger {
            (out[j], skin[j]) = (HAND, Vec3::splat(HAND));
        }
    }

    let mut now: Vec<Vec3> = Vec::with_capacity(n);
    for j in 0..n {
        now.push(match rig.parents[j] {
            Some(p) => now[p] + (at(&was[j]) - at(&was[p])) * out[j],
            None => at(&was[j]),
        });
    }
    for v in verts.iter_mut() {
        let (mut pos, mut normal) = (Vec3::ZERO, Vec3::ZERO);
        for (&j, &w) in v.joints.iter().zip(&v.weights) {
            let (j, w) = (usize::from(j), f32::from(w) / 255.0);
            pos += (now[j] + (v.pos - at(&was[j])) * skin[j]) * w;
            normal += v.normal / skin[j] * w;
        }
        v.pos = pos;
        v.normal = normal.normalize_or(v.normal);
    }
    straighten(rig, verts, &now)?;
    lean(verts, indices, rig, &LEAN_JOINTS, 16)?;
    flat(rig, verts, &now)?;
    let foot = rig.below(&["foot_l", "foot_r"])?;
    let thick = SHOE * height(verts);
    for v in verts.iter_mut() {
        let share: f32 = v
            .joints
            .iter()
            .zip(&v.weights)
            .filter(|(j, _)| foot[usize::from(**j)])
            .map(|(_, &w)| f32::from(w) / 255.0)
            .sum();
        v.pos += v.normal * thick * share;
    }
    soften_face(rig, verts, &now)?;

    // Shorter legs leave the soles in the air: lower the hips onto them.
    let pelvis = rig.joint("pelvis")?;
    let sole = verts.iter().map(|v| v.pos.y).fold(f32::INFINITY, f32::min);
    let root = rig.parents[pelvis].ok_or("the pelvis hangs from no root")?;
    let hips = now[pelvis] - now[root];
    out[pelvis] = (hips.y - sole) / hips.y;
    let drop = hips * (out[pelvis] - 1.0);
    let under = rig.below(&["pelvis"])?;
    for (p, _) in now.iter_mut().zip(&under).filter(|(_, u)| **u) {
        *p += drop;
    }
    for v in verts.iter_mut() {
        v.pos += drop;
    }

    for j in 0..n {
        rig.rest[j].1 *= out[j];
        let (scale, turn, _) = was[j].to_scale_rotation_translation();
        rig.inverse_bind[j] =
            Mat4::from_scale_rotation_translation(scale, Quat::normalize(turn), now[j]).inverse();
    }
    Ok(())
}

/// Draws the trunk's skin onto a straight tube, the same for every body,
/// easing off toward the shoulders, the neck, and the legs.
fn straighten(rig: &Rig, verts: &mut [Vertex], joints: &[Vec3]) -> Result<()> {
    let mut trunk = vec![0.0; rig.names.len()];
    for name in ["pelvis", "spine_01", "spine_02", "spine_03"] {
        trunk[rig.joint(name)?] = 1.0;
    }
    for name in ["clavicle_l", "clavicle_r"] {
        trunk[rig.joint(name)?] = 1.0;
    }
    let y = |name: &str| rig.joint(name).map(|j| joints[j].y);
    let (hips, waist, chest) = (y("thigh_l")?, y("spine_02")?, y("spine_03")?);
    let (shoulder, neck) = (y("upperarm_l")?, y("neck_01")?);
    let tall = height(verts) - verts.iter().map(|v| v.pos.y).fold(f32::INFINITY, f32::min);
    let axis = joints[rig.joint("spine_02")?].z + 0.004 * tall;
    for v in verts.iter_mut().filter(|v| v.part == part::BODY) {
        let share: f32 = v
            .joints
            .iter()
            .zip(&v.weights)
            .map(|(&j, &w)| trunk[usize::from(j)] * f32::from(w) / 255.0)
            .sum();
        let top = 1.0 - ease((v.pos.y - (shoulder - 0.05 * tall)) / (0.05 * tall));
        let bottom = ease((v.pos.y - (hips - 0.035 * tall)) / (0.05 * tall));
        // The front lies on one plain surface, sloping back to the neck.
        if v.pos.y > waist && v.normal.z > 0.0 {
            let up = ((v.pos.y - waist) / (neck - waist)).clamp(0.0, 1.0);
            let deep = GIRTH[1][1] * tall * (1.0 - 0.6 * up * up);
            let round = 1.0 - 0.35 * (v.pos.x / (GIRTH[2][0] * tall)).powi(2).min(1.0);
            let z = axis + deep * round;
            v.pos.z += (z - v.pos.z) * share * ease(v.normal.z * 4.0);
        }
        let by = share * top * bottom;
        if by <= 0.0 {
            continue;
        }
        let girth = if v.pos.y < waist {
            mix(GIRTH[0], GIRTH[1], ease((v.pos.y - hips) / (waist - hips)))
        } else {
            mix(
                GIRTH[1],
                GIRTH[2],
                ease((v.pos.y - waist) / (chest - waist)),
            )
        };
        let [a, b] = girth.map(|g| g * tall);
        let (x, z) = (v.pos.x, v.pos.z - axis);
        let far = ((x / a).abs().powf(SQUARE) + (z / b).abs().powf(SQUARE)).powf(1.0 / SQUARE);
        if far < 1e-3 {
            continue;
        }
        let on = Vec3::new(x / far, v.pos.y, axis + z / far);
        v.pos = v.pos.lerp(on, by);
        let slope = |c: f32, r: f32| (c / (far * r)).abs().powf(SQUARE - 1.0).copysign(c) / r;
        let out = Vec3::new(slope(x, a), 0.0, slope(z, b)).normalize_or(v.normal);
        v.normal = v.normal.lerp(out, by).normalize_or(out);
    }
    Ok(())
}

/// Refuses a body whose chest is not flat: at every height from the waist
/// to the shoulders, nothing beside the breastbone may stand out ahead of
/// it.
fn flat(rig: &Rig, verts: &[Vertex], joints: &[Vec3]) -> Result<()> {
    let tall = height(verts) - verts.iter().map(|v| v.pos.y).fold(f32::INFINITY, f32::min);
    let y = |name: &str| rig.joint(name).map(|j| joints[j].y);
    let (low, high) = (y("spine_02")?, y("upperarm_l")?);
    const BANDS: usize = 8;
    let mut middle = [f32::MIN; BANDS];
    let mut beside = [f32::MIN; BANDS];
    for v in verts
        .iter()
        .filter(|v| v.part == part::BODY && (low..high).contains(&v.pos.y))
    {
        let band = ((v.pos.y - low) / (high - low) * BANDS as f32) as usize;
        let across = v.pos.x.abs() / tall;
        let side = if across < 0.015 {
            &mut middle
        } else if across < 0.085 {
            &mut beside
        } else {
            continue;
        };
        side[band] = side[band].max(v.pos.z / tall);
    }
    let out = middle
        .iter()
        .zip(&beside)
        .map(|(m, b)| b - m)
        .fold(f32::MIN, f32::max);
    println!("  chest stands out by {out:.4} of the height");
    if out > 0.002 {
        return Err(format!("the chest is not flat: it stands out by {out}").into());
    }
    Ok(())
}

/// How much bigger the eyes are, and how far round each, in head heights,
/// the lids and brows go with them.
const EYES: f32 = 1.35;
/// How much more the lids open upward.
const LIDS: f32 = 1.15;
/// How much of their thickness and slant the brows keep, and how far up
/// they move, in head heights.
const BROW: f32 = 0.6;
const BROW_LIFT: f32 = 0.035;
const EYE_REACH: f32 = 0.17;
/// How much of its height the face keeps below the eyes, and how much of
/// its length the nose keeps.
const LOWER_FACE: f32 = 0.8;
const NOSE: f32 = 0.5;

/// Gives the head a child's face: large eyes, a short jaw, a small nose.
fn soften_face(rig: &Rig, verts: &mut [Vertex], joints: &[Vec3]) -> Result<()> {
    let head = rig.joint("Head")?;
    let eyes: Vec<Vec3> = verts
        .iter()
        .filter(|v| v.part == part::AS_IS)
        .map(|v| v.pos)
        .collect();
    let left: Vec<Vec3> = eyes.iter().copied().filter(|p| p.x > 0.0).collect();
    if left.is_empty() {
        return Err("no eyes".into());
    }
    let eye = left.iter().sum::<Vec3>() / left.len() as f32;
    let front = left.iter().map(|p| p.z).fold(f32::MIN, f32::max);
    let tall = height(verts) - joints[head].y;
    let brows: Vec<f32> = verts
        .iter()
        .filter(|v| v.part == part::BROWS)
        .map(|v| v.pos.y)
        .collect();
    let brow = brows.iter().sum::<f32>() / brows.len().max(1) as f32;
    for v in verts
        .iter_mut()
        .filter(|v| matches!(v.part, part::BODY | part::BROWS | part::AS_IS))
    {
        let share: f32 = v
            .joints
            .iter()
            .zip(&v.weights)
            .filter(|(j, _)| usize::from(**j) == head)
            .map(|(_, &w)| f32::from(w) / 255.0)
            .sum();
        if share <= 0.0 {
            continue;
        }
        let mut p = v.pos;
        // What stands out ahead of the eyes below them is the nose.
        let across = 1.0 - ease(p.x.abs() / (0.14 * tall));
        let below = ease((eye.y + 0.05 * tall - p.y) / (0.08 * tall))
            * ease((p.y - (eye.y - 0.3 * tall)) / (0.08 * tall));
        let out = (p.z - front).max(0.0);
        p.z -= out * (1.0 - NOSE) * across * below;
        let side = Vec3::new(eye.x.copysign(p.x), eye.y, eye.z);
        let from = p - side;
        let near = 1.0 - ease((from.truncate().length() / tall / EYE_REACH - 0.35) / 0.65);
        if v.part == part::AS_IS || p.z > eye.z - 0.05 * tall {
            let open = if v.part == part::AS_IS { 1.0 } else { LIDS };
            p += Vec3::new(
                from.x * (EYES - 1.0),
                from.y * (EYES * open - 1.0),
                from.z * (EYES - 1.0) * 0.4,
            ) * near;
        }
        if v.part == part::BROWS {
            p.y += (v.pos.y - brow) * (BROW - 1.0) + BROW_LIFT * tall;
        }
        if p.y < eye.y {
            p.y = eye.y + (p.y - eye.y) * LOWER_FACE;
        }
        v.pos = v.pos.lerp(p, share);
    }
    Ok(())
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn mix(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [0, 1].map(|i| a[i] + (b[i] - a[i]) * t)
}
