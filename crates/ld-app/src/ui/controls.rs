//! The controls Wren draws itself: rounded, in the theme's colours, and quick
//! to answer. Each one says its name to screen readers and shows a ring while
//! the keyboard is on it.

use super::theme::{self, c, fade, faded, focus, format_db, mix, press, pressed, shade};
use eframe::egui::containers::menu::{MenuButton, MenuConfig};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Id, Key, Layout, Popup, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo,
};
use std::borrow::Cow;
use std::f32::consts::{PI, TAU};
use std::ops::RangeInclusive;

/// Wren's own icons. The bundled fonts do not have the signs a studio needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Plus,
    Minus,
    /// Bring in audio.
    Wave,
    Close,
    Down,
    Up,
    Right,
    Check,
    Play,
    Pause,
    Stop,
    ToStart,
    Record,
    Loop,
    Metronome,
    Punch,
    Snap,
    CountIn,
    Sliders,
    Folder,
    /// A window with a panel at its right.
    Sidebar,
}

impl Icon {
    /// Draws it in a square of `size` about `center`. The drawing is on a grid
    /// of 20 by 20.
    pub fn paint(self, painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
        let k = size / 20.0;
        let at = |x: f32, y: f32| center + Vec2::new(x - 10.0, y - 10.0) * k;
        let pen = Stroke::new(1.6 * k, color);
        let dot = |x: f32, y: f32, r: f32| {
            painter.circle_filled(at(x, y), r * k, color);
        };
        // Lines with round ends.
        let path = |points: &[(f32, f32)]| {
            let points: Vec<Pos2> = points.iter().map(|&(x, y)| at(x, y)).collect();
            for end in [points[0], points[points.len() - 1]] {
                painter.circle_filled(end, pen.width / 2.0, color);
            }
            painter.add(Shape::line(points, pen));
        };
        let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| -> Vec<(f32, f32)> {
            (0..=10).map(|i| from + (to - from) * i as f32 / 10.0).map(|a| (x + a.cos() * r, y + a.sin() * r)).collect()
        };
        let block = |x: f32, y: f32, w: f32, h: f32, r: f32| {
            let corner = CornerRadius::same((r * k).round().max(1.0) as u8);
            painter.rect_filled(Rect::from_min_size(at(x, y), Vec2::new(w, h) * k), corner, color);
        };
        // A filled triangle whose corners are rounded by a thick outline.
        let triangle = |points: [(f32, f32); 3]| {
            let points = points.map(|(x, y)| at(x, y)).to_vec();
            for &p in &points {
                painter.circle_filled(p, 1.1 * k, color);
            }
            painter.add(Shape::convex_polygon(points, color, Stroke::new(2.2 * k, color)));
        };
        match self {
            Icon::Plus => {
                path(&[(10.0, 4.5), (10.0, 15.5)]);
                path(&[(4.5, 10.0), (15.5, 10.0)]);
            }
            Icon::Minus => path(&[(4.5, 10.0), (15.5, 10.0)]),
            Icon::Wave => {
                for (x, half) in [(3.5, 1.0), (7.0, 4.0), (10.2, 6.5), (13.4, 3.0), (16.5, 1.0)] {
                    path(&[(x, 10.0 - half), (x, 10.0 + half)]);
                }
            }
            Icon::Close => {
                path(&[(5.5, 5.5), (14.5, 14.5)]);
                path(&[(14.5, 5.5), (5.5, 14.5)]);
            }
            Icon::Down => path(&[(6.0, 8.5), (10.0, 12.5), (14.0, 8.5)]),
            Icon::Up => path(&[(6.0, 11.5), (10.0, 7.5), (14.0, 11.5)]),
            Icon::Right => path(&[(8.5, 6.0), (12.5, 10.0), (8.5, 14.0)]),
            Icon::Check => path(&[(5.0, 10.5), (8.5, 14.0), (15.0, 6.8)]),
            Icon::Play => triangle([(7.6, 5.6), (7.6, 14.4), (14.6, 10.0)]),
            Icon::Pause => {
                block(5.4, 4.2, 3.4, 11.6, 1.4);
                block(11.2, 4.2, 3.4, 11.6, 1.4);
            }
            Icon::Stop => block(5.0, 5.0, 10.0, 10.0, 2.6),
            Icon::ToStart => {
                block(4.0, 4.8, 2.0, 10.4, 1.0);
                triangle([(13.9, 6.1), (13.9, 13.9), (8.1, 10.0)]);
            }
            Icon::Record => dot(10.0, 10.0, 5.0),
            Icon::Loop => {
                let mut top = vec![(4.0, 9.5)];
                top.extend(arc(7.5, 9.0, 3.5, PI, 1.5 * PI));
                top.push((15.0, 5.5));
                path(&top);
                path(&[(12.8, 3.0), (15.3, 5.5), (12.8, 8.0)]);
                let mut bottom = vec![(16.0, 10.5)];
                bottom.extend(arc(12.5, 11.0, 3.5, 0.0, 0.5 * PI));
                bottom.push((5.0, 14.5));
                path(&bottom);
                path(&[(7.2, 17.0), (4.7, 14.5), (7.2, 12.0)]);
            }
            Icon::Metronome => {
                path(&[(7.3, 3.5), (12.7, 3.5), (15.4, 16.2), (14.8, 16.8), (5.2, 16.8), (4.6, 16.2), (7.3, 3.5)]);
                path(&[(10.0, 13.0), (15.5, 5.5)]);
            }
            Icon::Punch => {
                for (side, x) in [(1.0, 0.0), (-1.0, 20.0)] {
                    let at = |a: f32, b: f32| (x + side * a, b);
                    path(&[at(6.5, 4.0), at(4.7, 4.0), at(3.8, 4.5), at(3.5, 5.5), at(3.5, 14.5), at(3.8, 15.5), at(4.7, 16.0), at(6.5, 16.0)]);
                }
                dot(10.0, 10.0, 2.7);
            }
            Icon::Snap => {
                let mut magnet = vec![(5.0, 4.0)];
                magnet.extend(arc(10.0, 10.5, 5.0, PI, 0.0));
                magnet.push((15.0, 4.0));
                path(&magnet);
                path(&[(3.8, 7.5), (6.4, 7.5)]);
                path(&[(13.6, 7.5), (16.2, 7.5)]);
            }
            Icon::CountIn => {
                for x in [4.0, 8.0, 12.0] {
                    dot(x, 10.0, 1.5);
                }
                dot(16.3, 10.0, 2.3);
            }
            Icon::Folder => path(&[
                (3.4, 6.0), (3.8, 5.0), (4.8, 4.6), (7.8, 4.6), (9.6, 6.6), (15.2, 6.6), (16.2, 7.0), (16.6, 8.0),
                (16.6, 14.0), (16.2, 15.0), (15.2, 15.4), (4.8, 15.4), (3.8, 15.0), (3.4, 14.0), (3.4, 6.0),
            ]),
            Icon::Sidebar => {
                path(&[
                    (3.4, 6.0), (3.9, 4.9), (5.0, 4.4), (15.0, 4.4), (16.1, 4.9), (16.6, 6.0), (16.6, 14.0),
                    (16.1, 15.1), (15.0, 15.6), (5.0, 15.6), (3.9, 15.1), (3.4, 14.0), (3.4, 6.0),
                ]);
                path(&[(12.0, 4.8), (12.0, 15.2)]);
            }
            Icon::Sliders => {
                path(&[(6.0, 3.5), (6.0, 16.5)]);
                path(&[(14.0, 3.5), (14.0, 16.5)]);
                dot(6.0, 11.0, 2.4);
                dot(14.0, 8.0, 2.4);
            }
        }
    }
}

