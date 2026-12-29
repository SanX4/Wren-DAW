//! Finding installed plugins.
//!
//! Learning what a plugin file contains means loading it, which runs its code.
//! A broken one can crash or hang, so each file is loaded by a short-lived copy
//! of the running program: it is started with [`CHILD_FLAG`] and answers on
//! standard output. Any program that scans must call [`run_child_if_asked`]
//! first thing in `main`.

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime};

pub const CHILD_FLAG: &str = "--scan-vst3";
/// The name of the environment variable that limits [`installed_files`].
pub const ONLY_THESE: &str = "WREN_PLUGIN_FILES";
/// A plugin file that has not answered by now is given up on.
pub const TIMEOUT: Duration = Duration::from_secs(60);

// Plugins may print while they load, so the answer's lines are marked.
const PLUGIN_LINE: &str = "ld-scan-plugin ";
const FAILED_LINE: &str = "ld-scan-failed ";
const END_LINE: &str = "ld-scan-end";

/// One plugin. A file can hold several.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginEntry {
    /// What a project's effect slot stores.
    pub kind: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    /// An instrument makes sound from notes.
    pub instrument: bool,
    /// The `.vst3` or `.clap` file or folder it is in.
    pub file: PathBuf,
}

/// Tells whether a plugin file changed since it was scanned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub size: u64,
    /// Seconds since 1970.
    pub modified: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScannedFile {
    pub path: PathBuf,
    pub stamp: Stamp,
    pub plugins: Vec<PluginEntry>,
    /// Why nothing could be read from the file.
    pub error: Option<String>,
}

/// What the last scan found. It is saved so that starting the program does not
/// load every plugin again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub files: Vec<ScannedFile>,
}

impl Catalog {
    pub fn plugins(&self) -> impl Iterator<Item = &PluginEntry> {
        self.files.iter().flat_map(|f| &f.plugins)
    }

    pub fn find(&self, kind: &str) -> Option<&PluginEntry> {
        self.plugins().find(|p| p.kind == kind)
    }

    /// The plugins that process audio, ordered by maker and then name. A plugin
    /// installed in two places is listed once.
    pub fn effects(&self) -> Vec<&PluginEntry> {
        self.sorted(false)
    }

    /// The instruments, in the same order.
    pub fn instruments(&self) -> Vec<&PluginEntry> {
        self.sorted(true)
    }

    fn sorted(&self, instruments: bool) -> Vec<&PluginEntry> {
        let mut list: Vec<&PluginEntry> = self.plugins().filter(|p| p.instrument == instruments).collect();
        list.sort_by_key(|p| (p.vendor.to_lowercase(), p.name.to_lowercase(), p.kind.clone()));
        list.dedup_by(|a, b| a.kind == b.kind);
        list
    }

    /// Whether `installed` differs from what this catalog was built from.
    pub fn is_stale(&self, installed: &[(PathBuf, Stamp)]) -> bool {
        self.files.len() != installed.len()
            || installed
                .iter()
                .any(|(path, stamp)| !self.files.iter().any(|f| f.path == *path && f.stamp == *stamp))
    }

    /// An unreadable or missing file gives an empty catalog.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)
    }
}

fn is_clap_file(path: &Path) -> bool {
    soundcraft_clap_host::scan::is_clap_path(path)
}

fn stamp(path: &Path) -> Stamp {
    // A bundle is a folder; the library inside it is what changes on update.
    let binary = if is_clap_file(path) {
        soundcraft_clap_host::scan::bundle_executable(path)
    } else {
        soundcraft_vst3_host::scan::bundle_binary(path)
    };
    let binary = binary.unwrap_or_else(|| path.to_path_buf());
    let Ok(data) = std::fs::metadata(binary) else { return Stamp::default() };
    let modified = data
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Stamp { size: data.len(), modified }
}

