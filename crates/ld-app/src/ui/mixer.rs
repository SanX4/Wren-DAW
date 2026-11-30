//! The mixer: one channel strip per track, plus the master.

use super::{App, theme, tracks};
use eframe::egui::{self, CornerRadius, Layout, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};
use ld_core::TrackId;

const STRIP_WIDTH: f32 = 92.0;

/// Slides open and closed with Ctrl+M.
pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let mut open = app.show_mixer;
    egui::Panel::bottom("mixer")
        .resizable(true)
        .drag_to_open(false)
        .default_size(250.0)
        .size_range(190.0..=440.0)
        .show_collapsible(ui, &mut open, |ui| {
            let height = ui.available_height();
            egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    strip(app, ui, None, height);
                    ui.separator();
                    let ids: Vec<TrackId> = app.session.project.tracks.iter().map(|t| t.id).collect();
                    for id in ids {
                        strip(app, ui, Some(id), height);
                    }
                });
            });
        });
    app.show_mixer = open;
}

/// Mute, solo and record-arm. Arming is fixed while recording.
fn toggle_row(ui: &mut Ui, [mute, solo, armed]: [&mut bool; 3], recording: bool) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.add_space(2.0);
        if theme::toggle(ui, *mute, "M", theme::MUTE, "Mute") {
            *mute = !*mute;
        }
        if theme::toggle(ui, *solo, "S", theme::SOLO, "Solo") {
            *solo = !*solo;
        }
        ui.add_enabled_ui(!recording, |ui| {
            if theme::toggle(ui, *armed, "R", theme::RECORD, "Arm for recording") {
                *armed = !*armed;
            }
        });
    });
}

/// One channel strip. `None` is the master bus.
fn strip(app: &mut App, ui: &mut Ui, id: Option<TrackId>, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(STRIP_WIDTH, height - 4.0), Sense::hover());
    let (name, color) = match id {
        None => ("MASTER".to_string(), theme::TEXT_DIM),
        Some(id) => match app.session.project.track(id) {
            Some(t) => (t.name.clone(), theme::color(t.color)),
            None => return,
        },
    };
    let selected = id.is_some() && app.session.selected_track == id;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(3), if selected { theme::PANEL_SELECTED } else { theme::LANE });
    painter.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
    painter.rect_filled(
        Rect::from_min_size(rect.min, Vec2::new(rect.width(), 4.0)),
        CornerRadius::same(2),
        color,
    );

    let builder = UiBuilder::new()
        .max_rect(rect.shrink2(Vec2::new(5.0, 7.0)))
        .layout(Layout::top_down(egui::Align::Center))
        .id_salt(("mixer-strip", id));
    let mut ui = ui.new_child(builder);
    let ui = &mut ui;

    let label = egui::Label::new(egui::RichText::new(name).strong().size(12.0))
        .truncate()
        .selectable(false)
        .sense(Sense::click());
    if ui.add(label).clicked() && id.is_some() {
        app.session.selected_track = id;
    }

    let fx_count = app.session.project.fx_chain(id).map_or(0, Vec::len);
    let fx_label = if fx_count == 0 { "FX".to_string() } else { format!("FX {fx_count}") };
    if theme::toggle(ui, fx_count > 0, &fx_label, theme::ACCENT, "Effect chain") {
        app.fx_window = Some(id);
        app.fx_selected = None;
    }

    let recording = app.recording_from.is_some();
    match id {
        Some(id) => {
            let Some(track) = app.session.project.track_mut(id) else { return };
            tracks::pan_drag(ui, &mut track.pan);
            toggle_row(ui, [&mut track.mute, &mut track.solo, &mut track.armed], recording);
        }
        // The master has neither; hidden copies keep its fader level with
        // the track faders.
        None => {
            ui.scope(|ui| {
                ui.set_invisible();
                tracks::pan_drag(ui, &mut 0.0);
                toggle_row(ui, [&mut false, &mut false, &mut false], true);
            });
        }
    }

    let travel = (ui.available_height() - 18.0).max(40.0);
    let (clip_lamp, peak, hold) = app
        .levels
        .get(&id)
        .map_or((false, [0.0; 2], [0.0; 2]), |l| (l.clipped, l.peak, l.hold));
    let mut reset_lamp = false;
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        let volume = match id {
            Some(id) => match app.session.project.track_mut(id) {
                Some(t) => &mut t.volume_db,
                None => return,
            },
            None => &mut app.session.project.master.volume_db,
        };
        theme::fader(ui, volume, Vec2::new(30.0, travel));
        ui.add_space(6.0);
        let (meter, response) = ui.allocate_exact_size(Vec2::new(16.0, travel), Sense::click());
        theme::meter(ui, meter, peak, hold, clip_lamp);
        reset_lamp = response.clicked();
    });
    if reset_lamp {
        if let Some(level) = app.levels.get_mut(&id) {
            level.clipped = false;
        }
    }
    let db = match id {
        Some(id) => app.session.project.track(id).map_or(0.0, |t| t.volume_db),
        None => app.session.project.master.volume_db,
    };
    ui.label(egui::RichText::new(theme::format_db(db)).size(10.5).color(theme::TEXT_DIM));
}
