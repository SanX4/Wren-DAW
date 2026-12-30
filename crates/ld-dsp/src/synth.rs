//! A small built-in synthesizer, so MIDI items make sound without plugins. It
//! follows the sustain pedal, the pitch wheel (two semitones each way unless
//! set otherwise), the mod wheel (vibrato) and expression. With **All
//! controllers** on, as in every newly added synth, it follows volume,
//! pan and aftertouch too, which adds vibrato like the mod wheel.

use crate::util::{Smoothed, db_to_gain, flush};
use crate::{Effect, ParamSpec, Scale};

const WAVES: &[&str] = &["Saw", "Square", "Triangle", "Sine"];
/// The second wave: off, or one of [`WAVES`] one place further on.
const SECOND_WAVES: &[&str] = &["Off", "Saw", "Square", "Triangle", "Sine"];

pub(crate) const SYNTH_PARAMS: &[ParamSpec] = &[
    ParamSpec { id: "wave", name: "Wave", min: 0.0, max: 3.0, default: 0.0, unit: "", scale: Scale::Choice(WAVES) },
    ParamSpec::log("attack_ms", "Attack", 1.0, 2000.0, 5.0, "ms"),
    ParamSpec::log("decay_ms", "Decay", 1.0, 5000.0, 300.0, "ms"),
    ParamSpec::linear("sustain", "Sustain", 0.0, 1.0, 0.6, ""),
    ParamSpec::log("release_ms", "Release", 1.0, 5000.0, 250.0, "ms"),
    ParamSpec::log("cutoff", "Brightness", 100.0, 20000.0, 5000.0, "Hz"),
    ParamSpec::linear("volume_db", "Volume", -40.0, 6.0, -8.0, "dB"),
    // Added in 0.9. At their defaults the synth sounds as it did before.
    ParamSpec::choice("wave2", "Second wave", SECOND_WAVES),
    ParamSpec::linear("detune", "Detune", 0.0, 50.0, 0.0, "cents"),
    ParamSpec::linear("sub", "Sub", 0.0, 1.0, 0.0, ""),
    ParamSpec::linear("resonance", "Resonance", 0.0, 1.0, 0.0, ""),
    ParamSpec::linear("tone_env", "Tone envelope", 0.0, 1.0, 0.0, ""),
    ParamSpec::linear("vibrato", "Vibrato", 0.0, 1.0, 0.0, ""),
    ParamSpec::linear("width", "Width", 0.0, 1.0, 0.0, ""),
    // How it is played, kept when a sound is chosen (`crate::PLAYING`).
    crate::BEND_RANGE,
    ParamSpec::toggle(crate::CONTROLLERS, "All controllers", 0.0),
];

/// A ready-made sound: the settings that differ from the defaults.
pub struct Sound {
    pub name: &'static str,
    pub settings: &'static [(&'static str, f32)],
}

