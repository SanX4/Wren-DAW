//! The messages between Wren and a plugin's helper process, written as
//! length-prefixed frames of plain little-endian fields.

use soundcraft_dsp::{Category, ParamInfo, PluginInfo, Taper, Unit};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::{Mutex, OnceLock};

/// A frame larger than this is refused as damaged. Plugin settings can be
/// large, but not this large.
const LARGEST_FRAME: usize = 1 << 30;

// Wren to the helper.
pub const SETUP: u8 = 0;
pub const SAVE_STATE: u8 = 1;
pub const RESTORE_STATE: u8 = 2;
pub const OPEN_WINDOW: u8 = 3;
pub const CLOSE_WINDOW: u8 = 4;
pub const SET_UI_PARAM: u8 = 5;
pub const VALUE_TEXT: u8 = 6;
pub const QUIT: u8 = 7;

// The helper to Wren.
pub const READY: u8 = 0;
pub const FAILED: u8 = 1;
pub const STATE: u8 = 2;
pub const DONE: u8 = 3;
pub const OPENED: u8 = 4;
pub const TEXT: u8 = 5;
pub const EDITS: u8 = 6;
pub const STATE_CHANGED: u8 = 7;
pub const WINDOW_CLOSED: u8 = 8;
pub const SNAPSHOT: u8 = 9;

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn new(tag: u8) -> Self {
        Writer(vec![tag])
    }
    pub fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    pub fn bool(self, v: bool) -> Self {
        self.u8(u8::from(v))
    }
    pub fn u32(mut self, v: u32) -> Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn f32(mut self, v: f32) -> Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    pub fn bytes(mut self, v: &[u8]) -> Self {
        self = self.u32(v.len() as u32);
        self.0.extend(v);
        self
    }
    pub fn str(self, v: &str) -> Self {
        self.bytes(v.as_bytes())
    }
    pub fn opt_bytes(self, v: Option<&[u8]>) -> Self {
        match v {
            Some(v) => self.bool(true).bytes(v),
            None => self.bool(false),
        }
    }
    pub fn opt_str(self, v: Option<&str>) -> Self {
        self.opt_bytes(v.map(str::as_bytes))
    }
}

pub struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    /// The frame's tag and a reader for the rest.
    pub fn new(data: &'a [u8]) -> Option<(u8, Self)> {
        let (&tag, data) = data.split_first()?;
        Some((tag, Reader { data }))
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.data.len() < n {
            return None;
        }
        let (taken, rest) = self.data.split_at(n);
        self.data = rest;
        Some(taken)
    }
    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    pub fn bool(&mut self) -> Option<bool> {
        Some(self.u8()? != 0)
    }
    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    pub fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    pub fn str(&mut self) -> Option<String> {
        Some(String::from_utf8_lossy(self.bytes()?).into_owned())
    }
    pub fn opt_bytes(&mut self) -> Option<Option<&'a [u8]>> {
        Some(if self.bool()? { Some(self.bytes()?) } else { None })
    }
    pub fn opt_str(&mut self) -> Option<Option<String>> {
        Some(self.opt_bytes()?.map(|b| String::from_utf8_lossy(b).into_owned()))
    }
}

pub fn send(out: &mut impl Write, frame: &Writer) -> io::Result<()> {
    out.write_all(&(frame.0.len() as u32).to_le_bytes())?;
    out.write_all(&frame.0)?;
    out.flush()
}

pub fn receive(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    input.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 || length > LARGEST_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "damaged message"));
    }
    let mut frame = vec![0; length];
    input.read_exact(&mut frame)?;
    Ok(frame)
}

const CATEGORIES: [Category; 10] = [
    Category::Eq,
    Category::Dynamics,
    Category::PitchShift,
    Category::Reverb,
    Category::Delay,
    Category::Modulation,
    Category::Harmonic,
    Category::Dither,
    Category::Instrument,
    Category::Other,
];
const UNITS: [Unit; 11] = [
    Unit::None,
    Unit::Db,
    Unit::Hz,
    Unit::Ms,
    Unit::Percent,
    Unit::Ratio,
    Unit::Semitones,
    Unit::Cents,
    Unit::Seconds,
    Unit::Toggle,
    Unit::Choice,
];

fn index_of<T: PartialEq>(list: &[T], item: &T) -> u8 {
    list.iter().position(|x| x == item).unwrap_or(list.len() - 1) as u8
}

