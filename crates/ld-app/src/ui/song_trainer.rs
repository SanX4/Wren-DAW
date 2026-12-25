//! The song's Speed Trainer: Play loop starts the loop slow and speeds it up a
//! step every few times round, until the target, where it holds.
//!
//! The song's own speed is not touched: while a run lasts, what is sent to the
//! engine is a copy of the project at the speed being heard. The next speed is
//! sent ahead, to take over exactly when the loop goes round (see
//! `Controller::update_at_loop`), once its slowed copy is ready.

use super::controls::{self, Btn};
use super::practice::{field_row, section_title};
use super::{App, theme};
use crate::ui::practice::Screen;
use eframe::egui::{self, Align, Align2, CornerRadius, Id, Layout, RichText, Sense, Ui, Vec2};
use ld_core::song::{MAX_SONG_SPEED, MAX_TRAINER_EVERY, MAX_TRAINER_STEP, MIN_SONG_SPEED};
use ld_core::{Clip, PracticeSong, Project, SongTrainer};
use ld_engine::StretchKey;

/// A run of the trainer, from Play loop until Stop. None of it is saved.
pub(super) struct Run {
    /// The song as it was when the run began: any change starts it over.
    song: PracticeSong,
    /// The speed being heard.
    speed: f64,
    /// Times round the loop at this speed.
    rounds: u32,
    /// The engine's count of times round, as last seen.
    wraps: u64,
    /// The speed sent ahead, to take over when the loop next goes round.
    next_sent: Option<f64>,
    /// What was sent to the engine: its speed, the project it was made from,
    /// and the project at that speed.
    built: Option<(f64, Project, Project)>,
}

impl Run {
    fn new(song: PracticeSong, wraps: u64) -> Run {
        let speed = song.trainer.fitted().from;
        Run { song, speed, rounds: 0, wraps, next_sent: None, built: None }
    }

    fn trainer(&self) -> SongTrainer {
        self.song.trainer.fitted()
    }

    /// The speed after this one, if this is not the target.
    fn next(&self) -> Option<f64> {
        self.trainer().next_speed(self.speed)
    }
}

/// The slowed copy a clip plays, if it needs one.
fn key_of(project: &Project, clip: &Clip) -> Option<StretchKey> {
    let media = project.song_media()?;
    clip.is_stretched().then(|| StretchKey::of(&media.path, clip))
}

impl App {
    fn loop_wraps(&self) -> u64 {
        self.audio.controller.as_ref().map_or(0, |c| c.shared().loop_wraps())
    }

    /// Keeps the trainer's run in step with the transport and the song, and
    /// sends the next speed ahead when its time comes. Called every frame
    /// before the project is sent to the engine.
    pub(super) fn tick_song_trainer(&mut self) {
        let song = self.session.project.song.as_ref().filter(|s| s.trainer.enabled);
        let wanted = self.playing && self.recording_from.is_none() && self.screen == Screen::Practice;
        let Some(song) = song.filter(|_| wanted) else {
            self.practice.song.trainer = None;
            return;
        };
        let wraps = self.loop_wraps();
        let run = match &mut self.practice.song.trainer {
            // A change to the song starts the run over.
            Some(run) if run.song == *song => run,
            run => run.insert(Run::new(song.clone(), wraps)),
        };
        for _ in run.wraps..wraps {
            match run.next_sent.take() {
                Some(next) => {
                    run.speed = next;
                    run.rounds = 0;
                }
                None => run.rounds = run.rounds.saturating_add(1),
            }
        }
        run.wraps = wraps;
        // The last time round at this speed: the next goes ahead, once it can
        // be heard. If it is not ready, this speed plays once more.
        if run.next_sent.is_none() && run.rounds + 1 >= run.trainer().every {
            if let Some(next) = run.next() {
                let project = &self.session.project;
                let ready = project.song_clip_at(next).is_some_and(|clip| {
                    key_of(project, &clip).is_none_or(|key| self.audio.library.has_stretched(&key))
                });
                if ready {
                    run.next_sent = Some(next);
                }
            }
        }
    }

