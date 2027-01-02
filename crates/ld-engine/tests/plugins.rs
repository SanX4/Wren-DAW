//! How the engine treats plugins: their instances, their delay and what they
//! are told. A stand-in provider makes the plugins, so nothing is loaded.

mod common;

use common::*;
use ld_core::{FxSlot, TrackId};
use ld_dsp::{Effect, Transport};
use ld_engine::render::{RenderError, RenderOptions, prepare, render};
use ld_engine::{EffectProvider, LiveOptions, Supplied, engine};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// What every stand-in instance did, for the test to look at.
#[derive(Default)]
struct Log {
    created: usize,
    dropped: usize,
    transports: Vec<Transport>,
    restarts: usize,
}

/// Delays audio by `delay` samples, and says so.
struct Lag {
    held: Vec<[f32; 2]>,
    next: usize,
    log: Arc<Mutex<Log>>,
    keep_transports: bool,
}

impl Effect for Lag {
    fn set_params(&mut self, _values: &[f32], _tempo_bpm: f64) {}

    fn set_transport(&mut self, transport: &Transport) {
        if self.keep_transports {
            self.log.lock().unwrap().transports.push(*transport);
        }
    }

    fn restart(&mut self) {
        self.log.lock().unwrap().restarts += 1;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.held.is_empty() {
            return;
        }
        for (l, r) in left.iter_mut().zip(right) {
            let [a, b] = std::mem::replace(&mut self.held[self.next], [*l, *r]);
            (*l, *r) = (a, b);
            self.next = (self.next + 1) % self.held.len();
        }
    }
}

impl Drop for Lag {
    fn drop(&mut self) {
        self.log.lock().unwrap().dropped += 1;
    }
}

/// Supplies `test:lag<N>` plugins; every other plugin is "not installed".
#[derive(Default)]
struct Stand {
    log: Arc<Mutex<Log>>,
    /// The instance number each slot currently has.
    instances: HashMap<ld_core::FxId, u64>,
    next: u64,
    keep_transports: bool,
}

impl EffectProvider for Stand {
    fn supply(&mut self, slot: &FxSlot, _sample_rate: u32, running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        let delay: usize = slot.kind.strip_prefix("test:lag")?.parse().ok()?;
        if let Some(&instance) = self.instances.get(&slot.id) {
            if running(instance) {
                return Some(Supplied { instance, effect: None, latency: delay });
            }
        }
        self.next += 1;
        self.instances.insert(slot.id, self.next);
        self.log.lock().unwrap().created += 1;
        let effect = Lag {
            held: vec![[0.0; 2]; delay],
            next: 0,
            log: self.log.clone(),
            keep_transports: self.keep_transports,
        };
        Some(Supplied { instance: self.next, effect: Some(Box::new(effect)), latency: delay })
    }
}

/// Instances made and thrown away so far.
fn counts(log: &Mutex<Log>) -> (usize, usize) {
    let log = log.lock().unwrap();
    (log.created, log.dropped)
}

fn add_plugin(f: &mut Fixture, track: Option<TrackId>, kind: &str) -> ld_core::FxId {
    f.project.add_fx(track, kind, Default::default()).unwrap()
}

fn options(end: f64, include_tail: bool) -> RenderOptions {
    RenderOptions { start: 0.0, end, include_tail, sample_rate: SR }
}

fn render_with(f: &Fixture, stand: &mut Stand, end: f64) -> Vec<f32> {
    let prepared = prepare(&f.project, &f.library, options(end, false), stand).unwrap();
    prepared.run(|_| true).unwrap().audio.left().to_vec()
}

#[test]
fn tracks_stay_in_time_when_plugins_delay_some_of_them() {
    let mut f = Fixture::new();
    let source = noise(4_000, 11);
    let (late, _) = f.track_with(source.clone(), 0.25);
    let (_, _) = f.track_with(source.clone(), 0.25);
    let (middle, _) = f.track_with(source.clone(), 0.25);
    add_plugin(&mut f, Some(late), "test:lag700");
    add_plugin(&mut f, Some(late), "test:lag3");
    add_plugin(&mut f, Some(middle), "test:lag64");
    add_plugin(&mut f, None, "test:lag1000");

    let mut stand = Stand::default();
    let left = render_with(&f, &mut stand, 1.0);

    assert_eq!(left.len(), SR as usize, "the delay is not added to the length");
    let expected: Vec<f32> = source.iter().map(|s| s + s + s).collect();
    for (i, (got, want)) in left[12_000..16_000].iter().zip(&expected).enumerate() {
        assert!((got - want).abs() < 1.0e-6, "sample {i}: {got} against {want}");
    }
    assert!(left[..12_000].iter().chain(&left[16_000..]).all(|&s| s == 0.0));
}

