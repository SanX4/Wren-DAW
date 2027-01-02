//! Musical time: bars, beats and the snap grid.

use crate::model::Project;
use crate::meter::Meter;
use crate::tempo::TempoMap;

/// Grid spacing used for snapping and for drawing grid lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Grid {
    Bar,
    Beat,
    Half,
    Quarter,
    Eighth,
}

impl Grid {
    pub const ALL: [Grid; 5] = [Grid::Bar, Grid::Beat, Grid::Half, Grid::Quarter, Grid::Eighth];

    pub fn label(self) -> &'static str {
        match self {
            Grid::Bar => "Bar",
            Grid::Beat => "Beat",
            Grid::Half => "1/2 beat",
            Grid::Quarter => "1/4 beat",
            Grid::Eighth => "1/8 beat",
        }
    }
}

impl Project {
    /// Length of one beat at the first tempo. Tempo counts quarter notes, and a
    /// beat is one note of the time signature's denominator. With changes of
    /// either, see [`Project::beat_seconds_at`].
    pub fn beat_seconds(&self) -> f64 {
        60.0 / self.tempo_bpm * 4.0 / f64::from(self.time_signature.denominator)
    }

    pub fn bar_seconds(&self) -> f64 {
        self.beat_seconds() * f64::from(self.time_signature.numerator)
    }

    /// The grid's step at the first tempo. With tempo changes, see [`Project::grid_beats`].
    pub fn grid_seconds(&self, grid: Grid) -> f64 {
        match grid {
            Grid::Bar => self.bar_seconds(),
            Grid::Beat => self.beat_seconds(),
            Grid::Half => self.beat_seconds() / 2.0,
            Grid::Quarter => self.beat_seconds() / 4.0,
            Grid::Eighth => self.beat_seconds() / 8.0,
        }
    }

    /// The grid's step in beats.
    pub fn grid_beats(&self, grid: Grid) -> f64 {
        match grid {
            Grid::Bar => self.beats_per_bar(),
            Grid::Beat => 1.0,
            Grid::Half => 0.5,
            Grid::Quarter => 0.25,
            Grid::Eighth => 0.125,
        }
    }

    pub fn beats_per_bar(&self) -> f64 {
        f64::from(self.time_signature.numerator.max(1))
    }

    pub fn has_tempo_changes(&self) -> bool {
        !self.tempo_changes.is_empty()
    }

    /// Whether beats or bars are not all of one length: the tempo or the time
    /// signature changes.
    pub fn has_uneven_beats(&self) -> bool {
        self.has_tempo_changes() || self.has_signature_changes()
    }

    pub fn tempo_map(&self) -> TempoMap {
        TempoMap::new(self.tempo_bpm, &self.tempo_changes)
    }

    /// The tempo in force at `seconds`.
    pub fn tempo_at(&self, seconds: f64) -> f64 {
        if self.has_tempo_changes() { self.tempo_map().bpm_at(seconds) } else { self.tempo_bpm }
    }

    /// How long a beat lasts at `seconds`.
    pub fn beat_seconds_at(&self, seconds: f64) -> f64 {
        60.0 / self.tempo_at(seconds) * self.signature_at(seconds).quarters_per_beat()
    }

    /// The beats from the start to `seconds`, counting from 0.
    pub fn beat_at(&self, seconds: f64) -> f64 {
        if self.has_uneven_beats() {
            self.meter_map().beat_at(self.tempo_map().quarters_at(seconds))
        } else {
            seconds / self.beat_seconds()
        }
    }

    /// Where beat `beat` falls, counting from 0.
    pub fn seconds_at_beat(&self, beat: f64) -> f64 {
        if self.has_uneven_beats() {
            self.tempo_map().seconds_at(self.meter_map().quarter_of_beat(beat))
        } else {
            beat * self.beat_seconds()
        }
    }

    /// The bars from the start to `seconds`, counting from 0.
    pub fn bar_at(&self, seconds: f64) -> f64 {
        if self.has_uneven_beats() {
            self.meter_map().bar_at(self.tempo_map().quarters_at(seconds))
        } else {
            seconds / self.bar_seconds()
        }
    }

    /// Where bar `bar` starts, counting from 0.
    pub fn seconds_at_bar(&self, bar: f64) -> f64 {
        if self.has_uneven_beats() {
            self.tempo_map().seconds_at(self.meter_map().quarter_of_bar(bar))
        } else {
            bar * self.bar_seconds()
        }
    }

    /// Where `bar` and `beat` fall, both counted from 1 and either fractional.
    pub fn bar_beat_to_seconds(&self, bar: f64, beat: f64) -> f64 {
        if self.has_uneven_beats() {
            let meters = self.meter_map();
            let beat = (beat - 1.0) * meters.at_bar(bar - 1.0).signature.quarters_per_beat();
            self.tempo_map().seconds_at(meters.quarter_of_bar(bar - 1.0) + beat)
        } else {
            (bar - 1.0) * self.bar_seconds() + (beat - 1.0) * self.beat_seconds()
        }
    }

