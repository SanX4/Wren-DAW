//! MIDI items: notes that an instrument on the track plays, with the sustain
//! pedal, pitch bend and controllers played along with them.
//!
//! A MIDI item is a clip whose source is [`ClipSource::Midi`]. Its notes are
//! kept in [`Clip::notes`], timed in the item's own time like the audio of an
//! audio item: a note at `start` is heard at `clip.start + start - clip.offset`,
//! and only while it is inside the item. A note that starts before the item's
//! start and is still held there is heard from the start, in items that
//! [`Clip::plays_held_notes`]: every item made since Wren 0.12. The instrument
//! is the first effect on the track, marked [`FxSlot::instrument`].

use crate::model::*;
use serde::{Deserialize, Serialize};

/// Shortest note, in seconds.
pub const MIN_NOTE_LENGTH: f64 = 0.001;
/// Length of a new, empty MIDI item: two bars of 4/4 at the project's tempo.
pub const NEW_MIDI_BEATS: f64 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// MIDI note number: 60 is middle C.
    pub pitch: u8,
    /// How hard it is played, 1 to 127.
    pub velocity: u8,
    /// In the item's own time, in seconds.
    pub start: f64,
    pub length: f64,
}

impl Note {
    pub fn end(&self) -> f64 {
        self.start + self.length
    }

    /// Kept in range: pitch 0 to 127, velocity 1 to 127, times finite.
    pub fn sanitized(mut self) -> Option<Note> {
        if !self.start.is_finite() || !self.length.is_finite() {
            return None;
        }
        self.pitch = self.pitch.min(127);
        self.velocity = self.velocity.clamp(1, 127);
        self.start = self.start.max(0.0);
        self.length = self.length.max(MIN_NOTE_LENGTH);
        Some(self)
    }
}

/// Pitch bend's number among the [`Control`]s. 0 to 127 are MIDI controllers.
pub const PITCH_BEND: u8 = 128;
/// Channel aftertouch: how hard keys are pressed down once they are down.
pub const CHANNEL_PRESSURE: u8 = 129;
/// A program change: which of its sounds an instrument plays.
pub const PROGRAM: u8 = 130;
/// Key aftertouch, the same for one key. Its value holds the key too: see
/// [`key_pressure`].
pub const KEY_PRESSURE: u8 = 131;
/// How many control numbers there are.
pub const CONTROL_NUMBERS: usize = KEY_PRESSURE as usize + 1;
/// The controller numbers the program itself knows.
pub const MOD_WHEEL: u8 = 1;
pub const EXPRESSION: u8 = 11;
pub const SUSTAIN_PEDAL: u8 = 64;
/// Pitch bend with the wheel let go. It goes from 0 to 16383.
pub const BEND_CENTRE: u16 = 8192;

/// The value of a [`KEY_PRESSURE`] control: the key and how hard it is
/// pressed, each 0 to 127.
pub fn key_pressure(key: u8, pressure: u8) -> u16 {
    u16::from(key & 0x7F) << 7 | u16::from(pressure & 0x7F)
}

/// The sustain pedal, the pitch wheel or another controller moved to a value.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Control {
    /// In the item's own time, in seconds.
    pub time: f64,
    /// A MIDI controller, 0 to 127, [`PITCH_BEND`], [`CHANNEL_PRESSURE`],
    /// [`PROGRAM`] or [`KEY_PRESSURE`].
    pub number: u8,
    /// 0 to 127, or 0 to 16383 for pitch bend and key pressure.
    pub value: u16,
}

impl Control {
    /// The value of a controller nobody is touching, for those that change how
    /// notes sound. Others keep whatever they were last set to.
    pub fn rest(number: u8) -> Option<u16> {
        match number {
            MOD_WHEEL | SUSTAIN_PEDAL | CHANNEL_PRESSURE => Some(0),
            EXPRESSION => Some(127),
            PITCH_BEND => Some(BEND_CENTRE),
            _ => None,
        }
    }

