//! Editing automation beyond one point at a time: bending a line, moving and
//! deleting several points, writing a setting as it is moved while the song
//! plays, and carrying points along with an item that is moved.

use crate::automation::{AutoPoint, AutoTarget, Envelope};
use crate::model::*;

/// An item moved from track `from` at `start..end` by `shift` onto track `to`.
#[derive(Clone, Copy, Debug)]
pub struct Carried {
    pub from: TrackId,
    pub to: TrackId,
    pub start: f64,
    pub end: f64,
    pub shift: f64,
}

impl Project {
    /// Bends the line from point `index` to the next one. See [`crate::automation::bent`].
    pub fn set_auto_bend(&mut self, owner: Option<TrackId>, target: &AutoTarget, index: usize, bend: f32) {
        if let Some(point) = self.envelope_mut(owner, target).and_then(|e| e.points.get_mut(index)) {
            point.bend = if bend.is_finite() { bend.clamp(-1.0, 1.0) } else { 0.0 };
        }
    }

    /// Says that an envelope belongs to a switch or a list, so it moves in steps.
    pub fn set_auto_steps(&mut self, owner: Option<TrackId>, target: &AutoTarget) {
        if let Some(envelope) = self.envelope_mut(owner, target) {
            envelope.steps = true;
        }
    }

    /// Moves several points of one envelope by the same time and height. The
    /// time is held back so that none passes a point that is not moving, or
    /// goes before the start; each height stops at the top and bottom.
    pub fn move_auto_points(&mut self, owner: Option<TrackId>, target: &AutoTarget, indices: &[usize], by_time: f64, by_value: f32) {
        let Some(envelope) = self.envelope_mut(owner, target) else { return };
        let points = &mut envelope.points;
        let moving: Vec<usize> = (0..points.len()).filter(|i| indices.contains(i)).collect();
        let (mut earliest, mut latest) = (f64::MIN, f64::MAX);
        for &i in &moving {
            let before = (0..i).rev().find(|j| !moving.contains(j)).map_or(0.0, |j| points[j].time);
            let after = (i + 1..points.len()).find(|j| !moving.contains(j)).map(|j| points[j].time);
            earliest = earliest.max(before - points[i].time);
            if let Some(after) = after {
                latest = latest.min(after - points[i].time);
            }
        }
        let shift = by_time.clamp(earliest.min(0.0), latest.max(0.0));
        for &i in &moving {
            points[i].time = (points[i].time + shift).max(0.0);
            points[i].value = (points[i].value + by_value).clamp(0.0, 1.0);
        }
    }

    /// Removes several points, and the envelope with its last point.
    pub fn remove_auto_points(&mut self, owner: Option<TrackId>, target: &AutoTarget, indices: &[usize]) {
        let Some(automation) = self.automation_mut(owner) else { return };
        let Some(e) = automation.iter().position(|e| e.target == *target) else { return };
        let mut index = 0;
        automation[e].points.retain(|_| {
            index += 1;
            !indices.contains(&(index - 1))
        });
        if automation[e].points.is_empty() {
            automation.remove(e);
        }
    }

    /// The points of an envelope from `from` to `to` in time and from `low`
    /// to `high` in height.
    pub fn auto_points_in(&self, owner: Option<TrackId>, target: &AutoTarget, times: (f64, f64), heights: (f32, f32)) -> Vec<usize> {
        let Some(envelope) = self.envelope(owner, target) else { return Vec::new() };
        let inside = |p: &AutoPoint| (times.0..=times.1).contains(&p.time) && (heights.0..=heights.1).contains(&p.value);
        envelope.points.iter().enumerate().filter(|(_, p)| inside(p)).map(|(i, _)| i).collect()
    }

    /// Starts writing a setting at `time`: the line jumps there from what it
    /// was, `before`, to `value`.
    pub fn write_auto_start(&mut self, owner: Option<TrackId>, target: &AutoTarget, time: f64, before: f32, value: f32) {
        if self.add_auto_point(owner, target, time, before).is_some() {
            self.add_auto_point(owner, target, time, value);
        }
    }

