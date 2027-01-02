//! The sidebar at the right of the lanes: every setting of the selected track,
//! the selected item or the song, in one place and under headings.
//!
//! It follows what was clicked last. In a window too small for it to stay
//! beside the lanes it is closed until it is asked for.

use super::controls::{self, Bit, Btn, Icon, Tone, name};
use super::motion::Pages;
use super::toolbar::MARGIN;
use super::{App, automation, dialogs, fx, mixer, stretch_markers, take_lanes, theme, toolbar, tracks};
use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Sense, Ui, UiBuilder, Vec2};
use ld_core::time::Grid;
use ld_core::{Clip, ClipId, MAX_TEMPO_BPM, MIN_TEMPO_BPM, TrackId};
use std::collections::BTreeSet;
use std::time::Instant;

const WIDTH: f32 = 300.0;
/// Space between the sidebar's edges and what is in it.
const PAD: f32 = 16.0;
/// The narrowest window that has the sidebar beside the lanes by itself.
const WIDE_ENOUGH: f32 = 1180.0;
/// The column with the names of settings, so that every field starts at one
/// place.
const NAMES: f32 = 78.0;
/// How wide the fields beside them are.
const FIELDS: f32 = WIDTH - 2.0 * PAD - NAMES - 10.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    Track,
    Item,
    Song,
}

#[derive(Default)]
pub(super) struct Inspector {
    pub tab: Tab,
    /// The window is too small for it, unless `asked`.
    narrow: bool,
    asked: bool,
    /// What was selected when it was last looked at.
    seen: (BTreeSet<ClipId>, Option<TrackId>),
    /// The tabs lie side by side.
    pub pages: Pages,
}

pub(super) fn is_shown(app: &App) -> bool {
    if app.inspector.narrow { app.inspector.asked } else { app.show_inspector }
}

/// Opens or closes it. In a small window this is not kept for a large one.
pub(super) fn toggle(app: &mut App) {
    set_shown(app, !is_shown(app));
}

fn set_shown(app: &mut App, shown: bool) {
    if app.inspector.narrow {
        app.inspector.asked = shown;
    } else {
        app.show_inspector = shown;
    }
}

pub(super) fn open(app: &mut App, tab: Tab) {
    app.inspector.tab = tab;
    // So that a selection made just before does not change the tab again.
    app.inspector.seen = (app.session.selection.clone(), app.session.selected_track);
    set_shown(app, true);
}

/// Shows the settings of one item.
pub(super) fn open_item(app: &mut App, clip: ClipId) {
    app.session.select_clip(clip, false);
    open(app, Tab::Item);
}

/// Notes the window's size, and turns to what was selected since the last
/// frame. The song's settings are about neither, so they stay.
pub(super) fn follow(app: &mut App, ctx: &egui::Context) {
    let narrow = ctx.content_rect().width() < WIDE_ENOUGH;
    if narrow != app.inspector.narrow {
        app.inspector.narrow = narrow;
        app.inspector.asked = false;
    }
    let now = (app.session.selection.clone(), app.session.selected_track);
    let seen = &app.inspector.seen;
    if now == *seen {
        return;
    }
    let (items, track) = (now.0 != seen.0, now.1 != seen.1);
    if app.inspector.tab != Tab::Song {
        if items && !now.0.is_empty() {
            app.inspector.tab = Tab::Item;
        } else if track || now.0.is_empty() {
            app.inspector.tab = Tab::Track;
        }
    }
    app.inspector.seen = now;
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let mut shown = is_shown(app);
    let before = shown;
    let margin = egui::Margin { left: 0, right: MARGIN as i8, top: 0, bottom: MARGIN as i8 };
    egui::Panel::right("inspector")
        .resizable(false)
        .drag_to_open(false)
        .exact_size(WIDTH + MARGIN)
        .frame(egui::Frame::NONE.inner_margin(margin))
        .show_separator_line(false)
        .show_collapsible(ui, &mut shown, |ui| {
            let island = ui.max_rect();
            ui.painter().rect_filled(island, CornerRadius::same(controls::ISLAND), theme::c().island);
            let inner = island.shrink2(Vec2::new(PAD, 12.0));
            let mut inside = ui.new_child(UiBuilder::new().max_rect(inner).id_salt("inspector"));
            contents(app, &mut inside);
            ui.allocate_rect(island, Sense::hover());
        });
    if shown != before {
        set_shown(app, shown);
    }
}

