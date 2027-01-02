//! Keeping a song's audio with the song: copying it into the project folder,
//! and finding files the project has lost.

use super::controls::{self, Btn};
use super::dialogs::{Dialog, Pending};
use super::{App, theme};
use crate::session::Relink;
use eframe::egui::{self, Id, RichText};
use ld_core::home::ProjectFolder;
use ld_core::fingerprint::{self, Fingerprint};
use ld_core::{Media, files};
use ld_media::{IMPORT_EXTENSIONS, Probe, probe};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// How far apart two lengths can be and still be taken for one file, in
/// seconds. A compressed file's header is not exact.
const SAME_LENGTH: f64 = 0.1;

// ---- copying into the project folder ------------------------------------

/// Files being copied before the project is saved.
pub(super) struct CollectJob {
    /// Where the project will be saved.
    save_to: PathBuf,
    /// What to do once it is, when saving was a step towards something else.
    pub(super) then: Option<Pending>,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    done: Receiver<Collected>,
}

impl CollectJob {
    pub(super) fn save_to(&self) -> &Path {
        &self.save_to
    }
}

impl Drop for CollectJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Collected {
    /// Each file copied, and its copy.
    copies: Vec<(PathBuf, PathBuf)>,
    /// Files that could not be copied, with the reason.
    failed: Vec<(PathBuf, String)>,
}

/// `None` if the job was cancelled.
fn collect(sources: &[PathBuf], home: &ProjectFolder, progress: &AtomicU32, cancel: &AtomicBool) -> Option<Collected> {
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |m| m.len());
    let total = sources.iter().map(|p| size(p)).sum::<u64>().max(1);
    let mut before = 0;
    let mut result = Collected::default();
    for source in sources {
        let mut copied = before;
        let brought = files::bring_in(source, home, &mut |more| {
            copied += more;
            let fraction = (copied as f64 / total as f64).min(1.0) as f32;
            progress.store(fraction.to_bits(), Ordering::Relaxed);
            !cancel.load(Ordering::Relaxed)
        });
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        match brought {
            Ok(copy) => result.copies.push((source.clone(), copy)),
            Err(e) => result.failed.push((source.clone(), e.to_string())),
        }
        before += size(source);
    }
    Some(result)
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl App {
    /// Starts copying the outside files into the folder of `save_to`, if there
    /// are any.
    pub(super) fn start_collect(&mut self, save_to: &Path) -> Option<CollectJob> {
        let home = ProjectFolder::of(save_to);
        let sources = files::outside(&self.session.project, &home);
        if sources.is_empty() {
            return None;
        }
        // A take being recorded is finished, and copied once it has loaded.
        if self.recording_from.is_some() {
            self.stop();
        }
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, done) = channel();
        let (shown, stopped) = (progress.clone(), cancel.clone());
        std::thread::spawn(move || {
            if let Some(result) = collect(&sources, &home, &shown, &stopped) {
                let _ = sender.send(result);
            }
        });
        Some(CollectJob { save_to: save_to.to_path_buf(), then: None, progress, cancel, done })
    }

    /// Points the project at the copies and saves it.
    fn finish_collect(&mut self, job: &mut CollectJob, result: Collected, ctx: &egui::Context) {
        for (from, to) in &result.copies {
            self.audio.alias(from, to);
        }
        // Anything the user did while copying is still its own undo step.
        self.session.move_media(&result.copies);
        if !self.store_project(job.save_to.clone()) {
            // It may have asked what to do about a change on disk.
            if let Some(Dialog::Changed(question)) = &mut self.dialog {
                question.then = job.then.take();
            }
            return;
        }
        let copied = count(result.copies.len(), "file");
        let mut message = format!("Saved {}. Copied {copied} into the project folder.", job.save_to.display());
        let lost = files::missing(&self.session.project).len();
        if let Some((path, why)) = result.failed.first() {
            let failed = count(result.failed.len(), "file");
            self.report_error(format!(
                "Saved, but {failed} could not be copied and stayed where it was. {}: {why}",
                file_name(path)
            ));
        } else if lost > 0 {
            message = format!("{message} {} could not be found, so was not copied.", count(lost, "file"));
            self.report_error(message);
        } else {
            self.info(message);
        }
        // After a failed copy Wren stays here, so that the message is seen.
        if let Some(action) = job.then.take().filter(|_| result.failed.is_empty()) {
            self.perform(action, ctx);
        }
    }

    pub(super) fn set_count_in(&mut self, bars: u32) {
        self.settings.count_in_bars = bars;
        if bars > 0 {
            self.count_in_before = bars;
        }
        if cfg!(not(test)) {
            if let Err(e) = self.settings.save() {
                self.report_error(format!("Could not save settings: {e}"));
            }
        }
    }

    pub(super) fn set_copy_imports(&mut self, copy: bool) {
        self.settings.link_imports = !copy;
        // Tests leave the real settings file alone.
        if cfg!(not(test)) {
            if let Err(e) = self.settings.save() {
                self.report_error(format!("Could not save settings: {e}"));
            }
        }
    }
}

