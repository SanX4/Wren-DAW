//! Dialogs and the file operations behind them.

use super::shortcuts::{self, ACTIONS, Keymap, Scope};
use super::{App, autosave, files, hearing, theme};
use crate::demo;
use crate::session::Session;
use crate::update::{self, HOME_PAGE};
use crate::settings::{Settings, documents_dir};
use eframe::egui::{self, Id, RichText, Ui};
use ld_core::persist::{self, PROJECT_EXTENSION, PROJECT_EXTENSIONS};
use ld_core::time::format_clock;
use ld_core::ClipId;
use ld_engine::device::asio_supported;
use ld_engine::render::{RenderOptions, export_project, prepare};
use ld_media::{ExportFormat, FileType, MP3_BIT_RATES, MP3_RATES, WavFormat, write_audio};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{SystemTime, UNIX_EPOCH};

/// An action that would discard the current project.
#[derive(Clone)]
pub(super) enum Pending {
    New,
    Open(Option<PathBuf>),
    Demo,
    Quit,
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

/// Where Save as and Render start: the project's own folder, or `Documents\Wren`
/// for one never saved. Left to itself, Windows starts where any Wren dialog
/// was last, which can be another song's folder, with its own `Untitled.wren`.
fn save_folder(project: Option<&Path>) -> PathBuf {
    match project.and_then(Path::parent).filter(|f| f.is_dir()) {
        Some(folder) => folder.to_path_buf(),
        None => {
            let folder = documents_dir();
            let _ = std::fs::create_dir_all(&folder);
            folder
        }
    }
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
    settings: Settings,
    /// The driver's control panel was shown, so Apply starts the driver again
    /// in case it did not ask for that itself.
    panel_opened: bool,
    panel_error: Option<String>,
}

pub(super) enum Dialog {
    Unsaved(Pending),
    Render(RenderForm),
    Rendering(RenderJob),
    Audio(AudioForm),
    /// Setting and measuring the recording delay.
    Calibrate(super::calibrate::CalibrateForm),
    /// A meter for every input channel.
    Levels(super::levels::LevelsForm),
    Help,
    About,
    /// Whether there is a newer version.
    Update,
    /// At startup: whether to open the project from last time.
    Reopen(PathBuf),
    /// At startup: whether to bring back work that was never saved.
    Recover(autosave::Offer),
    /// After importing files with more than two channels: which to play.
    Channels(Vec<(PathBuf, u16)>),
    Shortcuts(shortcuts::Form),
    /// Copying audio into the project folder, before saving.
    Collecting(files::CollectJob),
    /// Files the project cannot find.
    Missing(files::MissingForm),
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
            Pending::New => self.replace_session(Session::new()),
            Pending::Open(path) => {
                let path = path.or_else(|| {
                    let mut picker = rfd::FileDialog::new().add_filter("Wren project", PROJECT_EXTENSIONS);
                    // Without a saved project, Windows starts where it was last.
                    if let Some(folder) = self.session.path.as_deref().and_then(Path::parent).filter(|f| f.is_dir()) {
                        picker = picker.set_directory(folder);
                    }
                    picker.pick_file()
                });
                if let Some(path) = path {
                    self.load_project(&path);
                }
            }
            Pending::Demo => {
                let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let folder = documents_dir().join(format!("Demo-{stamp}"));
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
        }
    }

    pub(super) fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.allow_close {
            return;
        }
        // A save under way finishes first.
        if matches!(self.dialog, Some(Dialog::Collecting(_))) {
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
        if persist::uses_file(&self.session.project, &path) {
            self.report_error("That file is audio this project uses. Choose another name.");
            return false;
        }
        let moved = self.session.path.as_deref().and_then(Path::parent) != path.parent();
        if collect || (moved && !self.settings.link_imports) {
            if let Some(job) = self.start_collect(&path) {
                self.dialog = Some(Dialog::Collecting(job));
                return false;
            }
        }
        self.store_project(path)
    }

