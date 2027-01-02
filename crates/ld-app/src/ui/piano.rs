//! The piano roll: a window for drawing and editing a MIDI item's notes, with
//! a lane below for how hard each note is played, or for the sustain pedal,
//! pitch bend or a controller (see `lane`).

mod lane;

use super::controls;
use super::{App, theme};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Event, Id, Key, Modifiers, MouseWheelUnit, PointerButton,
    Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use ld_core::midi::sort_notes;
use ld_core::{ClipId, Note, note_name};
use std::collections::BTreeSet;

/// Height of one note row, in points.
const ROW: f32 = 11.0;
const KEYS_WIDTH: f32 = 46.0;
const VELOCITY_HEIGHT: f32 = 70.0;
/// The row above the lower lane that says what it shows.
const LANE_BAR: f32 = 30.0;
/// How close to a note's right end the pointer must be to lengthen it.
const GRAB: f32 = 5.0;
const MIN_ZOOM: f64 = 10.0;
const MAX_ZOOM: f64 = 4000.0;
/// Grid steps that can be chosen, in beats, and their names.
const GRIDS: &[(f64, &str)] = &[(1.0, "1/4"), (0.5, "1/8"), (0.25, "1/16"), (0.125, "1/32"), (1.0 / 3.0, "1/8 triplet")];
const NEW_VELOCITY: u8 = 100;

pub(super) struct PianoRoll {
    pub clip: ClipId,
    /// Indexes into the item's notes.
    pub selected: BTreeSet<usize>,
    /// Points per second; 0 until the window first knows its width.
    zoom: f64,
    /// The item time at the left edge, in seconds.
    scroll: f64,
    /// Points scrolled down from the top note.
    top: f32,
    /// The grid step, in beats.
    grid: f64,
    snap: bool,
    /// Length of the next note drawn, in seconds; 0 means one grid step.
    length: f64,
    velocity: u8,
    /// What the lower lane shows: a control number, or `None` for velocity.
    lane: Option<u8>,
    drag: Option<NoteDrag>,
    /// Whether keys like Delete and Ctrl+C go here rather than to the timeline:
    /// true after a click inside the window.
    pub active: bool,
    /// Where the notes and the velocity lane were last drawn.
    layout: Option<(Frame, Rect)>,
}

#[derive(Clone)]
enum NoteDrag {
    /// Moving notes: where the pointer began, and the notes as they were.
    Move { origin: Pos2, from: Vec<(usize, Note)>, anchor: Note },
    /// Lengthening notes by their right ends.
    Resize { origin: f32, from: Vec<(usize, Note)>, anchor: Note },
    /// Selecting the notes inside a box, adding to those `kept`.
    Select { origin: Pos2, kept: BTreeSet<usize> },
    /// Setting how hard notes are played.
    Velocity { notes: Vec<usize> },
    /// Moving a point in the lower lane, by its place in the item's controls.
    Point { index: usize },
}

impl PianoRoll {
    pub(super) fn new(clip: ClipId) -> Self {
        PianoRoll {
            clip,
            selected: BTreeSet::new(),
            zoom: 0.0,
            scroll: 0.0,
            // Middle C in the lower half.
            top: (127.0 - 79.0) * ROW,
            grid: 0.25,
            snap: true,
            length: 0.0,
            velocity: NEW_VELOCITY,
            lane: None,
            drag: None,
            active: true,
            layout: None,
        }
    }

    /// Where a note at `time` (item time) and `pitch` was drawn, at the
    /// middle of its row.
    #[cfg(test)]
    pub(super) fn point(&self, time: f64, pitch: u8) -> Pos2 {
        let (frame, _) = self.layout.as_ref().expect("drawn");
        Pos2::new(frame.x(time), frame.y(pitch) + ROW / 2.0)
    }

    /// A point in the velocity lane at `time`, `fraction` of the way up.
    #[cfg(test)]
    pub(super) fn velocity_point(&self, time: f64, fraction: f32) -> Pos2 {
        let (frame, lane) = self.layout.as_ref().expect("drawn");
        Pos2::new(frame.x(time) + 1.0, lane.bottom() - (lane.height() - 4.0) * fraction)
    }

    /// A point in a controller's lane at `time`, `fraction` of the way up.
    #[cfg(test)]
    pub(super) fn lane_point(&self, time: f64, fraction: f32) -> Pos2 {
        let (frame, lane) = self.layout.as_ref().expect("drawn");
        Pos2::new(frame.x(time), lane::y_of(*lane, fraction))
    }
}

/// Grid and key geometry for one frame.
#[derive(Clone)]
struct Frame {
    grid: Rect,
    zoom: f64,
    scroll: f64,
    top: f32,
}

