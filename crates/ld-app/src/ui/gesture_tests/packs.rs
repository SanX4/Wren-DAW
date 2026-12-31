//! Packing a project into one file and opening one, giving an old project its
//! folders, and offering to save first.

use super::*;
use ld_core::home;

fn tone(path: &std::path::Path, level: f32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let samples = AudioData::new(vec![vec![level; RATE as usize]], RATE);
    ld_media::write_wav(path, &samples, ld_media::WavFormat::Pcm16).unwrap();
}

/// A saved song with a project folder of its own that plays a file imported
/// and one recorded. Gives its file.
fn song_with_folder(folder: &std::path::Path) -> PathBuf {
    let file = home::create(&folder.join("Night drive")).unwrap();
    let root = folder.join("Night drive");
    let (kick, take) = (root.join(home::IMPORTED_FOLDER).join("kick.wav"), root.join(home::RECORDINGS_FOLDER).join("take 1.wav"));
    tone(&kick, 0.5);
    tone(&take, 0.25);
    let mut project = Project::default();
    let track = project.add_track("");
    for (i, path) in [kick, take].into_iter().enumerate() {
        let media = project.add_media(path, 1.0, 1, RATE);
        project.add_audio_clip(track, media, i as f64 * 2.0);
    }
    ld_core::persist::save(&project, &file).unwrap();
    file
}

fn form_of(h: &mut Harness) -> super::super::new_project::Form {
    match h.app.dialog.take() {
        Some(dialogs::Dialog::NewProject(form)) => form,
        _ => panic!("the window that names the project"),
    }
}

#[test]
fn a_project_is_packed_and_the_pack_opens_into_a_folder_of_its_own() {
    let folder = crate::recovery::tests::TempDir::new();
    let file = song_with_folder(&folder.0);
    let (mut h, ..) = Harness::new();
    h.app.load_project(&file);
    h.settle();

    let pack = folder.0.join("Night drive.wrenpack");
    h.app.start_pack(pack.clone());
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Packing(_))));
    wait_until(&mut h, "packing", |h| h.app.dialog.is_none());
    assert!(pack.is_file());

    // Opening it asks where, and does not touch the open project.
    h.app.load_project(&pack);
    h.settle();
    let mut form = form_of(&mut h);
    let elsewhere = folder.0.join("Elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    form.location = elsewhere.clone();
    form.name = "Night drive again".to_string();
    h.app.dialog = h.app.make_project(form, &h.ctx.clone());
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Packing(_))));
    let opened = elsewhere.join("Night drive again").join("Saves").join("Night drive again.wren");
    wait_until(&mut h, "unpacking", |h| h.app.dialog.is_none() && h.app.session.path.as_deref() == Some(opened.as_path()));
    let root = elsewhere.join("Night drive again");
    assert_eq!(std::fs::read(&paths(&h)[0]).unwrap(), std::fs::read(folder.0.join("Night drive").join("Imported audio").join("kick.wav")).unwrap());
    assert!(paths(&h)[0].starts_with(root.join("Imported audio")));
    assert!(paths(&h)[1].starts_with(root.join("Recordings")));
    assert!(ld_core::files::missing(&h.app.session.project).is_empty());
    assert!(!h.app.session.is_dirty());
    assert!(file.is_file(), "the first project is as it was");
}

#[test]
fn a_pack_never_goes_into_a_folder_that_is_there() {
    let folder = crate::recovery::tests::TempDir::new();
    let file = song_with_folder(&folder.0);
    let (mut h, ..) = Harness::new();
    h.app.load_project(&file);
    h.settle();
    let pack = folder.0.join("p.wrenpack");
    h.app.start_pack(pack.clone());
    wait_until(&mut h, "packing", |h| h.app.dialog.is_none());

    h.app.load_project(&pack);
    let mut form = form_of(&mut h);
    let taken = folder.0.join("Taken");
    std::fs::create_dir_all(taken.join("mine")).unwrap();
    std::fs::write(taken.join("mine").join("keep.txt"), "mine").unwrap();
    form.location = folder.0.clone();
    form.name = "Taken".to_string();
    let again = h.app.make_project(form, &h.ctx.clone());
    assert!(matches!(again, Some(dialogs::Dialog::NewProject(_))), "the window stays, with the reason");
    assert_eq!(std::fs::read_to_string(taken.join("mine").join("keep.txt")).unwrap(), "mine");
    assert_eq!(std::fs::read_dir(&taken).unwrap().count(), 1);
}

