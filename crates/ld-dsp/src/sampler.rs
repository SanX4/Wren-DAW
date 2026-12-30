//! A built-in sampler: plays one sound file from the keys, at their pitch or
//! the same on every key (for drums), while a key is held or to the end. It
//! follows the sustain pedal and the pitch wheel (two semitones each way unless
//! set otherwise). With **All controllers** on, as in every newly added
//! sampler, it follows volume, pan, expression, and the mod wheel and
//! aftertouch as vibrato.
//!
//! It can also play several files, each on keys and velocities of its own
//! (zones and velocity layers), and loop part of a file while a note sounds.
//!
//! The sounds are handed in, in memory and at the engine's rate, before the
//! sampler first runs (see [`Effect::set_sample`] and [`Effect::set_zones`]).

use crate::synth::{balance, pan_of};
use crate::util::{Smoothed, db_to_gain};
use crate::{Effect, ParamSpec, SampleSource, Scale, Zone};
use std::sync::Arc;

/// The names of the 128 MIDI notes, middle C being C4.
pub(crate) const NOTE_NAMES: &[&str] = &[
    "C-1", "C#-1", "D-1", "D#-1", "E-1", "F-1", "F#-1", "G-1", "G#-1", "A-1", "A#-1", "B-1",
    "C0", "C#0", "D0", "D#0", "E0", "F0", "F#0", "G0", "G#0", "A0", "A#0", "B0",
    "C1", "C#1", "D1", "D#1", "E1", "F1", "F#1", "G1", "G#1", "A1", "A#1", "B1",
    "C2", "C#2", "D2", "D#2", "E2", "F2", "F#2", "G2", "G#2", "A2", "A#2", "B2",
    "C3", "C#3", "D3", "D#3", "E3", "F3", "F#3", "G3", "G#3", "A3", "A#3", "B3",
    "C4", "C#4", "D4", "D#4", "E4", "F4", "F#4", "G4", "G#4", "A4", "A#4", "B4",
    "C5", "C#5", "D5", "D#5", "E5", "F5", "F#5", "G5", "G#5", "A5", "A#5", "B5",
    "C6", "C#6", "D6", "D#6", "E6", "F6", "F#6", "G6", "G#6", "A6", "A#6", "B6",
    "C7", "C#7", "D7", "D#7", "E7", "F7", "F#7", "G7", "G#7", "A7", "A#7", "B7",
    "C8", "C#8", "D8", "D#8", "E8", "F8", "F#8", "G8", "G#8", "A8", "A#8", "B8",
    "C9", "C#9", "D9", "D#9", "E9", "F9", "F#9", "G9",
];
const PLAYS: &[&str] = &["While held", "To the end"];

pub(crate) const SAMPLER_PARAMS: &[ParamSpec] = &[
    ParamSpec { id: "root", name: "Root note", min: 0.0, max: 127.0, default: 60.0, unit: "", scale: Scale::Choice(NOTE_NAMES) },
    ParamSpec::toggle("follow", "Follow keys", 1.0),
    ParamSpec::choice("plays", "Plays", PLAYS),
    ParamSpec::linear("start_ms", "Start", 0.0, 5000.0, 0.0, "ms"),
    ParamSpec::log("attack_ms", "Attack", 1.0, 2000.0, 2.0, "ms"),
    ParamSpec::log("release_ms", "Release", 1.0, 5000.0, 150.0, "ms"),
    ParamSpec::linear("volume_db", "Volume", -40.0, 6.0, 0.0, "dB"),
    // How it is played, kept when a sound is chosen (`crate::PLAYING`).
    crate::BEND_RANGE,
    ParamSpec::toggle(crate::CONTROLLERS, "All controllers", 0.0),
];

/// The longest sound a sampler takes, in seconds.
pub const MAX_SAMPLE_SECONDS: f64 = 60.0;
const VOICES: usize = 16;
const EVENTS: usize = 256;
/// How fast the mod wheel's and aftertouch's vibrato wobbles, in Hz, and how
/// far at most, in semitones.
const VIBRATO_HZ: f64 = 5.5;
const VIBRATO_SEMITONES: f64 = 0.5;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Off,
    Attack,
    Held,
    Release,
}

#[derive(Clone, Copy)]
struct Voice {
    pitch: u8,
    gain: f32,
    /// Where in the sound, in frames.
    at: f64,
    step: f64,
    level: f32,
    stage: Stage,
    age: u64,
    /// The key is up and only the pedal keeps it sounding.
    pedalled: bool,
    /// Its key's aftertouch, 0 to 1.
    touch: f64,
    /// Which of the sampler's files it plays.
    zone: usize,
}

