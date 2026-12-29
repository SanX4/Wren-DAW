//! What an MP4 (M4A) file says about the part of its audio that is to be heard.
//! An AAC encoder puts silence before and after the sound, and the file's edit
//! list says how much. Symphonia reads the list but plays everything, so it is
//! read here as well.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The index of a file of many hours is a few megabytes. A larger one is not
/// read, and the file then plays in full.
const LARGEST_INDEX: u64 = 64 << 20;

/// The part of the audio to be heard, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Edit {
    pub start: f64,
    /// `None` if the file does not say where it ends.
    pub length: Option<f64>,
    /// Set if the figures were counted in frames at this rate and not given in
    /// time: an `iTunSMPB` tag, which is right only for a decoder that gives
    /// that rate.
    pub counted_at: Option<u32>,
}

impl Edit {
    /// Whether this is the edit for sound decoded at `rate`.
    pub fn applies_at(&self, rate: u32) -> bool {
        self.counted_at.is_none_or(|counted| counted == rate)
    }
}

/// The edit of the first audio track, if this is an MP4 file that has one. A
/// list that cuts the track into several pieces is left alone.
pub(crate) fn audio_edit(path: &Path) -> Option<Edit> {
    edit_of(&index(&mut File::open(path).ok()?)?)
}

/// The `moov` box, which describes the file. It may come after the audio.
fn index(file: &mut File) -> Option<Vec<u8>> {
    let mut at = 0_u64;
    loop {
        let mut header = [0_u8; 16];
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut header[..8]).ok()?;
        let name = &header[4..8];
        if at == 0 && name != b"ftyp" {
            return None;
        }
        let mut size = u64::from(number(&header, 0)?);
        let mut body = 8;
        if size == 1 {
            file.read_exact(&mut header[8..]).ok()?;
            size = long(&header, 8)?;
            body = 16;
        }
        if size < body {
            return None;
        }
        if &header[4..8] == b"moov" {
            let length = size - body;
            if length > LARGEST_INDEX {
                return None;
            }
            let mut moov = Vec::new();
            file.take(length).read_to_end(&mut moov).ok()?;
            return Some(moov);
        }
        at = at.checked_add(size)?;
    }
}

fn edit_of(moov: &[u8]) -> Option<Edit> {
    let movie_scale = timescale(child(moov, b"mvhd")?)?;
    let track = boxes(moov)
        .filter(|(name, _)| name == b"trak")
        .map(|(_, body)| body)
        .find(|track| child(track, b"mdia").and_then(|m| child(m, b"hdlr")).and_then(|h| h.get(8..12)) == Some(&b"soun"[..]))?;
    let media_scale = timescale(child(child(track, b"mdia")?, b"mdhd")?)?;
    // Without an edit list, the tag iTunes writes says the same. A list that
    // is there but cannot be used is not replaced by the tag.
    let Some(list) = child(track, b"edts").and_then(|edts| child(edts, b"elst")) else {
        return tag_edit(moov, track, media_scale);
    };

    // Version 1 has 64-bit times.
    let wide = *list.first()? == 1;
    let size = if wide { 20 } else { 12 };
    let count = number(list, 4)? as usize;
    let mut found = None;
    for entry in list.get(8..)?.chunks_exact(size).take(count) {
        let (length, start) = if wide {
            (long(entry, 0)?, long(entry, 8)? as i64)
        } else {
            (u64::from(number(entry, 0)?), i64::from(number(entry, 4)? as i32))
        };
        // A start of -1 is a pause before the sound, which is not played.
        if start < 0 {
            continue;
        }
        // Another speed than normal, or a second piece.
        if number(entry, size - 4)? != 0x0001_0000 || found.is_some() {
            return None;
        }
        found = Some(Edit {
            start: start as f64 / per_second(media_scale),
            length: (length > 0).then(|| length as f64 / per_second(movie_scale)),
            counted_at: None,
        });
    }
    found
}

