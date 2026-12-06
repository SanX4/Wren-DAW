//! The UI-thread half of the engine.

use crate::external::{EffectProvider, NoPlugins};
use crate::graph::{CompileContext, FxKey, MeterBank, compile};
use crate::library::MediaLibrary;
use crate::practice::PracticeSettings;
use crate::processor::{Command, Garbage, MidiFeed, MonitorFeed, Processor};
use crate::shared::Shared;
use crate::stream::Streamer;
use ld_core::{Project, TrackId};
use rtrb::{Consumer, Producer, RingBuffer};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering::{Acquire, Relaxed};

const QUEUE_LENGTH: usize = 256;
/// Slots graph updates leave free, so transport commands always get through.
const RESERVED_SLOTS: usize = 16;

/// Playback settings that are not part of the project.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiveOptions {
    pub metronome: bool,
}

pub struct Controller {
    sample_rate: u32,
    commands: Producer<Command>,
    garbage: Consumer<Garbage>,
    shared: Arc<Shared>,
    live_fx: HashSet<FxKey>,
    meters: MeterBank,
    unavailable: Vec<String>,
    /// Reads long files ahead of the playhead. `None` when rendering offline.
    streamer: Option<Streamer>,
}

/// Creates a connected controller and processor.
pub fn engine(sample_rate: u32) -> (Controller, Processor) {
    let (command_tx, command_rx) = RingBuffer::new(QUEUE_LENGTH);
    let (garbage_tx, garbage_rx) = RingBuffer::new(QUEUE_LENGTH);
    let shared = Arc::new(Shared::default());
    let processor = Processor::new(sample_rate, command_rx, garbage_tx, shared.clone());
    let streamer = Some(Streamer::new(sample_rate, shared.clone()));
    let controller = Controller {
        streamer,
        sample_rate,
        commands: command_tx,
        garbage: garbage_rx,
        shared,
        live_fx: HashSet::new(),
        meters: MeterBank::default(),
        unavailable: Vec::new(),
    };
    (controller, processor)
}

impl Controller {
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Sends the project to the audio thread. Returns false if the queue is
    /// full, which happens when the device has stopped; try again later.
    ///
    /// `library` must use the engine's sample rate. Plugin slots pass audio
    /// through; use [`Controller::update_with_plugins`] to load them.
    pub fn update(&mut self, project: &Project, library: &MediaLibrary, options: LiveOptions) -> bool {
        self.update_with_plugins(project, library, options, &mut NoPlugins)
    }

    /// [`Controller::update`], taking plugin instances from `plugins`.
    pub fn update_with_plugins(
        &mut self,
        project: &Project,
        library: &MediaLibrary,
        options: LiveOptions,
        plugins: &mut dyn EffectProvider,
    ) -> bool {
        assert_eq!(library.sample_rate(), self.sample_rate, "library and engine rates differ");
        self.collect_garbage();
        if self.commands.slots() <= RESERVED_SLOTS {
            return false;
        }
        // Plugins that are new to the engine can start side by side.
        let plugin_slots: Vec<_> = project.fx_slots().filter(|s| Project::is_plugin_kind(&s.kind)).collect();
        plugins.prefetch(&plugin_slots, self.sample_rate);
        let mut context = CompileContext {
            library,
            live_fx: &self.live_fx,
            meters: &mut self.meters,
            metronome: options.metronome,
            plugins,
            streamer: self.streamer.as_mut(),
            unavailable: Vec::new(),
        };
        let (graph, live) = compile(project, &mut context);
        self.unavailable = context.unavailable;
        let plan = graph.disk_plan();
        let sent = self.commands.push(Command::Graph(Box::new(graph))).is_ok();
        if sent {
            self.live_fx = live;
            if let Some(streamer) = &mut self.streamer {
                streamer.follow(plan);
            }
        }
        sent
    }

    /// For a processor that renders faster than it could be heard: it reads
    /// long files itself instead of having them read ahead.
    pub(crate) fn render_offline(&mut self) {
        self.streamer = None;
    }

    /// Says where playing would start from, so that long files are ready
    /// there. Call it when the edit cursor moves while stopped.
    pub fn set_cursor(&mut self, seconds: f64) {
        let sample = (seconds.max(0.0) * f64::from(self.sample_rate)).round() as i64;
        self.shared.cursor.store(sample, Relaxed);
    }

    /// Plugins that were switched on but could not be supplied in the last
    /// update.
    pub fn unavailable_plugins(&self) -> &[String] {
        &self.unavailable
    }

    /// Frees what the audio thread has finished with. Call regularly.
    pub fn collect_garbage(&mut self) {
        while self.garbage.pop().is_ok() {}
    }

    fn send(&mut self, command: Command) -> bool {
        self.commands.push(command).is_ok()
    }

    pub fn play(&mut self) -> bool {
        self.send(Command::Play)
    }

    pub(crate) fn record(&mut self) -> bool {
        self.send(Command::Record)
    }

    /// Plays and records notes from the MIDI input, with no audio being
    /// recorded. [`Controller::stop`] ends it.
    pub fn record_notes(&mut self) -> bool {
        self.record()
    }

    pub fn stop(&mut self) -> bool {
        self.send(Command::Stop)
    }

