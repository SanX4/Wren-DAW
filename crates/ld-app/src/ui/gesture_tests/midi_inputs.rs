//! The MIDI input each armed instrument track listens to, chosen from its
//! header, and the inputs in use, chosen in Audio settings.

use super::*;

#[test]
fn an_armed_instrument_track_chooses_the_keyboard_it_hears() {
    let (mut h, first, second, _) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.settings.set_midi_inputs(&["Left".to_string(), "Right".to_string()]);
    h.app.session.set_instrument(second, "synth", None);
    h.app.session.project.track_mut(second).unwrap().armed = true;
    h.app.session.project.track_mut(first).unwrap().armed = true;
    h.settle();
    let chips = h.widgets("MIDI");
    assert_eq!(chips.len(), 1, "only on the armed track with an instrument");

    h.click(chips[0]);
    h.settle();
    let left = h.below("Left", chips[0]);
    assert_eq!(h.widgets("All inputs").len(), 1);
    h.click(left);
    h.settle();
    assert_eq!(h.app.session.project.track(second).unwrap().midi_input.as_deref(), Some("Left"));
    assert_eq!(h.widgets("Left").len(), 1);

    h.ctrl(Key::Z);
    h.settle();
    assert_eq!(h.app.session.project.track(second).unwrap().midi_input, None, "one step of undo");
}

#[test]
fn a_track_keeps_an_input_that_is_not_in_use_and_says_so() {
    let (mut h, _, second, _) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.session.set_instrument(second, "synth", None);
    let track = h.app.session.project.track_mut(second).unwrap();
    track.armed = true;
    track.midi_input = Some("Pedals".to_string());
    h.settle();
    // A long name is cut short on the chip.
    h.app.session.project.track_mut(second).unwrap().midi_input = Some("Pedals by the door".to_string());
    h.settle();
    assert_eq!(h.widgets("Pedal...").len(), 1);
    h.app.session.project.track_mut(second).unwrap().midi_input = Some("Pedals".to_string());
    h.settle();
    let chip = h.widgets("Pedals");
    assert_eq!(chip.len(), 1);
    h.click(chip[0]);
    h.settle();
    assert_eq!(h.widgets("Pedals (not in use)").len(), 1);
    let all = h.below("All inputs", chip[0]);
    h.click(all);
    h.settle();
    assert_eq!(h.app.session.project.track(second).unwrap().midi_input, None);
}

#[test]
fn several_inputs_are_kept_where_older_versions_find_the_first() {
    let mut settings = crate::settings::Settings::default();
    let names = ["Left", "Right", "Left"].map(str::to_string);
    settings.set_midi_inputs(&names);
    assert_eq!(settings.midi_input.as_deref(), Some("Left"));
    assert_eq!(settings.more_midi_inputs, ["Right"]);
    assert_eq!(settings.midi_inputs(), ["Left", "Right"]);
    settings.set_midi_inputs(&[]);
    assert_eq!((settings.midi_input.clone(), settings.midi_inputs().len()), (None, 0));
}
