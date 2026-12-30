//! The lane under the piano roll when it shows the sustain pedal, pitch bend, a
//! controller, channel aftertouch or program changes instead of velocity. It
//! works like an automation lane: a click adds a point, a point is dragged to
//! move it, and a right-click deletes it. MIDI holds a value until the next
//! one, so the line goes in steps.

use super::{App, Frame, NoteDrag, controls, snap, theme};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Layout, PointerButton, Pos2, Rect, Sense,
    Shape, Stroke, Ui, UiBuilder, Vec2,
};
use ld_core::Control;
use ld_core::midi::{CHANNEL_PRESSURE, EXPRESSION, KEY_PRESSURE, MOD_WHEEL, PITCH_BEND, PROGRAM, SUSTAIN_PEDAL, sort_controls};
use std::collections::BTreeSet;

/// Space kept free above and below the line, in points.
const PAD: f32 = 5.0;
/// How close the pointer must be to a point to take hold of it.
const GRAB: f32 = 7.0;
const VOLUME: u8 = 7;
const PAN: u8 = 10;
/// The lane a new controller lane starts on: the first one with no name here.
const ANOTHER: u8 = 2;

/// The lanes always offered, with their names, after velocity.
const NAMED: [(u8, &str, &str); 8] = [
    (SUSTAIN_PEDAL, "Sustain pedal", "Pedal"),
    (PITCH_BEND, "Pitch bend", "Bend"),
    (MOD_WHEEL, "Mod wheel", "Mod"),
    (EXPRESSION, "Expression", "Expr."),
    (VOLUME, "Volume", "Volume"),
    (PAN, "Pan", "Pan"),
    (CHANNEL_PRESSURE, "Aftertouch", "Touch"),
    (PROGRAM, "Program change", "Program"),
];

fn name(number: u8) -> String {
    NAMED.iter().find(|n| n.0 == number).map_or_else(|| format!("Controller {number}"), |n| n.1.to_string())
}

fn short_name(number: u8) -> String {
    NAMED.iter().find(|n| n.0 == number).map_or_else(|| format!("CC {number}"), |n| n.2.to_string())
}

fn top(number: u8) -> u16 {
    if number == PITCH_BEND { 16383 } else { 127 }
}

fn fraction(number: u8, value: u16) -> f32 {
    f32::from(value) / f32::from(top(number))
}

/// The value at a height in the lane. The pedal is either down or up.
fn value_at(number: u8, fraction: f32) -> u16 {
    match number {
        SUSTAIN_PEDAL if fraction >= 0.5 => 127,
        SUSTAIN_PEDAL => 0,
        _ => (fraction.clamp(0.0, 1.0) * f32::from(top(number))).round() as u16,
    }
}

/// A value in words.
fn describe(number: u8, value: u16) -> String {
    match number {
        SUSTAIN_PEDAL if value >= 64 => "Down".to_string(),
        SUSTAIN_PEDAL => "Up".to_string(),
        PITCH_BEND if value == ld_core::midi::BEND_CENTRE => "Centre".to_string(),
        PITCH_BEND => format!("{:+.0}%", (f32::from(value) - 8192.0) / 8192.0 * 100.0),
        PROGRAM => format!("Program {}", value + 1),
        _ => value.to_string(),
    }
}

pub(super) fn y_of(lane: Rect, fraction: f32) -> f32 {
    lane.bottom() - PAD - fraction * (lane.height() - 2.0 * PAD)
}

fn fraction_of(lane: Rect, y: f32) -> f32 {
    ((lane.bottom() - PAD - y) / (lane.height() - 2.0 * PAD).max(1.0)).clamp(0.0, 1.0)
}

