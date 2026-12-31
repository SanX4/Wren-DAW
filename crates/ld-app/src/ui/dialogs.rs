//! Dialogs and the file operations behind them.

use super::controls::{self, Btn, name};
use super::shortcuts::{self, ACTIONS, Keymap, Scope};
use super::{App, autosave, files, hearing, theme};
use crate::demo;
use crate::update::{self, HOME_PAGE};
use crate::settings::{Settings, documents_dir};
use eframe::egui::{self, Id, RichText, Ui};
use ld_core::home::{self, ProjectFolder};
use ld_core::persist::{self, PROJECT_EXTENSION, PROJECT_EXTENSIONS};
use ld_core::time::format_clock;
use ld_core::ClipId;
use ld_engine::device::asio_supported;
use ld_engine::render::{RenderOptions, export_project, prepare};
use ld_media::{ExportFormat, ExportWriter, FileType, MP3_BIT_RATES, MP3_RATES, WavFormat};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// An action that would discard the current project.
#[derive(Clone)]
pub(super) enum Pending {
    New,
    Open(Option<PathBuf>),
    /// A new project of its own for this song file.
    NewSong(PathBuf),
    Demo,
    Quit,
    /// Closing to put a downloaded version in place.
    Update,
    /// Not discarding anything: what to do once the project is saved, when it
    /// had to be first.
    CleanUp,
    Rename,
    Folders,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Range {
    Project,
    Loop,
}

#[derive(Clone)]
pub(super) struct RenderForm {
    range: Range,
    file_type: FileType,
    /// The quality chosen for each type, kept while switching between them.
    wav: WavFormat,
    flac_bits: u16,
    mp3_kbps: u32,
    /// The rate asked for. A format may not allow it.
    sample_rate: u32,
    tail: bool,
}

impl RenderForm {
    fn format(&self) -> ExportFormat {
        match self.file_type {
            FileType::Wav => ExportFormat::Wav(self.wav),
            FileType::Flac => ExportFormat::Flac { bits: self.flac_bits },
            FileType::Mp3 => ExportFormat::Mp3 { kbps: self.mp3_kbps },
        }
    }
}

/// The file to write for the name picked: with the type's extension added if it
/// has some other one, or none. `None` if that would silently replace a file the
/// file picker never asked about.
fn export_path(picked: PathBuf, file_type: FileType) -> Option<PathBuf> {
    if FileType::from_path(&picked) == Some(file_type) {
        return Some(picked);
    }
    let mut name = picked.into_os_string();
    name.push(".");
    name.push(file_type.extension());
    let path = PathBuf::from(name);
    (!Path::exists(&path)).then_some(path)
}

/// `folder` to start a file window in, or `Documents\Wren` for a project never
/// saved. Left to itself, Windows starts where any Wren dialog was last, which
/// can be another song's folder, with its own `Untitled.wren`.
fn start_folder(folder: Option<&Path>) -> PathBuf {
    match folder.filter(|f| f.is_dir()) {
        Some(folder) => folder.to_path_buf(),
        None => {
            let folder = documents_dir();
            let _ = std::fs::create_dir_all(&folder);
            folder
        }
    }
}

/// Save as starts beside the project file.
fn save_folder(project: Option<&Path>) -> PathBuf {
    start_folder(project.and_then(Path::parent))
}

/// Render starts in the project's own folder, above its saves.
fn render_folder(project: Option<&Path>) -> PathBuf {
    start_folder(project.map(ProjectFolder::of).as_ref().map(ProjectFolder::root))
}

pub(super) struct RenderJob {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    done: Receiver<Result<String, String>>,
    /// Set while the export's own copies of the plugins are being started.
    starting: Option<Starting>,
}

/// What an export needs once its plugins have started.
struct Starting {
    plugins: ld_vst::OfflineStart,
    /// The plugins that only this thread can load, one a frame, and how many
    /// there were.
    here: VecDeque<ld_core::FxSlot>,
    of: usize,
    /// Frames the window has been drawn with the next one's name in it. A new
    /// window shows itself from its second.
    drawn: u8,
    sample_rate: u32,
    project: ld_core::Project,
    options: RenderOptions,
    path: PathBuf,
    format: ExportFormat,
    sender: std::sync::mpsc::Sender<Result<String, String>>,
}

impl Drop for RenderJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(super) struct AudioForm {
    pub(super) settings: Settings,
    /// The driver's control panel was shown, so Apply starts the driver again
    /// in case it did not ask for that itself.
    panel_opened: bool,
    panel_error: Option<String>,
}

/// A save that would replace what another program has written.
pub(super) struct ChangedOnDisk {
    pub(super) path: PathBuf,
    /// What to do once the project is saved, when saving was a step towards
    /// something else.
    pub(super) then: Option<Pending>,
}

pub(super) enum Dialog {
    Unsaved(Pending),
    /// Naming a new project, or one saved for the first time.
    NewProject(super::new_project::Form),
    Render(RenderForm),
    Rendering(RenderJob),
    Audio(AudioForm),
    /// Setting and measuring the recording delay.
    Calibrate(super::calibrate::CalibrateForm),
    /// A meter for every input channel.
    Levels(super::levels::LevelsForm),
    Appearance,
    /// How to connect an AI assistant.
    Assistants(super::assistants::Form),
    Help,
    About,
    /// Whether there is a newer version.
    Update,
    /// What changed in this version.
    WhatsNew(super::whats_new::WhatsNew),
    /// At startup: whether to open the project from last time.
    Reopen(PathBuf),
    /// At startup: whether to bring back work that was never saved.
    Recover(autosave::Offer),
    /// After importing files with more than two channels: which to play.
    Channels(Vec<(PathBuf, u16)>),
    Shortcuts(shortcuts::Form),
    /// Copying audio into the project folder, before saving.
    Collecting(files::CollectJob),
    /// Another program has changed the project's file: whether to replace it.
    Changed(ChangedOnDisk),
    /// Files the project cannot find.
    Missing(files::MissingForm),
    /// Found files that lie outside the project, and whether to copy them in.
    CopyFound(files::CopyFound),
    /// Audio in the project's folder that nothing needs.
    CleanUp(super::clean_up::CleanUpForm),
    /// A pack being made or unpacked.
    Packing(super::packs::Job),
    /// Whether to save the project, for what needs its folder.
    SaveFirst(super::packs::SaveFirst),
    /// A new audio setup: whether to measure its recording delay.
    OfferCalibration(String),
    /// A figure changed: whether to move what was recorded with the old one.
    MoveTakes(super::driver_care::MoveTakes),
    /// Another file for the practice song: whether it keeps the loops.
    KeepLoops(std::path::PathBuf),
    /// An assistant asks to work in the open window.
    AssistantAsks(super::assistant_link::AskForm),
}

impl App {
    /// Runs `action` now, or asks about unsaved changes first.
    pub(super) fn ask_then(&mut self, action: Pending, ctx: &egui::Context) {
        self.capture_plugins();
        self.session.checkpoint();
        if self.session.is_dirty() || self.recording_from.is_some() {
            self.stop();
            self.dialog = Some(Dialog::Unsaved(action));
        } else {
            self.perform(action, ctx);
        }
    }

    pub(super) fn perform(&mut self, action: Pending, ctx: &egui::Context) {
        match action {
            Pending::New => self.name_new_project(),
            Pending::Open(path) => {
                let path = path.or_else(|| {
                    let both: Vec<&str> = PROJECT_EXTENSIONS.iter().copied().chain([ld_core::pack::EXTENSION]).collect();
                    let mut picker = rfd::FileDialog::new()
                        .add_filter("Wren projects and packs", &both)
                        .add_filter("Wren project", PROJECT_EXTENSIONS)
                        .add_filter("Wren pack", &[ld_core::pack::EXTENSION]);
                    // Without a saved project, Windows starts where it was last.
                    let home = self.session.path.as_deref().map(ProjectFolder::of);
                    if let Some(folder) = home.as_ref().map(ProjectFolder::shelf).filter(|f| f.is_dir()) {
                        picker = picker.set_directory(folder);
                    }
                    picker.pick_file()
                });
                if let Some(path) = path {
                    self.load_project(&path);
                }
            }
            Pending::NewSong(file) => self.new_song_project(file),
            Pending::Demo => {
                let place = documents_dir();
                let folder = place.join(home::free_name(&place, "Demo"));
                match demo::create(&folder) {
                    Ok(path) => {
                        self.load_project(&path);
                        self.info(format!("Demo created in {}", folder.display()));
                    }
                    Err(e) => self.report_error(format!("Could not create the demo: {e}")),
                }
            }
            Pending::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Pending::Update => self.close_for_update(ctx),
            Pending::CleanUp => self.show_clean_up(),
            Pending::Rename => self.name_anew(),
            Pending::Folders => self.give_folders(),
        }
    }

