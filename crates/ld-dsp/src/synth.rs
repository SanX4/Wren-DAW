//! A small built-in synthesizer, so MIDI items make sound without plugins. It
//! follows the sustain pedal, the pitch wheel (two semitones each way), the mod
//! wheel (vibrato) and expression.

use crate::util::{Smoothed, db_to_gain, flush};
use crate::{Effect, ParamSpec, Scale};

const WAVES: &[&str] = &["Saw", "Square", "Triangle", "Sine"];

pub(crate) const SYNTH_PARAMS: &[ParamSpec] = &[
    ParamSpec { id: "wave", name: "Wave", min: 0.0, max: 3.0, default: 0.0, unit: "", scale: Scale::Choice(WAVES) },
    ParamSpec::log("attack_ms", "Attack", 1.0, 2000.0, 5.0, "ms"),
    ParamSpec::log("decay_ms", "Decay", 1.0, 5000.0, 300.0, "ms"),
    ParamSpec::linear("sustain", "Sustain", 0.0, 1.0, 0.6, ""),
    ParamSpec::log("release_ms", "Release", 1.0, 5000.0, 250.0, "ms"),
    ParamSpec::log("cutoff", "Brightness", 100.0, 20000.0, 5000.0, "Hz"),
    ParamSpec::linear("volume_db", "Volume", -40.0, 6.0, -8.0, "dB"),
];

/// Notes that can sound at once. A new note beyond this takes the oldest one's place.
const VOICES: usize = 16;
/// Note and controller events kept for one block. More are dropped.
const EVENTS: usize = 256;
/// How far the pitch wheel goes, in semitones.
const BEND_SEMITONES: f32 = 2.0;
/// Vibrato with the mod wheel all the way: its speed and depth in semitones.
const VIBRATO_HZ: f32 = 5.5;
const VIBRATO_SEMITONES: f32 = 0.5;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy)]
struct Voice {
    pitch: u8,
    gain: f32,
    phase: f32,
    step: f32,
    level: f32,
    stage: Stage,
    /// When it started, to find the oldest.
    age: u64,
    /// The key is up and only the pedal keeps it sounding.
    pedalled: bool,
}

impl Voice {
    const SILENT: Voice = Voice { pitch: 0, gain: 0.0, phase: 0.0, step: 0.0, level: 0.0, stage: Stage::Off, age: 0, pedalled: false };
}

#[derive(Clone, Copy)]
struct Event {
    offset: usize,
    /// A MIDI message on channel 1; a note with velocity 0 ends.
    message: [u8; 3],
}

pub(crate) struct Synth {
    sample_rate: f32,
    wave: usize,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    release_seconds: f32,
    /// One-pole low-pass coefficient, used twice.
    cutoff: Smoothed,
    volume: Smoothed,
    voices: [Voice; VOICES],
    events: [Event; EVENTS],
    pending: usize,
    started: u64,
    low: [f32; 2],
    pedal: bool,
    /// What the pitch wheel multiplies every frequency by.
    bend: f32,
    /// The mod wheel, 0 to 1.
    vibrato: f32,
    /// Where the vibrato's wave is, 0 to 1.
    wobble: f32,
    expression: Smoothed,
}

