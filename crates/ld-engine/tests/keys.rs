//! Sends with a pan, and keys: where they are taken, which effects take one,
//! and keys lined up with the audio they drive. Checked in exports.

mod common;

use common::*;
use ld_core::{FxSlot, KeyFrom, Project};
use ld_dsp::Effect;
use ld_engine::render::{RenderOptions, prepare};
use ld_engine::{EffectProvider, Supplied};
use std::collections::BTreeMap;

fn params(pairs: &[(&str, f32)]) -> BTreeMap<String, f32> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

fn assert_near(actual: f32, expected: f32, what: &str) {
    assert!((actual - expected).abs() < 1.0e-4, "{what}: {actual}, expected {expected}");
}

#[test]
fn a_send_is_panned() {
    let mut f = Fixture::new();
    let (source, _) = f.track_with(vec![0.25; 4_800], 0.0);
    let bus = f.project.add_track("Bus");
    f.project.track_mut(source).unwrap().volume_db = -90.0;
    assert!(f.project.add_send(source, bus));
    f.project.send_mut(source, bus).unwrap().pre_fader = true;
    let (left, right) = f.render_to(0.1);
    assert_near(left[100], 0.25, "centred");
    assert_near(right[100], 0.25, "centred");
    f.project.send_mut(source, bus).unwrap().pan = -1.0;
    let (left, right) = f.render_to(0.1);
    assert_near(left[100], 0.25, "hard left");
    assert_near(right[100], 0.0, "nothing on the right");
    assert!(f.project.needs_format_7());
    f.project.send_mut(source, bus).unwrap().pan = 0.0;
    assert!(!f.project.needs_format_7(), "a centred send is as before");
}

/// The level of the pad at 0.75 s, while the key hits, with its key taken at
/// `from` on a track that turns itself down with a gain effect.
fn ducked_with_key_from(from: KeyFrom, key_muted: bool) -> f32 {
    let mut f = Fixture::new();
    let (pad, _) = f.track_with(vec![0.02; 48_000], 0.0);
    let (kick, _) = f.track_with(vec![0.5; 24_000], 0.5);
    f.project.add_fx(Some(kick), "gain", params(&[("gain_db", -60.0)]));
    f.project.track_mut(kick).unwrap().mute = key_muted;
    let compressor = f
        .project
        .add_fx(Some(pad), "compressor", params(&[("threshold", -30.0), ("ratio", 20.0), ("attack", 0.1), ("release", 5.0), ("knee", 0.0)]))
        .unwrap();
    assert!(f.project.set_fx_sidechain(compressor, Some(kick)));
    assert!(f.project.set_key_from(compressor, from));
    let (left, _) = f.render_to(1.0);
    left[36_000]
}

#[test]
fn a_key_is_taken_where_it_is_chosen() {
    assert_near(ducked_with_key_from(KeyFrom::AfterEffects, true), 0.02, "after its effects the key is too quiet");
    assert!(ducked_with_key_from(KeyFrom::BeforeEffects, false) < 0.005, "before them it is loud");
    assert!(ducked_with_key_from(KeyFrom::BeforeEffects, true) < 0.005, "and mute does not reach it there");
    assert_near(ducked_with_key_from(KeyFrom::AfterFader, true), 0.02, "after the fader, mute silences it");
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

/// A key 300 samples late through its plugin, driving a quiet track. The
/// first sample where the quiet track is turned down, and where its own sound
/// starts.
fn ducking_starts(lined_up: bool) -> (usize, usize) {
    let mut f = Fixture::new();
    let mut quiet = vec![0.0; 1_000];
    quiet.extend(vec![0.05; 4_000]);
    let (target, _) = f.track_with(quiet, 0.0);
    let (key, _) = f.track_with(impulse(2_000, 1.0), 0.0);
    f.project.add_fx(Some(key), "test:lag300", BTreeMap::new());
    let compressor = f
        .project
        .add_fx(Some(target), "compressor", params(&[("threshold", -30.0), ("ratio", 20.0), ("attack", 0.1), ("release", 5.0), ("knee", 0.0)]))
        .unwrap();
    f.project.set_fx_sidechain(compressor, Some(key));
    f.project.fx_slot_mut(compressor).unwrap().key.lined_up = lined_up;
    f.project.track_mut(key).unwrap().mute = true;
    let left = render_with_lags(&f.project, &f.library, 0.2);
    let starts = left.iter().position(|&s| s > 0.04).unwrap();
    let ducked = left.iter().enumerate().skip(starts).find(|(_, s)| **s < 0.04).unwrap().0;
    (ducked - starts, starts)
}

#[test]
fn a_late_key_is_lined_up_by_holding_back_what_it_drives() {
    let (ducked, _) = ducking_starts(true);
    assert_eq!(ducked, 1_000, "on the sample the key hits, 1000 samples into the sound");
}

#[test]
fn an_older_key_keeps_the_timing_it_had() {
    let (ducked, starts) = ducking_starts(false);
    assert_eq!(starts, 1_000, "nothing is held back");
    assert_eq!(ducked, 1_300, "the key comes 300 samples late, as before");
}

#[test]
fn a_gate_opens_for_its_key_and_a_limiter_follows_one() {
    let mut f = Fixture::new();
    let (pad, _) = f.track_with(vec![0.1; 48_000], 0.0);
    let (key, _) = f.track_with(vec![0.5; 12_000], 0.5);
    f.project.track_mut(key).unwrap().mute = true;
    let gate = f.project.add_fx(Some(pad), "gate", params(&[("threshold", -15.0), ("hold", 0.0), ("attack", 0.1), ("release", 5.0)])).unwrap();
    let (left, _) = f.render_to(1.0);
    assert!(left[30_000] < 0.001, "the pad alone is under the threshold: {}", left[30_000]);
    assert!(f.project.needs_format_7(), "an older build has no gate");
    f.project.set_fx_sidechain(gate, Some(key));
    let (left, _) = f.render_to(1.0);
    assert!(left[12_000] < 0.001, "closed while the key is silent");
    assert_near(left[30_000], 0.1, "open while the key plays");

    f.project.remove_fx(Some(pad), gate);
    let limiter = f.project.add_fx(Some(pad), "limiter", params(&[("ceiling", -12.0), ("release", 1.0)])).unwrap();
    let (left, _) = f.render_to(1.0);
    assert_near(left[30_000], 0.1, "the pad is under the ceiling");
    f.project.set_fx_sidechain(limiter, Some(key));
    let (left, _) = f.render_to(1.0);
    assert!(left[30_000] < 0.06, "the key over the ceiling turns the pad down: {}", left[30_000]);
    assert_near(left[12_000], 0.1, "but not before it plays");
}
