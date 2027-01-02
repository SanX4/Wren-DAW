//! Time signature changes, and the one place that turns quarter notes into
//! bars and back.
//!
//! A project starts in `Project::time_signature`. Each [`SignatureChange`] sets
//! another from the start of a bar. It is kept by the number of its bar, so a
//! change always falls on a bar line, whatever happens before it.

use crate::model::{Project, TimeSignature};
use serde::{Deserialize, Serialize};

/// From bar `bar` on, counted from 0, the time signature is `signature`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureChange {
    pub bar: u32,
    #[serde(flatten)]
    pub signature: TimeSignature,
}

pub const MAX_SIGNATURE_CHANGES: usize = 10_000;
/// The last bar a change may be at.
const LAST_BAR: u32 = 1_000_000;

impl TimeSignature {
    pub fn beats_per_bar(&self) -> f64 {
        f64::from(self.numerator.max(1))
    }

    /// Quarter notes in one of its beats.
    pub fn quarters_per_beat(&self) -> f64 {
        4.0 / f64::from(self.denominator.max(1))
    }

    pub fn quarters_per_bar(&self) -> f64 {
        self.beats_per_bar() * self.quarters_per_beat()
    }

    /// Within what a project can have.
    pub(crate) fn sanitized(self) -> Self {
        let denominator = if matches!(self.denominator, 1 | 2 | 4 | 8 | 16 | 32) { self.denominator } else { 4 };
        Self { numerator: self.numerator.clamp(1, 32), denominator }
    }
}

/// A stretch of one time signature, from a bar line on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meter {
    /// Bars before it.
    pub bar: i64,
    /// Beats before it, each of its own signature.
    pub beat: f64,
    /// Quarter notes before it.
    pub quarters: f64,
    pub signature: TimeSignature,
}

/// The time signatures through a project, the first starting at 0.
#[derive(Clone, Debug, PartialEq)]
pub struct MeterMap {
    meters: Vec<Meter>,
}

impl MeterMap {
    pub fn new(start: TimeSignature, changes: &[SignatureChange]) -> Self {
        let mut sorted = changes.to_vec();
        sorted.sort_by_key(|c| c.bar);
        let mut meters = vec![Meter { bar: 0, beat: 0.0, quarters: 0.0, signature: start }];
        for change in sorted {
            let at = meters.len() - 1;
            let last = &mut meters[at];
            let bars = i64::from(change.bar) - last.bar;
            if bars <= 0 {
                last.signature = change.signature;
                continue;
            }
            let (beat, quarters) = (
                last.beat + bars as f64 * last.signature.beats_per_bar(),
                last.quarters + bars as f64 * last.signature.quarters_per_bar(),
            );
            meters.push(Meter { bar: i64::from(change.bar), beat, quarters, signature: change.signature });
        }
        Self { meters }
    }

    pub fn meters(&self) -> &[Meter] {
        &self.meters
    }

    fn last_where(&self, holds: impl Fn(&Meter) -> bool) -> &Meter {
        &self.meters[self.meters.partition_point(holds).saturating_sub(1)]
    }

    /// The stretch that holds `quarters`; the first one before the start. A
    /// hair before a bar line, from rounding, counts as on it.
    pub fn at_quarter(&self, quarters: f64) -> &Meter {
        self.last_where(|m| m.quarters <= quarters + 1e-9)
    }

    pub fn at_bar(&self, bar: f64) -> &Meter {
        self.last_where(|m| m.bar as f64 <= bar + 1e-9)
    }

    pub fn at_beat(&self, beat: f64) -> &Meter {
        self.last_where(|m| m.beat <= beat + 1e-9)
    }

    /// Bars before `quarters`, with the part of the one it is in.
    pub fn bar_at(&self, quarters: f64) -> f64 {
        let m = self.at_quarter(quarters);
        m.bar as f64 + (quarters - m.quarters) / m.signature.quarters_per_bar()
    }

    pub fn quarter_of_bar(&self, bar: f64) -> f64 {
        let m = self.at_bar(bar);
        m.quarters + (bar - m.bar as f64) * m.signature.quarters_per_bar()
    }

    /// Beats before `quarters`, each of the signature it is in.
    pub fn beat_at(&self, quarters: f64) -> f64 {
        let m = self.at_quarter(quarters);
        m.beat + (quarters - m.quarters) / m.signature.quarters_per_beat()
    }

