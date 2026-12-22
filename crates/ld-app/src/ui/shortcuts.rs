//! The keyboard shortcuts: what they are to begin with, what the user changed
//! them to, and the window for changing them. The defaults follow REAPER's
//! where it has one.

use super::controls::{self, Btn};
use super::{App, dialogs, theme};
use eframe::egui::{self, Event, Id, Key, Modifiers, RichText};
use std::collections::BTreeMap;

/// Where a shortcut works. Two actions may share a key only if they never work
/// in the same place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Everywhere,
    Arrange,
    Practice,
}

impl Scope {
    fn overlaps(self, other: Scope) -> bool {
        self == other || self == Scope::Everywhere || other == Scope::Everywhere
    }

    fn heading(self) -> &'static str {
        match self {
            Scope::Everywhere => "On both screens",
            Scope::Arrange => "Arrange",
            Scope::Practice => "Practice",
        }
    }
}

/// Something a key can be given to. The order is that of [`ACTIONS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    NewProject,
    Open,
    Save,
    SaveAs,
    Render,
    Undo,
    Redo,
    Record,
    RecordIdea,
    NewTrack,
    Duplicate,
    Mixer,
    SwitchScreen,
    PlayStop,
    Pause,
    Loop,
    GoToStart,
    GoToEnd,
    Split,
    Delete,
    SelectAll,
    Marker,
    Import,
    Properties,
    ZoomIn,
    ZoomOut,
    Click,
    TempoUp,
    TempoDown,
    Tap,
    SongPlay,
}

pub(super) struct Info {
    pub action: Action,
    /// Its name in the settings file, which must never change.
    id: &'static str,
    pub label: &'static str,
    pub scope: Scope,
    defaults: &'static [&'static str],
}

const fn info(
    action: Action,
    id: &'static str,
    label: &'static str,
    scope: Scope,
    defaults: &'static [&'static str],
) -> Info {
    Info { action, id, label, scope, defaults }
}

use Scope::{Arrange, Everywhere, Practice};

pub(super) const ACTIONS: &[Info] = &[
    info(Action::NewProject, "new", "New project", Everywhere, &["Ctrl+N"]),
    info(Action::Open, "open", "Open project", Everywhere, &["Ctrl+O"]),
    info(Action::Save, "save", "Save", Everywhere, &["Ctrl+S"]),
    info(Action::SaveAs, "save-as", "Save as", Everywhere, &["Ctrl+Shift+S"]),
    info(Action::Render, "render", "Render to file", Everywhere, &["Ctrl+Alt+R"]),
    info(Action::Undo, "undo", "Undo", Everywhere, &["Ctrl+Z"]),
    info(Action::Redo, "redo", "Redo", Everywhere, &["Ctrl+Y", "Ctrl+Shift+Z"]),
    info(Action::Record, "record", "Record armed tracks", Everywhere, &["Ctrl+R"]),
    info(Action::RecordIdea, "record-idea", "Record an idea: arm a track and record at once", Everywhere, &["Ctrl+Shift+R"]),
    info(Action::NewTrack, "new-track", "New track", Everywhere, &["Ctrl+T"]),
    info(Action::Duplicate, "duplicate", "Duplicate selected items", Everywhere, &["Ctrl+D"]),
    info(Action::Mixer, "mixer", "Show or hide the mixer", Everywhere, &["Ctrl+M"]),
    info(Action::SwitchScreen, "switch-screen", "Switch between Arrange and Practice", Everywhere, &["Ctrl+P"]),
    info(Action::PlayStop, "play", "Play / stop", Arrange, &["Space"]),
    info(Action::Pause, "pause", "Pause", Arrange, &["Enter"]),
    info(Action::Loop, "loop", "Loop playback on or off", Arrange, &["R"]),
    info(Action::GoToStart, "go-to-start", "Go to start", Arrange, &["Home", "W"]),
    info(Action::GoToEnd, "go-to-end", "Go to end", Arrange, &["End"]),
    info(Action::Split, "split", "Split items at the edit cursor", Arrange, &["S"]),
    info(Action::Delete, "delete", "Delete selected items", Arrange, &["Delete", "Backspace"]),
    info(Action::SelectAll, "select-all", "Select all items", Arrange, &["Ctrl+A"]),
    info(Action::Marker, "marker", "Add marker", Arrange, &["M"]),
    info(Action::Import, "import", "Insert audio files", Arrange, &["Insert", "Ctrl+I"]),
    info(Action::Properties, "properties", "Item properties", Arrange, &["F2"]),
    info(Action::ZoomIn, "zoom-in", "Zoom in", Arrange, &["Plus", "Equals"]),
    info(Action::ZoomOut, "zoom-out", "Zoom out", Arrange, &["Minus"]),
    info(Action::Click, "click", "Start or stop the click", Practice, &["Space"]),
    info(Action::TempoUp, "tempo-up", "Tempo up by 1 BPM", Practice, &["Plus", "Equals", "Up"]),
    info(Action::TempoDown, "tempo-down", "Tempo down by 1 BPM", Practice, &["Minus", "Down"]),
    info(Action::Tap, "tap", "Tap the tempo", Practice, &["T"]),
    info(Action::SongPlay, "song-play", "Play or stop the song's loop", Practice, &["Enter"]),
];

