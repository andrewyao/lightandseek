//! The server half of the protocol: one `Room` per room name.
//!
//! The lobby rules, membership, rounds, bots, and the fixed-step simulation
//! live here so a whole round runs in a test without a socket. The server
//! crate owns the tokio task and the sockets, calls these methods, and
//! performs the returned `Step`.
//!
//! The room task owns its `Room` exclusively, so it needs no lock.
//!
//! Membership per human: Connected(conn) -> Grace(until) -> Gone. A `Join`
//! with the seat's key reclaims the avatar until it is gone.

use std::collections::{BTreeMap, VecDeque};

use crate::bots::{Brain, INTEL_TICKS, Intel, Senses};
use crate::geom::Vec2;
use crate::hazard::{self, Hazard, Plan, Trial};
use crate::model::{
    AvatarState, Body, Busy, Cause, ConnId, Control, Costume, District, Input, Link, LobbyConfig,
    Member, Mode, Notice, Phase, PlayerId, Projectile, Refusal, Role, SceneKind, Seat, Sides,
    Status, Tick,
};
use crate::physics;
use crate::rng::Rng;
use crate::rooms;
use crate::rules::{
    self as rules, Aim, Allegiance, COMBAT_HITS, Closing, DANGER_SECS, DOWN_SECS, DRINK_SECS,
    Effect, FLASK_REFILL_SECS, FOOD_SECS, GRACE_TICKS, Landing, MAX_FLASKS, MAX_FOOD, MAX_NAME,
    MAX_RACKS, MIN_PLAYERS, RESCUE_SECS, RESPAWN_SECS, RESULTS_TICKS, TURN_SECS, Tuning, Vitals,
    WATER_SECS, Zone, can_catch, can_thaw, closing_at, costume, eye, hostile, mobility,
    on_pedestal, picks_up, reaches, rivals, secs, valid_balance, wields, within_reach,
};
use crate::seat::SeatKey;
use crate::weapon::Arms;
use crate::wire::{self, ClientMsg, Frame, ServerMsg, WireError};
use crate::world::World;
use crate::world::nav::NavGrid;

/// Queued inputs beyond this drop the oldest, so a burst cannot build lag.
const MAX_QUEUED: usize = 4;

pub use lightrooms::To;

/// What the shell must do after one call: send each frame, then close each
/// listed connection (a resume took its player over).
pub type Step = lightrooms::Step<Frame>;

/// `Step`'s frame builders. A trait, since `Step` is lightrooms'.
trait Emit {
    fn push(&mut self, to: To, msg: &ServerMsg);
}

impl Emit for Step {
    fn push(&mut self, to: To, msg: &ServerMsg) {
        self.send.push((to, wire::frame(msg)));
    }
}

#[derive(Debug)]
enum Presence {
    Connected(ConnId),
    Grace { until: Tick },
}

#[derive(Debug)]
struct Human {
    name: String,
    presence: Presence,
    /// Told only to the sockets that hold this seat.
    key: SeatKey,
}

#[derive(Debug)]
enum Stage {
    Lobby,
    Round(Box<Round>),
}

#[derive(Debug)]
struct Round {
    world: World,
    nav: NavGrid,
    clock: Clock,
    mode: Mode,
    /// The seeker the round began with. In `Mode::Zombie` more join it.
    seeker: PlayerId,
    avatars: BTreeMap<PlayerId, Avatar>,
    /// Ticks the seek phase lasts, for the zone's schedule.
    seek: u32,
    tuning: Tuning,
    /// Bit `i` is set while `world.food[i]` is ripe.
    food: u64,
    /// Bit `i` is set while `world.flasks[i]` is full.
    flasks: u8,
    /// Bit `i` is set while `world.racks[i]` is stocked.
    racks: u8,
    /// Shots in flight, and those that landed this tick, in firing order.
    flights: Vec<Flight>,
    /// The next shot's id.
    next_shot: u32,
    /// How the safe zone closes this round.
    closing: Closing,
    /// Rivals each player has struck down this round, for a free-for-all's
    /// champion.
    tags: BTreeMap<PlayerId, u32>,
    /// What bots have told their sides.
    intel: Intel,
    /// The arena's hazards and when in the seek each begins, in order.
    /// Empty outside `Mode::Hunger`.
    trials: Vec<Trial>,
}

/// A shot the room is flying.
#[derive(Copy, Clone, Debug)]
struct Flight {
    shot: Projectile,
    /// Where the shooter stood when it fired, which picks whom it strikes.
    side: Allegiance,
    /// Metres flown so far, which widen its cone.
    flown: f32,
    /// Metres of range left.
    left: f32,
}

/// A round's phases. `Phase` adds `Lobby` for the wire.
#[derive(Copy, Clone, Debug)]
enum Clock {
    Hiding {
        until: Tick,
    },
    Seeking {
        until: Tick,
    },
    Results {
        until: Tick,
        winner: Role,
        champion: Option<PlayerId>,
    },
}

impl Clock {
    fn phase(self) -> Phase {
        match self {
            Clock::Hiding { until } => Phase::Hiding { until },
            Clock::Seeking { until } => Phase::Seeking { until },
            Clock::Results {
                until,
                winner,
                champion,
            } => Phase::Results {
                until,
                winner,
                champion,
            },
        }
    }
}

#[derive(Debug)]
struct Avatar {
    state: AvatarState,
    driver: Driver,
    vitals: Vitals,
    meal: Option<Meal>,
    /// Whether it stood in one place through its last step.
    rested: bool,
    arms: Option<Arms>,
    /// Whether the latest input holds Shoot.
    drew: bool,
    /// Shoot went down this tick.
    pressed: bool,
    /// When an automatic weapon held down fires again.
    refire: Tick,
    /// A frozen hider's thaw under way.
    rescue: Option<Rescue>,
}

/// The hider thawing a frozen one, and ticks in a row it has stayed in
/// reach.
#[derive(Copy, Clone, Debug)]
struct Rescue {
    by: PlayerId,
    ticks: u32,
}

impl Avatar {
    /// What a catch, by hand or by shot, does to this hider in `mode`.
    fn capture(&mut self, mode: Mode, now: Tick) {
        match mode {
            Mode::Classic | Mode::Royale | Mode::Warfront | Mode::Hunger => {
                self.state.status = Status::Caught;
            }
            Mode::Arena => {
                self.state.status = Status::Down {
                    until: now.plus(secs(RESPAWN_SECS)),
                };
                self.meal = None;
            }
            Mode::Freeze => self.state.status = Status::Frozen,
            Mode::Zombie => {
                self.state.role = Role::Seeker;
                self.state.status = Status::Turning {
                    until: now.plus(secs(TURN_SECS)),
                };
                self.meal = None;
                self.arms = None;
                if let Driver::Bot(brain) = &mut self.driver {
                    brain.turn(Role::Seeker, mode);
                }
            }
        }
    }
}

