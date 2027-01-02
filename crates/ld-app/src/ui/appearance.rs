//! Options > Appearance: dark, light, or as Windows is set, and the accent
//! colour.

use super::controls::{self, Btn};
use super::dialogs::Dialog;
use super::{App, theme};
use crate::settings::{Accent, Appearance};
use eframe::egui::{self, Align2, Color32, CornerRadius, Id, Pos2, Rect, RichText, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};

const CHOICES: [(Appearance, &str); 3] =
    [(Appearance::Windows, "Match Windows"), (Appearance::Dark, "Dark"), (Appearance::Light, "Light")];

impl App {
    fn set_appearance(&mut self, choice: Appearance, ctx: &egui::Context) {
        self.settings.appearance = choice;
        theme::choose(ctx, choice);
        self.keep_look();
    }

    fn set_accent(&mut self, accent: Accent, ctx: &egui::Context) {
        self.settings.accent = accent;
        theme::set_accent(ctx, accent);
        self.keep_look();
    }

    fn keep_look(&mut self) {
        // Tests leave the real settings file alone.
        if cfg!(not(test)) {
            if let Err(e) = self.settings.save() {
                self.report_error(format!("Could not save settings: {e}"));
            }
        }
    }
}

pub(super) fn show(app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
    let mut close = false;
    let modal = controls::modal(Id::unique("appearance")).show(ctx, |ui| {
        ui.set_width(552.0);
        ui.heading("Appearance");
        ui.label(RichText::new("Choose how Wren looks. It changes at once.").color(theme::c().dim));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for (choice, name) in CHOICES {
                if card(ui, choice, name, app.settings.appearance == choice) {
                    app.set_appearance(choice, ctx);
                }
            }
        });
        ui.add_space(12.0);
        let note = match app.settings.appearance {
            Appearance::Windows if ctx.system_theme() == Some(egui::Theme::Light) => "Windows is set to light now. Wren changes when Windows does.",
            Appearance::Windows => "Windows is set to dark now. Wren changes when Windows does.",
            Appearance::Dark => "Always dark, whatever Windows uses.",
            Appearance::Light => "Always light, whatever Windows uses.",
        };
        ui.label(RichText::new(note).color(theme::c().dim));

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);
        ui.label(controls::strong("Accent colour"));
        ui.label(RichText::new("For Play, the main buttons and everything that is on or chosen. Recording stays red.").color(theme::c().dim));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for accent in Accent::ALL {
                if swatch(ui, accent, app.settings.accent == accent) {
                    app.set_accent(accent, ctx);
                }
            }
        });
        controls::footer(ui, |ui| close = ui.add(Btn::main("Done")).clicked());
    });
    (!close && !modal.should_close()).then_some(Dialog::Appearance)
}

/// One choice, with a small picture of it. Returns whether it was clicked.
fn card(ui: &mut Ui, choice: Appearance, name: &str, chosen: bool) -> bool {
    let t = theme::c();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(176.0, 142.0), Sense::click());
    let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
    let on = theme::fade(ui.ctx(), response.id.with("on"), chosen);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(18), theme::mix(theme::mix(t.raised, t.raised_hover, hover), t.violet_soft, on));
    if on > 0.0 {
        painter.rect_stroke(rect, CornerRadius::same(18), Stroke::new(2.0 * on, t.violet), StrokeKind::Outside);
    }
    let picture = Rect::from_min_size(rect.min + Vec2::splat(8.0), Vec2::new(160.0, 98.0));
    match choice {
        Appearance::Dark => small_wren(painter, picture, true),
        Appearance::Light => small_wren(painter, picture, false),
        Appearance::Windows => {
            // Half and half.
            small_wren(painter, picture, true);
            let half = Rect::from_min_max(Pos2::new(picture.center().x, picture.top()), picture.max);
            small_wren(&painter.with_clip_rect(half.intersect(painter.clip_rect())), picture, false);
        }
    }
    let ink = theme::mix(t.text, t.violet_text, on);
    painter.text(Pos2::new(rect.center().x, rect.bottom() - 18.0), Align2::CENTER_CENTER, name, theme::medium(13.0), ink);
    let enabled = ui.is_enabled();
    theme::focus(ui, &response, rect, 18, name);
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, chosen, name));
    response.clicked()
}

