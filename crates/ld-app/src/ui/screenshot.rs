//! Developer tool (feature `ui-test`): saves the window to a PNG and exits.
//! It captures only this window's own pixels, never the rest of the screen.
//!
//! `wren project.wren --screenshot out.png
//! [--show fx|plugin|mixer|takes|render|audio|levels|help|shortcuts|update|update-offer|update-download
//!     |update-ready|update-failed|practice|practice-running|practice-quote
//!     |automation|automation-shapes|song|piano|properties|appearance|assistants|assistant-asks|offer-calibration|move-takes
//!     |reopen|unsaved|changed|missing|whats-new|whats-new-menu
//!     |midi-inputs|tempo|stretch-markers|calibrate|new|new-bad|first-save|rename|clean-up|channels|rendering|about
//!     |unpack|give-folders|save-first|copy-found
//!     |recording|recording-loop|sidebar-track|sidebar-item|sidebar-song] [--theme dark|light] [--size "900,560"]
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
//!
//! `wren project.wren --script steps.txt [--at "x,y"]` instead runs many steps
//! in one go, each of which can take a picture: see `Script`. `--at` puts the
//! window there without bringing it forward.

use super::{App, dialogs};
use eframe::egui::{self, ColorImage, Pos2};
use std::collections::VecDeque;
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

