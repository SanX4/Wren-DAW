//! Buses, sends and sidechains, checked sample by sample in exports.

mod common;

use common::*;
use ld_core::{FxSlot, Project, TrackId};
use ld_dsp::Effect;
use ld_engine::render::{RenderOptions, prepare, render};
use ld_engine::{EffectProvider, Supplied};
use std::collections::BTreeMap;

fn params(pairs: &[(&str, f32)]) -> BTreeMap<String, f32> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

/// Exactly half the level.
const MINUS_6_DB: f32 = -6.020_6;

fn assert_near(actual: f32, expected: f32, what: &str) {
    assert!((actual - expected).abs() < 1.0e-4, "{what}: {actual}, expected {expected}");
}

#[test]
fn a_track_played_into_another_goes_through_it() {
    let mut f = Fixture::new();
    let (source, _) = f.track_with(vec![0.25; 4_800], 0.0);
    let bus = f.project.add_track("Bus");
    f.project.add_fx(Some(bus), "gain", params(&[("gain_db", MINUS_6_DB)]));
    let (left, _) = f.render_to(0.1);
    assert_near(left[100], 0.25, "into the master, the bus's effects are not heard");
    assert!(f.project.set_track_output(source, Some(bus)));
    let (left, right) = f.render_to(0.1);
    assert_near(left[100], 0.125, "through the bus's effects");
    assert_eq!(left, right);
    f.project.track_mut(bus).unwrap().volume_db = -90.0;
    let (left, _) = f.render_to(0.1);
    assert!(left.iter().all(|&s| s == 0.0), "and its fader");
}

#[test]
fn sends_copy_the_sound_before_or_after_the_fader() {
    let mut f = Fixture::new();
    let (source, _) = f.track_with(vec![0.25; 4_800], 0.0);
    let bus = f.project.add_track("Bus");
    assert!(f.project.add_send(source, bus));
    f.project.send_mut(source, bus).unwrap().volume_db = MINUS_6_DB;
    let (left, _) = f.render_to(0.1);
    assert_near(left[100], 0.25 + 0.125, "the track itself, and the send");

    f.project.track_mut(source).unwrap().volume_db = -90.0;
    let (left, _) = f.render_to(0.1);
    assert!(left.iter().all(|&s| s == 0.0), "a post-fader send follows the fader");
    f.project.send_mut(source, bus).unwrap().pre_fader = true;
    let (left, _) = f.render_to(0.1);
    assert_near(left[100], 0.125, "a pre-fader send does not");

    f.project.track_mut(source).unwrap().mute = true;
    let (left, _) = f.render_to(0.1);
    assert!(left.iter().all(|&s| s == 0.0), "mute silences the sends too");
}

#[test]
fn solo_and_mute_follow_the_routing() {
    let mut f = Fixture::new();
    let (guitar, _) = f.track_with(vec![0.25; 4_800], 0.0);
    let (drums, _) = f.track_with(vec![0.125; 4_800], 0.0);
    let bus = f.project.add_track("Bus");
    f.project.set_track_output(guitar, Some(bus));
    f.project.track_mut(guitar).unwrap().solo = true;
    let (left, _) = f.render_to(0.1);
    assert_near(left[100], 0.25, "the soloed track is heard through its bus, the drums are not");
    f.project.track_mut(guitar).unwrap().solo = false;
    f.project.track_mut(bus).unwrap().solo = true;
    let (left, _) = f.render_to(0.1);
    assert_near(left[100], 0.25, "soloing the bus keeps what plays into it");
    f.project.track_mut(bus).unwrap().solo = false;
    f.project.track_mut(bus).unwrap().mute = true;
    let (left, _) = f.render_to(0.1);
    assert_near(left[100], 0.125, "muting the bus mutes what plays into it");
    let _ = drums;
}

/// A loud track that is muted still turns another one down through a keyed
/// compressor, and its own effects shape the key even in an export.
#[test]
fn a_key_ducks_another_track_even_when_muted() {
    let mut f = Fixture::new();
    let half = 24_000;
    // About -34 dBFS, under the threshold.
    let (pad, _) = f.track_with(vec![0.02; half * 2], 0.0);
    // Also under the threshold, until its own gain lifts it.
    let (kick, _) = f.track_with(vec![0.02; half], 0.5);
    f.project.add_fx(Some(kick), "gain", params(&[("gain_db", 20.0)]));
    f.project.track_mut(kick).unwrap().mute = true;
    let compressor = f
        .project
        .add_fx(Some(pad), "compressor", params(&[("threshold", -30.0), ("ratio", 20.0), ("attack", 0.1), ("release", 5.0), ("knee", 0.0)]))
        .unwrap();
    let (left, _) = f.render_to(1.0);
    assert_near(left[half + 12_000], 0.02, "the pad itself is quiet enough to pass");

    assert!(f.project.set_fx_sidechain(compressor, Some(kick)));
    let (left, _) = f.render_to(1.0);
    assert_eq!(left[12_000], 0.02, "while the key is silent nothing changes");
    assert!(left[half + 12_000] < 0.005, "the key turns the pad down: {}", left[half + 12_000]);

    f.project.track_mut(kick).unwrap().fx.clear();
    let (left, _) = f.render_to(1.0);
    assert_near(left[half + 12_000], 0.02, "without the gain the key is under the threshold");
}

/// Delays audio by `N` samples for `test:lag<N>`, and says so.
struct Lag(Vec<[f32; 2]>, usize);

