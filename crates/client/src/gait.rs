//! Each player's walk cycle, read off how their avatar actually moves, so
//! the figure's limbs keep pace with its feet.

use std::collections::{BTreeMap, BTreeSet};

use game::{AvatarView, Busy, Mode, PlayerId, Status, Vec2};
use glam::Vec3;
use lightrender::figure::{Hands, Pose, Reach, cycles_per_metre};

use crate::archery::Draws;
use crate::draw::character;

/// Frames further apart than this (a backgrounded tab) re-anchor the gait
/// instead of reading a speed off the gap.
const MAX_GAP_MS: f64 = 100.0;
/// Further than this between frames is a respawn, not a step.
const TELEPORT: f32 = 1.5;
/// Speed smoothing, applied twice. Your own avatar moves in 50 ms jumps, so
/// this spans a couple of them, and the second pass irons out the ripple
/// the first leaves.
const SMOOTH_MS: f64 = 100.0;
/// How quickly a figure tucks on take-off and unfolds on landing.
const AIR_MS: f64 = 70.0;
/// How long toppling to the ground, or getting back up, takes.
const FALL_MS: f64 = 450.0;
/// How long getting down into a squat or a seat, or up out of it, takes.
const SETTLE_MS: f64 = 200.0;
/// Slower than this, in m/s, is standing still enough to eat or drink.
const STILL: f32 = 0.5;
/// Seconds into a meal when the food leaves the ground, and when it
/// reaches the mouth. The smallest dish is gone after half a second.
const PICK_UP: [f32; 2] = [0.15, 0.35];
/// Seconds one bite takes, and one scoop of water.
const BITE_SECS: f32 = 0.5;
const SCOOP_SECS: f32 = 0.8;
/// How far a seated figure is let down past its deepest crouch, in leg
/// lengths.
const SEAT_DROP: f32 = 0.25;

/// How a figure holds its whole body while it stays in one place.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Stance {
    Stand,
    Sit,
    Drink,
    Eat,
    /// Under an umbrella, drifting down.
    Glide,
}

#[derive(Copy, Clone, Debug)]
struct Gait {
    pos: Vec2,
    at_ms: f64,
    /// Metres per second, smoothed once.
    rough: f32,
    /// Metres per second, smoothed twice.
    speed: f32,
    /// Through the stride, in [0, 1).
    phase: f32,
    /// Eases toward 1 while airborne and 0 on the ground.
    air: f32,
    /// Seconds since the gait began: breathing and the airborne loop.
    clock: f32,
    /// How far through toppling over, in [0, 1], at an even pace.
    fall: f32,
    /// What it is getting into, holding, or getting up out of.
    stance: Stance,
    /// What it should be doing now. Unlike `stance` while it gets up.
    wanted: Stance,
    /// How far into `stance` it is, in [0, 1], at an even pace.
    settle: f32,
    /// Seconds since it began `stance`.
    held: f32,
}

impl Gait {
    fn at(pos: Vec2, at_ms: f64) -> Gait {
        Gait {
            pos,
            at_ms,
            rough: 0.0,
            speed: 0.0,
            phase: 0.0,
            air: 0.0,
            clock: 0.0,
            fall: 0.0,
            stance: Stance::Stand,
            wanted: Stance::Stand,
            settle: 0.0,
            held: 0.0,
        }
    }

    /// The stance `a` should be in, at the speed this gait has it moving.
    /// Animals keep to their feet. A drink lasts a whole scoop, since a
    /// nearly full meter fills in a few ticks.
    fn stance_of(&self, a: &AvatarView, mode: Mode) -> Stance {
        if !character(a.id, a.costume).has_hands() {
            Stance::Stand
        } else if a.status.seated(mode) {
            Stance::Sit
        } else if a.body.glide {
            Stance::Glide
        } else if a.status != Status::Active || a.body.vy != 0.0 || self.speed > STILL {
            Stance::Stand
        } else {
            match a.busy {
                Some(Busy::Drinking) => Stance::Drink,
                Some(Busy::Eating { .. }) => Stance::Eat,
                None if self.wanted == Stance::Drink && self.held < SCOOP_SECS => Stance::Drink,
                None => Stance::Stand,
            }
        }
    }

