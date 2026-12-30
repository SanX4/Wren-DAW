//! The audio files a project plays: which of them it has lost, which lie
//! outside its folder, copying those in and finding lost ones again.
//!
//! Nothing here moves, changes or deletes a file that was already there.

use crate::home::ProjectFolder;
use crate::model::{FxSlot, Media, Project};
use crate::persist::same_file;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Bytes copied or compared at a time.
const PIECE: usize = 1 << 20;
/// How far down a folder is searched, and how much of it is looked at, so that
/// picking a whole drive ends in reasonable time.
const SEARCH_DEPTH: usize = 8;
const SEARCH_ENTRIES: usize = 100_000;

/// The files that items, takes and samplers play, one entry per path.
pub fn used_media(project: &Project) -> Vec<&Media> {
    let used: HashSet<_> = project
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter().chain(t.takes.iter().flat_map(|lane| &lane.clips)))
        .filter_map(|clip| clip.source.media())
        .chain(project.fx_slots().flat_map(FxSlot::sample_media))
        .collect();
    let mut seen = HashSet::new();
    project.media.iter().filter(|m| used.contains(&m.id) && seen.insert(&m.path)).collect()
}

/// The files the project plays that are not where it expects them.
pub fn missing(project: &Project) -> Vec<&Media> {
    used_media(project).into_iter().filter(|m| !m.path.is_file()).collect()
}

/// The files the project plays that are not in an audio folder of `home`, and
/// are there to copy.
pub fn outside(project: &Project, home: &ProjectFolder) -> Vec<PathBuf> {
    used_media(project)
        .into_iter()
        .filter(|m| !home.holds(&m.path) && m.path.is_file())
        .map(|m| m.path.clone())
        .collect()
}

/// Gives a path to `source`'s audio in an audio folder of the project folder
/// `home`: the source itself if it is there already, and otherwise a copy. A
/// file already there with the same contents is used again, and a different one
/// with the same name is never replaced.
///
/// `progress` hears how many more bytes have been copied, and stops the copy
/// by returning false.
pub fn bring_in(source: &Path, home: &ProjectFolder, progress: &mut dyn FnMut(u64) -> bool) -> io::Result<PathBuf> {
    if home.holds(source) {
        return Ok(source.to_path_buf());
    }
    let mut original = File::open(source)?;
    let audio = home.place_for(source);
    fs::create_dir_all(&audio)?;
    let stem = source.file_stem().map_or_else(|| "audio".into(), |s| s.to_string_lossy());
    let extension = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut number = 1;
    loop {
        let name = if number == 1 { format!("{stem}{extension}") } else { format!("{stem} ({number}){extension}") };
        let target = audio.join(name);
        // Claiming the name and creating the file in one step: two copies made
        // at the same time cannot write over each other.
        match File::options().write(true).create_new(true).open(&target) {
            Ok(copy) => {
                let copied = copy_all(&mut original, copy, progress);
                if copied.is_err() {
                    let _ = fs::remove_file(&target);
                }
                return copied.map(|()| target);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if same_file(&target, source) || same_contents(&target, source)? {
                    return Ok(target);
                }
                number += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

fn copy_all(from: &mut File, mut to: File, progress: &mut dyn FnMut(u64) -> bool) -> io::Result<()> {
    let mut piece = vec![0; PIECE];
    loop {
        let count = from.read(&mut piece)?;
        if count == 0 {
            return to.sync_all();
        }
        to.write_all(&piece[..count])?;
        if !progress(count as u64) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "the copy was stopped"));
        }
    }
}

fn same_contents(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let length = a.metadata()?.len();
    if length != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut one, mut two) = (vec![0; PIECE], vec![0; PIECE]);
    let mut left = length;
    while left > 0 {
        let count = left.min(PIECE as u64) as usize;
        a.read_exact(&mut one[..count])?;
        b.read_exact(&mut two[..count])?;
        if one[..count] != two[..count] {
            return Ok(false);
        }
        left -= count as u64;
    }
    Ok(true)
}

/// A file's name as it is compared when searching: without regard to letter
/// case.
pub fn search_name(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_string_lossy().to_lowercase())
}