fn contents(app: &mut App, ui: &mut Ui) {
    let line = Vec2::new(ui.available_width(), 34.0);
    ui.allocate_ui_with_layout(line, Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_size(line);
        let hint = app.keys.hint("Hide the sidebar", super::Action::Sidebar);
        if controls::round(ui, Icon::Close, 28.0, Tone::Quiet { on: false }, "Hide the sidebar").on_hover_text(hint).clicked() {
            set_shown(app, false);
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let tabs = [(Tab::Track, "Track"), (Tab::Item, "Item"), (Tab::Song, "Song")];
            controls::segmented_sized(ui, "inspector-tabs", &mut app.inspector.tab, &tabs, 28.0, 13.0);
        });
    });
    ui.add_space(12.0);
    let tab = app.inspector.tab;
    // A page slides to the edges of the sidebar, not of what is in it.
    let area = ui.available_rect_before_wrap().expand2(Vec2::new(PAD, 0.0));
    let mut pages = std::mem::take(&mut app.inspector.pages);
    pages.show(ui, tab as usize, area, |ui| page(app, ui, tab));
    app.inspector.pages = pages;
}

fn page(app: &mut App, ui: &mut Ui, tab: Tab) {
    egui::ScrollArea::vertical().id_salt(("inspector", tab as u8)).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(WIDTH - 2.0 * PAD);
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
        match tab {
            Tab::Track => track_tab(app, ui),
            Tab::Item => item_tab(app, ui),
            Tab::Song => song_tab(app, ui),
        }
        ui.add_space(8.0);
    });
}

/// A group of settings under its heading.
fn section(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(8.0);
    let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(line.x_range(), line.top(), egui::Stroke::new(1.0, theme::c().line));
    ui.add(egui::Label::new(controls::strong(title)).selectable(false));
    ui.add_space(2.0);
    add(ui);
}

/// Names at the left and their fields at the right, one to a line.
fn fields(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    egui::Grid::new(("inspector", id)).num_columns(2).min_col_width(NAMES).min_row_height(28.0).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.spacing_mut().interact_size.x = 96.0;
        add(ui);
    });
}

/// What the tab is about, at its top.
fn subject(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(Vec2::new(12.0, 28.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 5.0, color);
        ui.add(egui::Label::new(RichText::new(text).font(theme::semibold(16.0))).truncate().selectable(false));
    });
}

fn quiet_words(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme::c().dim)).wrap().selectable(false));
}

/// A list as wide as the fields.
fn choice(id: &str, shown: String) -> egui::ComboBox<'static> {
    controls::combo(("inspector", id)).width(FIELDS).truncate().selected_text(shown)
}

/// One undo step for a whole drag of a field, or for a typed value.
fn one_step(app: &mut App, response: &egui::Response, label: &'static str) {
    if response.drag_started() || response.gained_focus() {
        app.session.begin(label);
    }
}

// ---- the track ----------------------------------------------------------

fn track_tab(app: &mut App, ui: &mut Ui) {
    let Some(id) = app.session.selected_track.filter(|&t| app.session.project.track(t).is_some()) else {
        subject(ui, "Master", theme::c().master);
        quiet_words(ui, "Click a track to see its settings here.");
        section(ui, "Effects", |ui| fx::list(app, ui, None));
        section(ui, "Automation", |ui| automation_rows(app, ui, None));
        return;
    };
    let ids = tracks::targets(app, id);
    let Some(track) = app.session.project.track(id) else { return };
    let (color, folder, instrument, takes) = (track.color, track.folder, track.has_instrument(), track.takes.len());
    let mut text = track.name.clone();
    ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(Vec2::new(12.0, 28.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 5.0, theme::color(color));
        if ids.len() > 1 {
            name_together(app, ui, id, ids.len());
            return;
        }
        let field = egui::TextEdit::singleline(&mut text).font(theme::semibold(14.0)).desired_width(f32::INFINITY);
        let response = ui.add(field);
        one_step(app, &response, "Rename track");
        if response.changed() && let Some(track) = app.session.project.track_mut(id) {
            track.name = text;
        }
    });
    if ids.len() > 1 {
        quiet_words(ui, &format!("The name, colour, arming, instrument and the lanes shown change for all {} selected tracks.", ids.len()));
    }
    tracks::color_dots(app, ui, id, &ids);

    if !folder {
        section(ui, "Recording", |ui| fields(ui, "recording", |ui| recording_rows(app, ui, id, instrument)));
        section(ui, "Instrument", |ui| instrument_row(app, ui, id, &ids));
    }
    section(ui, "Effects", |ui| fx::list(app, ui, Some(id)));
    section(ui, "Output and sends", |ui| {
        fields(ui, "output", |ui| {
            name(ui, "Plays into");
            mixer::output(app, ui, id, FIELDS);
            ui.end_row();
        });
        mixer::send_rows(app, ui, id);
        let add = ui.add(Btn::soft("Add send").icon(Icon::Plus));
        controls::menu_under(&add, |ui| mixer::add_send_lines(app, ui, id));
    });
    section(ui, "Automation", |ui| automation_rows(app, ui, Some(id)));
    if takes > 0 {
        section(ui, "Takes", |ui| {
            let mut open = app.view.takes_open.contains(&id);
            let words = if takes == 1 { "Show the take under the track".to_string() } else { format!("Show the {takes} takes under the track") };
            if controls::check(ui, &mut open, &words).changed() {
                if open {
                    app.view.takes_open.insert(id);
                } else {
                    app.view.takes_open.remove(&id);
                }
            }
            let hint = "Throws the takes away and keeps what plays now";
            if ui.add(Btn::soft("Keep only what plays")).on_hover_text(hint).clicked() {
                app.session.crop_to_comp(id);
            }
        });
    }
}

