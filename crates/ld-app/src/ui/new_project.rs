//! The window that names a project and gives it a folder of its own: for File >
//! New project, and for the first save of work begun without one.

use super::controls::{self, Btn, Icon};
use super::dialogs::{Dialog, Pending};
use super::{App, theme};
use crate::session::Session;
use crate::settings::documents_dir;
use eframe::egui::{self, Align2, Id, Key, Pos2, RichText, Sense, Stroke, Ui, Vec2};
use ld_core::home::{self, IMPORTED_FOLDER, RECORDINGS_FOLDER, SAVES_FOLDER, UNTITLED};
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
    },
}

pub(super) struct Form {
    pub(super) purpose: Purpose,
    pub(super) name: String,
    /// The folder that the project's own folder goes in.
    pub(super) location: PathBuf,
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
        let name = home::free_name(&location, UNTITLED);
        Form { purpose, name, location, offered: true, problem: None, opened: None, started: false }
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
        self.problem = match home::name_problem(&self.name) {
            Some(problem) => Some(problem.to_string()),
            None if home::is_taken(&self.root()) => Some("There is a folder with that name here already.".to_string()),
            None => None,
        };
    }

    fn move_to(&mut self, location: PathBuf) {
        self.location = location;
        if self.offered {
            self.name = home::free_name(&self.location, UNTITLED);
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

    pub(super) fn name_and_save(&mut self, collect: bool) {
        let purpose = Purpose::Save { collect, then: None };
        self.dialog = Some(Dialog::NewProject(Form::new(purpose, self.projects_dir())));
    }

    /// Where new projects go: the folder chosen last, while it is there.
    fn projects_dir(&self) -> PathBuf {
        self.settings.projects_dir.clone().filter(|f| f.is_dir()).unwrap_or_else(documents_dir)
    }

    /// Makes the folders and the project in them. Gives the form back if that
    /// did not work, with the reason in it.
    pub(super) fn make_project(&mut self, mut form: Form, ctx: &egui::Context) -> Option<Dialog> {
        form.check();
        if form.problem.is_some() {
            return Some(Dialog::NewProject(form));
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
            Purpose::Save { collect, then } => {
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
    let (mut go, mut cancel, mut browse) = (false, false, false);

    let mut modal = controls::modal(Id::unique("new-project"));
    modal.area = modal.area.anchor(Align2::CENTER_CENTER, Vec2::new(0.0, RISE_FROM * (1.0 - age).powi(3)));
    let modal = modal.show(ctx, |ui| {
        ui.set_width(WIDTH);
        ui.heading(if is_new { "New project" } else { "Save project" });
        ui.label(RichText::new("Give it a name. All its files stay together in one folder.").color(theme::c().dim));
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
            ui.add_space(4.0);
            if let Some(problem) = &form.problem {
                ui.add(egui::Label::new(RichText::new(problem).size(12.0).color(theme::c().red_text)).truncate());
            }
        });
        ui.add_space(4.0);

        row(ui, "Location", |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                browse = ui.add(Btn::soft("Change...")).on_hover_text("Choose where new projects are kept").clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let place = form.location.display().to_string();
                    ui.add(egui::Label::new(&place).truncate()).on_hover_text(place);
                });
            });
        });
        if let Purpose::New { tempo, signature } = &mut form.purpose {
            row(ui, "Tempo", |ui| tempo_row(ui, tempo, signature));
        }
        ui.add_space(10.0);
        controls::note(ui, |ui| folders(ui, &form.name));

        controls::footer(ui, |ui| {
            let ready = form.problem.is_none();
            go |= ui.add_enabled(ready, Btn::main(if is_new { "Create" } else { "Save" }).min_width(84.0)).clicked();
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
