//! The count-in keeps time with the song that follows it, also when plugins
//! delay the song.

mod common;

use common::*;
use ld_core::FxSlot;
use ld_dsp::Effect;
use ld_engine::{EffectProvider, LiveOptions, Supplied, engine};

const DELAY: usize = 2_400;

/// Delays audio by [`DELAY`] samples, and says so.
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

struct Lags;

impl EffectProvider for Lags {
    fn supply(&mut self, slot: &FxSlot, _rate: u32, running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        (slot.kind == "test:lag").then(|| Supplied {
            instance: 1,
            effect: (!running(1)).then(|| Box::new(Lag { held: vec![[0.0; 2]; DELAY], next: 0 }) as Box<dyn Effect>),
            latency: DELAY,
        })
    }
}

#[test]
fn the_song_comes_in_one_beat_after_the_last_click_also_through_a_plugin_that_delays_it() {
    let mut f = Fixture::new();
    let (track, _) = f.track_with(vec![0.5; SR as usize * 2], 0.0);
    f.project.add_fx(Some(track), "test:lag", Default::default());
    let (mut controller, mut processor) = engine(SR);
    let options = LiveOptions { count_in_bars: 1, ..Default::default() };
    assert!(controller.update_with_plugins(&f.project, &f.library, options, &mut Lags));
    assert!(controller.play_counted_in());
    let (mut left, mut right) = (vec![0.0; SR as usize * 3], vec![0.0; SR as usize * 3]);
    processor.process(&mut left, &mut right);

    // At 120 BPM a beat is half a second. A click starts at its loudest.
    let beat = SR as usize / 2;
    let starts: Vec<usize> = (0..4).map(|n| (n * beat..(n + 1) * beat).find(|&i| left[i].abs() > 0.2).expect("a click")).collect();
    // The song fades in over a few milliseconds and then stays.
    let song = (4 * beat..left.len()).find(|&i| left[i] > 0.01).expect("the song");
    for pair in starts.windows(2) {
        assert_eq!(pair[1] - pair[0], beat, "the clicks are a beat apart: {starts:?}");
    }
    let gap = song - starts[3];
    assert!((beat..beat + 480).contains(&gap), "the song came {gap} samples after the last click, a beat is {beat}");
}
