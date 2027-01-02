use crate::automation::Envelope;
use crate::blob::Blob;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Bumped only when an older build could no longer read a newer file correctly.
/// Version 2 added plugin settings ([`FxSlot::state`]), version 3 routing
/// between tracks ([`Track::output`], [`Track::sends`], [`FxSlot::sidechain`]),
/// version 4 takes ([`Track::takes`]) and automation ([`Track::automation`]),
/// version 5 a song to practise ([`Project::song`]), version 6 more than 12
/// loops in it, a sampler's sound ([`FxSlot::sample`]) or a MIDI item's pedal,
/// bend and controllers ([`Clip::controls`]), version 7 a MIDI item that plays
/// a note held over its start ([`Clip::plays_held_notes`]), aftertouch or a
/// program change ([`Project::needs_format_7`]).
/// A project is written in the oldest version that holds what it uses, so
/// older builds can open it when nothing would be lost.
pub const FORMAT_VERSION: u32 = 7;

/// Faders at or below this level are treated as silent.
pub const MIN_VOLUME_DB: f32 = -90.0;
pub const MAX_VOLUME_DB: f32 = 12.0;
/// The most an item's own volume can be raised.
pub const MAX_CLIP_GAIN_DB: f32 = 24.0;

/// Shortest clip an edit can produce, in seconds.
pub const MIN_CLIP_LENGTH: f64 = 0.001;

/// How much slower or faster a clip can play than its file.
pub const MIN_CLIP_SPEED: f64 = 0.25;
pub const MAX_CLIP_SPEED: f64 = 4.0;
/// How far a clip's pitch can be moved, in semitones either way.
pub const MAX_CLIP_PITCH: f64 = 24.0;

pub const MIN_TEMPO_BPM: f64 = 20.0;
pub const MAX_TEMPO_BPM: f64 = 400.0;

macro_rules! id_type {
    ($($name:ident),+) => {$(
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);
    )+};
}
id_type!(TrackId, ClipId, MediaId, FxId, MarkerId);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub format_version: u32,
    pub tempo_bpm: f64,
    pub time_signature: TimeSignature,
    pub media: Vec<Media>,
    pub tracks: Vec<Track>,
    pub master: Bus,
    pub loop_region: Option<Region>,
    pub loop_enabled: bool,
    pub markers: Vec<Marker>,
    /// The song on the Practice screen, with its loops. See [`crate::song`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub song: Option<PracticeSong>,
    /// Automation points move with the items over them. Off unless chosen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub automation_follows_items: bool,
    /// Tracks recorded together, whose takes are comped together. Needs format 7.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub take_groups: Vec<Vec<TrackId>>,
    /// The user's own instrument sounds that its instruments use, so that they
    /// keep their names on a computer that does not have them. Needs format 7.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<SavedSound>,
    /// Where the tempo changes from `tempo_bpm`. Needs format 7. See [`crate::tempo`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tempo_changes: Vec<crate::TempoChange>,
    /// Where the time signature changes from `time_signature`. Needs format 7.
    /// See [`crate::meter`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub signature_changes: Vec<crate::SignatureChange>,
    /// Source of every id in the project. It only ever grows, so an id is never
    /// reused for a different object, not even after undo.
    pub(crate) next_id: u64,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            format_version: FORMAT_VERSION,
            tempo_bpm: 120.0,
            time_signature: TimeSignature::default(),
            media: Vec::new(),
            tracks: Vec::new(),
            master: Bus::default(),
            loop_region: None,
            loop_enabled: false,
            markers: Vec::new(),
            song: None,
            automation_follows_items: false,
            take_groups: Vec::new(),
            sounds: Vec::new(),
            tempo_changes: Vec::new(),
            signature_changes: Vec::new(),
            next_id: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSignature {
    pub numerator: u32,
    pub denominator: u32,
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self { numerator: 4, denominator: 4 }
    }
}