/// Where `--at` puts the window.
pub(super) fn place() -> Option<Pos2> {
    let args: Vec<String> = std::env::args().collect();
    let (x, y) = args.get(args.iter().position(|a| a == "--at")? + 1)?.split_once(',')?;
    Some(Pos2::new(x.parse().ok()?, y.parse().ok()?))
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
        if self.script.is_some() {
            self.drive_script(ctx);
        }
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
            if let Some(clip) = self.session.project.tracks.first().and_then(|t| t.clips.first()) {
                self.session.selection = [clip.id].into();
            }
            self.show_named(show.as_deref(), ctx);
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
    /// Opens a screen or window by the name `--show` and a script give it.
    fn show_named(&mut self, show: Option<&str>, ctx: &egui::Context) {
        match show {
            Some("fx") => {
                self.fx_window = Some(self.session.project.tracks.first().map(|t| t.id));
            }
            // The sampler on the first track with three files: two layers on the
            // low keys and one, looped, above them.
            Some("sampler") => {
                let Some(track) = self.session.project.tracks.first().map(|t| t.id) else { return };
                let folder = std::env::temp_dir().join("wren-screenshot-sampler");
                let _ = std::fs::create_dir_all(&folder);
                let rate = 48_000;
                let mut files = Vec::new();
                for (name, seconds) in [("Piano C3 soft.wav", 2.0), ("Piano C3 hard.wav", 2.0), ("Strings C5.wav", 4.0)] {
                    let path = folder.join(name);
                    let audio = ld_media::AudioData::new(vec![vec![0.0; (seconds * f64::from(rate)) as usize]], rate);
                    let _ = ld_media::write_wav(&path, &audio, ld_media::WavFormat::Pcm16);
                    files.push(self.session.project.add_media(path, seconds, 1, rate));
                }
                let Some(sampler) = self.session.set_instrument(track, "sampler", None) else { return };
                let zone = |media, root, keys, velocities, looped| ld_core::SampleZone { media, root, keys, velocities, looped };
                self.session.set_sampler_files(sampler, vec![
                    zone(files[0], 48, (0, 59), (1, 80), None),
                    zone(files[1], 48, (0, 59), (81, 127), None),
                    zone(files[2], 72, (60, 127), (1, 127), Some([0.5, 3.5])),
                ]);
                self.fx_window = Some(Some(track));
                self.fx_selected = Some(sampler);
            }
            // The synth on the first track, with a sound of the user's chosen and
            // one that only the project has.
            Some("synth") => {
                let Some(track) = self.session.project.tracks.first().map(|t| t.id) else { return };
                let sound = |name: &str, params: &[(&str, f32)]| ld_core::SavedSound {
                    kind: "synth".into(),
                    name: name.into(),
                    params: params.iter().map(|(id, v)| (id.to_string(), *v)).collect(),
                };
                let mine = sound("Warm pad", &[("attack_ms", 400.0), ("cutoff", 900.0), ("detune", 12.0)]);
                self.settings.my_sounds = vec![mine.clone(), sound("Glass", &[("wave", 3.0), ("cutoff", 9000.0)])];
                let synth = self.session.set_instrument(track, "synth", None);
                if let Some(slot) = synth.and_then(|id| self.session.project.fx_slot_mut(id)) {
                    slot.params.extend(mine.params.clone());
                }
                self.session.project.sounds = vec![mine, sound("From the band", &[("wave", 1.0), ("cutoff", 2500.0)])];
                self.fx_window = Some(Some(track));
                self.fx_selected = synth;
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
            // Two MIDI inputs ticked in the form only, so none is opened.
            Some("midi-inputs") => {
                self.open_audio_settings();
                if let Some(dialogs::Dialog::Audio(form)) = &mut self.dialog {
                    form.settings.set_midi_inputs(&["Keystation 49".to_string(), "Drum pads".to_string()]);
                }
            }
            // The tempo lane with two changes, and an armed instrument track
            // that hears one MIDI input.
            Some("tempo") => {
                self.show_tempo = true;
                self.session.project.put_tempo_change(16.0, 90.0);
                self.session.project.put_tempo_change(32.0, 140.0);
                self.session.project.set_tempo_gradual(1, true);
                self.session.project.put_signature_change(5, ld_core::TimeSignature { numerator: 3, denominator: 4 });
                if let Some(track) = self.session.project.tracks.first().map(|t| t.id) {
                    self.session.set_instrument(track, "synth", None);
                    if let Some(t) = self.session.project.track_mut(track) {
                        t.armed = true;
                        t.midi_input = Some("Keystation 49".to_string());
                    }
                }
            }
            // An audio item with two stretch markers, one of them moved.
            Some("stretch-markers") => {
                let Some(track) = self.session.project.tracks.first().map(|t| t.id) else { return };
                let rate = self.audio.library.sample_rate();
                let path = std::env::temp_dir().join("wren-screenshot-stretch.wav");
                let wave = |i: usize| ((i as f32 / 40.0).sin() * (0.2 + 0.6 * ((i / 12_000) % 4) as f32 / 4.0)) * 0.8;
                let samples = (0..rate as usize * 6).map(wave).collect();
                let _ = ld_media::write_wav(&path, &ld_media::AudioData::new(vec![samples], rate), ld_media::WavFormat::Pcm16);
                let media = self.session.project.add_media(path, 6.0, 1, rate);
                if let Some(clip) = self.session.project.add_audio_clip(track, media, 1.0) {
                    self.session.project.add_stretch_marker(clip, 3.0);
                    self.session.project.move_stretch_marker(clip, 1, 3.8);
                    self.session.project.add_stretch_marker(clip, 5.5);
                    self.session.select_clip(clip, false);
                }
            }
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
            Some("assistants") => self.dialog = Some(dialogs::Dialog::Assistants(super::assistants::Form::new())),
            Some("assistant-asks") => {
                let form = super::assistant_link::AskForm { client: "Claude Desktop".into(), pid: 4312, may_play: false };
                self.dialog = Some(dialogs::Dialog::AssistantAsks(form));
            }
            Some("offer-calibration") => {
                self.dialog = Some(dialogs::Dialog::OfferCalibration("ASIO: Focusrite USB ASIO, 48000 Hz, 128 samples".into()));
            }
            Some("move-takes") => {
                let files = vec![PathBuf::from(r"C:\Songs\Night drive\Audio\Guitar 1.wav"), PathBuf::from(r"C:\Songs\Night drive\Audio\Guitar 2.wav")];
                let question = super::driver_care::MoveTakes { setup: "ASIO: Focusrite USB ASIO, 48000 Hz, 128 samples".into(), files, by_ms: 4.5 };
                self.dialog = Some(dialogs::Dialog::MoveTakes(question));
            }
            Some("reopen") => self.dialog = Some(dialogs::Dialog::Reopen(PathBuf::from(r"C:\Songs\Night drive\Night drive.wren"))),
            Some("unsaved") => self.dialog = Some(dialogs::Dialog::Unsaved(dialogs::Pending::New)),
            Some("changed") => {
                let path = PathBuf::from(r"C:\Songs\Night drive\Saves\Night drive.wren");
                self.dialog = Some(dialogs::Dialog::Changed(dialogs::ChangedOnDisk { path, then: None }));
            }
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
            Some("unpack") => self.open_pack(PathBuf::from(r"C:\Songs\Night drive.wrenpack")),
            Some("give-folders") => self.offer_folders(std::path::Path::new(r"C:\Songs\Old song\song.wren")),
            Some("save-first") => self.ask_to_save_first(dialogs::Pending::CleanUp, "Cleaning up"),
            Some("copy-found") => {
                let found = ["Guitar, final mix.wav", "Vocals take 3.wav"].map(|n| PathBuf::from(r"D:\Old drive").join(n));
                self.dialog = Some(dialogs::Dialog::CopyFound(super::files::CopyFound::new(found.to_vec(), 3)));
            }
            Some("piano") if !self.session.project.tracks.iter().flat_map(|t| &t.clips).any(|c| c.is_midi()) => {
                self.insert_midi_item();
            }
            Some("piano" | "properties") => {
                let clips = || self.session.project.tracks.iter().flat_map(|t| &t.clips);
                let first = clips().find(|c| c.is_midi() == (show == Some("piano"))).map(|c| c.id);
                match first {
                    Some(clip) if show == Some("piano") => super::piano::open(self, clip),
                    Some(clip) => super::inspector::open_item(self, clip),
                    None => {}
                }
            }
            Some("rename") => self.name_anew(),
            Some("clean-up") => self.show_clean_up(),
            Some("channels") => {
                let files = [r"C:\Songs\Night drive\Desk recording.wav", r"C:\Songs\Night drive\Live at the old cinema, full desk feed of the second evening.wav"];
                self.dialog = Some(dialogs::Dialog::Channels(files.iter().zip([4, 18]).map(|(f, n)| (PathBuf::from(f), n)).collect()));
            }
            // The export goes beside the temporary files.
            Some("rendering") => {
                self.open_render_dialog();
                if let Some(dialogs::Dialog::Render(form)) = &self.dialog {
                    let form = form.clone();
                    self.dialog = Some(dialogs::Dialog::Rendering(self.render_to(std::env::temp_dir().join("wren-ui-test.wav"), &form)));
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
                self.show_update(show.unwrap_or_default());
            }
            Some("shortcuts") => self.dialog = Some(dialogs::Dialog::Shortcuts(Default::default())),
            Some("automation") => {
                let first = self.session.project.tracks.first().map(|t| t.id);
                super::automation::toggle(self, first, &ld_core::automation::AutoTarget::Volume);
            }
            // Bent lines, a switch in steps, chosen points and writing on.
            Some("automation-shapes") => {
                use ld_core::AutoTarget;
                let project = &mut self.session.project;
                let Some(first) = project.tracks.first().map(|t| t.id) else { return };
                let volume = AutoTarget::Volume;
                for (time, value) in [(0.5, 0.75), (2.0, 0.3), (3.0, 0.9), (5.0, 0.5), (6.0, 0.6)] {
                    project.add_auto_point(Some(first), &volume, time, value);
                }
                project.set_auto_bend(Some(first), &volume, 0, 0.7);
                project.set_auto_bend(Some(first), &volume, 2, -0.6);
                if let Some(fx) = project.add_fx(Some(first), "gain", Default::default()) {
                    let invert = AutoTarget::Param { fx, param: "invert".into() };
                    for (time, value) in [(0.0, 0.0), (2.5, 1.0), (4.0, 0.0)] {
                        project.add_auto_point(Some(first), &invert, time, value);
                    }
                    project.set_auto_steps(Some(first), &invert);
                }
                self.auto_chosen = Some(((Some(first), volume), vec![2, 3]));
                self.auto_write = true;
            }
            // Mute, Solo and a send's pan as lanes, with the sidebar.
            Some("automation-switches") => {
                use ld_core::AutoTarget;
                let project = &mut self.session.project;
                let Some(first) = project.tracks.first().map(|t| t.id) else { return };
                let Some(last) = project.tracks.last().map(|t| t.id) else { return };
                project.add_send(first, last);
                for (time, value) in [(0.0, 0.0), (2.0, 1.0), (3.5, 0.0)] {
                    project.add_auto_point(Some(first), &AutoTarget::Mute, time, value);
                }
                for (time, value) in [(0.0, 0.0), (4.0, 1.0), (6.0, 0.0)] {
                    project.add_auto_point(Some(first), &AutoTarget::Solo, time, value);
                }
                for (time, value) in [(0.5, 0.0), (5.0, 1.0)] {
                    project.add_auto_point(Some(first), &AutoTarget::SendPan { target: last }, time, value);
                }
                self.session.selected_track = Some(first);
                self.show_inspector = true;
            }
            // Three tracks selected together, and their settings.
            Some("several-tracks") => {
                let ids: Vec<_> = self.session.project.tracks.iter().take(3).map(|t| t.id).collect();
                let first = ids.first().copied();
                self.session.selection.clear();
                self.session.select_tracks(ids.into_iter().collect(), first);
                self.show_inspector = true;
            }
            // A closed folder with an item of a track inside selected.
            Some("closed-folder") => {
                let ids: Vec<_> = self.session.project.tracks.iter().take(3).map(|t| t.id).collect();
                let Some(folder) = self.session.project.new_folder_around_tracks(&ids) else { return };
                let item = ids.iter().filter_map(|&t| self.session.project.track(t)).filter_map(|t| t.clips.first()).last().map(|c| c.id);
                self.session.project.set_collapsed(folder, true);
                self.view.track_height = 120.0;
                if let Some(item) = item {
                    self.session.select_clip(item, false);
                }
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
            Some(other) if super::screenshot_more::show(self, other) => {}
            _ => {}
        }
    }

    /// Runs the script until it has to wait for the next frame.
    fn drive_script(&mut self, ctx: &egui::Context) {
        ctx.request_repaint();
        let Some(mut script) = self.script.take() else { return };
        if self.loader.pending() > 0 || self.stretcher.busy() > 0 || self.plugins.scan_progress().is_some() || self.devices.poll() {
            self.script = Some(script);
            return;
        }
        if let Some(path) = script.taking.clone() {
            let Some(image) = script.image.lock().expect("screenshot lock").take() else {
                self.script = Some(script);
                return;
            };
            match write_png(&path, &image) {
                Ok(()) => println!("saved {}", path.display()),
                Err(e) => eprintln!("screenshot failed: {e}"),
            }
            script.taking = None;
        }
        if !script.events.is_empty() || script.wait > 0 {
            script.wait = script.wait.saturating_sub(1);
            self.script = Some(script);
            return;
        }
        let Some(line) = script.lines.pop_front() else {
            if let Some((message, ..)) = &self.status {
                println!("status line: {message}");
            }
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        let (word, rest) = line.split_once(' ').unwrap_or((&line, ""));
        script.wait = script.between.unwrap_or(20);
        let numbers: Vec<f32> = rest.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        match (word, numbers.as_slice()) {
            ("show", _) => self.show_named(Some(rest), ctx),
            ("theme", _) => {
                let look = if rest == "light" { crate::settings::Appearance::Light } else { crate::settings::Appearance::Dark };
                super::theme::choose(ctx, look);
            }
            ("accent", _) => {
                let accent = crate::settings::Accent::ALL.into_iter().find(|a| a.name().eq_ignore_ascii_case(rest));
                self.settings.accent = accent.unwrap_or_default();
                super::theme::set_accent(ctx, self.settings.accent);
            }
            ("between", &[frames]) => script.between = Some(frames as u32),
            ("size", &[x, y]) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(x, y)));
                script.wait = 40;
            }
            ("wait", &[frames, ..]) => script.wait = frames as u32,
            ("open", _) => self.load_project(Path::new(rest)),
            ("say", _) => self.info(rest),
            ("fail", _) => self.report_error(rest),
            ("screen", _) => {
                let practice = rest == "practice";
                self.screen = if practice { super::practice::Screen::Practice } else { super::practice::Screen::Arrange };
            }
            ("close", _) => {
                self.dialog = None;
                self.fx_window = None;
                self.piano = None;
                self.status = None;
            }
            ("shot", _) => {
                script.taking = Some(rest.into());
                let slot = script.image.clone();
                let repaint = ctx.clone();
                ctx.request_screenshot(move |image| {
                    *slot.lock().expect("screenshot lock") = Some(image);
                    repaint.request_repaint();
                });
            }
            _ => script.input(word, rest, &numbers),
        }
        self.script = Some(script);
    }
}

/// Steps read from the file `--script` names, one to a line:
/// `show NAME`, `screen arrange|practice`, `theme dark|light`, `size W H`, `open FILE`, `close`,
/// `say TEXT`, `fail TEXT` (a message), `wait FRAMES`, `shot FILE`, `move X Y`,
/// `accent NAME`, `between FRAMES` (how long each next step waits; 20 at first),
/// `click|rclick|dclick X Y [ctrl|shift|alt]`, `down X Y`, `up X Y`, `drag X Y X Y [ctrl|shift|alt]`,
/// `scroll X Y DX DY [ctrl]`, `key ctrl+Z`, `type TEXT`.
pub(super) struct Script {
    lines: VecDeque<String>,
    /// What each of the next frames gets as input.
    events: VecDeque<(egui::Modifiers, Vec<egui::Event>)>,
    wait: u32,
    between: Option<u32>,
    taking: Option<PathBuf>,
    image: Arc<Mutex<Option<Arc<ColorImage>>>>,
}

impl Script {
    pub fn from_args() -> Option<Script> {
        let args: Vec<String> = std::env::args().collect();
        let file = args.get(args.iter().position(|a| a == "--script")? + 1)?;
        let text = std::fs::read_to_string(file).inspect_err(|e| eprintln!("{file}: {e}")).ok()?;
        let lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect();
        Some(Script { lines, events: VecDeque::new(), wait: 60, between: None, taking: None, image: Default::default() })
    }

    /// Replaces the real mouse and keyboard with the script's.
    pub fn feed(&mut self, input: &mut egui::RawInput) {
        use egui::Event::{Ime, Key, ModifiersChanged, MouseMoved, MouseWheel, PointerButton, PointerGone, PointerMoved, Text};
        input.events.retain(|e| {
            !matches!(
                e,
                PointerMoved(_) | MouseMoved(_) | PointerButton { .. } | PointerGone | MouseWheel { .. } | Key { .. } | Text(_) | Ime(_) | ModifiersChanged(_)
            )
        });
        input.focused = true;
        if let Some((modifiers, events)) = self.events.pop_front() {
            input.events.push(egui::Event::ModifiersChanged(modifiers));
            input.events.extend(events);
            if self.events.is_empty() {
                input.events.push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
            }
        }
    }

    fn input(&mut self, word: &str, rest: &str, numbers: &[f32]) {
        use egui::{Event, Modifiers, PointerButton, pos2, vec2};
        let held = |name: &str| rest.to_lowercase().split([' ', '+']).any(|w| w == name);
        let modifiers = Modifiers { alt: held("alt"), ctrl: held("ctrl"), shift: held("shift"), mac_cmd: false, command: held("ctrl") };
        let press = |pos, button, pressed| Event::PointerButton { pos, button, pressed, modifiers };
        let mut steps: Vec<Vec<Event>> = Vec::new();
        match (word, numbers) {
            ("move", &[x, y]) => steps.push(vec![Event::PointerMoved(pos2(x, y))]),
            ("click" | "rclick" | "dclick" | "down" | "up", &[x, y]) => {
                let button = if word == "rclick" { PointerButton::Secondary } else { PointerButton::Primary };
                let pos = pos2(x, y);
                steps.push(vec![Event::PointerMoved(pos)]);
                steps.push(vec![]);
                for _ in 0..if word == "dclick" { 2 } else { 1 } {
                    if word != "up" {
                        steps.push(vec![press(pos, button, true)]);
                    }
                    if word != "down" {
                        steps.push(vec![press(pos, button, false)]);
                    }
                }
            }
            ("drag", &[x, y, to_x, to_y]) => {
                let (from, to) = (pos2(x, y), pos2(to_x, to_y));
                steps.push(vec![Event::PointerMoved(from)]);
                steps.push(vec![press(from, PointerButton::Primary, true)]);
                for step in 1..=10 {
                    steps.push(vec![Event::PointerMoved(from + (to - from) * (step as f32 / 10.0))]);
                }
                steps.push(vec![press(to, PointerButton::Primary, false)]);
            }
            ("scroll", &[x, y, dx, dy]) => {
                steps.push(vec![Event::PointerMoved(pos2(x, y))]);
                steps.push(vec![Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(dx, dy),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers,
                }]);
                self.wait = 30;
            }
            ("type", _) => steps.push(vec![Event::Text(rest.to_string())]),
            ("key", _) => match rest.rsplit('+').next().and_then(egui::Key::from_name) {
                Some(key) => {
                    for pressed in [true, false] {
                        steps.push(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
                    }
                }
                None => eprintln!("script: no key {rest}"),
            },
            _ => eprintln!("script: cannot read: {word} {rest}"),
        }
        self.events.extend(steps.into_iter().map(|events| (modifiers, events)));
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
