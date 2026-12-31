//! An export with its tracks side by side must give exactly the same audio, to
//! the last bit, as one that renders them one after another.

mod common;

use common::*;
use ld_core::{AutoTarget, FxSlot, TrackId};
use ld_dsp::Effect;
use ld_engine::render::{RenderOptions, prepare};
use ld_engine::{EffectProvider, Supplied};

/// Delays audio by a fixed number of samples, and says so.
struct Lag {
    held: Vec<[f32; 2]>,
    next: usize,
}

impl Effect for Lag {
    fn set_params(&mut self, _values: &[f32], _tempo_bpm: f64) {}

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            let [a, b] = std::mem::replace(&mut self.held[self.next], [*l, *r]);
            (*l, *r) = (a, b);
            self.next = (self.next + 1) % self.held.len();
        }
    }
}

/// Supplies `test:lag<N>` plugins.
#[derive(Default)]
struct Lags(u64);

impl EffectProvider for Lags {
    fn supply(&mut self, slot: &FxSlot, _sample_rate: u32, _running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        let delay: usize = slot.kind.strip_prefix("test:lag")?.parse().ok()?;
        self.0 += 1;
        let effect = Lag { held: vec![[0.0; 2]; delay], next: 0 };
        Some(Supplied { instance: self.0, effect: Some(Box::new(effect)), latency: delay })
    }
}

/// A song with every kind of routing: a bus and a bus into a bus, sends before
/// and after the fader, keys, plugins that delay, fades, and a master.
fn busy_song(automated: bool) -> Fixture {
    let mut f = Fixture::new();
    for i in 0..10 {
        let (track, clip) = f.track_with(noise(SR as usize * 2, i + 1), f64::from(i) * 0.013);
        f.project.set_clip_fades(clip, Some(0.05), Some(0.05));
        for spec in ld_dsp::EFFECTS {
            f.project.add_fx(Some(track), spec.kind, spec.default_params());
        }
        f.project.track_mut(track).unwrap().pan = (i as f32 - 5.0) / 6.0;
    }
    let ids: Vec<TrackId> = f.project.tracks.iter().map(|t| t.id).collect();
    f.project.add_fx(Some(ids[0]), "test:lag900", Default::default());
    f.project.add_fx(Some(ids[7]), "test:lag64", Default::default());
    f.project.add_fx(None, "test:lag40", Default::default());
    f.project.add_fx(None, "limiter", Default::default());
    // A bus into a bus into the master.
    assert!(f.project.set_track_output(ids[1], Some(ids[2])));
    assert!(f.project.set_track_output(ids[2], Some(ids[3])));
    assert!(f.project.set_track_output(ids[9], Some(ids[3])));
    assert!(f.project.add_send(ids[4], ids[3]));
    f.project.send_mut(ids[4], ids[3]).unwrap().pre_fader = true;
    assert!(f.project.add_send(ids[0], ids[3]));
    assert!(f.project.add_send(ids[0], ids[8]));
    assert!(f.project.add_send(ids[5], ids[8]));
    let compressor = |p: &ld_core::Project, t: TrackId| p.track(t).unwrap().fx.iter().find(|s| s.kind == "compressor").unwrap().id;
    assert!(f.project.set_fx_sidechain(compressor(&f.project, ids[3]), Some(ids[5])));
    assert!(f.project.set_fx_sidechain(compressor(&f.project, ids[8]), Some(ids[6])));
    let master_compressor = f.project.add_fx(None, "compressor", Default::default()).unwrap();
    assert!(f.project.set_fx_sidechain(master_compressor, Some(ids[6])));
    // Keys taken at each point, one late through a plugin and lined up, and a
    // panned send.
    f.project.set_key_from(compressor(&f.project, ids[3]), ld_core::KeyFrom::BeforeEffects);
    f.project.set_key_from(compressor(&f.project, ids[8]), ld_core::KeyFrom::AfterFader);
    let gate = f.project.track(ids[2]).unwrap().fx.iter().find(|s| s.kind == "gate").unwrap().id;
    assert!(f.project.set_fx_sidechain(gate, Some(ids[0])));
    f.project.send_mut(ids[0], ids[3]).unwrap().pan = -0.5;
    if automated {
        for (time, value) in [(0.0, 0.2), (0.4, 0.9), (0.9, 0.4)] {
            for target in [AutoTarget::Volume, AutoTarget::Pan, AutoTarget::Send { target: ids[3] }] {
                f.project.add_auto_point(Some(ids[0]), &target, time, value).unwrap();
            }
            for slot in f.project.tracks[4].fx.clone() {
                let Some(spec) = ld_dsp::find(&slot.kind) else { continue };
                for param in spec.params.iter().filter(|p| p.continuous()) {
                    let target = AutoTarget::Param { fx: slot.id, param: param.id.to_string() };
                    f.project.add_auto_point(Some(ids[4]), &target, time, value).unwrap();
                }
            }
            f.project.add_auto_point(None, &AutoTarget::Volume, time, value).unwrap();
        }
    }
    f
}

fn render_bits(f: &Fixture, threads: usize, include_tail: bool) -> (Vec<u32>, Vec<u32>, usize) {
    let options = RenderOptions { start: 0.1, end: 1.7, include_tail, sample_rate: SR };
    let prepared = prepare(&f.project, &f.library, options, &mut Lags::default()).unwrap();
    let rendered = prepared.run_with_threads(threads, |_| true).unwrap();
    let bits = |samples: &[f32]| samples.iter().map(|s| s.to_bits()).collect();
    (bits(rendered.audio.left()), bits(rendered.audio.right()), rendered.threads)
}

fn check(automated: bool, include_tail: bool) {
    let f = busy_song(automated);
    let (left, right, alone) = render_bits(&f, 1, include_tail);
    assert_eq!(alone, 1);
    assert!(left.iter().any(|&b| f32::from_bits(b).abs() > 0.01), "there is sound to compare");
    for threads in [2, 3, 8] {
        let (l, r, used) = render_bits(&f, threads, include_tail);
        assert_eq!(used, threads, "the tracks really were rendered side by side");
        assert_eq!(l.len(), left.len());
        assert!(l == left, "left differs with {threads} threads");
        assert!(r == right, "right differs with {threads} threads");
    }
}

#[test]
fn side_by_side_gives_the_same_bits() {
    check(false, false);
}

#[test]
fn side_by_side_gives_the_same_bits_with_automation_and_a_tail() {
    check(true, true);
}
