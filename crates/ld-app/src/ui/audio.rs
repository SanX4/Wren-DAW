//! The device, the engine and the loaded audio, kept in step with the project.

use ld_core::{Project, TrackId};
use ld_engine::device::{AudioIo, OutputChoice};
use ld_engine::MidiFeed;
use ld_engine::midi_in::{MidiInputPort, open_midi_input};
use ld_engine::{Controller, LiveOptions, LoadedMedia, MediaLibrary, RecordedMidi, StretchKey};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::collections::HashSet;
use ld_vst::PluginHost;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Rate used when no output device can be opened, so editing and export work.
const FALLBACK_RATE: u32 = 48_000;

/// A device that asks for no audio for this long has stopped. Even a large
/// buffer is asked for many times a second.
const QUIET_LIMIT: Duration = Duration::from_secs(2);
/// Looks further apart than this prove nothing: the window may have been held
/// up, by a file picker or by the device itself being reopened.
const LONG_GAP: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq)]
pub enum Pulse {
    Stopped,
    Resumed,
}

/// Notices a device that stops asking for audio without reporting an error, as
/// some ASIO drivers do.
#[derive(Default)]
struct Watchdog {
    callbacks: u64,
    quiet_since: Option<Instant>,
    looked: Option<Instant>,
    stalled: bool,
}

impl Watchdog {
    /// `callbacks` counts the requests for audio so far.
    fn look(&mut self, callbacks: u64, now: Instant) -> Option<Pulse> {
        let held_up = self.looked.replace(now).is_none_or(|before| now.duration_since(before) > LONG_GAP);
        let moved = callbacks != self.callbacks;
        self.callbacks = callbacks;
        if moved || held_up {
            self.quiet_since = Some(now);
        }
        if moved {
            return std::mem::take(&mut self.stalled).then_some(Pulse::Resumed);
        }
        if !self.stalled && self.quiet_since.is_some_and(|since| now.duration_since(since) >= QUIET_LIMIT) {
            self.stalled = true;
            return Some(Pulse::Stopped);
        }
        None
    }
}

/// How many times a driver may be restarted at its own request within
/// [`RESTART_WINDOW`]. Changing a few settings in its control panel asks once
/// for each; a driver that keeps asking would otherwise restart without end.
const RESTARTS_ALLOWED: usize = 5;
const RESTART_WINDOW: Duration = Duration::from_secs(20);

pub struct Restarts {
    times: Vec<Instant>,
    limit: usize,
    window: Duration,
}

impl Default for Restarts {
    fn default() -> Self {
        Restarts::with(RESTARTS_ALLOWED, RESTART_WINDOW)
    }
}

impl Restarts {
    /// At most `limit` restarts within `window`.
    pub fn with(limit: usize, window: Duration) -> Self {
        Restarts { times: Vec::new(), limit, window }
    }

    /// Whether to restart now. Counts it if so.
    pub fn allow(&mut self, now: Instant) -> bool {
        let window = self.window;
        self.times.retain(|&then| now.duration_since(then) < window);
        let allowed = self.times.len() < self.limit;
        if allowed {
            self.times.push(now);
        }
        allowed
    }
}

pub struct Audio {
    pub io: Option<AudioIo>,
    pub controller: Option<Controller>,
    pub library: MediaLibrary,
    /// Changes whenever the library does.
    revision: u64,
    /// What the engine was last given, with the library's and the plugins'
    /// revisions.
    sent: Option<(Project, LiveOptions, u64, u64)>,
    /// Why there is no sound.
    pub error: Option<String>,
    /// Armed tracks for which opening the input failed, so it is not retried
    /// every frame.
    input_failed_for: Option<Vec<TrackId>>,
    /// The open MIDI keyboard, whose notes go to the engine.
    midi: Option<MidiInputPort>,
    /// A MIDI input that could not be opened, so it is not retried every frame.
    midi_failed_for: Option<String>,
    /// A MIDI input being opened, and what it will give.
    midi_opening: Option<(String, Receiver<Result<(MidiInputPort, MidiFeed), String>>)>,
    /// A new device starts with a new one.
    watchdog: Watchdog,
}

impl Audio {
    /// Never fails: without a device the app still edits and exports.
    pub fn open(output: OutputChoice<'_>) -> Self {
        let (io, controller, error) = match AudioIo::open(output) {
            Ok((io, controller)) => (Some(io), Some(controller), None),
            Err(e) => (None, None, Some(e.to_string())),
        };
        let rate = controller.as_ref().map_or(FALLBACK_RATE, Controller::sample_rate);
        Audio {
            io,
            controller,
            library: MediaLibrary::new(rate),
            revision: 0,
            sent: None,
            error,
            input_failed_for: None,
            midi: None,
            midi_failed_for: None,
            midi_opening: None,
            watchdog: Watchdog::default(),
        }
    }

