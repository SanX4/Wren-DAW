//! Plugin instances: creating them for the engine, keeping their settings in
//! the project and showing their windows.

use crate::effect::{Change, Graveyard, PluginEffect};
use crate::scan::{self, Catalog};
use ld_core::{Blob, FxId, FxSlot, Project};
use ld_engine::{EffectProvider, MAX_BLOCK, Supplied};
use soundcraft_dsp::{Plugin, PluginEditor, PluginInfo, PluginStateReader};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

/// Settings are read from a plugin this long after its last change, not on every
/// step of a turning knob.
const SETTLE: Duration = Duration::from_millis(500);
/// Changes that can wait for the audio thread: far more than pile up while it
/// runs.
const CHANGE_QUEUE: usize = 4096;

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
    window_open: bool,
    warning: Option<&'static str>,
}

impl Live {
    /// Passes a changed setting on to the half of the plugin that makes the
    /// sound. `false` if the plugin has no such setting or no room for more.
    fn forward(&mut self, setting: &str, value: f32) -> bool {
        let Some(index) = self.info.params.iter().position(|p| p.id == setting) else { return false };
        self.edited_at = Some(Instant::now());
        self.changes.push(Change { index: index as u32, value }).is_ok()
    }

    /// Runs the window's housekeeping and passes on what was changed in it.
    fn pump_window(&mut self) {
        let Some(editor) = &mut self.editor else { return };
        for (setting, value) in editor.idle() {
            self.forward(&setting, value);
        }
    }

    /// Stores the plugin's current settings in its slot, if they changed.
    fn capture(&mut self, slot: &mut FxSlot) {
        // A change made a moment ago may not have reached the plugin yet, so
        // after one that recent the settings are read again later.
        if self.edited_at.is_some_and(|t| t.elapsed() >= SETTLE) {
            self.edited_at = None;
        }
        let Some(settings) = self.reader.as_mut().and_then(|r| r.save_state()) else { return };
        let settings = Blob::new(settings);
        if self.seen.as_ref() != Some(&settings) {
            slot.state = Some(settings.clone());
            self.seen = Some(settings);
        }
    }

