//! What the player wants each tick: W/S and Up/Down make `mv`, the mouse
//! and A/D or Left/Right turn `yaw`, Space jumps, F or a locked left click shoots, and a fixed 50 ms
//! clock says how many ticks are due.
//!
//! `mv.x` is forward and `mv.y` strafe-right, as `game::Input` reads them.

use std::f32::consts::{PI, TAU};

use game::Vec2;

pub const TICK_MS: f64 = 50.0;
/// Ticks owed past this are dropped. A tab that slept should not replay
/// seconds of held keys at once.
const MAX_CATCH_UP: u32 = 4;
/// Radians of turn per CSS pixel of mouse travel.
const TURN_PER_PX: f32 = 0.004;
/// Radians per second A/D or Left/Right turn.
const KEY_TURN_RATE: f32 = 2.6;
/// Longer frame gaps (a backgrounded tab) turn no further than this.
const MAX_SPIN_MS: f64 = 100.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Dir {
    Forward,
    Back,
    Left,
    Right,
}

impl Dir {
    /// From `KeyboardEvent.code`, which names the physical key, so WASD
    /// works on any layout.
    pub fn of_code(code: &str) -> Option<Dir> {
        Some(match code {
            "KeyW" | "ArrowUp" => Dir::Forward,
            "KeyS" | "ArrowDown" => Dir::Back,
            "KeyA" | "ArrowLeft" => Dir::Left,
            "KeyD" | "ArrowRight" => Dir::Right,
            _ => return None,
        })
    }
}

/// A test or debug hook steering in place of the keyboard and mouse.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Script {
    pub mv: Vec2,
    pub yaw: f32,
    pub jump: bool,
    pub eat: bool,
    /// Held: one shot per press, or a stream from an automatic weapon.
    pub shoot: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Controls {
    held: [bool; 4],
    yaw: f32,
    look: f32,
    jump_held: bool,
    /// A press not yet sent, so a tap shorter than a tick still jumps.
    jump_queued: bool,
    eat_held: bool,
    shoot_held: bool,
    /// A press not yet sent, so a tap shorter than a tick still shoots.
    shoot_queued: bool,
    /// The last tick sent Shoot down, so with a single-shot weapon the next
    /// must send it up for the room to see a fresh press.
    shot: bool,
    /// A touch joystick's `mv`, while a finger holds it.
    stick: Option<Vec2>,
    /// When `spin` last ran.
    spun_ms: Option<f64>,
    script: Option<Script>,
}

impl Controls {
    pub fn key(&mut self, dir: Dir, down: bool) {
        self.held[dir as usize] = down;
    }

    /// Lets go of every key, for when the window loses focus mid-press.
    pub fn release_keys(&mut self) {
        self.held = [false; 4];
        self.jump_held = false;
        self.jump_queued = false;
        self.eat_held = false;
        self.shoot_held = false;
        self.shoot_queued = false;
        self.stick = None;
    }

    /// The eat key or button went down or up.
    pub fn eat(&mut self, down: bool) {
        self.eat_held = down;
    }

    /// Whether this tick holds Eat.
    pub fn eating(&self) -> bool {
        self.script.map_or(self.eat_held, |s| s.eat)
    }

    /// The jump key or button went down or up.
    pub fn jump(&mut self, down: bool) {
        self.jump_queued |= down && !self.jump_held;
        self.jump_held = down;
    }

    /// Whether this tick jumps: the key is held, or was pressed since the
    /// last tick. Consumes the press.
    pub fn take_jump(&mut self) -> bool {
        if let Some(s) = self.script {
            return s.jump;
        }
        let jump = self.jump_held || self.jump_queued;
        self.jump_queued = false;
        jump
    }

    /// The shoot key or button went down or up.
    pub fn shoot(&mut self, down: bool) {
        self.shoot_queued |= down && !self.shoot_held;
        self.shoot_held = down;
    }

    /// Whether this tick sends Shoot down. With an `auto` weapon, while it
    /// is held or was pressed since the last tick, since the room keeps
    /// firing while it stays down. Otherwise once per press, however long it
    /// is held, and never two ticks running, since the room fires only when
    /// Shoot goes from up to down. Consumes the press.
    pub fn take_shoot(&mut self, auto: bool) -> bool {
        if let Some(s) = self.script {
            return s.shoot;
        }
        let shoot = if auto {
            self.shoot_held || self.shoot_queued
        } else {
            self.shoot_queued && !self.shot
        };
        if shoot {
            self.shoot_queued = false;
        }
        self.shot = shoot;
        shoot
    }

    /// Turns by the held A/D or Left/Right keys for the time since the last
    /// call. Call it every frame so the view swings smoothly.
    pub fn spin(&mut self, now_ms: f64) {
        let dt_ms = self
            .spun_ms
            .map_or(0.0, |last| (now_ms - last).clamp(0.0, MAX_SPIN_MS));
        self.spun_ms = Some(now_ms);
        if self.script.is_some() {
            return;
        }
        let right = self.axis(Dir::Right, Dir::Left);
        if right != 0.0 {
            self.set_yaw(self.yaw - right * KEY_TURN_RATE * (dt_ms / 1000.0) as f32);
        }
    }

