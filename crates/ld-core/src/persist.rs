//! Project files: readable, versioned JSON.
//!
//! Media inside the project folder is stored with a relative path, so the folder
//! can be moved or copied as a unit.

use crate::edit::clamp_fades;
use crate::home::ProjectFolder;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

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
    stored.format_version = if project.needs_format_7() {
        7
    } else if project.needs_format_6() {
        6
    } else if project.song.is_some() {
        5
    } else if project.has_takes() || project.has_automation() || project.has_stretched_clips() || project.has_midi() {
        4
    } else if project.has_routing() {
        3
    } else if project.fx_slots().any(|f| f.state.is_some()) {
        2
    } else {
        1
    };
    let base = parent_dir(path);
    let home = ProjectFolder::of(path);
    for media in &mut stored.media {
        // Of the file as it is now, or as it was if it is away.
        if let Ok(print) = crate::fingerprint::of(&media.path) {
            media.fingerprint = Some(print);
        }
        if let Ok(relative) = media.path.strip_prefix(&base) {
            media.path = relative.to_path_buf();
        } else if let Some(relative) = media.path.strip_prefix(home.root()).ok().filter(|_| home.is_sorted()) {
            // From `Saves`, the audio is one folder up.
            media.path = Path::new("..").join(relative);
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
            media.path = resolve(&base, &media.path);
        }
    }
    sanitize(&mut project);
    Ok(project)
}

/// `relative` as seen from `base`, without the `..` it may start with, so that
/// one file always has one path.
fn resolve(base: &Path, relative: &Path) -> PathBuf {
    let mut path = base.to_path_buf();
    for part in relative.components() {
        match part {
            Component::ParentDir if path.file_name().is_some() => {
                path.pop();
            }
            part => path.push(part),
        }
    }
    path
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
    /// Recordings that the project does not hold yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<PendingTake>,
}

