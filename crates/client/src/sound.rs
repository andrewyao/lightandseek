//! What the player hears: cues read from events and from frame-to-frame
//! changes in your own avatar, and each cue's sound as a table of tones the
//! wasm shell synthesizes.

use game::rules::Vitals;
use game::{Body, Event, Phase, PlayerId, Role, Status, Vec2, ViewState};

use crate::ui::Camera;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Triangle,
    Square,
    Saw,
    Noise,
}

/// One synthesized voice: a linear attack to `gain`, then an exponential
/// fall to silence at `at_s + dur_s`, gliding from `from_hz` to `to_hz`.
/// Noise ignores the pitch.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Tone {
    pub wave: Wave,
    pub from_hz: f32,
    pub to_hz: f32,
    pub at_s: f32,
    pub attack_s: f32,
    pub dur_s: f32,
    pub gain: f32,
    pub lowpass_hz: Option<f32>,
}

const fn tone(wave: Wave, from_hz: f32, to_hz: f32, at_s: f32, dur_s: f32, gain: f32) -> Tone {
    Tone {
        wave,
        from_hz,
        to_hz,
        at_s,
        attack_s: 0.005,
        dur_s,
        gain,
        lowpass_hz: None,
    }
}

impl Tone {
    pub const fn lowpass(self, hz: f32) -> Tone {
        Tone {
            lowpass_hz: Some(hz),
            ..self
        }
    }

    pub const fn attack(self, s: f32) -> Tone {
        Tone {
            attack_s: s,
            ..self
        }
    }
}

/// Something to hear. `near` is 1 at the listener and falls with distance.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Cue {
    Jump,
    Land,
    Chomp,
    Swallow,
    Drink,
    Shot {
        near: f32,
    },
    /// A hit lands on someone else.
    Hit {
        near: f32,
    },
    /// A hit lands on you.
    Hurt,
    /// Someone else is caught.
    Capture {
        near: f32,
    },
    /// You are caught, or out.
    Caught,
    Thaw {
        near: f32,
    },
    RoundStart,
    Win,
    Lose,
}

use Wave::{Noise, Saw, Sine, Square, Triangle};

const JUMP: &[Tone] = &[
    tone(Square, 220.0, 440.0, 0.0, 0.12, 0.10).lowpass(1800.0),
    tone(Sine, 440.0, 880.0, 0.0, 0.10, 0.08),
];
const LAND: &[Tone] = &[
    tone(Noise, 0.0, 0.0, 0.0, 0.08, 0.25).lowpass(400.0),
    tone(Sine, 110.0, 60.0, 0.0, 0.09, 0.20),
];
const CHOMP: &[Tone] = &[
    tone(Noise, 0.0, 0.0, 0.0, 0.05, 0.22).lowpass(900.0),
    tone(Square, 160.0, 90.0, 0.0, 0.05, 0.06).lowpass(600.0),
];
const SWALLOW: &[Tone] = &[
    tone(Sine, 300.0, 120.0, 0.0, 0.18, 0.20),
    tone(Sine, 520.0, 780.0, 0.16, 0.12, 0.10),
];
const DRINK: &[Tone] = &[
    tone(Sine, 350.0, 750.0, 0.0, 0.09, 0.18),
    tone(Sine, 600.0, 900.0, 0.05, 0.06, 0.07),
];
const SHOT: &[Tone] = &[
    tone(Noise, 0.0, 0.0, 0.0, 0.25, 0.40).lowpass(2500.0),
    tone(Square, 180.0, 50.0, 0.0, 0.20, 0.18).lowpass(1200.0),
];
const HIT: &[Tone] = &[
    tone(Triangle, 880.0, 660.0, 0.0, 0.12, 0.20),
    tone(Noise, 0.0, 0.0, 0.0, 0.04, 0.15).lowpass(3000.0),
];
const HURT: &[Tone] = &[
    tone(Saw, 200.0, 70.0, 0.0, 0.35, 0.20).lowpass(900.0),
    tone(Noise, 0.0, 0.0, 0.0, 0.15, 0.30).lowpass(600.0),
];
const CAPTURE: &[Tone] = &[
    tone(Triangle, 660.0, 660.0, 0.0, 0.10, 0.20),
    tone(Triangle, 990.0, 990.0, 0.08, 0.16, 0.20),
];
const CAUGHT: &[Tone] = &[
    tone(Triangle, 440.0, 392.0, 0.0, 0.25, 0.22).lowpass(2000.0),
    tone(Triangle, 330.0, 294.0, 0.22, 0.45, 0.22).lowpass(1500.0),
];
const THAW: &[Tone] = &[
    tone(Sine, 523.0, 523.0, 0.0, 0.15, 0.14),
    tone(Sine, 659.0, 659.0, 0.06, 0.15, 0.14),
    tone(Sine, 784.0, 784.0, 0.12, 0.30, 0.14),
];
const ROUND_START: &[Tone] = &[
    tone(Triangle, 392.0, 392.0, 0.0, 0.12, 0.18),
    tone(Triangle, 392.0, 392.0, 0.25, 0.12, 0.18),
    tone(Triangle, 784.0, 784.0, 0.50, 0.40, 0.22),
];
const WIN: &[Tone] = &[
    tone(Triangle, 523.0, 523.0, 0.0, 0.15, 0.20),
    tone(Triangle, 659.0, 659.0, 0.12, 0.15, 0.20),
    tone(Triangle, 784.0, 784.0, 0.24, 0.15, 0.20),
    tone(Triangle, 1047.0, 1047.0, 0.36, 0.70, 0.22),
    tone(Sine, 262.0, 262.0, 0.36, 0.80, 0.20),
];
const LOSE: &[Tone] = &[
    tone(Triangle, 392.0, 392.0, 0.0, 0.25, 0.20).lowpass(1500.0),
    tone(Triangle, 370.0, 370.0, 0.25, 0.25, 0.20).lowpass(1500.0),
    tone(Triangle, 349.0, 349.0, 0.50, 0.25, 0.20).lowpass(1500.0),
    tone(Triangle, 330.0, 300.0, 0.75, 0.80, 0.22).lowpass(1200.0),
];

