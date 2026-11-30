//! What ends up in an export, checked sample by sample.

mod common;

use common::*;
use ld_core::Project;
use ld_engine::MediaLibrary;
use ld_engine::render::{RenderError, RenderOptions, render};
use std::collections::BTreeMap;

fn params(pairs: &[(&str, f32)]) -> BTreeMap<String, f32> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

#[test]
fn a_clip_lands_on_its_exact_sample_and_plays_unchanged() {
    let mut f = Fixture::new();
    let source = noise(1_000, 1);
    f.track_with(source.clone(), 0.5);
    let (left, right) = f.render_to(1.0);
    assert_eq!(left.len(), SR as usize);
    assert_eq!(&left[24_000..25_000], &source[..]);
    assert_eq!(left, right, "mono plays in the centre at unity");
    assert!(left[..24_000].iter().chain(&left[25_000..]).all(|&s| s == 0.0));
}

#[test]
fn splitting_never_changes_the_sound() {
    let mut f = Fixture::new();
    let (_, clip) = f.track_with(noise(96_000, 2), 0.123_456_7);
    f.project.trim_clip_start(clip, 0.300_001_3);
    let reference = f.render_to(2.5);

    // Many awkward positions, most of them between two samples.
    let mut current = clip;
    for i in 1..200 {
        let at = 0.300_001_3 + f64::from(i) * 0.008_765_432_1;
        current = f.project.split_clip(current, at).expect("split inside the clip");
    }
    assert_eq!(f.project.tracks[0].clips.len(), 200);
    assert!(f.render_to(2.5) == reference, "split clips no longer null against the original");
}

#[test]
fn trimming_leaves_the_audio_where_it_was() {
    let mut f = Fixture::new();
    let (_, clip) = f.track_with(noise(48_000, 3), 0.25);
    let (before, _) = f.render_to(1.5);
    f.project.trim_clip_start(clip, 0.5);
    f.project.trim_clip_end(clip, 1.0);
    let (after, _) = f.render_to(1.5);
    assert_eq!(&after[24_000..48_000], &before[24_000..48_000]);
    assert!(after[..24_000].iter().chain(&after[48_000..]).all(|&s| s == 0.0));
}

#[test]
fn overlapping_clips_and_tracks_sum() {
    let mut f = Fixture::new();
    let (track, _) = f.track_with(vec![0.25; 4_800], 0.0);
    f.clip_on(track, vec![0.125; 4_800], 0.0);
    f.track_with(vec![0.0625; 4_800], 0.0);
    let (left, _) = f.render_to(0.1);
    assert!(left.iter().all(|&s| s == 0.4375));
}

#[test]
fn faders_pan_mute_and_solo() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(vec![0.25; 4_800], 0.0);
    let (b, _) = f.track_with(vec![0.5; 4_800], 0.0);
    let level = |f: &Fixture| {
        let (l, r) = f.render_to(0.1);
        (l[2_000], r[2_000])
    };
    let near = |got: (f32, f32), want: (f32, f32)| {
        assert!((got.0 - want.0).abs() < 1.0e-5 && (got.1 - want.1).abs() < 1.0e-5, "{got:?} != {want:?}");
    };
    near(level(&f), (0.75, 0.75));
    f.project.track_mut(a).unwrap().solo = true;
    near(level(&f), (0.25, 0.25));
    f.project.track_mut(a).unwrap().mute = true;
    near(level(&f), (0.0, 0.0));
    f.project.track_mut(a).unwrap().solo = false;
    near(level(&f), (0.5, 0.5));
    f.project.track_mut(b).unwrap().pan = 1.0;
    near(level(&f), (0.0, 0.5));
    f.project.track_mut(b).unwrap().pan = -0.5;
    near(level(&f), (0.5, 0.25));
    f.project.track_mut(b).unwrap().pan = 0.0;
    f.project.track_mut(b).unwrap().volume_db = -6.020_6;
    near(level(&f), (0.25, 0.25));
    f.project.master.volume_db = -6.020_6;
    near(level(&f), (0.125, 0.125));
    f.project.master.volume_db = ld_core::MIN_VOLUME_DB;
    assert_eq!(level(&f), (0.0, 0.0), "the bottom of the fader is silence");
}

#[test]
fn an_export_has_the_right_level_from_its_first_sample() {
    let mut f = Fixture::new();
    let (track, _) = f.track_with(vec![0.5; 4_800], 0.0);
    f.project.track_mut(track).unwrap().volume_db = -6.020_6;
    f.project.master.volume_db = -6.020_6;
    let (l, _) = f.render_to(0.1);
    assert!(l.iter().all(|&s| (s - 0.125).abs() < 1.0e-6), "first samples: {:?}", &l[..4]);
}

#[test]
fn clip_gain_and_fades_shape_the_clip() {
    let mut f = Fixture::new();
    let (_, clip) = f.track_with(vec![1.0; 4_800], 0.0);
    f.project.clip_mut(clip).unwrap().gain_db = -6.020_6;
    f.project.set_clip_fades(clip, Some(seconds(480)), Some(seconds(960)));
    let (l, _) = f.render_to(0.1);
    let expect = |i: usize, v: f32| assert!((l[i] - v).abs() < 2.0e-3, "sample {i}: {} != {v}", l[i]);
    expect(0, 0.0);
    expect(240, 0.25);
    expect(480, 0.5);
    expect(3_000, 0.5);
    expect(4_800 - 480, 0.25);
    expect(4_799, 0.0);
}

