//! Every operation there is: what it does, what it takes and what can go
//! wrong. The MCP tools, `wren-cli ops`, the help and the checks on what comes
//! in are all made from this one list.

use super::Failure;
use serde_json::{Map, Value, json};

/// The tools, by how much harm they could do. A user can allow one for good and
/// keep being asked about the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Help,
    Read,
    Edit,
    Make,
    Play,
}

impl Tool {
    pub const ALL: [Tool; 5] = [Tool::Help, Tool::Read, Tool::Edit, Tool::Make, Tool::Play];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Help => "wren_help",
            Tool::Read => "wren_read",
            Tool::Edit => "wren_edit",
            Tool::Make => "wren_make",
            Tool::Play => "wren_play",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tool::Help => "How to use Wren",
            Tool::Read => "Look at projects and files",
            Tool::Edit => "Change a project",
            Tool::Make => "Make a project or an export",
            Tool::Play => "Open Wren",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Tool::Help => {
                "The guide to using Wren, and the exact inputs of any operation. Read the guide first. \
                 Changes nothing."
            }
            Tool::Read => "Looks at Wren's projects and at audio files. Changes nothing.",
            Tool::Edit => {
                "Changes a closed Wren project. All the changes in a list are made, or none. A list is one undo \
                 step, and the project is backed up before the first. Needs the revision that project.read gave."
            }
            Tool::Make => "Makes a new project, or exports one to an audio file. Never replaces a file.",
            Tool::Play => "Opens the Wren window with a project, for the user to see and play.",
        }
    }
}

/// What an input may be.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// Of at most this many letters.
    Text(usize),
    /// A whole path on one of the computer's own drives.
    Path,
    Number { least: f64, most: f64, unit: &'static str },
    Whole { least: i64, most: i64 },
    Flag,
    Choice(&'static [&'static str]),
    Several(&'static [&'static str]),
    /// Seconds, or a bar and beat.
    Time,
    /// A list or an object that the operation reads itself, such as notes.
    Json,
}

#[derive(Clone, Copy, Debug)]
pub struct Input {
    pub name: &'static str,
    pub kind: Kind,
    pub needed: bool,
    pub about: &'static str,
}

#[derive(Debug)]
pub struct Op {
    pub name: &'static str,
    pub tool: Tool,
    pub does: &'static str,
    pub inputs: &'static [Input],
    pub gives: &'static str,
    /// Beyond those any operation can give.
    pub errors: &'static [&'static str],
    /// A request, or for [`Tool::Edit`], one change.
    pub example: &'static str,
}

const fn needed(name: &'static str, kind: Kind, about: &'static str) -> Input {
    Input { name, kind, needed: true, about }
}

const fn may(name: &'static str, kind: Kind, about: &'static str) -> Input {
    Input { name, kind, needed: false, about }
}

const PROJECT: Input = needed("project", Kind::Path, "The project's .wren file");
const NAME: usize = 60;
/// A day: longer than any project, and short enough to catch a slip.
pub const LATEST: f64 = 86_400.0;
const SONG_TIME: Kind = Kind::Number { least: 0.0, most: LATEST, unit: "seconds" };
const SONG_SPEED: Kind = Kind::Number { least: 25.0, most: 200.0, unit: "percent" };
const LOOP_NUMBER: Kind = Kind::Whole { least: 1, most: 99 };
const ID: Kind = Kind::Whole { least: 1, most: 1_000_000_000 };
const VOLUME: Kind = Kind::Number { least: -90.0, most: 12.0, unit: "dB" };
const PAN: Kind = Kind::Number { least: -100.0, most: 100.0, unit: "percent, negative is left" };
const FADE: Kind = Kind::Number { least: 0.0, most: 600.0, unit: "seconds" };
/// The effects an assistant may add. Plugins and instruments are for the user.
pub const EFFECT_KINDS: &[&str] = &["gain", "eq", "filter", "compressor", "limiter", "delay", "double", "reverb"];

pub const PARTS: &[&str] = &["summary", "tracks", "items", "effects", "song", "markers", "mixer"];

/// What any operation can answer with instead.
pub const COMMON_ERRORS: &[(&str, &str)] = &[
    ("not_found", "No such project, loop, job, file or tempo change"),
    ("bad_value", "Out of range or of the wrong kind. The message says what is allowed"),
    ("project_changed", "The project is not as it was read. Read it again"),
    ("project_open", "Wren has it open. The user must close it there first"),
    ("has_recovery", "Wren has unsaved work of this project from a crash. The user must open Wren and choose"),
    ("path_refused", "A network path, or a kind of file that Wren does not use"),
    ("newer_format", "The project was made by a newer Wren"),
    ("write_failed", "Windows could not write a file. Nothing was changed"),
    ("needs_wren", "This works only in an open Wren window, and only if the user has let assistants work there"),
    ("not_allowed", "The user has not allowed this kind of action"),
    ("busy", "The user is in the middle of something, or Wren is recording. Try again in a moment"),
];