/// What a button is for, which sets its colours.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// The one thing to do here.
    Main,
    Soft,
    /// Bare until the pointer is on it.
    Quiet,
    /// Records. Lit while it does.
    Record { on: bool },
}

/// A rounded button with words, and an icon before them if it has one.
pub struct Btn<'a> {
    text: Cow<'a, str>,
    kind: Kind,
    icon: Option<Icon>,
    /// Whether the icon stands after the words.
    after: bool,
    height: f32,
    min_width: f32,
}

impl<'a> Btn<'a> {
    fn new(text: impl Into<Cow<'a, str>>, kind: Kind) -> Self {
        Self { text: text.into(), kind, icon: None, after: false, height: 32.0, min_width: 0.0 }
    }

    pub fn main(text: impl Into<Cow<'a, str>>) -> Self {
        Self::new(text, Kind::Main)
    }

    pub fn soft(text: impl Into<Cow<'a, str>>) -> Self {
        Self::new(text, Kind::Soft)
    }

    pub fn quiet(text: impl Into<Cow<'a, str>>) -> Self {
        Self::new(text, Kind::Quiet)
    }

    pub fn record(text: impl Into<Cow<'a, str>>, on: bool) -> Self {
        Self::new(text, Kind::Record { on })
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// An icon after the words: the arrow of a button that opens a menu.
    pub fn icon_after(mut self, icon: Icon) -> Self {
        self.after = true;
        self.icon(icon)
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }
}

impl egui::Widget for Btn<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = c();
        let large = self.height >= 40.0;
        let size = if large { 15.0 } else if self.height < 30.0 { 12.0 } else { 13.0 };
        let font = if self.kind == Kind::Main { theme::semibold(size) } else { theme::medium(size) };
        let galley = ui.painter().layout_no_wrap(self.text.to_string(), font, Color32::PLACEHOLDER);
        let icon_size = if large { 20.0 } else { 16.0 };
        let icon_room = if self.icon.is_some() { icon_size + 6.0 } else { 0.0 };
        let pad = self.height * 0.44;
        let wanted = Vec2::new((galley.size().x + icon_room + 2.0 * pad).max(self.min_width), self.height);
        let (rect, response) = ui.allocate_exact_size(wanted, Sense::click());
        if ui.is_rect_visible(rect) {
            let hover = fade(ui.ctx(), response.id.with("hover"), response.hovered());
            let rest = &ui.visuals().widgets;
            let (soft, soft_hover) = (rest.inactive.weak_bg_fill, rest.hovered.weak_bg_fill);
            let (fill, ink) = match self.kind {
                Kind::Main => (mix(t.violet, t.violet_hover, hover), t.on_violet),
                Kind::Soft => (mix(soft, soft_hover, hover), t.text),
                Kind::Quiet => (faded(soft, hover), mix(t.dim, t.text, hover)),
                Kind::Record { on } => {
                    let lit = fade(ui.ctx(), response.id.with("lit"), on);
                    let rest = mix(t.red_soft, t.red_hover, hover);
                    (mix(rest, t.red, lit), mix(t.red_text, t.on_red, lit))
                }
            };
            let body = pressed(rect, press(ui, &response));
            let painter = ui.painter();
            painter.rect_filled(body, round_corner(body), fill);
            let left = body.center().x - (galley.size().x + icon_room) / 2.0;
            if let Some(icon) = self.icon {
                let color = if self.kind == (Kind::Record { on: false }) { t.red } else { ink };
                let from_left = if self.after { galley.size().x + 6.0 } else { -1.0 };
                icon.paint(painter, Pos2::new(left + from_left + icon_size / 2.0, body.center().y), icon_size, color);
            }
            let words = if self.after { left } else { left + icon_room };
            painter.galley(Pos2::new(words, body.center().y - galley.size().y / 2.0), galley, ink);
        }
        focus(ui, &response, rect, (self.height / 2.0) as u8, &self.text);
        response
    }
}

/// Fully round ends.
fn round_corner(rect: Rect) -> CornerRadius {
    CornerRadius::same((rect.height().min(rect.width()) / 2.0).round().min(255.0) as u8)
}

/// The look of a round icon button.
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    /// Bare; filled softly while on.
    Quiet { on: bool },
    /// The same, red while on.
    Red { on: bool },
    /// Always filled.
    Solid,
    /// Violet: the play button.
    Main,
    /// A red mark; a red button while recording.
    Record { on: bool },
}