    /// Kept in range. `None` for a time or number that means nothing.
    pub fn sanitized(mut self) -> Option<Control> {
        if !self.time.is_finite() || usize::from(self.number) >= CONTROL_NUMBERS {
            return None;
        }
        self.time = self.time.max(0.0);
        self.value = self.value.min(if matches!(self.number, PITCH_BEND | KEY_PRESSURE) { 16383 } else { 127 });
        Some(self)
    }

    /// The MIDI message on channel 1 that says this.
    /// A message of two bytes has a third that is 0.
    pub fn message(&self) -> [u8; 3] {
        let (low, high) = ((self.value & 0x7F) as u8, (self.value >> 7 & 0x7F) as u8);
        match self.number {
            PITCH_BEND => [0xE0, low, high],
            CHANNEL_PRESSURE => [0xD0, low, 0],
            PROGRAM => [0xC0, low, 0],
            KEY_PRESSURE => [0xA0, high, low],
            number => [0xB0, number & 0x7F, low],
        }
    }

    /// What a controller, pitch bend, aftertouch or program change message
    /// says, on any channel.
    pub fn from_message([status, first, second]: [u8; 3], time: f64) -> Option<Control> {
        let (first, second) = (first & 0x7F, second & 0x7F);
        let (number, value) = match status & 0xF0 {
            0xB0 => (first, u16::from(second)),
            0xE0 => (PITCH_BEND, u16::from(second) << 7 | u16::from(first)),
            0xD0 => (CHANNEL_PRESSURE, u16::from(first)),
            0xC0 => (PROGRAM, u16::from(first)),
            0xA0 => (KEY_PRESSURE, key_pressure(first, second)),
            _ => return None,
        };
        Some(Control { time, number, value })
    }
}

/// Controls in order of time, as they are kept. Those at one time keep their
/// order: a pedal lifted and pressed again at once must stay that way round.
pub fn sort_controls(controls: &mut [Control]) {
    controls.sort_by(|a, b| a.time.total_cmp(&b.time));
}

/// A control as it is heard, at a time on the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeardControl {
    pub at: f64,
    pub control: Control,
    /// The item is over, and the control goes back to rest.
    pub reset: bool,
}

/// Notes in order of start, then pitch, as they are kept.
pub fn sort_notes(notes: &mut [Note]) {
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
}

/// The name of a MIDI note: 60 is "C4".
pub fn note_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[usize::from(pitch % 12)], i32::from(pitch / 12) - 1)
}

/// Notes from note-on and note-off events in time order, each as `(time,
/// pitch, velocity)` with velocity 0 for an off. A note still held at `end`,
/// or let go at an earlier time than it began (round a loop), ends at `end`.
pub fn pair_notes(events: &[(f64, u8, u8)], end: f64) -> Vec<Note> {
    let mut held: [Option<(f64, u8)>; 128] = [None; 128];
    let mut notes = Vec::new();
    let note = |pitch: usize, on: f64, velocity: u8, off: f64| Note {
        pitch: pitch as u8,
        velocity: velocity.clamp(1, 127),
        start: on,
        length: (off - on).max(MIN_NOTE_LENGTH),
    };
    for &(time, pitch, velocity) in events {
        let pitch = usize::from(pitch.min(127));
        // A second note on while one is held ends the first.
        if let Some((on, v)) = held[pitch].take() {
            notes.push(note(pitch, on, v, if time >= on { time } else { end }));
        }
        if velocity > 0 {
            held[pitch] = Some((time, velocity));
        }
    }
    for (pitch, held) in held.iter().enumerate() {
        if let Some((on, v)) = *held {
            notes.push(note(pitch, on, v, end.max(on)));
        }
    }
    sort_notes(&mut notes);
    notes
}

impl Clip {
    pub fn is_midi(&self) -> bool {
        matches!(self.source, ClipSource::Midi)
    }

