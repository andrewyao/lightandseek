//! The Cloudflare Worker shell. Each room is a Durable Object that owns its
//! game from its first join, plus a socket pump per connection; one
//! `directory` object keeps the room list. Both are generic here, and a
//! game exports them through its own `#[durable_object]` structs, since the
//! macro cannot export a generic type:
//!
//! ```ignore
//! #[durable_object(fetch)]
//! pub struct Room(RoomObject<game::Room>);
//! impl DurableObject for Room {
//!     fn new(state: State, env: Env) -> Self { Room(RoomObject::new(state, env)) }
//!     async fn fetch(&self, req: Request) -> Result<Response> { self.0.fetch(req).await }
//! }
//! ```

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use futures::StreamExt;
use worker::js_sys::{Date, Math, Reflect};
use worker::{
    Delay, Env, Method, Request, RequestInit, Response, Result, State, WebSocket, WebSocketPair,
    WebsocketEvent, wasm_bindgen_futures, web_sys,
};

use crate::directory::{HEARTBEAT_MS, Registry};
use crate::rooms::Summary;
use crate::{ConnId, Game, RoomName, Step, To};

/// The bindings every game's `wrangler.toml` names.
const ROOMS: &str = "ROOMS";
const DIRECTORY: &str = "DIRECTORY";
/// Unsent bytes a socket may hold before the room drops it, the stand-in
/// for the server shell's 64-frame queue. A world welcome is under 3 KB and
/// a snapshot about 50 bytes, so a reading client stays far below this, and
/// a dropped player resumes within the game's grace like any reload.
const BUFFERED_CAP: u32 = 256 * 1024;

/// The Worker's `fetch`. Under `prefix` (such as `/seek`), `{prefix}/rooms`
/// is the room list and `{prefix}/ws/{room}` reaches that room's object.
pub async fn route(req: Request, env: &Env, prefix: &str) -> Result<Response> {
    let path = req.path();
    let Some(rest) = path.strip_prefix(prefix) else {
        return Response::error("not found", 404);
    };
    if rest == "/rooms" {
        return directory(env)?
            .fetch_with_str("https://directory/list")
            .await;
    }
    let Some(name) = rest.strip_prefix("/ws/") else {
        return Response::error("not found", 404);
    };
    if RoomName::parse(name).is_none() {
        return Response::error("room must match ^[a-z0-9-]{1,64}$", 400);
    }
    if req.headers().get("Upgrade")?.as_deref() != Some("websocket") {
        return Response::error("expected a WebSocket upgrade", 426);
    }
    let stub = env.durable_object(ROOMS)?.get_by_name(name)?;
    stub.fetch_with_request(req).await
}

/// One room's Durable Object.
pub struct RoomObject<G> {
    shared: Rc<Shared<G>>,
}

impl<G> std::fmt::Debug for RoomObject<G> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomObject").finish_non_exhaustive()
    }
}

impl<G: Game> RoomObject<G> {
    pub fn new(state: State, env: Env) -> Self {
        RoomObject {
            shared: Rc::new(Shared {
                name: state.id().name(),
                env,
                live: RefCell::new(None),
                next_conn: Cell::new(0),
                next_gen: Cell::new(0),
            }),
        }
    }

    pub async fn fetch(&self, _req: Request) -> Result<Response> {
        let pair = WebSocketPair::new()?;
        pair.server.accept()?;
        // Recent compatibility dates deliver binary frames as `Blob`, which
        // Rust cannot read synchronously.
        Reflect::set(
            pair.server.as_ref(),
            &"binaryType".into(),
            &"arraybuffer".into(),
        )?;
        wasm_bindgen_futures::spawn_local(serve(self.shared.clone(), pair.server));
        Response::from_websocket(pair.client)
    }
}

struct Shared<G> {
    /// The room's name, as the Worker addressed this object by it.
    name: Option<String>,
    env: Env,
    live: RefCell<Option<Live<G>>>,
    next_conn: Cell<u64>,
    /// Tells a tick loop whether the room it was started for still exists.
    next_gen: Cell<u64>,
}

struct Live<G> {
    generation: u64,
    game: G,
    sockets: BTreeMap<ConnId, WebSocket>,
    /// `Date.now()` when the last socket went.
    empty_since: Option<f64>,
}

