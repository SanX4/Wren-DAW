//! A song as one file: the project and the audio it plays, packed to be sent
//! or kept, and unpacked into a project folder of its own.
//!
//! ```text
//! WRENPACK            8 bytes
//! version             u32, little endian
//! manifest length     u32
//! manifest            JSON: the project, and the files that follow
//! each file           its bytes, then a u64 that stands for them
//! ```
//!
//! Nothing in a pack says where a file is written. Unpacking makes a new
//! project folder, puts every file in one of its two audio folders under a name
//! it makes itself from what the pack calls it, and never writes anywhere else.
//! What a pack claims is checked against its own length before anything is
//! written, and the files are not compressed, so unpacking never takes more
//! room than the pack does.

use crate::home::{self, IMPORTED_FOLDER, RECORDINGS_FOLDER};
use crate::model::{MediaId, Project};
use crate::persist;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// A packed song's file name ends in this.
pub const EXTENSION: &str = "wrenpack";

const MAGIC: &[u8; 8] = b"WRENPACK";
const VERSION: u32 = 1;
/// The most a manifest may take, and the most files a pack may hold.
const MAX_MANIFEST: u64 = 64 << 20;
const MAX_FILES: usize = 100_000;
/// The longest a file's name is kept, before its extension.
const LONGEST_STEM: usize = 120;
/// Bytes read or written at a time: a multiple of eight.
const PIECE: usize = 1 << 20;
/// What a file may be called at the end, in the new project. Anything else gets
/// `.audio` after its name, which no program starts.
const AUDIO_EXTENSIONS: &[&str] =
    &["wav", "wave", "flac", "mp3", "ogg", "oga", "opus", "m4a", "mp4", "aac", "aif", "aiff", "aifc", "wma", "wv", "mka", "caf"];

#[derive(Debug)]
pub enum PackError {
    Io(io::Error),
    /// The file is not a pack, or is not whole.
    Damaged(String),
    /// A pack made by a newer Wren.
    Newer,
    /// Something in the way, in words for the user.
    Refused(String),
    /// The progress function said to stop.
    Stopped,
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackError::Io(e) => write!(f, "{e}"),
            PackError::Damaged(why) => write!(f, "this is not a whole Wren pack: {why}"),
            PackError::Newer => write!(f, "this pack was made by a newer Wren, which this one cannot read"),
            PackError::Refused(why) => write!(f, "{why}"),
            PackError::Stopped => write!(f, "it was stopped"),
        }
    }
}

impl From<io::Error> for PackError {
    fn from(e: io::Error) -> Self {
        PackError::Io(e)
    }
}

impl From<persist::PersistError> for PackError {
    fn from(e: persist::PersistError) -> Self {
        PackError::Refused(format!("The project could not be written: {e}"))
    }
}

impl From<serde_json::Error> for PackError {
    fn from(e: serde_json::Error) -> Self {
        PackError::Damaged(e.to_string())
    }
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    /// What the song was called.
    name: String,
    project: Project,
    files: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    /// What the file was called. Only a hint for the name it is given.
    name: String,
    /// It was a recording, and goes back to the recordings.
    recording: bool,
    size: u64,
    /// The media of the project that play this file.
    media: Vec<MediaId>,
}

/// What [`pack`] did.
#[derive(Debug, PartialEq)]
pub struct Packed {
    pub files: usize,
    pub bytes: u64,
    /// Files the song plays that were not there, so are not in the pack.
    pub missing: Vec<PathBuf>,
}

/// What [`unpack`] made.
#[derive(Debug, PartialEq)]
pub struct Unpacked {
    /// The project file, in the `Saves` folder of the new project folder.
    pub file: PathBuf,
    pub root: PathBuf,
    pub files: usize,
}

/// Stands for the bytes it has been given. Not secret, only to tell a file
/// that is whole from one that is not.
struct Digest(u64);

impl Digest {
    fn new() -> Self {
        Digest(0xcbf2_9ce4_8422_2325)
    }