/// Looks through `folder` and the folders in it for files with any of `names`,
/// as [`search_name`] gives them. Nearer files come first. Links to other
/// folders are not followed.
pub fn find_by_name(folder: &Path, names: &HashSet<String>) -> HashMap<String, Vec<PathBuf>> {
    let mut found: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut waiting = VecDeque::from([(folder.to_path_buf(), 0)]);
    let mut seen = 0;
    while let Some((folder, depth)) = waiting.pop_front() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            seen += 1;
            if seen > SEARCH_ENTRIES {
                return found;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() {
                if depth < SEARCH_DEPTH {
                    waiting.push_back((path, depth + 1));
                }
            } else if let Some(name) = search_name(&path).filter(|n| names.contains(n)) {
                found.entry(name).or_default().push(path);
            }
        }
    }
    found
}

/// An audio file in a project's folder that nothing needs any more.
#[derive(Clone, Debug, PartialEq)]
pub struct Unused {
    pub path: PathBuf,
    pub bytes: u64,
    pub modified: Option<std::time::SystemTime>,
}

/// What clean-up found.
#[derive(Clone, Debug, PartialEq)]
pub enum CleanUp {
    /// Files that nothing names, largest first.
    Unused(Vec<Unused>),
    /// Versions of the project that could not be read, and why. While any is
    /// there, nothing is offered: it may need any of the files.
    Unreadable(Vec<(PathBuf, String)>),
}

/// How deep in an audio folder files are looked for.
const CLEAN_DEPTH: usize = 4;

/// The project files that are versions of the one at `file`: every one in
/// its Saves folder, or for an older project, every one beside it, which share
/// its `audio` folder.
pub fn versions(file: &Path) -> Vec<PathBuf> {
    let Some(folder) = file.parent() else { return Vec::new() };
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            p.extension().is_some_and(|x| {
                crate::persist::PROJECT_EXTENSIONS.iter().any(|ext| x.eq_ignore_ascii_case(ext))
            })
        })
        .collect();
    found.sort();
    found
}

/// A path as Windows compares paths: whole, and in any letter case.
fn path_key(path: &Path) -> String {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().to_lowercase()
}

