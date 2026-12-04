//! Time-stretching and pitch shift, done ahead of time into a new copy of the
//! audio, which then plays like any other. Uses the Signalsmith Stretch library.

use crate::peaks::PeaksBuilder;
use crate::{AudioData, DiskWriter, MediaError, Peaks, Samples};
use signalsmith_stretch::Stretch;

/// Input frames stretched at a time.
const PIECE: usize = 1 << 15;

/// A copy of `audio` played `speed` times as fast (2 is twice as fast and half
/// as long) and shifted by `semitones`, at the same sample rate. Up to
/// `memory_frames` frames are held in memory; a longer result goes to disk.
/// `keep_going` is asked between pieces: when it says no, the work stops and
/// the result is `None`. Slow: call it off the UI thread.
pub fn stretch(
    audio: &Samples,
    speed: f64,
    semitones: f64,
    memory_frames: usize,
    keep_going: &dyn Fn() -> bool,
) -> Result<Option<(Samples, Peaks)>, MediaError> {
    let speed = if speed.is_finite() && speed > 0.0 { speed } else { 1.0 };
    let channels = audio.channel_count().max(1);
    let rate = audio.sample_rate();
    let frames = audio.frames();
    let out_frames = (frames as f64 / speed).round() as usize;

    let mut stretcher = Stretch::preset_default(channels as u32, rate);
    stretcher.set_transpose_factor_semitones(semitones as f32, None);
    let input_latency = stretcher.input_latency();
    let output_latency = stretcher.output_latency();

    // As the library's own `exact`: start on the first frames, feed the rest
    // with silence after the end, and drop the output's own delay.
    stretcher.seek(read(audio, 0, input_latency, channels)?, speed);
    let mut sink = Sink::new(channels, rate, out_frames, memory_frames);
    let mut skip = output_latency;
    let mut fed = 0;
    let mut out = Vec::new();
    while fed < frames {
        if !keep_going() {
            return Ok(None);
        }
        let count = PIECE.min(frames - fed);
        let input = read(audio, input_latency + fed, count, channels)?;
        let made = (((fed + count) as f64 / speed).round() - (fed as f64 / speed).round()) as usize;
        out.clear();
        out.resize(made * channels, 0.0);
        stretcher.process(&input, &mut out);
        sink.push(&out, &mut skip)?;
        fed += count;
    }
    out.clear();
    out.resize(output_latency * channels, 0.0);
    stretcher.flush(&mut out);
    sink.push(&out, &mut skip)?;
    sink.finish().map(Some)
}

/// `count` interleaved frames from `start`; silence past the end.
fn read(audio: &Samples, start: usize, count: usize, channels: usize) -> Result<Vec<f32>, MediaError> {
    let mut out = vec![0.0; count * channels];
    match audio {
        Samples::Memory(data) => {
            for c in 0..channels {
                let source = data.channel(c);
                let have = source.len().saturating_sub(start).min(count);
                for i in 0..have {
                    out[i * channels + c] = source[start + i];
                }
            }
        }
        Samples::Disk(disk) => {
            let (mut left, mut right) = (vec![0.0; count], vec![0.0; count]);
            disk.read(start, &mut left, &mut right).map_err(MediaError::Cache)?;
            for i in 0..count {
                out[i * channels] = left[i];
                if channels > 1 {
                    out[i * channels + 1] = right[i];
                }
            }
        }
    }
    Ok(out)
}

/// Where the stretched audio goes: memory, until it is too long for that.
struct Sink {
    channels: usize,
    rate: u32,
    /// The length the result must have.
    wanted: usize,
    memory_frames: usize,
    held: Vec<Vec<f32>>,
    disk: Option<(DiskWriter, PeaksBuilder)>,
    written: usize,
}

impl Sink {
    fn new(channels: usize, rate: u32, wanted: usize, memory_frames: usize) -> Self {
        let held = vec![Vec::with_capacity(wanted.min(memory_frames)); channels];
        Self { channels, rate, wanted, memory_frames, held, disk: None, written: 0 }
    }

    /// Takes interleaved frames, after leaving out the first `skip`.
    fn push(&mut self, interleaved: &[f32], skip: &mut usize) -> Result<(), MediaError> {
        let frames = interleaved.len() / self.channels;
        let dropped = (*skip).min(frames);
        *skip -= dropped;
        let take = (frames - dropped).min(self.wanted - self.written);
        if take == 0 {
            return Ok(());
        }
        let mut piece = vec![Vec::with_capacity(take); self.channels];
        for i in dropped..dropped + take {
            for (c, channel) in piece.iter_mut().enumerate() {
                channel.push(interleaved[i * self.channels + c]);
            }
        }
        self.written += take;
        self.write(piece)
    }

    fn write(&mut self, piece: Vec<Vec<f32>>) -> Result<(), MediaError> {
        if self.disk.is_none() && self.held[0].len() + piece[0].len() > self.memory_frames {
            let writer = DiskWriter::new(self.channels, self.rate).map_err(MediaError::Cache)?;
            let mut disk = (writer, PeaksBuilder::for_disk(self.channels));
            let so_far = std::mem::take(&mut self.held);
            if !so_far[0].is_empty() {
                disk.1.push(&so_far.iter().map(Vec::as_slice).collect::<Vec<_>>());
                disk.0.push(&so_far).map_err(MediaError::Cache)?;
            }
            self.disk = Some(disk);
        }
        match &mut self.disk {
            Some((writer, peaks)) => {
                peaks.push(&piece.iter().map(Vec::as_slice).collect::<Vec<_>>());
                writer.push(&piece).map_err(MediaError::Cache)
            }
            None => {
                for (held, more) in self.held.iter_mut().zip(piece) {
                    held.extend(more);
                }
                Ok(())
            }
        }
    }

