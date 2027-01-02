//! The tempo lane under the ruler, shown with View > Tempo lane, and the grid
//! lines when the tempo or the time signature changes. Its first point is the
//! tempo at the start; each further point is a [`ld_core::TempoChange`].
//!
//! Double-click the lane to change the tempo from there; drag a point up or
//! down for its tempo and sideways for its place; right-click one to have the
//! tempo move to it little by little, or to remove it. Right-click elsewhere
//! to change the time signature from that bar.

use super::{App, controls, inspector, theme};
use eframe::egui::{self, Align2, CornerRadius, Id, Pos2, Rect, Sense, Stroke, Ui};
use ld_core::time::Grid;
use ld_core::{MAX_TEMPO_BPM, MIN_TEMPO_BPM};

pub(super) const LANE_HEIGHT: f32 = 44.0;
/// How near the pointer must be to take a point, in points.
const GRAB: f32 = 8.0;

pub(super) fn lane_height(app: &App) -> f32 {
    if app.show_tempo { LANE_HEIGHT } else { 0.0 }
}

/// A point in the lane: `None` for the tempo at the start.
type Which = Option<usize>;

/// A point being dragged, and the tempos the lane spans while it is.
#[derive(Clone, Copy)]
struct Dragging {
    which: Which,
    range: (f64, f64),
}

/// The lowest and highest tempo the lane shows.
pub(super) fn range(app: &App) -> (f64, f64) {
    let project = &app.session.project;
    let tempos = project.tempo_changes.iter().map(|c| c.bpm).chain([project.tempo_bpm]);
    let (low, high) = tempos.fold((f64::MAX, f64::MIN), |(lo, hi), t| (lo.min(t), hi.max(t)));
    let middle = (low + high) / 2.0;
    let half = ((high - low) / 2.0 + 15.0).max(20.0);
    ((middle - half).max(MIN_TEMPO_BPM - 5.0), (middle + half).min(MAX_TEMPO_BPM + 5.0))
}

pub(super) fn y_of(rect: Rect, (low, high): (f64, f64), bpm: f64) -> f32 {
    let inner = rect.shrink2(egui::vec2(0.0, 8.0));
    inner.bottom() - ((bpm - low) / (high - low)) as f32 * inner.height()
}

fn bpm_of(rect: Rect, (low, high): (f64, f64), y: f32) -> f64 {
    let inner = rect.shrink2(egui::vec2(0.0, 8.0));
    low + f64::from((inner.bottom() - y) / inner.height()) * (high - low)
}

/// Every point: which it is, where it is and its tempo.
fn points(app: &App) -> Vec<(Which, f64, f64)> {
    let project = &app.session.project;
    let map = project.tempo_map();
    let first = (None, 0.0, project.tempo_bpm);
    let changes = project.tempo_changes.iter().enumerate().map(|(i, c)| (Some(i), map.seconds_at(c.quarters), c.bpm));
    std::iter::once(first).chain(changes).collect()
}

/// Where a point dragged or added at `x` goes, in quarter notes, on the grid
/// when snapping is on.
fn quarters_at(app: &App, x: f32) -> f64 {
    let project = &app.session.project;
    let time = app.view.time(x).max(0.0);
    let time = if app.snap { project.snap(time, app.grid) } else { time };
    project.tempo_map().quarters_at(time)
}

