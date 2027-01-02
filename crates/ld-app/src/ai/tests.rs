//! The operations as an assistant uses them, on real project files.

use super::catalog::Tool;
use super::mcp::Server;
use super::*;
use crate::on_disk::OpenMark;
use crate::recovery::{Slot, tests::TempDir};
use ld_core::persist;
use std::fs;

/// A place of its own, as if it were the user's computer.
struct Room {
    dir: TempDir,
    assistant: Assistant,
}

impl Room {
    fn new() -> Self {
        let dir = TempDir::new();
        // A name as people have them, with spaces and letters beyond ASCII.
        let projects = dir.0.join("Müsik ga проект");
        fs::create_dir_all(&projects).unwrap();
        let places = Places { projects, recovery: Some(dir.0.join("recovery")), windows: Some(dir.0.join("open.lock")), ..Default::default() };
        fs::create_dir_all(dir.0.join("recovery")).unwrap();
        Room { assistant: Assistant::with(move || places.clone(), dir.0.join("programs")), dir }
    }

    fn projects(&self) -> PathBuf {
        self.assistant.places().projects
    }

    /// An audio file of `length` seconds of a quiet tone, outside any project.
    fn audio(&self, name: &str, length: f64, channels: u16) -> PathBuf {
        let path = self.dir.0.join(name);
        let spec = hound::WavSpec { channels, sample_rate: 44_100, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut file = hound::WavWriter::create(&path, spec).unwrap();
        for frame in 0..(length * 44_100.0) as usize {
            for _ in 0..channels {
                file.write_sample(((frame as f64 * 0.05).sin() * 8_000.0) as i16).unwrap();
            }
        }
        file.finalize().unwrap();
        path
    }

    fn ask(&mut self, tool: Tool, request: Value) -> Value {
        self.assistant.run(tool, &request, false).unwrap_or_else(|e| panic!("{request}: {e:?}"))
    }

    fn refused(&mut self, tool: Tool, request: Value) -> Failure {
        match self.assistant.run(tool, &request, false) {
            Ok(answer) => panic!("{request} was not refused: {answer}"),
            Err(e) => e,
        }
    }

    /// Makes an empty project, and gives its file and revision.
    fn project(&mut self, name: &str) -> (String, String) {
        let made = self.ask(Tool::Make, json!({ "do": "project.create", "name": name }));
        (text(&made["project"]), text(&made["revision"]))
    }

    fn edit(&mut self, at: &(String, String), changes: Value) -> Value {
        self.ask(Tool::Edit, json!({ "project": at.0, "revision": at.1, "changes": changes }))
    }

    fn edit_refused(&mut self, at: &(String, String), changes: Value) -> Failure {
        self.refused(Tool::Edit, json!({ "project": at.0, "revision": at.1, "changes": changes }))
    }

    fn read(&mut self, project: &str, part: &str) -> Value {
        self.ask(Tool::Read, json!({ "do": "project.read", "project": project, "parts": [part] }))[part].clone()
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_else(|| panic!("{value} is not text")).to_string()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        fs::read_dir(folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[test]
fn a_practice_song_is_made_in_one_list() {
    let mut room = Room::new();
    let song = room.audio("Señor solo песня.wav", 6.0, 2);
    let at = room.project("Practice – песня");
    let done = room.edit(
        &at,
        json!([
            { "do": "song.open", "file": song },
            { "do": "song.set_loop", "from": 1.5, "to": 4 },
            { "do": "song.rename_loop", "name": "Solo" },
            { "do": "song.set_speed", "percent": 70 },
        ]),
    );
    assert_eq!(done["changed"], true);
    assert_ne!(done["revision"], json!(at.1));
    assert!(done.get("backup").is_none(), "an empty project just made needs no backup: {done}");

    let song = room.read(&at.0, "song");
    assert_eq!(song["speed_percent"], 70);
    assert_eq!(song["loops"][0], json!({ "number": 1, "name": "Solo", "from": 1.5, "to": 4.0, "shown_as": "0:01.500 to 0:04.000", "chosen": true }));
    let copy = PathBuf::from(text(&song["file"]));
    assert!(copy.is_file() && copy.starts_with(room.projects()), "{}", copy.display());

    // What Wren itself reads is the same.
    let project = persist::load(Path::new(&at.0)).unwrap();
    assert_eq!(project.song.unwrap().loops[0].name, "Solo");
}

#[test]
fn a_list_is_all_or_nothing() {
    let mut room = Room::new();
    let song = room.audio("song.wav", 2.0, 2);
    let at = room.project("One");
    let before = fs::read(&at.0).unwrap();
    let e = room.edit_refused(
        &at,
        json!([{ "do": "song.open", "file": song }, { "do": "project.set_tempo", "bpm": 90 }, { "do": "song.set_loop", "from": 10, "to": 20 }]),
    );
    assert_eq!(e.code, "bad_value");
    assert_eq!(e.to_json()["change"], 3);
    assert!(e.message.contains("2.0 seconds long") && e.message.contains("Nothing in the list was done"), "{}", e.message);
    assert_eq!(fs::read(&at.0).unwrap(), before);
    let root = room.projects().join("One");
    assert!(names(&root.join("Imported audio")).is_empty(), "the copy it had made is gone");
    assert_eq!(names(&root.join("Saves")), ["One.wren"]);
    assert!(song.is_file(), "the user's own file stays");
}

#[test]
fn a_change_needs_the_project_as_it_was_read() {
    let mut room = Room::new();
    let at = room.project("One");
    // Something else changes the project after it was read.
    let mut project = persist::load(Path::new(&at.0)).unwrap();
    project.add_track("Bass");
    persist::save(&project, Path::new(&at.0)).unwrap();

    let e = room.edit_refused(&at, json!([{ "do": "project.set_tempo", "bpm": 90 }]));
    assert_eq!(e.code, "project_changed");
    let now = (at.0.clone(), text(&e.to_json()["revision"]));
    room.edit(&now, json!([{ "do": "project.set_tempo", "bpm": 90 }]));
    let project = persist::load(Path::new(&at.0)).unwrap();
    assert_eq!((project.tempo_bpm, project.tracks.len()), (90.0, 2));
}

#[test]
fn a_revision_is_asked_for_except_from_a_script() {
    let mut room = Room::new();
    let at = room.project("One");
    let request = json!({ "project": at.0, "changes": [{ "do": "project.set_tempo", "bpm": 90 }] });
    assert_eq!(room.refused(Tool::Edit, request.clone()).code, "bad_value");
    assert_eq!(room.assistant.run(Tool::Edit, &request, true).unwrap()["results"][0]["bpm"], 90.0);
}

#[test]
fn a_project_that_was_there_is_backed_up_once() {
    let mut room = Room::new();
    let (file, revision) = room.project("Old");
    // As another run of the program would meet it.
    room.assistant.closed = Default::default();
    let first = room.edit(&(file.clone(), revision.clone()), json!([{ "do": "project.set_tempo", "bpm": 90 }]));
    let backup = PathBuf::from(text(&first["backup"]));
    assert!(text(&first["backup"]).contains("Old before AI "), "{first}");
    assert_eq!(crate::on_disk::fingerprint(&backup), Some(revision), "it is the project as it was");
    let second = room.edit(&(file.clone(), text(&first["revision"])), json!([{ "do": "project.set_tempo", "bpm": 91 }]));
    assert!(second.get("backup").is_none());
    let versions = room.ask(Tool::Read, json!({ "do": "project.versions", "project": file }));
    assert_eq!(versions["versions"].as_array().unwrap().len(), 2);
}

#[test]
fn work_the_user_did_in_between_is_backed_up_too() {
    let mut room = Room::new();
    // Made here, so its first change needs no backup.
    let at = room.project("One");
    assert!(room.edit(&at, json!([{ "do": "project.set_tempo", "bpm": 90 }])).get("backup").is_none());
    let mut project = persist::load(Path::new(&at.0)).unwrap();
    project.add_track("The user's own");
    persist::save(&project, Path::new(&at.0)).unwrap();
    let now = text(&room.ask(Tool::Read, json!({ "do": "project.read", "project": at.0 }))["revision"]);
    let done = room.edit(&(at.0.clone(), now), json!([{ "do": "project.set_tempo", "bpm": 91 }]));
    let backup = persist::load(Path::new(&text(&done["backup"]))).unwrap();
    assert_eq!((backup.tempo_bpm, backup.tracks.len()), (90.0, 2));
}

#[test]
#[cfg(windows)]
fn a_project_that_cannot_be_written_stays_as_it_was() {
    let mut room = Room::new();
    let song = room.audio("song.wav", 1.0, 1);
    let at = room.project("One");
    room.assistant.closed = Default::default();
    let mut locked = fs::metadata(&at.0).unwrap().permissions();
    locked.set_readonly(true);
    fs::set_permissions(&at.0, locked.clone()).unwrap();
    let e = room.edit_refused(&at, json!([{ "do": "song.open", "file": song }]));
    #[expect(clippy::permissions_set_readonly_false, reason = "Windows only")]
    locked.set_readonly(false);
    let files = names(&room.projects().join("One").join("Saves"));
    let copies = names(&room.projects().join("One").join("Imported audio"));
    let revision = crate::on_disk::fingerprint(Path::new(&at.0));
    fs::set_permissions(&at.0, locked).unwrap();
    assert_eq!(e.code, "write_failed");
    assert_eq!((files, copies), (vec!["One.wren".to_string()], Vec::new()), "neither a backup nor a copy is left");
    assert_eq!(revision, Some(at.1));
}

#[test]
fn undo_goes_back_a_list_at_a_time_until_something_else_changes_it() {
    let mut room = Room::new();
    let (file, revision) = room.project("One");
    let one = room.edit(&(file.clone(), revision), json!([{ "do": "project.set_tempo", "bpm": 90 }, { "do": "marker.add", "at": 1 }]));
    let two = room.edit(&(file.clone(), text(&one["revision"])), json!([{ "do": "project.set_tempo", "bpm": 100 }]));
    let undone = room.edit(&(file.clone(), text(&two["revision"])), json!([{ "do": "history.undo", "steps": 5 }]));
    assert_eq!(undone["undone"], json!(["AI: project.set_tempo", "AI: project.set_tempo, marker.add"]));
    assert_eq!(room.read(&file, "summary")["tempo"], 120.0);
    let again = room.edit(&(file.clone(), text(&undone["revision"])), json!([{ "do": "history.redo" }]));
    assert_eq!(again["made_again"], json!(["AI: project.set_tempo, marker.add"]));
    assert_eq!(room.read(&file, "summary")["tempo"], 90.0);

    let at = (file.clone(), text(&again["revision"]));
    let mixed = room.edit_refused(&at, json!([{ "do": "history.undo" }, { "do": "project.set_tempo", "bpm": 99 }]));
    assert_eq!(mixed.code, "bad_value");

    let mut project = persist::load(Path::new(&file)).unwrap();
    project.add_track("The user's own");
    persist::save(&project, Path::new(&file)).unwrap();
    let now = text(&room.ask(Tool::Read, json!({ "do": "project.read", "project": file }))["revision"]);
    let e = room.edit_refused(&(file.clone(), now), json!([{ "do": "history.undo" }]));
    assert_eq!(e.code, "nothing_to_undo", "undoing would take the user's work with it");
    assert_eq!(room.read(&file, "tracks")[1]["name"], "The user's own");
}

#[test]
fn a_project_open_in_wren_is_read_but_not_changed() {
    let mut room = Room::new();
    let at = room.project("One");
    let mark = OpenMark::take(Path::new(&at.0)).unwrap().unwrap();
    let read = room.ask(Tool::Read, json!({ "do": "project.read", "project": at.0 }));
    assert!(text(&read["warnings"][0]).contains("open"));
    assert_eq!(room.edit_refused(&at, json!([{ "do": "project.set_tempo", "bpm": 90 }])).code, "project_open");
    assert_eq!(room.refused(Tool::Play, json!({ "do": "app.show_project", "project": at.0 })).code, "project_open");
    assert_eq!(room.ask(Tool::Read, json!({ "do": "app.status" }))["open_projects"], json!([at.0]));
    drop(mark);
    room.edit(&at, json!([{ "do": "project.set_tempo", "bpm": 90 }]));
    assert_eq!(names(&room.projects().join("One").join("Saves")), ["One.wren"], "no mark is left behind");
}

#[test]
fn unsaved_work_from_a_crash_is_the_users_to_decide() {
    let mut room = Room::new();
    let at = room.project("One");
    let mut slot = Slot::new(&room.dir.0.join("recovery"), None);
    slot.write(&persist::load(Path::new(&at.0)).unwrap(), Some(Path::new(&at.0)), &[]).unwrap();
    drop(slot);
    let kept = names(&room.dir.0.join("recovery"));
    assert_eq!(room.edit_refused(&at, json!([{ "do": "project.set_tempo", "bpm": 90 }])).code, "has_recovery");
    assert_eq!(names(&room.dir.0.join("recovery")), kept, "it is only looked at");
}

#[test]
fn only_projects_and_audio_on_this_computer_are_touched() {
    let mut room = Room::new();
    let mut read = |path: &str| room.refused(Tool::Read, json!({ "do": "project.read", "project": path })).code;
    assert_eq!(read(r"\\server\share\song.wren"), "path_refused");
    assert_eq!(read(r"\\?\UNC\server\share\song.wren"), "path_refused");
    assert_eq!(read("//server/share/song.wren"), "path_refused");
    assert_eq!(read(r"C:\Windows\win.ini"), "path_refused");
    assert_eq!(read(r"C:\songs\a.txt:b.wren"), "path_refused");
    assert_eq!(read("song.wren"), "bad_value");
    assert_eq!(read(r"C:\nowhere\song.wren"), "not_found");
    let secret = room.dir.0.join("notes.txt");
    fs::write(&secret, "private").unwrap();
    assert_eq!(room.refused(Tool::Read, json!({ "do": "file.probe", "file": secret })).code, "path_refused");
}

#[test]
fn a_song_with_more_channels_or_that_is_not_one_is_explained() {
    let mut room = Room::new();
    let at = room.project("One");
    let short = room.audio("short.wav", 0.05, 1);
    assert_eq!(room.edit_refused(&at, json!([{ "do": "song.open", "file": short }])).code, "too_short");
    let broken = room.dir.0.join("broken.wav");
    fs::write(&broken, "not audio").unwrap();
    assert_eq!(room.edit_refused(&at, json!([{ "do": "song.open", "file": broken }])).code, "unreadable");
    assert_eq!(room.edit_refused(&at, json!([{ "do": "song.set_speed", "percent": 70 }])).code, "no_song");

    let four = room.audio("four.wav", 1.0, 4);
    assert_eq!(room.ask(Tool::Read, json!({ "do": "file.probe", "file": four }))["channels"], 4);
    let done = room.edit(&at, json!([{ "do": "song.open", "file": four }]));
    assert!(text(&done["warnings"][0]).contains("4 channels"));
    let done = room.edit(&(at.0.clone(), text(&done["revision"])), json!([{ "do": "song.open", "file": four, "channels": "mix" }]));
    assert!(done.get("warnings").is_none_or(|w| !w.to_string().contains("channels")), "{done}");
    assert!(persist::load(Path::new(&at.0)).unwrap().song_media().unwrap().mix_down);
}

#[test]
fn loops_are_counted_from_one() {
    let mut room = Room::new();
    let song = room.audio("song.wav", 5.0, 1);
    let (file, revision) = room.project("One");
    let done = room.edit(
        &(file.clone(), revision),
        json!([
            { "do": "song.open", "file": song },
            { "do": "song.add_loop", "name": "Verse", "from": 0, "to": 1 },
            { "do": "song.add_loop", "name": "Chorus", "from": 2, "to": 3, "as": "chorus" },
            { "do": "song.choose_loop", "number": 1 },
            { "do": "song.rename_loop", "number": "$chorus", "name": "$chorus" },
            { "do": "song.remove_loop", "number": 2 },
        ]),
    );
    assert_eq!(done["results"][2]["loop"]["number"], 3);
    let loops = room.read(&file, "song")["loops"].clone();
    assert_eq!(loops.as_array().unwrap().len(), 2);
    assert_eq!((&loops[1]["name"], &loops[0]["chosen"]), (&json!("$chorus"), &json!(true)), "a name is taken as it is: {loops}");
    let at = (file, text(&done["revision"]));
    assert_eq!(room.edit_refused(&at, json!([{ "do": "song.choose_loop", "number": 3 }])).code, "not_found");
    let last = room.edit_refused(&at, json!([{ "do": "song.remove_loop", "number": 1 }, { "do": "song.remove_loop", "number": 1 }]));
    assert_eq!((last.code, &last.to_json()["change"]), ("last_loop", &json!(2)));
    let e = room.edit_refused(&at, json!([{ "do": "song.choose_loop", "number": "$verse" }]));
    assert!(e.message.contains("$verse"));
}

#[test]
fn the_trainer_keeps_what_is_not_said() {
    let mut room = Room::new();
    let song = room.audio("song.wav", 2.0, 1);
    let at = room.project("One");
    let done = room.edit(&at, json!([{ "do": "song.open", "file": song }, { "do": "song.set_trainer", "on": true, "to": 80, "step": 10 }]));
    let trainer = &done["results"][1]["trainer"];
    assert_eq!(trainer["speeds"], json!([60, 70, 80]));
    assert_eq!(trainer["every"], 2);
}

#[test]
fn places_can_be_given_in_bars() {
    let mut room = Room::new();
    let at = room.project("One");
    let done = room.edit(
        &at,
        json!([
            { "do": "project.set_time_signature", "beats": 3, "unit": 4 },
            { "do": "marker.add", "at": { "bar": 3, "beat": 2 }, "name": "Chorus" },
            { "do": "loop.set", "from": { "bar": 1 }, "to": { "bar": 3 } },
        ]),
    );
    assert_eq!(done["results"][1]["at"], json!({ "seconds": 3.5, "bar_beat": "3.2.00" }));
    assert_eq!(room.read(&at.0, "summary")["loop"], json!({ "from": 0.0, "to": 3.0, "on": true }));
    let at = (at.0, text(&done["revision"]));
    assert_eq!(room.edit_refused(&at, json!([{ "do": "marker.add", "at": { "bar": 1, "beat": 4 } }])).code, "bad_value");
    assert_eq!(room.edit_refused(&at, json!([{ "do": "loop.set", "from": 4, "to": 2 }])).code, "bad_value");
}

#[test]
fn bars_count_through_tempo_changes() {
    let mut room = Room::new();
    let at = room.project("One");
    let done = room.edit(
        &at,
        json!([
            { "do": "project.set_tempo", "bpm": 60, "from": { "bar": 3 } },
            { "do": "marker.add", "at": { "bar": 4 }, "name": "Slow" },
        ]),
    );
    // Two bars at 120 BPM are 4 s, and a bar at 60 another 4.
    assert_eq!(done["results"][1]["at"], json!({ "seconds": 8.0, "bar_beat": "4.1.00" }));
    let summary = room.read(&at.0, "summary");
    assert_eq!(summary["tempo"], 120.0);
    assert_eq!(summary["tempo_changes"], json!([{ "at": { "seconds": 4.0, "bar_beat": "3.1.00" }, "bpm": 60.0, "gradual": false }]));
    let at = (at.0, text(&done["revision"]));
    let done = room.edit(&at, json!([{ "do": "project.set_tempo", "bpm": 100 }]));
    assert_eq!(done["results"][0]["bpm"], 100.0, "without a place, the tempo at the start");
    let project = persist::load(Path::new(&at.0)).unwrap();
    assert_eq!((project.tempo_bpm, project.tempo_changes.len()), (100.0, 1));
}

#[test]
fn the_time_signature_changes_from_a_bar_and_the_tempo_gradually() {
    let mut room = Room::new();
    let at = room.project("One");
    let done = room.edit(
        &at,
        json!([
            { "do": "project.set_time_signature", "beats": 3, "unit": 4, "from": { "bar": 3 } },
            { "do": "marker.add", "at": { "bar": 4 }, "name": "Waltz" },
            { "do": "project.set_tempo", "bpm": 60, "from": { "bar": 3 }, "gradual": true },
        ]),
    );
    // Two bars of four at 120 BPM and one of three.
    assert_eq!(done["results"][0]["from_bar"], 3);
    assert_eq!(done["results"][1]["at"], json!({ "seconds": 5.5, "bar_beat": "4.1.00" }));
    let summary = room.read(&at.0, "summary");
    assert_eq!(summary["time_signature"], "4/4");
    assert_eq!(summary["time_signature_changes"], json!([{ "bar": 3, "time_signature": "3/4" }]));
    assert_eq!(summary["tempo_changes"][0]["gradual"], true);
    let at = (at.0, text(&done["revision"]));
    let e = room.edit_refused(&at, json!([{ "do": "marker.add", "at": { "bar": 3, "beat": 4 } }]));
    assert_eq!(e.code, "bad_value", "a bar of three has no fourth beat");
    assert_eq!(room.edit_refused(&at, json!([{ "do": "project.remove_time_signature_change", "at": 0 }])).code, "not_found");
    room.edit(&at, json!([{ "do": "project.remove_time_signature_change", "at": { "bar": 3 } }]));
    assert_eq!(room.read(&at.0, "summary")["time_signature_changes"], json!([]));
}

#[test]
fn projects_are_made_only_where_nothing_is() {
    let mut room = Room::new();
    room.project("Night drive");
    let e = room.refused(Tool::Make, json!({ "do": "project.create", "name": "night drive" }));
    assert_eq!(e.code, "name_taken");
    assert_eq!(e.to_json()["free_name"], "night drive 2");
    assert_eq!(room.refused(Tool::Make, json!({ "do": "project.create", "name": "a/b" })).code, "name_not_possible");
    assert_eq!(room.refused(Tool::Make, json!({ "do": "project.create", "name": "..\\up" })).code, "name_not_possible");
    let made = room.ask(Tool::Make, json!({ "do": "project.create", "name": "Slow", "tempo": 70, "beats": 6, "unit": 8 }));
    let summary = room.read(&text(&made["project"]), "summary");
    assert_eq!((&summary["tempo"], &summary["time_signature"]), (&json!(70.0), &json!("6/8")));
}

#[test]
fn projects_are_found_with_their_songs() {
    let mut room = Room::new();
    let song = room.audio("Little wing.wav", 1.0, 1);
    let at = room.project("One");
    room.project("Two");
    room.edit(&at, json!([{ "do": "song.open", "file": song }]));
    let list = room.ask(Tool::Read, json!({ "do": "project.list" }));
    assert_eq!(list["found"], 2);
    let one = list["projects"].as_array().unwrap().iter().find(|p| p["name"] == "One").unwrap();
    assert!(text(&one["song"]).starts_with("Little wing"), "{one}");
    assert_eq!(one["file"], json!(at.0));
    // A project's own folder is as good a place to look.
    for folder in [room.projects().join("One"), room.projects().join("One").join("Saves")] {
        let list = room.ask(Tool::Read, json!({ "do": "project.list", "folder": folder }));
        assert_eq!((&list["found"], &list["projects"][0]["file"]), (&json!(1), &json!(at.0)), "{}", folder.display());
    }
}

#[test]
fn trouble_is_found_before_an_export() {
    let mut room = Room::new();
    let song = room.audio("song.wav", 1.0, 1);
    let at = room.project("One");
    room.edit(&at, json!([{ "do": "song.open", "file": song }]));
    let clean = room.ask(Tool::Read, json!({ "do": "project.check", "project": at.0 }));
    assert_eq!((&clean["ready_to_export"], &clean["tracks_not_heard"]), (&json!(true), &json!([])), "{clean}");

    let mut project = persist::load(Path::new(&at.0)).unwrap();
    let track = project.song.as_ref().unwrap().track;
    let index = project.tracks.iter().position(|t| t.id == track).unwrap();
    project.tracks[index].mute = true;
    project.add_fx(Some(track), "vst3:0011", Default::default()).unwrap();
    project.tracks[index].fx[0].name = Some("Amp Room".into());
    let copy = project.media[0].path.clone();
    persist::save(&project, Path::new(&at.0)).unwrap();
    fs::remove_file(&copy).unwrap();

    let found = room.ask(Tool::Read, json!({ "do": "project.check", "project": at.0 }));
    assert_eq!(found["missing_files"], json!([copy]));
    assert_eq!(found["tracks_not_heard"][0]["why"], "it is muted");
    assert_eq!(found["ready_to_export"], false);
    assert_eq!(room.read(&at.0, "effects")["tracks"][0]["effects"][0]["name"], "Amp Room");
    let e = room.refused(Tool::Make, json!({ "do": "export.start", "project": at.0 }));
    assert_eq!((e.code, &e.to_json()["files"]), ("missing_audio", &json!([copy])));
}

#[test]
fn every_part_of_a_project_can_be_read() {
    let mut room = Room::new();
    let demo = crate::demo::create(&room.dir.0.join("demo")).unwrap();
    let all = room.ask(Tool::Read, json!({ "do": "project.read", "project": demo, "parts": catalog::PARTS }));
    for part in catalog::PARTS {
        assert!(all.get(part).is_some(), "{part}");
    }
    assert!(!all["items"].as_array().unwrap().is_empty() && !all["tracks"].as_array().unwrap().is_empty());
}

#[test]
fn an_export_is_made_beside_what_is_there() {
    let mut room = Room::new();
    let song = room.audio("song.wav", 2.0, 2);
    let at = room.project("One");
    room.edit(&at, json!([{ "do": "song.open", "file": song }, { "do": "song.set_loop", "from": 0.5, "to": 1.5 }, { "do": "song.set_speed", "percent": 50 }]));
    let file = room.dir.0.join("solo.wav");
    fs::write(&file, "the user's own").unwrap();
    let order = export::Order {
        project: at.0.clone().into(),
        file: file.clone(),
        kind: "wav".into(),
        quality: 16,
        sample_rate: 44_100,
        start: 0.0,
        end: 1.0,
        tail: false,
    };
    let mut heard = Vec::new();
    let done = export::run(&order, None, Path::new(""), &mut |news| {
        if let export::News::Doing(what, _) = news {
            heard.push(what);
        }
        true
    })
    .unwrap();
    assert_eq!(done["file"], json!(room.dir.0.join("solo 2.wav")));
    assert_eq!((&done["seconds"], &done["sample_rate"]), (&json!(1.0), &json!(44_100)));
    assert!(done["loudest_peak_dbfs"].as_f64().unwrap() < 0.0);
    assert_eq!(fs::read(&file).unwrap(), b"the user's own");
    assert!(heard.contains(&"changing the speed") && heard.contains(&"mixing"), "{heard:?}");

    // Stopped at any point, it leaves nothing.
    let before = names(&room.dir.0);
    for stop_at in ["loading", "changing the speed", "mixing", "writing"] {
        let e = export::run(&order, None, Path::new(""), &mut |news| !matches!(news, export::News::Doing(what, _) if what == stop_at)).unwrap_err();
        assert_eq!(e.code, "cancelled", "{stop_at}");
        assert_eq!(names(&room.dir.0), before, "{stop_at}");
    }
}

#[test]
fn an_export_is_asked_for_in_a_way_that_makes_sense() {
    let mut room = Room::new();
    let at = room.project("One");
    let mut refused = |more: Value| {
        let mut request = json!({ "do": "export.start", "project": at.0 });
        request.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        room.refused(Tool::Make, request)
    };
    assert_eq!(refused(json!({})).code, "nothing_to_export");
    let song = room.audio("song.wav", 1.0, 1);
    room.edit(&at, json!([{ "do": "song.open", "file": song }]));
    let folder = room.dir.0.clone();
    let mut refused = |more: Value| {
        let mut request = json!({ "do": "export.start", "project": at.0 });
        request.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        room.refused(Tool::Make, request)
    };
    assert_eq!(refused(json!({ "file": folder.join("a.ogg") })).code, "bad_value");
    assert_eq!(refused(json!({ "file": folder.join("a.wav"), "type": "mp3" })).code, "bad_value");
    assert_eq!(refused(json!({ "type": "flac", "bits": 32 })).code, "bad_value");
    assert_eq!(refused(json!({ "type": "mp3", "bits": 16 })).code, "bad_value");
    assert_eq!(refused(json!({ "type": "wav", "kbps": 320 })).code, "bad_value");
    assert_eq!(refused(json!({ "type": "mp3", "sample_rate": 96_000 })).code, "bad_value");
    assert_eq!(refused(json!({ "file": folder.join("no such folder").join("a.wav") })).code, "not_found");
    assert_eq!(refused(json!({ "file": r"\\server\share\a.wav" })).code, "path_refused");
}

// ---- MCP -----------------------------------------------------------------

/// Sends one message, and gives the answer.
fn send(server: &mut Server, message: Value) -> Option<Value> {
    server.line(&message.to_string()).map(|line| {
        assert!(!line.contains('\n'), "an answer is one line");
        serde_json::from_str(&line).unwrap()
    })
}

/// A request in the present protocol, which says all about itself.
fn present(method: &str, mut params: Value) -> Value {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params })
}

#[test]
fn an_older_client_begins_with_initialize() {
    let mut server = Server::new(Room::new().assistant);
    let hello = |version: &str| json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": version, "capabilities": {} } });
    let answer = send(&mut server, hello("2025-06-18")).unwrap();
    assert_eq!(answer["id"], 1);
    assert_eq!(answer["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(answer["result"]["serverInfo"]["name"], "wren");
    assert!(send(&mut server, json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
    assert_eq!(send(&mut server, json!({ "jsonrpc": "2.0", "id": "a", "method": "ping" })).unwrap(), json!({ "jsonrpc": "2.0", "id": "a", "result": {} }));

    let list = send(&mut server, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    assert!(list["result"].get("resultType").is_none(), "that is for the present protocol only");
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert!(tool["description"].as_str().unwrap().len() < 4_000);
    }
    let call = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "wren_read", "arguments": { "do": "app.status" } } });
    let answer = send(&mut server, call).unwrap();
    assert_eq!(answer["result"]["isError"], false);
    let status: Value = serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(status["wren"], env!("CARGO_PKG_VERSION"));

    assert_eq!(send(&mut server, hello("1999-01-01")).unwrap()["result"]["protocolVersion"], "2025-11-25", "the newest it knows");
}

#[test]
fn a_present_client_says_all_in_each_request() {
    let mut server = Server::new(Room::new().assistant);
    let found = send(&mut server, present("server/discover", json!({}))).unwrap();
    assert_eq!(found["result"]["supportedVersions"], json!(["2026-07-28"]));
    assert_eq!(found["result"]["resultType"], "complete");
    assert_eq!(found["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "wren");
    let list = send(&mut server, present("tools/list", json!({}))).unwrap();
    assert!(list["result"]["ttlMs"].is_u64() && list["result"]["cacheScope"] == "public");
    let guide = send(&mut server, present("tools/call", json!({ "name": "wren_help", "arguments": {} }))).unwrap();
    assert!(guide["result"]["content"][0]["text"].as_str().unwrap().contains("## Rules"), "the guide is given as text");
    assert_eq!(send(&mut server, present("ping", json!({}))).unwrap()["error"]["code"], -32_601);

    let mut other = present("tools/list", json!({}));
    other["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("2030-01-01");
    let refused = send(&mut server, other).unwrap();
    assert_eq!(refused["error"]["code"], -32_022);
    assert_eq!(refused["error"]["data"]["requested"], "2030-01-01");
    let bare = send(&mut server, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).unwrap();
    assert_eq!(bare["error"]["code"], -32_602);
}

#[test]
fn what_is_not_understood_is_answered_and_does_not_end_it() {
    let mut server = Server::new(Room::new().assistant);
    let code = |server: &mut Server, line: &str| {
        let answer: Value = serde_json::from_str(&server.line(line).unwrap()).unwrap();
        answer["error"]["code"].as_i64().unwrap()
    };
    assert_eq!(code(&mut server, "{ broken"), -32_700);
    assert_eq!(code(&mut server, "[]"), -32_600);
    assert_eq!(code(&mut server, r#"{"jsonrpc":"2.0","id":1}"#), -32_600);
    assert!(server.line("").is_none() && server.line(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#).is_none());
    assert_eq!(send(&mut server, present("tools/call", json!({ "name": "rm" }))).unwrap()["error"]["code"], -32_602);
    let wrong = send(&mut server, present("tools/call", json!({ "name": "wren_read", "arguments": { "do": "song.open" } }))).unwrap();
    assert_eq!(wrong["result"]["isError"], true);
    let text = wrong["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("wren_edit"), "it says where it belongs: {text}");
}

mod edits;

mod live;
