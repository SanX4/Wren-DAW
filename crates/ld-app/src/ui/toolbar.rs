//! The menu bar and the transport bar.

use super::controls::{self, Btn, Icon, Tone, menu_item as item};
use super::{Action, App, dialogs, hearing, inspector, theme};
use eframe::egui::{self, Color32, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2};
use ld_core::time::format_clock;
use std::time::Instant;
use ld_core::time::Grid;
use super::shortcuts::ACTIONS;
use ld_core::{MAX_TEMPO_BPM, MIN_TEMPO_BPM};

/// A line in a menu that also has lines with ticks.
fn plain(ui: &mut Ui, text: &str, shortcut: &str, enabled: bool) -> bool {
    let clicked = controls::menu_line(ui, None, text, shortcut, enabled).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// How far the islands keep from the window's edges, and from each other.
pub(super) const MARGIN: f32 = 12.0;
pub(super) const GAP: f32 = 10.0;
const BAR_HEIGHT: f32 = 54.0;

/// The menus' names in the top bar: words alone until the pointer is on one.
fn bar_style(style: &mut egui::Style) {
    let t = theme::c();
    style.spacing.button_padding = Vec2::new(11.0, 6.0);
    style.spacing.item_spacing.x = 1.0;
    style.spacing.interact_size.y = 30.0;
    let w = &mut style.visuals.widgets;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.inactive.fg_stroke.color = t.dim;
    for state in [&mut w.hovered, &mut w.active, &mut w.open] {
        state.weak_bg_fill = t.raised;
    }
    for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        state.corner_radius = CornerRadius::same(15);
        state.bg_stroke = Stroke::NONE;
    }
}

/// Wren's sign at the left of the menus, for the theme in use.
fn logo(ui: &mut Ui) {
    const SIZE: f32 = 28.0;
    let dark = theme::c().dark;
    let scale = ui.ctx().pixels_per_point();
    let pixels = (SIZE * scale).round() as usize;
    let id = egui::Id::unique(("logo", dark, pixels));
    let texture = ui.data(|d| d.get_temp::<egui::TextureHandle>(id)).or_else(|| {
        let png: &[u8] =
            if dark { include_bytes!("../../assets/wren-symbol-on-dark.png") } else { include_bytes!("../../assets/wren-symbol-on-light.png") };
        let image = shrink(&eframe::icon_data::from_png_bytes(png).ok()?, pixels);
        let texture = ui.ctx().load_texture("logo", image, egui::TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, texture.clone()));
        Some(texture)
    });
    let (rect, _) = ui.allocate_exact_size(Vec2::new(SIZE + 10.0, SIZE), Sense::hover());
    if let Some(texture) = texture {
        let place = Rect::from_min_size(rect.min, Vec2::splat(pixels as f32 / scale));
        egui::Image::new((texture.id(), place.size())).paint_at(ui, place);
    }
}

