//! The whole path with a real VST3 file: the small test plugin that comes with
//! the host library is built, then loaded, run, saved and exported.
//!
//! Its "Fixture Gain" multiplies by twice its one stored value. It also reports
//! a delay of 3 samples that it does not really have, which shows what the
//! engine does with a reported delay.

use ld_core::{Blob, ClipId, FxId, Project, TrackId};
use ld_engine::render::{RenderError, RenderOptions, prepare};
use ld_engine::{LiveOptions, LoadedMedia, MediaLibrary, engine};
use ld_media::AudioData;
use ld_vst::scan::{Catalog, PluginEntry, ScannedFile};
use ld_vst::{PluginHost, PluginStatus, UserChange};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const SR: u32 = 48_000;
const REPORTED_LATENCY: usize = 3;

/// Builds the test plugin once and installs it as a `.vst3` folder.
fn bundle() -> &'static Path {
    static BUNDLE: OnceLock<PathBuf> = OnceLock::new();
    BUNDLE.get_or_init(|| {
        let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
        // Built from a copy, so that nothing is written into the vendored code.
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/soundcraft/vst3-host/tests/fixture");
        let copy = tmp.join("vst3-fixture-source");
        std::fs::create_dir_all(copy.join("src")).unwrap();
        for file in ["Cargo.toml", "src/lib.rs"] {
            std::fs::copy(original.join(file), copy.join(file)).unwrap();
        }
        let target = tmp.join("vst3-fixture-target");
        let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args(["build", "--offline", "--quiet", "--manifest-path"])
            .arg(copy.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .env_remove("RUSTFLAGS")
            .status()
            .expect("run cargo");
        assert!(status.success(), "building the test plugin failed");
        let bundle = tmp.join(format!("installed-{}", std::process::id())).join("Fixture.vst3");
        let (folder, library, built) = if cfg!(windows) {
            ("x86_64-win", "Fixture.vst3", "vst3_fixture.dll")
        } else if cfg!(target_os = "macos") {
            ("MacOS", "Fixture", "libvst3_fixture.dylib")
        } else {
            ("x86_64-linux", "Fixture.so", "libvst3_fixture.so")
        };
        let folder = bundle.join("Contents").join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(target.join("debug").join(built), folder.join(library)).unwrap();
        bundle
    })
}

fn catalog() -> Catalog {
    let plugins: Vec<PluginEntry> = soundcraft_vst3_host::load_bundle(bundle())
        .unwrap()
        .into_iter()
        .map(|d| PluginEntry {
            kind: d.id,
            name: d.name,
            vendor: d.vendor,
            version: d.version,
            instrument: d.is_instrument,
            file: bundle().to_path_buf(),
        })
        .collect();
    Catalog {
        files: vec![ScannedFile { path: bundle().to_path_buf(), stamp: Default::default(), plugins, error: None }],
    }
}

fn gain_kind() -> String {
    catalog().plugins().find(|p| p.name == "Fixture Gain").unwrap().kind.clone()
}

