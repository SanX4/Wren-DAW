//! Notes recorded round a loop: one take for each time round.
//!
//! The engine numbers every message by the time round it was played in (its
//! lap). Each time round becomes a pass with its own notes; the passes go in
//! take lanes under the track, as audio recorded round a loop does, and the
//! last whole one is comped in. See [`crate::takes`].

use crate::midi::{Control, Note, pair_notes, sort_controls};
use crate::model::*;
use crate::takes::{Pass, SHORTEST_EXTRA_PASS};

/// Something played on a keyboard while recording, on the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    pub time: f64,
    /// Times round the loop before this one, since recording began.
    pub lap: u32,
    pub message: [u8; 3],
}

/// One time round, with what was played in it. Times are on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiPass {
    pub start: f64,
    pub length: f64,
    pub notes: Vec<Note>,
    pub controls: Vec<Control>,
}

impl MidiPass {
    pub fn end(&self) -> f64 {
        self.start + self.length
    }
}

/// What was played from `from` to `stopped_at`, cut into one pass for each
/// time round `looped`, which playing went round `laps` times. A note still
/// held when playing jumps back ends there. Passes with no notes are left
/// out, and so is a last pass under a second long, cut off by stopping, when
/// there are others.
///
/// Returns the passes and which of them should play: the last one that covers
/// the whole loop, or failing that the last one.
pub fn midi_passes(played: &[Played], from: f64, stopped_at: f64, looped: Option<(f64, f64)>, laps: u32) -> (Vec<MidiPass>, usize) {
    let (loop_start, loop_end) = match looped.filter(|&(s, e)| e > s && from < e) {
        Some(region) if laps > 0 => region,
        _ => return (pass(played, from, stopped_at.max(from)).into_iter().collect(), 0),
    };
    let mut passes = Vec::new();
    for lap in 0..=laps {
        let start = if lap == 0 { from } else { loop_start };
        let end = if lap == laps { stopped_at.clamp(start, loop_end) } else { loop_end };
        let in_lap: Vec<Played> = played.iter().filter(|p| p.lap == lap).copied().collect();
        passes.push(pass(&in_lap, start, end));
    }
    let lap = loop_end - loop_start;
    let short = |p: &MidiPass| p.length < SHORTEST_EXTRA_PASS && p.length < lap - 1.0e-6;
    if passes.len() > 1 && passes.last().is_some_and(|p| p.as_ref().is_none_or(short)) {
        passes.pop();
    }
    let passes: Vec<MidiPass> = passes.into_iter().flatten().collect();
    let whole = |p: &MidiPass| p.start <= loop_start + 1.0e-6 && p.end() >= loop_end - 1.0e-6;
    let play = passes.iter().rposition(whole).unwrap_or(passes.len().saturating_sub(1));
    (passes, play)
}

/// The notes and controls played between `start` and `end`, or none if no
/// note was.
fn pass(played: &[Played], start: f64, end: f64) -> Option<MidiPass> {
    let events: Vec<(f64, u8, u8)> = played
        .iter()
        .filter(|p| matches!(p.message[0], 0x80 | 0x90))
        .map(|p| (p.time, p.message[1], if p.message[0] == 0x90 { p.message[2] } else { 0 }))
        .collect();
    let notes = pair_notes(&events, end);
    if notes.is_empty() {
        return None;
    }
    let mut controls: Vec<Control> = played.iter().filter_map(|p| Control::from_message(p.message, p.time)).collect();
    sort_controls(&mut controls);
    Some(MidiPass { start, length: (end - start).max(MIN_CLIP_LENGTH), notes, controls })
}

