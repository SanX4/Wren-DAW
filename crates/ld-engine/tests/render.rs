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

mod automation {
    use super::*;
    use ld_core::{AutoTarget, db_to_fader, fader_to_db};
    use ld_dsp::util::db_to_gain;

    fn near(got: f32, want: f32, what: &str) {
        assert!((got - want).abs() < 1.0e-4, "{what}: {got} != {want}");
    }

    #[test]
    fn volume_follows_its_line_and_the_fader_moves_the_whole_line() {
        let mut f = Fixture::new();
        let (track, _) = f.track_with(vec![0.5; 96_000], 0.0);
        let (top, bottom) = (db_to_fader(0.0), db_to_fader(-6.020_6));
        f.project.add_auto_point(Some(track), &AutoTarget::Volume, 0.5, top);
        f.project.add_auto_point(Some(track), &AutoTarget::Volume, 1.5, bottom);
        let (l, r) = f.render_to(2.0);
        near(l[100], 0.5, "before the first point its value holds");
        // Moving settings glide, so they trail the line by a few milliseconds.
        let halfway = 0.5 * db_to_gain(fader_to_db((top + bottom) / 2.0));
        assert!((l[48_000] - halfway).abs() < 2.0e-3, "halfway: {} != {halfway}", l[48_000]);
        near(l[90_000], 0.25, "after the last point");
        assert_eq!(l, r);

        f.project.track_mut(track).unwrap().volume_db = -6.020_6;
        let (l, _) = f.render_to(2.0);
        near(l[100], 0.25, "the fader turns the start down");
        near(l[90_000], 0.125, "and the end");
    }

