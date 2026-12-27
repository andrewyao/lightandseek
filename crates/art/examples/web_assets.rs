//! Writes the assets that come from other crates into the web build, beside
//! the ones trunk copies from `assets`. `crates/client/Trunk.toml` runs it.
//!
//! cargo run -p art --example web_assets -- DIST/assets

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: web_assets DIR")?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("sydney.bin"), cityart::SYDNEY)?;
    Ok(())
}
