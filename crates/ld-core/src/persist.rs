//! Project files: readable, versioned JSON.
//!
//! Media inside the project folder is stored with a relative path, so the folder
//! can be moved or copied as a unit.

use crate::edit::clamp_fades;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// New projects are saved as `.wren`.
pub const PROJECT_EXTENSION: &str = "wren";
/// Every project extension that opens, including `.ldaw` from before the
/// program was renamed. The file contents are the same.
pub const PROJECT_EXTENSIONS: &[&str] = &[PROJECT_EXTENSION, "ldaw"];

#[derive(Debug)]
pub enum PersistError {
    Io(io::Error),
    Parse(serde_json::Error),
    NewerFormat { found: u32 },
}

impl fmt::Display for PersistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PersistError::Io(e) => write!(f, "file error: {e}"),
            PersistError::Parse(e) => write!(f, "not a valid project file: {e}"),
            PersistError::NewerFormat { found } => write!(
                f,
                "this project uses format {found}, but this version of Wren reads up to {FORMAT_VERSION}"
            ),
        }
    }
}

impl std::error::Error for PersistError {}

impl From<io::Error> for PersistError {
    fn from(e: io::Error) -> Self {
        PersistError::Io(e)
    }
}

impl From<serde_json::Error> for PersistError {
    fn from(e: serde_json::Error) -> Self {
        PersistError::Parse(e)
    }
}

/// Writes the project atomically: a crash or full disk leaves the previous file
/// untouched.
pub fn save(project: &Project, path: &Path) -> Result<(), PersistError> {
    let mut stored = project.clone();
    // The oldest format that holds everything, so older builds open what they can.
    stored.format_version = if project.has_routing() {
        3
    } else if project.fx_slots().any(|f| f.state.is_some()) {
        2
    } else {
        1
    };
    let base = parent_dir(path);
    for media in &mut stored.media {
        if let Ok(relative) = media.path.strip_prefix(&base) {
            media.path = relative.to_path_buf();
        }
    }
    let json = serde_json::to_string_pretty(&stored)?;
    write_atomically(path, &json)
}

fn write_atomically(path: &Path, text: &str) -> Result<(), PersistError> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let written = (|| -> io::Result<()> {
        let mut file = fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    Ok(written?)
}

pub fn load(path: &Path) -> Result<Project, PersistError> {
    let text = fs::read_to_string(path)?;
    let value: serde_json::Value = serde_json::from_str(&text)?;
    check_version(&value)?;
    let mut project: Project = serde_json::from_value(value)?;
    let base = parent_dir(path);
    for media in &mut project.media {
        if media.path.is_relative() {
            media.path = base.join(&media.path);
        }
    }
    sanitize(&mut project);
    Ok(project)
}

/// The version is checked before decoding so a newer file gets a clear message.
fn check_version(project: &serde_json::Value) -> Result<(), PersistError> {
    match project.get("format_version").and_then(|v| v.as_u64()) {
        Some(found) if found > u64::from(FORMAT_VERSION) => {
            Err(PersistError::NewerFormat { found: u32::try_from(found).unwrap_or(u32::MAX) })
        }
        _ => Ok(()),
    }
}

/// Unsaved work, kept apart from the project file in case the program closes
/// without warning. Unlike a project file it holds paths as they are in memory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recovery {
    /// When it was written, in seconds since 1970.
    pub saved_at: u64,
    /// The file the project was opened from or last saved to.
    pub original: Option<PathBuf>,
    pub project: Project,
}

/// Writes a recovery copy, atomically like [`save`].
pub fn save_recovery(recovery: &Recovery, path: &Path) -> Result<(), PersistError> {
    write_atomically(path, &serde_json::to_string(recovery)?)
}

pub fn load_recovery(path: &Path) -> Result<Recovery, PersistError> {
    let value: serde_json::Value = serde_json::from_str(&fs::read_to_string(path)?)?;
    if let Some(project) = value.get("project") {
        check_version(project)?;
    }
    let mut recovery: Recovery = serde_json::from_value(value)?;
    sanitize(&mut recovery.project);
    Ok(recovery)
}

