//! The track control panel to the left of the lanes.

use super::controls::{self, Bit, Btn, Icon, Tone};
use super::{Action, App, auto_write, automation, hearing, theme};
use eframe::egui::{self, Align, CornerRadius, Id, Key, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};
use ld_core::{AutoTarget, InputRouting, TRACK_COLORS, TrackId};
use std::collections::BTreeSet;

/// How far each folder level indents a track's controls.
const INDENT: f32 = 12.0;
/// A head keeps this far from the panel's sides.
const SIDE: f32 = 8.0;

/// A drag across the panel, selecting the tracks it passes.
pub(super) struct Sweep {
    /// Where it began: across the screen, and how far down the list.
    from: Pos2,
    /// The tracks already selected, which stay so (with Ctrl).
    kept: BTreeSet<TrackId>,
    /// What was selected before, and which track led, for Esc.
    before: (BTreeSet<TrackId>, Option<TrackId>),
}

/// The corner above the panel.
pub(super) fn header(app: &mut App, ui: &mut Ui, rect: Rect) {
    ui.painter_at(rect).rect_filled(rect, CornerRadius::ZERO, theme::c().island);
    let builder = UiBuilder::new()
        .max_rect(rect.shrink2(Vec2::new(12.0, 0.0)))
        .layout(Layout::left_to_right(egui::Align::Center))
        .id_salt("track-header");
    let mut child = ui.new_child(builder);
    child.spacing_mut().item_spacing.x = 4.0;
    let add = app.keys.hint("Add track", Action::NewTrack);
    if child.add(Btn::soft("Add track").icon(Icon::Plus)).on_hover_text(add).clicked() {
        app.session.add_track();
    }
    let import = match app.keys.all_text(Action::Import) {
        keys if keys.is_empty() => "Import audio files".to_string(),
        keys => format!("Import audio files ({keys})"),
    };
    if child.add(Btn::quiet("Import...").icon(Icon::Wave)).on_hover_text(import).clicked() {
        app.pick_and_import();
    }
}

pub(super) fn show(app: &mut App, ui: &mut Ui, panel: Rect) {
    ui.painter_at(panel).rect_filled(panel, CornerRadius::ZERO, theme::c().island);
    let ids: Vec<TrackId> = app.session.project.tracks.iter().map(|t| t.id).collect();
    let (row_height, take_height) = (app.view.track_height, app.view.take_height());
    // Below the tracks, and behind the lanes' headers. Registered first, so
    // the tracks take the mouse before it.
    let behind = ui.interact(panel, Id::unique("track-panel"), Sense::click_and_drag());
    if behind.clicked() {
        app.session.select_tracks(BTreeSet::new(), None);
    }
    start_sweep(app, ui, &behind);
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
    sweeping(app, ui, panel);
}

/// Begins selecting tracks when `response`, an empty part of the panel, is
/// dragged.
fn start_sweep(app: &mut App, ui: &Ui, response: &egui::Response) {
    if !response.drag_started_by(egui::PointerButton::Primary) {
        return;
    }
    let (origin, adds) = ui.input(|i| (i.pointer.press_origin(), i.modifiers.command));
    let Some(origin) = origin else { return };
    let before = app.session.selected_tracks();
    app.track_sweep = Some(Sweep {
        from: Pos2::new(origin.x, app.view.list_y(origin.y)),
        kept: if adds { before.clone() } else { BTreeSet::new() },
        before: (before, app.session.selected_track),
    });
}

