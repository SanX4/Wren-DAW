//! Live playback behaviour, driving the processor the way a device would.

mod common;

use common::*;
use ld_core::Region;
use ld_engine::{Controller, LiveOptions, MidiFeed, MonitorFeed, Processor, engine};
use std::collections::BTreeMap;

/// Long enough for the transport's start ramp to finish.
const RAMP: usize = 128;

fn start(f: &Fixture) -> (Controller, Processor) {
    let (mut controller, processor) = engine(SR);
    assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
    (controller, processor)
}

/// Processes in uneven, device-like block sizes.
fn pull(processor: &mut Processor, frames: usize) -> Vec<f32> {
    let mut out = Vec::new();
    for size in [441, 64, 1_024, 7, 480].iter().cycle() {
        let size = (*size).min(frames - out.len());
        let (mut l, mut r) = (vec![9.0; size], vec![9.0; size]);
        processor.process(&mut l, &mut r);
        out.extend(l);
        if out.len() == frames {
            break;
        }
    }
    out
}

#[test]
fn stopped_transport_is_silent_and_does_not_move() {
    let mut f = Fixture::new();
    f.track_with(vec![0.5; 48_000], 0.0);
    let (controller, mut processor) = start(&f);
    assert!(pull(&mut processor, 2_000).iter().all(|&s| s == 0.0));
    assert_eq!(controller.position(), 0.0);
    assert!(!controller.is_playing());
}

#[test]
fn play_seek_and_stop() {
    let mut f = Fixture::new();
    let source = ramp(96_000);
    f.track_with(source.clone(), 0.0);
    let (mut controller, mut processor) = start(&f);

    controller.play();
    let out = pull(&mut processor, 4_000);
    assert!(out[0] < out[200], "starts with a ramp rather than a step");
    assert_eq!(&out[RAMP..], &source[RAMP..4_000]);
    assert!(controller.is_playing());
    assert_eq!(controller.position(), seconds(4_000));

    controller.seek(1.0);
    assert_eq!(controller.position(), 1.0, "visible immediately");
    let out = pull(&mut processor, 1_000);
    assert_eq!(&out[RAMP..], &source[48_000 + RAMP..49_000]);

    controller.stop();
    let out = pull(&mut processor, 2_000);
    assert!(out[1].abs() > 0.3, "fades rather than cutting");
    assert!(out[RAMP..].iter().all(|&s| s == 0.0));
    assert!(!controller.is_playing());
    let stopped_at = controller.position();
    pull(&mut processor, 1_000);
    assert_eq!(controller.position(), stopped_at);
}

#[test]
fn looping_jumps_back_on_the_exact_sample() {
    let mut f = Fixture::new();
    let source = ramp(48_000);
    f.track_with(source.clone(), 0.0);
    // A loop that is no multiple of any block size.
    f.project.loop_region = Some(Region::new(seconds(1_000), seconds(1_777)));
    f.project.loop_enabled = true;
    let (mut controller, mut processor) = start(&f);
    controller.seek(seconds(1_000));
    controller.play();
    let out = pull(&mut processor, 10_000);
    for (i, &s) in out.iter().enumerate().skip(RAMP) {
        assert_eq!(s, source[1_000 + i % 777], "output sample {i}");
    }
}

#[test]
fn a_graph_sent_for_the_loop_takes_over_on_its_first_sample() {
    let mut f = Fixture::new();
    let source = ramp(48_000);
    f.track_with(source.clone(), 0.0);
    f.project.loop_region = Some(Region::new(seconds(1_000), seconds(1_777)));
    f.project.loop_enabled = true;
    let (mut controller, mut processor) = start(&f);
    controller.seek(seconds(1_000));
    controller.play();
    let wraps = controller.shared().loop_wraps();
    let first = pull(&mut processor, 300);

    // The next speed's loop: another stretch of the file, and shorter.
    let mut next = f.project.clone();
    next.loop_region = Some(Region::new(seconds(5_000), seconds(5_500)));
    assert!(controller.update_at_loop(&next, &f.library, LiveOptions::default(), &mut ld_engine::NoPlugins));
    let rest = pull(&mut processor, 3_000);
    let out: Vec<f32> = first.into_iter().chain(rest).collect();
    for (i, &s) in out.iter().enumerate().skip(RAMP) {
        let expected = if i < 777 { source[1_000 + i] } else { source[5_000 + (i - 777) % 500] };
        assert_eq!(s, expected, "output sample {i}");
    }
    assert_eq!(controller.shared().loop_wraps(), wraps + 1 + (3_300 - 777) as u64 / 500);

    // Stopped, it takes over at once.
    controller.stop();
    pull(&mut processor, 2_000);
    assert!(controller.update_at_loop(&f.project, &f.library, LiveOptions::default(), &mut ld_engine::NoPlugins));
    controller.seek(seconds(1_000));
    controller.play();
    let out = pull(&mut processor, 1_000);
    assert_eq!(out[RAMP + 777], source[1_000 + RAMP], "the first loop again");
}

