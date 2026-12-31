//! Requests that reach a project open in Wren's window. There is no window
//! code here: [`handle`] looks at what the window holds and says what to do,
//! and the window does it, as one undo step.
//!
//! What an assistant may do here is the list in [`permitted`] and nothing else.
//! It never records, arms a track, opens an input or touches a plugin: those
//! operations do not exist, and a request for any name outside the list is
//! refused. Names in the project are data, as everywhere.

use super::catalog::{self, Args, Tool};
use super::{Answer, Failure, Places, change, closed, read, shown};
use ld_core::Project;
use serde_json::{Map, Value, json};
use std::path::Path;

/// What the window holds.
pub struct Window<'a> {
    pub project: &'a Project,
    /// Where it is saved, if it has been.
    pub file: Option<&'a Path>,
    pub places: &'a Places,
    pub recording: bool,
    pub playing: bool,
    pub position: f64,
    pub unsaved: bool,
    /// The user let this assistant start playback.
    pub may_play: bool,
}

/// What the window is to do.
#[derive(Debug)]
pub enum Do {
    /// Only an answer.
    Reply(Answer),
    /// Put `project` in the window as one undo step named `label`, then answer.
    Replace { project: Project, label: String, answer: Value },
    Play { from: Option<f64>, answer: Value },
    Stop(Value),
    GoTo { at: f64, answer: Value },
}

/// A request as it comes in over the pipe.
pub struct Parsed {
    pub tool: Tool,
    pub request: Map<String, Value>,
    /// What the assistant calls itself. Shown to the user when it asks to connect: it is
    /// only a label, since anything can call itself anything.
    pub client: String,
}

const CLIENT_LETTERS: usize = 60;

pub fn parse(line: &str) -> Result<Parsed, Failure> {
    let bad = |why: &str| Failure::new("bad_value", why.to_string());
    let value: Value = serde_json::from_str(line).map_err(|_| bad("The request is not JSON."))?;
    let Some(all) = value.as_object() else { return Err(bad("The request must be a JSON object.")) };
    if let Some(key) = all.keys().find(|k| !["tool", "request", "client"].contains(&k.as_str())) {
        return Err(bad(&format!("There is no {key:?} in a request. It has tool, request and client.")));
    }
    let name = all.get("tool").and_then(Value::as_str).unwrap_or_default();
    let tool = Tool::ALL.into_iter().find(|t| t.name() == name).ok_or_else(|| bad("tool is not one of Wren's tools."))?;
    let Some(request) = all.get("request").and_then(Value::as_object) else { return Err(bad("request must be an object.")) };
    let client = all.get("client").and_then(Value::as_str).unwrap_or("An assistant").trim();
    let client = if client.is_empty() || client.chars().count() > CLIENT_LETTERS || client.contains(char::is_control) {
        "An assistant".to_string()
    } else {
        client.to_string()
    };
    Ok(Parsed { tool, request: request.clone(), client })
}

/// Whether an operation may be done in the open window. Everything else, including
/// all that records, arms, opens an input or uses a plugin, is refused.
pub fn permitted(tool: Tool, name: &str) -> bool {
    let Some(op) = catalog::find(name).filter(|o| o.tool == tool) else { return false };
    match tool {
        Tool::Help => true,
        Tool::Read => ["app.status", "project.read", "file.probe", "live.state"].contains(&name),
        // Wren's own Undo is the way back, so that it is the user's.
        Tool::Edit => !name.starts_with("history.") && op.name != "song.open",
        Tool::Play => ["live.play", "live.stop", "live.go_to"].contains(&name),
        Tool::Make => false,
    }
}

/// A short name for the project's state, which changes whenever it does.
pub fn revision(project: &Project) -> String {
    let bytes = serde_json::to_vec(project).unwrap_or_default();
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:016x}")
}

fn refuse(code: &'static str, message: &str) -> Do {
    Do::Reply(Err(Failure::new(code, message)))
}

pub fn handle(window: &Window, parsed: &Parsed) -> Do {
    if parsed.tool == Tool::Edit {
        return edit(window, &parsed.request);
    }
    let name = if parsed.tool == Tool::Help && !parsed.request.contains_key("do") {
        if parsed.request.contains_key("name") { "help.operation" } else { "help.guide" }
    } else {
        parsed.request.get("do").and_then(Value::as_str).unwrap_or_default()
    };
    if !permitted(parsed.tool, name) {
        return refuse("not_allowed", &format!("{name:?} is not something an assistant may do in an open window. wren_help lists what it may."));
    }
    let Some(op) = catalog::find(name) else { return refuse("bad_value", "There is no such operation.") };
    let args = match op.check(&parsed.request) {
        Ok(args) => args,
        Err(e) => return Do::Reply(Err(e)),
    };
    match name {
        "help.guide" | "help.operation" => {
            // The same words as when the project is closed.
            let mut closed = super::Assistant::with(Places::default, Default::default());
            Do::Reply(closed.run(Tool::Help, &Value::Object(parsed.request.clone()), true))
        }
        "app.status" => Do::Reply(Ok(status(window))),
        "live.state" => Do::Reply(Ok(state(window))),
        "project.read" => Do::Reply(read_open(window, &args)),
        "file.probe" => Do::Reply(super::read::probe(&args)),
        "live.stop" => Do::Stop(json!({ "playing": false })),
        "live.go_to" | "live.play" => {
            if window.recording {
                return refuse("busy", "Wren is recording. Nothing moves until the user stops.");
            }
            if name == "live.play" && !window.may_play {
                return refuse("not_allowed", "The user has not allowed playback. They can allow it when they connect an assistant, in Options > AI assistants.");
            }
            let at = match args.when("at") {
                Some(catalog::When::Seconds(s)) => Some(s),
                Some(catalog::When::Bar { bar, beat }) => {
                    Some((bar - 1.0) * window.project.bar_seconds() + (beat - 1.0) * window.project.beat_seconds())
                }
                None => None,
            };
            let from = match args.when("from") {
                Some(catalog::When::Seconds(s)) => Some(s),
                Some(catalog::When::Bar { bar, beat }) => {
                    Some((bar - 1.0) * window.project.bar_seconds() + (beat - 1.0) * window.project.beat_seconds())
                }
                None => None,
            };
            match name {
                "live.go_to" => Do::GoTo { at: at.unwrap_or_default(), answer: json!({ "at": read::place(window.project, at.unwrap_or_default()) }) },
                _ => Do::Play { from, answer: json!({ "playing": true }) },
            }
        }
        _ => refuse("not_allowed", "Not in an open window."),
    }
}

