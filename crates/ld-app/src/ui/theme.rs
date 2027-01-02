//! Colours, type and movement: what every screen is drawn with. The controls
//! themselves are in `controls.rs`.

use crate::settings::{Accent, Appearance};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, Stroke, TextStyle, Ui, Vec2};
use ld_core::MIN_VOLUME_DB;
use std::cell::Cell;
use std::sync::Arc;

/// Every colour of one theme. Fills are solid: nothing is see-through.
#[derive(Debug)]
pub struct Theme {
    pub dark: bool,
    /// Behind everything.
    pub desk: Color32,
    /// The rounded panels that lie on the desk.
    pub island: Color32,
    /// Buttons and fields at rest.
    pub raised: Color32,
    pub raised_hover: Color32,
    /// What is let in: meters, a row of choices.
    pub well: Color32,
    /// Thin lines between things.
    pub line: Color32,
    pub text: Color32,
    /// Text that matters less.
    pub dim: Color32,
    /// The accent colour. Violet unless another is chosen in Appearance.
    pub violet: Color32,
    pub violet_hover: Color32,
    /// Behind what is switched on.
    pub violet_soft: Color32,
    pub violet_text: Color32,
    pub on_violet: Color32,
    /// Recording, overs and faults only.
    pub red: Color32,
    pub red_soft: Color32,
    pub red_hover: Color32,
    pub red_text: Color32,
    pub on_red: Color32,
    /// Solo.
    pub gold: Color32,
    pub on_gold: Color32,
    /// Words that warn.
    pub warn: Color32,
    pub mute: Color32,
    pub on_mute: Color32,
    pub green: Color32,
    /// The groove of a slider, a switch that is off.
    pub track: Color32,
    /// The chosen one in a row of choices.
    pub thumb: Color32,
    /// Handles of sliders and faders.
    pub knob: Color32,
    pub switch_off: Color32,
    pub knob_ring: Color32,
    /// A row under the pointer.
    pub row: Color32,
    /// The chosen row.
    pub row_on: Color32,
    /// The same inside windows.
    pub line_hover: Color32,
    pub line_on: Color32,
    /// A quiet box inside a window.
    pub note: Color32,
    pub playhead: Color32,
    pub dock: Color32,
    pub dock_raised: Color32,
    pub dock_hover: Color32,
    pub dock_on: Color32,
    /// Menus and lists.
    pub pop: Color32,
    pub pop_hover: Color32,
    pub window: Color32,
    /// Messages.
    pub toast: Color32,
    pub toast_bad: Color32,
    pub scroll: Color32,
    /// Track lanes.
    pub lane: Color32,
    pub lane_on: Color32,
    /// Bar lines.
    pub bar: Color32,
    /// Lines between bars.
    pub beat: Color32,
    pub auto_lane: Color32,
    pub point: Color32,
    pub rail: Color32,
    pub bar_major: Color32,
    pub bar_minor: Color32,
    pub time: Color32,
    pub mark: Color32,
    pub mark_text: Color32,
    /// Takes that do not play.
    pub spare: Color32,
    pub song_well: Color32,
    pub loop_fill: Color32,
    pub grip: Color32,
    /// Piano roll rows and keys.
    pub key_row_black: Color32,
    pub key_row_white: Color32,
    pub key_black: Color32,
    pub key_white: Color32,
    pub roll_beat: Color32,
    pub roll_bar: Color32,
    /// The master's colour, where tracks have theirs.
    pub master: Color32,
    /// The coffin metronome.
    pub wood: Color32,
    pub wood_edge: Color32,
    pub wood_inside: Color32,
    /// Drawn over the program while a window waits for an answer.
    pub veil: Color32,
    /// Soft shadows: their colour, and how strong they are.
    pub shadow: Color32,
    pub shadow_strength: f32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

const DARK: Theme = Theme {
    dark: true,
    desk: hex(0x151518),
    island: hex(0x1e1e22),
    raised: hex(0x2a2a30),
    raised_hover: hex(0x35353c),
    well: hex(0x131316),
    line: hex(0x2b2b31),
    text: hex(0xededf1),
    dim: hex(0xb4b4c0),
    violet: hex(0x9b8cff),
    violet_hover: hex(0xaca0ff),
    violet_soft: hex(0x322e50),
    violet_text: hex(0xe4dfff),
    on_violet: hex(0x17142b),
    red: hex(0xea6864),
    red_soft: hex(0x46272a),
    red_hover: hex(0x573034),
    red_text: hex(0xffc6c2),
    on_red: hex(0x2a0b0a),
    gold: hex(0xe6c36c),
    on_gold: hex(0x2b2208),
    warn: hex(0xe6c36c),
    mute: hex(0xd6d6de),
    on_mute: hex(0x1c1c20),
    green: hex(0x7fcf9b),
    track: hex(0x35353c),
    thumb: hex(0x35353c),
    knob: hex(0xf1f1f5),
    switch_off: hex(0xc9c9d2),
    knob_ring: hex(0x43434c),
    row: hex(0x232328),
    row_on: hex(0x27272d),
    line_hover: hex(0x2d2d33),
    line_on: hex(0x34343b),
    note: hex(0x1e1e22),
    playhead: hex(0xf4f4f8),
    dock: hex(0x29292f),
    dock_raised: hex(0x35353c),
    dock_hover: hex(0x404048),
    dock_on: hex(0x413a6b),
    pop: hex(0x2b2b31),
    pop_hover: hex(0x3b3b43),
    window: hex(0x242429),
    toast: hex(0x36363d),
    toast_bad: hex(0x4a2a2d),
    scroll: hex(0x45454d),
    lane: hex(0x202024),
    lane_on: hex(0x222227),
    bar: hex(0x2b2b31),
    beat: hex(0x25252a),
    auto_lane: hex(0x1a1a1e),
    point: hex(0xf1f1f5),
    rail: hex(0x29292f),
    bar_major: hex(0xd8d8de),
    bar_minor: hex(0xa2a2ae),
    time: hex(0x9c9ca8),
    mark: hex(0x322e50),
    mark_text: hex(0xe4dfff),
    spare: hex(0xa0a0ac),
    song_well: hex(0x17171b),
    loop_fill: hex(0x29263f),
    grip: hex(0xc3baff),
    key_row_black: hex(0x1a1a1e),
    key_row_white: hex(0x222227),
    key_black: hex(0x37373f),
    key_white: hex(0xdcdce2),
    roll_beat: hex(0x29292e),
    roll_bar: hex(0x3a3a42),
    master: hex(0xc9c9d4),
    wood: hex(0x2a2a30),
    wood_edge: hex(0x2f2f36),
    wood_inside: hex(0x17171b),
    veil: Color32::from_rgba_premultiplied(7, 7, 8, 153),
    shadow: Color32::BLACK,
    shadow_strength: 1.0,
};

const LIGHT: Theme = Theme {
    dark: false,
    desk: hex(0xe9e7f0),
    island: hex(0xfbfbfe),
    raised: hex(0xeeecf5),
    raised_hover: hex(0xe2dfec),
    well: hex(0xe7e4ef),
    line: hex(0xe7e5ef),
    text: hex(0x211f2e),
    dim: hex(0x555268),
    violet: hex(0x6a57e0),
    violet_hover: hex(0x5b47d6),
    violet_soft: hex(0xe6e1ff),
    violet_text: hex(0x4230b0),
    on_violet: hex(0xffffff),
    red: hex(0xcf433f),
    red_soft: hex(0xfae0df),
    red_hover: hex(0xf5cfcd),
    red_text: hex(0x962522),
    on_red: hex(0xffffff),
    gold: hex(0xecc04f),
    on_gold: hex(0x2b2208),
    warn: hex(0x715008),
    mute: hex(0x575369),
    on_mute: hex(0xffffff),
    green: hex(0x3f9f63),
    track: hex(0xd6d3e2),
    thumb: hex(0xffffff),
    knob: hex(0xffffff),
    switch_off: hex(0xffffff),
    knob_ring: hex(0xd0cddd),
    row: hex(0xf4f2fa),
    row_on: hex(0xece9f7),
    line_hover: hex(0xf1eff8),
    line_on: hex(0xe8e4f8),
    note: hex(0xf1eff8),
    playhead: hex(0x2b2740),
    dock: hex(0xffffff),
    dock_raised: hex(0xefedf6),
    dock_hover: hex(0xe3e0ee),
    dock_on: hex(0xe4deff),
    pop: hex(0xffffff),
    pop_hover: hex(0xefecfa),
    window: hex(0xfbfbfe),
    toast: hex(0xffffff),
    toast_bad: hex(0xfae0df),
    scroll: hex(0xc2bed2),
    lane: hex(0xf6f5fb),
    lane_on: hex(0xf0eef8),
    bar: hex(0xe6e3ef),
    beat: hex(0xeeecf5),
    auto_lane: hex(0xefedf6),
    point: hex(0xffffff),
    rail: hex(0xe6e3ef),
    bar_major: hex(0x38354a),
    bar_minor: hex(0x5c5970),
    time: hex(0x5c5970),
    mark: hex(0xe2dcff),
    mark_text: hex(0x4230b0),
    spare: hex(0x77738c),
    song_well: hex(0xefedf6),
    loop_fill: hex(0xdcd5ff),
    grip: hex(0x4531b4),
    key_row_black: hex(0xeceaf4),
    key_row_white: hex(0xf7f6fb),
    key_black: hex(0x4a4660),
    key_white: hex(0xdfdbea),
    roll_beat: hex(0xe4e1ed),
    roll_bar: hex(0xcbc7d9),
    master: hex(0x5a566d),
    wood: hex(0x4a4563),
    wood_edge: hex(0x57516f),
    wood_inside: hex(0x262238),
    veil: Color32::from_rgba_premultiplied(15, 14, 25, 89),
    shadow: hex(0x3a306e),
    shadow_strength: 0.42,
};

/// The themes of each accent: dark and then light, in the order of
/// [`Accent::ALL`]. Only what is switched on or chosen differs.
static THEMES: [[Theme; 2]; 6] = [
    [DARK, LIGHT],
    // Blue
    [
        Theme {
            violet: hex(0x71affe),
            violet_hover: hex(0x8bbefe),
            violet_soft: hex(0x22344b),
            violet_text: hex(0xd3e6fe),
            on_violet: hex(0x09182c),
            dock_on: hex(0x294365),
            mark: hex(0x22344b),
            loop_fill: hex(0x1d2b3c),
            grip: hex(0x9dc7ff),
            mark_text: hex(0xd3e6fe),
            ..DARK
        },
        Theme {
            violet: hex(0x0371da),
            violet_hover: hex(0x0063c1),
            violet_soft: hex(0xd6e7fe),
            violet_text: hex(0x014b95),
            on_violet: hex(0xffffff),
            dock_on: hex(0xd1e5ff),
            mark: hex(0xcee3ff),
            loop_fill: hex(0xc5defe),
            grip: hex(0x024b95),
            row_on: hex(0xe3ecf8),
            line_on: hex(0xdbe9fa),
            pop_hover: hex(0xe6effb),
            mark_text: hex(0x014b95),
            ..LIGHT
        },
    ],
    // Teal
    [
        Theme {
            violet: hex(0x4acfc5),
            violet_hover: hex(0x6fdbd2),
            violet_soft: hex(0x0f3b38),
            violet_text: hex(0xc4eee9),
            on_violet: hex(0x011d1b),
            dock_on: hex(0x014d49),
            mark: hex(0x0f3b38),
            loop_fill: hex(0x11302d),
            grip: hex(0x73d9d0),
            mark_text: hex(0xc4eee9),
            ..DARK
        },
        Theme {
            violet: hex(0x018079),
            violet_hover: hex(0x037069),
            violet_soft: hex(0xc8efea),
            violet_text: hex(0x055954),
            on_violet: hex(0xffffff),
            dock_on: hex(0xc2ede9),
            mark: hex(0xbeece7),
            loop_fill: hex(0xb0e8e2),
            grip: hex(0x015a54),
            row_on: hex(0xdef0ee),
            line_on: hex(0xd4edea),
            pop_hover: hex(0xe1f3f1),
            mark_text: hex(0x055954),
            ..LIGHT
        },
    ],
    // Green
    [
        Theme {
            violet: hex(0x67d283),
            violet_hover: hex(0x83de98),
            violet_soft: hex(0x213a26),
            violet_text: hex(0xd0ecd5),
            on_violet: hex(0x061d0c),
            dock_on: hex(0x264c2f),
            mark: hex(0x213a26),
            loop_fill: hex(0x1c2f20),
            grip: hex(0x97d6a3),
            mark_text: hex(0xd0ecd5),
            ..DARK
        },
        Theme {
            violet: hex(0x06843c),
            violet_hover: hex(0x037333),
            violet_soft: hex(0xd3eed7),
            violet_text: hex(0x005d28),
            on_violet: hex(0xffffff),
            dock_on: hex(0xcfecd4),
            mark: hex(0xccebd1),
            loop_fill: hex(0xc1e7c8),
            grip: hex(0x025e28),
            row_on: hex(0xe3efe5),
            line_on: hex(0xdbedde),
            pop_hover: hex(0xe6f2e8),
            mark_text: hex(0x005d28),
            ..LIGHT
        },
    ],
    // Orange
    [
        Theme {
            violet: hex(0xfb9f44),
            violet_hover: hex(0xfeb36f),
            violet_soft: hex(0x452e19),
            violet_text: hex(0xfadec7),
            on_violet: hex(0x261201),
            dock_on: hex(0x5b3a1a),
            mark: hex(0x452e19),
            loop_fill: hex(0x372617),
            grip: hex(0xf2b683),
            mark_text: hex(0xfadec7),
            ..DARK
        },
        Theme {
            violet: hex(0xd9720f),
            violet_hover: hex(0xcb680a),
            violet_soft: hex(0xfae0ca),
            violet_text: hex(0x713f02),
            on_violet: hex(0x261201),
            dock_on: hex(0xfaddc5),
            mark: hex(0xf9dbc2),
            loop_fill: hex(0xf8d4b5),
            grip: hex(0x723f00),
            row_on: hex(0xf5e9df),
            line_on: hex(0xf5e4d5),
            pop_hover: hex(0xf8ece2),
            mark_text: hex(0x713f02),
            ..LIGHT
        },
    ],
    // Pink
    [
        Theme {
            violet: hex(0xf786be),
            violet_hover: hex(0xff9bcb),
            violet_soft: hex(0x462937),
            violet_text: hex(0xfcd9e8),
            on_violet: hex(0x270e1b),
            dock_on: hex(0x5c3347),
            mark: hex(0x462937),
            loop_fill: hex(0x38222c),
            grip: hex(0xf5abcd),
            mark_text: hex(0xfcd9e8),
            ..DARK
        },
        Theme {
            violet: hex(0xca368b),
            violet_hover: hex(0xbb187c),
            violet_soft: hex(0xfcdbe9),
            violet_text: hex(0x8a025a),
            on_violet: hex(0xffffff),
            dock_on: hex(0xfcd7e7),
            mark: hex(0xfbd5e6),
            loop_fill: hex(0xfacce1),
            grip: hex(0x8b015a),
            row_on: hex(0xf6e6ed),
            line_on: hex(0xf6e0ea),
            pop_hover: hex(0xf9e9f0),
            mark_text: hex(0x8a025a),
            ..LIGHT
        },
    ],
];

thread_local! {
    /// Whether the light theme is on. The interface is drawn on one thread.
    static LIT: Cell<bool> = const { Cell::new(false) };
    static ACCENT: Cell<Accent> = const { Cell::new(Accent::Violet) };
}

/// The colours in use now.
pub fn c() -> &'static Theme {
    of(!LIT.get())
}

