//! Keeping copies of one plugin in step.
//!
//! Some plugins carry what they have heard with them: a pitch shifter, such as
//! an amp sim's Transpose, is in a different place in its cycle in a copy loaded
//! a moment later. Two such copies fed one guitar and panned apart then sound as
//! if the guitar were moving around the head. So when a plugin is there more
//! than once, the copies are restarted together after one is added or switched
//! back on, its window is closed, its settings are changed outside it, or it
//! misses audio. Nothing is restarted while something plays or records; what
//! was owed by then is done the moment it stops.

use super::App;
use ld_core::{FxId, FxSlot};
use ld_vst::{CopyMark, PluginStatus, is_plugin};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// How long after a restart before a copy that fell out of step again brings
/// another, so that one that keeps missing audio is not restarted without end.
const AGAIN_AFTER: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Twins {
    /// The copies that were running at the last look, with what had happened to
    /// each, and those of them with a window open.
    running: Vec<(FxId, CopyMark)>,
    open: Vec<FxId>,
    /// A restart is owed, once nothing is playing or recording.
    due: bool,
    /// One is owed for a copy that changed or missed audio while nothing played.
    adrift: bool,
    /// One is owed for a copy that did so while something played or recorded.
    /// It is made when that stops, without waiting.
    adrift_playing: bool,
    restarted: Option<Instant>,
}

