//! The menu bar and the transport bar.

use super::{Action, App, dialogs, hearing, theme};
use eframe::egui::{self, Color32, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use ld_core::time::format_clock;
use ld_core::time::Grid;
use super::shortcuts::ACTIONS;
use ld_core::{MAX_TEMPO_BPM, MIN_TEMPO_BPM};

fn item(ui: &mut Ui, text: &str, shortcut: &str, enabled: bool) -> bool {
    let button = egui::Button::new(text).shortcut_text(shortcut);
    let clicked = ui.add_enabled(enabled, button).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

pub(super) fn menu_bar(app: &mut App, ui: &mut Ui) {
    egui::Panel::top("menu").show(ui, |ui| {
        let ctx = ui.ctx().clone();
        egui::MenuBar::new().ui(ui, |ui| {
            // What each menu line shows beside it.
            let keys: Vec<String> = ACTIONS.iter().map(|a| app.keys.text(a.action)).collect();
            let key = |action: Action| keys[action as usize].as_str();
            ui.menu_button("File", |ui| {
                if item(ui, "New project", key(Action::NewProject), true) {
                    app.ask_then(dialogs::Pending::New, &ctx);
                }
                if item(ui, "Open project...", key(Action::Open), true) {
                    app.ask_then(dialogs::Pending::Open(None), &ctx);
                }
                if item(ui, "Open demo project", "", true) {
                    app.ask_then(dialogs::Pending::Demo, &ctx);
                }
                ui.separator();
                if item(ui, "Save", key(Action::Save), true) {
                    app.save();
                }
                if item(ui, "Save as...", key(Action::SaveAs), true) {
                    app.save_as();
                }
                if ui
                    .button("Collect files")
                    .on_hover_text("Copies all the audio the song plays into its folder, and saves.")
                    .clicked()
                {
                    ui.close();
                    app.collect_files();
                }
                // Only looked for while the menu is open.
                let lost = !ld_core::files::missing(&app.session.project).is_empty();
                if item(ui, "Missing files...", "", lost) {
                    app.show_missing_files();
                }
                ui.separator();
                if item(ui, "Insert audio files...", key(Action::Import), true) {
                    app.pick_and_import();
                }
                if item(ui, "Render to file...", key(Action::Render), true) {
                    app.open_render_dialog();
                }
                ui.separator();
                if item(ui, "Quit", "", true) {
                    app.ask_then(dialogs::Pending::Quit, &ctx);
                }
            });
            ui.menu_button("Edit", |ui| {
                let idle = app.recording_from.is_none();
                let undo = app.session.undo_label().map_or("Undo".to_string(), |l| format!("Undo {l}"));
                let redo = app.session.redo_label().map_or("Redo".to_string(), |l| format!("Redo {l}"));
                let can_undo = idle && app.session.undo_label().is_some();
                let can_redo = idle && app.session.redo_label().is_some();
                if item(ui, &undo, key(Action::Undo), can_undo) {
                    app.undo();
                }
                if item(ui, &redo, key(Action::Redo), can_redo) {
                    app.redo();
                }
                ui.separator();
                let selected = !app.session.selection.is_empty();
                if item(ui, "Cut", "Ctrl+X", selected) {
                    app.copy(&ctx);
                    app.session.delete_selection();
                }
                if item(ui, "Copy", "Ctrl+C", selected) {
                    app.copy(&ctx);
                }
                if item(ui, "Paste", "Ctrl+V", true) {
                    app.session.paste();
                }
                if item(ui, "Duplicate", key(Action::Duplicate), selected) {
                    app.session.duplicate_selection();
                }
                if item(ui, "Split at cursor", key(Action::Split), idle) {
                    app.session.split_at_cursor();
                }
                if item(ui, "Delete items", key(Action::Delete), selected) {
                    app.session.delete_selection();
                }
                if item(ui, "Select all items", key(Action::SelectAll), true) {
                    app.session.select_all();
                }
                if item(ui, "Item properties...", key(Action::Properties), selected) {
                    app.properties = app.session.selection.iter().next().copied();
                }
            });
            ui.menu_button("Track", |ui| {
                if item(ui, "New track", key(Action::NewTrack), true) {
                    app.session.add_track();
                }
                let recording = app.recording_from.is_some();
                if item(ui, if recording { "Stop recording" } else { "Record idea" }, key(Action::RecordIdea), true) {
                    app.record_idea();
                }
                let selected = app.session.selected_track;
                if item(ui, "Delete selected track", "", selected.is_some() && app.recording_from.is_none()) {
                    if let Some(track) = selected {
                        app.delete_track(track);
                    }
                }
                if item(ui, "Master effects...", "", true) {
                    app.fx_window = Some(None);
                    app.fx_selected = None;
                }
            });
            ui.menu_button("View", |ui| {
                let mixer = app.keys.hint("Mixer ", Action::Mixer);
                if ui.checkbox(&mut app.show_mixer, mixer).clicked() {
                    ui.close();
                }
                ui.checkbox(&mut app.follow, "Follow playhead");
                let practising = app.screen == super::practice::Screen::Practice;
                let label = if practising { "Back to Arrange" } else { "Practice" };
                if item(ui, label, key(Action::SwitchScreen), true) {
                    let next = if practising { super::practice::Screen::Arrange } else { super::practice::Screen::Practice };
                    app.switch_screen(next, &ctx, true);
                }
                ui.separator();
                if item(ui, "Zoom in", key(Action::ZoomIn), true) {
                    app.view.zoom_about_center(1.5);
                }
                if item(ui, "Zoom out", key(Action::ZoomOut), true) {
                    app.view.zoom_about_center(1.0 / 1.5);
                }
            });
            ui.menu_button("Options", |ui| {
                if item(ui, "Audio settings...", "", true) {
                    app.open_audio_settings();
                }
                if item(ui, "Input levels...", "", app.recording_from.is_none()) {
                    // On Practice, the track being played there.
                    let practised = (app.screen == super::practice::Screen::Practice).then_some(app.practice.track).flatten();
                    app.open_input_levels(practised);
                }
                if item(ui, "Keyboard shortcuts...", "", true) {
                    app.dialog = Some(dialogs::Dialog::Shortcuts(Default::default()));
                }
                // What opens a window is above; what is on or off is below.
                ui.separator();
                ui.checkbox(&mut app.metronome, "Metronome");
                ui.checkbox(&mut app.snap, "Snap to grid");
                let mut copy = !app.settings.link_imports;
                if ui
                    .checkbox(&mut copy, "Copy imported audio into the project folder")
                    .on_hover_text("A new song's audio is copied when it is first saved.")
                    .changed()
                {
                    app.set_copy_imports(copy);
                }
            });
            ui.menu_button("Help", |ui| {
                if item(ui, "Check for updates...", "", true) {
                    app.check_for_updates(&ctx);
                    app.dialog = Some(dialogs::Dialog::Update);
                }
                if item(ui, "Shortcuts and mouse", "", true) {
                    app.dialog = Some(dialogs::Dialog::Help);
                }
                if item(ui, "About Wren", "", true) {
                    app.dialog = Some(dialogs::Dialog::About);
                }
            });
            super::updates::menu_note(app, ui);
            super::practice::tabs(app, ui);
        });
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    ToStart,
    Play,
    Pause,
    Stop,
    Record,
    Loop,
}

/// A transport button. The icons are drawn here because the bundled fonts do not
/// have the media symbols.
fn transport_button(ui: &mut Ui, icon: Icon, lit: Option<Color32>, hint: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(34.0, 28.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), hint));
    let ctx = ui.ctx().clone();
    // The lit colour is remembered so it can fade out after the button goes dark.
    let colour_id = response.id.with("colour");
    if let Some(colour) = lit {
        ctx.data_mut(|d| d.insert_temp(colour_id, colour));
    }
    let lit_colour = lit.or_else(|| ctx.data(|d| d.get_temp(colour_id))).unwrap_or(theme::ACCENT);
    let lit_t = theme::fade(&ctx, response.id.with("lit"), lit.is_some());
    let hover = theme::fade(&ctx, response.id.with("hover"), response.hovered());
    let press = theme::press(ui, &response);
    // Playing breathes slowly; recording pulses a little faster.
    let pulse = match (lit.is_some(), icon) {
        (true, Icon::Play) => theme::breathe(&ctx, 2.4),
        (true, Icon::Record) => theme::breathe(&ctx, 1.1),
        _ => 0.0,
    };

    let rest_icon = if icon == Icon::Record { theme::RECORD } else { theme::TEXT };
    let color = theme::mix(rest_icon, theme::ON_ACCENT, lit_t);
    let painter = ui.painter();
    let rect = theme::pressed(rect, press);
    let rest = theme::mix(theme::CONTROL, theme::CONTROL_HOVER, hover);
    let fill = theme::mix(rest, theme::mix(lit_colour, Color32::WHITE, hover * 0.12 + pulse * 0.10), lit_t);
    let edge = theme::mix(theme::EDGE, theme::shade(theme::ACCENT, 0.7), hover);
    painter.rect(rect, CornerRadius::same(6), fill, Stroke::new(1.0, theme::mix(edge, lit_colour, lit_t)), StrokeKind::Inside);

    let c = rect.center();
    let at = |x: f32, y: f32| c + Vec2::new(x, y);
    let triangle = |a: Pos2, b: Pos2, d: Pos2| {
        painter.add(Shape::convex_polygon(vec![a, b, d], color, Stroke::NONE));
    };
    let bar = |x: f32, width: f32| {
        let area = Rect::from_min_size(at(x, -6.0), Vec2::new(width, 12.0));
        painter.rect_filled(area, CornerRadius::ZERO, color);
    };
    match icon {
        Icon::ToStart => {
            bar(-6.0, 2.5);
            triangle(at(6.0, -6.0), at(6.0, 6.0), at(-3.0, 0.0));
        }
        Icon::Play => triangle(at(-4.0, -7.0), at(7.0, 0.0), at(-4.0, 7.0)),
        Icon::Pause => {
            bar(-5.0, 3.5);
            bar(1.5, 3.5);
        }
        Icon::Stop => {
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(11.0)), CornerRadius::ZERO, color);
        }
        Icon::Record => {
            painter.circle_filled(c, 6.0, color);
        }
        Icon::Loop => {
            // Most of a circle, with an arrow head on the open end.
            let radius = 6.5;
            let point = |angle: f32| at(angle.cos() * radius, angle.sin() * radius);
            let (from, to) = (0.45_f32, 5.5_f32);
            let arc = (0..=24).map(|i| point(from + (to - from) * i as f32 / 24.0)).collect();
            painter.add(Shape::line(arc, Stroke::new(1.8, color)));
            let tip = point(to);
            let along = Vec2::new(-to.sin(), to.cos());
            let across = Vec2::new(to.cos(), to.sin());
            triangle(tip + along * 4.5, tip + across * 3.5, tip - across * 3.5);
        }
    }
    theme::focus(ui, &response, rect, 6, hint);
    response.on_hover_text(hint).clicked()
}