/// The test plugin's settings, in the host library's container: the processor's
/// stored value and no separate controller state.
fn settings(stored: f64) -> Blob {
    let mut bytes = b"SCV3".to_vec();
    bytes.extend_from_slice(&8_u32.to_le_bytes());
    bytes.extend_from_slice(&stored.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    Blob::new(bytes)
}

/// The processor's stored value in settings the plugin has given. After it
/// comes the window side's own state.
fn stored_value(settings: &Option<Blob>) -> f64 {
    let bytes = settings.as_ref().expect("settings are stored").bytes();
    assert!(bytes.starts_with(b"SCV3"));
    f64::from_le_bytes(bytes[8..16].try_into().unwrap())
}

fn source() -> Vec<f32> {
    (0..4_800).map(|i| (i % 97) as f32 / 400.0 - 0.1).collect()
}

struct Song {
    project: Project,
    library: MediaLibrary,
    track: TrackId,
    _clip: ClipId,
    plugin: FxId,
}

fn song(stored: Option<Blob>) -> Song {
    let mut project = Project::default();
    let mut library = MediaLibrary::new(SR);
    let track = project.add_track("Guitar");
    let audio = AudioData::new(vec![source()], SR);
    let media = project.add_media("di.wav".into(), audio.duration(), 1, SR);
    library.insert("di.wav".into(), LoadedMedia::new(audio, SR));
    let clip = project.add_audio_clip(track, media, 0.0).unwrap();
    let plugin = project.add_fx(Some(track), &gain_kind(), Default::default()).unwrap();
    project.fx_slot_mut(plugin).unwrap().state = stored;
    Song { project, library, track, _clip: clip, plugin }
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

/// What the export should be when the plugin multiplies by `gain`. The reported
/// delay is cut from the front of the render.
fn assert_gain(output: &[f32], gain: f32) {
    let source = source();
    assert_eq!(output.len(), source.len());
    for i in 0..source.len() - REPORTED_LATENCY {
        let want = gain * source[i + REPORTED_LATENCY];
        assert!((output[i] - want).abs() < 1.0e-6, "sample {i}: {} against {want}", output[i]);
    }
}

/// Runs the live engine long enough to pass the transport's fade-in and gives
/// the gain it applied.
fn live_gain(song: &Song, host: &mut PluginHost) -> f32 {
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), host));
    assert!(controller.unavailable_plugins().is_empty(), "{:?}", host.status(song.project.fx_slot(song.plugin).unwrap()));
    controller.play();
    let (mut left, mut right) = (vec![0.0; 1_024], vec![0.0; 1_024]);
    processor.process(&mut left, &mut right);
    assert_eq!(controller.shared().plugin_latency(), REPORTED_LATENCY as u64);
    let source = source();
    let at = (500..1_000).find(|&i| source[i].abs() > 0.05).unwrap();
    left[at] / source[at]
}

#[test]
fn a_plugin_processes_the_export_with_its_stored_settings() {
    let mut host = PluginHost::new(catalog());
    assert_gain(&export(&song(Some(settings(0.25))), &mut host), 0.5);
    assert_gain(&export(&song(Some(settings(1.0))), &mut host), 2.0);
}

#[test]
fn a_new_plugin_puts_its_settings_into_the_project() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(None);
    let (mut controller, _processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(
        matches!(host.status(slot), PluginStatus::Running { latency: 3, has_window: true, window_open: false, warning: None }),
        "{:?}",
        host.status(slot)
    );
    // Once the plugin has had a moment to settle.
    wait_for_settings();
    host.poll(&mut song.project);
    let stored = song.project.fx_slot(song.plugin).unwrap().state.clone().expect("settings were stored");
    assert!(stored.bytes().starts_with(b"SCV3"));
    // Reading them again changes nothing.
    let before = song.project.clone();
    host.capture(&mut song.project);
    host.poll(&mut song.project);
    assert!(song.project.same_content(&before));
}

#[test]
fn loading_stored_settings_is_not_an_edit() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(Some(settings(0.25)));
    let before = song.project.clone();
    assert!((live_gain(&song, &mut host) - 0.5).abs() < 1.0e-6);
    host.capture(&mut song.project);
    host.poll(&mut song.project);
    assert!(song.project.same_content(&before));
}

#[test]
fn settings_survive_saving_and_reopening() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("saved-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("song.wren");
    let mut first = song(None);
    {
        let mut host = PluginHost::new(catalog());
        let (mut controller, _processor) = engine(SR);
        assert!(controller.update_with_plugins(&first.project, &first.library, LiveOptions::default(), &mut host));
        host.poll(&mut first.project);
    }
    // Stands for a change made in the plugin's window.
    first.project.fx_slot_mut(first.plugin).unwrap().state = Some(settings(0.75));
    ld_core::persist::save(&first.project, &file).unwrap();

    let mut reopened = song(None);
    reopened.project = ld_core::persist::load(&file).unwrap();
    // The media path became relative to the project folder; only the plugin
    // matters here.
    reopened.library = {
        let mut library = MediaLibrary::new(SR);
        for media in &reopened.project.media {
            library.insert(media.path.clone(), LoadedMedia::new(AudioData::new(vec![source()], SR), SR));
        }
        library
    };
    assert_gain(&export(&reopened, &mut PluginHost::new(catalog())), 1.5);
}