/// An audio file referenced by clips. Sample data is never stored in the project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub id: MediaId,
    /// For a file with more than two channels: mix them all to stereo instead
    /// of playing the first two. Left out of files while it is off, and ignored
    /// by versions of Wren that do not know it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mix_down: bool,
    pub path: PathBuf,
    pub name: String,
    /// Length of the file in seconds.
    pub duration: f64,
    pub channels: u16,
    pub sample_rate: u32,
    /// What was in the file when the project was last saved, to find it again
    /// if it is renamed. Left out of files until there is one, and ignored by
    /// versions of Wren that do not know it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<crate::fingerprint::Fingerprint>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub color: [u8; 3],
    pub volume_db: f32,
    /// -1.0 is hard left, 1.0 is hard right.
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub armed: bool,
    /// Pass the live input through this track while it is armed.
    pub monitor: bool,
    pub input: InputRouting,
    pub fx: Vec<FxSlot>,
    pub clips: Vec<Clip>,
    /// The track this one plays into, which makes that track a bus. `None` is
    /// the master.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<TrackId>,
    /// Copies of this track's sound sent to other tracks as well.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<TrackSend>,
    /// Recordings kept beside what plays, one lane per take. They are never
    /// heard themselves: [`Track::clips`] holds the comp, built from pieces of
    /// them. See [`Project::comp`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<TakeLane>,
    /// Settings that change as the song plays. See [`crate::automation`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<Envelope>,
    /// A folder: the tracks that play into it are shown under it. See
    /// [`crate::folders`]. Older versions ignore it and play the same.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
    /// A folder whose tracks are hidden in the track list.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
    /// The MIDI input whose notes this track hears and records, by name;
    /// `None` is every input. Format 7.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub midi_input: Option<String>,
}

/// One lane of takes under a track. Clips in it do not overlap.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TakeLane {
    pub clips: Vec<Clip>,
}

/// A copy of a track's sound, at its own level, played into another track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackSend {
    pub target: TrackId,
    #[serde(default)]
    pub volume_db: f32,
    /// Taken before the track's fader and pan instead of after them. Mute and
    /// solo still apply.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pre_fader: bool,
    /// -1.0 is hard left. Needs format 7 when not centred.
    #[serde(default, skip_serializing_if = "crate::keys::is_centre")]
    pub pan: f32,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            id: TrackId::default(),
            name: String::new(),
            color: TRACK_COLORS[0],
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            monitor: false,
            input: InputRouting::default(),
            fx: Vec::new(),
            clips: Vec::new(),
            output: None,
            sends: Vec::new(),
            takes: Vec::new(),
            automation: Vec::new(),
            folder: false,
            collapsed: false,
            midi_input: None,
        }
    }
}

pub const TRACK_COLORS: [[u8; 3]; 8] = [
    [88, 148, 196],
    [104, 168, 118],
    [196, 150, 84],
    [172, 112, 168],
    [196, 104, 104],
    [92, 166, 166],
    [142, 134, 196],
    [164, 164, 96],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum InputRouting {
    /// One hardware input, recorded as a mono file.
    Mono { channel: u16 },
    /// Two adjacent hardware inputs, recorded as a stereo file.
    Stereo { first_channel: u16 },
}

impl Default for InputRouting {
    fn default() -> Self {
        InputRouting::Mono { channel: 0 }
    }
}

/// The master bus.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bus {
    pub volume_db: f32,
    pub fx: Vec<FxSlot>,
    /// The master's volume and effect settings that change as the song plays.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<Envelope>,
}

/// A window onto a source, placed on the timeline. Editing a clip never touches
/// the underlying file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub name: String,
    /// Position on the timeline.
    pub start: f64,
    pub length: f64,
    /// Where in the source the clip begins.
    #[serde(default)]
    pub offset: f64,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
    /// How fast the file plays: 2 is twice as fast. The pitch stays the same.
    #[serde(default = "normal_speed", skip_serializing_if = "is_normal_speed")]
    pub speed: f64,
    /// Semitones the pitch is moved by, without changing the speed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pitch: f64,
    /// Stretch only this stretch of the file, `(from, to)` in the file's own
    /// seconds, instead of all of it. It must hold everything the clip plays.
    /// A long song is then ready after a moment, not after all of it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<(f64, f64)>,
    /// A MIDI item's notes, in order of start. Empty for audio.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<crate::midi::Note>,
    /// A MIDI item's sustain pedal, pitch bend and controllers, in order of
    /// time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<crate::midi::Control>,
    /// A MIDI item plays a note that starts before its start and is still
    /// held there, from its start. Items from before Wren 0.12 do not, so
    /// that they sound as they did. See [`Clip::heard_notes`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plays_held_notes: bool,
    /// A MIDI item's fades make the notes in them softer. Items from before
    /// Wren 0.12 kept fades they did not play, so they leave them unheard.
    /// Format 7. See [`Clip::heard_notes`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fades_notes: bool,
    /// Places in an audio item's file pinned to places in the item, in order.
    /// Format 7. See [`crate::stretch_markers`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stretch_markers: Vec<crate::StretchMarker>,
    /// Keeps its beats when the tempo changes. Format 7. See
    /// [`crate::follow_tempo`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follows_tempo: bool,
    pub source: ClipSource,
}