/// The colours of one theme with the accent in use, for a picture of it.
pub fn of(dark: bool) -> &'static Theme {
    with_accent(ACCENT.get(), dark)
}

pub fn with_accent(accent: Accent, dark: bool) -> &'static Theme {
    &THEMES[accent as usize][usize::from(!dark)]
}

/// White on the dark theme, gold on the light one, where white would not show.
pub fn bright() -> Color32 {
    if c().dark { Color32::WHITE } else { c().gold }
}

/// How long hover and toggle fades take, in seconds.
pub const FADE: f32 = 0.16;

/// Text sizes and weights. Inter has real weights, so what matters is set in
/// a heavier one and not only in a brighter colour.
pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

/// For headings.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

/// For very large figures.
pub fn light(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("light".into()))
}

/// Sets up both themes and the fonts, and follows `choice`.
pub fn apply(ctx: &egui::Context, choice: Appearance, accent: Accent) {
    ctx.set_fonts(fonts());
    set_accent(ctx, accent);
    choose(ctx, choice);
    sync(ctx);
}

/// Changes the accent colour of both themes.
pub fn set_accent(ctx: &egui::Context, accent: Accent) {
    ACCENT.set(accent);
    for (theme, dark) in [(egui::Theme::Dark, true), (egui::Theme::Light, false)] {
        ctx.style_mut_of(theme, |style| set_style(style, of(dark)));
    }
    ctx.request_repaint();
}