/// Selects the tracks between where the drag began and the pointer.
fn sweeping(app: &mut App, ui: &Ui, panel: Rect) {
    let Some(sweep) = &app.track_sweep else { return };
    let (pointer, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
    let (Some(pointer), true) = (pointer, down) else {
        app.track_sweep = None;
        return;
    };
    let area = Rect::from_two_pos(Pos2::new(sweep.from.x, app.view.screen_y(sweep.from.y)), pointer);
    let mut passed: Vec<TrackId> = Vec::new();
    for (index, track) in app.session.project.tracks.iter().enumerate() {
        let row = app.view.row_top(index)..app.view.row_bottom(index);
        if !app.view.is_hidden(index) && row.start <= area.bottom() && row.end > area.top() {
            passed.push(track.id);
        }
    }
    // The track the drag began on leads.
    let first = if pointer.y >= area.center().y { passed.first() } else { passed.last() }.copied();
    let tracks = passed.into_iter().chain(sweep.kept.iter().copied()).collect();
    app.session.select_tracks(tracks, first);
    controls::select_box(&ui.painter_at(panel), area.intersect(panel.shrink2(Vec2::new(2.0, 0.0))));
    if app.view.scroll_past_edge(pointer.y) {
        ui.ctx().request_repaint();
    }
}

/// Calls off a drag across the panel and brings back the selection from before.
pub(super) fn cancel_sweep(app: &mut App) -> bool {
    let Some(sweep) = app.track_sweep.take() else { return false };
    app.session.select_tracks(sweep.before.0, sweep.before.1);
    true
}

/// The tracks a change made on `id` goes to: every selected track, in the
/// order of the list, if it is one of them; else `id` alone.
pub(super) fn targets(app: &App, id: TrackId) -> Vec<TrackId> {
    let selected = app.session.selected_tracks();
    if !selected.contains(&id) {
        return vec![id];
    }
    app.session.project.tracks.iter().map(|t| t.id).filter(|t| selected.contains(t)).collect()
}

/// Mute, solo and arm, in the order given. A click sets every selected track
/// as it sets this one, in one undo step. Arming is fixed while recording.
pub(super) fn bits(app: &mut App, ui: &mut Ui, id: TrackId, order: [Bit; 3]) {
    let recording = app.recording_from.is_some();
    if app.session.project.track(id).is_none() {
        return;
    }
    let states = order.map(|which| bit_is_on(app, id, which));
    let mut clicked = None;
    for (which, on) in order.into_iter().zip(states) {
        ui.add_enabled_ui(!(recording && which == Bit::Arm), |ui| {
            if controls::bit(ui, on, which) {
                clicked = Some((which, !on));
            }
        });
    }
    if let Some((which, on)) = clicked {
        set_bit(app, id, which, on);
    }
}

/// Whether one of them is on. As a fader does, while automation is being
/// written a button shows what the lane plays too, since that is what a click
/// then changes.
pub(super) fn bit_is_on(app: &App, id: TrackId, which: Bit) -> bool {
    let Some(track) = app.session.project.track(id) else { return false };
    let now = auto_write::writing(app).then(|| app.position());
    match which {
        Bit::Mute => now.map_or(track.mute, |now| track.muted_at(now)),
        Bit::Solo => now.map_or(track.solo, |now| track.soloed_at(now)),
        Bit::Arm => track.armed,
    }
}

/// Mutes, solos or arms every selected track, or `id` alone if it is not one.
pub(super) fn set_bit(app: &mut App, id: TrackId, which: Bit, on: bool) {
    let ids = targets(app, id);
    let several = ids.len() > 1;
    let lane = match which {
        Bit::Mute => Some(AutoTarget::Mute),
        Bit::Solo => Some(AutoTarget::Solo),
        Bit::Arm => None,
    };
    if let Some(lane) = lane.filter(|_| auto_write::writing(app)) {
        for id in ids {
            auto_write::touch(app, Some(id), &lane, if on { 1.0 } else { 0.0 });
            // A button that is on would keep the track as it is.
            if let Some(track) = app.session.project.track_mut(id).filter(|_| !on) {
                *(if which == Bit::Mute { &mut track.mute } else { &mut track.solo }) = false;
            }
        }
        return;
    }
    match which {
        Bit::Mute => app.session.begin(if several { "Mute tracks" } else { "Mute track" }),
        Bit::Solo => app.session.begin(if several { "Solo tracks" } else { "Solo track" }),
        // Arming is not an undo step.
        Bit::Arm => {}
    }
    for id in ids {
        if let Some(track) = app.session.project.track_mut(id) {
            *match which {
                Bit::Mute => &mut track.mute,
                Bit::Solo => &mut track.solo,
                Bit::Arm => &mut track.armed,
            } = on;
        }
    }
}

/// Names every selected track, each with its number, or `id` alone if it is
/// not one of them. A name left empty or as it was changes nothing.
pub(super) fn rename(app: &mut App, id: TrackId, name: &str) {
    let name = name.trim();
    if name.is_empty() || app.session.project.track(id).is_none_or(|t| t.name == name) {
        return;
    }
    let ids = targets(app, id);
    app.session.begin(if ids.len() > 1 { "Rename tracks" } else { "Rename track" });
    app.session.project.rename_tracks(&ids, name);
}

/// Pans `id` to `pan`, and every other selected track with it by as much,
/// from where each was when the knob was taken hold of.
pub(super) fn set_pan(app: &mut App, id: TrackId, pan: f32) {
    let ids = targets(app, id);
    if auto_write::writing(app) {
        auto_write::touch_tracks(app, id, &ids, &AutoTarget::Pan, pan);
        return;
    }
    if ids.len() < 2 {
        if let Some(track) = app.session.project.track_mut(id) {
            track.pan = pan;
        }
        return;
    }
    if app.pan_hold.as_ref().is_none_or(|(held, _)| *held != id) {
        app.session.begin("Pan of several tracks");
        app.pan_hold = Some((id, app.session.project.pan_group(&ids)));
    }
    if let Some((_, from)) = &app.pan_hold {
        app.session.project.move_pans(id, pan, from);
    }
}

/// Sets the volume of `id`, and of every other selected track by as many
/// decibels. A group pulled all the way down keeps its balance for when it
/// is raised again.
pub(super) fn set_volume(app: &mut App, id: TrackId, volume: f32) {
    if auto_write::writing(app) {
        let ids = targets(app, id);
        auto_write::touch_tracks(app, id, &ids, &AutoTarget::Volume, volume);
        return;
    }
    let selected = app.session.selected_tracks();
    if selected.len() < 2 || !selected.contains(&id) {
        if let Some(track) = app.session.project.track_mut(id) {
            track.volume_db = volume;
        }
        return;
    }
    if app.volume_hold.as_ref().is_none_or(|(held, _)| *held != id) {
        app.session.begin("Volume of several tracks");
        let group = app.session.project.volume_group(id, &selected);
        let from = app.balances.recall(&group).unwrap_or(group);
        app.volume_hold = Some((id, from));
    }
    if let Some((_, from)) = &app.volume_hold {
        app.session.project.move_volumes(id, volume, from);
        if volume <= ld_core::MIN_VOLUME_DB {
            app.balances.remember(from);
        }
    }
}

/// A click on a track's header: Ctrl adds or removes it, Shift selects up to it.
pub(super) fn click_track(app: &mut App, ui: &Ui, id: TrackId) {
    let modifiers = ui.input(|i| i.modifiers);
    if modifiers.shift {
        app.session.select_tracks_to(id);
    } else {
        app.session.select_track(id, modifiers.command);
    }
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
        let left = panel.left() + SIDE + depth as f32 * INDENT;
        Rect::from_min_max(Pos2::new(left, y - 1.5), Pos2::new(panel.right() - SIDE, y + 1.5))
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
            painter.rect_stroke(drop.mark.shrink2(Vec2::new(SIDE, 2.0)), CornerRadius::same(16), Stroke::new(2.0, theme::c().violet), StrokeKind::Inside);
        } else {
            painter.rect_filled(drop.mark, CornerRadius::same(2), theme::c().violet);
        }
    }
    if down {
        return;
    }
    app.track_drag = None;
    let Some(drop) = drop else { return };
    // Dropped where it already is, or into itself: nothing to do.
    let ids = targets(app, dragged);
    let mut moved = app.session.project.clone();
    let placed = if ids.len() > 1 {
        moved.place_tracks(&ids, drop.folder, drop.before)
    } else {
        moved.place_track(dragged, drop.folder, drop.before)
    };
    if placed && !moved.same_content(&app.session.project) {
        app.session.begin(if ids.len() > 1 { "Move tracks" } else { "Move track" });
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
    controls::context_menu(&background, |ui| super::arrange::take_menu(app, ui, id, lane, None));

    let Some(track) = app.session.project.track(id) else { return };
    let heard = !track.heard_parts(lane).is_empty();
    let color = theme::color(track.color);
    let left = row.left() + SIDE + 30.0 + app.view.depth_of(&app.session.project, id) as f32 * INDENT;
    if heard {
        // The takes that play are marked in the track's colour.
        ui.painter_at(visible).circle_filled(Pos2::new(left - 14.0, row.center().y), 3.5, color);
    }
    let content = Rect::from_min_max(Pos2::new(left, row.top()), Pos2::new(row.right() - SIDE - 8.0, row.bottom()));
    let mut child = ui.new_child(
        UiBuilder::new().max_rect(content).layout(Layout::left_to_right(egui::Align::Center)).id_salt(("take", id, lane)),
    );
    child.set_clip_rect(visible);
    child.spacing_mut().item_spacing.x = 4.0;
    let text = egui::RichText::new(format!("Take {}", lane + 1)).color(if heard { theme::c().text } else { theme::c().dim });
    child.add(egui::Label::new(text).selectable(false)).on_hover_text(if heard {
        "Part of this take plays. Drag across a take to play that part of it."
    } else {
        "Nothing of this take plays. Drag across it to play that part, or click it."
    });
    child.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
        let hint = "Delete this take. What plays stays as it is.";
        if controls::round(ui, Icon::Close, 26.0, Tone::Quiet { on: false }, hint).clicked() {
            app.session.delete_take(id, lane);
        }
        if ui.add(Btn::soft("Use").height(26.0)).on_hover_text("Play this take everywhere it has audio").clicked() {
            app.session.use_take(id, lane);
        }
    });
}

