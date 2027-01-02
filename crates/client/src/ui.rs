//! What the chrome shows, as plain values derived from a `ViewState`: the
//! screen, the camera mode, the HUD, and the lobby rules.

use game::rules::{
    BALANCE_STEP, DOWN_SECS, HUNGRY, MAX_BALANCE, MIN_PLAYERS, TICK_HZ, max_players, seekers,
    within_reach,
};
use game::{
    Arms, AvatarView, Beast, Cause, Control, Costume, Difficulty, Dish, Edge, Frame, Link,
    LobbyConfig, Member, Mode, Notice, Phase, PlayerId, Potion, Refusal, Replica, Role, SceneKind,
    Status, Threat, ViewState, Vitals, Weapon,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    Connecting,
    Lobby,
    Game,
    Results,
}

impl Screen {
    /// `None` is a socket that has not been welcomed yet.
    pub fn of(view: Option<&ViewState<'_>>) -> Screen {
        match view.map(|v| v.phase) {
            None => Screen::Connecting,
            Some(Phase::Lobby) => Screen::Lobby,
            Some(Phase::Hiding { .. } | Phase::Seeking { .. }) => Screen::Game,
            Some(Phase::Results { .. }) => Screen::Results,
        }
    }

    /// What a player who left the running round sees: the room's lobby,
    /// until the next round seats them again.
    pub fn benched(self, benched: bool) -> Screen {
        match self {
            Screen::Game | Screen::Results if benched => Screen::Lobby,
            s => s,
        }
    }

    /// Whether the round's messages show. In the lobby they would cover its
    /// notes and buttons and tell of a round you are not watching.
    pub fn shows_toasts(self) -> bool {
        self != Screen::Lobby
    }
}

/// How long before the next round starts by itself a host's waiting edits go
/// in. Everyone else keeps the results until then.
const LAST_CALL_SECS: f32 = 2.0;

/// What the lobby tells a player who left the round, while the round goes on
/// and while its results show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bench {
    pub note: String,
    /// The next round is about to start by itself.
    pub ending: bool,
    /// The label of the button back to what the others see.
    pub watch: &'static str,
}

pub fn bench(view: &ViewState<'_>) -> Bench {
    // The room seats its connected humans by id, up to the player count.
    let ahead = view
        .roster
        .iter()
        .filter(|m| m.control == Control::Human && m.link == Link::Online && m.id < view.you)
        .count();
    let seated = ahead < usize::from(view.config.players);
    let hosting = view.host == Some(view.you);
    match view.phase {
        Phase::Results { .. } => Bench {
            note: format!(
                "The round is over. The next one starts in {} s{}.",
                view.seconds_left.ceil() as u32,
                if hosting {
                    ". Press Start to begin now with these settings"
                } else if seated {
                    ", and you'll play in it"
                } else {
                    ", and it is full, so you'll watch"
                }
            ),
            ending: view.seconds_left <= LAST_CALL_SECS,
            watch: "See the results",
        },
        _ if hosting => Bench {
            note: "A round is running. Start ends it for everyone and begins a new one with these settings.".into(),
            ending: false,
            watch: "Watch the round",
        },
        _ => Bench {
            note: format!(
                "A round is running. {}.",
                if seated {
                    "You'll play in the next one"
                } else {
                    "The next one is full, so you'll watch it"
                }
            ),
            ending: false,
            watch: "Watch the round",
        },
    }
}

/// What the lobby offers besides the invite and the way out.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Offers {
    /// The settings and Start.
    pub hosting: bool,
    /// The note about the round you left, and the button back to it.
    pub round: bool,
    /// "Waiting for the host to start…"
    pub waiting: bool,
}

/// The host always gets the settings, even one who left the round as a guest
/// and was handed the room while it ran.
pub fn offers(is_host: bool, benched: bool) -> Offers {
    Offers {
        hosting: is_host,
        round: benched,
        waiting: !is_host && !benched,
    }
}

/// The message when the room passes from `old` to another host.
pub fn new_host(old: Option<PlayerId>, view: &ViewState<'_>) -> Option<String> {
    let host = view.host?;
    if old? == host {
        None
    } else if host == view.you {
        Some("You are the host now".into())
    } else {
        Some(format!("{} is the host now", name_of(view.roster, host)))
    }
}

