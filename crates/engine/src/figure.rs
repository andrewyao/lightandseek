//! The player figures: two textured people sharing one skeleton, and four
//! animals each with its own, skinned by a skeleton the CPU poses from a
//! handful of animation clips.
//!
//! The assets come from `examples/bake_figures.rs`. For the people the
//! build embeds `assets/elves.bin` if it is there, else the committed
//! `assets/figures.bin` (see `build.rs` and `assets/README.md`). The animals
//! are the committed `assets/beasts.bin`: "LSBS", a u8 count, then per
//! animal a u32 length and an LSFG file of its own skeleton, clips, and one
//! body. Every number is little-endian; a rest is f32 x 4 rotation then
//! f32 x 3 translation:
//!
//! ```text
//! "LSFG" u32 version (1 or 2)
//! u16 joints, each: u8 name length, name, u8 parent (255: none, else an
//!     earlier joint), the rest the clips were made for
//! u8 clips, each: u8 name length, name, f32 seconds per loop, f32 metres
//!     travelled per loop, u16 samples, u8 per joint (1 if its translation
//!     moves), then i16 x 4 rotation per sample per joint, then per joint
//!     f32 x 3 translation for every sample if it moves, else once
//! u8 characters, each: f32 stride scale, then per joint its own rest and
//!     f32 x 12 inverse bind matrix rows; u32 vertices, each: f32 x 3
//!     position, i8 x 4 normal (w unused), u16 x 2 texture coordinate,
//!     u8 x 4 joint indices, u8 x 4 weights summing to 255; u32 indices,
//!     each u16, three per triangle; u32 length and a PNG base colour
//! ```
//!
//! In version 2 the texture's alpha is how much of a texel takes the
//! player's colour. Version 1 has no such mask: its dark grey suit is found
//! by colour when the asset loads.
//!
//! Clip samples are evenly spaced over the loop, the last repeating the
//! first. A character plays a clip by turning each joint as far from its
//! own rest as the clip turns it from the clips' rest, and moving it as far,
//! scaled by how long its bone is next to the clips'.

use std::sync::LazyLock;

use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, Quat, Vec3, Vec4};

use crate::draw::FogCut;

/// How many joints the people's skeleton has, the most any skeleton may
/// have, and so how many bones each figure uploads.
pub const JOINTS: usize = 65;

/// Which body a figure wears.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Character {
    Man,
    Woman,
    Deer,
    Stag,
    Fox,
    Wolf,
}

impl Character {
    pub const ALL: [Character; 6] = [
        Character::Man,
        Character::Woman,
        Character::Deer,
        Character::Stag,
        Character::Fox,
        Character::Wolf,
    ];
    /// The bodies on the people's shared skeleton.
    pub const HUMANS: [Character; 2] = [Character::Man, Character::Woman];
    /// The animals, in `assets/beasts.bin` order.
    pub const BEASTS: [Character; 4] = [
        Character::Deer,
        Character::Stag,
        Character::Fox,
        Character::Wolf,
    ];

    /// Whether it has hands to hold a weapon in.
    pub fn has_hands(self) -> bool {
        Character::HUMANS.contains(&self)
    }

    /// Which of its family's bodies it is.
    fn slot(self) -> usize {
        match self {
            Character::Woman => 1,
            _ => 0,
        }
    }
}

/// One figure to draw.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Figure {
    pub character: Character,
    /// Where the soles rest.
    pub feet: Vec3,
    /// The way it faces: 0 is +Z.
    pub yaw: f32,
    /// The colour of what the figure wears, and its hair. Skin keeps its
    /// own.
    pub color: [f32; 3],
    pub pose: Pose,
}

/// No part of any figure, in any pose, lies farther than this from its
/// feet.
pub const FIGURE_REACH: f32 = 2.5;

impl Figure {
    /// Whether fog hides it and its shadow.
    pub fn hidden_by_fog(&self, cut: &FogCut) -> bool {
        cut.hides(self.feet, FIGURE_REACH)
    }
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
    /// How far into drawing a bow: 0 not at all, 1 at full draw, the bow
    /// arm straight ahead and the string hand at the cheek. The legs keep
    /// to the gait.
    pub aim: f32,
    /// 0 standing, 1 lying on the ground: a person on its back, an animal
    /// on its side. In between it is toppling about its feet.
    pub fallen: f32,
}

/// A joint other code may place things at.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Joint {
    Head,
    LeftHand,
    RightHand,
    /// Only people: the upper spine, between the shoulder blades.
    Chest,
    /// Only people.
    Hips,
}

/// Where `joint` of `figure` is in the world, and how it is turned, if
/// its body has one: an animal has no hands.
pub fn joint(figure: &Figure, joint: Joint) -> Option<Affine3A> {
    let f = family(figure.character);
    let j = match (joint, f.rig) {
        (Joint::Head, _) => f.head?,
        (Joint::LeftHand, Some(rig)) => rig.left.hand,
        (Joint::RightHand, Some(rig)) => rig.right.hand,
        (Joint::Chest, Some(rig)) => rig.chest,
        (Joint::Hips, Some(rig)) => rig.pelvis,
        (_, None) => return None,
    };
    f.world(figure).get(j).copied()
}

/// Takes `figure` standing upright to where its `Pose::fallen` puts it, so
/// what it carries can fall with it.
pub fn toppled(figure: &Figure) -> Affine3A {
    family(figure.character).toppled(figure)
}

/// How far the chest turns at full draw, side-on to the shot: negative
/// brings the left shoulder forward.
const DRAW_TWIST: f32 = -0.45;
/// The bow arm at full draw points this way from the shoulder, in the
/// figure's frame: +Z ahead, +X its left.
const BOW_ARM: Vec3 = Vec3::new(-0.2, 0.08, 1.0);
/// The string hand at full draw sits this far from the head joint, at the
/// right cheek.
const CHEEK: Vec3 = Vec3::new(-0.05, 0.03, 0.07);
/// Which way each elbow bends at full draw: the bow arm's out and down, the
/// string arm's out to the right and back.
const BOW_ELBOW: Vec3 = Vec3::new(1.0, -1.0, 0.0);
const STRING_ELBOW: Vec3 = Vec3::new(-1.0, 0.15, -0.8);

