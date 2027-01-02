//! The editor window.

mod appearance;
mod arrange;
mod assistant_link;
mod assistants;
mod audio;
mod auto_write;
mod take_lanes;
mod automation;
mod autosave;
mod calibrate;
mod clean_up;
mod controls;
mod devices;
mod driver_care;
mod dialogs;
mod files;
mod fx;
mod plugin_asked;
mod plugin_restarts;
#[cfg(test)]
mod gesture_tests;
mod mixer;
mod new_project;
mod packs;
mod goal;
mod hearing;
mod inspector;
pub(super) mod levels;
mod piano;
mod plugin_lanes;
mod metronome;
mod live_takes;
mod motion;
mod midi_inputs;
mod practice;
mod song;
mod sampler;
mod song_replace;
mod song_trainer;
mod tempo;
mod sounds;
mod stretch_markers;
#[cfg(feature = "ui-test")]
mod screenshot;
#[cfg(feature = "ui-test")]
mod screenshot_more;
mod shortcuts;
pub mod theme;
mod toolbar;
mod tracks;
mod twins;
mod updates;
mod whats_new;

use crate::clock;
use crate::loader::{Loader, Purpose, Request};
use crate::on_disk::{OnDisk, fingerprint};
use crate::stretcher::Stretcher;
use crate::session::Session;
use crate::settings::{IdeaSetup, Layout, Settings, documents_dir, open_file, portable_root, recovery_dir};
use crate::install;
use crate::update;
use audio::{Audio, Pulse, Restarts};
use shortcuts::{Action, Keymap};
use eframe::egui::{self, Key, Modifiers};
use ld_core::home::ProjectFolder;
use ld_core::time::Grid;
use ld_core::{ClipId, FxId, FxSlot, TrackId, persist};
use ld_engine::StretchKey;
use ld_core::persist::PendingTake;
use ld_engine::record::TakeRequest;
use ld_vst::{PluginHost, PluginStatus};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Displayed meters fall at this rate.
const METER_FALL_DB_PER_SECOND: f32 = 30.0;
const STATUS_SECONDS: u64 = 8;
/// Problems stay longer, as they need reading and doing something about. The
/// note has a close button for sooner.
const ERROR_SECONDS: u64 = 20;

/// How long a message stays.
fn status_seconds(is_error: bool) -> u64 {
    if is_error { ERROR_SECONDS } else { STATUS_SECONDS }
}
const STALLED: &str =
    "The audio driver stopped asking for audio, so nothing can play. To restart it, press Apply in Audio settings.";

/// The peak-hold tick stays this long before it drifts down.
const PEAK_HOLD_SECONDS: f32 = 1.2;
const PEAK_HOLD_FALL_DB_PER_SECOND: f32 = 14.0;

/// How much of the song plays before a punch-in's mark, to get into the groove.
const PUNCH_LEAD_BARS: f64 = 2.0;
/// How long playing goes on after the mark before a punch-in stops itself. The
/// input arrives a little late, so the end of the mark is not in yet at once.
const PUNCH_TAIL_SECONDS: f64 = 1.0;

/// A punch-in being recorded.
struct Punch {
    /// The marked part, in seconds: all that the recording replaces.
    from: f64,
    to: f64,
    /// Capture has been seen under way before the mark's end, so the playhead
    /// is this recording's and not where it was before.
    running: bool,
}

#[derive(Default)]
struct Level {
    peak: [f32; 2],
    /// The highest recent peak, drawn as a thin tick above the bar.
    hold: [f32; 2],
    hold_age: [f32; 2],
    clipped: bool,
}

pub struct App {
    session: Session,
    /// The open project's file: marked as open, and as it was last read.
    on_disk: OnDisk,
    audio: Audio,
    /// Restarts an ASIO driver has asked for lately.
    restarts: Restarts,
    /// Restarts after the driver stopped asking for audio, lately.
    stall_restarts: Restarts,
    /// Assistants working in this window, when the user has allowed it.
    link: assistant_link::Link,
    /// An exclusive-mode device that was lost, and waited for.
    comeback: driver_care::Comeback,
    comeback_looked: Option<Instant>,
    /// What was recorded in this run, by audio setup.
    recorded: Vec<driver_care::Recorded>,
    plugins: PluginHost,
    /// The engine is in calibration mode, for the window that measures the
    /// recording delay.
    calibrating: bool,
    /// A plugin whose window should open once the engine has loaded it.
    window_wanted: Option<FxId>,
    /// Plugins already reported as failing to load.
    plugin_failures_told: HashSet<FxId>,
    /// Plugins that have been started again by themselves after a crash.
    plugin_restarts: plugin_restarts::PluginRestarts,
    settings: Settings,
    /// The shortcuts, as the settings have changed them.
    keys: Keymap,
    loader: Loader,
    /// Bumped when the project is replaced, to drop stale loads.
    generation: u64,
    next_batch: u64,
    /// Where the next file of a multi-file import goes.
    batch_ends: HashMap<u64, f64>,
    loading: HashSet<PathBuf>,
    /// Newly imported files with more than two channels, and how many, still to
    /// be asked about.
    many_channels: Vec<(PathBuf, u16)>,
    /// Files that could not be loaded, with the reason.
    failed: HashMap<PathBuf, String>,
    stretcher: Stretcher,
    /// Stretched copies that could not be made, so they are not tried again.
    stretch_failed: HashSet<StretchKey>,

    view: arrange::View,
    drag: Option<arrange::Drag>,
    menu_clip: Option<ClipId>,
    /// The stretch marker right-clicked, `(item, index)`.
    menu_marker: Option<(ClipId, usize)>,
    /// The take lane a context menu was opened on, and the take clip under
    /// the pointer there.
    menu_take: Option<(TrackId, usize, Option<(f64, f64)>)>,
    /// The automation lane a context menu was opened on.
    menu_auto: Option<automation::LaneKey>,
    /// Moving a fader, knob or effect setting while playing writes it into
    /// its automation lane. Off until switched on; not saved.
    auto_write: bool,
    auto_pass: Option<auto_write::Pass>,
    /// Points chosen in one automation lane, to move or delete together.
    auto_chosen: Option<(automation::LaneKey, Vec<usize>)>,
    /// A track being dragged by its header in the track panel.
    track_drag: Option<TrackId>,
    /// A drag across the track panel, selecting the tracks it passes.
    track_sweep: Option<tracks::Sweep>,
    /// The fader held in the track panel with several tracks selected, and
    /// what the volumes were when it was taken hold of.
    volume_hold: Option<(TrackId, Vec<(TrackId, f32)>)>,
    /// The same for a pan knob.
    pan_hold: Option<(TrackId, Vec<(TrackId, f32)>)>,
    /// The balance of groups whose fader was pulled all the way down.
    balances: ld_core::Balances,
    snap: bool,
    grid: Grid,
    follow: bool,
    metronome: bool,
    show_mixer: bool,
    /// The sidebar, in a window with room for it.
    show_inspector: bool,
    inspector: inspector::Inspector,
    /// The tempo lane under the ruler.
    show_tempo: bool,
    /// When `settings.layout` last changed and is still to be written.
    layout_changed: Option<Instant>,
    /// Off in tests, which must not write the settings of whoever runs them.
    writes_settings: bool,
    readout: toolbar::Readout,
    /// The bars of the last count-in there was, for switching it on again.
    count_in_before: u32,
    screen: practice::Screen,
    screens: motion::Pages,
    practice: practice::Practice,
    /// The open effect window: a track, or `None` for the master bus.
    fx_window: Option<Option<TrackId>>,
    fx_selected: Option<ld_core::FxId>,
    /// The piano roll, open on a MIDI item.
    piano: Option<piano::PianoRoll>,
    /// Notes copied in the piano roll.
    copied_notes: Vec<ld_core::Note>,
    renaming: Option<(TrackId, String)>,
    dialog: Option<dialogs::Dialog>,
    /// What is new in this version, waiting for the dialogs before it.
    whats_new: Option<whats_new::WhatsNew>,
    /// Asking GitHub for the latest version, and what it said.
    update_check: Option<update::Check>,
    /// The audio and MIDI devices there are, for Audio settings.
    devices: devices::Devices,
    /// Plugins that are there more than once, kept in step.
    twins: twins::Twins,
    update_answer: Option<update::Answer>,
    /// A newer version being fetched, or ready to be installed.
    download: Option<update::Download>,
    /// How this copy can be updated, if it can.
    kind: Option<install::Kind>,
    /// Tells other Wren windows that this one is open. `None` in tests.
    presence: Option<install::Presence>,
    /// A project has just been opened: say if any of its files are lost.
    check_files: bool,
    /// Files found again since the last time the question of copying them
    /// was asked.
    found_files: Vec<PathBuf>,
    /// The project was made for a new song: save it once the song is read.
    save_when_song_read: bool,

