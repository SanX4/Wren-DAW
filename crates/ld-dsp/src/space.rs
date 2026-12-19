//! Delay, stereo double and reverb. All buffers are allocated up front.

use crate::util::{Smoothed, db_to_gain, flush};
use crate::{Effect, ParamSpec};

const MAX_DELAY_SECONDS: f32 = 4.0;
const MAX_TAIL_SECONDS: f64 = 20.0;

const SYNC_OPTIONS: &[&str] = &["Free", "1/2", "1/4", "1/8 dotted", "1/8", "1/16"];
/// Length of each sync option in quarter notes; the first is unused.
const SYNC_QUARTERS: [f32; 6] = [0.0, 2.0, 1.0, 0.75, 0.5, 0.25];

pub(crate) const DELAY_PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("sync", "Tempo sync", SYNC_OPTIONS),
    ParamSpec::log("time", "Time (when free)", 1.0, 2000.0, 350.0, "ms"),
    ParamSpec::linear("feedback", "Feedback", 0.0, 95.0, 35.0, "%"),
    ParamSpec::log("tone", "Echo tone", 500.0, 20000.0, 8000.0, "Hz"),
    ParamSpec::toggle("ping_pong", "Ping-pong", 0.0),
    ParamSpec::linear("mix", "Mix", 0.0, 100.0, 25.0, "%"),
];

pub(crate) struct Delay {
    sample_rate: f32,
    buffers: [Vec<f32>; 2],
    write: usize,
    delay: Smoothed,
    mix: Smoothed,
    feedback: f32,
    damping: f32,
    damped: [f32; 2],
    ping_pong: bool,
}

impl Delay {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        let len = (sample_rate * MAX_DELAY_SECONDS) as usize + 4;
        Box::new(Delay {
            sample_rate,
            buffers: [vec![0.0; len], vec![0.0; len]],
            write: 0,
            delay: Smoothed::new(0.08, sample_rate),
            mix: Smoothed::new(0.02, sample_rate),
            feedback: 0.0,
            damping: 0.0,
            damped: [0.0; 2],
            ping_pong: false,
        })
    }

    /// Reads `delay` samples behind the write position, interpolating.
    #[inline]
    fn read(buffer: &[f32], write: usize, delay: f32) -> f32 {
        let len = buffer.len();
        let whole = delay as usize;
        let fraction = delay - whole as f32;
        let first = (write + len - whole) % len;
        let second = (first + len - 1) % len;
        buffer[first] + (buffer[second] - buffer[first]) * fraction
    }
}

impl Effect for Delay {
    fn set_params(&mut self, v: &[f32], tempo_bpm: f64) {
        let sync = (v[0].round() as usize).min(SYNC_QUARTERS.len() - 1);
        let seconds = if sync == 0 {
            v[1] / 1000.0
        } else {
            SYNC_QUARTERS[sync] * 60.0 / tempo_bpm.max(1.0) as f32
        };
        let longest = (self.buffers[0].len() - 3) as f32;
        let mut samples = (seconds * self.sample_rate).clamp(1.0, longest);
        // A whole number of samples when the request is one, so echoes stay crisp.
        if (samples - samples.round()).abs() < 1.0e-3 {
            samples = samples.round();
        }
        self.delay.set(samples);
        self.feedback = v[2] / 100.0;
        let cutoff = v[3].min(self.sample_rate * 0.49);
        self.damping = (-std::f32::consts::TAU * cutoff / self.sample_rate).exp();
        self.ping_pong = v[4] >= 0.5;
        self.mix.set(v[5] / 100.0);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = self.buffers[0].len();
        for (l, r) in left.iter_mut().zip(right) {
            let delay = self.delay.tick();
            let mix = self.mix.tick();
            let echo = [
                Self::read(&self.buffers[0], self.write, delay),
                Self::read(&self.buffers[1], self.write, delay),
            ];
            for (damped, e) in self.damped.iter_mut().zip(echo) {
                *damped = flush(e + (*damped - e) * self.damping);
            }
            let (feed_l, feed_r) = if self.ping_pong {
                // Input enters on the left, then each echo crosses over.
                ((*l + *r) * 0.5 + self.damped[1] * self.feedback, self.damped[0] * self.feedback)
            } else {
                (*l + self.damped[0] * self.feedback, *r + self.damped[1] * self.feedback)
            };
            self.buffers[0][self.write] = flush(feed_l);
            self.buffers[1][self.write] = flush(feed_r);
            self.write = (self.write + 1) % len;
            *l = *l * (1.0 - mix) + echo[0] * mix;
            *r = *r * (1.0 - mix) + echo[1] * mix;
        }
    }

