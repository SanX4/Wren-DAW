//! What the user is editing: the project plus selection, cursor, clipboard and
//! undo state. No UI code, so editing behaviour is testable.

use crate::settings::IdeaSetup;
use ld_core::{Blob, Clip, ClipId, ClipSource, Control, FxId, History, InputRouting, Media, Note, Project, Region, Track, TrackId};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The track "Record idea" records on.
pub const IDEA_TRACK: &str = "Idea";

/// A track nobody has touched since it was added: still called "Track 3" or
/// the like, with nothing on it.
fn is_blank_default(track: &Track) -> bool {
    let number = track.name.strip_prefix("Track ");
    number.is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        && track.clips.is_empty()
        && track.takes.is_empty()
        && track.fx.is_empty()
        && track.sends.is_empty()
        && track.automation.is_empty()
}

/// A lost file and the one to play instead.
pub struct Relink {
    pub from: PathBuf,
    pub to: PathBuf,
    /// What the new file is like, if it is not the same as the lost one.
    pub differs: Option<ld_media::Probe>,
}

#[derive(Clone)]
struct ClipboardItem {
    /// Tracks below the topmost copied clip.
    track_offset: usize,
    /// Seconds after the earliest copied clip.
    time_offset: f64,
    clip: Clip,
    /// Carried along so clips can be pasted into another project. A MIDI
    /// item has none.
    media: Option<Media>,
}

#[derive(Default)]
pub struct Session {
    pub project: Project,
    pub path: Option<PathBuf>,
    history: History,
    /// The project as of the last undo step.
    baseline: Project,
    /// The project as last saved or loaded.
    saved: Project,
    /// Restored from a recovery copy, so no file is known to hold this work.
    restored: bool,
    /// Name for the next undo step.
    label: Option<&'static str>,
    /// Everything changed goes into one step until this is let go: a pass of
    /// writing automation while the song plays.
    holding: bool,
    /// Effects whose plugin settings the user has changed since the last step,
    /// with what each had before if that may not be what the project says.
    knobs: Vec<(FxId, Option<Blob>)>,
    /// Effects whose settings undo or redo has just turned back or forth.
    restored_knobs: Vec<FxId>,
    pub selection: BTreeSet<ClipId>,
    pub selected_track: Option<TrackId>,
    /// Tracks selected together, `selected_track` among them. It counts only
    /// while that is so: selecting a track outside it ends it. Empty when only
    /// one track is selected.
    track_group: BTreeSet<TrackId>,
    /// The edit cursor, in seconds. Playback starts here.
    pub cursor: f64,
    clipboard: Vec<ClipboardItem>,
}

/// Of notes timed on the timeline, those of an item from `start` on, timed
/// within it.
pub fn notes_of_item(notes: &[Note], start: f64, length: f64) -> Vec<Note> {
    notes
        .iter()
        .filter(|n| n.start >= start - 0.05 && n.start < start + length)
        .map(|n| Note { start: (n.start - start).max(0.0), ..*n })
        .collect()
}

/// Of controls timed on the timeline, those of an item from `start` on, timed
/// within it. What was already held when the item begins is set at its start,
/// except key pressure, which belongs to the notes before it.
pub fn controls_of_item(controls: &[Control], start: f64, length: f64) -> Vec<Control> {
    let mut before: Vec<Control> = Vec::new();
    let mut inside = Vec::new();
    for control in controls {
        if control.time <= start {
            if control.number == ld_core::midi::KEY_PRESSURE {
                continue;
            }
            before.retain(|c| c.number != control.number);
            before.push(Control { time: 0.0, ..*control });
        } else if control.time < start + length {
            inside.push(Control { time: control.time - start, ..*control });
        }
    }
    before.retain(|c| Control::rest(c.number) != Some(c.value));
    before.extend(inside);
    before
}

/// The project without what does not make an undo step by itself. Arming and
/// monitoring describe the studio, not the song. A plugin's settings count only
/// when the user changed them; see [`Session::plugin_settings_changed`].
fn without_live_state(project: &Project) -> Project {
    let mut copy = project.clone();
    for track in &mut copy.tracks {
        track.armed = false;
        track.monitor = false;
        // Opening and closing a folder is saved, but is not an undo step.
        track.collapsed = false;
    }
    for slot in copy.fx_slots_mut() {
        slot.state = None;
    }
    copy
}

impl Session {
    pub fn new() -> Self {
        let mut project = Project::default();
        let first = project.add_track("");
        let mut session = Session::open(project, None);
        session.selected_track = Some(first);
        session
    }

    pub fn open(mut project: Project, path: Option<PathBuf>) -> Self {
        // Opening a file must never switch on the microphone.
        let saved = project.clone();
        for track in &mut project.tracks {
            track.armed = false;
        }
        Session {
            baseline: project.clone(),
            saved: without_arming(saved),
            selected_track: project.tracks.first().map(|t| t.id),
            project,
            path,
            ..Session::default()
        }
    }

    /// Work brought back from a recovery copy. It counts as unsaved until it
    /// is saved; `path` is where it was being kept.
    pub fn restored(project: Project, path: Option<PathBuf>) -> Self {
        let mut session = Session::open(project, path);
        session.restored = true;
        session
    }

    pub fn is_dirty(&self) -> bool {
        self.restored || !without_arming(self.project.clone()).same_content(&self.saved)
    }

    pub fn mark_saved(&mut self, path: PathBuf) {
        self.restored = false;
        self.saved = without_arming(self.project.clone());
        self.path = Some(path);
    }

    pub fn title(&self) -> String {
        let name = self
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .map_or_else(|| "Untitled".to_string(), |n| n.to_string_lossy().into_owned());
        format!("{}{name} - Wren", if self.is_dirty() { "* " } else { "" })
    }

    // ---- undo -----------------------------------------------------------

    /// Names the change about to be made. Call `checkpoint` first if an
    /// earlier change should stay a separate step.
    pub fn begin(&mut self, label: &'static str) {
        if self.holding {
            return;
        }
        self.checkpoint();
        self.label = Some(label);
    }

    /// Takes a project that an assistant changed, as one undo step with `label`.
    /// What was done before is a step of its own.
    pub fn take_from_assistant(&mut self, label: &str, project: Project) {
        self.holding = false;
        self.checkpoint();
        self.project = project;
        if !self.project.same_content(&self.baseline) {
            self.history.begin(label, &self.baseline);
            self.history.commit(&self.project);
        }
        self.baseline = self.project.clone();
        self.prune_selection();
    }

    /// Holds every change in one step named `label`, until [`Session::let_go`].
    pub fn hold(&mut self, label: &'static str) {
        self.begin(label);
        self.holding = true;
    }

    /// Ends what [`Session::hold`] began. The step is made at the next checkpoint.
    pub fn let_go(&mut self) {
        self.holding = false;
    }

    pub fn is_holding(&self) -> bool {
        self.holding
    }

    /// Says that the user has changed a plugin's settings, so that the next
    /// step includes them. `before` is what the plugin had, where it may have
    /// settled differently from what the project holds. Other differences in
    /// settings, such as those a plugin makes by itself, are saved with the
    /// project but never undone.
    pub fn plugin_settings_changed(&mut self, slot: FxId, before: Option<Blob>) {
        // Of several changes in one step, the first one's counts.
        if !self.knobs.iter().any(|(id, _)| *id == slot) {
            self.knobs.push((slot, before));
        }
    }

    /// The effects whose settings the last undo or redo changed. The running
    /// plugins have to be given them.
    pub fn take_restored_settings(&mut self) -> Vec<FxId> {
        std::mem::take(&mut self.restored_knobs)
    }

    /// Turns everything changed since the last call into one undo step. The UI
    /// calls this whenever no gesture is in progress, so a whole drag becomes a
    /// single step without widgets having to say when it starts.
    pub fn checkpoint(&mut self) {
        if self.holding {
            return;
        }
        let changed = std::mem::take(&mut self.knobs);
        if self.project.same_content(&self.baseline) {
            return;
        }
        let mut knobs = Vec::new();
        for (id, before) in changed {
            // A plugin that had given no settings yet has none to go back to.
            let Some(slot) = self.baseline.fx_slot_mut(id).filter(|s| s.state.is_some()) else { continue };
            if before.is_some() {
                slot.state = before;
            }
            // And one whose knob was turned back has not changed.
            let was = slot.state.clone();
            if self.project.fx_slot(id).is_some_and(|s| s.state != was) {
                knobs.push(id);
            }
        }
        let label = self.label.take();
        let edited = !without_live_state(&self.project).same_content(&without_live_state(&self.baseline));
        if edited || !knobs.is_empty() {
            self.history.begin(label.unwrap_or(if edited { "Edit" } else { "Plugin settings" }), &self.baseline);
            self.history.changes_settings(&knobs);
            self.history.commit(&self.project);
        }
        self.baseline = self.project.clone();
        // An edit can take clips away, such as comping another take over them.
        self.prune_selection();
    }

