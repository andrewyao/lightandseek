//! The running app: the session, the controls, the camera, the GPU, and the
//! signals the Leptos chrome reads.
//!
//! Frames are applied in the socket handler, which also pumps the 50 ms
//! input clock, so a background tab whose rAF is throttled still tracks the
//! room and keeps sending input. rAF only draws.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::Duration;

use client::draw;
use client::gait::Gaits;
use client::input::{Controls, Ticker};
use client::minimap::{self, Minimap};
use client::music::Mood;
use client::sound::{self, Ears};
use client::touch::Touches;
use client::ui::{self, Camera, Hud, Screen};
use game::{Event, LobbyConfig, Mode, Phase};
use leptos::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::audio::Audio;
use crate::collab::{Got, Session, Socket};

pub type Shared = Rc<RefCell<Play>>;

const TOAST_MS: f64 = 3000.0;
/// What the arena announces stays up longer: it says what to do.
const NOTICE_MS: f64 = 6000.0;
const MAX_DPR: f64 = 2.0;
/// How often the frame-rate readout refreshes.
const PERF_EVERY_MS: f64 = 250.0;

pub fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0.0, |p| p.now())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lobby {
    pub is_host: bool,
    pub config: LobbyConfig,
    pub roster: Vec<String>,
    /// Humans connected now.
    pub humans: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub text: String,
    pub until_ms: f64,
}

/// Plain copies of app state for the chrome.
#[derive(Copy, Clone, Debug)]
pub struct Ui {
    pub screen: RwSignal<Screen>,
    pub gpu: RwSignal<String>,
    pub lobby: RwSignal<Option<Lobby>>,
    /// The room's last refusal, cleared by the next roster change.
    pub refused: RwSignal<Option<String>>,
    pub hud: RwSignal<Option<Hud>>,
    pub winner: RwSignal<Option<String>>,
    pub toasts: RwSignal<Vec<Toast>>,
    /// You left the round and wait in the lobby for the next one.
    pub bench: RwSignal<Option<ui::Bench>>,
    /// The touch stick's knob from its centre, in CSS pixels.
    pub stick: RwSignal<[f64; 2]>,
    pub sound: RwSignal<bool>,
    pub music: RwSignal<bool>,
    pub minimap: RwSignal<Option<Minimap>>,
    /// Frames a second and triangles a frame, for the corner readout.
    pub perf: RwSignal<String>,
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            screen: RwSignal::new(Screen::Connecting),
            gpu: RwSignal::new("starting GPU".into()),
            lobby: RwSignal::new(None),
            refused: RwSignal::new(None),
            hud: RwSignal::new(None),
            winner: RwSignal::new(None),
            toasts: RwSignal::new(Vec::new()),
            bench: RwSignal::new(None),
            stick: RwSignal::new([0.0, 0.0]),
            sound: RwSignal::new(true),
            music: RwSignal::new(true),
            minimap: RwSignal::new(None),
            perf: RwSignal::new(String::new()),
        }
    }
}

fn set<T: PartialEq + Send + Sync + 'static>(s: RwSignal<T>, v: T) {
    if s.with_untracked(|old| *old != v) {
        s.set(v);
    }
}

#[derive(Debug)]
pub struct Play {
    pub ui: Ui,
    pub session: Session,
    pub controls: Controls,
    pub touches: Touches,
    /// The last pointer was a finger, so a tap is not a request to lock the
    /// mouse.
    pub touched: bool,
    ticker: Ticker,
    pub camera: Camera,
    /// The spectator camera's turn away from behind its target.
    pub orbit_yaw: f32,
    /// Last frame's camera distance; None restarts it at its full reach.
    zoom: Option<draw::Zoom>,
    gaits: Gaits,
    /// Turn the controls to face the avatar's spawn once it appears.
    align: bool,
    pub gpu: Option<lightrender::Gpu>,
    pub gpu_status: String,
    pub canvas: Option<HtmlCanvasElement>,
    size: [u32; 2],
    toasts: Vec<Toast>,
    pub audio: Audio,
    ears: Ears,
    /// Left the running round: shown the lobby until the next round starts.
    pub benched: bool,
    /// When `ui.perf` last changed.
    perf_at: f64,
    /// When each frame of the last second was drawn.
    frames: VecDeque<f64>,
    /// Triangles in the last frame drawn.
    triangles: u64,
}