/// The lane: its input, then its picture. `label` is the strip beside it, in
/// the track panel.
pub(super) fn lane(app: &mut App, ui: &mut Ui, rect: Rect, label: Rect) {
    if !rect.is_positive() {
        return;
    }
    let id = Id::unique("tempo-lane");
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let response = response.on_hover_text("Double-click to change the tempo from here. Drag a point; right-click for more.");
    let pointer = response.interact_pointer_pos().or_else(|| response.hover_pos());
    let near = pointer.and_then(|p| nearest(app, rect, p));
    let dragging: Option<Dragging> = ui.data(|d| d.get_temp(id));

    if response.drag_started() {
        if let Some(which) = near {
            app.session.begin(if which.is_some() { "Move tempo change" } else { "Change tempo" });
            ui.data_mut(|d| d.insert_temp(id, Dragging { which, range: range(app) }));
        }
    }
    if let (Some(drag), Some(p)) = (dragging, pointer.filter(|_| response.dragged())) {
        let fine = ui.input(|i| i.modifiers.shift);
        let bpm = bpm_of(rect, drag.range, p.y);
        let bpm = if fine { (bpm * 10.0).round() / 10.0 } else { bpm.round() };
        let project = &mut app.session.project;
        match drag.which {
            None => project.set_tempo(bpm),
            Some(index) => {
                let quarters = quarters_at(app, p.x);
                let moved = app.session.project.move_tempo_change(index, quarters, bpm);
                ui.data_mut(|d| d.insert_temp(id, Dragging { which: moved.map(Some).unwrap_or(drag.which), ..drag }));
            }
        }
    }
    if response.drag_stopped() {
        ui.data_mut(|d| d.remove::<Dragging>(id));
    }
    if response.double_clicked() && near.is_none() {
        if let Some(p) = pointer {
            add_change(app, p.x);
        }
    }
    if let (true, Some(p)) = (response.secondary_clicked(), pointer) {
        ui.data_mut(|d| {
            d.insert_temp(id.with("menu"), near);
            d.insert_temp(id.with("menu at"), p.x);
        });
    }
    let chosen: Option<Which> = ui.data(|d| d.get_temp::<Option<Which>>(id.with("menu"))).flatten();
    controls::context_menu(&response, |ui| match chosen {
        Some(Some(index)) => {
            let gradual = app.session.project.tempo_changes.get(index).is_some_and(|c| c.gradual);
            if controls::menu_line(ui, Some(gradual), GRADUAL, "", true).clicked() {
                app.session.begin("Gradual tempo change");
                app.session.project.set_tempo_gradual(index, !gradual);
                ui.close();
            }
            ui.separator();
            if controls::menu_line(ui, None, "Remove tempo change", "", true).clicked() {
                app.session.begin("Remove tempo change");
                app.session.project.remove_tempo_change(index);
                ui.close();
            }
        }
        _ => {
            let x: f32 = ui.data(|d| d.get_temp(id.with("menu at"))).unwrap_or(rect.left());
            if controls::menu_line(ui, None, "Change tempo from here", "", true).clicked() {
                add_change(app, x);
                ui.close();
            }
            if controls::menu_line(ui, None, "Change time signature from here", "", true).clicked() {
                add_signature(app, app.view.time(x).max(0.0));
                inspector::open(app, inspector::Tab::Song);
                ui.close();
            }
        }
    });

    paint(app, ui, rect, label, near);
}

pub(super) const GRADUAL: &str = "Reach this tempo gradually";

/// A tempo change at `x`, at the tempo it has there.
fn add_change(app: &mut App, x: f32) {
    let quarters = quarters_at(app, x);
    let bpm = app.session.project.tempo_map().bpm_at(app.view.time(x).max(0.0));
    app.session.begin("Add tempo change");
    app.session.project.put_tempo_change(quarters, bpm);
}

/// A tempo change at the edit cursor, and the lane to set it in.
pub(super) fn add_at_cursor(app: &mut App) {
    let map = app.session.project.tempo_map();
    let (quarters, bpm) = (map.quarters_at(app.session.cursor), map.bpm_at(app.session.cursor));
    app.session.begin("Add tempo change");
    app.session.project.put_tempo_change(quarters, bpm);
    app.show_tempo = true;
}

/// A change of time signature on the bar line nearest `seconds`, as it is there
/// until it is set.
pub(super) fn add_signature(app: &mut App, seconds: f64) {
    let project = &app.session.project;
    let bar = project.bar_at(seconds).round().max(0.0);
    if project.signature_changes.iter().any(|c| f64::from(c.bar) == bar) {
        return;
    }
    let signature = project.signature_of_bar(bar);
    app.session.begin("Add time signature change");
    app.session.project.put_signature_change(bar as u32, signature);
}

/// The point within reach of `pointer`, if any.
fn nearest(app: &App, rect: Rect, pointer: Pos2) -> Option<Which> {
    if !rect.expand(2.0).contains(pointer) {
        return None;
    }
    let range = range(app);
    points(app)
        .into_iter()
        .map(|(which, at, bpm)| (which, Pos2::new(app.view.x(at), y_of(rect, range, bpm)).distance(pointer)))
        .filter(|&(_, distance)| distance <= GRAB)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(which, _)| which)
}