    fn time_travel(
        &mut self,
        step: fn(&mut History, &mut Project) -> Option<String>,
        settings: fn(&History) -> &[FxId],
    ) -> Option<String> {
        self.holding = false;
        self.checkpoint();
        let live: Vec<_> = self.project.tracks.iter().map(|t| (t.id, t.armed, t.monitor)).collect();
        let knobs = settings(&self.history).to_vec();
        let label = step(&mut self.history, &mut self.project)?;
        self.restored_knobs = knobs;
        for track in &mut self.project.tracks {
            let (armed, monitor) = live
                .iter()
                .find(|(id, ..)| *id == track.id)
                .map_or((false, false), |&(_, a, m)| (a, m));
            track.armed = armed;
            track.monitor = monitor;
        }
        self.baseline = self.project.clone();
        self.prune_selection();
        Some(label)
    }

    pub fn undo(&mut self) -> Option<String> {
        self.time_travel(History::undo, History::undo_settings)
    }

    pub fn redo(&mut self) -> Option<String> {
        self.time_travel(History::redo, History::redo_settings)
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.history.undo_label()
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.history.redo_label()
    }

    pub fn prune_selection(&mut self) {
        let project = &self.project;
        if !self.selection.is_empty() {
            // Looked up once for all, as a whole big song can be selected.
            let there: BTreeSet<ClipId> = project.tracks.iter().flat_map(|t| &t.clips).map(|c| c.id).collect();
            self.selection.retain(|id| there.contains(id));
        }
        if self.selected_track.is_some_and(|t| project.track(t).is_none()) {
            self.selected_track = project.tracks.first().map(|t| t.id);
        }
        self.settle_track_group();
    }

    /// Chooses, for files with more than two channels, between mixing them all
    /// to stereo and playing the first two. One undo step.
    pub fn set_mix_down(&mut self, files: &[PathBuf], mix_down: bool) {
        self.begin("Change channel mix");
        for media in &mut self.project.media {
            if files.contains(&media.path) {
                media.mix_down = mix_down;
            }
        }
    }

    // ---- where files are ------------------------------------------------

    /// Plays each copy in place of its original, after the files have been
    /// copied. A copy holds the same audio, so this is not an undo step, and
    /// undo never goes back to the original.
    pub fn move_media(&mut self, copies: &[(PathBuf, PathBuf)]) {
        self.checkpoint();
        for (from, to) in copies {
            let change = |project: &mut Project| project.relocate_media(from, to);
            change(&mut self.project);
            change(&mut self.baseline);
            self.history.for_each_project(change);
            self.move_clipboard(from, to);
        }
    }

    /// Points every file under the folder `from` at the same place under `to`,
    /// after the folder was renamed. Like [`Session::move_media`] it is not an
    /// undo step, and undo never goes back to the old folder.
    pub fn move_folder(&mut self, from: &Path, to: &Path) {
        self.checkpoint();
        let change = |project: &mut Project| {
            for media in &mut project.media {
                if let Some(moved) = moved_to(&media.path, from, to) {
                    media.path = moved;
                }
            }
        };
        change(&mut self.project);
        change(&mut self.baseline);
        self.history.for_each_project(change);
        for media in self.clipboard.iter_mut().filter_map(|item| item.media.as_mut()) {
            if let Some(moved) = moved_to(&media.path, from, to) {
                media.path = moved;
            }
        }
    }

    /// Every version of the project this session can bring back: the one open,
    /// the one last saved, each undo and redo step, and what is on the
    /// clipboard. A file any of them names must stay.
    pub fn every_project(&self) -> Vec<&Project> {
        let mut all = vec![&self.project, &self.baseline];
        all.extend(self.history.projects());
        all
    }

    /// The audio files on the clipboard, which a paste would bring back.
    pub fn clipboard_files(&self) -> Vec<PathBuf> {
        self.clipboard.iter().filter_map(|item| item.media.as_ref()).map(|m| m.path.clone()).collect()
    }

    /// Points the project at files the user has found again. One undo step.
    pub fn relink(&mut self, found: &[Relink]) {
        self.begin("Relink files");
        for Relink { from, to, differs } in found {
            // A file that is not quite the one that was lost sets the limits
            // for trimming from now on.
            if let Some(file) = differs {
                for media in self.project.media.iter_mut().filter(|m| m.path == *from) {
                    media.duration = file.duration.unwrap_or(media.duration);
                    media.sample_rate = file.sample_rate.unwrap_or(media.sample_rate);
                    media.channels = file.channels.map_or(media.channels, |c| c.min(2));
                }
            }
            self.project.relocate_media(from, to);
            self.move_clipboard(from, to);
        }
        self.checkpoint();
    }

    fn move_clipboard(&mut self, from: &Path, to: &Path) {
        for media in self.clipboard.iter_mut().filter_map(|item| item.media.as_mut()) {
            if media.path == from {
                media.path = to.to_path_buf();
            }
        }
    }

    // ---- selection ------------------------------------------------------

    /// Click selects one clip; with `toggle` (Ctrl) it adds or removes.
    pub fn select_clip(&mut self, id: ClipId, toggle: bool) {
        if toggle {
            if !self.selection.remove(&id) {
                self.selection.insert(id);
            }
        } else if !self.selection.contains(&id) {
            self.selection.clear();
            self.selection.insert(id);
        }
        if let Some((track, _)) = self.project.locate_clip(id) {
            self.selected_track = Some(self.project.tracks[track].id);
        }
    }

    pub fn select_all(&mut self) {
        self.selection = self.project.tracks.iter().flat_map(|t| &t.clips).map(|c| c.id).collect();
    }

    /// Every selected track: usually one.
    pub fn selected_tracks(&self) -> BTreeSet<TrackId> {
        match self.selected_track {
            Some(track) if self.track_group.contains(&track) => self.track_group.clone(),
            track => track.into_iter().collect(),
        }
    }

    pub fn is_track_selected(&self, id: TrackId) -> bool {
        let grouped = || self.selected_track.is_some_and(|t| self.track_group.contains(&t)) && self.track_group.contains(&id);
        self.selected_track == Some(id) || grouped()
    }

    /// Selects `tracks` together. `first` leads, if it is one of them: what
    /// works on one track, such as a paste, uses that one. With no tracks, the
    /// one that led stays selected by itself.
    pub fn select_tracks(&mut self, tracks: BTreeSet<TrackId>, first: Option<TrackId>) {
        let lead = first.filter(|t| tracks.contains(t)).or_else(|| {
            let still = self.selected_track.filter(|t| tracks.contains(t));
            still.or_else(|| self.project.tracks.iter().map(|t| t.id).find(|t| tracks.contains(t)))
        });
        self.selected_track = lead.or(self.selected_track);
        self.track_group = tracks;
        self.settle_track_group();
    }

    /// Click selects one track; with `toggle` (Ctrl) it adds or removes. One
    /// always stays selected.
    pub fn select_track(&mut self, id: TrackId, toggle: bool) {
        let mut tracks = if toggle { self.selected_tracks() } else { BTreeSet::new() };
        if tracks.len() > 1 && tracks.contains(&id) {
            tracks.remove(&id);
            self.select_tracks(tracks, None);
        } else {
            tracks.insert(id);
            self.select_tracks(tracks, Some(id));
        }
    }

    /// Shift+click: selects from the track that leads to `id`. Tracks hidden
    /// in a closed folder are left out.
    pub fn select_tracks_to(&mut self, id: TrackId) {
        let project = &self.project;
        let Some(to) = project.track_index(id) else { return };
        let from = self.selected_track.and_then(|t| project.track_index(t)).unwrap_or(to);
        let between = &project.tracks[from.min(to)..=from.max(to)];
        let tracks = between.iter().map(|t| t.id).filter(|&t| !project.is_hidden(t)).collect();
        self.select_tracks(tracks, None);
    }

    /// Ends the group when what leads is outside it or alone in it.
    pub fn settle_track_group(&mut self) {
        if self.track_group.is_empty() {
            return;
        }
        let project = &self.project;
        self.track_group.retain(|&id| project.track(id).is_some());
        if self.track_group.len() < 2 || self.selected_track.is_none_or(|t| !self.track_group.contains(&t)) {
            self.track_group.clear();
        }
    }

    // ---- editing --------------------------------------------------------

