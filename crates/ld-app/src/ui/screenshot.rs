//! Developer tool (feature `ui-test`): saves the window to a PNG and exits.
//! It captures only this window's own pixels, never the rest of the screen.
//!
//! `wren project.wren --screenshot out.png
//! [--show fx|plugin|mixer|takes|render|audio|levels|help|shortcuts|update|update-offer|update-download
//!     |update-ready|update-failed|practice|practice-running|practice-quote
//!     |automation|song|piano|properties|appearance|reopen|unsaved|missing|whats-new|whats-new-menu] [--theme dark|light] [--size "900,560"]
//! [--import file] [--click "x,y x,y"] [--hold] [--play] [--wait seconds] [--set "number=value"] [--save]`
//!
//! `--import` adds an audio file to the first track, as importing it would.
//! `--set` changes settings of the first plugin, once it runs, the way its
//! window does.
//! The clicks are made inside this window, half a second apart, as if by the
//! mouse; the real mouse is ignored meanwhile. `x,y>x,y` drags from one point
//! to the other, and `--hold` keeps the last drag held for the picture. The first can land before a
//! dialog is ready for it: put a click on an empty spot of the dialog ahead of
//! the one that matters. `--wait` keeps the window running
//! before the picture is taken, and `--save` then saves the project.

use super::{App, dialogs};
use eframe::egui::{self, ColorImage, Pos2};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Frames drawn after loading finishes, so the layout has settled.
const SETTLE_FRAMES: u32 = 90;
const FIRST_CLICK: u32 = 30;
const BETWEEN_CLICKS: u32 = 30;

pub(super) struct Shot {
    path: PathBuf,
    show: Option<String>,
    theme: Option<String>,
    size: Option<Pos2>,
    /// Where each begins and ends: the same place for a click.
    clicks: Vec<(Pos2, Pos2)>,
    hold: bool,
    changes: Vec<(String, f32)>,
    import: Option<PathBuf>,
    play: bool,
    save: bool,
    wait: Duration,
    ready: Option<Instant>,
    frames: u32,
    asked: bool,
    image: Arc<Mutex<Option<Arc<ColorImage>>>>,
}

impl Shot {
    pub fn from_args() -> Option<Shot> {
        let args: Vec<String> = std::env::args().collect();
        let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        let point = |text: &str| {
            let (x, y) = text.split_once(',')?;
            Some(Pos2::new(x.parse().ok()?, y.parse().ok()?))
        };
        let click = |text: &str| match text.split_once('>') {
            Some((from, to)) => Some((point(from)?, point(to)?)),
            None => point(text).map(|p| (p, p)),
        };
        let change = |text: &str| {
            let (setting, value) = text.split_once('=')?;
            Some((setting.to_string(), value.parse().ok()?))
        };
        Some(Shot {
            path: value("--screenshot")?.into(),
            changes: value("--set").map_or_else(Vec::new, |c| c.split_whitespace().filter_map(change).collect()),
            show: value("--show"),
            theme: value("--theme"),
            size: value("--size").and_then(|s| point(&s)),
            import: value("--import").map(PathBuf::from),
            clicks: value("--click").map_or_else(Vec::new, |c| c.split_whitespace().filter_map(click).collect()),
            hold: args.iter().any(|a| a == "--hold"),
            play: args.iter().any(|a| a == "--play"),
            save: args.iter().any(|a| a == "--save"),
            wait: Duration::from_secs_f64(value("--wait").and_then(|w| w.parse().ok()).unwrap_or(0.0)),
            ready: None,
            frames: 0,
            asked: false,
            image: Default::default(),
        })
    }

    /// Adds this frame's part of the clicks to the input.
    pub fn click(&self, input: &mut egui::RawInput) {
        if !self.clicks.is_empty() {
            use egui::Event::{MouseMoved, MouseWheel, PointerButton, PointerGone, PointerMoved};
            input.events.retain(|e| !matches!(e, PointerMoved(_) | MouseMoved(_) | PointerButton { .. } | PointerGone | MouseWheel { .. }));
        }
        let Some(since) = self.frames.checked_sub(FIRST_CLICK) else { return };
        let index = (since / BETWEEN_CLICKS) as usize;
        let Some(&(pos, to)) = self.clicks.get(index) else { return };
        let held = self.hold && index + 1 == self.clicks.len();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        match since % BETWEEN_CLICKS {
            0 => input.events.push(egui::Event::PointerMoved(pos)),
            10 => input.events.push(button(pos, true)),
            12 if pos == to => input.events.push(button(pos, false)),
            step @ 12..=20 if pos != to => {
                input.events.push(egui::Event::PointerMoved(pos + (to - pos) * ((step - 11) as f32 / 9.0)));
            }
            22 if pos != to && !held => input.events.push(button(to, false)),
            _ => {}
        }
    }
}