fn normal_speed() -> f64 {
    1.0
}

fn is_normal_speed(speed: &f64) -> bool {
    *speed == 1.0
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

impl Clip {
    pub fn end(&self) -> f64 {
        self.start + self.length
    }

    /// Whether the clip plays a stretched or pitch-shifted copy of its file.
    pub fn is_stretched(&self) -> bool {
        self.speed != 1.0 || self.pitch != 0.0 || !self.stretch_markers.is_empty()
    }

    /// The place in the file heard at timeline position `time`.
    pub fn source_time(&self, time: f64) -> f64 {
        if !self.stretch_markers.is_empty() {
            return self.marked_source_time(time);
        }
        self.offset + (time - self.start) * self.speed
    }

    /// Where on the timeline the place `source` in the file, or in a MIDI
    /// item's own time, is heard.
    pub fn timeline_time(&self, source: f64) -> f64 {
        if !self.stretch_markers.is_empty() {
            return self.marked_timeline_time(source);
        }
        self.start + (source - self.offset) / self.speed
    }

    /// How much of the file the clip plays.
    pub fn source_length(&self) -> f64 {
        if !self.stretch_markers.is_empty() {
            return self.source_time(self.end()) - self.offset;
        }
        self.length * self.speed
    }

    /// Where the clip's stretched copy begins in the file: the start of its
    /// `part`, or the start of the file.
    pub fn copy_from(&self) -> f64 {
        if self.is_stretched() { self.part.map_or(0.0, |(from, _)| from) } else { 0.0 }
    }

    /// Gives up `part` if the clip now plays something outside it.
    pub fn fit_part(&mut self) {
        if let Some((from, to)) = self.part {
            let (a, b) = (self.offset, self.offset + self.source_length());
            if a < from - 1.0e-6 || b > to + 1.0e-6 {
                self.part = None;
            }
        }
    }
}

/// The song on the Practice screen: one file, its loops and the speed it plays
/// at. The song plays as one clip on its own track, which the Practice screen
/// keeps in step with this (see [`crate::song`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PracticeSong {
    pub media: MediaId,
    /// The track the song plays on.
    pub track: TrackId,
    /// The song's clip on that track.
    pub clip: ClipId,
    /// How fast it plays: 1 is the original speed, 0.7 is 70 percent. The
    /// pitch stays the same.
    pub speed: f64,
    /// At least one.
    pub loops: Vec<SongLoop>,
    /// The loop that plays: an index into `loops`.
    pub current: usize,
    /// Speeds the loop up as it plays. Builds before 0.9 ignore it, which
    /// changes nothing that plays.
    #[serde(default, skip_serializing_if = "SongTrainer::is_default")]
    pub trainer: SongTrainer,
}

/// The song's Speed Trainer: from `from` to `to` (shares of the song's own
/// speed), `step` at a time, every `every` times round the loop.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SongTrainer {
    pub enabled: bool,
    pub from: f64,
    pub to: f64,
    pub step: f64,
    pub every: u32,
}

impl Default for SongTrainer {
    fn default() -> Self {
        SongTrainer { enabled: false, from: 0.6, to: 1.0, step: 0.05, every: 2 }
    }
}

impl SongTrainer {
    pub fn is_default(&self) -> bool {
        *self == SongTrainer::default()
    }
}

