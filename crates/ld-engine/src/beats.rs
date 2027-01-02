//! The project's tempo in samples, for the click, the count-in and what plugins
//! are told. Built with the graph, off the audio thread; looking up a sample
//! only searches the list, so the audio thread neither allocates nor waits.

use ld_core::{Meter, Project, TimeSignature};

/// A stretch of one time signature and a steady or evenly moving tempo, from
/// `sample` on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Steady {
    pub sample: f64,
    /// Beats before it since its time signature began, which is a bar line.
    pub beat: f64,
    /// At the tempo it starts with.
    pub samples_per_beat: f64,
    /// Quarter notes before it.
    pub quarter: f64,
    /// The tempo it starts with.
    pub bpm: f64,
    /// How much faster it gets each sample; 0 while steady.
    pub faster: f64,
    pub meter: Meter,
}

impl Steady {
    /// Where beat `beat` (within or before this stretch) starts.
    pub fn sample_of(&self, beat: f64) -> f64 {
        let beats = beat - self.beat;
        if self.faster == 0.0 || beats <= 0.0 {
            return self.sample + beats * self.samples_per_beat;
        }
        // Where the beats, `n / per_beat * (1 + faster * n / bpm / 2)`, come to `beats`.
        let root = (1.0 + 2.0 * self.faster / self.bpm * beats * self.samples_per_beat).max(0.0).sqrt();
        self.sample + 2.0 * beats * self.samples_per_beat / (1.0 + root)
    }

    pub fn beat_of(&self, sample: f64) -> f64 {
        self.beat + self.stretched(sample) / self.samples_per_beat
    }

    /// The samples from its start to `sample`, as many as the same music takes
    /// at the tempo it starts with.
    fn stretched(&self, sample: f64) -> f64 {
        let since = sample - self.sample;
        if self.faster == 0.0 || since <= 0.0 { since } else { since * (1.0 + self.faster * since / self.bpm / 2.0) }
    }

    /// The tempo at `sample`.
    pub fn bpm_at(&self, sample: f64) -> f64 {
        self.bpm + self.faster * (sample - self.sample).max(0.0)
    }

    /// The quarter notes before `sample`, at `rate` samples a minute.
    pub fn quarter_of(&self, sample: f64, rate: f64) -> f64 {
        self.quarter + self.stretched(sample) * self.bpm / rate
    }
}

/// Never empty; the first stretch starts at sample 0.
pub(crate) struct Beats {
    steady: Vec<Steady>,
}

impl Beats {
    /// One tempo throughout.
    pub fn constant(samples_per_beat: f64, bpm: f64, signature: TimeSignature) -> Self {
        let meter = Meter { bar: 0, beat: 0.0, quarters: 0.0, signature };
        Self { steady: vec![Steady { sample: 0.0, beat: 0.0, samples_per_beat, quarter: 0.0, bpm, faster: 0.0, meter }] }
    }

    pub fn of(project: &Project, rate: f64) -> Self {
        // The same sum as before there were tempo changes.
        let first = (project.beat_seconds() * rate).max(1.0);
        let mut beats = Self::constant(first, project.tempo_bpm, project.time_signature);
        if !project.has_uneven_beats() {
            return beats;
        }
        let (tempo, meters) = (project.tempo_map(), project.meter_map());
        // A stretch from every change of either.
        let mut starts: Vec<f64> = tempo.segments().iter().map(|s| s.quarters).chain(meters.meters().iter().map(|m| m.quarters)).collect();
        starts.sort_by(f64::total_cmp);
        starts.dedup_by(|later, earlier| *later - *earlier < 1e-9);
        beats.steady = starts
            .into_iter()
            .map(|quarter| {
                // Just after the start, so that what begins there is what counts.
                let segment = tempo.segments().iter().rev().find(|s| s.quarters <= quarter + 1e-9).unwrap_or(&tempo.segments()[0]);
                let meter = *meters.at_quarter(quarter);
                let seconds = tempo.seconds_at(quarter);
                let bpm = segment.bpm + segment.slope * (seconds - segment.seconds).max(0.0);
                let per_beat = meter.signature.quarters_per_beat();
                Steady {
                    sample: seconds * rate,
                    beat: (quarter - meter.quarters) / per_beat,
                    samples_per_beat: (60.0 / bpm * per_beat * rate).max(1.0),
                    quarter,
                    bpm,
                    faster: segment.slope / rate,
                    meter,
                }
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

    #[test]
    fn beats_go_through_a_gradual_change_as_the_project_has_them() {
        let mut p = Project::default();
        p.put_tempo_change(12.0, 60.0);
        p.set_tempo_gradual(0, true);
        p.put_signature_change(1, TimeSignature { numerator: 6, denominator: 8 });
        let beats = Beats::of(&p, 48_000.0);
        for i in 0..1200 {
            let seconds = f64::from(i) * 0.01;
            let (sample, quarter) = (seconds * 48_000.0, p.tempo_map().quarters_at(seconds));
            let here = beats.at(sample);
            assert!((here.quarter_of(sample, 60.0 * 48_000.0) - quarter).abs() < 1e-6, "{seconds}");
            assert!((here.meter.beat + here.beat_of(sample) - p.beat_at(seconds)).abs() < 1e-6, "{seconds}");
            assert!((here.bpm_at(sample) - p.tempo_at(seconds)).abs() < 1e-6, "{seconds}");
            assert!((here.sample_of(here.beat_of(sample)) - sample).abs() < 1e-3, "{seconds}");
        }
    }
}