pub static OPS: &[Op] = &[
    Op {
        name: "help.guide",
        tool: Tool::Help,
        does: "Gives the guide's rules and its list of topics, or one topic",
        inputs: &[may("topic", Kind::Text(80), "A topic from the list, such as \"practice loop\"")],
        gives: "Text",
        errors: &[],
        example: r#"{"do": "help.guide", "topic": "practice loop"}"#,
    },
    Op {
        name: "help.operation",
        tool: Tool::Help,
        does: "Gives the exact inputs, ranges and errors of an operation",
        inputs: &[needed("name", Kind::Text(80), "Its name, or part of one, such as \"song\"")],
        gives: "Inputs, errors and an example of each that fits",
        errors: &[],
        example: r#"{"do": "help.operation", "name": "song.set_loop"}"#,
    },
    Op {
        name: "app.status",
        tool: Tool::Read,
        does: "Says what is possible now. A good first call",
        inputs: &[],
        gives: "Wren's version, whether a window is open, the known projects that are open, and the projects folder",
        errors: &[],
        example: r#"{"do": "app.status"}"#,
    },
    Op {
        name: "project.list",
        tool: Tool::Read,
        does: "Lists projects, the one changed last first",
        inputs: &[may("folder", Kind::Path, "Where to look. Without it, the user's projects folder and the songs Wren remembers")],
        gives: "Name, file, when changed (UTC), number of versions, and the practice song if it has one",
        errors: &[],
        example: r#"{"do": "project.list"}"#,
    },
    Op {
        name: "project.read",
        tool: Tool::Read,
        does: "Reads a project",
        inputs: &[PROJECT, may("parts", Kind::Several(PARTS), "Which parts. Without it, only the summary")],
        gives: "Those parts, with IDs, and the revision that a change needs",
        errors: &[],
        example: r#"{"do": "project.read", "project": "C:\\Music\\Song\\Saves\\Song.wren", "parts": ["summary", "song"]}"#,
    },
    Op {
        name: "project.check",
        tool: Tool::Read,
        does: "Looks for trouble in a project. Use it before an export",
        inputs: &[PROJECT],
        gives: "Missing files, files outside the project's folder, plugins that are not installed, tracks that are muted or silent",
        errors: &[],
        example: r#"{"do": "project.check", "project": "C:\\Music\\Song\\Saves\\Song.wren"}"#,
    },
    Op {
        name: "project.versions",
        tool: Tool::Read,
        does: "Lists the versions saved beside a project, the newest first",
        inputs: &[PROJECT],
        gives: "Name, file and when changed (UTC)",
        errors: &[],
        example: r#"{"do": "project.versions", "project": "C:\\Music\\Song\\Saves\\Song.wren"}"#,
    },
    Op {
        name: "file.probe",
        tool: Tool::Read,
        does: "Reads an audio file's facts",
        inputs: &[needed("file", Kind::Path, "The audio file")],
        gives: "Length in seconds, sample rate and channels",
        errors: &["unreadable"],
        example: r#"{"do": "file.probe", "file": "C:\\Music\\song.mp3"}"#,
    },
    Op {
        name: "project.create",
        tool: Tool::Make,
        does: "Makes an empty project in a folder of its own",
        inputs: &[
            needed("name", Kind::Text(80), "Names the folder and the file"),
            may("location", Kind::Path, "The folder to make it in. Without it, the user's projects folder"),
            may("tempo", Kind::Number { least: 20.0, most: 400.0, unit: "BPM" }, "120 without it"),
            may("beats", Kind::Whole { least: 1, most: 32 }, "Beats in a bar. 4 without it"),
            may("unit", Kind::Choice(&["1", "2", "4", "8", "16", "32"]), "The note that is a beat. 4 without it"),
        ],
        gives: "The project's file and its revision",
        errors: &["name_not_possible", "name_taken"],
        example: r#"{"do": "project.create", "name": "Night drive"}"#,
    },
    Op {
        name: "export.start",
        tool: Tool::Make,
        does: "Starts making an audio file of a project. It goes on while you do other things",
        inputs: &[
            PROJECT,
            may("file", Kind::Path, "The file to make. Without it, one in the project's folder, named after it"),
            may("type", Kind::Choice(&["mp3", "wav", "flac"]), "From the file's name, or else mp3"),
            may("bits", Kind::Choice(&["16", "24", "32"]), "For wav (32 is float) and flac (16 or 24). 24 without it"),
            may("kbps", Kind::Choice(&["128", "192", "256", "320"]), "For mp3. 320 without it"),
            may("sample_rate", Kind::Whole { least: 8000, most: 384_000 }, "In Hz. An mp3 has 32000, 44100 or 48000"),
            may("range", Kind::Choice(&["all", "loop"]), "The whole project, or once round its loop. all without it"),
            may("tail", Kind::Flag, "Let echoes ring out after the end. true without it"),
        ],
        gives: "A job number for export.status, and the file it is to be",
        errors: &["nothing_to_export", "too_long", "missing_audio", "busy"],
        example: r#"{"do": "export.start", "project": "C:\\Music\\Song\\Saves\\Song.wren", "type": "mp3"}"#,
    },
    Op {
        name: "export.status",
        tool: Tool::Make,
        does: "Says how far an export is",
        inputs: &[
            needed("job", Kind::Whole { least: 1, most: 1_000_000 }, "From export.start"),
            may("wait", Kind::Whole { least: 0, most: 30 }, "Seconds to wait for it to finish before answering. 20 saves asking often"),
        ],
        gives: "State: running with a percent, or done with the file, its length and its loudest peak in dBFS, or failed, or cancelled",
        errors: &["missing_audio", "plugin_failed", "no_mp3_encoder", "too_long"],
        example: r#"{"do": "export.status", "job": 1, "wait": 20}"#,
    },
    Op {
        name: "export.cancel",
        tool: Tool::Make,
        does: "Stops an export. No file is left",
        inputs: &[needed("job", Kind::Whole { least: 1, most: 1_000_000 }, "From export.start")],
        gives: "Its state",
        errors: &[],
        example: r#"{"do": "export.cancel", "job": 1}"#,
    },
    Op {
        name: "app.show_project",
        tool: Tool::Play,
        does: "Opens Wren with a project, in a window of its own. Nothing plays until the user plays it",
        inputs: &[PROJECT],
        gives: "That it was opened",
        errors: &[],
        example: r#"{"do": "app.show_project", "project": "C:\\Music\\Song\\Saves\\Song.wren"}"#,
    },
    Op {
        name: "project.set_tempo",
        tool: Tool::Edit,
        does: "Sets the tempo, from the start or from a place on. Recordings and items stay where they are",
        inputs: &[
            needed("bpm", Kind::Number { least: 20.0, most: 400.0, unit: "BPM" }, "Quarter notes in a minute"),
            may("from", Kind::Time, "A tempo change from here on; the tempo at the start without it"),
            may("gradual", Kind::Flag, "With from: the tempo moves there little by little from the change before it. false without it"),
        ],
        gives: "-",
        errors: &[],
        example: r#"{"do": "project.set_tempo", "bpm": 96, "from": {"bar": 17}}"#,
    },
    Op {
        name: "project.remove_tempo_change",
        tool: Tool::Edit,
        does: "Takes away a tempo change, so the tempo before it goes on",
        inputs: &[needed("at", Kind::Time, "Where it is")],
        gives: "-",
        errors: &["not_found"],
        example: r#"{"do": "project.remove_tempo_change", "at": {"bar": 17}}"#,
    },
    Op {
        name: "project.set_time_signature",
        tool: Tool::Edit,
        does: "Sets the beats in a bar, from the start or from a bar on",
        inputs: &[
            needed("beats", Kind::Whole { least: 1, most: 32 }, "The upper number"),
            needed("unit", Kind::Choice(&["1", "2", "4", "8", "16", "32"]), "The lower number"),
            may("from", Kind::Time, "A change from the bar line nearest here on; the signature at the start without it"),
        ],
        gives: "-",
        errors: &[],
        example: r#"{"do": "project.set_time_signature", "beats": 6, "unit": 8, "from": {"bar": 9}}"#,
    },
    Op {
        name: "project.remove_time_signature_change",
        tool: Tool::Edit,
        does: "Takes away a change of time signature, so the one before it goes on",
        inputs: &[needed("at", Kind::Time, "Where it is")],
        gives: "-",
        errors: &["not_found"],
        example: r#"{"do": "project.remove_time_signature_change", "at": {"bar": 9}}"#,
    },
    Op {
        name: "history.undo",
        tool: Tool::Edit,
        does: "Takes back your last lists of changes to this project, made since you connected. Alone in its list",
        inputs: &[may("steps", Kind::Whole { least: 1, most: 50 }, "How many lists. 1 without it")],
        gives: "What was undone",
        errors: &["nothing_to_undo"],
        example: r#"{"do": "history.undo"}"#,
    },
    Op {
        name: "history.redo",
        tool: Tool::Edit,
        does: "Makes undone changes again. Alone in its list",
        inputs: &[may("steps", Kind::Whole { least: 1, most: 50 }, "How many lists. 1 without it")],
        gives: "What was made again",
        errors: &["nothing_to_undo"],
        example: r#"{"do": "history.redo"}"#,
    },
    Op {
        name: "song.open",
        tool: Tool::Edit,
        does: "Makes an audio file the song to practise, copied into the project. One project has one song: another song and its loops are replaced",
        inputs: &[
            needed("file", Kind::Path, "WAV, MP3, FLAC, OGG, OPUS, AIFF, M4A, MP4 or AAC"),
            may("channels", Kind::Choice(&["first_two", "mix"]), "For a file with more than two channels. first_two without it"),
        ],
        gives: "The song's track, its name and its length",
        errors: &["unreadable", "too_short"],
        example: r#"{"do": "song.open", "file": "C:\\Music\\song.mp3"}"#,
    },
    Op {
        name: "song.set_loop",
        tool: Tool::Edit,
        does: "Sets where the chosen loop starts and ends",
        inputs: &[
            needed("from", SONG_TIME, "In the song file's own time, whatever the speed"),
            needed("to", SONG_TIME, "At least a tenth of a second later"),
        ],
        gives: "The loop as set",
        errors: &["no_song"],
        example: r#"{"do": "song.set_loop", "from": 130, "to": 155}"#,
    },
    Op {
        name: "song.add_loop",
        tool: Tool::Edit,
        does: "Adds a loop and chooses it",
        inputs: &[
            may("name", Kind::Text(NAME), "\"Loop 2\" and so on without it"),
            needed("from", SONG_TIME, "In the song file's own time"),
            needed("to", SONG_TIME, "At least a tenth of a second later"),
        ],
        gives: "Its number and the loop as set",
        errors: &["no_song", "too_many_loops"],
        example: r#"{"do": "song.add_loop", "name": "Chorus", "from": 61.5, "to": 84}"#,
    },
    Op {
        name: "song.choose_loop",
        tool: Tool::Edit,
        does: "Chooses the loop that plays",
        inputs: &[needed("number", LOOP_NUMBER, "From 1, as project.read gives it")],
        gives: "The loop",
        errors: &["no_song"],
        example: r#"{"do": "song.choose_loop", "number": 1}"#,
    },
    Op {
        name: "song.rename_loop",
        tool: Tool::Edit,
        does: "Renames a loop",
        inputs: &[
            may("number", LOOP_NUMBER, "The chosen loop without it"),
            needed("name", Kind::Text(NAME), "The new name"),
        ],
        gives: "The loop",
        errors: &["no_song"],
        example: r#"{"do": "song.rename_loop", "name": "Solo"}"#,
    },
    Op {
        name: "song.remove_loop",
        tool: Tool::Edit,
        does: "Removes a loop. The song keeps at least one",
        inputs: &[needed("number", LOOP_NUMBER, "From 1, as project.read gives it")],
        gives: "The loop that is chosen now",
        errors: &["no_song", "last_loop"],
        example: r#"{"do": "song.remove_loop", "number": 2}"#,
    },
    Op {
        name: "song.set_speed",
        tool: Tool::Edit,
        does: "Sets how fast the song plays. The pitch stays",
        inputs: &[needed("percent", SONG_SPEED, "100 is its own speed")],
        gives: "The speed as set, in whole percents",
        errors: &["no_song"],
        example: r#"{"do": "song.set_speed", "percent": 70}"#,
    },
    Op {
        name: "song.set_trainer",
        tool: Tool::Edit,
        does: "Sets the Speed Trainer, which plays the loop faster step by step",
        inputs: &[
            needed("on", Kind::Flag, "Whether it is on"),
            may("from", SONG_SPEED, "The first speed. As it was without it: 60 in a new project"),
            may("to", SONG_SPEED, "The last speed. 100 in a new project"),
            may("step", Kind::Number { least: 1.0, most: 50.0, unit: "percent" }, "How much faster each time. 5 in a new project"),
            may("every", Kind::Whole { least: 1, most: 99 }, "How many times round at each speed. 2 in a new project"),
        ],
        gives: "The speeds it goes through",
        errors: &["no_song"],
        example: r#"{"do": "song.set_trainer", "on": true, "from": 60, "to": 100, "step": 5, "every": 2}"#,
    },
    Op {
        name: "marker.add",
        tool: Tool::Edit,
        does: "Adds a marker to the timeline",
        inputs: &[needed("at", Kind::Time, "Where"), may("name", Kind::Text(NAME), "A number without it")],
        gives: "Its ID",
        errors: &[],
        example: r#"{"do": "marker.add", "at": {"bar": 9}, "name": "Chorus"}"#,
    },
    Op {
        name: "loop.set",
        tool: Tool::Edit,
        does: "Sets the timeline's loop, or turns it on or off. With a practice song, use song.set_loop instead",
        inputs: &[
            may("from", Kind::Time, "Give both ends, or neither"),
            may("to", Kind::Time, "The end"),
            may("on", Kind::Flag, "On without it"),
        ],
        gives: "The loop as set",
        errors: &[],
        example: r#"{"do": "loop.set", "from": {"bar": 5}, "to": {"bar": 9}}"#,
    },
    Op {
        name: "live.state",
        tool: Tool::Read,
        does: "Says what the open window is doing. Works only when the user has let assistants work in the window",
        inputs: &[],
        gives: "The open project, its revision, whether it plays or records, the position and whether there are unsaved changes",
        errors: &["needs_wren"],
        example: r#"{"do": "live.state"}"#,
    },
    Op {
        name: "live.go_to",
        tool: Tool::Play,
        does: "Moves the cursor in the open window",
        inputs: &[needed("at", Kind::Time, "Where")],
        gives: "The place",
        errors: &["needs_wren", "busy"],
        example: r#"{"do": "live.go_to", "at": {"bar": 5}}"#,
    },
    Op {
        name: "live.play",
        tool: Tool::Play,
        does: "Plays from the cursor. Only if the user allowed playback when they connected you",
        inputs: &[may("from", Kind::Time, "Where to start. The cursor without it")],
        gives: "That it plays",
        errors: &["needs_wren", "not_allowed", "no_device", "busy"],
        example: r#"{"do": "live.play"}"#,
    },
    Op {
        name: "live.stop",
        tool: Tool::Play,
        does: "Stops playing",
        inputs: &[],
        gives: "That it stopped",
        errors: &["needs_wren"],
        example: r#"{"do": "live.stop"}"#,
    },
    Op {
        name: "track.add",
        tool: Tool::Edit,
        does: "Adds a track at the end. Name it with \"as\" to use it later in the list",
        inputs: &[may("name", Kind::Text(NAME), "\"Track 3\" and so on without it"), may("volume", VOLUME, "dB. 0 without it"), may("pan", PAN, "0 without it")],
        gives: "Its ID",
        errors: &[],
        example: r#"{"do": "track.add", "name": "Rhythm L", "pan": -100}"#,
    },
    Op {
        name: "track.set",
        tool: Tool::Edit,
        does: "Sets any of a track's name, volume, pan, mute and solo at once",
        inputs: &[
            needed("track", ID, "From project.read"),
            may("name", Kind::Text(NAME), "The new name"),
            may("volume", VOLUME, "dB"),
            may("pan", PAN, "0 is the middle"),
            may("mute", Kind::Flag, "Muted or not"),
            may("solo", Kind::Flag, "Soloed or not"),
        ],
        gives: "The track as it is now",
        errors: &[],
        example: r#"{"do": "track.set", "track": 2, "volume": -2.5, "pan": 30}"#,
    },
    Op {
        name: "track.remove",
        tool: Tool::Edit,
        does: "Removes a track and its items. The audio files stay. Undo brings it back",
        inputs: &[needed("track", ID, "From project.read")],
        gives: "-",
        errors: &[],
        example: r#"{"do": "track.remove", "track": 2}"#,
    },
    Op {
        name: "master.set",
        tool: Tool::Edit,
        does: "Sets the master's volume",
        inputs: &[needed("volume", VOLUME, "dB")],
        gives: "-",
        errors: &[],
        example: r#"{"do": "master.set", "volume": -1}"#,
    },
    Op {
        name: "marker.set",
        tool: Tool::Edit,
        does: "Moves or renames a marker",
        inputs: &[needed("marker", ID, "From project.read"), may("at", Kind::Time, "Where"), may("name", Kind::Text(NAME), "The new name")],
        gives: "-",
        errors: &[],
        example: r#"{"do": "marker.set", "marker": 1, "name": "Chorus"}"#,
    },
    Op {
        name: "marker.remove",
        tool: Tool::Edit,
        does: "Removes a marker",
        inputs: &[needed("marker", ID, "From project.read")],
        gives: "-",
        errors: &[],
        example: r#"{"do": "marker.remove", "marker": 1}"#,
    },
    Op {
        name: "item.set",
        tool: Tool::Edit,
        does: "Sets any of an item's name, volume and fades at once",
        inputs: &[
            needed("item", ID, "From project.read"),
            may("name", Kind::Text(NAME), "The new name"),
            may("volume", Kind::Number { least: -60.0, most: 24.0, unit: "dB" }, "The item's own gain"),
            may("fade_in", FADE, "Seconds. Cut to fit the item"),
            may("fade_out", FADE, "Seconds. Cut to fit the item"),
        ],
        gives: "-",
        errors: &[],
        example: r#"{"do": "item.set", "item": 5, "volume": -3, "fade_out": 0.5}"#,
    },
    Op {
        name: "item.move",
        tool: Tool::Edit,
        does: "Moves an item in time, and to another track if asked",
        inputs: &[needed("item", ID, "From project.read"), needed("at", Kind::Time, "Where it starts"), may("track", ID, "The track to move it to")],
        gives: "-",
        errors: &[],
        example: r#"{"do": "item.move", "item": 5, "at": {"bar": 9}}"#,
    },
    Op {
        name: "item.split",
        tool: Tool::Edit,
        does: "Cuts an item in two. The halves play as the whole did",
        inputs: &[needed("item", ID, "From project.read"), needed("at", Kind::Time, "Where, inside the item")],
        gives: "Both IDs, in \"items\"",
        errors: &["outside_item"],
        example: r#"{"do": "item.split", "item": 5, "at": 12}"#,
    },
    Op {
        name: "item.remove",
        tool: Tool::Edit,
        does: "Removes an item. The audio file stays. Undo brings it back",
        inputs: &[needed("item", ID, "From project.read")],
        gives: "-",
        errors: &[],
        example: r#"{"do": "item.remove", "item": 5}"#,
    },
    Op {
        name: "midi.add_item",
        tool: Tool::Edit,
        does: "Makes an item of notes, such as a bass line or a drum part. Without an instrument on the track, it makes no sound",
        inputs: &[
            needed("track", ID, "From project.read"),
            needed("at", Kind::Time, "Where the item starts"),
            needed("length", Kind::Number { least: 0.01, most: 3600.0, unit: "seconds" }, "How long the item is"),
            may("name", Kind::Text(NAME), "\"Notes\" without it"),
            needed(
                "notes",
                Kind::Json,
                "A list of at most 5000 notes: {\"pitch\": \"E2\" or 0 to 127 (60 is C4), \"at\": seconds from the item's start, \"length\": seconds, \"velocity\": 1 to 127, 100 without it}",
            ),
        ],
        gives: "The item's ID",
        errors: &[],
        example: r#"{"do": "midi.add_item", "track": 2, "at": {"bar": 1}, "length": 4, "notes": [{"pitch": "E2", "at": 0, "length": 0.5}]}"#,
    },
    Op {
        name: "effect.add",
        tool: Tool::Edit,
        does: "Adds a built-in effect at the end of a track's chain or the master's. Plugins are for the user to add",
        inputs: &[
            may("track", ID, "The track. Or master"),
            may("master", Kind::Flag, "true for the master bus"),
            needed("kind", Kind::Choice(EFFECT_KINDS), "Which effect"),
            may("settings", Kind::Json, "An object of settings in their own units, as effect.set. The usual ones without it"),
        ],
        gives: "Its ID",
        errors: &[],
        example: r#"{"do": "effect.add", "track": 2, "kind": "compressor", "settings": {"threshold": -20, "ratio": 4}}"#,
    },
    Op {
        name: "effect.set",
        tool: Tool::Edit,
        does: "Changes settings of a built-in effect. help.operation effect.add lists them with their ranges",
        inputs: &[needed("effect", ID, "From project.read"), needed("settings", Kind::Json, "An object, such as {\"ratio\": 4}. A toggle is true or false, a choice is its name")],
        gives: "The settings as they are now",
        errors: &["use_plugin_set"],
        example: r#"{"do": "effect.set", "effect": 7, "settings": {"ratio": 4}}"#,
    },
    Op {
        name: "effect.bypass",
        tool: Tool::Edit,
        does: "Switches an effect off or on",
        inputs: &[needed("effect", ID, "From project.read"), needed("on", Kind::Flag, "Whether it works")],
        gives: "-",
        errors: &[],
        example: r#"{"do": "effect.bypass", "effect": 7, "on": false}"#,
    },
    Op {
        name: "effect.remove",
        tool: Tool::Edit,
        does: "Removes an effect. Undo brings it back",
        inputs: &[needed("effect", ID, "From project.read")],
        gives: "-",
        errors: &[],
        example: r#"{"do": "effect.remove", "effect": 7}"#,
    },
];

