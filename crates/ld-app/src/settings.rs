//! Machine settings (not project data), kept in `%APPDATA%\Wren`.
//! Settings from `%APPDATA%\LightDAW`, the folder used before the rename, are
//! copied over the first time.
//!
//! A portable copy (one with `portable.txt` beside the program) keeps them in
//! its own `Data` folder instead.

use ld_core::time::Grid;
use ld_core::{FxSlot, InputRouting};
use ld_engine::PracticeSettings;
use ld_engine::device::OutputChoice;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Which theme Wren is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    /// Dark or light as Windows is set, changing when it does.
    #[default]
    Windows,
    Dark,
    Light,
}

/// The colour of what is switched on or chosen and of the main buttons, Play
/// among them. None of them is red, which is for recording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Accent {
    #[default]
    Violet,
    Blue,
    Teal,
    Green,
    Orange,
    Pink,
}

impl Accent {
    pub const ALL: [Accent; 6] = [Accent::Violet, Accent::Blue, Accent::Teal, Accent::Green, Accent::Orange, Accent::Pink];

    pub fn name(self) -> &'static str {
        match self {
            Accent::Violet => "Violet",
            Accent::Blue => "Blue",
            Accent::Teal => "Teal",
            Accent::Green => "Green",
            Accent::Orange => "Orange",
            Accent::Pink => "Pink",
        }
    }
}

/// How the window was left, so that the next start looks the same.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub snap: bool,
    pub grid: Grid,
    /// The timeline follows the playhead.
    pub follow: bool,
    pub mixer: bool,
    pub mixer_height: f32,
    /// The sidebar with the track's, the item's and the song's settings.
    pub inspector: bool,
    pub track_height: f32,
    /// Items dragged or pasted over one another fade into each other.
    pub crossfade: bool,
    /// The window's size when it is not maximized.
    pub window: Option<[f32; 2]>,
    pub maximized: bool,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout {
            snap: true,
            grid: Grid::Beat,
            follow: true,
            mixer: true,
            mixer_height: 238.0,
            inspector: true,
            track_height: 84.0,
            crossfade: true,
            window: None,
            maximized: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub layout: Layout,
    pub appearance: Appearance,
    pub accent: Accent,
    /// Play through an ASIO driver instead of Windows audio.
    pub use_asio: bool,
    pub asio_driver: Option<String>,
    /// ASIO buffer size in samples; `None` keeps the size set in the driver.
    pub asio_buffer: Option<u32>,
    /// Windows device names; `None` follows the system default.
    pub output_device: Option<String>,
    /// Use Windows audio in exclusive mode, which has less delay but keeps
    /// the device from other programs.
    pub exclusive: bool,
    /// Exclusive-mode buffer size in samples; `None` takes the device's usual one.
    pub exclusive_buffer: Option<u32>,
    pub input_device: Option<String>,
    /// The first MIDI keyboard that plays and records armed instrument
    /// tracks. Wren 0.11 and older use only this one.
    pub midi_input: Option<String>,
    /// The other MIDI inputs in use, which play at the same time.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub more_midi_inputs: Vec<String>,
    /// Plugins, by kind, that run inside Wren instead of in a helper process.
    pub plugins_inside: BTreeSet<String>,
    /// Extra correction that moves recordings earlier, in milliseconds, for an
    /// audio setup with no figure of its own in `record_offsets`. Wren 0.4.0
    /// and older had this one figure for everything.
    pub record_offset_ms: f32,
    /// The same for each audio setup, by its name: measured with a loopback
    /// cable, or set by hand.
    pub record_offsets: BTreeMap<String, f32>,
    /// The same for notes played on a MIDI keyboard, which have a delay of
    /// their own. A setup with none has no correction.
    pub midi_record_offsets: BTreeMap<String, f32>,
    /// Audio setups that Wren has already offered to calibrate.
    pub calibration_offered: BTreeSet<String>,
    /// Let AI assistants work in the window that has a project open. Off
    /// until the user switches it on in Options > AI assistants.
    pub ai_link: bool,
    /// Leave imported audio where it is, instead of copying it into the
    /// project's folder.
    pub link_imports: bool,
    /// Bars of clicks before playing or recording starts from standing still; 0 is none.
    pub count_in_bars: u32,
    /// The input and effects of the last audio track recorded on, which "Record
    /// idea" gives a new Idea track.
    pub idea_setup: Option<IdeaSetup>,
    /// The Practice screen's metronome and Speed Trainer.
    pub practice: PracticeSettings,
    /// The project file last opened or saved, offered again at the next start.
    pub last_project: Option<PathBuf>,
    /// Where new projects are made; `None` is [`documents_dir`].
    pub projects_dir: Option<PathBuf>,
    /// Do not ask GitHub at start whether there is a newer Wren. Wren 0.7 and
    /// older had `check_updates` instead, which was off until chosen.
    pub no_update_check: bool,
    /// Keyboard shortcuts that differ from the defaults, by action.
    pub shortcuts: BTreeMap<String, Vec<String>>,
    /// Projects with a practice song, the one used last first, for the
    /// Practice screen's Songs menu.
    pub practice_songs: Vec<PracticeSongEntry>,
    /// The version of Wren last opened, to show what is new after an update.
    /// Wren 0.8.1 and older did not note it.
    pub seen_version: Option<String>,
    /// Sounds the user saved for the built-in instruments, offered in every
    /// project.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub my_sounds: Vec<ld_core::SavedSound>,
    /// On the Practice screen, hear only the song and the guitar track.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub song_and_guitar_only: bool,
}

