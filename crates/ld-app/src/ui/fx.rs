//! The effect chain window. Controls are generated from each effect's
//! parameter list, so new effects need no UI code.

use super::controls::{self, Btn, Icon, Tone};
use super::{App, auto_write, automation, sampler, sounds, theme};
use eframe::egui::{self, Align, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Ui, UiBuilder, Vec2};
use ld_core::{AutoTarget, FxId, FxSlot, KeyFrom, Project, TrackId};
use ld_dsp::{ParamSpec, Scale};
use ld_vst::{PluginHost, PluginStatus};

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    let Some(target) = app.fx_window else { return };
    let title = match target {
        None => "FX: Master".to_string(),
        Some(id) => match app.session.project.track(id) {
            Some(track) => format!("FX: {}", track.name),
            // The track was deleted or the edit that made it was undone.
            None => {
                app.fx_window = None;
                return;
            }
        },
    };
    let mut open = true;
    controls::window(&title)
        .id(egui::Id::unique("fx-window"))
        .default_pos([300.0, 120.0])
        .show(ctx, |ui| {
            controls::title(ui, &title, 212.0 + 24.0 + 440.0, &mut open);
            // An instrument has more settings than a small window has room
            // for: they scroll, under a title that stays in view.
            let room = (ctx.content_rect().height() - AROUND_SETTINGS).max(120.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 24.0;
                ui.allocate_ui(Vec2::new(212.0, 300.0), |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        chain_list(app, ui, target);
                    });
                });
                ui.allocate_ui_with_layout(Vec2::new(440.0, room), Layout::top_down(Align::Min), |ui| {
                    let list = egui::ScrollArea::vertical().id_salt(("fx-settings", app.fx_selected)).max_height(room);
                    list.auto_shrink([false, true]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                        parameters(app, ui, target);
                    });
                });
            });
        });
    if !open {
        app.fx_window = None;
    }
}

/// The height of the effects window's title and margins, with a little of the
/// screen left free.
const AROUND_SETTINGS: f32 = 110.0;

enum Action {
    Remove(FxId),
    Move(FxId, usize),
}

/// One effect in the chain: its switch and its name on a rounded row.
/// Returns whether the switch and the row were clicked.
/// `rest` is the colour of what it lies on.
/// In the sidebar it is not `inset`: its switch lines up with the fields there.
fn slot_row(ui: &mut Ui, id: FxId, name: &str, on: bool, chosen: bool, inset: bool) -> (bool, bool) {
    let t = theme::c();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::click());
    let lit = theme::fade(ui.ctx(), response.id.with("on"), chosen);
    let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
    let (rest, inner, body) = if inset {
        (t.window, rect.shrink2(Vec2::new(10.0, 0.0)), rect)
    } else {
        (t.island, rect, rect.expand2(Vec2::new(8.0, 0.0)))
    };
    let fill = theme::mix(theme::mix(rest, t.line_hover, hover), t.line_on, lit);
    ui.painter().rect_filled(body, CornerRadius::same(13), fill);
    let mut row = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)).id_salt(("fx-slot", id)));
    let switched = controls::switch(&mut row, on, &format!("{name} on")).on_hover_text("Enable or bypass").clicked();
    let place = Rect::from_min_max(Pos2::new(inner.left() + 50.0, inner.top()), inner.max);
    let ink = if on { t.text } else { t.dim };
    let mut words = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::left_to_right(Align::Center)).id_salt(("fx-name", id)));
    words.add(egui::Label::new(RichText::new(name).font(theme::medium(13.0)).color(ink)).truncate().selectable(false));
    theme::focus(ui, &response, rect, 13, name);
    (switched, response.clicked())
}