/// `icon` made `side` pixels square. Each pixel is the average of what it
/// covers, so small sizes stay smooth.
fn shrink(icon: &egui::IconData, side: usize) -> egui::ColorImage {
    let (width, height) = (icon.width as usize, icon.height as usize);
    let mut pixels = Vec::with_capacity(side * side);
    for y in 0..side {
        for x in 0..side {
            let columns = x * width / side..((x + 1) * width / side).max(x * width / side + 1);
            let rows = y * height / side..((y + 1) * height / side).max(y * height / side + 1);
            let count = (columns.len() * rows.len()) as u32;
            let mut sum = [0u32; 4];
            for row in rows {
                for column in columns.clone() {
                    let at = (row * width + column) * 4;
                    let alpha = u32::from(icon.rgba[at + 3]);
                    for (sum, value) in sum.iter_mut().zip(&icon.rgba[at..at + 3]) {
                        *sum += u32::from(*value) * alpha / 255;
                    }
                    sum[3] += alpha;
                }
            }
            let [r, g, b, a] = sum.map(|v| (v / count) as u8);
            pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    egui::ColorImage::new([side, side], pixels)
}

/// The top bar: the menus, the two screens, and the song and sound card.
pub(super) fn menu_bar(app: &mut App, ui: &mut Ui) {
    let frame = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(MARGIN as i8, 0));
    egui::Panel::top("menu").exact_size(BAR_HEIGHT).frame(frame).show_separator_line(false).show(ui, |ui| {
        let ctx = ui.ctx().clone();
        let bar = ui.max_rect();
        let mut left = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(egui::Align::Center)));
        logo(&mut left);
        let config = controls::menu_config();
        let names = egui::MenuBar::new().config(config).style(egui::style::StyleModifier::new(bar_style)).ui(&mut left, |ui| {
            // What each menu line shows beside it.
            let keys: Vec<String> = ACTIONS.iter().map(|a| app.keys.text(a.action)).collect();
            let key = |action: Action| keys[action as usize].as_str();
            ui.menu_button("File", |ui| {
                if item(ui, "New project...", key(Action::NewProject), true) {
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
                ui.separator();
                if item(ui, "Import audio files...", key(Action::Import), true) {
                    app.pick_and_import();
                }
                if item(ui, "Render to file...", key(Action::Render), true) {
                    app.open_render_dialog();
                }
                ui.separator();
                ui.menu_button("Project folder", |ui| folder_menu(app, ui));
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
                if item(ui, "Paste", "Ctrl+V", app.session.can_paste()) {
                    app.session.paste(app.settings.layout.crossfade);
                }
                if item(ui, "Duplicate", key(Action::Duplicate), selected) {
                    app.session.duplicate_selection();
                }
                if item(ui, "Delete items", key(Action::Delete), selected) {
                    app.session.delete_selection();
                }
                if item(ui, "Select all items", key(Action::SelectAll), true) {
                    app.session.select_all();
                }
                ui.separator();
                if item(ui, "Split at cursor", key(Action::Split), idle) {
                    app.split_at_cursor();
                }
                // Of the selected items, or of all of them.
                let chosen: Vec<ld_core::ClipId> = if selected {
                    app.session.selection.iter().copied().collect()
                } else {
                    app.session.project.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id)).collect()
                };
                let open = app.session.project.overlaps_without_crossfade(&chosen);
                if item(ui, "Crossfade overlapping items", "", idle && open > 0) {
                    app.session.crossfade_existing(&chosen);
                }
                if item(ui, "Turn into takes", "", idle && app.session.takes_track().is_some()) {
                    super::take_lanes::turn_into_takes(app);
                }
                ui.separator();
                if item(ui, "Item settings", key(Action::Properties), selected) {
                    inspector::open(app, inspector::Tab::Item);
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
                ui.separator();
                if item(ui, "Master effects...", "", true) {
                    app.fx_window = Some(None);
                    app.fx_selected = None;
                }
                ui.menu_button("Master automation", |ui| super::automation::choose_menu(app, ui, None));
                ui.separator();
                let chosen = app.session.selected_tracks();
                let targets: Vec<_> = app.session.project.tracks.iter().map(|t| t.id).filter(|t| chosen.contains(t)).collect();
                let delete = match targets.len() {
                    0 | 1 => "Delete selected track".to_string(),
                    n => format!("Delete {n} selected tracks"),
                };
                if item(ui, &delete, "", !targets.is_empty() && app.recording_from.is_none()) {
                    app.delete_tracks(&targets);
                }
            });
            ui.menu_button("View", |ui| {
                if controls::menu_line(ui, Some(app.show_mixer), "Mixer", key(Action::Mixer), true).clicked() {
                    app.show_mixer = !app.show_mixer;
                    ui.close();
                }
                let sidebar = inspector::is_shown(app);
                if controls::menu_line(ui, Some(sidebar), "Sidebar", key(Action::Sidebar), true).clicked() {
                    inspector::toggle(app);
                    ui.close();
                }
                if controls::menu_line(ui, Some(app.show_tempo), "Tempo lane", "", true).clicked() {
                    app.show_tempo = !app.show_tempo;
                }
                ui.separator();
                if controls::menu_line(ui, Some(app.follow), "Follow playhead", "", true).clicked() {
                    app.follow = !app.follow;
                }
                ui.separator();
                let practising = app.screen == super::practice::Screen::Practice;
                let label = if practising { "Back to Arrange" } else { "Practice" };
                if plain(ui, label, key(Action::SwitchScreen), true) {
                    let next = if practising { super::practice::Screen::Arrange } else { super::practice::Screen::Practice };
                    app.switch_screen(next, &ctx, true);
                }
                ui.separator();
                if plain(ui, "Zoom in", key(Action::ZoomIn), true) {
                    app.view.zoom_about_center(1.5);
                }
                if plain(ui, "Zoom out", key(Action::ZoomOut), true) {
                    app.view.zoom_about_center(1.0 / 1.5);
                }
            });
            ui.menu_button("Options", |ui| {
                if plain(ui, "Appearance...", "", true) {
                    app.dialog = Some(dialogs::Dialog::Appearance);
                }
                if plain(ui, "Audio settings...", "", true) {
                    app.open_audio_settings();
                }
                if plain(ui, "Input levels...", "", app.recording_from.is_none()) {
                    // On Practice, the track being played there.
                    let practised = (app.screen == super::practice::Screen::Practice).then_some(app.practice.track).flatten();
                    app.open_input_levels(practised);
                }
                if plain(ui, "Keyboard shortcuts...", "", true) {
                    app.dialog = Some(dialogs::Dialog::Shortcuts(Default::default()));
                }
                if plain(ui, "AI assistants...", "", true) {
                    app.dialog = Some(dialogs::Dialog::Assistants(super::assistants::Form::new()));
                }
                // What opens a window is above; what is on or off is below.
                controls::menu_heading(ui, "Playing and recording");
                if controls::menu_line(ui, Some(app.metronome), "Metronome", "", true).clicked() {
                    app.metronome = !app.metronome;
                }
                if controls::menu_line(ui, Some(app.auto_write), "Write automation while playing", "", true).clicked() {
                    app.auto_write = !app.auto_write;
                }
                controls::menu_heading(ui, "Editing");
                if controls::menu_line(ui, Some(app.snap), "Snap to grid", "", true).clicked() {
                    app.snap = !app.snap;
                }
                let crossfade = app.settings.layout.crossfade;
                if controls::menu_line(ui, Some(crossfade), "Crossfade overlapping items", "", true)
                    .on_hover_text("An item dragged or pasted over the end of another fades into it.")
                    .clicked()
                {
                    app.settings.layout.crossfade = !crossfade;
                    app.layout_changed = Some(Instant::now());
                }
                let copy = !app.settings.link_imports;
                if controls::menu_line(ui, Some(copy), "Copy imported audio into the project folder", "", true)
                    .on_hover_text("A new song's audio is copied when it is first saved.")
                    .clicked()
                {
                    app.set_copy_imports(!copy);
                }
            });
            ui.menu_button("Help", |ui| {
                if item(ui, "Check for updates...", "", true) {
                    app.check_for_updates(&ctx);
                    app.dialog = Some(dialogs::Dialog::Update);
                }
                if item(ui, "What's new...", "", true) {
                    app.dialog = Some(dialogs::Dialog::WhatsNew(super::whats_new::WhatsNew::this_version()));
                }
                if item(ui, "Shortcuts and mouse...", "", true) {
                    app.dialog = Some(dialogs::Dialog::Help);
                }
                if item(ui, "About Wren...", "", true) {
                    app.dialog = Some(dialogs::Dialog::About);
                }
            });
            // The bar takes the whole width, so this is where its last name ends.
            ui.cursor().left()
        });
        // The screens in the middle, unless the menus reach that far.
        let tabs = 190.0;
        let start = (bar.center().x - tabs / 2.0).max(names.inner + 14.0);
        let place = Rect::from_min_size(Pos2::new(start, bar.top()), Vec2::new(tabs, bar.height()));
        let mut middle = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::left_to_right(egui::Align::Center)));
        super::practice::tabs(app, &mut middle);
        let rest = Rect::from_min_max(Pos2::new(middle.min_rect().right() + 14.0, bar.top()), bar.max);
        let mut right = ui.new_child(UiBuilder::new().max_rect(rest).layout(Layout::right_to_left(egui::Align::Center)));
        // The sidebar's button is over the sidebar.
        if app.screen == super::practice::Screen::Arrange {
            let on = inspector::is_shown(app);
            let hint = app.keys.hint("Show or hide the sidebar", Action::Sidebar);
            if controls::round(&mut right, Icon::Sidebar, 32.0, Tone::Quiet { on }, &hint).clicked() {
                inspector::toggle(app);
            }
        }
        audio_summary(app, &mut right);
        about_song(app, &mut right);
    });
}

