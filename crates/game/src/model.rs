//! The shared vocabulary of a room: ids, roles, inputs, phases, the roster.

use serde::{Deserialize, Serialize};

use crate::geom::{Vec2, Vec3, finite};
use crate::weapon::Weapon;

/// A player in one room. Never reused within the room. Bots get one too.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PlayerId(pub u32);

pub use lightrooms::ConnId;

/// One fixed 50 ms step. Every deadline is a `Tick`.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Tick(pub u32);

impl Tick {
    pub fn plus(self, ticks: u32) -> Tick {
        Tick(self.0 + ticks)
    }

    /// Ticks from `self` until `later`, 0 if `later` has passed.
    pub fn until(self, later: Tick) -> u32 {
        later.0.saturating_sub(self.0)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Role {
    Seeker,
    Hider,
}

/// `Caught` and `Died` hiders spectate until the round ends.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Status {
    Active,
    Caught,
    Died(Cause),
    /// Caught in `Mode::Freeze`: stuck where it stands until another hider
    /// reaches it.
    Frozen,
    /// Caught in `Mode::Zombie`: already a seeker, standing still until
    /// `until`.
    Turning {
        until: Tick,
    },
    /// Struck by a hider's shot: still in the round, but unable to move,
    /// shoot, catch, eat, or thaw until `until`.
    Down {
        until: Tick,
    },
}

impl Status {
    /// Caught or dead for good: the player watches the rest of the round.
    pub fn is_out(self) -> bool {
        matches!(self, Status::Caught | Status::Died(_))
    }

    /// Still playing the round as its role: active, or down for a while.
    /// A hider in play keeps the round going and can still be caught.
    pub fn in_play(self) -> bool {
        matches!(self, Status::Active | Status::Down { .. })
    }

    /// Sitting on the ground in `mode`: caught by hand, and out of the
    /// round or waiting to seek.
    pub fn seated(self, mode: Mode) -> bool {
        match self {
            Status::Caught => !mode.combat(),
            Status::Turning { .. } => true,
            Status::Active | Status::Frozen | Status::Died(_) | Status::Down { .. } => false,
        }
    }

    /// Lying on the ground in `mode`: down for a while, or dead. A combat
    /// mode's catch is a kill; elsewhere the caught are `seated`.
    pub fn fallen(self, mode: Mode) -> bool {
        match self {
            Status::Down { .. } | Status::Died(_) => true,
            Status::Caught => mode.combat(),
            Status::Active | Status::Frozen | Status::Turning { .. } => false,
        }
    }
}

/// What a catch does to a hider.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    /// The hider is out.
    #[default]
    Classic,
    /// The hider freezes until a teammate thaws it.
    Freeze,
    /// The hider turns into a seeker.
    Zombie,
    /// Everyone against everyone, starting empty-handed. A hit knocks a
    /// player out to come back elsewhere; most hits when time runs out
    /// wins.
    Arena,
    /// Everyone against everyone, one life each, in a zone that closes on
    /// a spot off the middle. The last one standing wins.
    Royale,
    /// Two sides at war: seekers against hiders, both armed, one life each.
    /// The side still standing wins, or the larger one when time runs out.
    Warfront,
    /// A royale that starts on pedestals round a pile of weapons and food,
    /// where hunger kills, the arena turns hazards on its players, and
    /// pairs of allies share a district until only one district is left.
    Hunger,
}

/// How a mode draws the line between allies and rivals.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Sides {
    /// Seekers against hiders.
    Roles,
    /// Everyone against everyone.
    Solo,
    /// Everyone against everyone outside its own district.
    Districts,
}

impl Mode {
    pub const ALL: [Mode; 7] = [
        Mode::Classic,
        Mode::Freeze,
        Mode::Zombie,
        Mode::Arena,
        Mode::Royale,
        Mode::Warfront,
        Mode::Hunger,
    ];

    /// Everyone fights with what they find: no catching by hand, no blind
    /// seeker, and the zone and thirst spare no one.
    pub fn combat(self) -> bool {
        matches!(
            self,
            Mode::Arena | Mode::Royale | Mode::Warfront | Mode::Hunger
        )
    }

    pub fn sides(self) -> Sides {
        match self {
            Mode::Classic | Mode::Freeze | Mode::Zombie | Mode::Warfront => Sides::Roles,
            Mode::Arena | Mode::Royale => Sides::Solo,
            Mode::Hunger => Sides::Districts,
        }
    }

    /// One player wins, not a side.
    pub fn free_for_all(self) -> bool {
        self.sides() != Sides::Roles
    }

