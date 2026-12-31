//! The window that names a project and gives it a folder of its own: for File >
//! New project, and for the first save of work begun without one.

use super::controls::{self, Btn, Icon};
use super::dialogs::{Dialog, Pending};
use super::{App, theme};
use crate::session::Session;
use crate::settings::documents_dir;
use eframe::egui::{self, Align2, Id, Key, Pos2, RichText, Sense, Stroke, Ui, Vec2};
use crate::session::moved_to;
use ld_core::home::{self, IMPORTED_FOLDER, ProjectFolder, RECORDINGS_FOLDER, SAVES_FOLDER, UNTITLED};
use ld_core::{MAX_TEMPO_BPM, MIN_TEMPO_BPM, TimeSignature, persist};
use std::path::PathBuf;

const WIDTH: f32 = 460.0;
/// How long the window takes to come up, in seconds, and from how far below.
const RISE: f64 = 0.22;
const RISE_FROM: f32 = 14.0;

/// What the name is for.
pub(super) enum Purpose {
    New { tempo: f64, signature: TimeSignature },
    /// Saving work that has no file yet.
    Save {
        /// Copy outside audio in even when that is switched off.
        collect: bool,
        /// What to do once it is saved, when that was a step towards it.
        then: Option<Pending>,
        /// A project from before Wren 0.7 is being given the folders by
        /// copying: its own file and audio stay where they are.
        folders: bool,
    },
    /// A packed project becomes a project folder of its own.
    Unpack { pack: PathBuf },
    /// A new name for the project saved at `file`.
    Rename {
        file: PathBuf,
        /// Its name now.
        before: String,
        /// It has a folder of its own, which takes the name too.
        sorted: bool,
    },
}

pub(super) struct Form {
    pub(super) purpose: Purpose,
    pub(super) name: String,
    /// The folder that the project's own folder goes in.
    pub(super) location: PathBuf,
    /// What the name is made from while it is the one that was offered.
    base: String,
    /// The name is still the one that was offered.
    offered: bool,
    /// Why this name cannot be used here.
    problem: Option<String>,
    opened: Option<f64>,
    /// The name has had the keyboard.
    started: bool,
}

impl Form {
    fn new(purpose: Purpose, location: PathBuf) -> Self {
        Form::called(purpose, location, UNTITLED)
    }

    /// For a name that begins as `base`, or as the first of `base 2`, `base 3`
    /// that is free.
    fn called(purpose: Purpose, location: PathBuf, base: &str) -> Self {
        let name = home::free_name(&location, base);
        Form { purpose, name, location, base: base.to_string(), offered: true, problem: None, opened: None, started: false }
    }

    /// For renaming the project saved at `file`.
    fn rename(file: PathBuf) -> Self {
        let home = ProjectFolder::of(&file);
        let sorted = file.parent().is_some_and(|f| f != home.root());
        let before = if sorted {
            home.root().file_name().map(|n| n.to_string_lossy().into_owned())
        } else {
            file.file_stem().map(|n| n.to_string_lossy().into_owned())
        }
        .unwrap_or_default();
        let location = if sorted { home.shelf().to_path_buf() } else { home.root().to_path_buf() };
        let name = before.clone();
        let purpose = Purpose::Rename { file, before, sorted };
        Form { purpose, name, location, base: String::new(), offered: false, problem: None, opened: None, started: false }
    }

    /// The name has not been changed yet.
    fn unchanged(&self) -> bool {
        matches!(&self.purpose, Purpose::Rename { before, .. } if self.name.trim() == before)
    }

    /// Has `action` done once the project is saved.
    pub(super) fn carry_on_with(&mut self, action: Pending) {
        if let Purpose::Save { then, .. } = &mut self.purpose {
            *then = Some(action);
        }
    }

    /// The project's own folder.
    fn root(&self) -> PathBuf {
        self.location.join(self.name.trim())
    }

    pub(super) fn check(&mut self) {
        let name = self.name.trim();
        // Another name for the same thing, as Windows sees it.
        let same = |other: &str| other.to_lowercase() == name.to_lowercase();
        self.problem = match (home::name_problem(&self.name), &self.purpose) {
            (Some(problem), _) => Some(problem.to_string()),
            (None, Purpose::Rename { before, .. }) if same(before) => None,
            (None, Purpose::Rename { file, sorted: false, .. }) => {
                let taken = file.with_file_name(format!("{name}.{}", persist::PROJECT_EXTENSION)).symlink_metadata().is_ok();
                taken.then(|| "There is a project file with that name here already.".to_string())
            }
            (None, Purpose::Rename { .. }) => {
                self.root().symlink_metadata().is_ok().then(|| "There is a folder with that name here already.".to_string())
            }
            (None, _) if home::is_taken(&self.root()) => Some("There is a folder with that name here already.".to_string()),
            (None, _) => None,
        };
    }