/// A named stretch of the song, in the file's own seconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SongLoop {
    pub name: String,
    pub start: f64,
    pub end: f64,
}

/// What a clip plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClipSource {
    Audio { media: MediaId },
    /// The clip's own notes, played by the track's instrument.
    Midi,
}

impl ClipSource {
    pub fn media(&self) -> Option<MediaId> {
        match self {
            ClipSource::Audio { media } => Some(*media),
            ClipSource::Midi => None,
        }
    }
}

/// One effect in a chain. The effect is identified by a string and its
/// parameters by name, so the model does not depend on the DSP code and an
/// effect this build does not know about survives a load/save round trip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FxSlot {
    pub id: FxId,
    pub kind: String,
    #[serde(default)]
    pub bypass: bool,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    /// What a plugin saves for itself. Built-in effects keep everything in
    /// `params` and leave this empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Blob>,
    /// A plugin's display name, so it can be named on a computer that does not
    /// have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The track whose sound drives this effect (its sidechain or key input).
    /// The key is taken after that track's effects and before its fader, pan,
    /// mute and solo, so a muted track can still drive it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<TrackId>,
    /// Where the key is taken and whether it is lined up. Needs format 7
    /// unless as before.
    #[serde(default, skip_serializing_if = "crate::KeyOptions::is_old")]
    pub key: crate::KeyOptions,
    /// An instrument, which plays the track's notes. Only ever the first
    /// effect on a track.
    #[serde(default, skip_serializing_if = "is_false")]
    pub instrument: bool,
    /// The sound a sampler plays: one of the project's files, so that it is
    /// copied in, found again and kept like any other. Needs format 6.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<MediaId>,
    /// A sampler's files when it has several, or one with a loop, each with
    /// the keys and velocities that play it. When there are any, they take
    /// the place of `sample`. Like it, each is one of the project's files.
    /// Needs format 7.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<SampleZone>,
}

impl FxSlot {
    /// The project's files that this sampler plays.
    pub fn sample_media(&self) -> impl Iterator<Item = MediaId> + '_ {
        self.sample.into_iter().chain(self.zones.iter().map(|z| z.media))
    }
}

/// One of a sampler's files, with the keys and velocities that play it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SampleZone {
    pub media: MediaId,
    /// The key that plays the file as it was recorded.
    pub root: u8,
    /// The lowest and highest key, and velocity, that play it.
    pub keys: (u8, u8),
    pub velocities: (u8, u8),
    /// Where it loops while a note sounds, from and to, in seconds of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looped: Option<[f64; 2]>,
}

/// A sound the user saved for a built-in instrument: its settings by name, as
/// in [`FxSlot::params`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedSound {
    /// The instrument it is for, such as `synth`.
    pub kind: String,
    pub name: String,
    pub params: BTreeMap<String, f32>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Project {
    /// True if `kind` names a hosted plugin (`format:id`) rather than a
    /// built-in effect.
    pub fn is_plugin_kind(kind: &str) -> bool {
        kind.contains(':')
    }

    /// Every effect slot, on the tracks and then on the master bus.
    pub fn fx_slots(&self) -> impl Iterator<Item = &FxSlot> {
        self.tracks.iter().flat_map(|t| &t.fx).chain(&self.master.fx)
    }

    pub fn fx_slots_mut(&mut self) -> impl Iterator<Item = &mut FxSlot> {
        self.tracks.iter_mut().flat_map(|t| &mut t.fx).chain(&mut self.master.fx)
    }

    pub fn fx_slot(&self, id: FxId) -> Option<&FxSlot> {
        self.fx_slots().find(|f| f.id == id)
    }

    pub fn fx_slot_mut(&mut self, id: FxId) -> Option<&mut FxSlot> {
        self.fx_slots_mut().find(|f| f.id == id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: MarkerId,
    pub position: f64,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub start: f64,
    pub end: f64,
}

impl Region {
    /// A region from two points in either order, clamped to the timeline.
    pub fn new(a: f64, b: f64) -> Self {
        let (a, b) = (a.max(0.0), b.max(0.0));
        Self { start: a.min(b), end: a.max(b) }
    }

    pub fn length(&self) -> f64 {
        self.end - self.start
    }
}
