//! Band-limited sample-rate conversion with a windowed-sinc kernel.

use crate::AudioData;
use std::f64::consts::PI;

/// Kernel half-width in zero crossings. More is sharper and slower.
const ZERO_CROSSINGS: f64 = 32.0;
/// Table entries per source sample.
const TABLE_RESOLUTION: usize = 512;
/// Fraction of the lower Nyquist frequency that is kept.
const PASS_BAND: f64 = 0.95;
/// Most kernel positions worth working out in advance. The usual rates need
/// only a few hundred: 44.1 to 48 kHz needs 160.
const MAX_PHASES: u32 = 2048;
/// Products added side by side, which lets the compiler use vector instructions.
const LANES: usize = 8;

struct Kernel {
    /// Kernel values at `i / TABLE_RESOLUTION` source samples from the centre.
    table: Vec<f64>,
    cutoff: f64,
    half_width: f64,
}

impl Kernel {
    fn new(ratio: f64) -> Self {
        // When converting down, the cutoff follows the new, lower Nyquist.
        let cutoff = PASS_BAND * ratio.min(1.0);
        let half_width = ZERO_CROSSINGS / cutoff;
        let mut kernel = Kernel { table: Vec::new(), cutoff, half_width };
        let len = (half_width * TABLE_RESOLUTION as f64).ceil() as usize + 2;
        kernel.table = (0..len).map(|i| kernel.value(i as f64 / TABLE_RESOLUTION as f64)).collect();
        kernel
    }

    /// The kernel `distance` source samples from its centre.
    fn value(&self, distance: f64) -> f64 {
        let x = distance.abs();
        if x >= self.half_width {
            return 0.0;
        }
        let cutoff = self.cutoff;
        let sinc = if x == 0.0 { 1.0 } else { (PI * cutoff * x).sin() / (PI * cutoff * x) };
        // Blackman-Harris window.
        let t = PI * (1.0 + x / self.half_width);
        let window = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
        cutoff * sinc * window
    }

    /// `value`, read from the table: quicker, for any distance.
    #[inline]
    fn at(&self, distance: f64) -> f64 {
        let position = distance.abs() * TABLE_RESOLUTION as f64;
        let index = position as usize;
        if index + 1 >= self.table.len() {
            return 0.0;
        }
        let fraction = position - index as f64;
        self.table[index] + (self.table[index + 1] - self.table[index]) * fraction
    }

    fn convert(&self, input: &[f32], output_len: usize, step: f64) -> Vec<f32> {
        (0..output_len).map(|n| self.sample(n as f64 * step, input, 0)).collect()
    }

    /// The output at source position `centre`. `input` is the source from its
    /// sample `base` on.
    fn sample(&self, centre: f64, input: &[f32], base: isize) -> f32 {
        let first = (centre - self.half_width).ceil() as isize;
        let last = (centre + self.half_width).floor() as isize;
        let (mut sum, mut weight) = (0.0, 0.0);
        for i in first..=last {
            let k = self.at(centre - i as f64);
            // Samples outside the file are silence but still count towards
            // the weight, so the edges are not amplified.
            weight += k;
            if let Some(&s) = usize::try_from(i - base).ok().and_then(|i| input.get(i)) {
                sum += k * f64::from(s);
            }
        }
        if weight.abs() > 1.0e-9 { (sum / weight) as f32 } else { 0.0 }
    }
}

/// For rates in a simple ratio, output samples fall on only a few different
/// positions between source samples, so the weights for each of those can be
/// worked out once and reused. This is far quicker than [`Kernel::convert`].
struct Phases {
    /// The target and source rates, reduced: output sample `n` is at source
    /// position `n * down / up`.
    up: u64,
    down: u64,
    /// How many source samples before that position the weights start.
    reach: usize,
    /// Weights per position; a multiple of [`LANES`].
    width: usize,
    /// `up` sets of `width` weights, each set adding up to one.
    weights: Vec<f32>,
}

