//! Playing long files from disk. A disk thread keeps the pieces the song is
//! about to need in a fixed set of buffers, and the audio thread reads them
//! without ever waiting for it.
//!
//! A file is cut into chunks of [`CHUNK`] frames. Each [`Stream`] has a table
//! saying which buffer, if any, holds each of its chunks. Only the disk thread
//! writes buffers and tables. A buffer carries a version number that is odd
//! while it is being rewritten, so a reader can tell that what it copied was
//! changed under it.

use crate::library::LoadedMedia;
use crate::shared::Shared;
use ld_media::Samples;
use std::collections::HashSet;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicU32, AtomicU64, fence};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Frames in a chunk: about two thirds of a second at 48 kHz.
pub(crate) const CHUNK: usize = 1 << 15;
/// Chunks held at once, at most: 64 MB. Memory is only taken as it is used.
const SLOTS: usize = 256;
/// How far ahead of the playhead the disk thread reads.
const AHEAD_SECONDS: f64 = 3.0;
/// How much is kept ready at the cursor while stopped.
const CURSOR_SECONDS: f64 = 1.0;
/// How often the disk thread looks for more to read.
const NAP: Duration = Duration::from_millis(10);

#[derive(Default)]
struct Slot {
    version: AtomicU32,
    /// Which chunk of which stream is here.
    tag: AtomicU64,
    /// One value per frame, left in the low half. Made when first used.
    frames: OnceLock<Box<[AtomicU64]>>,
}

struct Pool {
    slots: Box<[Slot]>,
}

impl Pool {
    fn new(slots: usize) -> Arc<Self> {
        Arc::new(Pool { slots: (0..slots).map(|_| Slot::default()).collect() })
    }
}

fn tag(stream: u32, chunk: usize) -> u64 {
    u64::from(stream) << 32 | chunk as u64
}

/// One long file, as far as it is in memory.
pub(crate) struct Stream {
    id: u32,
    pub media: Arc<LoadedMedia>,
    /// For each chunk, one more than the buffer holding it, or zero.
    table: Box<[AtomicU32]>,
    pool: Arc<Pool>,
}

impl Stream {
    fn new(id: u32, media: Arc<LoadedMedia>, pool: Arc<Pool>) -> Self {
        let chunks = media.audio.frames().div_ceil(CHUNK);
        Stream { id, media, table: (0..chunks).map(|_| AtomicU32::new(0)).collect(), pool }
    }

    fn slot(&self, chunk: usize) -> Option<&Slot> {
        let held = self.table.get(chunk)?.load(Acquire);
        self.pool.slots.get((held as usize).checked_sub(1)?)
    }

    /// Copies part of one chunk, if it is here.
    fn copy(&self, chunk: usize, offset: usize, left: &mut [f32], right: &mut [f32]) -> bool {
        let Some(slot) = self.slot(chunk) else { return false };
        let version = slot.version.load(Acquire);
        if version % 2 != 0 || slot.tag.load(Relaxed) != tag(self.id, chunk) {
            return false;
        }
        let Some(frames) = slot.frames.get() else { return false };
        for ((l, r), frame) in left.iter_mut().zip(right).zip(&frames[offset..]) {
            let both = frame.load(Relaxed);
            *l = f32::from_bits(both as u32);
            *r = f32::from_bits((both >> 32) as u32);
        }
        fence(Acquire);
        slot.version.load(Relaxed) == version
    }

    /// Copies the frames from `first` on into `left` and `right`, which are the
    /// same length. Any that are not in memory are left silent, and the result
    /// is then false. Safe on the audio thread.
    pub fn read(&self, first: usize, left: &mut [f32], right: &mut [f32]) -> bool {
        let mut complete = true;
        let mut done = 0;
        while done < left.len() {
            let at = first + done;
            let offset = at % CHUNK;
            let count = (CHUNK - offset).min(left.len() - done);
            let (l, r) = (&mut left[done..done + count], &mut right[done..done + count]);
            if !self.copy(at / CHUNK, offset, l, r) {
                l.fill(0.0);
                r.fill(0.0);
                complete = false;
            }
            done += count;
        }
        complete
    }

    /// Whether the frames in `first..end` are all in memory.
    pub fn holds(&self, first: usize, end: usize) -> bool {
        first >= end
            || (first / CHUNK..=(end - 1) / CHUNK)
                .all(|chunk| self.slot(chunk).is_some_and(|s| s.tag.load(Relaxed) == tag(self.id, chunk)))
    }
}

