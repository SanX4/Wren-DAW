//! Live input from a device that has its own clock, kept close behind the
//! output.
//!
//! Two devices never run at quite the same speed, so input either piles up,
//! which is heard as delay, or runs out, which is heard as a gap. Only a small
//! margin is left waiting here, and the input is read a shade faster or slower
//! to hold it there. The margin grows if it proves too small for how unevenly
//! this input arrives. Runs on the audio thread: nothing allocates after `new`.

use rtrb::Consumer;

/// The margin to start with, in frames, unless the output buffer is longer.
const FIRST_MARGIN: usize = 64;
/// The margin never grows past this.
const MAX_MARGIN: usize = 2_048;
/// With this much more than wanted waiting, input is thrown away at once.
const MAX_EXCESS: usize = 2_048;
/// The most the input is sped up or slowed down: 0.1%, under 2 cents.
const MAX_CORRECTION: f64 = 0.001;
/// A surplus or shortage is worked off over about this long.
const CORRECTION_SECONDS: f64 = 2.0;

pub(crate) struct Follower {
    /// The last four input frames taken, for interpolating between the middle
    /// two.
    history: Box<[f32]>,
    channels: usize,
    /// Input frames taken for each output frame.
    ratio: f64,
    /// How far the next output frame is between the middle two of `history`.
    position: f64,
    /// Frames to leave waiting after a read.
    margin: usize,
    /// Waiting for enough input to start, or to start again.
    filling: bool,
    /// The fewest frames left waiting after a read, in this window.
    lowest: usize,
    /// Output frames in this window, and reads, and frames waiting at them.
    elapsed: usize,
    reads: usize,
    waited: usize,
    /// Frames waiting at a read, on average over the last window.
    queued: usize,
}

impl Follower {
    pub(crate) fn new(channels: usize) -> Self {
        Self {
            history: vec![0.0; 4 * channels].into_boxed_slice(),
            channels,
            ratio: 1.0,
            position: 0.0,
            margin: 0,
            filling: true,
            lowest: usize::MAX,
            elapsed: 0,
            reads: 0,
            waited: 0,
            queued: 0,
        }
    }

    /// How long input waits here, in frames.
    pub(crate) fn queued(&self) -> usize {
        self.queued
    }

    /// Fills `out`, interleaved, from `ring`. `buffer` is the output device's
    /// buffer, in frames. False if there is not enough input yet.
    pub(crate) fn read(&mut self, ring: &mut Consumer<f32>, out: &mut [f32], buffer: usize, rate: u32) -> bool {
        let channels = self.channels;
        let frames = out.len() / channels;
        let block = buffer.max(frames);
        if self.margin == 0 {
            self.margin = block.max(FIRST_MARGIN);
        }
        let mut waiting = ring.slots() / channels;
        let wanted = block + self.margin;
        if self.filling {
            if waiting < wanted {
                self.queued = 0;
                return false;
            }
            waiting -= skip(ring, waiting - wanted, channels);
            self.start(ring);
        } else if waiting > wanted + MAX_EXCESS {
            waiting -= skip(ring, waiting - wanted, channels);
        }
        // How many frames this block steps past.
        let need = (self.position + frames as f64 * self.ratio) as usize;
        if waiting < need {
            // Ran dry: leave more waiting from now on.
            self.margin = (self.margin + block.max(FIRST_MARGIN)).min(MAX_MARGIN);
            self.filling = true;
            self.ratio = 1.0;
            self.queued = 0;
            return false;
        }
        let Ok(chunk) = ring.read_chunk(need * channels) else { return false };
        let (first, second) = chunk.as_slices();
        let sample = |i: usize| if i < first.len() { first[i] } else { second[i - first.len()] };
        let mut taken = 0;
        for frame in out.chunks_exact_mut(channels) {
            self.position += self.ratio;
            while self.position >= 1.0 && taken < need {
                self.history.copy_within(channels.., 0);
                for (c, newest) in self.history[3 * channels..].iter_mut().enumerate() {
                    *newest = sample(taken * channels + c);
                }
                taken += 1;
                self.position -= 1.0;
            }
            let t = self.position.min(1.0) as f32;
            for (c, value) in frame.iter_mut().enumerate() {
                let [a, b, d, e] = std::array::from_fn(|n| self.history[n * channels + c]);
                *value = between(a, b, d, e, t);
            }
        }
        chunk.commit_all();
        self.measure(ring, waiting, waiting - need, frames, block, rate);
        true
    }

