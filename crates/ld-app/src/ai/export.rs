//! Making an audio file of a project. The work is done by another copy of
//! `wren-cli`: plugins have to be loaded on a program's first thread, and one
//! that crashes takes only that copy with it.

use super::catalog::Args;
use super::closed;
use super::{Answer, Assistant, Failure, clock, db, quietly, read, seconds, shown};
use crate::on_disk::OpenMark;
use ld_core::home::ProjectFolder;
use ld_core::{Project, persist};
use ld_engine::render::{RenderError, RenderOptions, prepare, stretching};
use ld_engine::{LoadedMedia, MediaLibrary};
use ld_media::{ExportFormat, ExportWriter, FileType, MP3_RATES, WavFormat};
use ld_vst::PluginHost;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Exports at work at the same time. Each uses all of the processor.
const MOST_AT_ONCE: usize = 2;
/// How long a copy that was told to stop may take over it.
const STOPPING: Duration = Duration::from_secs(5);

/// What an export is to be, as it is handed to the copy that makes it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Order {
    pub project: PathBuf,
    /// The name wanted. If it is taken by then, the next free one is used.
    pub file: PathBuf,
    /// `wav`, `flac` or `mp3`.
    pub kind: String,
    /// Bits, or for MP3 the bit rate.
    pub quality: u32,
    pub sample_rate: u32,
    pub start: f64,
    pub end: f64,
    pub tail: bool,
}

impl Order {
    fn format(&self) -> ExportFormat {
        match (self.kind.as_str(), self.quality) {
            ("mp3", kbps) => ExportFormat::Mp3 { kbps },
            ("flac", bits) => ExportFormat::Flac { bits: if bits == 16 { 16 } else { 24 } },
            (_, 16) => ExportFormat::Wav(WavFormat::Pcm16),
            (_, 32) => ExportFormat::Wav(WavFormat::Float32),
            _ => ExportFormat::Wav(WavFormat::Pcm24),
        }
    }
}

// ---- asking for one ------------------------------------------------------

fn file_type(name: &str) -> Option<FileType> {
    FileType::ALL.into_iter().find(|t| t.extension() == name)
}

/// The rate of the song, or of the first file, if an MP3 can have it.
fn usual_rate(project: &Project) -> u32 {
    let first = ld_core::files::used_media(project).into_iter().next();
    project.song_media().or(first).map(|m| m.sample_rate).filter(|r| MP3_RATES.contains(r)).unwrap_or(48_000)
}

