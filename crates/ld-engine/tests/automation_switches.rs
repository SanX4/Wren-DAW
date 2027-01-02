//! Lanes that mute and solo tracks and pan their sends, as an export has them
//! and as they are heard while playing.

mod common;

use common::*;
use ld_core::{AutoTarget, TrackId, pan_to_lane};
use ld_engine::render::export_project;
use ld_engine::{LiveOptions, engine};
use std::collections::BTreeMap;

fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 2.0e-3, "{what}: {got} != {want}");
}

fn sample(channel: &[f32], seconds: f64) -> f32 {
    channel[(seconds * f64::from(SR)) as usize]
}

/// Two tracks of steady sound, 0.25 and 0.5, four seconds long.
fn two() -> (Fixture, TrackId, TrackId) {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(vec![0.25; 4 * SR as usize], 0.0);
    let (b, _) = f.track_with(vec![0.5; 4 * SR as usize], 0.0);
    (f, a, b)
}

/// On from one second to two.
fn switch(f: &mut Fixture, track: TrackId, target: AutoTarget) {
    for (time, on) in [(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)] {
        f.project.add_auto_point(Some(track), &target, time, on).unwrap();
    }
}

#[test]
fn a_mute_lane_silences_its_track_while_it_is_on() {
    let (mut f, a, _) = two();
    switch(&mut f, a, AutoTarget::Mute);
    let (l, _) = f.render_to(3.0);
    near(sample(&l, 0.9), 0.75, "before");
    near(sample(&l, 1.2), 0.5, "only the other track");
    near(sample(&l, 1.9), 0.5, "until the next point");
    near(sample(&l, 2.2), 0.75, "after");
}

#[test]
fn a_solo_lane_silences_every_other_track_while_it_is_on() {
    let (mut f, a, b) = two();
    // What the other track sends is silent with it.
    let bus = f.project.add_track("bus");
    f.project.add_send(b, bus);
    switch(&mut f, a, AutoTarget::Solo);
    let (l, _) = f.render_to(3.0);
    near(sample(&l, 0.9), 1.25, "before");
    near(sample(&l, 1.2), 0.25, "the soloed track alone");
    near(sample(&l, 2.2), 1.25, "after");
}

#[test]
fn the_buttons_still_work_with_a_lane() {
    let (mut f, a, b) = two();
    switch(&mut f, a, AutoTarget::Mute);
    f.project.track_mut(a).unwrap().mute = true;
    let (l, _) = f.render_to(3.0);
    near(sample(&l, 0.9), 0.5, "the button mutes where the lane does not");
    f.project.track_mut(a).unwrap().mute = false;
    f.project.track_mut(b).unwrap().solo = true;
    let (l, _) = f.render_to(3.0);
    near(sample(&l, 2.2), 0.5, "another track is soloed by its button");
}

#[test]
fn a_send_moves_from_left_to_right_along_its_lane() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(vec![0.5; 4 * SR as usize], 0.0);
    let bus = f.project.add_track("bus");
    f.project.add_send(a, bus);
    let pan = AutoTarget::SendPan { target: bus };
    f.project.add_auto_point(Some(a), &pan, 1.0, pan_to_lane(-1.0)).unwrap();
    f.project.add_auto_point(Some(a), &pan, 3.0, pan_to_lane(1.0)).unwrap();
    let (l, r) = f.render_to(3.5);
    // The track itself plays in the middle; the rest is the send.
    near(sample(&r, 0.5), 0.5, "hard left at first");
    assert!(sample(&l, 0.5) > 0.9);
    // Gains glide a few milliseconds behind a line that moves.
    assert!((sample(&l, 2.0) - sample(&r, 2.0)).abs() < 5.0e-3, "the middle halfway");
    near(sample(&l, 3.3), 0.5, "hard right at the end");
}

#[test]
fn a_send_s_level_and_pan_follow_their_lanes_together() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(vec![0.5; 4 * SR as usize], 0.0);
    let bus = f.project.add_track("bus");
    f.project.add_send(a, bus);
    f.project.add_auto_point(Some(a), &AutoTarget::SendPan { target: bus }, 0.0, pan_to_lane(-1.0)).unwrap();
    let level = AutoTarget::Send { target: bus };
    f.project.add_auto_point(Some(a), &level, 0.0, 1.0).unwrap();
    f.project.add_auto_point(Some(a), &level, 2.0, 0.0).unwrap();
    let (l, r) = f.render_to(3.0);
    near(sample(&r, 0.5), 0.5, "left only");
    assert!(sample(&l, 0.5) > 0.9);
    near(sample(&l, 2.5), 0.5, "silent once its level is down");
}

#[test]
fn a_track_that_is_heard_later_keeps_its_effects_in_an_export() {
    let (mut f, a, b) = two();
    f.project.add_fx(Some(a), "gain", BTreeMap::new()).unwrap();
    f.project.add_fx(Some(b), "gain", BTreeMap::new()).unwrap();
    f.project.add_auto_point(Some(a), &AutoTarget::Mute, 0.0, 1.0).unwrap();
    f.project.add_auto_point(Some(a), &AutoTarget::Mute, 2.0, 0.0).unwrap();
    f.project.add_auto_point(Some(b), &AutoTarget::Mute, 0.0, 1.0).unwrap();
    let sent = export_project(&f.project);
    assert_eq!(sent.track(a).unwrap().fx.len(), 1);
    assert!(sent.track(b).unwrap().fx.is_empty(), "never heard");
}

#[test]
fn an_export_sounds_as_the_song_plays() {
    let (mut f, a, b) = two();
    let bus = f.project.add_track("bus");
    f.project.add_send(a, bus);
    f.project.add_auto_point(Some(a), &AutoTarget::SendPan { target: bus }, 0.0, 0.2).unwrap();
    switch(&mut f, a, AutoTarget::Mute);
    f.project.add_auto_point(Some(b), &AutoTarget::Solo, 0.0, 0.0).unwrap();
    f.project.add_auto_point(Some(b), &AutoTarget::Solo, 2.5, 1.0).unwrap();
    let (left, right) = f.render_to(3.0);
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
    assert!(controller.play());
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let mut block = (vec![0.0; 480], vec![0.0; 480]);
    while l.len() < left.len() {
        processor.process(&mut block.0, &mut block.1);
        l.extend_from_slice(&block.0);
        r.extend_from_slice(&block.1);
    }
    let settled = SR as usize / 2;
    let worst = |a: &[f32], b: &[f32]| a.iter().zip(b).skip(settled).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(worst(&left, &l).max(worst(&right, &r)) < 1.0e-5);
}
