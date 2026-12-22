//! The Input levels window: a meter for every channel of the input, to see
//! which one the guitar is on and whether it arrives too loud or too quiet.
//! The input is open for it only while the window is.

use super::controls::{self, Btn};
use super::dialogs::Dialog;
use super::{App, theme};
use eframe::egui::{self, Id, RichText, Ui};
use ld_core::{InputRouting, TrackId};
use ld_dsp::util::gain_to_db;

/// At or above this a sample counts as having hit full scale.
const CLIPPED: f32 = 0.999;
/// Below these peaks, in decibels under full scale, there is nothing to speak
/// of, or very little. They are not a target to set the gain to.
const NOTHING_DB: f32 = -60.0;
const LOW_DB: f32 = -30.0;
/// A pluck goes on being described for this long.
const HOLD_SECONDS: f64 = 3.0;
/// How fast a bar falls back, in decibels a second.
const FALL_DB: f64 = 24.0;

/// What one channel has been doing.
#[derive(Clone, Copy, Debug, Default)]
struct Channel {
    shown: f32,
    held: f32,
    held_at: f64,
    clipped: bool,
}

#[derive(Debug, PartialEq)]
enum Level {
    Silent,
    Low,
    Signal,
    TooLoud,
}

impl Channel {
    /// Takes the loudest sample of the last `elapsed` seconds, at time `now`.
    fn feed(&mut self, peak: f32, now: f64, elapsed: f64) {
        self.shown = peak.max(self.shown * 10_f64.powf(-FALL_DB * elapsed / 20.0) as f32);
        if peak >= self.held || now - self.held_at > HOLD_SECONDS {
            (self.held, self.held_at) = (peak, now);
        }
        self.clipped |= peak >= CLIPPED;
    }

    fn level(&self) -> Level {
        let db = gain_to_db(self.held);
        if self.clipped {
            Level::TooLoud
        } else if self.held <= 0.0 || db < NOTHING_DB {
            Level::Silent
        } else if db < LOW_DB {
            Level::Low
        } else {
            Level::Signal
        }
    }
}

pub(super) struct LevelsForm {
    /// The track a clicked input is given to.
    track: Option<TrackId>,
    channels: Vec<Channel>,
    last: Option<f64>,
    /// Made-up peaks to draw instead of an input's, for pictures of the window.
    pub(super) pretend: Option<&'static [f32]>,
}

impl App {
    /// Opens the window. A clicked input goes to `track`, or if none is named
    /// to the track most likely meant.
    pub(super) fn open_input_levels(&mut self, track: Option<TrackId>) {
        let takes_audio = |id: &TrackId| {
            self.session.project.track(*id).is_some_and(|t| !t.has_instrument() && !t.folder)
        };
        let tracks = &self.session.project.tracks;
        let track = track
            .into_iter()
            .chain(self.session.selected_track)
            .chain(tracks.iter().filter(|t| t.armed).map(|t| t.id))
            .chain(tracks.iter().map(|t| t.id))
            .find(takes_audio);
        // Worth another try, now that it is asked for.
        self.audio.retry_input();
        self.dialog = Some(Dialog::Levels(LevelsForm { track, channels: Vec::new(), last: None, pretend: None }));
    }
}

/// Whether `routing` takes this channel.
fn takes(routing: InputRouting, channel: usize) -> bool {
    match routing {
        InputRouting::Mono { channel: c } => usize::from(c) == channel,
        InputRouting::Stereo { first_channel } => (usize::from(first_channel)..=usize::from(first_channel) + 1).contains(&channel),
    }
}

/// Measures every channel and returns how many there are.
fn measure(app: &App, form: &mut LevelsForm, now: f64) -> usize {
    let elapsed = form.last.map_or(0.0, |last| now - last);
    form.last = Some(now);
    if let Some(peaks) = form.pretend {
        form.channels.resize(peaks.len(), Channel::default());
        for (channel, &peak) in form.channels.iter_mut().zip(peaks) {
            channel.feed(peak, now, elapsed);
        }
        return peaks.len();
    }
    let (Some(io), Some(controller)) = (&app.audio.io, &app.audio.controller) else { return 0 };
    let Some((_, _, count)) = io.input_info() else { return 0 };
    form.channels.resize(count, Channel::default());
    for (i, channel) in form.channels.iter_mut().enumerate() {
        channel.feed(controller.shared().take_input_peak(i), now, elapsed);
    }
    count
}

