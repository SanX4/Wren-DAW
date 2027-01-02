//! The song on the Practice screen: open a file, see its waveform, drag out the
//! part that is hard, slow it down without changing the pitch, and play or
//! record over it.
//!
//! The song is an ordinary clip on its own track (see `ld_core::song`), so
//! playing and recording go through the same code as the Arrange screen. This
//! file is the screen for it.

use super::controls::{self, Btn, Icon};
use super::practice::{Screen, field_row, fitting, section_title};
use super::{Action, App, dialogs, theme};
use crate::loader::{Purpose, Request};
use eframe::egui::{
    self, Align, Align2, CornerRadius, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
};
use ld_core::song::{MAX_SONG_LOOPS, MAX_SONG_SPEED, MIN_SONG_LOOP, MIN_SONG_SPEED, fit_loop};
use ld_core::Project;
use ld_engine::StretchKey;
use std::path::PathBuf;


/// The speeds with a button of their own, in percent.
const QUICK_SPEEDS: [u32; 6] = [50, 60, 70, 80, 90, 100];
const WAVE_HEIGHT: f32 = 120.0;
const RULER_HEIGHT: f32 = 18.0;
/// How near a loop's edge the pointer must be to take hold of it.
const GRAB: f32 = 9.0;
/// Shortest view of the waveform, in seconds.
const MIN_VIEW: f64 = 2.0;

/// What the song section remembers between frames. None of it is saved.
#[derive(Default)]
pub(super) struct SongUi {
    /// What the waveform shows, in seconds of the file; all of it if unset.
    view: Option<(f64, f64)>,
    /// The song the view belongs to.
    view_of: Option<PathBuf>,
    /// A loop being dragged out, not kept until the pointer is let go.
    drag: Option<Drag>,
    /// A loop's name being typed.
    pub(super) renaming: Option<(usize, String)>,
    /// The Speed Trainer's run while Play loop lasts.
    pub trainer: Option<super::song_trainer::Run>,
    /// Whether the file being opened in the song's place keeps its loops.
    pub(super) keep_loops: bool,
    /// What is typed to find a song in a long Songs menu.
    pub(super) find: String,
    /// What was last sent to the engine in place of the project: the speed
    /// and the tracks it was made for, the project it was made from, and the
    /// copy sent.
    pub(super) sent: Option<SentCopy>,
    /// Where the waveform was drawn last, so tests can drag on it.
    #[cfg(test)]
    pub wave_rect: Option<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    kind: Grab,
    /// The loop as it is being dragged.
    range: (f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// A new loop from this point.
    New(f64),
    Start,
    End,
}

impl SongUi {
    pub fn reset_view(&mut self) {
        self.view = None;
        self.drag = None;
        self.renaming = None;
    }
}

/// Where the song stands, for the line under the buttons.
#[derive(Clone, Debug, PartialEq)]
enum Ready {
    Ready,
    /// Being read or slowed down: nothing to hear yet.
    Preparing(&'static str),
    /// Cannot be played, and why.
    Trouble(String),
}

fn readiness(app: &App) -> Ready {
    readiness_at(app, None)
}

/// [`readiness`] for the loop at `speed`, if not at the song's own speed.
fn readiness_at(app: &App, speed: Option<f64>) -> Ready {
    let project = &app.session.project;
    let clip = match speed {
        Some(speed) => project.song_clip_at(speed),
        None => project.song_clip().cloned(),
    };
    let (Some(media), Some(clip)) = (project.song_media(), clip.as_ref()) else {
        return Ready::Trouble("The song's item was removed from the timeline.".to_string());
    };
    if let Some(why) = app.failed.get(&media.path) {
        return Ready::Trouble(format!("{}: {why}", media.path.display()));
    }
    if app.audio.library.get(&media.path).is_none() {
        return Ready::Preparing("Reading the song...");
    }
    if clip.is_stretched() {
        let key = StretchKey::of(&media.path, clip);
        if app.stretch_failed.contains(&key) {
            return Ready::Trouble("This part could not be slowed down.".to_string());
        }
        if !app.audio.library.has_stretched(&key) {
            return Ready::Preparing("Slowing the loop down...");
        }
    }
    Ready::Ready
}

impl App {
    /// Loads a file to be the song.
    pub(super) fn open_song_file(&mut self, path: PathBuf) {
        let path = std::path::absolute(&path).unwrap_or(path);
        self.failed.remove(&path);
        if self.playing {
            self.stop();
        }
        let mix_down = self.session.project.media.iter().any(|m| m.path == path && m.mix_down);
        self.loader.request(Request {
            path,
            sample_rate: self.audio.rate(),
            mix_down,
            generation: self.generation,
            purpose: Purpose::Song,
            copy_to: self.copy_folder(),
        });
    }

