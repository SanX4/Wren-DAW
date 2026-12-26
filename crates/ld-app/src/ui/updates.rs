//! Getting a newer version: the Help menu's window, the note in the menu bar
//! when one is out, and the setting for checking at start. The asking and
//! fetching are done by [`crate::update`], the replacing by [`crate::install`].

use super::controls::{self, Btn};
use super::dialogs::{Dialog, Pending};
use super::{App, theme};
use crate::install::{self, Outcome};
use crate::update::{self, Answer, Check, Download, Release};
use eframe::egui::{self, Id, RichText, Ui};

const WIDTH: f32 = 400.0;

impl App {
    /// Asks GitHub for the latest version, unless that is already under way.
    pub(super) fn check_for_updates(&mut self, ctx: &egui::Context) {
        // One being fetched or ready to install is the answer already.
        if self.update_check.is_some() || self.download.is_some() {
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

    /// Says how the update went that Wren closed for, if it did, and clears up
    /// after it.
    /// Returns whether an update has just been put in place.
    pub(super) fn settle_update(&mut self) -> bool {
        let outcome = install::take_outcome();
        let updated = matches!(outcome, Some(Outcome { problem: None, .. }));
        match outcome {
            Some(Outcome { version, problem: None }) => self.info(format!("Wren is now {version}.")),
            Some(Outcome { problem: Some(problem), .. }) => self.report_error(format!(
                "Wren was not updated: {problem}. You still have {}. Try again from Help > Check for updates.",
                update::running()
            )),
            None => {}
        }
        if self.presence.as_ref().is_some_and(install::Presence::alone) {
            install::tidy();
        }
        updated
    }

    fn start_download(&mut self, release: &Release, ctx: &egui::Context) {
        let context = ctx.clone();
        self.download = self.kind.and_then(|kind| Download::start(release, kind, move || context.request_repaint()));
    }

    /// Why Wren cannot close for an update right now.
    fn update_must_wait(&self) -> Option<&'static str> {
        if self.recording_from.is_some() {
            Some("Stop recording first.")
        } else if self.presence.as_ref().is_some_and(|p| !p.alone()) {
            Some("Another Wren window is open. Close it first.")
        } else if install::assistant_connected() {
            Some("An AI assistant is connected to Wren. Close the assistant first.")
        } else {
            None
        }
    }

    /// Arms the update that is ready and closes Wren for it. The project is
    /// saved, or given up, by now.
    pub(super) fn close_for_update(&mut self, ctx: &egui::Context) {
        let ready = self.download.as_mut().and_then(|d| d.end().cloned());
        let Some(Ok(ready)) = ready else { return };
        let armed = match self.update_must_wait() {
            Some(reason) => Err(reason.to_string()),
            None => install::arm(&ready, self.session.path.clone()),
        };
        match armed {
            Ok(()) => self.perform(Pending::Quit, ctx),
            Err(reason) => self.report_error(reason),
        }
    }

    fn set_check_updates(&mut self, on: bool) {
        self.settings.no_update_check = !on;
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
    // The second words are for a window too narrow for the first.
    let (words, short, hint) = match (&mut app.download, &app.update_answer) {
        (Some(download), _) => match download.end() {
            Some(Ok(_)) => ("Restart to update".to_string(), "Update".to_string(), "The new version is ready"),
            Some(Err(_)) => ("Update failed".to_string(), "Update".to_string(), "The update failed. See what went wrong"),
            None => {
                let percent = download.here() * 100 / download.size.max(1);
                (format!("Updating {percent}%"), format!("{percent}%"), "Getting the new version. See how far it is")
            }
        },
        (None, Some(Answer::Newer(release))) => {
            (format!("Wren {} is out", release.version), "Update".to_string(), "A new version is out. See how to get it")
        }
        _ => return,
    };
    let words = if controls::chip_width(ui, &words) <= ui.available_width() { words } else { short };
    if controls::chip_response(ui, true, &words, 0.0).on_hover_text(hint).clicked() {
        app.dialog = Some(Dialog::Update);
    }
}

/// What a click in the window asks for.
enum Act {
    Close,
    Page,
    Fetch(Release),
    Stop,
    Restart,
}

fn dim(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).color(theme::c().dim));
}

pub(super) fn window(app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
    let modal = controls::modal(Id::unique("updates")).show(ctx, |ui| {
        ui.set_width(WIDTH);
        if app.download.is_some() { fetching(app, ui) } else { offer(app, ui) }
    });
    let dismissed = modal.should_close();
    match modal.inner.or(dismissed.then_some(Act::Close)) {
        None => return Some(Dialog::Update),
        Some(Act::Close) => {}
        Some(Act::Page) => {
            if let Err(e) = update::open_page(update::DOWNLOAD_PAGE) {
                app.report_error(e);
            }
        }
        Some(Act::Fetch(release)) => {
            app.start_download(&release, ctx);
            return Some(Dialog::Update);
        }
        // Dropping it stops it.
        Some(Act::Stop) => app.download = None,
        Some(Act::Restart) => {
            app.dialog = None;
            app.ask_then(Pending::Update, ctx);
            return app.dialog.take();
        }
    }
    None
}