impl Action {
    pub(super) fn info(self) -> &'static Info {
        &ACTIONS[self as usize]
    }
}

/// A key with the modifiers held for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Chord {
    ctrl: bool,
    shift: bool,
    alt: bool,
    key: Key,
}

impl Chord {
    /// A key as it was pressed.
    fn pressed(key: Key, modifiers: Modifiers) -> Chord {
        // Shift is how some symbols are typed, so it is not part of them.
        let typed_with_shift = matches!(
            key,
            Key::Plus
                | Key::Colon
                | Key::Pipe
                | Key::Questionmark
                | Key::Exclamationmark
                | Key::OpenCurlyBracket
                | Key::CloseCurlyBracket
        );
        Chord { ctrl: modifiers.command, shift: modifiers.shift && !typed_with_shift, alt: modifiers.alt, key }
    }

    /// Reads the form written to the settings file, such as `Ctrl+Shift+S`.
    fn parse(text: &str) -> Option<Chord> {
        let mut parts: Vec<&str> = text.split('+').collect();
        let key = Key::from_name(parts.pop()?)?;
        let mut chord = Chord { ctrl: false, shift: false, alt: false, key };
        for part in parts {
            match part {
                "Ctrl" => chord.ctrl = true,
                "Shift" => chord.shift = true,
                "Alt" => chord.alt = true,
                _ => return None,
            }
        }
        Some(chord)
    }

    fn with_modifiers(self, key: &str) -> String {
        let mut text = String::new();
        for (held, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if held {
                text.push_str(name);
            }
        }
        text + key
    }

    fn stored(self) -> String {
        self.with_modifiers(self.key.name())
    }

    /// As shown to a person.
    pub(super) fn text(self) -> String {
        self.with_modifiers(match self.key {
            Key::Plus => "+",
            Key::Minus => "-",
            Key::Equals => "=",
            Key::Delete => "Del",
            Key::Escape => "Esc",
            other => other.symbol_or_name(),
        })
    }

    fn modifiers(self) -> Modifiers {
        let mut modifiers = Modifiers::NONE;
        modifiers.command = self.ctrl;
        modifiers.shift = self.shift;
        modifiers.alt = self.alt;
        modifiers
    }

    fn modifier_count(self) -> u8 {
        u8::from(self.ctrl) + u8::from(self.shift) + u8::from(self.alt)
    }

