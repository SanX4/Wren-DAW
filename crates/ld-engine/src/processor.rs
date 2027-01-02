//! The audio-thread half of the engine. Nothing here allocates or frees.

use crate::beats::Steady;
use crate::calibrate;
use crate::follow::Follower;
use crate::graph::{ClipNode, Delay, Graph, KeyTap, MidiEvent, SendNode, Stereo, Strip, TrackNode};
use crate::practice::{PracticeClick, PracticeSettings};
use crate::shared::Shared;
mod parallel;

use ld_core::{FxId, InputRouting, KeyFrom};
use ld_dsp::Transport;
use ld_dsp::util::smoothing_coefficient;
use ld_media::Samples;
use rtrb::{Consumer, Producer};
use std::sync::Arc;
use std::sync::atomic::Ordering::{Relaxed, Release};

/// Largest block processed in one pass; longer device buffers are split.
pub const MAX_BLOCK: usize = 512;
/// Length of the ramp applied when the transport starts or stops.
const DECLICK_SAMPLES: f32 = 128.0;
/// Longest block while anything follows automation, so that settings change
/// in small enough steps.
const AUTOMATION_BLOCK: usize = 64;
/// Fader moves reach their target with this time constant.
const GAIN_SMOOTHING_SECONDS: f32 = 0.005;
/// Most input channels a monitor feed can carry.
pub const MAX_INPUT_CHANNELS: usize = 64;
/// How much of a long file must be read before the transport starts moving.
const START_SECONDS: f64 = 0.2;
/// The transport starts after this long even if the disk has not caught up.
const LONGEST_WAIT_SECONDS: usize = 2;
/// Messages from a MIDI keyboard taken in one block. More wait for the next.
const LIVE_NOTES: usize = 256;
/// MIDI inputs that can play at once.
pub const MAX_MIDI_INPUTS: usize = 16;
/// The keyboard's pedal and pitch wheel when nobody is touching them.
const PEDAL_UP: [u8; 3] = [0xB0, ld_core::midi::SUSTAIN_PEDAL, 0];
const WHEEL_CENTRE: [u8; 3] = [0xE0, 0, 0x40];
/// Most effects restarted together.
pub(crate) const MAX_RESTART: usize = 32;

pub(crate) enum Command {
    Graph(Box<Graph>),
    /// A graph to take over when the playhead next goes back round the loop,
    /// so a change of the loop's speed lands on its first sample. While not
    /// playing round a loop it takes over at once.
    GraphAtLoop(Box<Graph>),
    /// With the count-in before it, if one is set.
    Play { counted_in: bool },
    /// Play and capture input.
    Record,
    Stop,
    Seek(i64),
    Monitor(Option<MonitorFeed>),
    /// The MIDI input in slot `.0`, or none there.
    Midi(usize, Option<MidiFeed>),
    Practice(PracticeSettings),
    /// Plays the calibration clicks in place of everything else, or stops
    /// doing so.
    Calibrating(bool),
    /// The samples a punch-in replaces, or none: see [`Processor::punch`].
    Punch(Option<(i64, i64)>),
    /// Restarts these effects, all before the same block. The second number
    /// says how many of the places are used.
    Restart([FxId; MAX_RESTART], usize),
    /// Starts the practice click from its first beat.
    PracticeStart,
    PracticeStop,
}

/// The transport has been told to run but waits for the disk.
struct Waiting {
    frames: usize,
    /// Capture is to begin when the wait ends.
    record: bool,
}

/// The clicks that come before a recording started from standing still. The
/// song does not move and nothing is captured until they are done.
struct CountIn {
    /// Frames of it heard so far.
    done: usize,
    total: usize,
    beats: u32,
    /// The beats it clicks, from its start.
    pace: Steady,
}