impl Project {
    /// Places notes recorded round a loop on a track: every pass becomes a
    /// MIDI take, and what the track had there that no take holds yet is kept
    /// as a take first. Then `passes[play]` is comped in. Each pass's notes and
    /// controls are timed within it. Returns the item that now plays it.
    pub fn record_midi_takes(&mut self, track: TrackId, passes: &[(Pass, Vec<Note>, Vec<Control>)], play: usize) -> Option<ClipId> {
        let t = self.track_index(track)?;
        let played = passes.get(play)?.0;
        let lo = passes.iter().map(|p| p.0.start).fold(f64::MAX, f64::min);
        let hi = passes.iter().map(|p| p.0.end()).fold(f64::MIN, f64::max);
        let overlaps = |c: &Clip| c.start < hi && c.end() > lo;

        let kept = self.tracks[t].takes.iter().any(|l| l.clips.iter().any(overlaps));
        let under: Vec<Clip> = self.tracks[t].clips.iter().filter(|c| overlaps(c)).cloned().collect();
        if !kept && !under.is_empty() {
            let mut copies = under;
            for copy in &mut copies {
                copy.id = ClipId(self.alloc_id());
            }
            let a = copies.iter().map(|c| c.start).fold(f64::MAX, f64::min);
            let b = copies.iter().map(Clip::end).fold(f64::MIN, f64::max);
            let lane = self.free_lane(t, a, b);
            self.tracks[t].takes[lane].clips.extend(copies);
        }

        let mut played_lane = None;
        for (pass, notes, controls) in passes {
            let id = self.add_midi_clip_with(track, pass.start, pass.length, "Recorded".into(), notes.clone())?;
            self.set_controls(id, controls.clone());
            let clips = &mut self.tracks[t].clips;
            let clip = clips.remove(clips.iter().position(|c| c.id == id)?);
            let lane = self.free_lane(t, clip.start, clip.end());
            self.tracks[t].takes[lane].clips.push(clip);
            if pass.start == played.start && pass.length == played.length {
                played_lane = Some(lane);
            }
        }
        self.comp(track, played_lane?, played.start, played.end()).into_iter().next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(time: f64, lap: u32, pitch: u8) -> Played {
        Played { time, lap, message: [0x90, pitch, 100] }
    }

    fn off(time: f64, lap: u32, pitch: u8) -> Played {
        Played { time, lap, message: [0x80, pitch, 0] }
    }

    fn pitches(pass: &MidiPass) -> Vec<u8> {
        pass.notes.iter().map(|n| n.pitch).collect()
    }

    #[test]
    fn without_going_round_everything_is_one_pass() {
        let played = [on(1.0, 0, 60), off(1.5, 0, 60)];
        let (passes, play) = midi_passes(&played, 0.5, 3.0, Some((0.0, 4.0)), 0);
        assert_eq!((passes.len(), play), (1, 0));
        assert_eq!((passes[0].start, passes[0].length), (0.5, 2.5));
        assert_eq!(passes[0].notes, [Note { pitch: 60, velocity: 100, start: 1.0, length: 0.5 }]);
    }

    #[test]
    fn each_time_round_is_a_pass_and_the_last_whole_one_plays() {
        let played = [
            on(1.0, 0, 60),
            // Held over the jump back: it ends at the loop's end.
            on(3.5, 0, 61),
            off(0.2, 1, 61),
            on(2.0, 1, 62),
            off(2.5, 1, 62),
            on(0.5, 2, 64),
        ];
        let (passes, play) = midi_passes(&played, 0.5, 3.0, Some((0.0, 4.0)), 2);
        let spans: Vec<(f64, f64)> = passes.iter().map(|p| (p.start, p.length)).collect();
        assert_eq!(spans, [(0.5, 3.5), (0.0, 4.0), (0.0, 3.0)]);
        assert_eq!(passes.iter().map(pitches).collect::<Vec<_>>(), [vec![60, 61], vec![62], vec![64]]);
        assert_eq!(passes[0].notes[1].end(), 4.0);
        assert_eq!(play, 1, "the last pass was cut short by stopping");
    }

    #[test]
    fn a_time_round_with_no_notes_and_a_short_last_one_are_left_out() {
        let played = [on(1.0, 0, 60), on(0.2, 2, 62)];
        let (passes, play) = midi_passes(&played, 0.0, 0.5, Some((0.0, 4.0)), 2);
        assert_eq!(passes.len(), 1);
        assert_eq!((pitches(&passes[0]), play), (vec![60], 0));
    }

    #[test]
    fn the_pedal_held_into_a_time_round_is_in_it() {
        let pedal = |time, lap| Played { time, lap, message: [0xB0, 64, 127] };
        let played = [pedal(0.5, 0), on(1.0, 0, 60), pedal(0.0, 1), on(1.0, 1, 62)];
        let (passes, _) = midi_passes(&played, 0.5, 2.0, Some((0.0, 4.0)), 1);
        assert_eq!(passes[1].controls, [Control { time: 0.0, number: 64, value: 127 }]);
    }

    fn timed(pass: &MidiPass) -> (Pass, Vec<Note>, Vec<Control>) {
        let notes = pass.notes.iter().map(|n| Note { start: n.start - pass.start, ..*n }).collect();
        (Pass { start: pass.start, offset: 0.0, length: pass.length }, notes, Vec::new())
    }

    #[test]
    fn passes_go_in_take_lanes_and_what_was_there_is_kept_as_a_take() {
        let mut project = Project::default();
        let track = project.add_track("keys");
        let old = project.add_midi_clip(track, 0.0).unwrap();
        let played = [on(1.0, 0, 60), on(1.0, 1, 62), on(1.0, 2, 64)];
        let (passes, play) = midi_passes(&played, 0.0, 4.0, Some((0.0, 4.0)), 2);
        assert_eq!((passes.len(), play), (3, 2));
        let passes: Vec<_> = passes.iter().map(timed).collect();
        let plays = project.record_midi_takes(track, &passes, play).unwrap();

        let t = project.track(track).unwrap();
        assert_eq!(t.takes.len(), 4, "what was there, and three times round");
        assert!(t.takes[0].clips.iter().all(|c| c.id != old && c.is_midi()));
        let take_notes: Vec<Vec<u8>> =
            t.takes[1..].iter().map(|l| l.clips[0].notes.iter().map(|n| n.pitch).collect()).collect();
        assert_eq!(take_notes, [vec![60], vec![62], vec![64]]);
        let playing = project.clip(plays).unwrap();
        assert_eq!(playing.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), [64]);
        assert_eq!((playing.start, playing.length), (0.0, 4.0));
        assert!(project.track(track).unwrap().clips.iter().all(|c| c.id != old), "the old item is replaced in the comp");
        let t = project.track(track).unwrap();
        let heard: Vec<bool> = (0..4).map(|lane| !t.heard_parts(lane).is_empty()).collect();
        assert_eq!(heard, [false, false, false, true], "only the take that plays is shown as heard");
    }