pub(super) fn collecting(app: &mut App, ctx: &egui::Context, mut job: CollectJob) -> Option<Dialog> {
    match job.done.try_recv() {
        Ok(result) => {
            app.finish_collect(&mut job, result, ctx);
            // What was waiting for the save may have asked something itself.
            return app.dialog.take();
        }
        Err(TryRecvError::Disconnected) => {
            app.report_error("Copying failed unexpectedly. The project was not saved.");
            return None;
        }
        Err(TryRecvError::Empty) => {}
    }
    let mut cancel = false;
    controls::modal(Id::unique("collecting")).show(ctx, |ui| {
        ui.set_width(340.0);
        ui.heading("Copying audio...");
        ui.label(RichText::new("Into the project folder, before saving.").color(theme::c().dim));
        ui.add_space(8.0);
        let done = f32::from_bits(job.progress.load(Ordering::Relaxed));
        controls::progress(ui, 340.0, done);
        ui.label(RichText::new(format!("{:.0}%", done * 100.0)).color(theme::c().dim));
        controls::footer(ui, |ui| cancel = ui.add(Btn::quiet("Cancel")).clicked());
    });
    if cancel {
        // Dropping the job stops the copying.
        app.info("Saving was cancelled. The project was not saved.");
        return None;
    }
    Some(Dialog::Collecting(job))
}

// ---- lost files ---------------------------------------------------------

pub(super) struct MissingForm {
    /// What was lost when the list was last made.
    files: Vec<PathBuf>,
    /// What the last attempt to find them has to say.
    note: Option<String>,
}

/// How a file compares with what the project remembers of a lost one.
#[derive(Debug, PartialEq)]
enum Likeness {
    Same,
    Different,
    /// The header does not say enough.
    Unknown,
}

fn likeness(lost: &Media, found: &Probe) -> Likeness {
    let length = found.duration.map(|d| (d - lost.duration).abs() <= SAME_LENGTH);
    let rate = found.sample_rate.map(|r| r == lost.sample_rate);
    // The project counts the channels it plays: two at most.
    let channels = found.channels.map(|c| c.min(2) == lost.channels);
    match [length, rate, channels] {
        [Some(true), Some(true), Some(true)] => Likeness::Same,
        known if known.contains(&Some(false)) => Likeness::Different,
        _ => Likeness::Unknown,
    }
}

impl App {
    fn lost_files(&self) -> Vec<Media> {
        files::missing(&self.session.project).into_iter().cloned().collect()
    }

    fn missing_form(&self, note: Option<String>) -> MissingForm {
        MissingForm { files: self.lost_files().into_iter().map(|m| m.path).collect(), note }
    }