pub fn find(name: &str) -> Option<&'static Op> {
    OPS.iter().find(|o| o.name == name)
}

/// Inputs that fit their operation.
pub struct Args(Map<String, Value>);

/// A place in time as it came in. A bar means nothing until the project's
/// tempo is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum When {
    Seconds(f64),
    Bar { bar: f64, beat: f64 },
}

impl Args {
    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    /// The input as it came in, for those the operation reads itself.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.0.get(name)?.as_str()
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.0.get(name)?.as_f64()
    }

    pub fn whole(&self, name: &str) -> Option<i64> {
        whole(self.0.get(name)?)
    }

    pub fn flag(&self, name: &str) -> Option<bool> {
        self.0.get(name)?.as_bool()
    }

    pub fn several(&self, name: &str) -> Option<Vec<&str>> {
        Some(self.0.get(name)?.as_array()?.iter().filter_map(Value::as_str).collect())
    }

    pub fn when(&self, name: &str) -> Option<When> {
        when(self.0.get(name)?)
    }
}

/// `4` and `4.0` are the same number to whoever writes JSON.
fn whole(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_f64().filter(|v| v.fract() == 0.0 && v.abs() < 1.0e15).map(|v| v as i64))
}

fn when(value: &Value) -> Option<When> {
    if let Some(seconds) = value.as_f64() {
        return (0.0..=LATEST).contains(&seconds).then_some(When::Seconds(seconds));
    }
    let map = value.as_object()?;
    if map.keys().any(|k| k != "bar" && k != "beat") {
        return None;
    }
    let bar = whole(map.get("bar")?)? as f64;
    let beat = map.get("beat").map_or(Some(1.0), Value::as_f64)?;
    ((1.0..=100_000.0).contains(&bar) && (1.0..33.0).contains(&beat)).then_some(When::Bar { bar, beat })
}

