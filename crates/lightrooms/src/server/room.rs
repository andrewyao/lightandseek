//! Rooms: one tokio task per live room, each the only owner of its
//! [`Game`]. Sockets talk to a room through its channel, and the task
//! ticks the room every 50 ms.
//!
//! A room starts on its first join, unless `MAX_ROOMS` already run. It stops
//! as soon as it has no socket and no player, so the last one to leave ends
//! it. A room whose sockets dropped but whose players are within their grace
//! lingers, so a player who reloads comes back to the same round. Rooms are
//! ephemeral: nothing is written to disk.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::rooms::{Listed, Listing, MAX_ROOMS, Summary};
use crate::{ConnId, Game, LINGER_MS, Step, TICK_MS, To};
use axum::body::Bytes;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{info, warn};

pub use crate::RoomName;

const TICK: Duration = Duration::from_millis(TICK_MS);
/// How long an empty room keeps running.
pub const LINGER: Duration = Duration::from_millis(LINGER_MS);

/// Frames a room holds for one socket, about three seconds of snapshots. A
/// socket that falls further behind is dropped from the room, which closes
/// its queue. Its player keeps the seat for the game's grace period, and the
/// client's resume gets it back, so closing loses no state that a dropped
/// frame would not.
pub const QUEUE: usize = 64;

#[derive(Debug)]
enum Cmd {
    Join {
        conn: ConnId,
        hello: Bytes,
        out: mpsc::Sender<Bytes>,
        /// `Err` means the room refused this socket. A dropped reply means the
        /// room stopped first, and the caller retries.
        reply: oneshot::Sender<Result<(), ()>>,
    },
    Frame {
        conn: ConnId,
        bytes: Bytes,
    },
    Leave {
        conn: ConnId,
    },
    Shutdown,
}

/// The live rooms of one game. The lock guards only this map, never a
/// room's game.
#[derive(Debug)]
pub struct Rooms<G> {
    reg: Arc<Mutex<Registry>>,
    linger: Duration,
    game: PhantomData<fn() -> G>,
}

impl<G> Clone for Rooms<G> {
    fn clone(&self) -> Self {
        Rooms {
            reg: self.reg.clone(),
            linger: self.linger,
            game: PhantomData,
        }
    }
}

#[derive(Debug, Default)]
struct Registry {
    live: HashMap<RoomName, Live>,
    next_epoch: u64,
    next_conn: u64,
    closed: bool,
}

#[derive(Debug)]
struct Live {
    /// Also the room's place in the list: later rooms have larger epochs.
    epoch: u64,
    summary: Summary,
    tx: mpsc::UnboundedSender<Cmd>,
    task: JoinHandle<()>,
}

/// Why `Rooms::join` turned a socket away.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// A bad hello, or shutdown.
    Hello,
    /// The hello would start a room past `MAX_ROOMS`.
    Full,
}

/// A socket's handle on its room after a successful join.
#[derive(Debug)]
pub struct Member {
    pub conn: ConnId,
    tx: mpsc::UnboundedSender<Cmd>,
}

impl Member {
    /// False once the room has stopped.
    pub fn frame(&self, bytes: Bytes) -> bool {
        self.tx
            .send(Cmd::Frame {
                conn: self.conn,
                bytes,
            })
            .is_ok()
    }

    pub fn leave(&self) {
        let _ = self.tx.send(Cmd::Leave { conn: self.conn });
    }
}

impl<G: Game> Rooms<G> {
    /// `linger` is how long a room outlives its last socket.
    pub fn new(linger: Duration) -> Rooms<G> {
        Rooms {
            reg: Arc::default(),
            linger,
            game: PhantomData,
        }
    }