/// Whether there is a newer version, and the button that gets it.
fn offer(app: &mut App, ui: &mut Ui) -> Option<Act> {
    ui.heading("Check for updates");
    ui.add_space(8.0);
    let mut release = None;
    let mut page = false;
    match &app.update_answer {
        Some(Answer::Newer(newer)) => {
            ui.label(controls::strong(format!("Wren {} is out", newer.version)));
            dim(ui, format!("You have {}.", update::running()));
            ui.add_space(8.0);
            // A copy that Wren does not know how to replace gets the page.
            release = app.kind.filter(|kind| newer.asset(kind).is_some()).map(|_| newer.clone());
            page = true;
            dim(
                ui,
                if release.is_some() {
                    "It downloads while you go on working. Your songs and settings stay as they are."
                } else {
                    "This copy cannot update itself. Get the new one from the download page."
                },
            );
        }
        Some(Answer::Newest) => {
            ui.label(format!("You have the newest version, {}.", update::running()));
        }
        Some(Answer::Failed(reason)) => {
            page = true;
            ui.label(reason);
        }
        None => {
            ui.horizontal(|ui| {
                controls::busy(ui);
                ui.label("Asking GitHub...");
            });
        }
    }
    ui.add_space(14.0);
    let mut at_start = !app.settings.no_update_check;
    if controls::check(ui, &mut at_start, "Check when Wren starts").changed() {
        app.set_check_updates(at_start);
    }
    ui.label(RichText::new("Wren goes online only to check for and get updates.").size(12.0).color(theme::c().dim));
    let mut act = None;
    controls::footer(ui, |ui| {
        if let Some(release) = release {
            if ui.add(Btn::main("Update now")).clicked() {
                act = Some(Act::Fetch(release));
            }
            if ui.add(Btn::quiet("Later")).clicked() {
                act = Some(Act::Close);
            }
            if ui.add(Btn::quiet("What's new")).clicked() {
                act = Some(Act::Page);
            }
        } else {
            if page && ui.add(Btn::main("Open the download page")).clicked() {
                act = Some(Act::Page);
            }
            if ui.add(if page { Btn::quiet("Close") } else { Btn::main("Close") }).clicked() {
                act = Some(Act::Close);
            }
        }
    });
    act
}

/// A new version on its way, ready or failed.
fn fetching(app: &mut App, ui: &mut Ui) -> Option<Act> {
    let wait = app.update_must_wait();
    let release = match &app.update_answer {
        Some(Answer::Newer(release)) => Some(release.clone()),
        _ => None,
    };
    let download = app.download.as_mut()?;
    let (version, here, size) = (download.version.clone(), download.here(), download.size);
    let mut act = None;
    match download.end() {
        None => {
            const MB: f64 = 1048576.0;
            ui.heading(format!("Getting Wren {version}"));
            ui.add_space(12.0);
            controls::progress(ui, WIDTH, here as f32 / size.max(1) as f32);
            ui.add_space(4.0);
            dim(
                ui,
                if here < size {
                    format!("{:.1} of {:.1} MB", here as f64 / MB, size as f64 / MB)
                } else {
                    "Checking the download...".into()
                },
            );
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            controls::footer(ui, |ui| {
                if ui.add(Btn::main("Go on working")).clicked() {
                    act = Some(Act::Close);
                }
                if ui.add(Btn::quiet("Cancel")).clicked() {
                    act = Some(Act::Stop);
                }
            });
        }
        Some(Ok(_)) => {
            ui.heading(format!("Wren {version} is ready"));
            ui.add_space(8.0);
            ui.label("Wren closes, updates and opens again with your project.");
            dim(ui, wait.unwrap_or("If something is not saved, it asks first."));
            controls::footer(ui, |ui| {
                if ui.add_enabled(wait.is_none(), Btn::main("Restart and update")).clicked() {
                    act = Some(Act::Restart);
                }
                if ui.add(Btn::quiet("Later")).clicked() {
                    act = Some(Act::Close);
                }
            });
        }
        Some(Err(reason)) => {
            ui.heading("The update failed");
            ui.add_space(8.0);
            ui.label(reason.as_str());
            dim(ui, format!("You still have {}, and nothing in it has changed.", update::running()));
            controls::footer(ui, |ui| {
                if let Some(release) = release {
                    if ui.add(Btn::main("Try again")).clicked() {
                        act = Some(Act::Fetch(release));
                    }
                }
                if ui.add(Btn::soft("Open the download page")).clicked() {
                    act = Some(Act::Page);
                }
                if ui.add(Btn::quiet("Close")).clicked() {
                    act = Some(Act::Stop);
                }
            });
        }
    }
    act
}
