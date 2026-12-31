//! Tempo changes, and the one place that turns time into beats and back.
//!
//! A project starts at `Project::tempo_bpm`. Each [`TempoChange`] sets a new
//! tempo from a point counted in quarter notes, so that a change stays on its
//! beat when a tempo before it changes. Items, notes and markers stay where
//! they are in seconds. A project without changes uses the same sums as before
//! there were any (see `time.rs`), so it plays, looks and saves exactly as it did.

use crate::model::{MAX_TEMPO_BPM, MIN_TEMPO_BPM, Project};
use serde::{Deserialize, Serialize};

/// From `quarters` on, the tempo is `bpm`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoChange {
    /// Where it takes effect, in quarter notes from the start.
    pub quarters: f64,
    pub bpm: f64,
}

/// One stretch of steady tempo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub quarters: f64,
    pub seconds: f64,
    pub bpm: f64,
}

impl Segment {
    pub fn seconds_per_quarter(&self) -> f64 {
        60.0 / self.bpm
    }
}

/// The tempo through a project: steady stretches, the first starting at 0.
#[derive(Clone, Debug, PartialEq)]
pub struct TempoMap {
    segments: Vec<Segment>,
}

impl TempoMap {
    /// From the tempo at the start and the changes after it, in any order. A
    /// change at or before the start replaces the starting tempo.
    pub fn new(start_bpm: f64, changes: &[TempoChange]) -> Self {
        let mut sorted: Vec<TempoChange> = changes.iter().copied().filter(|c| c.quarters.is_finite() && c.bpm > 0.0).collect();
        sorted.sort_by(|a, b| a.quarters.total_cmp(&b.quarters));
        let mut segments = vec![Segment { quarters: 0.0, seconds: 0.0, bpm: start_bpm.max(1.0) }];
        for change in sorted {
            let last = *segments.last().unwrap_or(&segments[0]);
            let quarters = change.quarters.max(0.0);
            if quarters <= last.quarters {
                segments.pop();
                segments.push(Segment { bpm: change.bpm, ..last });
                continue;
            }
            let seconds = last.seconds + (quarters - last.quarters) * last.seconds_per_quarter();
            segments.push(Segment { quarters, seconds, bpm: change.bpm });
        }
        Self { segments }
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// The stretch that holds `seconds`; the first one before the start.
    pub fn segment_at(&self, seconds: f64) -> &Segment {
        let i = self.segments.partition_point(|s| s.seconds <= seconds).saturating_sub(1);
        &self.segments[i]
    }

    fn segment_at_quarter(&self, quarters: f64) -> &Segment {
        let i = self.segments.partition_point(|s| s.quarters <= quarters).saturating_sub(1);
        &self.segments[i]
    }

    pub fn quarters_at(&self, seconds: f64) -> f64 {
        let s = self.segment_at(seconds);
        s.quarters + (seconds - s.seconds) / s.seconds_per_quarter()
    }

    pub fn seconds_at(&self, quarters: f64) -> f64 {
        let s = self.segment_at_quarter(quarters);
        s.seconds + (quarters - s.quarters) * s.seconds_per_quarter()
    }

    pub fn bpm_at(&self, seconds: f64) -> f64 {
        self.segment_at(seconds).bpm
    }
}

impl Project {
    /// Sets the tempo at `seconds`: the change in force there, or the starting
    /// tempo before the first change.
    pub fn set_tempo_at(&mut self, seconds: f64, bpm: f64) {
        if !bpm.is_finite() {
            return;
        }
        let old = self.tempo_map();
        let quarters = old.quarters_at(seconds);
        let bpm = bpm.clamp(MIN_TEMPO_BPM, MAX_TEMPO_BPM);
        let before = self.tempo_changes.iter_mut().filter(|c| c.quarters <= quarters + 1e-9).max_by(|a, b| a.quarters.total_cmp(&b.quarters));
        match before {
            Some(change) => change.bpm = bpm,
            None => self.tempo_bpm = bpm,
        }
        self.follow_tempo(&old);
    }

    /// Changes the tempo to `bpm` from `quarters` on, replacing a change there.
    /// At the start it sets the starting tempo. Gives the change's place in
    /// `tempo_changes`, if it is one.
    pub fn put_tempo_change(&mut self, quarters: f64, bpm: f64) -> Option<usize> {
        let old = self.tempo_map();
        let index = self.place_tempo_change(quarters, bpm);
        self.follow_tempo(&old);
        index
    }

    /// [`Project::put_tempo_change`], leaving items where they are.
    fn place_tempo_change(&mut self, quarters: f64, bpm: f64) -> Option<usize> {
        if !quarters.is_finite() || !bpm.is_finite() {
            return None;
        }
        let bpm = bpm.clamp(MIN_TEMPO_BPM, MAX_TEMPO_BPM);
        if quarters <= SAME {
            self.tempo_bpm = bpm;
            return None;
        }
        self.tempo_changes.retain(|c| (c.quarters - quarters).abs() > SAME);
        self.tempo_changes.push(TempoChange { quarters, bpm });
        self.tempo_changes.sort_by(|a, b| a.quarters.total_cmp(&b.quarters));
        self.tempo_changes.iter().position(|c| c.quarters == quarters)
    }