fn track_row(app: &mut App, ui: &mut Ui, id: TrackId, index: usize, row: Rect, panel: Rect) {
    let visible = row.intersect(panel);
    // Registered first, so the widgets drawn on top take clicks before it.
    let background = ui.interact(visible, Id::unique(("track-row", id)), Sense::click_and_drag());
    if background.clicked() {
        click_track(app, ui, id);
    } else if background.secondary_clicked() {
        app.session.selected_track = Some(id);
    }
    start_sweep(app, ui, &background);
    controls::context_menu(&background, |ui| track_menu(app, ui, id));

    let Some(track) = app.session.project.track(id) else { return };
    let t = theme::c();
    let color = theme::color(track.color);
    let depth = app.view.depth(index);
    let head = Rect::from_min_max(
        Pos2::new(row.left() + SIDE + depth as f32 * INDENT, row.top() + 2.0),
        Pos2::new(row.right() - SIDE, row.bottom() - 2.0),
    );
    let selected = app.session.is_track_selected(id);
    let on = theme::fade(ui.ctx(), background.id.with("on"), selected);
    let hover = theme::fade(ui.ctx(), background.id.with("hover"), background.hovered());
    let painter = ui.painter_at(visible);
    painter.rect_filled(head, CornerRadius::same(16), theme::mix(theme::mix(t.island, t.row, hover), t.row_on, on));
    // A bar in each enclosing folder's colour shows how deep the track is.
    let project = &app.session.project;
    let mut folder = project.parent(id);
    for level in (0..depth).rev() {
        let Some(f) = folder.and_then(|f| project.track(f)) else { break };
        let x = row.left() + SIDE + 4.0 + level as f32 * INDENT;
        let bar = Rect::from_min_max(Pos2::new(x, row.top()), Pos2::new(x + 3.0, row.bottom()));
        painter.rect_filled(bar.shrink2(Vec2::new(0.0, 6.0)), CornerRadius::same(1), theme::color(f.color));
        folder = project.parent(f.id);
    }

    let meter = Rect::from_min_max(
        Pos2::new(head.right() - 16.0, head.top() + 12.0),
        Pos2::new(head.right() - 10.0, head.bottom() - 12.0),
    );
    if meter.intersects(panel) {
        // Its painter cuts it off at the panel's edge.
        let mut at = ui.new_child(UiBuilder::new().max_rect(meter));
        at.set_clip_rect(visible);
        let level = app.levels.get(&Some(id));
        controls::meter(
            &at,
            meter,
            level.map_or([0.0; 2], |l| l.peak),
            level.map_or([0.0; 2], |l| l.hold),
            level.is_some_and(|l| l.clipped),
            color,
        );
        let lamp = ui.interact(meter.expand2(Vec2::new(4.0, 0.0)).intersect(visible), Id::unique(("track-meter", id)), Sense::click());
        if lamp.clicked() {
            if let Some(level) = app.levels.get_mut(&Some(id)) {
                level.clipped = false;
            }
        }
    }

    // Two lines: the name with M, S and R, then volume, pan and effects.
    let top = ((head.height() - 26.0 - 30.0 - 6.0) / 2.0).clamp(0.0, 9.0);
    let content = Rect::from_min_max(head.min + Vec2::new(14.0, top), Pos2::new(meter.left() - 8.0, head.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(content).id_salt(("track", id)));
    child.set_clip_rect(visible);
    child.spacing_mut().item_spacing.y = 6.0;
    if selected {
        controls::row_colors(&mut child);
    }
    let line = |ui: &mut Ui, height: f32, add: &mut dyn FnMut(&mut Ui)| {
        ui.allocate_ui_with_layout(Vec2::new(content.width(), height), Layout::right_to_left(Align::Center), |ui| {
            ui.set_min_size(Vec2::new(content.width(), height));
            add(ui);
        });
    };
    line(&mut child, 26.0, &mut |ui| name_line(app, ui, id, color));
    line(&mut child, 30.0, &mut |ui| level_line(app, ui, id, color));
}

/// The name, and at the right M, S and R. Laid out from the right.
fn name_line(app: &mut App, ui: &mut Ui, id: TrackId, color: egui::Color32) {
    ui.spacing_mut().item_spacing.x = 4.0;
    // Laid out from the right.
    bits(app, ui, id, [Bit::Arm, Bit::Solo, Bit::Mute]);
    takes_chip(app, ui, id);
    if let Some((renaming, text)) = &mut app.renaming {
        if *renaming == id {
            // As tall as the line, with the track's dot still before it.
            let edit = ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (place, _) = ui.allocate_exact_size(Vec2::new(14.0, 22.0), Sense::hover());
                ui.painter().circle_filled(Pos2::new(place.left() + 4.5, place.center().y), 4.5, color);
                ui.spacing_mut().interact_size.y = 24.0;
                let field = egui::TextEdit::singleline(text).margin(egui::Margin::symmetric(8, 0)).align(egui::Align2::LEFT_CENTER);
                ui.add(field.desired_width(ui.available_width() - 2.0))
            });
            let edit = edit.inner;
            let cancel = ui.input(|i| i.key_pressed(Key::Escape));
            if edit.lost_focus() || cancel {
                let name = text.clone();
                app.renaming = None;
                if !cancel {
                    rename(app, id, &name);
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
    // claim on the input. Why nothing is heard stays for as long as it is true.
    let silence = (track.armed && !track.has_instrument())
        .then(|| hearing::why_silent(&app.session.project, id, app.position(), hearing::device(app)))
        .flatten();
    if let Some(why) = &silence {
        let color = if why.is_fault() { theme::c().warn } else { theme::c().dim };
        let text = RichText::new(why.short()).size(11.0).color(color);
        ui.add(egui::Label::new(text).selectable(false)).on_hover_text(why.explain());
    }
    let inside = app.session.project.tracks.iter().filter(|t| app.session.project.is_inside(t.id, id)).count();
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        let mut dot = None;
        if folder {
            if folder_arrow(ui, collapsed, inside, color) {
                app.session.project.set_collapsed(id, !collapsed);
            }
        } else {
            let (place, handle) = ui.allocate_exact_size(Vec2::new(14.0, 22.0), Sense::click_and_drag());
            ui.painter().circle_filled(Pos2::new(place.left() + 4.5, place.center().y), 4.5, color);
            dot = Some(handle);
        }
        let label = egui::Label::new(RichText::new(&name).font(theme::semibold(13.0)))
            .truncate()
            .show_tooltip_when_elided(false)
            .selectable(false)
            .sense(Sense::click_and_drag());
        let hint = if folder { "A folder: the tracks under it play into it. Double-click to rename." } else { "Double-click to rename. Drag to move the track." };
        // A name cut short is told whole, in the same tooltip.
        let whole = ui.painter().layout_no_wrap(name.clone(), theme::semibold(13.0), color).size().x <= ui.available_width();
        let hint = if whole { hint.to_string() } else { format!("{name}\n{hint}") };
        let mut response = ui.add(label);
        // The dot is a handle too, as a short name is a small thing to grab.
        if let Some(dot) = dot {
            response = response.union(dot);
        }
        let response = response.on_hover_text(hint).on_hover_cursor(egui::CursorIcon::Grab);
        // The name lies over the row, so the row's menu opens from it too.
        if response.secondary_clicked() {
            app.session.selected_track = Some(id);
        }
        controls::context_menu(&response, |ui| track_menu(app, ui, id));
        if response.clicked() {
            click_track(app, ui, id);
        }
        if response.double_clicked() {
            app.renaming = Some((id, name.clone()));
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            app.session.selected_track = Some(id);
            app.track_drag = Some(id);
        }
    });
}

/// The arrow that opens and closes a folder. True when clicked.
pub(super) fn folder_arrow(ui: &mut Ui, collapsed: bool, inside: usize, color: egui::Color32) -> bool {
    let tracks = if inside == 1 { "1 track".to_string() } else { format!("{inside} tracks") };
    let hint = if collapsed { format!("Open the folder ({tracks} inside)") } else { format!("Close the folder ({tracks} inside)") };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(14.0, 22.0), Sense::click());
    let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
    let icon = if collapsed { Icon::Right } else { Icon::Down };
    icon.paint(ui.painter(), rect.center() - Vec2::new(1.0, 0.0), 18.0, theme::mix(color, theme::c().text, hover * 0.5));
    theme::focus(ui, &response, rect, 9, &hint);
    response.on_hover_text(hint).clicked()
}

