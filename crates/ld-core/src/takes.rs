//! Takes and comping.
//!
//! A recording made over audio that is already on its track is kept as a take,
//! in a lane under the track, and so is what was there before. The track's own
//! clips are the comp, which is all that plays. Comping copies a piece of a
//! take into the comp, with short crossfades where it meets what was there, so
//! playing, editing and export need to know nothing about takes.

use crate::edit::clamp_fades;
use crate::model::*;

/// Length of the crossfade where a comped piece meets its neighbours, in seconds.
pub const COMP_CROSSFADE: f64 = 0.010;
/// A last loop pass shorter than this, cut off by stopping, is dropped when
/// there are others.
pub(crate) const SHORTEST_EXTRA_PASS: f64 = 1.0;
/// Clips this close in alignment play the same audio at the same time.
pub(crate) const SAME_PLACE: f64 = 1.0e-6;

/// One stretch of a recording, placed on the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub start: f64,
    /// Where in the file the pass begins.
    pub offset: f64,
    pub length: f64,
}

impl Pass {
    pub fn end(&self) -> f64 {
        self.start + self.length
    }
}

/// Cuts a recording into one pass for each time round a loop. `start` is where
/// the file's first sample belongs and may be before zero, which is cut off.
/// `looped` is the loop region if playing jumped back during the recording.
///
/// Returns the passes and which of them should play: the last one that covers
/// the whole loop, or failing that the last one.
pub fn loop_passes(start: f64, duration: f64, looped: Option<(f64, f64)>) -> (Vec<Pass>, usize) {
    let mut passes = Vec::new();
    let mut push = |from: f64, to: f64, at: f64| {
        // Nothing can be placed before the start of the timeline.
        let skip = (-at).max(0.0);
        let (from, at) = (from + skip, at + skip);
        if to - from >= MIN_CLIP_LENGTH {
            passes.push(Pass { start: at, offset: from, length: to - from });
        }
    };
    let duration = duration.max(0.0);
    match looped.filter(|&(s, e)| e > s && e - start > 0.0 && e - start < duration) {
        Some((loop_start, loop_end)) => {
            let first = loop_end - start;
            let lap = loop_end - loop_start;
            push(0.0, first, start);
            let mut from = first;
            while from < duration - SAME_PLACE {
                let to = (from + lap).min(duration);
                push(from, to, loop_start);
                from = to;
            }
            let short = |p: &Pass| p.length < SHORTEST_EXTRA_PASS && p.length < lap - SAME_PLACE;
            if passes.len() > 1 && passes.last().is_some_and(short) {
                passes.pop();
            }
            let whole = |p: &Pass| p.start <= loop_start + SAME_PLACE && p.end() >= loop_end - SAME_PLACE;
            let play = passes.iter().rposition(whole).unwrap_or(passes.len().saturating_sub(1));
            (passes, play)
        }
        None => {
            push(0.0, duration, start);
            (passes, 0)
        }
    }
}

/// Like [`loop_passes`], for a loop whose length changed as it went round, as
/// it does while the Speed Trainer runs: `laps` is how long the loop from
/// `loop_start` was each time round, from the one the recording began in; the
/// last goes on for any times round after. A lap is taken as at least
/// [`MIN_CLIP_LENGTH`].
pub fn lap_passes(start: f64, duration: f64, loop_start: f64, laps: &[f64]) -> (Vec<Pass>, usize) {
    let lap = |i: usize| laps.get(i).or(laps.last()).copied().unwrap_or(0.0).max(MIN_CLIP_LENGTH);
    let first_end = loop_start + lap(0);
    if !(first_end - start > 0.0 && first_end - start < duration.max(0.0)) {
        return loop_passes(start, duration, None);
    }
    let duration = duration.max(0.0);
    // Each pass and whether it went the whole way round.
    let mut passes: Vec<(Pass, bool)> = Vec::new();
    let mut push = |from: f64, to: f64, at: f64, whole: bool| {
        let skip = (-at).max(0.0);
        let (from, at) = (from + skip, at + skip);
        if to - from >= MIN_CLIP_LENGTH {
            passes.push((Pass { start: at, offset: from, length: to - from }, whole && at <= loop_start + SAME_PLACE));
        }
    };
    let first = first_end - start;
    push(0.0, first, start, true);
    let (mut from, mut round) = (first, 1);
    while from < duration - SAME_PLACE {
        let length = lap(round);
        let to = (from + length).min(duration);
        push(from, to, loop_start, to - from >= length - SAME_PLACE);
        from = to;
        round += 1;
    }
    if passes.len() > 1 && passes.last().is_some_and(|(p, whole)| !whole && p.length < SHORTEST_EXTRA_PASS) {
        passes.pop();
    }
    let play = passes.iter().rposition(|(_, whole)| *whole).unwrap_or(passes.len().saturating_sub(1));
    (passes.into_iter().map(|(p, _)| p).collect(), play)
}

