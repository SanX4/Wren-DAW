//! Decoded audio held in memory at the engine's sample rate.

use ld_media::{AudioData, MediaError, Peaks, decode_channels, resample};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct LoadedMedia {
    /// At the library's sample rate.
    pub audio: AudioData,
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
    pub fn new(source: AudioData, engine_rate: u32) -> Self {
        let source_rate = source.sample_rate();
        let source_channels = source.channel_count() as u16;
        let source_duration = source.duration();
        let audio = if source_rate == engine_rate { source } else { resample(&source, engine_rate) };
        let peaks = Peaks::new(&audio);
        let (file_channels, mix_down) = (source_channels, false);
        Self { audio, peaks, source_rate, source_channels, source_duration, file_channels, mix_down }
    }

    /// Decodes, converts and analyses a file. Slow for long files, so call it
    /// off the UI thread.
    /// `mix_down` mixes all the channels of a file that has more than two,
    /// instead of keeping the first two.
    pub fn load(path: &Path, engine_rate: u32, mix_down: bool) -> Result<Self, MediaError> {
        let decoded = decode_channels(path, mix_down)?;
        Ok(Self { file_channels: decoded.file_channels, mix_down, ..Self::new(decoded.audio, engine_rate) })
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

    /// `media` must have been prepared for this library's sample rate.
    pub fn insert(&mut self, path: PathBuf, media: LoadedMedia) {
        debug_assert_eq!(media.audio.sample_rate(), self.sample_rate);
        self.items.insert(path, Arc::new(media));
    }
}