/// A track's buttons in one line, for the Practice screen.
pub(super) fn button_line(app: &mut App, ui: &mut Ui, id: TrackId) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        bits(app, ui, id, [Bit::Mute, Bit::Solo, Bit::Arm]);
        fx_chip(app, ui, id);
        takes_chip(app, ui, id);
        input_chips(app, ui, id);
    });
}

fn fx_chip(app: &mut App, ui: &mut Ui, id: TrackId) {
    let Some(track) = app.session.project.track(id) else { return };
    let label = if track.fx.is_empty() { "FX".to_string() } else { format!("FX {}", track.fx.len()) };
    // As wide with a count as without, so that nothing beside it moves.
    let width = controls::chip_width(ui, "FX 8");
    if controls::chip_response(ui, false, &label, width).on_hover_text("Effect chain").clicked() {
        app.session.selected_track = Some(id);
        app.fx_window = Some(Some(id));
        app.fx_selected = None;
    }
}

fn takes_chip(app: &mut App, ui: &mut Ui, id: TrackId) {
    let count = app.session.project.track(id).map_or(0, |t| t.takes.len());
    if count == 0 {
        return;
    }
    let open = app.view.takes_open.contains(&id);
    let hint = if open { "Hide the takes" } else { "Show the takes, to pick the best parts" };
    if controls::chip(ui, open, &format!("Takes {count}"), hint) && !app.view.takes_open.remove(&id) {
        app.view.takes_open.insert(id);
    }
}

