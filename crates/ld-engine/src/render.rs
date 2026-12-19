//! Offline rendering (export). It drives the same processor as live playback.

use crate::controller::{Controller, LiveOptions, engine};
use crate::external::{EffectProvider, NoPlugins};
use crate::library::{MediaLibrary, StretchKey};
use crate::processor::{MAX_BLOCK, Processor};
use ld_core::{Project, TrackId};
use ld_media::{AudioData, resample};
use std::collections::HashSet;
use std::fmt;

/// Longest effect tail that will be rendered.
const MAX_TAIL_SECONDS: f64 = 30.0;
/// The tail is cut where it falls below this level (about -90 dBFS).
const SILENCE: f32 = 3.2e-5;
/// Longest render accepted, to catch mistakes before memory runs out.
const MAX_RENDER_SECONDS: f64 = 3.0 * 60.0 * 60.0;

#[derive(Clone, Copy, Debug)]
pub struct RenderOptions {
    pub start: f64,
    pub end: f64,
    /// Let reverb and delay ring out after `end`.
    pub include_tail: bool,
    /// Rate of the result.
    pub sample_rate: u32,
}

#[derive(Debug)]
pub struct Rendered {
    /// Stereo float audio. It may exceed full scale.
    pub audio: AudioData,
    pub peak: f32,
    /// Tracks were rendered side by side, on this many threads at most. 1 if
    /// they were rendered one after another.
    pub threads: usize,
}

#[derive(Debug, PartialEq)]
pub enum RenderError {
    EmptyRange,
    TooLong,
    Cancelled,
    /// Rendering would silently leave out these files.
    MissingMedia(Vec<String>),
    /// Clips in the range are still being stretched.
    Stretching,
    /// Rendering would silently leave out these plugins.
    MissingPlugins(Vec<String>),
    /// The working copy of a long file could not be read.
    UnreadableCopy,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenderError::EmptyRange => write!(f, "there is nothing in the selected range"),
            RenderError::TooLong => write!(f, "the range is longer than three hours"),
            RenderError::Cancelled => write!(f, "render cancelled"),
            RenderError::MissingMedia(files) => write!(f, "missing audio: {}", files.join(", ")),
            RenderError::Stretching => write!(f, "some clips are still being stretched; try again in a moment"),
            RenderError::UnreadableCopy => write!(f, "a long file's working copy could not be read"),
            RenderError::MissingPlugins(names) => write!(
                f,
                "these plugins could not be loaded: {}. Bypass or remove them to render without them",
                names.join(", ")
            ),
        }
    }
}

impl std::error::Error for RenderError {}

/// How many threads an export may use: those the computer has, up to sixteen.
/// `WREN_EXPORT_THREADS` sets it by hand, and 1 renders on one thread.
fn default_threads() -> usize {
    let chosen = std::env::var("WREN_EXPORT_THREADS").ok().and_then(|v| v.trim().parse::<usize>().ok());
    chosen.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()).min(16)).max(1)
}

/// Files needed in the range that are not loaded.
fn missing_media(project: &Project, library: &MediaLibrary, start: f64, end: f64) -> Vec<String> {
    let mut missing: Vec<String> = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter(|c| c.start < end && c.end() > start)
        .filter_map(|c| project.media(c.source.media()?))
        .filter(|m| library.get(&m.path).is_none())
        .map(|m| m.path.display().to_string())
        .collect();
    missing.sort();
    missing.dedup();
    missing
}

/// Stretched copies needed in the range that are not made yet.
pub fn stretching(project: &Project, library: &MediaLibrary, start: f64, end: f64) -> Vec<StretchKey> {
    let mut waiting: Vec<StretchKey> = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter(|c| c.is_stretched() && c.start < end && c.end() > start)
        .filter_map(|c| Some(StretchKey::of(&project.media(c.source.media()?)?.path, c)))
        .filter(|key| !library.has_stretched(key))
        .collect();
    waiting.sort_by(|a, b| (&a.path, a.speed(), a.pitch()).partial_cmp(&(&b.path, b.speed(), b.pitch())).unwrap());
    waiting.dedup();
    waiting
}

/// Renders a range of the project. `progress` receives 0 to 1 and returns false
/// to cancel. A project with plugins needs [`prepare`] instead.
pub fn render(
    project: &Project,
    library: &MediaLibrary,
    options: RenderOptions,
    progress: impl FnMut(f32) -> bool,
) -> Result<Rendered, RenderError> {
    prepare(project, library, options, &mut NoPlugins)?.run(progress)
}

/// A render that is ready to run, with every effect created.
pub struct PreparedRender {
    processor: Processor,
    /// Kept so that the engine stays connected.
    _controller: Controller,
    /// Timeline samples of the range.
    first: i64,
    last: i64,
    tail: usize,
    engine_rate: u32,
    output_rate: u32,
}

