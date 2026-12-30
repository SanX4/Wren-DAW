//! The sounds of a built-in instrument, at the top of its window: the ready
//! ones, the user's own (kept in the settings, for every project), and saving
//! the settings as a sound. A project keeps a copy of each sound of the user's
//! that it uses (`Project::sounds`), so that the sound keeps its name on a
//! computer that does not have it. The settings themselves are in the effect.

use super::{App, controls, theme};
use eframe::egui::{self, Align, Id, Key, Layout, RichText, Ui};
use ld_core::{FxId, Project, SavedSound};
use ld_dsp::{EffectSpec, PLAYING, same_sound};
use std::collections::BTreeMap;

/// What was asked for in the row.
pub(super) enum Asked {
    Ready(usize),
    Own(SavedSound),
    Save(String),
    Keep(SavedSound),
    Forget(String),
}

/// Where the name of a sound being saved is kept while it is typed.
fn naming_id(fx: FxId) -> Id {
    Id::unique(("save-sound", fx))
}

/// The settings of `kind` as values in `spec`'s order.
fn values_of(spec: &EffectSpec, params: &BTreeMap<String, f32>) -> Vec<f32> {
    spec.resolve_params(params)
}

/// The rows, in line with the settings below, whose names are `column` wide.
#[allow(clippy::too_many_arguments)]
pub(super) fn rows(
    ui: &mut Ui,
    fx: FxId,
    spec: &EffectSpec,
    values: &[f32],
    library: &[SavedSound],
    in_project: &[SavedSound],
    column: f32,
    gap: f32,
) -> Option<Asked> {
    let ready = ld_dsp::sounds(spec.kind);
    let mut asked = None;
    let current = ready.iter().position(|s| s.is(spec, values));
    // The user's own: those saved here, then those only the project has.
    let mut own: Vec<(&SavedSound, bool)> = library.iter().filter(|s| s.kind == spec.kind).map(|s| (s, true)).collect();
    for sound in in_project.iter().filter(|s| s.kind == spec.kind) {
        if !own.iter().any(|(o, _)| o.name == sound.name) {
            own.push((sound, false));
        }
    }
    let is_own = |sound: &SavedSound| current.is_none() && same_sound(spec, &values_of(spec, &sound.params), values);
    let any_own = own.iter().any(|(s, _)| is_own(s));

    let label = |ui: &mut Ui, text: &str| {
        ui.allocate_ui_with_layout(egui::vec2(column, 26.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_size(egui::vec2(column, 26.0));
            controls::name(ui, text);
        });
        ui.add_space(gap - ui.spacing().item_spacing.x);
    };
    ui.horizontal_top(|ui| {
        label(ui, "Sound");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for (i, sound) in ready.iter().enumerate() {
                if controls::chip_response(ui, current == Some(i), sound.name, 0.0).clicked() {
                    asked = Some(Asked::Ready(i));
                }
            }
            if current.is_none() && !any_own {
                ui.label(RichText::new("Custom").color(theme::c().dim));
            }
        });
    });
    if !own.is_empty() {
        ui.add_space(6.0);
        ui.horizontal_top(|ui| {
            label(ui, "Yours");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for (sound, saved) in &own {
                    let chip = controls::chip_response(ui, is_own(sound), &sound.name, 0.0);
                    let chip = if *saved {
                        chip.on_hover_text("One of your sounds. Right-click to delete it.")
                    } else {
                        chip.on_hover_text("Kept in this project. Right-click to add it to your sounds.")
                    };
                    if chip.clicked() {
                        asked = Some(Asked::Own((*sound).clone()));
                    }
                    chip.context_menu(|ui| {
                        if *saved {
                            if ui.button("Delete from your sounds").clicked() {
                                asked = Some(Asked::Forget(sound.name.clone()));
                                ui.close();
                            }
                            controls::menu_note(ui, "Projects that use it keep it.");
                        } else if ui.button("Add to your sounds").clicked() {
                            asked = Some(Asked::Keep((*sound).clone()));
                            ui.close();
                        }
                    });
                }
            });
        });
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        label(ui, "");
        if let Some(name) = save_field(ui, fx) {
            asked = Some(Asked::Save(name));
        }
    });
    asked
}