impl App {
    pub(super) fn drive_screenshot(&mut self, ctx: &egui::Context) {
        if self.screenshot.is_none() {
            return;
        }
        ctx.request_repaint();
        if self.loader.pending() > 0
            || self.stretcher.busy() > 0
            || self.plugins.scan_progress().is_some()
            || self.devices.poll()
        {
            return;
        }
        let Some(shot) = &mut self.screenshot else { return };
        shot.frames += 1;
        shot.ready.get_or_insert_with(Instant::now);
        let play = shot.play;
        if shot.frames == 20 && play {
            self.play();
        }
        let Some(shot) = &mut self.screenshot else { return };
        if shot.frames == 2 {
            if let Some(file) = shot.import.take() {
                let track = self.session.project.tracks.first().map(|t| t.id);
                self.import_files(vec![file], track, self.session.project.content_end());
                return;
            }
        }
        let Some(shot) = &mut self.screenshot else { return };
        if shot.frames == 3 {
            let show = shot.show.clone();
            if let Some(size) = shot.size {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size.to_vec2()));
            }
            match shot.theme.as_deref() {
                Some("light") => super::theme::choose(ctx, crate::settings::Appearance::Light),
                Some(_) => super::theme::choose(ctx, crate::settings::Appearance::Dark),
                None => {}
            }
            match show.as_deref() {
                Some("fx") => {
                    self.fx_window = Some(self.session.project.tracks.first().map(|t| t.id));
                }
                // The first plugin, with its own window.
                Some("plugin") => {
                    let found = self.session.project.tracks.iter().find_map(|t| {
                        let slot = t.fx.iter().find(|f| ld_core::Project::is_plugin_kind(&f.kind))?;
                        Some((t.id, slot.id))
                    });
                    if let Some((track, slot)) = found {
                        self.fx_window = Some(Some(track));
                        self.fx_selected = Some(slot);
                        self.window_wanted = Some(slot);
                    }
                }
                Some("mixer") => self.show_mixer = true,
                Some("takes") => {
                    let kept = self.session.project.tracks.iter().filter(|t| !t.takes.is_empty()).map(|t| t.id);
                    self.view.takes_open.extend(kept);
                }
                Some("render") => self.open_render_dialog(),
                Some("audio") => self.open_audio_settings(),
                // Made-up levels, so no input is opened for the picture.
                Some("levels") => {
                    self.open_input_levels(None);
                    if let Some(dialogs::Dialog::Levels(form)) = &mut self.dialog {
                        form.pretend = Some(&[0.25, 0.01, 1.0, 0.0]);
                    }
                }
                Some("calibrate") => self.dialog = Some(self.begin_calibration()),
                Some("help") => self.dialog = Some(dialogs::Dialog::Help),
                Some("appearance") => self.dialog = Some(dialogs::Dialog::Appearance),
                Some("reopen") => self.dialog = Some(dialogs::Dialog::Reopen(PathBuf::from(r"C:\Songs\Night drive\Night drive.wren"))),
                Some("unsaved") => self.dialog = Some(dialogs::Dialog::Unsaved(dialogs::Pending::New)),
                Some("new") => self.name_new_project(),
                // With a name that cannot be used.
                Some("new-bad") => {
                    self.name_new_project();
                    if let Some(dialogs::Dialog::NewProject(form)) = &mut self.dialog {
                        form.name = "What now?".to_string();
                        form.check();
                    }
                }
                Some("first-save") => self.name_and_save(false),
                Some("missing") => self.show_missing_files(),
                Some("piano") if !self.session.project.tracks.iter().flat_map(|t| &t.clips).any(|c| c.is_midi()) => {
                    self.insert_midi_item();
                }
                Some("piano" | "properties") => {
                    let clips = || self.session.project.tracks.iter().flat_map(|t| &t.clips);
                    let first = clips().find(|c| c.is_midi() == (show.as_deref() == Some("piano"))).map(|c| c.id);
                    match first {
                        Some(clip) if show.as_deref() == Some("piano") => super::piano::open(self, clip),
                        clip => self.properties = clip,
                    }
                }
                Some("about") => self.dialog = Some(dialogs::Dialog::About),
                Some("whats-new") => {
                    self.dialog = super::whats_new::WhatsNew::after_update(Some("0.8.0".into())).map(dialogs::Dialog::WhatsNew)
                }
                Some("whats-new-menu") => {
                    self.dialog = Some(dialogs::Dialog::WhatsNew(super::whats_new::WhatsNew::this_version()))
                }
                Some("update") => {
                    self.check_for_updates(ctx);
                    self.dialog = Some(dialogs::Dialog::Update);
                }
                Some("update-offer" | "update-download" | "update-ready" | "update-failed") => {
                    self.show_update(show.as_deref().unwrap_or_default());
                }
                Some("shortcuts") => self.dialog = Some(dialogs::Dialog::Shortcuts(Default::default())),
                Some("automation") => {
                    let first = self.session.project.tracks.first().map(|t| t.id);
                    super::automation::toggle(self, first, &ld_core::automation::AutoTarget::Volume);
                }
                Some("song") => {
                    self.screen = super::practice::Screen::Practice;
                    if let Some(file) = self.session.project.media.first().map(|m| m.path.clone()) {
                        self.open_song_file(file);
                    }
                }
                Some("practice") => self.screen = super::practice::Screen::Practice,
                Some("practice-quote") => {
                    self.screen = super::practice::Screen::Practice;
                    // `WREN_QUOTE=n` picks the quote, `WREN_QUOTE_EFFECT=n` the
                    // effect, `WREN_QUOTE_AGE=t` how many seconds into it it
                    // is frozen, and `WREN_QUOTE_BEAT=t` how long after a beat.
                    let number = |name: &str, or: f64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
                    let index = (number("WREN_QUOTE", 0.0) as usize).min(super::goal::QUOTES.len() - 1);
                    let effect = super::goal::Effect::ALL[(number("WREN_QUOTE_EFFECT", 0.0) as usize).min(2)];
                    let t = number("WREN_QUOTE_AGE", 5.0) as f32;
                    self.practice.goal.held = Some(super::goal::Scene { index, effect, t });
                    let age = number("WREN_QUOTE_BEAT", -1.0) as f32;
                    self.practice.goal.held_beat = (age >= 0.0).then_some(super::goal::Beat { age, first: number("WREN_QUOTE_FIRST", 1.0) > 0.0, count: 4 });
                }
                // The click runs with the Speed Trainer stepping each bar, at
                // volume 0, so nothing is heard and nothing is saved.
                Some("practice-running") => {
                    self.screen = super::practice::Screen::Practice;
                    self.practice.silent = true;
                    let trainer = &mut self.settings.practice.trainer;
                    trainer.enabled = true;
                    (trainer.start_bpm, trainer.target_bpm, trainer.step_bpm, trainer.every) = (80.0, 120.0, 5.0, 1);
                    trainer.unit = ld_engine::practice::StepUnit::Bars;
                    self.toggle_practice();
                }
                _ => {}
            }
            if let Some(clip) = self.session.project.tracks.first().and_then(|t| t.clips.first()) {
                self.session.selection = [clip.id].into();
            }
        }
        let Some(shot) = &mut self.screenshot else { return };
        if shot.frames == 60 {
            let changes = std::mem::take(&mut shot.changes);
            let plugin = self.session.project.fx_slots().find(|f| ld_core::Project::is_plugin_kind(&f.kind));
            if let Some(id) = plugin.map(|f| f.id) {
                for (setting, value) in changes {
                    println!("change {setting} to {value}: {}", self.plugins.change_setting(id, &setting, value));
                }
            }
        }
        let Some(shot) = &mut self.screenshot else { return };
        let settled = shot.frames >= SETTLE_FRAMES.max(FIRST_CLICK + BETWEEN_CLICKS * (shot.clicks.len() as u32 + 1))
            && shot.ready.is_some_and(|r| r.elapsed() >= shot.wait);
        if settled && !shot.asked {
            shot.asked = true;
            let save = shot.save;
            let slot = shot.image.clone();
            if save {
                println!("project saved: {}", self.save());
            }
            let repaint = ctx.clone();
            ctx.request_screenshot(move |image| {
                *slot.lock().expect("screenshot lock") = Some(image);
                repaint.request_repaint();
            });
        }
        let Some(shot) = &mut self.screenshot else { return };
        let taken = shot.image.lock().expect("screenshot lock").take();
        if let Some(image) = taken {
            for slot in self.session.project.fx_slots().filter(|f| ld_core::Project::is_plugin_kind(&f.kind)) {
                let stored = slot.state.as_ref().map_or(0, |s| s.bytes().len());
                println!("plugin {:?}: {:?}, {stored} bytes of settings", slot.name, self.plugins.status(slot));
            }
            if let Some((message, ..)) = &self.status {
                println!("status line: {message}");
            }
            let Some(shot) = &mut self.screenshot else { return };
            match write_png(&shot.path, &image) {
                Ok(()) => println!("saved {}", shot.path.display()),
                Err(e) => eprintln!("screenshot failed: {e}"),
            }
            self.screenshot = None;
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl App {
    /// The update window at one of its steps, without going online. "Ready"
    /// takes the portable zip that `WREN_UPDATE_FILE` names, of the version
    /// `WREN_UPDATE_VERSION`, and can really be installed in a portable copy.
    fn show_update(&mut self, step: &str) {
        use crate::install::{Kind, prepare};
        use crate::update::{Answer, Asset, Download, Release};
        const SIZE: u64 = 7_759_462;
        let version = std::env::var("WREN_UPDATE_VERSION").unwrap_or_else(|_| "9.0.0".into());
        let asset = Some(Asset { size: SIZE, sha256: [0; 32] });
        self.kind = Some(Kind::Portable);
        self.update_answer = Some(Answer::Newer(Release { version: version.clone(), setup: None, portable: asset }));
        self.download = match step {
            "update-download" => Some(Download::at(&version, SIZE * 3 / 5, SIZE, None)),
            "update-failed" => {
                let reason = "The download is damaged or not the file GitHub lists, so it was thrown away.";
                Some(Download::at(&version, SIZE, SIZE, Some(Err(reason.into()))))
            }
            "update-ready" => {
                let file = std::env::var_os("WREN_UPDATE_FILE").and_then(|file| std::fs::read(file).ok());
                let ready = file.ok_or_else(|| "No WREN_UPDATE_FILE.".to_string()).and_then(|file| {
                    prepare(&file, "Wren.zip", &version, Kind::Portable, &Default::default())
                });
                Some(Download::at(&version, SIZE, SIZE, Some(ready)))
            }
            _ => None,
        };
        self.dialog = Some(dialogs::Dialog::Update);
    }
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0_u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| if c & 1 != 0 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 })
    })
}

/// An uncompressed PNG: large, but needs no image library.
fn write_png(path: &Path, image: &ColorImage) -> std::io::Result<()> {
    let [width, height] = image.size;
    let mut raw = Vec::with_capacity(height * (1 + width * 4));
    for row in image.pixels.chunks(width) {
        raw.push(0);
        for pixel in row {
            raw.extend_from_slice(&[pixel.r(), pixel.g(), pixel.b(), 255]);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks = raw.chunks(65_535).count();
    for (i, block) in raw.chunks(65_535).enumerate() {
        zlib.push(u8::from(i + 1 == blocks));
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (a, b) = raw.iter().fold((1_u32, 0_u32), |(a, b), &x| {
        let a = (a + u32::from(x)) % 65_521;
        (a, (b + a) % 65_521)
    });
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = png.len();
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        let crc = crc32(&png[start..]);
        png.extend_from_slice(&crc.to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend_from_slice(&(width as u32).to_be_bytes());
    header.extend_from_slice(&(height as u32).to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &zlib);
    chunk(b"IEND", &[]);
    std::fs::write(path, png)
}
