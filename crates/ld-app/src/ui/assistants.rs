//! Options > AI assistants: what an assistant can do here, and the text that
//! connects one. It is pasted by the user: the settings of another program are
//! not Wren's to change.

use super::controls::{self, Btn};
use super::dialogs::Dialog;
use super::theme;
use crate::install;
use eframe::egui::{self, Id, RichText, Sense, Ui, Vec2};
use std::path::{Path, PathBuf};
use std::time::Duration;

const WIDTH: f32 = 540.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Client {
    ClaudeDesktop,
    ClaudeCode,
}

impl Client {
    /// What the user pastes, for the `wren-cli` at `program`.
    fn text(self, program: &Path) -> String {
        let program = program.to_string_lossy();
        match self {
            Client::ClaudeDesktop => {
                // Claude keeps other settings in the same file, so this goes in
                // after its first brace and leaves the rest as it is.
                let whole = serde_json::json!({ "mcpServers": { "wren": { "command": program, "args": ["mcp"] } } });
                let whole = serde_json::to_string_pretty(&whole).unwrap_or_default();
                format!("{},", whole.trim_start_matches('{').trim_end_matches('}').trim_end())
            }
            // For every folder, not only the one the terminal is in.
            Client::ClaudeCode => format!("claude mcp add --scope user wren -- \"{program}\" mcp"),
        }
    }
}

pub(super) struct Form {
    /// The `wren-cli` beside this program, if it is there.
    pub(super) program: Option<PathBuf>,
    copied: Option<Client>,
}

impl Form {
    pub(super) fn new() -> Form {
        let beside = std::env::current_exe().ok().map(|p| p.with_file_name("wren-cli.exe"));
        Form { program: beside.filter(|p| p.is_file()), copied: None }
    }
}

pub(super) fn show(app: &mut super::App, ctx: &egui::Context, mut form: Form) -> Option<Dialog> {
    let mut close = false;
    let modal = controls::modal(Id::unique("assistants")).show(ctx, |ui| {
        ui.set_width(WIDTH);
        ui.heading("AI assistants");
        ui.label(RichText::new("Ask Claude, or another assistant that supports MCP, to work on your projects.").color(theme::c().dim));
        ui.add_space(12.0);
        controls::note(ui, |ui| {
            egui::Grid::new("assistants-grid").num_columns(2).spacing([20.0, 6.0]).show(ui, |ui| {
                for (name, words) in [
                    ("It can", "Set up tracks, notes, effects and songs to practise, and export"),
                    ("It cannot", "Hear, record, use plugins, or delete your files"),
                    ("Open project", "Switch on the option below, or close the project here"),
                    ("It may send", "Names of songs, tracks and folders to its maker, not the sound"),
                ] {
                    controls::name(ui, name);
                    ui.label(words);
                    ui.end_row();
                }
            });
        });
        ui.add_space(6.0);
        ui.label(controls::strong("Open projects"));
        let mut link = app.settings.ai_link;
        let off = "Off until you switch it on. Only your Windows user on this computer can reach it.";
        let changed = controls::check(ui, &mut link, "Let assistants work in the open window").on_hover_text(off).changed();
        if changed {
            app.settings.ai_link = link;
            // Tests leave the real settings file alone.
            if cfg!(not(test)) {
                if let Err(e) = app.settings.save() {
                    app.report_error(format!("Could not save settings: {e}"));
                }
            }
        }
        // Off, the words are in the tooltip, so that the window stays small.
        let words = match (&app.link.error, app.settings.ai_link, app.link.running()) {
            (Some(error), ..) => Some(error.clone()),
            (None, true, true) => Some("On. Each assistant asks first. What it changes shows at the bottom, and Undo takes it back.".to_string()),
            _ => None,
        };
        if let Some(words) = words {
            ui.label(RichText::new(words).color(theme::c().dim));
        }
        ui.add_space(6.0);
        ui.label(controls::strong("Connect it once"));
        ui.add_space(4.0);
        if let Some(program) = &form.program {
            for (client, name, how) in [
                (
                    Client::ClaudeDesktop,
                    "Claude Desktop",
                    "Choose Settings > Developer > Edit Config and paste it right after the first { in the file. If only } \
                     follows, delete the last comma. If \"mcpServers\" is there already, add only the \"wren\" part to it. \
                     Then quit Claude and start it again.",
                ),
                (Client::ClaudeCode, "Claude Code", "Paste it into a terminal and press Enter."),
            ] {
                if row(ui, name, how, form.copied == Some(client)) {
                    ctx.copy_text(client.text(program));
                    form.copied = Some(client);
                }
            }
        } else {
            ui.label(RichText::new("wren-cli.exe is missing from Wren's folder. Install Wren again to connect an assistant.").color(theme::c().red_text));
        }
        ui.add_space(8.0);
        connected(ui);
        controls::footer(ui, |ui| close = ui.add(Btn::main("Done")).clicked());
    });
    (!close && !modal.should_close()).then_some(Dialog::Assistants(form))
}

/// One assistant and how to connect it. Returns whether to copy its text.
fn row(ui: &mut Ui, name: &str, how: &str, copied: bool) -> bool {
    const BUTTON: f32 = 84.0;
    let mut clicked = false;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(WIDTH - BUTTON - 20.0);
            ui.label(name);
            ui.label(RichText::new(how).color(theme::c().dim));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            let button = ui.add(Btn::soft(if copied { "Copied" } else { "Copy" }).min_width(BUTTON));
            clicked = button.on_hover_text(format!("Copies the text for {name}")).clicked();
        });
    });
    ui.add_space(6.0);
    clicked
}

/// Whether one is connected now, followed while the window is open.
fn connected(ui: &mut Ui) {
    let on = install::assistant_connected();
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 18.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.5, if on { theme::c().green } else { theme::c().dim });
        ui.label(if on { "An assistant is connected" } else { "No assistant is connected now" });
    });
    ui.ctx().request_repaint_after(Duration::from_secs(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_to_paste_names_the_program_whatever_its_folder() {
        let program = Path::new(r"D:\My tools\песня\wren-cli.exe");
        let file = r#"{ "preferences": { "a": 1 } }"#.replacen('{', &format!("{{{}", Client::ClaudeDesktop.text(program)), 1);
        let config: serde_json::Value = serde_json::from_str(&file).unwrap();
        assert_eq!(config["preferences"]["a"], 1, "what was in the file stays");
        let wren = &config["mcpServers"]["wren"];
        assert_eq!((wren["command"].as_str(), &wren["args"]), (program.to_str(), &serde_json::json!(["mcp"])));
        assert_eq!(
            Client::ClaudeCode.text(program),
            r#"claude mcp add --scope user wren -- "D:\My tools\песня\wren-cli.exe" mcp"#
        );
    }
}
