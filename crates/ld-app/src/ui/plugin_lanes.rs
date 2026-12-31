//! Lanes for a plugin's settings. Wren knows a plugin's settings only while
//! it runs, so what a running plugin says of them is kept here, and kept on
//! after it stops, for its lanes' names and how they show values. A lane of a
//! plugin that has not run in this session still shows, under the setting's
//! id.
//!
//! The plugin's panel lists its settings, each with a chip that shows its
//! lane. With Write automation on, a setting moved in the plugin's window
//! while the song plays is written into its lane.

use super::automation::{self, LaneKey, Owner};
use super::{App, auto_write, controls, fx, theme};
use eframe::egui::{self, RichText, Ui};
use ld_core::{AutoTarget, FxId, FxSlot, Project};
use ld_vst::{ParamInfo, Unit};
use std::collections::{HashMap, HashSet};

/// Each plugin's name and settings, by its slot.
pub(super) type KnownSettings = HashMap<FxId, (String, &'static [ParamInfo])>;

/// Settings listed before the list gets a field to find one.
const FIND_FROM: usize = 12;
/// Height of a row in the list of settings.
const ROW: f32 = 24.0;

/// Takes in the settings of the plugins that run. Those of a plugin that has
/// stopped are kept; those of slots gone from the project are not.
pub(super) fn refresh(app: &mut App) {
    let project = &app.session.project;
    let known = &mut app.view.plugin_settings;
    known.retain(|id, _| project.fx_slot(*id).is_some_and(|s| Project::is_plugin_kind(&s.kind)));
    for slot in project.fx_slots().filter(|s| Project::is_plugin_kind(&s.kind)) {
        if let Some(settings) = app.plugins.settings(slot.id) {
            known.insert(slot.id, (fx::plugin_name(&app.plugins, slot), settings));
        }
    }
}

/// What the plugin in slot `fx` said of its setting `id`.
pub(super) fn setting(known: &KnownSettings, fx: FxId, id: &str) -> Option<&'static ParamInfo> {
    known.get(&fx)?.1.iter().find(|s| s.id == id)
}

/// A switch or a list, which goes in steps.
pub(super) fn in_steps(setting: &ParamInfo) -> bool {
    matches!(setting.unit, Unit::Toggle | Unit::Choice)
}

/// The lanes of the plugin in `slot`: those with points and those asked
/// for, in the plugin's order of its settings, with their names.
pub(super) fn lanes(
    project: &Project,
    owner: Owner,
    slot: &FxSlot,
    known: &KnownSettings,
    shown: &HashSet<LaneKey>,
) -> Vec<(AutoTarget, String)> {
    let kept = project.automation(owner).into_iter().flatten().map(|e| &e.target);
    let asked = shown.iter().filter(|k| k.0 == owner).map(|k| &k.1);
    let mut ids: Vec<&str> = kept
        .chain(asked)
        .filter_map(|t| match t {
            AutoTarget::Param { fx, param } if *fx == slot.id => Some(param.as_str()),
            _ => None,
        })
        .collect();
    let settings = known.get(&slot.id);
    let place = |id: &str| settings.and_then(|(_, s)| s.iter().position(|p| p.id == id)).unwrap_or(usize::MAX);
    ids.sort_by(|a, b| place(a).cmp(&place(b)).then(a.cmp(b)));
    ids.dedup();
    let plugin = settings.map_or_else(|| slot.name.clone().unwrap_or_else(|| slot.kind.clone()), |(name, _)| name.clone());
    ids.into_iter()
        .map(|id| {
            let name = setting(known, slot.id, id).map_or(id, |s| s.name);
            (AutoTarget::Param { fx: slot.id, param: id.to_string() }, format!("{plugin}: {name}"))
        })
        .collect()
}