impl Frame {
    fn x(&self, time: f64) -> f32 {
        self.grid.left() + ((time - self.scroll) * self.zoom) as f32
    }
    fn time(&self, x: f32) -> f64 {
        self.scroll + f64::from(x - self.grid.left()) / self.zoom
    }
    fn y(&self, pitch: u8) -> f32 {
        self.grid.top() - self.top + f32::from(127 - pitch.min(127)) * ROW
    }
    fn pitch(&self, y: f32) -> u8 {
        let row = ((y - self.grid.top() + self.top) / ROW).floor();
        (127.0 - row).clamp(0.0, 127.0) as u8
    }
    fn note_rect(&self, note: &Note) -> Rect {
        let y = self.y(note.pitch);
        Rect::from_min_max(
            Pos2::new(self.x(note.start), y + 1.0),
            Pos2::new(self.x(note.end()).max(self.x(note.start) + 3.0), y + ROW - 1.0),
        )
    }
}

fn is_black(pitch: u8) -> bool {
    matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)
}

/// Opens the piano roll on a MIDI item.
pub(super) fn open(app: &mut App, clip: ClipId) {
    if app.session.project.clip(clip).is_some_and(|c| c.is_midi()) {
        app.piano = Some(PianoRoll::new(clip));
    }
}

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    let Some(piano) = &app.piano else { return };
    let Some(clip) = app.session.project.clip(piano.clip).filter(|c| c.is_midi()) else {
        app.piano = None;
        return;
    };
    let title = format!("Piano roll: {}", clip.name);
    let mut open = true;
    let response = controls::window(&title)
        .id(Id::unique("piano-roll"))
        .resizable(true)
        .default_size([820.0, 480.0])
        .min_size([360.0, 240.0])
        .default_pos([160.0, 140.0])
        .show(ctx, |ui| {
            controls::title(ui, &title, ui.available_width(), &mut open);
            contents(app, ui);
        });
    if !open {
        app.piano = None;
        return;
    }
    // A click inside the window sends keys here; one outside sends them back.
    if let (Some(response), Some(piano)) = (response, &mut app.piano) {
        let rect = response.response.rect;
        if let Some(press) = ctx.input(|i| if i.pointer.any_pressed() { i.pointer.press_origin() } else { None }) {
            piano.active = rect.contains(press);
        }
    }
}

fn contents(app: &mut App, ui: &mut Ui) {
    toolbar(app, ui);
    ui.add_space(8.0);
    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, Sense::hover());
    let Some(piano) = &mut app.piano else { return };
    let Some(clip) = app.session.project.clip(piano.clip) else { return };
    let (offset, length) = (clip.offset, clip.source_length());

    let notes_area = Rect::from_min_max(area.min, Pos2::new(area.right(), area.bottom() - VELOCITY_HEIGHT - LANE_BAR - 10.0));
    let keys = Rect::from_min_max(notes_area.min, Pos2::new(notes_area.left() + KEYS_WIDTH, notes_area.bottom()));
    let grid = Rect::from_min_max(Pos2::new(keys.right(), notes_area.top()), notes_area.max);
    let bar = Rect::from_min_max(Pos2::new(grid.left(), notes_area.bottom() + 6.0), Pos2::new(area.right(), notes_area.bottom() + 6.0 + LANE_BAR));
    let velocity = Rect::from_min_max(Pos2::new(grid.left(), bar.bottom() + 4.0), area.max);
    if piano.zoom == 0.0 {
        piano.zoom = (f64::from(grid.width()) / length.max(0.1)).clamp(MIN_ZOOM, MAX_ZOOM);
        piano.scroll = offset;
    }
    wheel(piano, ui, grid.union(keys).union(velocity), grid);
    let most = (128.0 * ROW - grid.height()).max(0.0);
    piano.top = piano.top.clamp(0.0, most);
    let frame = Frame { grid, zoom: piano.zoom, scroll: piano.scroll, top: piano.top };
    piano.layout = Some((frame.clone(), velocity));

    let shown = piano.lane;
    paint_keys(ui, &frame, keys);
    notes_input(app, ui, &frame);
    lane::bar(app, ui, bar);
    match shown {
        None => velocity_input(app, ui, &frame, velocity),
        Some(number) => lane::input(app, ui, &frame, velocity, number),
    }
    paint_grid(app, ui, &frame);
    match shown {
        None => paint_velocity(app, ui, &frame, velocity),
        Some(number) => lane::paint(app, ui, &frame, velocity, number),
    }
    // Rounded like everything else, with the window showing at the corners.
    let edge = Stroke::new(6.0, theme::c().window);
    ui.painter().rect_stroke(notes_area, CornerRadius::same(12), edge, StrokeKind::Outside);
}