/// What Start sends. The room takes settings only in its lobby, and going
/// there ends the round for everyone, so the edits of a host who left the round
/// wait until now.
pub fn start_frames(edit: Option<LobbyConfig>, benched: bool) -> Vec<Frame> {
    let mut frames = Vec::new();
    if benched {
        frames.push(Replica::to_lobby());
        frames.extend(edit.map(Replica::configure));
    }
    frames.push(Replica::start());
    frames
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Camera {
    /// Behind your own avatar.
    Follow,
    /// Circling someone else, because you are caught or not playing.
    Spectate(PlayerId),
}

/// Players still in the round other than you, by id.
fn watchable(view: &ViewState<'_>) -> Vec<PlayerId> {
    let mut ids: Vec<PlayerId> = view
        .others
        .iter()
        .filter(|a| !a.status.is_out())
        .map(|a| a.id)
        .collect();
    ids.sort();
    ids
}

impl Camera {
    /// Follow while you are in the round, frozen or turning included.
    /// Otherwise keep watching the current target while it is still in, else
    /// the first player who is.
    pub fn resolve(self, view: &ViewState<'_>) -> Camera {
        if view.me.is_some_and(|m| !m.status.is_out()) {
            return Camera::Follow;
        }
        let ids = watchable(view);
        match self {
            Camera::Spectate(t) if ids.contains(&t) => self,
            _ => ids.first().map_or(self, |&t| Camera::Spectate(t)),
        }
    }

    /// Tab: the next active player after the current target.
    pub fn cycle(self, view: &ViewState<'_>) -> Camera {
        let Camera::Spectate(t) = self.resolve(view) else {
            return Camera::Follow;
        };
        let ids = watchable(view);
        let next = ids.iter().find(|&&id| id > t).or(ids.first());
        next.map_or(self, |&id| Camera::Spectate(id))
    }
}

pub fn name_of(roster: &[Member], id: PlayerId) -> String {
    roster
        .iter()
        .find(|m| m.id == id)
        .map_or_else(|| format!("Player {}", id.0), |m| m.name.clone())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hud {
    pub role: String,
    pub phase: &'static str,
    /// Whole seconds left in the phase, rounded up.
    pub seconds: u32,
    /// `None` while blind: the seeker's snapshots carry no hiders then.
    pub hiders_left: Option<usize>,
    /// The seeker's screen is black while hiders hide.
    pub blind: bool,
    /// Whom a spectator is watching.
    pub watching: Option<String>,
    /// Your food and water in whole percent, while you are in play.
    pub meters: Option<Meters>,
    /// What is killing you where you stand, and how long you have.
    pub danger: Option<Danger>,
    /// Ripe food underfoot, while you are in play.
    pub snack: Option<Snack>,
    /// The potion at work on you, while you are in play.
    pub potion: Option<Draught>,
    /// What you hold, while you are in play with a shot left.
    pub arms: Option<Arms>,
    /// Whose map the round is played on, where that is owed.
    pub credit: Option<&'static str>,
}

/// The credit owed for the map `scene` is made from.
pub fn map_credit(scene: SceneKind) -> Option<&'static str> {
    (scene == SceneKind::Sydney).then_some("© OpenStreetMap contributors")
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Draught {
    pub name: &'static str,
    /// What it does for you.
    pub note: &'static str,
    /// Whole seconds left, rounded up.
    pub seconds: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Snack {
    pub name: &'static str,
    /// Whole percent eaten so far.
    pub chew: u8,
    /// Too full to eat it.
    pub full: bool,
}

pub fn dish_name(dish: Dish) -> &'static str {
    match dish {
        Dish::Berries => "berries",
        Dish::Apple => "apple",
        Dish::Mushroom => "mushroom",
        Dish::Pretzel => "pretzel",
        Dish::Sandwich => "sandwich",
        Dish::Donut => "doughnut",
        Dish::Crumb => "crumb",
        Dish::Grape => "grape",
        Dish::Cheese => "cheese",
        Dish::Cookie => "cookie",
        Dish::Popcorn => "popcorn",
        Dish::CandyApple => "candy apple",
        Dish::CornDog => "corn dog",
        Dish::Nuts => "nuts",
        Dish::Banana => "banana",
        Dish::Mango => "mango",
        Dish::EnergyBar => "energy bar",
        Dish::Bread => "bread",
        Dish::Ration => "ration tin",
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Meters {
    pub food: u8,
    pub water: u8,
    /// Low food slows you.
    pub hungry: bool,
    pub thirsty: bool,
}

/// Below this share of water the meter warns.
const THIRSTY: f32 = 0.3;

fn percent(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 100.0).ceil() as u8
}

/// The toast when `name` dies of `cause`.
pub fn death(name: &str, cause: Cause) -> String {
    match cause {
        Cause::Thirst => format!("{name} died of thirst"),
        Cause::Zone => format!("{name} was lost to the danger zone"),
        Cause::Hunger => format!("{name} starved"),
        Cause::Pedestal => format!("{name} stepped off the pedestal too soon"),
        Cause::Fire => format!("{name} burned in the wall of fire"),
        Cause::Fog => format!("{name} choked in the fog"),
        Cause::Flood => format!("{name} drowned in the flood"),
    }
}

/// What the dead read while they watch the rest of the round.
fn fate(cause: Cause) -> &'static str {
    match cause {
        Cause::Thirst => "Died of thirst, spectating",
        Cause::Zone => "Lost to the zone, spectating",
        Cause::Hunger => "Starved, spectating",
        Cause::Pedestal => "Left the pedestal too soon, spectating",
        Cause::Fire => "Burned, spectating",
        Cause::Fog => "Poisoned by the fog, spectating",
        Cause::Flood => "Drowned, spectating",
    }
}

/// The toast for something the arena announces.
pub fn notice(notice: Notice) -> String {
    match notice {
        Notice::Fire { from } => format!(
            "A wall of fire is sweeping in from the {}. Run, or stand in water",
            match from {
                Edge::South => "south",
                Edge::North => "north",
                Edge::West => "west",
                Edge::East => "east",
            }
        ),
        Notice::Fog => "Poison fog is spreading. Get clear of it".into(),
        Notice::Flood => "The waters are rising. Get away from them, or climb".into(),
        Notice::PactOver => "One district is left: its pact is over. Last one standing wins".into(),
    }
}

/// What stands between you and death where you are, on the HUD.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Danger {
    /// Whole seconds before it kills you.
    pub seconds: u32,
    pub title: &'static str,
    pub note: &'static str,
}

fn danger(threat: Threat, vitals: Vitals) -> Danger {
    let (title, note) = match threat.cause {
        Cause::Fire => ("Fire", "Run from the flames, or stand in water."),
        Cause::Fog => ("Poison fog", "Get out of the fog."),
        Cause::Flood => ("Flood", "Get away from the water, or climb."),
        Cause::Zone | Cause::Thirst | Cause::Hunger | Cause::Pedestal => {
            ("Danger zone", "Get back inside the red lines.")
        }
    };
    Danger {
        seconds: vitals.danger_left(threat.harm).ceil() as u32,
        title,
        note,
    }
}

pub fn hud(view: &ViewState<'_>, camera: Camera) -> Hud {
    let held = view.config.mode.held(view.phase);
    let role = match view.me {
        Some(AvatarView {
            status: Status::Down { .. },
            ..
        }) => format!(
            "You're down: {}s",
            view.down_left.map_or(0, |s| s.ceil() as u32)
        ),
        Some(m) if m.status == Status::Caught => "Caught, spectating".into(),
        Some(m) if m.status == Status::Frozen => "Frozen · a teammate can thaw you".into(),
        Some(AvatarView {
            status: Status::Turning { .. },
            ..
        }) => "Turning into a seeker".into(),
        Some(AvatarView {
            status: Status::Died(cause),
            ..
        }) => fate(cause).into(),
        Some(_) if held => "Stay on your pedestal until the countdown ends".into(),
        Some(AvatarView {
            district: Some(district),
            id,
            ..
        }) => {
            let ally = view
                .others
                .iter()
                .find(|o| o.district == Some(district) && o.id != id && o.status.in_play());
            match ally {
                Some(a) => format!(
                    "District {} · {} is your ally",
                    u32::from(district.0) + 1,
                    name_of(view.roster, a.id)
                ),
                None => format!(
                    "District {} · your ally has fallen",
                    u32::from(district.0) + 1
                ),
            }
        }
        Some(_) if view.config.mode.free_for_all() => "Every rival is a target".into(),
        Some(m) if view.config.mode == Mode::Warfront => match m.role {
            Role::Seeker => "Red side".into(),
            Role::Hider => "Blue side".into(),
        },
        Some(m) if m.costume == Costume::Hunter => "Seeker · hunter".into(),
        Some(AvatarView {
            costume: Costume::Beast(b),
            ..
        }) => format!("Hider · {}", beast_name(b)),
        Some(m) if m.role == Role::Seeker => "Seeker".into(),
        Some(_) => "Hider".into(),
        None => "Spectating".into(),
    };
    let phase = match view.phase {
        Phase::Lobby => "Lobby",
        Phase::Hiding { .. } if held => "Countdown",
        Phase::Hiding { .. } => "Hiding",
        Phase::Seeking { .. } => "Seeking",
        Phase::Results { .. } => "Results",
    };
    let watching = match camera {
        Camera::Spectate(id) => Some(name_of(view.roster, id)),
        Camera::Follow => None,
    };
    Hud {
        role,
        phase,
        seconds: view.seconds_left.ceil() as u32,
        hiders_left: (!view.blind()).then_some(view.hiders_left),
        blind: view.blind(),
        watching,
        meters: view.vitals.map(|v| Meters {
            food: percent(v.food),
            water: percent(v.water),
            hungry: v.food < HUNGRY,
            thirsty: v.water < THIRSTY,
        }),
        danger: view
            .threat
            .zip(view.vitals)
            .map(|(threat, vitals)| danger(threat, vitals)),
        potion: view.vitals.and_then(|v| v.effect).map(|e| {
            let (name, note) = match e.potion {
                Potion::Swift => ("Swift", "You run faster."),
                Potion::Veil => match view.me.map(|m| m.role) {
                    Some(Role::Seeker) => ("Veiled", "Hiders can't see you."),
                    _ => ("Veiled", "The seeker can't see you."),
                },
                Potion::Leap => ("Leap", "You jump far higher."),
            };
            Draught {
                name,
                note,
                seconds: u32::from(e.left).div_ceil(TICK_HZ),
            }
        }),
        arms: view.me.filter(|m| m.status.in_play()).and(view.arms),
        credit: view.world.and_then(|w| map_credit(w.kind)),
        snack: view.vitals.zip(view.me).and_then(|(v, me)| {
            let f = view.food.iter().find(|f| within_reach(me.body, f))?;
            Some(Snack {
                name: dish_name(f.dish),
                chew: (v.chew.clamp(0.0, 1.0) * 100.0) as u8,
                full: !f.dish.wanted(v.food),
            })
        }),
    }
}

/// The results' headline. In `Mode::Zombie` the caught join the seeker,
/// so a seeker win is theirs too. A war is won by a side, a free-for-all
/// by `champion`, named from `roster`.
pub fn winner(role: Role, mode: Mode, champion: Option<PlayerId>, roster: &[Member]) -> String {
    if mode.free_for_all() {
        return match champion {
            Some(id) => format!("{} wins", name_of(roster, id)),
            None => "No one wins".into(),
        };
    }
    match (role, mode) {
        (Role::Seeker, Mode::Warfront) => "The red side wins",
        (Role::Hider, Mode::Warfront) => "The blue side wins",
        (Role::Seeker, Mode::Zombie) => "The seekers win",
        (Role::Seeker, _) => "The seeker wins",
        (Role::Hider, _) => "The hiders win",
    }
    .into()
}

pub fn beast_name(beast: Beast) -> &'static str {
    match beast {
        Beast::Deer => "deer",
        Beast::Stag => "stag",
        Beast::Fox => "fox",
        Beast::Wolf => "wolf",
    }
}