    /// The song's file is read: it becomes the song.
    pub(super) fn song_loaded(&mut self, path: PathBuf, duration: f64, channels: u16, sample_rate: u32) {
        self.stop();
        let save = std::mem::take(&mut self.save_when_song_read);
        let keep = std::mem::take(&mut self.practice.song.keep_loops);
        if self.session.open_song(path, duration, channels, sample_rate, keep) {
            self.practice.song.reset_view();
            // A new song's own project is saved with the song in it.
            if save {
                self.save();
            }
        } else {
            self.report_error(format!("That file is shorter than {MIN_SONG_LOOP} seconds: there is nothing to loop."));
        }
    }

    /// Plays the song's loop from its start, or stops.
    pub(super) fn toggle_song(&mut self) {
        if self.playing {
            self.stop();
            return;
        }
        if self.session.project.song_clip().is_none() {
            return;
        }
        self.session.cursor = 0.0;
        self.start_song_trainer();
        self.play();
    }

    /// Records over the loop, on the armed tracks. With none armed, the
    /// Guitar section's track is armed first, so one press is enough; with no
    /// track to use, one is made as for Record idea. The press is the user's
    /// yes to opening the input.
    fn record_over_song(&mut self) {
        if self.recording_from.is_some() {
            self.stop();
            return;
        }
        if self.playing {
            self.stop();
        }
        if !song_armed(self) {
            match guitar_track(self) {
                Some(id) => {
                    if let Some(track) = self.session.project.track_mut(id) {
                        track.armed = true;
                        track.monitor = true;
                    }
                }
                None => {
                    self.session.prepare_idea(self.settings.idea_setup.as_ref());
                }
            }
            // The input is tried again, so that a failure is told again.
            self.audio.retry_input();
        }
        self.session.cursor = 0.0;
        self.start_trainer_for_recording();
        self.start_recording();
        // Nothing started: nor does the trainer.
        if self.recording_from.is_none() {
            self.practice.song.trainer = None;
            self.sync_engine();
        }
    }
}

/// What is sent to the engine in place of the project, as `SongUi::sent`.
pub(super) type SentCopy = ((Option<f64>, Vec<ld_core::TrackId>), Project, Project);

impl App {
    /// The tracks heard on the Practice screen when the choice to hear only
    /// the song and the guitar is on: the song's, the Guitar section's and
    /// any being recorded on. Empty when everything is heard.
    pub(super) fn heard_only(&self) -> Vec<ld_core::TrackId> {
        let project = &self.session.project;
        let Some(song) = project.song.as_ref().filter(|_| self.settings.song_and_guitar_only && self.screen == Screen::Practice)
        else {
            return Vec::new();
        };
        let mut tracks: Vec<ld_core::TrackId> = std::iter::once(song.track)
            .chain(guitar_track(self))
            .chain(project.tracks.iter().filter(|t| t.armed).map(|t| t.id))
            .collect();
        tracks.sort();
        tracks.dedup();
        tracks
    }
}

/// Whether a track other than the song's own is armed.
fn song_armed(app: &App) -> bool {
    let song = app.session.project.song.as_ref().map(|s| s.track);
    app.session.project.tracks.iter().any(|t| t.armed && Some(t.id) != song)
}

/// The track Record would arm: the one chosen in the Guitar section, or else
/// the first that records audio and is not the song's.
fn guitar_track(app: &App) -> Option<ld_core::TrackId> {
    let song = app.session.project.song.as_ref().map(|s| s.track);
    let usable = |t: &ld_core::Track| !t.folder && !t.has_instrument() && Some(t.id) != song;
    let tracks = &app.session.project.tracks;
    app.practice
        .track
        .filter(|id| tracks.iter().any(|t| t.id == *id && usable(t)))
        .or_else(|| tracks.iter().find(|t| usable(t)).map(|t| t.id))
}

impl App {

