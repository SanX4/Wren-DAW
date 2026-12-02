//! The compiled form of a project: what the audio thread actually runs.
//! Positions are in samples. Compiling happens on the UI thread.

use crate::external::EffectProvider;
use crate::library::{LoadedMedia, MediaLibrary};
use crate::meter::Meter;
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
}

/// A delay line, which holds back the tracks whose plugins delay less than
/// others so that everything stays in time.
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
}

pub(crate) struct TrackNode {
    pub id: TrackId,
    pub clips: Vec<ClipNode>,
    pub monitor: Option<InputRouting>,
    pub strip: Strip,
    /// Applied after the strip, to line this track up with the slowest one.
    pub delay: Delay,
}

pub(crate) struct Graph {
    pub tracks: Vec<TrackNode>,
    pub master: Strip,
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
            loop_samples: None,
            samples_per_beat: 24_000.0,
            beats_per_bar: 4,
            tempo_bpm: 120.0,
            time_signature: (4, 4),
            latency: 0,
            metronome: false,
        }
    }

    /// How long the effects keep sounding after the last clip, in seconds.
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
        let tracks = self.tracks.iter().map(|t| chain(&t.strip)).fold(0.0, f64::max);
        tracks + chain(&self.master)
    }

    /// Takes over effect instances and fader positions from the graph being
    /// replaced. Runs on the audio thread: it only moves values.
    pub fn adopt(&mut self, old: &mut Graph) {
        for track in &mut self.tracks {
            if let Some(previous) = old.tracks.iter_mut().find(|t| t.id == track.id) {
                track.strip.gain = previous.strip.gain;
                // The audio inside a delay line must not be lost.
                if previous.delay.len() == track.delay.len() {
                    std::mem::swap(&mut track.delay, &mut previous.delay);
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
    Some(FxNode { key, bypass: slot.bypass, params, tempo, effect, latency: 0 })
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

/// Returns the graph and the set of effects that will be live once it runs.
pub(crate) fn compile(project: &Project, context: &mut CompileContext<'_>) -> (Graph, HashSet<FxKey>) {
    let sample_rate = context.library.sample_rate();
    let rate = f64::from(sample_rate);
    let to_samples = |seconds: f64| (seconds * rate).round() as i64;
    let tempo = project.tempo_bpm;
    let any_solo = project.tracks.iter().any(|t| t.solo);
    let mut live = HashSet::new();

    let mut tracks = Vec::with_capacity(project.tracks.len());
    for track in &project.tracks {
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
        let audible = !track.mute && (!any_solo || track.solo);
        let gain = if audible { fader_gain(track.volume_db) } else { 0.0 };
        let target = pan_gains(gain, track.pan);
        let fx = compile_chain(&track.fx, tempo, context, sample_rate, &mut live);
        tracks.push(TrackNode {
            id: track.id,
            clips,
            monitor: (track.armed && track.monitor).then_some(track.input),
            strip: Strip { fx, target, gain: target, meter: context.meters.get(Some(track.id)) },
            delay: Delay::default(),
        });
    }

    let target = [fader_gain(project.master.volume_db); 2];
    let fx = compile_chain(&project.master.fx, tempo, context, sample_rate, &mut live);
    let master = Strip { fx, target, gain: target, meter: context.meters.get(None) };

    let slowest = tracks.iter().map(|t| t.strip.latency()).max().unwrap_or(0);
    for track in &mut tracks {
        // A monitored track is not held back: the performer would hear it late.
        if track.monitor.is_none() {
            track.delay = Delay::new(slowest - track.strip.latency());
        }
    }
    let latency = slowest + master.latency();

    let loop_samples = project
        .loop_region
        .filter(|_| project.loop_enabled)
        .map(|r| (to_samples(r.start), to_samples(r.end)))
        .filter(|(a, b)| b > a);

    let graph = Graph {
        compiled: true,
        tracks,
        master,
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