/// A round button with only an icon. `hint` is its name and its tooltip.
pub fn round(ui: &mut Ui, icon: Icon, size: f32, tone: Tone, hint: &str) -> Response {
    let t = c();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx().clone();
        let on = matches!(tone, Tone::Quiet { on: true } | Tone::Red { on: true } | Tone::Record { on: true });
        let lit = fade(&ctx, response.id.with("lit"), on);
        let hover = fade(&ctx, response.id.with("hover"), response.hovered());
        let v = ui.visuals();
        let (soft, soft_hover, lit_fill) = (v.widgets.inactive.weak_bg_fill, v.widgets.hovered.weak_bg_fill, v.selection.bg_fill);
        let bare = faded(soft, hover);
        let rest_ink = mix(t.dim, t.text, hover);
        let (fill, ink) = match tone {
            Tone::Quiet { .. } => (over(bare, lit_fill, lit), mix(rest_ink, t.violet_text, lit)),
            Tone::Red { .. } => (over(bare, t.red_soft, lit), mix(rest_ink, t.red_text, lit)),
            Tone::Solid => (mix(soft, soft_hover, hover), t.text),
            Tone::Main => (mix(t.violet, t.violet_hover, hover), t.on_violet),
            Tone::Record { .. } => {
                // Recording breathes, so it is seen from across the room.
                let pulse = if on { theme::breathe(&ctx, 1.1) * 0.12 } else { 0.0 };
                (over(bare, mix(t.red, Color32::WHITE, pulse), lit), mix(t.red, Color32::WHITE, lit))
            }
        };
        let radius = size / 2.0 * (1.0 - 0.04 * press(ui, &response));
        let painter = ui.painter();
        painter.circle_filled(rect.center(), radius, fill);
        let glyph = if size >= 48.0 { 24.0 } else if size >= 34.0 { 20.0 } else { (size * 0.62).round() };
        icon.paint(painter, rect.center(), glyph, ink);
    }
    focus(ui, &response, rect, (size / 2.0) as u8, hint);
    response.on_hover_text(hint).on_disabled_hover_text(hint)
}

/// An icon with its word under it, for what is on or off in the dock. `hint`
/// is its name and its tooltip.
pub fn labelled(ui: &mut Ui, icon: Icon, word: &str, on: bool, red: bool, hint: &str) -> Response {
    let t = c();
    let galley = ui.painter().layout_no_wrap(word.to_string(), theme::medium(11.0), Color32::PLACEHOLDER);
    let size = Vec2::new((galley.size().x + 14.0).max(48.0), 48.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let lit = fade(ui.ctx(), response.id.with("lit"), on);
        let hover = fade(ui.ctx(), response.id.with("hover"), response.hovered());
        let v = ui.visuals();
        let (soft, violet) = (v.widgets.inactive.weak_bg_fill, v.selection.bg_fill);
        let (fill, ink) = if red { (t.red_soft, t.red_text) } else { (violet, t.violet_text) };
        let body = pressed(rect, press(ui, &response));
        let ink = mix(mix(t.dim, t.text, hover), ink, lit);
        ui.painter().rect_filled(body, CornerRadius::same(14), over(faded(soft, hover), fill, lit));
        icon.paint(ui.painter(), Pos2::new(body.center().x, body.top() + 16.0), 20.0, ink);
        ui.painter().galley(Pos2::new(body.center().x - galley.size().x / 2.0, body.top() + 29.0), galley, ink);
    }
    focus(ui, &response, rect, 14, hint);
    response.on_hover_text(hint).on_disabled_hover_text(hint)
}

/// `lit` over a fill that may be see-through, by `t`.
fn over(rest: Color32, lit: Color32, t: f32) -> Color32 {
    if t <= 0.0 { rest } else { rest.gamma_multiply(1.0 - t).additive_blend(lit.gamma_multiply(t)) }
}

trait Blend {
    fn additive_blend(self, other: Color32) -> Color32;
}

impl Blend for Color32 {
    /// The sum of two premultiplied colours.
    fn additive_blend(self, o: Color32) -> Color32 {
        Color32::from_rgba_premultiplied(
            self.r().saturating_add(o.r()),
            self.g().saturating_add(o.g()),
            self.b().saturating_add(o.b()),
            self.a().saturating_add(o.a()),
        )
    }
}

/// Which of a track's three round buttons, for its colour when lit.
#[derive(Clone, Copy, PartialEq)]
pub enum Bit {
    Mute,
    Solo,
    Arm,
}

/// Mute, solo or record-arm on a track.
pub fn bit(ui: &mut Ui, on: bool, which: Bit) -> bool {
    let t = c();
    let (letter, hint, lit_fill, lit_ink) = match which {
        Bit::Mute => ("M", "Mute", t.mute, t.on_mute),
        Bit::Solo => ("S", "Solo", t.gold, t.on_gold),
        Bit::Arm => ("R", "Arm for recording", t.red, t.on_red),
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let lit = fade(ui.ctx(), response.id.with("lit"), on);
        let hover = fade(ui.ctx(), response.id.with("hover"), response.hovered());
        let w = &ui.visuals().widgets;
        let fill = mix(mix(w.inactive.weak_bg_fill, w.hovered.weak_bg_fill, hover), lit_fill, lit);
        let ink = mix(mix(t.dim, t.text, hover), lit_ink, lit);
        let painter = ui.painter();
        painter.circle_filled(rect.center(), 13.0 * (1.0 - 0.05 * press(ui, &response)), fill);
        if which == Bit::Arm {
            Icon::Record.paint(painter, rect.center(), 16.0, ink);
        } else {
            painter.text(rect.center(), Align2::CENTER_CENTER, letter, theme::semibold(11.0), ink);
        }
    }
    focus(ui, &response, rect, 13, letter);
    response.on_hover_text(hint).on_disabled_hover_text(hint).clicked()
}

/// A small pill that is on or off.
pub fn chip(ui: &mut Ui, on: bool, label: &str, hint: &str) -> bool {
    chip_response(ui, on, label, 0.0).on_hover_text(hint).on_disabled_hover_text(hint).clicked()
}

/// How wide a chip with this label is.
pub fn chip_width(ui: &Ui, label: &str) -> f32 {
    ui.painter().layout_no_wrap(label.to_string(), theme::medium(12.0), Color32::PLACEHOLDER).size().x + 22.0
}

