//! The Practice screen: a metronome that runs on its own, apart from the song,
//! with a Speed Trainer that raises the tempo step by step, and a guitar track
//! to play through.

use super::goal::{Beat, Goal};
use super::{Action, App, hearing, metronome, song, theme, tracks};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2,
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
const CARD_WIDTH: f32 = 440.0;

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

/// The Arrange | Practice tabs, at the right of the menu bar. The underline
/// glides to the chosen tab.
pub(super) fn tabs(app: &mut App, ui: &mut Ui) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let mut rects = [Rect::NOTHING; 2];
        // Right to left: Practice first.
        let hint = |words| app.keys.hint(words, Action::SwitchScreen);
        let (practice_hint, arrange_hint) = (hint("Metronome and Speed Trainer"), hint("Tracks and items"));
        for (i, (screen, label, hint)) in
            [(Screen::Practice, "Practice", practice_hint), (Screen::Arrange, "Arrange", arrange_hint)]
                .into_iter()
                .enumerate()
        {
            let chosen = app.screen == screen;
            let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), theme::TEXT);
            let (rect, response) = ui.allocate_exact_size(galley.size() + Vec2::new(20.0, 8.0), Sense::click());
            let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
            let on = theme::fade(ui.ctx(), response.id.with("on"), chosen);
            if hover > 0.0 {
                ui.painter().rect_filled(rect, CornerRadius::same(5), theme::mix(theme::PANEL, theme::CONTROL, hover));
            }
            let color = theme::mix(theme::TEXT_DIM, theme::TEXT, on.max(hover * 0.6));
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
            if response.on_hover_text(hint).clicked() {
                app.switch_screen(screen, ui.ctx(), true);
            }
            rects[1 - i] = rect;
        }
        let seconds = if app.practice.switch_animated { 0.22 } else { 0.0 };
        let at = theme::glide(ui.ctx(), Id::unique("screen-tab"), (app.screen == Screen::Practice) as u8 as f32, seconds);
        let lerp = |a: f32, b: f32| a + (b - a) * at;
        let (a, b) = (rects[0], rects[1]);
        let line = Rect::from_min_max(
            Pos2::new(lerp(a.left(), b.left()) + 8.0, a.bottom() - 2.0),
            Pos2::new(lerp(a.right(), b.right()) - 8.0, a.bottom()),
        );
        ui.painter().rect_filled(line, CornerRadius::same(1), theme::ACCENT);
        ui.separator();
    });
}

/// The Practice screen's colours: black, white and violet, on pure black.
const P: &theme::Palette = &theme::PRACTICE;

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
    let frame = egui::Frame::NONE.fill(P.background);
    egui::CentralPanel::default().frame(frame).show(ui, |ui| {
        theme::use_palette(ui, P);
        paint_backdrop(ui, &state, now, app);
        ui.set_opacity(arrive);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(26.0 + (1.0 - arrive) * 18.0 + shake.y);
            let width = (CARD_WIDTH * 2.0 + 16.0).min(ui.available_width() - 32.0);
            let margin = ((ui.available_width() - width) / 2.0).max(16.0);
            ui.horizontal(|ui| {
                ui.add_space(margin + shake.x);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    hero(app, ui, &state, now);
                    ui.add_space(22.0);
                    sheet(app, ui, width, &state);
                    // Keeps the height the same while the screen shakes.
                    ui.add_space(24.0 - shake.y);
                });
            });
        });
    });
    let beat = (state.running && state.beats > 0).then(|| Beat {
        age: (now - app.practice.flashes[state.beat_in_bar as usize % 16]).max(0.0) as f32,
        first: state.beat_in_bar == 0,
        count: state.beats,
    });
    app.practice.goal.show(ui.ctx(), now, beat);
}

