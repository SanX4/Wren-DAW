//! Plugin instances: creating them for the engine, keeping their settings in
//! the project and showing their windows.

use crate::effect::{Change, Graveyard, PluginEffect};
use crate::scan::{self, Catalog};
use ld_core::{Blob, FxId, FxSlot, Project};
use ld_engine::{EffectProvider, MAX_BLOCK, Supplied};
use soundcraft_dsp::{ParamInfo, Plugin, PluginEditor, PluginInfo, PluginStateReader};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

/// Settings are read from a plugin this long after its last change, not on every
/// step of a turning knob.
const SETTLE: Duration = Duration::from_millis(500);
/// Changes that can wait for the audio thread: far more than pile up while it
/// runs.
const CHANGE_QUEUE: usize = 4096;
/// How many times a plugin that asks to be restarted is made again, in all,
/// before it is left as it is: one that asks every time it is made again would
/// otherwise never be done.
const MOST_RESTARTS_ASKED: u32 = 5;

/// Whether a mouse button that can turn a knob is down, anywhere. The plugin's
/// window gets the mouse itself, so the editor cannot be asked.
#[cfg(windows)]
pub(crate) fn mouse_held() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
    }
    // The left and right buttons: either may be the main one.
    // SAFETY: takes any number and only reads the state of the mouse.
    [1, 2].into_iter().any(|key| unsafe { GetAsyncKeyState(key) } < 0)
}

#[cfg(not(windows))]
pub(crate) fn mouse_held() -> bool {
    false
}

#[cfg(windows)]
use crate::remote::Watch;

/// Plugins only run in helper processes on Windows.
#[cfg(not(windows))]
#[derive(Clone)]
struct Watch;

#[cfg(not(windows))]
impl Watch {
    fn stopped(&self) -> Option<&'static str> {
        None
    }
    fn end(&self) {}
    fn process_id(&self) -> u32 {
        0
    }
    fn take_snapshot(&self) -> Option<Vec<u8>> {
        None
    }
}

/// A plugin made by [`PluginHost::load`].
struct Loaded {
    plugin: Box<dyn Plugin>,
    warning: Option<&'static str>,
    sidechain_input: bool,
    /// Set when it runs in a helper process.
    watch: Option<Watch>,
}

const NOT_RESTORED: &str = "Its saved settings could not be restored, so it started with its defaults.";

/// Loads a plugin from its file in this process and prepares it for stereo
/// blocks. Gives it and whether it has a sidechain input. The helper process
/// loads its plugin with this too.
pub(crate) fn instantiate(
    file: &Path,
    kind: &str,
    sample_rate: u32,
    offline: bool,
    keyed: bool,
) -> Result<(Box<dyn Plugin>, bool), String> {
    let not_stereo = || "It does not work with stereo audio at this sample rate.".to_string();
    if crate::is_clap(kind) {
        // Loads this one file and scans nothing else.
        let mut plugin = soundcraft_clap_host::instantiate_plugin_from(file, kind).map_err(|e| e.to_string())?;
        plugin.set_offline(offline);
        plugin.prepare(sample_rate as f32, MAX_BLOCK, 2);
        if !plugin.is_active() {
            return Err(not_stereo());
        }
        let sidechain_input = plugin.has_sidechain_input();
        Ok((Box::new(plugin), sidechain_input))
    } else {
        // Loads this one file. Left to itself, the host library would load
        // every installed plugin in this process while looking for it.
        if soundcraft_vst3_host::add_search_dir(file) == 0 {
            return Err(format!("{} could not be loaded.", file.display()));
        }
        let mut plugin = soundcraft_vst3_host::instantiate_plugin(kind).map_err(|e| e.to_string())?;
        // The host library has prepared it; this sets it up the engine's way.
        plugin.set_offline(offline);
        plugin.use_sidechain(keyed);
        plugin.prepare(sample_rate as f32, MAX_BLOCK, 2);
        if !plugin.is_active() {
            return Err(not_stereo());
        }
        let sidechain_input = plugin.has_sidechain_input();
        Ok((Box::new(plugin), sidechain_input))
    }
}

/// What a running plugin has been given that the project does not have yet, so
/// that one made again after a crash can be given it too.
#[derive(Default)]
struct Unsaved {
    /// Settings its helper read soon after a change that did not say what had
    /// changed, such as a preset.
    state: Option<Blob>,
    /// Settings changed since, by their place in the plugin's list: the last
    /// value of each, and which change of all it was.
    edits: Vec<(u32, f32, u64)>,
}

impl Unsaved {
    fn is_empty(&self) -> bool {
        self.state.is_none() && self.edits.is_empty()
    }
}

/// What the host keeps of an instance whose sound is processed by the engine.
struct Live {
    instance: u64,
    kind: String,
    editor: Option<Box<dyn PluginEditor>>,
    reader: Option<Box<dyn PluginStateReader>>,
    info: &'static PluginInfo,
    /// Takes the window's changes to the instance in the engine.
    changes: rtrb::Producer<Change>,
    latency: Arc<AtomicUsize>,
    /// The latency the engine was last told.
    reported: usize,
    /// The settings as the plugin last gave them. The project is only changed
    /// when they differ from this, so that merely loading a plugin does not
    /// count as an edit, and settings that could not be restored are not
    /// overwritten.
    seen: Option<Blob>,
    edited_at: Option<Instant>,
    /// Whether the user has changed something since the settings were last
    /// read, going by what the plugin has announced. A difference it does not
    /// announce, such as which of its pages is showing, is not one to undo.
    by_user: bool,
    /// Set while a plugin settles after being given settings, when loaded or
    /// by undo. Some finish taking them in only a moment later.
    settling: Option<Instant>,
    window_open: bool,
    warning: Option<&'static str>,
    /// Whether its sidechain input was activated, which for VST3 can only be
    /// decided when an instance is made.
    keyed: bool,
    /// Whether it has a sidechain input at all.
    sidechain_input: bool,
    /// Set when it runs in a helper process.
    watch: Option<Watch>,
    /// Whether its stopping has been reported.
    told: bool,
    unsaved: Unsaved,
    /// Settings changes handed to it so far.
    edits_made: u64,
    /// How many had been made when it last announced a change without saying
    /// what: those before are part of the settings its helper then reads.
    announced: u64,
    /// Times its settings have been changed, by the user or by undo.
    times_changed: u64,
    /// Set until what it was given back after a crash is in the project.
    recovering: bool,
    /// Set by the engine's half once the plugin has asked to be restarted.
    restart: Arc<AtomicBool>,
    /// Whether its sidechain can be switched in this instance.
    switchable: bool,
    /// Whether lanes change its settings, which then move without the user.
    automated: bool,
    /// Settings moved in its window since they were last taken, for writing
    /// automation: each one's id and value.
    moved: Vec<(&'static str, f32)>,
}

impl Live {
    /// Why it stopped, if it ran in a helper that crashed or froze.
    fn stopped(&self) -> Option<&'static str> {
        self.watch.as_ref().and_then(Watch::stopped)
    }

