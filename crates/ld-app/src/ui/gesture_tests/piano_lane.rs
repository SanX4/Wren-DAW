//! The lane under the piano roll that shows and draws the sustain pedal, pitch
//! bend and controllers, and notes held over an item's start.

use super::*;
use ld_core::Control;
use ld_core::midi::{PITCH_BEND, SUSTAIN_PEDAL};

/// A MIDI item on the second track, from 0 s, with the piano roll open on it.
fn with_item() -> (Harness, ClipId) {
    let (mut h, _, second, _) = Harness::new();
    h.app.session.selected_track = Some(second);
    h.app.session.cursor = 0.0;
    h.app.insert_midi_item();
    let clip = h.app.session.project.tracks[1].clips[0].id;
    h.ctx.enable_accesskit();
    h.settle();
    (h, clip)
}

fn lane_point(h: &Harness, time: f64, fraction: f32) -> Pos2 {
    h.app.piano.as_ref().expect("the piano roll is open").lane_point(time, fraction)
}

/// Picks what the lane under the piano roll shows.
fn show_lane(h: &mut Harness, shown: &str, now: &str) {
    let chooser = h.widgets(now).into_iter().max_by(|a, b| a.y.total_cmp(&b.y)).expect("the lane's chooser");
    h.click(chooser);
    h.click(h.below(shown, chooser));
}

fn controls(h: &Harness, clip: ClipId) -> Vec<(f64, u8, u16)> {
    h.clip(clip).controls.iter().map(|c| (c.time, c.number, c.value)).collect()
}

#[test]
fn the_pedal_is_drawn_moved_and_deleted_in_the_lane() {
    let (mut h, clip) = with_item();
    show_lane(&mut h, "Sustain pedal", "Velocity");

    // Clicks put the pedal down at 0.5 s and up at 1 s, on the grid.
    h.click(lane_point(&h, 0.52, 0.9));
    h.click(lane_point(&h, 1.01, 0.1));
    assert_eq!(controls(&h, clip), [(0.5, SUSTAIN_PEDAL, 127), (1.0, SUSTAIN_PEDAL, 0)]);

    // The point at 1 s is dragged to 1.5 s.
    h.drag(lane_point(&h, 1.0, 0.0), lane_point(&h, 1.5, 0.0));
    assert_eq!(controls(&h, clip), [(0.5, SUSTAIN_PEDAL, 127), (1.5, SUSTAIN_PEDAL, 0)]);

    h.right_click(lane_point(&h, 0.5, 1.0));
    assert_eq!(controls(&h, clip), [(1.5, SUSTAIN_PEDAL, 0)], "a right-click deletes a point");
    h.ctrl(Key::Z);
    assert_eq!(controls(&h, clip).len(), 2);

    h.click(h.widgets("Clear lane")[0]);
    assert!(controls(&h, clip).is_empty());
    h.ctrl(Key::Z);
    assert_eq!(controls(&h, clip).len(), 2);
}

#[test]
fn each_controller_has_its_own_lane_and_the_bend_runs_both_ways() {
    let (mut h, clip) = with_item();
    let pedal = Control { time: 0.25, number: SUSTAIN_PEDAL, value: 127 };
    h.app.session.project.set_controls(clip, vec![pedal]);
    h.app.session.checkpoint();
    h.settle();
    show_lane(&mut h, "Pitch bend", "Velocity");

    // The middle of the lane is the wheel at rest; the top is all the way up.
    h.click(lane_point(&h, 0.5, 0.5));
    h.click(lane_point(&h, 1.0, 1.0));
    let bends: Vec<u16> = h.clip(clip).controls.iter().filter(|c| c.number == PITCH_BEND).map(|c| c.value).collect();
    assert_eq!(bends.len(), 2);
    assert!(bends[0].abs_diff(8192) < 100, "{}", bends[0]);
    assert_eq!(bends[1], 16383);
    // The pedal's point is not in this lane, so a right-click there takes nothing.
    h.right_click(lane_point(&h, 0.25, 1.0));
    assert!(h.clip(clip).controls.contains(&pedal));
}

#[test]
fn an_item_can_go_back_to_leaving_out_notes_held_over_its_start() {
    let (mut h, clip) = with_item();
    assert!(h.clip(clip).plays_held_notes);
    h.app.piano = None;
    super::super::inspector::open_item(&mut h.app, clip);
    h.settle();
    h.click(h.widgets("Play notes held over its start")[0]);
    assert!(!h.clip(clip).plays_held_notes);
    h.ctrl(Key::Z);
    assert!(h.clip(clip).plays_held_notes);
}