/// A flat background that lifts by a shade on each beat, more on the first.
fn paint_backdrop(ui: &Ui, state: &PracticeState, now: f64, app: &App) {
    let lightning = app.practice.goal.lightning(now);
    if lightning > 0.01 {
        let rect = ui.max_rect();
        ui.painter_at(rect).rect_filled(rect, CornerRadius::ZERO, theme::mix(P.background, Color32::WHITE, lightning));
        return;
    }
    if !state.running {
        return;
    }
    let beat = flash(app.practice.flashes[state.beat_in_bar as usize % 16], now);
    let strength = if state.beat_in_bar == 0 { 0.55 } else { 0.28 };
    if beat * strength > 0.01 {
        let rect = ui.max_rect();
        ui.painter_at(rect).rect_filled(rect, CornerRadius::ZERO, theme::mix(P.background, P.control, beat * strength));
    }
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

/// All settings on one surface, divided by hairlines rather than split into
/// separate cards: what the click plays at the left, how it speeds up at the
/// right, and the guitar along the bottom.
fn sheet(app: &mut App, ui: &mut Ui, width: f32, state: &PracticeState) {
    const PAD: f32 = 20.0;
    egui::Frame::NONE
        .fill(P.panel)
        .stroke(Stroke::new(1.0, P.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::same(PAD as i8))
        .show(ui, |ui| {
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                let inner = width - 2.0 * PAD - 2.0;
                ui.set_width(inner);
                song::idea_row(app, ui);
                divider(ui, PAD);
                song::show(app, ui);
                divider(ui, PAD);
                let side_by_side = inner >= 820.0;
                let gap = 2.0 * PAD + 1.0;
                let column = if side_by_side { (inner - gap) / 2.0 } else { inner };
                let metronome = |app: &mut App, ui: &mut Ui| {
                    section_title(ui, "Metronome", "What the click plays");
                    metronome_card(app, ui);
                };
                let trainer = |app: &mut App, ui: &mut Ui| {
                    ui.horizontal(|ui| {
                        section_title(ui, "Speed Trainer", "Raises the tempo as you play");
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            let t = &mut app.settings.practice.trainer;
                            if switch(ui, t.enabled, "Raise the tempo step by step") {
                                t.enabled = !t.enabled;
                            }
                        });
                    });
                    ui.add_space(12.0);
                    trainer_card(app, ui, state);
                };
                if side_by_side {
                    let top = ui.cursor().min;
                    let heights = ui
                        .horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let a = column_ui(app, ui, column, metronome);
                            ui.add_space(gap);
                            let b = column_ui(app, ui, column, trainer);
                            a.max(b)
                        })
                        .inner;
                    let x = top.x + column + gap / 2.0;
                    ui.painter().vline(x, top.y..=top.y + heights, Stroke::new(1.0, P.border));
                } else {
                    metronome(app, ui);
                    divider(ui, PAD);
                    trainer(app, ui);
                }
                divider(ui, PAD);
                section_title(ui, "Guitar", "Play through a track's effects");
                guitar_card(app, ui);
            });
        });
}

/// A fixed-width column; returns its height.
fn column_ui(app: &mut App, ui: &mut Ui, width: f32, add: impl FnOnce(&mut App, &mut Ui)) -> f32 {
    ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(width);
        // The row of columns sets no gap of its own; rows inside keep theirs.
        ui.spacing_mut().item_spacing.x = 6.0;
        add(app, ui);
    })
    .response
    .rect
    .height()
}

fn divider(ui: &mut Ui, pad: f32) {
    ui.add_space(pad - 4.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, P.border));
    ui.add_space(pad - 4.0);
}

/// A section's name, with one plain line saying what it is for.
pub(super) fn section_title(ui: &mut Ui, title: &str, purpose: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(RichText::new(title).size(15.0).strong().color(P.text));
        ui.label(RichText::new(purpose).size(12.0).color(P.text_dim));
    });
    ui.add_space(12.0);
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

