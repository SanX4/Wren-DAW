//! VST3 plugins.
//!
//! The binary interface (loading plugin files, talking to them, their windows)
//! comes from SoundCraft's host crate in `vendor/soundcraft`. This crate fits it
//! to Wren:
//!
//! * [`scan`] finds the installed plugins. Each file is opened in a separate
//!   process, so one that crashes or hangs cannot take the editor with it.
//! * [`PluginHost`] creates instances for the engine, keeps their settings in
//!   the project, and shows their windows.
//!
//! **Threads.** Plugins expect to be created, edited and destroyed on one
//! thread, the main thread; only audio processing happens elsewhere. A
//! [`PluginHost`] must live on the main thread. An instance that the engine
//! lets go of on another thread (an audio device closing, an export finishing)
//! is sent back to the host and destroyed there.
//!
//! The rest of the program knows plugins only through [`ld_engine::EffectProvider`]
//! and [`ld_dsp::Effect`], so another plugin format can be added beside this one.

mod effect;
mod host;
pub mod scan;

pub use host::{Offline, PluginHost, PluginStatus, Polled, UserChange};

/// Every VST3 effect's [`ld_core::FxSlot::kind`] starts with this, followed by
/// the plugin's 32-digit class id.
pub const KIND_PREFIX: &str = soundcraft_vst3_host::ID_PREFIX;

pub fn is_vst3(kind: &str) -> bool {
    kind.starts_with(KIND_PREFIX)
}
