//! Each archer's draw and release, as `Pose::aim` over time. Your own press
//! starts the draw at once; the room's `Shot` lets the string go.

use std::collections::BTreeMap;

use game::PlayerId;

/// From rest to full draw on your own press.
pub const DRAW_MS: f64 = 120.0;
/// From wherever the draw stands to full when the room says an archer
/// loosed: quicker, since the arrow is already on its way.
pub const CATCH_UP_MS: f64 = 80.0;
/// Held at full draw before the string goes.
pub const HOLD_MS: f64 = 60.0;
/// The string goes: the draw drops to `LOOSED` with a kick below it.
pub const RELEASE_MS: f64 = 90.0;
pub const LOOSED: f32 = 0.6;
const KICK: f32 = 0.15;
/// Then the arms come down to rest.
pub const RELAX_MS: f64 = 350.0;
/// A press the room has not answered by now was refused: relax.
pub const UNANSWERED_MS: f64 = 400.0;

#[derive(Copy, Clone, Debug, PartialEq)]
enum Draw {
    /// You pressed Shoot and the room has not answered yet.
    Pressed { at_ms: f64 },
    /// The room loosed an arrow at `at_ms`, with the draw at `from`.
    Loosed { at_ms: f64, from: f32 },
    /// Fixed, for stills.
    Held(f32),
}

fn ease(t: f64) -> f32 {
    let t = t.clamp(0.0, 1.0) as f32;
    t * t * (3.0 - 2.0 * t)
}

impl Draw {
    fn aim(self, now_ms: f64) -> f32 {
        match self {
            Draw::Pressed { at_ms } => {
                let t = now_ms - at_ms;
                if t < UNANSWERED_MS {
                    ease(t / DRAW_MS)
                } else {
                    1.0 - ease((t - UNANSWERED_MS) / RELAX_MS)
                }
            }
            Draw::Loosed { at_ms, from } => {
                let catch_up = CATCH_UP_MS * f64::from(1.0 - from.clamp(0.0, 1.0));
                let t = now_ms - at_ms;
                let released = t - catch_up - HOLD_MS;
                if t < catch_up {
                    from + (1.0 - from) * ease(t / catch_up)
                } else if released < 0.0 {
                    1.0
                } else if released < RELEASE_MS {
                    let kick = (std::f64::consts::PI * released / RELEASE_MS).sin() as f32;
                    LOOSED - KICK * kick
                } else {
                    LOOSED * (1.0 - ease((released - RELEASE_MS) / RELAX_MS))
                }
            }
            Draw::Held(aim) => aim,
        }
    }

    /// Back at rest for good.
    fn done(self, now_ms: f64) -> bool {
        match self {
            Draw::Pressed { at_ms } => now_ms - at_ms >= UNANSWERED_MS + RELAX_MS,
            Draw::Loosed { at_ms, .. } => {
                now_ms - at_ms >= CATCH_UP_MS + HOLD_MS + RELEASE_MS + RELAX_MS
            }
            Draw::Held(_) => false,
        }
    }
}

/// Every archer mid-draw or coming down from one.
#[derive(Clone, Debug, Default)]
pub struct Draws {
    by: BTreeMap<PlayerId, Draw>,
}

impl Draws {
    /// `id` pressed Shoot with an arrow left: start drawing, unless already.
    pub fn press(&mut self, id: PlayerId, now_ms: f64) {
        if !matches!(self.by.get(&id), Some(Draw::Pressed { .. })) {
            self.by.insert(id, Draw::Pressed { at_ms: now_ms });
        }
    }

    /// The room says `id` loosed an arrow.
    pub fn shot(&mut self, id: PlayerId, now_ms: f64) {
        let from = self.aim(id, now_ms);
        self.by.insert(
            id,
            Draw::Loosed {
                at_ms: now_ms,
                from,
            },
        );
    }