    /// Puts the trainer's first speed in the engine, for Play loop to start
    /// at. Does nothing while the trainer is off.
    pub(super) fn start_song_trainer(&mut self) {
        let wraps = self.loop_wraps();
        let song = self.session.project.song.as_ref().filter(|s| s.trainer.enabled);
        self.practice.song.trainer = song.map(|song| Run::new(song.clone(), wraps));
        if self.practice.song.trainer.is_some() {
            self.sync_engine();
        }
    }

    /// The speed Play loop plays at, and whether the Speed Trainer sets it.
    pub(super) fn song_play_speed(&self) -> Option<(f64, bool)> {
        let song = self.session.project.song.as_ref()?;
        Some(match &self.practice.song.trainer {
            Some(run) => (run.speed, true),
            None if song.trainer.enabled => (song.trainer.fitted().from, true),
            None => (song.speed, false),
        })
    }

    /// The slowed copies the trainer needs besides the song's own: the speed
    /// it starts at, or the one being heard and the next.
    pub(super) fn song_trainer_keys(&self) -> Vec<StretchKey> {
        let project = &self.session.project;
        let Some(song) = project.song.as_ref().filter(|s| s.trainer.enabled) else { return Vec::new() };
        let speeds = match &self.practice.song.trainer {
            Some(run) => vec![Some(run.speed), run.next_sent.or(run.next())],
            None => vec![Some(song.trainer.fitted().from)],
        };
        speeds
            .into_iter()
            .flatten()
            .filter_map(|speed| project.song_clip_at(speed))
            .filter_map(|clip| key_of(project, &clip))
            .collect()
    }

    /// Sends the project to the engine, at the speed the trainer plays.
    pub(super) fn sync_engine(&mut self) {
        let options =
            ld_engine::LiveOptions { metronome: self.metronome, count_in_bars: self.settings.count_in_bars };
        let project = &self.session.project;
        let Some(run) = &mut self.practice.song.trainer else {
            self.audio.sync(project, options, &mut self.plugins, false);
            return;
        };
        let speed = run.next_sent.unwrap_or(run.speed);
        let current = run.built.as_ref().is_some_and(|(s, from, _)| *s == speed && from.same_content(project));
        if !current {
            run.built = Some((speed, project.clone(), project.with_song_speed(speed)));
        }
        if let Some((_, _, sent)) = &run.built {
            self.audio.sync(sent, options, &mut self.plugins, run.next_sent.is_some());
        }
    }

    /// Where in the file the loop is being heard, for the playhead.
    pub(super) fn song_playhead(&self, position: f64) -> Option<f64> {
        let project = &self.session.project;
        match &self.practice.song.trainer {
            Some(run) => {
                let l = project.song.as_ref()?.current_loop();
                Some((l.start + position * run.speed).min(l.end))
            }
            None => project.song_clip().map(|clip| clip.source_time(position)),
        }
    }

    /// What the trainer is doing, for the line under Play loop.
    pub(super) fn song_trainer_status(&self) -> Option<String> {
        let run = self.practice.song.trainer.as_ref()?;
        let percent = (run.speed * 100.0).round();
        let name = &run.song.current_loop().name;
        Some(match run.next() {
            None => format!("Playing {name} at {percent}%: the target. It holds here."),
            Some(next) => {
                let every = run.trainer().every;
                let left = every.saturating_sub(run.rounds).max(1);
                let rounds = if left == 1 { "this time round".to_string() } else { format!("in {left} times round") };
                format!("Playing {name} at {percent}%. {}% {rounds}.", (next * 100.0).round())
            }
        })
    }
}

