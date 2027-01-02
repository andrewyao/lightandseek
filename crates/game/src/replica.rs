//! The client half of the protocol.
//!
//! One `Replica` per connection. It holds what the room last said, predicts
//! the local avatar, and interpolates everyone else. The shell forwards
//! bytes, calls `input` once per 50 ms client tick, and reads `view`.
//!
//! Prediction: every unacked `Input` stays in `pending`. On each snapshot
//! the local avatar restarts from the server's position and replays
//! `pending` through `physics::step`, the function the room runs, so with
//! steady delivery the prediction equals the server's result exactly.
//!
//! The crate has no clock, so the shell passes `now_ms` (any monotonic
//! milliseconds) to `receive` and `view` for interpolation.

use std::collections::VecDeque;

use crate::geom::{Vec2, Vec3};
use crate::hazard::Hazard;
use crate::model::{
    AvatarState, Body, Busy, Cause, Control, Costume, District, Input, LobbyConfig, Member, Notice,
    Phase, PlayerId, Projectile, Refusal, Role, Status, Tick,
};
use crate::physics;
use crate::rules::{
    self, Allegiance, MAX_FLASKS, MAX_FOOD, MAX_RACKS, TICK_HZ, Threat, Tuning, Vitals, Zone,
    costume, mobility,
};
use crate::seat::SeatKey;
use crate::weapon::{Arms, Weapon};
use crate::wire::{self, ClientMsg, Frame, ServerMsg, WireError};
use crate::world::{Flask, Food, Rack, World};

const TICK_MS: f64 = 1000.0 / TICK_HZ as f64;
/// Other avatars render this far behind the newest snapshot.
const INTERP_MS: f64 = 100.0;
const KEPT_SNAPSHOTS: usize = 10;
/// Unacked inputs beyond this drop the oldest. The room keeps far fewer.
const MAX_PENDING: usize = 64;
/// A clock sample this far off the estimate replaces it outright.
const CLOCK_SNAP_MS: f64 = 250.0;

/// Something the HUD may want to toast. Every frame updates the view.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Roster,
    RoundStart,
    Caught {
        hider: PlayerId,
        by: PlayerId,
    },
    RoundEnd {
        winner: Role,
        champion: Option<PlayerId>,
    },
    Refused(Refusal),
    /// A newer socket resumed this player; this one is about to close.
    Replaced,
    Died {
        hider: PlayerId,
        cause: Cause,
    },
    Thawed {
        hider: PlayerId,
        by: PlayerId,
    },
    /// `by` fired a shot. Whom it strikes, if anyone, comes later as
    /// `Caught` or `Downed`.
    Shot {
        by: PlayerId,
    },
    /// A hider's shot from `by` put `player` down. In `Mode::Arena`, `by`
    /// knocked `player` out.
    Downed {
        player: PlayerId,
        by: PlayerId,
    },
    /// In a combat mode, `by` struck `player`, who can take `left` more.
    Wounded {
        player: PlayerId,
        by: PlayerId,
        left: u8,
    },
    /// The arena has begun a hazard, or ended the districts' pact.
    Notice(Notice),
}

/// One avatar as the engine should draw it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AvatarView {
    pub id: PlayerId,
    pub body: Body,
    pub role: Role,
    pub status: Status,
    pub control: Control,
    /// The weapon in hand, with a shot left.
    pub armed: Option<Weapon>,
    /// What it wears.
    pub costume: Costume,
    /// Its district while a pact holds.
    pub district: Option<District>,
    pub busy: Option<Busy>,
}

impl AvatarView {
    pub fn allegiance(&self) -> Allegiance {
        Allegiance {
            id: self.id,
            role: self.role,
            district: self.district,
        }
    }
}

