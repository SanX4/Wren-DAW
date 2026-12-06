//! The track control panel to the left of the lanes.

use super::{Action, App, automation, hearing, theme};
use eframe::egui::{
    self, Align, Align2, CornerRadius, FontId, Id, Key, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use ld_core::{InputRouting, TRACK_COLORS, TrackId};

const METER_WIDTH: f32 = 13.0;
/// How far each folder level indents a track's controls.
const INDENT: f32 = 12.0;

/// The corner above the panel.
pub(super) fn header(app: &mut App, ui: &mut Ui, rect: Rect) {
    ui.painter_at(rect).rect_filled(rect, CornerRadius::ZERO, theme::PANEL);
    let builder = UiBuilder::new()
        .max_rect(rect.shrink2(Vec2::new(8.0, 7.0)))
        .layout(Layout::left_to_right(egui::Align::Center))
        .id_salt("track-header");
    let mut child = ui.new_child(builder);
    let add = app.keys.hint("Add track", Action::NewTrack);
    if child.button("+ Track").on_hover_text(add).clicked() {
        app.session.add_track();
    }
    let import = match app.keys.all_text(Action::Import) {
        keys if keys.is_empty() => "Insert audio files".to_string(),
        keys => format!("Insert audio files ({keys})"),
    };
    if child.button("Import...").on_hover_text(import).clicked() {
        app.pick_and_import();
    }
}

pub(super) fn show(app: &mut App, ui: &mut Ui, panel: Rect) {
    ui.painter_at(panel).rect_filled(panel, CornerRadius::ZERO, theme::BACKGROUND);
    let ids: Vec<TrackId> = app.session.project.tracks.iter().map(|t| t.id).collect();
    let (row_height, take_height) = (app.view.track_height, app.view.take_height());
    for (index, id) in ids.into_iter().enumerate() {
        if app.view.is_hidden(index) {
            continue;
        }
        let top = app.view.row_top(index);
        let row = Rect::from_min_size(Pos2::new(panel.left(), top), Vec2::new(panel.width(), row_height));
        if row.intersects(panel) {
            track_row(app, ui, id, index, row, panel);
        }
        for lane in 0..app.view.open_lanes(index) {
            let top = app.view.lane_top(index, lane);
            let row = Rect::from_min_size(Pos2::new(panel.left(), top), Vec2::new(panel.width(), take_height));
            if row.intersects(panel) {
                take_row(app, ui, id, lane, row, panel);
            }
        }
        let autos = app.view.auto_lanes(index).to_vec();
        for (lane, target) in autos.iter().enumerate() {
            let top = app.view.auto_top(index, lane);
            let row = Rect::from_min_size(Pos2::new(panel.left(), top), Vec2::new(panel.width(), take_height));
            if row.intersects(panel) {
                automation::header(app, ui, Some(id), target, row, panel);
            }
        }
    }
    let master = app.view.master_lanes().to_vec();
    for (lane, target) in master.iter().enumerate() {
        let top = app.view.master_top(lane);
        let row = Rect::from_min_size(Pos2::new(panel.left(), top), Vec2::new(panel.width(), take_height));
        if row.intersects(panel) {
            automation::header(app, ui, None, target, row, panel);
        }
    }
    track_dragging(app, ui, panel);
}

/// Where a track dragged by its header would go: into which folder (`None`
/// for the top level), before which track, and the line or row to light up.
struct Drop {
    folder: Option<TrackId>,
    before: Option<TrackId>,
    mark: Rect,
    /// Into the folder itself, rather than between tracks.
    into: bool,
}

/// The drop for a pointer at `y` over the track panel.
fn drop_at(app: &App, y: f32, panel: Rect) -> Option<Drop> {
    let project = &app.session.project;
    let view = &app.view;
    let line = |y: f32, depth: usize| {
        let left = panel.left() + 8.0 + depth as f32 * INDENT;
        Rect::from_min_max(Pos2::new(left, y - 1.5), Pos2::new(panel.right() - 4.0, y + 1.5))
    };
    let next_sibling = |id: TrackId| {
        let siblings = project.children(project.parent(id));
        siblings.iter().position(|&t| t == id).and_then(|i| siblings.get(i + 1)).copied()
    };
    for (index, track) in project.tracks.iter().enumerate() {
        let (top, bottom) = (view.row_top(index), view.row_bottom(index));
        if view.is_hidden(index) || y < top || y >= bottom {
            continue;
        }
        let id = track.id;
        let depth = view.depth(index);
        let fraction = (y - top) / view.track_height;
        if track.folder && (0.25..0.75).contains(&fraction) {
            let row = Rect::from_min_max(Pos2::new(panel.left(), top), Pos2::new(panel.right(), top + view.track_height));
            return Some(Drop { folder: Some(id), before: None, mark: row, into: true });
        }
        if fraction < 0.5 {
            return Some(Drop { folder: project.parent(id), before: Some(id), mark: line(top, depth), into: false });
        }
        // Below an open folder is the start of what is in it.
        if track.folder && !track.collapsed {
            if let Some(&first) = project.children(Some(id)).first() {
                return Some(Drop { folder: Some(id), before: Some(first), mark: line(bottom, depth + 1), into: false });
            }
        }
        let end = project.tracks.iter().rposition(|t| t.id == id || project.is_inside(t.id, id)).unwrap_or(index);
        let mark = line(view.row_bottom(end), depth);
        return Some(Drop { folder: project.parent(id), before: next_sibling(id), mark, into: false });
    }
    // Below every track: the end of the top level.
    let last = (0..project.tracks.len()).rev().find(|&i| !view.is_hidden(i))?;
    Some(Drop { folder: None, before: None, mark: line(view.row_bottom(last), 0), into: false })
}

/// Shows where a dragged track would go, and puts it there when let go.
fn track_dragging(app: &mut App, ui: &mut Ui, panel: Rect) {
    let Some(dragged) = app.track_drag else { return };
    if app.session.project.track(dragged).is_none() {
        app.track_drag = None;
        return;
    }
    let (pointer, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
    let drop = pointer.and_then(|p| drop_at(app, p.y, panel));
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    if let Some(drop) = &drop {
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("track-drop")));
        if drop.into {
            painter.rect_stroke(drop.mark.shrink(1.0), CornerRadius::same(2), Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
        } else {
            painter.rect_filled(drop.mark, CornerRadius::same(1), theme::ACCENT);
        }
    }
    if down {
        return;
    }
    app.track_drag = None;
    let Some(drop) = drop else { return };
    // Dropped where it already is, or into itself: nothing to do.
    let mut moved = app.session.project.clone();
    if moved.place_track(dragged, drop.folder, drop.before) && !moved.same_content(&app.session.project) {
        app.session.begin("Move track");
        app.session.project = moved;
    }
}

/// The header of one take lane: its number, how much of it plays, and
/// buttons to play it everywhere or throw it away.
fn take_row(app: &mut App, ui: &mut Ui, id: TrackId, lane: usize, row: Rect, panel: Rect) {
    let visible = row.intersect(panel);
    let background = ui.interact(visible, Id::unique(("take-row", id, lane)), Sense::click());
    if background.clicked() || background.secondary_clicked() {
        app.session.selected_track = Some(id);
    }
    background.context_menu(|ui| super::arrange::take_menu(app, ui, id, lane, None));

    let Some(track) = app.session.project.track(id) else { return };
    let heard = !track.heard_parts(lane).is_empty();
    let color = theme::color(track.color);
    let painter = ui.painter_at(visible);
    painter.rect_filled(row, CornerRadius::ZERO, theme::shade(theme::PANEL, 0.8));
    painter.rect_filled(Rect::from_min_size(row.min, Vec2::new(5.0, row.height())), CornerRadius::ZERO, color);
    painter.hline(row.x_range(), row.bottom(), Stroke::new(1.0, theme::BORDER));

    let content = Rect::from_min_max(row.min + Vec2::new(26.0, 3.0), row.max - Vec2::new(8.0, 3.0));
    let mut child = ui.new_child(
        UiBuilder::new().max_rect(content).layout(Layout::left_to_right(egui::Align::Center)).id_salt(("take", id, lane)),
    );
    child.set_clip_rect(visible);
    child.spacing_mut().item_spacing.x = 4.0;
    let text = egui::RichText::new(format!("Take {}", lane + 1)).color(if heard { theme::TEXT } else { theme::TEXT_DIM });
    child.add(egui::Label::new(text).selectable(false)).on_hover_text(if heard {
        "Part of this take plays. Drag across a take to play that part of it."
    } else {
        "Nothing of this take plays. Drag across it to play that part, or click it."
    });
    child.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
        if ui.small_button("X").on_hover_text("Delete this take. What plays stays as it is.").clicked() {
            app.session.delete_take(id, lane);
        }
        if ui.small_button("Use").on_hover_text("Play this take everywhere it has audio").clicked() {
            app.session.use_take(id, lane);
        }
    });
}

