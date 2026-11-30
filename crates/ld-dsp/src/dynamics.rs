//! Compressor and limiter. Both react to the louder channel so the stereo image
//! does not shift, and neither adds latency.

use crate::util::{db_to_gain, flush, gain_to_db, smoothing_coefficient};
use crate::{Effect, ParamSpec};

pub(crate) const COMPRESSOR_PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("threshold", "Threshold", -60.0, 0.0, -18.0, "dB"),
    ParamSpec::log("ratio", "Ratio", 1.0, 20.0, 4.0, ":1"),
    ParamSpec::log("attack", "Attack", 0.1, 200.0, 10.0, "ms"),
    ParamSpec::log("release", "Release", 5.0, 2000.0, 120.0, "ms"),
    ParamSpec::linear("knee", "Knee", 0.0, 24.0, 6.0, "dB"),
    ParamSpec::linear("makeup", "Make-up gain", 0.0, 24.0, 0.0, "dB"),
];

pub(crate) struct Compressor {
    sample_rate: f32,
    threshold: f32,
    slope: f32,
    attack: f32,
    release: f32,
    knee: f32,
    makeup: f32,
    /// Current gain change in dB; zero or negative.
    reduction: f32,
}

impl Compressor {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        Box::new(Compressor {
            sample_rate,
            threshold: 0.0,
            slope: 0.0,
            attack: 0.0,
            release: 0.0,
            knee: 0.0,
            makeup: 0.0,
            reduction: 0.0,
        })
    }

    /// The static curve: how much to turn down a signal at `level` dB.
    fn curve(&self, level: f32) -> f32 {
        let over = level - self.threshold;
        if self.knee > 0.0 && 2.0 * over.abs() <= self.knee {
            let x = over + self.knee / 2.0;
            self.slope * x * x / (2.0 * self.knee)
        } else if over > 0.0 {
            self.slope * over
        } else {
            0.0
        }
    }
}

impl Effect for Compressor {
    fn set_params(&mut self, v: &[f32], _tempo: f64) {
        self.threshold = v[0];
        self.slope = 1.0 / v[1] - 1.0;
        self.attack = smoothing_coefficient(v[2] / 1000.0, self.sample_rate);
        self.release = smoothing_coefficient(v[3] / 1000.0, self.sample_rate);
        self.knee = v[4];
        self.makeup = v[5];
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            let wanted = self.curve(gain_to_db(l.abs().max(r.abs())));
            let coefficient = if wanted < self.reduction { self.attack } else { self.release };
            self.reduction = flush(wanted + coefficient * (self.reduction - wanted));
            let gain = db_to_gain(self.reduction + self.makeup);
            *l *= gain;
            *r *= gain;
        }
    }
}

pub(crate) const LIMITER_PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("input", "Input gain", 0.0, 24.0, 0.0, "dB"),
    ParamSpec::linear("ceiling", "Ceiling", -24.0, 0.0, -0.3, "dB"),
    ParamSpec::log("release", "Release", 1.0, 1000.0, 80.0, "ms"),
];

/// A peak limiter whose attack is instantaneous, so no sample can exceed the
/// ceiling and no look-ahead latency is needed.
pub(crate) struct Limiter {
    sample_rate: f32,
    input: f32,
    ceiling: f32,
    release: f32,
    gain: f32,
}

impl Limiter {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        Box::new(Limiter { sample_rate, input: 1.0, ceiling: 1.0, release: 0.0, gain: 1.0 })
    }
}

impl Effect for Limiter {
    fn set_params(&mut self, v: &[f32], _tempo: f64) {
        self.input = db_to_gain(v[0]);
        self.ceiling = db_to_gain(v[1]);
        self.release = smoothing_coefficient(v[2] / 1000.0, self.sample_rate);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            let (a, b) = (*l * self.input, *r * self.input);
            let peak = a.abs().max(b.abs());
            let needed = if peak > self.ceiling { self.ceiling / peak } else { 1.0 };
            self.gain = if needed < self.gain {
                needed
            } else {
                needed + self.release * (self.gain - needed)
            };
            // The clamp only absorbs rounding in the last bit.
            *l = (a * self.gain).clamp(-self.ceiling, self.ceiling);
            *r = (b * self.gain).clamp(-self.ceiling, self.ceiling);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::*;
    use crate::util::{db_to_gain, gain_to_db};

    #[test]
    fn compressor_follows_its_ratio() {
        // A -6 dB peak is 14 dB over a -20 dB threshold; at 4:1 that leaves 3.5 dB over.
        let params = [("threshold", -20.0), ("ratio", 4.0), ("attack", 0.1), ("release", 1000.0), ("knee", 0.0)];
        let input = sine(SR as usize, 1000.0, db_to_gain(-6.0));
        let (out, _) = run(make("compressor", &params).as_mut(), &input);
        let level = gain_to_db(peak(&out[out.len() / 2..]));
        assert!((level + 16.5).abs() < 0.5, "got {level} dB");
    }

    #[test]
    fn compressor_leaves_quiet_audio_alone() {
        let params = [("threshold", -20.0), ("knee", 0.0)];
        let input = sine(4800, 1000.0, db_to_gain(-30.0));
        let (out, _) = run(make("compressor", &params).as_mut(), &input);
        for (i, o) in input.iter().zip(&out) {
            assert!((i - o).abs() < 1.0e-6);
        }
    }

    #[test]
    fn limiter_never_exceeds_the_ceiling() {
        let mut limiter = make("limiter", &[("input", 24.0), ("ceiling", -3.0), ("release", 1.0)]);
        let input = noise(SR as usize, 1.0, 5);
        let (l, r) = run(limiter.as_mut(), &input);
        assert!(peak(&l).max(peak(&r)) <= db_to_gain(-3.0));
        assert!(peak(&l) > db_to_gain(-3.5), "it should still use the headroom");
    }

    #[test]
    fn limiter_is_transparent_below_the_ceiling() {
        let input = sine(4800, 500.0, 0.5);
        let (out, _) = run(make("limiter", &[("ceiling", 0.0)]).as_mut(), &input);
        assert_eq!(input, out);
    }
}
