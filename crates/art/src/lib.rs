//! lightandseek's art, which it installs into lightrender before it draws:
//! the people, the animals, and the scenery models. Native builds embed
//! them. The web client fetches them apart from the wasm, so its first page
//! shows before they arrive, and `install`s them before it makes a `Gpu`.
//!
//! `assets/props.bin` is baked by `examples/bake_props.rs` from
//! Quaternius's Stylized Nature MegaKit (CC0; see `assets/README.md`).

use glam::Vec3;
use lightrender::assets::{self, Assets, Installed};
use lightrender::figure::BadAsset;
use lightrender::{ModelId, ModelInfo};

/// One of each asset: the figures (the elves if they were baked here, else
/// the public-domain people), the animals, and the props.
#[derive(Clone, Copy, Debug)]
pub struct Files<T> {
    pub figures: T,
    pub beasts: T,
    pub props: T,
}

/// Where the web client fetches each asset, relative to the page.
pub const URLS: Files<&str> = Files {
    figures: env!("LIGHTSEEK_URL_FIGURES"),
    beasts: env!("LIGHTSEEK_URL_BEASTS"),
    props: env!("LIGHTSEEK_URL_PROPS"),
};

/// The web client's downloads, in `ready`'s order.
#[cfg(target_arch = "wasm32")]
const ORDER: [&str; 3] = [URLS.figures, URLS.beasts, URLS.props];

/// Starts the web client's downloads, as the page opens.
#[cfg(target_arch = "wasm32")]
pub fn fetch() {
    lightrender::web::start(&ORDER);
}

/// The fetched assets, installed: what a web `Gpu` waits on.
#[cfg(target_arch = "wasm32")]
pub async fn ready() -> Result<Installed, lightrender::web::LoadError> {
    lightrender::web::ready(ORDER, |[figures, beasts, props]| {
        install(Files {
            figures,
            beasts,
            props,
        })
    })
    .await
}

/// Parses the assets into lightrender, once.
pub fn install(files: Files<&[u8]>) -> Result<Installed, BadAsset> {
    assets::install(Assets {
        figures: files.figures,
        beasts: files.beasts,
        models: &[files.props],
        info: &Model::ALL.map(|m| ModelInfo::plain(m.name())),
        surfaces: None,
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub const EMBEDDED: Files<&[u8]> = Files {
    figures: include_bytes!(env!("LIGHTSEEK_FIGURES")),
    beasts: include_bytes!("../assets/beasts.bin"),
    props: include_bytes!("../assets/props.bin"),
};

/// The embedded assets, installed on the first call. Native code calls
/// this before it draws or asks after a model or a figure.
#[cfg(not(target_arch = "wasm32"))]
pub fn installed() -> Installed {
    install(EMBEDDED).expect("the embedded assets parse: `the_embedded_props_parse` checks them")
}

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

    /// Its name in `assets/props.bin`.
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
    }
}