pub fn write_info(mut w: Writer, info: &PluginInfo) -> Writer {
    w = w
        .str(info.id)
        .str(info.name)
        .str(info.short_name)
        .u8(index_of(&CATEGORIES, &info.category))
        .bool(info.is_instrument)
        .bool(info.audiosuite)
        .u32(info.params.len() as u32);
    for p in info.params {
        w = w
            .str(p.id)
            .str(p.name)
            .f32(p.min)
            .f32(p.max)
            .f32(p.default)
            .u8(index_of(&UNITS, &p.unit))
            .bool(p.taper == Taper::Log)
            .u32(p.choices.len() as u32);
        for c in p.choices {
            w = w.str(c);
        }
    }
    w
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// Reads a plugin's description. The host libraries give it as `'static`, so it
/// is kept for the rest of the run, once for each different description.
pub fn read_info(r: &mut Reader) -> Option<&'static PluginInfo> {
    static SEEN: OnceLock<Mutex<HashMap<Vec<u8>, &'static PluginInfo>>> = OnceLock::new();
    let start = r.data;
    let info = parse_info(r)?;
    let used = &start[..start.len() - r.data.len()];
    let mut seen = SEEN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = seen.get(used) {
        return Some(known);
    }
    let kept: &'static PluginInfo = Box::leak(Box::new(info));
    seen.insert(used.to_vec(), kept);
    Some(kept)
}

fn parse_info(r: &mut Reader) -> Option<PluginInfo> {
    let (id, name, short_name) = (leak(r.str()?), leak(r.str()?), leak(r.str()?));
    let category = *CATEGORIES.get(usize::from(r.u8()?)).unwrap_or(&Category::Other);
    let (is_instrument, audiosuite) = (r.bool()?, r.bool()?);
    let count = r.u32()? as usize;
    let mut params = Vec::with_capacity(count.min(100_000));
    for _ in 0..count {
        let (id, name) = (leak(r.str()?), leak(r.str()?));
        let (min, max, default) = (r.f32()?, r.f32()?, r.f32()?);
        let unit = *UNITS.get(usize::from(r.u8()?)).unwrap_or(&Unit::None);
        let taper = if r.bool()? { Taper::Log } else { Taper::Linear };
        let choices = (0..r.u32()?).map(|_| r.str().map(leak)).collect::<Option<Vec<_>>>()?;
        params.push(ParamInfo { id, name, min, max, default, unit, taper, choices: Box::leak(choices.into_boxed_slice()) });
    }
    Some(PluginInfo {
        id,
        name,
        short_name,
        category,
        params: Box::leak(params.into_boxed_slice()),
        is_instrument,
        audiosuite,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_survives_the_trip_and_is_kept_once() {
        static CHOICES: [&str; 2] = ["Soft", "Hard"];
        static PARAMS: [ParamInfo; 1] = [ParamInfo {
            id: "knee",
            name: "Knee",
            min: 0.0,
            max: 1.0,
            default: 1.0,
            unit: Unit::Choice,
            taper: Taper::Linear,
            choices: &CHOICES,
        }];
        let info = PluginInfo {
            id: "vst3:1",
            name: "Squash",
            short_name: "Squash",
            category: Category::Dynamics,
            params: &PARAMS,
            is_instrument: false,
            audiosuite: true,
        };
        let frame = write_info(Writer::new(READY), &info).u32(7);
        let (tag, mut r) = Reader::new(&frame.0).unwrap();
        assert_eq!(tag, READY);
        let read = read_info(&mut r).unwrap();
        assert_eq!(*read, info);
        assert_eq!(r.u32(), Some(7), "the reader stops where the description ends");
        let (_, mut again) = Reader::new(&frame.0).unwrap();
        assert!(std::ptr::eq(read_info(&mut again).unwrap(), read));

        let mut buffer = Vec::new();
        send(&mut buffer, &Writer::new(SAVE_STATE).u32(3).opt_bytes(Some(b"abc"))).unwrap();
        let frame = receive(&mut buffer.as_slice()).unwrap();
        let (tag, mut r) = Reader::new(&frame).unwrap();
        assert_eq!((tag, r.u32(), r.opt_bytes()), (SAVE_STATE, Some(3), Some(Some(&b"abc"[..]))));
        assert!(receive(&mut &[0u8, 0, 0, 0][..]).is_err());
    }
}