fn track_row(app: &mut App, ui: &mut Ui, id: TrackId, index: usize, row: Rect, panel: Rect) {
    let visible = row.intersect(panel);
    // Registered first, so the widgets drawn on top take clicks before it.
    let background = ui.interact(visible, Id::unique(("track-row", id)), Sense::click_and_drag());
    if background.clicked() || background.secondary_clicked() {
        app.session.selected_track = Some(id);
    }
    if background.drag_started_by(egui::PointerButton::Primary) {
        app.session.selected_track = Some(id);
        app.track_drag = Some(id);
    }
    background.context_menu(|ui| track_menu(app, ui, id));

    let Some(track) = app.session.project.track(id) else { return };
    let color = theme::color(track.color);
    let painter = ui.painter_at(visible);
    let fill = if app.session.selected_track == Some(id) { theme::PANEL_SELECTED } else { theme::PANEL };
    painter.rect_filled(row, CornerRadius::ZERO, fill);
    painter.rect_filled(Rect::from_min_size(row.min, Vec2::new(5.0, row.height())), CornerRadius::ZERO, color);
    painter.hline(row.x_range(), row.bottom(), Stroke::new(1.0, theme::BORDER));
    // A line in each enclosing folder's colour shows how deep the track is.
    let project = &app.session.project;
    let mut folder = project.parent(id);
    for level in (0..app.view.depth(index)).rev() {
        let Some(f) = folder.and_then(|f| project.track(f)) else { break };
        let x = row.left() + 20.0 + level as f32 * INDENT;
        painter.vline(x, row.y_range(), Stroke::new(2.0, theme::color(f.color)));
        folder = project.parent(f.id);
    }
    painter.text(
        row.left_top() + Vec2::new(10.0, 6.0),
        Align2::LEFT_TOP,
        (index + 1).to_string(),
        FontId::proportional(11.0),
        theme::TEXT_DIM,
    );

    let meter = Rect::from_min_max(
        Pos2::new(row.right() - METER_WIDTH - 4.0, row.top() + 4.0),
        Pos2::new(row.right() - 4.0, row.bottom() - 4.0),
    );
    let level = app.levels.get(&Some(id));
    theme::meter(
        ui,
        meter.intersect(panel),
        level.map_or([0.0; 2], |l| l.peak),
        level.map_or([0.0; 2], |l| l.hold),
        level.is_some_and(|l| l.clipped),
    );
    let lamp = ui.interact(meter.intersect(panel), Id::unique(("track-meter", id)), Sense::click());
    if lamp.clicked() {
        if let Some(level) = app.levels.get_mut(&Some(id)) {
            level.clipped = false;
        }
    }

    let indent = app.view.depth(index) as f32 * INDENT;
    let content =
        Rect::from_min_max(row.min + Vec2::new(26.0 + indent, 3.0), Pos2::new(meter.left() - 5.0, row.bottom() - 2.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(content).id_salt(("track", id)));
    child.set_clip_rect(visible);
    name_line(app, &mut child, id);
    button_line(app, &mut child, id);
    level_line(app, &mut child, id);
}

fn name_line(app: &mut App, ui: &mut Ui, id: TrackId) {
    if let Some((renaming, text)) = &mut app.renaming {
        if *renaming == id {
            let edit = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width()));
            let cancel = ui.input(|i| i.key_pressed(Key::Escape));
            if edit.lost_focus() || cancel {
                let name = text.trim().to_string();
                app.renaming = None;
                if !cancel && !name.is_empty() {
                    app.session.begin("Rename track");
                    if let Some(track) = app.session.project.track_mut(id) {
                        track.name = name;
                    }
                }
            } else if !edit.has_focus() {
                edit.request_focus();
            }
            return;
        }
    }
    let Some(track) = app.session.project.track(id) else { return };
    let name = track.name.clone();
    let (folder, collapsed) = (track.folder, track.collapsed);
    // Only an armed track is being played into, and an instrument makes no
    // claim on the input.
    let silence = (track.armed && !track.has_instrument())
        .then(|| hearing::why_silent(&app.session.project, id, hearing::device(app)))
        .flatten();
    let inside = app.session.project.tracks.iter().filter(|t| app.session.project.is_inside(t.id, id)).count();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        if folder && folder_arrow(ui, collapsed, inside) {
            app.session.project.set_collapsed(id, !collapsed);
        }
        let mut name_label = |ui: &mut Ui| {
            let label = egui::Label::new(egui::RichText::new(&name).strong())
                .truncate()
                .selectable(false)
                .sense(Sense::click_and_drag());
            let hint = if folder { "A folder: the tracks under it play into it. Double-click to rename." } else { "Double-click to rename. Drag to move the track." };
            let response = ui.add(label).on_hover_text(hint);
            if response.clicked() {
                app.session.selected_track = Some(id);
            }
            if response.double_clicked() {
                app.renaming = Some((id, name.clone()));
            }
            if response.drag_started_by(egui::PointerButton::Primary) {
                app.session.selected_track = Some(id);
                app.track_drag = Some(id);
            }
        };
        let Some(why) = &silence else { return name_label(ui) };
        // Why nothing is heard stays on the right for as long as it is true.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let color = if why.is_fault() { theme::SOLO } else { theme::TEXT_DIM };
            let text = egui::RichText::new(why.short()).size(10.5).color(color);
            ui.add(egui::Label::new(text).selectable(false)).on_hover_text(why.explain());
            ui.with_layout(Layout::left_to_right(Align::Center), name_label);
        });
    });
}