/// What is done to a project's folder and the files in it.
fn folder_menu(app: &mut App, ui: &mut Ui) {
    // A project that has no folder yet is offered a save first.
    let idle = app.recording_from.is_none();
    if item(ui, "Rename project...", "", idle) {
        app.name_anew();
    }
    let from_before_0_7 = app.session.path.as_deref().is_some_and(|f| f.is_file() && !ld_core::home::ProjectFolder::of(f).is_sorted());
    if from_before_0_7 && item(ui, "Give project its folders...", "", idle) {
        app.give_folders();
    }
    ui.separator();
    if ui.button("Collect files").on_hover_text("Copies all the audio the song plays into its folder, and saves.").clicked() {
        ui.close();
        app.collect_files();
    }
    if item(ui, "Pack project...", "", idle) {
        app.pack_project();
    }
    ui.separator();
    // Only looked for while the menu is open.
    let lost = !ld_core::files::missing(&app.session.project).is_empty();
    if item(ui, "Missing files...", "", lost) {
        app.show_missing_files();
    }
    if item(ui, "Clean up project folder...", "", idle) {
        app.show_clean_up();
    }
}

/// What Wren is busy with, a new version if there is one, and the song's name.
fn about_song(app: &mut App, ui: &mut Ui) {
    let name = app.session.title();
    let name = name.trim_end_matches(" - Wren").to_string();
    ui.add_space(2.0);
    super::updates::menu_note(app, ui);
    let busy = if let Some((done, total, file)) = app.plugins.scan_progress() {
        Some(format!("Scanning plugins {}/{total}: {file}", (done + 1).min(total)))
    } else if app.loader.pending() > 0 {
        Some(format!("Loading {}...", app.loader.pending()))
    } else if app.stretcher.busy() > 0 {
        Some(format!("Stretching {}...", app.stretcher.busy()))
    } else {
        None
    };
    let text = match busy {
        Some(busy) => RichText::new(busy).color(theme::c().violet_text),
        None => RichText::new(name).font(theme::medium(13.0)),
    };
    // Dots alone would say nothing.
    if ui.available_width() > 24.0 {
        ui.add(egui::Label::new(text).truncate().selectable(false));
    }
}

