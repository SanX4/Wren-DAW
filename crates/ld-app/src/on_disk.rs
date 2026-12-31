//! A project file that more than one program may want: whether another one has
//! it open, and whether it has changed since it was read.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long to wait before trying again to mark a project someone else holds.
const RETRY: Duration = Duration::from_secs(2);

/// A short name for what is in a file now, or `None` if it cannot be read. The
/// same contents always have the same name.
pub fn fingerprint(path: &Path) -> Option<String> {
    Some(format!("{:016x}", hash(&fs::read(path).ok()?)))
}

/// FNV-1a: enough to tell two things apart by accident, not on purpose.
pub(crate) fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// The hidden file beside `project` that says it is open: how Wren up to 0.11
/// marked it on Windows, and how it is marked elsewhere.
fn mark_file(project: &Path) -> Option<PathBuf> {
    let mut name = std::ffi::OsString::from(".");
    name.push(project.file_name()?);
    name.push(".open");
    Some(project.with_file_name(name))
}

/// What Windows calls the mark of `project`. Any spelling of the path is the
/// same project.
#[cfg(windows)]
fn mark_name(project: &Path) -> String {
    let whole = std::path::absolute(project).unwrap_or_else(|_| project.to_path_buf());
    format!(r"Global\wren-open-{:016x}", hash(whole.to_string_lossy().to_lowercase().as_bytes()))
}

/// Says to other programs that a project is open, for as long as it lives.
///
/// On Windows it is a named object that Windows keeps, and lets go of however
/// the program ends. A file would not do: a folder with a file open in it cannot
/// be renamed, and a program started by a packaged app may be shown another
/// settings folder than ours.
#[derive(Debug)]
pub struct OpenMark {
    #[cfg(windows)]
    #[expect(dead_code, reason = "held for as long as it is open")]
    held: std::os::windows::io::OwnedHandle,
    #[cfg(not(windows))]
    file: File,
    #[cfg(not(windows))]
    path: PathBuf,
}

/// Whether a Wren up to 0.11 has `project` open. A file left behind by a power
/// cut is held by nobody, and does not count.
#[cfg(windows)]
fn held_by_older(project: &Path) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    mark_file(project)
        .is_some_and(|path| File::options().write(true).open(path).is_err_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION)))
}

#[cfg(windows)]
impl OpenMark {
    /// Marks `project` as open, or `None` if another program has.
    pub fn take(project: &Path) -> io::Result<Option<OpenMark>> {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError};
        use windows::Win32::System::Threading::CreateMutexW;
        if held_by_older(project) {
            return Ok(None);
        }
        // SAFETY: the name is a valid string for the call, and the handle is ours
        // to close. The last error is read before anything else can set it.
        let (made, already) = unsafe {
            let made = CreateMutexW(None, false, &windows::core::HSTRING::from(mark_name(project)));
            (made, GetLastError() == ERROR_ALREADY_EXISTS)
        };
        match made {
            Ok(handle) => {
                // SAFETY: a handle just made, that nothing else closes.
                let held = unsafe { OwnedHandle::from_raw_handle(handle.0) };
                Ok((!already).then_some(OpenMark { held }))
            }
            // Another Windows user, or Wren run as administrator, has it.
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Ok(None),
            Err(e) => Err(io::Error::other(e)),
        }
    }

    /// Whether some program has `project` open. Leaves nothing behind.
    pub fn is_held(project: &Path) -> bool {
        use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED};
        use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
        // SAFETY: the name is a valid string for the call, and a handle that is
        // opened is closed at once.
        let found = unsafe {
            match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &windows::core::HSTRING::from(mark_name(project))) {
                Ok(handle) => {
                    let _ = CloseHandle(handle);
                    true
                }
                Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
            }
        };
        found || held_by_older(project)
    }
}

#[cfg(not(windows))]
impl OpenMark {
    /// Marks `project` as open, or `None` if another program has.
    pub fn take(project: &Path) -> io::Result<Option<OpenMark>> {
        let path = mark_file(project).ok_or_else(|| io::Error::other("not a file"))?;
        let file = File::options().write(true).create(true).truncate(false).open(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(OpenMark { file, path })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }

    /// Whether some program has `project` open. Leaves nothing behind.
    pub fn is_held(project: &Path) -> bool {
        mark_file(project)
            .and_then(|path| File::options().write(true).open(path).ok())
            .is_some_and(|file| matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)))
    }
}