/// The arrow that opens and closes a folder. True when clicked.
fn folder_arrow(ui: &mut Ui, collapsed: bool, inside: usize) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::click());
    let color = if response.hovered() { theme::TEXT } else { theme::TEXT_DIM };
    let c = rect.center();
    let points = if collapsed {
        vec![c + Vec2::new(-3.0, -5.0), c + Vec2::new(4.0, 0.0), c + Vec2::new(-3.0, 5.0)]
    } else {
        vec![c + Vec2::new(-5.0, -3.0), c + Vec2::new(5.0, -3.0), c + Vec2::new(0.0, 4.0)]
    };
    ui.painter().add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    let tracks = if inside == 1 { "1 track".to_string() } else { format!("{inside} tracks") };
    let hint = if collapsed { format!("Open the folder ({tracks} inside)") } else { format!("Close the folder ({tracks} inside)") };
    response.on_hover_text(hint).clicked()
}

pub(super) fn button_line(app: &mut App, ui: &mut Ui, id: TrackId) {
    let channels = app.audio.io.as_ref().and_then(|io| io.input_info()).map(|i| i.2);
    let can_monitor = app.audio.io.as_ref().is_none_or(|io| io.input_info().is_none() || io.can_monitor());
    let recording = app.recording_from.is_some();
    let mut open_fx = false;
    let mut show_levels = false;
    let mut toggle_takes = false;
    let takes_open = &app.view.takes_open;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let Some(track) = app.session.project.track_mut(id) else { return };
        if theme::toggle(ui, track.mute, "M", theme::MUTE, "Mute") {
            track.mute = !track.mute;
        }
        if theme::toggle(ui, track.solo, "S", theme::SOLO, "Solo") {
            track.solo = !track.solo;
        }
        // Arming is fixed while recording: the takes are already open.
        ui.add_enabled_ui(!recording, |ui| {
            if theme::toggle(ui, track.armed, "R", theme::RECORD, "Arm for recording") {
                track.armed = !track.armed;
            }
        });
        let active = track.fx.iter().filter(|f| !f.bypass).count();
        let label = if track.fx.is_empty() { "FX".to_string() } else { format!("FX {}", track.fx.len()) };
        if theme::toggle(ui, active > 0, &label, theme::ACCENT, "Effect chain") {
            open_fx = true;
        }
        if !track.takes.is_empty() {
            let open = takes_open.contains(&id);
            let hint = if open { "Hide the takes" } else { "Show the takes, to pick the best parts" };
            if theme::toggle(ui, open, &format!("Takes {}", track.takes.len()), theme::ACCENT, hint) {
                toggle_takes = true;
            }
        }
        if track.armed {
            let hint = if can_monitor {
                "Hear the input through this track. Use headphones to avoid feedback."
            } else {
                "Monitoring needs the input and output at the same sample rate. Set both to the same rate in Windows sound settings, then press Apply in Audio settings."
            };
            ui.add_enabled_ui(can_monitor, |ui| {
                if theme::toggle(ui, track.monitor, "Mon", theme::ACCENT, hint) {
                    track.monitor = !track.monitor;
                }
            });
            ui.add_enabled_ui(!recording, |ui| {
                show_levels = input_picker(ui, &mut track.input, channels.unwrap_or(2));
            });
        }
    });
    if show_levels {
        app.open_input_levels(Some(id));
    }
    if open_fx {
        app.session.selected_track = Some(id);
        app.fx_window = Some(Some(id));
        app.fx_selected = None;
    }
    if toggle_takes && !app.view.takes_open.remove(&id) {
        app.view.takes_open.insert(id);
    }
}

