//! Background music whose mood follows the game: a bar at a time, made of
//! notes drawn deterministically from the bar's index, each note a few
//! `sound::Tone`s for the shell to play.

use game::{Phase, ViewState};

use crate::minimap::{out, threatens};
use crate::sound::{Tone, Wave};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mood {
    Lobby,
    Hiding,
    Seeking,
    Tense,
    Results,
}

/// The seek turns tense with this many seconds left.
pub const TENSE_SECS: f32 = 20.0;
/// A rival this close turns the music tense.
pub const RIVAL_NEAR: f32 = 10.0;

impl Mood {
    /// The mood for `view`.
    pub fn of(view: &ViewState<'_>) -> Mood {
        match view.phase {
            Phase::Lobby => Mood::Lobby,
            Phase::Results { .. } => Mood::Results,
            Phase::Hiding { .. } => Mood::Hiding,
            Phase::Seeking { .. } => {
                // Only while you play: a spectator's `at` is the one watched.
                let rival_near = view.me.filter(|m| !out(m.status)).is_some_and(|me| {
                    view.others.iter().any(|o| {
                        threatens(view.config.mode, &me, o)
                            && o.body.pos.distance(me.body.pos) < RIVAL_NEAR
                    })
                });
                if view.seconds_left <= TENSE_SECS || view.threat.is_some() || rival_near {
                    Mood::Tense
                } else {
                    Mood::Seeking
                }
            }
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mood::Lobby => "lobby",
            Mood::Hiding => "hiding",
            Mood::Seeking => "seeking",
            Mood::Tense => "tense",
            Mood::Results => "results",
        }
    }

    fn style(self) -> &'static Style {
        match self {
            Mood::Lobby => &LOBBY,
            Mood::Hiding => &HIDING,
            Mood::Seeking => &SEEKING,
            Mood::Tense => &TENSE,
            Mood::Results => &RESULTS,
        }
    }

    pub fn bpm(self) -> f32 {
        self.style().bpm
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Voice {
    Pad,
    Pluck,
    Bass,
    Tick,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Note {
    pub at_beat: f32,
    pub beats: f32,
    pub midi: u8,
    pub voice: Voice,
    pub gain: f32,
}

pub const BEATS_PER_BAR: f32 = 4.0;

/// How one mood plays: a five-note scale over `root`, a chord per bar
/// cycling through `chords` (scale degrees), a melody that plays each
/// eighth with probability `density`, bass on `bass_beats`, and an
/// eighth-note pulse when `pulse`.
#[derive(Debug)]
struct Style {
    bpm: f32,
    root: u8,
    scale: [u8; 5],
    chords: [u8; 4],
    density: f32,
    bass_beats: &'static [f32],
    pulse: bool,
}

const MAJOR: [u8; 5] = [0, 2, 4, 7, 9];
const MINOR: [u8; 5] = [0, 3, 5, 7, 10];
/// A dark five-note mode with a flat second.
const IN: [u8; 5] = [0, 1, 5, 7, 8];

const LOBBY: Style = Style {
    bpm: 72.0,
    root: 62,
    scale: MAJOR,
    chords: [0, 2, 3, 1],
    density: 0.25,
    bass_beats: &[0.0],
    pulse: false,
};
const HIDING: Style = Style {
    bpm: 84.0,
    root: 57,
    scale: MINOR,
    chords: [0, 3, 2, 4],
    density: 0.3,
    bass_beats: &[0.0, 2.5],
    pulse: false,
};
const SEEKING: Style = Style {
    bpm: 92.0,
    root: 62,
    scale: MINOR,
    chords: [0, 2, 3, 1],
    density: 0.35,
    bass_beats: &[0.0, 2.0],
    pulse: false,
};
const TENSE: Style = Style {
    bpm: 124.0,
    root: 52,
    scale: IN,
    chords: [0, 0, 1, 3],
    density: 0.5,
    bass_beats: &[0.0, 1.0, 2.0, 3.0],
    pulse: true,
};
const RESULTS: Style = Style {
    bpm: 66.0,
    root: 60,
    scale: MAJOR,
    chords: [0, 3, 4, 0],
    density: 0.2,
    bass_beats: &[0.0],
    pulse: false,
};

const PAD_GAIN: f32 = 0.05;
const PLUCK_GAIN: f32 = 0.06;
const BASS_GAIN: f32 = 0.08;
const TICK_GAIN: f32 = 0.025;

/// A small integer hash, so a bar's notes follow from its index alone.
fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

impl Style {
    /// The midi note `degree` steps up the scale from the root.
    fn degree(&self, degree: u8) -> u8 {
        let octave = degree / 5;
        self.root + self.scale[usize::from(degree % 5)] + 12 * octave
    }
}

/// The notes of bar `index` in `mood`, each starting within the bar.
/// Schedules bars ahead of an audio clock. The bar count runs on through
/// mood changes, so a mood that flickers at a threshold does not hold the
/// progression on its first chord.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Conductor {
    /// The next bar's index and start, in seconds on the audio clock.
    next: Option<(u32, f64)>,
}

/// A bar due to be played.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Due {
    pub bar: u32,
    pub start: f64,
    pub beat_s: f32,
}

