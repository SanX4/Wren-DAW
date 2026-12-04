//! A small built-in synthesizer, so MIDI items make sound without plugins.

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
/// Note events kept for one block. More are dropped.
const EVENTS: usize = 256;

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
}

impl Voice {
    const SILENT: Voice = Voice { pitch: 0, gain: 0.0, phase: 0.0, step: 0.0, level: 0.0, stage: Stage::Off, age: 0 };
}

#[derive(Clone, Copy)]
struct Event {
    offset: usize,
    pitch: u8,
    velocity: u8,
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
}

impl Synth {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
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
            events: [Event { offset: 0, pitch: 0, velocity: 0 }; EVENTS],
            pending: 0,
            started: 0,
            low: [0.0; 2],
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
        };
    }

    fn stop(&mut self, pitch: u8) {
        for voice in self.voices.iter_mut().filter(|v| v.pitch == pitch && v.stage != Stage::Off) {
            if voice.stage != Stage::Release {
                voice.stage = Stage::Release;
            }
        }
    }

    fn apply(&mut self, event: Event) {
        if event.velocity == 0 { self.stop(event.pitch) } else { self.start(event.pitch, event.velocity) }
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
        if pitch > 127 || self.pending == EVENTS {
            return;
        }
        // Kept in order of time, for the block to play through.
        let event = Event { offset, pitch, velocity };
        let at = self.events[..self.pending].iter().rposition(|e| e.offset <= offset).map_or(0, |i| i + 1);
        self.events.copy_within(at..self.pending, at + 1);
        self.events[at] = event;
        self.pending += 1;
    }

    fn notes_off(&mut self) {
        self.pending = 0;
        for voice in &mut self.voices {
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
                sum += oscillator(self.wave, voice.phase, voice.step) * voice.level * voice.gain;
                voice.phase += voice.step;
                if voice.phase >= 1.0 {
                    voice.phase -= 1.0;
                }
            }
            let a = self.cutoff.tick();
            self.low[0] = flush(self.low[0] + a * (sum - self.low[0]));
            self.low[1] = flush(self.low[1] + a * (self.low[0] - self.low[1]));
            let out = self.low[1] * self.volume.tick() * 0.3;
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
