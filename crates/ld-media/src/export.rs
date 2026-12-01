//! Writing a mix to a file: WAV, or FLAC and MP3 through the encoders that
//! come with Windows.

use crate::wav::{Dither, to_integer};
use crate::{AudioData, MediaError, WavFormat, write_wav};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Wav(WavFormat),
    /// Lossless, at 16 or 24 bits.
    Flac { bits: u16 },
    /// Constant bit rate, in thousands of bits per second.
    Mp3 { kbps: u32 },
}

/// The sample rates MP3 files can have here.
pub const MP3_RATES: [u32; 3] = [32_000, 44_100, 48_000];
/// The bit rates offered for MP3.
pub const MP3_BIT_RATES: [u32; 4] = [128, 192, 256, 320];
/// The highest rate the FLAC encoder in Windows is given.
pub const FLAC_MAX_RATE: u32 = 192_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileType {
    Wav,
    Flac,
    Mp3,
}

impl FileType {
    pub const ALL: [FileType; 3] = [FileType::Wav, FileType::Flac, FileType::Mp3];

    pub fn extension(self) -> &'static str {
        match self {
            FileType::Wav => "wav",
            FileType::Flac => "flac",
            FileType::Mp3 => "mp3",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FileType::Wav => "WAV",
            FileType::Flac => "FLAC (lossless, smaller)",
            FileType::Mp3 => "MP3 (smallest)",
        }
    }

    /// The type a file name asks for, if it names one.
    pub fn from_path(path: &Path) -> Option<FileType> {
        let extension = path.extension()?.to_str()?;
        FileType::ALL.into_iter().find(|t| t.extension().eq_ignore_ascii_case(extension))
    }

    /// Whether this computer can write the type. MP3 and FLAC need Windows.
    pub fn available(self) -> bool {
        self == FileType::Wav || cfg!(windows)
    }
}

impl ExportFormat {
    pub fn file_type(self) -> FileType {
        match self {
            ExportFormat::Wav(_) => FileType::Wav,
            ExportFormat::Flac { .. } => FileType::Flac,
            ExportFormat::Mp3 { .. } => FileType::Mp3,
        }
    }

    pub fn label(self) -> String {
        match self {
            ExportFormat::Wav(format) => format!("WAV, {}", format.label()),
            ExportFormat::Flac { bits } => format!("FLAC, {bits}-bit"),
            ExportFormat::Mp3 { kbps } => format!("MP3, {kbps} kbps"),
        }
    }

    /// Whether sound above full scale is cut off.
    pub fn clips(self) -> bool {
        self != ExportFormat::Wav(WavFormat::Float32)
    }

    /// The rate a file of this format gets when `wanted` is asked for.
    pub fn sample_rate_for(self, wanted: u32) -> u32 {
        match self {
            ExportFormat::Wav(_) => wanted,
            ExportFormat::Flac { .. } if wanted <= FLAC_MAX_RATE => wanted,
            ExportFormat::Flac { .. } => FLAC_MAX_RATE,
            ExportFormat::Mp3 { .. } if MP3_RATES.contains(&wanted) => wanted,
            // Halving or quartering keeps the conversion exact.
            ExportFormat::Mp3 { .. } if wanted % 11_025 == 0 => 44_100,
            ExportFormat::Mp3 { .. } => 48_000,
        }
    }
}