    fn move_to(&mut self, location: PathBuf) {
        self.location = location;
        if self.offered {
            self.name = home::free_name(&self.location, &self.base);
        }
        self.check();
    }
}

impl App {
    pub(super) fn name_new_project(&mut self) {
        let usual = Session::new().project;
        let purpose = Purpose::New { tempo: usual.tempo_bpm, signature: usual.time_signature };
        self.dialog = Some(Dialog::NewProject(Form::new(purpose, self.projects_dir())));
    }

    /// File > Rename project: a new name for the project and its folder.
    pub(super) fn name_anew(&mut self) {
        if self.recording_from.is_some() {
            self.report_error("Stop recording before renaming the project.");
            return;
        }
        match self.session.path.clone().filter(|p| p.is_file()) {
            Some(file) => self.dialog = Some(Dialog::NewProject(Form::rename(file))),
            None => self.ask_to_save_first(Pending::Rename, "Renaming a project"),
        }
    }

    /// Gives the project and its folder the name `name`, and points everything
    /// that knew the old place at the new one.
    pub(super) fn rename_project(&mut self, name: &str) -> Result<(), String> {
        if self.recording_from.is_some() {
            return Err("Stop recording first.".to_string());
        }
        let Some(file) = self.session.path.clone() else { return Err("Save the project first.".to_string()) };
        // A folder cannot be renamed while a file in it is held open.
        self.on_disk.let_go();
        let done = home::rename(&file, name)?;
        self.on_disk.renamed(&done.file);
        if let Some((from, to)) = &done.folder {
            // What is read already need not be read again.
            for media in &self.session.project.media {
                if let Some(moved) = moved_to(&media.path, from, to) {
                    self.audio.alias(&media.path, &moved);
                }
            }
            self.session.move_folder(from, to);
            self.failed.retain(|path, _| moved_to(path, from, to).is_none());
            self.audio.forget_others(&self.session.project);
        }
        self.session.path = Some(done.file.clone());
        let mut changed = self.settings.song_moved(&file, &done.file);
        if self.settings.last_project.as_ref() == Some(&file) {
            self.settings.last_project = Some(done.file.clone());
            changed = true;
        }
        // Tests leave the real settings file alone.
        if changed && cfg!(not(test)) {
            if let Err(e) = self.settings.save() {
                self.report_error(format!("Could not save settings: {e}"));
            }
        }
        // The recovery copy says where the project is now.
        if self.session.is_dirty() {
            self.autosave_now();
        }
        self.info(format!("Renamed the project to {}", name.trim()));
        Ok(())
    }

    pub(super) fn name_and_save(&mut self, collect: bool) {
        let purpose = Purpose::Save { collect, then: None, folders: false };
        self.dialog = Some(Dialog::NewProject(Form::new(purpose, self.projects_dir())));
    }

    /// File > Give project its folders: the project and its audio are copied
    /// into a new folder with the three folders, and the project goes on there.
    /// Nothing is moved, changed or removed where it is now.
    pub(super) fn give_folders(&mut self) {
        if self.recording_from.is_some() {
            self.report_error("Stop recording first.");
            return;
        }
        let Some(file) = self.session.path.clone().filter(|p| p.is_file()) else {
            self.ask_to_save_first(Pending::Folders, "Giving a project its folders");
            return;
        };
        if ProjectFolder::of(&file).is_sorted() {
            self.info("This project has its folders already.");
            return;
        }
        self.capture_plugins();
        self.session.checkpoint();
        self.offer_folders(&file);
    }

    /// The window that names the new folder for the project saved at `file`.
    pub(super) fn offer_folders(&mut self, file: &std::path::Path) {
        let base = song_project_name(file);
        let purpose = Purpose::Save { collect: true, then: None, folders: true };
        self.dialog = Some(Dialog::NewProject(Form::called(purpose, self.projects_dir(), &base)));
    }

    /// Asks where to unpack the pack `file`, and under what name.
    pub(super) fn open_pack(&mut self, file: PathBuf) {
        let base = ld_core::pack::folder_name(&file);
        let base = if home::name_problem(&base).is_none() { base } else { "Unpacked".to_string() };
        let purpose = Purpose::Unpack { pack: file };
        self.dialog = Some(Dialog::NewProject(Form::called(purpose, self.projects_dir(), &base)));
    }

