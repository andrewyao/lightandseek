//! The game's numbers, and who may move and catch.

use serde::{Deserialize, Serialize};

use crate::geom::{Vec2, Vec3, facing, finite};
use crate::hazard::Hazard;
use crate::model::{
    AvatarState, Beast, Body, Cause, Costume, District, Mode, Phase, PlayerId, Role, SceneKind,
    Sides, Status, Tick,
};
use crate::physics::{JUMP_APEX, Stride};
use crate::rng::Rng;
use crate::weapon::Weapon;
use crate::world::{Dish, Flask, Food, Potion, World};

pub const TICK_HZ: u32 = 20;
/// Seconds per tick. Every step in the game is exactly this long.
pub const DT: f32 = 1.0 / TICK_HZ as f32;

/// Speeds at even balance. Rules read `Tuning`.
pub const HIDER_SPEED: f32 = 4.0;
pub const SEEKER_SPEED: f32 = HIDER_SPEED * 1.1;

/// Horizontal centre-to-centre distance, strictly less than, at even
/// balance. Rules read `Tuning::catch_dist`.
pub const CATCH_DIST: f32 = 2.0;
/// The hider must be within this many radians of the seeker's yaw.
pub const CATCH_HALF_ANGLE: f32 = std::f32::consts::PI / 6.0;
/// Vertical distance between feet, strictly less than, for a catch.
pub const CATCH_HEIGHT: f32 = 1.0;
/// Sight lines run at chest height above the feet. Solids lower than this
/// do not block someone standing on the ground.
pub const EYE_Y: f32 = 0.6;

/// A disconnected human keeps their avatar this long.
pub const GRACE_TICKS: u32 = 10 * TICK_HZ;
pub const RESULTS_TICKS: u32 = 10 * TICK_HZ;

/// The fewest players a round seats, bots included.
pub const MIN_PLAYERS: u8 = 2;
pub const MAX_BOTS: u8 = 8;
pub const MAX_BIG_BOTS: u8 = 32;
pub const MAX_NAME: usize = 24;

/// The lobby's balance runs from -`MAX_BALANCE` (favour the hiders) to
/// `MAX_BALANCE` (favour the seekers) in steps of `BALANCE_STEP`.
pub const MAX_BALANCE: i8 = 100;
pub const BALANCE_STEP: i8 = 5;

/// What full balance does to each seeker number, as a share of it: at
/// balance `b` the number is multiplied by `1 + swing * b / MAX_BALANCE`.
/// Hider numbers do not move. Retune the game here.
pub const SEEKER_SPEED_SWING: f32 = 0.15;
pub const CATCH_DIST_SWING: f32 = 0.25;

/// The speeds and catch reach of one round, from the lobby's balance. The
/// room, the bots, and prediction all read these, never the constants.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Tuning {
    pub seeker_speed: f32,
    pub hider_speed: f32,
    /// Horizontal centre-to-centre distance a seeker catches at, strictly
    /// less than.
    pub catch_dist: f32,
}

impl Tuning {
    pub fn new(balance: i8) -> Tuning {
        let b = f32::from(balance.clamp(-MAX_BALANCE, MAX_BALANCE)) / f32::from(MAX_BALANCE);
        let swung = |base: f32, swing: f32| base * (1.0 + swing * b);
        Tuning {
            seeker_speed: swung(SEEKER_SPEED, SEEKER_SPEED_SWING),
            hider_speed: HIDER_SPEED,
            catch_dist: swung(CATCH_DIST, CATCH_DIST_SWING),
        }
    }

    pub fn speed(self, role: Role) -> f32 {
        match role {
            Role::Seeker => self.seeker_speed,
            Role::Hider => self.hider_speed,
        }
    }
}

impl Default for Tuning {
    fn default() -> Tuning {
        Tuning::new(0)
    }
}

/// Whether the lobby may set `balance`.
pub fn valid_balance(balance: i8) -> bool {
    (-MAX_BALANCE..=MAX_BALANCE).contains(&balance) && balance % BALANCE_STEP == 0
}

pub fn secs(s: u32) -> u32 {
    s * TICK_HZ
}

/// How an avatar may move in `phase` under `tuning`, or `None` while it is
/// held still. Its `vitals` slow it when its food is low and carry its
/// potion.
pub fn mobility(
    mode: Mode,
    phase: Phase,
    role: Role,
    status: Status,
    costume: Costume,
    vitals: Option<Vitals>,
    tuning: Tuning,
) -> Option<Stride> {
    if status != Status::Active {
        return None;
    }
    // In a combat mode both sides scatter while the seeker would hide,
    // and both run at a hider's pace.
    let (role, moving) = if mode.combat() {
        (
            Role::Hider,
            matches!(phase, Phase::Hiding { .. } | Phase::Seeking { .. }),
        )
    } else {
        let moving = matches!(
            (phase, role),
            (Phase::Hiding { .. }, Role::Hider) | (Phase::Seeking { .. }, _)
        );
        (role, moving)
    };
    if !moving {
        return None;
    }
    let pace = vitals.map_or(1.0, |v| pace(v.food));
    let potion = vitals.and_then(|v| v.effect).map(|e| e.potion);
    // A crocodile lumbers on land and races through water. No one else
    // sets foot in it.
    let (land, swim) = match costume {
        Costume::Crocodile => (CROC_LAND, Some(CROC_SWIM)),
        _ => (1.0, None),
    };
    Some(Stride {
        swim,
        // A leap off a pedestal would be the end of it.
        leaps: !mode.held(phase),
        speed: tuning.speed(role)
            * land
            * pace
            * if potion == Some(Potion::Swift) {
                SWIFT_PACE
            } else {
                1.0
            },
        jump: JUMP_APEX
            * if potion == Some(Potion::Leap) {
                LEAP_HEIGHT
            } else {
                1.0
            },
    })
}

/// A crocodile's speed share on land, and in water.
pub const CROC_LAND: f32 = 0.85;
pub const CROC_SWIM: f32 = 1.5;
/// A crocodile lying in water is hidden from rivals farther than this.
pub const LURK_SEEN: f32 = 4.0;

