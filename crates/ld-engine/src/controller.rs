//! The UI-thread half of the engine.

use crate::external::{EffectProvider, NoPlugins};
use crate::graph::{CompileContext, FxKey, MeterBank, compile};
use crate::library::MediaLibrary;
use crate::practice::PracticeSettings;
use crate::processor::{Command, Garbage, MonitorFeed, Processor};
use crate::shared::Shared;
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
}

/// Creates a connected controller and processor.
pub fn engine(sample_rate: u32) -> (Controller, Processor) {
    let (command_tx, command_rx) = RingBuffer::new(QUEUE_LENGTH);
    let (garbage_tx, garbage_rx) = RingBuffer::new(QUEUE_LENGTH);
    let shared = Arc::new(Shared::default());
    let processor = Processor::new(sample_rate, command_rx, garbage_tx, shared.clone());
    let controller = Controller {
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
        let mut context = CompileContext {
            library,
            live_fx: &self.live_fx,
            meters: &mut self.meters,
            metronome: options.metronome,
            plugins,
            unavailable: Vec::new(),
        };
        let (graph, live) = compile(project, &mut context);
        self.unavailable = context.unavailable;
        let sent = self.commands.push(Command::Graph(Box::new(graph))).is_ok();
        if sent {
            self.live_fx = live;
        }
        sent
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

    pub fn stop(&mut self) -> bool {
        self.send(Command::Stop)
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