fn toolbar(app: &mut App, ui: &mut Ui) {
    // A step of the grid where the item starts.
    let new_length = app.piano.as_ref().map_or(0.0, |p| {
        let offset = app.session.project.clip(p.clip).map_or(0.0, |c| c.offset);
        step_at(app, p, offset)
    });
    let Some(piano) = &mut app.piano else { return };
    let Some(clip) = app.session.project.clip(piano.clip) else { return };
    let chosen: Vec<usize> = piano.selected.iter().copied().filter(|&i| i < clip.notes.len()).collect();
    let mut velocity = chosen.first().map_or(piano.velocity, |&i| clip.notes[i].velocity);
    let mut changed_velocity = false;
    let mut started = false;
    let mut remove = false;
    ui.horizontal(|ui| {
        controls::name(ui, "Grid");
        let name = GRIDS.iter().find(|g| g.0 == piano.grid).map_or("", |g| g.1);
        controls::combo("piano-grid").selected_text(name).width(90.0).show_ui(ui, |ui| {
            for &(beats, name) in GRIDS {
                if ui.selectable_label(piano.grid == beats, name).clicked() {
                    piano.grid = beats;
                    piano.length = 0.0;
                }
            }
        });
        controls::check(ui, &mut piano.snap, "Snap").on_hover_text("Hold Shift while dragging to place freely");
        ui.add_space(12.0);
        controls::name(
            ui,
            &match chosen.len() {
                0 => "New notes' velocity".to_string(),
                1 => "Velocity (1 note)".to_string(),
                n => format!("Velocity ({n} notes)"),
            },
        );
        let response = ui.add(egui::DragValue::new(&mut velocity).range(1..=127).speed(0.5));
        started = response.drag_started() || response.gained_focus();
        changed_velocity = response.changed();
        ui.add_space(12.0);
        let length = if piano.length > 0.0 { piano.length } else { new_length };
        ui.label(egui::RichText::new(format!("New note length {:.0} ms", length * 1000.0)).color(theme::c().dim));
        if !clip.controls.is_empty() {
            ui.add_space(12.0);
            remove = ui
                .button("Remove pedal and bend")
                .on_hover_text("This item's sustain pedal, pitch bend, controllers, aftertouch and program changes")
                .clicked();
        }
    });
    if remove {
        remove_controls(app);
        return;
    }
    if changed_velocity {
        if chosen.is_empty() {
            piano.velocity = velocity;
        } else {
            let id = piano.clip;
            if started {
                app.session.begin("Note velocity");
            }
            if let Some(clip) = app.session.project.clip_mut(id) {
                for &i in &chosen {
                    clip.notes[i].velocity = velocity.clamp(1, 127);
                }
            }
        }
    }
}

/// Takes the sustain pedal, pitch bend and controllers off the item in the
/// piano roll.
pub(super) fn remove_controls(app: &mut App) {
    let Some(id) = app.piano.as_ref().map(|p| p.clip) else { return };
    app.session.begin("Remove pedal and bend");
    app.session.project.set_controls(id, Vec::new());
}

fn wheel(piano: &mut PianoRoll, ui: &Ui, area: Rect, grid: Rect) {
    let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) else { return };
    let covered = ui.ctx().layer_id_at(pointer).is_some_and(|layer| layer != ui.layer_id());
    if !area.contains(pointer) || covered {
        return;
    }
    let events = ui.input(|i| i.events.clone());
    for event in events {
        let Event::MouseWheel { unit, delta, modifiers, .. } = event else { continue };
        let delta = match unit {
            MouseWheelUnit::Point => delta,
            MouseWheelUnit::Line => delta * 40.0,
            MouseWheelUnit::Page => delta * 300.0,
        };
        let amount = if delta.y != 0.0 { delta.y } else { delta.x };
        if modifiers.command {
            // Zooms in time around the pointer.
            let x = pointer.x.max(grid.left());
            let at = piano.scroll + f64::from(x - grid.left()) / piano.zoom;
            piano.zoom = (piano.zoom * f64::from(amount * 0.004).exp()).clamp(MIN_ZOOM, MAX_ZOOM);
            piano.scroll = at - f64::from(x - grid.left()) / piano.zoom;
        } else if modifiers.shift || modifiers.alt || delta.x.abs() > delta.y.abs() {
            piano.scroll -= f64::from(amount) / piano.zoom;
        } else {
            piano.top -= delta.y;
        }
    }
    piano.scroll = piano.scroll.max(0.0);
}

/// The step notes snap to, in seconds, and where the grid begins in item time,
/// so that it lines up with the timeline's beats.
fn step(app: &App, piano: &PianoRoll) -> (f64, f64) {
    let tempo = app.session.project.tempo_bpm.max(1.0);
    let step = piano.grid * 60.0 / tempo;
    let origin = app.session.project.clip(piano.clip).map_or(0.0, |c| c.offset - c.start);
    (step, origin)
}

