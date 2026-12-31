//! Keeping a recovery copy of unsaved work, and offering back the copies that
//! an earlier run left behind.

use super::controls::{self, Btn};
use super::{App, dialogs, theme};
use crate::recovery::{Keeper, Orphan, Work, find_orphans};
use crate::session::Session;
use eframe::egui::{self, Id, RichText};
use ld_core::persist::PendingTake;
use ld_core::{Project, TrackId};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How soon a change is in the recovery copy: this much work a crash can lose.
const PAUSE: Duration = Duration::from_millis(250);
/// Looking at the project takes this share of the time at most: after a look
/// that took long, the next waits ten times as long, so that a big project is
/// not slowed by it.
const LOOK_SHARE: u32 = 10;
/// How often plugins are asked for settings they changed without saying so:
/// while nothing plays, and while something does, when reading a plugin must
/// not come between it and the sound.
const INTERVAL_STOPPED: Duration = Duration::from_secs(5);
const INTERVAL: Duration = Duration::from_secs(30);

fn plugin_interval(playing: bool) -> Duration {
    if playing { INTERVAL } else { INTERVAL_STOPPED }
}

pub(super) struct Autosave {
    /// Writes the copy, off the window's thread.
    keeper: Keeper,
    folder: PathBuf,
    root: Option<PathBuf>,
    /// When the copy was last brought up to date, and plugins last asked.
    looked: Instant,
    asked: Instant,
    /// What the keeper was last given to write.
    written: Option<Work>,
    failure_told: bool,
    /// How long the last look at the project took.
    cost: Duration,
}

impl Autosave {
    /// What copies left by earlier runs hold, kept to be restored another
    /// time: each project, with the recordings that had not reached it yet.
    pub(super) fn kept_for_later(&self) -> Vec<Project> {
        find_orphans(&self.folder, self.root.as_deref())
            .into_iter()
            .map(|orphan| {
                let mut project = orphan.copy.project;
                for take in orphan.copy.takes {
                    project.add_media(take.path, 0.0, 1, 48_000);
                }
                project
            })
            .collect()
    }

    /// The project the recovery copy holds, if one was written.
    pub(super) fn written(&self) -> Option<&Project> {
        self.written.as_ref().map(|work| &work.project)
    }

    pub(super) fn new(folder: PathBuf, root: Option<PathBuf>) -> Self {
        Autosave {
            keeper: Keeper::new(&folder, root.clone()),
            folder,
            root,
            looked: Instant::now(),
            asked: Instant::now(),
            written: None,
            failure_told: false,
            cost: Duration::ZERO,
        }
    }

    pub(super) fn discard(&mut self) {
        self.keeper.discard_now();
        self.written = None;
    }

    /// Pretends the last look was `ago` ago.
    #[cfg(test)]
    pub(super) fn looked_ago(&mut self, ago: Duration) {
        self.looked = Instant::now().checked_sub(ago).expect("the clock has run long enough");
    }

    /// Pretends the plugins were last asked `ago` ago.
    #[cfg(test)]
    pub(super) fn plugins_asked_ago(&mut self, ago: Duration) {
        self.asked = Instant::now().checked_sub(ago).expect("the clock has run long enough");
    }

    #[cfg(test)]
    pub(super) fn since_plugins_asked(&self) -> Duration {
        self.asked.elapsed()
    }

    /// Pretends the last look took `cost`.
    #[cfg(test)]
    pub(super) fn looks_cost(&mut self, cost: Duration) {
        self.cost = cost;
    }

    /// Lets the plugins' interval pass.
    #[cfg(test)]
    pub(super) fn make_due(&mut self) {
        self.make_soon_due();
        self.asked = Instant::now().checked_sub(INTERVAL).expect("the clock has run long enough");
    }

    /// Lets the pause between two looks pass.
    #[cfg(test)]
    pub(super) fn make_soon_due(&mut self) {
        self.looked = Instant::now().checked_sub(PAUSE).expect("the clock has run long enough");
    }

    #[cfg(test)]
    pub(super) fn flush(&mut self) {
        self.keeper.flush();
    }

    /// Says what went wrong, once until a write succeeds again.
    fn failed(&mut self, error: &str) -> Option<String> {
        // The copy is not what was asked for, so the next look tries again.
        self.written = None;
        let new = !std::mem::replace(&mut self.failure_told, true);
        new.then(|| format!("Autosave failed: {error}. Save your project yourself."))
    }
}