fn chain_list(app: &mut App, ui: &mut Ui, target: Option<TrackId>) {
    ui.set_min_width(200.0);
    let chain: Vec<(FxId, String, bool)> = app
        .session
        .project
        .fx_chain(target)
        .map(|c| c.iter().map(|f| (f.id, display_name(&app.plugins, f), f.bypass)).collect())
        .unwrap_or_default();
    if app.fx_selected.is_none_or(|s| chain.iter().all(|f| f.0 != s)) {
        app.fx_selected = chain.first().map(|f| f.0);
    }
    let mut action = None;
    if chain.is_empty() {
        ui.label(egui::RichText::new("No effects yet.").color(theme::c().dim));
    }
    for (id, name, bypass) in &chain {
        let (switched, chosen) = slot_row(ui, *id, name, !bypass, app.fx_selected == Some(*id), true);
        if switched {
            set_bypass(app, target, *id, !bypass);
        }
        if chosen {
            app.fx_selected = Some(*id);
        }
    }
    // What can be done with the chosen one.
    if let Some(index) = chain.iter().position(|f| app.fx_selected == Some(f.0)) {
        let id = chain[index].0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if chain.len() > 1 {
                let hint = "Earlier in the chain";
                if ui.add_enabled_ui(index > 0, |ui| controls::round(ui, Icon::Up, 28.0, Tone::Quiet { on: false }, hint)).inner.clicked() {
                    action = Some(Action::Move(id, index - 1));
                }
                let hint = "Later in the chain";
                let last = index + 1 == chain.len();
                if ui.add_enabled_ui(!last, |ui| controls::round(ui, Icon::Down, 28.0, Tone::Quiet { on: false }, hint)).inner.clicked() {
                    action = Some(Action::Move(id, index + 1));
                }
            }
            if ui.add(Btn::quiet("Remove").height(28.0)).clicked() {
                action = Some(Action::Remove(id));
            }
        });
    }
    match action {
        Some(Action::Remove(id)) => {
            // So that undo brings a plugin back as it is now.
            app.capture_plugins();
            app.session.begin("Remove effect");
            app.session.project.remove_fx(target, id);
        }
        Some(Action::Move(id, to)) => {
            app.session.begin("Reorder effects");
            app.session.project.move_fx(target, id, to);
        }
        None => {}
    }
    ui.add_space(6.0);
    add_button(app, ui, target);
}

fn set_bypass(app: &mut App, target: Option<TrackId>, id: FxId, bypass: bool) {
    app.session.begin("Bypass effect");
    if let Some(slot) = app.session.project.fx_chain_mut(target).and_then(|c| c.iter_mut().find(|f| f.id == id)) {
        slot.bypass = bypass;
    }
}

/// Adds one of Wren's effects or a plugin. Returns whether one was added.
fn add_button(app: &mut App, ui: &mut Ui, target: Option<TrackId>) -> bool {
    let count = |app: &App| app.session.project.fx_chain(target).map_or(0, Vec::len);
    let before = count(app);
    let add = ui.add(Btn::soft("Add effect").icon(Icon::Plus));
    controls::menu_under(&add, |ui| {
        // Instruments are chosen from the track's menu.
        for spec in ld_dsp::EFFECTS.iter().filter(|s| !s.instrument) {
            if ui.button(spec.name).clicked() {
                app.fx_selected = app.session.add_effect(target, spec.kind);
                ui.close();
            }
        }
        ui.separator();
        ui.menu_button("Plugins", |ui| plugin_menu(app, ui, target));
    });
    count(app) > before
}

/// The effects of a track or the master, for the sidebar: each with its
/// switch, and a click opens it. The instrument has a place of its own there.
pub(super) fn list(app: &mut App, ui: &mut Ui, target: Option<TrackId>) {
    let chain: Vec<(FxId, String, bool)> = app
        .session
        .project
        .fx_chain(target)
        .map(|c| c.iter().filter(|f| !f.instrument).map(|f| (f.id, display_name(&app.plugins, f), f.bypass)).collect())
        .unwrap_or_default();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (id, name, bypass) in &chain {
            let open = app.fx_window == Some(target) && app.fx_selected == Some(*id);
            let (switched, clicked) = slot_row(ui, *id, name, !bypass, open, false);
            if switched {
                set_bypass(app, target, *id, !bypass);
            }
            if clicked {
                app.fx_window = Some(target);
                app.fx_selected = Some(*id);
            }
        }
    });
    if add_button(app, ui, target) {
        app.fx_window = Some(target);
    }
}

/// The name of an instrument on a row that opens it. True when clicked.
pub(super) fn name_row(ui: &mut Ui, id: FxId, name: &str) -> bool {
    let t = theme::c();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
    let hover = theme::fade(ui.ctx(), response.id.with("hover"), response.hovered());
    ui.painter().rect_filled(rect, CornerRadius::same(13), theme::mix(t.raised, t.raised_hover, hover));
    let inner = rect.shrink2(Vec2::new(14.0, 0.0));
    let mut words = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)).id_salt(("fx-open", id)));
    words.add(egui::Label::new(RichText::new(name).font(theme::medium(13.0))).truncate().selectable(false));
    Icon::Right.paint(ui.painter(), Pos2::new(inner.right() - 2.0, rect.center().y), 16.0, t.dim);
    theme::focus(ui, &response, rect, 13, name);
    response.on_hover_text("Open its settings").clicked()
}

