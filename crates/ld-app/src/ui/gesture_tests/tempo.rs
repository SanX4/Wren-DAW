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
    assert_eq!(changes(&h), [TempoChange::new(6.0, 120.0)], "at the tempo it had");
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
    assert_eq!(changes(&h), [TempoChange::new(8.0, 120.0)], "the whole drag is one step");

    h.right_click(point(&h, 4.0, 120.0));
    h.click(h.widgets("Remove tempo change")[0]);
    assert!(changes(&h).is_empty());
    h.ctrl(Key::Z);
    assert_eq!(changes(&h).len(), 1);
}

#[test]
fn a_change_is_reached_gradually_from_its_menu() {
    let mut h = with_lane();
    h.app.session.project.put_tempo_change(8.0, 60.0);
    h.settle();
    h.right_click(point(&h, 4.0, 60.0));
    h.click(h.widgets(crate::ui::tempo::GRADUAL)[0]);
    assert_eq!(changes(&h), [TempoChange { gradual: true, ..TempoChange::new(8.0, 60.0) }]);
    // From 120 to 60 is 90 on average, so the eight quarters take longer.
    let at = h.app.session.project.tempo_map().seconds_at(8.0);
    assert!((at - 16.0 / 3.0).abs() < 1e-9);
    h.ctrl(Key::Z);
    assert!(!changes(&h)[0].gradual);
}

#[test]
fn the_time_signature_is_changed_from_the_bar_right_clicked() {
    let mut h = with_lane();
    // 3.7 s at 120 BPM is nearest the bar line at 4 s, the third bar.
    h.right_click(Pos2::new(h.app.view.x(3.7), lane(&h).top() + 4.0));
    h.click(h.widgets("Change time signature from here")[0]);
    let four = ld_core::TimeSignature { numerator: 4, denominator: 4 };
    let change = |signature| ld_core::SignatureChange { bar: 2, signature };
    assert_eq!(h.app.session.project.signature_changes, [change(four)]);
    assert_eq!(h.app.inspector.tab, crate::ui::inspector::Tab::Song, "where it is set");

    // The fields in the dock set the one at the playhead.
    h.app.session.cursor = 5.0;
    h.app.session.project.set_signature_at(5.0, ld_core::TimeSignature { numerator: 3, denominator: 4 });
    for _ in 0..40 {
        h.frame(Vec::new());
    }
    assert_eq!(h.app.session.project.time_signature, four);
    assert_eq!(h.app.session.project.format_bar_beat(5.5), "4.1.00");
    let remove = h.widgets("Remove time signature change");
    assert_eq!(remove.len(), 1);
    h.click(remove[0]);
    assert!(h.app.session.project.signature_changes.is_empty());
    h.ctrl(Key::Z);
    assert_eq!(h.app.session.project.signature_changes.len(), 1);
}

#[test]
fn an_item_snaps_to_the_bars_of_a_new_signature() {
    let mut h = with_lane();
    h.app.grid = Grid::Bar;
    h.app.session.project.put_signature_change(1, ld_core::TimeSignature { numerator: 3, denominator: 4 });
    h.settle();
    let clip = h.app.session.project.tracks[0].clips[0].id;
    let (start, grab) = (h.clip(clip).start, h.at(h.clip(clip).start + 0.5, 0, BODY));
    // Near 3.5 s, where the second bar of 3/4 begins.
    h.drag(grab, Pos2::new(h.app.view.x(3.4 + 0.5), grab.y));
    assert_ne!(h.clip(clip).start, start);
    assert!((h.clip(clip).start - 3.5).abs() < 1e-9, "{}", h.clip(clip).start);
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
    assert_eq!(changes(&h), [TempoChange::new(8.0, 70.0)]);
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
