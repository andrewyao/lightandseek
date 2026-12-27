//! lightandseek's art, which it installs into lightrender before it draws:
//! the people, the animals, and the scenery models. Native builds embed
//! them. The web client fetches them apart from the wasm, so its first page
//! shows before they arrive, and `install`s them before it makes a `Gpu`.
//!
//! `assets/props.bin` is baked by `examples/bake_props.rs` from
//! Quaternius's Stylized Nature MegaKit (CC0; see `assets/README.md`), and
//! `assets/fir.bin`, the Christmas tree, is grown by lightandxmas's baker.
//! Sydney comes from lightglts's `cityart`.

use glam::Vec3;
use lightrender::assets::{self, Assets, Installed};
use lightrender::figure::BadAsset;
use lightrender::{ModelId, ModelInfo};

/// One of each asset: the figures, the animals, the props, the Christmas
/// tree, and Sydney.
#[derive(Clone, Copy, Debug)]
pub struct Files<T> {
    pub figures: T,
    pub beasts: T,
    pub props: T,
    pub fir: T,
    pub sydney: T,
}

/// Where the web client fetches each asset, relative to the page.
pub const URLS: Files<&str> = Files {
    figures: env!("LIGHTSEEK_URL_FIGURES"),
    beasts: env!("LIGHTSEEK_URL_BEASTS"),
    props: env!("LIGHTSEEK_URL_PROPS"),
    fir: env!("LIGHTSEEK_URL_FIR"),
    sydney: env!("LIGHTSEEK_URL_SYDNEY"),
};

/// The web client's downloads, in `ready`'s order.
#[cfg(target_arch = "wasm32")]
const ORDER: [&str; 5] = [URLS.figures, URLS.beasts, URLS.props, URLS.fir, URLS.sydney];

/// Starts the web client's downloads, as the page opens.
#[cfg(target_arch = "wasm32")]
pub fn fetch() {
    lightrender::web::start(&ORDER);
}

/// The fetched assets, installed: what a web `Gpu` waits on.
#[cfg(target_arch = "wasm32")]
pub async fn ready() -> Result<Installed, lightrender::web::LoadError> {
    lightrender::web::ready(ORDER, |[figures, beasts, props, fir, sydney]| {
        install(Files {
            figures,
            beasts,
            props,
            fir,
            sydney,
        })
    })
    .await
}

/// The surface slot (`Instance::with_surface`) of a low waterfront
/// building: rows of windows, and a tin roof.
pub const WATERFRONT: u8 = 0;

/// Parses the assets into lightrender, once.
pub fn install(files: Files<&[u8]>) -> Result<Installed, BadAsset> {
    let surfaces = [cityart::WATERFRONT, include_str!("surfaces.wgsl")].concat();
    assets::install(Assets {
        figures: files.figures,
        beasts: files.beasts,
        models: &[files.props, files.fir, files.sydney],
        info: &Model::ALL.map(Model::info),
        surfaces: Some(&surfaces),
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub const EMBEDDED: Files<&[u8]> = Files {
    figures: include_bytes!("../assets/figures.bin"),
    beasts: include_bytes!("../assets/beasts.bin"),
    props: include_bytes!("../assets/props.bin"),
    fir: include_bytes!("../assets/fir.bin"),
    sydney: cityart::SYDNEY,
};

/// The embedded assets, installed on the first call. Native code calls
/// this before it draws or asks after a model or a figure.
#[cfg(not(target_arch = "wasm32"))]
pub fn installed() -> Installed {
    install(EMBEDDED).expect("the embedded assets parse: `the_embedded_props_parse` checks them")
}

/// A scenery model, in `assets/props.bin` order, then `assets/fir.bin`'s,
/// then `cityart`'s.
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
    /// The Christmas tree, 10 m tall, its boughs a cone from a fifth of the
    /// way up.
    Fir,
    /// The fir's twin for the distance and the wider shadow maps.
    FirFar,
    /// Sydney's ground and its taller buildings, in metres, clear where
    /// there is water.
    Sydney,
    /// One vault of the Opera House, 1 by 1 by 1, rising toward +Z.
    Shell,
}

impl Model {
    pub const ALL: [Model; 14] = [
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
        Model::Fir,
        Model::FirFar,
        Model::Sydney,
        Model::Shell,
    ];

    /// Its name in its file.
    pub const fn name(self) -> &'static str {
        match self {
            Model::TreeA => "tree1",
            Model::TreeB => "tree2",
            Model::TreeC => "tree3",
            Model::PineA => "pine1",
            Model::PineB => "pine2",
            Model::Bush => "bush",
            Model::FlowerBush => "flowerbush",
            Model::RockA => "rock1",
            Model::RockB => "rock2",
            Model::RockC => "rock3",
            Model::Fir => "fir-0",
            Model::FirFar => "fir-0-far",
            Model::Sydney => cityart::MODELS[0],
            Model::Shell => cityart::MODELS[1],
        }
    }

    fn info(self) -> ModelInfo {
        ModelInfo {
            far: (self == Model::Fir).then_some(Model::FirFar.into()),
            ..ModelInfo::plain(self.name())
        }
    }

    /// How tall it stands, at scale 1, in metres.
    pub fn height(self) -> f32 {
        ModelId::from(self).height()
    }

    /// No point of it lies farther than this from its base, at scale 1.
    pub fn reach(self) -> f32 {
        ModelId::from(self).reach()
    }

    /// The box its leaves fill, at scale 1, or the whole model's if it has
    /// none: least corner, then greatest.
    pub fn crown(self) -> (Vec3, Vec3) {
        ModelId::from(self).crown()
    }
}

impl From<Model> for ModelId {
    fn from(m: Model) -> ModelId {
        ModelId(m as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_props_parse() {
        installed();
        for m in Model::ALL {
            assert_eq!(ModelId::named(m.name()), Some(m.into()));
            assert!(m.height() > 0.5, "{m:?} stands {}", m.height());
            assert!(m.reach() >= m.height());
        }
        assert!(Model::TreeA.height() > 5.0 && Model::RockA.height() < 3.0);
        // A tree's leaves start well above its base; a rock is all crown.
        assert!(Model::TreeA.crown().0.y > 1.0);
        assert!(Model::RockA.crown().0.y < 0.0);
        assert!(Model::Sydney.height() >= 263.0);
        assert_eq!(Model::Shell.height(), 1.0);
        // The fir's far twin stands as tall.
        assert!(Model::Fir.height() > 9.0);
        assert!((Model::Fir.height() - Model::FirFar.height()).abs() < 0.5);
    }
}