    /// Passes a changed setting on to the half of the plugin that makes the
    /// sound. `false` if the plugin has no such setting or no room for more.
    fn forward(&mut self, setting: &str, value: f32) -> bool {
        let Some(index) = self.info.params.iter().position(|p| p.id == setting) else { return false };
        let index = index as u32;
        self.edited_at = Some(Instant::now());
        self.by_user = true;
        self.settling = None;
        self.edits_made += 1;
        match self.unsaved.edits.iter_mut().find(|e| e.0 == index) {
            Some(edit) => (edit.1, edit.2) = (value, self.edits_made),
            None => self.unsaved.edits.push((index, value, self.edits_made)),
        }
        self.changes.push(Change::Setting { index, value }).is_ok()
    }

    /// Takes in the settings its helper has read after an announced change.
    fn take_snapshot(&mut self) {
        if let Some(state) = self.watch.as_ref().and_then(Watch::take_snapshot) {
            self.unsaved.state = Some(Blob::new(state));
            self.unsaved.edits.retain(|e| e.2 > self.announced);
        }
    }

    /// Runs the window's housekeeping and passes on what was changed in it.
    fn pump_window(&mut self) {
        let Some(editor) = &mut self.editor else { return };
        let edits = editor.idle();
        // Announced without saying what, as after loading a preset. While the
        // plugin is settling, this is about what it was given.
        if editor.state_changed() && self.settling.is_none() {
            self.by_user = true;
            self.edited_at = Some(Instant::now());
            // Before the edits of this turn, which may be the same change.
            self.announced = self.edits_made;
        }
        for (setting, value) in edits {
            if self.forward(&setting, value) {
                if let Some(info) = self.info.params.iter().find(|p| p.id == setting) {
                    self.moved.push((info.id, value));
                }
            }
        }
    }

    /// Stores the plugin's current settings in its slot, if they changed. If
    /// they did and it was the user's doing, says what they were before.
    fn capture(&mut self, slot: &mut FxSlot) -> Option<UserChange> {
        // A change made a moment ago may not have reached the plugin yet, so
        // after one that recent the settings are read again later.
        if self.edited_at.is_some_and(|t| t.elapsed() >= SETTLE) {
            self.edited_at = None;
        }
        // Before reading, so that what the helper read earlier cannot come
        // to count as newer.
        self.take_snapshot();
        let settings = Blob::new(self.reader.as_mut()?.save_state()?);
        if self.edited_at.is_none() {
            // Everything it was given is in these.
            self.unsaved = Unsaved::default();
            self.recovering = false;
        }
        // What a plugin does while taking settings in is not a change: the
        // project keeps what it has.
        if let Some(given) = self.settling {
            self.seen = Some(settings);
            if given.elapsed() >= SETTLE {
                self.settling = None;
            }
            return None;
        }
        let by_user = self.by_user;
        // Automation moves a plugin's settings while it plays. What it left
        // there is not the user's and does not change the project, which keeps
        // the settings the user gave; a change of the user's takes it all in.
        if self.automated && !by_user {
            return None;
        }
        // A change still on its way stays the user's until it has been read.
        self.by_user = self.edited_at.is_some();
        if self.seen.as_ref() == Some(&settings) {
            return None;
        }
        slot.state = Some(settings.clone());
        let before = self.seen.replace(settings);
        self.times_changed += u64::from(by_user);
        // Settings that could not be restored are still in the project; it is
        // they, not what the plugin started with, that undo should bring back.
        by_user.then(|| UserChange { slot: slot.id, before: before.filter(|_| self.warning.is_none()) })
    }

    fn close_window(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.close();
        }
        self.window_open = false;
    }

    /// Gives a new instance what the one before it had beyond the project,
    /// whose settings are `saved`. The next reading stores them, as a change
    /// of the user's.
    fn give_back(&mut self, unsaved: Unsaved, saved: Option<Blob>) {
        if let (Some(state), Some(reader)) = (&unsaved.state, &mut self.reader) {
            if reader.restore_state(state.bytes()) {
                self.unsaved.state = Some(state.clone());
            }
        }
        self.seen = saved;
        self.by_user = true;
        self.edited_at = Some(Instant::now());
        self.settling = None;
        self.recovering = true;
        for (index, value, _) in unsaved.edits {
            let Some(setting) = self.info.params.get(index as usize) else { continue };
            self.forward(setting.id, value);
            if let Some(editor) = &mut self.editor {
                editor.set_param(setting.id, value);
            }
        }
    }
}

struct Scan {
    messages: Receiver<ScanMessage>,
    done: usize,
    total: usize,
    file: String,
}

enum ScanMessage {
    Loading(usize, usize, String),
    Done(Catalog),
}

/// A change the user made to a plugin's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct UserChange {
    pub slot: FxId,
    /// What the plugin had before. `None` if the project's own record of it is
    /// the one to keep.
    pub before: Option<Blob>,
}

