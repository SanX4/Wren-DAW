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
pub(super) fn after_stall(still_recording: bool, restarts: &mut Restarts, now: Instant) -> StallStep {
    if !still_recording && restarts.allow(now) { StallStep::Restart } else { StallStep::LeaveIt }
}

/// How long after a Windows device is lost it is first opened again. Each time
/// that fails, the wait before the next is twice as long.
const FIRST_TRY: Duration = Duration::from_secs(1);
/// A device that is there and does not open is tried this many times.
const TRIES: u32 = 5;

/// A Windows device that was lost and is to be opened again by itself. A
/// device chosen by name is waited for, so that the sound does not come out of
/// another one meanwhile; for the system default, any device will do.
#[derive(Default)]
pub(super) struct Comeback {
    lost: Option<Lost>,
    /// An input chosen by name that was in use and is missing. Until it is
    /// back no other is opened in its place.
    input: Option<String>,
}

struct Lost {
    device: Option<String>,
    next: Instant,
    failed: u32,
}

impl Comeback {
    /// `device` and `input` are the names of what was in use, if chosen by name.
    pub fn lost(&mut self, device: Option<String>, input: Option<String>, now: Instant) {
        self.lost = Some(Lost { device, next: now + FIRST_TRY, failed: 0 });
        self.input = input;
    }

    pub fn waiting(&self) -> bool {
        self.lost.is_some()
    }

    pub fn waiting_for_input(&self) -> bool {
        self.lost.is_none() && self.input.is_some()
    }

    pub fn forget(&mut self) {
        *self = Comeback::default();
    }

    /// Whether to open the device now, with the outputs Windows lists.
    pub fn due(&mut self, listed: &[String], now: Instant) -> bool {
        let Some(lost) = &mut self.lost else { return false };
        let there = match &lost.device {
            Some(device) => listed.contains(device),
            None => !listed.is_empty(),
        };
        if !there {
            lost.failed = 0;
        }
        there && now >= lost.next
    }

    /// Whether what was opened is what was waited for.
    pub fn is_it(&self, opened: &str) -> bool {
        self.lost.as_ref().is_none_or(|lost| lost.device.as_deref().is_none_or(|device| device == opened))
    }

    /// It did not open. Whether it will be tried again.
    pub fn failed(&mut self, now: Instant) -> bool {
        let Some(lost) = &mut self.lost else { return false };
        lost.failed += 1;
        if lost.failed >= TRIES {
            self.forget();
            return false;
        }
        lost.next = now + FIRST_TRY * 2u32.pow(lost.failed);
        true
    }

    /// The output runs again. Whether the input is still to be waited for,
    /// with the inputs Windows lists.
    pub fn opened(&mut self, inputs: &[String]) -> bool {
        self.lost = None;
        self.input.take_if(|input| inputs.contains(input));
        self.input.is_some()
    }