    /// Changes the song, and starts the loop over if it is playing.
    pub(super) fn change_song(&mut self, label: &'static str, edit: impl FnOnce(&mut Project)) {
        self.session.edit_song(label, edit);
        if self.playing && self.recording_from.is_none() {
            self.seek(0.0);
        }
    }
}

/// The whole song section: what is shown at the top of the Practice sheet.
pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let locked = app.recording_from.is_some();
    header(app, ui, locked);
    ui.add_space(6.0);
    if app.session.project.song.is_none() {
        empty(app, ui);
        return;
    }
    waveform(app, ui, locked);
    ui.add_space(2.0);
    // Play and Record come straight under the song, where they are seen in
    // an ordinary window without scrolling; the settings follow.
    transport(app, ui);
    ui.add_space(4.0);
    loops(app, ui, locked);
    speed(app, ui, locked);
    super::song_trainer::card(app, ui, locked);
}

/// Before a song is chosen: a place to drop one, and a button.
fn empty(app: &mut App, ui: &mut Ui) {
    let hovering = ui.input(|i| !i.raw.hovered_files.is_empty());
    let t = theme::c();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 132.0), Sense::hover());
    let lit = theme::fade(ui.ctx(), Id::unique("song-drop"), hovering);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(14), theme::mix(t.song_well, t.violet_soft, lit));
    let text = if hovering { "Let go to open the song" } else { "Drop a song here" };
    painter.text(rect.center() - Vec2::new(0.0, 36.0), Align2::CENTER_CENTER, text, theme::medium(15.0), t.text);
    painter.text(
        rect.center() - Vec2::new(0.0, 14.0),
        Align2::CENTER_CENTER,
        "mp3, wav, flac, ogg, opus, aiff, m4a and aac",
        theme::regular(12.0),
        t.dim,
    );
    let button = Rect::from_center_size(rect.center() + Vec2::new(0.0, 26.0), Vec2::new(150.0, 34.0));
    if ui.put(button, Btn::main("Open a song...").height(34.0)).clicked() {
        pick_song(app);
    }
}

fn pick_song(app: &mut App) {
    if let Some(file) = pick_audio() {
        app.replace_song(file);
    }
}

fn pick_audio() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("Audio files", ld_media::IMPORT_EXTENSIONS).pick_file()
}

/// The Songs menu: the songs practised before, each in its own project, a new
/// one, and putting another file in place of this song.
fn songs_menu(app: &mut App, button: &egui::Response, has_song: bool) {
    let ctx = button.ctx.clone();
    controls::menu_under_with_field(button, |ui| {
        ui.set_min_width(260.0);
        let open = app.session.path.clone();
        let entries: Vec<_> = app.settings.practice_songs.iter().filter(|e| e.project.is_file()).cloned().collect();
        // A long list gets a field to find a song by name.
        if entries.len() > SONGS_BEFORE_FIND {
            let field = egui::TextEdit::singleline(&mut app.practice.song.find).hint_text("Find a song").desired_width(f32::INFINITY);
            ui.add(field).widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::TextInput, true, "Find a song"));
        }
        let find = app.practice.song.find.trim().to_lowercase();
        let found: Vec<_> = entries.iter().filter(|e| find.is_empty() || e.song.to_lowercase().contains(&find)).collect();
        if entries.len() > SONGS_BEFORE_FIND && found.is_empty() {
            ui.label(RichText::new("No song has that in its name").color(theme::c().dim));
        }
        egui::ScrollArea::vertical().max_height(SONGS_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
            for entry in found {
                let here = open.as_deref().is_some_and(|p| same_file(p, &entry.project));
                let line = controls::menu_line(ui, Some(here), &entry.song, "", true).on_hover_text(entry.project.display().to_string());
                if line.clicked() && !here {
                    ui.close();
                    app.practice.song.find.clear();
                    app.ask_then(dialogs::Pending::Open(Some(entry.project.clone())), &ctx);
                }
            }
        });
        if !entries.is_empty() {
            ui.separator();
        }
        let new = controls::menu_line(ui, None, "New song...", "", true)
            .on_hover_text("Opens a song in a new project of its own, named after the file");
        if new.clicked() {
            ui.close();
            if let Some(file) = pick_audio() {
                app.ask_then(dialogs::Pending::NewSong(file), &ctx);
            }
        }
        if has_song {
            let replace = controls::menu_line(ui, None, "Replace this song...", "", true)
                .on_hover_text("Puts another file in this song's place, in this project");
            if replace.clicked() {
                ui.close();
                pick_song(app);
            }
        }
    });
}

/// Songs the menu lists before it offers to find one.
const SONGS_BEFORE_FIND: usize = 12;
/// Height of the list of songs, which scrolls beyond it.
const SONGS_HEIGHT: f32 = 380.0;

/// Whether two paths name the same file, as Windows compares them.
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