#[test]
fn track_and_master_effects_are_applied_in_order() {
    let mut f = Fixture::new();
    let (track, _) = f.track_with(vec![0.4; 4_800], 0.0);
    f.project.add_fx(Some(track), "gain", params(&[("gain_db", 12.041_2)]));
    let (l, _) = f.render_to(0.1);
    assert!((l[2_000] - 1.6).abs() < 1.0e-4);

    f.project.add_fx(None, "limiter", params(&[("ceiling", -6.020_6)]));
    let (l, _) = f.render_to(0.1);
    assert!(l.iter().all(|s| s.abs() <= 0.500_01), "the master limiter is last");

    let limiter = f.project.master.fx[0].id;
    f.project.master.fx[0].bypass = true;
    let (l, _) = f.render_to(0.1);
    assert!((l[2_000] - 1.6).abs() < 1.0e-4, "bypass skips the effect");
    f.project.remove_fx(None, limiter);
    f.project.add_fx(None, "not_a_real_effect", BTreeMap::new());
    let (l, _) = f.render_to(0.1);
    assert!((l[2_000] - 1.6).abs() < 1.0e-4, "unknown effects pass audio through");
}

#[test]
fn the_tail_rings_out_but_later_clips_stay_silent() {
    let mut f = Fixture::new();
    let mut click = vec![0.0; 4_800];
    click[0] = 0.8;
    let (track, _) = f.track_with(click, 0.0);
    // Starts after the range, so must not be heard even during the tail.
    f.clip_on(track, vec![0.5; 4_800], 0.2);
    f.project.add_fx(Some(track), "delay", params(&[("time", 250.0), ("feedback", 0.0), ("mix", 50.0)]));

    let mut options = RenderOptions { start: 0.0, end: 0.1, include_tail: false, sample_rate: SR };
    let without = render(&f.project, &f.library, options, |_| true).unwrap();
    assert_eq!(without.audio.frames(), 4_800);

    options.include_tail = true;
    let with = render(&f.project, &f.library, options, |_| true).unwrap();
    let left = with.audio.left();
    assert_eq!(left.len(), 12_001, "trimmed just after the echo");
    assert!((left[12_000] - 0.4).abs() < 1.0e-5);
    assert!(left[4_800..12_000].iter().all(|&s| s == 0.0));
}

#[test]
fn a_fade_that_crosses_the_range_end_is_not_reshaped() {
    let mut f = Fixture::new();
    let (_, clip) = f.track_with(vec![0.5; 9_600], 0.0);
    f.project.set_clip_fades(clip, None, Some(seconds(9_600)));
    let (whole, _) = f.render_to(0.2);
    let (half, _) = f.render_to(0.1);
    assert_eq!(&whole[..4_800], &half[..]);
}

#[test]
fn rendering_a_range_starts_at_its_start() {
    let mut f = Fixture::new();
    f.track_with(ramp(48_000), 0.0);
    let options = RenderOptions { start: 0.25, end: 0.5, include_tail: false, sample_rate: SR };
    let out = render(&f.project, &f.library, options, |_| true).unwrap();
    assert_eq!(out.audio.frames(), 12_000);
    assert_eq!(out.audio.left(), &ramp(48_000)[12_000..24_000]);
}

#[test]
fn output_can_be_resampled_and_reports_its_peak() {
    let mut f = Fixture::new();
    f.track_with(vec![0.5; 48_000], 0.0);
    f.project.master.volume_db = 12.0;
    let options = RenderOptions { start: 0.0, end: 1.0, include_tail: false, sample_rate: 44_100 };
    let out = render(&f.project, &f.library, options, |_| true).unwrap();
    assert_eq!((out.audio.sample_rate(), out.audio.frames()), (44_100, 44_100));
    assert!(out.peak > 1.9, "overs are kept in float and reported: {}", out.peak);
}

#[test]
fn loop_and_monitoring_settings_do_not_affect_export() {
    let mut f = Fixture::new();
    let (track, _) = f.track_with(ramp(9_600), 0.0);
    let plain = f.render_to(0.2);
    f.project.loop_region = Some(ld_core::Region::new(0.0, 0.01));
    f.project.loop_enabled = true;
    let t = f.project.track_mut(track).unwrap();
    t.armed = true;
    t.monitor = true;
    assert_eq!(f.render_to(0.2), plain);
}

#[test]
fn problems_are_reported_instead_of_rendering_silence() {
    let mut f = Fixture::new();
    f.track_with(vec![0.5; 480], 0.0);
    let options = |start, end| RenderOptions { start, end, include_tail: false, sample_rate: SR };
    let run = |p: &Project, l: &MediaLibrary, o| render(p, l, o, |_| true).map(|_| ());

    assert_eq!(run(&f.project, &f.library, options(1.0, 1.0)), Err(RenderError::EmptyRange));
    assert_eq!(run(&f.project, &f.library, options(2.0, 1.0)), Err(RenderError::EmptyRange));
    assert_eq!(run(&f.project, &f.library, options(0.0, f64::NAN)), Err(RenderError::EmptyRange));
    assert_eq!(run(&f.project, &f.library, options(0.0, 1.0e9)), Err(RenderError::TooLong));

    let empty = MediaLibrary::new(SR);
    assert!(matches!(run(&f.project, &empty, options(0.0, 1.0)), Err(RenderError::MissingMedia(m)) if m.len() == 1));
    assert_eq!(run(&f.project, &empty, options(5.0, 6.0)), Ok(()), "files outside the range are not needed");

    let cancelled = render(&f.project, &f.library, options(0.0, 1.0), |_| false).map(|_| ());
    assert_eq!(cancelled, Err(RenderError::Cancelled));
}
