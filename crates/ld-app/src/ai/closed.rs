//! A project that is closed: read, changed on a copy, and written back only
//! if nothing else has touched it.

use super::{Failure, Places};
use crate::clock;
use crate::on_disk::{OpenMark, fingerprint};
use crate::recovery;
use ld_core::Project;
use ld_core::history::History;
use ld_core::persist::{self, PROJECT_EXTENSIONS, PersistError};
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf, Prefix};

/// Undo steps kept for each project. Each is a whole project.
const STEPS: usize = 50;

/// Whether reaching `path` could go out to the network. Merely looking at such
/// a path can hand the user's Windows sign-in to another computer.
pub fn on_network(path: &Path) -> bool {
    match path.components().next() {
        Some(Component::Prefix(prefix)) => !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)),
        // Also as another system would write one, whichever this one is.
        _ => path.to_string_lossy().starts_with("\\\\") || path.to_string_lossy().starts_with("//"),
    }
}

/// A whole path on a drive of this computer.
pub fn local(text: &str) -> Result<PathBuf, Failure> {
    let path = PathBuf::from(text.trim());
    if on_network(&path) {
        return Err(Failure::new("path_refused", "Network paths are not opened. Ask for a file on one of the computer's own drives."));
    }
    if !path.is_absolute() {
        return Err(Failure::new("bad_value", format!("{text:?} is not a whole path. Give it from the drive letter.")));
    }
    // A colon further on would name a hidden part of a file.
    if path.components().any(|c| matches!(c, Component::Normal(n) if n.to_string_lossy().contains(':'))) {
        return Err(Failure::new("path_refused", format!("{text:?} is not an ordinary file name.")));
    }
    // Without `..`, so that one file has one name here.
    std::path::absolute(&path).map_err(|e| Failure::new("bad_value", format!("{text:?} is not a path: {e}")))
}

pub fn has_extension(path: &Path, among: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| among.iter().any(|a| a.eq_ignore_ascii_case(e)))
}

/// A project file that is there.
pub fn project_file(text: &str) -> Result<PathBuf, Failure> {
    let path = local(text)?;
    if !has_extension(&path, PROJECT_EXTENSIONS) {
        return Err(Failure::new("path_refused", "That is not a Wren project. A project's file ends in .wren."));
    }
    if !path.is_file() {
        return Err(Failure::new("not_found", format!("There is no project at {}. project.list finds them.", path.display())));
    }
    Ok(path)
}

/// Reads a project, and says which state of the file it is.
pub fn load(path: &Path) -> Result<(Project, String), Failure> {
    let failed = |why: String| Failure::new("not_found", format!("The project could not be read: {why}"));
    let before = fingerprint(path).ok_or_else(|| failed("the file cannot be opened".into()))?;
    let project = persist::load(path).map_err(|e| match e {
        PersistError::NewerFormat { .. } => Failure::new("newer_format", format!("{e}. The user needs a newer Wren to open it.")),
        e => failed(e.to_string()),
    })?;
    if fingerprint(path).as_ref() != Some(&before) {
        return Err(Failure::new("project_changed", "The project changed while it was being read. Try once more."));
    }
    Ok((project, before))
}

/// Whether Wren has unsaved work of this project from a crash.
pub fn has_recovery(path: &Path, places: &Places) -> bool {
    let Some(folder) = &places.recovery else { return false };
    recovery::left_behind(folder, places.root.as_deref()).iter().any(|p| !on_network(p) && persist::same_file(p, path))
}

/// `stem`, or the first of `stem 2`, `stem 3` and so on that is free in
/// `folder`.
pub fn free_file(folder: &Path, stem: &str, extension: &str) -> PathBuf {
    let numbered = (2..).map(|n| format!("{stem} {n}"));
    std::iter::once(stem.to_string())
        .chain(numbered)
        .map(|name| folder.join(format!("{name}.{extension}")))
        .find(|p| p.symlink_metadata().is_err())
        .unwrap_or_default()
}

pub fn stem(path: &Path) -> String {
    path.file_stem().map_or_else(|| "project".into(), |s| s.to_string_lossy().into_owned())
}

/// Copies the project as it is to `<name> before AI <date and time>`, which is
/// then a version like any other.
fn back_up(path: &Path) -> Result<PathBuf, Failure> {
    let now = clock::now();
    let when = format!("{:04}-{:02}-{:02} {:02}-{:02}", now.year, now.month, now.day, now.hour, now.minute);
    let extension = path.extension().map_or_else(|| "wren".into(), |e| e.to_string_lossy());
    let copy = free_file(path.parent().unwrap_or(Path::new("")), &format!("{} before AI {when}", stem(path)), &extension);
    let made = File::create_new(&copy).and_then(|_| fs::copy(path, &copy));
    made.map(|_| copy.clone()).map_err(|e| {
        let _ = fs::remove_file(&copy);
        Failure::new("write_failed", format!("The project could not be backed up first, so nothing was changed: {e}"))
    })
}