impl Conductor {
    /// The bar to schedule now in `mood`, if the next one starts within
    /// `ahead` seconds of `now`. A clock that has run past the next bar
    /// starts over just after `now`.
    pub fn tick(&mut self, mood: Mood, now: f64, ahead: f64) -> Option<Due> {
        let (bar, start) = match self.next {
            Some((bar, start)) if start >= now => (bar, start),
            _ => (0, now + 0.05),
        };
        self.next = Some((bar, start));
        if start > now + ahead {
            return None;
        }
        let beat_s = 60.0 / mood.bpm();
        let bar_s = f64::from(BEATS_PER_BAR * beat_s);
        self.next = Some((bar.wrapping_add(1), start + bar_s));
        Some(Due { bar, start, beat_s })
    }

    /// Starts over at the first bar the next time it ticks.
    pub fn reset(&mut self) {
        self.next = None;
    }
}

pub fn bar(mood: Mood, index: u32) -> Vec<Note> {
    let s = mood.style();
    let chord = s.chords[index as usize % s.chords.len()];
    let mut notes: Vec<Note> = [0, 2, 4]
        .into_iter()
        .map(|step| Note {
            at_beat: 0.0,
            beats: BEATS_PER_BAR,
            midi: s.degree(chord + step),
            voice: Voice::Pad,
            gain: PAD_GAIN,
        })
        .collect();
    notes.extend(s.bass_beats.iter().map(|&at_beat| Note {
        at_beat,
        beats: 0.5,
        midi: s.degree(chord) - 12,
        voice: Voice::Bass,
        gain: BASS_GAIN,
    }));
    let seed = hash(index.wrapping_mul(31).wrapping_add(mood as u32));
    for eighth in 0..8u8 {
        let h = hash(seed ^ u32::from(eighth));
        if (h % 1000) as f32 / 1000.0 < s.density {
            let step = ((h >> 10) % 5) as u8;
            notes.push(Note {
                at_beat: f32::from(eighth) * 0.5,
                beats: 0.5,
                midi: s.degree(chord + 5 + step),
                voice: Voice::Pluck,
                gain: PLUCK_GAIN,
            });
        }
        if s.pulse {
            let accent = if eighth % 2 == 0 { 1.0 } else { 0.6 };
            notes.push(Note {
                at_beat: f32::from(eighth) * 0.5,
                beats: 0.25,
                midi: 0,
                voice: Voice::Tick,
                gain: TICK_GAIN * accent,
            });
        }
    }
    notes
}

fn hz(midi: u8) -> f32 {
    440.0 * 2f32.powf((f32::from(midi) - 69.0) / 12.0)
}

/// Pads ring on past their bar, so the next bar's chord, or the next
/// mood's, fades in over the last.
const PAD_TAIL_S: f32 = 1.0;