/// From timeline sample `start` to `end` a file is read from `source` on,
/// `rate` samples of it for each sample of the song.
#[derive(Clone, Copy)]
pub(crate) struct Reading {
    pub start: i64,
    pub end: i64,
    pub source: f64,
    pub rate: f64,
}

impl Reading {
    fn source_at(&self, t: i64) -> f64 {
        self.source + (t - self.start) as f64 * self.rate
    }

    /// The timeline sample at which a frame of the file is reached.
    fn reached(&self, frame: usize) -> i64 {
        self.start + ((frame as f64 - self.source) / self.rate) as i64
    }

    /// The first and one-past-last frame it needs in `from..to`, of a file
    /// with `available` frames. `None` if it needs none.
    pub fn frames(&self, from: i64, to: i64, available: usize) -> Option<(usize, usize)> {
        let (from, to) = (from.max(self.start), to.min(self.end));
        if from >= to {
            return None;
        }
        let whole = self.rate == 1.0 && self.source.fract() == 0.0;
        // Between two samples, the one after is needed as well.
        let end = if whole { self.source_at(to) } else { self.source_at(to - 1).floor() + 2.0 };
        let (first, end) = (self.source_at(from).max(0.0) as usize, (end.max(0.0) as usize).min(available));
        (first < end).then_some((first, end))
    }
}

/// Where a long file is heard in the song.
#[derive(Clone)]
pub(crate) struct PlanClip {
    pub stream: Arc<Stream>,
    pub reading: Reading,
}

/// What the disk thread works from.
#[derive(Clone, Default)]
pub(crate) struct Plan {
    pub clips: Vec<PlanClip>,
    pub loop_samples: Option<(i64, i64)>,
}

/// Where the song is, as far as reading ahead is concerned.
#[derive(Clone, Copy)]
struct Transport {
    position: i64,
    /// The edit cursor, which playing will start from. `None` while playing.
    cursor: Option<i64>,
}

/// The chunks needed soon, the soonest first, each one once.
fn wanted(plan: &Plan, now: Transport, sample_rate: u32) -> Vec<(&Arc<Stream>, usize)> {
    let seconds = |s: f64| (s * f64::from(sample_rate)) as i64;
    let ahead = seconds(AHEAD_SECONDS);
    // Stretches of the song, each with how long until it is reached.
    let mut stretches = Vec::new();
    let mut soon = 0;
    if let Some(cursor) = now.cursor {
        stretches.push((cursor, cursor + seconds(CURSOR_SECONDS), 0));
        // It matters more than where playing last stopped.
        soon = seconds(CURSOR_SECONDS);
    }
    match plan.loop_samples {
        Some((start, end)) if now.position < end && now.position + ahead > end => {
            let before = end - now.position;
            stretches.push((now.position, end, soon));
            stretches.push((start, (start + ahead - before).min(end), soon + before));
        }
        _ => stretches.push((now.position, now.position + ahead, soon)),
    }

    let mut needed = Vec::new();
    for (from, to, delay) in stretches {
        for clip in &plan.clips {
            let Some((first, end)) = clip.reading.frames(from, to, clip.stream.media.audio.frames()) else { continue };
            for chunk in first / CHUNK..=(end - 1) / CHUNK {
                let reached = clip.reading.reached(chunk * CHUNK) - from;
                needed.push((delay + reached.max(0), &clip.stream, chunk));
            }
        }
    }
    needed.sort_by_key(|(when, _, _)| *when);
    let mut seen = HashSet::new();
    needed
        .into_iter()
        .filter(|(_, stream, chunk)| seen.insert(tag(stream.id, *chunk)))
        .map(|(_, stream, chunk)| (stream, chunk))
        .collect()
}