/// Switches to `choice`. egui also asks Windows to match the title bar.
pub fn choose(ctx: &egui::Context, choice: Appearance) {
    ctx.set_theme(match choice {
        Appearance::Windows => egui::ThemePreference::System,
        Appearance::Dark => egui::ThemePreference::Dark,
        Appearance::Light => egui::ThemePreference::Light,
    });
    ctx.request_repaint();
}

/// Called before each frame is drawn: takes up the theme egui is in, which
/// follows Windows by itself.
pub fn sync(ctx: &egui::Context) {
    LIT.set(ctx.theme() == egui::Theme::Light);
}

fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut add = |family: FontFamily, name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_string(), Arc::new(egui::FontData::from_static(bytes)));
        // egui's own fonts stay behind it, for signs that Inter does not have.
        let chain = std::iter::once(name.to_string()).chain(fallback.iter().cloned()).collect();
        fonts.families.insert(family, chain);
    };
    add(FontFamily::Proportional, "Inter", include_bytes!("../../assets/fonts/Inter-Regular.ttf"));
    add(FontFamily::Name("medium".into()), "Inter Medium", include_bytes!("../../assets/fonts/Inter-Medium.ttf"));
    add(FontFamily::Name("semibold".into()), "Inter SemiBold", include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"));
    add(FontFamily::Name("display".into()), "Inter Display Medium", include_bytes!("../../assets/fonts/InterDisplay-Medium.ttf"));
    add(FontFamily::Name("light".into()), "Inter Display Light", include_bytes!("../../assets/fonts/InterDisplay-Light.ttf"));
    fonts
}