/// The plugin files in the standard VST3 and CLAP folders (and those in
/// `CLAP_PATH`). Nothing is loaded.
///
/// With `WREN_PLUGIN_FILES` set, a list of files in the way `PATH` is written,
/// only those are looked at. The tests use this so that the plugins installed
/// on the computer are never loaded.
pub fn installed_files() -> Vec<(PathBuf, Stamp)> {
    if let Some(only) = std::env::var_os(ONLY_THESE) {
        return std::env::split_paths(&only).filter(|p| !p.as_os_str().is_empty()).map(|path| (path.clone(), stamp(&path))).collect();
    }
    let vst3 = soundcraft_vst3_host::scan::find_bundles(&soundcraft_vst3_host::scan::default_search_paths());
    let clap = soundcraft_clap_host::scan::find_bundles(&soundcraft_clap_host::scan::default_search_paths());
    vst3.into_iter()
        .chain(clap)
        .map(|path| {
            let stamp = stamp(&path);
            (path, stamp)
        })
        .collect()
}

/// Builds a catalog of `installed`, loading only files that are new or have
/// changed since `previous`. With `everything`, all of them are loaded again.
/// `progress` is told the file about to be loaded.
pub fn update(
    previous: &Catalog,
    installed: &[(PathBuf, Stamp)],
    program: &Path,
    everything: bool,
    mut progress: impl FnMut(usize, usize, &Path),
) -> Catalog {
    let files = installed
        .iter()
        .enumerate()
        .map(|(index, (path, stamp))| {
            let known = previous.files.iter().find(|f| f.path == *path && f.stamp == *stamp);
            if let Some(known) = known.filter(|_| !everything) {
                return known.clone();
            }
            progress(index, installed.len(), path);
            let (plugins, error) = match scan_file(program, path, TIMEOUT) {
                Ok(plugins) => (plugins, None),
                Err(e) => (Vec::new(), Some(e)),
            };
            ScannedFile { path: path.clone(), stamp: *stamp, plugins, error }
        })
        .collect();
    Catalog { files }
}

