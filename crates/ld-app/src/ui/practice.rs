//! The Practice screen: a metronome that runs on its own, apart from the song,
//! with a Speed Trainer that raises the tempo step by step, and a guitar track
//! to play through.

use super::controls::{self, Btn, Icon, Tone};
use super::goal::{Beat, Goal};
use super::toolbar::{GAP, MARGIN};
use super::{Action, App, hearing, metronome, song, theme, tracks};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2,
};
use ld_core::TrackId;
use ld_engine::practice::{ClickSound, MAX_BPM, MIN_BPM, StepUnit, Subdivision};
use ld_engine::{PracticeSettings, PracticeState};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Screen {
    #[default]
    Arrange,
    Practice,
}

/// How long the switch between screens takes.
const SWITCH_SECONDS: f64 = 0.24;
/// Taps further apart than this start a new count.
const TAP_RESET_SECONDS: f64 = 2.0;
/// The metronome's island at the left.
const LEFT_WIDTH: f32 = 400.0;

#[derive(Default)]
pub(super) struct Practice {
    /// What the engine was last told, so changes are sent once.
    sent: Option<PracticeSettings>,
    /// Settings changed since they were last written to disk.
    unsaved: bool,
    taps: Vec<f64>,
    /// When each beat dot last lit up, in `egui` time.
    flashes: [f64; 16],
    last_beats: u64,
    /// The track the guitar plays through.
    pub track: Option<TrackId>,
    /// When the screen was last switched, in `egui` time.
    switched_at: Option<f64>,
    /// Keeps the click silent while still running it (screenshots).
    pub silent: bool,
    /// "Other" is chosen for the time signature, so its own fields show.
    custom_time: bool,
    /// The last screen switch came from the mouse, so it glides.
    switch_animated: bool,
    /// The tempo was just changed by hand: show it at once, without rolling.
    snap_bpm: bool,
    /// When Tap was last clicked, for its flash.
    tapped_at: f64,
    /// The celebration at the target tempo.
    pub goal: Goal,
    /// The song to loop and slow down.
    pub song: song::SongUi,
    /// Where Start was drawn last, so tests can click it.
    #[cfg(test)]
    pub start_rect: Option<Rect>,
}

impl Practice {
    pub fn unsaved(&mut self) -> bool {
        std::mem::take(&mut self.unsaved)
    }

    /// A new engine knows nothing yet: send it the settings again.
    pub fn engine_replaced(&mut self) {
        self.sent = None;
    }
}

/// How far into the screen switch we are: 0 just after, 1 when settled.
pub(super) fn arrival(app: &App, ctx: &egui::Context) -> f32 {
    let Some(at) = app.practice.switched_at else { return 1.0 };
    let t = (ctx.input(|i| i.time) - at) / SWITCH_SECONDS;
    if t < 1.0 {
        ctx.request_repaint();
    }
    theme::ease_out(t as f32)
}

impl App {
    /// Switches screen. A switch from the keyboard (Ctrl+P) is instant: an
    /// action repeated many times a day should never wait for an animation.
    pub(super) fn switch_screen(&mut self, screen: Screen, ctx: &egui::Context, animate: bool) {
        if self.screen != screen {
            self.screen = screen;
            self.practice.switch_animated = animate;
            self.practice.switched_at = animate.then(|| ctx.input(|i| i.time));
        }
    }

    pub(super) fn practice_state(&self) -> PracticeState {
        self.audio.controller.as_ref().map(|c| c.shared().practice()).unwrap_or_default()
    }

    pub(super) fn toggle_practice(&mut self) {
        if self.practice_state().running {
            if let Some(controller) = &mut self.audio.controller {
                controller.practice_stop();
            }
            return;
        }
        if self.refuse_while_stalled() {
            return;
        }
        // One click at a time: the song stops first.
        if self.playing {
            self.stop();
        }
        self.sync_practice();
        match &mut self.audio.controller {
            Some(controller) => {
                controller.practice_start();
            }
            None => self.report_error("No sound: choose an audio device in Options > Audio settings."),
        }
    }

    /// Starts the count and the Speed Trainer over, if the click is running.
    fn restart_practice(&mut self) {
        if self.practice_state().running {
            self.sync_practice();
            if let Some(controller) = &mut self.audio.controller {
                controller.practice_start();
            }
        }
    }

    /// Sends changed settings to the engine. Called every frame.
    pub(super) fn sync_practice(&mut self) {
        let mut wanted = self.settings.practice.sanitized();
        if self.practice.silent {
            wanted.volume = 0.0;
        }
        if self.practice.sent != Some(wanted) {
            // If the engine's queue is full, it is tried again next frame.
            if let Some(controller) = &mut self.audio.controller {
                if controller.set_practice(wanted) {
                    if self.practice.sent.is_some() && !self.practice.silent {
                        self.practice.unsaved = true;
                    }
                    self.practice.sent = Some(wanted);
                }
            }
        }
        // Playing the song stops the practice click.
        if self.playing && self.practice_state().running {
            if let Some(controller) = &mut self.audio.controller {
                controller.practice_stop();
            }
        }
    }

