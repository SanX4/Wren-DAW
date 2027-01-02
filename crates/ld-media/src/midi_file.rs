//! Reads standard MIDI files (`.mid`): their notes, sustain pedal, pitch bend,
//! controllers, aftertouch and program changes, timed in seconds through the
//! file's tempo changes.

use crate::MediaError;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;

/// Larger files are refused rather than read into memory.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Tempo when a file gives none: 120 BPM.
const DEFAULT_TEMPO: u32 = 500_000;

/// A note read from a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileNote {
    pub pitch: u8,
    pub velocity: u8,
    /// Seconds from the start of the file.
    pub start: f64,
    pub length: f64,
}

/// Pitch bend's number among the [`FileControl`]s. 0 to 127 are controllers.
/// The numbers are the same as `ld_core::midi`'s.
pub const PITCH_BEND: u8 = 128;
/// Channel aftertouch.
pub const CHANNEL_PRESSURE: u8 = 129;
/// A program change.
pub const PROGRAM: u8 = 130;
/// Key aftertouch, with the key in the value: `key << 7 | pressure`.
pub const KEY_PRESSURE: u8 = 131;

/// The pedal, pitch wheel or a controller moving.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileControl {
    /// Seconds from the start of the file.
    pub time: f64,
    /// A MIDI controller, [`PITCH_BEND`], [`CHANNEL_PRESSURE`], [`PROGRAM`] or
    /// [`KEY_PRESSURE`].
    pub number: u8,
    /// 0 to 127, or 0 to 16383 for pitch bend and key pressure.
    pub value: u16,
}

/// The notes of one track of the file, on one MIDI channel.
#[derive(Clone, Debug, PartialEq)]
pub struct FilePart {
    pub name: String,
    /// 0 to 15. Channel 9 (shown as 10) is drums by convention.
    pub channel: u8,
    pub notes: Vec<FileNote>,
    /// In order of time.
    pub controls: Vec<FileControl>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MidiFile {
    /// Parts with at least one note, in the file's order.
    pub parts: Vec<FilePart>,
    /// The tempo at the start of the file, in beats per minute.
    pub tempo_bpm: f64,
    /// Where the tempo changes after the start: quarter notes from the start,
    /// and beats per minute from there.
    pub tempo_changes: Vec<(f64, f64)>,
    /// The time signatures: quarter notes from the start, and the beats in a
    /// bar and the kind of note a beat is from there.
    pub signatures: Vec<(f64, u32, u32)>,
    /// Where the last note ends, in seconds.
    pub length: f64,
}

pub fn read_midi_file(path: &Path) -> Result<MidiFile, MediaError> {
    if std::fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(MediaError::TooLarge);
    }
    parse_midi(&std::fs::read(path)?)
}