/// Whether two paths name the same file. Files that exist are compared by what
/// they resolve to, so other spellings (letter case on Windows, `..`, links)
/// are caught.
pub fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether `path` is one of the project's audio files. Anything that writes a
/// file the user named must check this first, or it can destroy source audio.
pub fn uses_file(project: &Project, path: &Path) -> bool {
    project.media.iter().any(|m| same_file(&m.path, path))
}

fn parent_dir(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

fn finite_or_f32(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

/// Repairs values a hand-edited or damaged file could contain, so the rest of
/// the program can rely on the model's invariants.
pub(crate) fn sanitize(project: &mut Project) {
    /// Longest timeline position accepted from a file (about 11 days).
    const MAX_TIME: f64 = 1.0e6;
    let time = |v: f64| finite_or(v, 0.0).clamp(0.0, MAX_TIME);
    let volume = |v: f32| finite_or_f32(v, 0.0).clamp(MIN_VOLUME_DB, MAX_VOLUME_DB);

    // In memory a project is always in the current format.
    project.format_version = FORMAT_VERSION;
    project.tempo_bpm = finite_or(project.tempo_bpm, 120.0).clamp(MIN_TEMPO_BPM, MAX_TEMPO_BPM);
    let ts = &mut project.time_signature;
    ts.numerator = ts.numerator.clamp(1, 32);
    if !matches!(ts.denominator, 1 | 2 | 4 | 8 | 16 | 32) {
        ts.denominator = 4;
    }

    let mut media_ids = HashSet::new();
    project.media.retain(|m| media_ids.insert(m.id));
    for m in &mut project.media {
        m.duration = time(m.duration);
    }

    let mut highest = project.media.iter().map(|m| m.id.0).max().unwrap_or(0);
    let mut track_ids = HashSet::new();
    let mut clip_ids = HashSet::new();
    let mut fx_ids = HashSet::new();
    project.tracks.retain(|t| track_ids.insert(t.id));

    for track in &mut project.tracks {
        highest = highest.max(track.id.0);
        track.volume_db = volume(track.volume_db);
        track.pan = finite_or_f32(track.pan, 0.0).clamp(-1.0, 1.0);
        track.clips.retain(|c| {
            clip_ids.insert(c.id) && c.source.media().is_none_or(|m| media_ids.contains(&m))
        });
        for clip in &mut track.clips {
            highest = highest.max(clip.id.0);
            clip.start = time(clip.start);
            clip.offset = time(clip.offset);
            clip.length = time(clip.length).max(MIN_CLIP_LENGTH);
            clip.gain_db = volume(clip.gain_db);
            clip.fade_in = time(clip.fade_in);
            clip.fade_out = time(clip.fade_out);
            clamp_fades(clip);
        }
    }

    project.master.volume_db = volume(project.master.volume_db);
    let chains = project
        .tracks
        .iter_mut()
        .map(|t| &mut t.fx)
        .chain(std::iter::once(&mut project.master.fx));
    for chain in chains {
        chain.retain(|f| fx_ids.insert(f.id));
        for slot in chain.iter_mut() {
            highest = highest.max(slot.id.0);
            slot.params.retain(|_, v| v.is_finite());
        }
    }

    // Routing is put back one connection at a time, which drops connections
    // to tracks that do not exist and any that would close a loop.
    let mut outputs = Vec::new();
    let mut sends = Vec::new();
    for track in &mut project.tracks {
        outputs.push((track.id, track.output.take()));
        sends.extend(track.sends.drain(..).map(|s| (track.id, s)));
    }
    let keys: Vec<(FxId, TrackId)> =
        project.fx_slots_mut().filter_map(|f| Some((f.id, f.sidechain.take()?))).collect();
    for (id, output) in outputs {
        project.set_track_output(id, output);
    }
    for (from, send) in sends {
        if project.add_send(from, send.target) {
            if let Some(added) = project.send_mut(from, send.target) {
                added.volume_db = volume(send.volume_db);
                added.pre_fader = send.pre_fader;
            }
        }
    }
    for (fx, source) in keys {
        project.set_fx_sidechain(fx, Some(source));
    }

    project.loop_region = project
        .loop_region
        .map(|r| Region::new(time(r.start), time(r.end)))
        .filter(|r| r.length() > 0.0);
    for marker in &mut project.markers {
        highest = highest.max(marker.id.0);
        marker.position = time(marker.position);
    }
    project.next_id = project.next_id.max(highest.saturating_add(1));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "ld-core-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample_project(dir: &Path) -> Project {
        let mut p = Project::default();
        p.set_tempo(98.5);
        let t = p.add_track("Vocals");
        let inside = p.add_media(dir.join("audio").join("a.wav"), 4.0, 1, 44_100);
        let outside = p.add_media(std::env::temp_dir().join("elsewhere.wav"), 2.0, 2, 48_000);
        p.add_audio_clip(t, inside, 1.0);
        p.add_audio_clip(t, outside, 6.0);
        p.add_fx(Some(t), "eq", [("low_gain".to_string(), 3.0)].into());
        p.add_fx(None, "from_the_future", Default::default());
        p.loop_region = Some(Region::new(1.0, 3.0));
        p.add_marker(2.0, "Verse");
        p
    }

    #[test]
    fn round_trip_preserves_the_project() {
        let dir = TempDir::new();
        let project = sample_project(&dir.0);
        let file = dir.0.join("song.wren");
        save(&project, &file).unwrap();
        let loaded = load(&file).unwrap();
        assert_eq!(project, loaded);
    }

    #[test]
    fn media_inside_the_project_folder_is_relative_and_follows_the_folder() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        save(&sample_project(&dir.0), &file).unwrap();
        let moved = TempDir::new();
        let new_file = moved.0.join("song.wren");
        fs::copy(&file, &new_file).unwrap();
        let loaded = load(&new_file).unwrap();
        assert_eq!(loaded.media[0].path, moved.0.join("audio").join("a.wav"));
        assert_eq!(loaded.media[1].path, std::env::temp_dir().join("elsewhere.wav"));
    }

    #[test]
    fn saving_over_a_file_replaces_it_and_leaves_no_temp_file() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut p = sample_project(&dir.0);
        save(&p, &file).unwrap();
        p.set_tempo(150.0);
        save(&p, &file).unwrap();
        assert_eq!(load(&file).unwrap().tempo_bpm, 150.0);
        assert!(!dir.0.join("song.wren.tmp").exists());
    }

    #[test]
    fn other_spellings_of_a_source_file_are_recognised() {
        let dir = TempDir::new();
        let audio = dir.0.join("audio");
        fs::create_dir_all(&audio).unwrap();
        let source = audio.join("a.wav");
        fs::write(&source, b"x").unwrap();
        let mut p = Project::default();
        p.add_media(source.clone(), 1.0, 1, 48_000);

        assert!(uses_file(&p, &source));
        assert!(uses_file(&p, &audio.join("..").join("audio").join("a.wav")));
        if cfg!(windows) {
            assert!(uses_file(&p, &dir.0.join("AUDIO").join("A.WAV")));
        }
        let other = audio.join("b.wav");
        assert!(!uses_file(&p, &other), "a file that does not exist yet");
        fs::write(&other, b"x").unwrap();
        assert!(!uses_file(&p, &other), "another file");
    }

    #[test]
    fn plugin_settings_are_saved_and_only_they_need_the_new_format() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        let version = |file: &Path| {
            let value: serde_json::Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
            value["format_version"].as_u64().unwrap()
        };
        save(&project, &file).unwrap();
        assert_eq!(version(&file), 1, "older builds can still open it");

        let slot = project.master.fx[0].id;
        let settings: Vec<u8> = (0..=255).collect();
        let master = project.fx_slot_mut(slot).unwrap();
        master.state = Some(crate::Blob::new(settings.clone()));
        master.name = Some("Amp".into());
        save(&project, &file).unwrap();
        assert_eq!(version(&file), 2);
        let loaded = load(&file).unwrap();
        assert_eq!(loaded, project);
        assert_eq!(loaded.master.fx[0].state.as_ref().unwrap().bytes(), settings);
    }

    #[test]
    fn routing_is_saved_and_needs_the_newest_format() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        let (a, bus) = (project.add_track("A"), project.add_track("Bus"));
        save(&project, &file).unwrap();
        let version = || serde_json::from_str::<serde_json::Value>(&fs::read_to_string(&file).unwrap()).unwrap()["format_version"].clone();
        assert_eq!(version(), 1);
        assert!(project.set_track_output(a, Some(bus)));
        assert!(project.add_send(a, bus));
        let send = project.send_mut(a, bus).unwrap();
        send.volume_db = -6.0;
        send.pre_fader = true;
        let fx = project.master.fx[0].id;
        assert!(project.set_fx_sidechain(fx, Some(a)));
        save(&project, &file).unwrap();
        assert_eq!(version(), 3, "an older build would mix it wrongly, so it must refuse it");
        assert_eq!(load(&file).unwrap(), project);
    }

    #[test]
    fn damaged_routing_is_dropped() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        fs::write(
            &file,
            r#"{
              "format_version": 3,
              "tracks": [
                {"id": 1, "output": 2, "sends": [{"target": 99}, {"target": 1}, {"target": 2, "volume_db": 900}, {"target": 2}]},
                {"id": 2, "output": 1, "fx": [{"id": 3, "kind": "compressor", "sidechain": 2}]},
                {"id": 4, "output": 4, "fx": [{"id": 5, "kind": "compressor", "sidechain": 1}]}
              ],
              "master": {"fx": [{"id": 6, "kind": "compressor", "sidechain": 42}]}
            }"#,
        )
        .unwrap();
        let p = load(&file).unwrap();
        let (one, two, four) = (&p.tracks[0], &p.tracks[1], &p.tracks[2]);
        assert_eq!(one.output, Some(TrackId(2)));
        assert_eq!(two.output, None, "it would close a loop");
        assert_eq!(one.sends.len(), 1, "missing, self, and repeated targets go");
        assert_eq!(one.sends[0].volume_db, MAX_VOLUME_DB);
        assert_eq!(two.fx[0].sidechain, None, "a track cannot key itself");
        assert_eq!(four.output, None);
        assert_eq!(four.fx[0].sidechain, Some(TrackId(1)));
        assert_eq!(p.master.fx[0].sidechain, None);
    }

    #[test]
    fn newer_formats_are_refused() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        fs::write(&file, r#"{"format_version": 99}"#).unwrap();
        assert!(matches!(load(&file), Err(PersistError::NewerFormat { found: 99 })));
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        fs::write(&file, "not json").unwrap();
        assert!(matches!(load(&file), Err(PersistError::Parse(_))));
    }

    #[test]
    fn damaged_values_are_repaired() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        fs::write(
            &file,
            r#"{
              "format_version": 1,
              "tempo_bpm": 100000,
              "time_signature": {"numerator": 0, "denominator": 7},
              "next_id": 1,
              "tracks": [{
                "id": 5, "name": "x", "pan": 9, "volume_db": 400,
                "clips": [
                  {"id": 6, "name": "orphan", "start": 0, "length": 1, "source": {"type": "audio", "media": 77}}
                ]
              }]
            }"#,
        )
        .unwrap();
        let mut p = load(&file).unwrap();
        assert_eq!(p.tempo_bpm, MAX_TEMPO_BPM);
        assert_eq!(p.time_signature, TimeSignature { numerator: 1, denominator: 4 });
        assert_eq!((p.tracks[0].pan, p.tracks[0].volume_db), (1.0, MAX_VOLUME_DB));
        assert!(p.tracks[0].clips.is_empty(), "a clip without media is dropped");
        assert!(p.add_track("y").0 > 5, "new ids do not collide with loaded ones");
    }
}