    pub(super) fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.allow_close {
            return;
        }
        // A save, a pack or an unpacking under way finishes first, or is stopped
        // with its button.
        if matches!(self.dialog, Some(Dialog::Collecting(_) | Dialog::Packing(_))) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }
        self.capture_plugins();
        self.session.checkpoint();
        if self.session.is_dirty() || self.recording_from.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.stop();
            self.dialog = Some(Dialog::Unsaved(Pending::Quit));
        }
    }

    /// Saves to `path`, first copying outside audio into its folder where that
    /// is wanted: always with `collect`, and otherwise when the project moves
    /// to a folder while imports are being copied. Returns whether the project
    /// is on disk now; a copy under way saves it when it is done.
    pub(super) fn write_project(&mut self, path: PathBuf, collect: bool) -> bool {
        // Its folder was renamed or moved in Windows while it was open: saving
        // would make the old folders again, with only this in them.
        if self.session.path.as_deref() == Some(path.as_path()) && path.parent().is_some_and(|f| !f.exists()) {
            self.report_error(
                "The folder this project was in is gone. Was it renamed or moved? Nothing was saved. \
                 File > Save as... keeps the work in a new folder, and File > Missing files... finds the audio again.",
            );
            return false;
        }
        if persist::uses_file(&self.session.project, &path) {
            self.report_error("That file is audio this project uses. Choose another name.");
            return false;
        }
        let moved = self.session.path.as_deref().map(ProjectFolder::of) != Some(ProjectFolder::of(&path));
        if collect || (moved && !self.settings.link_imports) {
            if let Some(job) = self.start_collect(&path) {
                self.dialog = Some(Dialog::Collecting(job));
                return false;
            }
        }
        self.store_project(path)
    }

    /// Writes the project to `path`, unless another program has changed the
    /// file there since: then it asks first.
    pub(super) fn store_project(&mut self, path: PathBuf) -> bool {
        if self.on_disk.changed(&path) {
            self.dialog = Some(Dialog::Changed(ChangedOnDisk { path, then: None }));
            return false;
        }
        self.store_project_anyway(path)
    }

    fn store_project_anyway(&mut self, path: PathBuf) -> bool {
        match persist::save(&self.session.project, &path) {
            Ok(()) => {
                self.info(format!("Saved {}", path.display()));
                self.on_disk.saved(&path);
                self.session.mark_saved(path);
                if let Some(autosave) = &mut self.autosave {
                    autosave.discard();
                }
                self.remember_project();
                true
            }
            Err(e) => {
                self.report_error(format!("Could not save: {e}"));
                false
            }
        }
    }

    /// Returns whether the project is now on disk. One with no file yet is
    /// given a name first, and one with audio to copy is saved after that.
    pub(super) fn save(&mut self) -> bool {
        self.capture_plugins();
        self.session.checkpoint();
        match self.session.path.clone() {
            Some(path) => self.write_project(path, false),
            None => {
                self.name_and_save(false);
                false
            }
        }
    }

    pub(super) fn save_as(&mut self) {
        self.capture_plugins();
        self.session.checkpoint();
        let Some(current) = self.session.path.clone() else {
            self.name_and_save(false);
            return;
        };
        // Offers the new extension even for a project opened as `.ldaw`.
        let stem = current.file_stem().map_or_else(|| home::UNTITLED.into(), |s| s.to_string_lossy());
        let Some(mut path) = rfd::FileDialog::new()
            .add_filter("Wren project", &[PROJECT_EXTENSION])
            .set_directory(save_folder(Some(&current)))
            .set_file_name(format!("{stem}.{PROJECT_EXTENSION}"))
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension(PROJECT_EXTENSION);
        }
        self.write_project(path, false);
    }

    /// Copies every outside file the project plays into its folder, and saves.
    /// A project with no folder yet is saved to one first.
    pub(super) fn collect_files(&mut self) {
        self.capture_plugins();
        self.session.checkpoint();
        let Some(path) = self.session.path.clone() else {
            self.name_and_save(true);
            return;
        };
        self.collect_into(path);
    }

    fn collect_into(&mut self, path: PathBuf) {
        let project = &self.session.project;
        if ld_core::files::outside(project, &ProjectFolder::of(&path)).is_empty() {
            match ld_core::files::missing(project).len() {
                0 => self.info("All the audio is in the project's folder already."),
                n => self.report_error(format!("Nothing to copy, but {n} file(s) are missing.")),
            }
        } else {
            self.write_project(path, true);
        }
    }

    /// Imports at the edit cursor onto the selected track.
    pub(super) fn pick_and_import(&mut self) {
        let both: Vec<&str> = ld_media::IMPORT_EXTENSIONS.iter().chain(ld_media::MIDI_EXTENSIONS).copied().collect();
        let files = rfd::FileDialog::new()
            .add_filter("Audio and MIDI files", &both)
            .add_filter("Audio files", ld_media::IMPORT_EXTENSIONS)
            .add_filter("MIDI files", ld_media::MIDI_EXTENSIONS)
            .pick_files();
        if let Some(files) = files {
            let (midi, audio): (Vec<_>, Vec<_>) =
                files.into_iter().partition(|p| super::has_extension(p, ld_media::MIDI_EXTENSIONS));
            self.import_midi_files(&midi, self.session.cursor);
            self.import_files(audio, self.session.selected_track, self.session.cursor);
        }
    }

    pub(super) fn open_render_dialog(&mut self) {
        let looped = self.session.project.loop_enabled && self.session.project.loop_region.is_some();
        self.dialog = Some(Dialog::Render(RenderForm {
            range: if looped { Range::Loop } else { Range::Project },
            file_type: FileType::Wav,
            wav: WavFormat::Pcm24,
            flac_bits: 24,
            mp3_kbps: 320,
            sample_rate: self.audio.rate(),
            tail: true,
        }));
    }

    pub(super) fn open_audio_settings(&mut self) {
        self.devices.refresh();
        self.dialog = Some(Dialog::Audio(AudioForm {
            settings: self.settings.clone(),
            panel_opened: false,
            panel_error: None,
        }));
    }

    fn render_range(&self, range: Range) -> (f64, f64) {
        match (range, self.session.project.loop_region) {
            (Range::Loop, Some(region)) => (region.start, region.end),
            _ => (0.0, self.session.project.content_end()),
        }
    }

    /// Asks for a file name and renders on a worker thread.
    fn start_render(&mut self, form: &RenderForm) -> Option<RenderJob> {
        if self.loader.pending() > 0 {
            self.report_error("Audio is still loading. Try again in a moment.");
            return None;
        }
        let name = self
            .session
            .path
            .as_deref()
            .and_then(|p| p.file_stem())
            .map_or_else(|| "mix".to_string(), |n| n.to_string_lossy().into_owned());
        let format = form.format();
        let file_type = format.file_type();
        let extension = file_type.extension();
        let picked = rfd::FileDialog::new()
            .add_filter(format!("{} audio", extension.to_uppercase()), &[extension])
            .set_directory(render_folder(self.session.path.as_deref()))
            .set_file_name(format!("{name}.{extension}"))
            .save_file()?;
        let Some(path) = export_path(picked, file_type) else {
            self.report_error(format!("A .{extension} file with that name already exists. Pick it to replace it."));
            return None;
        };
        // Overwriting a file the project plays would destroy the source audio.
        if persist::uses_file(&self.session.project, &path) {
            self.report_error("That file is part of this project. Choose another name.");
            return None;
        }
        Some(self.render_to(path, form))
    }

    /// Starts rendering into `path`.
    pub(super) fn render_to(&mut self, path: PathBuf, form: &RenderForm) -> RenderJob {
        let format = form.format();
        let (start, end) = self.render_range(form.range);
        let sample_rate = format.sample_rate_for(form.sample_rate);
        let options = RenderOptions { start, end, include_tail: form.tail, sample_rate };
        // The export gets its own plugin instances, with the settings of the
        // ones being heard. Those in helper processes start on other threads,
        // so the window keeps going while they load.
        self.capture_plugins();
        let project = self.session.project.clone();
        let slots: Vec<ld_core::FxSlot> = export_project(&project).fx_slots().cloned().collect();
        let plugin_rate = self.audio.rate();
        let plugins = self.plugins.start_offline(&slots, plugin_rate);
        let here: VecDeque<ld_core::FxSlot> = self.plugins.loads_here(&slots).into_iter().cloned().collect();
        let (sender, done) = channel();
        let of = here.len();
        let starting = Starting { plugins, here, of, drawn: 0, sample_rate: plugin_rate, project, options, path, format, sender };
        let mut job = RenderJob {
            progress: Arc::new(AtomicU32::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
            done,
            starting: Some(starting),
        };
        // Without plugins to start there is nothing to wait for.
        self.continue_render(&mut job);
        job
    }

    /// Loads the plugins that run inside Wren, one a frame, as they can only be
    /// made on this thread; once those in helpers have started too, renders on a
    /// worker thread.
    fn continue_render(&mut self, job: &mut RenderJob) {
        let Some(starting) = &mut job.starting else { return };
        if let Some(slot) = starting.here.front() {
            // Loading holds the window, so it shows the name first.
            if starting.drawn >= 2 {
                self.plugins.load_offline(&mut starting.plugins, slot, starting.sample_rate);
                starting.here.pop_front();
                starting.drawn = 1;
            }
            return;
        }
        let Some(ready) = starting.plugins.ready() else { return };
        let Some(Starting { project, options, path, format, sender, .. }) = job.starting.take() else { return };
        // Said at once, not after hours of mixing.
        if let Err(why) = format.check_length(options.sample_rate, options.end - options.start.max(0.0)) {
            let _ = sender.send(Err(why));
            return;
        }
        let mut offline = self.plugins.offline_with(ready);
        let prepared = prepare(&project, &self.audio.library, options, &mut offline);
        let problems = offline.problems().join(" ");
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(e) => {
                let _ = sender.send(Err(format!("{e}. {problems}")));
                return;
            }
        };
        let (shown, stop) = (job.progress.clone(), job.cancel.clone());
        let engine_rate = self.audio.library.sample_rate();
        std::thread::spawn(move || {
            let began = std::time::Instant::now();
            // The file is written as the song is mixed, and put in place when it is whole.
            let result = (|| {
                let mut writer = ExportWriter::create(&path, format, engine_rate, options.sample_rate).map_err(|e| e.to_string())?;
                prepared
                    .run_to(&mut |left, right| writer.push(left, right).map_err(|e| e.to_string()), |fraction| {
                        shown.store(fraction.to_bits(), Ordering::Relaxed);
                        !stop.load(Ordering::Relaxed)
                    })
                    .map_err(|e| e.to_string())?;
                let done = writer.finish().map_err(|e| e.to_string())?;
                let took = began.elapsed().as_secs_f64();
                let mut message = format!("Rendered {} in {took:.1} s", path.display());
                if done.peak > 1.0 && format.clips() {
                    let over = ld_dsp::util::gain_to_db(done.peak);
                    message = format!("{message} - warning: clipped, the mix peaks {over:+.1} dB over full scale");
                }
                Ok::<String, String>(message)
            })();
            let _ = sender.send(result);
        });
    }
}