/// The name of several tracks: each is given it with its number, once the
/// field is left.
fn name_together(app: &mut App, ui: &mut Ui, id: TrackId, count: usize) {
    let memory = egui::Id::unique(("name-together", id));
    let mut text = ui.data(|d| d.get_temp::<String>(memory)).unwrap_or_default();
    let field = egui::TextEdit::singleline(&mut text).hint_text(format!("Name all {count} tracks")).desired_width(f32::INFINITY);
    let response = ui.add(field).on_hover_text("Each gets the name with a number");
    if response.lost_focus() {
        if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            tracks::rename(app, id, &text);
        }
        text.clear();
    }
    ui.data_mut(|d| d.insert_temp(memory, text));
}

fn recording_rows(app: &mut App, ui: &mut Ui, id: TrackId, instrument: bool) {
    let recording = app.recording_from.is_some();
    let Some(track) = app.session.project.track(id) else { return };
    let (armed, monitor) = (track.armed, track.monitor);
    name(ui, "Armed");
    ui.add_enabled_ui(!recording, |ui| {
        if controls::switch(ui, armed, "Arm for recording").on_hover_text("An armed track is recorded into").clicked() {
            tracks::set_bit(app, id, Bit::Arm, !armed);
        }
    });
    ui.end_row();
    name(ui, "Input");
    if instrument {
        super::midi_inputs::track_chip(app, ui, id);
    } else {
        tracks::input_chip(app, ui, id);
    }
    ui.end_row();
    name(ui, "Monitor");
    let (can, hint) = tracks::monitoring(app);
    ui.add_enabled_ui(can, |ui| {
        let switch = controls::switch(ui, monitor, "Monitor the input").on_hover_text(hint).on_disabled_hover_text(hint);
        if switch.clicked() && let Some(track) = app.session.project.track_mut(id) {
            track.monitor = !monitor;
        }
    });
    ui.end_row();
}

fn instrument_row(app: &mut App, ui: &mut Ui, id: TrackId, ids: &[TrackId]) {
    let first = app.session.project.track(id).and_then(|t| t.fx.first()).filter(|f| f.instrument);
    let slot = first.map(|f| (f.id, fx::display_name(&app.plugins, f)));
    if let Some((slot, words)) = &slot {
        if fx::name_row(ui, *slot, words) {
            app.fx_window = Some(Some(id));
            app.fx_selected = Some(*slot);
        }
    } else {
        quiet_words(ui, "Plays the MIDI items of this track.");
    }
    let words = if slot.is_some() { "Change" } else { "Choose instrument" };
    let button = ui.add(Btn::soft(words).icon_after(Icon::Down));
    controls::menu_under(&button, |ui| tracks::instrument_menu(app, ui, id, ids));
}