#[test]
fn a_clip_at_the_very_end_is_not_cut_off_by_plugin_delay() {
    let mut f = Fixture::new();
    let source = noise(2_000, 12);
    let (track, _) = f.track_with(source.clone(), 0.0);
    add_plugin(&mut f, Some(track), "test:lag5000");
    let left = render_with(&f, &mut Stand::default(), seconds(2_000));
    assert_eq!(left, source);
}

#[test]
fn a_bypassed_plugin_adds_no_delay() {
    let mut f = Fixture::new();
    let source = noise(1_000, 13);
    let (track, _) = f.track_with(source.clone(), 0.0);
    let plugin = add_plugin(&mut f, Some(track), "test:lag100");
    f.project.fx_slot_mut(plugin).unwrap().bypass = true;
    let (mut controller, mut processor) = engine(SR);
    let mut stand = Stand::default();
    assert!(controller.update_with_plugins(&f.project, &f.library, LiveOptions::default(), &mut stand));
    controller.play();
    let (mut left, mut right) = (vec![0.0; 1_000], vec![0.0; 1_000]);
    processor.process(&mut left, &mut right);
    assert_eq!(controller.shared().plugin_latency(), 0);
    // Past the 128-sample fade-in of the transport, the clip is untouched.
    assert_eq!(&left[200..], &source[200..]);
}

#[test]
fn the_engine_reports_how_far_plugins_delay_the_mix() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(noise(100, 1), 0.0);
    let (b, _) = f.track_with(noise(100, 2), 0.0);
    add_plugin(&mut f, Some(a), "test:lag10");
    add_plugin(&mut f, Some(b), "test:lag30");
    add_plugin(&mut f, None, "test:lag5");
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&f.project, &f.library, LiveOptions::default(), &mut Stand::default()));
    processor.process(&mut [0.0; 64], &mut [0.0; 64]);
    assert_eq!(controller.shared().plugin_latency(), 35, "the slowest track plus the master");
}

#[test]
fn a_plugin_is_created_once_and_follows_the_project() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(noise(100, 1), 0.0);
    let plugin = add_plugin(&mut f, Some(a), "test:lag1");
    let (mut controller, mut processor) = engine(SR);
    let mut stand = Stand::default();
    let log = stand.log.clone();
    let mut run = |f: &Fixture, controller: &mut ld_engine::Controller, stand: &mut Stand| {
        assert!(controller.update_with_plugins(&f.project, &f.library, LiveOptions::default(), stand));
        processor.process(&mut [0.0; 64], &mut [0.0; 64]);
        controller.collect_garbage();
    };

    for volume in 0..20 {
        f.project.track_mut(a).unwrap().volume_db = -(volume as f32);
        run(&f, &mut controller, &mut stand);
    }
    f.project.fx_slot_mut(plugin).unwrap().bypass = true;
    run(&f, &mut controller, &mut stand);
    assert_eq!(counts(&log), (1, 0));

    // A new number from the provider (another project in the same slot) must
    // replace the running instance.
    stand.instances.clear();
    run(&f, &mut controller, &mut stand);
    assert_eq!(counts(&log), (2, 1));

    f.project.remove_fx(Some(a), plugin);
    run(&f, &mut controller, &mut stand);
    assert_eq!(counts(&log), (2, 2));
}

#[test]
fn export_names_the_plugins_it_cannot_load() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(noise(100, 1), 0.0);
    let (b, _) = f.track_with(noise(100, 2), 0.0);
    let missing = add_plugin(&mut f, Some(a), "test:not-installed");
    f.project.fx_slot_mut(missing).unwrap().name = Some("Fancy Amp".into());

    let error = prepare(&f.project, &f.library, options(1.0, false), &mut Stand::default()).err();
    assert_eq!(error, Some(RenderError::MissingPlugins(vec!["Fancy Amp".into()])));
    // Without any plugin support the answer is the same, never a silent mix.
    let error = render(&f.project, &f.library, options(1.0, false), |_| true).err();
    assert_eq!(error, Some(RenderError::MissingPlugins(vec!["Fancy Amp".into()])));

    // It does not matter once nothing of it would be heard.
    f.project.fx_slot_mut(missing).unwrap().bypass = true;
    assert!(render(&f.project, &f.library, options(1.0, false), |_| true).is_ok());
    f.project.fx_slot_mut(missing).unwrap().bypass = false;
    f.project.track_mut(a).unwrap().mute = true;
    assert!(render(&f.project, &f.library, options(1.0, false), |_| true).is_ok());
    f.project.track_mut(a).unwrap().mute = false;
    f.project.track_mut(b).unwrap().solo = true;
    assert!(render(&f.project, &f.library, options(1.0, false), |_| true).is_ok());
}