/// The song's name and length, a way to open another, and "Record idea": one
/// press saves a riff before it is forgotten.
fn header(app: &mut App, ui: &mut Ui, locked: bool) {
    let song = app.session.project.song_media().map(|m| (m.name.clone(), m.duration));
    // How an idea went is told here only while no song shows its own line.
    let idea = match (&app.status, locked) {
        _ if song.is_some() => None,
        (_, true) => Some("Recording. Press again to stop.".to_string()),
        (Some((text, _, _)), _) if text.starts_with("Recorded") || text.starts_with("Recording to") => Some(text.clone()),
        _ => None,
    };
    ui.horizontal(|ui| {
        // The buttons take their room first; the name gets the rest.
        let place = ui.available_rect_before_wrap();
        let height = 36.0;
        let row = Rect::from_min_size(place.min, Vec2::new(place.width(), height));
        let mut side = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)).id_salt("song-buttons"));
        let hint = format!(
            "{}\nSave a riff before you forget it: your last guitar track and effects, recording at once.",
            app.keys.hint("Arm a track, start recording at once and name the file by the date and time", Action::RecordIdea)
        );
        let label = if locked { "Stop recording" } else { "Record idea" };
        let button = Btn::record(label, locked).icon(if locked { Icon::Stop } else { Icon::Record });
        if side.add(button).on_hover_text(hint).clicked() {
            app.record_idea();
        }
        let others = !app.settings.practice_songs.is_empty();
        if song.is_some() || others {
            side.add_space(4.0);
            let button = side
                .add_enabled(!locked, Btn::quiet("Songs").icon_after(Icon::Down))
                .on_hover_text("Your practice songs, each in a project of its own");
            songs_menu(app, &button, song.is_some());
        }
        if let Some((_, duration)) = song {
            if app.practice.song.view.is_some() {
                if side.add(Btn::quiet("Show the whole song")).clicked() {
                    app.practice.song.view = None;
                }
            } else if side.add(Btn::quiet("Zoom to the loop")).on_hover_text("Or scroll over the waveform").clicked() {
                if let Some(song) = &app.session.project.song {
                    let l = song.current_loop();
                    let pad = ((l.end - l.start) * 0.25).max(0.5);
                    app.practice.song.view = Some(fit_view(l.start - pad, l.end + pad, duration));
                }
            }
        }
        let room = (side.min_rect().left() - place.left() - 12.0).max(60.0);
        ui.allocate_ui(Vec2::new(room, height), |ui| {
            ui.set_max_width(room);
            let title = song.as_ref().map_or("Song", |(name, _)| name.as_str());
            const PURPOSE: &str = "Loop the hard part and play it slower, in the same pitch";
            let purpose = match (&song, &idea) {
                (Some((_, duration)), _) => {
                    let short = format!("{} long", clock(*duration));
                    let full = format!("{short}. {PURPOSE}");
                    fitting(ui, &[&full, &short], 12.0, room).to_string()
                }
                (None, Some(idea)) => idea.clone(),
                (None, None) => PURPOSE.to_string(),
            };
            section_title(ui, title, &purpose);
        });
    });
}