    /// Every piece but the last must be a multiple of eight bytes.
    fn add(&mut self, bytes: &[u8]) {
        let mut words = bytes.chunks_exact(8);
        for word in &mut words {
            let word = u64::from_le_bytes(word.try_into().expect("eight bytes"));
            self.0 = (self.0 ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
        }
        for byte in words.remainder() {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Reads until `buffer` is full or the input ends.
fn fill(from: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut have = 0;
    while have < buffer.len() {
        match from.read(&mut buffer[have..]) {
            Ok(0) => break,
            Ok(n) => have += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(have)
}

/// Copies exactly `size` bytes, and gives what stands for them.
fn copy_exactly(
    from: &mut impl Read,
    to: &mut impl Write,
    size: u64,
    progress: &mut dyn FnMut(u64) -> bool,
    short: &str,
) -> Result<u64, PackError> {
    let mut piece = vec![0; PIECE];
    let mut digest = Digest::new();
    let mut left = size;
    while left > 0 {
        let want = left.min(PIECE as u64) as usize;
        if fill(from, &mut piece[..want])? < want {
            return Err(PackError::Damaged(short.to_string()));
        }
        digest.add(&piece[..want]);
        to.write_all(&piece[..want])?;
        left -= want as u64;
        if !progress(want as u64) {
            return Err(PackError::Stopped);
        }
    }
    Ok(digest.0)
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| "audio".to_string(), |n| n.to_string_lossy().into_owned())
}

/// Packs `project` into the file `target`, which is replaced only once the
/// pack is whole. `progress` hears how many more bytes are done, and stops it
/// by returning false.
pub fn pack(project: &Project, name: &str, target: &Path, progress: &mut dyn FnMut(u64) -> bool) -> Result<Packed, PackError> {
    if persist::uses_file(project, target) {
        return Err(PackError::Refused("That is one of the song's audio files. Pack it to a file of its own.".to_string()));
    }
    let mut stored = project.clone();
    // What the song plays, one entry for each file.
    let mut entries: Vec<(PathBuf, Entry)> = Vec::new();
    let mut missing = Vec::new();
    // What items, takes and samplers play, and the song on the Practice screen.
    let mut used: HashSet<PathBuf> = crate::files::used_media(project).into_iter().map(|m| m.path.clone()).collect();
    used.extend(project.song_media().map(|m| m.path.clone()));
    for media in &mut stored.media {
        let original = std::mem::take(&mut media.path);
        let there = used.contains(&original) && original.is_file();
        if used.contains(&original) && !there && !missing.contains(&original) {
            missing.push(original.clone());
        }
        // Where the song was kept is of no use to anybody else.
        media.path = PathBuf::from(file_name(&original));
        if !there {
            continue;
        }
        if media.fingerprint.is_none() {
            media.fingerprint = crate::fingerprint::of(&original).ok();
        }
        match entries.iter_mut().find(|(path, _)| *path == original) {
            Some((_, entry)) => entry.media.push(media.id),
            None => {
                let recording = original.parent().and_then(Path::file_name).is_some_and(|f| f.eq_ignore_ascii_case(RECORDINGS_FOLDER));
                let size = fs::metadata(&original)?.len();
                entries.push((original, Entry { name: file_name(&media.path), recording, size, media: vec![media.id] }));
            }
        }
    }
    if entries.len() > MAX_FILES {
        return Err(PackError::Refused("The song plays too many files to pack.".to_string()));
    }
    let manifest = serde_json::to_vec(&Manifest {
        name: name.trim().to_string(),
        project: stored,
        files: entries.iter().map(|(_, e)| Entry { name: e.name.clone(), recording: e.recording, size: e.size, media: e.media.clone() }).collect(),
    })?;

    let mut temp = target.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let written = (|| -> Result<u64, PackError> {
        let mut out = io::BufWriter::new(File::create(&temp)?);
        out.write_all(MAGIC)?;
        out.write_all(&VERSION.to_le_bytes())?;
        out.write_all(&u32::try_from(manifest.len()).map_err(|_| PackError::Refused("The song is too big to pack.".to_string()))?.to_le_bytes())?;
        out.write_all(&manifest)?;
        let mut bytes = 0;
        for (path, entry) in &entries {
            let mut source = File::open(path)?;
            let digest = copy_exactly(&mut source, &mut out, entry.size, progress, "a file was shorter than it was a moment ago")?;
            // A file that grew while it was read is not the one that was counted.
            if fill(&mut source, &mut [0; 1])? != 0 {
                return Err(PackError::Damaged("a file changed while it was packed".to_string()));
            }
            out.write_all(&digest.to_le_bytes())?;
            bytes += entry.size;
        }
        let file = out.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        Ok(bytes)
    })();
    match written.and_then(|bytes| fs::rename(&temp, target).map(|()| bytes).map_err(PackError::from)) {
        Ok(bytes) => Ok(Packed { files: entries.len(), bytes, missing }),
        Err(e) => {
            let _ = fs::remove_file(&temp);
            Err(e)
        }
    }
}

/// Windows keeps these names for devices, with any extension.
fn reserved(stem: &str) -> bool {
    let upper = stem.trim_end().to_ascii_uppercase();
    let numbered = |device: &str| upper.strip_prefix(device).is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()));
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&upper.as_str()) || numbered("COM") || numbered("LPT")
}

/// A name for a file in the new project, made from `given`, which may be
/// anything: it is cut down to its last part, and what Windows does not allow
/// in a name is left out. Not one of `taken`, which is compared without regard
/// to letter case, and which it joins.
fn safe_name(given: &str, taken: &mut HashSet<String>) -> String {
    let last = given.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last.chars().filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c)).collect();
    let clean = clean.trim_end_matches(['.', ' ']).trim_start();
    let (stem, extension) = match clean.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && extension.len() <= 8 && extension.chars().all(|c| c.is_ascii_alphanumeric()) => {
            if AUDIO_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()) {
                (stem, format!(".{extension}"))
            } else {
                (clean, ".audio".to_string())
            }
        }
        _ => (clean, String::new()),
    };
    let mut stem: String = stem.chars().take(LONGEST_STEM).collect();
    stem = stem.trim_end_matches(['.', ' ']).to_string();
    if stem.is_empty() {
        stem = "audio".to_string();
    }
    if reserved(&stem) || reserved(stem.split('.').next().unwrap_or("")) {
        stem.insert(0, '_');
    }
    for number in 1.. {
        let name = if number == 1 { format!("{stem}{extension}") } else { format!("{stem} ({number}){extension}") };
        if taken.insert(name.to_lowercase()) {
            return name;
        }
    }
    unreachable!("there are always more numbers")
}

