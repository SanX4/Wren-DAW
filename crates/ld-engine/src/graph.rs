//! The compiled form of a project: what the audio thread actually runs.
//! Positions are in samples. Compiling happens on the UI thread.

use crate::external::EffectProvider;
use crate::library::{LoadedMedia, MediaLibrary};
use crate::meter::Meter;
use crate::processor::MAX_BLOCK;
use crate::stream::{Plan, PlanClip, Stream, Streamer};
use ld_core::{ClipSource, FxId, FxSlot, InputRouting, MIN_VOLUME_DB, Project, TrackId};
use ld_dsp::Effect;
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
}

/// Identifies a running effect instance across graph changes: the slot, and
/// which instance is in it.
pub(crate) type FxKey = (FxId, u64);

/// Set in the second half of a plugin's key. Without it, that half is a
/// built-in effect's place in [`ld_dsp::EFFECTS`].
const PLUGIN_KEY: u64 = 1 << 63;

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

    fn len(&self) -> usize {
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
}

pub(crate) struct TrackNode {
    pub id: TrackId,
    pub clips: Vec<ClipNode>,
    pub monitor: Option<InputRouting>,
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
    pub samples_per_beat: f64,
    pub beats_per_bar: u32,
    pub tempo_bpm: f64,
    pub time_signature: (u32, u32),
    /// Samples between a timeline position being mixed and its sound leaving
    /// the mix, caused by plugins.
    pub latency: usize,
    pub metronome: bool,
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
            .filter_map(|c| {
                let stream = c.stream.clone()?;
                Some(PlanClip { stream, start: c.start, end: c.end, source_delta: c.source_delta })
            })
            .collect();
        Plan { clips, loop_samples: self.loop_samples }
    }

    pub fn empty() -> Self {
        Graph {
            compiled: false,
            tracks: Vec::new(),
            master: Strip { fx: Vec::new(), target: [1.0; 2], gain: [1.0; 2], meter: Arc::default() },
            buses: Vec::new(),
            loop_samples: None,
            samples_per_beat: 24_000.0,
            beats_per_bar: 4,
            tempo_bpm: 120.0,
            time_signature: (4, 4),
            latency: 0,
            metronome: false,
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
                    if let Some(effect) = &mut node.effect {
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

fn built_in(slot: &FxSlot, tempo: f64, live_fx: &HashSet<FxKey>, sample_rate: u32) -> Option<FxNode> {
    let index = ld_dsp::EFFECTS.iter().position(|e| e.kind == slot.kind)?;
    let spec = &ld_dsp::EFFECTS[index];
    let key = (slot.id, index as u64);
    let params = spec.resolve_params(&slot.params);
    let effect = (!live_fx.contains(&key)).then(|| {
        let mut effect = spec.instantiate(sample_rate);
        effect.set_params(&params, tempo);
        effect
    });
    Some(FxNode { key, bypass: slot.bypass, params, tempo, effect, latency: 0, sidechain: None })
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
    Some(FxNode {
        key: (slot.id, PLUGIN_KEY | supplied.instance),
        bypass: slot.bypass,
        params: Vec::new(),
        tempo,
        effect: supplied.effect,
        latency: supplied.latency.min(sample_rate as usize * MAX_LATENCY_SECONDS),
        sidechain: None,
    })
}

fn compile_chain(
    slots: &[FxSlot],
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
                built_in(slot, tempo, context.live_fx, sample_rate)?
            };
            live.insert(node.key);
            Some(node)
        })
        .collect()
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
    let audible = project.audible_tracks();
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
                let ClipSource::Audio { media } = clip.source;
                let path = &project.media(media)?.path;
                // Missing or still-loading media is silent.
                let media = context.library.get(path)?.clone();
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
                    source_delta: to_samples(clip.offset - clip.start),
                    gain: fader_gain(clip.gain_db),
                    fade_in: to_samples(clip.fade_in),
                    fade_out: to_samples(clip.fade_out),
                })
            })
            .collect();
        let heard = audible.contains(&track.id);
        let gain = if heard { fader_gain(track.volume_db) } else { 0.0 };
        let target = pan_gains(gain, track.pan);
        let fx = compile_chain(&track.fx, tempo, context, sample_rate, &mut live);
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
                SendNode { route: route(Some(s.target)), pre_fader: s.pre_fader, target: [level; 2], gain: [level; 2] }
            })
            .collect();
        tracks.push(TrackNode {
            id: track.id,
            clips,
            monitor: (track.armed && track.monitor).then_some(track.input),
            input: input_bus.get(&track.id).copied(),
            own_delay: Delay::default(),
            strip: Strip { fx, target, gain: target, meter: context.meters.get(Some(track.id)) },
            output: route(track.output),
            sends,
            keys: Vec::new(),
        });
    }

    let target = [fader_gain(project.master.volume_db); 2];
    let fx = compile_chain(&project.master.fx, tempo, context, sample_rate, &mut live);
    let mut master = Strip { fx, target, gain: target, meter: context.meters.get(None) };

    // Key signals: each keyed effect gets a bus, filled by its source track,
    // which always runs before the effect's own track.
    let key_source = |node: &FxNode| project.fx_slot(node.key.0).and_then(|s| s.sidechain);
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
            taps.push((from, KeyTap { fx: node.key.0, bus, delay: Delay::default() }));
        }
    }
    for (from, tap) in taps {
        tracks[from].keys.push(tap);
    }

    // Plugin delay: everything arriving at a track's input, or at the master,
    // is held back to meet the latest arrival.
    let mut arrives = vec![0_usize; tracks.len()];
    let mut master_arrives = 0_usize;
    let place_of = |to: Option<TrackId>| to.and_then(|t| position.get(&t).copied());
    for place in 0..tracks.len() {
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
            // A key that comes later than the audio it drives cannot be helped.
            let needed = key_needed.get(&key.fx).copied().unwrap_or(leaves);
            key.delay = Delay::new(needed.saturating_sub(leaves));
        }
    }
    let latency = master_arrives + master.latency();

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
        samples_per_beat: (project.beat_seconds() * rate).max(1.0),
        beats_per_bar: project.time_signature.numerator.max(1),
        tempo_bpm: tempo,
        time_signature: (project.time_signature.numerator.max(1), project.time_signature.denominator.max(1)),
        latency,
        metronome: context.metronome,
    };
    (graph, live)
}