#[test]
fn playing_after_the_loop_runs_on() {
    let mut f = Fixture::new();
    f.track_with(ramp(48_000), 0.0);
    f.project.loop_region = Some(Region::new(0.0, 0.1));
    f.project.loop_enabled = true;
    let (mut controller, mut processor) = start(&f);
    controller.seek(0.5);
    controller.play();
    pull(&mut processor, 2_000);
    assert_eq!(controller.position(), 0.5 + seconds(2_000));
}

#[test]
fn effect_tails_survive_edits() {
    let mut f = Fixture::new();
    let mut click = vec![0.0; 480];
    click[200] = 0.8;
    let (track, _) = f.track_with(click, 0.0);
    let delay = [("time", 100.0), ("feedback", 0.0), ("mix", 50.0)];
    f.project.add_fx(Some(track), "delay", delay.map(|(k, v)| (k.to_string(), v)).into());
    let (mut controller, mut processor) = start(&f);
    controller.play();
    let mut out = pull(&mut processor, 1_000);

    // Edits while the echo is still inside the delay line.
    f.project.set_tempo(90.0);
    f.project.add_track("new");
    f.project.add_fx(None, "gain", BTreeMap::new());
    assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
    out.extend(pull(&mut processor, 1_000));
    f.project.move_track(track, 1);
    assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
    // Several updates before the audio thread runs must not lose the instance.
    for _ in 0..5 {
        assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
    }
    out.extend(pull(&mut processor, 4_000));
    assert!((out[200 + 4_800] - 0.4).abs() < 1.0e-5, "echo: {}", out[5_000]);
}

#[test]
fn a_removed_effect_comes_back_fresh() {
    let mut f = Fixture::new();
    let mut click = vec![0.0; 480];
    click[200] = 0.8;
    let (track, _) = f.track_with(click, 0.0);
    let delay: BTreeMap<String, f32> =
        [("time", 100.0), ("feedback", 0.0), ("mix", 50.0)].map(|(k, v)| (k.to_string(), v)).into();
    f.project.add_fx(Some(track), "delay", delay);
    let (mut controller, mut processor) = start(&f);
    controller.play();
    pull(&mut processor, 1_000);

    let saved = f.project.clone();
    f.project.track_mut(track).unwrap().fx.clear();
    controller.update(&f.project, &f.library, LiveOptions::default());
    // Undo restores the slot with the same id.
    controller.update(&saved, &f.library, LiveOptions::default());
    let out = pull(&mut processor, 6_000);
    assert!(out.iter().all(|&s| s.abs() < 1.0e-6), "no echo from the discarded instance");
}

#[test]
fn fader_moves_are_smoothed() {
    let mut f = Fixture::new();
    f.track_with(vec![0.5; 96_000], 0.0);
    let (mut controller, mut processor) = start(&f);
    controller.play();
    let mut out = pull(&mut processor, 2_000);
    f.project.tracks[0].mute = true;
    controller.update(&f.project, &f.library, LiveOptions::default());
    out.extend(pull(&mut processor, 4_000));
    let biggest_step = out[RAMP..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(biggest_step < 0.005, "muting clicked: step of {biggest_step}");
    assert_eq!(*out.last().unwrap(), 0.0);
}

#[test]
fn the_metronome_clicks_on_the_beat() {
    let f = Fixture::new();
    let (mut controller, mut processor) = engine(SR);
    controller.update(&f.project, &f.library, LiveOptions { metronome: true, ..Default::default() });
    controller.play();
    let out = pull(&mut processor, 100_000);
    // 120 bpm: a beat every 24 000 samples, each click 30 ms long.
    for beat in 1..4 {
        let at = beat * 24_000;
        assert!(out[at - 5_000..at].iter().all(|&s| s == 0.0), "silent before beat {beat}");
        assert!((out[at] - 0.35).abs() < 1.0e-6, "beat {beat} starts on its sample: {}", out[at]);
    }
    // The first beat of a bar is pitched higher: more zero crossings.
    let crossings = |at: usize| out[at..at + 480].windows(2).filter(|w| w[0] * w[1] < 0.0).count();
    assert!(crossings(96_000) > crossings(72_000));
}

#[test]
fn meters_report_each_strip() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(vec![0.5; 48_000], 0.0);
    f.project.track_mut(a).unwrap().pan = 1.0;
    let (b, _) = f.track_with(vec![0.25; 48_000], 0.0);
    let (mut controller, mut processor) = start(&f);
    controller.play();
    pull(&mut processor, 4_000);
    assert_eq!(controller.take_peaks(Some(a)), (0.0, 0.5));
    assert_eq!(controller.take_peaks(Some(b)), (0.25, 0.25));
    assert_eq!(controller.take_peaks(None), (0.25, 0.75));
    assert_eq!(controller.take_peaks(None), (0.0, 0.0), "reading drains the meter");
}

