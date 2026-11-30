//! Min/max overviews so waveforms draw quickly at any zoom level.

use crate::AudioData;

const BASE_BUCKET: usize = 64;
const LEVEL_FACTOR: usize = 4;

struct Level {
    bucket: usize,
    /// Per channel, one `(min, max)` per bucket.
    channels: Vec<Vec<(f32, f32)>>,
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
        let first = Level {
            bucket: BASE_BUCKET,
            channels: (0..audio.channel_count())
                .map(|c| {
                    audio
                        .channel(c)
                        .chunks(BASE_BUCKET)
                        .map(|chunk| merge(chunk.iter().map(|&s| (s, s))))
                        .collect()
                })
                .collect(),
        };
        let mut levels = vec![first];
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

    /// The lowest and highest value of one channel between two frame positions,
    /// always including zero. `audio` must be the data the overview came from.
    pub fn range(&self, audio: &AudioData, channel: usize, start: f64, end: f64) -> (f32, f32) {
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
            None => merge(audio.channel(channel)[start..end].iter().map(|&s| (s, s))),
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
