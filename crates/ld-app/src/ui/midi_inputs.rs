//! Choosing MIDI inputs: the keyboards in use, in Audio settings, and the one
//! an armed instrument track hears, on its header. A track hears every input
//! in use until one is chosen for it.

use super::{App, controls, theme};
use eframe::egui::{RichText, Ui};
use ld_core::TrackId;

/// Longest input name shown on a track's chip before it is cut short: the
/// header has room for about as much as an audio input's chip.
const CHIP_NAME: usize = 6;

/// The inputs to offer: those in use, then the others that are connected.
fn offered(in_use: &[String], connected: &[String]) -> Vec<String> {
    let mut names = in_use.to_vec();
    names.extend(connected.iter().filter(|n| !in_use.contains(n)).cloned());
    names
}

/// The chip on an armed instrument track that shows and chooses the input it
/// hears.
pub(super) fn track_chip(app: &mut App, ui: &mut Ui, id: TrackId) {
    let in_use = app.settings.midi_inputs();
    let recording = app.recording_from.is_some();
    let Some(track) = app.session.project.track_mut(id) else { return };
    let label = match &track.midi_input {
        None => "MIDI".to_string(),
        Some(name) if name.chars().count() > CHIP_NAME => {
            format!("{}...", name.chars().take(CHIP_NAME - 1).collect::<String>().trim_end())
        }
        Some(name) => name.clone(),
    };
    ui.add_enabled_ui(!recording, |ui| {
        let hint = match &track.midi_input {
            None => "Hears every MIDI input in use. Click to choose one.".to_string(),
            Some(name) => format!("Hears only {name}"),
        };
        let button = controls::chip_response(ui, false, &label, 0.0).on_hover_text(hint);
        controls::menu_under(&button, |ui| {
            if ui.selectable_label(track.midi_input.is_none(), "All inputs").clicked() {
                track.midi_input = None;
                ui.close();
            }
            ui.separator();
            for name in &in_use {
                if ui.selectable_label(track.midi_input.as_ref() == Some(name), name).clicked() {
                    track.midi_input = Some(name.clone());
                    ui.close();
                }
            }
            if in_use.is_empty() {
                ui.label(RichText::new("No MIDI input is in use").color(theme::c().dim));
            }
            if let Some(kept) = track.midi_input.clone().filter(|n| !in_use.contains(n)) {
                let _ = ui.selectable_label(true, format!("{kept} (not in use)")).on_hover_text(
                    "Turn this input on in Options > Audio settings to hear it on this track",
                );
            }
        });
    });
}

/// The inputs in use, one tick box each, for Audio settings. `connected`
/// are the inputs found on this computer.
pub(super) fn settings_rows(ui: &mut Ui, settings: &mut crate::settings::Settings, connected: &[String]) {
    let mut chosen = settings.midi_inputs();
    let names = offered(&chosen, connected);
    ui.vertical(|ui| {
        if names.is_empty() {
            ui.label(RichText::new("None found").color(theme::c().dim));
        }
        for name in &names {
            let mut on = chosen.contains(name);
            let text = if connected.contains(name) { name.clone() } else { format!("{name} (not connected)") };
            if ui.checkbox(&mut on, text).changed() {
                if on {
                    chosen.push(name.clone());
                } else {
                    chosen.retain(|n| n != name);
                }
            }
        }
    })
    .response
    .on_hover_text("Keyboards that play armed tracks with an instrument. Each track can listen to one, or to all.");
    settings.set_midi_inputs(&chosen);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_in_use_come_first_and_each_once() {
        let in_use = ["B".to_string(), "Gone".to_string()];
        let connected = ["A".to_string(), "B".to_string()];
        assert_eq!(offered(&in_use, &connected), ["B", "Gone", "A"]);
    }
}
