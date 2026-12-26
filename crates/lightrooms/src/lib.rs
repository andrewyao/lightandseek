//! lightrooms: the room shells the three games share. A game's authority
//! implements [`Game`]; the `server` feature runs it behind tokio + axum,
//! and the `worker` feature runs it as a Cloudflare Durable Object. The
//! `client` feature is the browser's side of the socket.
//!
//! Without features this crate does no I/O, so a game's deterministic core
//! can depend on it for [`ConnId`], [`Step`], and the room list types.

#[cfg(feature = "client")]
pub mod client;
pub mod directory;
pub mod rooms;
#[cfg(feature = "server")]
pub mod server;
#[cfg(feature = "worker")]
pub mod worker;

use rooms::Summary;
use serde::{Deserialize, Serialize};

/// One socket. The shell numbers them; a reconnect is a new `ConnId` that
/// the game may resume as the same player.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ConnId(pub u64);

/// Who a frame goes to.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum To {
    One(ConnId),
    All,
}

/// What the shell does after the game handles a hello, frame, leave, or
/// tick: send these frames, then close these sockets.
#[derive(Debug)]
pub struct Step<F> {
    pub send: Vec<(To, F)>,
    /// Sockets the game let go of, as when a resume moved their player to a
    /// new socket. The shell closes them without a `leave`.
    pub close: Vec<ConnId>,
}

impl<F> Default for Step<F> {
    fn default() -> Self {
        Step {
            send: Vec::new(),
            close: Vec::new(),
        }
    }
}

/// A game's authority for one room, as the shells drive it. Every byte it is
/// handed came off the network.
pub trait Game: Send + 'static {
    type Frame: AsRef<[u8]> + Send;
    type Error: std::fmt::Debug;

    /// The largest frame a client may send. The server closes a socket
    /// that sends more.
    const MAX_CLIENT_FRAME: usize;

    fn new(seed: u64) -> Self;
    /// A socket's first frame. `Err` turns the socket away.
    fn join(&mut self, conn: ConnId, hello: &[u8]) -> Result<Step<Self::Frame>, Self::Error>;
    /// Any later frame. `Err` closes the socket.
    fn frame(&mut self, conn: ConnId, bytes: &[u8]) -> Result<Step<Self::Frame>, Self::Error>;
    fn leave(&mut self, conn: ConnId) -> Step<Self::Frame>;
    /// Every 50 ms.
    fn tick(&mut self) -> Step<Self::Frame>;
    /// What the room list shows.
    fn summary(&self) -> Summary;
    /// No player left, not even one within a reconnect grace, so the room
    /// may stop as soon as it has no socket.
    fn is_empty(&self) -> bool;
    /// The only frame sent on a socket whose hello would start a room past
    /// [`rooms::MAX_ROOMS`], just before it closes.
    fn full() -> Self::Frame;
}

/// How often a room ticks.
pub const TICK_MS: u64 = 50;
/// How long a room outlives its last socket. Longer than the games'
/// reconnect grace, so a reload within the grace finds its avatar.
pub const LINGER_MS: u64 = 15_000;

/// A room name that passed `^[a-z0-9-]{1,64}$`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RoomName(String);

impl RoomName {
    pub fn parse(s: &str) -> Option<RoomName> {
        let ok = (1..=64).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        ok.then(|| RoomName(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::RoomName;

    #[test]
    fn room_names_match_the_route_pattern() {
        for ok in ["a", "room-1", "0", &"x".repeat(64)] {
            assert!(RoomName::parse(ok).is_some(), "{ok}");
        }
        for bad in ["", "Room", "a_b", "a/b", "..", "é", &"x".repeat(65)] {
            assert!(RoomName::parse(bad).is_none(), "{bad}");
        }
    }
}
