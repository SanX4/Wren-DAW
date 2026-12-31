//! File > Pack project: the song and its audio in one file, and opening one
//! again into a project folder of its own. Also the question that offers to
//! save a project first, for what needs a folder to work on.

use super::controls::{self, Btn};
use super::dialogs::{Dialog, Pending};
use super::new_project::Form;
use super::{App, theme};
use eframe::egui::{self, Id, RichText};
use ld_core::files;
use ld_core::home::ProjectFolder;
use ld_core::pack::{self, PackError, Packed, Unpacked};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

enum Finished {
    Packed(PathBuf, Packed),
    Unpacked(Unpacked),
    Failed(String),
    Stopped,
}

/// Packing or unpacking, on a thread of its own.
pub(super) struct Job {
    packing: bool,
    /// What it is about: the file made, or the file opened.
    file: PathBuf,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    done: Receiver<Finished>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn megabytes(bytes: u64) -> String {
    if bytes >= 1 << 30 { format!("{:.1} GB", bytes as f64 / f64::from(1u32 << 30)) } else { format!("{:.1} MB", bytes as f64 / f64::from(1u32 << 20)) }
}

/// Runs `work` on a thread, which is told how far it is and whether to go on.
fn spawn(
    packing: bool,
    file: PathBuf,
    total: u64,
    work: impl FnOnce(&mut dyn FnMut(u64) -> bool) -> Finished + Send + 'static,
) -> Job {
    let progress = Arc::new(AtomicU32::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let (sender, done) = channel();
    let (shown, stopped) = (progress.clone(), cancel.clone());
    std::thread::spawn(move || {
        let mut so_far = 0;
        let finished = work(&mut |more| {
            so_far += more;
            let fraction = (so_far as f64 / total.max(1) as f64).min(1.0) as f32;
            shown.store(fraction.to_bits(), Ordering::Relaxed);
            !stopped.load(Ordering::Relaxed)
        });
        let _ = sender.send(finished);
    });
    Job { packing, file, progress, cancel, done }
}

fn finished(result: Result<Finished, PackError>) -> Finished {
    match result {
        Ok(done) => done,
        Err(PackError::Stopped) => Finished::Stopped,
        Err(e) => Finished::Failed(e.to_string()),
    }
}

impl App {
    /// What the project is called, for a pack of it.
    fn project_name(&self) -> String {
        match self.session.path.as_deref() {
            Some(file) => {
                let home = ProjectFolder::of(file);
                let named = if home.is_sorted() { home.root().file_name() } else { file.file_stem() };
                named.map(|n| n.to_string_lossy().into_owned())
            }
            None => None,
        }
        .unwrap_or_else(|| ld_core::home::UNTITLED.to_string())
    }

    /// File > Pack project: asks for the file, then packs.
    pub(super) fn pack_project(&mut self) {
        if self.recording_from.is_some() {
            self.report_error("Stop recording before packing the project.");
            return;
        }
        self.capture_plugins();
        self.session.checkpoint();
        let mut picker = rfd::FileDialog::new()
            .set_title("Pack project")
            .add_filter("Wren pack", &[pack::EXTENSION])
            .set_file_name(format!("{}.{}", self.project_name(), pack::EXTENSION));
        if let Some(folder) = self.session.path.as_deref().map(|f| ProjectFolder::of(f).shelf().to_path_buf()).filter(|f| f.is_dir()) {
            picker = picker.set_directory(folder);
        }
        if let Some(target) = picker.save_file() {
            self.start_pack(target);
        }
    }

    /// Packs the open project, as it is now, into `target`.
    pub(super) fn start_pack(&mut self, mut target: PathBuf) {
        if target.extension().is_none_or(|e| !e.eq_ignore_ascii_case(pack::EXTENSION)) {
            let mut name = target.into_os_string();
            name.push(".");
            name.push(pack::EXTENSION);
            target = PathBuf::from(name);
        }
        let project = self.session.project.clone();
        let name = self.project_name();
        let total = files::used_media(&project).iter().filter_map(|m| std::fs::metadata(&m.path).ok()).map(|m| m.len()).sum();
        let into = target.clone();
        let job = spawn(true, target.clone(), total, move |progress| {
            finished(pack::pack(&project, &name, &into, progress).map(|packed| Finished::Packed(into.clone(), packed)))
        });
        self.dialog = Some(Dialog::Packing(job));
    }

    /// Unpacks into the folder the form says, and then opens the project.
    pub(super) fn start_unpack(&mut self, file: PathBuf, form: Form) -> Dialog {
        let (location, name) = (form.location.clone(), form.name.clone());
        let total = std::fs::metadata(&file).map_or(0, |m| m.len());
        let from = file.clone();
        Dialog::Packing(spawn(false, file, total, move |progress| {
            finished(pack::unpack(&from, &location, &name, progress).map(Finished::Unpacked))
        }))
    }

    /// Asks to save the project before `action`, which needs its folder.
    pub(super) fn ask_to_save_first(&mut self, action: Pending, what: &'static str) {
        self.dialog = Some(Dialog::SaveFirst(SaveFirst { action, what }));
    }
}

pub(super) fn packing(app: &mut App, ctx: &egui::Context, job: Job) -> Option<Dialog> {
    match job.done.try_recv() {
        Ok(Finished::Packed(target, packed)) => {
            let mut message = format!("Packed {} file(s), {}, into {}.", packed.files, megabytes(packed.bytes), target.display());
            if !packed.missing.is_empty() {
                message = format!("{message} {} file(s) the song plays could not be found, so are not in it.", packed.missing.len());
                app.report_error(message);
            } else {
                app.info(message);
            }
        }
        Ok(Finished::Unpacked(done)) => {
            app.load_project(&done.file);
            app.info(format!("Unpacked {} file(s) into {}.", done.files, done.root.display()));
        }
        Ok(Finished::Failed(why)) => {
            let what = if job.packing { "Could not pack the project" } else { "Could not unpack" };
            app.report_error(format!("{what}: {why}"));
        }
        Ok(Finished::Stopped) => app.info(if job.packing { "Packing was stopped. The file was not made." } else { "Unpacking was stopped. Nothing was kept." }),
        Err(TryRecvError::Disconnected) => app.report_error("It failed unexpectedly. Nothing was kept."),
        Err(TryRecvError::Empty) => {
            let mut cancel = false;
            controls::modal(Id::unique("packing")).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.heading(if job.packing { "Packing project..." } else { "Unpacking project..." });
                ui.add(egui::Label::new(RichText::new(file_name(&job.file)).color(theme::c().dim)).truncate());
                ui.add_space(8.0);
                let done = f32::from_bits(job.progress.load(Ordering::Relaxed));
                controls::progress(ui, 380.0, done);
                ui.label(RichText::new(format!("{:.0}%", done * 100.0)).color(theme::c().dim));
                controls::footer(ui, |ui| cancel = ui.add(Btn::quiet("Cancel")).clicked());
            });
            ctx.request_repaint();
            if cancel {
                // The thread stops and says so.
                job.cancel.store(true, Ordering::Relaxed);
            }
            return Some(Dialog::Packing(job));
        }
    }
    None
}

/// The question that offers to save the project first.
pub(super) struct SaveFirst {
    action: Pending,
    what: &'static str,
}

pub(super) fn save_first(app: &mut App, ctx: &egui::Context, question: SaveFirst) -> Option<Dialog> {
    let (mut save, mut cancel) = (false, false);
    let modal = controls::modal(Id::unique("save-first")).show(ctx, |ui| {
        ui.set_width(400.0);
        ui.heading("Save the project first?");
        ui.label(format!("{} works on a project's folder, and this project has none yet.", question.what));
        ui.label(RichText::new("Wren saves it into a folder of its own, and then goes on.").color(theme::c().dim));
        controls::footer(ui, |ui| {
            save = ui.add(Btn::main("Save...")).clicked();
            cancel = ui.add(Btn::quiet("Cancel")).clicked();
        });
    });
    if cancel || modal.should_close() {
        return None;
    }
    if !save {
        return Some(Dialog::SaveFirst(question));
    }
    app.name_and_save(false);
    if let Some(Dialog::NewProject(form)) = &mut app.dialog {
        form.carry_on_with(question.action);
    }
    app.dialog.take()
}
