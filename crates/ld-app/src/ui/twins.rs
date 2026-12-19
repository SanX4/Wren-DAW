//! Keeping copies of one plugin in step.
//!
//! Some plugins carry what they have heard with them: a pitch shifter, such as
//! an amp sim's Transpose, is in a different place in its cycle in a copy loaded
//! a moment later. Two such copies fed one guitar and panned apart then sound as
//! if the guitar were moving around the head. So when a plugin is there more
//! than once, the copies are restarted together after one is added or switched
//! back on, or its window is closed.

use super::App;
use ld_core::{FxId, FxSlot};
use ld_vst::{PluginStatus, is_plugin};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Twins {
    /// The copies that were running at the last look, and those of them with a
    /// window open.
    running: Vec<FxId>,
    open: Vec<FxId>,
    /// A restart is owed, once nothing is playing or recording.
    due: bool,
}

impl Twins {
    /// Looks at the copies now running, of every plugin that is there more than
    /// once, and gives those to restart, if it is time to. `busy` is while
    /// something plays or records, which a restart would interrupt.
    fn look(&mut self, running: Vec<FxId>, open: Vec<FxId>, busy: bool) -> Option<Vec<FxId>> {
        let changed = running != self.running;
        let closed = self.open.iter().any(|id| running.contains(id) && !open.contains(id));
        self.due |= changed || closed;
        (self.running, self.open) = (running, open);
        // One copy alone has nothing to be in step with.
        self.due &= !self.running.is_empty();
        (self.due && !busy).then(|| {
            self.due = false;
            self.running.clone()
        })
    }
}

impl App {
    pub(super) fn keep_twins_in_step(&mut self) {
        let project = &self.session.project;
        let slots = project.tracks.iter().flat_map(|t| &t.fx).chain(&project.master.fx);
        let mut kinds: BTreeMap<&str, Vec<(FxId, bool)>> = BTreeMap::new();
        for slot in slots.filter(|s: &&FxSlot| !s.bypass && is_plugin(&s.kind)) {
            if let PluginStatus::Running { window_open, .. } = self.plugins.status(slot) {
                kinds.entry(&slot.kind).or_default().push((slot.id, window_open));
            }
        }
        let copies = kinds.values().filter(|c| c.len() > 1).flatten();
        // Sorted, so that moving a track about is not taken for a new copy.
        let mut running: Vec<FxId> = copies.clone().map(|c| c.0).collect();
        running.sort_unstable();
        let open = copies.filter(|c| c.1).map(|c| c.0).collect();
        let busy = self.playing || self.recording_from.is_some() || self.practice_state().running;
        if let Some(ids) = self.twins.look(running, open, busy) {
            if let Some(controller) = &mut self.audio.controller {
                controller.restart_effects(&ids);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(numbers: &[u64]) -> Vec<FxId> {
        numbers.iter().map(|&n| FxId(n)).collect()
    }

    #[test]
    fn copies_are_restarted_when_one_joins_or_its_window_closes() {
        let mut twins = Twins::default();
        assert_eq!(twins.look(ids(&[]), ids(&[]), false), None, "no plugin twice");
        assert_eq!(twins.look(ids(&[1, 2]), ids(&[]), false), Some(ids(&[1, 2])), "a second copy was added");
        assert_eq!(twins.look(ids(&[1, 2]), ids(&[]), false), None, "nothing new");
        assert_eq!(twins.look(ids(&[1, 2]), ids(&[2]), false), None, "a window opened");
        assert_eq!(twins.look(ids(&[1, 2]), ids(&[]), false), Some(ids(&[1, 2])), "and closed");
        assert_eq!(twins.look(ids(&[]), ids(&[]), false), None, "one copy went");
    }

    #[test]
    fn a_restart_waits_until_nothing_plays_or_records() {
        let mut twins = Twins::default();
        assert_eq!(twins.look(ids(&[1, 2]), ids(&[]), true), None);
        assert_eq!(twins.look(ids(&[1, 2]), ids(&[]), true), None);
        assert_eq!(twins.look(ids(&[1, 2]), ids(&[]), false), Some(ids(&[1, 2])));
        assert_eq!(twins.look(ids(&[1, 2]), ids(&[]), false), None);
    }
}
