//! The track control panel to the left of the lanes.

use super::{Action, App, theme};
use eframe::egui::{
    self, Align2, CornerRadius, FontId, Id, Key, Layout, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2,
};
use ld_core::{InputRouting, TRACK_COLORS, TrackId};

const METER_WIDTH: f32 = 13.0;

/// The corner above the panel.
pub(super) fn header(app: &mut App, ui: &mut Ui, rect: Rect) {
    ui.painter_at(rect).rect_filled(rect, CornerRadius::ZERO, theme::PANEL);
    let builder = UiBuilder::new()
        .max_rect(rect.shrink2(Vec2::new(8.0, 7.0)))
        .layout(Layout::left_to_right(egui::Align::Center))
        .id_salt("track-header");
    let mut child = ui.new_child(builder);
    let add = app.keys.hint("Add track", Action::NewTrack);
    if child.button("+ Track").on_hover_text(add).clicked() {
        app.session.add_track();
    }
    let import = match app.keys.all_text(Action::Import) {
        keys if keys.is_empty() => "Insert audio files".to_string(),
        keys => format!("Insert audio files ({keys})"),
    };
    if child.button("Import...").on_hover_text(import).clicked() {
        app.pick_and_import();
    }
}

pub(super) fn show(app: &mut App, ui: &mut Ui, panel: Rect, row_height: f32, scroll: f32) {
    ui.painter_at(panel).rect_filled(panel, CornerRadius::ZERO, theme::BACKGROUND);
    let ids: Vec<TrackId> = app.session.project.tracks.iter().map(|t| t.id).collect();
    for (index, id) in ids.into_iter().enumerate() {
        let top = panel.top() + index as f32 * row_height - scroll;
        let row = Rect::from_min_size(Pos2::new(panel.left(), top), Vec2::new(panel.width(), row_height));
        if row.intersects(panel) {
            track_row(app, ui, id, index, row, panel);
        }
    }
}

fn track_row(app: &mut App, ui: &mut Ui, id: TrackId, index: usize, row: Rect, panel: Rect) {
    let visible = row.intersect(panel);
    // Registered first, so the widgets drawn on top take clicks before it.
    let background = ui.interact(visible, Id::unique(("track-row", id)), Sense::click());
    if background.clicked() || background.secondary_clicked() {
        app.session.selected_track = Some(id);
    }
    background.context_menu(|ui| track_menu(app, ui, id, index));

    let Some(track) = app.session.project.track(id) else { return };
    let color = theme::color(track.color);
    let painter = ui.painter_at(visible);
    let fill = if app.session.selected_track == Some(id) { theme::PANEL_SELECTED } else { theme::PANEL };
    painter.rect_filled(row, CornerRadius::ZERO, fill);
    painter.rect_filled(Rect::from_min_size(row.min, Vec2::new(5.0, row.height())), CornerRadius::ZERO, color);
    painter.hline(row.x_range(), row.bottom(), Stroke::new(1.0, theme::BORDER));
    painter.text(
        row.left_top() + Vec2::new(10.0, 6.0),
        Align2::LEFT_TOP,
        (index + 1).to_string(),
        FontId::proportional(11.0),
        theme::TEXT_DIM,
    );

    let meter = Rect::from_min_max(
        Pos2::new(row.right() - METER_WIDTH - 4.0, row.top() + 4.0),
        Pos2::new(row.right() - 4.0, row.bottom() - 4.0),
    );
    let level = app.levels.get(&Some(id));
    theme::meter(
        ui,
        meter.intersect(panel),
        level.map_or([0.0; 2], |l| l.peak),
        level.map_or([0.0; 2], |l| l.hold),
        level.is_some_and(|l| l.clipped),
    );
    let lamp = ui.interact(meter.intersect(panel), Id::unique(("track-meter", id)), Sense::click());
    if lamp.clicked() {
        if let Some(level) = app.levels.get_mut(&Some(id)) {
            level.clipped = false;
        }
    }

    let content = Rect::from_min_max(row.min + Vec2::new(26.0, 3.0), Pos2::new(meter.left() - 5.0, row.bottom() - 2.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(content).id_salt(("track", id)));
    child.set_clip_rect(visible);
    name_line(app, &mut child, id);
    button_line(app, &mut child, id);
    level_line(app, &mut child, id);
}

fn name_line(app: &mut App, ui: &mut Ui, id: TrackId) {
    if let Some((renaming, text)) = &mut app.renaming {
        if *renaming == id {
            let edit = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width()));
            let cancel = ui.input(|i| i.key_pressed(Key::Escape));
            if edit.lost_focus() || cancel {
                let name = text.trim().to_string();
                app.renaming = None;
                if !cancel && !name.is_empty() {
                    app.session.begin("Rename track");
                    if let Some(track) = app.session.project.track_mut(id) {
                        track.name = name;
                    }
                }
            } else if !edit.has_focus() {
                edit.request_focus();
            }
            return;
        }
    }
    let Some(track) = app.session.project.track(id) else { return };
    let name = track.name.clone();
    let label = egui::Label::new(egui::RichText::new(&name).strong())
        .truncate()
        .selectable(false)
        .sense(Sense::click());
    let response = ui.add(label).on_hover_text("Double-click to rename");
    if response.clicked() {
        app.session.selected_track = Some(id);
    }
    if response.double_clicked() {
        app.renaming = Some((id, name));
    }
}