/// A soft shadow `drop` points below, blurred by `blur`.
pub fn shadow(t: &Theme, drop: i8, blur: u8, strength: f32) -> egui::Shadow {
    egui::Shadow { offset: [0, drop], blur, spread: 0, color: t.shadow.gamma_multiply(strength * t.shadow_strength) }
}

fn set_style(style: &mut egui::Style, t: &Theme) {
    style.text_styles = [
        (TextStyle::Small, regular(12.0)),
        (TextStyle::Body, regular(13.0)),
        (TextStyle::Button, medium(13.0)),
        (TextStyle::Heading, display(17.0)),
        (TextStyle::Monospace, FontId::monospace(12.0)),
    ]
    .into();
    style.animation_time = FADE;
    style.interaction.selectable_labels = false;
    style.compact_menu_style = false;

    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(8.0, 6.0);
    s.button_padding = Vec2::new(13.0, 6.0);
    s.interact_size = Vec2::new(40.0, 28.0);
    s.menu_margin = egui::Margin::symmetric(10, 8);
    s.window_margin = egui::Margin::symmetric(20, 16);
    s.icon_width = 16.0;
    s.icon_spacing = 8.0;
    s.combo_height = 280.0;
    s.tooltip_width = 320.0;
    // Only the part that moves is drawn, beside what it scrolls.
    s.scroll = egui::style::ScrollStyle {
        floating: true,
        bar_width: 8.0,
        floating_width: 6.0,
        floating_allocated_width: 14.0,
        handle_min_length: 28.0,
        foreground_color: false,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.0,
        dormant_handle_opacity: 1.0,
        active_handle_opacity: 1.0,
        interact_handle_opacity: 1.0,
        ..egui::style::ScrollStyle::floating()
    };

    let v = &mut style.visuals;
    v.dark_mode = t.dark;
    v.panel_fill = t.desk;
    v.window_fill = t.pop;
    v.extreme_bg_color = t.well;
    v.faint_bg_color = t.line_hover;
    v.code_bg_color = t.raised;
    v.text_edit_bg_color = Some(t.raised);
    v.override_text_color = None;
    v.weak_text_color = Some(t.dim);
    v.hyperlink_color = t.violet_text;
    v.warn_fg_color = t.warn;
    v.error_fg_color = t.red_text;
    v.selection.bg_fill = t.violet_soft;
    v.selection.stroke = Stroke::new(1.0, t.violet_text);
    v.text_cursor.stroke = Stroke::new(1.5, t.violet);
    v.window_stroke = Stroke::NONE;
    v.window_corner_radius = CornerRadius::same(24);
    v.menu_corner_radius = CornerRadius::same(16);
    v.window_shadow = shadow(t, 20, 60, 0.6);
    v.popup_shadow = shadow(t, 10, 34, 0.55);
    v.window_highlight_topmost = false;
    v.striped = false;
    v.slider_trailing_fill = true;
    v.disabled_alpha = 0.42;

    let w = &mut v.widgets;
    let radius = CornerRadius::same(14);
    w.noninteractive.bg_fill = t.window;
    w.noninteractive.weak_bg_fill = t.window;
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.line);
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    w.noninteractive.corner_radius = radius;
    for (state, fill) in [(&mut w.inactive, t.raised), (&mut w.hovered, t.raised_hover), (&mut w.active, t.raised_hover), (&mut w.open, t.raised_hover)] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.5, t.text);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    // The handles of scroll bars.
    w.inactive.bg_fill = t.scroll;
    w.hovered.bg_fill = mix(t.scroll, t.dim, 0.4);
    w.active.bg_fill = mix(t.scroll, t.dim, 0.6);
    // The keyboard's place: egui draws the active look round what has focus.
    w.active.bg_stroke = Stroke::new(1.5, t.violet);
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