/// Swift multiplies speed by this, and Leap a jump's height by this.
pub const SWIFT_PACE: f32 = 1.6;
pub const LEAP_HEIGHT: f32 = 3.5;
/// Flask spots per world.
pub const MAX_FLASKS: usize = 3;
/// The mean time an emptied flask spot takes to fill again.
pub const FLASK_REFILL_SECS: u32 = 45;

impl Potion {
    /// Seconds a draught lasts.
    pub fn secs(self) -> u32 {
        match self {
            Potion::Swift => 6,
            Potion::Veil => 5,
            Potion::Leap => 8,
        }
    }
}

/// A potion working on a player, and the ticks it has left.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    pub potion: Potion,
    pub left: u16,
}

/// Whether feet at `body` stand on the thing lying at `at`: food, a flask,
/// or a rack.
pub fn reaches(body: Body, at: Vec3) -> bool {
    Vec2::new(at.x, at.z).distance(body.pos) < FOOD_REACH && (body.y - at.y).abs() < FOOD_HEIGHT
}

/// Whether feet at `body` pick up the flask at `flask`.
pub fn picks_up(body: Body, flask: &Flask) -> bool {
    reaches(body, flask.at)
}

/// Weapon racks per world, one of each `Weapon` and a second of daggers.
/// Which are stocked is a `u8` bitmask on the wire.
pub const MAX_RACKS: usize = 6;
/// A shot strikes a body at any height from its feet to this far above
/// them, so one flying at chest height passes over a jumper's head.
pub const BODY_TOP: f32 = 1.0;
/// The mean time an emptied rack takes to restock.
pub const RACK_REFILL_SECS: u32 = 60;
/// And in a combat mode, where everyone needs one.
pub const COMBAT_RACK_REFILL_SECS: u32 = 10;
/// Hits that put a player out in a combat mode, or knock it out in an
/// arena.
pub const COMBAT_HITS: u8 = 3;
/// How long a player knocked out in `Mode::Arena` waits to come back.
pub const RESPAWN_SECS: u32 = 3;
/// A royale's zone closes to this share of the world's half widths.
pub const ROYALE_FINAL_HALF: f32 = 0.25;
/// How long a hider's shot keeps whoever it strikes down.
pub const DOWN_SECS: u32 = 10;
/// And in `Mode::Hunger`, where the pile is worth a fight.
pub const HUNGER_RACK_REFILL_SECS: u32 = 45;
/// The mean time an eaten food spot takes to regrow in `Mode::Hunger`.
pub const HUNGER_REGROW_SECS: u32 = 75;
/// A hunger games zone closes to this share of the world's half widths,
/// about its middle.
pub const HUNGER_FINAL_HALF: f32 = 0.25;
/// A player held on a pedestal may stand this far from its middle.
pub const PEDESTAL_RADIUS: f32 = 0.9;

/// What a round of a mode is played under, beyond who fights whom.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Terms {
    /// The mean seconds an emptied rack takes to restock.
    pub rack_secs: u32,
    /// The mean seconds an eaten food spot takes to regrow.
    pub regrow_secs: u32,
    /// An empty food meter kills, as an empty water meter does.
    pub starves: bool,
    /// Players are held on their spawns through the hide: stepping off
    /// one is fatal.
    pub pedestals: bool,
    /// The arena turns hazards on its players through the seek.
    pub trials: bool,
}

impl Mode {
    /// Whether players are held on their pedestals in `phase`: the hide of
    /// a mode whose terms hold them.
    pub fn held(self, phase: Phase) -> bool {
        self.terms().pedestals && matches!(phase, Phase::Hiding { .. })
    }

    pub fn terms(self) -> Terms {
        let plain = Terms {
            rack_secs: RACK_REFILL_SECS,
            regrow_secs: FOOD_REGROW_SECS,
            starves: false,
            pedestals: false,
            trials: false,
        };
        match self {
            Mode::Classic | Mode::Freeze | Mode::Zombie => plain,
            Mode::Arena | Mode::Royale | Mode::Warfront => Terms {
                rack_secs: COMBAT_RACK_REFILL_SECS,
                ..plain
            },
            Mode::Hunger => Terms {
                rack_secs: HUNGER_RACK_REFILL_SECS,
                regrow_secs: HUNGER_REGROW_SECS,
                starves: true,
                pedestals: true,
                trials: true,
            },
        }
    }
}

/// Whether feet at `body` stand on one of `world`'s pedestals.
pub fn on_pedestal(world: &World, body: Body) -> bool {
    world
        .starts()
        .iter()
        .any(|p| p.distance(body.pos) <= PEDESTAL_RADIUS)
}

/// Seconds a full meter lasts.
pub const WATER_SECS: u32 = 75;
pub const FOOD_SECS: u32 = 100;
/// Seconds kneeling by water takes to fill an empty water meter.
pub const DRINK_SECS: u32 = 2;
/// Feet at rest this close to water drink from it.
pub const DRINK_REACH: f32 = 1.0;
/// How high above the ground a player starts a round, to drift down.
pub const DROP_HEIGHT: f32 = 12.0;
/// Below this food level a player slows to `HUNGRY_PACE`, and at 0 to
/// `STARVING_PACE`. Tiers rather than a slope, so prediction only drifts
/// from the server on the tick a hider crosses one.
pub const HUNGRY: f32 = 0.3;
pub const HUNGRY_PACE: f32 = 0.75;
pub const STARVING_PACE: f32 = 0.5;
/// A hider this long outside the zone, without a break, dies.
pub const DANGER_SECS: u32 = 10;
/// The mean time an eaten food spot takes to regrow.
pub const FOOD_REGROW_SECS: u32 = 40;
/// Food spots are a `u64` bitmask on the wire.
pub const MAX_FOOD: usize = 64;
/// A food item is eaten by feet this close across.
pub const FOOD_REACH: f32 = 0.7;
/// And this close up or down.
pub const FOOD_HEIGHT: f32 = 0.5;
/// The zone's half width ends at this share of the start, so its final
/// volume is 0.8² = 64% of the whole play space. Its ceiling stays put: no
/// jump ever reaches it.
pub const ZONE_FINAL_HALF: f32 = 0.8;
/// On the 120 m square maps the zone closes further, to 0.5² = 25% of the
/// play space, so a seeker or two can still find hiders there in a round.
pub const ZONE_FINAL_HALF_SQUARE: f32 = 0.5;
/// Sydney's ends just past the tip of the Opera House, so the way round it
/// stays safe.
pub const ZONE_FINAL_HALF_SYDNEY: f32 = 0.9;

