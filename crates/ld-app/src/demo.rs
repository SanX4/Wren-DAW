//! Builds a small demo song. All audio is synthesised here, so the demo needs
//! no sample files.

use ld_core::{Project, TrackId, persist};
use ld_media::{AudioData, WavFormat, write_wav};
use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};

const RATE: u32 = 48_000;
const BPM: f64 = 100.0;
const BARS: usize = 4;

fn beat_samples() -> usize {
    (60.0 / BPM * f64::from(RATE)) as usize
}

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// Adds a one-shot sound at `start`, given its value at time `t` seconds.
fn hit(buffer: &mut [f32], start: usize, seconds: f32, mut voice: impl FnMut(f32) -> f32) {
    let len = (seconds * RATE as f32) as usize;
    for (i, sample) in buffer.iter_mut().skip(start).take(len).enumerate() {
        let t = i as f32 / RATE as f32;
        // Fade the last few milliseconds so nothing clicks.
        let release = ((len - i) as f32 / 240.0).min(1.0);
        *sample += voice(t) * release;
    }
}

fn drums() -> Vec<f32> {
    let beat = beat_samples();
    let mut out = vec![0.0; beat * 4 * BARS];
    let mut noise = Noise(0x1234_5678);
    for b in 0..4 * BARS {
        let at = b * beat;
        if b % 2 == 0 {
            hit(&mut out, at, 0.35, |t| (TAU * (48.0 * t + 4.5 * (1.0 - (-t * 30.0).exp()))).sin() * (-t * 11.0).exp() * 0.8);
        } else {
            hit(&mut out, at, 0.25, |t| {
                (noise.next() * (-t * 22.0).exp() + (TAU * 190.0 * t).sin() * (-t * 30.0).exp() * 0.7) * 0.4
            });
        }
        for eighth in 0..2 {
            let mut previous = 0.0;
            let level = if eighth == 0 { 0.16 } else { 0.1 };
            hit(&mut out, at + eighth * beat / 2, 0.08, |t| {
                // Differencing the noise leaves mostly high frequencies.
                let n = noise.next();
                let high = n - previous;
                previous = n;
                high * (-t * 70.0).exp() * level
            });
        }
    }
    out
}

fn midi_hz(note: i32) -> f32 {
    440.0 * 2.0_f32.powf((note - 69) as f32 / 12.0)
}

/// Roots of the four-bar progression: A minor, F, C, G.
const ROOTS: [i32; BARS] = [45, 41, 48, 43];
const CHORDS: [[i32; 3]; BARS] = [[57, 60, 64], [57, 60, 65], [55, 60, 64], [55, 59, 62]];

fn bass() -> Vec<f32> {
    let beat = beat_samples();
    let mut out = vec![0.0; beat * 4 * BARS];
    for (bar, &root) in ROOTS.iter().enumerate() {
        // Offsets and lengths in eighth notes.
        for (offset, length, note) in [(0, 3, root), (3, 1, root), (4, 2, root + 12), (6, 2, root + 7)] {
            let hz = midi_hz(note - 12);
            let seconds = length as f32 * beat as f32 / 2.0 / RATE as f32 * 0.9;
            hit(&mut out, bar * 4 * beat + offset * beat / 2, seconds, |t| {
                let tone = (TAU * hz * t).sin() + 0.35 * (TAU * 2.0 * hz * t).sin() + 0.15 * (TAU * 3.0 * hz * t).sin();
                tone * (t * 200.0).min(1.0) * (-t * 2.2).exp() * 0.32
            });
        }
    }
    out
}

fn pad(detune: f32) -> Vec<f32> {
    let beat = beat_samples();
    let bar = beat * 4;
    let mut out = vec![0.0; bar * BARS];
    for (index, chord) in CHORDS.iter().enumerate() {
        for &note in chord {
            let hz = midi_hz(note) * (1.0 + detune);
            let seconds = bar as f32 / RATE as f32;
            hit(&mut out, index * bar, seconds, |t| {
                let swell = (t / 0.4).min(1.0) * ((seconds - t) / 0.4).clamp(0.0, 1.0);
                let tone = (TAU * hz * t).sin() + 0.25 * (TAU * 2.0 * hz * t).sin();
                tone * swell * 0.07
            });
        }
    }
    out
}

fn effect(project: &mut Project, track: Option<TrackId>, kind: &str, values: &[(&str, f32)]) {
    let Some(spec) = ld_dsp::find(kind) else { return };
    let mut params: BTreeMap<String, f32> = spec.default_params();
    params.extend(values.iter().map(|(k, v)| (k.to_string(), *v)));
    project.add_fx(track, kind, params);
}

/// Writes the demo into `folder`, which must not already contain one, and
/// returns the project file.
pub fn create(folder: &Path) -> anyhow::Result<PathBuf> {
    let audio_dir = folder.join("audio");
    let project_file = folder.join("demo.wren");
    anyhow::ensure!(!project_file.exists(), "{} already exists", project_file.display());
    std::fs::create_dir_all(&audio_dir)?;

    let mut project = Project::default();
    project.set_tempo(BPM);
    let song_seconds = (beat_samples() * 4 * BARS) as f64 / f64::from(RATE);

    let parts: [(&str, Vec<Vec<f32>>, f32, usize); 3] = [
        ("Drums", vec![drums()], -2.0, 2),
        ("Bass", vec![bass()], -4.0, 2),
        ("Pad", vec![pad(-0.0025), pad(0.0025)], -5.0, 1),
    ];
    for (name, channels, volume, repeats) in parts {
        let path = audio_dir.join(format!("{}.wav", name.to_lowercase()));
        let channel_count = channels.len() as u16;
        let audio = AudioData::new(channels, RATE);
        anyhow::ensure!(!path.exists(), "{} already exists", path.display());
        write_wav(&path, &audio, WavFormat::Pcm24)?;
        let track = project.add_track(name);
        if let Some(t) = project.track_mut(track) {
            t.volume_db = volume;
        }
        let media = project.add_media(path, audio.duration(), channel_count, RATE);
        // Drums and bass play the pattern twice; the pad joins for the second half.
        for pass in (2 - repeats)..2 {
            project.add_audio_clip(track, media, pass as f64 * song_seconds);
        }
    }

    let ids: Vec<TrackId> = project.tracks.iter().map(|t| t.id).collect();
    effect(&mut project, Some(ids[0]), "compressor", &[("threshold", -16.0), ("ratio", 3.0), ("makeup", 3.0)]);
    effect(&mut project, Some(ids[1]), "eq", &[("low_gain", 3.0), ("mid1_freq", 700.0), ("mid1_gain", -3.0)]);
    effect(&mut project, Some(ids[2]), "reverb", &[("room", 75.0), ("mix", 30.0)]);
    effect(&mut project, None, "limiter", &[("ceiling", -1.0)]);
    if let Some(clip) = project.tracks[2].clips.first().map(|c| c.id) {
        project.set_clip_fades(clip, Some(1.5), None);
    }
    project.loop_region = Some(ld_core::Region::new(0.0, 2.0 * song_seconds));
    project.add_marker(0.0, "Intro");
    project.add_marker(song_seconds, "Pad");

    persist::save(&project, &project_file)?;
    Ok(project_file)
}
