use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use client::input::Dir;
use client::minimap;
use client::rooms;
use client::ui::{self, Camera, Screen};
use game::rooms::Listing;
use game::{Difficulty, LobbyConfig, Mode, Replica, SceneKind};
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use lightaudio::web::Mixer;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Element, KeyboardEvent, MouseEvent, PointerEvent};

use crate::audio;
use crate::collab::{self, Session};
use crate::debug;
use crate::play::{self, Play, Shared, Ui};

type Sv = StoredValue<Shared, LocalStorage>;

const NAME_KEY: &str = "lightseek.name";
/// Spectator orbit radians per pixel of drag.
const ORBIT_PER_PX: f32 = 0.006;
/// A finger drag turns this many times as far as the same mouse travel.
const TOUCH_TURN: f64 = 1.6;

fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn load_name() -> String {
    local_storage()
        .and_then(|s| s.get_item(NAME_KEY).ok().flatten())
        .unwrap_or_default()
}

fn save_name(name: &str) {
    if let Some(s) = local_storage() {
        let _ = s.set_item(NAME_KEY, name);
    }
}

fn typing_into(e: &KeyboardEvent) -> bool {
    e.target()
        .and_then(|t| t.dyn_into::<Element>().ok())
        .is_some_and(|el| matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA"))
}

fn pointer_locked() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.pointer_lock_element())
        .is_some()
}

fn on_key(sv: Sv, e: &KeyboardEvent, down: bool) {
    if down {
        sv.with_value(|sh| sh.borrow_mut().audio.wake());
    }
    if typing_into(e) {
        return;
    }
    if e.code() == "KeyM" {
        if down && !e.repeat() {
            sv.with_value(|sh| {
                let audio = &mut sh.borrow_mut().audio;
                let on = !audio.music_on();
                audio.set_music(on);
            });
        }
        return;
    }
    if e.code() == "Tab" {
        e.prevent_default();
        if down {
            sv.with_value(|sh| sh.borrow_mut().cycle_camera());
        }
        return;
    }
    if let Some(d) = Dir::of_code(&e.code()) {
        e.prevent_default();
        sv.with_value(|sh| sh.borrow_mut().controls.key(d, down));
    }
    if e.code() == "Space" && !on_button(e) {
        e.prevent_default();
        sv.with_value(|sh| sh.borrow_mut().controls.jump(down));
    }
    if e.code() == "KeyF" {
        sv.with_value(|sh| sh.borrow_mut().controls.shoot(down));
    }
}

/// A left click shoots once the mouse is locked to look; the click that
/// locks it does not.
fn on_click_shoot(sv: Sv, e: &MouseEvent, down: bool) {
    if e.button() == 0 && (!down || pointer_locked()) {
        sv.with_value(|sh| sh.borrow_mut().controls.shoot(down));
    }
}

/// Space on a focused button presses it; leave that alone.
fn on_button(e: &KeyboardEvent) -> bool {
    e.target()
        .and_then(|t| t.dyn_into::<Element>().ok())
        .is_some_and(|el| el.tag_name() == "BUTTON")
}

/// Mouse travel turns you, or circles a spectator's camera. Pointer lock
/// reports travel without a button; otherwise a held button drags.
fn on_mouse(sv: Sv, e: &MouseEvent) {
    if !pointer_locked() && e.buttons() & 1 == 0 {
        return;
    }
    let (dx, dy) = (f64::from(e.movement_x()), f64::from(e.movement_y()));
    sv.with_value(|sh| look(&mut sh.borrow_mut(), dx, dy));
}

/// Pixels of drag turn you, or circle a spectator's camera.
fn look(p: &mut Play, dx: f64, dy: f64) {
    match p.camera {
        Camera::Follow if !p.controls.scripted() => p.controls.turn(dx, dy),
        Camera::Follow => {}
        Camera::Spectate(_) => p.orbit_yaw -= dx as f32 * ORBIT_PER_PX,
    }
}

#[derive(Copy, Clone)]
enum Finger {
    Down,
    Move,
    Up,
}

/// A finger on the canvas: the left thumb steers, other fingers look.
fn on_touch(sv: Sv, e: &PointerEvent, finger: Finger) {
    if e.pointer_type() != "touch" {
        return;
    }
    e.prevent_default();
    let (id, x, y) = (
        e.pointer_id(),
        f64::from(e.client_x()),
        f64::from(e.client_y()),
    );
    let (ui, knob) = sv.with_value(|sh| {
        let mut p = sh.borrow_mut();
        p.touched = true;
        match finger {
            Finger::Down => {
                let height = p
                    .canvas
                    .as_ref()
                    .map_or(0.0, |c| f64::from(c.client_height()));
                p.touches.down(id, x, y, height);
                if let Some(c) = &p.canvas {
                    let _ = c.set_pointer_capture(id);
                }
            }
            Finger::Move => {
                if let Some((dx, dy)) = p.touches.moved(id, x, y) {
                    look(&mut p, dx * TOUCH_TURN, dy * TOUCH_TURN);
                }
            }
            Finger::Up => p.touches.up(id),
        }
        let stick = p.touches.stick();
        p.controls.stick(stick);
        (p.ui, p.touches.knob())
    });
    if ui.stick.with_untracked(|k| *k != knob) {
        ui.stick.set(knob);
    }
}