/// The share of its starting half width the usual zone ends at on `kind`.
pub fn zone_final_half(kind: SceneKind) -> f32 {
    match kind {
        SceneKind::Park
        | SceneKind::City
        | SceneKind::Kitchen
        | SceneKind::Carnival
        | SceneKind::Forest
        | SceneKind::Arena
        | SceneKind::LivingRoom => ZONE_FINAL_HALF_SQUARE,
        SceneKind::River | SceneKind::Royale | SceneKind::Warfront | SceneKind::Cornucopia => {
            ZONE_FINAL_HALF
        }
        SceneKind::Sydney => ZONE_FINAL_HALF_SYDNEY,
    }
}

impl Dish {
    /// The share of the food meter one serving fills, and the seconds of
    /// holding Eat it takes. Bigger meals keep a hider out in the open longer.
    fn meal(self) -> (f32, f32) {
        match self {
            Dish::Crumb => (0.15, 0.5),
            Dish::Berries => (0.25, 1.0),
            Dish::Grape => (0.3, 1.2),
            Dish::Mushroom => (0.35, 1.5),
            Dish::Pretzel => (0.4, 2.0),
            Dish::Apple => (0.5, 2.5),
            Dish::Cheese => (0.5, 2.5),
            Dish::Donut => (0.55, 3.0),
            Dish::Sandwich => (0.75, 4.0),
            Dish::Cookie => (0.8, 4.0),
            Dish::Nuts => (0.3, 1.2),
            Dish::Banana => (0.35, 1.5),
            Dish::Mango => (0.45, 2.0),
            Dish::EnergyBar => (0.5, 1.5),
            Dish::Bread => (0.6, 3.0),
            Dish::Ration => (0.7, 3.0),
            Dish::Popcorn => (0.35, 1.5),
            Dish::CandyApple => (0.5, 2.5),
            Dish::CornDog => (0.7, 3.5),
        }
    }

    pub fn fill(self) -> f32 {
        self.meal().0
    }

    /// Whether a stomach at `food` eats it: only with room for at least half
    /// of it, so one walking past full does not waste it.
    pub fn wanted(self, food: f32) -> bool {
        food + self.fill() / 2.0 <= 1.0
    }

    /// Ticks of eating it takes, at least one.
    pub fn eat_ticks(self) -> u32 {
        ((self.meal().1 * TICK_HZ as f32).round() as u32).max(1)
    }
}

/// Whether feet at `body` can eat the food at `food`.
pub fn within_reach(body: Body, food: &Food) -> bool {
    reaches(body, food.at)
}

/// Speed share at `food`.
pub fn pace(food: f32) -> f32 {
    if food >= HUNGRY {
        1.0
    } else if food > 0.0 {
        HUNGRY_PACE
    } else {
        STARVING_PACE
    }
}

/// A player's meters, each from 0 to 1, and how many ticks in a row it has
/// spent outside the zone.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vitals {
    #[serde(deserialize_with = "finite")]
    pub food: f32,
    #[serde(deserialize_with = "finite")]
    pub water: f32,
    pub danger: u16,
    /// How far through the food it is eating, from 0 to 1. 0 when not.
    #[serde(deserialize_with = "finite")]
    pub chew: f32,
    /// The potion at work, if any.
    pub effect: Option<Effect>,
    /// Hits taken in a combat mode; `COMBAT_HITS` of them and it is out.
    pub wounds: u8,
}

impl Vitals {
    pub const FULL: Vitals = Vitals {
        food: 1.0,
        water: 1.0,
        danger: 0,
        chew: 0.0,
        effect: None,
        wounds: 0,
    };

    /// Whether the other side cannot see this player now.
    pub fn veiled(self) -> bool {
        self.effect.is_some_and(|e| e.potion == Potion::Veil)
    }

    /// Seconds left before a threat adding `harm` to the danger each tick
    /// kills.
    pub fn danger_left(self, harm: u16) -> f32 {
        (secs(DANGER_SECS) as f32 - f32::from(self.danger)).max(0.0)
            / (f32::from(harm.max(1)) * TICK_HZ as f32)
    }
}

/// What is killing a player where it stands, and how fast.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Threat {
    pub cause: Cause,
    /// What each tick of it adds to `Vitals::danger`, which kills past
    /// `DANGER_SECS` of ticks. The zone adds one.
    pub harm: u16,
}

/// What threatens feet at `body`: the arena's `hazard` if it covers them,
/// else the danger zone outside `zone`.
pub fn threat(world: &World, zone: Zone, hazard: Option<Hazard>, body: Body) -> Option<Threat> {
    if let Some(h) = hazard.filter(|h| h.covers(world, body)) {
        return Some(Threat {
            cause: h.cause(),
            harm: h.harm(),
        });
    }
    (!zone.contains(body)).then_some(Threat {
        cause: Cause::Zone,
        harm: 1,
    })
}

/// The safe zone: a box on `center`, `half` wide along each axis and up to
/// `ceiling` above the ground. Everything outside is the danger zone.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub center: Vec2,
    pub half: Vec2,
    #[serde(deserialize_with = "finite")]
    pub ceiling: f32,
}

impl Zone {
    /// No danger anywhere, as in the lobby.
    pub const EVERYWHERE: Zone = Zone {
        center: Vec2::ZERO,
        half: Vec2::new(f32::MAX, f32::MAX),
        ceiling: f32::MAX,
    };

