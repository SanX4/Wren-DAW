//! The Wren project model.
//!
//! This crate has no audio, UI or platform code. Everything the user can edit
//! lives here, so editing rules, undo and file persistence are testable on
//! their own. Times are in **seconds**, which keeps projects independent of the
//! audio device's sample rate.

mod blob;
pub mod edit;
pub mod history;
pub mod model;
pub mod persist;
pub mod time;

pub use blob::Blob;
pub use history::History;
pub use model::*;