/// Beat dots, the big tempo, and Start.
fn hero(app: &mut App, ui: &mut Ui, state: &PracticeState, now: f64) {
    let p = app.settings.practice.sanitized();
    let width = ui.available_width();
    // Left of the − tempo + group is free: the quote card goes there.
    let top = ui.cursor().min;
    // Measured as if the screen stood still, so a shake never rewraps it.
    let still = top - app.practice.goal.shake(now);
    let left = ui.clip_rect().left() + 24.0;
    let minus = still.x + (width - 320.0) / 2.0 - 28.0;
    let free = minus - left;
    app.practice.goal.slot = (free >= 380.0).then(|| {
        let w = free.min(540.0);
        Rect::from_min_size(Pos2::new(minus - w, still.y + 40.0), Vec2::new(w, 200.0))
    });
    // A metronome drawing at the right, when there is room for it.
    if width >= 760.0 {
        let rect = Rect::from_min_size(Pos2::new(top.x + width - 150.0, top.y + 6.0), Vec2::new(150.0, 230.0));
        draw_metronome(app, ui, rect, state, now);
    }

    // Beat dots: the first is larger; each lights up on its beat.
    let beats = p.beats_per_bar as usize;
    let gap = if beats > 8 { 30.0 } else { 40.0 };
    let (row, _) = ui.allocate_exact_size(Vec2::new(width, 44.0), Sense::hover());
    let painter = ui.painter();
    let first_x = row.center().x - gap * (beats as f32 - 1.0) / 2.0;
    for i in 0..beats {
        let center = Pos2::new(first_x + gap * i as f32, row.center().y);
        let lit = if state.running { dot_flash(app.practice.flashes[i], now) } else { 0.0 };
        let current = state.running && state.beats > 0 && state.beat_in_bar as usize == i;
        let accent = i == 0 && p.accent;
        let radius = if accent { 11.0 } else { 8.0 } * (1.0 + 0.22 * lit);
        // Beat one lights pure white, the others full violet: solid fills, no halo.
        let on = if accent { Color32::WHITE } else { P.accent };
        let resting = if current { theme::shade(P.accent, 0.7) } else { P.control_hover };
        painter.circle_filled(center, radius, theme::mix(resting, on, lit));
        painter.circle_stroke(center, radius, Stroke::new(1.0, theme::mix(P.edge, on, lit.max(current as u8 as f32 * 0.5))));
    }

    // The tempo leads. A Speed Trainer step glides to the new number; a change
    // made by hand shows at once, since waiting for it would feel slow.
    let bpm = if state.running { state.bpm } else { p.starting_bpm() };
    let seconds = if std::mem::take(&mut app.practice.snap_bpm) { 0.0 } else { 0.3 };
    let shown = theme::glide(ui.ctx(), Id::unique("practice-bpm"), bpm as f32, seconds);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let middle = 220.0;
        // Centre the − tempo + group; Tap hangs off its right side.
        let group = 44.0 + 6.0 + middle + 6.0 + 44.0;
        ui.add_space(((width - group) / 2.0).max(0.0));
        if round_button(ui, "−", "Slower (−)") {
            app.nudge_bpm(-1.0);
        }
        ui.add_space(6.0);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(middle, 96.0), Sense::click_and_drag());
        let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered() || response.dragged());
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
        let painter = ui.painter();
        // Digits of equal width so the number does not shift as it changes,
        // and tighter tracking, as large type wants.
        theme::paint_tabular(
            painter,
            rect.center() - Vec2::new(0.0, 10.0),
            Align2::CENTER_CENTER,
            &format!("{}", shown.round() as i64),
            // Punched up when the target is reached, in whole steps of 2.
            FontId::proportional(78.0 + (punch * 13.0).round() * 2.0),
            theme::mix(theme::mix(P.text, Color32::WHITE, hover * 0.6), P.accent, punch),
            0.92,
        );
        let caption = if p.trainer.enabled {
            format!("BPM   ·   Speed Trainer {} to {}", p.trainer.start_bpm.round(), p.trainer.target_bpm.round())
        } else {
            format!("BPM   ·   {}", tempo_name(f64::from(shown)))
        };
        painter.text(rect.center_bottom() - Vec2::new(0.0, 8.0), Align2::CENTER_BOTTOM, caption, FontId::proportional(13.0), P.text_dim);
        response.on_hover_text("Drag up or down to change the tempo. Keys: + and −, T to tap.");
        ui.add_space(6.0);
        if round_button(ui, "+", "Faster (+)") {
            app.nudge_bpm(1.0);
        }
        ui.add_space(14.0);
        // Tap sets the tempo, so it sits beside it.
        if tap_button(app, ui, now) {
            app.practice.tapped_at = now;
            app.tap(now);
        }
    });

    // Target reached: a flat badge. It rises 6 px as it fades in.
    let reached = theme::fade(ui.ctx(), Id::unique("target-reached"), state.running && state.at_target);
    let (badge_row, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
    if reached > 0.0 {
        let text = format!("Target reached · holding at {} BPM", state.bpm.round());
        let galley = ui.painter().layout_no_wrap(text, FontId::proportional(12.5), P.on_accent);
        let size = galley.size() + Vec2::new(26.0, 10.0);
        let rect = Rect::from_center_size(badge_row.center() + Vec2::new(0.0, (1.0 - reached) * 6.0), size);
        let painter = ui.painter();
        // Solid colours that blend in from the background, never see-through.
        painter.rect_filled(rect, CornerRadius::same(13), theme::mix(P.background, P.accent, reached));
        painter.galley(rect.center() - galley.size() / 2.0, galley, theme::mix(P.background, P.on_accent, reached));
    }

    // Start stands alone: it is the one main action here.
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(((width - START_WIDTH) / 2.0).max(0.0));
        let hint = app.keys.hint("Start or stop the click", Action::Click);
        let (clicked, _start_rect) = start_button(ui, state.running, &hint);
        if clicked {
            app.toggle_practice();
        }
        #[cfg(test)]
        {
            app.practice.start_rect = Some(_start_rect);
        }
    });
    ui.add_space(10.0);
    let (line, _) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::hover());
    let font = FontId::proportional(12.5);
    if state.running {
        let seconds = state.elapsed as u64;
        let status = format!("Bar {}   ·   Beat {}   ·   {}:{:02}", state.bar.max(1), state.beat_in_bar + 1, seconds / 60, seconds % 60);
        // Equal-width digits keep the line still while the count runs.
        theme::paint_tabular(ui.painter(), line.center(), Align2::CENTER_CENTER, &status, font, P.text_dim, 1.0);
    } else {
        let how = match app.keys.text(Action::Click) {
            key if key.is_empty() => "Start runs the click".to_string(),
            key => format!("{key} starts and stops the click"),
        };
        ui.painter().text(line.center(), Align2::CENTER_CENTER, how, font, P.text_dim);
    }
    sound_notice(app, ui);
}