    /// The tempo the − / + buttons and Tap change: the start tempo while the
    /// Speed Trainer is on.
    fn edited_bpm(&mut self) -> &mut f64 {
        let p = &mut self.settings.practice;
        if p.trainer.enabled { &mut p.trainer.start_bpm } else { &mut p.bpm }
    }

    fn nudge_bpm(&mut self, by: f64) {
        self.practice.snap_bpm = true;
        let bpm = self.edited_bpm();
        *bpm = (bpm.round() + by).clamp(MIN_BPM, MAX_BPM);
    }

    fn tap(&mut self, now: f64) {
        self.practice.snap_bpm = true;
        let taps = &mut self.practice.taps;
        if taps.last().is_some_and(|last| now - last > TAP_RESET_SECONDS) {
            taps.clear();
        }
        taps.push(now);
        if taps.len() > 8 {
            taps.remove(0);
        }
        if taps.len() >= 2 {
            let span = taps[taps.len() - 1] - taps[0];
            let bpm = 60.0 * (taps.len() - 1) as f64 / span;
            *self.edited_bpm() = bpm.round().clamp(MIN_BPM, MAX_BPM);
        }
    }
}

/// A shortcut that only works on the Practice screen.
pub(super) fn shortcut(app: &mut App, action: Action, ctx: &egui::Context) {
    match action {
        Action::Click => app.toggle_practice(),
        Action::TempoUp => app.nudge_bpm(1.0),
        Action::TempoDown => app.nudge_bpm(-1.0),
        Action::Tap => app.tap(ctx.input(|i| i.time)),
        Action::SongPlay => app.toggle_song(),
        _ => {}
    }
}

/// Arrange or Practice, in the middle of the top bar.
pub(super) fn tabs(app: &mut App, ui: &mut Ui) {
    let mut screen = app.screen;
    let seconds = if app.practice.switch_animated { 0.3 } else { 0.0 };
    let options = [(Screen::Arrange, "Arrange"), (Screen::Practice, "Practice")];
    if controls::segmented_sized(ui, "screen", &mut screen, &options, 30.0, 13.0, seconds) {
        app.switch_screen(screen, ui.ctx(), true);
    }
}

/// The whole Practice screen.
pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let state = app.practice_state();
    let now = ui.input(|i| i.time);
    if state.running {
        if state.beats != app.practice.last_beats && state.beats > 0 {
            app.practice.flashes[state.beat_in_bar as usize % 16] = now;
        }
        // Repaints every frame so beats light up on time.
        ui.ctx().request_repaint();
    }
    app.practice.last_beats = state.beats;
    // Reaching the target tempo earns a word from a guitar great.
    app.practice.goal.follow(state.running && state.at_target, now);
    let shake = app.practice.goal.shake(now);

    let arrive = arrival(app, ui.ctx());
    let margin = egui::Margin { left: MARGIN as i8, right: 0, top: 0, bottom: MARGIN as i8 };
    egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(margin)).show(ui, |ui| {
        ui.set_opacity(arrive);
        let area = ui.available_rect_before_wrap().translate(shake + Vec2::new(0.0, (1.0 - arrive) * 18.0));
        // The left island gives way before the settings beside it do.
        let left = (area.width() - 700.0).clamp(330.0, LEFT_WIDTH);
        let island = Rect::from_min_size(area.min, Vec2::new(left, area.height()));
        ui.painter().rect_filled(island, CornerRadius::same(controls::ISLAND), island_fill(app, &state, now));
        metronome_island(app, ui, island, &state, now);

        let right = Rect::from_min_max(Pos2::new(island.right() + GAP, area.top()), area.max);
        let mut side = ui.new_child(UiBuilder::new().max_rect(right).layout(Layout::top_down(egui::Align::Min)).id_salt("practice-cards"));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut side, |ui| {
            ui.spacing_mut().item_spacing.y = GAP;
            // The scroll bar has its own room beside the cards.
            let width = ui.available_width().min(right.width() - MARGIN);
            cards(app, ui, width, &state);
        });
    });
    let beat = (state.running && state.beats > 0).then(|| Beat {
        age: (now - app.practice.flashes[state.beat_in_bar as usize % 16]).max(0.0) as f32,
        first: state.beat_in_bar == 0,
        count: state.beats,
    });
    app.practice.goal.show(ui.ctx(), now, beat);
}

/// The metronome's island lifts by a shade on each beat, more on the first.
fn island_fill(app: &App, state: &PracticeState, now: f64) -> Color32 {
    let t = theme::c();
    let lightning = app.practice.goal.lightning(now);
    if lightning > 0.01 {
        return theme::mix(t.island, theme::bright(), lightning);
    }
    if !state.running {
        return t.island;
    }
    let beat = flash(app.practice.flashes[state.beat_in_bar as usize % 16], now);
    let strength = if state.beat_in_bar == 0 { 0.55 } else { 0.28 };
    theme::mix(t.island, t.raised, beat * strength)
}