/// The same with no tooltip, at least `min_width` wide.
pub fn chip_response(ui: &mut Ui, on: bool, label: &str, min_width: f32) -> Response {
    let t = c();
    let galley = ui.painter().layout_no_wrap(label.to_string(), theme::medium(12.0), Color32::PLACEHOLDER);
    let size = Vec2::new((galley.size().x + 22.0).max(min_width), 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let lit = fade(ui.ctx(), response.id.with("lit"), on);
        let hover = fade(ui.ctx(), response.id.with("hover"), response.hovered());
        let v = ui.visuals();
        let rest = mix(v.widgets.inactive.weak_bg_fill, v.widgets.hovered.weak_bg_fill, hover);
        let fill = mix(rest, v.selection.bg_fill, lit);
        let ink = mix(mix(t.dim, t.text, hover), t.violet_text, lit);
        let body = pressed(rect, press(ui, &response));
        ui.painter().rect_filled(body, round_corner(body), fill);
        ui.painter().galley(body.center() - galley.size() / 2.0, galley, ink);
    }
    focus(ui, &response, rect, 13, label);
    response
}

/// One of several, side by side, with a thumb that slides to the chosen one.
/// Returns whether the choice changed.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut T, options: &[(T, &str)]) -> bool {
    segmented_sized(ui, id, value, options, 26.0, 12.0)
}

/// The same in a chosen height and text size.
pub fn segmented_sized<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &mut T,
    options: &[(T, &str)],
    height: f32,
    text: f32,
) -> bool {
    let t = c();
    let id = Id::unique(("segmented", id));
    let galleys: Vec<_> =
        options.iter().map(|(_, l)| ui.painter().layout_no_wrap((*l).to_string(), theme::medium(text), Color32::PLACEHOLDER)).collect();
    let pad = height * 0.46;
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 2.0 * pad).collect();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(widths.iter().sum::<f32>() + 6.0, height + 6.0), Sense::hover());
    ui.painter().rect_filled(rect, round_corner(rect), t.well);
    let left_of = |i: usize| rect.left() + 3.0 + widths[..i].iter().sum::<f32>();
    let mut under = None;
    let index = options.iter().position(|(v, _)| v == value);
    if let Some(index) = index {
        let [left, right] = theme::slide(ui.ctx(), id, index as f32);
        // Where an edge is when it is between two places.
        let between = |place: f32, edge: &dyn Fn(usize) -> f32| {
            let last = options.len() - 1;
            let (low, high) = ((place.floor() as usize).min(last), (place.ceil() as usize).min(last));
            edge(low) + (edge(high) - edge(low)) * (place - place.floor())
        };
        let (left, right) = (between(left, &left_of), between(right, &|i| left_of(i) + widths[i]));
        let thumb = Rect::from_min_max(Pos2::new(left, rect.top() + 3.0), Pos2::new(right, rect.top() + 3.0 + height));
        if !t.dark {
            ui.painter().add(theme::shadow(t, 1, 5, 0.38).as_shape(thumb, round_corner(thumb)));
        }
        ui.painter().rect_filled(thumb, round_corner(thumb), t.thumb);
        under = Some(thumb);
    }
    let mut changed = false;
    for (i, ((option, label), galley)) in options.iter().zip(galleys).enumerate() {
        let cell = Rect::from_min_size(Pos2::new(left_of(i), rect.top() + 3.0), Vec2::new(widths[i], height));
        let response = ui.interact(cell, id.with(i), Sense::click());
        let chosen = index == Some(i);
        let hover = fade(ui.ctx(), response.id.with("hover"), response.hovered());
        // The words light up as the thumb comes under them.
        let lit = under.map_or(0.0, |thumb| (thumb.intersect(cell).width() / cell.width()).max(0.0));
        let enabled = ui.is_enabled();
        ui.painter().galley(cell.center() - galley.size() / 2.0, galley, mix(t.dim, t.text, hover.max(lit)));
        focus(ui, &response, cell.shrink(1.0), (height / 2.0) as u8, label);
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, chosen, *label));
        if response.clicked() && !chosen {
            *value = *option;
            changed = true;
        }
    }
    changed
}

/// Paints a switch in `rect` (40 by 24), `t` of the way on.
fn paint_switch(ui: &Ui, rect: Rect, on: f32, hover: f32) {
    let t = c();
    let off = mix(t.track, shade(t.track, if t.dark { 1.15 } else { 0.95 }), hover);
    ui.painter().rect_filled(rect, round_corner(rect), mix(off, mix(t.violet, t.violet_hover, hover), on));
    let x = rect.left() + 12.0 + (rect.width() - 24.0) * on;
    ui.painter().circle_filled(Pos2::new(x, rect.center().y), 9.0, mix(t.switch_off, Color32::WHITE, on));
}

/// An on/off switch whose knob slides across. Returns whether it was clicked.
pub fn switch(ui: &mut Ui, on: bool, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(40.0, 24.0), Sense::click());
    let lit = fade(ui.ctx(), response.id.with("on"), on);
    let hover = fade(ui.ctx(), response.id.with("hover"), response.hovered());
    paint_switch(ui, rect, lit, hover);
    let enabled = ui.is_enabled();
    focus(ui, &response, rect, 12, name);
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, name));
    response
}

/// A switch with its words beside it; the words can be clicked too.
pub fn check(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let room = (ui.available_width() - 50.0).max(80.0);
    let galley = ui.painter().layout(label.to_string(), theme::regular(13.0), Color32::PLACEHOLDER, room);
    let size = Vec2::new(50.0 + galley.size().x, galley.size().y.max(28.0));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let lit = fade(ui.ctx(), response.id.with("on"), *on);
    let hover = fade(ui.ctx(), response.id.with("hover"), response.hovered());
    let body = Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - 12.0), Vec2::new(40.0, 24.0));
    paint_switch(ui, body, lit, hover);
    ui.painter().galley(Pos2::new(rect.left() + 50.0, rect.center().y - galley.size().y / 2.0), galley, c().text);
    let enabled = ui.is_enabled();
    focus(ui, &response, body, 12, label);
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, *on, label));
    response
}