#[cfg(not(windows))]
impl Drop for OpenMark {
    fn drop(&mut self) {
        let _ = &self.file;
        let _ = fs::remove_file(&self.path);
    }
}

/// The open project's file, as this window knows it.
#[derive(Default)]
pub struct OnDisk {
    path: Option<PathBuf>,
    /// What the file held when it was last read or written here.
    seen: Option<String>,
    mark: Option<OpenMark>,
    tried: Option<Instant>,
}

impl OnDisk {
    /// The project was opened from `path`, where `seen` was read from just
    /// before it was.
    pub fn opened(&mut self, path: &Path, seen: Option<String>) {
        self.let_go();
        self.path = Some(path.to_path_buf());
        self.seen = seen;
        self.follow(Some(path));
    }

    /// The project has just been written to `path`.
    pub fn saved(&mut self, path: &Path) {
        if self.path.as_deref() == Some(path) {
            self.seen = fingerprint(path);
        } else {
            self.opened(path, fingerprint(path));
        }
    }

    /// Whether another program has changed the file at `path` since it was
    /// last read or written here. Always false for some other file.
    pub fn changed(&self, path: &Path) -> bool {
        if self.path.as_deref() != Some(path) {
            return false;
        }
        match (&self.seen, fingerprint(path)) {
            (Some(seen), Some(now)) => *seen != now,
            // A file that is gone, or was not there, is not in the way.
            _ => false,
        }
    }

    /// Keeps the mark beside the project that is open now. Cheap enough to
    /// call on every frame.
    pub fn follow(&mut self, path: Option<&Path>) {
        if self.path.as_deref() != path {
            self.let_go();
            self.path = path.map(Path::to_path_buf);
            self.seen = path.and_then(fingerprint);
        }
        let Some(path) = path.filter(|_| self.mark.is_none()) else { return };
        if self.tried.is_some_and(|t| t.elapsed() < RETRY) {
            return;
        }
        self.tried = Some(Instant::now());
        // Without a mark, as in a folder that cannot be written to, the check
        // before saving still stands.
        self.mark = OpenMark::take(path).ok().flatten();
    }

    /// Takes the mark away, as a folder cannot be renamed with it there. The
    /// next [`OnDisk::follow`] puts it back.
    pub fn let_go(&mut self) {
        self.mark = None;
        self.tried = None;
    }

    /// The same file has another path now.
    pub fn renamed(&mut self, to: &Path) {
        self.let_go();
        self.path = Some(to.to_path_buf());
        self.follow(Some(to));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recovery::tests::TempDir;

    fn project(dir: &TempDir) -> PathBuf {
        let file = dir.0.join("Night drive.wren");
        fs::write(&file, "one").unwrap();
        file
    }

    fn files(dir: &TempDir) -> usize {
        fs::read_dir(&dir.0).unwrap().count()
    }

    #[test]
    fn a_project_is_marked_only_while_it_is_open() {
        let dir = TempDir::new();
        let file = project(&dir);
        assert!(!OpenMark::is_held(&file));
        let mark = OpenMark::take(&file).unwrap().expect("nobody has it");
        assert!(OpenMark::is_held(&file));
        assert!(OpenMark::take(&file).unwrap().is_none(), "one at a time");
        assert!(OpenMark::is_held(&file), "asking does not take it away");
        drop(mark);
        assert!(!OpenMark::is_held(&file));
        assert_eq!(files(&dir), 1, "nothing is left behind");
        assert!(ld_core::files::versions(&file).len() == 1);
    }

    #[test]
    fn a_mark_left_by_a_power_cut_does_not_count() {
        let dir = TempDir::new();
        let file = project(&dir);
        fs::write(dir.0.join(".Night drive.wren.open"), "").unwrap();
        assert!(!OpenMark::is_held(&file));
        let mark = OpenMark::take(&file).unwrap();
        assert!(mark.is_some());
    }

    #[test]
    fn a_change_by_another_program_is_noticed() {
        let dir = TempDir::new();
        let file = project(&dir);
        let mut on_disk = OnDisk::default();
        on_disk.opened(&file, fingerprint(&file));
        assert!(!on_disk.changed(&file));
        fs::write(&file, "two").unwrap();
        assert!(on_disk.changed(&file));
        assert!(!on_disk.changed(&dir.0.join("other.wren")), "another file is not this one");
        on_disk.saved(&file);
        assert!(!on_disk.changed(&file));
        fs::remove_file(&file).unwrap();
        assert!(!on_disk.changed(&file), "nothing there to lose");
    }

    #[test]
    fn the_mark_follows_the_open_project() {
        let dir = TempDir::new();
        let file = project(&dir);
        let other = dir.0.join("Other.wren");
        fs::write(&other, "other").unwrap();
        let mut on_disk = OnDisk::default();
        on_disk.follow(None);
        on_disk.follow(Some(&file));
        assert!(OpenMark::is_held(&file) && !on_disk.changed(&file));
        on_disk.follow(Some(&other));
        assert!(OpenMark::is_held(&other) && !OpenMark::is_held(&file));

        // Let go, its folder can be renamed.
        on_disk.let_go();
        assert!(!OpenMark::is_held(&other));
        let renamed = dir.0.join("Renamed.wren");
        fs::rename(&other, &renamed).unwrap();
        on_disk.renamed(&renamed);
        assert!(OpenMark::is_held(&renamed) && !on_disk.changed(&renamed));
        fs::write(&renamed, "changed").unwrap();
        assert!(on_disk.changed(&renamed), "what was read before still counts");
        drop(on_disk);
        assert!(!OpenMark::is_held(&renamed));
    }
}

#[cfg(all(test, windows))]
mod folder_tests {
    use super::*;
    use crate::recovery::tests::TempDir;

