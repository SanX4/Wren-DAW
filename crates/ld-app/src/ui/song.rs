//! The song on the Practice screen: open a file, see its waveform, drag out the
//! part that is hard, slow it down without changing the pitch, and play or
//! record over it.
//!
//! The song is an ordinary clip on its own track (see `ld_core::song`), so
//! playing and recording go through the same code as the Arrange screen. This
//! file is the screen for it.

use super::practice::{LABEL_WIDTH, field_row, section_title};
use super::{Action, App, theme};
use crate::loader::{Purpose, Request};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use ld_core::song::{MAX_SONG_LOOPS, MAX_SONG_SPEED, MIN_SONG_LOOP, MIN_SONG_SPEED, fit_loop};
use ld_core::Project;
use ld_engine::StretchKey;
use std::path::PathBuf;

const P: &theme::Palette = &theme::PRACTICE;

/// The speeds with a button of their own, in percent.
const QUICK_SPEEDS: [u32; 6] = [50, 60, 70, 80, 90, 100];
const WAVE_HEIGHT: f32 = 128.0;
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
    renaming: Option<(usize, String)>,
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
    let project = &app.session.project;
    let (Some(media), Some(clip)) = (project.song_media(), project.song_clip()) else {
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
        if self.session.open_song(path, duration, channels, sample_rate) {
            self.practice.song.reset_view();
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
        self.start_recording();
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
    section_title(ui, "Song", "Loop the hard part and play it slower, in the same pitch");
    if app.session.project.song.is_none() {
        empty(app, ui);
        return;
    }
    let locked = app.recording_from.is_some();
    header(app, ui);
    ui.add_space(8.0);
    waveform(app, ui, locked);
    // Play and Record come straight under the song, where they are seen in
    // an ordinary window without scrolling; the settings follow.
    ui.add_space(8.0);
    transport(app, ui);
    ui.add_space(8.0);
    loops(app, ui, locked);
    speed(app, ui, locked);
}

/// Before a song is chosen: a place to drop one, and a button.
fn empty(app: &mut App, ui: &mut Ui) {
    let hovering = ui.input(|i| !i.raw.hovered_files.is_empty());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 108.0), Sense::hover());
    let lit = theme::fade(ui.ctx(), Id::unique("song-drop"), hovering);
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(10),
        theme::mix(P.background, P.control, lit),
        Stroke::new(1.0, theme::mix(P.edge, P.accent, lit)),
        StrokeKind::Inside,
    );
    let text = if hovering { "Let go to open the song" } else { "Drop a song here" };
    painter.text(rect.center() - Vec2::new(0.0, 28.0), Align2::CENTER_CENTER, text, FontId::proportional(15.0), P.text);
    painter.text(
        rect.center() - Vec2::new(0.0, 7.0),
        Align2::CENTER_CENTER,
        "mp3, wav, flac, ogg, aiff, m4a and aac",
        FontId::proportional(12.0),
        P.text_dim,
    );
    let button = Rect::from_center_size(rect.center() + Vec2::new(0.0, 26.0), Vec2::new(150.0, 24.0));
    if ui.put(button, egui::Button::new("Open a song...")).clicked() {
        pick_song(app);
    }
}

fn pick_song(app: &mut App) {
    let file = rfd::FileDialog::new().add_filter("Audio files", ld_media::IMPORT_EXTENSIONS).pick_file();
    if let Some(file) = file {
        app.open_song_file(file);
    }
}