pub fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Classic => "Classic",
        Mode::Freeze => "Freeze",
        Mode::Zombie => "Zombie",
        Mode::Arena => "Arena",
        Mode::Royale => "Royale",
        Mode::Warfront => "Warfront",
        Mode::Hunger => "Hunger Games",
    }
}

pub fn skill_name(skill: Difficulty) -> &'static str {
    match skill {
        Difficulty::Easy => "Easy",
        Difficulty::Medium => "Medium",
        Difficulty::Hard => "Hard",
        Difficulty::Extreme => "Extreme",
    }
}

/// How bots play at `skill`, for the lobby.
pub fn skill_note(skill: Difficulty) -> &'static str {
    match skill {
        Difficulty::Easy => "Bots see less, react late, and aim wide.",
        Difficulty::Medium => "Bots search at random and forget whoever slips out of sight.",
        Difficulty::Hard => {
            "Bots chase where you were headed, search where you'd hide, and hide out of sight."
        }
        Difficulty::Extreme => "Hard, and bots on a side share what each of them saw.",
    }
}

/// What a catch does in `mode`, for the lobby.
pub fn mode_note(mode: Mode) -> &'static str {
    match mode {
        Mode::Classic => "Caught hiders are out.",
        Mode::Freeze => "Caught hiders freeze until a teammate touches them.",
        Mode::Zombie => "Caught hiders turn into seekers.",
        Mode::Arena => "Everyone for themselves: grab a water gun, soak the most players to win.",
        Mode::Royale => {
            "Everyone for themselves, one life, a closing zone: last one standing wins."
        }
        Mode::Warfront => "Two sides, one life each: wipe out the other side.",
        Mode::Hunger => {
            "Start on a pedestal round the pile, with one ally. Forage or starve, and \
             outlast the arena: last one standing wins."
        }
    }
}

