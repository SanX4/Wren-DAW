//! Dialogs and the file operations behind them.

use super::{App, theme};
use crate::demo;
use crate::session::Session;
use crate::settings::{Settings, documents_dir};
use eframe::egui::{self, Id, RichText, Ui};
use ld_core::persist::{self, PROJECT_EXTENSION, PROJECT_EXTENSIONS};
use ld_core::time::format_clock;
use ld_core::ClipId;
use ld_engine::device::{asio_driver_names, asio_supported, input_device_names, output_device_names};
use ld_engine::render::{RenderOptions, prepare};
use ld_media::{WavFormat, write_wav};
use std::path::PathBuf;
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
    format: WavFormat,
    sample_rate: u32,
    tail: bool,
}

pub(super) struct RenderJob {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    done: Receiver<Result<String, String>>,
}

impl Drop for RenderJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(super) struct AudioForm {
    settings: Settings,
    outputs: Vec<String>,
    inputs: Vec<String>,
    asio_drivers: Vec<String>,
}

pub(super) enum Dialog {
    Unsaved(Pending),
    Render(RenderForm),
    Rendering(RenderJob),
    Audio(AudioForm),
    Help,
    About,
    /// At startup: whether to open the project from last time.
    Reopen(PathBuf),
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

    fn perform(&mut self, action: Pending, ctx: &egui::Context) {
        match action {
            Pending::New => self.replace_session(Session::new()),
            Pending::Open(path) => {
                let path = path.or_else(|| {
                    rfd::FileDialog::new()
                        .add_filter("Wren project", PROJECT_EXTENSIONS)
                        .pick_file()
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
        self.capture_plugins();
        self.session.checkpoint();
        if self.session.is_dirty() || self.recording_from.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.stop();
            self.dialog = Some(Dialog::Unsaved(Pending::Quit));
        }
    }

    fn write_project(&mut self, path: PathBuf) -> bool {
        if persist::uses_file(&self.session.project, &path) {
            self.report_error("That file is audio this project uses. Choose another name.");
            return false;
        }
        match persist::save(&self.session.project, &path) {
            Ok(()) => {
                self.info(format!("Saved {}", path.display()));
                self.session.mark_saved(path);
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
            Some(path) => self.write_project(path),
            None => self.save_as(),
        }
    }

    pub(super) fn save_as(&mut self) -> bool {
        self.capture_plugins();
        self.session.checkpoint();
        // Offers the new extension even for a project opened as `.ldaw`.
        let stem = self.session.path.as_deref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned());
        let name = format!("{}.{PROJECT_EXTENSION}", stem.as_deref().unwrap_or("Untitled"));
        let Some(mut path) = rfd::FileDialog::new()
            .add_filter("Wren project", &[PROJECT_EXTENSION])
            .set_file_name(name)
            .save_file()
        else {
            return false;
        };
        if path.extension().is_none() {
            path.set_extension(PROJECT_EXTENSION);
        }
        self.write_project(path)
    }

    /// Imports at the edit cursor onto the selected track.
    pub(super) fn pick_and_import(&mut self) {
        let files = rfd::FileDialog::new()
            .add_filter("Audio files", ld_media::IMPORT_EXTENSIONS)
            .pick_files();
        if let Some(files) = files {
            self.import_files(files, self.session.selected_track, self.session.cursor);
        }
    }

    pub(super) fn open_render_dialog(&mut self) {
        let looped = self.session.project.loop_enabled && self.session.project.loop_region.is_some();
        self.dialog = Some(Dialog::Render(RenderForm {
            range: if looped { Range::Loop } else { Range::Project },
            format: WavFormat::Pcm24,
            sample_rate: self.audio.rate(),
            tail: true,
        }));
    }

    pub(super) fn open_audio_settings(&mut self) {
        self.dialog = Some(Dialog::Audio(AudioForm {
            settings: self.settings.clone(),
            outputs: output_device_names(),
            inputs: input_device_names(),
            asio_drivers: asio_driver_names(),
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
        let mut path = rfd::FileDialog::new()
            .add_filter("WAV audio", &["wav"])
            .set_file_name(format!("{name}.wav"))
            .save_file()?;
        if path.extension().is_none() {
            path.set_extension("wav");
        }
        // Overwriting a file the project plays would destroy the source audio.
        if persist::uses_file(&self.session.project, &path) {
            self.report_error("That file is part of this project. Choose another name.");
            return None;
        }
        let (start, end) = self.render_range(form.range);
        let options = RenderOptions { start, end, include_tail: form.tail, sample_rate: form.sample_rate };
        let format = form.format;
        // The export gets its own plugin instances, with the settings of the
        // ones being heard. They are created here, on the main thread.
        self.capture_plugins();
        let mut offline = self.plugins.offline();
        let prepared = prepare(&self.session.project, &self.audio.library, options, &mut offline);
        let problems = offline.problems().join(" ");
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(e) => {
                self.report_error(format!("Render failed: {e}. {problems}"));
                return None;
            }
        };
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, done) = channel();
        let (shown, stop) = (progress.clone(), cancel.clone());
        std::thread::spawn(move || {
            let result = prepared.run(|fraction| {
                shown.store(fraction.to_bits(), Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            })
            .map_err(|e| e.to_string())
            .and_then(|rendered| {
                write_wav(&path, &rendered.audio, format).map_err(|e| e.to_string())?;
                let mut message = format!("Rendered {}", path.display());
                if rendered.peak > 1.0 && format != WavFormat::Float32 {
                    let over = ld_dsp::util::gain_to_db(rendered.peak);
                    message = format!("{message} - warning: clipped, the mix peaks {over:+.1} dB over full scale");
                }
                Ok(message)
            });
            let _ = sender.send(result);
        });
        Some(RenderJob { progress, cancel, done })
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
        Dialog::Help => help(ctx),
        Dialog::About => about(ctx),
        Dialog::Reopen(path) => reopen(app, ctx, path),
    };
}

/// Where the program and its source code are published.
const HOME_PAGE: &str = "https://github.com/SanX4/Wren-DAW";
const LOGO_WIDTH: f32 = 130.0;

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
            ui.add(egui::Image::new((texture.id(), size))).on_hover_text(notice);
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

/// The version, the licence and the credits.
fn about(ctx: &egui::Context) -> Option<Dialog> {
    let mut close = false;
    let modal = egui::Modal::new(Id::unique("about")).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.heading(concat!("Wren ", env!("CARGO_PKG_VERSION")));
        ui.label("A small multitrack studio and practice room for guitarists.");
        ui.add_space(8.0);
        ui.label(
            "Copyright \u{a9} 2026 SanX4. Wren is free software: you may share and change it under the \
             GNU General Public License, version 3. It comes with no warranty. The licence is in the \
             file LICENSE.",
        );
        ui.hyperlink(HOME_PAGE);
        ui.add_space(8.0);
        let small = |text: &str| RichText::new(text).size(11.0).color(theme::TEXT_DIM);
        ui.label(small(
            "VST\u{ae} 3 plugin hosting is built on code from SoundCraft (MIT or Apache-2.0). Other \
             libraries and their licences are listed in THIRD-PARTY-LICENSES.txt. VST is a registered \
             trademark of Steinberg Media Technologies GmbH.",
        ));
        ui.label(small(
            "The guitarists quoted and pictured in Practice have no connection with Wren and have not \
             endorsed it.",
        ));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            vst_logo(ui);
            if asio_supported() {
                ui.add_space(8.0);
                asio_logo(ui);
            }
        });
        ui.add_space(8.0);
        close = ui.button("Close").clicked();
    });
    (!close && !modal.should_close()).then_some(Dialog::About)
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
                return None;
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
            ui.label("Format");
            egui::ComboBox::from_id_salt("render-format")
                .selected_text(form.format.label())
                .show_ui(ui, |ui| {
                    for format in WavFormat::ALL {
                        ui.selectable_value(&mut form.format, format, format.label());
                    }
                });
            ui.end_row();
            ui.label("Sample rate");
            egui::ComboBox::from_id_salt("render-rate")
                .selected_text(format!("{} Hz", form.sample_rate))
                .show_ui(ui, |ui| {
                    let mut rates = vec![44_100, 48_000, 88_200, 96_000, engine_rate];
                    rates.sort_unstable();
                    rates.dedup();
                    for rate in rates {
                        ui.selectable_value(&mut form.sample_rate, rate, format!("{rate} Hz"));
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

fn rendering(app: &mut App, ctx: &egui::Context, job: RenderJob) -> Option<Dialog> {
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
        ui.heading("Rendering...");
        ui.add(egui::ProgressBar::new(f32::from_bits(job.progress.load(Ordering::Relaxed))).show_percentage());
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
fn device_picker(ui: &mut Ui, id: &str, choice: &mut Option<String>, names: &[String], unset: &str) {
    egui::ComboBox::from_id_salt(id)
        .width(300.0)
        .selected_text(choice.as_deref().unwrap_or(unset))
        .show_ui(ui, |ui| {
            ui.selectable_value(choice, None, unset);
            for name in names {
                ui.selectable_value(choice, Some(name.clone()), name);
            }
        });
}

fn asio_rows(ui: &mut Ui, form: &mut AudioForm) {
    ui.label("ASIO driver");
    device_picker(ui, "asio-driver", &mut form.settings.asio_driver, &form.asio_drivers, "Choose a driver");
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
    let (input_latency, output_latency) = shared.latency();
    let frames = shared.buffer_frames();
    ui.label(format!(
        "Running: {} at {} Hz, {frames} samples per buffer ({:.1} ms)",
        io.output_name(),
        io.sample_rate(),
        f64::from(frames) / f64::from(io.sample_rate()) * 1000.0
    ));
    match io.input_info() {
        Some((name, rate, channels)) => {
            ui.label(format!("Input: {name} at {rate} Hz, {channels} channel(s)"));
            ui.label(format!(
                "Reported latency: input {:.1} ms + output {:.1} ms = {:.1} ms",
                input_latency * 1000.0,
                output_latency * 1000.0,
                (input_latency + output_latency) * 1000.0
            ));
        }
        None => {
            ui.label(format!("Reported output latency: {:.1} ms", output_latency * 1000.0));
            ui.label("The input opens when a track is armed.");
        }
    }
    let plugin_samples = shared.plugin_latency();
    if plugin_samples > 0 {
        let ms = plugin_samples as f64 / f64::from(io.sample_rate()) * 1000.0;
        ui.label(format!("Plugins add {ms:.1} ms."));
    }
    if let Some(note) = io.note() {
        ui.label(RichText::new(note).color(theme::SOLO));
    }
    let driver = if io.is_asio() { "ASIO." } else { "Windows audio (WASAPI, shared mode)." };
    ui.label(RichText::new(format!("In use: {driver}")).color(theme::TEXT_DIM));
}

fn audio_form(app: &mut App, ctx: &egui::Context, mut form: AudioForm) -> Option<Dialog> {
    let mut apply = false;
    let mut cancel = false;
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
                asio_rows(ui, &mut form);
            } else {
                let settings = &mut form.settings;
                ui.label("Output");
                device_picker(ui, "output-device", &mut settings.output_device, &form.outputs, SYSTEM_DEFAULT);
                ui.end_row();
                ui.label("Input");
                device_picker(ui, "input-device", &mut settings.input_device, &form.inputs, SYSTEM_DEFAULT);
                ui.end_row();
            }
            ui.label("Recording offset");
            ui.add(
                egui::DragValue::new(&mut form.settings.record_offset_ms)
                    .range(-500.0..=500.0)
                    .speed(0.5)
                    .suffix(" ms"),
            )
            .on_hover_text("Latency is compensated from what the driver reports. If takes still land late, raise this.");
            ui.end_row();
        });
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
    if !apply {
        return Some(Dialog::Audio(form));
    }
    let reopen = form.settings.output_choice() != app.settings.output_choice() || app.audio.io.is_none();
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
    None
}

const SHORTCUTS: &[(&str, &str)] = &[
    ("Space", "Play / stop"),
    ("Enter", "Pause"),
    ("Ctrl+R", "Record armed tracks"),
    ("R", "Loop playback on or off"),
    ("Home or W, End", "Go to start, go to end"),
    ("S", "Split items at the edit cursor"),
    ("Delete", "Delete selected items"),
    ("Ctrl+D", "Duplicate selected items"),
    ("Ctrl+C, X, V", "Copy, cut, paste at cursor"),
    ("Ctrl+Z, Ctrl+Y", "Undo, redo"),
    ("Ctrl+T", "New track"),
    ("Ctrl+M", "Show or hide the mixer"),
    ("M", "Add marker"),
    ("Insert or Ctrl+I", "Insert audio files"),
    ("Ctrl+Alt+R", "Render to file"),
    ("F2", "Item properties"),
    ("Esc", "Clear loop selection"),
    ("Wheel", "Zoom"),
    ("Alt or Shift + wheel", "Scroll sideways"),
    ("Ctrl + wheel", "Track height"),
    ("Ctrl+Alt + wheel", "Scroll tracks"),
    ("Drag item", "Move (Ctrl copies, Alt slips the audio inside)"),
    ("Drag item edge", "Trim"),
    ("Drag item top corner", "Fade in or out"),
    ("Drag item top edge", "Item volume"),
    ("Drag ruler or empty lane", "Loop selection"),
    ("Shift while dragging", "Ignore snap"),
    ("Ctrl+P", "Switch between Arrange and Practice"),
    ("Practice: Space", "Start or stop the click"),
    ("Practice: + / − or ↑ / ↓", "Tempo up or down by 1 BPM"),
    ("Practice: T", "Tap the tempo"),
    ("Practice: drag the tempo", "Change it quickly"),
];

fn help(ctx: &egui::Context) -> Option<Dialog> {
    let mut close = false;
    let modal = egui::Modal::new(Id::unique("help")).show(ctx, |ui| {
        ui.set_width(470.0);
        ui.heading("Shortcuts and mouse");
        egui::ScrollArea::vertical().max_height(430.0).show(ui, |ui| {
            egui::Grid::new("help-grid").num_columns(2).striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                for (keys, action) in SHORTCUTS {
                    ui.label(RichText::new(*keys).monospace());
                    ui.label(*action);
                    ui.end_row();
                }
            });
        });
        ui.add_space(8.0);
        close = ui.button("Close").clicked();
    });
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
    let file = clip
        .source
        .media()
        .and_then(|m| app.session.project.media(m))
        .map(|m| m.path.display().to_string())
        .unwrap_or_default();
    let (mut end, mut fade_in, mut fade_out) = (clip.end(), clip.fade_in, clip.fade_out);
    let start = clip.start;
    fn seconds(v: &mut f64) -> egui::DragValue<'_> {
        egui::DragValue::new(v).speed(0.01).fixed_decimals(3).suffix(" s").range(0.0..=1.0e6)
    }
    let mut changed_end = false;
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
        ui.label("Volume");
        let gain = egui::DragValue::new(&mut clip.gain_db).range(-60.0..=24.0).speed(0.1).suffix(" dB");
        if ui.add(gain).changed() {
            if let Some(c) = app.session.project.clip_mut(id) {
                c.gain_db = clip.gain_db;
            }
        }
        ui.end_row();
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
}
