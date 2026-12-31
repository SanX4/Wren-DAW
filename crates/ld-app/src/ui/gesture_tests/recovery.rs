//! How soon work reaches the recovery copy, and when plugins are asked for
//! their settings.

use super::*;
use std::time::Duration;

fn ago(seconds: f64) -> Duration {
    Duration::from_secs_f64(seconds)
}

#[test]
fn a_change_is_in_the_recovery_copy_within_a_third_of_a_second() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, _, _, clip) = with_autosave_in(&folder.0);
    h.drag(h.at(3.0, 0, BODY), h.at(5.07, 0, BODY));
    h.app.autosave.as_mut().unwrap().looked_ago(ago(0.4));
    h.frame(Vec::new());
    drop(h);
    close(left_behind(&folder.0).project.clip(clip).unwrap().start, 4.0, 1.0e-9);
}

#[test]
fn looking_is_never_more_than_a_tenth_of_the_time_so_a_big_project_is_not_slowed() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, _, _, clip) = with_autosave_in(&folder.0);
    h.drag(h.at(3.0, 0, BODY), h.at(5.07, 0, BODY));
    // The last look took a whole second, as for a very large project.
    h.app.autosave.as_mut().unwrap().looks_cost(ago(1.0));
    h.app.autosave.as_mut().unwrap().looked_ago(ago(5.0));
    h.frame(Vec::new());
    h.app.autosave.as_mut().unwrap().flush();
    assert!(crate::recovery::find_orphans(&folder.0, None).is_empty(), "too soon after a look that took long");
    h.app.autosave.as_mut().unwrap().looked_ago(ago(11.0));
    h.frame(Vec::new());
    drop(h);
    close(left_behind(&folder.0).project.clip(clip).unwrap().start, 4.0, 1.0e-9);
}

#[test]
fn plugins_are_asked_every_few_seconds_while_nothing_plays_and_less_often_while_it_does() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, ..) = Harness::new();
    h.app.autosave = Some(autosave::Autosave::new(folder.0.clone(), None));
    let asked = |h: &mut Harness| h.app.autosave.as_mut().unwrap().since_plugins_asked();

    h.app.autosave.as_mut().unwrap().plugins_asked_ago(ago(6.0));
    h.frame(Vec::new());
    assert!(asked(&mut h) < ago(1.0), "stopped: asked again after six seconds");

    h.app.playing = true;
    h.app.autosave.as_mut().unwrap().plugins_asked_ago(ago(6.0));
    h.frame(Vec::new());
    assert!(asked(&mut h) >= ago(6.0), "playing: a plugin's settings are not read in the middle of the sound");
    h.app.playing = false;
    h.app.session.project.tracks[0].armed = true;
    h.app.autosave.as_mut().unwrap().plugins_asked_ago(ago(6.0));
    h.frame(Vec::new());
    assert!(asked(&mut h) >= ago(6.0), "armed: the live input goes through the plugins");
    h.app.session.project.tracks[0].armed = false;

    h.app.autosave.as_mut().unwrap().plugins_asked_ago(ago(31.0));
    h.frame(Vec::new());
    assert!(asked(&mut h) < ago(1.0), "but they are, every half minute");
}
