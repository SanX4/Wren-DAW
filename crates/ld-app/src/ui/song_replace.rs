//! Replacing the practice song's file, as a better recording or another mix of
//! the same song: whether its loops stay.

use super::controls::{self, Btn};
use super::dialogs::Dialog;
use super::{App, theme};
use eframe::egui::{self, Id, RichText};
use std::path::PathBuf;

impl App {
    /// Opens `file` in the song's place, first asking whether to keep the
    /// loops when there are loops to keep and the file is another.
    pub(super) fn replace_song(&mut self, file: PathBuf) {
        if loops_worth_asking(self, &file) {
            self.dialog = Some(Dialog::KeepLoops(file));
        } else {
            self.practice.song.keep_loops = false;
            self.open_song_file(file);
        }
    }
}

/// Whether the song has loops of its own, beyond the whole song, and `file` is
/// not its file already: the same file again keeps them anyway.
fn loops_worth_asking(app: &App, file: &std::path::Path) -> bool {
    let project = &app.session.project;
    let (Some(song), Some(media)) = (&project.song, project.song_media()) else { return false };
    let same = media.path.as_os_str().to_string_lossy().to_lowercase() == file.as_os_str().to_string_lossy().to_lowercase();
    let whole_only = song.loops.len() == 1 && song.loops[0].start <= 0.0 && song.loops[0].end >= media.duration - 1.0e-6;
    !same && !whole_only
}

/// Asks whether the new file keeps the song's loops.
pub(super) fn ask(app: &mut App, ctx: &egui::Context, file: PathBuf) -> Option<Dialog> {
    let loops = app.session.project.song.as_ref().map_or(0, |s| s.loops.len());
    let name = file.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let modal = controls::modal(Id::unique("keep-song-loops")).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.heading("Keep the loops?");
        ui.add_space(8.0);
        controls::note(ui, |ui| {
            ui.label(controls::strong(&name));
            let these = if loops == 1 { "Its loop stays".to_string() } else { format!("Its {loops} loops stay") };
            ui.label(
                RichText::new(format!(
                    "{these} at the same times in the new file, with the speed and the Speed Trainer. \
                     A loop past the new file's end goes."
                ))
                .color(theme::c().dim),
            );
        });
        let mut chosen = None;
        controls::footer(ui, |ui| {
            if ui.add(Btn::main("Keep the loops")).clicked() {
                chosen = Some(Some(true));
            }
            if ui.add(Btn::quiet("Start with the whole song")).clicked() {
                chosen = Some(Some(false));
            }
            if ui.add(Btn::quiet("Cancel")).clicked() {
                chosen = Some(None);
            }
        });
        chosen
    });
    // Enter keeps them; Escape or a click outside changes nothing.
    let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    match modal.inner.or_else(|| modal.should_close().then_some(None)).or(enter.then_some(Some(true))) {
        None => Some(Dialog::KeepLoops(file)),
        Some(None) => None,
        Some(Some(keep)) => {
            app.practice.song.keep_loops = keep;
            app.open_song_file(file);
            None
        }
    }
}