/// Shows the open dialog, if any.
pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    let Some(dialog) = app.dialog.take() else { return };
    // Each arm returns the dialog to keep open.
    app.dialog = match dialog {
        Dialog::Unsaved(action) => unsaved(app, ctx, action),
        Dialog::NewProject(form) => super::new_project::show(app, ctx, form),
        Dialog::Render(form) => render_form(app, ctx, form),
        Dialog::Rendering(job) => rendering(app, ctx, job),
        Dialog::Audio(form) => audio_form(app, ctx, form),
        Dialog::Calibrate(form) => super::calibrate::show(app, ctx, form),
        Dialog::Levels(form) => super::levels::show(app, ctx, form),
        Dialog::Appearance => super::appearance::show(app, ctx),
        Dialog::Assistants(form) => super::assistants::show(app, ctx, form),
        Dialog::AssistantAsks(form) => super::assistant_link::ask(app, ctx, form),
        Dialog::Help => help(&app.keys, ctx),
        Dialog::About => about(app, ctx),
        Dialog::Update => super::updates::window(app, ctx),
        Dialog::WhatsNew(window) => super::whats_new::show(app, ctx, window).map(Dialog::WhatsNew),
        Dialog::Reopen(path) => reopen(app, ctx, path),
        Dialog::Recover(offer) => autosave::show(app, ctx, offer),
        Dialog::Channels(files) => channels(app, ctx, files),
        Dialog::Shortcuts(form) => shortcuts::show(app, ctx, form),
        Dialog::Collecting(job) => files::collecting(app, ctx, job),
        Dialog::Changed(question) => changed_on_disk(app, ctx, question),
        Dialog::Missing(form) => files::missing_files(app, ctx, form),
        Dialog::CopyFound(offer) => files::copy_found(app, ctx, offer),
        Dialog::CleanUp(form) => super::clean_up::show(app, ctx, form),
        Dialog::Packing(job) => super::packs::packing(app, ctx, job),
        Dialog::SaveFirst(question) => super::packs::save_first(app, ctx, question),
        Dialog::OfferCalibration(setup) => super::driver_care::offer(app, ctx, setup),
        Dialog::MoveTakes(question) => super::driver_care::move_takes(app, ctx, question),
        Dialog::KeepLoops(file) => super::song_replace::ask(app, ctx, file),
    };
}

const LOGO_WIDTH: f32 = 108.0;

/// One of Steinberg's logos, which carry their own trademark notice. They are
/// shown unchanged, as Steinberg's usage guidelines ask.
fn trademark_logo(ui: &mut Ui, name: &'static str, png: &[u8], notice: &str) {
    let id = Id::unique(name);
    let texture = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)).or_else(|| {
        let png = eframe::icon_data::from_png_bytes(png).ok()?;
        let image = egui::ColorImage::from_rgba_unmultiplied([png.width as usize, png.height as usize], &png.rgba);
        let texture = ui.ctx().load_texture(name, image, egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
        Some(texture)
    });
    if let Some(texture) = texture {
        let size = texture.size_vec2() * (LOGO_WIDTH / texture.size_vec2().x);
        // The logos are black artwork meant for a light surface.
        egui::Frame::NONE.fill(egui::Color32::WHITE).corner_radius(10).inner_margin(6.0).show(ui, |ui| {
            // The notice is for screen readers: a tooltip would repeat what the
            // logo already says, on top of it.
            ui.add(egui::Image::new((texture.id(), size)).alt_text(notice));
        });
    }
}

/// "ASIO Compatible": wherever ASIO is chosen or set up.
fn asio_logo(ui: &mut Ui) {
    trademark_logo(
        ui,
        "asio-logo",
        include_bytes!("../../assets/asio-compatible.png"),
        "ASIO is a registered trademark of Steinberg Media Technologies GmbH.",
    );
}

/// "VST Compatible": beside the credit for plugin hosting.
fn vst_logo(ui: &mut Ui) {
    trademark_logo(
        ui,
        "vst-logo",
        include_bytes!("../../assets/vst-compatible.png"),
        "VST is a registered trademark of Steinberg Media Technologies GmbH.",
    );
}