/// The song's name and length, and a way to open another.
fn header(app: &mut App, ui: &mut Ui) {
    let Some(media) = app.session.project.song_media() else { return };
    let (name, duration) = (media.name.clone(), media.duration);
    let locked = app.recording_from.is_some();
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).size(14.0).strong().color(P.text));
        ui.label(RichText::new(format!("   {}", clock(duration))).size(12.5).color(P.text_dim));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add_enabled(!locked, egui::Button::new("Open another song...")).clicked() {
                pick_song(app);
            }
            if app.practice.song.view.is_some() {
                if ui.button("Show the whole song").clicked() {
                    app.practice.song.view = None;
                }
            } else if ui.button("Zoom to the loop").on_hover_text("Or scroll over the waveform").clicked() {
                if let Some(song) = &app.session.project.song {
                    let l = song.current_loop();
                    let pad = ((l.end - l.start) * 0.25).max(0.5);
                    app.practice.song.view = Some(fit_view(l.start - pad, l.end + pad, duration));
                }
            }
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

    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, CornerRadius::same(8), P.background);
    // The overview: loudest of the channels in each column.
    if let Some(loaded) = app.audio.library.get(&path) {
        let rate = f64::from(loaded.audio.sample_rate());
        let channels = loaded.audio.channel_count().max(1);
        let middle = wave.center().y;
        let half = wave.height() * 0.46;
        let (loud, quiet) = (theme::mix(P.edge, P.text_dim, 0.4), theme::mix(P.accent, P.text, 0.15));
        let mut x = wave.left().floor();
        while x < wave.right() {
            let (t0, t1) = (t_of(x), t_of(x + 1.0));
            let (mut low, mut high) = (0.0_f32, 0.0_f32);
            for channel in 0..channels {
                let (l, h) = loaded.peaks.range(&loaded.audio, channel, t0 * rate, t1 * rate);
                low = low.min(l);
                high = high.max(h);
            }
            let inside = (t0 + t1) / 2.0 >= shown.0 && (t0 + t1) / 2.0 <= shown.1;
            let y_high = middle - high.clamp(0.0, 1.0) * half;
            let y_low = middle - low.clamp(-1.0, 0.0) * half;
            painter.vline(x + 0.5, y_high..=y_low.max(y_high + 1.0), Stroke::new(1.0, if inside { quiet } else { loud }));
            x += 1.0;
        }
    } else {
        painter.text(wave.center(), Align2::CENTER_CENTER, "Reading the song...", FontId::proportional(12.5), P.text_dim);
    }

    // The loop: a tint, two edges with handles.
    let (left, right) = (x_of(shown.0).max(wave.left()), x_of(shown.1).min(wave.right()));
    if right > left {
        let tint = Color32::from_rgba_unmultiplied(P.accent.r(), P.accent.g(), P.accent.b(), 36);
        painter.rect_filled(Rect::from_min_max(Pos2::new(left, wave.top()), Pos2::new(right, wave.bottom())), CornerRadius::ZERO, tint);
    }
    for (t, x) in [(shown.0, x_of(shown.0)), (shown.1, x_of(shown.1))] {
        if (view_start..=view_end).contains(&t) {
            painter.vline(x, wave.y_range(), Stroke::new(2.0, P.accent));
            let handle = Rect::from_center_size(Pos2::new(x, wave.center().y), Vec2::new(8.0, 26.0));
            painter.rect(handle, CornerRadius::same(3), P.accent, Stroke::NONE, StrokeKind::Inside);
        }
    }

    // The playhead, where the loop is now in the file.
    if app.playing {
        let position = app.position();
        if let Some(clip) = app.session.project.song_clip() {
            let t = clip.source_time(position);
            if (view_start..=view_end).contains(&t) {
                painter.vline(x_of(t), wave.y_range(), Stroke::new(1.5, Color32::WHITE));
            }
        }
        ui.ctx().request_repaint();
    }

    // Seconds along the top.
    let step = ruler_step((view_end - view_start) / f64::from(wave.width()) * 80.0);
    let mut t = (view_start / step).ceil() * step;
    while t <= view_end {
        let x = x_of(t);
        painter.vline(x, ruler.bottom() - 4.0..=ruler.bottom(), Stroke::new(1.0, P.edge));
        painter.text(Pos2::new(x + 3.0, ruler.center().y - 1.0), Align2::LEFT_CENTER, clock(t), FontId::proportional(10.5), P.text_dim);
        t += step;
    }
    painter.rect_stroke(outer, CornerRadius::same(8), Stroke::new(1.0, P.border), StrokeKind::Inside);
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

