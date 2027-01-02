//! What Wren says about playing live: why a track's input is not heard, and
//! how late the drivers say it is.

use super::App;
use ld_core::{Project, TrackId};
use ld_core::model::MIN_VOLUME_DB;

/// What is known of the open device.
#[derive(Clone, Copy)]
pub(super) struct Device {
    pub stalled: bool,
    /// `None` while no input is open.
    pub input_rate: Option<u32>,
    pub output_rate: u32,
}

pub(super) fn device(app: &App) -> Option<Device> {
    let io = app.audio.io.as_ref()?;
    Some(Device {
        stalled: app.audio.stalled(),
        input_rate: io.input_info().map(|i| i.1),
        output_rate: io.sample_rate(),
    })
}

/// The first thing in the way of hearing what is played into a track.
#[derive(Debug, PartialEq)]
pub(super) enum Silence {
    NoDevice,
    Stalled,
    /// The track plays notes, not the audio input.
    Instrument,
    NotArmed,
    NoInput,
    Rates { input: u32, output: u32 },
    MonitorOff,
    Muted,
    MutedByLane,
    /// A track it plays into is muted, and it has no sends to get round that.
    MutedOnTheWay(String),
    OtherSoloed,
    FaderDown,
}

/// `None` if nothing Wren knows of is in the way with the song at `now`.
pub(super) fn why_silent(project: &Project, id: TrackId, now: f64, device: Option<Device>) -> Option<Silence> {
    let track = project.track(id)?;
    let Some(device) = device else { return Some(Silence::NoDevice) };
    if device.stalled {
        return Some(Silence::Stalled);
    }
    if track.has_instrument() {
        return Some(Silence::Instrument);
    }
    if !track.armed {
        return Some(Silence::NotArmed);
    }
    match device.input_rate {
        None => return Some(Silence::NoInput),
        Some(input) if input != device.output_rate => {
            return Some(Silence::Rates { input, output: device.output_rate });
        }
        Some(_) => {}
    }
    if !track.monitor {
        return Some(Silence::MonitorOff);
    }
    if track.mute {
        return Some(Silence::Muted);
    }
    if track.muted_at(now) {
        return Some(Silence::MutedByLane);
    }
    if track.sends.is_empty() {
        let mut next = track.output.and_then(|o| project.track(o));
        // A project never routes in a loop; the count is only a guard.
        for _ in 0..project.tracks.len() {
            let Some(on_the_way) = next else { break };
            if on_the_way.muted_at(now) {
                return Some(Silence::MutedOnTheWay(on_the_way.name.clone()));
            }
            next = on_the_way.output.and_then(|o| project.track(o));
        }
    }
    if project.tracks.iter().any(|t| t.soloed_at(now)) && !project.audible_at(now).contains(&id) {
        return Some(Silence::OtherSoloed);
    }
    if track.volume_db <= MIN_VOLUME_DB || project.master.volume_db <= MIN_VOLUME_DB {
        return Some(Silence::FaderDown);
    }
    None
}

fn khz(rate: u32) -> String {
    format!("{} kHz", f64::from(rate) / 1000.0)
}

impl Silence {
    /// A few words for the track list.
    pub fn short(&self) -> &'static str {
        match self {
            Silence::NoDevice => "No device",
            Silence::Stalled => "Driver stopped",
            Silence::Instrument => "Instrument",
            Silence::NotArmed => "Not armed",
            Silence::NoInput => "No input",
            Silence::Rates { .. } => "Rates differ",
            Silence::MonitorOff => "Mon off",
            Silence::Muted | Silence::MutedByLane => "Muted",
            Silence::MutedOnTheWay(_) => "Bus muted",
            Silence::OtherSoloed => "Not soloed",
            Silence::FaderDown => "Fader down",
        }
    }

    /// What is wrong and what to do about it.
    pub fn explain(&self) -> String {
        match self {
            Silence::NoDevice => "No sound: no audio device is open. Choose one in Options > Audio settings.".into(),
            Silence::Stalled => "No sound: the driver has stopped. Press Apply in Options > Audio settings.".into(),
            Silence::Instrument => "This track plays an instrument, not the audio input. Pick another track to play your guitar.".into(),
            Silence::NotArmed => "To hear your guitar, click the dot, then Mon. Use headphones.".into(),
            Silence::NoInput => "You can't hear your guitar: the input is not open. Check it in Options > Audio settings.".into(),
            Silence::Rates { input, output } => format!(
                "You can't hear your guitar: the input runs at {} and the output at {}. Set both to the same \
                 rate in Windows sound settings, then press Apply in Options > Audio settings.",
                khz(*input),
                khz(*output)
            ),
            Silence::MonitorOff => "You won't hear your guitar through Wren: Mon is off.".into(),
            Silence::Muted => "You won't hear your guitar: this track is muted (M).".into(),
            Silence::MutedByLane => "You won't hear your guitar here: this track's Mute lane is on.".into(),
            Silence::MutedOnTheWay(name) => {
                format!("You won't hear your guitar: \"{name}\", which this track plays into, is muted.")
            }
            Silence::OtherSoloed => "You won't hear your guitar: another track is soloed (S).".into(),
            Silence::FaderDown => "You won't hear your guitar: the volume of this track or the master is all the way down.".into(),
        }
    }

    /// Whether something is broken, as against switched off by choice.
    pub fn is_fault(&self) -> bool {
        matches!(self, Silence::NoDevice | Silence::Stalled | Silence::NoInput | Silence::Rates { .. })
    }
}

