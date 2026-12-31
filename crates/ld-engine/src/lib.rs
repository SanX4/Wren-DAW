//! The audio engine.
//!
//! The UI thread owns the project. After a change, [`Controller::update`]
//! compiles it into an immutable mix graph and passes it to the [`Processor`],
//! which runs on the audio thread. The two communicate only through lock-free
//! queues and atomics.
//!
//! Rules for code reachable from [`Processor::process`]: no allocation, no
//! freeing, no locks, no I/O. `tests/realtime.rs` checks the first two.
//!
//! Playback and export share the same processing path ([`render::render`]), so
//! an export sounds like what was heard.

mod beats;
pub mod calibrate;
mod controller;
pub mod device;
#[cfg(windows)]
mod exclusive;
mod external;
mod follow;
mod graph;
mod library;
mod meter;
mod plugin_auto;
pub mod midi_in;
pub mod practice;
mod processor;
pub mod record;
pub mod render;
mod shared;
mod stream;

pub use controller::{Controller, LiveOptions, engine};
pub use plugin_auto::PLUGIN_GRID;
pub use external::{EffectProvider, NoPlugins, Supplied};
pub use library::{LoadedMedia, MediaLibrary, StretchKey};
pub use meter::Meter;
pub use practice::{PracticeSettings, PracticeState};
pub use processor::{MAX_BLOCK, MAX_MIDI_INPUTS, MidiFeed, MonitorFeed, Processor, RecordedMidi};
pub use shared::Shared;
