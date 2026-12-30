use crate::{AudioData, MediaError};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavFormat {
    Pcm16,
    Pcm24,
    Float32,
}

impl WavFormat {
    pub const ALL: [WavFormat; 3] = [WavFormat::Pcm16, WavFormat::Pcm24, WavFormat::Float32];

    pub fn label(self) -> &'static str {
        match self {
            WavFormat::Pcm16 => "16-bit PCM",
            WavFormat::Pcm24 => "24-bit PCM",
            WavFormat::Float32 => "32-bit float",
        }
    }

    pub(crate) fn spec(self, channels: u16, sample_rate: u32) -> hound::WavSpec {
        let (bits, format) = match self {
            WavFormat::Pcm16 => (16, hound::SampleFormat::Int),
            WavFormat::Pcm24 => (24, hound::SampleFormat::Int),
            WavFormat::Float32 => (32, hound::SampleFormat::Float),
        };
        hound::WavSpec { channels, sample_rate, bits_per_sample: bits, sample_format: format }
    }
}

/// Small deterministic generator for dither noise.
pub(crate) struct Dither(u32);

impl Dither {
    pub(crate) fn new() -> Self {
        Dither(0x2545_f491)
    }

    fn uniform(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f64 / u32::MAX as f64) as f32 - 0.5
    }
}

/// A sample as a 16 or 24-bit integer, clipped at full scale. 16-bit is
/// dithered.
pub(crate) fn to_integer(sample: f32, bits: u16, dither: &mut Dither) -> i32 {
    let full = (1_u32 << (bits - 1)) as f32;
    // Triangular dither, one step peak to peak on each side. True silence is
    // left silent.
    let noise = if bits > 16 || sample == 0.0 { 0.0 } else { dither.uniform() + dither.uniform() };
    (sample * full + noise).round().clamp(-full, full - 1.0) as i32
}

/// Writes a WAV file, replacing `path` only once the new file is complete.
/// 16-bit output is dithered. Integer formats clip at full scale.
pub fn write_wav(path: &Path, audio: &AudioData, format: WavFormat) -> Result<(), MediaError> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let result = write_to(&temp, audio, format)
        .and_then(|()| std::fs::rename(&temp, path).map_err(MediaError::from));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// How many bytes of samples are made before they are written.
pub(crate) const WRITE_BYTES: usize = 4 << 20;

/// The header of a WAV file with no samples in it, as `hound` writes it. The
/// data is the last chunk, so its length is the last four bytes.
pub(crate) fn empty_header(spec: hound::WavSpec) -> Result<Vec<u8>, MediaError> {
    let failed = |e: hound::Error| MediaError::Write(e.to_string());
    let mut cursor = std::io::Cursor::new(Vec::new());
    hound::WavWriter::new(&mut cursor, spec).map_err(failed)?.finalize().map_err(failed)?;
    Ok(cursor.into_inner())
}

/// Bytes per sample.
pub(crate) fn sample_width(format: WavFormat) -> usize {
    match format {
        WavFormat::Pcm16 => 2,
        WavFormat::Pcm24 => 3,
        WavFormat::Float32 => 4,
    }
}