/// Everything the engine and HUD read for one frame.
#[derive(Debug)]
pub struct ViewState<'a> {
    pub you: PlayerId,
    pub host: Option<PlayerId>,
    pub config: LobbyConfig,
    pub roster: &'a [Member],
    pub phase: Phase,
    /// `None` in the lobby.
    pub world: Option<&'a World>,
    pub seeker: Option<PlayerId>,
    /// Your avatar, predicted. `None` while spectating or in the lobby.
    pub me: Option<AvatarView>,
    /// Everyone else, interpolated. While hiding, a seeker receives none.
    pub others: Vec<AvatarView>,
    pub hiders_left: usize,
    /// Until the current phase's deadline, by the estimated server clock.
    pub seconds_left: f32,
    /// The safe zone. `None` in the lobby.
    pub zone: Option<Zone>,
    /// Ripe food.
    pub food: Vec<Food>,
    /// Full flasks.
    pub flasks: Vec<Flask>,
    /// Stocked racks.
    pub racks: Vec<Rack>,
    /// What you hold.
    pub arms: Option<Arms>,
    /// Shots in flight, interpolated like `others`, and those that just
    /// landed, where they did.
    pub flights: Vec<Projectile>,
    /// Seconds until you can move again, while a shot has you down.
    pub down_left: Option<f32>,
    /// Your meters, while you are in play.
    pub vitals: Option<Vitals>,
    /// What is killing your predicted avatar where it stands, and how
    /// fast: the danger zone or the arena's hazard, during the seek.
    pub threat: Option<Threat>,
    /// The arena's hazard as it lies now.
    pub hazard: Option<Hazard>,
    /// The numbers the lobby's balance sets, as prediction runs them.
    pub tuning: Tuning,
}

impl ViewState<'_> {
    /// The seeker's screen stays black while hiders hide, except in a
    /// combat mode, where both sides scatter.
    pub fn blind(&self) -> bool {
        matches!(self.phase, Phase::Hiding { .. })
            && !self.config.mode.combat()
            && self.me.is_some_and(|m| m.role == Role::Seeker)
    }
}

#[derive(Debug)]
struct Snapshot {
    tick: Tick,
    avatars: Vec<AvatarState>,
    flights: Vec<Projectile>,
}

#[derive(Debug)]
struct Round {
    world: World,
    seeker: PlayerId,
}

#[derive(Debug)]
pub struct Replica {
    key: SeatKey,
    you: PlayerId,
    host: Option<PlayerId>,
    config: LobbyConfig,
    roster: Vec<Member>,
    phase: Phase,
    round: Option<Round>,
    /// Oldest first.
    snapshots: VecDeque<Snapshot>,
    /// Unacked inputs, oldest first.
    pending: VecDeque<Input>,
    next_input: u32,
    /// The local avatar: server state plus `pending` replayed.
    predicted: Option<AvatarState>,
    /// Estimated `local_ms - server_tick * TICK_MS`.
    clock: Option<f64>,
    zone: Zone,
    food: u64,
    flasks: u8,
    racks: u8,
    arms: Option<Arms>,
    vitals: Option<Vitals>,
    hazard: Option<Hazard>,
}

impl Replica {
    /// The first frame on every socket. `seat` is the `key` of an earlier
    /// `Replica` of this room, to reclaim its avatar after a reload.
    pub fn hello(name: &str, seat: Option<SeatKey>) -> Frame {
        wire::frame(&ClientMsg::Join {
            name: name.to_owned(),
            seat,
        })
    }

    pub fn configure(config: LobbyConfig) -> Frame {
        wire::frame(&ClientMsg::Configure(config))
    }

    pub fn start() -> Frame {
        wire::frame(&ClientMsg::Start)
    }

    /// Host only: end the round and go back to the lobby.
    pub fn to_lobby() -> Frame {
        wire::frame(&ClientMsg::ToLobby)
    }

    /// Leave the room for good. The room closes the socket in reply.
    pub fn leave() -> Frame {
        wire::frame(&ClientMsg::Leave)
    }

    /// Leave the running round but stay in the room for the next one.
    pub fn sit_out() -> Frame {
        wire::frame(&ClientMsg::SitOut)
    }