/// How many stride cycles cover a metre for `character` at `speed`, so the
/// planted foot keeps pace with the ground.
pub fn cycles_per_metre(character: Character, speed: f32) -> f32 {
    let f = family(character);
    let body = f.body(character);
    let w = f.ground(body, speed);
    let moving: f32 = LOCOMOTION.iter().map(|&c| w[c as usize]).sum();
    let travel = if moving > 0.0 {
        LOCOMOTION
            .iter()
            .map(|&c| w[c as usize] * f.clips[c as usize].travel)
            .sum::<f32>()
            / moving
    } else {
        // Standing still is walking's stride, slowed to nothing.
        f.clips[Clip::Walk as usize].travel
    };
    1.0 / (travel * body.stride)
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
/// An animal's clips for the same five: a gallop serves both faster gaits.
const BEAST_CLIP_NAMES: [&str; 5] = ["Idle", "Walk", "Gallop", "Gallop", "Gallop_Jump"];
/// From slowest to fastest; each is sampled at the shared `Pose::phase`.
const LOCOMOTION: [Clip; 3] = [Clip::Walk, Clip::Jog, Clip::Sprint];

/// A character vertex as the GPU reads it.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub(crate) struct SkinVertex {
    pub pos: [f32; 3],
    pub normal: [i8; 4],
    pub uv: [u16; 2],
    pub joints: [u8; 4],
    pub weights: [u8; 4],
}

#[derive(Clone, Debug)]
struct Track {
    /// Joints per sample.
    joints: usize,
    seconds: f32,
    /// Metres per loop at the clips' own size; 0 for clips that stay put.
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
        let (a, b) = (i * self.joints + j, (i + 1) * self.joints + j);
        (
            self.rotations[a].slerp(self.rotations[b], t),
            self.translations[a].lerp(self.translations[b], t),
        )
    }

    fn natural_speed(&self, stride: f32) -> f32 {
        self.travel * stride / self.seconds
    }
}

/// An RGBA8 sRGB image.
#[derive(Debug)]
pub(crate) struct Image {
    pub size: u32,
    pub pixels: Vec<u8>,
}

impl Image {
    /// This image, then each half-size reduction of it down to one texel.
    pub(crate) fn mips(&self) -> Vec<Image> {
        let mut out: Vec<Image> = Vec::new();
        let mut size = self.size;
        let mut pixels = self.pixels.clone();
        loop {
            let half = (size / 2).max(1);
            let next = (size > 1).then(|| {
                let at =
                    |x: u32, y: u32, c: u32| u32::from(pixels[((y * size + x) * 4 + c) as usize]);
                (0..half * half * 4)
                    .map(|i| {
                        let (p, c) = (i / 4, i % 4);
                        let (x, y) = (p % half * 2, p / half * 2);
                        ((at(x, y, c)
                            + at(x + 1, y, c)
                            + at(x, y + 1, c)
                            + at(x + 1, y + 1, c)
                            + 2)
                            / 4) as u8
                    })
                    .collect::<Vec<u8>>()
            });
            out.push(Image { size, pixels });
            match next {
                Some(n) => {
                    pixels = n;
                    size = half;
                }
                None => return out,
            }
        }
    }
}

/// One character's mesh, bind, rest, and texture.
#[derive(Debug)]
pub(crate) struct Body {
    pub vertices: Vec<SkinVertex>,
    pub indices: Vec<u16>,
    pub albedo: Image,
    inverse_bind: Vec<Affine3A>,
    /// Per joint: the turn from the clips' rest to this body's, this body's
    /// rest translation, and how much longer its bone is.
    retarget: Vec<(Quat, Vec3, f32)>,
    /// How much longer this body's legs are than the clips': its strides
    /// cover that much more ground.
    stride: f32,
    /// How far the airborne loop's lowest point hangs below its root: in
    /// the air the figure rises by this much, so on take-off and landing
    /// its feet don't dip into the ground.
    lift: f32,
    /// How far lying flat at rest would sink below its feet: a fallen
    /// figure rises by this much, so its back rests on the ground.
    lie: f32,
}

/// The joints of one arm, shoulder to wrist.
#[derive(Copy, Clone, Debug)]
struct Arm {
    upper: usize,
    lower: usize,
    hand: usize,
}

/// The joints drawing a bow moves.
#[derive(Copy, Clone, Debug)]
struct Rig {
    pelvis: usize,
    chest: usize,
    neck: usize,
    head: usize,
    left: Arm,
    right: Arm,
}

#[derive(Debug)]
pub(crate) struct Figures {
    /// Only tests look joints up by name.
    #[cfg(test)]
    names: Vec<String>,
    /// How many joints the skeleton has, at most `JOINTS`.
    joints: usize,
    /// The arms a bow is drawn with, if it has any.
    rig: Option<Rig>,
    head: Option<usize>,
    parents: Vec<Option<usize>>,
    /// The rest the clips were made for.
    reference: Vec<(Quat, Vec3)>,
    clips: Vec<Track>,
    bodies: Vec<Body>,
}

/// The asset `build.rs` picked.
const ASSET: &[u8] = include_bytes!(env!("LIGHTSEEK_FIGURES"));
const BEAST_ASSET: &[u8] = include_bytes!("../assets/beasts.bin");

static FIGURES: LazyLock<Figures> = LazyLock::new(|| {
    Figures::parse(ASSET)
        .expect("the embedded asset parses: `the_embedded_figures_parse` checks it")
});

static BEASTS: LazyLock<Vec<Figures>> = LazyLock::new(|| {
    Figures::parse_beasts(BEAST_ASSET)
        .expect("the embedded animals parse: `the_embedded_animals_parse` checks it")
});

pub(crate) fn figures() -> &'static Figures {
    &FIGURES
}

/// The skeleton, clips, and bodies `character` is one of.
fn family(character: Character) -> &'static Figures {
    match Character::BEASTS.iter().position(|&b| b == character) {
        Some(i) => &BEASTS[i],
        None => figures(),
    }
}

/// `character`'s mesh and texture.
pub(crate) fn body(character: Character) -> &'static Body {
    family(character).body(character)
}

/// Each bone's transform from the bind pose to where `figure` puts it.
pub(crate) fn palette(figure: &Figure) -> [Affine3A; JOINTS] {
    family(figure.character).palette(figure)
}

