//! More of takes: tracks recorded together are comped together, items can be
//! turned into takes, and a take can be edited in its own lane.
//!
//! Editing a take changes only the take. What plays is the comp, and it stays
//! as it is until a piece of the take is comped in again.

use crate::model::*;
use crate::takes::SAME_PLACE;

impl Project {
    /// The tracks comped together with `track`, itself included, in the
    /// project's order. A track in no group is alone.
    pub fn take_group(&self, track: TrackId) -> Vec<TrackId> {
        let group = self.take_groups.iter().find(|g| g.contains(&track));
        match group {
            Some(group) => self.tracks.iter().map(|t| t.id).filter(|id| group.contains(id)).collect(),
            None => vec![track],
        }
    }

    /// Puts tracks in one group, joining the groups they were in.
    pub fn join_take_group(&mut self, tracks: &[TrackId]) {
        let mut group: Vec<TrackId> = tracks.to_vec();
        self.take_groups.retain(|g| {
            let shares = g.iter().any(|t| tracks.contains(t));
            if shares {
                group.extend(g.iter().copied());
            }
            !shares
        });
        group.sort();
        group.dedup();
        if group.len() > 1 {
            self.take_groups.push(group);
        }
    }

    /// Takes a track out of its group, so that it is comped on its own.
    pub fn leave_take_group(&mut self, track: TrackId) -> bool {
        let Some(g) = self.take_groups.iter().position(|g| g.contains(&track)) else { return false };
        self.take_groups[g].retain(|t| *t != track);
        if self.take_groups[g].len() < 2 {
            self.take_groups.remove(g);
        }
        true
    }

    /// Groups `track` with the tracks recorded at the same time as its takes of
    /// `media`: those that hold takes at the same place for the same length.
    pub fn group_recorded_with(&mut self, track: TrackId, media: MediaId) {
        let Some(own) = self.track(track) else { return };
        let source = ClipSource::Audio { media };
        let mine: Vec<Clip> = own.takes.iter().flat_map(|l| &l.clips).filter(|c| c.source == source).cloned().collect();
        if mine.is_empty() {
            return;
        }
        let others: Vec<TrackId> = self
            .tracks
            .iter()
            .filter(|t| t.id != track)
            .filter(|t| {
                mine.iter().all(|m| t.takes.iter().flat_map(|l| &l.clips).any(|c| c.source != m.source && twins(c, m)))
            })
            .map(|t| t.id)
            .collect();
        if !others.is_empty() {
            let mut group = others;
            group.push(track);
            self.join_take_group(&group);
        }
    }

    /// Comps take lane `lane` of `track` between `from` and `to`, and the takes
    /// recorded with it on the tracks of its group.
    pub fn comp_together(&mut self, track: TrackId, lane: usize, from: f64, to: f64) -> Vec<ClipId> {
        let (from, to) = (from.min(to), from.max(to));
        let pieces: Vec<Clip> = self
            .track(track)
            .and_then(|t| t.takes.get(lane))
            .map(|l| l.clips.iter().filter(|c| c.start < to && c.end() > from).cloned().collect())
            .unwrap_or_default();
        let mut added = self.comp(track, lane, from, to);
        for other in self.take_group(track).into_iter().filter(|t| *t != track) {
            for piece in &pieces {
                let twin = self.track(other).and_then(|t| {
                    t.takes.iter().position(|l| l.clips.iter().any(|c| twins(c, piece)))
                });
                if let Some(twin_lane) = twin {
                    added.extend(self.comp(other, twin_lane, from.max(piece.start), to.min(piece.end())));
                }
            }
        }
        added
    }

    /// Makes a take play everywhere it has audio, with its group.
    pub fn use_take_together(&mut self, track: TrackId, lane: usize) -> bool {
        let Some(clips) = self.track(track).and_then(|t| t.takes.get(lane)).map(|l| l.clips.clone()) else {
            return false;
        };
        let mut used = false;
        for clip in clips {
            used |= !self.comp_together(track, lane, clip.start, clip.end()).is_empty();
        }
        used
    }

