//! Putting a downloaded version in place of this one.
//!
//! A program cannot replace itself while it runs. So Wren gets everything ready
//! in its `update` folder, copies itself there as `updater.exe`, and closes. The
//! copy waits for it to be gone, runs the setup program (an installed Wren) or
//! swaps the files (a portable one), writes down how that went, and opens Wren
//! again. If anything fails, the version that was there stays.

use crate::settings::{portable_root, update_dir};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The first argument of the copy that finishes an update.
const FINISH: &str = "--finish-update";
const UPDATER: &str = "updater.exe";
const JOB: &str = "job.json";
const OUTCOME: &str = "outcome.json";
const PROGRAM: &str = "wren.exe";
/// How long Wren may take to close, with its plugins.
const CLOSING: Duration = Duration::from_secs(60);
/// How long to keep trying a file that is still in use.
const IN_USE: Duration = Duration::from_secs(10);

/// How this Wren came to be on the computer, which decides how it is updated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// By the setup program, for one user or for everyone.
    Installed { everyone: bool },
    /// Unzipped, with `portable.txt` beside it.
    Portable,
}

impl Kind {
    /// `None` for a copy that is neither, such as one just built: it is not
    /// known how to update that.
    pub fn of_this_copy() -> Option<Kind> {
        if portable_root().is_some() {
            return Some(Kind::Portable);
        }
        let program = std::env::current_exe().ok()?;
        installed_in(program.parent()?)
    }
}

#[cfg(windows)]
fn installed_in(folder: &Path) -> Option<Kind> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let here = folder.canonicalize().ok()?;
    let is_here = |place: Option<PathBuf>| place.and_then(|p| p.canonicalize().ok()).is_some_and(|p| p == here);
    if is_here(setup_folder(HKEY_CURRENT_USER)) {
        Some(Kind::Installed { everyone: false })
    } else if is_here(setup_folder(HKEY_LOCAL_MACHINE)) {
        Some(Kind::Installed { everyone: true })
    } else {
        None
    }
}

#[cfg(not(windows))]
fn installed_in(_: &Path) -> Option<Kind> {
    None
}

/// The folder the setup program noted in the registry. The key's name is
/// `AppGuid` in `installer/wren.iss`.
#[cfg(windows)]
fn setup_folder(root: windows::Win32::System::Registry::HKEY) -> Option<PathBuf> {
    use windows::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::w;
    let mut text = [0u16; 1024];
    let mut bytes = size_of_val(&text) as u32;
    // SAFETY: the names are null-terminated, and `bytes` is the size of `text`.
    let read = unsafe {
        RegGetValueW(
            root,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{CBFCEB07-B2F9-4A32-A298-A4930E734FED}_is1"),
            w!("Inno Setup: App Path"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    let end = text.iter().position(|&c| c == 0)?;
    (read.is_ok() && end > 0).then(|| String::from_utf16_lossy(&text[..end]).into())
}

/// Windows' own SHA-256.
#[cfg(windows)]
pub(crate) fn sha256(bytes: &[u8]) -> Result<[u8; 32], String> {
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut sum = [0; 32];
    // SAFETY: both buffers are passed with their own lengths.
    let done = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut sum) };
    if done.is_ok() { Ok(sum) } else { Err("Windows could not check the download.".into()) }
}

#[cfg(not(windows))]
pub(crate) fn sha256(_: &[u8]) -> Result<[u8; 32], String> {
    Err("Updating works only on Windows.".into())
}

/// What replaces this version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Payload {
    /// The setup program, with its checksum, looked at again before it runs: it
    /// may have waited for hours.
    Setup { file: PathBuf, sha256: [u8; 32], everyone: bool },
    /// A folder of files that take the place of the ones beside the program.
    Files(PathBuf),
}

/// A new version, checked and waiting for Wren to close.
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    version: String,
    folder: PathBuf,
    payload: Payload,
}

