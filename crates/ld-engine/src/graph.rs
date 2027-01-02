//! The compiled form of a project: what the audio thread actually runs.
//! Positions are in samples. Compiling happens on the UI thread.

use crate::external::EffectProvider;
use crate::library::{LoadedMedia, MediaLibrary};
use crate::meter::Meter;
use crate::plugin_auto::PluginCurve;
use crate::processor::MAX_BLOCK;
use crate::stream::{Plan, PlanClip, Reading, Stream, Streamer};
use ld_core::{
    AutoTarget, ClipSource, Envelope, FxId, FxSlot, InputRouting, KeyFrom, MAX_VOLUME_DB, MIN_VOLUME_DB, Project, TrackId, fader_to_db,
    bent, lane_to_pan,
};
use ld_dsp::{Effect, ParamSpec};
use ld_dsp::util::db_to_gain;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(crate) struct ClipNode {
    pub media: Arc<LoadedMedia>,
    /// For a long file while playing live: what of it is in memory. Offline
    /// rendering reads the file itself.
    pub stream: Option<Arc<Stream>>,
    /// First and one-past-last timeline sample.
    pub start: i64,
    pub end: i64,
    /// Added to a timeline sample to get the source sample.
    pub source_delta: i64,
    pub gain: f32,
    pub fade_in: i64,
    pub fade_out: i64,
    /// While playing live, a stretched clip whose copy is still being made
    /// reads the file itself in these pieces, faster or slower, so it is heard
    /// in time at another pitch. Empty for a clip that reads `media` as it is.
    pub quick: Vec<QuickPiece>,
}

/// From timeline sample `at` on, the file is read from sample `source`,
/// `rate` samples of it for each sample of the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct QuickPiece {
    pub at: i64,
    pub source: f64,
    pub rate: f64,
}

impl ClipNode {
    /// What it reads of its file, and when.
    pub fn readings(&self) -> impl Iterator<Item = Reading> + '_ {
        let plain = Reading { start: self.start, end: self.end, source: (self.start + self.source_delta) as f64, rate: 1.0 };
        let quick = self.quick.iter().enumerate().map(|(i, piece)| {
            // The first and last reach to the clip's own ends.
            let start = if i == 0 { self.start } else { piece.at };
            let end = self.quick.get(i + 1).map_or(self.end, |next| next.at);
            Reading { start, end, source: piece.source + (start - piece.at) as f64 * piece.rate, rate: piece.rate }
        });
        self.quick.is_empty().then_some(plain).into_iter().chain(quick)
    }
}

/// The pieces a quick version of `clip` is read in: one at its speed, and one
/// more from each stretch marker it plays.
fn quick_pieces(clip: &ld_core::Clip, rate: f64, to_samples: impl Fn(f64) -> i64) -> Vec<QuickPiece> {
    let (from, to) = (clip.offset, clip.offset + clip.source_length());
    clip.speed_pieces(from, to)
        .into_iter()
        .map(|(source, speed)| {
            let at = to_samples(clip.timeline_time(source));
            QuickPiece { at, source: clip.source_time(at as f64 / rate) * rate, rate: speed }
        })
        .collect()
}

/// Identifies a running effect instance across graph changes: the slot, and
/// which instance is in it.
pub(crate) type FxKey = (FxId, u64);

/// Set in the second half of a plugin's key. Without it, that half is a
/// built-in effect's place in [`ld_dsp::EFFECTS`].
const PLUGIN_KEY: u64 = 1 << 63;
/// The part of a built-in effect's key that is its place in [`ld_dsp::EFFECTS`];
/// a sampler's sound is told apart in the bits above.
const EFFECT_INDEX: u64 = 0xFFFF;

/// Longest plugin delay the engine will make up for, in seconds.
const MAX_LATENCY_SECONDS: usize = 5;

pub(crate) struct FxNode {
    pub key: FxKey,
    pub bypass: bool,
    pub params: Vec<f32>,
    pub tempo: f64,
    /// `None` means "keep the instance the audio thread already has".
    pub effect: Option<Box<dyn Effect>>,
    /// Samples by which this effect delays audio. Built-in effects add none.
    pub latency: usize,
    /// The bus its key (sidechain) signal arrives in.
    pub sidechain: Option<usize>,
    /// Some of its settings follow automation, which gives them to the effect
    /// on the audio thread.
    pub automated: bool,
    /// The effect has yet to be given its settings.
    pub pending: bool,
    /// A plugin's settings by id, in its order; empty for built-in effects.
    pub settings: Vec<&'static str>,
}

/// An envelope in samples, ready for the audio thread.
pub(crate) struct Curve {
    /// Each point's sample, height and the bend of the line after it.
    points: Vec<(i64, f32, f32)>,
    /// A switch or a list: each point holds until the next.
    steps: bool,
}

impl Curve {
    fn new(envelope: &Envelope, rate: f64, steps: bool) -> Self {
        let points = envelope.points.iter().map(|p| ((p.time * rate).round() as i64, p.value, p.bend)).collect();
        Curve { points, steps: steps || envelope.steps }
    }

    /// The height in the lane at `sample`, as [`Envelope::value_at`] gives it.
    pub fn at(&self, sample: i64) -> f32 {
        let after = self.points.partition_point(|p| p.0 <= sample);
        match (after.checked_sub(1).map(|i| self.points[i]), self.points.get(after)) {
            (Some(a), _) if self.steps => a.1,
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * bent(((sample - a.0) as f64 / (b.0 - a.0) as f64) as f32, a.2),
            (Some(a), None) => a.1,
            (None, Some(b)) => b.1,
            (None, None) => 0.0,
        }
    }
}