impl Cue {
    pub fn patch(self) -> &'static [Tone] {
        match self {
            Cue::Jump => JUMP,
            Cue::Land => LAND,
            Cue::Chomp => CHOMP,
            Cue::Swallow => SWALLOW,
            Cue::Drink => DRINK,
            Cue::Shot { .. } => SHOT,
            Cue::Hit { .. } => HIT,
            Cue::Hurt => HURT,
            Cue::Capture { .. } => CAPTURE,
            Cue::Caught => CAUGHT,
            Cue::Thaw { .. } => THAW,
            Cue::RoundStart => ROUND_START,
            Cue::Win => WIN,
            Cue::Lose => LOSE,
        }
    }

    /// Scales every tone of the patch.
    pub fn level(self) -> f32 {
        match self {
            Cue::Shot { near } | Cue::Hit { near } | Cue::Capture { near } | Cue::Thaw { near } => {
                near
            }
            _ => 1.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Cue::Jump => "jump",
            Cue::Land => "land",
            Cue::Chomp => "chomp",
            Cue::Swallow => "swallow",
            Cue::Drink => "drink",
            Cue::Shot { .. } => "shot",
            Cue::Hit { .. } => "hit",
            Cue::Hurt => "hurt",
            Cue::Capture { .. } => "capture",
            Cue::Caught => "caught",
            Cue::Thaw { .. } => "thaw",
            Cue::RoundStart => "round-start",
            Cue::Win => "win",
            Cue::Lose => "lose",
        }
    }
}

/// Beyond this many metres a sound is not heard.
pub const EARSHOT: f32 = 60.0;
/// The distance at which a sound is half as loud as at the listener.
const HALF_AT: f32 = 8.0;

/// How loud a sound `d` metres away is, or `None` out of earshot.
pub fn near(d: f32) -> Option<f32> {
    (d < EARSHOT).then(|| 1.0 / (1.0 + d.max(0.0) / HALF_AT))
}

/// Where you hear from: your avatar, or the one the camera watches.
pub fn listener(view: &ViewState<'_>, camera: Camera) -> Option<Vec2> {
    match camera {
        Camera::Follow => view.me.map(|m| m.body.pos),
        Camera::Spectate(id) => position(view, id),
    }
}

fn position(view: &ViewState<'_>, id: PlayerId) -> Option<Vec2> {
    view.me
        .iter()
        .chain(&view.others)
        .find(|a| a.id == id)
        .map(|a| a.body.pos)
}

/// How loud something happening at `id` is at `at`.
fn near_to(view: &ViewState<'_>, at: Option<Vec2>, id: PlayerId) -> Option<f32> {
    near(at?.distance(position(view, id)?))
}

/// A shot from someone the listener cannot place is still heard, faintly.
const UNPLACED_SHOT: f32 = 0.15;