/// The waveform: drag on it to pick the loop, drag its edges to adjust.
fn waveform(app: &mut App, ui: &mut Ui, locked: bool) {
    let project = &app.session.project;
    let (Some(song), Some(media)) = (&project.song, project.song_media()) else { return };
    let (duration, path) = (media.duration, media.path.clone());
    if app.practice.song.view_of.as_ref() != Some(&path) {
        app.practice.song.view_of = Some(path.clone());
        app.practice.song.view = None;
    }
    let kept = (song.current_loop().start, song.current_loop().end);
    let (view_start, view_end) = app.practice.song.view.map_or((0.0, duration), |(a, b)| fit_view(a, b, duration));
    let shown = app.practice.song.drag.map_or(kept, |d| d.range);

    let width = ui.available_width();
    let (outer, response) = ui.allocate_exact_size(Vec2::new(width, WAVE_HEIGHT + RULER_HEIGHT), Sense::click_and_drag());
    let ruler = Rect::from_min_size(outer.min, Vec2::new(width, RULER_HEIGHT));
    let wave = Rect::from_min_max(Pos2::new(outer.left(), ruler.bottom()), outer.max);
    let x_of = |t: f64| wave.left() + ((t - view_start) / (view_end - view_start)) as f32 * wave.width();
    let t_of = |x: f32| view_start + f64::from((x - wave.left()) / wave.width()) * (view_end - view_start);
    #[cfg(test)]
    {
        app.practice.song.wave_rect = Some(wave);
    }

    // Scrolling zooms about the pointer; sideways scrolling moves along.
    if let (true, Some(pointer)) = (response.hovered(), response.hover_pos()) {
        let (up, side) = ui.input(|i| (i.smooth_scroll_delta.y, i.smooth_scroll_delta.x));
        if up != 0.0 || side != 0.0 {
            // The page behind does not scroll as well.
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            let (span, about) = (view_end - view_start, t_of(pointer.x));
            let span_after = (span * (-f64::from(up) * 0.004).exp()).clamp(MIN_VIEW.min(duration), duration);
            let ratio = (about - view_start) / span;
            let start = about - ratio * span_after - f64::from(side) / f64::from(wave.width()) * span;
            let view = fit_view(start, start + span_after, duration);
            app.practice.song.view = (view != (0.0, duration)).then_some(view);
        }
    }

    // Taking hold of the loop's edges, or starting a new one.
    let near = |x: f32, t: f64| (x - x_of(t)).abs() <= GRAB;
    if !locked {
        if let Some(pointer) = response.hover_pos().or(response.interact_pointer_pos()) {
            if near(pointer.x, shown.0) || near(pointer.x, shown.1) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            } else {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }
        if response.drag_started() {
            if let Some(pointer) = response.interact_pointer_pos() {
                // Where the pointer went down, not where it is by now.
                let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pointer);
                let kind = if near(origin.x, shown.0) {
                    Grab::Start
                } else if near(origin.x, shown.1) {
                    Grab::End
                } else {
                    Grab::New(t_of(origin.x).clamp(0.0, duration))
                };
                app.practice.song.drag = Some(Drag { kind, range: shown });
            }
        }
        if let (Some(drag), Some(pointer)) = (app.practice.song.drag, response.interact_pointer_pos()) {
            if response.dragged() {
                let t = t_of(pointer.x).clamp(0.0, duration);
                let range = match drag.kind {
                    Grab::New(from) => (from.min(t), from.max(t)),
                    Grab::Start => (t.min(drag.range.1), drag.range.1),
                    Grab::End => (drag.range.0, t.max(drag.range.0)),
                };
                app.practice.song.drag = Some(Drag { range, ..drag });
            }
        }
        if response.drag_stopped() {
            if let Some(drag) = app.practice.song.drag.take() {
                let (a, b) = fit_loop(drag.range.0, drag.range.1, duration);
                app.change_song("Change loop", |p| p.set_song_range(a, b));
            }
        } else if response.double_clicked() {
            app.change_song("Loop the whole song", |p| p.set_song_range(0.0, duration));
        }
    }

    let t = theme::c();
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, CornerRadius::same(14), t.song_well);
    // The loop: a tint behind the wave, and two edges to take hold of.
    let (left, right) = (x_of(shown.0).max(wave.left()), x_of(shown.1).min(wave.right()));
    if right > left {
        let area = Rect::from_min_max(Pos2::new(left, outer.top()), Pos2::new(right, outer.bottom()));
        painter.rect_filled(area, CornerRadius::same(14.0_f32.min(area.width() / 2.0) as u8), t.loop_fill);
    }
    // The overview: loudest of the channels in each column, coloured like the
    // clips, and dimmed outside the loop.
    if let Some(loaded) = app.audio.library.get(&path) {
        let rate = f64::from(loaded.audio.sample_rate());
        let channels = loaded.audio.channel_count().max(1);
        let middle = wave.center().y;
        let half = wave.height() * 0.44;
        let colors = theme::WaveColors::new(t.violet);
        let mut mesh = egui::Mesh::default();
        let mut glow = None::<f32>;
        let mut x = wave.left().floor().max(outer.left() + 6.0);
        while x < wave.right() - 6.0 {
            let (t0, t1) = (t_of(x), t_of(x + 1.0));
            let (mut low, mut high) = (0.0_f32, 0.0_f32);
            for channel in 0..channels {
                let (l, h) = loaded.peaks.range(&loaded.audio, channel, t0 * rate, t1 * rate);
                low = low.min(l);
                high = high.max(h);
            }
            let bright = loaded.peaks.brightness(0, t0 * rate, t1 * rate);
            let bright = glow.map_or(bright, |was| was + (bright - was) * 0.35);
            glow = Some(bright);
            let inside = (t0 + t1) / 2.0 >= shown.0 && (t0 + t1) / 2.0 <= shown.1;
            let (ground, strength) = if inside { (t.loop_fill, 1.0) } else { (t.song_well, 0.3) };
            let y_high = middle - high.clamp(0.0, 1.0) * half;
            let y_low = (middle - low.clamp(-1.0, 0.0) * half).max(y_high + 1.0);
            let tip = colors.at(0.3 + 0.55 * bright + 0.1 * high.max(-low).min(1.0));
            let core = theme::mix(colors.deep, tip, 0.55);
            let start = mesh.vertices.len() as u32;
            for (y, color) in [(y_high, tip), (middle.clamp(y_high, y_low), core), (y_low, tip)] {
                let color = theme::mix(ground, color, strength);
                mesh.colored_vertex(Pos2::new(x, y), color);
                mesh.colored_vertex(Pos2::new(x + 1.0, y), color);
            }
            for row in [start, start + 2] {
                mesh.add_triangle(row, row + 1, row + 3);
                mesh.add_triangle(row, row + 3, row + 2);
            }
            x += 1.0;
        }
        painter.add(egui::Shape::mesh(mesh));
    } else {
        painter.text(wave.center(), Align2::CENTER_CENTER, "Reading the song...", theme::regular(12.5), t.dim);
    }
    for (time, inward) in [(shown.0, 1.0), (shown.1, -1.0)] {
        if (view_start..=view_end).contains(&time) {
            let handle = Rect::from_center_size(Pos2::new(x_of(time) + inward * 6.0, wave.center().y), Vec2::new(4.0, 32.0));
            painter.rect_filled(handle, CornerRadius::same(2), t.grip);
        }
    }

    // The playhead, where the loop is now in the file.
    if app.playing {
        let position = app.position();
        if let Some(time) = app.song_playhead(position) {
            if (view_start..=view_end).contains(&time) {
                painter.vline(x_of(time), outer.top() + 6.0..=outer.bottom() - 6.0, Stroke::new(2.0, t.playhead));
            }
        }
        ui.ctx().request_repaint();
    }

    // Seconds along the top.
    let step = ruler_step((view_end - view_start) / f64::from(wave.width()) * 80.0);
    let mut time = (view_start / step).ceil() * step;
    while time <= view_end {
        // The first is moved in from the round corner.
        let x = (x_of(time) + 3.0).max(outer.left() + 12.0);
        painter.text(Pos2::new(x, ruler.center().y + 3.0), Align2::LEFT_CENTER, clock(time), theme::regular(11.0), t.dim);
        time += step;
    }
    response.on_hover_text("Drag to pick the part to loop. Drag its edges to adjust. Scroll to zoom. Double-click for the whole song.");
}

