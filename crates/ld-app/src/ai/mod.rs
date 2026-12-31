//! What an AI assistant, or a script, can do with Wren while the project is
//! closed. There is no window code here: `wren-cli mcp` and `wren-cli do` are
//! two thin ways into [`Assistant::run`]. See `docs/AI-DESIGN.md`.
//!
//! Names and marker texts in a project come from whoever made it. They are
//! handed on as data, and nothing here acts on them.

pub mod catalog;
mod change;
mod closed;
mod edits;
pub mod export;
mod help;
pub mod live;
pub mod mcp;
pub mod pipe;
mod read;

use crate::settings::{Settings, documents_dir, open_file, portable_root, recovery_dir};
use catalog::{Args, OPS, Op, Tool};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// Why something was not done. `code` is one of the names in
/// `docs/AI-OPERATIONS.md`; `message` is for the assistant to act on.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
    more: Map<String, Value>,
}

impl Failure {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Failure { code, message: message.into(), more: Map::new() }
    }

    /// A failure that came back from the window.
    fn from_json(code: &str, value: &Value) -> Self {
        let known = catalog::COMMON_ERRORS.iter().map(|(c, _)| *c).chain(OPS.iter().flat_map(|o| o.errors.iter().copied()));
        let code = known.into_iter().find(|c| *c == code).unwrap_or("bad_value");
        let message = value.get("message").and_then(Value::as_str).unwrap_or("The window refused.");
        let mut failure = Failure::new(code, message);
        if let Some(all) = value.as_object() {
            failure.more = all.iter().filter(|(k, _)| !["error", "message"].contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        }
        failure
    }

    /// Adds something the assistant can use, such as a name that is free.
    fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.more.insert(key.to_string(), value.into());
        self
    }

    pub fn to_json(&self) -> Value {
        let mut all = Map::new();
        all.insert("error".into(), self.code.into());
        all.insert("message".into(), self.message.clone().into());
        all.extend(self.more.clone());
        Value::Object(all)
    }
}

pub type Answer = Result<Value, Failure>;

/// Where Wren keeps things on this computer. Only ever read from here: a
/// program from a Windows app package may see its own copy of these folders.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// Where new projects go.
    pub projects: PathBuf,
    /// Copies of unsaved work, and the folder their paths start from in a
    /// portable copy.
    pub recovery: Option<PathBuf>,
    pub root: Option<PathBuf>,
    /// The file every open Wren window holds a lock on.
    pub windows: Option<PathBuf>,
    /// The list of scanned plugins.
    pub plugins: Option<PathBuf>,
    pub last_project: Option<PathBuf>,
    /// Projects the Songs menu knows.
    pub practice: Vec<PathBuf>,
    /// The user has chosen to leave imported audio where it is.
    pub link_imports: bool,
    /// The pipe of the open window, if the user has switched on assistants
    /// working there. Without it, nothing is ever sent to a window.
    pub link: Option<String>,
}

impl Places {
    pub fn on_this_computer() -> Self {
        let settings = Settings::load();
        Places {
            projects: settings.projects_dir.clone().filter(|f| f.is_dir()).unwrap_or_else(documents_dir),
            recovery: recovery_dir(),
            root: portable_root(),
            windows: open_file(),
            plugins: Settings::plugin_cache(),
            last_project: settings.last_project.clone(),
            practice: settings.practice_songs.iter().map(|s| s.project.clone()).collect(),
            link_imports: settings.link_imports,
            link: settings.ai_link.then(pipe::user_pipe).flatten(),
        }
    }
}

/// One assistant's visit: the undo steps it has made and the exports it has
/// started, for as long as the program runs.
pub struct Assistant {
    /// Asked for each time, as the user may change the settings meanwhile.
    places: Box<dyn Fn() -> Places + Send>,
    /// The folder with `wren.exe` and `wren-cli.exe`.
    programs: PathBuf,
    closed: closed::Closed,
    jobs: export::Jobs,
    /// What the assistant calls itself, which the window shows the user.
    client: String,
}

