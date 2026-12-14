//! Fingers on a touch screen. A finger that lands on the joystick in the
//! bottom-left corner steers; any other finger looks around by dragging.
//! Each finger keeps its role until it lifts.

use std::collections::BTreeMap;

use game::Vec2;

/// How far, in CSS pixels, the stick finger travels for full speed: the
/// radius of the ring `.stick` draws.
pub const STICK_PX: f64 = 60.0;
/// The ring's gap from the screen's left and bottom edges, as `.stick`
/// places it.
pub const STICK_MARGIN: f64 = 24.0;
/// A finger this far from the stick's centre still grabs it.
const GRAB_PX: f64 = STICK_PX * 1.6;
/// Under this share of full travel the stick reads as centred.
const DEAD_ZONE: f32 = 0.12;

#[derive(Copy, Clone, Debug, PartialEq)]
enum Finger {
    Stick { origin: [f64; 2], at: [f64; 2] },
    Look { at: [f64; 2] },
}

/// Every finger on the screen, by pointer id.
#[derive(Clone, Debug, Default)]
pub struct Touches(BTreeMap<i32, Finger>);

impl Touches {
    /// A finger at `(x, y)` on a screen `height` tall.
    pub fn down(&mut self, id: i32, x: f64, y: f64, height: f64) {
        let has_stick = self.0.values().any(|f| matches!(f, Finger::Stick { .. }));
        let origin = centre(height);
        let on_stick = (x - origin[0]).hypot(y - origin[1]) <= GRAB_PX;
        let finger = if on_stick && !has_stick {
            Finger::Stick { origin, at: [x, y] }
        } else {
            Finger::Look { at: [x, y] }
        };
        self.0.insert(id, finger);
    }

    /// Finger `id` moved to `(x, y)`. Returns how far a looking finger
    /// dragged since it last moved, in CSS pixels.
    pub fn moved(&mut self, id: i32, x: f64, y: f64) -> Option<(f64, f64)> {
        match self.0.get_mut(&id)? {
            Finger::Stick { at, .. } => {
                *at = [x, y];
                None
            }
            Finger::Look { at } => {
                let d = (x - at[0], y - at[1]);
                *at = [x, y];
                Some(d)
            }
        }
    }

    pub fn up(&mut self, id: i32) {
        self.0.remove(&id);
    }

    /// The stick as `game::Input::mv`: up the screen is forward and right is
    /// strafe-right, at most unit length. None with no stick finger down.
    pub fn stick(&self) -> Option<Vec2> {
        let (origin, at) = self.stick_finger()?;
        let dx = ((at[0] - origin[0]) / STICK_PX) as f32;
        let dy = ((at[1] - origin[1]) / STICK_PX) as f32;
        let mv = Vec2::new(-dy, dx);
        let len = mv.length();
        Some(if len < DEAD_ZONE {
            Vec2::ZERO
        } else if len > 1.0 {
            mv * (1.0 / len)
        } else {
            mv
        })
    }

    /// Where to draw the knob, from the stick's centre, kept within full
    /// travel. In CSS pixels; centred with no stick finger down.
    pub fn knob(&self) -> [f64; 2] {
        let Some((origin, at)) = self.stick_finger() else {
            return [0.0, 0.0];
        };
        let (dx, dy) = (at[0] - origin[0], at[1] - origin[1]);
        let len = dx.hypot(dy);
        let k = if len > STICK_PX { STICK_PX / len } else { 1.0 };
        [dx * k, dy * k]
    }

    fn stick_finger(&self) -> Option<([f64; 2], [f64; 2])> {
        self.0.values().find_map(|f| match *f {
            Finger::Stick { origin, at } => Some((origin, at)),
            Finger::Look { .. } => None,
        })
    }
}

/// The stick's centre on a screen `height` tall, in CSS pixels.
fn centre(height: f64) -> [f64; 2] {
    let r = STICK_MARGIN + STICK_PX;
    [r, height - r]
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: f64 = 600.0;
    /// The stick's centre on an `H` tall screen.
    const C: [f64; 2] = [84.0, 516.0];

    #[test]
    fn a_thumb_on_the_corner_stick_pushed_up_walks_forward_and_a_long_push_is_full_speed() {
        assert_eq!(centre(H), C);
        let mut t = Touches::default();
        t.down(1, C[0], C[1], H);
        assert_eq!(t.stick(), Some(Vec2::ZERO), "centred");
        assert_eq!(t.knob(), [0.0, 0.0]);
        t.moved(1, C[0], C[1] - 30.0);
        let half = t.stick().unwrap();
        assert!((half.x - 0.5).abs() < 1e-5 && half.y == 0.0, "{half:?}");
        t.moved(1, C[0], C[1] - 400.0);
        assert_eq!(t.stick(), Some(Vec2::new(1.0, 0.0)), "clamped");
        assert_eq!(t.knob(), [0.0, -STICK_PX], "knob stays on its ring");
    }

    #[test]
    fn a_thumb_landing_off_centre_on_the_stick_moves_at_once() {
        let mut t = Touches::default();
        t.down(1, C[0] + 60.0, C[1], H);
        assert_eq!(t.stick(), Some(Vec2::new(0.0, 1.0)), "strafes right");
        t.moved(1, C[0] + 200.0, C[1] - 200.0);
        assert!(
            (t.stick().unwrap().length() - 1.0).abs() < 1e-5,
            "a diagonal is no faster"
        );
    }

    #[test]
    fn a_finger_away_from_the_stick_looks_and_leaves_the_stick_alone() {
        let mut t = Touches::default();
        t.down(6, C[0], C[1] - 200.0, H);
        assert_eq!(t.stick(), None, "above the stick, on the left");
        let mut t = Touches::default();
        t.down(7, 800.0, 400.0, H);
        assert_eq!(t.stick(), None);
        assert_eq!(t.moved(7, 830.0, 390.0), Some((30.0, -10.0)));
        assert_eq!(
            t.moved(7, 835.0, 390.0),
            Some((5.0, 0.0)),
            "since last move"
        );
        assert_eq!(t.stick(), None);
    }

    #[test]
    fn lifting_the_stick_finger_stops_the_avatar() {
        let mut t = Touches::default();
        t.down(1, C[0], C[1], H);
        t.moved(1, C[0], C[1] - 100.0);
        t.up(1);
        assert_eq!(t.stick(), None);
        assert_eq!(t.moved(1, 0.0, 0.0), None, "a lifted finger is forgotten");
    }

    #[test]
    fn stick_and_look_fingers_work_at_once() {
        let mut t = Touches::default();
        t.down(1, C[0], C[1], H);
        t.down(2, 700.0, 500.0, H);
        t.moved(1, C[0], C[1] - 60.0);
        assert_eq!(t.moved(2, 720.0, 500.0), Some((20.0, 0.0)));
        assert_eq!(t.stick(), Some(Vec2::new(1.0, 0.0)));
        t.up(2);
        assert_eq!(
            t.stick(),
            Some(Vec2::new(1.0, 0.0)),
            "look lifting keeps the stick"
        );
    }

    #[test]
    fn a_second_finger_on_the_stick_looks_instead_of_taking_it() {
        let mut t = Touches::default();
        t.down(1, C[0], C[1], H);
        t.down(2, C[0] + 10.0, C[1], H);
        assert_eq!(t.moved(2, C[0] + 20.0, C[1]), Some((10.0, 0.0)));
        assert_eq!(t.knob(), [0.0, 0.0], "the first finger still holds it");
    }
}