/// What the chain list calls a slot.
pub(super) fn display_name(plugins: &PluginHost, slot: &FxSlot) -> String {
    if let Some(spec) = ld_dsp::find(&slot.kind) {
        return spec.name.to_string();
    }
    if !Project::is_plugin_kind(&slot.kind) {
        return format!("{} (unavailable)", slot.kind);
    }
    let name = plugin_name(plugins, slot);
    match plugins.status(slot) {
        PluginStatus::Failed(_) => format!("{name} (not loaded)"),
        PluginStatus::Stopped(_) => format!("{name} (stopped)"),
        _ => name,
    }
}

pub(super) fn plugin_name(plugins: &PluginHost, slot: &FxSlot) -> String {
    slot.name
        .clone()
        .or_else(|| plugins.catalog().find(&slot.kind).map(|p| p.name.clone()))
        .unwrap_or_else(|| slot.kind.clone())
}

/// The installed plugins, under their makers' names.
fn plugin_menu(app: &mut App, ui: &mut Ui, target: Option<TrackId>) {
    ui.set_min_width(240.0);
    let scanning = app.plugins.scan_progress().map(|(done, total, _)| (done, total));
    if let Some((done, total)) = scanning {
        controls::menu_words(ui, RichText::new(format!("Scanning {}/{total}...", (done + 1).min(total))).color(theme::c().violet_text));
    }
    let found: Vec<(String, String, String)> = app
        .plugins
        .catalog()
        .effects()
        .into_iter()
        .map(|p| (p.kind.clone(), p.name.clone(), p.vendor.clone()))
        .collect();
    if found.is_empty() && scanning.is_none() {
        controls::menu_note(ui, "No VST3 or CLAP effects found.");
    }
    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
        let mut maker = None;
        for (kind, name, vendor) in &found {
            if maker != Some(vendor) {
                maker = Some(vendor);
                let shown = if vendor.is_empty() { "Unknown maker" } else { vendor };
                controls::menu_words(ui, RichText::new(shown).size(11.0).color(theme::c().dim));
            }
            // A plugin installed in both formats says which is which.
            let twin = found.iter().any(|(k, n, v)| k != kind && n == name && v == vendor);
            let label = if twin { format!("{name}  ({})", ld_vst::format_name(kind)) } else { name.clone() };
            if ui.button(label).clicked() {
                app.add_plugin(target, kind, name);
                ui.close();
            }
        }
    });
    ui.separator();
    if ui.add_enabled(scanning.is_none(), egui::Button::new("Scan plugins again")).clicked() {
        app.rescan_plugins();
        ui.close();
    }
}

/// A thin line between two groups of a plugin's side of the window.
pub(super) fn group(ui: &mut Ui) {
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);
}

