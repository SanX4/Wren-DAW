//! Automation that bends, and switches and lists that change in steps, as an
//! export has them and as they are heard while playing.

mod common;

use common::*;
use ld_core::{AutoTarget, bent, db_to_fader, fader_to_db};
use ld_dsp::util::db_to_gain;
use ld_engine::{LiveOptions, engine};
use std::collections::BTreeMap;

fn near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 2.0e-3, "{what}: {got} != {want}");
}

/// A song with a bent volume line, and a gain effect whose phase switch is
/// automated.
fn shaped() -> Fixture {
    let mut f = Fixture::new();
    let (track, _) = f.track_with(vec![0.5; 4 * SR as usize], 0.0);
    let volume = AutoTarget::Volume;
    f.project.add_auto_point(Some(track), &volume, 0.0, db_to_fader(0.0));
    f.project.add_auto_point(Some(track), &volume, 2.0, db_to_fader(-24.0));
    f.project.set_auto_bend(Some(track), &volume, 0, 0.8);
    let fx = f.project.add_fx(Some(track), "gain", BTreeMap::new()).unwrap();
    let invert = AutoTarget::Param { fx, param: "invert".into() };
    f.project.add_auto_point(Some(track), &invert, 0.0, 0.0);
    // Between the points the switch holds; it flips at the second.
    f.project.add_auto_point(Some(track), &invert, 3.0, 1.0);
    f.project.set_auto_steps(Some(track), &invert);
    f
}

#[test]
fn a_bent_line_is_followed_as_it_is_drawn() {
    let f = shaped();
    let (l, r) = f.render_to(2.5);
    let (top, bottom) = (db_to_fader(0.0), db_to_fader(-24.0));
    let at = |t: f32| 0.5 * db_to_gain(fader_to_db(top + (bottom - top) * bent(t, 0.8)));
    near(l[SR as usize / 2], at(0.25), "a quarter of the way");
    near(l[SR as usize], at(0.5), "halfway, far below a straight line");
    assert!(l[SR as usize] < 0.5 * db_to_gain(-12.0) - 0.05, "the line bends");
    assert_eq!(l, r);
}

#[test]
fn a_switch_holds_until_its_next_point() {
    let f = shaped();
    let (l, _) = f.render_to(4.0);
    assert!(l[(2.9 * f64::from(SR)) as usize] > 0.0, "not inverted before the point, though the line rises toward it");
    assert!(l[(3.2 * f64::from(SR)) as usize] < 0.0, "inverted after it");
}

#[test]
fn an_export_sounds_as_the_song_plays() {
    let f = shaped();
    let (left, right) = f.render_to(3.5);
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update(&f.project, &f.library, LiveOptions::default()));
    assert!(controller.play());
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let mut block = (vec![0.0; 480], vec![0.0; 480]);
    while l.len() < left.len() {
        processor.process(&mut block.0, &mut block.1);
        l.extend_from_slice(&block.0);
        r.extend_from_slice(&block.1);
    }
    l.truncate(left.len());
    r.truncate(right.len());
    // Playing starts with a short fade-in, and its levels glide to where the
    // line is; after that every sample is the same.
    let settled = SR as usize / 2;
    let worst = l[settled..]
        .iter()
        .zip(&left[settled..])
        .chain(r[settled..].iter().zip(&right[settled..]))
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(worst < 1.0e-5, "playing and the export differ by {worst}");
}
