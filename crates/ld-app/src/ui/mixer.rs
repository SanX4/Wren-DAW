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
            routing(app, ui, id);
            let Some(track) = app.session.project.track_mut(id) else { return };
            tracks::pan_drag(ui, &mut track.pan);
            toggle_row(ui, [&mut track.mute, &mut track.solo, &mut track.armed], recording);
        }
        // The master has none of these; hidden copies keep its fader level
        // with the track faders.
        None => {
            ui.scope(|ui| {
                ui.set_invisible();
                routing_placeholder(ui);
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

/// What a track's routing row takes up, for the master strip to match.
fn routing_placeholder(ui: &mut Ui) {
    let _ = ui.button("Master");
    let _ = ui.button("Sends");
}

/// Where a track plays into, and its sends.
fn routing(app: &mut App, ui: &mut Ui, id: TrackId) {
    let project = &app.session.project;
    let Some(track) = project.track(id) else { return };
    let current = track.output;
    let name = |t: TrackId| project.track(t).map_or_else(String::new, |t| t.name.clone());
    // Tracks this one may play into: any that would not make a loop.
    let targets: Vec<(TrackId, String)> = project
        .tracks
        .iter()
        .filter(|t| Some(t.id) == current || project.can_route(id, t.id))
        .map(|t| (t.id, t.name.clone()))
        .collect();
    let sends: Vec<(TrackId, String)> = track.sends.iter().map(|s| (s.target, name(s.target))).collect();
    let shown = current.map_or_else(|| "Master".to_string(), name);

    let mut output = None;
    egui::ComboBox::from_id_salt(("output", id))
        .width(STRIP_WIDTH - 14.0)
        .selected_text(egui::RichText::new(shown).size(11.0))
        .show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), "Master").clicked() {
                output = Some(None);
            }
            for (target, name) in &targets {
                if ui.selectable_label(current == Some(*target), name).clicked() {
                    output = Some(Some(*target));
                }
            }
        })
        .response
        .on_hover_text("Where this track plays into. A track that others play into works as a bus.");
    if let Some(output) = output.filter(|&o| o != current) {
        app.session.begin("Change output");
        app.session.project.set_track_output(id, output);
    }

    let label = if sends.is_empty() { "Sends".to_string() } else { format!("Sends {}", sends.len()) };
    ui.menu_button(egui::RichText::new(label).size(11.0), |ui| {
        ui.set_min_width(260.0);
        let mut remove = None;
        if sends.is_empty() {
            ui.label(egui::RichText::new("A send plays a copy of this track into another track too.").color(theme::TEXT_DIM));
        }
        for (target, name) in &sends {
            ui.horizontal(|ui| {
                ui.add_sized([70.0, 18.0], egui::Label::new(name.as_str()).truncate());
                let Some(send) = app.session.project.send_mut(id, *target) else { return };
                ui.add(
                    egui::Slider::new(&mut send.volume_db, ld_core::MIN_VOLUME_DB..=ld_core::MAX_VOLUME_DB)
                        .fixed_decimals(1)
                        .suffix(" dB"),
                )
                .on_hover_text("Send level");
                let mut pre = send.pre_fader;
                if ui.checkbox(&mut pre, "Pre").on_hover_text("Taken before the fader and pan").changed() {
                    app.session.begin("Change send");
                    if let Some(send) = app.session.project.send_mut(id, *target) {
                        send.pre_fader = pre;
                    }
                }
                if ui.small_button("Remove").clicked() {
                    remove = Some(*target);
                }
            });
        }
        if let Some(target) = remove {
            app.session.begin("Remove send");
            app.session.project.remove_send(id, target);
        }
        ui.separator();
        let project = &app.session.project;
        let open: Vec<(TrackId, String)> = project
            .tracks
            .iter()
            .filter(|t| project.send(id, t.id).is_none() && project.can_route(id, t.id))
            .map(|t| (t.id, t.name.clone()))
            .collect();
        ui.menu_button("Add send to", |ui| {
            if open.is_empty() {
                ui.label(egui::RichText::new("No track it could send to without a loop.").color(theme::TEXT_DIM));
            }
            for (target, name) in &open {
                if ui.button(name).clicked() {
                    app.session.begin("Add send");
                    app.session.project.add_send(id, *target);
                    ui.close();
                }
            }
        });
    });
}
