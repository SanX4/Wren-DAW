//! Lanes for a plugin's settings: the engine gives the plugin each value at
//! its place inside the block, the same in an export as while playing. A
//! stand-in provider makes the plugins, so nothing is loaded.

mod common;

use common::*;
use ld_core::{AutoTarget, FxId, FxSlot, TrackId};
use ld_dsp::Effect;
use ld_engine::render::{RenderOptions, prepare};
use ld_engine::{EffectProvider, LiveOptions, PLUGIN_GRID, Supplied, engine};
use std::collections::BTreeMap;

/// Multiplies by its one setting, "gain", from the sample it is given at.
struct Gain {
    gain: f32,
    /// Changes for the next block: where in it, and the lane's height.
    waiting: [(usize, f32); 8],
    count: usize,
}

impl Effect for Gain {
    fn set_params(&mut self, _values: &[f32], _tempo_bpm: f64) {}

    fn automate(&mut self, offset: usize, setting: usize, height: f32) {
        assert_eq!(setting, 1, "the place of \"gain\" in the plugin's list");
        assert!(self.count == 0 || self.waiting[self.count - 1].0 <= offset, "changes come in order");
        self.waiting[self.count] = (offset, height);
        self.count += 1;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let mut next = 0;
        for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
            while next < self.count && self.waiting[next].0 <= i {
                self.gain = self.waiting[next].1;
                next += 1;
            }
            *l *= self.gain;
            *r *= self.gain;
        }
        assert_eq!(next, self.count, "every change is inside the block");
        self.count = 0;
    }
}

/// Supplies `test:gain`; every other plugin is "not installed".
struct Stand;

impl EffectProvider for Stand {
    fn supply(&mut self, slot: &FxSlot, _sample_rate: u32, _running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        (slot.kind == "test:gain").then(|| Supplied {
            instance: slot.id.0,
            effect: Some(Box::new(Gain { gain: 1.0, waiting: [(0, 0.0); 8], count: 0 })),
            latency: 0,
        })
    }

    fn settings(&mut self, slot: &FxSlot) -> Vec<&'static str> {
        if slot.kind == "test:gain" { vec!["mix", "gain"] } else { Vec::new() }
    }
}

/// A steady signal through a plugin whose gain rises from 0 to 1 over a second.
fn rising(kind: &str) -> (Fixture, TrackId, FxId) {
    let mut f = Fixture::new();
    let (track, _) = f.track_with(vec![0.5; 2 * SR as usize], 0.0);
    let fx = f.project.add_fx(Some(track), kind, BTreeMap::new()).unwrap();
    let lane = AutoTarget::Param { fx, param: "gain".into() };
    f.project.add_auto_point(Some(track), &lane, 0.0, 0.0).unwrap();
    f.project.add_auto_point(Some(track), &lane, 1.0, 1.0).unwrap();
    (f, track, fx)
}

fn export(f: &Fixture, start: f64, end: f64) -> Vec<f32> {
    let options = RenderOptions { start, end, include_tail: false, sample_rate: SR };
    prepare(&f.project, &f.library, options, &mut Stand).unwrap().run(|_| true).unwrap().audio.left().to_vec()
}

/// The lane's height at each mark of the grid, held until the next.
fn expected(sample: usize) -> f32 {
    let mark = sample - sample % PLUGIN_GRID;
    0.5 * (mark as f32 / SR as f32).min(1.0)
}

#[test]
fn a_plugin_setting_changes_on_the_exact_sample_in_an_export() {
    let (f, ..) = rising("test:gain");
    let left = export(&f, 0.0, 1.5);
    for (i, got) in left.iter().enumerate() {
        assert!((got - expected(i)).abs() < 1.0e-6, "sample {i}: {got} against {}", expected(i));
    }
}

#[test]
fn an_export_from_partway_starts_with_the_setting_there() {
    let (f, ..) = rising("test:gain");
    let left = export(&f, 0.25, 0.5);
    // A quarter of a second in, the gain is a quarter: given at once, not
    // only from the next mark.
    let first = 0.5 * 0.25;
    assert!((left[0] - first).abs() < 1.0e-6, "{} against {first}", left[0]);
    let offset = SR as usize / 4;
    for (i, got) in left.iter().enumerate().skip(PLUGIN_GRID) {
        assert!((got - expected(i + offset)).abs() < 1.0e-6, "sample {i}");
    }
}

#[test]
fn playing_gives_a_plugin_its_settings_where_an_export_does() {
    let (f, ..) = rising("test:gain");
    let left = export(&f, 0.0, 1.2);
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&f.project, &f.library, LiveOptions::default(), &mut Stand));
    assert!(controller.play());
    let mut l = Vec::new();
    // Blocks of a length that is no multiple of the grid.
    let mut block = (vec![0.0; 333], vec![0.0; 333]);
    while l.len() < left.len() {
        processor.process(&mut block.0, &mut block.1);
        l.extend_from_slice(&block.0);
    }
    // Playing starts with a short fade-in; after that every sample is the same.
    let settled = SR as usize / 10;
    for i in settled..left.len() {
        assert!((l[i] - left[i]).abs() < 1.0e-6, "sample {i}: playing {} against the export {}", l[i], left[i]);
    }
}

#[test]
fn a_lane_of_a_plugin_that_is_missing_is_passed_over_and_kept() {
    let (f, track, fx) = rising("test:missing");
    let (mut controller, mut processor) = engine(SR);
    controller.update_with_plugins(&f.project, &f.library, LiveOptions::default(), &mut Stand);
    assert!(controller.play());
    let mut block = (vec![0.0; 4_800], vec![0.0; 4_800]);
    for _ in 0..3 {
        processor.process(&mut block.0, &mut block.1);
    }
    assert!(block.0.iter().all(|&s| (s - 0.5).abs() < 1.0e-6), "the slot passes audio through");
    assert!(f.project.envelope(Some(track), &AutoTarget::Param { fx, param: "gain".into() }).is_some());
}

#[test]
fn a_lane_for_a_setting_the_plugin_does_not_have_is_passed_over() {
    let (mut f, track, fx) = rising("test:gain");
    let other = AutoTarget::Param { fx, param: "gone".into() };
    f.project.add_auto_point(Some(track), &other, 0.0, 0.3).unwrap();
    let left = export(&f, 0.0, 1.0);
    assert!((left[SR as usize / 2] - expected(SR as usize / 2)).abs() < 1.0e-6);
}