/// A small heading over one part of a window.
fn part(ui: &mut Ui, title: &str) {
    ui.add_space(12.0);
    ui.label(controls::strong(title));
}

/// Wren's own bird, as tall as `size`.
pub(super) fn bird(ui: &mut Ui, size: f32) {
    let dark = theme::c().dark;
    let id = Id::unique(("wren-bird", dark));
    let texture = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)).or_else(|| {
        let png: &[u8] = if dark {
            include_bytes!("../../assets/wren-symbol-on-dark.png")
        } else {
            include_bytes!("../../assets/wren-symbol-on-light.png")
        };
        let png = eframe::icon_data::from_png_bytes(png).ok()?;
        let image = egui::ColorImage::from_rgba_unmultiplied([png.width as usize, png.height as usize], &png.rgba);
        let texture = ui.ctx().load_texture("wren-bird", image, egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)));
        ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
        Some(texture)
    });
    if let Some(texture) = texture {
        let shape = texture.size_vec2();
        ui.add(egui::Image::new((texture.id(), shape * (size / shape.y))).alt_text("Wren"));
    }
}

/// The version, the licence and the credits.
fn about(app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
    let mut close = false;
    let modal = controls::modal(Id::unique("about")).show(ctx, |ui| {
        ui.set_width(430.0);
        let dim = |text: &str| RichText::new(text).color(theme::c().dim);
        let small = |text: &str| RichText::new(text).size(11.0).color(theme::c().dim);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            bird(ui, 52.0);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.heading(concat!("Wren ", env!("CARGO_PKG_VERSION")));
                ui.label(dim("A multitrack studio and practice room for guitarists"));
            });
        });
        ui.add_space(12.0);
        egui::Grid::new("about-facts").min_row_height(20.0).num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
            ui.label(dim("Copyright"));
            ui.label("\u{a9} 2026 SanX4");
            ui.end_row();
            ui.label(dim("Licence"));
            ui.label("GNU GPL, version 3 (see LICENSE)");
            ui.end_row();
            ui.label(dim("Warranty"));
            ui.label("None");
            ui.end_row();
            ui.label(dim("Website"));
            if ui.link("github.com/SanX4/Wren-DAW").on_hover_text(HOME_PAGE).clicked() {
                if let Err(e) = update::open_page(HOME_PAGE) {
                    app.report_error(e);
                }
            }
            ui.end_row();
        });

        part(ui, "Credits");
        ui.label("VST\u{ae} 3 hosting: code from SoundCraft (MIT or Apache-2.0)");
        ui.label("Other libraries: see THIRD-PARTY-LICENSES.txt");
        ui.add_space(4.0);
        ui.label(small(
            "The guitarists quoted and pictured in Practice have no connection with Wren and have not \
             endorsed it.",
        ));

        part(ui, "Trademarks");
        ui.horizontal(|ui| {
            vst_logo(ui);
            if asio_supported() {
                ui.add_space(8.0);
                asio_logo(ui);
            }
        });
        ui.add_space(4.0);
        ui.label(small(if asio_supported() {
            "VST and ASIO are registered trademarks of Steinberg Media Technologies GmbH."
        } else {
            "VST is a registered trademark of Steinberg Media Technologies GmbH."
        }));

        controls::footer(ui, |ui| close = ui.add(Btn::main("Close")).clicked());
    });
    (!close && !modal.should_close()).then_some(Dialog::About)
}

/// Files named in the channel question before the rest are only counted.
const FILES_NAMED: usize = 5;

impl App {
    /// Asks once everything being imported is in, so that one answer covers it.
    pub(super) fn ask_about_channels(&mut self) {
        if self.dialog.is_none() && self.loader.pending() == 0 && !self.many_channels.is_empty() {
            self.dialog = Some(Dialog::Channels(std::mem::take(&mut self.many_channels)));
        }
    }
}

fn channels(app: &mut App, ctx: &egui::Context, files: Vec<(PathBuf, u16)>) -> Option<Dialog> {
    let modal = controls::modal(Id::unique("channels")).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.heading("More than two channels");
        ui.add_space(8.0);
        controls::note(ui, |ui| {
            for (path, count) in files.iter().take(FILES_NAMED) {
                let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 20.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("{count} channels")).color(theme::c().dim));
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(name).truncate());
                    });
                });
            }
            if files.len() > FILES_NAMED {
                ui.label(RichText::new(format!("and {} more", files.len() - FILES_NAMED)).color(theme::c().dim));
            }
        });
        ui.add_space(8.0);
        ui.label("Wren plays in stereo.");
        ui.add_space(4.0);
        egui::Grid::new("channels-grid").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
            name(ui, "Mix all channels");
            ui.label("Turned down just enough not to clip");
            ui.end_row();
            name(ui, "Keep the first two");
            ui.label("The others are not heard");
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.label(RichText::new("The file is not changed. Switch later in Item properties (F2).").color(theme::c().dim));
        let mut mix = None;
        controls::footer(ui, |ui| {
            if ui.add(Btn::main("Mix all channels to stereo")).clicked() {
                mix = Some(true);
            }
            if ui.add(Btn::quiet("Keep the first two")).clicked() {
                mix = Some(false);
            }
        });
        mix
    });
    // Escape or a click outside leaves things as they are.
    let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    match modal.inner.or_else(|| modal.should_close().then_some(false)).or(enter.then_some(true)) {
        None => Some(Dialog::Channels(files)),
        Some(false) => None,
        Some(true) => {
            let paths: Vec<PathBuf> = files.into_iter().map(|(path, _)| path).collect();
            app.session.set_mix_down(&paths, true);
            None
        }
    }
}

fn reopen(app: &mut App, ctx: &egui::Context, path: PathBuf) -> Option<Dialog> {
    let name = path.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let place = path.display().to_string();
    let modal = controls::modal(Id::unique("reopen")).show(ctx, |ui| {
        ui.set_width(400.0);
        ui.heading("Open your last project?");
        ui.add_space(8.0);
        controls::note(ui, |ui| {
            ui.label(controls::strong(&name));
            controls::path(ui, &place, 12.0, theme::c().dim);
        });
        let mut open = None;
        controls::footer(ui, |ui| {
            if ui.add(Btn::main("Open it")).clicked() {
                open = Some(true);
            }
            if ui.add(Btn::quiet("Start a new project")).clicked() {
                open = Some(false);
            }
        });
        open
    });
    // Enter takes the offer; Escape or a click outside turns it down.
    let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    match modal.inner.or_else(|| modal.should_close().then_some(false)).or(enter.then_some(true)) {
        None => Some(Dialog::Reopen(path)),
        Some(false) => None,
        Some(true) => {
            app.load_project(&path);
            None
        }
    }
}

fn unsaved(app: &mut App, ctx: &egui::Context, action: Pending) -> Option<Dialog> {
    #[derive(PartialEq)]
    enum Choice {
        Save,
        Discard,
        Cancel,
    }
    let modal = controls::modal(Id::unique("unsaved")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.heading("Save changes?");
        ui.label(RichText::new("The current project has unsaved changes.").color(theme::c().dim));
        let mut choice = None;
        controls::footer(ui, |ui| {
            if ui.add(Btn::main("Save")).clicked() {
                choice = Some(Choice::Save);
            }
            if ui.add(Btn::soft("Discard changes")).clicked() {
                choice = Some(Choice::Discard);
            }
            if ui.add(Btn::quiet("Cancel")).clicked() {
                choice = Some(Choice::Cancel);
            }
        });
        choice
    });
    let dismissed = modal.should_close();
    let choice = modal.inner.or(dismissed.then_some(Choice::Cancel));
    match choice {
        None => Some(Dialog::Unsaved(action)),
        Some(Choice::Cancel) => None,
        Some(choice) => {
            // A cancelled or failed save keeps the project open.
            if choice == Choice::Save && !app.save() {
                // One that asks for a name or copies audio first carries on when
                // it has.
                let mut next = app.dialog.take();
                match &mut next {
                    Some(Dialog::Collecting(job)) => job.then = Some(action),
                    Some(Dialog::NewProject(form)) => form.carry_on_with(action),
                    Some(Dialog::Changed(question)) => question.then = Some(action),
                    _ => {}
                }
                return next;
            }
            app.perform(action, ctx);
            app.dialog.take()
        }
    }
}

