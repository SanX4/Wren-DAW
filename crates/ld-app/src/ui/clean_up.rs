//! File > Clean up project folder: the audio in the project's folders that
//! nothing needs any more, to send to the Recycle Bin.
//!
//! A file stays if any version of the project in its folder names it, or the
//! open project, an undo step, the clipboard, the recovery copy, a copy an
//! earlier run left to be restored later, or another project Wren knows of. If a version cannot be read, nothing is offered.

use super::controls::{self, Btn};
use super::dialogs::Dialog;
use super::{App, theme};
use crate::clock::date_of;
use crate::trash;
use eframe::egui::{self, Id, RichText};
use ld_core::Project;
use ld_core::files::{self, CleanUp, Unused};
use ld_core::home::ProjectFolder;
use ld_media::IMPORT_EXTENSIONS;
use std::path::{Path, PathBuf};

pub(super) struct CleanUpForm {
    /// The project file it was worked out for.
    file: PathBuf,
    found: CleanUp,
    /// Which of the files are to go, in the order found lists them.
    ticked: Vec<bool>,
    /// The drive has no Recycle Bin, so nothing can go.
    no_bin: bool,
}

impl CleanUpForm {
    fn unused(&self) -> &[Unused] {
        match &self.found {
            CleanUp::Unused(found) => found,
            CleanUp::Unreadable(_) => &[],
        }
    }

    /// The files offered, for tests.
    #[cfg(test)]
    pub(super) fn listed(&self) -> Vec<PathBuf> {
        self.unused().iter().map(|u| u.path.clone()).collect()
    }

    fn chosen(&self) -> Vec<PathBuf> {
        self.unused().iter().zip(&self.ticked).filter(|(_, on)| **on).map(|(u, _)| u.path.clone()).collect()
    }
}

impl App {
    /// Works out what the project's folder holds that nothing needs, and shows
    /// it. Nothing is moved until the user says so.
    pub(super) fn show_clean_up(&mut self) {
        if self.recording_from.is_some() {
            self.report_error("Stop recording before cleaning up the project folder.");
            return;
        }
        if self.loader.pending() > 0 {
            self.report_error("Files are still being read into the project. Try again once they are in.");
            return;
        }
        let Some(file) = self.session.path.clone().filter(|p| p.is_file()) else {
            self.report_error("Save the project first: until then it has no folder to clean up.");
            return;
        };
        self.dialog = Some(Dialog::CleanUp(self.clean_up_form(file)));
    }

    fn clean_up_form(&self, file: PathBuf) -> CleanUpForm {
        // Other projects Wren knows of may use files from this folder.
        let known: Vec<Project> = self
            .settings
            .practice_songs
            .iter()
            .map(|e| e.project.as_path())
            .chain(self.settings.last_project.as_deref())
            .filter(|p| p.parent() != file.parent())
            .filter_map(|p| ld_core::persist::load(p).ok())
            .collect();
        let kept = self.autosave.as_ref().map_or_else(Vec::new, |a| a.kept_for_later());
        let mut keep = self.session.every_project();
        keep.extend(&known);
        keep.extend(&kept);
        keep.extend(self.autosave.as_ref().and_then(|a| a.written()));
        let mut clipboard = Project::default();
        for path in self.session.clipboard_files() {
            clipboard.add_media(path, 0.0, 1, 48_000);
        }
        keep.push(&clipboard);
        let found = files::unused_audio(&file, &keep, IMPORT_EXTENSIONS);
        let count = match &found {
            CleanUp::Unused(list) => list.len(),
            CleanUp::Unreadable(_) => 0,
        };
        let no_bin = count > 0 && !trash::has_recycle_bin(&file);
        CleanUpForm { file, found, ticked: vec![true; count], no_bin }
    }
}

enum Choice {
    Remove,
    Close,
}