/// The row above the lane: what it shows, and a button to clear it.
pub(super) fn bar(app: &mut App, ui: &mut Ui, rect: Rect) {
    let Some(piano) = &app.piano else { return };
    let Some(clip) = app.session.project.clip(piano.clip) else { return };
    let shown = piano.lane;
    let used: BTreeSet<u8> = clip.controls.iter().map(|c| c.number).filter(|&n| n != KEY_PRESSURE).collect();
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)).id_salt("piano-lane-bar"));
    child.spacing_mut().item_spacing.x = 8.0;
    let mut choice: Option<Option<u8>> = None;
    let shown_name = shown.map_or_else(|| "Velocity".to_string(), name);
    controls::combo("piano-lane").selected_text(shown_name).width(170.0).show_ui(&mut child, |ui| {
        let others = used.iter().copied().filter(|n| !NAMED.iter().any(|named| named.0 == *n));
        let lanes = std::iter::once(None).chain(NAMED.iter().map(|n| Some(n.0))).chain(others.map(Some));
        for lane in lanes {
            let label = match lane {
                None => "Velocity".to_string(),
                Some(n) if used.contains(&n) => format!("{}  (used)", name(n)),
                Some(n) => name(n),
            };
            if ui.selectable_label(shown == lane, label).clicked() {
                choice = Some(lane);
            }
        }
        let other = shown.filter(|n| *n < 120 && !NAMED.iter().any(|named| named.0 == *n));
        if ui.selectable_label(other.is_some(), "Another controller").clicked() {
            choice = Some(Some(other.unwrap_or(ANOTHER)));
        }
    });
    // A controller without a name of its own is picked by its number.
    if let Some(number) = shown.filter(|n| *n < 120 && !NAMED.iter().any(|named| named.0 == *n)) {
        controls::name(&mut child, "Number");
        let mut picked = number;
        if child.add(egui::DragValue::new(&mut picked).range(0..=119).speed(0.2)).changed() {
            choice = Some(Some(picked));
        }
    }
    let has_points = shown.is_some_and(|n| used.contains(&n));
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let clear = ui
            .add_enabled(has_points, controls::Btn::quiet("Clear lane"))
            .on_hover_text("Delete every point in this lane. The notes stay.");
        if clear.clicked() {
            clear_lane(app);
        }
    });
    if let (Some(choice), Some(piano)) = (choice, &mut app.piano) {
        piano.lane = choice;
        piano.drag = None;
    }
}

/// Deletes the points of the lane that is shown.
fn clear_lane(app: &mut App) {
    let Some((id, Some(number))) = app.piano.as_ref().map(|p| (p.clip, p.lane)) else { return };
    let Some(clip) = app.session.project.clip(id) else { return };
    let kept: Vec<Control> = clip.controls.iter().copied().filter(|c| c.number != number).collect();
    app.session.begin("Clear lane");
    app.session.project.set_controls(id, kept);
}

/// The points of `number` in the item, as indexes into its controls with
/// where they are drawn.
fn points(app: &App, frame: &Frame, lane: Rect, number: u8) -> Vec<(usize, Pos2)> {
    let Some(clip) = app.piano.as_ref().and_then(|p| app.session.project.clip(p.clip)) else { return Vec::new() };
    clip.controls
        .iter()
        .enumerate()
        .filter(|(_, c)| c.number == number)
        .map(|(i, c)| (i, Pos2::new(frame.x(c.time), y_of(lane, fraction(number, c.value)))))
        .collect()
}

