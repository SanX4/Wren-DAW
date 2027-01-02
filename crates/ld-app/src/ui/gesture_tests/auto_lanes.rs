//! Automation beyond single points: writing it while playing, bent lines,
//! several points at once, switches and lists, and points that move with
//! items.

use super::*;
use ld_core::{AutoPoint, db_to_fader};

fn points(h: &Harness, owner: Option<TrackId>, target: &AutoTarget) -> Vec<AutoPoint> {
    h.app.session.project.envelope(owner, target).map(|e| e.points.clone()).unwrap_or_default()
}

/// Holds the left button from `from`, moves to `to` over `frames` frames of
/// audio, and lets go.
fn slow_drag(h: &mut Harness, from: Pos2, to: Pos2, frames: usize) {
    h.frame(vec![Event::PointerMoved(from)]);
    h.frame(vec![Harness::button(from, PointerButton::Primary, true, Modifiers::NONE)]);
    for step in 1..=frames {
        h.frame(vec![Event::PointerMoved(from + (to - from) * (step as f32 / frames as f32))]);
    }
    h.frame(vec![Harness::button(to, PointerButton::Primary, false, Modifiers::NONE)]);
    h.frame(Vec::new());
}

/// The pan knob of track `row` in the track list.
fn pan_knob(h: &Harness, row: usize) -> Pos2 {
    let (top, bottom) = (h.app.view.row_top(row), h.app.view.row_top(row) + h.app.view.track_height);
    let lanes = h.app.view.lanes_rect().left();
    h.widgets("Pan").into_iter().find(|p| p.x < lanes && (top..bottom).contains(&p.y)).expect("a pan knob")
}

/// Switches writing on from the Options menu, or off in the dock.
fn switch_writing(h: &mut Harness) {
    if h.app.auto_write {
        h.click(h.widgets("Stop writing automation")[0]);
    } else {
        h.click(h.widgets("Options")[0]);
        h.settle();
        h.click(h.widgets("Write automation while playing")[0]);
        h.key(Key::Escape);
    }
    h.settle();
}