/// The small "Record idea" button: one press to save a riff before it is lost.
pub(super) fn idea_button(ui: &mut Ui, recording: bool, hint: &str) -> bool {
    // The same words as the Track menu and the Practice screen, whatever is
    // being recorded.
    let label = if recording { "Stop recording" } else { "Record idea" };
    let text = RichText::new(label).color(theme::RECORD).size(13.0);
    let button = egui::Button::new(text).small().fill(if recording { theme::RECORD.gamma_multiply(0.25) } else { egui::Color32::TRANSPARENT });
    ui.add(button).on_hover_text(hint).clicked()
}

pub(super) fn transport_bar(app: &mut App, ui: &mut Ui) {
    let bar = egui::Panel::bottom("transport").exact_size(42.0).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            let keys: Vec<String> = [
                ("Go to start", Action::GoToStart),
                ("Play or stop", Action::PlayStop),
                ("Pause", Action::Pause),
                ("Stop", Action::PlayStop),
                ("Record armed tracks", Action::Record),
                ("Loop playback", Action::Loop),
                ("Record an idea at once: arms a track, starts recording and names the file by the date and time", Action::RecordIdea),
            ]
            .map(|(words, action)| app.keys.hint(words, action))
            .into();
            if transport_button(ui, Icon::ToStart, None, &keys[0]) {
                app.seek(0.0);
                app.view.scroll = 0.0;
            }
            let playing = app.playing && app.recording_from.is_none();
            if transport_button(ui, Icon::Play, playing.then_some(theme::ACCENT), &keys[1]) {
                app.toggle_play();
            }
            if transport_button(ui, Icon::Pause, None, &keys[2]) {
                app.pause();
            }
            if transport_button(ui, Icon::Stop, None, &keys[3]) {
                app.stop();
            }
            let recording = app.recording_from.is_some();
            let lit = recording.then_some(theme::RECORD);
            if transport_button(ui, Icon::Record, lit, &keys[4]) {
                app.toggle_record();
            }
            let looping = app.session.project.loop_enabled;
            if transport_button(ui, Icon::Loop, looping.then_some(theme::LOOP), &keys[5]) {
                app.toggle_loop();
            }
            if idea_button(ui, recording, &keys[6]) {
                app.record_idea();
            }

            ui.separator();
            let position = app.position();
            let bars = app.session.project.format_bar_beat(position);
            // The song stands still while the count-in plays, so the clock says so.
            let counting = app.audio.controller.as_ref().and_then(|c| c.counting_in());
            // Before a punch-in's mark the song plays but nothing is replaced
            // yet: the clock counts the beats left to the mark.
            let run_up = app.punching.as_ref().filter(|p| position < p.from).map(|p| {
                let beat = app.session.project.beat_seconds();
                ((p.from - position) / beat).ceil().max(1.0) as u32
            });
            let note = |words: String| RichText::new(format!("{words:^22}")).monospace().size(15.0).color(theme::RECORD);
            let clock = match (counting, run_up) {
                (Some(beat), _) => note(count_in_words(beat, app.settings.count_in_bars, app.session.project.time_signature.numerator)),
                (None, Some(beats)) => note(format!("Punch in {beats}")),
                (None, None) => RichText::new(format!("{bars:>9}  {}", format_clock(position))).monospace().size(15.0),
            };
            ui.add_sized([196.0, 28.0], egui::Label::new(clock).selectable(false));
            ui.separator();

            let mut tempo = app.session.project.tempo_bpm;
            let drag = egui::DragValue::new(&mut tempo)
                .range(MIN_TEMPO_BPM..=MAX_TEMPO_BPM)
                .speed(0.25)
                .max_decimals(2)
                .suffix(" BPM");
            if ui.add(drag).on_hover_text("Project tempo (double-click to type)").changed() {
                app.session.project.set_tempo(tempo);
            }
            let signature = &mut app.session.project.time_signature;
            ui.add(egui::DragValue::new(&mut signature.numerator).range(1..=32).speed(0.05))
                .on_hover_text("Beats per bar");
            ui.label("/");
            egui::ComboBox::from_id_salt("denominator")
                .width(34.0)
                .selected_text(signature.denominator.to_string())
                .show_ui(ui, |ui| {
                    for value in [2, 4, 8, 16] {
                        ui.selectable_value(&mut signature.denominator, value, value.to_string());
                    }
                });

            ui.separator();
            if theme::toggle(ui, app.metronome, "Click", theme::ACCENT, "Metronome") {
                app.metronome = !app.metronome;
            }
            let mut bars = app.settings.count_in_bars;
            egui::ComboBox::from_id_salt("count-in")
                .width(92.0)
                .selected_text(count_in_label(bars))
                .show_ui(ui, |ui| {
                    for choice in COUNT_IN_CHOICES {
                        ui.selectable_value(&mut bars, choice, count_in_label(choice));
                    }
                })
                .response
                .on_hover_text("Clicks before recording starts, so you can get ready. Recording from the middle of playing starts at once.");
            if bars != app.settings.count_in_bars {
                app.set_count_in(bars);
            }
            let hint = "Punch-in: mark a part by dragging in the ruler, then record. The song plays from two bars before, \
                        only the marked part is replaced, and recording stops by itself.";
            if theme::toggle(ui, app.punch, "Punch", theme::RECORD, hint) {
                app.punch = !app.punch;
                // The mark is the loop's, so an old loop becomes what is
                // replaced: say what is marked now.
                if app.punch {
                    let words = match app.session.project.loop_region {
                        Some(r) => format!(
                            "Punch is on: recording replaces only the red part, {} to {}. Drag in the ruler to change it.",
                            app.session.project.format_bar_beat(r.start),
                            app.session.project.format_bar_beat(r.end)
                        ),
                        None => "Punch is on: drag in the ruler to mark the part to replace, then record.".to_string(),
                    };
                    app.info(words);
                }
            }
            if theme::toggle(ui, app.snap, "Snap", theme::ACCENT, "Snap to grid (hold Shift to bypass)") {
                app.snap = !app.snap;
            }
            egui::ComboBox::from_id_salt("grid")
                .width(70.0)
                .selected_text(app.grid.label())
                .show_ui(ui, |ui| {
                    for grid in Grid::ALL {
                        ui.selectable_value(&mut app.grid, grid, grid.label());
                    }
                });

            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                audio_summary(app, ui);
                let loading = app.loader.pending();
                if loading > 0 {
                    ui.label(RichText::new(format!("Loading {loading}...")).color(theme::ACCENT));
                }
                let stretching = app.stretcher.busy();
                if stretching > 0 {
                    ui.label(RichText::new(format!("Stretching {stretching}...")).color(theme::ACCENT));
                }
                if let Some((done, total, file)) = app.plugins.scan_progress() {
                    let text = format!("Scanning plugins {}/{total}: {file}", (done + 1).min(total));
                    ui.label(RichText::new(text).color(theme::ACCENT));
                }
            });
        });
    });
    message_note(app, ui.ctx(), bar.response.rect);
}

