//! "Check for updates": the Help menu's window, the note in the menu bar when a
//! newer version is out, and the setting for checking at start. The asking is
//! done by [`crate::update`].

use super::controls::{self, Btn};
use super::dialogs::Dialog;
use super::{App, theme};
use crate::settings::portable_root;
use crate::update::{self, Answer, Check};
use eframe::egui::{self, Id, RichText, Ui};

impl App {
    /// Asks GitHub for the latest version, unless that is already under way.
    pub(super) fn check_for_updates(&mut self, ctx: &egui::Context) {
        if self.update_check.is_some() {
            return;
        }
        let context = ctx.clone();
        self.update_answer = None;
        self.update_check = Some(Check::start(move || context.request_repaint()));
    }

    /// Takes the answer of a check that has finished.
    pub(super) fn receive_update_answer(&mut self) {
        if let Some(answer) = self.update_check.as_ref().and_then(Check::poll) {
            self.update_check = None;
            self.update_answer = Some(answer);
        }
    }

    fn set_check_updates(&mut self, on: bool) {
        self.settings.check_updates = on;
        // Tests leave the real settings file alone.
        if cfg!(not(test)) {
            if let Err(e) = self.settings.save() {
                self.report_error(format!("Could not save settings: {e}"));
            }
        }
    }
}

/// Beside the menus, once a newer version is known of. It opens the window.
pub(super) fn menu_note(app: &mut App, ui: &mut Ui) {
    let Some(Answer::Newer(version)) = &app.update_answer else { return };
    let words = format!("Wren {version} is out");
    if controls::chip_response(ui, true, &words, 0.0).on_hover_text("See how to get it").clicked() {
        app.dialog = Some(Dialog::Update);
    }
}

fn how_to_install(portable: bool) -> &'static str {
    if portable {
        "Unzip the new copy, then move your Data and Projects folders into it."
    } else {
        "Close Wren, then run the new setup. Your songs and settings stay."
    }
}

pub(super) fn window(app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
    const RUNNING: &str = env!("CARGO_PKG_VERSION");
    let mut close = false;
    let modal = controls::modal(Id::unique("updates")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.heading("Check for updates");
        ui.add_space(8.0);
        match &app.update_answer {
            Some(Answer::Newer(version)) => {
                ui.label(format!("Wren {version} is out. You have {RUNNING}."));
                ui.label(how_to_install(portable_root().is_some()));
            }
            Some(Answer::Newest) => {
                ui.label(format!("You have the newest version, {RUNNING}."));
            }
            Some(Answer::Failed(reason)) => {
                ui.label(reason);
            }
            None => {
                ui.horizontal(|ui| {
                    controls::busy(ui);
                    ui.label("Asking GitHub...");
                });
            }
        }
        ui.add_space(12.0);
        let mut at_start = app.settings.check_updates;
        if controls::check(ui, &mut at_start, "Check when Wren starts").changed() {
            app.set_check_updates(at_start);
        }
        ui.label(
            RichText::new("Wren goes online only to check, when you ask or with this on.")
                .size(12.0)
                .color(theme::c().dim),
        );
        controls::footer(ui, |ui| {
            let offer = matches!(app.update_answer, Some(Answer::Newer(_) | Answer::Failed(_)));
            if offer && ui.add(Btn::main("Open the download page")).clicked() {
                if let Err(e) = update::open_page(update::DOWNLOAD_PAGE) {
                    app.report_error(e);
                }
                close = true;
            }
            close |= ui.add(if offer { Btn::quiet("Close") } else { Btn::main("Close") }).clicked();
        });
    });
    (!close && !modal.should_close()).then_some(Dialog::Update)
}
