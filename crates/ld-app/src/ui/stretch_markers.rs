//! Stretch markers on audio items in the arrange view: each is a thin line
//! with a handle at the item's foot. The handle is dragged to move it, and
//! the item's menu adds or takes them away.

use super::shortcuts::Action;
use super::arrange::{STRIP, View, drawn_items};
use super::{App, controls, theme};
use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Ui};
use ld_core::{Clip, ClipId, Project};

/// How far up from an item's foot its markers' handles reach, in points.
const FOOT: f32 = 12.0;
/// How near a handle the pointer grabs it, in points.
const GRAB: f32 = 5.0;

/// The markers that can be moved, with where each is on screen. The first
/// and last pin the item's ends.
fn inner<'a>(view: &'a View, clip: &'a Clip) -> impl Iterator<Item = (usize, f32)> + 'a {
    let count = clip.stretch_markers.len().saturating_sub(2);
    clip.stretch_markers.iter().enumerate().skip(1).take(count).map(|(i, m)| (i, view.x(clip.timeline_time(m.source))))
}

/// The marker whose handle is under the pointer, on any audio item.
pub(super) fn hit(view: &View, project: &Project, pointer: Pos2) -> Option<(ClipId, usize)> {
    let row = usize::try_from(view.row_at(pointer.y)).ok()?;
    drawn_items(view, project, row).into_iter().rev().find_map(|(_, clip, rect)| {
        if clip.is_midi() || rect.height() < STRIP || !rect.contains(pointer) || pointer.y < rect.bottom() - FOOT {
            return None;
        }
        let near = inner(view, clip).filter(|&(_, x)| (x - pointer.x).abs() <= GRAB);
        near.min_by(|a, b| (a.1 - pointer.x).abs().total_cmp(&(b.1 - pointer.x).abs())).map(|(i, _)| (clip.id, i))
    })
}

/// Draws an item's markers inside `bounds`.
pub(super) fn paint(painter: &Painter, view: &View, bounds: Rect, base: Color32, clip: &Clip) {
    if bounds.height() < STRIP {
        return;
    }
    let ink = theme::ink(base);
    let (line, handle) = (Stroke::new(1.0, theme::faded(ink, 0.45)), theme::faded(ink, 0.9));
    for (_, x) in inner(view, clip) {
        if x < bounds.left() + 2.0 || x > bounds.right() - 2.0 {
            continue;
        }
        let foot = bounds.bottom() - 2.0;
        painter.line_segment([Pos2::new(x, bounds.top() + 4.0), Pos2::new(x, foot - 6.0)], line);
        let points = vec![Pos2::new(x - 4.0, foot), Pos2::new(x + 4.0, foot), Pos2::new(x, foot - 7.0)];
        painter.add(Shape::convex_polygon(points, handle, Stroke::NONE));
    }
}

/// The item menu's stretch marker entries.
pub(super) fn item_menu(app: &mut App, ui: &mut Ui, clip: ClipId) {
    let Some(item) = app.session.project.clip(clip) else { return };
    let cursor = app.session.cursor;
    let can_add = !item.is_midi() && cursor > item.start && cursor < item.end();
    let marked = !item.stretch_markers.is_empty();
    if controls::menu_item(ui, "Add stretch marker at cursor", &app.keys.text(Action::StretchMarker), can_add) {
        add_at_cursor(app, clip);
    }
    if marked && controls::menu_item(ui, "Remove stretch markers", "", true) {
        clear(app, clip);
    }
}

pub(super) fn add_at_cursor(app: &mut App, clip: ClipId) {
    app.session.begin("Add stretch marker");
    app.session.project.add_stretch_marker(clip, app.session.cursor);
}

pub(super) fn clear(app: &mut App, clip: ClipId) {
    app.session.begin("Remove stretch markers");
    app.session.project.clear_stretch_markers(clip);
}

/// The menu of one marker, opened by a right-click on its handle.
pub(super) fn marker_menu(app: &mut App, ui: &mut Ui, clip: ClipId, index: usize) {
    if controls::menu_item(ui, "Remove stretch marker", "", true) {
        app.session.begin("Remove stretch marker");
        app.session.project.remove_stretch_marker(clip, index);
    }
    if controls::menu_item(ui, "Remove all stretch markers", "", true) {
        clear(app, clip);
    }
}