impl Avatar {
    /// Whether `viewer` may see this one in `mode`: a veiled player is
    /// hidden from its rivals.
    fn visible_to(&self, viewer: &AvatarState, mode: Mode, world: &World) -> bool {
        !rules::unseen(world, mode, viewer, &self.state, self.vitals.veiled())
    }
}

/// Food being eaten: the spot, and ticks of eating so far.
#[derive(Copy, Clone, Debug)]
struct Meal {
    spot: usize,
    ticks: u32,
}

#[derive(Debug)]
enum Driver {
    Human(Inputs),
    Bot(Box<Brain>),
}

/// One human's input stream. The room consumes at most one per tick and
/// repeats the last when the queue is empty, so sending faster buys nothing.
#[derive(Debug, Default)]
struct Inputs {
    queue: VecDeque<Input>,
    /// The last consumed input, repeated while the queue is empty. Its tick
    /// is the `ack`.
    last: Input,
    /// Highest tick accepted, so duplicates and reorders are dropped.
    received: Tick,
}

impl Inputs {
    fn push(&mut self, input: Input) {
        if input.tick <= self.received {
            return;
        }
        self.received = input.tick;
        if self.queue.len() == MAX_QUEUED {
            self.queue.pop_front();
        }
        self.queue.push_back(input);
    }

    /// A repeat of `last` never jumps: one press is one jump.
    fn next(&mut self) -> Input {
        match self.queue.pop_front() {
            Some(i) => {
                self.last = i;
                i
            }
            None => Input {
                jump: false,
                ..self.last
            },
        }
    }

    /// A fresh client numbers its inputs from 1 again.
    fn restart(&mut self) {
        *self = Inputs {
            last: Input {
                yaw: self.last.yaw,
                ..Input::default()
            },
            ..Inputs::default()
        };
    }
}

#[derive(Debug)]
pub struct Room {
    rng: Rng,
    now: Tick,
    /// Never reused.
    next_id: u32,
    config: LobbyConfig,
    host: Option<PlayerId>,
    humans: BTreeMap<PlayerId, Human>,
    /// Stable bot ids, grown as rounds need more.
    bots: Vec<PlayerId>,
    stage: Stage,
}

impl Room {
    /// The shell seeds the room from OS entropy. `LobbyConfig::seed`
    /// overrides it at `Start`.
    pub fn new(seed: u64) -> Room {
        Room {
            rng: Rng::new(seed),
            now: Tick(0),
            next_id: 1,
            config: LobbyConfig::default(),
            host: None,
            humans: BTreeMap::new(),
            bots: Vec::new(),
            stage: Stage::Lobby,
        }
    }

    /// Handles a socket's first frame, which must be `Join` or an older
    /// page's `Hello`. A `Join` with the key of a seat still held reclaims it
    /// under the new name, and if that player still had a socket the step
    /// closes it. Anyone else is a new player, whose key is `fresh`: the
    /// shell draws it from secure randomness for every call.
    pub fn join(&mut self, conn: ConnId, hello: &[u8], fresh: SeatKey) -> Result<Step, WireError> {
        let (name, held, keyed) = match wire::decode(hello)? {
            ClientMsg::Join { name, seat } => (name, seat, true),
            // Its id says nothing about whose seat it was.
            ClientMsg::Hello { name, resume: _ } => (name, None, false),
            _ => return Err(WireError::Unexpected),
        };
        let mut step = Step::default();
        let resumed = held.and_then(|key| {
            let seat = self.humans.iter().find(|(_, h)| h.key == key);
            seat.map(|(id, _)| *id)
        });
        let you = match resumed {
            Some(id) => {
                let human = self.humans.get_mut(&id).expect("checked above");
                if let Presence::Connected(old) = human.presence {
                    step.push(To::One(old), &ServerMsg::Replaced);
                    step.close.push(old);
                }
                human.presence = Presence::Connected(conn);
                human.name = clean_name(&name, id);
                if let Some(inputs) = self.inputs_mut(id) {
                    inputs.restart();
                }
                id
            }
            None => {
                let id = self.mint();
                let name = clean_name(&name, id);
                self.humans.insert(
                    id,
                    Human {
                        name,
                        presence: Presence::Connected(conn),
                        key: fresh,
                    },
                );
                self.host.get_or_insert(id);
                id
            }
        };
        let roster = self.roster();
        let (host, config) = (self.host, self.config);
        let welcome = match self.humans.get(&you).filter(|_| keyed) {
            Some(human) => ServerMsg::Seated {
                key: human.key,
                you,
                host,
                config,
                roster: roster.clone(),
            },
            None => ServerMsg::Welcome {
                you,
                host,
                config,
                roster: roster.clone(),
            },
        };
        step.push(To::One(conn), &welcome);
        if let Stage::Round(r) = &self.stage {
            step.push(
                To::One(conn),
                &ServerMsg::RoundStart {
                    world: r.world.clone(),
                    seeker: r.seeker,
                    roster,
                },
            );
        }
        self.push_roster(&mut step);
        Ok(step)
    }

    /// Handles any later frame. An `Err` means the client broke the protocol:
    /// the shell closes that socket and calls `leave`.
    pub fn frame(&mut self, conn: ConnId, bytes: &[u8]) -> Result<Step, WireError> {
        let from = self.player_of(conn).ok_or(WireError::Unexpected)?;
        let mut step = Step::default();
        match wire::decode(bytes)? {
            ClientMsg::Hello { .. } | ClientMsg::Join { .. } => return Err(WireError::Unexpected),
            ClientMsg::Input(input) => {
                if let Some(inputs) = self.inputs_mut(from) {
                    inputs.push(input.clamped());
                }
            }
            ClientMsg::Configure(config) => match self.lobby_gate(from) {
                Err(why) => step.push(To::One(conn), &ServerMsg::Refused(why)),
                Ok(()) if !valid(&config) => {
                    step.push(To::One(conn), &ServerMsg::Refused(Refusal::BadConfig));
                }
                Ok(()) => {
                    self.config = config;
                    self.push_roster(&mut step);
                }
            },
            ClientMsg::Start => match self.lobby_gate(from) {
                Err(why) => step.push(To::One(conn), &ServerMsg::Refused(why)),
                Ok(()) => {
                    if let Some(seed) = self.config.seed {
                        self.rng = Rng::new(seed);
                    }
                    self.start_round(&mut step);
                }
            },
            ClientMsg::Leave => {
                self.remove_humans(&[from], &mut step);
                step.close.push(conn);
            }
            ClientMsg::SitOut => {
                let seated = match &mut self.stage {
                    Stage::Round(r) => r.avatars.remove(&from).is_some(),
                    Stage::Lobby => false,
                };
                if seated {
                    self.settle(&mut step);
                    self.push_roster(&mut step);
                } else {
                    step.push(To::One(conn), &ServerMsg::Refused(Refusal::NotInRound));
                }
            }
            ClientMsg::ToLobby => {
                if self.host != Some(from) {
                    step.push(To::One(conn), &ServerMsg::Refused(Refusal::NotHost));
                } else if matches!(self.stage, Stage::Round(_)) {
                    self.stage = Stage::Lobby;
                    self.push_roster(&mut step);
                }
            }
        }
        Ok(step)
    }

