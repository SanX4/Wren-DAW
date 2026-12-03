//! The whole path with a real CLAP file: the small test plugin that comes with
//! the CLAP host library is built, then loaded, run, saved and exported.
//!
//! Its "Fixture Gain" multiplies by its "Gain" setting, which its settings
//! store as the first of two numbers. It reports a delay of 3 samples that it
//! does not really have. "Fixture Key" does the same and adds its sidechain
//! input to what it plays.

use ld_core::{Blob, FxId, Project, TrackId};
use ld_engine::render::{RenderOptions, prepare};
use ld_engine::{LiveOptions, LoadedMedia, MediaLibrary, engine};
use ld_media::AudioData;
use ld_vst::scan::{Catalog, PluginEntry, ScannedFile};
use ld_vst::{PluginHost, PluginStatus};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const SR: u32 = 48_000;
const REPORTED_LATENCY: usize = 3;
const GAIN: &str = "7";

/// Builds the test plugin once and installs it as a `.clap` file.
fn file() -> &'static Path {
    static FILE: OnceLock<PathBuf> = OnceLock::new();
    FILE.get_or_init(|| {
        let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
        // Built from a copy, so that nothing is written into the vendored code.
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/soundcraft/clap-host/tests/fixture");
        let copy = tmp.join("clap-fixture-source");
        std::fs::create_dir_all(copy.join("src")).unwrap();
        for file in ["Cargo.toml", "Cargo.lock", "src/lib.rs"] {
            std::fs::copy(original.join(file), copy.join(file)).unwrap();
        }
        let target = tmp.join("clap-fixture-target");
        let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args(["build", "--offline", "--quiet", "--manifest-path"])
            .arg(copy.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .env_remove("RUSTFLAGS")
            .status()
            .expect("run cargo");
        assert!(status.success(), "building the test plugin failed");
        let built = if cfg!(windows) {
            "clap_fixture.dll"
        } else if cfg!(target_os = "macos") {
            "libclap_fixture.dylib"
        } else {
            "libclap_fixture.so"
        };
        let folder = tmp.join(format!("installed-clap-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Fixture.clap");
        std::fs::copy(target.join("debug").join(built), &file).unwrap();
        file
    })
}

fn catalog() -> Catalog {
    let plugins: Vec<PluginEntry> = soundcraft_clap_host::load_bundle(file())
        .unwrap()
        .into_iter()
        .map(|d| PluginEntry {
            kind: d.id,
            name: d.name,
            vendor: d.vendor,
            version: d.version,
            instrument: d.is_instrument,
            file: file().to_path_buf(),
        })
        .collect();
    Catalog { files: vec![ScannedFile { path: file().to_path_buf(), stamp: Default::default(), plugins, error: None }] }
}

fn kind_of(name: &str) -> String {
    catalog().plugins().find(|p| p.name == name).unwrap().kind.clone()
}

/// The test plugin's settings: its gain and its mode.
fn settings(gain: f64) -> Blob {
    let mut bytes = gain.to_le_bytes().to_vec();
    bytes.extend_from_slice(&0.0_f64.to_le_bytes());
    Blob::new(bytes)
}

fn stored_gain(settings: &Option<Blob>) -> f64 {
    let bytes = settings.as_ref().expect("settings are stored").bytes();
    assert_eq!(bytes.len(), 16);
    f64::from_le_bytes(bytes[..8].try_into().unwrap())
}

fn source() -> Vec<f32> {
    (0..4_800).map(|i| (i % 97) as f32 / 400.0 - 0.1).collect()
}

struct Song {
    project: Project,
    library: MediaLibrary,
    plugin: FxId,
}

fn song(stored: Option<Blob>) -> Song {
    let mut project = Project::default();
    let mut library = MediaLibrary::new(SR);
    let track = project.add_track("Guitar");
    let audio = AudioData::new(vec![source()], SR);
    let media = project.add_media("di.wav".into(), audio.duration(), 1, SR);
    library.insert("di.wav".into(), LoadedMedia::new(audio, SR));
    project.add_audio_clip(track, media, 0.0).unwrap();
    let plugin = project.add_fx(Some(track), &kind_of("Fixture Gain"), Default::default()).unwrap();
    project.fx_slot_mut(plugin).unwrap().state = stored;
    Song { project, library, plugin }
}

fn options() -> RenderOptions {
    RenderOptions { start: 0.0, end: 0.1, include_tail: false, sample_rate: SR }
}

fn export(song: &Song, host: &mut PluginHost) -> Vec<f32> {
    let prepared = prepare(&song.project, &song.library, options(), &mut host.offline()).unwrap();
    // Exports run on a worker thread, and the instance is dropped there.
    let left = std::thread::spawn(move || prepared.run(|_| true).unwrap().audio.left().to_vec())
        .join()
        .unwrap();
    host.collect();
    left
}

/// The reported delay is cut from the front of the render.
fn assert_gain(output: &[f32], gain: f32) {
    let source = source();
    assert_eq!(output.len(), source.len());
    for i in 0..source.len() - REPORTED_LATENCY {
        let want = gain * source[i + REPORTED_LATENCY];
        assert!((output[i] - want).abs() < 1.0e-6, "sample {i}: {} against {want}", output[i]);
    }
}

/// The gain the live engine applies now.
fn gain_now(processor: &mut ld_engine::Processor, controller: &mut ld_engine::Controller) -> f32 {
    controller.seek(0.0);
    controller.play();
    let (mut left, mut right) = (vec![0.0; 1_024], vec![0.0; 1_024]);
    processor.process(&mut left, &mut right);
    let source = source();
    let at = (500..1_000).find(|&i| source[i].abs() > 0.05).unwrap();
    left[at] / source[at]
}

fn wait_for_settings() {
    std::thread::sleep(std::time::Duration::from_millis(600));
}

#[test]
fn a_clap_plugin_processes_the_export_with_its_stored_settings() {
    let mut host = PluginHost::new(catalog());
    assert_gain(&export(&song(Some(settings(0.5))), &mut host), 0.5);
    assert_gain(&export(&song(Some(settings(2.0))), &mut host), 2.0);
}

#[test]
fn a_clap_plugin_runs_live_and_keeps_its_settings_in_the_project() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(None);
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!(controller.unavailable_plugins().is_empty());
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(
        matches!(host.status(slot), PluginStatus::Running { latency: 3, has_window: true, window_open: false, warning: None }),
        "{:?}",
        host.status(slot)
    );
    assert!((gain_now(&mut processor, &mut controller) - 1.0).abs() < 1.0e-6);
    assert_eq!(controller.shared().plugin_latency(), REPORTED_LATENCY as u64);
    wait_for_settings();
    host.poll(&mut song.project);
    assert_eq!(stored_gain(&song.project.fx_slot(song.plugin).unwrap().state), 1.0);

    // A setting changed as its window would reaches the sound, then the project.
    assert!(host.change_setting(song.plugin, GAIN, 1.5));
    assert!((gain_now(&mut processor, &mut controller) - 1.5).abs() < 1.0e-6);
    wait_for_settings();
    host.poll(&mut song.project);
    assert_eq!(stored_gain(&song.project.fx_slot(song.plugin).unwrap().state), 1.5);
    assert_eq!(host.take_user_changes().len(), 1);
}