/// Widest a message gets before it wraps onto another line.
const MESSAGE_WIDTH: f32 = 620.0;

/// The latest message, in a box over the bottom of the timeline just above the
/// transport bar, where there is room for all of it. The bar itself has no
/// room left at ordinary window sizes. It floats, so nothing moves when it
/// comes and goes.
fn message_note(app: &mut App, ctx: &egui::Context, bar: Rect) {
    let Some((message, since, is_error)) = app.status.clone() else { return };
    // Slides up and fades in, then fades out before it goes.
    let age = since.elapsed().as_secs_f32();
    let left = super::status_seconds(is_error) as f32 - age;
    let appear = (age / 0.25).clamp(0.0, 1.0);
    let opacity = appear.min(left.clamp(0.0, 1.0));
    if opacity < 1.0 {
        ctx.request_repaint();
    }
    let lift = (1.0 - appear) * (1.0 - appear) * 8.0;
    let (color, edge) = if is_error { (theme::SOLO, theme::shade(theme::SOLO, 0.6)) } else { (theme::TEXT, theme::EDGE) };
    let mut close = false;
    egui::Area::new(egui::Id::unique("message-note"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(Pos2::new(bar.left() + 8.0, bar.top() - 8.0 + lift))
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_opacity(opacity);
            egui::Frame::NONE
                .fill(theme::PANEL)
                .stroke(Stroke::new(1.0, edge))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_max_width(MESSAGE_WIDTH);
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(&message).size(13.0).color(color)).wrap());
                        close = ui.add(egui::Button::new(RichText::new("×").size(15.0)).small().frame(false)).on_hover_text("Close").clicked();
                    });
                });
        });
    if close {
        app.status = None;
    }
}