/// The on-screen Shoot button, pressed or let go.
fn shoot_button(sv: Sv, e: &PointerEvent, down: bool) {
    e.prevent_default();
    sv.with_value(|sh| sh.borrow_mut().controls.shoot(down));
}

/// The on-screen Jump button, pressed or let go.
fn jump_button(sv: Sv, e: &PointerEvent, down: bool) {
    e.prevent_default();
    sv.with_value(|sh| sh.borrow_mut().controls.jump(down));
}

/// A new player names themselves first. A shared room URL then opens that
/// room straight away; otherwise Home opens.
#[component]
pub fn App() -> impl IntoView {
    let hash = web_sys::window()
        .and_then(|w| w.location().hash().ok())
        .unwrap_or_default();
    let hash_change = window_event_listener(ev::hashchange, move |_| {
        if let Some(w) = web_sys::window() {
            let _ = w.location().reload();
        }
    });
    on_cleanup(move || hash_change.remove());
    let target = rooms::room_from_hash(&hash);
    let saved = load_name();
    let named = !saved.trim().is_empty();
    let entered = RwSignal::new(target.clone().filter(|r| named || collab::has_resume(r)));
    let name = RwSignal::new(saved);
    let naming = RwSignal::new(!named);
    let target = StoredValue::new(target);
    let named = Callback::new(move |n: String| {
        save_name(&n);
        name.set(n);
        naming.set(false);
        if let Some(room) = target.get_value() {
            entered.set(Some(room));
        }
    });
    move || match entered.get() {
        Some(room) => view! { <RoomView room/> }.into_any(),
        None if naming.get() => view! { <NameForm name done=named/> }.into_any(),
        None => view! { <Home name naming entered/> }.into_any(),
    }
}

#[component]
fn NameForm(name: RwSignal<String>, done: Callback<String>) -> impl IntoView {
    let draft = RwSignal::new(name.get_untracked());
    let blank = move || draft.get().trim().is_empty();
    view! {
        <main class="app home">
            <form
                class="card lobby join-panel"
                data-testid="name-panel"
                on:submit=move |e| {
                    e.prevent_default();
                    if !blank() {
                        done.run(draft.get_untracked().trim().to_owned());
                    }
                }
            >
                <p class="eyebrow">"Light & Seek · Multiplayer"</p>
                <h1>"What's your name?"</h1>
                <Pitch/>
                <label class="row player-name">
                    <span class="label">"Name"</span>
                    <input
                        data-testid="name"
                        maxlength="24"
                        required
                        autofocus
                        prop:value=move || draft.get()
                        on:input=move |e| draft.set(event_target_value(&e))
                    />
                </label>
                <button class="start" data-testid="continue" disabled=blank>
                    "Continue"
                </button>
                <div class="room-footer centered">
                    <HomeAudio/>
                </div>
            </form>
        </main>
    }
}

/// What the game is, for someone arriving.
#[component]
fn Pitch() -> impl IntoView {
    view! {
        <p class="pitch" data-testid="pitch">
            "A multiplayer game of hide and seek. Seekers hunt, hiders run, and "
            "every mode changes what a catch means. Bots fill the empty seats."
        </p>
    }
}

/// The sound and music switches.
#[component]
fn AudioSwitches(
    sound: Signal<bool>,
    music: Signal<bool>,
    flip_sound: Callback<()>,
    flip_music: Callback<()>,
) -> impl IntoView {
    // On the name page they sit in its form, which a plain button submits.
    view! {
        <div class="audio-switches">
            <button
                type="button"
                class="quiet"
                data-testid="sound"
                aria-pressed=move || sound.get().to_string()
                on:mousedown=|e: MouseEvent| e.prevent_default()
                on:click=move |_| flip_sound.run(())
            >
                {move || if sound.get() { "🔊 Sound on" } else { "🔇 Sound off" }}
            </button>
            <button
                type="button"
                class="quiet"
                data-testid="music"
                aria-pressed=move || music.get().to_string()
                on:mousedown=|e: MouseEvent| e.prevent_default()
                on:click=move |_| flip_music.run(())
            >
                {move || if music.get() { "♪ Music on" } else { "♪ Music off" }}
            </button>
        </div>
    }
}

/// The switches before any room. Nothing plays yet, so they only keep the
/// choice in `localStorage`, where the room's speakers read it.
#[component]
fn HomeAudio() -> impl IntoView {
    let mixer = StoredValue::new_local(Mixer::new(audio::APP));
    let sound = RwSignal::new(mixer.with_value(Mixer::sound_on));
    let music = RwSignal::new(mixer.with_value(Mixer::music_on));
    let flip_sound = Callback::new(move |()| {
        let on = !sound.get_untracked();
        mixer.update_value(|m| m.set_sound(on));
        sound.set(on);
    });
    let flip_music = Callback::new(move |()| {
        let on = !music.get_untracked();
        mixer.update_value(|m| m.set_music(on));
        music.set(on);
    });
    view! { <AudioSwitches sound=sound.into() music=music.into() flip_sound flip_music/> }
}