/// The cue for a room event, heard at `at`.
pub fn event(view: &ViewState<'_>, at: Option<Vec2>, e: &Event) -> Option<Cue> {
    let you = view.you;
    match *e {
        Event::RoundStart => Some(Cue::RoundStart),
        Event::RoundEnd { winner, champion } => {
            let me = view.me?;
            let won = if view.config.mode.free_for_all() {
                champion == Some(you)
            } else {
                me.role == winner
            };
            Some(if won { Cue::Win } else { Cue::Lose })
        }
        Event::Shot { by } if by == you => Some(Cue::Shot { near: 1.0 }),
        Event::Shot { by } => match (at, position(view, by)) {
            (Some(at), Some(p)) => near(at.distance(p)).map(|near| Cue::Shot { near }),
            _ => Some(Cue::Shot {
                near: UNPLACED_SHOT,
            }),
        },
        Event::Caught { hider, .. } | Event::Died { hider, .. } if hider == you => {
            Some(Cue::Caught)
        }
        Event::Caught { by, .. } if by == you => Some(Cue::Capture { near: 1.0 }),
        Event::Caught { hider, .. } => near_to(view, at, hider).map(|near| Cue::Capture { near }),
        Event::Downed { player, .. } | Event::Wounded { player, .. } if player == you => {
            Some(Cue::Hurt)
        }
        Event::Downed { by, .. } | Event::Wounded { by, .. } if by == you => {
            Some(Cue::Hit { near: 1.0 })
        }
        Event::Downed { player, .. } | Event::Wounded { player, .. } => {
            near_to(view, at, player).map(|near| Cue::Hit { near })
        }
        Event::Thawed { hider, by } if hider == you || by == you => Some(Cue::Thaw { near: 1.0 }),
        Event::Thawed { hider, .. } => near_to(view, at, hider).map(|near| Cue::Thaw { near }),
        Event::Died { .. }
        | Event::Roster
        | Event::Refused(_)
        | Event::Replaced
        | Event::Notice(_) => None,
    }
}

/// Upward speed that means a jump (or a pad) just launched you.
const LAUNCH_VY: f32 = 2.0;
/// Downward speed that a landing must stop to thud; stepping off a curb
/// falls slower.
const THUD_VY: f32 = -4.5;
/// A meter that rose this long ago still counts as rising: vitals change
/// once per server frame, not every draw.
const STILL_MS: f64 = 300.0;
const GULP_MS: f64 = 450.0;
const CHOMP_MS: f64 = 280.0;
/// A meter that jumps more than this in one frame was reset, not eaten or
/// drunk.
const RESET: f32 = 0.3;

#[derive(Copy, Clone, Debug)]
struct Sample {
    id: PlayerId,
    role: Role,
    status: Status,
    phase: std::mem::Discriminant<Phase>,
    body: Body,
    vitals: Option<Vitals>,
}

/// What changed in your own avatar from one draw to the next.
#[derive(Clone, Debug, Default)]
pub struct Ears {
    last: Option<Sample>,
    drank_ms: Option<f64>,
    gulp_ms: Option<f64>,
    chewed_ms: Option<f64>,
    chomp_ms: Option<f64>,
}

fn since(t: Option<f64>, now: f64) -> f64 {
    t.map_or(f64::INFINITY, |t| now - t)
}

