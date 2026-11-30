//! The player figure: the Quaternius mannequin, skinned by a skeleton the
//! CPU poses from a handful of animation clips.
//!
//! `assets/mannequin.bin` comes from `examples/bake_mannequin.rs`. Every
//! number is little-endian:
//!
//! ```text
//! "LSMQ" u32 version
//! u16 joints, each: u8 name length, name, u8 parent (255: none, else an
//!     earlier joint), f32 x 12 inverse bind matrix rows
//! u32 vertices, each: f32 x 3 position, i8 x 4 normal and 127 on joint
//!     discs (0 on the body), u8 x 4 joint indices, u8 x 4 weights summing
//!     to 255
//! u32 indices, each u16, three per triangle
//! u8 clips, each: u8 name length, name, f32 seconds per loop, f32 metres
//!     travelled per loop, u16 samples, u8 per joint (1 if its translation
//!     moves), then i16 x 4 rotation per sample per joint, then per joint
//!     f32 x 3 translation for every sample if it moves, else once
//! ```
//!
//! Samples are evenly spaced over the loop, the last repeating the first.

use std::sync::LazyLock;

use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, Quat, Vec3, Vec4};

/// How many joints the mannequin has, and so how many bones each figure
/// uploads.
pub const JOINTS: usize = 65;

/// One figure to draw.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Figure {
    /// Where the soles rest.
    pub feet: Vec3,
    /// The way it faces: 0 is +Z.
    pub yaw: f32,
    /// The body's colour; the joints show a darker shade of it.
    pub color: [f32; 3],
    pub pose: Pose,
}

/// What the figure is doing, as far as anyone watching can tell.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Pose {
    /// Through the stride, in [0, 1). At 0 the left foot is furthest
    /// forward. Advance it by `cycles_per_metre` so feet don't slide.
    pub phase: f32,
    /// Ground speed in metres per second. Picks the gait: standing, walking,
    /// jogging, or sprinting.
    pub speed: f32,
    /// 0 on the ground, 1 in the air.
    pub air: f32,
    /// Seconds on any running clock: drives breathing at rest and the
    /// airborne loop.
    pub clock: f32,
}

/// How many stride cycles cover a metre at `speed`, so the planted foot
/// keeps pace with the ground.
pub fn cycles_per_metre(speed: f32) -> f32 {
    let m = mannequin();
    let w = m.ground(speed);
    let travel: f32 = LOCOMOTION
        .iter()
        .map(|&c| w[c as usize] * m.clips[c as usize].travel)
        .sum::<f32>()
        / LOCOMOTION
            .iter()
            .map(|&c| w[c as usize])
            .sum::<f32>()
            .max(1e-6);
    // Standing still is walking's stride, slowed to nothing.
    let travel = if travel > 0.0 {
        travel
    } else {
        m.clips[Clip::Walk as usize].travel
    };
    1.0 / travel
}

/// The clips, in the order `CLIP_NAMES` names them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Clip {
    Idle,
    Walk,
    Jog,
    Sprint,
    Jump,
}

const CLIP_NAMES: [&str; 5] = [
    "Idle_Loop",
    "Walk_Loop",
    "Jog_Fwd_Loop",
    "Sprint_Loop",
    "Jump_Loop",
];
/// From slowest to fastest; each is sampled at the shared `Pose::phase`.
const LOCOMOTION: [Clip; 3] = [Clip::Walk, Clip::Jog, Clip::Sprint];
/// How much darker than the body the joints are.
const JOINT_SHADE: f32 = 0.72;

/// A mannequin vertex as the GPU reads it.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub(crate) struct SkinVertex {
    pub pos: [f32; 3],
    /// Unit normal, then 127 on a joint, 0 on the body.
    pub normal: [i8; 4],
    pub joints: [u8; 4],
    pub weights: [u8; 4],
}

#[derive(Debug)]
struct Track {
    seconds: f32,
    /// Metres per loop; 0 for clips that stay put.
    travel: f32,
    samples: usize,
    /// Per sample, per joint.
    rotations: Vec<Quat>,
    translations: Vec<Vec3>,
}

impl Track {
    /// Joint `j` at `u` through the loop, in [0, 1].
    fn at(&self, j: usize, u: f32) -> (Quat, Vec3) {
        let f = u.clamp(0.0, 1.0) * (self.samples - 1) as f32;
        let i = (f as usize).min(self.samples - 2);
        let t = f - i as f32;
        let (a, b) = (i * JOINTS + j, (i + 1) * JOINTS + j);
        (
            self.rotations[a].slerp(self.rotations[b], t),
            self.translations[a].lerp(self.translations[b], t),
        )
    }
}