#[test]
fn a_packs_file_name_always_ends_as_a_pack_so_it_cannot_be_written_over_audio() {
    let folder = crate::recovery::tests::TempDir::new();
    let file = song_with_folder(&folder.0);
    let (mut h, ..) = Harness::new();
    h.app.load_project(&file);
    h.settle();
    // Over a song's own audio: refused, and the audio is as it was.
    let audio = paths(&h)[0].clone();
    let before = std::fs::read(&audio).unwrap();
    h.app.start_pack(audio.clone());
    wait_until(&mut h, "packing", |h| h.app.dialog.is_none());
    assert_eq!(std::fs::read(&audio).unwrap(), before);
    let named = audio.with_extension("wav.wrenpack");
    assert!(named.is_file(), "a file that does not end as a pack does gets the ending");
}

#[test]
fn a_project_from_before_0_7_is_given_its_folders_by_copying() {
    let folder = crate::recovery::tests::TempDir::new();
    let old = folder.0.join("Old song");
    let file = old.join("song.wren");
    let audio = old.join("audio").join("loop.wav");
    tone(&audio, 0.5);
    let mut project = Project::default();
    let track = project.add_track("");
    let media = project.add_media(audio.clone(), 1.0, 1, RATE);
    project.add_audio_clip(track, media, 0.0);
    ld_core::persist::save(&project, &file).unwrap();
    let (before_project, before_audio) = (std::fs::read(&file).unwrap(), std::fs::read(&audio).unwrap());

    let (mut h, ..) = Harness::new();
    h.app.load_project(&file);
    h.settle();
    h.app.give_folders();
    let mut form = form_of(&mut h);
    form.location = folder.0.clone();
    form.name = "New song".to_string();
    h.app.dialog = h.app.make_project(form, &h.ctx.clone());
    let new_file = folder.0.join("New song").join("Saves").join("New song.wren");
    wait_until(&mut h, "copying", |h| h.app.dialog.is_none() && h.app.session.path.as_deref() == Some(new_file.as_path()));
    assert_eq!(paths(&h), [folder.0.join("New song").join("Imported audio").join("loop.wav")]);
    assert_eq!(std::fs::read(&paths(&h)[0]).unwrap(), before_audio);
    assert!(folder.0.join("New song").join("Recordings").is_dir());
    // Where it was, nothing is moved, changed or removed.
    assert_eq!(std::fs::read(&file).unwrap(), before_project);
    assert_eq!(std::fs::read(&audio).unwrap(), before_audio);
    // Asked again, a project that has them says so.
    h.app.give_folders();
    assert!(h.app.dialog.is_none());
}

#[test]
fn cleaning_up_and_renaming_offer_to_save_a_new_project_first() {
    let folder = crate::recovery::tests::TempDir::new();
    for what in ["clean up", "rename"] {
        let (mut h, ..) = Harness::new();
        h.app.session = Session::new();
        h.ctx.enable_accesskit();
        match what {
            "clean up" => h.app.show_clean_up(),
            _ => h.app.name_anew(),
        }
        h.settle();
        assert!(matches!(h.app.dialog, Some(dialogs::Dialog::SaveFirst(_))), "{what}");
        h.click(h.widgets("Save...").pop().expect("the button that saves"));
        let mut form = form_of(&mut h);
        form.location = folder.0.join(what);
        std::fs::create_dir_all(&form.location).unwrap();
        form.name = "Song".to_string();
        h.app.dialog = h.app.make_project(form, &h.ctx.clone());
        assert!(h.app.session.path.as_deref().is_some_and(|p| p.is_file()), "{what}: it is saved");
        match what {
            "clean up" => assert!(matches!(h.app.dialog, Some(dialogs::Dialog::CleanUp(_)))),
            _ => assert!(matches!(h.app.dialog, Some(dialogs::Dialog::NewProject(_))), "the rename window follows"),
        }
    }
}

#[test]
fn saving_after_the_folder_was_renamed_in_windows_says_so_and_makes_no_new_folder() {
    let folder = crate::recovery::tests::TempDir::new();
    let file = song_with_folder(&folder.0);
    let (mut h, ..) = Harness::new();
    h.app.load_project(&file);
    h.settle();
    let clip = h.app.session.project.tracks[0].clips[0].id;
    h.app.session.begin("Move clip");
    h.app.session.project.move_clip(clip, h.app.session.project.tracks[0].id, 3.0);

    // Somebody renames the folder in Windows, which is allowed while it is open.
    h.app.on_disk.let_go();
    let root = folder.0.join("Night drive");
    std::fs::rename(&root, folder.0.join("Day drive")).unwrap();

    assert!(!h.app.save());
    let (message, _, is_error) = h.app.status.clone().expect("it says why");
    assert!(is_error && message.contains("renamed or moved"), "{message}");
    assert!(!root.exists(), "no folder was made in its place");
    assert!(h.app.session.is_dirty(), "the work is still unsaved, and the recovery copy has it");
    assert!(folder.0.join("Day drive").join("Saves").join("Night drive.wren").is_file(), "what was saved is where it went");
}
