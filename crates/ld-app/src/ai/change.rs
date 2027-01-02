//! Making projects, and lists of changes to closed ones.

use super::catalog::{self, Args, Kind, Tool, When};
use super::closed::{self, Way};
use super::{Answer, Assistant, Failure, Places, clock, percent, read, seconds, shown, unknown};
use crate::on_disk::fingerprint;
use crate::session::Session;
use ld_core::home::{self, ProjectFolder};
use ld_core::song::{MAX_SONG_LOOPS, MIN_SONG_LOOP};
use ld_core::{Project, Region, SongTrainer, TimeSignature, files, persist};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Most changes in one list.
const MOST_CHANGES: usize = 500;

fn signature(beats: Option<i64>, unit: Option<&str>) -> TimeSignature {
    let usual = TimeSignature::default();
    TimeSignature {
        numerator: beats.and_then(|b| u32::try_from(b).ok()).unwrap_or(usual.numerator),
        denominator: unit.and_then(|u| u.parse().ok()).unwrap_or(usual.denominator),
    }
}

// ---- a new project -------------------------------------------------------

pub fn create(assistant: &mut Assistant, args: &Args) -> Answer {
    let name = args.text("name").unwrap_or_default();
    if let Some(problem) = home::name_problem(name) {
        return Err(Failure::new("name_not_possible", problem));
    }
    let place = match args.text("location") {
        Some(text) => {
            let place = closed::local(text)?;
            if !place.is_dir() {
                return Err(Failure::new("not_found", format!("There is no folder {}.", place.display())));
            }
            place
        }
        None => assistant.places().projects,
    };
    let root = place.join(name);
    if home::is_taken(&root) {
        let free = home::free_name(&place, name);
        let there = format!("There is something called {name:?} in {} already. Look at it with project.list first: it may be the one.", place.display());
        return Err(Failure::new("name_taken", there).with("free_name", free));
    }
    let failed = |e: &dyn std::fmt::Display| Failure::new("write_failed", format!("The project could not be made. Windows said: {e}"));
    let file = home::create(&root).map_err(|e| failed(&e))?;
    let mut project = Session::new().project;
    if let Some(tempo) = args.number("tempo") {
        project.set_tempo(tempo);
    }
    project.time_signature = signature(args.whole("beats"), args.text("unit"));
    if let Err(e) = persist::save(&project, &file) {
        home::remove_if_empty(&root);
        return Err(failed(&e));
    }
    let revision = fingerprint(&file).unwrap_or_default();
    assistant.closed.made(&file, &revision);
    Ok(json!({ "project": shown(&file), "folder": shown(&root), "revision": revision }))
}

// ---- a list of changes ---------------------------------------------------

/// What one list is working with.
pub(super) struct Work<'a> {
    pub(super) file: &'a Path,
    pub(super) places: &'a Places,
    /// Results that later changes can name, as `"$left"`.
    pub(super) names: HashMap<String, i64>,
    /// Files copied into the project, taken away again if the list fails.
    pub(super) brought: Vec<PathBuf>,
    pub(super) warnings: Vec<String>,
}

/// What a change gives back, and the number that `as` names.
pub(super) type Done = Result<(Value, Option<i64>), Failure>;

