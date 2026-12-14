//! The sync shell: one WebSocket per attempt, binary `game` frames, and a
//! fresh `Replica` per socket.
//!
//! The first frame on each socket is the room's Welcome, which builds the
//! replica. Every Hello after the first carries the id the room gave this
//! tab, kept in `sessionStorage` so a reload resumes the same avatar while a
//! second tab of the same room joins as a new player. A duplicated tab copies
//! that storage, so when the room says another socket took the player over,
//! this tab drops the id and rejoins as someone new instead of taking it back.

use game::{Event, Frame, PlayerId, Replica, WireError};
use lightrooms::client::{Link, Resume};
pub use lightrooms::client::{Socket, go_home, rooms_url, url};

/// This game's keys in `sessionStorage`.
const APP: &str = "lightseek";

/// Leaves a line for the home page to show once.
pub fn leave_notice(text: &str) {
    lightrooms::client::leave_notice(APP, text);
}

/// The line a room left for the home page, if any. Reading it clears it.
pub fn take_notice() -> Option<String> {
    lightrooms::client::take_notice(APP)
}

/// What one server frame did.
#[derive(Debug)]
pub enum Got {
    /// A Welcome built a new replica.
    Welcome,
    /// The server runs its limit of rooms and would not start this one.
    Full,
    Event(Option<Event>),
}

#[derive(Debug)]
pub struct Session {
    pub room: String,
    pub name: String,
    /// `Some` once the current socket has been welcomed.
    replica: Option<Replica>,
    /// The player the next Hello asks to resume.
    resume: Option<PlayerId>,
    link: Link,
    /// Leaving the room for good: a closed socket is not reopened.
    pub leaving: bool,
}

/// Whether this tab holds a seat in `room` to resume, so a reload of a room
/// goes straight back in without asking for a name.
pub fn has_resume(room: &str) -> bool {
    Resume::new(APP, room).load().is_some()
}

impl Session {
    pub fn new(room: String, name: String) -> Session {
        Session {
            resume: Resume::new(APP, &room).load().map(PlayerId),
            room,
            name,
            replica: None,
            link: Link::default(),
            leaving: false,
        }
    }

    pub fn replica(&self) -> Option<&Replica> {
        self.replica.as_ref()
    }

    pub fn replica_mut(&mut self) -> Option<&mut Replica> {
        self.replica.as_mut()
    }

    pub fn attach(&mut self, socket: Socket) {
        self.link.attach(socket);
        self.replica = None;
    }

    pub fn opened(&self) {
        if let Some(s) = self.link.socket() {
            s.send(Replica::hello(&self.name, self.resume).as_bytes());
        }
    }

    pub fn receive(&mut self, bytes: &[u8], now_ms: f64) -> Result<Got, WireError> {
        match &mut self.replica {
            None if game::rooms::is_full(bytes) => {
                self.leaving = true;
                Ok(Got::Full)
            }
            None => {
                let r = Replica::new(bytes)?;
                self.resume = Some(r.you());
                Resume::new(APP, &self.room).save(r.you().0);
                self.replica = Some(r);
                self.link.welcomed();
                Ok(Got::Welcome)
            }
            Some(r) => {
                let event = r.receive(bytes, now_ms)?;
                if event == Some(Event::Replaced) {
                    self.resume = None;
                }
                Ok(Got::Event(event))
            }
        }
    }

    /// Tells the room this player is gone for good, and stops reconnecting.
    /// A later tab of this room joins as someone new.
    pub fn leave(&mut self) {
        self.send(&Replica::leave());
        self.leaving = true;
        self.resume = None;
        Resume::new(APP, &self.room).forget();
    }

    /// Sends once welcomed; earlier frames are dropped.
    pub fn send(&self, f: &Frame) {
        if let (Some(_), Some(s)) = (&self.replica, self.link.socket()) {
            s.send(f.as_bytes());
        }
    }

    /// The socket is gone. Returns how long to wait before the next try.
    pub fn closed(&mut self) -> u32 {
        self.replica = None;
        self.link.closed()
    }
}
