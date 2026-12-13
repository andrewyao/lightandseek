//! `window.__lightseek`, for automated browser checks.
//!
//! - `state()` plain JSON, shaped by `client::probe`, computed at call time
//!   so a background tab answers with the room's latest frame.
//! - `input(fwd, strafe, yaw, jump, eat, shoot)` steers in place of the
//!   keyboard and mouse until `release()`. Values are as `game::Input`
//!   reads them; a truthy `jump`, `eat`, or `shoot` holds it down. Holding
//!   `shoot` fires one shot from a single-shot weapon (send it falsy, then
//!   truthy, for another) and a stream from a machine gun.
//! - `sounds()` the names of the last cues played, oldest first, recorded
//!   even while sound is off or before a gesture starts the audio.
//! - `music()` the music's mood, or null.
//! - `bloom(on)` turns bloom on or off, to compare frames and frame times.
//! - `sitOut()` leaves the running round for the room's lobby, as the
//!   Leave round button does; `leave()` leaves the room for the home page.

use client::input::Script;
use client::probe;
use game::Vec2;
use js_sys::{JSON, Object, Reflect};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

use crate::play::{Shared, now_ms};

fn state(sh: &Shared) -> JsValue {
    let p = sh.borrow();
    let view = p.session.replica().map(|r| r.view(now_ms()));
    let camera = view.as_ref().map_or(p.camera, |v| p.camera.resolve(v));
    let probe = probe::probe(view.as_ref(), camera, p.controls.intent().1, &p.gpu_status);
    let json = serde_json::to_string(&probe).unwrap_or_default();
    JSON::parse(&json).unwrap_or(JsValue::NULL)
}

fn set(target: &Object, name: &str, f: &JsValue) {
    let _ = Reflect::set(target, &JsValue::from_str(name), f);
}

pub fn install(sh: &Shared) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let hook = Object::new();

    let s = sh.clone();
    let c = Closure::<dyn Fn() -> JsValue>::new(move || state(&s));
    set(&hook, "state", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn(f64, f64, f64, JsValue, JsValue, JsValue)>::new(
        move |fwd: f64, strafe: f64, yaw: f64, jump: JsValue, eat: JsValue, shoot: JsValue| {
            let mv = Vec2::new(fwd as f32, strafe as f32);
            s.borrow_mut().controls.script(Some(Script {
                mv,
                yaw: yaw as f32,
                jump: jump.is_truthy(),
                eat: eat.is_truthy(),
                shoot: shoot.is_truthy(),
            }));
        },
    );
    set(&hook, "input", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn()>::new(move || s.borrow_mut().controls.script(None));
    set(&hook, "release", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn() -> JsValue>::new(move || {
        let heard = s.borrow().audio.heard();
        let names = heard.iter().map(|&n| JsValue::from_str(n));
        names.collect::<js_sys::Array>().into()
    });
    set(&hook, "sounds", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn() -> JsValue>::new(move || {
        s.borrow()
            .audio
            .mood()
            .map_or(JsValue::NULL, |m| m.name().into())
    });
    set(&hook, "music", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn(JsValue)>::new(move |on: JsValue| {
        if let Some(gpu) = &mut s.borrow_mut().gpu {
            gpu.set_bloom(on.is_truthy());
        }
    });
    set(&hook, "bloom", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn()>::new(move || s.borrow_mut().sit_out());
    set(&hook, "sitOut", c.as_ref());
    c.forget();

    let s = sh.clone();
    let c = Closure::<dyn Fn()>::new(move || crate::play::leave_room(&s));
    set(&hook, "leave", c.as_ref());
    c.forget();

    set(&window, "__lightseek", &hook);
}