/// The right side of the window for a plugin: its state and the way into its
/// own window, where its settings are.
fn plugin_panel(app: &mut App, ui: &mut Ui, id: FxId) {
    let Some(slot) = app.session.project.fx_slot(id).cloned() else { return };
    ui.heading(plugin_name(&app.plugins, &slot));
    if let Some(entry) = app.plugins.catalog().find(&slot.kind) {
        let maker = format!("{}  {}  {}", entry.vendor, entry.version, ld_vst::format_name(&slot.kind));
        ui.label(RichText::new(maker.trim()).color(theme::c().dim));
    }
    ui.add_space(8.0);
    let (mut open, mut close, mut restart) = (false, false, false);
    match app.plugins.status(&slot) {
        PluginStatus::Running { latency, has_window, window_open, warning } => {
            if has_window {
                ui.horizontal(|ui| {
                    let label = if window_open { "Show plugin window" } else { "Open plugin window" };
                    open = ui.add(Btn::main(label)).clicked();
                    if window_open {
                        close = ui.add(Btn::quiet("Close it")).clicked();
                    }
                });
            } else {
                ui.label("This plugin has no window of its own, so Wren cannot change its settings yet.");
            }
            if latency > 0 {
                let ms = latency as f64 / f64::from(app.audio.rate()) * 1000.0;
                ui.label(format!("It delays audio by {ms:.1} ms. The other tracks are held back to match."));
            }
            if let Some(warning) = warning {
                ui.label(RichText::new(warning).color(theme::c().warn));
            }
        }
        PluginStatus::Waiting if app.audio.controller.is_none() => {
            ui.label("Plugins load when an audio device is open.");
        }
        PluginStatus::Waiting => {
            ui.label("Loading...");
        }
        PluginStatus::Failed(reason) => {
            ui.label(RichText::new(format!("Could not be loaded. {reason}")).color(theme::c().warn));
            ui.label("Audio passes through it, and its settings stay in the project.");
            restart = ui.add(Btn::soft("Try again")).clicked();
        }
        PluginStatus::Stopped(reason) => {
            ui.label(RichText::new(format!("{reason} Its sound is off.")).color(theme::c().warn));
            ui.label("Restart loads it again with the settings it had.");
            restart = ui.add(Btn::main("Restart")).clicked();
        }
    }
    group(ui);
    match app.plugins.has_sidechain_input(id) {
        Some(false) if slot.sidechain.is_none() => {
            ui.label(RichText::new("It has no sidechain input.").color(theme::c().dim));
        }
        _ => {
            let owner = app.session.project.fx_owner(id).flatten();
            sidechain(app, ui, owner, id, 0.0);
            if app.plugins.has_sidechain_input(id) == Some(false) {
                ui.label(RichText::new("It has no sidechain input, so the key is not heard.").color(theme::c().warn));
            }
        }
    }
    super::plugin_lanes::section(app, ui, id);
    if app.plugins.can_run_outside() {
        group(ui);
        let was_inside = app.plugins.runs_inside(&slot.kind);
        let mut inside = was_inside;
        controls::check(ui, &mut inside, "Run inside Wren").on_hover_text(
            "Plugins run in their own process, so a crash cannot close Wren. \
             Switch this on for one that misbehaves there. It applies to every copy of this plugin.",
        );
        if inside != was_inside {
            app.set_plugin_inside(&slot.kind, inside);
        }
    }
    if open {
        // Opened later in this frame, while this window is still the active one.
        app.window_wanted = Some(id);
    }
    if close {
        app.plugins.close_window(id, &mut app.session.project);
    }
    if restart {
        app.plugin_failures_told.remove(&id);
        app.plugins.restart(id);
    }
}