impl Play {
    pub fn new(ui: Ui, session: Session) -> Play {
        Play {
            ui,
            session,
            controls: Controls::default(),
            touches: Touches::default(),
            touched: false,
            ticker: Ticker::default(),
            camera: Camera::Follow,
            orbit_yaw: 0.0,
            zoom: None,
            gaits: Gaits::default(),
            align: true,
            gpu: None,
            gpu_status: "starting".into(),
            canvas: None,
            size: [0, 0],
            toasts: Vec::new(),
            audio: Audio::new(),
            ears: Ears::default(),
            benched: false,
            perf_at: f64::NEG_INFINITY,
            frames: VecDeque::new(),
            triangles: 0,
        }
    }

    /// Applies one frame. False means the socket broke the protocol.
    fn on_frame(&mut self, bytes: &[u8]) -> bool {
        let now = now_ms();
        let host = self.session.replica().and_then(|r| r.view(now).host);
        let event = match self.session.receive(bytes, now) {
            Err(_) => return false,
            Ok(Got::Welcome) => {
                self.align = true;
                None
            }
            Ok(Got::Full) => {
                crate::collab::leave_notice(&format!(
                    "The server is running its limit of {} rooms, so #{} could not start. Join one below.",
                    game::rooms::MAX_ROOMS,
                    self.session.room
                ));
                crate::collab::go_home();
                return true;
            }
            Ok(Got::Event(e)) => e,
        };
        if let Some(e) = &event {
            self.hear(e, now);
        }
        match event {
            Some(Event::RoundStart) => {
                self.benched = false;
                self.align = true;
                self.camera = Camera::Follow;
                self.zoom = None;
            }
            Some(Event::Caught { hider, .. }) => {
                let (roster, mode) = self.session.replica().map_or_else(Default::default, |r| {
                    let v = r.view(now);
                    (v.roster.to_vec(), v.config.mode)
                });
                self.toasts.push(Toast {
                    text: ui::caught(&ui::name_of(&roster, hider), mode),
                    until_ms: now + TOAST_MS,
                });
            }
            Some(Event::Thawed { hider, by }) => {
                let roster = self.session.replica().map(|r| r.view(now).roster.to_vec());
                let roster = roster.unwrap_or_default();
                self.toasts.push(Toast {
                    text: ui::thawed(&ui::name_of(&roster, hider), &ui::name_of(&roster, by)),
                    until_ms: now + TOAST_MS,
                });
            }
            Some(Event::Died { hider, cause }) => {
                let roster = self.session.replica().map(|r| r.view(now).roster.to_vec());
                let name = ui::name_of(&roster.unwrap_or_default(), hider);
                self.toasts.push(Toast {
                    text: ui::death(&name, cause),
                    until_ms: now + TOAST_MS,
                });
            }
            Some(Event::Shot { by }) => self.gaits.draws.shot(by, now),
            Some(Event::Downed { player, by }) => {
                let (roster, mode) = self.session.replica().map_or_else(Default::default, |r| {
                    let v = r.view(now);
                    (v.roster.to_vec(), v.config.mode)
                });
                let (player, by) = (ui::name_of(&roster, player), ui::name_of(&roster, by));
                self.toasts.push(Toast {
                    text: if mode == Mode::Arena {
                        ui::knocked_out(&player, &by)
                    } else {
                        ui::downed(&player, &by)
                    },
                    until_ms: now + TOAST_MS,
                });
            }
            Some(Event::Wounded { player, by, left }) => {
                let roster = self.session.replica().map(|r| r.view(now).roster.to_vec());
                let roster = roster.unwrap_or_default();
                self.toasts.push(Toast {
                    text: ui::wounded(
                        &ui::name_of(&roster, player),
                        &ui::name_of(&roster, by),
                        left,
                    ),
                    until_ms: now + TOAST_MS,
                });
            }
            Some(Event::Notice(notice)) => self.toasts.push(Toast {
                text: ui::notice(notice),
                until_ms: now + NOTICE_MS,
            }),
            Some(Event::Refused(why)) => self.ui.refused.set(Some(ui::refusal(why))),
            Some(Event::Roster) => {
                self.ui.refused.set(None);
                let news = self
                    .session
                    .replica()
                    .and_then(|r| ui::new_host(host, &r.view(now)));
                if let Some(text) = news {
                    self.toasts.push(Toast {
                        text,
                        until_ms: now + TOAST_MS,
                    });
                }
            }
            Some(Event::RoundEnd { .. } | Event::Replaced) | None => {}
        }
        self.pump(now);
        true
    }