    /// Moves the change at `index` to `quarters` with `bpm`. Gives its new place.
    pub fn move_tempo_change(&mut self, index: usize, quarters: f64, bpm: f64) -> Option<usize> {
        if index >= self.tempo_changes.len() {
            return None;
        }
        let old = self.tempo_map();
        self.tempo_changes.remove(index);
        let index = self.place_tempo_change(quarters.max(SAME * 2.0), bpm);
        self.follow_tempo(&old);
        index
    }

    pub fn remove_tempo_change(&mut self, index: usize) {
        if index < self.tempo_changes.len() {
            let old = self.tempo_map();
            self.tempo_changes.remove(index);
            self.follow_tempo(&old);
        }
    }

    /// Keeps the changes in order and in range, one at each place, none at
    /// the start, and at most [`MAX_TEMPO_CHANGES`].
    pub(crate) fn sanitize_tempo_changes(&mut self) {
        let changes = std::mem::take(&mut self.tempo_changes);
        for change in changes.into_iter().filter(|c| c.quarters.is_finite() && c.bpm.is_finite()) {
            // Items that follow the tempo were saved where these put them.
            if change.quarters > SAME {
                self.place_tempo_change(change.quarters, change.bpm);
            }
        }
        self.tempo_changes.truncate(MAX_TEMPO_CHANGES);
    }
}

/// Changes closer than this, in quarter notes, are at one place.
const SAME: f64 = 1e-6;
pub const MAX_TEMPO_CHANGES: usize = 10_000;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tempo_is_set_where_it_is_in_force() {
        let mut p = Project::default();
        assert_eq!(p.put_tempo_change(8.0, 60.0), Some(0));
        assert_eq!(p.put_tempo_change(4.0, 90.0), Some(0));
        p.set_tempo_at(1.0, 100.0);
        // From 100 at the start, the change at 8 quarters is at 5.07 s.
        p.set_tempo_at(6.0, 70.0);
        assert_eq!(p.tempo_bpm, 100.0);
        assert_eq!(p.tempo_changes, [change(4.0, 90.0), change(8.0, 70.0)]);
        assert_eq!(p.put_tempo_change(8.0, 1000.0), Some(1), "one change at each place, in range");
        assert_eq!(p.tempo_changes[1].bpm, MAX_TEMPO_BPM);
        assert_eq!(p.move_tempo_change(0, 12.0, 80.0), Some(1));
        assert_eq!(p.tempo_changes, [change(8.0, MAX_TEMPO_BPM), change(12.0, 80.0)]);
        p.remove_tempo_change(0);
        assert_eq!(p.tempo_changes, [change(12.0, 80.0)]);
    }

    #[test]
    fn loading_keeps_changes_in_order_and_in_range() {
        let mut p = Project::default();
        p.tempo_changes = vec![change(8.0, 5.0), change(f64::NAN, 60.0), change(0.0, 60.0), change(4.0, 90.0), change(8.0, 70.0)];
        p.sanitize_tempo_changes();
        assert_eq!(p.tempo_changes, [change(4.0, 90.0), change(8.0, 70.0)]);
    }

    fn change(quarters: f64, bpm: f64) -> TempoChange {
        TempoChange { quarters, bpm }
    }

    #[test]
    fn time_and_quarters_go_through_each_change() {
        // 120 for 8 quarters (4 s), then 60.
        let map = TempoMap::new(120.0, &[change(8.0, 60.0)]);
        assert_eq!(map.quarters_at(2.0), 4.0);
        assert_eq!(map.quarters_at(4.0), 8.0);
        assert_eq!(map.quarters_at(6.0), 10.0);
        assert_eq!(map.seconds_at(10.0), 6.0);
        assert_eq!(map.seconds_at(4.0), 2.0);
        assert_eq!((map.bpm_at(3.9), map.bpm_at(4.0)), (120.0, 60.0));
        assert_eq!(map.quarters_at(-1.0), -2.0, "before the start, the first tempo");
    }

    #[test]
    fn changes_are_taken_in_order_and_one_at_the_start_sets_the_first_tempo() {
        let map = TempoMap::new(120.0, &[change(8.0, 60.0), change(0.0, 60.0), change(4.0, 240.0)]);
        let bpm: Vec<f64> = map.segments().iter().map(|s| s.bpm).collect();
        assert_eq!(bpm, [60.0, 240.0, 60.0]);
        assert_eq!(map.seconds_at(4.0), 4.0);
        assert_eq!(map.seconds_at(8.0), 5.0);
    }

    #[test]
    fn a_change_stays_on_its_beat_when_the_tempo_before_it_changes() {
        let slow = TempoMap::new(60.0, &[change(4.0, 120.0)]);
        let fast = TempoMap::new(120.0, &[change(4.0, 120.0)]);
        assert_eq!((slow.seconds_at(4.0), fast.seconds_at(4.0)), (4.0, 2.0));
    }
}
