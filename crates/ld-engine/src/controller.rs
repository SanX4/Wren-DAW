//! The UI-thread half of the engine.

use crate::external::{EffectProvider, NoPlugins};
use crate::graph::{CompileContext, FxKey, MeterBank, compile};
use crate::library::MediaLibrary;
use crate::practice::PracticeSettings;
use crate::processor::{Command, Garbage, MAX_RESTART, MidiFeed, MonitorFeed, Processor};
use crate::shared::Shared;
use crate::stream::Streamer;
use ld_core::{FxId, Project, TrackId};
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
    /// Bars of clicks before a recording, or playing with
    /// [`Controller::play_counted_in`], that starts from standing still. The
    /// song and the recording wait for them. 0 is none.
    pub count_in_bars: u32,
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
        self.send_graph(project, library, options, plugins, false)
    }

    /// Like [`Controller::update_with_plugins`], but what is sent takes over
    /// when the playhead next goes back round the loop, so that a new speed
    /// for the loop starts on its first sample. While not playing round a
    /// loop it takes over at once. [`Shared::loop_wraps`] says when it has.
    pub fn update_at_loop(
        &mut self,
        project: &Project,
        library: &MediaLibrary,
        options: LiveOptions,
        plugins: &mut dyn EffectProvider,
    ) -> bool {
        self.send_graph(project, library, options, plugins, true)
    }

    fn send_graph(
        &mut self,
        project: &Project,
        library: &MediaLibrary,
        options: LiveOptions,
        plugins: &mut dyn EffectProvider,
        at_loop: bool,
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
            count_in_bars: options.count_in_bars,
            plugins,
            streamer: self.streamer.as_mut(),
            unavailable: Vec::new(),
        };
        let (graph, live) = compile(project, &mut context);
        self.unavailable = context.unavailable;
        let plan = graph.disk_plan();
        let command = if at_loop { Command::GraphAtLoop(Box::new(graph)) } else { Command::Graph(Box::new(graph)) };
        let sent = self.commands.push(command).is_ok();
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

    /// Plays at once, whatever count-in is set.
    pub fn play(&mut self) -> bool {
        self.send(Command::Play { counted_in: false })
    }

    /// Plays after the count-in, if one is set and nothing plays already.
    pub fn play_counted_in(&mut self) -> bool {
        self.send(Command::Play { counted_in: true })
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

    /// Marks the seconds a punch-in replaces, for the recording that follows,
    /// or clears the mark. Between the two the armed audio tracks do not play
    /// what they had, and the loop is off. The mark is forgotten when playing
    /// stops.
    pub fn set_punch(&mut self, range: Option<(f64, f64)>) -> bool {
        let sample = |seconds: f64| (seconds.max(0.0) * f64::from(self.sample_rate)).round() as i64;
        let range = range.map(|(from, to)| (sample(from), sample(to)));
        self.send(Command::Punch(range))
    }

    /// Has these effects forget what they have heard and start again, all from
    /// the same sample, so that copies of one plugin fed the same sound stay in
    /// step. At most 32 at once.
    pub fn restart_effects(&mut self, effects: &[FxId]) -> bool {
        let mut ids = [FxId::default(); MAX_RESTART];
        let count = effects.len().min(MAX_RESTART);
        ids[..count].copy_from_slice(&effects[..count]);
        self.send(Command::Restart(ids, count))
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

    /// Notes from the MIDI input called `name` in `slot`, below
    /// [`crate::MAX_MIDI_INPUTS`], or none there.
    pub fn set_midi(&mut self, slot: usize, name: &str, feed: Option<MidiFeed>) -> bool {
        let feed = feed.map(|mut f| {
            f.name = name.to_string();
            f
        });
        self.send(Command::Midi(slot, feed))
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

    /// The beat of the count-in being heard, from 1, or `None` when no count-in
    /// is running.
    pub fn counting_in(&self) -> Option<u32> {
        Some(self.shared.count_in_beat.load(Acquire)).filter(|&beat| beat > 0)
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

    /// An empty song at 120 BPM in 4/4, sent with a count-in of `bars`.
    fn counted(bars: u32) -> (Controller, Processor) {
        let (mut controller, processor) = engine(RATE);
        let options = LiveOptions { count_in_bars: bars, ..Default::default() };
        assert!(controller.update(&Project::default(), &MediaLibrary::new(RATE), options));
        (controller, processor)
    }

    /// Runs `frames` frames and returns what came out.
    fn run(processor: &mut Processor, frames: usize) -> Vec<f32> {
        let mut left = vec![0.0; frames];
        let mut right = left.clone();
        processor.process(&mut left, &mut right);
        left
    }

    #[test]
    fn a_count_in_clicks_while_the_song_and_the_recording_wait() {
        let (mut controller, mut processor) = counted(1);
        controller.seek(3.0);
        assert!(controller.record());
        // A bar of 4/4 at 120 BPM is two seconds. After half of it, the second beat.
        let first = run(&mut processor, 24_000);
        assert!(first[..200].iter().any(|s| s.abs() > 0.1), "the first click is on the first sample");
        assert!(controller.is_playing() && !controller.is_capturing());
        assert_eq!(controller.counting_in(), Some(2), "the second beat is heard");
        assert_eq!(controller.position(), 3.0, "the song stands still");
        // The rest of the bar, then a quarter of a second of the recording.
        let rest = run(&mut processor, 72_000 + 12_000);
        assert!(controller.is_capturing());
        assert_eq!(controller.counting_in(), None);
        assert_eq!(controller.shared().capture_start.load(Relaxed), 3 * i64::from(RATE), "it begins where it was asked to");
        assert_eq!(controller.position(), 3.25, "and the song moves on from the last click, to the sample");
        assert!(rest[72_000..].iter().all(|s| *s == 0.0), "no more clicks: the metronome is off");
    }

    #[test]
    fn the_recording_begins_on_the_beat_after_the_last_click() {
        let (mut controller, mut processor) = counted(2);
        assert!(controller.record());
        // Two bars are four seconds; nothing is captured a block before that.
        run(&mut processor, 4 * RATE as usize - 1);
        assert!(!controller.is_capturing());
        run(&mut processor, 1);
        run(&mut processor, 1);
        assert!(controller.is_capturing());
        assert_eq!(controller.position(), 1.0 / f64::from(RATE));
    }

    #[test]
    fn the_count_in_follows_the_tempo_and_the_bar() {
        let mut project = Project::default();
        project.set_tempo(90.0);
        project.time_signature.numerator = 3;
        let (mut controller, mut processor) = engine(RATE);
        let options = LiveOptions { count_in_bars: 1, ..Default::default() };
        assert!(controller.update(&project, &MediaLibrary::new(RATE), options));
        assert!(controller.record());
        // Three beats at 90 BPM take two seconds.
        run(&mut processor, 2 * RATE as usize - 1);
        assert!(!controller.is_capturing());
        run(&mut processor, 2);
        assert!(controller.is_capturing());
    }

    /// 120 BPM for two bars of 4/4 (four seconds), then 60.
    fn slowing() -> Project {
        let mut project = Project::default();
        project.put_tempo_change(8.0, 60.0);
        project
    }

    #[test]
    fn the_count_in_is_at_the_tempo_where_it_starts() {
        let (mut controller, mut processor) = engine(RATE);
        let options = LiveOptions { count_in_bars: 1, ..Default::default() };
        assert!(controller.update(&slowing(), &MediaLibrary::new(RATE), options));
        controller.seek(5.0);
        assert!(controller.record());
        // A bar at 60 BPM is four seconds.
        run(&mut processor, 4 * RATE as usize - 1);
        assert!(!controller.is_capturing());
        run(&mut processor, 2);
        assert!(controller.is_capturing());
    }

    /// Where the clicks of the metronome start, in `seconds` from the start.
    fn clicks(project: &Project, seconds: usize) -> Vec<usize> {
        let (mut controller, mut processor) = engine(RATE);
        let options = LiveOptions { metronome: true, ..Default::default() };
        assert!(controller.update(project, &MediaLibrary::new(RATE), options));
        assert!(controller.play());
        let out = run(&mut processor, seconds * RATE as usize);
        let mut starts = Vec::new();
        let mut quiet = usize::MAX;
        for (i, s) in out.iter().enumerate() {
            if s.abs() > 0.05 {
                if quiet > RATE as usize / 10 {
                    starts.push(i);
                }
                quiet = 0;
            } else {
                quiet = quiet.saturating_add(1);
            }
        }
        starts
    }

    #[test]
    fn the_click_follows_tempo_changes() {
        let half = RATE as usize / 2;
        // Playing fades in, so the first click is heard a few samples late.
        let found = clicks(&slowing(), 7);
        let expected: Vec<usize> = (1..8).map(|b| b * half).chain([8 * half, 10 * half, 12 * half]).collect();
        assert!(found[0] < 100);
        assert_eq!(found[1..], expected);
        let steady = clicks(&Project::default(), 3);
        assert_eq!(steady[1..], (1..6).map(|b| b * half).collect::<Vec<_>>());
    }

    #[test]
    fn the_click_and_the_count_in_follow_the_time_signature_in_force() {
        // A bar of 4/4 (two seconds), then 6/8, whose beats are eighth notes.
        let mut project = Project::default();
        project.put_signature_change(1, ld_core::TimeSignature { numerator: 6, denominator: 8 });
        let quarter = RATE as usize / 4;
        let found = clicks(&project, 4);
        let expected: Vec<usize> = [2, 4, 6].into_iter().chain(8..16).map(|e| e * quarter).collect();
        assert_eq!(found[1..], expected);

        let (mut controller, mut processor) = engine(RATE);
        let options = LiveOptions { count_in_bars: 1, ..Default::default() };
        assert!(controller.update(&project, &MediaLibrary::new(RATE), options));
        controller.seek(2.0);
        assert!(controller.record());
        // Six eighth notes at 120 BPM take a second and a half.
        run(&mut processor, 6 * quarter - 1);
        assert!(!controller.is_capturing());
        assert_eq!(controller.counting_in(), Some(6));
        run(&mut processor, 2);
        assert!(controller.is_capturing());
    }

    #[test]
    fn the_click_speeds_up_with_a_gradual_change() {
        // 60 to 120 over six quarter notes, which take four seconds.
        let mut project = Project::default();
        project.set_tempo(60.0);
        project.put_tempo_change(6.0, 120.0);
        project.set_tempo_gradual(0, true);
        let map = project.tempo_map();
        let found = clicks(&project, 5);
        assert_eq!(found.len(), 8);
        for (beat, at) in found.iter().enumerate().skip(1) {
            let expected = map.seconds_at(beat as f64) * f64::from(RATE);
            assert!((*at as f64 - expected).abs() <= 1.0, "beat {beat}: {at} and {expected}");
        }
    }

    #[test]
    fn nothing_is_counted_in_when_it_is_already_playing_or_when_off() {
        let (mut controller, mut processor) = counted(1);
        assert!(controller.play());
        run(&mut processor, 4_800);
        assert!(controller.record());
        run(&mut processor, 480);
        assert!(controller.is_capturing(), "recording from the middle of playing starts at once");
        assert_eq!(controller.counting_in(), None);

        let (mut controller, mut processor) = counted(0);
        assert!(controller.record());
        run(&mut processor, 480);
        assert!(controller.is_capturing() && controller.counting_in().is_none());
    }

    #[test]
    fn stopping_during_the_count_in_records_nothing_and_goes_quiet() {
        let (mut controller, mut processor) = counted(1);
        controller.seek(2.0);
        assert!(controller.record());
        run(&mut processor, 30_000);
        assert!(controller.counting_in().is_some());
        assert!(controller.stop());
        let after = run(&mut processor, 96_000);
        assert!(!controller.is_playing() && !controller.is_capturing());
        assert_eq!(controller.counting_in(), None);
        assert_eq!(controller.position(), 2.0);
        assert!(after[200..].iter().all(|s| *s == 0.0), "the clicks stop");
    }

    #[test]
    fn plain_playing_has_no_count_in() {
        let (mut controller, mut processor) = counted(2);
        assert!(controller.play());
        run(&mut processor, 480);
        assert_eq!(controller.counting_in(), None);
        assert!(controller.position() > 0.0);
    }

    #[test]
    fn playing_can_be_counted_in_and_starts_where_it_was_asked_to() {
        let (mut controller, mut processor) = counted(1);
        controller.seek(3.0);
        assert!(controller.play_counted_in());
        let first = run(&mut processor, 24_000);
        assert!(first[..200].iter().any(|s| s.abs() > 0.1), "the first click is on the first sample");
        assert_eq!(controller.counting_in(), Some(2));
        assert_eq!(controller.position(), 3.0, "the song stands still");
        run(&mut processor, 72_000 + 12_000);
        assert_eq!(controller.counting_in(), None);
        assert_eq!(controller.position(), 3.25, "and moves on from the last click, to the sample");
        assert!(!controller.is_capturing(), "nothing is recorded");

        // Already playing: there is nothing to count in.
        assert!(controller.play_counted_in());
        run(&mut processor, 480);
        assert_eq!(controller.counting_in(), None);

        // Stopped while counting: quiet, and still where it was.
        controller.stop();
        run(&mut processor, 24_000);
        controller.seek(1.0);
        assert!(controller.play_counted_in());
        run(&mut processor, 12_000);
        controller.stop();
        run(&mut processor, 2_400);
        assert_eq!((controller.counting_in(), controller.position()), (None, 1.0));
        assert!(!controller.is_playing());
    }

    /// An armed track holding ten seconds of steady sound.
    fn steady_armed() -> (Project, MediaLibrary) {
        let path = std::env::temp_dir().join(format!("wren-punch-{}-{:?}.wav", std::process::id(), std::thread::current().id()));
        write_wav(&path, &AudioData::new(vec![vec![0.5; 480_000]], RATE), WavFormat::Float32).unwrap();
        let loaded = LoadedMedia::load_with_limit(&path, RATE, false, usize::MAX).unwrap();
        std::fs::remove_file(&path).unwrap();
        let mut library = MediaLibrary::new(RATE);
        library.insert(path.clone(), loaded);
        let mut project = Project::default();
        let track = project.add_track("");
        let media = project.add_media(path, 10.0, 1, RATE);
        project.add_audio_clip(track, media, 0.0).unwrap();
        project.tracks[0].armed = true;
        (project, library)
    }

    fn quiet(samples: &[f32]) -> bool {
        samples.iter().all(|s| *s == 0.0)
    }

    fn sounding(samples: &[f32]) -> bool {
        samples.iter().all(|s| s.abs() > 0.1)
    }

    #[test]
    fn a_punch_in_silences_the_old_take_only_between_its_marks() {
        let (project, library) = steady_armed();
        let (mut controller, mut processor) = engine(RATE);
        assert!(controller.update(&project, &library, LiveOptions::default()));
        assert!(controller.seek(0.5) && controller.set_punch(Some((1.0, 2.0))) && controller.record());
        // From 0.5 s to 2.5 s of the song.
        let heard = run(&mut processor, 96_000);
        assert!(sounding(&heard[1_000..24_000]), "the run-up is the old take");
        assert!(quiet(&heard[24_480..71_520]), "which is silent inside the mark");
        assert!(sounding(&heard[72_000..]), "and back after it");
        assert!(heard[24_240].abs() > 0.1 && heard[24_240].abs() < heard[23_000].abs(), "it fades rather than clicks");
        assert!(controller.is_capturing(), "capture runs right through: the take is cut afterwards");
    }

    #[test]
    fn a_punch_in_does_not_loop_and_is_forgotten_when_playing_stops() {
        let (mut project, library) = steady_armed();
        project.loop_region = Some(ld_core::Region::new(1.0, 2.0));
        project.loop_enabled = true;
        let (mut controller, mut processor) = engine(RATE);
        assert!(controller.update(&project, &library, LiveOptions::default()));
        assert!(controller.seek(0.0) && controller.set_punch(Some((1.0, 2.0))) && controller.record());
        run(&mut processor, 3 * RATE as usize);
        assert_eq!(controller.position(), 3.0, "it went past the mark instead of round it");
        assert!(controller.stop());
        run(&mut processor, 4_800);
        // Plain playing through the same place hears the take again.
        assert!(controller.seek(1.2) && controller.play());
        let again = run(&mut processor, 4_800);
        assert!(sounding(&again[1_000..]));
    }

    #[test]
    fn a_punch_in_leaves_tracks_that_are_not_armed_alone() {
        let (mut project, library) = steady_armed();
        project.tracks[0].armed = false;
        let (mut controller, mut processor) = engine(RATE);
        assert!(controller.update(&project, &library, LiveOptions::default()));
        assert!(controller.seek(1.0) && controller.set_punch(Some((1.0, 2.0))) && controller.record());
        assert!(sounding(&run(&mut processor, 24_000)[1_000..]));
    }
}
