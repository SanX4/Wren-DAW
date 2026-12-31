//! MIDI items stretched with Alt and the right edge, and faded with the
//! handles in their top corners, as audio items are.

use super::*;

/// A MIDI item from 2 s to 6 s on the second track, with one note a second in.
fn with_midi_item() -> (Harness, ClipId) {
    let (mut h, _, second, _) = Harness::new();
    let note = ld_core::Note { pitch: 60, velocity: 100, start: 1.0, length: 0.5 };
    let clip = h.app.session.project.add_midi_clip_with(second, 2.0, 4.0, "m".into(), vec![note]).unwrap();
    h.app.session.checkpoint();
    h.settle();
    (h, clip)
}

#[test]
fn alt_dragging_a_midi_items_right_edge_plays_its_notes_slower() {
    let (mut h, clip) = with_midi_item();
    let right = h.at(6.0, 1, BODY) - Vec2::new(2.0, 0.0);
    h.drag_with(right, h.at(10.0, 1, BODY), Modifiers::ALT);
    let stretched = h.clip(clip);
    close(stretched.speed, 0.5, 1.0e-9);
    let heard: Vec<(f64, f64)> = stretched.heard_notes().map(|(_, on, off)| (on, off)).collect();
    assert_eq!(heard, [(4.0, 5.0)]);
    h.ctrl(Key::Z);
    close(h.clip(clip).speed, 1.0, 0.0);
}

#[test]
fn a_midi_item_is_faded_with_its_handles() {
    let (mut h, clip) = with_midi_item();
    h.drag(h.at(2.0, 1, TOP) + Vec2::new(4.0, 0.0), h.at(4.0, 1, TOP));
    let faded = h.clip(clip);
    close(faded.fade_in, 2.0, 0.03);
    assert!(faded.fades_notes);
    let velocity = faded.heard_notes().next().unwrap().0.velocity;
    assert!((49..=51).contains(&velocity), "halfway through the fade: {velocity}");
}

#[test]
fn the_piano_roll_draws_on_the_beats_of_a_slower_item() {
    let (mut h, clip) = with_midi_item();
    h.app.session.project.set_clip_speed(clip, 0.5);
    h.app.session.project.clip_mut(clip).unwrap().notes.clear();
    h.app.session.checkpoint();
    super::super::piano::open(&mut h.app, clip);
    h.settle();
    // At half speed a sixteenth (0.125 s) on the timeline is 0.0625 s of the item.
    let at = piano(&h).point(0.3, 60);
    h.click(at);
    assert_eq!(notes_of(&h, clip), [(60, 100, 0.25, 0.0625)]);
}