    /// Builds a replica from the room's first frame, which is `Seated`.
    pub fn new(welcome: &[u8]) -> Result<Replica, WireError> {
        let ServerMsg::Seated {
            key,
            you,
            host,
            config,
            roster,
        } = wire::decode(welcome)?
        else {
            return Err(WireError::Unexpected);
        };
        Ok(Replica {
            key,
            you,
            host,
            config,
            roster,
            phase: Phase::Lobby,
            round: None,
            snapshots: VecDeque::new(),
            pending: VecDeque::new(),
            next_input: 1,
            predicted: None,
            clock: None,
            zone: Zone::EVERYWHERE,
            food: 0,
            flasks: 0,
            racks: 0,
            arms: None,
            vitals: None,
            hazard: None,
        })
    }

    pub fn you(&self) -> PlayerId {
        self.you
    }

    /// Proves this seat is yours to a later socket. Keep it from everyone
    /// else.
    pub fn key(&self) -> SeatKey {
        self.key
    }

    /// Applies one frame from the room. Call it from the socket handler, not
    /// the render loop, so a throttled tab still tracks the room.
    pub fn receive(&mut self, bytes: &[u8], now_ms: f64) -> Result<Option<Event>, WireError> {
        Ok(match wire::decode_server(bytes)? {
            ServerMsg::Welcome { .. } | ServerMsg::Seated { .. } | ServerMsg::Full => {
                return Err(WireError::Unexpected);
            }
            ServerMsg::Roster {
                host,
                config,
                roster,
            } => {
                self.host = host;
                self.config = config;
                self.roster = roster;
                Some(Event::Roster)
            }
            ServerMsg::RoundStart {
                world,
                seeker,
                roster,
            } => {
                self.round = Some(Round { world, seeker });
                self.roster = roster;
                self.snapshots.clear();
                self.pending.clear();
                self.predicted = None;
                Some(Event::RoundStart)
            }
            ServerMsg::Snapshot {
                tick,
                phase,
                ack,
                avatars,
                zone,
                food,
                vitals,
                flasks,
                racks,
                arms,
                flights,
                hazard,
            } => {
                self.observe_clock(tick, now_ms);
                self.hazard = hazard;
                self.phase = phase;
                self.zone = zone;
                self.food = food;
                self.flasks = flasks;
                self.racks = racks;
                self.arms = arms;
                self.vitals = vitals;
                if phase == Phase::Lobby {
                    self.round = None;
                }
                self.reconcile(ack, &avatars);
                self.snapshots.push_back(Snapshot {
                    tick,
                    avatars,
                    flights,
                });
                if self.snapshots.len() > KEPT_SNAPSHOTS {
                    self.snapshots.pop_front();
                }
                None
            }
            ServerMsg::Caught { hider, by } => Some(Event::Caught { hider, by }),
            ServerMsg::RoundEnd { winner, champion } => Some(Event::RoundEnd { winner, champion }),
            ServerMsg::Refused(why) => Some(Event::Refused(why)),
            ServerMsg::Replaced => Some(Event::Replaced),
            ServerMsg::Died { hider, cause } => Some(Event::Died { hider, cause }),
            ServerMsg::Thawed { hider, by } => Some(Event::Thawed { hider, by }),
            ServerMsg::Shot { by } => Some(Event::Shot { by }),
            ServerMsg::Downed { player, by } => Some(Event::Downed { player, by }),
            ServerMsg::Wounded { player, by, left } => Some(Event::Wounded { player, by, left }),
            ServerMsg::Notice(notice) => Some(Event::Notice(notice)),
        })
    }