    /// The socket closed. Its player freezes for the grace period. A no-op
    /// for a connection that no longer holds a player.
    pub fn leave(&mut self, conn: ConnId) -> Step {
        let mut step = Step::default();
        let Some(id) = self.player_of(conn) else {
            return step;
        };
        let until = self.now.plus(GRACE_TICKS);
        if let Some(h) = self.humans.get_mut(&id) {
            h.presence = Presence::Grace { until };
        }
        if let Some(inputs) = self.inputs_mut(id) {
            inputs.queue.clear();
            inputs.last.mv = Vec2::ZERO;
        }
        self.push_roster(&mut step);
        step
    }

    /// Advances exactly one 50 ms step.
    pub fn tick(&mut self) -> Step {
        let mut step = Step::default();
        self.now = self.now.plus(1);
        self.expire_grace(&mut step);
        self.advance(&mut step);
        self.push_snapshots(&mut step);
        step
    }

    pub fn now(&self) -> Tick {
        self.now
    }

    pub fn phase(&self) -> Phase {
        match &self.stage {
            Stage::Lobby => Phase::Lobby,
            Stage::Round(r) => r.clock.phase(),
        }
    }

    pub fn host(&self) -> Option<PlayerId> {
        self.host
    }

    /// No players at all, not even one within its reconnect grace. A shell
    /// stops such a room once it holds no sockets either.
    pub fn is_empty(&self) -> bool {
        self.humans.is_empty()
    }

    /// The room as the room list shows it.
    pub fn summary(&self) -> rooms::Summary {
        rooms::Summary {
            players: self.humans.len().min(u8::MAX as usize) as u8,
            capacity: Some(self.config.players),
            host: self
                .host
                .and_then(|h| self.humans.get(&h))
                .map(|h| h.name.clone()),
            stage: match self.phase() {
                Phase::Lobby => rooms::Stage::Lobby,
                Phase::Hiding { .. } | Phase::Seeking { .. } => rooms::Stage::Playing,
                Phase::Results { .. } => rooms::Stage::Results,
            },
        }
    }

    pub fn config(&self) -> LobbyConfig {
        self.config
    }

    pub fn world(&self) -> Option<&World> {
        match &self.stage {
            Stage::Lobby => None,
            Stage::Round(r) => Some(&r.world),
        }
    }

    /// Every avatar, unfiltered, in id order.
    pub fn avatars(&self) -> Vec<AvatarState> {
        match &self.stage {
            Stage::Lobby => Vec::new(),
            Stage::Round(r) => r.avatars.values().map(|a| a.state).collect(),
        }
    }

    pub fn roster(&self) -> Vec<Member> {
        let round = match &self.stage {
            Stage::Round(r) => Some(r),
            Stage::Lobby => None,
        };
        let mut lobby_seats = self.config.players as usize;
        let mut out: Vec<Member> = self
            .humans
            .iter()
            .map(|(&id, h)| {
                let online = matches!(h.presence, Presence::Connected(_));
                let playing = match round {
                    Some(r) => r.avatars.contains_key(&id),
                    None if online && lobby_seats > 0 => {
                        lobby_seats -= 1;
                        true
                    }
                    None => false,
                };
                Member {
                    id,
                    name: h.name.clone(),
                    control: Control::Human,
                    seat: if playing {
                        Seat::Playing
                    } else {
                        Seat::Spectating
                    },
                    link: if online { Link::Online } else { Link::Away },
                }
            })
            .collect();
        if let Some(r) = round {
            for (k, id) in self.bots.iter().enumerate() {
                if r.avatars.contains_key(id) {
                    out.push(Member {
                        id: *id,
                        name: format!("Bot {}", k + 1),
                        control: Control::Bot,
                        seat: Seat::Playing,
                        link: Link::Online,
                    });
                }
            }
        }
        out
    }

    fn mint(&mut self) -> PlayerId {
        let id = PlayerId(self.next_id);
        self.next_id += 1;
        id
    }

    fn player_of(&self, conn: ConnId) -> Option<PlayerId> {
        self.humans
            .iter()
            .find(|(_, h)| matches!(h.presence, Presence::Connected(c) if c == conn))
            .map(|(id, _)| *id)
    }

