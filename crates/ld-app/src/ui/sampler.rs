//! The files a sampler plays, at the top of its window: each with the keys and
//! velocities that play it, its root, and a loop. See `crate::sampler_files`.

use super::controls::{self, Btn};
use super::{App, theme};
use eframe::egui::{self, Align, Layout, RichText, Ui};
use ld_core::{FxId, SampleZone, note_name};
use ld_media::IMPORT_EXTENSIONS;

/// A sampler's file as the window shows it.
pub(super) struct File {
    name: String,
    /// Its length, or that it is lost or still being read.
    note: String,
    seconds: f64,
}

/// What the window shows of a sampler's files, gathered before it is drawn.
pub(super) struct Files {
    zones: Vec<SampleZone>,
    files: Vec<File>,
}

pub(super) enum Asked {
    /// Choose its one file, or another in its place.
    Choose,
    /// Add a file beside those it plays.
    Add,
    /// Play these files on these keys.
    Set(Vec<SampleZone>),
}

pub(super) fn gather(app: &App, fx: FxId) -> Files {
    let zones = app.session.sampler_files(fx);
    let files = zones
        .iter()
        .map(|zone| {
            let media = app.session.project.media(zone.media);
            let name = media
                .and_then(|m| m.path.file_name())
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let seconds = media.map_or(0.0, |m| m.duration);
            let note = match media {
                Some(m) if app.failed.contains_key(&m.path) || !m.path.is_file() => "not found".to_string(),
                Some(m) if app.loading.contains(&m.path) => "reading...".to_string(),
                _ => format!("{seconds:.1} s"),
            };
            File { name, note, seconds }
        })
        .collect();
    Files { zones, files }
}

/// The files, each in a box of its own, and the buttons to choose and add
/// them. `column` is how wide the names of the settings below are.
pub(super) fn section(ui: &mut Ui, fx: FxId, shown: &Files, column: f32, gap: f32) -> Option<Asked> {
    let mut asked = None;
    let indent = column + gap;
    if shown.zones.is_empty() {
        ui.horizontal(|ui| {
            let name = ui.scope(|ui| controls::name(ui, "Sound file")).response.rect.width();
            ui.add_space((column - name).max(0.0) + gap - ui.spacing().item_spacing.x);
            ui.label(RichText::new("None yet").color(theme::c().dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let choose = ui.add(Btn::soft("Choose...").height(30.0));
                if choose.on_hover_text("A sound up to a minute long. Wren copies it into the project folder.").clicked() {
                    asked = Some(Asked::Choose);
                }
            });
        });
        ui.add_space(6.0);
        return asked;
    }
    let mut zones = shown.zones.clone();
    let one = zones.len() == 1;
    let mut removed = None;
    controls::name(ui, if one { "Sound file" } else { "Sound files" });
    ui.add_space(4.0);
    for (i, (zone, file)) in zones.iter_mut().zip(&shown.files).enumerate() {
        egui::Frame::new()
            .fill(theme::c().well)
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if one {
                            if ui.add(Btn::quiet("Change...")).on_hover_text("Play another file in its place.").clicked() {
                                asked = Some(Asked::Choose);
                            }
                        } else if ui.add(Btn::quiet("Remove file")).clicked() {
                            removed = Some(i);
                        }
                        ui.label(RichText::new(&file.note).color(theme::c().dim));
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(controls::strong(&file.name)).truncate());
                        });
                    });
                });
                zone_settings(ui, (fx, i), zone, file.seconds, indent - 12.0);
            });
        ui.add_space(6.0);
    }
    ui.horizontal(|ui| {
        let add = ui.add(Btn::soft("Add file...")).on_hover_text(
            "Another sound beside these. Give each the keys and how hard they are played that play it, \
             for key zones and velocity layers.",
        );
        if add.clicked() {
            asked = Some(Asked::Add);
        }
    });
    ui.label(
        RichText::new("Each file plays at its own pitch on its root. Turn off Follow keys for drums.")
            .color(theme::c().dim)
            .small(),
    );
    ui.add_space(6.0);
    if let Some(i) = removed {
        zones.remove(i);
    }
    if asked.is_none() && zones != shown.zones {
        asked = Some(Asked::Set(zones));
    }
    asked
}