/// The tones that play `note`, timed from the start of its bar.
pub fn tones(note: &Note, beat_s: f32) -> Vec<Tone> {
    let at_s = note.at_beat * beat_s;
    let dur_s = note.beats * beat_s;
    let f = hz(note.midi);
    let base = Tone {
        wave: Wave::Triangle,
        from_hz: f,
        to_hz: f,
        at_s,
        attack_s: 0.005,
        dur_s,
        gain: note.gain,
        lowpass_hz: None,
    };
    match note.voice {
        Voice::Pad => {
            let pad = Tone {
                dur_s: dur_s + PAD_TAIL_S,
                gain: note.gain * 0.6,
                ..base
            }
            .attack(dur_s * 0.3)
            .lowpass(1400.0);
            let detuned = Tone {
                wave: Wave::Sine,
                from_hz: f * 1.004,
                to_hz: f * 1.004,
                ..pad
            };
            vec![pad, detuned]
        }
        Voice::Pluck => vec![Tone { dur_s: 0.6, ..base }.lowpass(2400.0)],
        Voice::Bass => vec![
            Tone {
                wave: Wave::Sine,
                dur_s: dur_s * 1.6,
                ..base
            }
            .attack(0.01),
        ],
        Voice::Tick => vec![
            Tone {
                wave: Wave::Noise,
                dur_s: 0.035,
                ..base
            }
            .attack(0.001)
            .lowpass(7000.0),
        ],
    }
}

#[cfg(test)]
mod tests {
    use game::{PlayerId, Role, Status, Tick};

    use super::*;
    use crate::sound::tests::{SEEKING as SEEK, avatar, view};

    const ALL: [Mood; 5] = [
        Mood::Lobby,
        Mood::Hiding,
        Mood::Seeking,
        Mood::Tense,
        Mood::Results,
    ];

    #[test]
    fn a_bar_is_the_same_every_time_it_is_asked_for() {
        for mood in ALL {
            for i in 0..16 {
                assert_eq!(bar(mood, i), bar(mood, i));
            }
        }
        let melody = |i| {
            bar(Mood::Seeking, i)
                .into_iter()
                .filter(|n| n.voice == Voice::Pluck)
                .collect::<Vec<_>>()
        };
        assert!(
            (0..8).any(|i| melody(i) != melody(i + 1)),
            "the melody moves"
        );
    }

    #[test]
    fn every_note_starts_in_its_bar_in_a_playable_range() {
        for mood in ALL {
            for i in 0..64 {
                for n in bar(mood, i) {
                    assert!((0.0..BEATS_PER_BAR).contains(&n.at_beat));
                    assert!(n.at_beat + n.beats <= BEATS_PER_BAR);
                    assert!(n.voice == Voice::Tick || (28..=96).contains(&n.midi));
                    assert!(n.gain > 0.0 && n.gain <= 0.1, "quiet under the effects");
                }
            }
        }
    }

    fn per_bar(mood: Mood, voice: Voice) -> f32 {
        let n: usize = (0..64)
            .map(|i| bar(mood, i).iter().filter(|n| n.voice == voice).count())
            .sum();
        n as f32 / 64.0
    }

    #[test]
    fn tension_is_faster_busier_and_pulses() {
        assert!(Mood::Tense.bpm() > Mood::Seeking.bpm());
        assert!(Mood::Seeking.bpm() > Mood::Lobby.bpm());
        assert!(per_bar(Mood::Tense, Voice::Pluck) > per_bar(Mood::Seeking, Voice::Pluck));
        assert!(per_bar(Mood::Tense, Voice::Bass) > per_bar(Mood::Seeking, Voice::Bass));
        assert_eq!(per_bar(Mood::Tense, Voice::Tick), 8.0);
        for calm in [Mood::Lobby, Mood::Hiding, Mood::Seeking, Mood::Results] {
            assert_eq!(per_bar(calm, Voice::Tick), 0.0);
        }
    }

