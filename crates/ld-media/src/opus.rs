//! Opus files (RFC 6716 in Ogg, RFC 7845), read with the `opus-pure` crate.
//! Symphonia reads the Ogg container of an Opus stream but has no Opus decoder,
//! so a file that holds Opus is read here instead of there.

use crate::decode::{Probe, deinterleave};
use crate::downmix::Downmix;
use crate::MediaError;
use opus_pure::{ChannelLayout, MAX_PACKET_SAMPLES, OggOpusReader, OggPacket, OpusDecoder, OpusHead, OpusMSDecoder, Trim};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use symphonia::core::audio::{Channels, Position};

/// Opus is always decoded at this rate, whatever rate the sound had before it
/// was encoded.
const RATE: u32 = 48_000;

/// The longest an Ogg page can be.
const LONGEST_PAGE: u64 = 65_307;

/// Whether the first Ogg page of the file holds an Opus identification header.
pub(crate) fn is_opus(path: &Path) -> bool {
    let mut start = Vec::new();
    // The page header, up to 255 segment lengths, and the packet's first bytes.
    let read = File::open(path).and_then(|file| file.take(27 + 255 + 8).read_to_end(&mut start));
    if read.is_err() || start.len() < 28 || &start[..4] != b"OggS" {
        return false;
    }
    let packet = 27 + usize::from(start[26]);
    start.get(packet..packet + 8) == Some(b"OpusHead")
}

fn header(path: &Path) -> Result<OggOpusReader<BufReader<File>>, MediaError> {
    OggOpusReader::new(BufReader::new(File::open(path)?)).map_err(|e| MediaError::Unsupported(format!("Opus: {e}")))
}

/// What the headers and the last page say, without decoding.
pub(crate) fn probe(path: &Path) -> Result<Probe, MediaError> {
    let head = header(path)?.head().clone();
    // The last page's position is the length of the sound plus the encoder's
    // delay, in 48 kHz samples.
    let duration = File::open(path).ok().and_then(|mut file| {
        let length = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(LONGEST_PAGE))).ok()?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail).ok()?;
        let page = tail.windows(4).rposition(|w| w == b"OggS")?;
        let granule = i64::from_le_bytes(tail.get(page + 6..page + 14)?.try_into().ok()?);
        (granule >= 0).then(|| (granule as u64).saturating_sub(u64::from(head.pre_skip)) as f64 / f64::from(RATE))
    });
    Ok(Probe { duration, sample_rate: Some(RATE), channels: Some(u16::from(head.channel_count)) })
}

enum Decoder {
    One(OpusDecoder),
    Surround(OpusMSDecoder),
}

impl Decoder {
    fn new(head: &OpusHead) -> Result<Self, MediaError> {
        let unsupported = |e: opus_pure::Error| MediaError::Unsupported(format!("Opus: {e}"));
        if head.mapping_family == 0 {
            return head.decoder(RATE as i32).map(Decoder::One).map_err(unsupported);
        }
        let count = usize::from(head.channel_count);
        let layout = match head.mapping_family {
            1 => ChannelLayout::surround(count, 1).map_err(unsupported)?,
            other => return Err(MediaError::Unsupported(format!("Opus with channel mapping {other}"))),
        };
        // The decoder knows the standard layout only.
        if (layout.nb_streams, layout.nb_coupled_streams, &layout.mapping)
            != (usize::from(head.stream_count), usize::from(head.coupled_count), &head.channel_mapping)
        {
            return Err(MediaError::Unsupported("Opus with an unusual channel layout".into()));
        }
        let mut decoder = OpusMSDecoder::new(RATE as i32, count, 1).map_err(unsupported)?;
        for stream in decoder.streams_mut() {
            stream.gain_q8 = i32::from(head.output_gain_q8);
        }
        Ok(Decoder::Surround(decoder))
    }

    fn decode(&mut self, packet: &[u8], out: &mut [f32]) -> Result<usize, opus_pure::Error> {
        match self {
            Decoder::One(decoder) => decoder.decode(packet, MAX_PACKET_SAMPLES, out),
            Decoder::Surround(decoder) => decoder.decode(packet, MAX_PACKET_SAMPLES, out),
        }
    }
}

/// Where the channels of an Opus file with `count` of them sit, in the order
/// of Ogg Vorbis (RFC 7845 section 5.1.1.2).
fn positions(count: usize) -> Vec<Position> {
    use Position as P;
    match count {
        1 => vec![P::FRONT_LEFT],
        2 => vec![P::FRONT_LEFT, P::FRONT_RIGHT],
        3 => vec![P::FRONT_LEFT, P::FRONT_CENTER, P::FRONT_RIGHT],
        4 => vec![P::FRONT_LEFT, P::FRONT_RIGHT, P::REAR_LEFT, P::REAR_RIGHT],
        5 => vec![P::FRONT_LEFT, P::FRONT_CENTER, P::FRONT_RIGHT, P::REAR_LEFT, P::REAR_RIGHT],
        6 => vec![P::FRONT_LEFT, P::FRONT_CENTER, P::FRONT_RIGHT, P::REAR_LEFT, P::REAR_RIGHT, P::LFE1],
        7 => vec![P::FRONT_LEFT, P::FRONT_CENTER, P::FRONT_RIGHT, P::SIDE_LEFT, P::SIDE_RIGHT, P::REAR_CENTER, P::LFE1],
        _ => vec![
            P::FRONT_LEFT,
            P::FRONT_CENTER,
            P::FRONT_RIGHT,
            P::SIDE_LEFT,
            P::SIDE_RIGHT,
            P::REAR_LEFT,
            P::REAR_RIGHT,
            P::LFE1,
        ],
    }
}