    /// The time `bars` bars before `seconds`.
    pub fn seconds_before(&self, seconds: f64, bars: f64) -> f64 {
        if self.has_uneven_beats() {
            self.seconds_at_bar(self.bar_at(seconds) - bars)
        } else {
            seconds - bars * self.bar_seconds()
        }
    }

    pub fn snap(&self, seconds: f64, grid: Grid) -> f64 {
        if !self.has_uneven_beats() {
            let step = self.grid_seconds(grid);
            return ((seconds / step).round() * step).max(0.0);
        }
        if grid == Grid::Bar {
            return self.seconds_at_bar(self.bar_at(seconds).round()).max(0.0);
        }
        let step = self.grid_beats(grid);
        self.seconds_at_beat((self.beat_at(seconds) / step).round() * step).max(0.0)
    }

    /// Calls `line(time, is_bar, bar)` for every `step` beats from `from` to
    /// `to` seconds, where `bar` counts bars from 0.
    pub fn grid_lines(&self, from: f64, to: f64, step: f64, mut line: impl FnMut(f64, bool, i64)) {
        self.lines_by(from, to, |m| step * m.signature.quarters_per_beat(), |time, quarters, m| {
            let bars = quarters / m.signature.quarters_per_bar();
            line(time, (bars - bars.round()).abs() < 1.0e-6, m.bar + (bars + 1e-6).floor() as i64);
        });
    }

    /// Calls `line(time)` for every `step` quarter notes from `from` to `to`
    /// seconds, counted from where each time signature starts.
    pub fn quarter_lines(&self, from: f64, to: f64, step: f64, mut line: impl FnMut(f64)) {
        self.lines_by(from, to, |_| step, |time, _, _| line(time));
    }

    /// Calls `line(time, bar)` for every `every`th bar line from `from` to `to`
    /// seconds, where `bar` counts bars from 0.
    pub fn bar_lines(&self, from: f64, to: f64, every: i64, mut line: impl FnMut(f64, i64)) {
        let (map, meters, every) = (self.tempo_map(), self.meter_map(), every.max(1));
        let mut bar = (meters.bar_at(map.quarters_at(from)) / every as f64 - 1e-9).ceil() as i64 * every;
        loop {
            let time = map.seconds_at(meters.quarter_of_bar(bar as f64));
            if time > to + 1e-9 {
                break;
            }
            line(time, bar);
            bar += every;
        }
    }

    /// Lines a step apart, in quarter notes, within each time signature:
    /// `line(time, quarter notes since the signature starts, the signature)`.
    fn lines_by(&self, from: f64, to: f64, step: impl Fn(&Meter) -> f64, mut line: impl FnMut(f64, f64, &Meter)) {
        let (map, meters) = (self.tempo_map(), self.meter_map());
        let from = map.quarters_at(from);
        for (index, meter) in meters.meters().iter().enumerate() {
            let end = meters.meters().get(index + 1).map_or(f64::MAX, |next| next.quarters);
            if end <= from {
                continue;
            }
            let step = step(meter);
            let mut i = ((from - meter.quarters) / step - 1e-9).ceil() as i64;
            if index > 0 {
                i = i.max(0);
            }
            loop {
                let quarters = i as f64 * step;
                if meter.quarters + quarters >= end - 1e-9 {
                    break;
                }
                let time = map.seconds_at(meter.quarters + quarters);
                if time > to + 1e-9 {
                    return;
                }
                line(time, quarters, meter);
                i += 1;
            }
        }
    }

    /// `seconds` on a grid of `step` quarter notes, counted from where the time
    /// signature starts: on the nearest line, or with `down` the one before.
    pub fn snap_quarters(&self, seconds: f64, step: f64, down: bool) -> f64 {
        let map = self.tempo_map();
        let quarters = map.quarters_at(seconds);
        let meters = self.meter_map();
        let start = meters.at_quarter(quarters).quarters;
        let steps = (quarters - start) / step;
        let mut line = start + if down { steps.floor() } else { steps.round() } * step;
        // The next time signature starts on a line of its own, nearer than a whole step.
        let next = meters.meters().iter().map(|m| m.quarters).find(|&q| q > quarters + 1e-9);
        if let Some(next) = next.filter(|next| !down && next - quarters < (line - quarters).abs()) {
            line = next;
        }
        map.seconds_at(line)
    }