/// How long the audio readout keeps its figures before looking again.
/// Bars of count-in on offer.
const COUNT_IN_CHOICES: [u32; 4] = [0, 1, 2, 4];

/// What the clock says during the count-in: the beat within its bar, as a
/// player counts it, and which bar of how many when there are several.
/// `beat` counts every beat of the count-in from 1.
fn count_in_words(beat: u32, bars: u32, beats_per_bar: u32) -> String {
    let per_bar = beats_per_bar.max(1);
    let (bar, in_bar) = ((beat - 1) / per_bar + 1, (beat - 1) % per_bar + 1);
    if bars > 1 { format!("Count-in {in_bar}  bar {bar}/{bars}") } else { format!("Count-in {in_bar}") }
}

fn count_in_label(bars: u32) -> String {
    match bars {
        0 => "Count-in off".to_string(),
        1 => "Count-in 1 bar".to_string(),
        n => format!("Count-in {n} bars"),
    }
}

const READOUT_SECONDS: f64 = 2.0;
/// The first look at a newly opened device comes sooner, as it is still settling.
const FIRST_READOUT_SECONDS: f64 = 0.5;
/// The figures stay as they are until the average has moved at least this far,
/// so that one sitting between two numbers does not flip between them.
const STEADY_MS: f64 = 0.75;
const STEADY_CPU_PERCENT: f64 = 2.0;
/// Wide enough for the usual figures, so the button does not change size.
const READOUT_WIDTH: f32 = 232.0;