#[test]
fn armed_tracks_monitor_their_input() {
    let mut f = Fixture::new();
    let track = f.project.add_track("Guitar");
    let t = f.project.track_mut(track).unwrap();
    t.armed = true;
    t.monitor = true;
    t.input = ld_core::InputRouting::Mono { channel: 1 };
    let (mut controller, mut processor) = start(&f);
    let (mut tx, rx) = rtrb::RingBuffer::new(8_192);
    controller.set_monitor(Some(MonitorFeed::new(rx, 2)));
    for _ in 0..1_024 {
        tx.push(0.9).unwrap();
        tx.push(0.3).unwrap();
    }
    // Input is heard even while the transport is stopped.
    let out = pull(&mut processor, 441);
    assert!(out.iter().all(|&s| (s - 0.3).abs() < 1.0e-6));
    pull(&mut processor, 1_000);
    assert!(pull(&mut processor, 441).iter().all(|&s| s == 0.0), "no input, no sound");
    controller.set_monitor(None);
    pull(&mut processor, 64);
    controller.collect_garbage();
}

#[test]
fn monitoring_on_one_clock_drops_input_that_piled_up() {
    let mut f = Fixture::new();
    let track = f.project.add_track("Guitar");
    let t = f.project.track_mut(track).unwrap();
    t.armed = true;
    t.monitor = true;
    t.input = ld_core::InputRouting::Mono { channel: 0 };
    // What is heard first, with 1000 frames already waiting and 64 at a time.
    let first_heard = |same_clock: bool| {
        let (mut controller, mut processor) = start(&f);
        let (mut tx, rx) = rtrb::RingBuffer::new(8_192);
        for value in ramp(1_000) {
            tx.push(value).unwrap();
        }
        let feed = MonitorFeed::new(rx, 1);
        controller.set_monitor(Some(if same_clock { feed.same_clock() } else { feed }));
        let (mut left, mut right) = (vec![0.0; 64], vec![0.0; 64]);
        processor.process(&mut left, &mut right);
        left[0]
    };
    let source = ramp(1_000);
    assert_eq!(first_heard(false), source[1_000 - 128], "separate clocks keep a small margin too");
    assert_eq!(first_heard(true), source[1_000 - 64], "only the newest buffer is kept");
}

#[test]
fn a_stalled_device_does_not_lose_state_or_block_the_ui() {
    let mut f = Fixture::new();
    let (track, _) = f.track_with(vec![0.5; 4_800], 0.0);
    f.project.add_fx(Some(track), "gain", [("gain_db".to_string(), -6.020_6)].into());
    let (mut controller, mut processor) = engine(SR);
    // Nothing is processing, so the queue eventually refuses updates.
    let mut accepted = 0;
    while controller.update(&f.project, &f.library, LiveOptions::default()) {
        accepted += 1;
        assert!(accepted < 10_000);
    }
    assert!(controller.play(), "transport commands still fit");
    // When the device returns, the effect is intact.
    let out = pull(&mut processor, 1_000);
    assert!((out[500] - 0.25).abs() < 1.0e-4, "got {}", out[500]);
    assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
}

#[test]
fn a_keyboards_pedal_holds_notes_and_is_recorded_with_them() {
    let mut f = Fixture::new();
    let track = f.project.add_track("keys");
    f.project.set_instrument(track, "synth", None).unwrap();
    f.project.track_mut(track).unwrap().armed = true;
    let (mut controller, mut processor) = start(&f);
    let (mut keys, input) = rtrb::RingBuffer::new(64);
    let (record, mut recorded) = rtrb::RingBuffer::new(64);
    assert!(controller.set_midi(Some(MidiFeed::new(input, record))));

    keys.push([0xB0, 64, 127]).unwrap();
    pull(&mut processor, 256);
    // The pedal is already down when recording starts.
    controller.record_notes();
    keys.push([0x90, 69, 100]).unwrap();
    pull(&mut processor, 4_800);
    keys.push([0x80, 69, 0]).unwrap();
    pull(&mut processor, 48_000);
    let held = pull(&mut processor, 4_800);
    assert!(held.iter().any(|s| s.abs() > 0.01), "the pedal holds the note");

    let messages: Vec<[u8; 3]> = std::iter::from_fn(|| recorded.pop().ok()).map(|r| r.message).collect();
    assert_eq!(messages, [[0xB0, 64, 127], [0x90, 69, 100], [0x80, 69, 0]]);

    keys.push([0xB0, 64, 0]).unwrap();
    pull(&mut processor, 24_000);
    assert!(pull(&mut processor, 1_000).iter().all(|s| s.abs() < 1e-4), "lifted");
}
