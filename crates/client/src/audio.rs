//! Web Audio: plays `client::sound` cues and schedules `client::music`
//! bars. The context starts on the first key or pointer press, because
//! browsers keep audio silent until a gesture. Anything Web Audio refuses
//! leaves the game silent, never broken.

use std::collections::VecDeque;

use client::music::{self, BEATS_PER_BAR, Mood};
use client::sound::{Cue, Tone, Wave};
use wasm_bindgen::JsValue;
use web_sys::{
    AudioBuffer, AudioContext, AudioContextState, AudioNode, AudioScheduledSourceNode,
    BiquadFilterType, GainNode, OscillatorType,
};

const MUTED_KEY: &str = "lightseek.muted";
const HEARD: usize = 32;
const MASTER: f32 = 0.8;
const SFX: f32 = 0.9;
const MUSIC: f32 = 0.35;
/// Bars are scheduled this far ahead of the audio clock, so a late frame
/// does not leave a gap.
const LOOKAHEAD_S: f64 = 0.2;
const SILENT: f32 = 0.0001;

#[derive(Debug)]
struct Out {
    ctx: AudioContext,
    master: GainNode,
    sfx: GainNode,
    music: GainNode,
    noise: AudioBuffer,
}

fn bus(ctx: &AudioContext, gain: f32, to: &AudioNode) -> Result<GainNode, JsValue> {
    let g = ctx.create_gain()?;
    g.gain().set_value(gain);
    g.connect_with_audio_node(to)?;
    Ok(g)
}

/// One second of white noise, from a fixed LCG: the shell needs no
/// randomness for it to sound random.
fn noise(ctx: &AudioContext) -> Result<AudioBuffer, JsValue> {
    let rate = ctx.sample_rate();
    let len = rate as u32;
    let mut x: u32 = 0x9e37_79b9;
    let samples: Vec<f32> = (0..len)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        })
        .collect();
    let buf = ctx.create_buffer(1, len, rate)?;
    buf.copy_to_channel(&samples, 0)?;
    Ok(buf)
}

impl Out {
    fn new(muted: bool) -> Result<Out, JsValue> {
        let ctx = AudioContext::new()?;
        let master = bus(&ctx, if muted { 0.0 } else { MASTER }, &ctx.destination())?;
        let sfx = bus(&ctx, SFX, &master)?;
        let music = bus(&ctx, MUSIC, &master)?;
        let noise = noise(&ctx)?;
        Ok(Out {
            ctx,
            master,
            sfx,
            music,
            noise,
        })
    }

    fn play(&self, t: &Tone, start: f64, level: f32, to: &GainNode) -> Result<(), JsValue> {
        let ctx = &self.ctx;
        let dur = f64::from(t.dur_s.max(0.01));
        let t0 = start + f64::from(t.at_s);
        let end = t0 + dur;
        let env = ctx.create_gain()?;
        let g = env.gain();
        g.set_value_at_time(0.0, t0)?;
        let attack = f64::from(t.attack_s).clamp(0.001, dur * 0.9);
        g.linear_ramp_to_value_at_time((t.gain * level).max(SILENT), t0 + attack)?;
        g.exponential_ramp_to_value_at_time(SILENT, end)?;
        env.connect_with_audio_node(to)?;
        let into: AudioNode = match t.lowpass_hz {
            Some(hz) => {
                let f = ctx.create_biquad_filter()?;
                f.set_type(BiquadFilterType::Lowpass);
                f.frequency().set_value(hz);
                f.connect_with_audio_node(&env)?;
                f.into()
            }
            None => env.into(),
        };
        let src: AudioScheduledSourceNode = match t.wave {
            Wave::Noise => {
                let s = ctx.create_buffer_source()?;
                s.set_buffer(Some(&self.noise));
                s.set_loop(true);
                s.into()
            }
            wave => {
                let o = ctx.create_oscillator()?;
                o.set_type(match wave {
                    Wave::Triangle => OscillatorType::Triangle,
                    Wave::Square => OscillatorType::Square,
                    Wave::Saw => OscillatorType::Sawtooth,
                    Wave::Sine | Wave::Noise => OscillatorType::Sine,
                });
                let f = o.frequency();
                f.set_value_at_time(t.from_hz.max(1.0), t0)?;
                if t.to_hz != t.from_hz {
                    f.exponential_ramp_to_value_at_time(t.to_hz.max(1.0), end)?;
                }
                o.into()
            }
        };
        src.connect_with_audio_node(&into)?;
        src.start_with_when(t0)?;
        src.stop_with_when(end + 0.05)?;
        Ok(())
    }
}

