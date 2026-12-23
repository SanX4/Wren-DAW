//! Keeping a recovery copy of unsaved work, and offering back the copies that
//! an earlier run left behind.

use super::controls::{self, Btn};
use super::{App, dialogs, theme};
use crate::recovery::{Orphan, Slot, find_orphans};
use crate::session::Session;
use eframe::egui::{self, Id, RichText};
use ld_core::Project;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How much work a crash can lose.
pub(super) const INTERVAL: Duration = Duration::from_secs(30);

pub(super) struct Autosave {
    slot: Slot,
    folder: PathBuf,
    root: Option<PathBuf>,
    checked: Instant,
    /// What the copy on disk holds.
    written: Option<(Option<PathBuf>, Project)>,
    failure_told: bool,
}

impl Autosave {
    /// The project the recovery copy holds, if one was written.
    pub(super) fn written(&self) -> Option<&Project> {
        self.written.as_ref().map(|(_, p)| p)
    }

    pub(super) fn new(folder: PathBuf, root: Option<PathBuf>) -> Self {
        Autosave {
            slot: Slot::new(&folder, root.clone()),
            folder,
            root,
            checked: Instant::now(),
            written: None,
            failure_told: false,
        }
    }

    pub(super) fn discard(&mut self) {
        self.slot.discard();
        self.written = None;
    }

    #[cfg(test)]
    pub(super) fn make_due(&mut self) {
        self.checked = Instant::now().checked_sub(INTERVAL).expect("the clock has run long enough");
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

    /// Writes a recovery copy once the interval has passed.
    pub(super) fn autosave_if_due(&mut self) {
        if self.autosave.as_ref().is_some_and(|a| a.checked.elapsed() >= INTERVAL) {
            self.autosave_now();
        }
    }

    /// Brings the recovery copy up to date. Also called before things that are
    /// most likely to crash, such as loading a plugin. Returns false if there
    /// was work to keep and it could not be written.
    pub(super) fn autosave_now(&mut self) -> bool {
        if self.autosave.is_none() {
            return false;
        }
        if !self.session.is_dirty() {
            if let Some(autosave) = &mut self.autosave {
                autosave.checked = Instant::now();
                autosave.discard();
            }
            return true;
        }
        self.capture_plugins();
        let Some(autosave) = &mut self.autosave else { return false };
        autosave.checked = Instant::now();
        let current = (self.session.path.clone(), self.session.project.clone());
        if autosave.written.as_ref() == Some(&current) {
            return true;
        }
        match autosave.slot.write(&current.1, current.0.as_deref()) {
            Ok(()) => {
                autosave.written = Some(current);
                autosave.failure_told = false;
                true
            }
            Err(e) => {
                // Said once, not every thirty seconds.
                if !std::mem::replace(&mut autosave.failure_told, true) {
                    self.report_error(format!("Autosave failed: {e}. Save your project yourself."));
                }
                false
            }
        }
    }

    fn restore(&mut self, orphan: Orphan) {
        let copy = orphan.copy.clone();
        self.replace_session(Session::restored(copy.project, copy.original));
        // The old copy goes only once this run holds the work in its own.
        if self.autosave_now() {
            orphan.delete();
        }
        self.info("Unsaved work restored. Save it to keep it.");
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
                ui.add(egui::Label::new(RichText::new(place).size(12.0).color(theme::c().dim)).truncate()).on_hover_text(place);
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
