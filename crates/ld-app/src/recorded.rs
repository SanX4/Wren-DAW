//! Notes played on MIDI keyboards while recording, as they go on the armed
//! tracks with an instrument: each track takes the notes of the input it
//! listens to, or of every input, and round a loop every time round becomes a
//! take of its own. See [`ld_core::midi_takes`].

use crate::session::{controls_of_item, notes_of_item};
use ld_core::midi_takes::{MidiPass, Played, midi_passes};
use ld_core::{ClipId, Pass, Project, TrackId};
use ld_engine::RecordedMidi;
use std::collections::BTreeMap;

/// What the tracks that listen to one input recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedGroup {
    pub tracks: Vec<TrackId>,
    /// One for each time round a loop; times are on the timeline.
    pub passes: Vec<MidiPass>,
    /// The pass that plays.
    pub play: usize,
}

/// How a recording went: from where, to where, and round which loop how many
/// times.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub from: f64,
    pub stopped_at: f64,
    pub looped: Option<(f64, f64)>,
    pub laps: u32,
}

/// What was `taken` from the inputs, sorted out for the armed tracks with an
/// instrument. `input_name` names the input in an engine slot; `rate` turns
/// positions into seconds. Tracks that heard no notes are left out.
pub fn recorded_groups(
    project: &Project,
    taken: &[RecordedMidi],
    rate: f64,
    input_name: impl Fn(u8) -> Option<String>,
    span: Span,
) -> Vec<RecordedGroup> {
    let mut listening: BTreeMap<Option<&str>, Vec<TrackId>> = BTreeMap::new();
    for track in project.tracks.iter().filter(|t| t.armed && t.has_instrument()) {
        listening.entry(track.midi_input.as_deref()).or_default().push(track.id);
    }
    let names: Vec<Option<String>> = taken.iter().map(|r| input_name(r.input)).collect();
    let mut groups = Vec::new();
    for (input, tracks) in listening {
        let mut played: Vec<Played> = taken
            .iter()
            .zip(&names)
            .filter(|(_, name)| input.is_none() || name.as_deref() == input)
            .map(|(r, _)| Played { time: r.position as f64 / rate, lap: r.lap, message: r.message })
            .collect();
        // Several inputs are read one after another; each is in order.
        played.sort_by(|a, b| a.lap.cmp(&b.lap).then(a.time.total_cmp(&b.time)));
        let (passes, play) = midi_passes(&played, span.from, span.stopped_at, span.looped, span.laps);
        if !passes.is_empty() {
            groups.push(RecordedGroup { tracks, passes, play });
        }
    }
    groups
}

/// Puts what was recorded on its tracks: one pass as an item, as always, or
/// several as takes with the one that plays comped in. Returns how many notes
/// were recorded and the items that play them.
pub fn place_recorded(project: &mut Project, groups: &[RecordedGroup]) -> (usize, Vec<ClipId>) {
    let mut count = 0;
    let mut made = Vec::new();
    for group in groups {
        let passes: Vec<(Pass, Vec<ld_core::Note>, Vec<ld_core::Control>)> = group
            .passes
            .iter()
            .map(|p| {
                let pass = Pass { start: p.start, offset: 0.0, length: p.length };
                (pass, notes_of_item(&p.notes, p.start, p.length), controls_of_item(&p.controls, p.start, p.length))
            })
            .collect();
        let notes: usize = passes.iter().map(|p| p.1.len()).sum();
        if notes == 0 {
            continue;
        }
        count += notes;
        for &track in &group.tracks {
            let clip = match passes.as_slice() {
                [(pass, notes, controls)] => project
                    .add_midi_clip_with(track, pass.start, pass.length, "Recorded".into(), notes.clone())
                    .inspect(|&clip| {
                        project.set_controls(clip, controls.clone());
                    }),
                _ => project.record_midi_takes(track, &passes, group.play),
            };
            made.extend(clip);
        }
    }
    (count, made)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 1_000.0;

    fn armed_synth(project: &mut Project, name: &str, input: Option<&str>) -> TrackId {
        let track = project.add_track(name);
        project.set_instrument(track, "synth", None).unwrap();
        let t = project.track_mut(track).unwrap();
        t.armed = true;
        t.midi_input = input.map(str::to_string);
        track
    }

    fn note(seconds: f64, pitch: u8, input: u8, lap: u32) -> RecordedMidi {
        RecordedMidi { position: (seconds * RATE) as i64, message: [0x90, pitch, 100], input, lap }
    }

    fn slot_name(slot: u8) -> Option<String> {
        ["Left", "Right"].get(usize::from(slot)).map(|n| n.to_string())
    }

    fn pitches(project: &Project, track: TrackId) -> Vec<u8> {
        project.track(track).unwrap().clips.iter().flat_map(|c| c.notes.iter().map(|n| n.pitch)).collect()
    }

    #[test]
    fn a_track_records_the_input_it_listens_to_and_another_every_input() {
        let mut project = Project::default();
        let left = armed_synth(&mut project, "Left hand", Some("Left"));
        let both = armed_synth(&mut project, "Both", None);
        let quiet = armed_synth(&mut project, "Unplugged", Some("Pedals"));
        // Read one input after the other: out of time order.
        let taken = [note(1.5, 62, 1, 0), note(1.0, 60, 0, 0), note(2.0, 64, 0, 0)];
        let span = Span { from: 0.0, stopped_at: 4.0, looped: None, laps: 0 };
        let groups = recorded_groups(&project, &taken, RATE, slot_name, span);
        assert_eq!(groups.len(), 2, "nothing for the input that was not played");
        let (count, made) = place_recorded(&mut project, &groups);
        assert_eq!((count, made.len()), (5, 2));
        assert_eq!(pitches(&project, left), [60, 64]);
        assert_eq!(pitches(&project, both), [60, 62, 64]);
        assert!(project.track(quiet).unwrap().clips.is_empty());
    }

    #[test]
    fn round_a_loop_each_time_round_is_a_take_and_the_last_whole_one_plays() {
        let mut project = Project::default();
        let keys = armed_synth(&mut project, "Keys", None);
        let taken = [note(1.0, 60, 0, 0), note(1.0, 62, 0, 1), note(0.5, 64, 0, 2)];
        let span = Span { from: 0.0, stopped_at: 4.0, looped: Some((0.0, 4.0)), laps: 2 };
        let groups = recorded_groups(&project, &taken, RATE, slot_name, span);
        let (count, made) = place_recorded(&mut project, &groups);
        assert_eq!((count, made.len()), (3, 1));
        let track = project.track(keys).unwrap();
        assert_eq!(track.takes.len(), 3);
        assert_eq!(pitches(&project, keys), [64]);
    }
}
