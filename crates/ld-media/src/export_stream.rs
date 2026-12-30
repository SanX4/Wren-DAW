//! Writing a mix to a file as it is made, so that the whole of it is never held
//! in memory. The file is the same as [`write                let (mut l, mut r) = (vec![0; left.len()], vec![0; left.len()]);audio`](crate::write_audio) makes
//! of the same sound, and like it replaces `path` only once it is complete: a
//! writer that is dropped, or that fails, leaves the old file alone and removes
//! what it made.

use crate::export::{ExportFormat, Layout};
use crate::resample::StreamResampler;
use crate::wav::{Dither, WRITE_BYTES, WavFormat, append_samples, empty_header, sample_width, to_integer};
use crate::{MediaError, flac};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// What a finished export came to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Written {
    /// Frames in the file.
    pub frames: u64,
    /// The loudest sample, before it was cut to fit the file's format.
    pub peak: f32,
}

enum Target {
    Wav { file: std::io::BufWriter<std::fs::File>, format: WavFormat, header: Vec<u8>, bytes: Vec<u8>, data: u64, limit: u64 },
    Flac { stream: flac::Stream, bits: u16 },
    #[cfg(windows)]
    Mp3 { stream: crate::windows_encoder::Stream },
}

/// A stereo file being written. Samples go in with [`push`](Self::push), at
/// the rate given to [`create`](Self::create), and are converted to the
/// file's rate on the way.
pub struct ExportWriter {
    path: PathBuf,
    temp: PathBuf,
    target: Option<Target>,
    resampler: Option<StreamResampler>,
    dither: Dither,
    format: ExportFormat,
    peak: f32,
    frames: u64,
}

impl ExportWriter {
    /// Starts a file for sound at `input_rate`, which will be written at
    /// `output_rate`: a rate [`ExportFormat::sample_rate_for`] allows.
    pub fn create(path: &Path, format: ExportFormat, input_rate: u32, output_rate: u32) -> Result<Self, MediaError> {
        if format.sample_rate_for(output_rate) != output_rate {
            return Err(MediaError::Write(format!("{} cannot be {output_rate} Hz", format.label())));
        }
        let mut temp = path.as_os_str().to_owned();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        let layout = |bits| Layout { channels: 2, sample_rate: output_rate, bits };
        let target = match format {
            ExportFormat::Wav(wav) => {
                let header = empty_header(wav.spec(2, output_rate))?;
                let limit = u64::from(u32::MAX) - (header.len() as u64 - 8);
                let mut file = std::io::BufWriter::with_capacity(WRITE_BYTES, std::fs::File::create(&temp)?);
                file.write_all(&header)?;
                Target::Wav { file, format: wav, header, bytes: Vec::new(), data: 0, limit }
            }
            ExportFormat::Flac { bits } if bits != 16 && bits != 24 => {
                return Err(MediaError::Write(format!("FLAC is written at 16 or 24 bits, not {bits}")));
            }
            ExportFormat::Flac { bits } => Target::Flac { stream: flac::Stream::create(&temp, 2, output_rate, bits)?, bits },
            ExportFormat::Mp3 { kbps } if !crate::MP3_BIT_RATES.contains(&kbps) => {
                return Err(MediaError::Write(format!("MP3 is not offered at {kbps} kbps")));
            }
            #[cfg(windows)]
            ExportFormat::Mp3 { .. } => Target::Mp3 { stream: crate::windows_encoder::Stream::start(&temp, layout(16), format)? },
            #[cfg(not(windows))]
            ExportFormat::Mp3 { .. } => {
                let _ = layout;
                return Err(MediaError::Write(format!("{} can only be written on Windows", format.label())));
            }
        };
        let resampler = (input_rate != output_rate).then(|| StreamResampler::new(input_rate, output_rate, 2));
        Ok(Self {
            path: path.to_path_buf(),
            temp,
            target: Some(target),
            resampler,
            dither: Dither::new(),
            format,
            peak: 0.0,
            frames: 0,
        })
    }

