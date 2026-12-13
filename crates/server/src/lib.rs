//! The room server: lightrooms' tokio + axum shell around `game::Room`.
//! `GET /ws/{room}` upgrades to a WebSocket, `GET /rooms` is the room
//! list as JSON, and everything else is served from the client's `dist`.

pub use lightrooms::server::{Config, HELLO_TIMEOUT, IDLE_TIMEOUT, room};

pub type Server = lightrooms::server::Server<game::Room>;
