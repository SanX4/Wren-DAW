//! Automation lanes: the points of a setting that changes as the song plays,
//! shown under its track, or at the bottom of the list for the master.
//!
//! A lane shows the setting as it is heard. Volume and pan envelopes are
//! added to the fader and pan knob, so a lane draws their sum and turns a
//! height the user picks back into what the envelope must hold.

use super::controls::{self, Icon, Tone};
use super::arrange::Drag;
use super::{App, theme};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Id, Layout, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui,
    UiBuilder, Vec2,
};
use ld_core::{
    AutoTarget, Envelope, MAX_VOLUME_DB, MIN_VOLUME_DB, Project, TrackId, db_to_fader, fader_to_db, lane_to_pan,
    pan_to_lane,
};
use ld_dsp::ParamSpec;
use std::collections::HashSet;

/// A track, or `None` for the master.
pub(super) type Owner = Option<TrackId>;
/// One lane: whose setting, and which.
pub(super) type LaneKey = (Owner, AutoTarget);

/// Space kept free above and below a lane's line, in points.
const PAD: f32 = 5.0;
/// How close the pointer must be to a point to take hold of it.
const GRAB: f32 = 7.0;

/// What can be automated on a track or the master, in the order lanes are
/// shown, with each one's name.
pub(super) fn targets(project: &Project, owner: Owner) -> Vec<(AutoTarget, String)> {
    let mut all = vec![(AutoTarget::Volume, "Volume".to_string())];
    if let Some(id) = owner {
        let Some(track) = project.track(id) else { return Vec::new() };
        all.push((AutoTarget::Pan, "Pan".to_string()));
        for send in &track.sends {
            let to = project.track(send.target).map_or("?", |t| t.name.as_str());
            all.push((AutoTarget::Send { target: send.target }, format!("Send to {to}")));
        }
    }
    let chain = project.fx_chain(owner).map(Vec::as_slice).unwrap_or_default();
    for (index, slot) in chain.iter().enumerate() {
        let Some(spec) = ld_dsp::find(&slot.kind) else { continue };
        // The same effect twice in a chain is told apart by its place.
        let twice = chain.iter().filter(|s| s.kind == slot.kind).count() > 1;
        let effect = if twice { format!("{} {}", spec.name, index + 1) } else { spec.name.to_string() };
        for param in spec.params.iter().filter(|p| p.continuous()) {
            all.push((AutoTarget::Param { fx: slot.id, param: param.id.to_string() }, format!("{effect}: {}", param.name)));
        }
    }
    all
}

pub(super) fn name(project: &Project, owner: Owner, target: &AutoTarget) -> String {
    let found = targets(project, owner).into_iter().find(|(t, _)| t == target).map(|(_, n)| n);
    let name = found.unwrap_or_else(|| "Gone".to_string());
    if owner.is_none() { format!("Master {}", name.to_lowercase()) } else { name }
}

/// Whether a lane is shown: an envelope's lane is unless hidden, and an empty
/// one only once asked for.
pub(super) fn is_shown(shown: &HashSet<LaneKey>, hidden: &HashSet<LaneKey>, project: &Project, key: &LaneKey) -> bool {
    shown.contains(key) || (!hidden.contains(key) && project.envelope(key.0, &key.1).is_some())
}

/// The lanes of a track or the master that are shown, in order.
pub(super) fn visible(shown: &HashSet<LaneKey>, hidden: &HashSet<LaneKey>, project: &Project, owner: Owner) -> Vec<AutoTarget> {
    targets(project, owner)
        .into_iter()
        .map(|(t, _)| t)
        .filter(|t| is_shown(shown, hidden, project, &(owner, t.clone())))
        .collect()
}

pub(super) fn toggle(app: &mut App, owner: Owner, target: &AutoTarget) {
    let key = (owner, target.clone());
    let view = &mut app.view;
    if is_shown(&view.auto_shown, &view.auto_hidden, &app.session.project, &key) {
        view.auto_shown.remove(&key);
        view.auto_hidden.insert(key);
    } else {
        view.auto_hidden.remove(&key);
        view.auto_shown.insert(key);
    }
}