/// Reads one plugin file's contents by running `program` as a scanner.
pub fn scan_file(program: &Path, file: &Path, timeout: Duration) -> Result<Vec<PluginEntry>, String> {
    let mut command = Command::new(program);
    command.arg(CHILD_FLAG).arg(file).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|e| format!("could not start the scanner: {e}"))?;
    let output = child.stdout.take().ok_or("the scanner has no output")?;
    let (sender, lines) = channel();
    // Read on a thread so that a silent child cannot block past the deadline.
    std::thread::spawn(move || {
        for line in BufReader::new(output).split(b'\n').map_while(Result::ok) {
            if sender.send(String::from_utf8_lossy(&line).trim_end().to_string()).is_err() {
                break;
            }
        }
    });

    let deadline = Instant::now() + timeout;
    let mut plugins = Vec::new();
    let result = loop {
        match lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(line) => {
                // A plugin's own unfinished line may share ours.
                if let Some(at) = line.find(PLUGIN_LINE) {
                    match serde_json::from_str(&line[at + PLUGIN_LINE.len()..]) {
                        Ok(plugin) => plugins.push(plugin),
                        Err(e) => break Err(format!("unreadable answer: {e}")),
                    }
                } else if let Some(at) = line.find(FAILED_LINE) {
                    break Err(line[at + FAILED_LINE.len()..].to_string());
                } else if line.contains(END_LINE) {
                    break Ok(plugins);
                }
            }
            Err(RecvTimeoutError::Timeout) => break Err("it did not answer in time".to_string()),
            Err(RecvTimeoutError::Disconnected) => {
                let status = child.wait().map_or_else(|e| e.to_string(), |s| s.to_string());
                break Err(format!("loading it ended the scanner ({status})"));
            }
        }
    };
    // Give a finished scanner a moment to unload the plugin, then end it.
    let grace = Instant::now() + Duration::from_secs(5);
    while result.is_ok() && matches!(child.try_wait(), Ok(None)) && Instant::now() < grace {
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// If the arguments are a scan request, answers it and returns the exit code;
/// the program should then end without doing anything else.
pub fn run_child_if_asked(mut args: impl Iterator<Item = OsString>) -> Option<i32> {
    if args.next()? != CHILD_FLAG {
        return None;
    }
    let file = PathBuf::from(args.next()?);
    let mut out = std::io::stdout();
    let entry = |kind, name, vendor, version, instrument| PluginEntry { kind, name, vendor, version, instrument, file: file.clone() };
    let found: Result<Vec<PluginEntry>, String> = if is_clap_file(&file) {
        soundcraft_clap_host::load_bundle(&file)
            .map(|list| list.into_iter().map(|p| entry(p.id, p.name, p.vendor, p.version, p.is_instrument)).collect())
            .map_err(|e| e.to_string())
    } else {
        soundcraft_vst3_host::load_bundle(&file)
            .map(|list| list.into_iter().map(|p| entry(p.id, p.name, p.vendor, p.version, p.is_instrument)).collect())
            .map_err(|e| e.to_string())
    };
    let code = match found {
        Ok(list) => {
            for entry in list {
                if let Ok(json) = serde_json::to_string(&entry) {
                    let _ = writeln!(out, "\n{PLUGIN_LINE}{json}");
                }
            }
            let _ = writeln!(out, "\n{END_LINE}");
            0
        }
        Err(e) => {
            let _ = writeln!(out, "\n{FAILED_LINE}{}", e.to_string().replace(['\r', '\n'], " "));
            1
        }
    };
    // The answer is sent before unloading, which some plugins do badly.
    let _ = out.flush();
    soundcraft_vst3_host::shutdown();
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: &str, name: &str, vendor: &str, instrument: bool) -> PluginEntry {
        PluginEntry {
            kind: kind.into(),
            name: name.into(),
            vendor: vendor.into(),
            version: "1".into(),
            instrument,
            file: "x.vst3".into(),
        }
    }

    fn file(path: &str, size: u64, plugins: Vec<PluginEntry>) -> ScannedFile {
        ScannedFile { path: path.into(), stamp: Stamp { size, modified: 1 }, plugins, error: None }
    }

    #[test]
    fn effects_are_sorted_without_instruments_or_repeats() {
        let catalog = Catalog {
            files: vec![
                file("a", 1, vec![entry("vst3:2", "Zed", "beta", false), entry("vst3:3", "Keys", "Alpha", true)]),
                file("b", 1, vec![entry("vst3:1", "amp", "Alpha", false)]),
                file("c", 1, vec![entry("vst3:2", "Zed", "beta", false)]),
            ],
        };
        let names: Vec<&str> = catalog.effects().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["amp", "Zed"]);
        let instruments: Vec<&str> = catalog.instruments().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(instruments, ["Keys"]);
        assert_eq!(catalog.find("vst3:3").unwrap().name, "Keys");
        assert!(catalog.find("vst3:9").is_none());
    }

    #[test]
    fn a_catalog_goes_stale_when_files_come_go_or_change() {
        let catalog = Catalog { files: vec![file("a", 10, vec![]), file("b", 20, vec![])] };
        let now = |list: &[(&str, u64)]| -> Vec<(PathBuf, Stamp)> {
            list.iter().map(|(p, size)| (PathBuf::from(p), Stamp { size: *size, modified: 1 })).collect()
        };
        assert!(!catalog.is_stale(&now(&[("b", 20), ("a", 10)])));
        assert!(catalog.is_stale(&now(&[("a", 10)])));
        assert!(catalog.is_stale(&now(&[("a", 10), ("c", 20)])));
        assert!(catalog.is_stale(&now(&[("a", 11), ("b", 20)])));
    }

    #[test]
    fn only_a_scan_request_is_taken_as_one() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>().into_iter();
        assert_eq!(run_child_if_asked(args(&[])), None);
        assert_eq!(run_child_if_asked(args(&["song.wren"])), None);
        assert_eq!(run_child_if_asked(args(&["--screenshot", "x.png"])), None);
    }

    #[test]
    fn a_scanner_that_cannot_start_is_an_error() {
        let error = scan_file(Path::new("no-such-program"), Path::new("x.vst3"), Duration::from_secs(1));
        assert!(error.unwrap_err().starts_with("could not start"));
    }
}