    /// Turns items of one track into takes, each in a lane of its own where
    /// they overlap. Where they overlap, the first in `clips` plays. Returns the clips
    /// that now play them.
    pub fn make_takes(&mut self, track: TrackId, clips: &[ClipId]) -> Vec<ClipId> {
        let Some(t) = self.track_index(track) else { return Vec::new() };
        let mut chosen: Vec<Clip> = Vec::new();
        self.tracks[t].clips.retain(|c| {
            let take = clips.contains(&c.id) && !c.is_midi();
            if take {
                chosen.push(c.clone());
            }
            !take
        });
        // In the order asked for.
        chosen.sort_by_key(|c| clips.iter().position(|id| *id == c.id));
        let mut placed = Vec::new();
        for clip in &chosen {
            let lane = self.free_lane(t, clip.start, clip.end());
            self.tracks[t].takes[lane].clips.push(clip.clone());
            self.tracks[t].takes[lane].clips.sort_by(|a, b| a.start.total_cmp(&b.start));
            placed.push((lane, clip.start, clip.end()));
        }
        // The last comped wins, so the first goes in last.
        let mut playing = Vec::new();
        for &(lane, a, b) in placed.iter().rev() {
            let added = self.comp(track, lane, a, b);
            playing.retain(|id| self.clip(*id).is_some());
            playing.extend(added);
        }
        playing.retain(|id| self.clip(*id).is_some());
        playing
    }

    /// Moves a take in its lane by `by` seconds, as far as the lane's other
    /// takes and the start of the timeline allow. Returns how far it moved.
    pub fn move_take(&mut self, track: TrackId, lane: usize, clip: ClipId, by: f64) -> f64 {
        let Some((clips, i)) = self.take_in(track, lane, clip) else { return 0.0 };
        let take = &clips[i];
        let lowest = i.checked_sub(1).map_or(0.0, |p| clips[p].end());
        let highest = clips.get(i + 1).map_or(f64::MAX, |n| n.start) - take.length;
        let start = (take.start + by).clamp(lowest.min(take.start), highest.max(take.start));
        let moved = start - clips[i].start;
        clips[i].start = start;
        moved
    }

    /// Moves a take's start or end to `to`, within its file and its lane.
    pub fn trim_take(&mut self, track: TrackId, lane: usize, clip: ClipId, start: bool, to: f64) -> bool {
        let source_end = |p: &Project, c: &Clip| {
            c.source.media().and_then(|m| p.media(m)).map_or(f64::MAX, |m| m.duration)
        };
        let Some(file_length) = self.take(track, lane, clip).map(|c| source_end(self, c)) else { return false };
        let Some((clips, i)) = self.take_in(track, lane, clip) else { return false };
        let lowest = i.checked_sub(1).map_or(0.0, |p| clips[p].end());
        let highest = clips.get(i + 1).map_or(f64::MAX, |n| n.start);
        let take = &mut clips[i];
        if start {
            let earliest = (take.start - take.offset / take.speed).max(lowest);
            let new_start = to.clamp(earliest.min(take.start), (take.end() - MIN_CLIP_LENGTH).max(take.start.min(earliest)));
            let end = take.end();
            take.offset = take.source_time(new_start).max(0.0);
            take.start = new_start;
            take.length = end - new_start;
        } else {
            let latest = (take.start + (file_length - take.offset) / take.speed).min(highest);
            take.length = (to.min(latest) - take.start).max(MIN_CLIP_LENGTH);
        }
        take.fit_part();
        crate::edit::clamp_fades(take);
        true
    }

    /// Cuts the take under `at` in two.
    pub fn split_take(&mut self, track: TrackId, lane: usize, at: f64) -> Option<ClipId> {
        let id = ClipId(self.alloc_id());
        let t = self.track_index(track)?;
        let clips = &mut self.tracks[t].takes.get_mut(lane)?.clips;
        let i = clips.iter().position(|c| at >= c.start + MIN_CLIP_LENGTH && at <= c.end() - MIN_CLIP_LENGTH)?;
        let mut right = clips[i].clone();
        let left = &mut clips[i];
        let end = left.end();
        left.length = at - left.start;
        left.fade_out = 0.0;
        left.fit_part();
        crate::edit::clamp_fades(left);
        right.id = id;
        right.offset = right.source_time(at);
        right.start = at;
        right.length = end - at;
        right.fade_in = 0.0;
        right.fit_part();
        crate::edit::clamp_fades(&mut right);
        clips.insert(i + 1, right);
        Some(id)
    }

    /// Deletes one take from a lane, and the lane once it is empty. What plays
    /// does not change.
    pub fn delete_take(&mut self, track: TrackId, lane: usize, clip: ClipId) -> bool {
        let Some((clips, i)) = self.take_in(track, lane, clip) else { return false };
        clips.remove(i);
        let empty = clips.is_empty();
        if empty {
            self.delete_take_lane(track, lane);
        }
        true
    }

    /// Whether the takes are grouped, which needs format 7.
    pub fn take_groups_need_format_7(&self) -> bool {
        self.take_groups.iter().any(|g| g.iter().filter(|t| self.track(**t).is_some()).count() > 1)
    }

    /// A take in a lane.
    pub fn take(&self, track: TrackId, lane: usize, clip: ClipId) -> Option<&Clip> {
        self.track(track)?.takes.get(lane)?.clips.iter().find(|c| c.id == clip)
    }