/// The sound to be heard as the `iTunSMPB` tag gives it: the frames of the
/// encoder's delay, of padding, and of sound, in hexadecimal. It is trusted
/// only if it fits inside the track.
fn tag_edit(moov: &[u8], track: &[u8], media_scale: u32) -> Option<Edit> {
    let text = smpb_text(moov)?;
    let mut fields = text.split_whitespace().map(|field| u64::from_str_radix(field, 16));
    let (_, delay, _, count) = (fields.next()?.ok()?, fields.next()?.ok()?, fields.next()?.ok()?, fields.next()?.ok()?);
    if count == 0 {
        return None;
    }
    let header = child(child(track, b"mdia")?, b"mdhd")?;
    let whole = if *header.first()? == 1 { long(header, 24)? } else { u64::from(number(header, 16)?) };
    if whole > 0 && delay.checked_add(count)? > whole {
        return None;
    }
    let rate = per_second(media_scale);
    Some(Edit { start: delay as f64 / rate, length: Some(count as f64 / rate), counted_at: Some(media_scale) })
}

/// The text of the `iTunSMPB` item of the file's tags.
fn smpb_text(moov: &[u8]) -> Option<&str> {
    // `meta` starts with a version and flags.
    let metas = boxes(moov).flat_map(|(name, body)| match &name {
        b"udta" => boxes(body).filter(|(name, _)| name == b"meta").map(|(_, meta)| meta).collect::<Vec<_>>(),
        b"meta" => vec![body],
        _ => Vec::new(),
    });
    metas.filter_map(|meta| child(meta.get(4..)?, b"ilst")).find_map(|list| {
        boxes(list).filter(|(name, _)| name == b"----").find_map(|(_, item)| {
            let named = child(item, b"name")?.get(4..)? == b"iTunSMPB";
            let text = child(item, b"data")?.get(8..)?;
            named.then(|| std::str::from_utf8(text).ok()).flatten()
        })
    })
}

fn per_second(scale: u32) -> f64 {
    f64::from(scale.max(1))
}

/// Ticks a second, as an `mvhd` or `mdhd` box gives them.
fn timescale(header: &[u8]) -> Option<u32> {
    number(header, if *header.first()? == 1 { 20 } else { 12 })
}

/// The boxes inside `data`, each with its name.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let mut size = u64::from(number(data, 0)?);
        let name = data.get(4..8)?.try_into().ok()?;
        let mut body = 8;
        match size {
            0 => size = data.len() as u64,
            1 => {
                size = long(data, 8)?;
                body = 16;
            }
            _ => {}
        }
        let size = usize::try_from(size).ok()?;
        let inside = data.get(body..size)?;
        data = &data[size..];
        Some((name, inside))
    })
}

fn child<'a>(data: &'a [u8], wanted: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data).find(|(name, _)| name == wanted).map(|(_, body)| body)
}

