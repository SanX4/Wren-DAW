//! The editor window.

mod arrange;
mod audio;
mod autosave;
mod dialogs;
mod fx;
#[cfg(test)]
mod gesture_tests;
mod mixer;
mod goal;
mod metronome;
mod practice;
#[cfg(feature = "ui-test")]
mod screenshot;
mod shortcuts;
pub mod theme;
mod toolbar;
mod tracks;

use crate::loader::{Loader, Purpose, Request};
use crate::session::Session;
use crate::settings::{Settings, documents_dir, portable_root, recovery_dir};
use audio::{Audio, Pulse, Restarts};
use shortcuts::{Action, Keymap};
use eframe::egui::{self, Key, Modifiers};
use ld_core::time::Grid;
use ld_core::{ClipId, FxId, TrackId, persist};
use ld_engine::LiveOptions;
use ld_engine::record::TakeRequest;
use ld_vst::{PluginHost, PluginStatus};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Displayed meters fall at this rate.
const METER_FALL_DB_PER_SECOND: f32 = 30.0;
const STATUS_SECONDS: u64 = 8;
const STALLED: &str =
    "The audio driver stopped asking for audio, so nothing can play. To restart it, press Apply in Audio settings.";

/// The peak-hold tick stays this long before it drifts down.
const PEAK_HOLD_SECONDS: f32 = 1.2;
const PEAK_HOLD_FALL_DB_PER_SECOND: f32 = 14.0;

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
    audio: Audio,
    /// Restarts an ASIO driver has asked for lately.
    restarts: Restarts,
    plugins: PluginHost,
    /// A plugin whose window should open once the engine has loaded it.
    window_wanted: Option<FxId>,
    /// Plugins already reported as failing to load.
    plugin_failures_told: HashSet<FxId>,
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

    view: arrange::View,
    drag: Option<arrange::Drag>,
    menu_clip: Option<ClipId>,
    snap: bool,
    grid: Grid,
    follow: bool,
    metronome: bool,
    show_mixer: bool,
    readout: toolbar::Readout,
    screen: practice::Screen,
    practice: practice::Practice,
    /// The open effect window: a track, or `None` for the master bus.
    fx_window: Option<Option<TrackId>>,
    fx_selected: Option<ld_core::FxId>,
    properties: Option<ClipId>,
    renaming: Option<(TrackId, String)>,
    dialog: Option<dialogs::Dialog>,

    /// The user's intent; the engine only stops when told to.
    playing: bool,
    /// Timeline position where the current recording began.
    recording_from: Option<f64>,
    levels: HashMap<Option<TrackId>, Level>,
    status: Option<(String, Instant, bool)>,
    /// `None` in tests that do not ask for it.
    autosave: Option<autosave::Autosave>,
    allow_close: bool,
    window_title: String,
    #[cfg(feature = "ui-test")]
    screenshot: Option<screenshot::Shot>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>) -> Self {
        let settings = Settings::load();
        let audio = Audio::open(settings.output_choice());
        let mut app = App::with_audio(&cc.egui_ctx, settings, audio);
        app.plugins = PluginHost::with_cache(Settings::plugin_cache());
        // Only new and changed plugin files are loaded, in other processes.
        if let Ok(program) = std::env::current_exe() {
            app.plugins.scan_if_changed(program);
        }
        #[cfg(feature = "ui-test")]
        {
            app.screenshot = screenshot::Shot::from_args();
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
        if self.session.path.is_none() || self.settings.last_project == self.session.path {
            return;
        }
        self.settings.last_project = self.session.path.clone();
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
        theme::apply(ctx);
        let context = ctx.clone();
        let keys = Keymap::new(&settings.shortcuts);
        App {
            session: Session::new(),
            audio,
            restarts: Restarts::default(),
            plugins: PluginHost::new(Default::default()),
            window_wanted: None,
            plugin_failures_told: HashSet::new(),
            settings,
            keys,
            loader: Loader::new(move || context.request_repaint()),
            generation: 0,
            next_batch: 0,
            batch_ends: HashMap::new(),
            loading: HashSet::new(),
            many_channels: Vec::new(),
            failed: HashMap::new(),
            view: arrange::View::default(),
            drag: None,
            menu_clip: None,
            snap: true,
            grid: Grid::Beat,
            follow: true,
            metronome: false,
            show_mixer: true,
            readout: toolbar::Readout::default(),
            screen: practice::Screen::Arrange,
            practice: practice::Practice::default(),
            fx_window: None,
            fx_selected: None,
            properties: None,
            renaming: None,
            dialog: None,
            playing: false,
            recording_from: None,
            levels: HashMap::new(),
            status: None,
            autosave: None,
            allow_close: false,
            window_title: String::new(),
            #[cfg(feature = "ui-test")]
            screenshot: None,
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
        // The outgoing project is saved, or the user chose to drop its changes.
        if let Some(autosave) = &mut self.autosave {
            autosave.discard();
        }
        // The new project numbers its effects from the start again.
        self.plugins.forget_all();
        self.window_wanted = None;
        self.plugin_failures_told.clear();
        self.session = session;
        self.audio.forget_others(&self.session.project);
        self.generation += 1;
        self.loading.clear();
        self.failed.clear();
        self.many_channels.clear();
        self.batch_ends.clear();
        self.levels.clear();
        self.fx_window = None;
        self.properties = None;
        self.renaming = None;
        self.drag = None;
        self.view = arrange::View::default();
        if let Some(controller) = &mut self.audio.controller {
            controller.seek(0.0);
        }
    }

    fn load_project(&mut self, path: &Path) {
        match persist::load(path) {
            Ok(project) => {
                // Recordings are placed next to the project, so keep it absolute.
                let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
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
            });
        }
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
            });
        }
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
                    self.report_error(format!("{}: {e}", request.path.display()));
                    self.failed.insert(request.path, e);
                    continue;
                }
            };
            if request.sample_rate != self.audio.rate() {
                // The device changed while loading.
                self.loader.request(Request { sample_rate: self.audio.rate(), ..request });
                continue;
            }
            let (duration, channels, source_rate) = (media.source_duration, media.source_channels, media.source_rate);
            let path = request.path;
            let file_channels = media.file_channels;
            self.audio.insert(path.clone(), media);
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
                Purpose::Take { track, start } => {
                    self.session.place_take(path, duration, channels, source_rate, track, start);
                }
            }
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
                self.report_error(STALLED);
            }
            Some(Pulse::Resumed) => self.info("The audio device is running again."),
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
        self.playing = controller.play();
        self.view.resume_following();
    }

    fn stop(&mut self) {
        if self.recording_from.is_some() {
            self.stop_recording();
        } else if let Some(controller) = &mut self.audio.controller {
            controller.stop();
        }
        self.playing = false;
    }

    fn toggle_play(&mut self) {
        if self.playing { self.stop() } else { self.play() }
    }

    /// Stops and leaves the cursor where playback was.
    fn pause(&mut self) {
        if self.playing {
            let position = self.position();
            self.stop();
            self.session.cursor = position;
        } else {
            self.play();
        }
    }

    /// Moves the edit cursor, and the playhead with it while playing.
    fn seek(&mut self, seconds: f64) {
        self.session.cursor = seconds.max(0.0);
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
        match self.session.path.as_deref().and_then(Path::parent) {
            Some(folder) => folder.join("audio"),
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
        if self.refuse_while_stalled() {
            return;
        }
        let armed: Vec<_> = self
            .session
            .project
            .tracks
            .iter()
            .filter(|t| t.armed)
            .map(|t| (t.id, t.name.clone(), t.input))
            .collect();
        if armed.is_empty() {
            self.report_error("Arm a track (its R button) before recording.");
            return;
        }
        if let Some(error) = self.audio.sync_input(&self.session.project, self.settings.input_device.as_deref()) {
            self.report_error(error);
            return;
        }
        let folder = self.recordings_dir();
        if let Err(e) = std::fs::create_dir_all(&folder) {
            self.report_error(format!("Could not create {}: {e}", folder.display()));
            return;
        }
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let takes = armed
            .into_iter()
            .map(|(track, name, routing)| TakeRequest {
                track,
                routing,
                path: folder.join(format!("{}-{}-{stamp}.wav", safe_file_name(&name), track.0)),
            })
            .collect();
        let was_playing = self.playing;
        let cursor = self.session.cursor;
        let (Some(io), Some(controller)) = (&mut self.audio.io, &mut self.audio.controller) else {
            self.report_error("No audio device to record from.");
            return;
        };
        if !was_playing {
            controller.seek(cursor);
        }
        let from = controller.position();
        match io.start_recording(controller, takes) {
            Ok(()) => {
                self.playing = true;
                self.recording_from = Some(from);
                self.view.resume_following();
                self.info(format!("Recording to {}", folder.display()));
            }
            Err(e) => self.report_error(e.to_string()),
        }
    }

    fn stop_recording(&mut self) {
        self.recording_from = None;
        self.playing = false;
        let offset = f64::from(self.settings.record_offset_ms) / 1000.0;
        let (Some(io), Some(controller)) = (&mut self.audio.io, &mut self.audio.controller) else { return };
        match io.stop_recording(controller, offset) {
            Ok(result) => {
                for take in &result.takes {
                    self.loader.request(Request {
                        path: take.path.clone(),
                        sample_rate: self.audio.rate(),
                        mix_down: false,
                        generation: self.generation,
                        purpose: Purpose::Take { track: take.track, start: result.start },
                    });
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

    fn delete_track(&mut self, id: TrackId) {
        self.capture_plugins();
        self.session.delete_track(id);
    }

    /// Says once why a plugin did not load.
    fn report_plugin_failures(&mut self) {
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

    /// Switches output device, reloading audio if the sample rate changes.
    fn reopen_audio(&mut self) {
        self.stop();
        // New instances are made for the new device, from these settings.
        self.capture_plugins();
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
            .partition(|p| has_extension(p, persist::PROJECT_EXTENSIONS));
        if let Some(project) = projects.into_iter().next() {
            self.ask_then(dialogs::Pending::Open(Some(project)), ctx);
            return;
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
        let practising = self.screen == practice::Screen::Practice;
        for action in self.keys.take_pressed(ctx, practising) {
            self.do_shortcut(action, ctx);
        }
        if self.screen == practice::Screen::Practice {
            return;
        }

        // The rest cannot be changed.
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.session.project.loop_region.is_some() {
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
                egui::Event::Paste(_) => self.session.paste(),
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
            Action::NewTrack => {
                self.session.add_track();
            }
            Action::Duplicate => self.session.duplicate_selection(),
            Action::Mixer => self.show_mixer = !self.show_mixer,
            Action::SwitchScreen => {
                let next = match self.screen {
                    practice::Screen::Arrange => practice::Screen::Practice,
                    practice::Screen::Practice => practice::Screen::Arrange,
                };
                self.switch_screen(next, ctx, false);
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
                if self.recording_from.is_none() && self.session.split_at_cursor() == 0 {
                    self.info("Put the cursor inside a clip on the selected track to split it.");
                }
            }
            Action::Delete => self.session.delete_selection(),
            Action::SelectAll => self.session.select_all(),
            Action::Marker => {
                let cursor = self.session.cursor;
                self.session.cursor = self.position();
                self.session.add_marker();
                self.session.cursor = cursor;
            }
            Action::Import => self.pick_and_import(),
            Action::Properties => self.properties = self.session.selection.iter().next().copied(),
            Action::ZoomIn => self.view.zoom_about_center(1.25),
            Action::ZoomOut => self.view.zoom_about_center(0.8),
            Action::Click | Action::TempoUp | Action::TempoDown | Action::Tap => {
                practice::shortcut(self, action, ctx);
            }
        }
    }

    fn copy(&mut self, ctx: &egui::Context) {
        if self.session.copy_selection() > 0 {
            // A paste event only arrives if the clipboard holds some text.
            ctx.copy_text("Wren clips".to_string());
        }
    }

    fn undo(&mut self) {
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
            let end = project.content_end().max(project.bar_seconds() * 4.0);
            project.loop_region = Some(ld_core::Region::new(0.0, end));
        }
    }

    fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let elapsed = ctx.input(|i| i.stable_dt).min(0.25);

        if let Some(failure) = self.audio.io.as_ref().and_then(|io| io.failure()) {
            let asked = self.audio.io.as_ref().is_some_and(|io| io.restart_requested());
            if asked && self.restarts.allow(Instant::now()) {
                self.restart_for_driver();
            } else {
                // Finish the take before giving up on the device.
                self.stop();
                self.capture_plugins();
                self.audio.io = None;
                self.audio.controller = None;
                self.audio.error = Some(failure.clone());
                self.report_error(format!(
                    "The audio device stopped: {failure}. To restart it, press Apply in Audio settings."
                ));
            }
        }

        self.watch_audio();
        self.receive_loaded();
        self.load_missing_media();
        self.handle_dropped_files(&ctx);
        self.handle_close_request(&ctx);
        self.handle_shortcuts(&ctx);
        self.update_meters(elapsed);

        self.sync_practice();
        toolbar::menu_bar(self, ui);
        match self.screen {
            practice::Screen::Arrange => {
                // Fades in after coming back from Practice.
                let arrive = practice::arrival(self, &ctx);
                ui.scope(|ui| {
                    ui.set_opacity(arrive);
                    mixer::show(self, ui);
                    toolbar::transport_bar(self, ui);
                    arrange::show(self, ui);
                });
            }
            practice::Screen::Practice => practice::show(self, ui),
        }
        self.ask_about_channels();
        fx::show(self, &ctx);
        dialogs::properties(self, &ctx);
        dialogs::show(self, &ctx);

        // Destroys finished instances, looks after plugin windows and stores
        // settings changed in them.
        let plugins = self.plugins.poll(&mut self.session.project);
        self.note_plugin_changes();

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

        if let Some(error) = self
            .audio
            .sync_input(&self.session.project, self.settings.input_device.as_deref())
        {
            self.report_error(error);
        }
        self.audio.sync(&self.session.project, LiveOptions { metronome: self.metronome }, &mut self.plugins);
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
        if self.status.as_ref().is_some_and(|s| s.1.elapsed() > Duration::from_secs(STATUS_SECONDS)) {
            self.status = None;
        }
        // This one stays for as long as it is true.
        if self.status.is_none() && self.audio.stalled() {
            self.report_error(STALLED);
        }

        let meters_moving = self.levels.values().any(|l| l.peak != [0.0; 2] || l.hold != [0.0; 2]);
        let monitoring = self.session.project.tracks.iter().any(|t| t.armed);
        if self.playing || meters_moving || monitoring || matches!(self.dialog, Some(dialogs::Dialog::Rendering(_))) {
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
    }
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
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Finishes any recording so its file is complete.
        self.stop();
        // A window that closed without asking about unsaved work leaves the
        // recovery copy behind.
        if self.allow_close || !self.session.is_dirty() {
            if let Some(autosave) = &mut self.autosave {
                autosave.discard();
            }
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

/// A track name made safe to use in a file name.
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

/// Opens the editor window, optionally with a project.
pub fn run(open: Option<PathBuf>) -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Wren")
        .with_inner_size([1360.0, 820.0])
        .with_min_inner_size([900.0, 560.0])
        .with_drag_and_drop(true);
    // The small cut of the logo, made for title bars and the taskbar.
    match eframe::icon_data::from_png_bytes(include_bytes!("../../assets/wren-window-icon.png")) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(e) => eprintln!("window icon: {e}"),
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native("Wren", options, Box::new(move |cc| Ok(Box::new(App::new(cc, open)))))
}

#[cfg(test)]
mod tests {
    use super::*;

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
