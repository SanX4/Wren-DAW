//! Built-in audio effects.
//!
//! **Adding an effect:** implement [`Effect`] and add one [`EffectSpec`] to
//! [`EFFECTS`]. The project file, the engine and the UI (menus and sliders) all
//! work from that table, so nothing else needs to change. Hosting third-party
//! plugins later means providing the same trait from a plugin wrapper.

mod biquad;
mod dynamics;
mod space;
mod sampler;
mod synth;
pub use sampler::MAX_SAMPLE_SECONDS;
pub use synth::Sound;
mod tone;
pub mod util;

use std::collections::BTreeMap;
use std::sync::Arc;

/// Where the song is, for effects that follow it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    pub playing: bool,
    pub recording: bool,
    /// Quarter notes per minute.
    pub tempo_bpm: f64,
    /// Time signature.
    pub numerator: u32,
    pub denominator: u32,
    /// The position of the block's first sample.
    pub sample: i64,
    /// The same position in quarter notes.
    pub quarters: f64,
    /// Where the current bar began, in quarter notes.
    pub bar_start_quarters: f64,
    /// Which bar it is, counted from 0.
    pub bar: i64,
}

/// A stereo, in-place audio processor.
///
/// `set_params`, `set_transport` and `process` run on the audio thread. They
/// must not allocate, lock or do I/O; anything an effect needs is allocated
/// when it is created.
pub trait Effect: Send {
    /// `values` follows the order of [`EffectSpec::params`] and is in range.
    /// The first call takes effect immediately; later changes may be smoothed.
    fn set_params(&mut self, values: &[f32], tempo_bpm: f64);

    /// Called before each `process`.
    fn set_transport(&mut self, _transport: &Transport) {}

    /// `left` and `right` have the same length.
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);

    /// `process` with a key (sidechain) signal that drives the effect, the
    /// same length as the audio. Effects that take no key ignore it.
    fn process_keyed(&mut self, left: &mut [f32], right: &mut [f32], _key_left: &[f32], _key_right: &[f32]) {
        self.process(left, right);
    }

    /// Called on the audio thread instead of `process` while the effect is
    /// bypassed, with the same rules. For an effect that has settings changes
    /// waiting to be taken in.
    fn idle_bypassed(&mut self) {}

    /// A plugin's setting, by its place in the plugin's list, as the height
    /// of its automation lane (0.0 at the bottom of its travel, 1.0 at the
    /// top), from `offset` samples into the next block. Several come in the
    /// order of their offsets. Built-in effects take theirs through
    /// [`Effect::set_params`].
    fn automate(&mut self, _offset: usize, _setting: usize, _height: f32) {}

    /// Forgets what has been heard and starts again as a new instance would,
    /// keeping the settings. Called on the audio thread.
    fn restart(&mut self) {}

    /// A note starts (velocity 1 to 127) or ends (velocity 0) `offset` frames
    /// into the next `process` block. Instruments play notes; effects ignore
    /// them.
    fn note(&mut self, _offset: usize, _pitch: u8, _velocity: u8) {}

    /// The sustain pedal, pitch bend or another controller, as a MIDI message
    /// on channel 1, `offset` frames into the next `process` block.
    fn midi(&mut self, _offset: usize, _message: [u8; 3]) {}

    /// Ends every note that is sounding, as after a jump in the song.
    fn notes_off(&mut self) {}

    /// How long output stays audible after the input stops, in seconds.
    fn tail_seconds(&self) -> f64 {
        0.0
    }

    /// Gives a sampler the sound it plays. Called before it first runs, never
    /// on the audio thread. Other effects ignore it.
    fn set_sample(&mut self, _sample: Option<Arc<dyn SampleSource>>) {}

    /// For a sampler with several files: each file with the keys and
    /// velocities it plays. Given before it first runs, in place of
    /// [`Effect::set_sample`].
    fn set_zones(&mut self, _zones: Vec<Zone>) {}
}

/// One of a sampler's files, with the keys and velocities that play it.
#[derive(Clone)]
pub struct Zone {
    pub sound: Arc<dyn SampleSource>,
    /// The key that plays it as recorded; none takes the sampler's Root note.
    pub root: Option<u8>,
    /// The lowest and highest key, and velocity, that play it.
    pub keys: (u8, u8),
    pub velocities: (u8, u8),
    /// Where it loops while it sounds, from and to, in frames.
    pub looped: Option<(f64, f64)>,
}

