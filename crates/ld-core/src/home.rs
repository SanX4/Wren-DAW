//! A project's folder: what goes where in it, and making a new one.
//!
//! A project made by Wren has a folder of its own:
//!
//! ```text
//! Night drive\
//!     Imported audio\    copies of the audio brought into the song
//!     Recordings\        what was recorded in it
//!     Saves\             Night drive.wren, and other versions of it
//! ```
//!
//! A project file kept anywhere else, as all were up to Wren 0.6, has one
//! `audio` folder beside it for both, and goes on that way.

use std::io;
use std::path::{Path, PathBuf};

pub const IMPORTED_FOLDER: &str = "Imported audio";
pub const RECORDINGS_FOLDER: &str = "Recordings";
pub const SAVES_FOLDER: &str = "Saves";
/// Beside a project file that is not in a `Saves` folder.
pub const AUDIO_FOLDER: &str = "audio";

/// The name a new project is offered.
pub const UNTITLED: &str = "Untitled";
/// Long enough for any title, and leaves room for the files under it.
const LONGEST_NAME: usize = 80;

fn is_named(folder: &Path, name: &str) -> bool {
    folder.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name))
}

/// Where one project's files go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectFolder {
    root: PathBuf,
    /// Whether it has a folder each for imports, recordings and saves.
    sorted: bool,
}

impl ProjectFolder {
    /// The folder that `project_file` belongs to. A folder that merely happens
    /// to be called `Saves` does not count: one of the others must be beside it.
    pub fn of(project_file: &Path) -> Self {
        let beside = project_file.parent().unwrap_or(Path::new(""));
        if is_named(beside, SAVES_FOLDER) {
            if let Some(root) = beside.parent() {
                if [IMPORTED_FOLDER, RECORDINGS_FOLDER].iter().any(|f| root.join(f).is_dir()) {
                    return ProjectFolder { root: root.to_path_buf(), sorted: true };
                }
            }
        }
        ProjectFolder { root: beside.to_path_buf(), sorted: false }
    }

    /// The folder to move or copy to take the whole project along.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder that this project's folder, and most likely others, are in.
    pub fn shelf(&self) -> &Path {
        self.root.parent().filter(|_| self.sorted).unwrap_or(&self.root)
    }

    pub(crate) fn is_sorted(&self) -> bool {
        self.sorted
    }

    pub fn imported(&self) -> PathBuf {
        self.root.join(if self.sorted { IMPORTED_FOLDER } else { AUDIO_FOLDER })
    }

    pub fn recordings(&self) -> PathBuf {
        self.root.join(if self.sorted { RECORDINGS_FOLDER } else { AUDIO_FOLDER })
    }

    /// Whether `path` is in one of the project's audio folders. Only that
    /// counts as kept with the project: a project saved straight into a broad
    /// folder, such as Documents, must not count everything under it.
    pub fn holds(&self, path: &Path) -> bool {
        path.starts_with(self.imported()) || path.starts_with(self.recordings())
    }

    /// The folder for a copy of `source`. What was recorded before the project
    /// had a folder, or in another project, stays a recording.
    pub fn place_for(&self, source: &Path) -> PathBuf {
        if source.parent().is_some_and(|f| is_named(f, RECORDINGS_FOLDER)) { self.recordings() } else { self.imported() }
    }
}

/// Why `name` cannot be the name of a project, which names a folder and a file.
pub fn name_problem(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Some("Give the project a name.");
    }
    if name.contains(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c)) {
        return Some(r#"A name cannot have any of these in it: < > : " / \ | ? *"#);
    }
    if name.ends_with('.') {
        return Some("A name cannot end with a dot.");
    }
    if name.chars().count() > LONGEST_NAME {
        return Some("That name is too long.");
    }
    // Windows keeps these for devices, whatever follows a dot.
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
    let numbered = |device: &str| {
        stem.strip_prefix(device).is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit() && c != '0'))
    };
    if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
        return Some("Windows keeps that name for itself.");
    }
    None
}