    /// The scene built for this mode, which a round with no scene chosen
    /// plays on.
    pub fn home_scene(self) -> Option<SceneKind> {
        match self {
            Mode::Arena => Some(SceneKind::Arena),
            Mode::Royale => Some(SceneKind::Royale),
            Mode::Warfront => Some(SceneKind::Warfront),
            Mode::Hunger => Some(SceneKind::Cornucopia),
            Mode::Classic | Mode::Freeze | Mode::Zombie => None,
        }
    }
}

/// What killed a hider who was not caught.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cause {
    Thirst,
    /// Stayed in the danger zone too long.
    Zone,
    /// Ran out of food where hunger kills.
    Hunger,
    /// Stepped off its pedestal before the countdown ended.
    Pedestal,
    Fire,
    Fog,
    Flood,
}

/// A pair of allies in `Mode::Hunger`, numbered from 0.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct District(pub u8);

/// A side of the world, as its hazards come from one.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Edge {
    South,
    North,
    West,
    East,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::South, Edge::North, Edge::West, Edge::East];
}

/// Something the arena tells everyone in `Mode::Hunger`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Notice {
    /// A wall of fire has started in from `from`.
    Fire { from: Edge },
    /// A bank of poison fog has started to spread.
    Fog,
    /// Every water has started to rise.
    Flood,
    /// Every player left shares one district, so its pact is over.
    PactOver,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Control {
    Human,
    Bot,
}

/// Where an avatar stands and which way it faces. `yaw` is radians about +Y,
/// see `geom::facing`. `pos` is on the ground plane and `y` is the height of
/// the feet above it; `vy` is vertical speed, 0 while standing. `leap` is
/// set from a jump begun without steering until it lands: unsteered, it
/// carries ahead.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub pos: Vec2,
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
    #[serde(deserialize_with = "finite")]
    pub y: f32,
    #[serde(deserialize_with = "finite")]
    pub vy: f32,
    pub leap: bool,
    /// Drifting down into the round: it sinks at `physics::GLIDE_SPEED`
    /// until it lands.
    pub glide: bool,
}

/// One client tick of intent. The client sends exactly one per 50 ms.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Input {
    /// The client's own counter, echoed back as `ack`. Strictly increasing.
    pub tick: Tick,
    /// `x` is forward, `y` is strafe-right. Length at most 1 after `clamped`.
    pub mv: Vec2,
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
    /// Jump if standing, ahead when `mv` steers nowhere else. Holding it hops again on landing.
    pub jump: bool,
    /// Shoot held. A single-shot weapon fires once each time this goes from
    /// up to down, however long it is held; an automatic one keeps firing
    /// while it stays down.
    pub shoot: bool,
}

impl Input {
    /// Scales `mv` down to unit length by the vector, not per axis, so a
    /// diagonal is no faster than straight ahead.
    pub fn clamped(self) -> Input {
        let len = self.mv.length();
        let mv = if len > 1.0 {
            self.mv * (1.0 / len)
        } else {
            self.mv
        };
        Input { mv, ..self }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Lobby,
    /// The seeker is frozen and blind until `until`.
    Hiding {
        until: Tick,
    },
    Seeking {
        until: Tick,
    },
    Results {
        until: Tick,
        winner: Role,
        /// In a free-for-all, the one player who won, if anyone did.
        champion: Option<PlayerId>,
    },
}

/// What a player looks like, and so which weapons it can hold. Drawn from
/// the scene, the mode, its side, and its id by `rules::costume`; never
/// sent.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Costume {
    /// Plain clothes: holds any weapon.
    Person,
    /// Cap, vest, and boots: a rifle or a bow.
    Hunter,
    /// A forest animal: no hands, no weapon.
    Beast(Beast),
    /// A river warrior: a bow or daggers.
    Warrior,
    /// Bites, and holds nothing.
    Crocodile,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Beast {
    Deer,
    Stag,
    Fox,
    Wolf,
}

impl Beast {
    pub const ALL: [Beast; 4] = [Beast::Deer, Beast::Stag, Beast::Fox, Beast::Wolf];
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SceneKind {
    Park,
    City,
    Kitchen,
    /// Big tops, a great wheel, and climbing walls.
    Carnival,
    /// Dense woods under mountains.
    Forest,
    /// A wide jungle river: banks, stilt huts, a ruined temple. Twice as
    /// long as it is wide.
    River,
    /// A walled deathmatch arena: walkways over alcoves, bastions, and an
    /// atrium round a spire.
    Arena,
    /// An island ringed by sea: villages, farms, woods, and a lookout.
    /// Big, like the river.
    Royale,
    /// A battlefield between two fortified camps, one at each end, where
    /// a war's sides start.
    Warfront,
    /// A wild arena round a golden horn: a ring of pedestals on a bare
    /// plaza, then woods, a lake, a stream, and open rocky ground. Big,
    /// like the island.
    Cornucopia,
    /// A living room on Christmas Eve, seen from toy height like the
    /// kitchen: a great tree ringed by presents, a hearth, and a sofa.
    LivingRoom,
    /// Sydney round Circular Quay as a model an eighth the size: the real
    /// streets, the Opera House, and the Harbour Bridge. Big, like the
    /// island.
    Sydney,
}

impl SceneKind {
    pub const ALL: [SceneKind; 12] = [
        SceneKind::Park,
        SceneKind::City,
        SceneKind::Kitchen,
        SceneKind::Carnival,
        SceneKind::Forest,
        SceneKind::River,
        SceneKind::Arena,
        SceneKind::Royale,
        SceneKind::Warfront,
        SceneKind::Cornucopia,
        SceneKind::LivingRoom,
        SceneKind::Sydney,
    ];