    /// Where new projects go: the folder chosen last, while it is there.
    pub(super) fn projects_dir(&self) -> PathBuf {
        self.settings.projects_dir.clone().filter(|f| f.is_dir()).unwrap_or_else(documents_dir)
    }

    /// Makes a project of its own for the song `file`, named after it, where
    /// new projects go, and opens the song in it. The project is saved now and
    /// again once the song is read.
    pub(super) fn new_song_project(&mut self, file: PathBuf) {
        let location = self.projects_dir();
        let root = location.join(home::free_name(&location, &song_project_name(&file)));
        let path = match home::create(&root) {
            Ok(path) => std::path::absolute(&path).unwrap_or(path),
            Err(e) => {
                self.report_error(format!("Could not make a folder for the song: {e}"));
                return;
            }
        };
        let project = Session::new().project;
        if let Err(e) = persist::save(&project, &path) {
            home::remove_if_empty(&root);
            self.report_error(format!("Could not save the song's project: {e}"));
            return;
        }
        self.replace_session(Session::open(project, Some(path)));
        self.remember_project();
        self.save_when_song_read = true;
        self.open_song_file(file);
    }

    /// Makes the folders and the project in them. Gives the form back if that
    /// did not work, with the reason in it.
    pub(super) fn make_project(&mut self, mut form: Form, ctx: &egui::Context) -> Option<Dialog> {
        form.check();
        if form.problem.is_some() {
            return Some(Dialog::NewProject(form));
        }
        if let Purpose::Rename { .. } = &form.purpose {
            if form.unchanged() {
                return None;
            }
            return match self.rename_project(&form.name) {
                Ok(()) => None,
                Err(problem) => {
                    form.problem = Some(problem);
                    Some(Dialog::NewProject(form))
                }
            };
        }
        if let Purpose::Unpack { pack } = &form.purpose {
            let pack = pack.clone();
            self.settings.projects_dir = Some(form.location.clone()).filter(|f| *f != documents_dir());
            return Some(self.start_unpack(pack, form));
        }
        let root = form.root();
        let file = match home::create(&root) {
            Ok(file) => std::path::absolute(&file).unwrap_or(file),
            Err(e) => {
                form.problem = Some(format!("Could not make the folder: {e}"));
                return Some(Dialog::NewProject(form));
            }
        };
        // Kept with the settings when the project is noted as the last one.
        let usual = documents_dir();
        self.settings.projects_dir = Some(form.location.clone()).filter(|f| *f != usual);
        match &mut form.purpose {
            Purpose::New { tempo, signature } => {
                let mut project = Session::new().project;
                project.set_tempo(*tempo);
                project.time_signature = *signature;
                // Saved before the open project is let go.
                if let Err(e) = persist::save(&project, &file) {
                    home::remove_if_empty(&root);
                    form.problem = Some(format!("Could not save there: {e}"));
                    return Some(Dialog::NewProject(form));
                }
                self.replace_session(Session::open(project, Some(file)));
                self.remember_project();
                self.info(format!("Created {}", root.display()));
                None
            }
            Purpose::Rename { .. } | Purpose::Unpack { .. } => None,
            Purpose::Save { collect, then, .. } => {
                if self.write_project(file, *collect) {
                    if let Some(action) = then.take() {
                        self.perform(action, ctx);
                    }
                    return self.dialog.take();
                }
                // Audio is being copied first, and then it is saved.
                if let Some(Dialog::Collecting(mut job)) = self.dialog.take() {
                    job.then = then.take();
                    return Some(Dialog::Collecting(job));
                }
                home::remove_if_empty(&root);
                form.problem = Some("Could not save there.".to_string());
                Some(Dialog::NewProject(form))
            }
        }
    }
}