/// The audio files in the audio folders of the project at `file` that none
/// of its versions on disk, nor any project in `keep` (the open one, its undo
/// steps, its recovery copy, and other projects known to use them), names.
/// Only files with one of `extensions` are listed: nothing else is ever
/// offered. Nothing is changed.
pub fn unused_audio(file: &Path, keep: &[&Project], extensions: &[&str]) -> CleanUp {
    let mut named: HashSet<String> = HashSet::new();
    let mut unreadable = Vec::new();
    for version in versions(file) {
        match crate::persist::load(&version) {
            Ok(project) => named.extend(project.media.iter().map(|m| path_key(&m.path))),
            Err(e) => unreadable.push((version, e.to_string())),
        }
    }
    if !unreadable.is_empty() {
        return CleanUp::Unreadable(unreadable);
    }
    named.extend(keep.iter().flat_map(|p| &p.media).map(|m| path_key(&m.path)));

    let home = ProjectFolder::of(file);
    let mut folders = vec![home.imported(), home.recordings()];
    folders.dedup();
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut queue: VecDeque<(PathBuf, usize)> = folders.into_iter().map(|f| (f, 0)).collect();
    while let Some((folder, depth)) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                if depth + 1 < CLEAN_DEPTH && !meta.file_type().is_symlink() {
                    queue.push_back((path, depth + 1));
                }
                continue;
            }
            let audio = path.extension().is_some_and(|x| extensions.iter().any(|e| x.eq_ignore_ascii_case(e)));
            let key = path_key(&path);
            if !audio || !meta.is_file() || named.contains(&key) || !seen.insert(key) {
                continue;
            }
            found.push(Unused { path, bytes: meta.len(), modified: meta.modified().ok() });
        }
    }
    found.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    CleanUp::Unused(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::tests::TempDir;

    #[test]
    fn a_samplers_files_are_never_offered_for_clean_up_and_are_found_when_missing() {
        let dir = TempDir::new();
        let file = crate::home::create(&dir.0.join("Song")).unwrap();
        let imported = dir.0.join("Song").join(crate::home::IMPORTED_FOLDER);
        let (one, two, gone) = (imported.join("piano C3.wav"), imported.join("piano C4.wav"), imported.join("piano C5.wav"));
        write(&one, "x");
        write(&two, "x");
        let mut project = Project::default();
        let track = project.add_track("piano");
        let sampler = project.set_instrument(track, "sampler", None).unwrap();
        let zones: Vec<crate::SampleZone> = [&one, &two, &gone]
            .iter()
            .map(|path| crate::SampleZone {
                media: project.add_media((*path).clone(), 1.0, 1, 48_000),
                root: 60,
                keys: (0, 127),
                velocities: (1, 127),
                looped: None,
            })
            .collect();
        project.fx_slot_mut(sampler).unwrap().zones = zones;
        crate::persist::save(&project, &file).unwrap();

        let CleanUp::Unused(found) = unused_audio(&file, &[&project], &["wav"]) else { panic!() };
        assert!(found.is_empty(), "{found:?}");
        let missing: Vec<_> = missing(&project).into_iter().map(|m| m.path.clone()).collect();
        assert_eq!(missing, [gone]);
        let elsewhere = dir.0.join("elsewhere.wav");
        write(&elsewhere, "x");
        project.media[0].path = elsewhere.clone();
        assert_eq!(outside(&project, &ProjectFolder::of(&file)), [elsewhere], "and copied in when collecting");
    }

    #[test]
    fn clean_up_offers_only_audio_that_no_version_needs() {
        let dir = TempDir::new();
        let file = crate::home::create(&dir.0.join("Song")).unwrap();
        let root = dir.0.join("Song");
        let imported = root.join(crate::home::IMPORTED_FOLDER);
        let recordings = root.join(crate::home::RECORDINGS_FOLDER);
        let (kept, old, open, undone, spare, deep, notes) = (
            imported.join("drums.wav"),
            recordings.join("take 1.wav"),
            recordings.join("take 2.wav"),
            recordings.join("take 3.WAV"),
            imported.join("spare.flac"),
            imported.join("a").join("b").join("deep.wav"),
            imported.join("notes.txt"),
        );
        for path in [&kept, &old, &open, &undone, &deep, &notes] {
            write(path, "x");
        }
        write(&spare, "xxxx");
        let mut saved = Project::default();
        saved.add_media(kept.clone(), 1.0, 1, 48_000);
        crate::persist::save(&saved, &file).unwrap();
        // Another version in Saves still uses the first take.
        let mut version = Project::default();
        version.add_media(old.clone(), 1.0, 1, 48_000);
        crate::persist::save(&version, &file.with_file_name("Song 2.wren")).unwrap();
        // The open project, not saved yet, and an undo step.
        let mut current = saved.clone();
        current.add_media(open.clone(), 1.0, 1, 48_000);
        let mut step = Project::default();
        step.add_media(PathBuf::from(undone.to_string_lossy().to_lowercase()), 1.0, 1, 48_000);

        let CleanUp::Unused(found) = unused_audio(&file, &[&current, &step], &["wav", "flac"]) else { panic!() };
        let names: Vec<_> = found.iter().map(|u| u.path.clone()).collect();
        assert_eq!(names, [spare.clone(), deep.clone()], "largest first, and never anything but audio");
        assert_eq!(found[0].bytes, 4);

        // A version that cannot be read may need anything.
        write(&file.with_file_name("broken.wren"), "{ not a project");
        let CleanUp::Unreadable(why) = unused_audio(&file, &[&current], &["wav"]) else { panic!() };
        assert_eq!(why.len(), 1);
        assert!(why[0].0.ends_with("broken.wren"));
    }

    #[test]
    fn an_older_project_shares_its_audio_folder_with_the_files_beside_it() {
        let dir = TempDir::new();
        let (file, other) = (dir.0.join("one.wren"), dir.0.join("two.wren"));
        let (a, b) = (dir.0.join("audio").join("a.wav"), dir.0.join("audio").join("b.wav"));
        write(&a, "x");
        write(&b, "x");
        let mut p = Project::default();
        p.add_media(b.clone(), 1.0, 1, 48_000);
        crate::persist::save(&Project::default(), &file).unwrap();
        crate::persist::save(&p, &other).unwrap();
        assert_eq!(versions(&file), [file.clone(), other.clone()]);
        let CleanUp::Unused(found) = unused_audio(&file, &[], &["wav"]) else { panic!() };
        assert_eq!(found.iter().map(|u| &u.path).collect::<Vec<_>>(), [&a]);
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Of a project file saved straight into `folder`.
    fn home(folder: &Path) -> ProjectFolder {
        ProjectFolder::of(&folder.join("song.wren"))
    }

    fn all(_: u64) -> bool {
        true
    }

    #[test]
    fn only_files_that_items_and_takes_play_are_listed() {
        let dir = TempDir::new();
        let (song, library) = (dir.0.join("song"), dir.0.join("library"));
        let (inside, out, take, unused, gone) = (
            song.join("audio").join("in.wav"),
            library.join("out.wav"),
            library.join("take.wav"),
            library.join("unused.wav"),
            library.join("gone.wav"),
        );
        for file in [&inside, &out, &take, &unused] {
            write(file, "x");
        }
        let mut p = Project::default();
        let t = p.add_track("");
        for file in [&inside, &out, &gone] {
            let media = p.add_media(file.clone(), 1.0, 1, 48_000);
            p.add_audio_clip(t, media, 0.0);
        }
        let recorded = p.add_media(take.clone(), 1.0, 1, 48_000);
        p.record_takes(t, recorded, &[crate::Pass { start: 0.0, offset: 0.0, length: 1.0 }], 0).unwrap();
        p.add_media(unused, 1.0, 1, 48_000);

        let missing: Vec<_> = missing(&p).iter().map(|m| m.path.clone()).collect();
        assert_eq!(missing, [gone]);
        let outside = outside(&p, &home(&song));
        assert!(outside.contains(&out) && outside.contains(&take), "takes count: {outside:?}");
        assert_eq!(outside.len(), 2, "not the file inside, the unused one or the missing one");
    }

    #[test]
    fn a_copy_never_replaces_another_file_and_is_used_again() {
        let dir = TempDir::new();
        let song = dir.0.join("song");
        let (first, second) = (dir.0.join("a").join("kick.wav"), dir.0.join("b").join("kick.wav"));
        write(&first, "one");
        write(&second, "two!");

        let copy = bring_in(&first, &home(&song), &mut all).unwrap();
        assert_eq!(copy, song.join("audio").join("kick.wav"));
        assert_eq!(fs::read_to_string(&copy).unwrap(), "one");
        assert_eq!(fs::read_to_string(&first).unwrap(), "one", "the original stays");
        assert_eq!(bring_in(&first, &home(&song), &mut all).unwrap(), copy, "the same file is not copied twice");

        let other = bring_in(&second, &home(&song), &mut all).unwrap();
        assert_eq!(other, song.join("audio").join("kick (2).wav"));
        assert_eq!(fs::read_to_string(&copy).unwrap(), "one");
        assert_eq!(bring_in(&second, &home(&song), &mut all).unwrap(), other);

        // What is in the audio folder already stays where it is. The rest of
        // the project folder does not count.
        let own = song.join("audio").join("drums").join("snare.wav");
        write(&own, "s");
        assert_eq!(bring_in(&own, &home(&song), &mut all).unwrap(), own);
        let loose = song.join("loose.wav");
        write(&loose, "l");
        assert_eq!(bring_in(&loose, &home(&song), &mut all).unwrap(), song.join("audio").join("loose.wav"));
    }

    #[test]
    fn copies_are_sorted_into_imports_and_recordings() {
        let dir = TempDir::new();
        let file = crate::home::create(&dir.0.join("Song")).unwrap();
        let home = ProjectFolder::of(&file);
        let (loops, take) = (dir.0.join("loops").join("kick.wav"), dir.0.join("Recordings").join("Guitar.wav"));
        write(&loops, "one");
        write(&take, "two");
        assert_eq!(bring_in(&loops, &home, &mut all).unwrap(), home.imported().join("kick.wav"));
        let kept = bring_in(&take, &home, &mut all).unwrap();
        assert_eq!(kept, home.recordings().join("Guitar.wav"));
        assert_eq!(bring_in(&kept, &home, &mut all).unwrap(), kept, "it is home already");
    }

    #[test]
    fn a_stopped_or_failed_copy_leaves_nothing() {
        let dir = TempDir::new();
        let song = dir.0.join("song");
        let source = dir.0.join("long.wav");
        write(&source, "something");
        let stopped = bring_in(&source, &home(&song), &mut |_| false);
        assert_eq!(stopped.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(fs::read_dir(song.join("audio")).unwrap().count(), 0);
        assert!(bring_in(&dir.0.join("not there.wav"), &home(&song), &mut all).is_err());
        assert_eq!(fs::read_dir(song.join("audio")).unwrap().count(), 0);
    }

    #[test]
    fn a_folder_is_searched_by_name_whatever_the_letter_case() {
        let dir = TempDir::new();
        write(&dir.0.join("deep").join("er").join("Guitar.WAV"), "far");
        write(&dir.0.join("guitar.wav"), "near");
        write(&dir.0.join("deep").join("bass.wav"), "b");
        let names = ["guitar.wav".to_string(), "bass.wav".to_string(), "drums.wav".to_string()].into();
        let found = find_by_name(&dir.0, &names);
        assert_eq!(found["guitar.wav"], [dir.0.join("guitar.wav"), dir.0.join("deep").join("er").join("Guitar.WAV")]);
        assert_eq!(found["bass.wav"].len(), 1);
        assert!(!found.contains_key("drums.wav"));
    }
}