/// Audio a sampler plays: in memory, at the engine's sample rate.
pub trait SampleSource: Send + Sync {
    fn left(&self) -> &[f32];
    /// The same as the left for a mono sound.
    fn right(&self) -> &[f32];
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    Linear,
    /// For frequencies and times. `min` must be above zero.
    Logarithmic,
    /// 0.0 is off and 1.0 is on.
    Toggle,
    /// The value is an index into the list.
    Choice(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug)]
pub struct ParamSpec {
    /// Stable key used in project files. Never rename one.
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
    pub scale: Scale,
}

impl ParamSpec {
    pub(crate) const fn linear(id: &'static str, name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> Self {
        Self { id, name, min, max, default, unit, scale: Scale::Linear }
    }

    pub(crate) const fn log(id: &'static str, name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> Self {
        Self { id, name, min, max, default, unit, scale: Scale::Logarithmic }
    }

    pub(crate) const fn toggle(id: &'static str, name: &'static str, default: f32) -> Self {
        Self { id, name, min: 0.0, max: 1.0, default, unit: "", scale: Scale::Toggle }
    }

    pub(crate) const fn choice(id: &'static str, name: &'static str, options: &'static [&'static str]) -> Self {
        Self {
            id,
            name,
            min: 0.0,
            max: (options.len() - 1) as f32,
            default: 0.0,
            unit: "",
            scale: Scale::Choice(options),
        }
    }

    pub fn clamp(&self, value: f32) -> f32 {
        if value.is_finite() { value.clamp(self.min, self.max) } else { self.default }
    }

    /// Whether the value moves smoothly, so that it can be automated. Toggles
    /// and choices cannot.
    pub fn continuous(&self) -> bool {
        matches!(self.scale, Scale::Linear | Scale::Logarithmic)
    }

    /// Where `value` sits along its slider, from 0.0 at `min` to 1.0 at `max`.
    pub fn normalize(&self, value: f32) -> f32 {
        let value = self.clamp(value);
        let position = match self.scale {
            Scale::Logarithmic => (value / self.min).ln() / (self.max / self.min).ln(),
            _ => (value - self.min) / (self.max - self.min),
        };
        position.clamp(0.0, 1.0)
    }

    /// The value at a position along its slider, the inverse of [`Self::normalize`].
    pub fn denormalize(&self, position: f32) -> f32 {
        let position = if position.is_finite() { position.clamp(0.0, 1.0) } else { 0.0 };
        let value = match self.scale {
            Scale::Logarithmic => self.min * (self.max / self.min).powf(position),
            _ => self.min + (self.max - self.min) * position,
        };
        value.clamp(self.min, self.max)
    }
}

pub struct EffectSpec {
    /// Stable key used in project files. Never rename one.
    pub kind: &'static str,
    pub name: &'static str,
    pub params: &'static [ParamSpec],
    /// Whether a key (sidechain) signal can drive it.
    pub keyed: bool,
    /// Whether it makes sound from notes. Its sound is added to what comes in.
    pub instrument: bool,
    create: fn(f32) -> Box<dyn Effect>,
}

impl EffectSpec {
    /// Allocates a processor. Never call this on the audio thread.
    pub fn instantiate(&self, sample_rate: u32) -> Box<dyn Effect> {
        (self.create)(sample_rate.max(1) as f32)
    }

    pub fn default_params(&self) -> BTreeMap<String, f32> {
        self.params.iter().map(|p| (p.id.to_string(), p.default)).collect()
    }

    /// The settings a newly added effect starts with: the defaults, except
    /// where something new is on for new effects but off for older projects,
    /// which lack the setting and take its default.
    pub fn new_params(&self) -> BTreeMap<String, f32> {
        let mut params = self.default_params();
        if self.instrument {
            params.insert(CONTROLLERS.to_string(), 1.0);
        }
        params
    }

    /// Turns stored name/value pairs into the ordered array an effect expects.
    /// Missing values take their default and out-of-range values are clamped.
    pub fn resolve_params(&self, stored: &BTreeMap<String, f32>) -> Vec<f32> {
        self.params
            .iter()
            .map(|p| stored.get(p.id).map_or(p.default, |v| p.clamp(*v)))
            .collect()
    }
}

