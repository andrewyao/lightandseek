//! The room list types come from lightrooms; what is the game's own is
//! the frame that says the server runs its limit of rooms.

pub use lightrooms::rooms::{Listed, Listing, MAX_ROOMS, Stage, Summary};

use crate::wire::{self, Frame, ServerMsg};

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

    #[test]
    fn the_full_frame_is_recognised_and_nothing_else_is() {
        assert!(is_full(full().as_bytes()));
        assert!(!is_full(&wire::encode(&ServerMsg::Replaced)));
        assert!(!is_full(&[]));
    }
}