    /// After a project is opened, once no other question is being asked.
    pub(super) fn report_missing_files(&mut self) {
        if self.check_files && self.dialog.is_none() {
            self.check_files = false;
            if !self.lost_files().is_empty() {
                self.show_missing_files();
            }
        }
    }

    pub(super) fn show_missing_files(&mut self) {
        self.dialog = Some(Dialog::Missing(self.missing_form(None)));
    }

    /// Plays `chosen` in place of the lost file `lost`, and finds any other
    /// lost files that are beside it. Gives something to tell the user if the
    /// file is not quite the one that was lost.
    pub(super) fn relink_file(&mut self, lost: &Path, chosen: &Path) -> Result<Option<String>, String> {
        let missing = self.lost_files();
        let Some(media) = missing.iter().find(|m| m.path == lost) else { return Ok(None) };
        let chosen = std::path::absolute(chosen).unwrap_or_else(|_| chosen.to_path_buf());
        let found = probe(&chosen).map_err(|e| format!("{}: {e}", file_name(&chosen)))?;
        let differs = likeness(media, &found) == Likeness::Different;
        let note = differs.then(|| {
            format!(
                "{} is not the same as the file that was lost: its length, sample rate or channels differ. \
                 Check the items that play it, or undo.",
                file_name(&chosen)
            )
        });
        let mut links = vec![Relink { from: lost.to_path_buf(), to: chosen.clone(), differs: differs.then_some(found) }];
        let beside = chosen.parent().unwrap_or(Path::new(""));
        for other in missing.iter().filter(|m| m.path != lost) {
            let Some(candidate) = other.path.file_name().map(|name| beside.join(name)) else { continue };
            if candidate.is_file() && probe(&candidate).is_ok_and(|p| likeness(other, &p) == Likeness::Same) {
                links.push(Relink { from: other.path.clone(), to: candidate, differs: None });
            }
        }
        self.apply_relinks(links);
        Ok(note)
    }

    /// Looks for the lost files by name in `folder` and below. Only a file
    /// that matches what was lost is taken. Gives how many were found, and
    /// something to tell the user about those left.
    pub(super) fn relink_from_folder(&mut self, folder: &Path) -> (usize, Option<String>) {
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
        let missing = self.lost_files();
        let names: HashSet<String> = missing.iter().filter_map(|m| files::search_name(&m.path)).collect();
        let candidates = files::find_by_name(&folder, &names);
        // What a file holds says more than its name: a file under another name
        // that holds what was lost is the one, and one with the name but other
        // contents is not taken in its place.
        let wanted: HashSet<Fingerprint> = missing.iter().filter_map(|m| m.fingerprint).collect();
        let by_contents = if wanted.is_empty() { Default::default() } else { fingerprint::find(&folder, &wanted) };
        let mut links = Vec::new();
        let mut unlike = 0;
        for lost in &missing {
            let same = lost.fingerprint.and_then(|print| by_contents.get(&print)).and_then(|found| found.first());
            if let Some(path) = same {
                links.push(Relink { from: lost.path.clone(), to: path.clone(), differs: None });
                continue;
            }
            let Some(found) = files::search_name(&lost.path).and_then(|name| candidates.get(&name)) else { continue };
            let probed: Vec<_> = found.iter().filter_map(|p| Some((p, likeness(lost, &probe(p).ok()?)))).collect();
            // Without a full header to go by, a name is enough only if no
            // other file has it.
            let chosen = probed.iter().find(|(_, l)| *l == Likeness::Same).or(match probed.as_slice() {
                [only @ (_, Likeness::Unknown)] => Some(only),
                _ => None,
            });
            match chosen {
                Some((path, _)) => {
                    links.push(Relink { from: lost.path.clone(), to: (*path).clone(), differs: None });
                }
                None => unlike += 1,
            }
        }
        let found = links.len();
        self.apply_relinks(links);
        let note = if unlike > 0 {
            Some(format!(
                "{} had the right name there but not the right length or format. \
                 To use one anyway, pick it with Find.",
                count(unlike, "file")
            ))
        } else if found == 0 {
            Some("None of the missing files are in that folder.".to_string())
        } else {
            None
        };
        (found, note)
    }