impl Kind {
    /// What is allowed, in words that follow "must be".
    pub fn allowed(self) -> String {
        let quoted = |list: &[&str]| list.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
        match self {
            Kind::Text(most) => format!("text of 1 to {most} letters"),
            Kind::Path => "the whole path of a file or folder, from the drive letter".into(),
            Kind::Number { least, most, unit } => format!("a number from {least} to {most} ({unit})"),
            Kind::Whole { least, most } => format!("a whole number from {least} to {most}"),
            Kind::Flag => "true or false".into(),
            Kind::Choice(list) => format!("one of {}", quoted(list)),
            Kind::Several(list) => format!("a list with any of {}", quoted(list)),
            Kind::Time => "seconds, or {\"bar\": 9, \"beat\": 1}".into(),
            Kind::Json => "a list or an object, as the operation describes".into(),
        }
    }

    /// The value in the form [`Args`] reads, if it fits.
    fn fit(self, value: &Value) -> Option<Value> {
        match self {
            Kind::Text(most) => {
                let text = value.as_str()?.trim();
                (!text.is_empty() && text.chars().count() <= most && !text.contains(char::is_control)).then(|| json!(text))
            }
            Kind::Path => value.as_str().filter(|t| !t.trim().is_empty()).map(|t| json!(t)),
            Kind::Number { least, most, .. } => value.as_f64().filter(|v| (least..=most).contains(v)).map(|v| json!(v)),
            Kind::Whole { least, most } => whole(value).filter(|v| (least..=most).contains(v)).map(|v| json!(v)),
            Kind::Flag => value.as_bool().map(|v| json!(v)),
            Kind::Choice(list) => {
                // 24 and "24" mean the same.
                let text = value.as_str().map(str::to_string).or_else(|| whole(value).map(|n| n.to_string()))?;
                list.iter().find(|c| c.eq_ignore_ascii_case(&text)).map(|c| json!(c))
            }
            Kind::Several(list) => {
                let given = value.as_array()?;
                given.iter().all(|v| v.as_str().is_some_and(|t| list.contains(&t))).then(|| value.clone())
            }
            Kind::Time => when(value).map(|_| value.clone()),
            Kind::Json => (value.is_array() || value.is_object()).then(|| value.clone()),
        }
    }