impl Twins {
    /// Looks at the copies now running, of every plugin that is there more than
    /// once, and gives those to restart, if it is time to. `busy` is while
    /// something plays or records, which a restart would interrupt.
    fn look(&mut self, running: Vec<(FxId, CopyMark)>, open: Vec<FxId>, busy: bool, now: Instant) -> Option<Vec<FxId>> {
        let ids = |copies: &[(FxId, CopyMark)]| copies.iter().map(|c| c.0).collect::<Vec<_>>();
        let changed = ids(&running) != ids(&self.running);
        let closed = self.open.iter().any(|id| running.iter().any(|c| c.0 == *id) && !open.contains(id));
        // A change counts once the plugin has settled after it, which is not
        // while a knob is held, so one made in a window that is still open
        // counts too.
        let adrift = running.iter().any(|&(id, mark)| {
            self.running.iter().any(|&(was, before)| was == id && (mark.missed != before.missed || mark.changes != before.changes))
        });
        self.due |= changed || closed;
        if busy {
            self.adrift_playing |= adrift;
        } else {
            self.adrift |= adrift;
        }
        (self.running, self.open) = (running, open);
        // One copy alone has nothing to be in step with.
        if self.running.is_empty() {
            (self.due, self.adrift, self.adrift_playing) = (false, false, false);
        }
        // Copies that fell out of step again and again while nothing plays, such
        // as one that keeps missing audio, are not restarted without end.
        let rested = self.restarted.is_none_or(|at| now.saturating_duration_since(at) >= AGAIN_AFTER);
        ((self.due || self.adrift_playing || (self.adrift && rested)) && !busy).then(|| {
            (self.due, self.adrift, self.adrift_playing) = (false, false, false);
            self.restarted = Some(now);
            ids(&self.running)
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
        let mut running: Vec<(FxId, CopyMark)> = copies.clone().map(|c| (c.0, self.plugins.copy_mark(c.0))).collect();
        running.sort_unstable_by_key(|c| c.0);
        let open = copies.filter(|c| c.1).map(|c| c.0).collect();
        let busy = self.playing || self.recording_from.is_some() || self.practice_state().running;
        if let Some(ids) = self.twins.look(running, open, busy, Instant::now()) {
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

    fn copies(numbers: &[u64]) -> Vec<(FxId, CopyMark)> {
        numbers.iter().map(|&n| (FxId(n), CopyMark::default())).collect()
    }

    #[test]
    fn copies_are_restarted_when_one_joins_or_its_window_closes() {
        let (mut twins, now) = (Twins::default(), Instant::now());
        assert_eq!(twins.look(copies(&[]), ids(&[]), false, now), None, "no plugin twice");
        assert_eq!(twins.look(copies(&[1, 2]), ids(&[]), false, now), Some(ids(&[1, 2])), "a second copy was added");
        assert_eq!(twins.look(copies(&[1, 2]), ids(&[]), false, now), None, "nothing new");
        assert_eq!(twins.look(copies(&[1, 2]), ids(&[2]), false, now), None, "a window opened");
        assert_eq!(twins.look(copies(&[1, 2]), ids(&[]), false, now), Some(ids(&[1, 2])), "and closed");
        assert_eq!(twins.look(copies(&[]), ids(&[]), false, now), None, "one copy went");
    }

    #[test]
    fn a_restart_waits_until_nothing_plays_or_records() {
        let (mut twins, now) = (Twins::default(), Instant::now());
        assert_eq!(twins.look(copies(&[1, 2]), ids(&[]), true, now), None);
        assert_eq!(twins.look(copies(&[1, 2]), ids(&[]), true, now), None);
        assert_eq!(twins.look(copies(&[1, 2]), ids(&[]), false, now), Some(ids(&[1, 2])));
        assert_eq!(twins.look(copies(&[1, 2]), ids(&[]), false, now), None);
    }

    #[test]
    fn a_copy_that_missed_audio_or_was_changed_is_restarted_with_its_twins() {
        let (mut twins, start) = (Twins::default(), Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        let marked = |missed, changes| vec![(FxId(1), CopyMark { missed, changes }), copies(&[2])[0]];
        assert_eq!(twins.look(marked(0, 0), ids(&[]), false, at(0)), Some(ids(&[1, 2])));

        assert_eq!(twins.look(marked(3, 0), ids(&[]), false, at(1)), None, "not so soon after the last one");
        assert_eq!(twins.look(marked(3, 0), ids(&[]), false, at(11)), Some(ids(&[1, 2])), "it missed audio");
        assert_eq!(twins.look(marked(3, 0), ids(&[]), false, at(30)), None);

        assert_eq!(twins.look(marked(3, 1), ids(&[1]), false, at(40)), Some(ids(&[1, 2])), "changed in its window, still open");
        assert_eq!(twins.look(marked(3, 1), ids(&[]), false, at(41)), Some(ids(&[1, 2])), "and then closed");
        assert_eq!(twins.look(marked(3, 2), ids(&[]), false, at(60)), Some(ids(&[1, 2])), "changed by undo");

        assert_eq!(twins.look(marked(4, 2), ids(&[]), true, at(80)), None, "not while playing");
        assert_eq!(twins.look(marked(4, 2), ids(&[]), false, at(81)), Some(ids(&[1, 2])));
    }

    #[test]
    fn what_went_wrong_while_playing_is_put_right_as_soon_as_it_stops() {
        let (mut twins, start) = (Twins::default(), Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        let marked = |missed, changes| vec![(FxId(1), CopyMark { missed, changes }), copies(&[2])[0]];
        assert_eq!(twins.look(marked(0, 0), ids(&[]), false, at(0)), Some(ids(&[1, 2])));
        // Playing a second later: it misses audio and a knob is turned in the open window.
        assert_eq!(twins.look(marked(5, 0), ids(&[1]), true, at(1)), None, "not while playing");
        assert_eq!(twins.look(marked(5, 1), ids(&[1]), true, at(2)), None, "still playing, window open");
        // Stopped two seconds after the last restart: no ten-second wait.
        assert_eq!(twins.look(marked(5, 1), ids(&[1]), false, at(3)), Some(ids(&[1, 2])));
        assert_eq!(twins.look(marked(5, 1), ids(&[1]), false, at(4)), None, "once");
        // A copy that falls behind while nothing plays still waits before another restart.
        assert_eq!(twins.look(marked(9, 1), ids(&[1]), false, at(5)), None);
        assert_eq!(twins.look(marked(9, 1), ids(&[1]), false, at(14)), Some(ids(&[1, 2])));
    }
}