    #[test]
    fn the_bottom_of_a_volume_lane_is_silence() {
        let mut f = Fixture::new();
        let (track, _) = f.track_with(vec![0.5; 48_000], 0.0);
        f.project.track_mut(track).unwrap().volume_db = 12.0;
        f.project.add_auto_point(Some(track), &AutoTarget::Volume, 0.0, 0.0);
        let (l, _) = f.render_to(1.0);
        assert!(l.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn pan_send_and_master_volume_follow_their_lines() {
        let mut f = Fixture::new();
        let (a, _) = f.track_with(vec![0.5; 48_000], 0.0);
        let bus = f.project.add_track("bus");
        f.project.add_auto_point(Some(a), &AutoTarget::Pan, 0.0, 1.0);
        let (l, r) = f.render_to(1.0);
        near(l[24_000], 0.5, "the top of the pan lane is left");
        near(r[24_000], 0.0, "and right is silent");

        f.project.clear_envelope(Some(a), &AutoTarget::Pan);
        f.project.add_send(a, bus);
        let send = AutoTarget::Send { target: bus };
        f.project.add_auto_point(Some(a), &send, 0.0, db_to_fader(-6.020_6));
        let (l, _) = f.render_to(1.0);
        near(l[24_000], 0.75, "the track and half of it through the send");
        f.project.send_mut(a, bus).unwrap().volume_db = -6.020_6;
        let (l, _) = f.render_to(1.0);
        near(l[24_000], 0.625, "the send's level moves its line");

        f.project.add_auto_point(None, &AutoTarget::Volume, 0.0, db_to_fader(-6.020_6));
        let (l, _) = f.render_to(1.0);
        near(l[24_000], 0.3125, "the master turns everything down");
    }

    #[test]
    fn an_automated_effect_has_its_value_from_the_first_sample() {
        let mut f = Fixture::new();
        let (track, _) = f.track_with(vec![0.4; 96_000], 0.0);
        let fx = f.project.add_fx(Some(track), "gain", params(&[("gain_db", -30.0)])).unwrap();
        let spec = ld_dsp::find("gain").unwrap().params[0];
        let gain = AutoTarget::Param { fx, param: "gain_db".into() };
        f.project.add_auto_point(Some(track), &gain, 0.0, spec.normalize(12.041_2));
        f.project.add_auto_point(Some(track), &gain, 1.0, spec.normalize(12.041_2));
        f.project.add_auto_point(Some(track), &gain, 1.0, spec.normalize(0.0));
        let (l, _) = f.render_to(2.0);
        near(l[0], 1.6, "the automation's value, not the knob's, from the start");
        near(l[47_000], 1.6, "until the jump");
        near(l[60_000], 0.4, "after it");

        f.project.add_fx(None, "gain", params(&[("gain_db", 0.0)]));
        let master_fx = f.project.master.fx[0].id;
        let master_gain = AutoTarget::Param { fx: master_fx, param: "gain_db".into() };
        f.project.add_auto_point(None, &master_gain, 0.0, spec.normalize(-6.020_6));
        let (l, _) = f.render_to(2.0);
        near(l[0], 0.8, "the master's effects follow automation too");
    }
}

mod stretching {
    use super::*;

    fn sine(hz: f64, seconds: f64) -> Vec<f32> {
        let frames = (seconds * f64::from(SR)) as usize;
        (0..frames).map(|i| (0.5 * (std::f64::consts::TAU * hz * i as f64 / f64::from(SR)).sin()) as f32).collect()
    }

    /// Upward zero crossings per second.
    fn pitch(samples: &[f32]) -> f64 {
        let ups = samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f64 / (samples.len() as f64 / f64::from(SR))
    }

    fn loud(samples: &[f32]) -> bool {
        samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32 > 0.05
    }

    fn quiet(samples: &[f32]) -> bool {
        samples.iter().all(|s| s.abs() < 1e-3)
    }

    const S: usize = SR as usize;

    #[test]
    fn a_slowed_clip_fills_its_new_length_at_the_same_pitch() {
        let mut f = Fixture::new();
        let (_, clip) = f.track_with(sine(440.0, 1.0), 1.0);
        assert!(f.project.stretch_clip_end(clip, 3.0), "half speed");
        f.make_stretched();
        let (left, _) = f.render_to(4.0);
        assert!(quiet(&left[..S - 100]), "nothing before the clip");
        assert!(loud(&left[S + S / 10..3 * S - S / 10]), "sound all the way to the new end");
        assert!(quiet(&left[3 * S + 100..]), "nothing after it");
        assert!((pitch(&left[S + S / 4..3 * S - S / 4]) - 440.0).abs() < 5.0);
    }

    #[test]
    fn stretch_markers_place_each_part_of_the_file_where_they_say() {
        let mut f = Fixture::new();
        // A second at 440 Hz, then a second at 660 Hz.
        let mut tones = sine(440.0, 1.0);
        tones.extend(sine(660.0, 1.0));
        let (_, clip) = f.track_with(tones, 0.0);
        assert_eq!(f.project.add_stretch_marker(clip, 1.0), Some(1));
        assert!(f.project.move_stretch_marker(clip, 1, 1.5), "the first second now lasts one and a half");
        f.make_stretched();
        let (left, _) = f.render_to(2.5);
        assert!((pitch(&left[S / 4..5 * S / 4]) - 440.0).abs() < 5.0);
        assert!((pitch(&left[8 * S / 5..19 * S / 10]) - 660.0).abs() < 8.0);
        assert!(loud(&left[S / 10..2 * S - S / 20]), "sound all the way to the end");
        assert!(quiet(&left[2 * S + 100..]), "the item ends where it did");
    }

    #[test]
    fn a_pitch_shift_keeps_the_length() {
        let mut f = Fixture::new();
        let (_, clip) = f.track_with(sine(440.0, 1.0), 0.0);
        f.project.set_clip_pitch(clip, 12.0);
        f.make_stretched();
        let (left, _) = f.render_to(1.5);
        assert!((pitch(&left[S / 4..3 * S / 4]) - 880.0).abs() < 10.0);
        assert!(quiet(&left[S + 100..]));
    }

    #[test]
    fn splitting_and_trimming_a_stretched_clip_never_changes_the_sound() {
        let mut f = Fixture::new();
        let (_, clip) = f.track_with(noise(96_000, 9), 0.25);
        f.project.set_clip_speed(clip, 0.8);
        f.make_stretched();
        let reference = f.render_to(3.0);
        let mut current = clip;
        for i in 1..40 {
            current = f.project.split_clip(current, 0.25 + f64::from(i) * 0.061_234_5).unwrap();
        }
        assert!(f.render_to(3.0) == reference, "the pieces no longer null against the whole");

        f.project.trim_clip_start(clip, 0.2);
        f.project.trim_clip_end(current, 10.0);
        assert!(f.render_to(3.0) == reference, "the edges came back to the same place");
    }

    #[test]
    fn an_export_waits_for_the_stretched_copy() {
        let mut f = Fixture::new();
        let (_, clip) = f.track_with(sine(440.0, 1.0), 0.0);
        f.project.set_clip_speed(clip, 1.5);
        assert!(!f.has_stretched(clip));
        let options = RenderOptions { start: 0.0, end: 1.0, include_tail: false, sample_rate: SR };
        let result = render(&f.project, &f.library, options, |_| true).map(|_| ());
        assert_eq!(result, Err(RenderError::Stretching), "it would leave the clip out");
        f.make_stretched();
        assert!(f.has_stretched(clip));
        assert!(render(&f.project, &f.library, options, |_| true).is_ok());
    }

    #[test]
    fn a_long_file_played_from_disk_can_be_stretched() {
        let mut f = Fixture::new();
        let (_, clip) = f.long_track_with(sine(220.0, 1.0), 0.0);
        f.project.set_clip_speed(clip, 0.5);
        f.make_stretched();
        let (left, _) = f.render_to(2.5);
        assert!(loud(&left[S / 10..2 * S - S / 10]));
        assert!((pitch(&left[S / 2..3 * S / 2]) - 220.0).abs() < 4.0);
        assert!(quiet(&left[2 * S + 100..]));
    }

    /// A practice song of `samples`, as the Practice screen sets it up: the
    /// file's own track is replaced by the song's.
    fn song_of(f: &mut Fixture, samples: Vec<f32>, from: f64, to: f64, speed: f64) {
        let (track, _) = f.track_with(samples, 0.0);
        let media = f.project.media[0].id;
        f.project.remove_track(track);
        assert!(f.project.open_song(media));
        f.project.set_song_range(from, to);
        f.project.set_song_speed(speed);
    }

    #[test]
    fn a_slowed_practice_loop_plays_only_its_part_at_the_same_pitch() {
        // Three seconds of 440 Hz, then three of 880 Hz; the loop is the 880 Hz half.
        let mut wave = sine(440.0, 3.0);
        wave.extend(sine(880.0, 3.0));
        let mut f = Fixture::new();
        song_of(&mut f, wave, 3.0, 5.0, 0.5);
        let clip = f.project.song_clip().unwrap().clone();
        assert_eq!((clip.length, clip.part), (4.0, Some((2.5, 5.5))));
        let keys = ld_engine::render::stretching(&f.project, &f.library, 0.0, 4.0);
        assert_eq!(keys.len(), 1);
        f.make_stretched();
        let copy = f.library.get(&keys[0].path).unwrap();
        let made = f.library.has_stretched(&keys[0]);
        assert!(made && copy.audio.frames() == 6 * S, "the whole file was not stretched, only 3 s of it");

        let (left, _) = f.render_to(4.5);
        assert!(loud(&left[S / 4..4 * S - S / 4]), "sound all the way through the loop");
        assert!((pitch(&left[S..3 * S]) - 880.0).abs() < 10.0, "the 880 Hz half, at its own pitch: {}", pitch(&left[S..3 * S]));
        assert!(quiet(&left[4 * S + 100..]), "nothing after the loop");
    }

    #[test]
    fn a_slowed_practice_loop_keeps_the_timing_of_what_is_in_it() {
        // A click at 4 s in a file that is otherwise silent.
        let mut wave = vec![0.0_f32; 8 * S];
        for s in &mut wave[4 * S..4 * S + 240] {
            *s = 0.9;
        }
        let mut f = Fixture::new();
        song_of(&mut f, wave, 3.0, 6.0, 0.5);
        f.make_stretched();
        let (left, _) = f.render_to(6.5);
        let loudest = left.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        // One second into the loop at half speed is two seconds in.
        let expected = 2 * S;
        assert!(loudest.abs_diff(expected) < S / 20, "click at {loudest}, expected about {expected}");
    }

    #[test]
    fn a_practice_loop_at_full_speed_needs_nothing_made() {
        let mut f = Fixture::new();
        song_of(&mut f, sine(440.0, 6.0), 1.0, 3.0, 1.0);
        assert!(ld_engine::render::stretching(&f.project, &f.library, 0.0, 10.0).is_empty());
        let (left, _) = f.render_to(2.5);
        assert!(loud(&left[S / 4..2 * S - S / 4]));
        assert!(quiet(&left[2 * S + 100..]));
    }
}

mod midi {
    use super::*;
    use ld_core::{Note, TrackId};

    const S: usize = SR as usize;

    /// A track with the built-in synth: a sine with a quick start and end.
    fn synth_track(f: &mut Fixture) -> TrackId {
        let track = f.project.add_track("keys");
        let synth = f.project.set_instrument(track, "synth", None).unwrap();
        let params = params(&[("wave", 3.0), ("attack_ms", 1.0), ("release_ms", 1.0), ("cutoff", 20_000.0)]);
        f.project.fx_slot_mut(synth).unwrap().params = params;
        track
    }

    fn note(pitch: u8, start: f64, length: f64) -> Note {
        Note { pitch, velocity: 100, start, length }
    }

    fn silent(samples: &[f32]) -> bool {
        samples.iter().all(|s| s.abs() < 1e-4)
    }

    fn pitch(samples: &[f32]) -> f64 {
        let ups = samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f64 / (samples.len() as f64 / f64::from(SR))
    }

    #[test]
    fn a_note_starts_on_its_exact_sample_and_ends_with_its_length() {
        let mut f = Fixture::new();
        let track = synth_track(&mut f);
        f.project.add_midi_clip_with(track, 0.5, 2.0, "m".into(), vec![note(69, 0.25, 0.5)]).unwrap();
        let (left, right) = f.render_to(2.0);
        let start = 3 * S / 4;
        assert!(left[..start].iter().all(|&s| s == 0.0), "nothing before the note");
        assert!(left[start + 1..start + 100].iter().any(|&s| s != 0.0), "sound from its first samples");
        assert!((pitch(&left[start + S / 10..start + S / 2 - S / 10]) - 440.0).abs() < 4.0);
        assert!(silent(&left[5 * S / 4 + S / 50..]), "gone after its end and the release");
        assert_eq!(left, right);
    }

    #[test]
    fn in_an_item_from_an_older_wren_notes_outside_it_are_not_heard_and_its_end_cuts_them() {
        let mut f = Fixture::new();
        let track = synth_track(&mut f);
        let notes = vec![note(60, 0.0, 0.5), note(64, 0.75, 2.0), note(67, 1.5, 0.2)];
        let clip = f.project.add_midi_clip_with(track, 0.0, 1.0, "m".into(), notes).unwrap();
        f.project.clip_mut(clip).unwrap().plays_held_notes = false;
        f.project.trim_clip_start(clip, 0.25);
        let (left, _) = f.render_to(2.0);
        assert!(silent(&left[..3 * S / 4]), "the first note began before the trimmed start");
        assert!(!silent(&left[3 * S / 4 + 10..S - 10]));
        assert!(silent(&left[S + S / 50..]), "the long note stops at the item's end, and the last is past it");
    }

    #[test]
    fn a_note_held_over_a_new_items_start_is_heard_from_there() {
        let mut f = Fixture::new();
        let track = synth_track(&mut f);
        let clip = f.project.add_midi_clip_with(track, 0.0, 2.0, "m".into(), vec![note(69, 0.0, 1.0)]).unwrap();
        f.project.trim_clip_start(clip, 0.5);
        let (left, _) = f.render_to(1.5);
        assert!(silent(&left[..S / 2]), "nothing before the item");
        assert!((pitch(&left[S / 2 + S / 20..S - S / 20]) - 440.0).abs() < 8.0, "the rest of the note, from the start");
        assert!(silent(&left[S + S / 50..]), "until its own end");
    }

    #[test]
    fn aftertouch_and_program_changes_are_found_when_playing_from_the_middle() {
        use ld_core::midi::{CHANNEL_PRESSURE, KEY_PRESSURE, PROGRAM, key_pressure};
        let mut f = Fixture::new();
        let track = synth_track(&mut f);
        let clip = f.project.add_midi_clip_with(track, 0.0, 2.0, "m".into(), vec![note(69, 1.0, 0.5)]).unwrap();
        f.project.set_controls(clip, vec![
            control(0.1, PROGRAM, 3),
            control(0.2, CHANNEL_PRESSURE, 90),
            control(0.3, KEY_PRESSURE, key_pressure(69, 40)),
            control(0.4, BEND, 16383),
        ]);
        let options = RenderOptions { start: 0.5, end: 2.0, include_tail: false, sample_rate: SR };
        let left = render(&f.project, &f.library, options, |_| true).unwrap().audio.left().to_vec();
        assert!((pitch(&left[S / 2 + S / 20..S - S / 20]) - 493.9).abs() < 4.0, "the bend after them is still found");
    }

    #[test]
    fn a_sampler_plays_its_sound_from_the_keys_and_is_silent_without_one() {
        let mut f = Fixture::new();
        let track = f.project.add_track("sampler");
        let sampler = f.project.set_instrument(track, "sampler", None).unwrap();
        f.project.fx_slot_mut(sampler).unwrap().params = params(&[("release_ms", 1.0)]);
        f.project.add_midi_clip_with(track, 0.0, 2.0, "m".into(), vec![note(72, 0.5, 0.5)]).unwrap();
        let (left, _) = f.render_to(1.5);
        assert!(left.iter().all(|&s| s == 0.0), "no sound chosen yet");

        // The sound is a project file like any other: one second of 440 Hz.
        let sound: Vec<f32> = (0..S).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / SR as f32).sin() * 0.5).collect();
        let (holder, clip) = f.track_with(sound, 0.0);
        let media = f.project.clip(clip).unwrap().source.media();
        f.project.remove_track(holder);
        f.project.fx_slot_mut(sampler).unwrap().sample = media;
        let (left, _) = f.render_to(1.5);
        assert!(silent(&left[..S / 2]));
        assert!((pitch(&left[S / 2 + S / 20..S - S / 20]) - 880.0).abs() < 8.0, "an octave above the root, C4");
        assert!(silent(&left[S + S / 50..]), "let go, it stops");
    }

