//! lightandseek's rooms on Cloudflare. The Worker is routed at
//! `andrewyao.app/seek/ws/*`, in front of the static site that serves the
//! client, and `/seek/ws/{room}` reaches the room of that name, one Durable
//! Object per room. `/seek/rooms` is the room list, from the one `Directory`
//! object every room reports to.

use lightrooms::worker::{DirectoryObject, RoomObject};
use worker::{
    Context, DurableObject, Env, Request, Response, Result, State, durable_object, event,
};

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    lightrooms::worker::route(req, &env, "/seek").await
}

#[durable_object(fetch)]
pub struct Room(RoomObject<game::Hosted<WebKeys>>);

/// Seat keys from the runtime's `crypto.getRandomValues`.
#[derive(Debug)]
pub struct WebKeys;

impl game::SeatKeys for WebKeys {
    fn fresh() -> Option<game::SeatKey> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).ok()?;
        Some(game::SeatKey::from_bytes(bytes))
    }
}

impl std::fmt::Debug for Room {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl DurableObject for Room {
    fn new(state: State, env: Env) -> Self {
        Room(RoomObject::new(state, env))
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        self.0.fetch(req).await
    }
}

#[durable_object(fetch)]
pub struct Directory(DirectoryObject);

impl std::fmt::Debug for Directory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl DurableObject for Directory {
    fn new(state: State, env: Env) -> Self {
        Directory(DirectoryObject::new(state, env))
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        self.0.fetch(req).await
    }
}