/// The trainer's island under the Speed row: on or off, its speeds, and how far
/// a run has gone.
pub(super) fn card(app: &mut App, ui: &mut Ui, locked: bool) {
    let Some(song) = &app.session.project.song else { return };
    let saved = song.trainer;
    let mut trainer = saved.fitted();
    let t = theme::c();
    ui.add_space(6.0);
    egui::Frame::NONE.fill(t.raised).corner_radius(CornerRadius::same(16)).inner_margin(egui::Margin::same(12)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            // On this lighter island a field needs a lighter shade to show.
            controls::row_colors(ui);
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            ui.horizontal(|ui| {
                section_title(ui, "Speed Trainer", "Speeds the loop up as you play it");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(!locked, |ui| {
                        let switch = controls::switch(ui, trainer.enabled, "Speed Trainer for the song")
                            .on_hover_text("Play loop starts slow and speeds up step by step");
                        if switch.clicked() {
                            trainer.enabled = !trainer.enabled;
                        }
                    });
                });
            });
            ui.add_enabled_ui(trainer.enabled && !locked, |ui| {
                let (mut from, mut to) = ((trainer.from * 100.0).round(), (trainer.to * 100.0).round());
                let range = MIN_SONG_SPEED * 100.0..=MAX_SONG_SPEED * 100.0;
                field_row(ui, "Speed", |ui| {
                    ui.add(egui::DragValue::new(&mut from).range(range.clone()).speed(0.4).max_decimals(0).suffix("%"))
                        .on_hover_text("The speed it starts at");
                    ui.label(RichText::new("to").color(t.dim));
                    ui.add(egui::DragValue::new(&mut to).range(range).speed(0.4).max_decimals(0).suffix("%"))
                        .on_hover_text("The target: it holds here");
                });
                let mut step = (trainer.step * 100.0).round();
                field_row(ui, "Step", |ui| {
                    ui.add(
                        egui::DragValue::new(&mut step)
                            .range(1.0..=MAX_TRAINER_STEP * 100.0)
                            .speed(0.1)
                            .max_decimals(0)
                            .prefix("+ ")
                            .suffix("%"),
                    );
                    ui.label(RichText::new("every").color(t.dim));
                    ui.add(egui::DragValue::new(&mut trainer.every).range(1..=MAX_TRAINER_EVERY).speed(0.05));
                    let times = if trainer.every == 1 { "time round" } else { "times round" };
                    ui.label(RichText::new(times).color(t.dim));
                });
                trainer.from = from / 100.0;
                trainer.to = to / 100.0;
                trainer.step = step / 100.0;
            });

            // How far the run has gone from the first speed to the target.
            let run = app.practice.song.trainer.as_ref();
            let heard = run.map_or(trainer.from, |r| r.speed);
            let span = trainer.to - trainer.from;
            let done = if span.abs() < 1e-9 { 1.0 } else { ((heard - trainer.from) / span).clamp(0.0, 1.0) } as f32;
            let shown = theme::glide(ui.ctx(), Id::unique("song-trainer-progress"), done, 0.3);
            ui.add_space(2.0);
            controls::progress(ui, ui.available_width(), if trainer.enabled { shown } else { 0.0 });
            let note = if !trainer.enabled {
                "Switch it on to speed the loop up as you play.".to_string()
            } else if let Some(run) = run {
                match run.next() {
                    None => format!("Holding at {}%.", (run.speed * 100.0).round()),
                    Some(_) => {
                        let left = run.trainer().every.saturating_sub(run.rounds).max(1);
                        format!("Next step in {left} time{} round", if left == 1 { "" } else { "s" })
                    }
                }
            } else {
                let every = if trainer.every == 1 { "time".to_string() } else { format!("{} times", trainer.every) };
                let way = if trainer.to >= trainer.from { "adds" } else { "takes off" };
                format!(
                    "Starts at {}% and {way} {}% every {every} round.",
                    (trainer.from * 100.0).round(),
                    (trainer.step * 100.0).round()
                )
            };
            let (ends, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
            let painter = ui.painter();
            let end_text = |v: f64| format!("{}%", (v * 100.0).round());
            painter.text(ends.left_center(), Align2::LEFT_CENTER, end_text(trainer.from), theme::regular(12.0), t.dim);
            painter.text(ends.right_center(), Align2::RIGHT_CENTER, end_text(trainer.to), theme::regular(12.0), t.dim);
            painter.text(ends.center(), Align2::CENTER_CENTER, note, theme::regular(12.0), t.dim);
            if run.is_some() {
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 28.0), Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(Btn::quiet("Start over").height(28.0)).on_hover_text("Back to the first speed").clicked() {
                        app.practice.song.trainer = None;
                        app.seek(0.0);
                    }
                });
            }
        },
    );
    if trainer.fitted() != saved.fitted() || trainer.enabled != saved.enabled {
        app.change_song("Change Speed Trainer", |p| p.set_song_trainer(trainer));
    }
}
