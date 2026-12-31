//! What Wren does when the audio setup stalls, goes away, comes back or changes.
//!
//! The decisions are plain functions of what is known, so that they are tested
//! without a device. The window's code only carries them out.

use super::audio::Restarts;
use super::controls::{self, Btn};
use super::dialogs::Dialog;
use super::{App, theme};
use crate::settings::Settings;
use eframe::egui::{self, Id, RichText};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A driver that stalls is started again this many times within [`STALL_WINDOW`].
const STALL_RESTARTS: usize = 3;
const STALL_WINDOW: Duration = Duration::from_secs(60);
/// How often the list of devices is looked at while one is missing.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(2);

pub(super) fn stall_restarts() -> Restarts {
    Restarts::with(STALL_RESTARTS, STALL_WINDOW)
}

#[derive(Debug, PartialEq)]
pub(super) enum StallStep {
    /// Open the device again, with the same settings.
    Restart,
    /// Say so, and leave it to the user.
    LeaveIt,
}

/// What to do about a device that stopped asking for audio. The take of a
/// recording has been closed before this is asked: if it could not be (`still_recording`),
/// the device is left alone and nothing is dropped from under it.
pub(super) fn after_stall(asio: bool, still_recording: bool, restarts: &mut Restarts, now: Instant) -> StallStep {
    if !asio || still_recording {
        return StallStep::LeaveIt;
    }
    if restarts.allow(now) { StallStep::Restart } else { StallStep::LeaveIt }
}

/// An exclusive-mode device that was lost, and whether it has come back.
#[derive(Default)]
pub(super) struct Unplugged {
    device: Option<String>,
    /// It has been seen to be gone, so that its being listed means it is back.
    gone: bool,
}

impl Unplugged {
    /// The named device failed. A default device has no name to wait for.
    pub fn lost(&mut self, device: Option<&str>) {
        *self = Unplugged { device: device.map(str::to_string), gone: false };
    }

    pub fn waiting(&self) -> bool {
        self.device.is_some()
    }

    pub fn forget(&mut self) {
        *self = Unplugged::default();
    }

    /// Looks at the devices Windows lists. True once, when the lost one is
    /// listed again after having been missing.
    pub fn back(&mut self, listed: &[String]) -> bool {
        let Some(device) = &self.device else { return false };
        if !listed.iter().any(|name| name == device) {
            self.gone = true;
            return false;
        }
        if self.gone {
            *self = Unplugged::default();
            return true;
        }
        false
    }
}

/// Whether to offer calibration for `setup`: it has no figure, and was not offered before.
pub(super) fn should_offer(settings: &Settings, setup: &str) -> bool {
    !setup.is_empty() && !settings.record_offsets.contains_key(setup) && !settings.calibration_offered.contains(setup)
}

/// What was played, moved earlier by `seconds`: notes cut at zero, controllers dropped before it.
pub(super) fn shift_recorded_notes(
    notes: &mut Vec<ld_core::midi::Note>,
    controls: &mut Vec<ld_core::Control>,
    seconds: f64,
) {
    if seconds == 0.0 {
        return;
    }
    shift_notes(notes, seconds);
    for control in controls.iter_mut() {
        control.time -= seconds;
    }
    controls.retain(|control| control.time >= 0.0);
}

/// The notes moved earlier by `seconds`, and cut at zero.
pub(super) fn shift_notes(notes: &mut Vec<ld_core::midi::Note>, seconds: f64) {
    for note in notes.iter_mut() {
        note.start -= seconds;
    }
    notes.retain_mut(|note| {
        if note.start >= 0.0 {
            return true;
        }
        note.length += note.start;
        note.start = 0.0;
        note.length > 0.0
    });
}

/// Recordings made on one audio setup in this run of Wren, to be moved if the
/// setup's figure changes.
pub(super) struct Recorded {
    pub setup: String,
    pub files: Vec<PathBuf>,
}

/// The question after a figure changed: whether to move what was recorded.
pub(super) struct MoveTakes {
    pub(super) setup: String,
    pub(super) files: Vec<PathBuf>,
    /// How many milliseconds earlier than before.
    pub(super) by_ms: f32,
}