/// The delay of the open device as its drivers report it, in milliseconds.
/// Nothing here is measured, and what is beyond the driver, such as a wireless
/// headset, is not in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Reported {
    /// `None` while no input is open.
    pub input: Option<f64>,
    pub output: f64,
    /// How long live input waits between two devices.
    pub waiting: f64,
}

impl Reported {
    /// `latency` is the drivers' `(input, output)` in seconds, and `queued` the
    /// frames of input waiting.
    pub fn new(latency: (f64, f64), buffer: u32, queued: u32, rate: u32, input_open: bool) -> Self {
        let rate = f64::from(rate.max(1));
        Reported {
            input: input_open.then_some(latency.0 * 1000.0),
            // Never less than the buffer that has to be played.
            output: latency.1.max(f64::from(buffer) / rate) * 1000.0,
            waiting: if input_open { f64::from(queued) / rate * 1000.0 } else { 0.0 },
        }
    }

    /// From string to ear when the input is open, and the output alone if not.
    pub fn total(&self) -> f64 {
        self.input.unwrap_or(0.0) + self.output + self.waiting
    }

    pub fn describe(&self) -> String {
        format!("Reported delay: {}", self.figures())
    }

    /// The parts of the delay, and their sum.
    pub fn figures(&self) -> String {
        let Some(input) = self.input else { return format!("{:.1} ms (output only)", self.output) };
        let waiting = if self.waiting > 0.0 {
            format!(" + {:.1} ms between the two devices", self.waiting)
        } else {
            String::new()
        };
        format!("input {input:.1} ms + output {:.1} ms{waiting} = {:.1} ms", self.output, self.total())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ld_core::AutoTarget;

    #[test]
    fn a_lane_that_mutes_or_solos_is_named_while_it_is_on() {
        let (mut project, id) = playing();
        let other = project.add_track("drums");
        for (time, on) in [(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)] {
            project.add_auto_point(Some(id), &AutoTarget::Mute, time, on);
            project.add_auto_point(Some(other), &AutoTarget::Solo, time + 2.0, on);
        }
        let why = |now: f64| why_silent(&project, id, now, Some(GOOD));
        assert_eq!(why(0.5), None);
        assert_eq!(why(1.5), Some(Silence::MutedByLane));
        assert_eq!(why(2.5), None);
        assert_eq!(why(3.5), Some(Silence::OtherSoloed));
    }

    const GOOD: Device = Device { stalled: false, input_rate: Some(48_000), output_rate: 48_000 };

    fn playing() -> (Project, TrackId) {
        let mut project = Project::default();
        let id = project.add_track("guitar");
        let track = project.track_mut(id).unwrap();
        (track.armed, track.monitor) = (true, true);
        (project, id)
    }

    #[test]
    fn nothing_is_said_when_nothing_is_in_the_way() {
        let (project, id) = playing();
        assert_eq!(why_silent(&project, id, 0.0, Some(GOOD)), None);
    }

    #[test]
    fn the_device_is_looked_at_first() {
        let (mut project, id) = playing();
        project.track_mut(id).unwrap().mute = true;
        let why = |device| why_silent(&project, id, 0.0, device);
        assert_eq!(why(None), Some(Silence::NoDevice));
        assert_eq!(why(Some(Device { stalled: true, ..GOOD })), Some(Silence::Stalled));
        assert_eq!(why(Some(Device { input_rate: None, ..GOOD })), Some(Silence::NoInput));
        let rates = why(Some(Device { input_rate: Some(44_100), ..GOOD })).unwrap();
        assert_eq!(rates, Silence::Rates { input: 44_100, output: 48_000 });
        assert!(rates.explain().contains("44.1 kHz") && rates.explain().contains("48 kHz"));
        assert_eq!(why(Some(GOOD)), Some(Silence::Muted));
    }

    #[test]
    fn each_switch_is_named() {
        let (mut project, id) = playing();
        let why = |project: &Project| why_silent(project, id, 0.0, Some(GOOD));
        project.track_mut(id).unwrap().armed = false;
        assert_eq!(why(&project), Some(Silence::NotArmed));
        project.track_mut(id).unwrap().armed = true;
        project.track_mut(id).unwrap().monitor = false;
        assert_eq!(why(&project), Some(Silence::MonitorOff));
        project.track_mut(id).unwrap().monitor = true;

        project.track_mut(id).unwrap().volume_db = MIN_VOLUME_DB;
        assert_eq!(why(&project), Some(Silence::FaderDown));
        project.track_mut(id).unwrap().volume_db = 0.0;

        let other = project.add_track("drums");
        project.track_mut(other).unwrap().solo = true;
        assert_eq!(why(&project), Some(Silence::OtherSoloed));
        project.track_mut(id).unwrap().solo = true;
        assert_eq!(why(&project), None);
    }

    #[test]
    fn a_muted_bus_is_named() {
        let (mut project, id) = playing();
        let bus = project.add_track("amps");
        assert!(project.set_track_output(id, Some(bus)));
        project.track_mut(bus).unwrap().mute = true;
        assert_eq!(why_silent(&project, id, 0.0, Some(GOOD)), Some(Silence::MutedOnTheWay("amps".into())));
    }

    #[test]
    fn the_delay_adds_up_what_the_input_goes_through() {
        let all = Reported::new((0.005, 0.004), 96, 144, 48_000, true);
        assert!((all.total() - 12.0).abs() < 1.0e-9);
        assert!(all.describe().ends_with("= 12.0 ms"));
        // Without an input, only the way out is known.
        let out = Reported::new((0.005, 0.0), 480, 144, 48_000, false);
        assert_eq!(out, Reported { input: None, output: 10.0, waiting: 0.0 });
        assert_eq!(out.describe(), "Reported delay: 10.0 ms (output only)");
    }
}