pub fn list(assistant: &mut Assistant, request: &Map<String, Value>, latest: bool) -> Answer {
    if let Some(key) = request.keys().find(|k| !["project", "revision", "changes"].contains(&k.as_str())) {
        let what = if key == "do" { "Put the change in the list \"changes\"." } else { "It takes: project, revision, changes." };
        return Err(Failure::new("bad_value", format!("wren_edit has no input called {key:?}. {what}")));
    }
    let file = closed::project_file(request.get("project").and_then(Value::as_str).unwrap_or_default())?;
    let revision = request.get("revision").and_then(Value::as_str);
    if revision.is_none() && !latest {
        return Err(Failure::new("bad_value", "wren_edit needs the revision that project.read gave, so that nothing is changed unseen."));
    }
    let changes = request.get("changes").and_then(Value::as_array).filter(|c| !c.is_empty() && c.len() <= MOST_CHANGES);
    let Some(changes) = changes else {
        return Err(Failure::new("bad_value", format!("changes must be a list of 1 to {MOST_CHANGES} changes, such as [{{\"do\": \"song.set_speed\", \"percent\": 70}}].")));
    };
    let places = assistant.places();
    let name_of = |c: &Value| c.get("do").and_then(Value::as_str).unwrap_or_default().to_string();
    if let Some(step) = changes.iter().find(|c| name_of(c).starts_with("history.")) {
        if changes.len() > 1 {
            return Err(Failure::new("bad_value", "history.undo and history.redo must be alone in their list."));
        }
        return travel(assistant, &file, revision, &places, step);
    }

    let mut work = Work { file: &file, places: &places, names: HashMap::new(), brought: Vec::new(), warnings: Vec::new() };
    let label = format!("AI: {}", changes.iter().map(name_of).collect::<Vec<_>>().join(", "));
    let saved = assistant.closed.edit(&file, revision, &places, &label, |project| {
        let mut results = Vec::new();
        for (index, change) in changes.iter().enumerate() {
            let result = one(project, change, &mut work).map_err(|mut e| {
                e.message = format!("{} Nothing in the list was done.", e.message);
                e.with("change", index + 1)
            })?;
            results.push(result);
        }
        Ok(results)
    });
    let saved = match saved {
        Ok(saved) => saved,
        Err(e) => {
            for copy in &work.brought {
                let _ = std::fs::remove_file(copy);
            }
            return Err(e);
        }
    };
    let mut answer = json!({
        "project": shown(&file),
        "revision": saved.revision,
        "changed": saved.changed,
        "results": saved.result,
    });
    if let Some(backup) = &saved.backup {
        answer["backup"] = shown(backup);
    }
    if !work.warnings.is_empty() {
        answer["warnings"] = json!(work.warnings);
    }
    Ok(answer)
}

fn travel(assistant: &mut Assistant, file: &Path, revision: Option<&str>, places: &Places, step: &Value) -> Answer {
    let request = step.as_object().cloned().unwrap_or_default();
    let name = request.get("do").and_then(Value::as_str).unwrap_or_default();
    let op = catalog::find(name).ok_or_else(|| unknown(Tool::Edit, name))?;
    let count = op.check(&request)?.whole("steps").unwrap_or(1) as usize;
    let way = if op.name == "history.undo" { Way::Back } else { Way::Forward };
    let saved = assistant.closed.travel(file, revision, places, way, count)?;
    let what = if way == Way::Back { "undone" } else { "made_again" };
    let mut answer = json!({ "project": shown(file), "revision": saved.revision, "changed": saved.changed });
    answer[what] = json!(saved.result);
    Ok(answer)
}

/// A list of changes made on a copy of a project that is open in a window.
/// Gives the copy, what each change gave, and the warnings. Nothing changes if
/// one fails.
pub(super) fn run_list(
    project: &Project,
    file: &Path,
    places: &Places,
    changes: &[Value],
) -> Result<(Project, Vec<Value>, Vec<String>), Failure> {
    if changes.is_empty() || changes.len() > MOST_CHANGES {
        return Err(Failure::new("bad_value", format!("changes must be a list of 1 to {MOST_CHANGES} changes.")));
    }
    let mut copy = project.clone();
    let mut work = Work { file, places, names: HashMap::new(), brought: Vec::new(), warnings: Vec::new() };
    let mut results = Vec::new();
    for (index, change) in changes.iter().enumerate() {
        let result = one(&mut copy, change, &mut work).map_err(|mut e| {
            e.message = format!("{} Nothing in the list was done.", e.message);
            e.with("change", index + 1)
        })?;
        results.push(result);
    }
    Ok((copy, results, work.warnings))
}