/// One automated setting of a built-in effect.
pub(crate) struct ParamCurve {
    /// The effect's place in its strip, and the setting's place in the effect.
    pub fx: usize,
    pub param: usize,
    pub spec: &'static ParamSpec,
    pub curve: Curve,
    /// Samples between a timeline position and the sound the effect is given
    /// for it, because of plugin delay.
    pub lag: i64,
}

impl ParamCurve {
    /// The setting at `sample` on the timeline. A switch or a list takes a
    /// whole step.
    pub fn value(&self, sample: i64) -> f32 {
        let value = self.spec.denormalize(self.curve.at(sample - self.lag));
        if self.spec.continuous() { value } else { value.round() }
    }
}

/// Whether a track is heard, which mute and solo lanes change on the way.
pub(crate) enum Heard {
    Always(bool),
    /// On while the curve is high.
    Changing(Curve),
}

impl Heard {
    /// Whether track `id` is heard, from what [`Project::audible_changes`] gives.
    fn of(id: TrackId, changes: &[(f64, HashSet<TrackId>)], rate: f64) -> Self {
        let mut points: Vec<(i64, f32, f32)> = Vec::new();
        for (time, heard) in changes {
            let on = if heard.contains(&id) { 1.0 } else { 0.0 };
            if points.last().is_none_or(|p| p.1 != on) {
                points.push(((time * rate).round() as i64, on, 0.0));
            }
        }
        match points[..] {
            [] => Heard::Always(true),
            [(_, on, _)] => Heard::Always(on > 0.5),
            _ => Heard::Changing(Curve { points, steps: true }),
        }
    }

    fn at(&self, sample: i64) -> bool {
        match self {
            Heard::Always(on) => *on,
            Heard::Changing(curve) => curve.at(sample) > 0.5,
        }
    }
}

/// What of a send follows automation, and its own level and pan.
pub(crate) struct SendCurve {
    /// The send's place on its track.
    pub place: usize,
    level: Option<Curve>,
    pan: Option<Curve>,
    level_db: f32,
    pan_knob: f32,
}

/// What of a strip follows automation.
pub(crate) struct Automation {
    pub volume: Option<Curve>,
    pub pan: Option<Curve>,
    /// The fader and pan knob, which the envelopes are added to.
    pub fader_db: f32,
    pub pan_knob: f32,
    /// Whether the track is heard: not muted, and soloed if others are.
    pub heard: Heard,
    /// Samples between a timeline position and the sound at the fader.
    pub fader_lag: i64,
    pub sends: Vec<SendCurve>,
    pub params: Vec<ParamCurve>,
    pub plugins: Vec<PluginCurve>,
}

impl Automation {
    /// Fader and pan as per-channel gains at `sample` on the timeline.
    pub fn gains(&self, sample: i64) -> [f32; 2] {
        self.gains_of((&self.volume, self.fader_db), (&self.pan, self.pan_knob), sample)
    }

    /// A send's per-channel gains at `sample`.
    pub fn send_gains(&self, send: &SendCurve, sample: i64) -> [f32; 2] {
        self.gains_of((&send.level, send.level_db), (&send.pan, send.pan_knob), sample)
    }

    /// Whether the fader or the pan is not the same all through the song.
    pub fn moves_fader(&self) -> bool {
        self.volume.is_some() || self.pan.is_some() || matches!(self.heard, Heard::Changing(_))
    }

    fn gains_of(&self, level: (&Option<Curve>, f32), pan: (&Option<Curve>, f32), sample: i64) -> [f32; 2] {
        let at = sample - self.fader_lag;
        if !self.heard.at(at) {
            return [0.0; 2];
        }
        let gain = automated_gain(level.0.as_ref().map(|c| c.at(at)), level.1);
        let knob = pan.1;
        pan_gains(gain, pan.0.as_ref().map_or(knob, |c| (lane_to_pan(c.at(at)) + knob).clamp(-1.0, 1.0)))
    }
}

/// The gain of a fader at `fader_db` with a volume envelope at `lane` added.
/// The bottom of the lane, or of the fader, is silence.
fn automated_gain(lane: Option<f32>, fader_db: f32) -> f32 {
    match lane {
        None => fader_gain(fader_db),
        Some(v) if v <= 0.0 || fader_db <= MIN_VOLUME_DB => 0.0,
        Some(v) => fader_gain((fader_to_db(v) + fader_db).clamp(MIN_VOLUME_DB, MAX_VOLUME_DB)),
    }
}

/// A delay line, which holds back sound that would otherwise arrive earlier
/// than sound that went through plugins with more delay.
#[derive(Default)]
pub(crate) struct Delay {
    /// Left and right pairs, as many as the delay is long.
    held: Vec<[f32; 2]>,
    next: usize,
}

impl Delay {
    fn new(samples: usize) -> Self {
        Delay { held: vec![[0.0; 2]; samples], next: 0 }
    }

    pub(crate) fn len(&self) -> usize {
        self.held.len()
    }

    pub fn clear(&mut self) {
        self.held.fill([0.0; 2]);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.held.is_empty() {
            return;
        }
        for (l, r) in left.iter_mut().zip(right) {
            let [held_left, held_right] = std::mem::replace(&mut self.held[self.next], [*l, *r]);
            *l = held_left;
            *r = held_right;
            self.next = (self.next + 1) % self.held.len();
        }
    }

    /// Keeps the audio held in `old` if it is as long, so none is lost.
    fn take_over(&mut self, old: &mut Delay) {
        if self.len() == old.len() {
            std::mem::swap(self, old);
        }
    }
}

/// One block of stereo audio, allocated when the graph is compiled.
pub(crate) struct Stereo {
    pub left: Box<[f32; MAX_BLOCK]>,
    pub right: Box<[f32; MAX_BLOCK]>,
}

impl Stereo {
    pub fn new() -> Self {
        Self { left: Box::new([0.0; MAX_BLOCK]), right: Box::new([0.0; MAX_BLOCK]) }
    }
}