const START_WIDTH: f32 = 200.0;

/// Tap: a pill that answers each click with a short flash.
fn tap_button(app: &App, ui: &mut Ui, now: f64) -> bool {
    // As tall as the tempo beside it, with the pill level with the number.
    let (column, _) = ui.allocate_exact_size(Vec2::new(72.0, 96.0), Sense::hover());
    let rect = Rect::from_center_size(column.center() - Vec2::new(0.0, 10.0), Vec2::new(72.0, 40.0));
    let response = ui.interact(rect, Id::unique("practice-tap"), Sense::click());
    let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
    let rect = theme::pressed(rect, theme::press(ui, &response));
    let age = (now - app.practice.tapped_at) as f32;
    let flash = if (0.0..0.2).contains(&age) {
        ui.ctx().request_repaint();
        1.0 - theme::ease_out(age / 0.2)
    } else {
        0.0
    };
    let painter = ui.painter();
    let fill = theme::mix(theme::mix(P.control, P.control_hover, hover), P.accent, flash * 0.8);
    painter.rect(rect, CornerRadius::same(20), fill, Stroke::new(1.0, theme::mix(P.edge, P.accent, hover.max(flash))), StrokeKind::Inside);
    painter.text(rect.center(), Align2::CENTER_CENTER, "Tap", FontId::proportional(15.0), theme::mix(P.text, P.on_accent, flash));
    response.on_hover_text(app.keys.hint("Tap the beat to set the tempo", Action::Tap)).clicked()
}

/// The Arrange status bar is hidden here, so a missing sound card or any other
/// error is shown under Start, where the player is looking.
fn sound_notice(app: &mut App, ui: &mut Ui) {
    let problem = if app.audio.controller.is_none() {
        let why = app.audio.error.clone().unwrap_or_else(|| "no audio device is open".to_string());
        Some(format!("No sound: {why}"))
    } else {
        app.status.as_ref().filter(|(_, _, error)| *error).map(|(message, ..)| message.clone())
    };
    let Some(problem) = problem else { return };
    ui.add_space(8.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(problem).size(12.5).color(theme::RECORD));
        if app.audio.controller.is_none() && ui.button("Audio settings").clicked() {
            app.open_audio_settings();
        }
    });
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
    metronome::draw(ui.painter(), rect, pose);
}

