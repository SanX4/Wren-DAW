//! Audio ready to be played at the engine's sample rate: short files in
//! memory, long ones as working copies on disk.

use ld_media::{AudioData, MediaError, Peaks, Samples, open, resample};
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

/// Keyed by path: ids are only unique within one project, files are not.
/// Cloning is cheap (the audio is shared), for rendering on another thread.
#[derive(Clone)]
pub struct MediaLibrary {
    sample_rate: u32,
    items: HashMap<PathBuf, Arc<LoadedMedia>>,
}

impl MediaLibrary {
    pub fn new(sample_rate: u32) -> Self {
        Self { sample_rate, items: HashMap::new() }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn get(&self, path: &Path) -> Option<&Arc<LoadedMedia>> {
        self.items.get(path)
    }

    /// Lets go of every file `keep` refuses, which frees its memory or deletes
    /// its working copy once nothing is playing it.
    pub fn retain(&mut self, keep: impl Fn(&Path) -> bool) {
        self.items.retain(|path, _| keep(path));
    }

    /// `media` must have been prepared for this library's sample rate.
    pub fn insert(&mut self, path: PathBuf, media: LoadedMedia) {
        debug_assert_eq!(media.audio.sample_rate(), self.sample_rate);
        self.items.insert(path, Arc::new(media));
    }
}
