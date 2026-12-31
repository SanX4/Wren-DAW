//! The tempo lane: tempo changes added, moved and removed with the mouse, each
//! one step of undo, and the toolbar's tempo at the playhead.

use super::*;
use crate::ui::tempo::{LANE_HEIGHT, range, y_of};
use ld_core::TempoChange;

/// The harness with the tempo lane shown and snapping to beats.
fn with_lane() -> Harness {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.snap = true;
    h.app.grid = Grid::Beat;
    h.app.show_tempo = true;
    h.settle();
    h
}

fn lane(h: &Harness) -> Rect {
    let lanes = h.app.view.lanes_rect();
    Rect::from_min_max(Pos2::new(lanes.left(), lanes.top() - LANE_HEIGHT), Pos2::new(lanes.right(), lanes.top()))
}

/// The point of the tempo `bpm` at `time` seconds.
fn point(h: &Harness, time: f64, bpm: f64) -> Pos2 {
    Pos2::new(h.app.view.x(time), y_of(lane(h), range(&h.app), bpm))
}

fn changes(h: &Harness) -> Vec<TempoChange> {
    h.app.session.project.tempo_changes.clone()
}

#[test]
fn the_lane_is_shown_from_the_view_menu() {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.settle();
    let top = h.app.view.lanes_rect().top();
    h.click(h.widgets("View")[0]);
    h.click(h.widgets("Tempo lane")[0]);
    assert!(h.app.show_tempo);
    assert_eq!(h.app.view.lanes_rect().top(), top + LANE_HEIGHT, "the tracks move down to make room");
}

#[test]
fn a_double_click_changes_the_tempo_from_the_beat_there_in_one_step() {
    let mut h = with_lane();
    // 3.1 s at 120 BPM is near beat 6, at 3 s.
    let at = Pos2::new(h.app.view.x(3.1), lane(&h).center().y - 10.0);
    h.double_click(at);
    assert_eq!(changes(&h), [TempoChange { quarters: 6.0, bpm: 120.0 }], "at the tempo it had");
    h.ctrl(Key::Z);
    assert!(changes(&h).is_empty());
    assert!(!h.app.session.project.needs_format_7());
}

#[test]
fn a_point_is_dragged_to_another_tempo_and_beat_and_removed() {
    let mut h = with_lane();
    h.app.session.project.put_tempo_change(8.0, 120.0);
    h.settle();
    // Up a little, and a beat to the right.
    let from = point(&h, 4.0, 120.0);
    let to = Pos2::new(h.app.view.x(4.5), point(&h, 4.0, 140.0).y);
    h.drag(from, to);
    let moved = changes(&h);
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].quarters, 9.0);
    assert!((moved[0].bpm - 140.0).abs() <= 1.0, "{}", moved[0].bpm);
    assert_eq!(moved[0].bpm.fract(), 0.0, "whole beats per minute without Shift");
    h.ctrl(Key::Z);
    assert_eq!(changes(&h), [TempoChange { quarters: 8.0, bpm: 120.0 }], "the whole drag is one step");

    h.right_click(point(&h, 4.0, 120.0));
    h.click(h.widgets("Remove tempo change")[0]);
    assert!(changes(&h).is_empty());
    h.ctrl(Key::Z);
    assert_eq!(changes(&h).len(), 1);
}

#[test]
fn the_first_point_is_the_tempo_at_the_start() {
    let mut h = with_lane();
    h.app.view.scroll = -0.2;
    h.settle();
    let from = point(&h, 0.0, 120.0);
    h.drag(from, Pos2::new(from.x, point(&h, 0.0, 100.0).y));
    assert!((h.app.session.project.tempo_bpm - 100.0).abs() <= 1.0);
    assert!(changes(&h).is_empty(), "no change is made at the start");
}

#[test]
fn the_toolbar_sets_the_tempo_at_the_playhead() {
    let mut h = with_lane();
    h.app.session.project.put_tempo_change(8.0, 90.0);
    h.app.session.cursor = 6.0;
    h.settle();
    let field = h.widgets("90.0 BPM");
    assert_eq!(field.len(), 1, "the tempo where the playhead is");
    h.double_click(field[0]);
    h.ctrl(Key::A);
    h.frame(vec![Event::Text("70".into())]);
    h.key(Key::Enter);
    assert_eq!(changes(&h), [TempoChange { quarters: 8.0, bpm: 70.0 }]);
    assert_eq!(h.app.session.project.tempo_bpm, 120.0);
}

#[test]
fn the_piano_roll_draws_notes_on_the_beats_of_a_slower_tempo() {
    let (mut h, _, second, _) = Harness::new();
    // 120 BPM for 8 quarters (4 s), then 60: a sixteenth there is a quarter second.
    h.app.session.project.put_tempo_change(8.0, 60.0);
    h.app.session.selected_track = Some(second);
    h.app.session.cursor = 4.0;
    h.app.insert_midi_item();
    let clip = h.app.session.project.tracks[1].clips[0].id;
    assert_eq!(h.clip(clip).length, 8.0, "two bars at 60 BPM");
    h.settle();
    // 0.6 s into the item is in the third sixteenth.
    let at = piano(&h).point(0.6, 60);
    h.click(at);
    assert_eq!(notes_of(&h, clip), [(60, 100, 0.5, 0.25)]);
}
