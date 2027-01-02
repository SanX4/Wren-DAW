//! Min/max overviews so waveforms draw quickly at any zoom level, with how
//! bright (high-pitched) each stretch sounds, for colouring it.

use crate::AudioData;

const BASE_BUCKET: usize = 64;
/// Coarser for audio kept on disk, whose overview would otherwise be large.
const DISK_BUCKET: usize = 256;
const LEVEL_FACTOR: usize = 4;

struct Level {
    bucket: usize,
    /// Per channel, one entry per bucket.
    channels: Vec<Vec<Bucket>>,
}

/// One stretch of a channel: its lowest and highest sample, and the summed
/// size of its samples and of the steps between them. Fast wiggles take big
/// steps for their size, so the second sum over the first says how bright
/// the stretch sounds.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Bucket {
    low: f32,
    high: f32,
    size: f32,
    steps: f32,
}

impl Bucket {
    fn join(self, other: Bucket) -> Bucket {
        Bucket {
            low: self.low.min(other.low),
            high: self.high.max(other.high),
            size: self.size + other.size,
            steps: self.steps + other.steps,
        }
    }

    /// Adds samples that follow `previous`.
    fn take(&mut self, previous: &mut f32, samples: &[f32]) {
        for &s in samples {
            self.low = self.low.min(s);
            self.high = self.high.max(s);
            self.size += s.abs();
            self.steps += (s - *previous).abs();
            *previous = s;
        }
    }
}

/// How bright a sound is, 0 for a low hum to 1 for hiss, from its summed
/// sample sizes and steps.
fn brightness(size: f32, steps: f32) -> f32 {
    if size <= 1.0e-6 {
        return 0.0;
    }
    // A sine's steps over its size are about 2 pi f / rate: 0.013 for a
    // 100 Hz note at 48 kHz, 0.6 for 5 kHz. Spread that evenly in octaves.
    const LOW: f32 = 0.012;
    const HIGH: f32 = 0.6;
    ((steps / size).max(LOW).log2() - LOW.log2()) / (HIGH.log2() - LOW.log2())
}

/// Audio whose samples can be looked at, to draw it closer up than the
/// overview goes.
pub trait Extent {
    fn frames(&self) -> usize;

    /// The lowest and highest value of one channel in `start..end`, always
    /// including zero.
    fn extent(&self, channel: usize, start: usize, end: usize) -> (f32, f32);
}

impl Extent for AudioData {
    fn frames(&self) -> usize {
        AudioData::frames(self)
    }

    fn extent(&self, channel: usize, start: usize, end: usize) -> (f32, f32) {
        merge(self.channel(channel)[start..end].iter().map(|&s| (s, s)))
    }
}

/// Builds an overview from audio that arrives in pieces.
pub(crate) struct PeaksBuilder {
    bucket: usize,
    channels: Vec<Vec<Bucket>>,
    /// The bucket being filled, and how many frames it has.
    part: Vec<Bucket>,
    filled: usize,
    /// Each channel's last sample so far.
    last: Vec<f32>,
}

impl PeaksBuilder {
    pub(crate) fn for_disk(channels: usize) -> Self {
        Self::new(channels, DISK_BUCKET)
    }

    fn new(channels: usize, bucket: usize) -> Self {
        Self {
            bucket,
            channels: vec![Vec::new(); channels],
            part: vec![Bucket::default(); channels],
            filled: 0,
            last: vec![0.0; channels],
        }
    }

    /// One slice per channel, all of one length.
    pub(crate) fn push(&mut self, audio: &[&[f32]]) {
        let frames = audio[0].len();
        let mut at = 0;
        while at < frames {
            let count = (self.bucket - self.filled).min(frames - at);
            for ((part, last), channel) in self.part.iter_mut().zip(&mut self.last).zip(audio) {
                part.take(last, &channel[at..at + count]);
            }
            at += count;
            self.filled += count;
            if self.filled == self.bucket {
                self.end_bucket();
            }
        }
    }

    fn end_bucket(&mut self) {
        for (channel, part) in self.channels.iter_mut().zip(&mut self.part) {
            channel.push(std::mem::take(part));
        }
        self.filled = 0;
    }

    pub(crate) fn finish(mut self) -> Peaks {
        if self.filled > 0 {
            self.end_bucket();
        }
        let mut levels = vec![Level { bucket: self.bucket, channels: self.channels }];
        loop {
            let previous = &levels[levels.len() - 1];
            if previous.channels[0].len() <= LEVEL_FACTOR {
                break;
            }
            let next = Level {
                bucket: previous.bucket * LEVEL_FACTOR,
                channels: previous
                    .channels
                    .iter()
                    .map(|c| c.chunks(LEVEL_FACTOR).map(|chunk| join(chunk)).collect())
                    .collect(),
            };
            levels.push(next);
        }
        Peaks { levels }
    }
}

/// A pyramid of overviews, each four times coarser than the one before.
pub struct Peaks {
    levels: Vec<Level>,
}

/// The overview of a recording while it is made: it grows as audio comes in
/// and can be drawn at any time.
#[derive(Default)]
pub struct LivePeaks {
    channels: Vec<LiveChannel>,
    frames: usize,
}