/// Pumps one socket. Its first frame must be a binary hello. A text frame
/// or protocol error closes this socket only.
async fn serve<G: Game>(shared: Rc<Shared<G>>, ws: WebSocket) {
    let conn = ConnId(shared.next_conn.get() + 1);
    shared.next_conn.set(conn.0);
    let Ok(mut events) = ws.events() else { return };
    let hello = match events.next().await {
        Some(Ok(WebsocketEvent::Message(m))) => m.bytes(),
        _ => None,
    };
    if hello.is_some() && !shared.admitted().await {
        let _ = ws.send_with_bytes(G::full().as_ref());
        let _ = ws.close(Some(1000), Some("room limit reached"));
        return;
    }
    if hello.is_some_and(|h| shared.join(conn, &h, &ws)) {
        while let Some(Ok(WebsocketEvent::Message(m))) = events.next().await {
            match m.bytes() {
                Some(bytes) if shared.frame(conn, &bytes) => {}
                _ => break,
            }
        }
        shared.leave(conn);
    }
    let _ = ws.close(Some(1000), None::<&str>);
}

impl<G: Game> Shared<G> {
    /// Whether a hello may go to the room: it runs already, or the directory
    /// has a slot for it.
    async fn admitted(&self) -> bool {
        if self.live.borrow().is_some() {
            return true;
        }
        match &self.name {
            Some(name) => claim(&self.env, name).await,
            None => true,
        }
    }

    /// Tells the directory, off the tick, without waiting.
    fn report(&self, summary: Summary) {
        if let Some(name) = self.name.clone() {
            let env = self.env.clone();
            wasm_bindgen_futures::spawn_local(async move {
                report(&env, &name, &summary).await;
            });
        }
    }

    fn release(&self) {
        if let Some(name) = self.name.clone() {
            let env = self.env.clone();
            wasm_bindgen_futures::spawn_local(async move {
                release(&env, &name).await;
            });
        }
    }

    fn join(self: &Rc<Self>, conn: ConnId, hello: &[u8], ws: &WebSocket) -> bool {
        let mut slot = self.live.borrow_mut();
        let live = match slot.as_mut() {
            Some(live) => live,
            None => {
                let generation = self.next_gen.get() + 1;
                self.next_gen.set(generation);
                // Runs only once this borrow is gone: spawned futures start
                // on a later microtask.
                wasm_bindgen_futures::spawn_local(tick_loop(self.clone(), generation));
                slot.insert(Live {
                    generation,
                    game: G::new(seed()),
                    sockets: BTreeMap::new(),
                    empty_since: None,
                })
            }
        };
        // A refused hello leaves a fresh room empty, and it retires after
        // its linger like any other.
        let Ok(step) = live.game.join(conn, hello) else {
            return false;
        };
        live.sockets.insert(conn, ws.clone());
        live.empty_since = None;
        live.perform(step);
        true
    }

    /// False once this socket should close: a protocol error, or the room
    /// already let go of it.
    fn frame(&self, conn: ConnId, bytes: &[u8]) -> bool {
        let mut slot = self.live.borrow_mut();
        let Some(live) = slot.as_mut().filter(|l| l.sockets.contains_key(&conn)) else {
            return false;
        };
        match live.game.frame(conn, bytes) {
            Ok(step) => {
                live.perform(step);
                true
            }
            Err(_) => {
                live.leave(conn);
                false
            }
        }
    }

    fn leave(&self, conn: ConnId) {
        if let Some(live) = self.live.borrow_mut().as_mut() {
            live.leave(conn);
        }
    }
}

/// Ticks the room every `TICK_MS` on a fixed schedule, catching up after a late
/// wake like the tokio server's burst interval, and reports it to the
/// directory when its summary changes or a heartbeat is due. Retires it once
/// it has no socket and no player, or has had no socket for `LINGER_MS`.
/// Ends as soon as its room is gone.
async fn tick_loop<G: Game>(shared: Rc<Shared<G>>, generation: u64) {
    let tick = crate::TICK_MS as f64;
    let mut due = Date::now() + tick;
    let mut shown: Option<Summary> = None;
    let mut reported_at = f64::NEG_INFINITY;
    loop {
        let wait = (due - Date::now()).max(0.0);
        Delay::from(Duration::from_millis(wait as u64)).await;
        due += tick;
        let mut slot = shared.live.borrow_mut();
        let Some(live) = slot.as_mut().filter(|l| l.generation == generation) else {
            return;
        };
        let step = live.game.tick();
        live.perform(step);
        let now = Date::now();
        if live.sockets.is_empty() {
            let lingered = now - *live.empty_since.get_or_insert(now) >= crate::LINGER_MS as f64;
            if live.game.is_empty() || lingered {
                *slot = None;
                shared.release();
                return;
            }
        } else {
            live.empty_since = None;
        }
        let summary = live.game.summary();
        if shown.as_ref() != Some(&summary) || now - reported_at >= HEARTBEAT_MS {
            shared.report(summary.clone());
            shown = Some(summary);
            reported_at = now;
        }
    }
}

