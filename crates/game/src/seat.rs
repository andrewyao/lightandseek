//! How a returning tab gets its own seat back.
//!
//! Player ids are small and start over in every new room, so an id cannot say
//! who comes back. Each seat gets a `SeatKey`, which its own tab keeps.

use std::fmt;
use std::marker::PhantomData;

use lightrooms::rooms::Summary;
use serde::{Deserialize, Serialize};

use crate::authority::{Room, Step};
use crate::model::ConnId;
use crate::wire::{self, Frame, WireError};

/// 128 random bits. `Debug` hides them, so a log or panic cannot print one.
#[derive(Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatKey([u8; 16]);

impl SeatKey {
    pub fn from_bytes(bytes: [u8; 16]) -> SeatKey {
        SeatKey(bytes)
    }

    /// The text a tab stores: 32 hex digits.
    pub fn to_hex(self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// `None` for anything `to_hex` does not write.
    pub fn from_hex(text: &str) -> Option<SeatKey> {
        let digits = text.as_bytes();
        if digits.len() != 32 {
            return None;
        }
        let mut key = [0; 16];
        for (byte, pair) in key.iter_mut().zip(digits.chunks(2)) {
            for &d in pair {
                let d = char::from(d);
                let v = d.to_digit(16).filter(|_| !d.is_ascii_uppercase())?;
                *byte = *byte << 4 | v as u8;
            }
        }
        Some(SeatKey(key))
    }
}

impl fmt::Debug for SeatKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SeatKey(..)")
    }
}

/// Where a shell gets seat keys: the operating system's secure randomness.
/// The room's own `rng` would not do, since a lobby's seed decides it.
pub trait SeatKeys: Send + 'static {
    /// `None` if the system has no randomness to give.
    fn fresh() -> Option<SeatKey>;
}

/// A `Room` as the shells run it, with keys from `K`.
#[derive(Debug)]
pub struct Hosted<K> {
    room: Room,
    keys: PhantomData<K>,
}

/// Why a hello was turned away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinError {
    Wire(WireError),
    /// The system gave no randomness for a seat key.
    NoKey,
}

impl From<WireError> for JoinError {
    fn from(e: WireError) -> JoinError {
        JoinError::Wire(e)
    }
}

impl<K: SeatKeys> lightrooms::Game for Hosted<K> {
    type Frame = Frame;
    type Error = JoinError;
    const MAX_CLIENT_FRAME: usize = wire::MAX_CLIENT_FRAME;

    fn new(seed: u64) -> Self {
        Hosted {
            room: Room::new(seed),
            keys: PhantomData,
        }
    }

    fn join(&mut self, conn: ConnId, hello: &[u8]) -> Result<Step, JoinError> {
        let key = K::fresh().ok_or(JoinError::NoKey)?;
        Ok(self.room.join(conn, hello, key)?)
    }

    fn frame(&mut self, conn: ConnId, bytes: &[u8]) -> Result<Step, JoinError> {
        Ok(self.room.frame(conn, bytes)?)
    }

    fn leave(&mut self, conn: ConnId) -> Step {
        self.room.leave(conn)
    }

    fn tick(&mut self) -> Step {
        self.room.tick()
    }

    fn summary(&self) -> Summary {
        self.room.summary()
    }

    fn is_empty(&self) -> bool {
        self.room.is_empty()
    }

    fn full() -> Frame {
        crate::rooms::full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_survives_storage_and_nothing_else_reads_as_one() {
        let key = SeatKey::from_bytes(std::array::from_fn(|i| (i * 17) as u8));
        let text = key.to_hex();
        assert_eq!(text, "00112233445566778899aabbccddeeff");
        assert_eq!(SeatKey::from_hex(&text), Some(key));
        // An older page stored the player's number.
        for bad in ["", "1", &text[1..], &text.to_uppercase(), &"é".repeat(16)] {
            assert_eq!(SeatKey::from_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn debug_output_hides_the_key() {
        let key = SeatKey::from_bytes([0xab; 16]);
        assert_eq!(format!("{key:?}"), "SeatKey(..)");
    }
}