    /// The user's intent; the engine only stops when told to.
    playing: bool,
    /// Where stopping goes back to while playing: where playing started, or
    /// where the user has sent it since.
    started_from: Option<f64>,
    /// Timeline position where the current recording began.
    recording_from: Option<f64>,
    /// Punch-in is on: recording replaces only the part marked in the ruler.
    punch: bool,
    /// The punch-in being recorded.
    punching: Option<Punch>,
    /// The loop that was on when recording began. Each time round it makes a take.
    recording_loop: Option<(f64, f64)>,
    /// Whether audio is being recorded, besides any notes.
    recording_audio: bool,
    /// The takes of the recording being made, and finished ones still being
    /// read back. The recovery copy names them until they are in the project.
    recording_takes: Vec<PendingTake>,
    loading_takes: Vec<PendingTake>,
    /// The recording as it is drawn, until its takes are on their tracks.
    live: live_takes::Live,
    /// Notes recorded from the MIDI keyboard so far.
    midi_taken: Vec<ld_engine::RecordedMidi>,
    levels: HashMap<Option<TrackId>, Level>,
    status: Option<(String, Instant, bool)>,
    /// `None` in tests that do not ask for it.
    autosave: Option<autosave::Autosave>,
    allow_close: bool,
    window_title: String,
    /// The screen scale that the smallest window size was last set for.
    smallest_size_scale: Option<f32>,
    #[cfg(feature = "ui-test")]
    screenshot: Option<screenshot::Shot>,
    #[cfg(feature = "ui-test")]
    script: Option<screenshot::Script>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>) -> Self {
        let had_settings = Settings::exist();
        let settings = Settings::load();
        let audio = Audio::open(settings.output_choice());
        let mut app = App::with_audio(&cc.egui_ctx, settings, audio);
        app.writes_settings = true;
        app.plugins = PluginHost::with_cache(Settings::plugin_cache());
        // Only new and changed plugin files are loaded, in other processes.
        if let Ok(program) = std::env::current_exe() {
            app.plugins.scan_if_changed(program.clone());
            // Each plugin runs in its own copy of Wren, so a crash cannot take
            // the editor with it.
            app.plugins.set_helper(program);
            // The song plays at once and each plugin joins in when it is loaded,
            // instead of the window waiting for all of them.
            app.plugins.set_background_loading(true);
            let inside = app.settings.plugins_inside.clone();
            app.plugins.set_inside(inside, &mut app.session.project);
        }
        #[cfg(feature = "ui-test")]
        {
            app.screenshot = screenshot::Shot::from_args();
            app.script = screenshot::Script::from_args();
        }
        if let Some(error) = app.audio.error.clone() {
            app.report_error(format!("No sound: {error}. See Options > Audio settings."));
        } else if let Some(note) = app.audio_note() {
            app.report_error(note);
        }
        app.autosave = recovery_dir().map(|folder| autosave::Autosave::new(folder, portable_root()));
        let nothing_asked_for = open.is_none();
        if let Some(path) = open {
            app.load_project(&path);
        }
        app.offer_recovery(nothing_asked_for);
        app.kind = install::Kind::of_this_copy();
        app.presence = open_file().and_then(|file| install::Presence::new(&file).ok());
        let updated = app.settle_update();
        #[cfg(feature = "ui-test")]
        let check = app.screenshot.is_none() && app.script.is_none();
        #[cfg(not(feature = "ui-test"))]
        let check = true;
        if check {
            app.note_version(had_settings, updated);
        }
        if check && !app.settings.no_update_check {
            app.check_for_updates(&cc.egui_ctx);
        }
        app
    }

    /// Asks whether to carry on with the project from last time.
    fn offer_last_project(&mut self) {
        let Some(path) = self.settings.last_project.clone() else { return };
        if path.is_file() {
            self.dialog = Some(dialogs::Dialog::Reopen(path));
        } else if self.status.is_none() {
            // A problem with the audio device matters more than this.
            self.info(format!("Your last project is no longer at {}", path.display()));
        }
    }

    /// Notes the open project's file, to offer it again at the next start.
    fn remember_project(&mut self) {
        let Some(path) = self.session.path.clone() else { return };
        let mut changed = false;
        if self.settings.last_project.as_ref() != Some(&path) {
            self.settings.last_project = Some(path.clone());
            changed = true;
        }
        // A project with a song is one of the songs the Practice screen lists.
        if let Some(song) = self.session.project.song_media().map(|m| m.name.clone()) {
            changed |= self.settings.remember_song(&path, &song);
        }
        if !changed {
            return;
        }
        // Tests leave the real settings file alone.
        if cfg!(not(test)) {
            if let Err(e) = self.settings.save() {
                self.report_error(format!("Could not save settings: {e}"));
            }
        }
    }

    /// Everything except choosing the audio device, so tests can run the editor
    /// without a window or hardware.
    fn with_audio(ctx: &egui::Context, settings: Settings, audio: Audio) -> Self {
        theme::apply(ctx, settings.appearance, settings.accent);
        let context = ctx.clone();
        let keys = Keymap::new(&settings.shortcuts);
        let layout = settings.layout.clone();
        App {
            session: Session::new(),
            on_disk: OnDisk::default(),
            audio,
            restarts: Restarts::default(),
            stall_restarts: driver_care::stall_restarts(),
            link: Default::default(),
            comeback: Default::default(),
            comeback_looked: None,
            recorded: Vec::new(),
            plugins: PluginHost::new(Default::default()),
            window_wanted: None,
            calibrating: false,
            plugin_failures_told: HashSet::new(),
            plugin_restarts: Default::default(),
            count_in_before: settings.count_in_bars,
            settings,
            keys,
            loader: Loader::new(move || context.request_repaint()),
            generation: 0,
            next_batch: 0,
            batch_ends: HashMap::new(),
            loading: HashSet::new(),
            many_channels: Vec::new(),
            failed: HashMap::new(),
            stretcher: {
                let context = ctx.clone();
                Stretcher::new(move || context.request_repaint())
            },
            stretch_failed: HashSet::new(),
            view: arrange::View::with_track_height(layout.track_height),
            drag: None,
            menu_clip: None,
            menu_marker: None,
            menu_take: None,
            menu_auto: None,
            auto_write: false,
            auto_pass: None,
            auto_chosen: None,
            track_drag: None,
            track_sweep: None,
            volume_hold: None,
            pan_hold: None,
            balances: Default::default(),
            snap: layout.snap,
            grid: layout.grid,
            follow: layout.follow,
            metronome: false,
            show_mixer: layout.mixer,
            show_inspector: layout.inspector,
            inspector: Default::default(),
            show_tempo: false,
            layout_changed: None,
            writes_settings: false,
            readout: toolbar::Readout::default(),
            screen: practice::Screen::Arrange,
            screens: Default::default(),
            practice: practice::Practice::default(),
            fx_window: None,
            fx_selected: None,
            piano: None,
            copied_notes: Vec::new(),
            renaming: None,
            dialog: None,
            whats_new: None,
            update_check: None,
            devices: Default::default(),
            twins: Default::default(),
            update_answer: None,
            download: None,
            kind: None,
            presence: None,
            check_files: false,
            found_files: Vec::new(),
            save_when_song_read: false,
            playing: false,
            started_from: None,
            recording_from: None,
            punch: false,
            punching: None,
            recording_loop: None,
            recording_audio: false,
            recording_takes: Vec::new(),
            loading_takes: Vec::new(),
            live: live_takes::Live::default(),
            midi_taken: Vec::new(),
            levels: HashMap::new(),
            status: None,
            autosave: None,
            allow_close: false,
            window_title: String::new(),
            smallest_size_scale: None,
            #[cfg(feature = "ui-test")]
            screenshot: None,
            #[cfg(feature = "ui-test")]
            script: None,
        }
    }

    /// Notes how the window is laid out now, and writes it down once it has
    /// stayed so for a moment.
    fn keep_layout(&mut self, ctx: &egui::Context) {
        let mut now = self.settings.layout.clone();
        now.snap = self.snap;
        now.grid = self.grid;
        now.follow = self.follow;
        now.mixer = self.show_mixer;
        now.inspector = self.show_inspector;
        now.track_height = self.view.track_height;
        (now.window, now.maximized) = ctx.input(|i| window_to_keep(i.viewport(), &now));
        if now != self.settings.layout {
            self.settings.layout = now;
            self.layout_changed = Some(Instant::now());
        }
        const SETTLED: Duration = Duration::from_millis(500);
        match self.layout_changed {
            Some(changed) if changed.elapsed() >= SETTLED => self.write_layout(),
            Some(_) => ctx.request_repaint_after(SETTLED),
            None => {}
        }
    }

    fn write_layout(&mut self) {
        if self.layout_changed.take().is_some()
            && self.writes_settings
            && let Err(e) = self.settings.save()
        {
            self.report_error(format!("The window's layout could not be saved: {e}"));
        }
    }

    /// Writes the settings after the user's own sounds changed.
    fn sounds_changed(&mut self) {
        // Tests leave the real settings file alone.
        if cfg!(not(test))
            && let Err(e) = self.settings.save()
        {
            self.report_error(format!("Your sounds could not be saved: {e}"));
        }
    }

    fn info(&mut self, message: impl Into<String>) {
        self.status = Some((message.into(), Instant::now(), false));
    }

    fn report_error(&mut self, message: impl Into<String>) {
        self.status = Some((message.into(), Instant::now(), true));
    }

    // ---- project files --------------------------------------------------

    fn replace_session(&mut self, session: Session) {
        self.stop();
        self.loading_takes.clear();
        self.live = live_takes::Live::default();
        // The outgoing project is saved, or the user chose to drop its changes.
        if let Some(autosave) = &mut self.autosave {
            autosave.discard();
        }
        // The new project numbers its effects from the start again.
        self.plugins.forget_all();
        self.window_wanted = None;
        self.plugin_failures_told.clear();
        self.plugin_restarts = Default::default();
        self.auto_pass = None;
        self.auto_chosen = None;
        self.session = session;
        self.save_when_song_read = false;
        self.audio.forget_others(&self.session.project);
        self.generation += 1;
        self.loading.clear();
        self.failed.clear();
        self.many_channels.clear();
        self.batch_ends.clear();
        self.levels.clear();
        self.fx_window = None;
        self.piano = None;
        self.renaming = None;
        self.drag = None;
        self.track_drag = None;
        self.track_sweep = None;
        self.volume_hold = None;
        self.pan_hold = None;
        self.balances = Default::default();
        self.view = arrange::View::default();
        self.check_files = true;
        if let Some(controller) = &mut self.audio.controller {
            controller.seek(0.0);
        }
    }

    fn load_project(&mut self, path: &Path) {
        if has_extension(path, &[ld_core::pack::EXTENSION]) {
            self.open_pack(path.to_path_buf());
            return;
        }
        // Before it is read: a change made in between is then noticed.
        let seen = fingerprint(path);
        match persist::load(path) {
            Ok(project) => {
                // Recordings are placed next to the project, so keep it absolute.
                let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
                self.on_disk.opened(&path, seen);
                self.replace_session(Session::open(project, Some(path)));
                self.remember_project();
            }
            Err(e) => self.report_error(format!("Could not open {}: {e}", path.display())),
        }
    }

    // ---- audio files ----------------------------------------------------

    /// Requests every file the project uses that is not in memory yet, or is
    /// there with its channels mixed the other way. This covers opening, undo,
    /// paste, a change of channel mix and a change of device sample rate.
    fn load_missing_media(&mut self) {
        let rate = self.audio.rate();
        let wanted: Vec<(PathBuf, bool)> = self
            .session
            .project
            .media
            .iter()
            .filter(|m| {
                let ready = self.audio.library.get(&m.path).is_some_and(|l| l.mix_down == m.mix_down);
                !ready && !self.loading.contains(&m.path) && !self.failed.contains_key(&m.path)
            })
            .map(|m| (m.path.clone(), m.mix_down))
            .collect();
        for (path, mix_down) in wanted {
            self.loading.insert(path.clone());
            self.loader.request(Request {
                path,
                sample_rate: rate,
                mix_down,
                generation: self.generation,
                purpose: Purpose::Project,
                copy_to: None,
            });
        }
    }

    /// Keeps a stretched copy of each file for every speed and pitch the
    /// project's clips play it at, making new ones in the background.
    fn stretch_clips(&mut self) {
        for done in self.stretcher.poll() {
            let current = self.audio.library.get(&done.key.path).is_some_and(|s| Arc::ptr_eq(s, &done.source));
            if !current {
                continue;
            }
            match done.result {
                Ok(made) => self.audio.insert_stretched(done.key, made),
                Err(e) => {
                    self.report_error(format!("Could not stretch {}: {e}", done.key.path.display()));
                    self.stretch_failed.insert(done.key);
                }
            }
        }
        let project = &self.session.project;
        let keys: HashSet<StretchKey> = project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter(|c| c.is_stretched())
            .filter_map(|c| Some(StretchKey::of(&project.media(c.source.media()?)?.path, c)))
            .chain(self.song_trainer_keys())
            .filter(|key| !self.stretch_failed.contains(key))
            .collect();
        self.audio.keep_stretched(&keys);
        self.stretcher.want(keys, &self.audio.library);
    }

    /// Imports files. With a `track` they are laid end to end on it; without
    /// one each gets its own track.
    fn import_files(&mut self, paths: Vec<PathBuf>, track: Option<TrackId>, position: f64) {
        self.next_batch += 1;
        let batch = self.next_batch;
        for path in paths {
            let path = std::path::absolute(&path).unwrap_or(path);
            self.failed.remove(&path);
            // A file the project already has is read the way it is set to be.
            let mix_down = self.session.project.media.iter().any(|m| m.path == path && m.mix_down);
            self.loader.request(Request {
                path,
                sample_rate: self.audio.rate(),
                mix_down,
                generation: self.generation,
                purpose: Purpose::Import { batch, track, position },
                copy_to: self.copy_folder(),
            });
        }
    }

    /// Reads the file at `path` for the sampler `fx`, copying it into the
    /// project folder like an import. With `add` it plays it beside the files
    /// it has.
    fn choose_sample(&mut self, fx: FxId, path: PathBuf, add: bool) {
        let path = std::path::absolute(&path).unwrap_or(path);
        self.failed.remove(&path);
        self.loader.request(Request {
            path,
            sample_rate: self.audio.rate(),
            mix_down: false,
            generation: self.generation,
            purpose: Purpose::Sample { fx, add },
            copy_to: None,
        });
    }

    /// The project folder that new audio is copied into: none while that is
    /// switched off, or while the project has no folder yet.
    fn copy_folder(&self) -> Option<ProjectFolder> {
        if self.settings.link_imports {
            return None;
        }
        // A project being saved for the first time already has its folder.
        let saving = match &self.dialog {
            Some(dialogs::Dialog::Collecting(job)) => Some(job.save_to()),
            _ => None,
        };
        saving.or(self.session.path.as_deref()).map(ProjectFolder::of)
    }

    fn receive_loaded(&mut self) {
        while let Some(loaded) = self.loader.poll() {
            let request = loaded.request;
            if request.generation != self.generation {
                continue;
            }
            self.loading.remove(&request.path);
            let media = match loaded.result {
                Ok(media) => media,
                Err(e) => {
                    self.take_read(&request.purpose);
                    // The files a project has lost are listed in a window of
                    // their own when it is opened.
                    let listed = self.check_files || matches!(self.dialog, Some(dialogs::Dialog::Missing(_)));
                    if !(listed && matches!(request.purpose, Purpose::Project) && !request.path.exists()) {
                        self.report_error(format!("{}: {e}", request.path.display()));
                    }
                    self.failed.insert(request.path, e);
                    continue;
                }
            };
            if request.sample_rate != self.audio.rate() {
                // The device changed while loading.
                self.loader.request(Request { sample_rate: self.audio.rate(), ..request });
                continue;
            }
            // A sound too long for a sampler is turned down before it is copied in.
            if matches!(request.purpose, Purpose::Sample { .. }) && media.source_duration > ld_dsp::MAX_SAMPLE_SECONDS + 0.05 {
                let name = request.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let seconds = media.source_duration.round() as u64;
                self.report_error(format!(
                    "{name} is {}:{:02} long. A sampler plays sounds up to a minute long.",
                    seconds / 60,
                    seconds % 60
                ));
                continue;
            }
            if let Some(e) = loaded.copy_error {
                self.report_error(format!(
                    "Could not copy {} into the project folder: {e}. The song uses it where it is.",
                    request.path.display()
                ));
            } else if request.copy_to.is_none() && !matches!(request.purpose, Purpose::Project) {
                // The project was saved while this was loading.
                if let Some(home) = self.copy_folder().filter(|home| !home.holds(&request.path)) {
                    self.loader.request(Request { copy_to: Some(home), ..request });
                    continue;
                }
            }
            let (duration, channels, source_rate) = (media.source_duration, media.source_channels, media.source_rate);
            let path = request.path;
            let file_channels = media.file_channels;
            self.audio.insert(path.clone(), media);
            self.take_read(&request.purpose);
            match request.purpose {
                Purpose::Project => {}
                Purpose::Import { batch, track, position } => {
                    let position = match track {
                        Some(_) => self.batch_ends.get(&batch).copied().unwrap_or(position),
                        None => position,
                    };
                    let new_file = !self.session.project.media.iter().any(|m| m.path == path);
                    if new_file && file_channels > 2 {
                        self.many_channels.push((path.clone(), file_channels));
                    }
                    self.session
                        .place_audio(path, duration, channels, source_rate, track, position, "Import audio");
                    self.batch_ends.insert(batch, position + duration);
                }
                Purpose::Sample { fx, add } => {
                    let done = if add {
                        self.session.add_sample_file(fx, path.clone(), duration, channels, source_rate)
                    } else {
                        self.session.set_sample(fx, path.clone(), duration, channels, source_rate)
                    };
                    if done {
                        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        self.info(format!("The sampler plays {name}"));
                    }
                }
                Purpose::Song => {
                    let new_file = !self.session.project.media.iter().any(|m| m.path == path);
                    if new_file && file_channels > 2 {
                        self.many_channels.push((path.clone(), file_channels));
                    }
                    self.song_loaded(path, duration, channels, source_rate);
                }
                Purpose::Take { track, start, looped, punch, speeds } => {
                    let lanes =|s: &Session| s.project.track(track).map_or(0, |t| t.takes.len());
                    let before = lanes(&self.session);
                    match punch {
                        Some(punch) => {
                            self.session.place_punch(path, duration, channels, source_rate, track, start, punch);
                        }
                        None => {
                            self.session.place_take(path, duration, channels, source_rate, track, start, looped, &speeds);
                        }
                    }
                    // New takes are shown, to be comped.
                    if lanes(&self.session) > before {
                        self.view.takes_open.insert(track);
                    }
                }
            }
        }
    }

    /// Reads a finished recording back, to be put on its track.
    fn load_take(&mut self, take: PendingTake) {
        let PendingTake { track, start, looped, punch, .. } = take;
        let speeds = take.speeds.clone();
        self.loader.request(Request {
            path: take.path.clone(),
            sample_rate: self.audio.rate(),
            mix_down: false,
            generation: self.generation,
            purpose: Purpose::Take { track, start, looped, punch, speeds },
            copy_to: self.copy_folder(),
        });
        self.loading_takes.push(take);
    }

    /// A take that was being read is placed, or cannot be.
    fn take_read(&mut self, purpose: &Purpose) {
        if let Purpose::Take { track, start, .. } = *purpose {
            self.loading_takes.retain(|t| t.track != track || t.start != start);
        }
    }

    // ---- transport ------------------------------------------------------

    /// Where the playhead is while playing, otherwise the edit cursor.
    fn position(&self) -> f64 {
        match &self.audio.controller {
            Some(c) if self.playing => c.position(),
            _ => self.session.cursor,
        }
    }

    /// Whether sound cannot start because the driver has gone quiet. Says so.
    fn refuse_while_stalled(&mut self) -> bool {
        let stalled = self.audio.stalled();
        if stalled {
            self.report_error(STALLED);
        }
        stalled
    }

    fn watch_audio(&mut self) {
        match self.audio.watch(Instant::now()) {
            Some(Pulse::Stopped) => {
                // Keeps any take, and shows that nothing is playing.
                self.stop();
                if let Some(controller) = &mut self.audio.controller {
                    controller.practice_stop();
                }
                // The take is closed by now. A driver that stalls is started again.
                let asio = self.audio.io.as_ref().is_some_and(|io| io.is_asio());
                let now = Instant::now();
                let recording = self.audio.io.as_ref().is_some_and(|io| io.is_recording());
                if driver_care::after_stall(recording, &mut self.stall_restarts, now)
                    == driver_care::StallStep::Restart
                {
                    if asio {
                        self.reopen_audio();
                        if self.audio.error.is_none() && self.audio_note().is_none() {
                            self.info("The ASIO driver stopped asking for audio, so Wren started it again.");
                        }
                    } else {
                        // Windows may still be putting its audio right, so it
                        // is given a moment, and more than one try.
                        self.wait_for_audio(now);
                        self.report_error("Windows audio stopped. Wren is starting it again.");
                    }
                } else {
                    self.report_error(STALLED);
                }
            }
            Some(Pulse::Resumed) => {
                self.comeback.forget();
                self.info("The audio device is running again.");
            }
            None => {}
        }
    }

    fn play(&mut self) {
        if self.refuse_while_stalled() {
            return;
        }
        let Some(controller) = &mut self.audio.controller else {
            self.report_error("No audio device. Choose one in Options > Audio settings.");
            return;
        };
        controller.seek(self.session.cursor);
        // A song on the Practice screen has a tempo of its own, which the
        // project's clicks would not fit.
        self.playing = if self.screen == practice::Screen::Arrange { controller.play_counted_in() } else { controller.play() };
        self.started_from = self.playing.then_some(self.session.cursor);
        self.view.resume_following();
    }

    /// Stops playing or recording and goes back to where it started, so that
    /// the next play is of the same part.
    fn stop(&mut self) {
        // A take that is placed now is a step apart from the fader moves.
        auto_write::finish(self);
        if self.recording_from.is_some() {
            self.stop_recording();
        } else if let Some(controller) = &mut self.audio.controller {
            controller.stop();
        }
        self.playing = false;
        if let Some(from) = self.started_from.take() {
            self.session.cursor = from;
        }
    }

    /// Stops where the song is, so that the next play goes on from there, or
    /// plays. A recording stops as with any stop.
    fn pause(&mut self) {
        if !self.playing {
            self.play();
            return;
        }
        let at = self.position();
        self.started_from = None;
        self.stop();
        self.session.cursor = at;
    }

    /// Play, or stop as the user asks for it: the view goes back with the
    /// playhead if it was following. After a recording it stays on the take.
    fn toggle_play(&mut self) {
        if !self.playing {
            self.play();
            return;
        }
        let recording = self.recording_from.is_some();
        self.stop();
        if self.follow && !recording {
            self.view.reveal(self.session.cursor);
        }
    }

    /// Moves the edit cursor, and the playhead with it while playing.
    fn seek(&mut self, seconds: f64) {
        self.session.cursor = seconds.max(0.0);
        if self.playing {
            self.started_from = Some(self.session.cursor);
        }
        self.view.resume_following();
        if self.recording_from.is_none() {
            if let Some(controller) = &mut self.audio.controller {
                if self.playing {
                    controller.seek(self.session.cursor);
                }
            }
        }
    }

    fn recordings_dir(&self) -> PathBuf {
        match self.session.path.as_deref() {
            Some(file) => ProjectFolder::of(file).recordings(),
            None => documents_dir().join("Recordings"),
        }
    }

    fn toggle_record(&mut self) {
        if self.recording_from.is_some() {
            self.stop();
        } else {
            self.start_recording();
        }
    }

    fn start_recording(&mut self) {
        self.start_recording_named(None);
    }

    /// One press: gets a track ready to record on (see [`Session::prepare_idea`]),
    /// starts recording, and names the file by the date and time. Pressed while
    /// recording, it stops. The press is the user's yes to opening the input.
    fn record_idea(&mut self) {
        if self.recording_from.is_some() {
            self.stop();
            return;
        }
        if self.refuse_while_stalled() {
            return;
        }
        // The input is tried again, so that a failure is told again.
        self.audio.retry_input();
        let track = self.session.prepare_idea(self.settings.idea_setup.as_ref());
        // After what was recorded on the track before, not over it.
        let end = self.session.project.track(track).map_or(0.0, |t| t.clips.iter().map(|c| c.start + c.length).fold(0.0, f64::max));
        if end > 0.0 {
            self.session.cursor = end;
        }
        self.start_recording_named(Some(clock::now().idea_name()));
    }

    /// Remembers the input and effects of the track that is being recorded on,
    /// for the next new Idea track.
    fn remember_setup(&mut self, track: TrackId) {
        // The plugins hold their own settings until they are asked for them.
        self.capture_plugins();
        let Some(t) = self.session.project.track(track) else { return };
        let setup = IdeaSetup { input: t.input, fx: t.fx.iter().filter(|s| !s.instrument).cloned().map(|s| FxSlot { sidechain: None, ..s }).collect() };
        if self.settings.idea_setup.as_ref() != Some(&setup) {
            self.settings.idea_setup = Some(setup);
            // Tests leave the real settings file alone.
            if cfg!(not(test)) {
                if let Err(e) = self.settings.save() {
                    self.report_error(format!("Could not save settings: {e}"));
                }
            }
        }
    }

    /// Starts recording on the armed tracks. With a `name` the file is called
    /// that, as far as it is not taken already.
    fn start_recording_named(&mut self, name: Option<String>) {
        if self.refuse_while_stalled() {
            return;
        }
        let armed: Vec<_> = self
            .session
            .project
            .tracks
            .iter()
            .filter(|t| t.armed)
            .map(|t| (t.id, t.name.clone(), t.input, t.has_instrument()))
            .collect();
        if armed.is_empty() {
            self.report_error("Arm a track before recording: click the dot beside its name.");
            return;
        }
        // Record idea, which names its file, and the song on the Practice
        // screen record as they always do.
        let punch = if self.punch && name.is_none() && self.screen == practice::Screen::Arrange {
            let Some(region) = self.session.project.loop_region else {
                self.report_error("Punch is on: drag in the ruler to mark the part to replace, then record.");
                return;
            };
            if armed.iter().any(|a| a.3) {
                self.report_error("Punch-in records audio only. Turn Punch off to record notes.");
                return;
            }
            Some((region.start, region.end))
        } else {
            None
        };
        // Tracks with an instrument record notes; the others record audio.
        let (notes, audio): (Vec<_>, Vec<_>) = armed.into_iter().partition(|a| a.3);
        if !notes.is_empty() && !self.audio.has_midi_input() {
            self.report_error("To record notes, choose a MIDI input in Options > Audio settings.");
            if audio.is_empty() {
                return;
            }
        }
        let mut takes = Vec::new();
        let recorded_on = audio.first().map(|a| a.0);
        let folder = self.recordings_dir();
        if !audio.is_empty() {
            if let Some(error) = self.audio.sync_input(&self.session.project, self.settings.input_device.as_deref(), false) {
                self.report_error(error);
                return;
            }
            if let Err(e) = std::fs::create_dir_all(&folder) {
                self.report_error(format!("Could not create {}: {e}", folder.display()));
                return;
            }
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let several = audio.len() > 1;
            takes = audio
                .into_iter()
                .map(|(track, track_name, routing, _)| TakeRequest {
                    track,
                    routing,
                    path: match &name {
                        Some(name) => {
                            let wanted = if several { format!("{name} {}", safe_file_name(&track_name)) } else { name.clone() };
                            free_file(&folder, &wanted)
                        }
                        None => folder.join(format!("{}-{}-{stamp}.wav", safe_file_name(&track_name), track.0)),
                    },
                })
                .collect();
        }
        let with_audio = !takes.is_empty();
        let wanted: Vec<(TrackId, PathBuf)> = takes.iter().map(|t| (t.track, t.path.clone())).collect();
        let was_playing = self.playing;
        let cursor = self.session.cursor;
        // Notes left from before are not part of this take.
        let mut stale = Vec::new();
        self.audio.take_recorded_midi(&mut stale);
        let audio = &mut self.audio;
        let Some(controller) = &mut audio.controller else {
            self.report_error("No audio device to record with.");
            return;
        };
        let from = match punch {
            // A punch-in starts from its own run-up, playing or not.
            Some((mark, _)) => {
                let from = self.session.project.seconds_before(mark, PUNCH_LEAD_BARS).max(0.0);
                controller.seek(from);
                from
            }
            None => {
                if !was_playing {
                    controller.seek(cursor);
                }
                controller.position()
            }
        };
        controller.set_punch(punch);
        let started = match &mut audio.io {
            Some(io) if with_audio => io.start_recording(controller, takes).map_err(|e| e.to_string()),
            None if with_audio => Err("No audio device to record from.".to_string()),
            _ if controller.record_notes() => Ok(()),
            _ => Err("The audio engine did not respond.".to_string()),
        };
        match started {
            Ok(()) => {
                let project = &self.session.project;
                // As the engine plays it, at the Speed Trainer's speed.
                self.recording_loop = self
                    .heard_loop()
                    .filter(|_| project.loop_enabled && punch.is_none())
                    .map(|r| (r.start, r.end));
                self.punching = punch.map(|(from, to)| Punch { from, to, running: false });
                self.playing = true;
                if !was_playing {
                    self.started_from = Some(cursor);
                }
                self.recording_from = Some(from);
                self.recording_audio = with_audio;
                let looped = self.recording_loop.filter(|&(_, end)| from < end);
                let pending = |(track, path)| PendingTake { track, path, start: from, looped, punch, speeds: Vec::new() };
                self.recording_takes = wanted.into_iter().map(pending).collect();
                let takes = self.audio.io.as_ref().map(|io| io.live_takes().to_vec()).unwrap_or_default();
                self.live = live_takes::Live { takes, start: from, looped, punch, laps: Vec::new() };
                self.midi_taken.clear();
                self.view.resume_following();
                if let Some(track) = recorded_on {
                    self.remember_setup(track);
                }
                if punch.is_some() {
                    self.info("Punch-in: play along. Only the marked part is replaced.");
                } else if with_audio {
                    self.info(format!("Recording to {}", folder.display()));
                } else {
                    self.info("Recording notes");
                }
            }
            Err(e) => {
                if let Some(controller) = &mut self.audio.controller {
                    controller.set_punch(None);
                }
                self.report_error(e);
            }
        }
    }

    /// Stops a punch-in by itself once its mark is past.
    fn follow_punch(&mut self) {
        let (Some(punch), Some(controller)) = (&mut self.punching, &self.audio.controller) else { return };
        let position = controller.position();
        punch.running |= controller.is_capturing() && position < punch.to;
        if punch.running && position >= punch.to + PUNCH_TAIL_SECONDS {
            self.stop();
        }
    }

    fn stop_recording(&mut self) {
        let speeds = self.trainer_speeds();
        let from = self.recording_from.take();
        self.playing = false;
        let looped = self.recording_loop.take();
        let punch = self.punching.take().map(|p| (p.from, p.to));
        self.recording_takes.clear();
        let stopped_at = self.audio.controller.as_ref().map(|c| c.position());
        if std::mem::take(&mut self.recording_audio) {
            self.stop_audio_recording(looped, punch, speeds);
        } else if let Some(controller) = &mut self.audio.controller {
            controller.stop();
        }
        if let Some(from) = from {
            self.finish_midi_take(from, stopped_at.unwrap_or(from), looped);
        }
    }

    fn stop_audio_recording(&mut self, looped: Option<(f64, f64)>, punch: Option<(f64, f64)>, speeds: Vec<f64>) {
        let (Some(io), Some(controller)) = (&mut self.audio.io, &mut self.audio.controller) else { return };
        let short_of_mark = punch.is_some_and(|(from, _)| controller.position() <= from);
        let offset = record_offset(&self.settings, io);
        let setup = io.input_info().map(|_| io.setup_name(""));
        match io.stop_recording(controller, offset) {
            Ok(_) if short_of_mark => self.info("Stopped before the mark, so nothing was replaced."),
            Ok(result) => {
                // Playing only jumps back at the end of a loop it starts before.
                let looped = looped.filter(|&(_, end)| result.played_from < end);
                (self.live.start, self.live.looped) = (result.start, looped);
                // Kept, so that a new figure for this setup can move them.
                if let Some(setup) = &setup {
                    let files = result.takes.iter().map(|t| t.path.clone());
                    match self.recorded.iter_mut().find(|r| &r.setup == setup) {
                        Some(r) => r.files.extend(files),
                        None => self.recorded.push(driver_care::Recorded { setup: setup.clone(), files: files.collect() }),
                    }
                }
                for take in &result.takes {
                    let (track, path, start) = (take.track, take.path.clone(), result.start);
                    self.load_take(PendingTake { track, path, start, looped, punch, speeds: speeds.clone() });
                }
                if result.dropped_frames > 0 {
                    let lost = result.dropped_frames as f64 / f64::from(result.sample_rate);
                    self.report_error(format!("The disk could not keep up: {lost:.2} s of input was lost."));
                } else if result.takes.is_empty() {
                    self.report_error("Nothing was recorded: no audio arrived from the input.");
                } else {
                    self.info(format!("Recorded {} take(s)", result.takes.len()));
                }
            }
            Err(e) => self.report_error(e.to_string()),
        }
    }

    /// Puts the notes played while recording on the armed tracks with an
    /// instrument that heard them; round a loop, each time round is a take.
    fn finish_midi_take(&mut self, from: f64, stopped_at: f64, looped: Option<(f64, f64)>) {
        self.audio.take_recorded_midi(&mut self.midi_taken);
        let taken = std::mem::take(&mut self.midi_taken);
        if !self.audio.has_midi_input() {
            return;
        }
        let mut groups = self.recorded_groups(&taken, from, stopped_at, looped);
        // The keyboard's own delay on this setup, as measured for it.
        if let Some(io) = &self.audio.io {
            let seconds = f64::from(self.settings.midi_record_offset(&io.setup_name(""))) / 1000.0;
            for pass in groups.iter_mut().flat_map(|g| &mut g.passes) {
                driver_care::shift_recorded_notes(&mut pass.notes, &mut pass.controls, seconds);
            }
        }
        let count = self.session.add_recorded_notes(&groups);
        if !self.status.as_ref().is_some_and(|s| s.2) {
            match count {
                0 => self.info("No notes were played."),
                n => self.info(format!("Recorded {n} note{}", if n == 1 { "" } else { "s" })),
            }
        }
    }

    /// What was played on the keyboards, as it goes on the armed tracks with
    /// an instrument. Times are on the timeline.
    fn recorded_groups(
        &self,
        taken: &[ld_engine::RecordedMidi],
        from: f64,
        stopped_at: f64,
        looped: Option<(f64, f64)>,
    ) -> Vec<crate::recorded::RecordedGroup> {
        let laps = self.audio.controller.as_ref().map_or(0, |c| c.shared().capture_laps());
        let span = crate::recorded::Span { from, stopped_at, looped, laps };
        let name = |slot| self.audio.midi_input_in(slot).map(str::to_string);
        crate::recorded::recorded_groups(&self.session.project, taken, f64::from(self.audio.rate()), name, span)
    }

    /// The notes of the recording that is running, for the recovery copy.
    fn notes_being_recorded(&self) -> Option<autosave::RecordingNotes> {
        let from = self.recording_from?;
        if self.midi_taken.is_empty() {
            return None;
        }
        let rate = f64::from(self.audio.rate());
        let now = self.audio.controller.as_ref().map_or(from, |c| c.position());
        let latest = self.midi_taken.iter().map(|r| r.position as f64 / rate).fold(now, f64::max);
        let groups = self.recorded_groups(&self.midi_taken, from, latest, self.recording_loop);
        (!groups.is_empty()).then_some(autosave::RecordingNotes(groups))
    }

    /// Where the running recording belongs, as far as can be told so far.
    fn recording_start(&self) -> Option<f64> {
        let io = self.audio.io.as_ref().filter(|_| self.recording_audio)?;
        io.recording_start(record_offset(&self.settings, io))
    }

    // ---- plugins --------------------------------------------------------

    /// Reads the settings of every running plugin into the project. Needed
    /// before anything that saves, compares or discards them.
    fn capture_plugins(&mut self) {
        self.plugins.capture(&mut self.session.project);
        self.note_plugin_changes();
    }

    /// What the user changed in plugins belongs to the next undo step.
    fn note_plugin_changes(&mut self) {
        for change in self.plugins.take_user_changes() {
            self.session.plugin_settings_changed(change.slot, change.before);
        }
    }

    /// Gives running plugins the settings that undo or redo chose for them.
    fn restore_plugins(&mut self) {
        for id in self.session.take_restored_settings() {
            if let Err(e) = self.plugins.restore(&self.session.project, id) {
                self.report_error(e);
            }
        }
    }

    /// Deletes several tracks in one undo step.
    fn delete_tracks(&mut self, ids: &[TrackId]) {
        self.capture_plugins();
        self.session.delete_tracks(ids);
    }

    /// Says once why a plugin did not load, or that it stopped.
    fn report_plugin_failures(&mut self) {
        for (id, reason) in self.plugins.take_stopped() {
            let name = self.session.project.fx_slot(id).map(|s| s.name.clone().unwrap_or_else(|| s.kind.clone()));
            let name = name.unwrap_or_else(|| "A plugin".to_string());
            if self.plugin_restarts.allow(id, Instant::now()) {
                self.plugin_failures_told.remove(&id);
                self.plugins.restart(id);
                self.report_error(format!("{name}: {reason} Wren is starting it again."));
            } else {
                self.report_error(format!(
                    "{name}: {reason} It did so before, so its sound stays off. Press Restart in its effect window."
                ));
            }
        }
        // While scanning, a plugin may simply not have been found yet.
        if self.plugins.scan_progress().is_some() {
            return;
        }
        let failure = self.session.project.fx_slots().find_map(|slot| {
            if self.plugin_failures_told.contains(&slot.id) {
                return None;
            }
            match self.plugins.status(slot) {
                PluginStatus::Failed(reason) => {
                    let name = slot.name.as_deref().unwrap_or(&slot.kind);
                    Some((slot.id, format!("{name} could not be loaded. {reason}")))
                }
                PluginStatus::Running { warning: Some(warning), .. } => {
                    let name = slot.name.as_deref().unwrap_or(&slot.kind);
                    Some((slot.id, format!("{name}: {warning}")))
                }
                _ => None,
            }
        });
        if let Some((id, message)) = failure {
            self.plugin_failures_told.insert(id);
            self.report_error(message);
        }
    }

    /// Adds a plugin to a chain and asks for its window.
    fn add_plugin(&mut self, track: Option<TrackId>, kind: &str, name: &str) {
        // Loading a plugin can crash. The copy is taken before it is added, so
        // that restoring it cannot load the plugin that failed.
        self.autosave_now();
        self.fx_selected = self.session.add_plugin(track, kind, name);
        self.window_wanted = self.fx_selected;
    }

    /// Makes a plugin the track's instrument and opens its window.
    fn set_plugin_instrument(&mut self, tracks: &[TrackId], kind: &str, name: &str) {
        self.autosave_now();
        // So that undo brings back the instrument it replaces as it is now.
        self.capture_plugins();
        self.window_wanted = self.session.set_instruments(tracks, kind, Some(name.to_string())).first().copied();
    }

    fn insert_midi_item(&mut self) {
        if let Some(clip) = self.session.insert_midi_item() {
            piano::open(self, clip);
        }
    }

    /// Each part of each file becomes a track with the built-in synth and a
    /// MIDI item at `at`.
    fn import_midi_files(&mut self, paths: &[PathBuf], at: f64) {
        for path in paths {
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            match ld_media::read_midi_file(path) {
                Ok(file) if file.parts.is_empty() => self.report_error(format!("{} has no notes", path.display())),
                Ok(file) => {
                    let tracks = self.session.import_midi(&name, &file, at);
                    self.info(format!("Imported {name}: {tracks} track{}", if tracks == 1 { "" } else { "s" }));
                }
                Err(e) => self.report_error(format!("Could not read {}: {e}", path.display())),
            }
        }
    }

    /// Runs a kind of plugin inside Wren, or back in its own helper process.
    fn set_plugin_inside(&mut self, kind: &str, inside: bool) {
        if inside {
            self.settings.plugins_inside.insert(kind.to_string());
        } else {
            self.settings.plugins_inside.remove(kind);
        }
        let kinds = self.settings.plugins_inside.clone();
        self.plugins.set_inside(kinds, &mut self.session.project);
        self.note_plugin_changes();
        if cfg!(not(test)) {
            if let Err(e) = self.settings.save() {
                self.report_error(format!("Could not save settings: {e}"));
            }
        }
    }

    fn rescan_plugins(&mut self) {
        match std::env::current_exe() {
            Ok(program) => {
                // A plugin that failed may work now.
                self.plugin_failures_told.clear();
                self.plugins.scan_everything(program);
            }
            Err(e) => self.report_error(format!("Could not scan: {e}")),
        }
    }

    fn open_wanted_window(&mut self) {
        let Some(id) = self.window_wanted else { return };
        let Some(slot) = self.session.project.fx_slot(id) else {
            self.window_wanted = None;
            return;
        };
        match self.plugins.status(slot) {
            // Tried again next frame.
            PluginStatus::Waiting if self.audio.controller.is_some() => return,
            PluginStatus::Waiting => self.report_error("Plugins load when an audio device is open."),
            PluginStatus::Running { has_window: true, .. } => {
                self.autosave_now();
                if let Err(e) = self.plugins.open_window(id) {
                    self.report_error(format!("Could not open the plugin window: {e}"));
                }
            }
            // Failures are reported on their own.
            _ => {}
        }
        self.window_wanted = None;
    }

    /// Something the open device would not do.
    fn audio_note(&self) -> Option<String> {
        self.audio.io.as_ref().and_then(|io| io.note()).map(str::to_string)
    }

    /// A calibration belongs to the device it began on.
    fn close_calibration(&mut self) {
        if matches!(self.dialog, Some(dialogs::Dialog::Calibrate(_))) {
            self.dialog = None;
            // While the device is still there to finish a test on.
            self.tidy_calibration();
        }
    }

    /// Switches output device, reloading audio if the sample rate changes.
    fn reopen_audio(&mut self) {
        self.comeback.forget();
        self.stop();
        self.close_calibration();
        // New instances are made for the new device, from these settings. The
        // old ones are let go of, so that the new ones load in the background
        // and the window stays in use meanwhile.
        self.capture_plugins();
        self.plugins.forget_all();
        let old_rate = self.audio.rate();
        // The old streams must close before the device is opened again.
        self.audio.io = None;
        self.audio.controller = None;
        let mut fresh = Audio::open(self.settings.output_choice());
        if fresh.rate() == old_rate {
            std::mem::swap(&mut fresh.library, &mut self.audio.library);
        } else {
            self.loading.clear();
        }
        self.audio = fresh;
        self.practice.engine_replaced();
        match (self.audio.error.clone(), self.audio_note()) {
            (Some(error), _) => self.report_error(format!("No sound: {error}")),
            (None, Some(note)) => self.report_error(note),
            (None, None) => self.info("Audio device opened"),
        }
        if let Some(controller) = &mut self.audio.controller {
            controller.seek(self.session.cursor);
        }
    }

    /// Starts a driver again that has asked for it, as one does after its
    /// settings are changed in its control panel.
    fn restart_for_driver(&mut self) {
        self.reopen_audio();
        if self.audio.error.is_none() && self.audio_note().is_none() {
            self.info("The ASIO driver asked to be restarted. Audio is running again.");
        }
    }

    // ---- per-frame work -------------------------------------------------

    fn update_meters(&mut self, elapsed: f32) {
        let fall = ld_dsp::util::db_to_gain(-METER_FALL_DB_PER_SECOND * elapsed);
        let hold_fall = ld_dsp::util::db_to_gain(-PEAK_HOLD_FALL_DB_PER_SECOND * elapsed);
        let Some(controller) = &self.audio.controller else { return };
        let strips = self
            .session
            .project
            .tracks
            .iter()
            .map(|t| Some(t.id))
            .chain(std::iter::once(None));
        for strip in strips {
            let (left, right) = controller.take_peaks(strip);
            let level = self.levels.entry(strip).or_default();
            for (i, new) in [left, right].into_iter().enumerate() {
                let shown = &mut level.peak[i];
                *shown = new.max(*shown * fall);
                if *shown < 1.0e-4 {
                    *shown = 0.0;
                }
                let (hold, age) = (&mut level.hold[i], &mut level.hold_age[i]);
                if *shown >= *hold {
                    *hold = *shown;
                    *age = 0.0;
                } else {
                    *age += elapsed;
                    if *age > PEAK_HOLD_SECONDS {
                        *hold = (*hold * hold_fall).max(*shown);
                    }
                }
                if *hold < 1.0e-4 {
                    *hold = 0.0;
                }
            }
            level.clipped |= left > 1.0 || right > 1.0;
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let (files, pointer) = ctx.input(|i| {
            let paths: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect();
            (paths, i.pointer.latest_pos())
        });
        if files.is_empty() || self.dialog.is_some() {
            return;
        }
        let (projects, audio): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|p| has_extension(p, persist::PROJECT_EXTENSIONS) || has_extension(p, &[ld_core::pack::EXTENSION]));
        if let Some(project) = projects.into_iter().next() {
            self.ask_then(dialogs::Pending::Open(Some(project)), ctx);
            return;
        }
        // On the Practice screen, an audio file is the song to practise.
        if self.screen == practice::Screen::Practice {
            match audio.iter().find(|p| has_extension(p, ld_media::IMPORT_EXTENSIONS)) {
                Some(song) => self.replace_song(song.clone()),
                None => {
                    if let Some(path) = audio.first() {
                        self.report_error(format!("{} is not a supported audio file", path.display()));
                    }
                }
            }
            return;
        }
        let (midi, audio): (Vec<_>, Vec<_>) = audio.into_iter().partition(|p| has_extension(p, ld_media::MIDI_EXTENSIONS));
        if !midi.is_empty() {
            let at = pointer.and_then(|p| self.view.lane_at(p, &self.session.project)).map(|(_, t)| self.snapped(t, false));
            self.import_midi_files(&midi, at.unwrap_or(self.session.cursor));
        }
        let (supported, unsupported): (Vec<_>, Vec<_>) = audio
            .into_iter()
            .partition(|p| has_extension(p, ld_media::IMPORT_EXTENSIONS));
        if let Some(path) = unsupported.first() {
            self.report_error(format!("{} is not a supported audio file", path.display()));
        }
        // Dropping on a lane puts the files there; anywhere else uses the cursor.
        let target = pointer.and_then(|p| self.view.lane_at(p, &self.session.project));
        match target {
            Some((track, time)) => self.import_files(supported, track, self.snapped(time, false)),
            None => self.import_files(supported, None, self.session.cursor),
        }
    }

    fn snapped(&self, seconds: f64, bypass: bool) -> f64 {
        if self.snap && !bypass {
            self.session.project.snap(seconds, self.grid)
        } else {
            seconds.max(0.0)
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        // An open menu is what Escape closes, and nothing else.
        if egui::Popup::is_any_open(ctx) && ctx.input(|i| i.key_pressed(Key::Escape)) {
            return;
        }
        let practising = self.screen == practice::Screen::Practice;
        // Delete, copy and paste go to the piano roll after a click in it.
        let piano = !practising && piano::handle_keys(self, ctx);
        for action in self.keys.take_pressed(ctx, practising) {
            self.do_shortcut(action, ctx);
        }
        if practising || piano {
            return;
        }

        // The rest cannot be changed.
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            // A selection being drawn is called off first.
            if arrange::cancel_box(self) || tracks::cancel_sweep(self) {
                // Nothing else is cleared by the same press.
            } else if self.session.project.loop_region.is_some() {
                self.session.begin("Clear loop");
                self.session.project.loop_region = None;
                self.session.project.loop_enabled = false;
            } else {
                self.session.selection.clear();
            }
        }
        // The platform layer turns Ctrl+C, X and V into these events.
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            match event {
                egui::Event::Copy => self.copy(ctx),
                egui::Event::Cut => {
                    self.copy(ctx);
                    self.session.delete_selection();
                }
                egui::Event::Paste(_) => self.session.paste(self.settings.layout.crossfade),
                _ => {}
            }
        }
    }

    fn do_shortcut(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::NewProject => self.ask_then(dialogs::Pending::New, ctx),
            Action::Open => self.ask_then(dialogs::Pending::Open(None), ctx),
            Action::Save => {
                self.save();
            }
            Action::SaveAs => {
                self.save_as();
            }
            Action::Render => self.open_render_dialog(),
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::Record => self.toggle_record(),
            Action::RecordIdea => self.record_idea(),
            Action::NewTrack => {
                self.session.add_track();
            }
            Action::Duplicate => self.session.duplicate_selection(),
            Action::Mixer => self.show_mixer = !self.show_mixer,
            Action::Sidebar => inspector::toggle(self),
            Action::SwitchScreen => {
                let next = match self.screen {
                    practice::Screen::Arrange => practice::Screen::Practice,
                    practice::Screen::Practice => practice::Screen::Arrange,
                };
                self.screen = next;
            }
            Action::PlayStop => self.toggle_play(),
            Action::Pause => self.pause(),
            Action::Loop => self.toggle_loop(),
            Action::GoToStart => {
                self.seek(0.0);
                self.view.scroll = 0.0;
            }
            Action::GoToEnd => self.seek(self.session.project.content_end()),
            Action::Split => {
                if self.recording_from.is_none() {
                    self.split_at_cursor();
                }
            }
            Action::Delete => {
                if !automation::delete_chosen(self) {
                    self.session.delete_selection();
                }
            }
            Action::SelectAll => {
                self.auto_chosen = None;
                self.session.select_all();
            }
            Action::Marker => {
                let cursor = self.session.cursor;
                self.session.cursor = self.position();
                self.session.add_marker();
                self.session.cursor = cursor;
            }
            Action::Import => self.pick_and_import(),
            Action::Properties => inspector::open(self, inspector::Tab::Item),
            Action::ZoomIn => self.view.zoom_about_center(1.25),
            Action::ZoomOut => self.view.zoom_about_center(0.8),
            Action::Click | Action::TempoUp | Action::TempoDown | Action::Tap | Action::SongPlay | Action::SongRecord => {
                practice::shortcut(self, action, ctx);
            }
            Action::Metronome => self.metronome = !self.metronome,
            Action::CountIn => {
                // Back to as many bars as before, or to one.
                let before = self.count_in_before.max(1);
                self.set_count_in(if self.settings.count_in_bars > 0 { 0 } else { before });
            }
            Action::PunchIn => toolbar::toggle_punch(self),
            Action::WriteAutomation => {
                self.auto_write = !self.auto_write;
                self.info(if self.auto_write { "Automation is written while the song plays." } else { "Automation is no longer written." });
            }
            Action::Crossfade => {
                if self.recording_from.is_none() && !self.crossfade_overlaps() {
                    self.info("No items overlap without a crossfade.");
                }
            }
            Action::TurnIntoTakes => {
                if self.recording_from.is_none() && self.session.takes_track().is_some() {
                    take_lanes::turn_into_takes(self);
                } else if self.recording_from.is_none() {
                    self.info("Select audio items on one track to turn them into takes.");
                }
            }
            Action::StretchMarker => {
                let cursor = self.session.cursor;
                let project = &self.session.project;
                let inside = |id: &&ClipId| project.clip(**id).is_some_and(|c| !c.is_midi() && cursor > c.start && cursor < c.end());
                match self.session.selection.iter().find(inside).copied() {
                    Some(clip) => stretch_markers::add_at_cursor(self, clip),
                    None => self.info("Select an audio item and put the cursor inside it to add a stretch marker."),
                }
            }
            Action::EditNotes => {
                let project = &self.session.project;
                match self.session.selection.iter().find(|id| project.clip(**id).is_some_and(|c| c.is_midi())).copied() {
                    Some(clip) => piano::open(self, clip),
                    None => self.info("Select a MIDI item to edit its notes."),
                }
            }
            Action::DeleteTracks => {
                let chosen = self.chosen_tracks();
                if self.recording_from.is_none() && !chosen.is_empty() {
                    self.delete_tracks(&chosen);
                }
            }
            Action::Mute => self.switch_tracks(controls::Bit::Mute),
            Action::Solo => self.switch_tracks(controls::Bit::Solo),
            Action::Arm => self.switch_tracks(controls::Bit::Arm),
            Action::Effects => {
                // The same key closes it.
                if let Some(track) = self.track_or_say() {
                    self.fx_window = if self.fx_window == Some(Some(track)) { None } else { Some(Some(track)) };
                    self.fx_selected = None;
                }
            }
            Action::TrackSettings => inspector::open(self, inspector::Tab::Track),
            Action::SongSettings => inspector::open(self, inspector::Tab::Song),
            Action::Snap => {
                self.snap = !self.snap;
                self.info(if self.snap { "Snap to grid is on." } else { "Snap to grid is off." });
            }
            Action::TempoLane => self.show_tempo = !self.show_tempo,
            Action::TempoChange => tempo::add_at_cursor(self),
            Action::SignatureChange => {
                tempo::add_signature(self, self.session.cursor);
                inspector::open(self, inspector::Tab::Song);
            }
            Action::Follow => {
                self.follow = !self.follow;
                self.info(if self.follow { "The view follows the playhead." } else { "The view stays where it is." });
            }
            Action::Help => self.dialog = Some(dialogs::Dialog::Help),
        }
    }

    /// The selected tracks, in the order of the list.
    fn chosen_tracks(&self) -> Vec<TrackId> {
        let chosen = self.session.selected_tracks();
        self.session.project.tracks.iter().map(|t| t.id).filter(|t| chosen.contains(t)).collect()
    }

    fn track_or_say(&mut self) -> Option<TrackId> {
        let track = self.session.selected_track.filter(|&t| self.session.project.track(t).is_some());
        if track.is_none() {
            self.info("Select a track first.");
        }
        track
    }

    /// Switches mute, solo or arm of the selected tracks, as its button does.
    fn switch_tracks(&mut self, which: controls::Bit) {
        if which == controls::Bit::Arm && self.recording_from.is_some() {
            return;
        }
        if let Some(track) = self.track_or_say() {
            let on = tracks::bit_is_on(self, track, which);
            tracks::set_bit(self, track, which, !on);
        }
    }

    /// Crossfades the selected items that overlap, or every one if none is
    /// selected. Returns whether any did.
    fn crossfade_overlaps(&mut self) -> bool {
        let chosen = self.items_to_crossfade();
        let any = self.session.project.overlaps_without_crossfade(&chosen) > 0;
        if any {
            self.session.crossfade_existing(&chosen);
        }
        any
    }

    fn items_to_crossfade(&self) -> Vec<ClipId> {
        if self.session.selection.is_empty() {
            self.session.project.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id)).collect()
        } else {
            self.session.selection.iter().copied().collect()
        }
    }

    /// Splits at the cursor, or says why nothing could be split.
    fn split_at_cursor(&mut self) {
        if self.session.split_at_cursor() == 0 {
            self.info("Put the cursor inside an item on the selected track to split it.");
        }
    }

    fn copy(&mut self, ctx: &egui::Context) {
        if self.session.copy_selection() > 0 {
            // A paste event only arrives if the clipboard holds some text.
            ctx.copy_text("Wren clips".to_string());
        }
    }

    fn undo(&mut self) {
        auto_write::finish(self);
        self.auto_chosen = None;
        if self.recording_from.is_none() {
            self.capture_plugins();
            match self.session.undo() {
                Some(label) => self.info(format!("Undo: {label}")),
                None => self.info("Nothing to undo"),
            }
            self.restore_plugins();
        }
    }

    fn redo(&mut self) {
        auto_write::finish(self);
        self.auto_chosen = None;
        if self.recording_from.is_none() {
            self.capture_plugins();
            match self.session.redo() {
                Some(label) => self.info(format!("Redo: {label}")),
                None => self.info("Nothing to redo"),
            }
            self.restore_plugins();
        }
    }

    fn toggle_loop(&mut self) {
        self.session.begin("Toggle loop");
        let project = &mut self.session.project;
        project.loop_enabled = !project.loop_enabled;
        if project.loop_enabled && project.loop_region.is_none() {
            let end = project.content_end().max(project.bar_beat_to_seconds(5.0, 1.0));
            project.loop_region = Some(ld_core::Region::new(0.0, end));
        }
    }

    /// Sets the smallest window size again on a screen with another scale. The
    /// window library keeps it in pixels, so on a screen at 125% the window
    /// could be made too small for what is in it.
    fn keep_smallest_size(&mut self, ctx: &egui::Context) {
        let (scale, normal) = ctx.input(|i| {
            let window = i.viewport();
            let normal = window.maximized != Some(true) && window.minimized != Some(true);
            (window.native_pixels_per_point, normal)
        });
        // Setting it takes a maximized window out of that state, so it waits.
        if normal && scale.is_some() && scale != self.smallest_size_scale {
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(SMALLEST_WINDOW));
            self.smallest_size_scale = scale;
        }
    }

    fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        theme::sync(&ctx);
        ui.painter().rect_filled(ui.max_rect(), egui::CornerRadius::ZERO, theme::c().desk);
        let elapsed = ctx.input(|i| i.stable_dt).min(0.25);

        if let Some(failure) = self.audio.io.as_ref().and_then(|io| io.failure()) {
            let asked = self.audio.io.as_ref().is_some_and(|io| io.restart_requested());
            if asked && self.restarts.allow(Instant::now()) {
                self.restart_for_driver();
            } else {
                // Finish the take before giving up on the device.
                self.stop();
                self.close_calibration();
                self.capture_plugins();
                let now = Instant::now();
                let windows = self.audio.io.as_ref().is_some_and(|io| !io.is_asio());
                let wait = windows && self.stall_restarts.allow(now);
                if wait {
                    self.wait_for_audio(now);
                }
                self.audio.io = None;
                self.audio.controller = None;
                self.audio.error = Some(failure.clone());
                let next = if wait {
                    "Wren opens it again when it is back."
                } else {
                    "To restart it, press Apply in Audio settings."
                };
                self.report_error(format!("The audio device stopped: {failure}. {next}"));
            }
        }

        self.on_disk.follow(self.session.path.as_deref());
        self.watch_audio();
        self.follow_driver(Instant::now());
        self.serve_assistants(&ctx);
        self.receive_loaded();
        self.load_missing_media();
        self.stretch_clips();
        // A plugin's window in its own process goes back over Wren's.
        if brought_forward(&ctx) {
            self.plugins.raise_windows();
        }
        self.handle_dropped_files(&ctx);
        self.handle_close_request(&ctx);
        self.handle_shortcuts(&ctx);
        self.update_meters(elapsed);

        self.sync_practice();
        self.session.settle_track_group();
        // A fader or knob held for several tracks is let go of.
        if !ctx.input(|i| i.pointer.any_down()) {
            self.volume_hold = None;
            self.pan_hold = None;
        }
        inspector::follow(self, &ctx);
        toolbar::menu_bar(self, ui);
        // The screens lie side by side, as their names do in the top bar.
        let (screen, area) = (self.screen, ui.available_rect_before_wrap());
        let mut screens = std::mem::take(&mut self.screens);
        screens.show(ui, screen as usize, area, |ui| match screen {
            practice::Screen::Arrange => {
                // The sidebar has the whole height.
                inspector::show(self, ui);
                mixer::show(self, ui);
                toolbar::transport_bar(self, ui);
                arrange::show(self, ui);
            }
            practice::Screen::Practice => practice::show(self, ui),
        });
        self.screens = screens;
        self.receive_update_answer();
        self.report_missing_files();
        self.ask_about_channels();
        self.show_whats_new_when_free();
        fx::show(self, &ctx);
        piano::show(self, &ctx);
        dialogs::show(self, &ctx);
        self.tidy_calibration();

        // Destroys finished instances, looks after plugin windows and stores
        // settings changed in them.
        let plugins = self.plugins.poll(&mut self.session.project);
        self.note_plugin_changes();
        plugin_lanes::refresh(self);
        plugin_lanes::write_moved(self);

        auto_write::after_frame(self, ctx.input(|i| i.pointer.any_down()));
        // A gesture ends when the pointer is up and no text is being typed.
        let busy = ctx.input(|i| i.pointer.any_down()) || ctx.egui_wants_keyboard_input();
        if !busy {
            self.session.checkpoint();
            self.autosave_if_due();
            // Practice settings are written once a change is finished. Tests
            // leave the real settings file alone.
            if self.practice.unsaved() && cfg!(not(test)) {
                if let Err(e) = self.settings.save() {
                    self.report_error(format!("Could not save settings: {e}"));
                }
            }
        }

        if !self.calibrating {
            let listening = matches!(self.dialog, Some(dialogs::Dialog::Levels(_)));
            if let Some(error) = self
                .audio
                .sync_input(&self.session.project, self.settings.input_device.as_deref(), listening)
            {
                self.report_error(error);
            }
        }
        if let Some(error) = self.audio.sync_midi(&self.settings.midi_inputs()) {
            self.report_error(error);
        }
        if self.recording_from.is_some() {
            self.audio.take_recorded_midi(&mut self.midi_taken);
        }
        self.follow_punch();
        self.tick_song_trainer();
        self.follow_live_takes();
        self.sync_engine();
        self.keep_twins_in_step();
        self.restart_plugins_that_ask();
        // So that long files are ready where playing would start.
        if let (false, Some(controller)) = (self.playing, &mut self.audio.controller) {
            controller.set_cursor(self.session.cursor);
        }
        self.report_plugin_failures();
        self.open_wanted_window();

        let title = self.session.title();
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        self.keep_smallest_size(&ctx);
        if self.status.as_ref().is_some_and(|s| s.1.elapsed() > Duration::from_secs(status_seconds(s.2))) {
            self.status = None;
        }
        // This one stays for as long as it is true.
        if self.status.is_none() && self.audio.stalled() {
            self.report_error(STALLED);
        }

        let meters_moving = self.levels.values().any(|l| l.peak != [0.0; 2] || l.hold != [0.0; 2]);
        let monitoring = self.session.project.tracks.iter().any(|t| t.armed);
        let working = matches!(
            self.dialog,
            Some(dialogs::Dialog::Rendering(_) | dialogs::Dialog::Collecting(_) | dialogs::Dialog::Calibrate(_))
        );
        if self.playing || meters_moving || monitoring || working {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if plugins.window_open || self.window_wanted.is_some() {
            ctx.request_repaint_after(Duration::from_millis(30));
        } else if plugins.busy {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else {
            // Still often enough to notice a lost device.
            ctx.request_repaint_after(Duration::from_millis(500));
        }

        #[cfg(feature = "ui-test")]
        self.drive_screenshot(&ctx);
        self.keep_layout(&ctx);
    }
}

