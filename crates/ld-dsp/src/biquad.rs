//! Second-order filters, using the formulas from Robert Bristow-Johnson's
//! public "Audio EQ Cookbook".

use std::f64::consts::{PI, SQRT_2};

#[derive(Clone, Copy, Debug)]
pub struct Coefficients {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Default for Coefficients {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 }
    }
}

struct Design {
    cos: f64,
    alpha: f64,
}

fn design(sample_rate: f32, freq: f32, q: f32) -> Design {
    // Kept below Nyquist so the filter stays stable at low sample rates.
    let freq = f64::from(freq).clamp(1.0, f64::from(sample_rate) * 0.49);
    let w = 2.0 * PI * freq / f64::from(sample_rate);
    Design { cos: w.cos(), alpha: w.sin() / (2.0 * f64::from(q.max(0.05))) }
}

impl Coefficients {
    fn normalised(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }

    pub fn low_pass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let d = design(sample_rate, freq, q);
        let b = 1.0 - d.cos;
        Self::normalised(b / 2.0, b, b / 2.0, 1.0 + d.alpha, -2.0 * d.cos, 1.0 - d.alpha)
    }

    pub fn high_pass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let d = design(sample_rate, freq, q);
        let b = 1.0 + d.cos;
        Self::normalised(b / 2.0, -b, b / 2.0, 1.0 + d.alpha, -2.0 * d.cos, 1.0 - d.alpha)
    }

    pub fn peaking(sample_rate: f32, freq: f32, gain_db: f32, q: f32) -> Self {
        let d = design(sample_rate, freq, q);
        let a = 10.0_f64.powf(f64::from(gain_db) / 40.0);
        Self::normalised(
            1.0 + d.alpha * a,
            -2.0 * d.cos,
            1.0 - d.alpha * a,
            1.0 + d.alpha / a,
            -2.0 * d.cos,
            1.0 - d.alpha / a,
        )
    }

    pub fn low_shelf(sample_rate: f32, freq: f32, gain_db: f32) -> Self {
        Self::shelf(sample_rate, freq, gain_db, 1.0)
    }

    pub fn high_shelf(sample_rate: f32, freq: f32, gain_db: f32) -> Self {
        Self::shelf(sample_rate, freq, gain_db, -1.0)
    }

    /// `side` is 1.0 for a low shelf and -1.0 for a high shelf; the two
    /// formulas differ only in these signs.
    fn shelf(sample_rate: f32, freq: f32, gain_db: f32, side: f64) -> Self {
        let d = design(sample_rate, freq, (1.0 / SQRT_2) as f32);
        let a = 10.0_f64.powf(f64::from(gain_db) / 40.0);
        let (c, k) = (d.cos * side, 2.0 * a.sqrt() * d.alpha);
        Self::normalised(
            a * ((a + 1.0) - (a - 1.0) * c + k),
            side * 2.0 * a * ((a - 1.0) - (a + 1.0) * c),
            a * ((a + 1.0) - (a - 1.0) * c - k),
            (a + 1.0) + (a - 1.0) * c + k,
            side * -2.0 * ((a - 1.0) + (a + 1.0) * c),
            (a + 1.0) + (a - 1.0) * c - k,
        )
    }
}

/// Filter memory for one channel (transposed direct form II).
#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    z1: f64,
    z2: f64,
}

impl State {
    #[inline]
    pub fn process(&mut self, c: &Coefficients, input: f32) -> f32 {
        let x = f64::from(input);
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        if self.z1.abs() < 1.0e-30 {
            self.z1 = 0.0;
        }
        if self.z2.abs() < 1.0e-30 {
            self.z2 = 0.0;
        }
        y as f32
    }
}