    /// Writes `value` at `time`, replacing what was after `from`, the time of
    /// the last value written.
    pub fn write_auto(&mut self, owner: Option<TrackId>, target: &AutoTarget, from: f64, time: f64, value: f32) {
        if time <= from {
            return;
        }
        let Some(envelope) = self.envelope_mut(owner, target) else { return };
        let points = &mut envelope.points;
        points.retain(|p| p.time <= from || p.time > time);
        let at = points.partition_point(|p| p.time <= time);
        points.insert(at, AutoPoint::new(time, value.clamp(0.0, 1.0)));
        // A point on the straight line between its neighbours adds nothing,
        // so a setting held still leaves no trail of points.
        if at >= 2 {
            let (a, b, c) = (points[at - 2], points[at - 1], points[at]);
            if a.time < b.time && b.time < c.time && a.bend == 0.0 && b.bend == 0.0 {
                let line = a.value + (c.value - a.value) * ((b.time - a.time) / (c.time - a.time)) as f32;
                if (line - b.value).abs() < 1e-4 {
                    points.remove(at - 1);
                }
            }
        }
    }

    /// Ends writing at `time`, where the line goes back to what it was, `after`.
    pub fn write_auto_end(&mut self, owner: Option<TrackId>, target: &AutoTarget, from: f64, time: f64, value: f32, after: f32) {
        self.write_auto(owner, target, from, time, value);
        self.add_auto_point(owner, target, time, after);
    }

    /// Carries the points of track `from` between `start` and `end` along
    /// with an item moved by `shift` onto track `to`. Points already where they
    /// land are replaced. To another track, only volume, pan, mute and solo go
    /// along: its sends and effects are its own.
    pub fn carry_automation(&mut self, from: TrackId, to: TrackId, start: f64, end: f64, shift: f64) {
        self.carry_automation_of(&[Carried { from, to, start, end, shift }]);
    }

    /// Carries the points under several moved items at once, so that what one
    /// item brings is not taken again by another.
    pub fn carry_automation_of(&mut self, moves: &[Carried]) {
        let mut taken: Vec<(usize, AutoTarget, bool, Vec<AutoPoint>)> = Vec::new();
        for (n, carried) in moves.iter().enumerate() {
            if carried.shift == 0.0 && carried.from == carried.to {
                continue;
            }
            let Some(source) = self.track_mut(carried.from) else { continue };
            for envelope in &mut source.automation {
                if carried.from != carried.to && !envelope.target.is_switch() && !matches!(envelope.target, AutoTarget::Volume | AutoTarget::Pan) {
                    continue;
                }
                let inside = |p: &AutoPoint| (carried.start..=carried.end).contains(&p.time);
                let points: Vec<AutoPoint> = envelope.points.iter().copied().filter(inside).collect();
                if !points.is_empty() {
                    envelope.points.retain(|p| !inside(p));
                    taken.push((n, envelope.target.clone(), envelope.steps, points));
                }
            }
            source.automation.retain(|e| !e.points.is_empty());
        }
        // Where they land is cleared first, then filled.
        for (n, target, ..) in &taken {
            let carried = &moves[*n];
            let (low, high) = (carried.start + carried.shift, carried.end + carried.shift);
            if let Some(envelope) = self.automation_mut(Some(carried.to)).and_then(|a| a.iter_mut().find(|e| e.target == *target)) {
                envelope.points.retain(|p| !(low..=high).contains(&p.time));
            }
        }
        for (n, target, steps, points) in taken {
            let carried = &moves[n];
            let Some(automation) = self.automation_mut(Some(carried.to)) else { continue };
            let envelope = match automation.iter().position(|e| e.target == target) {
                Some(i) => &mut automation[i],
                None => {
                    automation.push(Envelope { target, points: Vec::new(), steps });
                    automation.last_mut().expect("just added")
                }
            };
            for point in points {
                let point = AutoPoint { time: (point.time + carried.shift).max(0.0), ..point };
                let at = envelope.points.partition_point(|p| p.time <= point.time);
                envelope.points.insert(at, point);
            }
        }
        for track in &mut self.tracks {
            track.automation.retain(|e| !e.points.is_empty());
        }
    }

    /// Whether automation uses what versions before format 7 do not know:
    /// bent lines, switches and lists, or points that move with items.
    pub fn automation_needs_format_7(&self) -> bool {
        let envelopes = self.tracks.iter().flat_map(|t| &t.automation).chain(&self.master.automation);
        self.automation_follows_items || envelopes.into_iter().any(|e| e.steps || matches!(e.target, AutoTarget::SendPan { .. }) || e.points.iter().any(|p| p.bend != 0.0))
    }
}