/// Whether there is something at `root` already that a new project must not
/// mix with. A folder left by a save that was stopped has no project in it yet
/// and can be used again.
pub fn is_taken(root: &Path) -> bool {
    if root.symlink_metadata().is_err() {
        return false;
    }
    let Ok(entries) = root.read_dir() else { return true };
    let only_ours = entries.flatten().all(|e| {
        let ours = [IMPORTED_FOLDER, RECORDINGS_FOLDER, SAVES_FOLDER].iter().any(|f| e.file_name() == *f);
        ours && e.path().is_dir()
    });
    let no_saves = root.join(SAVES_FOLDER).read_dir().map_or(true, |mut saves| saves.next().is_none());
    !(only_ours && no_saves)
}

/// `name`, or the first of `name 2`, `name 3` and so on that is free in
/// `location`.
pub fn free_name(location: &Path, name: &str) -> String {
    let numbered = (2..10_000).map(|n| format!("{name} {n}"));
    std::iter::once(name.to_string()).chain(numbered).find(|n| !is_taken(&location.join(n))).unwrap_or_else(|| name.to_string())
}

/// Makes the folders of a new project at `root`, which is named after it, and
/// returns the file to save it to. Nothing that is there already is touched.
pub fn create(root: &Path) -> io::Result<PathBuf> {
    if is_taken(root) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "there is something with that name already"));
    }
    let made = [IMPORTED_FOLDER, RECORDINGS_FOLDER, SAVES_FOLDER].iter().try_for_each(|f| std::fs::create_dir_all(root.join(f)));
    if let Err(e) = made {
        remove_if_empty(root);
        return Err(e);
    }
    let mut file = root.file_name().map_or_else(|| UNTITLED.into(), |n| n.to_os_string());
    file.push(".");
    file.push(crate::persist::PROJECT_EXTENSION);
    Ok(root.join(SAVES_FOLDER).join(file))
}

/// What [`rename`] moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renamed {
    /// The project file under its new name.
    pub file: PathBuf,
    /// The project's folder before and after, if it moved: everything in it
    /// is now under the new one.
    pub folder: Option<(PathBuf, PathBuf)>,
}

/// Gives the project saved at `file` the name `name`. A project with a folder
/// of its own gets the folder and this file renamed; other versions in Saves
/// keep their names. An older project, with an `audio` folder beside it, gets
/// only its file renamed. Nothing is changed if any of it cannot be done:
/// whatever was renamed is put back. The reason is in words for the user.
pub fn rename(file: &Path, name: &str) -> Result<Renamed, String> {
    let name = name.trim();
    if let Some(problem) = name_problem(name) {
        return Err(problem.to_string());
    }
    let home = ProjectFolder::of(file);
    let file_name = format!("{name}.{}", crate::persist::PROJECT_EXTENSION);
    let beside = file.parent().unwrap_or(Path::new(""));
    let renamed_file = beside.join(&file_name);
    if !same_name(file, &renamed_file) && renamed_file.symlink_metadata().is_ok() {
        return Err(format!("There is a file called {file_name} beside it already."));
    }
    if !home.sorted {
        move_exactly(file, &renamed_file).map_err(|e| format!("Windows could not rename the file: {e}"))?;
        return Ok(Renamed { file: renamed_file, folder: None });
    }
    let (from, to) = (home.root.clone(), home.shelf().join(name));
    if !same_name(&from, &to) && to.symlink_metadata().is_ok() {
        return Err(format!("There is something called {name} in {} already.", home.shelf().display()));
    }
    move_exactly(file, &renamed_file).map_err(|e| format!("Windows could not rename the file: {e}"))?;
    if let Err(e) = move_exactly(&from, &to) {
        // Back as it was.
        let _ = move_exactly(&renamed_file, file);
        return Err(format!("Windows could not rename the folder. Is a file in it open in another program? ({e})"));
    }
    let saves = beside.file_name().map_or_else(|| SAVES_FOLDER.into(), |n| n.to_os_string());
    let folder = (from != to).then_some((from, to.clone()));
    Ok(Renamed { file: to.join(saves).join(file_name), folder })
}