/// How a lane's height turns into the setting.
#[derive(Clone, Copy)]
enum Kind {
    /// A level in dB with the fader (or send level) it is added to.
    Level(f32),
    /// A pan with the pan knob it is added to.
    Pan(f32),
    /// An effect setting, which the envelope replaces.
    Param(&'static ParamSpec, f32),
}

fn kind(project: &Project, owner: Owner, target: &AutoTarget) -> Option<Kind> {
    match target {
        AutoTarget::Volume => match owner {
            Some(id) => project.track(id).map(|t| Kind::Level(t.volume_db)),
            None => Some(Kind::Level(project.master.volume_db)),
        },
        AutoTarget::Pan => project.track(owner?).map(|t| Kind::Pan(t.pan)),
        AutoTarget::Send { target } => project.send(owner?, *target).map(|s| Kind::Level(s.volume_db)),
        AutoTarget::Param { fx, param } => {
            let slot = project.fx_slot(*fx)?;
            let spec = ld_dsp::find(&slot.kind)?;
            let index = spec.params.iter().position(|p| p.id == param)?;
            let current = spec.resolve_params(&slot.params)[index];
            Some(Kind::Param(&spec.params[index], current))
        }
    }
}

/// The height drawn for what an envelope holds.
fn shown_height(kind: Kind, stored: f32) -> f32 {
    match kind {
        Kind::Level(fader) if stored <= 0.0 || fader <= MIN_VOLUME_DB => 0.0,
        Kind::Level(fader) => db_to_fader((fader_to_db(stored) + fader).clamp(MIN_VOLUME_DB, MAX_VOLUME_DB)),
        Kind::Pan(knob) => pan_to_lane((lane_to_pan(stored) + knob).clamp(-1.0, 1.0)),
        Kind::Param(..) => stored,
    }
}

/// What an envelope must hold to be drawn at `height`.
fn stored_height(kind: Kind, height: f32) -> f32 {
    match kind {
        Kind::Level(_) if height <= 0.0 => 0.0,
        Kind::Level(fader) if fader <= MIN_VOLUME_DB => height,
        Kind::Level(fader) => db_to_fader((fader_to_db(height) - fader).clamp(MIN_VOLUME_DB, MAX_VOLUME_DB)),
        Kind::Pan(knob) => pan_to_lane((lane_to_pan(height) - knob).clamp(-1.0, 1.0)),
        Kind::Param(..) => height.clamp(0.0, 1.0),
    }
}

/// The height of the setting as it is without automation.
fn resting_height(kind: Kind) -> f32 {
    match kind {
        Kind::Level(fader) => db_to_fader(fader),
        Kind::Pan(knob) => pan_to_lane(knob),
        Kind::Param(spec, current) => spec.normalize(current),
    }
}

/// The setting at a height, in words.
fn describe(kind: Kind, height: f32) -> String {
    match kind {
        Kind::Level(_) => theme::format_db(fader_to_db(height)),
        Kind::Pan(_) => match (lane_to_pan(height) * 100.0).round() as i32 {
            0 => "C".to_string(),
            v if v < 0 => format!("L{}", -v),
            v => format!("R{v}"),
        },
        Kind::Param(spec, _) => {
            let value = spec.denormalize(height);
            let decimals = if spec.max - spec.min >= 100.0 { 0 } else { 2 };
            format!("{value:.decimals$} {}", spec.unit).trim_end().to_string()
        }
    }
}

/// What the lane shows at `time`, in words.
fn value_text(project: &Project, owner: Owner, target: &AutoTarget, time: f64) -> String {
    let Some(kind) = kind(project, owner, target) else { return String::new() };
    let height = match project.envelope(owner, target) {
        Some(envelope) => shown_height(kind, envelope.value_at(time)),
        None => resting_height(kind),
    };
    describe(kind, height)
}

fn y_of(lane: Rect, height: f32) -> f32 {
    lane.bottom() - PAD - height * (lane.height() - 2.0 * PAD)
}

fn height_of(lane: Rect, y: f32) -> f32 {
    ((lane.bottom() - PAD - y) / (lane.height() - 2.0 * PAD).max(1.0)).clamp(0.0, 1.0)
}

/// Every lane on screen with its owner, target and rectangle across the
/// timeline.
fn lanes_on_screen(app: &App) -> Vec<(Owner, AutoTarget, Rect)> {
    let view = &app.view;
    let x = view.lanes_rect().x_range();
    let height = view.take_height();
    let mut all = Vec::new();
    for (index, track) in app.session.project.tracks.iter().enumerate() {
        for (k, target) in view.auto_lanes(index).iter().enumerate() {
            let top = view.auto_top(index, k);
            all.push((Some(track.id), target.clone(), Rect::from_x_y_ranges(x, top..=top + height)));
        }
    }
    for (k, target) in view.master_lanes().iter().enumerate() {
        let top = view.master_top(k);
        all.push((None, target.clone(), Rect::from_x_y_ranges(x, top..=top + height)));
    }
    all
}

/// The lane under the pointer, if it is in one.
pub(super) fn lane_at(app: &App, pointer: Pos2) -> Option<(Owner, AutoTarget, Rect)> {
    lanes_on_screen(app).into_iter().find(|(_, _, rect)| rect.contains(pointer))
}

/// Screen positions of an envelope's points in a lane.
fn point_positions(app: &App, owner: Owner, target: &AutoTarget, lane: Rect) -> Vec<Pos2> {
    let project = &app.session.project;
    let (Some(envelope), Some(kind)) = (project.envelope(owner, target), kind(project, owner, target)) else {
        return Vec::new();
    };
    envelope.points.iter().map(|p| Pos2::new(app.view.x(p.time), y_of(lane, shown_height(kind, p.value)))).collect()
}

/// The point nearest the pointer, if one is close enough to take hold of.
fn point_at(app: &App, owner: Owner, target: &AutoTarget, lane: Rect, pointer: Pos2) -> Option<usize> {
    point_positions(app, owner, target, lane)
        .into_iter()
        .enumerate()
        .map(|(i, p)| (i, p.distance(pointer)))
        .filter(|(_, d)| *d <= GRAB)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Adds a point under the pointer. Returns its index.
fn add_point(app: &mut App, owner: Owner, target: &AutoTarget, lane: Rect, pointer: Pos2, free: bool) -> Option<usize> {
    let kind = kind(&app.session.project, owner, target)?;
    let time = app.snapped(app.view.time(pointer.x), free).max(0.0);
    let value = stored_height(kind, height_of(lane, pointer.y));
    app.session.project.add_auto_point(owner, target, time, value)
}

/// Starts dragging a point, adding one if none is under the pointer. False if
/// the press was not in a lane.
pub(super) fn start_drag(app: &mut App, origin: Pos2, free: bool) -> bool {
    let Some((owner, target, lane)) = lane_at(app, origin) else { return false };
    app.session.selected_track = owner.or(app.session.selected_track);
    let index = match point_at(app, owner, &target, lane, origin) {
        Some(index) => {
            app.session.begin("Move automation point");
            Some(index)
        }
        None => {
            app.session.begin("Add automation point");
            add_point(app, owner, &target, lane, origin, free)
        }
    };
    if let Some(index) = index {
        app.drag = Some(Drag::Point { owner, target, index });
    }
    true
}

/// Moves the point being dragged to the pointer. Shift ignores snap.
pub(super) fn update_drag(app: &mut App, pointer: Pos2, free: bool) {
    let Some(Drag::Point { owner, target, index }) = &app.drag else { return };
    let (owner, target, index) = (*owner, target.clone(), *index);
    let Some(lane) = lanes_on_screen(app).into_iter().find(|l| l.0 == owner && l.1 == target).map(|l| l.2) else { return };
    let Some(kind) = kind(&app.session.project, owner, &target) else { return };
    let time = app.snapped(app.view.time(pointer.x), free).max(0.0);
    let value = stored_height(kind, height_of(lane, pointer.y));
    app.session.project.move_auto_point(owner, &target, index, time, value);
}

/// Clicks and the pointer in automation lanes. True if the pointer is in one,
/// so the rest of the timeline leaves it alone.
pub(super) fn input(app: &mut App, ui: &Ui, response: &egui::Response, free: bool) -> bool {
    let pointer = response.interact_pointer_pos().or_else(|| response.hover_pos());
    let Some(pointer) = pointer else { return false };
    let Some((owner, target, lane)) = lane_at(app, pointer) else { return false };
    let on_point = point_at(app, owner, &target, lane, pointer);
    if app.drag.is_none() {
        let icon = if on_point.is_some() { CursorIcon::Grab } else { CursorIcon::Crosshair };
        ui.ctx().set_cursor_icon(icon);
    }
    if response.clicked() && on_point.is_none() {
        app.session.begin("Add automation point");
        add_point(app, owner, &target, lane, pointer, free);
    }
    if response.secondary_clicked() {
        app.menu_clip = None;
        app.menu_take = None;
        match on_point {
            // A right-click on a point deletes it, and opens no menu.
            Some(index) => {
                app.session.begin("Delete automation point");
                app.session.project.remove_auto_point(owner, &target, index);
                app.menu_auto = None;
                return true;
            }
            None => app.menu_auto = Some((owner, target)),
        }
    }
    true
}

/// The menu of an automation lane, also opened from its header.
pub(super) fn lane_menu(app: &mut App, ui: &mut Ui, owner: Owner, target: &AutoTarget) {
    let has_points = app.session.project.envelope(owner, target).is_some();
    if ui.add_enabled(has_points, egui::Button::new("Delete all points")).clicked() {
        app.session.begin("Clear automation");
        app.session.project.clear_envelope(owner, target);
        ui.close();
    }
    if ui.button("Hide this lane").clicked() {
        toggle(app, owner, target);
        ui.close();
    }
    ui.separator();
    for hint in ["Click to add a point.", "Drag a point to move it.", "Right-click a point to delete it."] {
        controls::menu_note(ui, hint);
    }
}

/// Ticks for every setting of a track or the master, to show or hide lanes.
pub(super) fn choose_menu(app: &mut App, ui: &mut Ui, owner: Owner) {
    ui.set_min_width(200.0);
    let project = &app.session.project;
    let rows: Vec<(AutoTarget, String, bool, bool)> = targets(project, owner)
        .into_iter()
        .map(|(t, n)| {
            let key = (owner, t.clone());
            let shown = is_shown(&app.view.auto_shown, &app.view.auto_hidden, project, &key);
            let used = project.envelope(owner, &t).is_some();
            (t, n, shown, used)
        })
        .collect();
    let mut toggled = None;
    for (target, name, shown, used) in &rows {
        let label = if *used { format!("{name}  (automated)") } else { name.clone() };
        if controls::menu_line(ui, Some(*shown), &label, "", true).clicked() {
            toggled = Some(target.clone());
        }
    }
    if let Some(target) = toggled {
        toggle(app, owner, &target);
    }
}

/// The header of one lane in the track panel: its name, the value at the
/// playhead, and a button to hide it.
pub(super) fn header(app: &mut App, ui: &mut Ui, owner: Owner, target: &AutoTarget, row: Rect, panel: Rect) {
    let visible = row.intersect(panel);
    let background = ui.interact(visible, Id::unique(("auto-row", owner, target)), Sense::click());
    if background.clicked() || background.secondary_clicked() {
        if owner.is_some() {
            app.session.selected_track = owner;
        }
    }
    super::controls::context_menu(&background, |ui| lane_menu(app, ui, owner, target));

    let project = &app.session.project;
    let depth = owner.map_or(0, |id| app.view.depth_of(project, id));
    let used = project.envelope(owner, target).is_some();
    let color = owner.and_then(|id| project.track(id)).map_or(theme::c().master, |t| theme::color(t.color));
    let color = if used { color } else { theme::c().dim };
    let title = name(project, owner, target);
    let value = value_text(project, owner, target, app.position());
    let left = row.left() + 38.0 + depth as f32 * 12.0;
    Icon::Sliders.paint(&ui.painter_at(visible), Pos2::new(left - 10.0, row.center().y), 16.0, color);
    let content = Rect::from_min_max(Pos2::new(left + 6.0, row.top()), Pos2::new(row.right() - 16.0, row.bottom()));
    // Laid out from the right, so a long name is shortened instead of running
    // into the value.
    let mut child = ui.new_child(
        UiBuilder::new().max_rect(content).layout(Layout::right_to_left(egui::Align::Center)).id_salt(("auto", owner, target)),
    );
    child.set_clip_rect(visible);
    child.spacing_mut().item_spacing.x = 6.0;
    let hint = "Hide this lane. Its points still play.";
    if super::controls::round(&mut child, Icon::Close, 26.0, Tone::Quiet { on: false }, hint).clicked() {
        toggle(app, owner, target);
    }
    child.label(egui::RichText::new(value).size(11.5).color(theme::c().dim));
    child.with_layout(Layout::left_to_right(egui::Align::Center), |ui| {
        let text = egui::RichText::new(title).color(if used { theme::c().text } else { theme::c().dim });
        ui.add(egui::Label::new(text).truncate().selectable(false)).on_hover_text(if used {
            "This setting follows the line. Click in the lane to add a point, drag one to move it, right-click it to delete."
        } else {
            "No automation yet. Click in the lane to add a point."
        });
    });
}

/// Draws every automation lane on screen.
pub(super) fn paint(app: &App, painter: &Painter, rect: Rect) {
    for (owner, target, lane) in lanes_on_screen(app) {
        if lane.intersects(rect) {
            paint_lane(app, painter, rect, owner, &target, lane);
        }
    }
}

fn paint_lane(app: &App, painter: &Painter, rect: Rect, owner: Owner, target: &AutoTarget, lane: Rect) {
    let project = &app.session.project;
    let view = &app.view;
    let Some(kind) = kind(project, owner, target) else { return };
    let base = owner.and_then(|id| project.track(id)).map_or(theme::c().master, |t| theme::color(t.color));
    let line = base;

    let Some(envelope) = project.envelope(owner, target) else {
        // Without points, the setting as it is, and how to begin.
        let y = y_of(lane, resting_height(kind));
        painter.hline(rect.x_range(), y, Stroke::new(1.0, theme::mix(theme::c().raised_hover, base, 0.5)));
        painter.text(
            Pos2::new(rect.left() + 12.0, lane.top() + 7.0),
            Align2::LEFT_TOP,
            "Click to add a point",
            FontId::proportional(11.0),
            theme::c().dim,
        );
        return;
    };

    // Sampled across the screen, since the fader bends a straight envelope.
    let mut samples = Vec::new();
    let mut x = rect.left();
    while x <= rect.right() {
        samples.push(Pos2::new(x, y_of(lane, shown_height(kind, envelope.value_at(view.time(x))))));
        x += 2.0;
    }
    add_jumps(&mut samples, envelope, view, kind, lane, rect);
    let fill: Vec<Pos2> = std::iter::once(Pos2::new(rect.left(), lane.bottom()))
        .chain(samples.iter().copied())
        .chain(std::iter::once(Pos2::new(rect.right(), lane.bottom())))
        .collect();
    let tint = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 34);
    for pair in fill.windows(2) {
        // Thin strips, as egui fills only convex shapes.
        let (a, b) = (pair[0], pair[1]);
        if b.x > a.x {
            painter.add(Shape::convex_polygon(
                vec![Pos2::new(a.x, lane.bottom()), a, b, Pos2::new(b.x, lane.bottom())],
                tint,
                Stroke::NONE,
            ));
        }
    }
    painter.add(Shape::line(samples, Stroke::new(2.0, line)));
}

/// The points of every lane, over the edge of the track panel, so that one at
/// the start of the song shows whole.
pub(super) fn paint_points(app: &App, ui: &Ui, rect: Rect) {
    let painter = ui.painter_at(Rect::from_min_max(rect.min - Vec2::new(GRAB, 0.0), rect.max));
    for (owner, target, lane) in lanes_on_screen(app) {
        if lane.intersects(rect) {
            paint_lane_points(app, &painter, rect, owner, &target, lane);
        }
    }
}

fn paint_lane_points(app: &App, painter: &Painter, rect: Rect, owner: Owner, target: &AutoTarget, lane: Rect) {
    let project = &app.session.project;
    let (Some(kind), Some(envelope)) = (kind(project, owner, target), project.envelope(owner, target)) else { return };
    let line = owner.and_then(|id| project.track(id)).map_or(theme::c().master, |t| theme::color(t.color));
    let dragged = match &app.drag {
        Some(Drag::Point { owner: o, target: t, index, .. }) if *o == owner && t == target => Some(*index),
        _ => None,
    };
    let hovered = painter.ctx().pointer_hover_pos().filter(|p| lane.contains(*p));
    for (index, point) in point_positions(app, owner, target, lane).into_iter().enumerate() {
        if point.x < rect.left() - 0.5 || !rect.expand(GRAB).contains(point) {
            continue;
        }
        let near = hovered.is_some_and(|p| p.distance(point) <= GRAB);
        let active = dragged == Some(index) || near;
        let radius = if active { 6.0 } else { 4.5 };
        painter.circle(point, radius, theme::c().point, Stroke::new(2.0, line));
        if active {
            let height = shown_height(kind, envelope.points[index].value);
            let label = describe(kind, height);
            let above = point.y - lane.top() > 16.0;
            let at = point + Vec2::new(8.0, if above { -12.0 } else { 4.0 });
            painter.text(at, Align2::LEFT_TOP, label, FontId::proportional(11.0), theme::c().text);
        }
    }
}

/// Puts the vertical step of two points at the same time into the sampled
/// line, which would otherwise slope across one sampling step.
fn add_jumps(samples: &mut Vec<Pos2>, envelope: &Envelope, view: &super::arrange::View, kind: Kind, lane: Rect, rect: Rect) {
    for pair in envelope.points.windows(2) {
        if pair[0].time != pair[1].time {
            continue;
        }
        let x = view.x(pair[0].time);
        if x < rect.left() || x > rect.right() {
            continue;
        }
        let at = samples.partition_point(|p| p.x < x);
        let step = [
            Pos2::new(x, y_of(lane, shown_height(kind, pair[0].value))),
            Pos2::new(x, y_of(lane, shown_height(kind, pair[1].value))),
        ];
        samples.splice(at..at, step);
    }
}
