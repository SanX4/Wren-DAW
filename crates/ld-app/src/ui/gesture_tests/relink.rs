//! Finding a renamed file by what is in it, and offering to copy a found file
//! into the project.

use super::*;

/// A second of audio of the one `level`, so that files of one level are the
/// same file, and others only look the same.
fn tone(path: &std::path::Path, level: f32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let samples = AudioData::new(vec![vec![level; RATE as usize]], RATE);
    ld_media::write_wav(path, &samples, ld_media::WavFormat::Pcm16).unwrap();
}

/// A saved song that plays `take.wav` from `old`, which is then taken away.
/// Gives the song's file.
fn song_that_lost_its_take(folder: &std::path::Path) -> PathBuf {
    let old = folder.join("old");
    tone(&old.join("take.wav"), 0.5);
    let mut project = Project::default();
    let track = project.add_track("");
    let media = project.add_media(old.join("take.wav"), 1.0, 1, RATE);
    project.add_audio_clip(track, media, 0.0);
    let file = ld_core::home::create(&folder.join("Song")).unwrap();
    ld_core::persist::save(&project, &file).unwrap();
    std::fs::remove_file(old.join("take.wav")).unwrap();
    file
}

#[test]
fn a_renamed_file_is_found_by_its_contents_and_not_mistaken_for_one_that_only_looks_the_same() {
    let folder = crate::recovery::tests::TempDir::new();
    let file = song_that_lost_its_take(&folder.0);
    let (mut h, ..) = Harness::new();
    h.app.load_project(&file);
    h.settle();

    let moved = folder.0.join("moved");
    // Same name, same length and format, other sound: a look-alike.
    tone(&moved.join("take.wav"), 0.25);
    tone(&moved.join("other").join("Guitar, final mix.wav"), 0.5);
    let (found, note) = h.app.relink_from_folder(&moved);
    assert_eq!((found, note), (1, None));
    assert_eq!(paths(&h), [moved.join("other").join("Guitar, final mix.wav")]);
}

#[test]
fn only_a_look_alike_is_not_taken() {
    let folder = crate::recovery::tests::TempDir::new();
    let file = song_that_lost_its_take(&folder.0);
    let (mut h, ..) = Harness::new();
    h.app.load_project(&file);
    h.settle();
    let moved = folder.0.join("moved");
    tone(&moved.join("renamed.wav"), 0.25);
    let (found, note) = h.app.relink_from_folder(&moved);
    assert_eq!(found, 0, "{note:?}");
    assert_eq!(paths(&h), [folder.0.join("old").join("take.wav")]);
}

#[test]
fn found_files_outside_the_project_are_offered_a_copy_and_it_is_made_only_when_asked() {
    let folder = crate::recovery::tests::TempDir::new();
    let file = song_that_lost_its_take(&folder.0);
    let (mut h, ..) = Harness::new();
    h.app.load_project(&file);
    h.settle();
    let found = folder.0.join("moved").join("take renamed.wav");
    tone(&found, 0.5);
    assert_eq!(h.app.relink_from_folder(&folder.0.join("moved")).0, 1);

    let offer = h.app.offer_copy_of_found();
    assert!(matches!(offer, Some(dialogs::Dialog::CopyFound(_))));
    assert!(h.app.offer_copy_of_found().is_none(), "asked once");
    assert!(!folder.0.join("Song").join("Imported audio").join("take renamed.wav").exists(), "nothing is copied by asking");
    h.app.dialog = offer;
    h.ctx.enable_accesskit();
    h.settle();
    let copy = h.widgets("Copy and save").pop().expect("the button that copies");
    h.click(copy);
    wait_until(&mut h, "copying", |h| h.app.dialog.is_none() && !h.app.session.is_dirty());
    let copied = folder.0.join("Song").join("Imported audio").join("take renamed.wav");
    assert!(copied.is_file());
    assert!(found.is_file(), "the file that was found is left where it was");
    assert_eq!(paths(&h), [copied]);
}

#[test]
fn a_found_file_that_is_in_the_project_already_is_not_offered_for_copying() {
    let folder = crate::recovery::tests::TempDir::new();
    let file = song_that_lost_its_take(&folder.0);
    let (mut h, ..) = Harness::new();
    h.app.load_project(&file);
    h.settle();
    let inside = folder.0.join("Song").join("Imported audio");
    tone(&inside.join("take renamed.wav"), 0.5);
    assert_eq!(h.app.relink_from_folder(&inside).0, 1);
    assert!(h.app.offer_copy_of_found().is_none());
}