    fn tail_seconds(&self) -> f64 {
        if self.mix.target() <= 0.0 {
            return 0.0;
        }
        let seconds = f64::from(self.delay.target() / self.sample_rate);
        // Echoes until they have fallen by 60 dB.
        let repeats = if self.feedback > 0.0 {
            (0.001_f64.ln() / f64::from(self.feedback).ln()).ceil()
        } else {
            0.0
        };
        (seconds * (repeats + 1.0)).min(MAX_TAIL_SECONDS)
    }
}

const MAX_DOUBLE_SECONDS: f32 = 0.05;

pub(crate) const DOUBLE_PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("delay", "Delay", 5.0, 40.0, 20.0, "ms"),
    ParamSpec::choice("side", "Delayed side", &["Right", "Left"]),
    ParamSpec::linear("level", "Level of the delayed side", -6.0, 6.0, 0.0, "dB"),
];

/// Widens a sound by playing one side a little later than the other. The delay
/// never changes by itself, and both sides keep the same tone, so nothing in it
/// moves or leans from one note to the next.
pub(crate) struct Double {
    buffers: [Vec<f32>; 2],
    write: usize,
    delay: Smoothed,
    gain: Smoothed,
    sample_rate: f32,
    /// Which channel is delayed: 0 is the left.
    delayed: usize,
}

impl Double {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        let len = (sample_rate * MAX_DOUBLE_SECONDS) as usize + 4;
        Box::new(Double {
            buffers: [vec![0.0; len], vec![0.0; len]],
            write: 0,
            delay: Smoothed::new(0.08, sample_rate),
            gain: Smoothed::new(0.02, sample_rate),
            sample_rate,
            delayed: 1,
        })
    }
}

impl Effect for Double {
    fn set_params(&mut self, v: &[f32], _tempo: f64) {
        let longest = (self.buffers[0].len() - 3) as f32;
        self.delay.set((v[0] / 1000.0 * self.sample_rate).round().clamp(1.0, longest));
        self.delayed = usize::from(v[1] < 0.5);
        self.gain.set(db_to_gain(v[2]));
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = self.buffers[0].len();
        for (l, r) in left.iter_mut().zip(right) {
            let delay = self.delay.tick();
            let gain = self.gain.tick();
            self.buffers[0][self.write] = *l;
            self.buffers[1][self.write] = *r;
            let heard = Delay::read(&self.buffers[self.delayed], self.write, delay) * gain;
            if self.delayed == 0 {
                *l = heard;
            } else {
                *r = heard;
            }
            self.write = (self.write + 1) % len;
        }
    }

    fn restart(&mut self) {
        self.buffers.iter_mut().for_each(|b| b.fill(0.0));
    }

    fn tail_seconds(&self) -> f64 {
        f64::from(self.delay.target() / self.sample_rate)
    }
}

pub(crate) const REVERB_PARAMS: &[ParamSpec] = &[
    ParamSpec::linear("room", "Room size", 0.0, 100.0, 55.0, "%"),
    ParamSpec::linear("damping", "Damping", 0.0, 100.0, 45.0, "%"),
    ParamSpec::linear("width", "Stereo width", 0.0, 100.0, 100.0, "%"),
    ParamSpec::linear("mix", "Mix", 0.0, 100.0, 20.0, "%"),
];

// The Freeverb algorithm, placed in the public domain by "Jezar at Dreampoint".
// Delay lengths are given at 44.1 kHz.
const COMB_LENGTHS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_LENGTHS: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD: usize = 23;
const INPUT_GAIN: f32 = 0.015;
const WET_SCALE: f32 = 3.0;
const ROOM_SCALE: f32 = 0.28;
const ROOM_OFFSET: f32 = 0.7;
const DAMP_SCALE: f32 = 0.4;