fn input_label(routing: InputRouting) -> String {
    match routing {
        InputRouting::Mono { channel } => format!("In {}", channel + 1),
        InputRouting::Stereo { first_channel } => format!("In {}-{}", first_channel + 1, first_channel + 2),
    }
}

/// Returns whether the input levels were asked for.
fn input_picker(ui: &mut Ui, routing: &mut InputRouting, channels: usize) -> bool {
    let channels = channels.min(64) as u16;
    let mut levels = false;
    ui.menu_button(egui::RichText::new(input_label(*routing)).size(11.0), |ui| {
        if ui.button("Show levels...").on_hover_text("See which input your guitar is on").clicked() {
            levels = true;
            ui.close();
        }
        ui.separator();
        let mut choose = |ui: &mut Ui, option: InputRouting| {
            if ui.selectable_label(*routing == option, input_label(option)).clicked() {
                *routing = option;
                ui.close();
            }
        };
        for channel in 0..channels {
            choose(ui, InputRouting::Mono { channel });
        }
        if channels >= 2 {
            ui.separator();
            for first_channel in (0..channels - 1).step_by(2) {
                choose(ui, InputRouting::Stereo { first_channel });
            }
        }
    });
    levels
}

pub(super) fn pan_drag(ui: &mut Ui, pan: &mut f32) {
    let mut percent = *pan * 100.0;
    let widget = egui::DragValue::new(&mut percent)
        .range(-100.0..=100.0)
        .speed(1.0)
        .custom_formatter(|v, _| match v.round() as i32 {
            0 => "C".to_string(),
            v if v < 0 => format!("L{}", -v),
            v => format!("R{v}"),
        })
        .custom_parser(|text| {
            let text = text.trim().to_ascii_uppercase();
            match text.chars().next() {
                Some('C') => Some(0.0),
                Some('L') => text[1..].trim().parse::<f64>().ok().map(|v| -v),
                Some('R') => text[1..].trim().parse().ok(),
                _ => text.parse().ok(),
            }
        });
    let response = ui.add(widget).on_hover_text("Pan (double-click to type, right-click to centre)");
    if response.secondary_clicked() {
        *pan = 0.0;
    } else if response.changed() {
        *pan = (percent / 100.0).clamp(-1.0, 1.0);
    }
}