fn round_button(ui: &mut Ui, label: &str, hint: &str) -> bool {
    // As tall as the tempo beside it, with the circle level with the number.
    let (column, _) = ui.allocate_exact_size(Vec2::new(44.0, 96.0), Sense::hover());
    let center = column.center() - Vec2::new(0.0, 10.0);
    let response = ui.interact(Rect::from_center_size(center, Vec2::splat(44.0)), Id::unique(("round", label)), Sense::click());
    let ctx = ui.ctx();
    let hover = theme::fade(ctx, response.id.with("hover"), response.hovered());
    let press = theme::press(ui, &response);
    let painter = ui.painter();
    let radius = 20.0 * (1.0 - 0.03 * press);
    painter.circle_filled(center, radius, theme::mix(P.control, P.control_active, hover));
    painter.circle_stroke(center, radius, Stroke::new(1.0, theme::mix(P.edge, P.accent, hover)));
    painter.text(center, Align2::CENTER_CENTER, label, FontId::proportional(22.0), P.text);
    response.on_hover_text(hint).clicked()
}

/// Returns whether it was clicked, and where it is.
fn start_button(ui: &mut Ui, running: bool, hint: &str) -> (bool, Rect) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(START_WIDTH, 46.0), Sense::click());
    let place = rect;
    let ctx = ui.ctx().clone();
    let on = theme::fade(&ctx, response.id.with("on"), running);
    let hover = theme::fade(&ctx, response.id.with("hover"), response.hovered());
    // No breathing while it runs: the beat dots and the arm already show
    // that, and a loop that never stops only distracts.
    let rect = theme::pressed(rect, theme::press(ui, &response));
    let painter = ui.painter();
    let idle = theme::mix(P.accent, Color32::WHITE, hover * 0.12);
    let live = theme::mix(P.control_active, theme::shade(P.accent, 0.6), hover * 0.4);
    let fill = theme::mix(idle, live, on);
    painter.rect(rect, CornerRadius::same(22), fill, Stroke::new(1.0, P.accent), StrokeKind::Inside);
    let text_color = theme::mix(P.on_accent, P.text, on);
    let label = if running { "Stop" } else { "Start" };
    // A small play triangle or stop square beside the word.
    let icon_center = rect.center() - Vec2::new(28.0, 0.0);
    if running {
        painter.rect_filled(Rect::from_center_size(icon_center, Vec2::splat(11.0)), CornerRadius::same(2), text_color);
    } else {
        let at = |x: f32, y: f32| icon_center + Vec2::new(x, y);
        painter.add(egui::Shape::convex_polygon(vec![at(-4.0, -7.0), at(7.0, 0.0), at(-4.0, 7.0)], text_color, Stroke::NONE));
    }
    painter.text(rect.center() + Vec2::new(10.0, 0.0), Align2::CENTER_CENTER, label, FontId::proportional(17.0), text_color);
    (response.on_hover_text(hint).clicked(), place)
}

/// An on/off switch whose knob slides across.
fn switch(ui: &mut Ui, on: bool, hint: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(38.0, 20.0), Sense::click());
    let ctx = ui.ctx();
    let t = theme::fade(ctx, response.id.with("on"), on);
    let hover = theme::fade(ctx, response.id.with("hover"), response.hovered());
    let rect = theme::pressed(rect, theme::press(ui, &response));
    let painter = ui.painter();
    let edge = theme::mix(P.edge, P.accent, t.max(hover * 0.7));
    painter.rect(rect, CornerRadius::same(10), theme::mix(P.control, P.accent, t), Stroke::new(1.0, edge), StrokeKind::Inside);
    let x = rect.left() + 10.0 + (rect.width() - 20.0) * t;
    painter.circle_filled(Pos2::new(x, rect.center().y), 7.0, theme::mix(P.text_dim, P.on_accent, t));
    response.on_hover_text(hint).clicked()
}

