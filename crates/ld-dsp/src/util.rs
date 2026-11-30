//! Small helpers shared by effects and the engine.

/// Converts decibels to a linear gain factor.
pub fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

/// Converts a linear amplitude to decibels, with a floor of -180 dB.
pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.abs().max(1.0e-9).log10()
}

/// Zeroes values too small to hear. Feedback paths decay forever otherwise, and
/// the resulting denormal numbers are very slow on many CPUs.
#[inline]
pub fn flush(value: f32) -> f32 {
    if value.abs() < 1.0e-15 { 0.0 } else { value }
}

/// Per-sample coefficient of a one-pole smoother with the given time constant.
pub fn smoothing_coefficient(seconds: f32, sample_rate: f32) -> f32 {
    if seconds <= 0.0 { 0.0 } else { (-1.0 / (seconds * sample_rate)).exp() }
}

/// A value that glides to its target to avoid clicks when a control moves.
#[derive(Clone, Copy, Debug)]
pub struct Smoothed {
    current: f32,
    target: f32,
    coefficient: f32,
    primed: bool,
}

impl Smoothed {
    pub fn new(seconds: f32, sample_rate: f32) -> Self {
        Self { current: 0.0, target: 0.0, coefficient: smoothing_coefficient(seconds, sample_rate), primed: false }
    }

    /// The first target is adopted at once, so playback does not fade in from zero.
    pub fn set(&mut self, target: f32) {
        self.target = target;
        if !self.primed {
            self.current = target;
            self.primed = true;
        }
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        if self.current != self.target {
            self.current = self.target + self.coefficient * (self.current - self.target);
            if (self.current - self.target).abs() <= 1.0e-6 * self.target.abs().max(1.0) {
                self.current = self.target;
            }
        }
        self.current
    }

    pub fn target(&self) -> f32 {
        self.target
    }
}