pub(super) fn show(app: &mut App, ctx: &egui::Context, mut form: Form) -> Option<Dialog> {
    let now = ctx.input(|i| i.time);
    let age = ((now - *form.opened.get_or_insert(now)) / RISE).clamp(0.0, 1.0) as f32;
    if age < 1.0 {
        ctx.request_repaint();
    }
    let is_new = matches!(form.purpose, Purpose::New { .. });
    let unpacking = matches!(form.purpose, Purpose::Unpack { .. });
    let giving_folders = matches!(form.purpose, Purpose::Save { folders: true, .. });
    let renaming = match &form.purpose {
        Purpose::Rename { before, sorted, .. } => Some((before.clone(), *sorted)),
        _ => None,
    };
    let (mut go, mut cancel, mut browse) = (false, false, false);

    let mut modal = controls::modal(Id::unique("new-project"));
    modal.area = modal.area.anchor(Align2::CENTER_CENTER, Vec2::new(0.0, RISE_FROM * (1.0 - age).powi(3)));
    let modal = modal.show(ctx, |ui| {
        ui.set_width(WIDTH);
        let (heading, purpose) = match &renaming {
            Some((_, true)) => ("Rename project", "Its folder and this version's file take the new name. Nothing in them changes."),
            Some((_, false)) => ("Rename project", "Its file takes the new name. Nothing in it changes."),
            None if is_new => ("New project", "Give it a name. All its files stay together in one folder."),
            None if unpacking => (
                "Unpack project",
                "The pack becomes a project with a folder of its own. The pack itself is not changed.",
            ),
            None if giving_folders => (
                "Give project its folders",
                "The project and its audio are copied into a new folder. Where they are now, nothing is moved, changed or removed.",
            ),
            None => ("Save project", "Give it a name. All its files stay together in one folder."),
        };
        ui.heading(heading);
        ui.label(RichText::new(purpose).color(theme::c().dim));
        ui.add_space(14.0);

        let edit = name_field(ui, &mut form.name, &mut form.started);
        if edit.changed() {
            form.offered = false;
            form.check();
        }
        if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            go = true;
        }
        // The line is always there, so that nothing moves when it is needed.
        ui.horizontal(|ui| {
            ui.set_height(18.0);
            if let Some(problem) = &form.problem {
                ui.add(egui::Label::new(RichText::new(problem).size(12.0).color(theme::c().red_text)).truncate());
            }
        });
        ui.add_space(4.0);

        row(ui, "Location", |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // A rename leaves the project where it is.
                if renaming.is_none() {
                    browse = ui.add(Btn::soft("Change...")).on_hover_text("Choose where new projects are kept").clicked();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let place = form.location.display().to_string();
                    controls::path(ui, &place, 13.0, theme::c().text);
                });
            });
        });
        if let Purpose::New { tempo, signature } = &mut form.purpose {
            row(ui, "Tempo", |ui| tempo_row(ui, tempo, signature));
        }
        ui.add_space(10.0);
        match &renaming {
            Some((before, true)) => controls::note(ui, |ui| {
                was(ui, before);
                folders(ui, &form.name);
            }),
            Some((before, false)) => controls::note(ui, |ui| {
                let ext = persist::PROJECT_EXTENSION;
                was(ui, &format!("{before}.{ext}"));
                ui.label(controls::strong(&format!("{}.{ext}", form.name.trim())));
            }),
            None => controls::note(ui, |ui| folders(ui, &form.name)),
        }

        controls::footer(ui, |ui| {
            let ready = form.problem.is_none() && !form.unchanged();
            let button = match &renaming {
                Some(_) => "Rename",
                None if is_new => "Create",
                None if unpacking => "Unpack",
                None if giving_folders => "Copy",
                None => "Save",
            };
            go |= ui.add_enabled(ready, Btn::main(button).min_width(84.0)).clicked();
            cancel = ui.add(Btn::quiet("Cancel")).clicked();
        });
    });

    if cancel || modal.should_close() {
        return None;
    }
    if browse {
        let mut picker = rfd::FileDialog::new().set_title("Where to keep projects");
        if let Some(there) = form.location.ancestors().find(|f| f.is_dir()) {
            picker = picker.set_directory(there);
        }
        if let Some(folder) = picker.pick_folder() {
            form.move_to(folder);
        }
    }
    if go {
        return app.make_project(form, ctx);
    }
    Some(Dialog::NewProject(form))
}

/// The name, large. It has the keyboard from the start and is chosen whole, so
/// that typing replaces it.
fn name_field(ui: &mut Ui, name: &mut String, started: &mut bool) -> egui::Response {
    let label = ui.label(controls::strong("Name"));
    ui.add_space(2.0);
    let id = Id::unique("new-project-name");
    let edit = egui::TextEdit::singleline(name)
        .id(id)
        .font(theme::medium(16.0))
        .margin(egui::Margin::symmetric(14, 10))
        .desired_width(WIDTH);
    let edit = ui.add(edit).labelled_by(label.id);
    // Not on the first frame, which only measures the window.
    if !*started {
        edit.request_focus();
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        let whole = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(name.chars().count()));
        state.cursor.set_char_range(Some(whole));
        state.store(ui.ctx(), id);
        *started = edit.has_focus();
    }
    edit
}