/// An effect chain, fader and meter: the part tracks and the master share.
pub(crate) struct Strip {
    pub fx: Vec<FxNode>,
    /// Fader and pan as per-channel gains.
    pub target: [f32; 2],
    /// Where the smoothed gain currently is.
    pub gain: [f32; 2],
    pub meter: Arc<Meter>,
    pub automation: Option<Box<Automation>>,
    pub rest: Rest,
}

/// Lets a strip's effects stop running while nothing reaches them: once no
/// sound and no MIDI has come in for longer than their tails, and what comes
/// out is silent. Sound or MIDI wakes them on the same sample. Only built-in
/// effects rest, which make nothing out of silence; plugins always run, and so
/// do effects that follow another track's sound. An offline render never rests.
pub(crate) struct Rest {
    pub allowed: bool,
    pub sample_rate: f32,
    /// Samples since anything last came in.
    pub quiet: usize,
    pub asleep: bool,
    /// Keys down, one bit for each note number, and the sustain pedal: while
    /// either holds a note, it may sound after a silent stretch.
    pub held: u128,
    pub pedal: bool,
}

impl Rest {
    pub fn new(fx: &[FxNode], sample_rate: u32) -> Self {
        Rest {
            allowed: fx.iter().all(|f| f.key.1 & PLUGIN_KEY == 0 && f.sidechain.is_none()),
            sample_rate: sample_rate as f32,
            quiet: 0,
            asleep: false,
            held: 0,
            pedal: false,
        }
    }

    pub fn wake(&mut self) {
        self.quiet = 0;
        self.asleep = false;
    }

    /// Wakes the strip, and keeps count of the keys and the pedal.
    pub fn heard(&mut self, [status, first, second]: [u8; 3]) {
        self.wake();
        let key = 1_u128 << (first & 0x7F);
        match status & 0xF0 {
            0x90 if second > 0 => self.held |= key,
            0x80 | 0x90 => self.held &= !key,
            0xB0 if first == 64 => self.pedal = second >= 64,
            _ => {}
        }
    }

    /// Every note has been let go.
    pub fn all_off(&mut self) {
        self.held = 0;
        self.pedal = false;
    }

    /// Whether nothing keeps a note sounding.
    pub fn free(&self) -> bool {
        self.held == 0 && !self.pedal
    }
}

impl Strip {
    /// Samples by which the chain delays audio.
    fn latency(&self) -> usize {
        self.fx.iter().filter(|f| !f.bypass).map(|f| f.latency).sum()
    }

    /// Samples by which the effects before `index` delay audio.
    fn latency_before(&self, index: usize) -> usize {
        self.fx[..index].iter().filter(|f| !f.bypass).map(|f| f.latency).sum()
    }
}

/// A connection from one track into another track's bus or the master.
pub(crate) struct Route {
    /// The receiving track, which also identifies the route across graph
    /// changes. `None` is the master.
    pub to: Option<TrackId>,
    /// Where the receiving track collects its input. `None` is the master mix.
    pub bus: Option<usize>,
    /// Lines the sound up with the rest of what the receiver gets.
    pub delay: Delay,
}

pub(crate) struct SendNode {
    pub route: Route,
    pub pre_fader: bool,
    /// Level as per-channel gains, and where the smoothed gain is.
    pub target: [f32; 2],
    pub gain: [f32; 2],
}

/// A track's sound on its way to drive an effect.
pub(crate) struct KeyTap {
    pub fx: FxId,
    pub bus: usize,
    pub delay: Delay,
    /// Where on its track it is taken.
    pub from: KeyFrom,
}

/// A note starting or ending, or the pedal, pitch wheel or a controller
/// moving, on the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MidiEvent {
    pub at: i64,
    /// As a MIDI message on channel 1.
    pub message: [u8; 3],
}

pub(crate) struct TrackNode {
    pub id: TrackId,
    pub clips: Vec<ClipNode>,
    /// What the track's MIDI items play, in order of time.
    pub events: Vec<MidiEvent>,
    /// Whether `events` move the pedal, the pitch wheel or a controller, which
    /// playing from the middle of the song has to find as they are there.
    pub chases: bool,
    /// Where the next block of `events` starts if the song goes on unbroken.
    pub next_event: i64,
    pub monitor: Option<InputRouting>,
    /// Armed to record audio: a punch-in silences its clips between its marks.
    pub records_audio: bool,
    /// Armed with an instrument: notes played on a MIDI keyboard are heard.
    pub midi_monitor: bool,
    /// The MIDI input it hears, by name; `None` is every input.
    pub midi_input: Option<String>,
    /// Where other tracks' sound for this one collects.
    pub input: Option<usize>,
    /// Holds back the track's own clips to meet what arrives at its input.
    pub own_delay: Delay,
    pub strip: Strip,
    pub output: Route,
    pub sends: Vec<SendNode>,
    pub keys: Vec<KeyTap>,
}

impl TrackNode {
    pub fn delays(&mut self) -> impl Iterator<Item = &mut Delay> {
        std::iter::once(&mut self.own_delay)
            .chain(std::iter::once(&mut self.output.delay))
            .chain(self.sends.iter_mut().map(|s| &mut s.route.delay))
            .chain(self.keys.iter_mut().map(|k| &mut k.delay))
    }
}

