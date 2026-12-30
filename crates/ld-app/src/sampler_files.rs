//! A sampler's files: one on every key, as it has always been, or several,
//! each with the keys and velocities that play it and a loop if it has one
//! (`FxSlot::zones`). A sampler is given zones only when it needs them, so
//! that one with a single file is saved as before.

use crate::session::Session;
use ld_core::{FxId, SampleZone};
use std::path::PathBuf;

/// What a sampler with one file plays it on.
pub const EVERY_KEY: (u8, u8) = (0, 127);
pub const EVERY_VELOCITY: (u8, u8) = (1, 127);

impl Session {
    /// The sampler `fx`'s files with their keys: its zones, or its one file
    /// on every key from its Root note.
    pub fn sampler_files(&self, fx: FxId) -> Vec<SampleZone> {
        let Some(slot) = self.project.fx_slot(fx) else { return Vec::new() };
        if !slot.zones.is_empty() {
            return slot.zones.clone();
        }
        let root = slot.params.get("root").map_or(60, |r| r.round().clamp(0.0, 127.0) as u8);
        slot.sample
            .map(|media| SampleZone { media, root, keys: EVERY_KEY, velocities: EVERY_VELOCITY, looped: None })
            .into_iter()
            .collect()
    }

    /// Gives the sampler `fx` these files. One that plays on every key with
    /// no loop goes back to being its one file.
    pub fn set_sampler_files(&mut self, fx: FxId, mut zones: Vec<SampleZone>) {
        let Some(slot) = self.project.fx_slot_mut(fx) else { return };
        let plain = zones.len() == 1
            && zones[0].keys == EVERY_KEY
            && zones[0].velocities == EVERY_VELOCITY
            && zones[0].looped.is_none();
        if plain {
            let one = zones.remove(0);
            slot.params.insert("root".into(), f32::from(one.root));
            slot.sample = Some(one.media);
            slot.zones.clear();
        } else {
            slot.sample = None;
            slot.zones = zones;
        }
    }

    /// Adds the file at `path` to the sampler `fx`, on every key from C4, or
    /// makes it its one file if it has none. False if there is no such
    /// sampler any more.
    pub fn add_sample_file(&mut self, fx: FxId, path: PathBuf, duration: f64, channels: u16, sample_rate: u32) -> bool {
        let files = self.sampler_files(fx);
        if files.is_empty() {
            return self.set_sample(fx, path, duration, channels, sample_rate);
        }
        self.begin("Add sampler file");
        let media = self.project.add_media(path, duration, channels, sample_rate);
        let mut zones = files;
        zones.push(SampleZone { media, root: 60, keys: EVERY_KEY, velocities: EVERY_VELOCITY, looped: None });
        // Two files on every key: they stay zones, as both play.
        if let Some(slot) = self.project.fx_slot_mut(fx) {
            slot.sample = None;
            slot.zones = zones;
        }
        self.checkpoint();
        true
    }
}