impl Assistant {
    pub fn new() -> Self {
        let here = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        Self::with(Places::on_this_computer, here.unwrap_or_default())
    }

    /// With the places given, for tests.
    pub fn with(places: impl Fn() -> Places + Send + 'static, programs: PathBuf) -> Self {
        Assistant { places: Box::new(places), programs, closed: Default::default(), jobs: Default::default(), client: "An assistant".into() }
    }

    /// Runs one request to `tool`. `latest` lets a list of changes leave its
    /// revision out, as a script that runs once has read nothing before.
    pub fn run(&mut self, tool: Tool, request: &Value, latest: bool) -> Answer {
        let Some(request) = request.as_object() else {
            return Err(Failure::new("bad_value", "The request must be a JSON object."));
        };
        if let Some(answer) = self.to_the_window(tool, request) {
            return answer;
        }
        if tool == Tool::Edit {
            return change::list(self, request, latest);
        }
        let (op, args) = request_for(tool, request)?;
        match op.name {
            "help.guide" => help::guide(&args),
            "help.operation" => help::operation(&args),
            "app.status" => Ok(read::status(self)),
            "project.list" => read::list(self, &args),
            "project.read" => read::project(self, &args),
            "project.check" => read::check(self, &args),
            "project.versions" => read::versions(&args),
            "file.probe" => read::probe(&args),
            "project.create" => change::create(self, &args),
            "export.start" => export::start(self, &args),
            "export.status" => export::status(self, &args),
            "export.cancel" => export::cancel(self, &args),
            "app.show_project" => self.show_project(&args),
            name if name.starts_with("live.") => Err(Failure::new(
                "needs_wren",
                "This works only in an open Wren window, and only if the user has switched on Options > AI assistants > Let assistants work in the open window.",
            )),
            other => Err(unknown(tool, other)),
        }
    }

    /// The tool `request` is for, by the operation it names.
    /// A request for a project that is open in a window, sent to that window if
    /// the user has let assistants work there. `None` if it is not for one, or
    /// no window answers: then it is dealt with as for a closed project.
    fn to_the_window(&self, tool: Tool, request: &Map<String, Value>) -> Option<Answer> {
        let pipe = self.places().link?;
        let name = request.get("do").and_then(Value::as_str).unwrap_or_default();
        let live = name.starts_with("live.");
        let project = request.get("project").and_then(Value::as_str).and_then(|p| closed::project_file(p).ok());
        let open = project.as_ref().is_some_and(|p| crate::on_disk::OpenMark::is_held(p));
        let for_the_window = live || (open && (tool == Tool::Edit || name == "project.read"));
        if !for_the_window {
            return None;
        }
        let sent = json!({ "tool": tool.name(), "request": request, "client": self.client }).to_string();
        let reply = pipe::call(&pipe, &sent).ok()?;
        let value: Value = serde_json::from_str(&reply).ok()?;
        Some(match value.get("error").and_then(Value::as_str) {
            Some(code) => Err(Failure::from_json(code, &value)),
            None => Ok(value),
        })
    }

    pub fn tool_of(request: &Value) -> Result<Tool, Failure> {
        if request.get("changes").is_some() {
            return Ok(Tool::Edit);
        }
        let name = request.get("do").and_then(Value::as_str).unwrap_or_default();
        match catalog::find(name) {
            Some(op) if op.tool == Tool::Edit => {
                Err(Failure::new("bad_value", format!("{name} changes a project, so it goes in a list of \"changes\".")))
            }
            Some(op) => Ok(op.tool),
            None => Err(Failure::new("bad_value", format!("There is no operation called {name:?}. wren-cli ops lists them."))),
        }
    }

    /// The name the assistant gives itself, to be shown to the user.
    pub fn call_itself(&mut self, name: &str) {
        let name = name.trim();
        if !name.is_empty() && name.chars().count() <= 60 && !name.contains(char::is_control) {
            self.client = name.to_string();
        }
    }