impl Voice {
    const SILENT: Voice = Voice {
        pitch: 0,
        gain: 0.0,
        at: 0.0,
        step: 1.0,
        level: 0.0,
        stage: Stage::Off,
        age: 0,
        pedalled: false,
        touch: 0.0,
        zone: 0,
    };
}

#[derive(Clone, Copy)]
struct Event {
    offset: usize,
    /// A MIDI message on channel 1; a note with velocity 0 ends.
    message: [u8; 3],
}

pub(crate) struct Sampler {
    sample_rate: f32,
    /// The files it plays: one, on every key, for a sampler with one file.
    zones: Vec<Zone>,
    root: f32,
    follow: bool,
    to_the_end: bool,
    start: f64,
    attack: f32,
    release: f32,
    release_seconds: f32,
    volume: Smoothed,
    voices: [Voice; VOICES],
    events: [Event; EVENTS],
    pending: usize,
    started: u64,
    pedal: bool,
    /// What the pitch wheel multiplies every voice's speed by.
    bend: f64,
    /// Where the pitch wheel is, from -1 to 1, and how far it bends.
    wheel_at: f64,
    bend_range: f64,
    /// Volume, pan, expression, the mod wheel and aftertouch are followed.
    controllers: bool,
    /// The volume and expression controllers' gain.
    channel_volume: Smoothed,
    expression: Smoothed,
    pan: Smoothed,
    /// The mod wheel and channel aftertouch, 0 to 1.
    wheel: f64,
    touch: f64,
    vibrato_phase: f64,
}

impl Sampler {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        let full = || {
            let mut level = Smoothed::new(0.01, sample_rate);
            level.set(1.0);
            level
        };
        Box::new(Sampler {
            sample_rate,
            zones: Vec::new(),
            root: 60.0,
            follow: true,
            to_the_end: false,
            start: 0.0,
            attack: 1.0,
            release: 1.0,
            release_seconds: 0.15,
            volume: Smoothed::new(0.01, sample_rate),
            voices: [Voice::SILENT; VOICES],
            events: [Event { offset: 0, message: [0; 3] }; EVENTS],
            pending: 0,
            started: 0,
            pedal: false,
            bend: 1.0,
            wheel_at: 0.0,
            bend_range: 2.0,
            controllers: false,
            channel_volume: full(),
            expression: full(),
            pan: Smoothed::new(0.01, sample_rate),
            wheel: 0.0,
            touch: 0.0,
            vibrato_phase: 0.0,
        })
    }

    /// Per-sample step of an envelope stage that lasts `ms`.
    fn rate(&self, ms: f32) -> f32 {
        1.0 / (ms * 0.001 * self.sample_rate).max(1.0)
    }

    /// How long the longest file that does not loop is, in frames.
    fn frames(&self) -> usize {
        self.zones.iter().filter(|z| z.looped.is_none()).map(|z| z.sound.left().len()).max().unwrap_or(0)
    }

    /// Starts a note in each file that plays this key at this velocity.
    fn start(&mut self, pitch: u8, velocity: u8) {
        for zone in 0..self.zones.len() {
            let z = &self.zones[zone];
            let plays = (z.keys.0..=z.keys.1).contains(&pitch) && (z.velocities.0..=z.velocities.1).contains(&velocity);
            if plays && self.start < z.sound.left().len() as f64 {
                let root = z.root.map_or(f64::from(self.root), f64::from);
                self.start_voice(zone, root, pitch, velocity);
            }
        }
    }

    fn start_voice(&mut self, zone: usize, root: f64, pitch: u8, velocity: u8) {
        self.started += 1;
        let slot = self
            .voices
            .iter()
            .position(|v| v.stage == Stage::Off)
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        let step = if self.follow { 2_f64.powf((f64::from(pitch) - root) / 12.0) } else { 1.0 };
        let velocity = f32::from(velocity.min(127)) / 127.0;
        self.voices[slot] = Voice {
            pitch,
            gain: velocity * velocity,
            at: self.start,
            step,
            level: 0.0,
            stage: Stage::Attack,
            age: self.started,
            pedalled: false,
            touch: 0.0,
            zone,
        };
    }

    fn stop(&mut self, pitch: u8) {
        // A sound that plays to the end does not stop when the key is let go,
        // unless it loops and would never end.
        let zones = &self.zones;
        let to_the_end = self.to_the_end;
        let lasts = |v: &Voice| to_the_end && zones.get(v.zone).is_some_and(|z| z.looped.is_none());
        for voice in self.voices.iter_mut().filter(|v| v.pitch == pitch && v.stage != Stage::Off && !lasts(v)) {
            if self.pedal {
                voice.pedalled = true;
            } else {
                voice.stage = Stage::Release;
            }
        }
    }

    fn pedal(&mut self, down: bool) {
        self.pedal = down;
        if !down {
            for voice in self.voices.iter_mut().filter(|v| v.pedalled && v.stage != Stage::Off) {
                voice.pedalled = false;
                voice.stage = Stage::Release;
            }
        }
    }

    fn apply(&mut self, event: Event) {
        let [status, first, second] = event.message;
        match status & 0xF0 {
            0x90 if second > 0 => self.start(first, second),
            0x80 | 0x90 => self.stop(first),
            0xB0 if first == 64 => self.pedal(second >= 64),
            0xB0 if self.controllers => {
                let level = f32::from(second.min(127)) / 127.0;
                match first {
                    1 => self.wheel = f64::from(level),
                    7 => self.channel_volume.set(level * level),
                    10 => self.pan.set(pan_of(second)),
                    11 => self.expression.set(level * level),
                    _ => {}
                }
            }
            0xE0 => {
                self.wheel_at = (f64::from(second & 0x7F) * 128.0 + f64::from(first & 0x7F) - 8192.0) / 8192.0;
                self.bend = 2_f64.powf(self.wheel_at * self.bend_range / 12.0);
            }
            0xD0 if self.controllers => self.touch = f64::from(first.min(127)) / 127.0,
            0xA0 if self.controllers => {
                for voice in self.voices.iter_mut().filter(|v| v.pitch == first && v.stage != Stage::Off) {
                    voice.touch = f64::from(second.min(127)) / 127.0;
                }
            }
            _ => {}
        }
    }

    /// Keeps the events in order of time, for the block to play through.
    fn queue(&mut self, offset: usize, message: [u8; 3]) {
        if self.pending == EVENTS {
            return;
        }
        let at = self.events[..self.pending].iter().rposition(|e| e.offset <= offset).map_or(0, |i| i + 1);
        self.events.copy_within(at..self.pending, at + 1);
        self.events[at] = Event { offset, message };
        self.pending += 1;
    }
}