    pub fn quarter_of_beat(&self, beat: f64) -> f64 {
        let m = self.at_beat(beat);
        m.quarters + (beat - m.beat) * m.signature.quarters_per_beat()
    }
}

impl Project {
    pub fn has_signature_changes(&self) -> bool {
        !self.signature_changes.is_empty()
    }

    pub fn meter_map(&self) -> MeterMap {
        MeterMap::new(self.time_signature, &self.signature_changes)
    }

    /// The time signature in force at `seconds`.
    pub fn signature_at(&self, seconds: f64) -> TimeSignature {
        if self.has_signature_changes() {
            self.meter_map().at_quarter(self.tempo_map().quarters_at(seconds)).signature
        } else {
            self.time_signature
        }
    }

    /// The time signature of bar `bar`, counted from 0.
    pub fn signature_of_bar(&self, bar: f64) -> TimeSignature {
        self.meter_map().at_bar(bar).signature
    }

    /// Sets the time signature at `seconds`: the change in force there, or the
    /// first signature before any change.
    pub fn set_signature_at(&mut self, seconds: f64, signature: TimeSignature) {
        let signature = signature.sanitized();
        let bar = if self.has_signature_changes() { self.bar_at(seconds) } else { 0.0 };
        match self.signature_changes.iter_mut().rev().find(|c| f64::from(c.bar) <= bar + 1e-9) {
            Some(change) => change.signature = signature,
            None => self.time_signature = signature,
        }
    }

    /// Changes the time signature from bar `bar` on, counted from 0, replacing
    /// a change there. At the first bar it sets the first signature. Gives the
    /// change's place in `signature_changes`, if it is one.
    pub fn put_signature_change(&mut self, bar: u32, signature: TimeSignature) -> Option<usize> {
        let (bar, signature) = (bar.min(LAST_BAR), signature.sanitized());
        if bar == 0 {
            self.time_signature = signature;
            return None;
        }
        self.signature_changes.retain(|c| c.bar != bar);
        let index = self.signature_changes.partition_point(|c| c.bar < bar);
        self.signature_changes.insert(index, SignatureChange { bar, signature });
        Some(index)
    }

    pub fn remove_signature_change(&mut self, index: usize) {
        if index < self.signature_changes.len() {
            self.signature_changes.remove(index);
        }
    }