/// 1 the moment a beat lands, fading to 0.
fn flash(at: f64, now: f64) -> f32 {
    let age = now - at;
    if !(0.0..2.0).contains(&age) { 0.0 } else { (-age / 0.16).exp() as f32 }
}

/// The beat dots' flash: full brightness for a moment, then a slower fade, so
/// the light is easy to see.
fn dot_flash(at: f64, now: f64) -> f32 {
    let age = now - at;
    if !(0.0..2.0).contains(&age) {
        0.0
    } else if age < 0.07 {
        1.0
    } else {
        (-(age - 0.07) / 0.3).exp() as f32
    }
}

/// A round-cornered island of settings.
fn card(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) -> f32 {
    egui::Frame::NONE
        .fill(theme::c().island)
        .corner_radius(CornerRadius::same(controls::ISLAND))
        .inner_margin(egui::Margin::symmetric(20, 18))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            ui.set_width(width - 40.0);
            ui.vertical(add);
        })
        .response
        .rect
        .height()
}

/// Everything beside the metronome: the song, what the click plays, how it
/// speeds up, and the guitar.
fn cards(app: &mut App, ui: &mut Ui, width: f32, state: &PracticeState) {
    card(ui, width, |ui| song::show(app, ui));

    let metronome = |app: &mut App, ui: &mut Ui| {
        section_title(ui, "Metronome", "What the click plays");
        ui.add_space(8.0);
        metronome_card(app, ui);
    };
    let trainer = |app: &mut App, ui: &mut Ui| {
        ui.horizontal(|ui| {
            section_title(ui, "Speed Trainer", "Raises the tempo as you play");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let t = &mut app.settings.practice.trainer;
                if controls::switch(ui, t.enabled, "Speed Trainer").on_hover_text("Raise the tempo step by step").clicked() {
                    t.enabled = !t.enabled;
                }
            });
        });
        ui.add_space(8.0);
        trainer_card(app, ui, state);
    };
    if width >= 860.0 {
        // Side by side and equally tall: the height is that of the taller one
        // in the frame before.
        let memory = Id::unique("practice-card-height");
        let height = ui.data(|d| d.get_temp::<f32>(memory)).unwrap_or(0.0);
        let first = ((width - GAP) * 0.55).max(490.0);
        let mut tallest = 0.0_f32;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (i, width) in [first, width - GAP - first].into_iter().enumerate() {
                card(ui, width, |ui| {
                    let content = ui
                        .scope(|ui| if i == 0 { metronome(app, ui) } else { trainer(app, ui) })
                        .response
                        .rect
                        .height();
                    tallest = tallest.max(content);
                    if content < height {
                        ui.add_space(height - content - 6.0);
                    }
                });
            }
        });
        if (tallest - height).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(memory, tallest));
            ui.ctx().request_repaint();
        }
    } else {
        card(ui, width, |ui| metronome(app, ui));
        card(ui, width, |ui| trainer(app, ui));
    }

    card(ui, width, |ui| guitar_card(app, ui));
}

/// A section's name, with one plain line saying what it is for.
pub(super) fn section_title(ui: &mut Ui, title: &str, purpose: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add(egui::Label::new(RichText::new(title).font(theme::display(16.0)).color(theme::c().text)).truncate());
        ui.label(RichText::new(purpose).size(12.0).color(theme::c().dim));
    });
}

/// The first of `choices` that fits on one line, or the last of them.
pub(super) fn fitting<'a>(ui: &Ui, choices: &[&'a str], size: f32, room: f32) -> &'a str {
    let width = |text: &str| ui.painter().layout_no_wrap(text.to_string(), theme::regular(size), Color32::PLACEHOLDER).size().x;
    choices.iter().find(|c| width(c) <= room).or(choices.last()).copied().unwrap_or_default()
}

/// The Italian name players use for a tempo.
fn tempo_name(bpm: f64) -> &'static str {
    match bpm.round() as u32 {
        0..=59 => "Largo",
        60..=75 => "Adagio",
        76..=107 => "Andante",
        108..=119 => "Moderato",
        120..=167 => "Allegro",
        168..=199 => "Presto",
        _ => "Prestissimo",
    }
}

