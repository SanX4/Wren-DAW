use crate::downmix::Downmix;
use crate::{AudioData, MediaError};
use std::fs::File;
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// About 1 GiB of samples (over 45 minutes of stereo at 48 kHz): the most
/// [`decode_channels`] will hold. [`open`](crate::open) has no such limit.
const MAX_SAMPLES: usize = 1 << 28;

pub struct Decoded {
    pub audio: AudioData,
    /// How many channels the file has, which can be more than `audio` kept.
    pub file_channels: u16,
}

/// Decodes a whole file. Files with more than two channels keep the first two.
pub fn decode_file(path: &Path) -> Result<AudioData, MediaError> {
    Ok(decode_channels(path, false)?.audio)
}

/// Decodes a whole file to mono or stereo. With `mix_down`, a file with more
/// than two channels has all of them mixed to stereo; otherwise the first two
/// are kept.
pub fn decode_channels(path: &Path, mix_down: bool) -> Result<Decoded, MediaError> {
    let mut channels: Vec<Vec<f32>> = Vec::new();
    let (sample_rate, file_channels) = decode_pieces(path, mix_down, &mut |piece, _| {
        channels.resize(piece.len(), Vec::new());
        if (channels[0].len() + piece[0].len()).saturating_mul(piece.len()) > MAX_SAMPLES {
            return Err(MediaError::TooLarge);
        }
        for (channel, more) in channels.iter_mut().zip(piece) {
            channel.extend_from_slice(more);
        }
        Ok(())
    })?;
    Ok(Decoded { audio: AudioData::new(channels, sample_rate), file_channels })
}

/// What a file's header says about it, read without decoding it. Some files do
/// not say everything.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Probe {
    /// Length in seconds.
    pub duration: Option<f64>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
}

/// Reads a file's header. An error means this is not audio Wren can play.
pub fn probe(path: &Path) -> Result<Probe, MediaError> {
    if crate::opus::is_opus(path) {
        return crate::opus::probe(path);
    }
    let format = open_format(path)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| MediaError::Unsupported("no audio track".into()))?;
    let parameters = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| MediaError::Unsupported("unknown codec".into()))?;
    let sample_rate = parameters.sample_rate.filter(|&r| r > 0);
    let whole = track.num_frames.zip(sample_rate).map(|(frames, rate)| frames as f64 / f64::from(rate));
    let edit = crate::mp4::audio_edit(path).filter(|edit| sample_rate.is_none_or(|rate| edit.applies_at(rate)));
    let duration = match edit {
        Some(edit) => edit.length.or_else(|| whole.map(|whole| (whole - edit.start).max(0.0))),
        None => whole,
    };
    let channels = parameters.channels.as_ref().map(|c| u16::try_from(c.count()).unwrap_or(u16::MAX));
    Ok(Probe { duration, sample_rate, channels: channels.filter(|&c| c > 0) })
}

fn open_format(path: &Path) -> Result<Box<dyn FormatReader>, MediaError> {
    let file = File::open(path)?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    symphonia::default::get_probe()
        .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| MediaError::Unsupported(e.to_string()))
}

/// Splits interleaved frames of `count` channels into `channels`, which are
/// emptied first and are one or two long: the first two channels, or all of
/// them mixed to two. A float file can contain NaN or infinity, which would
/// poison the mix, so those become silence.
pub(crate) fn deinterleave(interleaved: &mut [f32], count: usize, mix: Option<&Downmix>, channels: &mut [Vec<f32>]) {
    for sample in interleaved.iter_mut() {
        if !sample.is_finite() {
            *sample = 0.0;
        }
    }
    let frames = interleaved.chunks_exact(count);
    channels.iter_mut().for_each(Vec::clear);
    match (mix, channels) {
        (Some(mix), [left, right]) => {
            for frame in frames {
                let (l, r) = mix.frame(frame);
                left.push(l);
                right.push(r);
            }
        }
        (_, channels) => {
            for (index, channel) in channels.iter_mut().enumerate() {
                channel.extend(frames.clone().map(|frame| frame[index]));
            }
        }
    }
}