/// The sound at a place between frames, with straight lines between them.
fn read(channel: &[f32], at: f64) -> f32 {
    let i = at as usize;
    let Some(&a) = channel.get(i) else { return 0.0 };
    let b = channel.get(i + 1).copied().unwrap_or(0.0);
    a + (b - a) * (at - i as f64) as f32
}

impl Effect for Sampler {
    fn set_params(&mut self, v: &[f32], _tempo: f64) {
        self.root = v[0].round();
        self.follow = v[1] >= 0.5;
        self.to_the_end = v[2] >= 0.5;
        self.start = f64::from(v[3]) * 0.001 * f64::from(self.sample_rate);
        self.attack = self.rate(v[4]);
        self.release = self.rate(v[5]);
        self.release_seconds = v[5] * 0.001;
        self.volume.set(db_to_gain(v[6]));
        // Older projects have neither: two semitones, and only pedal and bend.
        self.bend_range = f64::from(v.get(7).copied().unwrap_or(2.0));
        self.bend = 2_f64.powf(self.wheel_at * self.bend_range / 12.0);
        self.controllers = v.get(8).is_some_and(|&on| on >= 0.5);
    }

    fn set_sample(&mut self, sample: Option<Arc<dyn SampleSource>>) {
        let whole = |sound| Zone { sound, root: None, keys: (0, 127), velocities: (0, 127), looped: None };
        self.set_zones(sample.into_iter().map(whole).collect());
    }

    fn set_zones(&mut self, mut zones: Vec<Zone>) {
        for zone in &mut zones {
            // Within the file, whose length in seconds may have been rounded up,
            // and at least a frame long, as a shorter one would never finish.
            let end = zone.sound.left().len() as f64;
            zone.looped = zone.looped.map(|(from, to)| (from.max(0.0), to.min(end))).filter(|(from, to)| to - from >= 1.0);
        }
        self.zones = zones;
        self.voices = [Voice::SILENT; VOICES];
    }

