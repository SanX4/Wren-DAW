//! The window that sets how far recordings are moved earlier, for the audio
//! setup in use, and measures it with a loopback cable.
//!
//! While it is open the engine is in calibration mode: nothing is heard but the
//! test clicks, so that a cable from output to input cannot feed back.

use super::controls::{self, Btn};
use super::dialogs::Dialog;
use super::{App, theme};
use eframe::egui::{self, Id, RichText, Ui};
use ld_engine::calibrate;
use ld_engine::device::input_device_name;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Measurements made one after another. The middle one is offered, and how far
/// apart they are says how steady the setup is.
const TRIES: usize = 3;
/// Time for an input just opened to start, and for the transport to stop
/// between tries.
const SETTLE: Duration = Duration::from_millis(500);
/// A try still going after this long is not going to end.
const GIVE_UP: Duration = Duration::from_secs(10);
/// Tries further apart than this are pointed out, in milliseconds.
const STEADY_MS: f64 = 2.0;

pub(super) struct CalibrateForm {
    /// The Windows input that would be opened, to name the setup before it is.
    input_name: String,
    /// The input the cable goes into, counted from 1.
    input: u16,
    state: State,
    /// The figure was changed and the settings are not written yet.
    unsaved: bool,
    /// The setup and its audio figure when the window first knew it, to ask
    /// about earlier recordings if it changes.
    began_with: Option<(String, f32)>,
}

#[derive(Debug, PartialEq)]
enum State {
    Ready,
    /// About to start the next try. `delays` are those measured, in ms.
    Waiting { since: Instant, delays: Vec<f64> },
    Measuring { since: Instant, delays: Vec<f64> },
    Done { middle: f64, spread: f64 },
    Failed(String),
}

/// Where the test recordings are made. They are deleted with the window.
fn test_folder() -> PathBuf {
    std::env::temp_dir().join(format!("wren-calibration-{}", std::process::id()))
}

/// The state after `delays`, in milliseconds: another try, or the result.
fn next_state(mut delays: Vec<f64>, now: Instant) -> State {
    if delays.len() < TRIES {
        return State::Waiting { since: now, delays };
    }
    delays.sort_by(f64::total_cmp);
    State::Done { middle: delays[delays.len() / 2], spread: delays[delays.len() - 1] - delays[0] }
}

impl App {
    /// Stops the transport, silences the song and gives the window to show.
    pub(super) fn begin_calibration(&mut self) -> Dialog {
        self.stop();
        if let Some(controller) = &mut self.audio.controller {
            controller.set_calibrating(true);
        }
        self.calibrating = true;
        let input_name = match &self.audio.io {
            Some(_) => input_device_name(self.settings.input_device.as_deref()).unwrap_or_default(),
            None => String::new(),
        };
        // The input an armed track records is the likely one for the cable.
        let armed = self.session.project.tracks.iter().find(|t| t.armed && !t.has_instrument());
        let input = match armed.map(|t| t.input) {
            Some(ld_core::InputRouting::Mono { channel }) => channel + 1,
            Some(ld_core::InputRouting::Stereo { first_channel }) => first_channel + 1,
            None => 1,
        };
        Dialog::Calibrate(CalibrateForm { input_name, input, state: State::Ready, unsaved: false, began_with: None })
    }

    /// Brings the song back once the window is gone, however it went, and
    /// drops a test that was under way.
    pub(super) fn tidy_calibration(&mut self) {
        if !self.calibrating || matches!(self.dialog, Some(Dialog::Calibrate(_))) {
            return;
        }
        self.calibrating = false;
        if let (Some(io), Some(controller)) = (&mut self.audio.io, &mut self.audio.controller) {
            if io.is_recording() {
                let _ = io.finish_test(controller);
            }
        }
        if let Some(controller) = &mut self.audio.controller {
            controller.set_calibrating(false);
        }
        let _ = std::fs::remove_dir_all(test_folder());
    }

    /// Opens the input and checks that it has the one asked for.
    fn open_test_input(&mut self, input: u16) -> Result<(), String> {
        let (Some(io), Some(controller)) = (&mut self.audio.io, &mut self.audio.controller) else {
            return Err("There is no audio device.".to_string());
        };
        if io.input_info().is_none() {
            io.open_input(controller, self.settings.input_device.as_deref())
                .map_err(|e| format!("Could not open the audio input: {e}"))?;
        }
        match io.input_info() {
            Some((_, _, channels)) if usize::from(input) <= channels => Ok(()),
            Some((name, _, channels)) => Err(format!("{name} has only {channels} input(s).")),
            None => Err("Could not open the audio input.".to_string()),
        }
    }