/// The small "Record idea" button: one press to save a riff before it is lost.
pub(super) fn idea_button(ui: &mut Ui, recording: bool, hint: &str) -> bool {
    // The same words as the Track menu and the Practice screen, whatever is
    // being recorded.
    let label = if recording { "Stop recording" } else { "Record idea" };
    let icon = if recording { Icon::Stop } else { Icon::Record };
    ui.add(Btn::record(label, recording).icon(icon)).on_hover_text(hint).clicked()
}

const DOCK_HEIGHT: f32 = 68.0;

/// Where the dock's width is kept from one frame to the next.
pub(super) fn dock_width_id() -> egui::Id {
    egui::Id::unique("dock-width")
}

/// The dock: everything that plays and records, in one raised piece.
pub(super) fn transport_bar(app: &mut App, ui: &mut Ui) {
    let frame = egui::Frame::NONE;
    let row = egui::Panel::bottom("transport").exact_size(DOCK_HEIGHT + GAP).frame(frame).show_separator_line(false).show(ui, |ui| {
        let row = Rect::from_min_size(ui.max_rect().min, Vec2::new(ui.max_rect().width(), DOCK_HEIGHT));
        // As wide as what is in it, which the last frame measured.
        let id = dock_width_id();
        let width = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(900.0);
        let dock = Rect::from_center_size(row.center(), Vec2::new(width, DOCK_HEIGHT));
        let t = theme::c();
        ui.painter().add(theme::shadow(t, 8, 28, 0.4).as_shape(dock, CornerRadius::same(34)));
        ui.painter().rect_filled(dock, CornerRadius::same(34), t.dock);
        let inner = Rect::from_min_max(dock.min + Vec2::new(12.0, 0.0), dock.max);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(egui::Align::Center)));
        controls::dock_colors(&mut ui);
        ui.spacing_mut().item_spacing.x = 4.0;
        dock_controls(app, &mut ui, row.width());
        let wanted = (ui.min_rect().width() + 24.0).round();
        if (wanted - width).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, wanted));
            ui.ctx().request_discard("the dock's width changed");
        }
    });
    message_note(app, ui.ctx(), row.response.rect);
}