#[derive(Default)]
struct LiveChannel {
    /// Of [`DISK_BUCKET`] frames each; the last may still be filling.
    fine: Vec<Bucket>,
    /// Of [`COARSE`] whole fine ones each, for drawing hours at a glance.
    coarse: Vec<Bucket>,
    last: f32,
}

const COARSE: usize = 16;

impl LivePeaks {
    pub fn new(channels: usize) -> Self {
        Self { channels: (0..channels).map(|_| LiveChannel::default()).collect(), frames: 0 }
    }

    pub fn channels(&self) -> usize {
        self.channels.len()
    }

    /// How many frames have come in.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Adds frames of `width` interleaved samples, of which this keeps those
    /// at `sources`, one for each of its channels.
    pub fn push(&mut self, interleaved: &[f32], width: usize, sources: &[usize]) {
        for (channel, &source) in self.channels.iter_mut().zip(sources) {
            let mut filled = self.frames % DISK_BUCKET;
            for frame in interleaved.chunks_exact(width) {
                if filled == 0 {
                    channel.fine.push(Bucket::default());
                }
                if let Some(bucket) = channel.fine.last_mut() {
                    bucket.take(&mut channel.last, &frame[source..=source]);
                }
                filled += 1;
                if filled == DISK_BUCKET {
                    filled = 0;
                    if channel.fine.len() % COARSE == 0 {
                        channel.coarse.push(join(&channel.fine[channel.fine.len() - COARSE..]));
                    }
                }
            }
        }
        self.frames += interleaved.len() / width;
    }

    /// The lowest and highest value of one channel between two frames, always
    /// including zero, and how bright it sounds there, as [`Peaks`] gives them.
    pub fn look(&self, channel: usize, start: f64, end: f64) -> (f32, f32, f32) {
        let LiveChannel { fine, coarse, .. } = &self.channels[channel];
        let b = (end.max(0.0).ceil() as usize).div_ceil(DISK_BUCKET).min(fine.len());
        let a = (start.max(0.0) as usize / DISK_BUCKET).min(b);
        // Whole coarse stretches in the middle, fine ones at the ends.
        let (first, last) = (a.div_ceil(COARSE), (b / COARSE).min(coarse.len()));
        let all = if first < last {
            join(&fine[a..first * COARSE]).join(join(&coarse[first..last])).join(join(&fine[last * COARSE..b]))
        } else {
            join(&fine[a..b])
        };
        (all.low, all.high, brightness(all.size, all.steps))
    }
}

fn join(buckets: &[Bucket]) -> Bucket {
    buckets.iter().fold(Bucket::default(), |all, &b| all.join(b))
}

fn merge(values: impl Iterator<Item = (f32, f32)>) -> (f32, f32) {
    values.fold((0.0, 0.0), |(lo, hi), (a, b)| (lo.min(a), hi.max(b)))
}

impl Peaks {
    pub fn new(audio: &AudioData) -> Self {
        let mut builder = PeaksBuilder::new(audio.channel_count(), BASE_BUCKET);
        let channels: Vec<&[f32]> = (0..audio.channel_count()).map(|c| audio.channel(c)).collect();
        builder.push(&channels);
        builder.finish()
    }

    /// The lowest and highest value of one channel between two frame positions,
    /// always including zero. `audio` must be the data the overview came from.
    pub fn range(&self, audio: &impl Extent, channel: usize, start: f64, end: f64) -> (f32, f32) {
        let frames = audio.frames();
        let start = (start.max(0.0) as usize).min(frames);
        let end = (end.max(0.0).ceil() as usize).clamp(start, frames).max((start + 1).min(frames));
        let span = end - start;
        match self.levels.iter().rev().find(|l| l.bucket <= span) {
            Some(level) => {
                let data = &level.channels[channel];
                let a = start / level.bucket;
                let b = end.div_ceil(level.bucket).min(data.len());
                let all = join(&data[a.min(b)..b]);
                (all.low, all.high)
            }
            None => audio.extent(channel, start, end),
        }
    }