    /// Hands a socket's first frame to its room, starting the room if needed
    /// and allowed. The receiver yields
    /// the room's frames for this socket and ends once the room lets go of
    /// it: on leave, on a resume elsewhere, or when it falls `QUEUE` behind.
    pub async fn join(
        &self,
        room: &RoomName,
        hello: Bytes,
    ) -> Result<(Member, mpsc::Receiver<Bytes>), Refused> {
        let conn = {
            let mut reg = self.lock();
            reg.next_conn += 1;
            ConnId(reg.next_conn)
        };
        let (out, frames) = mpsc::channel(QUEUE);
        loop {
            let (epoch, tx) = self.live(room)?;
            let (reply, answer) = oneshot::channel();
            let join = Cmd::Join {
                conn,
                hello: hello.clone(),
                out: out.clone(),
                reply,
            };
            if tx.send(join).is_err() {
                self.forget(room, epoch);
                continue;
            }
            match answer.await {
                Ok(Ok(())) => return Ok((Member { conn, tx }, frames)),
                Ok(Err(())) => return Err(Refused::Hello),
                Err(_) => self.forget(room, epoch),
            }
        }
    }

    /// Stops every room, closing its sockets, and waits for its task. Later
    /// joins are refused.
    pub async fn shutdown(&self) {
        let live: Vec<Live> = {
            let mut reg = self.lock();
            reg.closed = true;
            reg.live.drain().map(|(_, l)| l).collect()
        };
        for l in &live {
            let _ = l.tx.send(Cmd::Shutdown);
        }
        for l in live {
            let _ = l.task.await;
        }
    }

    /// Rooms with a running task.
    pub fn live_count(&self) -> usize {
        self.lock().live.len()
    }

    /// The room list, oldest room first.
    pub fn listing(&self) -> Listing {
        let reg = self.lock();
        let mut live: Vec<(&RoomName, &Live)> = reg.live.iter().collect();
        live.sort_by_key(|(_, l)| l.epoch);
        Listing::new(live.into_iter().map(|(name, l)| Listed {
            name: name.as_str().to_owned(),
            summary: l.summary.clone(),
        }))
    }