    pub(super) fn store_project(&mut self, path: PathBuf) -> bool {
        match persist::save(&self.session.project, &path) {
            Ok(()) => {
                self.info(format!("Saved {}", path.display()));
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

    /// Returns whether the project is now on disk.
    pub(super) fn save(&mut self) -> bool {
        self.capture_plugins();
        self.session.checkpoint();
        match self.session.path.clone() {
            Some(path) => self.write_project(path, false),
            None => self.save_as(),
        }
    }

    pub(super) fn save_as(&mut self) -> bool {
        self.pick_and_save(false)
    }

    fn pick_and_save(&mut self, collect: bool) -> bool {
        self.capture_plugins();
        self.session.checkpoint();
        // Offers the new extension even for a project opened as `.ldaw`.
        let stem = self.session.path.as_deref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned());
        let name = format!("{}.{PROJECT_EXTENSION}", stem.as_deref().unwrap_or("Untitled"));
        let Some(mut path) = rfd::FileDialog::new()
            .add_filter("Wren project", &[PROJECT_EXTENSION])
            .set_directory(save_folder(self.session.path.as_deref()))
            .set_file_name(name)
            .save_file()
        else {
            return false;
        };
        if path.extension().is_none() {
            path.set_extension(PROJECT_EXTENSION);
        }
        self.write_project(path, collect)
    }

    /// Copies every outside file the project plays into its folder, and saves.
    /// A project with no folder yet is saved to one first.
    pub(super) fn collect_files(&mut self) {
        self.capture_plugins();
        self.session.checkpoint();
        let Some(path) = self.session.path.clone() else {
            self.pick_and_save(true);
            return;
        };
        self.collect_into(path);
    }

    fn collect_into(&mut self, path: PathBuf) {
        let project = &self.session.project;
        let folder = path.parent().unwrap_or(Path::new(""));
        if ld_core::files::outside(project, folder).is_empty() {
            match ld_core::files::missing(project).len() {
                0 => self.info("All the audio is in the project's audio folder already."),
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
            .set_directory(save_folder(self.session.path.as_deref()))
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
        let (start, end) = self.render_range(form.range);
        let sample_rate = format.sample_rate_for(form.sample_rate);
        let options = RenderOptions { start, end, include_tail: form.tail, sample_rate };
        // The export gets its own plugin instances, with the settings of the
        // ones being heard. Those in helper processes start on other threads,
        // so the window keeps going while they load.
        self.capture_plugins();
        let project = self.session.project.clone();
        let slots: Vec<ld_core::FxSlot> = export_project(&project).fx_slots().cloned().collect();
        let plugins = self.plugins.start_offline(&slots, self.audio.rate());
        let (sender, done) = channel();
        let mut job = RenderJob {
            progress: Arc::new(AtomicU32::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
            done,
            starting: Some(Starting { plugins, project, options, path, format, sender }),
        };
        // Without plugins in helpers there is nothing to wait for.
        self.continue_render(&mut job);
        Some(job)
    }

    /// Once the export's plugins have started, makes the rest of them here
    /// (those that run inside Wren can only be made on this thread) and renders
    /// on a worker thread.
    fn continue_render(&mut self, job: &mut RenderJob) {
        let Some(ready) = job.starting.as_ref().and_then(|s| s.plugins.ready()) else { return };
        let Some(Starting { project, options, path, format, sender, .. }) = job.starting.take() else { return };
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
        std::thread::spawn(move || {
            let began = std::time::Instant::now();
            let result = prepared.run(|fraction| {
                shown.store(fraction.to_bits(), Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            })
            .map_err(|e| e.to_string())
            .and_then(|rendered| {
                write_audio(&path, &rendered.audio, format).map_err(|e| e.to_string())?;
                let took = began.elapsed().as_secs_f64();
                let mut message = format!("Rendered {} in {took:.1} s", path.display());
                if rendered.peak > 1.0 && format.clips() {
                    let over = ld_dsp::util::gain_to_db(rendered.peak);
                    message = format!("{message} - warning: clipped, the mix peaks {over:+.1} dB over full scale");
                }
                Ok(message)
            });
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
        Dialog::Render(form) => render_form(app, ctx, form),
        Dialog::Rendering(job) => rendering(app, ctx, job),
        Dialog::Audio(form) => audio_form(app, ctx, form),
        Dialog::Calibrate(form) => super::calibrate::show(app, ctx, form),
        Dialog::Levels(form) => super::levels::show(app, ctx, form),
        Dialog::Help => help(&app.keys, ctx),
        Dialog::About => about(app, ctx),
        Dialog::Update => super::updates::window(app, ctx),
        Dialog::Reopen(path) => reopen(app, ctx, path),
        Dialog::Recover(offer) => autosave::show(app, ctx, offer),
        Dialog::Channels(files) => channels(app, ctx, files),
        Dialog::Shortcuts(form) => shortcuts::show(app, ctx, form),
        Dialog::Collecting(job) => files::collecting(app, ctx, job),
        Dialog::Missing(form) => files::missing_files(app, ctx, form),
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
        egui::Frame::NONE.fill(egui::Color32::WHITE).inner_margin(4.0).show(ui, |ui| {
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
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(RichText::new(title).strong());
    ui.add_space(2.0);
}

/// The version, the licence and the credits.
fn about(app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
    let mut close = false;
    let modal = egui::Modal::new(Id::unique("about")).show(ctx, |ui| {
        ui.set_width(380.0);
        let dim = |text: &str| RichText::new(text).color(theme::TEXT_DIM);
        let small = |text: &str| RichText::new(text).size(11.0).color(theme::TEXT_DIM);
        ui.heading(concat!("Wren ", env!("CARGO_PKG_VERSION")));
        ui.label(dim("A multitrack studio and practice room for guitarists"));
        ui.add_space(8.0);
        egui::Grid::new("about-facts").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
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

        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            close = ui.button("Close").clicked();
        });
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
    let modal = egui::Modal::new(Id::unique("channels")).show(ctx, |ui| {
        ui.set_width(420.0);
        ui.heading("More than two channels");
        ui.add_space(6.0);
        for (path, count) in files.iter().take(FILES_NAMED) {
            let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            ui.add(egui::Label::new(format!("{name}: {count} channels")).truncate());
        }
        if files.len() > FILES_NAMED {
            ui.label(format!("and {} more", files.len() - FILES_NAMED));
        }
        ui.add_space(6.0);
        ui.label(
            "Wren plays in stereo. It can mix all the channels together, turned down just enough that \
             they cannot clip, or play only the first two. The file is not changed, and you can switch \
             later in an item's properties (F2).",
        );
        ui.add_space(10.0);
        let mut mix = None;
        ui.horizontal(|ui| {
            if ui.button("Mix all channels to stereo").clicked() {
                mix = Some(true);
            }
            if ui.button("Keep the first two").clicked() {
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
    let modal = egui::Modal::new(Id::unique("reopen")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.heading("Open your last project?");
        ui.add_space(6.0);
        ui.label(RichText::new(&name).strong());
        ui.add(egui::Label::new(RichText::new(&place).size(11.0).color(theme::TEXT_DIM)).truncate())
            .on_hover_text(&place);
        ui.add_space(10.0);
        let mut open = None;
        ui.horizontal(|ui| {
            if ui.button("Open it").clicked() {
                open = Some(true);
            }
            if ui.button("Start a new project").clicked() {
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
    let modal = egui::Modal::new(Id::unique("unsaved")).show(ctx, |ui| {
        ui.set_width(360.0);
        ui.heading("Save changes?");
        ui.label("The current project has unsaved changes.");
        ui.add_space(10.0);
        let mut choice = None;
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                choice = Some(Choice::Save);
            }
            if ui.button("Discard changes").clicked() {
                choice = Some(Choice::Discard);
            }
            if ui.button("Cancel").clicked() {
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
                // One that is copying audio first carries on when it has.
                let mut next = app.dialog.take();
                if let Some(Dialog::Collecting(job)) = &mut next {
                    job.then = Some(action);
                }
                return next;
            }
            app.perform(action, ctx);
            app.dialog.take()
        }
    }
}

fn render_form(app: &mut App, ctx: &egui::Context, mut form: RenderForm) -> Option<Dialog> {
    let has_loop = app.session.project.loop_region.is_some();
    let engine_rate = app.audio.rate();
    let (start, end) = app.render_range(form.range);
    let mut go = false;
    let mut cancel = false;
    let modal = egui::Modal::new(Id::unique("render")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.heading("Render to file");
        ui.add_space(6.0);
        egui::Grid::new("render-grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.label("Range");
            ui.horizontal(|ui| {
                ui.radio_value(&mut form.range, Range::Project, "Whole project");
                ui.add_enabled_ui(has_loop, |ui| {
                    ui.radio_value(&mut form.range, Range::Loop, "Loop selection");
                });
            });
            ui.end_row();
            ui.label("Length");
            ui.label(format!("{}  to  {}", format_clock(start), format_clock(end)));
            ui.end_row();
            ui.label("File type");
            egui::ComboBox::from_id_salt("render-type")
                .width(220.0)
                .selected_text(form.file_type.label())
                .show_ui(ui, |ui| {
                    for file_type in FileType::ALL.into_iter().filter(|t| t.available()) {
                        ui.selectable_value(&mut form.file_type, file_type, file_type.label());
                    }
                });
            ui.end_row();
            ui.label("Quality");
            let quality = egui::ComboBox::from_id_salt("render-quality").width(220.0);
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
            ui.label("Sample rate");
            let format = form.format();
            let used = format.sample_rate_for(form.sample_rate);
            egui::ComboBox::from_id_salt("render-rate")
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
            ui.label("Effects");
            ui.checkbox(&mut form.tail, "Let reverb and delay ring out");
            ui.end_row();
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            go = ui.add_enabled(end > start, egui::Button::new("Render...")).clicked();
            cancel = ui.button("Cancel").clicked();
        });
        if end <= start {
            ui.label(RichText::new("There is nothing to render yet.").color(theme::TEXT_DIM));
        }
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
    egui::Modal::new(Id::unique("rendering")).show(ctx, |ui| {
        ui.set_width(320.0);
        if job.starting.is_some() {
            ui.heading("Starting plugins...");
            ui.add(egui::ProgressBar::new(0.0).animate(true));
        } else {
            ui.heading("Rendering...");
            ui.add(egui::ProgressBar::new(f32::from_bits(job.progress.load(Ordering::Relaxed))).show_percentage());
        }
        cancel = ui.button("Cancel").clicked();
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
    egui::ComboBox::from_id_salt(id)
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
/// its panel only while it is loaded, and ASIO loads one driver at a time, so
/// it has to be the one running.
fn panel_unavailable(chosen: Option<&str>, running: Option<&str>) -> Option<&'static str> {
    match chosen {
        None => Some("Choose a driver first."),
        Some(chosen) if running == Some(chosen) => None,
        Some(_) => Some("This driver is not running. Press Apply, then come back here."),
    }
}

/// `running` is the ASIO driver in use. Returns whether its panel was asked for.
fn asio_rows(ui: &mut Ui, form: &mut AudioForm, drivers: &[String], running: Option<&str>) -> bool {
    ui.label("ASIO driver");
    device_picker(ui, "asio-driver", &mut form.settings.asio_driver, drivers, "Choose a driver");
    ui.end_row();
    ui.label("Buffer size");
    let size = |buffer: Option<u32>| match buffer {
        Some(samples) => format!("{samples} samples"),
        None => "The driver's own setting".to_string(),
    };
    egui::ComboBox::from_id_salt("asio-buffer")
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
    ui.label("Driver settings");
    let unavailable = panel_unavailable(form.settings.asio_driver.as_deref(), running);
    let clicked = ui
        .add_enabled(unavailable.is_none(), egui::Button::new("Open control panel"))
        .on_hover_text("The driver's own settings window.")
        .on_disabled_hover_text(unavailable.unwrap_or_default())
        .clicked();
    ui.end_row();
    if unavailable.is_none() && form.settings.asio_buffer.is_some() {
        ui.label("");
        ui.label(RichText::new("The buffer size chosen here replaces the panel's.").color(theme::TEXT_DIM));
        ui.end_row();
    }
    clicked
}

/// Exclusive mode, and its buffer size when it is on.
fn exclusive_rows(ui: &mut Ui, settings: &mut crate::settings::Settings) {
    ui.label("Mode");
    ui.checkbox(&mut settings.exclusive, "Exclusive (less delay)").on_hover_text(
        "Wren takes the devices for itself. Other programs cannot play through them while Wren is open.",
    );
    ui.end_row();
    if !settings.exclusive {
        return;
    }
    ui.label("Buffer size");
    let size = |buffer: Option<u32>| match buffer {
        Some(samples) => format!("{samples} samples"),
        None => "The device's usual size".to_string(),
    };
    egui::ComboBox::from_id_salt("exclusive-buffer")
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
            ui.label(RichText::new(error).color(theme::SOLO));
        }
        return;
    };
    let shared = controller.shared();
    let frames = shared.buffer_frames();
    let delay = hearing::Reported::new(shared.latency(), frames, shared.monitor_queue(), io.sample_rate(), io.input_info().is_some());
    ui.label(format!(
        "Running: {} at {} Hz, {frames} samples per buffer ({:.1} ms)",
        io.output_name(),
        io.sample_rate(),
        f64::from(frames) / f64::from(io.sample_rate()) * 1000.0
    ));
    match io.input_info() {
        Some((name, rate, channels)) => {
            ui.label(format!("Input: {name} at {rate} Hz, {channels} channel(s)"));
            if rate != io.sample_rate() {
                let why = hearing::Silence::Rates { input: rate, output: io.sample_rate() };
                ui.label(RichText::new(why.explain()).color(theme::SOLO));
            }
            ui.label(delay.describe());
        }
        None => {
            ui.label(delay.describe());
            ui.label("The input opens when a track is armed.");
        }
    }
    let plugin_samples = shared.plugin_latency();
    if plugin_samples > 0 {
        let ms = plugin_samples as f64 / f64::from(io.sample_rate()) * 1000.0;
        ui.label(format!("Plugins add {ms:.1} ms."));
    }
    if app.audio.stalled() {
        ui.label(RichText::new("The driver has stopped asking for audio. Apply restarts it.").color(theme::SOLO));
    }
    if let Some(note) = io.note() {
        ui.label(RichText::new(note).color(theme::SOLO));
    }
    let driver = if io.is_asio() {
        "ASIO."
    } else if io.is_exclusive() {
        "Windows audio (WASAPI, exclusive mode)."
    } else {
        "Windows audio (WASAPI, shared mode)."
    };
    ui.label(RichText::new(format!("In use: {driver}")).color(theme::TEXT_DIM));
    ui.label(
        RichText::new(
            "These are the drivers' own figures, not a measurement. Wireless headphones add delay that \
             Wren cannot see: to play live, use wired headphones on your interface.",
        )
        .color(theme::TEXT_DIM),
    );
}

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
    let modal = egui::Modal::new(Id::unique("audio-settings")).show(ctx, |ui| {
        ui.set_width(450.0);
        ui.heading("Audio settings");
        ui.add_space(6.0);
        egui::Grid::new("audio-grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.label("Driver type");
            ui.horizontal(|ui| {
                ui.radio_value(&mut form.settings.use_asio, false, "Windows audio");
                ui.add_enabled_ui(asio_supported(), |ui| {
                    ui.radio_value(&mut form.settings.use_asio, true, "ASIO (less delay)")
                })
                .inner
                .on_disabled_hover_text("This build of Wren has no ASIO support.");
            });
            ui.end_row();
            if form.settings.use_asio {
                open_panel = asio_rows(ui, &mut form, &app.devices.asio_drivers.names, running.as_deref());
            } else {
                let settings = &mut form.settings;
                ui.label("Output");
                device_picker(ui, "output-device", &mut settings.output_device, &app.devices.outputs.names, SYSTEM_DEFAULT);
                ui.end_row();
                ui.label("Input");
                device_picker(ui, "input-device", &mut settings.input_device, &app.devices.inputs.names, SYSTEM_DEFAULT);
                ui.end_row();
                exclusive_rows(ui, settings);
            }
            ui.label("MIDI input");
            device_picker(ui, "midi-input", &mut form.settings.midi_input, &app.devices.midi_inputs.names, "None")
                .on_hover_text("A keyboard that plays armed tracks with an instrument");
            ui.end_row();
            ui.label("Recording delay");
            let complete = !form.settings.use_asio || form.settings.asio_driver.is_some();
            calibrate = ui
                .add_enabled(complete, egui::Button::new("Calibrate..."))
                .on_hover_text(
                    "Takes are lined up using the delay the driver reports. If they still land late or early, \
                     measure what is left with a cable, or set it by hand. Applies these settings first.",
                )
                .clicked();
            ui.end_row();
        });
        if looking {
            ui.label(RichText::new("Looking for devices...").color(theme::TEXT_DIM));
        }
        if let Some(error) = &form.panel_error {
            ui.label(RichText::new(error).color(theme::SOLO));
        }
        ui.add_space(8.0);
        running_device(app, ui);
        // This dialog is where ASIO is turned on and set up.
        if asio_supported() {
            ui.add_space(8.0);
            asio_logo(ui);
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let complete = !form.settings.use_asio || form.settings.asio_driver.is_some();
            apply = ui.add_enabled(complete, egui::Button::new("Apply")).clicked();
            cancel = ui.button("Cancel").clicked();
        });
    });
    if cancel || modal.should_close() {
        return None;
    }
    if open_panel {
        // Outside the window's drawing, as some drivers do not return until
        // their panel is closed.
        if let Some(io) = &app.audio.io {
            form.panel_error = io.open_control_panel().err().map(|e| e.to_string());
            form.panel_opened |= form.panel_error.is_none();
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
    ("Drag item", "Move (Ctrl copies, Alt slips the audio inside)"),
    ("Drag item edge", "Trim"),
    ("Alt + drag item's right edge", "Stretch: same audio, new speed"),
    ("Drag item top corner", "Fade in or out"),
    ("Drag item top edge", "Item volume"),
    ("Drag ruler or empty lane", "Loop selection"),
    ("Drag across a take", "Play that part of it"),
    ("Click a take", "Play all of it there"),
    ("Drag a track's header", "Move it, or drop it on a folder"),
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
    let modal = egui::Modal::new(Id::unique("help")).show(ctx, |ui| {
        ui.set_width(520.0);
        ui.heading("Shortcuts and mouse");
        egui::ScrollArea::vertical().max_height(430.0).show(ui, |ui| {
            egui::Grid::new("help-grid").num_columns(2).striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                let mut row = |keys: &str, action: &str| {
                    ui.label(RichText::new(keys).monospace());
                    ui.label(action);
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
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            change = ui.button("Change shortcuts...").clicked();
            close = ui.button("Close").clicked();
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
    egui::Window::new("Item properties")
        .id(Id::unique("item-properties"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_pos([420.0, 160.0])
        .show(ctx, |ui| property_fields(app, ui, id));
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
    let start = clip.start;
    fn seconds(v: &mut f64) -> egui::DragValue<'_> {
        egui::DragValue::new(v).speed(0.01).fixed_decimals(3).suffix(" s").range(0.0..=1.0e6)
    }
    let mut changed_end = false;
    let mut open_piano = false;
    egui::Grid::new("properties-grid").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
        ui.label("Name");
        if ui.add(egui::TextEdit::singleline(&mut clip.name).desired_width(240.0)).changed() {
            if let Some(c) = app.session.project.clip_mut(id) {
                c.name = clip.name.clone();
            }
        }
        ui.end_row();
        ui.label("Position");
        if ui.add(seconds(&mut clip.start)).changed() {
            if let Some(c) = app.session.project.clip_mut(id) {
                c.start = clip.start.max(0.0);
            }
        }
        ui.end_row();
        ui.label("End");
        changed_end = ui.add(seconds(&mut end)).changed();
        ui.end_row();
        if clip.is_midi() {
            ui.label("Notes");
            ui.horizontal(|ui| {
                ui.label(clip.notes.len().to_string());
                if ui.button("Edit notes...").clicked() {
                    open_piano = true;
                }
            });
            ui.end_row();
            return;
        }
        ui.label("Volume");
        let gain = egui::DragValue::new(&mut clip.gain_db).range(-60.0..=ld_core::MAX_CLIP_GAIN_DB).speed(0.1).suffix(" dB");
        if ui.add(gain).changed() {
            if let Some(c) = app.session.project.clip_mut(id) {
                c.gain_db = clip.gain_db;
            }
        }
        ui.end_row();
        super::arrange::speed_fields(app, ui, id, &clip);
        ui.label("Fade in");
        if ui.add(seconds(&mut fade_in)).changed() {
            app.session.project.set_clip_fades(id, Some(fade_in), None);
        }
        ui.end_row();
        ui.label("Fade out");
        if ui.add(seconds(&mut fade_out)).changed() {
            app.session.project.set_clip_fades(id, None, Some(fade_out));
        }
        ui.end_row();
        if let Some((path, count, mut mix_down)) = channels {
            ui.label("Channels");
            let choice = ui
                .checkbox(&mut mix_down, format!("Mix all {count} to stereo"))
                .on_hover_text("Off plays the first two. This applies to every item using this file.");
            if choice.changed() {
                app.session.set_mix_down(&[path], mix_down);
            }
            ui.end_row();
        }
        ui.label("Source offset");
        ui.label(format!("{:.3} s", clip.offset));
        ui.end_row();
        ui.label("File");
        ui.add(egui::Label::new(RichText::new(&file).size(11.0).color(theme::TEXT_DIM)).truncate())
            .on_hover_text(&file);
        ui.end_row();
    });
    if changed_end && end > start {
        app.session.project.trim_clip_end(id, end);
    }
    if open_piano {
        super::piano::open(app, id);
    }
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
    }

    use super::panel_unavailable;

    #[test]
    fn only_the_running_driver_offers_its_control_panel() {
        assert_eq!(panel_unavailable(Some("Interface"), Some("Interface")), None);
        assert!(panel_unavailable(None, Some("Interface")).is_some());
        assert!(panel_unavailable(Some("Interface"), None).is_some(), "Windows audio, or a failed start");
        assert!(panel_unavailable(Some("Other"), Some("Interface")).is_some(), "chosen but not applied");
    }
}