    fn axis(&self, pos: Dir, neg: Dir) -> f32 {
        f32::from(u8::from(self.held[pos as usize])) - f32::from(u8::from(self.held[neg as usize]))
    }

    /// Mouse travel to the right turns right, and up looks up.
    pub fn turn(&mut self, dx_px: f64, dy_px: f64) {
        self.set_yaw(self.yaw - dx_px as f32 * TURN_PER_PX);
        self.look = (self.look - dy_px as f32 * TURN_PER_PX)
            .clamp(lightrender::camera::LOOK_DOWN, lightrender::camera::LOOK_UP);
    }

    /// How far up (positive) or down the player looks, for the follow camera.
    pub fn look(&self) -> f32 {
        self.look
    }

    pub fn set_yaw(&mut self, yaw: f32) {
        self.yaw = if (-PI..=PI).contains(&yaw) {
            yaw
        } else {
            (yaw + PI).rem_euclid(TAU) - PI
        };
    }

    pub fn script(&mut self, script: Option<Script>) {
        if let Some(s) = script {
            self.set_yaw(s.yaw);
        }
        self.script = script;
    }

    pub fn scripted(&self) -> bool {
        self.script.is_some()
    }

    /// A touch joystick's `mv`, or None once its finger lifts.
    pub fn stick(&mut self, mv: Option<Vec2>) {
        self.stick = mv;
    }

    /// This tick's `(mv, yaw)`: a script's, else the touch stick's, else the
    /// keys'. The keys only move forward and back; A/D turn, by `spin`.
    pub fn intent(&self) -> (Vec2, f32) {
        if let Some(s) = self.script {
            return (s.mv, s.yaw);
        }
        if let Some(mv) = self.stick {
            return (mv, self.yaw);
        }
        (Vec2::new(self.axis(Dir::Forward, Dir::Back), 0.0), self.yaw)
    }
}

/// A fixed-step clock. Call `due` as often as you like; across calls it
/// returns one tick per 50 ms elapsed.
#[derive(Clone, Debug, Default)]
pub struct Ticker {
    next_ms: Option<f64>,
}

impl Ticker {
    pub fn due(&mut self, now_ms: f64) -> u32 {
        let next = *self.next_ms.get_or_insert(now_ms);
        if now_ms < next {
            return 0;
        }
        let owed = ((now_ms - next) / TICK_MS) as u32 + 1;
        let n = owed.min(MAX_CATCH_UP);
        self.next_ms = Some(if owed > MAX_CATCH_UP {
            now_ms + TICK_MS
        } else {
            next + f64::from(n) * TICK_MS
        });
        n
    }
}

#[cfg(test)]
mod tests {
    use game::geom::{facing, right};

    use super::*;

    fn held(dirs: &[Dir]) -> Vec2 {
        let mut c = Controls::default();
        for d in dirs {
            c.key(*d, true);
        }
        c.intent().0
    }

    #[test]
    fn w_and_s_move_forward_and_back_and_a_and_d_do_not_strafe() {
        assert_eq!(held(&[Dir::Forward]), Vec2::new(1.0, 0.0));
        assert_eq!(held(&[Dir::Back]), Vec2::new(-1.0, 0.0));
        assert_eq!(held(&[Dir::Right]), Vec2::ZERO);
        assert_eq!(held(&[Dir::Left, Dir::Forward]), Vec2::new(1.0, 0.0));
        assert_eq!(held(&[Dir::Forward, Dir::Back]), Vec2::ZERO);
        assert_eq!(Dir::of_code("KeyD"), Some(Dir::Right));
        assert_eq!(Dir::of_code("ArrowUp"), Some(Dir::Forward));
        assert_eq!(Dir::of_code("KeyQ"), None);
    }

    #[test]
    fn released_keys_stop_the_avatar() {
        let mut c = Controls::default();
        c.key(Dir::Forward, true);
        c.release_keys();
        assert_eq!(c.intent().0, Vec2::ZERO);
    }

    #[test]
    fn a_and_d_turn_like_the_mouse_at_a_steady_rate() {
        // Half a second of 16 ms frames, then one long gap.
        let turned = |dir: Dir, gap: f64| {
            let mut c = Controls::default();
            c.spin(0.0);
            c.key(dir, true);
            let mut now = 0.0;
            for _ in 0..31 {
                now += 500.0 / 31.0;
                c.spin(now);
            }
            c.spin(now + gap);
            c.intent().1
        };
        let yaw = turned(Dir::Right, 0.0);
        assert!(
            facing(yaw).dot(right(0.0)) > 0.1,
            "D turns the same way as the mouse moving right"
        );
        assert!((yaw + KEY_TURN_RATE * 0.5).abs() < 1e-4, "{yaw}");
        assert!((turned(Dir::Left, 0.0) - KEY_TURN_RATE * 0.5).abs() < 1e-4);
        assert!(
            (turned(Dir::Left, 5000.0) - KEY_TURN_RATE * 0.6).abs() < 1e-4,
            "a long gap turns no further than MAX_SPIN_MS"
        );

        let mut c = Controls::default();
        c.spin(0.0);
        c.spin(50.0);
        assert_eq!(c.intent().1, 0.0, "no key, no turn");
    }

