//! Audio ready to be played at the engine's sample rate: short files in
//! memory, long ones as working copies on disk.

use ld_core::{Clip, StretchMarker};
use ld_media::{AudioData, MediaError, Peaks, Pieces, Samples, open, resample, stretch_part, stretch_pieces};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The longest file that is held in memory, in seconds: about 115 MB for
/// stereo at 48 kHz. Longer ones are played from disk.
const MEMORY_SECONDS: usize = 5 * 60;

pub struct LoadedMedia {
    /// At the library's sample rate.
    pub audio: Samples,
    pub peaks: Peaks,
    /// Properties of the file itself.
    pub source_rate: u32,
    /// Channels kept from the file: one or two.
    pub source_channels: u16,
    pub source_duration: f64,
    /// Channels in the file itself.
    pub file_channels: u16,
    /// Whether all of more than two channels were mixed into these.
    pub mix_down: bool,
}

impl LoadedMedia {
    /// Audio that is already in memory, converted if it needs to be.
    pub fn new(source: AudioData, engine_rate: u32) -> Self {
        let source_rate = source.sample_rate();
        let source_channels = source.channel_count() as u16;
        let source_duration = source.duration();
        let audio = if source_rate == engine_rate { source } else { resample(&source, engine_rate) };
        let peaks = Peaks::new(&audio);
        let (audio, file_channels, mix_down) = (Samples::Memory(audio), source_channels, false);
        Self { audio, peaks, source_rate, source_channels, source_duration, file_channels, mix_down }
    }

    /// Decodes, converts and analyses a file. Slow for long files, so call it
    /// off the UI thread.
    /// `mix_down` mixes all the channels of a file that has more than two,
    /// instead of keeping the first two.
    pub fn load(path: &Path, engine_rate: u32, mix_down: bool) -> Result<Self, MediaError> {
        Self::load_with_limit(path, engine_rate, mix_down, MEMORY_SECONDS * engine_rate as usize)
    }

    /// The copy `key` names: played `speed` times as fast and moved by `pitch`
    /// semitones, faster or slower between its stretch markers, or `None` if
    /// `keep_going` stopped it. With a `part` (seconds of the file), the copy
    /// is of only that and starts at its start. Slow: call it off the UI
    /// thread.
    pub fn stretched(&self, key: &StretchKey, keep_going: &dyn Fn() -> bool) -> Result<Option<Self>, MediaError> {
        let (speed, pitch) = (key.speed(), key.pitch());
        let rate = f64::from(self.audio.sample_rate());
        let memory_frames = MEMORY_SECONDS * self.audio.sample_rate() as usize;
        let frames = match key.part() {
            Some((from, to)) => (from.max(0.0) * rate).round() as usize..(to.max(0.0) * rate).round() as usize,
            None => 0..self.audio.frames(),
        };
        let made = if key.markers.is_empty() {
            stretch_part(&self.audio, frames, speed, pitch, memory_frames, keep_going)?
        } else {
            let (starts, speeds) = marker_pieces(&key.markers(), speed, frames.start, rate);
            let pieces = Pieces { starts: &starts, speeds: &speeds };
            stretch_pieces(&self.audio, frames, pieces, pitch, memory_frames, keep_going)?
        };
        let Some((audio, peaks)) = made else {
            return Ok(None);
        };
        Ok(Some(Self { audio, peaks, ..*self }))
    }

    /// [`load`](Self::load), keeping at most `memory_frames` frames in memory.
    /// A longer file is played from disk.
    pub fn load_with_limit(path: &Path, engine_rate: u32, mix_down: bool, memory_frames: usize) -> Result<Self, MediaError> {
        let file = open(path, engine_rate, mix_down, memory_frames)?;
        Ok(Self {
            source_rate: file.source_rate,
            source_channels: file.audio.channel_count() as u16,
            source_duration: file.source_frames as f64 / f64::from(file.source_rate),
            file_channels: file.file_channels,
            mix_down,
            audio: file.audio,
            peaks: file.peaks,
        })
    }
}

/// The pieces a copy with stretch markers is made in, from frame `base` of
/// the file: the input frames, from the part's start, where each begins, and
/// its speed.
fn marker_pieces(markers: &[StretchMarker], speed: f64, base: usize, rate: f64) -> (Vec<usize>, Vec<f64>) {
    let speed_after = |i: Option<usize>| match i.map(|i| (markers.get(i), markers.get(i + 1))) {
        Some((Some(a), Some(b))) => speed * (b.source - a.source) / (b.at - a.at),
        _ => speed,
    };
    let from = base as f64 / rate;
    let before = markers.partition_point(|m| m.source <= from);
    let (mut starts, mut speeds) = (vec![0], vec![speed_after(before.checked_sub(1))]);
    for (i, m) in markers.iter().enumerate().skip(before) {
        starts.push(((m.source * rate).round() as usize).saturating_sub(base));
        speeds.push(speed_after(Some(i)));
    }
    (starts, speeds)
}