fn point_at(app: &App, frame: &Frame, lane: Rect, number: u8, pointer: Pos2) -> Option<usize> {
    points(app, frame, lane, number)
        .into_iter()
        .map(|(i, p)| (i, p.distance(pointer)))
        .filter(|(_, d)| *d <= GRAB)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Puts `control` in the item's controls at `index`, or adds it, and keeps
/// them in order. Gives where it ended up.
fn place(app: &mut App, index: Option<usize>, control: Control) -> Option<usize> {
    let id = app.piano.as_ref()?.clip;
    let clip = app.session.project.clip_mut(id)?;
    let control = control.sanitized()?;
    match index {
        Some(i) => *clip.controls.get_mut(i)? = control,
        None => clip.controls.push(control),
    }
    sort_controls(&mut clip.controls);
    clip.controls.iter().rposition(|c| *c == control)
}

/// The control under `pointer`: at a time on the grid unless `free`.
fn control_at(app: &App, frame: &Frame, lane: Rect, number: u8, pointer: Pos2, free: bool) -> Option<Control> {
    let piano = app.piano.as_ref()?;
    let time = snap(app, piano, frame.time(pointer.x), free, false).max(0.0);
    Some(Control { time, number, value: value_at(number, fraction_of(lane, pointer.y)) })
}

pub(super) fn input(app: &mut App, ui: &mut Ui, frame: &Frame, lane: Rect, number: u8) {
    let response = ui.interact(lane, Id::unique("piano-lane"), Sense::click_and_drag());
    let free = ui.input(|i| i.modifiers.shift);
    let dragging = app.piano.as_ref().is_some_and(|p| matches!(p.drag, Some(NoteDrag::Point { .. })));
    if !dragging {
        if let Some(p) = response.hover_pos() {
            let on_point = point_at(app, frame, lane, number, p).is_some();
            ui.ctx().set_cursor_icon(if on_point { CursorIcon::Grab } else { CursorIcon::Crosshair });
        }
    }

    if response.drag_started_by(PointerButton::Primary) {
        if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
            let index = match point_at(app, frame, lane, number, origin) {
                Some(index) => {
                    app.session.begin("Move controller point");
                    Some(index)
                }
                None => {
                    app.session.begin("Add controller point");
                    control_at(app, frame, lane, number, origin, free).and_then(|c| place(app, None, c))
                }
            };
            if let (Some(index), Some(piano)) = (index, &mut app.piano) {
                piano.drag = Some(NoteDrag::Point { index });
            }
        }
    }
    let held = app.piano.as_ref().and_then(|p| match p.drag {
        Some(NoteDrag::Point { index }) => Some(index),
        _ => None,
    });
    if let (Some(index), Some(p)) = (held, response.interact_pointer_pos().filter(|_| response.dragged())) {
        if let Some(mut control) = control_at(app, frame, lane, number, p, free) {
            // It stays between its neighbours in the lane.
            let clip = app.piano.as_ref().and_then(|piano| app.session.project.clip(piano.clip));
            if let Some(clip) = clip {
                let same = |c: &&Control| c.number == number;
                let before = clip.controls[..index.min(clip.controls.len())].iter().filter(same).last().map(|c| c.time);
                let after = clip.controls.iter().skip(index + 1).find(same).map(|c| c.time);
                control.time = control.time.clamp(before.unwrap_or(0.0), after.unwrap_or(f64::MAX).max(before.unwrap_or(0.0)));
            }
            let moved = place(app, Some(index), control);
            if let (Some(index), Some(piano)) = (moved, &mut app.piano) {
                piano.drag = Some(NoteDrag::Point { index });
            }
        }
    }
    if response.drag_stopped() {
        if let Some(piano) = &mut app.piano {
            if matches!(piano.drag, Some(NoteDrag::Point { .. })) {
                piano.drag = None;
            }
        }
    }

    if response.clicked() {
        if let Some(p) = response.interact_pointer_pos() {
            if point_at(app, frame, lane, number, p).is_none() {
                if let Some(control) = control_at(app, frame, lane, number, p, free) {
                    app.session.begin("Add controller point");
                    place(app, None, control);
                }
            }
        }
    }
    if response.secondary_clicked() {
        let found = response.interact_pointer_pos().and_then(|p| point_at(app, frame, lane, number, p));
        let id = app.piano.as_ref().map(|p| p.clip);
        if let (Some(index), Some(id)) = (found, id) {
            app.session.begin("Delete controller point");
            if let Some(clip) = app.session.project.clip_mut(id) {
                clip.controls.remove(index);
            }
        }
    }
}