pub(super) fn button_line(app: &mut App, ui: &mut Ui, id: TrackId) {
    let channels = app.audio.io.as_ref().and_then(|io| io.input_info()).map(|i| i.2);
    let can_monitor = app.audio.io.as_ref().is_none_or(|io| io.input_info().is_none() || io.can_monitor());
    let recording = app.recording_from.is_some();
    let mut open_fx = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let Some(track) = app.session.project.track_mut(id) else { return };
        if theme::toggle(ui, track.mute, "M", theme::MUTE, "Mute") {
            track.mute = !track.mute;
        }
        if theme::toggle(ui, track.solo, "S", theme::SOLO, "Solo") {
            track.solo = !track.solo;
        }
        // Arming is fixed while recording: the takes are already open.
        ui.add_enabled_ui(!recording, |ui| {
            if theme::toggle(ui, track.armed, "R", theme::RECORD, "Arm for recording") {
                track.armed = !track.armed;
            }
        });
        let active = track.fx.iter().filter(|f| !f.bypass).count();
        let label = if track.fx.is_empty() { "FX".to_string() } else { format!("FX {}", track.fx.len()) };
        if theme::toggle(ui, active > 0, &label, theme::ACCENT, "Effect chain") {
            open_fx = true;
        }
        if track.armed {
            let hint = if can_monitor {
                "Hear the input through this track. Use headphones to avoid feedback."
            } else {
                "Monitoring needs the input and output at the same sample rate."
            };
            ui.add_enabled_ui(can_monitor, |ui| {
                if theme::toggle(ui, track.monitor, "Mon", theme::ACCENT, hint) {
                    track.monitor = !track.monitor;
                }
            });
            ui.add_enabled_ui(!recording, |ui| input_picker(ui, &mut track.input, channels.unwrap_or(2)));
        }
    });
    if open_fx {
        app.session.selected_track = Some(id);
        app.fx_window = Some(Some(id));
        app.fx_selected = None;
    }
}

fn input_label(routing: InputRouting) -> String {
    match routing {
        InputRouting::Mono { channel } => format!("In {}", channel + 1),
        InputRouting::Stereo { first_channel } => format!("In {}-{}", first_channel + 1, first_channel + 2),
    }
}

fn input_picker(ui: &mut Ui, routing: &mut InputRouting, channels: usize) {
    let channels = channels.min(64) as u16;
    ui.menu_button(egui::RichText::new(input_label(*routing)).size(11.0), |ui| {
        let mut choose = |ui: &mut Ui, option: InputRouting| {
            if ui.selectable_label(*routing == option, input_label(option)).clicked() {
                *routing = option;
                ui.close();
            }
        };
        for channel in 0..channels {
            choose(ui, InputRouting::Mono { channel });
        }
        if channels >= 2 {
            ui.separator();
            for first_channel in (0..channels - 1).step_by(2) {
                choose(ui, InputRouting::Stereo { first_channel });
            }
        }
    });
}

pub(super) fn pan_drag(ui: &mut Ui, pan: &mut f32) {
    let mut percent = *pan * 100.0;
    let widget = egui::DragValue::new(&mut percent)
        .range(-100.0..=100.0)
        .speed(1.0)
        .custom_formatter(|v, _| match v.round() as i32 {
            0 => "C".to_string(),
            v if v < 0 => format!("L{}", -v),
            v => format!("R{v}"),
        })
        .custom_parser(|text| {
            let text = text.trim().to_ascii_uppercase();
            match text.chars().next() {
                Some('C') => Some(0.0),
                Some('L') => text[1..].trim().parse::<f64>().ok().map(|v| -v),
                Some('R') => text[1..].trim().parse().ok(),
                _ => text.parse().ok(),
            }
        });
    let response = ui.add(widget).on_hover_text("Pan (double-click to type, right-click to centre)");
    if response.secondary_clicked() {
        *pan = 0.0;
    } else if response.changed() {
        *pan = (percent / 100.0).clamp(-1.0, 1.0);
    }
}

fn level_line(app: &mut App, ui: &mut Ui, id: TrackId) {
    let Some(track) = app.session.project.track_mut(id) else { return };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        theme::fader(ui, &mut track.volume_db, Vec2::new(92.0, 16.0));
        pan_drag(ui, &mut track.pan);
        ui.add(
            egui::Label::new(egui::RichText::new(theme::format_db(track.volume_db)).size(10.0).color(theme::TEXT_DIM))
                .extend()
                .selectable(false),
        );
    });
}

fn track_menu(app: &mut App, ui: &mut Ui, id: TrackId, index: usize) {
    let item = |ui: &mut Ui, enabled: bool, text: &str| {
        let clicked = ui.add_enabled(enabled, egui::Button::new(text)).clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    let count = app.session.project.tracks.len();
    if item(ui, true, "Rename") {
        app.renaming = app.session.project.track(id).map(|t| (id, t.name.clone()));
    }
    if item(ui, true, "Insert track below") {
        app.session.selected_track = Some(id);
        app.session.add_track();
    }
    if item(ui, index > 0, "Move up") {
        app.session.begin("Move track");
        app.session.project.move_track(id, index - 1);
    }
    if item(ui, index + 1 < count, "Move down") {
        app.session.begin("Move track");
        app.session.project.move_track(id, index + 1);
    }
    ui.menu_button("Colour", |ui| {
        ui.horizontal(|ui| {
            for rgb in TRACK_COLORS {
                let swatch = egui::Button::new("  ").fill(theme::color(rgb));
                if ui.add(swatch).clicked() {
                    app.session.begin("Track colour");
                    if let Some(track) = app.session.project.track_mut(id) {
                        track.color = rgb;
                    }
                    ui.close();
                }
            }
        });
    });
    ui.separator();
    let busy = app.recording_from.is_some();
    if item(ui, !busy, "Delete track") {
        app.delete_track(id);
    }
}
