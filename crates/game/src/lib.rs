//! lightandseek `game`: the rules, the world, and the whole sync protocol,
//! with no I/O.
//!
//! - `geom`       ground-plane vectors, footprints, the yaw convention.
//! - `model`      ids, roles, `Input`, `Phase`, `LobbyConfig`, the roster.
//! - `rng`        a seeded PCG32. The only source of randomness.
//! - `world`      scene generators, `World`, `ray_hit`, the server-only nav grid.
//! - `physics`    one fixed step, shared by server, bots, and prediction.
//! - `rules`      speeds, the catch test, shots in flight, phase lengths, limits.
//! - `weapon`     the weapon kinds and their one table of numbers.
//! - `hazard`     the arena's timed fire, fog, and flood, and their schedule.
//! - `bots`       seeker and hider brains that emit `Input`s.
//! - `authority`  the server half. `Room`: lobby, membership, rounds, ticks.
//! - `replica`    the client half. Prediction, reconciliation, interpolation.
//! - `seat`       the key that lets a returning tab have its own seat back.
//! - `rooms`      the room list's shape and the cap on running rooms.
//! - `wire`       the byte format both halves speak. Shells see `Frame` only.
//!
//! `Room` and `Replica` are plain structs with `&mut self` methods, so a whole
//! round runs headlessly in a test. No tokio, no wasm-bindgen, no clock, no
//! OS randomness. The shell passes the seed to `Room::new` and a fresh
//! `SeatKey` to each `Room::join` (`Hosted` does both for lightrooms), calls
//! `Room::tick` every 50 ms, and passes `now_ms` to the `Replica`.

mod authority;
mod bots;
pub mod geom;
mod hazard;
mod model;
pub mod physics;
mod replica;
mod rng;
pub mod rooms;
pub mod rules;
mod seat;
mod weapon;
mod wire;
mod world;

pub use lightcity::sights;
/// World units to the metre in `SceneKind::Sydney`.
pub use lightcity::sydney::SCALE as SYDNEY_SCALE;

pub use authority::{Room, Step, To};
pub use geom::{Aabb2, Footprint, Vec2, Vec3};
pub use hazard::Hazard;
pub use model::{
    AvatarState, Beast, Body, Busy, Cause, ConnId, Control, Costume, Difficulty, District, Edge,
    Input, Link, LobbyConfig, Member, Mode, Notice, Phase, PlayerId, Projectile, Refusal, Role,
    SceneKind, Seat, Sides, Status, Tick,
};
pub use replica::{AvatarView, Event, Replica, ViewState};
pub use rules::{Allegiance, Terms, Threat, Vitals, Zone};
pub use seat::{Hosted, JoinError, SeatKey, SeatKeys};
pub use weapon::{Arms, Spec, Weapon};
pub use wire::{Frame, WireError};
pub use world::{
    Dish, Flask, Food, MAX_WATER, Material, Pad, Potion, Prop, Rack, Shape, Solid, Spring, World,
};