/// `time` in item time on the grid: rounded to the nearest line, or down to
/// the line before it.
fn snap(app: &App, piano: &PianoRoll, time: f64, free: bool, down: bool) -> f64 {
    if !piano.snap || free {
        return time;
    }
    let (step, origin) = step(app, piano);
    if let Some(clip) = timed_otherwise(app, piano) {
        // In quarter notes on the timeline, through the tempo changes and the
        // item's speed.
        return clip.source_time(app.session.project.snap_quarters(clip.timeline_time(time), piano.grid, down));
    }
    let steps = (time - origin) / step;
    origin + if down { steps.floor() } else { steps.round() } * step
}

/// How long one step of the grid lasts from `time` in item time.
fn step_at(app: &App, piano: &PianoRoll, time: f64) -> f64 {
    let (step, _) = step(app, piano);
    let Some(clip) = timed_otherwise(app, piano) else { return step };
    let map = app.session.project.tempo_map();
    let from = clip.timeline_time(time).max(0.0);
    (map.seconds_at(map.quarters_at(from) + piano.grid) - from) * clip.speed
}

/// The item, if its time does not run with the timeline's steady beats: the
/// tempo or the time signature changes, or the item plays faster or slower.
fn timed_otherwise<'a>(app: &'a App, piano: &PianoRoll) -> Option<&'a ld_core::Clip> {
    let clip = app.session.project.clip(piano.clip)?;
    (app.session.project.has_uneven_beats() || clip.speed != 1.0).then_some(clip)
}

fn notes(app: &App) -> Vec<Note> {
    app.piano
        .as_ref()
        .and_then(|p| app.session.project.clip(p.clip))
        .map(|c| c.notes.clone())
        .unwrap_or_default()
}

/// The note under `pointer`, the topmost if they overlap, and whether the
/// pointer is at its right end.
fn note_at(frame: &Frame, notes: &[Note], pointer: Pos2) -> Option<(usize, bool)> {
    notes.iter().enumerate().rev().find_map(|(i, n)| {
        let rect = frame.note_rect(n);
        let grab = rect.width() >= GRAB * 2.0 && pointer.x >= rect.right() - GRAB;
        rect.expand2(Vec2::new(2.0, 0.0)).contains(pointer).then_some((i, grab))
    })
}

/// Writes notes while a drag is under way. They are put in order when it ends.
fn write_notes(app: &mut App, changes: impl IntoIterator<Item = (usize, Note)>) {
    let Some(id) = app.piano.as_ref().map(|p| p.clip) else { return };
    if let Some(clip) = app.session.project.clip_mut(id) {
        for (i, note) in changes {
            if let (Some(slot), Some(note)) = (clip.notes.get_mut(i), note.sanitized()) {
                *slot = note;
            }
        }
    }
}

/// Puts the item's notes in order, keeping the same notes selected.
fn tidy(app: &mut App) {
    let Some(piano) = &mut app.piano else { return };
    let Some(clip) = app.session.project.clip_mut(piano.clip) else { return };
    let chosen: Vec<Note> = piano.selected.iter().filter_map(|&i| clip.notes.get(i).copied()).collect();
    sort_notes(&mut clip.notes);
    piano.selected = find(&clip.notes, &chosen);
}

/// Where `wanted` are in `notes`, each found once.
fn find(notes: &[Note], wanted: &[Note]) -> BTreeSet<usize> {
    let mut found = BTreeSet::new();
    for w in wanted {
        if let Some(i) = (0..notes.len()).find(|i| !found.contains(i) && notes[*i] == *w) {
            found.insert(i);
        }
    }
    found
}