/// The synth's ready-made sounds, in the order they are offered.
pub const SYNTH_SOUNDS: &[Sound] = &[
    Sound {
        name: "Keys",
        settings: &[
            ("wave", 2.0),
            ("attack_ms", 2.0),
            ("decay_ms", 1200.0),
            ("sustain", 0.25),
            ("release_ms", 300.0),
            ("cutoff", 3500.0),
            ("wave2", 4.0),
            ("detune", 6.0),
            ("tone_env", 0.3),
            ("width", 0.3),
        ],
    },
    Sound {
        name: "Pluck",
        settings: &[
            ("attack_ms", 1.0),
            ("decay_ms", 350.0),
            ("sustain", 0.0),
            ("release_ms", 200.0),
            ("cutoff", 1200.0),
            ("resonance", 0.2),
            ("tone_env", 0.7),
            ("width", 0.4),
        ],
    },
    Sound {
        name: "Lead",
        settings: &[
            ("wave", 1.0),
            ("sustain", 0.8),
            ("release_ms", 150.0),
            ("cutoff", 4000.0),
            ("wave2", 1.0),
            ("detune", 10.0),
            ("resonance", 0.3),
            ("vibrato", 0.3),
        ],
    },
    Sound {
        name: "Pad",
        settings: &[
            ("attack_ms", 600.0),
            ("decay_ms", 1500.0),
            ("sustain", 0.8),
            ("release_ms", 1500.0),
            ("cutoff", 2000.0),
            ("volume_db", -12.0),
            ("wave2", 1.0),
            ("detune", 14.0),
            ("width", 0.8),
        ],
    },
    Sound {
        name: "Bass",
        settings: &[
            ("attack_ms", 2.0),
            ("decay_ms", 400.0),
            ("sustain", 0.5),
            ("release_ms", 80.0),
            ("cutoff", 800.0),
            ("sub", 0.7),
            ("resonance", 0.25),
            ("tone_env", 0.4),
        ],
    },
    Sound {
        name: "Organ",
        settings: &[
            ("wave", 3.0),
            ("attack_ms", 3.0),
            ("decay_ms", 100.0),
            ("sustain", 1.0),
            ("release_ms", 60.0),
            ("cutoff", 8000.0),
            ("wave2", 3.0),
            ("detune", 3.0),
            ("sub", 0.6),
            ("vibrato", 0.15),
        ],
    },
    Sound {
        name: "Strings",
        settings: &[
            ("attack_ms", 250.0),
            ("decay_ms", 800.0),
            ("sustain", 0.85),
            ("release_ms", 700.0),
            ("cutoff", 3000.0),
            ("wave2", 1.0),
            ("detune", 9.0),
            ("vibrato", 0.2),
            ("width", 0.6),
        ],
    },
    Sound {
        name: "Bell",
        settings: &[
            ("wave", 3.0),
            ("attack_ms", 1.0),
            ("decay_ms", 2500.0),
            ("sustain", 0.0),
            ("release_ms", 1800.0),
            ("cutoff", 9000.0),
            ("wave2", 4.0),
            ("detune", 40.0),
            ("tone_env", 0.5),
            ("width", 0.5),
        ],
    },
];

/// How fast vibrato wobbles, in Hz, and how far at most, in semitones.
const VIBRATO_HZ: f32 = 5.5;
const VIBRATO_DEPTH: f32 = 0.4;
/// How many octaves above the cutoff a note starts at full tone envelope.
const TONE_OCTAVES: f32 = 5.0;
/// How sharp the resonant peak is, and how much of it full resonance adds.
const PEAK_Q: f32 = 4.0;
const PEAK_LEVEL: f32 = 0.4;
/// How far left or right a note goes at full width.
const MOST_PAN: f32 = 0.7;

/// Notes that can sound at once. A new note beyond this takes the oldest one's place.
const VOICES: usize = 16;
/// Note and controller events kept for one block. More are dropped.
const EVENTS: usize = 256;
/// How far the mod wheel's vibrato goes with the wheel all the way, in semitones.
const WHEEL_SEMITONES: f32 = 0.5;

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
    /// The second wave's and the sub's phases.
    phase2: f32,
    phase_sub: f32,
    /// The note's own low-pass, two poles.
    low: [f32; 2],
    /// The resonant peak's filter.
    peak: [f32; 2],
    /// The tone envelope: 1 when the note starts, falling to 0.
    bright: f32,
    /// Where it sits, from -1 (left) to 1 (right), before width.
    side: f32,
    /// Its key's aftertouch, 0 to 1.
    touch: f32,
}

impl Voice {
    const SILENT: Voice = Voice {
        pitch: 0,
        gain: 0.0,
        phase: 0.0,
        step: 0.0,
        level: 0.0,
        stage: Stage::Off,
        age: 0,
        pedalled: false,
        phase2: 0.0,
        phase_sub: 0.0,
        low: [0.0; 2],
        peak: [0.0; 2],
        bright: 0.0,
        side: 0.0,
        touch: 0.0,
    };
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
    cutoff_hz: f32,
    volume: Smoothed,
    /// Index into [`WAVES`], or none.
    wave2: Option<usize>,
    /// The second wave's pitch over the first's.
    detune_ratio: f32,
    sub: f32,
    resonance: f32,
    tone_env: f32,
    /// What the tone envelope keeps of itself each sample.
    bright_fall: f32,
    vibrato: f32,
    vibrato_phase: f32,
    width: f32,
    voices: [Voice; VOICES],
    events: [Event; EVENTS],
    pending: usize,
    started: u64,
    pedal: bool,
    /// What the pitch wheel multiplies every frequency by.
    bend: f32,
    /// Where the pitch wheel is, from -1 to 1, and how far it bends.
    wheel_at: f32,
    bend_range: f32,
    /// The mod wheel, 0 to 1.
    wheel: f32,
    expression: Smoothed,
    /// Volume, pan and aftertouch are followed.
    controllers: bool,
    /// The volume controller's gain.
    channel_volume: Smoothed,
    /// From -1 (left) to 1 (right).
    pan: Smoothed,
    /// Channel aftertouch, 0 to 1.
    touch: f32,
}

