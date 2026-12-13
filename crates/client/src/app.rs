use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use client::input::Dir;
use client::minimap;
use client::rooms;
use client::ui::{self, Camera, Count, Screen};
use game::rooms::Listing;
use game::{Difficulty, LobbyConfig, Mode, SceneKind};
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Element, KeyboardEvent, MouseEvent, PointerEvent};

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
    if e.code() == "KeyE" {
        sv.with_value(|sh| sh.borrow_mut().controls.eat(down));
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
                let width = p
                    .canvas
                    .as_ref()
                    .map_or(0.0, |c| f64::from(c.client_width()));
                p.touches.down(id, x, y, width);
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

/// The on-screen Eat button, pressed or let go.
fn eat_button(sv: Sv, e: &PointerEvent, down: bool) {
    e.prevent_default();
    sv.with_value(|sh| sh.borrow_mut().controls.eat(down));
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

/// The home page for an empty URL hash, else the room it names. Changing
/// the hash reloads the page, so each page load shows one of them.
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
    match rooms::room_from_hash(&hash) {
        None => view! { <Home/> }.into_any(),
        Some(room) => view! { <RoomView room/> }.into_any(),
    }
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

fn go_to(room: &str) {
    if let Some(w) = web_sys::window() {
        let _ = w.location().set_hash(room);
    }
}

/// Every running room, to join, and a box to start a new one.
#[component]
fn Home() -> impl IntoView {
    let name = RwSignal::new(load_name());
    let listing = RwSignal::new(None::<Listing>);
    let unreachable = RwSignal::new(false);
    let draft = RwSignal::new(String::new());
    let refused = RwSignal::new(collab::take_notice());
    let refresh = move || {
        spawn_local(async move {
            let got = fetch_listing().await;
            unreachable.set(got.is_none());
            if got.is_some() {
                listing.set(got);
            }
        });
    };
    refresh();
    if let Ok(poll) = set_interval_with_handle(refresh, LIST_EVERY) {
        on_cleanup(move || poll.clear());
    }
    let full = move || listing.get().is_some_and(|l| l.full);
    let create = move || {
        let typed = rooms::clean_room(&draft.get_untracked());
        let room = if typed.is_empty() {
            rooms::random_room((js_sys::Math::random() * 10_000.0) as u32)
        } else {
            typed
        };
        let Some(l) = listing.get_untracked() else {
            go_to(&room);
            return;
        };
        match rooms::create_blocked(&l, &room) {
            Some(why) => refused.set(Some(why)),
            None => go_to(&room),
        }
    };

    view! {
        <main class="app home">
            <section class="card lobby" data-testid="home">
                <h1>"lightandseek"</h1>
                <label class="row">
                    <span class="label">"Your name"</span>
                    <input
                        data-testid="name"
                        maxlength="24"
                        prop:value=move || name.get()
                        on:change=move |e| {
                            let n = event_target_value(&e).trim().to_owned();
                            save_name(&n);
                            name.set(n);
                        }
                    />
                </label>
                <h2>"New room"</h2>
                <form
                    class="row"
                    on:submit=move |e: ev::SubmitEvent| {
                        e.prevent_default();
                        create();
                    }
                >
                    <input
                        data-testid="new-room"
                        maxlength="64"
                        placeholder="room name (optional)"
                        prop:value=move || draft.get()
                        on:input=move |e| draft.set(event_target_value(&e))
                    />
                    <button type="submit" data-testid="create" disabled=full>
                        "Create"
                    </button>
                </form>
                <p class="refused" data-testid="home-refused">
                    {move || {
                        if full() && refused.get().is_none() {
                            listing
                                .get()
                                .map(|l| {
                                    format!(
                                        "The server is running its limit of {} rooms. Join one below.",
                                        l.max,
                                    )
                                })
                        } else {
                            refused.get()
                        }
                    }}
                </p>
                <h2 data-testid="room-count">
                    {move || listing.get().map_or_else(|| "Rooms".into(), |l| rooms::count_line(&l))}
                </h2>
                <ul class="rooms" data-testid="rooms">
                    {move || {
                        let rooms = listing.get().map(|l| l.rooms).unwrap_or_default();
                        if rooms.is_empty() {
                            let text = if unreachable.get() {
                                "Can't reach the server."
                            } else {
                                "No rooms yet. Create one."
                            };
                            return view! { <li class="note">{text}</li> }.into_any();
                        }
                        rooms
                            .into_iter()
                            .map(|r| {
                                let line = rooms::room_line(&r);
                                let href = format!("#{}", r.name);
                                view! {
                                    <li>
                                        <span class="room-name">{format!("#{}", r.name)}</span>
                                        <span class="note">{line}</span>
                                        <a class="join" href=href data-testid="join">
                                            "Join"
                                        </a>
                                    </li>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </ul>
            </section>
        </main>
    }
}

/// One room: the canvas, the socket, and the room's chrome.
#[component]
fn RoomView(room: String) -> impl IntoView {
    let name = load_name();
    let ui = Ui::new(name.clone());
    let sh: Shared = Rc::new(RefCell::new(Play::new(
        ui,
        Session::new(room.clone(), name),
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

    let room_label = room.clone();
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
                            {format!("Connecting to #{room_label}…")}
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
                {move || format!("GPU {}", ui.gpu.get())}
            </footer>
        </main>
    }
}

#[component]
fn Stepper(
    label: &'static str,
    testid: &'static str,
    count: Count,
    config: Signal<LobbyConfig>,
    send: Callback<LobbyConfig>,
) -> impl IntoView {
    let value = move || match count {
        Count::Humans => config.get().humans,
        Count::Bots => config.get().bots,
    };
    let step = move |up: bool| ui::stepped(config.get(), count, up);
    view! {
        <div class="stepper">
            <span class="label">{label}</span>
            <button
                data-testid=format!("{testid}-minus")
                disabled=move || step(false).is_none()
                on:click=move |_| {
                    if let Some(c) = step(false) {
                        send.run(c);
                    }
                }
            >
                "−"
            </button>
            <output data-testid=testid>{value}</output>
            <button
                data-testid=format!("{testid}-plus")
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

const SCENES: [Option<SceneKind>; 11] = [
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
    let send = Callback::new(move |c: LobbyConfig| {
        draft.set(Some(c));
        sv.with_value(|sh| sh.borrow().configure(c));
    });
    let blocked = move || ui.lobby.get().and_then(|l| l.blocked);
    let number = |e: &ev::Event| event_target_value(e).trim().parse::<u64>().ok();
    let share = web_sys::window()
        .and_then(|w| w.location().href().ok())
        .unwrap_or_default();

    let host_controls = move || {
        view! {
            <div class="controls" data-testid="host-controls">
                <Stepper label="Humans" testid="humans" count=Count::Humans config send/>
                <Stepper label="Bots" testid="bots" count=Count::Bots config send/>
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
                <div class="row">
                    <span class="label">"Scene"</span>
                    {SCENES
                        .into_iter()
                        .map(|s| {
                            view! {
                                <button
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
                <div class="row">
                    <span class="label">"Mode"</span>
                    {Mode::ALL
                        .into_iter()
                        .map(|m| {
                            view! {
                                <button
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
                <div class="row">
                    <span class="label">"Bots"</span>
                    {Difficulty::ALL
                        .into_iter()
                        .map(|k| {
                            view! {
                                <button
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
                <button
                    class="start"
                    data-testid="start"
                    disabled=move || blocked().is_some()
                    title=move || blocked().unwrap_or_default()
                    on:click=move |_| sv.with_value(|sh| sh.borrow().start())
                >
                    "Start"
                </button>
                <p class="note">{move || blocked().unwrap_or_default()}</p>
            </div>
        }
    };
    let read_only = move || {
        let c = config.get();
        let seed = c.seed.map_or_else(|| "random".into(), |s| s.to_string());
        view! {
            <p class="readonly" data-testid="config">
                {format!(
                    "{} · {} humans, {} {} bots · {} · hide {} s, seek {} s · balance {} · seed {seed}",
                    ui::mode_name(c.mode),
                    c.humans,
                    c.bots,
                    ui::skill_name(c.bot_skill).to_lowercase(),
                    scene_name(c.scene),
                    c.hide_secs,
                    c.seek_secs,
                    ui::balance_label(c.balance),
                )}
            </p>
            <p class="note">"Waiting for the host to start."</p>
        }
    };
    let benched = move || {
        view! {
            <p class="note" data-testid="benched">
                "A round is running. You'll play in the next one."
            </p>
            <div class="row">
                <button
                    data-testid="watch"
                    on:click=move |_| sv.with_value(|sh| sh.borrow_mut().watch())
                >
                    "Watch the round"
                </button>
            </div>
        }
    };

    view! {
        <section class="card lobby" data-testid="lobby">
            <h1>"lightandseek"</h1>
            <p class="room">
                {format!("Room #{room}")}
                <span class="share">{format!("Share {share}")}</span>
            </p>
            <label class="row">
                <span class="label">"Your name"</span>
                <input
                    data-testid="name"
                    maxlength="24"
                    prop:value=move || ui.name.get()
                    on:change=move |e| {
                        let name = event_target_value(&e).trim().to_owned();
                        save_name(&name);
                        ui.name.set(name.clone());
                        play::rename(&sv.get_value(), name);
                    }
                />
            </label>
            <h2>"Players"</h2>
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
            {move || {
                if ui.benched.get() {
                    benched().into_any()
                } else if is_host() {
                    host_controls().into_any()
                } else {
                    read_only().into_any()
                }
            }}
            <p class="refused" data-testid="refused">{move || ui.refused.get()}</p>
            <div class="row">
                <button
                    data-testid="leave-room"
                    title="Leave this room for the room list"
                    on:click=move |_| play::leave_room(&sv.get_value())
                >
                    "Leave room"
                </button>
            </div>
        </section>
    }
}

fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The host's way out of a round, back to the lobby's settings.
#[component]
fn ToLobby(sv: Sv, ui: Ui, label: &'static str) -> impl IntoView {
    let is_host = move || ui.lobby.get().is_some_and(|l| l.is_host);
    view! {
        <Show when=is_host>
            <button
                class="to-lobby"
                data-testid="to-lobby"
                title="End the round for everyone and change settings"
                on:click=move |_| sv.with_value(|sh| sh.borrow().to_lobby())
            >
                {label}
            </button>
        </Show>
    }
}

#[component]
fn HudPanel(sv: Sv, ui: Ui) -> impl IntoView {
    let hud = move || ui.hud.get();
    view! {
        <div class="corner">
            <button
                data-testid="leave-round"
                title="Leave this round and wait in the room's lobby"
                on:click=move |_| sv.with_value(|sh| sh.borrow_mut().sit_out())
            >
                "Leave round"
            </button>
            <ToLobby sv ui label="Lobby"/>
        </div>
        <div class="speakers">
            <button
                data-testid="sound"
                title="Sound effects"
                on:mousedown=|e: MouseEvent| e.prevent_default()
                on:click=move |_| {
                    sv.with_value(|sh| {
                        let audio = &mut sh.borrow_mut().audio;
                        let on = !audio.sound_on();
                        audio.set_sound(on);
                    })
                }
            >
                {move || if ui.sound.get() { "Sound on" } else { "Sound off" }}
            </button>
            <button
                data-testid="music"
                title="Music (M)"
                on:mousedown=|e: MouseEvent| e.prevent_default()
                on:click=move |_| {
                    sv.with_value(|sh| {
                        let audio = &mut sh.borrow_mut().audio;
                        let on = !audio.music_on();
                        audio.set_music(on);
                    })
                }
            >
                {move || if ui.music.get() { "Music on" } else { "Music off" }}
            </button>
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
                                        <span class="mouse-only">" (F to shoot)"</span>
                                    </div>
                                }
                            })}
                        {h
                            .snack
                            .map(|k| {
                                view! {
                                    <div class="snack" data-testid="snack">
                                        {if k.chew == 0 {
                                            view! {
                                                <p>
                                                    <span class="mouse-only">"Hold E"</span>
                                                    <span class="touch-only">"Hold Eat"</span>
                                                    {format!(" to eat the {}", k.name)}
                                                </p>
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
                            "W/S or ↑/↓ to move · A/D or ←/→ to turn · Space to jump · hold E to eat · F or click to shoot a bow · click to look with the mouse · Esc frees it · M for music"
                        </p>
                        <p class="hint touch-only">
                            "Left thumb to move · drag on the right to look · Jump to jump · hold Eat to eat · Shoot with a bow"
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

/// The stick under the left thumb while it is held, Jump and Eat buttons,
/// and a Shoot button while you hold a bow. Shown only on touch screens.
#[component]
fn TouchControls(sv: Sv, ui: Ui) -> impl IntoView {
    let px = |v: f64| format!("{v}px");
    view! {
        {move || {
            ui.stick
                .get()
                .map(|(origin, knob)| {
                    view! {
                        <div
                            class="stick touch-only"
                            data-testid="stick"
                            style:left=px(origin[0])
                            style:top=px(origin[1])
                        >
                            <div
                                class="knob"
                                style:left=px(knob[0] - origin[0])
                                style:top=px(knob[1] - origin[1])
                            ></div>
                        </div>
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
        <button
            class="eat touch-only"
            data-testid="eat"
            on:pointerdown=move |e: PointerEvent| eat_button(sv, &e, true)
            on:pointerup=move |e: PointerEvent| eat_button(sv, &e, false)
            on:pointercancel=move |e: PointerEvent| eat_button(sv, &e, false)
            on:pointerleave=move |e: PointerEvent| eat_button(sv, &e, false)
            on:contextmenu=move |e: MouseEvent| e.prevent_default()
        >
            "Eat"
        </button>
        {move || {
            ui.hud
                .get()
                .and_then(|h| h.arms)
                .map(|_| {
                    view! {
                        <button
                            class="shoot touch-only"
                            data-testid="shoot"
                            on:pointerdown=move |e: PointerEvent| shoot_button(sv, &e, true)
                            on:pointerup=move |e: PointerEvent| shoot_button(sv, &e, false)
                            on:pointercancel=move |e: PointerEvent| shoot_button(sv, &e, false)
                            on:pointerleave=move |e: PointerEvent| shoot_button(sv, &e, false)
                            on:contextmenu=move |e: MouseEvent| e.prevent_default()
                        >
                            "Shoot"
                        </button>
                    }
                })
        }}
    }
}

#[component]
fn ResultsPanel(sv: Sv, ui: Ui) -> impl IntoView {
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
                <ToLobby sv ui label="Back to lobby"/>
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