/// Whether two paths differ at most in the letter case of their last part,
/// which Windows takes to be the same name.
fn same_name(a: &Path, b: &Path) -> bool {
    a.parent() == b.parent()
        && a.file_name().map(|n| n.to_string_lossy().to_lowercase()) == b.file_name().map(|n| n.to_string_lossy().to_lowercase())
}

/// Renames `from` to `to`, which may differ only in letter case.
fn move_exactly(from: &Path, to: &Path) -> io::Result<()> {
    if from == to {
        return Ok(());
    }
    if same_name(from, to) {
        // By way of another name, so that the new letter case is kept.
        let mut step = from.as_os_str().to_os_string();
        step.push(".renaming");
        let step = PathBuf::from(step);
        std::fs::rename(from, &step)?;
        return std::fs::rename(&step, to).inspect_err(|_| {
            let _ = std::fs::rename(&step, from);
        });
    }
    std::fs::rename(from, to)
}

/// Takes back [`create`] after a project could not be saved there. Folders with
/// anything in them stay.
pub fn remove_if_empty(root: &Path) {
    for folder in [IMPORTED_FOLDER, RECORDINGS_FOLDER, SAVES_FOLDER] {
        let _ = std::fs::remove_dir(root.join(folder));
    }
    let _ = std::fs::remove_dir(root);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::tests::TempDir;
    use std::fs;

    #[test]
    fn renaming_a_project_renames_its_folder_and_its_file() {
        let dir = TempDir::new();
        let file = create(&dir.0.join("Night drive")).unwrap();
        fs::write(&file, "{}").unwrap();
        let other = file.with_file_name("Night drive 2.wren");
        fs::write(&other, "{}").unwrap();
        fs::write(dir.0.join("Night drive").join(RECORDINGS_FOLDER).join("take.wav"), "x").unwrap();

        let done = rename(&file, " Day drive ").unwrap();
        let root = dir.0.join("Day drive");
        assert_eq!(done.file, root.join(SAVES_FOLDER).join("Day drive.wren"));
        assert_eq!(done.folder, Some((dir.0.join("Night drive"), root.clone())));
        assert!(done.file.is_file());
        assert!(root.join(SAVES_FOLDER).join("Night drive 2.wren").is_file(), "other versions keep their names");
        assert!(root.join(RECORDINGS_FOLDER).join("take.wav").is_file());
        assert!(!dir.0.join("Night drive").exists());

        // Only the letter case.
        let done = rename(&done.file, "day Drive").unwrap();
        assert_eq!(done.file, dir.0.join("day Drive").join(SAVES_FOLDER).join("day Drive.wren"));
        let names: Vec<_> = fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["day Drive"]);

        // Names that are taken or not allowed change nothing.
        fs::create_dir(dir.0.join("Taken")).unwrap();
        assert!(rename(&done.file, "Taken").unwrap_err().contains("already"));
        assert!(rename(&done.file, "a/b").is_err());
        assert!(rename(&done.file, "Night drive 2").unwrap_err().contains("beside it"));
        assert!(done.file.is_file());
    }

    #[test]
    fn an_older_project_has_only_its_file_renamed() {
        let dir = TempDir::new();
        let file = dir.0.join("song.wren");
        fs::write(&file, "{}").unwrap();
        fs::create_dir(dir.0.join(AUDIO_FOLDER)).unwrap();
        let done = rename(&file, "Song two").unwrap();
        assert_eq!(done, Renamed { file: dir.0.join("Song two.wren"), folder: None });
        assert!(done.file.is_file() && !file.exists() && dir.0.join(AUDIO_FOLDER).is_dir());
    }

    #[test]
    fn a_folder_that_cannot_be_renamed_puts_the_file_back() {
        let dir = TempDir::new();
        let file = create(&dir.0.join("Busy")).unwrap();
        fs::write(&file, "{}").unwrap();
        // Windows will not rename a folder while a file in it is open without
        // sharing for deletion.
        let held = dir.0.join("Busy").join(IMPORTED_FOLDER).join("held.wav");
        fs::write(&held, "x").unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let _open = fs::OpenOptions::new().read(true).share_mode(1).open(&held).unwrap();
            let error = rename(&file, "Free").unwrap_err();
            assert!(error.contains("folder"), "{error}");
            assert!(file.is_file(), "the file has its old name again");
            assert!(!dir.0.join("Free").exists());
        }
    }

    #[test]
    fn a_new_project_gets_three_folders_and_a_file_to_save_to() {
        let dir = TempDir::new();
        let root = dir.0.join("Not there yet").join("Night drive");
        let file = create(&root).unwrap();
        assert_eq!(file, root.join("Saves").join("Night drive.wren"));
        let mut inside: Vec<_> = fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name()).collect();
        inside.sort();
        assert_eq!(inside, ["Imported audio", "Recordings", "Saves"]);

        let home = ProjectFolder::of(&file);
        assert_eq!(home.root(), root);
        assert_eq!(home.imported(), root.join("Imported audio"));
        assert_eq!(home.recordings(), root.join("Recordings"));
        assert!(home.holds(&root.join("Recordings").join("a.wav")));
        assert!(!home.holds(&root.join("mix.wav")) && !home.holds(&file));
    }

    #[test]
    fn older_projects_keep_their_one_audio_folder() {
        let dir = TempDir::new();
        for folder in [dir.0.join("Song"), dir.0.join("Saves")] {
            fs::create_dir_all(&folder).unwrap();
            let home = ProjectFolder::of(&folder.join("song.wren"));
            assert_eq!((home.root(), home.imported()), (folder.as_path(), folder.join("audio")));
            assert_eq!(home.recordings(), folder.join("audio"));
        }
    }

    #[test]
    fn what_is_there_already_is_never_mixed_with_a_new_project() {
        let dir = TempDir::new();
        assert_eq!(free_name(&dir.0, UNTITLED), "Untitled");
        let file = create(&dir.0.join("Untitled")).unwrap();
        // Nothing was saved, so the name can be used again.
        assert_eq!(free_name(&dir.0, UNTITLED), "Untitled");
        assert!(create(&dir.0.join("Untitled")).is_ok());
        fs::write(&file, "{}").unwrap();
        assert_eq!(free_name(&dir.0, UNTITLED), "Untitled 2");
        assert_eq!(create(&dir.0.join("Untitled")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);

        // Someone else's folder, or a file.
        fs::create_dir_all(dir.0.join("Holiday")).unwrap();
        fs::write(dir.0.join("Holiday").join("photo.jpg"), "x").unwrap();
        fs::write(dir.0.join("note"), "x").unwrap();
        assert!(is_taken(&dir.0.join("Holiday")) && is_taken(&dir.0.join("note")));
    }

    #[test]
    fn taking_back_a_new_project_leaves_anything_with_contents() {
        let dir = TempDir::new();
        let root = dir.0.join("Song");
        create(&root).unwrap();
        remove_if_empty(&root);
        assert!(!root.exists());
        create(&root).unwrap();
        fs::write(root.join("Recordings").join("take.wav"), "x").unwrap();
        remove_if_empty(&root);
        assert!(root.join("Recordings").join("take.wav").is_file());
    }

    #[test]
    fn names_that_windows_refuses_are_caught() {
        for good in ["Untitled", "Night drive (demo) #2", "Café Noël", "Console", "COM10", "v1.2"] {
            assert_eq!(name_problem(good), None, "{good}");
        }
        for bad in ["", "  ", "a/b", r"a\b", "what?", "a:b", "end.", "con", "NUL.txt", "lpt1", "a\tb", &"x".repeat(81)] {
            assert!(name_problem(bad).is_some(), "{bad}");
        }
    }
}
