//! Recovery copies: unsaved work, written to the settings folder while Wren
//! runs and offered back if it closed without warning.
//!
//! Each running Wren has its own copy, and holds a lock on a file beside it for
//! as long as the copy exists. The system drops that lock when the program ends,
//! however it ends, so a copy whose lock is free belongs to nobody.

use ld_core::Project;
use ld_core::persist::{self, PendingTake, PersistError, Recovery};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

const COPY: &str = "recovery";
const LOCK: &str = "lock";

/// Takes the lock beside a copy, or `None` if a running Wren holds it.
fn lock(copy: &Path) -> io::Result<Option<File>> {
    let file = File::options().create(true).truncate(false).write(true).open(copy.with_extension(LOCK))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

/// Removes a copy and its lock file. The lock is let go first.
fn remove(copy: &Path, held: File) {
    let _ = fs::remove_file(copy);
    drop(held);
    let _ = fs::remove_file(copy.with_extension(LOCK));
}

/// Applies `change` to every path a recovery copy holds.
fn map_paths(copy: &mut Recovery, change: impl Fn(&Path) -> PathBuf) {
    for media in &mut copy.project.media {
        media.path = change(&media.path);
    }
    copy.original = copy.original.take().map(|p| change(&p));
    for take in &mut copy.takes {
        take.path = change(&take.path);
    }
}

/// This run's own recovery copy.
pub struct Slot {
    path: PathBuf,
    /// Held while the copy exists.
    held: Option<File>,
    /// A portable copy of Wren keeps its own paths relative to this folder.
    root: Option<PathBuf>,
}

impl Slot {
    pub fn new(folder: &Path, root: Option<PathBuf>) -> Self {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let path = folder.join(format!("{}-{stamp}.{COPY}", std::process::id()));
        Slot { path, held: None, root }
    }

    /// Writes the copy, replacing the earlier one.
    pub fn write(&mut self, project: &Project, original: Option<&Path>, takes: &[PendingTake]) -> Result<(), PersistError> {
        if self.held.is_none() {
            if let Some(folder) = self.path.parent() {
                fs::create_dir_all(folder)?;
            }
            let held = lock(&self.path)?;
            self.held = Some(held.ok_or_else(|| io::Error::other("the recovery file is in use"))?);
        }
        let saved_at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let original = original.map(Path::to_path_buf);
        let mut copy = Recovery { saved_at, original, project: project.clone(), takes: takes.to_vec() };
        if let Some(root) = &self.root {
            map_paths(&mut copy, |p| crate::settings::path_to_keep(root, p));
        }
        persist::save_recovery(&copy, &self.path)
    }

    /// Removes the copy: the work is saved, or the user chose to lose it.
    pub fn discard(&mut self) {
        if let Some(held) = self.held.take() {
            remove(&self.path, held);
        }
    }
}

/// What a recovery copy is to hold.
#[derive(Clone, PartialEq)]
pub struct Work {
    pub project: Project,
    pub original: Option<PathBuf>,
    pub takes: Vec<PendingTake>,
}

/// Why a copy could not be written, or nothing.
type Outcome = Result<(), String>;

enum Job {
    /// With somewhere to answer, if someone is waiting.
    Write(Box<Work>, Option<Sender<Outcome>>),
    Discard(Option<Sender<Outcome>>),
    #[cfg(test)]
    Flush(Sender<Outcome>),
}

impl Job {
    /// Whether this says what the copy is to be, replacing what came before.
    fn replaces(&self) -> bool {
        matches!(self, Job::Write(..) | Job::Discard(_))
    }

    fn awaited(&self) -> bool {
        !matches!(self, Job::Write(_, None) | Job::Discard(None))
    }
}

/// Looks after this run's [`Slot`] on a thread of its own, so that a slow disk
/// never holds the window. What it was told last is what ends up on disk, also
/// when it is dropped.
pub struct Keeper {
    jobs: Option<Sender<Job>>,
    /// Failures of writes that nobody waited for.
    failures: Receiver<String>,
    thread: Option<JoinHandle<()>>,
}

impl Keeper {
    pub fn new(folder: &Path, root: Option<PathBuf>) -> Self {
        let mut slot = Slot::new(folder, root);
        let (jobs, waiting) = channel::<Job>();
        let (failed, failures) = channel();
        let work = move || {
            while let Ok(first) = waiting.recv() {
                let queued: Vec<Job> = std::iter::once(first).chain(waiting.try_iter()).collect();
                // What a later job replaces need not be done at all, unless
                // someone is waiting for it.
                let newest = queued.iter().rposition(Job::replaces);
                for (index, job) in queued.into_iter().enumerate() {
                    if !job.awaited() && newest.is_some_and(|newest| index < newest) {
                        continue;
                    }
                    match job {
                        Job::Write(work, answer) => {
                            let outcome = slot
                                .write(&work.project, work.original.as_deref(), &work.takes)
                                .map_err(|e| e.to_string());
                            match answer {
                                Some(answer) => drop(answer.send(outcome)),
                                None => drop(outcome.map_err(|e| failed.send(e))),
                            }
                        }
                        Job::Discard(answer) => {
                            slot.discard();
                            if let Some(answer) = answer {
                                drop(answer.send(Ok(())));
                            }
                        }
                        #[cfg(test)]
                        Job::Flush(answer) => drop(answer.send(Ok(()))),
                    }
                }
            }
        };
        // Without the thread every job is refused, and said to have failed.
        let thread = std::thread::Builder::new().name("autosave".to_string()).spawn(work).ok();
        Keeper { jobs: Some(jobs), failures, thread }
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            drop(jobs.send(job));
        }
    }

    fn ask(&self, job: impl FnOnce(Sender<Outcome>) -> Job) -> Outcome {
        let (answer, outcome) = channel();
        self.send(job(answer));
        outcome.recv().unwrap_or_else(|_| Err("the autosave thread has stopped".to_string()))
    }

    /// Writes the copy without waiting. A failure turns up in [`Keeper::failure`].
    pub fn write_later(&mut self, work: Work) {
        self.send(Job::Write(Box::new(work), None));
    }

    /// Writes the copy and waits until it is on disk.
    pub fn write_now(&mut self, work: Work) -> Result<(), String> {
        self.ask(|answer| Job::Write(Box::new(work), Some(answer)))
    }

    pub fn discard_later(&mut self) {
        self.send(Job::Discard(None));
    }

    pub fn discard_now(&mut self) {
        // With the thread gone there is nobody to hold the copy either.
        let _ = self.ask(|answer| Job::Discard(Some(answer)));
    }

    /// The latest failure of a write nobody waited for, told once.
    pub fn failure(&mut self) -> Option<String> {
        self.failures.try_iter().last()
    }

    /// Waits until everything asked for so far is done.
    #[cfg(test)]
    pub fn flush(&mut self) {
        let _ = self.ask(Job::Flush);
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A copy left by a run that did not end properly. While this value lives, no
/// other Wren offers the same copy.
pub struct Orphan {
    pub copy: Recovery,
    path: PathBuf,
    held: File,
}

impl Orphan {
    pub fn delete(self) {
        remove(&self.path, self.held);
    }
}

/// The copies in `folder` that belong to no running Wren, newest first. A file
/// that cannot be read is left where it is.
pub fn find_orphans(folder: &Path, root: Option<&Path>) -> Vec<Orphan> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut orphans: Vec<Orphan> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != COPY {
                return None;
            }
            let held = lock(&path).ok()??;
            let mut copy = persist::load_recovery(&path).ok()?;
            if let Some(root) = root {
                map_paths(&mut copy, |p| crate::settings::path_to_use(root, p));
            }
            Some(Orphan { copy, path, held })
        })
        .collect();
    orphans.sort_by(|a, b| b.copy.saved_at.cmp(&a.copy.saved_at));
    orphans
}

