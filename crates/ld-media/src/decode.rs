use crate::{AudioData, MediaError};
use std::fs::File;
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// About 1 GiB of samples (over 45 minutes of stereo at 48 kHz). Clips are held
/// in memory; streaming from disk is on the roadmap.
const MAX_SAMPLES: usize = 1 << 28;

/// Decodes a whole file. Files with more than two channels keep the first two.
pub fn decode_file(path: &Path) -> Result<AudioData, MediaError> {
    let file = File::open(path)?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| MediaError::Unsupported(e.to_string()))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| MediaError::Unsupported("no audio track".into()))?;
    let track_id = track.id;
    let parameters = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| MediaError::Unsupported("unknown codec".into()))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(parameters, &AudioDecoderOptions::default())
        .map_err(|e| MediaError::Unsupported(e.to_string()))?;

    let mut channels: Vec<Vec<f32>> = Vec::new();
    let mut sample_rate = 0;
    let mut interleaved: Vec<f32> = Vec::new();
    let mut last_error = None;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            // A truncated file still yields everything before the damage.
            Err(e) => {
                last_error = Some(e.to_string());
                break;
            }
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Error::DecodeError(why)) => {
                last_error = Some(why.to_string());
                continue;
            }
            Err(e) => {
                last_error = Some(e.to_string());
                break;
            }
        };
        let count = decoded.spec().channels().count();
        if count == 0 || decoded.frames() == 0 {
            continue;
        }
        if channels.is_empty() {
            sample_rate = decoded.spec().rate();
            channels = vec![Vec::new(); count.min(2)];
        } else if decoded.spec().rate() != sample_rate || count.min(2) != channels.len() {
            return Err(MediaError::Unsupported("the audio format changes part-way through".into()));
        }
        if channels[0].len().saturating_add(decoded.frames()).saturating_mul(channels.len()) > MAX_SAMPLES {
            return Err(MediaError::TooLarge);
        }
        decoded.copy_to_vec_interleaved(&mut interleaved);
        for (index, channel) in channels.iter_mut().enumerate() {
            channel.extend(
                interleaved
                    .chunks_exact(count)
                    // A float file can contain NaN or infinity, which would poison the mix.
                    .map(|frame| if frame[index].is_finite() { frame[index] } else { 0.0 }),
            );
        }
    }

    if channels.is_empty() || sample_rate == 0 {
        return Err(MediaError::Decode(last_error.unwrap_or_else(|| "the file contains no audio".into())));
    }
    Ok(AudioData::new(channels, sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    fn write_hound<S: hound::Sample + Copy>(path: &Path, channels: u16, bits: u16, format: hound::SampleFormat, samples: &[S]) {
        let spec = hound::WavSpec { channels, sample_rate: 22_050, bits_per_sample: bits, sample_format: format };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for &s in samples {
            writer.write_sample(s).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn decodes_integer_stereo_wav() {
        let dir = TempDir::new();
        let path = dir.0.join("a.wav");
        write_hound(&path, 2, 16, hound::SampleFormat::Int, &[16_384_i16, -16_384, 0, 8_192, -32_768, 32_767]);
        let audio = decode_file(&path).unwrap();
        assert_eq!((audio.channel_count(), audio.frames(), audio.sample_rate()), (2, 3, 22_050));
        assert_eq!(audio.left(), &[0.5, 0.0, -1.0]);
        assert_eq!(audio.right()[..2], [-0.5, 0.25]);
    }

    #[test]
    fn mono_plays_on_both_sides_and_bad_floats_are_silenced() {
        let dir = TempDir::new();
        let path = dir.0.join("a.wav");
        write_hound(&path, 1, 32, hound::SampleFormat::Float, &[0.25_f32, f32::NAN, f32::INFINITY, -0.75]);
        let audio = decode_file(&path).unwrap();
        assert_eq!(audio.channel_count(), 1);
        assert_eq!(audio.left(), &[0.25, 0.0, 0.0, -0.75]);
        assert_eq!(audio.left(), audio.right());
    }

    #[test]
    fn extra_channels_are_dropped() {
        let dir = TempDir::new();
        let path = dir.0.join("a.wav");
        write_hound(&path, 4, 32, hound::SampleFormat::Float, &[0.1_f32, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8]);
        let audio = decode_file(&path).unwrap();
        assert_eq!(audio.left(), &[0.1, 0.5]);
        assert_eq!(audio.right(), &[0.2, 0.6]);
    }

    #[test]
    fn broken_files_are_errors() {
        let dir = TempDir::new();
        let path = dir.0.join("a.wav");
        std::fs::write(&path, b"RIFF this is not audio").unwrap();
        assert!(decode_file(&path).is_err());
        std::fs::write(&path, b"").unwrap();
        assert!(decode_file(&path).is_err());
        assert!(matches!(decode_file(&dir.0.join("missing.wav")), Err(MediaError::Io(_))));
    }
}