    fn connected(&self) -> impl Iterator<Item = (PlayerId, ConnId)> + '_ {
        self.humans.iter().filter_map(|(id, h)| match h.presence {
            Presence::Connected(c) => Some((*id, c)),
            Presence::Grace { .. } => None,
        })
    }

    fn inputs_mut(&mut self, id: PlayerId) -> Option<&mut Inputs> {
        let Stage::Round(r) = &mut self.stage else {
            return None;
        };
        match &mut r.avatars.get_mut(&id)?.driver {
            Driver::Human(inputs) => Some(inputs),
            Driver::Bot(_) => None,
        }
    }

    fn lobby_gate(&self, from: PlayerId) -> Result<(), Refusal> {
        if self.host != Some(from) {
            Err(Refusal::NotHost)
        } else if !matches!(self.stage, Stage::Lobby) {
            Err(Refusal::NotInLobby)
        } else {
            Ok(())
        }
    }

    /// Seats the first `config.players` connected humans and fills the
    /// seats left with bots, on a fresh world. Falls back to the lobby when
    /// no human is connected to play.
    fn start_round(&mut self, step: &mut Step) {
        let players = self.config.players as usize;
        let humans: Vec<PlayerId> = self.connected().map(|(id, _)| id).take(players).collect();
        let wanted = players.saturating_sub(humans.len());
        while self.bots.len() < wanted {
            let id = self.mint();
            self.bots.push(id);
        }
        let bots = &self.bots[..wanted];
        if humans.is_empty() || humans.len() + bots.len() < MIN_PLAYERS as usize {
            self.stage = Stage::Lobby;
            self.push_roster(step);
            return;
        }
        let kind = self
            .config
            .map()
            .unwrap_or_else(|| SceneKind::ALL[self.rng.below(SceneKind::ALL.len())]);
        let world = World::generate(kind, self.rng.next_u64());
        let nav = NavGrid::new(&world);

        let mut ids: Vec<PlayerId> = humans.iter().chain(bots).copied().collect();
        ids.sort();
        let mode = self.config.mode;
        let places = seat(mode, &ids, &world, &mut self.rng);
        let seeker = places
            .iter()
            .find(|p| p.role == Role::Seeker)
            .map_or(ids[0], |p| p.id);
        let until = self.now.plus(secs(self.config.hide_secs.into()));
        let mut avatars = BTreeMap::new();
        for &Place {
            id,
            role,
            pos,
            district,
        } in &places
        {
            let driver = if self.humans.contains_key(&id) {
                Driver::Human(Inputs::default())
            } else {
                Driver::Bot(Box::new(Brain::new(role, mode, self.config.bot_skill)))
            };
            let state = AvatarState {
                id,
                body: if mode.held(Phase::Hiding { until }) {
                    Body {
                        pos,
                        ..Body::default()
                    }
                } else {
                    physics::dropped(pos)
                },
                role,
                status: Status::Active,
                armed: None,
                district,
                busy: None,
            };
            avatars.insert(
                id,
                Avatar {
                    state,
                    driver,
                    vitals: Vitals::FULL,
                    meal: None,
                    rested: false,
                    arms: None,
                    drew: false,
                    pressed: false,
                    refire: Tick(0),
                    rescue: None,
                },
            );
        }
        let food = all_ripe(world.food.len());
        let flasks = (1u8 << world.flasks.len().min(MAX_FLASKS)).wrapping_sub(1);
        let racks = (1u8 << world.racks.len().min(MAX_RACKS)).wrapping_sub(1);
        let sent = world.clone();
        let closing = match mode {
            Mode::Royale => Closing::royale(&world, &mut self.rng),
            Mode::Hunger => Closing::hunger(&world),
            _ => Closing::standard(&world),
        };
        let seek = secs(self.config.seek_secs.into());
        let trials = if mode.terms().trials {
            hazard::schedule(&world, seek, &mut self.rng)
        } else {
            Vec::new()
        };
        self.stage = Stage::Round(Box::new(Round {
            world,
            nav,
            clock: Clock::Hiding { until },
            mode: self.config.mode,
            seeker,
            avatars,
            seek,
            tuning: Tuning::new(self.config.balance),
            food,
            flasks,
            racks,
            flights: Vec::new(),
            next_shot: 0,
            closing,
            tags: BTreeMap::new(),
            intel: Intel::new(),
            trials,
        }));
        let msg = ServerMsg::RoundStart {
            world: sent,
            seeker,
            roster: self.roster(),
        };
        step.push(To::All, &msg);
        self.push_roster(step);
    }

    fn expire_grace(&mut self, step: &mut Step) {
        let now = self.now;
        let gone: Vec<PlayerId> = self
            .humans
            .iter()
            .filter(|(_, h)| matches!(h.presence, Presence::Grace { until } if until <= now))
            .map(|(id, _)| *id)
            .collect();
        if !gone.is_empty() {
            self.remove_humans(&gone, step);
        }
    }

    /// Takes players out of the room and their avatars out of any round. A
    /// departing host hands the room to the earliest connected human, or
    /// failing that the earliest one still within grace.
    fn remove_humans(&mut self, gone: &[PlayerId], step: &mut Step) {
        for id in gone {
            self.humans.remove(id);
            if let Stage::Round(r) = &mut self.stage {
                r.avatars.remove(id);
            }
        }
        if self.host.is_some_and(|h| gone.contains(&h)) {
            let next = self
                .connected()
                .map(|(id, _)| id)
                .next()
                .or_else(|| self.humans.keys().next().copied());
            self.host = next;
        }
        self.settle(step);
        self.push_roster(step);
    }

    /// Ends a live round whose seekers are all gone or whose hiders are all
    /// caught, frozen, turned, or dead.
    fn settle(&mut self, step: &mut Step) {
        let Stage::Round(r) = &mut self.stage else {
            return;
        };
        if let Clock::Results { .. } = r.clock {
            return;
        }
        r.dissolve(step);
        if r.mode.free_for_all() {
            let standing: Vec<PlayerId> = r
                .avatars
                .values()
                .filter(|a| a.state.status.in_play())
                .map(|a| a.state.id)
                .collect();
            // An arena knocks players out only for a while: only the clock
            // ends it, unless everyone else has left.
            let over = match r.mode {
                Mode::Arena => r.avatars.len() < 2,
                _ => standing.len() < 2,
            };
            if over {
                let champion = match r.mode {
                    Mode::Arena => r.top_tagger(),
                    _ => standing.first().copied(),
                };
                r.finish(self.now, Role::Hider, champion, step);
            }
            return;
        }
        let standing = |role: Role| {
            r.avatars
                .values()
                .any(|a| a.state.role == role && (!r.mode.combat() || a.state.status.in_play()))
        };
        let winner = if !standing(Role::Seeker) {
            Role::Hider
        } else if !r
            .avatars
            .values()
            .any(|a| a.state.role == Role::Hider && a.state.status.in_play())
        {
            Role::Seeker
        } else {
            return;
        };
        r.finish(self.now, winner, None, step);
    }

    fn advance(&mut self, step: &mut Step) {
        let now = self.now;
        let Stage::Round(r) = &mut self.stage else {
            return;
        };
        if let Clock::Results { until, .. } = r.clock {
            if now >= until {
                self.start_round(step);
            }
            return;
        }
        r.recover(now);
        r.herald(now, step);
        r.simulate(now, &mut self.rng);
        r.sustain(now, &mut self.rng, step);
        r.arm(&mut self.rng);
        r.shoot(now, step);
        if let Clock::Seeking { .. } = r.clock
            && !r.mode.combat()
        {
            r.turn(now);
            r.thaw(step);
            r.catch(now, step);
        }
        for a in r.avatars.values_mut() {
            a.state.armed = a.arms.map(|a| a.weapon);
        }
        // A catch on the deadline tick wins for the seeker, so settle first.
        self.settle(step);
        let Stage::Round(r) = &mut self.stage else {
            return;
        };
        match r.clock {
            Clock::Hiding { until } if now >= until => {
                let seek = secs(self.config.seek_secs.into());
                r.clock = Clock::Seeking {
                    until: now.plus(seek),
                };
            }
            Clock::Seeking { until } if now >= until => {
                let (winner, champion) = r.at_time();
                r.finish(now, winner, champion, step);
            }
            _ => {}
        }
    }

    fn push_roster(&self, step: &mut Step) {
        let msg = ServerMsg::Roster {
            host: self.host,
            config: self.config,
            roster: self.roster(),
        };
        step.push(To::All, &msg);
    }

    /// One snapshot per connection. While hiding, the seeker's has no
    /// hiders, and a veiled player is missing from the other side's.
    fn push_snapshots(&self, step: &mut Step) {
        let phase = self.phase();
        let (zone, food, flasks, racks, hazard) = match &self.stage {
            Stage::Lobby => (Zone::EVERYWHERE, 0, 0, 0, None),
            Stage::Round(r) => (
                r.zone(self.now),
                r.food,
                r.flasks,
                r.racks,
                r.hazard(self.now),
            ),
        };
        for (id, conn) in self.connected() {
            let (avatars, ack, vitals, arms, flights) = match &self.stage {
                Stage::Lobby => (Vec::new(), Tick(0), None, None, Vec::new()),
                Stage::Round(r) => {
                    let mine = r.avatars.get(&id);
                    let seeking = mine.is_some_and(|a| a.state.role == Role::Seeker);
                    let blind =
                        matches!(phase, Phase::Hiding { .. }) && seeking && !r.mode.combat();
                    let avatars = r
                        .avatars
                        .values()
                        .filter(|a| !blind || a.state.role == Role::Seeker)
                        .filter(|a| mine.is_none_or(|m| a.visible_to(&m.state, r.mode, &r.world)))
                        .map(|a| a.state)
                        .collect();
                    let ack = match mine.map(|a| &a.driver) {
                        Some(Driver::Human(inputs)) => inputs.last.tick,
                        _ => Tick(0),
                    };
                    let vitals = mine.filter(|a| a.state.status.in_play()).map(|a| a.vitals);
                    let arms = mine.and_then(|a| a.arms);
                    let flights = if blind {
                        Vec::new()
                    } else {
                        r.flights.iter().map(|f| f.shot).collect()
                    };
                    (avatars, ack, vitals, arms, flights)
                }
            };
            let msg = ServerMsg::Snapshot {
                tick: self.now,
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
            };
            step.push(To::One(conn), &msg);
        }
    }
}

