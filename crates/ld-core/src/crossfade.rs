//! Crossfades that dragging does not make on its own: an item wholly inside
//! another, and overlaps that are there already.
//!
//! An item dropped wholly inside another cuts that one in two around it, as
//! comping does, so that it fades out where the inner one starts and back in
//! where it ends. Nothing here runs when a project is opened.

use crate::model::*;
use crate::takes::COMP_CROSSFADE;

/// Times closer than this are the same.
const SAME_TIME: f64 = 1.0e-6;

impl Project {
    /// After items were moved, each one that now lies wholly inside another on
    /// its track, and did not before, is crossfaded into it at both ends. So is
    /// one moved over a shorter one that it now holds.
    pub fn crossfade_inside(&mut self, before: &Project, moved: &[ClipId]) {
        let was = inside(before, |a, b| moved.contains(&a) || moved.contains(&b));
        self.cut_round_each(|a, b| (moved.contains(&a) || moved.contains(&b)) && !was.contains(&(a, b)));
    }

    /// Crossfades the overlaps among `clips`: an overlap at an edge over its
    /// whole length, an item inside another at both ends. Returns how many it
    /// crossfaded.
    pub fn crossfade_existing(&mut self, clips: &[ClipId]) -> usize {
        let mut done = 0;
        for (first, second, over) in edges(self, clips) {
            self.set_clip_fades(first, None, Some(over));
            self.set_clip_fades(second, Some(over), None);
            done += 1;
        }
        done + self.cut_round_each(|a, b| clips.contains(&a) && clips.contains(&b))
    }

    /// How many overlaps among `clips` have no crossfade.
    pub fn overlaps_without_crossfade(&self, clips: &[ClipId]) -> usize {
        edges(self, clips).len() + inside(self, |a, b| clips.contains(&a) && clips.contains(&b)).len()
    }

    /// Cuts each item in two round every one inside it, where `pick` takes the
    /// pair. Returns how many cuts it made. An item with several inside it is
    /// cut round each in the piece that holds it by then, and the longest go
    /// first, so that one inside one inside another is cut round in order.
    fn cut_round_each(&mut self, pick: impl Fn(ClipId, ClipId) -> bool) -> usize {
        let wanted = inside(self, pick);
        // Each piece cut off, and the item it came from.
        let mut pieces: Vec<(ClipId, ClipId)> = Vec::new();
        let mut done = 0;
        loop {
            let of = |id: ClipId| pieces.iter().find(|p| p.0 == id).map_or(id, |p| p.1);
            let length = |id: ClipId| self.clip(id).map_or(0.0, |c| c.length);
            let next = inside(self, |a, b| wanted.contains(&(of(a), of(b))))
                .into_iter()
                .max_by(|a, b| length(a.1).total_cmp(&length(b.1)));
            let Some((outer, inner)) = next else { return done };
            let from = of(outer);
            let Some(piece) = self.cut_round(outer, inner) else { return done };
            pieces.push((piece, from));
            done += 1;
        }
    }

    /// Cuts `outer` in two round `inner`, each part overlapping it by a short
    /// crossfade. Returns the new, later part.
    fn cut_round(&mut self, outer: ClipId, inner: ClipId) -> Option<ClipId> {
        let (o, i) = (self.clip(outer).cloned()?, self.clip(inner).cloned()?);
        let (t, _) = self.locate_clip(outer)?;
        let fade = COMP_CROSSFADE.min(i.length / 2.0);
        let mut left = o.clone();
        left.length = i.start + fade - o.start;
        left.fade_out = fade;
        left.fit_part();
        crate::edit::clamp_fades(&mut left);
        let mut right = o.clone();
        right.id = ClipId(self.alloc_id());
        let at = i.end() - fade;
        right.offset = o.source_time(at);
        right.start = at;
        right.length = o.end() - at;
        right.fade_in = fade;
        right.fit_part();
        crate::edit::clamp_fades(&mut right);
        let piece = right.id;
        let clips = &mut self.tracks[t].clips;
        if let Some(c) = clips.iter_mut().find(|c| c.id == outer) {
            *c = left;
        }
        clips.push(right);
        if let Some(c) = clips.iter_mut().find(|c| c.id == inner) {
            c.fade_in = c.fade_in.max(fade);
            c.fade_out = c.fade_out.max(fade);
            crate::edit::clamp_fades(c);
        }
        Some(piece)
    }
}

