//! The practice metronome: a click that runs on its own, apart from the song,
//! so its tempo can change while it plays (the Speed Trainer).
//!
//! Tempo here counts beats of the chosen beat value per minute, as on a
//! hardware metronome. Every tick lands on the nearest sample to its exact
//! time, and a tempo change always happens on a beat, so no beat is cut short.

use serde::{Deserialize, Serialize};

pub const MIN_BPM: f64 = 20.0;
pub const MAX_BPM: f64 = 300.0;

/// Clicks between the beats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Subdivision {
    #[default]
    None,
    Eighths,
    Triplets,
    Sixteenths,
}

impl Subdivision {
    pub const ALL: [Subdivision; 4] = [Subdivision::None, Subdivision::Eighths, Subdivision::Triplets, Subdivision::Sixteenths];

    pub fn ticks_per_beat(self) -> u32 {
        match self {
            Subdivision::None => 1,
            Subdivision::Eighths => 2,
            Subdivision::Triplets => 3,
            Subdivision::Sixteenths => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Subdivision::None => "None",
            Subdivision::Eighths => "8ths",
            Subdivision::Triplets => "Triplets",
            Subdivision::Sixteenths => "16ths",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClickSound {
    #[default]
    Click,
    Wood,
    Beep,
}

impl ClickSound {
    pub const ALL: [ClickSound; 3] = [ClickSound::Click, ClickSound::Wood, ClickSound::Beep];

    pub fn label(self) -> &'static str {
        match self {
            ClickSound::Click => "Click",
            ClickSound::Wood => "Wood",
            ClickSound::Beep => "Beep",
        }
    }
}

/// What the Speed Trainer counts between tempo steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepUnit {
    #[default]
    Bars,
    Seconds,
}

/// Raises (or lowers) the tempo by `step_bpm` every `every` bars or seconds,
/// from `start_bpm` until it reaches `target_bpm`, then holds there.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trainer {
    pub enabled: bool,
    pub start_bpm: f64,
    pub target_bpm: f64,
    pub step_bpm: f64,
    pub every: u32,
    pub unit: StepUnit,
}

impl Default for Trainer {
    fn default() -> Self {
        Trainer { enabled: false, start_bpm: 80.0, target_bpm: 120.0, step_bpm: 5.0, every: 4, unit: StepUnit::Bars }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PracticeSettings {
    /// The tempo when the Speed Trainer is off.
    pub bpm: f64,
    pub beats_per_bar: u32,
    /// The note that gets the beat: 2, 4, 8 or 16. Shown only; tempo counts beats.
    pub beat_value: u32,
    pub subdivision: Subdivision,
    /// The first beat of each bar is higher.
    pub accent: bool,
    pub sound: ClickSound,
    /// 0 to 1.
    pub volume: f32,
    pub trainer: Trainer,
}

impl Default for PracticeSettings {
    fn default() -> Self {
        PracticeSettings {
            bpm: 100.0,
            beats_per_bar: 4,
            beat_value: 4,
            subdivision: Subdivision::None,
            accent: true,
            sound: ClickSound::Click,
            volume: 0.5,
            trainer: Trainer::default(),
        }
    }
}

impl PracticeSettings {
    /// The same settings with every value inside its allowed range.
    pub fn sanitized(mut self) -> Self {
        let bpm = |v: f64, fallback: f64| if v.is_finite() { v.clamp(MIN_BPM, MAX_BPM) } else { fallback };
        self.bpm = bpm(self.bpm, 100.0);
        self.beats_per_bar = self.beats_per_bar.clamp(1, 16);
        if ![1, 2, 4, 8, 16, 32].contains(&self.beat_value) {
            self.beat_value = 4;
        }
        self.volume = if self.volume.is_finite() { self.volume.clamp(0.0, 1.0) } else { 0.5 };
        let t = &mut self.trainer;
        t.start_bpm = bpm(t.start_bpm, 80.0);
        t.target_bpm = bpm(t.target_bpm, 120.0);
        t.step_bpm = if t.step_bpm.is_finite() { t.step_bpm.abs().clamp(0.1, 100.0) } else { 5.0 };
        t.every = t.every.clamp(1, 999);
        self
    }

    /// The tempo the click starts at.
    pub fn starting_bpm(&self) -> f64 {
        if self.trainer.enabled { self.trainer.start_bpm } else { self.bpm }
    }
}

/// What the practice metronome is doing, as published for the UI.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PracticeState {
    pub running: bool,
    pub bpm: f64,
    /// Beats sounded since the start. Changes exactly when a beat is heard.
    pub beats: u64,
    /// 0 for the first beat of a bar.
    pub beat_in_bar: u32,
    /// Bars begun since the start, counting the first as 1.
    pub bar: u64,
    pub at_target: bool,
    /// Bars or seconds until the next Speed Trainer step.
    pub until_step: f64,
    /// Seconds since the start.
    pub elapsed: f64,
}

/// Which click a tick plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Voice {
    Accent,
    Beat,
    Sub,
}