fn paint(app: &App, ui: &Ui, rect: Rect, label: Rect, near: Option<Which>) {
    let t = theme::c();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, t.island);
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, t.rail));
    let range = range(app);
    let shown = points(app);
    let dragged = ui.data(|d| d.get_temp::<Dragging>(Id::unique("tempo-lane"))).map(|d| d.which);

    // The tempo: held until the next point, or moving to it.
    let line = Stroke::new(2.0, t.violet);
    for (i, &(_, at, bpm)) in shown.iter().enumerate() {
        let y = y_of(rect, range, bpm);
        let next = shown.get(i + 1).filter(|_| app.session.project.tempo_changes.get(i).is_some_and(|c| c.gradual));
        if let Some(next) = next {
            let to = Pos2::new(app.view.x(next.1), y_of(rect, range, next.2));
            painter.line_segment([Pos2::new(app.view.x(at), y), to], line);
            continue;
        }
        let from = app.view.x(at).max(rect.left());
        let to = shown.get(i + 1).map_or(rect.right(), |next| app.view.x(next.1)).min(rect.right());
        if to > from {
            painter.hline(from..=to, y, line);
        }
        if let Some(next) = shown.get(i + 1) {
            let x = app.view.x(next.1);
            painter.vline(x, y.min(y_of(rect, range, next.2))..=y.max(y_of(rect, range, next.2)), line);
        }
    }
    let mut last_label = f32::NEG_INFINITY;
    for &(which, at, bpm) in &shown {
        let point = Pos2::new(app.view.x(at), y_of(rect, range, bpm));
        if point.x < rect.left() - GRAB || point.x > rect.right() + GRAB {
            continue;
        }
        let active = near == Some(which) || dragged == Some(which);
        painter.circle(point, if active { 6.0 } else { 4.5 }, t.point, Stroke::new(2.0, t.violet));
        if point.x - last_label >= 44.0 {
            last_label = point.x;
            let text = if bpm.fract() == 0.0 { format!("{bpm:.0}") } else { format!("{bpm:.1}") };
            let above = point.y - rect.top() > 18.0;
            let at = Pos2::new(point.x + 8.0, if above { point.y - 4.0 } else { point.y + 4.0 });
            let align = if above { Align2::LEFT_BOTTOM } else { Align2::LEFT_TOP };
            painter.text(at, align, text, theme::regular(11.0), t.dim);
        }
    }

    if label.is_positive() {
        let painter = ui.painter_at(label);
        painter.rect_filled(label, CornerRadius::ZERO, t.island);
        painter.text(Pos2::new(label.left() + 16.0, label.center().y), Align2::LEFT_CENTER, "Tempo", theme::medium(13.0), t.dim);
    }
}

/// Calls `line(time, is_bar, bar)` for the grid lines in view when the tempo
/// or the time signature changes, like `arrange::for_grid_lines` does for one
/// of each.
pub(super) fn grid_lines(app: &App, min_spacing: f64, mut line: impl FnMut(f64, bool, i64)) {
    let project = &app.session.project;
    let view = &app.view;
    let (from, to) = (view.scroll, view.scroll + view.visible_seconds());
    // The shortest beat and bar in view decide how crowded the lines are.
    let (map, meters) = (project.tempo_map(), project.meter_map());
    let inside = map.segments().iter().filter(|s| (from..=to).contains(&s.seconds)).map(|s| s.bpm);
    let fastest = inside.chain([map.bpm_at(from), map.bpm_at(to)]).fold(0.0, f64::max).max(1.0);
    let (first, last) = (map.quarters_at(from), map.quarters_at(to));
    let signatures = meters.meters().iter().filter(|m| (first..=last).contains(&m.quarters)).map(|m| m.signature);
    let signatures: Vec<_> = signatures.chain([meters.at_quarter(first).signature]).collect();
    let least = |of: fn(&ld_core::TimeSignature) -> f64| signatures.iter().map(of).fold(f64::MAX, f64::min);
    let beat = 60.0 / fastest * least(|s| s.quarters_per_beat());
    let bar = 60.0 / fastest * least(|s| s.quarters_per_bar());
    let mut bars_per_line = 1_i64;
    while bar * bars_per_line as f64 * view.zoom < min_spacing && bars_per_line < 1 << 20 {
        bars_per_line *= 2;
    }
    let step = if app.grid == Grid::Bar { 1.0 } else { project.grid_beats(app.grid).max(1.0 / 8.0) };
    let fine = [step, 1.0].into_iter().find(|&c| c < least(|s| s.beats_per_bar()) && c * beat * view.zoom >= min_spacing);
    match fine {
        Some(step) if bars_per_line == 1 => project.grid_lines(from, to, step, line),
        _ => project.bar_lines(from, to, bars_per_line, |time, bar| line(time, true, bar)),
    }
}