    /// Switches calibration mode, in which the output carries only the test
    /// clicks while the transport runs and is silent otherwise. See
    /// [`crate::calibrate`].
    pub fn set_calibrating(&mut self, on: bool) -> bool {
        self.send(Command::Calibrating(on))
    }

    pub fn seek(&mut self, seconds: f64) -> bool {
        let sample = (seconds.max(0.0) * f64::from(self.sample_rate)).round() as i64;
        let sent = self.send(Command::Seek(sample));
        if sent {
            // Shown at once, even before the audio thread runs again.
            self.shared.position.store(sample, Relaxed);
        }
        sent
    }

    /// Notes from a MIDI keyboard, or none.
    pub fn set_midi(&mut self, feed: Option<MidiFeed>) -> bool {
        self.send(Command::Midi(feed))
    }

    pub fn set_monitor(&mut self, feed: Option<MonitorFeed>) -> bool {
        self.collect_garbage();
        self.send(Command::Monitor(feed))
    }

    pub fn position(&self) -> f64 {
        self.shared.position.load(Relaxed) as f64 / f64::from(self.sample_rate)
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Acquire)
    }

    pub fn is_capturing(&self) -> bool {
        self.shared.capturing.load(Acquire)
    }

    /// Peaks since the last call. `None` selects the master bus.
    pub fn take_peaks(&self, strip: Option<TrackId>) -> (f32, f32) {
        self.meters.existing(strip).map_or((0.0, 0.0), |m| m.take())
    }

    /// Sends new practice metronome settings. A running click keeps its beat.
    pub fn set_practice(&mut self, settings: PracticeSettings) -> bool {
        self.send(Command::Practice(settings))
    }

    /// Starts the practice click from the first beat, or starts it again.
    pub fn practice_start(&mut self) -> bool {
        self.send(Command::PracticeStart)
    }

    pub fn practice_stop(&mut self) -> bool {
        self.send(Command::PracticeStop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::LoadedMedia;
    use ld_media::{AudioData, WavFormat, write_wav};

    const RATE: u32 = 48_000;

    /// A song with one long file, and a disk thread that never delivers it.
    fn stalled_disk() -> (Controller, Processor) {
        let path = std::env::temp_dir().join(format!("wren-stalled-{}-{:?}.wav", std::process::id(), std::thread::current().id()));
        write_wav(&path, &AudioData::new(vec![vec![0.5; 480_000]], RATE), WavFormat::Float32).unwrap();
        let media = LoadedMedia::load_with_limit(&path, RATE, false, 0).unwrap();
        std::fs::remove_file(&path).unwrap();
        let mut library = MediaLibrary::new(RATE);
        library.insert(path.clone(), media);
        let mut project = Project::default();
        let track = project.add_track("");
        let media = project.add_media(path, 10.0, 1, RATE);
        project.add_audio_clip(track, media, 0.0).unwrap();

        let (mut controller, processor) = engine(RATE);
        controller.streamer.as_mut().unwrap().stalled = true;
        assert!(controller.update(&project, &library, LiveOptions::default()));
        (controller, processor)
    }

    fn pass(processor: &mut Processor, seconds: f64) -> f32 {
        let mut left = vec![0.0; (seconds * f64::from(RATE)) as usize];
        let mut right = left.clone();
        processor.process(&mut left, &mut right);
        left.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    #[test]
    fn capture_begins_only_when_the_transport_does() {
        let (mut controller, mut processor) = stalled_disk();
        controller.seek(1.0);
        assert!(controller.record());
        assert_eq!(pass(&mut processor, 1.0), 0.0);
        assert!(controller.is_playing(), "it is on its way");
        assert!(!controller.is_capturing());
        assert_eq!(controller.position(), 1.0);
        // The disk never answers, so after two seconds it goes ahead.
        pass(&mut processor, 1.5);
        assert!(controller.is_capturing());
        assert_eq!(controller.shared().capture_start.load(Relaxed), i64::from(RATE));
        assert!(controller.position() > 1.0 && controller.position() < 1.6);
        // What has not been read is silent, and counted.
        assert_eq!(pass(&mut processor, 0.1), 0.0);
        assert!(controller.shared().disk_misses() > 0);
    }

    #[test]
    fn recording_goes_round_the_loop_without_stopping() {
        let mut project = Project::default();
        project.loop_region = Some(ld_core::Region::new(0.5, 1.0));
        project.loop_enabled = true;
        let (mut controller, mut processor) = engine(RATE);
        assert!(controller.update(&project, &MediaLibrary::new(RATE), LiveOptions::default()));
        controller.seek(0.25);
        assert!(controller.record());
        pass(&mut processor, 0.5);
        assert!(controller.is_capturing());
        assert_eq!(controller.shared().capture_start.load(Relaxed), i64::from(RATE) / 4);
        // A quarter of a second to the end of the loop, then half a second round it twice.
        pass(&mut processor, 1.0);
        assert!(controller.is_capturing(), "still recording after jumping back");
        assert!((controller.position() - 0.75).abs() < 1.0e-9, "at {}", controller.position());
    }

    #[test]
    fn stopping_while_waiting_moves_nothing() {
        let (mut controller, mut processor) = stalled_disk();
        assert!(controller.record());
        pass(&mut processor, 0.5);
        assert!(controller.stop());
        pass(&mut processor, 3.0);
        assert!(!controller.is_playing() && !controller.is_capturing());
        assert_eq!(controller.position(), 0.0);
    }
}
