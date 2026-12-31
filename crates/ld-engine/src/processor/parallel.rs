//! Offline rendering with the tracks spread over several threads.
//!
//! Tracks only meet where one plays into another: through the bus a receiving
//! track collects, or through the key signal of an effect. So every track that
//! hears no other can be rendered on its own, and the ones that hear them
//! follow once what they hear is in.
//!
//! A track does not add what it plays into the bus or the master mix. It puts
//! it into buffers of its own, and these are added up afterwards in the order
//! the tracks run in. Every sample is therefore summed in the same order as
//! when one thread runs the tracks one after another, and the result is the
//! same to the last bit.
//!
//! Work is done on a stretch of audio at a time, many blocks long, so threads
//! are brought together a few times a second and not for every block.

use super::*;
use crate::graph::TrackNode;
use std::time::Instant;

/// Most frames rendered in one stretch.
const MAX_CHUNK: usize = 65_536;
/// Fewest frames in a stretch, however many buffers there are.
const MIN_CHUNK: usize = 4_096;
/// What the buffers of one stretch may hold altogether, in samples.
const BUDGET: usize = 8 * 1024 * 1024;
/// A plugin costs far more than a built-in effect. These guess which tracks
/// are heavy, until the first stretch has shown it.
const PLUGIN_COST: f64 = 50.0;
const EFFECT_COST: f64 = 5.0;

/// A block of the stretch: where it is in it and on the timeline.
#[derive(Clone, Copy)]
struct Block {
    offset: usize,
    frames: usize,
    position: i64,
}

/// Stereo audio as long as a stretch.
struct Chunk {
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Chunk {
    fn new(frames: usize) -> Self {
        Chunk { left: vec![0.0; frames], right: vec![0.0; frames] }
    }
}

/// What one track plays to one place, kept apart until it is all added up.
struct Slot {
    /// A bus, or the master mix as the number after the last bus.
    to: usize,
    audio: Chunk,
}

/// Everything one track works with while it is rendered.
struct Lane {
    scratch: Stereo,
    copy: Stereo,
    from_disk: Stereo,
    /// In the order the track fills them: keys, sends before the fader, sends
    /// after it, then the output.
    slots: Vec<Slot>,
    /// How many tracks it has to wait for, at the most, one after another.
    level: usize,
    /// Roughly what the track costs, which sets which thread has it.
    cost: f64,
}

pub(super) struct Lanes {
    lanes: Vec<Lane>,
    /// What arrives in each bus, then the master mix.
    buses: Vec<Chunk>,
    levels: usize,
    /// The buses to add up just before each level runs, and last those left
    /// for the master.
    ready_before: Vec<Vec<usize>>,
    frames: usize,
    threads: usize,
}

impl Lanes {
    /// `None` if the tracks cannot be told apart this way, or nothing would be
    /// gained.
    fn new(graph: &Graph, threads: usize) -> Option<Lanes> {
        let tracks = &graph.tracks;
        let bus_count = graph.buses.len();
        let mut writers: Vec<Vec<usize>> = vec![Vec::new(); bus_count];
        for (i, track) in tracks.iter().enumerate() {
            let into = track.keys.iter().map(|k| k.bus).chain(track.sends.iter().filter_map(|s| s.route.bus)).chain(track.output.bus);
            for bus in into {
                writers[bus].push(i);
            }
        }
        let mut level = vec![0_usize; tracks.len()];
        for (i, track) in tracks.iter().enumerate() {
            let reads = track.input.into_iter().chain(track.strip.fx.iter().filter_map(|f| f.sidechain));
            for bus in reads {
                for &writer in &writers[bus] {
                    // Routing only ever points forward.
                    if writer >= i {
                        return None;
                    }
                    level[i] = level[i].max(level[writer] + 1);
                }
            }
        }
        let levels = level.iter().max().map_or(0, |l| l + 1);
        let mut per_level = vec![0_usize; levels];
        for &l in &level {
            per_level[l] += 1;
        }
        let any_effects = tracks.iter().any(|t| t.strip.fx.iter().any(|f| !f.bypass));
        if !any_effects || per_level.iter().all(|&n| n < 2) {
            return None;
        }

        // The first level that hears each bus, so it can be added up by then.
        let mut first_reader: Vec<Option<usize>> = vec![None; bus_count];
        for (i, track) in tracks.iter().enumerate() {
            for bus in track.input.into_iter().chain(track.strip.fx.iter().filter_map(|f| f.sidechain)) {
                first_reader[bus] = Some(first_reader[bus].map_or(level[i], |l| l.min(level[i])));
            }
        }
        let mut ready_before = vec![Vec::new(); levels + 1];
        for (bus, first) in first_reader.iter().enumerate() {
            ready_before[first.unwrap_or(levels)].push(bus);
        }

        let master = bus_count;
        let to = |bus: Option<usize>| bus.unwrap_or(master);
        let mut lanes = Vec::with_capacity(tracks.len());
        for (i, track) in tracks.iter().enumerate() {
            let mut places: Vec<usize> = track.keys.iter().map(|k| k.bus).collect();
            places.extend(track.sends.iter().filter(|s| s.pre_fader).map(|s| to(s.route.bus)));
            places.extend(track.sends.iter().filter(|s| !s.pre_fader).map(|s| to(s.route.bus)));
            places.push(to(track.output.bus));
            let cost = 1.0
                + track
                    .strip
                    .fx
                    .iter()
                    .filter(|f| !f.bypass)
                    .map(|f| if f.key.1 & (1 << 63) != 0 { PLUGIN_COST } else { EFFECT_COST })
                    .sum::<f64>();
            lanes.push(Lane {
                scratch: Stereo::new(),
                copy: Stereo::new(),
                from_disk: Stereo::new(),
                slots: places.into_iter().map(|to| Slot { to, audio: Chunk::new(0) }).collect(),
                level: level[i],
                cost,
            });
        }
        let buffers = lanes.iter().map(|l| l.slots.len()).sum::<usize>() + bus_count + 1;
        let frames = (BUDGET / (2 * buffers)).clamp(MIN_CHUNK, MAX_CHUNK) / MAX_BLOCK * MAX_BLOCK;
        for slot in lanes.iter_mut().flat_map(|l| l.slots.iter_mut()) {
            slot.audio = Chunk::new(frames);
        }
        let buses = (0..=bus_count).map(|_| Chunk::new(frames)).collect();
        Some(Lanes { lanes, buses, levels, ready_before, frames, threads })
    }

