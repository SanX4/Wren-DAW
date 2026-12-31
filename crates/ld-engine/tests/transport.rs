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
    assert_eq!(controller.shared().loop_switched_at(), wraps + 1, "it says the time round it took over at");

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
    assert!(controller.set_midi(0, "Keys", Some(MidiFeed::new(input, record))));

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

/// A keyboard plugged into input `slot` under `name`: what is played on it,
/// and what is recorded from it.
fn keyboard(controller: &mut Controller, slot: usize, name: &str) -> (rtrb::Producer<[u8; 3]>, rtrb::Consumer<ld_engine::RecordedMidi>) {
    let (keys, input) = rtrb::RingBuffer::new(64);
    let (record, recorded) = rtrb::RingBuffer::new(64);
    assert!(controller.set_midi(slot, name, Some(MidiFeed::new(input, record))));
    (keys, recorded)
}

#[test]
fn a_track_hears_only_the_keyboard_it_listens_to_and_each_is_recorded() {
    let mut f = Fixture::new();
    let track = f.project.add_track("keys");
    f.project.set_instrument(track, "synth", None).unwrap();
    f.project.track_mut(track).unwrap().armed = true;
    f.project.track_mut(track).unwrap().midi_input = Some("Left".into());
    let (mut controller, mut processor) = start(&f);
    let (mut left, mut from_left) = keyboard(&mut controller, 0, "Left");
    let (mut right, mut from_right) = keyboard(&mut controller, 1, "Right");
    assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
    pull(&mut processor, 256);

    controller.record_notes();
    right.push([0x90, 69, 100]).unwrap();
    assert!(loudest(&pull(&mut processor, 4_800)) < 1e-4, "the other keyboard is not heard on it");
    left.push([0x90, 72, 100]).unwrap();
    assert!(loudest(&pull(&mut processor, 4_800)) > 0.01);

    let from_left: Vec<_> = std::iter::from_fn(|| from_left.pop().ok()).map(|r| (r.input, r.message)).collect();
    let from_right: Vec<_> = std::iter::from_fn(|| from_right.pop().ok()).map(|r| (r.input, r.message)).collect();
    assert_eq!(from_left, [(0, [0x90, 72, 100])]);
    assert_eq!(from_right, [(1, [0x90, 69, 100])], "every keyboard is recorded");

    // A track that listens to every keyboard hears both, as before.
    f.project.track_mut(track).unwrap().midi_input = None;
    assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
    right.push([0x80, 72, 0]).unwrap();
    left.push([0x80, 72, 0]).unwrap();
    pull(&mut processor, 48_000);
    right.push([0x90, 60, 100]).unwrap();
    assert!(loudest(&pull(&mut processor, 4_800)) > 0.01);
}

#[test]
fn notes_recorded_round_a_loop_say_which_time_round_they_were_played() {
    let mut f = Fixture::new();
    let track = f.project.add_track("keys");
    f.project.set_instrument(track, "synth", None).unwrap();
    f.project.track_mut(track).unwrap().armed = true;
    f.project.loop_region = Some(ld_core::Region::new(0.0, 1.0));
    f.project.loop_enabled = true;
    let (mut controller, mut processor) = start(&f);
    let (mut keys, mut recorded) = keyboard(&mut controller, 0, "Keys");
    pull(&mut processor, 256);
    keys.push([0xB0, 64, 127]).unwrap();
    pull(&mut processor, 256);
    controller.record_notes();
    keys.push([0x90, 60, 100]).unwrap();
    pull(&mut processor, SR as usize / 2);
    pull(&mut processor, SR as usize * 3 / 4);
    keys.push([0x90, 62, 100]).unwrap();
    pull(&mut processor, 4_800);
    let laps: Vec<_> = std::iter::from_fn(|| recorded.pop().ok()).map(|r| (r.lap, r.message)).collect();
    assert_eq!(
        laps,
        [(0, [0xB0, 64, 127]), (0, [0x90, 60, 100]), (1, [0xB0, 64, 127]), (1, [0x90, 62, 100])],
        "the pedal still down is recorded again at the start of the next time round"
    );
    assert_eq!(controller.shared().capture_laps(), 1, "gone round once since recording began");
}

#[test]
fn a_stretched_item_plays_a_quick_version_until_its_copy_is_made_but_never_in_an_export() {
    let mut f = Fixture::new();
    let ramp: Vec<f32> = (0..SR as usize).map(|i| i as f32 / SR as f32).collect();
    let (_, clip) = f.track_with(ramp.clone(), 0.0);
    assert!(f.project.set_clip_speed(clip, 2.0));
    let (mut controller, mut processor) = start(&f);
    controller.play();
    let out = pull(&mut processor, 12_000);
    // Read twice as fast: at the right time, at a higher pitch.
    for i in [4_000, 9_000, 11_999] {
        assert!((out[i] - ramp[2 * i]).abs() < 1.0e-6, "at {i}: {} for {}", out[i], ramp[2 * i]);
    }
    // Half a second long: it ends where the item does, before the file's end.
    let rest = pull(&mut processor, 12_000);
    assert!((rest[11_999] - ramp[47_998]).abs() < 1.0e-6);
    assert!(pull(&mut processor, 1_000).iter().all(|&s| s == 0.0), "and nothing after it");
    let options = ld_engine::render::RenderOptions { start: 0.0, end: 0.5, include_tail: false, sample_rate: SR };
    let export = ld_engine::render::render(&f.project, &f.library, options, |_| true);
    assert!(export.is_err(), "an export waits for the real copy and plays no stand-in");
}