    /// Keeps the changes in order and in range, one at each bar and none at
    /// the first.
    pub(crate) fn sanitize_signature_changes(&mut self) {
        self.time_signature = self.time_signature.sanitized();
        let mut changes = std::mem::take(&mut self.signature_changes);
        changes.truncate(MAX_SIGNATURE_CHANGES);
        for change in changes.into_iter().filter(|c| c.bar > 0) {
            self.put_signature_change(change.bar, change.signature);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Grid;

    fn sig(numerator: u32, denominator: u32) -> TimeSignature {
        TimeSignature { numerator, denominator }
    }

    /// At 120 BPM: two bars of 4/4 (4 s), two of 3/4 (3 s), then 7/8.
    fn song() -> Project {
        let mut p = Project::default();
        assert_eq!(p.put_signature_change(4, sig(7, 8)), Some(0));
        assert_eq!(p.put_signature_change(2, sig(3, 4)), Some(0));
        p
    }

    #[test]
    fn bars_and_beats_follow_the_signature_in_force() {
        let p = song();
        assert_eq!(p.format_bar_beat(3.5), "2.4.00");
        assert_eq!(p.format_bar_beat(4.0), "3.1.00");
        assert_eq!(p.format_bar_beat(5.5), "4.1.00", "a bar of 3/4 takes a second and a half");
        assert_eq!(p.format_bar_beat(7.0), "5.1.00");
        assert_eq!(p.format_bar_beat(7.25), "5.2.00", "a beat of 7/8 is an eighth note");
        assert_eq!(p.format_bar_beat(8.75), "6.1.00");
        assert_eq!(p.format_bar_beat(6.9999999999), "5.1.00");
        for (bar, beat, at) in [(2.0, 4.0, 3.5), (3.0, 1.0, 4.0), (4.0, 3.0, 6.5), (5.0, 2.0, 7.25), (6.0, 1.0, 8.75)] {
            assert_eq!(p.bar_beat_to_seconds(bar, beat), at, "bar {bar} beat {beat}");
        }
        assert_eq!((p.signature_at(3.9), p.signature_at(4.0), p.signature_at(7.0)), (sig(4, 4), sig(3, 4), sig(7, 8)));
        assert_eq!((p.beat_seconds_at(1.0), p.beat_seconds_at(8.0)), (0.5, 0.25));
        assert_eq!(p.seconds_before(7.0, 3.0), 2.0, "two bars of three and one of four");
        for i in 0..200 {
            let t = f64::from(i) * 0.05;
            assert!((p.seconds_at_beat(p.beat_at(t)) - t).abs() < 1e-9, "{t}");
        }
    }

    #[test]
    fn snapping_and_grid_lines_follow_the_signature_in_force() {
        let p = song();
        assert_eq!(p.snap(4.6, Grid::Bar), 4.0);
        assert_eq!(p.snap(4.8, Grid::Bar), 5.5);
        assert_eq!(p.snap(7.2, Grid::Beat), 7.25);
        let mut lines = Vec::new();
        p.grid_lines(5.0, 7.6, 1.0, |time, is_bar, bar| lines.push((time, is_bar, bar)));
        assert_eq!(
            lines,
            [(5.0, false, 2), (5.5, true, 3), (6.0, false, 3), (6.5, false, 3), (7.0, true, 4), (7.25, false, 4), (7.5, false, 4)]
        );
        let mut bars = Vec::new();
        p.bar_lines(1.0, 9.0, 1, |time, bar| bars.push((time, bar)));
        assert_eq!(bars, [(2.0, 1), (4.0, 2), (5.5, 3), (7.0, 4), (8.75, 5)]);
        bars.clear();
        p.bar_lines(0.0, 9.0, 2, |time, bar| bars.push((time, bar)));
        assert_eq!(bars, [(0.0, 0), (4.0, 2), (7.0, 4)]);
    }

    #[test]
    fn the_grid_of_quarters_starts_again_at_a_new_signature() {
        // A bar of 7/8 is three quarters and a half.
        let mut p = Project { time_signature: sig(7, 8), ..Project::default() };
        p.put_signature_change(1, sig(4, 4));
        assert_eq!(p.snap_quarters(2.3, 1.0, false), 2.25, "a quarter after the bar line at 1.75 s");
        assert_eq!(p.snap_quarters(2.7, 1.0, true), 2.25);
        assert_eq!(p.snap_quarters(1.7, 1.0, false), 1.75, "the bar line is nearer than the quarter at 1.5 s");
        assert_eq!(p.snap_quarters(1.3, 2.0, false), 1.0);
        assert_eq!(p.snap_quarters(1.6, 2.0, false), 1.75, "never on a line past the new signature");
        assert_eq!(p.snap_quarters(1.7, 1.0, true), 1.5);
        let mut lines = Vec::new();
        p.quarter_lines(1.0, 2.8, 1.0, |time| lines.push(time));
        assert_eq!(lines, [1.0, 1.5, 1.75, 2.25, 2.75]);
    }

    #[test]
    fn a_change_is_set_where_it_is_in_force_and_removed() {
        let mut p = song();
        p.set_signature_at(5.0, sig(5, 4));
        p.set_signature_at(1.0, sig(2, 4));
        assert_eq!(p.time_signature, sig(2, 4));
        assert_eq!(p.signature_changes, [SignatureChange { bar: 2, signature: sig(5, 4) }, SignatureChange { bar: 4, signature: sig(7, 8) }]);
        assert_eq!(p.put_signature_change(0, sig(3, 4)), None, "the first bar is the song's own signature");
        p.remove_signature_change(0);
        assert_eq!(p.signature_changes.len(), 1);
        assert_eq!(p.signature_of_bar(3.0), sig(3, 4));
    }

    #[test]
    fn changes_are_saved_only_when_there_are_some_and_repaired_when_loaded() {
        let p = Project::default();
        assert!(!serde_json::to_string(&p).unwrap().contains("signature_changes"));
        assert!(!p.needs_format_7());
        let mut p = song();
        assert!(p.needs_format_7(), "an older build would count its bars wrong");
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap().signature_changes, p.signature_changes);
        p.signature_changes = [(4, 0, 5), (2, 3, 4), (0, 3, 4), (4, 99, 8)]
            .map(|(bar, n, d)| SignatureChange { bar, signature: sig(n, d) })
            .to_vec();
        p.sanitize_signature_changes();
        assert_eq!(p.signature_changes, [SignatureChange { bar: 2, signature: sig(3, 4) }, SignatureChange { bar: 4, signature: sig(32, 8) }]);
    }
}