    /// Why this combination cannot be given to an action, if it cannot.
    fn reserved(self) -> Option<&'static str> {
        const CLIPBOARD: &str = "is kept for copy, cut and paste";
        match self.key {
            Key::Escape => Some("is kept for closing windows and clearing the selection"),
            Key::Tab => Some("is kept for moving between controls"),
            Key::Copy | Key::Cut | Key::Paste => Some(CLIPBOARD),
            Key::C | Key::X | Key::V if self.ctrl && !self.shift && !self.alt => Some(CLIPBOARD),
            Key::Insert if self.ctrl || self.shift => Some(CLIPBOARD),
            Key::Delete if self.shift => Some(CLIPBOARD),
            Key::Plus | Key::Equals | Key::Minus | Key::Num0 if self.ctrl => {
                Some("changes the size of the whole interface")
            }
            Key::F4 if self.alt => Some("closes the window"),
            _ => None,
        }
    }
}

/// Keys that only modify others, which egui also reports on their own.
fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

/// Which keys each action has now.
pub(super) struct Keymap(Vec<Vec<Chord>>);

fn defaults(info: &Info) -> Vec<Chord> {
    info.defaults.iter().filter_map(|text| Chord::parse(text)).collect()
}

impl Keymap {
    /// The defaults, with the user's changes from the settings file.
    pub(super) fn new(changes: &BTreeMap<String, Vec<String>>) -> Keymap {
        let chosen: Vec<Option<Vec<Chord>>> = ACTIONS
            .iter()
            .map(|info| {
                let texts = changes.get(info.id)?;
                Some(texts.iter().filter_map(|t| Chord::parse(t)).filter(|c| c.reserved().is_none()).collect())
            })
            .collect();
        let mut map = Keymap(
            ACTIONS.iter().zip(&chosen).map(|(info, c)| c.clone().unwrap_or_else(|| defaults(info))).collect(),
        );
        // A key the user chose beats a default, such as one that a later
        // version gives to a new action.
        for (info, chords) in ACTIONS.iter().zip(&chosen) {
            for &chord in chords.iter().flatten() {
                for other in ACTIONS {
                    let index = other.action as usize;
                    if other.action != info.action && chosen[index].is_none() && other.scope.overlaps(info.scope) {
                        map.0[index].retain(|&c| c != chord);
                    }
                }
            }
        }
        map
    }

    /// What differs from the defaults, for the settings file.
    pub(super) fn changes(&self) -> BTreeMap<String, Vec<String>> {
        ACTIONS
            .iter()
            .filter(|info| self.differs(info.action))
            .map(|info| (info.id.to_string(), self.0[info.action as usize].iter().map(|c| c.stored()).collect()))
            .collect()
    }

    pub(super) fn differs(&self, action: Action) -> bool {
        self.0[action as usize] != defaults(action.info())
    }

    /// The first key of an action, for a menu. Empty if it has none.
    pub(super) fn text(&self, action: Action) -> String {
        self.0[action as usize].first().map_or_else(String::new, |c| c.text())
    }

    /// Every key of an action.
    pub(super) fn all_text(&self, action: Action) -> String {
        self.0[action as usize].iter().map(|c| c.text()).collect::<Vec<_>>().join(" or ")
    }

    /// "Play or stop (Space)", or just the words if there is no key.
    pub(super) fn hint(&self, words: &str, action: Action) -> String {
        match self.text(action) {
            key if key.is_empty() => words.to_string(),
            key => format!("{words} ({key})"),
        }
    }

    /// Takes `chords` away from every other action that works in the same
    /// place, and says which ones lost a key.
    fn give(&mut self, action: Action, chords: Vec<Chord>) -> Vec<Action> {
        let scope = action.info().scope;
        let mut losers = Vec::new();
        for other in ACTIONS.iter().filter(|o| o.action != action && o.scope.overlaps(scope)) {
            let keys = &mut self.0[other.action as usize];
            let before = keys.len();
            keys.retain(|c| !chords.contains(c));
            if keys.len() != before {
                losers.push(other.action);
            }
        }
        self.0[action as usize] = chords;
        losers
    }