    /// The notes that are heard, with their start and end on the timeline,
    /// cut to the item's edges. A note that begins before the item's start is
    /// heard from there if the item [`Clip::plays_held_notes`], and not at all
    /// otherwise. At another speed the notes are as much faster or slower, and
    /// if the item [`Clip::fades_notes`], a note that starts in a fade is as
    /// much softer.
    pub fn heard_notes(&self) -> impl Iterator<Item = (Note, f64, f64)> + '_ {
        let (from, to) = (self.offset, self.offset + self.source_length());
        let held = self.plays_held_notes;
        let heard = move |n: &&Note| n.start < to && (n.start >= from || held && n.end() > from);
        self.notes.iter().filter(heard).map(move |n| {
            let (on, off) = if self.speed == 1.0 {
                // As always, so items at normal speed play to the sample as before.
                (self.start + (n.start.max(from) - self.offset), self.start + (n.end().min(to) - self.offset))
            } else {
                (self.timeline_time(n.start.max(from)), self.timeline_time(n.end().min(to)))
            };
            let velocity = if self.fades_notes { self.faded_velocity(n.velocity, on) } else { n.velocity };
            (Note { velocity, ..*n }, on, off)
        })
    }

    /// `velocity` lowered by the item's fades at `at` on the timeline, as its
    /// sound would be: in proportion, and never below 1.
    fn faded_velocity(&self, velocity: u8, at: f64) -> u8 {
        let mut gain = 1.0;
        let from_start = at - self.start;
        if from_start < self.fade_in {
            gain *= from_start.max(0.0) / self.fade_in;
        }
        let to_end = self.end() - at;
        if to_end < self.fade_out {
            gain *= to_end.max(0.0) / self.fade_out;
        }
        ((f64::from(velocity) * gain).round() as u8).clamp(1, 127)
    }

    /// Whether a note held over the item's start is heard from there.
    pub fn holds_notes_over_start(&self) -> bool {
        self.notes.iter().any(|n| n.start < self.offset && n.end() > self.offset)
    }

    /// The controls that are heard. What was set before the part of the item
    /// that plays is set at its start, and what is still held at its end (the
    /// pedal, a bent wheel) is let go there. Key pressure before the start is
    /// left there, with the notes it belonged to.
    pub fn heard_controls(&self) -> Vec<HeardControl> {
        if self.controls.is_empty() {
            return Vec::new();
        }
        let (from, to) = (self.offset, self.offset + self.source_length());
        // The last value of each number, to set at the start and end with.
        let mut held: [Option<Control>; CONTROL_NUMBERS] = [None; CONTROL_NUMBERS];
        let first = self.controls.partition_point(|c| c.time <= from);
        for control in self.controls[..first].iter().filter(|c| c.number != KEY_PRESSURE) {
            if let Some(slot) = held.get_mut(usize::from(control.number)) {
                *slot = Some(*control);
            }
        }
        let at = |control: Control, at: f64, reset: bool| HeardControl { at, control, reset };
        let mut heard: Vec<HeardControl> = held.iter().flatten().map(|&c| at(c, self.start, false)).collect();
        for control in self.controls[first..].iter().take_while(|c| c.time < to) {
            if let Some(slot) = held.get_mut(usize::from(control.number)) {
                *slot = Some(*control);
            }
            let when = if self.speed == 1.0 { self.start + (control.time - self.offset) } else { self.timeline_time(control.time) };
            heard.push(at(*control, when, false));
        }
        for control in held.iter().flatten().filter(|c| c.number != KEY_PRESSURE) {
            if let Some(rest) = Control::rest(control.number).filter(|&rest| rest != control.value) {
                heard.push(at(Control { value: rest, ..*control }, self.start + self.length, true));
            }
        }
        heard
    }
}

impl Track {
    /// Whether the track's first effect is an instrument, which plays its notes.
    pub fn has_instrument(&self) -> bool {
        self.fx.first().is_some_and(|f| f.instrument)
    }
}

impl Project {
    /// A new, empty MIDI item on `track`, two bars long.
    pub fn add_midi_clip(&mut self, track: TrackId, start: f64) -> Option<ClipId> {
        self.track(track)?;
        let length = if self.has_tempo_changes() {
            let map = self.tempo_map();
            map.seconds_at(map.quarters_at(start) + NEW_MIDI_BEATS) - start
        } else {
            NEW_MIDI_BEATS * 60.0 / self.tempo_bpm.max(1.0)
        };
        self.add_midi_clip_with(track, start, length, "MIDI".into(), Vec::new())
    }