    /// Starts from the next input frame, as if it had been there all along.
    fn start(&mut self, ring: &mut Consumer<f32>) {
        if let Ok(chunk) = ring.read_chunk(self.channels) {
            // Looked at only: dropping the chunk leaves it in the ring.
            let (first, second) = chunk.as_slices();
            for (i, &value) in first.iter().chain(second).enumerate() {
                for n in 0..4 {
                    self.history[n * self.channels + i] = value;
                }
            }
        }
        self.filling = false;
        self.position = 0.0;
        self.lowest = usize::MAX;
        (self.elapsed, self.reads, self.waited) = (0, 0, 0);
    }

    /// Takes note of how much was waiting, and twice a second corrects the
    /// speed.
    fn measure(&mut self, ring: &mut Consumer<f32>, before: usize, after: usize, frames: usize, block: usize, rate: u32) {
        self.lowest = self.lowest.min(after);
        self.elapsed += frames;
        self.reads += 1;
        self.waited += before;
        if self.queued == 0 {
            self.queued = before;
        }
        if self.elapsed < rate as usize / 2 {
            return;
        }
        self.queued = self.waited / self.reads;
        let excess = self.lowest as isize - self.margin as isize;
        if excess > (block + self.margin) as isize {
            // Never needed in the whole window, so safe to drop.
            let dropped = skip(ring, excess as usize, self.channels);
            self.queued = self.queued.saturating_sub(dropped);
            self.ratio = 1.0;
        } else {
            let correction = excess as f64 / (f64::from(rate) * CORRECTION_SECONDS);
            self.ratio = 1.0 + correction.clamp(-MAX_CORRECTION, MAX_CORRECTION);
        }
        self.lowest = usize::MAX;
        (self.elapsed, self.reads, self.waited) = (0, 0, 0);
    }
}

/// Throws away up to `frames` of input, and returns how many.
fn skip(ring: &mut Consumer<f32>, frames: usize, channels: usize) -> usize {
    let frames = frames.min(ring.slots() / channels);
    if let Ok(chunk) = ring.read_chunk(frames * channels) {
        chunk.commit_all();
    }
    frames
}