pub(crate) struct Graph {
    /// In the order they must run: every track after the ones it hears.
    pub tracks: Vec<TrackNode>,
    pub master: Strip,
    /// Inputs of tracks that others play into, and effects' key signals.
    pub buses: Vec<Stereo>,
    pub loop_samples: Option<(i64, i64)>,
    /// Where the beats fall, through the tempo changes.
    pub beats: crate::beats::Beats,
    pub tempo_bpm: f64,
    /// Samples between a timeline position being mixed and its sound leaving
    /// the mix, caused by plugins.
    pub latency: usize,
    pub metronome: bool,
    /// See [`crate::LiveOptions::count_in_bars`].
    pub count_in_bars: u32,
    /// Some setting follows automation, so blocks are kept short.
    pub automated: bool,
    /// False only for the placeholder a new processor starts with.
    compiled: bool,
}

impl Graph {
    /// Where the long files are heard, for the disk thread.
    pub fn disk_plan(&self) -> Plan {
        let clips = self
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter_map(|c| c.stream.as_ref().map(|stream| (stream, c)))
            .flat_map(|(stream, c)| c.readings().map(|reading| PlanClip { stream: stream.clone(), reading }))
            .collect();
        Plan { clips, loop_samples: self.loop_samples }
    }

    pub fn empty() -> Self {
        Graph {
            compiled: false,
            tracks: Vec::new(),
            master: Strip {
                fx: Vec::new(),
                target: [1.0; 2],
                gain: [1.0; 2],
                meter: Arc::default(),
                automation: None,
                rest: Rest::new(&[], 48_000),
            },
            buses: Vec::new(),
            loop_samples: None,
            beats: crate::beats::Beats::constant(24_000.0, 120.0, ld_core::TimeSignature::default()),
            tempo_bpm: 120.0,
            latency: 0,
            metronome: false,
            count_in_bars: 0,
            automated: false,
        }
    }

    /// How long the effects keep sounding after the last clip, in seconds:
    /// the longest sum of tails on any way to the master.
    pub fn tail_seconds(&self) -> f64 {
        fn chain(strip: &Strip) -> f64 {
            strip
                .fx
                .iter()
                .filter(|f| !f.bypass)
                .filter_map(|f| f.effect.as_ref())
                .map(|e| e.tail_seconds())
                .sum()
        }
        let index: HashMap<TrackId, usize> = self.tracks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        let mut arriving = vec![0.0_f64; self.tracks.len()];
        let mut master = 0.0_f64;
        for (i, track) in self.tracks.iter().enumerate() {
            let leaving = arriving[i] + chain(&track.strip);
            let routes = std::iter::once(&track.output).chain(track.sends.iter().map(|s| &s.route));
            for route in routes {
                match route.to.and_then(|to| index.get(&to)) {
                    Some(&j) => arriving[j] = arriving[j].max(leaving),
                    None if route.to.is_none() => master = master.max(leaving),
                    None => {}
                }
            }
        }
        master + chain(&self.master)
    }

    /// Takes over effect instances, fader positions and the audio held in
    /// delay lines from the graph being replaced. Runs on the audio thread: it
    /// only moves values.
    pub fn adopt(&mut self, old: &mut Graph) {
        for track in &mut self.tracks {
            if let Some(previous) = old.tracks.iter_mut().find(|t| t.id == track.id) {
                track.strip.gain = previous.strip.gain;
                track.own_delay.take_over(&mut previous.own_delay);
                if track.output.to == previous.output.to {
                    track.output.delay.take_over(&mut previous.output.delay);
                }
                for send in &mut track.sends {
                    if let Some(before) = previous.sends.iter_mut().find(|s| s.route.to == send.route.to) {
                        send.gain = before.gain;
                        send.route.delay.take_over(&mut before.route.delay);
                    }
                }
                for key in &mut track.keys {
                    if let Some(before) = previous.keys.iter_mut().find(|k| k.fx == key.fx) {
                        key.delay.take_over(&mut before.delay);
                    }
                }
            }
        }
        // The first graph starts at its own fader position instead of gliding
        // there from the placeholder's.
        if old.compiled {
            self.master.gain = old.master.gain;
        }

        let strips = self.tracks.iter_mut().map(|t| &mut t.strip).chain(std::iter::once(&mut self.master));
        for strip in strips {
            for node in &mut strip.fx {
                if node.effect.is_none() {
                    node.effect = take_effect(old, node.key);
                    // An automated effect is given its settings with the
                    // automation's values, before it next runs.
                    if let (Some(effect), false) = (&mut node.effect, node.automated) {
                        effect.set_params(&node.params, node.tempo);
                    }
                }
            }
        }
    }
}

fn take_effect(graph: &mut Graph, key: FxKey) -> Option<Box<dyn Effect>> {
    graph
        .tracks
        .iter_mut()
        .map(|t| &mut t.strip)
        .chain(std::iter::once(&mut graph.master))
        .flat_map(|s| s.fx.iter_mut())
        .find(|f| f.key == key && f.effect.is_some())
        .and_then(|f| f.effect.take())
}

/// One meter per strip, kept across graph changes so the UI can hold on to them.
#[derive(Default)]
pub(crate) struct MeterBank(HashMap<Option<TrackId>, Arc<Meter>>);

impl MeterBank {
    pub fn get(&mut self, strip: Option<TrackId>) -> Arc<Meter> {
        self.0.entry(strip).or_default().clone()
    }

    pub fn existing(&self, strip: Option<TrackId>) -> Option<&Arc<Meter>> {
        self.0.get(&strip)
    }
}

pub(crate) struct CompileContext<'a> {
    pub library: &'a MediaLibrary,
    /// Effects the audio thread already runs and must not be recreated.
    pub live_fx: &'a HashSet<FxKey>,
    pub meters: &'a mut MeterBank,
    pub metronome: bool,
    pub count_in_bars: u32,
    pub plugins: &'a mut dyn EffectProvider,
    /// `None` when rendering offline, which needs nothing read ahead.
    pub streamer: Option<&'a mut Streamer>,
    /// Filled with the names of plugins that are switched on but unavailable.
    pub unavailable: Vec<String>,
}