/// How a thing with some weight moves from 0 to 1, as on a spring that does not
/// swing: it gathers speed, can be followed with the eye, and settles softly.
/// For what travels, such as a thumb or a page.
pub fn spring(t: f32) -> f32 {
    const STIFF: f32 = 7.5;
    let rest = |t: f32| (1.0 + STIFF * t) * (-STIFF * t).exp();
    let t = t.clamp(0.0, 1.0);
    // What is left at the end is spread out, so that it arrives.
    1.0 - (rest(t) - t * rest(1.0))
}

/// 0 to 1, easing towards `on` over `FADE` seconds. Repaints only while it moves.
pub fn fade(ctx: &egui::Context, id: egui::Id, on: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, on, FADE, ease_out)
}

/// `color` see-through by `t`: 0 is not there at all.
pub fn faded(color: Color32, t: f32) -> Color32 {
    color.gamma_multiply(t.clamp(0.0, 1.0))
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
        let ring = Stroke::new(2.0, c().violet);
        ui.painter().rect_stroke(rect.expand(2.0), CornerRadius::same(radius.saturating_add(2)), ring, egui::StrokeKind::Outside);
    }
}

/// `rect` scaled about its centre: a pressed element shrinks to 97%.
pub fn pressed(rect: Rect, press: f32) -> Rect {
    Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * press))
}