/// A plugin's setting at a height in its lane, in words.
pub(super) fn describe(setting: &ParamInfo, height: f32) -> String {
    let value = setting.clamp(setting.from_normalized(height));
    match setting.unit {
        Unit::Toggle => if value >= 0.5 { "On" } else { "Off" }.to_string(),
        Unit::Choice => setting.choices.get(value.max(0.0) as usize).map_or_else(|| format!("{value}"), |c| c.to_string()),
        unit => {
            let decimals = if setting.max - setting.min >= 100.0 { 0 } else { 2 };
            let units = match unit {
                Unit::Db => "dB",
                Unit::Hz => "Hz",
                Unit::Ms => "ms",
                Unit::Percent => "%",
                Unit::Ratio => ":1",
                Unit::Semitones => "st",
                Unit::Cents => "ct",
                Unit::Seconds => "s",
                _ => "",
            };
            format!("{value:.decimals$} {units}").trim_end().to_string()
        }
    }
}

/// The part of a plugin's panel that lists its settings, each with a chip
/// that shows or hides its lane.
pub(super) fn section(app: &mut App, ui: &mut Ui, id: FxId) {
    let Some(owner) = app.session.project.fx_owner(id) else { return };
    let Some(settings) = app.view.plugin_settings.get(&id).map(|k| k.1).filter(|s| !s.is_empty()) else { return };
    ui.add_space(8.0);
    ui.label(RichText::new("Automation").strong());
    ui.label(
        RichText::new(
            "Show a setting's lane under the track to change it as the song plays. With Write automation on, \
             what you move in the plugin's window while the song plays goes into its lane.",
        )
        .color(theme::c().dim),
    );
    let find_id = egui::Id::unique(("plugin-lanes-find", id));
    let mut find: String = ui.data(|d| d.get_temp(find_id)).unwrap_or_default();
    if settings.len() > FIND_FROM {
        let field = ui.add(egui::TextEdit::singleline(&mut find).hint_text("Find a setting").desired_width(220.0));
        field.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::TextInput, true, "Find a setting"));
        ui.data_mut(|d| d.insert_temp(find_id, find.clone()));
    }
    let needle = find.trim().to_lowercase();
    let listed: Vec<&ParamInfo> = settings.iter().filter(|s| needle.is_empty() || s.name.to_lowercase().contains(&needle)).collect();
    let now = app.position();
    let mut toggle = None;
    let name_width = 180.0;
    egui::ScrollArea::vertical().id_salt(("plugin-lanes", id)).max_height(10.0 * ROW).auto_shrink([false, true]).show_rows(
        ui,
        ROW,
        listed.len(),
        |ui, rows| {
            for setting in &listed[rows] {
                let key = (owner, AutoTarget::Param { fx: id, param: setting.id.to_string() });
                let project = &app.session.project;
                let envelope = project.envelope(key.0, &key.1);
                let shown = automation::is_shown(&app.view.auto_shown, &app.view.auto_hidden, project, &key);
                ui.horizontal(|ui| {
                    ui.set_height(ROW);
                    ui.allocate_ui_with_layout(egui::vec2(name_width, ROW), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_width(name_width);
                        controls::name(ui, setting.name);
                    });
                    let hint = if shown { "Hide the automation lane" } else { "Show the automation lane, to change this setting over time" };
                    if controls::chip(ui, envelope.is_some() || shown, "A", hint) {
                        toggle = Some(key.1.clone());
                    }
                    if let Some(envelope) = envelope {
                        ui.label(RichText::new(describe(setting, envelope.value_at(now))).color(theme::c().dim));
                    }
                });
            }
        },
    );
    if let Some(lane) = toggle {
        automation::toggle(app, owner, &lane);
    }
}

/// A setting moved in the window of the plugin in slot `fx`, to `value`:
/// written into its lane while automation is being written.
pub(super) fn write(app: &mut App, fx: FxId, id: &str, value: f32) {
    if !auto_write::writing(app) {
        return;
    }
    let Some(owner) = app.session.project.fx_owner(fx) else { return };
    let Some(setting) = setting(&app.view.plugin_settings, fx, id) else { return };
    auto_write::touch_from_plugin(app, owner, &AutoTarget::Param { fx, param: id.to_string() }, setting.to_normalized(value));
}

/// Writes what was moved in plugin windows since the last frame.
pub(super) fn write_moved(app: &mut App) {
    for (fx, id, value) in app.plugins.take_moved() {
        write(app, fx, &id, value);
    }
}
