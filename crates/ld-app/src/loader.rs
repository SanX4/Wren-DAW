//! Decodes audio on worker threads so the UI stays responsive.

use ld_core::{FxId, TrackId};
use ld_core::home::ProjectFolder;
use ld_engine::LoadedMedia;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

/// Most files loaded at once. While one is being converted to another sample
/// rate it is in memory twice, so more would cost memory for little speed.
const MAX_WORKERS: usize = 6;

/// What to do with a file once it is in memory.
#[derive(Clone, Debug)]
pub enum Purpose {
    /// Already part of the project.
    Project,
    /// Becomes a new clip. Files with the same `batch` aimed at one track are
    /// laid end to end.
    Import { batch: u64, track: Option<TrackId>, position: f64 },
    /// Becomes the song on the Practice screen.
    Song,
    /// A finished recording, and the loop it went round, if any.
    Take { track: TrackId, start: f64, looped: Option<(f64, f64)>, punch: Option<(f64, f64)>, speeds: Vec<f64> },
    /// The sound the sampler `fx` plays, or with `add`, one more beside those
    /// it plays.
    Sample { fx: FxId, add: bool },
}

#[derive(Clone, Debug)]
pub struct Request {
    pub path: PathBuf,
    pub sample_rate: u32,
    /// Mix all of more than two channels, instead of keeping the first two.
    pub mix_down: bool,
    /// Results from before the project was replaced are discarded.
    pub generation: u64,
    pub purpose: Purpose,
    /// The project folder to copy the file into, once it has been read. The
    /// result then names the copy.
    pub copy_to: Option<ProjectFolder>,
}

pub struct Loaded {
    pub request: Request,
    pub result: Result<LoadedMedia, String>,
    /// Why the file could not be copied, if it was to be.
    pub copy_error: Option<String>,
}

/// Each request and result carries its place in the queue.
pub struct Loader {
    requests: Sender<(u64, Request)>,
    results: Receiver<(u64, Loaded)>,
    sent: u64,
    handed_out: u64,
    /// Results that finished before one requested earlier.
    early: BTreeMap<u64, Loaded>,
}

impl Loader {
    /// `wake` is called whenever a result is ready.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (request_tx, request_rx) = channel::<(u64, Request)>();
        let (result_tx, result_rx) = channel();
        let request_rx = Arc::new(Mutex::new(request_rx));
        let wake = Arc::new(wake);
        // Half the processor's threads, as converting a stereo file uses two.
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, MAX_WORKERS);
        for _ in 0..workers {
            let (requests, results, wake) = (request_rx.clone(), result_tx.clone(), wake.clone());
            std::thread::spawn(move || {
                loop {
                    // The queue is only locked while taking from it.
                    let next = requests.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok((place, mut request)) = next else { break };
                    let load = || LoadedMedia::load(&request.path, request.sample_rate, request.mix_down);
                    let result = std::panic::catch_unwind(load)
                        .map_err(|_| "the decoder crashed on this file".to_string())
                        .and_then(|r| r.map_err(|e| e.to_string()));
                    // Only a file that can be read is worth keeping.
                    let mut copy_error = None;
                    if let (Ok(_), Some(home)) = (&result, &request.copy_to) {
                        match ld_core::files::bring_in(&request.path, home, &mut |_| true) {
                            Ok(copy) => request.path = copy,
                            Err(e) => copy_error = Some(e.to_string()),
                        }
                    }
                    if results.send((place, Loaded { request, result, copy_error })).is_err() {
                        break;
                    }
                    wake();
                }
            });
        }
        Loader { requests: request_tx, results: result_rx, sent: 0, handed_out: 0, early: BTreeMap::new() }
    }

    pub fn request(&mut self, request: Request) {
        if self.requests.send((self.sent, request)).is_ok() {
            self.sent += 1;
        }
    }

    /// The next result, in the order the requests were made, which imports
    /// rely on.
    pub fn poll(&mut self) -> Option<Loaded> {
        self.early.extend(self.results.try_iter());
        let loaded = self.early.remove(&self.handed_out)?;
        self.handed_out += 1;
        Some(loaded)
    }

    pub fn pending(&self) -> usize {
        (self.sent - self.handed_out) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ld_media::{AudioData, WavFormat, write_wav};
    use std::time::{Duration, Instant};

    #[test]
    fn results_come_back_in_the_order_asked_for() {
        let folder = std::env::temp_dir().join(format!("wren-loader-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // Long files that need converting come first, so that the short ones
        // behind them are finished sooner.
        let lengths = [400_000, 300_000, 10, 10, 200_000, 10, 10, 10, 10, 10];
        let mut loader = Loader::new(|| {});
        let mut paths = Vec::new();
        for (i, frames) in lengths.into_iter().enumerate() {
            let path = folder.join(format!("{i}.wav"));
            write_wav(&path, &AudioData::new(vec![vec![0.25; frames]], 44_100), WavFormat::Pcm16).unwrap();
            paths.push(path);
        }
        paths.insert(3, folder.join("missing.wav"));
        for path in &paths {
            let (sample_rate, mix_down, generation) = (48_000, false, 0);
            let (purpose, copy_to) = (Purpose::Project, None);
            loader.request(Request { path: path.clone(), sample_rate, mix_down, generation, purpose, copy_to });
        }
        assert_eq!(loader.pending(), paths.len());

        let mut received = Vec::new();
        let began = Instant::now();
        while loader.pending() > 0 {
            assert!(began.elapsed() < Duration::from_secs(30), "loading did not finish");
            match loader.poll() {
                Some(loaded) => {
                    assert_eq!(loaded.result.is_err(), loaded.request.path.ends_with("missing.wav"));
                    received.push(loaded.request.path);
                }
                None => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        assert_eq!(received, paths);
        assert!(loader.poll().is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
