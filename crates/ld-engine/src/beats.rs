//! The project's tempo in samples, for the click, the count-in and what plugins
//! are told. Built with the graph, off the audio thread; looking up a sample
//! only searches the list, so the audio thread neither allocates nor waits.

use ld_core::Project;

/// A stretch of steady tempo from `sample` on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Steady {
    pub sample: f64,
    /// Beats of the time signature before it.
    pub beat: f64,
    pub samples_per_beat: f64,
    /// Quarter notes before it.
    pub quarter: f64,
    pub bpm: f64,
}

impl Steady {
    /// Where beat `beat` (within or before this stretch) starts.
    pub fn sample_of(&self, beat: f64) -> f64 {
        self.sample + (beat - self.beat) * self.samples_per_beat
    }

    pub fn beat_of(&self, sample: f64) -> f64 {
        self.beat + (sample - self.sample) / self.samples_per_beat
    }
}

/// Never empty; the first stretch starts at sample 0.
pub(crate) struct Beats {
    steady: Vec<Steady>,
}

impl Beats {
    /// One tempo throughout.
    pub fn constant(samples_per_beat: f64, bpm: f64) -> Self {
        Self { steady: vec![Steady { sample: 0.0, beat: 0.0, samples_per_beat, quarter: 0.0, bpm }] }
    }

    pub fn of(project: &Project, rate: f64) -> Self {
        // The same sum as before there were tempo changes.
        let first = (project.beat_seconds() * rate).max(1.0);
        let mut beats = Self::constant(first, project.tempo_bpm);
        if !project.has_tempo_changes() {
            return beats;
        }
        let per_beat = 4.0 / f64::from(project.time_signature.denominator.max(1));
        beats.steady = project
            .tempo_map()
            .segments()
            .iter()
            .map(|s| Steady {
                sample: s.seconds * rate,
                beat: s.quarters / per_beat,
                samples_per_beat: (s.seconds_per_quarter() * per_beat * rate).max(1.0),
                quarter: s.quarters,
                bpm: s.bpm,
            })
            .collect();
        beats
    }

    /// The stretch that holds `sample`; the first one before the start.
    pub fn at(&self, sample: f64) -> &Steady {
        let i = self.steady.partition_point(|s| s.sample <= sample).saturating_sub(1);
        &self.steady[i]
    }

    pub fn is_constant(&self) -> bool {
        self.steady.len() == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_go_through_tempo_changes() {
        let mut p = Project::default();
        p.put_tempo_change(8.0, 60.0);
        let beats = Beats::of(&p, 1000.0);
        assert!(!beats.is_constant());
        let later = beats.at(5000.0);
        assert_eq!((later.sample, later.beat, later.samples_per_beat, later.bpm), (4000.0, 8.0, 1000.0, 60.0));
        assert_eq!(later.beat_of(5000.0), 9.0);
        assert_eq!(beats.at(3999.0).sample_of(3.0), 1500.0);
        assert!(Beats::of(&Project::default(), 1000.0).is_constant());
    }
}