#[derive(Debug)]
pub(crate) struct Mannequin {
    pub vertices: Vec<SkinVertex>,
    pub indices: Vec<u16>,
    /// Only tests look joints up by name.
    #[cfg(test)]
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    inverse_bind: Vec<Affine3A>,
    clips: Vec<Track>,
    /// How far the airborne loop's lowest point hangs below its root: in
    /// the air the figure rises by this much, so on take-off and landing
    /// its feet don't dip into the ground.
    lift: f32,
}

static MANNEQUIN: LazyLock<Mannequin> = LazyLock::new(|| {
    Mannequin::parse(include_bytes!("../assets/mannequin.bin"))
        .expect("the committed asset parses: `the_committed_mannequin_parses` checks it")
});

pub(crate) fn mannequin() -> &'static Mannequin {
    &MANNEQUIN
}

/// Why `assets/mannequin.bin` could not be read.
#[derive(Debug, PartialEq)]
pub(crate) enum BadAsset {
    Truncated,
    Magic,
    Joints(usize),
    Parent(usize),
    Vertex(usize),
    Index(usize),
    MissingClip(&'static str),
    Clip(usize),
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], BadAsset> {
        let end = self.at.checked_add(n).ok_or(BadAsset::Truncated)?;
        let out = self.bytes.get(self.at..end).ok_or(BadAsset::Truncated)?;
        self.at = end;
        Ok(out)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], BadAsset> {
        self.take(N)?.try_into().map_err(|_| BadAsset::Truncated)
    }

    fn u8(&mut self) -> Result<u8, BadAsset> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<usize, BadAsset> {
        Ok(usize::from(u16::from_le_bytes(self.array()?)))
    }

    fn u32(&mut self) -> Result<usize, BadAsset> {
        usize::try_from(u32::from_le_bytes(self.array()?)).map_err(|_| BadAsset::Truncated)
    }

    fn f32(&mut self) -> Result<f32, BadAsset> {
        Ok(f32::from_le_bytes(self.array()?))
    }

    fn vec3(&mut self) -> Result<Vec3, BadAsset> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn name(&mut self) -> Result<String, BadAsset> {
        let n = usize::from(self.u8()?);
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
}

impl Mannequin {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Mannequin, BadAsset> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(4)? != b"LSMQ" || r.u32()? != 1 {
            return Err(BadAsset::Magic);
        }
        let joints = r.u16()?;
        if joints != JOINTS {
            return Err(BadAsset::Joints(joints));
        }
        let mut names: Vec<String> = Vec::with_capacity(joints);
        let mut parents = Vec::with_capacity(joints);
        let mut inverse_bind = Vec::with_capacity(joints);
        for j in 0..joints {
            names.push(r.name()?);
            let p = usize::from(r.u8()?);
            parents.push(match p {
                255 => None,
                p if p < j => Some(p),
                _ => return Err(BadAsset::Parent(j)),
            });
            let mut rows = [Vec4::ZERO; 3];
            for row in &mut rows {
                *row = Vec4::new(r.f32()?, r.f32()?, r.f32()?, r.f32()?);
            }
            inverse_bind.push(affine_from_rows(rows));
        }

        let count = r.u32()?;
        let mut vertices = Vec::with_capacity(count.min(u16::MAX.into()));
        for v in 0..count {
            let pos = [r.f32()?, r.f32()?, r.f32()?];
            let normal = r.array::<4>()?.map(|b| b as i8);
            let joints_of: [u8; 4] = r.array()?;
            let weights: [u8; 4] = r.array()?;
            let sum: u32 = weights.iter().map(|&w| u32::from(w)).sum();
            if joints_of.iter().any(|&j| usize::from(j) >= joints) || sum != 255 {
                return Err(BadAsset::Vertex(v));
            }
            vertices.push(SkinVertex {
                pos,
                normal,
                joints: joints_of,
                weights,
            });
        }
        let count = r.u32()?;
        let mut indices = Vec::with_capacity(count.min(1 << 20));
        for i in 0..count {
            let v = r.u16()?;
            if v >= vertices.len() {
                return Err(BadAsset::Index(i));
            }
            indices.push(u16::try_from(v).map_err(|_| BadAsset::Index(i))?);
        }

