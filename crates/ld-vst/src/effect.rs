//! A plugin instance in the shape the engine runs.

use ld_dsp::{Effect, Transport};
use ld_engine::MAX_BLOCK;
use rtrb::Consumer;
use soundcraft_dsp::Plugin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::Sender;

/// Shortest tail given to a plugin on export. Many report none although they
/// ring on, and silence at the end of a render is cut off anyway.
const MIN_TAIL_SECONDS: f64 = 2.0;
/// Used for a plugin that says its tail never ends.
const ENDLESS_TAIL_SECONDS: f64 = 10.0;

/// Where instances go to be destroyed: back to the main thread.
pub(crate) type Graveyard = Sender<Box<dyn Plugin>>;

/// A setting changed in the plugin's window, on its way to the half of the
/// plugin that makes the sound. VST3 leaves carrying it there to the host.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Change {
    /// Position in the plugin's list of settings.
    pub index: u32,
    pub value: f32,
}

/// Changes handed to the plugin at once. Any more wait for the next block.
const CHANGES_PER_BLOCK: usize = 64;
/// The silent block that a bypassed plugin gets to take changes in with.
const BYPASSED_FRAMES: usize = 32;

pub(crate) struct PluginEffect {
    /// Only empty while being dropped.
    plugin: Option<Box<dyn Plugin>>,
    graveyard: Graveyard,
    /// Empty for instances without a window, such as those made for export.
    changes: Option<Consumer<Change>>,
    /// The plugin works on buffers of its own, allocated in advance.
    buffers: Vec<Vec<f32>>,
    /// The same for the key (sidechain) signal.
    key: Vec<Vec<f32>>,
    sample_rate: u32,
    /// Shared with the host, as plugins can change their delay while running.
    latency: Arc<AtomicUsize>,
}

impl PluginEffect {
    /// `plugin` must be prepared for stereo blocks of [`MAX_BLOCK`] samples.
    pub fn new(plugin: Box<dyn Plugin>, sample_rate: u32, graveyard: Graveyard) -> Self {
        let latency = Arc::new(AtomicUsize::new(plugin.latency()));
        PluginEffect {
            plugin: Some(plugin),
            graveyard,
            changes: None,
            buffers: vec![vec![0.0; MAX_BLOCK]; 2],
            key: vec![vec![0.0; MAX_BLOCK]; 2],
            sample_rate,
            latency,
        }
    }

    pub fn latency(&self) -> Arc<AtomicUsize> {
        self.latency.clone()
    }

    /// Where the instance gets the changes made in its window from.
    pub fn take_changes_from(&mut self, changes: Consumer<Change>) {
        self.changes = Some(changes);
    }

    /// Hands waiting changes to the plugin, which takes them in with the next
    /// block. Says whether there were any.
    fn hand_over_changes(&mut self) -> bool {
        let (Some(plugin), Some(changes)) = (&mut self.plugin, &mut self.changes) else { return false };
        let settings = plugin.info().params;
        let mut any = false;
        for _ in 0..CHANGES_PER_BLOCK {
            let Ok(change) = changes.pop() else { break };
            if let Some(setting) = settings.get(change.index as usize) {
                any |= plugin.set_param(setting.id, change.value);
            }
        }
        any
    }
}

impl Effect for PluginEffect {
    /// A plugin keeps its own settings.
    fn set_params(&mut self, _values: &[f32], _tempo_bpm: f64) {}

    fn set_transport(&mut self, transport: &Transport) {
        let Some(plugin) = &mut self.plugin else { return };
        let bar = f64::from(transport.numerator) * 4.0 / f64::from(transport.denominator.max(1));
        plugin.set_transport(&soundcraft_dsp::Transport {
            playing: transport.playing,
            recording: transport.recording,
            tempo: transport.tempo_bpm,
            numerator: transport.numerator,
            denominator: transport.denominator,
            samples: transport.sample,
            seconds: transport.sample as f64 / f64::from(self.sample_rate),
            quarters: transport.quarters,
            bar_start: transport.bar_start_quarters,
            bar: if bar > 0.0 { (transport.bar_start_quarters / bar).round() as i64 } else { 0 },
        });
    }

    fn idle_bypassed(&mut self) {
        if !self.hand_over_changes() {
            return;
        }
        let Some(plugin) = &mut self.plugin else { return };
        for buffer in &mut self.buffers {
            buffer[..BYPASSED_FRAMES].fill(0.0);
        }
        plugin.process(&mut self.buffers, BYPASSED_FRAMES);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.run(left, right, None);
    }

    fn restart(&mut self) {
        if let Some(plugin) = &mut self.plugin {
            plugin.reset();
        }
    }

    fn process_keyed(&mut self, left: &mut [f32], right: &mut [f32], key_left: &[f32], key_right: &[f32]) {
        self.run(left, right, Some((key_left, key_right)));
    }

    fn note(&mut self, offset: usize, pitch: u8, velocity: u8) {
        let Some(plugin) = &mut self.plugin else { return };
        if velocity == 0 { plugin.note_off(offset, pitch) } else { plugin.note_on(offset, pitch, velocity) }
    }

    fn notes_off(&mut self) {
        if let Some(plugin) = &mut self.plugin {
            plugin.all_notes_off();
        }
    }

    fn tail_seconds(&self) -> f64 {
        let samples = self.plugin.as_ref().map_or(0, |p| p.tail_samples());
        // The largest value is how VST3 says "forever".
        if samples >= u32::MAX as usize {
            return ENDLESS_TAIL_SECONDS;
        }
        (samples as f64 / f64::from(self.sample_rate.max(1))).max(MIN_TAIL_SECONDS)
    }
}

impl PluginEffect {
    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        self.hand_over_changes();
        let Some(plugin) = &mut self.plugin else { return };
        let mut done = 0;
        for (left, right) in left.chunks_mut(MAX_BLOCK).zip(right.chunks_mut(MAX_BLOCK)) {
            let frames = left.len().min(right.len());
            self.buffers[0][..frames].copy_from_slice(&left[..frames]);
            self.buffers[1][..frames].copy_from_slice(&right[..frames]);
            match key {
                Some((key_left, key_right)) => {
                    for (buffer, from) in self.key.iter_mut().zip([key_left, key_right]) {
                        let from = from.get(done..done + frames).unwrap_or(&[]);
                        buffer[..from.len()].copy_from_slice(from);
                        buffer[from.len()..frames].fill(0.0);
                    }
                    plugin.process_with_sidechain(&mut self.buffers, &self.key, frames);
                }
                None => plugin.process(&mut self.buffers, frames),
            }
            done += frames;
            // A plugin's bad value must not get into the effects after it.
            for (out, buffer) in [left, right].into_iter().zip(&self.buffers) {
                for (o, &s) in out.iter_mut().zip(buffer) {
                    *o = if s.is_finite() { s } else { 0.0 };
                }
            }
        }
        self.latency.store(plugin.latency(), Relaxed);
    }
}

impl Drop for PluginEffect {
    fn drop(&mut self) {
        let Some(plugin) = self.plugin.take() else { return };
        // This can be the audio or an export thread; the host destroys it.
        if let Err(unsent) = self.graveyard.send(plugin) {
            // The host is gone, so the program is ending. Destroying a plugin
            // on the wrong thread can crash it; leaving it cannot.
            std::mem::forget(unsent.0);
        }
    }
}