fn notes_input(app: &mut App, ui: &mut Ui, frame: &Frame) {
    let response = ui.interact(frame.grid, Id::unique("piano-notes"), Sense::click_and_drag());
    let modifiers = ui.input(|i| i.modifiers);
    let notes = notes(app);
    let Some(piano) = &app.piano else { return };
    let id = piano.clip;

    if piano.drag.is_none() {
        if let Some(p) = response.hover_pos() {
            match note_at(frame, &notes, p) {
                Some((_, true)) => ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal),
                Some((_, false)) => ui.ctx().set_cursor_icon(CursorIcon::Grab),
                None => {}
            }
        }
    }
    if let Some(p) = response.hover_pos() {
        response.clone().on_hover_text_at_pointer(note_name(frame.pitch(p.y)));
    }

    if response.drag_started_by(PointerButton::Primary) {
        if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
            start_drag(app, frame, &notes, origin, modifiers);
        }
    }
    if response.dragged() {
        if let Some(p) = response.interact_pointer_pos() {
            update_drag(app, frame, &notes, p, modifiers.shift);
        }
    }
    if response.drag_stopped() {
        if let Some(piano) = &mut app.piano {
            if let Some(NoteDrag::Resize { .. }) = piano.drag {
                // The next note drawn is as long as this one became.
                if let Some(&i) = piano.selected.iter().next() {
                    piano.length = notes.get(i).map_or(0.0, |n| n.length);
                }
            }
            piano.drag = None;
        }
        tidy(app);
    }

    if response.clicked() {
        if let Some(p) = response.interact_pointer_pos() {
            match note_at(frame, &notes, p) {
                Some((i, _)) => {
                    let Some(piano) = &mut app.piano else { return };
                    if modifiers.command {
                        if !piano.selected.remove(&i) {
                            piano.selected.insert(i);
                        }
                    } else {
                        piano.selected = BTreeSet::from([i]);
                    }
                }
                None => add_note(app, frame, p, modifiers.shift),
            }
        }
    }
    if response.secondary_clicked() {
        if let Some((i, _)) = response.interact_pointer_pos().and_then(|p| note_at(frame, &notes, p)) {
            app.session.begin("Delete note");
            if let Some(clip) = app.session.project.clip_mut(id) {
                clip.notes.remove(i);
            }
            if let Some(piano) = &mut app.piano {
                piano.selected = piano.selected.iter().filter(|&&s| s != i).map(|&s| if s > i { s - 1 } else { s }).collect();
            }
        }
    }
}

fn add_note(app: &mut App, frame: &Frame, p: Pos2, free: bool) {
    let Some(piano) = &app.piano else { return };
    let start = snap(app, piano, frame.time(p.x), free, true).max(0.0);
    let length = if piano.length > 0.0 { piano.length } else { step_at(app, piano, start) };
    let note = Note { pitch: frame.pitch(p.y), velocity: piano.velocity, start, length };
    let id = piano.clip;
    app.session.begin("Add note");
    if let Some(clip) = app.session.project.clip_mut(id) {
        clip.notes.push(note);
        sort_notes(&mut clip.notes);
        let at = find(&clip.notes, &[note]);
        if let Some(piano) = &mut app.piano {
            piano.selected = at;
        }
    }
}

fn start_drag(app: &mut App, frame: &Frame, notes: &[Note], origin: Pos2, modifiers: Modifiers) {
    let Some(piano) = &mut app.piano else { return };
    match note_at(frame, notes, origin) {
        Some((i, resize)) => {
            if !piano.selected.contains(&i) {
                if modifiers.command {
                    piano.selected.insert(i);
                } else {
                    piano.selected = BTreeSet::from([i]);
                }
            }
            let from: Vec<(usize, Note)> =
                piano.selected.iter().filter_map(|&s| notes.get(s).map(|n| (s, *n))).collect();
            let anchor = notes[i];
            piano.drag = Some(if resize {
                NoteDrag::Resize { origin: origin.x, from, anchor }
            } else {
                NoteDrag::Move { origin, from, anchor }
            });
            app.session.begin(if resize { "Lengthen notes" } else { "Move notes" });
        }
        None => {
            let kept = if modifiers.command { piano.selected.clone() } else { BTreeSet::new() };
            piano.drag = Some(NoteDrag::Select { origin, kept });
        }
    }
}

fn update_drag(app: &mut App, frame: &Frame, notes: &[Note], p: Pos2, free: bool) {
    let Some(piano) = &app.piano else { return };
    let Some(drag) = piano.drag.clone() else { return };
    match drag {
        NoteDrag::Move { origin, from, anchor } => {
            // The grabbed note lands on the grid; the others keep their places around it.
            let moved = anchor.start + f64::from(p.x - origin.x) / frame.zoom;
            let earliest = from.iter().map(|(_, n)| n.start).fold(f64::MAX, f64::min);
            let shift = (snap(app, piano, moved, free, false) - anchor.start).max(-earliest);
            let rows = ((origin.y - p.y) / ROW).round() as i32;
            let low = from.iter().map(|(_, n)| i32::from(n.pitch)).min().unwrap_or(0);
            let high = from.iter().map(|(_, n)| i32::from(n.pitch)).max().unwrap_or(127);
            let rows = rows.clamp(-low, 127 - high);
            let changes: Vec<(usize, Note)> = from
                .iter()
                .map(|&(i, n)| (i, Note { start: n.start + shift, pitch: (i32::from(n.pitch) + rows) as u8, ..n }))
                .collect();
            write_notes(app, changes);
        }
        NoteDrag::Resize { origin, from, anchor } => {
            let end = anchor.end() + f64::from(p.x - origin) / frame.zoom;
            let step = step_at(app, piano, anchor.start);
            let snapped = snap(app, piano, end, free, false);
            let least = if piano.snap && !free { step } else { ld_core::midi::MIN_NOTE_LENGTH };
            let change = snapped - anchor.end();
            let changes: Vec<(usize, Note)> =
                from.iter().map(|&(i, n)| (i, Note { length: (n.length + change).max(least.min(n.length)), ..n })).collect();
            write_notes(app, changes);
        }
        NoteDrag::Select { origin, kept } => {
            let area = Rect::from_two_pos(origin, p);
            let mut chosen = kept;
            chosen.extend(notes.iter().enumerate().filter(|(_, n)| frame.note_rect(n).intersects(area)).map(|(i, _)| i));
            if let Some(piano) = &mut app.piano {
                piano.selected = chosen;
            }
        }
        NoteDrag::Velocity { .. } | NoteDrag::Point { .. } => {}
    }
}