/// Which time round, counted from 0, the part of a recording from `offset`
/// seconds into the file was made in, with laps as [`lap_passes`] takes them.
pub fn lap_of(start: f64, loop_start: f64, laps: &[f64], offset: f64) -> usize {
    let lap = |i: usize| laps.get(i).or(laps.last()).copied().unwrap_or(0.0).max(MIN_CLIP_LENGTH);
    let mut ends = loop_start + lap(0) - start;
    let mut round = 0;
    while ends <= offset + SAME_PLACE {
        round += 1;
        ends += lap(round);
    }
    round
}

/// The part of a recording that a punch-in from `from` to `to` keeps, or none
/// if the recording does not reach into it. `start` is where the file's first
/// sample belongs.
pub fn punch_pass(start: f64, duration: f64, from: f64, to: f64) -> Option<Pass> {
    let a = from.max(start).max(0.0);
    let b = to.min(start + duration.max(0.0));
    (b - a >= MIN_CLIP_LENGTH).then(|| Pass { start: a, offset: a - start, length: b - a })
}

impl Track {
    /// The stretches of a take lane that the comp plays: where a clip of the
    /// comp plays the same audio at the same time as a clip in the lane.
    pub fn heard_parts(&self, lane: usize) -> Vec<(f64, f64)> {
        let Some(lane) = self.takes.get(lane) else { return Vec::new() };
        let mut parts = Vec::new();
        for take in &lane.clips {
            // Where the file's first sample would be on the timeline.
            let begins = |c: &Clip| c.timeline_time(0.0);
            let aligned = |c: &&Clip| {
                c.source == take.source && c.speed == take.speed && (begins(c) - begins(take)).abs() < SAME_PLACE
                    // MIDI items have no file to tell them apart by.
                    && (!c.is_midi() || c.notes == take.notes)
                    && c.stretch_markers == take.stretch_markers
            };
            for clip in self.clips.iter().filter(aligned) {
                let (a, b) = (clip.start.max(take.start), clip.end().min(take.end()));
                if b - a >= MIN_CLIP_LENGTH {
                    parts.push((a, b));
                }
            }
        }
        parts.sort_by(|p, q| p.0.total_cmp(&q.0));
        parts
    }
}

