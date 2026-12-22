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