/// A project with a practice song in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PracticeSongEntry {
    pub project: PathBuf,
    /// The song's name, as the Songs menu shows it.
    pub song: String,
}

/// Most songs the Songs menu remembers.
const MOST_SONGS: usize = 200;

/// Whether two paths name the same file, as Windows compares them.
fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

/// How a track that was recorded on was set up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IdeaSetup {
    pub input: InputRouting,
    pub fx: Vec<FxSlot>,
}

/// The files kept in the settings folder.
const FILES: [&str; 2] = ["settings.json", "vst3-plugins.json"];

/// A file with this name beside the program makes it portable: what Wren keeps
/// then stays in the program's folder, and nothing goes to `%APPDATA%`.
const PORTABLE_MARKER: &str = "portable.txt";

/// The program's folder, if this is a portable copy.
pub(crate) fn portable_root() -> Option<PathBuf> {
    portable_folder(std::env::current_exe().ok()?.parent()?)
}

fn portable_folder(program_dir: &Path) -> Option<PathBuf> {
    program_dir.join(PORTABLE_MARKER).is_file().then(|| program_dir.to_path_buf())
}

/// A portable copy writes down paths inside its own folder relative to it, so
/// they still work when the folder moves or the drive gets another letter.
pub(crate) fn path_to_keep(root: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(root).map_or_else(|_| path.to_path_buf(), Path::to_path_buf)
}

/// The other way round. Joining leaves a full path as it is.
pub(crate) fn path_to_use(root: &Path, kept: &Path) -> PathBuf {
    root.join(kept)
}

