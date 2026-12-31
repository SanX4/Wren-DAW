//! Editing in a take's own lane: Alt+drag moves a take, its edges trim it, and
//! its menu splits it and deletes a part. A swipe or click comps, with the
//! tracks recorded together.
//!
//! These change only the takes: what plays stays until it is comped again.

use super::App;
use super::arrange::Drag;
use eframe::egui::{self, CursorIcon, Pos2, Ui};
use ld_core::{Clip, ClipId, TrackId};

/// How near an edge of a take, in points, the pointer trims it.
const EDGE: f32 = 6.0;

/// The take lane under the pointer, and the take there.
fn take_at(app: &App, pointer: Pos2) -> Option<(TrackId, usize, Option<Clip>)> {
    let (row, lane) = app.view.take_lane_at(pointer.y)?;
    let track = app.session.project.tracks.get(row)?;
    let time = app.view.time(pointer.x);
    let edge = f64::from(EDGE) / app.view.zoom;
    let take = track.takes.get(lane)?.clips.iter().rev().find(|c| time >= c.start - edge && time < c.end() + edge);
    Some((track.id, lane, take.cloned()))
}

/// Which edge of `take` is under the pointer: `Some(true)` its start.
fn edge_at(app: &App, take: &Clip, pointer: Pos2) -> Option<bool> {
    let (a, b) = (app.view.x(take.start), app.view.x(take.end()));
    if (pointer.x - a).abs() <= EDGE && pointer.x < (a + b) / 2.0 {
        Some(true)
    } else if (pointer.x - b).abs() <= EDGE {
        Some(false)
    } else {
        None
    }
}

/// The cursor over a take lane, if the pointer is over one.
pub(super) fn cursor(app: &App, pointer: Pos2) -> Option<CursorIcon> {
    let (_, _, take) = take_at(app, pointer)?;
    let take = take?;
    Some(match edge_at(app, &take, pointer) {
        Some(_) => CursorIcon::ResizeHorizontal,
        None if take.start <= app.view.time(pointer.x) && app.view.time(pointer.x) < take.end() => CursorIcon::PointingHand,
        None => return None,
    })
}

/// Starts a drag in a take lane. False if the press was not in one.
pub(super) fn start_drag(app: &mut App, origin: Pos2, modifiers: egui::Modifiers) -> bool {
    let Some((track, lane, take)) = take_at(app, origin) else { return false };
    app.session.selection.clear();
    app.session.selected_track = Some(track);
    if let Some(take) = take {
        if modifiers.alt {
            app.session.begin("Move take");
            let anchor = app.view.time(origin.x);
            app.drag = Some(Drag::TakeMove { track, lane, clip: take.id, anchor, from: take.start });
            return true;
        }
        if let Some(start) = edge_at(app, &take, origin) {
            app.session.begin("Trim take");
            app.drag = Some(Drag::TakeTrim { track, lane, clip: take.id, start });
            return true;
        }
    }
    let anchor = app.snapped(app.view.time(origin.x), modifiers.shift);
    let before: Vec<(TrackId, Vec<Clip>)> = app
        .session
        .project
        .take_group(track)
        .into_iter()
        .filter_map(|t| app.session.project.track(t).map(|tr| (t, tr.clips.clone())))
        .collect();
    app.session.begin("Comp takes");
    app.drag = Some(Drag::Comp { track, lane, anchor, to: anchor, before });
    true
}

/// Whether a drag is one of a take lane's.
pub(super) fn owns(drag: &Drag) -> bool {
    matches!(drag, Drag::Comp { .. } | Drag::TakeMove { .. } | Drag::TakeTrim { .. })
}

/// Applies the pointer to the drag in progress in a take lane.
pub(super) fn update_drag(app: &mut App, pointer: Pos2, free: bool) {
    let time = app.view.time(pointer.x);
    let snapped = app.snapped(time, free);
    let Some(mut drag) = app.drag.take() else { return };
    match &mut drag {
        Drag::Comp { track, lane, anchor, to, before } => {
            // Each step starts again from the comps as they were, so swiping
            // back undoes.
            for (id, clips) in before.iter() {
                if let Some(t) = app.session.project.track_mut(*id) {
                    t.clips = clips.clone();
                }
            }
            *to = snapped;
            app.session.project.comp_together(*track, *lane, *anchor, snapped);
        }
        Drag::TakeMove { track, lane, clip, anchor, from } => {
            let now = app.session.project.take(*track, *lane, *clip).map_or(*from, |c| c.start);
            let wanted = app.snapped(*from + (time - *anchor), free).max(0.0);
            app.session.project.move_take(*track, *lane, *clip, wanted - now);
        }
        Drag::TakeTrim { track, lane, clip, start } => {
            app.session.project.trim_take(*track, *lane, *clip, *start, snapped);
        }
        _ => {}
    }
    app.drag = Some(drag);
}

/// What a take lane's menu adds: splitting, deleting a part, and comping a
/// track on its own. `at` is where it splits, and `part` the start and end of
/// the take under the pointer.
pub(super) fn menu(app: &mut App, ui: &mut Ui, track: TrackId, lane: usize, at: f64, part: Option<(f64, f64)>) {
    let item = |ui: &mut Ui, text: &str, enabled: bool| {
        let clicked = super::controls::menu_item(ui, text, "", enabled);
        if clicked {
            ui.close();
        }
        clicked
    };
    let takes = app.session.project.track(track).and_then(|t| t.takes.get(lane)).map(|l| l.clips.as_slice()).unwrap_or(&[]);
    let under: Option<ClipId> = part.and_then(|(a, _)| takes.iter().find(|c| c.start == a)).map(|c| c.id);
    let length = ld_core::MIN_CLIP_LENGTH;
    let splits = takes.iter().any(|c| at > c.start + length && at < c.end() - length);
    if item(ui, "Split here", splits) {
        app.session.begin("Split take");
        app.session.project.split_take(track, lane, at);
        app.session.checkpoint();
    }
    if let Some(id) = under {
        if item(ui, "Delete this part", true) {
            app.session.begin("Delete part of a take");
            app.session.project.delete_take(track, lane, id);
            app.session.checkpoint();
        }
    }
    if app.session.project.take_group(track).len() > 1 {
        let others = app.session.project.take_group(track).len() - 1;
        let hint = format!("Comped together with {others} other track{} recorded at the same time", if others == 1 { "" } else { "s" });
        if item(ui, "Comp this track on its own", true) {
            app.session.begin("Comp on its own");
            app.session.project.leave_take_group(track);
            app.session.checkpoint();
        }
        ui.label(egui::RichText::new(hint).small().weak());
    }
}

/// Turns the selected items into takes and shows them.
pub(super) fn turn_into_takes(app: &mut App) {
    if let Some(track) = app.session.make_takes() {
        app.view.takes_open.insert(track);
    }
}