/// Beat dots, the metronome, the big tempo, and Start.
fn metronome_island(app: &mut App, ui: &mut Ui, island: Rect, state: &PracticeState, now: f64) {
    let t = theme::c();
    let p = app.settings.practice.sanitized();
    const DOTS: f32 = 30.0;
    const TEMPO: f32 = 104.0;
    const BUTTONS: f32 = 48.0;
    const FOOT: f32 = 56.0;
    let spare = island.height() - DOTS - TEMPO - BUTTONS - FOOT - 48.0;
    let arm = (spare * 0.72).clamp(90.0, 270.0);
    let gap = ((spare - arm) / 4.0).clamp(4.0, 34.0);
    let total = DOTS + arm + TEMPO + BUTTONS + FOOT + 4.0 * gap;
    let mut y = island.center().y - total / 2.0 + FOOT / 4.0;
    let mut row = |height: f32| {
        let rect = Rect::from_min_size(Pos2::new(island.left() + 20.0, y), Vec2::new(island.width() - 40.0, height));
        y += height + gap;
        rect
    };
    let mut child = ui.new_child(UiBuilder::new().max_rect(island).layout(Layout::top_down(egui::Align::Min)).id_salt("practice-metronome"));
    let ui = &mut child;
    ui.set_clip_rect(ui.clip_rect().intersect(island));

    // Beat dots: the first is larger; each lights up on its beat.
    let dots = row(DOTS);
    let beats = p.beats_per_bar as usize;
    let apart = (dots.width() / beats as f32).min(28.0);
    let first_x = dots.center().x - apart * (beats as f32 - 1.0) / 2.0;
    for i in 0..beats {
        let center = Pos2::new(first_x + apart * i as f32, dots.center().y);
        let lit = if state.running { dot_flash(app.practice.flashes[i], now) } else { 0.0 };
        let current = state.running && state.beats > 0 && state.beat_in_bar as usize == i;
        let accent = i == 0 && p.accent;
        let radius = if accent { 8.0 } else { 6.0 } * (1.0 + 0.25 * lit);
        // Solid fills, no halo. Beat one is the brightest.
        let on = if accent { theme::bright() } else { t.violet };
        let resting = if current || (accent && state.running) { t.violet } else { t.track };
        ui.painter().circle_filled(center, radius, theme::mix(resting, on, lit));
    }

    let place = row(arm);
    let size = Vec2::new(arm * 150.0 / 230.0, arm);
    draw_metronome(app, ui, Rect::from_center_size(place.center(), size), state, now);
    app.practice.goal.slot = None;

    // The tempo leads. A Speed Trainer step glides to the new number; a change
    // made by hand shows at once, since waiting for it would feel slow.
    let tempo = row(TEMPO);
    let bpm = if state.running { state.bpm } else { p.starting_bpm() };
    let seconds = if std::mem::take(&mut app.practice.snap_bpm) { 0.0 } else { 0.3 };
    let shown = theme::glide(ui.ctx(), Id::unique("practice-bpm"), bpm as f32, seconds);
    let number = Rect::from_center_size(tempo.center(), Vec2::new((tempo.width() - 116.0).min(210.0), TEMPO));
    let response = ui.interact(number, Id::unique("practice-tempo"), Sense::click_and_drag());
    if response.dragged() {
        // Follows the pointer 1:1 in steps of a quarter BPM per pixel.
        let delta = -response.drag_delta().y * 0.25 + response.drag_delta().x * 0.25;
        app.practice.snap_bpm = true;
        let edited = app.edited_bpm();
        *edited = (*edited + f64::from(delta)).clamp(MIN_BPM, MAX_BPM);
    }
    if response.drag_stopped() {
        let edited = app.edited_bpm();
        *edited = edited.round();
    }
    let punch = app.practice.goal.punch(now);
    // Digits of equal width so the number does not shift as it changes, and
    // tighter tracking, as large type wants.
    theme::paint_tabular(
        ui.painter(),
        Pos2::new(tempo.center().x, tempo.top() + 42.0),
        Align2::CENTER_CENTER,
        &format!("{}", shown.round() as i64),
        // Punched up when the target is reached, in whole steps of 2.
        theme::light(88.0 + (punch * 10.0).round() * 2.0),
        theme::mix(t.text, t.violet, punch),
        0.94,
    );
    let caption = if p.trainer.enabled {
        format!("BPM, Speed Trainer {} to {}", p.trainer.start_bpm.round(), p.trainer.target_bpm.round())
    } else {
        format!("BPM, {}", tempo_name(f64::from(shown)).to_lowercase())
    };
    // Reaching the target takes the caption's place, as a flat badge.
    let reached = theme::fade(ui.ctx(), Id::unique("target-reached"), state.running && state.at_target);
    let line = Pos2::new(tempo.center().x, tempo.bottom() - 9.0);
    ui.painter().text(line, Align2::CENTER_CENTER, caption, theme::regular(13.0), theme::faded(t.dim, 1.0 - reached));
    if reached > 0.0 {
        let text = format!("Target reached, holding at {} BPM", state.bpm.round());
        let galley = ui.painter().layout_no_wrap(text, theme::medium(12.5), theme::faded(t.on_violet, reached));
        let badge = Rect::from_center_size(line + Vec2::new(0.0, (1.0 - reached) * 6.0), galley.size() + Vec2::new(26.0, 10.0));
        ui.painter().rect_filled(badge, CornerRadius::same(13), theme::faded(t.violet, reached));
        ui.painter().galley(badge.center() - galley.size() / 2.0, galley, t.on_violet);
    }
    response.on_hover_text("Drag up or down to change the tempo. Keys: + and −, T to tap.");
    for (icon, side, hint, by) in [(Icon::Minus, -1.0, "Slower (−)", -1.0), (Icon::Plus, 1.0, "Faster (+)", 1.0)] {
        let center = Pos2::new(tempo.center().x + side * (number.width() / 2.0 + 30.0), tempo.top() + 44.0);
        let mut at = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(center, Vec2::splat(44.0))).id_salt(hint));
        if controls::round(&mut at, icon, 44.0, Tone::Solid, hint).clicked() {
            app.nudge_bpm(by);
        }
    }

    // Start is the one main action here; Tap sets the tempo.
    let buttons = row(BUTTONS);
    let (start, tap, between) = (168.0, 82.0, 10.0);
    let left = buttons.center().x - (start + tap + between) / 2.0;
    let mut at = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(left, buttons.top()), Vec2::new(start, BUTTONS))));
    let button = if state.running { Btn::soft("Stop").icon(Icon::Stop) } else { Btn::main("Start").icon(Icon::Play) };
    let started = at.add(button.height(BUTTONS).min_width(start)).on_hover_text(app.keys.hint("Start or stop the click", Action::Click));
    #[cfg(test)]
    {
        app.practice.start_rect = Some(started.rect);
    }
    if started.clicked() {
        app.toggle_practice();
    }
    let place = Rect::from_min_size(Pos2::new(left + start + between, buttons.top()), Vec2::new(tap, BUTTONS));
    let mut at = ui.new_child(UiBuilder::new().max_rect(place).id_salt("tap"));
    // Answers each tap with a short flash.
    let age = (now - app.practice.tapped_at) as f32;
    if (0.0..0.2).contains(&age) {
        ui.ctx().request_repaint();
        let flash = 1.0 - theme::ease_out(age / 0.2);
        let fill = &mut at.visuals_mut().widgets;
        for state in [&mut fill.inactive, &mut fill.hovered] {
            state.weak_bg_fill = theme::mix(state.weak_bg_fill, t.violet, flash * 0.8);
        }
    }
    let hint = app.keys.hint("Tap the beat to set the tempo", Action::Tap);
    if at.add(Btn::soft("Tap").height(BUTTONS).min_width(tap)).on_hover_text(hint).clicked() {
        app.practice.tapped_at = now;
        app.tap(now);
    }

    let foot = row(FOOT);
    let mut at = ui.new_child(UiBuilder::new().max_rect(foot).layout(Layout::top_down(Align::Center)).id_salt("practice-foot"));
    let (line, _) = at.allocate_exact_size(Vec2::new(foot.width(), 18.0), Sense::hover());
    if state.running {
        let seconds = state.elapsed as u64;
        let status = format!("Bar {}, beat {}   {}:{:02}", state.bar.max(1), state.beat_in_bar + 1, seconds / 60, seconds % 60);
        // Equal-width digits keep the line still while the count runs.
        theme::paint_tabular(at.painter(), line.center(), Align2::CENTER_CENTER, &status, theme::regular(13.0), t.dim, 1.0);
    } else {
        let how = match app.keys.text(Action::Click) {
            key if key.is_empty() => "Start runs the click".to_string(),
            key => format!("{key} starts and stops the click"),
        };
        at.painter().text(line.center(), Align2::CENTER_CENTER, how, theme::regular(13.0), t.dim);
    }
    sound_notice(app, &mut at);
}