    /// `id` holds `aim` until told otherwise.
    pub fn hold(&mut self, id: PlayerId, aim: f32) {
        self.by.insert(id, Draw::Held(aim));
    }

    /// How far `id` has its bow drawn.
    pub fn aim(&self, id: PlayerId, now_ms: f64) -> f32 {
        self.by
            .get(&id)
            .map_or(0.0, |d| d.aim(now_ms).clamp(0.0, 1.0))
    }

    /// Forgets archers back at rest and those `keep` refuses.
    pub fn retain(&mut self, now_ms: f64, keep: impl Fn(PlayerId) -> bool) {
        self.by.retain(|&id, d| keep(id) && !d.done(now_ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: PlayerId = PlayerId(1);

    #[test]
    fn a_press_draws_at_once_and_reaches_full_draw() {
        let mut d = Draws::default();
        assert_eq!(d.aim(ME, 0.0), 0.0);
        d.press(ME, 1000.0);
        let half = d.aim(ME, 1000.0 + DRAW_MS / 2.0);
        assert!(half > 0.3 && half < 0.7, "{half}");
        assert_eq!(d.aim(ME, 1000.0 + DRAW_MS), 1.0);
        d.press(ME, 1050.0);
        assert_eq!(
            d.aim(ME, 1000.0 + DRAW_MS),
            1.0,
            "a second press restarts nothing"
        );
    }

    #[test]
    fn a_shot_holds_then_releases_with_a_kick_then_rests() {
        let mut d = Draws::default();
        d.press(ME, 0.0);
        let shot = 200.0;
        d.shot(ME, shot);
        assert_eq!(d.aim(ME, shot + HOLD_MS / 2.0), 1.0, "held at full draw");
        let kick = d.aim(ME, shot + HOLD_MS + RELEASE_MS / 2.0);
        assert!(kick < LOOSED, "{kick}: the string goes, with a kick");
        let loosed = d.aim(ME, shot + HOLD_MS + RELEASE_MS);
        assert!((loosed - LOOSED).abs() < 1e-3, "{loosed}");
        let rest = shot + HOLD_MS + RELEASE_MS + RELAX_MS;
        assert_eq!(d.aim(ME, rest), 0.0);
        d.retain(rest + CATCH_UP_MS, |_| true);
        assert!(d.by.is_empty(), "forgotten once at rest");
    }

    #[test]
    fn someone_elses_shot_catches_up_to_full_draw_first() {
        let mut d = Draws::default();
        let them = PlayerId(2);
        d.shot(them, 0.0);
        let rising = d.aim(them, CATCH_UP_MS / 2.0);
        assert!(rising > 0.2 && rising < 1.0, "{rising}");
        assert_eq!(d.aim(them, CATCH_UP_MS + HOLD_MS / 2.0), 1.0);
        let released = CATCH_UP_MS + HOLD_MS + RELEASE_MS;
        assert!(d.aim(them, released) <= LOOSED + 1e-3);
        assert_eq!(d.aim(them, released + RELAX_MS), 0.0);
        assert_eq!(d.aim(ME, released), 0.0, "only the archer draws");
    }

    #[test]
    fn a_press_the_room_never_answers_relaxes() {
        let mut d = Draws::default();
        d.press(ME, 0.0);
        assert_eq!(d.aim(ME, UNANSWERED_MS - 1.0), 1.0);
        let easing = d.aim(ME, UNANSWERED_MS + RELAX_MS / 2.0);
        assert!(easing > 0.0 && easing < 1.0, "{easing}");
        assert_eq!(d.aim(ME, UNANSWERED_MS + RELAX_MS), 0.0);
        d.retain(UNANSWERED_MS + RELAX_MS, |_| true);
        assert!(d.by.is_empty());
    }

    #[test]
    fn players_gone_from_play_are_forgotten() {
        let mut d = Draws::default();
        d.press(ME, 0.0);
        d.retain(10.0, |id| id != ME);
        assert_eq!(d.aim(ME, 20.0), 0.0);
    }
}