/// What undo does: the running plugin is given earlier settings.
#[test]
fn a_running_clap_plugin_takes_earlier_settings() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(Some(settings(0.5)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    wait_for_settings();
    host.poll(&mut song.project);
    assert!((gain_now(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6);

    song.project.fx_slot_mut(song.plugin).unwrap().state = Some(settings(1.25));
    host.restore(&song.project, song.plugin).unwrap();
    assert!((gain_now(&mut processor, &mut controller) - 1.25).abs() < 1.0e-6);
    wait_for_settings();
    host.poll(&mut song.project);
    host.capture(&mut song.project);
    assert!(host.take_user_changes().is_empty(), "undo is not a change of the user's");

    // The test plugin refuses a gain outside 0 to 2, and plays on as it was.
    song.project.fx_slot_mut(song.plugin).unwrap().state = Some(settings(7.0));
    assert!(host.restore(&song.project, song.plugin).is_err());
    assert!((gain_now(&mut processor, &mut controller) - 1.25).abs() < 1.0e-6);
}

#[test]
fn clap_settings_that_cannot_be_restored_are_reported() {
    let mut host = PluginHost::new(catalog());
    let song = song(Some(settings(7.0)));
    let (mut controller, _processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(matches!(host.status(slot), PluginStatus::Running { warning: Some(_), .. }), "{:?}", host.status(slot));
    // An export refuses to render with other settings than the project's.
    let mut offline = host.offline();
    assert!(prepare(&song.project, &song.library, options(), &mut offline).is_err());
    assert_eq!(offline.problems().len(), 1);
}

/// "Fixture Key" adds its sidechain input to its main input.
fn key_song() -> (Project, MediaLibrary, FxId, TrackId) {
    let mut project = Project::default();
    let mut library = MediaLibrary::new(SR);
    let mut track_of = |project: &mut Project, name: &str, level: f32| {
        let track = project.add_track(name);
        let file = format!("{name}.wav");
        let audio = AudioData::new(vec![vec![level; 4_800]], SR);
        let media = project.add_media(file.clone().into(), audio.duration(), 1, SR);
        library.insert(file.into(), LoadedMedia::new(audio, SR));
        project.add_audio_clip(track, media, 0.0).unwrap();
        track
    };
    let pad = track_of(&mut project, "Pad", 0.25);
    let kick = track_of(&mut project, "Kick", 0.125);
    project.track_mut(kick).unwrap().mute = true;
    let plugin = project.add_fx(Some(pad), &kind_of("Fixture Key"), Default::default()).unwrap();
    (project, library, plugin, kick)
}

#[test]
fn a_clap_plugin_hears_its_sidechain_in_exports() {
    let mut host = PluginHost::new(catalog());
    let (mut project, library, plugin, kick) = key_song();
    let render = |project: &Project, host: &mut PluginHost| {
        let prepared = prepare(project, &library, options(), &mut host.offline()).unwrap();
        let left = prepared.run(|_| true).unwrap().audio.left().to_vec();
        host.collect();
        left
    };
    assert!((render(&project, &mut host)[100] - 0.25).abs() < 1.0e-6, "no key, only the pad");
    assert!(project.set_fx_sidechain(plugin, Some(kick)));
    assert!((render(&project, &mut host)[100] - 0.375).abs() < 1.0e-6, "the muted kick reaches the sidechain");
}

#[test]
fn a_clap_sidechain_switches_on_and_off_in_the_same_instance() {
    let mut host = PluginHost::new(catalog());
    let (mut project, library, plugin, kick) = key_song();
    let (mut controller, mut processor) = engine(SR);
    let mut level = |project: &Project, host: &mut PluginHost| {
        assert!(controller.update_with_plugins(project, &library, LiveOptions::default(), host));
        controller.seek(0.0);
        controller.play();
        let (mut left, mut right) = (vec![0.0; 1_024], vec![0.0; 1_024]);
        processor.process(&mut left, &mut right);
        controller.stop();
        processor.process(&mut left.clone(), &mut right);
        left[1_000]
    };
    assert!((level(&project, &mut host) - 0.25).abs() < 1.0e-6);
    assert_eq!(host.has_sidechain_input(plugin), Some(true));
    let settings_before = {
        host.capture(&mut project);
        project.fx_slot(plugin).unwrap().state.clone()
    };
    project.set_fx_sidechain(plugin, Some(kick));
    assert!((level(&project, &mut host) - 0.375).abs() < 1.0e-6, "the key is heard");
    project.set_fx_sidechain(plugin, None);
    assert!((level(&project, &mut host) - 0.25).abs() < 1.0e-6, "and gone again");
    host.capture(&mut project);
    assert_eq!(project.fx_slot(plugin).unwrap().state, settings_before);
    host.collect();
}

#[test]
fn a_clap_plugin_without_a_sidechain_input_says_so() {
    let mut host = PluginHost::new(catalog());
    let song = song(Some(settings(0.5)));
    let (mut controller, _processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert_eq!(host.has_sidechain_input(song.plugin), Some(false));
}

#[test]
fn both_formats_are_told_apart() {
    let kind = kind_of("Fixture Gain");
    assert!(ld_vst::is_clap(&kind) && ld_vst::is_plugin(&kind) && !ld_vst::is_vst3(&kind));
    assert_eq!(ld_vst::format_name(&kind), "CLAP");
    assert_eq!(ld_vst::format_name("vst3:00000000000000000000000000000000"), "VST3");
    assert!(!ld_vst::is_plugin("compressor"));
}
