//! How long an export takes, step by step. Run it in release mode:
//! `cargo test --release -p ld-engine --test export_speed -- --ignored --nocapture`

mod common;

use common::*;
use ld_engine::render::{RenderOptions, prepare};
use ld_engine::NoPlugins;
use ld_media::{ExportFormat, WavFormat, write_audio};
use std::time::Instant;

const TRACKS: usize = 12;
const SECONDS: usize = 240;

#[test]
#[ignore = "a timing, not a check"]
fn which_effects_cost_the_most() {
    for kinds in [&[][..], &["eq"], &["compressor"], &["reverb"], &["delay"], &["limiter"], &["gain"], &["filter"]] {
        let mut f = Fixture::new();
        for i in 0..TRACKS {
            let (track, _) = f.track_with(noise(SR as usize * 60, i as u32 + 1), 0.0);
            for kind in kinds {
                if ld_dsp::find(kind).is_some() {
                    f.project.add_fx(Some(track), kind, Default::default());
                }
            }
        }
        let options = RenderOptions { start: 0.0, end: 60.0, include_tail: false, sample_rate: SR };
        let prepared = prepare(&f.project, &f.library, options, &mut NoPlugins).unwrap();
        let ran = Instant::now();
        prepared.run(|_| true).unwrap();
        let took = ran.elapsed().as_secs_f64();
        println!("{TRACKS} tracks x 60 s with {kinds:?}: {took:.2} s ({:.0}x real time per track)", 60.0 * TRACKS as f64 / took);
    }
    println!("known effects: {:?}", ld_dsp::EFFECTS.iter().map(|e| e.kind).collect::<Vec<_>>());
}

#[test]
#[ignore = "a timing, not a check"]
fn where_an_export_spends_its_time() {
    let mut f = Fixture::new();
    for i in 0..TRACKS {
        let (track, _) = f.track_with(noise(SR as usize * SECONDS, i as u32 + 1), 0.0);
        for kind in ["eq", "compressor", "reverb"] {
            f.project.add_fx(Some(track), kind, Default::default());
        }
    }
    f.project.add_fx(None, "limiter", Default::default());
    let options = RenderOptions { start: 0.0, end: SECONDS as f64, include_tail: true, sample_rate: SR };

    let mut rendered = None;
    for threads in [1, 2, 4, 8, 16] {
        let began = Instant::now();
        let prepared = prepare(&f.project, &f.library, options, &mut NoPlugins).unwrap();
        let prepared_in = began.elapsed();
        let ran = Instant::now();
        let result = prepared.run_with_threads(threads, |_| true).unwrap();
        let rendered_in = ran.elapsed();
        println!(
            "{TRACKS} tracks, {SECONDS} s of audio, {threads:2} threads: prepare {:.2} s, render {:.2} s ({:.0}x real time)",
            prepared_in.as_secs_f64(),
            rendered_in.as_secs_f64(),
            SECONDS as f64 / rendered_in.as_secs_f64()
        );
        rendered = Some(result);
    }
    let rendered = rendered.unwrap();

    let dir = std::env::temp_dir().join(format!("wren-export-speed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for format in WavFormat::ALL {
        let path = dir.join("out.wav");
        let wrote = Instant::now();
        write_audio(&path, &rendered.audio, ExportFormat::Wav(format)).unwrap();
        let took = wrote.elapsed().as_secs_f64();
        let bytes = std::fs::metadata(&path).unwrap().len() as f64;
        println!("write {:12}: {took:.3} s, {:.0} MB/s", format.label(), bytes / 1.0e6 / took);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