fn velocity_input(app: &mut App, ui: &mut Ui, frame: &Frame, lane: Rect) {
    let response = ui.interact(lane, Id::unique("piano-velocity"), Sense::click_and_drag());
    let notes = notes(app);
    let Some(piano) = &mut app.piano else { return };
    let value = |y: f32| (((lane.bottom() - y) / (lane.height() - 4.0)) * 127.0).round().clamp(1.0, 127.0) as u8;

    if response.drag_started_by(PointerButton::Primary) || response.clicked() {
        if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
            // The nearest note: a selected one moves all that are selected.
            let nearest = notes
                .iter()
                .enumerate()
                .filter(|(_, n)| (frame.x(n.start) - origin.x).abs() < 8.0)
                .min_by(|a, b| {
                    let selected = |i: usize| !piano.selected.contains(&i);
                    selected(a.0)
                        .cmp(&selected(b.0))
                        .then((frame.x(a.1.start) - origin.x).abs().total_cmp(&(frame.x(b.1.start) - origin.x).abs()))
                })
                .map(|(i, _)| i);
            if let Some(i) = nearest {
                let chosen: Vec<usize> =
                    if piano.selected.contains(&i) { piano.selected.iter().copied().collect() } else { vec![i] };
                piano.drag = Some(NoteDrag::Velocity { notes: chosen });
                app.session.begin("Note velocity");
            }
        }
    }
    let Some(piano) = &app.piano else { return };
    if let (Some(NoteDrag::Velocity { notes: chosen }), Some(p)) = (&piano.drag, response.interact_pointer_pos()) {
        let v = value(p.y);
        let changes: Vec<(usize, Note)> =
            chosen.iter().filter_map(|&i| notes.get(i).map(|n| (i, Note { velocity: v, ..*n }))).collect();
        write_notes(app, changes);
    }
    if response.drag_stopped() || (response.clicked() && !response.dragged()) {
        if let Some(piano) = &mut app.piano {
            if matches!(piano.drag, Some(NoteDrag::Velocity { .. })) {
                piano.drag = None;
            }
        }
    }
}

fn paint_keys(ui: &Ui, frame: &Frame, keys: Rect) {
    let t = theme::c();
    let painter = ui.painter_at(keys);
    painter.rect_filled(keys, CornerRadius::ZERO, t.key_black);
    for pitch in 0..=127u8 {
        let y = frame.y(pitch);
        if y > keys.bottom() || y + ROW < keys.top() {
            continue;
        }
        let row = Rect::from_min_size(Pos2::new(keys.left(), y), Vec2::new(keys.width(), ROW));
        painter.rect_filled(row.shrink2(Vec2::new(0.0, 0.5)), CornerRadius::ZERO, t.key_white);
        if is_black(pitch) {
            let key = Rect::from_min_size(row.min, Vec2::new(keys.width() * 0.62, ROW));
            painter.rect_filled(key.shrink2(Vec2::new(0.0, 0.5)), CornerRadius { nw: 0, sw: 0, ne: 3, se: 3 }, t.key_black);
        }
        if pitch % 12 == 0 {
            painter.text(
                Pos2::new(keys.right() - 4.0, row.center().y),
                Align2::RIGHT_CENTER,
                note_name(pitch),
                theme::medium(9.0),
                Color32::from_rgb(60, 58, 72),
            );
        }
    }
}

