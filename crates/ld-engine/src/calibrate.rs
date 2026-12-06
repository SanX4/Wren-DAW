//! Measuring how late recordings land, with a cable from an output back to an
//! input.
//!
//! In calibration mode the engine plays a few short clicks in place of
//! everything else. They are recorded as any take is, and placed on the
//! timeline by the same sums. How far from where they were played they come to
//! lie is what the driver's own figures leave out.

use crate::record::Take;

/// When each click starts, in seconds. They are unevenly spaced, so that only
/// the right delay lines all of them up.
const CLICKS: [f64; 4] = [0.30, 0.55, 0.91, 1.17];
const CLICK_SECONDS: f64 = 0.01;
/// A click sweeps between these pitches, which makes its start easy to place.
const LOW_HZ: f64 = 1_000.0;
const HIGH_HZ: f64 = 6_000.0;
/// How loud a click is played: -12 dB.
const LEVEL: f64 = 0.25;
/// The range of delays looked for, in seconds. It is negative when a driver
/// reports more delay than it has.
const EARLIEST: f64 = -0.3;
const LATEST: f64 = 0.5;
/// How far into the timeline a test has to be recorded.
pub const SECONDS: f64 = 2.2;
/// A click quieter than this was not heard: -50 dB. It keeps the faint leak
/// from output to input inside an interface from passing for the cable.
const QUIETEST: f32 = 0.003;
/// How much like a click what is recorded must be, from 0 to 1.
const ALIKE: f64 = 0.5;
/// The clicks must agree on the delay this closely, in seconds.
const AGREE: f64 = 0.001;

/// The click that starts at zero, `time` seconds in.
fn click(time: f64) -> f32 {
    if !(0.0..CLICK_SECONDS).contains(&time) {
        return 0.0;
    }
    let window = 0.5 - 0.5 * (std::f64::consts::TAU * time / CLICK_SECONDS).cos();
    let phase = std::f64::consts::TAU * (LOW_HZ * time + (HIGH_HZ - LOW_HZ) * time * time / (2.0 * CLICK_SECONDS));
    (LEVEL * window * phase.sin()) as f32
}

/// What calibration mode plays at a position on the timeline. Real-time safe.
pub(crate) fn signal(position: i64, rate: u32) -> f32 {
    let time = position as f64 / f64::from(rate.max(1));
    CLICKS.iter().map(|&start| click(time - start)).sum()
}

/// How late the clicks are in `recorded`, in seconds, where `start` is the
/// place on the timeline given to its first sample. `None` if they are not all
/// there, or do not agree.
fn find_delay(recorded: &[f32], rate: u32, start: f64) -> Option<f64> {
    let rate = f64::from(rate);
    if !recorded.iter().any(|s| s.abs() >= QUIETEST) {
        return None;
    }
    let template: Vec<f32> = (0..(CLICK_SECONDS * rate) as usize).map(|i| click(i as f64 / rate)).collect();
    let length = template.len();
    let template_energy: f64 = template.iter().map(|&v| f64::from(v) * f64::from(v)).sum();
    if length == 0 || recorded.len() < length {
        return None;
    }
    // The sum of squares up to each sample, for the energy of any stretch.
    let mut energy = Vec::with_capacity(recorded.len() + 1);
    energy.push(0.0_f64);
    for &sample in recorded {
        let last = energy[energy.len() - 1];
        energy.push(last + f64::from(sample) * f64::from(sample));
    }
    // How much like a click the stretch starting at `at` is.
    let alike = |at: i64| -> f64 {
        let Ok(at) = usize::try_from(at) else { return 0.0 };
        if at + length > recorded.len() {
            return 0.0;
        }
        let window = energy[at + length] - energy[at];
        if window <= 1.0e-9 {
            return 0.0;
        }
        let dot: f64 = recorded[at..at + length].iter().zip(&template).map(|(&a, &b)| f64::from(a) * f64::from(b)).sum();
        // A cable or an interface may turn the signal upside down.
        (dot / (window * template_energy).sqrt()).abs()
    };

    // Where each click would be if nothing were left over.
    let expected = CLICKS.map(|click| (click - start) * rate);
    let near = expected.map(|at| at.round() as i64);
    // First the delay at which all the clicks together fit best...
    let rough = ((EARLIEST * rate) as i64..=(LATEST * rate) as i64)
        .map(|lag| (lag, near.iter().map(|&at| alike(at + lag)).sum::<f64>()))
        .max_by(|a, b| a.1.total_cmp(&b.1))?
        .0;
    // ...then each click's own place close to it.
    let reach = (AGREE * rate) as i64;
    let mut delays = [0.0; CLICKS.len()];
    for ((delay, &at), &exact) in delays.iter_mut().zip(&near).zip(&expected) {
        let (found, score) = (at + rough - reach..=at + rough + reach)
            .map(|place| (place, alike(place)))
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        if score < ALIKE {
            return None;
        }
        let first = usize::try_from(found).ok()?;
        if !recorded.get(first..first + length)?.iter().any(|s| s.abs() >= QUIETEST) {
            return None;
        }
        *delay = (found as f64 - exact) / rate;
    }
    delays.sort_by(f64::total_cmp);
    if delays[delays.len() - 1] - delays[0] > AGREE {
        return None;
    }
    Some((delays[1] + delays[2]) / 2.0)
}