#[derive(Clone, Copy, PartialEq)]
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
    let stored = ctx.data(|d| d.get_temp::<Glide>(id));
    let mut g = stored.unwrap_or(Glide { from: target, to: target, start: now });
    if g.to != target {
        let (current, _) = at(g);
        g = Glide { from: if seconds <= 0.0 { target } else { current }, to: target, start: now };
    }
    // The first time too, or there would be nothing to glide from.
    if stored != Some(g) {
        ctx.data_mut(|d| d.insert_temp(id, g));
    }
    let (value, t) = at(g);
    if t < 1.0 {
        ctx.request_repaint();
    }
    value
}

/// How long a thumb takes to slide to what was chosen, in seconds.
const SLIDE: f32 = 0.34;

#[derive(Clone, Copy, PartialEq)]
struct Slide {
    from: [f32; 2],
    to: f32,
    start: f64,
}

/// The left and right edge of a thumb on its way to `target`, both counted in
/// places. The edge in front is ahead of the one behind, so the thumb stretches
/// a little as it goes. Like [`glide`], a new target starts from where it is.
pub fn slide(ctx: &egui::Context, id: egui::Id, target: f32) -> [f32; 2] {
    let now = ctx.input(|i| i.time);
    let at = |s: Slide| {
        let t = ((now - s.start) as f32 / SLIDE).max(0.0);
        let (front, back) = (spring(t * 1.5), spring(t));
        let right = s.to > s.from[0];
        let part = if right { [back, front] } else { [front, back] };
        ([0, 1].map(|edge| s.from[edge] + (s.to - s.from[edge]) * part[edge]), t < 1.0)
    };
    let stored = ctx.data(|d| d.get_temp::<Slide>(id));
    let mut s = stored.unwrap_or(Slide { from: [target; 2], to: target, start: now });
    if s.to != target {
        s = Slide { from: at(s).0, to: target, start: now };
    }
    if stored != Some(s) {
        ctx.data_mut(|d| d.insert_temp(id, s));
    }
    let (edges, moving) = at(s);
    if moving && s.from != [target; 2] {
        ctx.request_repaint();
    }
    edges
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

/// A track's colour as this theme shows it: a little brighter on dark, deeper
/// and richer on light. The project keeps the colour that was chosen.
pub fn color(rgb: [u8; 3]) -> Color32 {
    let [h, s, v] = to_hsv(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
    from_hsv(if c().dark { [h, s, v * 1.13] } else { [h, (s * 1.4).min(0.8), v * 1.03] })
}

/// `color` as text on a clip or tile tinted with it.
pub fn ink(color: Color32) -> Color32 {
    if c().dark { mix(color, Color32::WHITE, 0.75) } else { mix(color, Color32::from_rgb(20, 14, 40), 0.65) }
}

/// A colour as hue, saturation and value, each 0 to 1, in the sRGB values
/// as they are shown.
fn to_hsv(c: Color32) -> [f32; 3] {
    let [r, g, b] = [c.r(), c.g(), c.b()].map(|x| f32::from(x) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    [h, if max <= 0.0 { 0.0 } else { d / max }, max]
}

fn from_hsv([h, s, v]: [f32; 3]) -> Color32 {
    let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let h = h.rem_euclid(1.0) * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let byte = |x: f32| ((x + m) * 255.0).round() as u8;
    Color32::from_rgb(byte(r), byte(g), byte(b))
}

/// Moves a hue towards `to` by at most `most`, the short way round.
fn nudge(hue: f32, to: f32, most: f32) -> f32 {
    let gap = (to - hue + 0.5).rem_euclid(1.0) - 0.5;
    (hue + gap.clamp(-most, most)).rem_euclid(1.0)
}

/// The gradient a clip's waveform is painted with, made from its track's
/// colour the way sunset posters do it: a deep shade leaning to violet, the
/// colour itself, and a warm, pale glow. A dimmed track colour gives a
/// dimmed gradient.
#[derive(Clone, Copy, Debug)]
pub struct WaveColors {
    pub deep: Color32,
    pub vivid: Color32,
    pub glow: Color32,
}

impl WaveColors {
    pub fn new(base: Color32) -> Self {
        let [h, s, v] = to_hsv(base);
        if c().dark {
            Self {
                deep: from_hsv([nudge(h, 0.76, 0.06), (s * 1.3).min(0.85), v * 0.85]),
                vivid: from_hsv([h, (s * 1.25).min(0.75), v * 1.15]),
                glow: from_hsv([nudge(h, 0.08, 0.04), s * 0.6, v * 1.5]),
            }
        } else {
            // On a light clip low sounds are deep and high ones clear, never
            // washed out.
            Self {
                deep: from_hsv([nudge(h, 0.76, 0.05), (s * 1.06).min(0.78), v * 0.9]),
                vivid: from_hsv([h, (s * 0.92).min(0.68), v * 1.1]),
                glow: from_hsv([nudge(h, 0.08, 0.03), s * 0.66, v * 1.24]),
            }
        }
    }

    /// Along the gradient: 0 is the deep shade, 0.5 the colour, 1 the glow.
    pub fn at(&self, t: f32) -> Color32 {
        let t = t.clamp(0.0, 1.0);
        if t < 0.5 { mix(self.deep, self.vivid, t * 2.0) } else { mix(self.vivid, self.glow, t * 2.0 - 1.0) }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// How far apart two colours are to the eye, as WCAG counts it.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let [r, g, b] = [c.r(), c.g(), c.b()].map(|x| {
                let x = f32::from(x) / 255.0;
                if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn words_can_be_read_in_both_themes() {
        for (accent, t) in Accent::ALL.iter().flat_map(|a| THEMES[*a as usize].iter().map(move |t| (a, t))) {
            for (what, ink, ground) in [
                ("text on an island", t.text, t.island),
                ("text on a button", t.text, t.raised),
                ("text in a window", t.text, t.window),
                ("dim on an island", t.dim, t.island),
                ("dim on the desk", t.dim, t.desk),
                ("dim on a chosen row", t.dim, t.row_on),
                ("main button", t.on_violet, t.violet),
                ("main button under the pointer", t.on_violet, t.violet_hover),
                ("switched on", t.violet_text, t.violet_soft),
                ("switched on in the dock", t.violet_text, t.dock_on),
                ("accent words on an island", t.violet_text, t.island),
                ("accent words in a window", t.violet_text, t.window),
                ("text on a chosen row", t.text, t.row_on),
                ("record button", t.red_text, t.red_soft),
                ("record lit", t.on_red, t.red),
                ("solo lit", t.on_gold, t.gold),
                ("mute lit", t.on_mute, t.mute),
                ("warning in a window", t.warn, t.window),
                ("fault in a window", t.red_text, t.window),
                ("fault message", t.text, t.toast_bad),
                ("marker", t.mark_text, t.mark),
                ("ruler", t.bar_minor, t.island),
            ] {
                let found = contrast(ink, ground);
                assert!(found >= 4.5, "{what}, {accent:?}, dark {}: {found:.2}", t.dark);
            }
            for (what, shape, ground) in [
                ("on an island", t.violet, t.island),
                ("on the dock", t.violet, t.dock),
                ("in a window", t.violet, t.window),
            ] {
                let found = contrast(shape, ground);
                assert!(found >= 3.0, "{accent:?} {what}, dark {}: {found:.2}", t.dark);
            }
        }
    }

    #[test]
    fn an_accent_changes_what_is_on_and_leaves_the_rest() {
        let ctx = egui::Context::default();
        apply(&ctx, Appearance::Dark, Accent::Teal);
        assert_eq!(c().violet, with_accent(Accent::Teal, true).violet);
        assert_ne!(c().violet, DARK.violet);
        assert_eq!((c().red, c().island, c().text), (DARK.red, DARK.island, DARK.text));
        assert_eq!(ctx.style_of(egui::Theme::Light).visuals.selection.bg_fill, of(false).violet_soft);
        // No two look alike, and none could be taken for the red of recording.
        for dark in [true, false] {
            let hue = |color| to_hsv(color)[0];
            let apart = |a: f32, b: f32| ((a - b + 0.5).rem_euclid(1.0) - 0.5).abs();
            for (i, a) in Accent::ALL.into_iter().enumerate() {
                let t = with_accent(a, dark);
                assert!(apart(hue(t.violet), hue(t.red)) > 0.06, "{a:?} is near red");
                for b in &Accent::ALL[i + 1..] {
                    assert!(apart(hue(t.violet), hue(with_accent(*b, dark).violet)) > 0.05, "{a:?} and {b:?}");
                }
            }
        }
        set_accent(&ctx, Accent::Violet);
    }

    #[test]
    fn the_theme_follows_windows_unless_one_is_chosen() {
        let ctx = egui::Context::default();
        let run = |choice, windows| {
            apply(&ctx, choice, Accent::Violet);
            let input = egui::RawInput { system_theme: Some(windows), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| sync(ui.ctx()));
            output.textures_delta.clear();
            c().dark
        };
        use egui::Theme::{Dark, Light};
        assert!(run(Appearance::Windows, Dark));
        assert!(!run(Appearance::Windows, Light));
        assert!(run(Appearance::Dark, Light));
        assert!(!run(Appearance::Light, Dark));
    }

    /// Runs one frame at `time` and returns what `look` gives in it.
    fn at<T>(ctx: &egui::Context, time: f64, look: impl Fn(&egui::Context) -> T) -> T {
        let input = egui::RawInput { time: Some(time), ..Default::default() };
        let mut seen = None;
        let mut output = ctx.run_ui(input, |ui| seen = Some(look(ui.ctx())));
        output.textures_delta.clear();
        seen.unwrap()
    }

    #[test]
    fn a_glide_moves_from_the_very_first_change() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("glide");
        let to = |target: f32| move |ctx: &egui::Context| glide(ctx, id, target, 0.2);
        assert_eq!(at(&ctx, 1.0, to(0.0)), 0.0, "where it begins it stands still");
        assert_eq!(at(&ctx, 1.1, to(1.0)), 0.0);
        let half_way = at(&ctx, 1.15, to(1.0));
        assert!(half_way > 0.1 && half_way < 0.99, "{half_way}");
        assert_eq!(at(&ctx, 1.4, to(1.0)), 1.0);
    }

    #[test]
    fn a_thumb_slides_to_what_is_chosen_with_its_front_edge_ahead() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("thumb");
        let to = |target: f32| move |ctx: &egui::Context| slide(ctx, id, target);
        assert_eq!(at(&ctx, 1.0, to(0.0)), [0.0; 2]);
        assert_eq!(at(&ctx, 1.1, to(2.0)), [0.0; 2]);
        let [left, right] = at(&ctx, 1.2, to(2.0));
        assert!(0.0 < left && left < right && right < 2.0, "{left} {right}");
        // Called back half way, it turns round where it is.
        assert_eq!(at(&ctx, 1.2, to(0.0)), [left, right]);
        let [l, r] = at(&ctx, 1.25, to(0.0));
        assert!(l < left && r < right);
        assert_eq!(at(&ctx, 2.0, to(0.0)), [0.0; 2]);
    }

    #[test]
    fn a_spring_arrives_without_swinging_past() {
        assert_eq!((spring(0.0), spring(1.0)), (0.0, 1.0));
        let steps: Vec<f32> = (0..=100).map(|i| spring(i as f32 / 100.0)).collect();
        assert!(steps.windows(2).all(|w| w[1] >= w[0]));
    }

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