    fn apply_relinks(&mut self, links: Vec<Relink>) {
        if links.is_empty() {
            return;
        }
        self.found_files.extend(links.iter().map(|l| l.to.clone()));
        for link in &links {
            self.failed.remove(&link.from);
            self.failed.remove(&link.to);
        }
        self.session.relink(&links);
    }

    /// Tries the lost files again where they are expected, for a drive that
    /// has been plugged in again, say.
    pub(super) fn look_for_files_again(&mut self) {
        let paths: Vec<PathBuf> = self.session.project.media.iter().map(|m| m.path.clone()).collect();
        for path in paths {
            if path.is_file() {
                self.failed.remove(&path);
            }
        }
    }
}

enum Choice {
    Find(PathBuf),
    Search,
    Again,
    Close,
}

pub(super) fn missing_files(app: &mut App, ctx: &egui::Context, mut form: MissingForm) -> Option<Dialog> {
    let mut choice = None;
    let modal = controls::modal(Id::unique("missing-files")).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.heading("Missing files");
        ui.label("The song cannot find this audio. Items that play it are silent until it is found.");
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
            for path in &form.files {
                controls::note(ui, |ui| {
                    ui.horizontal(|ui| {
                        // The button takes its room at the right first.
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(Btn::soft("Find...")).clicked() {
                                choice = Some(Choice::Find(path.clone()));
                            }
                            let place = path.display().to_string();
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.add(egui::Label::new(file_name(path)).truncate());
                                controls::path(ui, &place, 12.0, theme::c().dim);
                            });
                        });
                    });
                });
            }
        });
        if let Some(note) = &form.note {
            ui.add_space(6.0);
            ui.label(RichText::new(note).color(theme::c().warn));
        }
        controls::footer(ui, |ui| {
            if ui.add(Btn::main("Search a folder...")).on_hover_text("Looks for them by name and by what is in them, in folders inside it too").clicked() {
                choice = Some(Choice::Search);
            }
            if ui.add(Btn::soft("Look again")).on_hover_text("After plugging a drive back in, say").clicked() {
                choice = Some(Choice::Again);
            }
            if ui.add(Btn::quiet("Close")).clicked() {
                choice = Some(Choice::Close);
            }
        });
    });
    let choice = choice.or_else(|| modal.should_close().then_some(Choice::Close));
    let note = match choice {
        None => return Some(Dialog::Missing(form)),
        Some(Choice::Close) => return app.offer_copy_of_found(),
        Some(Choice::Find(lost)) => {
            let mut picker = rfd::FileDialog::new()
                .set_title(format!("Find {}", file_name(&lost)))
                .add_filter("Audio files", IMPORT_EXTENSIONS);
            // Starts where the file was, if that folder is still there.
            if let Some(folder) = lost.parent().filter(|f| f.is_dir()) {
                picker = picker.set_directory(folder);
            }
            let Some(chosen) = picker.pick_file() else { return Some(Dialog::Missing(form)) };
            app.relink_file(&lost, &chosen).unwrap_or_else(Some)
        }
        Some(Choice::Search) => {
            let Some(folder) = rfd::FileDialog::new().pick_folder() else { return Some(Dialog::Missing(form)) };
            app.relink_from_folder(&folder).1
        }
        Some(Choice::Again) => {
            app.look_for_files_again();
            None
        }
    };
    form = app.missing_form(note);
    if !form.files.is_empty() {
        return Some(Dialog::Missing(form));
    }
    match form.note {
        Some(note) => app.report_error(note),
        None => app.info("All the files are found."),
    }
    app.offer_copy_of_found()
}