/// The lanes that are shown, a way to show more, and writing them.
fn automation_rows(app: &mut App, ui: &mut Ui, owner: automation::Owner) {
    let project = &app.session.project;
    let shown = automation::visible(&app.view.auto_shown, &app.view.auto_hidden, project, owner, &app.view.plugin_settings);
    for target in shown {
        let words = automation::name(&app.session.project, owner, &target, &app.view.plugin_settings);
        let line = Vec2::new(ui.available_width(), 28.0);
        ui.allocate_ui_with_layout(line, Layout::right_to_left(Align::Center), |ui| {
            ui.set_min_size(line);
            let hint = format!("Hide the lane {words}. Its points still play.");
            if controls::round(ui, Icon::Close, 26.0, Tone::Quiet { on: false }, &hint).clicked() {
                automation::toggle(app, owner, &target);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(&words).truncate().selectable(false));
            });
        });
    }
    let button = ui.add(Btn::soft("Show a lane").icon(Icon::Plus));
    controls::menu_under(&button, |ui| {
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| automation::choose_menu(app, ui, owner));
    });
    controls::check(ui, &mut app.auto_write, "Write while playing")
        .on_hover_text("Faders, knobs and effect settings moved while the song plays are written into their lanes.");
}

// ---- the item -----------------------------------------------------------

fn item_tab(app: &mut App, ui: &mut Ui) {
    let chosen = app.session.selection.len();
    let first = app.session.selection.iter().next().copied();
    let Some(clip) = first.and_then(|id| app.session.project.clip(id).cloned()) else {
        ui.add_space(4.0);
        ui.add(egui::Label::new(controls::strong("No item selected")).selectable(false));
        quiet_words(ui, "Click an item to see its settings here.");
        return;
    };
    let id = clip.id;
    let mut text = clip.name.clone();
    let field = egui::TextEdit::singleline(&mut text).font(theme::semibold(14.0)).desired_width(f32::INFINITY);
    let response = ui.add(field);
    one_step(app, &response, "Rename item");
    if response.changed() && let Some(c) = app.session.project.clip_mut(id) {
        c.name = text;
    }
    if chosen > 1 {
        quiet_words(ui, &format!("One of the {chosen} selected items. Changes here are for this one."));
    }
    if clip.is_midi() {
        section(ui, "Notes", |ui| notes_rows(app, ui, id, &clip));
    }
    section(ui, "Place", |ui| fields(ui, "place", |ui| place_rows(app, ui, id, &clip)));
    section(ui, if clip.is_midi() { "Fades" } else { "Volume and fades" }, |ui| {
        fields(ui, "level", |ui| level_rows(app, ui, id, &clip));
    });
    section(ui, if clip.is_midi() { "Speed" } else { "Speed and pitch" }, |ui| speed_rows(app, ui, id, &clip));
    if app.session.takes_track().is_some() && chosen > 1 {
        section(ui, "Takes", |ui| {
            quiet_words(ui, "Lays the selected items over each other, to pick the best parts.");
            if ui.add(Btn::soft("Turn into takes")).clicked() {
                take_lanes::turn_into_takes(app);
            }
        });
    }
    if !clip.is_midi() {
        section(ui, "File", |ui| file_rows(app, ui, &clip));
    }
}

fn seconds(value: &mut f64) -> egui::DragValue<'_> {
    egui::DragValue::new(value).speed(0.01).fixed_decimals(3).suffix(" s").range(0.0..=1.0e6)
}

fn place_rows(app: &mut App, ui: &mut Ui, id: ClipId, clip: &Clip) {
    let (mut start, mut end) = (clip.start, clip.end());
    name(ui, "Start");
    let response = ui.add(seconds(&mut start));
    one_step(app, &response, "Move item");
    if response.changed() && let Some(c) = app.session.project.clip_mut(id) {
        c.start = start.max(0.0);
    }
    ui.end_row();
    name(ui, "End");
    let response = ui.add(seconds(&mut end));
    one_step(app, &response, "Trim item end");
    if response.changed() && end > clip.start {
        app.session.project.trim_clip_end(id, end);
    }
    ui.end_row();
}