fn order(assistant: &Assistant, args: &Args) -> Result<(Order, Vec<String>), Failure> {
    let bad = |message: String| Err(Failure::new("bad_value", message));
    let file = closed::project_file(args.text("project").unwrap_or_default())?;
    let (project, _) = closed::load(&file)?;

    let looped = args.text("range") == Some("loop");
    let (start, end) = match (looped, project.loop_region) {
        (true, Some(region)) => (region.start, region.end),
        (true, None) => return Err(Failure::new("nothing_to_export", "The project has no loop. Leave range out to export all of it.")),
        (false, _) => (0.0, project.content_end()),
    };
    if end <= start {
        return Err(Failure::new("nothing_to_export", "There is nothing on the timeline to export."));
    }
    let missing = read::missing_files(&file, &project);
    if !missing.is_empty() {
        let message = "Some of the project's audio is missing or on a network path, so it would be silent there. The user can point Wren at \
                       the files by opening the project.";
        return Err(Failure::new("missing_audio", message).with("files", missing));
    }

    let named = args.text("file").map(closed::local).transpose()?;
    let from_name = named.as_deref().and_then(FileType::from_path);
    if let (Some(path), None) = (&named, from_name) {
        return bad(format!("{} must end in .mp3, .wav or .flac.", path.display()));
    }
    let asked = args.text("type").and_then(file_type);
    if let (Some(asked), Some(from_name)) = (asked, from_name) {
        if asked != from_name {
            return bad(format!("The file's name ends in .{}, but type is {}.", from_name.extension(), asked.extension()));
        }
    }
    let kind = asked.or(from_name).unwrap_or(FileType::Mp3);
    let number = |name: &str| args.text(name).and_then(|t| t.parse::<u32>().ok());
    let quality = match kind {
        FileType::Mp3 if args.has("bits") => return bad("bits is not for mp3. Use kbps.".into()),
        FileType::Mp3 => number("kbps").unwrap_or(320),
        _ if args.has("kbps") => return bad("kbps is only for mp3. Use bits.".into()),
        FileType::Flac if number("bits") == Some(32) => return bad("flac has 16 or 24 bits.".into()),
        _ => number("bits").unwrap_or(24),
    };
    let sample_rate = args.whole("sample_rate").and_then(|r| u32::try_from(r).ok()).unwrap_or_else(|| usual_rate(&project));
    let target = match named {
        Some(path) if path.parent().is_some_and(Path::is_dir) => path,
        Some(path) => return Err(Failure::new("not_found", format!("There is no folder for {}.", path.display()))),
        None => {
            let name = closed::stem(&file) + if looped { " loop" } else { "" };
            ProjectFolder::of(&file).root().join(format!("{name}.{}", kind.extension()))
        }
    };
    let order = Order {
        project: file.clone(),
        file: target,
        kind: kind.extension().to_string(),
        quality,
        sample_rate,
        start,
        end,
        tail: args.flag("tail").unwrap_or(true),
    };
    if order.format().sample_rate_for(sample_rate) != sample_rate {
        return bad(format!("{} cannot be {sample_rate} Hz.", order.format().label()));
    }
    // A WAV file is at most 4 GB.
    if let Err(e) = order.format().check_length(sample_rate, end - start) {
        return Err(Failure::new("too_long", format!("{e}.")));
    }
    let mut warnings = Vec::new();
    if let (false, Some(song), Some(media)) = (looped, &project.song, project.song_media()) {
        if song.loops.get(song.current).is_some_and(|l| l.end - l.start < media.duration - 0.1) {
            warnings.push(
                "The timeline of a practice project holds only the song's chosen loop, not the whole song, so only that part is exported."
                    .to_string(),
            );
        }
    }
    if OpenMark::is_held(&file) {
        warnings.push("Wren has this project open. The export is of how it was last saved.".to_string());
    }
    if closed::has_recovery(&file, &assistant.places()) {
        warnings.push("Wren has unsaved work of this project from a crash, which is not in the export.".to_string());
    }
    Ok((order, warnings))
}

pub fn start(assistant: &mut Assistant, args: &Args) -> Answer {
    let (order, warnings) = order(assistant, args)?;
    let program = assistant.programs.join(super::cli_name());
    let mut answer = json!({
        "file": shown(&next_free(&order.file)),
        "format": order.format().label(),
        "sample_rate": order.sample_rate,
        "seconds": seconds(order.end - order.start),
    });
    answer["job"] = json!(assistant.jobs.start(&program, &order)?);
    if !warnings.is_empty() {
        answer["warnings"] = json!(warnings);
    }
    Ok(answer)
}

pub fn status(assistant: &mut Assistant, args: &Args) -> Answer {
    let wait = Duration::from_secs(args.whole("wait").unwrap_or(0).unsigned_abs());
    assistant.jobs.status(args.whole("job").unwrap_or_default(), wait)
}

pub fn cancel(assistant: &mut Assistant, args: &Args) -> Answer {
    assistant.jobs.cancel(args.whole("job").unwrap_or_default())
}

// ---- the copies at work --------------------------------------------------

#[derive(Clone, Debug)]
enum State {
    Running { percent: u32, doing: String },
    Done(Value),
    Failed(Value),
    Cancelled,
}

impl State {
    fn ended(&self) -> bool {
        !matches!(self, State::Running { .. })
    }

    fn to_json(&self, job: i64) -> Value {
        let (state, more) = match self {
            State::Running { percent, doing } => ("running", json!({ "percent": percent, "doing": doing })),
            State::Done(result) => ("done", result.clone()),
            State::Failed(why) => ("failed", why.clone()),
            State::Cancelled => ("cancelled", json!({})),
        };
        let mut all = json!({ "job": job, "state": state });
        if let (Some(all), Some(more)) = (all.as_object_mut(), more.as_object()) {
            all.extend(more.clone());
        }
        all
    }
}

/// What the thread listening to a copy and the program share.
#[derive(Default)]
struct Shared {
    state: Mutex<Option<State>>,
    changed: Condvar,
    /// The file being written now, to clear away if the copy is stopped short.
    writing: Mutex<Option<PathBuf>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn state(&self) -> State {
        lock(&self.state).clone().unwrap_or(State::Running { percent: 0, doing: "starting".into() })
    }