/// Whether `outer` holds `inner` with room at both ends.
fn holds(outer: &Clip, inner: &Clip) -> bool {
    outer.start + SAME_TIME < inner.start && inner.end() + SAME_TIME < outer.end()
}

/// `(outer, inner)` for each audio item wholly inside another on its track,
/// where `pick` takes the pair.
fn inside(project: &Project, pick: impl Fn(ClipId, ClipId) -> bool) -> Vec<(ClipId, ClipId)> {
    let mut pairs = Vec::new();
    for track in &project.tracks {
        let audio = || track.clips.iter().filter(|c| !c.is_midi());
        for outer in audio() {
            for inner in audio().filter(|i| holds(outer, i) && pick(outer.id, i.id)) {
                pairs.push((outer.id, inner.id));
            }
        }
    }
    pairs
}

/// `(first, second, overlap)` for each overlap at an edge among `clips` whose
/// fades do not cover it.
fn edges(project: &Project, clips: &[ClipId]) -> Vec<(ClipId, ClipId, f64)> {
    let mut pairs = Vec::new();
    for track in &project.tracks {
        let audio = || track.clips.iter().filter(|c| !c.is_midi() && clips.contains(&c.id));
        for first in audio() {
            for second in audio() {
                let over = first.end() - second.start;
                let edge = first.start + SAME_TIME < second.start
                    && over > SAME_TIME
                    && second.end() > first.end() + SAME_TIME;
                if edge && (first.fade_out < over - SAME_TIME || second.fade_in < over - SAME_TIME) {
                    pairs.push((first.id, second.id, over));
                }
            }
        }
    }
    pairs
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn two(outer: (f64, f64), inner: (f64, f64)) -> (Project, TrackId, ClipId, ClipId) {
        let mut p = Project::default();
        let t = p.add_track("");
        let m = p.add_media("a.wav".into(), 30.0, 2, 48_000);
        let a = p.add_audio_clip(t, m, outer.0).unwrap();
        p.clip_mut(a).unwrap().length = outer.1 - outer.0;
        let b = p.add_audio_clip(t, m, inner.0).unwrap();
        p.clip_mut(b).unwrap().length = inner.1 - inner.0;
        (p, t, a, b)
    }

    fn sorted(p: &Project, t: TrackId) -> Vec<Clip> {
        let mut clips = p.track(t).unwrap().clips.clone();
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        clips
    }

    #[test]
    fn an_item_dropped_inside_another_fades_at_both_ends() {
        let (mut p, t, _outer, inner) = two((0.0, 10.0), (20.0, 22.0));
        let before = p.clone();
        p.clip_mut(inner).unwrap().start = 4.0;
        p.crossfade_inside(&before, &[inner]);
        let clips = sorted(&p, t);
        assert_eq!(clips.len(), 3, "the outer one is cut in two");
        let (left, mid, right) = (&clips[0], &clips[1], &clips[2]);
        let x = COMP_CROSSFADE;
        assert_eq!(mid.id, inner);
        assert!((left.end() - (4.0 + x)).abs() < 1e-9 && (left.fade_out - x).abs() < 1e-9);
        assert!((right.start - (6.0 - x)).abs() < 1e-9 && (right.fade_in - x).abs() < 1e-9);
        assert!((mid.fade_in - x).abs() < 1e-9 && (mid.fade_out - x).abs() < 1e-9);
        assert!((right.source_time(7.0) - 7.0).abs() < 1e-9, "the right part plays what it did");
        assert!((right.end() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn an_item_already_inside_is_left_as_it_was() {
        let (mut p, t, _outer, inner) = two((0.0, 10.0), (4.0, 6.0));
        let before = p.clone();
        p.clip_mut(inner).unwrap().start = 4.5;
        p.crossfade_inside(&before, &[inner]);
        assert_eq!(sorted(&p, t).len(), 2);
    }

    #[test]
    fn overlaps_already_there_are_crossfaded_when_asked() {
        let mut p = Project::default();
        let t = p.add_track("");
        let m = p.add_media("a.wav".into(), 30.0, 2, 48_000);
        let a = p.add_audio_clip(t, m, 0.0).unwrap();
        p.clip_mut(a).unwrap().length = 4.0;
        let b = p.add_audio_clip(t, m, 3.0).unwrap();
        p.clip_mut(b).unwrap().length = 4.0;
        let c = p.add_audio_clip(t, m, 10.0).unwrap();
        p.clip_mut(c).unwrap().length = 6.0;
        let d = p.add_audio_clip(t, m, 12.0).unwrap();
        p.clip_mut(d).unwrap().length = 1.0;
        let all = [a, b, c, d];
        assert_eq!(p.overlaps_without_crossfade(&all), 2);
        assert_eq!(p.crossfade_existing(&all), 2);
        assert!((p.clip(a).unwrap().fade_out - 1.0).abs() < 1e-9);
        assert!((p.clip(b).unwrap().fade_in - 1.0).abs() < 1e-9);
        assert_eq!(sorted(&p, t).len(), 5, "the one round d is cut in two");
        assert_eq!(p.overlaps_without_crossfade(&p.track(t).unwrap().clips.iter().map(|c| c.id).collect::<Vec<_>>()), 0);
        assert_eq!(p.crossfade_existing(&all), 0, "nothing left to do");
    }

    #[test]
    fn opening_a_project_with_overlaps_changes_nothing() {
        let (p, _t, _a, _b) = two((0.0, 10.0), (4.0, 6.0));
        let dir = std::env::temp_dir().join(format!("wren-xfade-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("song.wren");
        persist::save(&p, &file).unwrap();
        let opened = persist::load(&file).unwrap();
        assert_eq!(opened.tracks, p.tracks);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two items in one longer one: what plays is the longer one's start, the
    /// first, the longer one's middle, the second and its end.
    fn check_two_inside(p: &Project, t: TrackId) {
        let x = COMP_CROSSFADE;
        let clips = sorted(p, t);
        let spans: Vec<(f64, f64)> = clips.iter().map(|c| (c.start, c.end())).collect();
        let wanted = [(0.0, 2.0 + x), (2.0, 3.0), (3.0 - x, 6.0 + x), (6.0, 7.0), (7.0 - x, 10.0)];
        assert_eq!(spans.len(), wanted.len(), "{spans:?}");
        for (is, want) in spans.iter().zip(wanted) {
            assert!((is.0 - want.0).abs() < 1.0e-9 && (is.1 - want.1).abs() < 1.0e-9, "{spans:?}");
        }
        for i in [0, 2, 4] {
            assert!((clips[i].offset - clips[i].start).abs() < 1.0e-9, "the longer one plays on where it was");
        }
    }

    #[test]
    fn two_items_dropped_inside_another_are_each_cut_round() {
        for second_first in [false, true] {
            let (mut p, t, _, one) = two((0.0, 10.0), (20.0, 21.0));
            let m = p.clip(one).unwrap().source.media().unwrap();
            let two = p.add_audio_clip(t, m, 24.0).unwrap();
            p.clip_mut(two).unwrap().length = 1.0;
            let before = p.clone();
            let (first, second) = if second_first { (two, one) } else { (one, two) };
            p.clip_mut(first).unwrap().start = 2.0;
            p.clip_mut(second).unwrap().start = 6.0;
            p.crossfade_inside(&before, &[one, two]);
            check_two_inside(&p, t);
        }
    }

    #[test]
    fn two_items_already_inside_another_are_each_cut_round() {
        let (mut p, t, outer, one) = two((0.0, 10.0), (2.0, 3.0));
        let m = p.clip(one).unwrap().source.media().unwrap();
        let two = p.add_audio_clip(t, m, 6.0).unwrap();
        p.clip_mut(two).unwrap().length = 1.0;
        assert_eq!(p.crossfade_existing(&[outer, one, two]), 2);
        check_two_inside(&p, t);
        assert_eq!(p.overlaps_without_crossfade(&p.track(t).unwrap().clips.iter().map(|c| c.id).collect::<Vec<_>>()), 0);
    }
}
