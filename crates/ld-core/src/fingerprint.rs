//! Recognising an audio file by what is in it, so that a file that was renamed
//! or moved can be found again.
//!
//! A project keeps one [`Fingerprint`] for each audio file it plays, written
//! when the project is saved. It is a hint: a file with the same length and
//! the same bytes in sixteen places across it is taken for the same one, and
//! the caller still compares what the file says about itself.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// A file this small is read whole.
const WHOLE: u64 = 1 << 20;
/// A larger one is read in this many pieces, spread evenly from its first
/// byte to its last.
const SAMPLES: u64 = 16;
const SAMPLE: u64 = 64 * 1024;
/// How far down a folder is searched, and how many entries are looked at.
const DEPTH: usize = 8;
const ENTRIES: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Fingerprint {
    pub size: u64,
    pub hash: u64,
}

/// Mixes `bytes` into `hash`, eight at a time.
fn mix(mut hash: u64, bytes: &[u8]) -> u64 {
    let mut words = bytes.chunks_exact(8);
    for word in &mut words {
        let word = u64::from_le_bytes(word.try_into().expect("eight bytes"));
        hash = (hash ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    }
    for byte in words.remainder() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// What is in the file at `path`. Reads at most a megabyte of it.
pub fn of(path: &Path) -> io::Result<Fingerprint> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut hash = mix(0xcbf2_9ce4_8422_2325, &size.to_le_bytes());
    if size <= WHOLE {
        let mut all = Vec::with_capacity(size as usize);
        file.read_to_end(&mut all)?;
        return Ok(Fingerprint { size, hash: mix(hash, &all) });
    }
    let mut piece = vec![0; SAMPLE as usize];
    for n in 0..SAMPLES {
        let at = (size - SAMPLE) / (SAMPLES - 1) * n;
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut piece)?;
        hash = mix(hash, &piece);
    }
    Ok(Fingerprint { size, hash })
}