fn level_line(app: &mut App, ui: &mut Ui, id: TrackId) {
    let Some(track) = app.session.project.track_mut(id) else { return };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        theme::fader(ui, &mut track.volume_db, Vec2::new(92.0, 16.0));
        pan_drag(ui, &mut track.pan);
        ui.add(
            egui::Label::new(egui::RichText::new(theme::format_db(track.volume_db)).size(10.0).color(theme::TEXT_DIM))
                .extend()
                .selectable(false),
        );
    });
}

fn track_menu(app: &mut App, ui: &mut Ui, id: TrackId) {
    let item = |ui: &mut Ui, enabled: bool, text: &str| {
        let clicked = ui.add_enabled(enabled, egui::Button::new(text)).clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    if item(ui, true, "Rename") {
        app.renaming = app.session.project.track(id).map(|t| (id, t.name.clone()));
    }
    if item(ui, true, "Insert track below") {
        app.session.selected_track = Some(id);
        app.session.add_track();
    }
    // Up and down stay within the track's folder, and a folder moves with
    // what is in it.
    let project = &app.session.project;
    let siblings = project.children(project.parent(id));
    let place = siblings.iter().position(|&t| t == id).unwrap_or(0);
    if item(ui, place > 0, "Move up") {
        app.session.begin("Move track");
        app.session.project.move_among_siblings(id, false);
    }
    if item(ui, place + 1 < siblings.len(), "Move down") {
        app.session.begin("Move track");
        app.session.project.move_among_siblings(id, true);
    }
    ui.menu_button("Folder", |ui| folder_menu(app, ui, id));
    ui.menu_button("Colour", |ui| {
        ui.horizontal(|ui| {
            for rgb in TRACK_COLORS {
                let swatch = egui::Button::new("  ").fill(theme::color(rgb));
                if ui.add(swatch).clicked() {
                    app.session.begin("Track colour");
                    if let Some(track) = app.session.project.track_mut(id) {
                        track.color = rgb;
                    }
                    ui.close();
                }
            }
        });
    });
    ui.menu_button("Instrument", |ui| instrument_menu(app, ui, id));
    ui.menu_button("Automation", |ui| automation::choose_menu(app, ui, Some(id)));
    let takes = app.session.project.track(id).map_or(0, |t| t.takes.len());
    if takes > 0 {
        ui.separator();
        let open = app.view.takes_open.contains(&id);
        if item(ui, true, if open { "Hide takes" } else { "Show takes" }) {
            if !app.view.takes_open.remove(&id) {
                app.view.takes_open.insert(id);
            }
        }
        if item(ui, true, "Crop to comp (keep only what plays)") {
            app.session.crop_to_comp(id);
        }
    }
    ui.separator();
    let busy = app.recording_from.is_some();
    if item(ui, !busy, "Delete track") {
        app.delete_track(id);
    }
}

/// The instrument that plays the track's MIDI items: the built-in synth or an
/// instrument plugin.
fn instrument_menu(app: &mut App, ui: &mut Ui, id: TrackId) {
    ui.set_min_width(220.0);
    let current = app.session.project.track(id).and_then(|t| t.fx.first().filter(|f| f.instrument)).map(|f| f.kind.clone());
    for spec in ld_dsp::EFFECTS.iter().filter(|s| s.instrument) {
        let chosen = current.as_deref() == Some(spec.kind);
        if ui.selectable_label(chosen, format!("{} (built in)", spec.name)).clicked() {
            if !chosen {
                app.capture_plugins();
                app.session.set_instrument(id, spec.kind, None);
            }
            ui.close();
        }
    }
    let found: Vec<(String, String, String)> = app
        .plugins
        .catalog()
        .instruments()
        .into_iter()
        .map(|p| (p.kind.clone(), p.name.clone(), p.vendor.clone()))
        .collect();
    if let Some((done, total, _)) = app.plugins.scan_progress() {
        ui.label(egui::RichText::new(format!("Scanning {}/{total}...", (done + 1).min(total))).color(theme::ACCENT));
    } else if found.is_empty() {
        ui.label(egui::RichText::new("No VST3 or CLAP instruments found.").color(theme::TEXT_DIM));
    }
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        let mut maker = None;
        for (kind, name, vendor) in &found {
            if maker != Some(vendor) {
                maker = Some(vendor);
                let shown = if vendor.is_empty() { "Unknown maker" } else { vendor };
                ui.label(egui::RichText::new(shown).size(11.0).color(theme::TEXT_DIM));
            }
            let twin = found.iter().any(|(k, n, v)| k != kind && n == name && v == vendor);
            let label = if twin { format!("{name}  ({})", ld_vst::format_name(kind)) } else { name.clone() };
            let chosen = current.as_deref() == Some(kind.as_str());
            if ui.selectable_label(chosen, label).clicked() {
                if !chosen {
                    app.set_plugin_instrument(id, kind, name);
                }
                ui.close();
            }
        }
    });
    ui.separator();
    if ui.add_enabled(current.is_some(), egui::Button::new("No instrument")).clicked() {
        app.capture_plugins();
        app.session.remove_instrument(id);
        ui.close();
    }
}