impl Phases {
    fn new(kernel: &Kernel, from: u32, to: u32) -> Option<Self> {
        let (mut a, mut b) = (from, to);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let (up, down) = (to / a, from / a);
        if up > MAX_PHASES {
            return None;
        }
        let reach = kernel.half_width.ceil() as usize;
        let width = (2 * reach + 2).next_multiple_of(LANES);
        let mut weights = Vec::with_capacity(up as usize * width);
        for phase in 0..up {
            let offset = f64::from(phase) / f64::from(up);
            let values: Vec<f64> = (0..width).map(|i| kernel.value(offset + reach as f64 - i as f64)).collect();
            let sum: f64 = values.iter().sum();
            weights.extend(values.iter().map(|v| (v / sum) as f32));
        }
        Some(Phases { up: up.into(), down: down.into(), reach, width, weights })
    }

    fn convert(&self, input: &[f32], output_len: usize) -> Vec<f32> {
        (0..output_len as u64).map(|n| self.sample(n, input, 0)).collect()
    }

    /// The first source sample that output sample `n` is made from.
    fn first(&self, n: u64) -> isize {
        (n * self.down / self.up) as isize - self.reach as isize
    }

    /// Output sample `n`. `input` is the source from its sample `base` on.
    #[inline]
    fn sample(&self, n: u64, input: &[f32], base: isize) -> f32 {
        let phase = (n * self.down % self.up) as usize;
        let weights = &self.weights[phase * self.width..][..self.width];
        let first = self.first(n) - base;
        match usize::try_from(first).ok().and_then(|start| input.get(start..start + self.width)) {
            Some(window) => dot(weights, window),
            // At either end of the file, what lies outside is silence.
            None => weights
                .iter()
                .zip(first..)
                .filter_map(|(w, i)| usize::try_from(i).ok().and_then(|i| input.get(i)).map(|s| w * s))
                .sum(),
        }
    }
}

/// The sum of the products. Both slices are the same multiple of [`LANES`] long.
#[inline]
fn dot(weights: &[f32], samples: &[f32]) -> f32 {
    let mut sums = [0.0_f32; LANES];
    for (w, s) in weights.chunks_exact(LANES).zip(samples.chunks_exact(LANES)) {
        for lane in 0..LANES {
            sums[lane] += w[lane] * s[lane];
        }
    }
    sums.iter().sum()
}

/// Converts audio that arrives in pieces, to the same samples [`resample`]
/// gives for all of it at once.
pub(crate) struct StreamResampler {
    kernel: Kernel,
    phases: Option<Phases>,
    ratio: f64,
    /// The source samples still needed, starting with sample `base`.
    held: Vec<Vec<f32>>,
    base: usize,
    /// Output samples made so far.
    made: u64,
}

impl StreamResampler {
    pub(crate) fn new(from: u32, to: u32, channels: usize) -> Self {
        let (from, to) = (from.max(1), to.max(1));
        let ratio = f64::from(to) / f64::from(from);
        let kernel = Kernel::new(ratio);
        let phases = Phases::new(&kernel, from, to);
        Self { kernel, phases, ratio, held: vec![Vec::new(); channels], base: 0, made: 0 }
    }

    /// The first and last source sample that output sample `n` is made from.
    fn span(&self, n: u64) -> (isize, isize) {
        match &self.phases {
            Some(phases) => (phases.first(n), phases.first(n) + phases.width as isize - 1),
            None => {
                let centre = n as f64 * (1.0 / self.ratio);
                let half = self.kernel.half_width;
                ((centre - half).ceil() as isize, (centre + half).floor() as isize)
            }
        }
    }