impl Round {
    /// Players whose time down is over stand up. In `Mode::Arena` they
    /// come back fresh and empty-handed at the spawn farthest from every
    /// rival.
    fn recover(&mut self, now: Tick) {
        let rising: Vec<PlayerId> = self
            .avatars
            .values()
            .filter(|a| matches!(a.state.status, Status::Down { until } if now >= until))
            .map(|a| a.state.id)
            .collect();
        for id in rising {
            let at = (self.mode == Mode::Arena)
                .then(|| self.far_spawn(id))
                .flatten();
            let Some(a) = self.avatars.get_mut(&id) else {
                continue;
            };
            a.state.status = Status::Active;
            if let Some(pos) = at {
                a.state.body = Body {
                    pos,
                    yaw: a.state.body.yaw,
                    ..Body::default()
                };
                a.vitals = Vitals::FULL;
                a.arms = None;
            }
        }
    }

    /// The spawn whose nearest rival of `id` in play is farthest away.
    fn far_spawn(&self, id: PlayerId) -> Option<Vec2> {
        let me = self.avatars.get(&id)?.state;
        let rivals: Vec<Vec2> = self
            .avatars
            .values()
            .filter(|a| a.state.status.in_play() && hostile(self.mode, &me, &a.state))
            .map(|a| a.state.body.pos)
            .collect();
        let gap = |p: &Vec2| {
            rivals
                .iter()
                .map(|r| r.distance(*p))
                .fold(f32::INFINITY, f32::min)
        };
        self.world
            .spawns
            .iter()
            .copied()
            .max_by(|a, b| gap(a).total_cmp(&gap(b)))
    }

    /// Who has struck down the most rivals, the lowest id among equals, if
    /// anyone struck any.
    fn top_tagger(&self) -> Option<PlayerId> {
        self.tags
            .iter()
            .filter(|(id, n)| **n > 0 && self.avatars.contains_key(id))
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
            .map(|(id, _)| *id)
    }

    /// Ends the districts' pact once everyone still in play shares one
    /// district: no one has a district any more, and they fight on.
    fn dissolve(&mut self, step: &mut Step) {
        if self.mode.sides() != Sides::Districts {
            return;
        }
        let standing: Vec<Option<District>> = self
            .avatars
            .values()
            .filter(|a| a.state.status.in_play())
            .map(|a| a.state.district)
            .collect();
        let one_district = match standing.split_first() {
            Some((Some(first), rest)) => {
                !rest.is_empty() && rest.iter().all(|d| d == &Some(*first))
            }
            _ => false,
        };
        if !one_district {
            return;
        }
        for a in self.avatars.values_mut() {
            a.state.district = None;
        }
        step.push(To::All, &ServerMsg::Notice(Notice::PactOver));
    }

    /// Ticks into the seek, while it runs.
    fn elapsed(&self, now: Tick) -> Option<u32> {
        match self.clock {
            Clock::Seeking { until } => Some(self.seek.saturating_sub(now.until(until))),
            _ => None,
        }
    }

    /// The trial under way, and the ticks since it began.
    fn trial(&self, now: Tick) -> Option<(Plan, u32)> {
        hazard::under_way(&self.trials, &self.world, self.elapsed(now)?)
    }

    /// The arena's hazard as it lies now.
    fn hazard(&self, now: Tick) -> Option<Hazard> {
        let (plan, since) = self.trial(now)?;
        plan.at(&self.world, since)
    }

    /// Tells everyone of the trial that begins this tick.
    fn herald(&self, now: Tick, step: &mut Step) {
        if let Some((plan, 0)) = self.trial(now) {
            step.push(To::All, &ServerMsg::Notice(plan.notice()));
        }
    }