/// One accent colour: a dot with its name. Returns whether it was clicked.
fn swatch(ui: &mut Ui, accent: Accent, chosen: bool) -> bool {
    let t = theme::c();
    // Six of them take the width of the three cards.
    let (rect, response) = ui.allocate_exact_size(Vec2::new(82.0, 72.0), Sense::click());
    let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
    let on = theme::fade(ui.ctx(), response.id.with("on"), chosen);
    let its = theme::with_accent(accent, t.dark);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(16), theme::mix(theme::mix(t.raised, t.raised_hover, hover), its.violet_soft, on));
    if on > 0.0 {
        painter.rect_stroke(rect, CornerRadius::same(16), Stroke::new(2.0 * on, its.violet), StrokeKind::Outside);
    }
    let dot = Pos2::new(rect.center().x, rect.top() + 28.0);
    painter.circle_filled(dot, 12.0 + hover, its.violet);
    if on > 0.0 {
        let tick = [(-4.6, 0.3), (-1.4, 3.6), (4.8, -3.4)].map(|(x, y)| dot + Vec2::new(x, y));
        painter.line(tick.to_vec(), Stroke::new(2.0, theme::faded(its.on_violet, on)));
    }
    let ink = theme::mix(t.text, its.violet_text, on);
    painter.text(Pos2::new(rect.center().x, rect.bottom() - 16.0), Align2::CENTER_CENTER, accent.name(), theme::medium(12.0), ink);
    let enabled = ui.is_enabled();
    theme::focus(ui, &response, rect, 16, accent.name());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, chosen, accent.name()));
    response.clicked()
}

/// Wren drawn very small: islands on a desk, three clips and the dock.
fn small_wren(painter: &egui::Painter, rect: Rect, dark: bool) {
    let t = theme::of(dark);
    let block = |x: f32, y: f32, w: f32, h: f32, r: u8, color: Color32| {
        painter.rect_filled(Rect::from_min_size(rect.min + Vec2::new(x, y), Vec2::new(w, h)), CornerRadius::same(r), color);
    };
    block(0.0, 0.0, 160.0, 98.0, 12, t.desk);
    block(8.0, 6.0, 18.0, 4.0, 2, t.dim);
    block(66.0, 5.0, 28.0, 6.0, 3, t.raised_hover);
    block(6.0, 15.0, 148.0, 56.0, 7, t.island);
    let tracks: [(f32, f32, f32, Color32); 3] = if dark {
        [(20.0, 42.0, 56.0, Color32::from_rgb(217, 162, 95)), (36.0, 62.0, 38.0, Color32::from_rgb(111, 164, 226)), (52.0, 50.0, 70.0, Color32::from_rgb(120, 189, 150))]
    } else {
        [(20.0, 42.0, 56.0, Color32::from_rgb(196, 130, 46)), (36.0, 62.0, 38.0, Color32::from_rgb(63, 127, 208)), (52.0, 50.0, 70.0, Color32::from_rgb(63, 156, 105))]
    };
    for (y, x, w, color) in tracks {
        block(11.0, y + 4.0, 5.0, 5.0, 2, color);
        block(19.0, y + 5.0, 16.0, 3.0, 1, t.dim);
        block(x, y, w, 13.0, 4, theme::mix(t.island, color, 0.5));
    }
    block(42.0, 77.0, 76.0, 15.0, 7, t.dock);
    painter.circle_filled(rect.min + Vec2::new(80.0, 84.5), 5.0, t.violet);
    for x in [54.0, 66.0, 94.0, 106.0] {
        painter.circle_filled(rect.min + Vec2::new(x, 84.5), 2.0, t.dim);
    }
}