        let mut found: Vec<(String, Track)> = Vec::new();
        for c in 0..usize::from(r.u8()?) {
            let name = r.name()?;
            let seconds = r.f32()?;
            let travel = r.f32()?;
            let samples = r.u16()?;
            let finite = seconds.is_finite() && travel.is_finite();
            if samples < 2 || !finite || seconds <= 0.0 || travel < 0.0 {
                return Err(BadAsset::Clip(c));
            }
            let moves: Vec<bool> = r.take(joints)?.iter().map(|&m| m != 0).collect();
            let mut rotations = Vec::with_capacity(samples * joints);
            for _ in 0..samples * joints {
                let q = r.array::<8>()?;
                let c =
                    |i: usize| f32::from(i16::from_le_bytes([q[2 * i], q[2 * i + 1]])) / 32767.0;
                rotations.push(Quat::from_xyzw(c(0), c(1), c(2), c(3)).normalize());
            }
            let mut by_joint = Vec::with_capacity(joints);
            for &m in &moves {
                let n = if m { samples } else { 1 };
                let mut t = Vec::with_capacity(n);
                for _ in 0..n {
                    t.push(r.vec3()?);
                }
                by_joint.push(t);
            }
            let translations = (0..samples)
                .flat_map(|s| by_joint.iter().map(move |t| t[s.min(t.len() - 1)]))
                .collect();
            found.push((
                name,
                Track {
                    seconds,
                    travel,
                    samples,
                    rotations,
                    translations,
                },
            ));
        }
        let mut clips = Vec::with_capacity(CLIP_NAMES.len());
        for want in CLIP_NAMES {
            let at = found
                .iter()
                .position(|(n, _)| n == want)
                .ok_or(BadAsset::MissingClip(want))?;
            clips.push(found.swap_remove(at).1);
        }
        let mut m = Mannequin {
            vertices,
            indices,
            #[cfg(test)]
            names,
            parents,
            inverse_bind,
            clips,
            lift: 0.0,
        };
        let jump = &m.clips[Clip::Jump as usize];
        let lowest = (0..jump.samples)
            .map(|i| {
                let pose = Pose {
                    air: 1.0,
                    clock: jump.seconds * i as f32 / (jump.samples - 1) as f32,
                    ..Pose::default()
                };
                let palette = m.palette(&Figure {
                    feet: Vec3::ZERO,
                    yaw: 0.0,
                    color: [0.0; 3],
                    pose,
                });
                m.skin(&palette).map(|p| p.y).fold(f32::INFINITY, f32::min)
            })
            .fold(0.0, f32::min);
        m.lift = -lowest;
        Ok(m)
    }

    /// Every vertex as `palette` places it, as the GPU does.
    pub(crate) fn skin<'a>(
        &'a self,
        palette: &'a [Affine3A; JOINTS],
    ) -> impl Iterator<Item = Vec3> + 'a {
        self.vertices.iter().map(move |v| {
            let p = Vec3::from_array(v.pos);
            v.joints
                .iter()
                .zip(v.weights)
                .map(|(&j, w)| palette[usize::from(j)].transform_point3(p) * (f32::from(w) / 255.0))
                .sum()
        })
    }

    /// The share of each clip in a figure on the ground at `speed`: rest
    /// fades into walking, walking into jogging, jogging into sprinting.
    fn ground(&self, speed: f32) -> [f32; 5] {
        let mut w = [0.0; 5];
        let natural = |c: Clip| {
            let t = &self.clips[c as usize];
            t.travel / t.seconds
        };
        let mut below = (Clip::Idle, 0.0);
        for c in LOCOMOTION {
            let v = natural(c);
            if speed < v {
                let t = ((speed - below.1) / (v - below.1)).max(0.0);
                w[below.0 as usize] = 1.0 - t;
                w[c as usize] = t;
                return w;
            }
            below = (c, v);
        }
        w[below.0 as usize] = 1.0;
        w
    }

    /// Each joint's local rotation and translation in `pose`.
    fn locals(&self, pose: Pose) -> [(Quat, Vec3); JOINTS] {
        let air = pose.air.clamp(0.0, 1.0);
        let mut weights = self.ground(pose.speed.max(0.0)).map(|w| w * (1.0 - air));
        weights[Clip::Jump as usize] = air;
        let looped = |c: Clip| (pose.clock / self.clips[c as usize].seconds).rem_euclid(1.0);
        let phase = pose.phase.rem_euclid(1.0);
        let at = [looped(Clip::Idle), phase, phase, phase, looped(Clip::Jump)];
        let mut out = [(Quat::IDENTITY, Vec3::ZERO); JOINTS];
        for (j, o) in out.iter_mut().enumerate() {
            let mut q = Vec4::ZERO;
            let mut t = Vec3::ZERO;
            for (c, track) in self.clips.iter().enumerate() {
                if weights[c] <= 0.0 {
                    continue;
                }
                let (r, p) = track.at(j, at[c]);
                let r = Vec4::from(r);
                q += if q.dot(r) < 0.0 { -r } else { r } * weights[c];
                t += p * weights[c];
            }
            *o = (Quat::from_vec4(q).normalize(), t);
        }
        out
    }

    /// Each bone's transform from the bind pose to where `figure` puts it in
    /// the world.
    pub(crate) fn palette(&self, figure: &Figure) -> [Affine3A; JOINTS] {
        let place = Affine3A::from_rotation_translation(
            Quat::from_rotation_y(figure.yaw),
            figure.feet + Vec3::Y * self.lift * figure.pose.air.clamp(0.0, 1.0),
        );
        let mut world = [Affine3A::IDENTITY; JOINTS];
        for (j, &(r, t)) in self.locals(figure.pose).iter().enumerate() {
            let local = Affine3A::from_rotation_translation(r, t);
            world[j] = match self.parents[j] {
                Some(p) => world[p] * local,
                None => place * local,
            };
        }
        let mut out = world;
        for (o, ibm) in out.iter_mut().zip(&self.inverse_bind) {
            *o *= *ibm;
        }
        out
    }
}