fn bad(why: &str) -> MediaError {
    MediaError::Decode(format!("not a readable MIDI file: {why}"))
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, MediaError> {
        let b = *self.data.get(self.at).ok_or_else(|| bad("it ends too soon"))?;
        self.at += 1;
        Ok(b)
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], MediaError> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.data.len()).ok_or_else(|| bad("it ends too soon"))?;
        let out = &self.data[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn u16(&mut self) -> Result<u16, MediaError> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, MediaError> {
        let b = self.bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A variable-length number, as used for times and lengths.
    fn vlq(&mut self) -> Result<u32, MediaError> {
        let mut value = 0_u32;
        for _ in 0..4 {
            let b = self.byte()?;
            value = (value << 7) | u32::from(b & 0x7F);
            if b & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(bad("a number is too long"))
    }

    fn done(&self) -> bool {
        self.at >= self.data.len()
    }
}

/// A note as found, in ticks.
struct TickNote {
    pitch: u8,
    velocity: u8,
    start: u64,
    end: u64,
}

struct TrackRead {
    name: String,
    /// By channel.
    notes: BTreeMap<u8, Vec<TickNote>>,
    /// By channel, as `(tick, number, value)`.
    controls: BTreeMap<u8, Vec<(u64, u8, u16)>>,
    tempos: Vec<(u64, u32)>,
    /// As `(tick, beats in a bar, the note a beat is)`.
    signatures: Vec<(u64, u32, u32)>,
}

fn read_track(data: &[u8]) -> Result<TrackRead, MediaError> {
    let mut r = Reader { data, at: 0 };
    let mut tick = 0_u64;
    let mut status = 0_u8;
    let mut name = String::new();
    let mut notes: BTreeMap<u8, Vec<TickNote>> = BTreeMap::new();
    let mut controls: BTreeMap<u8, Vec<(u64, u8, u16)>> = BTreeMap::new();
    // Notes sounding, by channel and pitch: their start and velocity, oldest first.
    let mut open: HashMap<(u8, u8), VecDeque<(u64, u8)>> = HashMap::new();
    let mut tempos = Vec::new();
    let mut signatures = Vec::new();
    while !r.done() {
        tick += u64::from(r.vlq()?);
        let mut first = r.byte()?;
        if first < 0x80 {
            // Running status: the byte read is the first data byte.
            if status == 0 {
                return Err(bad("data without a status"));
            }
            r.at -= 1;
            first = status;
        }
        match first {
            0xFF => {
                let kind = r.byte()?;
                let length = r.vlq()? as usize;
                let body = r.bytes(length)?;
                match kind {
                    0x03 if name.is_empty() => name = String::from_utf8_lossy(body).trim().to_string(),
                    0x51 if body.len() == 3 => {
                        let micros = u32::from(body[0]) << 16 | u32::from(body[1]) << 8 | u32::from(body[2]);
                        if micros > 0 {
                            tempos.push((tick, micros));
                        }
                    }
                    0x58 if body.len() >= 2 && body[0] > 0 && body[1] <= 5 => {
                        signatures.push((tick, u32::from(body[0]), 1 << body[1]));
                    }
                    0x2F => break,
                    _ => {}
                }
            }
            0xF0 | 0xF7 => {
                let length = r.vlq()? as usize;
                r.bytes(length)?;
            }
            0xF1..=0xFE => return Err(bad("an unexpected system message")),
            _ => {
                status = first;
                let channel = first & 0x0F;
                let kind = first & 0xF0;
                let data_bytes = if matches!(kind, 0xC0 | 0xD0) { 1 } else { 2 };
                let d = r.bytes(data_bytes)?;
                let (key, value) = (d[0] & 0x7F, d.get(1).map_or(0, |v| v & 0x7F));
                match kind {
                    0x90 if value > 0 => open.entry((channel, key)).or_default().push_back((tick, value)),
                    0x80 | 0x90 => {
                        if let Some((start, velocity)) = open.get_mut(&(channel, key)).and_then(VecDeque::pop_front) {
                            notes.entry(channel).or_default().push(TickNote { pitch: key, velocity, start, end: tick });
                        }
                    }
                    // Controllers from 120 up change how a device listens.
                    0xB0 if key < 120 => controls.entry(channel).or_default().push((tick, key, u16::from(value))),
                    0xE0 => controls.entry(channel).or_default().push((tick, PITCH_BEND, u16::from(value) << 7 | u16::from(key))),
                    0xD0 => controls.entry(channel).or_default().push((tick, CHANNEL_PRESSURE, u16::from(key))),
                    0xC0 => controls.entry(channel).or_default().push((tick, PROGRAM, u16::from(key))),
                    0xA0 => controls.entry(channel).or_default().push((tick, KEY_PRESSURE, u16::from(key) << 7 | u16::from(value))),
                    _ => {}
                }
            }
        }
    }
    // Notes never let go end with the track.
    for ((channel, pitch), starts) in open {
        for (start, velocity) in starts {
            notes.entry(channel).or_default().push(TickNote { pitch, velocity, start, end: tick.max(start) });
        }
    }
    Ok(TrackRead { name, notes, controls, tempos, signatures })
}

/// Converts ticks to seconds through the tempo changes.
struct TempoMap {
    /// `(tick, seconds at that tick, microseconds per quarter from there)`.
    points: Vec<(u64, f64, u32)>,
    ticks_per_quarter: f64,
    /// For files timed in frames rather than beats.
    seconds_per_tick: Option<f64>,
}

impl TempoMap {
    fn new(mut tempos: Vec<(u64, u32)>, division: u16) -> Self {
        if division & 0x8000 != 0 {
            let frames = f64::from(-(((division >> 8) as u8) as i8));
            let per_frame = f64::from(division & 0xFF);
            let seconds_per_tick = Some(1.0 / (frames * per_frame).max(1.0));
            return Self { points: vec![(0, 0.0, DEFAULT_TEMPO)], ticks_per_quarter: 1.0, seconds_per_tick };
        }
        let ticks_per_quarter = f64::from(division.max(1));
        tempos.sort_by_key(|&(tick, _)| tick);
        let mut points = vec![(0_u64, 0.0, DEFAULT_TEMPO)];
        for (tick, micros) in tempos {
            let &(last_tick, last_seconds, last_micros) = points.last().unwrap_or(&(0, 0.0, DEFAULT_TEMPO));
            let seconds = last_seconds + (tick - last_tick) as f64 * f64::from(last_micros) / 1e6 / ticks_per_quarter;
            if tick == last_tick {
                points.pop();
            }
            points.push((tick, seconds, micros));
        }
        Self { points, ticks_per_quarter, seconds_per_tick: None }
    }

    fn seconds(&self, tick: u64) -> f64 {
        if let Some(per_tick) = self.seconds_per_tick {
            return tick as f64 * per_tick;
        }
        let i = self.points.partition_point(|p| p.0 <= tick).saturating_sub(1);
        let (from, seconds, micros) = self.points[i];
        seconds + (tick - from) as f64 * f64::from(micros) / 1e6 / self.ticks_per_quarter
    }

    /// The changes after the start, as `(quarter notes, bpm)`.
    fn changes(&self) -> Vec<(f64, f64)> {
        if self.seconds_per_tick.is_some() {
            return Vec::new();
        }
        self.points.iter().filter(|p| p.0 > 0).map(|p| (p.0 as f64 / self.ticks_per_quarter, 60e6 / f64::from(p.2.max(1)))).collect()
    }

    fn start_bpm(&self) -> f64 {
        let micros = self.points.iter().take_while(|p| p.0 == 0).last().map_or(DEFAULT_TEMPO, |p| p.2);
        60e6 / f64::from(micros)
    }
}

pub fn parse_midi(data: &[u8]) -> Result<MidiFile, MediaError> {
    let mut r = Reader { data, at: 0 };
    if r.bytes(4).ok() != Some(b"MThd") {
        return Err(bad("it does not start with a MIDI header"));
    }
    let header_length = r.u32()? as usize;
    if header_length < 6 {
        return Err(bad("its header is too short"));
    }
    let _format = r.u16()?;
    let count = r.u16()?;
    let division = r.u16()?;
    r.bytes(header_length - 6)?;

    let mut tracks = Vec::new();
    while tracks.len() < usize::from(count) && !r.done() {
        let kind = r.bytes(4)?;
        let length = r.u32()? as usize;
        // A truncated last track is read as far as it goes.
        let length = length.min(data.len() - r.at);
        let body = r.bytes(length)?;
        if kind == b"MTrk" {
            tracks.push(read_track(body)?);
        }
    }
    let tempo = TempoMap::new(tracks.iter().flat_map(|t| t.tempos.iter().copied()).collect(), division);

    let mut signatures = Vec::new();
    if tempo.seconds_per_tick.is_none() {
        signatures = tracks.iter().flat_map(|t| &t.signatures).map(|&(tick, n, d)| (tick as f64 / tempo.ticks_per_quarter, n, d)).collect();
        signatures.sort_by(|a: &(f64, u32, u32), b| a.0.total_cmp(&b.0));
    }

    // Controllers kept in a track of their own go with the notes of their channel.
    let mut alone: BTreeMap<u8, Vec<(u64, u8, u16)>> = BTreeMap::new();
    for track in &mut tracks {
        for (&channel, controls) in &mut track.controls {
            if !track.notes.contains_key(&channel) {
                alone.entry(channel).or_default().append(controls);
            }
        }
    }

    let mut parts = Vec::new();
    let mut length = 0.0_f64;
    for (index, mut track) in tracks.into_iter().enumerate() {
        let several = track.notes.len() > 1;
        for (channel, tick_notes) in track.notes {
            let mut notes: Vec<FileNote> = tick_notes
                .iter()
                .map(|n| {
                    let start = tempo.seconds(n.start);
                    FileNote { pitch: n.pitch, velocity: n.velocity.max(1), start, length: tempo.seconds(n.end) - start }
                })
                .collect();
            notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
            length = notes.iter().fold(length, |l, n| l.max(n.start + n.length));
            let base = if track.name.is_empty() { format!("Track {}", index + 1) } else { track.name.clone() };
            let name = if several { format!("{base} (channel {})", channel + 1) } else { base };
            let mut moves = track.controls.remove(&channel).unwrap_or_default();
            moves.extend(alone.get(&channel).into_iter().flatten());
            moves.sort_by_key(|&(tick, ..)| tick);
            let controls = moves.into_iter().map(|(tick, number, value)| FileControl { time: tempo.seconds(tick), number, value }).collect();
            parts.push(FilePart { name, channel, notes, controls });
        }
    }
    Ok(MidiFile { parts, tempo_bpm: tempo.start_bpm(), tempo_changes: tempo.changes(), signatures, length })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vlq(mut value: u32) -> Vec<u8> {
        let mut out = vec![(value & 0x7F) as u8];
        value >>= 7;
        while value > 0 {
            out.insert(0, (value & 0x7F) as u8 | 0x80);
            value >>= 7;
        }
        out
    }

    fn chunk(kind: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = kind.to_vec();
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
        out
    }

    /// Events as `(delta ticks, bytes)`.
    fn track(events: &[(u32, &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        for (delta, bytes) in events {
            body.extend(vlq(*delta));
            body.extend(*bytes);
        }
        body.extend([0, 0xFF, 0x2F, 0]);
        chunk(b"MTrk", &body)
    }

    fn file(format: u16, division: u16, tracks: &[Vec<u8>]) -> Vec<u8> {
        let mut header = Vec::new();
        header.extend(format.to_be_bytes());
        header.extend((tracks.len() as u16).to_be_bytes());
        header.extend(division.to_be_bytes());
        let mut out = chunk(b"MThd", &header);
        for t in tracks {
            out.extend(t);
        }
        out
    }

    #[test]
    fn notes_are_timed_through_tempo_changes() {
        // 480 ticks a beat. 120 BPM, then 60 BPM from beat 2.
        let tempo_track = track(&[(0, &[0xFF, 0x51, 3, 0x07, 0xA1, 0x20]), (960, &[0xFF, 0x51, 3, 0x0F, 0x42, 0x40])]);
        let notes = track(&[
            (0, &[0xFF, 0x03, 4, b'B', b'a', b's', b's']),
            (0, &[0x90, 40, 100]),
            (480, &[40, 0]), // running status, velocity 0 is a release
            (480, &[0x90, 43, 80]),
            (480, &[0x80, 43, 0]),
        ]);
        let midi = parse_midi(&file(1, 480, &[tempo_track, notes])).unwrap();
        assert_eq!(midi.tempo_bpm, 120.0);
        assert_eq!(midi.tempo_changes, [(2.0, 60.0)], "in quarter notes from the start");
        assert_eq!(midi.parts.len(), 1, "the tempo track has no notes");
        let part = &midi.parts[0];
        assert_eq!((part.name.as_str(), part.channel), ("Bass", 0));
        assert_eq!(part.notes[0], FileNote { pitch: 40, velocity: 100, start: 0.0, length: 0.5 });
        assert_eq!(part.notes[1], FileNote { pitch: 43, velocity: 80, start: 1.0, length: 1.0 }, "a beat at 60 BPM is a second");
        assert_eq!(midi.length, 2.0);
    }

    #[test]
    fn time_signatures_are_read_in_quarter_notes() {
        // 3/4, then 7/8 after two bars, and one that says nothing usable.
        let signatures = track(&[
            (0, &[0xFF, 0x58, 4, 3, 2, 24, 8]),
            (2880, &[0xFF, 0x58, 4, 7, 3, 24, 8]),
            (480, &[0xFF, 0x58, 4, 0, 9, 24, 8]),
        ]);
        let midi = parse_midi(&file(1, 480, &[signatures])).unwrap();
        assert_eq!(midi.signatures, [(0.0, 3, 4), (6.0, 7, 8)]);
    }

    #[test]
    fn a_single_track_file_is_split_by_channel_and_held_notes_end_with_it() {
        let notes = track(&[
            (0, &[0x90, 60, 90]),
            (0, &[0x99, 36, 110]), // drums
            (240, &[0x89, 36, 0]),
            (240, &[0xC0, 5]), // a program change has one data byte
            (0, &[0xF0, 2, 0x7E, 0xF7]),
            (480, &[0x91, 72, 64]), // never released
        ]);
        let midi = parse_midi(&file(0, 480, &[notes])).unwrap();
        let names: Vec<&str> = midi.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Track 1 (channel 1)", "Track 1 (channel 2)", "Track 1 (channel 10)"]);
        assert_eq!(
            midi.parts[0].notes,
            vec![FileNote { pitch: 60, velocity: 90, start: 0.0, length: 1.0 }],
            "a note never released lasts until the track ends"
        );
        assert_eq!(midi.parts[2].notes, vec![FileNote { pitch: 36, velocity: 110, start: 0.0, length: 0.25 }]);
        assert_eq!(midi.parts[1].notes[0].start, 1.0);
    }

    #[test]
    fn the_pedal_pitch_bend_and_controllers_are_read() {
        let notes = track(&[
            (0, &[0x90, 60, 90]),
            (0, &[0xB0, 64, 127]),
            (240, &[0xE0, 0, 96]),
            (240, &[0x80, 60, 0]),
            (0, &[0xB0, 123, 0]), // all notes off is not playing
            (480, &[0xB0, 64, 0]),
        ]);
        // A pedal kept in a track of its own goes with the notes of its channel.
        let feet = track(&[(480, &[0xB0, 1, 30])]);
        let midi = parse_midi(&file(1, 480, &[notes, feet])).unwrap();
        assert_eq!(midi.parts.len(), 1);
        let control = |time, number, value| FileControl { time, number, value };
        assert_eq!(
            midi.parts[0].controls,
            vec![control(0.0, 64, 127), control(0.25, PITCH_BEND, 12288), control(0.5, 1, 30), control(1.0, 64, 0)]
        );
    }

    #[test]
    fn aftertouch_and_program_changes_are_read() {
        let notes = track(&[
            (0, &[0xC2, 5]),
            (0, &[0x92, 60, 90]),
            (240, &[0xD2, 80]),
            (0, &[0xA2, 60, 40]),
            (240, &[0x82, 60, 0]),
        ]);
        let midi = parse_midi(&file(0, 480, &[notes])).unwrap();
        let control = |time, number, value| FileControl { time, number, value };
        assert_eq!(
            midi.parts[0].controls,
            vec![control(0.0, PROGRAM, 5), control(0.25, CHANNEL_PRESSURE, 80), control(0.25, KEY_PRESSURE, 60 << 7 | 40)]
        );
    }

    #[test]
    fn broken_files_are_errors() {
        assert!(parse_midi(b"RIFF....").is_err());
        assert!(parse_midi(&file(1, 480, &[])[..10]).is_err());
        let garbage = chunk(b"MTrk", &[0x00, 0x40, 0x40]); // data with no status
        assert!(parse_midi(&file(1, 480, &[garbage])).is_err());
        let empty = parse_midi(&file(1, 480, &[])).unwrap();
        assert!(empty.parts.is_empty());
    }
}