    /// Eases toward `wanted`, getting up out of one stance before getting
    /// down into another.
    fn settle(&mut self, wanted: Stance, dt_ms: f64) {
        self.wanted = wanted;
        let by = (dt_ms / SETTLE_MS) as f32;
        if self.stance != wanted {
            self.settle = (self.settle - by).max(0.0);
            if self.settle > 0.0 {
                return;
            }
            self.stance = wanted;
            self.held = 0.0;
        }
        self.settle = (self.settle + by).min(1.0);
        self.held += (dt_ms / 1000.0) as f32;
    }

    /// How far the food has come from the ground to the mouth.
    fn lift(&self) -> f32 {
        let [from, to] = PICK_UP;
        smooth((self.held - from) / (to - from))
    }

    /// Where the stance puts the limbs.
    fn hands(&self) -> Hands {
        // Each hand's place is from its shoulder, in arm lengths, and each
        // foot's from where it stands at rest, the right a step behind.
        let mouth = Vec3::new(-0.35, 0.05, 0.45);
        let ground = Vec3::new(0.05, -0.9, 0.35);
        let squat = |left: Vec3, up: f32| Reach {
            left: Some(left),
            right: Some(Vec3::new(0.0, -0.6, 0.5)),
            left_elbow: Vec3::new(0.7, -0.8, 0.0),
            crouch: 0.6,
            lean: 0.6 - 0.3 * up,
            feet: [
                Some(Vec3::new(0.05, 0.0, -0.1)),
                Some(Vec3::new(-0.05, 0.0, 0.3)),
            ],
            ..Reach::default()
        };
        let reach = match self.stance {
            Stance::Stand => return Hands::Free,
            Stance::Sit => Reach {
                left: Some(Vec3::new(0.05, -0.75, 0.55)),
                right: Some(Vec3::new(-0.05, -0.75, 0.55)),
                crouch: 0.6,
                lean: 0.15,
                feet: [
                    Some(Vec3::new(0.12, SEAT_DROP, 0.6)),
                    Some(Vec3::new(-0.12, SEAT_DROP, 0.95)),
                ],
                ..Reach::default()
            },
            // The umbrella's handle, up in front of the right shoulder.
            Stance::Glide => Reach {
                right: Some(Vec3::new(0.0, 0.55, 0.45)),
                ..Reach::default()
            },
            Stance::Drink => {
                let t = (self.held / SCOOP_SECS).fract();
                let up = smooth((0.5 - (t - 0.5).abs()) * 3.0);
                // Down on the right knee: that shin lies back along the
                // ground, and the left foot is planted ahead.
                Reach {
                    crouch: 0.52,
                    feet: [
                        Some(Vec3::new(-0.05, 0.0, 0.3)),
                        Some(Vec3::new(0.05, 0.08, -0.35)),
                    ],
                    ..squat(ground.lerp(mouth, up), up)
                }
            }
            Stance::Eat => {
                let up = self.lift();
                let chew = (self.held / BITE_SECS * std::f32::consts::TAU).cos() * 0.5 + 0.5;
                // The food rests on the hand, its top at the mouth.
                let bite = mouth - Vec3::new(0.0, 0.3 + 0.12 * chew, -0.1);
                squat(ground.lerp(bite, up), up)
            }
        };
        Hands::Reach(Reach {
            weight: smooth(self.settle),
            ..reach
        })
    }