    /// A MIDI item holding `notes`, which are sanitized and sorted.
    pub fn add_midi_clip_with(&mut self, track: TrackId, start: f64, length: f64, name: String, notes: Vec<Note>) -> Option<ClipId> {
        self.track(track)?;
        let id = ClipId(self.alloc_id());
        let mut notes: Vec<Note> = notes.into_iter().filter_map(Note::sanitized).collect();
        sort_notes(&mut notes);
        let clip = Clip {
            id,
            name,
            start: start.max(0.0),
            length: length.max(MIN_CLIP_LENGTH),
            offset: 0.0,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            speed: 1.0,
            pitch: 0.0,
            part: None,
            notes,
            controls: Vec::new(),
            plays_held_notes: true,
            fades_notes: false,
            stretch_markers: Vec::new(),
            follows_tempo: false,
            source: ClipSource::Midi,
        };
        self.track_mut(track)?.clips.push(clip);
        Some(id)
    }

    /// Replaces a MIDI item's notes. They are sanitized and sorted.
    pub fn set_notes(&mut self, clip: ClipId, notes: Vec<Note>) -> bool {
        let Some(clip) = self.clip_mut(clip).filter(|c| c.is_midi()) else { return false };
        let mut notes: Vec<Note> = notes.into_iter().filter_map(Note::sanitized).collect();
        sort_notes(&mut notes);
        clip.notes = notes;
        true
    }

    /// Replaces a MIDI item's controls. They are sanitized and sorted.
    pub fn set_controls(&mut self, clip: ClipId, controls: Vec<Control>) -> bool {
        let Some(clip) = self.clip_mut(clip).filter(|c| c.is_midi()) else { return false };
        let mut controls: Vec<Control> = controls.into_iter().filter_map(Control::sanitized).collect();
        sort_controls(&mut controls);
        clip.controls = controls;
        true
    }

    /// Whether a build that reads up to format 6 would play or keep this
    /// project differently: a MIDI item plays a note held over its start, or
    /// holds aftertouch or a program change; or its automation uses something
    /// new ([`Project::automation_needs_format_7`]).
    pub fn needs_format_7(&self) -> bool {
        let midi = self.tracks.iter().flat_map(|t| &t.clips).any(|c| {
            (c.plays_held_notes && c.holds_notes_over_start())
                || c.controls.iter().any(|k| matches!(k.number, CHANNEL_PRESSURE | PROGRAM | KEY_PRESSURE))
        });
        midi
            || self.automation_needs_format_7()
            || self.take_groups_need_format_7()
            || self.keys_need_format_7()
            || self.song_needs_format_7()
            || self.plugin_automation_needs_format_7()
            || !self.sounds.is_empty()
            || self.tracks.iter().any(plays_differently_before_7)
            || self.fx_slots().any(|f| !f.zones.is_empty())
            || self.has_tempo_changes()
            || self.tracks.iter().any(|t| t.midi_input.is_some())
            || self.tracks.iter().flat_map(|t| &t.clips).any(|c| c.is_midi() && (c.speed != 1.0 || c.fades_notes))
            || self.tracks.iter().flat_map(|t| t.clips.iter().chain(t.takes.iter().flat_map(|l| &l.clips))).any(|c| !c.stretch_markers.is_empty())
            || self.has_items_following_tempo()
    }

    /// Whether any MIDI item moves the pedal, the pitch wheel or a controller.
    pub fn has_controls(&self) -> bool {
        self.tracks.iter().flat_map(|t| &t.clips).any(|c| !c.controls.is_empty())
    }

    pub fn has_midi(&self) -> bool {
        self.tracks.iter().flat_map(|t| &t.clips).any(Clip::is_midi)
    }