fn level_rows(app: &mut App, ui: &mut Ui, id: ClipId, clip: &Clip) {
    if !clip.is_midi() {
        let mut gain = clip.gain_db;
        name(ui, "Volume");
        let response = ui.add(egui::DragValue::new(&mut gain).range(-60.0..=ld_core::MAX_CLIP_GAIN_DB).speed(0.1).suffix(" dB"));
        one_step(app, &response, "Item volume");
        if response.changed() && let Some(c) = app.session.project.clip_mut(id) {
            c.gain_db = gain;
        }
        ui.end_row();
    }
    // Fades an older version left on a MIDI item are not heard.
    let heard = !clip.is_midi() || clip.fades_notes;
    let (mut fade_in, mut fade_out) = if heard { (clip.fade_in, clip.fade_out) } else { (0.0, 0.0) };
    name(ui, "Fade in");
    let response = ui.add(seconds(&mut fade_in));
    one_step(app, &response, "Fade in");
    if response.changed() {
        app.session.project.set_clip_fades(id, Some(fade_in), None);
    }
    ui.end_row();
    name(ui, "Fade out");
    let response = ui.add(seconds(&mut fade_out));
    one_step(app, &response, "Fade out");
    if response.changed() {
        app.session.project.set_clip_fades(id, None, Some(fade_out));
    }
    ui.end_row();
}

fn speed_rows(app: &mut App, ui: &mut Ui, id: ClipId, clip: &Clip) {
    fields(ui, "speed", |ui| super::arrange::speed_fields(app, ui, id, clip));
    let mut follows = clip.follows_tempo;
    let how = if clip.is_midi() { "its notes move with the beats" } else { "it plays faster or slower to fit" };
    let switch = controls::check(ui, &mut follows, "Follow tempo changes")
        .on_hover_text(format!("When the tempo changes, the item keeps its bars and beats: {how}."));
    if switch.changed() {
        app.session.begin("Follow tempo changes");
        if let Some(c) = app.session.project.clip_mut(id) {
            c.follows_tempo = follows;
        }
    }
    if !clip.is_midi() {
        let marks = clip.stretch_markers.len();
        ui.add_space(4.0);
        fields(ui, "markers", |ui| {
            name(ui, "Markers");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let cursor = app.session.cursor;
                let inside = cursor > clip.start && cursor < clip.end();
                let hint = "Drag a stretch marker in the item to stretch the sound on both sides of it. Put the cursor inside the item to add one.";
                let add = ui.add_enabled(inside, Btn::soft("Add at cursor").height(28.0));
                if add.on_hover_text(hint).on_disabled_hover_text(hint).clicked() {
                    stretch_markers::add_at_cursor(app, id);
                }
                if marks > 0 && ui.add(Btn::quiet(format!("Clear {marks}")).height(28.0)).clicked() {
                    stretch_markers::clear(app, id);
                }
            });
            ui.end_row();
        });
    }
    if clip.is_stretched() && ui.add(Btn::soft("Back to normal")).on_hover_text("The speed and pitch it was recorded at").clicked() {
        super::arrange::normal_speed(app, id);
    }
}

fn notes_rows(app: &mut App, ui: &mut Ui, id: ClipId, clip: &Clip) {
    ui.horizontal(|ui| {
        if ui.add(Btn::soft("Edit notes...")).clicked() {
            super::piano::open(app, id);
        }
        let count = clip.notes.len();
        quiet_words(ui, &if count == 1 { "1 note".to_string() } else { format!("{count} notes") });
    });
    let mut held = clip.plays_held_notes;
    let switch = controls::check(ui, &mut held, "Play notes held over its start").on_hover_text(
        "A note that starts before the item's start and is still held there sounds from the start. \
         Items made by earlier versions of Wren leave such notes out, as they did then.",
    );
    if switch.changed() {
        app.session.begin("Held notes");
        if let Some(c) = app.session.project.clip_mut(id) {
            c.plays_held_notes = held;
        }
    }
}

fn file_rows(app: &mut App, ui: &mut Ui, clip: &Clip) {
    let Some(media) = clip.source.media().and_then(|m| app.session.project.media(m)) else { return };
    let (path, mut mix_down) = (media.path.clone(), media.mix_down);
    controls::path(ui, &path.display().to_string(), 12.0, theme::c().dim);
    quiet_words(ui, &format!("Plays from {:.3} s into the file", clip.offset));
    // How the channels are mixed, if there is a choice.
    let channels = app.audio.library.get(&path).map_or(0, |f| f.file_channels);
    if channels > 2 {
        let choice = controls::check(ui, &mut mix_down, &format!("Mix all {channels} channels to stereo"))
            .on_hover_text("Off plays the first two. This applies to every item using this file.");
        if choice.changed() {
            app.session.set_mix_down(&[path], mix_down);
        }
    }
}

// ---- the song -----------------------------------------------------------