impl Project {
    /// Places a recording on a track. A single pass over empty time becomes
    /// an ordinary clip. Otherwise every pass becomes a take, and if the track
    /// had audio there that no take holds yet, that is kept as a take first.
    /// Then `passes[play]` is comped in. Returns the clip that now plays it.
    pub fn record_takes(&mut self, track: TrackId, media: MediaId, passes: &[Pass], play: usize) -> Option<ClipId> {
        let name = self.media(media)?.name.clone();
        let t = self.track_index(track)?;
        let played = *passes.get(play)?;
        let passes: Vec<Pass> =
            passes.iter().copied().filter(|p| p.length >= MIN_CLIP_LENGTH && p.start >= 0.0).collect();
        if !passes.contains(&played) {
            return None;
        }
        let lo = passes.iter().map(|p| p.start).fold(f64::MAX, f64::min);
        let hi = passes.iter().map(Pass::end).fold(f64::MIN, f64::max);
        let overlaps = |c: &Clip| c.start < hi && c.end() > lo;
        let source = ClipSource::Audio { media };
        let clip_of = |id: ClipId, p: &Pass| Clip {
            id,
            name: name.clone(),
            start: p.start,
            length: p.length,
            offset: p.offset,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            speed: 1.0,
            pitch: 0.0,
            part: None,
            notes: Vec::new(),
            controls: Vec::new(),
            plays_held_notes: false,
            fades_notes: false,
            stretch_markers: Vec::new(),
            follows_tempo: false,
            source,
        };

        let under: Vec<Clip> = self.tracks[t].clips.iter().filter(|c| overlaps(c)).cloned().collect();
        if passes.len() == 1 && under.is_empty() {
            let id = ClipId(self.alloc_id());
            let clip = clip_of(id, &played);
            self.tracks[t].clips.push(clip);
            return Some(id);
        }

        let kept = self.tracks[t].takes.iter().any(|l| l.clips.iter().any(overlaps));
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
        for pass in &passes {
            let id = ClipId(self.alloc_id());
            let lane = self.free_lane(t, pass.start, pass.end());
            self.tracks[t].takes[lane].clips.push(clip_of(id, pass));
            if *pass == played {
                played_lane = Some(lane);
            }
        }
        self.comp(track, played_lane?, played.start, played.end()).into_iter().next()
    }

    /// The first take lane with nothing between `a` and `b`, added if needed.
    pub(crate) fn free_lane(&mut self, t: usize, a: f64, b: f64) -> usize {
        let takes = &mut self.tracks[t].takes;
        let busy = |lane: &TakeLane| lane.clips.iter().any(|c| c.start < b && c.end() > a);
        match takes.iter().position(|lane| !busy(lane)) {
            Some(free) => free,
            None => {
                takes.push(TakeLane::default());
                takes.len() - 1
            }
        }
    }

    /// Makes take lane `lane` play between `from` and `to`, wherever it has
    /// audio there. Returns the clips added to the comp.
    pub fn comp(&mut self, track: TrackId, lane: usize, from: f64, to: f64) -> Vec<ClipId> {
        let Some(t) = self.track_index(track) else { return Vec::new() };
        let (from, to) = (from.min(to), from.max(to));
        let pieces: Vec<Clip> = self.tracks[t]
            .takes
            .get(lane)
            .map(|l| l.clips.iter().filter(|c| c.start < to && c.end() > from).cloned().collect())
            .unwrap_or_default();
        let mut added = Vec::new();
        for take in pieces {
            let (a, b) = (from.max(take.start), to.min(take.end()));
            if b - a >= MIN_CLIP_LENGTH {
                added.push(self.comp_piece(t, &take, a, b));
            }
        }
        added
    }