    /// The actions whose keys are pressed, consuming those key presses.
    pub(super) fn take_pressed(&self, ctx: &egui::Context, practising: bool) -> Vec<Action> {
        let here = if practising { Practice } else { Arrange };
        let mut bound: Vec<(Action, Chord)> = ACTIONS
            .iter()
            .filter(|info| info.scope.overlaps(here))
            .flat_map(|info| self.0[info.action as usize].iter().map(move |&c| (info.action, c)))
            .collect();
        // Longer combinations come first: consuming ignores extra Shift and Alt.
        bound.sort_by_key(|(_, chord)| std::cmp::Reverse(chord.modifier_count()));
        ctx.input_mut(|input| {
            let mut pressed = Vec::new();
            for (action, chord) in bound {
                if input.consume_key(chord.modifiers(), chord.key) {
                    pressed.push(action);
                }
            }
            pressed
        })
    }
}

/// The state of the window.
#[derive(Default)]
pub(super) struct Form {
    /// The action waiting for its new key.
    waiting: Option<Action>,
    /// What the last change did, or why it was refused.
    note: String,
}

#[cfg(test)]
impl Form {
    /// As after pressing an action's Change button.
    pub(super) fn waiting_for(action: Action) -> Form {
        Form { waiting: Some(action), note: String::new() }
    }
}

/// What arrives while the window waits for a key.
enum Heard {
    Chord(Chord),
    Cancel,
    Clipboard,
}

/// Takes the first key pressed, and keeps every key from the rest of the
/// window, which would otherwise act on it.
fn listen(ctx: &egui::Context) -> Option<Heard> {
    ctx.input_mut(|input| {
        let heard = input.events.iter().find_map(|event| match event {
            Event::Key { key: Key::Escape, pressed: true, .. } => Some(Heard::Cancel),
            Event::Key { key, pressed: true, repeat: false, modifiers, .. } if !is_modifier(*key) => {
                Some(Heard::Chord(Chord::pressed(*key, *modifiers)))
            }
            Event::Copy | Event::Cut | Event::Paste(_) => Some(Heard::Clipboard),
            _ => None,
        });
        input
            .events
            .retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_) | Event::Copy | Event::Cut | Event::Paste(_)));
        heard
    })
}

/// A table cell of a set width, so that the three tables line up.
fn cell(ui: &mut egui::Ui, width: f32, label: egui::Label) -> egui::Response {
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(egui::vec2(width, 26.0), layout, |ui| {
        ui.set_min_width(width);
        ui.add(label)
    })
    .inner
}

fn names(actions: &[Action]) -> String {
    actions.iter().map(|a| format!("\u{201c}{}\u{201d}", a.info().label)).collect::<Vec<_>>().join(" and ")
}

impl App {
    /// Gives `action` exactly these keys and remembers it.
    fn bind(&mut self, action: Action, chords: Vec<Chord>) -> Vec<Action> {
        let losers = self.keys.give(action, chords);
        self.keep_shortcuts();
        losers
    }

    fn keep_shortcuts(&mut self) {
        self.settings.shortcuts = self.keys.changes();
        // Tests leave the real settings file alone.
        if cfg!(not(test)) {
            if let Err(e) = self.settings.save() {
                self.report_error(format!("Could not save settings: {e}"));
            }
        }
    }

    fn heard(&mut self, form: &mut Form, action: Action, heard: Heard) {
        match heard {
            Heard::Cancel => form.note.clear(),
            Heard::Clipboard => form.note = "Those keys are kept for copy, cut and paste.".into(),
            Heard::Chord(chord) => match chord.reserved() {
                Some(why) => form.note = format!("{} {why}.", chord.text()),
                None => {
                    let losers = self.bind(action, vec![chord]);
                    form.note = if losers.is_empty() {
                        format!("\u{201c}{}\u{201d} is now {}.", action.info().label, chord.text())
                    } else {
                        format!("{} was taken from {}.", chord.text(), names(&losers))
                    };
                }
            },
        }
        form.waiting = None;
    }
}