    #[test]
    fn the_mood_follows_the_phase_the_clock_the_zone_and_rivals() {
        let me = avatar(1, Role::Hider, 0.0);
        let far = vec![avatar(2, Role::Seeker, 30.0)];
        let mood = |v: &ViewState<'_>| Mood::of(v);
        assert_eq!(mood(&view(Phase::Lobby, None, Vec::new())), Mood::Lobby);
        let hiding = Phase::Hiding { until: Tick(9) };
        assert_eq!(mood(&view(hiding, Some(me), far.clone())), Mood::Hiding);
        let calm = view(SEEK, Some(me), far.clone());
        assert_eq!(mood(&calm), Mood::Seeking);
        let mut late = view(SEEK, Some(me), far.clone());
        late.seconds_left = 10.0;
        assert_eq!(mood(&late), Mood::Tense);
        let mut outside = view(SEEK, Some(me), far);
        outside.threat = Some(game::Threat {
            cause: game::Cause::Zone,
            harm: 1,
        });
        assert_eq!(mood(&outside), Mood::Tense);
        let close = view(SEEK, Some(me), vec![avatar(2, Role::Seeker, 4.0)]);
        assert_eq!(mood(&close), Mood::Tense);
        let mut ally = avatar(3, Role::Hider, 4.0);
        let calm_ally = view(SEEK, Some(me), vec![ally]);
        assert_eq!(mood(&calm_ally), Mood::Seeking, "a teammate is no threat");
        ally.role = Role::Seeker;
        ally.status = Status::Caught;
        assert_eq!(mood(&view(SEEK, Some(me), vec![ally])), Mood::Seeking);
        let results = Phase::Results {
            until: Tick(9),
            winner: Role::Hider,
            champion: Some(PlayerId(1)),
        };
        assert_eq!(mood(&view(results, Some(me), Vec::new())), Mood::Results);
    }

    #[test]
    fn only_a_live_threat_near_you_turns_it_tense() {
        let seek = |me, others| {
            let mut v = view(SEEK, Some(me), others);
            v.config.mode = game::Mode::Zombie;
            v
        };
        let mut out = avatar(1, Role::Hider, 0.0);
        out.status = Status::Caught;
        let watched = avatar(2, Role::Seeker, 0.0);
        assert_eq!(
            Mood::of(&seek(out, vec![watched])),
            Mood::Seeking,
            "watching the seeker after you are caught"
        );

        let me = avatar(1, Role::Hider, 0.0);
        let mut turning = avatar(2, Role::Seeker, 4.0);
        turning.status = Status::Turning { until: Tick(9) };
        assert_eq!(
            Mood::of(&seek(me, vec![turning])),
            Mood::Tense,
            "a zombie rising"
        );
        let mut down = avatar(2, Role::Seeker, 4.0);
        down.status = Status::Down { until: Tick(9) };
        assert_eq!(
            Mood::of(&seek(me, vec![down])),
            Mood::Seeking,
            "a rival who cannot act"
        );
    }

    #[test]
    fn a_mood_that_flickers_still_moves_through_the_progression() {
        let mut c = Conductor::default();
        let mut bars = Vec::new();
        let mut now = 0.0;
        for frame in 0..2000 {
            let mood = if frame % 2 == 0 {
                Mood::Seeking
            } else {
                Mood::Tense
            };
            if let Some(due) = c.tick(mood, now, 0.2) {
                bars.push(due.bar);
            }
            now += 1.0 / 60.0;
        }
        assert!(bars.len() > 8, "{bars:?}");
        assert!(
            bars.iter().enumerate().all(|(i, &b)| b == i as u32),
            "{bars:?}"
        );

        c.reset();
        assert_eq!(c.tick(Mood::Seeking, now, 0.2).map(|d| d.bar), Some(0));
    }

    #[test]
    fn a_pad_rings_into_the_next_bar() {
        let beat_s = 60.0 / Mood::Seeking.bpm();
        let pad = bar(Mood::Seeking, 0)
            .into_iter()
            .find(|n| n.voice == Voice::Pad)
            .map(|n| tones(&n, beat_s));
        let bar_s = BEATS_PER_BAR * beat_s;
        assert!(pad.is_some_and(|t| t.iter().all(|t| t.at_s + t.dur_s > bar_s)));
    }
}