    fn finish(mut self) -> Result<(Samples, Peaks), MediaError> {
        // A result shorter than the library's delay comes out short.
        if self.written < self.wanted {
            let rest = self.wanted - self.written;
            self.written = self.wanted;
            self.write(vec![vec![0.0; rest]; self.channels])?;
        }
        match self.disk {
            Some((writer, peaks)) => Ok((Samples::Disk(writer.finish().map_err(MediaError::Cache)?), peaks.finish())),
            None => {
                let audio = AudioData::new(self.held, self.rate);
                let peaks = Peaks::new(&audio);
                Ok((Samples::Memory(audio), peaks))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn sine(hz: f64, seconds: f64) -> AudioData {
        let frames = (seconds * f64::from(RATE)) as usize;
        let wave = (0..frames).map(|i| (0.5 * (std::f64::consts::TAU * hz * i as f64 / f64::from(RATE)).sin()) as f32);
        AudioData::new(vec![wave.collect()], RATE)
    }

    /// Cycles per second, counted from upward zero crossings in the middle.
    fn pitch(samples: &[f32]) -> f64 {
        let middle = &samples[samples.len() / 4..samples.len() * 3 / 4];
        let ups = middle.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f64 / (middle.len() as f64 / f64::from(RATE))
    }

    fn level(samples: &[f32]) -> f32 {
        let middle = &samples[samples.len() / 4..samples.len() * 3 / 4];
        (middle.iter().map(|s| s * s).sum::<f32>() / middle.len() as f32).sqrt()
    }

    fn memory(samples: &Samples) -> &AudioData {
        samples.memory().expect("held in memory")
    }

    #[test]
    fn slower_and_faster_keep_the_pitch_and_change_the_length() {
        let source = Samples::Memory(sine(440.0, 2.0));
        for speed in [0.5, 0.8, 1.25, 2.0] {
            let (out, _) = stretch(&source, speed, 0.0, usize::MAX, &|| true).unwrap().unwrap();
            let out = memory(&out);
            assert_eq!(out.frames(), (2.0 * f64::from(RATE) / speed).round() as usize, "speed {speed}");
            assert!((pitch(out.left()) - 440.0).abs() < 5.0, "speed {speed}: {} Hz", pitch(out.left()));
            assert!((level(out.left()) - 0.354).abs() < 0.07, "speed {speed}: level {}", level(out.left()));
        }
    }

    #[test]
    fn pitch_moves_by_semitones_without_changing_the_length() {
        let source = Samples::Memory(sine(440.0, 2.0));
        let (out, _) = stretch(&source, 1.0, 12.0, usize::MAX, &|| true).unwrap().unwrap();
        let out = memory(&out);
        assert_eq!(out.frames(), 2 * RATE as usize);
        assert!((pitch(out.left()) - 880.0).abs() < 10.0, "{} Hz", pitch(out.left()));
        let (out, _) = stretch(&source, 1.0, -7.0, usize::MAX, &|| true).unwrap().unwrap();
        let expected = 440.0 * 2_f64.powf(-7.0 / 12.0);
        assert!((pitch(memory(&out).left()) - expected).abs() < 5.0);
    }

    #[test]
    fn the_sound_stays_in_time_with_the_original() {
        // A click a quarter of the way in lands a quarter of the way into the
        // stretched copy, not later by the library's delay.
        let mut click = vec![0.0_f32; RATE as usize * 2];
        for s in &mut click[RATE as usize / 2..RATE as usize / 2 + 480] {
            *s = 0.8;
        }
        let source = Samples::Memory(AudioData::new(vec![click], RATE));
        let (out, _) = stretch(&source, 0.5, 0.0, usize::MAX, &|| true).unwrap().unwrap();
        let out = memory(&out).left();
        let loudest = out.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        let expected = RATE as usize; // half a second in, at half speed
        assert!(loudest.abs_diff(expected) < 2000, "click at {loudest}, expected about {expected}");
    }

    #[test]
    fn long_results_go_to_disk_with_the_same_sound() {
        let source = Samples::Memory(sine(220.0, 1.0));
        let (held, _) = stretch(&source, 0.75, 0.0, usize::MAX, &|| true).unwrap().unwrap();
        let (spilled, _) = stretch(&source, 0.75, 0.0, 10_000, &|| true).unwrap().unwrap();
        let Samples::Disk(disk) = &spilled else { panic!("expected a working copy on disk") };
        let held = memory(&held);
        assert_eq!(disk.frames(), held.frames());
        let (mut left, mut right) = (vec![0.0; held.frames()], vec![0.0; held.frames()]);
        disk.read(0, &mut left, &mut right).unwrap();
        assert_eq!(left, held.left());
    }

    #[test]
    fn stopping_gives_nothing() {
        let source = Samples::Memory(sine(220.0, 3.0));
        assert!(stretch(&source, 0.5, 0.0, usize::MAX, &|| false).unwrap().is_none());
    }
}