/// The loops of the song: pick one, name it, add another, and the exact times.
fn loops(app: &mut App, ui: &mut Ui, locked: bool) {
    let Some(song) = &app.session.project.song else { return };
    let (names, current) = (song.loops.iter().map(|l| l.name.clone()).collect::<Vec<_>>(), song.current.min(song.loops.len() - 1));
    let (start, end) = (song.current_loop().start, song.current_loop().end);
    let duration = app.session.project.song_media().map_or(start, |m| m.duration);
    let mut picked = None;
    let mut rename = None;
    field_row(ui, "Loops", |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (i, name) in names.iter().enumerate() {
            if app.practice.song.renaming.as_ref().is_some_and(|(r, _)| *r == i) {
                let Some((_, text)) = app.practice.song.renaming.as_mut() else { continue };
                let edit = ui.add(egui::TextEdit::singleline(text).desired_width(110.0));
                edit.request_focus();
                if edit.lost_focus() {
                    rename = Some((i, ui.input(|input| input.key_pressed(egui::Key::Escape))));
                }
            } else {
                let response = chip(ui, name, i == current, !locked);
                if response.clicked() {
                    picked = Some(i);
                }
                if response.double_clicked() && !locked {
                    app.practice.song.renaming = Some((i, name.clone()));
                }
            }
        }
        let full = names.len() >= MAX_SONG_LOOPS;
        let add = ui.add_enabled(!locked && !full, egui::Button::new("+ New loop"));
        if add.on_hover_text("Keeps this loop and starts another from it").clicked() {
            app.change_song("Add loop", |p| {
                p.add_song_loop();
            });
        }
        let renaming = app.practice.song.renaming.is_some();
        let name = &names[current];
        if ui.add_enabled(!locked && !renaming, egui::Button::new("Rename").small()).on_hover_text(format!("Rename \"{name}\"")).clicked() {
            app.practice.song.renaming = Some((current, name.clone()));
        }
        let delete = egui::Button::new("Delete loop").small();
        let hint = app.keys.hint(&format!("Delete \"{name}\". Undo brings it back"), Action::Undo);
        if ui.add_enabled(!locked && names.len() > 1, delete).on_hover_text(hint).on_disabled_hover_text("A song keeps at least one loop").clicked() {
            app.change_song("Delete loop", |p| p.remove_song_loop(current));
        }
    });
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
            ui.label(RichText::new("to").color(P.text_dim));
            let second = ui.add(time_field(&mut b, start + MIN_SONG_LOOP, duration)).on_hover_text("Where the loop ends");
            if first.changed() || second.changed() {
                let (a, b) = fit_loop(a, b, duration);
                app.change_song("Change loop", |p| p.set_song_range(a, b));
            }
        });
        ui.label(RichText::new(format!("  {} long", clock(end - start))).color(P.text_dim));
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

/// A loop's name as a button.
fn chip(ui: &mut Ui, name: &str, chosen: bool, enabled: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(name.to_string(), FontId::proportional(12.5), P.text);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(galley.size().x + 22.0, 24.0), Sense::click());
    let on = theme::fade(ui.ctx(), response.id.with("on"), chosen);
    let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered() && enabled);
    let painter = ui.painter();
    // The chosen one is filled with the accent, so it stands out at a glance.
    painter.rect(
        rect,
        CornerRadius::same(12),
        theme::mix(theme::mix(P.control, P.control_hover, hover), P.accent, on),
        Stroke::new(1.0, theme::mix(P.edge, P.accent, on.max(hover * 0.5))),
        StrokeKind::Inside,
    );
    let color = if enabled { theme::mix(theme::mix(P.text_dim, P.text, hover), P.on_accent, on) } else { P.edge };
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    theme::focus(ui, &response, rect, 12, name);
    response.on_hover_text("Click to use this loop. Double-click to rename it.")
}

