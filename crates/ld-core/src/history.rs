//! Undo and redo.
//!
//! The history stores whole-project snapshots. A project holds no sample data,
//! so a snapshot is small, and every edit is undoable without the edit code
//! having to describe how to reverse itself.
//!
//! Plugin settings are the exception. A step only turns them back for the
//! plugins it is recorded as having changed, so that undoing something else
//! leaves every plugin's knobs where they are.

use crate::model::{FxId, Project};

const DEFAULT_LIMIT: usize = 200;

struct Entry {
    label: String,
    project: Project,
    /// Effects whose plugin settings this step changed.
    settings: Vec<FxId>,
}

pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    pending: Option<Entry>,
    limit: usize,
}

impl Default for History {
    fn default() -> Self {
        Self::with_limit(DEFAULT_LIMIT)
    }
}

impl History {
    pub fn with_limit(limit: usize) -> Self {
        Self { undo: Vec::new(), redo: Vec::new(), pending: None, limit: limit.max(1) }
    }

    /// Remembers the state before an edit. A gesture such as a drag calls this
    /// once when it starts; further calls before `commit` are ignored.
    pub fn begin(&mut self, label: &str, current: &Project) {
        if self.pending.is_none() {
            self.pending = Some(Entry { label: label.to_string(), project: current.clone(), settings: Vec::new() });
        }
    }

    /// Says that the open edit includes changes to these plugins' settings.
    pub fn changes_settings(&mut self, slots: &[FxId]) {
        if let Some(entry) = &mut self.pending {
            entry.settings.extend_from_slice(slots);
        }
    }

    /// The effects whose plugin settings [`History::undo`] would turn back.
    pub fn undo_settings(&self) -> &[FxId] {
        self.undo.last().map_or(&[], |e| &e.settings)
    }

    /// The same for [`History::redo`].
    pub fn redo_settings(&self) -> &[FxId] {
        self.redo.last().map_or(&[], |e| &e.settings)
    }

    /// Finishes an edit. Returns false when nothing actually changed, in which
    /// case no undo step is created.
    pub fn commit(&mut self, current: &Project) -> bool {
        let Some(entry) = self.pending.take() else { return false };
        if entry.project.same_content(current) {
            return false;
        }
        self.undo.push(entry);
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
    }

    /// A complete edit in one call.
    pub fn edit<R>(&mut self, label: &str, project: &mut Project, f: impl FnOnce(&mut Project) -> R) -> R {
        // A gesture that is still open is closed first so it keeps its own step.
        self.commit(project);
        self.begin(label, project);
        let result = f(project);
        self.commit(project);
        result
    }

    pub fn undo(&mut self, project: &mut Project) -> Option<String> {
        self.commit(project);
        let entry = self.undo.pop()?;
        let label = entry.label.clone();
        let replaced = restore(project, entry.project, &entry.settings);
        self.redo.push(Entry { label: label.clone(), project: replaced, settings: entry.settings });
        Some(label)
    }

    pub fn redo(&mut self, project: &mut Project) -> Option<String> {
        self.commit(project);
        let entry = self.redo.pop()?;
        let label = entry.label.clone();
        let replaced = restore(project, entry.project, &entry.settings);
        self.undo.push(Entry { label: label.clone(), project: replaced, settings: entry.settings });
        Some(label)
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|e| e.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|e| e.label.as_str())
    }

    /// Applies a change that is not an edit, such as where a file is kept, to
    /// every snapshot, so that undo does not take it back.
    pub fn for_each_project(&mut self, change: impl FnMut(&mut Project)) {
        let entries = self.undo.iter_mut().chain(&mut self.redo).chain(&mut self.pending);
        entries.map(|e| &mut e.project).for_each(change);
    }

    /// Every project an undo or redo step holds.
    pub fn projects(&self) -> impl Iterator<Item = &Project> {
        self.undo.iter().chain(&self.redo).chain(&self.pending).map(|e| &e.project)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.pending = None;
    }
}