#[derive(Debug)]
pub struct Audio {
    out: Option<Out>,
    muted: bool,
    mood: Option<Mood>,
    /// The mood, bar index, and audio-clock start of the next bar to
    /// schedule.
    next: Option<(Mood, u32, f64)>,
    heard: VecDeque<&'static str>,
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

impl Audio {
    pub fn new() -> Audio {
        let muted = storage()
            .and_then(|s| s.get_item(MUTED_KEY).ok().flatten())
            .is_some_and(|v| v == "1");
        Audio {
            out: None,
            muted,
            mood: None,
            next: None,
            heard: VecDeque::with_capacity(HEARD),
        }
    }

    /// Starts or resumes the context. Call from a user gesture.
    pub fn wake(&mut self) {
        if self.out.is_none() {
            self.out = Out::new(self.muted).ok();
        }
        if let Some(o) = &self.out
            && o.ctx.state() == AudioContextState::Suspended
        {
            let _ = o.ctx.resume();
        }
    }

    /// The output, if it is sounding: made, not muted, and running. A
    /// suspended context's clock stands still, so what is scheduled on it
    /// would all sound at once when it resumes.
    fn live(&self) -> Option<&Out> {
        self.out
            .as_ref()
            .filter(|o| !self.muted && o.ctx.state() == AudioContextState::Running)
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(s) = storage() {
            let _ = s.set_item(MUTED_KEY, if self.muted { "1" } else { "0" });
        }
        if let Some(o) = &self.out {
            let level = if self.muted { 0.0 } else { MASTER };
            let _ = o
                .master
                .gain()
                .set_target_at_time(level, o.ctx.current_time(), 0.05);
        }
        self.next = None;
    }

    /// Plays `cue` now. It is recorded for `heard` even while silent.
    pub fn play(&mut self, cue: Cue) {
        if self.heard.len() == HEARD {
            self.heard.pop_front();
        }
        self.heard.push_back(cue.name());
        let Some(o) = self.live() else {
            return;
        };
        let now = o.ctx.current_time() + 0.01;
        for t in cue.patch() {
            let _ = o.play(t, now, cue.level(), &o.sfx);
        }
    }

    /// Keeps the music scheduled ahead in `mood`; call every frame. A new
    /// mood starts at the next bar, its pads swelling over the last bar's
    /// tails.
    pub fn music(&mut self, mood: Option<Mood>) {
        self.mood = mood;
        let Some(o) = self.live() else {
            return;
        };
        let Some(mood) = mood else {
            self.next = None;
            return;
        };
        let now = o.ctx.current_time();
        let (bar, start) = match self.next {
            Some((m, bar, start)) if start >= now => (if m == mood { bar } else { 0 }, start),
            _ => (0, now + 0.05),
        };
        if start > now + LOOKAHEAD_S {
            self.next = Some((mood, bar, start));
            return;
        }
        let beat_s = 60.0 / mood.bpm();
        for note in music::bar(mood, bar) {
            for t in music::tones(&note, beat_s) {
                let _ = o.play(&t, start, 1.0, &o.music);
            }
        }
        let bar_s = f64::from(BEATS_PER_BAR * beat_s);
        self.next = Some((mood, bar.wrapping_add(1), start + bar_s));
    }

    /// The names of the last cues played, oldest first.
    pub fn heard(&self) -> Vec<&'static str> {
        self.heard.iter().copied().collect()
    }

    pub fn mood(&self) -> Option<Mood> {
        self.mood
    }
}