/// A view inside the song, at least [`MIN_VIEW`] long where the song allows.
fn fit_view(start: f64, end: f64, duration: f64) -> (f64, f64) {
    let span = (end - start).clamp(MIN_VIEW.min(duration), duration);
    let start = start.clamp(0.0, duration - span);
    (start, start + span)
}

/// A round number of seconds at least `least` long, for the ruler.
fn ruler_step(least: f64) -> f64 {
    const STEPS: [f64; 13] = [0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0];
    STEPS.into_iter().find(|s| *s >= least).unwrap_or(3600.0)
}

/// `1:05.3`, for a time in seconds.
pub(super) fn clock(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

/// Reads `1:05.3`, `65.3` or `1:05`.
fn read_clock(text: &str) -> Option<f64> {
    let text = text.trim();
    match text.split_once(':') {
        Some((minutes, seconds)) => Some(minutes.trim().parse::<f64>().ok()? * 60.0 + seconds.trim().parse::<f64>().ok()?),
        None => text.parse().ok(),
    }
}

/// Buttons in a row of chips are as tall as the chips.
const CHIP: f32 = 26.0;

/// The loops of the song: pick one, name it, add another, and the exact times.
fn loops(app: &mut App, ui: &mut Ui, locked: bool) {
    let Some(song) = &app.session.project.song else { return };
    let (names, current) = (song.loops.iter().map(|l| l.name.clone()).collect::<Vec<_>>(), song.current.min(song.loops.len() - 1));
    let (start, end) = (song.current_loop().start, song.current_loop().end);
    let duration = app.session.project.song_media().map_or(start, |m| m.duration);
    let mut picked = None;
    let mut rename = None;
    field_row(ui, "Loops", |ui| { ui.horizontal_wrapped(|ui| {
        // Many loops wrap onto more lines.
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for (i, name) in names.iter().enumerate() {
            if app.practice.song.renaming.as_ref().is_some_and(|(r, _)| *r == i) {
                let Some((_, text)) = app.practice.song.renaming.as_mut() else { continue };
                ui.spacing_mut().interact_size.y = CHIP;
                let edit = ui.add(egui::TextEdit::singleline(text).desired_width(110.0).margin(egui::Margin::symmetric(12, 0)).align(egui::Align2::LEFT_CENTER));
                let cancel = ui.input(|input| input.key_pressed(egui::Key::Escape));
                if edit.lost_focus() || cancel {
                    rename = Some((i, cancel));
                } else if !edit.has_focus() {
                    edit.request_focus();
                }
            } else {
                let response = ui.add_enabled_ui(!locked, |ui| controls::chip_response(ui, i == current, name, 0.0)).inner;
                let response = response.on_hover_text("Click to use this loop. Double-click to rename it.");
                if response.clicked() {
                    picked = Some(i);
                }
                if response.double_clicked() && !locked {
                    app.practice.song.renaming = Some((i, name.clone()));
                }
            }
        }
        let full = names.len() >= MAX_SONG_LOOPS;
        let add = ui.add_enabled(!locked && !full, Btn::quiet("New loop").icon(Icon::Plus).height(CHIP));
        if add.on_hover_text("Keeps this loop and starts another from it").clicked() {
            app.change_song("Add loop", |p| {
                p.add_song_loop();
            });
        }
        let renaming = app.practice.song.renaming.is_some();
        let name = &names[current];
        if ui.add_enabled(!locked && !renaming, Btn::quiet("Rename").height(CHIP)).on_hover_text(format!("Rename \"{name}\"")).clicked() {
            app.practice.song.renaming = Some((current, name.clone()));
        }
        let delete = Btn::quiet("Delete loop").height(CHIP);
        let hint = app.keys.hint(&format!("Delete \"{name}\". Undo brings it back"), Action::Undo);
        if ui.add_enabled(!locked && names.len() > 1, delete).on_hover_text(hint).on_disabled_hover_text("A song keeps at least one loop").clicked() {
            app.change_song("Delete loop", |p| p.remove_song_loop(current));
        }
    }); });
    if let Some(i) = picked.filter(|i| *i != current) {
        app.change_song("Choose loop", |p| p.select_song_loop(i));
    }
    if let Some((i, cancelled)) = rename {
        if let Some((_, text)) = app.practice.song.renaming.take() {
            if !cancelled {
                app.session.edit_song("Rename loop", |p| p.rename_song_loop(i, &text));
            }
        }
    }

    // The exact start and end, to type or to drag.
    field_row(ui, "Part", |ui| {
        let (mut a, mut b) = (start, end);
        ui.add_enabled_ui(!locked, |ui| {
            let first = ui.add(time_field(&mut a, 0.0, (end - MIN_SONG_LOOP).max(0.0))).on_hover_text("Where the loop starts");
            ui.label(RichText::new("to").color(theme::c().dim));
            let second = ui.add(time_field(&mut b, start + MIN_SONG_LOOP, duration)).on_hover_text("Where the loop ends");
            if first.changed() || second.changed() {
                let (a, b) = fit_loop(a, b, duration);
                app.change_song("Change loop", |p| p.set_song_range(a, b));
            }
        });
        ui.label(RichText::new(format!("  {} long", clock(end - start))).color(theme::c().dim));
    });
}

/// A time in the song, shown as `1:05.3`, dragged or typed.
fn time_field(value: &mut f64, lower: f64, upper: f64) -> egui::DragValue<'_> {
    egui::DragValue::new(value)
        .range(lower..=upper.max(lower))
        .speed(0.05)
        .custom_formatter(|n, _| clock(n))
        .custom_parser(read_clock)
}