/// The running metronome. Lives on the audio thread; nothing here allocates.
pub(crate) struct PracticeClick {
    sample_rate: f64,
    settings: PracticeSettings,
    pub running: bool,
    pub bpm: f64,
    /// Samples since the start.
    clock: i64,
    /// Exact sample time of the next tick.
    next_tick: f64,
    /// Ticks sounded in the current beat.
    tick_in_beat: u32,
    pub beats: u64,
    pub bar: u64,
    bars_since_step: u32,
    samples_since_step: i64,
    pub at_target: bool,
    voice: Voice,
    /// Samples since the last tick; the sound decays from there.
    voice_age: i64,
}

impl PracticeClick {
    pub fn new(sample_rate: u32) -> Self {
        let settings = PracticeSettings::default();
        PracticeClick {
            sample_rate: f64::from(sample_rate),
            bpm: settings.bpm,
            settings,
            running: false,
            clock: 0,
            next_tick: 0.0,
            tick_in_beat: 0,
            beats: 0,
            bar: 0,
            bars_since_step: 0,
            samples_since_step: 0,
            at_target: false,
            voice: Voice::Beat,
            voice_age: i64::MAX,
        }
    }

    pub fn set(&mut self, settings: PracticeSettings) {
        let settings = settings.sanitized();
        let was_training = self.settings.trainer.enabled;
        self.settings = settings;
        if !self.running {
            self.bpm = settings.starting_bpm();
            return;
        }
        let t = settings.trainer;
        if !t.enabled {
            self.bpm = settings.bpm;
            self.at_target = false;
        } else if !was_training {
            // Switching the trainer on while clicking starts it from its start tempo.
            self.bpm = t.start_bpm;
            self.restart_steps();
        } else {
            let (low, high) = (t.start_bpm.min(t.target_bpm), t.start_bpm.max(t.target_bpm));
            self.bpm = self.bpm.clamp(low, high);
            self.at_target = (self.bpm - t.target_bpm).abs() < 1e-9;
        }
    }

    /// Starts again from the first beat and the starting tempo.
    pub fn start(&mut self) {
        self.running = true;
        self.bpm = self.settings.starting_bpm();
        self.clock = 0;
        self.next_tick = 0.0;
        self.tick_in_beat = 0;
        self.beats = 0;
        self.bar = 0;
        self.restart_steps();
    }

    pub fn stop(&mut self) {
        self.running = false;
    }

    fn restart_steps(&mut self) {
        self.bars_since_step = 0;
        self.samples_since_step = 0;
        self.at_target = self.settings.trainer.enabled
            && (self.settings.trainer.start_bpm - self.settings.trainer.target_bpm).abs() < 1e-9;
    }

    fn samples_per_tick(&self) -> f64 {
        self.sample_rate * 60.0 / self.bpm / f64::from(self.settings.subdivision.ticks_per_beat())
    }

    pub fn beat_in_bar(&self) -> u32 {
        (self.beats.saturating_sub(1) % u64::from(self.settings.beats_per_bar)) as u32
    }

    pub fn until_step(&self) -> f64 {
        let t = self.settings.trainer;
        match t.unit {
            StepUnit::Bars => f64::from(t.every.saturating_sub(self.bars_since_step)),
            StepUnit::Seconds => {
                (f64::from(t.every) - self.samples_since_step as f64 / self.sample_rate).max(0.0)
            }
        }
    }

    pub fn elapsed(&self) -> f64 {
        self.clock as f64 / self.sample_rate
    }

    /// Called on every beat (not subdivisions), before the next beat's length
    /// is worked out.
    fn on_beat(&mut self) {
        let downbeat = self.beats % u64::from(self.settings.beats_per_bar) == 0;
        self.beats += 1;
        if downbeat {
            self.bar += 1;
        }
        let t = self.settings.trainer;
        if !t.enabled || self.at_target {
            return;
        }
        let step_now = match t.unit {
            StepUnit::Bars => {
                // The first downbeat starts the count; it is not a bar played yet.
                if downbeat && self.bar > 1 {
                    self.bars_since_step += 1;
                }
                downbeat && self.bars_since_step >= t.every
            }
            StepUnit::Seconds => self.samples_since_step as f64 >= f64::from(t.every) * self.sample_rate,
        };
        if step_now {
            self.bars_since_step = 0;
            self.samples_since_step = 0;
            let up = t.target_bpm >= self.bpm;
            self.bpm = if up {
                (self.bpm + t.step_bpm).min(t.target_bpm)
            } else {
                (self.bpm - t.step_bpm).max(t.target_bpm)
            };
            self.at_target = (self.bpm - t.target_bpm).abs() < 1e-9;
        }
    }