struct Line {
    buffer: Vec<f32>,
    position: usize,
    store: f32,
}

impl Line {
    fn new(length: usize) -> Self {
        Line { buffer: vec![0.0; length.max(1)], position: 0, store: 0.0 }
    }

    #[inline]
    fn advance(&mut self) {
        self.position = (self.position + 1) % self.buffer.len();
    }

    #[inline]
    fn comb(&mut self, input: f32, feedback: f32, damping: f32) -> f32 {
        let out = self.buffer[self.position];
        self.store = flush(out * (1.0 - damping) + self.store * damping);
        self.buffer[self.position] = flush(input + self.store * feedback);
        self.advance();
        out
    }

    #[inline]
    fn allpass(&mut self, input: f32) -> f32 {
        let buffered = self.buffer[self.position];
        self.buffer[self.position] = flush(input + buffered * 0.5);
        self.advance();
        buffered - input
    }
}

struct Tank {
    combs: [Line; 8],
    allpasses: [Line; 4],
}

impl Tank {
    fn new(sample_rate: f32, spread: usize) -> Self {
        let scaled = |n: usize| ((n + spread) as f32 * sample_rate / 44_100.0).round() as usize;
        Tank {
            combs: COMB_LENGTHS.map(|n| Line::new(scaled(n))),
            allpasses: ALLPASS_LENGTHS.map(|n| Line::new(scaled(n))),
        }
    }

    #[inline]
    fn process(&mut self, input: f32, feedback: f32, damping: f32) -> f32 {
        let mut out = 0.0;
        for comb in &mut self.combs {
            out += comb.comb(input, feedback, damping);
        }
        for allpass in &mut self.allpasses {
            out = allpass.allpass(out);
        }
        out
    }
}

pub(crate) struct Reverb {
    tanks: [Tank; 2],
    feedback: f32,
    damping: f32,
    width: f32,
    mix: Smoothed,
}

impl Reverb {
    pub(crate) fn boxed(sample_rate: f32) -> Box<dyn Effect> {
        Box::new(Reverb {
            tanks: [Tank::new(sample_rate, 0), Tank::new(sample_rate, STEREO_SPREAD)],
            feedback: 0.0,
            damping: 0.0,
            width: 1.0,
            mix: Smoothed::new(0.02, sample_rate),
        })
    }
}