/// Unpacks `pack` into a new project folder called `name` in `location`.
/// Whatever is there already is left as it is: the folder must be new. If it
/// cannot be finished, what was made is taken away again. `progress` hears how
/// many more bytes are done, and stops it by returning false.
pub fn unpack(pack: &Path, location: &Path, name: &str, progress: &mut dyn FnMut(u64) -> bool) -> Result<Unpacked, PackError> {
    let name = name.trim();
    if let Some(problem) = home::name_problem(name) {
        return Err(PackError::Refused(problem.to_string()));
    }
    let mut file = File::open(pack)?;
    let length = file.metadata()?.len();
    let mut head = [0; 16];
    if fill(&mut file, &mut head)? < head.len() || &head[..8] != MAGIC {
        return Err(PackError::Damaged("it does not begin like one".to_string()));
    }
    if u32::from_le_bytes(head[8..12].try_into().expect("four bytes")) > VERSION {
        return Err(PackError::Newer);
    }
    let manifest_length = u64::from(u32::from_le_bytes(head[12..16].try_into().expect("four bytes")));
    if manifest_length > MAX_MANIFEST || 16 + manifest_length > length {
        return Err(PackError::Damaged("its list of files is longer than it is".to_string()));
    }
    let mut text = vec![0; manifest_length as usize];
    file.read_exact(&mut text).map_err(|_| PackError::Damaged("its list of files is cut short".to_string()))?;
    let value: serde_json::Value = serde_json::from_slice(&text)?;
    if let Some(project) = value.get("project") {
        if project.get("format_version").and_then(|v| v.as_u64()).is_some_and(|v| v > u64::from(crate::model::FORMAT_VERSION)) {
            return Err(PackError::Newer);
        }
    }
    let manifest: Manifest = serde_json::from_value(value)?;
    // What the pack says it holds must be what it is as long as: nothing is
    // written for a file that is not there.
    if manifest.files.len() > MAX_FILES {
        return Err(PackError::Damaged("it holds too many files".to_string()));
    }
    let claimed = manifest
        .files
        .iter()
        .try_fold(16 + manifest_length, |sum, e| sum.checked_add(e.size)?.checked_add(8));
    if claimed != Some(length) {
        return Err(PackError::Damaged("it is not as long as its list of files says".to_string()));
    }
    let ids: HashSet<MediaId> = manifest.project.media.iter().map(|m| m.id).collect();
    if manifest.files.iter().flat_map(|e| &e.media).any(|id| !ids.contains(id)) {
        return Err(PackError::Damaged("a file belongs to nothing in the song".to_string()));
    }

    if !location.is_dir() {
        return Err(PackError::Refused(format!("{} is not a folder.", location.display())));
    }
    let root = location.join(name);
    let project_file = home::create(&root).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => PackError::Refused(format!("There is something called {name} in {} already.", location.display())),
        _ => PackError::Io(e),
    })?;
    let mut made: Vec<PathBuf> = Vec::new();
    let result = (|| -> Result<Unpacked, PackError> {
        let mut taken: [HashSet<String>; 2] = Default::default();
        let mut project = manifest.project;
        for entry in &manifest.files {
            let (folder, taken) = if entry.recording { (RECORDINGS_FOLDER, &mut taken[1]) } else { (IMPORTED_FOLDER, &mut taken[0]) };
            let target = root.join(folder).join(safe_name(&entry.name, taken));
            // A name that exists already is never written over.
            let mut out = File::options().write(true).create_new(true).open(&target)?;
            made.push(target.clone());
            let digest = copy_exactly(&mut file, &mut out, entry.size, progress, "it ends too soon")?;
            out.sync_all()?;
            let mut stands_for = [0; 8];
            file.read_exact(&mut stands_for).map_err(|_| PackError::Damaged("it ends too soon".to_string()))?;
            if u64::from_le_bytes(stands_for) != digest {
                return Err(PackError::Damaged(format!("{} was damaged", entry.name)));
            }
            for media in project.media.iter_mut().filter(|m| entry.media.contains(&m.id)) {
                media.path = target.clone();
            }
        }
        persist::save(&project, &project_file)?;
        Ok(Unpacked { file: project_file.clone(), root: root.clone(), files: manifest.files.len() })
    })();
    if result.is_err() {
        // Only what was made here, and the folders if nothing else is in them.
        for path in &made {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_file(&project_file);
        home::remove_if_empty(&root);
    }
    result
}

