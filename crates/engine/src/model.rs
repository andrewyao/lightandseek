//! Scenery models: trees, pines, bushes, and rocks modelled by hand, each a
//! textured mesh whose leaves are cut out of their texture's alpha.
//!
//! The asset is the committed `assets/props.bin`, baked by
//! `examples/bake_props.rs` from Quaternius's Stylized Nature MegaKit
//! (CC0; see `assets/README.md`). Every number is little-endian:
//!
//! ```text
//! "LSPR" u32 version (1)
//! u16 layer side, u8 layers, each: u32 length and a PNG of that side,
//!     square, its alpha the cutout
//! u8 models, in `Model::ALL` order, each: u8 name length, name;
//!     u32 vertices, each: f32 x 3 position in metres with the base at the
//!     origin, i8 x 4 normal (w unused), f32 x 2 texture coordinate (it
//!     may repeat), u8 layer, u8 shade (255: unshaded), u8 x 2 unused;
//!     u32 indices, each u16, three per triangle
//! ```

use std::sync::LazyLock;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};

use crate::draw::FogCut;
use crate::figure::{BadAsset, Image, Reader, decode};

/// A scenery model, in `assets/props.bin` order.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Model {
    /// Broadleaf trees, about 9 m tall.
    TreeA,
    TreeB,
    TreeC,
    PineA,
    PineB,
    /// The flowering bush without its flowers.
    Bush,
    FlowerBush,
    RockA,
    RockB,
    RockC,
}

impl Model {
    pub const ALL: [Model; 10] = [
        Model::TreeA,
        Model::TreeB,
        Model::TreeC,
        Model::PineA,
        Model::PineB,
        Model::Bush,
        Model::FlowerBush,
        Model::RockA,
        Model::RockB,
        Model::RockC,
    ];

    /// How tall it stands, at scale 1, in metres.
    pub fn height(self) -> f32 {
        library().models[self as usize].height
    }

    /// No point of it lies farther than this from its base, at scale 1.
    pub fn reach(self) -> f32 {
        library().models[self as usize].reach
    }

    /// The box its leaves fill, at scale 1, or the whole model's if it has
    /// none: least corner, then greatest.
    pub fn crown(self) -> (Vec3, Vec3) {
        library().models[self as usize].crown
    }
}

/// One model placed in the world.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Placed {
    pub model: Model,
    /// Where its base rests.
    pub at: Vec3,
    pub yaw: f32,
    /// Along its own axes, before `yaw` turns it: 1 is the size it was
    /// modelled at.
    pub scale: Vec3,
    /// Multiplies its texture: 1 keeps the model's own colours.
    pub tint: [f32; 3],
}

impl Placed {
    pub fn new(model: Model, at: Vec3, yaw: f32, scale: Vec3) -> Placed {
        Placed {
            model,
            at,
            yaw,
            scale,
            tint: [1.0; 3],
        }
    }

    pub(crate) fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, Quat::from_rotation_y(self.yaw), self.at)
    }

    /// Whether fog hides it and its shadow.
    pub fn hidden_by_fog(&self, cut: &FogCut) -> bool {
        let reach = self.model.reach() * self.scale.abs().max_element();
        cut.hides(self.at + Vec3::Y * reach * 0.5, reach)
    }
}

/// One vertex as the GPU reads it.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct ModelVertex {
    pub position: [f32; 3],
    pub normal: [i8; 4],
    pub uv: [f32; 2],
    /// Texture layer, shade, unused, unused.
    pub extra: [u8; 4],
}

#[derive(Debug)]
pub(crate) struct Mesh {
    /// Its run of `Library::indices`.
    pub first: u32,
    pub count: u32,
    height: f32,
    reach: f32,
    crown: (Vec3, Vec3),
}

/// Every model in one vertex and index buffer, over one texture array.
#[derive(Debug)]
pub(crate) struct Library {
    pub vertices: Vec<ModelVertex>,
    /// Into `vertices` as a whole: WebGL2 has no base vertex.
    pub indices: Vec<u32>,
    pub models: Vec<Mesh>,
    pub layers: Vec<Image>,
}

const ASSET: &[u8] = include_bytes!("../assets/props.bin");

static LIBRARY: LazyLock<Library> = LazyLock::new(|| {
    Library::parse(ASSET).expect("the embedded props parse: `the_embedded_props_parse` checks it")
});

pub(crate) fn library() -> &'static Library {
    &LIBRARY
}

/// Most layers and vertices any props file may hold, so a bad length can't
/// ask for unbounded memory.
const MAX_LAYERS: usize = 32;
const MAX_LAYER_SIDE: usize = 2048;

