//! The device, the engine and the loaded audio, kept in step with the project.

use ld_core::{Project, TrackId};
use ld_engine::device::{AudioIo, OutputChoice};
use ld_engine::{Controller, LiveOptions, LoadedMedia, MediaLibrary};
use ld_vst::PluginHost;
use std::path::PathBuf;

/// Rate used when no output device can be opened, so editing and export work.
const FALLBACK_RATE: u32 = 48_000;

pub struct Audio {
    pub io: Option<AudioIo>,
    pub controller: Option<Controller>,
    pub library: MediaLibrary,
    /// Changes whenever the library does.
    revision: u64,
    /// What the engine was last given, with the library's and the plugins'
    /// revisions.
    sent: Option<(Project, LiveOptions, u64, u64)>,
    /// Why there is no sound.
    pub error: Option<String>,
    /// Armed tracks for which opening the input failed, so it is not retried
    /// every frame.
    input_failed_for: Option<Vec<TrackId>>,
}

impl Audio {
    /// Never fails: without a device the app still edits and exports.
    pub fn open(output: OutputChoice<'_>) -> Self {
        let (io, controller, error) = match AudioIo::open(output) {
            Ok((io, controller)) => (Some(io), Some(controller), None),
            Err(e) => (None, None, Some(e.to_string())),
        };
        let rate = controller.as_ref().map_or(FALLBACK_RATE, Controller::sample_rate);
        Audio {
            io,
            controller,
            library: MediaLibrary::new(rate),
            revision: 0,
            sent: None,
            error,
            input_failed_for: None,
        }
    }

    /// An engine with no device behind it; the test runs the audio side.
    #[cfg(test)]
    pub fn detached(controller: Controller) -> Self {
        Audio {
            io: None,
            library: MediaLibrary::new(controller.sample_rate()),
            controller: Some(controller),
            revision: 0,
            sent: None,
            error: None,
            input_failed_for: None,
        }
    }

    pub fn rate(&self) -> u32 {
        self.library.sample_rate()
    }

    pub fn insert(&mut self, path: PathBuf, media: LoadedMedia) {
        self.library.insert(path, media);
        self.revision += 1;
    }

    /// Sends the project to the engine if anything it plays has changed.
    pub fn sync(&mut self, project: &Project, options: LiveOptions, plugins: &mut PluginHost) {
        let Some(controller) = &mut self.controller else { return };
        controller.collect_garbage();
        let found = plugins.revision();
        let current = self.sent.as_ref().is_some_and(|(sent, o, library, p)| {
            *o == options && *library == self.revision && *p == found && sent.same_content(project)
        });
        if !current && controller.update_with_plugins(project, &self.library, options, plugins) {
            self.sent = Some((project.clone(), options, self.revision, found));
        }
    }

    /// Opens the input while any track is armed and releases it otherwise, so
    /// the microphone is only in use when recording is possible. Returns an
    /// error the first time opening fails.
    pub fn sync_input(&mut self, project: &Project, device: Option<&str>) -> Option<String> {
        let (Some(io), Some(controller)) = (&mut self.io, &mut self.controller) else { return None };
        let armed: Vec<TrackId> = project.tracks.iter().filter(|t| t.armed).map(|t| t.id).collect();
        if armed.is_empty() {
            io.close_input(controller);
            self.input_failed_for = None;
            return None;
        }
        if io.input_info().is_some() || self.input_failed_for.as_ref() == Some(&armed) {
            return None;
        }
        match io.open_input(controller, device) {
            Ok(()) => None,
            Err(e) => {
                self.input_failed_for = Some(armed);
                Some(format!("Could not open the audio input: {e}"))
            }
        }
    }
}