/// The latency and CPU figures in the audio readout. They are measured for
/// every buffer, so what is shown is an average that changes only now and then.
#[derive(Default)]
pub(super) struct Readout {
    /// The rate of the device the figures belong to, whether it is ASIO, and
    /// whether its input is open.
    device: Option<(u32, bool, bool)>,
    next_look: f64,
    /// Sums of the measurements since the last look, and how many there were.
    sum_ms: f64,
    sum_cpu: f64,
    count: u32,
    shown_ms: f64,
    shown_cpu: f64,
}

impl Readout {
    /// Takes this frame's measurements and returns the latency in milliseconds
    /// and the CPU load in percent to show.
    fn feed(&mut self, now: f64, device: (u32, bool, bool), ms: f64, cpu: f64) -> (f64, f64) {
        // A device that has not run yet has nothing worth holding on to.
        if ms <= 0.0 {
            self.device = None;
            return (ms, cpu);
        }
        if self.device != Some(device) {
            *self = Readout {
                device: Some(device),
                next_look: now + FIRST_READOUT_SECONDS,
                shown_ms: ms.round(),
                shown_cpu: cpu.round(),
                ..Readout::default()
            };
        }
        self.sum_ms += ms;
        self.sum_cpu += cpu;
        self.count += 1;
        if now >= self.next_look {
            let (ms, cpu) = (self.sum_ms / f64::from(self.count), self.sum_cpu / f64::from(self.count));
            if (ms - self.shown_ms).abs() >= STEADY_MS {
                self.shown_ms = ms.round();
            }
            if (cpu - self.shown_cpu).abs() >= STEADY_CPU_PERCENT {
                self.shown_cpu = cpu.round();
            }
            (self.sum_ms, self.sum_cpu, self.count) = (0.0, 0.0, 0);
            self.next_look = now + READOUT_SECONDS;
        }
        (self.shown_ms, self.shown_cpu)
    }
}

