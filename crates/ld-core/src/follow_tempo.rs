//! Items that follow the tempo: when the tempo changes, an item marked so
//! keeps its beats. An audio item plays faster or slower to fit; a MIDI
//! item's notes and controls move to their beats. Items are not marked unless
//! the user marks them, so older songs sound as they did.

use crate::model::*;
use crate::tempo::TempoMap;

impl Project {
    /// Whether any item follows the tempo.
    pub fn has_items_following_tempo(&self) -> bool {
        self.tracks.iter().flat_map(|t| t.clips.iter().chain(t.takes.iter().flat_map(|l| &l.clips))).any(|c| c.follows_tempo)
    }

    /// After the tempo changed from `old`, puts each item that follows the
    /// tempo back on the beats it was on.
    pub(crate) fn follow_tempo(&mut self, old: &TempoMap) {
        if !self.has_items_following_tempo() {
            return;
        }
        let new = self.tempo_map();
        let moved = |seconds: f64| new.seconds_at(old.quarters_at(seconds));
        let clips = self.tracks.iter_mut().flat_map(|t| t.clips.iter_mut().chain(t.takes.iter_mut().flat_map(|l| &mut l.clips)));
        for clip in clips.filter(|c| c.follows_tempo) {
            let (start, end) = (moved(clip.start), moved(clip.end()));
            let (fade_in, fade_out) = (moved(clip.start + clip.fade_in) - start, end - moved(clip.end() - clip.fade_out));
            if clip.is_midi() {
                // Each note and control keeps its beat, at the item's speed.
                let was = clip.clone();
                let to_item = |seconds: f64| was.offset + (moved(seconds) - start) * was.speed;
                for note in &mut clip.notes {
                    let (on, off) = (was.timeline_time(note.start), was.timeline_time(note.start + note.length));
                    note.start = to_item(on);
                    note.length = to_item(off) - note.start;
                }
                for control in &mut clip.controls {
                    control.time = to_item(was.timeline_time(control.time));
                }
                clip.length = (end - start).max(MIN_CLIP_LENGTH);
            } else {
                // The same audio fills the new length, within the speeds an
                // item can have.
                let unit = clip.length * clip.speed;
                clip.speed = (unit / (end - start).max(MIN_CLIP_LENGTH)).clamp(MIN_CLIP_SPEED, MAX_CLIP_SPEED);
                clip.length = (unit / clip.speed).max(MIN_CLIP_LENGTH);
                clip.fit_part();
            }
            clip.start = start;
            clip.fade_in = fade_in.max(0.0);
            clip.fade_out = fade_out.max(0.0);
            crate::edit::clamp_fades(clip);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::midi::{Control, Note};
    use crate::model::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1.0e-9, "{a} is not {b}");
    }

    /// At 120 BPM: an audio item from beat 4 to beat 8 (2 s to 4 s) and a
    /// MIDI item from 2 s to 6 s with a note at each of its seconds.
    fn song() -> (Project, ClipId, ClipId) {
        let mut p = Project::default();
        p.tempo_bpm = 120.0;
        let track = p.add_track("");
        let media = p.add_media("a.wav".into(), 10.0, 1, 48_000);
        let audio = p.add_audio_clip(track, media, 2.0).unwrap();
        p.trim_clip_end(audio, 4.0);
        let keys = p.add_track("");
        let notes = (0..4).map(|i| Note { pitch: 60, velocity: 100, start: f64::from(i), length: 0.5 }).collect();
        let midi = p.add_midi_clip_with(keys, 2.0, 4.0, "m".into(), notes).unwrap();
        p.clip_mut(midi).unwrap().controls.push(Control { time: 2.0, number: 1, value: 64 });
        (p, audio, midi)
    }

    #[test]
    fn items_stay_in_seconds_unless_marked() {
        let (mut p, audio, midi) = song();
        let before = (p.clip(audio).unwrap().clone(), p.clip(midi).unwrap().clone());
        p.set_tempo(60.0);
        p.put_tempo_change(6.0, 90.0);
        assert_eq!((p.clip(audio).unwrap().clone(), p.clip(midi).unwrap().clone()), before);
        assert!(!p.needs_format_7() || p.has_tempo_changes(), "only the tempo change is new");
    }

    #[test]
    fn a_marked_audio_item_keeps_its_beats_by_playing_slower() {
        let (mut p, audio, _) = song();
        p.clip_mut(audio).unwrap().follows_tempo = true;
        p.set_tempo(60.0);
        let item = p.clip(audio).unwrap();
        close(item.start, 4.0);
        close(item.end(), 8.0);
        close(item.speed, 0.5);
        close(item.source_time(item.end()), 2.0);
        assert!(p.needs_format_7());
    }

    #[test]
    fn a_marked_midi_items_notes_keep_their_beats_across_a_tempo_change() {
        let (mut p, _, midi) = song();
        p.clip_mut(midi).unwrap().follows_tempo = true;
        // From beat 8 (4 s) on, half as fast.
        p.put_tempo_change(8.0, 60.0);
        let item = p.clip(midi).unwrap();
        close(item.start, 2.0);
        close(item.end(), 8.0);
        let heard: Vec<(f64, f64)> = item.heard_notes().map(|(_, on, off)| (on, off)).collect();
        let want = [(2.0, 2.5), (3.0, 3.5), (4.0, 5.0), (6.0, 7.0)];
        for ((on, off), (a, b)) in heard.iter().zip(want) {
            close(*on, a);
            close(*off, b);
        }
        close(item.timeline_time(item.controls[0].time), 4.0);
        assert_eq!(item.speed, 1.0, "notes move; the item is not sped up");
    }

    #[test]
    fn moving_a_tempo_change_back_and_forth_puts_items_back() {
        let (mut p, audio, midi) = song();
        for id in [audio, midi] {
            p.clip_mut(id).unwrap().follows_tempo = true;
        }
        let index = p.put_tempo_change(6.0, 80.0).unwrap();
        let index = p.move_tempo_change(index, 5.0, 80.0).unwrap();
        p.remove_tempo_change(index);
        let (a, m) = (p.clip(audio).unwrap(), p.clip(midi).unwrap());
        assert!((a.start - 2.0).abs() < 1.0e-9 && (a.end() - 4.0).abs() < 1.0e-9 && (a.speed - 1.0).abs() < 1.0e-9);
        assert!((m.end() - 6.0).abs() < 1.0e-9 && (m.notes[3].start - 3.0).abs() < 1.0e-9);
    }

    #[test]
    fn opening_a_song_again_leaves_items_that_follow_the_tempo_alone() {
        let (mut p, audio, midi) = song();
        p.put_tempo_change(6.0, 60.0);
        p.put_tempo_change(10.0, 90.0);
        for id in [audio, midi] {
            p.clip_mut(id).unwrap().follows_tempo = true;
        }
        let saved = p.clone();
        crate::persist::sanitize(&mut p);
        assert_eq!(p.tracks, saved.tracks);
        assert_eq!(p.tempo_changes, saved.tempo_changes);
    }
}
