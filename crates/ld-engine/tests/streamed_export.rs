//! An export written as it is mixed must be the same file as one made of the
//! whole mix, and need not stop at three hours.

mod common;

use common::*;
use ld_dsp::Effect;
use ld_engine::render::{RenderError, RenderOptions, prepare};
use ld_engine::{EffectProvider, NoPlugins, Supplied};
use ld_core::FxSlot;
use ld_media::{ExportFormat, ExportWriter, WavFormat, write_audio};

/// Delays audio by a fixed number of samples, and says so.
struct Lag {
    held: Vec<[f32; 2]>,
    next: usize,
}

impl Effect for Lag {
    fn set_params(&mut self, _values: &[f32], _tempo_bpm: f64) {}

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            let [a, b] = std::mem::replace(&mut self.held[self.next], [*l, *r]);
            (*l, *r) = (a, b);
            self.next = (self.next + 1) % self.held.len();
        }
    }
}

struct Lags;

impl EffectProvider for Lags {
    fn supply(&mut self, slot: &FxSlot, _rate: u32, _running: &dyn Fn(u64) -> bool) -> Option<Supplied> {
        let delay: usize = slot.kind.strip_prefix("test:lag")?.parse().ok()?;
        Some(Supplied { instance: slot.id.0, effect: Some(Box::new(Lag { held: vec![[0.0; 2]; delay], next: 0 })), latency: delay })
    }
}

/// Several tracks with effects that ring on and plugins that delay, so that
/// the start is cut by a latency and the end is a tail.
fn song() -> Fixture {
    let mut f = Fixture::new();
    for i in 0..4 {
        let (track, clip) = f.track_with(noise(SR as usize * 3, i + 1), f64::from(i) * 0.31);
        f.project.set_clip_fades(clip, Some(0.05), Some(0.05));
        f.project.add_fx(Some(track), "reverb", Default::default());
        f.project.add_fx(Some(track), "compressor", Default::default());
    }
    f.project.add_fx(None, "test:lag777", Default::default());
    f.project.add_fx(None, "limiter", Default::default());
    f
}

fn options(sample_rate: u32, include_tail: bool) -> RenderOptions {
    RenderOptions { start: 0.2, end: 3.7, include_tail, sample_rate }
}

#[test]
fn what_is_streamed_is_the_sound_that_is_rendered() {
    let f = song();
    for tail in [false, true] {
        let whole = prepare(&f.project, &f.library, options(SR, tail), &mut Lags).unwrap().run(|_| true).unwrap();
        let (mut left, mut right) = (Vec::new(), Vec::new());
        let mut pieces = 0;
        let streamed = prepare(&f.project, &f.library, options(SR, tail), &mut Lags)
            .unwrap()
            .run_to(
                &mut |l, r| {
                    assert_eq!(l.len(), r.len());
                    left.extend_from_slice(l);
                    right.extend_from_slice(r);
                    pieces += 1;
                    Ok(())
                },
                |_| true,
            )
            .unwrap();
        assert!(left == whole.audio.left() && right == whole.audio.right(), "tail {tail}");
        assert_eq!(streamed.frames as usize, whole.audio.frames());
        assert!(pieces >= 3, "it arrives in pieces: {pieces}");
        if tail {
            assert!(whole.audio.frames() > (3.5 * f64::from(SR)) as usize, "there is a tail to check");
        }
    }
}

#[test]
fn a_stream_with_one_thread_is_the_same_as_with_many() {
    let f = song();
    let collect = |threads| {
        let mut all = Vec::new();
        prepare(&f.project, &f.library, options(SR, true), &mut Lags)
            .unwrap()
            .run_to_with_threads(threads, &mut |l, r| Ok(all.extend(l.iter().zip(r).flat_map(|(a, b)| [*a, *b]))), |_| true)
            .unwrap();
        all
    };
    assert!(collect(1) == collect(8));
}

#[test]
fn every_format_gets_the_same_file_as_when_the_whole_mix_is_written() {
    let f = song();
    let dir = std::env::temp_dir().join(format!("wren-streamed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut formats = vec![
        ExportFormat::Wav(WavFormat::Pcm16),
        ExportFormat::Wav(WavFormat::Pcm24),
        ExportFormat::Wav(WavFormat::Float32),
        ExportFormat::Flac { bits: 16 },
        ExportFormat::Flac { bits: 24 },
    ];
    if cfg!(windows) {
        formats.push(ExportFormat::Mp3 { kbps: 192 });
    }
    for format in formats {
        for rate in [SR, 44_100] {
            let rate = format.sample_rate_for(rate);
            let (want, got) = (dir.join("want"), dir.join("got"));
            let whole = prepare(&f.project, &f.library, options(rate, true), &mut Lags).unwrap().run(|_| true).unwrap();
            write_audio(&want, &whole.audio, format).unwrap();

            let mut writer = ExportWriter::create(&got, format, SR, rate).unwrap();
            prepare(&f.project, &f.library, options(rate, true), &mut Lags)
                .unwrap()
                .run_to(&mut |l, r| writer.push(l, r).map_err(|e| e.to_string()), |_| true)
                .unwrap();
            let done = writer.finish().unwrap();
            assert!(std::fs::read(&want).unwrap() == std::fs::read(&got).unwrap(), "{} at {rate} Hz differs", format.label());
            assert_eq!(done.frames as usize, whole.audio.frames());
            assert_eq!(done.peak, whole.peak, "{}", format.label());
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_range_of_any_length_is_accepted_for_a_file_and_refused_for_memory() {
    let mut f = Fixture::new();
    f.track_with(noise(4_800, 1), 0.0);
    let days = RenderOptions { start: 0.0, end: 3.0 * 24.0 * 3600.0, include_tail: false, sample_rate: SR };
    // Stopped at the first piece, as the user would stop it.
    let stopped = prepare(&f.project, &f.library, days, &mut NoPlugins).unwrap().run_to(&mut |_, _| Ok(()), |_| false);
    assert_eq!(stopped, Err(RenderError::Cancelled));
    let in_memory = prepare(&f.project, &f.library, days, &mut NoPlugins).unwrap().run(|_| true);
    assert_eq!(in_memory.map(|_| ()), Err(RenderError::TooLong));
}

#[test]
fn a_sink_that_fails_ends_the_render_with_its_reason() {
    let mut f = Fixture::new();
    f.track_with(noise(48_000, 1), 0.0);
    let o = RenderOptions { start: 0.0, end: 1.0, include_tail: false, sample_rate: SR };
    let failed = prepare(&f.project, &f.library, o, &mut NoPlugins).unwrap().run_to(&mut |_, _| Err("the disk is full".into()), |_| true);
    assert_eq!(failed, Err(RenderError::Sink("the disk is full".into())));
}
