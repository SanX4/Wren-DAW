//! Audio files: decoding, sample-rate conversion, working copies of long files,
//! waveform overviews and export.

mod decode;
mod disk;
mod downmix;
mod export;
mod export_stream;
mod flac;
mod midi_file;
mod mp4;
mod open;
mod opus;
mod peaks;
mod resample;
mod stretch;
mod wav;
#[cfg(windows)]
mod windows_encoder;

pub use decode::{Decoded, Probe, decode_channels, decode_file, probe};
pub use disk::{DiskAudio, DiskWriter};
pub use midi_file::{FileControl, FileNote, FilePart, MidiFile, parse_midi, read_midi_file};
pub use open::{Opened, Samples, open};
pub use peaks::{Extent, LivePeaks, Peaks};
pub use resample::resample;
pub use stretch::{Pieces, stretch, stretch_part, stretch_pieces};
pub use export_stream::{ExportWriter, Written};
pub use export::{ExportFormat, FLAC_MAX_RATE, FileType, MP3_BIT_RATES, MP3_RATES, write_audio};
pub use wav::{WavFormat, write_wav};

use std::fmt;

/// File extensions offered in import dialogs and accepted by drag and drop.
/// Standard MIDI files, which become MIDI items.
pub const MIDI_EXTENSIONS: &[&str] = &["mid", "midi", "smf"];
pub const IMPORT_EXTENSIONS: &[&str] = &["wav", "wave", "mp3", "flac", "ogg", "aif", "aiff", "m4a", "mp4", "aac", "opus"];

/// Decoded audio in memory: one `Vec` per channel, at most two channels.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioData {
    channels: Vec<Vec<f32>>,
    sample_rate: u32,
}

impl AudioData {
    /// Channels beyond the second are dropped; shorter ones are padded.
    pub fn new(mut channels: Vec<Vec<f32>>, sample_rate: u32) -> Self {
        channels.truncate(2);
        if channels.is_empty() {
            channels.push(Vec::new());
        }
        let frames = channels.iter().map(Vec::len).max().unwrap_or(0);
        for channel in &mut channels {
            channel.resize(frames, 0.0);
        }
        Self { channels, sample_rate: sample_rate.max(1) }
    }

    pub fn frames(&self) -> usize {
        self.channels[0].len()
    }

    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn duration(&self) -> f64 {
        self.frames() as f64 / f64::from(self.sample_rate)
    }

    pub fn channel(&self, index: usize) -> &[f32] {
        &self.channels[index]
    }

    /// The left channel; also the only channel of a mono file.
    pub fn left(&self) -> &[f32] {
        &self.channels[0]
    }

    /// The right channel, which for mono audio is the same as the left.
    pub fn right(&self) -> &[f32] {
        self.channels.get(1).unwrap_or(&self.channels[0])
    }
}

#[derive(Debug)]
pub enum MediaError {
    Io(std::io::Error),
    Unsupported(String),
    Decode(String),
    /// The file would need more memory than Wren is willing to use.
    TooLarge,
    /// The working copy of a long file could not be written.
    Cache(std::io::Error),
    Write(String),
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MediaError::Io(e) => write!(f, "file error: {e}"),
            MediaError::Unsupported(why) => write!(f, "unsupported audio file: {why}"),
            MediaError::Decode(why) => write!(f, "could not decode audio: {why}"),
            MediaError::TooLarge => write!(f, "audio file is too long to load into memory"),
            MediaError::Cache(e) => write!(f, "could not make a working copy in the temporary folder: {e}"),
            MediaError::Write(why) => write!(f, "could not write audio: {why}"),
        }
    }
}

impl std::error::Error for MediaError {}

impl From<std::io::Error> for MediaError {
    fn from(e: std::io::Error) -> Self {
        MediaError::Io(e)
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new() -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "ld-media-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