    /// How bright one channel sounds between two frame positions: 0 for a low
    /// hum to 1 for hiss. Closer up than the overview goes, the stretch around
    /// it answers.
    pub fn brightness(&self, channel: usize, start: f64, end: f64) -> f32 {
        let start = start.max(0.0) as usize;
        let end = (end.max(0.0).ceil() as usize).max(start + 1);
        let span = end - start;
        let Some(level) = self.levels.iter().rev().find(|l| l.bucket <= span).or(self.levels.first()) else {
            return 0.0;
        };
        let data = &level.channels[channel];
        let b = end.div_ceil(level.bucket).min(data.len());
        let a = (start / level.bucket).min(b.saturating_sub(1));
        let all = join(&data[a..b]);
        brightness(all.size, all.steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp_with_spike() -> AudioData {
        let mut samples: Vec<f32> = (0..100_000).map(|i| ((i % 200) as f32 / 200.0) * 0.1).collect();
        samples[54_321] = 0.9;
        samples[54_322] = -0.8;
        AudioData::new(vec![samples], 48_000)
    }

    #[test]
    fn a_single_sample_spike_is_visible_at_every_zoom() {
        let audio = ramp_with_spike();
        let peaks = Peaks::new(&audio);
        for span in [2.0, 100.0, 1_000.0, 30_000.0, 100_000.0] {
            // Centred between the two samples of the spike.
            let start = (54_322.0_f64 - span / 2.0).max(0.0);
            let (lo, hi) = peaks.range(&audio, 0, start, start + span);
            assert_eq!((lo, hi), (-0.8, 0.9), "span {span}");
        }
    }

    #[test]
    fn built_a_piece_at_a_time_it_is_the_same_overview() {
        let audio = ramp_with_spike();
        let mut builder = PeaksBuilder::for_disk(1);
        for piece in audio.left().chunks(997) {
            builder.push(&[piece]);
        }
        let (peaks, whole) = (builder.finish(), Peaks::new(&audio));
        // Both agree wherever their buckets line up.
        for (start, end) in [(0, 100_000), (51_200, 56_320), (53_248, 54_528), (99_840, 100_000)] {
            let ask = |p: &Peaks| p.range(&audio, 0, f64::from(start), f64::from(end));
            assert_eq!(ask(&peaks), ask(&whole), "{start}..{end}");
        }
    }

    fn sine(hz: f64) -> AudioData {
        let samples = (0..48_000).map(|i| (std::f64::consts::TAU * hz * f64::from(i) / 48_000.0).sin() as f32 * 0.5);
        AudioData::new(vec![samples.collect()], 48_000)
    }

    #[test]
    fn higher_notes_are_brighter_at_every_zoom() {
        let (low, mid, high) = (Peaks::new(&sine(80.0)), Peaks::new(&sine(800.0)), Peaks::new(&sine(6_000.0)));
        for (start, end) in [(1_000.0, 1_010.0), (1_000.0, 2_000.0), (0.0, 48_000.0)] {
            let ask = |p: &Peaks| p.brightness(0, start, end);
            assert!(ask(&low) < 0.1, "{start}..{end}: {}", ask(&low));
            assert!(ask(&low) < ask(&mid) && ask(&mid) < ask(&high), "{start}..{end}");
            assert!(ask(&high) > 0.9, "{start}..{end}: {}", ask(&high));
        }
        let silent = AudioData::new(vec![vec![0.0; 1_000]], 48_000);
        assert_eq!(Peaks::new(&silent).brightness(0, 0.0, 1_000.0), 0.0);
        assert_eq!(Peaks::new(&silent).brightness(0, 5_000.0, 9_000.0), 0.0);
    }

    #[test]
    fn quiet_regions_and_out_of_range_queries_are_safe() {
        let audio = ramp_with_spike();
        let peaks = Peaks::new(&audio);
        let (lo, hi) = peaks.range(&audio, 0, 0.0, 10_000.0);
        assert!(lo == 0.0 && hi < 0.11);
        assert_eq!(peaks.range(&audio, 0, 500_000.0, 600_000.0), (0.0, 0.0));
        let empty = AudioData::new(vec![Vec::new()], 48_000);
        assert_eq!(Peaks::new(&empty).range(&empty, 0, 0.0, 10.0), (0.0, 0.0));
        assert_eq!(Peaks::new(&empty).brightness(0, 0.0, 10.0), 0.0);
    }

    #[test]
    fn a_recordings_overview_grows_into_the_one_of_the_whole() {
        let audio = ramp_with_spike();
        // The second of three interleaved channels.
        let mixed: Vec<f32> = audio.left().iter().flat_map(|&s| [0.95, s, -0.95]).collect();
        let mut live = LivePeaks::new(1);
        for piece in mixed.chunks(997 * 3) {
            live.push(piece, 3, &[1]);
        }
        assert_eq!((live.channels(), live.frames()), (1, 100_000));
        for (start, end) in [(0, 99_840), (51_200, 56_320), (53_248, 54_528), (4_096, 81_920), (99_840, 100_000)] {
            let mut all = Bucket::default();
            let mut before = if start == 0 { 0.0 } else { audio.left()[start - 1] };
            all.take(&mut before, &audio.left()[start..end]);
            let (low, high, bright) = live.look(0, start as f64, end as f64);
            assert_eq!((low, high), (all.low, all.high), "{start}..{end}");
            assert!((bright - brightness(all.size, all.steps)).abs() < 1.0e-3, "{start}..{end}");
        }
    }

    #[test]
    fn a_recordings_newest_audio_shows_before_its_stretch_is_full() {
        let mut live = LivePeaks::new(2);
        assert_eq!(live.look(0, 0.0, 100.0), (0.0, 0.0, 0.0));
        live.push(&[0.5, -0.25], 2, &[0, 1]);
        assert_eq!(live.look(0, 0.0, 1.0).1, 0.5);
        assert_eq!(live.look(1, 0.0, 1.0).0, -0.25);
        assert_eq!(live.look(0, 5_000.0, 6_000.0), (0.0, 0.0, 0.0), "nothing past the end");
    }
}