/// The dialog offering copies back, one at a time.
pub(super) struct Offer {
    /// Newest first; the first one is being asked about.
    found: Vec<Orphan>,
    /// Whether to go on to offer the last project if nothing is restored.
    then_reopen: bool,
}

impl App {
    /// Offers what an earlier run left unsaved. With nothing to offer, goes on
    /// to the last project, if `then_reopen`.
    pub(super) fn offer_recovery(&mut self, then_reopen: bool) {
        let found = match &self.autosave {
            Some(autosave) => find_orphans(&autosave.folder, autosave.root.as_deref()),
            None => Vec::new(),
        };
        if found.is_empty() {
            if then_reopen {
                self.offer_last_project();
            }
        } else {
            self.dialog = Some(dialogs::Dialog::Recover(Offer { found, then_reopen }));
        }
    }

    /// Whether sound is, or may be, running through the plugins: the song is
    /// playing or being recorded, the click runs, a track is armed and so passes
    /// the live input, or the last of a sound is still dying away.
    fn sound_running(&self) -> bool {
        self.playing
            || self.recording_from.is_some()
            || self.practice_state().running
            || self.session.project.tracks.iter().any(|t| t.armed)
            || self.levels.values().any(|l| l.peak != [0.0; 2])
    }

    /// Brings the recovery copy up to date a moment after a change. Writing it
    /// is left to another thread, so this does not hold the window.
    pub(super) fn autosave_if_due(&mut self) {
        let sound = self.sound_running();
        let Some(autosave) = &mut self.autosave else { return };
        if let Some(message) = autosave.keeper.failure().and_then(|e| autosave.failed(&e)) {
            self.report_error(message);
            return;
        }
        let ask = autosave.asked.elapsed() >= plugin_interval(sound);
        if !ask && autosave.looked.elapsed() < PAUSE.max(autosave.cost * LOOK_SHARE) {
            return;
        }
        if ask {
            autosave.asked = Instant::now();
            if self.session.is_dirty() {
                self.capture_plugins();
            }
        }
        let started = Instant::now();
        self.keep_work(false);
        if let Some(autosave) = &mut self.autosave {
            autosave.cost = started.elapsed();
        }
    }

    /// Brings the recovery copy up to date and waits until it is on disk. Called
    /// before things that are most likely to crash, such as loading a plugin.
    /// Returns false if there was work to keep and it could not be written.
    pub(super) fn autosave_now(&mut self) -> bool {
        if self.autosave.is_none() {
            return false;
        }
        if self.session.is_dirty() {
            self.capture_plugins();
        }
        self.keep_work(true)
    }

    fn keep_work(&mut self, wait: bool) -> bool {
        let takes = self.takes_to_keep();
        let notes = self.notes_being_recorded();
        let dirty = self.session.is_dirty();
        let Some(autosave) = &mut self.autosave else { return false };
        autosave.looked = Instant::now();
        if !dirty && takes.is_empty() && notes.is_none() {
            if wait {
                autosave.discard();
            } else if autosave.written.take().is_some() {
                autosave.keeper.discard_later();
            }
            return true;
        }
        let mut project = self.session.project.clone();
        if let Some(notes) = notes {
            notes.add_to(&mut project);
        }
        let work = Work { project, original: self.session.path.clone(), takes };
        if !wait {
            if autosave.written.as_ref() != Some(&work) {
                autosave.keeper.write_later(work.clone());
                autosave.written = Some(work);
                autosave.failure_told = false;
            }
            return true;
        }
        match autosave.keeper.write_now(work.clone()) {
            Ok(()) => {
                autosave.written = Some(work);
                autosave.failure_told = false;
                true
            }
            Err(e) => {
                if let Some(message) = autosave.failed(&e) {
                    self.report_error(message);
                }
                false
            }
        }
    }

    /// The recordings the project does not hold yet, the one being made with its
    /// place on the timeline as far as that can be told so far.
    fn takes_to_keep(&mut self) -> Vec<PendingTake> {
        let start = self.recording_start();
        let speeds = self.trainer_speeds_so_far();
        let recording = self.recording_takes.iter().cloned().map(|mut take| {
            take.start = start.unwrap_or(take.start);
            take.speeds = speeds.clone();
            take
        });
        self.loading_takes.iter().cloned().chain(recording).collect()
    }