/// How a plugin slot is doing.
#[derive(Debug, PartialEq)]
pub enum PluginStatus<'a> {
    /// The engine has not asked for it yet.
    Waiting,
    Running { latency: usize, has_window: bool, window_open: bool, warning: Option<&'a str> },
    Failed(&'a str),
    /// It ran in a helper process that crashed or stopped responding. It is
    /// silent until restarted.
    Stopped(&'a str),
}

/// What [`PluginHost::poll`] found.
#[derive(Clone, Copy, Debug, Default)]
pub struct Polled {
    /// A plugin window is open. Poll again soon: the window depends on it.
    pub window_open: bool,
    /// Settings are waiting to be read, or a scan is running. Poll again soon.
    pub busy: bool,
}

/// Lives on the main thread. See the crate's notes on threads.
pub struct PluginHost {
    catalog: Catalog,
    /// Where the catalog is kept between runs.
    cache: Option<PathBuf>,
    scan: Option<Scan>,
    live: HashMap<FxId, Live>,
    /// Slots whose plugin could not be loaded: its kind and the reason. They are
    /// not retried until the catalog changes or the slot is removed.
    failed: HashMap<FxId, (String, String)>,
    next_instance: u64,
    graveyard: Graveyard,
    dead: Receiver<Box<dyn Plugin>>,
    revision: u64,
    /// What the user has changed, until the editor asks.
    user_changes: Vec<UserChange>,
    /// The program that runs plugins in helper processes. Without it they
    /// run in this one.
    helper: Option<PathBuf>,
    /// Plugins, by kind, that run in this process even with a helper.
    inside: HashSet<String>,
    /// Plugins that crashed or froze since the editor last asked, and why.
    stopped: Vec<(FxId, &'static str)>,
    /// What an instance let go of had been given that the project does not
    /// have, by slot and kind, for the next one.
    recovery: HashMap<FxId, (String, Unsaved)>,
    /// Plugins started ahead, side by side, for the slot that will ask for
    /// them: the kind they were started as, and what came of it.
    ready: HashMap<FxId, (String, Result<Loaded, String>)>,
    /// Plugins in helper processes are loaded on worker threads, and the engine
    /// gets each one when it is ready, instead of waiting for them all.
    background: bool,
    /// Plugins being loaded that way, by slot: a number for this attempt, so
    /// that a late arrival for something since dropped is told apart, and the
    /// kind asked for.
    loading: HashMap<FxId, (u64, String)>,
    next_attempt: u64,
    arrivals: Sender<Arrival>,
    arrived: Receiver<Arrival>,
    /// How many times each slot's plugin has been made again because it asked.
    asked: HashMap<FxId, u32>,
}

/// A plugin a worker thread has finished loading, or failed to: the slot, the
/// attempt and the result.
type Arrival = (FxId, u64, Result<Loaded, String>);

impl PluginHost {
    pub fn new(catalog: Catalog) -> Self {
        let (graveyard, dead) = channel();
        let (arrivals, arrived) = channel();
        PluginHost {
            catalog,
            cache: None,
            scan: None,
            live: HashMap::new(),
            failed: HashMap::new(),
            next_instance: 0,
            graveyard,
            dead,
            revision: 0,
            user_changes: Vec::new(),
            helper: None,
            inside: HashSet::new(),
            stopped: Vec::new(),
            recovery: HashMap::new(),
            ready: HashMap::new(),
            background: false,
            loading: HashMap::new(),
            next_attempt: 0,
            arrivals,
            arrived,
            asked: HashMap::new(),
        }
    }

    /// Loads plugins that run in helper processes without waiting for them:
    /// the project plays at once, and each plugin joins in when it is ready.
    /// Only with a helper, and only on Windows. Without this, a plugin is
    /// there when the engine is given the project.
    pub fn set_background_loading(&mut self, on: bool) {
        self.background = on && cfg!(windows);
    }

    /// Runs each plugin in its own copy of `program`, started with
    /// [`crate::remote::HOST_FLAG`], so that one that crashes cannot take this
    /// program with it. Only on Windows.
    pub fn set_helper(&mut self, program: PathBuf) {
        if cfg!(windows) {
            self.helper = Some(program);
        }
    }

    /// Whether plugins can run in helper processes at all.
    pub fn can_run_outside(&self) -> bool {
        self.helper.is_some()
    }

    /// Whether plugins of this kind run in this process.
    pub fn runs_inside(&self, kind: &str) -> bool {
        self.helper.is_none() || self.inside.contains(kind)
    }

    /// Chooses the plugins that run in this process although there is a
    /// helper. Running ones that move are made again, with the settings they
    /// have now.
    pub fn set_inside(&mut self, kinds: impl IntoIterator<Item = String>, project: &mut Project) {
        let kinds: HashSet<String> = kinds.into_iter().collect();
        if kinds == self.inside {
            return;
        }
        let moved: HashSet<String> = kinds.symmetric_difference(&self.inside).cloned().collect();
        self.capture(project);
        self.inside = kinds;
        let ids: Vec<FxId> = self.live.iter().filter(|(_, l)| moved.contains(&l.kind)).map(|(id, _)| *id).collect();
        for id in ids {
            self.retire(id);
        }
        self.failed.retain(|_, (kind, _)| !moved.contains(kind));
        self.loading.retain(|_, (_, kind)| !moved.contains(kind));
        self.ready.retain(|_, (kind, _)| !moved.contains(kind));
        self.revision += 1;
    }

    /// Lets go of a running instance, keeping what the project does not have
    /// yet for the next one.
    fn retire(&mut self, id: FxId) {
        let Some(mut live) = self.live.remove(&id) else { return };
        live.take_snapshot();
        let crashed = live.stopped().is_some();
        live.close_window();
        if let Some(watch) = &live.watch {
            watch.end();
        }
        // One that crashed again before being given them back was done with may
        // have crashed because of them.
        if !(crashed && live.recovering) && !live.unsaved.is_empty() {
            self.recovery.insert(id, (live.kind, live.unsaved));
        }
    }

    /// Makes a plugin that stopped again, with the settings it had: those in
    /// the project and whatever was changed since they were read.
    pub fn restart(&mut self, id: FxId) {
        self.retire(id);
        self.failed.remove(&id);
        self.loading.remove(&id);
        self.ready.remove(&id);
        self.revision += 1;
    }

    /// The running instance in a slot, by the number the engine knows it by.
    pub fn instance(&self, id: FxId) -> Option<u64> {
        self.live.get(&id).map(|l| l.instance)
    }

    /// Whether the plugin in a slot has asked to be restarted, as CLAP plugins
    /// do when their delay or ports change.
    pub fn has_restart_request(&self, id: FxId) -> bool {
        self.live.get(&id).is_some_and(|l| l.restart.load(Relaxed))
    }

    /// Makes again the plugins that have asked to be restarted, with the
    /// settings they have now, and says which. Only when `idle`: nothing plays
    /// or records, which a restart would break. Each is made again at most
    /// [`MOST_RESTARTS_ASKED`] times. The engine's next update loads them.
    pub fn restart_asked(&mut self, project: &mut Project, idle: bool) -> Vec<FxId> {
        let asking: Vec<FxId> = self
            .live
            .iter()
            .filter(|(_, l)| l.restart.load(Relaxed) && l.stopped().is_none())
            .map(|(id, _)| *id)
            .collect();
        if !idle || asking.is_empty() {
            return Vec::new();
        }
        // What was changed is in what the plugin gives now, which is what the
        // new one is made with: replaying the changes could ask again.
        self.capture(project);
        let mut again = Vec::new();
        for id in asking {
            let times = self.asked.entry(id).or_insert(0);
            if *times >= MOST_RESTARTS_ASKED {
                if let Some(live) = self.live.get(&id) {
                    live.restart.store(false, Relaxed);
                }
                continue;
            }
            *times += 1;
            if let Some(live) = self.live.get_mut(&id) {
                live.unsaved = Unsaved::default();
            }
            self.restart(id);
            again.push(id);
        }
        again
    }

    /// Plugins that crashed or froze since the last call, and why.
    pub fn take_stopped(&mut self) -> Vec<(FxId, &'static str)> {
        std::mem::take(&mut self.stopped)
    }

    /// The helper process running a plugin, if it runs in one.
    pub fn helper_process_id(&self, id: FxId) -> Option<u32> {
        self.live.get(&id)?.watch.as_ref().map(Watch::process_id)
    }

    /// Ends a plugin's helper process as a crash would. For testing.
    #[doc(hidden)]
    pub fn end_helper(&mut self, id: FxId) {
        if let Some(watch) = self.live.get(&id).and_then(|l| l.watch.as_ref()) {
            watch.end();
        }
    }

    /// Starts with what the last scan saved in `cache`, and saves there.
    pub fn with_cache(cache: Option<PathBuf>) -> Self {
        let catalog = cache.as_deref().map(Catalog::load).unwrap_or_default();
        PluginHost { cache, ..PluginHost::new(catalog) }
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn set_catalog(&mut self, catalog: Catalog) {
        self.catalog = catalog;
        // What was missing may be here now.
        self.failed.clear();
        self.revision += 1;
    }

    /// Changes whenever the engine would get a different answer than before, so
    /// that the project must be sent to it again.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    // ---- scanning -------------------------------------------------------

    /// Scans in the background if plugin files were added, removed or updated.
    /// `program` is run to load each file; see [`scan`].
    pub fn scan_if_changed(&mut self, program: PathBuf) {
        let installed = scan::installed_files();
        if self.scan.is_none() && self.catalog.is_stale(&installed) {
            self.start_scan(installed, program, false);
        }
    }

    /// Scans every plugin file again in the background.
    pub fn scan_everything(&mut self, program: PathBuf) {
        if self.scan.is_none() {
            self.start_scan(scan::installed_files(), program, true);
        }
    }

    fn start_scan(&mut self, installed: Vec<(PathBuf, scan::Stamp)>, program: PathBuf, everything: bool) {
        let previous = self.catalog.clone();
        let (sender, messages) = channel();
        let total = installed.len();
        std::thread::spawn(move || {
            let catalog = scan::update(&previous, &installed, &program, everything, |done, total, file| {
                let name = file.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let _ = sender.send(ScanMessage::Loading(done, total, name));
            });
            let _ = sender.send(ScanMessage::Done(catalog));
        });
        self.scan = Some(Scan { messages, done: 0, total, file: String::new() });
    }

    /// While scanning: files done, files in all, and the one being loaded.
    pub fn scan_progress(&self) -> Option<(usize, usize, &str)> {
        self.scan.as_ref().map(|s| (s.done, s.total, s.file.as_str()))
    }

    fn poll_scan(&mut self) {
        loop {
            let Some(scan) = &mut self.scan else { return };
            match scan.messages.try_recv() {
                Ok(ScanMessage::Loading(done, total, file)) => {
                    (scan.done, scan.total, scan.file) = (done, total, file);
                }
                Ok(ScanMessage::Done(catalog)) => {
                    self.scan = None;
                    if let Some(cache) = &self.cache {
                        // Without it the next start only scans again.
                        let _ = catalog.save(cache);
                    }
                    self.set_catalog(catalog);
                }
                Err(TryRecvError::Disconnected) => self.scan = None,
                Err(TryRecvError::Empty) => return,
            }
        }
    }

    // ---- instances ------------------------------------------------------

    /// Makes an instance, in a helper process unless it runs inside. An
    /// export's instances run in a helper whatever the plugin is set to: they
    /// have no window, and loading one inside Wren holds the window.
    fn load(&self, slot: &FxSlot, sample_rate: u32, offline: bool) -> Result<Loaded, String> {
        let outside = self.helper.is_some() && (offline || !self.inside.contains(&slot.kind));
        self.load_where(slot, sample_rate, offline, outside)
    }

    /// Makes an instance in a helper process if `outside` and there is one, and
    /// in this process otherwise.
    fn load_where(&self, slot: &FxSlot, sample_rate: u32, offline: bool, outside: bool) -> Result<Loaded, String> {
        let Some(entry) = self.catalog.find(&slot.kind) else {
            return Err(if self.scan.is_some() {
                "Still looking for plugins.".to_string()
            } else {
                "It is not installed on this computer.".to_string()
            });
        };
        let keyed = slot.sidechain.is_some();
        #[cfg(windows)]
        if let Some(helper) = self.helper.as_deref().filter(|_| outside) {
            let started = crate::remote::start(&crate::remote::Request {
                helper,
                kind: &slot.kind,
                file: &entry.file,
                sample_rate,
                offline,
                keyed,
                state: slot.state.as_ref().map(Blob::bytes),
            })?;
            return Ok(Loaded {
                plugin: Box::new(started.plugin),
                warning: started.warning.then_some(NOT_RESTORED),
                sidechain_input: started.sidechain_input,
                watch: Some(started.watch),
            });
        }
        #[cfg(not(windows))]
        let _ = outside;
        let (mut plugin, sidechain_input) = instantiate(&entry.file, &slot.kind, sample_rate, offline, keyed)?;
        let warning = slot.state.as_ref().filter(|s| !plugin.load_state(s.bytes())).map(|_| NOT_RESTORED);
        // A new plugin is given its own first settings, which puts it where one
        // from a saved project is. Without this, Archetype Nolly X does not
        // keep settings that undo gives back to it.
        if slot.state.is_none() && !offline {
            if let Some(own) = plugin.save_state() {
                plugin.load_state(&own);
            }
        }
        Ok(Loaded { plugin, warning, sidechain_input, watch: None })
    }

    /// For an export: new instances, set up for rendering, that the editor
    /// does not follow.
    pub fn offline(&mut self) -> Offline<'_> {
        Offline { host: self, problems: Vec::new(), started: HashMap::new(), settings: HashMap::new() }
    }

    /// Starts the export's instances of the plugins in `slots` in helper
    /// processes, all at once on other threads, and returns at once. A plugin
    /// takes a second or more to load, and the window would stand still for as
    /// long. This includes plugins set to run inside Wren: the export's copy
    /// has no window, so it can run outside. Without a helper program nothing
    /// is started here, and [`PluginHost::loads_here`] says what the main
    /// thread has to load.
    pub fn start_offline(&self, slots: &[FxSlot], sample_rate: u32) -> OfflineStart {
        let (sender, results) = channel();
        #[cfg(windows)]
        if let Some(helper) = self.helper.clone() {
            let jobs: Vec<(FxId, String, PathBuf, bool, Option<Vec<u8>>)> = slots
                .iter()
                .filter(|slot| crate::is_plugin(&slot.kind))
                .filter_map(|slot| {
                    let entry = self.catalog.find(&slot.kind)?;
                    let state = slot.state.as_ref().map(|s| s.bytes().to_vec());
                    Some((slot.id, slot.kind.clone(), entry.file.clone(), slot.sidechain.is_some(), state))
                })
                .collect();
            std::thread::spawn(move || {
                let started: Vec<(FxId, Result<Loaded, String>)> = std::thread::scope(|scope| {
                    let running: Vec<_> = jobs
                        .iter()
                        .map(|(id, kind, file, keyed, state)| {
                            let helper = &helper;
                            let job = scope.spawn(move || {
                                crate::remote::start(&crate::remote::Request {
                                    helper,
                                    kind,
                                    file,
                                    sample_rate,
                                    offline: true,
                                    keyed: *keyed,
                                    state: state.as_deref(),
                                })
                            });
                            (*id, job)
                        })
                        .collect();
                    running
                        .into_iter()
                        .map(|(id, job)| {
                            let started = job.join().unwrap_or_else(|_| Err("its helper failed".to_string()));
                            let loaded = started.map(|started| Loaded {
                                plugin: Box::new(started.plugin),
                                warning: started.warning.then_some(NOT_RESTORED),
                                sidechain_input: started.sidechain_input,
                                watch: Some(started.watch),
                            });
                            (id, loaded)
                        })
                        .collect()
                });
                let _ = sender.send(started);
            });
            return OfflineStart { results, here: Vec::new() };
        }
        let _ = sender.send(Vec::new());
        OfflineStart { results, here: Vec::new() }
    }

    /// Of `slots`, those an export has to load on the main thread: all of them
    /// when there is no helper program, none otherwise.
    pub fn loads_here<'a>(&self, slots: &'a [FxSlot]) -> Vec<&'a FxSlot> {
        let elsewhere = cfg!(windows) && self.helper.is_some();
        slots.iter().filter(|slot| crate::is_plugin(&slot.kind) && !elsewhere).collect()
    }

    /// Loads one of them for the export that `started`. One at a time, so that
    /// the window can show itself in between.
    pub fn load_offline(&mut self, started: &mut OfflineStart, slot: &FxSlot, sample_rate: u32) {
        let loaded = self.load(slot, sample_rate, true);
        started.here.push((slot.id, loaded));
    }

    /// As [`PluginHost::offline`], with the instances [`PluginHost::start_offline`]
    /// and [`PluginHost::load_offline`] have made.
    pub fn offline_with(&mut self, started: OfflineReady) -> Offline<'_> {
        Offline { host: self, problems: Vec::new(), started: started.0.into_iter().collect(), settings: HashMap::new() }
    }

    /// What has happened to a running plugin that can have left it out of step
    /// with other copies of itself.
    pub fn copy_mark(&self, id: FxId) -> CopyMark {
        let Some(live) = self.live.get(&id) else { return CopyMark::default() };
        #[cfg(windows)]
        let missed = live.watch.as_ref().map_or(0, Watch::missed);
        #[cfg(not(windows))]
        let missed = 0;
        CopyMark { missed, changes: live.times_changed }
    }

    /// Destroys instances the engine has let go of.
    pub fn collect(&mut self) {
        while self.dead.try_recv().is_ok() {}
    }

    // ---- settings -------------------------------------------------------

    /// Brings the stored settings of every running plugin up to date. Call
    /// before the project is saved, exported, compared or partly removed.
    pub fn capture(&mut self, project: &mut Project) {
        self.note_automation(project);
        for slot in project.fx_slots_mut() {
            if let Some(live) = self.live.get_mut(&slot.id).filter(|l| l.kind == slot.kind) {
                self.user_changes.extend(live.capture(slot));
            }
        }
    }

    /// Marks the running plugins whose settings lanes change.
    fn note_automation(&mut self, project: &Project) {
        for (id, live) in &mut self.live {
            live.automated = project.plugin_is_automated(*id);
        }
    }

    /// The settings moved in plugin windows since the last call: the slot, the
    /// setting's id and its value. Automation being written takes them.
    pub fn take_moved(&mut self) -> Vec<(FxId, String, f32)> {
        let mut moved = Vec::new();
        for (id, live) in &mut self.live {
            moved.extend(live.moved.drain(..).map(|(setting, value)| (*id, setting.to_string(), value)));
        }
        moved
    }

    /// The settings of the plugin running in slot `id`, in its order, for
    /// lanes that change them. `None` while it is not running.
    pub fn settings(&self, id: FxId) -> Option<&'static [ParamInfo]> {
        self.live.get(&id).map(|l| l.info.params)
    }

    /// What the user has changed since the last call, as found by
    /// [`PluginHost::capture`], [`PluginHost::poll`] and
    /// [`PluginHost::close_window`].
    pub fn take_user_changes(&mut self) -> Vec<UserChange> {
        std::mem::take(&mut self.user_changes)
    }

    /// Gives a running plugin the settings its slot has, as after undo. A
    /// plugin that is not running takes them in when it is loaded.
    pub fn restore(&mut self, project: &Project, id: FxId) -> Result<(), String> {
        let Some(slot) = project.fx_slot(id) else { return Ok(()) };
        // What the user now asks for replaces what it had when it stopped.
        self.recovery.remove(&id);
        let Some(live) = self.live.get_mut(&id).filter(|l| l.kind == slot.kind) else { return Ok(()) };
        if live.stopped().is_some() {
            live.unsaved = Unsaved::default();
            return Ok(());
        }
        let (Some(settings), Some(reader)) = (&slot.state, &mut live.reader) else { return Ok(()) };
        if live.seen.as_ref() == Some(settings) {
            return Ok(());
        }
        if !reader.restore_state(settings.bytes()) {
            let name = slot.name.as_deref().unwrap_or(&slot.kind);
            return Err(format!("{name} would not take its earlier settings."));
        }
        // As the plugin now gives them, which need not be byte for byte what it
        // was given. The project keeps the latter.
        live.seen = reader.save_state().map(Blob::new);
        live.unsaved = Unsaved::default();
        live.edited_at = None;
        live.by_user = false;
        live.settling = Some(Instant::now());
        live.times_changed += 1;
        Ok(())
    }

    // ---- per-frame work -------------------------------------------------

    /// Call regularly on the main thread with the project being edited.
    pub fn poll(&mut self, project: &mut Project) -> Polled {
        self.poll_scan();
        self.collect();
        self.take_arrivals(project);
        let mut polled = Polled { window_open: false, busy: self.scan.is_some() || !self.loading.is_empty() };

        // Forget plugins that are no longer in the project.
        let present = |id: &FxId, kind: &str| project.fx_slot(*id).is_some_and(|s| s.kind == kind);
        self.live.retain(|id, live| {
            let keep = present(id, &live.kind);
            if !keep {
                live.close_window();
            }
            keep
        });
        self.failed.retain(|id, (kind, _)| present(id, kind));
        self.ready.retain(|id, (kind, _)| present(id, kind));
        self.loading.retain(|id, (_, kind)| present(id, kind));
        self.recovery.retain(|id, (kind, _)| present(id, kind));
        self.note_automation(project);

        for slot in project.fx_slots_mut() {
            let Some(live) = self.live.get_mut(&slot.id) else { continue };
            if let Some(reason) = live.stopped() {
                if !live.told {
                    live.told = true;
                    // What it sent before it went still counts.
                    if live.window_open {
                        live.pump_window();
                    }
                    live.take_snapshot();
                    live.window_open = false;
                    self.stopped.push((slot.id, reason));
                    // A frozen helper is ended, so that it lets go of the
                    // sound device's time and its files.
                    if let Some(watch) = &live.watch {
                        watch.end();
                    }
                }
                continue;
            }
            if live.latency.load(Relaxed) != live.reported {
                self.revision += 1;
                live.reported = live.latency.load(Relaxed);
            }
            if live.window_open {
                live.pump_window();
                if !live.editor.as_ref().is_some_and(|e| e.is_open()) {
                    // Closed by the user: not every change is announced, so
                    // the settings are read now whatever happened.
                    live.window_open = false;
                    self.user_changes.extend(live.capture(slot));
                }
            }
            live.take_snapshot();
            // A knob still held is not finished with: one turn, one undo step.
            let settled = |at: Option<Instant>| at.is_some_and(|t| t.elapsed() >= SETTLE);
            let turned = settled(live.edited_at) && !(live.window_open && mouse_held());
            if turned || settled(live.settling) {
                self.user_changes.extend(live.capture(slot));
            }
            // A plugin that has just been added has nothing stored yet.
            if slot.state.is_none() && live.settling.is_none() {
                slot.state = live.seen.clone();
            }
            polled.window_open |= live.window_open;
            polled.busy |= live.edited_at.is_some() || live.settling.is_some();
        }
        polled
    }

    /// Takes in the plugins worker threads have finished loading, so that the
    /// next `supply` of their slots has them. The engine is given the project
    /// again.
    fn take_arrivals(&mut self, project: &Project) {
        while let Ok((id, attempt, result)) = self.arrived.try_recv() {
            if self.loading.get(&id).is_none_or(|(current, _)| *current != attempt) {
                // Asked for before the project changed under it.
                continue;
            }
            let Some((_, kind)) = self.loading.remove(&id) else { continue };
            if project.fx_slot(id).is_some_and(|s| s.kind == kind) {
                self.ready.insert(id, (kind, result));
                self.revision += 1;
            }
        }
    }

    /// Starts loading the plugins in `slots` that the engine does not run yet
    /// and that have a helper process, each on a thread of its own, and
    /// returns at once.
    #[cfg(windows)]
    fn load_in_background(&mut self, slots: &[&FxSlot], sample_rate: u32) {
        let Some(helper) = self.helper.clone() else { return };
        for slot in slots {
            let wanted = crate::is_plugin(&slot.kind)
                && !self.inside.contains(&slot.kind)
                && !self.live.get(&slot.id).is_some_and(|l| l.kind == slot.kind)
                && !self.failed.get(&slot.id).is_some_and(|f| f.0 == slot.kind)
                && !self.ready.get(&slot.id).is_some_and(|r| r.0 == slot.kind)
                && !self.loading.get(&slot.id).is_some_and(|l| l.1 == slot.kind);
            let Some(entry) = self.catalog.find(&slot.kind).filter(|_| wanted) else { continue };
            self.next_attempt += 1;
            let attempt = self.next_attempt;
            self.loading.insert(slot.id, (attempt, slot.kind.clone()));
            let (id, kind, file, keyed) = (slot.id, slot.kind.clone(), entry.file.clone(), slot.sidechain.is_some());
            let state: Option<Vec<u8>> = slot.state.as_ref().map(|s| s.bytes().to_vec());
            let (helper, arrivals) = (helper.clone(), self.arrivals.clone());
            std::thread::spawn(move || {
                let started = crate::remote::start(&crate::remote::Request {
                    helper: &helper,
                    kind: &kind,
                    file: &file,
                    sample_rate,
                    offline: false,
                    keyed,
                    state: state.as_deref(),
                });
                let loaded = started.map(|started| Loaded {
                    plugin: Box::new(started.plugin),
                    warning: started.warning.then_some(NOT_RESTORED),
                    sidechain_input: started.sidechain_input,
                    watch: Some(started.watch),
                });
                let _ = arrivals.send((id, attempt, loaded));
            });
        }
    }

    // ---- windows --------------------------------------------------------

    /// Opens the plugin's own window, or brings it forward. Must be called on
    /// the main thread while the program's window is active, which makes it the
    /// plugin window's owner.
    pub fn open_window(&mut self, id: FxId) -> Result<(), String> {
        let live = self.live.get_mut(&id).ok_or("The plugin is not running.")?;
        let editor = live.editor.as_mut().ok_or("This plugin has no window of its own.")?;
        editor.open()?;
        live.window_open = true;
        Ok(())
    }

    /// Changes a setting of a running plugin the way its own window does, with
    /// the setting named and measured as the host library does it.
    pub fn change_setting(&mut self, id: FxId, setting: &str, value: f32) -> bool {
        let Some(live) = self.live.get_mut(&id) else { return false };
        let taken = live.forward(setting, value);
        if taken {
            if let Some(editor) = &mut live.editor {
                editor.set_param(setting, value);
            }
        }
        taken
    }

    /// Closes the window and keeps the settings made in it.
    pub fn close_window(&mut self, id: FxId, project: &mut Project) {
        let Some(live) = self.live.get_mut(&id) else { return };
        if live.window_open {
            // What was changed since the last poll still has to be passed on.
            live.pump_window();
        }
        live.close_window();
        live.automated = project.plugin_is_automated(id);
        if let Some(slot) = project.fx_slot_mut(id).filter(|s| s.kind == live.kind) {
            self.user_changes.extend(live.capture(slot));
        }
    }

    pub fn status(&self, slot: &FxSlot) -> PluginStatus<'_> {
        if let Some(live) = self.live.get(&slot.id).filter(|l| l.kind == slot.kind) {
            if let Some(reason) = live.stopped() {
                return PluginStatus::Stopped(reason);
            }
            return PluginStatus::Running {
                latency: live.latency.load(Relaxed),
                has_window: live.editor.is_some(),
                window_open: live.window_open,
                warning: live.warning,
            };
        }
        match self.failed.get(&slot.id).filter(|f| f.0 == slot.kind) {
            Some((_, reason)) => PluginStatus::Failed(reason),
            None => PluginStatus::Waiting,
        }
    }

    /// Puts the open windows of plugins in helper processes back in front,
    /// for when the program's own window has just been brought forward.
    pub fn raise_windows(&self) {
        #[cfg(windows)]
        {
            let open = self.live.values().filter(|l| l.window_open);
            let processes: Vec<u32> = open.filter_map(|l| l.watch.as_ref()).map(Watch::process_id).collect();
            crate::front::raise_windows_of(&processes);
        }
    }

    // ---- leaving --------------------------------------------------------

    /// Forgets every instance, for when another project replaces this one (the
    /// next one numbers its slots from the start again) or another engine takes
    /// this one's place.
    pub fn forget_all(&mut self) {
        for live in self.live.values_mut() {
            live.close_window();
        }
        self.live.clear();
        self.failed.clear();
        // What is still loading belongs to the project that has gone.
        self.loading.clear();
        self.ready.clear();
        self.recovery.clear();
        self.asked.clear();
        // The next project numbers its slots alike.
        self.user_changes.clear();
    }

    /// Ends plugin hosting. Call on the main thread once the engine has let go
    /// of its instances, just before the program ends.
    pub fn shutdown(&mut self) {
        self.forget_all();
        self.collect();
        soundcraft_vst3_host::shutdown();
    }

    /// Whether the plugin in a slot has a sidechain input. `None` while no
    /// instance of it is running.
    pub fn has_sidechain_input(&self, id: FxId) -> Option<bool> {
        self.live.get(&id).map(|l| l.sidechain_input)
    }

    /// The file a plugin is in, if the catalog knows it.
    pub fn file_of(&self, kind: &str) -> Option<&Path> {
        self.catalog.find(kind).map(|p| p.file.as_path())
    }

    fn new_instance(&mut self) -> u64 {
        self.next_instance += 1;
        self.next_instance
    }
}

