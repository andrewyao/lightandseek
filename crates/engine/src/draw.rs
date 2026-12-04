//! What a frame draws, in terms that know nothing about the game.
//!
//! Y is up and the ground is the plane y = 0. A yaw is radians about +Y;
//! yaw 0 faces +Z and `facing(yaw)` gives the direction. Colours are sRGB in
//! [0, 1], the way a colour picker shows them.

use glam::{Mat4, Quat, Vec2, Vec3};

use crate::figure::Figure;
use crate::model::Placed;

/// A unit mesh centred on the origin. Every shape but the capsule fits the
/// cube [-0.5, 0.5]^3, so a model matrix scaling by `size` makes a shape
/// `size` across.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Box,
    /// Axis along Y, radius 0.5, height 1.
    Cylinder,
    /// Axis along Y, radius 0.5, a straight section of 1 and a hemisphere at
    /// each end: 2 tall in all.
    Capsule,
    /// Radius 0.5.
    Sphere,
    /// Axis along Y: a base of radius 0.5 at y = -0.5, the tip at 0.5.
    Cone,
    /// A ring about Y, 0.5 across and 0.3 thick: half as tall as the
    /// others, so a size scales it to `size.y * 0.3` thick.
    Torus,
    /// A thin ring about Y, 0.5 across and 0.08 thick: a hoop, a rim.
    Ring,
    /// A lumpy ball at most 0.5 from its centre: foliage, rocks, dough.
    Blob,
    /// A wedge: a flat base on y = -0.5 rising to a ridge along Z at the
    /// top. Blades, cheese, roofs.
    Prism,
}

impl Shape {
    pub const ALL: [Shape; 9] = [
        Shape::Box,
        Shape::Cylinder,
        Shape::Capsule,
        Shape::Sphere,
        Shape::Cone,
        Shape::Torus,
        Shape::Ring,
        Shape::Blob,
        Shape::Prism,
    ];
}

/// The pattern a surface shows over its colour. Patterns are generated in
/// the shader at a fixed physical scale, so a wider prop shows more bricks
/// rather than bigger ones.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum Material {
    #[default]
    Plain,
    Wood,
    Brick,
    Plaster,
    Concrete,
    Asphalt,
    Tile,
    Grass,
    Foliage,
    Fabric,
    Metal,
    Water,
    /// Lit from within: unshaded, casts no shadow, barely fogged.
    Glow,
    /// A tree's: fissured, running along the shape's Y.
    Bark,
    /// Mottled rock, flecked and veined.
    Stone,
}

impl Material {
    /// The id the shader switches on.
    pub(crate) fn id(self) -> f32 {
        f32::from(self as u8)
    }
}

/// One opaque, lit shape.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Instance {
    pub shape: Shape,
    /// Rotation, scale, and translation only: no shear. Normals rely on it.
    pub model: Mat4,
    pub color: [f32; 3],
    pub material: Material,
}

impl Instance {
    /// A plain `shape` scaled to `size`, turned by `yaw`, centred on
    /// `center`.
    pub fn new(shape: Shape, center: Vec3, size: Vec3, yaw: f32, color: [f32; 3]) -> Instance {
        Instance {
            shape,
            model: Mat4::from_scale_rotation_translation(size, Quat::from_rotation_y(yaw), center),
            color,
            material: Material::Plain,
        }
    }

    pub fn with_material(self, material: Material) -> Instance {
        Instance { material, ..self }
    }

    /// Whether fog hides it and its shadow, so drawing it changes nothing.
    /// Glow shows through fog, so it is never hidden.
    pub fn hidden_by_fog(&self, cut: &FogCut) -> bool {
        if self.material == Material::Glow {
            return false;
        }
        let stretch = self
            .model
            .x_axis
            .truncate()
            .length()
            .max(self.model.y_axis.truncate().length())
            .max(self.model.z_axis.truncate().length());
        cut.hides(self.model.w_axis.truncate(), SHAPE_REACH * stretch)
    }
}

/// What fog hides from an eye: a thing wholly past the fog's end, where fog
/// paints a surface the sky behind it, whose shadow cannot reach back in
/// either.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FogCut {
    pub eye: Vec3,
    pub end: f32,
    /// How far a shadow stretches along the ground per metre of height.
    pub lean: f32,
}

impl FogCut {
    /// Whether everything within `reach` of `center`, and the shadow it
    /// throws, lies past the fog's end.
    pub fn hides(&self, center: Vec3, reach: f32) -> bool {
        let top = (center.y + reach).max(0.0);
        center.distance(self.eye) - reach - top * self.lean > self.end
    }
}

/// No point of a unit `Shape` lies farther than this from its origin: the
/// capsule's tips are the farthest.
pub const SHAPE_REACH: f32 = 1.0;

/// A translucent fan lying on the ground, such as a seeker's catch cone.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Wedge {
    /// The apex. The fan lies in the horizontal plane through it.
    pub center: Vec3,
    /// The direction the fan opens toward.
    pub yaw: f32,
    /// Radians either side of `yaw`.
    pub half_angle: f32,
    pub radius: f32,
    /// sRGB with straight alpha.
    pub color: [f32; 4],
}

/// A look laid over a scene's light, before tone mapping: how a map is
/// colour graded. `Grade::NONE` leaves the light as it is.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Grade {
    /// Multiplies each channel: exposure and white balance.
    pub gain: [f32; 3],
    /// 1 keeps colour as it is, 0 turns it grey, above 1 deepens it.
    pub saturation: f32,
    /// Steepness about mid-grey: 1 keeps it, above 1 darkens shade and
    /// brightens light.
    pub contrast: f32,
    /// Multiplies the darkest tones, fading out by mid-grey: a tint for
    /// shade alone.
    pub shadows: [f32; 3],
}