/// Monitoring and the input, on an armed track.
fn input_chips(app: &mut App, ui: &mut Ui, id: TrackId) {
    let (can_monitor, hint) = monitoring(app);
    let Some(track) = app.session.project.track_mut(id) else { return };
    if !track.armed {
        return;
    }
    ui.add_enabled_ui(can_monitor, |ui| {
        if controls::chip(ui, track.monitor, "Mon", hint) {
            track.monitor = !track.monitor;
        }
    });
    // An instrument records notes, from a MIDI input.
    if track.has_instrument() {
        super::midi_inputs::track_chip(app, ui, id);
        return;
    }
    input_chip(app, ui, id);
}

/// Whether the input can be heard through a track, and what to say about it.
pub(super) fn monitoring(app: &App) -> (bool, &'static str) {
    let can = app.audio.io.as_ref().is_none_or(|io| io.input_info().is_none() || io.can_monitor());
    let hint = if can {
        "Hear the input through this track. Use headphones to avoid feedback."
    } else {
        "Monitoring needs the input and output at the same sample rate. Set both to the same rate in Windows sound settings, then press Apply in Audio settings."
    };
    (can, hint)
}

/// Shows and chooses the audio input a track records.
pub(super) fn input_chip(app: &mut App, ui: &mut Ui, id: TrackId) {
    let channels = app.audio.io.as_ref().and_then(|io| io.input_info()).map(|i| i.2);
    let recording = app.recording_from.is_some();
    let mut show_levels = false;
    let Some(track) = app.session.project.track_mut(id) else { return };
    ui.add_enabled_ui(!recording, |ui| {
        show_levels = input_picker(ui, &mut track.input, channels.unwrap_or(2));
    });
    if show_levels {
        app.open_input_levels(Some(id));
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
    let label = input_label(*routing);
    let button = controls::chip_response(ui, false, &label, 0.0).on_hover_text("The input this track records");
    controls::menu_under(&button, |ui| {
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

/// Volume, pan and effects, laid out from the right. On an armed track the
/// input and monitoring are here too, in place of the volume in figures.
fn level_line(app: &mut App, ui: &mut Ui, id: TrackId, color: egui::Color32) {
    ui.spacing_mut().item_spacing.x = 6.0;
    fx_chip(app, ui, id);
    let Some(track) = app.session.project.track(id) else { return };
    // While writing, the knob and fader show what the lanes play.
    let mut pan = auto_write::heard_pan(app, Some(id), track.pan);
    if controls::pan_knob(ui, &mut pan, color).changed() {
        set_pan(app, id, pan);
    }
    let Some(track) = app.session.project.track(id) else { return };
    let armed = track.armed;
    input_chips(app, ui, id);
    let Some(track) = app.session.project.track(id) else { return };
    let mut volume = auto_write::heard_volume(app, Some(id), track.volume_db);
    if !armed {
        let (place, _) = ui.allocate_exact_size(Vec2::new(30.0, 22.0), Sense::hover());
        let db = theme::format_db(volume);
        ui.painter().text(place.right_center(), egui::Align2::RIGHT_CENTER, db.trim_end_matches(" dB"), theme::regular(11.5), theme::c().dim);
    }
    let width = (ui.available_width() - 2.0).max(30.0);
    let mut response = controls::fader(ui, &mut volume, Vec2::new(width, 22.0), color);
    let selected = app.session.selected_tracks();
    let together = selected.len() > 1 && selected.contains(&id);
    if together {
        response = response.on_hover_text(format!("Moves the {} selected tracks together", selected.len()));
    }
    if response.changed() {
        set_volume(app, id, volume);
    }
}

/// A track's menu. What it changes, it changes on every selected track if
/// `id` is one of them.
fn track_menu(app: &mut App, ui: &mut Ui, id: TrackId) {
    let item = |ui: &mut Ui, enabled: bool, text: &str| {
        let clicked = ui.add_enabled(enabled, egui::Button::new(text)).clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    let ids = targets(app, id);
    let several = ids.len() > 1;
    let rename = if several { format!("Rename {} tracks", ids.len()) } else { "Rename".to_string() };
    if item(ui, true, &rename) {
        app.renaming = app.session.project.track(id).map(|t| (id, t.name.clone()));
    }
    ui.menu_button("Colour", |ui| {
        if color_dots(app, ui, id, &ids) {
            ui.close();
        }
    });
    ui.separator();
    // As many as are selected, below the last of them.
    let insert = if several { format!("Insert {} tracks below", ids.len()) } else { "Insert track below".to_string() };
    if item(ui, true, &insert) {
        app.session.add_tracks_below(*ids.last().unwrap_or(&id), ids.len());
    }
    // Up and down stay within each track's folder, and a folder moves with
    // what is in it.
    let can_move = |later: bool| {
        let order = |p: &ld_core::Project| p.tracks.iter().map(|t| t.id).collect::<Vec<_>>();
        let mut moved = app.session.project.clone();
        moved.move_tracks_among_siblings(&ids, later);
        order(&moved) != order(&app.session.project)
    };
    let (up, down) = (can_move(false), can_move(true));
    let label = if several { "Move tracks" } else { "Move track" };
    if item(ui, up, "Move up") {
        app.session.begin(label);
        app.session.project.move_tracks_among_siblings(&ids, false);
    }
    if item(ui, down, "Move down") {
        app.session.begin(label);
        app.session.project.move_tracks_among_siblings(&ids, true);
    }
    ui.menu_button("Folder", |ui| folder_menu(app, ui, id, &ids));
    ui.separator();
    ui.menu_button("Instrument", |ui| instrument_menu(app, ui, id, &ids));
    ui.menu_button("Automation", |ui| automation::choose_menu(app, ui, Some(id)));
    let with_takes: Vec<TrackId> =
        ids.iter().copied().filter(|&t| app.session.project.track(t).is_some_and(|t| !t.takes.is_empty())).collect();
    if !with_takes.is_empty() {
        ui.separator();
        let open = with_takes.iter().all(|t| app.view.takes_open.contains(t));
        if item(ui, true, if open { "Hide takes" } else { "Show takes" }) {
            for t in &with_takes {
                if open {
                    app.view.takes_open.remove(t);
                } else {
                    app.view.takes_open.insert(*t);
                }
            }
        }
        if item(ui, true, "Crop to comp (keep only what plays)") {
            app.session.begin("Crop to comp");
            for &t in &with_takes {
                app.session.project.crop_to_comp(t);
            }
        }
    }
    ui.separator();
    let busy = app.recording_from.is_some();
    let delete = if several { format!("Delete {} tracks", ids.len()) } else { "Delete track".to_string() };
    if item(ui, !busy, &delete) {
        app.delete_tracks(&ids);
    }
}

/// The colours to choose from, that of `id` ringed. Returns whether one was
/// chosen, for all of `ids`.
pub(super) fn color_dots(app: &mut App, ui: &mut Ui, id: TrackId, ids: &[TrackId]) -> bool {
    let chosen = app.session.project.track(id).map(|t| t.color);
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (index, rgb) in TRACK_COLORS.into_iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
            let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
            ui.painter().circle_filled(rect.center(), 8.0 + 2.0 * hover, theme::color(rgb));
            if chosen == Some(rgb) {
                ui.painter().circle_stroke(rect.center(), 12.0, Stroke::new(2.0, theme::color(rgb)));
            }
            theme::focus(ui, &response, rect, 13, &format!("Colour {}", index + 1));
            if response.clicked() {
                picked = Some(rgb);
            }
        }
    });
    let Some(rgb) = picked else { return false };
    app.session.begin("Track colour");
    for &id in ids {
        if let Some(track) = app.session.project.track_mut(id) {
            track.color = rgb;
        }
    }
    true
}

/// The instrument that plays the MIDI items of `ids`: the built-in synth or an
/// instrument plugin. What is ticked is that of `id`.
pub(super) fn instrument_menu(app: &mut App, ui: &mut Ui, id: TrackId, ids: &[TrackId]) {
    ui.set_min_width(220.0);
    let current = app.session.project.track(id).and_then(|t| t.fx.first().filter(|f| f.instrument)).map(|f| f.kind.clone());
    let all_have = |project: &ld_core::Project, kind: &str| {
        ids.iter().all(|&t| project.track(t).and_then(|t| t.fx.first()).is_some_and(|f| f.instrument && f.kind == kind))
    };
    for spec in ld_dsp::EFFECTS.iter().filter(|s| s.instrument) {
        let chosen = current.as_deref() == Some(spec.kind);
        if ui.selectable_label(chosen, format!("{} (built in)", spec.name)).clicked() {
            if !all_have(&app.session.project, spec.kind) {
                app.capture_plugins();
                app.session.set_instruments(ids, spec.kind, None);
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
        let words = format!("Scanning {}/{total}...", (done + 1).min(total));
        controls::menu_words(ui, egui::RichText::new(words).color(theme::c().violet_text));
    } else if found.is_empty() {
        controls::menu_note(ui, "No VST3 or CLAP instruments found.");
    }
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        let mut maker = None;
        for (kind, name, vendor) in &found {
            if maker != Some(vendor) {
                maker = Some(vendor);
                let shown = if vendor.is_empty() { "Unknown maker" } else { vendor };
                controls::menu_words(ui, egui::RichText::new(shown).size(11.0).color(theme::c().dim));
            }
            let twin = found.iter().any(|(k, n, v)| k != kind && n == name && v == vendor);
            let label = if twin { format!("{name}  ({})", ld_vst::format_name(kind)) } else { name.clone() };
            let chosen = current.as_deref() == Some(kind.as_str());
            if ui.selectable_label(chosen, label).clicked() {
                if !all_have(&app.session.project, kind) {
                    app.set_plugin_instrument(ids, kind, name);
                }
                ui.close();
            }
        }
    });
    ui.separator();
    let any = ids.iter().any(|&t| app.session.project.track(t).is_some_and(|t| t.has_instrument()));
    if ui.add_enabled(any, egui::Button::new("No instrument")).clicked() {
        app.capture_plugins();
        app.session.remove_instruments(ids);
        ui.close();
    }
}

/// Putting tracks in a folder, taking them out, and making or unmaking one.
/// What is shown is of `id`; what is done is to `ids`.
fn folder_menu(app: &mut App, ui: &mut Ui, id: TrackId, ids: &[TrackId]) {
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
    let several = ids.len() > 1;
    let parent = project.parent(id);
    let moving = project.outermost(ids);
    // Folders they can go into: not one of them, not one inside them, and for
    // one track not the one it is in.
    let folders: Vec<(TrackId, String)> = project
        .tracks
        .iter()
        .filter(|t| t.folder && !ids.contains(&t.id) && (several || Some(t.id) != parent))
        .filter(|t| moving.iter().all(|&m| project.can_route(m, t.id)))
        .map(|t| (t.id, format!("{}{}", "   ".repeat(project.depth(t.id)), t.name)))
        .collect();
    let in_folders: Vec<TrackId> = moving.iter().copied().filter(|&m| project.parent(m).is_some()).collect();
    let folders_chosen: Vec<TrackId> = ids.iter().copied().filter(|&t| project.is_folder(t)).collect();

    if item(ui, true, "Put in a new folder") {
        app.session.begin("New folder");
        app.session.selected_track = app.session.project.new_folder_around_tracks(ids);
    }
    ui.add_enabled_ui(!folders.is_empty(), |ui| {
        ui.menu_button("Move into folder", |ui| {
            for (folder, name) in &folders {
                if ui.button(name).clicked() {
                    app.session.begin("Move into folder");
                    app.session.project.place_tracks(ids, Some(*folder), None);
                    ui.close();
                }
            }
        });
    });
    if item(ui, !in_folders.is_empty(), "Move out of folder") {
        app.session.begin("Move out of folder");
        for track in in_folders {
            let project = &app.session.project;
            let Some(parent) = project.parent(track) else { continue };
            // Just after the folder it leaves, in the folder around that.
            let outer = project.parent(parent);
            let siblings = project.children(outer);
            let after = siblings.iter().position(|&t| t == parent).and_then(|i| siblings.get(i + 1)).copied();
            app.session.project.place_track(track, outer, after);
        }
    }
    ui.separator();
    if folder {
        if item(ui, true, if collapsed { "Open folder" } else { "Close folder" }) {
            for &t in &folders_chosen {
                app.session.project.set_collapsed(t, !collapsed);
            }
        }
        if item(ui, true, "Make an ordinary track (keep its tracks)") {
            app.session.begin("Remove folder");
            for &t in &folders_chosen {
                app.session.project.set_folder(t, false);
            }
        }
    } else if item(ui, true, if several { "Make these tracks folders" } else { "Make this track a folder" }) {
        app.session.begin("Make folder");
        for &t in ids {
            app.session.project.set_folder(t, true);
        }
    }
}