    /// Whether feet at `body` are safe.
    pub fn contains(self, body: Body) -> bool {
        self.covers(body.pos, 0.0) && body.y <= self.ceiling
    }

    /// Whether a disc of radius `r` at `p` lies wholly inside, seen from
    /// above.
    pub fn covers(self, p: Vec2, r: f32) -> bool {
        (p.x - self.center.x).abs() + r <= self.half.x
            && (p.y - self.center.y).abs() + r <= self.half.y
    }

    /// Whether it leaves anywhere unsafe.
    pub fn is_whole(self) -> bool {
        self.half.x >= Zone::EVERYWHERE.half.x
    }

    pub fn volume(self) -> f32 {
        4.0 * self.half.x * self.half.y * self.ceiling
    }
}

/// How the safe zone closes over a round: from one box to another.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Closing {
    pub from: Zone,
    pub to: Zone,
}

impl Closing {
    /// The usual close: the whole world down to `zone_final_half` of it,
    /// about its middle.
    pub fn standard(world: &World) -> Closing {
        let whole = (world.bounds.max - world.bounds.min) * 0.5;
        let center = world.bounds.center();
        Closing {
            from: Zone {
                center,
                half: whole,
                ceiling: world.ceiling,
            },
            to: Zone {
                center,
                half: whole * zone_final_half(world.kind),
                ceiling: world.ceiling,
            },
        }
    }

    /// A royale's close: the whole world down to `ROYALE_FINAL_HALF` of it
    /// around a seeded spot, the final box still wholly inside the world.
    pub(crate) fn royale(world: &World, rng: &mut Rng) -> Closing {
        let standard = Closing::standard(world);
        let half = standard.from.half * ROYALE_FINAL_HALF;
        let (lo, hi) = (world.bounds.min + half, world.bounds.max - half);
        let center = Vec2::new(rng.range(lo.x, hi.x), rng.range(lo.y, hi.y));
        Closing {
            to: Zone {
                center,
                half,
                ..standard.to
            },
            ..standard
        }
    }

    /// A hunger games close: the whole world down to `HUNGER_FINAL_HALF` of
    /// it about its middle, where the pile lies.
    pub(crate) fn hunger(world: &World) -> Closing {
        let standard = Closing::standard(world);
        Closing {
            to: Zone {
                half: standard.from.half * HUNGER_FINAL_HALF,
                ..standard.to
            },
            ..standard
        }
    }

    /// The zone `progress` of the way through the close, 0 to 1. It
    /// shrinks slowly at first and faster toward the end.
    pub fn at(self, progress: f32) -> Zone {
        let p = progress.clamp(0.0, 1.0);
        let p = p * p;
        let (a, b) = (self.from, self.to);
        Zone {
            center: a.center + (b.center - a.center) * p,
            half: a.half + (b.half - a.half) * p,
            ceiling: a.ceiling,
        }
    }
}

/// The usual zone `progress` of the way through the seek, 0 to 1.
pub fn zone(world: &World, progress: f32) -> Zone {
    Closing::standard(world).at(progress)
}

/// The share of the seek the zone takes to close; it holds at its final
/// size for the rest.
pub const ZONE_CLOSES_AT: f32 = 0.6;

/// The zone at `now` in `phase` of a seek `seek_ticks` long. Whole outside
/// the seek.
pub fn zone_at(world: &World, phase: Phase, seek_ticks: u32, now: Tick) -> Zone {
    closing_at(Closing::standard(world), phase, seek_ticks, now)
}

/// `closing`'s zone at `now` in `phase` of a seek `seek_ticks` long. Whole
/// outside the seek.
pub fn closing_at(closing: Closing, phase: Phase, seek_ticks: u32, now: Tick) -> Zone {
    match phase {
        Phase::Seeking { until } if seek_ticks > 0 => {
            let left = now.until(until).min(seek_ticks);
            let gone = 1.0 - left as f32 / seek_ticks as f32;
            closing.at(gone / ZONE_CLOSES_AT)
        }
        _ => closing.at(0.0),
    }
}

/// Whether `a` and `b` are rivals in `mode`.
pub fn hostile(mode: Mode, a: &AvatarState, b: &AvatarState) -> bool {
    rivals(mode, a.allegiance(), b.allegiance())
}

/// What decides whose rival a player is: who it is, its side, and its
/// district while it has one.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Allegiance {
    pub id: PlayerId,
    pub role: Role,
    pub district: Option<District>,
}

impl AvatarState {
    pub fn allegiance(&self) -> Allegiance {
        Allegiance {
            id: self.id,
            role: self.role,
            district: self.district,
        }
    }
}

/// What player `id` on `role`'s side wears on `kind` in `mode`. In the
/// forest's hide-and-seek the hiders are animals and the seekers hunters.
/// Everywhere else, and in every combat mode, people in plain clothes.
pub fn costume(kind: SceneKind, mode: Mode, role: Role, id: PlayerId) -> Costume {
    match (kind, role) {
        _ if mode.combat() => Costume::Person,
        (SceneKind::Forest, Role::Hider) => {
            Costume::Beast(Beast::ALL[id.0 as usize % Beast::ALL.len()])
        }
        (SceneKind::Forest, Role::Seeker) => Costume::Hunter,
        (SceneKind::River, Role::Seeker) if id.0.is_multiple_of(2) => Costume::Crocodile,
        (SceneKind::River, Role::Seeker) => Costume::Warrior,
        _ => Costume::Person,
    }
}

/// Whether `viewer` cannot see `other` in `mode` on `world`: a rival
/// veiled by a potion, or a crocodile lying in water out of `LURK_SEEN`.
pub fn unseen(
    world: &World,
    mode: Mode,
    viewer: &AvatarState,
    other: &AvatarState,
    veiled: bool,
) -> bool {
    if !hostile(mode, viewer, other) {
        return false;
    }
    let lurking = costume(world.kind, mode, other.role, other.id) == Costume::Crocodile
        && world.in_water(other.body.pos, other.body.y)
        && viewer.body.pos.distance(other.body.pos) > LURK_SEEN;
    veiled || lurking
}