    fn hear(&mut self, e: &Event, now: f64) {
        let Some(r) = self.session.replica() else {
            return;
        };
        let view = r.view(now);
        let at = sound::listener(&view, self.camera.resolve(&view));
        if let Some(cue) = sound::event(&view, at, e) {
            self.audio.play(cue);
        }
    }

    /// Plays what your own avatar did since the last frame, and keeps the
    /// music in step with the game.
    fn listen(&mut self, now: f64) {
        let Some(r) = self.session.replica() else {
            self.audio.music(None);
            return;
        };
        let view = r.view(now);
        for cue in self.ears.hear(&view, now) {
            self.audio.play(cue);
        }
        self.audio.music(Some(Mood::of(&view)));
    }

    /// Sends every input tick that is due: one per 50 ms, zero moves too.
    fn pump(&mut self, now: f64) {
        for _ in 0..self.ticker.due(now) {
            let Some(r) = self.session.replica_mut() else {
                continue;
            };
            if self.align
                && let Some(me) = r.view(now).me
            {
                self.controls.set_yaw(me.body.yaw);
                self.align = false;
            }
            let (mv, yaw) = self.controls.intent();
            let view = r.view(now);
            let auto = view.arms.is_some_and(|a| a.weapon.spec().auto.is_some());
            let (jump, shoot) = (self.controls.take_jump(), self.controls.take_shoot(auto));
            let archer = view
                .me
                .filter(|m| m.armed.is_some() && m.status == game::Status::Active);
            if let Some(me) = archer.filter(|_| shoot) {
                self.gaits.draws.press(me.id, now);
            }
            if let Some(f) = r.input(mv, yaw, jump, shoot) {
                self.session.send(&f);
            }
        }
    }

    /// Draws one animation frame.
    fn frame(&mut self, now: f64) {
        self.controls.spin(now);
        self.pump(now);
        self.listen(now);
        self.fit_canvas();
        let Some(gpu) = &mut self.gpu else { return };
        let aspect = gpu.aspect();
        let view = self.session.replica().map(|r| r.view(now));
        let Some((view, world)) = view.and_then(|v| v.world.map(|w| (v, w))) else {
            let mut cam = lightrender::OrbitCamera::new(glam::Vec3::ZERO);
            cam.yaw = (now / 9000.0) as f32;
            let empty = lightrender::SceneDraw {
                instances: &[],
                models: &[],
                figures: &[],
                wedges: &[],
                veils: &[],
                lights: &[],
                env: lightrender::Environment::default(),
                seconds: 0.0,
            };
            gpu.draw(&cam.view(aspect), &empty);
            let triangles = gpu.triangles();
            self.drew(now, triangles);
            return;
        };
        if view.blind() {
            return;
        }
        let avatars = draw::avatars(&view);
        self.gaits.update(&avatars, view.config.mode, now);
        let mode = self.camera.resolve(&view);
        let cam = match mode {
            Camera::Follow => view.me.map(|me| lightrender::FollowCamera {
                look: self.controls.look(),
                ..draw::follow(me.body, self.controls.intent().1)
            }),
            Camera::Spectate(id) => avatars
                .iter()
                .find(|a| a.id == id)
                .map(|a| draw::orbit(a.body, a.body.yaw + self.orbit_yaw)),
        };
        let cam = cam.unwrap_or_else(|| draw::orbit(game::Body::default(), self.orbit_yaw));
        let zoom = draw::Zoom::next(self.zoom, draw::free_distance(world, &cam), now);
        self.zoom = Some(zoom);
        let own = view.me.filter(|_| mode == Camera::Follow).map(|me| me.id);
        let (camera, scene) = draw::shot(world, &avatars, &cam, zoom, own, aspect, &self.gaits);
        let mut scene = scene
            .with_supplies(view.zone, &view.food, &view.flasks, &view.racks)
            .with_hazard(view.hazard, world)
            .with_pedestals(world, view.config.mode, view.phase)
            .with_reach(view.tuning.catch_dist)
            .with_mode(view.config.mode)
            .with_flights(&view.flights);
        if let Some(arms) = view.arms
            && let Some(me) = view.me.filter(|m| m.status == game::Status::Active)
        {
            scene = scene.with_aim(me.body, arms.weapon, view.tuning);
        }
        gpu.draw(&camera, &scene.draw());
        let triangles = gpu.triangles();
        self.drew(now, triangles);
    }

