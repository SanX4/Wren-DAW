//! The built-in instruments: sounds of your own, and how they are played.

use super::*;
use ld_core::{FxId, SavedSound};

/// The synth on the first track, with its window open.
fn with_synth(settings: Settings) -> (Harness, FxId) {
    let (mut h, first, ..) = Harness::with_settings(settings);
    h.ctx.enable_accesskit();
    let synth = h.app.session.set_instrument(first, "synth", None).unwrap();
    h.app.fx_window = Some(Some(first));
    h.app.fx_selected = Some(synth);
    h.settle();
    (h, synth)
}

fn param(h: &Harness, fx: FxId, id: &str) -> f32 {
    let slot = h.app.session.project.fx_slot(fx).unwrap();
    let spec = ld_dsp::find(&slot.kind).unwrap();
    spec.resolve_params(&slot.params)[spec.params.iter().position(|p| p.id == id).unwrap()]
}

fn set(h: &mut Harness, fx: FxId, id: &str, value: f32) {
    h.app.session.project.fx_slot_mut(fx).unwrap().params.insert(id.into(), value);
    h.settle();
}

fn names(sounds: &[SavedSound]) -> Vec<&str> {
    sounds.iter().map(|s| s.name.as_str()).collect()
}

fn save_sound(h: &mut Harness, name: &str) {
    h.click(h.widgets("Save sound...")[0]);
    h.settle();
    h.frame(vec![Event::Text(name.to_string())]);
    h.click(h.widgets("Save")[0]);
    h.settle();
}

#[test]
fn a_sound_saved_in_one_project_is_offered_in_the_next() {
    let (mut h, synth) = with_synth(Settings::default());
    set(&mut h, synth, "cutoff", 900.0);
    set(&mut h, synth, "detune", 20.0);
    save_sound(&mut h, "Warm");
    assert_eq!(names(&h.app.settings.my_sounds), ["Warm"]);
    assert_eq!(names(&h.app.session.project.sounds), ["Warm"], "the project keeps a copy");

    let (mut next, other) = with_synth(h.app.settings.clone());
    assert!(next.app.session.project.sounds.is_empty());
    next.click(next.widgets("Warm")[0]);
    assert_eq!(param(&next, other, "cutoff"), 900.0);
    assert_eq!(param(&next, other, "detune"), 20.0);
    assert_eq!(names(&next.app.session.project.sounds), ["Warm"]);
    next.ctrl(Key::Z);
    assert_eq!(param(&next, other, "cutoff"), 5000.0, "undone");

    // Choosing a ready sound leaves no copy behind.
    next.ctrl(Key::Y);
    next.click(next.widgets("Pluck")[0]);
    assert!(next.app.session.project.sounds.is_empty());
}

#[test]
fn a_project_keeps_its_sound_where_the_sound_is_not_saved() {
    let (mut h, synth) = with_synth(Settings::default());
    set(&mut h, synth, "cutoff", 900.0);
    save_sound(&mut h, "Warm");
    let project = h.app.session.project.clone();

    // Another computer, with none of the user's sounds.
    let (mut there, _) = with_synth(Settings::default());
    there.app.session = Session::open(project, None);
    there.app.fx_window = Some(Some(there.app.session.project.tracks[0].id));
    there.app.fx_selected = Some(synth);
    there.settle();
    let chip = there.widgets("Warm")[0];
    there.right_click(chip);
    there.settle();
    there.click(there.widgets("Add to your sounds")[0]);
    assert_eq!(names(&there.app.settings.my_sounds), ["Warm"]);

    there.right_click(chip);
    there.settle();
    there.click(there.widgets("Delete from your sounds")[0]);
    assert!(there.app.settings.my_sounds.is_empty());
    assert_eq!(names(&there.app.session.project.sounds), ["Warm"], "the project still uses it");
}

#[test]
fn a_new_instrument_follows_every_controller_and_a_sound_keeps_how_it_is_played() {
    let (mut h, synth) = with_synth(Settings::default());
    assert_eq!(param(&h, synth, "controllers"), 1.0);
    set(&mut h, synth, "bend_range", 12.0);
    h.click(h.widgets("Keys")[0]);
    assert_eq!(param(&h, synth, "bend_range"), 12.0, "choosing a sound keeps the bend range");
    assert_eq!(param(&h, synth, "controllers"), 1.0);
    assert_eq!(param(&h, synth, "wave"), 2.0, "and the sound is Keys");
    h.click(h.widgets("Reset to defaults")[0]);
    assert_eq!(param(&h, synth, "bend_range"), 12.0, "and so does a reset");

    // A synth from a song made before keeps to the pedal, bend, mod wheel and expression.
    h.app.session.project.fx_slot_mut(synth).unwrap().params.remove("controllers");
    h.settle();
    assert_eq!(param(&h, synth, "controllers"), 0.0);
    h.click(h.widgets("Reset to defaults")[0]);
    assert_eq!(param(&h, synth, "controllers"), 0.0);
}