pub(super) fn paint(app: &App, ui: &Ui, frame: &Frame, lane: Rect, number: u8) {
    let Some(piano) = &app.piano else { return };
    let Some(clip) = app.session.project.clip(piano.clip) else { return };
    let t = theme::c();
    ui.painter().rect_filled(lane, CornerRadius::same(10), t.key_row_black);
    ui.painter().text(Pos2::new(lane.left() - 6.0, lane.center().y), Align2::RIGHT_CENTER, short_name(number), theme::regular(10.0), t.dim);
    let painter = ui.painter_at(lane);
    // Outside the item is darker, as above.
    let shade = Color32::from_black_alpha(if t.dark { 110 } else { 28 });
    let (start_x, end_x) = (frame.x(clip.offset), frame.x(clip.offset + clip.length));
    painter.rect_filled(Rect::from_min_max(lane.min, Pos2::new(start_x, lane.bottom())), CornerRadius::ZERO, shade);
    painter.rect_filled(Rect::from_min_max(Pos2::new(end_x, lane.top()), lane.max), CornerRadius::ZERO, shade);
    if number == PITCH_BEND {
        painter.hline(lane.x_range(), y_of(lane, 0.5), Stroke::new(1.0, t.roll_beat));
    }
    let color = app
        .session
        .project
        .locate_clip(clip.id)
        .map(|(track, _)| theme::color(app.session.project.tracks[track].color))
        .unwrap_or(t.violet);

    let values: Vec<(f64, u16)> = clip.controls.iter().filter(|c| c.number == number).map(|c| (c.time, c.value)).collect();
    let rest = Control::rest(number);
    if values.is_empty() {
        if let Some(rest) = rest {
            painter.hline(lane.x_range(), y_of(lane, fraction(number, rest)), Stroke::new(1.0, theme::mix(t.raised_hover, color, 0.5)));
        }
        painter.text(Pos2::new(lane.left() + 12.0, lane.top() + 7.0), Align2::LEFT_TOP, "Click to add a point", FontId::proportional(11.0), t.dim);
        return;
    }

    // Steps: each value holds until the next.
    let first = rest.unwrap_or(values[0].1);
    let mut line = vec![Pos2::new(lane.left(), y_of(lane, fraction(number, first)))];
    for &(time, value) in &values {
        let x = frame.x(time).clamp(lane.left(), lane.right());
        let last = line.last().map_or(0.0, |p| p.y);
        line.push(Pos2::new(x, last));
        line.push(Pos2::new(x, y_of(lane, fraction(number, value))));
    }
    let last = line.last().map_or(lane.bottom(), |p| p.y);
    line.push(Pos2::new(lane.right(), last));
    let tint = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34);
    for pair in line.windows(2).filter(|w| w[1].x > w[0].x) {
        let step = Rect::from_min_max(Pos2::new(pair[0].x, pair[0].y), Pos2::new(pair[1].x, lane.bottom()));
        painter.add(Shape::rect_filled(step, CornerRadius::ZERO, tint));
    }
    painter.add(Shape::line(line, Stroke::new(2.0, color)));

    // The points, past the lane's edges so that one at its very start shows whole.
    let painter = ui.painter_at(lane.expand(GRAB));
    let dragged = match piano.drag {
        Some(NoteDrag::Point { index }) => Some(index),
        _ => None,
    };
    let hovered = ui.ctx().pointer_hover_pos().filter(|p| lane.contains(*p));
    for (index, at) in points(app, frame, lane, number) {
        if at.x < lane.left() - 0.5 || at.x > lane.right() + 0.5 {
            continue;
        }
        let active = dragged == Some(index) || hovered.is_some_and(|p| p.distance(at) <= GRAB);
        painter.circle(at, if active { 6.0 } else { 4.5 }, t.point, Stroke::new(2.0, color));
        if active {
            let words = describe(number, clip.controls[index].value);
            let above = at.y - lane.top() > 16.0;
            let label = at + Vec2::new(8.0, if above { -14.0 } else { 4.0 });
            painter.text(label, Align2::LEFT_TOP, words, FontId::proportional(11.0), t.text);
        }
    }

    let playhead = clip.offset + (app.position() - clip.start);
    let x = frame.x(playhead);
    if lane.x_range().contains(x) {
        painter.vline(x, lane.y_range(), Stroke::new(2.0, t.playhead));
    }
}
