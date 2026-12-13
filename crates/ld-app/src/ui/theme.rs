//! Colours and the small custom widgets shared by the panels.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};
use ld_core::MIN_VOLUME_DB;

/// The colours one screen is drawn in.
pub struct Palette {
    pub background: Color32,
    pub panel: Color32,
    /// Raised controls: buttons, fields, sliders at rest.
    pub control: Color32,
    pub control_hover: Color32,
    pub control_active: Color32,
    /// Card and panel outlines.
    pub border: Color32,
    /// The outline of a control at rest: clear enough to see an empty radio
    /// button or check box.
    pub edge: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub accent: Color32,
    /// Text and icons on top of the accent.
    pub on_accent: Color32,
    /// Selected text in fields.
    pub selection: Color32,
}

/// The editor, "Metallic": black, white and silver, with the logo's violet
/// (Nightsong Violet, #9B8CFF) as the one colour. Every fill is solid: nothing is see-through.
pub const EDITOR: Palette = Palette {
    background: Color32::from_rgb(8, 8, 8),
    panel: Color32::from_rgb(16, 16, 16),
    control: Color32::from_rgb(28, 28, 28),
    control_hover: Color32::from_rgb(42, 42, 42),
    control_active: Color32::from_rgb(58, 58, 58),
    border: Color32::from_rgb(40, 40, 40),
    edge: Color32::from_rgb(96, 96, 96),
    text: Color32::from_rgb(246, 246, 246),
    text_dim: Color32::from_rgb(168, 168, 168),
    accent: Color32::from_rgb(155, 140, 255),
    on_accent: Color32::from_rgb(0, 0, 0),
    selection: Color32::from_rgb(52, 46, 100),
};

/// The Practice screen: the same black, white and violet, on pure black so the
/// tempo stands out.
pub const PRACTICE: Palette = Palette {
    background: Color32::from_rgb(0, 0, 0),
    panel: Color32::from_rgb(12, 12, 12),
    control: Color32::from_rgb(26, 26, 26),
    control_hover: Color32::from_rgb(40, 40, 40),
    control_active: Color32::from_rgb(56, 56, 56),
    border: Color32::from_rgb(36, 36, 36),
    edge: Color32::from_rgb(92, 92, 92),
    text: Color32::from_rgb(250, 250, 250),
    text_dim: Color32::from_rgb(160, 160, 160),
    // A shade off the editor's violet, so `palette()` can tell them apart.
    accent: Color32::from_rgb(155, 140, 254),
    on_accent: Color32::from_rgb(0, 0, 0),
    selection: Color32::from_rgb(52, 46, 100),
};

pub const BACKGROUND: Color32 = EDITOR.background;
pub const PANEL: Color32 = EDITOR.panel;
pub const PANEL_SELECTED: Color32 = Color32::from_rgb(30, 30, 30);
pub const LANE: Color32 = Color32::from_rgb(11, 11, 11);
pub const LANE_ALT: Color32 = Color32::from_rgb(15, 15, 15);
pub const BORDER: Color32 = EDITOR.border;
pub const GRID_BAR: Color32 = Color32::from_rgb(52, 52, 52);
pub const GRID_BEAT: Color32 = Color32::from_rgb(26, 26, 26);
pub const TEXT: Color32 = EDITOR.text;
pub const TEXT_DIM: Color32 = EDITOR.text_dim;
pub const ACCENT: Color32 = EDITOR.accent;
pub const ON_ACCENT: Color32 = EDITOR.on_accent;
pub const EDGE: Color32 = EDITOR.edge;
pub const CONTROL: Color32 = EDITOR.control;
pub const CONTROL_HOVER: Color32 = EDITOR.control_hover;
pub const CONTROL_ACTIVE: Color32 = EDITOR.control_active;
/// Muted clips: drained to dark silver.
pub const MUTED: Color32 = Color32::from_rgb(44, 44, 44);
/// How long hover and toggle fades take, in seconds.
pub const FADE: f32 = 0.14;
/// The edit cursor is violet; the playhead is white.
pub const CURSOR: Color32 = EDITOR.accent;
pub const PLAYHEAD: Color32 = Color32::from_rgb(255, 255, 255);
/// Red stays for recording and overs only: it means "danger" everywhere.
pub const RECORD: Color32 = Color32::from_rgb(222, 64, 64);
/// Mute lights silver-white, solo violet.
pub const MUTE: Color32 = Color32::from_rgb(220, 220, 220);
pub const SOLO: Color32 = EDITOR.accent;
pub const LOOP: Color32 = Color32::from_rgb(200, 200, 200);

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        set_visuals(&mut style.visuals, &EDITOR);
        style.animation_time = FADE;
        style.spacing.item_spacing = Vec2::new(6.0, 4.0);
    });
}