    fn step(&mut self, a: &AvatarView, mode: Mode, now_ms: f64) {
        let (character, pos) = (character(a.id, a.costume), a.body.pos);
        let (airborne, fallen) = (a.body.vy != 0.0 && !a.body.glide, a.status.fallen(mode));
        let dt_ms = now_ms - self.at_ms;
        if dt_ms > 0.0 {
            let by = (dt_ms / FALL_MS) as f32;
            self.fall = if fallen {
                (self.fall + by).min(1.0)
            } else {
                (self.fall - by).max(0.0)
            };
            let k = 1.0 - (-dt_ms.min(MAX_GAP_MS) / AIR_MS).exp() as f32;
            self.air += (f32::from(u8::from(airborne)) - self.air) * k;
            self.clock += (dt_ms.min(MAX_GAP_MS) / 1000.0) as f32;
            self.settle(self.stance_of(a, mode), dt_ms);
        }
        let moved = pos.distance(self.pos);
        if dt_ms <= 0.0 && moved == 0.0 {
            return;
        }
        if moved > TELEPORT {
            self.rough = 0.0;
            self.speed = 0.0;
        } else if dt_ms > 0.0 && dt_ms <= MAX_GAP_MS {
            let sample = moved / (dt_ms / 1000.0) as f32;
            let k = 1.0 - (-dt_ms / SMOOTH_MS).exp() as f32;
            self.rough += (sample - self.rough) * k;
            self.speed += (self.rough - self.speed) * k;
            let metres = (dt_ms / 1000.0) as f32 * self.speed;
            let advance = metres * cycles_per_metre(character, self.speed);
            self.phase = (self.phase + advance).rem_euclid(1.0);
        }
        self.pos = pos;
        self.at_ms = now_ms;
    }
}

/// Eases `t`, clamped to [0, 1], in and out.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Walk cycles of every active player and archers' draws, kept across
/// frames, and the time of the frame they were last posed for, which the
/// rest of the scene animates to.
#[derive(Clone, Debug, Default)]
pub struct Gaits {
    walks: BTreeMap<PlayerId, Gait>,
    pub draws: Draws,
    at_ms: f64,
}

impl Gaits {
    /// Folds in this frame's `avatars` in `mode`. Players neither active,
    /// fallen, nor seated are forgotten, and so are caught animals, which
    /// cannot sit. One seen already fallen or seated is down there; one who
    /// falls or sits while watched goes down.
    pub fn update(&mut self, avatars: &[AvatarView], mode: Mode, now_ms: f64) {
        let sits = |a: &AvatarView| a.status.seated(mode) && character(a.id, a.costume).has_hands();
        let shown =
            |a: &&AvatarView| a.status == Status::Active || a.status.fallen(mode) || sits(a);
        let kept: BTreeSet<PlayerId> = avatars.iter().filter(shown).map(|a| a.id).collect();
        let active: BTreeSet<PlayerId> = avatars
            .iter()
            .filter(|a| a.status == Status::Active)
            .map(|a| a.id)
            .collect();
        self.at_ms = now_ms;
        self.walks.retain(|id, _| kept.contains(id));
        self.draws.retain(now_ms, |id| active.contains(&id));
        for a in avatars.iter().filter(shown) {
            self.walks
                .entry(a.id)
                .and_modify(|g| g.step(a, mode, now_ms))
                .or_insert_with(|| {
                    let mut g = Gait::at(a.body.pos, now_ms);
                    g.fall = f32::from(u8::from(a.status.fallen(mode)));
                    if sits(a) {
                        (g.stance, g.wanted, g.settle) = (Stance::Sit, Stance::Sit, 1.0);
                    }
                    g
                });
        }
    }

    /// The frame time of the last `update`.
    pub fn at_ms(&self) -> f64 {
        self.at_ms
    }

    /// Whether the last `update` had `id` standing, sitting, or lying in
    /// the world.
    pub fn follows(&self, id: PlayerId) -> bool {
        self.walks.contains_key(&id)
    }

    /// How far below its feet `id`'s figure is let down to sit on the
    /// ground, in leg lengths.
    pub fn seat(&self, id: PlayerId) -> f32 {
        self.walks
            .get(&id)
            .filter(|g| g.stance == Stance::Sit)
            .map_or(0.0, |g| smooth(g.settle) * SEAT_DROP)
    }

    /// Seconds `id` has been eating, and how far it has lifted its food
    /// from the ground, 0 to 1. `None` until it has hold of it.
    pub fn meal(&self, id: PlayerId) -> Option<(f32, f32)> {
        self.walks
            .get(&id)
            .filter(|g| g.stance == Stance::Eat && g.wanted == Stance::Eat)
            .map(|g| (g.held, g.lift()))
            .filter(|&(_, lift)| lift > 0.0)
    }