/// The toast when `name` is caught in `mode`.
pub fn caught(name: &str, mode: Mode) -> String {
    match mode {
        Mode::Classic => format!("{name} was caught"),
        Mode::Freeze => format!("{name} was frozen"),
        Mode::Zombie => format!("{name} is turning into a seeker"),
        Mode::Arena | Mode::Royale | Mode::Warfront | Mode::Hunger => format!("{name} is out"),
    }
}

/// The toast when `by` knocks `name` out of an arena for a while.
pub fn knocked_out(name: &str, by: &str) -> String {
    format!("{by} soaked {name}")
}

/// The toast when `by` wounds `name`, who can take `left` more hits.
pub fn wounded(name: &str, by: &str, left: u8) -> String {
    let hits = if left == 1 { "splash" } else { "splashes" };
    format!("{by} splashed {name}: {left} more {hits} and out")
}

/// The toast when a hider's splash from `by` puts `name` down.
pub fn downed(name: &str, by: &str) -> String {
    format!("{by} soaked {name}: down for {DOWN_SECS}s")
}

pub fn weapon_name(weapon: Weapon) -> &'static str {
    match weapon {
        Weapon::Daggers => "Water balloons",
        Weapon::Bow => "Pump squirter",
        Weapon::Pistol => "Squirter",
        Weapon::Rifle => "Water blaster",
        Weapon::MachineGun => "Soaker",
    }
}

/// What the HUD says about what you hold: shots left, or for an automatic
/// weapon the whole seconds of held fire left.
pub fn quiver(arms: Arms) -> String {
    let name = weapon_name(arms.weapon);
    let n = arms.ammo;
    let unit = match arms.weapon {
        Weapon::Daggers => ("left", "left"),
        _ => ("squirt", "squirts"),
    };
    match arms.weapon.spec().auto {
        Some(every) => {
            let secs = (u32::from(n) * every).div_ceil(TICK_HZ);
            format!("{name}: {secs} s")
        }
        None if n == 1 => format!("{name}: 1 {}", unit.0),
        None => format!("{name}: {n} {}", unit.1),
    }
}

/// The toast when `by` thaws `name`.
pub fn thawed(name: &str, by: &str) -> String {
    format!("{by} thawed {name}")
}

pub fn refusal(why: Refusal) -> String {
    match why {
        Refusal::NotHost => "Only the host can change the game.".into(),
        Refusal::NotInLobby => "A round is already running.".into(),
        Refusal::BadConfig => "Those settings are out of range.".into(),
        Refusal::NotInRound => "You are not in a round.".into(),
    }
}

/// `config` with no more players than the scene its rounds are on seats.
/// Applied after changing the scene or the mode.
pub fn fitted(config: LobbyConfig) -> LobbyConfig {
    LobbyConfig {
        players: config.players.min(max_players(config.map())),
        ..config
    }
}

/// `config` with one more or one fewer player, or `None` outside
/// `MIN_PLAYERS` to the scene's `max_players`.
pub fn players_stepped(config: LobbyConfig, up: bool) -> Option<LobbyConfig> {
    let players = if up {
        config.players.checked_add(1)?
    } else {
        config.players.checked_sub(1)?
    };
    (MIN_PLAYERS..=max_players(config.map()))
        .contains(&players)
        .then_some(LobbyConfig { players, ..config })
}

/// How the room will split `config`'s players, for the host: the seekers it
/// draws, or the sides.
pub fn split(config: LobbyConfig) -> String {
    let n = config.players;
    let sides = match config.mode {
        Mode::Arena | Mode::Royale => "everyone for themselves".to_owned(),
        Mode::Hunger => "allies in pairs".to_owned(),
        Mode::Warfront => {
            let red = n.div_ceil(2);
            format!("{red} red against {} blue", n - red)
        }
        Mode::Classic | Mode::Freeze | Mode::Zombie => {
            // `authority::seat` draws one seeker, more on a big world, and
            // leaves someone to hide.
            let drawn =
                |kind| seekers(kind, n as usize).clamp(1, (n as usize).saturating_sub(1).max(1));
            let (lo, hi) = match config.map() {
                Some(kind) => (drawn(kind), drawn(kind)),
                None => SceneKind::ALL
                    .into_iter()
                    .map(drawn)
                    .fold((usize::MAX, 0), |(lo, hi), k| (lo.min(k), hi.max(k))),
            };
            let s = if hi == 1 { "" } else { "s" };
            if lo == hi {
                format!("{hi} seeker{s}, picked at random")
            } else {
                format!("{lo}–{hi} seekers, picked at random")
            }
        }
    };
    format!("{n} players · {sides}")
}

/// The lobby's player count: humans here out of the round's players.
pub fn players_label(humans: u8, players: u8) -> String {
    format!("Players ({humans}/{players})")
}

/// `config` with the balance slider at `value`, snapped to its steps and
/// clamped to its range.
pub fn balanced(config: LobbyConfig, value: f64) -> LobbyConfig {
    let step = f64::from(BALANCE_STEP);
    let max = f64::from(MAX_BALANCE);
    let snapped = ((value / step).round() * step).clamp(-max, max);
    LobbyConfig {
        balance: snapped as i8,
        ..config
    }
}

/// Which side the balance favours, and by how much of its full swing.
pub fn balance_label(balance: i8) -> String {
    match balance {
        0 => "Even".into(),
        b if b > 0 => format!("Seekers +{b}%"),
        b => format!("Hiders +{}%", b.unsigned_abs()),
    }
}

/// Humans connected now.
pub fn humans_here(roster: &[Member]) -> u8 {
    let n = roster
        .iter()
        .filter(|m| m.control == Control::Human && m.link == Link::Online)
        .count();
    n.min(u8::MAX as usize) as u8
}