    /// Takes more of the source, one slice per channel, and returns as much
    /// output as can be made.
    pub(crate) fn push(&mut self, input: &[Vec<f32>]) -> Vec<Vec<f32>> {
        for (held, more) in self.held.iter_mut().zip(input) {
            held.extend_from_slice(more);
        }
        let received = (self.base + self.held[0].len()) as isize;
        // Only samples whose whole span has arrived.
        let mut end = self.made.max((received as f64 * self.ratio) as u64);
        while end > self.made && self.span(end - 1).1 >= received {
            end -= 1;
        }
        self.make(end)
    }

    /// The rest, once the source has ended.
    pub(crate) fn finish(mut self) -> Vec<Vec<f32>> {
        let received = self.base + self.held[0].len();
        let end = (received as f64 * self.ratio).round() as u64;
        self.make(end.max(self.made))
    }

    fn make(&mut self, end: u64) -> Vec<Vec<f32>> {
        let (from, base, step) = (self.made, self.base as isize, 1.0 / self.ratio);
        let (kernel, phases) = (&self.kernel, &self.phases);
        let output = std::thread::scope(|scope| {
            let workers: Vec<_> = self
                .held
                .iter()
                .map(|held| {
                    scope.spawn(move || -> Vec<f32> {
                        (from..end)
                            .map(|n| match phases {
                                Some(phases) => phases.sample(n, held, base),
                                None => kernel.sample(n as f64 * step, held, base),
                            })
                            .collect()
                    })
                })
                .collect();
            workers.into_iter().map(|w| w.join().expect("resampling thread panicked")).collect()
        });
        self.made = end;
        // Let go of what no later output reaches back to.
        let needed = usize::try_from(self.span(end).0).unwrap_or(0);
        let gone = needed.saturating_sub(self.base).min(self.held[0].len());
        for held in &mut self.held {
            held.drain(..gone);
        }
        self.base += gone;
        output
    }
}