    #[test]
    fn a_sampler_plays_each_of_its_files_on_its_own_keys() {
        let mut f = Fixture::new();
        let track = f.project.add_track("sampler");
        let sampler = f.project.set_instrument(track, "sampler", None).unwrap();
        f.project.fx_slot_mut(sampler).unwrap().params = params(&[("release_ms", 1.0)]);
        f.project.add_midi_clip_with(track, 0.0, 2.0, "m".into(), vec![note(48, 0.0, 0.5), note(72, 1.0, 0.5)]).unwrap();
        let mut file = |hz: f32| {
            let sound: Vec<f32> = (0..S).map(|i| (i as f32 * hz * std::f32::consts::TAU / SR as f32).sin() * 0.5).collect();
            let (holder, clip) = f.track_with(sound, 0.0);
            let media = f.project.clip(clip).unwrap().source.media().unwrap();
            f.project.remove_track(holder);
            media
        };
        let (low, high) = (file(300.0), file(500.0));
        let zone = |media, root, keys| ld_core::SampleZone { media, root, keys, velocities: (1, 127), looped: None };
        f.project.fx_slot_mut(sampler).unwrap().zones = vec![zone(low, 48, (0, 59)), zone(high, 72, (60, 127))];
        let (left, _) = f.render_to(2.0);
        assert!((pitch(&left[S / 20..S / 2 - S / 20]) - 300.0).abs() < 6.0, "the low file at its own root");
        assert!((pitch(&left[S + S / 20..S + S / 2 - S / 20]) - 500.0).abs() < 6.0, "the high file at its own root");
    }