/// The switches in a room, on its own speakers.
#[component]
fn RoomAudio(sv: Sv, ui: Ui) -> impl IntoView {
    let flip_sound = Callback::new(move |()| {
        sv.with_value(|sh| {
            let audio = &mut sh.borrow_mut().audio;
            let on = !audio.sound_on();
            audio.set_sound(on);
        })
    });
    let flip_music = Callback::new(move |()| {
        sv.with_value(|sh| {
            let audio = &mut sh.borrow_mut().audio;
            let on = !audio.music_on();
            audio.set_music(on);
        })
    });
    view! { <AudioSwitches sound=ui.sound.into() music=ui.music.into() flip_sound flip_music/> }
}

/// How often the home page asks for the room list.
const LIST_EVERY: Duration = Duration::from_secs(3);

async fn fetch_listing() -> Option<Listing> {
    let window = web_sys::window()?;
    let resp = JsFuture::from(window.fetch_with_str(&collab::rooms_url()))
        .await
        .ok()?
        .dyn_into::<web_sys::Response>()
        .ok()?;
    if !resp.ok() {
        return None;
    }
    let text = JsFuture::from(resp.text().ok()?).await.ok()?.as_string()?;
    serde_json::from_str(&text).ok()
}

/// A new game, or a room to join. Looking does not open a game socket or
/// take a seat; pressing a button enters the room under the player's name.
/// The first one into a room hosts it.
#[component]
fn Home(
    name: RwSignal<String>,
    naming: RwSignal<bool>,
    entered: RwSignal<Option<String>>,
) -> impl IntoView {
    let listing = RwSignal::new(None::<Listing>);
    let notice = RwSignal::new(collab::take_notice());
    let pending = RwSignal::new(false);
    let refresh = move || {
        if pending.get_untracked() {
            return;
        }
        pending.set(true);
        spawn_local(async move {
            let got = fetch_listing().await;
            if pending.try_set(false).is_some() {
                return;
            }
            if listing.get_untracked() != got {
                listing.set(got);
            }
        });
    };
    refresh();
    if let Ok(poll) = set_interval_with_handle(refresh, LIST_EVERY) {
        on_cleanup(move || poll.clear());
    }
    let status = move || {
        if pending.get() {
            "Finding rooms…"
        } else {
            "Cannot reach the server. Retrying…"
        }
    };
    // Pushes the room's shareable URL without reloading, then enters it.
    let enter = move |room: String| {
        if web_sys::window()
            .and_then(|w| w.history().ok())
            .is_some_and(|h| {
                h.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&format!("#{room}")))
                    .is_ok()
            })
        {
            entered.set(Some(room));
        } else {
            notice.set(Some("Could not open the room. Please try again.".into()));
        }
    };
    let actions = move || {
        let Some(l) = listing.get() else {
            return view! {
                <p class="availability" data-testid="room-count">{status}</p>
            }
            .into_any();
        };
        let (new, open) = rooms::choices(&l);
        let note = (new.is_none() && open.is_empty())
            .then_some("Every room is busy. Check back in a moment.");
        let label = if open.is_empty() {
            "Start Game"
        } else {
            "Start new Game"
        };
        let joins = open
            .into_iter()
            .map(|room| {
                let room = room.to_owned();
                let title = rooms::title(&room);
                view! {
                    <button
                        class="join"
                        data-testid=format!("room-{room}")
                        on:click=move |_| enter(room.clone())
                    >
                        {format!("Join {title}")}
                    </button>
                }
            })
            .collect_view();
        view! {
            <div class="actions" data-testid="rooms">
                {new
                    .map(|room| {
                        view! {
                            <button
                                class="start"
                                data-testid="create"
                                on:click=move |_| enter(room.clone())
                            >
                                {label}
                            </button>
                        }
                    })}
                {joins}
            </div>
            {note.map(|n| view! { <p class="availability" data-testid="room-count">{n}</p> })}
        }
        .into_any()
    };
    view! {
        <main class="app home">
            <section class="card lobby browser" data-testid="home">
                <h1 class="title">"Light & Seek"</h1>
                <Pitch/>
                <p class="refused" role="status" data-testid="home-refused">
                    {move || notice.get()}
                </p>
                {actions}
                <div class="room-footer centered">
                    <button
                        class="quiet name-chip"
                        data-testid="change-name"
                        title="Change name"
                        on:click=move |_| naming.set(true)
                    >
                        {move || format!("Playing as {}", name.get())}
                    </button>
                </div>
                <div class="room-footer centered">
                    <HomeAudio/>
                </div>
            </section>
        </main>
    }
}