    /// Adds the click to the output.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let rate = self.sample_rate as f32;
        let gain = 0.35 * self.settings.volume;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.running {
                if self.clock as f64 >= self.next_tick.round() {
                    let beat = self.tick_in_beat == 0;
                    self.voice = if !beat {
                        Voice::Sub
                    } else if self.settings.accent && self.beats % u64::from(self.settings.beats_per_bar) == 0 {
                        Voice::Accent
                    } else {
                        Voice::Beat
                    };
                    self.voice_age = 0;
                    if beat {
                        self.on_beat();
                    }
                    self.next_tick += self.samples_per_tick();
                    self.tick_in_beat = (self.tick_in_beat + 1) % self.settings.subdivision.ticks_per_beat();
                }
                self.clock += 1;
                self.samples_since_step += 1;
            }
            if self.voice_age < (rate * 0.08) as i64 {
                let x = self.voice_age as f32 / rate;
                let s = sound(self.settings.sound, self.voice, x) * gain;
                *l += s;
                *r += s;
                self.voice_age += 1;
            }
        }
    }
}

/// One sample of a click, `x` seconds after it began.
fn sound(kind: ClickSound, voice: Voice, x: f32) -> f32 {
    use std::f32::consts::TAU;
    let level = if voice == Voice::Sub { 0.45 } else { 1.0 };
    let value = match kind {
        ClickSound::Click => {
            let f = match voice {
                Voice::Accent => 1760.0,
                Voice::Beat => 1175.0,
                Voice::Sub => 1480.0,
            };
            (x * f * TAU).cos() * (-x / 0.006).exp()
        }
        ClickSound::Wood => {
            let f = match voice {
                Voice::Accent => 1150.0,
                Voice::Beat => 820.0,
                Voice::Sub => 980.0,
            };
            ((x * f * TAU).sin() + 0.5 * (x * f * 2.7 * TAU).sin()) * (-x / 0.012).exp() * 0.8
        }
        ClickSound::Beep => {
            let f = match voice {
                Voice::Accent => 1000.0,
                Voice::Beat => 800.0,
                Voice::Sub => 1200.0,
            };
            let attack = (x / 0.002).min(1.0);
            let release = (1.0 - x / 0.05).max(0.0);
            (x * f * TAU).sin() * attack * release * 0.7
        }
    };
    value * level
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    /// Runs the click for `seconds` and returns the sample of every tick and
    /// the tempo just after it.
    fn run(click: &mut PracticeClick, seconds: f64) -> Vec<(i64, f64)> {
        let mut ticks = Vec::new();
        let total = (seconds * f64::from(SR)) as usize;
        let (mut l, mut r) = (vec![0.0; 333], vec![0.0; 333]);
        let mut done = 0;
        while done < total {
            let n = (total - done).min(333);
            for i in 0..n {
                let before = click.voice_age;
                let at = click.clock;
                click.render(&mut l[i..i + 1], &mut r[i..i + 1]);
                if click.voice_age == 1 && before != 0 {
                    ticks.push((at, click.bpm));
                }
            }
            done += n;
        }
        ticks
    }

    fn started(settings: PracticeSettings) -> PracticeClick {
        let mut click = PracticeClick::new(SR);
        click.set(settings);
        click.start();
        click
    }

    #[test]
    fn beats_land_on_exact_samples() {
        for bpm in [60.0, 97.0, 120.0, 233.0] {
            let mut click = started(PracticeSettings { bpm, ..Default::default() });
            let ticks = run(&mut click, 5.0);
            let spb = f64::from(SR) * 60.0 / bpm;
            for (k, (at, _)) in ticks.iter().enumerate() {
                assert_eq!(*at, (k as f64 * spb).round() as i64, "{bpm} BPM, beat {k}");
            }
            assert_eq!(ticks.len(), (5.0 / (60.0 / bpm)).ceil() as usize);
        }
    }

    #[test]
    fn subdivisions_split_the_beat_evenly() {
        let mut click = started(PracticeSettings { bpm: 90.0, subdivision: Subdivision::Triplets, ..Default::default() });
        let ticks = run(&mut click, 2.0);
        let spt = f64::from(SR) * 60.0 / 90.0 / 3.0;
        for (k, (at, _)) in ticks.iter().enumerate() {
            assert_eq!(*at, (k as f64 * spt).round() as i64);
        }
        assert_eq!(click.beats, 3, "two seconds at 90 BPM holds 3 beats");
    }

    #[test]
    fn bars_and_beats_are_counted() {
        let mut click = started(PracticeSettings { bpm: 120.0, beats_per_bar: 3, ..Default::default() });
        run(&mut click, 3.6);
        // Beats at 0, 0.5 ... 3.5 s: eight beats, the third bar has begun.
        assert_eq!(click.beats, 8);
        assert_eq!(click.bar, 3);
        assert_eq!(click.beat_in_bar(), 1);
    }

    #[test]
    fn the_trainer_steps_every_few_bars_on_the_downbeat() {
        let trainer = Trainer { enabled: true, start_bpm: 120.0, target_bpm: 130.0, step_bpm: 4.0, every: 2, unit: StepUnit::Bars };
        let mut click = started(PracticeSettings { trainer, ..Default::default() });
        // 4/4 at 120: a bar is 2 s. Bars start at 0, 2, then 4 s, where the step happens.
        let ticks = run(&mut click, 3.9);
        assert!(ticks.iter().all(|t| t.1 == 120.0));
        let ticks = run(&mut click, 0.2);
        assert_eq!(ticks.len(), 1);
        assert_eq!(ticks[0], (4 * i64::from(SR), 124.0), "the step comes on the downbeat of bar 3");
        // The next beat follows at the new tempo.
        let ticks = run(&mut click, 0.5);
        assert_eq!(ticks[0].0, 4 * i64::from(SR) + (f64::from(SR) * 60.0 / 124.0).round() as i64);
    }

    #[test]
    fn the_trainer_steps_after_some_seconds_and_holds_at_the_target() {
        let trainer = Trainer { enabled: true, start_bpm: 60.0, target_bpm: 70.0, step_bpm: 6.0, every: 3, unit: StepUnit::Seconds };
        let mut click = started(PracticeSettings { trainer, ..Default::default() });
        // At 60 BPM beats fall on whole seconds; the beat at 3 s brings the step.
        let ticks = run(&mut click, 3.5);
        assert_eq!(ticks.last().unwrap(), &(3 * i64::from(SR), 66.0));
        assert!(!click.at_target);
        run(&mut click, 4.0);
        assert_eq!(click.bpm, 70.0, "the last step stops at the target");
        assert!(click.at_target);
        run(&mut click, 10.0);
        assert_eq!(click.bpm, 70.0, "and holds there");
    }

    #[test]
    fn the_trainer_can_slow_down_too() {
        let trainer = Trainer { enabled: true, start_bpm: 100.0, target_bpm: 90.0, step_bpm: 4.0, every: 1, unit: StepUnit::Bars };
        let mut click = started(PracticeSettings { trainer, ..Default::default() });
        run(&mut click, 20.0);
        assert_eq!(click.bpm, 90.0);
        assert!(click.at_target);
    }

    #[test]
    fn changing_settings_while_running_keeps_the_beat_going() {
        let mut click = started(PracticeSettings { bpm: 120.0, ..Default::default() });
        run(&mut click, 1.2);
        click.set(PracticeSettings { bpm: 60.0, ..Default::default() });
        let ticks = run(&mut click, 2.0);
        // The beat already scheduled at 1.5 s still comes; then one per second.
        assert_eq!(ticks[0].0, (1.5 * f64::from(SR)) as i64);
        assert_eq!(ticks[1].0, (2.5 * f64::from(SR)) as i64);
    }

    #[test]
    fn stopping_lets_the_last_click_ring_out_and_adds_no_more() {
        let mut click = started(PracticeSettings::default());
        run(&mut click, 0.01);
        click.stop();
        let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
        click.render(&mut l, &mut r);
        assert!(l[10_000..].iter().all(|s| *s == 0.0));
        assert_eq!(click.beats, 1);
    }

    #[test]
    fn the_click_is_quiet() {
        for sound in ClickSound::ALL {
            let mut click = started(PracticeSettings { sound, volume: 1.0, ..Default::default() });
            let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
            click.render(&mut l, &mut r);
            let peak = l.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.05 && peak <= 0.5, "{sound:?}: {peak}");
        }
    }

    #[test]
    fn odd_settings_are_brought_into_range() {
        let s = PracticeSettings { bpm: 9_000.0, beats_per_bar: 0, beat_value: 5, volume: f32::NAN, ..Default::default() }.sanitized();
        assert_eq!((s.bpm, s.beats_per_bar, s.beat_value, s.volume), (MAX_BPM, 1, 4, 0.5));
    }
}
