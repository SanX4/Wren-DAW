//! Recording. The input callback pushes samples into a lock-free queue and a
//! writer thread streams them to disk. Nothing here depends on a real device.

use crate::processor::MAX_INPUT_CHANNELS;
use crate::shared::Shared;
use ld_core::{InputRouting, TrackId};
use ld_media::LivePeaks;
use rtrb::{Consumer, Producer};
use std::fmt;
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The input-callback side. `push` is real-time safe.
pub struct InputTap {
    channels: usize,
    capture: Producer<f32>,
    monitor: Producer<f32>,
    shared: Arc<Shared>,
}

/// Copies whole frames into a queue and returns how many did not fit.
fn push_frames<T>(ring: &mut Producer<f32>, data: &[T], channels: usize) -> usize
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let frames = data.len() / channels;
    let fits = (ring.slots() / channels).min(frames);
    if let Ok(chunk) = ring.write_chunk_uninit(fits * channels) {
        chunk.fill_from_iter(data[..fits * channels].iter().map(|&s| {
            let value = <f32 as cpal::FromSample<T>>::from_sample_(s);
            if value.is_finite() { value } else { 0.0 }
        }));
    }
    frames - fits
}

impl InputTap {
    pub fn new(channels: usize, capture: Producer<f32>, monitor: Producer<f32>, shared: Arc<Shared>) -> Self {
        // Nothing left over from an input opened before.
        for channel in 0..MAX_INPUT_CHANNELS {
            shared.take_input_peak(channel);
        }
        Self { channels: channels.max(1), capture, monitor, shared }
    }

    /// Publishes how loud each channel is, whether or not anything records or
    /// monitors it.
    fn measure<T>(&self, interleaved: &[T])
    where
        T: cpal::SizedSample,
        f32: cpal::FromSample<T>,
    {
        let mut peaks = [0.0_f32; MAX_INPUT_CHANNELS];
        for frame in interleaved.chunks_exact(self.channels) {
            for (peak, &sample) in peaks.iter_mut().zip(frame) {
                let value = <f32 as cpal::FromSample<T>>::from_sample_(sample).abs();
                if value.is_finite() {
                    *peak = peak.max(value);
                }
            }
        }
        for (channel, &peak) in peaks.iter().enumerate().take(self.channels) {
            self.shared.note_input_peak(channel, peak);
        }
    }

    pub fn push<T>(&mut self, interleaved: &[T])
    where
        T: cpal::SizedSample,
        f32: cpal::FromSample<T>,
    {
        if self.shared.capturing.load(Acquire) {
            let _ = self
                .shared
                .first_input_ns
                .compare_exchange(0, self.shared.now_ns(), Relaxed, Relaxed);
            let lost = push_frames(&mut self.capture, interleaved, self.channels);
            if lost > 0 {
                self.shared.dropped_frames.fetch_add(lost as u64, Relaxed);
            }
        }
        // Monitoring may drop audio freely, e.g. while no one is listening.
        push_frames(&mut self.monitor, interleaved, self.channels);
        self.measure(interleaved);
    }
}

#[derive(Clone, Debug)]
pub struct TakeRequest {
    pub track: TrackId,
    pub routing: InputRouting,
    pub path: PathBuf,
}

/// A take being recorded, to be drawn while it is.
#[derive(Clone)]
pub struct LiveTake {
    pub track: TrackId,
    pub path: PathBuf,
    pub sample_rate: u32,
    /// Filled by the thread that writes the file.
    pub peaks: Arc<Mutex<LivePeaks>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub track: TrackId,
    pub path: PathBuf,
    pub frames: u64,
}

#[derive(Debug)]
pub enum RecordError {
    NothingArmed,
    /// A track asks for an input the device does not have.
    NoSuchInput { channel: u16, available: usize },
    File(String),
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecordError::NothingArmed => write!(f, "arm a track to record"),
            RecordError::NoSuchInput { channel, available } => write!(
                f,
                "a track records input {}, but the device has {available}",
                channel + 1
            ),
            RecordError::File(why) => write!(f, "could not write the recording: {why}"),
        }
    }
}

impl std::error::Error for RecordError {}

struct Output {
    request: TakeRequest,
    /// Device channels written to this file.
    sources: Vec<usize>,
    writer: hound::WavWriter<BufWriter<File>>,
    frames: u64,
    peaks: Arc<Mutex<LivePeaks>>,
}