/// One setting: its name, and what `add` puts beside it.
fn row(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    const NAME: f32 = 76.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(WIDTH, 32.0), Sense::hover());
    let middle = egui::Layout::left_to_right(egui::Align::Center);
    controls::name(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(middle)), name);
    add(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect.with_min_x(rect.left() + NAME)).layout(middle)));
}

fn tempo_row(ui: &mut Ui, tempo: &mut f64, signature: &mut TimeSignature) {
    ui.spacing_mut().interact_size = Vec2::new(92.0, 32.0);
    let drag = egui::DragValue::new(tempo).range(MIN_TEMPO_BPM..=MAX_TEMPO_BPM).speed(0.25).max_decimals(2).suffix(" BPM");
    ui.add(drag).on_hover_text("Drag, or click to type");
    ui.add_space(14.0);
    controls::name(ui, "Time");
    ui.spacing_mut().interact_size.x = 34.0;
    ui.add(egui::DragValue::new(&mut signature.numerator).range(1..=32).speed(0.05)).on_hover_text("Beats per bar");
    ui.label(RichText::new("/").color(theme::c().dim));
    controls::combo("new-project-denominator").width(30.0).selected_text(signature.denominator.to_string()).show_ui(ui, |ui| {
        for value in [2, 4, 8, 16] {
            ui.selectable_value(&mut signature.denominator, value, value.to_string());
        }
    });
}

/// The name the project has now, above the picture of the new one.
fn was(ui: &mut Ui, name: &str) {
    ui.label(RichText::new(format!("Now called {name}. After:")).size(12.0).color(theme::c().dim));
}

/// What will be made on the disk, as it will look there.
fn folders(ui: &mut Ui, name: &str) {
    const LINE: f32 = 24.0;
    const IN: f32 = 26.0;
    let t = theme::c();
    let name = if name.trim().is_empty() { UNTITLED } else { name.trim() };
    let (top, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), LINE), Sense::hover());
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(top).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let (icon, _) = row.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
    Icon::Folder.paint(row.painter(), icon.center(), 18.0, t.violet_text);
    row.add(egui::Label::new(controls::strong(name)).truncate().selectable(false));

    let stem = icon.center().x;
    let parts = [(IMPORTED_FOLDER, "copies of what you bring in"), (RECORDINGS_FOLDER, "what you record"), (SAVES_FOLDER, "the project file and its versions")];
    let mut from = top.center().y + 11.0;
    for (folder, what) in parts {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), LINE), Sense::hover());
        let y = rect.center().y;
        let painter = ui.painter();
        let pen = Stroke::new(1.0, t.line);
        painter.line_segment([Pos2::new(stem, from), Pos2::new(stem, y)], pen);
        painter.line_segment([Pos2::new(stem, y), Pos2::new(stem + 11.0, y)], pen);
        from = y;
        let mut row = ui.new_child(
            egui::UiBuilder::new().max_rect(rect.with_min_x(rect.left() + IN)).layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let (icon, _) = row.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        Icon::Folder.paint(row.painter(), icon.center(), 16.0, t.dim);
        row.add(egui::Label::new(folder).selectable(false));
        let rest = rect.with_min_x(rect.left() + 160.0);
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rest).layout(egui::Layout::left_to_right(egui::Align::Center)));
        row.add(egui::Label::new(RichText::new(what).size(12.0).color(t.dim)).truncate().selectable(false));
    }
}

/// A project name from a song file's name: characters Windows does not allow
/// in a folder's name become spaces, and a name it cannot use is "Song".
fn song_project_name(file: &std::path::Path) -> String {
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let cleaned: String = stem.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let cleaned: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_string();
    if home::name_problem(&cleaned).is_none() { cleaned } else { "Song".to_string() }
}

#[cfg(test)]
mod song_name_tests {
    use super::song_project_name;
    use std::path::Path;

    #[test]
    fn a_song_file_names_its_project() {
        assert_eq!(song_project_name(Path::new(r"C:\Music\Shadow Moses.mp3")), "Shadow Moses");
        assert_eq!(song_project_name(Path::new("a  b.wav")), "a b");
        assert_eq!(song_project_name(Path::new("con.wav")), "Song");
        assert_eq!(song_project_name(Path::new("...wav")), "Song");
        assert_eq!(song_project_name(Path::new("Live. .flac")), "Live");
    }
}