pub static EFFECTS: &[EffectSpec] = &[
    EffectSpec { instrument: false, kind: "gain", name: "Gain", params: tone::GAIN_PARAMS, keyed: false, create: tone::Gain::boxed },
    EffectSpec { instrument: false, kind: "eq", name: "Parametric EQ", params: tone::EQ_PARAMS, keyed: false, create: tone::Equalizer::boxed },
    EffectSpec { instrument: false, kind: "filter", name: "High/Low-pass Filter", params: tone::FILTER_PARAMS, keyed: false, create: tone::Filter::boxed },
    EffectSpec { instrument: false, kind: "compressor", name: "Compressor", params: dynamics::COMPRESSOR_PARAMS, keyed: true, create: dynamics::Compressor::boxed },
    EffectSpec { instrument: false, kind: "limiter", name: "Limiter", params: dynamics::LIMITER_PARAMS, keyed: true, create: dynamics::Limiter::boxed },
    EffectSpec { instrument: false, kind: "gate", name: "Gate", params: dynamics::GATE_PARAMS, keyed: true, create: dynamics::Gate::boxed },
    EffectSpec { instrument: false, kind: "delay", name: "Delay", params: space::DELAY_PARAMS, keyed: false, create: space::Delay::boxed },
    EffectSpec { instrument: false, kind: "double", name: "Stereo double", params: space::DOUBLE_PARAMS, keyed: false, create: space::Double::boxed },
    EffectSpec { instrument: false, kind: "reverb", name: "Reverb", params: space::REVERB_PARAMS, keyed: false, create: space::Reverb::boxed },
    EffectSpec { instrument: true, kind: "synth", name: "Synth", params: synth::SYNTH_PARAMS, keyed: false, create: synth::Synth::boxed },
    EffectSpec { instrument: true, kind: "sampler", name: "Sampler", params: sampler::SAMPLER_PARAMS, keyed: false, create: sampler::Sampler::boxed },
];

/// An instrument's switch to follow volume, pan and aftertouch (and for the
/// sampler, the mod wheel and expression too). Off in projects from before it.
pub const CONTROLLERS: &str = "controllers";

/// How far an instrument's pitch wheel bends, in whole semitones.
pub(crate) const BEND_RANGES: &[&str] = &[
    "None", "1 semitone", "2 semitones", "3 semitones", "4 semitones", "5 semitones", "6 semitones", "7 semitones",
    "8 semitones", "9 semitones", "10 semitones", "11 semitones", "12 semitones", "13 semitones", "14 semitones",
    "15 semitones", "16 semitones", "17 semitones", "18 semitones", "19 semitones", "20 semitones", "21 semitones",
    "22 semitones", "23 semitones", "24 semitones",
];

/// The bend range setting, two semitones unless set otherwise.
pub(crate) const BEND_RANGE: ParamSpec =
    ParamSpec { id: "bend_range", name: "Bend range", min: 0.0, max: 24.0, default: 2.0, unit: "", scale: Scale::Choice(BEND_RANGES) };

/// Settings about how an instrument is played rather than how it sounds:
/// choosing a sound keeps them, and they do not tell sounds apart.
pub const PLAYING: &[&str] = &["bend_range", CONTROLLERS];

impl Sound {
    /// Sets `params` to this sound, keeping how the instrument is played.
    pub fn apply_to(&self, spec: &EffectSpec, params: &mut BTreeMap<String, f32>) {
        let kept: Vec<(String, f32)> = PLAYING.iter().filter_map(|id| Some((id.to_string(), *params.get(*id)?))).collect();
        *params = self.params(spec);
        params.extend(kept);
    }

    /// All of `spec`'s settings for this sound.
    pub fn params(&self, spec: &EffectSpec) -> BTreeMap<String, f32> {
        let mut params = spec.default_params();
        for (id, value) in self.settings {
            params.insert((*id).to_string(), *value);
        }
        params
    }

    /// Whether settings `values`, in `spec`'s order, are this sound's.
    pub fn is(&self, spec: &EffectSpec, values: &[f32]) -> bool {
        same_sound(spec, &spec.resolve_params(&self.params(spec)), values)
    }
}

/// Whether two sets of settings, in `spec`'s order, are the same sound.
pub fn same_sound(spec: &EffectSpec, a: &[f32], b: &[f32]) -> bool {
    spec.params
        .iter()
        .zip(a.iter().zip(b))
        .filter(|(p, _)| !PLAYING.contains(&p.id))
        .all(|(_, (a, b))| (a - b).abs() <= 1e-3 * a.abs().max(1.0))
}

/// The ready-made sounds an instrument offers, if any.
pub fn sounds(kind: &str) -> &'static [Sound] {
    match kind {
        "synth" => synth::SYNTH_SOUNDS,
        _ => &[],
    }
}