/// A recording that had not yet become part of the project: one still being
/// made, or one still being read back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PendingTake {
    pub track: TrackId,
    pub path: PathBuf,
    /// Where on the timeline the file's first sample belongs, in seconds.
    pub start: f64,
    /// The loop it went round, and the part it was to replace, if any.
    pub looped: Option<(f64, f64)>,
    pub punch: Option<(f64, f64)>,
    /// The song's speed each time round the loop, from the first, when the
    /// Speed Trainer changed it while recording; empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<f64>,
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
    project.sanitize_tempo_changes();
    project.sanitize_stretch_markers();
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
        let lists = std::iter::once(&mut track.clips).chain(track.takes.iter_mut().map(|l| &mut l.clips));
        for clips in lists {
            clips.retain(|c| clip_ids.insert(c.id) && c.source.media().is_none_or(|m| media_ids.contains(&m)));
            for clip in clips.iter_mut() {
                highest = highest.max(clip.id.0);
                clip.start = time(clip.start);
                clip.offset = time(clip.offset);
                clip.speed = if clip.speed.is_finite() { clip.speed.clamp(MIN_CLIP_SPEED, MAX_CLIP_SPEED) } else { 1.0 };
                clip.pitch = if clip.pitch.is_finite() { clip.pitch.clamp(-MAX_CLIP_PITCH, MAX_CLIP_PITCH) } else { 0.0 };
                clip.part = clip
                    .part
                    .filter(|(from, to)| from.is_finite() && to.is_finite() && *from >= 0.0 && to > from && !clip.is_midi());
                if clip.is_midi() {
                    (clip.speed, clip.pitch) = (1.0, 0.0);
                    let mut notes: Vec<crate::Note> = clip.notes.drain(..).filter_map(crate::Note::sanitized).collect();
                    crate::midi::sort_notes(&mut notes);
                    clip.notes = notes;
                    let mut controls: Vec<crate::Control> = clip.controls.drain(..).filter_map(crate::Control::sanitized).collect();
                    crate::midi::sort_controls(&mut controls);
                    clip.controls = controls;
                } else {
                    clip.notes.clear();
                    clip.controls.clear();
                    clip.plays_held_notes = false;
                }
                clip.length = time(clip.length).max(MIN_CLIP_LENGTH);
                clip.fit_part();
                clip.gain_db = finite_or_f32(clip.gain_db, 0.0).clamp(MIN_VOLUME_DB, MAX_CLIP_GAIN_DB);
                clip.fade_in = time(clip.fade_in);
                clip.fade_out = time(clip.fade_out);
                clamp_fades(clip);
            }
        }
        track.takes.retain(|l| !l.clips.is_empty());
    }

    project.master.volume_db = volume(project.master.volume_db);
    let chains = project
        .tracks
        .iter_mut()
        .map(|t| &mut t.fx)
        .chain(std::iter::once(&mut project.master.fx));
    for chain in chains {
        chain.retain(|f| fx_ids.insert(f.id));
        for (index, slot) in chain.iter_mut().enumerate() {
            highest = highest.max(slot.id.0);
            slot.params.retain(|_, v| v.is_finite());
            // Only a track's first effect can be its instrument.
            slot.instrument &= index == 0;
            slot.sample = slot.sample.filter(|m| media_ids.contains(m));
            slot.zones.retain(|z| media_ids.contains(&z.media));
            for zone in &mut slot.zones {
                zone.root = zone.root.min(127);
                zone.keys = in_order(zone.keys, 127);
                zone.velocities = in_order(zone.velocities, 127);
                zone.looped = zone.looped.filter(|[from, to]| from.is_finite() && to.is_finite() && *from >= 0.0 && to > from);
            }
        }
    }
    for slot in &mut project.master.fx {
        slot.instrument = false;
    }

    // Routing is put back one connection at a time, which drops connections
    // to tracks that do not exist and any that would close a loop.
    let mut outputs = Vec::new();
    let mut sends = Vec::new();
    for track in &mut project.tracks {
        outputs.push((track.id, track.output.take()));
        sends.extend(track.sends.drain(..).map(|s| (track.id, s)));
    }
    let keys: Vec<(FxId, TrackId, crate::KeyOptions)> =
        project.fx_slots_mut().filter_map(|f| Some((f.id, f.sidechain.take()?, f.key))).collect();
    for (id, output) in outputs {
        project.set_track_output(id, output);
    }
    for (from, send) in sends {
        if project.add_send(from, send.target) {
            if let Some(added) = project.send_mut(from, send.target) {
                added.volume_db = volume(send.volume_db);
                added.pre_fader = send.pre_fader;
                added.pan = send.pan.clamp(-1.0, 1.0);
            }
        }
    }
    for (fx, source, key) in keys {
        // As saved: a key from before keys were lined up stays as it was.
        if project.set_fx_sidechain(fx, Some(source)) {
            if let Some(slot) = project.fx_slot_mut(fx) {
                slot.key = key;
            }
        }
    }

    // Automation is checked once the sends and effects it names are known.
    let owners: Vec<Option<TrackId>> = std::iter::once(None).chain(project.tracks.iter().map(|t| Some(t.id))).collect();
    for owner in owners {
        let Some(automation) = project.automation_mut(owner) else { continue };
        let mut seen = HashSet::new();
        automation.retain(|e| seen.insert(e.target.clone()));
        for envelope in automation.iter_mut() {
            envelope.points.retain(|p| p.time.is_finite() && p.value.is_finite());
            for point in &mut envelope.points {
                point.time = time(point.time);
                point.value = point.value.clamp(0.0, 1.0);
            }
            envelope.points.sort_by(|a, b| a.time.total_cmp(&b.time));
        }
        automation.retain(|e| !e.points.is_empty());
    }
    project.drop_stale_automation();
    for track in &mut project.tracks {
        track.collapsed &= track.folder;
    }
    project.arrange_folders();

    project.loop_region = project
        .loop_region
        .map(|r| Region::new(time(r.start), time(r.end)))
        .filter(|r| r.length() > 0.0);
    for marker in &mut project.markers {
        highest = highest.max(marker.id.0);
        marker.position = time(marker.position);
    }
    project.sanitize_song();
    project.next_id = project.next_id.max(highest.saturating_add(1));
}