/// The most bots a lobby may seat on `scene`: a big world takes
/// `MAX_BIG_BOTS`.
pub fn max_bots(scene: Option<SceneKind>) -> u8 {
    if scene.is_some_and(SceneKind::big) {
        MAX_BIG_BOTS
    } else {
        MAX_BOTS
    }
}

/// The most players a lobby may seat on `scene`: one human and the most
/// bots it takes.
pub fn max_players(scene: Option<SceneKind>) -> u8 {
    max_bots(scene) + 1
}

/// How many seekers a classic round of `players` on `kind` starts with:
/// one, or on a big world one for every `PLAYERS_PER_SEEKER`.
pub fn seekers(kind: SceneKind, players: usize) -> usize {
    if kind.big() {
        (players / PLAYERS_PER_SEEKER).max(1)
    } else {
        1
    }
}

pub const PLAYERS_PER_SEEKER: usize = 6;

/// Whether one dressed as `costume` can hold `weapon`.
pub fn wields(costume: Costume, weapon: Weapon) -> bool {
    match costume {
        Costume::Person => true,
        Costume::Hunter => matches!(weapon, Weapon::Rifle | Weapon::Bow),
        Costume::Warrior => matches!(weapon, Weapon::Bow | Weapon::Daggers),
        Costume::Beast(_) | Costume::Crocodile => false,
    }
}

/// The allies a player stands with.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Role(Role),
    District(District),
}

/// The side `a` is on in `mode`. `None` where it has no ally: where
/// there are no sides, or it has no district.
pub fn side(mode: Mode, a: Allegiance) -> Option<Side> {
    match mode.sides() {
        Sides::Roles => Some(Side::Role(a.role)),
        Sides::Solo => None,
        Sides::Districts => a.district.map(Side::District),
    }
}

/// Whether `a` and `b` are rivals in `mode`: anyone not on one's own side.
pub fn rivals(mode: Mode, a: Allegiance, b: Allegiance) -> bool {
    let mine = side(mode, a);
    a.id != b.id && (mine.is_none() || mine != side(mode, b))
}

/// Where `body` sees from: chest height above its feet.
pub fn eye(body: Body) -> Vec3 {
    Vec3::new(body.pos.x, body.y + EYE_Y, body.pos.y)
}

/// Nothing solid between the two avatars' eyes.
pub fn in_sight(a: Body, b: Body, world: &World) -> bool {
    world.ray_hit(eye(a), eye(b)).is_none()
}

/// How close a hider must come to a frozen one to thaw it.
pub const THAW_DIST: f32 = 1.2;
/// How long a hider must stay beside the same frozen one to thaw it.
pub const RESCUE_SECS: u32 = 2;
/// How long a caught hider stands still in `Mode::Zombie` before it seeks.
pub const TURN_SECS: u32 = 3;

/// Whether `rescuer` stands close enough, across and up, to thaw `frozen`.
pub fn can_thaw(rescuer: Body, frozen: Body) -> bool {
    rescuer.pos.distance(frozen.pos) < THAW_DIST && (rescuer.y - frozen.y).abs() < CATCH_HEIGHT
}

/// Within `tuning`'s reach across, close enough up, facing the hider, and
/// in sight.
pub fn can_catch(seeker: Body, hider: Body, world: &World, tuning: Tuning) -> bool {
    within_cone(seeker, hider, tuning.catch_dist, CATCH_HALF_ANGLE, world)
}

/// How one tick of a shot's flight ends.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Flight {
    /// Where its tip is after the tick: where it landed, if it did.
    pub to: Vec3,
    pub end: Option<Landing>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Landing {
    Hit(PlayerId),
    Blocked,
    /// Its range ran out.
    Spent,
}

/// Where a shot is at the start of a tick: its tip, the yaw it flies level
/// along, the metres it has flown, and the metres of range it has left.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Aim {
    pub at: Vec3,
    pub yaw: f32,
    pub flown: f32,
    pub left: f32,
}

/// One tick of a `weapon`'s shot from `aim`: the first of `bodies` ahead of
/// its tip that it passes within its cone's radius of at a height it
/// covers, or a solid, whichever comes first along the way; else on, until
/// its range runs out. The radius is the cone's at the far end of this
/// tick's step, so it widens the farther the shot flies. Ties go to the
/// earlier body.
pub fn fly(
    weapon: Weapon,
    aim: Aim,
    world: &World,
    bodies: impl IntoIterator<Item = (PlayerId, Body)>,
) -> Flight {
    let spec = weapon.spec();
    let Aim {
        at,
        yaw,
        flown,
        left,
    } = aim;
    let dir = facing(yaw);
    let step = spec.step().min(left.max(0.0));
    let radius = spec.radius_at(flown + step);
    let start = Vec2::new(at.x, at.z);
    let point = |d: f32| {
        let p = start + dir * d;
        Vec3::new(p.x, at.y, p.y)
    };
    let mut first: Option<(f32, Landing)> = world
        .ray_hit(at, point(step))
        .map(|d| (d, Landing::Blocked));
    for (id, body) in bodies {
        if !(body.y..=body.y + BODY_TOP).contains(&at.y) {
            continue;
        }
        let rel = body.pos - start;
        let along = rel.dot(dir);
        // A cone opens forward: nothing behind its tip is in it.
        if along < 0.0 {
            continue;
        }
        let across = (rel.dot(rel) - along * along).max(0.0);
        let reach = radius * radius - across;
        if reach <= 0.0 {
            continue;
        }
        let enter = (along - reach.sqrt()).max(0.0);
        if enter > step {
            continue;
        }
        if first.is_none_or(|(d, _)| enter < d) {
            first = Some((enter, Landing::Hit(id)));
        }
    }
    match first {
        Some((d, end)) => Flight {
            to: point(d),
            end: Some(end),
        },
        None => Flight {
            to: point(step),
            end: (step >= left).then_some(Landing::Spent),
        },
    }
}