/// Why `assets/figures.bin` could not be read.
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
    Characters(usize),
    Texture,
    MissingJoint(&'static str),
    Beasts(usize),
}

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0 }
    }

    /// How many bytes are still to read.
    pub(crate) fn left(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8], BadAsset> {
        let end = self.at.checked_add(n).ok_or(BadAsset::Truncated)?;
        let out = self.bytes.get(self.at..end).ok_or(BadAsset::Truncated)?;
        self.at = end;
        Ok(out)
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], BadAsset> {
        self.take(N)?.try_into().map_err(|_| BadAsset::Truncated)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, BadAsset> {
        Ok(self.array::<1>()?[0])
    }

    pub(crate) fn u16(&mut self) -> Result<usize, BadAsset> {
        Ok(usize::from(u16::from_le_bytes(self.array()?)))
    }

    pub(crate) fn u32(&mut self) -> Result<usize, BadAsset> {
        usize::try_from(u32::from_le_bytes(self.array()?)).map_err(|_| BadAsset::Truncated)
    }

    pub(crate) fn f32(&mut self) -> Result<f32, BadAsset> {
        Ok(f32::from_le_bytes(self.array()?))
    }

    pub(crate) fn vec3(&mut self) -> Result<Vec3, BadAsset> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn vec4(&mut self) -> Result<Vec4, BadAsset> {
        Ok(Vec4::new(
            self.f32()?,
            self.f32()?,
            self.f32()?,
            self.f32()?,
        ))
    }

    fn rest(&mut self) -> Result<(Quat, Vec3), BadAsset> {
        Ok((Quat::from_vec4(self.vec4()?).normalize(), self.vec3()?))
    }

    fn name(&mut self) -> Result<String, BadAsset> {
        let n = usize::from(self.u8()?);
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
}

impl Figures {
    /// The people's asset.
    pub(crate) fn parse(bytes: &[u8]) -> Result<Figures, BadAsset> {
        Self::parse_family(bytes, CLIP_NAMES, &Character::HUMANS, true)
    }

    /// The animals' asset, one family per animal in `Character::BEASTS`
    /// order.
    pub(crate) fn parse_beasts(bytes: &[u8]) -> Result<Vec<Figures>, BadAsset> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(4)? != b"LSBS" {
            return Err(BadAsset::Magic);
        }
        let count = usize::from(r.u8()?);
        if count != Character::BEASTS.len() {
            return Err(BadAsset::Beasts(count));
        }
        Character::BEASTS
            .iter()
            .map(|&c| {
                let n = r.u32()?;
                Self::parse_family(r.take(n)?, BEAST_CLIP_NAMES, &[c], false)
            })
            .collect()
    }

    /// An LSFG file of `characters`' bodies on one skeleton, playing
    /// `clip_names`. A `rigged` skeleton has the arms and chest a bow is
    /// drawn with, and exactly `JOINTS` joints.
    fn parse_family(
        bytes: &[u8],
        clip_names: [&'static str; 5],
        characters: &[Character],
        rigged: bool,
    ) -> Result<Figures, BadAsset> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(4)? != b"LSFG" {
            return Err(BadAsset::Magic);
        }
        let masked = match r.u32()? {
            1 => false,
            2 => true,
            _ => return Err(BadAsset::Magic),
        };
        let joints = r.u16()?;
        if joints == 0 || joints > JOINTS || (rigged && joints != JOINTS) {
            return Err(BadAsset::Joints(joints));
        }
        let mut names: Vec<String> = Vec::with_capacity(joints);
        let mut parents = Vec::with_capacity(joints);
        let mut reference = Vec::with_capacity(joints);
        for j in 0..joints {
            names.push(r.name()?);
            let p = usize::from(r.u8()?);
            parents.push(match p {
                255 => None,
                p if p < j => Some(p),
                _ => return Err(BadAsset::Parent(j)),
            });
            reference.push(r.rest()?);
        }

        let find = |name: &'static str| {
            names
                .iter()
                .position(|n| n == name)
                .ok_or(BadAsset::MissingJoint(name))
        };
        let arm = |side: &str| -> Result<Arm, BadAsset> {
            let [upper, lower, hand] = match side {
                "l" => ["upperarm_l", "lowerarm_l", "hand_l"],
                _ => ["upperarm_r", "lowerarm_r", "hand_r"],
            };
            Ok(Arm {
                upper: find(upper)?,
                lower: find(lower)?,
                hand: find(hand)?,
            })
        };
        let rig = if rigged {
            Some(Rig {
                pelvis: find("pelvis")?,
                chest: find("spine_03")?,
                neck: find("neck_01")?,
                head: find("Head")?,
                left: arm("l")?,
                right: arm("r")?,
            })
        } else {
            None
        };
        let head = find("Head").ok();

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
                    joints,
                    seconds,
                    travel,
                    samples,
                    rotations,
                    translations,
                },
            ));
        }
        let mut clips = Vec::with_capacity(clip_names.len());
        for want in clip_names {
            let track = found
                .iter()
                .find(|(n, _)| n == want)
                .ok_or(BadAsset::MissingClip(want))?;
            clips.push(track.1.clone());
        }

        let count = usize::from(r.u8()?);
        if count != characters.len() {
            return Err(BadAsset::Characters(count));
        }
        let mut bodies = Vec::with_capacity(count);
        for _ in 0..count {
            let mut body = Self::parse_body(&mut r, &reference, joints)?;
            if !masked {
                mask_suit(&mut body.albedo);
            }
            bodies.push(body);
        }
        let mut f = Figures {
            #[cfg(test)]
            names,
            joints,
            rig,
            head,
            parents,
            reference,
            clips,
            bodies,
        };
        for &c in characters {
            let lift = f.lowest_in_the_air(c);
            f.bodies[c.slot()].lift = lift;
            let lie = f.lowest_lying(c);
            f.bodies[c.slot()].lie = lie;
        }
        Ok(f)
    }

    fn parse_body(
        r: &mut Reader<'_>,
        reference: &[(Quat, Vec3)],
        joints: usize,
    ) -> Result<Body, BadAsset> {
        let stride = r.f32()?;
        let mut retarget = Vec::with_capacity(joints);
        let mut inverse_bind = Vec::with_capacity(joints);
        for &(ref_r, ref_t) in reference {
            let (rot, t) = r.rest()?;
            let ratio = if ref_t.length() > 1e-6 {
                t.length() / ref_t.length()
            } else {
                1.0
            };
            retarget.push((ref_r.inverse() * rot, t, ratio));
            let rows = [r.vec4()?, r.vec4()?, r.vec4()?];
            inverse_bind.push(affine_from_rows(rows));
        }
        let count = r.u32()?;
        let mut vertices = Vec::with_capacity(count.min(u16::MAX.into()));
        for v in 0..count {
            let pos = [r.f32()?, r.f32()?, r.f32()?];
            let normal = r.array::<4>()?.map(|b| b as i8);
            let uv = [r.u16()?, r.u16()?].map(|c| c as u16);
            let bones: [u8; 4] = r.array()?;
            let weights: [u8; 4] = r.array()?;
            let sum: u32 = weights.iter().map(|&w| u32::from(w)).sum();
            if bones.iter().any(|&j| usize::from(j) >= joints) || sum != 255 {
                return Err(BadAsset::Vertex(v));
            }
            vertices.push(SkinVertex {
                pos,
                normal,
                uv,
                joints: bones,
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
        let png = r.u32()?;
        let albedo = decode(r.take(png)?).ok_or(BadAsset::Texture)?;
        Ok(Body {
            vertices,
            indices,
            albedo,
            inverse_bind,
            retarget,
            stride,
            lift: 0.0,
            lie: 0.0,
        })
    }

    pub(crate) fn body(&self, c: Character) -> &Body {
        &self.bodies[c.slot()]
    }

    /// The lowest the airborne loop reaches below its root, as a positive
    /// distance.
    fn lowest_in_the_air(&self, character: Character) -> f32 {
        let jump = &self.clips[Clip::Jump as usize];
        let lowest = (0..jump.samples)
            .map(|i| {
                let pose = Pose {
                    air: 1.0,
                    clock: jump.seconds * i as f32 / (jump.samples - 1) as f32,
                    ..Pose::default()
                };
                let figure = Figure {
                    character,
                    feet: Vec3::ZERO,
                    yaw: 0.0,
                    color: [0.0; 3],
                    pose,
                };
                self.skin(character, &self.palette(&figure))
                    .map(|p| p.y)
                    .fold(f32::INFINITY, f32::min)
            })
            .fold(0.0, f32::min);
        -lowest
    }

    /// The lowest a figure lying at rest reaches below its feet, as a
    /// positive distance.
    fn lowest_lying(&self, character: Character) -> f32 {
        let figure = Figure {
            character,
            feet: Vec3::ZERO,
            yaw: 0.0,
            color: [0.0; 3],
            pose: Pose {
                fallen: 1.0,
                ..Pose::default()
            },
        };
        let lowest = self
            .skin(character, &self.palette(&figure))
            .map(|p| p.y)
            .fold(0.0, f32::min);
        -lowest
    }

    /// Takes `figure` standing upright to where its fall puts it: turned
    /// about its feet, onto its back or side, and raised to rest on the
    /// ground.
    fn toppled(&self, figure: &Figure) -> Affine3A {
        let fallen = figure.pose.fallen.clamp(0.0, 1.0);
        if fallen == 0.0 {
            return Affine3A::IDENTITY;
        }
        let body = self.body(figure.character);
        let angle = fallen * std::f32::consts::FRAC_PI_2;
        // +Z is ahead, +X its left: a person tips back, an animal rolls.
        let tip = if self.rig.is_some() {
            Quat::from_rotation_x(-angle)
        } else {
            Quat::from_rotation_z(angle)
        };
        let turn = Quat::from_rotation_y(figure.yaw);
        Affine3A::from_translation(figure.feet + Vec3::Y * body.lie * fallen)
            * Affine3A::from_quat(turn * tip * turn.inverse())
            * Affine3A::from_translation(-figure.feet)
    }

    /// Every vertex of `character` as `palette` places it, as the GPU does.
    pub(crate) fn skin<'a>(
        &'a self,
        character: Character,
        palette: &'a [Affine3A; JOINTS],
    ) -> impl Iterator<Item = Vec3> + 'a {
        self.body(character).vertices.iter().map(move |v| {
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
    fn ground(&self, body: &Body, speed: f32) -> [f32; 5] {
        let mut w = [0.0; 5];
        let mut below = (Clip::Idle, 0.0);
        for c in LOCOMOTION {
            let v = self.clips[c as usize].natural_speed(body.stride);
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

    /// Each joint's local rotation and translation on `body` in `pose`.
    fn locals(&self, body: &Body, pose: Pose) -> [(Quat, Vec3); JOINTS] {
        let air = pose.air.clamp(0.0, 1.0);
        let mut weights = self
            .ground(body, pose.speed.max(0.0))
            .map(|w| w * (1.0 - air));
        weights[Clip::Jump as usize] = air;
        let looped = |c: Clip| (pose.clock / self.clips[c as usize].seconds).rem_euclid(1.0);
        let phase = pose.phase.rem_euclid(1.0);
        let at = [looped(Clip::Idle), phase, phase, phase, looped(Clip::Jump)];
        let mut out = [(Quat::IDENTITY, Vec3::ZERO); JOINTS];
        for (j, o) in out.iter_mut().enumerate().take(self.joints) {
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
            let (turn, rest, ratio) = body.retarget[j];
            *o = (
                Quat::from_vec4(q).normalize() * turn,
                rest + (t - self.reference[j].1) * ratio,
            );
        }
        if pose.aim > 0.0
            && let Some(rig) = self.rig
        {
            self.draw_bow(rig, &mut out, pose.aim.min(1.0));
        }
        out
    }

    /// Each joint's transform from `locals`, the skeleton set down at
    /// `place`.
    fn posed(&self, locals: &[(Quat, Vec3); JOINTS], place: Affine3A) -> [Affine3A; JOINTS] {
        let mut out = [Affine3A::IDENTITY; JOINTS];
        for (j, &(r, t)) in locals.iter().enumerate().take(self.joints) {
            let local = Affine3A::from_rotation_translation(r, t);
            out[j] = match self.parents[j] {
                Some(p) => out[p] * local,
                None => place * local,
            };
        }
        out
    }

    /// Turns joint `j` by `turn` in the figure's frame, carrying its
    /// children along.
    fn turn(&self, locals: &mut [(Quat, Vec3); JOINTS], j: usize, turn: Quat) {
        let posed = self.posed(locals, Affine3A::IDENTITY);
        let parent = self.parents[j].map_or(Quat::IDENTITY, |p| {
            Quat::from_mat3a(&posed[p].matrix3).normalize()
        });
        let r = &mut locals[j].0;
        *r = (parent.inverse() * turn * parent * *r).normalize();
    }

    /// Bends `arm` so its wrist reaches `target`, the elbow toward `pole`,
    /// as near as the arm's length allows.
    fn reach(&self, locals: &mut [(Quat, Vec3); JOINTS], arm: Arm, target: Vec3, pole: Vec3) {
        let at = |locals: &[(Quat, Vec3); JOINTS], j: usize| -> Vec3 {
            self.posed(locals, Affine3A::IDENTITY)[j].translation.into()
        };
        let (shoulder, elbow, wrist) = (
            at(locals, arm.upper),
            at(locals, arm.lower),
            at(locals, arm.hand),
        );
        let (upper, lower) = (shoulder.distance(elbow), elbow.distance(wrist));
        let to = target - shoulder;
        let reach = to.length().clamp(1e-4, (upper + lower) * 0.999);
        let dir = to.normalize_or(Vec3::Z);
        let bend = pole.reject_from_normalized(dir).normalize_or(Vec3::Y);
        let cos = ((upper * upper + reach * reach - lower * lower) / (2.0 * upper * reach))
            .clamp(-1.0, 1.0);
        let want_elbow = shoulder + (dir * cos + bend * (1.0 - cos * cos).sqrt()) * upper;
        let want_wrist = shoulder + dir * reach;
        let arc = |from: Vec3, to: Vec3| {
            Quat::from_rotation_arc(from.normalize_or(Vec3::Z), to.normalize_or(Vec3::Z))
        };
        self.turn(
            locals,
            arm.upper,
            arc(elbow - shoulder, want_elbow - shoulder),
        );
        let elbow = at(locals, arm.lower);
        let wrist = at(locals, arm.hand);
        self.turn(locals, arm.lower, arc(wrist - elbow, want_wrist - elbow));
    }

    /// Blends the upper body toward full draw by `aim`: the chest turned
    /// side-on, the head still ahead, the bow arm straight out at shoulder
    /// height, and the string hand at the cheek.
    fn draw_bow(&self, rig: Rig, locals: &mut [(Quat, Vec3); JOINTS], aim: f32) {
        let mut full = *locals;
        self.turn(&mut full, rig.chest, Quat::from_rotation_y(DRAW_TWIST));
        self.turn(&mut full, rig.neck, Quat::from_rotation_y(-DRAW_TWIST));
        let posed = self.posed(&full, Affine3A::IDENTITY);
        let shoulder = Vec3::from(posed[rig.left.upper].translation);
        let length = Vec3::from(posed[rig.left.lower].translation).distance(shoulder)
            + Vec3::from(posed[rig.left.hand].translation)
                .distance(posed[rig.left.lower].translation.into());
        let bow = shoulder + BOW_ARM.normalize() * length;
        self.reach(&mut full, rig.left, bow, BOW_ELBOW);
        let cheek = Vec3::from(posed[rig.head].translation) + CHEEK;
        self.reach(&mut full, rig.right, cheek, STRING_ELBOW);
        for j in [
            rig.chest,
            rig.neck,
            rig.left.upper,
            rig.left.lower,
            rig.right.upper,
            rig.right.lower,
        ] {
            locals[j].0 = locals[j].0.slerp(full[j].0, aim);
        }
    }

    /// Each joint's transform in the world for `figure`.
    fn world(&self, figure: &Figure) -> [Affine3A; JOINTS] {
        let body = self.body(figure.character);
        let place = self.toppled(figure)
            * Affine3A::from_rotation_translation(
                Quat::from_rotation_y(figure.yaw),
                figure.feet + Vec3::Y * body.lift * figure.pose.air.clamp(0.0, 1.0),
            );
        self.posed(&self.locals(body, figure.pose), place)
    }

    /// Each bone's transform from the bind pose to where `figure` puts it in
    /// the world.
    pub(crate) fn palette(&self, figure: &Figure) -> [Affine3A; JOINTS] {
        let body = self.body(figure.character);
        let mut out = self.world(figure);
        for (o, ibm) in out.iter_mut().zip(&body.inverse_bind) {
            *o *= *ibm;
        }
        out
    }
}

/// Sets each texel's alpha to how much it is a version 1 body's suit: dark
/// grey of low saturation, by the same measure its shader once used.
fn mask_suit(image: &mut Image) {
    let linear = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let smoothstep = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    for t in image.pixels.chunks_exact_mut(4) {
        let [r, g, b] = [t[0], t[1], t[2]].map(linear);
        let hi = r.max(g).max(b);
        let lo = r.min(g).min(b);
        let saturation = (hi - lo) / hi.max(1e-4);
        let suit = (1.0 - smoothstep(0.25, 0.4, saturation)) * (1.0 - smoothstep(0.12, 0.2, hi));
        t[3] = (suit * 255.0).round() as u8;
    }
}

/// A PNG as RGBA8, if it is square with a power-of-two side.
pub(crate) fn decode(png_bytes: &[u8]) -> Option<Image> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    if w != h || !w.is_power_of_two() {
        return None;
    }
    let texels = (w * h) as usize;
    let pixels = match info.color_type {
        png::ColorType::Rgba => buf.get(..texels * 4)?.to_vec(),
        png::ColorType::Rgb => buf
            .get(..texels * 3)?
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        _ => return None,
    };
    Some(Image { size: w, pixels })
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

    fn figure(character: Character, feet: Vec3, yaw: f32, pose: Pose) -> Figure {
        Figure {
            character,
            feet,
            yaw,
            color: BLUE,
            pose,
        }
    }

    /// Every vertex where the GPU would put it.
    fn skin(f: &Figure) -> Vec<Vec3> {
        let m = figures();
        m.skin(f.character, &m.palette(f)).collect()
    }

    fn joint_index(name: &str) -> usize {
        figures()
            .names
            .iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("no joint {name}"))
    }

    /// Where joint `name` sits in the world for `f`.
    fn joint_at(f: &Figure, name: &str) -> Vec3 {
        let m = figures();
        let j = joint_index(name);
        (m.palette(f)[j] * m.body(f.character).inverse_bind[j].inverse())
            .translation
            .into()
    }

    fn natural(character: Character, c: Clip) -> f32 {
        figures().clips[c as usize].natural_speed(figures().body(character).stride)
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
    fn every_figure_lies_within_its_reach_of_its_feet() {
        let feet = Vec3::new(1.0, 2.0, -3.0);
        let mut farthest: f32 = 0.0;
        for c in Character::ALL {
            let poses = phases()
                .flat_map(|p| [walking(p, 1.4), walking(p, 4.0), walking(p, 7.0)])
                .chain([0.0, 0.5, 1.0].map(|t| Pose {
                    air: t,
                    aim: t,
                    fallen: t,
                    ..Pose::default()
                }));
            for pose in poses {
                for yaw in [0.0, 1.0, -2.5] {
                    let f = figure(c, feet, yaw, pose);
                    let m = family(c);
                    for p in m.skin(c, &m.palette(&f)) {
                        farthest = farthest.max(p.distance(feet));
                    }
                }
            }
        }
        assert!(farthest <= FIGURE_REACH, "{farthest}");
        assert!(farthest > 0.6 * FIGURE_REACH, "{farthest}: reach is loose");
    }

    #[test]
    fn fog_hides_a_figure_only_wholly_past_its_end() {
        let f = |z: f32| figure(Character::Man, Vec3::new(0.0, 0.0, z), 0.0, Pose::default());
        let cut = FogCut {
            eye: Vec3::ZERO,
            end: 100.0,
            lean: 0.0,
        };
        assert!(f(103.0).hidden_by_fog(&cut));
        assert!(!f(102.0).hidden_by_fog(&cut));
    }

    #[test]
    fn the_embedded_figures_parse() {
        let m = Figures::parse(ASSET).unwrap();
        assert_eq!(m.names.len(), JOINTS);
        assert_eq!(m.clips.len(), CLIP_NAMES.len());
        for c in Character::HUMANS {
            let b = m.body(c);
            assert!(b.vertices.len() > 1000 && b.indices.len().is_multiple_of(3));
            assert!(
                b.vertices
                    .iter()
                    .all(|v| v.weights.iter().map(|&w| u32::from(w)).sum::<u32>() == 255)
            );
            let bind: Vec<Vec3> = b.vertices.iter().map(|v| Vec3::from_array(v.pos)).collect();
            assert!(
                (high(&bind) - AVATAR_HEIGHT).abs() < 1e-3,
                "{c:?} {}",
                high(&bind)
            );
            assert!(low(&bind).abs() < 0.01, "{c:?} {}", low(&bind));
            assert_eq!(
                b.albedo.pixels.len(),
                (b.albedo.size * b.albedo.size * 4) as usize
            );
        }
        for c in LOCOMOTION {
            assert!(m.clips[c as usize].travel > 0.0, "{c:?} travels");
        }
    }

    #[test]
    fn truncated_or_foreign_bytes_are_refused() {
        let bytes = ASSET;
        assert_eq!(
            Figures::parse(&bytes[..bytes.len() - 1]).unwrap_err(),
            BadAsset::Truncated
        );
        assert_eq!(
            Figures::parse(b"GLTF\x01\0\0\0").unwrap_err(),
            BadAsset::Magic
        );
        assert_eq!(Figures::parse(&[]).unwrap_err(), BadAsset::Truncated);
    }

    #[test]
    fn a_version_one_suit_is_masked_for_dye_and_skin_is_not() {
        let mut image = Image {
            size: 2,
            pixels: [
                [40, 40, 44, 255],    // dark grey suit
                [200, 140, 100, 255], // skin
                [97, 66, 31, 255],    // saturated brown
                [230, 230, 230, 255], // pale grey
            ]
            .concat(),
        };
        mask_suit(&mut image);
        let alpha: Vec<u8> = image.pixels.iter().skip(3).step_by(4).copied().collect();
        assert_eq!(alpha, [255, 0, 0, 0]);
    }

    #[test]
    fn an_unknown_version_is_refused() {
        let mut bytes = ASSET.to_vec();
        bytes[4] = 3;
        assert_eq!(Figures::parse(&bytes).unwrap_err(), BadAsset::Magic);
    }

    #[test]
    fn each_mip_halves_the_last_and_keeps_its_average() {
        let mips = figures().body(Character::Man).albedo.mips();
        let side = figures().body(Character::Man).albedo.size;
        assert_eq!(mips.len(), side.trailing_zeros() as usize + 1);
        let mean = |i: &Image| {
            i.pixels
                .iter()
                .step_by(4)
                .map(|&r| f32::from(r))
                .sum::<f32>()
                / (i.size * i.size) as f32
        };
        for (i, m) in mips.iter().enumerate() {
            assert_eq!(m.size, side >> i);
            assert!((mean(m) - mean(&mips[0])).abs() < 2.0, "mip {i}");
        }
    }

    #[test]
    fn at_rest_a_figure_stands_on_its_feet_about_as_tall_as_the_body() {
        for c in Character::HUMANS {
            let feet = Vec3::new(1.0, 2.0, -3.0);
            let points = skin(&figure(c, feet, 0.4, Pose::default()));
            assert!(
                (low(&points) - feet.y).abs() < 0.02,
                "{c:?} {}",
                low(&points)
            );
            let tall = high(&points) - feet.y;
            assert!(
                (0.9 * AVATAR_HEIGHT..=AVATAR_HEIGHT * 1.02).contains(&tall),
                "{c:?} {tall}"
            );
            let hips = joint_at(&figure(c, feet, 0.4, Pose::default()), "pelvis");
            assert!(Vec3::new(hips.x - feet.x, 0.0, hips.z - feet.z).length() < 0.05);
        }
    }

    #[test]
    fn a_figure_faces_its_yaw() {
        for c in Character::HUMANS {
            for yaw in [0.0, 1.0, -2.5, PI] {
                for pose in [Pose::default(), walking(0.3, 2.0)] {
                    let f = figure(c, Vec3::new(3.0, 0.0, -1.0), yaw, pose);
                    // At rest one foot turns out, so take both together.
                    let toes: Vec3 = ["l", "r"]
                        .iter()
                        .map(|side| {
                            joint_at(&f, &format!("ball_{side}"))
                                - joint_at(&f, &format!("foot_{side}"))
                        })
                        .sum();
                    let flat = Vec3::new(toes.x, 0.0, toes.z).normalize();
                    assert!(
                        flat.dot(facing(yaw)) > 0.85,
                        "{c:?} yaw {yaw}: toes point {flat}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_stride_touches_the_ground_without_sinking_into_it() {
        // Jogging and sprinting have a moment with both feet up, and blends
        // between clips push a toe a little through the floor.
        for c in Character::HUMANS {
            for speed in [
                0.3,
                natural(c, Clip::Walk),
                2.0,
                natural(c, Clip::Jog),
                4.0,
                6.0,
            ] {
                let lows: Vec<f32> = phases()
                    .map(|phase| low(&skin(&figure(c, Vec3::ZERO, 0.7, walking(phase, speed)))))
                    .collect();
                let deepest = lows.iter().copied().fold(f32::INFINITY, f32::min);
                let highest = lows.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                assert!(
                    deepest > -0.07 && deepest < 0.01,
                    "{c:?} speed {speed}: lowest {deepest}"
                );
                assert!(highest < 0.2, "{c:?} speed {speed}: floats {highest} up");
            }
        }
    }

    #[test]
    fn at_phase_zero_the_left_foot_leads_at_every_gait() {
        for c in Character::HUMANS {
            for speed in [
                natural(c, Clip::Walk),
                1.5,
                natural(c, Clip::Jog),
                natural(c, Clip::Sprint),
            ] {
                for yaw in [0.0, 2.0] {
                    let f = figure(c, Vec3::ZERO, yaw, walking(0.0, speed));
                    let lead = (joint_at(&f, "foot_l") - joint_at(&f, "foot_r")).dot(facing(yaw));
                    assert!(lead > 0.1, "{c:?} speed {speed}: left foot {lead} ahead");
                    let half = figure(c, Vec3::ZERO, yaw, walking(0.5, speed));
                    let lead =
                        (joint_at(&half, "foot_l") - joint_at(&half, "foot_r")).dot(facing(yaw));
                    assert!(
                        lead < -0.1,
                        "{c:?} speed {speed}: half a cycle on, the right leads"
                    );
                }
            }
        }
    }

    #[test]
    fn a_moving_figure_strides_and_a_standing_one_does_not() {
        let c = Character::Woman;
        let stand = skin(&figure(c, Vec3::ZERO, 0.0, Pose::default()));
        let later = skin(&figure(
            c,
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
        let run = skin(&figure(c, Vec3::ZERO, 0.0, walking(0.25, 4.0)));
        assert!(apart(&stand, &run) > 0.15, "{}", apart(&stand, &run));
    }

    #[test]
    fn the_loop_closes_so_the_stride_never_hitches() {
        let c = Character::Man;
        for speed in [natural(c, Clip::Walk), 2.0, 4.0] {
            let a = skin(&figure(c, Vec3::ZERO, 0.0, walking(0.0, speed)));
            let b = skin(&figure(c, Vec3::ZERO, 0.0, walking(0.9999, speed)));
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
        for c in Character::HUMANS {
            let rest = figure(c, Vec3::ZERO, 0.0, Pose::default());
            for air in [0.2, 0.5, 1.0] {
                for clock in [0.0, 0.6, 1.3, 2.2] {
                    let f = figure(
                        c,
                        Vec3::ZERO,
                        0.0,
                        Pose {
                            air,
                            clock,
                            ..Pose::default()
                        },
                    );
                    let l = low(&skin(&f));
                    assert!(l > -0.02, "{c:?} air {air} at {clock}: {l}");
                    if air == 1.0 {
                        let knee = joint_at(&f, "calf_l").y;
                        assert!(
                            knee > joint_at(&rest, "calf_l").y + 0.05,
                            "{c:?} at {clock}: knee at {knee}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_skeleton_stays_whole_in_every_blend() {
        // Bones keep their own length however clips mix: a broken blend, a
        // bad retarget, or a mis-ordered skeleton tears the mesh apart.
        let m = figures();
        for c in Character::HUMANS {
            let bone = |f: &Figure, j: usize| {
                let p = m.parents[j].expect("not a root");
                let at =
                    |k: usize| (m.palette(f)[k] * m.body(c).inverse_bind[k].inverse()).translation;
                at(j).distance(at(p))
            };
            let bind = |j: usize| {
                let p = m.parents[j].expect("not a root");
                let at = |k: usize| m.body(c).inverse_bind[k].inverse().translation;
                at(j).distance(at(p))
            };
            for pose in [
                Pose::default(),
                walking(0.3, 1.5),
                walking(0.7, 3.6),
                Pose {
                    air: 0.5,
                    speed: 4.0,
                    ..Pose::default()
                },
                Pose {
                    aim: 1.0,
                    ..walking(0.4, 2.0)
                },
                Pose {
                    aim: 0.5,
                    ..Pose::default()
                },
            ] {
                let f = figure(c, Vec3::ZERO, 1.0, pose);
                // A root's children move freely: the pelvis bobs.
                let held = |j: usize| m.parents[j].is_some_and(|p| m.parents[p].is_some());
                for j in (0..JOINTS).filter(|&j| held(j)) {
                    assert!(
                        (bone(&f, j) - bind(j)).abs() < 0.01,
                        "{c:?} {} in {pose:?}",
                        m.names[j]
                    );
                }
            }
        }
    }

    #[test]
    fn at_each_clips_own_speed_a_loop_covers_its_own_ground() {
        for character in Character::HUMANS {
            for c in LOCOMOTION {
                let t = &figures().clips[c as usize];
                let v = natural(character, c);
                let per_second = cycles_per_metre(character, v) * v;
                assert!((per_second * t.seconds - 1.0).abs() < 1e-3, "{c:?}");
            }
            assert!(cycles_per_metre(character, 0.0).is_finite());
            assert!(cycles_per_metre(character, 0.0) > 0.0);
            assert!(cycles_per_metre(character, 10.0) > 0.0);
        }
    }

    fn drawing(aim: f32, pose: Pose) -> Pose {
        Pose { aim, ..pose }
    }

    #[test]
    fn at_full_draw_the_bow_hand_is_out_ahead_and_the_string_hand_at_the_face() {
        for c in Character::HUMANS {
            for yaw in [0.0, 2.0] {
                for gait in [Pose::default(), walking(0.3, 2.0)] {
                    let at = |aim: f32, j: Joint| -> Vec3 {
                        let f = figure(c, Vec3::new(1.0, 0.0, -2.0), yaw, drawing(aim, gait));
                        joint(&f, j).unwrap().translation.into()
                    };
                    let feet = Vec3::new(1.0, 0.0, -2.0);
                    let ahead = |p: Vec3| (p - feet).dot(facing(yaw));
                    let (rest, drawn) = (at(0.0, Joint::LeftHand), at(1.0, Joint::LeftHand));
                    assert!(
                        ahead(drawn) > ahead(rest) + 0.12 && ahead(drawn) > 0.18,
                        "{c:?} bow hand {} ahead, was {}",
                        ahead(drawn),
                        ahead(rest)
                    );
                    let head = at(1.0, Joint::Head).y;
                    assert!(
                        drawn.y > rest.y + 0.15 && drawn.y < head,
                        "{c:?} bow hand raised to {} from {}, under the head at {head}",
                        drawn.y,
                        rest.y
                    );
                    let face = |aim: f32| at(aim, Joint::RightHand).distance(at(aim, Joint::Head));
                    assert!(
                        face(1.0) < 0.12 && face(1.0) < face(0.0) - 0.1,
                        "{c:?} string hand {} from the head, was {}",
                        face(1.0),
                        face(0.0)
                    );
                }
            }
        }
    }

    #[test]
    fn drawing_moves_only_the_upper_body_and_no_draw_changes_nothing() {
        let m = figures();
        for c in Character::HUMANS {
            let gait = walking(0.6, 2.5);
            let still = m.palette(&figure(c, Vec3::ZERO, 0.8, gait));
            let unset = m.palette(&figure(c, Vec3::ZERO, 0.8, drawing(-0.5, gait)));
            assert_eq!(still, unset, "nothing below zero");
            let drawn = m.palette(&figure(c, Vec3::ZERO, 0.8, drawing(1.0, gait)));
            for leg in ["thigh_l", "calf_r", "foot_l", "ball_r", "pelvis"] {
                let j = joint_index(leg);
                assert_eq!(still[j], drawn[j], "{c:?} {leg} keeps the gait");
            }
            let hand = joint_index("hand_r");
            assert_ne!(still[hand], drawn[hand]);
        }
    }

    /// Every vertex of an animal where the GPU would put it.
    fn beast_skin(f: &Figure) -> Vec<Vec3> {
        let m = family(f.character);
        m.skin(f.character, &m.palette(f)).collect()
    }

    /// How tall each animal is baked to stand, in metres.
    fn beast_height(c: Character) -> f32 {
        match c {
            Character::Deer => 1.35,
            Character::Stag => 1.6,
            Character::Fox => 0.6,
            _ => 0.95,
        }
    }

    #[test]
    fn the_embedded_animals_parse_each_on_its_own_skeleton() {
        let beasts = Figures::parse_beasts(BEAST_ASSET).unwrap();
        assert_eq!(beasts.len(), Character::BEASTS.len());
        for (f, c) in beasts.iter().zip(Character::BEASTS) {
            assert!(
                f.joints < JOINTS && f.rig.is_none() && f.head.is_some(),
                "{c:?}"
            );
            assert_eq!(f.clips.len(), BEAST_CLIP_NAMES.len());
            assert!(!f.body(c).vertices.is_empty());
        }
        assert!(!Character::Fox.has_hands() && Character::Man.has_hands());
        let foreign = Figures::parse_beasts(&BEAST_ASSET[..BEAST_ASSET.len() - 1]);
        assert_eq!(foreign.unwrap_err(), BadAsset::Truncated);
    }

    #[test]
    fn a_fallen_figure_lies_on_the_ground_by_its_feet() {
        let feet = Vec3::new(1.0, 2.0, -3.0);
        for c in Character::ALL {
            for yaw in [0.0, 1.0, -2.5] {
                let standing = figure(c, feet, yaw, Pose::default());
                let lying = figure(
                    c,
                    feet,
                    yaw,
                    Pose {
                        fallen: 1.0,
                        ..Pose::default()
                    },
                );
                let points = beast_skin(&lying);
                let (lo, hi) = (low(&points), high(&points));
                assert!((lo - feet.y).abs() < 0.02, "{c:?} yaw {yaw}: rests at {lo}");
                let tall = high(&beast_skin(&standing)) - feet.y;
                assert!(
                    hi - feet.y < 0.6 * tall,
                    "{c:?} yaw {yaw}: {} of {tall} up",
                    hi - feet.y
                );
                let head = Vec3::from(joint(&lying, Joint::Head).unwrap().translation) - feet;
                let flat = Vec3::new(head.x, 0.0, head.z);
                let back = flat.dot(facing(yaw));
                let side = flat.dot(Vec3::Y.cross(facing(yaw)));
                if c.has_hands() {
                    assert!(
                        back < -0.5 * tall,
                        "{c:?} yaw {yaw}: head {back} ahead, on its back"
                    );
                } else {
                    assert!(
                        side < -0.3 * tall,
                        "{c:?} yaw {yaw}: head {side} left, on its side"
                    );
                }
            }
        }
    }

    #[test]
    fn an_animal_stands_on_its_feet_at_its_height_facing_its_yaw() {
        for c in Character::BEASTS {
            let feet = Vec3::new(1.0, 2.0, -3.0);
            let points = beast_skin(&figure(c, feet, 0.0, Pose::default()));
            let (lo, hi) = (low(&points), high(&points));
            assert!((lo - feet.y).abs() < 0.06, "{c:?} feet at {lo}");
            let tall = hi - feet.y;
            assert!(
                (0.85 * beast_height(c)..1.1 * beast_height(c)).contains(&tall),
                "{c:?} {tall}"
            );
            for yaw in [0.0, 1.0, -2.5] {
                let f = figure(c, feet, yaw, Pose::default());
                let head = joint(&f, Joint::Head).unwrap().translation;
                let ahead = Vec3::from(head) - feet;
                let flat = Vec3::new(ahead.x, 0.0, ahead.z).normalize();
                assert!(flat.dot(facing(yaw)) > 0.8, "{c:?} yaw {yaw}: head {flat}");
                assert!(joint(&f, Joint::RightHand).is_none());
            }
        }
    }

    #[test]
    fn an_animal_walks_and_gallops_on_the_ground_and_covers_it() {
        for c in Character::BEASTS {
            let f = family(c);
            for (clip, speed) in [(Clip::Walk, 1.0), (Clip::Sprint, 4.0)] {
                let lows: Vec<f32> = phases()
                    .map(|phase| {
                        low(&beast_skin(&figure(
                            c,
                            Vec3::ZERO,
                            0.7,
                            walking(phase, speed),
                        )))
                    })
                    .collect();
                let deepest = lows.iter().copied().fold(f32::INFINITY, f32::min);
                assert!(
                    deepest > -0.1 && deepest < 0.06,
                    "{c:?} {clip:?}: lowest {deepest}"
                );
                let natural = f.clips[clip as usize].natural_speed(f.body(c).stride);
                assert!(
                    (0.3..6.0).contains(&natural),
                    "{c:?} {clip:?} goes {natural} m/s"
                );
            }
            let still = beast_skin(&figure(c, Vec3::ZERO, 0.0, Pose::default()));
            let striding = beast_skin(&figure(c, Vec3::ZERO, 0.0, walking(0.25, 2.0)));
            let moved = still
                .iter()
                .zip(&striding)
                .map(|(a, b)| a.distance(*b))
                .fold(0.0, f32::max);
            assert!(
                moved > 0.05 * beast_height(c),
                "{c:?} barely moves: {moved}"
            );
        }
    }
}