    #[test]
    fn mouse_right_turns_toward_strafe_right() {
        for start in [0.0, 1.0, -2.5, 3.1] {
            let mut c = Controls::default();
            c.set_yaw(start);
            let before = c.intent().1;
            c.turn(40.0, 0.0);
            let after = c.intent().1;
            assert!(
                facing(after).dot(right(before)) > 0.1,
                "from {start}: {before} -> {after}"
            );
            assert!((-PI..=PI).contains(&after));
        }
    }

    #[test]
    fn mouse_up_looks_up_within_the_camera_limits() {
        let mut c = Controls::default();
        c.turn(0.0, -50.0);
        assert!(c.look() > 0.1);
        c.turn(0.0, -1e6);
        assert_eq!(c.look(), lightrender::camera::LOOK_UP);
        c.turn(0.0, 1e6);
        assert_eq!(c.look(), lightrender::camera::LOOK_DOWN);
    }

    #[test]
    fn a_touch_stick_overrides_the_keys_until_lifted() {
        let mut c = Controls::default();
        c.key(Dir::Forward, true);
        c.stick(Some(Vec2::new(0.0, 0.5)));
        assert_eq!(c.intent().0, Vec2::new(0.0, 0.5));
        c.stick(None);
        assert_eq!(c.intent().0, Vec2::new(1.0, 0.0));
    }

    #[test]
    fn a_tap_between_ticks_jumps_once() {
        let mut c = Controls::default();
        c.jump(true);
        c.jump(false);
        assert!(c.take_jump(), "the tap is sent");
        assert!(!c.take_jump(), "and only once");
    }

    #[test]
    fn holding_jump_keeps_asking_and_key_repeat_adds_nothing() {
        let mut c = Controls::default();
        c.jump(true);
        assert!(c.take_jump());
        c.jump(true);
        assert!(c.take_jump(), "still held");
        c.jump(false);
        assert!(!c.take_jump(), "released");
        c.jump(true);
        c.release_keys();
        assert!(!c.take_jump(), "focus lost drops the press");
    }

    #[test]
    fn a_tap_shoots_once_and_holding_does_not_repeat() {
        let mut c = Controls::default();
        c.shoot(true);
        c.shoot(false);
        assert!(c.take_shoot(false), "the tap is sent");
        assert!(!c.take_shoot(false), "and only once");

        c.shoot(true);
        let sent: Vec<bool> = (0..5)
            .map(|_| {
                c.shoot(true);
                c.take_shoot(false)
            })
            .collect();
        assert_eq!(sent, [true, false, false, false, false], "held");
        c.shoot(false);
        c.shoot(true);
        c.shoot(false);
        assert!(c.take_shoot(false), "a fresh tap");
        c.shoot(true);
        c.shoot(false);
        assert!(!c.take_shoot(false), "up for a tick between arrows");
        assert!(c.take_shoot(false), "then the second tap");
        c.shoot(true);
        c.release_keys();
        assert!(!c.take_shoot(false), "focus lost drops the press");
    }

    #[test]
    fn an_automatic_weapon_sends_shoot_for_as_long_as_it_is_held() {
        let mut c = Controls::default();
        c.shoot(true);
        let sent: Vec<bool> = (0..5).map(|_| c.take_shoot(true)).collect();
        assert_eq!(sent, [true; 5], "held");
        c.shoot(false);
        assert!(!c.take_shoot(true), "let go");
        c.shoot(true);
        c.shoot(false);
        assert!(c.take_shoot(true), "a tap shorter than a tick");
        assert!(!c.take_shoot(true), "once");
    }

    #[test]
    fn a_script_overrides_the_keyboard_until_released() {
        let mut c = Controls::default();
        c.key(Dir::Forward, true);
        let mv = Vec2::new(0.0, -1.0);
        c.script(Some(Script {
            mv,
            yaw: 1.0,
            jump: false,
            eat: false,
            shoot: false,
        }));
        assert_eq!(c.intent(), (mv, 1.0));
        c.script(None);
        assert_eq!(c.intent(), (Vec2::new(1.0, 0.0), 1.0), "keeps the yaw");
    }

    #[test]
    fn the_ticker_emits_one_tick_per_50_ms_however_often_it_is_asked() {
        let mut t = Ticker::default();
        let mut ticks = 0;
        let mut now = 1000.0;
        while now < 2000.0 {
            ticks += t.due(now);
            ticks += t.due(now);
            now += 16.7;
        }
        assert_eq!(ticks, 20);
    }

    #[test]
    fn the_ticker_drops_ticks_owed_after_a_long_sleep() {
        let mut t = Ticker::default();
        assert_eq!(t.due(0.0), 1);
        assert_eq!(t.due(5000.0), MAX_CATCH_UP);
        assert_eq!(t.due(5010.0), 0);
        assert_eq!(t.due(5050.0), 1);
    }
}