    /// A big world: more spawns, more bots, and more seekers. All but the
    /// warfront, the smallest.
    pub fn big(self) -> bool {
        !matches!(self, SceneKind::Warfront)
    }
}

/// How clever the room's bots play. Medium is the original brain; each
/// level up remembers more, anticipates more, and hides better.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Difficulty {
    Easy,
    #[default]
    Medium,
    Hard,
    Extreme,
}

impl Difficulty {
    pub const ALL: [Difficulty; 4] = [
        Difficulty::Easy,
        Difficulty::Medium,
        Difficulty::Hard,
        Difficulty::Extreme,
    ];
}

/// What the host sets in the lobby. `seed`, `hide_secs`, and `seek_secs` are
/// also test knobs.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LobbyConfig {
    /// The round's size, host included. Every connected human plays, up to
    /// this many, and bots take the seats left over.
    pub players: u8,
    /// `None` plays the mode's home scene, if it has one, else a random
    /// scene each round.
    pub scene: Option<SceneKind>,
    /// Overrides the room's seed at `Start`, so the rounds that follow are
    /// reproducible.
    pub seed: Option<u64>,
    pub hide_secs: u8,
    pub seek_secs: u16,
    pub mode: Mode,
    /// Who the round's numbers favour, -100 (hiders) to 100 (seekers) in
    /// steps of 5. `rules::Tuning::new` turns it into speeds and reach.
    pub balance: i8,
    /// How clever every bot in the room plays.
    pub bot_skill: Difficulty,
}

impl LobbyConfig {
    /// The scene rounds are on: the one chosen, else the mode's home
    /// scene. `None` draws one at random each round.
    pub fn map(&self) -> Option<SceneKind> {
        self.scene.or(self.mode.home_scene())
    }
}

impl Default for LobbyConfig {
    fn default() -> LobbyConfig {
        LobbyConfig {
            players: 4,
            scene: None,
            seed: None,
            hide_secs: 15,
            seek_secs: 180,
            mode: Mode::Classic,
            balance: 0,
            bot_skill: Difficulty::Medium,
        }
    }
}

/// Whether a member plays this round (or would, if the lobby started now).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seat {
    Playing,
    Spectating,
}

/// `Away` is a human inside the reconnect grace period.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    Online,
    Away,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: PlayerId,
    pub name: String,
    pub control: Control,
    pub seat: Seat,
    pub link: Link,
}

/// What an active player is busy with where it stands.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Busy {
    /// In water, with room for more.
    Drinking,
    /// Eating `World::food[spot]`.
    Eating { spot: u8 },
}

/// One avatar in a snapshot.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AvatarState {
    pub id: PlayerId,
    pub body: Body,
    pub role: Role,
    pub status: Status,
    /// The weapon in hand, with a shot left. Everyone sees it.
    pub armed: Option<Weapon>,
    /// Its district while a pact holds, in `Mode::Hunger`.
    pub district: Option<District>,
    pub busy: Option<Busy>,
}

/// A shot in a snapshot: in flight, or where it landed this tick.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Projectile {
    /// Unique within the round, in firing order.
    pub id: u32,
    pub by: PlayerId,
    pub weapon: Weapon,
    /// Where it was fired: the shooter's eye.
    pub from: Vec3,
    /// Where its tip is now.
    pub at: Vec3,
    /// It flies level along this yaw.
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
    /// It struck someone, a wall, or the end of its range this tick, and
    /// is gone from the next snapshot.
    pub landed: bool,
}

/// Why the room ignored a `Configure` or `Start`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    NotHost,
    NotInLobby,
    /// Outside the limits in `rules`.
    BadConfig,
    /// `SitOut` needs a round that has you in it.
    NotInRound,
}