#[test]
fn plugins_are_told_the_tempo_and_position() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(noise(100, 1), 0.0);
    add_plugin(&mut f, Some(a), "test:lag0");
    f.project.set_tempo(90.0);
    f.project.time_signature = ld_core::TimeSignature { numerator: 6, denominator: 8 };
    let stand = &mut Stand { keep_transports: true, ..Stand::default() };
    let log = stand.log.clone();
    // Eight seconds at 90 BPM is twelve quarter notes; a 6/8 bar holds three.
    let options = RenderOptions { start: 8.0, end: 8.1, include_tail: false, sample_rate: SR };
    prepare(&f.project, &f.library, options, stand).unwrap().run(|_| true).unwrap();
    let log = log.lock().unwrap();
    let first = log.transports.first().unwrap();
    assert!(first.playing && !first.recording);
    assert_eq!((first.tempo_bpm, first.numerator, first.denominator), (90.0, 6, 8));
    assert_eq!(first.sample, 8 * i64::from(SR));
    assert!((first.quarters - 12.0).abs() < 1.0e-9);
    assert!((first.bar_start_quarters - 12.0).abs() < 1.0e-9);
    assert_eq!(first.bar, 4);
    let second = log.transports[1];
    assert_eq!(second.sample, first.sample + 512);
    assert!((second.bar_start_quarters - 12.0).abs() < 1.0e-9);
}

#[test]
fn plugins_are_told_the_tempo_in_force_through_tempo_changes() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(noise(100, 1), 0.0);
    add_plugin(&mut f, Some(a), "test:lag0");
    // 120 BPM for 8 quarter notes (four seconds), then 60.
    f.project.put_tempo_change(8.0, 60.0);
    let stand = &mut Stand { keep_transports: true, ..Stand::default() };
    let log = stand.log.clone();
    let options = RenderOptions { start: 6.0, end: 6.1, include_tail: false, sample_rate: SR };
    prepare(&f.project, &f.library, options, stand).unwrap().run(|_| true).unwrap();
    let log = log.lock().unwrap();
    let first = log.transports.first().unwrap();
    assert_eq!(first.tempo_bpm, 60.0);
    assert!((first.quarters - 10.0).abs() < 1.0e-9, "{}", first.quarters);
    assert!((first.bar_start_quarters - 8.0).abs() < 1.0e-9);
}

#[test]
fn a_restart_reaches_the_plugins_it_names_and_no_others() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(noise(100, 1), 0.0);
    let (b, _) = f.track_with(noise(100, 2), 0.0);
    let first = add_plugin(&mut f, Some(a), "test:lag1");
    let second = add_plugin(&mut f, Some(b), "test:lag1");
    let on_master = add_plugin(&mut f, None, "test:lag2");
    let (mut controller, mut processor) = engine(SR);
    let mut stand = Stand::default();
    let log = stand.log.clone();
    assert!(controller.update_with_plugins(&f.project, &f.library, LiveOptions::default(), &mut stand));
    processor.process(&mut [0.0; 64], &mut [0.0; 64]);
    assert_eq!(log.lock().unwrap().restarts, 0);

    // Stopped, as while a guitar is only being listened to.
    assert!(controller.restart_effects(&[first, second]));
    processor.process(&mut [0.0; 64], &mut [0.0; 64]);
    assert_eq!(log.lock().unwrap().restarts, 2);
    assert!(controller.restart_effects(&[on_master]));
    processor.process(&mut [0.0; 64], &mut [0.0; 64]);
    assert_eq!(log.lock().unwrap().restarts, 3);
}

#[test]
fn plugins_are_told_the_bar_through_signature_changes_and_gradual_tempo() {
    let mut f = Fixture::new();
    let (a, _) = f.track_with(noise(100, 1), 0.0);
    add_plugin(&mut f, Some(a), "test:lag0");
    // Two bars of 4/4 (eight quarter notes, four seconds), then 7/8.
    f.project.put_signature_change(2, ld_core::TimeSignature { numerator: 7, denominator: 8 });
    f.project.put_tempo_change(8.0, 60.0);
    f.project.put_tempo_change(17.0, 120.0);
    f.project.set_tempo_gradual(1, true);
    let stand = &mut Stand { keep_transports: true, ..Stand::default() };
    let log = stand.log.clone();
    // From 60 to 120 over nine quarter notes takes six seconds; three seconds
    // in it is at 90, after 3.75 of them: in the second bar of 7/8.
    let options = RenderOptions { start: 7.0, end: 7.1, include_tail: false, sample_rate: SR };
    prepare(&f.project, &f.library, options, stand).unwrap().run(|_| true).unwrap();
    let log = log.lock().unwrap();
    let first = log.transports.first().unwrap();
    assert_eq!((first.numerator, first.denominator, first.bar), (7, 8, 3));
    assert!((first.tempo_bpm - 90.0).abs() < 1.0e-9, "{}", first.tempo_bpm);
    assert!((first.quarters - 11.75).abs() < 1.0e-9, "{}", first.quarters);
    assert!((first.bar_start_quarters - 11.5).abs() < 1.0e-9);
}