impl App {
    /// Called every frame: a device that was unplugged, and a new setup.
    pub(super) fn follow_driver(&mut self, now: Instant) {
        if self.unplugged.waiting() {
            if self.unplugged_looked.is_none_or(|then| now.duration_since(then) >= LOOK_EVERY) {
                self.unplugged_looked = Some(now);
                self.devices.refresh_outputs();
            }
            self.devices.poll();
            if self.unplugged.back(&self.devices.outputs.names) {
                self.reopen_audio();
                if self.audio.error.is_none() {
                    self.info("The audio device is back. Audio is running again.");
                }
            }
        }
        self.offer_calibration();
    }

    /// Once for each setup that has no figure: offers to measure it.
    fn offer_calibration(&mut self) {
        if self.dialog.is_some() || self.playing || self.recording_from.is_some() {
            return;
        }
        let (Some(io), Some(controller)) = (&self.audio.io, &self.audio.controller) else { return };
        // A device just opened has not said its buffer size yet, and a setup is
        // named with its input.
        if controller.shared().callbacks() == 0 || io.input_info().is_none() {
            return;
        }
        let setup = io.setup_name("");
        if self.settings.record_offset_ms == 0.0 && should_offer(&self.settings, &setup) {
            self.settings.calibration_offered.insert(setup.clone());
            if let Err(e) = self.settings.save() {
                self.report_error(format!("Could not save settings: {e}"));
            }
            self.dialog = Some(Dialog::OfferCalibration(setup));
        }
    }

    /// The window that asks about moving takes, if a figure changed that some
    /// of this run's recordings were made with.
    pub(super) fn ask_to_move_takes(&self, setup: &str, before_ms: f32) -> Option<Dialog> {
        let by_ms = self.settings.record_offset(setup) - before_ms;
        let files: Vec<PathBuf> =
            self.recorded.iter().filter(|r| r.setup == setup).flat_map(|r| r.files.iter().cloned()).collect();
        // Only what is in the open project can move.
        let files: Vec<PathBuf> =
            files.into_iter().filter(|f| self.session.project.media.iter().any(|m| &m.path == f)).collect();
        (!files.is_empty() && by_ms.abs() >= 0.05).then(|| Dialog::MoveTakes(MoveTakes { setup: setup.to_string(), files, by_ms }))
    }
}

pub(super) fn offer(app: &mut App, ctx: &egui::Context, setup: String) -> Option<Dialog> {
    let (mut yes, mut no) = (false, false);
    let modal = controls::modal(Id::unique("offer-calibration")).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.heading("New audio setup");
        ui.add_space(6.0);
        ui.label(controls::strong(&setup));
        ui.add_space(4.0);
        ui.label(
            "Wren has no measured recording delay for this setup, so recordings may land a little late. \
             Measuring it takes a minute and a cable from an output to an input.",
        );
        ui.label(RichText::new("You can do it later: Options > Audio settings > Calibrate...").color(theme::c().dim));
        controls::footer(ui, |ui| {
            yes = ui.add(Btn::main("Calibrate...")).clicked();
            no = ui.add(Btn::quiet("Not now")).clicked();
        });
    });
    if yes {
        return Some(app.begin_calibration());
    }
    (!no && !modal.should_close()).then_some(Dialog::OfferCalibration(setup))
}