/// The folder a pack of the project named `name` unpacks to goes by this name.
pub fn folder_name(pack: &Path) -> String {
    pack.file_stem().map_or_else(|| home::UNTITLED.to_string(), |s| s.to_string_lossy().trim().to_string())
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::SAVES_FOLDER;
    use crate::persist::tests::TempDir;

    fn noise(n: usize, seed: u64) -> Vec<u8> {
        let mut state = seed;
        (0..n)
            .map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (state >> 33) as u8
            })
            .collect()
    }

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// A project with a sampler of two files, a recording and an item, in a
    /// folder of its own; and its file.
    fn song(dir: &Path) -> (Project, PathBuf) {
        let file = home::create(&dir.join("Night drive")).unwrap();
        let root = dir.join("Night drive");
        let mut project = Project::default();
        let track = project.add_track("piano");
        let sampler = project.set_instrument(track, "sampler", None).unwrap();
        let (c3, c4) = (root.join(IMPORTED_FOLDER).join("piano C3.wav"), root.join(IMPORTED_FOLDER).join("piano C4.wav"));
        write(&c3, &noise(3000, 1));
        write(&c4, &noise(2_500_000, 2));
        let zones: Vec<crate::SampleZone> = [&c3, &c4]
            .iter()
            .map(|p| crate::SampleZone { media: project.add_media((*p).clone(), 1.0, 1, 48_000), root: 60, keys: (0, 127), velocities: (1, 127), looped: None })
            .collect();
        project.fx_slot_mut(sampler).unwrap().zones = zones;
        let take = root.join(RECORDINGS_FOLDER).join("Track 1 take 1.wav");
        write(&take, &noise(70_000, 3));
        let media = project.add_media(take, 1.0, 1, 48_000);
        project.add_audio_clip(track, media, 0.0);
        persist::save(&project, &file).unwrap();
        (project, file)
    }

    fn no_progress() -> impl FnMut(u64) -> bool {
        |_| true
    }

    fn everything_under(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut waiting = vec![dir.to_path_buf()];
        while let Some(folder) = waiting.pop() {
            for entry in fs::read_dir(&folder).unwrap().flatten() {
                found.push(entry.path());
                if entry.path().is_dir() {
                    waiting.push(entry.path());
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_song_comes_back_whole_from_its_pack_in_a_folder_of_its_own() {
        let dir = TempDir::new();
        let (project, file) = song(&dir.0);
        let before = persist::load(&file).unwrap();
        let target = dir.0.join("Night drive.wrenpack");
        let packed = pack(&project, "Night drive", &target, &mut no_progress()).unwrap();
        assert_eq!(packed.files, 3, "both files of the sampler, and the recording");
        assert_eq!(packed.bytes, 3000 + 2_500_000 + 70_000);
        assert!(packed.missing.is_empty());

        let elsewhere = dir.0.join("Elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let done = unpack(&target, &elsewhere, "Night drive", &mut no_progress()).unwrap();
        assert_eq!(done.root, elsewhere.join("Night drive"));
        assert_eq!(done.file, elsewhere.join("Night drive").join(SAVES_FOLDER).join("Night drive.wren"));
        let after = persist::load(&done.file).unwrap();
        assert_eq!(after.media.len(), 3);
        let new_root = elsewhere.join("Night drive");
        for (was, now) in before.media.iter().zip(&after.media) {
            assert_eq!(was.id, now.id);
            assert_eq!(fs::read(&was.path).unwrap(), fs::read(&now.path).unwrap(), "{}", was.name);
            assert!(now.path.starts_with(&new_root), "{}", now.path.display());
        }
        assert!(after.media[2].path.starts_with(new_root.join(RECORDINGS_FOLDER)), "a recording stays a recording");
        assert_eq!(after.fx_slots().next().unwrap().zones, before.fx_slots().next().unwrap().zones, "the sampler's files and keys");
        assert!(crate::files::missing(&after).is_empty());
        assert_eq!(after.tracks[0].clips[0].start, before.tracks[0].clips[0].start);
        assert!(everything_under(&elsewhere).iter().all(|p| p.starts_with(&new_root)));
    }

    #[test]
    fn a_pack_says_nothing_of_where_the_song_was_kept_and_notes_what_was_missing() {
        let dir = TempDir::new();
        let (mut project, _) = song(&dir.0);
        let gone = dir.0.join("Private folder of somebody").join("gone.wav");
        let media = project.add_media(gone.clone(), 1.0, 1, 48_000);
        project.add_audio_clip(project.tracks[0].id, media, 3.0);
        let target = dir.0.join("p.wrenpack");
        let packed = pack(&project, "p", &target, &mut no_progress()).unwrap();
        assert_eq!(packed.missing, [gone]);
        let bytes = fs::read(&target).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("Private folder"), "nobody else needs to know");
        assert!(!text.contains(dir.0.to_string_lossy().as_ref()));
    }

    #[test]
    fn a_stopped_or_failed_pack_keeps_the_old_pack() {
        let dir = TempDir::new();
        let (project, _) = song(&dir.0);
        let target = dir.0.join("p.wrenpack");
        fs::write(&target, "the old pack").unwrap();
        let mut stop_after_a_little = {
            let mut done = 0;
            move |more| {
                done += more;
                done < 1_000_000
            }
        };
        assert!(matches!(pack(&project, "p", &target, &mut stop_after_a_little), Err(PackError::Stopped)));
        assert_eq!(fs::read_to_string(&target).unwrap(), "the old pack");
        assert!(!dir.0.join("p.wrenpack.tmp").exists());
        // A file that goes while it is read.
        fs::remove_file(&project.media[1].path).unwrap();
        let packed = pack(&project, "p", &target, &mut no_progress()).unwrap();
        assert_eq!(packed.missing.len(), 1);
        // Never over what the song plays.
        let audio = project.media[0].path.clone();
        let before = fs::read(&audio).unwrap();
        assert!(matches!(pack(&project, "p", &audio, &mut no_progress()), Err(PackError::Refused(_))));
        assert_eq!(fs::read(&audio).unwrap(), before);
    }

    /// A pack by hand, for what no honest Wren would make.
    fn forged(dir: &Path, names: &[&str]) -> PathBuf {
        let mut project = Project::default();
        let mut files = Vec::new();
        let mut data = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let media = project.add_media(PathBuf::from(format!("x{i}.wav")), 1.0, 1, 48_000);
            let bytes = noise(100 + i, i as u64);
            let mut digest = Digest::new();
            digest.add(&bytes);
            data.extend_from_slice(&bytes);
            data.extend_from_slice(&digest.0.to_le_bytes());
            files.push(Entry { name: (*name).to_string(), recording: i % 2 == 1, size: bytes.len() as u64, media: vec![media] });
        }
        let manifest = serde_json::to_vec(&Manifest { name: "Forged".into(), project, files }).unwrap();
        let mut pack = MAGIC.to_vec();
        pack.extend_from_slice(&VERSION.to_le_bytes());
        pack.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
        pack.extend_from_slice(&manifest);
        pack.extend_from_slice(&data);
        let path = dir.join("forged.wrenpack");
        fs::write(&path, pack).unwrap();
        path
    }

    #[test]
    fn whatever_names_a_pack_holds_every_file_lands_inside_the_new_folder() {
        let dir = TempDir::new();
        let hostile = [
            r"..\..\evil.wav",
            "../../evil2.wav",
            r"C:\Windows\System32\evil3.wav",
            "/etc/evil4.wav",
            r"\\server\share\evil5.wav",
            "CON.wav",
            "aux",
            "com1.txt",
            "NUL.tar.wav",
            "Kick.wav",
            "kick.WAV",
            "KICK.wav",
            "a.wav:hidden.exe",
            "trailing dots...",
            "spaced name .wav ",
            "",
            "....",
            r"dir\sub\deep.wav",
            "con",
            "Lpt9.wav",
        ];
        let pack_file = forged(&dir.0, &hostile);
        let location = dir.0.join("Songs");
        fs::create_dir_all(&location).unwrap();
        let outside_before = everything_under(&dir.0).into_iter().filter(|p| !p.starts_with(&location)).collect::<Vec<_>>();
        let done = unpack(&pack_file, &location, "Forged", &mut no_progress()).unwrap();

        let outside_after = everything_under(&dir.0).into_iter().filter(|p| !p.starts_with(&location)).collect::<Vec<_>>();
        assert_eq!(outside_before, outside_after, "nothing outside the new folder was made or touched");
        let inside: Vec<PathBuf> = everything_under(&done.root).into_iter().filter(|p| p.is_file()).collect();
        assert_eq!(inside.len(), hostile.len() + 1, "every file, and the project: {inside:?}");
        for path in &inside {
            let parent = path.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned();
            assert!([IMPORTED_FOLDER, RECORDINGS_FOLDER, SAVES_FOLDER].contains(&parent.as_str()), "{}", path.display());
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert!(!name.contains([':', '\\', '/']) && !name.ends_with(['.', ' ']), "{name}");
            assert!(!reserved(name.split('.').next().unwrap()), "{name}");
        }
        // Names that differ only in letter case do not take each other's place.
        let mut lower: Vec<String> = inside.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
        lower.sort();
        lower.dedup();
        assert_eq!(lower.len(), inside.len());
    }

    #[test]
    fn a_pack_that_claims_more_than_it_is_refuses_before_anything_is_written() {
        let dir = TempDir::new();
        let good = forged(&dir.0, &["a.wav", "b.wav"]);
        let bytes = fs::read(&good).unwrap();
        let location = dir.0.join("Songs");
        fs::create_dir_all(&location).unwrap();
        let try_it = |name: &str, bytes: &[u8]| {
            let path = dir.0.join(format!("{name}.wrenpack"));
            fs::write(&path, bytes).unwrap();
            let result = unpack(&path, &location, name, &mut no_progress());
            assert!(matches!(result, Err(PackError::Damaged(_) | PackError::Newer)), "{name}: {result:?}");
            assert!(fs::read_dir(&location).unwrap().next().is_none(), "{name}: something was made");
        };
        try_it("cut-short", &bytes[..bytes.len() - 5]);
        try_it("too-long", &[bytes.clone(), vec![0; 9]].concat());
        try_it("not-a-pack", b"just some text, long enough to have a header");
        try_it("empty", b"");
        let mut huge_manifest = bytes.clone();
        huge_manifest[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        try_it("huge-manifest", &huge_manifest);
        let mut newer = bytes.clone();
        newer[8..12].copy_from_slice(&99u32.to_le_bytes());
        try_it("newer", &newer);
        // Sizes that add up past what a number holds.
        let mut project = Project::default();
        let media = project.add_media(PathBuf::from("x.wav"), 1.0, 1, 48_000);
        let entry = |size| Entry { name: "x.wav".into(), recording: false, size, media: vec![media] };
        let manifest = serde_json::to_vec(&Manifest { name: "x".into(), project, files: vec![entry(u64::MAX - 3), entry(u64::MAX - 3)] }).unwrap();
        let mut lying = MAGIC.to_vec();
        lying.extend_from_slice(&VERSION.to_le_bytes());
        lying.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
        lying.extend_from_slice(&manifest);
        try_it("overflow", &lying);
    }

    #[test]
    fn a_damaged_file_or_a_stop_half_way_takes_back_what_was_made_and_never_what_was_there() {
        let dir = TempDir::new();
        let (project, _) = song(&dir.0);
        let target = dir.0.join("p.wrenpack");
        pack(&project, "p", &target, &mut no_progress()).unwrap();
        let location = dir.0.join("Songs");
        fs::create_dir_all(&location).unwrap();
        // Damaged in the last file.
        let mut bytes = fs::read(&target).unwrap();
        let at = bytes.len() - 100;
        bytes[at] ^= 0xff;
        let damaged = dir.0.join("damaged.wrenpack");
        fs::write(&damaged, &bytes).unwrap();
        assert!(matches!(unpack(&damaged, &location, "damaged", &mut no_progress()), Err(PackError::Damaged(_))));
        assert!(fs::read_dir(&location).unwrap().next().is_none(), "the folder is gone again");
        // Stopped once the first file is in.
        let mut stop = {
            let mut done = 0;
            move |more| {
                done += more;
                done < 3500
            }
        };
        assert!(matches!(unpack(&target, &location, "stopped", &mut stop), Err(PackError::Stopped)));
        assert!(fs::read_dir(&location).unwrap().next().is_none());
        // A folder that is there already is never used, nor anything in it.
        let busy = location.join("busy");
        write(&busy.join("mine.wav"), b"mine");
        assert!(matches!(unpack(&target, &location, "busy", &mut no_progress()), Err(PackError::Refused(_))));
        assert_eq!(fs::read(busy.join("mine.wav")).unwrap(), b"mine");
        // A name that is not one.
        for name in ["", "..", "a/b", "CON", "x:y"] {
            assert!(matches!(unpack(&target, &location, name, &mut no_progress()), Err(PackError::Refused(_))), "{name}");
        }
    }

    #[test]
    fn the_audio_a_pack_writes_is_never_more_than_the_pack_is() {
        let dir = TempDir::new();
        let (project, _) = song(&dir.0);
        let target = dir.0.join("p.wrenpack");
        pack(&project, "p", &target, &mut no_progress()).unwrap();
        let location = dir.0.join("Songs");
        fs::create_dir_all(&location).unwrap();
        let done = unpack(&target, &location, "p", &mut no_progress()).unwrap();
        let saves = done.root.join(SAVES_FOLDER);
        let written: u64 =
            everything_under(&done.root).iter().filter(|p| p.is_file() && !p.starts_with(&saves)).map(|p| fs::metadata(p).unwrap().len()).sum();
        assert!(written <= fs::metadata(&target).unwrap().len(), "{written}");
    }
}

#[cfg(test)]
mod practice_tests {
    use super::*;
    use crate::persist::tests::TempDir;

    #[test]
    fn the_song_on_the_practice_screen_is_packed_even_when_no_item_plays_it() {
        let dir = TempDir::new();
        let song = dir.0.join("Imported audio").join("song.wav");
        fs::create_dir_all(song.parent().unwrap()).unwrap();
        fs::write(&song, vec![9u8; 5000]).unwrap();
        let mut project = Project::default();
        project.add_track("");
        let media = project.add_media(song, 200.0, 2, 44_100);
        assert!(project.open_song(media));
        for track in &mut project.tracks {
            track.clips.clear();
        }
        let target = dir.0.join("p.wrenpack");
        assert_eq!(pack(&project, "p", &target, &mut |_| true).unwrap().files, 1);
        let location = dir.0.join("Out");
        fs::create_dir(&location).unwrap();
        let done = unpack(&target, &location, "p", &mut |_| true).unwrap();
        let back = persist::load(&done.file).unwrap();
        assert_eq!(fs::read(&back.song_media().unwrap().path).unwrap(), vec![9u8; 5000]);
    }
}
