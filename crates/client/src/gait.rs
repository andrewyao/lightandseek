//! Each player's walk cycle, read off how their avatar actually moves, so
//! the figure's limbs keep pace with its feet.

use std::collections::{BTreeMap, BTreeSet};

use engine::figure::{Character, Pose, cycles_per_metre};
use game::{AvatarView, PlayerId, Status, Vec2};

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
        }
    }

    fn step(&mut self, character: Character, pos: Vec2, airborne: bool, now_ms: f64) {
        let dt_ms = now_ms - self.at_ms;
        if dt_ms > 0.0 {
            let k = 1.0 - (-dt_ms.min(MAX_GAP_MS) / AIR_MS).exp() as f32;
            self.air += (f32::from(u8::from(airborne)) - self.air) * k;
            self.clock += (dt_ms.min(MAX_GAP_MS) / 1000.0) as f32;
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
    /// Folds in this frame's `avatars`. Players no longer active are
    /// forgotten.
    pub fn update(&mut self, avatars: &[AvatarView], now_ms: f64) {
        let active: BTreeSet<PlayerId> = avatars
            .iter()
            .filter(|a| a.status == Status::Active)
            .map(|a| a.id)
            .collect();
        self.at_ms = now_ms;
        self.walks.retain(|id, _| active.contains(id));
        self.draws.retain(now_ms, |id| active.contains(&id));
        for a in avatars.iter().filter(|a| a.status == Status::Active) {
            self.walks
                .entry(a.id)
                .and_modify(|g| {
                    g.step(
                        character(a.id, a.costume),
                        a.body.pos,
                        a.body.vy != 0.0,
                        now_ms,
                    )
                })
                .or_insert_with(|| Gait::at(a.body.pos, now_ms));
        }
    }

    /// The frame time of the last `update`.
    pub fn at_ms(&self) -> f64 {
        self.at_ms
    }

    /// How `id`'s figure stands this frame. Unknown players stand at rest.
    pub fn pose(&self, id: PlayerId) -> Pose {
        self.walks.get(&id).map_or_else(Pose::default, |g| Pose {
            phase: g.phase,
            speed: g.speed,
            air: g.air,
            clock: g.clock,
            aim: self.draws.aim(id, self.at_ms),
        })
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
                if pose.aim > 0.0 {
                    draws.hold(id, pose.aim);
                }
                let speed = pose.speed.max(0.0);
                let gait = Gait {
                    rough: speed,
                    speed,
                    phase: pose.phase.rem_euclid(1.0),
                    air: pose.air.clamp(0.0, 1.0),
                    clock: pose.clock,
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
            gaits.update(&[avatar(1, x)], now);
            if now > 500.0 {
                poses.push(gaits.pose(PlayerId(1)));
            }
        }
        poses
    }

    #[test]
    fn running_in_tick_sized_jumps_gives_a_steady_full_speed() {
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
        let mut gaits = Gaits::default();
        run_at_full_speed(&mut gaits, 60);
        let x = (60.0 * FRAME_MS / TICK_MS).floor() as f32 * 0.2;
        for f in 60..120 {
            gaits.update(&[avatar(1, x)], f as f64 * FRAME_MS);
        }
        assert!(
            gaits.pose(PlayerId(1)).speed < 0.05,
            "{:?}",
            gaits.pose(PlayerId(1))
        );
    }

    #[test]
    fn a_respawn_across_the_map_is_not_a_sprint() {
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0)], 0.0);
        gaits.update(&[avatar(1, 30.0)], FRAME_MS);
        assert_eq!(gaits.pose(PlayerId(1)).speed, 0.0);
        gaits.update(&[avatar(1, 30.0)], 2.0 * FRAME_MS);
        assert_eq!(gaits.pose(PlayerId(1)).speed, 0.0);
    }

    #[test]
    fn a_long_pause_between_frames_is_not_a_sprint() {
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0)], 0.0);
        gaits.update(&[avatar(1, 1.2)], 3000.0);
        assert_eq!(gaits.pose(PlayerId(1)).speed, 0.0);
    }

    #[test]
    fn players_who_leave_or_are_caught_are_forgotten() {
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0), avatar(2, 0.0)], 0.0);
        gaits.update(&[avatar(1, 0.05), avatar(2, 0.05)], FRAME_MS);
        let mut caught = avatar(2, 0.1);
        caught.status = Status::Caught;
        gaits.update(&[avatar(1, 0.1), caught], 2.0 * FRAME_MS);
        assert!(gaits.pose(PlayerId(1)).speed > 0.0);
        assert_eq!(gaits.pose(PlayerId(2)), Pose::default());
        assert_eq!(
            gaits.walks.keys().copied().collect::<Vec<_>>(),
            [PlayerId(1)]
        );
        gaits.update(&[], 3.0 * FRAME_MS);
        assert!(gaits.walks.is_empty());
    }

    #[test]
    fn unknown_players_stand_at_rest() {
        assert_eq!(Gaits::default().pose(PlayerId(9)), Pose::default());
    }

    #[test]
    fn a_figure_tucks_while_airborne_and_unfolds_on_landing() {
        let mut gaits = Gaits::default();
        let mut a = avatar(1, 0.0);
        gaits.update(&[a], 0.0);
        assert_eq!(gaits.pose(PlayerId(1)).air, 0.0);
        a.body.vy = 5.0;
        for f in 1..=12 {
            gaits.update(&[a], f as f64 * FRAME_MS);
        }
        assert!(gaits.pose(PlayerId(1)).air > 0.9, "tucked in the air");
        a.body.vy = 0.0;
        for f in 13..=24 {
            gaits.update(&[a], f as f64 * FRAME_MS);
        }
        assert!(gaits.pose(PlayerId(1)).air < 0.1, "unfolded on landing");
    }

    #[test]
    fn fixed_poses_hold_until_the_player_moves() {
        let pose = Pose {
            phase: 0.3,
            speed: 2.0,
            clock: 1.5,
            aim: 0.8,
            ..Pose::default()
        };
        let mut gaits: Gaits = [(PlayerId(3), pose)].into_iter().collect();
        assert_eq!(gaits.pose(PlayerId(3)), pose);
        gaits.update(&[avatar(3, 40.0)], 1000.0);
        gaits.update(&[avatar(3, 40.05)], 1000.0 + FRAME_MS);
        assert!(
            gaits.pose(PlayerId(3)).speed < 2.0,
            "re-anchored, not a sprint"
        );
    }
}
