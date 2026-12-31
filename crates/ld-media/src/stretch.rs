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
    stretch_part(audio, 0..audio.frames(), speed, semitones, memory_frames, keep_going)
}

/// [`stretch`] of only the frames in `part`. The result starts at the first of
/// them. The sound just past the end of `part` is still heard by the library
/// (it looks ahead a little), so the end is not cut dry.
pub fn stretch_part(
    audio: &Samples,
    part: std::ops::Range<usize>,
    speed: f64,
    semitones: f64,
    memory_frames: usize,
    keep_going: &dyn Fn() -> bool,
) -> Result<Option<(Samples, Peaks)>, MediaError> {
    let speed = if speed.is_finite() && speed > 0.0 { speed } else { 1.0 };
    let pieces = Pieces { starts: &[0], speeds: &[speed] };
    stretch_pieces(audio, part, pieces, semitones, memory_frames, keep_going)
}

/// Where the speed of a copy changes: from input frame `starts[i]` of the
/// part on (the first is 0), it plays `speeds[i]` times as fast.
#[derive(Clone, Copy, Debug)]
pub struct Pieces<'a> {
    pub starts: &'a [usize],
    pub speeds: &'a [f64],
}

impl Pieces<'_> {
    /// The output frame that input frame `frame` of the part becomes.
    fn out_at(&self, frame: usize) -> f64 {
        let mut out = 0.0;
        for (i, (&start, &speed)) in self.starts.iter().zip(self.speeds).enumerate() {
            let end = self.starts.get(i + 1).copied().unwrap_or(usize::MAX).min(frame);
            if end > start {
                out += (end - start) as f64 / speed;
            }
        }
        out
    }

    /// The first input frame after `frame` where the speed changes.
    fn next_change(&self, frame: usize) -> usize {
        self.starts.iter().copied().find(|&s| s > frame).unwrap_or(usize::MAX)
    }
}