/// With little `room` the gaps are narrower and the buttons are smaller, with
/// no words. With less, beside the sidebar in a small window, what the
/// sidebar's Song tab has too is left out.
fn dock_controls(app: &mut App, ui: &mut Ui, room: f32) {
    // Room is kept for "Stop recording", which is wider than "Record idea", so
    // that nothing goes away when a recording starts.
    let room = if app.auto_write { room - 42.0 } else { room };
    let tight = room < 1042.0;
    let (with_tempo, with_recording, with_click) = (room >= 896.0, room >= 690.0, room >= 584.0);
    let gap = if tight { 2.0 } else { 8.0 };
    let size = if tight { 34.0 } else { 38.0 };
    let quiet = |on: bool| Tone::Quiet { on };
    if controls::round(ui, Icon::ToStart, size, quiet(false), &app.keys.hint("Go to start", Action::GoToStart)).clicked() {
        app.seek(0.0);
        app.view.scroll = 0.0;
    }
    if controls::round(ui, Icon::Stop, size, quiet(false), &app.keys.hint("Stop, back to where it started", Action::PlayStop)).clicked() {
        if app.playing {
            app.toggle_play();
        }
    }
    let recording = app.recording_from.is_some();
    let playing = app.playing && !recording;
    let (icon, words, action) = if playing { (Icon::Pause, "Pause where it is", Action::Pause) } else { (Icon::Play, "Play", Action::PlayStop) };
    if controls::round(ui, icon, 48.0, Tone::Main, &app.keys.hint(words, action)).clicked() {
        if playing {
            app.pause();
        } else {
            app.toggle_play();
        }
    }
    let hint = app.keys.hint("Record armed tracks", Action::Record);
    if controls::round(ui, Icon::Record, size, Tone::Record { on: recording }, &hint).clicked() {
        app.toggle_record();
    }
    // Switched on in the sidebar; while it is, it can be seen and stopped here.
    if app.auto_write && controls::round(ui, Icon::Sliders, size, Tone::Red { on: true }, "Stop writing automation").clicked() {
        app.auto_write = false;
    }

    ui.add_space(if tight { 2.0 } else { 4.0 });
    clock(app, ui, if tight { 104.0 } else { 118.0 });
    ui.add_space(if tight { 6.0 } else { 14.0 });

    if with_tempo {
        tempo_fields(app, ui);
        divide(ui, tight);
    }

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = if tight { 4.0 } else { 2.0 };
        let looping = app.session.project.loop_enabled;
        let hint = app.keys.hint("Loop playback", Action::Loop);
        if dock_switch(ui, tight, Icon::Loop, "Loop", looping, false, &hint).clicked() {
            app.toggle_loop();
        }
        if with_click {
            if dock_switch(ui, tight, Icon::Metronome, "Click", app.metronome, false, "Metronome").clicked() {
                app.metronome = !app.metronome;
            }
            snap_button(app, ui, tight);
        }
    });
    if with_recording {
        divide(ui, tight);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = if tight { 4.0 } else { 2.0 };
            count_in_button(app, ui, tight);
            punch_button(app, ui, tight);
        });
    }
    ui.add_space(gap);
    let hint = app.keys.hint(
        "Record an idea at once: arms a track, starts recording and names the file by the date and time",
        Action::RecordIdea,
    );
    if idea_button(ui, recording, &hint) {
        app.record_idea();
    }
}