    /// One client tick of intent: `mv.x` forward, `mv.y` strafe-right, both
    /// clamped to unit length, and whether Jump was pressed and Shoot is
    /// held. Moves the prediction and returns the frame to send,
    /// or `None` when you have no avatar. Shots are not predicted.
    pub fn input(&mut self, mv: Vec2, yaw: f32, jump: bool, shoot: bool) -> Option<Frame> {
        let me = self.predicted?;
        let world = &self.round.as_ref()?.world;
        let input = Input {
            tick: Tick(self.next_input),
            mv,
            yaw,
            jump,
            shoot,
        }
        .clamped();
        self.next_input += 1;
        let tuning = Tuning::new(self.config.balance);
        let mode = self.config.mode;
        let dress = costume(world.kind, mode, me.role, me.id);
        let body = match mobility(
            mode,
            self.phase,
            me.role,
            me.status,
            dress,
            self.vitals,
            tuning,
        ) {
            Some(speed) => physics::step(me.body, &input, speed, world),
            None => physics::fall(me.body, world),
        };
        self.predicted = Some(AvatarState { body, ..me });
        if self.pending.len() == MAX_PENDING {
            self.pending.pop_front();
        }
        self.pending.push_back(input);
        Some(wire::frame(&ClientMsg::Input(input)))
    }

    fn reconcile(&mut self, ack: Tick, avatars: &[AvatarState]) {
        while self.pending.front().is_some_and(|i| i.tick <= ack) {
            self.pending.pop_front();
        }
        let (Some(server), Some(round)) = (
            avatars.iter().find(|a| a.id == self.you).copied(),
            self.round.as_ref(),
        ) else {
            self.predicted = None;
            return;
        };
        let mut body = server.body;
        let tuning = Tuning::new(self.config.balance);
        let speed = mobility(
            self.config.mode,
            self.phase,
            server.role,
            server.status,
            costume(round.world.kind, self.config.mode, server.role, server.id),
            self.vitals,
            tuning,
        );
        for input in &self.pending {
            body = match speed {
                Some(speed) => physics::step(body, input, speed, &round.world),
                None => physics::fall(body, &round.world),
            };
        }
        self.predicted = Some(AvatarState { body, ..server });
    }

    fn observe_clock(&mut self, tick: Tick, now_ms: f64) {
        let sample = now_ms - f64::from(tick.0) * TICK_MS;
        self.clock = Some(match self.clock {
            Some(c) if (sample - c).abs() < CLOCK_SNAP_MS => c + (sample - c) * 0.1,
            _ => sample,
        });
    }

    fn server_ticks(&self, now_ms: f64) -> f64 {
        match (self.clock, self.snapshots.back()) {
            (Some(c), _) => (now_ms - c) / TICK_MS,
            (None, Some(s)) => f64::from(s.tick.0),
            (None, None) => 0.0,
        }
    }