/// The first of `name 2`, `name 3` and so on that is free beside `file`.
fn next_version(file: &Path) -> PathBuf {
    let stem = file.file_stem().map_or_else(|| home::UNTITLED.into(), |s| s.to_string_lossy());
    let numbered = (2..).map(|n| file.with_file_name(format!("{stem} {n}.{PROJECT_EXTENSION}")));
    numbered.into_iter().find(|f| f.symlink_metadata().is_err()).unwrap_or_else(|| file.to_path_buf())
}

/// The project's file is not as it was read. Escape changes nothing.
fn changed_on_disk(app: &mut App, ctx: &egui::Context, question: ChangedOnDisk) -> Option<Dialog> {
    #[derive(Clone, Copy)]
    enum Choice {
        Version,
        Replace,
        Cancel,
    }
    let version = next_version(&question.path);
    let named = |path: &Path| path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let modal = controls::modal(Id::unique("changed-on-disk")).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.heading("The project was changed elsewhere");
        ui.label(RichText::new("Another program, or another Wren window, has saved it since you opened it.").color(theme::c().dim));
        ui.add_space(8.0);
        egui::Grid::new("changed-grid").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
            name(ui, "Save as a new version");
            ui.add(egui::Label::new(format!("Yours becomes {}. Both stay", named(&version))).truncate());
            ui.end_row();
            name(ui, "Replace it");
            ui.label("The other change is lost");
            ui.end_row();
        });
        let mut choice = None;
        controls::footer(ui, |ui| {
            if ui.add(Btn::main("Save as a new version")).clicked() {
                choice = Some(Choice::Version);
            }
            if ui.add(Btn::soft("Replace it")).clicked() {
                choice = Some(Choice::Replace);
            }
            if ui.add(Btn::quiet("Cancel")).clicked() {
                choice = Some(Choice::Cancel);
            }
        });
        choice
    });
    let path = match modal.inner.or(modal.should_close().then_some(Choice::Cancel)) {
        None => return Some(Dialog::Changed(question)),
        Some(Choice::Cancel) => return None,
        Some(Choice::Version) => version,
        Some(Choice::Replace) => question.path,
    };
    if app.store_project_anyway(path) {
        if let Some(action) = question.then {
            app.perform(action, ctx);
        }
    }
    app.dialog.take()
}

fn render_form(app: &mut App, ctx: &egui::Context, mut form: RenderForm) -> Option<Dialog> {
    let has_loop = app.session.project.loop_region.is_some();
    let engine_rate = app.audio.rate();
    let (start, end) = app.render_range(form.range);
    let mut go = false;
    let mut cancel = false;
    let modal = controls::modal(Id::unique("render")).show(ctx, |ui| {
        ui.set_width(400.0);
        ui.heading("Render to file");
        ui.add_space(6.0);
        egui::Grid::new("render-grid").num_columns(2).spacing([24.0, 10.0]).show(ui, |ui| {
            name(ui, "Range");
            // Without a loop there is only the project to render.
            let options = [(Range::Project, "Whole project"), (Range::Loop, "Loop selection")];
            controls::segmented(ui, "render-range", &mut form.range, if has_loop { &options } else { &options[..1] });
            ui.end_row();
            name(ui, "Length");
            ui.horizontal(|ui| {
                ui.label(format_clock((end - start).max(0.0)).trim().to_string());
                let from = format!("from {} to {}", format_clock(start).trim(), format_clock(end).trim());
                ui.label(RichText::new(from).color(theme::c().dim));
            });
            ui.end_row();
            name(ui, "File type");
            controls::combo("render-type")
                .width(220.0)
                .selected_text(form.file_type.label())
                .show_ui(ui, |ui| {
                    for file_type in FileType::ALL.into_iter().filter(|t| t.available()) {
                        ui.selectable_value(&mut form.file_type, file_type, file_type.label());
                    }
                });
            ui.end_row();
            name(ui, "Quality");
            let quality = controls::combo("render-quality").width(220.0);
            match form.file_type {
                FileType::Wav => quality.selected_text(form.wav.label()).show_ui(ui, |ui| {
                    for wav in WavFormat::ALL {
                        ui.selectable_value(&mut form.wav, wav, wav.label());
                    }
                }),
                FileType::Flac => quality.selected_text(format!("{}-bit", form.flac_bits)).show_ui(ui, |ui| {
                    for bits in [16, 24] {
                        ui.selectable_value(&mut form.flac_bits, bits, format!("{bits}-bit"));
                    }
                }),
                FileType::Mp3 => quality.selected_text(format!("{} kbps", form.mp3_kbps)).show_ui(ui, |ui| {
                    for kbps in MP3_BIT_RATES {
                        ui.selectable_value(&mut form.mp3_kbps, kbps, format!("{kbps} kbps"));
                    }
                }),
            };
            ui.end_row();
            name(ui, "Sample rate");
            let format = form.format();
            let used = format.sample_rate_for(form.sample_rate);
            controls::combo("render-rate")
                .width(220.0)
                .selected_text(format!("{used} Hz"))
                .show_ui(ui, |ui| {
                    let mut rates = vec![44_100, 48_000, 88_200, 96_000, engine_rate];
                    if form.file_type == FileType::Mp3 {
                        rates = MP3_RATES.to_vec();
                    }
                    rates.retain(|&rate| format.sample_rate_for(rate) == rate);
                    rates.sort_unstable();
                    rates.dedup();
                    for rate in rates {
                        if ui.selectable_label(used == rate, format!("{rate} Hz")).clicked() {
                            form.sample_rate = rate;
                        }
                    }
                });
            ui.end_row();
            name(ui, "Effects");
            controls::check(ui, &mut form.tail, "Let reverb and delay ring out");
            ui.end_row();
        });
        if end <= start {
            ui.add_space(6.0);
            ui.label(RichText::new("There is nothing to render yet.").color(theme::c().dim));
        }
        controls::footer(ui, |ui| {
            go = ui.add_enabled(end > start, Btn::main("Render...")).clicked();
            cancel = ui.add(Btn::quiet("Cancel")).clicked();
        });
    });
    if cancel || modal.should_close() {
        return None;
    }
    if go {
        return match app.start_render(&form) {
            Some(job) => Some(Dialog::Rendering(job)),
            None => Some(Dialog::Render(form)),
        };
    }
    Some(Dialog::Render(form))
}

fn rendering(app: &mut App, ctx: &egui::Context, mut job: RenderJob) -> Option<Dialog> {
    if job.starting.is_some() {
        if job.cancel.load(Ordering::Relaxed) {
            return None;
        }
        app.continue_render(&mut job);
    }
    match job.done.try_recv() {
        Ok(Ok(message)) => {
            if message.contains("warning") {
                app.report_error(message);
            } else {
                app.info(message);
            }
            return None;
        }
        Ok(Err(error)) => {
            app.report_error(format!("Render failed: {error}"));
            return None;
        }
        Err(TryRecvError::Disconnected) => {
            app.report_error("Render failed unexpectedly.");
            return None;
        }
        Err(TryRecvError::Empty) => {}
    }
    let mut cancel = false;
    controls::modal(Id::unique("rendering")).show(ctx, |ui| {
        ui.set_width(360.0);
        if let Some(starting) = &mut job.starting {
            let heading = match starting.here.front() {
                Some(slot) => {
                    let name = slot.name.as_deref().unwrap_or(&slot.kind);
                    let number = starting.of - starting.here.len() + 1;
                    format!("Loading {name} ({number} of {})...", starting.of)
                }
                None => "Starting plugins...".to_string(),
            };
            starting.drawn = starting.drawn.saturating_add(1);
            ui.horizontal(|ui| {
                controls::busy(ui);
                ui.heading(heading);
            });
        } else {
            let done = f32::from_bits(job.progress.load(Ordering::Relaxed));
            ui.heading("Rendering...");
            ui.add_space(8.0);
            controls::progress(ui, 360.0, done);
            ui.label(RichText::new(format!("{:.0}%", done * 100.0)).color(theme::c().dim));
        }
        controls::footer(ui, |ui| cancel = ui.add(Btn::quiet("Cancel")).clicked());
    });
    if cancel {
        job.cancel.store(true, Ordering::Relaxed);
    }
    Some(Dialog::Rendering(job))
}