    /// As JSON Schema.
    pub fn schema(self) -> Value {
        match self {
            Kind::Text(_) | Kind::Path => json!({ "type": "string" }),
            Kind::Number { least, most, .. } => json!({ "type": "number", "minimum": least, "maximum": most }),
            Kind::Whole { least, most } => json!({ "type": "integer", "minimum": least, "maximum": most }),
            Kind::Flag => json!({ "type": "boolean" }),
            Kind::Choice(list) => json!({ "type": "string", "enum": list }),
            Kind::Several(list) => json!({ "type": "array", "items": { "type": "string", "enum": list } }),
            Kind::Time => json!({ "type": ["number", "object"] }),
            Kind::Json => json!({ "type": ["array", "object"] }),
        }
    }
}

impl Op {
    /// The inputs of `request`, checked: nothing missing, nothing unknown and
    /// everything in range.
    pub fn check(&self, request: &Map<String, Value>) -> Result<Args, Failure> {
        let mut args = Map::new();
        for (key, value) in request.iter().filter(|(k, v)| *k != "do" && !v.is_null()) {
            let Some(input) = self.inputs.iter().find(|i| i.name == key) else {
                let names: Vec<&str> = self.inputs.iter().map(|i| i.name).collect();
                let takes = if names.is_empty() { "nothing".to_string() } else { names.join(", ") };
                return Err(Failure::new("bad_value", format!("{} has no input called {key:?}. It takes: {takes}.", self.name)));
            };
            let Some(fitted) = input.kind.fit(value) else {
                let allowed = input.kind.allowed();
                return Err(Failure::new("bad_value", format!("{}: {key} must be {allowed}.", self.name)).with("input", key.as_str()));
            };
            args.insert(key.clone(), fitted);
        }
        match self.inputs.iter().find(|i| i.needed && !args.contains_key(i.name)) {
            Some(missing) => {
                let allowed = missing.kind.allowed();
                Err(Failure::new("bad_value", format!("{} needs {}: {allowed}.", self.name, missing.name)).with("input", missing.name))
            }
            None => Ok(Args(args)),
        }
    }