/// One room: the canvas, the socket, and the room's chrome.
#[component]
fn RoomView(room: String) -> impl IntoView {
    let ui = Ui::new();
    let sh: Shared = Rc::new(RefCell::new(Play::new(
        ui,
        Session::new(room.clone(), load_name()),
    )));
    let sv: Sv = StoredValue::new_local(sh);
    let canvas = NodeRef::<html::Canvas>::new();
    let started = StoredValue::new(false);

    Effect::new(move |_| {
        let Some(el) = canvas.get() else { return };
        if started.get_value() {
            return;
        }
        started.set_value(true);
        let sh = sv.get_value();
        let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio().min(2.0));
        el.set_width((f64::from(el.client_width()) * dpr).max(1.0) as u32);
        el.set_height((f64::from(el.client_height()) * dpr).max(1.0) as u32);
        sh.borrow_mut().canvas = Some(el.clone());
        let gpu_sh = sh.clone();
        spawn_local(async move {
            gpu_sh.borrow_mut().gpu_status = "loading models".into();
            play::sync(&gpu_sh);
            let status = match art::ready().await {
                Err(e) => format!("models unavailable: {e}"),
                Ok(installed) => match lightrender::Gpu::from_canvas(el, installed).await {
                    Ok(gpu) => {
                        gpu_sh.borrow_mut().gpu = Some(gpu);
                        "ready".to_string()
                    }
                    Err(e) => format!("unavailable: {e}"),
                },
            };
            gpu_sh.borrow_mut().gpu_status = status;
            play::sync(&gpu_sh);
        });
        play::connect(&sh);
        debug::install(&sh);
        play::animate(sh);
    });

    let keys = window_event_listener(ev::keydown, move |e| on_key(sv, &e, true));
    let keys_up = window_event_listener(ev::keyup, move |e| on_key(sv, &e, false));
    // A mouse's press counts as a gesture that may start sound, but a touch
    // counts only as the finger lifts.
    let wake = window_event_listener(ev::pointerdown, move |_| {
        sv.with_value(|sh| sh.borrow_mut().audio.wake());
    });
    let wake_up = window_event_listener(ev::pointerup, move |_| {
        sv.with_value(|sh| sh.borrow_mut().audio.wake());
    });
    let blur = window_event_listener(ev::blur, move |_| {
        sv.with_value(|sh| sh.borrow_mut().controls.release_keys());
    });
    on_cleanup(move || {
        keys.remove();
        keys_up.remove();
        wake.remove();
        wake_up.remove();
        blur.remove();
    });

    let lock = move |_: MouseEvent| {
        let (follow, touched) = sv.with_value(|sh| {
            let p = sh.borrow();
            (p.camera == Camera::Follow, p.touched)
        });
        if follow
            && !touched
            && ui.screen.get_untracked() == Screen::Game
            && let Some(c) = canvas.get_untracked()
        {
            c.request_pointer_lock();
        }
    };

    // Leaving play for the lobby or the results frees a locked mouse, so
    // their buttons can be clicked.
    Effect::new(move |_| {
        if ui.screen.get() != Screen::Game
            && let Some(d) = web_sys::window().and_then(|w| w.document())
        {
            d.exit_pointer_lock();
        }
    });

    let room_label = rooms::title(&room);
    view! {
        <main class="app">
            <canvas
                node_ref=canvas
                class="stage"
                data-testid="stage"
                on:click=lock
                on:mousemove=move |e: MouseEvent| on_mouse(sv, &e)
                on:mousedown=move |e: MouseEvent| on_click_shoot(sv, &e, true)
                on:mouseup=move |e: MouseEvent| on_click_shoot(sv, &e, false)
                on:pointerdown=move |e: PointerEvent| on_touch(sv, &e, Finger::Down)
                on:pointermove=move |e: PointerEvent| on_touch(sv, &e, Finger::Move)
                on:pointerup=move |e: PointerEvent| on_touch(sv, &e, Finger::Up)
                on:pointercancel=move |e: PointerEvent| on_touch(sv, &e, Finger::Up)
                on:contextmenu=move |e: MouseEvent| e.prevent_default()
            ></canvas>
            {move || match ui.screen.get() {
                Screen::Connecting => {
                    view! {
                        <section class="card center" data-testid="connecting">
                            {format!("Connecting to {room_label}…")}
                        </section>
                    }
                        .into_any()
                }
                Screen::Lobby => view! { <LobbyPanel sv ui room=room.clone()/> }.into_any(),
                Screen::Game => view! { <HudPanel sv ui/> }.into_any(),
                Screen::Results => view! { <ResultsPanel sv ui/> }.into_any(),
            }}
            <ul class="toasts" data-testid="toasts">
                {move || {
                    ui.toasts
                        .get()
                        .into_iter()
                        .map(|t| view! { <li>{t.text}</li> })
                        .collect_view()
                }}
            </ul>
            <footer class="status" data-testid="gpu-status">
                <div class="perf" data-testid="perf">{move || ui.perf.get()}</div>
                {move || format!("GPU {}", ui.gpu.get())}
                {move || ui.hud.with(|h| h.as_ref().and_then(|h| h.credit)).map(|c| view! {
                    <div data-testid="map-credit-round">{c}</div>
                })}
            </footer>
        </main>
    }
}

#[component]
fn PlayersStepper(config: Signal<LobbyConfig>, send: Callback<LobbyConfig>) -> impl IntoView {
    let step = move |up: bool| ui::players_stepped(config.get(), up);
    view! {
        <div class="stepper">
            <button
                aria-label="Decrease Players"
                data-testid="players-minus"
                disabled=move || step(false).is_none()
                on:click=move |_| {
                    if let Some(c) = step(false) {
                        send.run(c);
                    }
                }
            >
                "−"
            </button>
            <output data-testid="players">{move || config.get().players}</output>
            <button
                aria-label="Increase Players"
                data-testid="players-plus"
                disabled=move || step(true).is_none()
                on:click=move |_| {
                    if let Some(c) = step(true) {
                        send.run(c);
                    }
                }
            >
                "+"
            </button>
        </div>
    }
}