/// The Arrange screen's messages are hidden here, so a missing sound card or
/// any other error is shown under Start, where the player is looking.
fn sound_notice(app: &mut App, ui: &mut Ui) {
    let problem = if app.audio.controller.is_none() {
        let why = app.audio.error.clone().unwrap_or_else(|| "no audio device is open".to_string());
        Some(format!("No sound: {why}"))
    } else {
        app.status.as_ref().filter(|(_, _, error)| *error).map(|(message, ..)| message.clone())
    };
    let Some(problem) = problem else { return };
    ui.label(RichText::new(problem).size(12.5).color(theme::c().red_text));
    if app.audio.controller.is_none() && ui.add(Btn::soft("Audio settings...").height(28.0)).clicked() {
        app.open_audio_settings();
    }
}

/// The metronome, its arm swinging with the click: it reaches one end exactly
/// on each beat. The weight sits higher at slow tempos, as on a real one.
fn draw_metronome(app: &App, ui: &Ui, rect: Rect, state: &PracticeState, now: f64) {
    let held = app.practice.goal.held_beat;
    let running = state.running || held.is_some();
    let bpm = if state.running { state.bpm } else { app.settings.practice.sanitized().starting_bpm() };
    let beat = held.or((state.running && state.beats > 0).then(|| Beat {
        age: (now - app.practice.flashes[state.beat_in_bar as usize % 16]).max(0.0) as f32,
        first: state.beat_in_bar == 0,
        count: state.beats,
    }));
    let target = beat.map_or(0.0, |b| {
        let frac = (b.age * bpm.max(1.0) as f32 / 60.0).clamp(0.0, 1.0);
        metronome::swing(frac, b.side())
    });
    // Follows the beat exactly while running. On Stop it settles upright from
    // wherever it is, never jumping.
    let seconds = if running { 0.0 } else { 0.5 };
    let swing = theme::glide(ui.ctx(), Id::unique("metronome-arm"), target, seconds);
    let power = theme::glide(ui.ctx(), Id::unique("metronome-power"), if running { 1.0 } else { 0.0 }, 0.4);
    let pose = metronome::Pose {
        swing,
        beat: beat.map(|b| b.age),
        first: beat.is_some_and(|b| b.first),
        power,
        weight: 1.0 - ((bpm - MIN_BPM) / (MAX_BPM - MIN_BPM)) as f32,
    };
    // In a small window all of it is drawn smaller, in the same shape.
    const LEAST: f32 = 240.0;
    if rect.height() >= LEAST {
        metronome::draw(ui.painter(), rect, pose);
        return;
    }
    let scale = rect.height() / LEAST;
    let foot = rect.center_bottom();
    let whole = Rect::from_min_max(foot - Vec2::new(LEAST * 0.33, LEAST), foot + Vec2::new(LEAST * 0.33, 0.0));
    let mut painter = ui.painter().clone();
    // The clip shrinks with the drawing, so it is not the island's own, which
    // would then cut the top off.
    painter.set_clip_rect(whole.expand(60.0));
    let first = painter.add(egui::Shape::Noop);
    metronome::draw(&painter, whole, pose);
    let last = painter.add(egui::Shape::Noop);
    let smaller = egui::emath::TSTransform::new(foot.to_vec2() * (1.0 - scale), scale);
    ui.ctx().graphics_mut(|g| g.entry(painter.layer_id()).transform_range(first, last, smaller));
}