const SYSTEM_DEFAULT: &str = "System default";
/// ASIO buffer sizes to offer, in samples.
const BUFFER_SIZES: [u32; 6] = [32, 64, 128, 256, 512, 1024];

/// `unset` names the choice of no particular device.
fn device_picker(ui: &mut Ui, id: &str, choice: &mut Option<String>, names: &[String], unset: &str) -> egui::Response {
    controls::combo(id)
        .width(300.0)
        .selected_text(choice.as_deref().unwrap_or(unset))
        .show_ui(ui, |ui| {
            ui.selectable_value(choice, None, unset);
            for name in names {
                ui.selectable_value(choice, Some(name.clone()), name);
            }
        })
        .response
}

/// Why the control panel button cannot be used, if it cannot. A driver draws
/// its panel only while it is loaded, and ASIO loads one driver at a time.
fn panel_unavailable(chosen: Option<&str>) -> Option<&'static str> {
    chosen.is_none().then_some("Choose a driver first.")
}

/// Whether the chosen driver has to be started before its panel can show.
fn panel_needs_the_driver_started(chosen: Option<&str>, running: Option<&str>) -> bool {
    chosen.is_some() && running != chosen
}

/// `running` is the ASIO driver in use. Returns whether its panel was asked for.
fn asio_rows(ui: &mut Ui, form: &mut AudioForm, drivers: &[String], running: Option<&str>) -> bool {
    name(ui, "ASIO driver");
    device_picker(ui, "asio-driver", &mut form.settings.asio_driver, drivers, "Choose a driver");
    ui.end_row();
    name(ui, "Buffer size");
    let size = |buffer: Option<u32>| match buffer {
        Some(samples) => format!("{samples} samples"),
        None => "The driver's own setting".to_string(),
    };
    controls::combo("asio-buffer")
        .width(300.0)
        .selected_text(size(form.settings.asio_buffer))
        .show_ui(ui, |ui| {
            for choice in std::iter::once(None).chain(BUFFER_SIZES.map(Some)) {
                ui.selectable_value(&mut form.settings.asio_buffer, choice, size(choice));
            }
        })
        .response
        .on_hover_text("Smaller means less delay, but too small makes the sound crackle.");
    ui.end_row();
    name(ui, "Driver settings");
    let unavailable = panel_unavailable(form.settings.asio_driver.as_deref());
    let start_first = panel_needs_the_driver_started(form.settings.asio_driver.as_deref(), running);
    let label = if start_first { "Start driver and open its panel..." } else { "Open control panel..." };
    let clicked = ui
        .add_enabled(unavailable.is_none(), Btn::soft(label))
        .on_hover_text(if start_first {
            "The driver is loaded first, with the driver and buffer chosen here, as Apply does. Its own settings window then opens."
        } else {
            "The driver's own settings window."
        })
        .on_disabled_hover_text(unavailable.unwrap_or_default())
        .clicked();
    ui.end_row();
    if unavailable.is_none() && form.settings.asio_buffer.is_some() {
        ui.label("");
        ui.label(RichText::new("The buffer size chosen here replaces the panel's.").color(theme::c().dim));
        ui.end_row();
    }
    clicked
}

/// Exclusive mode, and its buffer size when it is on.
fn exclusive_rows(ui: &mut Ui, settings: &mut crate::settings::Settings) {
    name(ui, "Mode");
    controls::check(ui, &mut settings.exclusive, "Exclusive (less delay)").on_hover_text(
        "Wren takes the devices for itself. Other programs cannot play through them while Wren is open.",
    );
    ui.end_row();
    if !settings.exclusive {
        return;
    }
    name(ui, "Buffer size");
    let size = |buffer: Option<u32>| match buffer {
        Some(samples) => format!("{samples} samples"),
        None => "The device's usual size".to_string(),
    };
    controls::combo("exclusive-buffer")
        .width(300.0)
        .selected_text(size(settings.exclusive_buffer))
        .show_ui(ui, |ui| {
            for choice in std::iter::once(None).chain(BUFFER_SIZES.map(Some)) {
                ui.selectable_value(&mut settings.exclusive_buffer, choice, size(choice));
            }
        })
        .response
        .on_hover_text("Smaller means less delay, but too small makes the sound crackle. The device may round it.");
    ui.end_row();
}

/// What is running now, and the delay its driver reports.
fn running_device(app: &App, ui: &mut Ui) {
    let (Some(io), Some(controller)) = (&app.audio.io, &app.audio.controller) else {
        if let Some(error) = &app.audio.error {
            ui.label(RichText::new(error).color(theme::c().warn));
        }
        return;
    };
    let shared = controller.shared();
    let frames = shared.buffer_frames();
    let delay = hearing::Reported::new(shared.latency(), frames, shared.monitor_queue(), io.sample_rate(), io.input_info().is_some());
    let driver = if io.is_asio() {
        "ASIO"
    } else if io.is_exclusive() {
        "Windows audio, exclusive mode"
    } else {
        "Windows audio, shared mode"
    };
    ui.label(controls::strong("In use now"));
    ui.add_space(4.0);
    egui::Grid::new("audio-facts").num_columns(2).min_row_height(18.0).spacing([24.0, 4.0]).show(ui, |ui| {
        let mut fact = |what: &str, value: String| {
            name(ui, what);
            ui.add(egui::Label::new(value).truncate());
            ui.end_row();
        };
        fact("Driver", driver.to_string());
        fact("Output", io.output_name().to_string());
        fact(
            "Input",
            match io.input_info() {
                Some((name, rate, channels)) => {
                    let channels = if channels == 1 { "1 channel".to_string() } else { format!("{channels} channels") };
                    format!("{name}, {rate} Hz, {channels}")
                }
                None => "Opens when a track is armed".to_string(),
            },
        );
        fact("Sample rate", format!("{} Hz", io.sample_rate()));
        fact("Buffer", format!("{frames} samples ({:.1} ms)", f64::from(frames) / f64::from(io.sample_rate()) * 1000.0));
        fact("Delay", delay.figures());
        let plugin_samples = shared.plugin_latency();
        if plugin_samples > 0 {
            fact("Plugins add", format!("{:.1} ms", plugin_samples as f64 / f64::from(io.sample_rate()) * 1000.0));
        }
    });
    let warn = |ui: &mut Ui, text: &str| {
        ui.add_space(4.0);
        ui.label(RichText::new(text).color(theme::c().warn));
    };
    if let Some((_, rate, _)) = io.input_info().filter(|i| i.1 != io.sample_rate()) {
        warn(ui, &hearing::Silence::Rates { input: rate, output: io.sample_rate() }.explain());
    }
    if app.audio.stalled() {
        warn(ui, "The driver has stopped asking for audio. Apply restarts it.");
    }
    if let Some(note) = io.note() {
        warn(ui, note);
    }
    ui.add_space(6.0);
    for note in [
        "The delay is the drivers' own figure, not a measurement.",
        "Wireless headphones add more. To play live, use wired ones on your interface.",
    ] {
        ui.label(RichText::new(note).size(12.0).color(theme::c().dim));
    }
}

/// The height of everything in the Audio settings but what scrolls, with some
/// space above and below the window.
const AROUND_AUDIO_FORM: f32 = 160.0;