    pub fn view(&self, now_ms: f64) -> ViewState<'_> {
        let control = |id: PlayerId| {
            let m = self.roster.iter().find(|m| m.id == id);
            m.map_or(Control::Human, |m| m.control)
        };
        let dress = |id: PlayerId, role: Role| match &self.round {
            Some(r) => costume(r.world.kind, self.config.mode, role, id),
            None => Costume::Person,
        };
        let me = self.predicted.map(|s| AvatarView {
            id: s.id,
            body: s.body,
            role: s.role,
            status: s.status,
            control: Control::Human,
            armed: s.armed,
            costume: dress(s.id, s.role),
            district: s.district,
            busy: s.busy,
        });
        let at = self.server_ticks(now_ms) - INTERP_MS / TICK_MS;
        let others = match self.snapshots.back() {
            None => Vec::new(),
            Some(newest) => newest
                .avatars
                .iter()
                .filter(|a| a.id != self.you)
                .map(|a| AvatarView {
                    id: a.id,
                    body: self.interpolate(a, at),
                    role: a.role,
                    status: a.status,
                    control: control(a.id),
                    armed: a.armed,
                    costume: dress(a.id, a.role),
                    district: a.district,
                    busy: a.busy,
                })
                .collect(),
        };
        let hiders_left = self.snapshots.back().map_or(0, |s| {
            s.avatars
                .iter()
                .filter(|a| a.role == Role::Hider && a.status.in_play())
                .count()
        });
        let deadline = match self.phase {
            Phase::Lobby => None,
            Phase::Hiding { until } | Phase::Seeking { until } | Phase::Results { until, .. } => {
                Some(until)
            }
        };
        let secs_until = |u: Tick| {
            ((f64::from(u.0) - self.server_ticks(now_ms)) / f64::from(TICK_HZ)).max(0.0) as f32
        };
        let seconds_left = deadline.map_or(0.0, secs_until);
        let down_left = me.and_then(|m| match m.status {
            Status::Down { until } => Some(secs_until(until)),
            _ => None,
        });
        let zone = self.round.as_ref().map(|_| self.zone);
        let food = self.round.as_ref().map_or_else(Vec::new, |r| {
            r.world
                .food
                .iter()
                .take(MAX_FOOD)
                .enumerate()
                .filter(|(i, _)| self.food & (1u64 << i) != 0)
                .map(|(_, f)| *f)
                .collect()
        });
        let flasks = self.round.as_ref().map_or_else(Vec::new, |r| {
            r.world
                .flasks
                .iter()
                .take(MAX_FLASKS)
                .enumerate()
                .filter(|(i, _)| self.flasks & (1u8 << i) != 0)
                .map(|(_, f)| *f)
                .collect()
        });
        let racks = self.round.as_ref().map_or_else(Vec::new, |r| {
            r.world
                .racks
                .iter()
                .take(MAX_RACKS)
                .enumerate()
                .filter(|(i, _)| self.racks & (1u8 << i) != 0)
                .map(|(_, b)| *b)
                .collect()
        });
        let mortal = |m: &AvatarView| {
            matches!(self.phase, Phase::Seeking { .. })
                && self.vitals.is_some()
                && (m.role == Role::Hider || self.config.mode.combat())
        };
        let threat = me
            .filter(mortal)
            .zip(self.round.as_ref())
            .and_then(|(m, r)| rules::threat(&r.world, self.zone, self.hazard, m.body));
        ViewState {
            you: self.you,
            host: self.host,
            config: self.config,
            roster: &self.roster,
            phase: self.phase,
            world: self.round.as_ref().map(|r| &r.world),
            seeker: self.round.as_ref().map(|r| r.seeker),
            me,
            others,
            hiders_left,
            seconds_left,
            zone,
            food,
            flasks,
            racks,
            arms: self.arms,
            flights: self.flights(at),
            down_left,
            vitals: self.vitals,
            threat,
            hazard: self.round.as_ref().and(self.hazard),
            tuning: Tuning::new(self.config.balance),
        }
    }

    /// `newest`'s body at server time `at`, blended between the two kept
    /// snapshots around it. Clamps at both ends.
    fn interpolate(&self, newest: &AvatarState, at: f64) -> Body {
        let body_at = |s: &Snapshot| s.avatars.iter().find(|a| a.id == newest.id).map(|a| a.body);
        let mut later: Option<(f64, Body)> = None;
        for s in self.snapshots.iter().rev() {
            let Some(body) = body_at(s) else { break };
            let t = f64::from(s.tick.0);
            if t <= at {
                return match later {
                    Some((lt, lb)) if lt > t => lerp(body, lb, ((at - t) / (lt - t)) as f32),
                    _ => body,
                };
            }
            later = Some((t, body));
        }
        later.map_or(newest.body, |(_, b)| b)
    }

    /// The shots at server time `at`: each in the last snapshot at or
    /// before it moves toward where the next has it, and one fired in
    /// between flies out from its shooter's eye. Before the oldest kept
    /// snapshot, that snapshot's.
    fn flights(&self, at: f64) -> Vec<Projectile> {
        let Some(base) = self
            .snapshots
            .iter()
            .rposition(|s| f64::from(s.tick.0) <= at)
        else {
            return self
                .snapshots
                .front()
                .map_or_else(Vec::new, |s| s.flights.clone());
        };
        let now = &self.snapshots[base];
        let Some(next) = self.snapshots.get(base + 1) else {
            return now.flights.clone();
        };
        let (t0, t1) = (f64::from(now.tick.0), f64::from(next.tick.0));
        let t = ((at - t0) / (t1 - t0).max(1.0)).clamp(0.0, 1.0) as f32;
        let toward = |a: Projectile, from: Vec3, to: Vec3| Projectile {
            at: lerp3(from, to, t),
            landed: false,
            ..a
        };
        let mut out: Vec<Projectile> = now
            .flights
            .iter()
            .map(|&a| match next.flights.iter().find(|b| b.id == a.id) {
                Some(b) if !a.landed => toward(a, a.at, b.at),
                _ => a,
            })
            .collect();
        for &b in &next.flights {
            if !now.flights.iter().any(|a| a.id == b.id) {
                out.push(toward(b, b.from, b.at));
            }
        }
        out
    }
}