fn data_dir() -> Option<PathBuf> {
    if let Some(root) = portable_root() {
        return Some(root.join("Data"));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    let dir = base.join("Wren");
    adopt_old_settings(&base.join("LightDAW"), &dir);
    Some(dir)
}

/// Copies settings from the folder used before the program was renamed, once:
/// only while the new folder does not exist yet. The old folder is left as it
/// was.
fn adopt_old_settings(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    if std::fs::create_dir_all(new).is_err() {
        return;
    }
    for name in FILES {
        let from = old.join(name);
        if from.is_file() {
            let _ = std::fs::copy(&from, new.join(name));
        }
    }
}

/// Where recovery copies of unsaved work are kept.
pub(crate) fn recovery_dir() -> Option<PathBuf> {
    Some(data_dir()?.join("recovery"))
}

/// Where a new version is kept while it is put in place.
pub(crate) fn update_dir() -> Option<PathBuf> {
    Some(data_dir()?.join("update"))
}

/// The file every open Wren window holds a lock on.
pub(crate) fn open_file() -> Option<PathBuf> {
    Some(data_dir()?.join("open.lock"))
}

fn settings_file() -> Option<PathBuf> {
    Some(data_dir()?.join("settings.json"))
}

impl Settings {
    /// What these settings ask the engine to play through.
    pub fn output_choice(&self) -> OutputChoice<'_> {
        if self.use_asio {
            OutputChoice::Asio { driver: self.asio_driver.as_deref(), buffer: self.asio_buffer }
        } else if self.exclusive {
            OutputChoice::Exclusive { device: self.output_device.as_deref(), buffer: self.exclusive_buffer }
        } else {
            OutputChoice::Windows(self.output_device.as_deref())
        }
    }

    /// How many milliseconds earlier recordings are moved on this setup.
    pub fn record_offset(&self, setup: &str) -> f32 {
        self.record_offsets.get(setup).copied().unwrap_or(self.record_offset_ms)
    }

    /// How many milliseconds earlier notes from a MIDI keyboard are moved on this setup.
    pub fn midi_record_offset(&self, setup: &str) -> f32 {
        self.midi_record_offsets.get(setup).copied().unwrap_or(0.0)
    }

    /// Where the list of installed plugins is kept.
    pub fn plugin_cache() -> Option<PathBuf> {
        Some(data_dir()?.join("vst3-plugins.json"))
    }

    /// Whether Wren has kept settings here before.
    pub fn exist() -> bool {
        settings_file().is_some_and(|file| file.is_file())
    }

    /// Falls back to defaults if the file is absent or unreadable.
    pub fn load() -> Self {
        let mut settings: Self = settings_file()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        if let Some(root) = portable_root() {
            settings.last_project = settings.last_project.map(|kept| path_to_use(&root, &kept));
            settings.projects_dir = settings.projects_dir.map(|kept| path_to_use(&root, &kept));
            for entry in &mut settings.practice_songs {
                entry.project = path_to_use(&root, &entry.project);
            }
        }
        settings
    }

    /// Puts `project`, whose song is called `song`, first in the Songs menu.
    /// Returns whether that changed anything.
    pub fn remember_song(&mut self, project: &Path, song: &str) -> bool {
        let entry = PracticeSongEntry { project: project.to_path_buf(), song: song.to_string() };
        if self.practice_songs.first() == Some(&entry) {
            return false;
        }
        self.practice_songs.retain(|e| !same_path(&e.project, project));
        self.practice_songs.insert(0, entry);
        self.practice_songs.truncate(MOST_SONGS);
        true
    }

    /// Moves a remembered project from one file to another, as a rename does.
    /// Returns whether it was there.
    pub fn song_moved(&mut self, from: &Path, to: &Path) -> bool {
        let mut found = false;
        for entry in self.practice_songs.iter_mut().filter(|e| same_path(&e.project, from)) {
            entry.project = to.to_path_buf();
            found = true;
        }
        found
    }

    /// Every MIDI input in use.
    pub fn midi_inputs(&self) -> Vec<String> {
        self.midi_input.iter().chain(&self.more_midi_inputs).cloned().collect()
    }

    /// Uses the MIDI inputs `names`, each once.
    pub fn set_midi_inputs(&mut self, names: &[String]) {
        let mut names = names.iter().cloned();
        self.midi_input = names.next();
        self.more_midi_inputs = names.filter(|n| Some(n) != self.midi_input.as_ref()).collect();
        let mut seen = std::collections::BTreeSet::new();
        self.more_midi_inputs.retain(|n| seen.insert(n.clone()));
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = settings_file() else { return Ok(()) };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut kept = self.clone();
        if let Some(root) = portable_root() {
            kept.last_project = kept.last_project.map(|full| path_to_keep(&root, &full));
            kept.projects_dir = kept.projects_dir.map(|full| path_to_keep(&root, &full));
            for entry in &mut kept.practice_songs {
                entry.project = path_to_keep(&root, &entry.project);
            }
        }
        std::fs::write(path, serde_json::to_string_pretty(&kept)?)
    }
}