fn parameters(app: &mut App, ui: &mut Ui, target: Option<TrackId>) {
    ui.set_min_width(370.0);
    let selected_plugin = app
        .fx_selected
        .filter(|&id| app.session.project.fx_slot(id).is_some_and(|f| Project::is_plugin_kind(&f.kind)));
    if let Some(id) = selected_plugin {
        plugin_panel(app, ui, id);
        return;
    }
    // Which settings follow automation, with their value at the playhead, and
    // which have their lane shown.
    let now = app.position();
    let lanes: Vec<(String, Option<f32>, bool)> = app
        .fx_selected
        .and_then(|id| app.session.project.fx_slot(id).map(|s| (id, s)))
        .and_then(|(id, slot)| Some((id, ld_dsp::find(&slot.kind)?)))
        .map(|(id, spec)| {
            spec.params
                .iter()
                .map(|p| {
                    let key = (target, AutoTarget::Param { fx: id, param: p.id.to_string() });
                    let project = &app.session.project;
                    let automated = project.envelope(key.0, &key.1).map(|e| p.denormalize(e.value_at(now)));
                    let shown = automation::is_shown(&app.view.auto_shown, &app.view.auto_hidden, project, &key);
                    (p.id.to_string(), automated, shown)
                })
                .collect()
        })
        .unwrap_or_default();
    // While writing automation, a setting moved goes into its lane.
    let writing = auto_write::writing(app);
    let mut written: Vec<(String, f32)> = Vec::new();
    let files = app
        .fx_selected
        .filter(|&id| app.session.project.fx_slot(id).is_some_and(|s| s.kind == SAMPLER))
        .map(|id| sampler::gather(app, id));
    let mut files_asked = None;
    let project_sounds = app.session.project.sounds.clone();
    let mut sound_asked = None;
    let mut toggle = None;
    let Some(slot) = app
        .session
        .project
        .fx_chain_mut(target)
        .and_then(|c| c.iter_mut().find(|f| Some(f.id) == app.fx_selected))
    else {
        ui.label(egui::RichText::new("Add an effect to edit it here.").color(theme::c().dim));
        return;
    };
    let Some(spec) = ld_dsp::find(&slot.kind) else {
        ui.label(format!(
            "This build does not include the effect \"{}\". It stays in the project and audio passes through it.",
            slot.kind
        ));
        return;
    };
    ui.heading(spec.name);
    ui.add_space(4.0);
    // How wide the names of the settings are.
    let name_font = egui::TextStyle::Body.resolve(ui.style());
    let width = |name: &str| ui.painter().layout_no_wrap(name.to_string(), name_font.clone(), theme::c().dim).size().x;
    let column = spec.params.iter().map(|p| width(p.name)).fold(0.0, f32::max);
    let values = spec.resolve_params(&slot.params);
    // Ready-made sounds and the user's own: picking one sets every setting
    // but how it is played; changing any after makes it a new one.
    if !ld_dsp::sounds(&slot.kind).is_empty() {
        sound_asked = sounds::rows(ui, slot.id, spec, &values, &app.settings.my_sounds, &project_sounds, column, COLUMN_GAP);
        ui.add_space(8.0);
    }
    if let Some(files) = &files {
        files_asked = sampler::section(ui, slot.id, files, column, COLUMN_GAP);
    }
    let values = spec.resolve_params(&slot.params);
    egui::Grid::new(("fx-params", slot.id)).num_columns(3).spacing([COLUMN_GAP, 8.0]).show(ui, |ui| {
        for (param, current) in spec.params.iter().zip(values) {
            // A sampler's root is set with each of its files.
            if slot.kind == SAMPLER && param.id == "root" {
                continue;
            }
            if spec.instrument && ld_dsp::PLAYING.first() == Some(&param.id) {
                sounds::playing_heading(ui);
            }
            let (automated, shown) = lanes.iter().find(|l| l.0 == param.id).map_or((None, false), |l| (l.1, l.2));
            controls::name(ui, param.name);
            // An automated setting follows its lane instead of the slider,
            // which shows where the lane is at the playhead.
            let edited = ui.add_enabled_ui(automated.is_none() || writing, |ui| control(ui, param, automated.unwrap_or(current)));
            edited.response.on_disabled_hover_text("This setting follows its automation lane under the track.");
            match edited.inner {
                Some(value) if writing => written.push((param.id.to_string(), param.normalize(value))),
                Some(value) => {
                    slot.params.insert(param.id.to_string(), value);
                }
                None => {}
            }
            let hint = if shown { "Hide the automation lane" } else { "Show the automation lane, to change this setting over time" };
            if controls::chip(ui, automated.is_some() || shown, "A", hint) {
                toggle = Some(AutoTarget::Param { fx: slot.id, param: param.id.to_string() });
            }
            ui.end_row();
        }
    });
    ui.add_space(8.0);
    if ui.add(Btn::soft("Reset to defaults")).clicked() {
        slot.params = sounds::reset(spec, &slot.params);
    }
    let id = slot.id;
    for (param, height) in written {
        auto_write::touch(app, target, &AutoTarget::Param { fx: id, param }, height);
    }
    if spec.keyed {
        ui.add_space(8.0);
        sidechain(app, ui, target, id, column);
    }
    if let Some(lane) = toggle {
        automation::toggle(app, target, &lane);
    }
    if let Some(asked) = sound_asked {
        sounds::apply(app, id, asked);
    }
    if let Some(asked) = files_asked {
        sampler::apply(app, id, asked);
    }
}

/// Between the name of a setting and its control.
const COLUMN_GAP: f32 = 14.0;

const SAMPLER: &str = "sampler";