/// The speed: quick buttons, and any value between.
fn speed(app: &mut App, ui: &mut Ui, locked: bool) {
    let Some(song) = &app.session.project.song else { return };
    let percent = (song.speed * 100.0).round();
    let mut chosen = None;
    field_row(ui, "Speed", |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_enabled_ui(!locked, |ui| {
            for quick in QUICK_SPEEDS {
                let on = (percent - f64::from(quick)).abs() < 0.5;
                if chip(ui, &format!("{quick}%"), on, !locked).clicked() {
                    chosen = Some(f64::from(quick));
                }
            }
            // Not one of the chips: a box to type in, with its own word.
            ui.add_space(4.0);
            ui.label(RichText::new("other").color(P.text_dim));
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
        ui.label(RichText::new("  the pitch stays the same").color(P.text_dim));
    });
    if let Some(value) = chosen.filter(|v| (v - percent).abs() >= 0.5) {
        app.change_song("Change song speed", |p| p.set_song_speed(value / 100.0));
    }
}

/// Play the loop, record over it, and what is going on.
fn transport(app: &mut App, ui: &mut Ui) {
    let state = readiness(app);
    let recording = app.recording_from.is_some();
    let ready = state == Ready::Ready;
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
        ui.add_space(LABEL_WIDTH + 6.0);
        let label = if app.playing && !recording { "Stop" } else { "Play loop" };
        if pill(ui, label, app.playing && !recording, ready && !recording, &play_hint, P.accent).clicked() {
            app.toggle_song();
        }
        let label = if recording { "Stop recording" } else { "Record" };
        if pill(ui, label, recording, ready, &record_hint, theme::RECORD).clicked() {
            app.record_over_song();
        }
        ui.add_space(6.0);
        let (words, color) = match &state {
            Ready::Preparing(words) => {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                ((*words).to_string(), P.accent)
            }
            Ready::Trouble(why) => (why.clone(), theme::RECORD),
            Ready::Ready => (status_line(app, recording), P.text_dim),
        };
        ui.label(RichText::new(words).size(12.5).color(color));
    });
}

/// What the loop is doing, in a few words.
fn status_line(app: &App, recording: bool) -> String {
    let Some(song) = &app.session.project.song else { return String::new() };
    let l = song.current_loop();
    let percent = (song.speed * 100.0).round();
    let length = clock((l.end - l.start) / song.speed);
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

/// "Record idea": one press saves a riff before it is forgotten.
pub(super) fn idea_row(app: &mut App, ui: &mut Ui) {
    let recording = app.recording_from.is_some();
    let hint = app.keys.hint("Arm a track, start recording at once and name the file by the date and time", Action::RecordIdea);
    ui.horizontal(|ui| {
        let label = if recording { "Stop recording" } else { "Record idea" };
        if pill(ui, label, recording, true, &hint, theme::RECORD).clicked() {
            app.record_idea();
        }
        ui.add_space(6.0);
        let words = match (&app.status, recording) {
            (_, true) => "Recording. Press again to stop.".to_string(),
            (Some((text, _, _)), _) if text.starts_with("Recorded") || text.starts_with("Recording to") => text.clone(),
            _ => "Save a riff before you forget it: your last guitar track and effects, recording at once.".to_string(),
        };
        ui.label(RichText::new(words).size(12.5).color(P.text_dim));
    });
}

/// A rounded button with a word on it.
fn pill(ui: &mut Ui, label: &str, on: bool, enabled: bool, hint: &str, color: Color32) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.5), P.text);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(galley.size().x + 52.0, 30.0), Sense::click());
    let response = if enabled { response } else { ui.interact(rect, response.id, Sense::hover()) };
    let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered() && enabled);
    let lit = theme::fade(ui.ctx(), response.id.with("on"), on);
    let rect = theme::pressed(rect, if enabled { theme::press(ui, &response) } else { 0.0 });
    let painter = ui.painter();
    let fill = theme::mix(theme::mix(P.control, P.control_hover, hover), theme::shade(color, 0.55), lit);
    painter.rect(rect, CornerRadius::same(15), fill, Stroke::new(1.0, theme::mix(P.edge, color, lit.max(hover * 0.7))), StrokeKind::Inside);
    let ink = if enabled { P.text } else { P.edge };
    // A small play triangle, stop square or record dot.
    let icon = Pos2::new(rect.left() + 18.0, rect.center().y);
    if label == "Play loop" {
        painter.add(egui::Shape::convex_polygon(
            vec![icon + Vec2::new(-4.0, -6.0), icon + Vec2::new(6.0, 0.0), icon + Vec2::new(-4.0, 6.0)],
            ink,
            Stroke::NONE,
        ));
    } else if label.starts_with("Record") {
        painter.circle_filled(icon, 5.5, if enabled { theme::RECORD } else { P.edge });
    } else {
        painter.rect_filled(Rect::from_center_size(icon, Vec2::splat(10.0)), CornerRadius::same(2), ink);
    }
    painter.galley(Pos2::new(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0), galley, ink);
    theme::focus(ui, &response, rect, 15, label);
    response.on_hover_text(hint)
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