/// Where new projects, the demo song and the recordings of a not-yet-saved
/// project go, unless another place is chosen for projects.
pub fn documents_dir() -> PathBuf {
    if let Some(root) = portable_root() {
        return root.join("Projects");
    }
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| PathBuf::from(home).join("Documents"))
        .unwrap_or_else(std::env::temp_dir)
        .join("Wren")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_before_the_layout_was_kept_get_the_usual_one() {
        let old: Settings = serde_json::from_str(r#"{ "use_asio": true }"#).unwrap();
        let layout = old.layout;
        assert!(layout.snap && layout.follow && layout.mixer && layout.inspector && layout.crossfade);
        assert_eq!((layout.grid, layout.track_height, layout.mixer_height), (Grid::Beat, 84.0, 238.0));
        assert_eq!((layout.window, layout.maximized), (None, false));
    }

    #[test]
    fn practice_songs_keep_the_newest_first_without_repeats() {
        let mut settings = Settings::default();
        let (a, b) = (Path::new(r"C:\Songs\A\Saves\A.wren"), Path::new(r"C:\Songs\B\Saves\B.wren"));
        assert!(settings.remember_song(a, "Shadow Moses"));
        assert!(settings.remember_song(b, "Back in Black"));
        assert!(!settings.remember_song(b, "Back in Black"), "already first");
        assert!(settings.remember_song(Path::new(r"c:\songs\a\saves\a.wren"), "Shadow Moses"));
        let names: Vec<_> = settings.practice_songs.iter().map(|e| e.song.as_str()).collect();
        assert_eq!(names, ["Shadow Moses", "Back in Black"], "letter case makes no other file");
        for n in 0..40 {
            settings.remember_song(&PathBuf::from(format!(r"C:\x\{n}.wren")), "x");
        }
        assert_eq!(settings.practice_songs.len(), 42, "well over 30 are kept");
        for n in 40..300 {
            settings.remember_song(&PathBuf::from(format!(r"C:\x\{n}.wren")), "x");
        }
        assert_eq!(settings.practice_songs.len(), MOST_SONGS);
        assert!(settings.song_moved(Path::new(r"C:\x\299.wren"), Path::new(r"C:\y\299.wren")));
        assert_eq!(settings.practice_songs[0].project, Path::new(r"C:\y\299.wren"));
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(old.practice_songs.is_empty(), "settings from before still load");
    }

    #[test]
    fn settings_saved_before_asio_still_use_windows_audio() {
        let old = r#"{"output_device":"Speakers","input_device":null,"record_offset_ms":2.5}"#;
        let settings: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(settings.output_choice(), OutputChoice::Windows(Some("Speakers")));
        assert_eq!(settings.record_offset_ms, 2.5);
        assert_eq!(settings.practice, PracticeSettings::default(), "files from before Practice still load");
    }

    #[test]
    fn each_audio_setup_keeps_its_own_recording_delay() {
        // Wren 0.4.0 had one figure, which still holds for setups not measured.
        let old = r#"{"record_offset_ms":2.5}"#;
        let mut settings: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(settings.record_offset("ASIO: a"), 2.5);
        settings.record_offsets.insert("ASIO: a".into(), 7.0);
        assert_eq!((settings.record_offset("ASIO: a"), settings.record_offset("ASIO: b")), (7.0, 2.5));
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
    }

    #[test]
    fn assistants_cannot_work_in_the_window_until_the_user_says_so() {
        assert!(!Settings::default().ai_link);
        let old: Settings = serde_json::from_str(r#"{"output_device":"Speakers"}"#).unwrap();
        assert!(!old.ai_link, "files from before it do not have it on");
        let on = Settings { ai_link: true, ..Settings::default() };
        let text = serde_json::to_string(&on).unwrap();
        assert!(serde_json::from_str::<Settings>(&text).unwrap().ai_link);
    }

    #[test]
    fn notes_from_a_keyboard_have_a_figure_of_their_own_that_older_files_lack() {
        let old: Settings = serde_json::from_str(r#"{"record_offset_ms":2.5}"#).unwrap();
        assert_eq!(old.midi_record_offset("ASIO: a"), 0.0, "the audio figure is not the notes' figure");
        assert!(old.calibration_offered.is_empty());
        let mut settings = old;
        settings.midi_record_offsets.insert("ASIO: a".into(), 4.0);
        settings.calibration_offered.insert("ASIO: a".into());
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
        assert_eq!(settings.midi_record_offset("ASIO: b"), 0.0);
    }

    #[test]
    fn the_idea_setup_is_kept_and_is_absent_in_older_files() {
        let old: Settings = serde_json::from_str(r#"{"output_device":"Speakers"}"#).unwrap();
        assert_eq!(old.idea_setup, None);
        let setup = IdeaSetup { input: InputRouting::Stereo { first_channel: 2 }, fx: Vec::new() };
        let settings = Settings { idea_setup: Some(setup.clone()), ..Settings::default() };
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap().idea_setup, Some(setup));
    }

    #[test]
    fn the_count_in_is_kept_and_is_off_in_older_files() {
        let old: Settings = serde_json::from_str(r#"{"output_device":"Speakers"}"#).unwrap();
        assert_eq!(old.count_in_bars, 0);
        let settings = Settings { count_in_bars: 2, ..Settings::default() };
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap().count_in_bars, 2);
    }

    #[test]
    fn practice_settings_are_kept() {
        let mut settings = Settings::default();
        settings.practice.bpm = 132.0;
        settings.practice.trainer.enabled = true;
        settings.practice.trainer.unit = ld_engine::practice::StepUnit::Seconds;
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
        // A file with only part of the practice settings fills in the rest.
        let partial: Settings = serde_json::from_str(r#"{"practice":{"bpm":90,"trainer":{"every":8}}}"#).unwrap();
        assert_eq!(partial.practice.bpm, 90.0);
        assert_eq!(partial.practice.trainer.every, 8);
        assert_eq!(partial.practice.beats_per_bar, 4);
    }

    #[test]
    fn settings_from_before_the_rename_are_copied_once() {
        let base = std::env::temp_dir().join(format!("wren-settings-{}", std::process::id()));
        let (old, new) = (base.join("LightDAW"), base.join("Wren"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("settings.json"), "{\"use_asio\":true}").unwrap();
        std::fs::write(old.join("vst3-plugins.json"), "[]").unwrap();
        std::fs::write(old.join("other.txt"), "left alone").unwrap();

        adopt_old_settings(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "{\"use_asio\":true}");
        assert_eq!(std::fs::read_to_string(new.join("vst3-plugins.json")).unwrap(), "[]");
        assert!(!new.join("other.txt").exists());
        assert!(old.join("settings.json").exists(), "the old folder is kept");

        // Later changes in the new folder are never overwritten.
        std::fs::write(new.join("settings.json"), "{}").unwrap();
        adopt_old_settings(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "{}");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn only_a_folder_with_the_marker_is_portable() {
        let dir = std::env::temp_dir().join(format!("wren-portable-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(portable_folder(&dir), None);
        std::fs::write(dir.join(PORTABLE_MARKER), "").unwrap();
        assert_eq!(portable_folder(&dir), Some(dir.clone()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_portable_copy_keeps_working_after_it_moves() {
        let (before, after) = (Path::new("E:\\Wren"), Path::new("G:\\Tools\\Wren"));
        let kept = path_to_keep(before, &before.join("Projects").join("song.wren"));
        assert!(kept.is_relative());
        assert_eq!(path_to_use(after, &kept), after.join("Projects").join("song.wren"));
        // A project outside the program's folder is kept as it is.
        let elsewhere = Path::new("D:\\Music\\song.wren");
        assert_eq!(path_to_keep(before, elsewhere), elsewhere);
        assert_eq!(path_to_use(after, elsewhere), elsewhere);
    }

    #[test]
    fn choosing_asio_keeps_the_windows_devices_for_later() {
        let mut settings = Settings {
            output_device: Some("Speakers".into()),
            use_asio: true,
            asio_driver: Some("Interface ASIO".into()),
            asio_buffer: Some(128),
            ..Settings::default()
        };
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
        assert_eq!(
            settings.output_choice(),
            OutputChoice::Asio { driver: Some("Interface ASIO"), buffer: Some(128) }
        );
        settings.use_asio = false;
        assert_eq!(settings.output_choice(), OutputChoice::Windows(Some("Speakers")));
    }

    #[test]
    fn exclusive_mode_is_windows_audio_with_its_own_buffer() {
        let mut settings = Settings {
            output_device: Some("Speakers".into()),
            exclusive: true,
            exclusive_buffer: Some(64),
            asio_buffer: Some(256),
            ..Settings::default()
        };
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
        assert_eq!(settings.output_choice(), OutputChoice::Exclusive { device: Some("Speakers"), buffer: Some(64) });
        // ASIO comes first when both are set.
        settings.use_asio = true;
        assert!(matches!(settings.output_choice(), OutputChoice::Asio { buffer: Some(256), .. }));
        // Settings from before exclusive mode use shared mode.
        let old: Settings = serde_json::from_str(r#"{"output_device":"Speakers"}"#).unwrap();
        assert!(!old.exclusive);
    }
}