/// Converts to `target_rate`. Returns a copy unchanged if the rate already matches.
pub fn resample(audio: &AudioData, target_rate: u32) -> AudioData {
    let target_rate = target_rate.max(1);
    if target_rate == audio.sample_rate() {
        return audio.clone();
    }
    let ratio = f64::from(target_rate) / f64::from(audio.sample_rate());
    let kernel = Kernel::new(ratio);
    let output_len = (audio.frames() as f64 * ratio).round() as usize;
    let step = 1.0 / ratio;
    let phases = Phases::new(&kernel, audio.sample_rate(), target_rate);
    let channels = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..audio.channel_count())
            .map(|c| {
                let (kernel, phases) = (&kernel, &phases);
                scope.spawn(move || match phases {
                    Some(phases) => phases.convert(audio.channel(c), output_len),
                    None => kernel.convert(audio.channel(c), output_len, step),
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().expect("resampling thread panicked"))
            .collect()
    });
    AudioData::new(channels, target_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, hz: f64, seconds: f64) -> AudioData {
        let len = (f64::from(rate) * seconds) as usize;
        let samples = (0..len)
            .map(|i| (2.0 * PI * hz * i as f64 / f64::from(rate)).sin() as f32 * 0.5)
            .collect();
        AudioData::new(vec![samples], rate)
    }

    /// Largest sample, ignoring the filter's run-in and run-out.
    fn middle(samples: &[f32]) -> std::ops::Range<usize> {
        samples.len() / 10..samples.len() * 9 / 10
    }

    #[test]
    fn conversion_matches_the_ideal_signal() {
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (22_050, 96_000), (96_000, 48_000)] {
            let converted = resample(&sine(from, 1_000.0, 0.2), to);
            let ideal = sine(to, 1_000.0, 0.2);
            assert!(converted.frames().abs_diff(ideal.frames()) <= 1);
            let worst = middle(ideal.left())
                .map(|i| (converted.left()[i] - ideal.left()[i]).abs())
                .fold(0.0, f32::max);
            assert!(worst < 2.0e-4, "{from} -> {to}: error {worst}");
        }
    }

    #[test]
    fn content_above_the_new_nyquist_is_removed_not_aliased() {
        let converted = resample(&sine(96_000, 30_000.0, 0.2), 48_000);
        let residue = middle(converted.left())
            .map(|i| converted.left()[i].abs())
            .fold(0.0, f32::max);
        assert!(residue < 0.5e-3, "alias residue {residue} (more than -60 dB)");
    }

    /// Noise has every frequency and no pattern to hide a misplaced sample.
    fn noise(len: usize) -> Vec<f32> {
        let mut state = 0x2545_f491_u32;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state as f32 / u32::MAX as f32) - 0.5
            })
            .collect()
    }

    #[test]
    fn weights_worked_out_in_advance_give_the_same_sound() {
        let input = noise(5_000);
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (22_050, 96_000), (96_000, 48_000), (8_000, 48_000)] {
            let ratio = f64::from(to) / f64::from(from);
            let kernel = Kernel::new(ratio);
            let output_len = (input.len() as f64 * ratio).round() as usize;
            let phases = Phases::new(&kernel, from, to).expect("a simple ratio");
            let quick = phases.convert(&input, output_len);
            let reference = kernel.convert(&input, output_len, 1.0 / ratio);
            assert_eq!(quick.len(), reference.len());
            // Every sample, including those at the two ends of the file.
            let worst = quick.iter().zip(&reference).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst < 5.0e-5, "{from} -> {to}: differs by {worst}");
        }
    }

    #[test]
    fn an_awkward_ratio_and_a_tiny_file_still_convert() {
        // 47 999 positions are too many to work out in advance.
        assert!(Phases::new(&Kernel::new(47_999.0 / 44_100.0), 44_100, 47_999).is_none());
        let converted = resample(&sine(44_100, 1_000.0, 0.1), 47_999);
        assert!(converted.frames().abs_diff(4_800) <= 1);
        // Shorter than the filter itself.
        let tiny = resample(&AudioData::new(vec![vec![0.5; 3]], 44_100), 48_000);
        assert_eq!(tiny.frames(), 3);
        assert!(tiny.left().iter().all(|s| s.is_finite() && s.abs() < 0.6));
        assert_eq!(resample(&AudioData::new(vec![Vec::new()], 44_100), 48_000).frames(), 0);
    }

    #[test]
    fn converting_in_pieces_gives_exactly_the_same_samples() {
        let input = [noise(30_000), noise(30_011)[11..].to_vec()];
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (96_000, 48_000), (8_000, 48_000), (44_100, 47_999)] {
            let whole = resample(&AudioData::new(input.to_vec(), from), to);
            let mut stream = StreamResampler::new(from, to, 2);
            let mut pieces = vec![Vec::new(); 2];
            let mut at = 0;
            for size in [1, 4_096, 7, 12_000, 333].iter().cycle() {
                let end = (at + size).min(input[0].len());
                let made = stream.push(&[input[0][at..end].to_vec(), input[1][at..end].to_vec()]);
                for (all, new) in pieces.iter_mut().zip(made) {
                    all.extend(new);
                }
                // It does not hold on to what it has finished with.
                assert!(stream.held[0].len() < 500, "{}", stream.held[0].len());
                at = end;
                if at == input[0].len() {
                    break;
                }
            }
            for (all, new) in pieces.iter_mut().zip(stream.finish()) {
                all.extend(new);
            }
            assert_eq!(pieces[0], whole.left(), "{from} -> {to}");
            assert_eq!(pieces[1], whole.right(), "{from} -> {to}");
        }
    }

    #[test]
    fn matching_rates_are_untouched_and_stereo_stays_stereo() {
        let stereo = AudioData::new(vec![vec![0.1, 0.2, 0.3], vec![-0.1, -0.2, -0.3]], 48_000);
        assert_eq!(resample(&stereo, 48_000), stereo);
        let converted = resample(&stereo, 96_000);
        assert_eq!((converted.channel_count(), converted.frames()), (2, 6));
        assert_ne!(converted.left(), converted.right());
    }
}