pub(super) fn show(app: &mut App, ctx: &egui::Context, mut form: Form) -> Option<dialogs::Dialog> {
    if let Some(action) = form.waiting {
        if let Some(heard) = listen(ctx) {
            app.heard(&mut form, action, heard);
        }
    }
    let mut close = false;
    let modal = controls::modal(Id::unique("shortcuts")).show(ctx, |ui| {
        ui.set_width(660.0);
        ui.heading("Keyboard shortcuts");
        ui.label(
            RichText::new("Press Change, then the new keys. Esc cancels. Copy, cut, paste and Esc stay as they are.").color(theme::c().dim),
        );
        ui.add_space(6.0);
        let mut remove = None;
        let mut reset = None;
        // The bar stays in view to show that the list goes on.
        let list = egui::ScrollArea::vertical()
            .max_height(360.0)
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
        list.show(ui, |ui| {
            for scope in [Everywhere, Arrange, Practice] {
                ui.add_space(8.0);
                ui.label(controls::strong(scope.heading()));
                egui::Grid::new(("shortcut-grid", scope.heading())).num_columns(5).spacing([8.0, 6.0]).show(
                    ui,
                    |ui| {
                        for info in ACTIONS.iter().filter(|i| i.scope == scope) {
                            let action = info.action;
                            cell(ui, 220.0, egui::Label::new(info.label).truncate());
                            let keys = app.keys.all_text(action);
                            let shown = if form.waiting == Some(action) {
                                RichText::new("press the new keys...").color(theme::c().violet_text)
                            } else if keys.is_empty() {
                                RichText::new("none").color(theme::c().dim)
                            } else {
                                RichText::new(&keys).font(theme::medium(13.0))
                            };
                            cell(ui, 215.0, egui::Label::new(shown).truncate()).on_hover_text(keys.as_str());
                            if ui.add(Btn::soft("Change").height(26.0)).clicked() {
                                form.waiting = Some(action);
                                form.note.clear();
                            }
                            if ui.add_enabled(!keys.is_empty(), Btn::quiet("Remove").height(26.0)).clicked() {
                                remove = Some(action);
                            }
                            if ui.add_enabled(app.keys.differs(action), Btn::quiet("Reset").height(26.0)).clicked() {
                                reset = Some(action);
                            }
                            ui.end_row();
                        }
                    },
                );
            }
        });
        if let Some(action) = remove {
            app.bind(action, Vec::new());
            form.waiting = None;
            form.note = format!("\u{201c}{}\u{201d} has no key now.", action.info().label);
        }
        if let Some(action) = reset {
            let losers = app.bind(action, defaults(action.info()));
            form.waiting = None;
            form.note = if losers.is_empty() {
                String::new()
            } else {
                format!("Its keys were taken back from {}.", names(&losers))
            };
        }
        ui.add_space(6.0);
        // Always there, so the window does not change height.
        ui.add(egui::Label::new(RichText::new(&form.note).color(theme::c().warn)).truncate()).on_hover_text(&form.note);
        controls::footer(ui, |ui| {
            close = ui.add(Btn::main("Close")).clicked();
            let changed = !app.keys.changes().is_empty();
            if ui.add_enabled(changed, Btn::quiet("Reset all")).clicked() {
                app.keys = Keymap::new(&BTreeMap::new());
                app.keep_shortcuts();
                form.waiting = None;
                form.note = "Every shortcut is back to how it started.".into();
            }
        });
    });
    (!close && !modal.should_close()).then_some(dialogs::Dialog::Shortcuts(form))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(text: &str) -> Chord {
        Chord::parse(text).unwrap()
    }

    fn standard() -> Keymap {
        Keymap::new(&BTreeMap::new())
    }

    #[test]
    fn every_action_is_listed_in_order_with_usable_defaults() {
        for (index, info) in ACTIONS.iter().enumerate() {
            assert_eq!(info.action as usize, index, "{}", info.id);
            assert_eq!(defaults(info).len(), info.defaults.len(), "{}", info.id);
            assert!(defaults(info).iter().all(|c| c.reserved().is_none()), "{}", info.id);
            for other in &ACTIONS[index + 1..] {
                assert_ne!(info.id, other.id);
                if info.scope.overlaps(other.scope) {
                    let shared = defaults(info).iter().any(|c| defaults(other).contains(c));
                    assert!(!shared, "{} and {} share a key", info.id, other.id);
                }
            }
        }
        assert_eq!(ACTIONS.len(), Action::SongPlay as usize + 1);
    }

    #[test]
    fn keys_are_written_and_read_back() {
        for text in ["Space", "Ctrl+Shift+S", "Ctrl+Alt+R", "Up", "F2", "Plus", "Shift+Comma", "9"] {
            assert_eq!(chord(text).stored(), text);
        }
        assert_eq!(chord("Plus").text(), "+");
        assert_eq!(chord("Ctrl+Delete").text(), "Ctrl+Del");
        assert_eq!(Chord::parse("Hyper+S"), None);
        assert_eq!(Chord::parse("Ctrl+"), None);
        assert_eq!(Chord::pressed(Key::Plus, Modifiers::SHIFT).stored(), "Plus");
    }

    #[test]
    fn a_key_belongs_to_one_action_wherever_both_would_work() {
        let mut keys = standard();
        assert_eq!(keys.give(Action::Split, vec![chord("R")]), [Action::Loop]);
        assert_eq!(keys.all_text(Action::Loop), "");
        // Practice never works at the same time as Arrange.
        assert!(keys.give(Action::Tap, vec![chord("R")]).is_empty());
        assert_eq!(keys.text(Action::Split), "R");
        // A shortcut for both screens takes it from each.
        assert_eq!(keys.give(Action::Mixer, vec![chord("R")]), [Action::Split, Action::Tap]);
    }

    #[test]
    fn changes_are_kept_and_only_changes() {
        let mut keys = standard();
        assert!(keys.changes().is_empty());
        keys.give(Action::Split, vec![chord("K")]);
        keys.give(Action::Redo, Vec::new());
        let saved = keys.changes();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved["split"], ["K"]);
        assert!(saved["redo"].is_empty(), "a removed shortcut stays removed");
        let read = Keymap::new(&saved);
        assert_eq!((read.text(Action::Split), read.text(Action::Redo)), ("K".into(), String::new()));
        assert_eq!(read.text(Action::Undo), "Ctrl+Z");
    }

    #[test]
    fn a_settings_file_cannot_break_the_shortcuts() {
        let file = BTreeMap::from([
            // The user's M, which "Add marker" has by default.
            ("split".to_string(), vec!["M".to_string(), "nonsense".to_string(), "Ctrl+C".to_string()]),
            ("from-the-future".to_string(), vec!["Q".to_string()]),
        ]);
        let keys = Keymap::new(&file);
        assert_eq!(keys.all_text(Action::Split), "M");
        assert_eq!(keys.all_text(Action::Marker), "");
    }

    #[test]
    fn reserved_combinations_are_refused() {
        for text in ["Escape", "Tab", "Ctrl+C", "Ctrl+X", "Ctrl+V", "Shift+Insert", "Ctrl+Plus", "Ctrl+0", "Alt+F4"] {
            assert!(chord(text).reserved().is_some(), "{text}");
        }
        for text in ["C", "Ctrl+Shift+C", "Insert", "Delete", "Ctrl+1"] {
            assert!(chord(text).reserved().is_none(), "{text}");
        }
    }
}
