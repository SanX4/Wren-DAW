//! Level and tone effects.

use crate::biquad::{Coefficients, State};
use crate::util::{Smoothed, db_to_gain};
use crate::{Effect, ParamSpec};

pub(crate) const GAIN_PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("gain_db", "Gain", -60.0, 24.0, 0.0, "dB"),
    ParamSpec::toggle("invert", "Invert phase", 0.0),
];

pub(crate) struct Gain {
    gain: Smoothed,
}

impl Gain {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        Box::new(Gain { gain: Smoothed::new(0.01, sample_rate) })
    }
}

impl Effect for Gain {
    fn set_params(&mut self, v: &[f32], _tempo: f64) {
        let sign = if v[1] >= 0.5 { -1.0 } else { 1.0 };
        self.gain.set(db_to_gain(v[0]) * sign);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            let g = self.gain.tick();
            *l *= g;
            *r *= g;
        }
    }
}

pub(crate) const EQ_PARAMS: &[ParamSpec] = &[
    ParamSpec::log("low_freq", "Low shelf freq", 20.0, 1000.0, 100.0, "Hz"),
    ParamSpec::linear("low_gain", "Low shelf gain", -18.0, 18.0, 0.0, "dB"),
    ParamSpec::log("mid1_freq", "Band 1 freq", 40.0, 8000.0, 400.0, "Hz"),
    ParamSpec::linear("mid1_gain", "Band 1 gain", -18.0, 18.0, 0.0, "dB"),
    ParamSpec::log("mid1_q", "Band 1 Q", 0.1, 10.0, 1.0, ""),
    ParamSpec::log("mid2_freq", "Band 2 freq", 200.0, 16000.0, 2500.0, "Hz"),
    ParamSpec::linear("mid2_gain", "Band 2 gain", -18.0, 18.0, 0.0, "dB"),
    ParamSpec::log("mid2_q", "Band 2 Q", 0.1, 10.0, 1.0, ""),
    ParamSpec::log("high_freq", "High shelf freq", 1000.0, 20000.0, 8000.0, "Hz"),
    ParamSpec::linear("high_gain", "High shelf gain", -18.0, 18.0, 0.0, "dB"),
];

pub(crate) struct Equalizer {
    sample_rate: f32,
    coefficients: [Coefficients; 4],
    states: [[State; 2]; 4],
}

impl Equalizer {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        Box::new(Equalizer { sample_rate, coefficients: Default::default(), states: Default::default() })
    }
}

impl Effect for Equalizer {
    fn set_params(&mut self, v: &[f32], _tempo: f64) {
        let sr = self.sample_rate;
        self.coefficients = [
            Coefficients::low_shelf(sr, v[0], v[1]),
            Coefficients::peaking(sr, v[2], v[3], v[4]),
            Coefficients::peaking(sr, v[5], v[6], v[7]),
            Coefficients::high_shelf(sr, v[8], v[9]),
        ];
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (c, state) in self.coefficients.iter().zip(&mut self.states) {
            for s in left.iter_mut() {
                *s = state[0].process(c, *s);
            }
            for s in right.iter_mut() {
                *s = state[1].process(c, *s);
            }
        }
    }

    fn tail_seconds(&self) -> f64 {
        0.05
    }
}

pub(crate) const FILTER_PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("mode", "Mode", &["High-pass", "Low-pass"]),
    ParamSpec::log("cutoff", "Cutoff", 20.0, 20000.0, 80.0, "Hz"),
    ParamSpec::log("q", "Resonance", 0.3, 10.0, 0.707, ""),
];

pub(crate) struct Filter {
    sample_rate: f32,
    coefficients: Coefficients,
    states: [State; 2],
}

impl Filter {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        Box::new(Filter { sample_rate, coefficients: Default::default(), states: Default::default() })
    }
}

impl Effect for Filter {
    fn set_params(&mut self, v: &[f32], _tempo: f64) {
        self.coefficients = if v[0] < 0.5 {
            Coefficients::high_pass(self.sample_rate, v[1], v[2])
        } else {
            Coefficients::low_pass(self.sample_rate, v[1], v[2])
        };
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let [a, b] = &mut self.states;
        for s in left.iter_mut() {
            *s = a.process(&self.coefficients, *s);
        }
        for s in right.iter_mut() {
            *s = b.process(&self.coefficients, *s);
        }
    }

    fn tail_seconds(&self) -> f64 {
        0.05
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::*;
    use crate::util::gain_to_db;

    /// Steady-state gain of an effect at one frequency, in dB.
    fn response(kind: &str, params: &[(&str, f32)], hz: f32) -> f32 {
        let mut effect = make(kind, params);
        let input = sine(SR as usize, hz, 0.1);
        let (out, _) = run(effect.as_mut(), &input);
        // RMS, because the largest sample of a high sine depends on its phase.
        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        gain_to_db(rms(&out[out.len() / 2..]) / rms(&input[input.len() / 2..]))
    }

    #[test]
    fn gain_applies_decibels_and_inverts() {
        let input = sine(1000, 440.0, 0.25);
        let (l, r) = run(make("gain", &[("gain_db", 6.0206)]).as_mut(), &input);
        for (i, o) in input.iter().zip(&l) {
            assert!((o - i * 2.0).abs() < 1.0e-5);
        }
        assert_eq!(l, r);
        let (l, _) = run(make("gain", &[("invert", 1.0)]).as_mut(), &input);
        for (i, o) in input.iter().zip(&l) {
            assert!((o + i).abs() < 1.0e-6);
        }
    }

    #[test]
    fn flat_eq_is_transparent() {
        let input = noise(8192, 0.5, 11);
        let (out, _) = run(make("eq", &[]).as_mut(), &input);
        for (i, o) in input.iter().zip(&out) {
            assert!((i - o).abs() < 1.0e-5);
        }
    }

    #[test]
    fn eq_bands_boost_and_cut_where_they_say() {
        let peak_band = [("mid1_freq", 1000.0), ("mid1_gain", 12.0)];
        assert!((response("eq", &peak_band, 1000.0) - 12.0).abs() < 0.2);
        assert!(response("eq", &peak_band, 60.0).abs() < 0.5);

        let low = [("low_freq", 200.0), ("low_gain", -9.0)];
        assert!((response("eq", &low, 30.0) + 9.0).abs() < 0.3);
        assert!(response("eq", &low, 5000.0).abs() < 0.2);

        let high = [("high_freq", 4000.0), ("high_gain", 9.0)];
        assert!((response("eq", &high, 16000.0) - 9.0).abs() < 0.3);
        assert!(response("eq", &high, 100.0).abs() < 0.2);
    }

    #[test]
    fn filter_passes_one_side_and_rejects_the_other() {
        let high_pass = [("cutoff", 1000.0)];
        assert!(response("filter", &high_pass, 100.0) < -35.0);
        assert!(response("filter", &high_pass, 10_000.0).abs() < 0.5);
        let low_pass = [("mode", 1.0), ("cutoff", 1000.0)];
        assert!(response("filter", &low_pass, 10_000.0) < -35.0);
        assert!(response("filter", &low_pass, 100.0).abs() < 0.5);
    }
}