    /// Starts the next try, or ends the one under way once it is long enough.
    fn run_calibration(&mut self, form: &mut CalibrateForm) {
        let (Some(io), Some(controller)) = (&mut self.audio.io, &mut self.audio.controller) else { return };
        let now = Instant::now();
        match &mut form.state {
            State::Waiting { since, delays } if since.elapsed() >= SETTLE => {
                let folder = test_folder();
                let path = folder.join(format!("try-{}.wav", delays.len() + 1));
                let _ = std::fs::remove_file(&path);
                let started = std::fs::create_dir_all(&folder)
                    .map_err(|e| e.to_string())
                    .and_then(|()| io.start_test(controller, form.input - 1, path).map_err(|e| e.to_string()));
                let delays = std::mem::take(delays);
                form.state = match started {
                    Ok(()) => State::Measuring { since: now, delays },
                    Err(e) => State::Failed(format!("Could not start the test: {e}.")),
                };
            }
            State::Measuring { since, delays } => {
                // At first the position may still be that of the last try.
                let long_enough = since.elapsed() > Duration::from_millis(300)
                    && controller.is_capturing()
                    && controller.position() >= calibrate::SECONDS;
                if long_enough {
                    let mut delays = std::mem::take(delays);
                    form.state = match io.finish_test(controller) {
                        Ok(Some(seconds)) => {
                            delays.push(seconds * 1000.0);
                            next_state(delays, now)
                        }
                        Ok(None) => State::Failed(format!(
                            "Wren did not hear its test clicks on input {}. Check the cable and the input number, \
                             and turn up the input's gain.",
                            form.input
                        )),
                        Err(e) => State::Failed(format!("The test failed: {e}.")),
                    };
                } else if since.elapsed() > GIVE_UP {
                    let _ = io.finish_test(controller);
                    form.state = State::Failed("The audio device is not responding.".to_string());
                }
            }
            _ => {}
        }
    }

    fn keep_calibration(&mut self, unsaved: bool) {
        // Tests leave the real settings file alone.
        if unsaved && cfg!(not(test)) {
            if let Err(e) = self.settings.save() {
                self.report_error(format!("Could not save settings: {e}"));
            }
        }
    }
}

/// The figure in use for `setup`, which can also be typed.
fn figure(app: &mut App, ui: &mut Ui, form: &mut CalibrateForm, setup: &str, busy: bool) {
    ui.label(controls::strong(setup));
    let mut offset = app.settings.record_offset(setup);
    ui.horizontal(|ui| {
        ui.label("Move recordings earlier by");
        let value = egui::DragValue::new(&mut offset).range(-500.0..=500.0).speed(0.1).max_decimals(1).suffix(" ms");
        if ui.add_enabled(!busy, value).changed() {
            app.settings.record_offsets.insert(setup.to_string(), offset);
            form.unsaved = true;
        }
    });
    let kept = if app.settings.record_offsets.contains_key(setup) {
        "Kept for this setup. Other setups have their own."
    } else {
        "This setup has no figure of its own yet."
    };
    ui.label(RichText::new(kept).color(theme::c().dim));
    ui.add_space(4.0);
    // Notes from a MIDI keyboard do not go through the interface's input, so
    // their delay is a figure of its own. It is set by hand.
    let mut midi = app.settings.midi_record_offset(setup);
    ui.horizontal(|ui| {
        ui.label("Move notes from a MIDI keyboard earlier by");
        let value = egui::DragValue::new(&mut midi).range(-500.0..=500.0).speed(0.1).max_decimals(1).suffix(" ms");
        if ui.add_enabled(!busy, value).changed() {
            app.settings.midi_record_offsets.insert(setup.to_string(), midi);
            form.unsaved = true;
        }
    });
}

fn step_number(ui: &mut Ui, number: u32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::new(10.0, 16.0), egui::Sense::hover());
    ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, number, theme::semibold(13.0), theme::c().violet_text);
}

/// One numbered step of the measuring, its words beside its number.
fn step(ui: &mut Ui, number: u32, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        step_number(ui, number);
        ui.add(egui::Label::new(text).wrap());
    });
}