/// A range with its ends at most `top`, the lower first.
fn in_order((low, high): (u8, u8), top: u8) -> (u8, u8) {
    let (low, high) = (low.min(top), high.min(top));
    (low.min(high), low.max(high))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(crate) fn new() -> Self {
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
    fn a_project_with_its_own_folder_moves_with_all_its_audio() {
        let (first, moved) = (TempDir::new(), TempDir::new());
        let file = crate::home::create(&first.0.join("Song")).unwrap();
        let home = ProjectFolder::of(&file);
        let mut project = Project::default();
        let (loop_file, take) = (home.imported().join("loop.wav"), home.recordings().join("take.wav"));
        let elsewhere = first.0.join("library").join("x.wav");
        for path in [&loop_file, &take, &elsewhere] {
            project.add_media(path.clone(), 1.0, 1, 44_100);
        }
        save(&project, &file).unwrap();
        let paths = |file: &Path| load(file).unwrap().media.into_iter().map(|m| m.path).collect::<Vec<_>>();
        assert_eq!(paths(&file), [loop_file, take, elsewhere.clone()], "each comes back as it was");

        // The folder goes somewhere else and gets another name.
        let root = moved.0.join("Renamed");
        fs::rename(first.0.join("Song"), &root).unwrap();
        let there = paths(&root.join("Saves").join("Song.wren"));
        assert_eq!(there, [root.join("Imported audio").join("loop.wav"), root.join("Recordings").join("take.wav"), elsewhere]);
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
        // A key as set before keys were lined up.
        project.fx_slot_mut(fx).unwrap().key.lined_up = false;
        save(&project, &file).unwrap();
        assert_eq!(version(), 3, "an older build would mix it wrongly, so it must refuse it");
        assert_eq!(load(&file).unwrap(), project);
    }

    #[test]
    fn takes_are_saved_and_need_the_newest_format() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        let t = project.tracks[0].id;
        let take = project.add_media(dir.0.join("audio").join("take.wav"), 2.0, 1, 44_100);
        project.record_takes(t, take, &[crate::Pass { start: 1.5, offset: 0.0, length: 2.0 }], 0).unwrap();
        assert_eq!(project.tracks[0].takes.len(), 2);
        save(&project, &file).unwrap();
        let version = serde_json::from_str::<serde_json::Value>(&fs::read_to_string(&file).unwrap()).unwrap()["format_version"].clone();
        assert_eq!(version, 4, "an older build would drop the takes when saving");
        assert_eq!(load(&file).unwrap(), project);
    }

    #[test]
    fn damaged_takes_are_repaired() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        fs::write(
            &file,
            r#"{
              "format_version": 4,
              "media": [{"id": 1, "path": "a.wav", "name": "a", "duration": 2, "channels": 1, "sample_rate": 48000}],
              "tracks": [{
                "id": 2,
                "clips": [{"id": 3, "name": "a", "start": 0, "length": 1, "source": {"type": "audio", "media": 1}}],
                "takes": [
                  {"clips": [{"id": 3, "name": "same id", "start": 0, "length": 1, "source": {"type": "audio", "media": 1}}]},
                  {"clips": [{"id": 4, "name": "ok", "start": -5, "length": 1, "fade_in": 9, "source": {"type": "audio", "media": 1}}]}
                ]
              }]
            }"#,
        )
        .unwrap();
        let p = load(&file).unwrap();
        let takes = &p.tracks[0].takes;
        assert_eq!(takes.len(), 1, "a lane left empty goes");
        let clip = &takes[0].clips[0];
        assert_eq!((clip.id, clip.start, clip.fade_in), (ClipId(4), 0.0, 1.0));
    }

    #[test]
    fn automation_is_saved_and_needs_the_newest_format() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        let t = project.tracks[0].id;
        project.add_auto_point(Some(t), &crate::AutoTarget::Pan, 1.25, 0.3).unwrap();
        project.add_auto_point(None, &crate::AutoTarget::Volume, 2.0, 0.7).unwrap();
        save(&project, &file).unwrap();
        let version = serde_json::from_str::<serde_json::Value>(&fs::read_to_string(&file).unwrap()).unwrap()["format_version"].clone();
        assert_eq!(version, 4, "an older build would drop the automation when saving");
        assert_eq!(load(&file).unwrap(), project);
    }

    fn format_of(file: &Path) -> u64 {
        serde_json::from_str::<serde_json::Value>(&fs::read_to_string(file).unwrap()).unwrap()["format_version"].as_u64().unwrap()
    }

    #[test]
    fn a_practice_song_with_its_loops_survives_saving_and_needs_format_5() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 1, "a project without a song is written as before");
        assert!(!fs::read_to_string(&file).unwrap().contains("song"));

        let media = project.add_media(dir.0.join("audio").join("practice.wav"), 180.0, 2, 44_100);
        assert!(project.open_song(media));
        project.set_song_range(61.5, 77.25);
        project.add_song_loop();
        project.set_song_range(100.0, 112.0);
        project.rename_song_loop(1, "Solo");
        project.set_song_speed(0.7);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 5, "an older build would lose the loops when saving");
        let loaded = load(&file).unwrap();
        assert_eq!(loaded, project);
        let song = loaded.song.as_ref().unwrap();
        assert_eq!((song.speed, song.current, song.loops.len()), (0.7, 1, 2));
        assert_eq!((song.loops[0].start, song.loops[0].end), (61.5, 77.25));
        assert_eq!(song.loops[1].name, "Solo");
        // The clip that plays it came back as it was, ready to stretch the same part.
        let clip = loaded.song_clip().unwrap();
        assert_eq!((clip.offset, clip.speed, clip.part), (100.0, 0.7, Some((99.5, 112.5))));
        assert_eq!(loaded.loop_region, Some(Region::new(0.0, 12.0 / 0.7)));
    }

    #[test]
    fn more_than_twelve_loops_need_format_6() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = Project::default();
        let media = project.add_media(dir.0.join("audio").join("practice.wav"), 180.0, 2, 44_100);
        project.open_song(media);
        while project.song.as_ref().unwrap().loops.len() < 12 {
            project.add_song_loop();
        }
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 5, "Wren 0.8 keeps twelve loops");
        project.add_song_loop();
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 6, "Wren 0.8 would cut the thirteenth when saving");
        assert_eq!(load(&file).unwrap().song.unwrap().loops.len(), 13);
    }

    #[test]
    fn a_sampler_keeps_its_sound_in_format_6_and_a_lost_reference_is_dropped() {
        let dir = TempDir::new();
        let file = dir.0.join("sampler.wren");
        let mut project = Project::default();
        let track = project.add_track("drums");
        let sampler = project.set_instrument(track, "sampler", None).unwrap();
        save(&project, &file).unwrap();
        assert!(format_of(&file) < 6, "a sampler without a sound reads in Wren 0.8");
        let media = project.add_media(dir.0.join("Imported audio").join("kick.wav"), 0.4, 1, 48_000);
        project.fx_slot_mut(sampler).unwrap().sample = Some(media);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 6, "Wren 0.8 would drop the sound when saving");
        let back = load(&file).unwrap();
        assert_eq!(back.fx_slot(sampler).unwrap().sample, Some(media));
        assert_eq!(crate::files::used_media(&back).len(), 1, "the sound counts as used, to collect and find");

        project.media.clear();
        sanitize(&mut project);
        assert_eq!(project.fx_slot(sampler).unwrap().sample, None);
    }

    #[test]
    fn tempo_changes_need_format_7_and_a_project_without_them_is_written_as_before() {
        let dir = TempDir::new();
        let file = dir.0.join("tempo.wren");
        let mut project = Project::default();
        project.add_track("one");
        save(&project, &file).unwrap();
        let before = std::fs::read_to_string(&file).unwrap();
        assert!(!before.contains("tempo_changes"));
        assert!(format_of(&file) < 7);

        project.put_tempo_change(8.0, 90.0);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 7, "an older build would play it at one tempo");
        assert_eq!(load(&file).unwrap().tempo_changes, project.tempo_changes);

        project.remove_tempo_change(0);
        save(&project, &file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    }

    #[test]
    fn a_sampler_with_several_files_needs_format_7_and_keeps_every_file() {
        let dir = TempDir::new();
        let file = dir.0.join("sampler.wren");
        let mut project = Project::default();
        let track = project.add_track("keys");
        let sampler = project.set_instrument(track, "sampler", None).unwrap();
        let soft = project.add_media(dir.0.join("Imported audio").join("soft.wav"), 2.0, 1, 48_000);
        let hard = project.add_media(dir.0.join("Imported audio").join("hard.wav"), 2.0, 1, 48_000);
        let zone = |media, velocities: (u8, u8), looped| SampleZone {
            media,
            root: 60,
            keys: (0, 127),
            velocities,
            looped,
        };
        let zones = vec![zone(soft, (1, 63), None), zone(hard, (64, 127), Some([0.5, 1.5]))];
        project.fx_slot_mut(sampler).unwrap().zones = zones.clone();
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 7, "an older build would play none of the files");
        let back = load(&file).unwrap();
        assert_eq!(back.fx_slot(sampler).unwrap().zones, zones);
        assert_eq!(crate::files::used_media(&back).len(), 2, "both files count as used, to collect and find");

        project.media.retain(|m| m.id != soft);
        sanitize(&mut project);
        assert_eq!(project.fx_slot(sampler).unwrap().zones, [zones[1].clone()], "a file the project lost is dropped");
    }

    #[test]
    fn a_song_file_is_turned_away_by_a_build_that_reads_up_to_format_4() {
        // Older builds compare the number before reading anything else, so a
        // format 5 file gets their "newer format" message, not a silent loss.
        let value: serde_json::Value = serde_json::from_str(r#"{"format_version": 5}"#).unwrap();
        let found = value.get("format_version").and_then(|v| v.as_u64()).unwrap();
        assert!(found > 4 && found <= u64::from(FORMAT_VERSION));
        let newer: serde_json::Value = serde_json::from_str(r#"{"format_version": 8}"#).unwrap();
        assert!(matches!(check_version(&newer), Err(PersistError::NewerFormat { found: 8 })));
    }

    #[test]
    fn projects_from_before_the_song_still_open() {
        let dir = TempDir::new();
        let file = dir.0.join("old.wren");
        fs::write(
            &file,
            r#"{
              "format_version": 4,
              "media": [{"id": 1, "path": "a.wav", "name": "a", "duration": 8, "channels": 1, "sample_rate": 48000}],
              "tracks": [{"id": 2, "clips": [{"id": 3, "name": "a", "start": 0, "length": 8, "speed": 0.5, "source": {"type": "audio", "media": 1}}]}]
            }"#,
        )
        .unwrap();
        let p = load(&file).unwrap();
        assert!(p.song.is_none());
        assert_eq!(p.tracks[0].clips[0].part, None, "a clip stretched whole stays so");
        assert_eq!(p.tracks[0].clips[0].speed, 0.5);
    }

    #[test]
    fn a_damaged_song_and_clip_part_are_repaired_when_loading() {
        let dir = TempDir::new();
        let file = dir.0.join("bad.wren");
        fs::write(
            &file,
            r#"{
              "format_version": 5,
              "media": [{"id": 1, "path": "a.wav", "name": "a", "duration": 60, "channels": 1, "sample_rate": 48000}],
              "tracks": [{"id": 2, "clips": [
                {"id": 3, "name": "a", "start": 0, "offset": 10, "length": 10, "speed": 0.5, "part": [20, 30], "source": {"type": "audio", "media": 1}},
                {"id": 4, "name": "b", "start": 20, "offset": 10, "length": 5, "speed": 0.5, "part": [9, 13], "source": {"type": "audio", "media": 1}}
              ]}],
              "song": {"media": 1, "track": 2, "clip": 4, "speed": 9, "current": 5,
                       "loops": [{"name": "x", "start": 70, "end": 5}]}
            }"#,
        )
        .unwrap();
        let p = load(&file).unwrap();
        // Clip 3 plays 10..15 of the file, outside the part 20..30: the part goes.
        assert_eq!(p.tracks[0].clips[0].part, None);
        // Clip 4 plays 10..12.5, inside 9..13: the part stays.
        assert_eq!(p.tracks[0].clips[1].part, Some((9.0, 13.0)));
        let song = p.song.unwrap();
        assert_eq!((song.speed, song.current), (2.0, 0));
        assert_eq!((song.loops[0].start, song.loops[0].end), (5.0, 60.0));
    }

    #[test]
    fn stretched_clips_are_saved_and_need_the_newest_format() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        let clip = project.tracks[0].clips[0].id;
        save(&project, &file).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("speed"), "normal clips save as before");
        project.set_clip_speed(clip, 0.8);
        project.set_clip_pitch(clip, -2.0);
        save(&project, &file).unwrap();
        let version = serde_json::from_str::<serde_json::Value>(&fs::read_to_string(&file).unwrap()).unwrap()["format_version"].clone();
        assert_eq!(version, 4, "an older build would play the clip at the wrong speed");
        assert_eq!(load(&file).unwrap(), project);

        let text = fs::read_to_string(&file).unwrap().replace("\"speed\": 0.8", "\"speed\": 900.0");
        fs::write(&file, text).unwrap();
        assert_eq!(load(&file).unwrap().tracks[0].clips[0].speed, MAX_CLIP_SPEED, "a damaged speed is kept in range");
    }

    #[test]
    fn midi_items_and_instruments_are_saved_and_repaired() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        let t = project.tracks[0].id;
        project.set_instrument(t, "synth", None);
        let notes = vec![crate::Note { pitch: 60, velocity: 90, start: 0.25, length: 0.5 }];
        project.add_midi_clip_with(t, 3.0, 2.0, "Keys".into(), notes).unwrap();
        save(&project, &file).unwrap();
        let version = serde_json::from_str::<serde_json::Value>(&fs::read_to_string(&file).unwrap()).unwrap()["format_version"].clone();
        assert_eq!(version, 4, "older builds do not know MIDI items");
        assert_eq!(load(&file).unwrap(), project);

        let text = fs::read_to_string(&file).unwrap().replace("\"pitch\": 60", "\"pitch\": 250").replace("\"velocity\": 90", "\"velocity\": 0");
        fs::write(&file, text).unwrap();
        let loaded = load(&file).unwrap();
        let note = loaded.tracks[0].clips.iter().find(|c| c.is_midi()).unwrap().notes[0];
        assert_eq!((note.pitch, note.velocity), (127, 1));
    }

    #[test]
    fn a_pedal_or_pitch_bend_is_saved_and_needs_format_6() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        let t = project.tracks[0].id;
        let c = project.add_midi_clip_with(t, 0.0, 2.0, "Keys".into(), Vec::new()).unwrap();
        let pedal = crate::Control { time: 0.5, number: crate::midi::SUSTAIN_PEDAL, value: 127 };
        assert!(project.set_controls(c, vec![pedal]));
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 6, "an older build would drop the pedal when saving");
        assert_eq!(load(&file).unwrap(), project);

        let text = fs::read_to_string(&file).unwrap().replace("\"value\": 127", "\"value\": 9000");
        fs::write(&file, text).unwrap();
        let loaded = load(&file).unwrap();
        assert_eq!(loaded.tracks[0].clips.iter().find(|c| c.is_midi()).unwrap().controls, [pedal], "kept in range");
    }

    #[test]
    fn an_older_midi_item_keeps_leaving_out_a_note_held_over_its_start() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        // As Wren 0.11 wrote it: a note from 0 to 2 s, the item's start at 1 s.
        fs::write(
            &file,
            r#"{"format_version": 4, "next_id": 9, "tracks": [{"id": 1, "clips": [
                {"id": 2, "name": "m", "start": 0, "length": 3, "offset": 1, "source": {"type": "midi"},
                 "notes": [{"pitch": 60, "velocity": 90, "start": 0, "length": 2}]}
            ]}]}"#,
        )
        .unwrap();
        let project = load(&file).unwrap();
        let clip = &project.tracks[0].clips[0];
        assert!(!clip.plays_held_notes);
        assert_eq!(clip.heard_notes().count(), 0, "it sounds as it did");
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 4, "and is saved as it was");
        assert!(!fs::read_to_string(&file).unwrap().contains("plays_held_notes"));
    }

    #[test]
    fn a_note_held_over_an_items_start_aftertouch_and_programs_need_format_7() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        let t = project.tracks[0].id;
        let notes = vec![crate::Note { pitch: 60, velocity: 90, start: 0.0, length: 2.0 }];
        let c = project.add_midi_clip_with(t, 0.0, 3.0, "Keys".into(), notes).unwrap();
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 4, "a new item that holds nothing over its start reads anywhere");
        project.trim_clip_start(c, 1.0);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 7, "an older build would leave the held note out");
        assert_eq!(load(&file).unwrap(), project);

        project.trim_clip_start(c, 0.0);
        let program = crate::Control { time: 0.0, number: crate::midi::PROGRAM, value: 4 };
        project.set_controls(c, vec![program]);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 7, "an older build would drop the program change");
        assert_eq!(load(&file).unwrap(), project);
    }

    #[test]
    fn a_saved_sound_and_an_instrument_that_follows_more_need_format_7() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        let t = project.tracks[0].id;
        let notes = vec![crate::Note { pitch: 60, velocity: 90, start: 0.0, length: 1.0 }];
        let c = project.add_midi_clip_with(t, 0.0, 2.0, "Keys".into(), notes).unwrap();
        let synth = project.set_instrument(t, "synth", None).unwrap();
        project.fx_slot_mut(synth).unwrap().params.insert("controllers".into(), 1.0);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 4, "with no volume, pan or aftertouch to follow, it sounds the same anywhere");

        let pan = crate::Control { time: 0.5, number: 10, value: 0 };
        project.set_controls(c, vec![pan]);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 7, "an older build would leave the pan out");
        project.fx_slot_mut(synth).unwrap().params.insert("controllers".into(), 0.0);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 6, "switched off, it plays as before");

        let bend = crate::Control { time: 0.5, number: crate::midi::PITCH_BEND, value: 16383 };
        project.set_controls(c, vec![bend]);
        project.fx_slot_mut(synth).unwrap().params.insert("bend_range".into(), 12.0);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 7, "an older build would bend two semitones");
        project.fx_slot_mut(synth).unwrap().params.insert("bend_range".into(), 2.0);
        project.set_controls(c, Vec::new());

        let warm = SavedSound { kind: "synth".into(), name: "Warm".into(), params: [("cutoff".to_string(), 900.0)].into() };
        project.sounds.push(warm);
        save(&project, &file).unwrap();
        assert_eq!(format_of(&file), 7, "an older build would drop the sound's name");
        assert_eq!(load(&file).unwrap(), project);
    }

    #[test]
    fn folders_are_saved_in_the_routing_format_and_put_in_order_on_load() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        let mut project = sample_project(&dir.0);
        let t = project.tracks[0].id;
        let folder = project.new_folder_around(t).unwrap();
        project.set_collapsed(folder, true);
        save(&project, &file).unwrap();
        let version = serde_json::from_str::<serde_json::Value>(&fs::read_to_string(&file).unwrap()).unwrap()["format_version"].clone();
        assert_eq!(version, 3, "older builds play a folder as the bus it is");
        assert_eq!(load(&file).unwrap(), project);

        fs::write(
            &file,
            r#"{"tracks": [
                {"id": 1, "output": 3},
                {"id": 2, "collapsed": true},
                {"id": 3, "folder": true}
            ]}"#,
        )
        .unwrap();
        let p = load(&file).unwrap();
        let order: Vec<u64> = p.tracks.iter().map(|t| t.id.0).collect();
        assert_eq!(order, [2, 3, 1], "a folder's tracks come straight after it");
        assert!(!p.tracks[0].collapsed, "only a folder collapses");
    }

    #[test]
    fn damaged_automation_is_repaired() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        fs::write(
            &file,
            r#"{
              "format_version": 4,
              "tracks": [{
                "id": 2,
                "automation": [
                  {"target": {"type": "volume"}, "points": [{"time": 3, "value": 9}, {"time": -1, "value": 0.5}]},
                  {"target": {"type": "volume"}, "points": [{"time": 0, "value": 0}]},
                  {"target": {"type": "send", "target": 7}, "points": [{"time": 0, "value": 0}]},
                  {"target": {"type": "param", "fx": 8, "param": "gain"}, "points": [{"time": 0, "value": 0}]},
                  {"target": {"type": "pan"}, "points": []}
                ]
              }],
              "master": {"automation": [{"target": {"type": "pan"}, "points": [{"time": 0, "value": 0}]}]}
            }"#,
        )
        .unwrap();
        let p = load(&file).unwrap();
        let automation = &p.tracks[0].automation;
        assert_eq!(automation.len(), 1, "duplicates, missing sends and effects, and empty envelopes go");
        let points: Vec<(f64, f32)> = automation[0].points.iter().map(|p| (p.time, p.value)).collect();
        assert_eq!(points, vec![(0.0, 0.5), (3.0, 1.0)]);
        assert!(p.master.automation.is_empty(), "the master has no pan");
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