/// What the updater is to do.
#[derive(Debug, Serialize, Deserialize)]
struct Job {
    version: String,
    payload: Payload,
    /// The program to replace and open again, and its process.
    program: PathBuf,
    process: u32,
    /// The project to open again.
    project: Option<PathBuf>,
}

/// How an update went: the version it was to, and what went wrong.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub version: String,
    pub problem: Option<String>,
}

/// Held while the update folder is being emptied or filled.
static FOLDER: Mutex<()> = Mutex::new(());
/// The update folder of a job to start once Wren has closed.
static WAITING: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Writes a download that has been checked into the update folder and, for a
/// portable copy, unzips it.
pub(crate) fn prepare(file: &[u8], name: &str, version: &str, kind: Kind, cancel: &AtomicBool) -> Result<Ready, String> {
    let folder = update_dir().ok_or("There is no folder to keep the new version in.")?;
    prepare_in(folder, file, name, version, kind, cancel)
}

fn prepare_in(
    folder: PathBuf,
    file: &[u8],
    name: &str,
    version: &str,
    kind: Kind,
    cancel: &AtomicBool,
) -> Result<Ready, String> {
    let _held = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    if cancel.load(Ordering::Relaxed) {
        return Err("Stopped.".into());
    }
    let failed = |e: io::Error| format!("The new version could not be saved: {e}");
    if folder.exists() {
        fs::remove_dir_all(&folder).map_err(failed)?;
    }
    fs::create_dir_all(&folder).map_err(failed)?;
    let saved = folder.join(name);
    fs::write(&saved, file).map_err(failed)?;
    let payload = match kind {
        Kind::Installed { everyone } => Payload::Setup { file: saved, sha256: sha256(file)?, everyone },
        Kind::Portable => {
            let new = folder.join("new");
            fs::create_dir(&new).map_err(failed)?;
            unzip(&saved, &new)?;
            let _ = fs::remove_file(&saved);
            // The zip holds one folder with everything in it.
            let inside = new.join(format!("Wren-{version}-portable"));
            if !inside.join(PROGRAM).is_file() {
                return Err("The new version has no Wren in it.".into());
            }
            Payload::Files(inside)
        }
    };
    Ok(Ready { version: version.into(), folder, payload })
}

/// Unzips with the `tar` that comes with Windows 10 and 11, which also reads zip
/// files.
fn unzip(file: &Path, into: &Path) -> Result<(), String> {
    let windows = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let mut tar = Command::new(windows.join("System32").join("tar.exe"));
    tar.arg("-xf").arg(file).arg("-C").arg(into);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        tar.creation_flags(CREATE_NO_WINDOW);
    }
    match tar.output() {
        Ok(done) if done.status.success() => Ok(()),
        Ok(done) => Err(format!("The new version could not be unzipped: {}", String::from_utf8_lossy(&done.stderr).trim())),
        Err(e) => Err(format!("The new version could not be unzipped: {e}")),
    }
}

/// Sets everything up so that [`start_waiting`] replaces this program and opens
/// `project` again. Wren must close next.
pub fn arm(ready: &Ready, project: Option<PathBuf>) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| format!("Wren could not find its own file: {e}"))?;
    let there = match &ready.payload {
        Payload::Setup { file, .. } => file.is_file(),
        Payload::Files(folder) => folder.join(PROGRAM).is_file(),
    };
    if !there {
        return Err("The downloaded version is no longer there. Download it again.".into());
    }
    let failed = |e: io::Error| format!("The update could not be set up: {e}");
    let job = Job {
        version: ready.version.clone(),
        payload: ready.payload.clone(),
        program: program.clone(),
        process: std::process::id(),
        project,
    };
    fs::copy(&program, ready.folder.join(UPDATER)).map_err(failed)?;
    fs::write(ready.folder.join(JOB), serde_json::to_vec(&job).map_err(|e| failed(e.into()))?).map_err(failed)?;
    *WAITING.lock().unwrap_or_else(|e| e.into_inner()) = Some(ready.folder.clone());
    Ok(())
}

