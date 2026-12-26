//! The room server: lightrooms' tokio + axum shell around `game::Room`.
//! `GET /ws/{room}` upgrades to a WebSocket, `GET /rooms` is the room
//! list as JSON, and everything else is served from the client's `dist`.

pub use lightrooms::server::{Config, HELLO_TIMEOUT, IDLE_TIMEOUT, room};

pub type Server = lightrooms::server::Server<game::Hosted<OsKeys>>;

/// Seat keys from the operating system's secure randomness.
#[derive(Debug)]
pub struct OsKeys;

impl game::SeatKeys for OsKeys {
    fn fresh() -> Option<game::SeatKey> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).ok()?;
        Some(game::SeatKey::from_bytes(bytes))
    }
}