fn fader_gain(volume_db: f32) -> f32 {
    if volume_db <= MIN_VOLUME_DB { 0.0 } else { db_to_gain(volume_db) }
}

/// A balance law: centre is unity on both sides, panning turns one side down.
fn pan_gains(gain: f32, pan: f32) -> [f32; 2] {
    [gain * (1.0 - pan.max(0.0)), gain * (1.0 + pan.min(0.0))]
}

/// A sampler's sound, as the library holds it.
struct Held(Arc<LoadedMedia>);

impl ld_dsp::SampleSource for Held {
    fn left(&self) -> &[f32] {
        match &self.0.audio {
            ld_media::Samples::Memory(audio) => audio.left(),
            ld_media::Samples::Disk(_) => &[],
        }
    }

    fn right(&self) -> &[f32] {
        match &self.0.audio {
            ld_media::Samples::Memory(audio) => audio.right(),
            ld_media::Samples::Disk(_) => &[],
        }
    }
}

/// A sampler's files that are in memory, with the keys and velocities that
/// play each, and a number that changes whenever any of that does.
struct SamplerSounds {
    zones: Vec<ld_dsp::Zone>,
    token: u64,
}

/// The sounds a sampler in `slot` plays: its zones, or its one file on every
/// key. Files that are not in memory are left out.
fn sampler_sounds(slot: &FxSlot, media: &[ld_core::Media], library: &MediaLibrary, sample_rate: u32) -> Option<SamplerSounds> {
    use std::hash::{Hash, Hasher};
    let loaded = |id: ld_core::MediaId| {
        let path = &media.iter().find(|m| m.id == id)?.path;
        library.get(path).filter(|loaded| matches!(loaded.audio, ld_media::Samples::Memory(_))).cloned()
    };
    // The one file plays on every key, from the sampler's Root note.
    let whole = slot.zones.is_empty().then_some(slot.sample).flatten().map(|id| (id, None, (0, 127), (0, 127), None));
    let rate = f64::from(sample_rate);
    let zones = slot.zones.iter().map(|z| (z.media, Some(z.root), z.keys, z.velocities, z.looped.map(|[a, b]| (a * rate, b * rate))));
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut made = Vec::new();
    for (id, root, keys, velocities, looped) in whole.into_iter().chain(zones) {
        let Some(sound) = loaded(id) else { continue };
        (Arc::as_ptr(&sound) as usize, root, keys, velocities).hash(&mut hasher);
        looped.map(|(a, b): (f64, f64)| (a.to_bits(), b.to_bits())).hash(&mut hasher);
        made.push(ld_dsp::Zone { sound: Arc::new(Held(sound)), root, keys, velocities, looped });
    }
    (!made.is_empty()).then(|| SamplerSounds { zones: made, token: hasher.finish() })
}

fn built_in(
    slot: &FxSlot,
    tempo: f64,
    live_fx: &HashSet<FxKey>,
    sample_rate: u32,
    automated: bool,
    sounds: Option<SamplerSounds>,
) -> Option<FxNode> {
    let index = ld_dsp::EFFECTS.iter().position(|e| e.kind == slot.kind)?;
    let spec = &ld_dsp::EFFECTS[index];
    // A sampler given other sounds, or other keys for them, is another
    // instance, made with them.
    let token = sounds.as_ref().map_or(0, |s| (s.token & ((1 << 46) - 1)).max(1) << 16);
    let key = (slot.id, index as u64 | token);
    let params = spec.resolve_params(&slot.params);
    let effect = (!live_fx.contains(&key)).then(|| {
        let mut effect = spec.instantiate(sample_rate);
        if let Some(sounds) = sounds {
            effect.set_zones(sounds.zones);
        }
        // The first settings an effect is given take effect at once, so an
        // automated one waits for the automation's.
        if !automated {
            effect.set_params(&params, tempo);
        }
        effect
    });
    Some(FxNode {
        key,
        bypass: slot.bypass,
        params,
        tempo,
        effect,
        latency: 0,
        sidechain: None,
        automated,
        pending: automated,
        settings: Vec::new(),
    })
}

fn plugin(slot: &FxSlot, tempo: f64, context: &mut CompileContext<'_>, sample_rate: u32) -> Option<FxNode> {
    let live_fx = context.live_fx;
    let running = |instance| live_fx.contains(&(slot.id, PLUGIN_KEY | instance));
    let Some(supplied) = context.plugins.supply(slot, sample_rate, &running) else {
        if !slot.bypass {
            context.unavailable.push(slot.name.clone().unwrap_or_else(|| slot.kind.clone()));
        }
        return None;
    };
    let settings = context.plugins.settings(slot);
    Some(FxNode {
        key: (slot.id, PLUGIN_KEY | supplied.instance),
        bypass: slot.bypass,
        params: Vec::new(),
        tempo,
        effect: supplied.effect,
        latency: supplied.latency.min(sample_rate as usize * MAX_LATENCY_SECONDS),
        sidechain: None,
        automated: false,
        pending: false,
        settings,
    })
}

fn compile_chain(
    slots: &[FxSlot],
    media: &[ld_core::Media],
    automation: &[Envelope],
    tempo: f64,
    context: &mut CompileContext<'_>,
    sample_rate: u32,
    live: &mut HashSet<FxKey>,
) -> Vec<FxNode> {
    slots
        .iter()
        .filter_map(|slot| {
            // Unavailable plugins, and effects this build does not know, are
            // passed over.
            let node = if Project::is_plugin_kind(&slot.kind) {
                plugin(slot, tempo, context, sample_rate)?
            } else {
                let automated = automation.iter().any(|e| matches!(&e.target, AutoTarget::Param { fx, .. } if *fx == slot.id));
                let sounds = sampler_sounds(slot, media, context.library, sample_rate);
                built_in(slot, tempo, context.live_fx, sample_rate, automated, sounds)?
            };
            live.insert(node.key);
            Some(node)
        })
        .collect()
}