    #[test]
    fn notes_recorded_round_a_loop_over_others_are_not_heard_with_them() {
        let mut p = Project::default();
        let t = p.add_track("Keys");
        let note = |pitch, start| Note { pitch, velocity: 100, start, length: 0.5 };
        // A note on every second from 0 to 6, and a loop from 2 to 4.
        let old = p.add_midi_clip_with(t, 0.0, 6.0, "m".into(), (0..6).map(|i| note(40, f64::from(i))).collect()).unwrap();
        p.set_clip_fades(old, Some(0.0), Some(0.0));
        let pass = Pass { start: 2.0, offset: 0.0, length: 2.0 };
        let passes = [(pass, vec![note(60, 0.0)], Vec::new()), (pass, vec![note(62, 0.0)], Vec::new())];
        p.record_midi_takes(t, &passes, 1).unwrap();
        let mut heard: Vec<(f64, u8, u8)> = p.track(t).unwrap().clips.iter().flat_map(|c| c.heard_notes().map(|(n, on, _)| (on, n.pitch, n.velocity)).collect::<Vec<_>>()).collect();
        heard.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        assert_eq!(heard, [(0.0, 40, 100), (1.0, 40, 100), (2.0, 62, 100), (4.0, 40, 100), (5.0, 40, 100)]);
    }
}
