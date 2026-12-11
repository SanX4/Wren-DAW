//! Makes stretched and pitch-shifted copies of files on worker threads, for the
//! clips that play them.

use ld_engine::{LoadedMedia, MediaLibrary, StretchKey};
use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

/// Stretching is heavy, and the editor and the audio need the rest.
const WORKERS: usize = 2;

struct Job {
    key: StretchKey,
    source: Arc<LoadedMedia>,
}

/// A finished copy.
pub struct Stretched {
    pub key: StretchKey,
    /// What it was made from, which the library must still hold for the copy
    /// to be any use.
    pub source: Arc<LoadedMedia>,
    pub result: Result<LoadedMedia, String>,
}

pub struct Stretcher {
    jobs: Sender<Job>,
    results: Receiver<(StretchKey, Arc<LoadedMedia>, Option<Result<LoadedMedia, String>>)>,
    /// Asked for and not back yet.
    pending: HashSet<StretchKey>,
    /// What the project needs now. A job that is no longer in it stops.
    wanted: Arc<Mutex<HashSet<StretchKey>>>,
}

impl Stretcher {
    /// `wake` is called whenever a copy is ready.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (job_tx, job_rx) = channel::<Job>();
        let (result_tx, result_rx) = channel();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let wanted: Arc<Mutex<HashSet<StretchKey>>> = Arc::default();
        let wake = Arc::new(wake);
        for _ in 0..WORKERS {
            let (jobs, results, wanted, wake) = (job_rx.clone(), result_tx.clone(), wanted.clone(), wake.clone());
            std::thread::spawn(move || {
                loop {
                    let next = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok(Job { key, source }) = next else { break };
                    let still_wanted = || wanted.lock().unwrap_or_else(PoisonError::into_inner).contains(&key);
                    let result = if still_wanted() {
                        let work = || source.stretched(key.speed(), key.pitch(), key.part(), &still_wanted);
                        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
                            Ok(Ok(Some(made))) => Some(Ok(made)),
                            Ok(Ok(None)) => None,
                            Ok(Err(e)) => Some(Err(e.to_string())),
                            Err(_) => Some(Err("stretching crashed on this file".to_string())),
                        }
                    } else {
                        None
                    };
                    if results.send((key, source, result)).is_err() {
                        break;
                    }
                    wake();
                }
            });
        }
        Stretcher { jobs: job_tx, results: result_rx, pending: HashSet::new(), wanted }
    }

    /// Sets what the project needs and starts on any copy of it that the
    /// library does not have, once its file is loaded. Work on anything else
    /// stops.
    pub fn want(&mut self, keys: HashSet<StretchKey>, library: &MediaLibrary) {
        // Before any job is sent, so a worker never finds its job unwanted.
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = keys.clone();
        for key in &keys {
            if self.pending.contains(key) || library.has_stretched(key) {
                continue;
            }
            let Some(source) = library.get(&key.path) else { continue };
            if self.jobs.send(Job { key: key.clone(), source: source.clone() }).is_ok() {
                self.pending.insert(key.clone());
            }
        }
    }

    /// Copies that are done. Stopped ones are left out.
    pub fn poll(&mut self) -> Vec<Stretched> {
        let mut done = Vec::new();
        for (key, source, result) in self.results.try_iter() {
            self.pending.remove(&key);
            if let Some(result) = result {
                done.push(Stretched { key, source, result });
            }
        }
        done
    }

    /// How many copies are still being made.
    pub fn busy(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ld_media::AudioData;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    fn wait(stretcher: &mut Stretcher) -> Vec<Stretched> {
        let began = Instant::now();
        let mut all = Vec::new();
        while stretcher.busy() > 0 {
            assert!(began.elapsed() < Duration::from_secs(30), "stretching did not finish");
            all.extend(stretcher.poll());
            std::thread::sleep(Duration::from_millis(2));
        }
        all
    }

    #[test]
    fn copies_are_made_once_and_unwanted_ones_stop() {
        let mut library = MediaLibrary::new(48_000);
        let path = PathBuf::from("a.wav");
        library.insert(path.clone(), LoadedMedia::new(AudioData::new(vec![vec![0.1; 96_000]], 48_000), 48_000));
        let mut stretcher = Stretcher::new(|| {});
        let half = StretchKey::new(&path, 0.5, 0.0);
        let missing = StretchKey::new(&PathBuf::from("not loaded.wav"), 0.5, 0.0);
        stretcher.want([half.clone(), missing].into(), &library);
        stretcher.want([half.clone()].into(), &library);
        assert_eq!(stretcher.busy(), 1, "asked for once; a file that is not loaded waits");
        let done = wait(&mut stretcher);
        assert_eq!(done.len(), 1);
        let made = done[0].result.as_ref().unwrap();
        assert_eq!(made.audio.frames(), 192_000);
        assert!(Arc::ptr_eq(&done[0].source, library.get(&path).unwrap()));

        // A job nobody wants any more stops, unless it was already done.
        stretcher.want([StretchKey::new(&path, 0.25, 3.0)].into(), &library);
        stretcher.want(HashSet::new(), &library);
        assert!(wait(&mut stretcher).len() <= 1);
        assert_eq!(stretcher.busy(), 0);
    }
}