fn song_tab(app: &mut App, ui: &mut Ui) {
    let title = app.session.title();
    subject(ui, title.trim_start_matches("* ").trim_end_matches(" - Wren"), theme::c().violet);
    section(ui, "Tempo", |ui| tempo_rows(app, ui));
    section(ui, "Playing and recording", |ui| {
        fields(ui, "playing", |ui| {
            name(ui, "Count-in");
            let chosen = app.settings.count_in_bars;
            let mut bars = chosen;
            choice("count-in", toolbar::bars_words(chosen)).show_ui(ui, |ui| {
                for option in toolbar::COUNT_IN_CHOICES {
                    ui.selectable_value(&mut bars, option, toolbar::bars_words(option));
                }
            });
            if bars != chosen {
                app.set_count_in(bars);
            }
            ui.end_row();
        });
        controls::check(ui, &mut app.metronome, "Metronome");
        let mut punch = app.punch;
        let hint = "Recording replaces only the part marked in the ruler, and stops by itself.";
        if controls::check(ui, &mut punch, "Punch-in").on_hover_text(hint).changed() {
            toolbar::toggle_punch(app);
        }
    });
    section(ui, "Editing", |ui| {
        fields(ui, "editing", |ui| {
            name(ui, "Grid");
            choice("grid", app.grid.label().to_string()).show_ui(ui, |ui| {
                for grid in Grid::ALL {
                    ui.selectable_value(&mut app.grid, grid, grid.label());
                }
            });
            ui.end_row();
        });
        controls::check(ui, &mut app.snap, "Snap to grid").on_hover_text("Hold Shift to move freely");
        let crossfade = &mut app.settings.layout.crossfade;
        let switch = controls::check(ui, crossfade, "Crossfade overlapping items");
        if switch.on_hover_text("An item dragged or pasted over the end of another fades into it.").changed() {
            app.layout_changed = Some(Instant::now());
        }
    });
    section(ui, "Project folder", |ui| folder_rows(app, ui));
}

fn tempo_rows(app: &mut App, ui: &mut Ui) {
    let here = app.position();
    fields(ui, "tempo", |ui| {
        name(ui, "Tempo");
        let mut tempo = app.session.project.tempo_set_at(here);
        let field = egui::DragValue::new(&mut tempo).range(MIN_TEMPO_BPM..=MAX_TEMPO_BPM).speed(0.25).max_decimals(2).suffix(" BPM");
        let hint = if app.session.project.has_tempo_changes() { "At the playhead" } else { "Of the whole song" };
        let response = ui.add(field).on_hover_text(hint);
        one_step(app, &response, "Tempo");
        if response.changed() {
            app.session.project.set_tempo_at(here, tempo);
        }
        ui.end_row();
        name(ui, "Signature");
        toolbar::signature(app, ui, "inspector-denominator");
        ui.end_row();
    });
    controls::check(ui, &mut app.show_tempo, "Tempo lane under the ruler");
    ui.horizontal(|ui| {
        place_name(ui, "At cursor");
        if ui.add(Btn::soft("Tempo")).on_hover_text("Changes the tempo from the cursor on").clicked() {
            super::tempo::add_at_cursor(app);
        }
        let hint = "Changes the time signature from the bar line nearest the cursor";
        if ui.add(Btn::soft("Signature")).on_hover_text(hint).clicked() {
            super::tempo::add_signature(app, app.session.cursor);
        }
    });
    change_rows(app, ui);
}

/// A change of tempo or time signature, by its place in its list.
enum Change {
    Tempo(usize),
    Signature(usize),
}

/// The changes of tempo and time signature, in order, each with its settings
/// and a way to remove it.
fn change_rows(app: &mut App, ui: &mut Ui) {
    let project = &app.session.project;
    let (map, meters) = (project.tempo_map(), project.meter_map());
    let signatures = project.signature_changes.iter().enumerate();
    let signatures = signatures.map(|(i, c)| (meters.quarter_of_bar(f64::from(c.bar)), Change::Signature(i)));
    let mut changes: Vec<(f64, Change)> = project.tempo_changes.iter().enumerate().map(|(i, c)| (c.quarters, Change::Tempo(i))).collect();
    changes.extend(signatures);
    if changes.is_empty() {
        return;
    }
    changes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let places: Vec<String> = changes.iter().map(|(quarters, _)| bar_words(&project.format_bar_beat(map.seconds_at(*quarters)))).collect();

    ui.add_space(4.0);
    ui.spacing_mut().item_spacing.y = 6.0;
    let row = 28.0 + 6.0;
    egui::ScrollArea::vertical().id_salt("changes").max_height(row * 6.5).auto_shrink([false, true]).show_rows(ui, 28.0, changes.len(), |ui, rows| {
        for (place, (_, change)) in places[rows.clone()].iter().zip(&changes[rows]) {
            ui.horizontal(|ui| {
                ui.set_height(28.0);
                place_name(ui, place);
                match *change {
                    Change::Tempo(index) => tempo_change(app, ui, index),
                    Change::Signature(index) => signature_change(app, ui, index),
                }
            });
        }
    });
}

