//! Opening a file for playback: in memory if it is short, and as a working copy
//! on disk if it is long, so that its length does not decide how much memory
//! it takes.

use crate::decode::decode_pieces;
use crate::peaks::PeaksBuilder;
use crate::resample::StreamResampler;
use crate::{AudioData, DiskAudio, DiskWriter, Extent, MediaError, Peaks, resample};
use std::path::Path;

/// Source frames converted and written at a time.
const PIECE: usize = 1 << 18;

/// Audio ready to be played at one sample rate.
pub enum Samples {
    Memory(AudioData),
    Disk(DiskAudio),
}

impl Samples {
    pub fn frames(&self) -> usize {
        match self {
            Samples::Memory(audio) => audio.frames(),
            Samples::Disk(audio) => audio.frames(),
        }
    }

    pub fn channel_count(&self) -> usize {
        match self {
            Samples::Memory(audio) => audio.channel_count(),
            Samples::Disk(audio) => audio.channel_count(),
        }
    }

    pub fn sample_rate(&self) -> u32 {
        match self {
            Samples::Memory(audio) => audio.sample_rate(),
            Samples::Disk(audio) => audio.sample_rate(),
        }
    }

    /// The audio itself, if it is held in memory.
    pub fn memory(&self) -> Option<&AudioData> {
        match self {
            Samples::Memory(audio) => Some(audio),
            Samples::Disk(_) => None,
        }
    }
}

impl Extent for Samples {
    fn frames(&self) -> usize {
        Samples::frames(self)
    }

    fn extent(&self, channel: usize, start: usize, end: usize) -> (f32, f32) {
        match self {
            Samples::Memory(audio) => audio.extent(channel, start, end),
            Samples::Disk(audio) => audio.extent(channel, start, end),
        }
    }
}

/// A file opened by [`open`].
pub struct Opened {
    /// At the rate asked for.
    pub audio: Samples,
    pub peaks: Peaks,
    /// The file's own rate, length, and number of channels. Only one or two
    /// channels are kept.
    pub source_rate: u32,
    pub source_frames: u64,
    pub file_channels: u16,
}

/// The working copy of a long file while it is being made.
struct Spill {
    resampler: Option<StreamResampler>,
    writer: DiskWriter,
    peaks: PeaksBuilder,
    /// Source audio not yet converted.
    waiting: Vec<Vec<f32>>,
}

impl Spill {
    fn new(channels: usize, from: u32, to: u32) -> Result<Self, MediaError> {
        Ok(Self {
            resampler: (from != to).then(|| StreamResampler::new(from, to, channels)),
            writer: DiskWriter::new(channels, to).map_err(MediaError::Cache)?,
            peaks: PeaksBuilder::for_disk(channels),
            waiting: vec![Vec::new(); channels],
        })
    }

    fn take(&mut self, source: &[&[f32]]) -> Result<(), MediaError> {
        let mut at = 0;
        while at < source[0].len() {
            let count = (PIECE - self.waiting[0].len()).min(source[0].len() - at);
            for (waiting, channel) in self.waiting.iter_mut().zip(source) {
                waiting.extend_from_slice(&channel[at..at + count]);
            }
            at += count;
            if self.waiting[0].len() == PIECE {
                self.convert()?;
            }
        }
        Ok(())
    }

    fn convert(&mut self) -> Result<(), MediaError> {
        let ready = match &mut self.resampler {
            Some(resampler) => resampler.push(&self.waiting),
            None => self.waiting.clone(),
        };
        self.waiting.iter_mut().for_each(Vec::clear);
        self.write(&ready)
    }

    fn write(&mut self, audio: &[Vec<f32>]) -> Result<(), MediaError> {
        self.peaks.push(&audio.iter().map(Vec::as_slice).collect::<Vec<_>>());
        self.writer.push(audio).map_err(MediaError::Cache)
    }

    fn finish(mut self) -> Result<(DiskAudio, Peaks), MediaError> {
        self.convert()?;
        if let Some(resampler) = self.resampler.take() {
            let rest = resampler.finish();
            self.write(&rest)?;
        }
        Ok((self.writer.finish().map_err(MediaError::Cache)?, self.peaks.finish()))
    }
}