/// Starts the helper process of every slot that has one, all at once, and
/// waits until each plugin is loaded. Loading a plugin takes a quarter of a
/// second or more, and a project can have a dozen. With fewer than two there
/// is nothing to gain, and nothing is started.
#[cfg(windows)]
fn start_together(
    host: &PluginHost,
    slots: &[&FxSlot],
    sample_rate: u32,
    offline: bool,
) -> Vec<(FxId, String, Result<Loaded, String>)> {
    let Some(helper) = host.helper.as_deref() else { return Vec::new() };
    let jobs: Vec<(&FxSlot, crate::remote::Request)> = slots
        .iter()
        .filter(|slot| offline || !host.inside.contains(&slot.kind))
        .filter_map(|slot| {
            let entry = host.catalog.find(&slot.kind)?;
            let request = crate::remote::Request {
                helper,
                kind: &slot.kind,
                file: &entry.file,
                sample_rate,
                offline,
                keyed: slot.sidechain.is_some(),
                state: slot.state.as_ref().map(Blob::bytes),
            };
            Some((*slot, request))
        })
        .collect();
    if jobs.len() < 2 {
        return Vec::new();
    }
    let results: Vec<Result<crate::remote::Started, String>> = std::thread::scope(|scope| {
        let running: Vec<_> = jobs.iter().map(|(_, request)| scope.spawn(move || crate::remote::start(request))).collect();
        running.into_iter().map(|job| job.join().unwrap_or_else(|_| Err("its helper failed".to_string()))).collect()
    });
    jobs.iter()
        .zip(results)
        .map(|((slot, _), result)| {
            let loaded = result.map(|started| Loaded {
                plugin: Box::new(started.plugin),
                warning: started.warning.then_some(NOT_RESTORED),
                sidechain_input: started.sidechain_input,
                watch: Some(started.watch),
            });
            (slot.id, slot.kind.clone(), loaded)
        })
        .collect()
}