/// Writes `audio` to `path`, replacing it only once the new file is complete.
/// The audio must already be at a rate the format allows
/// ([`ExportFormat::sample_rate_for`]).
pub fn write_audio(path: &Path, audio: &AudioData, format: ExportFormat) -> Result<(), MediaError> {
    if format.sample_rate_for(audio.sample_rate()) != audio.sample_rate() {
        return Err(MediaError::Write(format!("{} cannot be {} Hz", format.label(), audio.sample_rate())));
    }
    match format {
        ExportFormat::Wav(wav) => write_wav(path, audio, wav),
        ExportFormat::Flac { bits } if bits != 16 && bits != 24 => {
            Err(MediaError::Write(format!("FLAC is written at 16 or 24 bits, not {bits}")))
        }
        ExportFormat::Flac { bits } => encode(path, audio, bits, format),
        // The MP3 encoder takes 16-bit sound.
        ExportFormat::Mp3 { kbps } if !MP3_BIT_RATES.contains(&kbps) => {
            Err(MediaError::Write(format!("MP3 is not offered at {kbps} kbps")))
        }
        ExportFormat::Mp3 { .. } => encode(path, audio, 16, format),
    }
}

/// Interleaved little-endian integer samples.
fn pcm(audio: &AudioData, bits: u16) -> Vec<u8> {
    let bytes = usize::from(bits / 8);
    let mut data = Vec::with_capacity(audio.frames() * audio.channel_count() * bytes);
    let mut dither = Dither::new();
    for frame in 0..audio.frames() {
        for channel in 0..audio.channel_count() {
            let sample = to_integer(audio.channel(channel)[frame], bits, &mut dither);
            data.extend_from_slice(&sample.to_le_bytes()[..bytes]);
        }
    }
    data
}