/// The projects that copies in `folder` belong to, of those that
/// [`find_orphans`] would offer. Only looks: it holds no lock and makes no file.
pub fn left_behind(folder: &Path, root: Option<&Path>) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let copies = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == COPY));
    copies
        .filter(|copy| match File::options().write(true).open(copy.with_extension(LOCK)) {
            Ok(lock) => !matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)),
            Err(_) => true,
        })
        .filter_map(|copy| persist::load_recovery(&copy).ok()?.original)
        .map(|original| root.map_or_else(|| original.clone(), |root| crate::settings::path_to_use(root, &original)))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(crate) fn new() -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let name = format!("wren-recovery-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
            let dir = std::env::temp_dir().join(name);
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn project(tempo: f64) -> Project {
        let mut project = Project::default();
        project.add_track("Guitar");
        project.set_tempo(tempo);
        project
    }

    fn files(folder: &Path) -> usize {
        fs::read_dir(folder).map_or(0, |entries| entries.count())
    }

    #[test]
    fn a_copy_is_offered_only_after_its_owner_is_gone() {
        let dir = TempDir::new();
        let mut slot = Slot::new(&dir.0, None);
        slot.write(&project(90.0), Some(Path::new("C:\\songs\\a.wren")), &[]).unwrap();
        assert!(find_orphans(&dir.0, None).is_empty(), "its owner is still running");
        assert!(left_behind(&dir.0, None).is_empty());

        // A program that ends without warning leaves the file and drops the lock.
        drop(slot);
        assert_eq!(left_behind(&dir.0, None), [Path::new("C:\\songs\\a.wren")]);
        let mut found = find_orphans(&dir.0, None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].copy.project.tempo_bpm, 90.0);
        assert_eq!(found[0].copy.original.as_deref(), Some(Path::new("C:\\songs\\a.wren")));
        assert!(find_orphans(&dir.0, None).is_empty(), "already being offered");

        found.pop().unwrap().delete();
        assert_eq!(files(&dir.0), 0);
    }

    #[test]
    fn discarding_removes_the_copy_and_it_can_be_written_again() {
        let dir = TempDir::new();
        let mut slot = Slot::new(&dir.0, None);
        slot.discard();
        slot.write(&project(90.0), None, &[]).unwrap();
        slot.write(&project(95.0), None, &[]).unwrap();
        assert_eq!(files(&dir.0), 2, "the copy and its lock");
        slot.discard();
        assert_eq!(files(&dir.0), 0);
        slot.write(&project(100.0), None, &[]).unwrap();
        drop(slot);
        assert_eq!(find_orphans(&dir.0, None)[0].copy.project.tempo_bpm, 100.0);
    }

    #[test]
    fn a_damaged_copy_is_ignored_and_kept() {
        let dir = TempDir::new();
        let path = dir.0.join("1-2.recovery");
        fs::write(&path, "half a fi").unwrap();
        assert!(find_orphans(&dir.0, None).is_empty());
        assert!(path.exists());
    }

    #[test]
    fn a_portable_copy_is_found_after_the_folder_moves() {
        let (before, after) = (TempDir::new(), TempDir::new());
        let mut work = project(90.0);
        work.add_media(before.0.join("Projects").join("take.wav"), 1.0, 1, 48_000);
        let mut slot = Slot::new(&before.0.join("Data"), Some(before.0.clone()));
        let take = PendingTake {
            track: work.tracks[0].id,
            path: before.0.join("Projects").join("Recordings").join("later.wav"),
            start: 1.0,
            looped: None,
            punch: None,
            speeds: Vec::new(),
        };
        slot.write(&work, Some(&before.0.join("Projects").join("a.wren")), &[take]).unwrap();
        drop(slot);

        fs::create_dir_all(after.0.join("Data")).unwrap();
        for entry in fs::read_dir(before.0.join("Data")).unwrap() {
            let from = entry.unwrap().path();
            fs::copy(&from, after.0.join("Data").join(from.file_name().unwrap())).unwrap();
        }
        let found = find_orphans(&after.0.join("Data"), Some(&after.0));
        assert_eq!(found[0].copy.project.media[0].path, after.0.join("Projects").join("take.wav"));
        assert_eq!(found[0].copy.original, Some(after.0.join("Projects").join("a.wren")));
        assert_eq!(found[0].copy.takes[0].path, after.0.join("Projects").join("Recordings").join("later.wav"));
    }

    fn work(tempo: f64) -> Work {
        Work { project: project(tempo), original: None, takes: Vec::new() }
    }

    #[test]
    fn the_keeper_writes_the_newest_work_before_it_goes() {
        let dir = TempDir::new();
        let mut keeper = Keeper::new(&dir.0, None);
        for tempo in 60..90 {
            keeper.write_later(work(f64::from(tempo)));
        }
        drop(keeper);
        assert_eq!(find_orphans(&dir.0, None)[0].copy.project.tempo_bpm, 89.0);
    }

    #[test]
    fn the_keeper_removes_the_copy_when_told() {
        let dir = TempDir::new();
        let mut keeper = Keeper::new(&dir.0, None);
        keeper.write_later(work(90.0));
        keeper.discard_now();
        assert_eq!(files(&dir.0), 0);
        keeper.write_now(work(95.0)).unwrap();
        assert_eq!(files(&dir.0), 2);
    }

    #[test]
    fn a_copy_that_cannot_be_written_is_told_of() {
        let dir = TempDir::new();
        let not_a_folder = dir.0.join("file");
        fs::write(&not_a_folder, "x").unwrap();
        let mut keeper = Keeper::new(&not_a_folder, None);
        assert!(keeper.write_now(work(90.0)).is_err());
        keeper.write_later(work(95.0));
        keeper.flush();
        assert!(keeper.failure().is_some());
        assert!(keeper.failure().is_none(), "told once");
    }
}