/// How far recordings are moved on top of what the driver reports, in seconds.
fn record_offset(settings: &Settings, io: &ld_engine::device::AudioIo) -> f64 {
    let offset_ms = match io.input_info() {
        Some(_) => settings.record_offset(&io.setup_name("")),
        None => settings.record_offset_ms,
    };
    f64::from(offset_ms) / 1000.0
}

/// Whether the user has just come to Wren's window, or clicked in it.
fn brought_forward(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        let came = i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)));
        came || (i.focused && i.pointer.any_pressed())
    })
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    #[cfg(feature = "ui-test")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        if let Some(shot) = &self.screenshot {
            shot.click(input);
        }
        if let Some(script) = &mut self.script {
            script.feed(input);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Finishes any recording so its file is complete.
        self.stop();
        self.write_layout();
        // A window that closed without asking about unsaved work leaves the
        // recovery copy behind.
        if self.allow_close || (!self.session.is_dirty() && self.loading_takes.is_empty()) {
            if let Some(autosave) = &mut self.autosave {
                autosave.discard();
            }
        } else {
            self.autosave_now();
        }
        // The engine lets go of the plugins first, so that they are destroyed
        // here on the main thread and their libraries closed down properly.
        self.audio.io = None;
        self.audio.controller = None;
        self.plugins.shutdown();
    }
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| extensions.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// A path in `folder` for a WAV file called `name`, with a number after it if
/// that name is taken.
fn free_file(folder: &Path, name: &str) -> PathBuf {
    let mut path = folder.join(format!("{name}.wav"));
    let mut number = 2;
    while path.exists() {
        path = folder.join(format!("{name} ({number}).wav"));
        number += 1;
    }
    path
}

fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(40)
        .collect();
    if cleaned.chars().all(|c| c == '_') {
        "take".to_string()
    } else {
        cleaned
    }
}

/// The window's size and whether it is maximized, to be kept. A maximized or
/// minimized window leaves the size it had before as it was.
fn window_to_keep(window: &egui::ViewportInfo, kept: &Layout) -> (Option<[f32; 2]>, bool) {
    let maximized = window.maximized.unwrap_or(kept.maximized);
    let shrunk = window.minimized == Some(true);
    let size = match window.inner_rect {
        Some(rect) if !maximized && !shrunk => Some([rect.width().round(), rect.height().round()]),
        _ => kept.window,
    };
    (size, if shrunk { kept.maximized } else { maximized })
}

/// The smallest size at which everything in the window still has its place.
const SMALLEST_WINDOW: egui::Vec2 = egui::Vec2::new(900.0, 560.0);

/// Opens the editor window, optionally with a project.
pub fn run(open: Option<PathBuf>) -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Wren")
        .with_inner_size([1360.0, 820.0])
        .with_min_inner_size(SMALLEST_WINDOW)
        .with_drag_and_drop(true);
    // As large as it was left; a picture for the tests has its own size.
    #[cfg_attr(not(feature = "ui-test"), allow(unused_mut))]
    let mut layout = Settings::load().layout;
    #[cfg(feature = "ui-test")]
    if let Some(place) = screenshot::place() {
        viewport = viewport.with_position(place).with_active(false);
        layout = Default::default();
    }
    if let Some([width, height]) = layout.window {
        viewport = viewport.with_inner_size(egui::vec2(width, height).max(SMALLEST_WINDOW));
    }
    if layout.maximized {
        viewport = viewport.with_maximized(true);
    }
    // The small cut of the logo, made for title bars and the taskbar.
    match eframe::icon_data::from_png_bytes(include_bytes!("../../assets/wren-window-icon.png")) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(e) => eprintln!("window icon: {e}"),
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let result = eframe::run_native("Wren", options, Box::new(move |cc| Ok(Box::new(App::new(cc, open)))));
    // The window is gone and the plugins are closed, so a downloaded version
    // can take this one's place.
    install::start_waiting();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_size_is_kept_as_it_is_when_neither_maximized_nor_minimized() {
        let layout = Layout { window: Some([1000.0, 700.0]), ..Layout::default() };
        let info = |size: [f32; 2], maximized, minimized| egui::ViewportInfo {
            inner_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
            maximized: Some(maximized),
            minimized: Some(minimized),
            ..Default::default()
        };
        assert_eq!(window_to_keep(&info([1200.0, 800.0], false, false), &layout), (Some([1200.0, 800.0]), false));
        assert_eq!(window_to_keep(&info([1920.0, 1040.0], true, false), &layout), (Some([1000.0, 700.0]), true));
        assert_eq!(window_to_keep(&info([160.0, 28.0], false, true), &layout), (Some([1000.0, 700.0]), false));
        assert_eq!(window_to_keep(&egui::ViewportInfo::default(), &layout), (Some([1000.0, 700.0]), false));
    }

    #[test]
    fn track_names_become_safe_file_names() {
        assert_eq!(safe_file_name("Lead Vox"), "Lead_Vox");
        assert_eq!(safe_file_name("..\\..\\evil:name?"), "______evil_name_");
        assert_eq!(safe_file_name("///"), "take");
        assert_eq!(safe_file_name(&"x".repeat(200)).len(), 40);
    }

    #[test]
    fn extensions_match_regardless_of_case() {
        assert!(has_extension(Path::new("a.WAV"), ld_media::IMPORT_EXTENSIONS));
        assert!(!has_extension(Path::new("a.exe"), ld_media::IMPORT_EXTENSIONS));
        assert!(!has_extension(Path::new("wav"), ld_media::IMPORT_EXTENSIONS));
    }

    #[test]
    fn projects_open_with_the_new_and_the_old_extension() {
        assert!(has_extension(Path::new("song.wren"), persist::PROJECT_EXTENSIONS));
        assert!(has_extension(Path::new("old song.LDAW"), persist::PROJECT_EXTENSIONS));
        assert!(!has_extension(Path::new("song.wav"), persist::PROJECT_EXTENSIONS));
    }
}
