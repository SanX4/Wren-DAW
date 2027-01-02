//! The Wren project model.
//!
//! This crate has no audio, UI or platform code. Everything the user can edit
//! lives here, so editing rules, undo and file persistence are testable on
//! their own. Times are in **seconds**, which keeps projects independent of the
//! audio device's sample rate.

pub mod automation;
mod auto_edit;
mod blob;
pub mod edit;
pub mod files;
pub mod fingerprint;
pub mod folders;
pub mod meter;
pub mod midi;
pub mod midi_takes;
pub mod history;
pub mod home;
pub mod model;
pub mod pack;
pub mod persist;
pub mod several;
mod shift;
pub mod song;
pub mod follow_tempo;
pub mod stretch_markers;
pub mod takes;
mod take_edit;
mod crossfade;
mod keys;
mod plugin_auto;
pub mod tempo;
pub mod time;

pub use auto_edit::Carried;
pub use automation::{AutoPoint, AutoTarget, Envelope, bent, db_to_fader, fader_to_db, lane_to_pan, pan_to_lane};
pub use blob::Blob;
pub use history::History;
pub use keys::{KeyFrom, KeyOptions};
pub use stretch_markers::StretchMarker;
pub use meter::{Meter, MeterMap, SignatureChange};
pub use tempo::{TempoChange, TempoMap};
pub use midi::{Control, Note, note_name};
pub use model::*;
pub use several::Balances;
pub use takes::{COMP_CROSSFADE, Pass, lap_of, lap_passes, loop_passes, punch_pass};