fn status(window: &Window) -> Value {
    json!({
        "wren": env!("CARGO_PKG_VERSION"),
        "window_open": true,
        "open_project": window.file.map(shown),
        "can": {
            "read_projects": true,
            "change_open_project": !window.recording,
            "play": window.may_play,
            "record": false,
            "use_plugins": false,
        },
        "note": "You are connected to the open window. Every list of changes is one undo step the user sees and can undo. \
                 Recording, arming, inputs and plugins are for the user.",
    })
}

fn state(window: &Window) -> Value {
    json!({
        "project": window.file.map(shown),
        "revision": revision(window.project),
        "playing": window.playing,
        "recording": window.recording,
        "position": read::place(window.project, window.position),
        "unsaved_changes": window.unsaved,
    })
}

/// The project in the window, which has to be the one asked about.
fn the_open_one(window: &Window, request: &Map<String, Value>) -> Result<(), Failure> {
    let asked = request.get("project").and_then(Value::as_str).unwrap_or_default();
    // A project that was never saved has no file to name: it is called "unsaved".
    if window.file.is_none() && (asked.is_empty() || asked == "unsaved") {
        return Ok(());
    }
    let asked = closed::local(asked)?;
    match window.file {
        Some(file) if std::path::absolute(file).ok().as_deref() == Some(asked.as_path()) => Ok(()),
        _ => Err(Failure::new("not_found", "That is not the project open in this window.")),
    }
}

fn read_open(window: &Window, args: &Args) -> Answer {
    let asked = args.text("project").unwrap_or_default();
    the_open_one(window, &Map::from_iter([("project".to_string(), json!(asked))]))?;
    Ok(read::parts(window.file.unwrap_or(Path::new("")), window.project, &revision(window.project), args))
}

fn edit(window: &Window, request: &Map<String, Value>) -> Do {
    if let Some(key) = request.keys().find(|k| !["project", "revision", "changes"].contains(&k.as_str())) {
        return refuse("bad_value", &format!("wren_edit has no input called {key:?}. It takes: project, revision, changes."));
    }
    let Some(changes) = request.get("changes").and_then(Value::as_array) else {
        return refuse("bad_value", "changes must be a list of changes.");
    };
    // Each change is on the list, or none is done.
    for change in changes {
        let name = change.get("do").and_then(Value::as_str).unwrap_or_default();
        if !permitted(Tool::Edit, name) {
            let why = if name.starts_with("history.") { "Wren's own Edit > Undo is the way back, and it is the user's." } else { "That is not something an assistant may do in an open window." };
            return refuse("not_allowed", &format!("{name:?}: {why} Nothing in the list was done."));
        }
    }
    if window.recording {
        return refuse("busy", "Wren is recording, so only reading works. Try again after the user stops.");
    }
    if let Err(e) = the_open_one(window, request) {
        return Do::Reply(Err(e));
    }
    let now = revision(window.project);
    match request.get("revision").and_then(Value::as_str) {
        Some(seen) if seen == now => {}
        Some(_) => {
            return Do::Reply(Err(Failure::new("project_changed", "The project is not as you read it: the user changed it. Read it again.")));
        }
        None => return refuse("bad_value", "wren_edit needs the revision that project.read gave, so that nothing is changed unseen."),
    }
    let file = window.file.unwrap_or(Path::new(""));
    match change::run_list(window.project, file, window.places, changes) {
        Ok((project, results, warnings)) => {
            let names: Vec<&str> = changes.iter().filter_map(|c| c.get("do").and_then(Value::as_str)).collect();
            let mut label = format!("AI: {}", names.join(", "));
            if label.chars().count() > 80 {
                label = format!("{}...", label.chars().take(77).collect::<String>());
            }
            let mut answer = json!({ "revision": revision(&project), "changed": true, "results": results });
            if !warnings.is_empty() {
                answer["warnings"] = json!(warnings);
            }
            Do::Replace { project, label, answer }
        }
        Err(e) => Do::Reply(Err(e)),
    }
}