/// Decodes a file a piece at a time, as one or two channels of equal length,
/// each piece with the file's sample rate. Returns that rate and how many
/// channels the file has.
pub(crate) fn decode_pieces(
    path: &Path,
    mix_down: bool,
    take: &mut dyn FnMut(&[Vec<f32>], u32) -> Result<(), MediaError>,
) -> Result<(u32, u16), MediaError> {
    if crate::opus::is_opus(path) {
        return crate::opus::decode_pieces(path, mix_down, take);
    }
    let mut format = open_format(path)?;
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
    let mut file_channels = 0;
    let mut mix: Option<Downmix> = None;
    let mut interleaved: Vec<f32> = Vec::new();
    let mut last_error = None;
    // The frames to leave out at the start, and then how many to hand on.
    let edit = crate::mp4::audio_edit(path);
    let mut skip = 0;
    let mut left = usize::MAX;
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
            file_channels = count;
            channels = vec![Vec::new(); count.min(2)];
            mix = (mix_down && count > 2).then(|| Downmix::new(decoded.spec().channels()));
            if let Some(edit) = edit.filter(|edit| edit.applies_at(sample_rate)) {
                let rate = f64::from(sample_rate);
                skip = (edit.start * rate).round() as usize;
                left = edit.length.map_or(usize::MAX, |length| (length * rate).round() as usize);
            }
        } else if decoded.spec().rate() != sample_rate || count != file_channels {
            return Err(MediaError::Unsupported("the audio format changes part-way through".into()));
        }
        decoded.copy_to_vec_interleaved(&mut interleaved);
        deinterleave(&mut interleaved, count, mix.as_ref(), &mut channels);
        let length = channels[0].len();
        let from = skip.min(length);
        let to = from + left.min(length - from);
        skip -= from;
        left -= to - from;
        if from == to {
            continue;
        }
        for channel in &mut channels {
            channel.truncate(to);
            channel.drain(..from);
        }
        take(&channels, sample_rate)?;
    }

    if channels.is_empty() || sample_rate == 0 {
        return Err(MediaError::Decode(last_error.unwrap_or_else(|| "the file contains no audio".into())));
    }
    Ok((sample_rate, u16::try_from(file_channels).unwrap_or(u16::MAX)))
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

    /// An AAC encoder puts some silence before the sound and after it, and the
    /// file says how much.
    #[test]
    fn an_m4a_is_as_long_as_the_sound_that_was_encoded() {
        // A quarter of a second of a tone, encoded by ffmpeg.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/tone.m4a");
        let audio = decode_file(&path).unwrap();
        assert_eq!((audio.frames(), audio.sample_rate()), (11_025, 44_100));
        let start = audio.left()[..88].iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
        assert!(start > 0.05, "the tone starts at once, not after silence: {start}");
        assert_eq!(probe(&path).unwrap().duration, Some(0.25));
    }

    /// A raw `.aac` has no header that says how much silence the encoder put
    /// in, and the amount differs between encoders, so it is played in full
    /// and nothing is cut by guessing.
    #[test]
    fn a_raw_aac_is_played_in_full() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/tone.aac");
        let audio = decode_file(&path).unwrap();
        assert_eq!((audio.frames() % 1024, audio.sample_rate()), (0, 44_100), "whole AAC frames, none cut: {}", audio.frames());
        assert!(audio.frames() > 11_025);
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

    /// One frame in which only channel `loud` of `count` sounds.
    fn only(dir: &TempDir, count: u16, loud: u16) -> Decoded {
        let path = dir.0.join(format!("{count}-{loud}.wav"));
        let frame: Vec<f32> = (0..count).map(|c| if c == loud { 1.0 } else { 0.0 }).collect();
        write_hound(&path, count, 32, hound::SampleFormat::Float, &frame);
        decode_channels(&path, true).unwrap()
    }

    #[test]
    fn mixing_down_loses_no_channel_and_cannot_clip() {
        let dir = TempDir::new();
        for count in [3, 4, 5, 6, 8, 12, 18] {
            let (mut left, mut right) = (0.0, 0.0);
            for loud in 0..count {
                let decoded = only(&dir, count, loud);
                assert_eq!((decoded.file_channels, decoded.audio.channel_count()), (count, 2));
                let (l, r) = (decoded.audio.left()[0], decoded.audio.right()[0]);
                assert!(l > 0.0 || r > 0.0, "channel {loud} of {count} is not heard");
                left += l;
                right += r;
            }
            // Every channel at full scale together.
            assert!(left <= 1.000_01 && right <= 1.000_01, "{count} channels reach {left} and {right}");
            assert!(left > 0.99 || right > 0.99, "{count} channels are quieter than needed");
        }
    }

    #[test]
    fn mixing_down_follows_the_speaker_positions() {
        // 5.1: front left, front right, centre, bass, back left, back right.
        let dir = TempDir::new();
        let sides = |loud| {
            let audio = only(&dir, 6, loud).audio;
            (audio.left()[0], audio.right()[0])
        };
        let (front, _) = sides(0);
        assert_eq!(sides(0), (front, 0.0));
        assert_eq!(sides(1), (0.0, front));
        let (centre_left, centre_right) = sides(2);
        assert_eq!(centre_left, centre_right);
        let (back, none) = sides(4);
        assert!(back < front && none == 0.0, "the back left stays on the left, a little lower");
        assert_eq!(sides(5), (0.0, back));
    }

    #[test]
    fn mixing_down_leaves_mono_and_stereo_alone() {
        let dir = TempDir::new();
        let path = dir.0.join("a.wav");
        write_hound(&path, 2, 32, hound::SampleFormat::Float, &[0.9_f32, -0.9, 0.5, 0.25]);
        let decoded = decode_channels(&path, true).unwrap();
        assert_eq!(decoded.file_channels, 2);
        assert_eq!((decoded.audio.left(), decoded.audio.right()), (&[0.9, 0.5][..], &[-0.9, 0.25][..]));
    }

    #[test]
    fn a_header_tells_the_length_without_decoding() {
        let dir = TempDir::new();
        let path = dir.0.join("a.wav");
        write_hound(&path, 2, 16, hound::SampleFormat::Int, &[0_i16; 22_050]);
        let found = probe(&path).unwrap();
        assert_eq!(found, Probe { duration: Some(0.5), sample_rate: Some(22_050), channels: Some(2) });
        std::fs::write(&path, b"not audio").unwrap();
        assert!(probe(&path).is_err());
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