pub struct Recorder {
    live: Vec<LiveTake>,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<(Consumer<f32>, Result<Vec<Take>, RecordError>)>,
}

fn open_outputs(requests: Vec<TakeRequest>, channels: usize, sample_rate: u32) -> Result<Vec<Output>, RecordError> {
    if requests.is_empty() {
        return Err(RecordError::NothingArmed);
    }
    // All routings are checked before any file is created.
    let mut routed = Vec::new();
    for request in requests {
        let sources: Vec<usize> = match request.routing {
            InputRouting::Mono { channel } => vec![usize::from(channel)],
            InputRouting::Stereo { first_channel } => {
                vec![usize::from(first_channel), usize::from(first_channel) + 1]
            }
        };
        if let Some(&bad) = sources.iter().find(|&&c| c >= channels) {
            return Err(RecordError::NoSuchInput { channel: bad as u16, available: channels });
        }
        routed.push((request, sources));
    }

    let mut outputs: Vec<Output> = Vec::new();
    for (request, sources) in routed {
        let spec = hound::WavSpec {
            channels: sources.len() as u16,
            sample_rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        // `create_new` guarantees an earlier take is never overwritten.
        let created = File::options()
            .write(true)
            .create_new(true)
            .open(&request.path)
            .map_err(|e| e.to_string())
            .and_then(|f| hound::WavWriter::new(BufWriter::new(f), spec).map_err(|e| e.to_string()));
        match created {
            Ok(writer) => {
                let peaks = Arc::new(Mutex::new(LivePeaks::new(sources.len())));
                outputs.push(Output { request, sources, writer, frames: 0, peaks });
            }
            Err(why) => {
                for output in outputs {
                    drop(output.writer);
                    let _ = std::fs::remove_file(&output.request.path);
                }
                return Err(RecordError::File(why));
            }
        }
    }
    Ok(outputs)
}

fn write_available(
    ring: &mut Consumer<f32>,
    channels: usize,
    block: &mut Vec<f32>,
    outputs: &mut [Output],
) -> Result<usize, hound::Error> {
    let frames = (ring.slots() / channels).min(4096);
    block.resize(frames * channels, 0.0);
    if frames == 0 || ring.pop_entire_slice(block).is_err() {
        return Ok(0);
    }
    for output in outputs {
        for frame in block.chunks_exact(channels) {
            for &source in &output.sources {
                output.writer.write_sample(frame[source])?;
            }
        }
        output.frames += frames as u64;
        if let Ok(mut peaks) = output.peaks.lock() {
            peaks.push(block, channels, &output.sources);
        }
    }
    Ok(frames)
}

impl Recorder {
    /// Creates the files and starts writing whatever the tap captures. On
    /// failure the queue is handed back.
    pub fn start(
        mut ring: Consumer<f32>,
        channels: usize,
        sample_rate: u32,
        requests: Vec<TakeRequest>,
        shared: Arc<Shared>,
    ) -> Result<Recorder, (Consumer<f32>, RecordError)> {
        let channels = channels.max(1);
        let mut outputs = match open_outputs(requests, channels, sample_rate) {
            Ok(outputs) => outputs,
            Err(e) => return Err((ring, e)),
        };
        // Anything left from an earlier take is not part of this one.
        let stale = ring.slots();
        if let Ok(chunk) = ring.read_chunk(stale) {
            chunk.commit_all();
        }
        shared.dropped_frames.store(0, Relaxed);
        let live = outputs
            .iter()
            .map(|o| LiveTake { track: o.request.track, path: o.request.path.clone(), sample_rate, peaks: o.peaks.clone() })
            .collect();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut block = Vec::new();
            let mut failure = None;
            let mut flushed = Instant::now();
            let mut stop_requested: Option<Instant> = None;
            loop {
                if stop_flag.load(Acquire) && stop_requested.is_none() {
                    stop_requested = Some(Instant::now());
                }
                // Read before draining, so samples pushed before capture ended
                // are all seen by the drain below.
                let capturing = shared.capturing.load(Acquire);
                match write_available(&mut ring, channels, &mut block, &mut outputs) {
                    Ok(0) => {
                        if let Some(since) = stop_requested {
                            // The time limit covers a device that stopped calling.
                            if !capturing || since.elapsed() > Duration::from_millis(500) {
                                break;
                            }
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(_) => {
                        if stop_requested.is_some_and(|s| s.elapsed() > Duration::from_secs(2)) {
                            break;
                        }
                    }
                    Err(e) => {
                        failure = Some(RecordError::File(e.to_string()));
                        break;
                    }
                }
                // Keeps the file header current in case of a crash.
                if flushed.elapsed() > Duration::from_secs(1) {
                    flushed = Instant::now();
                    for output in &mut outputs {
                        let _ = output.writer.flush();
                    }
                }
            }

            let mut takes = Vec::new();
            for output in outputs {
                let finished = output.writer.finalize();
                if let (Err(e), None) = (finished, &failure) {
                    failure = Some(RecordError::File(e.to_string()));
                }
                if output.frames == 0 {
                    let _ = std::fs::remove_file(&output.request.path);
                } else {
                    takes.push(Take { track: output.request.track, path: output.request.path, frames: output.frames });
                }
            }
            (ring, failure.map_or(Ok(takes), Err))
        });
        Ok(Recorder { live, stop, thread })
    }

    /// The takes being recorded, to be drawn.
    pub fn live(&self) -> &[LiveTake] {
        &self.live
    }

    /// Waits for the remaining audio to reach disk. Stop the transport first.
    pub fn finish(self) -> (Option<Consumer<f32>>, Result<Vec<Take>, RecordError>) {
        self.stop.store(true, Release);
        match self.thread.join() {
            Ok((ring, result)) => (Some(ring), result),
            Err(_) => (None, Err(RecordError::File("the recording thread failed".into()))),
        }
    }
}

/// Where on the timeline the first recorded sample belongs.
///
/// A performer plays along to what they hear, which left the engine one output
/// latency after it was mixed, and the input reaches us one input latency after
/// it was played. `first_input_delay` is how long after capture began the first
/// buffer arrived. `manual_offset` moves takes earlier when positive. The
/// result can be negative.
pub fn compensated_start(
    capture_position: f64,
    first_input_delay: f64,
    input_latency: f64,
    output_latency: f64,
    manual_offset: f64,
) -> f64 {
    capture_position + first_input_delay - input_latency - output_latency - manual_offset
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ld-record-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn request(dir: &std::path::Path, name: &str, track: u64, routing: InputRouting) -> TakeRequest {
        TakeRequest { track: TrackId(track), routing, path: dir.join(name) }
    }

    #[test]
    fn each_armed_track_gets_its_own_channels() {
        let dir = temp_dir("routing");
        let shared = Arc::new(Shared::default());
        let (capture_tx, capture_rx) = RingBuffer::new(100_000);
        let (monitor_tx, _monitor_rx) = RingBuffer::new(64);
        let mut tap = InputTap::new(3, capture_tx, monitor_tx, shared.clone());

        tap.push(&[9.0_f32; 30]);
        let recorder = Recorder::start(
            capture_rx,
            3,
            48_000,
            vec![
                request(&dir, "mono.wav", 1, InputRouting::Mono { channel: 2 }),
                request(&dir, "stereo.wav", 2, InputRouting::Stereo { first_channel: 0 }),
            ],
            shared.clone(),
        )
        .map_err(|(_, e)| e)
        .unwrap();

        shared.capturing.store(true, Release);
        // Frame n carries 0.n, 0.n + 0.1 and 0.n + 0.2.
        for block in 0..200 {
            let data: Vec<f32> = (0..100)
                .flat_map(|i| {
                    let base = (block * 100 + i) as f32 * 1.0e-5;
                    [base, base + 0.1, base + 0.2]
                })
                .collect();
            tap.push(&data);
            std::thread::sleep(Duration::from_micros(200));
        }
        shared.capturing.store(false, Release);
        tap.push(&[7.0_f32; 30]);

        let live = recorder.live().to_vec();
        let (ring, takes) = recorder.finish();
        assert!(ring.is_some(), "the queue is returned for the next take");
        // What is drawn while recording is what is in the files.
        for (take, top) in live.iter().zip([0.39999, 0.19999]) {
            let peaks = take.peaks.lock().unwrap();
            assert_eq!(peaks.frames(), 20_000);
            let highest = peaks.look(0, 0.0, 20_000.0).1;
            assert!((highest - top).abs() < 1.0e-4, "{highest}");
        }
        assert_eq!(live.iter().map(|t| t.track.0).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(live[1].peaks.lock().unwrap().channels(), 2);
        let takes = takes.unwrap();
        assert_eq!(takes.iter().map(|t| t.frames).collect::<Vec<_>>(), vec![20_000, 20_000]);
        assert_eq!(shared.dropped_frames.load(Relaxed), 0);

        let mono = ld_media::decode_file(&dir.join("mono.wav")).unwrap();
        let stereo = ld_media::decode_file(&dir.join("stereo.wav")).unwrap();
        assert_eq!((mono.channel_count(), stereo.channel_count()), (1, 2));
        for n in [0, 1, 12_345, 19_999] {
            let base = n as f32 * 1.0e-5;
            assert!((mono.left()[n] - (base + 0.2)).abs() < 1.0e-6, "frame {n}");
            assert!((stereo.left()[n] - base).abs() < 1.0e-6);
            assert!((stereo.right()[n] - (base + 0.1)).abs() < 1.0e-6);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bad_requests_create_no_files_and_never_overwrite() {
        let dir = temp_dir("errors");
        let shared = Arc::new(Shared::default());
        let (_tx, rx) = RingBuffer::<f32>::new(64);
        let requests = vec![
            request(&dir, "ok.wav", 1, InputRouting::Mono { channel: 0 }),
            request(&dir, "bad.wav", 2, InputRouting::Stereo { first_channel: 1 }),
        ];
        let Err((rx, error)) = Recorder::start(rx, 2, 48_000, requests, shared.clone()) else {
            panic!("channel 3 does not exist")
        };
        assert!(matches!(error, RecordError::NoSuchInput { channel: 2, available: 2 }));
        assert!(!dir.join("ok.wav").exists());

        std::fs::write(dir.join("old.wav"), b"precious").unwrap();
        let requests = vec![request(&dir, "old.wav", 1, InputRouting::Mono { channel: 0 })];
        assert!(Recorder::start(rx, 2, 48_000, requests, shared).is_err());
        assert_eq!(std::fs::read(dir.join("old.wav")).unwrap(), b"precious");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_take_with_no_audio_leaves_nothing_behind() {
        let dir = temp_dir("empty");
        let (_tx, rx) = RingBuffer::<f32>::new(64);
        let requests = vec![request(&dir, "a.wav", 1, InputRouting::Mono { channel: 0 })];
        let recorder = Recorder::start(rx, 1, 48_000, requests, Arc::default()).map_err(|(_, e)| e).unwrap();
        assert_eq!(recorder.finish().1.unwrap(), Vec::new());
        assert!(!dir.join("a.wav").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_full_queue_counts_lost_frames_and_keeps_frames_whole() {
        let shared = Arc::new(Shared::default());
        let (capture_tx, mut capture_rx) = RingBuffer::new(7);
        let (monitor_tx, _monitor_rx) = RingBuffer::new(7);
        let mut tap = InputTap::new(2, capture_tx, monitor_tx, shared.clone());
        shared.capturing.store(true, Release);
        tap.push(&[1.0_f32, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
        assert_eq!(capture_rx.slots(), 6);
        assert_eq!(shared.dropped_frames.load(Relaxed), 1);
        assert_eq!(capture_rx.pop().unwrap(), 1.0);
    }

    #[test]
    fn each_input_channels_loudest_sample_is_published_once() {
        let shared = Arc::new(Shared::default());
        shared.note_input_peak(1, 0.9);
        let (capture_tx, _capture_rx) = RingBuffer::new(64);
        let (monitor_tx, _monitor_rx) = RingBuffer::new(64);
        let mut tap = InputTap::new(2, capture_tx, monitor_tx, shared.clone());
        assert_eq!(shared.take_input_peak(1), 0.0, "nothing from an input opened before");
        tap.push(&[0.25_f32, -0.5, -0.75, f32::NAN]);
        tap.push(&[0.1_f32, 0.2]);
        assert_eq!(shared.take_input_peak(0), 0.75);
        assert_eq!(shared.take_input_peak(1), 0.5);
        assert_eq!(shared.take_input_peak(0), 0.0);
        assert_eq!(shared.take_input_peak(1_000), 0.0);
    }

    #[test]
    fn latency_compensation_moves_takes_earlier() {
        let start = compensated_start(10.0, 0.004, 0.010, 0.020, 0.001);
        assert!((start - 9.973).abs() < 1.0e-9);
    }
}