/// Looks through `folder` and the folders in it for files that have one of
/// the `wanted` fingerprints, whatever they are called. Only files of a size
/// somebody is looking for are read. Nearer files come first. Links to other
/// folders are not followed.
pub fn find(folder: &Path, wanted: &HashSet<Fingerprint>) -> HashMap<Fingerprint, Vec<PathBuf>> {
    let sizes: HashSet<u64> = wanted.iter().map(|f| f.size).collect();
    let mut found: HashMap<Fingerprint, Vec<PathBuf>> = HashMap::new();
    let mut waiting = VecDeque::from([(folder.to_path_buf(), 0)]);
    let mut seen = 0;
    while let Some((folder, depth)) = waiting.pop_front() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            seen += 1;
            if seen > ENTRIES {
                return found;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() {
                if depth < DEPTH {
                    waiting.push_back((path, depth + 1));
                }
            } else if kind.is_file() && entry.metadata().is_ok_and(|m| sizes.contains(&m.len())) {
                if let Some(print) = of(&path).ok().filter(|p| wanted.contains(p)) {
                    found.entry(print).or_default().push(path);
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::tests::TempDir;

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// Bytes that do not repeat, `n` of them.
    fn noise(n: usize, seed: u64) -> Vec<u8> {
        let mut state = seed;
        (0..n)
            .map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (state >> 33) as u8
            })
            .collect()
    }

    #[test]
    fn a_copy_has_the_same_fingerprint_and_any_change_in_a_small_file_shows() {
        let dir = TempDir::new();
        let bytes = noise(5000, 1);
        write(&dir.0.join("a.wav"), &bytes);
        write(&dir.0.join("copy.wav"), &bytes);
        assert_eq!(of(&dir.0.join("a.wav")).unwrap(), of(&dir.0.join("copy.wav")).unwrap());
        for at in [0, 17, 2500, 4999] {
            let mut other = bytes.clone();
            other[at] ^= 1;
            write(&dir.0.join("other.wav"), &other);
            assert_ne!(of(&dir.0.join("a.wav")).unwrap(), of(&dir.0.join("other.wav")).unwrap(), "byte {at}");
        }
        write(&dir.0.join("longer.wav"), &noise(5001, 1));
        assert_ne!(of(&dir.0.join("a.wav")).unwrap(), of(&dir.0.join("longer.wav")).unwrap());
    }

    #[test]
    fn a_big_file_is_not_read_whole_but_its_head_middle_and_end_count() {
        let dir = TempDir::new();
        let size = 5 << 20;
        let bytes = noise(size, 2);
        write(&dir.0.join("big.wav"), &bytes);
        let print = of(&dir.0.join("big.wav")).unwrap();
        assert_eq!(print.size, size as u64);
        for at in [100, size / 2, size - 100] {
            let mut other = bytes.clone();
            // Within the pieces that are read: the first, the one nearest the
            // middle, the last.
            let at = if at == size / 2 { (size - SAMPLE as usize) / 15 * 8 + 10 } else { at };
            other[at] ^= 1;
            write(&dir.0.join("other.wav"), &other);
            assert_ne!(print, of(&dir.0.join("other.wav")).unwrap(), "byte {at}");
        }
    }

    #[test]
    fn a_renamed_file_is_found_by_its_contents_and_a_decoy_of_the_same_size_is_not() {
        let dir = TempDir::new();
        let bytes = noise(3000, 3);
        write(&dir.0.join("take 1.wav"), &bytes);
        let wanted = of(&dir.0.join("take 1.wav")).unwrap();
        fs::remove_file(dir.0.join("take 1.wav")).unwrap();

        let other = dir.0.join("Elsewhere");
        write(&other.join("decoy.wav"), &noise(3000, 4));
        write(&other.join("short.wav"), &bytes[..2999]);
        write(&other.join("deeper").join("Vocals (renamed).wav"), &bytes);
        let found = find(&other, &HashSet::from([wanted]));
        assert_eq!(found.len(), 1);
        assert_eq!(found[&wanted], [other.join("deeper").join("Vocals (renamed).wav")]);
        assert!(find(&other, &HashSet::new()).is_empty());
    }
}

#[cfg(test)]
mod saving_tests {
    use super::*;
    use crate::model::Project;
    use crate::persist::{self, tests::TempDir};

    #[test]
    fn saving_writes_the_fingerprint_of_files_that_are_there_and_keeps_that_of_files_that_are_not() {
        let dir = TempDir::new();
        let here = dir.0.join("audio").join("here.wav");
        fs::create_dir_all(here.parent().unwrap()).unwrap();
        fs::write(&here, [7u8; 4000]).unwrap();
        let mut project = Project::default();
        project.add_media(here.clone(), 1.0, 1, 48_000);
        project.add_media(dir.0.join("audio").join("gone.wav"), 1.0, 1, 48_000);
        project.add_media(dir.0.join("audio").join("never seen.wav"), 1.0, 1, 48_000);
        let old = Fingerprint { size: 12, hash: 34 };
        project.media[1].fingerprint = Some(old);
        let file = dir.0.join("p.wren");
        persist::save(&project, &file).unwrap();
        let loaded = persist::load(&file).unwrap();
        assert_eq!(loaded.media[0].fingerprint, Some(of(&here).unwrap()));
        assert_eq!(loaded.media[1].fingerprint, Some(old), "kept while the file is away");
        assert_eq!(loaded.media[2].fingerprint, None);
        assert_eq!(project.media[0].fingerprint, None, "the open project is not changed by saving");
    }

    #[test]
    fn a_project_without_files_that_exist_is_saved_as_before_and_old_files_still_open() {
        let dir = TempDir::new();
        let mut project = Project::default();
        project.add_media(dir.0.join("audio").join("gone.wav"), 1.0, 1, 48_000);
        let file = dir.0.join("p.wren");
        persist::save(&project, &file).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains("fingerprint"), "{text}");
        assert!(persist::load(&file).unwrap().media[0].fingerprint.is_none());
        assert!(text.contains("\"format_version\": 1"), "{text}");
    }
}