#[cfg(test)]
fn points(envelope: Option<&Envelope>) -> Vec<AutoPoint> {
    envelope.map(|e| e.points.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::bent;

    fn times_values(p: &Project, owner: Option<TrackId>, target: &AutoTarget) -> Vec<(f64, f32)> {
        points(p.envelope(owner, target)).iter().map(|x| (x.time, x.value)).collect()
    }

    fn with_points(points: &[(f64, f32)]) -> (Project, Option<TrackId>) {
        let mut p = Project::default();
        let t = Some(p.add_track("a"));
        for &(time, value) in points {
            p.add_auto_point(t, &AutoTarget::Volume, time, value);
        }
        (p, t)
    }

    #[test]
    fn a_bent_line_keeps_its_ends_and_bows_one_way_or_the_other() {
        assert_eq!(bent(0.5, 0.0), 0.5);
        for bend in [-1.0, -0.4, 0.4, 1.0] {
            assert_eq!(bent(0.0, bend), 0.0);
            assert_eq!(bent(1.0, bend), 1.0);
        }
        assert!(bent(0.5, 0.5) > 0.6, "fast first");
        assert!(bent(0.5, -0.5) < 0.4, "slow first");
        assert!(bent(0.5, 1.0) > bent(0.5, 0.5));

        let (mut p, t) = with_points(&[(0.0, 0.0), (2.0, 1.0), (4.0, 0.0)]);
        p.set_auto_bend(t, &AutoTarget::Volume, 0, 0.5);
        let e = p.envelope(t, &AutoTarget::Volume).unwrap();
        assert!((e.value_at(1.0) - bent(0.5, 0.5)).abs() < 1e-6);
        assert!((e.value_at(3.0) - 0.5).abs() < 1e-6, "the next line stays straight");
        p.set_auto_bend(t, &AutoTarget::Volume, 1, -3.0);
        assert_eq!(p.envelope(t, &AutoTarget::Volume).unwrap().points[1].bend, -1.0, "held to the range");
    }

    #[test]
    fn a_straight_point_is_saved_as_before_and_a_bent_one_needs_format_7() {
        let (mut p, t) = with_points(&[(0.0, 0.0), (2.0, 1.0)]);
        let saved = serde_json::to_string(&p.envelope(t, &AutoTarget::Volume).unwrap().points[0]).unwrap();
        assert!(!saved.contains("bend"), "{saved}");
        assert!(!p.automation_needs_format_7());
        p.set_auto_bend(t, &AutoTarget::Volume, 0, 0.3);
        assert!(p.automation_needs_format_7());
        let old: AutoPoint = serde_json::from_str(r#"{"time": 1.0, "value": 0.5}"#).unwrap();
        assert_eq!(old.bend, 0.0);
    }

    #[test]
    fn a_switch_or_a_list_goes_in_steps() {
        let (mut p, t) = with_points(&[(1.0, 0.0), (3.0, 1.0)]);
        assert!((p.envelope(t, &AutoTarget::Volume).unwrap().value_at(2.0) - 0.5).abs() < 1e-6);
        p.set_auto_steps(t, &AutoTarget::Volume);
        let e = p.envelope(t, &AutoTarget::Volume).unwrap();
        assert_eq!(e.value_at(0.0), 0.0);
        assert_eq!(e.value_at(2.9), 0.0, "held until the next point");
        assert_eq!(e.value_at(3.0), 1.0);
        assert!(p.automation_needs_format_7());
    }

    #[test]
    fn several_points_move_together_and_stop_at_a_point_that_stays() {
        let (mut p, t) = with_points(&[(1.0, 0.2), (2.0, 0.5), (3.0, 0.9), (5.0, 0.3)]);
        let volume = AutoTarget::Volume;
        p.move_auto_points(t, &volume, &[1, 2], 0.5, 0.2);
        assert_eq!(times_values(&p, t, &volume), [(1.0, 0.2), (2.5, 0.7), (3.5, 1.0), (5.0, 0.3)]);
        p.move_auto_points(t, &volume, &[1, 2], 10.0, 0.0);
        assert_eq!(times_values(&p, t, &volume)[2].0, 5.0, "up to the point that stays");
        assert_eq!(times_values(&p, t, &volume)[1].0, 4.0, "and the others as far");
        p.move_auto_points(t, &volume, &[0, 1, 2], -9.0, 0.0);
        assert_eq!(times_values(&p, t, &volume)[0].0, 0.0, "not before the start");
        assert_eq!(times_values(&p, t, &volume)[1].0, 3.0);

        assert_eq!(p.auto_points_in(t, &volume, (0.0, 3.5), (0.0, 1.0)), [0, 1]);
        assert_eq!(p.auto_points_in(t, &volume, (0.0, 9.0), (0.5, 1.0)), [1, 2]);
        p.remove_auto_points(t, &volume, &[0, 2]);
        assert_eq!(times_values(&p, t, &volume), [(3.0, 0.7), (5.0, 0.3)]);
        p.remove_auto_points(t, &volume, &[0, 1]);
        assert!(p.envelope(t, &volume).is_none());
    }

    #[test]
    fn writing_replaces_what_was_passed_over_and_leaves_the_rest() {
        let (mut p, t) = with_points(&[(0.0, 0.5), (2.0, 0.5), (10.0, 0.5)]);
        let volume = AutoTarget::Volume;
        p.write_auto_start(t, &volume, 1.0, 0.5, 0.8);
        p.write_auto(t, &volume, 1.0, 1.5, 0.9);
        p.write_auto(t, &volume, 1.5, 2.5, 0.6);
        p.write_auto_end(t, &volume, 2.5, 3.0, 0.6, 0.5);
        let written = times_values(&p, t, &volume);
        assert_eq!(written, [(0.0, 0.5), (1.0, 0.5), (1.0, 0.8), (1.5, 0.9), (2.5, 0.6), (3.0, 0.6), (3.0, 0.5), (10.0, 0.5)]);

        // A setting held still writes no point for every frame.
        let (mut p, t) = with_points(&[]);
        p.write_auto_start(t, &volume, 0.0, 0.5, 0.7);
        for i in 1..50 {
            p.write_auto(t, &volume, f64::from(i - 1) * 0.02, f64::from(i) * 0.02, 0.7);
        }
        assert!(times_values(&p, t, &volume).len() <= 3, "{:?}", times_values(&p, t, &volume));
        assert!((p.envelope(t, &volume).unwrap().value_at(0.9) - 0.7).abs() < 1e-6);
    }

    #[test]
    fn points_go_with_a_moved_item_and_replace_those_where_it_lands() {
        let mut p = Project::default();
        let (a, b) = (p.add_track("a"), p.add_track("b"));
        let fx = p.add_fx(Some(a), "gain", Default::default()).unwrap();
        let gain = AutoTarget::Param { fx, param: "gain_db".into() };
        for (time, value) in [(0.5, 0.1), (1.0, 0.2), (2.0, 0.3), (4.5, 0.4), (6.0, 0.5)] {
            p.add_auto_point(Some(a), &AutoTarget::Volume, time, value);
            p.add_auto_point(Some(a), &gain, time, value);
        }
        p.carry_automation(a, a, 1.0, 2.0, 3.0);
        assert_eq!(times_values(&p, Some(a), &AutoTarget::Volume), [(0.5, 0.1), (4.0, 0.2), (5.0, 0.3), (6.0, 0.5)]);
        assert_eq!(times_values(&p, Some(a), &gain)[1], (4.0, 0.2), "an effect's points go along on the same track");

        p.carry_automation(a, b, 4.0, 5.0, -4.0);
        // Two items side by side, moved right together: each takes only its own.
        p.add_auto_point(Some(b), &AutoTarget::Volume, 2.0, 0.6);
        p.carry_automation_of(&[
            Carried { from: b, to: b, start: 0.0, end: 1.0, shift: 1.0 },
            Carried { from: b, to: b, start: 1.5, end: 2.5, shift: 1.0 },
        ]);
        assert_eq!(times_values(&p, Some(b), &AutoTarget::Volume), [(1.0, 0.2), (2.0, 0.3), (3.0, 0.6)]);
        assert_eq!(times_values(&p, Some(a), &AutoTarget::Volume), [(0.5, 0.1), (6.0, 0.5)]);
        assert_eq!(times_values(&p, Some(a), &gain).len(), 4, "the effect stays on its track");
    }

    #[test]
    fn the_switch_to_move_points_with_items_needs_format_7() {
        let mut p = Project::default();
        assert!(!p.automation_follows_items);
        p.automation_follows_items = true;
        assert!(p.automation_needs_format_7());
        assert!(p.needs_format_7());
    }
}