/// A roster line: the name and what is special about the member.
pub fn roster_line(m: &Member, you: PlayerId, host: Option<PlayerId>) -> String {
    let mut tags = Vec::new();
    if m.id == you {
        tags.push("you");
    }
    if Some(m.id) == host {
        tags.push("host");
    }
    if m.control == Control::Bot {
        tags.push("bot");
    }
    if m.link == Link::Away {
        tags.push("away");
    }
    if m.seat == game::Seat::Spectating {
        tags.push("spectating");
    }
    if tags.is_empty() {
        m.name.clone()
    } else {
        format!("{} ({})", m.name, tags.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use game::rules::{MAX_BIG_BOTS, MAX_BOTS};
    use game::{AvatarView, Body, Seat, Tick, Vec2};

    use super::*;

    fn member(id: u32, control: Control, link: Link) -> Member {
        Member {
            id: PlayerId(id),
            name: format!("p{id}"),
            control,
            seat: Seat::Playing,
            link,
        }
    }

    fn avatar(id: u32, role: Role, status: Status) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos: Vec2::new(id as f32, 0.0),
                ..Body::default()
            },
            role,
            status,
            control: Control::Human,
            armed: None,
            costume: game::Costume::Person,
            district: None,
            busy: None,
        }
    }

    fn view<'a>(
        roster: &'a [Member],
        phase: Phase,
        me: Option<AvatarView>,
        others: Vec<AvatarView>,
    ) -> ViewState<'a> {
        ViewState {
            you: PlayerId(1),
            host: Some(PlayerId(1)),
            config: LobbyConfig::default(),
            roster,
            phase,
            world: None,
            seeker: Some(PlayerId(2)),
            me,
            others,
            hiders_left: 2,
            seconds_left: 2.2,
            zone: None,
            food: Vec::new(),
            flasks: Vec::new(),
            racks: Vec::new(),
            arms: None,
            flights: Vec::new(),
            down_left: None,
            vitals: None,
            threat: None,
            hazard: None,
            tuning: game::rules::Tuning::default(),
        }
    }

    const SEEKING: Phase = Phase::Seeking { until: Tick(100) };

    #[test]
    fn the_screen_follows_the_phase() {
        let roster = [];
        assert_eq!(Screen::of(None), Screen::Connecting);
        let at = |phase| Screen::of(Some(&view(&roster, phase, None, Vec::new())));
        assert_eq!(at(Phase::Lobby), Screen::Lobby);
        assert_eq!(at(Phase::Hiding { until: Tick(9) }), Screen::Game);
        assert_eq!(at(SEEKING), Screen::Game);
        let results = Phase::Results {
            until: Tick(9),
            winner: Role::Hider,
            champion: None,
        };
        assert_eq!(at(results), Screen::Results);
    }

    #[test]
    fn a_benched_player_sees_the_lobby_until_the_round_is_over() {
        assert_eq!(Screen::Game.benched(true), Screen::Lobby);
        assert_eq!(Screen::Results.benched(true), Screen::Lobby);
        assert_eq!(Screen::Game.benched(false), Screen::Game);
        assert_eq!(Screen::Connecting.benched(true), Screen::Connecting);
    }

    #[test]
    fn a_rounds_messages_stay_out_of_the_lobby() {
        assert!(!Screen::Game.benched(true).shows_toasts());
        assert!(!Screen::Lobby.shows_toasts());
        assert!(Screen::Game.shows_toasts());
        assert!(Screen::Results.shows_toasts());
    }

    #[test]
    fn a_player_who_left_the_round_reads_whether_it_is_over_and_if_they_play_next() {
        let roster: Vec<Member> = (0..3)
            .map(|id| member(id, Control::Human, Link::Online))
            .collect();
        let results = Phase::Results {
            until: Tick(9),
            winner: Role::Hider,
            champion: None,
        };
        let mut running = view(&roster, SEEKING, None, Vec::new());
        running.host = Some(PlayerId(0));
        let running = bench(&running);
        assert_eq!(
            running.note,
            "A round is running. You'll play in the next one."
        );
        assert_eq!(running.watch, "Watch the round");

        let mut over = view(&roster, results, None, Vec::new());
        over.host = Some(PlayerId(0));
        assert_eq!(
            bench(&over).note,
            "The round is over. The next one starts in 3 s, and you'll play in it."
        );
        assert_eq!(bench(&over).watch, "See the results");

        over.you = PlayerId(2);
        over.config.players = 2;
        assert_eq!(
            bench(&over).note,
            "The round is over. The next one starts in 3 s, and it is full, so you'll watch."
        );
        let one_away = [
            member(0, Control::Human, Link::Away),
            member(1, Control::Human, Link::Online),
            member(2, Control::Human, Link::Online),
        ];
        over.roster = &one_away;
        assert!(bench(&over).note.contains("you'll play in it"));
    }

    #[test]
    fn a_guest_who_left_the_round_and_becomes_host_gets_the_settings_and_start() {
        let offered = |is_host, benched| {
            let o = offers(is_host, benched);
            (o.hosting, o.round, o.waiting)
        };
        assert_eq!(offered(true, true), (true, true, false));
        assert_eq!(offered(true, false), (true, false, false));
        assert_eq!(offered(false, true), (false, true, false));
        assert_eq!(offered(false, false), (false, false, true));

        let roster = [member(1, Control::Human, Link::Online)];
        let running = bench(&view(&roster, SEEKING, None, Vec::new()));
        assert_eq!(
            running.note,
            "A round is running. Start ends it for everyone and begins a new one with these settings."
        );
        let results = Phase::Results {
            until: Tick(9),
            winner: Role::Hider,
            champion: None,
        };
        let over = bench(&view(&roster, results, None, Vec::new()));
        assert_eq!(
            over.note,
            "The round is over. The next one starts in 3 s. Press Start to begin now with these settings."
        );
    }

    #[test]
    fn the_edits_of_a_host_who_left_the_round_go_in_with_start() {
        let edit = LobbyConfig {
            players: 3,
            ..LobbyConfig::default()
        };
        assert_eq!(
            start_frames(Some(edit), true),
            [
                Replica::to_lobby(),
                Replica::configure(edit),
                Replica::start()
            ]
        );
        assert_eq!(
            start_frames(None, true),
            [Replica::to_lobby(), Replica::start()]
        );
        assert_eq!(start_frames(Some(edit), false), [Replica::start()]);
    }

    #[test]
    fn waiting_edits_go_in_just_before_the_next_round_and_not_over_the_results() {
        let roster = [member(1, Control::Human, Link::Online)];
        let results = Phase::Results {
            until: Tick(9),
            winner: Role::Hider,
            champion: None,
        };
        let mut v = view(&roster, results, None, Vec::new());
        let mut ending = |secs| {
            v.seconds_left = secs;
            bench(&v).ending
        };
        assert!(!ending(9.0));
        assert!(ending(1.5));
        let mut running = view(&roster, SEEKING, None, Vec::new());
        running.seconds_left = 1.0;
        assert!(!bench(&running).ending);
    }

    #[test]
    fn the_round_shows_who_the_new_host_is_and_nothing_when_it_stays() {
        let roster: Vec<Member> = (1..4)
            .map(|id| member(id, Control::Human, Link::Online))
            .collect();
        let mut v = view(&roster, SEEKING, None, Vec::new());
        let old = Some(PlayerId(9));
        assert_eq!(new_host(old, &v).as_deref(), Some("You are the host now"));
        v.host = Some(PlayerId(2));
        assert_eq!(new_host(old, &v).as_deref(), Some("p2 is the host now"));
        assert_eq!(new_host(v.host, &v), None);
        assert_eq!(new_host(None, &v), None);
    }

    #[test]
    fn a_frozen_or_turning_player_keeps_its_own_camera_and_reads_why() {
        let roster = [];
        for (status, text) in [
            (Status::Frozen, "Frozen · a teammate can thaw you"),
            (Status::Turning { until: Tick(90) }, "Turning into a seeker"),
        ] {
            let me = avatar(1, Role::Hider, status);
            let v = view(&roster, SEEKING, Some(me), Vec::new());
            assert_eq!(Camera::Spectate(PlayerId(2)).resolve(&v), Camera::Follow);
            assert_eq!(hud(&v, Camera::Follow).role, text);
        }
        let others = vec![avatar(3, Role::Hider, Status::Frozen)];
        let caught = avatar(1, Role::Hider, Status::Caught);
        let v = view(&roster, SEEKING, Some(caught), others);
        assert_eq!(
            Camera::Follow.resolve(&v),
            Camera::Spectate(PlayerId(3)),
            "a frozen teammate is still worth watching"
        );
    }

    #[test]
    fn each_bot_skill_has_its_own_name_and_note() {
        let names: std::collections::BTreeSet<_> =
            Difficulty::ALL.into_iter().map(skill_name).collect();
        let notes: std::collections::BTreeSet<_> =
            Difficulty::ALL.into_iter().map(skill_note).collect();
        assert_eq!(names.len(), Difficulty::ALL.len());
        assert_eq!(notes.len(), Difficulty::ALL.len());
    }

    #[test]
    fn the_mode_names_what_a_catch_does_and_who_wins() {
        assert_eq!(caught("Ann", Mode::Classic), "Ann was caught");
        assert_eq!(caught("Ann", Mode::Freeze), "Ann was frozen");
        assert_eq!(caught("Ann", Mode::Zombie), "Ann is turning into a seeker");
        assert_eq!(thawed("Ann", "Bo"), "Bo thawed Ann");
        let won = |role, mode| winner(role, mode, None, &[]);
        assert_eq!(won(Role::Seeker, Mode::Classic), "The seeker wins");
        assert_eq!(won(Role::Seeker, Mode::Freeze), "The seeker wins");
        assert_eq!(won(Role::Seeker, Mode::Zombie), "The seekers win");
        assert_eq!(won(Role::Hider, Mode::Zombie), "The hiders win");
        assert_eq!(won(Role::Seeker, Mode::Warfront), "The red side wins");
        assert_eq!(won(Role::Hider, Mode::Royale), "No one wins");
        let mut ann = member(4, Control::Human, Link::Online);
        ann.name = "Ann".into();
        assert_eq!(
            winner(Role::Hider, Mode::Arena, Some(PlayerId(4)), &[ann]),
            "Ann wins"
        );
        assert_eq!(caught("Ann", Mode::Royale), "Ann is out");
        assert_eq!(
            wounded("Ann", "Bo", 1),
            "Bo splashed Ann: 1 more splash and out"
        );
    }

    #[test]
    fn an_active_player_follows_and_a_caught_one_spectates_the_first_active() {
        let roster = [];
        let others = vec![
            avatar(4, Role::Hider, Status::Caught),
            avatar(3, Role::Hider, Status::Active),
            avatar(2, Role::Seeker, Status::Active),
        ];
        let me = avatar(1, Role::Hider, Status::Active);
        let v = view(&roster, SEEKING, Some(me), others.clone());
        assert_eq!(Camera::Spectate(PlayerId(3)).resolve(&v), Camera::Follow);

        let caught = AvatarView {
            status: Status::Caught,
            ..me
        };
        let v = view(&roster, SEEKING, Some(caught), others.clone());
        assert_eq!(Camera::Follow.resolve(&v), Camera::Spectate(PlayerId(2)));
        assert_eq!(
            Camera::Spectate(PlayerId(3)).resolve(&v),
            Camera::Spectate(PlayerId(3)),
            "keeps a target that is still active"
        );
        assert_eq!(
            Camera::Spectate(PlayerId(4)).resolve(&v),
            Camera::Spectate(PlayerId(2)),
            "drops a caught target"
        );

        let late = view(&roster, SEEKING, None, others);
        assert_eq!(Camera::Follow.resolve(&late), Camera::Spectate(PlayerId(2)));
    }

    #[test]
    fn tab_cycles_through_active_players_and_wraps() {
        let roster = [];
        let others = vec![
            avatar(2, Role::Seeker, Status::Active),
            avatar(3, Role::Hider, Status::Caught),
            avatar(5, Role::Hider, Status::Active),
        ];
        let v = view(&roster, SEEKING, None, others);
        let a = Camera::Follow.cycle(&v);
        assert_eq!(a, Camera::Spectate(PlayerId(5)));
        assert_eq!(a.cycle(&v), Camera::Spectate(PlayerId(2)));
        let playing = view(
            &roster,
            SEEKING,
            Some(avatar(1, Role::Hider, Status::Active)),
            Vec::new(),
        );
        assert_eq!(
            a.cycle(&playing),
            Camera::Follow,
            "no tabbing while playing"
        );
    }

    #[test]
    fn the_hud_names_role_phase_and_rounds_seconds_up() {
        let roster = [member(2, Control::Bot, Link::Online)];
        let seeker = avatar(1, Role::Seeker, Status::Active);
        let hiding = Phase::Hiding { until: Tick(9) };
        let h = hud(
            &view(&roster, hiding, Some(seeker), Vec::new()),
            Camera::Follow,
        );
        assert_eq!(
            (h.role.as_str(), h.phase, h.seconds, h.hiders_left, h.blind),
            ("Seeker", "Hiding", 3, None, true)
        );
        let caught = avatar(1, Role::Hider, Status::Caught);
        let h = hud(
            &view(&roster, SEEKING, Some(caught), Vec::new()),
            Camera::Spectate(PlayerId(2)),
        );
        assert_eq!(h.role, "Caught, spectating");
        assert_eq!(h.watching.as_deref(), Some("p2"));
        assert!(!h.blind);
    }

    #[test]
    fn a_hider_on_ripe_food_is_told_what_it_is_and_how_far_eaten() {
        let roster = [member(2, Control::Bot, Link::Online)];
        let me = avatar(1, Role::Hider, Status::Active);
        let mut v = view(&roster, SEEKING, Some(me), Vec::new());
        v.vitals = Some(game::Vitals::FULL);
        let apple = |x: f32| game::Food {
            at: game::Vec3::new(x, 0.0, 0.0),
            dish: Dish::Apple,
        };
        v.food = vec![apple(5.0)];
        assert_eq!(hud(&v, Camera::Follow).snack, None, "too far");
        v.food = vec![apple(5.0), apple(1.2)];
        let snack = |chew, full| {
            Some(Snack {
                name: "apple",
                chew,
                full,
            })
        };
        assert_eq!(hud(&v, Camera::Follow).snack, snack(0, true), "too full");
        let peckish = game::Vitals {
            food: 0.5,
            ..game::Vitals::FULL
        };
        v.vitals = Some(peckish);
        assert_eq!(hud(&v, Camera::Follow).snack, snack(0, false));
        v.vitals = Some(game::Vitals {
            chew: 0.4,
            ..peckish
        });
        assert_eq!(hud(&v, Camera::Follow).snack, snack(40, false));
        v.vitals = None;
        assert_eq!(
            hud(&v, Camera::Follow).snack,
            None,
            "out of play, nothing to eat"
        );
        v.vitals = Some(peckish);
        v.me = Some(avatar(1, Role::Seeker, Status::Active));
        let h = hud(&v, Camera::Follow);
        assert_eq!(h.snack, snack(0, false), "a seeker eats too");
        assert!(h.meters.is_some(), "and watches its meters");
    }

    #[test]
    fn anyone_in_play_with_a_weapon_sees_it_and_a_downed_player_its_countdown() {
        let roster = [member(2, Control::Bot, Link::Online)];
        let pistol = Arms {
            weapon: Weapon::Pistol,
            ammo: 4,
        };
        for role in [Role::Seeker, Role::Hider] {
            let me = avatar(1, role, Status::Active);
            let mut v = view(&roster, SEEKING, Some(me), Vec::new());
            assert_eq!(hud(&v, Camera::Follow).arms, None, "{role:?} unarmed");
            v.arms = Some(pistol);
            assert_eq!(hud(&v, Camera::Follow).arms, Some(pistol), "{role:?}");
        }
        let held = |weapon, ammo| quiver(Arms { weapon, ammo });
        assert_eq!(held(Weapon::Pistol, 4), "Squirter: 4 squirts");
        assert_eq!(held(Weapon::Rifle, 1), "Water blaster: 1 squirt");
        assert_eq!(held(Weapon::Bow, 3), "Pump squirter: 3 squirts");
        assert_eq!(held(Weapon::Bow, 1), "Pump squirter: 1 squirt");
        assert_eq!(held(Weapon::Daggers, 2), "Water balloons: 2 left");
        assert_eq!(held(Weapon::MachineGun, 200), "Soaker: 20 s");
        assert_eq!(held(Weapon::MachineGun, 130), "Soaker: 13 s");
        assert_eq!(held(Weapon::MachineGun, 1), "Soaker: 1 s", "rounds up");

        let me = avatar(1, Role::Seeker, Status::Down { until: Tick(300) });
        let mut v = view(&roster, SEEKING, Some(me), Vec::new());
        v.down_left = Some(6.2);
        let h = hud(&v, Camera::Follow);
        assert_eq!(h.role, "You're down: 7s");
        assert_eq!(Camera::Follow.resolve(&v), Camera::Follow, "still playing");
        assert_eq!(downed("Bo", "Al"), "Al soaked Bo: down for 10s");
    }

    #[test]
    fn a_hider_sees_its_potion_and_the_seconds_it_has_left() {
        let roster = [member(2, Control::Bot, Link::Online)];
        let me = avatar(1, Role::Hider, Status::Active);
        let mut v = view(&roster, SEEKING, Some(me), Vec::new());
        v.vitals = Some(game::Vitals::FULL);
        assert_eq!(hud(&v, Camera::Follow).potion, None);
        v.vitals = Some(game::Vitals {
            effect: Some(game::rules::Effect {
                potion: Potion::Veil,
                left: 41,
            }),
            ..game::Vitals::FULL
        });
        let p = hud(&v, Camera::Follow).potion.expect("shown");
        assert_eq!((p.name, p.seconds), ("Veiled", 3), "2.05 s rounds up");
    }

    #[test]
    fn a_living_hider_sees_its_meters_and_a_danger_countdown() {
        let roster = [member(2, Control::Bot, Link::Online)];
        let me = avatar(1, Role::Hider, Status::Active);
        let mut v = view(&roster, SEEKING, Some(me), Vec::new());
        v.vitals = Some(game::Vitals {
            food: 0.2,
            water: 0.505,
            danger: 0,
            chew: 0.0,
            effect: None,
            wounds: 0,
        });
        let h = hud(&v, Camera::Follow);
        assert_eq!(
            h.meters,
            Some(Meters {
                food: 20,
                water: 51,
                hungry: true,
                thirsty: false,
            })
        );
        assert_eq!(h.danger, None, "safe");

        v.threat = Some(Threat {
            cause: Cause::Zone,
            harm: 1,
        });
        v.vitals = v.vitals.map(|x| game::Vitals { danger: 70, ..x });
        let d = hud(&v, Camera::Follow).danger.expect("in the zone");
        assert_eq!((d.seconds, d.title), (7, "Danger zone"), "6.5 s rounds up");
        v.threat = Some(Threat {
            cause: Cause::Fire,
            harm: 8,
        });
        let d = hud(&v, Camera::Follow).danger.expect("in the fire");
        assert_eq!((d.seconds, d.title), (1, "Fire"), "a fire kills sooner");

        let mut v = view(&roster, SEEKING, Some(me), Vec::new());
        v.me = Some(AvatarView {
            status: Status::Died(Cause::Zone),
            ..me
        });
        let h = hud(&v, Camera::Follow);
        assert_eq!(h.role, "Lost to the zone, spectating");
        assert_eq!((h.meters, h.danger), (None, None));
        assert_eq!(death("Ada", Cause::Thirst), "Ada died of thirst");
    }

    #[test]
    fn sydney_alone_owes_a_map_credit() {
        for kind in SceneKind::ALL {
            let credit = map_credit(kind);
            let owed = credit.is_some_and(|c| c.contains("OpenStreetMap"));
            assert_eq!(owed, kind == SceneKind::Sydney, "{kind:?}");
        }
    }

    #[test]
    fn the_players_stepper_keeps_two_to_the_scenes_seats() {
        let c = |players| LobbyConfig {
            players,
            scene: Some(SceneKind::Warfront),
            ..LobbyConfig::default()
        };
        assert_eq!(players_stepped(c(2), false), None);
        assert_eq!(players_stepped(c(2), true), Some(c(3)));
        assert_eq!(players_stepped(c(MAX_BOTS + 1), true), None);
        let river = |players| LobbyConfig {
            scene: Some(SceneKind::River),
            ..c(players)
        };
        assert_eq!(
            players_stepped(river(MAX_BOTS + 1), true),
            Some(river(MAX_BOTS + 2))
        );
        assert_eq!(players_stepped(river(MAX_BIG_BOTS + 1), true), None);
        assert_eq!(
            fitted(LobbyConfig {
                scene: Some(SceneKind::Warfront),
                ..river(MAX_BIG_BOTS + 1)
            })
            .players,
            MAX_BOTS + 1
        );
        assert_eq!(fitted(river(5)).players, 5);
        let royale = |scene, players| LobbyConfig {
            scene,
            mode: Mode::Royale,
            ..c(players)
        };
        assert_eq!(
            players_stepped(royale(None, MAX_BOTS + 1), true),
            Some(royale(None, MAX_BOTS + 2)),
            "a royale on no chosen scene plays the island"
        );
        assert_eq!(
            fitted(LobbyConfig {
                mode: Mode::Classic,
                ..royale(None, MAX_BIG_BOTS + 1)
            })
            .players,
            MAX_BOTS + 1,
            "leaving the royale for a random scene seats fewer"
        );
    }

    #[test]
    fn the_split_says_how_the_room_will_pick_sides() {
        let c = |players, mode, scene| LobbyConfig {
            players,
            mode,
            scene,
            ..LobbyConfig::default()
        };
        let park = Some(SceneKind::Park);
        assert_eq!(
            split(c(4, Mode::Classic, park)),
            "4 players · 1 seeker, picked at random"
        );
        assert_eq!(
            split(c(18, Mode::Zombie, Some(SceneKind::River))),
            "18 players · 3 seekers, picked at random"
        );
        assert_eq!(
            split(c(2, Mode::Classic, Some(SceneKind::River))),
            "2 players · 1 seeker, picked at random"
        );
        assert_eq!(
            split(c(18, Mode::Classic, None)),
            "18 players · 1–3 seekers, picked at random"
        );
        assert_eq!(
            split(c(5, Mode::Warfront, park)),
            "5 players · 3 red against 2 blue"
        );
        assert_eq!(
            split(c(6, Mode::Arena, park)),
            "6 players · everyone for themselves"
        );
        assert_eq!(players_label(1, 4), "Players (1/4)");
    }

    #[test]
    fn the_balance_slider_snaps_to_fives_and_names_the_favoured_side() {
        let c = LobbyConfig::default();
        assert_eq!(balanced(c, 32.0).balance, 30);
        assert_eq!(balanced(c, -33.0).balance, -35);
        assert_eq!(balanced(c, 400.0).balance, 100);
        assert_eq!(balanced(c, -1e9).balance, -100);
        assert_eq!(balanced(c, f64::NAN).balance, 0, "a junk value is even");
        assert_eq!(balance_label(0), "Even");
        assert_eq!(balance_label(30), "Seekers +30%");
        assert_eq!(balance_label(-100), "Hiders +100%");
    }

    #[test]
    fn roster_lines_tag_you_the_host_and_bots() {
        let m = member(1, Control::Human, Link::Online);
        assert_eq!(
            roster_line(&m, PlayerId(1), Some(PlayerId(1))),
            "p1 (you, host)"
        );
        let b = member(3, Control::Bot, Link::Online);
        assert_eq!(roster_line(&b, PlayerId(1), Some(PlayerId(1))), "p3 (bot)");
        let plain = member(2, Control::Human, Link::Online);
        assert_eq!(roster_line(&plain, PlayerId(1), None), "p2");
    }
}