pub(super) fn show(app: &mut App, ctx: &egui::Context, mut form: CalibrateForm) -> Option<Dialog> {
    app.run_calibration(&mut form);
    // A device just opened has not said its buffer size yet.
    let setup = match (&app.audio.io, &app.audio.controller) {
        (Some(io), Some(controller)) => {
            (controller.shared().callbacks() > 0).then(|| io.setup_name(&form.input_name))
        }
        _ => None,
    };
    let no_device = app.audio.io.is_none();
    let busy = matches!(form.state, State::Waiting { .. } | State::Measuring { .. });
    let mut start = false;
    let mut stop = false;
    let mut use_it = None;
    let mut close = false;
    let modal = controls::modal(Id::unique("calibrate")).show(ctx, |ui| {
        ui.set_width(480.0);
        ui.heading("Calibrate recording");
        ui.add_space(6.0);
        controls::note(ui, |ui| match &setup {
            Some(setup) => figure(app, ui, &mut form, setup, busy),
            None if no_device => {
                ui.label("There is no audio device. Choose one in Options > Audio settings.");
            }
            None => {
                ui.label("Waiting for the audio device...");
            }
        });
        ui.add_space(12.0);
        ui.label(controls::strong("To measure it"));
        ui.add_space(2.0);
        step(
            ui,
            1,
            "Make sure the setup above plays through your interface. Then run a cable from one of its \
             outputs to one of its inputs. A guitar cable works.",
        );
        step(
            ui,
            2,
            "Switch your speakers off and take headphones off. Leave the interface's output volume up: \
             the clicks go through it.",
        );
        step(ui, 3, "Switch off the interface's direct monitoring.");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            step_number(ui, 4);
            ui.label("The cable goes into input");
            ui.add_enabled(!busy, egui::DragValue::new(&mut form.input).range(1..=64).speed(0.1));
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("Your song is not heard while this window is open. Unplug the cable before closing it.")
                .color(theme::c().dim),
        );
        ui.add_space(6.0);
        match &form.state {
            State::Ready => {}
            State::Waiting { delays, .. } | State::Measuring { delays, .. } => {
                ui.horizontal(|ui| {
                    controls::busy(ui);
                    ui.label(format!("Playing test clicks, try {} of {TRIES}...", delays.len() + 1));
                });
            }
            State::Done { middle, spread } => {
                ui.label(controls::strong(format!("Measured: {middle:.1} ms")));
                if *spread <= STEADY_MS {
                    ui.label(format!("The {TRIES} tries were within {spread:.1} ms of each other."));
                } else {
                    ui.label(
                        RichText::new(format!(
                            "The {TRIES} tries were {spread:.1} ms apart, so this setup's delay changes from one \
                             start to the next. The middle one is shown."
                        ))
                        .color(theme::c().warn),
                    );
                }
            }
            State::Failed(why) => {
                ui.label(RichText::new(why).color(theme::c().warn));
            }
        }
        controls::footer(ui, |ui| match form.state {
            State::Waiting { .. } | State::Measuring { .. } => stop = ui.add(Btn::soft("Stop")).clicked(),
            State::Done { middle, .. } => {
                if ui.add_enabled(setup.is_some(), Btn::main("Use it")).clicked() {
                    use_it = Some(middle);
                }
                start = ui.add(Btn::soft("Measure again")).clicked();
                close = ui.add(Btn::quiet("Close")).clicked();
            }
            State::Ready | State::Failed(_) => {
                start = ui.add_enabled(setup.is_some(), Btn::main("Start")).clicked();
                close = ui.add(Btn::quiet("Close")).clicked();
            }
        });
    });
    if form.began_with.is_none() {
        form.began_with = setup.as_ref().map(|s| (s.clone(), app.settings.record_offset(s)));
    }
    if close || modal.should_close() {
        app.keep_calibration(form.unsaved);
        // Recordings made with the old figure may be moved by the difference.
        return form.began_with.as_ref().and_then(|(setup, before)| app.ask_to_move_takes(setup, *before));
    }
    if stop {
        if let (Some(io), Some(controller)) = (&mut app.audio.io, &mut app.audio.controller) {
            if io.is_recording() {
                let _ = io.finish_test(controller);
            }
        }
        form.state = State::Ready;
    }
    if let (Some(middle), Some(setup)) = (use_it, &setup) {
        app.settings.record_offsets.insert(setup.clone(), (middle * 10.0).round() as f32 / 10.0);
        app.keep_calibration(true);
        form.unsaved = false;
        form.state = State::Ready;
    }
    if start {
        form.state = match app.open_test_input(form.input) {
            Ok(()) => State::Waiting { since: Instant::now(), delays: Vec::new() },
            Err(why) => State::Failed(why),
        };
    }
    Some(Dialog::Calibrate(form))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_tries_give_the_middle_one_and_how_far_apart_they_were() {
        let now = Instant::now();
        assert_eq!(next_state(vec![5.0], now), State::Waiting { since: now, delays: vec![5.0] });
        assert_eq!(next_state(vec![5.0, 9.0, 6.0], now), State::Done { middle: 6.0, spread: 4.0 });
    }
}