    /// Adds up what the tracks played into `bus`, in the order they run in.
    fn add_up(&mut self, bus: usize, frames: usize) {
        let target = &mut self.buses[bus];
        target.left[..frames].fill(0.0);
        target.right[..frames].fill(0.0);
        for slot in self.lanes.iter().flat_map(|l| &l.slots).filter(|s| s.to == bus) {
            add(&mut target.left[..frames], &mut target.right[..frames], &slot.audio.left[..frames], &slot.audio.right[..frames]);
        }
    }
}

/// What every track is given, and only reads.
struct Shared<'a> {
    blocks: &'a [Block],
    transports: &'a [Transport],
    buses: &'a [Chunk],
    envelope: &'a [f32],
    coefficient: f32,
    clip_limit: i64,
}

/// Renders a whole stretch of one track. True if part of a long file could not
/// be had.
fn run_track(track: &mut TrackNode, lane: &mut Lane, shared: &Shared<'_>) -> bool {
    let Lane { scratch, copy, from_disk, slots, .. } = lane;
    let mut missed = false;
    for (index, block) in shared.blocks.iter().enumerate() {
        let Block { offset, frames, position } = *block;
        let here = offset..offset + frames;
        let left = &mut scratch.left[..frames];
        let right = &mut scratch.right[..frames];
        left.fill(0.0);
        right.fill(0.0);
        automate(&mut track.strip, &mut track.sends, position, frames);
        for clip in &track.clips {
            let found = add_clip(clip, position, shared.clip_limit, left, right, &shared.envelope[..frames], from_disk, true);
            missed |= !found;
        }
        if !track.events.is_empty() {
            let start = position - track.own_delay.len() as i64;
            play_events(track, start, frames, shared.clip_limit);
        }
        track.own_delay.process(left, right);
        if let Some(bus) = track.input {
            let bus = &shared.buses[bus];
            add(left, right, &bus.left[here.clone()], &bus.right[here.clone()]);
        }
        // The keys come first among the slots, in order; each is taken where
        // it asks.
        tap_into(&mut track.keys, slots, KeyFrom::BeforeEffects, left, right, copy, here.clone());
        let key = |bus: usize| (&shared.buses[bus].left[here.clone()], &shared.buses[bus].right[here.clone()]);
        run_effects_with(&mut track.strip, key, left, right, &shared.transports[index]);
        tap_into(&mut track.keys, slots, KeyFrom::AfterEffects, left, right, copy, here.clone());

        let mut next = track.keys.len();
        for send in track.sends.iter_mut().filter(|s| s.pre_fader) {
            let slot = &mut slots[next].audio;
            next += 1;
            let gains = Some((&mut send.gain, send.target, shared.coefficient));
            pass_on(left, right, copy, &mut send.route.delay, gains, &mut slot.left[here.clone()], &mut slot.right[here.clone()]);
        }
        run_fader(&mut track.strip, left, right, shared.coefficient);
        tap_into(&mut track.keys, slots, KeyFrom::AfterFader, left, right, copy, here.clone());
        for send in track.sends.iter_mut().filter(|s| !s.pre_fader) {
            let slot = &mut slots[next].audio;
            next += 1;
            let gains = Some((&mut send.gain, send.target, shared.coefficient));
            pass_on(left, right, copy, &mut send.route.delay, gains, &mut slot.left[here.clone()], &mut slot.right[here.clone()]);
        }
        track.output.delay.process(left, right);
        let slot = &mut slots[next].audio;
        add(&mut slot.left[here.clone()], &mut slot.right[here.clone()], left, right);
    }
    missed
}