/// Makes one change, and gives what it made.
fn one(project: &mut Project, change: &Value, work: &mut Work) -> Result<Value, Failure> {
    let Some(mut change) = change.as_object().cloned() else {
        return Err(Failure::new("bad_value", "Each change must be an object, such as {\"do\": \"song.set_speed\", \"percent\": 70}."));
    };
    let name = change.get("do").and_then(Value::as_str).unwrap_or_default().to_string();
    let op = catalog::find(&name).filter(|o| o.tool == Tool::Edit).ok_or_else(|| unknown(Tool::Edit, &name))?;
    let called = match change.remove("as") {
        Some(Value::String(called)) if !called.is_empty() => Some(called.trim_start_matches('$').to_string()),
        Some(_) => return Err(Failure::new("bad_value", "\"as\" must be a name, such as \"left\".")),
        None => None,
    };
    for input in op.inputs.iter().filter(|i| !matches!(i.kind, Kind::Text(_) | Kind::Path)) {
        let Some(named) = change.get(input.name).and_then(Value::as_str).and_then(|t| t.strip_prefix('$')) else { continue };
        let Some(number) = work.names.get(named) else {
            return Err(Failure::new("bad_value", format!("Nothing earlier in the list is called \"${named}\".")));
        };
        change.insert(input.name.to_string(), json!(number));
    }
    let args = op.check(&change)?;
    let (mut result, made) = make(project, op.name, &args, work)?;
    if let Some(called) = called {
        let Some(made) = made else {
            return Err(Failure::new("bad_value", format!("{name} makes nothing that \"as\" could name.")));
        };
        work.names.insert(called, made);
    }
    result["do"] = json!(name);
    Ok(result)
}

fn make(project: &mut Project, name: &str, args: &Args, work: &mut Work) -> Done {
    match name {
        "project.set_tempo" => {
            let bpm = args.number("bpm").unwrap_or_default();
            let bpm = match time(project, args, "from")? {
                Some(from) => {
                    let quarters = project.tempo_map().quarters_at(from);
                    let index = project.put_tempo_change(quarters, bpm);
                    if let Some(index) = index {
                        project.set_tempo_gradual(index, args.flag("gradual").unwrap_or(false));
                    }
                    index.map_or(project.tempo_bpm, |i| project.tempo_changes[i].bpm)
                }
                None => {
                    project.set_tempo(bpm);
                    project.tempo_bpm
                }
            };
            warn_of_items(project, "The tempo", work);
            Ok((json!({ "bpm": bpm }), None))
        }
        "project.remove_tempo_change" => {
            let at = time(project, args, "at")?.unwrap_or_default();
            let quarters = project.tempo_map().quarters_at(at);
            let Some(index) = project.tempo_changes.iter().position(|c| (c.quarters - quarters).abs() < 1e-6) else {
                return Err(Failure::new("not_found", "There is no tempo change there. project.read's summary lists them.").with("input", "at"));
            };
            project.remove_tempo_change(index);
            Ok((json!({}), None))
        }
        "project.set_time_signature" => {
            let signature = signature(args.whole("beats"), args.text("unit"));
            let bar = time(project, args, "from")?.map_or(0, |from| bar_line(project, from));
            project.put_signature_change(bar, signature);
            Ok((json!({ "time_signature": read::signature(signature), "from_bar": bar + 1 }), None))
        }
        "project.remove_time_signature_change" => {
            let bar = bar_line(project, time(project, args, "at")?.unwrap_or_default());
            let Some(index) = project.signature_changes.iter().position(|c| c.bar == bar) else {
                let words = "There is no change of time signature there. project.read's summary lists them.";
                return Err(Failure::new("not_found", words).with("input", "at"));
            };
            project.remove_signature_change(index);
            Ok((json!({}), None))
        }
        "marker.add" => {
            let at = time(project, args, "at")?.unwrap_or_default();
            let name = args.text("name").map_or_else(|| (project.markers.len() + 1).to_string(), str::to_string);
            let id = project.add_marker(at, name).0;
            Ok((json!({ "marker": id, "at": read::place(project, at) }), i64::try_from(id).ok()))
        }
        "loop.set" => set_timeline_loop(project, args, work),
        "song.open" => open_song(project, args, work),
        _ => match super::edits::make(project, name, args, work) {
            Some(done) => done,
            None => change_song(project, name, args, work),
        },
    }
}

/// The number of the bar line nearest `seconds`, counted from 0.
fn bar_line(project: &Project, seconds: f64) -> u32 {
    project.bar_at(seconds).round().max(0.0) as u32
}

fn warn_of_items(project: &Project, what: &str, work: &mut Work) {
    if project.tracks.iter().any(|t| !t.clips.is_empty()) {
        work.warnings.push(format!("{what} does not move or stretch what is on the timeline already."));
    }
}