impl EffectProvider for PluginHost {
    /// Plugins the engine does not run yet, such as those of a project that
    /// has just been opened, are started together.
    #[cfg(windows)]
    fn prefetch(&mut self, slots: &[&FxSlot], sample_rate: u32) {
        if self.background {
            self.load_in_background(slots, sample_rate);
            return;
        }
        self.ready.clear();
        let new: Vec<&FxSlot> = slots
            .iter()
            .copied()
            .filter(|slot| crate::is_plugin(&slot.kind))
            .filter(|slot| !self.live.get(&slot.id).is_some_and(|l| l.kind == slot.kind))
            .filter(|slot| !self.failed.get(&slot.id).is_some_and(|f| f.0 == slot.kind))
            .collect();
        for (id, kind, loaded) in start_together(self, &new, sample_rate, false) {
            self.ready.insert(id, (kind, loaded));
        }
    }

    fn settings(&mut self, slot: &FxSlot) -> Vec<&'static str> {
        let live = self.live.get(&slot.id).filter(|l| l.kind == slot.kind);
        live.map(|l| l.info.params.iter().map(|p| p.id).collect()).unwrap_or_default()
    }

    fn supply(&mut self, slot: &FxSlot, sample_rate: u32, running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        if !crate::is_plugin(&slot.kind) {
            return None;
        }
        let keyed = slot.sidechain.is_some();
        // A plugin without a sidechain input works the same either way.
        let mut settings = None;
        if let Some(live) = self.live.get_mut(&slot.id) {
            if live.kind == slot.kind && running(live.instance) {
                // A CLAP plugin's sidechain input is always there, and is fed
                // silence while it has no key.
                if live.keyed == keyed || !live.sidechain_input || crate::is_clap(&live.kind) {
                    live.reported = live.latency.load(Relaxed);
                    return Some(Supplied { instance: live.instance, effect: None, latency: live.reported });
                }
                // The plugin allows it: its engine half switches the input at
                // the start of its next block, and the instance carries on.
                if live.switchable && live.changes.push(Change::Sidechain(keyed)).is_ok() {
                    live.keyed = keyed;
                    live.reported = live.latency.load(Relaxed);
                    return Some(Supplied { instance: live.instance, effect: None, latency: live.reported });
                }
                // Its sidechain input is switched on or off by making a new
                // instance, which carries on with the settings it has now.
                settings = live.reader.as_mut().and_then(|r| r.save_state()).map(Blob::new);
            }
        }
        if self.failed.get(&slot.id).is_some_and(|f| f.0 == slot.kind) {
            return None;
        }
        if let Some(mut replaced) = self.live.remove(&slot.id) {
            replaced.close_window();
        }
        let carried;
        let slot = match settings {
            Some(state) => {
                carried = FxSlot { state: Some(state), ..slot.clone() };
                &carried
            }
            None => slot,
        };
        let ahead = self.ready.remove(&slot.id).filter(|(kind, _)| *kind == slot.kind).map(|(_, loaded)| loaded);
        // Still loading: the slot passes audio through until the plugin joins in.
        if ahead.is_none() && self.loading.get(&slot.id).is_some_and(|(_, kind)| *kind == slot.kind) {
            return None;
        }
        let loaded = match ahead {
            Some(loaded) => loaded,
            None => self.load(slot, sample_rate, false),
        };
        let Loaded { mut plugin, warning, sidechain_input, watch } = match loaded {
            Ok(loaded) => loaded,
            Err(reason) => {
                self.failed.insert(slot.id, (slot.kind.clone(), reason));
                return None;
            }
        };
        let editor = plugin.editor();
        let mut reader = plugin.state_reader();
        let seen = reader.as_mut().and_then(|r| r.save_state()).map(Blob::new);
        let info = plugin.info();
        let switchable = plugin.can_switch_sidechain();
        let (changes, incoming) = rtrb::RingBuffer::new(CHANGE_QUEUE);
        let mut effect = PluginEffect::new(plugin, sample_rate, self.graveyard.clone());
        effect.take_changes_from(incoming);
        let restart = effect.restart_asked();
        let latency = effect.latency();
        let reported = latency.load(Relaxed);
        let instance = self.new_instance();
        self.live.insert(
            slot.id,
            Live {
                instance,
                kind: slot.kind.clone(),
                editor,
                reader,
                info,
                changes,
                latency,
                reported,
                seen,
                edited_at: None,
                by_user: false,
                settling: Some(Instant::now()),
                window_open: false,
                warning,
                keyed,
                sidechain_input,
                watch,
                told: false,
                unsaved: Unsaved::default(),
                edits_made: 0,
                announced: 0,
                times_changed: 0,
                recovering: false,
                restart,
                switchable,
                automated: false,
                moved: Vec::new(),
            },
        );
        if let Some((_, unsaved)) = self.recovery.remove(&slot.id).filter(|(kind, _)| *kind == slot.kind) {
            if let Some(live) = self.live.get_mut(&slot.id) {
                live.give_back(unsaved, slot.state.clone());
            }
        }
        Some(Supplied { instance, effect: Some(Box::new(effect)), latency: reported })
    }
}