impl Ears {
    /// Cues from your avatar since the last call. Only your own avatar is
    /// heard this way; a change of avatar, role, status, or phase starts
    /// over silently.
    pub fn hear(&mut self, view: &ViewState<'_>, now_ms: f64) -> Vec<Cue> {
        let Some(me) = view.me else {
            *self = Ears::default();
            return Vec::new();
        };
        let now = Sample {
            id: me.id,
            role: me.role,
            status: me.status,
            phase: std::mem::discriminant(&view.phase),
            body: me.body,
            vitals: view.vitals,
        };
        let last = self.last.replace(now);
        let Some(last) = last.filter(|l| {
            (l.id, l.role, l.status, l.phase) == (now.id, now.role, now.status, now.phase)
        }) else {
            *self = Ears {
                last: Some(now),
                ..Ears::default()
            };
            return Vec::new();
        };
        let mut cues = Vec::new();
        if last.body.vy <= LAUNCH_VY && now.body.vy > LAUNCH_VY {
            cues.push(Cue::Jump);
        }
        if last.body.vy < THUD_VY && now.body.vy > THUD_VY / 2.0 {
            cues.push(Cue::Land);
        }
        if let (Some(a), Some(b)) = (last.vitals, now.vitals) {
            let rose = |from: f32, to: f32| to > from && to - from < RESET;
            if rose(a.water, b.water) {
                self.drank_ms = Some(now_ms);
            }
            if since(self.drank_ms, now_ms) <= STILL_MS && since(self.gulp_ms, now_ms) >= GULP_MS {
                self.gulp_ms = Some(now_ms);
                cues.push(Cue::Drink);
            }
            if b.chew > a.chew {
                self.chewed_ms = Some(now_ms);
            }
            if since(self.chewed_ms, now_ms) <= STILL_MS && since(self.chomp_ms, now_ms) >= CHOMP_MS
            {
                self.chomp_ms = Some(now_ms);
                cues.push(Cue::Chomp);
            }
            if a.chew > 0.0 && b.food > a.food {
                self.chewed_ms = None;
                cues.push(Cue::Swallow);
            }
        }
        cues
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use game::physics::{GRAVITY, JUMP_APEX, launch_speed};
    use game::{AvatarView, Control, Costume, LobbyConfig, Mode, Tick};

    use super::*;

    pub(crate) const SEEKING: Phase = Phase::Seeking { until: Tick(9999) };

    pub(crate) fn avatar(id: u32, role: Role, x: f32) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos: Vec2::new(x, 0.0),
                ..Body::default()
            },
            role,
            status: Status::Active,
            control: Control::Human,
            armed: None,
            costume: Costume::Person,
            district: None,
        }
    }

    pub(crate) fn view(
        phase: Phase,
        me: Option<AvatarView>,
        others: Vec<AvatarView>,
    ) -> ViewState<'static> {
        ViewState {
            you: PlayerId(1),
            host: Some(PlayerId(1)),
            config: LobbyConfig::default(),
            roster: &[],
            phase,
            world: None,
            seeker: Some(PlayerId(2)),
            me,
            others,
            hiders_left: 1,
            seconds_left: 100.0,
            zone: None,
            food: Vec::new(),
            flasks: Vec::new(),
            racks: Vec::new(),
            arms: None,
            flights: Vec::new(),
            down_left: None,
            vitals: Some(Vitals::FULL),
            threat: None,
            hazard: None,
            tuning: game::rules::Tuning::default(),
        }
    }

    fn me_at(y: f32, vy: f32) -> ViewState<'static> {
        let mut me = avatar(1, Role::Hider, 0.0);
        me.body.y = y;
        me.body.vy = vy;
        view(SEEKING, Some(me), Vec::new())
    }

    /// A jump's vertical motion as physics runs it, one 50 ms step at a
    /// time, drawn three times a step.
    fn jump_heights() -> Vec<(f32, f32)> {
        let dt = 0.05;
        let (mut y, mut vy) = (0.0f32, launch_speed(JUMP_APEX));
        let mut out = vec![(0.0, 0.0); 3];
        loop {
            y += vy * dt - 0.5 * GRAVITY * dt * dt;
            vy -= GRAVITY * dt;
            if y <= 0.0 {
                break;
            }
            out.extend([(y, vy); 3]);
        }
        out.extend([(0.0, 0.0); 6]);
        out
    }

    fn hear_all(ears: &mut Ears, frames: impl IntoIterator<Item = ViewState<'static>>) -> Vec<Cue> {
        let mut out = Vec::new();
        for (i, v) in frames.into_iter().enumerate() {
            out.extend(ears.hear(&v, i as f64 * 16.0));
        }
        out
    }

    #[test]
    fn a_jump_is_heard_once_on_takeoff_and_once_on_landing() {
        let mut ears = Ears::default();
        let frames = jump_heights().into_iter().map(|(y, vy)| me_at(y, vy));
        assert_eq!(hear_all(&mut ears, frames), vec![Cue::Jump, Cue::Land]);
        let twice = jump_heights().into_iter().chain(jump_heights());
        let frames = twice.map(|(y, vy)| me_at(y, vy));
        assert_eq!(
            hear_all(&mut Ears::default(), frames),
            vec![Cue::Jump, Cue::Land, Cue::Jump, Cue::Land]
        );
    }

    #[test]
    fn stepping_off_a_curb_does_not_thud() {
        let curb = 0.25f32;
        let dt = 0.05;
        let (mut y, mut vy) = (curb, 0.0f32);
        let mut frames = vec![me_at(curb, 0.0)];
        while y > 0.0 {
            y += vy * dt - 0.5 * GRAVITY * dt * dt;
            vy -= GRAVITY * dt;
            frames.push(me_at(y.max(0.0), if y > 0.0 { vy } else { 0.0 }));
        }
        assert_eq!(hear_all(&mut Ears::default(), frames), vec![]);
    }

    #[test]
    fn a_spectator_hears_no_one_elses_jumps() {
        let mut flier = avatar(3, Role::Hider, 0.0);
        let frames = jump_heights().into_iter().map(|(y, vy)| {
            flier.body.y = y;
            flier.body.vy = vy;
            view(SEEKING, None, vec![flier])
        });
        assert_eq!(hear_all(&mut Ears::default(), frames), vec![]);
        let mut caught = avatar(1, Role::Hider, 0.0);
        caught.status = Status::Caught;
        let frames = jump_heights().into_iter().map(|(y, vy)| {
            flier.body.y = y;
            flier.body.vy = vy;
            view(SEEKING, Some(caught), vec![flier])
        });
        assert_eq!(hear_all(&mut Ears::default(), frames), vec![]);
    }

    #[test]
    fn a_new_avatar_or_phase_mid_air_is_not_a_jump() {
        let mut ears = Ears::default();
        ears.hear(&me_at(0.0, 0.0), 0.0);
        let mut other = avatar(7, Role::Hider, 0.0);
        other.body.vy = 6.0;
        let v = view(SEEKING, Some(other), Vec::new());
        assert_eq!(ears.hear(&v, 16.0), vec![]);
        let mut ears = Ears::default();
        ears.hear(&me_at(0.0, 0.0), 0.0);
        let mut v = me_at(0.5, 6.0);
        v.phase = Phase::Hiding { until: Tick(5) };
        assert_eq!(ears.hear(&v, 16.0), vec![]);
    }

    fn with_vitals(vitals: Vitals) -> ViewState<'static> {
        let mut v = me_at(0.0, 0.0);
        v.vitals = Some(vitals);
        v
    }

    #[test]
    fn drinking_gulps_on_a_cadence_and_stops_when_the_water_does() {
        let mut ears = Ears::default();
        let mut gulps = Vec::new();
        let mut water = 0.5f32;
        for frame in 0..=400 {
            let t = f64::from(frame) * 8.0;
            let server_step = frame % 6 == 0;
            if server_step && t < 2000.0 {
                water += 1.0 / 40.0;
            }
            let v = with_vitals(Vitals {
                water,
                ..Vitals::FULL
            });
            if ears.hear(&v, t).contains(&Cue::Drink) {
                gulps.push(t);
            }
        }
        assert_eq!(gulps.len(), 5, "{gulps:?}");
        assert!(gulps.windows(2).all(|w| w[1] - w[0] >= GULP_MS));
        assert!(gulps.iter().all(|&t| t < 2000.0 + STILL_MS));
    }

    #[test]
    fn a_full_flask_of_water_on_respawn_is_not_a_gulp() {
        let mut ears = Ears::default();
        ears.hear(
            &with_vitals(Vitals {
                water: 0.2,
                ..Vitals::FULL
            }),
            0.0,
        );
        assert_eq!(ears.hear(&with_vitals(Vitals::FULL), 16.0), vec![]);
    }

    #[test]
    fn eating_chomps_while_chewing_then_swallows_once() {
        let mut ears = Ears::default();
        let mut cues = Vec::new();
        let food = 0.4;
        for step in 0..=10u8 {
            let t = f64::from(step) * 50.0;
            let (chew, food) = if step < 10 {
                (f32::from(step) / 10.0, food)
            } else {
                (0.0, food + 0.25)
            };
            let v = with_vitals(Vitals {
                food,
                chew,
                ..Vitals::FULL
            });
            cues.extend(ears.hear(&v, t));
        }
        assert_eq!(
            cues,
            vec![Cue::Chomp, Cue::Chomp, Cue::Swallow],
            "chomps at 50 and 350 ms, then the swallow"
        );
    }

    #[test]
    fn food_that_rises_without_chewing_is_not_a_swallow() {
        let mut ears = Ears::default();
        ears.hear(
            &with_vitals(Vitals {
                food: 0.4,
                ..Vitals::FULL
            }),
            0.0,
        );
        let more = Vitals {
            food: 0.6,
            ..Vitals::FULL
        };
        assert_eq!(ears.hear(&with_vitals(more), 16.0), vec![]);
    }

    fn level(c: Option<Cue>) -> f32 {
        c.map_or(0.0, Cue::level)
    }

    #[test]
    fn a_far_shot_is_quieter_than_a_near_one_and_your_own_is_loudest() {
        let me = avatar(1, Role::Hider, 0.0);
        let others = vec![avatar(2, Role::Seeker, 3.0), avatar(3, Role::Seeker, 40.0)];
        let v = view(SEEKING, Some(me), others);
        let at = listener(&v, Camera::Follow);
        let shot = |by| event(&v, at, &Event::Shot { by: PlayerId(by) });
        let (own, close, far) = (level(shot(1)), level(shot(2)), level(shot(3)));
        assert_eq!(own, 1.0);
        assert!(
            own > close && close > far && far > 0.0,
            "{own} {close} {far}"
        );
        let beyond = vec![avatar(2, Role::Seeker, EARSHOT + 1.0)];
        let v = view(SEEKING, Some(me), beyond);
        let at = listener(&v, Camera::Follow);
        assert_eq!(event(&v, at, &Event::Shot { by: PlayerId(2) }), None);
    }

    #[test]
    fn a_spectator_hears_from_the_avatar_it_watches() {
        let others = vec![avatar(2, Role::Seeker, 50.0), avatar(3, Role::Hider, 51.0)];
        let v = view(SEEKING, None, others);
        let watching = listener(&v, Camera::Spectate(PlayerId(3)));
        let e = Event::Caught {
            hider: PlayerId(3),
            by: PlayerId(2),
        };
        assert_eq!(event(&v, watching, &e), Some(Cue::Capture { near: 1.0 }));
    }

    #[test]
    fn catches_and_hits_name_who_they_happened_to() {
        let v = view(SEEKING, Some(avatar(1, Role::Hider, 0.0)), Vec::new());
        let at = listener(&v, Camera::Follow);
        let (you, them) = (PlayerId(1), PlayerId(2));
        let hear = |e| event(&v, at, &e);
        assert_eq!(
            hear(Event::Caught {
                hider: you,
                by: them
            }),
            Some(Cue::Caught)
        );
        assert_eq!(
            hear(Event::Caught {
                hider: them,
                by: you
            }),
            Some(Cue::Capture { near: 1.0 })
        );
        assert_eq!(
            hear(Event::Downed {
                player: you,
                by: them
            }),
            Some(Cue::Hurt)
        );
        assert_eq!(
            hear(Event::Wounded {
                player: them,
                by: you,
                left: 1
            }),
            Some(Cue::Hit { near: 1.0 })
        );
    }

    #[test]
    fn the_round_end_is_a_win_or_a_loss_for_you() {
        let results = Phase::Results {
            until: Tick(9),
            winner: Role::Hider,
            champion: None,
        };
        let end = |winner, champion| Event::RoundEnd { winner, champion };
        let hider = view(results, Some(avatar(1, Role::Hider, 0.0)), Vec::new());
        assert_eq!(event(&hider, None, &end(Role::Hider, None)), Some(Cue::Win));
        assert_eq!(
            event(&hider, None, &end(Role::Seeker, None)),
            Some(Cue::Lose)
        );
        let mut arena = view(results, Some(avatar(1, Role::Hider, 0.0)), Vec::new());
        arena.config.mode = Mode::Arena;
        let champ = |id| end(Role::Hider, Some(PlayerId(id)));
        assert_eq!(event(&arena, None, &champ(1)), Some(Cue::Win));
        assert_eq!(event(&arena, None, &champ(2)), Some(Cue::Lose));
        let watcher = view(results, None, Vec::new());
        assert_eq!(event(&watcher, None, &end(Role::Hider, None)), None);
    }

    #[test]
    fn every_patch_makes_a_sound() {
        let all = [
            Cue::Jump,
            Cue::Land,
            Cue::Chomp,
            Cue::Swallow,
            Cue::Drink,
            Cue::Shot { near: 1.0 },
            Cue::Hit { near: 1.0 },
            Cue::Hurt,
            Cue::Capture { near: 1.0 },
            Cue::Caught,
            Cue::Thaw { near: 1.0 },
            Cue::RoundStart,
            Cue::Win,
            Cue::Lose,
        ];
        for c in all {
            assert!(!c.patch().is_empty(), "{}", c.name());
            for t in c.patch() {
                assert!(
                    t.gain > 0.0 && t.gain <= 0.5 && t.dur_s > t.attack_s,
                    "{}",
                    c.name()
                );
                assert!(t.wave == Wave::Noise || t.from_hz > 0.0 && t.to_hz > 0.0);
            }
        }
    }
}