/// The tempo and the time signature.
fn tempo_fields(app: &mut App, ui: &mut Ui) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 32.0;
        let w = &mut ui.visuals_mut().widgets;
        for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            state.corner_radius = CornerRadius::same(16);
        }
        // The tempo in force at the playhead, which may be a tempo change.
        let here = app.position();
        let mut tempo = app.session.project.tempo_at(here);
        let drag = egui::DragValue::new(&mut tempo)
            .range(MIN_TEMPO_BPM..=MAX_TEMPO_BPM)
            .speed(0.25)
            .max_decimals(2)
            .suffix(" BPM");
        let hint = if app.session.project.has_tempo_changes() { "Tempo at the playhead (double-click to type)" } else { "Project tempo (double-click to type)" };
        if ui.add(drag).on_hover_text(hint).changed() {
            app.session.project.set_tempo_at(here, tempo);
        }
        signature(app, ui, "denominator");
    });
}

/// A thin line between two groups of the dock.
fn divide(ui: &mut Ui, tight: bool) {
    let width = if tight { 9.0 } else { 15.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, theme::c().dock_raised));
}

/// Something in the dock that is on or off, with its word where there is room.
fn dock_switch(ui: &mut Ui, tight: bool, icon: Icon, word: &str, on: bool, red: bool, hint: &str) -> egui::Response {
    if tight {
        return controls::round(ui, icon, 34.0, if red { Tone::Red { on } } else { Tone::Quiet { on } }, hint);
    }
    controls::labelled(ui, icon, word, on, red, hint)
}

/// Beats per bar and what a beat is.
pub(super) fn signature(app: &mut App, ui: &mut Ui, id: &str) {
    // The one in force at the playhead, which may be a change.
    let here = app.position();
    let before = app.session.project.signature_at(here);
    let mut signature = before;
    ui.horizontal(|ui| signature_fields(ui, id, &mut signature));
    if signature != before {
        app.session.project.set_signature_at(here, signature);
    }
}

pub(super) fn signature_fields(ui: &mut Ui, id: impl egui::AsIdSalt, signature: &mut ld_core::TimeSignature) {
    ui.spacing_mut().interact_size.x = 34.0;
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add(egui::DragValue::new(&mut signature.numerator).range(1..=32).speed(0.05)).on_hover_text("Beats per bar");
    ui.label(RichText::new("/").color(theme::c().dim));
    controls::combo(id).width(30.0).selected_text(signature.denominator.to_string()).show_ui(ui, |ui| {
        for value in [2, 4, 8, 16] {
            ui.selectable_value(&mut signature.denominator, value, value.to_string());
        }
    });
}