impl Library {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Library, BadAsset> {
        let mut r = Reader::new(bytes);
        if r.take(4)? != b"LSPR" || r.u32()? != 1 {
            return Err(BadAsset::Magic);
        }
        let side = r.u16()?;
        if side == 0 || side > MAX_LAYER_SIDE {
            return Err(BadAsset::Texture);
        }
        let count = usize::from(r.u8()?);
        if count == 0 || count > MAX_LAYERS {
            return Err(BadAsset::Texture);
        }
        let mut layers = Vec::with_capacity(count);
        for _ in 0..count {
            let len = r.u32()?;
            let image = decode(r.take(len)?).ok_or(BadAsset::Texture)?;
            if image.size as usize != side {
                return Err(BadAsset::Texture);
            }
            layers.push(image);
        }
        // A layer is a cutout if any of it is clear.
        let cutouts: Vec<bool> = layers
            .iter()
            .map(|l| l.pixels.chunks_exact(4).any(|t| t[3] < 128))
            .collect();
        let models = usize::from(r.u8()?);
        if models != Model::ALL.len() {
            return Err(BadAsset::Characters(models));
        }
        let mut out = Library {
            vertices: Vec::new(),
            indices: Vec::new(),
            models: Vec::with_capacity(models),
            layers,
        };
        for _ in 0..models {
            let name = usize::from(r.u8()?);
            r.take(name)?;
            let base = out.vertices.len();
            let n = r.u32()?;
            // 28 bytes each: the rest of the file must hold them.
            if n > r.left() / 28 {
                return Err(BadAsset::Truncated);
            }
            let (mut height, mut reach) = (0.0f32, 0.0f32);
            let mut whole = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            let mut leaves = whole;
            for v in 0..n {
                let p = r.vec3()?;
                let normal = r.array::<4>()?.map(|b| b as i8);
                let uv = [r.f32()?, r.f32()?];
                let extra = r.array::<4>()?;
                if usize::from(extra[0]) >= count
                    || !p.is_finite()
                    || !uv.iter().all(|c| c.is_finite())
                {
                    return Err(BadAsset::Vertex(base + v));
                }
                height = height.max(p.y);
                reach = reach.max(p.length());
                whole = (whole.0.min(p), whole.1.max(p));
                if cutouts[usize::from(extra[0])] {
                    leaves = (leaves.0.min(p), leaves.1.max(p));
                }
                out.vertices.push(ModelVertex {
                    position: p.to_array(),
                    normal,
                    uv,
                    extra,
                });
            }
            let first = out.indices.len();
            let k = r.u32()?;
            if k % 3 != 0 || k > r.left() / 2 {
                return Err(BadAsset::Index(first));
            }
            for i in 0..k {
                let at = r.u16()?;
                if at >= n {
                    return Err(BadAsset::Index(first + i));
                }
                let whole = u32::try_from(base + at).map_err(|_| BadAsset::Index(first + i))?;
                out.indices.push(whole);
            }
            out.models.push(Mesh {
                first: u32::try_from(first).map_err(|_| BadAsset::Index(first))?,
                count: u32::try_from(k).map_err(|_| BadAsset::Index(first))?,
                height,
                reach,
                crown: if leaves.0.x <= leaves.1.x {
                    leaves
                } else {
                    whole
                },
            });
        }
        Ok(out)
    }

    /// The layers, each with its mips. Plain averaging keeps as much of a
    /// leaf as the full layer down to 16 texels a side, past where a leaf
    /// card covers a pixel.
    pub(crate) fn mips(&self) -> Vec<Vec<Image>> {
        self.layers.iter().map(Image::mips).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_props_parse() {
        let lib = Library::parse(ASSET).unwrap();
        assert_eq!(lib.models.len(), Model::ALL.len());
        for m in Model::ALL {
            assert!(m.height() > 0.5, "{m:?} stands {}", m.height());
            assert!(m.reach() >= m.height());
        }
        assert!(Model::TreeA.height() > 5.0 && Model::RockA.height() < 3.0);
        // A tree's leaves start well above its base; a rock is all crown.
        assert!(Model::TreeA.crown().0.y > 1.0);
        assert!(Model::RockA.crown().0.y < 0.0);
    }

    #[test]
    fn a_truncated_or_corrupt_asset_is_an_error_not_a_panic() {
        for cut in [0, 3, 8, 11, 100, ASSET.len() / 2, ASSET.len() - 1] {
            assert!(Library::parse(&ASSET[..cut]).is_err(), "cut at {cut}");
        }
        let mut bad = ASSET.to_vec();
        bad[0] = b'X';
        assert_eq!(Library::parse(&bad).unwrap_err(), BadAsset::Magic);
    }
}