impl Effect for Reverb {
    fn set_params(&mut self, v: &[f32], _tempo: f64) {
        self.feedback = v[0] / 100.0 * ROOM_SCALE + ROOM_OFFSET;
        self.damping = v[1] / 100.0 * DAMP_SCALE;
        self.width = v[2] / 100.0;
        self.mix.set(v[3] / 100.0);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            let input = (*l + *r) * INPUT_GAIN;
            let a = self.tanks[0].process(input, self.feedback, self.damping);
            let b = self.tanks[1].process(input, self.feedback, self.damping);
            let mix = self.mix.tick();
            let wet = mix * WET_SCALE;
            let (direct, cross) = (wet * (self.width / 2.0 + 0.5), wet * (1.0 - self.width) / 2.0);
            *l = *l * (1.0 - mix) + a * direct + b * cross;
            *r = *r * (1.0 - mix) + b * direct + a * cross;
        }
    }

    fn tail_seconds(&self) -> f64 {
        if self.mix.target() <= 0.0 {
            return 0.0;
        }
        let longest_comb = (1617 + STEREO_SPREAD) as f64 / 44_100.0;
        let passes = 0.001_f64.ln() / f64::from(self.feedback.clamp(0.01, 0.999)).ln();
        (passes * longest_comb).min(MAX_TAIL_SECONDS)
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::*;

    fn impulse(len: usize) -> Vec<f32> {
        let mut v = vec![0.0; len];
        v[0] = 1.0;
        v
    }

    fn first_echo(samples: &[f32]) -> usize {
        1 + samples[1..].iter().position(|s| s.abs() > 0.05).expect("no echo")
    }

    #[test]
    fn delay_echo_lands_on_the_requested_sample() {
        let mut delay = make("delay", &[("time", 10.0), ("mix", 50.0), ("feedback", 0.0)]);
        let (out, _) = run(delay.as_mut(), &impulse(2000));
        assert_eq!(first_echo(&out), 480);
        assert!((out[0] - 0.5).abs() < 1.0e-6, "dry signal");
        assert!((out[480] - 0.5).abs() < 1.0e-6, "wet signal");
    }

    #[test]
    fn delay_sync_follows_the_tempo() {
        // 1/8 note at 120 bpm is 250 ms.
        let mut delay = make("delay", &[("sync", 4.0), ("mix", 100.0)]);
        let (out, _) = run(delay.as_mut(), &impulse(20_000));
        assert_eq!(first_echo(&out), 12_000);
    }

    #[test]
    fn ping_pong_alternates_sides() {
        let params = [("time", 10.0), ("mix", 100.0), ("feedback", 80.0), ("ping_pong", 1.0), ("tone", 20000.0)];
        let (l, r) = run(make("delay", &params).as_mut(), &impulse(1200));
        assert!(l[480].abs() > 0.5 && r[480] == 0.0, "first echo is on the left");
        assert!(r[960].abs() > 0.4 && l[960].abs() < 0.05, "second echo is on the right");
    }

    #[test]
    fn double_plays_one_side_later_and_leaves_the_other_alone() {
        let (l, r) = run(make("double", &[("delay", 20.0)]).as_mut(), &impulse(2000));
        assert_eq!(l, impulse(2000), "the left is untouched");
        assert!(r[..960].iter().all(|s| *s == 0.0), "the right waits");
        assert_eq!(r[960], 1.0, "20 ms later at 48 kHz");
        let (l, r) = run(make("double", &[("side", 1.0)]).as_mut(), &impulse(2000));
        assert_eq!(r, impulse(2000));
        assert_eq!(l[960], 1.0);
    }

    #[test]
    fn double_keeps_both_sides_equally_loud_at_every_pitch() {
        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        for hz in [55.0, 82.4, 110.0, 440.0, 1_000.0, 3_000.0] {
            let (l, r) = run(make("double", &[]).as_mut(), &sine(SR as usize, hz, 0.5));
            let (l, r) = (&l[4_800..], &r[4_800..]);
            assert!((rms(l) - rms(r)).abs() < 1.0e-3, "{hz} Hz is louder on one side");
        }
    }

    #[test]
    fn double_never_drifts() {
        // However long it plays and however the blocks fall, the right side is
        // exactly the left, 20 ms late.
        let input = noise(SR as usize * 20, 0.5, 9);
        for block in [1, 64, 256, 1_000] {
            let mut double = make("double", &[]);
            let (mut l, mut r) = (input.clone(), input.clone());
            for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
                double.process(a, b);
            }
            assert_eq!(l, input, "block {block}");
            assert_eq!(&r[960..], &input[..input.len() - 960], "block {block}");
        }
    }

    #[test]
    fn double_level_and_restart() {
        let (_, r) = run(make("double", &[("level", 6.0)]).as_mut(), &impulse(2000));
        assert!((r[960] - 1.995).abs() < 0.01, "6 dB louder: {}", r[960]);
        let mut double = make("double", &[]);
        run(double.as_mut(), &impulse(500));
        double.restart();
        let (_, r) = run(double.as_mut(), &vec![0.0; 2000]);
        assert!(r.iter().all(|s| *s == 0.0), "nothing is left after a restart");
        assert!((double.tail_seconds() - 0.02).abs() < 1.0e-6);
    }

    #[test]
    fn reverb_tail_rings_and_decays() {
        let mut reverb = make("reverb", &[("mix", 100.0)]);
        let (l, r) = run(reverb.as_mut(), &impulse(SR as usize * 6));
        let energy = |s: &[f32]| s.iter().map(|v| v * v).sum::<f32>();
        let early = energy(&l[4_800..14_400]);
        let late = energy(&l[SR as usize * 5..SR as usize * 5 + 9_600]);
        assert!(early > 1.0e-5, "no tail: {early}");
        assert!(late < early * 0.001, "does not decay: {late} vs {early}");
        assert_ne!(l, r, "the tail is stereo");
        let tail = reverb.tail_seconds();
        assert!(tail > 0.5 && tail < 20.0);
    }
}