fn audio_form(app: &mut App, ctx: &egui::Context, mut form: AudioForm) -> Option<Dialog> {
    let mut apply = false;
    let mut cancel = false;
    let mut open_panel = false;
    let mut calibrate = false;
    let running = app.audio.io.as_ref().filter(|io| io.is_asio()).map(|io| io.output_name().to_string());
    let looking = app.devices.poll();
    if looking {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
    let modal = controls::modal(Id::unique("audio-settings")).show(ctx, |ui| {
        ui.set_width(500.0);
        ui.heading("Audio settings");
        ui.add_space(6.0);
        // In a small window the settings scroll, and the heading and the
        // buttons stay in view.
        let room = ctx.content_rect().height() - AROUND_AUDIO_FORM;
        egui::ScrollArea::vertical().max_height(room.max(120.0)).auto_shrink([false, true]).show(ui, |ui| {
            egui::Grid::new("audio-grid").num_columns(2).spacing([24.0, 10.0]).show(ui, |ui| {
                name(ui, "Driver type");
                let options = [(false, "Windows audio"), (true, "ASIO (less delay)")];
                ui.add_enabled_ui(asio_supported(), |ui| {
                    controls::segmented(ui, "driver-type", &mut form.settings.use_asio, &options);
                })
                .response
                .on_disabled_hover_text("This build of Wren has no ASIO support.");
                ui.end_row();
                if form.settings.use_asio {
                    open_panel = asio_rows(ui, &mut form, &app.devices.asio_drivers.names, running.as_deref());
                } else {
                    let settings = &mut form.settings;
                    name(ui, "Output");
                    device_picker(ui, "output-device", &mut settings.output_device, &app.devices.outputs.names, SYSTEM_DEFAULT);
                    ui.end_row();
                    name(ui, "Input");
                    device_picker(ui, "input-device", &mut settings.input_device, &app.devices.inputs.names, SYSTEM_DEFAULT);
                    ui.end_row();
                    exclusive_rows(ui, settings);
                }
                name(ui, "MIDI inputs");
                super::midi_inputs::settings_rows(ui, &mut form.settings, &app.devices.midi_inputs.names);
                ui.end_row();
                name(ui, "Recording delay");
                let complete = !form.settings.use_asio || form.settings.asio_driver.is_some();
                calibrate = ui
                    .add_enabled(complete, Btn::soft("Calibrate..."))
                    .on_hover_text(
                        "Takes are lined up using the delay the driver reports. If they still land late or early, \
                         measure what is left with a cable, or set it by hand. Applies these settings first.",
                    )
                    .clicked();
                ui.end_row();
            });
            if looking {
                ui.label(RichText::new("Looking for devices...").color(theme::c().dim));
            }
            if let Some(error) = &form.panel_error {
                ui.label(RichText::new(error).color(theme::c().warn));
            }
            ui.add_space(10.0);
            controls::note(ui, |ui| running_device(app, ui));
            // This dialog is where ASIO is turned on and set up.
            if asio_supported() {
                ui.add_space(8.0);
                asio_logo(ui);
            }
        });
        controls::footer(ui, |ui| {
            let complete = !form.settings.use_asio || form.settings.asio_driver.is_some();
            apply = ui.add_enabled(complete, Btn::main("Apply")).clicked();
            cancel = ui.add(Btn::quiet("Cancel")).clicked();
        });
    });
    if cancel || modal.should_close() {
        return None;
    }
    if open_panel {
        // Outside the window's drawing, as some drivers do not return until
        // their panel is closed.
        // A driver that is not the one running is loaded first, with only the
        // driver and buffer chosen here: the rest of the form waits for Apply.
        if panel_needs_the_driver_started(form.settings.asio_driver.as_deref(), running.as_deref()) {
            app.settings.use_asio = true;
            app.settings.asio_driver = form.settings.asio_driver.clone();
            app.settings.asio_buffer = form.settings.asio_buffer;
            if let Err(e) = app.settings.save() {
                app.report_error(format!("Could not save settings: {e}"));
            }
            app.reopen_audio();
        }
        if let Some(io) = &app.audio.io {
            form.panel_error = io.open_control_panel().err().map(|e| e.to_string());
            form.panel_opened |= form.panel_error.is_none();
        } else if let Some(error) = &app.audio.error {
            form.panel_error = Some(error.clone());
        }
    }
    if !apply && !calibrate {
        return Some(Dialog::Audio(form));
    }
    // Reopening also picks up a sample rate changed in Windows since.
    let rates_differ = app.audio.io.as_ref().is_some_and(|io| io.input_info().is_some() && !io.can_monitor());
    let reopen = form.settings.output_choice() != app.settings.output_choice()
        || app.audio.io.is_none()
        || app.audio.stalled()
        || rates_differ
        || form.panel_opened;
    let new_input = !form.settings.use_asio && form.settings.input_device != app.settings.input_device;
    app.settings = form.settings;
    if let Err(e) = app.settings.save() {
        app.report_error(format!("Could not save settings: {e}"));
    }
    if reopen {
        app.reopen_audio();
    } else if new_input {
        // Reopened with the new device on the next frame if a track is armed.
        app.stop();
        if let (Some(io), Some(controller)) = (&mut app.audio.io, &mut app.audio.controller) {
            io.close_input(controller);
        }
    }
    calibrate.then(|| app.begin_calibration())
}

/// What the mouse does, and the keys that cannot be changed.
const FIXED_HELP: &[(&str, &str)] = &[
    ("Ctrl+C, X, V", "Copy, cut, paste at cursor"),
    ("Esc", "Clear loop selection"),
    ("Wheel", "Zoom"),
    ("Alt or Shift + wheel", "Scroll sideways"),
    ("Ctrl + wheel", "Track height"),
    ("Ctrl+Alt + wheel", "Scroll tracks"),
    ("Drag across empty lanes", "Select items in a box (Ctrl adds to the selection)"),
    ("Drag item", "Move it, with all that are selected (Ctrl copies, Alt slips the audio inside)"),
    ("Drag item edge", "Trim"),
    ("Alt + drag item's right edge", "Stretch: same audio, new speed"),
    ("Drag item top corner", "Fade in or out"),
    ("Drag item top edge", "Item volume"),
    ("Drag ruler", "Loop selection"),
    ("Drag across a take", "Play that part of it"),
    ("Click a take", "Play all of it there"),
    ("Drag across track headers", "Select tracks (Ctrl or Shift + click adds more)"),
    ("Drag a selected track's fader", "Volume of all the selected tracks"),
    ("Drag a track's name", "Move it, or drop it on a folder"),
    ("Click an automation lane", "Add a point"),
    ("Right-click an automation point", "Delete it"),
    ("Double-click a MIDI item", "Open the piano roll"),
    ("Piano roll: click", "Add a note (Ctrl+click selects more)"),
    ("Piano roll: drag a note", "Move it; its right end lengthens it"),
    ("Piano roll: drag empty space", "Select notes in a box"),
    ("Piano roll: right-click a note", "Delete it"),
    ("Piano roll: drag in the velocity lane", "How hard notes play"),
    ("Shift while dragging", "Ignore snap"),
    ("Practice: drag the tempo", "Change it quickly"),
];

fn help(keys: &Keymap, ctx: &egui::Context) -> Option<Dialog> {
    let mut close = false;
    let mut change = false;
    let modal = controls::modal(Id::unique("help")).show(ctx, |ui| {
        ui.set_width(560.0);
        ui.heading("Shortcuts and mouse");
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(430.0).auto_shrink([false, true]).show(ui, |ui| {
            egui::Grid::new("help-grid").min_row_height(18.0).num_columns(2).spacing([24.0, 9.0]).show(ui, |ui| {
                let mut row = |keys: &str, action: &str| {
                    ui.label(RichText::new(keys).font(theme::medium(12.0)));
                    ui.label(RichText::new(action).color(theme::c().dim));
                    ui.end_row();
                };
                for info in ACTIONS {
                    let mut bound = keys.all_text(info.action);
                    if bound.is_empty() {
                        continue;
                    }
                    if info.scope == Scope::Practice {
                        bound = format!("Practice: {bound}");
                    }
                    row(&bound, info.label);
                }
                for (keys, action) in FIXED_HELP {
                    row(keys, action);
                }
            });
        });
        controls::footer(ui, |ui| {
            close = ui.add(Btn::main("Close")).clicked();
            change = ui.add(Btn::quiet("Change shortcuts...")).clicked();
        });
    });
    if change {
        return Some(Dialog::Shortcuts(Default::default()));
    }
    (!close && !modal.should_close()).then_some(Dialog::Help)
}

/// The item properties window (F2 or double-click).
pub(super) fn properties(app: &mut App, ctx: &egui::Context) {
    let Some(id) = app.properties else { return };
    if app.session.project.clip(id).is_none() {
        app.properties = None;
        return;
    }
    let mut open = true;
    controls::window("Item properties")
        .id(Id::unique("item-properties"))
        .default_pos([420.0, 160.0])
        .show(ctx, |ui| {
            controls::title(ui, "Item properties", 380.0, &mut open);
            property_fields(app, ui, id);
        });
    if !open {
        app.properties = None;
    }
}

fn property_fields(app: &mut App, ui: &mut Ui, id: ClipId) {
    let Some(mut clip) = app.session.project.clip(id).cloned() else { return };
    let media = clip.source.media().and_then(|m| app.session.project.media(m));
    let file = media.map(|m| m.path.display().to_string()).unwrap_or_default();
    // The file, its channel count and how they are mixed, if it has a choice.
    let channels = media.and_then(|m| {
        let count = app.audio.library.get(&m.path)?.file_channels;
        (count > 2).then(|| (m.path.clone(), count, m.mix_down))
    });
    let (mut end, mut fade_in, mut fade_out) = (clip.end(), clip.fade_in, clip.fade_out);
    // Fades an older version left on a MIDI item are not heard.
    if clip.is_midi() && !clip.fades_notes {
        (fade_in, fade_out) = (0.0, 0.0);
    }
    let fade_rows = |app: &mut App, ui: &mut Ui, fade_in: &mut f64, fade_out: &mut f64| {
        name(ui, "Fade in");
        if ui.add(seconds(fade_in)).changed() {
            app.session.project.set_clip_fades(id, Some(*fade_in), None);
        }
        ui.end_row();
        name(ui, "Fade out");
        if ui.add(seconds(fade_out)).changed() {
            app.session.project.set_clip_fades(id, None, Some(*fade_out));
        }
        ui.end_row();
    };
    let start = clip.start;
    fn seconds(v: &mut f64) -> egui::DragValue<'_> {
        egui::DragValue::new(v).speed(0.01).fixed_decimals(3).suffix(" s").range(0.0..=1.0e6)
    }
    let mut changed_end = false;
    let mut open_piano = false;
    egui::Grid::new("properties-grid").num_columns(2).spacing([24.0, 9.0]).show(ui, |ui| {
        // Every field is as wide as the next.
        ui.spacing_mut().interact_size.x = 96.0;
        name(ui, "Name");
        if ui.add(egui::TextEdit::singleline(&mut clip.name).desired_width(240.0)).changed() {
            if let Some(c) = app.session.project.clip_mut(id) {
                c.name = clip.name.clone();
            }
        }
        ui.end_row();
        name(ui, "Position");
        if ui.add(seconds(&mut clip.start)).changed() {
            if let Some(c) = app.session.project.clip_mut(id) {
                c.start = clip.start.max(0.0);
            }
        }
        ui.end_row();
        name(ui, "End");
        changed_end = ui.add(seconds(&mut end)).changed();
        ui.end_row();
        if clip.is_midi() {
            name(ui, "Notes");
            ui.horizontal(|ui| {
                ui.label(clip.notes.len().to_string());
                if ui.add(Btn::soft("Edit notes...")).clicked() {
                    open_piano = true;
                }
            });
            ui.end_row();
            name(ui, "Held notes");
            let mut held = clip.plays_held_notes;
            let switch = controls::check(ui, &mut held, "Play notes held over its start").on_hover_text(
                "A note that starts before the item's start and is still held there sounds from the start. \
                 Items made by earlier versions of Wren leave such notes out, as they did then.",
            );
            if switch.changed() {
                app.session.begin("Held notes");
                if let Some(c) = app.session.project.clip_mut(id) {
                    c.plays_held_notes = held;
                }
            }
            ui.end_row();
            super::arrange::speed_fields(app, ui, id, &clip);
            follow_row(app, ui, id, &clip);
            fade_rows(app, ui, &mut fade_in, &mut fade_out);
            return;
        }
        name(ui, "Volume");
        let gain = egui::DragValue::new(&mut clip.gain_db).range(-60.0..=ld_core::MAX_CLIP_GAIN_DB).speed(0.1).suffix(" dB");
        if ui.add(gain).changed() {
            if let Some(c) = app.session.project.clip_mut(id) {
                c.gain_db = clip.gain_db;
            }
        }
        ui.end_row();
        super::arrange::speed_fields(app, ui, id, &clip);
        follow_row(app, ui, id, &clip);
        fade_rows(app, ui, &mut fade_in, &mut fade_out);
        if let Some((path, count, mut mix_down)) = channels {
            name(ui, "Channels");
            let choice = controls::check(ui, &mut mix_down, &format!("Mix all {count} to stereo"))
                .on_hover_text("Off plays the first two. This applies to every item using this file.");
            if choice.changed() {
                app.session.set_mix_down(&[path], mix_down);
            }
            ui.end_row();
        }
        name(ui, "Source offset");
        ui.label(format!("{:.3} s", clip.offset));
        ui.end_row();
        name(ui, "File");
        // The window is as wide as its title.
        ui.scope(|ui| {
            ui.set_max_width(260.0);
            controls::path(ui, &file, 12.0, theme::c().dim);
        });
        ui.end_row();
    });
    if changed_end && end > start {
        app.session.project.trim_clip_end(id, end);
    }
    if open_piano {
        super::piano::open(app, id);
    }
}