fn paint_grid(app: &App, ui: &Ui, frame: &Frame) {
    let Some(piano) = &app.piano else { return };
    let Some(clip) = app.session.project.clip(piano.clip) else { return };
    let grid = frame.grid;
    let painter = ui.painter_at(grid);
    painter.rect_filled(grid, CornerRadius::ZERO, theme::c().key_row_white);
    for pitch in 0..=127u8 {
        let y = frame.y(pitch);
        if y > grid.bottom() || y + ROW < grid.top() {
            continue;
        }
        if is_black(pitch) {
            let row = Rect::from_min_size(Pos2::new(grid.left(), y), Vec2::new(grid.width(), ROW));
            painter.rect_filled(row, CornerRadius::ZERO, theme::c().key_row_black);
        }
        if pitch % 12 == 0 {
            painter.hline(grid.x_range(), y + ROW - 0.5, Stroke::new(1.0, theme::c().roll_beat));
        }
    }

    // Beat lines, with the grid's steps between them when there is room.
    let (step, origin) = step(app, piano);
    let beat = 60.0 / app.session.project.tempo_bpm.max(1.0);
    let (from, to) = (frame.time(grid.left()), frame.time(grid.right()));
    let lines = |every: f64, stroke: Stroke| {
        if every * frame.zoom < 6.0 {
            return;
        }
        let mut n = ((from - origin) / every).floor();
        loop {
            let t = origin + n * every;
            if t > to {
                break;
            }
            painter.vline(frame.x(t), grid.y_range(), stroke);
            n += 1.0;
        }
    };
    let project = &app.session.project;
    if timed_otherwise(app, piano).is_some() {
        // In beats on the timeline, through the tempo changes and the item's
        // speed. The roll's grid counts quarter notes.
        let fastest = project.tempo_map().segments().iter().map(|s| s.bpm).fold(project.tempo_bpm, f64::max);
        let room = |quarters: f64| quarters * 60.0 / fastest * clip.speed * frame.zoom >= 6.0;
        let (from, to) = (clip.timeline_time(from), clip.timeline_time(to));
        let line = |time: f64, stroke: Stroke| painter.vline(frame.x(clip.source_time(time)), grid.y_range(), stroke);
        let tempo_lines = |quarters: f64, stroke: Stroke| {
            if room(quarters) {
                project.quarter_lines(from, to, quarters, |t| {
                    line(t, stroke);
                });
            }
        };
        tempo_lines(piano.grid, Stroke::new(1.0, theme::faded(theme::c().roll_beat, 0.5)));
        tempo_lines(1.0, Stroke::new(1.0, theme::c().roll_beat));
        let shortest = project.meter_map().meters().iter().map(|m| m.signature.quarters_per_bar()).fold(f64::MAX, f64::min);
        if room(shortest) {
            project.bar_lines(from, to, 1, |t, _| {
                line(t, Stroke::new(1.0, theme::c().roll_bar));
            });
        }
    } else {
        lines(step, Stroke::new(1.0, theme::faded(theme::c().roll_beat, 0.5)));
        lines(beat, Stroke::new(1.0, theme::c().roll_beat));
        lines(app.session.project.bar_seconds(), Stroke::new(1.0, theme::c().roll_bar));
    }

    // Outside the item is darker: notes there are not heard.
    let shade = Color32::from_black_alpha(if theme::c().dark { 110 } else { 28 });
    let (start_x, end_x) = (frame.x(clip.offset), frame.x(clip.offset + clip.source_length()));
    painter.rect_filled(Rect::from_min_max(grid.min, Pos2::new(start_x, grid.bottom())), CornerRadius::ZERO, shade);
    painter.rect_filled(Rect::from_min_max(Pos2::new(end_x, grid.top()), grid.max), CornerRadius::ZERO, shade);
    painter.vline(end_x, grid.y_range(), Stroke::new(1.0, theme::c().dim));

    let track_color = app
        .session
        .project
        .locate_clip(clip.id)
        .map(|(t, _)| theme::color(app.session.project.tracks[t].color))
        .unwrap_or(theme::c().violet);
    for (i, note) in clip.notes.iter().enumerate() {
        let rect = frame.note_rect(note);
        if !rect.intersects(grid) {
            continue;
        }
        let heard = note.start >= clip.offset && note.start < clip.offset + clip.source_length();
        let selected = piano.selected.contains(&i);
        let strength = 0.55 + 0.45 * f32::from(note.velocity) / 127.0;
        let vivid = theme::WaveColors::new(track_color).vivid;
        let mut fill = theme::mix(theme::c().key_row_white, vivid, strength);
        if !heard {
            fill = theme::mix(fill, theme::c().raised_hover, 0.7);
        }
        let corner = CornerRadius::same((rect.height().min(rect.width()) / 2.0).min(4.0) as u8);
        painter.rect_filled(rect, corner, fill);
        if selected {
            painter.rect_stroke(rect, corner, Stroke::new(2.0, theme::c().text), StrokeKind::Outside);
        }
    }

    if let Some(NoteDrag::Select { origin, .. }) = &piano.drag {
        if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
            let area = Rect::from_two_pos(*origin, p);
            painter.rect_filled(area, CornerRadius::same(4), theme::c().violet.gamma_multiply(0.14));
            painter.rect_stroke(area, CornerRadius::same(4), Stroke::new(1.0, theme::c().violet), StrokeKind::Inside);
        }
    }

    // The playhead, in the item's time.
    let at = clip.source_time(app.position());
    if (from..=to).contains(&at) {
        painter.vline(frame.x(at), grid.y_range(), Stroke::new(2.0, theme::c().playhead));
    }
}