#[test]
fn moves_while_playing_are_written_only_once_switched_on_as_one_step_a_pass() {
    let (mut h, first, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.settle();
    assert!(!h.app.auto_write, "off until switched on");
    assert!(h.widgets("Writing automation").is_empty());

    // Off, a fader moved while playing is only the fader.
    h.key(Key::Space);
    let (from, to) = (fader_at(&h, 0, 0.75), fader_at(&h, 0, 0.5));
    slow_drag(&mut h, from, to, 10);
    h.key(Key::Space);
    assert!(h.app.session.project.envelope(Some(first), &AutoTarget::Volume).is_none());
    let fader = h.app.session.project.track(first).unwrap().volume_db;
    assert!(fader < -1.0, "{fader}");

    switch_writing(&mut h);
    assert!(h.app.auto_write);
    assert_eq!(h.widgets("Writing automation").len(), 1, "it says so while on");

    h.app.session.cursor = 1.0;
    h.key(Key::Space);
    run(&mut h, 20);
    let started = h.app.position();
    let (from, to) = (fader_at(&h, 0, 0.5), fader_at(&h, 0, 0.2));
    slow_drag(&mut h, from, to, 20);
    let let_go = h.app.position();
    run(&mut h, 10);
    let knob = pan_knob(&h, 0);
    slow_drag(&mut h, knob, knob + Vec2::new(0.0, -30.0), 10);
    run(&mut h, 5);
    h.key(Key::Space);

    let project = &h.app.session.project;
    assert_eq!(project.track(first).unwrap().volume_db, fader, "the fader stays where it was");
    assert!(project.track(first).unwrap().pan == 0.0, "and so does the knob");
    let volume = points(&h, Some(first), &AutoTarget::Volume);
    assert!(volume.len() >= 3, "{volume:?}");
    assert!(volume[0].time >= started - 0.05 && volume[0].time <= started + 0.2, "{} from {started}", volume[0].time);
    let envelope = project.envelope(Some(first), &AutoTarget::Volume).unwrap();
    let mid = (started + let_go) / 2.0;
    assert!(envelope.value_at(mid) < db_to_fader(-3.0), "turned down while held: {}", envelope.value_at(mid));
    assert!((envelope.value_at(let_go + 1.0) - db_to_fader(0.0)).abs() < 1e-4, "back to the fader after letting go");
    assert!(!points(&h, Some(first), &AutoTarget::Pan).is_empty(), "the pan knob too");
    assert_eq!(h.app.session.undo_label(), Some("Record automation"));

    h.ctrl(Key::Z);
    let project = &h.app.session.project;
    assert!(project.envelope(Some(first), &AutoTarget::Volume).is_none(), "one step takes the whole pass away");
    assert!(project.envelope(Some(first), &AutoTarget::Pan).is_none());

    // Stopped, writing changes the fader as usual.
    let (from, to) = (fader_at(&h, 0, 0.5), fader_at(&h, 0, 0.75));
    slow_drag(&mut h, from, to, 4);
    assert!(h.app.session.project.envelope(Some(first), &AutoTarget::Volume).is_none());
    switch_writing(&mut h);
    assert!(!h.app.auto_write);
}

#[test]
fn an_effect_switch_is_written_while_playing_in_steps() {
    let (mut h, first, ..) = Harness::new();
    let fx = h.app.session.project.add_fx(Some(first), "gain", Default::default()).unwrap();
    h.app.session.checkpoint();
    h.ctx.enable_accesskit();
    h.app.fx_window = Some(Some(first));
    h.app.fx_selected = Some(fx);
    h.app.auto_write = true;
    h.settle();
    h.key(Key::Space);
    run(&mut h, 30);
    // The switch, after the setting's name.
    h.click(*h.widgets("Invert phase").last().expect("the switch"));
    run(&mut h, 30);
    h.key(Key::Space);
    let invert = AutoTarget::Param { fx, param: "invert".into() };
    let envelope = h.app.session.project.envelope(Some(first), &invert).expect("written");
    assert!(envelope.steps, "a switch goes in steps");
    assert!(envelope.points.iter().any(|p| p.value == 1.0), "{:?}", envelope.points);
    let slot = h.app.session.project.fx_slot(fx).unwrap();
    assert_ne!(slot.params.get("invert"), Some(&1.0), "the switch itself stays as it was");
}

#[test]
fn a_line_is_bent_by_dragging_it_with_alt() {
    let (mut h, first, ..) = Harness::new();
    h.app.view.auto_shown.insert((Some(first), AutoTarget::Pan));
    for (time, value) in [(2.0, 0.0), (4.0, 1.0)] {
        h.app.session.project.add_auto_point(Some(first), &AutoTarget::Pan, time, value);
    }
    h.app.session.checkpoint();
    h.settle();
    h.drag_with(auto_point(&h, 3.0, 0, 0, 0.5), auto_point(&h, 3.0, 0, 0, 0.8), Modifiers::ALT);
    let bent = points(&h, Some(first), &AutoTarget::Pan);
    assert_eq!(bent.len(), 2, "no point is added");
    assert!(bent[0].bend > 0.2, "pulled up, a rising line moves fast first: {}", bent[0].bend);
    assert_eq!(h.app.session.undo_label(), Some("Bend automation line"));
    let envelope = h.app.session.project.envelope(Some(first), &AutoTarget::Pan).unwrap();
    assert!(envelope.value_at(3.0) > 0.65);
}

#[test]
fn several_points_are_chosen_moved_and_deleted_together() {
    let (mut h, first, ..) = Harness::new();
    h.app.view.auto_shown.insert((Some(first), AutoTarget::Pan));
    for (time, value) in [(1.0, 0.5), (2.0, 0.5), (3.0, 0.5), (6.0, 0.5)] {
        h.app.session.project.add_auto_point(Some(first), &AutoTarget::Pan, time, value);
    }
    h.app.session.checkpoint();
    h.settle();
    h.click_with(auto_point(&h, 2.0, 0, 0, 0.5), Modifiers::COMMAND);
    h.click_with(auto_point(&h, 3.0, 0, 0, 0.5), Modifiers::COMMAND);
    assert_eq!(points(&h, Some(first), &AutoTarget::Pan).len(), 4, "Ctrl+click adds no point");
    h.drag(auto_point(&h, 2.0, 0, 0, 0.5), auto_point(&h, 3.0, 0, 0, 0.75));
    let moved: Vec<(f64, f32)> = points(&h, Some(first), &AutoTarget::Pan).iter().map(|p| (p.time, p.value)).collect();
    assert_eq!(moved.len(), 4);
    close(moved[1].0, 3.0, 1e-6);
    close(moved[2].0, 4.0, 1e-6);
    assert!((moved[2].1 - 0.75).abs() < 0.02, "{moved:?}");
    assert_eq!(moved[0], (1.0, 0.5), "the others stay");
    assert_eq!(h.app.session.undo_label(), Some("Move automation points"));

    h.key(Key::Delete);
    assert_eq!(points(&h, Some(first), &AutoTarget::Pan).len(), 2, "Delete takes the chosen points");
    assert_eq!(h.app.session.undo_label(), Some("Delete automation points"));

    // A box drawn with Ctrl chooses what it surrounds: the points at 1 and 3
    // seconds, not the one moved up to 4.
    h.ctrl(Key::Z);
    h.drag_with(auto_point(&h, 0.5, 0, 0, 0.9), auto_point(&h, 3.5, 0, 0, 0.1), Modifiers::COMMAND);
    assert_eq!(points(&h, Some(first), &AutoTarget::Pan).len(), 4, "the box adds no point");
    h.key(Key::Delete);
    let left: Vec<f64> = points(&h, Some(first), &AutoTarget::Pan).iter().map(|p| p.time).collect();
    assert_eq!(left, [4.0, 6.0]);
}

#[test]
fn switches_and_lists_of_built_in_effects_have_lanes_in_steps() {
    let (mut h, first, ..) = Harness::new();
    let fx = h.app.session.project.add_fx(Some(first), "gain", Default::default()).unwrap();
    h.app.session.checkpoint();
    let invert = AutoTarget::Param { fx, param: "invert".into() };
    let offered = super::super::automation::targets(&h.app.session.project, Some(first), &h.app.view.plugin_settings, &Default::default());
    assert!(offered.iter().any(|(t, name)| *t == invert && name == "Gain: Invert phase"), "{offered:?}");
    h.app.view.auto_shown.insert((Some(first), invert.clone()));
    h.settle();
    h.click(auto_point(&h, 3.0, 0, 0, 0.8));
    h.click(auto_point(&h, 5.0, 0, 0, 0.2));
    let envelope = h.app.session.project.envelope(Some(first), &invert).expect("points");
    assert!(envelope.steps);
    let values: Vec<f32> = envelope.points.iter().map(|p| p.value).collect();
    assert_eq!(values, [1.0, 0.0], "a switch is on or off");
}

#[test]
fn points_move_with_items_only_when_switched_on() {
    let (mut h, first, _, clip) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.view.auto_shown.insert((Some(first), AutoTarget::Volume));
    for (time, value) in [(1.0, 0.5), (3.0, 0.2), (5.0, 0.9), (8.0, 0.5)] {
        h.app.session.project.add_auto_point(Some(first), &AutoTarget::Volume, time, value);
    }
    h.app.session.checkpoint();
    h.settle();
    let times = |h: &Harness| points(h, Some(first), &AutoTarget::Volume).iter().map(|p| p.time).collect::<Vec<_>>();
    h.drag(h.at(3.0, 0, BODY), h.at(4.0, 0, BODY));
    assert_eq!(times(&h), [1.0, 3.0, 5.0, 8.0], "off at first");
    h.ctrl(Key::Z);

    h.right_click(auto_point(&h, 2.0, 0, 0, 0.5));
    h.click(h.widgets("Points move with items")[0]);
    assert!(h.app.session.project.automation_follows_items);
    h.drag(h.at(3.0, 0, BODY), h.at(4.0, 0, BODY));
    close(h.clip(clip).start, 3.0, 1e-9);
    assert_eq!(times(&h), [1.0, 4.0, 6.0, 8.0], "the points over the item went with it");
    h.ctrl(Key::Z);
    assert_eq!(times(&h), [1.0, 3.0, 5.0, 8.0], "in the same step as the item");
    close(h.clip(clip).start, 2.0, 1e-9);
}

/// Holds the mouse button down, or lets it go, at the window's very edge, where
/// nothing takes it.
fn hold(h: &mut Harness, down: bool) {
    let edge = Pos2::new(2.0, h.window.y - 2.0);
    h.frame(vec![Event::PointerMoved(edge), Harness::button(edge, PointerButton::Primary, down, Modifiers::NONE)]);
}

#[test]
fn writing_round_a_loop_leaves_the_part_not_yet_played_again() {
    let (mut h, first, ..) = Harness::new();
    let volume = AutoTarget::Volume;
    for (time, value) in [(1.0, 0.7), (2.0, 0.2), (2.4, 0.9)] {
        h.app.session.project.add_auto_point(Some(first), &volume, time, value);
    }
    h.app.session.set_loop(1.0, 3.0);
    h.app.session.project.loop_enabled = true;
    h.app.auto_write = true;
    h.app.session.cursor = 2.7;
    h.settle();
    h.key(Key::Space);
    run(&mut h, 3);
    assert!(super::super::auto_write::touch(&mut h.app, Some(first), &volume, 0.4));
    // Round the loop's end, and a touch soon after its start.
    while h.app.position() > 2.0 {
        h.frame(Vec::new());
    }
    run(&mut h, 3);
    let again = h.app.position();
    assert!(again < 1.5, "{again}");
    hold(&mut h, true);
    super::super::auto_write::touch(&mut h.app, Some(first), &volume, 0.5);
    run(&mut h, 5);
    hold(&mut h, false);
    h.key(Key::Space);
    run(&mut h, 3);
    let envelope = h.app.session.project.envelope(Some(first), &volume).unwrap();
    assert!((envelope.value_at(2.0) - 0.2).abs() < 1.0e-3 && (envelope.value_at(2.4) - 0.9).abs() < 1.0e-3, "{:?}", envelope.points);
    assert!((envelope.value_at(again + 0.05) - 0.5).abs() < 0.02, "and what was touched is written: {:?}", envelope.points);
}

#[test]
fn a_touch_held_round_the_loops_end_goes_on_from_its_start() {
    let (mut h, first, ..) = Harness::new();
    let volume = AutoTarget::Volume;
    h.app.session.project.add_auto_point(Some(first), &volume, 2.0, 0.2);
    h.app.session.set_loop(1.0, 3.0);
    h.app.session.project.loop_enabled = true;
    h.app.auto_write = true;
    h.app.session.cursor = 2.7;
    h.settle();
    h.key(Key::Space);
    run(&mut h, 3);
    hold(&mut h, true);
    while h.app.position() > 2.0 {
        super::super::auto_write::touch(&mut h.app, Some(first), &volume, 0.6);
        h.frame(Vec::new());
    }
    for _ in 0..10 {
        super::super::auto_write::touch(&mut h.app, Some(first), &volume, 0.8);
        h.frame(Vec::new());
    }
    hold(&mut h, false);
    h.key(Key::Space);
    run(&mut h, 3);
    let envelope = h.app.session.project.envelope(Some(first), &volume).unwrap();
    assert!((envelope.value_at(2.9) - 0.6).abs() < 0.02, "up to the loop's end: {:?}", envelope.points);
    assert!((envelope.value_at(1.1) - 0.8).abs() < 0.02, "and on from its start: {:?}", envelope.points);
    assert!((envelope.value_at(2.0) - 0.2).abs() < 1.0e-3, "the rest is left: {:?}", envelope.points);
}

#[test]
fn delete_is_for_what_was_clicked_last() {
    let (mut h, first, _, clip) = Harness::new();
    let volume = AutoTarget::Volume;
    for (time, value) in [(1.0, 0.4), (3.0, 0.6)] {
        h.app.session.project.add_auto_point(Some(first), &volume, time, value);
    }
    h.settle();
    h.click(auto_point(&h, 1.0, 0, 0, 0.4));
    assert!(h.app.auto_chosen.is_some());
    h.click(h.at(4.0, 0, BODY));
    assert!(h.app.session.selection.contains(&clip));
    h.key(Key::Delete);
    assert!(h.app.session.project.clip(clip).is_none(), "the item goes");
    assert_eq!(points(&h, Some(first), &volume).len(), 2, "and the points stay");
}

#[test]
fn what_is_done_once_a_pass_has_stopped_is_a_step_of_its_own() {
    let (mut h, first, ..) = Harness::new();
    h.app.auto_write = true;
    h.key(Key::Space);
    run(&mut h, 5);
    super::super::auto_write::touch(&mut h.app, Some(first), &AutoTarget::Volume, 0.4);
    run(&mut h, 5);
    // As a recording does: it stops, and then places its take.
    h.app.stop();
    h.app.session.begin("Record");
    let take = h.app.session.project.add_track("take");
    h.app.session.checkpoint();
    assert_eq!(h.app.session.undo_label(), Some("Record"));
    h.app.undo();
    assert!(h.app.session.project.track(take).is_none());
    assert_eq!(h.app.session.undo_label(), Some("Record automation"), "the fader moves are still there");
    h.app.undo();
    assert!(h.app.session.project.envelope(Some(first), &AutoTarget::Volume).is_none());
    h.app.redo();
    h.app.redo();
    assert!(h.app.session.project.tracks.iter().any(|t| t.name == "take"));
}

#[test]
fn a_stopped_fader_shows_what_it_changes() {
    let (mut h, first, ..) = Harness::new();
    h.app.session.project.add_auto_point(Some(first), &AutoTarget::Volume, 0.0, db_to_fader(-12.0));
    h.app.auto_write = true;
    h.settle();
    assert_eq!(super::super::auto_write::heard_volume(&h.app, Some(first), -3.0), -3.0, "the fader itself, as moving it sets that");
    h.key(Key::Space);
    run(&mut h, 3);
    let playing = super::super::auto_write::heard_volume(&h.app, Some(first), 0.0);
    assert!((playing + 12.0).abs() < 0.1, "what the lane plays, as moving it writes that: {playing}");
}

#[test]
fn a_click_in_a_mute_lane_mutes_from_there_on() {
    let (mut h, first, ..) = Harness::new();
    h.app.view.auto_shown.insert((Some(first), AutoTarget::Mute));
    h.settle();
    let lane = |h: &Harness, time: f64, up: bool| {
        let top = h.app.view.auto_top(0, 0);
        Pos2::new(h.app.view.x(time), top + h.app.view.take_height() * if up { 0.2 } else { 0.8 })
    };
    h.click(lane(&h, 2.0, true));
    let track = |h: &Harness| h.app.session.project.track(first).unwrap().clone();
    assert!(!track(&h).muted_at(1.9) && track(&h).muted_at(2.1), "{:?}", track(&h).automation);
    h.click(lane(&h, 3.0, false));
    assert!(track(&h).muted_at(2.9) && !track(&h).muted_at(3.1), "{:?}", track(&h).automation);
    assert!(!track(&h).mute, "the button is left alone");
    h.ctrl(Key::Z);
    h.ctrl(Key::Z);
    assert!(track(&h).automation.is_empty(), "each click is one step");
}

#[test]
fn mute_clicked_while_playing_is_written_until_it_is_clicked_again() {
    let (mut h, first, ..) = Harness::new();
    h.app.auto_write = true;
    h.app.session.cursor = 1.0;
    h.settle();
    h.key(Key::Space);
    run(&mut h, 20);
    let on = h.app.position();
    super::super::tracks::set_bit(&mut h.app, first, super::super::controls::Bit::Mute, true);
    run(&mut h, 30);
    let off = h.app.position();
    super::super::tracks::set_bit(&mut h.app, first, super::super::controls::Bit::Mute, false);
    run(&mut h, 20);
    h.key(Key::Space);
    run(&mut h, 3);
    let track = h.app.session.project.track(first).unwrap();
    assert!(!track.mute, "the button itself stays as it was");
    assert!(!track.muted_at(on - 0.05) && track.muted_at((on + off) / 2.0) && !track.muted_at(off + 0.1), "{:?}", track.automation);
    assert!(track.automation[0].steps);
    h.ctrl(Key::Z);
    assert!(h.app.session.project.track(first).unwrap().automation.is_empty(), "one step");
}
