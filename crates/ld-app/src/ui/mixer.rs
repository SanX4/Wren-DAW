//! The mixer: one channel strip per track, plus the master.

use super::controls::{self, Bit, Icon, Tone};
use super::toolbar::MARGIN;
use super::{App, auto_write, theme, tracks};
use eframe::egui::{self, Align, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Ui, UiBuilder, Vec2};
use ld_core::{AutoTarget, TrackId, db_to_fader, pan_to_lane};

const STRIP_WIDTH: f32 = 172.0;
const MASTER_WIDTH: f32 = 132.0;
/// The column of buttons at the left of a strip.
const LEFT: f32 = 92.0;
const PAD: f32 = 10.0;
/// How short and how tall the panel can be.
const LOWEST: f32 = 196.0;
const TALLEST: f32 = 440.0;
/// What the rest of the window needs: the menus, two tracks and the transport.
const ABOVE: f32 = 364.0;
/// A strip with less room than this has its pan knob and FX button in one row.
const FULL_BODY: f32 = 146.0;

/// Slides open and closed with Ctrl+M.
pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let mut open = app.show_mixer;
    let margin = egui::Margin { left: MARGIN as i8, right: MARGIN as i8, top: 0, bottom: MARGIN as i8 };
    // In a short window the mixer gives way to the tracks. It has a height of
    // its own there, so the one that was chosen comes back with the room.
    let room = (ui.ctx().content_rect().height() - ABOVE).clamp(LOWEST, TALLEST);
    let chosen = app.settings.layout.mixer_height;
    let short = chosen > room;
    let shown = egui::Panel::bottom(if short { "mixer-short" } else { "mixer" })
        .resizable(true)
        .drag_to_open(false)
        .default_size(chosen.min(room))
        .size_range(LOWEST..=room)
        .frame(egui::Frame::NONE.inner_margin(margin))
        .show_separator_line(false)
        .show_collapsible(ui, &mut open, |ui| {
            let island = ui.max_rect();
            ui.painter().rect_filled(island, CornerRadius::same(controls::ISLAND), theme::c().island);
            let inner = island.shrink(PAD);
            let mut inside = ui.new_child(UiBuilder::new().max_rect(inner));
            egui::ScrollArea::horizontal()
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(&mut inside, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        strip(app, ui, None, inner.height());
                        ui.add_space(4.0);
                        // Tracks inside a closed folder fold away with it.
                        let project = &app.session.project;
                        let ids: Vec<TrackId> = project.tracks.iter().map(|t| t.id).filter(|&t| !project.is_hidden(t)).collect();
                        for id in ids {
                            strip(app, ui, Some(id), inner.height());
                        }
                    });
                });
            ui.allocate_rect(island, Sense::hover());
        });
    // Not while it slides open or closed.
    if let Some(shown) = shown.filter(|_| open && !short) {
        let height = shown.response.rect.height().round();
        if (LOWEST..=TALLEST).contains(&height) {
            app.settings.layout.mixer_height = height;
        }
    }
    app.show_mixer = open;
}