fn rows(app: &mut App, ui: &mut Ui, form: &LevelsForm) {
    let routing = form.track.and_then(|id| app.session.project.track(id)).map(|t| t.input);
    let mut chosen = None;
    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
        egui::Grid::new("levels-grid").num_columns(3).spacing([16.0, 10.0]).show(ui, |ui| {
            for (i, channel) in form.channels.iter().enumerate() {
                let used = routing.is_some_and(|r| takes(r, i));
                let clicked = ui
                    .add_enabled_ui(routing.is_some(), |ui| controls::chip_response(ui, used, &format!("In {}", i + 1), 60.0).clicked())
                    .inner;
                if clicked {
                    chosen = Some(i);
                }
                controls::level_bar(ui, 210.0, channel.shown, channel.held);
                let (words, color) = match channel.level() {
                    Level::Silent => ("Silent", theme::c().dim),
                    Level::Low => ("Very low", theme::c().dim),
                    Level::Signal => ("Signal", theme::c().text),
                    Level::TooLoud => ("Too loud", theme::c().red_text),
                };
                ui.label(RichText::new(words).color(color));
                ui.end_row();
            }
        });
    });
    if let (Some(channel), Some(id)) = (chosen, form.track) {
        if let Some(track) = app.session.project.track_mut(id) {
            track.input = InputRouting::Mono { channel: channel as u16 };
        }
    }
}

/// What to do about what is arriving, if anything.
fn advice(channels: &[Channel]) -> Option<&'static str> {
    let any = |level| channels.iter().any(|c| c.level() == level);
    if any(Level::TooLoud) {
        Some("Too loud: turn down the gain knob on your interface, then press Reset.")
    } else if any(Level::Signal) {
        None
    } else if any(Level::Low) {
        Some("Very low. If that is you playing, turn up the gain knob on your interface.")
    } else {
        Some("Nothing yet. Check the cable and the gain knob, or choose another input device in Options > Audio settings.")
    }
}

pub(super) fn show(app: &mut App, ctx: &egui::Context, mut form: LevelsForm) -> Option<Dialog> {
    let now = ctx.input(|i| i.time);
    let count = measure(app, &mut form, now);
    ctx.request_repaint_after(std::time::Duration::from_millis(30));
    let mut close = false;
    let modal = controls::modal(Id::unique("input-levels")).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.heading("Input levels");
        ui.add_space(4.0);
        match form.track.and_then(|id| app.session.project.track(id)) {
            Some(track) => ui.label(format!("Pluck a string and click the input that moves. \"{}\" will use it.", track.name)),
            None => ui.label("Pluck a string and see which input moves. Add a track to give it one."),
        };
        if let Some((name, rate, _)) = app.audio.io.as_ref().and_then(|io| io.input_info()) {
            ui.label(RichText::new(format!("{name} at {rate} Hz")).color(theme::c().dim));
        }
        ui.add_space(8.0);
        if count == 0 {
            let why = if app.audio.io.is_none() && form.pretend.is_none() {
                "There is no audio device. Choose one in Options > Audio settings."
            } else {
                "The input is not open. Check it in Options > Audio settings."
            };
            ui.label(RichText::new(why).color(theme::c().warn));
        } else {
            rows(app, ui, &form);
            ui.add_space(8.0);
            if let Some(advice) = advice(&form.channels) {
                ui.label(advice);
            }
            ui.label(RichText::new("These meters only listen. Nothing is recorded.").color(theme::c().dim));
        }
        controls::footer(ui, |ui| {
            close = ui.add(Btn::main("Done")).clicked();
            if form.channels.iter().any(|c| c.clipped) && ui.add(Btn::quiet("Reset")).clicked() {
                form.channels.fill(Channel::default());
            }
        });
    });
    (!close && !modal.should_close()).then_some(Dialog::Levels(form))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pluck_is_described_for_a_while_after_it_dies_away() {
        let mut channel = Channel::default();
        assert_eq!(channel.level(), Level::Silent);
        channel.feed(0.3, 10.0, 0.0);
        channel.feed(0.0, 11.0, 1.0);
        assert_eq!(channel.level(), Level::Signal);
        assert!(channel.shown < 0.03, "the bar has fallen {FALL_DB} dB");
        channel.feed(0.0, 13.5, 2.5);
        assert_eq!(channel.level(), Level::Silent);
    }

    #[test]
    fn full_scale_is_remembered_until_reset() {
        let mut channel = Channel::default();
        channel.feed(1.0, 0.0, 0.0);
        channel.feed(0.1, 20.0, 20.0);
        assert_eq!(channel.level(), Level::TooLoud);
    }

    #[test]
    fn the_advice_goes_by_the_best_channel() {
        let at = |peak| {
            let mut channel = Channel::default();
            channel.feed(peak, 0.0, 0.0);
            channel
        };
        assert!(advice(&[at(0.0), at(0.0001)]).unwrap().starts_with("Nothing"));
        assert!(advice(&[at(0.0), at(0.01)]).unwrap().starts_with("Very low"));
        assert_eq!(advice(&[at(0.0), at(0.2)]), None);
        assert!(advice(&[at(1.0), at(0.2)]).unwrap().starts_with("Too loud"));
    }

    #[test]
    fn a_stereo_input_takes_two_channels() {
        let stereo = InputRouting::Stereo { first_channel: 2 };
        assert!(takes(stereo, 2) && takes(stereo, 3) && !takes(stereo, 4));
        assert!(takes(InputRouting::Mono { channel: 1 }, 1));
    }
}