    /// An engine with no device behind it; the test runs the audio side.
    #[cfg(test)]
    pub fn detached(controller: Controller) -> Self {
        Audio {
            io: None,
            library: MediaLibrary::new(controller.sample_rate()),
            controller: Some(controller),
            revision: 0,
            sent: None,
            error: None,
            input_failed_for: None,
            midi: None,
            midi_failed_for: None,
            midi_opening: None,
            watchdog: Watchdog::default(),
        }
    }

    /// Call every frame. Says when the open device stops asking for audio, and
    /// when it starts again.
    pub fn watch(&mut self, now: Instant) -> Option<Pulse> {
        let (Some(_), Some(controller)) = (&self.io, &self.controller) else { return None };
        let callbacks = controller.shared().callbacks();
        self.watchdog.look(callbacks, now)
    }

    /// Whether the open device has stopped asking for audio.
    pub fn stalled(&self) -> bool {
        self.watchdog.stalled
    }

    pub fn rate(&self) -> u32 {
        self.library.sample_rate()
    }

    pub fn insert(&mut self, path: PathBuf, media: LoadedMedia) {
        // Stretched copies of what it replaces are out of date.
        self.library.retain_stretched(|key| key.path != path);
        self.library.insert(path, media);
        self.revision += 1;
    }

    /// `to` is a copy of `from`, so plays from the same audio.
    pub fn alias(&mut self, from: &Path, to: &Path) {
        self.library.alias(from, to);
        self.revision += 1;
    }

    pub fn insert_stretched(&mut self, key: StretchKey, media: LoadedMedia) {
        self.library.insert_stretched(key, media);
        self.revision += 1;
    }

    /// Drops the stretched copies no clip plays any more.
    pub fn keep_stretched(&mut self, keys: &HashSet<StretchKey>) {
        let before = self.library.stretched_count();
        self.library.retain_stretched(|key| keys.contains(key));
        if self.library.stretched_count() != before {
            self.revision += 1;
        }
    }

    /// Drops the audio of files `project` does not have. For when it replaces
    /// another: within one project, undo may ask for any of them again.
    pub fn forget_others(&mut self, project: &Project) {
        self.library.retain(|path| project.media.iter().any(|m| m.path == path));
        self.revision += 1;
    }

    /// Sends the project to the engine if anything it plays has changed. With
    /// `at_loop` it takes over when the loop next goes round, as the Speed
    /// Trainer's next speed does; until then, whatever is sent waits as well.
    pub fn sync(&mut self, project: &Project, options: LiveOptions, plugins: &mut PluginHost, at_loop: bool) {
        let Some(controller) = &mut self.controller else { return };
        controller.collect_garbage();
        let found = plugins.revision();
        let current = self.sent.as_ref().is_some_and(|(sent, o, library, p)| {
            *o == options && *library == self.revision && *p == found && sent.same_content(project)
        });
        let sent = !current
            && if at_loop {
                controller.update_at_loop(project, &self.library, options, plugins)
            } else {
                controller.update_with_plugins(project, &self.library, options, plugins)
            };
        if sent {
            self.sent = Some((project.clone(), options, self.revision, found));
        }
    }

    /// Lets the next [`sync_input`](Self::sync_input) try an input that failed
    /// to open.
    pub fn retry_input(&mut self) {
        self.input_failed_for = None;
    }

    /// Opens the input while any track is armed, or while `listening` for the
    /// Input levels window, and releases it otherwise, so the microphone is
    /// only in use when recording is possible or its levels are asked for.
    /// Returns an error the first time opening fails.
    pub fn sync_input(&mut self, project: &Project, device: Option<&str>, listening: bool) -> Option<String> {
        let (Some(io), Some(controller)) = (&mut self.io, &mut self.controller) else { return None };
        // Instrument tracks record notes, not audio.
        let armed: Vec<TrackId> =
            project.tracks.iter().filter(|t| t.armed && !t.has_instrument()).map(|t| t.id).collect();
        if armed.is_empty() && !listening {
            io.close_input(controller);
            self.input_failed_for = None;
            return None;
        }
        if io.input_info().is_some() || self.input_failed_for.as_ref() == Some(&armed) {
            return None;
        }
        match io.open_input(controller, device) {
            Ok(()) => None,
            Err(e) => {
                self.input_failed_for = Some(armed);
                Some(format!("Could not open the audio input: {e}"))
            }
        }
    }
}

