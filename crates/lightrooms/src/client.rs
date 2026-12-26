//! The browser side of a room: the socket, where the server is, the room a
//! tab resumes, and a line left for the home page across a reload.
//!
//! `app` names a game's keys in `sessionStorage` (such as `lightseek`), so
//! two games served from one origin keep apart.

use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BinaryType, MessageEvent, WebSocket};

/// `ws(s)://<this page's host><this page's directory>ws/<room>`, so the app
/// works under a path prefix.
pub fn url(room: &str) -> String {
    let Some(loc) = web_sys::window().map(|w| w.location()) else {
        return format!("ws://localhost:8080/ws/{room}");
    };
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

/// Everything up to and including the last `/`.
fn dir(path: &str) -> &str {
    path.rfind('/').map_or("/", |i| &path[..=i])
}

fn session_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok().flatten()
}

/// Leaves a line for the home page to show once.
pub fn leave_notice(app: &str, text: &str) {
    if let Some(s) = session_storage() {
        let _ = s.set_item(&format!("{app}.notice"), text);
    }
}

/// The line a room left for the home page, if any. Reading it clears it.
pub fn take_notice(app: &str) -> Option<String> {
    let s = session_storage()?;
    let key = format!("{app}.notice");
    let text = s.get_item(&key).ok()??;
    let _ = s.remove_item(&key);
    Some(text)
}

/// The id the room gave this tab, kept in `sessionStorage` so a reload
/// resumes the same avatar while a second tab of the same room joins as a
/// new player.
#[derive(Clone, Debug)]
pub struct Resume {
    key: String,
}

impl Resume {
    pub fn new(app: &str, room: &str) -> Resume {
        Resume {
            key: format!("{app}.resume.{room}"),
        }
    }

    pub fn load(&self) -> Option<u32> {
        session_storage()?.get_item(&self.key).ok()??.parse().ok()
    }

    pub fn save(&self, id: u32) {
        if let Some(s) = session_storage() {
            let _ = s.set_item(&self.key, &id.to_string());
        }
    }

    pub fn forget(&self) {
        if let Some(s) = session_storage() {
            let _ = s.remove_item(&self.key);
        }
    }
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

    pub fn send(&self, bytes: &[u8]) {
        let _ = self.ws.send_with_u8_array(bytes);
    }

    /// Closes without firing `closed`.
    pub fn close(&self) {
        self.ws.set_onclose(None);
        let _ = self.ws.close();
    }
}

/// A session's current socket and how long to wait before the next one.
#[derive(Debug, Default)]
pub struct Link {
    socket: Option<Socket>,
    /// Consecutive failed attempts, for backoff.
    attempts: u32,
}

impl Link {
    /// Replaces the socket, closing the old one.
    pub fn attach(&mut self, socket: Socket) {
        if let Some(old) = self.socket.replace(socket) {
            old.close();
        }
    }

    pub fn socket(&self) -> Option<&Socket> {
        self.socket.as_ref()
    }

    /// The room welcomed this socket, so the backoff starts over.
    pub fn welcomed(&mut self) {
        self.attempts = 0;
    }

    /// The socket is gone. Returns how long to wait before the next try.
    pub fn closed(&mut self) -> u32 {
        if let Some(old) = self.socket.take() {
            old.close();
        }
        self.attempts = self.attempts.saturating_add(1);
        backoff_ms(self.attempts)
    }
}

/// 500 ms after the first failure, doubling to at most 5 s.
fn backoff_ms(attempts: u32) -> u32 {
    (250u32 << attempts.min(5)).min(5000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_sits_beside_the_page_under_any_prefix() {
        assert_eq!(dir("/"), "/");
        assert_eq!(dir(""), "/");
        assert_eq!(dir("/seek/"), "/seek/");
        assert_eq!(dir("/seek/index.html"), "/seek/");
    }

    #[test]
    fn backoff_doubles_from_half_a_second_to_five() {
        let waits: Vec<u32> = (1..=7).map(backoff_ms).collect();
        assert_eq!(waits, [500, 1000, 2000, 4000, 5000, 5000, 5000]);
    }
}