fn count_in_button(app: &mut App, ui: &mut Ui, tight: bool) {
    let chosen = app.settings.count_in_bars;
    let hint = format!("{}. Clicks before playing or recording starts, so you can get ready.", count_in_label(chosen));
    let button = dock_switch(ui, tight, Icon::CountIn, "Count-in", chosen > 0, false, &hint);
    let mut bars = chosen;
    controls::menu_under(&button, |ui| {
        for choice in COUNT_IN_CHOICES {
            if controls::menu_line(ui, Some(choice == chosen), &count_in_label(choice), "", true).clicked() {
                bars = choice;
                ui.close();
            }
        }
    });
    if bars != chosen {
        app.set_count_in(bars);
    }
}

fn punch_button(app: &mut App, ui: &mut Ui, tight: bool) {
    let hint = "Punch-in: mark a part by dragging in the ruler, then record. The song plays from two bars before, \
                only the marked part is replaced, and recording stops by itself.";
    if dock_switch(ui, tight, Icon::Punch, "Punch-in", app.punch, true, hint).clicked() {
        toggle_punch(app);
    }
}

pub(super) fn toggle_punch(app: &mut App) {
    app.punch = !app.punch;
    // The mark is the loop's, so an old loop becomes what is replaced: say
    // what is marked now.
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

fn snap_button(app: &mut App, ui: &mut Ui, tight: bool) {
    let hint = if app.snap {
        format!("Snap to grid: {} (hold Shift to bypass)", app.grid.label())
    } else {
        "Snap to grid is off".to_string()
    };
    let button = dock_switch(ui, tight, Icon::Snap, "Snap", app.snap, false, &hint);
    controls::menu_under(&button, |ui| {
        if controls::menu_line(ui, Some(app.snap), "Snap to grid", "", true).clicked() {
            app.snap = !app.snap;
        }
        ui.separator();
        for grid in Grid::ALL {
            if controls::menu_line(ui, Some(app.grid == grid), grid.label(), "", true).clicked() {
                app.grid = grid;
                ui.close();
            }
        }
    });
}

/// Where the song is, in bars and beats, with the time under it.
fn clock(app: &App, ui: &mut Ui, width: f32) {
    let t = theme::c();
    let position = app.position();
    let project = &app.session.project;
    // The song stands still while the count-in plays, so the clock says so.
    let counting = app.audio.controller.as_ref().and_then(|c| c.counting_in());
    // Before a punch-in's mark the song plays but nothing is replaced yet: the
    // clock counts the beats left to the mark.
    let run_up = app.punching.as_ref().filter(|p| position < p.from).map(|p| {
        let beats = if project.has_uneven_beats() {
            project.beat_at(p.from) - project.beat_at(position)
        } else {
            (p.from - position) / project.beat_seconds()
        };
        beats.ceil().max(1.0) as u32
    });
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 48.0), Sense::hover());
    let painter = ui.painter();
    let words = match (counting, run_up) {
        (Some(beat), _) => Some(count_in_words(beat, app.settings.count_in_bars, project.signature_at(position).numerator)),
        (None, Some(beats)) => Some(format!("Punch in {beats}")),
        (None, None) => None,
    };
    let shown = if let Some(words) = words {
        let (main, bar) = words.split_once("  ").unwrap_or((&words, ""));
        let middle = if bar.is_empty() { rect.center().y } else { rect.top() + 17.0 };
        let right = Pos2::new(rect.right(), middle);
        theme::paint_tabular(painter, right, egui::Align2::RIGHT_CENTER, main, theme::display(20.0), t.red_text, 1.0);
        painter.text(Pos2::new(rect.right(), rect.top() + 37.0), egui::Align2::RIGHT_CENTER, bar, theme::regular(12.0), t.red_text);
        words.clone()
    } else {
        let bars = project.format_bar_beat(position);
        let bars = bars.trim();
        let size = if bars.len() > 8 { 21.0 } else { 25.0 };
        let time = format_clock(position);
        let right = |y: f32| Pos2::new(rect.right(), rect.top() + y);
        theme::paint_tabular(painter, right(18.0), egui::Align2::RIGHT_CENTER, bars, theme::display(size), t.text, 1.0);
        theme::paint_tabular(painter, right(38.0), egui::Align2::RIGHT_CENTER, time.trim(), theme::regular(12.0), t.dim, 1.0);
        format!("{bars}  {time}")
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &shown));
}