    /// Makes `kind` the track's instrument: the first effect, replacing the
    /// instrument it had. `name` is a plugin's display name.
    pub fn set_instrument(&mut self, track: TrackId, kind: &str, name: Option<String>) -> Option<FxId> {
        self.track(track)?;
        let id = FxId(self.alloc_id());
        let slot = FxSlot {
            id,
            kind: kind.to_string(),
            bypass: false,
            params: Default::default(),
            state: None,
            name,
            sidechain: None,
            key: Default::default(),
            instrument: true,
            sample: None,
            zones: Vec::new(),
        };
        let t = self.track_mut(track)?;
        if t.has_instrument() {
            t.fx[0] = slot;
        } else {
            t.fx.insert(0, slot);
        }
        self.drop_stale_automation();
        Some(id)
    }

    /// Takes the instrument off a track. Its notes then make no sound.
    pub fn remove_instrument(&mut self, track: TrackId) {
        if let Some(t) = self.track_mut(track).filter(|t| t.has_instrument()) {
            t.fx.remove(0);
        }
        self.drop_stale_automation();
    }
}

/// Whether a built-in instrument on `track` would play its items differently
/// in a build from before format 7: one that bends further or closer than two
/// semitones, or that follows controllers those builds ignore.
fn plays_differently_before_7(track: &Track) -> bool {
    let Some(slot) = track.fx.first().filter(|f| f.instrument) else { return false };
    let controls = || track.clips.iter().flat_map(|c| &c.controls);
    let bend_range = slot.params.get("bend_range").copied().unwrap_or(2.0);
    let bends = bend_range != 2.0 && controls().any(|k| k.number == PITCH_BEND);
    // Controllers the synth always followed are left out of its list.
    let new: &[u8] = match slot.kind.as_str() {
        "synth" => &[7, 10],
        "sampler" => &[1, 7, 10, 11],
        _ => return false,
    };
    let follows = slot.params.get("controllers").is_some_and(|&on| on >= 0.5);
    let ignored_before = |number: u8| new.contains(&number) || matches!(number, CHANNEL_PRESSURE | KEY_PRESSURE);
    let followed = follows && controls().any(|k| ignored_before(k.number));
    bends || followed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(pitch: u8, start: f64, length: f64) -> Note {
        Note { pitch, velocity: 100, start, length }
    }

    #[test]
    fn a_new_midi_item_is_two_bars_and_keeps_its_notes_in_order() {
        let mut p = Project::default();
        let t = p.add_track("Keys");
        let c = p.add_midi_clip(t, 1.0).unwrap();
        let clip = p.clip(c).unwrap();
        assert!(clip.is_midi() && clip.notes.is_empty());
        assert_eq!((clip.start, clip.length), (1.0, 4.0), "8 beats at 120 BPM");
        assert_eq!(clip.source.media(), None);
        // From 2 s: four quarters at 120 BPM (2 s), then four at 60 (4 s).
        let mut slowing = Project::default();
        let t2 = slowing.add_track("Keys");
        slowing.put_tempo_change(8.0, 60.0);
        let c2 = slowing.add_midi_clip(t2, 2.0).unwrap();
        assert_eq!(slowing.clip(c2).unwrap().length, 6.0);

        let bad = Note { pitch: 200, velocity: 0, start: -1.0, length: 0.0 };
        assert!(p.set_notes(c, vec![note(64, 1.0, 0.5), note(60, 1.0, 0.5), note(67, 0.0, 1.0), bad]));
        let notes = &p.clip(c).unwrap().notes;
        assert_eq!(notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), [67, 127, 60, 64]);
        assert_eq!((notes[1].velocity, notes[1].start, notes[1].length), (1, 0.0, MIN_NOTE_LENGTH));
        assert!(p.has_midi());
    }

    #[test]
    fn only_notes_inside_the_item_are_heard_and_they_are_cut_at_its_end() {
        let mut p = Project::default();
        let t = p.add_track("");
        let c = p.add_midi_clip_with(t, 10.0, 2.0, "m".into(), vec![note(60, 0.0, 1.0), note(62, 1.5, 3.0), note(64, 2.5, 0.5)]).unwrap();
        let heard: Vec<(u8, f64, f64)> = p.clip(c).unwrap().heard_notes().map(|(n, on, off)| (n.pitch, on, off)).collect();
        assert_eq!(heard, [(60, 10.0, 11.0), (62, 11.5, 12.0)]);

        // Splitting keeps every note where it was.
        let right = p.split_clip(c, 11.0).unwrap();
        let heard: Vec<(u8, f64, f64)> = p.clip(right).unwrap().heard_notes().map(|(n, on, off)| (n.pitch, on, off)).collect();
        assert_eq!(heard, [(62, 11.5, 12.0)], "a note begun in the left half is not heard in the right");
        let left: Vec<f64> = p.clip(c).unwrap().heard_notes().map(|(_, _, off)| off).collect();
        assert_eq!(left, [11.0]);
    }

    #[test]
    fn the_instrument_is_always_the_first_effect() {
        let mut p = Project::default();
        let t = p.add_track("");
        let reverb = p.add_fx(Some(t), "reverb", Default::default()).unwrap();
        assert!(!p.track(t).unwrap().has_instrument());
        let synth = p.set_instrument(t, "synth", None).unwrap();
        let track = p.track(t).unwrap();
        assert!(track.has_instrument());
        assert_eq!(track.fx.iter().map(|f| f.id).collect::<Vec<_>>(), [synth, reverb]);

        let other = p.set_instrument(t, "clap:some.synth", Some("Some Synth".into())).unwrap();
        assert_eq!(p.track(t).unwrap().fx.len(), 2, "it replaces the old one");
        p.move_fx(Some(t), reverb, 0);
        assert_eq!(p.track(t).unwrap().fx[0].id, other, "nothing goes in front of it");
        p.remove_instrument(t);
        assert_eq!(p.track(t).unwrap().fx.iter().map(|f| f.id).collect::<Vec<_>>(), [reverb]);
    }

    #[test]
    fn midi_items_are_stretched_but_not_pitched() {
        let mut p = Project::default();
        let t = p.add_track("");
        let c = p.add_midi_clip_with(t, 10.0, 2.0, "m".into(), vec![note(60, 0.0, 1.0), note(62, 1.5, 0.4)]).unwrap();
        assert!(p.set_controls(c, vec![Control { time: 1.0, number: SUSTAIN_PEDAL, value: 127 }]));
        assert!(!p.needs_format_7() || p.has_tempo_changes());
        assert!(p.set_clip_speed(c, 0.5));
        assert!(!p.set_clip_pitch(c, 3.0));
        let clip = p.clip(c).unwrap();
        assert_eq!(clip.length, 4.0, "half as fast is twice as long");
        let heard: Vec<(u8, f64, f64)> = clip.heard_notes().map(|(n, on, off)| (n.pitch, on, off)).collect();
        assert_eq!(heard, [(60, 10.0, 12.0), (62, 13.0, 13.8)]);
        let pedal: Vec<f64> = clip.heard_controls().iter().map(|h| h.at).collect();
        assert_eq!(pedal, [12.0, 14.0], "pressed in time, and let go at the end");
        assert!(p.needs_format_7(), "older versions play it at normal speed");
    }

    #[test]
    fn a_midi_items_fades_make_its_notes_softer() {
        let mut p = Project::default();
        let t = p.add_track("");
        let notes = vec![note(60, 0.5, 0.2), note(64, 2.0, 0.1), note(62, 3.5, 0.1)];
        let c = p.add_midi_clip_with(t, 10.0, 4.0, "m".into(), notes).unwrap();
        let velocities = |p: &Project| p.clip(c).unwrap().heard_notes().map(|(n, ..)| n.velocity).collect::<Vec<_>>();
        // Fades an older version left on a MIDI item are not heard, as then.
        p.clip_mut(c).unwrap().fade_in = 1.0;
        assert_eq!(velocities(&p), [100, 100, 100]);
        assert!(!p.needs_format_7());

        p.set_clip_fades(c, Some(1.0), Some(1.0));
        assert!(p.clip(c).unwrap().fades_notes);
        assert_eq!(velocities(&p), [50, 100, 50], "halfway through each fade");
        p.set_clip_fades(c, None, Some(0.0));
        p.set_clip_fades(c, Some(4.0), None);
        assert_eq!(velocities(&p)[0], 13);
        assert!(p.needs_format_7());
    }

    #[test]
    fn played_notes_are_paired_into_lengths() {
        let events = [(1.0, 60, 90), (1.5, 64, 80), (2.0, 60, 0), (2.5, 64, 70), (3.0, 64, 0), (3.5, 67, 100), (0.5, 67, 0)];
        let notes = pair_notes(&events, 4.0);
        let found: Vec<(u8, u8, f64, f64)> = notes.iter().map(|n| (n.pitch, n.velocity, n.start, n.end())).collect();
        assert_eq!(
            found,
            [(60, 90, 1.0, 2.0), (64, 80, 1.5, 2.5), (64, 70, 2.5, 3.0), (67, 100, 3.5, 4.0)],
            "a repeated key ends the note before it, and one let go after a loop's wrap ends at the end"
        );
        assert_eq!(pair_notes(&[(1.0, 50, 64)], 3.0)[0].end(), 3.0, "still held when recording stopped");
    }

    #[test]
    fn controls_are_heard_from_the_items_start_and_let_go_at_its_end() {
        let at = |time: f64, number: u8, value: u16| Control { time, number, value };
        let mut p = Project::default();
        let t = p.add_track("");
        let c = p.add_midi_clip_with(t, 10.0, 4.0, "m".into(), Vec::new()).unwrap();
        assert!(p.set_controls(c, vec![
            at(3.0, SUSTAIN_PEDAL, 127),
            at(0.5, 7, 90),
            at(1.0, SUSTAIN_PEDAL, 127),
            at(2.0, PITCH_BEND, 12000),
            at(9.0, SUSTAIN_PEDAL, 0),
        ]));
        p.clip_mut(c).unwrap().offset = 1.5;
        let heard: Vec<(f64, u8, u16, bool)> =
            p.clip(c).unwrap().heard_controls().into_iter().map(|h| (h.at, h.control.number, h.control.value, h.reset)).collect();
        assert_eq!(
            heard,
            [
                // Held or set before the part that plays: so from its start.
                (10.0, 7, 90, false),
                (10.0, SUSTAIN_PEDAL, 127, false),
                (10.5, PITCH_BEND, 12000, false),
                (11.5, SUSTAIN_PEDAL, 127, false),
                // Nothing stays held after the item.
                (14.0, SUSTAIN_PEDAL, 0, true),
                (14.0, PITCH_BEND, BEND_CENTRE, true),
            ]
        );
    }

    #[test]
    fn controls_keep_in_range_and_go_to_midi_and_back() {
        let bad = |number, value| Control { time: -1.0, number, value }.sanitized();
        assert_eq!(bad(64, 500), Some(Control { time: 0.0, number: 64, value: 127 }));
        assert_eq!(bad(PITCH_BEND, 60000), Some(Control { time: 0.0, number: PITCH_BEND, value: 16383 }));
        assert_eq!(bad(200, 1), None, "no such controller");
        assert_eq!(Control { time: f64::NAN, number: 1, value: 1 }.sanitized(), None);

        for (number, value, message) in [(64, 127, [0xB0, 64, 127]), (PITCH_BEND, 8192, [0xE0, 0, 64]), (PITCH_BEND, 16383, [0xE0, 127, 127])] {
            let control = Control { time: 1.0, number, value };
            assert_eq!(control.message(), message);
            assert_eq!(Control::from_message(message, 1.0), Some(control));
        }
        assert_eq!(Control::from_message([0x90, 60, 1], 0.0), None, "a note is not a control");
    }

    #[test]
    fn a_note_held_over_a_new_items_start_is_heard_from_there() {
        let mut p = Project::default();
        let t = p.add_track("");
        let c = p.add_midi_clip_with(t, 10.0, 4.0, "m".into(), vec![note(60, 0.0, 2.0), note(62, 0.25, 0.5)]).unwrap();
        assert!(p.clip(c).unwrap().plays_held_notes, "a new item plays them");
        p.clip_mut(c).unwrap().offset = 0.75;
        let heard: Vec<(u8, f64, f64)> = p.clip(c).unwrap().heard_notes().map(|(n, on, off)| (n.pitch, on, off)).collect();
        assert_eq!(heard, [(60, 10.0, 11.25)], "the long note from the start; the short one ends just as it begins");

        // Split, the note goes on sounding in the right half.
        p.clip_mut(c).unwrap().offset = 0.0;
        let right = p.split_clip(c, 11.0).unwrap();
        let heard: Vec<(u8, f64, f64)> = p.clip(right).unwrap().heard_notes().map(|(n, on, off)| (n.pitch, on, off)).collect();
        assert_eq!(heard, [(60, 11.0, 12.0)]);
    }

    #[test]
    fn an_item_from_an_older_wren_still_leaves_such_a_note_out() {
        let mut p = Project::default();
        let t = p.add_track("");
        let c = p.add_midi_clip_with(t, 10.0, 4.0, "m".into(), vec![note(60, 0.0, 2.0)]).unwrap();
        let clip = p.clip_mut(c).unwrap();
        clip.plays_held_notes = false;
        clip.offset = 0.75;
        assert_eq!(p.clip(c).unwrap().heard_notes().count(), 0);
        assert!(!p.needs_format_7(), "nothing new is used");
        p.clip_mut(c).unwrap().plays_held_notes = true;
        assert!(p.needs_format_7(), "an older build would leave the note out");
        p.clip_mut(c).unwrap().offset = 0.0;
        assert!(!p.needs_format_7(), "no note is held over the start, so it sounds the same anywhere");
    }

    #[test]
    fn aftertouch_and_program_changes_go_to_midi_and_back() {
        let at = |number, value| Control { time: 1.0, number, value };
        for (control, message) in [
            (at(CHANNEL_PRESSURE, 90), [0xD0, 90, 0]),
            (at(PROGRAM, 5), [0xC0, 5, 0]),
            (at(KEY_PRESSURE, key_pressure(61, 70)), [0xA0, 61, 70]),
        ] {
            assert_eq!(control.message(), message);
            assert_eq!(Control::from_message(message, 1.0), Some(control));
        }
        assert_eq!(Control::from_message([0xD3, 90, 0], 1.0), Some(at(CHANNEL_PRESSURE, 90)), "any channel");
        assert_eq!(at(KEY_PRESSURE, 60000).sanitized().unwrap().value, 16383);
        assert_eq!(at(PROGRAM, 900).sanitized().unwrap().value, 127);
        assert_eq!(at(KEY_PRESSURE + 1, 1).sanitized(), None);
        assert_eq!(Control::rest(CHANNEL_PRESSURE), Some(0));
        assert_eq!(Control::rest(PROGRAM), None, "a sound chosen stays chosen");
    }

    #[test]
    fn a_program_is_chosen_at_the_items_start_and_key_pressure_is_not_carried_in() {
        let at = |time: f64, number: u8, value: u16| Control { time, number, value };
        let mut p = Project::default();
        let t = p.add_track("");
        let c = p.add_midi_clip_with(t, 10.0, 4.0, "m".into(), Vec::new()).unwrap();
        p.set_controls(c, vec![at(0.0, PROGRAM, 12), at(0.2, KEY_PRESSURE, key_pressure(60, 50)), at(0.3, CHANNEL_PRESSURE, 40)]);
        p.clip_mut(c).unwrap().offset = 1.0;
        let heard: Vec<(f64, u8, u16, bool)> =
            p.clip(c).unwrap().heard_controls().into_iter().map(|h| (h.at, h.control.number, h.control.value, h.reset)).collect();
        assert_eq!(heard, [(10.0, CHANNEL_PRESSURE, 40, false), (10.0, PROGRAM, 12, false), (14.0, CHANNEL_PRESSURE, 0, true)]);
        assert!(p.needs_format_7(), "an older build would drop them");
    }

    #[test]
    fn note_names() {
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(69), "A4");
        assert_eq!(note_name(0), "C-1");
        assert_eq!(note_name(61), "C#4");
    }
}