/// See [`PluginHost::copy_mark`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CopyMark {
    /// Blocks its helper never gave it.
    pub missed: u64,
    /// Times its settings were changed.
    pub changes: u64,
}

/// An export's plugins being started; see [`PluginHost::start_offline`].
/// Dropping it before they are ready ends their helpers once they are.
pub struct OfflineStart {
    results: Receiver<Vec<(FxId, Result<Loaded, String>)>>,
    /// Loaded on the main thread, to go with the rest.
    here: Vec<(FxId, Result<Loaded, String>)>,
}

impl OfflineStart {
    /// The started plugins, once every one has loaded or failed.
    pub fn ready(&mut self) -> Option<OfflineReady> {
        let mut started = match self.results.try_recv() {
            Ok(started) => started,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        started.append(&mut self.here);
        Some(OfflineReady(started))
    }
}

/// What [`OfflineStart::ready`] gives, for [`PluginHost::offline_with`].
pub struct OfflineReady(Vec<(FxId, Result<Loaded, String>)>);

/// See [`PluginHost::offline`].
pub struct Offline<'a> {
    host: &'a mut PluginHost,
    problems: Vec<String>,
    /// Plugins already started, by the slot that asked for them.
    started: HashMap<FxId, Result<Loaded, String>>,
    /// The settings of each plugin supplied.
    settings: HashMap<FxId, &'static PluginInfo>,
}