fn scene_name(scene: Option<SceneKind>) -> &'static str {
    match scene {
        None => "Random",
        Some(SceneKind::Park) => "Park",
        Some(SceneKind::City) => "City",
        Some(SceneKind::Kitchen) => "Kitchen",
        Some(SceneKind::Carnival) => "Carnival",
        Some(SceneKind::Forest) => "Forest",
        Some(SceneKind::River) => "River",
        Some(SceneKind::Arena) => "Arena",
        Some(SceneKind::Royale) => "Island",
        Some(SceneKind::Warfront) => "Battlefield",
        Some(SceneKind::Cornucopia) => "Cornucopia",
        Some(SceneKind::LivingRoom) => "Christmas",
        Some(SceneKind::Sydney) => "Sydney",
    }
}

/// A scene button's label. With no scene chosen, a mode with a home scene
/// plays there, and the button says so.
fn scene_label(scene: Option<SceneKind>, mode: Mode) -> String {
    match (scene, mode.home_scene()) {
        (None, Some(home)) => format!("Auto: {}", scene_name(Some(home))),
        _ => scene_name(scene).to_string(),
    }
}

const SCENES: [Option<SceneKind>; 13] = [
    None,
    Some(SceneKind::Park),
    Some(SceneKind::City),
    Some(SceneKind::Kitchen),
    Some(SceneKind::Carnival),
    Some(SceneKind::Forest),
    Some(SceneKind::River),
    Some(SceneKind::Arena),
    Some(SceneKind::Royale),
    Some(SceneKind::Warfront),
    Some(SceneKind::Cornucopia),
    Some(SceneKind::LivingRoom),
    Some(SceneKind::Sydney),
];