    /// Adds sound. The channels are as long as each other.
    pub fn push(&mut self, left: &[f32], right: &[f32]) -> Result<(), MediaError> {
        debug_assert_eq!(left.len(), right.len());
        match &mut self.resampler {
            Some(resampler) => {
                let made = resampler.push(&[left.to_vec(), right.to_vec()]);
                self.take(&made[0], &made[1])
            }
            None => self.take(left, right),
        }
    }

    /// Sound at the file's rate.
    fn take(&mut self, left: &[f32], right: &[f32]) -> Result<(), MediaError> {
        if left.is_empty() {
            return Ok(());
        }
        self.peak = left.iter().chain(right).fold(self.peak, |peak, s| peak.max(s.abs()));
        self.frames += left.len() as u64;
        let dither = &mut self.dither;
        match self.target.as_mut().expect("a writer that is not finished has a target") {
            Target::Wav { file, format, bytes, data, limit, .. } => {
                bytes.clear();
                append_samples(bytes, *format, &[left, right], 0..left.len(), dither);
                *data += bytes.len() as u64;
                if *data > *limit {
                    return Err(MediaError::Write(too_long(*format)));
                }
                file.write_all(bytes)?;
            }
            Target::Flac { stream, bits } => {
                let integers = |samples: &[f32]| samples.iter().map(|_| 0).collect::<Vec<i32>>();
                let (mut l, mut r) = (integers(left), integers(right));
                // Frame by frame, left first, as the dither runs through them.
                for (i, (a, b)) in left.iter().zip(right).enumerate() {
                    l[i] = to_integer(*a, *bits, dither);
                    r[i] = to_integer(*b, *bits, dither);
                }
                stream.push(&[l, r])?;
            }
            #[cfg(windows)]
            Target::Mp3 { stream } => {
                let mut bytes = Vec::with_capacity(left.len() * 4);
                for (a, b) in left.iter().zip(right) {
                    bytes.extend_from_slice(&(to_integer(*a, 16, dither) as i16).to_le_bytes());
                    bytes.extend_from_slice(&(to_integer(*b, 16, dither) as i16).to_le_bytes());
                }
                stream.push(&bytes)?;
            }
        }
        Ok(())
    }

    /// Completes the file and puts it at the path. If that fails, the old file
    /// is still there.
    pub fn finish(mut self) -> Result<Written, MediaError> {
        if let Some(resampler) = self.resampler.take() {
            let rest = resampler.finish();
            self.take(&rest[0], &rest[1])?;
        }
        let empty_is_refused = !matches!(self.format, ExportFormat::Wav(_)) && self.frames == 0;
        if empty_is_refused {
            return Err(MediaError::Write("there is no audio to write".into()));
        }
        match self.target.take().expect("a writer that is not finished has a target") {
            Target::Wav { mut file, header, data, .. } => {
                let end = header.len() as u64;
                file.seek(SeekFrom::Start(4))?;
                file.write_all(&u32::try_from(end - 8 + data).map_err(|_| MediaError::Write("the file is larger than 4 GB".into()))?.to_le_bytes())?;
                file.seek(SeekFrom::Start(end - 4))?;
                file.write_all(&(data as u32).to_le_bytes())?;
                file.flush()?;
            }
            Target::Flac { stream, .. } => stream.finish()?,
            #[cfg(windows)]
            Target::Mp3 { stream } => stream.finish()?,
        }
        std::fs::rename(&self.temp, &self.path)?;
        Ok(Written { frames: self.frames, peak: self.peak })
    }
}

impl Drop for ExportWriter {
    fn drop(&mut self) {
        // Closed first, as Windows will not remove a file that is open. After
        // a finished file has been renamed there is nothing to remove.
        self.target = None;
        let _ = std::fs::remove_file(&self.temp);
    }
}