/// What is remembered of a project that was changed here.
struct Known {
    /// The file as it was last written here. If it is anything else now, none
    /// of this holds.
    revision: String,
    steps: History,
    /// It has been copied, or was made here.
    backed_up: bool,
}

/// The projects changed since the program started.
#[derive(Default)]
pub struct Closed {
    known: HashMap<String, Known>,
}

/// A change that was made and saved.
pub struct Saved<T> {
    pub result: T,
    pub revision: String,
    pub changed: bool,
    pub backup: Option<PathBuf>,
}

/// Which way [`Closed::travel`] goes.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    Back,
    Forward,
}

fn key(path: &Path) -> String {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().to_lowercase()
}

impl Closed {
    /// A project made here has nothing in it to back up.
    pub fn made(&mut self, path: &Path, revision: &str) {
        let known = Known { revision: revision.to_string(), steps: History::with_limit(STEPS), backed_up: true };
        self.known.insert(key(path), known);
    }

    /// Runs `change` on a copy of the project, and saves it as one undo step
    /// if it worked. `wanted` is the revision the change was thought out for;
    /// `None` takes the project as it is.
    pub fn edit<T>(
        &mut self,
        path: &Path,
        wanted: Option<&str>,
        places: &Places,
        label: &str,
        change: impl FnOnce(&mut Project) -> Result<T, Failure>,
    ) -> Result<Saved<T>, Failure> {
        self.save_with(path, wanted, places, |project, steps| {
            let before = project.clone();
            let result = change(project)?;
            steps.begin(label, &before);
            steps.commit(project);
            Ok(result)
        })
    }

    /// Goes `count` steps back or forward, and says what each was.
    pub fn travel(
        &mut self,
        path: &Path,
        wanted: Option<&str>,
        places: &Places,
        way: Way,
        count: usize,
    ) -> Result<Saved<Vec<String>>, Failure> {
        self.save_with(path, wanted, places, |project, steps| {
            let step = || if way == Way::Back { steps.undo(project) } else { steps.redo(project) };
            let done: Vec<String> = std::iter::from_fn(step).take(count).collect();
            if done.is_empty() {
                return Err(Failure::new(
                    "nothing_to_undo",
                    "There is nothing here to undo or redo: only changes made since you connected, and not changed by anyone \
                     since. project.versions lists the backups made before your changes.",
                ));
            }
            Ok(done)
        })
    }

    fn save_with<T>(
        &mut self,
        path: &Path,
        wanted: Option<&str>,
        places: &Places,
        work: impl FnOnce(&mut Project, &mut History) -> Result<T, Failure>,
    ) -> Result<Saved<T>, Failure> {
        let failed = |e: &dyn std::fmt::Display| Failure::new("write_failed", format!("Nothing was changed. Windows said: {e}"));
        // Held until the file is written, so that Wren sees it is in use.
        let _mark = match OpenMark::take(path) {
            Ok(Some(mark)) => mark,
            Ok(None) => {
                return Err(Failure::new("project_open", "Wren has this project open. Ask the user to save and close it there first."));
            }
            Err(e) => return Err(failed(&e)),
        };
        if has_recovery(path, places) {
            return Err(Failure::new(
                "has_recovery",
                "Wren closed without warning and kept unsaved work of this project. Ask the user to open Wren and choose whether to \
                 restore it.",
            ));
        }
        let (before, revision) = load(path)?;
        if wanted.is_some_and(|w| w != revision) {
            return Err(Failure::new("project_changed", "The project is not as you read it. Read it again, and check that your change still fits.")
                .with("revision", revision));
        }
        let key = key(path);
        // If anyone else has written the file, the steps no longer fit, and
        // what they did has no backup yet.
        let mut known = self.known.remove(&key).filter(|k| k.revision == revision).unwrap_or_else(|| Known {
            revision: revision.clone(),
            steps: History::with_limit(STEPS),
            backed_up: false,
        });

        let mut project = before.clone();
        let done = work(&mut project, &mut known.steps);
        let result = match done {
            Ok(result) => result,
            Err(e) => {
                self.known.insert(key, known);
                return Err(e);
            }
        };
        if project.same_content(&before) {
            self.known.insert(key, known);
            return Ok(Saved { result, revision, changed: false, backup: None });
        }
        // From here on, a failure leaves the steps out of step with the file,
        // so they are let go with it.
        let backup = if known.backed_up { None } else { Some(back_up(path)?) };
        let drop_backup = || {
            if let Some(copy) = &backup {
                let _ = fs::remove_file(copy);
            }
        };
        if fingerprint(path).as_ref() != Some(&revision) {
            drop_backup();
            return Err(Failure::new("project_changed", "Something else changed the project meanwhile. Nothing was written. Read it again."));
        }
        if let Err(e) = persist::save(&project, path) {
            drop_backup();
            return Err(failed(&e));
        }
        let revision = fingerprint(path).unwrap_or_default();
        known.revision = revision.clone();
        known.backed_up = true;
        self.known.insert(key, known);
        Ok(Saved { result, revision, changed: true, backup })
    }
}
