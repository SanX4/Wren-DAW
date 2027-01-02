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
}

/// What an action is about, for the headings it is listed under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Project,
    Playing,
    Recording,
    Items,
    Tracks,
    Tempo,
    View,
    Practice,
}

impl Group {
    pub(super) const ALL: [Group; 8] = [
        Group::Project,
        Group::Playing,
        Group::Recording,
        Group::Items,
        Group::Tracks,
        Group::Tempo,
        Group::View,
        Group::Practice,
    ];

    pub(super) fn heading(self) -> &'static str {
        match self {
            Group::Project => "Project",
            Group::Playing => "Playing",
            Group::Recording => "Recording",
            Group::Items => "Items",
            Group::Tracks => "Tracks",
            Group::Tempo => "Tempo and grid",
            Group::View => "View",
            Group::Practice => "On the Practice screen",
        }
    }

    pub(super) fn actions(self) -> impl Iterator<Item = &'static Info> {
        ACTIONS.iter().filter(move |info| info.group == self)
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
    Import,
    Undo,
    Redo,
    PlayStop,
    Pause,
    Loop,
    GoToStart,
    GoToEnd,
    Marker,
    Metronome,
    Record,
    RecordIdea,
    CountIn,
    PunchIn,
    WriteAutomation,
    Split,
    Duplicate,
    Delete,
    SelectAll,
    Crossfade,
    TurnIntoTakes,
    StretchMarker,
    EditNotes,
    Properties,
    NewTrack,
    DeleteTracks,
    Mute,
    Solo,
    Arm,
    Effects,
    TrackSettings,
    Snap,
    TempoLane,
    TempoChange,
    SignatureChange,
    SongSettings,
    SwitchScreen,
    Mixer,
    Sidebar,
    Follow,
    ZoomIn,
    ZoomOut,
    Help,
    Click,
    TempoUp,
    TempoDown,
    Tap,
    SongPlay,
    SongRecord,
}

pub(super) struct Info {
    group: Group,
    pub action: Action,
    /// Its name in the settings file, which must never change.
    id: &'static str,
    pub label: &'static str,
    pub scope: Scope,
    defaults: &'static [&'static str],
}

const fn info(
    group: Group,
    action: Action,
    id: &'static str,
    label: &'static str,
    scope: Scope,
    defaults: &'static [&'static str],
) -> Info {
    Info { group, action, id, label, scope, defaults }
}

use Scope::{Arrange, Everywhere, Practice};