/// Draws everything added to `ui` from here on in `palette`.
pub fn use_palette(ui: &mut Ui, palette: &Palette) {
    set_visuals(&mut ui.style_mut().visuals, palette);
}

/// The palette `ui` is drawn in. The accent tells them apart.
pub fn palette(ui: &Ui) -> &'static Palette {
    if ui.visuals().hyperlink_color == PRACTICE.accent { &PRACTICE } else { &EDITOR }
}

fn set_visuals(v: &mut egui::Visuals, p: &Palette) {
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.background;
    v.faint_bg_color = mix(p.background, p.panel, 0.6);
    v.code_bg_color = p.control;
    v.text_edit_bg_color = Some(p.background);
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.selection;
    v.selection.stroke = Stroke::new(1.0, p.text);
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    // Flat: no blurred shadows. Windows stand out by their outline.
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;

    let w = &mut v.widgets;
    let radius = CornerRadius::same(5);
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text_dim);
    w.noninteractive.corner_radius = radius;
    for (state, fill, stroke) in [
        (&mut w.inactive, p.control, Stroke::new(1.0, p.edge)),
        (&mut w.hovered, p.control_hover, Stroke::new(1.0, shade(p.accent, 0.7))),
        (&mut w.active, p.control_active, Stroke::new(1.0, p.accent)),
        (&mut w.open, p.control_hover, Stroke::new(1.0, shade(p.accent, 0.6))),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = stroke;
        state.fg_stroke = Stroke::new(1.0, p.text);
        state.corner_radius = radius;
    }
    w.hovered.expansion = 1.0;
    w.active.expansion = 1.0;
}

/// `a` blended towards `b` by `t` (0 to 1).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        channel(a.r(), b.r()),
        channel(a.g(), b.g()),
        channel(a.b(), b.b()),
        channel(a.a(), b.a()),
    )
}

/// A strong ease-out (close to `cubic-bezier(0.23, 1, 0.32, 1)`): it moves at
/// once, so the interface feels like it answered, then settles gently.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

/// 0 to 1, easing towards `on` over `FADE` seconds. Repaints only while it moves.
pub fn fade(ctx: &egui::Context, id: egui::Id, on: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, on, FADE, ease_out)
}

/// How far a pressable element is pressed in, 0 to 1. It answers on
/// pointer-down, in 100 ms.
pub fn press(ui: &Ui, response: &Response) -> f32 {
    ui.ctx().animate_bool_with_time_and_easing(response.id.with("press"), response.is_pointer_button_down_on(), 0.1, ease_out)
}

/// For the controls Wren draws itself: a ring round `rect` while the keyboard
/// is on it, as egui's own widgets have, and the name a screen reader says.
pub fn focus(ui: &Ui, response: &Response, rect: Rect, radius: u8, name: &str) {
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    if response.has_focus() {
        let ring = Stroke::new(2.0, palette(ui).accent);
        ui.painter().rect_stroke(rect.expand(2.0), CornerRadius::same(radius.saturating_add(2)), ring, egui::StrokeKind::Outside);
    }
}

/// `rect` scaled about its centre: a pressed element shrinks to 97%.
pub fn pressed(rect: Rect, press: f32) -> Rect {
    Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * press))
}

#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    to: f32,
    start: f64,
}

/// A value that eases to `target` over `seconds`. A new target starts from
/// where the value is on screen now, so an interrupted glide never jumps.
/// `seconds` of 0 snaps, for changes made from the keyboard.
pub fn glide(ctx: &egui::Context, id: egui::Id, target: f32, seconds: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let at = |g: Glide| {
        let t = if seconds <= 0.0 { 1.0 } else { ((now - g.start) as f32 / seconds).clamp(0.0, 1.0) };
        (g.from + (g.to - g.from) * ease_out(t), t)
    };
    let mut g = ctx.data(|d| d.get_temp::<Glide>(id)).unwrap_or(Glide { from: target, to: target, start: now });
    if g.to != target {
        let (current, _) = at(g);
        g = Glide { from: if seconds <= 0.0 { target } else { current }, to: target, start: now };
        ctx.data_mut(|d| d.insert_temp(id, g));
    }
    let (value, t) = at(g);
    if t < 1.0 {
        ctx.request_repaint();
    }
    value
}