fn paint_velocity(app: &App, ui: &Ui, frame: &Frame, lane: Rect) {
    let Some(piano) = &app.piano else { return };
    let Some(clip) = app.session.project.clip(piano.clip) else { return };
    // A little past its edges, so that a note at the very start shows whole.
    let painter = ui.painter_at(lane.expand(4.0));
    painter.rect_filled(lane, CornerRadius::same(10), theme::c().key_row_black);
    ui.painter().text(
        Pos2::new(lane.left() - 6.0, lane.center().y),
        Align2::RIGHT_CENTER,
        "Velocity",
        theme::regular(10.0),
        theme::c().dim,
    );
    let height = lane.height() - 4.0;
    for (i, note) in clip.notes.iter().enumerate() {
        let x = frame.x(note.start);
        if x < lane.left() - 2.0 || x > lane.right() {
            continue;
        }
        let top = lane.bottom() - height * f32::from(note.velocity) / 127.0;
        let color = if piano.selected.contains(&i) { theme::c().text } else { theme::c().violet };
        painter.vline(x + 1.0, top..=lane.bottom(), Stroke::new(2.0, color));
        painter.circle_filled(Pos2::new(x + 1.0, top), 2.5, color);
    }
}

// ---- keys ------------------------------------------------------------------

/// Delete, select all, copy, cut, paste and Escape act on notes while the piano
/// roll has been clicked in. Returns whether it took them.
pub(super) fn handle_keys(app: &mut App, ctx: &egui::Context) -> bool {
    if !app.piano.as_ref().is_some_and(|p| p.active) || ctx.egui_wants_keyboard_input() {
        return false;
    }
    let delete = ctx.input_mut(|i| {
        i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace)
    });
    if delete {
        delete_selected(app);
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
        let all = (0..notes_len(app)).collect();
        if let Some(piano) = &mut app.piano {
            piano.selected = all;
        }
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        if let Some(piano) = &mut app.piano {
            piano.selected.clear();
        }
    }
    let events = ctx.input(|i| i.events.clone());
    for event in events {
        match event {
            Event::Copy => copy(app, ctx),
            Event::Cut => {
                copy(app, ctx);
                delete_selected(app);
            }
            Event::Paste(_) => paste(app),
            _ => {}
        }
    }
    true
}

fn notes_len(app: &App) -> usize {
    app.piano.as_ref().and_then(|p| app.session.project.clip(p.clip)).map_or(0, |c| c.notes.len())
}

fn delete_selected(app: &mut App) {
    let Some(piano) = &mut app.piano else { return };
    if piano.selected.is_empty() {
        return;
    }
    let chosen = std::mem::take(&mut piano.selected);
    let id = piano.clip;
    app.session.begin("Delete notes");
    if let Some(clip) = app.session.project.clip_mut(id) {
        let mut i = 0;
        clip.notes.retain(|_| {
            i += 1;
            !chosen.contains(&(i - 1))
        });
    }
}

fn copy(app: &mut App, ctx: &egui::Context) {
    let Some(piano) = &app.piano else { return };
    let Some(clip) = app.session.project.clip(piano.clip) else { return };
    let chosen: Vec<Note> = piano.selected.iter().filter_map(|&i| clip.notes.get(i).copied()).collect();
    if chosen.is_empty() {
        return;
    }
    app.copied_notes = chosen;
    // A paste event only arrives if the clipboard holds some text.
    ctx.copy_text("Wren notes".to_string());
}

/// Pastes the copied notes at the cursor if it is in the item.
fn paste(app: &mut App) {
    let Some(piano) = &app.piano else { return };
    let Some(clip) = app.session.project.clip(piano.clip) else { return };
    if app.copied_notes.is_empty() {
        return;
    }
    let first = app.copied_notes.iter().map(|n| n.start).fold(f64::MAX, f64::min);
    let span = app.copied_notes.iter().map(Note::end).fold(0.0, f64::max) - first;
    let cursor = clip.source_time(app.session.cursor);
    // Otherwise straight after the copied notes, as a repeat.
    let at = if (clip.offset..clip.offset + clip.source_length()).contains(&cursor) { cursor } else { first + span.max(0.0) };
    let id = piano.clip;
    let pasted: Vec<Note> = app.copied_notes.iter().map(|n| Note { start: n.start - first + at, ..*n }).collect();
    app.session.begin("Paste notes");
    if let Some(clip) = app.session.project.clip_mut(id) {
        clip.notes.extend(pasted.iter().copied());
        sort_notes(&mut clip.notes);
        let found = find(&clip.notes, &pasted);
        if let Some(piano) = &mut app.piano {
            piano.selected = found;
        }
    }
}
