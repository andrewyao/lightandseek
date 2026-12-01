//! Picks the figures asset to embed: the elves baked locally into
//! `assets/elves.bin`, which their licence keeps out of the repository, or
//! else the committed public-domain `assets/figures.bin`.

use std::path::Path;

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    // The directory changes when `elves.bin` appears or goes.
    println!("cargo::rerun-if-changed=assets");
    let elves = dir.join("elves.bin");
    println!("cargo::rerun-if-changed={}", elves.display());
    let chosen = if elves.is_file() {
        elves
    } else {
        dir.join("figures.bin")
    };
    println!("cargo::rustc-env=LIGHTSEEK_FIGURES={}", chosen.display());
}