pub(super) fn show(app: &mut App, ctx: &egui::Context, mut form: CleanUpForm) -> Option<Dialog> {
    let mut choice = None;
    let t = theme::c();
    let modal = controls::modal(Id::unique("clean-up")).show(ctx, |ui| {
        ui.set_width(500.0);
        ui.heading("Clean up project folder");
        let folder = ProjectFolder::of(&form.file);
        let place = folder.root().display().to_string();
        ui.add(egui::Label::new(RichText::new(&place).size(12.0).color(t.dim)).truncate()).on_hover_text(&place);
        ui.add_space(6.0);
        match &form.found {
            CleanUp::Unreadable(why) => {
                ui.label(
                    "A version of this project could not be read, so Wren cannot tell which files it needs. \
                     Nothing is offered until it can be read:",
                );
                ui.add_space(4.0);
                for (path, reason) in why {
                    controls::note(ui, |ui| {
                        ui.add(egui::Label::new(file_name(path)).truncate());
                        ui.add(egui::Label::new(RichText::new(reason).size(12.0).color(t.red_text)).wrap());
                    });
                }
            }
            CleanUp::Unused(list) if list.is_empty() => {
                ui.label("Every audio file here is used by the project, one of its saved versions or an undo step.");
            }
            CleanUp::Unused(list) => {
                ui.label(
                    "No version of this project, no undo step and no other project Wren knows of uses these \
                     audio files. They go to the Recycle Bin, so you can put them back.",
                );
                ui.add_space(6.0);
                let list = list.clone();
                egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    for (unused, on) in list.iter().zip(form.ticked.iter_mut()) {
                        controls::note(ui, |ui| {
                            ui.horizontal(|ui| {
                                let name = file_name(&unused.path);
                                controls::check(ui, on, "").on_hover_text(format!("Move {name} to the Recycle Bin"));
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.add(egui::Label::new(&name).truncate());
                                    let within = unused.path.parent().and_then(|p| p.strip_prefix(folder.root()).ok());
                                    let mut detail = within.map_or_else(String::new, |w| w.display().to_string());
                                    detail = format!("{detail} · {}", size(unused.bytes));
                                    if let Some(when) = unused.modified {
                                        detail = format!("{detail} · {}", date_of(when));
                                    }
                                    let full = unused.path.display().to_string();
                                    ui.add(egui::Label::new(RichText::new(detail).size(12.0).color(t.dim)).truncate())
                                        .on_hover_text(full);
                                });
                            });
                        });
                    }
                });
                let chosen = form.chosen();
                let bytes: u64 = form.unused().iter().zip(&form.ticked).filter(|(_, on)| **on).map(|(u, _)| u.bytes).sum();
                ui.add_space(6.0);
                let words = if form.no_bin {
                    "This drive has no Recycle Bin, so Wren will not remove anything from it.".to_string()
                } else {
                    format!("{} chosen, {}.", count(chosen.len(), "file"), size(bytes))
                };
                let color = if form.no_bin { t.warn } else { t.dim };
                ui.label(RichText::new(words).color(color));
            }
        }
        controls::footer(ui, |ui| {
            let can = !form.no_bin && !form.chosen().is_empty();
            if !form.unused().is_empty() && ui.add_enabled(can, Btn::main("Move to Recycle Bin")).clicked() {
                choice = Some(Choice::Remove);
            }
            if ui.add(Btn::quiet("Close")).clicked() {
                choice = Some(Choice::Close);
            }
        });
    });
    let choice = choice.or_else(|| modal.should_close().then_some(Choice::Close));
    match choice {
        None => Some(Dialog::CleanUp(form)),
        Some(Choice::Close) => None,
        Some(Choice::Remove) => {
            // Worked out again: the project may have changed since it was shown.
            let fresh = app.clean_up_form(form.file.clone());
            let still: Vec<PathBuf> = form.chosen().into_iter().filter(|p| fresh.unused().iter().any(|u| u.path == *p)).collect();
            match trash::to_recycle_bin(&still) {
                Ok(left) => {
                    let moved = still.len() - left.len();
                    if left.is_empty() {
                        app.info(format!("Moved {} to the Recycle Bin.", count(moved, "file")));
                    } else {
                        app.report_error(format!(
                            "Moved {} to the Recycle Bin. {} stayed where it was.",
                            count(moved, "file"),
                            count(left.len(), "file")
                        ));
                    }
                }
                Err(why) => app.report_error(format!("Nothing was moved. {why}")),
            }
            None
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} bytes"),
        1_000..1_000_000 => format!("{:.0} KB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn sizes_read_as_people_say_them() {
        assert_eq!(size(512), "512 bytes");
        assert_eq!(size(4_200_000), "4.2 MB");
        assert_eq!(size(1_250_000_000), "1.25 GB");
    }
}