/// Putting a track in a folder, taking it out, and making or unmaking one.
fn folder_menu(app: &mut App, ui: &mut Ui, id: TrackId) {
    let item = |ui: &mut Ui, enabled: bool, text: &str| {
        let clicked = ui.add_enabled(enabled, egui::Button::new(text)).clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    let project = &app.session.project;
    let Some(track) = project.track(id) else { return };
    let (folder, collapsed) = (track.folder, track.collapsed);
    let parent = project.parent(id);
    // Folders it can go into: not itself, not one inside it, not the one it is in.
    let folders: Vec<(TrackId, String)> = project
        .tracks
        .iter()
        .filter(|t| t.folder && t.id != id && Some(t.id) != parent && project.can_route(id, t.id))
        .map(|t| (t.id, format!("{}{}", "   ".repeat(project.depth(t.id)), t.name)))
        .collect();

    if item(ui, true, "Put in a new folder") {
        app.session.begin("New folder");
        app.session.selected_track = app.session.project.new_folder_around(id);
    }
    ui.add_enabled_ui(!folders.is_empty(), |ui| {
        ui.menu_button("Move into folder", |ui| {
            for (folder, name) in &folders {
                if ui.button(name).clicked() {
                    app.session.begin("Move into folder");
                    app.session.project.place_track(id, Some(*folder), None);
                    ui.close();
                }
            }
        });
    });
    if item(ui, parent.is_some(), "Move out of folder") {
        if let Some(parent) = parent {
            // Just after the folder it leaves, in the folder around that.
            let project = &app.session.project;
            let outer = project.parent(parent);
            let siblings = project.children(outer);
            let after = siblings.iter().position(|&t| t == parent).and_then(|i| siblings.get(i + 1)).copied();
            app.session.begin("Move out of folder");
            app.session.project.place_track(id, outer, after);
        }
    }
    ui.separator();
    if folder {
        if item(ui, true, if collapsed { "Open folder" } else { "Close folder" }) {
            app.session.project.set_collapsed(id, !collapsed);
        }
        if item(ui, true, "Make an ordinary track (keep its tracks)") {
            app.session.begin("Remove folder");
            app.session.project.set_folder(id, false);
        }
    } else if item(ui, true, "Make this track a folder") {
        app.session.begin("Make folder");
        app.session.project.set_folder(id, true);
    }
}