/// The samples of `frames` as a WAV file holds them, after `bytes`. Dither
/// carries on from where `dither` was.
pub(crate) fn append_samples(
    bytes: &mut Vec<u8>,
    format: WavFormat,
    sources: &[&[f32]],
    frames: std::ops::Range<usize>,
    dither: &mut Dither,
) {
    match format {
        WavFormat::Float32 => match sources {
            [left, right] => {
                for (l, r) in left[frames.clone()].iter().zip(&right[frames]) {
                    bytes.extend_from_slice(&l.to_le_bytes());
                    bytes.extend_from_slice(&r.to_le_bytes());
                }
            }
            _ => {
                for frame in frames {
                    for source in sources {
                        bytes.extend_from_slice(&source[frame].to_le_bytes());
                    }
                }
            }
        },
        WavFormat::Pcm24 => {
            for frame in frames {
                for source in sources {
                    let value = to_integer(source[frame], 24, dither);
                    bytes.extend_from_slice(&value.to_le_bytes()[..3]);
                }
            }
        }
        WavFormat::Pcm16 => {
            for frame in frames {
                for source in sources {
                    let value = to_integer(source[frame], 16, dither) as i16;
                    bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
    }
}

/// Writes the file in big pieces: the samples are turned into bytes here and
/// handed to the disk a few megabytes at a time, with a header made to fit.
fn write_to(path: &Path, audio: &AudioData, format: WavFormat) -> Result<(), MediaError> {
    use std::io::Write;
    let channels = audio.channel_count();
    let frames = audio.frames();
    let width = match format {
        WavFormat::Pcm16 => 2,
        WavFormat::Pcm24 => 3,
        WavFormat::Float32 => 4,
    };
    let data_bytes = frames * channels * width;
    let mut header = empty_header(format.spec(channels as u16, audio.sample_rate()))?;
    let size = u32::try_from(data_bytes).map_err(|_| MediaError::Write("the file would be larger than 4 GB".into()))?;
    let end = header.len();
    let riff = u32::try_from(end - 8 + data_bytes)
        .map_err(|_| MediaError::Write("the file would be larger than 4 GB".into()))?;
    header[4..8].copy_from_slice(&riff.to_le_bytes());
    header[end - 4..].copy_from_slice(&size.to_le_bytes());

    let mut file = std::fs::File::create(path)?;
    file.write_all(&header)?;
    let mut dither = Dither::new();
    let mut bytes: Vec<u8> = Vec::with_capacity(WRITE_BYTES + channels * width);
    let per_piece = (WRITE_BYTES / (channels.max(1) * width)).max(1);
    let sources: Vec<&[f32]> = (0..channels).map(|c| audio.channel(c)).collect();
    for first in (0..frames).step_by(per_piece) {
        let last = (first + per_piece).min(frames);
        bytes.clear();
        append_samples(&mut bytes, format, &sources, first..last, &mut dither);
        file.write_all(&bytes)?;
    }
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode_file;
    use crate::testing::TempDir;

    fn signal() -> AudioData {
        let left: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.05).sin() * 0.7).collect();
        let right: Vec<f32> = left.iter().map(|s| -s * 0.5).collect();
        AudioData::new(vec![left, right], 44_100)
    }

    #[test]
    fn every_format_reads_back_within_its_precision() {
        let dir = TempDir::new();
        let original = signal();
        for (format, tolerance) in [
            (WavFormat::Float32, 0.0),
            (WavFormat::Pcm24, 1.0 / 8_388_608.0),
            (WavFormat::Pcm16, 2.0 / 32_768.0),
        ] {
            let path = dir.0.join("out.wav");
            write_wav(&path, &original, format).unwrap();
            let read = decode_file(&path).unwrap();
            assert_eq!((read.frames(), read.channel_count(), read.sample_rate()), (2000, 2, 44_100));
            for c in 0..2 {
                for (a, b) in original.channel(c).iter().zip(read.channel(c)) {
                    assert!((a - b).abs() <= tolerance, "{format:?}: {a} vs {b}");
                }
            }
        }
        assert!(!dir.0.join("out.wav.tmp").exists());
    }

    /// The way files were written before they were written in big pieces.
    fn written_sample_by_sample(path: &Path, audio: &AudioData, format: WavFormat) {
        let spec = format.spec(audio.channel_count() as u16, audio.sample_rate());
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        let mut dither = Dither::new();
        for frame in 0..audio.frames() {
            for channel in 0..audio.channel_count() {
                let sample = audio.channel(channel)[frame];
                match format {
                    WavFormat::Float32 => writer.write_sample(sample),
                    WavFormat::Pcm24 => writer.write_sample(to_integer(sample, 24, &mut dither)),
                    WavFormat::Pcm16 => writer.write_sample(to_integer(sample, 16, &mut dither) as i16),
                }
                .unwrap();
            }
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn files_are_the_same_bytes_as_when_written_one_sample_at_a_time() {
        let dir = TempDir::new();
        let mut seed = 7_u32;
        let mut noise = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32 - 0.5) * 3.0
        };
        // Loud enough to clip, with silence in it, and lengths that make the
        // data an odd number of bytes, which `hound` leaves without padding.
        for channels in [1_usize, 2, 3] {
            for frames in [0_usize, 1, 2, 3, 1001, 1_500_000] {
                let data: Vec<Vec<f32>> = (0..channels)
                    .map(|_| (0..frames).map(|i| if i % 50 < 5 { 0.0 } else { noise() }).collect())
                    .collect();
                let audio = AudioData::new(data, 44_100);
                for format in WavFormat::ALL {
                    let (new, old) = (dir.0.join("new.wav"), dir.0.join("old.wav"));
                    write_wav(&new, &audio, format).unwrap();
                    written_sample_by_sample(&old, &audio, format);
                    let (new, old) = (std::fs::read(new).unwrap(), std::fs::read(old).unwrap());
                    assert!(new == old, "{format:?}, {channels} channels, {frames} frames: {} and {} bytes", new.len(), old.len());
                }
            }
        }
    }

    #[test]
    fn integer_output_clips_instead_of_wrapping() {
        let dir = TempDir::new();
        let path = dir.0.join("hot.wav");
        let hot = AudioData::new(vec![vec![4.0, -4.0]], 48_000);
        write_wav(&path, &hot, WavFormat::Pcm16).unwrap();
        let read = decode_file(&path).unwrap();
        assert!(read.left()[0] > 0.99 && read.left()[1] < -0.99);
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let dir = TempDir::new();
        let path = dir.0.join("missing-folder").join("out.wav");
        assert!(write_wav(&path, &signal(), WavFormat::Pcm16).is_err());
        assert!(!path.exists());
    }
}
