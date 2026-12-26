//! Finds the assets. Native builds embed them; the web client fetches them
//! from `LIGHTSEEK_URL_*`, each tagged with a hash of its bytes so a browser
//! never pairs a new wasm with a stale cached file. `sydney.bin` is not in
//! this repository: `cityart` holds it, and `examples/web_assets.rs` writes
//! it into the web build.

use std::path::Path;

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    for (key, file) in [
        ("FIGURES", "figures.bin"),
        ("BEASTS", "beasts.bin"),
        ("PROPS", "props.bin"),
        ("FIR", "fir.bin"),
    ] {
        let path = dir.join(file);
        println!("cargo::rerun-if-changed={}", path.display());
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        url(key, file, &bytes);
    }
    url("SYDNEY", "sydney.bin", cityart::SYDNEY);
}

fn url(key: &str, file: &str, bytes: &[u8]) {
    println!(
        "cargo::rustc-env=LIGHTSEEK_URL_{key}=assets/{file}?v={:016x}",
        fnv1a(bytes)
    );
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}