pub fn find(kind: &str) -> Option<&'static EffectSpec> {
    EFFECTS.iter().find(|e| e.kind == kind)
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub const SR: u32 = 48_000;

    pub fn make(kind: &str, overrides: &[(&str, f32)]) -> Box<dyn Effect> {
        let spec = find(kind).unwrap();
        let mut stored = spec.default_params();
        for (id, value) in overrides {
            assert!(stored.insert(id.to_string(), *value).is_some(), "unknown param {id}");
        }
        let mut effect = spec.instantiate(SR);
        effect.set_params(&spec.resolve_params(&stored), 120.0);
        effect
    }

    pub fn noise(len: usize, amplitude: f32, mut seed: u32) -> Vec<f32> {
        (0..len)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * amplitude
            })
            .collect()
    }

    pub fn sine(len: usize, hz: f32, amplitude: f32) -> Vec<f32> {
        (0..len)
            .map(|i| (i as f32 * hz * std::f32::consts::TAU / SR as f32).sin() * amplitude)
            .collect()
    }

    pub fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    /// Runs in device-sized blocks and returns both channels.
    pub fn run(effect: &mut dyn Effect, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            effect.process(a, b);
        }
        (l, r)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn registry_keys_are_unique_and_defaults_in_range() {
        for (i, e) in EFFECTS.iter().enumerate() {
            assert!(EFFECTS[i + 1..].iter().all(|o| o.kind != e.kind));
            for (j, p) in e.params.iter().enumerate() {
                assert!(p.min < p.max, "{} {}", e.kind, p.id);
                assert!((p.min..=p.max).contains(&p.default), "{} {}", e.kind, p.id);
                assert!(e.params[j + 1..].iter().all(|o| o.id != p.id));
                if p.scale == Scale::Logarithmic {
                    assert!(p.min > 0.0);
                }
            }
        }
    }

    #[test]
    fn slider_positions_round_trip() {
        for spec in EFFECTS {
            for p in spec.params.iter().filter(|p| p.continuous()) {
                assert_eq!(p.normalize(p.min), 0.0);
                assert!((p.normalize(p.max) - 1.0).abs() < 1e-6);
                let back = p.denormalize(p.normalize(p.default));
                assert!((back - p.default).abs() <= (p.max - p.min) * 1e-5, "{} {}", spec.kind, p.id);
            }
        }
        let hz = ParamSpec::log("f", "F", 20.0, 20_000.0, 1_000.0, "Hz");
        assert!((hz.denormalize(0.5) - 632.46).abs() < 0.1, "halfway is the middle of the log scale");
    }

    #[test]
    fn stored_params_are_clamped_and_defaulted() {
        let spec = find("gain").unwrap();
        let stored = [("gain_db".to_string(), 1000.0), ("nonsense".to_string(), 1.0)].into();
        let values = spec.resolve_params(&stored);
        assert_eq!(values.len(), spec.params.len());
        assert_eq!(values[0], spec.params[0].max);
        let nan = [("gain_db".to_string(), f32::NAN)].into();
        assert_eq!(spec.resolve_params(&nan)[0], spec.params[0].default);
    }

    #[test]
    fn every_effect_stays_finite_at_its_extremes() {
        let input = noise(SR as usize / 2, 1.0, 7);
        for spec in EFFECTS {
            for pick_max in [false, true] {
                let values: Vec<f32> = spec.params.iter().map(|p| if pick_max { p.max } else { p.min }).collect();
                let mut effect = spec.instantiate(SR);
                effect.set_params(&values, 120.0);
                let (l, r) = run(effect.as_mut(), &input);
                assert!(l.iter().chain(&r).all(|s| s.is_finite()), "{} max={pick_max}", spec.kind);
                assert!(peak(&l).max(peak(&r)) < 100.0, "{} max={pick_max} ran away", spec.kind);
                assert!(effect.tail_seconds().is_finite() && effect.tail_seconds() >= 0.0);
            }
        }
    }

    #[test]
    fn every_effect_is_silent_for_silence() {
        for spec in EFFECTS {
            let mut effect = spec.instantiate(SR);
            effect.set_params(&spec.resolve_params(&spec.default_params()), 120.0);
            let (l, r) = run(effect.as_mut(), &vec![0.0; 4096]);
            assert!(l.iter().chain(&r).all(|s| *s == 0.0), "{}", spec.kind);
        }
    }

    #[test]
    fn effects_work_at_unusual_sample_rates() {
        for sample_rate in [8_000, 22_050, 192_000] {
            for spec in EFFECTS {
                let mut effect = spec.instantiate(sample_rate);
                let values: Vec<f32> = spec.params.iter().map(|p| p.max).collect();
                effect.set_params(&values, 20.0);
                let (l, _) = run(effect.as_mut(), &noise(4096, 0.5, 3));
                assert!(l.iter().all(|s| s.is_finite()), "{} at {sample_rate}", spec.kind);
            }
        }
    }
}