    /// Who wins when the clock runs out. Hiders outlast seekers in the
    /// classic modes. A war goes to the side with more players standing,
    /// hiders on a tie. An arena goes to its top tagger, a royale or a
    /// hunger games to its top tagger still standing.
    fn at_time(&self) -> (Role, Option<PlayerId>) {
        let count = |role: Role| {
            self.avatars
                .values()
                .filter(|a| a.state.role == role && a.state.status.in_play())
                .count()
        };
        match self.mode {
            Mode::Warfront if count(Role::Seeker) > count(Role::Hider) => (Role::Seeker, None),
            Mode::Arena => (Role::Hider, self.top_tagger()),
            Mode::Royale | Mode::Hunger => {
                let standing = |id: &PlayerId| {
                    self.avatars
                        .get(id)
                        .is_some_and(|a| a.state.status.in_play())
                };
                let best = self
                    .avatars
                    .values()
                    .filter(|a| a.state.status.in_play())
                    .map(|a| (self.tags.get(&a.state.id).copied().unwrap_or(0), a.state.id))
                    .filter(|(_, id)| standing(id))
                    .max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)))
                    .map(|(_, id)| id);
                (Role::Hider, best)
            }
            _ => (Role::Hider, None),
        }
    }

    /// Zombies whose turn is over start seeking.
    fn turn(&mut self, now: Tick) {
        for a in self.avatars.values_mut() {
            if let Status::Turning { until } = a.state.status
                && now >= until
            {
                a.state.status = Status::Active;
            }
        }
    }

    /// Each frozen hider, in id order, stands free again once one active
    /// hider has stayed in reach of it for `RESCUE_SECS`. A rescuer keeps
    /// its place while in reach; else the lowest id in reach starts over.
    fn thaw(&mut self, step: &mut Step) {
        let rescuers: Vec<AvatarState> = self
            .avatars
            .values()
            .map(|a| a.state)
            .filter(|s| s.role == Role::Hider && s.status == Status::Active)
            .collect();
        for a in self.avatars.values_mut() {
            let s = &mut a.state;
            if s.status != Status::Frozen {
                a.rescue = None;
                continue;
            }
            let body = s.body;
            let mut in_reach = rescuers.iter().filter(|r| can_thaw(r.body, body));
            a.rescue = match a.rescue {
                Some(p) if in_reach.clone().any(|r| r.id == p.by) => Some(Rescue {
                    ticks: p.ticks.saturating_add(1),
                    ..p
                }),
                _ => in_reach.next().map(|r| Rescue { by: r.id, ticks: 1 }),
            };
            if let Some(p) = a.rescue.filter(|p| p.ticks >= secs(RESCUE_SECS)) {
                a.rescue = None;
                s.status = Status::Active;
                step.push(
                    To::All,
                    &ServerMsg::Thawed {
                        hider: s.id,
                        by: p.by,
                    },
                );
            }
        }
    }

    /// Every active seeker catches the hiders in play in its reach, and the
    /// mode says what that does to them.
    fn catch(&mut self, now: Tick, step: &mut Step) {
        let seekers: Vec<AvatarState> = self
            .avatars
            .values()
            .map(|a| a.state)
            .filter(|s| s.role == Role::Seeker && s.status == Status::Active)
            .collect();
        for a in self.avatars.values_mut() {
            if a.state.role != Role::Hider || !a.state.status.in_play() {
                continue;
            }
            let Some(by) = seekers
                .iter()
                .find(|k| can_catch(k.body, a.state.body, &self.world, self.tuning))
            else {
                continue;
            };
            a.capture(self.mode, now);
            let msg = ServerMsg::Caught {
                hider: a.state.id,
                by: by.id,
            };
            step.push(To::All, &msg);
        }
    }

    /// An active player standing on a stocked rack takes its weapon if its
    /// hands are empty or the rack's outranks what it holds, then each
    /// emptied rack may restock.
    fn arm(&mut self, rng: &mut Rng) {
        let mode = self.mode;
        let Round {
            world,
            racks,
            avatars,
            ..
        } = self;
        for a in avatars.values_mut() {
            let s = a.state;
            if s.status != Status::Active {
                continue;
            }
            let dress = costume(world.kind, mode, s.role, s.id);
            for (i, rack) in world.racks.iter().enumerate().take(MAX_RACKS) {
                let bit = 1u8 << i;
                if *racks & bit != 0
                    && reaches(s.body, rack.at)
                    && wields(dress, rack.weapon)
                    && Arms::takes(a.arms, rack.weapon)
                {
                    *racks &= !bit;
                    a.arms = Some(Arms::full(rack.weapon));
                    break;
                }
            }
        }
        let refill = 1.0 / secs(mode.terms().rack_secs) as f32;
        for i in 0..world.racks.len().min(MAX_RACKS) {
            let bit = 1u8 << i;
            if *racks & bit == 0 && rng.chance(refill) {
                *racks |= bit;
            }
        }
    }

    /// Shots that landed last tick are gone and the rest fly on, in firing
    /// order. Then every armed player free to move, in id order, fires one
    /// from its eye along its yaw if Shoot went down this tick, or if it
    /// holds an automatic weapon down and its next round is due. A shot
    /// flies its first tick at once: one struck before its turn fires
    /// nothing.
    fn shoot(&mut self, now: Tick, step: &mut Step) {
        self.flights.retain(|f| !f.shot.landed);
        for i in 0..self.flights.len() {
            self.fly(i, now, step);
        }
        let phase = self.clock.phase();
        // Combat waits for the seek: the hide is for scattering and arming.
        if self.mode.combat() && !matches!(phase, Phase::Seeking { .. }) {
            return;
        }
        let mode = self.mode;
        let firing: Vec<PlayerId> = self
            .avatars
            .values()
            .filter(|a| a.drew)
            .map(|a| a.state.id)
            .collect();
        for by in firing {
            let tuning = self.tuning;
            let Some(shooter) = self.avatars.get_mut(&by).filter(|a| {
                let dress = Costume::Person;
                mobility(
                    mode,
                    phase,
                    a.state.role,
                    a.state.status,
                    dress,
                    None,
                    tuning,
                )
                .is_some()
            }) else {
                continue;
            };
            let Some(arms) = shooter.arms else {
                continue;
            };
            let spec = arms.weapon.spec();
            let due = match spec.auto {
                Some(_) => shooter.pressed || now >= shooter.refire,
                None => shooter.pressed,
            };
            if !due {
                continue;
            }
            shooter.arms = arms.spent();
            shooter.refire = now.plus(spec.auto.unwrap_or(0));
            let body = shooter.state.body;
            let from = eye(body);
            self.flights.push(Flight {
                shot: Projectile {
                    id: self.next_shot,
                    by,
                    weapon: arms.weapon,
                    from,
                    at: from,
                    yaw: body.yaw,
                    landed: false,
                },
                side: shooter.state.allegiance(),
                flown: 0.0,
                left: spec.range(tuning),
            });
            self.next_shot = self.next_shot.wrapping_add(1);
            step.push(To::All, &ServerMsg::Shot { by });
            self.fly(self.flights.len() - 1, now, step);
        }
    }

    /// Flight `i` flies one tick and strikes whom it reaches first. A
    /// seeker's shot catches a hider in play. A hider's puts any other
    /// active player down. In a combat mode a shot strikes any active
    /// rival, and the mode says what that does to it. Others it passes
    /// through, as it does its own shooter.
    fn fly(&mut self, i: usize, now: Tick, step: &mut Step) {
        let Some(&Flight {
            shot,
            side,
            flown,
            left,
        }) = self.flights.get(i)
        else {
            return;
        };
        let (mode, role) = (self.mode, side.role);
        let target = |a: &&Avatar| {
            a.state.id != shot.by
                && if mode.combat() {
                    a.state.status == Status::Active && rivals(mode, side, a.state.allegiance())
                } else {
                    match role {
                        Role::Seeker => a.state.role == Role::Hider && a.state.status.in_play(),
                        Role::Hider => a.state.status == Status::Active,
                    }
                }
        };
        let bodies = self
            .avatars
            .values()
            .filter(target)
            .map(|a| (a.state.id, a.state.body));
        let aim = Aim {
            at: shot.at,
            yaw: shot.yaw,
            flown,
            left,
        };
        let flight = rules::fly(shot.weapon, aim, &self.world, bodies);
        let stride = shot.weapon.spec().step();
        if let Some(f) = self.flights.get_mut(i) {
            f.shot.at = flight.to;
            f.shot.landed = flight.end.is_some();
            f.flown = flown + stride;
            f.left = left - stride;
        }
        let Some(Landing::Hit(id)) = flight.end else {
            return;
        };
        let Some(struck) = self.avatars.get_mut(&id) else {
            return;
        };
        let by = shot.by;
        if mode.combat() {
            struck.vitals.wounds = struck.vitals.wounds.saturating_add(1);
            let left = COMBAT_HITS.saturating_sub(struck.vitals.wounds);
            if left > 0 {
                step.push(
                    To::All,
                    &ServerMsg::Wounded {
                        player: id,
                        by,
                        left,
                    },
                );
                return;
            }
            struck.capture(mode, now);
            *self.tags.entry(by).or_insert(0) += 1;
            let msg = match mode {
                Mode::Arena => ServerMsg::Downed { player: id, by },
                _ => ServerMsg::Caught { hider: id, by },
            };
            step.push(To::All, &msg);
            return;
        }
        match role {
            Role::Seeker => {
                struck.capture(self.mode, now);
                step.push(To::All, &ServerMsg::Caught { hider: id, by });
            }
            Role::Hider => {
                struck.state.status = Status::Down {
                    until: now.plus(secs(DOWN_SECS)),
                };
                struck.meal = None;
                step.push(To::All, &ServerMsg::Downed { player: id, by });
            }
        }
    }

    fn finish(&mut self, now: Tick, winner: Role, champion: Option<PlayerId>, step: &mut Step) {
        self.flights.clear();
        self.clock = Clock::Results {
            until: now.plus(RESULTS_TICKS),
            winner,
            champion,
        };
        step.push(To::All, &ServerMsg::RoundEnd { winner, champion });
    }

    fn zone(&self, now: Tick) -> Zone {
        closing_at(self.closing, self.clock.phase(), self.seek, now)
    }

    /// Hunger, thirst, eating, drinking, potions, the danger zone, and the
    /// arena's hazard, for every player in play in id order, then food
    /// regrowth. One that is down neither eats nor picks up a flask. Only
    /// hiders die of thirst or the zone, except in a combat mode, where
    /// everyone does. Where the mode holds players on pedestals through
    /// the hide, one that steps off dies.
    fn sustain(&mut self, now: Tick, rng: &mut Rng, step: &mut Step) {
        let zone = self.zone(now);
        let hazard = self.hazard(now);
        let terms = self.mode.terms();
        let held = self.mode.held(self.clock.phase());
        let spared = |role: Role| role == Role::Seeker && !self.mode.combat();
        let Round {
            world,
            food,
            flasks,
            avatars,
            ..
        } = self;
        let per_tick = |s: u32| 1.0 / secs(s) as f32;
        for a in avatars.values_mut() {
            let (s, v) = (&mut a.state, &mut a.vitals);
            s.busy = None;
            if !s.status.in_play() {
                continue;
            }
            let free = s.status == Status::Active;
            let body = s.body;
            v.food = (v.food - per_tick(FOOD_SECS)).max(0.0);
            v.water = (v.water - per_tick(WATER_SECS)).max(0.0);
            if a.rested && world.by_water(body.pos, body.y) {
                v.water = (v.water + per_tick(DRINK_SECS)).min(1.0);
                if free && v.water < 1.0 {
                    s.busy = Some(Busy::Drinking);
                }
            }
            let underfoot = world
                .food
                .iter()
                .enumerate()
                .take(MAX_FOOD)
                .find(|(i, f)| *food & (1u64 << i) != 0 && within_reach(body, f));
            a.meal = match underfoot {
                Some((spot, f)) if free && f.dish.wanted(v.food) => {
                    let ticks = match a.meal {
                        Some(m) if m.spot == spot => m.ticks + 1,
                        _ => 1,
                    };
                    if ticks >= f.dish.eat_ticks() {
                        *food &= !(1u64 << spot);
                        v.food = (v.food + f.dish.fill()).min(1.0);
                        None
                    } else {
                        Some(Meal { spot, ticks })
                    }
                }
                Some(_) | None => None,
            };
            if let Some(spot) = a.meal.and_then(|m| u8::try_from(m.spot).ok()) {
                s.busy = Some(Busy::Eating { spot });
            }
            v.chew = match (a.meal, underfoot) {
                (Some(m), Some((_, f))) => m.ticks as f32 / f.dish.eat_ticks() as f32,
                _ => 0.0,
            };
            v.effect = v.effect.filter(|e| e.left > 1).map(|e| Effect {
                left: e.left - 1,
                ..e
            });
            for (i, f) in world.flasks.iter().enumerate().take(MAX_FLASKS) {
                let bit = 1u8 << i;
                if free && *flasks & bit != 0 && picks_up(body, f) {
                    *flasks &= !bit;
                    let left = u16::try_from(secs(f.potion.secs())).unwrap_or(u16::MAX);
                    v.effect = Some(Effect {
                        potion: f.potion,
                        left,
                    });
                }
            }
            let threat = if spared(s.role) {
                None
            } else {
                rules::threat(world, zone, hazard, body)
            };
            v.danger = threat.map_or(0, |t| v.danger.saturating_add(t.harm));
            let cause = if spared(s.role) {
                None
            } else if held && free && !on_pedestal(world, body) {
                Some(Cause::Pedestal)
            } else if v.water <= 0.0 {
                Some(Cause::Thirst)
            } else if terms.starves && v.food <= 0.0 {
                Some(Cause::Hunger)
            } else if u32::from(v.danger) > secs(DANGER_SECS) {
                threat.map(|t| t.cause)
            } else {
                None
            };
            if let Some(cause) = cause {
                s.status = Status::Died(cause);
                step.push(To::All, &ServerMsg::Died { hider: s.id, cause });
            }
        }
        let refill = per_tick(FLASK_REFILL_SECS);
        for i in 0..world.flasks.len().min(MAX_FLASKS) {
            let bit = 1u8 << i;
            if *flasks & bit == 0 && rng.chance(refill) {
                *flasks |= bit;
            }
        }
        let regrow = per_tick(terms.regrow_secs);
        for i in 0..world.food.len().min(MAX_FOOD) {
            let bit = 1u64 << i;
            if *food & bit == 0 && rng.chance(regrow) {
                *food |= bit;
            }
        }
    }

    /// Moves every avatar one step. Bots decide from the state at the start
    /// of the tick, so avatar order does not change what they see.
    fn simulate(&mut self, now: Tick, rng: &mut Rng) {
        let mode = self.mode;
        let everyone: Vec<(AvatarState, bool)> = self
            .avatars
            .values()
            .map(|a| (a.state, a.vitals.veiled()))
            .collect();
        let zone = self.zone(now);
        let safe = self.closing.to;
        let mut told = Intel::new();
        let peril = self
            .trial(now)
            .and_then(|(plan, since)| plan.ahead(&self.world, since));
        for a in self.avatars.values_mut() {
            let input = match &mut a.driver {
                Driver::Human(inputs) => inputs.next(),
                Driver::Bot(brain) => {
                    let me = a.state;
                    let seen: Vec<AvatarState> = everyone
                        .iter()
                        .filter(|(o, veiled)| !rules::unseen(&self.world, mode, &me, o, *veiled))
                        .map(|(o, _)| *o)
                        .collect();
                    let senses = Senses {
                        me,
                        now,
                        phase: self.clock.phase(),
                        avatars: &seen,
                        world: &self.world,
                        nav: &self.nav,
                        zone,
                        safe,
                        peril,
                        vitals: Some(a.vitals),
                        food: self.food,
                        racks: self.racks,
                        tuning: self.tuning,
                        arms: a.arms,
                        mode,
                        intel: &self.intel,
                    };
                    let input = brain.think(&senses, rng).clamped();
                    brain.tell(&senses, &mut told);
                    input
                }
            };
            a.pressed = input.shoot && !a.drew;
            a.drew = input.shoot;
            let s = &mut a.state;
            let vitals = Some(a.vitals);
            let was = s.body;
            s.body = match mobility(
                mode,
                self.clock.phase(),
                s.role,
                s.status,
                costume(self.world.kind, mode, s.role, s.id),
                vitals,
                self.tuning,
            ) {
                Some(speed) => physics::step(s.body, &input, speed, &self.world),
                None => physics::fall(s.body, &self.world),
            };
            a.rested = s.body.pos == was.pos && s.body.vy == 0.0;
        }
        self.intel.extend(told);
        self.intel.retain(|_, (_, at)| at.plus(INTEL_TICKS) > now);
    }
}