/// Text whose digits all take the same width, so numbers that change do not
/// shake the text around them. `tracking` tightens (below 1) or loosens it.
pub fn paint_tabular(
    painter: &egui::Painter,
    anchor: Pos2,
    align: egui::Align2,
    text: &str,
    font: egui::FontId,
    color: Color32,
    tracking: f32,
) -> Rect {
    let glyph = |c: char| painter.layout_no_wrap(c.to_string(), font.clone(), color);
    let digit = ('0'..='9').map(|c| glyph(c).size().x).fold(0.0_f32, f32::max);
    let parts: Vec<_> = text.chars().map(|c| (c, glyph(c))).collect();
    let advance = |c: char, w: f32| if c.is_ascii_digit() { digit } else { w } * tracking;
    let width: f32 = parts.iter().map(|(c, g)| advance(*c, g.size().x)).sum();
    let height = parts.iter().map(|(_, g)| g.size().y).fold(0.0_f32, f32::max);
    let rect = align.anchor_size(anchor, Vec2::new(width, height));
    let mut x = rect.left();
    for (c, g) in parts {
        let cell = advance(c, g.size().x);
        let w = g.size().x;
        painter.galley(Pos2::new(x + (cell - w) / 2.0, rect.top()), g, color);
        x += cell;
    }
    rect
}

/// A gentle 0-to-1 wave with the given period, for things that breathe.
pub fn breathe(ctx: &egui::Context, period: f64) -> f32 {
    let t = ctx.input(|i| i.time);
    ctx.request_repaint();
    (0.5 - 0.5 * (t * std::f64::consts::TAU / period).cos()) as f32
}

pub fn color(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

/// Scales a colour towards black (`factor` < 1) or brightens it.
pub fn shade(color: Color32, factor: f32) -> Color32 {
    let scale = |c: u8| (f32::from(c) * factor).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(scale(color.r()), scale(color.g()), scale(color.b()))
}

pub fn format_db(db: f32) -> String {
    if db <= MIN_VOLUME_DB {
        "-inf dB".to_string()
    } else {
        format!("{db:+.1} dB")
    }
}

// Fader travel follows a cube law, shared with volume automation.
pub use ld_core::{db_to_fader, fader_to_db};

/// A volume fader. Double-click returns to 0 dB.
pub fn fader(ui: &mut Ui, db: &mut f32, size: Vec2) -> Response {
    let vertical = size.y > size.x;
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    if response.double_clicked() {
        *db = 0.0;
        response.mark_changed();
    } else if response.dragged() || response.clicked() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let position = if vertical {
                (rect.bottom() - 6.0 - pointer.y) / (rect.height() - 12.0)
            } else {
                (pointer.x - rect.left() - 5.0) / (rect.width() - 10.0)
            };
            let mut value = fader_to_db(position.clamp(0.0, 1.0));
            // Settle on unity gain when close to it.
            if value.abs() < 0.35 {
                value = 0.0;
            }
            *db = value;
            response.mark_changed();
        }
    }
    let painter = ui.painter_at(rect);
    let position = db_to_fader(*db);
    let unity = db_to_fader(0.0);
    let handle = if vertical {
        let y = |p: f32| rect.bottom() - 6.0 - p * (rect.height() - 12.0);
        let x = rect.center().x;
        painter.vline(x, y(1.0)..=y(0.0), Stroke::new(3.0, BACKGROUND));
        painter.hline(x - 9.0..=x + 9.0, y(unity), Stroke::new(1.0, TEXT_DIM));
        Rect::from_center_size(Pos2::new(x, y(position)), Vec2::new(rect.width().min(22.0), 11.0))
    } else {
        let x = |p: f32| rect.left() + 5.0 + p * (rect.width() - 10.0);
        let y = rect.center().y;
        painter.hline(x(0.0)..=x(1.0), y, Stroke::new(3.0, BACKGROUND));
        painter.vline(x(unity), y - 6.0..=y + 6.0, Stroke::new(1.0, TEXT_DIM));
        Rect::from_center_size(Pos2::new(x(position), y), Vec2::new(10.0, rect.height().min(15.0)))
    };
    let hot = fade(ui.ctx(), response.id.with("hot"), response.hovered() || response.dragged());
    let held = fade(ui.ctx(), response.id.with("held"), response.dragged());
    let handle = handle.expand(held * 1.5);
    painter.rect_filled(handle, CornerRadius::same(3), mix(TEXT_DIM, ACCENT, hot));
    response.on_hover_text(format!("{}  (double-click: 0 dB)", format_db(*db)))
}