fn too_long(format: WavFormat) -> String {
    format!(
        "A WAV file cannot be larger than 4 GB, and this one would be, at {}. Export FLAC or MP3 instead, or a shorter range",
        format.label()
    )
}

impl ExportFormat {
    /// Says at once if a file of `seconds` could not be written in this
    /// format at `rate`: a WAV file is at most 4 GB, which is about 3.1 hours
    /// of 32-bit float stereo at 48 kHz. Other formats have no such limit.
    pub fn check_length(self, rate: u32, seconds: f64) -> Result<(), String> {
        let ExportFormat::Wav(wav) = self else { return Ok(()) };
        let per_second = f64::from(rate.max(1)) * 2.0 * sample_width(wav) as f64;
        let longest = f64::from(u32::MAX) / per_second;
        if seconds <= longest {
            return Ok(());
        }
        Err(format!(
            "A WAV file cannot be larger than 4 GB, which is about {:.1} hours of {} at {rate} Hz, and this is {:.1} hours. \
             Export FLAC or MP3 instead, or a shorter range",
            longest / 3600.0,
            wav.label(),
            seconds / 3600.0
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use crate::{AudioData, resample, write_audio};

    /// Two tones and some noise, so that dither, prediction and the encoders
    /// all have something to do.
    fn signal(rate: u32, frames: usize) -> AudioData {
        let mut seed = 7_u32;
        let mut noise = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 - 0.5
        };
        let tone = |hz: f32, level: f32, noise: &mut dyn FnMut() -> f32| -> Vec<f32> {
            (0..frames).map(|i| level * (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() + 0.02 * noise()).collect()
        };
        let (l, r) = (tone(220.0, 0.6, &mut noise), tone(1000.0, 1.3, &mut noise));
        AudioData::new(vec![l, r], rate)
    }

    /// Pieces of every awkward size.
    fn written_in_pieces(path: &Path, audio: &AudioData, format: ExportFormat, to: u32) -> Written {
        let mut writer = ExportWriter::create(path, format, audio.sample_rate(), to).unwrap();
        let mut at = 0;
        for size in [1, 4_096, 7, 12_000, 333, 100_000].iter().cycle() {
            let end = (at + size).min(audio.frames());
            writer.push(&audio.left()[at..end], &audio.right()[at..end]).unwrap();
            at = end;
            if at == audio.frames() {
                break;
            }
        }
        writer.finish().unwrap()
    }

    #[test]
    fn the_file_is_the_same_as_when_the_whole_mix_is_written_at_once() {
        let dir = TempDir::new();
        let mut formats = vec![
            ExportFormat::Wav(WavFormat::Pcm16),
            ExportFormat::Wav(WavFormat::Pcm24),
            ExportFormat::Wav(WavFormat::Float32),
            ExportFormat::Flac { bits: 16 },
            ExportFormat::Flac { bits: 24 },
        ];
        #[cfg(windows)]
        formats.push(ExportFormat::Mp3 { kbps: 192 });
        // Long enough for several batches of FLAC frames, and not a whole number of frames.
        let audio = signal(44_100, 6 * 64 * 4096 + 1_234);
        for format in formats {
            for rate in [44_100, 48_000] {
                let want = dir.0.join("want");
                let got = dir.0.join("got");
                let converted = if rate == 44_100 { audio.clone() } else { resample(&audio, rate) };
                write_audio(&want, &converted, format).unwrap();
                let done = written_in_pieces(&got, &audio, format, rate);
                assert!(std::fs::read(&want).unwrap() == std::fs::read(&got).unwrap(), "{} at {rate} Hz is not the same file", format.label());
                assert_eq!(done.frames, converted.frames() as u64);
                let peak = (0..2).flat_map(|c| converted.channel(c)).fold(0.0_f32, |m, s| m.max(s.abs()));
                assert_eq!(done.peak, peak);
                assert!(!dir.0.join("got.tmp").exists());
            }
        }
    }

    #[test]
    fn a_short_file_and_a_silent_one_are_the_same_too() {
        let dir = TempDir::new();
        for frames in [1, 31, 4096, 4097] {
            for silent in [false, true] {
                let mut audio = signal(48_000, frames);
                if silent {
                    audio = AudioData::new(vec![vec![0.0; frames]; 2], 48_000);
                }
                for format in [ExportFormat::Wav(WavFormat::Pcm16), ExportFormat::Flac { bits: 16 }, ExportFormat::Flac { bits: 24 }] {
                    write_audio(&dir.0.join("want"), &audio, format).unwrap();
                    written_in_pieces(&dir.0.join("got"), &audio, format, 48_000);
                    assert!(std::fs::read(dir.0.join("want")).unwrap() == std::fs::read(dir.0.join("got")).unwrap(), "{frames} {silent}");
                }
            }
        }
    }

    #[test]
    fn a_writer_that_is_dropped_or_fails_leaves_the_old_file_and_no_other() {
        let dir = TempDir::new();
        let path = dir.0.join("out");
        let audio = signal(48_000, 20_000);
        let formats = [ExportFormat::Wav(WavFormat::Pcm24), ExportFormat::Flac { bits: 24 }];
        for format in formats {
            std::fs::write(&path, b"the old file").unwrap();
            let mut writer = ExportWriter::create(&path, format, 48_000, 48_000).unwrap();
            writer.push(audio.left(), audio.right()).unwrap();
            drop(writer);
            assert_eq!(std::fs::read(&path).unwrap(), b"the old file");
            assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1, "only the old file is left");
        }
        // Nothing at all was written: FLAC refuses, and the old file stays.
        let writer = ExportWriter::create(&path, ExportFormat::Flac { bits: 16 }, 48_000, 48_000).unwrap();
        assert!(writer.finish().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"the old file");
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
        // A rate or a format the file cannot have is refused at the start.
        assert!(ExportWriter::create(&path, ExportFormat::Flac { bits: 20 }, 48_000, 48_000).is_err());
        assert!(ExportWriter::create(&path, ExportFormat::Mp3 { kbps: 100 }, 48_000, 48_000).is_err());
        assert!(ExportWriter::create(&path, ExportFormat::Mp3 { kbps: 192 }, 48_000, 96_000).is_err());
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn a_wav_file_over_4_gb_is_refused_with_a_reason_and_other_formats_are_not() {
        // 32-bit float stereo at 48 kHz is 384 000 bytes a second.
        let wav = ExportFormat::Wav(WavFormat::Float32);
        assert!(wav.check_length(48_000, 3.0 * 3600.0).is_ok());
        let message = wav.check_length(48_000, 4.0 * 3600.0).unwrap_err().to_string();
        assert!(message.contains("4 GB") && message.contains("3.1 hours") && message.contains("FLAC"), "{message}");
        assert!(ExportFormat::Wav(WavFormat::Pcm16).check_length(48_000, 4.0 * 3600.0).is_ok());
        assert!(ExportFormat::Flac { bits: 24 }.check_length(192_000, 40.0 * 3600.0).is_ok());
        assert!(ExportFormat::Mp3 { kbps: 320 }.check_length(48_000, 40.0 * 3600.0).is_ok());
    }

    #[test]
    fn a_wav_that_grows_past_its_limit_stops_and_keeps_the_old_file() {
        let dir = TempDir::new();
        let path = dir.0.join("out.wav");
        std::fs::write(&path, b"old").unwrap();
        let mut writer = ExportWriter::create(&path, ExportFormat::Wav(WavFormat::Pcm16), 48_000, 48_000).unwrap();
        // As if only a little room were left.
        if let Some(Target::Wav { limit, .. }) = &mut writer.target {
            *limit = 4_000;
        }
        let audio = signal(48_000, 900);
        writer.push(audio.left(), audio.right()).unwrap();
        let error = writer.push(audio.left(), audio.right()).unwrap_err().to_string();
        assert!(error.contains("4 GB"), "{error}");
        drop(writer);
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
    }
}