/// Reads a test take, which has one channel, and measures it. `None` if the
/// clicks are not in it.
pub(crate) fn heard(takes: &[Take], start: f64) -> Result<Option<f64>, String> {
    let Some(take) = takes.first() else { return Ok(None) };
    let audio = ld_media::decode_file(&take.path).map_err(|e| e.to_string())?;
    Ok(find_delay(audio.left(), audio.sample_rate(), start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{LiveOptions, engine};
    use crate::library::{LoadedMedia, MediaLibrary};
    use crate::record::{InputTap, Recorder, TakeRequest, compensated_start};
    use ld_core::{InputRouting, Project, TrackId};
    use ld_media::AudioData;
    use rtrb::RingBuffer;
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering::Relaxed;

    const RATE: u32 = 48_000;

    /// A repeatable hiss between -`level` and `level`.
    fn noise(count: usize, level: f32) -> Vec<f32> {
        let mut state = 0x2545_f491_u32;
        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state as f32 / u32::MAX as f32 * 2.0 - 1.0) * level
            })
            .collect()
    }

    /// What an input would record: the clicks `delay` seconds late, `gain`
    /// times as loud, in a take whose first sample belongs at `start`.
    fn recording(rate: u32, start: f64, delay: f64, gain: f32, hiss: f32) -> Vec<f32> {
        let mut out = noise((f64::from(rate) * (SECONDS + 0.1)) as usize, hiss);
        for (i, sample) in out.iter_mut().enumerate() {
            let time = start + i as f64 / f64::from(rate) - delay;
            *sample += gain * CLICKS.iter().map(|&c| click(time - c)).sum::<f32>();
        }
        out
    }

    #[test]
    fn the_delay_is_found_early_or_late_quiet_or_upside_down() {
        for (rate, start, delay, gain, hiss) in [
            (48_000, -0.012, 0.0, 1.0, 0.0),
            (48_000, -0.012, 0.0237, 0.9, 0.002),
            (44_100, 0.003, 0.4, -0.5, 0.004),
            (96_000, -0.3, -0.006, 0.05, 0.001),
            // Too loud for the input, and cut off.
            (48_000, 0.0, 0.011, 4.0, 0.0),
        ] {
            let mut take = recording(rate, start, delay, gain, hiss);
            take.iter_mut().for_each(|s| *s = s.clamp(-0.5, 0.5));
            let found = find_delay(&take, rate, start).unwrap_or_else(|| panic!("nothing found for {delay}"));
            assert!((found - delay).abs() < 2.0 / f64::from(rate), "{found} for {delay} at {rate}");
        }
    }

    #[test]
    fn silence_noise_a_faint_leak_and_other_sounds_measure_nothing() {
        let length = (f64::from(RATE) * SECONDS) as usize;
        assert_eq!(find_delay(&vec![0.0; length], RATE, 0.0), None);
        assert_eq!(find_delay(&noise(length, 0.5), RATE, 0.0), None);
        // The clicks are there, but 60 dB down: crosstalk, not a cable.
        assert_eq!(find_delay(&recording(RATE, 0.0, 0.01, 0.001, 0.0), RATE, 0.0), None);
        let tone: Vec<f32> =
            (0..length).map(|i| 0.5 * (i as f32 * 2_000.0 * std::f32::consts::TAU / RATE as f32).sin()).collect();
        assert_eq!(find_delay(&tone, RATE, 0.0), None);
        // Only some of the clicks: the cable was pulled part way through.
        let mut half = recording(RATE, 0.0, 0.01, 1.0, 0.0);
        half[(0.7 * f64::from(RATE)) as usize..].fill(0.0);
        assert_eq!(find_delay(&half, RATE, 0.0), None);
        assert_eq!(find_delay(&[], RATE, 0.0), None);
    }

    fn level(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    /// The engine, the input callback and the recorder, with a delay line for
    /// the cable.
    #[test]
    fn a_test_through_a_made_up_cable_measures_its_length() {
        const BLOCK: usize = 480;
        const CABLE: usize = 1_234;
        let folder = std::env::temp_dir().join(format!("wren-calibrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();

        // A song with a loud item and a loop, none of which may be heard.
        let file = PathBuf::from("song.wav");
        let mut library = MediaLibrary::new(RATE);
        library.insert(file.clone(), LoadedMedia::new(AudioData::new(vec![vec![0.7; RATE as usize * 4]], RATE), RATE));
        let mut project = Project::default();
        let track = project.add_track("");
        let media = project.add_media(file, 4.0, 1, RATE);
        project.add_audio_clip(track, media, 0.0).unwrap();
        project.loop_region = Some(ld_core::Region::new(0.0, 0.5));
        project.loop_enabled = true;

        let (mut controller, mut processor) = engine(RATE);
        assert!(controller.update(&project, &library, LiveOptions::default()));
        let shared = controller.shared().clone();
        let (capture_tx, capture_rx) = RingBuffer::new(RATE as usize * 4);
        let (monitor_tx, _monitor_rx) = RingBuffer::new(64);
        let mut tap = InputTap::new(1, capture_tx, monitor_tx, shared.clone());
        let path = folder.join("test.wav");
        let request = TakeRequest { track: TrackId(0), routing: InputRouting::Mono { channel: 0 }, path };
        let recorder = Recorder::start(capture_rx, 1, RATE, vec![request], shared.clone()).map_err(|(_, e)| e).unwrap();

        assert!(controller.set_calibrating(true));
        controller.seek(0.0);
        assert!(controller.record());
        let (mut left, mut right) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        let mut cable: VecDeque<f32> = std::iter::repeat_n(0.0, CABLE).collect();
        let mut played = Vec::new();
        while controller.position() < SECONDS {
            processor.process(&mut left, &mut right);
            assert_eq!(left, right, "either output can feed the cable");
            played.extend_from_slice(&left);
            cable.extend(left.iter().copied());
            let arrived: Vec<f32> = cable.drain(..BLOCK).collect();
            tap.push(&arrived);
            assert!(played.len() < RATE as usize * 5, "the playhead went round the loop");
        }
        controller.stop();
        processor.process(&mut left, &mut right);
        assert_eq!(level(&left), 0.0);
        let takes = recorder.finish().1.unwrap();
        for (i, &sample) in played.iter().enumerate() {
            assert_eq!(sample, signal(i as i64, RATE), "only the clicks, at sample {i}");
        }

        let position = shared.capture_start.load(Relaxed) as f64 / f64::from(RATE);
        let start = compensated_start(position, 0.0, 0.0, 0.0, 0.0);
        let delay = heard(&takes, start).unwrap().expect("the clicks came back");
        assert!((delay - CABLE as f64 / f64::from(RATE)).abs() < 1.0 / f64::from(RATE), "{delay}");
        // With that delay taken off, they land where they were played.
        let corrected = compensated_start(position, 0.0, 0.0, 0.0, delay);
        assert!(heard(&takes, corrected).unwrap().unwrap().abs() < 1.0 / f64::from(RATE));

        // Afterwards the song is heard again.
        assert!(controller.set_calibrating(false));
        controller.seek(0.0);
        assert!(controller.play());
        processor.process(&mut left, &mut right);
        processor.process(&mut left, &mut right);
        assert!(level(&left) > 0.4);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