// ---- copying what was found ----------------------------------------------

/// The question whether to copy found files into the project.
pub(super) struct CopyFound {
    /// The files found, outside the project's folder.
    found: Vec<PathBuf>,
    /// All the files the song plays from outside it, which copying takes in.
    all: usize,
}

impl CopyFound {
    pub(super) fn new(found: Vec<PathBuf>, all: usize) -> Self {
        CopyFound { found, all }
    }
}

impl App {
    /// After files were found again: asks whether to copy those that lie
    /// outside the project's folder into it. Nothing is asked about a project
    /// without a folder yet, nor twice about the same files.
    pub(super) fn offer_copy_of_found(&mut self) -> Option<Dialog> {
        let found = std::mem::take(&mut self.found_files);
        let path = self.session.path.clone()?;
        let outside = files::outside(&self.session.project, &ProjectFolder::of(&path));
        let found: Vec<PathBuf> = outside.iter().filter(|p| found.contains(p)).cloned().collect();
        (!found.is_empty()).then(|| Dialog::CopyFound(CopyFound::new(found, outside.len())))
    }
}

pub(super) fn copy_found(app: &mut App, ctx: &egui::Context, offer: CopyFound) -> Option<Dialog> {
    #[derive(PartialEq)]
    enum Answer {
        Copy,
        Leave,
    }
    let mut answer = None;
    let modal = controls::modal(Id::unique("copy-found")).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.heading("Copy the found files into the project?");
        ui.label(format!(
            "{} outside the project's folder. The song stops playing it if it is moved or renamed again.",
            if offer.found.len() == 1 { "One of the files you found is" } else { "Some of the files you found are" }
        ));
        ui.add_space(6.0);
        controls::note(ui, |ui| {
            for path in offer.found.iter().take(5) {
                ui.add(egui::Label::new(file_name(path)).truncate());
            }
            if offer.found.len() > 5 {
                ui.label(RichText::new(format!("and {} more", offer.found.len() - 5)).color(theme::c().dim));
            }
        });
        ui.add_space(6.0);
        let more = if offer.all > offer.found.len() { format!(" Copying takes in all {} that lie outside it.", offer.all) } else { String::new() };
        ui.label(RichText::new(format!("The originals stay where they are.{more} The project is saved afterwards.")).color(theme::c().dim));
        controls::footer(ui, |ui| {
            if ui.add(Btn::main("Copy and save")).clicked() {
                answer = Some(Answer::Copy);
            }
            if ui.add(Btn::quiet("Not now")).clicked() {
                answer = Some(Answer::Leave);
            }
        });
    });
    let answer = answer.or_else(|| modal.should_close().then_some(Answer::Leave));
    match answer {
        None => Some(Dialog::CopyFound(offer)),
        Some(Answer::Leave) => None,
        Some(Answer::Copy) => {
            app.collect_files();
            app.dialog.take()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_found_file_is_compared_by_length_rate_and_channels() {
        let lost = Media {
            id: Default::default(),
            mix_down: false,
            path: "a.wav".into(),
            name: "a".into(),
            duration: 2.0,
            channels: 2,
            sample_rate: 48_000,
            fingerprint: None,
        };
        let found = |duration, sample_rate, channels| likeness(&lost, &Probe { duration, sample_rate, channels });
        assert_eq!(found(Some(2.02), Some(48_000), Some(2)), Likeness::Same);
        assert_eq!(found(Some(2.0), Some(48_000), Some(6)), Likeness::Same, "two of its channels are played");
        assert_eq!(found(Some(3.0), Some(48_000), Some(2)), Likeness::Different);
        assert_eq!(found(Some(2.0), Some(44_100), Some(2)), Likeness::Different);
        assert_eq!(found(None, Some(48_000), Some(2)), Likeness::Unknown);
        assert_eq!(found(None, Some(48_000), Some(1)), Likeness::Different);
    }
}