/// The button that saves the settings as a sound, or the name being typed.
fn save_field(ui: &mut Ui, fx: FxId) -> Option<String> {
    let id = naming_id(fx);
    let Some(mut name) = ui.data_mut(|d| d.get_temp::<String>(id)) else {
        let button = ui.add(controls::Btn::soft("Save sound...")).on_hover_text(
            "Keep these settings as a sound of your own, offered in every project.",
        );
        if button.clicked() {
            ui.data_mut(|d| d.insert_temp(id, String::new()));
        }
        return None;
    };
    let field = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Name").desired_width(160.0));
    if !field.has_focus() && name.is_empty() && !field.lost_focus() {
        field.request_focus();
    }
    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let save = ui.add_enabled(!name.trim().is_empty(), controls::Btn::soft("Save")).clicked() || entered;
    let cancel = ui.add(controls::Btn::quiet("Cancel")).clicked() || ui.input(|i| i.key_pressed(Key::Escape));
    let trimmed = name.trim().to_string();
    if (save && !trimmed.is_empty()) || cancel {
        ui.data_mut(|d| d.remove::<String>(id));
        return (!cancel).then_some(trimmed);
    }
    ui.data_mut(|d| d.insert_temp(id, name));
    None
}

/// A sound's settings with how `params` plays kept.
fn with_playing(spec: &EffectSpec, sound: &BTreeMap<String, f32>, params: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
    let before = values_of(spec, params);
    let mut next = spec.default_params();
    next.extend(sound.iter().filter(|(id, _)| !PLAYING.contains(&id.as_str())).map(|(id, v)| (id.clone(), *v)));
    for (param, value) in spec.params.iter().zip(before) {
        if PLAYING.contains(&param.id) {
            next.insert(param.id.to_string(), value);
        }
    }
    next
}

/// The defaults of a new instrument, keeping how `params` plays: a reset
/// does not make an older song's instrument follow more than it did.
pub(super) fn reset(spec: &EffectSpec, params: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
    with_playing(spec, &spec.new_params(), params)
}

/// Does what was asked for the instrument `fx`.
pub(super) fn apply(app: &mut App, fx: FxId, asked: Asked) {
    let Some(slot) = app.session.project.fx_slot(fx) else { return };
    let Some(spec) = ld_dsp::find(&slot.kind) else { return };
    let params = slot.params.clone();
    match asked {
        Asked::Ready(i) => {
            let Some(sound) = ld_dsp::sounds(spec.kind).get(i) else { return };
            app.session.begin("Choose sound");
            set_params(&mut app.session.project, fx, with_playing(spec, &sound.params(spec), &params));
        }
        Asked::Own(sound) => {
            app.session.begin("Choose sound");
            set_params(&mut app.session.project, fx, with_playing(spec, &sound.params, &params));
            keep_in(&mut app.session.project.sounds, sound);
        }
        Asked::Save(name) => {
            let values = values_of(spec, &params);
            let settings = spec
                .params
                .iter()
                .zip(values)
                .filter(|(p, _)| !PLAYING.contains(&p.id))
                .map(|(p, v)| (p.id.to_string(), v))
                .collect();
            let sound = SavedSound { kind: spec.kind.to_string(), name, params: settings };
            app.session.begin("Save sound");
            keep_in(&mut app.session.project.sounds, sound.clone());
            keep_in(&mut app.settings.my_sounds, sound);
            app.sounds_changed();
        }
        Asked::Keep(sound) => {
            keep_in(&mut app.settings.my_sounds, sound);
            app.sounds_changed();
        }
        Asked::Forget(name) => {
            app.settings.my_sounds.retain(|s| !(s.kind == spec.kind && s.name == name));
            app.sounds_changed();
        }
    }
    keep_used(&mut app.session.project);
}

fn set_params(project: &mut Project, fx: FxId, params: BTreeMap<String, f32>) {
    if let Some(slot) = project.fx_slot_mut(fx) {
        slot.params = params;
    }
}

/// Adds `sound` to `sounds`, in place of one of the same name.
fn keep_in(sounds: &mut Vec<SavedSound>, sound: SavedSound) {
    match sounds.iter_mut().find(|s| s.kind == sound.kind && s.name == sound.name) {
        Some(old) => *old = sound,
        None => sounds.push(sound),
    }
}

/// Drops the project's copies of sounds that none of its instruments uses.
pub(super) fn keep_used(project: &mut Project) {
    let slots: Vec<(String, BTreeMap<String, f32>)> = project
        .tracks
        .iter()
        .flat_map(|t| &t.fx)
        .filter(|f| f.instrument)
        .map(|f| (f.kind.clone(), f.params.clone()))
        .collect();
    project.sounds.retain(|sound| {
        let Some(spec) = ld_dsp::find(&sound.kind) else { return true };
        let wanted = values_of(spec, &sound.params);
        slots.iter().any(|(kind, params)| *kind == sound.kind && same_sound(spec, &wanted, &values_of(spec, params)))
    });
}

/// A heading over the settings of how an instrument is played.
pub(super) fn playing_heading(ui: &mut Ui) {
    ui.label("");
    ui.end_row();
    ui.label(RichText::new("Playing").font(theme::medium(14.0)).color(theme::c().text));
    ui.end_row();
}