/// Puts `snapshot` in place of `project` and gives back what was there. Of the
/// plugin settings, only those of `settings` come from the snapshot. An effect
/// that is in the snapshot only keeps what it had when it went.
fn restore(project: &mut Project, mut snapshot: Project, settings: &[FxId]) -> Project {
    snapshot.next_id = snapshot.next_id.max(project.next_id);
    for slot in snapshot.fx_slots_mut() {
        if !settings.contains(&slot.id) {
            if let Some(current) = project.fx_slot(slot.id) {
                slot.state = current.state.clone();
            }
        }
    }
    std::mem::replace(project, snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blob::Blob;

    #[test]
    fn undo_and_redo_walk_through_edits() {
        let mut p = Project::default();
        let mut h = History::default();
        h.edit("Add track", &mut p, |p| p.add_track("A"));
        h.edit("Add track", &mut p, |p| p.add_track("B"));
        assert_eq!(h.undo(&mut p).as_deref(), Some("Add track"));
        assert_eq!(p.tracks.len(), 1);
        h.undo(&mut p);
        assert!(p.tracks.is_empty());
        assert_eq!(h.undo(&mut p), None);
        h.redo(&mut p);
        h.redo(&mut p);
        assert_eq!(p.tracks.len(), 2);
    }

    #[test]
    fn a_drag_is_one_undo_step() {
        let mut p = Project::default();
        let mut h = History::default();
        for i in 0..50 {
            h.begin("Change tempo", &p);
            p.set_tempo(100.0 + i as f64);
        }
        assert!(h.commit(&p));
        h.undo(&mut p);
        assert_eq!(p.tempo_bpm, 120.0);
        assert_eq!(h.undo_label(), None);
    }

    #[test]
    fn a_gesture_that_changes_nothing_leaves_redo_intact() {
        let mut p = Project::default();
        let mut h = History::default();
        h.edit("Add track", &mut p, |p| p.add_track("A"));
        h.undo(&mut p);
        h.begin("Click", &p);
        assert!(!h.commit(&p));
        assert_eq!(h.redo_label(), Some("Add track"));
    }

    #[test]
    fn ids_are_not_reused_after_undo() {
        let mut p = Project::default();
        let mut h = History::default();
        let first = h.edit("Add track", &mut p, |p| p.add_track("A"));
        h.undo(&mut p);
        let second = h.edit("Add track", &mut p, |p| p.add_track("B"));
        assert_ne!(first, second);
    }

    fn knobs(p: &Project, id: FxId) -> u8 {
        p.fx_slot(id).unwrap().state.as_ref().unwrap().bytes()[0]
    }

    fn turn(p: &mut Project, id: FxId, to: u8) {
        p.fx_slot_mut(id).unwrap().state = Some(Blob::new(vec![to]));
    }

    #[test]
    fn plugin_settings_only_go_back_with_a_step_that_changed_them() {
        let mut p = Project::default();
        let mut h = History::default();
        let track = p.add_track("A");
        let amp = p.add_fx(Some(track), "vst3:amp", Default::default()).unwrap();
        let delay = p.add_fx(Some(track), "vst3:delay", Default::default()).unwrap();
        turn(&mut p, amp, 1);
        turn(&mut p, delay, 1);

        h.begin("Plugin settings", &p);
        h.changes_settings(&[amp]);
        turn(&mut p, amp, 2);
        h.commit(&p);
        h.edit("Add track", &mut p, |p| p.add_track("B"));
        // Changed without a step: it is nobody's to undo.
        turn(&mut p, delay, 9);

        assert!(h.undo_settings().is_empty());
        h.undo(&mut p);
        assert_eq!((knobs(&p, amp), knobs(&p, delay)), (2, 9));
        assert_eq!(h.undo_settings(), [amp]);
        h.undo(&mut p);
        assert_eq!((knobs(&p, amp), knobs(&p, delay)), (1, 9));
        assert_eq!(h.redo_settings(), [amp]);
        h.redo(&mut p);
        assert_eq!((knobs(&p, amp), knobs(&p, delay)), (2, 9));
    }

    #[test]
    fn history_is_bounded() {
        let mut p = Project::default();
        let mut h = History::with_limit(3);
        for _ in 0..10 {
            h.edit("Add track", &mut p, |p| p.add_track(""));
        }
        let mut steps = 0;
        while h.undo(&mut p).is_some() {
            steps += 1;
        }
        assert_eq!(steps, 3);
        assert_eq!(p.tracks.len(), 7);
    }
}
