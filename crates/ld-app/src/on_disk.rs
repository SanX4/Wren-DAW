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

/// Where marks are kept, if not beside the projects: a folder with a file open
/// in it cannot be renamed in Windows, and a project's folder is one people
/// rename while it is open.
static MARKS: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// From now on, marks are kept in `folder`.
pub fn keep_marks_in(folder: PathBuf) {
    let _ = MARKS.set(folder);
}

/// Marks are kept with Wren's own files. Called by each program that opens
/// projects; one that does not call it keeps them beside the projects.
pub fn keep_marks_with_settings() {
    if let Some(folder) = crate::settings::marks_dir() {
        keep_marks_in(folder);
    }
}

/// The hidden file that says `project` is open: beside it, or in `folder`.
fn mark_file(folder: Option<&Path>, project: &Path) -> Option<PathBuf> {
    if let Some(folder) = folder {
        fs::create_dir_all(folder).ok()?;
        // Any spelling of the path is the same project to Windows.
        let whole = std::path::absolute(project).unwrap_or_else(|_| project.to_path_buf());
        let key = if cfg!(windows) { whole.to_string_lossy().to_lowercase() } else { whole.to_string_lossy().into_owned() };
        return Some(folder.join(format!("{:016x}.open", hash(key.as_bytes()))));
    }
    let mut name = std::ffi::OsString::from(".");
    name.push(project.file_name()?);
    name.push(".open");
    Some(project.with_file_name(name))
}

/// Says to other programs that a project is open, for as long as it lives.
/// Windows removes the file however the program ends. One left behind by a
/// power cut is held by nobody, and does not count.
#[derive(Debug)]
pub struct OpenMark {
    #[cfg_attr(windows, expect(dead_code, reason = "held for its lock"))]
    file: File,
    #[cfg(not(windows))]
    path: PathBuf,
}

/// Another program has the file open in a way that does not go with ours.
#[cfg(windows)]
fn held_elsewhere(e: &io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    e.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
}

impl OpenMark {
    /// Marks `project` as open, or `None` if another program has.
    pub fn take(project: &Path) -> io::Result<Option<OpenMark>> {
        OpenMark::take_in(MARKS.get().map(PathBuf::as_path), project)
    }

    /// The same, with the mark in `folder` if there is one, and otherwise
    /// beside the project.
    #[cfg(windows)]
    pub fn take_in(folder: Option<&Path>, project: &Path) -> io::Result<Option<OpenMark>> {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_DELETE: u32 = 4;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 2;
        const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
        let path = mark_file(folder, project).ok_or_else(|| io::Error::other("not a file"))?;
        let opened = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            // Nobody else may write to it, which is how it is known to be held.
            .share_mode(FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .attributes(FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_TEMPORARY)
            .open(path);
        match opened {
            Ok(file) => Ok(Some(OpenMark { file })),
            Err(e) if held_elsewhere(&e) => Ok(None),
            Err(e) => Err(e),
        }
    }

    #[cfg(not(windows))]
    pub fn take_in(folder: Option<&Path>, project: &Path) -> io::Result<Option<OpenMark>> {
        let path = mark_file(folder, project).ok_or_else(|| io::Error::other("not a file"))?;
        let file = File::options().write(true).create(true).truncate(false).open(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(OpenMark { file, path })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }

    /// Whether some program has `project` open. Leaves nothing behind.
    pub fn is_held(project: &Path) -> bool {
        OpenMark::is_held_in(MARKS.get().map(PathBuf::as_path), project)
    }

    /// The same, looking where [`OpenMark::take_in`] would put the mark.
    pub fn is_held_in(folder: Option<&Path>, project: &Path) -> bool {
        let Some(path) = mark_file(folder, project) else { return false };
        match File::options().write(true).open(path) {
            #[cfg(windows)]
            Err(e) => held_elsewhere(&e),
            #[cfg(not(windows))]
            Err(_) => false,
            #[cfg(windows)]
            Ok(_) => false,
            #[cfg(not(windows))]
            Ok(file) => matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)),
        }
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
        assert!(dir.0.join(".Night drive.wren.open").exists());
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
        drop(mark);
        assert_eq!(files(&dir), 1);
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

#[cfg(test)]
mod folder_tests {
    use super::*;
    use crate::recovery::tests::TempDir;

    /// A project in a folder of its own, as Wren makes them.
    fn song(dir: &TempDir) -> PathBuf {
        let file = ld_core::home::create(&dir.0.join("Song")).unwrap();
        fs::write(&file, "one").unwrap();
        file
    }

    #[cfg(windows)]
    #[test]
    fn a_mark_beside_the_project_stops_windows_renaming_its_folder() {
        let dir = TempDir::new();
        let file = song(&dir);
        let mark = OpenMark::take_in(None, &file).unwrap().expect("nobody has it");
        assert!(fs::rename(dir.0.join("Song"), dir.0.join("Renamed")).is_err(), "the reason marks are kept elsewhere");
        drop(mark);
        assert!(fs::rename(dir.0.join("Song"), dir.0.join("Renamed")).is_ok());
    }

    /// A take being recorded is a file held open the way the recorder opens it.
    #[cfg(windows)]
    #[test]
    fn a_take_being_recorded_keeps_the_folder_where_it_is_and_nothing_is_lost() {
        let dir = TempDir::new();
        let file = song(&dir);
        let marks = dir.0.join("marks");
        let _mark = OpenMark::take_in(Some(&marks), &file).unwrap().expect("nobody has it");
        let take = dir.0.join("Song").join(ld_core::home::RECORDINGS_FOLDER).join("take.wav");
        let mut recording = File::options().write(true).create_new(true).open(&take).unwrap();
        io::Write::write_all(&mut recording, b"audio so far").unwrap();
        assert!(fs::rename(dir.0.join("Song"), dir.0.join("Elsewhere")).is_err(), "Windows refuses while the take is open");
        drop(recording);
        assert_eq!(fs::read(&take).unwrap(), b"audio so far");
        fs::rename(dir.0.join("Song"), dir.0.join("Elsewhere")).unwrap();
    }

    #[test]
    fn a_mark_kept_elsewhere_lets_the_folder_be_renamed_while_the_project_is_open() {
        let dir = TempDir::new();
        let marks = dir.0.join("marks");
        let file = song(&dir);
        let mark = OpenMark::take_in(Some(&marks), &file).unwrap().expect("nobody has it");
        assert!(OpenMark::is_held_in(Some(&marks), &file));
        assert!(OpenMark::take_in(Some(&marks), &file).unwrap().is_none(), "one at a time, as before");
        // The same file spelled another way is the same project.
        let shouted = PathBuf::from(file.to_string_lossy().to_uppercase());
        assert!(!cfg!(windows) || OpenMark::is_held_in(Some(&marks), &shouted));
        assert_eq!(fs::read_dir(dir.0.join("Song").join("Saves")).unwrap().count(), 1, "nothing of it in the project's folder");

        fs::rename(dir.0.join("Song"), dir.0.join("Song renamed")).unwrap();
        assert!(!dir.0.join("Song").exists() && dir.0.join("Song renamed").join("Saves").is_dir());
        // At its new place it is another project, as far as marks go.
        let moved = dir.0.join("Song renamed").join("Saves").join("Song.wren");
        assert!(!OpenMark::is_held_in(Some(&marks), &moved));
        drop(mark);
        assert!(!OpenMark::is_held_in(Some(&marks), &file));
        assert_eq!(fs::read_dir(&marks).unwrap().count(), 0, "nothing is left behind");
    }
}