pub(super) fn move_takes(app: &mut App, ctx: &egui::Context, question: MoveTakes) -> Option<Dialog> {
    let (mut yes, mut no) = (false, false);
    let modal = controls::modal(Id::unique("move-takes")).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.heading("Move earlier recordings?");
        ui.add_space(6.0);
        let how = if question.by_ms >= 0.0 { "earlier" } else { "later" };
        ui.label(format!(
            "The delay for {} changed by {:.1} ms. {} recording{} made on it since Wren started can move {how} by the same amount.",
            question.setup,
            question.by_ms.abs(),
            question.files.len(),
            if question.files.len() == 1 { "" } else { "s" },
        ));
        ui.label(RichText::new("It is one step in Edit, so Undo puts them back.").color(theme::c().dim));
        controls::footer(ui, |ui| {
            yes = ui.add(Btn::main("Move them")).clicked();
            no = ui.add(Btn::quiet("Leave them")).clicked();
        });
    });
    if yes {
        let seconds = f64::from(question.by_ms) / 1000.0;
        app.session.begin("Move recordings");
        let moved = app.session.project.move_recordings(&question.files, seconds);
        app.session.checkpoint();
        app.info(format!("Moved {moved} clip{}.", if moved == 1 { "" } else { "s" }));
        return None;
    }
    (!no && !modal.should_close()).then_some(Dialog::MoveTakes(question))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stalled_asio_driver_is_started_again_a_few_times_and_then_left() {
        let (mut restarts, start) = (stall_restarts(), Instant::now());
        let steps: Vec<_> = (0..5).map(|i| after_stall(true, false, &mut restarts, start + Duration::from_secs(i))).collect();
        assert_eq!(steps, [StallStep::Restart, StallStep::Restart, StallStep::Restart, StallStep::LeaveIt, StallStep::LeaveIt]);
        let later = start + STALL_WINDOW + Duration::from_secs(5);
        assert_eq!(after_stall(true, false, &mut restarts, later), StallStep::Restart, "a long time after, it may be tried again");
    }

    #[test]
    fn a_driver_is_not_touched_while_a_take_is_still_open_and_other_devices_are_left() {
        let (mut restarts, now) = (stall_restarts(), Instant::now());
        assert_eq!(after_stall(true, true, &mut restarts, now), StallStep::LeaveIt);
        assert_eq!(after_stall(false, false, &mut restarts, now), StallStep::LeaveIt, "Windows audio is not restarted by itself");
        assert_eq!(after_stall(true, false, &mut restarts, now), StallStep::Restart, "none of those used up the allowance");
    }

    #[test]
    fn an_unplugged_device_is_reopened_once_when_it_is_listed_again() {
        let names = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut lost = Unplugged::default();
        assert!(!lost.back(&names(&["Speakers"])), "nothing is waited for");
        lost.lost(Some("Interface"));
        assert!(!lost.back(&names(&["Interface", "Speakers"])), "still listed: it failed for another reason, so no loop");
        assert!(!lost.back(&names(&["Speakers"])));
        assert!(lost.waiting());
        assert!(lost.back(&names(&["Speakers", "Interface"])), "plugged back in");
        assert!(!lost.waiting() && !lost.back(&names(&["Interface"])), "once only");
    }

    #[test]
    fn a_default_device_has_no_name_to_wait_for() {
        let mut lost = Unplugged::default();
        lost.lost(None);
        assert!(!lost.waiting());
    }

    #[test]
    fn calibration_is_offered_once_for_a_setup_without_a_figure() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(should_offer(&settings, "ASIO: a"));
        assert!(!should_offer(&settings, ""));
        settings.calibration_offered.insert("ASIO: a".into());
        assert!(!should_offer(&settings, "ASIO: a"), "not again");
        settings.record_offsets.insert("ASIO: b".into(), 3.0);
        assert!(!should_offer(&settings, "ASIO: b"), "it has a figure");
    }

    #[test]
    fn controllers_move_with_the_notes_and_none_is_left_before_zero() {
        let mut notes = Vec::new();
        let mut controls = vec![
            ld_core::Control { time: 0.01, number: 64, value: 127 },
            ld_core::Control { time: 1.0, number: 64, value: 0 },
        ];
        shift_recorded_notes(&mut notes, &mut controls, 0.02);
        assert_eq!(controls.len(), 1);
        assert!((controls[0].time - 0.98).abs() < 1e-9);
        let before = controls.clone();
        shift_recorded_notes(&mut notes, &mut controls, 0.0);
        assert_eq!(controls, before, "no figure, no change");
    }

    #[test]
    fn notes_move_earlier_and_are_cut_at_zero() {
        let note = |start, length| ld_core::midi::Note { pitch: 40, velocity: 90, start, length };
        let mut notes = vec![note(1.0, 0.5), note(0.01, 0.5), note(0.0, 0.004)];
        shift_notes(&mut notes, 0.02);
        assert_eq!(notes.len(), 2, "one was before zero entirely");
        assert!((notes[0].start - 0.98).abs() < 1e-9);
        assert_eq!(notes[1].start, 0.0);
        assert!((notes[1].length - 0.49).abs() < 1e-9);
    }
}
