//! The browser app's pure parts, built for the host too so `cargo test`
//! covers them. The wasm shell in `main.rs` drives them.

pub mod archery;
pub mod draw;
pub mod gait;
pub mod input;
pub mod minimap;
pub mod models;
pub mod music;
pub mod probe;
pub mod rooms;
pub mod scenery;
pub mod sound;
pub mod touch;
pub mod ui;