/// Things the audio thread is done with, returned so the UI thread frees them.
pub(crate) enum Garbage {
    Graph(#[allow(dead_code)] Box<Graph>),
    Monitor(#[allow(dead_code)] Option<MonitorFeed>),
    Midi(#[allow(dead_code)] Option<MidiFeed>),
}

/// Something played on a MIDI keyboard, recorded at the song position it was
/// heard at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordedMidi {
    pub position: i64,
    /// `[0x90, pitch, velocity]` for a note on, `[0x80, pitch, 0]` for a note
    /// off, else a controller or pitch bend message.
    pub message: [u8; 3],
    /// The slot of the input it was played on.
    pub input: u8,
    /// How many times playing had gone back round the loop since recording
    /// began. The pedal and wheel, where they are held, are recorded again at
    /// the start of each time round.
    pub lap: u32,
}

/// Notes from a MIDI keyboard on their way in, and the recording on its way out.
pub struct MidiFeed {
    input: Consumer<[u8; 3]>,
    record: Producer<RecordedMidi>,
    /// The input's name, which tracks choose it by.
    pub(crate) name: String,
    /// Its pedal and pitch wheel, as last moved.
    pedal: [u8; 3],
    wheel: [u8; 3],
}

impl MidiFeed {
    pub fn new(input: Consumer<[u8; 3]>, record: Producer<RecordedMidi>) -> Self {
        Self { input, record, name: String::new(), pedal: PEDAL_UP, wheel: WHEEL_CENTRE }
    }

    /// The pedal and wheel, where they are not at rest.
    fn held(&self) -> [Option<[u8; 3]>; 2] {
        [(self.pedal, PEDAL_UP), (self.wheel, WHEEL_CENTRE)].map(|(now, rest)| (now != rest).then_some(now))
    }
}

/// Live input on its way to the mix, as interleaved frames.
pub struct MonitorFeed {
    pub(crate) ring: Consumer<f32>,
    pub(crate) channels: usize,
    /// Keeps up with an input that has its own clock; `None` with one clock.
    follower: Option<Follower>,
}

impl MonitorFeed {
    pub fn new(ring: Consumer<f32>, channels: usize) -> Self {
        let channels = channels.clamp(1, MAX_INPUT_CHANNELS);
        Self { ring, channels, follower: Some(Follower::new(channels)) }
    }

    /// For an input and output run by one clock, as with an ASIO driver. They
    /// cannot drift apart, so no more than one device buffer is ever left
    /// waiting: anything older would only be heard late.
    pub fn same_clock(mut self) -> Self {
        self.follower = None;
        self
    }
}

pub struct Processor {
    sample_rate: u32,
    graph: Box<Graph>,
    /// Waits for the loop to go round: see [`Command::GraphAtLoop`].
    next_graph: Option<Box<Graph>>,
    commands: Consumer<Command>,
    garbage: Producer<Garbage>,
    shared: Arc<Shared>,
    monitor: Option<MonitorFeed>,
    /// The MIDI inputs, each in its own slot.
    midi: [Option<MidiFeed>; MAX_MIDI_INPUTS],
    /// Notes from the keyboards in the current block, with the slot each came
    /// from.
    live_notes: [(u8, [u8; 3]); LIVE_NOTES],
    live_count: usize,
    /// Times round the loop since recording began: see [`RecordedMidi::lap`].
    lap: u32,
    /// Every note was let go: the instruments are to be told again where the
    /// keyboard's pedal and wheel are.
    resend_live: bool,
    /// Interleaved input for the current block.
    input: Vec<f32>,
    input_frames: usize,

    playing: bool,
    stopping: bool,
    waiting: Option<Waiting>,
    /// Clicks being heard before a recording begins.
    count_in: Option<CountIn>,
    /// The samples a punch-in replaces. Between them the tracks being recorded
    /// do not play what they had, so the player hears only themselves, and the
    /// loop is off. Forgotten when the transport halts.
    punch: Option<(i64, i64)>,
    position: i64,
    /// Transport declick level, 0 to 1.
    ramp: f32,
    envelope: Box<[f32; MAX_BLOCK]>,
    track: Stereo,
    /// A copy of a track's sound on its way somewhere else.
    copy: Stereo,
    mix: Stereo,
    gain_coefficient: f32,
    clip_limit: i64,
    /// The practice metronome, which runs apart from the song.
    practice: PracticeClick,
    /// Where a long file's audio is put before it is mixed.
    from_disk: Stereo,
    /// Rendering offline: long files are read here and now.
    offline: bool,
    /// The output carries only the calibration clicks, and is silent while
    /// stopped: neither the song nor live input is heard, so a cable from
    /// output to input cannot feed back.
    calibrating: bool,
    read_failed: bool,
    /// What an offline render on several threads works with.
    lanes: Option<Box<parallel::Lanes>>,
}

impl Processor {
    pub(crate) fn new(
        sample_rate: u32,
        commands: Consumer<Command>,
        garbage: Producer<Garbage>,
        shared: Arc<Shared>,
    ) -> Self {
        Self {
            sample_rate,
            graph: Box::new(Graph::empty()),
            next_graph: None,
            commands,
            garbage,
            shared,
            monitor: None,
            midi: Default::default(),
            live_notes: [(0, [0; 3]); LIVE_NOTES],
            live_count: 0,
            lap: 0,
            resend_live: false,
            input: vec![0.0; MAX_BLOCK * MAX_INPUT_CHANNELS],
            input_frames: 0,
            playing: false,
            stopping: false,
            waiting: None,
            count_in: None,
            punch: None,
            position: 0,
            ramp: 0.0,
            envelope: Box::new([0.0; MAX_BLOCK]),
            track: Stereo::new(),
            copy: Stereo::new(),
            mix: Stereo::new(),
            gain_coefficient: smoothing_coefficient(GAIN_SMOOTHING_SECONDS, sample_rate as f32),
            clip_limit: i64::MAX,
            practice: PracticeClick::new(sample_rate),
            from_disk: Stereo::new(),
            offline: false,
            calibrating: false,
            read_failed: false,
            lanes: None,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Fills the output buffers. `left` and `right` must be the same length.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.handle_commands();
        // Stopped, or the loop switched off: nothing to wait for.
        if self.next_graph.is_some() && self.active_loop().is_none() {
            self.take_next_graph();
        }
        let total = left.len().min(right.len());
        let mut done = 0;
        while done < total {
            let longest = if self.graph.automated { AUTOMATION_BLOCK } else { MAX_BLOCK };
            let mut frames = (total - done).min(longest);
            if let Some(count) = &self.count_in {
                // Recording starts on the sample after the last click.
                frames = frames.min((count.total - count.done).max(1));
            }
            let loop_samples = self.active_loop();
            if let Some((_, end)) = loop_samples {
                // Split the block so the jump back lands on the exact sample.
                if self.position < end {
                    frames = frames.min((end - self.position) as usize);
                }
            }
            self.wait_for_disk(frames);
            if self.calibrating {
                self.render_calibration(frames);
            } else {
                self.render_block(frames);
            }
            left[done..done + frames].copy_from_slice(&self.mix.left[..frames]);
            right[done..done + frames].copy_from_slice(&self.mix.right[..frames]);
            done += frames;
            if let Some(count) = &mut self.count_in {
                count.done += frames;
                if count.done >= count.total {
                    self.count_in = None;
                }
            }
            if self.rolling() {
                let before = self.position;
                self.position += frames as i64;
                if let Some((start, end)) = loop_samples {
                    if before < end && self.position >= end {
                        self.position = start;
                        self.release_notes();
                        // A graph waiting for this moment plays from its own
                        // loop's start.
                        // Only this thread counts the wraps.
                        let wraps = self.shared.loop_wraps.load(Relaxed) + 1;
                        if self.take_next_graph() {
                            self.position = self.graph.loop_samples.map_or(start, |(from, _)| from);
                            self.shared.loop_switched_at.store(wraps, Relaxed);
                        }
                        // Released after, so that whoever sees this wrap sees the switch.
                        self.shared.loop_wraps.store(wraps, Release);
                        if self.shared.capturing.load(Relaxed) {
                            self.lap += 1;
                            self.shared.capture_laps.store(self.lap, Release);
                            self.record_held();
                        }
                    }
                }
                if self.stopping && self.ramp <= 0.0 {
                    self.playing = false;
                    self.stopping = false;
                    self.punch = None;
                }
            }
        }
        self.publish();
    }

    /// Has the clicks of the count-in go before what is about to start.
    fn begin_count_in(&mut self) {
        if self.graph.count_in_bars > 0 {
            // At the tempo and in the time signature where playing starts.
            let here = self.graph.beats.at(self.position as f64);
            let samples_per_beat = here.samples_per_beat * here.bpm / here.bpm_at(self.position as f64);
            let beats = self.graph.count_in_bars * here.meter.signature.numerator.max(1);
            let total = (f64::from(beats) * samples_per_beat).round().max(1.0) as usize;
            let pace = Steady { sample: 0.0, beat: 0.0, samples_per_beat, quarter: 0.0, faster: 0.0, ..*here };
            self.count_in = Some(CountIn { done: 0, total, beats, pace });
        }
    }

    /// Whether the playhead is moving.
    fn rolling(&self) -> bool {
        self.playing && self.waiting.is_none()
    }

    /// Ends a wait for the disk if enough has been read, or it has been long.
    fn wait_for_disk(&mut self, frames: usize) {
        let Some(waiting) = &mut self.waiting else { return };
        // The count-in is not waiting for the disk.
        if self.count_in.is_some() {
            return;
        }
        waiting.frames += frames;
        let given_up = waiting.frames > LONGEST_WAIT_SECONDS * self.sample_rate as usize;
        let record = waiting.record;
        if given_up || self.disk_ready() {
            self.waiting = None;
            if record {
                self.begin_capture();
            }
        }
    }

    /// Whether the long files heard at the playhead have been read.
    fn disk_ready(&self) -> bool {
        let soon = self.position + (START_SECONDS * f64::from(self.sample_rate)) as i64;
        self.graph.tracks.iter().flat_map(|t| &t.clips).all(|clip| {
            let Some(stream) = &clip.stream else { return true };
            let frames = clip.media.audio.frames();
            clip.readings()
                .filter_map(|reading| reading.frames(self.position, soon, frames))
                .all(|(first, end)| stream.holds(first, end))
        })
    }

    fn begin_capture(&mut self) {
        self.shared.capture_start.store(self.position, Relaxed);
        self.shared.first_input_ns.store(0, Relaxed);
        self.shared.capture_start_ns.store(self.shared.now_ns(), Relaxed);
        self.shared.capturing.store(true, Release);
        self.lap = 0;
        self.shared.capture_laps.store(0, Release);
        self.record_held();
    }

    /// Records a pedal already down, or a wheel already bent, as part of the
    /// take or of the time round the loop that begins now.
    fn record_held(&mut self) {
        let position = (self.position - self.graph.latency as i64).max(0);
        let lap = self.lap;
        for (slot, feed) in self.midi.iter_mut().enumerate() {
            let Some(feed) = feed else { continue };
            for message in feed.held().into_iter().flatten() {
                let _ = feed.record.push(RecordedMidi { position, message, input: slot as u8, lap });
            }
        }
    }

    /// Recording goes on through the jump back, so a take is one continuous
    /// file, which is cut into one take per time round afterwards.
    fn active_loop(&self) -> Option<(i64, i64)> {
        if self.playing && !self.calibrating && self.punch.is_none() { self.graph.loop_samples } else { None }
    }

    fn render_calibration(&mut self, frames: usize) {
        let heard = self.rolling() && !self.stopping;
        // Keys pressed meanwhile must not sound later.
        self.read_live_notes();
        // There is nothing to fade out, here or when the song comes back.
        self.ramp = 0.0;
        for i in 0..frames {
            let value = if heard { calibrate::signal(self.position + i as i64, self.sample_rate) } else { 0.0 };
            self.mix.left[i] = value;
            self.mix.right[i] = value;
        }
    }

    fn publish(&self) {
        self.shared.publish_practice(&self.practice);
        self.shared.position.store(self.position, Relaxed);
        self.shared.plugin_latency.store(self.graph.latency as u64, Relaxed);
        self.shared.playing.store(self.playing && !self.stopping, Release);
        let beat = self.count_in.as_ref().map_or(0, |count| {
            (count.done as f64 / (count.total as f64 / f64::from(count.beats.max(1)))) as u32 + 1
        });
        self.shared.count_in_beat.store(beat, Release);
    }

    fn handle_commands(&mut self) {
        loop {
            // Commands that retire something wait until there is room to hand it back.
            match self.commands.peek() {
                // A new graph may retire one waiting for the loop as well.
                Ok(Command::Graph(_) | Command::GraphAtLoop(_)) if self.garbage.slots() < 2 => break,
                Ok(Command::Monitor(_) | Command::Midi(..)) if self.garbage.is_full() => break,
                Ok(_) => {}
                Err(_) => break,
            }
            let Ok(command) = self.commands.pop() else { break };
            match command {
                Command::Graph(graph) => {
                    // What waited for the loop is older than this.
                    if let Some(waiting) = self.next_graph.take() {
                        self.retire(Garbage::Graph(waiting));
                    }
                    self.use_graph(graph);
                }
                Command::GraphAtLoop(graph) => {
                    if let Some(waiting) = self.next_graph.take() {
                        self.retire(Garbage::Graph(waiting));
                    }
                    if self.active_loop().is_some() {
                        self.next_graph = Some(graph);
                    } else {
                        self.use_graph(graph);
                    }
                }
                Command::Midi(slot, feed) => {
                    if let Some(place) = self.midi.get_mut(slot) {
                        let old = std::mem::replace(place, feed);
                        self.retire(Garbage::Midi(old));
                    } else {
                        self.retire(Garbage::Midi(feed));
                    }
                }
                Command::Monitor(feed) => {
                    let old = std::mem::replace(&mut self.monitor, feed);
                    self.retire(Garbage::Monitor(old));
                }
                Command::Play { counted_in } => {
                    if !self.playing {
                        self.waiting = Some(Waiting { frames: 0, record: false });
                        if counted_in {
                            self.begin_count_in();
                        }
                    }
                    self.start();
                }
                Command::Record => {
                    // While already playing there is nothing to wait for.
                    let wait = !self.playing || self.waiting.is_some();
                    // Only a start from standing still is counted in.
                    let fresh = !self.playing;
                    self.start();
                    if fresh {
                        self.begin_count_in();
                    }
                    if wait {
                        self.waiting = Some(Waiting { frames: 0, record: true });
                    } else {
                        self.begin_capture();
                    }
                }
                Command::Stop => {
                    self.shared.capturing.store(false, Release);
                    self.count_in = None;
                    self.release_notes();
                    if self.waiting.take().is_some() {
                        // Nothing has been heard, so there is nothing to fade.
                        self.playing = false;
                        self.stopping = false;
                        self.punch = None;
                    } else if self.playing {
                        self.stopping = true;
                    }
                }
                Command::Practice(settings) => self.practice.set(settings),
                Command::PracticeStart => self.practice.start(),
                Command::PracticeStop => self.practice.stop(),
                Command::Calibrating(on) => self.calibrating = on,
                Command::Punch(range) => self.punch = range,
                Command::Restart(ids, count) => {
                    let graph = &mut *self.graph;
                    let strips = graph.tracks.iter_mut().map(|t| &mut t.strip).chain(std::iter::once(&mut graph.master));
                    for node in strips.flat_map(|s| &mut s.fx) {
                        if let (true, Some(effect)) = (ids[..count].contains(&node.key.0), &mut node.effect) {
                            effect.restart();
                        }
                    }
                }
                Command::Seek(position) => {
                    self.position = position.max(0);
                    self.ramp = 0.0;
                    self.release_notes();
                    // Audio from the old position must not follow the jump.
                    for track in &mut self.graph.tracks {
                        for delay in track.delays() {
                            delay.clear();
                        }
                    }
                    // A take is not interrupted to wait.
                    if self.playing && !self.stopping && !self.shared.capturing.load(Relaxed) {
                        let record = self.waiting.as_ref().is_some_and(|w| w.record);
                        self.waiting = Some(Waiting { frames: 0, record });
                    }
                }
            }
        }
    }

    /// Ends every note the instruments are playing.
    /// Puts `graph` in place of the one playing, which goes back to be freed.
    fn use_graph(&mut self, mut graph: Box<Graph>) {
        graph.adopt(&mut self.graph);
        std::mem::swap(&mut self.graph, &mut graph);
        self.retire(Garbage::Graph(graph));
        // Notes may have moved, so none must be left hanging.
        if self.playing {
            self.release_notes();
        }
    }

    /// A graph waiting for the loop takes over now, if there is room to hand
    /// the old one back. Returns whether it did.
    fn take_next_graph(&mut self) -> bool {
        if self.next_graph.is_none() || self.garbage.is_full() {
            return false;
        }
        if let Some(graph) = self.next_graph.take() {
            self.use_graph(graph);
        }
        true
    }

    fn release_notes(&mut self) {
        self.resend_live = true;
        let graph = &mut *self.graph;
        for track in &mut graph.tracks {
            track.next_event = i64::MIN;
        }
        for strip in graph.tracks.iter_mut().map(|t| &mut t.strip).chain(std::iter::once(&mut graph.master)) {
            strip.rest.all_off();
            for effect in strip.fx.iter_mut().filter_map(|n| n.effect.as_mut()) {
                effect.notes_off();
            }
        }
    }

    /// Takes the notes played on the keyboard since the last block, and
    /// records them while capturing.
    fn read_live_notes(&mut self) {
        self.live_count = 0;
        let capturing = self.shared.capturing.load(Relaxed);
        // As heard: plugins hold the song back by their delay.
        let heard = self.position - self.graph.latency as i64;
        let lap = self.lap;
        for (slot, feed) in self.midi.iter_mut().enumerate() {
            let Some(feed) = feed else { continue };
            while self.live_count < LIVE_NOTES {
                let Ok(message) = feed.input.pop() else { break };
                self.live_notes[self.live_count] = (slot as u8, message);
                self.live_count += 1;
                match message {
                    [0xB0, ld_core::midi::SUSTAIN_PEDAL, _] => feed.pedal = message,
                    [0xE0, ..] => feed.wheel = message,
                    _ => {}
                }
                if capturing {
                    let _ = feed.record.push(RecordedMidi { position: heard.max(0), message, input: slot as u8, lap });
                }
            }
        }
    }

    fn retire(&mut self, item: Garbage) {
        if let Err(rtrb::PushError::Full(item)) = self.garbage.push(item) {
            // Unreachable, as space was checked. Leaking beats freeing here.
            std::mem::forget(item);
        }
    }

    fn start(&mut self) {
        if !self.playing {
            self.ramp = 0.0;
        }
        self.playing = true;
        self.stopping = false;
    }

    /// Begins playing at `position` with no fade-in, for offline rendering.
    pub(crate) fn start_offline(&mut self, position: i64) {
        self.handle_commands();
        self.position = position;
        self.playing = true;
        self.stopping = false;
        self.waiting = None;
        self.offline = true;
        self.ramp = 1.0;
        // Automated levels start where their lines are, instead of gliding
        // there from the fader.
        let graph = &mut *self.graph;
        for track in &mut graph.tracks {
            automate(&mut track.strip, &mut track.sends, position, 0);
            track.strip.gain = track.strip.target;
            for send in &mut track.sends {
                send.gain = send.target;
            }
        }
        automate(&mut graph.master, &mut [], position, 0);
        graph.master.gain = graph.master.target;
        // A render is exact to the last bit: every effect runs all through it.
        for strip in graph.tracks.iter_mut().map(|t| &mut t.strip).chain(std::iter::once(&mut graph.master)) {
            strip.rest.allowed = false;
            strip.rest.wake();
        }
    }

    /// Whether an offline render could not read a long file.
    pub(crate) fn read_failed(&self) -> bool {
        self.read_failed
    }

    pub(crate) fn graph(&self) -> &Graph {
        &self.graph
    }

    /// Plays no clip audio from `end` onwards, so an offline render can let
    /// effects ring out. Clips are not reshaped: their fades are unaffected.
    pub(crate) fn limit_clips_to(&mut self, end: i64) {
        self.clip_limit = end;
    }

    fn read_input(&mut self, frames: usize) {
        self.input_frames = 0;
        let Some(feed) = &mut self.monitor else {
            self.shared.monitor_queue.store(0, Relaxed);
            return;
        };
        let channels = feed.channels;
        let buffer = (self.shared.buffer_frames() as usize).max(frames);
        if let Some(follower) = &mut feed.follower {
            let out = &mut self.input[..frames * channels];
            if follower.read(&mut feed.ring, out, buffer, self.sample_rate) {
                self.input_frames = frames;
            }
            self.shared.monitor_queue.store(follower.queued() as u32, Relaxed);
            return;
        }
        // One clock: anything older than a buffer would only be heard late.
        self.shared.monitor_queue.store(0, Relaxed);
        let waiting = feed.ring.slots() / channels;
        if waiting > buffer {
            let excess = (waiting - buffer) * channels;
            if let Ok(chunk) = feed.ring.read_chunk(excess) {
                chunk.commit_all();
            }
        }
        let available = (feed.ring.slots() / channels).min(frames);
        let samples = available * channels;
        if feed.ring.pop_entire_slice(&mut self.input[..samples]).is_ok() {
            self.input_frames = available;
        }
    }

    fn render_block(&mut self, frames: usize) {
        self.read_input(frames);
        self.read_live_notes();
        let rolling = self.rolling();
        if rolling {
            let step = if self.stopping { -1.0 } else { 1.0 } / DECLICK_SAMPLES;
            for level in &mut self.envelope[..frames] {
                self.ramp = (self.ramp + step).clamp(0.0, 1.0);
                *level = self.ramp;
            }
        }
        self.mix.left[..frames].fill(0.0);
        self.mix.right[..frames].fill(0.0);

        for bus in &mut self.graph.buses {
            bus.left[..frames].fill(0.0);
            bus.right[..frames].fill(0.0);
        }

        let channels = self.monitor.as_ref().map_or(0, |m| m.channels);
        let coefficient = self.gain_coefficient;
        let transport = self.transport();
        let (mut missed, offline) = (false, self.offline);
        let resend = std::mem::take(&mut self.resend_live);
        let inputs = &self.midi;
        let graph = &mut *self.graph;
        // Standing still, plugins are given a setting only where it is.
        let moving = if rolling { frames } else { 0 };
        // Tracks run in order, so whatever plays into a track is in its bus
        // before the track runs.
        for track in &mut graph.tracks {
            let left = &mut self.track.left[..frames];
            let right = &mut self.track.right[..frames];
            left.fill(0.0);
            right.fill(0.0);
            automate(&mut track.strip, &mut track.sends, self.position, moving);
            if rolling {
                for clip in &track.clips {
                    let envelope = &self.envelope[..frames];
                    let (position, limit) = (self.position, self.clip_limit);
                    let found = add_clip(clip, position, limit, left, right, envelope, &mut self.from_disk, offline);
                    missed |= !found;
                }
                if let (Some(punch), true) = (self.punch, track.records_audio) {
                    let fade = (ld_core::COMP_CROSSFADE * f64::from(self.sample_rate)) as i64;
                    silence_between(punch, fade, self.position, left, right);
                }
            }
            if let Some(routing) = track.monitor {
                add_input(routing, &self.input, channels, self.input_frames, left, right);
            }
            if rolling && !track.events.is_empty() {
                // Notes are held back as much as the track's own clips.
                let start = self.position - track.own_delay.len() as i64;
                play_events(track, start, frames, self.clip_limit);
            }
            if track.midi_monitor {
                let hears = |slot: usize| {
                    track.midi_input.as_deref().is_none_or(|name| inputs[slot].as_ref().is_some_and(|f| f.name == name))
                };
                if resend {
                    for (slot, feed) in inputs.iter().enumerate() {
                        let Some(feed) = feed.as_ref().filter(|_| hears(slot)) else { continue };
                        for message in feed.held().into_iter().flatten() {
                            send_midi(&mut track.strip, 0, message);
                        }
                    }
                }
                for &(slot, message) in &self.live_notes[..self.live_count] {
                    if hears(usize::from(slot)) {
                        send_midi(&mut track.strip, 0, message);
                    }
                }
            }
            track.own_delay.process(left, right);
            if let Some(bus) = track.input {
                let bus = &graph.buses[bus];
                add(left, right, &bus.left[..frames], &bus.right[..frames]);
            }
            // Keys are taken where each asks: before the effects, after
            // them, or after the fader.
            tap_keys(&mut track.keys, &mut graph.buses, KeyFrom::BeforeEffects, left, right, &mut self.copy);
            run_effects(&mut track.strip, &graph.buses, left, right, &transport);
            // Pre-fader sends are taken before the fader.
            tap_keys(&mut track.keys, &mut graph.buses, KeyFrom::AfterEffects, left, right, &mut self.copy);
            for send in track.sends.iter_mut().filter(|s| s.pre_fader) {
                let (to_left, to_right) = destination(&mut graph.buses, &mut self.mix, send.route.bus, frames);
                let gains = Some((&mut send.gain, send.target, coefficient));
                pass_on(left, right, &mut self.copy, &mut send.route.delay, gains, to_left, to_right);
            }
            run_fader(&mut track.strip, left, right, coefficient);
            tap_keys(&mut track.keys, &mut graph.buses, KeyFrom::AfterFader, left, right, &mut self.copy);
            for send in track.sends.iter_mut().filter(|s| !s.pre_fader) {
                let (to_left, to_right) = destination(&mut graph.buses, &mut self.mix, send.route.bus, frames);
                let gains = Some((&mut send.gain, send.target, coefficient));
                pass_on(left, right, &mut self.copy, &mut send.route.delay, gains, to_left, to_right);
            }
            track.output.delay.process(left, right);
            let (to_left, to_right) = destination(&mut graph.buses, &mut self.mix, track.output.bus, frames);
            add(to_left, to_right, left, right);
        }

        if missed {
            if offline {
                self.read_failed = true;
            } else {
                self.shared.disk_misses.fetch_add(1, Relaxed);
            }
        }

        automate(&mut self.graph.master, &mut [], self.position, moving);
        let left = &mut self.mix.left[..frames];
        let right = &mut self.mix.right[..frames];
        run_effects(&mut self.graph.master, &self.graph.buses, left, right, &transport);
        run_fader(&mut self.graph.master, left, right, coefficient);

        // The click comes after the master bus so effects do not colour it. It
        // is held back as much as plugins hold back the mix.
        if rolling && self.graph.metronome {
            let heard = self.position - self.graph.latency as i64;
            let beats = &self.graph.beats;
            add_click(|t| *beats.at(t), self.sample_rate, heard, left, right, &self.envelope[..frames]);
        }
        // The practice click ignores the transport and plugin delay: it is
        // what the player follows, so it goes out as soon as possible.
        self.practice.render(left, right);
        if let Some(count) = &self.count_in {
            // As late as plugins make the song, so that it comes in on the beat.
            let heard = count.done as i64 - self.graph.latency as i64;
            add_click(|_| count.pace, self.sample_rate, heard, left, right, &ALWAYS[..frames]);
        }
    }

    /// What effects are told about the block that starts here.
    fn transport(&self) -> Transport {
        self.transport_at(self.position)
    }

    /// What effects are told about the block that starts at `position`.
    fn transport_at(&self, position: i64) -> Transport {
        let rate = 60.0 * f64::from(self.sample_rate);
        let steady = self.graph.beats.at(position as f64);
        let (quarters, tempo_bpm) = if self.graph.beats.is_constant() {
            (position as f64 * self.graph.tempo_bpm / rate, self.graph.tempo_bpm)
        } else {
            (steady.quarter_of(position as f64, rate), steady.bpm_at(position as f64))
        };
        let (numerator, denominator) = (steady.meter.signature.numerator.max(1), steady.meter.signature.denominator.max(1));
        // Whole bars since the time signature began. A hair before a bar line,
        // from rounding, counts as on it.
        let bar = steady.meter.signature.quarters_per_bar();
        let bars = ((quarters - steady.meter.quarters) / bar + if self.graph.beats.is_constant() { 0.0 } else { 1e-9 }).floor();
        Transport {
            playing: self.rolling() && !self.stopping,
            recording: self.shared.capturing.load(Relaxed),
            tempo_bpm,
            numerator,
            denominator,
            sample: position,
            quarters,
            bar_start_quarters: steady.meter.quarters + bars * bar,
            bar: steady.meter.bar + bars as i64,
        }
    }
}

/// Adds what a clip plays in this block. False if part of a long file could
/// not be had, and was left silent.
#[allow(clippy::too_many_arguments)]
fn add_clip(
    clip: &ClipNode,
    position: i64,
    limit: i64,
    left: &mut [f32],
    right: &mut [f32],
    envelope: &[f32],
    from_disk: &mut Stereo,
    offline: bool,
) -> bool {
    if !clip.quick.is_empty() {
        return add_quick(clip, position, limit, left, right, envelope, from_disk);
    }
    let frames = left.len() as i64;
    // The part of this block the clip covers and the source can supply.
    let first = position.max(clip.start).max(-clip.source_delta);
    let last = (position + frames)
        .min(clip.end)
        .min(limit)
        .min(clip.media.audio.frames() as i64 - clip.source_delta);
    if first >= last {
        return true;
    }
    let count = (last - first) as usize;
    let source = (first + clip.source_delta) as usize;
    let mut found = true;
    let (source_left, source_right) = match &clip.media.audio {
        Samples::Memory(audio) => (&audio.left()[source..][..count], &audio.right()[source..][..count]),
        Samples::Disk(disk) => {
            let (l, r) = (&mut from_disk.left[..count], &mut from_disk.right[..count]);
            if offline {
                // Waiting for the disk costs an export nothing but time.
                found = disk.read(source, l, r).is_ok();
            } else if let Some(stream) = &clip.stream {
                found = stream.read(source, l, r);
            } else {
                l.fill(0.0);
                r.fill(0.0);
                found = false;
            }
            (&*l, &*r)
        }
    };
    for (index, t) in (first..last).enumerate() {
        let out = (t - position) as usize;
        let gain = clip_gain(clip, t, envelope[out]);
        left[out] += source_left[index] * gain;
        right[out] += source_right[index] * gain;
    }
    found
}

/// A clip's level at timeline sample `t`, with its fades.
fn clip_gain(clip: &ClipNode, t: i64, envelope: f32) -> f32 {
    let mut gain = clip.gain * envelope;
    let from_start = t - clip.start;
    if from_start < clip.fade_in {
        gain *= from_start as f32 / clip.fade_in as f32;
    }
    let to_end = clip.end - 1 - t;
    if to_end < clip.fade_out {
        gain *= to_end as f32 / clip.fade_out as f32;
    }
    gain
}

/// Adds a quick version of a clip whose stretched copy is not made yet: the
/// file itself, read faster or slower between its samples. False if part of a
/// long file could not be had, and was left silent.
fn add_quick(
    clip: &ClipNode,
    position: i64,
    limit: i64,
    left: &mut [f32],
    right: &mut [f32],
    envelope: &[f32],
    from_disk: &mut Stereo,
) -> bool {
    let frames = clip.media.audio.frames();
    let last_frame = frames as f64 - 1.0;
    let mut t = position.max(clip.start);
    let last = (position + left.len() as i64).min(clip.end).min(limit);
    let mut found = true;
    while t < last {
        let next = clip.quick.partition_point(|p| p.at <= t).max(1);
        let piece = clip.quick[next - 1];
        let source_at = |t: i64| piece.source + (t - piece.at) as f64 * piece.rate;
        let mut until = clip.quick.get(next).map_or(last, |p| p.at.min(last));
        let (source_left, source_right, base) = match &clip.media.audio {
            Samples::Memory(audio) => (audio.left(), audio.right(), 0),
            Samples::Disk(_) => {
                // As much at a time as there is room for.
                let room = ((MAX_BLOCK - 3) as f64 / piece.rate) as i64;
                until = until.min(t + room.max(1));
                let first = source_at(t).max(0.0) as usize;
                let end = (source_at(until - 1).max(0.0) as usize + 2).min(frames);
                let count = end.saturating_sub(first).min(MAX_BLOCK);
                let (l, r) = (&mut from_disk.left[..count], &mut from_disk.right[..count]);
                match &clip.stream {
                    Some(stream) => found &= stream.read(first, l, r),
                    None => {
                        l.fill(0.0);
                        r.fill(0.0);
                        found = false;
                    }
                }
                (&*l, &*r, first)
            }
        };
        for t in t..until {
            let at = source_at(t);
            if !(0.0..last_frame).contains(&at) {
                continue;
            }
            let (index, part) = (at as usize - base, (at.fract()) as f32);
            let out = (t - position) as usize;
            let gain = clip_gain(clip, t, envelope[out]);
            left[out] += (source_left[index] + (source_left[index + 1] - source_left[index]) * part) * gain;
            right[out] += (source_right[index] + (source_right[index + 1] - source_right[index]) * part) * gain;
        }
        t = until;
    }
    found
}

/// Silences `from..to` in a block that starts at `position`, fading out over the
/// first `fade` samples of it and back in over the last, the same stretches the
/// comp crossfades when the take is placed.
fn silence_between((from, to): (i64, i64), fade: i64, position: i64, left: &mut [f32], right: &mut [f32]) {
    let fade = fade.min((to - from) / 2).max(1);
    for (index, (l, r)) in left.iter_mut().zip(right).enumerate() {
        let t = position + index as i64;
        if t < from || t >= to {
            continue;
        }
        let out = 1.0 - (t - from) as f32 / fade as f32;
        let back = 1.0 - (to - t) as f32 / fade as f32;
        let gain = out.max(back).max(0.0);
        *l *= gain;
        *r *= gain;
    }
}

fn add_input(
    routing: InputRouting,
    input: &[f32],
    channels: usize,
    available: usize,
    left: &mut [f32],
    right: &mut [f32],
) {
    let (a, b) = match routing {
        InputRouting::Mono { channel } => (usize::from(channel), usize::from(channel)),
        InputRouting::Stereo { first_channel } => {
            (usize::from(first_channel), usize::from(first_channel) + 1)
        }
    };
    if a >= channels || b >= channels {
        return;
    }
    for (frame, (l, r)) in left.iter_mut().zip(right).take(available).enumerate() {
        *l += input[frame * channels + a];
        *r += input[frame * channels + b];
    }
}

/// Adds `from` into `to`.
fn add(to_left: &mut [f32], to_right: &mut [f32], from_left: &[f32], from_right: &[f32]) {
    for (t, f) in to_left.iter_mut().zip(from_left) {
        *t += *f;
    }
    for (t, f) in to_right.iter_mut().zip(from_right) {
        *t += *f;
    }
}

/// The bus a route ends in, or the master mix.
fn destination<'a>(buses: &'a mut [Stereo], mix: &'a mut Stereo, bus: Option<usize>, frames: usize) -> (&'a mut [f32], &'a mut [f32]) {
    let to = match bus {
        Some(bus) => &mut buses[bus],
        None => mix,
    };
    (&mut to.left[..frames], &mut to.right[..frames])
}

/// Adds a track's sound to the keys taken at `from`.
fn tap_keys(keys: &mut [KeyTap], buses: &mut [Stereo], from: KeyFrom, left: &[f32], right: &[f32], copy: &mut Stereo) {
    let frames = left.len();
    for key in keys.iter_mut().filter(|k| k.from == from) {
        let bus = &mut buses[key.bus];
        pass_on(left, right, copy, &mut key.delay, None, &mut bus.left[..frames], &mut bus.right[..frames]);
    }
}

/// Adds a copy of a track's sound into `to`, through `delay` and at a smoothed
/// level if `gains` gives one (current, target, smoothing coefficient).
fn pass_on(
    left: &[f32],
    right: &[f32],
    copy: &mut Stereo,
    delay: &mut Delay,
    gains: Option<(&mut [f32; 2], [f32; 2], f32)>,
    to_left: &mut [f32],
    to_right: &mut [f32],
) {
    let frames = left.len();
    let (copy_left, copy_right) = (&mut copy.left[..frames], &mut copy.right[..frames]);
    copy_left.copy_from_slice(left);
    copy_right.copy_from_slice(right);
    delay.process(copy_left, copy_right);
    if let Some((gain, target, coefficient)) = gains {
        for (channel, samples) in [&mut *copy_left, &mut *copy_right].into_iter().enumerate() {
            smooth(samples, &mut gain[channel], target[channel], coefficient);
        }
    }
    add(to_left, to_right, copy_left, copy_right);
}

/// Multiplies by a gain that glides towards `target`.
fn smooth(samples: &mut [f32], gain: &mut f32, target: f32, coefficient: f32) {
    let mut g = *gain;
    for s in samples {
        if g != target {
            g = target + coefficient * (g - target);
            if (g - target).abs() < 1.0e-5 {
                g = target;
            }
        }
        *s *= g;
    }
    *gain = g;
}

/// Sets what follows automation to its value at `position`, the timeline
/// sample this block starts at. Fader, pan and send levels glide there like
/// any fader move.
fn automate(strip: &mut Strip, sends: &mut [SendNode], position: i64, frames: usize) {
    let Strip { automation, fx, target, .. } = strip;
    let Some(automation) = automation else { return };
    if automation.moves_fader() {
        *target = automation.gains(position);
    }
    for curve in &automation.sends {
        if let Some(send) = sends.get_mut(curve.place) {
            send.target = automation.send_gains(curve, position);
        }
    }
    // Every value is in place before an effect is given them, so its first
    // settings are complete.
    for param in &automation.params {
        let Some(node) = fx.get_mut(param.fx) else { continue };
        let value = param.value(position);
        if node.params[param.param] != value {
            node.params[param.param] = value;
            node.pending = true;
        }
    }
    for plugin in &mut automation.plugins {
        if let Some(node) = fx.get_mut(plugin.fx) {
            plugin.deliver(node, position, frames);
        }
    }
    for node in fx.iter_mut().filter(|n| n.pending) {
        node.pending = false;
        if let Some(effect) = &mut node.effect {
            effect.set_params(&node.params, node.tempo);
        }
    }
}

/// Hands a MIDI message to the effects of a strip that are switched on. Only
/// instruments and plugins do anything with it.
fn send_midi(strip: &mut Strip, offset: usize, message: [u8; 3]) {
    strip.rest.heard(message);
    let [status, first, second] = message;
    for node in strip.fx.iter_mut().filter(|n| !n.bypass) {
        if let Some(effect) = &mut node.effect {
            match status & 0xF0 {
                0x90 => effect.note(offset, first, second),
                0x80 => effect.note(offset, first, 0),
                _ => effect.midi(offset, message),
            }
        }
    }
}

/// Moves the controllers to where they are at `start`, for a song picked up
/// part way through: each to what was last set before it, or to rest. Key
/// pressure belongs to notes, which are not picked up, so it is left out.
fn chase(strip: &mut Strip, events: &[MidiEvent], start: i64) {
    const NUMBERS: usize = ld_core::midi::CONTROL_NUMBERS;
    let mut last: [Option<[u8; 3]>; NUMBERS] = [None; NUMBERS];
    let mut used = [false; NUMBERS];
    for event in events {
        let Some(control) = ld_core::Control::from_message(event.message, 0.0) else { continue };
        if control.number == ld_core::midi::KEY_PRESSURE {
            continue;
        }
        let number = usize::from(control.number);
        used[number] = true;
        if event.at < start {
            last[number] = Some(event.message);
        }
    }
    for (number, (last, used)) in (0..).zip(last.into_iter().zip(used)) {
        let rest = || ld_core::Control::rest(number).map(|value| ld_core::Control { time: 0.0, number, value }.message());
        if let Some(message) = last.or_else(|| used.then(rest).flatten()) {
            send_midi(strip, 0, message);
        }
    }
}

/// Hands what falls in the block starting at `start` to the track's strip.
/// From `limit` on, no new note starts, and those sounding are let go.
fn play_events(track: &mut TrackNode, start: i64, frames: usize, limit: i64) {
    let end = start + frames as i64;
    if track.chases && track.next_event != start {
        chase(&mut track.strip, &track.events, start);
    }
    track.next_event = end;
    let first = track.events.partition_point(|e| e.at < start);
    for event in track.events[first..].iter().take_while(|e| e.at < end) {
        if event.at >= limit && event.message[0] & 0xF0 != 0x80 {
            continue;
        }
        send_midi(&mut track.strip, (event.at - start) as usize, event.message);
    }
    if start < limit && limit <= end {
        track.strip.rest.all_off();
        for effect in track.strip.fx.iter_mut().filter_map(|n| n.effect.as_mut()) {
            effect.notes_off();
        }
    }
}

fn run_effects(strip: &mut Strip, buses: &[Stereo], left: &mut [f32], right: &mut [f32], transport: &Transport) {
    let frames = left.len();
    run_effects_with(strip, |bus| (&buses[bus].left[..frames], &buses[bus].right[..frames]), left, right, transport);
}

/// As [`run_effects`], with `key` giving the sound in a bus for this block.
fn run_effects_with<'a>(
    strip: &mut Strip,
    key: impl Fn(usize) -> (&'a [f32], &'a [f32]),
    left: &mut [f32],
    right: &mut [f32],
    transport: &Transport,
) {
    if strip.rest.allowed {
        if peak(left, right) > SILENT {
            strip.rest.wake();
        } else if strip.rest.asleep {
            return;
        } else {
            strip.rest.quiet += left.len();
        }
    }
    for node in &mut strip.fx {
        if let Some(effect) = &mut node.effect {
            if node.bypass {
                effect.idle_bypassed();
            } else {
                effect.set_transport(transport);
                match node.sidechain {
                    Some(bus) => {
                        let (key_left, key_right) = key(bus);
                        effect.process_keyed(left, right, key_left, key_right);
                    }
                    None => effect.process(left, right),
                }
            }
        }
    }
    // One bad value must not reach the tracks this one plays into.
    for s in left.iter_mut().chain(right.iter_mut()) {
        if !s.is_finite() {
            *s = 0.0;
        }
    }
    let rest = &strip.rest;
    if rest.allowed && rest.quiet > 0 && rest.free() {
        let tail: f64 = strip.fx.iter().filter_map(|n| n.effect.as_ref()).map(|e| e.tail_seconds()).sum();
        let after = ((tail + REST_MARGIN_SECONDS) * f64::from(rest.sample_rate)) as usize;
        if rest.quiet > after && peak(left, right) <= SILENT {
            strip.rest.asleep = true;
        }
    }
}

/// Below this, about -100 dB, a block counts as silent for letting effects rest.
const SILENT: f32 = 1e-5;
/// How much longer than their tails effects keep running after the sound stops.
const REST_MARGIN_SECONDS: f64 = 0.5;

fn peak(left: &[f32], right: &[f32]) -> f32 {
    left.iter().chain(right).fold(0.0, |m, s| m.max(s.abs()))
}

fn run_fader(strip: &mut Strip, left: &mut [f32], right: &mut [f32], coefficient: f32) {
    let mut peak = [0.0_f32; 2];
    for (channel, samples) in [left, right].into_iter().enumerate() {
        smooth(samples, &mut strip.gain[channel], strip.target[channel], coefficient);
        for s in samples.iter_mut() {
            // One bad value must not poison the whole mix.
            if !s.is_finite() {
                *s = 0.0;
            }
            peak[channel] = peak[channel].max(s.abs());
        }
    }
    strip.meter.push(peak[0], peak[1]);
}

/// A level of 1 all through a block.
static ALWAYS: [f32; MAX_BLOCK] = [1.0; MAX_BLOCK];

/// A short decaying tone on every beat, higher on the first beat of a bar. It is
/// a pure function of position, so it stays exact across seeks and loops.
fn add_click(
    beats: impl Fn(f64) -> Steady,
    sample_rate: u32,
    position: i64,
    left: &mut [f32],
    right: &mut [f32],
    envelope: &[f32],
) {
    let rate = sample_rate as f32;
    let length = (rate * 0.03) as i64;
    for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
        let t = position + i as i64;
        if t < 0 {
            continue;
        }
        // The beat whose rounded first sample is at or before `t`.
        // With one tempo these are the sums of `(t + 0.5) / samples_per_beat`.
        let steady = beats(t as f64 + 0.5);
        let beat = steady.beat_of(t as f64 + 0.5).floor();
        let since = t - steady.sample_of(beat).round() as i64;
        if (0..length).contains(&since) {
            let accent = (beat as i64).rem_euclid(i64::from(steady.meter.signature.numerator.max(1))) == 0;
            let frequency = if accent { 1760.0 } else { 1175.0 };
            let x = since as f32 / rate;
            let click = (x * frequency * std::f32::consts::TAU).cos() * (-x / 0.006).exp() * 0.35 * envelope[i];
            *l += click;
            *r += click;
        }
    }
}