fn lerp3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    Vec3::new(
        a.x + (b.x - a.x) * t,
        a.y + (b.y - a.y) * t,
        a.z + (b.z - a.z) * t,
    )
}

fn lerp(a: Body, b: Body, t: f32) -> Body {
    let tau = std::f32::consts::TAU;
    let turn = (b.yaw - a.yaw).rem_euclid(tau);
    let turn = if turn > tau / 2.0 { turn - tau } else { turn };
    Body {
        pos: a.pos.lerp(b.pos, t),
        yaw: a.yaw + turn * t,
        y: a.y + (b.y - a.y) * t,
        vy: b.vy,
        leap: b.leap,
        glide: b.glide,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Mode;

    fn arrow(id: u32, z: f32, landed: bool) -> Projectile {
        Projectile {
            id,
            by: PlayerId(2),
            weapon: Weapon::Bow,
            from: Vec3::new(0.0, 0.6, 0.0),
            at: Vec3::new(0.0, 0.6, z),
            yaw: 0.0,
            landed,
        }
    }

    fn snapshot(tick: u32, flights: Vec<Projectile>) -> Vec<u8> {
        wire::encode(&ServerMsg::Snapshot {
            tick: Tick(tick),
            phase: Phase::Seeking { until: Tick(999) },
            ack: Tick(0),
            avatars: Vec::new(),
            zone: Zone::EVERYWHERE,
            food: 0,
            vitals: None,
            flasks: 0,
            racks: 0,
            arms: None,
            flights,
            hazard: None,
        })
    }

    #[test]
    fn arrows_fly_smoothly_between_snapshots_and_land_where_the_room_says() {
        let welcome = wire::encode(&ServerMsg::Seated {
            key: SeatKey::from_bytes([7; 16]),
            you: PlayerId(1),
            host: None,
            config: LobbyConfig {
                mode: Mode::Classic,
                ..LobbyConfig::default()
            },
            roster: Vec::new(),
        });
        let mut r = Replica::new(&welcome).expect("a welcome");
        let frames = [
            snapshot(10, vec![arrow(1, 1.5, false)]),
            snapshot(11, vec![arrow(1, 3.0, false), arrow(2, 1.5, false)]),
            snapshot(12, vec![arrow(1, 3.5, true), arrow(2, 3.0, false)]),
        ];
        for (i, f) in frames.iter().enumerate() {
            r.receive(f, i as f64 * TICK_MS).expect("a snapshot");
        }
        let z = |r: &Replica, at: f64| -> Vec<(u32, f32, bool)> {
            r.flights(at)
                .iter()
                .map(|a| (a.id, a.at.z, a.landed))
                .collect()
        };
        assert_eq!(
            z(&r, 10.5),
            [(1, 2.25, false), (2, 0.75, false)],
            "between two ticks, and a new one out from its archer's eye"
        );
        assert_eq!(
            z(&r, 11.5),
            [(1, 3.25, false), (2, 2.25, false)],
            "toward where it landed"
        );
        assert_eq!(z(&r, 12.0), [(1, 3.5, true), (2, 3.0, false)]);
        assert_eq!(z(&r, 9.0), [(1, 1.5, false)], "before the oldest, as it is");
    }
}