pub(super) const ACTIONS: &[Info] = &[
    info(Group::Project, Action::NewProject, "new", "New project", Everywhere, &["Ctrl+N"]),
    info(Group::Project, Action::Open, "open", "Open project", Everywhere, &["Ctrl+O"]),
    info(Group::Project, Action::Save, "save", "Save", Everywhere, &["Ctrl+S"]),
    info(Group::Project, Action::SaveAs, "save-as", "Save as", Everywhere, &["Ctrl+Shift+S"]),
    info(Group::Project, Action::Render, "render", "Render to file", Everywhere, &["Ctrl+Alt+R"]),
    info(Group::Project, Action::Import, "import", "Import audio files", Arrange, &["Insert", "Ctrl+I"]),
    info(Group::Project, Action::Undo, "undo", "Undo", Everywhere, &["Ctrl+Z"]),
    info(Group::Project, Action::Redo, "redo", "Redo", Everywhere, &["Ctrl+Y", "Ctrl+Shift+Z"]),
    info(Group::Playing, Action::PlayStop, "play", "Play / stop", Arrange, &["Space"]),
    info(Group::Playing, Action::Pause, "pause", "Pause", Arrange, &["Enter"]),
    info(Group::Playing, Action::Loop, "loop", "Loop playback on or off", Arrange, &["R"]),
    info(Group::Playing, Action::GoToStart, "go-to-start", "Go to start", Arrange, &["Home", "W"]),
    info(Group::Playing, Action::GoToEnd, "go-to-end", "Go to end", Arrange, &["End"]),
    info(Group::Playing, Action::Marker, "marker", "Add marker", Arrange, &["M"]),
    info(Group::Playing, Action::Metronome, "metronome", "Metronome on or off", Arrange, &["C"]),
    info(Group::Recording, Action::Record, "record", "Record armed tracks", Everywhere, &["Ctrl+R"]),
    info(Group::Recording, Action::RecordIdea, "record-idea", "Record idea", Everywhere, &["Ctrl+Shift+R"]),
    info(Group::Recording, Action::CountIn, "count-in", "Count-in on or off", Arrange, &["Shift+C"]),
    info(Group::Recording, Action::PunchIn, "punch-in", "Punch-in on or off", Arrange, &["P"]),
    info(Group::Recording, Action::WriteAutomation, "write-automation", "Write automation while playing", Arrange, &[]),
    info(Group::Items, Action::Split, "split", "Split at cursor", Arrange, &["S"]),
    info(Group::Items, Action::Duplicate, "duplicate", "Duplicate selected items", Everywhere, &["Ctrl+D"]),
    info(Group::Items, Action::Delete, "delete", "Delete selected items", Arrange, &["Delete", "Backspace"]),
    info(Group::Items, Action::SelectAll, "select-all", "Select all items", Arrange, &["Ctrl+A"]),
    info(Group::Items, Action::Crossfade, "crossfade", "Crossfade overlapping items", Arrange, &["X"]),
    info(Group::Items, Action::TurnIntoTakes, "turn-into-takes", "Turn into takes", Arrange, &[]),
    info(Group::Items, Action::StretchMarker, "stretch-marker", "Add stretch marker at cursor", Arrange, &["Shift+W"]),
    info(Group::Items, Action::EditNotes, "edit-notes", "Edit a MIDI item's notes", Arrange, &["E"]),
    info(Group::Items, Action::Properties, "properties", "Item settings", Arrange, &["F2"]),
    info(Group::Tracks, Action::NewTrack, "new-track", "New track", Everywhere, &["Ctrl+T"]),
    info(Group::Tracks, Action::DeleteTracks, "delete-tracks", "Delete selected tracks", Arrange, &["Ctrl+Delete"]),
    info(Group::Tracks, Action::Mute, "mute", "Mute selected tracks", Arrange, &["F5"]),
    info(Group::Tracks, Action::Solo, "solo", "Solo selected tracks", Arrange, &["F6"]),
    info(Group::Tracks, Action::Arm, "arm", "Arm selected tracks", Arrange, &["F7"]),
    info(Group::Tracks, Action::Effects, "effects", "Selected track's effects", Arrange, &["F"]),
    info(Group::Tracks, Action::TrackSettings, "track-settings", "Track settings", Arrange, &["F3"]),
    info(Group::Tempo, Action::Snap, "snap", "Snap to grid on or off", Arrange, &["Alt+S"]),
    info(Group::Tempo, Action::TempoLane, "tempo-lane", "Show or hide the tempo lane", Arrange, &["Alt+T"]),
    info(Group::Tempo, Action::TempoChange, "tempo-change", "Change tempo at cursor", Arrange, &["Shift+T"]),
    info(Group::Tempo, Action::SignatureChange, "signature-change", "Change time signature at cursor", Arrange, &[]),
    info(Group::Tempo, Action::SongSettings, "song-settings", "Song settings", Arrange, &["F4"]),
    info(Group::View, Action::SwitchScreen, "switch-screen", "Switch between Arrange and Practice", Everywhere, &["Ctrl+P"]),
    info(Group::View, Action::Mixer, "mixer", "Show or hide the mixer", Everywhere, &["Ctrl+M"]),
    info(Group::View, Action::Sidebar, "sidebar", "Show or hide the sidebar", Arrange, &["Ctrl+B"]),
    info(Group::View, Action::Follow, "follow", "Follow playhead on or off", Arrange, &["Shift+F"]),
    info(Group::View, Action::ZoomIn, "zoom-in", "Zoom in", Arrange, &["Plus", "Equals"]),
    info(Group::View, Action::ZoomOut, "zoom-out", "Zoom out", Arrange, &["Minus"]),
    info(Group::View, Action::Help, "help", "Shortcuts and mouse", Everywhere, &["F1"]),
    info(Group::Practice, Action::Click, "click", "Start or stop the click", Practice, &["Space"]),
    info(Group::Practice, Action::TempoUp, "tempo-up", "Tempo up by 1 BPM", Practice, &["Plus", "Equals", "Up"]),
    info(Group::Practice, Action::TempoDown, "tempo-down", "Tempo down by 1 BPM", Practice, &["Minus", "Down"]),
    info(Group::Practice, Action::Tap, "tap", "Tap the tempo", Practice, &["T"]),
    info(Group::Practice, Action::SongPlay, "song-play", "Play or stop the song's loop", Practice, &["Enter"]),
    info(Group::Practice, Action::SongRecord, "song-record", "Record over the song's loop", Practice, &["Shift+Enter"]),
];

