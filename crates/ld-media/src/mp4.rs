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
    let list = child(child(track, b"edts")?, b"elst")?;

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
        });
    }
    found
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