/// An input that is a place on the timeline, in seconds.
pub(super) fn time(project: &Project, args: &Args, name: &str) -> Result<Option<f64>, Failure> {
    match args.when(name) {
        None => Ok(None),
        Some(When::Seconds(at)) => Ok(Some(at)),
        Some(When::Bar { bar, beat }) => {
            let beats = project.signature_of_bar(bar - 1.0).beats_per_bar();
            if beat >= beats + 1.0 {
                return Err(Failure::new("bad_value", format!("{name}: a bar has {beats} beats here.")).with("input", name));
            }
            Ok(Some(project.bar_beat_to_seconds(bar, beat)))
        }
    }
}

fn set_timeline_loop(project: &mut Project, args: &Args, work: &mut Work) -> Done {
    match (time(project, args, "from")?, time(project, args, "to")?) {
        (Some(from), Some(to)) if to > from => project.loop_region = Some(Region::new(from, to)),
        (None, None) if args.has("on") => {}
        (Some(_), Some(_)) => return Err(Failure::new("bad_value", "loop.set: to must be later than from.")),
        _ => return Err(Failure::new("bad_value", "loop.set needs both from and to, or only on.")),
    }
    let on = args.flag("on").unwrap_or(true);
    if on && project.loop_region.is_none() {
        return Err(Failure::new("bad_value", "There is no loop to turn on yet. Give from and to."));
    }
    project.loop_enabled = on;
    if project.song.is_some() {
        work.warnings.push("This project has a practice song, which sets the timeline's loop itself. Use song.set_loop for the song.".into());
    }
    let ends = project.loop_region.map(|r| json!({ "from": read::place(project, r.start), "to": read::place(project, r.end) }));
    Ok((json!({ "on": on, "loop": ends }), None))
}

// ---- the practice song ---------------------------------------------------

fn no_song() -> Failure {
    Failure::new("no_song", "This project has no practice song. song.open gives it one.")
}

fn open_song(project: &mut Project, args: &Args, work: &mut Work) -> Done {
    let source = read::audio_file(args.text("file").unwrap_or_default())?;
    let mix = args.text("channels") == Some("mix");
    let read = read::read_audio(&source, mix)?;
    let duration = read.source_duration;
    if duration < MIN_SONG_LOOP {
        return Err(Failure::new("too_short", format!("The file is {duration:.2} seconds long. A song needs at least a tenth of a second.")));
    }
    if read.file_channels > 2 && !args.has("channels") {
        work.warnings.push(format!(
            "The file has {} channels. Only the first two play. \"channels\": \"mix\" would mix them all to stereo.",
            read.file_channels
        ));
    }
    let home = ProjectFolder::of(work.file);
    // The user can choose, in Wren, to leave imported files where they are.
    let file = if work.places.link_imports { source } else { bring_in(&source, &home, work)? };
    let other = project.song.as_ref().map(|s| (s.media, s.loops.len()));
    let media = project.add_media(file.clone(), duration, read.source_channels, read.source_rate);
    if args.has("channels") || read.file_channels > 2 {
        if let Some(m) = project.media.iter_mut().find(|m| m.id == media) {
            m.mix_down = mix;
        }
    }
    if !project.open_song(media) {
        return Err(Failure::new("unreadable", "The file could not be made the song."));
    }
    if let Some((_, loops)) = other.filter(|(old, _)| *old != media) {
        work.warnings.push(format!("The song that was here before is gone from the project, with its {loops} loop(s). Undo brings it back."));
    }
    let track = project.song.as_ref().map(|s| s.track.0).unwrap_or_default();
    let song = json!({
        "track": track,
        "name": project.song_media().map(|m| m.name.clone()),
        "file": shown(&file),
        "seconds": seconds(duration),
        "length": clock(duration),
    });
    Ok((song, i64::try_from(track).ok()))
}

