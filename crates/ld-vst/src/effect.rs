//! A plugin instance in the shape the engine runs.

use ld_core::Control;
use ld_dsp::{Effect, Transport};
use ld_engine::MAX_BLOCK;
use rtrb::Consumer;
use soundcraft_dsp::Plugin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::Sender;

/// Shortest tail given to a plugin on export. Many report none although they
/// ring on, and silence at the end of a render is cut off anyway.
const MIN_TAIL_SECONDS: f64 = 2.0;
/// Used for a plugin that says its tail never ends.
const ENDLESS_TAIL_SECONDS: f64 = 10.0;
/// The longest tail a plugin is given, whatever it reports.
const LONGEST_TAIL_SECONDS: f64 = 30.0;

/// Where instances go to be destroyed: back to the main thread.
pub(crate) type Graveyard = Sender<Box<dyn Plugin>>;

/// Something the host hands to the half of the plugin that makes the sound.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Change {
    /// A setting changed in the plugin's window. VST3 leaves carrying it there
    /// to the host. `index` is the position in the plugin's list of settings.
    Setting { index: u32, value: f32 },
    /// The sidechain input is switched on or off.
    Sidechain(bool),
}

/// Changes handed to the plugin at once. Any more wait for the next block.
const CHANGES_PER_BLOCK: usize = 64;
/// The silent block that a bypassed plugin gets to take changes in with.
const BYPASSED_FRAMES: usize = 32;
/// The controls let go again when every note is: those that change how notes
/// sound while they are held.
const LET_GO: [u8; 5] = [
    ld_core::midi::SUSTAIN_PEDAL,
    ld_core::midi::PITCH_BEND,
    ld_core::midi::MOD_WHEEL,
    ld_core::midi::EXPRESSION,
    ld_core::midi::CHANNEL_PRESSURE,
];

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
    /// Which of [`LET_GO`] the plugin was last given off their rest.
    moved: [bool; LET_GO.len()],
    /// Set once the plugin has asked to be restarted.
    restart: Arc<AtomicBool>,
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
            moved: [false; LET_GO.len()],
            restart: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Set when the plugin has asked to be restarted; the host clears it by
    /// making the plugin again.
    pub fn restart_asked(&self) -> Arc<AtomicBool> {
        self.restart.clone()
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
            match change {
                Change::Setting { index, value } => {
                    if let Some(setting) = settings.get(index as usize) {
                        any |= plugin.set_param(setting.id, value);
                    }
                }
                Change::Sidechain(on) => {
                    // Switches the plugin off and on again, as a restart does.
                    // One that refuses may be left off, which is silence, so it
                    // is made again.
                    if !plugin.switch_sidechain(on) {
                        self.restart.store(true, Relaxed);
                    }
                    any = true;
                }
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

    /// Automation is given to the plugin as a point at its place in the block,
    /// not as a change of its settings: the host does not hear of it.
    fn automate(&mut self, offset: usize, setting: usize, height: f32) {
        let Some(plugin) = &mut self.plugin else { return };
        if let Some(info) = plugin.info().params.get(setting) {
            plugin.set_param_at(offset, setting, info.from_normalized(height));
        }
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

    fn midi(&mut self, offset: usize, message: [u8; 3]) {
        let Some(plugin) = &mut self.plugin else { return };
        if let Some(control) = Control::from_message(message, 0.0)
            && let Some(i) = LET_GO.iter().position(|&n| n == control.number)
        {
            self.moved[i] = Control::rest(control.number) != Some(control.value);
        }
        plugin.midi(offset, message);
    }

    fn notes_off(&mut self) {
        let Some(plugin) = &mut self.plugin else { return };
        plugin.all_notes_off();
        for (moved, number) in self.moved.iter_mut().zip(LET_GO) {
            if std::mem::take(moved)
                && let Some(value) = Control::rest(number)
            {
                plugin.midi(0, Control { time: 0.0, number, value }.message());
            }
        }
    }

    fn tail_seconds(&self) -> f64 {
        let samples = self.plugin.as_ref().map_or(0, |p| p.tail_samples());
        // The largest value is how VST3 says "forever", and CLAP too, though
        // some use the largest `i32`.
        if samples >= i32::MAX as usize {
            return ENDLESS_TAIL_SECONDS;
        }
        // An export cuts the silence at its end, so the minimum costs nothing.
        (samples as f64 / f64::from(self.sample_rate.max(1))).clamp(MIN_TAIL_SECONDS, LONGEST_TAIL_SECONDS)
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
        if plugin.restart_requested() {
            self.restart.store(true, Relaxed);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use soundcraft_dsp::{Category, PluginInfo};
    use std::sync::Mutex;

    /// A plugin that only writes down the MIDI it is given.
    struct Listens(Arc<Mutex<Vec<String>>>);

    impl Plugin for Listens {
        fn info(&self) -> &'static PluginInfo {
            static INFO: PluginInfo = PluginInfo {
                id: "listens",
                name: "Listens",
                short_name: "Listens",
                category: Category::Instrument,
                params: &[],
                is_instrument: true,
                audiosuite: false,
            };
            &INFO
        }
        fn prepare(&mut self, _: f32, _: usize, _: usize) {}
        fn reset(&mut self) {}
        fn set_param(&mut self, _: &str, _: f32) -> bool {
            false
        }
        fn param(&self, _: &str) -> Option<f32> {
            None
        }
        fn process(&mut self, _: &mut [Vec<f32>], _: usize) {}
        fn midi(&mut self, _: usize, message: [u8; 3]) {
            self.0.lock().unwrap().push(format!("{message:?}"));
        }
        fn all_notes_off(&mut self) {
            self.0.lock().unwrap().push("off".into());
        }
    }

    #[test]
    fn stopping_lifts_the_pedal_a_plugin_was_given() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (graveyard, _keep) = std::sync::mpsc::channel();
        let mut effect = PluginEffect::new(Box::new(Listens(heard.clone())), 48_000, graveyard);
        let taken = || std::mem::take(&mut *heard.lock().unwrap());

        effect.notes_off();
        assert_eq!(taken(), ["off"], "nothing to lift");

        effect.midi(0, [0xB0, 64, 127]);
        effect.midi(3, [0xE0, 0, 100]);
        effect.midi(5, [0xB0, 7, 20]);
        effect.midi(6, [0xD0, 90, 0]);
        effect.midi(7, [0xC0, 4, 0]);
        taken();
        effect.notes_off();
        // Volume and the program stay where the song put them; what is held is let go.
        assert_eq!(taken(), ["off", "[176, 64, 0]", "[224, 0, 64]", "[208, 0, 0]"]);
    }

    /// A plugin with a tail to report, and no sidechain it could switch.
    struct Rings {
        samples: usize,
    }

    impl Plugin for Rings {
        fn info(&self) -> &'static PluginInfo {
            static INFO: PluginInfo = PluginInfo {
                id: "rings",
                name: "Rings",
                short_name: "Rings",
                category: Category::Reverb,
                params: &[],
                is_instrument: false,
                audiosuite: false,
            };
            &INFO
        }
        fn prepare(&mut self, _: f32, _: usize, _: usize) {}
        fn reset(&mut self) {}
        fn set_param(&mut self, _: &str, _: f32) -> bool {
            false
        }
        fn param(&self, _: &str) -> Option<f32> {
            None
        }
        fn process(&mut self, _: &mut [Vec<f32>], _: usize) {}
        fn tail_samples(&self) -> usize {
            self.samples
        }
    }

    fn tail_of(samples: usize) -> f64 {
        let (graveyard, _keep) = std::sync::mpsc::channel();
        PluginEffect::new(Box::new(Rings { samples }), 48_000, graveyard).tail_seconds()
    }

    #[test]
    fn a_plugin_that_refuses_the_sidechain_switch_is_made_again() {
        let (graveyard, _keep) = std::sync::mpsc::channel();
        let mut effect = PluginEffect::new(Box::new(Rings { samples: 0 }), 48_000, graveyard);
        let (mut changes, incoming) = rtrb::RingBuffer::new(4);
        effect.take_changes_from(incoming);
        let asked = effect.restart_asked();
        changes.push(Change::Sidechain(true)).unwrap();
        effect.process(&mut [0.0; 64], &mut [0.0; 64]);
        assert!(asked.load(Relaxed), "it may be left switched off, which would be silence");
    }

    #[test]
    fn a_plugin_gets_the_tail_it_reports_and_never_less_than_the_minimum() {
        assert_eq!(tail_of(5 * 48_000), 5.0);
        // Many say none, or a short one, although they ring on.
        assert_eq!(tail_of(0), 2.0);
        assert_eq!(tail_of(24_000), 2.0);
        // A limit: a very long tail is cut, and one that never ends gets ten seconds.
        assert_eq!(tail_of(90 * 48_000), 30.0);
        assert_eq!(tail_of(u32::MAX as usize), 10.0);
        assert_eq!(tail_of(i32::MAX as usize), 10.0);
    }
}
