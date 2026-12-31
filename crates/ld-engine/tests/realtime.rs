//! The audio callback must never allocate or free memory: either can block for
//! long enough to cause an audible dropout. This test replaces the allocator
//! with one that counts both while the processor is running.

mod common;

use common::*;
use ld_core::{AutoTarget, FxSlot, InputRouting, Region, TrackId};
use ld_dsp::Effect;
use ld_engine::practice::{ClickSound, StepUnit, Subdivision, Trainer};
use ld_engine::{EffectProvider, LiveOptions, MonitorFeed, PracticeSettings, Processor, Supplied, engine};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;

static VIOLATIONS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static WATCHED: Cell<bool> = const { Cell::new(false) };
}

fn note() {
    if WATCHED.try_with(Cell::get).unwrap_or(false) {
        VIOLATIONS.fetch_add(1, Ordering::SeqCst);
    }
}

// SAFETY: every call is forwarded unchanged to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note();
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn watched(processor: &mut Processor, left: &mut [f32], right: &mut [f32]) {
    WATCHED.with(|w| w.set(true));
    processor.process(left, right);
    WATCHED.with(|w| w.set(false));
}

/// A plugin that delays audio, so the engine has delay to make up for.
struct Lag(Vec<f32>, usize);

impl Effect for Lag {
    fn set_params(&mut self, _values: &[f32], _tempo_bpm: f64) {}

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            std::mem::swap(l, &mut self.0[self.1]);
            std::mem::swap(r, &mut self.0[self.1 + 1]);
            self.1 = (self.1 + 2) % self.0.len();
        }
    }
}

/// `test:lag<N>` plugins, one instance for each slot.
#[derive(Default)]
struct Lags(std::collections::HashSet<ld_core::FxId>);

impl EffectProvider for Lags {
    fn supply(&mut self, slot: &FxSlot, _rate: u32, running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        let latency: usize = slot.kind.strip_prefix("test:lag")?.parse().ok()?;
        let new = !(self.0.contains(&slot.id) && running(1));
        self.0.insert(slot.id);
        let effect = new.then(|| Box::new(Lag(vec![0.0; latency * 2], 0)) as Box<dyn Effect>);
        Some(Supplied { instance: 1, effect, latency })
    }
}