/// Copies a file into the project's folder, and notes it if it was not there.
fn bring_in(source: &Path, home: &ProjectFolder, work: &mut Work) -> Result<PathBuf, Failure> {
    let folder = home.place_for(source);
    let listed = |folder: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(folder).map(|entries| entries.flatten().map(|e| e.path()).collect()).unwrap_or_default()
    };
    let before = listed(&folder);
    let copy = files::bring_in(source, home, &mut |_| true)
        .map_err(|e| Failure::new("write_failed", format!("The file could not be copied into the project: {e}")))?;
    if !home.holds(source) && !before.contains(&copy) {
        work.brought.push(copy.clone());
    }
    Ok(copy)
}

fn change_song(project: &mut Project, name: &str, args: &Args, work: &mut Work) -> Done {
    let (Some(song), Some(duration)) = (&project.song, project.song_media().map(|m| m.duration)) else { return Err(no_song()) };
    let (count, current) = (song.loops.len(), song.current);
    // Counted from 1 outside.
    let number = match args.whole("number") {
        Some(n) if n as usize > count => {
            return Err(Failure::new("not_found", format!("The song has {count} loop(s), so there is no number {n}.")));
        }
        Some(n) => n as usize - 1,
        None => current,
    };
    let result = |project: &Project, index: usize| Ok((json!({ "loop": read::song_loop(project, index) }), i64::try_from(index + 1).ok()));
    match name {
        "song.set_loop" => {
            check_ends(args, duration, work)?;
            project.set_song_range(args.number("from").unwrap_or_default(), args.number("to").unwrap_or_default());
            result(project, current)
        }
        "song.add_loop" => {
            check_ends(args, duration, work)?;
            if !project.add_song_loop() {
                return Err(Failure::new("too_many_loops", format!("A song keeps at most {MAX_SONG_LOOPS} loops. Remove one first.")));
            }
            project.set_song_range(args.number("from").unwrap_or_default(), args.number("to").unwrap_or_default());
            if let Some(name) = args.text("name") {
                project.rename_song_loop(count, name);
            }
            result(project, count)
        }
        "song.choose_loop" => {
            project.select_song_loop(number);
            result(project, number)
        }
        "song.rename_loop" => {
            project.rename_song_loop(number, args.text("name").unwrap_or_default());
            result(project, number)
        }
        "song.remove_loop" => {
            if count < 2 {
                return Err(Failure::new("last_loop", "The song keeps at least one loop. Change this one with song.set_loop instead."));
            }
            project.remove_song_loop(number);
            let now = project.song.as_ref().map_or(0, |s| s.current);
            Ok((json!({ "chosen_now": read::song_loop(project, now) }), None))
        }
        "song.set_speed" => {
            project.set_song_speed(args.number("percent").unwrap_or(100.0) / 100.0);
            Ok((json!({ "speed_percent": project.song.as_ref().map(|s| percent(s.speed)) }), None))
        }
        "song.set_trainer" => {
            let was = project.song.as_ref().map(|s| s.trainer).unwrap_or_default();
            let share = |name: &str, usual: f64| args.number(name).map_or(usual, |v| v / 100.0);
            project.set_song_trainer(SongTrainer {
                enabled: args.flag("on").unwrap_or(was.enabled),
                from: share("from", was.from),
                to: share("to", was.to),
                step: share("step", was.step),
                every: args.whole("every").and_then(|v| u32::try_from(v).ok()).unwrap_or(was.every),
            });
            Ok((json!({ "trainer": read::trainer(project) }), None))
        }
        other => Err(unknown(Tool::Edit, other)),
    }
}

/// A loop has to be in the song, the right way round and long enough. Its end
/// may be a little past the song's, as a person would write it.
fn check_ends(args: &Args, duration: f64, work: &mut Work) -> Result<(), Failure> {
    let (from, to) = (args.number("from").unwrap_or_default(), args.number("to").unwrap_or_default());
    let long = format!("The song is {duration:.1} seconds long ({}).", clock(duration));
    if from >= duration || to > duration + 1.0 {
        return Err(Failure::new("bad_value", format!("{} to {} is not all inside the song. {long}", clock(from), clock(to))));
    }
    if to <= from {
        return Err(Failure::new("bad_value", "The loop must end after it starts."));
    }
    if to - from < MIN_SONG_LOOP || duration - from < MIN_SONG_LOOP {
        work.warnings.push("A loop is at least a tenth of a second long, so it was made longer.".into());
    }
    Ok(())
}