/// What cannot be changed, under headings: the same keys in every program, and
/// what the mouse does.
pub(super) const FIXED: &[(&str, &[(&str, &str)])] = &[
    ("Always the same", &[
        ("Ctrl+C, X, V", "Copy, cut, paste at cursor"),
        ("Esc", "Close a window, or clear the loop or the selection"),
        ("Tab", "Move between controls"),
        ("Ctrl and +, - or 0", "Make everything larger, smaller or as it was"),
        ("Shift while dragging", "Ignore snap"),
    ]),
    ("Mouse: timeline", &[
        ("Wheel", "Zoom"),
        ("Alt or Shift + wheel", "Scroll sideways"),
        ("Ctrl + wheel", "Track height"),
        ("Ctrl+Alt + wheel", "Scroll tracks"),
        ("Drag ruler", "Mark the loop, or the part to punch in"),
        ("Double-click the tempo lane", "Change the tempo from there"),
        ("Drag a tempo point", "Its tempo and its place"),
        ("Right-click the tempo lane", "Gradual changes and time signatures"),
    ]),
    ("Mouse: items", &[
        ("Drag item", "Move it, with all that are selected (Ctrl copies, Alt slips the audio inside)"),
        ("Drag across empty lanes", "Select items in a box (Ctrl adds to the selection)"),
        ("Drag item edge", "Trim"),
        ("Alt + drag item's right edge", "Stretch: same audio, new speed"),
        ("Drag item top corner", "Fade in or out"),
        ("Drag item top edge", "Item volume"),
        ("Drag a stretch marker", "Stretch the sound on both sides of it"),
        ("Double-click an item", "Its settings, or the notes of a MIDI item"),
        ("Drag across a take", "Play that part of it"),
        ("Click a take", "Play all of it there"),
        ("Alt + drag a take", "Move it"),
    ]),
    ("Mouse: tracks and automation", &[
        ("Drag across track headers", "Select tracks (Ctrl or Shift + click adds more)"),
        ("Drag a selected track's fader", "Volume of all the selected tracks"),
        ("Drag a track's name", "Move it, or drop it on a folder"),
        ("Click an automation lane", "Add a point"),
        ("Ctrl + click or drag in a lane", "Choose several points"),
        ("Alt + drag an automation line", "Bend it"),
        ("Right-click an automation point", "Delete it"),
    ]),
    ("Mouse: piano roll", &[
        ("Click", "Add a note (Ctrl+click selects more)"),
        ("Drag a note", "Move it; its right end lengthens it"),
        ("Drag empty space", "Select notes in a box"),
        ("Right-click a note", "Delete it"),
        ("Drag in the lane below", "How hard notes play, or the pedal, bend or controller"),
    ]),
    ("Mouse: Practice", &[
        ("Drag the tempo", "Change it quickly"),
        ("Drag across the song", "Mark the part to loop"),
        ("Wheel over the song", "Zoom"),
    ]),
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
            Key::PageUp => "Page Up",
            Key::PageDown => "Page Down",
            // The arrows by name: the font has no signs for them.
            other @ (Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight) => other.name(),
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
    /// Typed to find an action by its words or its key.
    find: String,
}