/// The value `t` of the way from `b` to `c`, on a smooth curve through all
/// four (Catmull-Rom).
fn between(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    const RATE: u32 = 48_000;

    struct Run {
        /// Gaps heard after the first ten seconds.
        late_gaps: usize,
        /// Longest wait in the last ten seconds, on average, in frames.
        queued: usize,
        /// Largest step between neighbouring output samples with no gap.
        step: f32,
    }

    /// Plays a minute with an input clock `ppm` away from the output's,
    /// delivering `packet` frames at a time into an output buffer of `buffer`.
    /// Each callback runs up to `late` seconds after its time.
    fn run(ppm: f64, packet: usize, buffer: usize, late: f64) -> Run {
        let (mut tx, mut rx) = RingBuffer::new(65_536);
        let mut follower = Follower::new(1);
        let mut out = vec![0.0; buffer];
        let packet_time = packet as f64 / (f64::from(RATE) * (1.0 + ppm * 1.0e-6));
        let buffer_time = buffer as f64 / f64::from(RATE);
        let (mut next_in, mut next_out, mut sent) = (packet_time, 0.37 * buffer_time, 0_u64);
        let mut result = Run { late_gaps: 0, queued: 0, step: 0.0 };
        let mut last: Option<f32> = None;
        // A fixed scramble, so that every run is the same.
        let mut seed = 1_u32;
        let mut delay = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            late * f64::from(seed >> 16) / 65_536.0
        };
        let (mut in_late, mut out_late) = (delay(), delay());
        while next_out < 60.0 {
            if next_in + in_late <= next_out + out_late {
                for _ in 0..packet {
                    let phase = sent as f64 * 440.0 / f64::from(RATE);
                    tx.push((phase * std::f64::consts::TAU).sin() as f32).unwrap();
                    sent += 1;
                }
                next_in += packet_time;
                in_late = delay();
                continue;
            }
            if follower.read(&mut rx, &mut out, buffer, RATE) {
                for &value in &out {
                    if let Some(before) = last.filter(|_| next_out > 10.0) {
                        result.step = result.step.max((value - before).abs());
                    }
                    last = Some(value);
                }
                if next_out > 50.0 {
                    result.queued = result.queued.max(follower.queued());
                }
            } else {
                last = None;
                if next_out > 10.0 {
                    result.late_gaps += 1;
                }
            }
            next_out += buffer_time;
            out_late = delay();
        }
        result
    }

    #[test]
    fn two_clocks_stay_close_without_gaps() {
        // Interfaces are usually within 100 parts per million of each other.
        for ppm in [-300.0, -60.0, 0.0, 60.0, 300.0] {
            for (packet, buffer) in [(96, 96), (144, 96), (96, 144), (480, 480)] {
                let result = run(ppm, packet, buffer, 0.0);
                let case = format!("{ppm} ppm, {packet} in, {buffer} out");
                // The margin may still be settling when the clocks are close.
                assert!(result.late_gaps <= 2, "{case}: {} gaps", result.late_gaps);
                let most = 2 * packet.max(buffer) + 2 * buffer.max(FIRST_MARGIN);
                assert!(result.queued <= most, "{case}: {} frames wait", result.queued);
                // A 440 Hz sine moves at most 0.058 a sample.
                assert!(result.step < 0.062, "{case}: a step of {}", result.step);
            }
        }
    }

    #[test]
    fn callbacks_that_run_late_widen_the_margin_until_the_gaps_stop() {
        for ppm in [-100.0, 100.0] {
            let result = run(ppm, 96, 96, 0.003);
            assert!(result.late_gaps <= 2, "{ppm} ppm: {} gaps", result.late_gaps);
            // Still far less than the 2048 frames it may never pass.
            assert!(result.queued <= 768, "{ppm} ppm: {} frames wait", result.queued);
        }
    }

    #[test]
    fn input_that_piled_up_before_starting_is_dropped() {
        let (mut tx, mut rx) = RingBuffer::new(8_192);
        for i in 0..4_000 {
            tx.push(i as f32).unwrap();
        }
        let mut follower = Follower::new(1);
        let mut out = vec![0.0; 96];
        assert!(follower.read(&mut rx, &mut out, 96, RATE));
        // One buffer and the margin are kept: 4000 - 96 - 96.
        assert_eq!(out[0], 3_808.0);
        assert!(follower.queued() <= 192);
    }

    #[test]
    fn channels_are_kept_apart() {
        let (mut tx, mut rx) = RingBuffer::new(8_192);
        for _ in 0..400 {
            tx.push(0.25).unwrap();
            tx.push(-0.5).unwrap();
        }
        let mut follower = Follower::new(2);
        let mut out = vec![0.0; 128];
        assert!(follower.read(&mut rx, &mut out, 64, RATE));
        assert!(out.chunks(2).all(|f| (f[0] - 0.25).abs() < 1.0e-6 && (f[1] + 0.5).abs() < 1.0e-6));
    }

    #[test]
    fn nothing_is_heard_until_enough_has_arrived() {
        let (mut tx, mut rx) = RingBuffer::new(1_024);
        let mut follower = Follower::new(1);
        let mut out = vec![0.0; 64];
        for _ in 0..127 {
            tx.push(1.0).unwrap();
        }
        assert!(!follower.read(&mut rx, &mut out, 64, RATE));
        tx.push(1.0).unwrap();
        assert!(follower.read(&mut rx, &mut out, 64, RATE));
    }
}