    /// A lane's takes, in order, and where `clip` is among them.
    fn take_in(&mut self, track: TrackId, lane: usize, clip: ClipId) -> Option<(&mut Vec<Clip>, usize)> {
        let clips = &mut self.track_mut(track)?.takes.get_mut(lane)?.clips;
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        let i = clips.iter().position(|c| c.id == clip)?;
        Some((clips, i))
    }
}

/// Two takes recorded at the same time: the same place, length and part of
/// their files.
fn twins(a: &Clip, b: &Clip) -> bool {
    (a.start - b.start).abs() < SAME_PLACE
        && (a.length - b.length).abs() < SAME_PLACE
        && (a.offset - b.offset).abs() < SAME_PLACE
        && a.speed == b.speed
}

#[cfg(test)]
mod tests {
    use crate::takes::Pass;
    use crate::*;

    /// Two tracks recorded together twice over the same two seconds.
    fn recorded_together() -> (Project, [TrackId; 2]) {
        let mut p = Project::default();
        let tracks = [p.add_track("Mic 1"), p.add_track("Mic 2")];
        for round in 0..2 {
            for (i, &t) in tracks.iter().enumerate() {
                let media = p.add_media(format!("take {round} {i}.wav").into(), 4.0, 1, 48_000);
                let pass = Pass { start: 1.0, offset: 0.0, length: 4.0 };
                p.record_takes(t, media, &[pass], 0).unwrap();
                p.group_recorded_with(t, media);
            }
        }
        (p, tracks)
    }

    fn plays(p: &Project, track: TrackId, at: f64) -> String {
        let t = p.track(track).unwrap();
        let clip = t.clips.iter().filter(|c| c.start <= at && c.end() > at).last().unwrap();
        let ClipSource::Audio { media } = clip.source else { panic!() };
        p.media(media).unwrap().name.clone()
    }

    #[test]
    fn tracks_recorded_together_are_comped_together() {
        let (mut p, [one, two]) = recorded_together();
        assert_eq!(p.take_group(one), [one, two]);
        assert!(plays(&p, one, 2.0).starts_with("take 1"));
        assert!(plays(&p, two, 2.0).starts_with("take 1"));
        // The first take of the first track, from 2 to 3 seconds.
        let lane = p.track(one).unwrap().takes.iter().position(|l| l.clips.iter().any(|c| c.name.starts_with("take 0"))).unwrap();
        p.comp_together(one, lane, 2.0, 3.0);
        assert!(plays(&p, one, 2.5).starts_with("take 0"));
        assert!(plays(&p, two, 2.5).starts_with("take 0"), "the other microphone of the same take");
        assert!(plays(&p, two, 4.0).starts_with("take 1"));
        assert!(p.take_groups_need_format_7() && p.needs_format_7());

        // On its own again.
        assert!(p.leave_take_group(two));
        assert_eq!(p.take_group(two), [two]);
        p.comp_together(one, 1 - lane, 2.0, 3.0);
        assert!(plays(&p, two, 2.5).starts_with("take 0"), "left alone");
        assert!(!p.take_groups_need_format_7(), "a group of one is no group");
        assert!(!p.needs_format_7());
    }

    #[test]
    fn a_track_recorded_alone_is_in_no_group() {
        let mut p = Project::default();
        let (a, b) = (p.add_track(""), p.add_track(""));
        for (t, start) in [(a, 1.0), (b, 3.0)] {
            for _ in 0..2 {
                let media = p.add_media("x.wav".into(), 2.0, 1, 48_000);
                p.record_takes(t, media, &[Pass { start, offset: 0.0, length: 2.0 }], 0).unwrap();
                p.group_recorded_with(t, media);
            }
        }
        assert_eq!(p.take_group(a), [a]);
        assert!(p.take_groups.is_empty());
    }

    #[test]
    fn items_become_takes_and_the_first_plays() {
        let mut p = Project::default();
        let t = p.add_track("");
        let names = ["first.wav", "second.wav", "third.wav"];
        let clips: Vec<ClipId> = names
            .iter()
            .map(|n| {
                let m = p.add_media((*n).into(), 3.0, 2, 48_000);
                p.add_audio_clip(t, m, 2.0).unwrap()
            })
            .collect();
        let other = p.add_media("other.wav".into(), 1.0, 2, 48_000);
        let kept = p.add_audio_clip(t, other, 8.0).unwrap();
        let playing = p.make_takes(t, &clips);
        assert_eq!(playing.len(), 1);
        let track = p.track(t).unwrap();
        assert_eq!(track.takes.len(), 3, "each in a lane of its own");
        assert_eq!(track.clips.len(), 2, "the comp and the item left alone");
        assert!(track.clips.iter().any(|c| c.id == kept));
        assert_eq!(plays(&p, t, 3.0), "first");
        assert!(p.make_takes(t, &[]).is_empty());
    }

