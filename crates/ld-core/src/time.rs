//! Musical time: bars, beats and the snap grid.

use crate::model::Project;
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
    /// beat is one note of the time signature's denominator. With tempo changes,
    /// see [`Project::beat_seconds_at`].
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

    /// Quarter notes in one beat of the time signature.
    fn quarters_per_beat(&self) -> f64 {
        4.0 / f64::from(self.time_signature.denominator.max(1))
    }

    pub fn has_tempo_changes(&self) -> bool {
        !self.tempo_changes.is_empty()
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
        60.0 / self.tempo_at(seconds) * self.quarters_per_beat()
    }

    /// The beats from the start to `seconds`, counting from 0.
    pub fn beat_at(&self, seconds: f64) -> f64 {
        if self.has_tempo_changes() {
            self.tempo_map().quarters_at(seconds) / self.quarters_per_beat()
        } else {
            seconds / self.beat_seconds()
        }
    }

    /// Where beat `beat` falls, counting from 0.
    pub fn seconds_at_beat(&self, beat: f64) -> f64 {
        if self.has_tempo_changes() {
            self.tempo_map().seconds_at(beat * self.quarters_per_beat())
        } else {
            beat * self.beat_seconds()
        }
    }

    /// Where `bar` and `beat` fall, both counted from 1 and either fractional.
    pub fn bar_beat_to_seconds(&self, bar: f64, beat: f64) -> f64 {
        if self.has_tempo_changes() {
            self.seconds_at_beat((bar - 1.0) * self.beats_per_bar() + beat - 1.0)
        } else {
            (bar - 1.0) * self.bar_seconds() + (beat - 1.0) * self.beat_seconds()
        }
    }

    /// The time `bars` bars before `seconds`.
    pub fn seconds_before(&self, seconds: f64, bars: f64) -> f64 {
        if self.has_tempo_changes() {
            self.seconds_at_beat(self.beat_at(seconds) - bars * self.beats_per_bar())
        } else {
            seconds - bars * self.bar_seconds()
        }
    }

    pub fn snap(&self, seconds: f64, grid: Grid) -> f64 {
        if !self.has_tempo_changes() {
            let step = self.grid_seconds(grid);
            return ((seconds / step).round() * step).max(0.0);
        }
        let step = self.grid_beats(grid);
        self.seconds_at_beat((self.beat_at(seconds) / step).round() * step).max(0.0)
    }

    /// Calls `line(time, is_bar, bar)` for every `step` beats from `from` to
    /// `to` seconds, where `bar` counts bars from 0.
    pub fn grid_lines(&self, from: f64, to: f64, step: f64, mut line: impl FnMut(f64, bool, i64)) {
        let map = self.tempo_map();
        let (per_beat, per_bar) = (self.quarters_per_beat(), self.beats_per_bar());
        let mut i = (map.quarters_at(from) / per_beat / step - 1e-9).ceil() as i64;
        loop {
            let beat = i as f64 * step;
            let time = map.seconds_at(beat * per_beat);
            if time > to + 1e-9 {
                break;
            }
            let bars = beat / per_bar;
            line(time, (bars - bars.round()).abs() < 1.0e-6, (bars + 1e-6).floor() as i64);
            i += 1;
        }
    }

    /// `bar.beat.hundredths`, counting bars and beats from 1.
    pub fn format_bar_beat(&self, seconds: f64) -> String {
        let beats = if self.has_tempo_changes() { self.beat_at(seconds.max(0.0)) } else { seconds.max(0.0) / self.beat_seconds() };
        // Positions a hair before a beat, from rounding, display as that beat.
        let hundredths = (beats * 100.0 + 1e-6).floor() as u64;
        let per_bar = u64::from(self.time_signature.numerator) * 100;
        let bar = hundredths / per_bar;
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
        p.tempo_changes = vec![crate::TempoChange { quarters: 8.0, bpm: 60.0 }];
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