#[test]
fn another_project_does_not_inherit_a_running_plugin() {
    let mut host = PluginHost::new(catalog());
    let first = song(Some(settings(0.25)));
    let second = song(Some(settings(1.0)));
    assert_eq!(first.plugin, second.plugin, "both projects number their slots alike");
    let (mut controller, mut processor) = engine(SR);
    let mut play = |song: &Song, host: &mut PluginHost| {
        assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), host));
        controller.seek(0.0);
        controller.play();
        let (mut left, mut right) = (vec![0.0; 1_024], vec![0.0; 1_024]);
        processor.process(&mut left, &mut right);
        let source = source();
        let at = (500..1_000).find(|&i| source[i].abs() > 0.05).unwrap();
        left[at] / source[at]
    };
    assert!((play(&first, &mut host) - 0.5).abs() < 1.0e-6);
    host.forget_all();
    assert!((play(&second, &mut host) - 2.0).abs() < 1.0e-6);
}

#[test]
fn settings_that_cannot_be_restored_are_kept_and_reported() {
    let mut host = PluginHost::new(catalog());
    // The test plugin refuses a stored value outside 0 to 1.
    let mut song = song(Some(settings(7.0)));
    let before = song.project.clone();
    live_gain(&song, &mut host);
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(matches!(host.status(slot), PluginStatus::Running { warning: Some(_), .. }));
    host.capture(&mut song.project);
    host.poll(&mut song.project);
    assert!(song.project.same_content(&before), "the unreadable settings are still there");

    let mut offline = host.offline();
    let error = prepare(&song.project, &song.library, options(), &mut offline).err();
    assert!(matches!(error, Some(RenderError::MissingPlugins(_))), "{error:?}");
    assert!(offline.problems()[0].contains("settings"), "{:?}", offline.problems());
}

#[test]
fn a_plugin_that_is_not_installed_is_reported_and_kept() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(Some(settings(0.25)));
    let slot = song.project.fx_slot_mut(song.plugin).unwrap();
    slot.kind = "vst3:00000000000000000000000000000000".into();
    slot.name = Some("Lost Amp".into());
    let before = song.project.clone();
    let (mut controller, _processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert_eq!(controller.unavailable_plugins(), ["Lost Amp"]);
    host.capture(&mut song.project);
    host.poll(&mut song.project);
    assert!(song.project.same_content(&before));
    let slot = song.project.fx_slot(song.plugin).unwrap().clone();
    assert_eq!(host.status(&slot), PluginStatus::Failed("It is not installed on this computer."));

    // Once it is gone from the project it is forgotten.
    song.project.remove_fx(Some(song.track), song.plugin);
    host.poll(&mut song.project);
    assert_eq!(host.status(&slot), PluginStatus::Waiting);
}

/// "Gain" in the test plugin. It shows 0 to 2 and stores half of that.
const GAIN: &str = "7";

/// What a plugin's window reports has to reach the half of the plugin that
/// makes the sound. The test plugin keeps the two apart, as many do.
#[test]
fn a_setting_changed_in_the_window_reaches_the_sound_and_the_project() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(Some(settings(0.25)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    host.poll(&mut song.project);
    assert!(host.change_setting(song.plugin, GAIN, 1.5));
    assert!(!host.change_setting(song.plugin, "no such setting", 1.0));

    controller.play();
    let (mut left, mut right) = (vec![0.0; 1_024], vec![0.0; 1_024]);
    processor.process(&mut left, &mut right);
    let source = source();
    let at = (500..1_000).find(|&i| source[i].abs() > 0.05).unwrap();
    assert!((left[at] / source[at] - 1.5).abs() < 1.0e-6, "gain {}", left[at] / source[at]);

    // The project follows once the plugin has settled.
    std::thread::sleep(std::time::Duration::from_millis(600));
    host.poll(&mut song.project);
    assert_eq!(stored_value(&song.project.fx_slot(song.plugin).unwrap().state), 0.75);
}

#[test]
fn a_bypassed_plugin_still_takes_in_changes() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(Some(settings(0.25)));
    song.project.fx_slot_mut(song.plugin).unwrap().bypass = true;
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    host.poll(&mut song.project);
    assert!(host.change_setting(song.plugin, GAIN, 1.5));

    let (mut left, mut right) = (vec![0.0; 1_024], vec![0.0; 1_024]);
    controller.play();
    processor.process(&mut left, &mut right);
    let source = source();
    let at = (500..1_000).find(|&i| source[i].abs() > 0.05).unwrap();
    assert!((left[at] / source[at] - 1.0).abs() < 1.0e-6, "bypassed sound is untouched");

    // As when saving: the settings are read without waiting.
    host.capture(&mut song.project);
    assert_eq!(stored_value(&song.project.fx_slot(song.plugin).unwrap().state), 0.75);
}