/// One channel strip. `None` is the master bus.
fn strip(app: &mut App, ui: &mut Ui, id: Option<TrackId>, height: f32) {
    let t = theme::c();
    let width = if id.is_some() { STRIP_WIDTH } else { MASTER_WIDTH };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let (name, color, db) = match id {
        None => ("Master".to_string(), t.master, auto_write::heard_volume(app, None, app.session.project.master.volume_db)),
        Some(id) => match app.session.project.track(id) {
            Some(track) => (track.name.clone(), theme::color(track.color), auto_write::heard_volume(app, Some(id), track.volume_db)),
            None => return,
        },
    };
    let selected = id.is_some_and(|id| app.session.is_track_selected(id));
    let on = theme::fade(ui.ctx(), response.id.with("on"), selected);
    let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
    let rest = if id.is_none() { t.well } else { theme::mix(t.island, t.row, hover) };
    ui.painter().rect_filled(rect, CornerRadius::same(14), theme::mix(rest, t.row_on, on));
    if let Some(id) = id.filter(|_| response.clicked()) {
        tracks::click_track(app, ui, id);
    }

    let inner = rect.shrink2(Vec2::new(12.0, 9.0));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)).id_salt(("mixer-strip", id)));
    let ui = &mut ui;
    ui.set_clip_rect(ui.clip_rect().intersect(rect));
    if selected || id.is_none() {
        controls::row_colors(ui);
    }
    if id.is_none() {
        // The master's panel is as dark as a meter's groove.
        ui.visuals_mut().extreme_bg_color = t.track;
    }

    // The name, with its colour before it and its volume after it.
    let line = inner.top() + 8.0;
    let folder = id.and_then(|id| app.session.project.track(id)).filter(|t| t.folder).map(|t| (t.id, t.collapsed));
    if let Some((folder, collapsed)) = folder {
        let project = &app.session.project;
        let inside = project.tracks.iter().filter(|t| project.is_inside(t.id, folder)).count();
        let place = Rect::from_center_size(Pos2::new(inner.left() + 5.0, line), Vec2::new(14.0, 22.0));
        let mut arrow = ui.new_child(UiBuilder::new().max_rect(place));
        if tracks::folder_arrow(&mut arrow, collapsed, inside, color) {
            app.session.project.set_collapsed(folder, !collapsed);
        }
    } else {
        ui.painter().circle_filled(Pos2::new(inner.left() + 4.5, line), 4.5, color);
    }
    let words = ui.painter().text(
        Pos2::new(inner.right(), line),
        egui::Align2::RIGHT_CENTER,
        theme::format_db(db).trim_end_matches(" dB"),
        theme::regular(11.5),
        t.dim,
    );
    let place = Rect::from_min_max(Pos2::new(inner.left() + 17.0, inner.top()), Pos2::new(words.left() - 6.0, inner.top() + 16.0));
    let mut label = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::left_to_right(Align::Center)));
    label.add(egui::Label::new(RichText::new(name).font(theme::semibold(13.0))).truncate().selectable(false));

    let body = Rect::from_min_max(Pos2::new(inner.left(), inner.top() + 26.0), inner.max);
    // From the top: effects, routing, pan, and the three round buttons,
    // spread over the height. With little of it, a track's effects go beside
    // its pan knob.
    let compact = id.is_some() && body.height() < FULL_BODY;
    let spread = if compact {
        (body.height() - 26.0 * 3.0 - 30.0) / 3.0
    } else {
        (body.height() - 26.0 * 4.0 - 30.0) / 4.0
    }
    .clamp(3.0, 12.0);
    let mut left = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(body.min, Vec2::new(LEFT, body.height()))).layout(Layout::top_down(Align::Min)));
    left.spacing_mut().item_spacing = Vec2::new(5.0, spread);
    let fx_count = app.session.project.fx_chain(id).map_or(0, Vec::len);
    let fx_label = if fx_count == 0 { "FX".to_string() } else { format!("FX {fx_count}") };
    let fx_width = if id.is_some() { LEFT } else { 64.0 };
    let mut open_fx = false;
    let effects = |ui: &mut Ui, width: f32| controls::chip_response(ui, false, &fx_label, width).on_hover_text("Effect chain").clicked();
    if !compact {
        open_fx = effects(&mut left, fx_width);
    }
    if let Some(id) = id {
        routing(app, &mut left, id);
        let Some(mut pan) = app.session.project.track(id).map(|t| auto_write::heard_pan(app, Some(id), t.pan)) else { return };
        let before = pan;
        left.horizontal(|ui| {
            controls::pan_knob(ui, &mut pan, color);
            // The rest of the row, whatever the figure in it.
            let width = ui.available_width();
            if compact {
                open_fx = effects(ui, width);
            } else {
                ui.spacing_mut().interact_size.x = width;
                tracks::pan_drag(ui, &mut pan);
            }
        });
        if pan != before {
            tracks::set_pan(app, id, pan);
        }
        left.horizontal(|ui| tracks::bits(app, ui, id, [Bit::Mute, Bit::Solo, Bit::Arm]));
    }

    if open_fx {
        app.fx_window = Some(id);
        app.fx_selected = None;
    }

    let (clip_lamp, peak, hold) = app
        .levels
        .get(&id)
        .map_or((false, [0.0; 2], [0.0; 2]), |l| (l.clipped, l.peak, l.hold));
    let meter = Rect::from_min_max(Pos2::new(inner.right() - 12.0, body.top()), body.max);
    controls::meter(ui, meter, peak, hold, clip_lamp, color);
    let lamp = ui.interact(meter, egui::Id::unique(("mixer-meter", id)), Sense::click());
    if lamp.clicked() {
        if let Some(level) = app.levels.get_mut(&id) {
            level.clipped = false;
        }
    }
    let place = Rect::from_min_max(Pos2::new(meter.left() - 34.0, body.top()), Pos2::new(meter.left() - 8.0, body.bottom()));
    let mut fader = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::top_down(Align::Min)));
    match id {
        // A track's fader moves every selected track with it.
        Some(id) => {
            let mut volume = db;
            if controls::fader(&mut fader, &mut volume, place.size(), color).changed() {
                tracks::set_volume(app, id, volume);
            }
        }
        None => {
            let mut volume = db;
            let moved = controls::fader(&mut fader, &mut volume, place.size(), color).changed();
            if moved && !auto_write::touch(app, None, &AutoTarget::Volume, db_to_fader(volume)) {
                app.session.project.master.volume_db = volume;
            }
        }
    }
}

/// Where a track plays into, and its sends, on its strip.
fn routing(app: &mut App, ui: &mut Ui, id: TrackId) {
    small_pills(ui);
    output(app, ui, id, LEFT);
    let sends = app.session.project.track(id).map_or(0, |t| t.sends.len());
    let label = if sends == 0 { "Sends".to_string() } else { format!("Sends {sends}") };
    let button = egui::Button::new(RichText::new(label).font(theme::medium(12.0))).min_size(Vec2::new(LEFT, 26.0));
    controls::menu(ui, button, |ui| {
        if sends == 0 {
            controls::menu_note(ui, "A send plays a copy of this track into another track too.");
        }
        send_rows(app, ui, id);
        ui.separator();
        ui.menu_button("Add send to", |ui| add_send_lines(app, ui, id));
    });
}