#[test]
fn the_audio_callback_never_allocates_or_frees() {
    // Proves the detector works before relying on it.
    WATCHED.with(|w| w.set(true));
    drop(std::hint::black_box(vec![0_u8; 64]));
    WATCHED.with(|w| w.set(false));
    assert!(VIOLATIONS.swap(0, Ordering::SeqCst) >= 2);

    let mut f = Fixture::new();
    for i in 0..8 {
        let (track, clip) = f.track_with(noise(48_000, i + 1), f64::from(i) * 0.01);
        f.project.set_clip_fades(clip, Some(0.05), Some(0.05));
        for spec in ld_dsp::EFFECTS {
            f.project.add_fx(Some(track), spec.kind, spec.default_params());
        }
        let t = f.project.track_mut(track).unwrap();
        t.armed = true;
        // Half are not monitored, so they are held back to line up.
        t.monitor = i % 2 == 0;
        t.input = InputRouting::Stereo { first_channel: 0 };
    }
    // A long file, read from disk while all this goes on.
    f.long_track_with(noise(48_000 * 4, 99), 0.0);
    let first = f.project.tracks[0].id;
    f.project.add_fx(Some(first), "test:lag900", Default::default());
    f.project.add_fx(None, "test:lag40", Default::default());
    f.project.add_fx(None, "limiter", Default::default());
    // Routing: a bus, sends before and after the fader, and keys.
    let ids: Vec<TrackId> = f.project.tracks.iter().map(|t| t.id).collect();
    assert!(f.project.set_track_output(ids[2], Some(ids[3])));
    assert!(f.project.add_send(ids[4], ids[3]));
    f.project.send_mut(ids[4], ids[3]).unwrap().pre_fader = true;
    assert!(f.project.add_send(ids[0], ids[3]));
    let compressor = |p: &ld_core::Project, t: TrackId| p.track(t).unwrap().fx.iter().find(|s| s.kind == "compressor").unwrap().id;
    assert!(f.project.set_fx_sidechain(compressor(&f.project, ids[3]), Some(ids[5])));
    let master_compressor = f.project.add_fx(None, "compressor", Default::default()).unwrap();
    assert!(f.project.set_fx_sidechain(master_compressor, Some(ids[6])));
    // An armed instrument track: notes from a MIDI item and from a keyboard.
    let keys = f.project.add_track("keys");
    f.project.set_instrument(keys, "synth", None);
    f.project.track_mut(keys).unwrap().armed = true;
    let notes = (0..300).map(|i| ld_core::Note { pitch: 30 + (i % 60) as u8, velocity: 100, start: f64::from(i) * 0.0015, length: 0.04 });
    f.project.add_midi_clip_with(keys, 0.05, 1.0, "keys".into(), notes.collect()).unwrap();
    f.project.loop_region = Some(Region::new(0.1, 0.35));
    f.project.loop_enabled = true;
    // Automation of volume, pan, a send, the master and effect settings.
    for (time, value) in [(0.0, 0.2), (0.15, 0.9), (0.3, 0.4)] {
        for target in [AutoTarget::Volume, AutoTarget::Pan, AutoTarget::Send { target: ids[3] }] {
            f.project.add_auto_point(Some(ids[0]), &target, time, value).unwrap();
        }
        for slot in f.project.tracks[4].fx.clone() {
            let Some(spec) = ld_dsp::find(&slot.kind) else { continue };
            // Switches and lists too, which go in steps.
            for param in spec.params {
                let target = AutoTarget::Param { fx: slot.id, param: param.id.to_string() };
                f.project.add_auto_point(Some(ids[4]), &target, time, value).unwrap();
            }
        }
        f.project.add_auto_point(None, &AutoTarget::Volume, time, value).unwrap();
        let limiter = AutoTarget::Param { fx: f.project.master.fx[1].id, param: "ceiling".into() };
        f.project.add_auto_point(None, &limiter, time, value).unwrap();
    }
    // Bent lines.
    for target in [AutoTarget::Volume, AutoTarget::Pan] {
        f.project.set_auto_bend(Some(ids[0]), &target, 0, 0.7);
        f.project.set_auto_bend(Some(ids[0]), &target, 1, -0.4);
    }

    let (mut controller, mut processor) = engine(SR);
    let options = LiveOptions { metronome: true, ..Default::default() };
    let (mut left, mut right) = (vec![0.0; 1_900], vec![0.0; 1_900]);
    let (mut input, feed) = rtrb::RingBuffer::new(65_536);

    let mut lags = Lags::default();
    controller.update_with_plugins(&f.project, &f.library, options, &mut lags);
    controller.set_monitor(Some(MonitorFeed::new(feed, 2)));
    let (mut keyboard, keys_in) = rtrb::RingBuffer::new(1_024);
    let (keys_out, mut recorded) = rtrb::RingBuffer::new(1_024);
    controller.set_midi(0, "Keys", Some(ld_engine::MidiFeed::new(keys_in, keys_out)));
    controller.play();
    // The practice click runs alongside, with the Speed Trainer stepping fast.
    let mut practice = PracticeSettings {
        bpm: 280.0,
        subdivision: Subdivision::Sixteenths,
        trainer: Trainer { enabled: true, start_bpm: 200.0, target_bpm: 300.0, step_bpm: 7.0, every: 1, unit: StepUnit::Bars },
        ..Default::default()
    };
    controller.set_practice(practice);
    controller.practice_start();

    let mut extra = None;
    for round in 0..60 {
        // The UI side may allocate freely between callbacks.
        match round {
            10 => {
                extra = Some(f.project.add_track("late"));
                assert!(f.project.set_track_output(ids[1], extra));
                assert!(f.project.add_send(ids[7], extra.unwrap()));
            }
            20 => {
                f.project.tracks[0].fx.remove(2);
                f.project.tracks[1].volume_db = -12.0;
            }
            22 => {
                // Tempo changes, a MIDI item that follows them, faster and
                // faded, and an audio item on its quick version, with markers.
                let midi = f.project.tracks.iter().flat_map(|t| &t.clips).find(|c| c.is_midi()).unwrap().id;
                f.project.clip_mut(midi).unwrap().follows_tempo = true;
                f.project.put_tempo_change(0.5, 90.0);
                f.project.put_tempo_change(1.5, 150.0);
                f.project.set_clip_speed(midi, 1.5);
                f.project.set_clip_fades(midi, Some(0.1), Some(0.1));
                let audio = f.project.tracks[5].clips[0].id;
                f.project.set_clip_speed(audio, 0.8);
                f.project.add_stretch_marker(audio, 0.5);
                f.project.move_stretch_marker(audio, 1, 0.55);
            }
            25 => {
                f.project.add_fx(extra, "reverb", Default::default());
            }
            27 => {
                // The real copy arrives while playing.
                f.make_stretched();
            }
            33 => {
                let (_pads, pads_in) = rtrb::RingBuffer::new(64);
                let (pads_out, _pads_recorded) = rtrb::RingBuffer::new(64);
                controller.set_midi(1, "Pads", Some(ld_engine::MidiFeed::new(pads_in, pads_out)));
            }
            30 => {
                f.project.remove_track(extra.unwrap());
            }
            35 => {
                // A different delay: new delay lines replace the old ones.
                let second = f.project.tracks[1].id;
                f.project.add_fx(Some(second), "test:lag2000", Default::default());
            }
            15 => {
                practice.trainer.unit = StepUnit::Seconds;
                practice.sound = ClickSound::Wood;
                controller.set_practice(practice);
            }
            40 => {
                controller.seek(0.2);
                controller.practice_stop();
            }
            42 => {
                practice.trainer.enabled = false;
                controller.set_practice(practice);
                controller.practice_start();
            }
            45 => {
                controller.stop();
            }
            50 => {
                controller.play();
                controller.set_monitor(None);
            }
            _ => {}
        }
        if round % 3 == 0 || (10..=36).contains(&round) {
            assert!(controller.update_with_plugins(&f.project, &f.library, options, &mut lags));
        }
        // Includes a backlog large enough to be skipped.
        for _ in 0..if round % 7 == 0 { 6_000 } else { 1_000 } {
            let _ = input.push(0.01);
        }
        for pitch in 50..70 {
            let _ = keyboard.push(if round % 2 == 0 { [0x90, pitch, 90] } else { [0x80, pitch, 0] });
        }
        while recorded.pop().is_ok() {}
        // Gives the disk thread time to keep up.
        std::thread::sleep(std::time::Duration::from_millis(2));
        let size = [480, 1_900, 1, 513][round % 4];
        watched(&mut processor, &mut left[..size], &mut right[..size]);
        assert!(left[..size].iter().all(|s| s.is_finite()));
    }

    assert!(controller.position() > 0.1, "the transport ran");
    assert_eq!(VIOLATIONS.load(Ordering::SeqCst), 0, "the audio thread touched the allocator");
}

#[test]
fn a_busy_session_renders_faster_than_real_time() {
    let mut f = Fixture::new();
    for i in 0..16 {
        let (track, _) = f.track_with(noise(SR as usize * 2, i + 1), 0.0);
        for kind in ["eq", "compressor", "reverb"] {
            f.project.add_fx(Some(track), kind, Default::default());
        }
    }
    let began = std::time::Instant::now();
    f.render_to(2.0);
    let took = began.elapsed().as_secs_f64();
    println!("16 tracks, 48 effects: 2 s of audio in {took:.3} s");
    assert!(took < 2.0, "too slow to play live: {took:.3} s for 2 s of audio");
}