/// As [`decode_pieces`](crate::decode::decode_pieces), for an Opus file.
pub(crate) fn decode_pieces(
    path: &Path,
    mix_down: bool,
    take: &mut dyn FnMut(&[Vec<f32>], u32) -> Result<(), MediaError>,
) -> Result<(u32, u16), MediaError> {
    let mut reader = header(path)?;
    let head = reader.head().clone();
    let count = usize::from(head.channel_count);
    let mut decoder = Decoder::new(&head)?;
    let mut trim = Trim::new(&head, RATE as i32, count).map_err(|e| MediaError::Unsupported(format!("Opus: {e}")))?;

    // Other files give their channels in the order of their positions, which
    // is not the order of Ogg Vorbis.
    let wanted = if count > 2 { positions(count) } else { Vec::new() };
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    order.sort_by_key(|&i| wanted[i].bits());
    let mix = (mix_down && count > 2)
        .then(|| Downmix::new(&Channels::Positioned(wanted.iter().fold(Position::empty(), |all, &p| all | p))));

    let mut block = vec![0.0f32; MAX_PACKET_SAMPLES * count];
    let mut ordered = Vec::new();
    let mut packet = OggPacket::default();
    let mut channels = vec![Vec::new(); count.min(2)];
    let mut heard = false;
    let mut last_error = None;
    loop {
        match reader.read_packet_into(&mut packet) {
            Ok(true) => {}
            Ok(false) => break,
            // A truncated file still yields everything before the damage.
            Err(e) => {
                last_error = Some(e.to_string());
                break;
            }
        }
        let decoded = match decoder.decode(&packet.data, &mut block) {
            Ok(frames) => frames,
            Err(e) => {
                last_error = Some(e.to_string());
                continue;
            }
        };
        let kept = trim.keep_range(&packet, decoded * count);
        if kept.is_empty() {
            continue;
        }
        let samples = &mut block[kept];
        if order.is_empty() {
            deinterleave(samples, count, mix.as_ref(), &mut channels);
        } else {
            ordered.clear();
            for frame in samples.chunks_exact(count) {
                ordered.extend(order.iter().map(|&i| frame[i]));
            }
            deinterleave(&mut ordered, count, mix.as_ref(), &mut channels);
        }
        take(&channels, RATE)?;
        heard = true;
    }
    if !heard {
        return Err(MediaError::Decode(last_error.unwrap_or_else(|| "the file contains no audio".into())));
    }
    Ok((RATE, u16::from(head.channel_count)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use crate::{decode_channels, decode_file, probe as probe_file};
    use opus_pure::{Application, MAX_PACKET_BYTES, OggOpusWriter, OpusEncoder, OpusMSEncoder};

    fn fixture() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/tone.opus")
    }

    /// Writes `pcm` (interleaved, 48 kHz) so that decoding gives back exactly
    /// these samples, as the opus-pure documentation describes.
    fn write_opus(path: &Path, pcm: &[f32], channels: usize, family: u8) {
        let frame = 960;
        let total = pcm.len() / channels;
        let file = std::fs::File::create(path).unwrap();
        let mut packet = vec![0u8; MAX_PACKET_BYTES];
        let mut block = vec![0.0f32; frame * channels];
        let mut put = |writer: &mut OggOpusWriter<_>, encode: &mut dyn FnMut(&[f32], &mut [u8]) -> usize, pre_skip: u16| {
            let frames = (total + usize::from(pre_skip)).div_ceil(frame);
            let last = u64::from(pre_skip) + total as u64;
            for i in 0..frames {
                let start = (i * frame * channels).min(pcm.len());
                let end = (start + frame * channels).min(pcm.len());
                block[..end - start].copy_from_slice(&pcm[start..end]);
                block[end - start..].fill(0.0);
                let n = encode(&block, &mut packet);
                if i + 1 == frames {
                    let duration = last - writer.granule() as u64;
                    writer.write_packet_with_duration(&packet[..n], duration as u32).unwrap();
                } else {
                    writer.write_packet(&packet[..n]).unwrap();
                }
            }
        };
        if family == 0 {
            let mut encoder = OpusEncoder::new(48_000, channels, Application::Audio).unwrap();
            let head = OpusHead::for_encoder(&encoder, 48_000);
            let pre_skip = head.pre_skip;
            let mut writer = OggOpusWriter::new(std::io::BufWriter::new(file), head).unwrap();
            put(&mut writer, &mut |b, p| encoder.encode(b, frame, p).unwrap(), pre_skip);
            writer.finish().unwrap();
        } else {
            let mut encoder = OpusMSEncoder::new(48_000, channels, family, Application::Audio).unwrap();
            let head = OpusHead::for_ms_encoder(&encoder, 48_000);
            let pre_skip = head.pre_skip;
            let mut writer = OggOpusWriter::new(std::io::BufWriter::new(file), head).unwrap();
            put(&mut writer, &mut |b, p| encoder.encode(b, frame, p).unwrap(), pre_skip);
            writer.finish().unwrap();
        }
    }

    fn sine(frames: usize, step: f32) -> Vec<f32> {
        (0..frames).map(|i| 0.5 * (0.7 + i as f32 * step).sin()).collect()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |p, s| p.max(s.abs()))
    }

    #[test]
    fn an_opus_file_is_found_by_what_is_in_it() {
        let dir = TempDir::new();
        let renamed = dir.0.join("a.ogg");
        std::fs::copy(fixture(), &renamed).unwrap();
        assert!(is_opus(&fixture()) && is_opus(&renamed));
        std::fs::write(dir.0.join("b.ogg"), b"OggS not opus at all, but long enough to look at").unwrap();
        assert!(!is_opus(&dir.0.join("b.ogg")));
        assert!(!is_opus(&dir.0.join("missing.opus")));
    }

    #[test]
    fn a_file_made_by_libopus_is_as_long_as_the_sound_that_went_in() {
        // A quarter of a second of a tone at 48 kHz, made by ffmpeg.
        let audio = decode_file(&fixture()).unwrap();
        assert_eq!((audio.frames(), audio.sample_rate(), audio.channel_count()), (12_000, 48_000, 1));
        assert!(peak(&audio.left()[..96]) > 0.05, "the tone starts at once, not after the encoder's delay");
        assert!(peak(audio.left()) < 1.2);
        let found = probe_file(&fixture()).unwrap();
        assert_eq!((found.duration, found.sample_rate, found.channels), (Some(0.25), Some(48_000), Some(1)));
    }

    #[test]
    fn a_stereo_file_comes_back_to_the_frame() {
        let dir = TempDir::new();
        let path = dir.0.join("a.opus");
        // Not a whole number of packets long.
        let frames = 48_000 + 357;
        let (left, right) = (sine(frames, 0.05), sine(frames, 0.11));
        let pcm: Vec<f32> = left.iter().zip(&right).flat_map(|(l, r)| [*l, *r]).collect();
        write_opus(&path, &pcm, 2, 0);
        let audio = decode_file(&path).unwrap();
        assert_eq!((audio.frames(), audio.channel_count(), audio.sample_rate()), (frames, 2, 48_000));
        assert!(peak(&audio.left()[..96]) > 0.1);
        assert_eq!(probe_file(&path).unwrap().duration, Some(frames as f64 / 48_000.0));
        assert_eq!(probe_file(&path).unwrap().channels, Some(2));
    }

    #[test]
    fn a_surround_file_keeps_front_left_and_right_first_or_mixes_every_channel() {
        let dir = TempDir::new();
        let path = dir.0.join("a.opus");
        let frames = 9_600;
        // 5.1 in the order of Ogg: front left, centre, front right, back left, back right, bass.
        let tone = sine(frames, 0.05);
        let pcm: Vec<f32> = tone.iter().flat_map(|s| [0.0, 0.0, *s, 0.0, 0.0, 0.0]).collect();
        write_opus(&path, &pcm, 6, 1);
        let kept = decode_channels(&path, false).unwrap();
        assert_eq!((kept.file_channels, kept.audio.channel_count(), kept.audio.frames()), (6, 2, frames));
        assert!(peak(kept.audio.right()) > 0.2 && peak(kept.audio.left()) < 0.05, "front right is the second channel");
        let mixed = decode_channels(&path, true).unwrap();
        assert!(peak(mixed.audio.right()) > 0.1 && peak(mixed.audio.left()) < 0.05);
    }

    #[test]
    fn a_cut_short_file_gives_what_came_before_and_nothing_else_is_an_error() {
        let dir = TempDir::new();
        let path = dir.0.join("a.opus");
        let frames = 48_000;
        let tone = sine(frames, 0.05);
        write_opus(&path, &tone, 1, 0);
        let whole = std::fs::read(&path).unwrap();
        std::fs::write(&path, &whole[..whole.len() * 2 / 3]).unwrap();
        let audio = decode_file(&path).unwrap();
        assert!(audio.frames() > 4_800 && audio.frames() < frames, "{}", audio.frames());
        std::fs::write(&path, &whole[..40]).unwrap();
        assert!(decode_file(&path).is_err());
    }
}
