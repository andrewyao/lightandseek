//! The sync shell: one WebSocket per attempt, binary `game` frames, and a
//! fresh `Replica` per socket.
//!
//! The first frame on each socket is the room's Welcome, which builds the
//! replica. Every Hello after the first carries the id the room gave this
//! tab, kept in `sessionStorage` so a reload resumes the same avatar while a
//! second tab of the same room joins as a new player. A duplicated tab copies
//! that storage, so when the room says another socket took the player over,
//! this tab drops the id and rejoins as someone new instead of taking it back.

use std::rc::Rc;

use game::{Event, Frame, PlayerId, Replica, WireError};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BinaryType, MessageEvent, WebSocket};

/// Where a room's notice for the home page waits across the reload.
const NOTICE_KEY: &str = "lightseek.notice";

/// `ws(s)://<this page's host><this page's directory>ws/<room>`, so the app
/// works under a path prefix.
pub fn url(room: &str) -> String {
    let loc = web_sys::window().expect("window").location();
    let scheme = match loc.protocol().as_deref() {
        Ok("https:") => "wss",
        _ => "ws",
    };
    let host = loc.host().unwrap_or_else(|_| "localhost:8080".into());
    let path = loc.pathname().unwrap_or_default();
    format!("{scheme}://{host}{}ws/{room}", dir(&path))
}

/// `<this page's directory>rooms`: the room list, beside the page as `ws/` is.
pub fn rooms_url() -> String {
    let path = web_sys::window()
        .and_then(|w| w.location().pathname().ok())
        .unwrap_or_default();
    format!("{}rooms", dir(&path))
}

/// Goes to the home page. The hash change reloads the app.
pub fn go_home() {
    if let Some(w) = web_sys::window() {
        let _ = w.location().set_hash("");
    }
}

/// Leaves a line for the home page to show once.
pub fn leave_notice(text: &str) {
    if let Some(s) = session_storage() {
        let _ = s.set_item(NOTICE_KEY, text);
    }
}

/// The line a room left for the home page, if any. Reading it clears it.
pub fn take_notice() -> Option<String> {
    let s = session_storage()?;
    let text = s.get_item(NOTICE_KEY).ok()??;
    let _ = s.remove_item(NOTICE_KEY);
    Some(text)
}

/// Everything up to and including the last `/`.
fn dir(path: &str) -> &str {
    path.rfind('/').map_or("/", |i| &path[..=i])
}

/// A live socket and the handlers that keep it pumping.
#[allow(dead_code, reason = "the closures must live as long as the socket")]
#[derive(Debug)]
pub struct Socket {
    ws: WebSocket,
    on_open: Closure<dyn FnMut()>,
    on_message: Closure<dyn FnMut(MessageEvent)>,
    on_close: Closure<dyn FnMut()>,
}

impl Socket {
    /// Opens a socket. `frame` gets every binary message; `opened` and
    /// `closed` fire once each.
    pub fn open(
        url: &str,
        opened: Rc<dyn Fn()>,
        frame: Rc<dyn Fn(Vec<u8>)>,
        closed: Rc<dyn Fn()>,
    ) -> Option<Socket> {
        let ws = WebSocket::new(url).ok()?;
        ws.set_binary_type(BinaryType::Arraybuffer);
        let on_open = Closure::<dyn FnMut()>::new(move || opened());
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
            if let Ok(buf) = e.data().dyn_into::<js_sys::ArrayBuffer>() {
                frame(js_sys::Uint8Array::new(&buf).to_vec());
            }
        });
        let on_close = Closure::<dyn FnMut()>::new(move || closed());
        ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        Some(Socket {
            ws,
            on_open,
            on_message,
            on_close,
        })
    }

    fn send(&self, f: &Frame) {
        let _ = self.ws.send_with_u8_array(f.as_bytes());
    }

    fn close(&self) {
        self.ws.set_onclose(None);
        let _ = self.ws.close();
    }
}

fn session_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok().flatten()
}

fn resume_key(room: &str) -> String {
    format!("lightseek.resume.{room}")
}

fn load_resume(room: &str) -> Option<PlayerId> {
    let s = session_storage()?.get_item(&resume_key(room)).ok()??;
    s.parse().ok().map(PlayerId)
}

fn save_resume(room: &str, id: PlayerId) {
    if let Some(s) = session_storage() {
        let _ = s.set_item(&resume_key(room), &id.0.to_string());
    }
}

fn forget_resume(room: &str) {
    if let Some(s) = session_storage() {
        let _ = s.remove_item(&resume_key(room));
    }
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
    socket: Option<Socket>,
    /// Consecutive failed attempts, for backoff.
    attempts: u32,
    /// Leaving the room for good: a closed socket is not reopened.
    pub leaving: bool,
}

impl Session {
    pub fn new(room: String, name: String) -> Session {
        Session {
            resume: load_resume(&room),
            room,
            name,
            replica: None,
            socket: None,
            attempts: 0,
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
        if let Some(old) = self.socket.take() {
            old.close();
        }
        self.socket = Some(socket);
        self.replica = None;
    }

    pub fn opened(&self) {
        if let Some(s) = &self.socket {
            s.send(&Replica::hello(&self.name, self.resume));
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
                save_resume(&self.room, r.you());
                self.replica = Some(r);
                self.attempts = 0;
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
        forget_resume(&self.room);
    }

    /// Sends once welcomed; earlier frames are dropped.
    pub fn send(&self, f: &Frame) {
        if let (Some(_), Some(s)) = (&self.replica, &self.socket) {
            s.send(f);
        }
    }

    /// The socket is gone. Returns how long to wait before the next try.
    pub fn closed(&mut self) -> u32 {
        if let Some(old) = self.socket.take() {
            old.close();
        }
        self.replica = None;
        self.attempts = self.attempts.saturating_add(1);
        (250u32 << self.attempts.min(5)).min(5000)
    }
}