fn number(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn long(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    fn fixture() -> Vec<u8> {
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/tone.m4a")).unwrap()
    }

    #[test]
    fn a_damaged_or_foreign_file_has_no_edit() {
        let dir = TempDir::new();
        let path = dir.0.join("a.m4a");
        let whole = fixture();
        // Cut anywhere, and with each byte of its index spoilt in turn.
        for length in (0..whole.len()).step_by(7) {
            std::fs::write(&path, &whole[..length]).unwrap();
            audio_edit(&path);
        }
        let mut file = File::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/tone.m4a")).unwrap();
        let moov = index(&mut file).unwrap();
        for at in 0..moov.len() {
            for spoilt in [0x00, 0x01, 0xff] {
                let mut moov = moov.clone();
                moov[at] = spoilt;
                edit_of(&moov);
            }
        }
        std::fs::write(&path, b"RIFF\0\0\0\0WAVE").unwrap();
        assert_eq!(audio_edit(&path), None);
    }
}

#[cfg(test)]
mod smpb_tests {
    use super::*;
    use crate::testing::TempDir;
    use crate::{decode_file, probe};

    fn bx(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        out
    }

    /// The fixture, whose `moov` box is last, with an `iTunSMPB` tag added in
    /// the way iTunes writes it, and its edit list left out if `list` is false.
    fn tagged(text: &str, list: bool) -> Vec<u8> {
        let mut file = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/tone.m4a")).unwrap();
        let moov = file.windows(4).position(|w| w == b"moov").unwrap() - 4;
        assert_eq!(moov + number(&file, moov).unwrap() as usize, file.len(), "moov is the last box");
        if !list {
            let edts = file.windows(4).position(|w| w == b"edts").unwrap();
            file[edts..edts + 4].copy_from_slice(b"free");
        }
        let mut data = vec![0, 0, 0, 1, 0, 0, 0, 0];
        data.extend_from_slice(text.as_bytes());
        let mut name = vec![0; 4];
        name.extend_from_slice(b"iTunSMPB");
        let mut mean = vec![0; 4];
        mean.extend_from_slice(b"com.apple.iTunes");
        let item = bx(b"----", &[bx(b"mean", &mean), bx(b"name", &name), bx(b"data", &data)].concat());
        let mut meta = vec![0; 4];
        meta.extend(bx(b"ilst", &item));
        let udta = bx(b"udta", &bx(b"meta", &meta));
        file.extend_from_slice(&udta);
        let size = (file.len() - moov) as u32;
        file[moov..moov + 4].copy_from_slice(&size.to_be_bytes());
        file
    }

    fn smpb(delay: u64, padding: u64, count: u64) -> String {
        format!(" 00000000 {delay:08X} {padding:08X} {count:016X} 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000")
    }

    fn write(dir: &TempDir, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.0.join("a.m4a");
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// The length of the sound in the fixture is 11 025 frames at 44.1 kHz,
    /// after 1 024 frames of the encoder's delay.
    #[test]
    fn the_tag_trims_a_file_that_has_no_edit_list() {
        let dir = TempDir::new();
        let path = write(&dir, &tagged(&smpb(1024, 0, 11_025), false));
        let audio = decode_file(&path).unwrap();
        assert_eq!(audio.frames(), 11_025);
        let start = audio.left()[..88].iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
        assert!(start > 0.05, "the tone starts at once, not after silence: {start}");
        assert_eq!(probe(&path).unwrap().duration, Some(0.25));
    }

    #[test]
    fn an_edit_list_is_trusted_over_the_tag_so_nothing_is_trimmed_twice() {
        let dir = TempDir::new();
        let path = write(&dir, &tagged(&smpb(3000, 0, 5_000), true));
        assert_eq!(decode_file(&path).unwrap().frames(), 11_025);
    }

    #[test]
    fn a_tag_that_says_nothing_or_cannot_be_right_is_left_alone() {
        let dir = TempDir::new();
        let whole = decode_file(&write(&dir, &tagged(" 00000000 00000000 00000000 0000000000000000", false))).unwrap().frames();
        let plain = {
            let mut file = tagged("", false);
            let _ = &mut file;
            decode_file(&write(&dir, &file)).unwrap().frames()
        };
        assert_eq!(whole, plain);
        assert!(whole > 11_025);
        // More sound than the file holds, and too few fields.
        for text in [smpb(1024, 0, 9_999_999), " 00000000 00000400".to_string(), "not numbers at all here".to_string()] {
            assert_eq!(decode_file(&write(&dir, &tagged(&text, false))).unwrap().frames(), whole, "{text}");
        }
    }

    #[test]
    fn a_tag_counted_at_another_rate_than_the_sound_is_left_alone() {
        // The file's media timescale is 44 100; the tag's figures are in frames
        // of that, so a decoder that gives another rate must not use them.
        let moov = {
            let file = tagged(&smpb(1024, 0, 11_025), false);
            let at = file.windows(4).position(|w| w == b"moov").unwrap() + 4;
            file[at..].to_vec()
        };
        let edit = edit_of(&moov).unwrap();
        assert_eq!(edit.counted_at, Some(44_100));
        assert!(edit.applies_at(44_100) && !edit.applies_at(22_050));
    }
}