impl Offline<'_> {
    /// Why plugins were refused, one line each.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }
}

impl EffectProvider for Offline<'_> {
    /// Each plugin that has a helper process of its own is started at once.
    #[cfg(windows)]
    fn prefetch(&mut self, slots: &[&FxSlot], sample_rate: u32) {
        let new: Vec<&FxSlot> = slots.iter().copied().filter(|slot| !self.started.contains_key(&slot.id)).collect();
        for (id, _, loaded) in start_together(self.host, &new, sample_rate, true) {
            self.started.insert(id, loaded);
        }
    }

    fn settings(&mut self, slot: &FxSlot) -> Vec<&'static str> {
        self.settings.get(&slot.id).map(|info| info.params.iter().map(|p| p.id).collect()).unwrap_or_default()
    }

    fn supply(&mut self, slot: &FxSlot, sample_rate: u32, _running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        let name = slot.name.as_deref().unwrap_or(&slot.kind);
        let loaded = match self.started.remove(&slot.id) {
            Some(loaded) => loaded,
            None => self.host.load(slot, sample_rate, true),
        };
        // Where no helper process could be started at all, the plugin is loaded
        // here instead, and so is one that failed in its helper if the person
        // set it to run inside Wren, which is for such a plugin. Any other that
        // failed or crashed in its helper is not: it could take Wren with it.
        #[cfg(windows)]
        let loaded = match loaded {
            Err(e) if e.starts_with(crate::remote::NO_HELPER) || self.host.inside.contains(&slot.kind) => {
                self.host.load_where(slot, sample_rate, true, false).map_err(|_| e)
            }
            other => other,
        };
        match loaded {
            Ok(Loaded { mut plugin, warning: None, .. }) => {
                // One that has stopped is rendered with what it last had.
                if let Some(live) = self.host.live.get(&slot.id).filter(|l| l.kind == slot.kind && l.stopped().is_some()) {
                    if let Some(state) = &live.unsaved.state {
                        plugin.load_state(state.bytes());
                    }
                    for &(index, value, _) in &live.unsaved.edits {
                        if let Some(setting) = plugin.info().params.get(index as usize) {
                            plugin.set_param(setting.id, value);
                        }
                    }
                }
                self.settings.insert(slot.id, plugin.info());
                let effect = PluginEffect::new(plugin, sample_rate, self.host.graveyard.clone());
                let latency = effect.latency().load(Relaxed);
                Some(Supplied { instance: self.host.new_instance(), effect: Some(Box::new(effect)), latency })
            }
            // Rendering with other settings than the ones heard would be wrong.
            Ok(Loaded { warning: Some(warning), .. }) => {
                self.problems.push(format!("{name}: {warning}"));
                None
            }
            Err(reason) => {
                self.problems.push(format!("{name}: {reason}"));
                None
            }
        }
    }
}