/// The project as an export plays it: no loop or live monitoring, and only the
/// effects that are switched on and can be heard. Its plugin slots are the
/// ones an export loads, so they can be started ahead of [`prepare`].
pub fn export_project(project: &Project) -> Project {
    let mut project = project.clone();
    project.loop_enabled = false;
    let audible = project.audible_tracks();
    let keys: HashSet<TrackId> = project.fx_slots().filter_map(|f| f.sidechain).collect();
    for track in &mut project.tracks {
        // Live monitoring has no place in an export.
        track.monitor = false;
        // Effects that cannot be heard are not worth loading, unless the
        // track drives another effect.
        if !audible.contains(&track.id) && !keys.contains(&track.id) {
            track.fx.clear();
        }
        track.fx.retain(|f| !f.bypass);
    }
    project.master.fx.retain(|f| !f.bypass);
    project
}

/// Checks the range and creates the effects. Plugins are usually only safe to
/// create on the main thread; the result can then [`PreparedRender::run`] on
/// any thread.
pub fn prepare(
    project: &Project,
    library: &MediaLibrary,
    options: RenderOptions,
    plugins: &mut dyn EffectProvider,
) -> Result<PreparedRender, RenderError> {
    let rate = library.sample_rate();
    let start = options.start.max(0.0);
    let end = options.end;
    if !(end > start) {
        return Err(RenderError::EmptyRange);
    }
    if end - start > MAX_RENDER_SECONDS {
        return Err(RenderError::TooLong);
    }
    let missing = missing_media(project, library, start, end);
    if !missing.is_empty() {
        return Err(RenderError::MissingMedia(missing));
    }
    if !stretching(project, library, start, end).is_empty() {
        return Err(RenderError::Stretching);
    }

    let first = (start * f64::from(rate)).round() as i64;
    let last = (end * f64::from(rate)).round() as i64;
    if last <= first {
        return Err(RenderError::EmptyRange);
    }

    let project = export_project(project);

    let (mut controller, mut processor) = engine(rate);
    controller.render_offline();
    let sent = controller.update_with_plugins(&project, library, LiveOptions::default(), plugins);
    debug_assert!(sent, "a new engine has an empty queue");
    if !controller.unavailable_plugins().is_empty() {
        return Err(RenderError::MissingPlugins(controller.unavailable_plugins().to_vec()));
    }
    processor.start_offline(first);
    let tail = if options.include_tail {
        (processor.graph().tail_seconds().min(MAX_TAIL_SECONDS) * f64::from(rate)).ceil() as usize
    } else {
        0
    };
    // Nothing after the range may be heard, only what effects still hold.
    processor.limit_clips_to(last);

    Ok(PreparedRender {
        processor,
        _controller: controller,
        first,
        last,
        tail,
        engine_rate: rate,
        output_rate: options.sample_rate,
    })
}

impl PreparedRender {
    /// `progress` receives 0 to 1 and returns false to cancel. Tracks that do
    /// not hear each other are rendered side by side, on as many threads as
    /// the computer has. The result is the same as with one.
    pub fn run(self, progress: impl FnMut(f32) -> bool) -> Result<Rendered, RenderError> {
        self.run_with_threads(default_threads(), progress)
    }

    /// As [`PreparedRender::run`], on at most `threads` threads.
    pub fn run_with_threads(mut self, threads: usize, mut progress: impl FnMut(f32) -> bool) -> Result<Rendered, RenderError> {
        let body = (self.last - self.first) as usize;
        // Plugins delay the mix, so it is rendered that much longer and the
        // delay is then cut from the front.
        let latency = self.processor.graph().latency;
        let total = latency + body + self.tail;
        let mut left = vec![0.0; total];
        let mut right = vec![0.0; total];
        let mut done = 0;
        let parallel = self.processor.begin_parallel(threads);
        let step = parallel.unwrap_or(MAX_BLOCK);
        for (l, r) in left.chunks_mut(step).zip(right.chunks_mut(step)) {
            if parallel.is_some() {
                self.processor.process_parallel(l, r);
            } else {
                self.processor.process(l, r);
            }
            if self.processor.read_failed() {
                return Err(RenderError::UnreadableCopy);
            }
            done += l.len();
            if !progress(done as f32 / total as f32) {
                return Err(RenderError::Cancelled);
            }
        }
        left.drain(..latency);
        right.drain(..latency);

        let audible = (body..left.len())
            .rev()
            .find(|&i| left[i].abs() > SILENCE || right[i].abs() > SILENCE)
            .map_or(body, |i| i + 1);
        left.truncate(audible);
        right.truncate(audible);

        let mut audio = AudioData::new(vec![left, right], self.engine_rate);
        if self.output_rate != self.engine_rate {
            audio = resample(&audio, self.output_rate);
        }
        let peak = (0..audio.channel_count())
            .flat_map(|c| audio.channel(c))
            .fold(0.0_f32, |m, s| m.max(s.abs()));
        Ok(Rendered { audio, peak, threads: if parallel.is_some() { threads } else { 1 } })
    }
}