/// Whether a `weapon`'s shot from `shooter`'s eye along its yaw would
/// strike `target` if it stood still: no solid in the way, within range.
pub fn shot_hits(
    shooter: Body,
    weapon: Weapon,
    target: Body,
    world: &World,
    tuning: Tuning,
) -> bool {
    let id = PlayerId(u32::MAX);
    let spec = weapon.spec();
    let mut aim = Aim {
        at: eye(shooter),
        yaw: shooter.yaw,
        flown: 0.0,
        left: spec.range(tuning),
    };
    loop {
        let f = fly(weapon, aim, world, [(id, target)]);
        match f.end {
            Some(end) => return end == Landing::Hit(id),
            None => {
                aim.at = f.to;
                aim.flown += spec.step();
                aim.left -= spec.step();
            }
        }
    }
}

fn within_cone(seeker: Body, hider: Body, reach: f32, half_angle: f32, world: &World) -> bool {
    let to = hider.pos - seeker.pos;
    let dist = to.length();
    dist < reach
        && (hider.y - seeker.y).abs() < CATCH_HEIGHT
        && (dist == 0.0 || facing(seeker.yaw).dot(to) >= dist * half_angle.cos())
        && in_sight(seeker, hider, world)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SceneKind;
    use crate::world::HALF_EXTENT;

    #[test]
    fn the_zone_shrinks_slowly_then_fast_to_a_quarter_on_a_square_map() {
        let river = World::generate(SceneKind::River, 1);
        let share = zone(&river, 1.0).volume() / zone(&river, 0.0).volume();
        assert!((share - 0.64).abs() < 1e-3, "river's final share {share}");
        let world = World::generate(SceneKind::Kitchen, 1);
        let whole = zone(&world, 0.0);
        assert_eq!(whole.half, Vec2::new(HALF_EXTENT, HALF_EXTENT));
        assert_eq!(whole.ceiling, world.ceiling);
        let end = zone(&world, 1.0);
        assert_eq!(end.ceiling, whole.ceiling, "the lid never comes down");
        let share = end.volume() / whole.volume();
        assert!((share - 0.25).abs() < 1e-3, "final share {share}");
        let lost = |a: f32, b: f32| zone(&world, a).volume() - zone(&world, b).volume();
        assert!(lost(0.0, 0.5) < lost(0.5, 1.0), "faster toward the end");
        let mut last = whole.volume();
        for i in 1..=20 {
            let v = zone(&world, i as f32 / 20.0).volume();
            assert!(v < last, "shrinks every step");
            last = v;
        }
    }

    #[test]
    fn the_zone_follows_the_seek_clock() {
        let world = World::generate(SceneKind::City, 1);
        let seek = secs(100);
        let at = |phase, now| zone_at(&world, phase, seek, Tick(now));
        let until = Tick(1000 + seek);
        assert_eq!(at(Phase::Hiding { until }, 0), zone(&world, 0.0));
        assert_eq!(at(Phase::Seeking { until }, 1000), zone(&world, 0.0));
        assert_eq!(
            at(Phase::Seeking { until }, 1000 + seek * 3 / 10),
            zone(&world, 0.5),
            "half closed at 30% of the seek"
        );
        let closed = zone(&world, 1.0);
        assert_eq!(at(Phase::Seeking { until }, 1000 + seek * 6 / 10), closed);
        assert_eq!(
            at(Phase::Seeking { until }, 1000 + seek * 8 / 10),
            closed,
            "then holds"
        );
        assert_eq!(at(Phase::Seeking { until }, 1000 + seek), closed);
    }

    #[test]
    fn the_zone_holds_feet_inside_its_box_and_under_its_ceiling() {
        let z = Zone {
            center: Vec2::ZERO,
            half: Vec2::new(10.0, 10.0),
            ceiling: 4.0,
        };
        let at = |x: f32, y: f32, h: f32| Body {
            pos: crate::geom::Vec2::new(x, y),
            y: h,
            ..Body::default()
        };
        assert!(z.contains(at(9.9, -9.9, 3.9)));
        assert!(!z.contains(at(10.1, 0.0, 0.0)));
        assert!(!z.contains(at(0.0, -10.1, 0.0)));
        assert!(!z.contains(at(0.0, 0.0, 4.1)));
    }

    #[test]
    fn only_a_living_hider_moves_and_hunger_slows_it_in_tiers() {
        let seek = Phase::Seeking { until: Tick(9) };
        let hider = |status, food| {
            let v = Vitals {
                food,
                ..Vitals::FULL
            };
            mobility(
                Mode::Classic,
                seek,
                Role::Hider,
                status,
                Costume::Person,
                Some(v),
                Tuning::default(),
            )
            .map(|s| s.speed)
        };
        assert_eq!(hider(Status::Active, 1.0), Some(HIDER_SPEED));
        assert_eq!(hider(Status::Active, HUNGRY), Some(HIDER_SPEED));
        assert_eq!(hider(Status::Active, 0.1), Some(HIDER_SPEED * HUNGRY_PACE));
        assert_eq!(
            hider(Status::Active, 0.0),
            Some(HIDER_SPEED * STARVING_PACE)
        );
        assert_eq!(hider(Status::Caught, 1.0), None);
        assert_eq!(hider(Status::Died(crate::model::Cause::Thirst), 1.0), None);
        assert_eq!(
            mobility(
                Mode::Classic,
                seek,
                Role::Seeker,
                Status::Active,
                Costume::Person,
                None,
                Tuning::default()
            ),
            Some(Stride::walk(SEEKER_SPEED))
        );
    }

    #[test]
    fn swift_runs_faster_and_leap_jumps_higher_while_they_last() {
        let seek = Phase::Seeking { until: Tick(9) };
        let on = |potion| {
            let v = Vitals {
                effect: Some(Effect { potion, left: 10 }),
                ..Vitals::FULL
            };
            mobility(
                Mode::Classic,
                seek,
                Role::Hider,
                Status::Active,
                Costume::Person,
                Some(v),
                Tuning::default(),
            )
            .expect("moves")
        };
        let plain = Stride::walk(HIDER_SPEED);
        assert_eq!(on(Potion::Swift).speed, HIDER_SPEED * SWIFT_PACE);
        assert_eq!(on(Potion::Swift).jump, plain.jump);
        assert_eq!(on(Potion::Leap).jump, JUMP_APEX * LEAP_HEIGHT);
        assert_eq!(on(Potion::Leap).speed, plain.speed);
        assert_eq!(on(Potion::Veil), plain);
    }

    #[test]
    fn balance_swings_seeker_speed_and_reach_and_leaves_hiders_alone() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let even = Tuning::new(0);
        assert_eq!(even, Tuning::default());
        assert_eq!(
            (even.seeker_speed, even.hider_speed, even.catch_dist),
            (SEEKER_SPEED, HIDER_SPEED, CATCH_DIST)
        );
        let seekers = Tuning::new(100);
        assert!(close(seekers.seeker_speed, SEEKER_SPEED * 1.15));
        assert!(close(seekers.catch_dist, CATCH_DIST * 1.25));
        let hiders = Tuning::new(-100);
        assert!(close(hiders.seeker_speed, SEEKER_SPEED * 0.85));
        assert!(close(hiders.catch_dist, CATCH_DIST * 0.75));
        let half = Tuning::new(50);
        assert!(close(half.catch_dist, CATCH_DIST * 1.125), "linear");
        for t in [seekers, hiders, half] {
            assert_eq!(t.hider_speed, HIDER_SPEED);
        }

        let seek = Phase::Seeking { until: Tick(9) };
        let stride = |role, t| {
            mobility(
                Mode::Classic,
                seek,
                role,
                Status::Active,
                Costume::Person,
                None,
                t,
            )
            .map(|s| s.speed)
        };
        assert_eq!(stride(Role::Seeker, seekers), Some(seekers.seeker_speed));
        assert_eq!(stride(Role::Hider, seekers), Some(HIDER_SPEED));

        let reach = |t: Tuning| {
            let world = World::open(crate::model::SceneKind::Park);
            let at = |x: f32| Body {
                pos: Vec2::new(0.0, x),
                ..Body::default()
            };
            can_catch(at(0.0), at(2.2), &world, t)
        };
        assert!(reach(seekers), "a seeker-favoured catch reaches farther");
        assert!(!reach(even));
    }

    fn ahead(across: f32, dist: f32) -> Body {
        Body {
            pos: Vec2::new(across, dist),
            ..Body::default()
        }
    }

    #[test]
    fn every_weapon_reaches_its_range_and_balance_stretches_it() {
        let world = World::open(crate::model::SceneKind::Park);
        let hits = |w: Weapon, target, t| shot_hits(Body::default(), w, target, &world, t);
        let (even, low, high) = (Tuning::new(0), Tuning::new(-100), Tuning::new(100));
        for w in Weapon::ALL {
            let spec = w.spec();
            let range = spec.range(even);
            let edge = spec.radius_at(range);
            assert!(hits(w, ahead(0.0, range * 0.95), even), "{w:?} in range");
            assert!(
                hits(w, ahead(0.0, range + edge * 0.5), even),
                "{w:?}: its edge is in reach"
            );
            assert!(
                !hits(w, ahead(0.0, range + edge + 0.1), even),
                "{w:?} past its range"
            );
            let short = spec.range(low) + spec.radius_at(spec.range(low)) + 0.1;
            assert!(short < range * 0.95);
            assert!(!hits(w, ahead(0.0, short), low), "{w:?} shorter for hiders");
            assert!(
                hits(w, ahead(0.0, range * 1.2), high),
                "{w:?} longer for seekers"
            );
            assert!(!hits(w, ahead(0.0, -0.3), even), "{w:?} not behind");
        }
    }

    #[test]
    fn a_shot_covers_a_cone_that_widens_the_farther_it_flies() {
        let world = World::open(crate::model::SceneKind::Park);
        let even = Tuning::new(0);
        let hits = |w: Weapon, across, dist| {
            shot_hits(Body::default(), w, ahead(across, dist), &world, even)
        };
        assert!(hits(Weapon::Rifle, 1.0, 10.0), "a rifle at 10 m, 1 m off");
        assert!(hits(Weapon::Pistol, 1.0, 10.0), "a pistol too");
        assert!(!hits(Weapon::Daggers, 1.0, 10.0), "daggers fly narrow");
        assert!(hits(Weapon::Rifle, 2.8, 20.0), "a rifle at 20 m, 2.8 m off");
        assert!(
            !hits(Weapon::Pistol, 2.8, 20.0),
            "a pistol's cone is narrower"
        );
        assert!(
            !hits(Weapon::Rifle, 1.0, 2.0),
            "the same metre off is a miss up close"
        );
        assert!(
            can_catch(Body::default(), ahead(0.55, 1.5), &world, even)
                && !hits(Weapon::Daggers, 0.55, 1.5),
            "daggers are narrower than the catch cone"
        );
        let up = Body {
            y: EYE_Y + 0.05,
            ..ahead(0.0, 8.0)
        };
        assert!(
            !shot_hits(Body::default(), Weapon::Bow, up, &world, even),
            "over its head"
        );
        let low = Body {
            y: EYE_Y - BODY_TOP + 0.05,
            ..ahead(0.0, 8.0)
        };
        assert!(
            shot_hits(Body::default(), Weapon::Bow, low, &world, even),
            "a body below whose head it passes"
        );
    }

    #[test]
    fn a_flight_strikes_the_nearest_of_a_wall_and_the_bodies_along_its_tick() {
        let mut world = World::open(crate::model::SceneKind::Park);
        let bow = Weapon::Bow.spec();
        let aim = |left: f32| Aim {
            at: Vec3::new(0.0, EYE_Y, 0.0),
            yaw: 0.0,
            flown: 0.0,
            left,
        };
        let (a, b) = (PlayerId(1), PlayerId(2));
        let f = fly(Weapon::Bow, aim(10.0), &world, [(a, ahead(0.0, 5.0))]);
        assert_eq!(f.end, None, "out of this tick's reach");
        assert!((f.to.z - bow.step()).abs() < 1e-5 && f.to.y == EYE_Y);
        let bodies = [(b, ahead(0.0, 1.4)), (a, ahead(0.0, 1.0))];
        let f = fly(Weapon::Bow, aim(10.0), &world, bodies);
        assert_eq!(f.end, Some(Landing::Hit(a)), "the nearer");
        let edge = bow.radius_at(bow.step());
        assert!((f.to.z - (1.0 - edge)).abs() < 1e-5, "at its edge");
        let f = fly(Weapon::Bow, aim(1.0), &world, []);
        assert_eq!(f.end, Some(Landing::Spent));
        assert!((f.to.z - 1.0).abs() < 1e-5);
        let wide = Aim {
            flown: 20.0,
            ..aim(10.0)
        };
        let off = ahead(bow.radius_at(20.0) + 0.02, 1.0);
        assert_eq!(
            fly(Weapon::Bow, wide, &world, [(a, off)]).end,
            Some(Landing::Hit(a)),
            "wider after twenty metres"
        );
        assert_eq!(fly(Weapon::Bow, aim(10.0), &world, [(a, off)]).end, None);
        world.solids.push(crate::world::Solid {
            shape: crate::geom::Footprint::Aabb(crate::geom::Aabb2::centered(
                Vec2::new(0.0, 1.2),
                Vec2::new(2.0, 0.1),
            )),
            base: 0.0,
            height: 3.0,
        });
        let f = fly(Weapon::Bow, aim(10.0), &world, [(a, ahead(0.0, 2.0))]);
        assert_eq!(f.end, Some(Landing::Blocked), "the wall comes first");
        assert!((f.to.z - 1.1).abs() < 1e-4);
    }

    #[test]
    fn rivals_are_the_other_side_or_everyone_or_everyone_outside_ones_district() {
        let who = |id: u32, role: Role, district: Option<u8>| Allegiance {
            id: PlayerId(id),
            role,
            district: district.map(District),
        };
        let (a, b) = (who(1, Role::Hider, Some(0)), who(2, Role::Hider, Some(0)));
        let other = who(3, Role::Hider, Some(1));
        let lone = who(4, Role::Hider, None);
        let seeker = who(5, Role::Seeker, None);
        assert!(!rivals(Mode::Hunger, a, b), "a district is a pact");
        assert!(rivals(Mode::Hunger, a, other) && rivals(Mode::Hunger, other, a));
        assert!(rivals(Mode::Hunger, a, lone) && rivals(Mode::Hunger, lone, a));
        let (freed, also) = (who(1, Role::Hider, None), who(2, Role::Hider, None));
        assert!(rivals(Mode::Hunger, freed, also), "no district, no ally");
        assert!(!rivals(Mode::Hunger, a, a), "never oneself");
        assert!(rivals(Mode::Royale, a, b), "a royale knows no district");
        for mode in [Mode::Classic, Mode::Warfront] {
            assert!(!rivals(mode, a, other), "{mode:?}: one side");
            assert!(rivals(mode, a, seeker), "{mode:?}: the other side");
        }
    }

    #[test]
    fn a_threat_is_the_hazard_over_you_else_the_zone_and_fire_kills_fastest() {
        let world = World::open(SceneKind::Park);
        let zone = Zone {
            center: Vec2::ZERO,
            half: Vec2::new(5.0, 5.0),
            ceiling: 10.0,
        };
        let at = |x: f32| Body {
            pos: Vec2::new(x, 0.0),
            ..Body::default()
        };
        let fog = Hazard::Fog {
            center: Vec2::new(8.0, 0.0),
            radius: 4.0,
        };
        assert_eq!(threat(&world, zone, None, at(0.0)), None);
        assert_eq!(threat(&world, zone, Some(fog), at(0.0)), None);
        let zoned = threat(&world, zone, None, at(8.0)).expect("outside the zone");
        assert_eq!((zoned.cause, zoned.harm), (Cause::Zone, 1));
        let fogged = threat(&world, zone, Some(fog), at(8.0)).expect("in the fog");
        assert_eq!(fogged.cause, Cause::Fog, "the hazard comes first");
        let v = Vitals::FULL;
        assert_eq!(v.danger_left(1), DANGER_SECS as f32);
        assert!(v.danger_left(fogged.harm) < 4.0);
        let fire = Hazard::Fire {
            band: crate::geom::Aabb2::centered(Vec2::ZERO, Vec2::new(1.0, 1.0)),
        };
        assert!(fire.harm() > fog.harm() && fog.harm() > 1);
    }

    #[test]
    fn only_the_hunger_games_starve_hold_pedestals_and_run_trials() {
        for mode in Mode::ALL {
            let t = mode.terms();
            let hunger = mode == Mode::Hunger;
            assert_eq!((t.starves, t.pedestals, t.trials), (hunger, hunger, hunger));
            assert_eq!(mode.free_for_all(), mode.sides() != Sides::Roles);
        }
        assert!(Mode::Hunger.combat() && Mode::Hunger.free_for_all());
        assert!(Mode::Hunger.terms().rack_secs > Mode::Royale.terms().rack_secs);
        let mut world = World::open(SceneKind::Park);
        world.spawns = vec![Vec2::new(3.0, 3.0)];
        let at = |x: f32| Body {
            pos: Vec2::new(x, 3.0),
            ..Body::default()
        };
        assert!(on_pedestal(&world, at(3.0 + PEDESTAL_RADIUS - 0.01)));
        assert!(!on_pedestal(&world, at(3.0 + PEDESTAL_RADIUS + 0.01)));
    }

    #[test]
    fn the_lobby_may_only_set_balance_in_steps_of_five_up_to_a_hundred() {
        for ok in [-100, -5, 0, 5, 30, 100] {
            assert!(valid_balance(ok), "{ok}");
        }
        for bad in [-127, -105, -101, 1, 7, 101, 105, 127] {
            assert!(!valid_balance(bad), "{bad}");
        }
    }
}