impl Grade {
    pub const NONE: Grade = Grade {
        gain: [1.0; 3],
        saturation: 1.0,
        contrast: 1.0,
        shadows: [1.0; 3],
    };

    /// As the shaders take it: gain and saturation, then the shadow tint
    /// and contrast.
    pub(crate) fn packed(&self) -> [[f32; 4]; 2] {
        let [r, g, b] = self.gain;
        let [sr, sg, sb] = self.shadows;
        [[r, g, b, self.saturation], [sr, sg, sb, self.contrast]]
    }
}

impl Default for Grade {
    fn default() -> Grade {
        Grade::NONE
    }
}

/// Sky, ground, sun, fog, and the grade over it all.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Environment {
    /// The clear colour and the colour fog fades toward.
    pub sky: [f32; 3],
    pub ground: [f32; 3],
    /// Toward the sun. Need not be unit length.
    pub sun: Vec3,
    pub ground_material: Material,
    /// Fog starts at the first distance from the eye and is total at the
    /// second.
    pub fog: [f32; 2],
    pub grade: Grade,
}

impl Default for Environment {
    fn default() -> Environment {
        Environment {
            sky: [0.62, 0.78, 0.92],
            ground: [0.42, 0.6, 0.32],
            sun: Vec3::new(0.45, 1.0, 0.3),
            ground_material: Material::Plain,
            fog: [25.0, 90.0],
            grade: Grade::NONE,
        }
    }
}

impl Environment {
    /// Where fog becomes total, kept past where it starts.
    pub fn fog_end(&self) -> f32 {
        self.fog[1].max(self.fog[0] + 1e-3)
    }

    /// What fog hides from `eye`.
    pub fn fog_cut(&self, eye: Vec3) -> FogCut {
        let sun = self.sun.normalize_or(Vec3::Y);
        // A sun at or under the horizon throws shadows without end; past a
        // thousand to one, nothing far is ever left out anyway.
        let lean = Vec2::new(sun.x, sun.z).length() / sun.y.max(1e-3);
        FogCut {
            eye,
            end: self.fog_end(),
            lean,
        }
    }
}

/// Everything one frame draws besides the ground plane.
#[derive(Copy, Clone, Debug)]
pub struct SceneDraw<'a> {
    pub instances: &'a [Instance],
    pub models: &'a [Placed],
    pub figures: &'a [Figure],
    pub wedges: &'a [Wedge],
    pub env: Environment,
    /// A clock in seconds that water ripples by.
    pub seconds: f32,
}

/// The unit direction a yaw faces, on the ground plane.
pub fn facing(yaw: f32) -> Vec3 {
    Vec3::new(yaw.sin(), 0.0, yaw.cos())
}

/// From an avatar's feet to the top of its head.
pub const AVATAR_HEIGHT: f32 = 0.98;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaw_zero_faces_plus_z_and_turns_toward_plus_x() {
        assert!(facing(0.0).abs_diff_eq(Vec3::Z, 1e-6));
        assert!(facing(std::f32::consts::FRAC_PI_2).abs_diff_eq(Vec3::X, 1e-6));
    }

    #[test]
    fn fog_hides_only_what_lies_wholly_past_its_end() {
        let eye = Vec3::new(0.0, 2.0, 0.0);
        let at = |z: f32, size: Vec3, yaw: f32| {
            Instance::new(Shape::Box, Vec3::new(0.0, 2.0, z), size, yaw, [1.0; 3])
        };
        let cut = |end: f32| FogCut {
            eye,
            end,
            lean: 0.0,
        };
        assert!(at(110.0, Vec3::ONE, 0.0).hidden_by_fog(&cut(100.0)));
        assert!(!at(50.0, Vec3::ONE, 0.0).hidden_by_fog(&cut(100.0)));
        // Centred past the end, its near face 95 off.
        let wall = at(110.0, Vec3::new(4.0, 4.0, 30.0), 0.0);
        assert!(!wall.hidden_by_fog(&cut(100.0)));
        // The same wall turned end on still reaches in.
        let turned = at(
            110.0,
            Vec3::new(30.0, 4.0, 4.0),
            std::f32::consts::FRAC_PI_2,
        );
        assert!(!turned.hidden_by_fog(&cut(100.0)));
        // Lying along Z, its tip 99.6 off.
        let capsule = Instance {
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(1.0, 5.0, 1.0),
                Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                Vec3::new(0.0, 0.0, 104.6),
            ),
            ..at(0.0, Vec3::ONE, 0.0)
        };
        let at_origin = |end: f32| FogCut {
            eye: Vec3::ZERO,
            end,
            lean: 0.0,
        };
        assert!(!capsule.hidden_by_fog(&at_origin(100.0)));
        assert!(capsule.hidden_by_fog(&at_origin(99.0)));
        let glow = at(500.0, Vec3::ONE, 0.0).with_material(Material::Glow);
        assert!(!glow.hidden_by_fog(&cut(100.0)));
        // Wholly past the end, but 10 tall: its shadow, two metres per metre
        // of height, reaches back in.
        let tall = at(125.0, Vec3::new(1.0, 10.0, 1.0), 0.0);
        assert!(tall.hidden_by_fog(&cut(100.0)));
        assert!(!tall.hidden_by_fog(&FogCut {
            lean: 2.0,
            ..cut(100.0)
        }));
    }
}