    /// Puts `a..b` of `take` in the comp in place of what was there. Where it
    /// meets what stays, the two overlap by a crossfade, kept inside the take.
    fn comp_piece(&mut self, t: usize, take: &Clip, a: f64, b: f64) -> ClipId {
        // Notes are not faded into each other: those in the overlap would play twice.
        let fade = if take.is_midi() { 0.0 } else { COMP_CROSSFADE.min((b - a) / 2.0) };
        let in_from = (a - fade / 2.0).max(take.start);
        let in_to = in_from + fade;
        let out_to = (b + fade / 2.0).min(take.end());
        let out_from = out_to - fade;

        let clips = std::mem::take(&mut self.tracks[t].clips);
        let mut kept = Vec::with_capacity(clips.len() + 2);
        let (mut before, mut after) = (false, false);
        for clip in clips {
            if clip.end() <= in_from || clip.start >= out_to {
                kept.push(clip);
                continue;
            }
            let (start, end) = (clip.start, clip.end());
            if start < a {
                before = true;
                let mut left = clip.clone();
                left.length = end.min(in_to) - start;
                left.fade_out = if end > in_to { left.end() - in_from } else { left.fade_out.max(end - in_from) };
                left.fit_part();
                clamp_fades(&mut left);
                if left.length >= MIN_CLIP_LENGTH {
                    kept.push(left);
                }
            }
            if end > b {
                after = true;
                let mut right = clip.clone();
                if start < a {
                    right.id = ClipId(self.alloc_id());
                }
                let new_start = start.max(out_from);
                right.fade_in = if new_start > start { out_to - new_start } else { right.fade_in.max(out_to - start) };
                right.offset = clip.source_time(new_start);
                right.start = new_start;
                right.length = end - new_start;
                right.fit_part();
                clamp_fades(&mut right);
                if right.length >= MIN_CLIP_LENGTH {
                    kept.push(right);
                }
            }
        }

        let start = if before { in_from } else { a };
        let end = if after { out_to } else { b };
        let id = ClipId(self.alloc_id());
        let mut piece = take.clone();
        piece.id = id;
        piece.offset = take.source_time(start).max(0.0);
        piece.start = start;
        piece.length = end - start;
        piece.fade_in = match () {
            _ if before => in_to - in_from,
            _ if start <= take.start => take.fade_in,
            _ => fade,
        };
        piece.fade_out = match () {
            _ if after => out_to - out_from,
            _ if end >= take.end() => take.fade_out,
            _ => fade,
        };
        piece.fit_part();
        clamp_fades(&mut piece);
        kept.push(piece);
        kept.sort_by(|p, q| p.start.total_cmp(&q.start));
        self.tracks[t].clips = kept;
        id
    }

    /// Makes a take play everywhere it has audio.
    pub fn use_take(&mut self, track: TrackId, lane: usize) -> bool {
        let Some(clips) = self.track(track).and_then(|t| t.takes.get(lane)).map(|l| l.clips.clone()) else {
            return false;
        };
        let mut used = false;
        for clip in clips {
            used |= !self.comp(track, lane, clip.start, clip.end()).is_empty();
        }
        used
    }

    /// Throws a take lane away. What plays does not change.
    pub fn delete_take_lane(&mut self, track: TrackId, lane: usize) -> bool {
        match self.track_mut(track) {
            Some(t) if lane < t.takes.len() => {
                t.takes.remove(lane);
                true
            }
            _ => false,
        }
    }

    /// Throws every take away and keeps the comp as ordinary clips.
    pub fn crop_to_comp(&mut self, track: TrackId) -> bool {
        match self.track_mut(track) {
            Some(t) if !t.takes.is_empty() => {
                t.takes.clear();
                true
            }
            _ => false,
        }
    }

