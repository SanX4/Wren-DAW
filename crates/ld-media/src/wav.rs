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

    fn spec(self, channels: u16, sample_rate: u32) -> hound::WavSpec {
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

fn write_to(path: &Path, audio: &AudioData, format: WavFormat) -> Result<(), MediaError> {
    let failed = |e: hound::Error| MediaError::Write(e.to_string());
    let spec = format.spec(audio.channel_count() as u16, audio.sample_rate());
    let mut writer = hound::WavWriter::create(path, spec).map_err(failed)?;
    let mut dither = Dither::new();
    for frame in 0..audio.frames() {
        for channel in 0..audio.channel_count() {
            let sample = audio.channel(channel)[frame];
            match format {
                WavFormat::Float32 => writer.write_sample(sample),
                WavFormat::Pcm24 => writer.write_sample(to_integer(sample, 24, &mut dither)),
                WavFormat::Pcm16 => writer.write_sample(to_integer(sample, 16, &mut dither) as i16),
            }
            .map_err(failed)?;
        }
    }
    writer.finalize().map_err(failed)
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