    #[test]
    fn an_instrument_needs_notes_and_notes_need_an_instrument() {
        let mut f = Fixture::new();
        let track = f.project.add_track("no instrument");
        f.project.add_midi_clip_with(track, 0.0, 1.0, "m".into(), vec![note(60, 0.0, 1.0)]).unwrap();
        synth_track(&mut f);
        let (left, _) = f.render_to(1.0);
        assert!(left.iter().all(|&s| s == 0.0));
    }

    fn control(time: f64, number: u8, value: u16) -> ld_core::Control {
        ld_core::Control { time, number, value }
    }

    const PEDAL: u8 = ld_core::midi::SUSTAIN_PEDAL;
    const BEND: u8 = ld_core::midi::PITCH_BEND;

    #[test]
    fn the_pedal_and_the_pitch_wheel_of_an_item_are_played() {
        let mut f = Fixture::new();
        let track = synth_track(&mut f);
        let clip = f.project.add_midi_clip_with(track, 0.0, 2.0, "m".into(), vec![note(69, 0.0, 0.25)]).unwrap();
        f.project.set_controls(clip, vec![control(0.0, BEND, 16383), control(0.1, PEDAL, 127), control(1.0, PEDAL, 0)]);
        let (left, _) = f.render_to(2.0);
        assert!((pitch(&left[S / 20..S / 5]) - 493.9).abs() < 8.0, "bent two semitones up");
        assert!(!silent(&left[S / 2..3 * S / 4]), "held by the pedal after the key is up");
        assert!(silent(&left[S + S / 50..]), "gone when the pedal is lifted");
    }