impl Synth {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        let mut expression = Smoothed::new(0.01, sample_rate);
        expression.set(1.0);
        Box::new(Synth {
            sample_rate,
            wave: 0,
            attack: 0.0,
            decay: 0.0,
            sustain: 0.6,
            release: 0.0,
            release_seconds: 0.25,
            cutoff: Smoothed::new(0.01, sample_rate),
            volume: Smoothed::new(0.01, sample_rate),
            voices: [Voice::SILENT; VOICES],
            events: [Event { offset: 0, message: [0; 3] }; EVENTS],
            pending: 0,
            started: 0,
            low: [0.0; 2],
            pedal: false,
            bend: 1.0,
            vibrato: 0.0,
            wobble: 0.0,
            expression,
        })
    }

    /// Per-sample step of an envelope stage that lasts `ms`.
    fn rate(&self, ms: f32) -> f32 {
        1.0 / (ms * 0.001 * self.sample_rate).max(1.0)
    }

    fn start(&mut self, pitch: u8, velocity: u8) {
        self.started += 1;
        let hz = 440.0 * 2_f32.powf((f32::from(pitch) - 69.0) / 12.0);
        let slot = self
            .voices
            .iter()
            .position(|v| v.stage == Stage::Off)
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        let velocity = f32::from(velocity.min(127)) / 127.0;
        self.voices[slot] = Voice {
            pitch,
            gain: velocity * velocity,
            phase: 0.0,
            step: (hz / self.sample_rate).min(0.49),
            level: 0.0,
            stage: Stage::Attack,
            age: self.started,
            pedalled: false,
        };
    }

    fn stop(&mut self, pitch: u8) {
        for voice in self.voices.iter_mut().filter(|v| v.pitch == pitch && v.stage != Stage::Off) {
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
            0xB0 => match first {
                1 => self.vibrato = f32::from(second.min(127)) / 127.0,
                11 => {
                    let level = f32::from(second.min(127)) / 127.0;
                    self.expression.set(level * level);
                }
                64 => self.pedal(second >= 64),
                _ => {}
            },
            0xE0 => {
                let wheel = (f32::from(second & 0x7F) * 128.0 + f32::from(first & 0x7F) - 8192.0) / 8192.0;
                self.bend = 2_f32.powf(wheel * BEND_SEMITONES / 12.0);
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

/// Smooths the jump in a saw or square wave, which would otherwise alias.
fn blep(phase: f32, step: f32) -> f32 {
    if phase < step {
        let t = phase / step;
        2.0 * t - t * t - 1.0
    } else if phase > 1.0 - step {
        let t = (phase - 1.0) / step;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

fn oscillator(wave: usize, phase: f32, step: f32) -> f32 {
    match wave {
        0 => 2.0 * phase - 1.0 - blep(phase, step),
        1 => {
            let square = if phase < 0.5 { 1.0 } else { -1.0 };
            square + blep(phase, step) - blep((phase + 0.5).fract(), step)
        }
        2 => 4.0 * (phase - 0.5).abs() - 1.0,
        _ => (phase * std::f32::consts::TAU).sin(),
    }
}

impl Effect for Synth {
    fn set_params(&mut self, v: &[f32], _tempo: f64) {
        self.wave = (v[0].round() as usize).min(WAVES.len() - 1);
        self.attack = self.rate(v[1]);
        self.decay = self.rate(v[2]);
        self.sustain = v[3];
        self.release = self.rate(v[4]);
        self.release_seconds = v[4] * 0.001;
        let cutoff = v[5].min(self.sample_rate * 0.45);
        self.cutoff.set(1.0 - (-std::f32::consts::TAU * cutoff / self.sample_rate).exp());
        self.volume.set(db_to_gain(v[6]));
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
        self.vibrato = 0.0;
        self.expression.set(1.0);
        for voice in &mut self.voices {
            voice.pedalled = false;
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
            let mut tune = self.bend;
            if self.vibrato > 0.0 {
                self.wobble = (self.wobble + VIBRATO_HZ / self.sample_rate).fract();
                let semitones = self.vibrato * VIBRATO_SEMITONES * (self.wobble * std::f32::consts::TAU).sin();
                tune *= 2_f32.powf(semitones / 12.0);
            }
            let mut sum = 0.0;
            for voice in self.voices.iter_mut().filter(|v| v.stage != Stage::Off) {
                match voice.stage {
                    Stage::Attack => {
                        voice.level += self.attack;
                        if voice.level >= 1.0 {
                            voice.level = 1.0;
                            voice.stage = Stage::Decay;
                        }
                    }
                    Stage::Decay => {
                        voice.level -= self.decay * (1.0 - self.sustain).max(0.001);
                        if voice.level <= self.sustain {
                            voice.level = self.sustain;
                            voice.stage = Stage::Sustain;
                        }
                    }
                    Stage::Sustain => voice.level = self.sustain,
                    Stage::Release => {
                        voice.level -= self.release;
                        if voice.level <= 0.0 {
                            voice.level = 0.0;
                            voice.stage = Stage::Off;
                        }
                    }
                    Stage::Off => {}
                }
                let step = (voice.step * tune).min(0.49);
                sum += oscillator(self.wave, voice.phase, step) * voice.level * voice.gain;
                voice.phase += step;
                if voice.phase >= 1.0 {
                    voice.phase -= 1.0;
                }
            }
            let a = self.cutoff.tick();
            self.low[0] = flush(self.low[0] + a * (sum - self.low[0]));
            self.low[1] = flush(self.low[1] + a * (self.low[0] - self.low[1]));
            let out = self.low[1] * self.volume.tick() * self.expression.tick() * 0.3;
            left[i] += out;
            right[i] += out;
        }
        // Events past the end of a short block play at the start of the next.
        while next < self.pending {
            self.apply(self.events[next]);
            next += 1;
        }
        self.pending = 0;
    }

    fn tail_seconds(&self) -> f64 {
        f64::from(self.release_seconds) + 0.05
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::*;

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn pitch(samples: &[f32]) -> f32 {
        let ups = samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f32 / (samples.len() as f32 / SR as f32)
    }

    fn play(synth: &mut dyn crate::Effect, frames: usize) -> Vec<f32> {
        let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
        for (l, r) in left.chunks_mut(256).zip(right.chunks_mut(256)) {
            synth.process(l, r);
        }
        assert_eq!(left, right, "the synth is mono");
        left
    }

    #[test]
    fn a_note_sounds_at_its_pitch_from_its_sample_and_stops_after_release() {
        let mut synth = make("synth", &[("wave", 3.0), ("cutoff", 20_000.0)]);
        synth.note(100, 69, 100);
        let held = play(synth.as_mut(), 256);
        assert!(held[..100].iter().all(|&s| s == 0.0), "nothing before the note's sample");
        assert!(held[101..].iter().any(|&s| s != 0.0));
        let held = play(synth.as_mut(), SR as usize);
        assert!((pitch(&held) - 440.0).abs() < 3.0, "{} Hz", pitch(&held));
        assert!(rms(&held) > 0.01);

        synth.note(0, 69, 0);
        play(synth.as_mut(), SR as usize / 2); // the release is 250 ms
        let after = play(synth.as_mut(), 4096);
        assert!(after.iter().all(|&s| s.abs() < 1e-4), "silent once released");
    }

    #[test]
    fn harder_notes_are_louder_and_chords_sum() {
        let level = |velocity: u8, pitches: &[u8]| {
            let mut synth = make("synth", &[]);
            for &p in pitches {
                synth.note(0, p, velocity);
            }
            rms(&play(synth.as_mut(), SR as usize / 2)[SR as usize / 4..])
        };
        assert!(level(127, &[60]) > level(40, &[60]) * 3.0);
        assert!(level(100, &[60, 64, 67]) > level(100, &[60]) * 1.3);
    }

    #[test]
    fn the_sustain_pedal_holds_notes_until_it_is_lifted() {
        let mut synth = make("synth", &[("release_ms", 10.0)]);
        synth.midi(0, [0xB0, 64, 127]);
        synth.note(0, 60, 100);
        synth.note(64, 60, 0);
        play(synth.as_mut(), SR as usize / 2);
        assert!(rms(&play(synth.as_mut(), 4096)) > 0.01, "held by the pedal");
        synth.midi(0, [0xB0, 64, 0]);
        play(synth.as_mut(), 4096);
        assert!(play(synth.as_mut(), 1024).iter().all(|&s| s.abs() < 1e-5), "let go with the pedal");

        synth.midi(0, [0xB0, 64, 127]);
        synth.note(0, 60, 100);
        synth.note(1, 60, 0);
        play(synth.as_mut(), 4096);
        synth.notes_off();
        synth.note(2048, 62, 100);
        synth.note(2049, 62, 0);
        play(synth.as_mut(), 8192);
        assert!(play(synth.as_mut(), 1024).iter().all(|&s| s.abs() < 1e-5), "stopping lifts the pedal too");
    }

    #[test]
    fn the_pitch_wheel_bends_and_expression_sets_the_level() {
        let mut synth = make("synth", &[("wave", 3.0), ("cutoff", 20_000.0)]);
        synth.note(0, 69, 100);
        synth.midi(0, [0xE0, 127, 127]);
        let up = play(synth.as_mut(), SR as usize);
        assert!((pitch(&up) - 493.9).abs() < 3.0, "two semitones up: {} Hz", pitch(&up));
        synth.midi(0, [0xE0, 0, 64]);
        let level = rms(&play(synth.as_mut(), SR as usize));
        let back = play(synth.as_mut(), SR as usize);
        assert!((pitch(&back) - 440.0).abs() < 3.0, "{} Hz", pitch(&back));
        synth.midi(0, [0xB0, 11, 0]);
        play(synth.as_mut(), SR as usize / 4);
        assert!(rms(&play(synth.as_mut(), 4096)) < level * 0.01);
    }

    #[test]
    fn the_mod_wheel_adds_vibrato() {
        let sound = |wheel: u8| {
            let mut synth = make("synth", &[("wave", 3.0), ("cutoff", 20_000.0)]);
            synth.midi(0, [0xB0, 1, wheel]);
            synth.note(0, 69, 100);
            play(synth.as_mut(), SR as usize / 2)
        };
        let (still, moving) = (sound(0), sound(127));
        assert!(still.iter().zip(&moving).any(|(a, b)| (a - b).abs() > 0.01));
        assert!((pitch(&moving) - 440.0).abs() < 8.0, "around the same note");
    }

    #[test]
    fn notes_off_releases_everything() {
        let mut synth = make("synth", &[("release_ms", 10.0)]);
        for p in 40..80 {
            synth.note(0, p, 90); // more than it has voices
        }
        assert!(rms(&play(synth.as_mut(), 4096)) > 0.0);
        synth.notes_off();
        play(synth.as_mut(), 4096);
        assert!(play(synth.as_mut(), 1024).iter().all(|&s| s.abs() < 1e-5));
    }
}