/// A list to choose from, with a rounded box and Wren's arrow.
pub fn combo(id: impl egui::AsIdSalt) -> egui::ComboBox<'static> {
    egui::ComboBox::from_id_salt(id).popup_style(egui::style::StyleModifier::new(menu_style)).icon(|ui, rect, _, open| {
        let turn = if open { -1.0 } else { 0.0 };
        Icon::Down.paint(ui.painter(), rect.center() + Vec2::new(1.0, turn), 16.0, c().dim);
    })
}

/// Words in a menu that are not a choice, in line with the choices.
pub fn menu_note(ui: &mut Ui, text: &str) {
    menu_words(ui, egui::RichText::new(text).color(c().dim));
}

/// The name of a group of lines in a menu, under a thin line.
pub fn menu_heading(ui: &mut Ui, text: &str) {
    ui.separator();
    menu_words(ui, egui::RichText::new(text).size(11.0).color(c().dim));
}

/// The same, in a look of its own.
pub fn menu_words(ui: &mut Ui, text: egui::RichText) {
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(text);
        ui.add_space(12.0);
    });
}

/// How menus and lists look: no lines, one rounded row at a time lit.
pub fn menu_style(style: &mut egui::Style) {
    let t = c();
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.item_spacing = Vec2::new(8.0, 1.0);
    style.spacing.interact_size.y = 30.0;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, mix(t.pop, t.pop_hover, 0.8));
    let radius = CornerRadius::same(10);
    let w = &mut style.visuals.widgets;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.inactive.bg_fill = t.raised_hover;
    for state in [&mut w.hovered, &mut w.active, &mut w.open] {
        state.weak_bg_fill = t.pop_hover;
        state.bg_fill = t.pop_hover;
    }
    for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        state.corner_radius = radius;
        state.bg_stroke = Stroke::NONE;
        state.expansion = 0.0;
    }
    style.text_styles.insert(egui::TextStyle::Button, theme::regular(13.0));
}

/// The style for menus, which menus inside them take over.
pub fn menu_config() -> MenuConfig {
    MenuConfig::new().style(egui::style::StyleModifier::new(menu_style))
}

/// A button that opens a menu.
pub fn menu<R>(ui: &mut Ui, button: egui::Button<'_>, add: impl FnOnce(&mut Ui) -> R) -> Response {
    MenuButton::from_button(button).config(menu_config()).ui(ui, |ui| {
        ui.set_min_width(170.0);
        add(ui)
    }).0
}

/// A menu under any response that opens when it is clicked.
pub fn menu_under<R>(response: &Response, add: impl FnOnce(&mut Ui) -> R) {
    Popup::menu(response)
        .style(egui::style::StyleModifier::new(menu_style))
        .info(egui::UiStackInfo::new(egui::UiKind::Menu).with_tag_value(MenuConfig::MENU_CONFIG_TAG, menu_config()))
        .gap(8.0)
        .show(|ui| {
            ui.set_min_width(150.0);
            add(ui)
        });
}

/// [`menu_under`] for a menu with a field to type in: a click inside does
/// not close it, so each line closes it itself.
pub fn menu_under_with_field<R>(response: &Response, add: impl FnOnce(&mut Ui) -> R) {
    Popup::menu(response)
        .style(egui::style::StyleModifier::new(menu_style))
        .info(egui::UiStackInfo::new(egui::UiKind::Menu).with_tag_value(MenuConfig::MENU_CONFIG_TAG, menu_config()))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .gap(8.0)
        .show(|ui| {
            ui.set_min_width(150.0);
            add(ui)
        });
}

/// The menu on a right-click.
pub fn context_menu<R>(response: &Response, add: impl FnOnce(&mut Ui) -> R) {
    Popup::context_menu(response)
        .style(egui::style::StyleModifier::new(menu_style))
        .info(egui::UiStackInfo::new(egui::UiKind::Menu).with_tag_value(MenuConfig::MENU_CONFIG_TAG, menu_config()))
        .show(|ui| {
            ui.set_min_width(170.0);
            add(ui)
        });
}

/// A menu line that is on or off, with a tick when it is on. Lines beside it
/// that are neither take `None`, so that all the words start at one place.
pub fn menu_line(ui: &mut Ui, on: Option<bool>, label: &str, shortcut: &str, enabled: bool) -> Response {
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding.x = 12.0;
            // Room for the tick.
            let text = format!("       {label}");
            ui.add_enabled(enabled, egui::Button::new(text).shortcut_text(shortcut))
        })
        .inner;
    if on == Some(true) {
        Icon::Check.paint(ui.painter(), Pos2::new(response.rect.left() + 19.0, response.rect.center().y), 16.0, c().violet_text);
    }
    match on {
        Some(on) => response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, label)),
        None => response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label)),
    }
    response
}

/// A plain line in a menu, with its key at the right. Closes the menu and
/// returns true when clicked.
pub fn menu_item(ui: &mut Ui, label: &str, shortcut: &str, enabled: bool) -> bool {
    let clicked = ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(shortcut)).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// Words on one line, for painting: cut short with dots where they would be
/// wider than `room`.
pub fn one_line(painter: &egui::Painter, text: &str, font: egui::FontId, color: Color32, room: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    painter.layout_job(job)
}

/// A slider over 0 to 1, lit from its start to its handle in `color`. The
/// arrow keys move it while the keyboard is on it.
pub fn slide(ui: &mut Ui, at: &mut f32, width: f32, color: Color32, name: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click_and_drag());
    let travel = (rect.width() - 14.0).max(1.0);
    if response.dragged() || response.clicked() {
        if let Some(pointer) = response.interact_pointer_pos() {
            *at = ((pointer.x - rect.left() - 7.0) / travel).clamp(0.0, 1.0);
            response.mark_changed();
        }
    }
    if response.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() });
        });
        let by = ui.input(|i| i.num_presses(Key::ArrowRight) as f32 - i.num_presses(Key::ArrowLeft) as f32);
        if by != 0.0 {
            *at = (*at + by * 0.01).clamp(0.0, 1.0);
            response.mark_changed();
        }
    }
    paint_slider(ui, &response, rect, *at, color);
    let enabled = ui.is_enabled();
    focus(ui, &response, rect, 11, name);
    let value = f64::from(*at);
    response.widget_info(|| WidgetInfo::slider(enabled, value, name));
    response
}