/// A small latching button such as mute, solo or record-arm. The lit colour
/// fades in and out, hovering lights the outline, and a press dips it briefly.
pub fn toggle(ui: &mut Ui, on: bool, label: &str, lit: Color32, hint: &str) -> bool {
    let size = Vec2::new((label.len() as f32 * 7.5 + 10.0).max(22.0), 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = palette(ui);
        // The accent follows the screen; other colours (mute, solo) stay.
        let lit = if lit == ACCENT { p.accent } else { lit };
        let ctx = ui.ctx();
        let lit_t = fade(ctx, response.id.with("lit"), on);
        let hover = fade(ctx, response.id.with("hover"), response.hovered());
        let rect = pressed(rect, press(ui, &response));
        let painter = ui.painter();
        let rest = mix(p.control, p.control_hover, hover);
        let fill = mix(rest, mix(lit, Color32::WHITE, hover * 0.12), lit_t);
        painter.rect_filled(rect, CornerRadius::same(4), fill);
        let edge = mix(p.edge, shade(p.accent, 0.7), hover);
        painter.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, mix(edge, lit, lit_t)), egui::StrokeKind::Inside);
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(11.0),
            mix(p.text, p.on_accent, lit_t),
        );
    }
    focus(ui, &response, rect, 4, label);
    // A greyed button has to say why, which the plain hover text does not.
    response.on_hover_text(hint).on_disabled_hover_text(hint).clicked()
}

const METER_FLOOR_DB: f32 = -60.0;
const METER_CEILING_DB: f32 = 6.0;

fn meter_fraction(level: f32) -> f32 {
    let db = ld_dsp::util::gain_to_db(level);
    ((db - METER_FLOOR_DB) / (METER_CEILING_DB - METER_FLOOR_DB)).clamp(0.0, 1.0)
}

/// Meters: silver-white, violet near the top, red for overs.
const METER_LOW: Color32 = Color32::from_rgb(214, 214, 214);

/// Two vertical peak bars, each with a peak-hold tick, and a red lamp that
/// latches after an over.
pub fn meter(ui: &Ui, rect: Rect, levels: [f32; 2], holds: [f32; 2], clipped: bool) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(2), BACKGROUND);
    let lamp = 3.0;
    let body = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + lamp + 1.0), rect.max);
    let width = (rect.width() - 1.0) / 2.0;
    for (i, level) in levels.into_iter().enumerate() {
        let left = rect.left() + i as f32 * (width + 1.0);
        let bar = |from: f32, to: f32, color: Color32| {
            if to > from {
                let y = |f: f32| body.bottom() - f * body.height();
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(left, y(to)), Pos2::new(left + width, y(from))),
                    CornerRadius::ZERO,
                    color,
                );
            }
        };
        let filled = meter_fraction(level);
        let warm = meter_fraction(ld_dsp::util::db_to_gain(-12.0));
        let hot = meter_fraction(1.0);
        bar(0.0, filled.min(warm), METER_LOW);
        bar(warm, filled.min(hot), SOLO);
        bar(hot, filled, RECORD);
        let hold = meter_fraction(holds[i]);
        if hold > 0.0 {
            let y = (body.bottom() - hold * body.height()).max(body.top() + 1.0);
            let tick = if hold >= hot { RECORD } else if hold >= warm { SOLO } else { mix(METER_LOW, Color32::WHITE, 0.4) };
            painter.hline(left..=left + width, y, Stroke::new(1.5, tick));
        }
    }
    let lamp_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), lamp));
    painter.rect_filled(lamp_rect, CornerRadius::ZERO, if clipped { RECORD } else { BORDER });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fader_travel_round_trips() {
        for db in [-60.0, -24.0, -6.0, 0.0, 6.0, 12.0] {
            assert!((fader_to_db(db_to_fader(db)) - db).abs() < 1.0e-3, "{db}");
        }
        assert_eq!(fader_to_db(0.0), MIN_VOLUME_DB);
        assert_eq!(db_to_fader(MIN_VOLUME_DB), 0.0);
        assert_eq!(fader_to_db(1.0), ld_core::MAX_VOLUME_DB);
        assert!((0.55..0.75).contains(&db_to_fader(0.0)), "unity sits about two thirds up");
    }
}
