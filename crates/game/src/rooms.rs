//! What the room list shows, and the cap on how many rooms may run. Both
//! shells build a `Listing` from `Room::summary` and serve it as JSON; the
//! client's home page reads it back.

use serde::{Deserialize, Serialize};

use crate::wire::{self, Frame, ServerMsg};

/// How many rooms may run at once. A hello that would start one more gets
/// `full()` instead of a welcome.
pub const MAX_ROOMS: usize = 20;

/// Where a room's game stands, as the room list shows it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Lobby,
    Playing,
    Results,
}

/// One room in the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// Humans in the room, counting those within their reconnect grace.
    pub players: u8,
    pub host: Option<String>,
    pub stage: Stage,
}

/// One listed room and its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub name: String,
    #[serde(flatten)]
    pub summary: Summary,
}

/// The whole room list. `full` is true once `MAX_ROOMS` rooms run, empty
/// ones included, so no new room can start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub max: usize,
    pub full: bool,
    pub rooms: Vec<Listed>,
}

impl Listing {
    /// `live` is every running room in creation order. Rooms with nobody in
    /// them are hidden but still count toward the cap.
    pub fn new(live: impl IntoIterator<Item = Listed>) -> Listing {
        let live: Vec<Listed> = live.into_iter().collect();
        Listing {
            max: MAX_ROOMS,
            full: live.len() >= MAX_ROOMS,
            rooms: live.into_iter().filter(|l| l.summary.players > 0).collect(),
        }
    }
}

/// The only frame a shell sends on a socket whose hello would start a room
/// past `MAX_ROOMS`, just before it closes.
pub fn full() -> Frame {
    wire::frame(&ServerMsg::Full)
}

/// True for the frame `full()` builds.
pub fn is_full(bytes: &[u8]) -> bool {
    matches!(wire::decode::<ServerMsg>(bytes), Ok(ServerMsg::Full))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(name: &str, players: u8) -> Listed {
        Listed {
            name: name.into(),
            summary: Summary {
                players,
                host: None,
                stage: Stage::Lobby,
            },
        }
    }

    #[test]
    fn empty_rooms_are_hidden_but_count_toward_the_cap() {
        let mut live: Vec<Listed> = (0..MAX_ROOMS - 1)
            .map(|i| listed(&format!("r{i}"), 1))
            .collect();
        live.push(listed("empty", 0));
        let l = Listing::new(live);
        assert!(l.full);
        assert_eq!(l.rooms.len(), MAX_ROOMS - 1);
        assert!(l.rooms.iter().all(|r| r.name != "empty"));
        assert!(!Listing::new(vec![listed("a", 1)]).full);
    }

    #[test]
    fn the_full_frame_is_recognised_and_nothing_else_is() {
        assert!(is_full(full().as_bytes()));
        assert!(!is_full(&wire::encode(&ServerMsg::Replaced)));
        assert!(!is_full(&[]));
    }
}