/// Widest a message gets before it wraps onto another line.
const MESSAGE_WIDTH: f32 = 620.0;

/// The latest message, in a pill just above the dock, where there is room for
/// all of it, or under the menus while a window is open there. It floats, so nothing moves when it comes and goes.
fn message_note(app: &mut App, ctx: &egui::Context, dock: Rect) {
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
    let t = theme::c();
    let mut close = false;
    // Over the work and its windows, but behind a question that waits.
    let order = if app.dialog.is_some() { egui::Order::Middle } else { egui::Order::Foreground };
    // The effect window and the piano roll have their buttons over the dock.
    let (pivot, y) = if app.fx_window.is_some() || app.piano.is_some() {
        (egui::Align2::CENTER_TOP, ctx.content_rect().top() + 58.0 - lift)
    } else {
        (egui::Align2::CENTER_BOTTOM, dock.top() - 12.0 + lift)
    };
    egui::Area::new(egui::Id::unique("message-note"))
        .order(order)
        .pivot(pivot)
        .fixed_pos(Pos2::new(dock.center().x, y))
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_opacity(opacity);
            egui::Frame::NONE
                .fill(if is_error { t.toast_bad } else { t.toast })
                .corner_radius(CornerRadius::same(22))
                .shadow(theme::shadow(t, 10, 32, 0.5))
                .inner_margin(egui::Margin { left: 18, right: 10, top: 9, bottom: 9 })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // As wide as its words, up to the widest.
                        let galley = ui.painter().layout(message.clone(), theme::regular(13.0), t.text, MESSAGE_WIDTH);
                        let (place, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
                        ui.painter().galley(place.min, galley, t.text);
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &message));
                        close = controls::round(ui, Icon::Close, 26.0, Tone::Quiet { on: false }, "Close").clicked();
                    });
                });
        });
    if close {
        app.status = None;
    }
}

/// Bars of count-in on offer.
pub(super) const COUNT_IN_CHOICES: [u32; 4] = [0, 1, 2, 4];

/// What the clock says during the count-in: the beat within its bar, as a
/// player counts it, and which bar of how many when there are several.
/// `beat` counts every beat of the count-in from 1.
fn count_in_words(beat: u32, bars: u32, beats_per_bar: u32) -> String {
    let per_bar = beats_per_bar.max(1);
    let (bar, in_bar) = ((beat - 1) / per_bar + 1, (beat - 1) % per_bar + 1);
    if bars > 1 { format!("Count-in {in_bar}  bar {bar}/{bars}") } else { format!("Count-in {in_bar}") }
}

/// The same where "Count-in" stands beside it.
pub(super) fn bars_words(bars: u32) -> String {
    match bars {
        0 => "Off".to_string(),
        1 => "1 bar".to_string(),
        n => format!("{n} bars"),
    }
}

fn count_in_label(bars: u32) -> String {
    match bars {
        0 => "Count-in off".to_string(),
        1 => "Count-in 1 bar".to_string(),
        n => format!("Count-in {n} bars"),
    }
}

/// How long the audio readout keeps its figures before looking again.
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
    let running = app.audio.io.is_some() && !app.audio.stalled();
    // The dot takes the place of the space in front.
    let label = format!("     {text}");
    let words = controls::chip_width(ui, &label) - 22.0;
    // The song's name needs the room more in a small window.
    let least = if ui.ctx().content_rect().width() < 1000.0 { 0.0 } else { READOUT_WIDTH };
    let response = controls::chip_response(ui, false, &label, least);
    let dot = Pos2::new(response.rect.center().x - words / 2.0 + 5.0, response.rect.center().y);
    ui.painter().circle_filled(dot, 3.5, if running { theme::c().green } else { theme::c().red });
    if response.on_hover_text(hint).clicked() {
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