/// [`stretch_part`] with a speed that changes along the way, as stretch
/// markers make it.
pub fn stretch_pieces(
    audio: &Samples,
    part: std::ops::Range<usize>,
    pieces: Pieces,
    semitones: f64,
    memory_frames: usize,
    keep_going: &dyn Fn() -> bool,
) -> Result<Option<(Samples, Peaks)>, MediaError> {
    let speed = pieces.speeds.first().copied().filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0);
    let channels = audio.channel_count().max(1);
    let rate = audio.sample_rate();
    let base = part.start.min(audio.frames());
    let frames = part.end.min(audio.frames()).saturating_sub(base);
    // One piece keeps the sums a copy has always been made with.
    let one = pieces.starts.len() == 1;
    let out_at = |frame: usize| if one { frame as f64 / speed } else { pieces.out_at(frame) };
    let out_frames = out_at(frames).round() as usize;

    let mut stretcher = Stretch::preset_default(channels as u32, rate);
    stretcher.set_transpose_factor_semitones(semitones as f32, None);
    let input_latency = stretcher.input_latency();
    let output_latency = stretcher.output_latency();

    // As the library's own `exact`: start on the first frames, feed the rest
    // with silence after the end, and drop the output's own delay.
    stretcher.seek(read(audio, base, input_latency, channels)?, speed);
    let mut sink = Sink::new(channels, rate, out_frames, memory_frames);
    let mut skip = output_latency;
    let mut fed = 0;
    let mut out = Vec::new();
    while fed < frames {
        if !keep_going() {
            return Ok(None);
        }
        let count = PIECE.min(frames - fed).min(pieces.next_change(fed) - fed);
        let input = read(audio, base + input_latency + fed, count, channels)?;
        let made = (out_at(fed + count).round() - out_at(fed).round()) as usize;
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
    fn a_plucked_note_slowed_to_seventy_percent_stays_clean() {
        // A string at G3 with its harmonics, dying away: pitch kept, the same
        // loudness, and no clicks or steps added.
        let hz = 196.0;
        let frames = 3 * RATE as usize;
        let wave: Vec<f32> = (0..frames)
            .map(|i| {
                let t = i as f64 / f64::from(RATE);
                let sum: f64 = (1..=6).map(|k| (std::f64::consts::TAU * hz * f64::from(k) * t).sin() / f64::from(k)).sum();
                (0.35 * sum * (-t * 1.2).exp()) as f32
            })
            .collect();
        let jump = |s: &[f32]| s.windows(2).fold(0.0_f32, |m, w| m.max((w[1] - w[0]).abs()));
        let source = Samples::Memory(AudioData::new(vec![wave.clone()], RATE));
        let (out, _) = stretch(&source, 0.7, 0.0, usize::MAX, &|| true).unwrap().unwrap();
        let out = memory(&out).left();
        assert_eq!(out.len(), (frames as f64 / 0.7).round() as usize);
        // How much of the middle second is at a given pitch. Counting zero
        // crossings would be fooled by the harmonics changing their phase.
        let strength = |at: f64| {
            let middle = &out[out.len() / 4..out.len() / 4 + RATE as usize];
            let (mut re, mut im) = (0.0_f64, 0.0_f64);
            for (i, s) in middle.iter().enumerate() {
                let phase = std::f64::consts::TAU * at * i as f64 / f64::from(RATE);
                re += f64::from(*s) * phase.cos();
                im += f64::from(*s) * phase.sin();
            }
            (re * re + im * im).sqrt()
        };
        let (right, below, above) = (strength(hz), strength(hz * 0.97), strength(hz * 1.03));
        assert!(right > below * 8.0 && right > above * 8.0, "pitch moved: {right} at {hz} Hz, {below} below, {above} above");
        // The first second of the original, and the same sound in the copy.
        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        let same_sound = &out[..(f64::from(RATE) / 0.7) as usize];
        assert!((rms(same_sound) / rms(&wave[..RATE as usize]) - 1.0).abs() < 0.15, "level {} against {}", rms(same_sound), rms(&wave[..RATE as usize]));        assert!(jump(out) <= jump(&wave) * 1.3, "a step of {} where the original has {}", jump(out), jump(&wave));
        assert!(out.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn only_the_asked_for_part_is_stretched() {
        // One second of 440 Hz, then two of 880 Hz.
        let mut wave = sine(440.0, 1.0).left().to_vec();
        wave.extend(sine(880.0, 2.0).left());
        let source = Samples::Memory(AudioData::new(vec![wave], RATE));
        let part = RATE as usize..RATE as usize * 3;
        let (out, _) = stretch_part(&source, part, 0.5, 0.0, usize::MAX, &|| true).unwrap().unwrap();
        let out = memory(&out);
        assert_eq!(out.frames(), 4 * RATE as usize, "two seconds at half speed");
        assert!((pitch(out.left()) - 880.0).abs() < 8.0, "{} Hz", pitch(out.left()));
        // The very start is the part's own start, not the earlier tone.
        let head = &out.left()[2000..8000];
        let ups = head.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((ups as f64 / (6000.0 / f64::from(RATE)) - 880.0).abs() < 90.0, "start heard at {ups} cycles in 6000 frames");

        // Asking for more than there is, or nothing, is safe.
        let (past, _) = stretch_part(&source, RATE as usize * 2..RATE as usize * 9, 1.0, 0.0, usize::MAX, &|| true).unwrap().unwrap();
        assert_eq!(memory(&past).frames(), RATE as usize);
        let (none, _) = stretch_part(&source, 10 * RATE as usize..20 * RATE as usize, 1.0, 0.0, usize::MAX, &|| true).unwrap().unwrap();
        assert_eq!(memory(&none).frames(), 0);
    }

    #[test]
    fn stopping_gives_nothing() {
        let source = Samples::Memory(sine(220.0, 3.0));
        assert!(stretch(&source, 0.5, 0.0, usize::MAX, &|| false).unwrap().is_none());
    }
}