/// The gain the live engine applies now, with the transport already running.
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
fn only_what_the_user_changed_is_reported_as_theirs() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(None);
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    wait_for_settings();
    host.poll(&mut song.project);
    host.capture(&mut song.project);
    assert!(host.take_user_changes().is_empty(), "loading changes nothing");
    let before = song.project.fx_slot(song.plugin).unwrap().state.clone();
    assert!(before.is_some());

    assert!(host.change_setting(song.plugin, GAIN, 1.5));
    // Read before the plugin has taken the change in, as a save might.
    host.capture(&mut song.project);
    gain_now(&mut processor, &mut controller);
    wait_for_settings();
    host.poll(&mut song.project);
    assert_eq!(host.take_user_changes(), [UserChange { slot: song.plugin, before }]);
    assert!(host.take_user_changes().is_empty());
}

/// Copies of one plugin are restarted together when one of them may have gone
/// its own way, which this counts.
#[test]
fn a_change_of_settings_marks_the_copy() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(None);
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    wait_for_settings();
    host.poll(&mut song.project);
    assert_eq!(host.copy_mark(song.plugin).changes, 0, "loading changes nothing");
    let before = song.project.fx_slot(song.plugin).unwrap().state.clone();

    assert!(host.change_setting(song.plugin, GAIN, 1.5));
    gain_now(&mut processor, &mut controller);
    wait_for_settings();
    host.poll(&mut song.project);
    host.capture(&mut song.project);
    assert_eq!(host.copy_mark(song.plugin).changes, 1);

    song.project.fx_slot_mut(song.plugin).unwrap().state = before;
    host.restore(&song.project, song.plugin).unwrap();
    assert_eq!(host.copy_mark(song.plugin).changes, 2, "undo changes it too");
}