/// The speed: quick buttons, and any value between.
fn speed(app: &mut App, ui: &mut Ui, locked: bool) {
    let Some(song) = &app.session.project.song else { return };
    // While the Speed Trainer plays the loop, it sets the speed.
    let training = app.practice.song.trainer.as_ref().map(|_| app.song_play_speed().map_or(song.speed, |(s, _)| s));
    let percent = (training.unwrap_or(song.speed) * 100.0).round();
    let mut chosen = None;
    field_row(ui, "Speed", |ui| {
        // The buttons stand closer in a small window, so that all of them fit.
        ui.spacing_mut().item_spacing.x = if ui.available_width() < 460.0 { 3.0 } else { 6.0 };
        ui.add_enabled_ui(!locked && training.is_none(), |ui| {
            for quick in QUICK_SPEEDS {
                let on = (percent - f64::from(quick)).abs() < 0.5;
                if controls::chip_response(ui, on, &format!("{quick}%"), 0.0).clicked() {
                    chosen = Some(f64::from(quick));
                }
            }
            // Not one of the chips: a box to type in, with its own word.
            ui.add_space(4.0);
            ui.label(RichText::new("other").color(theme::c().dim));
            let mut value = percent;
            let free = egui::DragValue::new(&mut value)
                .range(MIN_SONG_SPEED * 100.0..=MAX_SONG_SPEED * 100.0)
                .speed(0.4)
                .max_decimals(0)
                .suffix("%");
            if ui.add(free).on_hover_text("Any speed from 25 to 200 percent: drag or type").changed() {
                chosen = Some(value);
            }
        });
        ui.add_space(4.0);
        let note = if training.is_some() { "set by the Speed Trainer" } else { "the pitch stays the same" };
        // Left out where there is no room for it.
        let note = fitting(ui, &[note, ""], 13.0, ui.available_width());
        ui.label(RichText::new(note).color(theme::c().dim));
    });
    if let Some(value) = chosen.filter(|v| (v - percent).abs() >= 0.5) {
        app.change_song("Change song speed", |p| p.set_song_speed(value / 100.0));
    }
}