/// Where a player starts a round, and with whom.
#[derive(Copy, Clone, Debug)]
struct Place {
    id: PlayerId,
    role: Role,
    pos: Vec2,
    district: Option<District>,
}

/// Each player's role and spawn for a round of `mode`. The classic modes
/// pick one seeker, at the spawn set apart for it. A war splits the room
/// into two sides at opposite ends of the world's long axis. A
/// free-for-all makes everyone a hider. A hunger games shuffles them into
/// districts of two, side by side on starts shared out evenly round the
/// world's starts, the odd one out alone. Two players are not paired: one
/// district is no pact. A player beyond the world's spawns starts beside
/// one.
fn seat(mode: Mode, ids: &[PlayerId], world: &World, rng: &mut Rng) -> Vec<Place> {
    let place = |(id, role, pos)| Place {
        id,
        role,
        pos,
        district: None,
    };
    let spot = |i: usize| -> Vec2 {
        let n = world.spawns.len().max(1);
        let base = world
            .spawns
            .get(i % n)
            .copied()
            .unwrap_or(world.bounds.center());
        let ring = (i / n) as f32;
        base + Vec2::new(ring * 0.8, 0.0)
    };
    match mode {
        Mode::Arena | Mode::Royale => ids
            .iter()
            .enumerate()
            .map(|(i, &id)| place((id, Role::Hider, spot(i))))
            .collect(),
        Mode::Hunger => {
            let mut order = ids.to_vec();
            for i in (1..order.len()).rev() {
                order.swap(i, rng.below(i + 1));
            }
            let n = order.len();
            let starts = world.starts();
            let slot = |i: usize| {
                if n <= starts.len() {
                    i * starts.len() / n
                } else {
                    i
                }
            };
            order
                .into_iter()
                .enumerate()
                .map(|(i, id)| {
                    let partnered = n > 2 && (i | 1) < n;
                    let district = u8::try_from(i / 2).ok().filter(|_| partnered);
                    Place {
                        id,
                        role: Role::Hider,
                        pos: starts.get(slot(i)).copied().unwrap_or_else(|| spot(i)),
                        district: district.map(District),
                    }
                })
                .collect()
        }
        Mode::Warfront => {
            let mut order = ids.to_vec();
            for i in (1..order.len()).rev() {
                order.swap(i, rng.below(i + 1));
            }
            let size = world.bounds.max - world.bounds.min;
            let along = |p: &Vec2| if size.x >= size.y { p.x } else { p.y };
            let mut spawns = world.spawns.clone();
            spawns.sort_by(|a, b| along(a).total_cmp(&along(b)));
            let half = order.len().div_ceil(2);
            let ends = spawns.len();
            order
                .into_iter()
                .enumerate()
                .map(|(i, id)| {
                    // Seekers fill from one end, hiders from the other.
                    let (role, slot) = if i < half {
                        (Role::Seeker, i)
                    } else {
                        (Role::Hider, ends.saturating_sub(1 + i - half))
                    };
                    let pos = spawns.get(slot).copied().unwrap_or_else(|| spot(i));
                    place((id, role, pos))
                })
                .collect()
        }
        Mode::Classic | Mode::Freeze | Mode::Zombie => {
            // One seeker drawn first; a big world draws more from the rest.
            let mut rest: Vec<PlayerId> = ids.to_vec();
            let mut hunt = vec![rest.remove(rng.below(rest.len()))];
            while hunt.len() < rules::seekers(world.kind, ids.len()) && rest.len() > 1 {
                hunt.push(rest.remove(rng.below(rest.len())));
            }
            let seekers = hunt.len();
            hunt.into_iter()
                .chain(rest)
                .enumerate()
                .map(|(i, id)| {
                    let role = if i < seekers {
                        Role::Seeker
                    } else {
                        Role::Hider
                    };
                    place((id, role, spot(i)))
                })
                .collect()
        }
    }
}

/// A mask with the first `n` of `MAX_FOOD` bits set.
fn all_ripe(n: usize) -> u64 {
    match n {
        0 => 0,
        n if n >= MAX_FOOD => u64::MAX,
        n => (1u64 << n) - 1,
    }
}

fn valid(c: &LobbyConfig) -> bool {
    (MIN_PLAYERS..=rules::max_players(c.map())).contains(&c.players)
        && c.hide_secs >= 1
        && c.seek_secs >= 1
        && valid_balance(c.balance)
}

fn clean_name(raw: &str, id: PlayerId) -> String {
    let name: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    if name.is_empty() {
        format!("Player {}", id.0)
    } else {
        name
    }
}

#[cfg(test)]
mod tests;