/// What undo does: the project gets earlier settings and the running plugin is
/// given them.
#[test]
fn a_running_plugin_takes_earlier_settings() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(Some(settings(0.25)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    wait_for_settings();
    host.poll(&mut song.project);
    let before = song.project.fx_slot(song.plugin).unwrap().state.clone();

    assert!(host.change_setting(song.plugin, GAIN, 1.5));
    assert!((gain_now(&mut processor, &mut controller) - 1.5).abs() < 1.0e-6);
    wait_for_settings();
    host.poll(&mut song.project);
    let after = song.project.fx_slot(song.plugin).unwrap().state.clone();
    assert_eq!(stored_value(&after), 0.75);
    host.take_user_changes();

    for (settings, gain) in [(&before, 0.5), (&after, 1.5), (&before, 0.5)] {
        song.project.fx_slot_mut(song.plugin).unwrap().state = settings.clone();
        host.restore(&song.project, song.plugin).unwrap();
        assert!((gain_now(&mut processor, &mut controller) - gain).abs() < 1.0e-6);
        // Neither at once nor later does this count as a change.
        host.capture(&mut song.project);
        wait_for_settings();
        host.poll(&mut song.project);
        host.capture(&mut song.project);
        assert_eq!(&song.project.fx_slot(song.plugin).unwrap().state, settings);
        assert!(host.take_user_changes().is_empty());
    }
    // The same instance throughout: nothing was loaded again.
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(matches!(host.status(slot), PluginStatus::Running { warning: None, .. }));
}

#[test]
fn settings_a_running_plugin_refuses_are_reported() {
    let mut host = PluginHost::new(catalog());
    let mut song = song(Some(settings(0.25)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    host.poll(&mut song.project);
    // The test plugin refuses a stored value outside 0 to 1.
    song.project.fx_slot_mut(song.plugin).unwrap().state = Some(settings(7.0));
    let error = host.restore(&song.project, song.plugin).unwrap_err();
    assert!(error.contains("settings"), "{error}");
    assert!((gain_now(&mut processor, &mut controller) - 0.5).abs() < 1.0e-6, "it plays on as it was");
    host.capture(&mut song.project);
    assert_eq!(stored_value(&song.project.fx_slot(song.plugin).unwrap().state), 7.0);
}

#[test]
fn windows_only_open_on_the_main_thread() {
    let mut host = PluginHost::new(catalog());
    let song = song(None);
    live_gain(&song, &mut host);
    // Tests do not run on the main thread, so no window appears.
    let error = host.open_window(song.plugin).unwrap_err();
    assert!(error.contains("main thread"), "{error}");
}

/// "Fixture Key" adds its sidechain input to its main input while the host has
/// switched the sidechain on.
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
    let kind = catalog().plugins().find(|p| p.name == "Fixture Key").unwrap().kind.clone();
    let plugin = project.add_fx(Some(pad), &kind, Default::default()).unwrap();
    (project, library, plugin, kick)
}

#[test]
fn a_plugin_hears_its_sidechain_in_exports() {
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
fn switching_the_sidechain_on_and_off_takes_effect_live() {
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
    project.set_fx_sidechain(plugin, Some(kick));
    assert!((level(&project, &mut host) - 0.375).abs() < 1.0e-6, "a new instance with its sidechain on");
    project.set_fx_sidechain(plugin, None);
    assert!((level(&project, &mut host) - 0.25).abs() < 1.0e-6, "and off again");
    host.collect();
}

#[test]
fn a_plugin_without_a_sidechain_input_says_so() {
    let mut host = PluginHost::new(catalog());
    let song = song(Some(settings(0.25)));
    live_gain(&song, &mut host);
    assert_eq!(host.has_sidechain_input(song.plugin), Some(false));
}

#[cfg(windows)]
#[test]
fn a_vst3_plugin_in_a_helper_exports_and_plays_like_one_inside() {
    let helper = helper_program();
    assert!(helper.exists(), "the helper is built with the tests: {}", helper.display());
    let mut host = PluginHost::new(catalog());
    host.set_helper(helper);
    assert_gain(&export(&song(Some(settings(0.25))), &mut host), 0.5);

    let mut song = song(None);
    let (mut controller, _processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    assert!(host.helper_process_id(song.plugin).is_some());
    let slot = song.project.fx_slot(song.plugin).unwrap();
    assert!(
        matches!(host.status(slot), PluginStatus::Running { latency: 3, has_window: true, window_open: false, warning: None }),
        "{:?}",
        host.status(slot)
    );
    // A new plugin's own settings reach the project from the helper.
    wait_for_settings();
    host.poll(&mut song.project);
    let stored = song.project.fx_slot(song.plugin).unwrap().state.clone().expect("settings were stored");
    assert!(stored.bytes().starts_with(b"SCV3"));
    let before = song.project.clone();
    host.capture(&mut song.project);
    host.poll(&mut song.project);
    assert!(song.project.same_content(&before), "reading them again changes nothing");
}

/// An export's plugins in helpers start on other threads, so the window does
/// not wait for them, and then render as they would have.
#[cfg(windows)]
#[test]
fn an_exports_plugins_start_without_holding_the_main_thread() {
    let mut host = PluginHost::new(catalog());
    host.set_helper(helper_program());
    let song = song(Some(settings(0.25)));
    let slots: Vec<_> = ld_engine::render::export_project(&song.project).fx_slots().cloned().collect();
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
}

/// Without a helper, or with one the user keeps inside, an export's plugins are
/// loaded one call at a time and then render the same.
#[test]
fn an_exports_plugins_inside_wren_load_one_at_a_time() {
    let mut host = PluginHost::new(catalog());
    let song = song(Some(settings(0.25)));
    let slots: Vec<_> = ld_engine::render::export_project(&song.project).fx_slots().cloned().collect();
    let here: Vec<_> = host.loads_here(&slots).into_iter().cloned().collect();
    assert_eq!(here.iter().map(|s| s.id).collect::<Vec<_>>(), [song.plugin]);
    let mut starting = host.start_offline(&slots, SR);
    host.load_offline(&mut starting, &here[0], SR);
    let ready = starting.ready().expect("nothing starts elsewhere");
    let mut offline = host.offline_with(ready);
    let prepared = prepare(&song.project, &song.library, options(), &mut offline).unwrap();
    assert!(offline.problems().is_empty(), "{:?}", offline.problems());
    assert_gain(prepared.run(|_| true).unwrap().audio.left(), 0.5);
}

/// The example program built with the tests, which runs plugins for them.
#[cfg(windows)]
fn helper_program() -> PathBuf {
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    Path::new(env!("CARGO_TARGET_TMPDIR")).parent().unwrap().join(profile).join("examples").join("plugin_host.exe")
}

/// A VST3 plugin's sidechain is switched on and off in the instance that is
/// running, with its settings, instead of loading the plugin again.
#[test]
fn a_vst3_sidechain_is_switched_without_loading_the_plugin_again() {
    let mut host = PluginHost::new(catalog());
    let (mut project, library, plugin, kick) = key_song();
    let (mut controller, mut processor) = engine(SR);
    let mut level = |project: &Project, host: &mut PluginHost| {
        assert!(controller.update_with_plugins(project, &library, LiveOptions::default(), host));
        controller.seek(0.0);
        controller.play();
        let (mut left, mut right) = (vec![0.0; 1_024], vec![0.0; 1_024]);
        // The switch is made by the audio thread at the start of the next block.
        processor.process(&mut left, &mut right);
        processor.process(&mut left, &mut right);
        controller.stop();
        processor.process(&mut left.clone(), &mut right);
        left[1_000]
    };
    assert!((level(&project, &mut host) - 0.25).abs() < 1.0e-6);
    let instance = host.instance(plugin).expect("running");
    project.set_fx_sidechain(plugin, Some(kick));
    assert!((level(&project, &mut host) - 0.375).abs() < 1.0e-6, "the key is heard");
    assert_eq!(host.instance(plugin), Some(instance), "the same instance");
    project.set_fx_sidechain(plugin, None);
    assert!((level(&project, &mut host) - 0.25).abs() < 1.0e-6, "and not heard again");
    assert_eq!(host.instance(plugin), Some(instance), "still the same");
    host.collect();
}

#[cfg(windows)]
#[test]
fn a_vst3_sidechain_is_switched_in_place_in_a_helper_too() {
    let mut host = PluginHost::new(catalog());
    host.set_helper(helper_program());
    let (mut project, library, plugin, kick) = key_song();
    let (mut controller, mut processor) = engine(SR);
    let mut level = |project: &Project, host: &mut PluginHost| {
        assert!(controller.update_with_plugins(project, &library, LiveOptions::default(), host));
        controller.seek(0.0);
        controller.play();
        let (mut left, mut right) = (vec![0.0; 1_024], vec![0.0; 1_024]);
        // A block or two may be silent while the helper switches.
        for _ in 0..100 {
            processor.process(&mut left, &mut right);
            if left[1_000] != 0.0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let heard = left[1_000];
        controller.stop();
        processor.process(&mut left.clone(), &mut right);
        heard
    };
    assert!((level(&project, &mut host) - 0.25).abs() < 1.0e-6);
    let (instance, helper) = (host.instance(plugin).unwrap(), host.helper_process_id(plugin).unwrap());
    project.set_fx_sidechain(plugin, Some(kick));
    assert!((level(&project, &mut host) - 0.375).abs() < 1.0e-6, "the key is heard");
    project.set_fx_sidechain(plugin, None);
    assert!((level(&project, &mut host) - 0.25).abs() < 1.0e-6, "and not heard again");
    assert_eq!(host.instance(plugin), Some(instance), "the same instance");
    assert_eq!(host.helper_process_id(plugin), Some(helper), "in the same helper");
    host.collect();
}

#[path = "fixture/automation.rs"]
mod automation;