/// Whether the item keeps its beats when the tempo changes, for a two-column
/// grid.
fn follow_row(app: &mut App, ui: &mut Ui, id: ClipId, clip: &ld_core::Clip) {
    name(ui, "Tempo");
    let mut follows = clip.follows_tempo;
    let how = if clip.is_midi() { "its notes move with the beats" } else { "it plays faster or slower to fit" };
    let switch = controls::check(ui, &mut follows, "Follow tempo changes")
        .on_hover_text(format!("When the tempo changes, the item keeps its bars and beats: {how}."));
    if switch.changed() {
        app.session.begin("Follow tempo changes");
        if let Some(c) = app.session.project.clip_mut(id) {
            c.follows_tempo = follows;
        }
    }
    ui.end_row();
}

#[cfg(test)]
mod tests {
    #[test]
    fn save_and_render_start_in_the_projects_folder() {
        let folder = std::env::temp_dir();
        assert_eq!(super::save_folder(Some(&folder.join("song.wren"))), folder);
        // Never saved, or its folder has gone: Wren's own folder.
        let gone = folder.join("wren-no-such-folder").join("song.wren");
        assert_eq!(super::save_folder(Some(&gone)), super::documents_dir());
        assert_eq!(super::save_folder(None), super::documents_dir());

        // A mix goes beside the folders of a project that has them.
        let root = folder.join(format!("wren-render-{}", std::process::id()));
        let file = ld_core::home::create(&root).unwrap();
        assert_eq!((super::save_folder(Some(&file)), super::render_folder(Some(&file))), (root.join("Saves"), root.clone()));
        ld_core::home::remove_if_empty(&root);
    }

    use super::{panel_needs_the_driver_started, panel_unavailable};

    #[test]
    fn a_driver_that_is_not_running_is_started_to_show_its_panel() {
        assert_eq!(panel_unavailable(Some("Interface")), None);
        assert!(panel_unavailable(None).is_some(), "nothing chosen, nothing to start");
        assert!(!panel_needs_the_driver_started(Some("Interface"), Some("Interface")));
        assert!(panel_needs_the_driver_started(Some("Interface"), None), "Windows audio, or a failed start");
        assert!(panel_needs_the_driver_started(Some("Other"), Some("Interface")), "chosen but not applied");
        assert!(!panel_needs_the_driver_started(None, Some("Interface")));
    }
}