/// What of a strip follows automation, if anything. Lags are filled in once
/// plugin delay is known.
fn compile_automation(
    envelopes: &[Envelope],
    fx: &[FxNode],
    all_sends: &[(Option<TrackId>, f32, f32)],
    knobs: (f32, f32),
    heard: Heard,
    rate: f64,
) -> Option<Box<Automation>> {
    let changing = matches!(heard, Heard::Changing(_));
    if envelopes.is_empty() && !changing {
        return None;
    }
    let mut automation =
        Automation { volume: None, pan: None, fader_db: knobs.0, pan_knob: knobs.1, heard, fader_lag: 0, sends: Vec::new(), params: Vec::new(), plugins: Vec::new() };
    let mut sends: Vec<SendCurve> = all_sends
        .iter()
        .enumerate()
        .map(|(place, &(_, level_db, pan_knob))| SendCurve { place, level: None, pan: None, level_db, pan_knob })
        .collect();
    for envelope in envelopes.iter().filter(|e| !e.points.is_empty()) {
        let curve = |steps| Curve::new(envelope, rate, steps);
        let of_send = |to: &TrackId| all_sends.iter().position(|s| s.0 == Some(*to));
        match &envelope.target {
            AutoTarget::Volume => automation.volume = Some(curve(false)),
            AutoTarget::Pan => automation.pan = Some(curve(false)),
            // In `heard`, with those of every other track.
            AutoTarget::Mute | AutoTarget::Solo => {}
            AutoTarget::Send { target } => {
                if let Some(place) = of_send(target) {
                    sends[place].level = Some(curve(false));
                }
            }
            AutoTarget::SendPan { target } => {
                if let Some(place) = of_send(target) {
                    sends[place].pan = Some(curve(false));
                }
            }
            AutoTarget::Param { fx: id, param } if fx.iter().any(|n| n.key.0 == *id && n.key.1 & PLUGIN_KEY != 0) => {
                let Some(place) = fx.iter().position(|n| n.key.0 == *id) else { continue };
                let Some(setting) = fx[place].settings.iter().position(|s| s == param) else { continue };
                automation.plugins.push(PluginCurve::new(place, setting, curve(false)));
            }
            AutoTarget::Param { fx: id, param } => {
                let Some(place) = fx.iter().position(|n| n.key.0 == *id && n.key.1 & PLUGIN_KEY == 0) else { continue };
                let Some(spec) = ld_dsp::EFFECTS.get((fx[place].key.1 & EFFECT_INDEX) as usize) else { continue };
                let Some(index) = spec.params.iter().position(|p| p.id == param) else { continue };
                let steps = !spec.params[index].continuous();
                automation.params.push(ParamCurve { fx: place, param: index, spec: &spec.params[index], curve: curve(steps), lag: 0 });
            }
        }
    }
    sends.retain(|s| changing || s.level.is_some() || s.pan.is_some());
    automation.sends = sends;
    Some(Box::new(automation))
}

/// The tracks in an order where each comes after every track it hears
/// (through outputs, sends and keys). Ties keep the project's order. A loop,
/// which the model never allows, would leave its tracks in project order.
fn running_order(project: &Project) -> Vec<usize> {
    let index: HashMap<TrackId, usize> = project.tracks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    let fed: Vec<Vec<usize>> =
        project.tracks.iter().map(|t| project.feeds(t.id).iter().filter_map(|f| index.get(f).copied()).collect()).collect();
    let mut waiting_on = vec![0_usize; project.tracks.len()];
    for targets in &fed {
        for &j in targets {
            waiting_on[j] += 1;
        }
    }
    let mut order = Vec::with_capacity(project.tracks.len());
    let mut placed = vec![false; project.tracks.len()];
    while order.len() < project.tracks.len() {
        let next = (0..project.tracks.len())
            .find(|&i| !placed[i] && waiting_on[i] == 0)
            .or_else(|| (0..project.tracks.len()).find(|&i| !placed[i]));
        let Some(i) = next else { break };
        placed[i] = true;
        order.push(i);
        for &j in &fed[i] {
            waiting_on[j] = waiting_on[j].saturating_sub(1);
        }
    }
    order
}

