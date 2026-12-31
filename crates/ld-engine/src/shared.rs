use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::*};
use crate::practice::{PracticeClick, PracticeState};
use crate::processor::MAX_INPUT_CHANNELS;
use std::time::{Duration, Instant};

/// State the audio callbacks publish for the UI and recorder to read.
pub struct Shared {
    epoch: Instant,
    pub(crate) position: AtomicI64,
    /// The edit cursor, which playing will start from; negative if not known.
    pub(crate) cursor: AtomicI64,
    /// Blocks in which a long file had not been read from disk in time.
    pub(crate) disk_misses: AtomicU64,
    pub(crate) playing: AtomicBool,
    /// While set, the input callback hands its samples to the recorder.
    pub(crate) capturing: AtomicBool,
    /// Timeline position, in samples, when capture began.
    pub(crate) capture_start: AtomicI64,
    /// When capture was switched on, in nanoseconds since `epoch`.
    pub(crate) capture_start_ns: AtomicU64,
    /// When the first captured input buffer arrived; zero until then.
    pub(crate) first_input_ns: AtomicU64,
    pub(crate) input_latency_ns: AtomicU64,
    pub(crate) output_latency_ns: AtomicU64,
    /// Samples by which plugins delay the mix.
    pub(crate) plugin_latency: AtomicU64,
    /// Input frames lost because the recorder could not keep up.
    pub(crate) dropped_frames: AtomicU64,
    pub(crate) load_permille: AtomicU32,
    pub(crate) buffer_frames: AtomicU32,
    /// Frames of live input waiting between two devices with their own clocks.
    pub(crate) monitor_queue: AtomicU32,
    /// The beat of the count-in being heard, from 1; 0 when there is none.
    pub(crate) count_in_beat: AtomicU32,
    pub(crate) callbacks: AtomicU64,
    /// Times the playhead has gone back round the loop since the engine started.
    pub(crate) loop_wraps: AtomicU64,
    /// The value `loop_wraps` took when a graph waiting for the loop last took
    /// over; 0 before any has.
    pub(crate) loop_switched_at: AtomicU64,
    /// Times round the loop since the recording began.
    pub(crate) capture_laps: AtomicU32,
    /// The loudest sample of each input channel since it was last asked for,
    /// as `f32` bits. These are never negative, so the bits order as the
    /// values do.
    input_peaks: [AtomicU32; MAX_INPUT_CHANNELS],
    practice_running: AtomicBool,
    practice_at_target: AtomicBool,
    /// `f64` bits.
    practice_bpm: AtomicU64,
    practice_beats: AtomicU64,
    practice_beat_in_bar: AtomicU32,
    practice_bar: AtomicU64,
    /// `f64` bits.
    practice_until_step: AtomicU64,
    /// `f64` bits.
    practice_elapsed: AtomicU64,
}

/// The longest delay a driver can report and be believed. Some hand out figures
/// that are hours or days long: a capture time of zero, for one, makes the delay
/// the time since the computer was switched on.
const MOST_LATENCY: Duration = Duration::from_secs(2);

/// Keeps the last believable figure: an impossible one would be shown, and would
/// put a recording far from where it was played.
fn store_latency(slot: &AtomicU64, latency: Duration) {
    if latency <= MOST_LATENCY {
        slot.store(latency.as_nanos() as u64, Relaxed);
    }
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            position: AtomicI64::new(0),
            cursor: AtomicI64::new(-1),
            disk_misses: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            capturing: AtomicBool::new(false),
            capture_start: AtomicI64::new(0),
            capture_start_ns: AtomicU64::new(0),
            first_input_ns: AtomicU64::new(0),
            input_latency_ns: AtomicU64::new(0),
            output_latency_ns: AtomicU64::new(0),
            plugin_latency: AtomicU64::new(0),
            dropped_frames: AtomicU64::new(0),
            load_permille: AtomicU32::new(0),
            buffer_frames: AtomicU32::new(0),
            monitor_queue: AtomicU32::new(0),
            count_in_beat: AtomicU32::new(0),
            callbacks: AtomicU64::new(0),
            loop_wraps: AtomicU64::new(0),
            loop_switched_at: AtomicU64::new(0),
            capture_laps: AtomicU32::new(0),
            input_peaks: std::array::from_fn(|_| AtomicU32::new(0)),
            practice_running: AtomicBool::new(false),
            practice_at_target: AtomicBool::new(false),
            practice_bpm: AtomicU64::new(100.0_f64.to_bits()),
            practice_beats: AtomicU64::new(0),
            practice_beat_in_bar: AtomicU32::new(0),
            practice_bar: AtomicU64::new(0),
            practice_until_step: AtomicU64::new(0),
            practice_elapsed: AtomicU64::new(0),
        }
    }
}

impl Shared {
    /// Nanoseconds since the engine started. Cheap and safe in callbacks.
    pub(crate) fn now_ns(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(u64::MAX).max(1)
    }

    /// Share of the available time the output callback is using, from 0 to 1.
    pub fn cpu_load(&self) -> f32 {
        self.load_permille.load(Relaxed) as f32 / 1000.0
    }

