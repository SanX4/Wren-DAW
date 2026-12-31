//! A new calibration figure and the recordings already made with the old one.

use super::*;
use crate::ui::driver_care::Recorded;

const SETUP: &str = "ASIO: Test driver, 48000 Hz, 128 samples";

/// A song whose clip came from a recording made on [`SETUP`] in this run.
fn recorded_here() -> (Harness, ClipId) {
    let (mut h, _, _, clip) = Harness::new();
    h.ctx.enable_accesskit();
    let file = h.app.session.project.media[0].path.clone();
    h.app.recorded.push(Recorded { setup: SETUP.into(), files: vec![file] });
    (h, clip)
}

fn start_of(h: &Harness, clip: ClipId) -> f64 {
    h.app.session.project.clip(clip).expect("clip").start
}

#[test]
fn a_new_figure_asks_whether_to_move_what_was_recorded_and_is_one_undo_step() {
    let (mut h, clip) = recorded_here();
    h.app.settings.record_offsets.insert(SETUP.into(), 5.0);
    let question = h.app.ask_to_move_takes(SETUP, 0.0).expect("the figure changed");
    h.app.dialog = Some(question);
    h.settle();
    assert!(!h.widgets("Move earlier recordings?").is_empty());
    assert_eq!(start_of(&h, clip), 2.0, "nothing moves until it is asked for");
    let yes = h.widgets("Move them")[0];
    h.click(yes);
    h.settle();
    assert!((start_of(&h, clip) - 1.995).abs() < 1e-9, "5 ms earlier");
    assert!(h.app.dialog.is_none());
    h.key_with(Key::Z, Modifiers::COMMAND);
    h.settle();
    assert_eq!(start_of(&h, clip), 2.0, "one Undo puts it back");
}

#[test]
fn leaving_them_changes_nothing_and_nothing_is_asked_without_a_reason() {
    let (mut h, clip) = recorded_here();
    h.app.settings.record_offsets.insert(SETUP.into(), 5.0);
    h.app.dialog = h.app.ask_to_move_takes(SETUP, 0.0);
    h.settle();
    let no = h.widgets("Leave them")[0];
    h.click(no);
    h.settle();
    assert_eq!(start_of(&h, clip), 2.0);
    assert!(h.app.ask_to_move_takes(SETUP, 5.0).is_none(), "the figure did not change");
    assert!(h.app.ask_to_move_takes("Another setup", 0.0).is_none(), "nothing was recorded on it");
    h.app.recorded[0].files = vec![PathBuf::from("C:\\elsewhere\\old.wav")];
    assert!(h.app.ask_to_move_takes(SETUP, 0.0).is_none(), "a recording that is not in this project cannot move");
}