    /// `bar.beat.hundredths`, counting bars and beats from 1.
    pub fn format_bar_beat(&self, seconds: f64) -> String {
        // The beats since the time signature started, and the bars before that.
        let (beats, bars, signature) = if self.has_uneven_beats() {
            let (quarters, meters) = (self.tempo_map().quarters_at(seconds.max(0.0)), self.meter_map());
            let m = meters.at_quarter(quarters);
            ((quarters - m.quarters).max(0.0) / m.signature.quarters_per_beat(), m.bar as u64, m.signature)
        } else {
            (seconds.max(0.0) / self.beat_seconds(), 0, self.time_signature)
        };
        // Positions a hair before a beat, from rounding, display as that beat.
        let hundredths = (beats * 100.0 + 1e-6).floor() as u64;
        let per_bar = u64::from(signature.numerator.max(1)) * 100;
        let bar = bars + hundredths / per_bar;
        let rest = hundredths % per_bar;
        format!("{}.{}.{:02}", bar + 1, rest / 100 + 1, rest % 100)
    }
}

/// `minutes:seconds.milliseconds`.
pub fn format_clock(seconds: f64) -> String {
    let millis = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", millis / 60_000, millis / 1000 % 60, millis % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TimeSignature;

    #[test]
    fn beats_and_bars_follow_tempo_and_signature() {
        let mut p = Project::default();
        assert_eq!(p.beat_seconds(), 0.5);
        assert_eq!(p.bar_seconds(), 2.0);
        p.time_signature = TimeSignature { numerator: 6, denominator: 8 };
        assert_eq!(p.beat_seconds(), 0.25);
        assert_eq!(p.bar_seconds(), 1.5);
    }

    #[test]
    fn snapping_picks_the_nearest_line() {
        let p = Project::default();
        assert_eq!(p.snap(0.74, Grid::Beat), 0.5);
        assert_eq!(p.snap(0.76, Grid::Beat), 1.0);
        assert_eq!(p.snap(2.9, Grid::Bar), 2.0);
        assert_eq!(p.snap(-3.0, Grid::Beat), 0.0);
    }

    #[test]
    fn positions_format_from_one() {
        let p = Project::default();
        assert_eq!(p.format_bar_beat(0.0), "1.1.00");
        assert_eq!(p.format_bar_beat(2.25), "2.1.50");
        assert_eq!(p.format_bar_beat(1.999), "1.4.99");
        assert_eq!(p.format_bar_beat(1.9999999999), "2.1.00", "rounding noise is not shown");
        assert_eq!(format_clock(61.2345), "1:01.235");
    }

    /// 120 bpm for two bars of 4/4 (4 s), then 60.
    fn slowing() -> Project {
        let mut p = Project::default();
        p.tempo_changes = vec![crate::TempoChange::new(8.0, 60.0)];
        p
    }

    #[test]
    fn bars_and_beats_follow_tempo_changes() {
        let p = slowing();
        assert_eq!(p.format_bar_beat(4.0), "3.1.00");
        assert_eq!(p.format_bar_beat(5.0), "3.2.00");
        assert_eq!(p.bar_beat_to_seconds(3.0, 3.0), 6.0);
        assert_eq!(p.bar_beat_to_seconds(2.0, 1.0), 2.0);
        assert_eq!((p.tempo_at(3.0), p.tempo_at(4.5)), (120.0, 60.0));
        assert_eq!((p.beat_seconds_at(3.0), p.beat_seconds_at(4.5)), (0.5, 1.0));
        assert_eq!(p.seconds_before(4.5, 1.0), 2.25, "a bar back: half a beat at 60, then three and a half at 120");
    }

    #[test]
    fn snapping_follows_tempo_changes() {
        let p = slowing();
        assert_eq!(p.snap(4.6, Grid::Beat), 5.0);
        assert_eq!(p.snap(4.4, Grid::Beat), 4.0);
        assert_eq!(p.snap(3.8, Grid::Beat), 4.0);
        assert_eq!(p.snap(5.2, Grid::Bar), 4.0);
        assert_eq!(p.snap(6.1, Grid::Bar), 8.0);
    }

    #[test]
    fn grid_lines_follow_tempo_changes() {
        let p = slowing();
        let mut lines = Vec::new();
        p.grid_lines(3.0, 7.0, 1.0, |time, is_bar, bar| lines.push((time, is_bar, bar)));
        assert_eq!(lines, [(3.0, false, 1), (3.5, false, 1), (4.0, true, 2), (5.0, false, 2), (6.0, false, 2), (7.0, false, 2)]);
    }

    #[test]
    fn without_tempo_changes_the_sums_are_those_of_one_tempo() {
        let p = Project { tempo_bpm: 97.0, ..Project::default() };
        for i in 0..2000 {
            let s = f64::from(i) * 0.0137;
            assert_eq!(p.snap(s, Grid::Quarter), ((s / p.grid_seconds(Grid::Quarter)).round() * p.grid_seconds(Grid::Quarter)).max(0.0));
            assert_eq!(p.beat_at(s), s / p.beat_seconds());
        }
        assert_eq!(p.bar_beat_to_seconds(3.0, 2.5), 2.0 * p.bar_seconds() + 1.5 * p.beat_seconds());
    }
}