fn audio_summary(app: &mut App, ui: &mut Ui) {
    // What the hover text adds about the delay.
    let mut about_delay = String::new();
    let text = match (&app.audio.io, &app.audio.controller) {
        (Some(io), Some(controller)) => {
            let shared = controller.shared();
            let rate = f64::from(io.sample_rate());
            let input_open = io.input_info().is_some();
            let delay = hearing::Reported::new(
                shared.latency(),
                shared.buffer_frames(),
                shared.monitor_queue(),
                io.sample_rate(),
                input_open,
            );
            about_delay = format!("{}\n", delay.describe());
            let plugins = shared.plugin_latency() as f64 / rate * 1000.0;
            if plugins > 0.0 {
                about_delay += &format!("Plugins add {plugins:.1} ms.\n");
            }
            let now = ui.input(|i| i.time);
            let (ms, cpu) = app.readout.feed(
                now,
                (io.sample_rate(), io.is_asio(), input_open),
                delay.total(),
                f64::from(shared.cpu_load()) * 100.0,
            );
            format!(
                "{}{:.1} kHz  {} {ms:.0} ms  CPU {cpu:.0}%",
                if io.is_asio() {
                    "ASIO  "
                } else if io.is_exclusive() {
                    "Exclusive  "
                } else {
                    ""
                },
                rate / 1000.0,
                // The way in counts only once the input is open.
                if input_open { "delay" } else { "out" },
            )
        }
        _ => "No audio device".to_string(),
    };
    let name = app.audio.io.as_ref().map_or("Click to choose a device", |io| io.output_name());
    let hint = format!("{name}\n{about_delay}Audio settings");
    let button = egui::Button::new(RichText::new(text).size(11.5)).min_size(Vec2::new(READOUT_WIDTH, 0.0));
    if ui.add(button).on_hover_text(hint).clicked() {
        app.open_audio_settings();
    }
}