    /// One line for a list: `song.set_loop (from, to): Sets ...`. An input in
    /// brackets can be left out.
    pub fn line(&self) -> String {
        let inputs: Vec<String> =
            self.inputs.iter().map(|i| if i.needed { i.name.to_string() } else { format!("[{}]", i.name) }).collect();
        let inputs = if inputs.is_empty() { String::new() } else { format!(" ({})", inputs.join(", ")) };
        format!("{}{inputs}: {}", self.name, self.does)
    }

    /// Everything there is to know about it.
    pub fn to_json(&self) -> Value {
        let inputs: Vec<Value> = self
            .inputs
            .iter()
            .map(|i| json!({ "name": i.name, "needed": i.needed, "is": i.kind.allowed(), "about": i.about }))
            .collect();
        json!({
            "do": self.name,
            "tool": self.tool.name(),
            "does": self.does,
            "inputs": inputs,
            "gives": self.gives,
            "errors": self.errors,
            "example": serde_json::from_str::<Value>(self.example).unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, request: Value) -> Result<Args, Failure> {
        find(name).unwrap().check(request.as_object().unwrap())
    }

    #[test]
    fn every_operation_is_listed_once_and_its_example_fits() {
        for (i, op) in OPS.iter().enumerate() {
            assert!(OPS[i + 1..].iter().all(|o| o.name != op.name), "{} is there twice", op.name);
            let example: Value = serde_json::from_str(op.example).unwrap_or_else(|e| panic!("{}: {e}", op.name));
            assert_eq!(example["do"], op.name);
            if let Err(e) = op.check(example.as_object().unwrap()) {
                panic!("{}: {}", op.name, e.message);
            }
        }
    }

    #[test]
    fn inputs_are_checked_and_the_answer_says_what_is_allowed() {
        let wrong = |name, request| check(name, request).err().expect("it does not fit");
        let speed = wrong("song.set_speed", json!({ "percent": 400 }));
        assert_eq!(speed.code, "bad_value");
        assert!(speed.message.contains("25 to 200"), "{}", speed.message);
        assert!(wrong("song.set_speed", json!({})).message.contains("needs percent"));
        assert!(wrong("song.set_speed", json!({ "speed": 70 })).message.contains("It takes: percent"));
        assert!(wrong("song.set_speed", json!({ "percent": "70" })).message.contains("a number"));
        assert_eq!(wrong("marker.add", json!({ "at": -1 })).code, "bad_value");
        assert_eq!(wrong("marker.add", json!({ "at": { "bar": 0 } })).code, "bad_value");
        assert_eq!(wrong("marker.add", json!({ "at": { "bar": 2, "tick": 3 } })).code, "bad_value");
        assert_eq!(wrong("song.rename_loop", json!({ "name": "  " })).code, "bad_value");
        assert_eq!(wrong("song.rename_loop", json!({ "name": "a\u{7}b" })).code, "bad_value");
        assert_eq!(wrong("project.read", json!({ "project": "C:\\a.wren", "parts": ["sound"] })).code, "bad_value");
    }

    #[test]
    fn values_that_mean_the_same_are_taken() {
        let args = check("export.start", json!({ "project": "C:\\a.wren", "bits": 24, "type": "WAV", "sample_rate": 44100.0 })).unwrap();
        assert_eq!((args.text("bits"), args.text("type")), (Some("24"), Some("wav")));
        assert_eq!(args.whole("sample_rate"), Some(44_100));
        let args = check("marker.add", json!({ "at": { "bar": 9 }, "name": null })).unwrap();
        assert_eq!(args.when("at"), Some(When::Bar { bar: 9.0, beat: 1.0 }));
        assert!(!args.has("name"), "null is the same as leaving it out");
    }
}