#[test]
fn the_quick_version_follows_stretch_markers() {
    let mut f = Fixture::new();
    let ramp: Vec<f32> = (0..SR as usize).map(|i| i as f32 / SR as f32).collect();
    let (_, clip) = f.track_with(ramp.clone(), 0.0);
    f.project.add_stretch_marker(clip, 0.5);
    f.project.move_stretch_marker(clip, 1, 0.75);
    let (mut controller, mut processor) = start(&f);
    controller.play();
    let out = pull(&mut processor, SR as usize);
    let item = f.project.clip(clip).unwrap();
    for i in [3_000, 30_000, 37_000, 40_000, 47_000] {
        let heard = item.source_time(i as f64 / f64::from(SR)) as f32;
        assert!((out[i] - heard).abs() < 1.0e-4, "at {i}: {} for {heard}", out[i]);
    }
}

#[test]
fn with_tempo_changes_playback_and_export_agree_to_the_sample() {
    let mut f = Fixture::new();
    // An audio item with a stretch marker, once its copy is made.
    let (_, audio) = f.track_with(noise(SR as usize, 3), 0.25);
    f.project.add_stretch_marker(audio, 0.75);
    f.project.move_stretch_marker(audio, 1, 0.85);
    // A synth playing a MIDI item that follows the tempo, faster and faded.
    let keys = f.project.add_track("keys");
    f.project.set_instrument(keys, "synth", None);
    let notes = (0..12).map(|i| ld_core::Note { pitch: 48 + i, velocity: 100, start: f64::from(i) * 0.1, length: 0.08 });
    let midi = f.project.add_midi_clip_with(keys, 0.2, 1.2, "keys".into(), notes.collect()).unwrap();
    f.project.clip_mut(midi).unwrap().follows_tempo = true;
    f.project.put_tempo_change(1.0, 90.0);
    f.project.put_tempo_change(3.0, 150.0);
    f.project.set_clip_speed(midi, 1.25);
    f.project.set_clip_fades(midi, Some(0.2), Some(0.2));
    f.make_stretched();
    assert!(f.has_stretched(audio));

    let length = 2 * SR as usize;
    let (exported, _) = f.render_to(2.0);
    let (mut controller, mut processor) = start(&f);
    controller.play();
    let live = pull(&mut processor, length);
    assert!(live[RAMP..].iter().any(|&s| s.abs() > 0.01), "something plays");
    assert_eq!(live[RAMP..], exported[RAMP..length]);
}

fn settings(pairs: &[(&str, f32)]) -> BTreeMap<String, f32> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

fn loudest(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |m, s| m.max(s.abs()))
}

// Effects that hear nothing rest, so a big song costs little while stopped.
// These check that resting never changes what is heard.

#[test]
fn a_long_echo_still_comes_after_the_sound_stops() {
    let mut f = Fixture::new();
    let mut burst = vec![0.5; SR as usize / 10];
    burst.extend(vec![0.0; SR as usize * 3]);
    let (track, _) = f.track_with(burst, 0.0);
    let delay = f.project.add_fx(Some(track), "delay", settings(&[("time", 2000.0), ("feedback", 0.0), ("mix", 100.0)])).unwrap();
    assert!(f.project.fx_slot(delay).is_some());
    let (mut controller, mut processor) = start(&f);
    controller.play();
    let out = pull(&mut processor, SR as usize * 5 / 2);
    let at = 2 * SR as usize;
    assert!(loudest(&out[at - 2_000..at - 100]) < 1e-4, "nothing between the sound and its echo");
    assert!(loudest(&out[at + 100..at + 4_000]) > 0.2, "the echo two seconds later");
}

#[test]
fn sound_after_a_long_silence_starts_on_its_exact_sample() {
    let mut f = Fixture::new();
    let (track, _) = f.track_with(vec![0.5; SR as usize], 3.0);
    f.project.add_fx(Some(track), "gain", BTreeMap::new()).unwrap();
    let (mut controller, mut processor) = start(&f);
    controller.play();
    let out = pull(&mut processor, SR as usize * 7 / 2);
    let at = 3 * SR as usize;
    assert!(loudest(&out[..at]) == 0.0);
    assert_eq!(out[at], 0.5, "the first sample after three silent seconds");
}

#[test]
fn a_held_sample_plays_on_after_a_silent_stretch_in_it() {
    let mut f = Fixture::new();
    // A blip, a second and a half of nothing, and another blip.
    let blip = |n: usize| (0..n).map(|i| (i as f32 * 0.06).sin() * 0.5).collect::<Vec<f32>>();
    let mut sound = blip(SR as usize / 5);
    sound.extend(vec![0.0; SR as usize * 3 / 2]);
    sound.extend(blip(SR as usize / 5));
    let (holder, clip) = f.track_with(sound, 0.0);
    let media = f.project.clip(clip).unwrap().source.media();
    f.project.remove_track(holder);
    let track = f.project.add_track("sampler");
    let sampler = f.project.set_instrument(track, "sampler", None).unwrap();
    f.project.fx_slot_mut(sampler).unwrap().sample = media;
    let note = ld_core::Note { pitch: 60, velocity: 127, start: 0.0, length: 3.0 };
    f.project.add_midi_clip_with(track, 0.0, 3.0, "m".into(), vec![note]).unwrap();
    let (mut controller, mut processor) = start(&f);
    controller.play();
    let out = pull(&mut processor, SR as usize * 5 / 2);
    let second = SR as usize * 17 / 10;
    assert!(loudest(&out[second - 4_000..second - 500]) < 1e-4);
    assert!(loudest(&out[second + 500..second + 4_000]) > 0.2, "the second blip, while the key is still down");
}