#[cfg(test)]
mod tests {
    use super::{Readout, count_in_words};

    #[test]
    fn the_count_in_is_counted_bar_by_bar() {
        assert_eq!(count_in_words(3, 1, 4), "Count-in 3");
        assert_eq!(count_in_words(1, 2, 4), "Count-in 1  bar 1/2");
        assert_eq!(count_in_words(6, 2, 4), "Count-in 2  bar 2/2");
        assert_eq!(count_in_words(12, 4, 3), "Count-in 3  bar 4/4");
    }

    const ASIO: (u32, bool, bool) = (48_000, true, true);

    /// Runs `seconds` of frames at 60 a second from `start`, with the CPU load
    /// and latency wobbling around the values given, and returns every change
    /// in what is shown, with its time.
    fn run(readout: &mut Readout, start: f64, seconds: f64, ms: f64, cpu: f64) -> Vec<(f64, f64, f64)> {
        let mut changes: Vec<(f64, f64, f64)> = Vec::new();
        for frame in 0..(seconds * 60.0) as u32 {
            let now = start + f64::from(frame) / 60.0;
            let wobble = [-1.0, 0.8, 0.1, -0.6, 1.0, -0.3][frame as usize % 6];
            let (a, b) = readout.feed(now, ASIO, ms + wobble * 0.4, cpu + wobble * 4.0);
            if changes.last().is_none_or(|c| (c.1, c.2) != (a, b)) {
                changes.push((now, a, b));
            }
        }
        changes
    }

    #[test]
    fn wobbling_figures_are_shown_steadily() {
        let mut readout = Readout::default();
        run(&mut readout, 0.0, 3.0, 13.5, 10.5);
        // Half-way between two numbers, with the load jumping every frame.
        let changes = run(&mut readout, 3.0, 30.0, 13.5, 10.5);
        assert_eq!(changes.len(), 1, "{changes:?}");
    }

    #[test]
    fn a_real_change_shows_up_within_a_few_seconds_and_not_every_frame() {
        let mut readout = Readout::default();
        run(&mut readout, 0.0, 5.0, 14.0, 10.0);
        let changes = run(&mut readout, 5.0, 10.0, 9.0, 40.0);
        // The old figures, perhaps one in between, then the new ones.
        assert!(changes.len() <= 3, "{changes:?}");
        let &(when, ms, cpu) = changes.last().unwrap();
        assert!(when <= 5.0 + 4.1, "took until {when}");
        assert!((ms - 9.0).abs() <= 1.0 && (cpu - 40.0).abs() <= 1.0, "{ms} ms, {cpu}%");
        assert!(changes.windows(2).all(|c| c[1].0 - c[0].0 >= 1.9 || c[0].0 == 5.0), "{changes:?}");
    }

    #[test]
    fn a_new_device_is_shown_at_once() {
        let mut readout = Readout::default();
        // Not running yet, then running.
        assert_eq!(readout.feed(0.0, ASIO, 0.0, 0.0), (0.0, 0.0));
        assert_eq!(readout.feed(0.1, ASIO, 14.0, 10.0), (14.0, 10.0));
        assert_eq!(readout.feed(0.2, (44_100, false, true), 31.0, 3.0), (31.0, 3.0));
    }
}
