//! Effects that come from outside the engine, such as hosted plugins. The engine
//! only sees [`ld_dsp::Effect`]; where an instance comes from is up to the
//! [`EffectProvider`].

use ld_core::FxSlot;
use ld_dsp::Effect;

/// What a provider gives the engine for one effect slot.
pub struct Supplied {
    /// Identifies the instance. Numbers are never reused, so a new instance in
    /// the same slot (another project, another sample rate) is told apart.
    pub instance: u64,
    /// The new instance, or `None` if the engine already runs it.
    pub effect: Option<Box<dyn Effect>>,
    /// Samples by which the instance delays audio.
    pub latency: usize,
}

/// Supplies the plugins a project names. It is called on the thread that
/// compiles the project, never on the audio thread.
pub trait EffectProvider {
    /// `None` if the slot's plugin is not available. `running` tells whether the
    /// engine already runs a given instance in this slot.
    fn supply(&mut self, slot: &FxSlot, sample_rate: u32, running: &dyn Fn(u64) -> bool) -> Option<Supplied>;

    /// Called before each round of `supply` calls with every plugin slot of the
    /// project, so that the ones that are new can be started side by side
    /// instead of one after the other.
    fn prefetch(&mut self, _slots: &[&FxSlot], _sample_rate: u32) {}

    /// The ids of the settings of the plugin in `slot`, in the plugin's
    /// order, for lanes that change them. Asked after `supply`; empty if the
    /// plugin is not available.
    fn settings(&mut self, _slot: &FxSlot) -> Vec<&'static str> {
        Vec::new()
    }
}

/// For when no plugins can be loaded. Their slots pass audio through.
pub struct NoPlugins;

impl EffectProvider for NoPlugins {
    fn supply(&mut self, _slot: &FxSlot, _sample_rate: u32, _running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        None
    }
}
