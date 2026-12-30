//! A sampler with several files: each on keys and velocities of its own, and
//! a loop inside a file.

use super::*;
use ld_core::{FxId, SampleZone};

/// The sampler on the first track playing `kick.wav`, with its window open.
fn with_sampler() -> (Harness, FxId) {
    let (mut h, first, ..) = Harness::new();
    h.ctx.enable_accesskit();
    let sampler = h.app.session.set_instrument(first, "sampler", None).unwrap();
    h.app.session.set_sample(sampler, PathBuf::from("C:\\wren-test\\kick.wav"), 0.5, 1, RATE);
    h.app.fx_window = Some(Some(first));
    h.app.fx_selected = Some(sampler);
    h.settle();
    (h, sampler)
}

fn zones(h: &Harness, fx: FxId) -> Vec<SampleZone> {
    h.app.session.project.fx_slot(fx).unwrap().zones.clone()
}

fn add_snare(h: &mut Harness, fx: FxId) {
    assert!(h.app.session.add_sample_file(fx, PathBuf::from("C:\\wren-test\\snare.wav"), 2.0, 1, RATE));
    h.settle();
}

#[test]
fn a_second_file_gets_keys_of_its_own_and_the_first_keeps_how_it_played() {
    let (mut h, sampler) = with_sampler();
    assert!(zones(&h, sampler).is_empty(), "one file needs no zones");
    h.app.session.project.fx_slot_mut(sampler).unwrap().params.insert("root".into(), 36.0);
    add_snare(&mut h, sampler);
    let both = zones(&h, sampler);
    assert_eq!(both.len(), 2);
    assert_eq!((both[0].root, both[0].keys, both[0].velocities, both[0].looped), (36, (0, 127), (1, 127), None));
    assert_eq!(h.app.session.project.fx_slot(sampler).unwrap().sample, None, "the zones take its place");
    assert!(!h.widgets("kick.wav").is_empty() && !h.widgets("snare.wav").is_empty(), "both files are listed");

    h.click(h.widgets("Remove file")[1]);
    assert_eq!(h.app.session.sampler_files(sampler).len(), 1);
    assert!(zones(&h, sampler).is_empty(), "one file on every key is saved as before");
    assert!(!h.app.session.project.needs_format_7());
    h.ctrl(Key::Z);
    assert_eq!(zones(&h, sampler).len(), 2, "undone");
    let paths: Vec<_> = ld_core::files::used_media(&h.app.session.project).iter().map(|m| m.path.clone()).collect();
    assert!(paths.contains(&PathBuf::from("C:\\wren-test\\snare.wav")), "collected and found like any file");
}

#[test]
fn a_file_loops_while_its_note_is_held() {
    let (mut h, sampler) = with_sampler();
    add_snare(&mut h, sampler);
    h.click(h.widgets("Loop")[1]);
    assert_eq!(zones(&h, sampler)[1].looped, Some([0.0, 2.0]), "the whole file at first");
    h.ctrl(Key::Z);
    assert_eq!(zones(&h, sampler)[1].looped, None);
}

#[test]
fn the_root_of_a_sampler_with_one_file_stays_a_setting() {
    let (mut h, sampler) = with_sampler();
    assert!(h.widgets("Root note").is_empty(), "the root is shown with its file, not among the settings");
    assert_eq!(h.widgets("Loop").len(), 1);
    // Turning the one file's loop on gives it a zone, as an older build could not play it.
    h.click(h.widgets("Loop")[0]);
    let one = zones(&h, sampler);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].looped, Some([0.0, 0.5]));
    assert!(h.app.session.project.needs_format_7());
    h.ctrl(Key::Z);
    assert!(zones(&h, sampler).is_empty());
    assert!(!h.app.session.project.needs_format_7(), "and taking it off leaves the older format");
}

#[test]
fn another_file_in_place_of_a_looped_one_is_the_one_that_plays() {
    let (mut h, track, ..) = Harness::new();
    let sampler = h.app.session.set_instrument(track, "sampler", None).unwrap();
    let session = &mut h.app.session;
    assert!(session.set_sample(sampler, PathBuf::from("C:\\wren-test\\old.wav"), 4.0, 1, RATE));
    let mut files = session.sampler_files(sampler);
    files[0].root = 48;
    files[0].keys = (30, 70);
    files[0].looped = Some([1.0, 3.0]);
    session.set_sampler_files(sampler, files);
    session.checkpoint();

    assert!(session.set_sample(sampler, PathBuf::from("C:\\wren-test\\new.wav"), 2.0, 1, RATE));
    let files = session.sampler_files(sampler);
    assert_eq!(files.len(), 1);
    let playing = session.project.media(files[0].media).unwrap();
    assert!(playing.path.ends_with("new.wav"), "{:?}", playing.path);
    assert_eq!((files[0].root, files[0].keys), (48, (30, 70)), "on the same keys");
    assert_eq!(files[0].looped, None, "the loop was a part of the other file");
    assert_eq!(session.project.fx_slot(sampler).unwrap().sample_media().count(), 1, "the old file is let go");
}
