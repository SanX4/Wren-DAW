//! Min/max overviews so waveforms draw quickly at any zoom level.

use crate::AudioData;

const BASE_BUCKET: usize = 64;
/// Coarser for audio kept on disk, whose overview would otherwise be large.
const DISK_BUCKET: usize = 256;
const LEVEL_FACTOR: usize = 4;

struct Level {
    bucket: usize,
    /// Per channel, one `(min, max)` per bucket.
    channels: Vec<Vec<(f32, f32)>>,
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
    channels: Vec<Vec<(f32, f32)>>,
    /// The bucket being filled, and how many frames it has.
    part: Vec<(f32, f32)>,
    filled: usize,
}

impl PeaksBuilder {
    pub(crate) fn for_disk(channels: usize) -> Self {
        Self::new(channels, DISK_BUCKET)
    }

    fn new(channels: usize, bucket: usize) -> Self {
        Self { bucket, channels: vec![Vec::new(); channels], part: vec![(0.0, 0.0); channels], filled: 0 }
    }

    /// One slice per channel, all of one length.
    pub(crate) fn push(&mut self, audio: &[&[f32]]) {
        let frames = audio[0].len();
        let mut at = 0;
        while at < frames {
            let count = (self.bucket - self.filled).min(frames - at);
            for (part, channel) in self.part.iter_mut().zip(audio) {
                *part = merge(std::iter::once(*part).chain(channel[at..at + count].iter().map(|&s| (s, s))));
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
                    .map(|c| c.chunks(LEVEL_FACTOR).map(|chunk| merge(chunk.iter().copied())).collect())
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
                merge(data[a..b].iter().copied())
            }
            None => audio.extent(channel, start, end),
        }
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

    #[test]
    fn quiet_regions_and_out_of_range_queries_are_safe() {
        let audio = ramp_with_spike();
        let peaks = Peaks::new(&audio);
        let (lo, hi) = peaks.range(&audio, 0, 0.0, 10_000.0);
        assert!(lo == 0.0 && hi < 0.11);
        assert_eq!(peaks.range(&audio, 0, 500_000.0, 600_000.0), (0.0, 0.0));
        let empty = AudioData::new(vec![Vec::new()], 48_000);
        assert_eq!(Peaks::new(&empty).range(&empty, 0, 0.0, 10.0), (0.0, 0.0));
    }
}