/// Returns the graph and the set of effects that will be live once it runs.
pub(crate) fn compile(project: &Project, context: &mut CompileContext<'_>) -> (Graph, HashSet<FxKey>) {
    let sample_rate = context.library.sample_rate();
    let rate = f64::from(sample_rate);
    let to_samples = |seconds: f64| (seconds * rate).round() as i64;
    let tempo = project.tempo_bpm;
    let audible = project.audible_changes();
    let mut live = HashSet::new();

    let order = running_order(project);
    // Where each track runs, so that routing only ever points forward.
    let mut position: HashMap<TrackId, usize> = HashMap::new();
    for (place, &i) in order.iter().enumerate() {
        position.insert(project.tracks[i].id, place);
    }
    let mut buses = 0_usize;
    let mut new_bus = || {
        buses += 1;
        buses - 1
    };
    let receives = |id: TrackId| {
        project.tracks.iter().any(|t| t.output == Some(id) || t.sends.iter().any(|s| s.target == id))
    };
    let mut input_bus: HashMap<TrackId, usize> = HashMap::new();
    for &i in &order {
        let id = project.tracks[i].id;
        if receives(id) {
            input_bus.insert(id, new_bus());
        }
    }

    let mut tracks: Vec<TrackNode> = Vec::with_capacity(project.tracks.len());
    for (place, &i) in order.iter().enumerate() {
        let track = &project.tracks[i];
        let clips = track
            .clips
            .iter()
            .filter_map(|clip| {
                let ClipSource::Audio { media } = clip.source else { return None };
                let path = &project.media(media)?.path;
                // Missing or still-loading media is silent, and so is media still
                // being stretched unless it can play a quick version.
                let (media, quick) = match context.library.for_clip(path, clip) {
                    Some(media) => (media.clone(), Vec::new()),
                    None if clip.is_stretched() && context.streamer.is_some() => {
                        let original = context.library.get(path)?;
                        (original.clone(), quick_pieces(clip, f64::from(sample_rate), &to_samples))
                    }
                    None => return None,
                };
                let stream = match (&mut context.streamer, media.audio.memory()) {
                    (Some(streamer), None) => Some(streamer.stream(&media)),
                    _ => None,
                };
                let start = to_samples(clip.start);
                Some(ClipNode {
                    media,
                    stream,
                    start,
                    end: to_samples(clip.end()),
                    // Computed from the difference so both halves of a split
                    // read exactly the same source samples.
                    // The stretched copy is `speed` times shorter than the file,
                    // and starts where its `part` does, if it has one.
                    // Stretch markers move where it falls in the copy.
                    source_delta: to_samples(clip.copy_time(clip.copy_from(), clip.offset) - clip.start),
                    gain: fader_gain(clip.gain_db),
                    fade_in: to_samples(clip.fade_in),
                    fade_out: to_samples(clip.fade_out),
                    quick,
                })
            })
            .collect();
        // Lanes take over from here as the song plays.
        let heard = audible[0].1.contains(&track.id);
        let gain = if heard { fader_gain(track.volume_db) } else { 0.0 };
        let target = pan_gains(gain, track.pan);
        let fx = compile_chain(&track.fx, &project.media, &track.automation, tempo, context, sample_rate, &mut live);
        // Routing to a track that runs earlier could only happen through a
        // loop; such a track plays into the master instead.
        let later = |to: TrackId| position.get(&to).is_some_and(|&p| p > place);
        let route = |to: Option<TrackId>| {
            let to = to.filter(|&t| later(t));
            Route { to, bus: to.and_then(|t| input_bus.get(&t).copied()), delay: Delay::default() }
        };
        let sends = track
            .sends
            .iter()
            .filter(|s| later(s.target))
            .map(|s| {
                let level = if heard { fader_gain(s.volume_db) } else { 0.0 };
                let gains = pan_gains(level, s.pan);
                SendNode { route: route(Some(s.target)), pre_fader: s.pre_fader, target: gains, gain: gains }
            })
            .collect::<Vec<SendNode>>();
        let send_levels: Vec<(Option<TrackId>, f32, f32)> = sends
            .iter()
            .map(|s| {
                let send = project.send(track.id, s.route.to.unwrap_or_default());
                (s.route.to, send.map_or(0.0, |s| s.volume_db), send.map_or(0.0, |s| s.pan))
            })
            .collect();
        let automation = compile_automation(&track.automation, &fx, &send_levels, (track.volume_db, track.pan), Heard::of(track.id, &audible, rate), rate);
        tracks.push(TrackNode {
            id: track.id,
            clips,
            events: compile_events(track, &to_samples),
            chases: track.clips.iter().any(|c| c.is_midi() && !c.controls.is_empty()),
            next_event: i64::MIN,
            monitor: (track.armed && track.monitor).then_some(track.input),
            records_audio: track.armed && !track.has_instrument(),
            midi_monitor: track.armed && track.has_instrument(),
            midi_input: track.midi_input.clone(),
            input: input_bus.get(&track.id).copied(),
            own_delay: Delay::default(),
            strip: Strip { rest: Rest::new(&fx, sample_rate), fx, target, gain: target, meter: context.meters.get(Some(track.id)), automation },
            output: route(track.output),
            sends,
            keys: Vec::new(),
        });
    }

    let target = [fader_gain(project.master.volume_db); 2];
    let fx = compile_chain(&project.master.fx, &project.media, &project.master.automation, tempo, context, sample_rate, &mut live);
    let automation = compile_automation(&project.master.automation, &fx, &[], (project.master.volume_db, 0.0), Heard::Always(true), rate);
    let mut master = Strip { rest: Rest::new(&fx, sample_rate), fx, target, gain: target, meter: context.meters.get(None), automation };

    // Key signals: each keyed effect gets a bus, filled by its source track,
    // which always runs before the effect's own track.
    let key_source = |node: &FxNode| project.fx_slot(node.key.0).and_then(|s| s.sidechain);
    let key_from = |node: &FxNode| project.fx_slot(node.key.0).map_or(KeyFrom::AfterEffects, |s| s.key.from);
    let mut taps: Vec<(usize, KeyTap)> = Vec::new();
    for place in 0..=tracks.len() {
        let strip = match tracks.get_mut(place) {
            Some(t) => &mut t.strip,
            None => &mut master,
        };
        for node in &mut strip.fx {
            let Some(source) = key_source(node) else { continue };
            let Some(&from) = position.get(&source).filter(|&&p| p < place) else { continue };
            let bus = new_bus();
            node.sidechain = Some(bus);
            taps.push((from, KeyTap { fx: node.key.0, bus, delay: Delay::default(), from: key_from(node) }));
        }
        // A keyed effect follows another track's sound, so it never rests.
        strip.rest = Rest::new(&strip.fx, sample_rate);
    }
    for (from, tap) in taps {
        tracks[from].keys.push(tap);
    }

    // Plugin delay: everything arriving at a track's input, or at the master,
    // is held back to meet the latest arrival.
    let mut arrives = vec![0_usize; tracks.len()];
    let mut master_arrives = 0_usize;
    let place_of = |to: Option<TrackId>| to.and_then(|t| position.get(&t).copied());
    // Where on its track's way a key leaves, from the start of the track's
    // own sound.
    let tapped = |tap: &KeyTap, strip: &Strip| if tap.from == KeyFrom::BeforeEffects { 0 } else { strip.latency() };
    let lined_up: HashMap<FxId, (usize, usize)> = tracks
        .iter()
        .enumerate()
        .flat_map(|(from, t)| t.keys.iter().map(move |k| (from, k)))
        .filter(|(_, k)| project.fx_slot(k.fx).is_some_and(|s| s.key.lined_up))
        .map(|(from, k)| (k.fx, (from, tapped(k, &tracks[from].strip))))
        .collect();
    for place in 0..=tracks.len() {
        // A late key holds back the audio it drives, so that it meets it.
        let strip = tracks.get(place).map_or(&master, |t| &t.strip);
        let mut needed = 0;
        for (k, node) in strip.fx.iter().enumerate() {
            if let Some(&(from, after)) = lined_up.get(&node.key.0) {
                needed = needed.max((arrives[from] + after).saturating_sub(strip.latency_before(k)));
            }
        }
        match arrives.get_mut(place) {
            Some(at) => *at = (*at).max(needed),
            None => master_arrives = master_arrives.max(needed),
        }
        if place == tracks.len() {
            break;
        }
        let leaves = arrives[place] + tracks[place].strip.latency();
        let track = &tracks[place];
        let routes = std::iter::once(&track.output).chain(track.sends.iter().map(|s| &s.route));
        let destinations: Vec<Option<usize>> = routes.map(|r| place_of(r.to)).collect();
        for destination in destinations {
            match destination {
                Some(j) => arrives[j] = arrives[j].max(leaves),
                None => master_arrives = master_arrives.max(leaves),
            }
        }
    }
    let key_needed: HashMap<FxId, usize> = tracks
        .iter()
        .enumerate()
        .map(|(place, t)| (&t.strip, arrives[place]))
        .chain(std::iter::once((&master, master_arrives)))
        .flat_map(|(strip, start)| {
            strip.fx.iter().enumerate().map(move |(k, node)| (node.key.0, start + strip.latency_before(k)))
        })
        .collect();
    for place in 0..tracks.len() {
        let leaves = arrives[place] + tracks[place].strip.latency();
        let monitored = tracks[place].monitor.is_some();
        let meet = |to: Option<TrackId>| match place_of(to) {
            Some(j) => arrives[j],
            None => master_arrives,
        };
        let track = &mut tracks[place];
        // A monitored track is not held back: the performer would hear it late.
        if !monitored {
            track.own_delay = Delay::new(arrives[place]);
            track.output.delay = Delay::new(meet(track.output.to).saturating_sub(leaves));
            for send in &mut track.sends {
                send.route.delay = Delay::new(meet(send.route.to).saturating_sub(leaves));
            }
        }
        for key in &mut track.keys {
            // A key that comes later than the audio it drives is helped only
            // if lined up, above; otherwise it is late.
            let at = if key.from == KeyFrom::BeforeEffects { arrives[place] } else { leaves };
            let needed = key_needed.get(&key.fx).copied().unwrap_or(at);
            key.delay = Delay::new(needed.saturating_sub(at));
        }
    }
    let latency = master_arrives + master.latency();

    // Automation follows the sound: a setting changes when the audio for that
    // moment reaches it, however late plugin delay makes that.
    let strips = tracks.iter_mut().map(|t| (t.own_delay.len(), &mut t.strip)).chain(std::iter::once((master_arrives, &mut master)));
    for (arrives, strip) in strips {
        let fader_lag = (arrives + strip.latency()) as i64;
        let before: Vec<usize> = (0..strip.fx.len()).map(|k| strip.latency_before(k)).collect();
        if let Some(automation) = &mut strip.automation {
            automation.fader_lag = fader_lag;
            for param in &mut automation.params {
                param.lag = (arrives + before[param.fx]) as i64;
            }
            for plugin in &mut automation.plugins {
                plugin.lag = (arrives + before[plugin.fx]) as i64;
            }
        }
    }
    let automated = tracks.iter().map(|t| &t.strip).chain(std::iter::once(&master)).any(|s| s.automation.is_some());

    let loop_samples = project
        .loop_region
        .filter(|_| project.loop_enabled)
        .map(|r| (to_samples(r.start), to_samples(r.end)))
        .filter(|(a, b)| b > a);

    let graph = Graph {
        compiled: true,
        tracks,
        master,
        buses: (0..buses).map(|_| Stereo::new()).collect(),
        loop_samples,
        beats: crate::beats::Beats::of(project, rate),
        tempo_bpm: tempo,
        latency,
        metronome: context.metronome,
        count_in_bars: context.count_in_bars,
        automated,
    };
    (graph, live)
}

/// What a track's MIDI items play. At one sample notes end first, so a note
/// played again starts again; then what an item leaves behind is let go; then
/// the controllers move; then notes start.
fn compile_events(track: &ld_core::Track, to_samples: impl Fn(f64) -> i64) -> Vec<MidiEvent> {
    let mut events: Vec<(i64, u8, [u8; 3])> = Vec::new();
    for clip in track.clips.iter().filter(|c| c.is_midi()) {
        for (note, on, off) in clip.heard_notes() {
            let (on, off) = (to_samples(on), to_samples(off));
            events.push((on, 3, [0x90, note.pitch, note.velocity]));
            events.push((off.max(on + 1), 0, [0x80, note.pitch, 0]));
        }
        for heard in clip.heard_controls() {
            events.push((to_samples(heard.at), if heard.reset { 1 } else { 2 }, heard.control.message()));
        }
    }
    events.sort_by_key(|&(at, order, _)| (at, order));
    events.into_iter().map(|(at, _, message)| MidiEvent { at, message }).collect()
}