fn paint_slider(ui: &Ui, response: &Response, rect: Rect, at: f32, color: Color32) {
    let t = c();
    let x = rect.left() + 7.0 + at * (rect.width() - 14.0);
    let y = rect.center().y;
    let rail = |from: f32, to: f32, color: Color32| {
        let bar = Rect::from_min_max(Pos2::new(from, y - 2.0), Pos2::new(to, y + 2.0));
        ui.painter().rect_filled(bar, CornerRadius::same(2), color);
    };
    rail(rect.left(), rect.right(), t.track);
    rail(rect.left(), x, color);
    let hot = fade(ui.ctx(), response.id.with("hot"), response.hovered() || response.dragged());
    paint_knob(ui.painter(), Rect::from_center_size(Pos2::new(x, y), Vec2::splat(14.0 + 2.0 * hot)));
}

/// The handle of a slider or fader: light, with a thin edge on the light theme.
fn paint_knob(painter: &egui::Painter, rect: Rect) {
    let t = c();
    let corner = round_corner(rect);
    painter.add(theme::shadow(t, 1, 5, 0.45).as_shape(rect, corner));
    if !t.dark {
        painter.rect_stroke(rect, corner, Stroke::new(1.0, t.shadow.gamma_multiply(0.22)), StrokeKind::Outside);
    }
    painter.rect_filled(rect, corner, t.knob);
}

/// A slider for a number, spread evenly or, with `log`, evenly by ratio.
pub fn slider(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, log: bool, width: f32, color: Color32, name: &str) -> Response {
    let (low, high) = (*range.start(), *range.end());
    let log = log && low > 0.0;
    let mut at = if log { (*value / low).ln() / (high / low).ln() } else { (*value - low) / (high - low) }.clamp(0.0, 1.0);
    let response = slide(ui, &mut at, width, color, name);
    if response.changed() {
        *value = if log { low * (high / low).powf(at) } else { low + (high - low) * at };
    }
    response
}

/// The box drawn while dragging across items or tracks to select them.
pub fn select_box(painter: &egui::Painter, area: Rect) {
    let corner = CornerRadius::same(6);
    painter.rect_filled(area, corner, c().violet.gamma_multiply(0.14));
    painter.rect_stroke(area, corner, Stroke::new(1.0, c().violet), StrokeKind::Inside);
}

/// A volume fader, lying or standing by the shape of `size`. Double-click
/// returns to 0 dB, where it also settles when close.
pub fn fader(ui: &mut Ui, db: &mut f32, size: Vec2, color: Color32) -> Response {
    let vertical = size.y > size.x;
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    if response.double_clicked() {
        *db = 0.0;
        response.mark_changed();
    } else if response.dragged() || response.clicked() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let at = if vertical {
                (rect.bottom() - 7.0 - pointer.y) / (rect.height() - 14.0)
            } else {
                (pointer.x - rect.left() - 7.0) / (rect.width() - 14.0)
            };
            let value = theme::fader_to_db(at.clamp(0.0, 1.0));
            *db = if value.abs() < 0.35 { 0.0 } else { value };
            response.mark_changed();
        }
    }
    let at = theme::db_to_fader(*db);
    if vertical {
        let t = c();
        let x = rect.center().x;
        let y = |p: f32| rect.bottom() - 7.0 - p * (rect.height() - 14.0);
        let rail = |from: f32, to: f32, color: Color32| {
            let bar = Rect::from_min_max(Pos2::new(x - 2.0, from), Pos2::new(x + 2.0, to));
            ui.painter().rect_filled(bar, CornerRadius::same(2), color);
        };
        rail(rect.top(), rect.bottom(), t.track);
        rail(y(at), rect.bottom(), color);
        // Where 0 dB is.
        let unity = y(theme::db_to_fader(0.0));
        for side in [-9.0, 9.0] {
            ui.painter().circle_filled(Pos2::new(x + side, unity), 1.5, t.knob_ring);
        }
        let hot = fade(ui.ctx(), response.id.with("hot"), response.hovered() || response.dragged());
        paint_knob(ui.painter(), Rect::from_center_size(Pos2::new(x, y(at)), Vec2::new(24.0, 14.0) + Vec2::splat(hot)));
    } else {
        paint_slider(ui, &response, rect, at, color);
    }
    let (enabled, value) = (ui.is_enabled(), f64::from(*db));
    response.widget_info(|| WidgetInfo::slider(enabled, value, "Volume"));
    response.on_hover_text(format!("{}  (double-click: 0 dB)", format_db(*db)))
}

/// Pan in words: "C", "L28" or "R28".
pub fn pan_words(pan: f32) -> String {
    match (pan * 100.0).round() as i32 {
        0 => "C".to_string(),
        v if v < 0 => format!("L{}", -v),
        v => format!("R{v}"),
    }
}