impl Effect for Lag {
    fn set_params(&mut self, _values: &[f32], _tempo_bpm: f64) {}

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            let [a, b] = std::mem::replace(&mut self.0[self.1], [*l, *r]);
            (*l, *r) = (a, b);
            self.1 = (self.1 + 1) % self.0.len();
        }
    }
}

struct Lags;

impl EffectProvider for Lags {
    fn supply(&mut self, slot: &FxSlot, _rate: u32, _running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        let delay: usize = slot.kind.strip_prefix("test:lag")?.parse().ok()?;
        Some(Supplied { instance: slot.id.0, effect: Some(Box::new(Lag(vec![[0.0; 2]; delay], 0))), latency: delay })
    }
}

fn render_with_lags(project: &Project, library: &ld_engine::MediaLibrary, end: f64) -> Vec<f32> {
    let options = RenderOptions { start: 0.0, end, include_tail: false, sample_rate: SR };
    let rendered = prepare(project, library, options, &mut Lags).unwrap().run(|_| true).unwrap();
    rendered.audio.left().to_vec()
}

fn impulse(at: usize, level: f32) -> Vec<f32> {
    let mut samples = vec![0.0; at + 1];
    samples[at] = level;
    samples
}

#[test]
fn plugin_delay_is_made_up_along_every_way() {
    let mut f = Fixture::new();
    let (slow, _) = f.track_with(impulse(1_000, 0.4), 0.0);
    let (plain, _) = f.track_with(impulse(1_000, 0.1), 0.0);
    let bus = f.project.add_track("Bus");
    f.project.add_fx(Some(slow), "test:lag100", BTreeMap::new());
    f.project.add_fx(Some(bus), "test:lag50", BTreeMap::new());
    f.project.set_track_output(slow, Some(bus));
    // The plain track goes both straight to the master and through the bus.
    f.project.add_send(plain, bus);
    // A track with clips of its own that others also play into.
    f.clip_on(bus, impulse(1_000, 0.05), 0.0);
    let left = render_with_lags(&f.project, &f.library, 0.1);
    assert_near(left[1_000], 0.4 + 0.1 + 0.1 + 0.05, "everything lands on the same sample");
    let elsewhere: f32 = left.iter().enumerate().filter(|(i, _)| *i != 1_000).map(|(_, s)| s.abs()).sum();
    assert_eq!(elsewhere, 0.0);
}

#[test]
fn a_key_is_lined_up_with_the_audio_it_drives() {
    // The key goes through a slower chain than the audio it drives, so the
    // audio cannot wait for it; the other way round, the key is held back.
    let mut f = Fixture::new();
    let (target, _) = f.track_with(vec![0.05; 4_800], 0.0);
    let (key, _) = f.track_with(impulse(1_000, 1.0), 0.0);
    f.project.add_fx(Some(target), "test:lag300", BTreeMap::new());
    let compressor = f
        .project
        .add_fx(Some(target), "compressor", params(&[("threshold", -30.0), ("ratio", 20.0), ("attack", 0.1), ("release", 5.0), ("knee", 0.0)]))
        .unwrap();
    f.project.set_fx_sidechain(compressor, Some(key));
    f.project.track_mut(key).unwrap().mute = true;
    let left = render_with_lags(&f.project, &f.library, 0.1);
    // The target's sound is turned down from the very sample the key hits.
    assert_near(left[999], 0.05, "just before the key");
    assert!(left[1_000] < 0.04, "on the key: {}", left[1_000]);
    assert_near(left[700], 0.05, "not 300 samples early, where it would be if not held back");
}

#[test]
fn effect_tails_on_a_bus_are_rendered() {
    let mut f = Fixture::new();
    let (source, _) = f.track_with(impulse(10, 0.5), 0.0);
    let bus = f.project.add_track("Bus");
    f.project.add_fx(Some(bus), "reverb", BTreeMap::new());
    f.project.set_track_output(source, Some(bus));
    let options = RenderOptions { start: 0.0, end: 0.1, include_tail: true, sample_rate: SR };
    let rendered = render(&f.project, &f.library, options, |_| true).unwrap();
    assert!(rendered.audio.duration() > 0.5, "the reverb rings on after the range");
}

#[test]
fn removing_a_bus_sends_its_tracks_to_the_master() {
    let mut f = Fixture::new();
    let (source, _) = f.track_with(vec![0.25; 4_800], 0.0);
    let bus = f.project.add_track("Bus");
    f.project.set_track_output(source, Some(bus));
    f.project.remove_track(bus);
    let (left, _) = f.render_to(0.1);
    assert_near(left[100], 0.25, "heard again");
    let _: TrackId = source;
}

#[test]
fn automation_is_lined_up_with_sound_held_back_by_plugin_delay() {
    use ld_core::{AutoTarget, db_to_fader};
    let mut f = Fixture::new();
    let (track, _) = f.track_with(vec![0.5; 48_000], 0.0);
    f.project.add_fx(Some(track), "test:lag4800", BTreeMap::new());
    let volume = AutoTarget::Volume;
    f.project.add_auto_point(Some(track), &volume, 0.5, db_to_fader(0.0));
    f.project.add_auto_point(Some(track), &volume, 0.5, 0.0);
    let left = render_with_lags(&f.project, &f.library, 1.0);
    assert_near(left[24_000 - 600], 0.5, "just before the cut");
    // The cut glides down over a few milliseconds like any fader move.
    assert!(left[24_000 + 2_400].abs() < 1.0e-4, "just after it, not 0.1 s late: {}", left[24_000 + 2_400]);
}