    /// Splits the selected clips at the cursor. With none selected under the
    /// cursor, splits whatever the cursor crosses on the selected track.
    pub fn split_at_cursor(&mut self) -> usize {
        let at = self.cursor;
        let crosses = |c: &Clip| at > c.start && at < c.end();
        let mut targets: Vec<ClipId> = self
            .selection
            .iter()
            .filter(|id| self.project.clip(**id).is_some_and(crosses))
            .copied()
            .collect();
        if targets.is_empty() {
            if let Some(track) = self.selected_track.and_then(|t| self.project.track(t)) {
                targets = track.clips.iter().filter(|c| crosses(c)).map(|c| c.id).collect();
            }
        }
        if targets.is_empty() {
            return 0;
        }
        self.begin("Split");
        let right: Vec<ClipId> = targets.iter().filter_map(|&id| self.project.split_clip(id, at)).collect();
        let count = right.len();
        if count > 0 {
            self.selection = right.into_iter().collect();
        }
        self.checkpoint();
        count
    }

    pub fn delete_selection(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        self.begin("Delete clips");
        for id in std::mem::take(&mut self.selection) {
            self.project.remove_clip(id);
        }
        self.checkpoint();
    }

    pub fn duplicate_selection(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        self.begin("Duplicate clips");
        // Copies are placed after the selection as a block, keeping spacing.
        let clips: Vec<Clip> = self.selection.iter().filter_map(|id| self.project.clip(*id).cloned()).collect();
        let first = clips.iter().map(|c| c.start).fold(f64::MAX, f64::min);
        let last = clips.iter().map(Clip::end).fold(0.0, f64::max);
        let mut copies = BTreeSet::new();
        for clip in clips {
            let Some((t, _)) = self.project.locate_clip(clip.id) else { continue };
            let track = self.project.tracks[t].id;
            copies.extend(self.project.insert_clip_copy(track, &clip, clip.start + (last - first)));
        }
        self.selection = copies;
        self.checkpoint();
    }

    /// Returns how many clips were copied.
    pub fn copy_selection(&mut self) -> usize {
        let mut found: Vec<(usize, Clip, Option<Media>)> = self
            .selection
            .iter()
            .filter_map(|&id| {
                let (t, c) = self.project.locate_clip(id)?;
                let clip = self.project.tracks[t].clips[c].clone();
                // A MIDI item has no file to bring along.
                let media = match clip.source.media() {
                    Some(id) => Some(self.project.media(id)?.clone()),
                    None => None,
                };
                Some((t, clip, media))
            })
            .collect();
        if found.is_empty() {
            return 0;
        }
        found.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
        let top = found.iter().map(|f| f.0).min().unwrap_or(0);
        let first = found[0].1.start;
        self.clipboard = found
            .into_iter()
            .map(|(t, clip, media)| ClipboardItem {
                track_offset: t - top,
                time_offset: clip.start - first,
                clip,
                media,
            })
            .collect();
        self.clipboard.len()
    }

    /// Whether anything has been copied.
    pub fn can_paste(&self) -> bool {
        !self.clipboard.is_empty()
    }

    /// Pastes at the cursor, starting on the selected track.
    /// Fades the items of `moved` into those they were dragged or pasted over.
    /// Part of the step under way.
    pub fn crossfade(&mut self, moved: &[ClipId]) {
        self.project.crossfade_overlaps(&self.baseline, moved);
        self.project.crossfade_inside(&self.baseline, moved);
    }

    /// Crossfades the overlaps among `clips` that have none. Returns how many.
    pub fn crossfade_existing(&mut self, clips: &[ClipId]) -> usize {
        if self.project.overlaps_without_crossfade(clips) == 0 {
            return 0;
        }
        self.begin("Crossfade overlaps");
        let done = self.project.crossfade_existing(clips);
        self.checkpoint();
        done
    }

    /// Turns the selected audio items of one track into takes, and returns
    /// the track. Nothing if they are not all audio on one track.
    pub fn make_takes(&mut self) -> Option<TrackId> {
        let track = self.takes_track()?;
        let chosen: Vec<ClipId> = self.selection.iter().copied().collect();
        self.begin("Turn into takes");
        let playing = self.project.make_takes(track, &chosen);
        self.selection = playing.into_iter().collect();
        self.checkpoint();
        Some(track)
    }

    /// The track whose items are all selected ones, if they are audio on one
    /// track.
    pub fn takes_track(&self) -> Option<TrackId> {
        let mut tracks = self.selection.iter().map(|id| {
            let (t, c) = self.project.locate_clip(*id)?;
            (!self.project.tracks[t].clips[c].is_midi()).then(|| self.project.tracks[t].id)
        });
        let first = tracks.next()??;
        tracks.all(|t| t == Some(first)).then_some(first)
    }

    /// Puts the copied items at the cursor. With `crossfade` they fade into
    /// those they land on.
    pub fn paste(&mut self, crossfade: bool) {
        if self.clipboard.is_empty() {
            return;
        }
        self.begin("Paste");
        let top = self
            .selected_track
            .and_then(|t| self.project.track_index(t))
            .unwrap_or(0);
        let mut pasted = BTreeSet::new();
        let mut end = self.cursor;
        for item in self.clipboard.clone() {
            while self.project.tracks.len() <= top + item.track_offset {
                self.project.add_track("");
            }
            let track = self.project.tracks[top + item.track_offset].id;
            let mut clip = item.clip.clone();
            if let Some(m) = &item.media {
                let new_file = !self.project.media.iter().any(|x| x.path == m.path);
                let media = self.project.add_media(m.path.clone(), m.duration, m.channels, m.sample_rate);
                // A file the project already has keeps its own setting.
                if let Some(added) = self.project.media.iter_mut().find(|x| new_file && x.id == media) {
                    added.mix_down = m.mix_down;
                }
                clip.source = ClipSource::Audio { media };
            }
            let start = self.cursor + item.time_offset;
            pasted.extend(self.project.insert_clip_copy(track, &clip, start));
            end = end.max(start + clip.length);
        }
        self.selection = pasted;
        // Ready for the next paste, back to back.
        self.cursor = end;
        if crossfade {
            let pasted: Vec<ClipId> = self.selection.iter().copied().collect();
            self.crossfade(&pasted);
        }
        self.checkpoint();
    }

    pub fn add_track(&mut self) -> TrackId {
        self.begin("Add track");
        let id = self.insert_below();
        self.checkpoint();
        id
    }

    /// Adds `count` tracks below `below` in one step, and selects them.
    pub fn add_tracks_below(&mut self, below: TrackId, count: usize) {
        self.begin(if count > 1 { "Add tracks" } else { "Add track" });
        self.selected_track = Some(below);
        let added: BTreeSet<TrackId> = (0..count).map(|_| self.insert_below()).collect();
        let first = added.first().copied();
        self.select_tracks(added, first);
        self.checkpoint();
    }

    fn insert_below(&mut self) -> TrackId {
        let index = self
            .selected_track
            .and_then(|t| self.project.track_index(t))
            .map_or(self.project.tracks.len(), |i| i + 1);
        let id = self.project.insert_track(index, "");
        // A track added below one in a folder goes into that folder.
        if let Some(below) = self.selected_track {
            if let Some(folder) = self.project.parent(below) {
                let siblings = self.project.children(Some(folder));
                let next = siblings.iter().position(|&t| t == below).and_then(|i| siblings.get(i + 1)).copied();
                self.project.place_track(id, Some(folder), next.filter(|&t| t != id));
            }
        }
        self.selected_track = Some(id);
        id
    }

    /// Gets a track ready to record an idea on and returns it. A track that is
    /// armed already is used as it is. Otherwise the track called "Idea" is
    /// armed, with the input it was last set to and its effects. With none, a
    /// new empty track from the start (still called "Track 1" and so on) is
    /// renamed, or a new one is made, with `setup`: the input and effects used
    /// the last time.
    pub fn prepare_idea(&mut self, setup: Option<&IdeaSetup>) -> TrackId {
        let song = self.project.song.as_ref().map(|s| s.track);
        let usable = |t: &&Track| !t.folder && !t.has_instrument() && Some(t.id) != song;
        if let Some(armed) = self.project.tracks.iter().filter(usable).find(|t| t.armed) {
            return armed.id;
        }
        let existing = self.project.tracks.iter().filter(usable).find(|t| t.name == IDEA_TRACK).map(|t| t.id);
        let id = match existing {
            Some(id) => id,
            None => {
                let blank = self.project.tracks.iter().filter(usable).find(|t| is_blank_default(t)).map(|t| t.id);
                self.begin("Record idea");
                let (input, fx) = setup.map_or((InputRouting::default(), &[][..]), |s| (s.input, s.fx.as_slice()));
                let id = match blank {
                    Some(id) => {
                        if let Some(track) = self.project.track_mut(id) {
                            track.name = IDEA_TRACK.to_string();
                        }
                        // A track that is blank has nothing of its own to lose.
                        if setup.is_some() {
                            self.project.set_recording_setup(id, input, fx);
                        }
                        id
                    }
                    None => self.project.add_recording_track(IDEA_TRACK, input, fx),
                };
                self.checkpoint();
                id
            }
        };
        if let Some(track) = self.project.track_mut(id) {
            track.armed = true;
            track.monitor = true;
        }
        self.selected_track = Some(id);
        id
    }