/// Decodes `path` and converts it to `rate`. Up to `memory_frames` frames at
/// that rate are held in memory; a longer file goes to disk instead, with
/// exactly the same samples. `mix_down` is as for
/// [`decode_channels`](crate::decode_channels). Slow for long files.
pub fn open(path: &Path, rate: u32, mix_down: bool, memory_frames: usize) -> Result<Opened, MediaError> {
    let rate = rate.max(1);
    let mut held: Vec<Vec<f32>> = Vec::new();
    let mut spill: Option<Spill> = None;
    let mut source_frames = 0_u64;
    let (source_rate, file_channels) = decode_pieces(path, mix_down, &mut |piece, source_rate| {
        source_frames += piece[0].len() as u64;
        if let Some(spill) = &mut spill {
            return spill.take(&piece.iter().map(Vec::as_slice).collect::<Vec<_>>());
        }
        held.resize(piece.len(), Vec::new());
        for (held, more) in held.iter_mut().zip(piece) {
            held.extend_from_slice(more);
        }
        if held[0].len() as f64 * f64::from(rate) / f64::from(source_rate) > memory_frames as f64 {
            let mut long = Spill::new(held.len(), source_rate, rate)?;
            let so_far = std::mem::take(&mut held);
            long.take(&so_far.iter().map(Vec::as_slice).collect::<Vec<_>>())?;
            spill = Some(long);
        }
        Ok(())
    })?;
    let (audio, peaks) = match spill {
        Some(spill) => {
            let (audio, peaks) = spill.finish()?;
            (Samples::Disk(audio), peaks)
        }
        None => {
            let source = AudioData::new(held, source_rate);
            let audio = if source_rate == rate { source } else { resample(&source, rate) };
            let peaks = Peaks::new(&audio);
            (Samples::Memory(audio), peaks)
        }
    };
    Ok(Opened { audio, peaks, source_rate, source_frames, file_channels })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use crate::{WavFormat, write_wav};

    fn tone(frames: usize, step: f32) -> Vec<f32> {
        (0..frames).map(|i| (i as f32 * step).sin() * 0.5).collect()
    }

    fn all_of(disk: &DiskAudio) -> (Vec<f32>, Vec<f32>) {
        let (mut left, mut right) = (vec![0.0; disk.frames()], vec![0.0; disk.frames()]);
        disk.read(0, &mut left, &mut right).unwrap();
        (left, right)
    }

    #[test]
    fn a_long_file_goes_to_disk_with_the_same_samples() {
        let dir = TempDir::new();
        let path = dir.0.join("long.wav");
        // Long enough to be converted in more than one piece.
        let frames = PIECE + 40_000;
        let source = AudioData::new(vec![tone(frames, 0.01), tone(frames, 0.037)], 44_100);
        write_wav(&path, &source, WavFormat::Float32).unwrap();
        for rate in [44_100, 48_000] {
            let short = open(&path, rate, false, usize::MAX).unwrap();
            let long = open(&path, rate, false, 10_000).unwrap();
            let (Samples::Memory(memory), Samples::Disk(disk)) = (&short.audio, &long.audio) else {
                panic!("one of each was expected at {rate}")
            };
            assert_eq!((disk.sample_rate(), disk.channel_count(), disk.frames()), (rate, 2, memory.frames()));
            let (left, right) = all_of(disk);
            assert!(left == memory.left() && right == memory.right(), "the samples differ at {rate}");
            assert_eq!((long.source_rate, long.source_frames, long.file_channels), (44_100, frames as u64, 2));
            assert_eq!(long.peaks.range(disk, 0, 0.0, 1.0e9), short.peaks.range(memory, 0, 0.0, 1.0e9));
            // Close up, where the samples themselves are drawn.
            assert_eq!(long.peaks.range(disk, 1, 5_000.0, 5_040.0), short.peaks.range(memory, 1, 5_000.0, 5_040.0));
            assert_eq!(long.peaks.range(disk, 1, 5_000.0, 5_200.0), memory.extent(1, 5_000, 5_200));
        }
    }

    #[test]
    fn the_limit_is_in_frames_at_the_rate_asked_for() {
        let dir = TempDir::new();
        let path = dir.0.join("a.wav");
        write_wav(&path, &AudioData::new(vec![tone(10_000, 0.01)], 24_000), WavFormat::Float32).unwrap();
        let held = |rate, limit| open(&path, rate, false, limit).unwrap().audio.memory().is_some();
        assert!(held(24_000, 10_000));
        assert!(!held(24_000, 9_999));
        assert!(held(48_000, 20_000));
        assert!(!held(48_000, 19_999));
    }

    #[test]
    fn broken_files_are_errors() {
        let dir = TempDir::new();
        let path = dir.0.join("a.wav");
        std::fs::write(&path, b"not audio").unwrap();
        assert!(open(&path, 48_000, false, 100).is_err());
        assert!(matches!(open(&dir.0.join("missing.wav"), 48_000, false, 100), Err(MediaError::Io(_))));
    }
}