pub(super) const LABEL_WIDTH: f32 = 60.0;

pub(super) fn field_row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(LABEL_WIDTH, 32.0), Sense::hover());
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, theme::regular(13.0), theme::c().dim);
        add(ui);
    });
}

/// The time signatures most players reach for.
const TIME_PRESETS: [(u32, u32, &str); 5] = [(2, 4, "2/4"), (3, 4, "3/4"), (4, 4, "4/4"), (6, 8, "6/8"), (7, 8, "7/8")];

fn metronome_card(app: &mut App, ui: &mut Ui) {
    let p = &mut app.settings.practice;

    // Time: the common signatures in one row; Other opens a custom one.
    let current = (p.beats_per_bar, p.beat_value);
    let preset = TIME_PRESETS.iter().find(|(b, v, _)| (*b, *v) == current).map(|(b, v, _)| (*b, *v));
    let mut choice = if app.practice.custom_time { None } else { preset };
    let mut options: Vec<(Option<(u32, u32)>, &str)> = TIME_PRESETS.iter().map(|(b, v, l)| (Some((*b, *v)), *l)).collect();
    options.push((None, "Other"));
    field_row(ui, "Time", |ui| {
        if controls::segmented(ui, "time", &mut choice, &options) {
            match choice {
                Some((beats, value)) => {
                    (p.beats_per_bar, p.beat_value) = (beats, value);
                    app.practice.custom_time = false;
                }
                None => app.practice.custom_time = true,
            }
        }
    });
    if choice.is_none() {
        field_row(ui, "", |ui| {
            ui.add(egui::DragValue::new(&mut p.beats_per_bar).range(1..=16).speed(0.05).suffix(" beats"))
                .on_hover_text("Beats in each bar: drag or type");
            ui.label(RichText::new("of").color(theme::c().dim));
            let mut value = p.beat_value;
            controls::segmented(ui, "beat-value", &mut value, &[(2, "2"), (4, "4"), (8, "8"), (16, "16")]);
            p.beat_value = value;
        });
    }

    // Feel: what plays between the beats, drawn as notes.
    field_row(ui, "Feel", |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for sub in Subdivision::ALL {
            if note_tile(ui, sub, p.subdivision == sub) {
                p.subdivision = sub;
            }
        }
    });

    field_row(ui, "Sound", |ui| {
        let options: Vec<(ClickSound, &str)> = ClickSound::ALL.iter().map(|s| (*s, s.label())).collect();
        controls::segmented(ui, "sound", &mut p.sound, &options);
        if controls::chip(ui, p.accent, "Accent 1", "Play the first beat of each bar higher") {
            p.accent = !p.accent;
        }
    });
    field_row(ui, "Volume", |ui| {
        let mut volume = p.volume;
        let width = (ui.available_width() - 52.0).max(80.0);
        if controls::slider(ui, &mut volume, 0.0..=1.0, false, width, theme::c().violet, "Click volume").changed() {
            p.volume = volume;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(format!("{:.0}%", p.volume * 100.0)).color(theme::c().dim));
        });
    });
}