/// The pan knob: drag up or down, or sideways. A double-click or a right-click
/// puts it in the middle.
pub fn pan_knob(ui: &mut Ui, pan: &mut f32, color: Color32) -> Response {
    let t = c();
    let (rect, mut response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click_and_drag());
    if response.double_clicked() || response.secondary_clicked() {
        *pan = 0.0;
        response.mark_changed();
    } else if response.dragged() {
        let by = response.drag_delta();
        // The pointer's way is kept whole here, so slow drags are not lost.
        let id = response.id.with("way");
        let way = ui.data(|d| d.get_temp::<f32>(id)).filter(|_| !response.drag_started()).unwrap_or(*pan);
        let way = (way + (by.x - by.y) * 0.008).clamp(-1.0, 1.0);
        ui.data_mut(|d| d.insert_temp(id, way));
        *pan = if way.abs() < 0.03 { 0.0 } else { (way * 100.0).round() / 100.0 };
        response.mark_changed();
    }
    let hot = fade(ui.ctx(), response.id.with("hot"), response.hovered() || response.dragged());
    let center = rect.center();
    let on = |angle: f32, r: f32| center + Vec2::new(angle.sin(), -angle.cos()) * r;
    let arc = |from: f32, to: f32, color: Color32| {
        let points: Vec<Pos2> = (0..=24).map(|i| on(from + (to - from) * i as f32 / 24.0, 12.5)).collect();
        ui.painter().circle_filled(points[0], 1.25, color);
        ui.painter().circle_filled(points[24], 1.25, color);
        ui.painter().add(Shape::line(points, Stroke::new(2.5, color)));
    };
    const END: f32 = 2.35;
    arc(-END, END, t.knob_ring);
    let angle = *pan * END;
    if angle.abs() > 0.02 {
        arc(0.0, angle, color);
    }
    let w = &ui.visuals().widgets;
    ui.painter().circle_filled(center, 8.5, mix(w.inactive.weak_bg_fill, w.hovered.weak_bg_fill, hot));
    let (from, to) = (on(angle, 3.5), on(angle, 6.5));
    for end in [from, to] {
        ui.painter().circle_filled(end, 1.0, t.text);
    }
    ui.painter().line_segment([from, to], Stroke::new(2.0, t.text));
    let (enabled, value) = (ui.is_enabled(), f64::from(*pan));
    response.widget_info(|| WidgetInfo::slider(enabled, value, "Pan"));
    response.on_hover_text(format!("Pan {}  (double-click: centre)", pan_words(*pan)))
}

const METER_FLOOR_DB: f32 = -60.0;
const METER_CEILING_DB: f32 = 6.0;

fn meter_fraction(level: f32) -> f32 {
    let db = ld_dsp::util::gain_to_db(level);
    ((db - METER_FLOOR_DB) / (METER_CEILING_DB - METER_FLOOR_DB)).clamp(0.0, 1.0)
}

/// The colour of a level: the track's own, gold near the top, red for overs.
fn level_color(level: f32, color: Color32) -> Color32 {
    let t = c();
    if level > 1.0 {
        t.red
    } else if level > ld_dsp::util::db_to_gain(-6.0) {
        t.gold
    } else {
        color
    }
}

/// A standing level meter with a peak-hold dot: left and right side by side
/// when there is room, else the louder of the two. After an over its top
/// stays red until clicked.
pub fn meter(ui: &Ui, rect: Rect, levels: [f32; 2], holds: [f32; 2], clipped: bool, color: Color32) {
    let t = c();
    let painter = ui.painter_at(rect);
    let both = rect.width() >= 10.0;
    let count = if both { 2 } else { 1 };
    let width = if both { (rect.width() - 2.0) / 2.0 } else { rect.width() };
    let corner = CornerRadius::same((width / 2.0) as u8);
    for side in 0..count {
        let louder = |v: [f32; 2]| if both { v[side] } else { v[0].max(v[1]) };
        let (level, hold) = (louder(levels), louder(holds));
        let left = rect.left() + side as f32 * (width + 2.0);
        let groove = Rect::from_min_max(Pos2::new(left, rect.top()), Pos2::new(left + width, rect.bottom()));
        painter.rect_filled(groove, corner, ui.visuals().extreme_bg_color);
        let y = |f: f32| rect.bottom() - f * rect.height();
        let filled = meter_fraction(level);
        if filled > 0.0 {
            let top = y(filled).min(rect.bottom() - width);
            painter.rect_filled(Rect::from_min_max(Pos2::new(left, top), groove.max), corner, level_color(level, color));
        }
        let held = meter_fraction(hold);
        if held > 0.02 {
            let tick = Rect::from_min_size(Pos2::new(left, y(held).max(rect.top())), Vec2::new(width, 2.0));
            painter.rect_filled(tick, CornerRadius::same(1), level_color(hold, mix(color, t.text, 0.4)));
        }
        if clipped {
            painter.rect_filled(Rect::from_min_size(groove.min, Vec2::new(width, 7.0)), corner, t.red);
        }
    }
}

/// A lying level bar with a peak-hold mark.
pub fn level_bar(ui: &mut Ui, width: f32, peak: f32, hold: f32) {
    let t = c();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 8.0), Sense::hover());
    let corner = CornerRadius::same(4);
    ui.painter().rect_filled(rect, corner, t.well);
    let filled = meter_fraction(peak);
    if filled > 0.0 {
        let fill = Rect::from_min_size(rect.min, Vec2::new((rect.width() * filled).max(8.0), rect.height()));
        ui.painter().rect_filled(fill, corner, level_color(peak, t.violet));
    }
    let held = meter_fraction(hold);
    if held > 0.02 {
        let x = (rect.left() + rect.width() * held).min(rect.right() - 2.0);
        let mark = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(2.0, rect.height()));
        ui.painter().rect_filled(mark, CornerRadius::same(1), level_color(hold, t.text));
    }
}

/// How far something has come, 0 to 1.
pub fn progress(ui: &mut Ui, width: f32, done: f32) {
    let t = c();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 8.0), Sense::hover());
    let corner = CornerRadius::same(4);
    ui.painter().rect_filled(rect, corner, t.well);
    let done = done.clamp(0.0, 1.0);
    if done > 0.0 {
        let fill = Rect::from_min_size(rect.min, Vec2::new((rect.width() * done).max(8.0), rect.height()));
        ui.painter().rect_filled(fill, corner, t.violet);
    }
}

/// A rounded box shaded from its top to its foot. Its edge is softened by
/// hand, as egui does for its own shapes.
pub fn gradient_round(painter: &egui::Painter, rect: Rect, radius: f32, top: Color32, foot: Color32) {
    if !rect.is_positive() || !painter.clip_rect().intersects(rect) {
        return;
    }
    const STEPS: usize = 6;
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let corners = [
        (rect.right() - radius, rect.top() + radius, -0.25),
        (rect.right() - radius, rect.bottom() - radius, 0.0),
        (rect.left() + radius, rect.bottom() - radius, 0.25),
        (rect.left() + radius, rect.top() + radius, 0.5),
    ];
    let feather = 0.5 / painter.ctx().pixels_per_point();
    let shade_at = |y: f32| mix(top, foot, (y - rect.top()) / rect.height());
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), shade_at(rect.center().y));
    for (x, y, from) in corners {
        for step in 0..=STEPS {
            let angle = (from + 0.25 * step as f32 / STEPS as f32) * TAU;
            let out = Vec2::new(angle.cos(), angle.sin());
            let edge = Pos2::new(x, y) + out * radius;
            mesh.colored_vertex(edge - out * feather, shade_at(edge.y));
            mesh.colored_vertex(edge + out * feather, Color32::TRANSPARENT);
        }
    }
    let points = (4 * (STEPS + 1)) as u32;
    for i in 0..points {
        let (a, b) = (1 + 2 * i, 1 + 2 * ((i + 1) % points));
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
    }
    painter.add(Shape::mesh(mesh));
}