/// A row of choices where the chosen one is lit, with a highlight that glides.
fn segmented<T: Copy + PartialEq>(ui: &mut Ui, id: &str, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    let height = 24.0;
    let widths: Vec<f32> = options.iter().map(|(_, l)| l.len() as f32 * 7.0 + 18.0).collect();
    let total: f32 = widths.iter().sum();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total + 4.0, height + 4.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(7), P.background);
    painter.rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0, P.border), StrokeKind::Inside);
    let index = options.iter().position(|(v, _)| v == value).unwrap_or(0);
    let left_of = |i: usize| rect.left() + 2.0 + widths[..i].iter().sum::<f32>();
    let slide = theme::glide(ui.ctx(), Id::unique(("segment", id)), index as f32, 0.2);
    let (low, high) = (slide.floor() as usize, (slide.ceil() as usize).min(options.len() - 1));
    let frac = slide - slide.floor();
    let x = left_of(low) + (left_of(high) - left_of(low)) * frac;
    let w = widths[low] + (widths[high] - widths[low]) * frac;
    let lit = Rect::from_min_size(Pos2::new(x, rect.top() + 2.0), Vec2::new(w, height));
    painter.rect_filled(lit, CornerRadius::same(5), P.control_active);
    painter.rect_stroke(lit, CornerRadius::same(5), Stroke::new(1.0, theme::shade(P.accent, 0.8)), StrokeKind::Inside);
    for (i, (option, label)) in options.iter().enumerate() {
        let cell = Rect::from_min_size(Pos2::new(left_of(i), rect.top() + 2.0), Vec2::new(widths[i], height));
        let response = ui.interact(cell, Id::unique(("segment", id, i)), Sense::click());
        let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
        let chosen = i == index;
        let color = if chosen { P.text } else { theme::mix(P.text_dim, P.text, hover) };
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, *label, FontId::proportional(12.0), color);
        if response.clicked() && !chosen {
            *value = *option;
            changed = true;
        }
    }
    changed
}

pub(super) const LABEL_WIDTH: f32 = 64.0;

pub(super) fn field_row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(LABEL_WIDTH, 26.0), Sense::hover());
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(12.5), P.text_dim);
        add(ui);
    });
    ui.add_space(6.0);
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
        if segmented(ui, "time", &mut choice, &options) {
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
            ui.label(RichText::new("of").color(P.text_dim));
            let mut value = p.beat_value;
            segmented(ui, "beat-value", &mut value, &[(2, "2"), (4, "4"), (8, "8"), (16, "16")]);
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
        segmented(ui, "sound", &mut p.sound, &options);
        ui.add_space(8.0);
        if theme::toggle(ui, p.accent, "Accent 1", theme::ACCENT, "Play the first beat of each bar higher") {
            p.accent = !p.accent;
        }
    });
    field_row(ui, "Volume", |ui| {
        let mut percent = p.volume * 100.0;
        let slider = egui::Slider::new(&mut percent, 0.0..=100.0).suffix("%").fixed_decimals(0);
        if ui.add(slider).changed() {
            p.volume = percent / 100.0;
        }
    });
}