    /// Records what the room list shows for this generation of `room`.
    fn report(&self, room: &RoomName, epoch: u64, summary: Summary) {
        let mut reg = self.lock();
        if let Some(l) = reg.live.get_mut(room).filter(|l| l.epoch == epoch) {
            l.summary = summary;
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Registry> {
        self.reg.lock().expect("registry lock")
    }

    fn live(&self, room: &RoomName) -> Result<(u64, mpsc::UnboundedSender<Cmd>), Refused> {
        let mut reg = self.lock();
        if reg.closed {
            return Err(Refused::Hello);
        }
        if let Some(l) = reg.live.get(room) {
            return Ok((l.epoch, l.tx.clone()));
        }
        if reg.live.len() >= MAX_ROOMS {
            return Err(Refused::Full);
        }
        reg.next_epoch += 1;
        let epoch = reg.next_epoch;
        let (tx, rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(run(self.clone(), room.clone(), epoch, rx));
        reg.live.insert(
            room.clone(),
            Live {
                epoch,
                summary: G::new(0).summary(),
                tx: tx.clone(),
                task,
            },
        );
        Ok((epoch, tx))
    }

    /// Drops the registry entry for `room` if it is still generation `epoch`.
    fn forget(&self, room: &RoomName, epoch: u64) {
        let mut reg = self.lock();
        if reg.live.get(room).is_some_and(|l| l.epoch == epoch) {
            reg.live.remove(room);
        }
    }

    /// Removes this room from the registry unless more commands are queued.
    /// Commands that slip in after this are dropped, and a dropped `Join`
    /// reply makes the joiner start a fresh room.
    fn retire(&self, room: &RoomName, epoch: u64, rx: &mpsc::UnboundedReceiver<Cmd>) -> bool {
        let mut reg = self.lock();
        if !rx.is_empty() {
            return false;
        }
        if reg.live.get(room).is_some_and(|l| l.epoch == epoch) {
            reg.live.remove(room);
        }
        true
    }
}

/// The std hasher's keys come from OS randomness, and the clock separates
/// rooms started in the same process.
fn entropy() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    RandomState::new().hash_one(nanos)
}

struct Room<G> {
    name: RoomName,
    game: G,
    sockets: HashMap<ConnId, mpsc::Sender<Bytes>>,
}

async fn run<G: Game>(
    rooms: Rooms<G>,
    name: RoomName,
    epoch: u64,
    mut rx: mpsc::UnboundedReceiver<Cmd>,
) {
    let mut room = Room {
        name: name.clone(),
        game: G::new(entropy()),
        sockets: HashMap::new(),
    };
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Burst);
    let mut empty_since: Option<Instant> = None;
    let mut shown = room.game.summary();
    loop {
        tokio::select! {
            cmd = rx.recv() => {
                let Some(cmd) = cmd else { return };
                if let Cmd::Shutdown = cmd {
                    room.close_all();
                    return;
                }
                room.handle(cmd);
            }
            _ = ticker.tick() => {
                let step = room.game.tick();
                room.perform(step);
            }
        }
        let summary = room.game.summary();
        if summary != shown {
            rooms.report(&name, epoch, summary.clone());
            shown = summary;
        }
        if !room.sockets.is_empty() {
            empty_since = None;
        } else if (room.game.is_empty()
            || empty_since.get_or_insert_with(Instant::now).elapsed() >= rooms.linger)
            && rooms.retire(&name, epoch, &rx)
        {
            info!(room = name.as_str(), "room empty, stopped");
            return;
        }
    }
}

impl<G: Game> Room<G> {
    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Join {
                conn,
                hello,
                out,
                reply,
            } => match self.game.join(conn, &hello) {
                Err(why) => {
                    warn!(
                        room = self.name.as_str(),
                        conn = conn.0,
                        ?why,
                        "rejected hello"
                    );
                    let _ = reply.send(Err(()));
                }
                Ok(step) => {
                    self.sockets.insert(conn, out);
                    let _ = reply.send(Ok(()));
                    info!(room = self.name.as_str(), conn = conn.0, "join");
                    self.perform(step);
                }
            },
            Cmd::Frame { conn, bytes } => {
                if !self.sockets.contains_key(&conn) {
                    return;
                }
                match self.game.frame(conn, &bytes) {
                    Ok(step) => self.perform(step),
                    Err(why) => {
                        warn!(
                            room = self.name.as_str(),
                            conn = conn.0,
                            ?why,
                            "protocol error, closing socket"
                        );
                        self.leave(conn);
                    }
                }
            }
            Cmd::Leave { conn } => self.leave(conn),
            Cmd::Shutdown => {}
        }
    }

    /// Dropping the socket's sender ends its queue, which ends the socket.
    fn leave(&mut self, conn: ConnId) {
        if self.sockets.remove(&conn).is_none() {
            return;
        }
        info!(room = self.name.as_str(), conn = conn.0, "leave");
        let step = self.game.leave(conn);
        self.perform(step);
    }

    /// Never waits on a socket. One whose queue is full or gone leaves.
    fn perform(&mut self, step: Step<G::Frame>) {
        let mut behind = Vec::new();
        for (to, frame) in step.send {
            let bytes = Bytes::copy_from_slice(frame.as_ref());
            let mut send = |(conn, out): (&ConnId, &mpsc::Sender<Bytes>)| {
                if out.try_send(bytes.clone()).is_err() {
                    behind.push(*conn);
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
            self.sockets.remove(&conn);
        }
        for conn in behind {
            if self.sockets.contains_key(&conn) {
                warn!(
                    room = self.name.as_str(),
                    conn = conn.0,
                    "socket stopped taking frames, closing"
                );
                self.leave(conn);
            }
        }
    }

    fn close_all(&mut self) {
        self.sockets.clear();
    }
}
