//! VST3 and CLAP plugins.
//!
//! The binary interfaces (loading plugin files, talking to them, their windows)
//! come from SoundCraft's two host crates in `vendor/soundcraft`. Both give a
//! plugin as the same `soundcraft_dsp::Plugin`, so almost everything here works
//! the same for either format. This crate fits them to Wren:
//!
//! * [`scan`] finds the installed plugins. Each file is opened in a separate
//!   process, so one that crashes or hangs cannot take the editor with it.
//! * [`PluginHost`] creates instances for the engine, keeps their settings in
//!   the project, and shows their windows.
//! * [`remote`] runs each instance in a helper process of its own, so that
//!   one that crashes or freezes goes quiet instead of closing Wren.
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
#[cfg(windows)]
mod front;
mod host;
#[cfg(windows)]
pub mod remote;
pub mod scan;

pub use host::{CopyMark, Offline, OfflineReady, OfflineStart, PluginHost, PluginStatus, Polled, UserChange};
/// A plugin setting as the plugin describes it, for lanes that change it.
pub use soundcraft_dsp::{ParamInfo, Taper, Unit};

/// Every VST3 effect's [`ld_core::FxSlot::kind`] starts with this, followed by
/// the plugin's 32-digit class id.
pub const KIND_PREFIX: &str = soundcraft_vst3_host::ID_PREFIX;
/// Every CLAP effect's kind starts with this, followed by the plugin's id.
pub const CLAP_PREFIX: &str = soundcraft_clap_host::ID_PREFIX;

pub fn is_vst3(kind: &str) -> bool {
    kind.starts_with(KIND_PREFIX)
}

pub fn is_clap(kind: &str) -> bool {
    kind.starts_with(CLAP_PREFIX)
}

/// Whether a kind names a plugin of either format.
pub fn is_plugin(kind: &str) -> bool {
    is_vst3(kind) || is_clap(kind)
}

/// Runs as a scanner or a plugin's helper process if the program's arguments
/// (without the program itself) ask for one. Gives the exit code, or `None`
/// for an ordinary start.
pub fn run_child_if_asked(args: impl Iterator<Item = std::ffi::OsString>) -> Option<i32> {
    let args: Vec<std::ffi::OsString> = args.collect();
    #[cfg(windows)]
    if let Some(code) = remote::run_child_if_asked(args.clone().into_iter()) {
        return Some(code);
    }
    scan::run_child_if_asked(args.into_iter())
}

/// "VST3" or "CLAP", for showing beside a plugin's name.
pub fn format_name(kind: &str) -> &'static str {
    if is_clap(kind) { "CLAP" } else { "VST3" }
}