#[cfg(test)]
impl Form {
    /// As after pressing an action's Change button.
    pub(super) fn waiting_for(action: Action) -> Form {
        Form { waiting: Some(action), ..Form::default() }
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

/// Whether what was typed is in an action's words or its keys.
fn matches(find: &str, label: &str, keys: &str) -> bool {
    let find = find.trim().to_lowercase();
    label.to_lowercase().contains(&find) || keys.to_lowercase().contains(&find)
}

/// The name of a group, under a thin line unless it is the first.
pub(super) fn heading(ui: &mut egui::Ui, text: &str, first: bool) {
    ui.add_space(8.0);
    if !first {
        ui.separator();
        ui.add_space(4.0);
    }
    ui.label(controls::strong(text));
    ui.add_space(2.0);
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
            RichText::new("Press Change, then the new keys. Esc cancels.").color(theme::c().dim),
        );
        ui.add_space(6.0);
        let mut remove = None;
        let mut reset = None;
        let search = egui::TextEdit::singleline(&mut form.find).hint_text("Find an action or a key").desired_width(f32::INFINITY);
        ui.add(search);
        ui.add_space(4.0);
        // The bar stays in view to show that the list goes on.
        let height = (ctx.content_rect().height() - 250.0).clamp(160.0, 420.0);
        let list = egui::ScrollArea::vertical()
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
        list.show(ui, |ui| {
            let mut any = false;
            for group in Group::ALL {
                let found: Vec<&Info> = group.actions().filter(|i| matches(&form.find, i.label, &app.keys.all_text(i.action))).collect();
                if found.is_empty() {
                    continue;
                }
                heading(ui, group.heading(), !any);
                any = true;
                egui::Grid::new(("shortcut-grid", group.heading())).num_columns(5).spacing([8.0, 6.0]).show(ui, |ui| {
                    for info in found {
                        let action = info.action;
                        cell(ui, 220.0, egui::Label::new(info.label).truncate());
                        let keys = app.keys.all_text(action);
                        let shown = if form.waiting == Some(action) {
                            RichText::new("Press the new keys...").color(theme::c().violet_text)
                        } else if keys.is_empty() {
                            RichText::new("none").color(theme::c().dim)
                        } else {
                            RichText::new(&keys).font(theme::medium(13.0))
                        };
                        cell(ui, 215.0, egui::Label::new(shown).truncate());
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
                });
            }
            let found: Vec<_> = FIXED[0].1.iter().filter(|(keys, action)| matches(&form.find, action, keys)).collect();
            if !found.is_empty() {
                heading(ui, FIXED[0].0, !any);
                any = true;
                egui::Grid::new("shortcut-fixed").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                    for (keys, action) in found {
                        cell(ui, 220.0, egui::Label::new(*action).truncate());
                        cell(ui, 300.0, egui::Label::new(RichText::new(*keys).color(theme::c().dim)).truncate());
                        ui.end_row();
                    }
                });
            }
            if !any {
                ui.add_space(12.0);
                ui.label(RichText::new("No action or key like that.").color(theme::c().dim));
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
        ui.add(egui::Label::new(RichText::new(&form.note).color(theme::c().warn)).truncate());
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
        assert_eq!(ACTIONS.len(), Action::SongRecord as usize + 1);
        // Each is under one heading, and the headings come in order.
        let listed: Vec<_> = Group::ALL.into_iter().flat_map(|g| g.actions().map(|i| i.action)).collect();
        assert!(listed.iter().copied().eq(ACTIONS.iter().map(|i| i.action)));
    }

    #[test]
    fn every_key_is_shown_in_signs_the_font_has() {
        for &key in Key::ALL {
            let chord = Chord { ctrl: false, shift: false, alt: false, key };
            assert!(chord.text().is_ascii(), "{key:?} is shown as {}", chord.text());
        }
    }

    #[test]
    fn an_action_is_found_by_its_words_or_its_key() {
        assert!(matches("", "Split at cursor", "S"));
        assert!(matches(" SPLIT", "Split at cursor", "S"));
        assert!(matches("ctrl+m", "Show or hide the mixer", "Ctrl+M"));
        assert!(!matches("zebra", "Split at cursor", "S"));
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
