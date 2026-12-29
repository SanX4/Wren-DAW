//! `wren-cli render` with a plugin, as a person runs it: the program itself.
//!
//! The plugin is the small CLAP gain effect in `vendor/soundcraft`. The
//! plugins installed on this computer are never loaded: `WREN_PLUGIN_FILES`
//! limits what is looked for to the one test file.

use ld_core::{Blob, Project, persist};
use ld_media::AudioData;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

const SR: u32 = 48_000;

/// Builds the test plugin once and installs it as a `.clap` file.
fn plugin_file() -> &'static Path {
    static FILE: OnceLock<PathBuf> = OnceLock::new();
    FILE.get_or_init(|| {
        let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
        // Built from a copy, so that nothing is written into the vendored code.
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/soundcraft/clap-host/tests/fixture");
        let copy = tmp.join("render-clap-fixture-source");
        std::fs::create_dir_all(copy.join("src")).unwrap();
        for file in ["Cargo.toml", "Cargo.lock", "src/lib.rs"] {
            std::fs::copy(original.join(file), copy.join(file)).unwrap();
        }
        let target = tmp.join("render-clap-fixture-target");
        let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args(["build", "--offline", "--quiet", "--manifest-path"])
            .arg(copy.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .env_remove("RUSTFLAGS")
            .status()
            .expect("run cargo");
        assert!(status.success(), "building the test plugin failed");
        let built = if cfg!(windows) { "clap_fixture.dll" } else { "libclap_fixture.so" };
        let file = tmp.join("render-fixture.clap");
        std::fs::copy(target.join("debug").join(built), &file).unwrap();
        file
    })
}

fn source() -> Vec<f32> {
    (0..4_800).map(|i| (i % 97) as f32 / 400.0 - 0.1).collect()
}

/// A song of one track with the gain plugin at a gain of a half, saved in a
/// folder of its own.
fn song_folder(name: &str) -> (PathBuf, PathBuf) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("render-plugins-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let audio = AudioData::new(vec![source()], SR);
    ld_media::write_wav(&folder.join("di.wav"), &audio, ld_media::WavFormat::Float32).unwrap();
    // The scanner is this program, as it is for a person.
    let scanned = ld_vst::scan::scan_file(Path::new(env!("CARGO_BIN_EXE_wren-cli")), plugin_file(), std::time::Duration::from_secs(60))
        .expect("the test plugin is scanned");
    let kind = scanned.iter().find(|p| p.name == "Fixture Gain").unwrap().kind.clone();

    let mut project = Project::default();
    let track = project.add_track("Guitar");
    let media = project.add_media(folder.join("di.wav"), audio.duration(), 1, SR);
    project.add_audio_clip(track, media, 0.0).unwrap();
    let plugin = project.add_fx(Some(track), &kind, Default::default()).unwrap();
    let mut state = 0.5_f64.to_le_bytes().to_vec();
    state.extend_from_slice(&0.0_f64.to_le_bytes());
    project.fx_slot_mut(plugin).unwrap().state = Some(Blob::new(state));
    let file = folder.join("song.wren");
    persist::save(&project, &file).unwrap();
    (folder, file)
}

fn render(folder: &Path, project: &Path, extra: &[&str]) -> (Output, PathBuf) {
    let out = folder.join(format!("mix{}.wav", extra.len()));
    let output = Command::new(env!("CARGO_BIN_EXE_wren-cli"))
        .env("APPDATA", folder.join("appdata"))
        .env("WREN_PLUGIN_FILES", plugin_file())
        .current_dir(folder)
        .arg("render")
        .arg(project)
        .arg(&out)
        .args(["--no-tail", "--bits", "32"])
        .args(extra)
        .output()
        .expect("run wren-cli");
    (output, out)
}

fn assert_halved(file: &Path) {
    let mut reader = hound::WavReader::open(file).unwrap();
    let left: Vec<f32> = reader.samples::<f32>().step_by(2).map(Result::unwrap).collect();
    let source = source();
    assert_eq!(left.len(), source.len());
    // The plugin's reported delay of 3 samples is cut from the front.
    for i in 0..source.len() - 3 {
        assert!((left[i] - 0.5 * source[i + 3]).abs() < 1.0e-6, "sample {i}: {} against {}", left[i], 0.5 * source[i + 3]);
    }
}

/// Without a word about it, each plugin runs in a process of its own, so that
/// one that crashes costs the render and not the program.
#[cfg(windows)]
#[test]
fn render_runs_plugins_in_their_own_processes() {
    let (folder, project) = song_folder("outside");
    let (output, out) = render(&folder, &project, &[]);
    let said = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("plugins in their own processes"), "{said}");
    assert_halved(&out);
}

#[cfg(windows)]
#[test]
fn render_can_run_plugins_inside_itself_when_asked() {
    let (folder, project) = song_folder("inside");
    let (output, out) = render(&folder, &project, &["--inside"]);
    let said = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    assert!(!said.contains("plugins in their own processes"), "{said}");
    assert_halved(&out);
}