/// Picks the track whose sound drives an effect. `owner` is the track the
/// effect is on, `None` for the master. `column` is how wide the names of the
/// settings above are.
fn sidechain(app: &mut App, ui: &mut Ui, owner: Option<TrackId>, id: FxId, column: f32) {
    let project = &app.session.project;
    let Some(current) = project.fx_slot(id).map(|s| s.sidechain) else { return };
    let allowed = |t: TrackId| current == Some(t) || owner.is_none_or(|owner| project.can_route(t, owner));
    let choices: Vec<(TrackId, String)> = project
        .tracks
        .iter()
        .filter(|t| Some(t.id) != owner && allowed(t.id))
        .map(|t| (t.id, t.name.clone()))
        .collect();
    let shown = current.and_then(|t| project.track(t)).map_or_else(|| "None".to_string(), |t| t.name.clone());
    let mut chosen = None;
    ui.horizontal(|ui| {
        // Its list stands in line with the settings above it.
        let named = ui.scope(|ui| controls::name(ui, "Sidechain")).response.rect.width();
        ui.add_space((column - named).max(0.0) + COLUMN_GAP - ui.spacing().item_spacing.x);
        controls::combo(("sidechain", id)).selected_text(shown).width(180.0).show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), "None").clicked() {
                chosen = Some(None);
            }
            for (track, name) in &choices {
                if ui.selectable_label(current == Some(*track), name).clicked() {
                    chosen = Some(Some(*track));
                }
            }
        });
    });
    let key = app.session.project.fx_slot(id).map(|s| s.key).unwrap_or_default();
    let mut from = None;
    let mut lined_up = key.lined_up;
    if current.is_some() {
        ui.horizontal(|ui| {
            let named = ui.scope(|ui| controls::name(ui, "Taken")).response.rect.width();
            ui.add_space((column - named).max(0.0) + COLUMN_GAP - ui.spacing().item_spacing.x);
            controls::combo(("key from", id)).selected_text(key.from.name()).width(180.0).show_ui(ui, |ui| {
                for choice in KeyFrom::ALL {
                    if ui.selectable_label(key.from == choice, choice.name()).clicked() {
                        from = Some(choice);
                    }
                }
            });
        });
        let hint = match key.from {
            KeyFrom::BeforeEffects => "As its items and input sound, before its effects. Mute does not silence it.",
            KeyFrom::AfterEffects => "After that track's effects and before its fader, so it works while muted.",
            KeyFrom::AfterFader => "After its fader and pan: mute and solo silence it.",
        };
        ui.label(RichText::new(hint).color(theme::c().dim));
        let switch = controls::check(ui, &mut lined_up, "Line up with this track's sound")
            .on_hover_text("If the key goes through more plugin delay, this track waits for it, so that it reacts on time.");
        if !switch.changed() {
            lined_up = key.lined_up;
        }
    } else {
        ui.label(RichText::new("The track whose sound drives it.").color(theme::c().dim));
    }
    if let Some(from) = from.filter(|&f| f != key.from) {
        app.session.begin("Change sidechain");
        app.session.project.set_key_from(id, from);
    }
    if lined_up != key.lined_up {
        app.session.begin("Change sidechain");
        if let Some(slot) = app.session.project.fx_slot_mut(id) {
            slot.key.lined_up = lined_up;
        }
    }
    if let Some(source) = chosen.filter(|&c| c != current) {
        // A plugin's sidechain is switched by a new instance; undo should
        // bring back the settings it has now.
        app.capture_plugins();
        app.session.begin("Change sidechain");
        app.session.project.set_fx_sidechain(id, source);
    }
}

/// Draws the control for one parameter and returns a new value if it changed.
fn control(ui: &mut Ui, param: &ParamSpec, current: f32) -> Option<f32> {
    let mut value = current;
    match param.scale {
        Scale::Toggle => {
            let mut on = current >= 0.5;
            if controls::switch(ui, on, param.name).clicked() {
                on = !on;
                value = if on { 1.0 } else { 0.0 };
            }
        }
        Scale::Choice(options) => {
            let selected = (current.round() as usize).min(options.len() - 1);
            controls::combo(param.id)
                .selected_text(options[selected])
                .width(180.0)
                .show_ui(ui, |ui| {
                    for (index, option) in options.iter().enumerate() {
                        if ui.selectable_label(index == selected, *option).clicked() {
                            value = index as f32;
                        }
                    }
                });
        }
        Scale::Linear | Scale::Logarithmic => {
            let decimals = if param.max - param.min >= 100.0 { 0 } else { 2 };
            let suffix = if param.unit.is_empty() { String::new() } else { format!(" {}", param.unit) };
            ui.horizontal(|ui| {
                let log = param.scale == Scale::Logarithmic;
                controls::slider(ui, &mut value, param.min..=param.max, log, 170.0, theme::c().violet, param.name);
                ui.add_space(4.0);
                let speed = (param.max - param.min) / 400.0;
                let figure = egui::DragValue::new(&mut value).range(param.min..=param.max).speed(speed);
                ui.add_sized([92.0, 28.0], figure.fixed_decimals(decimals).suffix(suffix));
            });
        }
    }
    (value != current).then(|| param.clamp(value))
}