/// Play the loop, record over it, and what is going on.
fn transport(app: &mut App, ui: &mut Ui) {
    let recording = app.recording_from.is_some();
    // Play loop and Record over it play at the Speed Trainer's speed when it
    // is on, and else at the Speed row's.
    let trained = app.song_play_speed().filter(|(_, by_trainer)| *by_trainer).map(|(s, _)| s);
    let play_state = if trained.is_some() { readiness_at(app, trained) } else { readiness(app) };
    let state = play_state.clone();
    let ready = state == Ready::Ready;
    let play_ready = play_state == Ready::Ready;
    let to_arm = (!song_armed(app)).then(|| {
        guitar_track(app).and_then(|id| app.session.project.track(id)).map_or("a new Idea track".to_string(), |t| t.name.clone())
    });
    let (play_hint, record_hint) = (
        app.keys.hint("Play the loop from its start, round and round", Action::SongPlay),
        match &to_arm {
            None => "Record yourself over the loop. Each time round is a take; pick the best on the Arrange screen.".to_string(),
            Some(name) => format!(
                "Arms {name} and records you over the loop. Each time round is a take; pick the best on the Arrange screen."
            ),
        },
    );
    ui.horizontal(|ui| {
        let playing = app.playing && !recording;
        let button = if playing { Btn::soft("Stop").icon(Icon::Stop) } else { Btn::main("Play loop").icon(Icon::Play) };
        if ui.add_enabled((play_ready || app.playing) && !recording, button).on_hover_text(play_hint).clicked() {
            app.toggle_song();
        }
        let button = if recording { Btn::record("Stop recording", true).icon(Icon::Stop) } else { Btn::soft("Record over it").icon(Icon::Record) };
        if ui.add_enabled(ready, button).on_hover_text(record_hint).clicked() {
            app.record_over_song();
        }
        ui.add_space(6.0);
        let shown = if recording { &state } else if play_state != Ready::Ready { &play_state } else { &state };
        let (words, color) = match shown {
            Ready::Preparing(words) => {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                ((*words).to_string(), theme::c().violet_text)
            }
            Ready::Trouble(why) => (why.clone(), theme::c().red_text),
            Ready::Ready => (status_line(app, recording), theme::c().dim),
        };
        ui.add(egui::Label::new(RichText::new(&words).color(color)).truncate());
    });
}

/// Records over the loop from the keyboard: when its button would.
pub(super) fn record_if_ready(app: &mut App) {
    if app.recording_from.is_some() || readiness(app) == Ready::Ready {
        app.record_over_song();
    }
}

/// What the loop is doing, in a few words.
fn status_line(app: &App, recording: bool) -> String {
    let Some(song) = &app.session.project.song else { return String::new() };
    if let Some(words) = app.song_trainer_status() {
        return if recording { format!("Recording. {words}") } else { words };
    }
    let l = song.current_loop();
    // Play loop starts at the Speed Trainer's first speed when it is on.
    let speed = if recording { song.speed } else { app.song_play_speed().map_or(song.speed, |(s, _)| s) };
    let percent = (speed * 100.0).round();
    let length = clock((l.end - l.start) / speed);
    if recording {
        format!("Recording at {percent}%: each time round the loop is a take.")
    } else if app.playing {
        format!("Playing {} at {percent}%.", l.name)
    } else {
        // A recording just made says so, since this screen shows no status bar.
        match &app.status {
            Some((message, _, false)) if message.starts_with("Recorded") => {
                format!("{message}. The takes are on the Arrange screen.")
            }
            _ => format!("{} plays for {length} at {percent}%.", l.name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_back_as_they_are_shown() {
        assert_eq!(clock(65.3), "1:05.3");
        assert_eq!(clock(0.0), "0:00.0");
        assert_eq!(clock(-4.0), "0:00.0");
        assert_eq!(clock(3599.96), "60:00.0");
        for seconds in [0.0, 7.5, 65.3, 241.9] {
            assert!((read_clock(&clock(seconds)).unwrap() - seconds).abs() < 0.051, "{seconds}");
        }
        assert_eq!(read_clock("1:05"), Some(65.0));
        assert_eq!(read_clock(" 12.5 "), Some(12.5));
        assert_eq!(read_clock("two"), None);
        assert_eq!(read_clock("1:x"), None);
    }

    #[test]
    fn the_view_stays_inside_the_song_and_is_never_too_close() {
        assert_eq!(fit_view(-10.0, 20.0, 100.0), (0.0, 30.0));
        assert_eq!(fit_view(90.0, 130.0, 100.0), (60.0, 100.0));
        assert_eq!(fit_view(50.0, 50.2, 100.0), (50.0, 52.0), "at least two seconds");
        assert_eq!(fit_view(0.0, 1000.0, 100.0), (0.0, 100.0));
        assert_eq!(fit_view(0.0, 5.0, 1.0), (0.0, 1.0), "a short song is all of it");
    }

    #[test]
    fn the_ruler_picks_round_steps() {
        assert_eq!(ruler_step(0.1), 0.5);
        assert_eq!(ruler_step(7.0), 10.0);
        assert_eq!(ruler_step(61.0), 120.0);
        assert_eq!(ruler_step(1.0e9), 3600.0);
    }
}