/// A turning ring, for work with no known end.
pub fn busy(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
    let turn = ui.input(|i| i.time) as f32 * 4.0;
    ui.ctx().request_repaint();
    let points: Vec<Pos2> =
        (0..=20).map(|i| turn + i as f32 / 20.0 * TAU * 0.7).map(|a| rect.center() + Vec2::new(a.cos(), a.sin()) * 7.0).collect();
    ui.painter().add(Shape::line(points, Stroke::new(2.0, c().violet)));
}

/// A window that waits for an answer, over the veiled program.
pub fn modal(id: Id) -> egui::Modal {
    egui::Modal::new(id).frame(window_frame()).backdrop_color(c().veil)
}

/// A window that stays open beside the work. Its first line is a [`title`].
pub fn window(name: &str) -> egui::Window<'static> {
    egui::Window::new(name.to_string()).title_bar(false).frame(window_frame()).resizable(false)
}

/// The first line of a [`window`]: its name, and a round button that closes it.
/// The window is moved by this or by any other empty part of it.
pub fn title(ui: &mut Ui, text: &str, width: f32, open: &mut bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    let mut close = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    if round(&mut close, Icon::Close, 30.0, Tone::Quiet { on: false }, "Close").clicked() {
        *open = false;
    }
    let place = rect.with_max_x(close.min_rect().left() - 8.0);
    let mut words = ui.new_child(egui::UiBuilder::new().max_rect(place).layout(Layout::left_to_right(Align::Center)));
    words.add(egui::Label::new(egui::RichText::new(text).heading()).truncate().selectable(false));
    ui.add_space(8.0);
}

/// The rounded frame of every window.
pub fn window_frame() -> egui::Frame {
    let t = c();
    egui::Frame::NONE
        .fill(t.window)
        .corner_radius(CornerRadius::same(24))
        .inner_margin(egui::Margin::symmetric(24, 22))
        .shadow(theme::shadow(t, 20, 60, 0.6))
}

/// The buttons at the foot of a window, from the right: the main one first.
pub fn footer(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.add_space(14.0);
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), add);
}

/// The quiet name of a setting, at the left of it.
pub fn name(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).color(c().dim));
}

/// Where a file or folder is, on one line. A long one loses folders from its
/// middle, since its end says the most; all of it is in the tooltip then.
pub fn path(ui: &mut Ui, whole: &str, size: f32, color: Color32) {
    let font = theme::regular(size);
    let room = ui.available_width();
    let fits = |text: &str| ui.painter().layout_no_wrap(text.to_string(), font.clone(), color).size().x <= room;
    let shown = shorter_path(whole, fits);
    let cut = shown != whole;
    let label = egui::Label::new(egui::RichText::new(shown).font(font.clone()).color(color)).truncate().show_tooltip_when_elided(false);
    let response = ui.add(label);
    if cut {
        response.on_hover_text(whole);
    }
}

/// `path` with as many folders as needed left out after its drive.
fn shorter_path(path: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(path) {
        return path.to_string();
    }
    let parts: Vec<&str> = path.split('\\').collect();
    let short = |kept: usize| format!("{}\\\u{2026}\\{}", parts[0], parts[kept..].join("\\"));
    (2..parts.len()).map(short).find(|p| fits(p)).unwrap_or_else(|| parts.last().map_or_else(String::new, |p| (*p).to_string()))
}

/// The name of something in a window, a little stronger than what follows.
pub fn strong(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).font(theme::semibold(13.0))
}

/// A quiet box for facts inside a window.
pub fn note<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE
        .fill(c().note)
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The corners of islands.
pub const ISLAND: u8 = 20;

/// Rounds an island whose contents were drawn up to its edges, by painting the
/// desk over its corners. The gaps between islands are wide enough for it.
pub fn round_off(painter: &egui::Painter, island: Rect) {
    painter.rect_stroke(island, CornerRadius::same(ISLAND), Stroke::new(9.0, c().desk), StrokeKind::Outside);
}

/// Puts the dock's colours on the controls drawn in `ui`.
pub fn dock_colors(ui: &mut Ui) {
    let t = c();
    let v = ui.visuals_mut();
    v.widgets.inactive.weak_bg_fill = t.dock_raised;
    v.widgets.inactive.bg_fill = t.dock_raised;
    for state in [&mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        state.weak_bg_fill = t.dock_hover;
        state.bg_fill = t.dock_hover;
    }
    v.selection.bg_fill = t.dock_on;
}

/// On a chosen row, buttons at rest are one shade up, so they still show.
pub fn row_colors(ui: &mut Ui) {
    let t = c();
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.weak_bg_fill = t.raised_hover;
    w.inactive.bg_fill = t.raised_hover;
    let up = mix(t.raised_hover, t.text, 0.08);
    for state in [&mut w.hovered, &mut w.active, &mut w.open] {
        state.weak_bg_fill = up;
        state.bg_fill = up;
    }
}

#[cfg(test)]
mod tests {
    use super::shorter_path;

    #[test]
    fn a_long_path_keeps_its_drive_and_its_end() {
        let path = r"E:\Music\Songs\2026\Night\take.wav";
        let within = |most: usize| shorter_path(path, |p| p.chars().count() <= most);
        assert_eq!(within(60), path);
        assert_eq!(within(20), "E:\\\u{2026}\\Night\\take.wav");
        assert_eq!(within(16), "E:\\\u{2026}\\take.wav".to_string());
        assert_eq!(within(5), "take.wav", "the name alone, which the line then cuts short");
    }
}