    /// How `id`'s figure stands this frame. Unknown players stand at rest.
    pub fn pose(&self, id: PlayerId) -> Pose {
        self.walks.get(&id).map_or_else(Pose::default, |g| Pose {
            phase: g.phase,
            speed: g.speed,
            air: g.air,
            clock: g.clock,
            hands: match drawing(self.draws.aim(id, self.at_ms)) {
                Hands::Free => g.hands(),
                drawn => drawn,
            },
            // Slow to tip, then quick to land, as a body falls.
            fallen: g.fall * g.fall,
            ..Pose::default()
        })
    }
}

/// A bow drawn `aim` of the way: 0 at rest, 1 at full draw, the bow arm
/// straight ahead and the string hand at the cheek.
pub fn drawing(aim: f32) -> Hands {
    if aim > 0.0 {
        Hands::Bow {
            raise: aim,
            pull: aim,
            fetch: 0.0,
        }
    } else {
        Hands::Free
    }
}

/// How far `pose` draws a bow, as `drawing` takes it.
pub fn aim(pose: &Pose) -> f32 {
    match pose.hands {
        Hands::Bow { pull, .. } => pull,
        _ => 0.0,
    }
}

/// Fixed poses, for stills. The next `update` for a player re-anchors it
/// where it then stands.
impl FromIterator<(PlayerId, Pose)> for Gaits {
    fn from_iter<I: IntoIterator<Item = (PlayerId, Pose)>>(poses: I) -> Gaits {
        let mut draws = Draws::default();
        let walks = poses
            .into_iter()
            .map(|(id, pose)| {
                if aim(&pose) > 0.0 {
                    draws.hold(id, aim(&pose));
                }
                let speed = pose.speed.max(0.0);
                let gait = Gait {
                    rough: speed,
                    speed,
                    phase: pose.phase.rem_euclid(1.0),
                    air: pose.air.clamp(0.0, 1.0),
                    clock: pose.clock,
                    fall: pose.fallen.clamp(0.0, 1.0).sqrt(),
                    ..Gait::at(Vec2::ZERO, f64::NEG_INFINITY)
                };
                (id, gait)
            })
            .collect();
        Gaits {
            walks,
            draws,
            at_ms: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use game::rules::HIDER_SPEED;
    use game::{Body, Control, Role};

    use super::*;

    fn avatar(id: u32, x: f32) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos: Vec2::new(x, 0.0),
                ..Body::default()
            },
            role: Role::Hider,
            status: Status::Active,
            control: Control::Human,
            armed: None,
            costume: game::Costume::Person,
            district: None,
            busy: None,
        }
    }

    const FRAME_MS: f64 = 1000.0 / 60.0;
    const TICK_MS: f64 = 50.0;

    /// Your own avatar at full speed as the browser sees it: a 0.2 m step
    /// every 50 ms tick, sampled at 60 frames a second. Returns each
    /// frame's pose after the first half second.
    fn run_at_full_speed(gaits: &mut Gaits, frames: usize) -> Vec<Pose> {
        let step = HIDER_SPEED * (TICK_MS / 1000.0) as f32;
        let mut poses = Vec::new();
        for f in 0..frames {
            let now = f as f64 * FRAME_MS;
            let x = (now / TICK_MS).floor() as f32 * step;
            gaits.update(&[avatar(1, x)], Mode::Classic, now);
            if now > 500.0 {
                poses.push(gaits.pose(PlayerId(1)));
            }
        }
        poses
    }

    #[test]
    fn running_in_tick_sized_jumps_gives_a_steady_full_speed() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        let poses = run_at_full_speed(&mut gaits, 120);
        let speeds = poses.iter().map(|p| p.speed);
        let low = speeds.clone().fold(f32::INFINITY, f32::min);
        let high = speeds.fold(0.0, f32::max);
        assert!(
            low > 0.92 * HIDER_SPEED && high <= 1.02 * HIDER_SPEED,
            "speed {low}..{high}"
        );
    }

    #[test]
    fn the_phase_advances_every_frame_not_only_on_ticks() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        let poses = run_at_full_speed(&mut gaits, 120);
        let advances: Vec<f32> = poses
            .windows(2)
            .map(|w| (w[1].phase - w[0].phase).rem_euclid(1.0))
            .collect();
        let mean = advances.iter().sum::<f32>() / advances.len() as f32;
        // Feet don't skate: per second, the cycle covers the ground moved.
        let per_second = mean as f64 / FRAME_MS * 1000.0;
        let speed = poses.last().expect("ran").speed;
        let expected = f64::from(
            speed * cycles_per_metre(character(PlayerId(1), game::Costume::Person), speed),
        );
        assert!(
            (per_second / expected - 1.0).abs() < 0.1,
            "{per_second} vs {expected}"
        );
        for a in advances {
            assert!(
                a > 0.6 * mean && a < 1.4 * mean,
                "{a} against a mean of {mean}"
            );
        }
        assert!(poses.iter().all(|p| (0.0..1.0).contains(&p.phase)));
    }

    #[test]
    fn a_player_who_stops_comes_to_rest() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        run_at_full_speed(&mut gaits, 60);
        let x = (60.0 * FRAME_MS / TICK_MS).floor() as f32 * 0.2;
        for f in 60..120 {
            gaits.update(&[avatar(1, x)], Mode::Classic, f as f64 * FRAME_MS);
        }
        assert!(
            gaits.pose(PlayerId(1)).speed < 0.05,
            "{:?}",
            gaits.pose(PlayerId(1))
        );
    }

    #[test]
    fn a_respawn_across_the_map_is_not_a_sprint() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0)], Mode::Classic, 0.0);
        gaits.update(&[avatar(1, 30.0)], Mode::Classic, FRAME_MS);
        assert_eq!(gaits.pose(PlayerId(1)).speed, 0.0);
        gaits.update(&[avatar(1, 30.0)], Mode::Classic, 2.0 * FRAME_MS);
        assert_eq!(gaits.pose(PlayerId(1)).speed, 0.0);
    }

    #[test]
    fn a_long_pause_between_frames_is_not_a_sprint() {
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0)], Mode::Classic, 0.0);
        gaits.update(&[avatar(1, 1.2)], Mode::Classic, 3000.0);
        assert_eq!(gaits.pose(PlayerId(1)).speed, 0.0);
    }

    fn with(status: Status, x: f32) -> AvatarView {
        AvatarView {
            status,
            ..avatar(1, x)
        }
    }

    #[test]
    fn a_player_who_dies_topples_over_and_stays_down() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0)], Mode::Classic, 0.0);
        let dead = Status::Died(game::Cause::Thirst);
        let mut falls = Vec::new();
        for f in 1..=60 {
            gaits.update(&[with(dead, 0.0)], Mode::Classic, f as f64 * FRAME_MS);
            falls.push(gaits.pose(PlayerId(1)).fallen);
        }
        assert!(
            falls[0] > 0.0 && falls[0] < 0.1,
            "starts to tip: {}",
            falls[0]
        );
        assert!(
            falls.windows(2).all(|w| w[1] >= w[0]),
            "never rises: {falls:?}"
        );
        assert_eq!(falls[59], 1.0, "flat within a second");
        gaits.update(&[with(dead, 0.0)], Mode::Classic, 5000.0);
        assert_eq!(gaits.pose(PlayerId(1)).fallen, 1.0);
    }

    #[test]
    fn the_downed_get_back_up() {
        let mut gaits = Gaits::default();
        let down = Status::Down {
            until: game::Tick(100),
        };
        gaits.update(&[with(down, 0.0)], Mode::Arena, 0.0);
        assert_eq!(gaits.pose(PlayerId(1)).fallen, 1.0, "seen lying already");
        gaits.update(&[avatar(1, 0.0)], Mode::Arena, 200.0);
        let rising = gaits.pose(PlayerId(1)).fallen;
        assert!(rising > 0.0 && rising < 1.0, "on the way up: {rising}");
        gaits.update(&[avatar(1, 0.0)], Mode::Arena, 1000.0);
        assert_eq!(gaits.pose(PlayerId(1)).fallen, 0.0);
    }

    #[test]
    fn a_catch_is_a_fall_only_where_it_kills() {
        for (mode, lying) in [
            (Mode::Royale, true),
            (Mode::Warfront, true),
            (Mode::Classic, false),
        ] {
            let mut gaits = Gaits::default();
            gaits.update(&[with(Status::Caught, 0.0)], mode, 0.0);
            assert_eq!(gaits.pose(PlayerId(1)).fallen == 1.0, lying, "{mode:?}");
        }
    }

    #[test]
    fn players_who_leave_and_caught_animals_are_forgotten() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0), avatar(2, 0.0)], Mode::Classic, 0.0);
        gaits.update(&[avatar(1, 0.05), avatar(2, 0.05)], Mode::Classic, FRAME_MS);
        let mut caught = avatar(2, 0.1);
        caught.status = Status::Caught;
        caught.costume = game::Costume::Beast(game::Beast::Deer);
        gaits.update(&[avatar(1, 0.1), caught], Mode::Classic, 2.0 * FRAME_MS);
        assert!(gaits.pose(PlayerId(1)).speed > 0.0);
        assert_eq!(gaits.pose(PlayerId(2)), Pose::default());
        assert_eq!(
            gaits.walks.keys().copied().collect::<Vec<_>>(),
            [PlayerId(1)]
        );
        gaits.update(&[], Mode::Classic, 3.0 * FRAME_MS);
        assert!(gaits.walks.is_empty());
    }

    /// `a` for `secs` from `from_ms` on, a frame at a time. Returns when it
    /// ends.
    fn hold(gaits: &mut Gaits, a: AvatarView, from_ms: f64, secs: f64) -> f64 {
        let frames = (secs * 60.0).round() as u32;
        for f in 1..=frames {
            gaits.update(&[a], Mode::Classic, from_ms + f64::from(f) * FRAME_MS);
        }
        from_ms + f64::from(frames) * FRAME_MS
    }

    fn crouch(gaits: &Gaits) -> f32 {
        match gaits.pose(PlayerId(1)).hands {
            Hands::Reach(r) => r.crouch * r.weight,
            _ => 0.0,
        }
    }

    #[test]
    fn the_caught_sit_down_and_the_frozen_stand() {
        art::installed();
        let turning = Status::Turning {
            until: game::Tick(100),
        };
        for (status, sits) in [
            (Status::Caught, true),
            (turning, true),
            (Status::Frozen, false),
        ] {
            let mut gaits = Gaits::default();
            gaits.update(&[avatar(1, 0.0)], Mode::Classic, 0.0);
            gaits.update(&[with(status, 0.0)], Mode::Classic, FRAME_MS);
            assert!(gaits.seat(PlayerId(1)) < 0.1, "not down at once");
            hold(&mut gaits, with(status, 0.0), FRAME_MS, 0.5);
            assert_eq!(gaits.seat(PlayerId(1)) > 0.0, sits, "{status:?}");
            assert_eq!(crouch(&gaits) > 0.5, sits, "{status:?}");
        }
        let mut late = Gaits::default();
        late.update(&[with(Status::Caught, 0.0)], Mode::Classic, 0.0);
        assert_eq!(late.seat(PlayerId(1)), SEAT_DROP, "seen sitting already");
    }

    #[test]
    fn a_player_squats_to_eat_or_drink_where_it_stands_and_gets_up_after() {
        art::installed();
        for busy in [Busy::Drinking, Busy::Eating { spot: 0 }] {
            let at_it = AvatarView {
                busy: Some(busy),
                ..avatar(1, 0.0)
            };
            let mut gaits = Gaits::default();
            gaits.update(&[avatar(1, 0.0)], Mode::Classic, 0.0);
            let t = hold(&mut gaits, at_it, 0.0, 0.4);
            assert!(crouch(&gaits) > 0.5, "{busy:?}: down");
            let meal = gaits.meal(PlayerId(1));
            assert_eq!(meal.is_some(), busy != Busy::Drinking, "{busy:?}");
            hold(&mut gaits, avatar(1, 0.0), t, 1.0);
            assert_eq!(crouch(&gaits), 0.0, "{busy:?}: up");
            assert_eq!(gaits.meal(PlayerId(1)), None);
        }
    }

    #[test]
    fn a_sip_still_takes_a_whole_scoop() {
        art::installed();
        let sip = AvatarView {
            busy: Some(Busy::Drinking),
            ..avatar(1, 0.0)
        };
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0)], Mode::Classic, 0.0);
        let t = hold(&mut gaits, sip, 0.0, 0.1);
        hold(&mut gaits, avatar(1, 0.0), t, 0.5);
        assert!(crouch(&gaits) > 0.5, "still down");
    }

    #[test]
    fn a_player_running_through_water_stays_on_its_feet() {
        art::installed();
        let mut gaits = Gaits::default();
        for f in 0..60 {
            let now = f64::from(f) * FRAME_MS;
            let wading = AvatarView {
                busy: Some(Busy::Drinking),
                ..avatar(1, (now / 1000.0) as f32 * 2.0)
            };
            gaits.update(&[wading], Mode::Classic, now);
        }
        assert_eq!(crouch(&gaits), 0.0);
    }

    #[test]
    fn unknown_players_stand_at_rest() {
        assert_eq!(Gaits::default().pose(PlayerId(9)), Pose::default());
    }

    #[test]
    fn a_figure_drifting_down_hangs_from_its_umbrella_untucked_until_it_lands() {
        art::installed();
        let mut gaits = Gaits::default();
        let mut a = avatar(1, 0.0);
        (a.body.glide, a.body.vy) = (true, -3.0);
        for f in 0..30 {
            gaits.update(&[a], Mode::Classic, f64::from(f) * FRAME_MS);
        }
        let pose = gaits.pose(PlayerId(1));
        assert_eq!(pose.air, 0.0, "no tuck");
        let Hands::Reach(r) = pose.hands else {
            panic!("a hand up: {:?}", pose.hands);
        };
        assert!(r.weight > 0.9 && r.right.is_some_and(|h| h.y > 0.3));
        (a.body.glide, a.body.vy) = (false, 0.0);
        for f in 30..60 {
            gaits.update(&[a], Mode::Classic, f64::from(f) * FRAME_MS);
        }
        assert_eq!(gaits.pose(PlayerId(1)).hands, Hands::Free);
    }

    #[test]
    fn a_figure_tucks_while_airborne_and_unfolds_on_landing() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        let mut a = avatar(1, 0.0);
        gaits.update(&[a], Mode::Classic, 0.0);
        assert_eq!(gaits.pose(PlayerId(1)).air, 0.0);
        a.body.vy = 5.0;
        for f in 1..=12 {
            gaits.update(&[a], Mode::Classic, f as f64 * FRAME_MS);
        }
        assert!(gaits.pose(PlayerId(1)).air > 0.9, "tucked in the air");
        a.body.vy = 0.0;
        for f in 13..=24 {
            gaits.update(&[a], Mode::Classic, f as f64 * FRAME_MS);
        }
        assert!(gaits.pose(PlayerId(1)).air < 0.1, "unfolded on landing");
    }

    #[test]
    fn fixed_poses_hold_until_the_player_moves() {
        art::installed();
        art::installed();
        let pose = Pose {
            phase: 0.3,
            speed: 2.0,
            clock: 1.5,
            hands: drawing(0.8),
            ..Pose::default()
        };
        let mut gaits: Gaits = [(PlayerId(3), pose)].into_iter().collect();
        assert_eq!(gaits.pose(PlayerId(3)), pose);
        gaits.update(&[avatar(3, 40.0)], Mode::Classic, 1000.0);
        gaits.update(&[avatar(3, 40.05)], Mode::Classic, 1000.0 + FRAME_MS);
        assert!(
            gaits.pose(PlayerId(3)).speed < 2.0,
            "re-anchored, not a sprint"
        );
    }
}