    /// Whether any track keeps takes.
    pub fn has_takes(&self) -> bool {
        self.tracks.iter().any(|t| !t.takes.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const X: f64 = COMP_CROSSFADE;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1.0e-9
    }

    fn whole(start: f64, length: f64) -> Pass {
        Pass { start, offset: 0.0, length }
    }

    /// A track with a 10 s clip at 2 s, and a second recording to put over it.
    fn fixture() -> (Project, TrackId, MediaId, MediaId) {
        let mut p = Project::default();
        let t = p.add_track("");
        let old = p.add_media("first.wav".into(), 10.0, 1, 48_000);
        let new = p.add_media("second.wav".into(), 4.0, 1, 48_000);
        p.add_audio_clip(t, old, 2.0).unwrap();
        (p, t, old, new)
    }

    /// To a nanosecond, so sums that differ in their last bit compare equal.
    fn r(v: f64) -> f64 {
        (v * 1.0e9).round() / 1.0e9
    }

    /// `(start, end, fade in, fade out, media)` of each clip in the comp.
    fn comp(p: &Project, t: TrackId) -> Vec<(f64, f64, f64, f64, MediaId)> {
        p.track(t)
            .unwrap()
            .clips
            .iter()
            .map(|c| (r(c.start), r(c.end()), r(c.fade_in), r(c.fade_out), c.source.media().unwrap()))
            .collect()
    }

    fn rounded(clips: Vec<(f64, f64, f64, f64, MediaId)>) -> Vec<(f64, f64, f64, f64, MediaId)> {
        clips.into_iter().map(|(a, b, c, d, m)| (r(a), r(b), r(c), r(d), m)).collect()
    }

    fn parts(track: &Track, lane: usize) -> Vec<(f64, f64)> {
        track.heard_parts(lane).into_iter().map(|(a, b)| (r(a), r(b))).collect()
    }

    /// Every clip in the comp plays its source where it was recorded.
    fn aligned(p: &Project, t: TrackId) -> bool {
        let track = p.track(t).unwrap();
        track.clips.iter().all(|c| {
            track
                .takes
                .iter()
                .flat_map(|l| &l.clips)
                .any(|k| k.source == c.source && close(k.start - k.offset, c.start - c.offset))
        })
    }

    #[test]
    fn taking_over_part_of_a_stretched_clip_keeps_the_rest_in_place() {
        let (mut p, _, a, b) = fixture();
        let t = p.add_track("stretched");
        let whole = p.add_audio_clip(t, a, 0.0).unwrap();
        assert!(p.set_clip_speed(whole, 0.5));
        p.record_takes(t, b, &[Pass { start: 2.0, offset: 0.0, length: 1.0 }], 0).unwrap();
        // At half speed, what is heard at a time is half that far into the file.
        let in_place = |p: &Project| {
            let track = p.track(t).unwrap();
            let of_a = track.clips.iter().filter(|c| c.source == ClipSource::Audio { media: a });
            of_a.clone().count() > 0 && of_a.clone().all(|c| close(c.offset, c.start * 0.5) && c.speed == 0.5)
        };
        assert!(in_place(&p), "{:?}", p.track(t).unwrap().clips);
        let kept = p.track(t).unwrap().takes.iter().position(|l| l.clips[0].source == ClipSource::Audio { media: a });
        assert!(!p.track(t).unwrap().heard_parts(kept.unwrap()).is_empty(), "the lane shows what still plays of it");
        assert!(p.use_take(t, kept.unwrap()));
        assert!(in_place(&p), "{:?}", p.track(t).unwrap().clips);
    }

    #[test]
    fn a_recording_without_a_loop_is_one_pass() {
        let (passes, play) = loop_passes(3.0, 5.0, None);
        assert_eq!((passes, play), (vec![whole(3.0, 5.0)], 0));
        let (passes, _) = loop_passes(-0.25, 5.0, None);
        assert_eq!(passes, vec![Pass { start: 0.0, offset: 0.25, length: 4.75 }], "nothing before zero");
        // A loop that playing never reached changes nothing.
        assert_eq!(loop_passes(3.0, 5.0, Some((10.0, 20.0))).0.len(), 1);
    }

    #[test]
    fn a_loop_recording_is_cut_into_one_pass_per_time_round() {
        // Started a second before a loop from 2 s to 6 s, and stopped 2.5 s into the third time round.
        let (passes, play) = loop_passes(1.0, 5.0 + 4.0 + 2.5, Some((2.0, 6.0)));
        assert_eq!(passes, vec![
            Pass { start: 1.0, offset: 0.0, length: 5.0 },
            Pass { start: 2.0, offset: 5.0, length: 4.0 },
            Pass { start: 2.0, offset: 9.0, length: 2.5 },
        ]);
        assert_eq!(play, 1, "the last whole time round plays");
        // A sliver from stopping just after the jump back is dropped.
        let (passes, play) = loop_passes(2.0, 4.0 + 0.3, Some((2.0, 6.0)));
        assert_eq!((passes, play), (vec![whole(2.0, 4.0)], 0));
    }

    #[test]
    fn recording_over_nothing_makes_an_ordinary_clip() {
        let (mut p, t, _, new) = fixture();
        let id = p.record_takes(t, new, &[whole(20.0, 4.0)], 0).unwrap();
        let track = p.track(t).unwrap();
        assert!(track.takes.is_empty());
        assert_eq!(track.clips.len(), 2);
        assert_eq!(p.clip(id).unwrap().start, 20.0);
    }

    #[test]
    fn recording_over_audio_keeps_both_as_takes_and_plays_the_new_one() {
        let (mut p, t, old, new) = fixture();
        p.record_takes(t, new, &[whole(5.0, 4.0)], 0).unwrap();
        let track = p.track(t).unwrap();
        assert_eq!(track.takes.len(), 2);
        assert_eq!(track.takes[0].clips[0].source.media(), Some(old), "what was there is the first take");
        assert_eq!(track.takes[1].clips[0].source.media(), Some(new));
        // Old audio up to the new take, which runs to its end, then old audio again.
        assert_eq!(comp(&p, t), rounded(vec![
            (2.0, 5.0 + X, 0.0, X, old),
            (5.0, 9.0, X, X, new),
            (9.0 - X, 12.0, X, 0.0, old),
        ]));
        assert!(aligned(&p, t));
        assert_eq!(parts(track, 1), vec![(5.0, 9.0)]);
        assert_eq!(parts(track, 0), vec![(2.0, r(5.0 + X)), (r(9.0 - X), 12.0)]);
    }

    #[test]
    fn a_second_recording_adds_one_take() {
        let (mut p, t, _, new) = fixture();
        p.record_takes(t, new, &[whole(5.0, 4.0)], 0);
        let third = p.add_media("third.wav".into(), 4.0, 1, 48_000);
        p.record_takes(t, third, &[whole(5.0, 4.0)], 0);
        let track = p.track(t).unwrap();
        assert_eq!(track.takes.len(), 3, "the comp is not kept as a take of its own");
        assert_eq!(parts(track, 2), vec![(5.0, 9.0)]);
        assert!(track.heard_parts(1).is_empty());
        // A later part of the song uses lanes that are free there.
        let fourth = p.add_media("fourth.wav".into(), 1.0, 1, 48_000);
        p.add_audio_clip(t, fourth, 30.0);
        let fifth = p.add_media("fifth.wav".into(), 1.0, 1, 48_000);
        p.record_takes(t, fifth, &[whole(30.0, 1.0)], 0);
        assert_eq!(p.track(t).unwrap().takes.len(), 3);
    }

    #[test]
    fn comping_a_piece_crossfades_it_with_both_neighbours() {
        let (mut p, t, old, new) = fixture();
        p.record_takes(t, new, &[whole(5.0, 4.0)], 0);
        // Back to the first take for one second in the middle.
        let added = p.comp(t, 0, 6.0, 7.0);
        assert_eq!(added.len(), 1);
        let h = X / 2.0;
        assert_eq!(comp(&p, t), rounded(vec![
            (2.0, 5.0 + X, 0.0, X, old),
            (5.0, 6.0 + h, X, X, new),
            (6.0 - h, 7.0 + h, X, X, old),
            (7.0 - h, 9.0, X, X, new),
            (9.0 - X, 12.0, X, 0.0, old),
        ]));
        assert!(aligned(&p, t));
        let track = p.track(t).unwrap();
        assert_eq!(parts(track, 1), vec![(5.0, r(6.0 + h)), (r(7.0 - h), 9.0)]);
        // Swiping across it again takes it back.
        p.comp(t, 1, 5.5, 8.0);
        let old_inside = |c: &Clip| c.source.media() == Some(old) && c.start < 8.9 && c.end() > 5.1;
        assert!(!p.track(t).unwrap().clips.iter().any(old_inside));
        assert!(aligned(&p, t));
    }

    #[test]
    fn comping_only_reaches_where_the_take_has_audio() {
        let (mut p, t, old, new) = fixture();
        p.record_takes(t, new, &[whole(5.0, 4.0)], 0);
        p.comp(t, 0, 0.0, 100.0);
        assert_eq!(comp(&p, t), vec![(2.0, 12.0, 0.0, 0.0, old)], "the first take everywhere");
        assert!(p.comp(t, 1, 20.0, 30.0).is_empty());
        assert!(p.comp(t, 7, 0.0, 30.0).is_empty());
        assert!(p.use_take(t, 1));
        assert_eq!(comp(&p, t)[1], (5.0, 9.0, r(X), r(X), new));
    }

    #[test]
    fn loop_passes_each_get_a_lane() {
        let mut p = Project::default();
        let t = p.add_track("");
        let file = p.add_media("loop.wav".into(), 12.0, 1, 48_000);
        let (passes, play) = loop_passes(0.0, 12.0, Some((0.0, 4.0)));
        p.record_takes(t, file, &passes, play).unwrap();
        let track = p.track(t).unwrap();
        assert_eq!(track.takes.len(), 3);
        assert_eq!(track.clips.len(), 1);
        assert_eq!((track.clips[0].start, track.clips[0].offset), (0.0, 8.0), "the last time round plays");
        assert_eq!(track.heard_parts(2), vec![(0.0, 4.0)]);
        assert!(track.heard_parts(0).is_empty(), "same file, other place in it");
    }

    #[test]
    fn laps_of_different_lengths_each_make_a_pass() {
        // The same lap every time cuts as a loop does.
        for (start, duration) in [(0.0, 12.0), (1.0, 10.5), (-0.5, 9.0), (0.0, 13.5)] {
            assert_eq!(lap_passes(start, duration, 0.0, &[4.0]), loop_passes(start, duration, Some((0.0, 4.0))), "{start} {duration}");
        }
        // Slow, then faster: each time round as long as the loop was then.
        let (passes, play) = lap_passes(0.0, 12.0, 0.0, &[4.0, 3.0, 2.5]);
        let cut: Vec<(f64, f64, f64)> = passes.iter().map(|p| (p.start, p.offset, p.length)).collect();
        assert_eq!(cut, [(0.0, 0.0, 4.0), (0.0, 4.0, 3.0), (0.0, 7.0, 2.5), (0.0, 9.5, 2.5)]);
        assert_eq!(play, 3, "the last whole time round");
        // Stopped part of the way round a lap: that lap is not whole.
        let (passes, play) = lap_passes(0.0, 9.0, 0.0, &[4.0, 3.0, 2.5]);
        assert_eq!(passes.last().unwrap().length, 2.0);
        assert_eq!(play, 1);
        // Started inside the loop.
        let (passes, _) = lap_passes(1.0, 6.0, 0.0, &[4.0, 3.0]);
        assert_eq!((passes[0].start, passes[0].length), (1.0, 3.0));
        assert_eq!((passes[1].start, passes[1].offset, passes[1].length), (0.0, 3.0, 3.0));
        let laps = [4.0, 3.0, 2.5];
        let rounds: Vec<usize> = [0.0, 3.9, 4.0, 7.0, 9.5, 12.0].iter().map(|&o| lap_of(0.0, 0.0, &laps, o)).collect();
        assert_eq!(rounds, [0, 0, 1, 2, 3, 4]);
    }

    #[test]
    fn deleting_takes_leaves_what_plays() {
        let (mut p, t, _, new) = fixture();
        p.record_takes(t, new, &[whole(5.0, 4.0)], 0);
        let before = p.track(t).unwrap().clips.clone();
        assert!(p.delete_take_lane(t, 0));
        assert!(!p.delete_take_lane(t, 5));
        assert_eq!(p.track(t).unwrap().takes.len(), 1);
        assert!(p.crop_to_comp(t));
        assert!(!p.crop_to_comp(t));
        let track = p.track(t).unwrap();
        assert!(track.takes.is_empty() && !p.has_takes());
        assert_eq!(track.clips, before);
    }

    #[test]
    fn take_clips_are_not_editable_clips() {
        let (mut p, t, _, new) = fixture();
        p.record_takes(t, new, &[whole(5.0, 4.0)], 0);
        let take = p.track(t).unwrap().takes[1].clips[0].id;
        assert!(p.clip(take).is_none());
    }

    #[test]
    fn comping_over_an_item_with_stretch_markers_leaves_the_rest_of_it_in_place() {
        let mut p = Project::default();
        let t = p.add_track("");
        let m = p.add_media("a.wav".into(), 30.0, 1, 48_000);
        let long = p.add_audio_clip(t, m, 0.0).unwrap();
        p.clip_mut(long).unwrap().length = 10.0;
        assert!(p.add_stretch_marker(long, 4.0).is_some());
        assert!(p.move_stretch_marker(long, 1, 6.0));
        let was = p.clip(long).unwrap().clone();
        let take = p.add_media("b.wav".into(), 1.0, 1, 48_000);
        let one = p.add_audio_clip(t, take, 20.0).unwrap();
        p.make_takes(t, &[one]);
        p.tracks[0].takes[0].clips[0].start = 7.0;
        p.comp(t, 0, 7.0, 8.0);
        let after = p.track(t).unwrap().clips.iter().find(|c| c.source == was.source && c.start > 7.0).unwrap();
        assert!((after.source_time(9.0) - was.source_time(9.0)).abs() < 1.0e-9, "{} is not {}", after.source_time(9.0), was.source_time(9.0));
    }

    #[test]
    fn a_take_with_stretch_markers_is_trimmed_and_shown_where_it_plays() {
        let mut p = Project::default();
        let t = p.add_track("");
        let m = p.add_media("a.wav".into(), 10.0, 1, 48_000);
        let item = p.add_audio_clip(t, m, 0.0).unwrap();
        p.add_stretch_marker(item, 4.0);
        p.move_stretch_marker(item, 1, 6.0);
        let playing = p.make_takes(t, &[item]);
        assert_eq!(playing.len(), 1);
        // A part in the middle of the take is comped, and shows as heard.
        p.track_mut(t).unwrap().clips.clear();
        p.comp(t, 0, 7.0, 9.0);
        let parts = p.track(t).unwrap().heard_parts(0);
        assert_eq!(parts.len(), 1);
        assert!((parts[0].0 - 7.0).abs() < 1.0e-6 && (parts[0].1 - 9.0).abs() < 1.0e-6, "{parts:?}");
        // Trimmed and drawn out again, it reaches the file's ends and no further.
        let take = p.track(t).unwrap().takes[0].clips[0].id;
        assert!(p.trim_take(t, 0, take, true, 7.0));
        assert!(p.trim_take(t, 0, take, true, -5.0));
        let clip = p.take(t, 0, take).unwrap();
        assert!(clip.start.abs() < 1.0e-9 && clip.offset.abs() < 1.0e-9, "{} {}", clip.start, clip.offset);
        assert!(p.trim_take(t, 0, take, false, 8.0));
        assert!(p.trim_take(t, 0, take, false, 50.0));
        assert!((p.take(t, 0, take).unwrap().end() - 10.0).abs() < 1.0e-9);
    }
}

#[cfg(test)]
mod punch_tests {
    use super::*;

    #[test]
    fn a_punch_keeps_only_what_falls_in_its_mark() {
        // Recorded from 6 s for 10 s, marked 8 to 10.
        assert_eq!(punch_pass(6.0, 10.0, 8.0, 10.0), Some(Pass { start: 8.0, offset: 2.0, length: 2.0 }));
        // Stopped part way through the mark: that far is replaced.
        assert_eq!(punch_pass(6.0, 3.0, 8.0, 10.0), Some(Pass { start: 8.0, offset: 2.0, length: 1.0 }));
        // Stopped before it, and begun after it: nothing.
        assert_eq!(punch_pass(6.0, 1.5, 8.0, 10.0), None);
        assert_eq!(punch_pass(11.0, 2.0, 8.0, 10.0), None);
        // A file moved back before the start of the song by the input's delay.
        assert_eq!(punch_pass(-0.03, 4.0, 0.0, 2.0), Some(Pass { start: 0.0, offset: 0.03, length: 2.0 }));
    }
}