    pub fn jobs(&mut self) -> &mut export::Jobs {
        &mut self.jobs
    }

    fn places(&self) -> Places {
        (self.places)()
    }

    /// Opens Wren with a project. Wren is started by way of another copy of
    /// this program, so that closing the assistant does not close Wren too.
    fn show_project(&mut self, args: &Args) -> Answer {
        let file = closed::project_file(args.text("project").unwrap_or_default())?;
        if crate::on_disk::OpenMark::is_held(&file) {
            return Err(Failure::new("project_open", "Wren has this project open already. The user can switch to its window."));
        }
        let mut open = std::process::Command::new(self.programs.join(cli_name()));
        open.arg("open-wren").arg(&file);
        match quietly(&mut open).status() {
            Ok(done) if done.success() => Ok(json!({ "opened": file.display().to_string(), "note": "Wren takes a moment to appear." })),
            _ => Err(Failure::new("not_found", "Wren could not be started. Ask the user to open the project themselves.")
                .with("file", file.display().to_string())),
        }
    }
}

impl Default for Assistant {
    fn default() -> Self {
        Self::new()
    }
}

/// Without a console window, and with nothing of ours to write to.
fn quietly(command: &mut std::process::Command) -> &mut std::process::Command {
    use std::process::Stdio;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
}

fn cli_name() -> &'static str {
    if cfg!(windows) { "wren-cli.exe" } else { "wren-cli" }
}

/// `wren-cli open-wren <project>`: starts the editor beside `programs` on its
/// own feet and leaves.
pub fn open_wren(programs: &Path, project: &Path) -> std::io::Result<()> {
    let program = programs.join(if cfg!(windows) { "wren.exe" } else { "wren" });
    let start = |flags: u32| {
        let mut wren = std::process::Command::new(&program);
        quietly(&mut wren).arg(project).current_dir(programs);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            wren.creation_flags(flags);
        }
        #[cfg(not(windows))]
        let _ = flags;
        wren.spawn().map(drop)
    };
    // An assistant may keep what it starts in a job that ends with it. Some
    // jobs do not let go, and then this is the best there is.
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    start(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(0))
}

fn unknown(tool: Tool, name: &str) -> Failure {
    let names: Vec<&str> = OPS.iter().filter(|o| o.tool == tool).map(|o| o.name).collect();
    let elsewhere = catalog::find(name).map(|o| format!(" {name} belongs to {}.", o.tool.name())).unwrap_or_default();
    Failure::new("bad_value", format!("{} has no operation called {name:?}.{elsewhere} It has: {}.", tool.name(), names.join(", ")))
}

/// The operation a request names, and its checked inputs.
fn request_for(tool: Tool, request: &Map<String, Value>) -> Result<(&'static Op, Args), Failure> {
    let name = request.get("do").and_then(Value::as_str).unwrap_or_default();
    // The guide is what most ask for, so it may be asked for by its topic.
    let name = if tool == Tool::Help && name.is_empty() {
        if request.contains_key("name") { "help.operation" } else { "help.guide" }
    } else {
        name
    };
    let op = catalog::find(name).filter(|o| o.tool == tool).ok_or_else(|| unknown(tool, name))?;
    let args = op.check(request)?;
    Ok((op, args))
}

/// Seconds, rounded to what a person or a file can tell apart.
fn seconds(value: f64) -> Value {
    json!((value * 10_000.0).round() / 10_000.0)
}

fn db(value: f32) -> Value {
    json!((f64::from(value) * 100.0).round() / 100.0)
}

fn percent(share: f64) -> Value {
    let value = (share * 1000.0).round() / 10.0;
    if value.fract() == 0.0 { json!(value as i64) } else { json!(value) }
}

fn shown(path: &Path) -> Value {
    json!(path.display().to_string())
}

/// `m:ss.mmm`, as Wren shows a time.
fn clock(seconds: f64) -> String {
    ld_core::time::format_clock(seconds)
}

#[cfg(test)]
mod tests;