    /// Once a job has ended, it stays as it ended.
    fn set(&self, state: State) {
        let mut now = lock(&self.state);
        if !now.as_ref().is_some_and(State::ended) {
            *now = Some(state);
        }
        self.changed.notify_all();
    }

    fn wait(&self, longest: Duration) -> State {
        let until = Instant::now() + longest;
        let mut now = lock(&self.state);
        while !now.as_ref().is_some_and(State::ended) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            now = self.changed.wait_timeout(now, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        drop(now);
        self.state()
    }

    /// Takes in one line from the copy.
    fn hear(&self, line: &str) {
        let Ok(line) = serde_json::from_str::<Value>(line) else { return };
        if let Some(percent) = line.get("percent").and_then(Value::as_u64) {
            let doing = line["doing"].as_str().unwrap_or("mixing").to_string();
            self.set(State::Running { percent: percent.min(100) as u32, doing });
        } else if let Some(path) = line.get("writing").and_then(Value::as_str) {
            *lock(&self.writing) = Some(PathBuf::from(path));
        } else if let Some(result) = line.get("done") {
            *lock(&self.writing) = None;
            self.set(State::Done(result.clone()));
        } else if let Some(why) = line.get("failed") {
            *lock(&self.writing) = None;
            self.set(if why["error"] == CANCELLED { State::Cancelled } else { State::Failed(why.clone()) });
        }
    }
}

struct Job {
    child: Child,
    /// Closing it tells the copy to stop, as does the end of this program.
    order: Option<ChildStdin>,
    shared: Arc<Shared>,
}

impl Job {
    fn stop(&mut self) {
        self.order = None;
        let asked = Instant::now();
        while asked.elapsed() < STOPPING {
            if matches!(self.child.try_wait(), Ok(Some(_)) | Err(_)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(path) = lock(&self.shared.writing).take() {
            clear_away(&path);
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The exports started by this run of the program.
#[derive(Default)]
pub struct Jobs {
    jobs: BTreeMap<i64, Job>,
    last: i64,
}

impl Jobs {
    fn start(&mut self, program: &Path, order: &Order) -> Result<i64, Failure> {
        let working: Vec<i64> = self.jobs.iter().filter(|(_, j)| !j.shared.state().ended()).map(|(n, _)| *n).collect();
        if working.len() >= MOST_AT_ONCE {
            let message = "Two exports are being made already. Wait for one with export.status, or stop it with export.cancel.";
            return Err(Failure::new("busy", message).with("jobs", working));
        }
        let failed = |e: &dyn std::fmt::Display| Failure::new("write_failed", format!("The export could not be started: {e}"));
        let mut command = Command::new(program);
        let mut child = quietly(command.arg(JOB)).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| failed(&e))?;
        let mut stdin = child.stdin.take();
        let text = serde_json::to_string(order).map_err(|e| failed(&e))?;
        if let Some(stdin) = &mut stdin {
            writeln!(stdin, "{text}").and_then(|()| stdin.flush()).map_err(|e| failed(&e))?;
        }
        let shared = Arc::new(Shared::default());
        if let Some(output) = child.stdout.take() {
            let shared = shared.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    shared.hear(&line);
                }
                // It has gone. If it said nothing about how it ended, it crashed.
                let why = Failure::new("plugin_failed", "The export stopped without warning, most likely in one of the project's plugins.");
                shared.set(State::Failed(why.to_json()));
            });
        }
        self.last += 1;
        self.jobs.insert(self.last, Job { child, order: stdin, shared });
        Ok(self.last)
    }

    fn find(&mut self, job: i64) -> Result<&mut Job, Failure> {
        self.jobs.get_mut(&job).ok_or_else(|| Failure::new("not_found", format!("There is no export with number {job}.")))
    }

    /// How a job is doing, after waiting up to `wait` for it to end.
    pub fn status(&mut self, job: i64, wait: Duration) -> Answer {
        Ok(self.find(job)?.shared.wait(wait).to_json(job))
    }

    fn cancel(&mut self, job: i64) -> Answer {
        let found = self.find(job)?;
        found.stop();
        // Unless it had ended already, that is.
        found.shared.set(State::Cancelled);
        Ok(found.shared.state().to_json(job))
    }
}

// ---- the copy that does it -----------------------------------------------

/// `wren-cli export-job` does what the order on its input says.
pub const JOB: &str = "export-job";
const CANCELLED: &str = "cancelled";

/// Runs one export for the program that started this copy, telling it how it
/// goes a line at a time. Ends early if that program closes the input.
pub fn run_job(programs: &Path) -> i32 {
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line);
    let order: Order = match read.ok().and_then(|_| serde_json::from_str(&line).ok()) {
        Some(order) => order,
        None => return 2,
    };
    let stop = Arc::new(AtomicBool::new(false));
    let told = stop.clone();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        told.store(true, Ordering::Relaxed);
    });
    let say = |line: Value| {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}").and_then(|()| out.flush());
    };
    let mut last = (u32::MAX, "");
    let result = run(&order, crate::settings::Settings::plugin_cache(), programs, &mut |news| {
        match news {
            News::Doing(doing, share) => {
                let now = ((share.clamp(0.0, 1.0) * 100.0) as u32, doing);
                if now != last {
                    last = now;
                    say(json!({ "percent": now.0, "doing": doing }));
                }
            }
            News::Writing(path) => say(json!({ "writing": path.display().to_string() })),
        }
        !stop.load(Ordering::Relaxed)
    });
    match result {
        Ok(done) => say(json!({ "done": done })),
        Err(e) => say(json!({ "failed": e.to_json() })),
    }
    0
}