    /// Counts a drawn frame for the readout.
    fn drew(&mut self, now: f64, triangles: u64) {
        self.triangles = triangles;
        self.frames.push_back(now);
        while self.frames.front().is_some_and(|t| now - t > 1000.0) {
            self.frames.pop_front();
        }
    }

    fn fit_canvas(&mut self) {
        let Some(c) = &self.canvas else { return };
        let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio().min(MAX_DPR));
        let w = (f64::from(c.client_width()) * dpr).round().max(1.0) as u32;
        let h = (f64::from(c.client_height()) * dpr).round().max(1.0) as u32;
        if [w, h] != self.size {
            c.set_width(w);
            c.set_height(h);
            self.size = [w, h];
            if let Some(g) = &mut self.gpu {
                g.resize(w, h);
            }
        }
    }

    /// Tab: watch the next active player.
    pub fn cycle_camera(&mut self) {
        if let Some(r) = self.session.replica() {
            self.camera = self.camera.cycle(&r.view(now_ms()));
            self.zoom = None;
        }
    }

    pub fn send_all(&self, frames: &[game::Frame]) {
        for f in frames {
            self.session.send(f);
        }
    }

    pub fn to_lobby(&self) {
        self.session.send(&game::Replica::to_lobby());
    }

    /// Leaves the running round for the room's lobby. A spectator with no
    /// avatar only changes what it sees.
    pub fn sit_out(&mut self) {
        let playing = self
            .session
            .replica()
            .is_some_and(|r| r.view(now_ms()).me.is_some());
        if playing {
            self.session.send(&game::Replica::sit_out());
        }
        self.benched = true;
    }

    /// Back from the benched lobby to watching the round.
    pub fn watch(&mut self) {
        self.benched = false;
    }
}

/// Leaves the room for the home page. The room closes the socket in reply,
/// and `lost` goes home then; the timer covers a room that never answers.
pub fn leave_room(sh: &Shared) {
    let welcomed = {
        let mut p = sh.borrow_mut();
        let welcomed = p.session.replica().is_some();
        p.session.leave();
        welcomed
    };
    if welcomed {
        set_timeout(crate::collab::go_home, Duration::from_secs(1));
    } else {
        crate::collab::go_home();
    }
}

/// `fps` frames a second, drawing `triangles` each, as the corner shows it.
fn perf_line(fps: usize, triangles: u64) -> String {
    let tris = match triangles {
        0..1_000 => triangles.to_string(),
        1_000..1_000_000 => format!("{:.1}k", triangles as f64 / 1e3),
        _ => format!("{:.2}M", triangles as f64 / 1e6),
    };
    format!("{fps} fps · {tris} triangles")
}