    pub fn delete_track(&mut self, id: TrackId) {
        self.delete_tracks(&[id]);
    }

    /// Deletes several tracks in one undo step. The track after the first of
    /// them is selected next.
    pub fn delete_tracks(&mut self, ids: &[TrackId]) {
        self.begin(if ids.len() > 1 { "Delete tracks" } else { "Delete track" });
        let first = ids.iter().filter_map(|&id| self.project.track_index(id)).min();
        let lost = self.selected_track.is_some_and(|t| ids.contains(&t));
        for &id in ids {
            self.project.remove_track(id);
        }
        if lost {
            let next = first.unwrap_or(0).min(self.project.tracks.len().saturating_sub(1));
            self.selected_track = self.project.tracks.get(next).map(|t| t.id);
        }
        self.prune_selection();
        self.checkpoint();
    }

    pub fn add_effect(&mut self, track: Option<TrackId>, kind: &str) -> Option<ld_core::FxId> {
        let spec = ld_dsp::find(kind)?;
        self.begin("Add effect");
        let id = self.project.add_fx(track, spec.kind, spec.new_params());
        self.checkpoint();
        id
    }

    /// Makes `kind` the track's instrument, in place of the one it had.
    /// `name` is a plugin's name from the catalog.
    pub fn set_instrument(&mut self, track: TrackId, kind: &str, name: Option<String>) -> Option<FxId> {
        self.set_instruments(&[track], kind, name).first().copied()
    }

    /// The same for several tracks, in one undo step. Gives the instruments
    /// made, in the order of `tracks`.
    pub fn set_instruments(&mut self, tracks: &[TrackId], kind: &str, name: Option<String>) -> Vec<FxId> {
        self.begin("Choose instrument");
        let made = tracks.iter().filter_map(|&track| self.instrument(track, kind, name.clone())).collect();
        self.checkpoint();
        made
    }

    fn instrument(&mut self, track: TrackId, kind: &str, name: Option<String>) -> Option<FxId> {
        let id = self.project.set_instrument(track, kind, name)?;
        if let (Some(spec), Some(slot)) = (ld_dsp::find(kind), self.project.fx_slot_mut(id)) {
            slot.params = spec.new_params();
        }
        Some(id)
    }

    /// Gives the sampler `fx` the file at `path` to play. False if there is no
    /// such sampler any more.
    pub fn set_sample(&mut self, fx: FxId, path: PathBuf, duration: f64, channels: u16, sample_rate: u32) -> bool {
        if self.project.fx_slot(fx).is_none() {
            return false;
        }
        self.begin("Choose sampler sound");
        let media = self.project.add_media(path, duration, channels, sample_rate);
        // In place of its one file, on the same keys. A loop was a part of that
        // file, and says nothing about this one.
        let mut files = self.sampler_files(fx);
        if let [file] = files.as_mut_slice() {
            (file.media, file.looped) = (media, None);
            self.set_sampler_files(fx, files);
        } else if let Some(slot) = self.project.fx_slot_mut(fx) {
            slot.zones.clear();
            slot.sample = Some(media);
        }
        self.checkpoint();
        true
    }

    pub fn remove_instrument(&mut self, track: TrackId) {
        self.remove_instruments(&[track]);
    }

    pub fn remove_instruments(&mut self, tracks: &[TrackId]) {
        self.begin("Remove instrument");
        for &track in tracks {
            self.project.remove_instrument(track);
        }
        self.checkpoint();
    }

    /// An empty MIDI item at the cursor on the selected track, or on a new
    /// one. A track without an instrument is given the built-in synth.
    pub fn insert_midi_item(&mut self) -> Option<ClipId> {
        let track = match self.selected_track.filter(|&t| self.project.track(t).is_some_and(|t| !t.folder)) {
            Some(track) => track,
            None => self.add_track(),
        };
        self.begin("Insert MIDI item");
        if !self.project.track(track)?.has_instrument() {
            self.instrument(track, "synth", None);
        }
        let clip = self.project.add_midi_clip(track, self.cursor)?;
        self.selection = BTreeSet::from([clip]);
        self.selected_track = Some(track);
        self.checkpoint();
        Some(clip)
    }

    /// A MIDI file's parts, each on a new track with the built-in synth, as
    /// MIDI items starting at `at`. An empty project takes the file's tempo.
    /// Gives the number of tracks made.
    pub fn import_midi(&mut self, name: &str, file: &ld_media::MidiFile, at: f64) -> usize {
        self.begin("Import MIDI file");
        if self.project.content_end() == 0.0 {
            self.project.set_tempo(file.tempo_bpm);
            // The file's changes, from where it goes in.
            let from = self.project.tempo_map().quarters_at(at);
            self.project.tempo_changes.clear();
            for &(quarters, bpm) in &file.tempo_changes {
                self.project.put_tempo_change(from + quarters, bpm);
            }
            self.project.signature_changes.clear();
            for &(quarters, numerator, denominator) in &file.signatures {
                // They belong on bar lines.
                let bar = self.project.meter_map().bar_at(from + quarters).round().max(0.0) as u32;
                self.project.put_signature_change(bar, ld_core::TimeSignature { numerator, denominator });
            }
        }
        let single = file.parts.len() == 1;
        let mut made = BTreeSet::new();
        for part in &file.parts {
            let title = if single || part.name.is_empty() { name.to_string() } else { part.name.clone() };
            let track = self.project.add_track(&title);
            self.instrument(track, "synth", None);
            let notes = part
                .notes
                .iter()
                .map(|n| Note { pitch: n.pitch, velocity: n.velocity, start: n.start, length: n.length })
                .collect();
            let length = part.notes.iter().map(|n| n.start + n.length).fold(file.length, f64::max);
            let controls = part.controls.iter().map(|c| Control { time: c.time, number: c.number, value: c.value }).collect();
            if let Some(clip) = self.project.add_midi_clip_with(track, at, length, title, notes) {
                self.project.set_controls(clip, controls);
                made.insert(clip);
            }
            self.selected_track = Some(track);
        }
        self.selection = made;
        self.checkpoint();
        file.parts.len()
    }

    /// Notes recorded from MIDI keyboards, with the pedal, pitch bend and
    /// controllers played with them, on the tracks that heard them, as one
    /// undo step: see [`crate::recorded::place_recorded`]. Gives how many
    /// notes there were; without any, nothing is made.
    pub fn add_recorded_notes(&mut self, groups: &[crate::recorded::RecordedGroup]) -> usize {
        let mut project = self.project.clone();
        let (count, made) = crate::recorded::place_recorded(&mut project, groups);
        if count == 0 {
            return 0;
        }
        self.begin("Record notes");
        self.project = project;
        self.selection = made.into_iter().collect();
        self.checkpoint();
        count
    }

    /// `kind` and `name` come from the plugin catalog.
    pub fn add_plugin(&mut self, track: Option<TrackId>, kind: &str, name: &str) -> Option<FxId> {
        self.begin("Add plugin");
        let id = self.project.add_fx(track, kind, Default::default());
        if let Some(slot) = id.and_then(|id| self.project.fx_slot_mut(id)) {
            slot.name = Some(name.to_string());
        }
        self.checkpoint();
        id
    }

    pub fn add_marker(&mut self) {
        self.begin("Add marker");
        let name = (self.project.markers.len() + 1).to_string();
        self.project.add_marker(self.cursor, name);
        self.checkpoint();
    }

    /// Makes a loaded file the song to practise, with its own track, looped
    /// from the start. `false` if the file is too short to loop.
    pub fn open_song(&mut self, path: PathBuf, duration: f64, channels: u16, sample_rate: u32, keep_loops: bool) -> bool {
        if duration < ld_core::song::MIN_SONG_LOOP {
            return false;
        }
        self.begin("Open song");
        let media = self.project.add_media(path, duration, channels, sample_rate);
        let opened = if keep_loops { self.project.replace_song_keeping_loops(media) } else { self.project.open_song(media) };
        self.selection.clear();
        self.cursor = 0.0;
        self.checkpoint();
        opened
    }