/// A tile showing a subdivision as notes, with its name below.
fn note_tile(ui: &mut Ui, sub: Subdivision, chosen: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(72.0, 58.0), Sense::click());
    let ctx = ui.ctx();
    let on = theme::fade(ctx, response.id.with("on"), chosen);
    let hover = theme::fade(ctx, response.id.with("hover"), response.hovered());
    let rect = theme::pressed(rect, theme::press(ui, &response));
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(10),
        theme::mix(theme::mix(P.control, P.control_hover, hover), P.control_active, on),
        Stroke::new(1.0, theme::mix(P.border, P.accent, on.max(hover * 0.5))),
        StrokeKind::Inside,
    );
    let ink = theme::mix(P.text_dim, P.accent, on.max(hover * 0.4));
    draw_notes(painter, Pos2::new(rect.center().x, rect.top() + 24.0), sub, ink);
    let name = match sub {
        Subdivision::None => "Quarter",
        Subdivision::Eighths => "Eighths",
        Subdivision::Triplets => "Triplets",
        Subdivision::Sixteenths => "Sixteenths",
    };
    painter.text(rect.center_bottom() - Vec2::new(0.0, 7.0), Align2::CENTER_BOTTOM, name, FontId::proportional(11.0), theme::mix(P.text_dim, P.text, on));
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
                ui.label(RichText::new("to").color(P.text_dim));
                ui.add(egui::DragValue::new(&mut t.target_bpm).range(MIN_BPM..=MAX_BPM).speed(0.3).max_decimals(0))
                    .on_hover_text("Target tempo: it holds here");
                ui.label(RichText::new("BPM").color(P.text_dim));
            });
            field_row(ui, "Step", |ui| {
                ui.add(egui::DragValue::new(&mut t.step_bpm).range(1.0..=50.0).speed(0.1).max_decimals(0).prefix("+ ").suffix(" BPM"));
                ui.label(RichText::new("every").color(P.text_dim));
                ui.add(egui::DragValue::new(&mut t.every).range(1..=999).speed(0.1));
                segmented(ui, "step-unit", &mut t.unit, &[(StepUnit::Bars, "bars"), (StepUnit::Seconds, "seconds")]);
            });
        });

        // Progress from the start tempo to the target, easing as it moves,
        // with the two tempos at its ends.
        let span = t.target_bpm - t.start_bpm;
        let now_bpm = if state.running { state.bpm } else { t.start_bpm };
        let fraction = if span.abs() < 1e-9 { 1.0 } else { ((now_bpm - t.start_bpm) / span).clamp(0.0, 1.0) } as f32;
        let shown = theme::glide(ui.ctx(), Id::unique("trainer-progress"), fraction, 0.3);
        ui.add_space(4.0);
        let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 10.0), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(bar, CornerRadius::same(5), P.background);
        painter.rect_stroke(bar, CornerRadius::same(5), Stroke::new(1.0, P.border), StrokeKind::Inside);
        if enabled && shown > 0.0 {
            let fill = Rect::from_min_size(bar.min, Vec2::new((bar.width() * shown).max(10.0), bar.height()));
            painter.rect_filled(fill, CornerRadius::same(5), P.accent);
        }
        let (ends, _) = ui.allocate_exact_size(Vec2::new(bar.width(), 16.0), Sense::hover());
        let dim = if enabled { P.text_dim } else { P.edge };
        ui.painter().text(ends.left_center(), Align2::LEFT_CENTER, format!("{}", t.start_bpm.round()), FontId::proportional(11.0), dim);
        ui.painter().text(ends.right_center(), Align2::RIGHT_CENTER, format!("{}", t.target_bpm.round()), FontId::proportional(11.0), dim);
        ui.add_space(2.0);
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
        ui.horizontal(|ui| {
            ui.label(RichText::new(note).size(12.5).color(P.text_dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let reset = ui.add_enabled(enabled && state.running, egui::Button::new("Reset"));
                if reset.on_hover_text("Back to the start tempo").clicked() {
                    restart = true;
                }
            });
        });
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
            ui.label(RichText::new("Add a track to play your guitar through its effects.").color(P.text_dim));
            if ui.button("Add track").clicked() {
                app.session.add_track();
            }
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
        let name = tracks.iter().find(|(t, _)| *t == chosen).map_or("", |(_, n)| n.as_str());
        egui::ComboBox::from_id_salt("practice-track").width(160.0).selected_text(name).show_ui(ui, |ui| {
            for (id, name) in &tracks {
                if ui.selectable_label(*id == chosen, name).clicked() {
                    app.practice.track = Some(*id);
                }
            }
        });
        ui.add_space(8.0);
        tracks::button_line(app, ui, chosen);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let level = app.levels.get(&Some(chosen));
            let peak = level.map_or(0.0, |l| l.peak[0].max(l.peak[1]));
            let hold = level.map_or(0.0, |l| l.hold[0].max(l.hold[1]));
            level_bar(ui, peak, hold);
            ui.add_space(8.0);
            let find = ui
                .add_enabled(app.recording_from.is_none(), egui::Button::new("Input levels...").small())
                .on_hover_text("See which input your guitar is on, and how loud it arrives.");
            if find.clicked() {
                app.open_input_levels(Some(chosen));
            }
        });
    });
    ui.add_space(6.0);
    let (hint, color) = match hearing::why_silent(&app.session.project, chosen, hearing::device(app)) {
        None => (
            "Monitoring is on: your input plays through this track's effects, with the click. Use headphones.".to_string(),
            P.text_dim,
        ),
        Some(why) => (why.explain(), if why.is_fault() { theme::SOLO } else { P.text_dim }),
    };
    ui.label(RichText::new(hint).size(12.0).color(color));
}

/// A wide, thin level bar with a peak-hold tick.
pub(super) fn level_bar(ui: &mut Ui, peak: f32, hold: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(150.0, 10.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(5), P.background);
    let fraction = |level: f32| ((ld_dsp::util::gain_to_db(level) + 60.0) / 66.0).clamp(0.0, 1.0);
    let filled = fraction(peak);
    if filled > 0.0 {
        let color = if peak > 1.0 { theme::RECORD } else if peak > 0.25 { theme::SOLO } else { P.accent };
        painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(rect.width() * filled, rect.height())), CornerRadius::same(5), color);
    }
    let held = fraction(hold);
    if held > 0.0 {
        let x = rect.left() + rect.width() * held;
        painter.vline(x, rect.y_range(), Stroke::new(1.5, P.text));
    }
    painter.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, P.border), StrokeKind::Inside);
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