/// A tile showing a subdivision as notes, with its name below.
fn note_tile(ui: &mut Ui, sub: Subdivision, chosen: bool) -> bool {
    let t = theme::c();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(78.0, 60.0), Sense::click());
    let on = theme::fade(ui.ctx(), response.id.with("on"), chosen);
    let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
    let body = theme::pressed(rect, theme::press(ui, &response));
    let painter = ui.painter();
    painter.rect_filled(body, CornerRadius::same(16), theme::mix(theme::mix(t.raised, t.raised_hover, hover), t.violet_soft, on));
    let ink = theme::mix(theme::mix(t.dim, t.text, hover * 0.5), t.violet_text, on);
    draw_notes(painter, Pos2::new(body.center().x, body.top() + 24.0), sub, ink);
    let name = match sub {
        Subdivision::None => "Quarter",
        Subdivision::Eighths => "Eighths",
        Subdivision::Triplets => "Triplets",
        Subdivision::Sixteenths => "Sixteenths",
    };
    painter.text(body.center_bottom() - Vec2::new(0.0, 8.0), Align2::CENTER_BOTTOM, name, theme::medium(12.0), ink);
    theme::focus(ui, &response, rect, 16, name);
    response.on_hover_text(format!("{} click{} per beat", sub.ticks_per_beat(), if sub.ticks_per_beat() == 1 { "" } else { "s" })).clicked()
}

/// Note heads with stems, beamed together; triplets get a small 3.
fn draw_notes(painter: &egui::Painter, center: Pos2, sub: Subdivision, ink: Color32) {
    let count = sub.ticks_per_beat() as usize;
    let gap = 9.0;
    let base = center + Vec2::new(-gap * (count as f32 - 1.0) / 2.0, 7.0);
    let stem_height = 17.0;
    let mut tops = Vec::new();
    for i in 0..count {
        let head = base + Vec2::new(gap * i as f32, 0.0);
        painter.add(egui::Shape::ellipse_filled(head, Vec2::new(3.6, 2.8), ink));
        let x = head.x + 3.0;
        painter.vline(x, head.y - stem_height..=head.y - 1.0, Stroke::new(1.3, ink));
        tops.push(Pos2::new(x, head.y - stem_height));
    }
    if count > 1 {
        let (first, last) = (tops[0], tops[count - 1]);
        let beams = if sub == Subdivision::Sixteenths { 2 } else { 1 };
        for b in 0..beams {
            let y = first.y + b as f32 * 4.0;
            painter.rect_filled(Rect::from_min_max(Pos2::new(first.x - 0.6, y), Pos2::new(last.x + 0.6, y + 2.4)), CornerRadius::ZERO, ink);
        }
        if sub == Subdivision::Triplets {
            painter.text(Pos2::new((first.x + last.x) / 2.0, first.y - 2.0), Align2::CENTER_BOTTOM, "3", FontId::proportional(9.0), ink);
        }
    }
}

fn trainer_card(app: &mut App, ui: &mut Ui, state: &PracticeState) {
    let mut restart = false;
    {
        let t = &mut app.settings.practice.trainer;
        let enabled = t.enabled;
        ui.add_enabled_ui(enabled, |ui| {
            field_row(ui, "Tempo", |ui| {
                ui.add(egui::DragValue::new(&mut t.start_bpm).range(MIN_BPM..=MAX_BPM).speed(0.3).max_decimals(0))
                    .on_hover_text("Start tempo");
                ui.label(RichText::new("to").color(theme::c().dim));
                ui.add(egui::DragValue::new(&mut t.target_bpm).range(MIN_BPM..=MAX_BPM).speed(0.3).max_decimals(0))
                    .on_hover_text("Target tempo: it holds here");
                ui.label(RichText::new("BPM").color(theme::c().dim));
            });
            field_row(ui, "Step", |ui| {
                ui.add(egui::DragValue::new(&mut t.step_bpm).range(1.0..=50.0).speed(0.1).max_decimals(0).prefix("+ ").suffix(" BPM"));
                ui.label(RichText::new("every").color(theme::c().dim));
                ui.add(egui::DragValue::new(&mut t.every).range(1..=999).speed(0.1));
            });
            field_row(ui, "", |ui| {
                controls::segmented(ui, "step-unit", &mut t.unit, &[(StepUnit::Bars, "bars"), (StepUnit::Seconds, "seconds")]);
            });
        });

        // Progress from the start tempo to the target, easing as it moves,
        // with the two tempos at its ends.
        let span = t.target_bpm - t.start_bpm;
        let now_bpm = if state.running { state.bpm } else { t.start_bpm };
        let fraction = if span.abs() < 1e-9 { 1.0 } else { ((now_bpm - t.start_bpm) / span).clamp(0.0, 1.0) } as f32;
        let shown = theme::glide(ui.ctx(), Id::unique("trainer-progress"), fraction, 0.3);
        ui.add_space(6.0);
        controls::progress(ui, ui.available_width(), if enabled { shown } else { 0.0 });
        let note = if !enabled {
            "Switch it on to raise the tempo as you play.".to_string()
        } else if !state.running {
            let unit = match (t.unit, t.every) {
                (StepUnit::Bars, 1) => "bar".to_string(),
                (StepUnit::Seconds, 1) => "second".to_string(),
                (StepUnit::Bars, n) => format!("{n} bars"),
                (StepUnit::Seconds, n) => format!("{n} seconds"),
            };
            format!("Starts at {} and adds {} every {unit}.", t.start_bpm.round(), t.step_bpm.round())
        } else if state.at_target {
            format!("Holding at {} BPM.", state.bpm.round())
        } else {
            let left = state.until_step;
            match t.unit {
                StepUnit::Bars => {
                    let bars = left.max(1.0).round() as u64;
                    format!("Next step in {bars} bar{}", if bars == 1 { "" } else { "s" })
                }
                StepUnit::Seconds => format!("Next step in {:.0} s", left.ceil().max(1.0)),
            }
        };
        // The two tempos stand at the ends of the bar, the note between them.
        let (ends, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
        let painter = ui.painter();
        painter.text(ends.left_center(), Align2::LEFT_CENTER, format!("{}", t.start_bpm.round()), theme::regular(12.0), theme::c().dim);
        painter.text(ends.right_center(), Align2::RIGHT_CENTER, format!("{}", t.target_bpm.round()), theme::regular(12.0), theme::c().dim);
        painter.text(ends.center(), Align2::CENTER_CENTER, note, theme::regular(12.0), theme::c().dim);
        if enabled && state.running {
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 28.0), Layout::right_to_left(Align::Center), |ui| {
                restart = ui.add(Btn::quiet("Reset").height(28.0)).on_hover_text("Back to the start tempo").clicked();
            });
        }
    }
    if restart {
        app.restart_practice();
    }
}