/// How an export is going.
pub enum News<'a> {
    Doing(&'static str, f32),
    Writing(&'a Path),
}

/// The answer for a file that could not be written, for this reason.
fn write_failure(why: &str) -> Failure {
    if why.contains("Media Foundation is not installed") {
        return Failure::new("no_mp3_encoder", format!("{why}. A wav file works."));
    }
    Failure::new("write_failed", format!("The file could not be written: {why}"))
}

fn clear_away(path: &Path) {
    let _ = fs::remove_file(path);
    let mut half = path.as_os_str().to_owned();
    half.push(".tmp");
    let _ = fs::remove_file(PathBuf::from(half));
}

fn next_free(wanted: &Path) -> PathBuf {
    let extension = wanted.extension().map_or_else(String::new, |e| e.to_string_lossy().into_owned());
    closed::free_file(wanted.parent().unwrap_or(Path::new("")), &closed::stem(wanted), &extension)
}

/// Makes the file of the first free name, so that no other export takes it
/// and nothing that is there is ever replaced.
fn claim(wanted: &Path) -> std::io::Result<PathBuf> {
    loop {
        let path = next_free(wanted);
        match File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

fn uses_plugins(project: &Project) -> bool {
    project.fx_slots().any(|f| !f.bypass && Project::is_plugin_kind(&f.kind))
}

/// Does the export here, on this thread. `tell` hears how it goes, and stops
/// it by returning false.
pub fn run(order: &Order, plugins: Option<PathBuf>, programs: &Path, tell: &mut dyn FnMut(News) -> bool) -> Answer {
    let cancelled = || Failure::new(CANCELLED, "The export was cancelled.");
    let (project, _) = closed::load(&order.project)?;
    let missing = read::missing_files(&order.project, &project);
    if !missing.is_empty() {
        return Err(Failure::new("missing_audio", "Some of the project's audio is missing.").with("files", missing));
    }
    let rate = order.sample_rate;
    let mut library = MediaLibrary::new(rate);
    let used = ld_core::files::used_media(&project);
    for (i, media) in used.iter().enumerate() {
        if !tell(News::Doing("loading", i as f32 / used.len() as f32)) {
            return Err(cancelled());
        }
        let loaded = LoadedMedia::load(&media.path, rate, media.mix_down)
            .map_err(|e| Failure::new("missing_audio", format!("{} could not be read: {e}.", media.path.display())))?;
        library.insert(media.path.clone(), loaded);
    }
    let waiting = stretching(&project, &library, order.start, order.end);
    let count = waiting.len() as f32;
    for (i, key) in waiting.into_iter().enumerate() {
        let Some(source) = library.get(&key.path) else { continue };
        let going = std::cell::RefCell::new(&mut *tell);
        let keep_going = || (going.borrow_mut())(News::Doing("changing the speed", i as f32 / count));
        match source.stretched(key.speed(), key.pitch(), key.part(), &keep_going) {
            Ok(Some(made)) => library.insert_stretched(key, made),
            Ok(None) => return Err(cancelled()),
            Err(e) => return Err(Failure::new("unreadable", format!("{} could not be slowed down or sped up: {e}.", key.path.display()))),
        }
    }

    let mut host = if uses_plugins(&project) { PluginHost::with_cache(plugins) } else { PluginHost::new(Default::default()) };
    // As in the editor, each plugin runs in a process of its own.
    let helper = programs.join(if cfg!(windows) { "wren.exe" } else { "wren" });
    if helper.is_file() {
        host.set_helper(helper);
    }
    let result = render(order, &project, &library, &mut host, tell);
    host.shutdown();
    result
}

fn render(order: &Order, project: &Project, library: &MediaLibrary, host: &mut PluginHost, tell: &mut dyn FnMut(News) -> bool) -> Answer {
    let options = RenderOptions { start: order.start, end: order.end, include_tail: order.tail, sample_rate: order.sample_rate };
    let format = order.format();
    let mut offline = host.offline();
    let prepared = prepare(project, library, options, &mut offline);
    let problems = offline.problems().join(" ");
    let explain = |e: RenderError| {
        let code = match e {
            RenderError::Cancelled => CANCELLED,
            RenderError::EmptyRange => "nothing_to_export",
            RenderError::TooLong => "too_long",
            RenderError::MissingPlugins(_) => "plugin_failed",
            RenderError::MissingMedia(_) | RenderError::Stretching | RenderError::UnreadableCopy => "missing_audio",
            RenderError::Sink(_) => "write_failed",
        };
        Failure::new(code, format!("The export did not work: {e}. {problems}").trim().to_string())
    };
    let prepared = prepared.map_err(explain)?;

    if persist::same_file(&order.project, &order.file) {
        return Err(Failure::new("path_refused", "An export cannot take the place of a project."));
    }
    let path = claim(&order.file).map_err(|e| write_failure(&e.to_string()))?;
    if !tell(News::Writing(&path)) {
        clear_away(&path);
        return Err(Failure::new(CANCELLED, "The export was cancelled."));
    }
    // The file is written as the song is mixed, and put in place when it is whole.
    let mut writer = match ExportWriter::create(&path, format, library.sample_rate(), order.sample_rate) {
        Ok(writer) => writer,
        Err(e) => {
            clear_away(&path);
            return Err(write_failure(&e.to_string()));
        }
    };
    let mixed = prepared.run_to(&mut |left, right| writer.push(left, right).map_err(|e| e.to_string()), |share| {
        tell(News::Doing("mixing", share))
    });
    let written = match mixed {
        Ok(_) => writer.finish(),
        Err(e) => {
            drop(writer);
            clear_away(&path);
            return Err(match e {
                RenderError::Sink(why) => write_failure(&why),
                e => explain(e),
            });
        }
    };
    let finished = match written {
        Ok(finished) => finished,
        Err(e) => {
            clear_away(&path);
            return Err(write_failure(&e.to_string()));
        }
    };
    if !tell(News::Doing("writing", 1.0)) {
        clear_away(&path);
        return Err(Failure::new(CANCELLED, "The export was cancelled."));
    }
    let length = finished.frames as f64 / f64::from(order.sample_rate);

    let peak = ld_dsp::util::gain_to_db(finished.peak);
    let mut done = json!({
        "file": shown(&path),
        "format": format.label(),
        "sample_rate": order.sample_rate,
        "seconds": seconds(length),
        "length": clock(length),
        "loudest_peak_dbfs": db(peak),
    });
    if finished.peak <= 0.0 {
        done["loudest_peak_dbfs"] = Value::Null;
        done["warnings"] = json!(["The file is silent. project.check says which tracks are not heard."]);
    } else if finished.peak > 1.0 && format.clips() {
        done["warnings"] = json!([format!("The mix is {peak:.1} dB too loud, so the loudest parts are cut off. Turn the master down by that much.")]);
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_followed_by_what_it_says_and_the_end_stays() {
        let shared = Shared::default();
        shared.hear("not for us");
        assert_eq!(shared.state().to_json(1)["percent"], 0);
        shared.hear(r#"{"percent": 40, "doing": "mixing"}"#);
        assert_eq!(shared.state().to_json(1), json!({ "job": 1, "state": "running", "percent": 40, "doing": "mixing" }));
        shared.hear(r#"{"done": {"file": "C:\\a.mp3"}}"#);
        shared.set(State::Cancelled);
        assert_eq!(shared.state().to_json(1), json!({ "job": 1, "state": "done", "file": "C:\\a.mp3" }));
    }
}