    fn close_window(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.close();
        }
        self.window_open = false;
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

/// How a plugin slot is doing.
#[derive(Debug, PartialEq)]
pub enum PluginStatus<'a> {
    /// The engine has not asked for it yet.
    Waiting,
    Running { latency: usize, has_window: bool, window_open: bool, warning: Option<&'a str> },
    Failed(&'a str),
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
}

impl PluginHost {
    pub fn new(catalog: Catalog) -> Self {
        let (graveyard, dead) = channel();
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

    fn load(&self, slot: &FxSlot, sample_rate: u32, offline: bool) -> Result<(Box<dyn Plugin>, Option<&'static str>), String> {
        let Some(entry) = self.catalog.find(&slot.kind) else {
            return Err(if self.scan.is_some() {
                "Still looking for plugins.".to_string()
            } else {
                "It is not installed on this computer.".to_string()
            });
        };
        // Loads this one file. Left to itself, the host library would load every
        // installed plugin in this process while looking for it.
        if soundcraft_vst3_host::add_search_dir(&entry.file) == 0 {
            return Err(format!("{} could not be loaded.", entry.file.display()));
        }
        let mut plugin = soundcraft_vst3_host::instantiate_plugin(&slot.kind).map_err(|e| e.to_string())?;
        // The host library has prepared it; this sets it up the engine's way.
        plugin.set_offline(offline);
        plugin.prepare(sample_rate as f32, MAX_BLOCK, 2);
        if !plugin.is_active() {
            return Err("It does not work with stereo audio at this sample rate.".to_string());
        }
        let warning = slot
            .state
            .as_ref()
            .filter(|s| !plugin.load_state(s.bytes()))
            .map(|_| "Its saved settings could not be restored, so it started with its defaults.");
        Ok((Box::new(plugin), warning))
    }

    /// For an export: new instances, set up for rendering, that the editor
    /// does not follow.
    pub fn offline(&mut self) -> Offline<'_> {
        Offline { host: self, problems: Vec::new() }
    }

    /// Destroys instances the engine has let go of.
    pub fn collect(&mut self) {
        while self.dead.try_recv().is_ok() {}
    }

    // ---- settings -------------------------------------------------------

    /// Brings the stored settings of every running plugin up to date. Call
    /// before the project is saved, exported, compared or partly removed.
    pub fn capture(&mut self, project: &mut Project) {
        for slot in project.fx_slots_mut() {
            if let Some(live) = self.live.get_mut(&slot.id).filter(|l| l.kind == slot.kind) {
                live.capture(slot);
            }
        }
    }

    // ---- per-frame work -------------------------------------------------

    /// Call regularly on the main thread with the project being edited.
    pub fn poll(&mut self, project: &mut Project) -> Polled {
        self.poll_scan();
        self.collect();
        let mut polled = Polled { window_open: false, busy: self.scan.is_some() };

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

        for slot in project.fx_slots_mut() {
            let Some(live) = self.live.get_mut(&slot.id) else { continue };
            // A plugin that has just been added has nothing stored yet.
            if slot.state.is_none() {
                slot.state = live.seen.clone();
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
                    live.capture(slot);
                }
            }
            if live.edited_at.is_some_and(|t| t.elapsed() >= SETTLE) {
                live.capture(slot);
            }
            polled.window_open |= live.window_open;
            polled.busy |= live.edited_at.is_some();
        }
        polled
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
        if let Some(slot) = project.fx_slot_mut(id).filter(|s| s.kind == live.kind) {
            live.capture(slot);
        }
    }

    pub fn status(&self, slot: &FxSlot) -> PluginStatus<'_> {
        if let Some(live) = self.live.get(&slot.id).filter(|l| l.kind == slot.kind) {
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

    // ---- leaving --------------------------------------------------------

    /// Forgets every instance, for when another project replaces this one. The
    /// next one numbers its slots from the start again.
    pub fn forget_all(&mut self) {
        for live in self.live.values_mut() {
            live.close_window();
        }
        self.live.clear();
        self.failed.clear();
    }

    /// Ends plugin hosting. Call on the main thread once the engine has let go
    /// of its instances, just before the program ends.
    pub fn shutdown(&mut self) {
        self.forget_all();
        self.collect();
        soundcraft_vst3_host::shutdown();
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

impl EffectProvider for PluginHost {
    fn supply(&mut self, slot: &FxSlot, sample_rate: u32, running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        if !crate::is_vst3(&slot.kind) {
            return None;
        }
        if let Some(live) = self.live.get_mut(&slot.id) {
            if live.kind == slot.kind && running(live.instance) {
                live.reported = live.latency.load(Relaxed);
                return Some(Supplied { instance: live.instance, effect: None, latency: live.reported });
            }
        }
        if self.failed.get(&slot.id).is_some_and(|f| f.0 == slot.kind) {
            return None;
        }
        if let Some(mut replaced) = self.live.remove(&slot.id) {
            replaced.close_window();
        }
        let (mut plugin, warning) = match self.load(slot, sample_rate, false) {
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
        let (changes, incoming) = rtrb::RingBuffer::new(CHANGE_QUEUE);
        let mut effect = PluginEffect::new(plugin, sample_rate, self.graveyard.clone());
        effect.take_changes_from(incoming);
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
                window_open: false,
                warning,
            },
        );
        Some(Supplied { instance, effect: Some(Box::new(effect)), latency: reported })
    }
}

/// See [`PluginHost::offline`].
pub struct Offline<'a> {
    host: &'a mut PluginHost,
    problems: Vec<String>,
}

impl Offline<'_> {
    /// Why plugins were refused, one line each.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }
}

impl EffectProvider for Offline<'_> {
    fn supply(&mut self, slot: &FxSlot, sample_rate: u32, _running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        let name = slot.name.as_deref().unwrap_or(&slot.kind);
        match self.host.load(slot, sample_rate, true) {
            Ok((plugin, None)) => {
                let effect = PluginEffect::new(plugin, sample_rate, self.host.graveyard.clone());
                let latency = effect.latency().load(Relaxed);
                Some(Supplied { instance: self.host.new_instance(), effect: Some(Box::new(effect)), latency })
            }
            // Rendering with other settings than the ones heard would be wrong.
            Ok((_, Some(warning))) => {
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