/// Adds a track's sound to its keys taken at `from`. The keys come first among
/// its slots, in order.
fn tap_into(keys: &mut [KeyTap], slots: &mut [Slot], from: KeyFrom, left: &[f32], right: &[f32], copy: &mut Stereo, here: std::ops::Range<usize>) {
    for (k, tap) in keys.iter_mut().enumerate().filter(|(_, t)| t.from == from) {
        let slot = &mut slots[k].audio;
        pass_on(left, right, copy, &mut tap.delay, None, &mut slot.left[here.clone()], &mut slot.right[here.clone()]);
    }
}

/// The tracks one thread has, run one after another.
fn run_bin(bin: Vec<(&mut TrackNode, &mut Lane)>, shared: &Shared<'_>) -> bool {
    let mut missed = false;
    for (track, lane) in bin {
        let began = Instant::now();
        missed |= run_track(track, lane, shared);
        lane.cost = 0.5 * lane.cost + 0.5 * began.elapsed().as_secs_f64();
    }
    missed
}

/// Runs the tracks of one level, on as many threads as there are use for. The
/// costliest are given out first, each to the thread with the least so far.
fn run_level(level: usize, tracks: &mut [TrackNode], lanes: &mut [Lane], threads: usize, shared: &Shared<'_>) -> bool {
    let mut items: Vec<(&mut TrackNode, &mut Lane)> =
        tracks.iter_mut().zip(lanes.iter_mut()).filter(|(_, lane)| lane.level == level).collect();
    let workers = threads.min(items.len());
    if workers <= 1 {
        return run_bin(items, shared);
    }
    items.sort_by(|a, b| b.1.cost.total_cmp(&a.1.cost));
    let mut bins: Vec<(f64, Vec<(&mut TrackNode, &mut Lane)>)> = (0..workers).map(|_| (0.0, Vec::new())).collect();
    for item in items {
        let cost = item.1.cost.max(1.0e-9);
        let Some(bin) = bins.iter_mut().min_by(|a, b| a.0.total_cmp(&b.0)) else { continue };
        bin.0 += cost;
        bin.1.push(item);
    }
    std::thread::scope(|scope| {
        let mut bins = bins.into_iter().map(|b| b.1);
        let mine = bins.next().unwrap_or_default();
        let others: Vec<_> = bins.map(|bin| scope.spawn(move || run_bin(bin, shared))).collect();
        let mut missed = run_bin(mine, shared);
        for other in others {
            match other.join() {
                Ok(m) => missed |= m,
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        missed
    })
}

impl Processor {
    /// Gets an offline render ready to use up to `threads` threads. Returns how
    /// many frames to give [`Processor::process_parallel`] at a time, or `None`
    /// when one thread does the job as well.
    pub(crate) fn begin_parallel(&mut self, threads: usize) -> Option<usize> {
        let plain = self.offline
            && self.playing
            && !self.stopping
            && self.waiting.is_none()
            && !self.calibrating
            && self.monitor.is_none()
            && self.midi.iter().all(Option::is_none)
            && self.active_loop().is_none()
            && self.ramp >= 1.0
            && self.commands.is_empty();
        if threads < 2 || !plain {
            return None;
        }
        let lanes = Lanes::new(&self.graph, threads)?;
        let frames = lanes.frames;
        self.lanes = Some(Box::new(lanes));
        Some(frames)
    }

    /// Does what [`Processor::process`] does for the same frames, one after the
    /// other, with the same result to the last bit. At most the number of
    /// frames [`Processor::begin_parallel`] gave.
    pub(crate) fn process_parallel(&mut self, left: &mut [f32], right: &mut [f32]) {
        let Some(mut lanes) = self.lanes.take() else {
            self.process(left, right);
            return;
        };
        let total = left.len().min(right.len()).min(lanes.frames);
        let longest = if self.graph.automated { AUTOMATION_BLOCK } else { MAX_BLOCK };
        let mut blocks = Vec::with_capacity(total / longest + 1);
        let mut done = 0;
        while done < total {
            let frames = (total - done).min(longest);
            blocks.push(Block { offset: done, frames, position: self.position + done as i64 });
            done += frames;
        }
        let transports: Vec<Transport> = blocks.iter().map(|b| self.transport_at(b.position)).collect();
        // Offline the transport never fades, so the envelope is a constant.
        self.envelope.fill(1.0);
        for slot in lanes.lanes.iter_mut().flat_map(|l| l.slots.iter_mut()) {
            slot.audio.left[..total].fill(0.0);
            slot.audio.right[..total].fill(0.0);
        }

        let coefficient = self.gain_coefficient;
        let clip_limit = self.clip_limit;
        let mut missed = false;
        for level in 0..=lanes.levels {
            for i in 0..lanes.ready_before[level].len() {
                let bus = lanes.ready_before[level][i];
                lanes.add_up(bus, total);
            }
            if level == lanes.levels {
                break;
            }
            let Lanes { lanes: list, buses, threads, .. } = &mut *lanes;
            let shared = Shared {
                blocks: &blocks,
                transports: &transports,
                buses: &buses[..],
                envelope: &self.envelope[..],
                coefficient,
                clip_limit,
            };
            missed |= run_level(level, &mut self.graph.tracks, list, *threads, &shared);
        }
        // Whatever was played into the master.
        let master = lanes.buses.len() - 1;
        lanes.add_up(master, total);
        if missed {
            self.read_failed = true;
        }

        for (block, transport) in blocks.iter().zip(&transports) {
            let Block { offset, frames, position } = *block;
            let here = offset..offset + frames;
            self.mix.left[..frames].copy_from_slice(&lanes.buses[master].left[here.clone()]);
            self.mix.right[..frames].copy_from_slice(&lanes.buses[master].right[here.clone()]);
            automate(&mut self.graph.master, &mut [], position, frames);
            let out_left = &mut self.mix.left[..frames];
            let out_right = &mut self.mix.right[..frames];
            let buses = &lanes.buses;
            let key = |bus: usize| (&buses[bus].left[here.clone()], &buses[bus].right[here.clone()]);
            run_effects_with(&mut self.graph.master, key, out_left, out_right, transport);
            run_fader(&mut self.graph.master, out_left, out_right, coefficient);
            if self.graph.metronome {
                let heard = position - self.graph.latency as i64;
                let beats = &self.graph.beats;
                add_click(|t| *beats.at(t), self.graph.beats_per_bar, self.sample_rate, heard, out_left, out_right, &self.envelope[..frames]);
            }
            self.practice.render(out_left, out_right);
            left[here.clone()].copy_from_slice(out_left);
            right[here].copy_from_slice(out_right);
        }
        self.position += total as i64;
        self.publish();
        self.lanes = Some(lanes);
    }
}