/// Starts the updater if an update was armed. Called when the window has closed.
pub fn start_waiting() {
    let Some(folder) = WAITING.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if let Err(e) = Command::new(folder.join(UPDATER)).arg(FINISH).arg(&folder).spawn() {
        let problem = Some(format!("the updater could not be started: {e}"));
        note_outcome(&folder, &Outcome { version: String::new(), problem });
    }
}

/// Finishes an update if this is the copy started for that. Returns the exit
/// code, or `None` if this is an ordinary start.
pub fn finish_if_asked(mut arguments: impl Iterator<Item = std::ffi::OsString>) -> Option<i32> {
    if arguments.next()? != FINISH {
        return None;
    }
    let folder = PathBuf::from(arguments.next()?);
    let job = fs::read(folder.join(JOB)).ok().and_then(|text| serde_json::from_slice::<Job>(&text).ok());
    let Some(job) = job else { return Some(2) };
    let problem = finish(&job, &folder).err();
    let code = i32::from(problem.is_some());
    note_outcome(&folder, &Outcome { version: job.version, problem });
    let mut again = Command::new(&job.program);
    // Not this folder, which Wren empties when it starts.
    if let Some(home) = job.program.parent() {
        again.current_dir(home);
    }
    let _ = again.args(job.project).spawn();
    Some(code)
}

fn finish(job: &Job, folder: &Path) -> Result<(), String> {
    if !gone(job.process, CLOSING) {
        return Err("Wren did not close in time".into());
    }
    match &job.payload {
        Payload::Setup { file, sha256, everyone } => run_setup(file, sha256, *everyone),
        Payload::Files(new) => {
            let home = job.program.parent().ok_or("Wren's folder was not found")?;
            swap(new, home, &folder.join("old"), IN_USE)
        }
    }
}

/// Waits for a process to end. One that cannot be opened has ended already.
#[cfg(windows)]
fn gone(process: u32, patience: Duration) -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    // SAFETY: the handle is used only after it was opened, and closed once.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) else { return true };
        let ended = WaitForSingleObject(handle, patience.as_millis() as u32) == WAIT_OBJECT_0;
        let _ = CloseHandle(handle);
        ended
    }
}

#[cfg(not(windows))]
fn gone(_: u32, _: Duration) -> bool {
    false
}

/// Runs the setup program with its progress showing and no questions. It finds
/// the folder and the choices made last time by itself. For a copy installed for
/// everyone, Windows asks for permission.
fn run_setup(file: &Path, sum: &[u8; 32], everyone: bool) -> Result<(), String> {
    let held = fs::read(file).map_err(|e| format!("the downloaded setup could not be read: {e}"))?;
    if sha256(&held)? != *sum {
        return Err("the downloaded setup has changed since it was checked".into());
    }
    let whose = if everyone { "/ALLUSERS" } else { "/CURRENTUSER" };
    let ran = Command::new(file)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOCANCEL", "/SP-", whose])
        .status()
        .map_err(|e| format!("the setup could not be started: {e}"))?;
    match ran.code() {
        Some(0) => Ok(()),
        // Setup's own numbers for being turned down.
        Some(2 | 5) => Err("the setup was cancelled".into()),
        Some(code) => Err(format!("the setup stopped with code {code}")),
        None => Err("the setup was stopped".into()),
    }
}

/// Moves every file in `new` into `home`. The ones they replace go to `aside`,
/// and come back if any step fails. Folders in `home`, which hold the songs and
/// settings, are not touched.
fn swap(new: &Path, home: &Path, aside: &Path, patience: Duration) -> Result<(), String> {
    let failed = |e: io::Error| format!("the new files could not be put in place: {e}");
    fs::create_dir_all(aside).map_err(failed)?;
    let mut names = Vec::new();
    for entry in fs::read_dir(new).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        if entry.file_type().map_err(failed)?.is_file() {
            names.push(entry.file_name());
        }
    }
    let mut undo: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut step = |from: PathBuf, to: PathBuf| {
        let moved = move_file(&from, &to, patience);
        if moved.is_ok() {
            undo.push((to, from));
        }
        moved
    };
    let result = names.iter().try_for_each(|name| {
        let place = home.join(name);
        if place.exists() {
            step(place.clone(), aside.join(name))?;
        }
        step(new.join(name), place)
    });
    result.map_err(|e| {
        for (from, to) in undo.iter().rev() {
            let _ = move_file(from, to, patience);
        }
        failed(e)
    })
}