    fn restore(&mut self, orphan: Orphan) {
        let copy = orphan.copy.clone();
        self.replace_session(Session::restored(copy.project, copy.original));
        // Recordings that had not reached their track are read back.
        for take in copy.takes {
            if take.path.is_file() {
                self.load_take(take);
            }
        }
        // The old copy goes only once this run holds the work in its own.
        if self.autosave_now() {
            orphan.delete();
        }
        self.info("Unsaved work restored. Save it to keep it.");
    }
}

/// The notes of a recording that is still being made.
pub(super) struct RecordingNotes {
    pub(super) tracks: Vec<TrackId>,
    pub(super) start: f64,
    pub(super) length: f64,
    pub(super) notes: Vec<ld_core::Note>,
    /// The pedal, pitch bend and controllers played with them.
    pub(super) controls: Vec<ld_core::Control>,
}

impl RecordingNotes {
    fn add_to(self, project: &mut Project) {
        for &track in &self.tracks {
            if let Some(clip) = project.add_midi_clip_with(track, self.start, self.length, "Recorded".into(), self.notes.clone()) {
                project.set_controls(clip, self.controls.clone());
            }
        }
    }
}

/// "5 minutes ago".
fn age(saved_at: u64, now: u64) -> String {
    let seconds = now.saturating_sub(saved_at);
    let (count, unit) = match seconds {
        0..60 => return "less than a minute ago".to_string(),
        60..3600 => (seconds / 60, "minute"),
        3600..86_400 => (seconds / 3600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

pub(super) fn show(app: &mut App, ctx: &egui::Context, mut offer: Offer) -> Option<dialogs::Dialog> {
    #[derive(Clone, Copy)]
    enum Choice {
        Restore,
        Delete,
        Later,
    }
    let copy = &offer.found.first()?.copy;
    let original = copy.original.as_deref();
    let name = original
        .and_then(Path::file_stem)
        .map_or_else(|| "A project that was never saved".to_string(), |n| n.to_string_lossy().into_owned());
    let place = original.map(|p| p.display().to_string());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let when = format!("Last kept {}.", age(copy.saved_at, now));
    let others = offer.found.len() - 1;

    let modal = controls::modal(Id::unique("recover")).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.heading("Restore unsaved work?");
        ui.label(RichText::new("Wren closed before this work was saved.").color(theme::c().dim));
        ui.add_space(8.0);
        controls::note(ui, |ui| {
            ui.label(controls::strong(&name));
            if let Some(place) = &place {
                controls::path(ui, place, 12.0, theme::c().dim);
            }
            ui.label(&when);
        });
        ui.add_space(6.0);
        if place.is_some() {
            ui.label("Your project file is not changed unless you save.");
        }
        if others > 0 {
            ui.label(RichText::new(format!("{others} more after this one.")).color(theme::c().dim));
        }
        let mut choice = None;
        controls::footer(ui, |ui| {
            if ui.add(Btn::main("Restore it")).clicked() {
                choice = Some(Choice::Restore);
            }
            if ui.add(Btn::soft("Not now")).on_hover_text("Ask again the next time Wren starts").clicked() {
                choice = Some(Choice::Later);
            }
            if ui.add(Btn::quiet("Delete it")).clicked() {
                choice = Some(Choice::Delete);
            }
        });
        choice
    });
    // Escape or a click outside keeps the copy for another time.
    let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    let choice = modal
        .inner
        .or_else(|| modal.should_close().then_some(Choice::Later))
        .or(enter.then_some(Choice::Restore));
    let Some(choice) = choice else { return Some(dialogs::Dialog::Recover(offer)) };
    let orphan = offer.found.remove(0);
    match choice {
        Choice::Restore => {
            // Copies not yet asked about stay for the next start.
            app.restore(orphan);
            return None;
        }
        Choice::Delete => orphan.delete(),
        Choice::Later => drop(orphan),
    }
    if !offer.found.is_empty() {
        return Some(dialogs::Dialog::Recover(offer));
    }
    if offer.then_reopen {
        app.offer_last_project();
    }
    app.dialog.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_read_naturally() {
        assert_eq!(age(1000, 1010), "less than a minute ago");
        assert_eq!(age(1000, 1060), "1 minute ago");
        assert_eq!(age(0, 7200), "2 hours ago");
        assert_eq!(age(0, 86_400 * 3), "3 days ago");
        assert_eq!(age(50, 10), "less than a minute ago", "a clock that went back");
    }
}
