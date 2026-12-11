//! Shared helpers: projects over synthetic audio, so no files or devices.

#![allow(dead_code)]

use ld_core::{ClipId, Project, TrackId};
use ld_engine::render::{RenderOptions, render};
use ld_engine::{LoadedMedia, MediaLibrary, StretchKey};
use ld_media::{AudioData, WavFormat, write_wav};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const SR: u32 = 48_000;

pub struct Fixture {
    pub project: Project,
    pub library: MediaLibrary,
    files: usize,
}

impl Fixture {
    pub fn new() -> Self {
        Self { project: Project::default(), library: MediaLibrary::new(SR), files: 0 }
    }

    /// Adds a track holding one clip of `samples` (mono) starting at `start`.
    pub fn track_with(&mut self, samples: Vec<f32>, start: f64) -> (TrackId, ClipId) {
        let track = self.project.add_track("");
        let clip = self.clip_on(track, samples, start);
        (track, clip)
    }

    pub fn clip_on(&mut self, track: TrackId, samples: Vec<f32>, start: f64) -> ClipId {
        self.files += 1;
        let path = PathBuf::from(format!("synthetic-{}.wav", self.files));
        let audio = AudioData::new(vec![samples], SR);
        let media = self.project.add_media(path.clone(), audio.duration(), 1, SR);
        self.library.insert(path, LoadedMedia::new(audio, SR));
        self.project.add_audio_clip(track, media, start).unwrap()
    }

    /// As [`Self::track_with`], but with the audio played from disk, as a long
    /// file's is.
    pub fn long_track_with(&mut self, samples: Vec<f32>, start: f64) -> (TrackId, ClipId) {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("wren-long-{}-{number}.wav", std::process::id()));
        let audio = AudioData::new(vec![samples], SR);
        write_wav(&path, &audio, WavFormat::Float32).unwrap();
        let loaded = LoadedMedia::load_with_limit(&path, SR, false, 0).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(loaded.audio.memory().is_none());
        let media = self.project.add_media(path.clone(), audio.duration(), 1, SR);
        self.library.insert(path, loaded);
        let track = self.project.add_track("");
        (track, self.project.add_audio_clip(track, media, start).unwrap())
    }

    /// Makes the stretched copy every stretched clip needs, as the editor
    /// does in the background.
    pub fn make_stretched(&mut self) {
        for key in ld_engine::render::stretching(&self.project, &self.library, 0.0, f64::MAX) {
            let made = self.library.get(&key.path).unwrap().stretched(key.speed(), key.pitch(), key.part(), &|| true).unwrap().unwrap();
            self.library.insert_stretched(key, made);
        }
    }

    /// The stretched copy a clip plays, if it is made.
    pub fn has_stretched(&self, clip: ClipId) -> bool {
        let clip = self.project.clip(clip).unwrap();
        let path = &self.project.media(clip.source.media().unwrap()).unwrap().path;
        self.library.has_stretched(&StretchKey::of(path, clip))
    }

    /// Renders `0..end` without a tail and returns both channels.
    pub fn render_to(&self, end: f64) -> (Vec<f32>, Vec<f32>) {
        let options = RenderOptions { start: 0.0, end, include_tail: false, sample_rate: SR };
        let rendered = render(&self.project, &self.library, options, |_| true).unwrap();
        (rendered.audio.left().to_vec(), rendered.audio.right().to_vec())
    }
}

pub fn noise(len: usize, mut seed: u32) -> Vec<f32> {
    (0..len)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32 - 0.5) * 0.8
        })
        .collect()
}

/// A different value at every sample, so a position can be read off the output.
pub fn ramp(len: usize) -> Vec<f32> {
    (0..len).map(|i| i as f32 / len as f32 * 0.9).collect()
}

pub fn seconds(samples: usize) -> f64 {
    samples as f64 / f64::from(SR)
}