#[component]
fn LobbyPanel(sv: Sv, ui: Ui, room: String) -> impl IntoView {
    let server = Signal::derive(move || ui.lobby.get().map(|l| l.config).unwrap_or_default());
    // The host's latest edit, shown until the room echoes it back. Without it,
    // a second edit made before the first echo starts from the stale config
    // and silently undoes the first.
    let draft = RwSignal::new(None::<LobbyConfig>);
    Effect::new(move |_| {
        if draft.get_untracked() == Some(server.get()) {
            draft.set(None);
        }
    });
    let config = Signal::derive(move || draft.get().unwrap_or_else(|| server.get()));
    let is_host = move || ui.lobby.get().is_some_and(|l| l.is_host);
    // Memoized, so the note's countdown does not rebuild the button under it.
    let is_benched = Memo::new(move |_| ui.bench.with(Option::is_some));
    let send = Callback::new(move |c: LobbyConfig| {
        draft.set(Some(c));
        if !is_benched.get_untracked() {
            sv.with_value(|sh| sh.borrow().send_all(&[Replica::configure(c)]));
        }
    });
    let begin = move || {
        let frames = ui::start_frames(draft.get_untracked(), is_benched.get_untracked());
        sv.with_value(|sh| sh.borrow().send_all(&frames));
    };
    // Edits still waiting when the room is about to start the next round by
    // itself start it instead.
    let ending = Memo::new(move |_| ui.bench.with(|b| b.as_ref().is_some_and(|b| b.ending)));
    Effect::new(move |_| {
        if ending.get() && draft.with(Option::is_some) && is_host() {
            begin();
        }
    });
    let number = |e: &ev::Event| event_target_value(e).trim().parse::<u64>().ok();
    let share = web_sys::window()
        .and_then(|w| w.location().href().ok())
        .unwrap_or_default();
    let copied = RwSignal::new(None);

    let host_controls = move || {
        view! {
            <fieldset class="controls" data-testid="host-controls">
                <div class="row choice">
                    <span class="label">"Mode"</span>
                    {Mode::ALL
                        .into_iter()
                        .map(|m| {
                            view! {
                                <button
                                    aria-pressed=move || (config.get().mode == m).to_string()
                                    class:on=move || config.get().mode == m
                                    data-testid=format!("mode-{}", ui::mode_name(m).to_lowercase())
                                    title=ui::mode_note(m)
                                    on:click=move |_| {
                                        send.run(ui::fitted(LobbyConfig { mode: m, ..config.get() }))
                                    }
                                >
                                    {ui::mode_name(m)}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                <p class="note" data-testid="mode-note">
                    {move || ui::mode_note(config.get().mode)}
                </p>
                <div class="row choice">
                    <span class="label">"Bots"</span>
                    {Difficulty::ALL
                        .into_iter()
                        .map(|k| {
                            view! {
                                <button
                                    aria-pressed=move || (config.get().bot_skill == k).to_string()
                                    class:on=move || config.get().bot_skill == k
                                    data-testid=format!("skill-{}", ui::skill_name(k).to_lowercase())
                                    title=ui::skill_note(k)
                                    on:click=move |_| {
                                        send.run(LobbyConfig { bot_skill: k, ..config.get() })
                                    }
                                >
                                    {ui::skill_name(k)}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                <p class="note" data-testid="skill-note">
                    {move || ui::skill_note(config.get().bot_skill)}
                </p>
                <p class="split" data-testid="split">{move || ui::split(config.get())}</p>
                <label class="row balance">
                    <span class="label">"Hiders ← Balance → Seekers"</span>
                    <input
                        type="range"
                        min="-100"
                        max="100"
                        step="5"
                        data-testid="balance"
                        prop:value=move || config.get().balance.to_string()
                        on:input=move |e| {
                            if let Ok(v) = event_target_value(&e).parse::<f64>() {
                                send.run(ui::balanced(config.get(), v));
                            }
                        }
                    />
                    <output data-testid="balance-value">
                        {move || ui::balance_label(config.get().balance)}
                    </output>
                </label>
                <details>
                    <summary>"Advanced"</summary>
                    <div class="row choice">
                        <span class="label">"Scene"</span>
                        {SCENES
                            .into_iter()
                            .map(|s| {
                                view! {
                                    <button
                                        aria-pressed=move || (config.get().scene == s).to_string()
                                        class:on=move || config.get().scene == s
                                        data-testid=format!("scene-{}", scene_name(s).to_lowercase())
                                        on:click=move |_| {
                                            send.run(ui::fitted(LobbyConfig { scene: s, ..config.get() }))
                                        }
                                    >
                                        {move || scene_label(s, config.get().mode)}
                                    </button>
                                }
                            })
                            .collect_view()}
                    </div>
                    {move || config.get().scene.and_then(ui::map_credit).map(|c| view! {
                        <p class="note" data-testid="map-credit">{c}</p>
                    })}
                    <label class="row">
                        <span class="label">"Seed"</span>
                        <input
                            data-testid="seed"
                            placeholder="random"
                            prop:value=move || config.get().seed.map(|s| s.to_string()).unwrap_or_default()
                            on:change=move |e| send.run(LobbyConfig { seed: number(&e), ..config.get() })
                        />
                    </label>
                    <label class="row">
                        <span class="label">"Hide (s)"</span>
                        <input
                            type="number"
                            min="1"
                            max="255"
                            data-testid="hide-secs"
                            prop:value=move || config.get().hide_secs.to_string()
                            on:change=move |e| {
                                if let Some(v) = number(&e) {
                                    let hide_secs = v.clamp(1, 255) as u8;
                                    send.run(LobbyConfig { hide_secs, ..config.get() });
                                }
                            }
                        />
                    </label>
                    <label class="row">
                        <span class="label">"Seek (s)"</span>
                        <input
                            type="number"
                            min="1"
                            max="3600"
                            data-testid="seek-secs"
                            prop:value=move || config.get().seek_secs.to_string()
                            on:change=move |e| {
                                if let Some(v) = number(&e) {
                                    let seek_secs = v.clamp(1, 3600) as u16;
                                    send.run(LobbyConfig { seek_secs, ..config.get() });
                                }
                            }
                        />
                    </label>
                </details>
            </fieldset>
        }
    };
    let start = move || {
        view! {
            <div class="launch">
                <button
                    class="start"
                    data-testid="start"
                    on:click=move |_| {
                        crate::usage::track("game_started");
                        begin();
                    }
                >
                    "Start"
                </button>
            </div>
        }
    };
    let offers = Memo::new(move |_| ui::offers(is_host(), is_benched.get()));
    let benched = move || {
        view! {
            <div class="benched">
                <p class="note" data-testid="benched">
                    {move || ui.bench.get().map(|b| b.note)}
                </p>
                <Show when=move || offers.get().hosting>{start}</Show>
                <div class="row">
                    <button
                        data-testid="watch"
                        on:click=move |_| sv.with_value(|sh| sh.borrow_mut().watch())
                    >
                        {move || ui.bench.get().map(|b| b.watch)}
                    </button>
                </div>
            </div>
        }
    };

    view! {
        <section class="card lobby" data-testid="lobby">
            <h1>
                {move || if is_host() { "Host a game in " } else { "Playing in " }}
                {rooms::title(&room)}
            </h1>
            <div class="players-head">
                <span class="label" data-testid="roster-heading">
                    {move || {
                        let joined = ui.lobby.get().map_or(0, |l| l.humans);
                        ui::players_label(joined, config.get().players)
                    }}
                </span>
                <Show when=move || offers.get().hosting>
                    <PlayersStepper config send/>
                </Show>
            </div>
            <ul class="roster" data-testid="roster">
                {move || {
                    ui.lobby
                        .get()
                        .map(|l| l.roster)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|line| view! { <li>{line}</li> })
                        .collect_view()
                }}
            </ul>
            <Show when=move || offers.get().hosting>{host_controls}</Show>
            <Show when=move || offers.get().round>{benched}</Show>
            <Show when=move || offers.get().hosting && !offers.get().round>{start}</Show>
            <Show when=move || offers.get().waiting>
                <p class="availability">"Waiting for the host to start…"</p>
            </Show>
            <p class="refused" data-testid="refused">{move || ui.refused.get()}</p>
            <div class="invite" data-testid="invite">
                <button
                    class="copy-invite"
                    data-testid="copy-invite"
                    on:click={
                        let link = share.clone();
                        move |_| copy_link(&link, copied)
                    }
                >
                    {move || match copied.get() {
                        None => "Copy invite link",
                        Some(true) => "Link copied! Send it to friends",
                        Some(false) => "Copy the address bar to invite friends",
                    }}
                </button>
                <span class="share">{share}</span>
            </div>
            <div class="room-footer">
                <RoomAudio sv ui/>
                <button
                    class="quiet"
                    data-testid="leave-room"
                    title="Leave this room and go back to Home"
                    on:click=move |_| play::leave_room(&sv.get_value())
                >
                    "Leave room"
                </button>
            </div>
        </section>
    }
}

/// Puts the room's link on the clipboard and says for two seconds that it
/// did. A page served over plain http on a LAN has no clipboard, so there the
/// button points at the address bar instead of claiming a copy.
fn copy_link(link: &str, copied: RwSignal<Option<bool>>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let navigator = window.navigator();
    let has_clipboard =
        js_sys::Reflect::get(&navigator, &"clipboard".into()).is_ok_and(|c| !c.is_undefined());
    if !has_clipboard {
        copied.set(Some(false));
        return;
    }
    let written = navigator.clipboard().write_text(link);
    spawn_local(async move {
        copied.try_set(Some(JsFuture::from(written).await.is_ok()));
        set_timeout(
            move || {
                copied.try_set(None);
            },
            Duration::from_secs(2),
        );
    });
}

fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[component]
fn HudPanel(sv: Sv, ui: Ui) -> impl IntoView {
    let hud = move || ui.hud.get();
    let is_host = move || ui.lobby.get().is_some_and(|l| l.is_host);
    let menu = RwSignal::new(false);
    view! {
        <div class="menu">
            <button
                class="icon"
                class:open=menu
                data-testid="menu"
                title="Menu"
                aria-label="Menu"
                aria-expanded=move || menu.get().to_string()
                on:mousedown=|e: MouseEvent| e.prevent_default()
                on:click=move |_| menu.update(|m| *m = !*m)
            >
                "☰"
            </button>
            <Show when=move || menu.get()>
                <div class="menu-list" data-testid="menu-list">
                    <RoomAudio sv ui/>
                    <button
                        data-testid="leave-round"
                        title=move || {
                            if is_host() {
                                "End the round for everyone and change settings"
                            } else {
                                "Leave this round and wait in the room's lobby"
                            }
                        }
                        on:click=move |_| {
                            sv.with_value(|sh| {
                                if is_host() {
                                    sh.borrow().to_lobby()
                                } else {
                                    sh.borrow_mut().sit_out()
                                }
                            })
                        }
                    >
                        "Leave"
                    </button>
                </div>
            </Show>
        </div>
        <MinimapPanel ui/>
        {move || {
            hud()
                .map(|h| {
                    let seeker = h.role == "Seeker";
                    view! {
                        <div class="hud" data-testid="hud">
                            <span class="role" class:seeker=seeker data-testid="role">
                                {h.role.clone()}
                            </span>
                            <span data-testid="phase">{h.phase}</span>
                            <span class="clock" data-testid="clock">{clock(h.seconds)}</span>
                            {h
                                .hiders_left
                                .map(|n| {
                                    view! {
                                        <span data-testid="hiders-left">
                                            {format!("{n} hiders left")}
                                        </span>
                                    }
                                })}
                        </div>
                        {h
                            .meters
                            .map(|m| {
                                let bar = |v: u8| format!("width: {v}%");
                                view! {
                                    <div class="meters" data-testid="meters">
                                        <div class="meter food" class:low=m.hungry>
                                            <span class="label">"Food"</span>
                                            <span class="track">
                                                <span class="fill" style=bar(m.food)></span>
                                            </span>
                                        </div>
                                        <div class="meter water" class:low=m.thirsty>
                                            <span class="label">"Water"</span>
                                            <span class="track">
                                                <span class="fill" style=bar(m.water)></span>
                                            </span>
                                        </div>
                                    </div>
                                }
                            })}
                        {h
                            .potion
                            .map(|p| {
                                view! {
                                    <div class="potion" data-testid="potion">
                                        <strong>{format!("{} · {}", p.name, p.seconds)}</strong>
                                        <span class="note">{p.note}</span>
                                    </div>
                                }
                            })}
                        {h
                            .arms
                            .map(|a| {
                                view! {
                                    <div class="weapon" data-testid="weapon">
                                        {ui::quiver(a)}
                                        <span class="mouse-only">" (F to squirt)"</span>
                                    </div>
                                }
                            })}
                        {h
                            .snack
                            .map(|k| {
                                view! {
                                    <div class="snack" data-testid="snack">
                                        {if k.full {
                                            view! {
                                                <p>{format!("Too full for the {}", k.name)}</p>
                                            }
                                                .into_any()
                                        } else {
                                            view! {
                                                <p>{format!("Eating the {}", k.name)}</p>
                                                <span class="track">
                                                    <span
                                                        class="fill"
                                                        style=format!("width: {}%", k.chew)
                                                    ></span>
                                                </span>
                                            }
                                                .into_any()
                                        }}
                                    </div>
                                }
                            })}
                        {h
                            .danger
                            .map(|d| {
                                view! {
                                    <div class="danger" data-testid="danger">
                                        <p>{format!("{} · {}", d.title, d.seconds)}</p>
                                        <p class="note">{d.note}</p>
                                    </div>
                                }
                            })}
                        {h
                            .watching
                            .clone()
                            .map(|name| {
                                view! {
                                    <div class="watching" data-testid="watching">
                                        {format!("Watching {name} · Tab to switch")}
                                    </div>
                                }
                            })}
                        {h
                            .blind
                            .then(|| {
                                view! {
                                    <div class="blind" data-testid="blind">
                                        <p>{format!("Hiding… {}", h.seconds)}</p>
                                        <p class="note">"Hiders are hiding. You can look soon."</p>
                                    </div>
                                }
                            })}
                        <p class="hint mouse-only">
                            "W/S or ↑/↓ to move · A/D or ←/→ to turn · Space to jump · stand on food to eat it · F, click, or Squirt uses a water gun · click to look with the mouse · Esc frees it · M for music"
                        </p>
                        <p class="hint touch-only">
                            "Stick to move · drag to look · stand on food to eat it"
                        </p>
                        <TouchControls sv ui/>
                    }
                })
        }}
    }
}

/// The minimap while you are in play. The `<svg>` outlives each redraw so
/// its pulses keep time.
#[component]
fn MinimapPanel(ui: Ui) -> impl IntoView {
    let part = move |f: fn(&minimap::Minimap) -> String| {
        move || ui.minimap.with(|m| m.as_ref().map(f).unwrap_or_default())
    };
    // Most of the map, so it is replaced only when the set changes; walking
    // and turning only move its frame.
    let walls = Memo::new(move |_| {
        ui.minimap.with(|m| {
            m.as_ref()
                .map(|m| minimap::walls(&m.walls))
                .unwrap_or_default()
        })
    });
    view! {
        <Show when=move || ui.minimap.with(Option::is_some)>
            <svg class="minimap" data-testid="minimap" viewBox=minimap::VIEW_BOX>
                <g inner_html=minimap::BACKDROP></g>
                <g clip-path="url(#minimap-clip)">
                    <g inner_html=part(minimap::ground)></g>
                    <g transform=part(minimap::frame) inner_html=move || walls.get()></g>
                    <g inner_html=part(minimap::people)></g>
                </g>
                <g inner_html=part(minimap::rim)></g>
            </svg>
        </Show>
    }
}

/// The stick in the bottom-left corner and Jump in the bottom right, on
/// touch screens, and a Shoot button in the bottom-right corner while you
/// hold a weapon, on any screen.
#[component]
fn TouchControls(sv: Sv, ui: Ui) -> impl IntoView {
    let px = |v: f64| format!("{v}px");
    view! {
        <div class="stick touch-only" data-testid="stick">
            <div
                class="knob"
                style:left=move || px(ui.stick.get()[0])
                style:top=move || px(ui.stick.get()[1])
            ></div>
        </div>
        <div class="pads">
            {move || {
                ui.hud
                    .get()
                    .and_then(|h| h.arms)
                    .map(|_| {
                        view! {
                            <button
                                class="shoot"
                                data-testid="shoot"
                                on:mousedown=|e: MouseEvent| e.prevent_default()
                                on:pointerdown=move |e: PointerEvent| shoot_button(sv, &e, true)
                                on:pointerup=move |e: PointerEvent| shoot_button(sv, &e, false)
                                on:pointercancel=move |e: PointerEvent| shoot_button(sv, &e, false)
                                on:pointerleave=move |e: PointerEvent| shoot_button(sv, &e, false)
                                on:contextmenu=move |e: MouseEvent| e.prevent_default()
                            >
                                "Squirt"
                            </button>
                        }
                    })
            }}
            <button
                class="jump touch-only"
                data-testid="jump"
                on:pointerdown=move |e: PointerEvent| jump_button(sv, &e, true)
                on:pointerup=move |e: PointerEvent| jump_button(sv, &e, false)
                on:pointercancel=move |e: PointerEvent| jump_button(sv, &e, false)
                on:pointerleave=move |e: PointerEvent| jump_button(sv, &e, false)
                on:contextmenu=move |e: MouseEvent| e.prevent_default()
            >
                "Jump"
            </button>
        </div>
    }
}

#[component]
fn ResultsPanel(sv: Sv, ui: Ui) -> impl IntoView {
    let is_host = move || ui.lobby.get().is_some_and(|l| l.is_host);
    view! {
        <section class="card center results" data-testid="results">
            <h1 data-testid="winner">{move || ui.winner.get().unwrap_or_default()}</h1>
            <p>
                {move || {
                    ui.hud
                        .get()
                        .map(|h| format!("Next round in {} s", h.seconds))
                        .unwrap_or_default()
                }}
            </p>
            <ul class="roster">
                {move || {
                    ui.lobby
                        .get()
                        .map(|l| l.roster)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|line| view! { <li>{line}</li> })
                        .collect_view()
                }}
            </ul>
            <div class="row">
                <Show when=is_host>
                    <button
                        data-testid="to-lobby"
                        title="End the round for everyone and change settings"
                        on:click=move |_| sv.with_value(|sh| sh.borrow().to_lobby())
                    >
                        "Back to lobby"
                    </button>
                </Show>
                <button
                    data-testid="leave-room"
                    on:click=move |_| play::leave_room(&sv.get_value())
                >
                    "Leave room"
                </button>
            </div>
        </section>
    }
}