    /// True once, when the input waited for is listed again.
    pub fn input_back(&mut self, inputs: &[String]) -> bool {
        self.lost.is_none() && self.input.take_if(|input| inputs.contains(input)).is_some()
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
    /// Called every frame: a device that was lost, and a new setup.
    pub(super) fn follow_driver(&mut self, now: Instant) {
        if self.comeback.waiting() || self.comeback.waiting_for_input() {
            if self.comeback_looked.is_none_or(|then| now.duration_since(then) >= LOOK_EVERY) {
                self.comeback_looked = Some(now);
                self.devices.refresh_windows();
            }
            // Only an answer asked for after the loss counts.
            if !self.devices.poll() && self.comeback.due(&self.devices.outputs.names, now) {
                self.bring_back(now);
            }
            if self.comeback.input_back(&self.devices.inputs.names) {
                self.audio.retry_input();
                self.info("The audio input is back.");
            }
        }
        self.offer_calibration();
    }

    /// The device failed or stalled. Its streams are closed by now, or will be
    /// when it is opened again. ASIO drivers are not waited for.
    pub(super) fn wait_for_audio(&mut self, now: Instant) {
        // What was really in use: a device that was missing when Wren opened
        // has the system default in its place.
        let Some(io) = self.audio.io.as_ref().filter(|io| !io.is_asio()) else { return };
        let output = self.settings.output_device.clone().filter(|name| name == io.output_name());
        let input = self.settings.input_device.clone().filter(|name| io.input_info().is_some_and(|i| i.0 == name));
        self.comeback.lost(output, input, now);
        self.comeback_looked = Some(now);
        self.devices.refresh_windows();
    }

    fn bring_back(&mut self, now: Instant) {
        // Opening the device by hand ends the waiting, so this is kept aside.
        let mut comeback = std::mem::take(&mut self.comeback);
        self.reopen_audio();
        let other = self.audio.io.as_ref().is_some_and(|io| !comeback.is_it(io.output_name()));
        if other {
            // It went away again just now, and Windows gave another.
            self.audio.io = None;
            self.audio.controller = None;
            self.audio.error = Some("the audio device is not connected".to_string());
        }
        if let Some(error) = self.audio.error.clone() {
            if comeback.failed(now) {
                self.report_error(format!("No sound: {error}. Wren tries again in a moment."));
            } else {
                self.report_error(format!("No sound: {error}. To try again, press Apply in Audio settings."));
            }
        } else if comeback.opened(&self.devices.inputs.names) {
            self.audio.hold_input();
            self.report_error("Audio is running again, but the audio input is not connected. Wren opens it when it is back.");
        } else {
            self.info("The audio device is back. Audio is running again.");
        }
        self.comeback = comeback;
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
    fn a_stalled_device_is_started_again_a_few_times_and_then_left() {
        let (mut restarts, start) = (stall_restarts(), Instant::now());
        let steps: Vec<_> = (0..5).map(|i| after_stall(false, &mut restarts, start + Duration::from_secs(i))).collect();
        assert_eq!(steps, [StallStep::Restart, StallStep::Restart, StallStep::Restart, StallStep::LeaveIt, StallStep::LeaveIt]);
        let later = start + STALL_WINDOW + Duration::from_secs(5);
        assert_eq!(after_stall(false, &mut restarts, later), StallStep::Restart, "a long time after, it may be tried again");
    }

    #[test]
    fn a_device_is_not_touched_while_a_take_is_still_open() {
        let (mut restarts, now) = (stall_restarts(), Instant::now());
        assert!((0..4).all(|_| after_stall(true, &mut restarts, now) == StallStep::LeaveIt));
        assert_eq!(after_stall(false, &mut restarts, now), StallStep::Restart, "none of those used up the allowance");
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_device_chosen_by_name_is_opened_when_it_is_back_and_no_other_is() {
        let (mut comeback, start) = (Comeback::default(), Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!comeback.due(&names(&["Speakers"]), start), "nothing is waited for");
        comeback.lost(Some("Interface".into()), None, start);
        assert!((1..100).all(|s| !comeback.due(&names(&["Speakers"]), at(s))));
        assert!(comeback.due(&names(&["Speakers", "Interface"]), at(100)), "plugged back in");
        assert!(comeback.is_it("Interface") && !comeback.is_it("Speakers"));
        assert!(!comeback.opened(&[]));
        assert!(!comeback.waiting() && !comeback.due(&names(&["Interface"]), at(200)), "once only");
    }

    #[test]
    fn the_system_default_is_opened_as_soon_as_there_is_any_device() {
        let (mut comeback, start) = (Comeback::default(), Instant::now());
        comeback.lost(None, None, start);
        assert!(!comeback.due(&names(&["Speakers"]), start), "not in the same moment");
        assert!(!comeback.due(&[], start + FIRST_TRY));
        assert!(comeback.due(&names(&["Speakers"]), start + FIRST_TRY));
        assert!(comeback.is_it("Speakers"));
    }

    #[test]
    fn a_device_that_does_not_open_is_tried_less_and_less_often_and_then_left() {
        let (mut comeback, start) = (Comeback::default(), Instant::now());
        comeback.lost(Some("Interface".into()), None, start);
        let (here, mut tried) = (names(&["Interface"]), Vec::new());
        for second in 0..120 {
            let now = start + Duration::from_secs(second);
            if comeback.due(&here, now) {
                tried.push(second);
                comeback.failed(now);
            }
        }
        assert_eq!(tried, [1, 3, 7, 15, 31]);
        assert!(!comeback.waiting());

        // Plugged in anew, it gets all its tries again.
        comeback.lost(Some("Interface".into()), None, start);
        assert!((0..4).all(|_| comeback.failed(start)));
        assert!(!comeback.due(&[], start));
        assert!(comeback.failed(start));
    }

    #[test]
    fn an_input_chosen_by_name_is_waited_for_and_none_is_opened_in_its_place() {
        let (mut comeback, now) = (Comeback::default(), Instant::now());
        comeback.lost(None, Some("Interface".into()), now);
        assert!(!comeback.input_back(&names(&["Interface"])), "the output comes first");
        assert!(comeback.opened(&names(&["Webcam"])), "still missing");
        assert!(comeback.waiting_for_input() && !comeback.input_back(&names(&["Webcam"])));
        assert!(comeback.input_back(&names(&["Webcam", "Interface"])));
        assert!(!comeback.waiting_for_input());

        comeback.lost(None, Some("Interface".into()), now);
        assert!(!comeback.opened(&names(&["Interface"])), "both came back together");
        assert!(!comeback.waiting_for_input());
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