    /// Times the playhead has gone back round the loop since the engine
    /// started: a graph sent with [`Controller::update_at_loop`] takes over at
    /// one of these.
    ///
    /// [`Controller::update_at_loop`]: crate::Controller::update_at_loop
    pub fn loop_wraps(&self) -> u64 {
        self.loop_wraps.load(Acquire)
    }

    /// The value [`Shared::loop_wraps`] took when a graph sent with
    /// [`Controller::update_at_loop`] last took over going round the loop, or
    /// 0 if none has: what the Speed Trainer goes by to know which time round
    /// played at which speed.
    ///
    /// [`Controller::update_at_loop`]: crate::Controller::update_at_loop
    pub fn loop_switched_at(&self) -> u64 {
        self.loop_switched_at.load(Acquire)
    }

    /// Times playing has gone back round the loop since the recording that is
    /// running, or that ran last, began. Notes recorded round the loop say
    /// which time round they were played in.
    pub fn capture_laps(&self) -> u32 {
        self.capture_laps.load(Acquire)
    }

    /// Frames in the most recent output callback.
    pub fn buffer_frames(&self) -> u32 {
        self.buffer_frames.load(Relaxed)
    }

    /// Frames by which live input waits for an output that runs on another
    /// clock; zero with one clock or no input.
    pub fn monitor_queue(&self) -> u32 {
        self.monitor_queue.load(Relaxed)
    }

    /// Notes a sample level that has arrived on an input channel. Real-time
    /// safe.
    pub(crate) fn note_input_peak(&self, channel: usize, level: f32) {
        if let Some(peak) = self.input_peaks.get(channel) {
            peak.fetch_max(level.abs().to_bits(), Relaxed);
        }
    }

    /// The loudest an input channel has been since the last call, 1.0 being
    /// full scale. Zero while no input is open.
    pub fn take_input_peak(&self, channel: usize) -> f32 {
        self.input_peaks.get(channel).map_or(0.0, |p| f32::from_bits(p.swap(0, Relaxed)))
    }

    /// How often a part of a long file was not read from disk in time to be
    /// heard.
    pub fn disk_misses(&self) -> u64 {
        self.disk_misses.load(Relaxed)
    }

    /// How many output callbacks have run.
    pub fn callbacks(&self) -> u64 {
        self.callbacks.load(Relaxed)
    }

    /// Samples by which plugins delay the mix, at the engine's rate.
    pub fn plugin_latency(&self) -> u64 {
        self.plugin_latency.load(Relaxed)
    }

    /// Takes the delay the input's driver reports.
    pub(crate) fn report_input_latency(&self, latency: Duration) {
        store_latency(&self.input_latency_ns, latency);
    }

    /// Takes the delay the output's driver reports.
    pub(crate) fn report_output_latency(&self, latency: Duration) {
        store_latency(&self.output_latency_ns, latency);
    }

    /// Reported `(input, output)` latency in seconds.
    pub fn latency(&self) -> (f64, f64) {
        (
            self.input_latency_ns.load(Relaxed) as f64 * 1.0e-9,
            self.output_latency_ns.load(Relaxed) as f64 * 1.0e-9,
        )
    }

    pub(crate) fn publish_practice(&self, click: &PracticeClick) {
        self.practice_running.store(click.running, Relaxed);
        self.practice_at_target.store(click.at_target, Relaxed);
        self.practice_bpm.store(click.bpm.to_bits(), Relaxed);
        self.practice_beat_in_bar.store(click.beat_in_bar(), Relaxed);
        self.practice_bar.store(click.bar, Relaxed);
        self.practice_until_step.store(click.until_step().to_bits(), Relaxed);
        self.practice_elapsed.store(click.elapsed().to_bits(), Relaxed);
        self.practice_beats.store(click.beats, Release);
    }

    /// The practice metronome as of the last audio callback.
    pub fn practice(&self) -> PracticeState {
        let beats = self.practice_beats.load(Acquire);
        PracticeState {
            running: self.practice_running.load(Relaxed),
            bpm: f64::from_bits(self.practice_bpm.load(Relaxed)),
            beats,
            beat_in_bar: self.practice_beat_in_bar.load(Relaxed),
            bar: self.practice_bar.load(Relaxed),
            at_target: self.practice_at_target.load(Relaxed),
            until_step: f64::from_bits(self.practice_until_step.load(Relaxed)),
            elapsed: f64::from_bits(self.practice_elapsed.load(Relaxed)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delay_no_driver_could_have_is_not_believed() {
        let shared = Shared::default();
        shared.report_input_latency(Duration::from_millis(6));
        shared.report_output_latency(Duration::from_millis(9));
        // A capture time of zero makes the delay the time since the computer
        // was switched on.
        shared.report_input_latency(Duration::from_secs(209_070));
        shared.report_output_latency(Duration::from_secs(44_739));
        let kept = |slot: &AtomicU64| Duration::from_nanos(slot.load(Relaxed));
        assert_eq!(kept(&shared.input_latency_ns), Duration::from_millis(6), "the last believable figure stands");
        assert_eq!(kept(&shared.output_latency_ns), Duration::from_millis(9));
        // A large buffer on a slow device is still believed.
        shared.report_output_latency(Duration::from_millis(800));
        assert_eq!(kept(&shared.output_latency_ns), Duration::from_millis(800));
    }
}