/// A name as wide as those in the grids, for a row outside one.
fn place_name(ui: &mut Ui, words: &str) {
    ui.allocate_ui_with_layout(Vec2::new(NAMES, 28.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(NAMES);
        ui.add(egui::Label::new(RichText::new(words).color(theme::c().dim)).truncate().selectable(false));
    });
}

/// "Bar 3" for a place on a bar line, and "Bar 3.2" for its second beat.
fn bar_words(place: &str) -> String {
    let place = place.strip_suffix(".00").unwrap_or(place);
    format!("Bar {}", place.strip_suffix(".1").unwrap_or(place))
}

fn tempo_change(app: &mut App, ui: &mut Ui, index: usize) {
    let Some(change) = app.session.project.tempo_changes.get(index).copied() else { return };
    ui.push_id(("tempo", index), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.spacing_mut().interact_size.x = 58.0;
        let mut bpm = change.bpm;
        let field = egui::DragValue::new(&mut bpm).range(MIN_TEMPO_BPM..=MAX_TEMPO_BPM).speed(0.25).max_decimals(2);
        let response = ui.add(field).on_hover_text("BPM");
        one_step(app, &response, "Tempo");
        if response.changed() {
            app.session.project.move_tempo_change(index, change.quarters, bpm);
        }
        let hint = "The tempo moves to this little by little from the one before";
        if controls::chip(ui, change.gradual, "Gradual", hint) {
            app.session.begin("Gradual tempo change");
            app.session.project.set_tempo_gradual(index, !change.gradual);
        }
        if remove_at_end(ui, "Remove tempo change") {
            app.session.begin("Remove tempo change");
            app.session.project.remove_tempo_change(index);
        }
    });
}

/// A way to remove what its row is about, at the end of the row, so those of
/// every row are in one line.
fn remove_at_end(ui: &mut Ui, hint: &str) -> bool {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        controls::round(ui, Icon::Close, 26.0, Tone::Quiet { on: false }, hint).clicked()
    })
    .inner
}

fn signature_change(app: &mut App, ui: &mut Ui, index: usize) {
    let Some(change) = app.session.project.signature_changes.get(index).copied() else { return };
    ui.push_id(("signature", index), |ui| {
        let mut signature = change.signature;
        toolbar::signature_fields(ui, "denominator", &mut signature);
        if signature != change.signature {
            app.session.project.put_signature_change(change.bar, signature);
        }
        if remove_at_end(ui, "Remove time signature change") {
            app.session.begin("Remove time signature change");
            app.session.project.remove_signature_change(index);
        }
    });
}

fn folder_rows(app: &mut App, ui: &mut Ui) {
    let folder = app.session.path.as_deref().map(|file| dialogs::render_folder(Some(file)));
    match folder {
        Some(folder) => controls::path(ui, &folder.display().to_string(), 12.0, theme::c().dim),
        None => quiet_words(ui, "Not saved yet"),
    }
    let idle = app.recording_from.is_none();
    ui.add_enabled_ui(idle, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            if ui.add(Btn::soft("Collect files")).on_hover_text("Copies all the audio the song plays into its folder, and saves.").clicked() {
                app.collect_files();
            }
            if ui.add(Btn::soft("Pack...")).on_hover_text("Puts the song and its audio in one file").clicked() {
                app.pack_project();
            }
            if ui.add(Btn::soft("Clean up...")).on_hover_text("Finds audio in the folder that nothing uses").clicked() {
                app.show_clean_up();
            }
            if ui.add(Btn::soft("Rename...")).on_hover_text("Renames the folder and the song").clicked() {
                app.name_anew();
            }
        });
    });
}
