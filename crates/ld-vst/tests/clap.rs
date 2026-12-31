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

/// A host that runs each plugin in its own helper process: the example
/// program built beside the tests.
#[cfg(windows)]
fn outside() -> PluginHost {
    let helper = helper_program();
    assert!(helper.exists(), "the helper is built with the tests: {}", helper.display());
    let mut host = PluginHost::new(catalog());
    host.set_helper(helper);
    host
}

/// The gain the live engine applies, once a block comes back in time. A
/// helper that is slow to start gives silence for a block or two.
#[cfg(windows)]
fn steady_gain(processor: &mut ld_engine::Processor, controller: &mut ld_engine::Controller) -> f32 {
    for _ in 0..50 {
        let gain = gain_now(processor, controller);
        if gain != 0.0 {
            return gain;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    0.0
}

#[cfg(windows)]
#[test]
fn a_clap_plugin_in_a_helper_exports_plays_and_keeps_its_settings() {
    let mut host = outside();
    assert_gain(&export(&song(Some(settings(0.5))), &mut host), 0.5);

    let mut song = song(Some(settings(0.5)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!(host.helper_process_id(song.plugin).is_some(), "it runs in a helper");
    assert_ne!(host.helper_process_id(song.plugin), Some(std::process::id()));
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(
        matches!(host.status(slot), PluginStatus::Running { latency: 3, has_window: true, window_open: false, warning: None }),
        "{:?}",
        host.status(slot)
    );
    assert!((steady_gain(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6);
    assert_eq!(controller.shared().plugin_latency(), REPORTED_LATENCY as u64);

    // A change made as its window would reaches the sound, then the project.
    assert!(host.change_setting(song.plugin, GAIN, 1.5));
    assert!((steady_gain(&mut processor, &mut controller) - 1.5).abs() < 1.0e-6);
    wait_for_settings();
    host.poll(&mut song.project);
    assert_eq!(stored_gain(&song.project.fx_slot(song.plugin).unwrap().state), 1.5);
    assert_eq!(host.take_user_changes().len(), 1);

    // Undo gives it earlier settings; settings it refuses are reported.
    song.project.fx_slot_mut(song.plugin).unwrap().state = Some(settings(1.25));
    host.restore(&song.project, song.plugin).unwrap();
    assert!((steady_gain(&mut processor, &mut controller) - 1.25).abs() < 1.0e-6);
    song.project.fx_slot_mut(song.plugin).unwrap().state = Some(settings(7.0));
    assert!(host.restore(&song.project, song.plugin).is_err());
    assert!((steady_gain(&mut processor, &mut controller) - 1.25).abs() < 1.0e-6);
}

/// Polls until the plugin in the slot is running, as the editor does every
/// frame, and gives the engine the project again when the host asks.
#[cfg(windows)]
fn wait_until_running(
    host: &mut PluginHost,
    controller: &mut ld_engine::Controller,
    song: &mut Song,
    seen: &mut u64,
) -> bool {
    for _ in 0..500 {
        host.poll(&mut song.project);
        if host.revision() != *seen {
            *seen = host.revision();
            assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), host));
        }
        if matches!(host.status(song.project.fx_slot(song.plugin).unwrap()), PluginStatus::Running { .. }) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

#[cfg(windows)]
#[test]
fn a_plugin_in_a_helper_can_load_in_the_background() {
    let mut host = outside();
    host.set_background_loading(true);
    let mut song = song(Some(settings(0.5)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(matches!(host.status(slot), PluginStatus::Waiting), "{:?}", host.status(slot));
    assert_eq!(host.helper_process_id(song.plugin), None, "not there yet");
    assert!(host.poll(&mut song.project).busy, "the editor keeps looking while it loads");
    // Playing meanwhile passes audio through.
    assert!((gain_now(&mut processor, &mut controller) - 1.0).abs() < 1.0e-6);

    let mut seen = host.revision();
    assert!(wait_until_running(&mut host, &mut controller, &mut song, &mut seen), "it joined in");
    assert!(host.helper_process_id(song.plugin).is_some());
    assert!((steady_gain(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6);
    host.collect();
}

#[cfg(windows)]
#[test]
fn a_plugin_still_loading_when_another_song_opens_is_dropped() {
    let mut host = outside();
    host.set_background_loading(true);
    let mut song = song(Some(settings(0.5)));
    let (mut controller, _processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    host.forget_all();
    // The same slot number and kind in the next song, which must not be given
    // what the last one asked for.
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    host.poll(&mut song.project);
    assert_eq!(host.helper_process_id(song.plugin), None);
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(matches!(host.status(slot), PluginStatus::Waiting), "{:?}", host.status(slot));
}

#[cfg(windows)]
#[test]
fn a_crashed_helper_goes_quiet_and_restarts_with_its_settings() {
    let mut host = outside();
    let mut song = song(Some(settings(0.5)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!((steady_gain(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6);
    let first = host.helper_process_id(song.plugin).unwrap();

    // Stands for a crash inside the plugin.
    host.end_helper(song.plugin);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(gain_now(&mut processor, &mut controller), 0.0, "its sound is off");
    host.poll(&mut song.project);
    assert_eq!(host.take_stopped(), vec![(song.plugin, "It crashed.")]);
    host.poll(&mut song.project);
    assert!(host.take_stopped().is_empty(), "said once");
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(matches!(host.status(slot), PluginStatus::Stopped(_)), "{:?}", host.status(slot));
    assert_eq!(stored_gain(&slot.state), 0.5, "the project keeps its settings");

    host.restart(song.plugin);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    let second = host.helper_process_id(song.plugin).expect("a new helper");
    assert_ne!(first, second);
    assert!((steady_gain(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6);
}

/// Takes a crashed plugin through what the editor does: hears of the crash,
/// starts it again and gives the engine the project.
#[cfg(windows)]
fn crash_and_restart(host: &mut PluginHost, controller: &mut ld_engine::Controller, song: &mut Song) {
    host.end_helper(song.plugin);
    std::thread::sleep(std::time::Duration::from_millis(100));
    host.poll(&mut song.project);
    assert_eq!(host.take_stopped(), vec![(song.plugin, "It crashed.")]);
    host.restart(song.plugin);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), host));
}

/// A block that comes back too late leaves the helper behind: what follows
/// while it is busy never reaches the plugin.
#[cfg(windows)]
#[test]
fn audio_a_busy_helper_did_not_hear_is_counted() {
    let mut host = outside();
    // The test plugin takes a fifth of a second over each block at this gain.
    let song = song(Some(settings(0.625)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert_eq!(host.copy_mark(song.plugin).missed, 0);
    controller.play();
    for _ in 0..3 {
        processor.process(&mut [0.0; 256], &mut [0.0; 256]);
    }
    assert!(host.copy_mark(song.plugin).missed >= 1);
}

/// Settings are read half a second after a change; the plugin crashes sooner.
#[cfg(windows)]
#[test]
fn a_change_made_just_before_a_crash_comes_back_after_the_restart() {
    let mut host = outside();
    let mut song = song(Some(settings(0.5)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!((steady_gain(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6);
    wait_for_settings();
    host.poll(&mut song.project);

    assert!(host.change_setting(song.plugin, GAIN, 1.5));
    assert!((steady_gain(&mut processor, &mut controller) - 1.5).abs() < 1.0e-6);
    crash_and_restart(&mut host, &mut controller, &mut song);
    assert!((steady_gain(&mut processor, &mut controller) - 1.5).abs() < 1.0e-6, "the change is back");

    wait_for_settings();
    host.poll(&mut song.project);
    assert_eq!(stored_gain(&song.project.fx_slot(song.plugin).unwrap().state), 1.5);
    assert_eq!(host.take_user_changes().len(), 1, "and it can be undone");
}

/// A preset changes settings without saying which, so they are read from the
/// plugin soon after, before it can crash.
#[cfg(windows)]
#[test]
fn a_preset_loaded_just_before_a_crash_comes_back_after_the_restart() {
    let mut host = outside();
    // With this gain the test plugin's window loads a "preset" when shown.
    let mut song = song(Some(settings(1.75)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!((steady_gain(&mut processor, &mut controller) - 1.75).abs() < 1.0e-6);
    wait_for_settings();
    host.poll(&mut song.project);

    host.open_window(song.plugin).unwrap();
    // Long enough to be heard of and read, too short to reach the project.
    for _ in 0..10 {
        host.poll(&mut song.project);
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    assert_eq!(stored_gain(&song.project.fx_slot(song.plugin).unwrap().state), 1.75);
    crash_and_restart(&mut host, &mut controller, &mut song);
    assert!((steady_gain(&mut processor, &mut controller) - 1.5).abs() < 1.0e-6, "the preset is back");

    wait_for_settings();
    host.poll(&mut song.project);
    assert_eq!(stored_gain(&song.project.fx_slot(song.plugin).unwrap().state), 1.5);
}

/// What undo chose while the plugin was stopped is not overwritten by what it
/// had when it crashed.
#[cfg(windows)]
#[test]
fn undo_while_a_plugin_is_stopped_wins_over_its_last_change() {
    let mut host = outside();
    let mut song = song(Some(settings(0.5)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!((steady_gain(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6);
    wait_for_settings();
    host.poll(&mut song.project);
    assert!(host.change_setting(song.plugin, GAIN, 1.5));
    host.end_helper(song.plugin);
    std::thread::sleep(std::time::Duration::from_millis(100));
    host.poll(&mut song.project);

    song.project.fx_slot_mut(song.plugin).unwrap().state = Some(settings(1.25));
    host.restore(&song.project, song.plugin).expect("nothing to refuse it");
    host.restart(song.plugin);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!((steady_gain(&mut processor, &mut controller) - 1.25).abs() < 1.0e-6);
}

#[cfg(windows)]
#[test]
fn a_plugin_can_be_set_to_run_inside_and_back() {
    let mut host = outside();
    let mut song = song(Some(settings(0.5)));
    let kind = kind_of("Fixture Gain");
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!(host.helper_process_id(song.plugin).is_some());
    assert!(!host.runs_inside(&kind));

    host.set_inside([kind.clone()], &mut song.project);
    assert!(host.runs_inside(&kind));
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert_eq!(host.helper_process_id(song.plugin), None, "it runs in this process");
    assert!((gain_now(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6);
    assert!(host.take_stopped().is_empty(), "moving it is not a crash");

    host.set_inside([], &mut song.project);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!(host.helper_process_id(song.plugin).is_some());
    assert!((steady_gain(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6);
    host.poll(&mut song.project);
    assert!(host.take_stopped().is_empty());
}

#[cfg(windows)]
#[test]
fn a_sidechain_reaches_a_plugin_in_a_helper() {
    let mut host = outside();
    let (mut project, library, plugin, kick) = key_song();
    assert!(project.set_fx_sidechain(plugin, Some(kick)));
    let prepared = prepare(&project, &library, options(), &mut host.offline()).unwrap();
    let left = prepared.run(|_| true).unwrap().audio.left().to_vec();
    host.collect();
    assert!((left[100] - 0.375).abs() < 1.0e-6, "{}", left[100]);
}

/// The example program built with the tests, which runs plugins for them.
#[cfg(windows)]
fn helper_program() -> PathBuf {
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    Path::new(env!("CARGO_TARGET_TMPDIR")).parent().unwrap().join(profile).join("examples").join("plugin_host.exe")
}

/// The test plugin's window makes no window on screen: showing it edits the
/// gain to 0.25, which its next block reports as a change made by the user.
#[cfg(windows)]
#[test]
fn edits_in_a_plugin_window_in_a_helper_reach_the_project() {
    let mut host = outside();
    let mut song = song(Some(settings(0.5)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!((steady_gain(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6);
    wait_for_settings();
    host.poll(&mut song.project);

    host.open_window(song.plugin).unwrap();
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(matches!(host.status(slot), PluginStatus::Running { window_open: true, .. }), "{:?}", host.status(slot));
    let mut stored = 0.5;
    for _ in 0..100 {
        gain_now(&mut processor, &mut controller);
        host.poll(&mut song.project);
        stored = stored_gain(&song.project.fx_slot(song.plugin).unwrap().state);
        if stored == 0.25 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    assert_eq!(stored, 0.25);
    assert!((steady_gain(&mut processor, &mut controller) - 0.25).abs() < 1.0e-6);
    assert_eq!(host.take_user_changes().len(), 1, "one undo step");
    host.close_window(song.plugin, &mut song.project);
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(matches!(host.status(slot), PluginStatus::Running { window_open: false, .. }), "{:?}", host.status(slot));
}

/// "Fixture Synth" takes controller 7 as the level of what it plays.
#[cfg(windows)]
#[test]
fn an_instrument_in_a_helper_hears_its_controllers() {
    let mut host = outside();
    let mut project = Project::default();
    let library = MediaLibrary::new(SR);
    let track = project.add_track("Keys");
    project.set_instrument(track, &kind_of("Fixture Synth"), None).unwrap();
    let note = ld_core::Note { pitch: 60, velocity: 100, start: 0.025, length: 0.05 };
    let clip = project.add_midi_clip_with(track, 0.0, 0.1, "m".into(), vec![note]).unwrap();
    project.set_controls(clip, vec![ld_core::Control { time: 0.05, number: 7, value: 32 }]);
    let prepared = prepare(&project, &library, options(), &mut host.offline()).unwrap();
    let left = prepared.run(|_| true).unwrap().audio.left().to_vec();
    host.collect();
    assert!((left[2_000] - 100.0 / 127.0).abs() < 0.01, "{}", left[2_000]);
    assert!((left[2_500] - 32.0 / 127.0).abs() < 0.01, "{}", left[2_500]);
}

/// "Fixture Synth" plays the velocity of the held note as a constant.
#[cfg(windows)]
#[test]
fn an_instrument_in_a_helper_plays_notes_on_their_samples() {
    let mut host = outside();
    let mut project = Project::default();
    let library = MediaLibrary::new(SR);
    let track = project.add_track("Keys");
    project.set_instrument(track, &kind_of("Fixture Synth"), None).unwrap();
    let note = ld_core::Note { pitch: 60, velocity: 100, start: 0.025, length: 0.05 };
    project.add_midi_clip_with(track, 0.0, 0.1, "m".into(), vec![note]).unwrap();
    let prepared = prepare(&project, &library, options(), &mut host.offline()).unwrap();
    let left = prepared.run(|_| true).unwrap().audio.left().to_vec();
    host.collect();
    let (start, end) = (1_200, 3_600);
    assert!(left[..start].iter().all(|&s| s == 0.0), "nothing before the note");
    let level = left[start + 10];
    assert!((level - 100.0 / 127.0).abs() < 0.01, "{level}");
    assert!(left[start..end].iter().all(|&s| s == level), "held to its end");
    assert!(left[end..].iter().all(|&s| s == 0.0), "and let go on its last sample");
}

/// Plays blocks as the audio device would, a few milliseconds apart, and polls
/// as the editor does, until the host reports a stopped plugin or `limit` has
/// passed. Gives how long that took, from the first block.
#[cfg(windows)]
fn play_until_stopped(
    host: &mut PluginHost,
    processor: &mut ld_engine::Processor,
    controller: &mut ld_engine::Controller,
    song: &mut Song,
    limit: std::time::Duration,
) -> (Option<&'static str>, std::time::Duration) {
    controller.seek(0.0);
    controller.play();
    let began = std::time::Instant::now();
    while began.elapsed() < limit {
        processor.process(&mut [0.0; 256], &mut [0.0; 256]);
        host.poll(&mut song.project);
        if let Some((_, reason)) = host.take_stopped().into_iter().next() {
            return (Some(reason), began.elapsed());
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    (None, began.elapsed())
}

/// A plugin that stops answering is cut off, and the silence lasts as long as that
/// takes.
#[cfg(windows)]
#[test]
fn a_frozen_plugin_is_cut_off_in_seconds() {
    let mut host = outside();
    // At this gain the test plugin sleeps a minute in its first block.
    let mut song = song(Some(settings(0.3125)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    let (reason, took) =
        play_until_stopped(&mut host, &mut processor, &mut controller, &mut song, std::time::Duration::from_secs(5));
    assert_eq!(reason, Some("It stopped responding."));
    assert!(took < std::time::Duration::from_secs(4), "it took {took:?}");
}

/// What makes the limit safe: a plugin that is slow for a moment, such as one
/// reading its sounds from disk in its first block, is heard again afterwards
/// and is never reported.
#[cfg(windows)]
#[test]
fn a_plugin_that_is_slow_for_a_moment_is_not_cut_off() {
    let mut host = outside();
    // At this gain the test plugin stalls its first block for 0.6 s.
    let mut song = song(Some(settings(0.4375)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    let (reason, _) =
        play_until_stopped(&mut host, &mut processor, &mut controller, &mut song, std::time::Duration::from_millis(2_500));
    assert_eq!(reason, None, "it was only slow");
    assert!((steady_gain(&mut processor, &mut controller) - 0.4375).abs() < 1.0e-6, "and it is heard again");
}

/// An export loads a plugin that runs inside Wren in a helper of its own, as it
/// does the others, so that loading does not hold the window.
#[cfg(windows)]
#[test]
fn an_exports_plugin_set_to_run_inside_wren_loads_in_a_helper() {
    let mut host = outside();
    let mut song = song(Some(settings(0.5)));
    host.set_inside([kind_of("Fixture Gain")], &mut song.project);
    let slots: Vec<_> = ld_engine::render::export_project(&song.project).fx_slots().cloned().collect();
    assert!(host.loads_here(&slots).is_empty(), "nothing is left to load on the main thread");
    let began = std::time::Instant::now();
    let mut starting = host.start_offline(&slots, SR);
    assert!(began.elapsed() < std::time::Duration::from_millis(100), "it returned at once");
    let ready = loop {
        if let Some(ready) = starting.ready() {
            break ready;
        }
        assert!(began.elapsed() < std::time::Duration::from_secs(30), "the plugin started");
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let mut offline = host.offline_with(ready);
    let prepared = prepare(&song.project, &song.library, options(), &mut offline).unwrap();
    assert!(offline.problems().is_empty(), "{:?}", offline.problems());
    let left = std::thread::spawn(move || prepared.run(|_| true).unwrap().audio.left().to_vec()).join().unwrap();
    host.collect();
    assert_gain(&left, 0.5);
    // The live plugin was never asked to move: it still runs inside.
    assert!(host.runs_inside(&kind_of("Fixture Gain")));
}

/// Where a helper cannot be started, the export loads the plugin in Wren after all.
#[cfg(windows)]
#[test]
fn an_exports_plugin_whose_helper_will_not_start_is_loaded_inside_wren() {
    let mut host = PluginHost::new(catalog());
    host.set_helper(PathBuf::from("Z:/there/is/no/such/helper.exe"));
    let song = song(Some(settings(0.5)));
    let slots: Vec<_> = ld_engine::render::export_project(&song.project).fx_slots().cloned().collect();
    let mut starting = host.start_offline(&slots, SR);
    let ready = loop {
        if let Some(ready) = starting.ready() {
            break ready;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let mut offline = host.offline_with(ready);
    let prepared = prepare(&song.project, &song.library, options(), &mut offline).unwrap();
    assert!(offline.problems().is_empty(), "{:?}", offline.problems());
    let left = prepared.run(|_| true).unwrap().audio.left().to_vec();
    host.collect();
    assert_gain(&left, 0.5);
}

/// A person sets a plugin to run inside Wren because it does not work in a
/// process of its own, so where the export's helper fails it is loaded inside.
/// One that was not set so is reported, and not tried where it could take Wren
/// with it.
#[cfg(windows)]
#[test]
fn an_exports_plugin_that_fails_in_its_helper_is_loaded_inside_only_if_set_to_run_there() {
    for inside in [true, false] {
        let mut host = PluginHost::new(catalog());
        // It starts, and ends at once without being a helper.
        host.set_helper(PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/where.exe"));
        let mut song = song(Some(settings(0.5)));
        if inside {
            host.set_inside([kind_of("Fixture Gain")], &mut song.project);
        }
        let slots: Vec<_> = ld_engine::render::export_project(&song.project).fx_slots().cloned().collect();
        let mut starting = host.start_offline(&slots, SR);
        let ready = loop {
            if let Some(ready) = starting.ready() {
                break ready;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let mut offline = host.offline_with(ready);
        let ready = prepare(&song.project, &song.library, options(), &mut offline).is_ok();
        assert_eq!(ready, inside, "an export without the plugin is refused: {:?}", offline.problems());
        assert_eq!(offline.problems().is_empty(), inside, "{:?}", offline.problems());
    }
}

/// What a helper process costs, measured. Run by hand:
/// `cargo test -p ld-vst --test clap --offline -- --ignored --nocapture cost_of_a_helper`
#[cfg(windows)]
#[test]
#[ignore = "a measurement, not a check"]
fn cost_of_a_helper() {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    /// CPU time (kernel and user) of a process in milliseconds, and its working set in MB.
    fn used(pid: u32) -> (f64, f64) {
        // SAFETY: plain queries on a process we started.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            assert!(!handle.is_null());
            let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            let (mut c, mut e, mut k, mut u) = (zero, zero, zero, zero);
            GetProcessTimes(handle, &mut c, &mut e, &mut k, &mut u);
            let ticks = |t: FILETIME| ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 10_000.0;
            let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            K32GetProcessMemoryInfo(handle, &mut counters, counters.cb);
            CloseHandle(handle);
            (ticks(k) + ticks(u), counters.WorkingSetSize as f64 / 1_048_576.0)
        }
    }
    let blocks_of = |frames: usize, host: &mut PluginHost, label: &str| {
        let mut song = song(Some(settings(0.5)));
        let (mut controller, mut processor) = engine(SR);
        assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), host));
        controller.seek(0.0);
        controller.play();
        // Past the start-up of the helper and the fade-in.
        for _ in 0..200 {
            processor.process(&mut vec![0.0; frames], &mut vec![0.0; frames]);
        }
        let pid = host.helper_process_id(song.plugin);
        let before = pid.map(used);
        let me_before = used(std::process::id());
        let count = 4_000;
        let began = std::time::Instant::now();
        let mut slowest = std::time::Duration::ZERO;
        for _ in 0..count {
            let at = std::time::Instant::now();
            processor.process(&mut vec![0.0; frames], &mut vec![0.0; frames]);
            slowest = slowest.max(at.elapsed());
        }
        let took = began.elapsed();
        let budget = frames as f64 / f64::from(SR) * 1e6;
        let per = took.as_secs_f64() * 1e6 / f64::from(count);
        let me = used(std::process::id()).0 - me_before.0;
        let helper = pid.zip(before).map(|(pid, b)| used(pid).0 - b.0);
        println!(
            "{label:>8} {frames:>4} frames: {per:7.1} us a block of {budget:6.0} us ({:4.1}%), slowest {:6.0} us, \
             this process {:6.0} ms CPU, helper {} ms CPU for {:.1} s of sound",
            per / budget * 100.0,
            slowest.as_secs_f64() * 1e6,
            me,
            helper.map_or("-".to_string(), |h| format!("{h:6.0}")),
            f64::from(count) * budget / 1e6
        );
        host.poll(&mut song.project);
        host.forget_all();
    };
    for frames in [64, 128, 512] {
        blocks_of(frames, &mut PluginHost::new(catalog()), "inside");
        blocks_of(frames, &mut outside(), "outside");
    }

    // A helper with nothing to do: no window, nothing playing.
    let mut host = outside();
    let song = song(Some(settings(0.5)));
    let (mut controller, _processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    let pid = host.helper_process_id(song.plugin).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1_000));
    let (cpu_before, memory) = used(pid);
    std::thread::sleep(std::time::Duration::from_secs(10));
    let (cpu_after, _) = used(pid);
    println!("idle helper: {:.1} ms CPU in 10 s, {memory:.1} MB working set", cpu_after - cpu_before);
    println!("this test program: {:.1} MB working set", used(std::process::id()).1);
}

/// A plugin that asks its host to restart it (as one does whose delay or ports
/// change) is made again, with its settings, once nothing plays or records.
fn restarts_when_asked(host: &mut PluginHost, steady: bool) {
    let mut song = song(Some(settings(0.5)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), host));
    let first = host.instance(song.plugin).expect("running");
    // At this gain the test plugin asks to be restarted.
    assert!(host.change_setting(song.plugin, GAIN, 0.8125));
    for _ in 0..100 {
        gain_now(&mut processor, &mut controller);
        if host.has_restart_request(song.plugin) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(host.has_restart_request(song.plugin), "the plugin asked");
    assert!(host.restart_asked(&mut song.project, false).is_empty(), "not while something plays or records");
    assert_eq!(host.instance(song.plugin), Some(first), "it carries on meanwhile");

    assert_eq!(host.restart_asked(&mut song.project, true), vec![song.plugin]);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), host));
    let second = host.instance(song.plugin).expect("running again");
    assert_ne!(first, second, "a new instance");
    assert!(!host.has_restart_request(song.plugin), "and it has not asked again");
    assert!((steady_or_now(&mut processor, &mut controller, steady) - 0.8125).abs() < 1.0e-6, "with its settings");
    assert!(host.restart_asked(&mut song.project, true).is_empty(), "once for each request");
}

fn steady_or_now(processor: &mut ld_engine::Processor, controller: &mut ld_engine::Controller, steady: bool) -> f32 {
    if steady {
        #[cfg(windows)]
        return steady_gain(processor, controller);
    }
    gain_now(processor, controller)
}

#[test]
fn a_clap_plugin_that_asks_to_restart_is_made_again_when_nothing_plays() {
    restarts_when_asked(&mut PluginHost::new(catalog()), false);
}

#[cfg(windows)]
#[test]
fn a_clap_plugin_in_a_helper_that_asks_to_restart_is_made_again_when_nothing_plays() {
    restarts_when_asked(&mut outside(), true);
}

/// One that asks again and again is not restarted for ever.
#[test]
fn a_plugin_that_keeps_asking_to_restart_is_given_up_on() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(Some(settings(0.5)));
    let (mut controller, mut processor) = engine(SR);
    let mut made = 0;
    for _ in 0..12 {
        assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
        assert!(host.change_setting(song.plugin, GAIN, 0.8125));
        gain_now(&mut processor, &mut controller);
        if !host.restart_asked(&mut song.project, true).is_empty() {
            made += 1;
        }
    }
    assert!((1..=5).contains(&made), "restarted {made} times");
    assert!(made < 12);
}

/// "Fixture Key" says it rings for 144 000 samples; the others say nothing and
/// are given the two seconds every plugin gets at least.
#[test]
fn a_clap_plugin_that_reports_its_tail_is_given_that_and_one_that_does_not_the_minimum() {
    let mut host = PluginHost::new(catalog());
    let (project, _, key, _) = key_song();
    let tail_of = |host: &mut PluginHost, project: &Project, plugin: FxId| {
        let slot = project.fx_slot(plugin).unwrap().clone();
        let mut offline = host.offline();
        let supplied = ld_engine::EffectProvider::supply(&mut offline, &slot, SR, &|_| false).expect("loaded");
        supplied.effect.expect("an effect").tail_seconds()
    };
    assert!((tail_of(&mut host, &project, key) - 144_000.0 / f64::from(SR)).abs() < 1.0e-9);
    let song = song(Some(settings(0.5)));
    assert_eq!(tail_of(&mut host, &song.project, song.plugin), 2.0);
    host.collect();
}

#[path = "clap/automation.rs"]
mod automation;
