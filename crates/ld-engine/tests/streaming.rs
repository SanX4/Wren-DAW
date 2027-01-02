//! Long files, which are played from disk instead of memory, must sound exactly
//! as they would from memory.

mod common;

use common::*;
use ld_core::{ClipId, Region};
use ld_engine::{Controller, LiveOptions, Processor, engine};
use std::time::{Duration, Instant};

/// Long enough for the transport's start ramp to finish.
const RAMP: usize = 128;
const BLOCK: usize = 1_024;

fn start(f: &Fixture) -> (Controller, Processor) {
    let (mut controller, processor) = engine(SR);
    assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
    (controller, processor)
}

fn block(processor: &mut Processor) -> Vec<f32> {
    let (mut left, mut right) = (vec![9.0; BLOCK], vec![9.0; BLOCK]);
    processor.process(&mut left, &mut right);
    assert_eq!(left, right);
    left
}

/// Output from the moment the transport starts to move, at several times the
/// speed it would be heard.
fn play(controller: &Controller, processor: &mut Processor, frames: usize) -> Vec<f32> {
    let from = controller.position();
    let began = Instant::now();
    let mut out = block(processor);
    while controller.position() == from {
        assert!(out.iter().all(|&s| s == 0.0), "silent while waiting");
        assert!(began.elapsed() < Duration::from_secs(10), "the transport never started");
        std::thread::sleep(Duration::from_millis(1));
        out = block(processor);
    }
    while out.len() < frames {
        std::thread::sleep(Duration::from_millis(3));
        out.extend(block(processor));
    }
    out.truncate(frames);
    out
}

/// A clip that starts late, is trimmed, faded and cut in two, over a loop.
fn arranged(long: bool) -> Fixture {
    let mut f = Fixture::new();
    let samples = noise(SR as usize * 12, 7);
    let (track, clip): (_, ClipId) = if long { f.long_track_with(samples, 0.5) } else { f.track_with(samples, 0.5) };
    f.project.trim_clip_start(clip, 2.25);
    f.project.set_clip_fades(clip, Some(0.4), Some(0.7));
    let right = f.project.split_clip(clip, 6.0).unwrap();
    f.project.move_clip(right, track, 6.2);
    f.project.loop_region = Some(Region::new(3.0, 8.0));
    f.project.loop_enabled = true;
    f
}

#[test]
fn a_long_file_plays_the_same_as_from_memory_through_splits_and_loops() {
    let play_all = |f: &Fixture| {
        let (mut controller, mut processor) = start(f);
        controller.play();
        // Into the third time round the loop.
        let out = play(&controller, &mut processor, SR as usize * 14);
        assert_eq!(controller.shared().disk_misses(), 0, "the disk thread fell behind");
        out
    };
    let (memory, disk) = (play_all(&arranged(false)), play_all(&arranged(true)));
    assert!(memory.iter().any(|&s| s != 0.0));
    let differs = memory.iter().zip(&disk).position(|(a, b)| a != b);
    assert_eq!(differs, None, "first difference at {differs:?}");
}

#[test]
fn a_long_item_plays_its_quick_version_as_one_in_memory_does() {
    // Faster, slower from a marker on, trimmed and split, over a loop.
    let stretched = |long: bool| {
        let mut f = arranged(long);
        let clips: Vec<ClipId> = f.project.tracks[0].clips.iter().map(|c| c.id).collect();
        assert!(f.project.set_clip_speed(clips[0], 1.7));
        assert!(f.project.set_clip_speed(clips[1], 0.6));
        f.project.add_stretch_marker(clips[1], 7.0);
        f.project.move_stretch_marker(clips[1], 1, 7.4);
        assert!(!f.has_stretched(clips[0]) && !f.has_stretched(clips[1]));
        f
    };
    let play_all = |f: &Fixture| {
        let (mut controller, mut processor) = start(f);
        controller.play();
        let out = play(&controller, &mut processor, SR as usize * 12);
        assert_eq!(controller.shared().disk_misses(), 0, "the disk thread fell behind");
        out
    };
    let (memory, disk) = (play_all(&stretched(false)), play_all(&stretched(true)));
    assert!(memory.iter().filter(|&&s| s != 0.0).count() > SR as usize * 6);
    let differs = memory.iter().zip(&disk).position(|(a, b)| a != b);
    assert_eq!(differs, None, "first difference at {differs:?}");
}

#[test]
fn a_jump_far_into_a_long_file_waits_and_then_plays_from_there() {
    let mut f = Fixture::new();
    let source = ramp(SR as usize * 90);
    f.long_track_with(source.clone(), 0.0);
    let (mut controller, mut processor) = start(&f);
    controller.play();
    play(&controller, &mut processor, 4_000);

    for second in [60, 5, 80] {
        controller.seek(f64::from(second));
        let out = play(&controller, &mut processor, 6_000);
        let from = SR as usize * second as usize;
        assert!(out[RAMP..] == source[from + RAMP..from + 6_000], "wrong audio after jumping to {second} s");
    }
    assert_eq!(controller.shared().disk_misses(), 0);
}

#[test]
fn playing_from_a_cursor_the_engine_was_told_of_starts_at_once() {
    let mut f = Fixture::new();
    let source = ramp(SR as usize * 60);
    f.long_track_with(source.clone(), 0.0);
    let (mut controller, mut processor) = start(&f);
    controller.set_cursor(45.0);
    block(&mut processor);
    // The disk thread has the time a person takes to press Play.
    std::thread::sleep(Duration::from_millis(300));
    controller.seek(45.0);
    controller.play();
    let out = block(&mut processor);
    let from = SR as usize * 45;
    assert_eq!(out[RAMP..], source[from + RAMP..from + BLOCK]);
}

#[test]
fn a_long_file_added_while_playing_comes_in_without_stopping_the_song() {
    let mut f = Fixture::new();
    f.track_with(vec![0.0; SR as usize * 60], 0.0);
    let (mut controller, mut processor) = start(&f);
    controller.play();
    play(&controller, &mut processor, 4_000);

    f.long_track_with(vec![0.25; SR as usize * 60], 0.0);
    assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
    let before = controller.position();
    let began = Instant::now();
    while block(&mut processor)[BLOCK - 1] != 0.25 {
        assert!(began.elapsed() < Duration::from_secs(10), "the new file was never heard");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(controller.position() > before);
}

#[test]
fn exporting_a_long_file_gives_the_same_samples_as_from_memory() {
    // Exports do not loop, and read the whole file themselves.
    let (memory, disk) = (arranged(false).render_to(12.0), arranged(true).render_to(12.0));
    assert!(memory.0.iter().any(|&s| s != 0.0));
    assert!(memory == disk);
}