/// A file's keys, root, velocities and loop, with names `column` wide.
fn zone_settings(ui: &mut Ui, id: (FxId, usize), zone: &mut SampleZone, seconds: f64, column: f32) {
    egui::Grid::new(("sampler-file", id)).num_columns(2).spacing([14.0, 6.0]).min_col_width(column.max(60.0) - 14.0).show(ui, |ui| {
        controls::name(ui, "Keys");
        ui.horizontal(|ui| {
            range(ui, &mut zone.keys, note_drag);
            ui.add_space(8.0);
            controls::name(ui, "Root");
            ui.add_sized(FIELD, note_drag(&mut zone.root));
        });
        ui.end_row();
        controls::name(ui, "Velocity");
        ui.horizontal(|ui| range(ui, &mut zone.velocities, |v| egui::DragValue::new(v).range(1..=127).speed(0.3)));
        ui.end_row();
        let mut on = zone.looped.is_some();
        if controls::check(ui, &mut on, "Loop").on_hover_text("Go round this part of the file while the note sounds.").changed() {
            zone.looped = on.then_some([0.0, seconds]);
        }
        ui.horizontal(|ui| {
            if let Some([from, to]) = &mut zone.looped {
                let end = seconds.max(0.01);
                ui.add_sized(SECONDS, egui::DragValue::new(from).range(0.0..=end).speed(0.005).max_decimals(3).suffix(" s"));
                controls::name(ui, "to");
                ui.add_sized(SECONDS, egui::DragValue::new(to).range(0.0..=end).speed(0.005).max_decimals(3).suffix(" s"));
                if *to <= *from {
                    *to = (*from + 0.01).min(end);
                    *from = from.min(*to - 0.001).max(0.0);
                }
            }
        });
        ui.end_row();
    });
}

/// The size of a key's or velocity's box, and of a time's.
const FIELD: [f32; 2] = [58.0, 26.0];
const SECONDS: [f32; 2] = [80.0, 26.0];

/// A lowest and highest value, kept in order.
fn range(ui: &mut Ui, values: &mut (u8, u8), drag: impl Fn(&mut u8) -> egui::DragValue<'_>) {
    ui.add_sized(FIELD, drag(&mut values.0));
    controls::name(ui, "to");
    ui.add_sized(FIELD, drag(&mut values.1));
    if values.1 < values.0 {
        *values = (values.1, values.0);
    }
}

/// A key, shown and typed by name, such as C4.
fn note_drag(key: &mut u8) -> egui::DragValue<'_> {
    egui::DragValue::new(key)
        .range(0..=127)
        .speed(0.2)
        .custom_formatter(|n, _| note_name(n.round().clamp(0.0, 127.0) as u8))
        .custom_parser(parse_note)
}

/// A key from its name, such as C4, F#2 or Bb-1, or from its number.
fn parse_note(text: &str) -> Option<f64> {
    let text = text.trim();
    if let Ok(number) = text.parse::<u8>() {
        return (number <= 127).then_some(f64::from(number));
    }
    let mut chars = text.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    let base = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: String = chars.collect();
    let (shift, octave) = match rest.chars().next() {
        Some('#') => (1, &rest[1..]),
        Some('b') => (-1, &rest[1..]),
        _ => (0, rest.as_str()),
    };
    let octave: i32 = octave.parse().ok()?;
    let key = (octave + 1) * 12 + base + shift;
    (0..=127).contains(&key).then_some(f64::from(key))
}

/// Does what was asked for the sampler `fx`.
pub(super) fn apply(app: &mut App, fx: FxId, asked: Asked) {
    match asked {
        Asked::Choose | Asked::Add => {
            let picked = rfd::FileDialog::new().add_filter("Audio files", IMPORT_EXTENSIONS).pick_file();
            if let Some(path) = picked {
                app.choose_sample(fx, path, matches!(asked, Asked::Add));
            }
        }
        // A change made in the window, kept as one step when the pointer is up.
        Asked::Set(zones) => app.session.set_sampler_files(fx, zones),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys_are_typed_by_name_or_number() {
        assert_eq!(super::parse_note("C4"), Some(60.0));
        assert_eq!(super::parse_note("f#2"), Some(42.0));
        assert_eq!(super::parse_note("Bb-1"), Some(10.0));
        assert_eq!(super::parse_note("G9"), Some(127.0));
        assert_eq!(super::parse_note("100"), Some(100.0));
        assert_eq!(super::parse_note("A9"), None);
        assert_eq!(super::parse_note("H2"), None);
    }
}