    /// Changes the song's loop, speed or loops. It is made one undo step by
    /// the next `checkpoint`, with whatever else the same drag changes, so
    /// a field dragged through many values is one step.
    pub fn edit_song(&mut self, label: &'static str, edit: impl FnOnce(&mut Project)) {
        self.label = Some(label);
        edit(&mut self.project);
        self.cursor = 0.0;
    }

    pub fn set_loop(&mut self, a: f64, b: f64) {
        let region = Region::new(a, b);
        if region.length() > 0.0 {
            self.project.loop_region = Some(region);
        }
    }

    /// Places a loaded file on a track, creating one if `track` is gone or not
    /// given. Returns the new clip.
    pub fn place_audio(
        &mut self,
        path: PathBuf,
        duration: f64,
        channels: u16,
        sample_rate: u32,
        track: Option<TrackId>,
        start: f64,
        label: &'static str,
    ) -> Option<ClipId> {
        self.begin(label);
        let media = self.project.add_media(path, duration, channels, sample_rate);
        let track = match track.filter(|t| self.project.track(*t).is_some()) {
            Some(track) => track,
            None => {
                // An empty unused track is filled before a new one is added.
                let spare = self
                    .selected_track
                    .and_then(|t| self.project.track(t))
                    .filter(|t| t.clips.is_empty() && !t.armed)
                    .map(|t| t.id);
                spare.unwrap_or_else(|| self.project.add_track(""))
            }
        };
        let id = self.project.add_audio_clip(track, media, start);
        if let Some(id) = id {
            self.selection = [id].into();
            self.selected_track = Some(track);
        }
        self.checkpoint();
        id
    }

    /// Places a finished recording. A start before zero is trimmed off. Made
    /// over audio already on the track, or round a loop (`looped`), it becomes
    /// takes; see [`Project::record_takes`].
    #[allow(clippy::too_many_arguments)]
    pub fn place_take(
        &mut self,
        path: PathBuf,
        duration: f64,
        channels: u16,
        sample_rate: u32,
        track: TrackId,
        start: f64,
        looped: Option<(f64, f64)>,
        speeds: &[f64],
    ) -> Option<ClipId> {
        if self.project.track(track).is_none() {
            // The track went while recording: the take gets a track of its own.
            return self.place_audio(path, duration, channels, sample_rate, None, start.max(0.0), "Record");
        }
        self.begin("Record");
        let media = self.project.add_media(path, duration, channels, sample_rate);
        // While the Speed Trainer ran, each time round was as long as the
        // loop at its speed, and the song is left at the speed of the take
        // that plays, so that the two still go together.
        let laps = match looped {
            Some((loop_start, _)) if !speeds.is_empty() => Some((loop_start, self.project.song_laps(speeds))),
            _ => None,
        };
        let (passes, play) = match &laps {
            Some((loop_start, laps)) => ld_core::lap_passes(start, duration, *loop_start, laps),
            None => ld_core::loop_passes(start, duration, looped),
        };
        if let (Some((loop_start, laps)), Some(pass)) = (&laps, passes.get(play)) {
            let round = ld_core::lap_of(start, *loop_start, laps, pass.offset);
            if let Some(&speed) = speeds.get(round).or(speeds.last()) {
                self.project.set_song_speed(speed);
            }
        }
        let id = self.project.record_takes(track, media, &passes, play);
        self.project.group_recorded_with(track, media);
        if let Some(id) = id {
            self.selection = [id].into();
            self.selected_track = Some(track);
        }
        self.checkpoint();
        id
    }

    /// Places a punch-in: of a recording, only what falls in `punch` replaces
    /// what the track had, which is kept as a take. `start` is where the
    /// file's first sample belongs. Returns nothing, and changes nothing, if
    /// the recording stopped before reaching the mark.
    #[allow(clippy::too_many_arguments)]
    pub fn place_punch(
        &mut self,
        path: PathBuf,
        duration: f64,
        channels: u16,
        sample_rate: u32,
        track: TrackId,
        start: f64,
        punch: (f64, f64),
    ) -> Option<ClipId> {
        let pass = ld_core::punch_pass(start, duration, punch.0, punch.1)?;
        self.project.track(track)?;
        self.begin("Punch in");
        let media = self.project.add_media(path, duration, channels, sample_rate);
        let id = self.project.record_takes(track, media, &[pass], 0);
        self.project.group_recorded_with(track, media);
        if let Some(id) = id {
            self.selection = [id].into();
            self.selected_track = Some(track);
        }
        self.checkpoint();
        id
    }

    /// Comps in the whole of each take in a lane.
    pub fn use_take(&mut self, track: TrackId, lane: usize) {
        self.begin("Use take");
        self.project.use_take_together(track, lane);
        self.checkpoint();
    }

    /// Comps in a stretch of one take.
    pub fn comp(&mut self, track: TrackId, lane: usize, from: f64, to: f64) {
        self.begin("Comp takes");
        self.project.comp_together(track, lane, from, to);
        self.checkpoint();
    }

    pub fn delete_take(&mut self, track: TrackId, lane: usize) {
        self.begin("Delete take");
        self.project.delete_take_lane(track, lane);
        self.checkpoint();
    }

    pub fn crop_to_comp(&mut self, track: TrackId) {
        self.begin("Crop to comp");
        self.project.crop_to_comp(track);
        self.checkpoint();
    }
}

fn without_arming(mut project: Project) -> Project {
    for track in &mut project.tracks {
        track.armed = false;
    }
    project
}