impl<G: Game> Live<G> {
    /// Closing a socket ends its pump, whose `leave` then finds nothing.
    fn leave(&mut self, conn: ConnId) {
        let Some(ws) = self.sockets.remove(&conn) else {
            return;
        };
        let _ = ws.close(Some(1000), None::<&str>);
        let step = self.game.leave(conn);
        self.perform(step);
    }

    /// Never waits on a socket. One that is `BUFFERED_CAP` behind, or whose
    /// send fails, leaves.
    fn perform(&mut self, step: Step<G::Frame>) {
        let mut failed = Vec::new();
        for (to, frame) in step.send {
            let bytes = frame.as_ref();
            let mut send = |(conn, ws): (&ConnId, &WebSocket)| {
                let behind =
                    AsRef::<web_sys::WebSocket>::as_ref(ws).buffered_amount() > BUFFERED_CAP;
                if behind || ws.send_with_bytes(bytes).is_err() {
                    failed.push(*conn);
                }
            };
            match to {
                To::One(c) => self
                    .sockets
                    .get_key_value(&c)
                    .into_iter()
                    .for_each(&mut send),
                To::All => self.sockets.iter().for_each(&mut send),
            }
        }
        // A resume moved the player to a new socket. The old one holds no
        // player now, so the room needs no `leave` for it.
        for conn in step.close {
            if let Some(ws) = self.sockets.remove(&conn) {
                let _ = ws.close(Some(1000), Some("resumed elsewhere"));
            }
        }
        for conn in failed {
            self.leave(conn);
        }
    }
}

/// Not security-relevant: it only varies scenes and spawns between rooms.
fn seed() -> u64 {
    let half = || (Math::random() * 4_294_967_296.0) as u64;
    (half() << 32) | half()
}

/// The room list's Durable Object, named `directory`: rooms claim a slot
/// before they start, report their `Summary`, and release the slot when
/// they stop.
#[derive(Debug, Default)]
pub struct DirectoryObject {
    reg: RefCell<Registry>,
}

impl DirectoryObject {
    pub fn new(_state: State, _env: Env) -> Self {
        DirectoryObject {
            reg: RefCell::new(Registry::default()),
        }
    }

    /// `GET /list`, and from room objects `POST /claim/{room}` (409 when
    /// full), `POST /report/{room}` with a JSON `Summary`, and
    /// `POST /release/{room}`.
    pub async fn fetch(&self, mut req: Request) -> Result<Response> {
        let now = Date::now();
        let path = req.path();
        let mut parts = path.trim_start_matches('/').splitn(2, '/');
        let (verb, room) = (parts.next().unwrap_or(""), parts.next());
        match (verb, room) {
            ("list", None) => Response::from_json(&self.reg.borrow_mut().listing(now)),
            ("claim", Some(room)) => {
                if self.reg.borrow_mut().claim(room, now) {
                    Response::ok("")
                } else {
                    Response::error("room limit reached", 409)
                }
            }
            ("report", Some(room)) => {
                let room = room.to_owned();
                let summary: Summary = req.json().await?;
                self.reg.borrow_mut().report(&room, summary, now);
                Response::ok("")
            }
            ("release", Some(room)) => {
                self.reg.borrow_mut().release(room);
                Response::ok("")
            }
            _ => Response::error("not found", 404),
        }
    }
}

/// Whether `room` may start. A directory that cannot be reached lets it:
/// a missing list is better than no game.
async fn claim(env: &Env, room: &str) -> bool {
    match post(env, "claim", room, None).await {
        Ok(resp) => resp.status_code() != 409,
        Err(_) => true,
    }
}

async fn report(env: &Env, room: &str, summary: &Summary) {
    let Ok(body) = serde_json::to_string(summary) else {
        return;
    };
    let _ = post(env, "report", room, Some(body)).await;
}

async fn release(env: &Env, room: &str) {
    let _ = post(env, "release", room, None).await;
}

fn directory(env: &Env) -> Result<worker::Stub> {
    env.durable_object(DIRECTORY)?.get_by_name("directory")
}

async fn post(env: &Env, verb: &str, room: &str, body: Option<String>) -> Result<Response> {
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_body(body.map(|b| b.into()));
    let req = Request::new_with_init(&format!("https://directory/{verb}/{room}"), &init)?;
    directory(env)?.fetch_with_request(req).await
}