/// The list of what a track may play into.
pub(super) fn output(app: &mut App, ui: &mut Ui, id: TrackId, width: f32) {
    let project = &app.session.project;
    let Some(track) = project.track(id) else { return };
    let current = track.output;
    // Tracks this one may play into: any that would not make a loop.
    let targets: Vec<(TrackId, String)> = project
        .tracks
        .iter()
        .filter(|t| Some(t.id) == current || project.can_route(id, t.id))
        .map(|t| (t.id, t.name.clone()))
        .collect();
    let shown = current.and_then(|t| project.track(t)).map_or("Master".to_string(), |t| t.name.clone());
    let mut chosen = None;
    controls::combo(("output", id))
        .width(width)
        .truncate()
        .selected_text(RichText::new(shown).font(theme::medium(12.0)))
        .show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), "Master").clicked() {
                chosen = Some(None);
            }
            for (target, name) in &targets {
                if ui.selectable_label(current == Some(*target), name).clicked() {
                    chosen = Some(Some(*target));
                }
            }
        })
        .response
        .on_hover_text("Where this track plays into. A track that others play into works as a bus.");
    if let Some(output) = chosen.filter(|&o| o != current) {
        app.session.begin("Change output");
        app.session.project.set_track_output(id, output);
    }
}

/// How wide a send's two lines are.
const SEND_WIDTH: f32 = 268.0;

/// A track's sends: where each goes, and under that its level, its pan and
/// whether it is taken before the fader.
pub(super) fn send_rows(app: &mut App, ui: &mut Ui, id: TrackId) {
    let project = &app.session.project;
    let Some(track) = project.track(id) else { return };
    let name = |t: TrackId| project.track(t).map_or_else(String::new, |t| t.name.clone());
    let sends: Vec<(TrackId, String)> = track.sends.iter().map(|s| (s.target, name(s.target))).collect();
    let mut remove = None;
    for (target, name) in &sends {
        let Some(send) = app.session.project.send(id, *target) else { continue };
        let (mut level, pre, mut pan) = (send.volume_db, send.pre_fader, send.pan);
        let line = Vec2::new(SEND_WIDTH, 26.0);
        ui.allocate_ui_with_layout(line, Layout::right_to_left(Align::Center), |ui| {
            ui.set_min_size(line);
            if controls::round(ui, Icon::Close, 24.0, Tone::Quiet { on: false }, "Remove send").clicked() {
                remove = Some(*target);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(controls::strong(name)).truncate().selectable(false));
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let moved = controls::fader(ui, &mut level, Vec2::new(108.0, 22.0), theme::c().violet).changed();
            let lane = AutoTarget::Send { target: *target };
            if moved && !auto_write::touch(app, Some(id), &lane, db_to_fader(level)) {
                if let Some(send) = app.session.project.send_mut(id, *target) {
                    send.volume_db = level;
                }
            }
            ui.add_sized([54.0, 26.0], egui::Label::new(theme::format_db(level)).selectable(false));
            let turned = controls::pan_knob(ui, &mut pan, theme::c().violet).on_hover_text("Pan of this send").changed();
            let lane = AutoTarget::SendPan { target: *target };
            if turned && !auto_write::touch(app, Some(id), &lane, pan_to_lane(pan)) {
                if let Some(send) = app.session.project.send_mut(id, *target) {
                    send.pan = pan;
                }
            }
            if controls::chip(ui, pre, "Pre", "Taken before the fader and pan") {
                app.session.begin("Change send");
                if let Some(send) = app.session.project.send_mut(id, *target) {
                    send.pre_fader = !pre;
                }
            }
        });
    }
    if let Some(target) = remove {
        app.session.begin("Remove send");
        app.session.project.remove_send(id, target);
    }
}

/// A menu line for each track that a send could go to.
pub(super) fn add_send_lines(app: &mut App, ui: &mut Ui, id: TrackId) {
    let project = &app.session.project;
    let open: Vec<(TrackId, String)> = project
        .tracks
        .iter()
        .filter(|t| project.send(id, t.id).is_none() && project.can_route(id, t.id))
        .map(|t| (t.id, t.name.clone()))
        .collect();
    if open.is_empty() {
        controls::menu_note(ui, "No track it could send to without a loop.");
    }
    for (target, name) in &open {
        if ui.button(name).clicked() {
            app.session.begin("Add send");
            app.session.project.add_send(id, *target);
            ui.close();
        }
    }
}

/// Lists and menu buttons as small as the chips beside them.
pub(super) fn small_pills(ui: &mut Ui) {
    ui.spacing_mut().interact_size.y = 26.0;
    ui.spacing_mut().button_padding = Vec2::new(11.0, 4.0);
    let w = &mut ui.visuals_mut().widgets;
    for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        state.corner_radius = CornerRadius::same(13);
        state.fg_stroke.color = theme::c().dim;
    }
}