/// Where `path` is once the folder `from` is called `to`, if it is in it.
/// Windows does not tell letter case apart, so neither does this.
pub fn moved_to(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let lower = |c: std::path::Component<'_>| c.as_os_str().to_string_lossy().to_lowercase();
    let mut rest = path.components();
    for part in from.components() {
        if rest.next().map(lower) != Some(lower(part)) {
            return None;
        }
    }
    Some(to.join(rest.as_path()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session_with_clip() -> (Session, TrackId, ClipId) {
        let mut s = Session::new();
        let track = s.project.tracks[0].id;
        let clip = s.place_audio("a.wav".into(), 4.0, 1, 48_000, Some(track), 1.0, "Import").unwrap();
        (s, track, clip)
    }

    fn starts(s: &Session, track: usize) -> Vec<f64> {
        s.project.tracks[track].clips.iter().map(|c| c.start).collect()
    }

    #[test]
    fn a_new_session_is_clean_and_has_a_track() {
        let s = Session::new();
        assert!(!s.is_dirty());
        assert_eq!(s.project.tracks.len(), 1);
        assert_eq!(s.title(), "Untitled - Wren");
    }

    #[test]
    fn dirtiness_follows_undo() {
        let (mut s, ..) = session_with_clip();
        assert!(s.is_dirty());
        s.undo();
        assert!(!s.is_dirty(), "back to the saved state");
        s.redo();
        assert!(s.is_dirty());
        s.mark_saved("song.wren".into());
        assert!(!s.is_dirty());
        assert_eq!(s.title(), "song - Wren");
    }

    #[test]
    fn a_many_frame_drag_is_one_step() {
        let (mut s, track, clip) = session_with_clip();
        s.begin("Move clip");
        for i in 1..30 {
            // No checkpoint while the pointer is down.
            s.project.move_clip(clip, track, 1.0 + f64::from(i) * 0.1);
        }
        s.checkpoint();
        assert_eq!(s.undo_label(), Some("Move clip"));
        s.undo();
        assert_eq!(starts(&s, 0), vec![1.0]);
    }

    #[test]
    fn arming_is_not_an_undo_step_and_survives_undo() {
        let (mut s, track, _) = session_with_clip();
        s.project.track_mut(track).unwrap().armed = true;
        s.checkpoint();
        assert_eq!(s.undo_label(), Some("Import"));
        s.undo();
        assert!(s.project.tracks[0].armed);
        assert!(s.project.tracks[0].clips.is_empty());
        assert!(!s.is_dirty(), "arming alone is not an unsaved change");
    }

    fn settings(s: &Session, id: FxId) -> Option<&[u8]> {
        s.project.fx_slot(id)?.state.as_ref().map(Blob::bytes)
    }

    /// What the plugin host does when a plugin's settings change.
    fn change_settings(s: &mut Session, id: FxId, to: &[u8]) {
        s.project.fx_slot_mut(id).unwrap().state = Some(Blob::new(to));
        s.checkpoint();
    }

    #[test]
    fn settings_a_plugin_changes_by_itself_are_unsaved_but_never_undone() {
        let (mut s, track, clip) = session_with_clip();
        let amp = s.add_plugin(Some(track), "vst3:amp", "Amp").unwrap();
        change_settings(&mut s, amp, b"clean");
        s.mark_saved("song.wren".into());
        assert_eq!(s.undo_label(), Some("Add plugin"));

        change_settings(&mut s, amp, b"crunch");
        assert!(s.is_dirty());
        assert_eq!(s.undo_label(), Some("Add plugin"));

        // Undoing an unrelated edit leaves the plugin's settings alone.
        s.begin("Move clip");
        s.project.move_clip(clip, track, 3.0);
        s.checkpoint();
        change_settings(&mut s, amp, b"lead");
        assert_eq!(s.undo().as_deref(), Some("Move clip"));
        assert_eq!(settings(&s, amp), Some(&b"lead"[..]));
        assert_eq!(s.redo().as_deref(), Some("Move clip"));
        assert_eq!(settings(&s, amp), Some(&b"lead"[..]));
    }

    /// The same when the user did it in the plugin's window.
    fn turn_knob(s: &mut Session, id: FxId, to: &[u8]) {
        s.plugin_settings_changed(id, None);
        change_settings(s, id, to);
    }

    #[test]
    fn turning_a_plugin_knob_is_an_undo_step() {
        let (mut s, track, clip) = session_with_clip();
        let amp = s.add_plugin(Some(track), "vst3:amp", "Amp").unwrap();
        // The first settings a plugin gives are not a change by anyone.
        turn_knob(&mut s, amp, b"clean");
        assert_eq!(s.undo_label(), Some("Add plugin"));

        turn_knob(&mut s, amp, b"crunch");
        assert_eq!(s.undo_label(), Some("Plugin settings"));
        s.begin("Move clip");
        s.project.move_clip(clip, track, 3.0);
        s.checkpoint();
        turn_knob(&mut s, amp, b"lead");

        assert_eq!(s.undo().as_deref(), Some("Plugin settings"));
        assert_eq!(s.take_restored_settings(), [amp]);
        assert_eq!((settings(&s, amp), starts(&s, 0)), (Some(&b"crunch"[..]), vec![3.0]));
        assert_eq!(s.undo().as_deref(), Some("Move clip"));
        assert!(s.take_restored_settings().is_empty(), "the knobs stay where they are");
        assert_eq!(s.undo().as_deref(), Some("Plugin settings"));
        assert_eq!(settings(&s, amp), Some(&b"clean"[..]));
        assert_eq!(s.take_restored_settings(), [amp]);

        for expected in [&b"crunch"[..], b"crunch", b"lead"] {
            s.redo();
            assert_eq!(settings(&s, amp), Some(expected));
        }
        assert_eq!(s.redo(), None);
    }

    #[test]
    fn undo_goes_back_to_what_the_plugin_really_had() {
        let (mut s, track, _) = session_with_clip();
        let amp = s.add_plugin(Some(track), "vst3:amp", "Amp").unwrap();
        change_settings(&mut s, amp, b"as saved long ago");
        // The plugin took those in and now words them differently.
        s.plugin_settings_changed(amp, Some(Blob::new(&b"as loaded"[..])));
        s.plugin_settings_changed(amp, Some(Blob::new(&b"half way"[..])));
        change_settings(&mut s, amp, b"turned");
        s.undo();
        assert_eq!(settings(&s, amp), Some(&b"as loaded"[..]));
    }

    #[test]
    fn a_knob_turned_after_undo_ends_what_could_be_redone() {
        let (mut s, track, _) = session_with_clip();
        let amp = s.add_plugin(Some(track), "vst3:amp", "Amp").unwrap();
        change_settings(&mut s, amp, b"clean");
        turn_knob(&mut s, amp, b"crunch");
        s.undo();
        // What the plugin changes by itself does not.
        change_settings(&mut s, amp, b"clean, resaved");
        assert_eq!(s.redo_label(), Some("Plugin settings"));
        turn_knob(&mut s, amp, b"lead");
        assert_eq!(s.redo_label(), None);
    }

    #[test]
    fn a_removed_plugin_comes_back_as_it_was() {
        let (mut s, track, _) = session_with_clip();
        let amp = s.add_plugin(Some(track), "vst3:amp", "Amp").unwrap();
        change_settings(&mut s, amp, b"first");
        // Read from the plugin just before it is removed.
        change_settings(&mut s, amp, b"last");
        s.begin("Remove effect");
        s.project.remove_fx(Some(track), amp);
        s.checkpoint();
        s.undo();
        assert_eq!(settings(&s, amp), Some(&b"last"[..]));

        // The same through "add": undone, then redone.
        change_settings(&mut s, amp, b"newer");
        s.undo();
        assert!(s.project.fx_slot(amp).is_none());
        s.redo();
        assert_eq!(settings(&s, amp), Some(&b"newer"[..]));
        assert_eq!(s.project.fx_slot(amp).unwrap().name.as_deref(), Some("Amp"));

        // And through deleting its whole track.
        change_settings(&mut s, amp, b"final");
        s.delete_track(track);
        s.undo();
        assert_eq!(settings(&s, amp), Some(&b"final"[..]));
    }

    #[test]
    fn opening_a_project_disarms_every_track() {
        let mut p = Project::default();
        let t = p.add_track("");
        p.track_mut(t).unwrap().armed = true;
        let s = Session::open(p, Some("x.wren".into()));
        assert!(!s.project.tracks[0].armed);
        assert!(!s.is_dirty());
    }

    #[test]
    fn split_uses_the_selection_then_falls_back_to_the_track() {
        let (mut s, _, clip) = session_with_clip();
        s.cursor = 3.0;
        s.selection.clear();
        assert_eq!(s.split_at_cursor(), 1);
        assert_eq!(starts(&s, 0), vec![1.0, 3.0]);
        assert!(!s.selection.contains(&clip), "the right half is selected");

        s.cursor = 2.0;
        s.selection = [clip].into();
        assert_eq!(s.split_at_cursor(), 1);
        assert_eq!(starts(&s, 0), vec![1.0, 2.0, 3.0]);

        s.cursor = 50.0;
        assert_eq!(s.split_at_cursor(), 0);
        s.undo();
        assert_eq!(starts(&s, 0), vec![1.0, 3.0]);
    }

    #[test]
    fn duplicate_keeps_the_spacing_of_a_block() {
        let (mut s, track, a) = session_with_clip();
        let b = s.place_audio("b.wav".into(), 1.0, 1, 48_000, Some(track), 7.0, "Import").unwrap();
        s.selection = [a, b].into();
        s.duplicate_selection();
        assert_eq!(starts(&s, 0), vec![1.0, 7.0, 8.0, 14.0]);
        assert_eq!(s.selection.len(), 2);
        assert!(!s.selection.contains(&a));
    }

    #[test]
    fn paste_keeps_layout_and_creates_missing_tracks() {
        let (mut s, _, a) = session_with_clip();
        let lower = s.add_track();
        let b = s.place_audio("b.wav".into(), 1.0, 2, 48_000, Some(lower), 2.5, "Import").unwrap();
        s.selection = [a, b].into();
        assert_eq!(s.copy_selection(), 2);
        s.selected_track = Some(lower);
        s.cursor = 10.0;
        s.paste(false);
        assert_eq!(s.project.tracks.len(), 3);
        assert_eq!(starts(&s, 1), vec![2.5, 10.0]);
        assert_eq!(starts(&s, 2), vec![11.5]);
        assert_eq!(s.cursor, 14.0, "ready for the next paste");
    }

    #[test]
    fn notes_played_while_recording_become_one_item_per_armed_track() {
        let mut s = Session::new();
        let (a, b) = (s.project.add_track("Keys"), s.project.add_track("Pad"));
        let played = [
            Note { pitch: 60, velocity: 90, start: 10.5, length: 0.5 },
            Note { pitch: 64, velocity: 80, start: 13.0, length: 2.0 },
            Note { pitch: 30, velocity: 80, start: 9.0, length: 0.1 },
        ];
        // The pedal was down before the take began, and stays so after it.
        let pedal = |time, value| Control { time, number: 64, value };
        let feet = [pedal(9.99, 127), pedal(12.0, 0), pedal(12.5, 127), pedal(30.0, 0)];
        let group = |notes: &[Note], controls: &[Control]| crate::recorded::RecordedGroup {
            tracks: vec![a, b],
            passes: vec![ld_core::midi_takes::MidiPass { start: 10.0, length: 4.0, notes: notes.to_vec(), controls: controls.to_vec() }],
            play: 0,
        };
        assert_eq!(s.add_recorded_notes(&[group(&played, &feet)]), 2, "the note before the item is left out");
        for track in [a, b] {
            let clip = &s.project.track(track).unwrap().clips[0];
            assert!(clip.is_midi());
            assert_eq!((clip.start, clip.length), (10.0, 4.0));
            assert_eq!(clip.notes.iter().map(|n| n.start).collect::<Vec<_>>(), [0.5, 3.0]);
            assert_eq!(clip.controls, [pedal(0.0, 127), pedal(2.0, 0), pedal(2.5, 127)]);
        }
        assert_eq!(s.undo_label(), Some("Record notes"));
        assert_eq!(s.add_recorded_notes(&[group(&[], &feet)]), 0);
        assert_eq!(s.undo_label(), Some("Record notes"));
        assert_eq!(s.project.track(a).unwrap().clips.len(), 1, "no empty item is made");
    }

    #[test]
    fn notes_recorded_round_a_loop_are_undone_in_one_step() {
        let mut s = Session::new();
        let keys = s.project.add_track("Keys");
        let old = s.project.add_midi_clip(keys, 0.0).unwrap();
        let before = s.project.clone();
        let pass = |start: f64, pitch: u8| ld_core::midi_takes::MidiPass {
            start,
            length: 4.0,
            notes: vec![Note { pitch, velocity: 90, start: start + 1.0, length: 0.5 }],
            controls: Vec::new(),
        };
        let group = crate::recorded::RecordedGroup { tracks: vec![keys], passes: vec![pass(0.0, 60), pass(0.0, 62)], play: 1 };
        assert_eq!(s.add_recorded_notes(&[group]), 2);
        let track = s.project.track(keys).unwrap();
        assert_eq!(track.takes.len(), 3);
        assert!(track.clips.iter().all(|c| c.id != old));
        s.undo();
        assert!(s.project.same_content(&before), "the takes and the old item, as they were");
    }

    #[test]
    fn key_pressure_from_before_a_recorded_item_stays_out_of_it() {
        use ld_core::midi::{CHANNEL_PRESSURE, KEY_PRESSURE, key_pressure};
        let at = |time, number, value| Control { time, number, value };
        let played = [at(9.0, KEY_PRESSURE, key_pressure(60, 50)), at(9.5, CHANNEL_PRESSURE, 70), at(11.0, KEY_PRESSURE, key_pressure(62, 20))];
        assert_eq!(
            controls_of_item(&played, 10.0, 4.0),
            [at(0.0, CHANNEL_PRESSURE, 70), at(1.0, KEY_PRESSURE, key_pressure(62, 20))]
        );
    }

    #[test]
    fn a_midi_files_pedal_comes_in_with_its_notes() {
        let mut s = Session::new();
        let part = ld_media::FilePart {
            name: "Piano".into(),
            channel: 0,
            notes: vec![ld_media::FileNote { pitch: 60, velocity: 90, start: 0.5, length: 0.5 }],
            controls: vec![ld_media::FileControl { time: 0.25, number: 64, value: 127 }],
        };
        let file = ld_media::MidiFile { parts: vec![part], tempo_bpm: 120.0, tempo_changes: Vec::new(), signatures: Vec::new(), length: 1.0 };
        assert_eq!(s.import_midi("song", &file, 0.0), 1);
        let clip = &s.project.tracks.last().unwrap().clips[0];
        assert_eq!(clip.controls, [Control { time: 0.25, number: 64, value: 127 }]);
        assert!(!s.project.has_tempo_changes());
    }

    #[test]
    fn an_empty_project_takes_a_midi_files_tempo_changes() {
        let mut s = Session::new();
        let part = ld_media::FilePart {
            name: "Piano".into(),
            channel: 0,
            notes: vec![ld_media::FileNote { pitch: 60, velocity: 90, start: 0.5, length: 0.5 }],
            controls: Vec::new(),
        };
        let file = ld_media::MidiFile { parts: vec![part], tempo_bpm: 90.0, tempo_changes: vec![(4.0, 60.0)], signatures: vec![(0.0, 3, 4), (6.0, 7, 8)], length: 1.0 };
        s.import_midi("song", &file, 0.0);
        assert_eq!((s.project.tempo_bpm, s.project.tempo_changes.clone()), (90.0, vec![ld_core::TempoChange::new(4.0, 60.0)]));
        let signature = |numerator, denominator| ld_core::TimeSignature { numerator, denominator };
        let changes = vec![ld_core::SignatureChange { bar: 2, signature: signature(7, 8) }];
        assert_eq!((s.project.time_signature, s.project.signature_changes.clone()), (signature(3, 4), changes));
        // A project with something in it keeps its own.
        s.import_midi("again", &ld_media::MidiFile { tempo_bpm: 140.0, tempo_changes: vec![(2.0, 70.0)], ..file }, 0.0);
        assert_eq!(s.project.tempo_changes, [ld_core::TempoChange::new(4.0, 60.0)]);
        assert_eq!(s.project.tempo_bpm, 90.0);
        s.undo();
        s.undo();
        assert_eq!((s.project.tempo_bpm, s.project.has_tempo_changes()), (120.0, false), "undone in one step with the import");
    }

    #[test]
    fn midi_items_copy_and_paste_without_a_file() {
        let mut s = Session::new();
        let track = s.project.add_track("Keys");
        let clip = s.project.add_midi_clip_with(track, 1.0, 2.0, "m".into(), vec![Note { pitch: 60, velocity: 90, start: 0.0, length: 1.0 }]);
        s.selection = clip.into_iter().collect();
        assert_eq!(s.copy_selection(), 1);
        s.cursor = 5.0;
        s.selected_track = Some(track);
        s.paste(false);
        let clips = &s.project.track(track).unwrap().clips;
        assert_eq!(clips.len(), 2);
        assert!(clips[1].is_midi() && clips[1].start == 5.0 && clips[1].notes.len() == 1);
        assert!(s.project.media.is_empty());
    }

    #[test]
    fn clips_paste_into_another_project_with_their_media() {
        let (mut s, _, a) = session_with_clip();
        s.selection = [a].into();
        s.copy_selection();
        s.project = Project::default();
        s.selected_track = None;
        s.cursor = 0.0;
        s.paste(false);
        assert_eq!(s.project.media.len(), 1);
        assert_eq!(s.project.tracks[0].clips[0].source.media(), Some(s.project.media[0].id));
    }

    #[test]
    fn import_fills_an_empty_track_before_adding_one() {
        let mut s = Session::new();
        s.place_audio("a.wav".into(), 1.0, 1, 48_000, None, 0.0, "Import");
        assert_eq!(s.project.tracks.len(), 1);
        s.place_audio("b.wav".into(), 1.0, 1, 48_000, None, 0.0, "Import");
        assert_eq!(s.project.tracks.len(), 2);
    }

    #[test]
    fn a_take_that_starts_before_zero_is_trimmed() {
        let mut s = Session::new();
        let track = s.project.tracks[0].id;
        let id = s.place_take("take.wav".into(), 2.0, 1, 48_000, track, -0.03, None, &[]).unwrap();
        let clip = s.project.clip(id).unwrap();
        assert_eq!(clip.start, 0.0);
        assert!((clip.offset - 0.03).abs() < 1e-9 && (clip.length - 1.97).abs() < 1e-9);
        assert_eq!(s.undo_label(), Some("Record"));
        s.undo();
        assert!(s.project.tracks[0].clips.is_empty(), "one step removes the take");
    }

    #[test]
    fn recording_over_a_clip_makes_takes_in_one_step() {
        let (mut s, track, _) = session_with_clip();
        s.place_take("take.wav".into(), 2.0, 1, 48_000, track, 2.0, None, &[]).unwrap();
        assert_eq!(s.project.tracks[0].takes.len(), 2);
        assert_eq!(s.undo_label(), Some("Record"));
        s.comp(track, 0, 2.5, 3.0);
        assert_eq!(s.undo_label(), Some("Comp takes"));
        s.undo();
        s.undo();
        assert!(s.project.tracks[0].takes.is_empty());
        assert_eq!(starts(&s, 0), vec![1.0], "the clip is back as it was");
    }

    #[test]
    fn a_punch_in_replaces_only_the_mark_and_keeps_the_old_take() {
        let (mut s, track, _) = session_with_clip();
        // The clip runs from 1 s; recorded from 0.5 s to 4 s with 2 to 2.5 marked.
        s.place_punch("punch.wav".into(), 3.5, 1, 48_000, track, 0.5, (2.0, 2.5)).unwrap();
        let fade = ld_core::COMP_CROSSFADE;
        let clips = &s.project.tracks[0].clips;
        let new = clips.iter().find(|c| c.offset == 1.5).expect("the punched piece");
        assert_eq!((new.start, new.end()), (2.0, 2.5));
        assert!(clips.iter().any(|c| c.start == 1.0 && (c.end() - (2.0 + fade)).abs() < 1e-9), "before it as it was");
        assert!(clips.iter().any(|c| (c.start - (2.5 - fade)).abs() < 1e-9), "and after it");
        assert_eq!(s.project.tracks[0].takes.len(), 2, "the old take is kept beside the new one");
        assert_eq!(s.undo_label(), Some("Punch in"));
        s.undo();
        assert_eq!(starts(&s, 0), vec![1.0]);

        // Stopped before the mark: nothing changes and there is nothing to undo.
        let label = s.undo_label().map(str::to_string);
        assert_eq!(s.place_punch("early.wav".into(), 1.0, 1, 48_000, track, 0.5, (2.0, 2.5)), None);
        assert_eq!(starts(&s, 0), vec![1.0]);
        assert_eq!(s.undo_label().map(str::to_string), label);
    }

    #[test]
    fn a_loop_recording_becomes_one_take_per_time_round() {
        let mut s = Session::new();
        let track = s.project.tracks[0].id;
        s.place_take("loop.wav".into(), 9.0, 1, 48_000, track, 1.0, Some((1.0, 4.0)), &[]).unwrap();
        let t = &s.project.tracks[0];
        assert_eq!(t.takes.len(), 3);
        assert_eq!((t.clips.len(), t.clips[0].offset), (1, 6.0), "the last time round plays");
        s.use_take(track, 0);
        assert_eq!(s.project.tracks[0].clips[0].offset, 0.0);
        s.crop_to_comp(track);
        assert!(s.project.tracks[0].takes.is_empty());
        assert_eq!(s.undo_label(), Some("Crop to comp"));
    }

    #[test]
    fn copied_files_are_used_everywhere_and_undo_does_not_go_back() {
        let (mut s, track, clip) = session_with_clip();
        s.mark_saved("song.wren".into());
        s.selection = [clip].into();
        s.copy_selection();
        s.begin("Move clip");
        s.project.move_clip(clip, track, 3.0);
        s.checkpoint();
        let paths = |s: &Session| s.project.media.iter().map(|m| m.path.clone()).collect::<Vec<_>>();

        s.move_media(&[("a.wav".into(), "audio/a.wav".into())]);
        assert!(s.is_dirty());
        assert_eq!(s.undo_label(), Some("Move clip"), "not a step of its own");
        s.undo();
        assert_eq!((starts(&s, 0), paths(&s)), (vec![1.0], vec![PathBuf::from("audio/a.wav")]));
        s.undo();
        s.redo();
        assert_eq!(paths(&s), [PathBuf::from("audio/a.wav")]);
        s.project = Project::default();
        s.paste(false);
        assert_eq!(paths(&s), [PathBuf::from("audio/a.wav")], "what was copied before pastes the copy");
    }

    #[test]
    fn relinking_is_one_step_and_takes_the_new_length() {
        let (mut s, ..) = session_with_clip();
        let differs = Some(ld_media::Probe { duration: Some(2.5), sample_rate: Some(44_100), channels: Some(6) });
        s.relink(&[Relink { from: "a.wav".into(), to: "found.wav".into(), differs }]);
        assert_eq!(s.undo_label(), Some("Relink files"));
        let media = &s.project.media[0];
        assert_eq!((media.path.to_str(), media.duration, media.sample_rate, media.channels), (Some("found.wav"), 2.5, 44_100, 2));
        s.undo();
        let media = &s.project.media[0];
        assert_eq!((media.path.to_str(), media.duration, media.channels), (Some("a.wav"), 4.0, 1));
    }

    #[test]
    fn tracks_are_selected_together_until_another_is_selected() {
        let mut s = Session::new();
        let a = s.project.tracks[0].id;
        let (b, c, d) = (s.project.add_track("b"), s.project.add_track("c"), s.project.add_track("d"));
        let chosen = |s: &Session| s.selected_tracks().into_iter().collect::<Vec<_>>();
        s.select_track(c, true);
        assert_eq!((chosen(&s), s.selected_track), (vec![a, c], Some(c)), "Ctrl adds");
        s.select_track(c, true);
        assert_eq!((chosen(&s), s.selected_track), (vec![a], Some(a)), "and takes away");
        s.select_track(a, true);
        assert_eq!(chosen(&s), [a], "one always stays");
        s.select_tracks_to(c);
        assert_eq!((chosen(&s), s.selected_track), (vec![a, b, c], Some(a)));
        assert!(s.is_track_selected(b) && !s.is_track_selected(d));

        // Clicking an item on one of them leaves them selected; anything that
        // selects a track outside them does not, even if it comes back later.
        s.selected_track = Some(b);
        assert_eq!(chosen(&s), [a, b, c]);
        s.selected_track = Some(d);
        assert_eq!(chosen(&s), [d]);
        s.settle_track_group();
        s.selected_track = Some(b);
        assert_eq!(chosen(&s), [b]);

        s.select_tracks([a, b, c].into(), Some(b));
        s.delete_track(a);
        assert_eq!(chosen(&s), [b, c]);
        s.select_track(b, false);
        assert_eq!(chosen(&s), [b]);
    }

    #[test]
    fn deleting_the_selected_track_selects_a_neighbour() {
        let (mut s, first, clip) = session_with_clip();
        let second = s.add_track();
        s.selected_track = Some(first);
        s.selection = [clip].into();
        s.delete_track(first);
        assert_eq!(s.selected_track, Some(second));
        assert!(s.selection.is_empty());
        s.undo();
        assert_eq!(s.project.tracks.len(), 2);
    }

    fn setup() -> IdeaSetup {
        let mut chain = Project::default();
        let t = chain.add_track("x");
        let amp = chain.add_fx(Some(t), "amp", Default::default()).unwrap();
        let synth = chain.add_fx(Some(t), "synth", Default::default()).unwrap();
        let mut fx = chain.track(t).unwrap().fx.clone();
        fx[0].sidechain = Some(TrackId(99));
        fx[1].instrument = true;
        assert_ne!(amp, synth);
        IdeaSetup { input: InputRouting::Mono { channel: 1 }, fx }
    }

    #[test]
    fn an_idea_in_a_new_project_uses_the_empty_track_and_the_last_setup() {
        let mut s = Session::new();
        assert!(!s.project.tracks[0].armed);
        let id = s.prepare_idea(Some(&setup()));
        assert_eq!(s.project.tracks.len(), 1, "the empty Track 1 is used, not left beside a new one");
        let track = s.project.track(id).unwrap();
        assert_eq!(track.name, IDEA_TRACK);
        assert!(track.armed && track.monitor);
        assert_eq!(track.input, InputRouting::Mono { channel: 1 });
        assert_eq!(track.fx.len(), 1, "an instrument is not copied");
        assert_eq!(track.fx[0].kind, "amp");
        assert_eq!(track.fx[0].sidechain, None);
        assert_eq!(s.selected_track, Some(id));
    }

    #[test]
    fn an_idea_next_to_real_tracks_makes_one_idea_track_and_reuses_it() {
        let (mut s, first, _) = session_with_clip();
        let id = s.prepare_idea(None);
        assert_ne!(id, first);
        assert_eq!(s.project.tracks.len(), 2);
        let track = s.project.track(id).unwrap();
        assert_eq!((track.name.as_str(), track.armed, track.monitor), (IDEA_TRACK, true, true));
        assert_eq!(track.input, InputRouting::default(), "with nothing remembered, the first input");
        assert!(!s.project.track(first).unwrap().armed, "the other tracks are left alone");
        // Armed already: it is used as it is.
        assert_eq!(s.prepare_idea(Some(&setup())), id);
        assert_eq!(s.project.tracks.len(), 2);
        // Opened again, it is not armed, and is armed and used again.
        let mut again = Session::open(s.project.clone(), None);
        assert!(again.project.tracks.iter().all(|t| !t.armed), "a file never switches the input on by itself");
        assert_eq!(again.prepare_idea(None), id);
        assert_eq!(again.project.tracks.len(), 2);
        assert!(again.project.track(id).unwrap().armed);
    }

    #[test]
    fn an_idea_goes_on_the_track_that_is_armed() {
        let (mut s, first, _) = session_with_clip();
        s.add_track();
        s.project.track_mut(first).unwrap().armed = true;
        let before = s.project.clone();
        assert_eq!(s.prepare_idea(Some(&setup())), first);
        assert_eq!(s.project, before, "nothing about the track changes");
    }

    #[test]
    fn the_new_idea_track_is_one_undo_step_with_fresh_effect_ids() {
        let (mut s, ..) = session_with_clip();
        let id = s.prepare_idea(Some(&setup()));
        assert_eq!(s.undo_label(), Some("Record idea"));
        let ids: Vec<_> = s.project.fx_slots().map(|f| f.id).collect();
        let unique: BTreeSet<_> = ids.iter().collect();
        assert_eq!(ids.len(), unique.len());
        s.undo();
        assert!(s.project.track(id).is_none());
    }
}