/// Keyed by path: ids are only unique within one project, files are not.
/// Cloning is cheap (the audio is shared), for rendering on another thread.
#[derive(Clone)]
pub struct MediaLibrary {
    sample_rate: u32,
    items: HashMap<PathBuf, Arc<LoadedMedia>>,
    /// Stretched and pitch-shifted copies, made from `items`.
    stretched: HashMap<StretchKey, Arc<LoadedMedia>>,
}

/// One stretched copy of a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StretchKey {
    pub path: PathBuf,
    speed: u64,
    pitch: u64,
    /// Only this stretch of the file, as the bits of its start and end in
    /// seconds.
    part: Option<(u64, u64)>,
    /// The clip's stretch markers, as the bits of each one's place in the
    /// file and in unit time.
    pub(crate) markers: Vec<(u64, u64)>,
}

impl StretchKey {
    pub fn new(path: &Path, speed: f64, pitch: f64) -> Self {
        Self { path: path.to_path_buf(), speed: speed.to_bits(), pitch: pitch.to_bits(), part: None, markers: Vec::new() }
    }

    /// The same copy, but of only `part` (seconds of the file).
    pub fn with_part(mut self, part: Option<(f64, f64)>) -> Self {
        self.part = part.map(|(from, to)| (from.to_bits(), to.to_bits()));
        self
    }

    pub fn of(path: &Path, clip: &Clip) -> Self {
        let mut key = Self::new(path, clip.speed, clip.pitch).with_part(clip.part);
        key.markers = clip.stretch_markers.iter().map(|m| (m.source.to_bits(), m.at.to_bits())).collect();
        key
    }

    pub fn markers(&self) -> Vec<StretchMarker> {
        self.markers.iter().map(|&(source, at)| StretchMarker { source: f64::from_bits(source), at: f64::from_bits(at) }).collect()
    }

    pub fn part(&self) -> Option<(f64, f64)> {
        self.part.map(|(from, to)| (f64::from_bits(from), f64::from_bits(to)))
    }

    pub fn speed(&self) -> f64 {
        f64::from_bits(self.speed)
    }

    pub fn pitch(&self) -> f64 {
        f64::from_bits(self.pitch)
    }
}

impl MediaLibrary {
    pub fn new(sample_rate: u32) -> Self {
        Self { sample_rate, items: HashMap::new(), stretched: HashMap::new() }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn get(&self, path: &Path) -> Option<&Arc<LoadedMedia>> {
        self.items.get(path)
    }

    /// What `clip`, which plays `path`, plays: the file itself, or its
    /// stretched copy once that is made.
    pub fn for_clip(&self, path: &Path, clip: &Clip) -> Option<&Arc<LoadedMedia>> {
        if clip.is_stretched() { self.stretched.get(&StretchKey::of(path, clip)) } else { self.get(path) }
    }

    pub fn stretched_count(&self) -> usize {
        self.stretched.len()
    }

    pub fn has_stretched(&self, key: &StretchKey) -> bool {
        self.stretched.contains_key(key)
    }

    /// Has the audio of `from` for `to` as well, which is a copy of it, so that
    /// it need not be loaded again.
    pub fn alias(&mut self, from: &Path, to: &Path) {
        if let Some(media) = self.items.get(from).cloned() {
            self.items.insert(to.to_path_buf(), media);
        }
        let stretched: Vec<_> = self
            .stretched
            .iter()
            .filter(|(key, _)| key.path == from)
            .map(|(key, media)| (StretchKey { path: to.to_path_buf(), ..key.clone() }, media.clone()))
            .collect();
        self.stretched.extend(stretched);
    }

    /// Lets go of every file `keep` refuses, which frees its memory or deletes
    /// its working copy once nothing is playing it.
    pub fn retain(&mut self, keep: impl Fn(&Path) -> bool) {
        self.items.retain(|path, _| keep(path));
        self.stretched.retain(|key, _| keep(&key.path));
    }

    /// Lets go of every stretched copy `keep` refuses.
    pub fn retain_stretched(&mut self, keep: impl Fn(&StretchKey) -> bool) {
        self.stretched.retain(|key, _| keep(key));
    }

    /// `media` must have been prepared for this library's sample rate.
    pub fn insert_stretched(&mut self, key: StretchKey, media: LoadedMedia) {
        debug_assert_eq!(media.audio.sample_rate(), self.sample_rate);
        self.stretched.insert(key, Arc::new(media));
    }

    /// `media` must have been prepared for this library's sample rate.
    pub fn insert(&mut self, path: PathBuf, media: LoadedMedia) {
        debug_assert_eq!(media.audio.sample_rate(), self.sample_rate);
        self.items.insert(path, Arc::new(media));
    }
}