    /// A project in a folder of its own, as Wren makes them.
    fn song(dir: &TempDir) -> PathBuf {
        let file = ld_core::home::create(&dir.0.join("Song")).unwrap();
        fs::write(&file, "one").unwrap();
        file
    }

    #[test]
    fn a_project_held_by_an_older_wren_is_seen() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TempDir::new();
        let file = song(&dir);
        let theirs = dir.0.join("Song").join("Saves").join(".Song.wren.open");
        let held = File::options().write(true).create(true).truncate(false).share_mode(4).open(&theirs).unwrap();
        assert!(OpenMark::is_held(&file));
        assert!(OpenMark::take(&file).unwrap().is_none());
        drop(held);
        assert!(!OpenMark::is_held(&file), "one left by a power cut is held by nobody");
        assert!(OpenMark::take(&file).unwrap().is_some());
    }

    /// A take being recorded is a file held open the way the recorder opens it.
    #[test]
    fn a_take_being_recorded_keeps_the_folder_where_it_is_and_nothing_is_lost() {
        let dir = TempDir::new();
        let file = song(&dir);
        let _mark = OpenMark::take(&file).unwrap().expect("nobody has it");
        let take = dir.0.join("Song").join(ld_core::home::RECORDINGS_FOLDER).join("take.wav");
        let mut recording = File::options().write(true).create_new(true).open(&take).unwrap();
        io::Write::write_all(&mut recording, b"audio so far").unwrap();
        assert!(fs::rename(dir.0.join("Song"), dir.0.join("Elsewhere")).is_err(), "Windows refuses while the take is open");
        drop(recording);
        assert_eq!(fs::read(&take).unwrap(), b"audio so far");
        fs::rename(dir.0.join("Song"), dir.0.join("Elsewhere")).unwrap();
    }

    #[test]
    fn the_folder_of_an_open_project_can_be_renamed() {
        let dir = TempDir::new();
        let file = song(&dir);
        let mark = OpenMark::take(&file).unwrap().expect("nobody has it");
        // The same file spelled another way is the same project.
        assert!(OpenMark::is_held(&PathBuf::from(file.to_string_lossy().to_uppercase())));
        assert_eq!(fs::read_dir(dir.0.join("Song").join("Saves")).unwrap().count(), 1, "nothing of it in the project's folder");

        fs::rename(dir.0.join("Song"), dir.0.join("Song renamed")).unwrap();
        // At its new place it is another project, as far as marks go.
        assert!(!OpenMark::is_held(&dir.0.join("Song renamed").join("Saves").join("Song.wren")));
        drop(mark);
        assert!(!OpenMark::is_held(&file));
    }

    /// Two programs may see different settings folders, so nothing about a mark
    /// may depend on one.
    #[test]
    fn another_program_sees_the_mark() {
        let dir = TempDir::new();
        let file = song(&dir);
        let mark = OpenMark::take(&file).unwrap().expect("nobody has it");
        let look = format!(
            "$m=$null; if ([Threading.Mutex]::TryOpenExisting('{}', [ref]$m)) {{ 'held' }} else {{ 'free' }}",
            mark_name(&file)
        );
        let ask = || {
            let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &look]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        assert_eq!(ask(), "held");
        drop(mark);
        assert_eq!(ask(), "free");
    }
}