/// The disk thread's own record of the buffers.
struct Cache {
    pool: Arc<Pool>,
    /// What is in each buffer.
    owners: Vec<Option<(Arc<Stream>, usize)>>,
    /// The last round in which each was wanted.
    wanted_at: Vec<u64>,
    round: u64,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Cache {
    fn new(pool: Arc<Pool>) -> Self {
        let slots = pool.slots.len();
        Cache {
            pool,
            owners: vec![None; slots],
            wanted_at: vec![0; slots],
            round: 0,
            left: vec![0.0; CHUNK],
            right: vec![0.0; CHUNK],
        }
    }

    /// Forgets the buffers of files the song no longer has, so that their
    /// working copies can be deleted.
    fn keep_only(&mut self, plan: &Plan) {
        let used: HashSet<u32> = plan.clips.iter().map(|c| c.stream.id).collect();
        for owner in &mut self.owners {
            if owner.as_ref().is_some_and(|(stream, _)| !used.contains(&stream.id)) {
                *owner = None;
            }
        }
    }

    /// Reads the most urgent chunk that is not in memory. False if there is
    /// none, or no room for it.
    fn fill_one(&mut self, plan: &Plan, now: Transport, sample_rate: u32) -> bool {
        self.round += 1;
        let mut missing = None;
        for (stream, chunk) in wanted(plan, now, sample_rate).into_iter().take(self.owners.len()) {
            match stream.table[chunk].load(Relaxed) {
                0 => {
                    missing.get_or_insert((stream, chunk));
                }
                held => self.wanted_at[held as usize - 1] = self.round,
            }
        }
        let Some((stream, chunk)) = missing else { return false };
        // An empty buffer, or the one that has gone unwanted longest.
        let slot = (0..self.owners.len())
            .filter(|&i| self.owners[i].is_none() || self.wanted_at[i] < self.round)
            .min_by_key(|&i| (self.owners[i].is_some(), self.wanted_at[i]));
        let Some(slot) = slot else { return false };
        self.load(slot, stream.clone(), chunk);
        self.wanted_at[slot] = self.round;
        true
    }

    fn load(&mut self, slot: usize, stream: Arc<Stream>, chunk: usize) {
        if let Some((old, chunk)) = self.owners[slot].take() {
            old.table[chunk].store(0, Release);
        }
        // Only files on disk have streams.
        let read = match &stream.media.audio {
            Samples::Disk(disk) => disk.read(chunk * CHUNK, &mut self.left, &mut self.right).is_ok(),
            Samples::Memory(_) => false,
        };
        // A copy that cannot be read plays as silence rather than being asked
        // for without end.
        if !read {
            self.left.fill(0.0);
            self.right.fill(0.0);
        }

        let buffer = &self.pool.slots[slot];
        let frames = buffer.frames.get_or_init(|| (0..CHUNK).map(|_| AtomicU64::new(0)).collect());
        let version = buffer.version.load(Relaxed);
        buffer.version.store(version.wrapping_add(1), Relaxed);
        fence(Release);
        buffer.tag.store(tag(stream.id, chunk), Relaxed);
        for ((frame, l), r) in frames.iter().zip(&self.left).zip(&self.right) {
            frame.store(u64::from(l.to_bits()) | u64::from(r.to_bits()) << 32, Relaxed);
        }
        buffer.version.store(version.wrapping_add(2), Release);
        stream.table[chunk].store(slot as u32 + 1, Release);
        self.owners[slot] = Some((stream, chunk));
    }
}

fn transport(shared: &Shared) -> Transport {
    let playing = shared.playing.load(Acquire);
    let cursor = shared.cursor.load(Relaxed);
    Transport {
        position: shared.position.load(Relaxed),
        cursor: (!playing && cursor >= 0).then_some(cursor),
    }
}

fn run(plans: Receiver<Plan>, shared: Arc<Shared>, pool: Arc<Pool>, sample_rate: u32) {
    let mut cache = Cache::new(pool);
    let mut plan = Plan::default();
    loop {
        let newer = if plan.clips.is_empty() {
            // Nothing to do until the song has a long file.
            match plans.recv() {
                Ok(newer) => Some(newer),
                Err(_) => return,
            }
        } else {
            match plans.try_recv() {
                Ok(newer) => Some(newer),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        };
        if let Some(newer) = newer {
            plan = newer;
            cache.keep_only(&plan);
            continue;
        }
        if !cache.fill_one(&plan, transport(&shared), sample_rate) {
            match plans.recv_timeout(NAP) {
                Ok(newer) => {
                    plan = newer;
                    cache.keep_only(&plan);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// The controller's side: hands out streams and tells the disk thread what the
/// song holds. The thread starts with the first long file and ends when this
/// is dropped.
pub(crate) struct Streamer {
    sample_rate: u32,
    shared: Arc<Shared>,
    pool: Arc<Pool>,
    streams: Vec<Arc<Stream>>,
    next_id: u32,
    plans: Option<Sender<Plan>>,
    /// Set by tests: a disk thread that never reads.
    #[cfg(test)]
    pub stalled: bool,
}

impl Streamer {
    pub fn new(sample_rate: u32, shared: Arc<Shared>) -> Self {
        Streamer {
            sample_rate,
            shared,
            pool: Pool::new(SLOTS),
            streams: Vec::new(),
            next_id: 0,
            plans: None,
            #[cfg(test)]
            stalled: false,
        }
    }

    /// The stream for a file, the same one for as long as the song has it.
    pub fn stream(&mut self, media: &Arc<LoadedMedia>) -> Arc<Stream> {
        if let Some(stream) = self.streams.iter().find(|s| Arc::ptr_eq(&s.media, media)) {
            return stream.clone();
        }
        self.next_id += 1;
        let stream = Arc::new(Stream::new(self.next_id, media.clone(), self.pool.clone()));
        self.streams.push(stream.clone());
        stream
    }

    /// Gives the disk thread the song's long files. Others are forgotten.
    pub fn follow(&mut self, plan: Plan) {
        self.streams.retain(|s| plan.clips.iter().any(|c| Arc::ptr_eq(&c.stream, s)));
        #[cfg(test)]
        if self.stalled {
            return;
        }
        if self.plans.is_none() {
            if plan.clips.is_empty() {
                return;
            }
            let (send, receive) = channel();
            let (shared, pool, rate) = (self.shared.clone(), self.pool.clone(), self.sample_rate);
            let spawned = std::thread::Builder::new()
                .name("wren-disk".into())
                .spawn(move || run(receive, shared, pool, rate));
            // Tried again at the next change if the system had no thread.
            if spawned.is_ok() {
                self.plans = Some(send);
            }
        }
        if let Some(plans) = &self.plans {
            // The thread only ends when this sender is dropped.
            let _ = plans.send(plan);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ld_media::{AudioData, WavFormat, write_wav};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    const RATE: u32 = 48_000;

    /// Different at every frame and on each side.
    fn sample(channel: usize, frame: usize) -> f32 {
        ((frame % 65_521) as f32 / 65_521.0) * if channel == 0 { 0.5 } else { -0.9 }
    }

    fn long_media(frames: usize) -> Arc<LoadedMedia> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path: PathBuf = std::env::temp_dir()
            .join(format!("wren-stream-{}-{}.wav", std::process::id(), NEXT.fetch_add(1, Relaxed)));
        let channels = (0..2).map(|c| (0..frames).map(|i| sample(c, i)).collect()).collect();
        write_wav(&path, &AudioData::new(channels, RATE), WavFormat::Float32).unwrap();
        let media = LoadedMedia::load_with_limit(&path, RATE, false, 0).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(media.audio.memory().is_none());
        Arc::new(media)
    }

    fn matches(stream: &Stream, first: usize, len: usize) -> bool {
        let (mut left, mut right) = (vec![9.0; len], vec![9.0; len]);
        let complete = stream.read(first, &mut left, &mut right);
        if complete {
            let frames = stream.media.audio.frames();
            for i in 0..len {
                let expected = |c| if first + i < frames { sample(c, first + i) } else { 0.0 };
                assert_eq!((left[i], right[i]), (expected(0), expected(1)), "frame {}", first + i);
            }
        } else {
            assert!(left.iter().chain(&right).all(|s| s.is_finite()));
        }
        complete
    }

    fn plan_of(stream: &Arc<Stream>) -> Plan {
        let end = stream.media.audio.frames() as i64;
        Plan { clips: vec![PlanClip { stream: stream.clone(), reading: Reading { start: 0, end, source: 0.0, rate: 1.0 } }], loop_samples: None }
    }

    fn at(position: usize) -> Transport {
        Transport { position: position as i64, cursor: None }
    }

    fn chunks(plan: &Plan, now: Transport) -> Vec<usize> {
        wanted(plan, now, RATE).into_iter().map(|(_, chunk)| chunk).collect()
    }

    #[test]
    fn reads_ahead_in_the_order_the_audio_will_be_heard() {
        let media = long_media(CHUNK * 20 + 5);
        let stream = Arc::new(Stream::new(1, media, Pool::new(1)));
        let mut plan = plan_of(&stream);
        // Three seconds from the start of chunk 2.
        let soon = chunks(&plan, at(CHUNK * 2));
        assert_eq!(soon, [2, 3, 4, 5, 6]);
        // While stopped, the second at the cursor comes first.
        let stopped = Transport { cursor: Some((CHUNK * 10) as i64), ..at(0) };
        assert_eq!(chunks(&plan, stopped)[..2], [10, 11]);
        // Near the end of a loop, what follows the jump is read too.
        plan.loop_samples = Some((CHUNK as i64 * 8, CHUNK as i64 * 12));
        assert_eq!(chunks(&plan, at(CHUNK * 11)), [11, 8, 9, 10]);
        // Only what the clip covers, wherever in the file that is.
        plan.loop_samples = None;
        let source = (CHUNK * 7 + 1_000) as f64;
        plan.clips[0].reading = Reading { start: 1_000, end: 2_000, source, rate: 1.0 };
        assert_eq!(chunks(&plan, at(0)), [7]);
        assert!(chunks(&plan, at(2_000)).is_empty());
        // Read twice as fast, twice as much of it is needed.
        plan.clips[0].reading = Reading { start: 0, end: i64::from(RATE) * 60, source: 0.0, rate: 2.0 };
        assert_eq!(chunks(&plan, at(CHUNK)), [2, 3, 4, 5, 6, 7, 8, 9, 10]);
    }

    #[test]
    fn buffers_are_filled_and_given_up_as_the_song_moves_on() {
        let media = long_media(CHUNK * 12 + 700);
        let pool = Pool::new(6);
        let stream = Arc::new(Stream::new(1, media, pool.clone()));
        let plan = plan_of(&stream);
        let mut cache = Cache::new(pool);
        let mut catch_up = |position| while cache.fill_one(&plan, at(position), RATE) {};

        assert!(!stream.holds(0, 1));
        assert!(!matches(&stream, 100, 50));
        catch_up(0);
        assert!(stream.holds(0, CHUNK * 4));
        // Across the join between two chunks.
        assert!(matches(&stream, CHUNK - 300, 1_000));

        catch_up(CHUNK * 8);
        assert!(stream.holds(CHUNK * 8, CHUNK * 12 + 700));
        assert!(matches(&stream, CHUNK * 8 + 17, CHUNK * 2));
        // Past the end of the file is silence, not a miss.
        assert!(matches(&stream, CHUNK * 12 + 600, 400));
        // There was not room for everything: the oldest have gone.
        assert!(!stream.holds(0, 1));
        catch_up(0);
        assert!(matches(&stream, 0, CHUNK * 4));
    }

    #[test]
    fn more_files_than_buffers_neither_fail_nor_churn() {
        let pool = Pool::new(3);
        let streams: Vec<_> = (1..=2).map(|id| Arc::new(Stream::new(id, long_media(CHUNK * 8), pool.clone()))).collect();
        let mut plan = plan_of(&streams[0]);
        plan.clips.extend(plan_of(&streams[1]).clips);
        let mut cache = Cache::new(pool);
        let mut reads = 0;
        while cache.fill_one(&plan, at(0), RATE) {
            reads += 1;
            assert!(reads <= 3, "the disk thread must settle");
        }
        // The soonest are the ones kept.
        assert!(streams[0].holds(0, CHUNK) && streams[1].holds(0, CHUNK));
    }

    #[test]
    fn a_reader_never_gets_audio_that_was_being_replaced() {
        let media = long_media(CHUNK * 6);
        let pool = Pool::new(2);
        let stream = Arc::new(Stream::new(1, media, pool.clone()));
        let done = AtomicBool::new(false);
        let mut complete = 0;
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut cache = Cache::new(pool.clone());
                for round in 0..300 {
                    cache.load(round % 2, stream.clone(), (round * 5) % 6);
                }
                done.store(true, Release);
            });
            // `matches` checks every sample of a read that says it is whole.
            let mut chunk = 0;
            while !done.load(Acquire) {
                complete += usize::from(matches(&stream, chunk * CHUNK, 512));
                chunk = (chunk + 1) % 6;
            }
        });
        assert!(matches(&stream, (299 * 5 % 6) * CHUNK, 512), "{complete} reads while writing");
    }

    #[test]
    fn the_thread_starts_with_a_long_file_and_lets_go_of_it() {
        let shared = Arc::new(Shared::default());
        let mut streamer = Streamer::new(RATE, shared.clone());
        streamer.follow(Plan::default());
        assert!(streamer.plans.is_none(), "no thread for a song without long files");

        let media = long_media(CHUNK * 3);
        let stream = streamer.stream(&media);
        assert!(Arc::ptr_eq(&stream, &streamer.stream(&media)));
        streamer.follow(plan_of(&stream));
        let began = Instant::now();
        while !stream.holds(0, CHUNK * 3) {
            assert!(began.elapsed() < Duration::from_secs(10), "the disk thread did not read");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(matches(&stream, 10, 2_000));

        // Removed from the song: nothing of it is held any longer.
        let weak = Arc::downgrade(&media);
        drop((stream, media));
        streamer.follow(Plan::default());
        let began = Instant::now();
        while weak.upgrade().is_some() {
            assert!(began.elapsed() < Duration::from_secs(10), "the file was not let go");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