fn encode(path: &Path, audio: &AudioData, bits: u16, format: ExportFormat) -> Result<(), MediaError> {
    if audio.frames() == 0 {
        return Err(MediaError::Write("there is no audio to write".into()));
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let data = pcm(audio, bits);
    let layout = Layout { channels: audio.channel_count() as u16, sample_rate: audio.sample_rate(), bits };
    #[cfg(windows)]
    let written = crate::windows_encoder::encode(&temp, &data, layout, format);
    #[cfg(not(windows))]
    let written: Result<(), MediaError> = {
        let _ = (data, layout);
        Err(MediaError::Write(format!("{} can only be written on Windows", format.label())))
    };
    let result = written.and_then(|()| std::fs::rename(&temp, path).map_err(MediaError::from));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// What the integer samples handed to an encoder are.
#[derive(Clone, Copy)]
pub(crate) struct Layout {
    pub channels: u16,
    pub sample_rate: u32,
    pub bits: u16,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode_file;
    use crate::testing::TempDir;

    /// Two different tones, so that swapped channels would show.
    fn signal(rate: u32, seconds: f32) -> AudioData {
        let tone = |frequency: f32, level: f32| {
            (0..(rate as f32 * seconds) as usize)
                .map(|i| level * (i as f32 * frequency * std::f32::consts::TAU / rate as f32).sin())
                .collect::<Vec<f32>>()
        };
        AudioData::new(vec![tone(220.0, 0.6), tone(1000.0, 0.25)], rate)
    }

    fn level(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[cfg(windows)]
    #[test]
    fn flac_keeps_every_sample() {
        let dir = TempDir::new();
        for rate in [44_100, 48_000, 96_000, FLAC_MAX_RATE] {
            for bits in [16, 24] {
                let original = signal(rate, 0.7);
                let path = dir.0.join(format!("out-{rate}-{bits}.flac"));
                write_audio(&path, &original, ExportFormat::Flac { bits }).unwrap();
                assert_eq!(&std::fs::read(&path).unwrap()[..4], b"fLaC");
                let read = decode_file(&path).unwrap();
                assert_eq!(
                    (read.frames(), read.channel_count(), read.sample_rate()),
                    (original.frames(), 2, rate),
                    "{bits}-bit at {rate} Hz"
                );
                // Exactly the integers the encoder was given, dither and all.
                let given = pcm(&original, bits);
                let full = (1_u32 << (bits - 1)) as f32;
                let got: Vec<u8> = (0..read.frames())
                    .flat_map(|frame| [0, 1].map(|c| (read.channel(c)[frame] * full) as i32))
                    .flat_map(|sample| sample.to_le_bytes().into_iter().take(usize::from(bits / 8)))
                    .collect();
                assert!(given == got, "{bits}-bit at {rate} Hz changed the sound");
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn mp3_sounds_like_the_original() {
        let dir = TempDir::new();
        for rate in MP3_RATES {
            for kbps in MP3_BIT_RATES {
                let original = signal(rate, 1.0);
                let path = dir.0.join(format!("out-{rate}-{kbps}.mp3"));
                write_audio(&path, &original, ExportFormat::Mp3 { kbps }).unwrap();
                let size = std::fs::metadata(&path).unwrap().len();
                let expected = u64::from(kbps) * 1000 / 8;
                assert!((expected * 9 / 10..expected * 13 / 10).contains(&size), "{kbps} kbps at {rate} Hz: {size} bytes");
                let read = decode_file(&path).unwrap();
                assert_eq!((read.channel_count(), read.sample_rate()), (2, rate));
                // MP3 pads the ends with a little silence.
                let extra = read.frames() as i64 - original.frames() as i64;
                assert!((0..5000).contains(&extra), "{kbps} kbps at {rate} Hz: {extra} extra samples");
                // The middle is clear of the padding.
                let middle = read.frames() / 4..read.frames() / 2;
                for c in 0..2 {
                    let (was, is) = (level(original.channel(c)), level(&read.channel(c)[middle.clone()]));
                    assert!((was - is).abs() < 0.02, "{kbps} kbps at {rate} Hz, channel {c}: {was} became {is}");
                }
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn replacing_a_file_leaves_nothing_else_behind() {
        let dir = TempDir::new();
        for format in [ExportFormat::Flac { bits: 24 }, ExportFormat::Mp3 { kbps: 192 }] {
            let path = dir.0.join(format!("song with spaces é.{}", format.file_type().extension()));
            std::fs::write(&path, "an older file").unwrap();
            write_audio(&path, &signal(48_000, 0.3), format).unwrap();
            assert!(decode_file(&path).unwrap().frames() > 10_000);
        }
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 2);
    }

    #[test]
    fn a_failed_export_keeps_the_old_file() {
        let dir = TempDir::new();
        for format in [ExportFormat::Flac { bits: 24 }, ExportFormat::Mp3 { kbps: 192 }] {
            let path = dir.0.join("missing-folder").join("out.bin");
            assert!(write_audio(&path, &signal(48_000, 0.1), format).is_err());
            assert!(!path.exists());
        }
        let kept = dir.0.join("kept.mp3");
        std::fs::write(&kept, "an older file").unwrap();
        // Refused before anything is touched.
        assert!(write_audio(&kept, &signal(96_000, 0.1), ExportFormat::Mp3 { kbps: 192 }).is_err());
        assert!(write_audio(&kept, &signal(48_000, 0.1), ExportFormat::Mp3 { kbps: 100 }).is_err());
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "an older file");
    }

    #[test]
    fn each_format_gets_a_rate_it_allows() {
        let mp3 = ExportFormat::Mp3 { kbps: 320 };
        assert_eq!([32_000, 44_100, 48_000].map(|r| mp3.sample_rate_for(r)), [32_000, 44_100, 48_000]);
        assert_eq!([88_200, 176_400, 96_000, 192_000].map(|r| mp3.sample_rate_for(r)), [44_100, 44_100, 48_000, 48_000]);
        assert_eq!(ExportFormat::Flac { bits: 16 }.sample_rate_for(96_000), 96_000);
        assert_eq!(ExportFormat::Flac { bits: 16 }.sample_rate_for(384_000), FLAC_MAX_RATE);
        assert_eq!(ExportFormat::Wav(WavFormat::Pcm16).sample_rate_for(384_000), 384_000);
        assert_eq!(FileType::from_path(Path::new("a/B.FLAC")), Some(FileType::Flac));
        assert_eq!(FileType::from_path(Path::new("a.ogg")), None);
    }
}