impl Synth {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        let mut expression = Smoothed::new(0.01, sample_rate);
        expression.set(1.0);
        let mut channel_volume = Smoothed::new(0.01, sample_rate);
        channel_volume.set(1.0);
        Box::new(Synth {
            sample_rate,
            wave: 0,
            attack: 0.0,
            decay: 0.0,
            sustain: 0.6,
            release: 0.0,
            release_seconds: 0.25,
            cutoff: Smoothed::new(0.01, sample_rate),
            cutoff_hz: 5000.0,
            volume: Smoothed::new(0.01, sample_rate),
            wave2: None,
            detune_ratio: 1.0,
            sub: 0.0,
            resonance: 0.0,
            tone_env: 0.0,
            bright_fall: 0.0,
            vibrato: 0.0,
            vibrato_phase: 0.0,
            width: 0.0,
            voices: [Voice::SILENT; VOICES],
            events: [Event { offset: 0, message: [0; 3] }; EVENTS],
            pending: 0,
            started: 0,
            pedal: false,
            bend: 1.0,
            wheel_at: 0.0,
            bend_range: 2.0,
            wheel: 0.0,
            expression,
            controllers: false,
            channel_volume,
            pan: Smoothed::new(0.01, sample_rate),
            touch: 0.0,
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
        // Notes take turns to the left and the right, for width.
        let side = if self.started % 2 == 0 { 1.0 } else { -1.0 };
        self.voices[slot] = Voice {
            pitch,
            gain: velocity * velocity,
            phase: 0.0,
            step: (hz / self.sample_rate).min(0.49),
            level: 0.0,
            stage: Stage::Attack,
            age: self.started,
            pedalled: false,
            phase2: 0.0,
            phase_sub: 0.0,
            low: [0.0; 2],
            peak: [0.0; 2],
            bright: 1.0,
            side,
            touch: 0.0,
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
                1 => self.wheel = f32::from(second.min(127)) / 127.0,
                11 => {
                    let level = f32::from(second.min(127)) / 127.0;
                    self.expression.set(level * level);
                }
                64 => self.pedal(second >= 64),
                7 if self.controllers => {
                    let level = f32::from(second.min(127)) / 127.0;
                    self.channel_volume.set(level * level);
                }
                10 if self.controllers => self.pan.set(pan_of(second)),
                _ => {}
            },
            0xE0 => {
                self.wheel_at = (f32::from(second & 0x7F) * 128.0 + f32::from(first & 0x7F) - 8192.0) / 8192.0;
                self.bend = 2_f32.powf(self.wheel_at * self.bend_range / 12.0);
            }
            0xD0 if self.controllers => self.touch = f32::from(first.min(127)) / 127.0,
            0xA0 if self.controllers => {
                for voice in self.voices.iter_mut().filter(|v| v.pitch == first && v.stage != Stage::Off) {
                    voice.touch = f32::from(second.min(127)) / 127.0;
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

/// Where the pan controller puts the sound, from -1 (left) to 1 (right).
pub(crate) fn pan_of(value: u8) -> f32 {
    ((f32::from(value.min(127)) - 64.0) / 63.0).clamp(-1.0, 1.0)
}

/// What a pan of -1 to 1 leaves of the left and the right: the middle keeps both.
pub(crate) fn balance(pan: f32) -> (f32, f32) {
    ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0))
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
        self.cutoff_hz = cutoff;
        self.cutoff.set(1.0 - (-std::f32::consts::TAU * cutoff / self.sample_rate).exp());
        self.volume.set(db_to_gain(v[6]));
        // Older projects have none of these: they take their defaults.
        let extra = |i: usize| v.get(i).copied().unwrap_or(0.0);
        self.wave2 = match extra(7).round() as usize {
            0 => None,
            n => Some((n - 1).min(WAVES.len() - 1)),
        };
        self.detune_ratio = 2_f32.powf(extra(8) / 1200.0);
        self.sub = extra(9);
        self.resonance = extra(10);
        self.tone_env = extra(11);
        // Brightness falls over about the decay time.
        self.bright_fall = (-1.0 / (v[2] * 0.001 * self.sample_rate).max(1.0)).exp();
        self.vibrato = extra(12);
        self.width = extra(13) * MOST_PAN;
        self.bend_range = v.get(14).copied().unwrap_or(2.0);
        self.bend = 2_f32.powf(self.wheel_at * self.bend_range / 12.0);
        self.controllers = extra(15) >= 0.5;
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
        self.wheel = 0.0;
        self.expression.set(1.0);
        self.channel_volume.set(1.0);
        self.pan.set(0.0);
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
        let tau = std::f32::consts::TAU;
        for i in 0..frames {
            while next < self.pending && self.events[next].offset <= i {
                self.apply(self.events[next]);
                next += 1;
            }
            // Vibrato, the sound's own and the mod wheel's, and the pitch wheel
            // bend every note alike.
            let mut bend = self.bend;
            // Aftertouch adds vibrato like the mod wheel; a key's own pressure
            // only to its note.
            let wheel = self.wheel.max(self.touch);
            let depth = self.vibrato * VIBRATO_DEPTH + wheel * WHEEL_SEMITONES;
            let touched = self.voices.iter().any(|v| v.touch > wheel && v.stage != Stage::Off);
            let mut wobble = 0.0;
            if depth > 0.0 || touched {
                self.vibrato_phase = (self.vibrato_phase + VIBRATO_HZ / self.sample_rate).fract();
                wobble = (self.vibrato_phase * tau).sin();
                bend *= 2_f32.powf(depth * wobble / 12.0);
            }
            let a = self.cutoff.tick();
            let (mut sum_left, mut sum_right) = (0.0, 0.0);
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
                let step = if voice.touch > wheel {
                    let own = self.vibrato * VIBRATO_DEPTH + voice.touch * WHEEL_SEMITONES;
                    (voice.step * self.bend * 2_f32.powf(own * wobble / 12.0)).min(0.49)
                } else {
                    (voice.step * bend).min(0.49)
                };
                let mut wave = oscillator(self.wave, voice.phase, step);
                if let Some(second) = self.wave2 {
                    let step2 = (step * self.detune_ratio).min(0.49);
                    wave = (wave + oscillator(second, voice.phase2, step2)) * 0.6;
                    voice.phase2 = (voice.phase2 + step2).fract();
                }
                if self.sub > 0.0 {
                    wave += self.sub * (voice.phase_sub * tau).sin();
                    voice.phase_sub = (voice.phase_sub + step * 0.5).fract();
                }
                let input = wave * voice.level * voice.gain;
                voice.phase += step;
                if voice.phase >= 1.0 {
                    voice.phase -= 1.0;
                }
                // Each note through its own low-pass: the same as one for all
                // of them, unless the tone envelope opens it per note.
                let (a, hz) = if self.tone_env > 0.0 {
                    let hz = (self.cutoff_hz * 2_f32.powf(self.tone_env * TONE_OCTAVES * voice.bright))
                        .min(self.sample_rate * 0.45);
                    voice.bright *= self.bright_fall;
                    (1.0 - (-tau * hz / self.sample_rate).exp(), hz)
                } else {
                    (a, self.cutoff_hz)
                };
                voice.low[0] = flush(voice.low[0] + a * (input - voice.low[0]));
                voice.low[1] = flush(voice.low[1] + a * (voice.low[0] - voice.low[1]));
                let mut out = voice.low[1];
                // Resonance: a peak at the cutoff beside the low-pass, from a
                // filter that stays stable at any cutoff.
                if self.resonance > 0.0 {
                    let g = (std::f32::consts::PI * hz / self.sample_rate).tan();
                    let k = 1.0 / PEAK_Q;
                    let a1 = 1.0 / (1.0 + g * (g + k));
                    let (a2, a3) = (g * a1, g * g * a1);
                    let v3 = input - voice.peak[1];
                    let v1 = a1 * voice.peak[0] + a2 * v3;
                    let v2 = voice.peak[1] + a2 * voice.peak[0] + a3 * v3;
                    voice.peak = [flush(2.0 * v1 - voice.peak[0]), flush(2.0 * v2 - voice.peak[1])];
                    out += self.resonance * PEAK_LEVEL * v1;
                }
                let pan = voice.side * self.width;
                sum_left += out * (1.0 - pan);
                sum_right += out * (1.0 + pan);
            }
            let gain = self.volume.tick() * self.expression.tick() * self.channel_volume.tick() * 0.3;
            let (to_left, to_right) = balance(self.pan.tick());
            left[i] += sum_left * gain * to_left;
            right[i] += sum_right * gain * to_right;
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
        let (left, right) = play_stereo(synth, frames);
        assert_eq!(left, right, "the synth is mono");
        left
    }

    fn play_stereo(synth: &mut dyn crate::Effect, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
        for (l, r) in left.chunks_mut(256).zip(right.chunks_mut(256)) {
            synth.process(l, r);
        }
        (left, right)
    }

    /// The settings of a ready-made sound, as pairs for `make`.
    fn sound(name: &str) -> Vec<(&'static str, f32)> {
        super::SYNTH_SOUNDS.iter().find(|s| s.name == name).unwrap().settings.to_vec()
    }

    #[test]
    fn every_sound_plays_cleanly_and_each_is_different() {
        let mut heard = Vec::new();
        for sound in super::SYNTH_SOUNDS {
            for (id, value) in sound.settings {
                let spec = super::SYNTH_PARAMS.iter().find(|p| p.id == *id).expect("a setting the synth has");
                assert_eq!(spec.clamp(*value), *value, "{} sets {id} out of range", sound.name);
            }
            let mut synth = make("synth", &sound.settings);
            for pitch in [36, 60, 64, 67, 96] {
                synth.note(0, pitch, 110);
            }
            let (left, right) = play_stereo(synth.as_mut(), SR as usize);
            let loudest = left.iter().chain(&right).fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!(loudest.is_finite() && loudest > 0.01 && loudest < 1.5, "{}: {loudest}", sound.name);
            heard.push(left);
        }
        for (i, a) in heard.iter().enumerate() {
            for b in &heard[i + 1..] {
                assert_ne!(a, b, "two sounds sound the same");
            }
        }
    }

    #[test]
    fn each_sound_is_known_by_its_settings_and_the_defaults_are_none() {
        let spec = crate::find("synth").unwrap();
        let named = |values: &[f32]| super::SYNTH_SOUNDS.iter().filter(|s| s.is(spec, values)).map(|s| s.name).collect::<Vec<_>>();
        for sound in super::SYNTH_SOUNDS {
            assert_eq!(named(&spec.resolve_params(&sound.params(spec))), [sound.name]);
        }
        assert!(named(&spec.resolve_params(&spec.default_params())).is_empty(), "the defaults are Custom");
    }

    #[test]
    fn every_setting_at_its_limits_stays_stable() {
        let ends = |pick: fn(&crate::ParamSpec) -> f32| -> Vec<(&'static str, f32)> {
            super::SYNTH_PARAMS.iter().filter(|p| p.id != "volume_db").map(|p| (p.id, pick(p))).collect()
        };
        for settings in [ends(|p| p.max), ends(|p| p.min)] {
            let mut synth = make("synth", &settings);
            for pitch in [0, 24, 60, 100, 127] {
                synth.note(0, pitch, 127);
            }
            let (left, right) = play_stereo(synth.as_mut(), SR as usize / 2);
            let loudest = left.iter().chain(&right).fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!(loudest.is_finite() && loudest < 4.0, "{loudest}");
        }
    }

    #[test]
    fn width_spreads_notes_and_the_sub_adds_an_octave_below() {
        let mut synth = make("synth", &[("width", 1.0)]);
        synth.note(0, 60, 100);
        synth.note(0, 64, 100);
        let (left, right) = play_stereo(synth.as_mut(), 4096);
        assert_ne!(left, right);

        let low = |sub: f32| {
            let mut synth = make("synth", &[("wave", 3.0), ("cutoff", 20_000.0), ("sub", sub), ("sustain", 1.0)]);
            synth.note(0, 69, 100);
            play(synth.as_mut(), SR as usize)
        };
        // How much of a tone at `hz` there is.
        let at = |s: &[f32], hz: f32| {
            let w = std::f32::consts::TAU * hz / SR as f32;
            let (c, d) = s.iter().enumerate().fold((0.0, 0.0), |(c, d), (i, x)| (c + x * (w * i as f32).cos(), d + x * (w * i as f32).sin()));
            (c * c + d * d).sqrt() / s.len() as f32
        };
        let (without, with) = (low(0.0), low(1.0));
        assert!(at(&without, 220.0) < 0.001);
        assert!(at(&with, 220.0) > at(&with, 440.0) * 0.5, "the sub is an octave below");
    }

    #[test]
    fn the_tone_envelope_starts_bright_and_falls() {
        let pluck = |tone: f32| {
            let mut settings = sound("Pluck");
            settings.push(("tone_env", tone));
            settings.push(("width", 0.0));
            let mut synth = make("synth", &settings);
            synth.note(0, 48, 120);
            play(synth.as_mut(), SR as usize)
        };
        // The share of high harmonics: the energy of the curve's bends.
        let edge = |s: &[f32]| {
            let bends: f32 = s.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).powi(2)).sum();
            bends / s.iter().map(|x| x * x).sum::<f32>().max(1e-12)
        };
        let (plain, toned) = (pluck(0.0), pluck(1.0));
        let (start, late) = (480..2880, 36_000..38_400);
        let (first, plain_first, after) = (edge(&toned[start.clone()]), edge(&plain[start]), edge(&toned[late]));
        assert!(first > plain_first * 3.0, "brighter at first: {first} against {plain_first}");
        assert!(after < first * 0.5, "and duller after: {after} against {first}");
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
    fn the_bend_range_is_a_setting() {
        let mut synth = make("synth", &[("wave", 3.0), ("cutoff", 20_000.0), ("bend_range", 12.0)]);
        synth.note(0, 69, 100);
        synth.midi(0, [0xE0, 127, 127]);
        let up = play(synth.as_mut(), SR as usize);
        assert!((pitch(&up) - 880.0).abs() < 6.0, "an octave up: {} Hz", pitch(&up));
        let spec = crate::find("synth").unwrap();
        assert_eq!(spec.resolve_params(&Default::default())[spec.params.iter().position(|p| p.id == "bend_range").unwrap()], 2.0, "older projects keep two semitones");
    }

    #[test]
    fn volume_pan_and_aftertouch_are_followed_only_when_switched_on() {
        let level = |controllers: f32, message: [u8; 3]| {
            let mut synth = make("synth", &[("wave", 3.0), ("cutoff", 20_000.0), ("controllers", controllers)]);
            synth.midi(0, message);
            synth.note(0, 69, 100);
            play_stereo(synth.as_mut(), SR as usize / 4);
            let (left, right) = play_stereo(synth.as_mut(), SR as usize / 2);
            (rms(&left), rms(&right), left)
        };
        let (plain, _, plain_wave) = level(1.0, [0xB0, 7, 127]);
        assert!(level(1.0, [0xB0, 7, 0]).0 < plain * 0.01, "volume all the way down");
        assert!(level(0.0, [0xB0, 7, 0]).0 > plain * 0.9, "not for a song from before");
        let (left, right, _) = level(1.0, [0xB0, 10, 0]);
        assert!(left > right * 3.0, "panned left: {left} {right}");
        let (left, right, _) = level(0.0, [0xB0, 10, 0]);
        assert!((left - right).abs() < 1e-6);
        let (_, _, touched) = level(1.0, [0xD0, 127, 0]);
        assert!(touched.iter().zip(&plain_wave).any(|(a, b)| (a - b).abs() > 0.01), "aftertouch adds vibrato");
        assert_eq!(level(0.0, [0xD0, 127, 0]).2, level(0.0, [0xD0, 0, 0]).2);
    }

    #[test]
    fn key_aftertouch_moves_only_its_own_note() {
        let play_two = |message: [u8; 3]| {
            let mut synth = make("synth", &[("wave", 3.0), ("cutoff", 20_000.0), ("controllers", 1.0)]);
            synth.note(0, 69, 100);
            synth.midi(1, message);
            play(synth.as_mut(), SR as usize / 2)
        };
        assert_ne!(play_two([0xA0, 69, 127]), play_two([0xA0, 69, 0]));
        assert_eq!(play_two([0xA0, 70, 127]), play_two([0xA0, 70, 0]), "another key's pressure");
    }

    #[test]
    fn a_new_synth_follows_every_controller_and_a_sound_keeps_how_it_is_played() {
        let spec = crate::find("synth").unwrap();
        let mut params = spec.new_params();
        assert_eq!(params["controllers"], 1.0);
        params.insert("bend_range".into(), 7.0);
        let keys = &super::SYNTH_SOUNDS[0];
        keys.apply_to(spec, &mut params);
        assert_eq!((params["controllers"], params["bend_range"]), (1.0, 7.0));
        assert!(keys.is(spec, &spec.resolve_params(&params)), "still the same sound");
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