impl Audio {
    /// Opens the MIDI input called `wanted`, closing any other, and hands its
    /// notes to the engine. It is opened on a thread of its own, as Windows can
    /// take seconds over it. Returns an error the first time opening fails.
    pub fn sync_midi(&mut self, wanted: Option<&str>) -> Option<String> {
        let controller = self.controller.as_mut()?;
        if self.midi.as_ref().map(|m| m.name.as_str()) == wanted {
            return None;
        }
        if self.midi.take().is_some() {
            controller.set_midi(None);
        }
        let Some(name) = wanted else {
            self.midi_failed_for = None;
            self.midi_opening = None;
            return None;
        };
        if self.midi_failed_for.as_deref() == Some(name) {
            return None;
        }
        let Some((_, opened)) = self.midi_opening.as_ref().filter(|(asked, _)| asked == name) else {
            let (send, opened) = channel();
            let asked = name.to_string();
            std::thread::spawn(move || {
                let _ = send.send(open_midi_input(&asked));
            });
            self.midi_opening = Some((name.to_string(), opened));
            return None;
        };
        let opened = match opened.try_recv() {
            Ok(opened) => opened,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("the driver stopped".to_string()),
        };
        self.midi_opening = None;
        match opened {
            Ok((port, feed)) => {
                // Opened again if the engine is too busy to take it.
                if controller.set_midi(Some(feed)) {
                    self.midi = Some(port);
                    self.midi_failed_for = None;
                }
                None
            }
            Err(e) => {
                self.midi_failed_for = Some(name.to_string());
                Some(format!("Could not open the MIDI input {name}: {e}"))
            }
        }
    }

    /// The MIDI input in use.
    pub fn midi_input(&self) -> Option<&str> {
        self.midi.as_ref().map(|m| m.name.as_str())
    }

    /// Moves the notes recorded from the MIDI input into `into`.
    pub fn take_recorded_midi(&mut self, into: &mut Vec<RecordedMidi>) {
        if let Some(midi) = &mut self.midi {
            midi.take_recorded(into);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks every half second, as the editor does when idle, and returns
    /// what changed and when.
    fn run(watchdog: &mut Watchdog, start: Instant, looks: std::ops::Range<u32>, callbacks: fn(u32) -> u64) -> Vec<(u32, Pulse)> {
        looks
            .filter_map(|i| watchdog.look(callbacks(i), start + Duration::from_millis(500) * i).map(|p| (i, p)))
            .collect()
    }

    #[test]
    fn a_driver_that_keeps_asking_to_restart_is_given_up_on_for_a_while() {
        let (mut restarts, start) = (Restarts::default(), Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!((0..5).all(|i| restarts.allow(at(i))));
        assert!(!restarts.allow(at(5)));
        assert!(!restarts.allow(at(19)));
        assert!(restarts.allow(at(20)), "the first one is now long enough ago");
        assert!(!restarts.allow(at(20)));
    }

    #[test]
    fn a_device_that_keeps_asking_for_audio_is_left_alone() {
        let mut watchdog = Watchdog::default();
        assert!(run(&mut watchdog, Instant::now(), 0..40, |i| u64::from(i) * 50).is_empty());
    }

    #[test]
    fn silence_from_the_driver_is_reported_once_and_so_is_its_return() {
        let (mut watchdog, start) = (Watchdog::default(), Instant::now());
        let stops = run(&mut watchdog, start, 0..40, |i| u64::from(i.min(10)));
        assert_eq!(stops, [(14, Pulse::Stopped)], "two seconds after the last request");
        assert!(watchdog.stalled);
        let back = run(&mut watchdog, start, 40..50, u64::from);
        assert_eq!(back, [(40, Pulse::Resumed)]);
        assert!(!watchdog.stalled);
    }

    #[test]
    fn a_driver_that_never_starts_is_reported() {
        let stops = run(&mut Watchdog::default(), Instant::now(), 0..20, |_| 0);
        assert_eq!(stops, [(4, Pulse::Stopped)]);
    }

    #[test]
    fn time_the_window_was_held_up_does_not_count() {
        let (mut watchdog, start) = (Watchdog::default(), Instant::now());
        assert_eq!(watchdog.look(5, start), None);
        // Ten seconds in a file picker, then a device that has not run yet.
        let after = start + Duration::from_secs(10);
        assert_eq!(watchdog.look(5, after), None);
        assert_eq!(watchdog.look(6, after + Duration::from_millis(500)), None);
    }
}