    #[test]
    fn playing_from_the_middle_finds_the_controllers_as_they_are_there() {
        let mut f = Fixture::new();
        let track = synth_track(&mut f);
        let clip = f.project.add_midi_clip_with(track, 0.0, 2.0, "m".into(), vec![note(69, 1.0, 0.5)]).unwrap();
        f.project.set_controls(clip, vec![control(0.1, BEND, 16383)]);
        let options = RenderOptions { start: 0.5, end: 2.0, include_tail: false, sample_rate: SR };
        let left = render(&f.project, &f.library, options, |_| true).unwrap().audio.left().to_vec();
        assert!((pitch(&left[S / 2 + S / 20..S - S / 20]) - 493.9).abs() < 4.0);
    }

    #[test]
    fn the_end_of_an_item_lifts_the_pedal() {
        let mut f = Fixture::new();
        let track = synth_track(&mut f);
        let clip = f.project.add_midi_clip_with(track, 0.0, 0.5, "m".into(), vec![note(69, 0.0, 0.2)]).unwrap();
        f.project.set_controls(clip, vec![control(0.1, PEDAL, 127)]);
        let (left, _) = f.render_to(1.0);
        assert!(!silent(&left[S / 4..2 * S / 5]));
        assert!(silent(&left[S / 2 + S / 50..]));
    }

    #[test]
    fn effects_after_the_instrument_shape_its_sound_and_the_tail_rings_out() {
        let mut f = Fixture::new();
        let track = synth_track(&mut f);
        f.project.add_midi_clip_with(track, 0.0, 0.5, "m".into(), vec![note(57, 0.0, 0.5)]).unwrap();
        let (dry, _) = f.render_to(1.0);
        let gain = f.project.add_fx(Some(track), "gain", params(&[("gain_db", -20.0)])).unwrap();
        let (quiet, _) = f.render_to(1.0);
        let peak = |s: &[f32]| s.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!((peak(&quiet) / peak(&dry) - 0.1).abs() < 0.01, "the gain comes after the synth");

        f.project.remove_fx(Some(track), gain);
        let slot = f.project.tracks[0].fx[0].id;
        f.project.fx_slot_mut(slot).unwrap().params.insert("release_ms".into(), 400.0);
        let options = RenderOptions { start: 0.0, end: 0.5, include_tail: true, sample_rate: SR };
        let rendered = render(&f.project, &f.library, options, |_| true).unwrap();
        assert!(rendered.audio.frames() > S * 6 / 10, "the release is part of the tail");
    }
}