fn guitar_card(app: &mut App, ui: &mut Ui) {
    // The song's own track is not the one the guitar plays through.
    let song_track = app.session.project.song.as_ref().map(|s| s.track);
    let tracks: Vec<(TrackId, String)> =
        app.session.project.tracks.iter().filter(|t| Some(t.id) != song_track).map(|t| (t.id, t.name.clone())).collect();
    if tracks.is_empty() {
        ui.horizontal(|ui| {
            section_title(ui, "Your guitar", "Add a track to play your guitar through its effects");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Btn::soft("Add track").icon(Icon::Plus)).clicked() {
                    app.session.add_track();
                }
            });
        });
        return;
    }
    let valid = app.practice.track.filter(|id| tracks.iter().any(|(t, _)| t == id));
    let chosen = valid
        .or_else(|| app.session.project.tracks.iter().find(|t| t.armed && Some(t.id) != song_track).map(|t| t.id))
        .or(app.session.selected_track.filter(|id| tracks.iter().any(|(t, _)| t == id)))
        .unwrap_or(tracks[0].0);
    app.practice.track = Some(chosen);

    ui.horizontal(|ui| {
        section_title(ui, "Your guitar", "Play through a track's effects");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let level = app.levels.get(&Some(chosen));
            let peak = level.map_or(0.0, |l| l.peak[0].max(l.peak[1]));
            let hold = level.map_or(0.0, |l| l.hold[0].max(l.hold[1]));
            controls::level_bar(ui, 150.0, peak, hold);
            ui.add_space(4.0);
            let find = ui
                .add_enabled(app.recording_from.is_none(), Btn::quiet("Input levels..."))
                .on_hover_text("See which input your guitar is on, and how loud it arrives.");
            if find.clicked() {
                app.open_input_levels(Some(chosen));
            }
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let name = tracks.iter().find(|(t, _)| *t == chosen).map_or("", |(_, n)| n.as_str());
        controls::combo("practice-track").width(160.0).selected_text(name).show_ui(ui, |ui| {
            for (id, name) in &tracks {
                if ui.selectable_label(*id == chosen, name).clicked() {
                    app.practice.track = Some(*id);
                }
            }
        });
        ui.add_space(6.0);
        tracks::button_line(app, ui, chosen);
    });
    if app.session.project.song.is_some() {
        ui.horizontal(|ui| {
            let only = app.settings.song_and_guitar_only;
            let switch = controls::switch(ui, only, "Hear only the song and your guitar")
                .on_hover_text("Mutes the other tracks while you practise here. The project keeps them as they are.");
            ui.label(RichText::new("Only the song and your guitar").color(if only { theme::c().text } else { theme::c().dim }));
            if switch.clicked() {
                app.settings.song_and_guitar_only = !only;
                // Tests leave the real settings file alone.
                if cfg!(not(test)) {
                    if let Err(e) = app.settings.save() {
                        app.report_error(format!("Could not save settings: {e}"));
                    }
                }
            }
        });
    }
    let (hint, color) = match hearing::why_silent(&app.session.project, chosen, app.position(), hearing::device(app)) {
        None => (
            "Monitoring is on: your input plays through this track's effects, with the click. Use headphones.".to_string(),
            theme::c().dim,
        ),
        Some(why) => (why.explain(), if why.is_fault() { theme::c().warn } else { theme::c().dim }),
    };
    ui.label(RichText::new(hint).size(12.0).color(color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_beat_dots_flash_at_full_brightness_first() {
        assert_eq!(dot_flash(1.0, 1.0), 1.0);
        assert_eq!(dot_flash(1.0, 1.05), 1.0);
        assert!(dot_flash(1.0, 1.2) > 0.6);
        assert_eq!(dot_flash(1.0, 0.5), 0.0);
    }
}