/// Copies app state into the chrome's signals. Call with no borrow held.
pub fn sync(sh: &Shared) {
    let now = now_ms();
    let mut p = sh.borrow_mut();
    p.toasts.retain(|t| t.until_ms > now);
    let ui = p.ui;
    let toasts = p.toasts.clone();
    let gpu = p.gpu_status.clone();
    let camera = p.camera;
    let (sound, music) = (p.audio.sound_on(), p.audio.music_on());
    let yaw = p.controls.intent().1;
    if p.session
        .replica()
        .is_some_and(|r| r.view(now).phase == Phase::Lobby)
    {
        p.benched = false;
    }
    let benched = p.benched;
    let perf = (now - p.perf_at >= PERF_EVERY_MS).then(|| perf_line(p.frames.len(), p.triangles));
    if perf.is_some() {
        p.perf_at = now;
    }
    let (screen, lobby, bench, hud, winner, camera, map) = match p.session.replica() {
        None => (Screen::Connecting, None, None, None, None, camera, None),
        Some(r) => {
            let view = r.view(now);
            let camera = camera.resolve(&view);
            let lobby = Lobby {
                is_host: view.host == Some(view.you),
                config: view.config,
                roster: view
                    .roster
                    .iter()
                    .map(|m| ui::roster_line(m, view.you, view.host))
                    .collect(),
                humans: ui::humans_here(view.roster),
            };
            let winner = match view.phase {
                Phase::Results {
                    winner, champion, ..
                } => Some(ui::winner(winner, view.config.mode, champion, view.roster)),
                _ => None,
            };
            (
                Screen::of(Some(&view)).benched(benched),
                Some(lobby),
                benched.then(|| ui::bench(&view)),
                Some(ui::hud(&view, camera)),
                winner,
                camera,
                minimap::build(&view, yaw),
            )
        }
    };
    p.camera = camera;
    drop(p);
    set(ui.screen, screen);
    set(ui.lobby, lobby);
    set(ui.hud, hud);
    set(ui.winner, winner);
    set(ui.minimap, map);
    set(
        ui.toasts,
        if screen.shows_toasts() {
            toasts
        } else {
            Vec::new()
        },
    );
    set(ui.gpu, gpu);
    set(ui.sound, sound);
    set(ui.music, music);
    set(ui.bench, bench);
    if let Some(perf) = perf {
        set(ui.perf, perf);
    }
}

/// Opens a socket to the room and keeps reopening it with backoff.
pub fn connect(sh: &Shared) {
    let url = crate::collab::url(&sh.borrow().session.room);
    let w: Weak<RefCell<Play>> = Rc::downgrade(sh);
    let (w1, w2, w3) = (w.clone(), w.clone(), w);
    let socket = Socket::open(
        &url,
        Rc::new(move || {
            if let Some(sh) = w1.upgrade() {
                sh.borrow().session.opened();
            }
        }),
        Rc::new(move |bytes: Vec<u8>| {
            if let Some(sh) = w2.upgrade() {
                let ok = sh.borrow_mut().on_frame(&bytes);
                if !ok {
                    lost(&sh);
                }
                sync(&sh);
            }
        }),
        Rc::new(move || {
            if let Some(sh) = w3.upgrade() {
                lost(&sh);
            }
        }),
    );
    match socket {
        Some(s) => sh.borrow_mut().session.attach(s),
        None => lost(sh),
    }
}

fn lost(sh: &Shared) {
    if sh.borrow().session.leaving {
        crate::collab::go_home();
        return;
    }
    let wait = sh.borrow_mut().session.closed();
    sync(sh);
    let sh = sh.clone();
    set_timeout(move || connect(&sh), Duration::from_millis(u64::from(wait)));
}

/// Draws every animation frame for the life of the page.
pub fn animate(sh: Shared) {
    fn tick(sh: Shared) {
        request_animation_frame(move || {
            sh.borrow_mut().frame(now_ms());
            sync(&sh);
            tick(sh);
        });
    }
    tick(sh);
}