/// Renames a file, trying again while something still has it open: a plugin's
/// process may close a moment after Wren, and virus scanners look at new files.
fn move_file(from: &Path, to: &Path, patience: Duration) -> io::Result<()> {
    let start = Instant::now();
    loop {
        match fs::rename(from, to) {
            Err(e) if e.kind() != io::ErrorKind::NotFound && start.elapsed() < patience => {
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

fn note_outcome(folder: &Path, outcome: &Outcome) {
    if let Ok(text) = serde_json::to_vec(outcome) {
        let _ = fs::write(folder.join(OUTCOME), text);
    }
}

/// How the update went that Wren closed for, once.
pub fn take_outcome() -> Option<Outcome> {
    take_outcome_in(&update_dir()?)
}

fn take_outcome_in(folder: &Path) -> Option<Outcome> {
    let file = folder.join(OUTCOME);
    let outcome = serde_json::from_slice(&fs::read(&file).ok()?).ok();
    let _ = fs::remove_file(file);
    outcome
}

/// Removes what an update left behind, on a thread of its own: the updater may
/// take a moment to close. Only for a Wren that is the only one open.
pub fn tidy() {
    let Some(folder) = update_dir().filter(|f| f.exists()) else { return };
    std::thread::spawn(move || {
        let _held = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..20 {
            if fs::remove_dir_all(&folder).is_ok() || !folder.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

/// This window's share of a lock that every open Wren window holds, to tell
/// whether there are others. The system drops it however Wren ends.
pub struct Presence(File);

impl Presence {
    pub fn new(path: &Path) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let file = File::options().create(true).truncate(false).read(true).write(true).open(path)?;
        file.lock_shared()?;
        Ok(Self(file))
    }

    /// Whether no other window holds the lock.
    pub fn alone(&self) -> bool {
        let _ = self.0.unlock();
        let alone = self.0.try_lock().is_ok();
        if alone {
            let _ = self.0.unlock();
        }
        let _ = self.0.lock_shared();
        alone
    }
}

#[cfg(test)]
impl Ready {
    pub(crate) fn for_tests() -> Self {
        let folder = PathBuf::from("C:\\wren-test\\update");
        Self { version: "9.0.0".into(), payload: Payload::Files(folder.join("new")), folder }
    }
}

/// Held by a `wren-cli` that an AI assistant is connected to, for as long as it
/// runs: its file cannot be replaced meanwhile. Unlike [`Presence`] it is not a
/// file, as an assistant may be shown its own copy of the user's folders.
#[cfg(windows)]
pub struct AssistantMark {
    _mutex: windows::core::Owned<windows::Win32::Foundation::HANDLE>,
}

#[cfg(windows)]
fn assistant_mark_name(programs: &Path) -> windows::core::HSTRING {
    let folder = programs.canonicalize().unwrap_or_else(|_| programs.to_path_buf());
    let sum = crate::on_disk::hash(folder.to_string_lossy().to_lowercase().as_bytes());
    windows::core::HSTRING::from(format!("Local\\WrenAssistant-{sum:016x}"))
}

#[cfg(windows)]
impl AssistantMark {
    /// For the programs in this folder.
    pub fn new(programs: &Path) -> Option<Self> {
        use windows::Win32::System::Threading::CreateMutexW;
        // SAFETY: the name outlives the call, and the handle is ours to close.
        let mutex = unsafe { CreateMutexW(None, false, &assistant_mark_name(programs)).map(|h| windows::core::Owned::new(h)) };
        Some(Self { _mutex: mutex.ok()? })
    }

    /// Whether any program holds one for this folder.
    pub fn is_held(programs: &Path) -> bool {
        use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
        // SAFETY: as above.
        unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &assistant_mark_name(programs)).map(|h| windows::core::Owned::new(h)) }.is_ok()
    }
}

#[cfg(not(windows))]
pub struct AssistantMark;

#[cfg(not(windows))]
impl AssistantMark {
    pub fn new(_: &Path) -> Option<Self> {
        Some(Self)
    }

    pub fn is_held(_: &Path) -> bool {
        false
    }
}

/// Whether an AI assistant is using the `wren-cli` beside this program.
pub fn assistant_connected() -> bool {
    std::env::current_exe().ok().and_then(|p| p.parent().map(AssistantMark::is_held)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recovery::tests::TempDir;

    fn write(folder: &Path, files: &[(&str, &str)]) {
        fs::create_dir_all(folder).unwrap();
        for (name, text) in files {
            fs::write(folder.join(name), text).unwrap();
        }
    }

    fn read(folder: &Path, name: &str) -> String {
        fs::read_to_string(folder.join(name)).unwrap()
    }

    #[test]
    fn new_files_replace_old_ones_and_leave_songs_alone() {
        let dir = TempDir::new();
        let (new, home, aside) = (dir.0.join("new"), dir.0.join("home"), dir.0.join("old"));
        write(&new, &[("wren.exe", "new"), ("README.txt", "new"), ("extra.txt", "new")]);
        write(&home, &[("wren.exe", "old"), ("README.txt", "old"), ("mine.txt", "mine")]);
        write(&home.join("Projects"), &[("song.wren", "song")]);
        write(&home.join("Data"), &[("settings.json", "{}")]);
        // Even a folder of that name in the new version is not brought over.
        write(&new.join("Data"), &[("settings.json", "other")]);

        swap(&new, &home, &aside, Duration::ZERO).unwrap();
        for name in ["wren.exe", "README.txt", "extra.txt"] {
            assert_eq!(read(&home, name), "new", "{name}");
        }
        assert_eq!(read(&home, "mine.txt"), "mine");
        assert_eq!(read(&home.join("Projects"), "song.wren"), "song");
        assert_eq!(read(&home.join("Data"), "settings.json"), "{}");
        assert_eq!(read(&aside, "wren.exe"), "old");
    }

    #[cfg(windows)]
    #[test]
    fn a_swap_that_fails_puts_every_old_file_back() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TempDir::new();
        let (new, home, aside) = (dir.0.join("new"), dir.0.join("home"), dir.0.join("old"));
        write(&new, &[("a.txt", "new"), ("b.txt", "new"), ("c.txt", "new")]);
        write(&home, &[("a.txt", "old"), ("c.txt", "old")]);
        // Open in a way that lets nobody move it.
        let held = File::options().read(true).share_mode(0).open(home.join("c.txt")).unwrap();
        assert!(swap(&new, &home, &aside, Duration::ZERO).is_err());
        drop(held);
        assert_eq!((read(&home, "a.txt"), read(&home, "c.txt")), ("old".into(), "old".into()));
        assert!(!home.join("b.txt").exists());
        // So the same update can be tried again.
        swap(&new, &home, &aside, Duration::ZERO).unwrap();
        assert_eq!((read(&home, "a.txt"), read(&home, "c.txt")), ("new".into(), "new".into()));
    }

    #[cfg(windows)]
    #[test]
    fn a_portable_version_is_unzipped_and_must_hold_wren() {
        let dir = TempDir::new();
        let source = dir.0.join("source");
        write(&source.join("Wren-9.0.0-portable"), &[("wren.exe", "new"), ("portable.txt", "")]);
        let zip = dir.0.join("made.zip");
        let tar = Path::new(&std::env::var("SystemRoot").unwrap()).join("System32").join("tar.exe");
        let made = Command::new(tar).arg("-a").arg("-cf").arg(&zip).arg("-C").arg(&source).arg("Wren-9.0.0-portable").status();
        assert!(made.unwrap().success());
        let bytes = fs::read(&zip).unwrap();

        let folder = dir.0.join("update");
        write(&folder, &[("left over.txt", "")]);
        let go = AtomicBool::new(false);
        let prepare = |bytes: &[u8], version| prepare_in(folder.clone(), bytes, "w.zip", version, Kind::Portable, &go);
        let ready = prepare(&bytes, "9.0.0").unwrap();
        let Payload::Files(new) = &ready.payload else { panic!("{ready:?}") };
        assert_eq!(read(new, "wren.exe"), "new");
        assert!(!folder.join("left over.txt").exists() && !folder.join("w.zip").exists());

        assert!(prepare(&bytes, "9.0.1").is_err(), "another version's folder");
        assert!(prepare(b"not a zip", "9.0.0").is_err());
        go.store(true, Ordering::Relaxed);
        assert!(prepare(&bytes, "9.0.0").is_err(), "cancelled");
    }

    #[cfg(windows)]
    #[test]
    fn a_setup_that_changed_while_it_waited_is_not_run() {
        let dir = TempDir::new();
        let (folder, go) = (dir.0.join("update"), AtomicBool::new(false));
        let kind = Kind::Installed { everyone: false };
        let ready = prepare_in(folder.clone(), b"setup", "setup.exe", "9.0.0", kind, &go).unwrap();
        let Payload::Setup { file, sha256, everyone } = &ready.payload else { panic!("{ready:?}") };
        fs::write(file, b"other").unwrap();
        assert!(run_setup(file, sha256, *everyone).unwrap_err().contains("changed"));
        fs::remove_file(file).unwrap();
        assert!(run_setup(file, sha256, *everyone).unwrap_err().contains("could not be read"));
    }

    #[test]
    fn the_outcome_is_told_once() {
        let dir = TempDir::new();
        assert_eq!(take_outcome_in(&dir.0), None);
        let outcome = Outcome { version: "9.0.0".into(), problem: Some("no".into()) };
        note_outcome(&dir.0, &outcome);
        assert_eq!(take_outcome_in(&dir.0), Some(outcome));
        assert_eq!(take_outcome_in(&dir.0), None);
    }

    #[test]
    fn a_window_knows_whether_it_is_the_only_one() {
        let dir = TempDir::new();
        let file = dir.0.join("open.lock");
        let first = Presence::new(&file).unwrap();
        assert!(first.alone());
        let second = Presence::new(&file).unwrap();
        assert!(!first.alone() && !second.alone());
        drop(second);
        assert!(first.alone());
    }

    #[test]
    #[cfg(windows)]
    fn a_connected_assistant_is_noticed_only_in_its_own_folder() {
        let (here, elsewhere) = (TempDir::new(), TempDir::new());
        assert!(!AssistantMark::is_held(&here.0));
        let first = AssistantMark::new(&here.0).unwrap();
        let second = AssistantMark::new(&here.0).unwrap();
        assert!(AssistantMark::is_held(&here.0) && !AssistantMark::is_held(&elsewhere.0));
        drop(first);
        assert!(AssistantMark::is_held(&here.0), "two assistants can be connected");
        drop(second);
        assert!(!AssistantMark::is_held(&here.0));
    }

    #[test]
    fn an_ordinary_start_finishes_nothing() {
        let arguments = |list: &[&str]| finish_if_asked(list.iter().map(Into::into).collect::<Vec<_>>().into_iter());
        assert_eq!(arguments(&[]), None);
        assert_eq!(arguments(&["song.wren"]), None);
        assert_eq!(arguments(&[FINISH, "C:\\wren-test\\nothing here"]), Some(2));
    }

    #[test]
    fn a_test_program_is_neither_installed_nor_portable() {
        assert_eq!(Kind::of_this_copy(), None);
    }

    #[cfg(windows)]
    #[test]
    fn checksums_are_sha256() {
        assert_eq!(sha256(b"abc").unwrap()[..4], [0xba, 0x78, 0x16, 0xbf]);
        assert_eq!(sha256(b"").unwrap()[..4], [0xe3, 0xb0, 0xc4, 0x42]);
    }
}