/// The body's colour and the joints' darker shade.
pub(crate) fn tints(color: [f32; 3]) -> [[f32; 3]; 2] {
    [color, color.map(|c| c * JOINT_SHADE)]
}

/// The first three rows of an affine transform's 4x4 matrix.
pub(crate) fn rows(a: &Affine3A) -> [Vec4; 3] {
    let m = glam::Mat4::from(*a);
    [m.row(0), m.row(1), m.row(2)]
}

fn affine_from_rows([r0, r1, r2]: [Vec4; 3]) -> Affine3A {
    Affine3A::from_mat4(glam::Mat4::from_cols(
        Vec4::new(r0.x, r1.x, r2.x, 0.0),
        Vec4::new(r0.y, r1.y, r2.y, 0.0),
        Vec4::new(r0.z, r1.z, r2.z, 0.0),
        Vec4::new(r0.w, r1.w, r2.w, 1.0),
    ))
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;
    use crate::draw::{AVATAR_HEIGHT, facing};

    const BLUE: [f32; 3] = [0.2, 0.35, 0.95];

    fn figure(feet: Vec3, yaw: f32, pose: Pose) -> Figure {
        Figure {
            feet,
            yaw,
            color: BLUE,
            pose,
        }
    }

    /// Every vertex where the GPU would put it.
    fn skin(f: &Figure) -> Vec<Vec3> {
        let m = mannequin();
        m.skin(&m.palette(f)).collect()
    }

    fn joint(name: &str) -> usize {
        mannequin()
            .names
            .iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("no joint {name}"))
    }

    /// Where joint `name` sits in the world for `f`.
    fn joint_at(f: &Figure, name: &str) -> Vec3 {
        let m = mannequin();
        let j = joint(name);
        (m.palette(f)[j] * m.inverse_bind[j].inverse())
            .translation
            .into()
    }

    fn natural(c: Clip) -> f32 {
        let t = &mannequin().clips[c as usize];
        t.travel / t.seconds
    }

    fn walking(phase: f32, speed: f32) -> Pose {
        Pose {
            phase,
            speed,
            ..Pose::default()
        }
    }

    fn phases() -> impl Iterator<Item = f32> {
        (0..40).map(|i| i as f32 / 40.0)
    }

    fn low(points: &[Vec3]) -> f32 {
        points.iter().map(|p| p.y).fold(f32::INFINITY, f32::min)
    }

    fn high(points: &[Vec3]) -> f32 {
        points.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max)
    }

    #[test]
    fn the_committed_mannequin_parses() {
        let m = Mannequin::parse(include_bytes!("../assets/mannequin.bin")).unwrap();
        assert_eq!(m.names.len(), JOINTS);
        assert_eq!(m.clips.len(), CLIP_NAMES.len());
        assert!(m.vertices.len() > 1000 && m.indices.len().is_multiple_of(3));
        assert!(
            m.vertices
                .iter()
                .all(|v| v.weights.iter().map(|&w| u32::from(w)).sum::<u32>() == 255)
        );
        let bind: Vec<Vec3> = m.vertices.iter().map(|v| Vec3::from_array(v.pos)).collect();
        assert!(
            (high(&bind) - AVATAR_HEIGHT).abs() < 1e-3,
            "{}",
            high(&bind)
        );
        assert!(low(&bind).abs() < 0.01, "{}", low(&bind));
        let joints = m.vertices.iter().filter(|v| v.normal[3] == 127).count();
        assert!(
            joints > 0 && joints < m.vertices.len(),
            "both materials survive"
        );
        for c in LOCOMOTION {
            assert!(m.clips[c as usize].travel > 0.0, "{c:?} travels");
        }
    }

    #[test]
    fn truncated_or_foreign_bytes_are_refused() {
        let bytes = include_bytes!("../assets/mannequin.bin");
        assert_eq!(
            Mannequin::parse(&bytes[..bytes.len() - 1]).unwrap_err(),
            BadAsset::Truncated
        );
        assert_eq!(
            Mannequin::parse(b"GLTF\x01\0\0\0").unwrap_err(),
            BadAsset::Magic
        );
        assert_eq!(Mannequin::parse(&[]).unwrap_err(), BadAsset::Truncated);
    }

    #[test]
    fn at_rest_the_figure_stands_on_its_feet_about_as_tall_as_the_body() {
        let feet = Vec3::new(1.0, 2.0, -3.0);
        let points = skin(&figure(feet, 0.4, Pose::default()));
        assert!((low(&points) - feet.y).abs() < 0.02, "{}", low(&points));
        let tall = high(&points) - feet.y;
        assert!(
            (0.9 * AVATAR_HEIGHT..=AVATAR_HEIGHT * 1.02).contains(&tall),
            "{tall}"
        );
        let hips = joint_at(&figure(feet, 0.4, Pose::default()), "pelvis");
        assert!(Vec3::new(hips.x - feet.x, 0.0, hips.z - feet.z).length() < 0.05);
    }

    #[test]
    fn the_figure_faces_its_yaw() {
        for yaw in [0.0, 1.0, -2.5, PI] {
            for pose in [Pose::default(), walking(0.3, 2.0)] {
                let f = figure(Vec3::new(3.0, 0.0, -1.0), yaw, pose);
                // At rest one foot turns out, so take both together.
                let toes: Vec3 = ["l", "r"]
                    .iter()
                    .map(|side| {
                        joint_at(&f, &format!("ball_{side}"))
                            - joint_at(&f, &format!("foot_{side}"))
                    })
                    .sum();
                let flat = Vec3::new(toes.x, 0.0, toes.z).normalize();
                assert!(flat.dot(facing(yaw)) > 0.85, "yaw {yaw}: toes point {flat}");
            }
        }
    }

    #[test]
    fn every_stride_touches_the_ground_without_sinking_into_it() {
        // Jogging and sprinting have a moment with both feet up, and blends
        // between clips push a toe a little through the floor.
        for speed in [0.3, natural(Clip::Walk), 2.0, natural(Clip::Jog), 4.0, 6.0] {
            let lows: Vec<f32> = phases()
                .map(|phase| low(&skin(&figure(Vec3::ZERO, 0.7, walking(phase, speed)))))
                .collect();
            let deepest = lows.iter().copied().fold(f32::INFINITY, f32::min);
            let highest = lows.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            assert!(
                deepest > -0.07 && deepest < 0.005,
                "speed {speed}: lowest {deepest}"
            );
            assert!(highest < 0.15, "speed {speed}: floats {highest} up");
        }
    }

    #[test]
    fn at_phase_zero_the_left_foot_leads_at_every_gait() {
        for speed in [
            natural(Clip::Walk),
            1.5,
            natural(Clip::Jog),
            natural(Clip::Sprint),
        ] {
            for yaw in [0.0, 2.0] {
                let f = figure(Vec3::ZERO, yaw, walking(0.0, speed));
                let lead = (joint_at(&f, "foot_l") - joint_at(&f, "foot_r")).dot(facing(yaw));
                assert!(lead > 0.1, "speed {speed}: left foot {lead} ahead");
                let half = figure(Vec3::ZERO, yaw, walking(0.5, speed));
                let lead = (joint_at(&half, "foot_l") - joint_at(&half, "foot_r")).dot(facing(yaw));
                assert!(
                    lead < -0.1,
                    "speed {speed}: half a cycle on, the right leads"
                );
            }
        }
    }

    #[test]
    fn a_moving_figure_strides_and_a_standing_one_does_not() {
        let stand = skin(&figure(Vec3::ZERO, 0.0, Pose::default()));
        let later = skin(&figure(
            Vec3::ZERO,
            0.0,
            Pose {
                phase: 0.5,
                ..Pose::default()
            },
        ));
        let apart = |a: &[Vec3], b: &[Vec3]| {
            a.iter()
                .zip(b)
                .map(|(p, q)| p.distance(*q))
                .fold(0.0, f32::max)
        };
        assert!(apart(&stand, &later) < 1e-5, "phase means nothing at rest");
        let run = skin(&figure(Vec3::ZERO, 0.0, walking(0.25, 4.0)));
        assert!(apart(&stand, &run) > 0.15, "{}", apart(&stand, &run));
    }

    #[test]
    fn the_loop_closes_so_the_stride_never_hitches() {
        for speed in [natural(Clip::Walk), 2.0, 4.0] {
            let a = skin(&figure(Vec3::ZERO, 0.0, walking(0.0, speed)));
            let b = skin(&figure(Vec3::ZERO, 0.0, walking(0.9999, speed)));
            let gap = a
                .iter()
                .zip(&b)
                .map(|(p, q)| p.distance(*q))
                .fold(0.0, f32::max);
            assert!(gap < 0.01, "speed {speed}: {gap}");
        }
    }

    #[test]
    fn in_the_air_the_knees_come_up_and_nothing_dips_below_the_feet() {
        let rest = figure(Vec3::ZERO, 0.0, Pose::default());
        for air in [0.2, 0.5, 1.0] {
            for clock in [0.0, 0.6, 1.3, 2.2] {
                let f = figure(
                    Vec3::ZERO,
                    0.0,
                    Pose {
                        air,
                        clock,
                        ..Pose::default()
                    },
                );
                let l = low(&skin(&f));
                assert!(l > -0.01, "air {air} at {clock}: {l}");
                if air == 1.0 {
                    let knee = joint_at(&f, "calf_l").y;
                    assert!(
                        knee > joint_at(&rest, "calf_l").y + 0.05,
                        "at {clock}: knee at {knee}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_skeleton_stays_whole_in_every_blend() {
        // Bones keep their length however clips mix: a broken blend or a
        // mis-ordered skeleton tears the mesh apart.
        let m = mannequin();
        let bone = |f: &Figure, j: usize| {
            let p = m.parents[j].expect("not a root");
            let at = |k: usize| (m.palette(f)[k] * m.inverse_bind[k].inverse()).translation;
            at(j).distance(at(p))
        };
        let rest = figure(Vec3::ZERO, 0.0, Pose::default());
        for pose in [
            walking(0.3, 1.5),
            walking(0.7, 3.6),
            Pose {
                air: 0.5,
                speed: 4.0,
                ..Pose::default()
            },
        ] {
            let f = figure(Vec3::ZERO, 1.0, pose);
            // A root's children move freely: the pelvis bobs.
            let held = |j: usize| m.parents[j].is_some_and(|p| m.parents[p].is_some());
            for j in (0..JOINTS).filter(|&j| held(j)) {
                assert!(
                    (bone(&f, j) - bone(&rest, j)).abs() < 0.01,
                    "{} in {pose:?}",
                    m.names[j]
                );
            }
        }
    }

    #[test]
    fn at_each_clips_own_speed_a_loop_covers_its_own_ground() {
        for c in LOCOMOTION {
            let t = &mannequin().clips[c as usize];
            let per_second = cycles_per_metre(natural(c)) * natural(c);
            assert!((per_second * t.seconds - 1.0).abs() < 1e-3, "{c:?}");
        }
        assert!(cycles_per_metre(0.0).is_finite() && cycles_per_metre(0.0) > 0.0);
        assert!(cycles_per_metre(10.0) > 0.0);
    }

    #[test]
    fn the_joints_are_a_darker_shade_of_the_body() {
        let red = [0.9, 0.16, 0.12];
        let [body, joints] = tints(red);
        assert_eq!(body, red);
        assert!(
            joints[0] < red[0] && joints[0] > 2.0 * joints[1],
            "still red: {joints:?}"
        );
    }
}