    #[test]
    fn comping_keeps_a_takes_speed_and_pitch() {
        let mut p = Project::default();
        let t = p.add_track("");
        let m = p.add_media("slow.wav".into(), 10.0, 2, 48_000);
        let slow = p.add_audio_clip(t, m, 0.0).unwrap();
        {
            let clip = p.clip_mut(slow).unwrap();
            clip.speed = 0.5;
            clip.pitch = 3.0;
            clip.length = 8.0;
            clip.offset = 1.0;
        }
        let m2 = p.add_media("plain.wav".into(), 10.0, 2, 48_000);
        let plain = p.add_audio_clip(t, m2, 0.0).unwrap();
        p.make_takes(t, &[plain, slow]);
        let lane = p.track(t).unwrap().takes.iter().position(|l| l.clips[0].speed == 0.5).unwrap();
        let added = p.comp(t, lane, 2.0, 4.0);
        let piece = p.clip(added[0]).unwrap();
        assert_eq!((piece.speed, piece.pitch), (0.5, 3.0));
        // At 2 s into the timeline the take plays 1 s into its stretch: 1 + 2 * 0.5.
        assert!((piece.source_time(3.0) - 2.5).abs() < 1e-9);
        assert_eq!(p.track(t).unwrap().heard_parts(lane).len(), 1);
    }

    fn lane_of_two() -> (Project, TrackId, [ClipId; 2]) {
        let mut p = Project::default();
        let t = p.add_track("");
        let m = p.add_media("long.wav".into(), 20.0, 2, 48_000);
        let a = p.add_audio_clip(t, m, 1.0).unwrap();
        p.clip_mut(a).unwrap().length = 3.0;
        p.clip_mut(a).unwrap().offset = 2.0;
        let b = p.add_audio_clip(t, m, 8.0).unwrap();
        p.clip_mut(b).unwrap().length = 2.0;
        p.make_takes(t, &[a, b]);
        let lane = &p.track(t).unwrap().takes[0];
        assert_eq!(lane.clips.len(), 2, "side by side, one lane");
        let ids = [lane.clips[0].id, lane.clips[1].id];
        (p, t, ids)
    }

    #[test]
    fn a_take_moves_in_its_lane_without_reaching_its_neighbour() {
        let (mut p, t, [a, b]) = lane_of_two();
        let comp = p.track(t).unwrap().clips.clone();
        assert!((p.move_take(t, 0, a, 1.5) - 1.5).abs() < 1e-9);
        assert!((p.move_take(t, 0, a, 10.0) - 2.5).abs() < 1e-9, "stops at the next take, at 8 s");
        assert_eq!(p.move_take(t, 0, b, -100.0), 0.0, "and the other cannot pass it");
        assert!((p.move_take(t, 0, a, -100.0) + 5.0).abs() < 1e-9, "not before zero");
        assert_eq!(p.track(t).unwrap().clips, comp, "what plays is left alone");
    }

    #[test]
    fn a_take_is_trimmed_within_its_file_and_lane_split_and_deleted() {
        let (mut p, t, [a, b]) = lane_of_two();
        let take = |p: &Project, id: ClipId| p.track(t).unwrap().takes[0].clips.iter().find(|c| c.id == id).cloned().unwrap();
        assert!(p.trim_take(t, 0, a, true, 0.0));
        assert!((take(&p, a).start - 0.0).abs() < 1e-9, "its file had 2 s before");
        assert!((take(&p, a).offset - 1.0).abs() < 1e-9);
        assert!(p.trim_take(t, 0, a, false, 12.0));
        assert!((take(&p, a).end() - 8.0).abs() < 1e-9, "up to the next take");
        assert!(p.trim_take(t, 0, b, false, 100.0));
        assert!((take(&p, b).end() - 28.0).abs() < 1e-9, "the end of its file, 20 s after its start");

        let right = p.split_take(t, 0, 5.0).unwrap();
        assert_eq!(p.track(t).unwrap().takes[0].clips.len(), 3);
        assert!((take(&p, right).start - 5.0).abs() < 1e-9);
        assert!((take(&p, right).offset - 6.0).abs() < 1e-9);
        assert!(p.split_take(t, 0, 30.0).is_none());

        let comp = p.track(t).unwrap().clips.clone();
        for id in [a, right, b] {
            assert!(p.delete_take(t, 0, id));
        }
        assert!(p.track(t).unwrap().takes.is_empty(), "the empty lane goes");
        assert_eq!(p.track(t).unwrap().clips, comp, "what plays stays");
    }
}