    fn note(&mut self, offset: usize, pitch: u8, velocity: u8) {
        if pitch <= 127 {
            self.queue(offset, [0x90, pitch, velocity.min(127)]);
        }
    }

    fn midi(&mut self, offset: usize, message: [u8; 3]) {
        self.queue(offset, message);
    }

    fn notes_off(&mut self) {
        self.pending = 0;
        self.pedal = false;
        self.bend = 1.0;
        self.wheel_at = 0.0;
        self.channel_volume.set(1.0);
        self.expression.set(1.0);
        self.pan.set(0.0);
        self.wheel = 0.0;
        self.touch = 0.0;
        for voice in &mut self.voices {
            voice.pedalled = false;
            voice.touch = 0.0;
            if voice.stage != Stage::Off {
                voice.stage = Stage::Release;
            }
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        let mut next = 0;
        for i in 0..frames {
            while next < self.pending && self.events[next].offset <= i {
                self.apply(self.events[next]);
                next += 1;
            }
            if self.zones.is_empty() {
                continue;
            }
            // The mod wheel and aftertouch wobble the pitch; a key's own
            // pressure only its note's.
            let wheel = self.wheel.max(self.touch);
            let wobbling = wheel > 0.0 || self.voices.iter().any(|v| v.touch > 0.0 && v.stage != Stage::Off);
            let mut wobble = 0.0;
            if wobbling {
                self.vibrato_phase = (self.vibrato_phase + VIBRATO_HZ / f64::from(self.sample_rate)).fract();
                wobble = (self.vibrato_phase * std::f64::consts::TAU).sin();
            }
            let (mut sum_left, mut sum_right) = (0.0, 0.0);
            for voice in self.voices.iter_mut().filter(|v| v.stage != Stage::Off) {
                let Some(zone) = self.zones.get(voice.zone) else {
                    voice.stage = Stage::Off;
                    continue;
                };
                let (l, r) = (zone.sound.left(), zone.sound.right());
                match voice.stage {
                    Stage::Attack => {
                        voice.level += self.attack;
                        if voice.level >= 1.0 {
                            voice.level = 1.0;
                            voice.stage = Stage::Held;
                        }
                    }
                    Stage::Release => {
                        voice.level -= self.release;
                        if voice.level <= 0.0 {
                            voice.level = 0.0;
                            voice.stage = Stage::Off;
                        }
                    }
                    Stage::Held | Stage::Off => {}
                }
                let gain = voice.level * voice.gain;
                sum_left += read(l, voice.at) * gain;
                sum_right += read(r, voice.at) * gain;
                let depth = wheel.max(voice.touch) * VIBRATO_SEMITONES;
                let vibrato = if depth > 0.0 { 2_f64.powf(depth * wobble / 12.0) } else { 1.0 };
                voice.at += voice.step * self.bend * vibrato;
                if let Some((from, to)) = zone.looped.filter(|(_, to)| voice.at >= *to) {
                    voice.at = from + (voice.at - from) % (to - from);
                }
                // The sound has ended.
                if voice.at >= l.len() as f64 {
                    voice.stage = Stage::Off;
                }
            }
            let volume = self.volume.tick() * self.channel_volume.tick() * self.expression.tick();
            let (to_left, to_right) = balance(self.pan.tick());
            left[i] += sum_left * volume * to_left;
            right[i] += sum_right * volume * to_right;
        }
        while next < self.pending {
            self.apply(self.events[next]);
            next += 1;
        }
        self.pending = 0;
    }

    fn tail_seconds(&self) -> f64 {
        let length = if self.to_the_end { self.frames() as f64 / f64::from(self.sample_rate) } else { 0.0 };
        length + f64::from(self.release_seconds) + 0.05
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::*;
    use crate::SampleSource;
    use std::sync::Arc;

    struct Tone(Vec<f32>);

    impl SampleSource for Tone {
        fn left(&self) -> &[f32] {
            &self.0
        }
        fn right(&self) -> &[f32] {
            &self.0
        }
    }

    /// A sampler holding one second of a 440 Hz sine.
    fn sampler(settings: &[(&str, f32)]) -> Box<dyn crate::Effect> {
        let mut sampler = make("sampler", settings);
        sampler.set_sample(Some(Arc::new(Tone(sine(SR as usize, 440.0, 0.5)))));
        sampler
    }

    fn play(effect: &mut dyn crate::Effect, frames: usize) -> Vec<f32> {
        let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
        for (l, r) in left.chunks_mut(256).zip(right.chunks_mut(256)) {
            effect.process(l, r);
        }
        left
    }

    fn pitch(samples: &[f32]) -> f32 {
        let ups = samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f32 / (samples.len() as f32 / SR as f32)
    }

    #[test]
    fn the_root_note_plays_the_sound_as_it_is_and_others_follow_the_keys() {
        let mut s = sampler(&[]);
        s.note(0, 60, 127);
        assert!((pitch(&play(s.as_mut(), 24_000)) - 440.0).abs() < 4.0);
        let mut s = sampler(&[]);
        s.note(0, 72, 127);
        assert!((pitch(&play(s.as_mut(), 12_000)) - 880.0).abs() < 8.0, "an octave up");
        let mut s = sampler(&[("follow", 0.0)]);
        s.note(0, 72, 127);
        assert!((pitch(&play(s.as_mut(), 24_000)) - 440.0).abs() < 4.0, "the same on every key");
    }

    #[test]
    fn a_held_sound_stops_on_release_and_a_one_shot_plays_on() {
        let mut s = sampler(&[("release_ms", 10.0)]);
        s.note(0, 60, 127);
        play(s.as_mut(), 4800);
        s.note(0, 60, 0);
        play(s.as_mut(), 1200);
        assert!(peak(&play(s.as_mut(), 1200)) < 1e-6, "let go, it stops");

        let mut s = sampler(&[("plays", 1.0), ("release_ms", 10.0)]);
        s.note(0, 60, 127);
        play(s.as_mut(), 4800);
        s.note(0, 60, 0);
        play(s.as_mut(), 1200);
        assert!(peak(&play(s.as_mut(), 1200)) > 0.1, "plays on to the end");
        play(s.as_mut(), SR as usize);
        assert!(peak(&play(s.as_mut(), 1200)) < 1e-6, "and stops there");
    }

    #[test]
    fn without_a_sound_or_past_its_end_there_is_silence() {
        let mut empty = make("sampler", &[]);
        empty.note(0, 60, 127);
        assert!(play(empty.as_mut(), 4800).iter().all(|&x| x == 0.0));
        let mut late = sampler(&[("start_ms", 5000.0)]);
        late.note(0, 60, 127);
        assert!(play(late.as_mut(), 4800).iter().all(|&x| x == 0.0));
    }

    #[test]
    fn the_sustain_pedal_and_the_pitch_wheel_are_followed() {
        let mut s = sampler(&[("release_ms", 10.0)]);
        s.midi(0, [0xB0, 64, 127]);
        s.note(0, 60, 127);
        play(s.as_mut(), 4800);
        s.note(0, 60, 0);
        play(s.as_mut(), 1200);
        assert!(peak(&play(s.as_mut(), 1200)) > 0.1, "the pedal keeps it sounding");
        s.midi(0, [0xB0, 64, 0]);
        play(s.as_mut(), 1200);
        assert!(peak(&play(s.as_mut(), 1200)) < 1e-6, "and letting it up stops it");

        let mut s = sampler(&[]);
        s.midi(0, [0xE0, 127, 127]);
        s.note(0, 60, 127);
        assert!((pitch(&play(s.as_mut(), 24_000)) - 493.9).abs() < 6.0, "two semitones up");
    }

    #[test]
    fn the_bend_range_is_a_setting() {
        let mut s = sampler(&[("bend_range", 12.0)]);
        s.midi(0, [0xE0, 127, 127]);
        s.note(0, 60, 127);
        assert!((pitch(&play(s.as_mut(), 12_000)) - 880.0).abs() < 8.0, "an octave up");
    }

    #[test]
    fn controllers_are_followed_only_when_switched_on() {
        let level = |controllers: f32, message: [u8; 3]| {
            let mut s = sampler(&[("controllers", controllers)]);
            s.midi(0, message);
            s.note(0, 60, 127);
            let (mut left, mut right) = (vec![0.0; 24_000], vec![0.0; 24_000]);
            for (l, r) in left.chunks_mut(256).zip(right.chunks_mut(256)) {
                s.process(l, r);
            }
            (peak(&left[4800..]), peak(&right[4800..]), left)
        };
        let (plain, _, plain_wave) = level(1.0, [0xB0, 7, 127]);
        for down in [[0xB0, 7, 0], [0xB0, 11, 0]] {
            assert!(level(1.0, down).0 < plain * 0.01, "{down:?} turns it down");
            assert!(level(0.0, down).0 > plain * 0.9, "{down:?} is not followed in a song from before");
        }
        let (left, right, _) = level(1.0, [0xB0, 10, 127]);
        assert!(right > left * 3.0, "panned right");
        for wobble in [[0xB0, 1, 127], [0xD0, 127, 0]] {
            let moved = level(1.0, wobble).2;
            assert!(moved.iter().zip(&plain_wave).any(|(a, b)| (a - b).abs() > 0.01), "{wobble:?} adds vibrato");
            assert_eq!(level(0.0, wobble).2, plain_wave);
        }
    }

    fn zone(hz: f32, amplitude: f32, seconds: f32, keys: (u8, u8), velocities: (u8, u8)) -> crate::Zone {
        let tone: Arc<dyn SampleSource> = Arc::new(Tone(sine((seconds * SR as f32) as usize, hz, amplitude)));
        crate::Zone { sound: tone, root: Some(60), keys, velocities, looped: None }
    }

    #[test]
    fn each_file_plays_its_own_keys_and_velocities() {
        let zones = || vec![zone(440.0, 0.5, 1.0, (0, 59), (1, 127)), zone(330.0, 0.1, 1.0, (60, 127), (1, 63)), zone(330.0, 0.5, 1.0, (60, 127), (64, 127))];
        let mut s = make("sampler", &[]);
        s.set_zones(zones());
        s.note(0, 60, 127);
        let loud = play(s.as_mut(), 12_000);
        assert!((pitch(&loud) - 330.0).abs() < 6.0, "the upper keys' file: {} Hz", pitch(&loud));
        assert!(peak(&loud[4800..]) > 0.4, "the hard layer");

        let mut s = make("sampler", &[]);
        s.set_zones(zones());
        s.note(0, 60, 40);
        assert!(peak(&play(s.as_mut(), 12_000)[4800..]) < 0.1 * 0.2, "the soft layer, played softly");

        let mut s = make("sampler", &[]);
        s.set_zones(zones());
        s.note(0, 59, 127);
        let low = play(s.as_mut(), 12_000);
        assert!((pitch(&low) - 440.0 * 2_f32.powf(-1.0 / 12.0)).abs() < 6.0, "the lower keys' file, from its own root");
    }

    #[test]
    fn a_loop_keeps_a_held_note_sounding_until_it_is_let_go() {
        let mut short = zone(440.0, 0.5, 0.1, (0, 127), (1, 127));
        short.looped = Some((0.02 * SR as f64, 0.08 * SR as f64));
        let mut s = make("sampler", &[("release_ms", 10.0), ("plays", 1.0)]);
        s.set_zones(vec![short]);
        s.note(0, 60, 127);
        play(s.as_mut(), SR as usize);
        assert!(peak(&play(s.as_mut(), 2400)) > 0.3, "still sounding long after the file's end");
        s.note(0, 60, 0);
        play(s.as_mut(), 2400);
        assert!(peak(&play(s.as_mut(), 1200)) < 1e-6, "a looped sound stops when let go, even one set to play to the end");
    }

    #[test]
    fn a_loop_to_the_files_end_goes_round_and_one_that_cannot_be_is_ignored() {
        let held = |looped: (f64, f64)| {
            // A step that is not whole frames, so that the end is hardly ever hit exactly.
            let mut whole = zone(440.0, 0.5, 0.1, (0, 127), (1, 127));
            whole.looped = Some(looped);
            let mut s = make("sampler", &[]);
            s.set_zones(vec![whole]);
            s.note(0, 61, 127);
            play(s.as_mut(), SR as usize);
            peak(&play(s.as_mut(), 2400))
        };
        let frames = 0.1 * SR as f64;
        assert!(held((0.0, frames)) > 0.3);
        assert!(held((0.0, frames + 0.9)) > 0.3, "a length rounded up");
        assert!(held((0.0, frames * 5.0)) > 0.3, "far past the end is up to the end");
        // From a damaged file: no loop, rather than one that never finishes.
        assert_eq!(held((100.0, 100.0 + 1.0e-12)), 0.0);
        assert_eq!(held((frames * 2.0, frames * 3.0)), 0.0);
    }

    #[test]
    fn notes_are_named_from_c_minus_one() {
        assert_eq!(super::NOTE_NAMES.len(), 128);
        assert_eq!((super::NOTE_NAMES[0], super::NOTE_NAMES[60], super::NOTE_NAMES[127]), ("C-1", "C4", "G9"));
    }
}
