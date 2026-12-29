//! Musical time: bars, beats and the snap grid.

use crate::model::Project;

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
    /// Length of one beat. Tempo counts quarter notes, and a beat is one note of
    /// the time signature's denominator.
    pub fn beat_seconds(&self) -> f64 {
        60.0 / self.tempo_bpm * 4.0 / f64::from(self.time_signature.denominator)
    }

    pub fn bar_seconds(&self) -> f64 {
        self.beat_seconds() * f64::from(self.time_signature.numerator)
    }

    pub fn grid_seconds(&self, grid: Grid) -> f64 {
        match grid {
            Grid::Bar => self.bar_seconds(),
            Grid::Beat => self.beat_seconds(),
            Grid::Half => self.beat_seconds() / 2.0,
            Grid::Quarter => self.beat_seconds() / 4.0,
            Grid::Eighth => self.beat_seconds() / 8.0,
        }
    }

    pub fn snap(&self, seconds: f64, grid: Grid) -> f64 {
        let step = self.grid_seconds(grid);
        ((seconds / step).round() * step).max(0.0)
    }

    /// `bar.beat.hundredths`, counting bars and beats from 1.
    pub fn format_bar_beat(&self, seconds: f64) -> String {
        let beats = seconds.max(0.0) / self.beat_seconds();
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
}
