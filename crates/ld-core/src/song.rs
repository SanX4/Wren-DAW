//! The song on the Practice screen: a file, loops inside it, and a speed.
//!
//! The song plays as an ordinary clip on its own track, so everything the
//! timeline can do (playing, the loop, recording takes over it, export) works
//! with it unchanged. [`Project::apply_song`] keeps that clip and the
//! timeline's loop in step with the song. The clip plays the chosen loop from
//! the start of the timeline, `1 / speed` times as long as the loop is, and
//! stretches only that part of the file, so a slowed loop is ready in a
//! moment however long the song is.

use crate::model::*;

/// The slowest and the fastest the song plays, as a share of its own speed.
pub const MIN_SONG_SPEED: f64 = 0.25;
pub const MAX_SONG_SPEED: f64 = 2.0;
/// The shortest loop, in seconds of the file. Shorter, it stops being a
/// passage and becomes a buzz; and the jump back has fades of its own.
pub const MIN_SONG_LOOP: f64 = 0.1;
/// The shortest loop in builds that read up to format 6.
const OLD_MIN_SONG_LOOP: f64 = 0.5;
/// Most loops one song keeps.
pub const MAX_SONG_LOOPS: usize = 99;
/// Most loops Wren 0.8 keeps: a song with more needs format 6.
const OLD_SONG_LOOPS: usize = 12;
/// Longest Speed Trainer step and most times round between steps.
pub const MAX_TRAINER_STEP: f64 = 0.5;
pub const MAX_TRAINER_EVERY: u32 = 99;
/// Sound kept on each side of a loop when it is stretched, in seconds of the
/// file, so that the ends of the copy are not cut dry.
const MARGIN: f64 = 0.5;
/// Fade at each end of the clip, so that the jump from the end of the loop
/// back to its start does not click.
const FADE: f64 = 0.004;
const MAX_NAME: usize = 60;

impl PracticeSong {
    /// The loop that plays.
    pub fn current_loop(&self) -> &SongLoop {
        &self.loops[self.current.min(self.loops.len() - 1)]
    }
}

impl SongTrainer {
    /// The same settings, in range: speeds as [`fit_song_speed`] keeps them,
    /// a step of at least 1 percent and at least one time round.
    pub fn fitted(self) -> SongTrainer {
        let step = if self.step.is_finite() { ((self.step * 100.0).round() / 100.0).clamp(0.01, MAX_TRAINER_STEP) } else { 0.05 };
        SongTrainer {
            enabled: self.enabled,
            from: fit_song_speed(self.from),
            to: fit_song_speed(self.to),
            step,
            every: self.every.clamp(1, MAX_TRAINER_EVERY),
        }
    }

    /// The speed after `speed`: one step towards the target, never past it.
    /// `None` at the target.
    pub fn next_speed(&self, speed: f64) -> Option<f64> {
        let t = self.fitted();
        let speed = fit_song_speed(speed);
        if (speed - t.to).abs() < 0.005 {
            return None;
        }
        let next = if t.to > speed { (speed + t.step).min(t.to) } else { (speed - t.step).max(t.to) };
        Some(fit_song_speed(next))
    }

    /// Every speed a run plays, from the first to the target.
    pub fn speeds(&self) -> Vec<f64> {
        let mut speeds = vec![self.fitted().from];
        while let Some(next) = self.next_speed(*speeds.last().unwrap_or(&1.0)) {
            speeds.push(next);
        }
        speeds
    }
}

/// A loop from two points in either order, inside a file `duration` seconds
/// long and at least [`MIN_SONG_LOOP`] long.
pub fn fit_loop(a: f64, b: f64, duration: f64) -> (f64, f64) {
    let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
    let (a, b) = (finite(a), finite(b));
    let (start, end) = (a.min(b), a.max(b));
    let latest = (duration - MIN_SONG_LOOP).max(0.0);
    let start = start.clamp(0.0, latest);
    let end = end.clamp((start + MIN_SONG_LOOP).min(duration), duration.max(start));
    (start, end)
}

/// A speed kept in range, to whole hundredths so that the same speed always
/// names the same stretched copy.
pub fn fit_song_speed(speed: f64) -> f64 {
    if !speed.is_finite() {
        return 1.0;
    }
    ((speed * 100.0).round() / 100.0).clamp(MIN_SONG_SPEED, MAX_SONG_SPEED)
}

impl Project {
    /// Whether a build that reads up to format 5 would lose something when
    /// saving this project.
    pub fn needs_format_6(&self) -> bool {
        self.song.as_ref().is_some_and(|s| s.loops.len() > OLD_SONG_LOOPS) || self.fx_slots().any(|f| f.sample.is_some()) || self.has_controls()
    }

    /// The song's clip as it would be at `speed`, without changing anything:
    /// what the Speed Trainer plays next, so it can be made ready.
    pub fn song_clip_at(&self, speed: f64) -> Option<Clip> {
        let mut other = self.clone();
        other.set_song_speed(speed);
        other.song_clip().cloned()
    }

    /// The project as it plays with the song at `speed`, for the Speed
    /// Trainer: the song's own speed is left as it is.
    pub fn with_song_speed(&self, speed: f64) -> Project {
        let mut other = self.clone();
        other.set_song_speed(speed);
        other
    }

    /// Whether a build that reads up to format 6 would change the song: it
    /// makes every loop at least half a second long.
    pub(crate) fn song_needs_format_7(&self) -> bool {
        let shorter = |l: &SongLoop| l.end - l.start < OLD_MIN_SONG_LOOP - 1.0e-9;
        self.song.as_ref().is_some_and(|s| s.loops.iter().any(shorter))
    }

    /// Puts another file in the song's place and keeps its loops, speed and
    /// Speed Trainer: a loop that starts past the new file's end goes, one
    /// that runs over it is cut there, and the whole of the old song is the
    /// whole of the new. With no loop left, the new song is looped whole.
    /// `false` if the file is not in the project or is too short.
    pub fn replace_song_keeping_loops(&mut self, media: MediaId) -> bool {
        let Some(old) = self.song.clone() else { return self.open_song(media) };
        let Some(duration) = self.media(media).map(|m| m.duration).filter(|d| *d >= MIN_SONG_LOOP) else { return false };
        let old_duration = self.media(old.media).map_or(f64::INFINITY, |m| m.duration);
        if !self.open_song(media) {
            return false;
        }
        let chosen = old.current.min(old.loops.len().saturating_sub(1));
        let mut loops = Vec::new();
        let mut current = 0;
        for (i, l) in old.loops.iter().enumerate() {
            let whole = l.start <= 0.0 && l.end >= old_duration - 1.0e-6;
            let end = if whole { duration } else { l.end.min(duration) };
            if l.start > duration - MIN_SONG_LOOP {
                continue;
            }
            if i == chosen {
                current = loops.len();
            }
            let (start, end) = fit_loop(l.start, end, duration);
            loops.push(SongLoop { name: l.name.clone(), start, end });
        }
        let Some(song) = self.song.as_mut() else { return false };
        if !loops.is_empty() {
            song.loops = loops;
            song.current = current;
        }
        song.speed = old.speed;
        song.trainer = old.trainer;
        self.apply_song()
    }

    /// How long the loop plays at each of `speeds`, as the timeline's loop is
    /// at that speed.
    pub fn song_laps(&self, speeds: &[f64]) -> Vec<f64> {
        let mut known: Vec<(f64, f64)> = Vec::new();
        speeds
            .iter()
            .map(|&speed| {
                if let Some(&(_, lap)) = known.iter().find(|(s, _)| *s == speed) {
                    return lap;
                }
                let lap = self.with_song_speed(speed).loop_region.map_or(0.0, |r| r.length());
                known.push((speed, lap));
                lap
            })
            .collect()
    }

    /// Lets only `tracks` be heard, as soloing them alone would: what plays
    /// into them and what they play into is heard with them.
    pub fn hear_only(&mut self, tracks: &[TrackId]) {
        for track in &mut self.tracks {
            track.solo = tracks.contains(&track.id);
            track.automation.retain(|e| e.target != crate::AutoTarget::Solo);
        }
    }

    pub fn set_song_trainer(&mut self, trainer: SongTrainer) {
        if let Some(song) = self.song.as_mut() {
            song.trainer = trainer.fitted();
        }
    }

    /// Whether the project has a song, and the file is still in it.
    pub fn song_media(&self) -> Option<&Media> {
        self.media(self.song.as_ref()?.media)
    }

    /// The song's clip, if it is still on the timeline.
    pub fn song_clip(&self) -> Option<&Clip> {
        self.clip(self.song.as_ref()?.clip)
    }

    /// Makes `media` the song, with the whole of it as its one loop. The same
    /// file again keeps its loops and speed. The song's clip is put back, or
    /// made on a track of its own, and the timeline's loop is set to it.
    /// `false` if the file is not in the project or is too short.
    pub fn open_song(&mut self, media: MediaId) -> bool {
        let Some((name, duration)) = self.media(media).map(|m| (m.name.clone(), m.duration)).filter(|(_, d)| *d >= MIN_SONG_LOOP) else {
            return false;
        };
        let old = self.song.take();
        let track = old.as_ref().and_then(|s| self.song_track(s));
        // The song being replaced leaves its clip.
        if let Some(old) = &old {
            if old.media != media {
                self.remove_clip(old.clip);
                if let (Some(track), Some(from)) = (track, self.media(old.media).map(|m| m.name.clone())) {
                    if let Some(t) = self.track_mut(track).filter(|t| t.name == from) {
                        t.name = name.clone();
                    }
                }
            }
        }
        let track = track.unwrap_or_else(|| self.add_track(name));
        let song = match old.filter(|s| s.media == media) {
            Some(same) => PracticeSong { track, ..same },
            None => PracticeSong {
                media,
                track,
                clip: ClipId::default(),
                speed: 1.0,
                loops: vec![SongLoop { name: WHOLE_SONG.to_string(), start: 0.0, end: duration }],
                current: 0,
                trainer: SongTrainer::default(),
            },
        };
        self.song = Some(song);
        self.apply_song()
    }

    /// The track the song's clip is on, or else the track it was made for.
    fn song_track(&self, song: &PracticeSong) -> Option<TrackId> {
        match self.locate_clip(song.clip) {
            Some((t, _)) => Some(self.tracks[t].id),
            None => self.track(song.track).map(|t| t.id),
        }
    }

    /// Puts the song's clip and the timeline's loop right for the song as it
    /// is now: the loop plays from the start of the timeline, at the song's
    /// speed. Makes the clip again if it was deleted. `false` if there is no
    /// song, or its file has gone.
    pub fn apply_song(&mut self) -> bool {
        let Some(song) = self.song.clone() else { return false };
        let Some((name, duration)) = self.media(song.media).map(|m| (m.name.clone(), m.duration)) else {
            self.song = None;
            return false;
        };
        let track = match self.song_track(&song) {
            Some(track) => track,
            None => self.add_track(name.clone()),
        };
        let id = if self.locate_clip(song.clip).is_some() {
            song.clip
        } else {
            match self.add_audio_clip(track, song.media, 0.0) {
                Some(id) => id,
                None => return false,
            }
        };
        let (start, end) = fit_loop(song.current_loop().start, song.current_loop().end, duration);
        let speed = fit_song_speed(song.speed);
        let length = ((end - start) / speed).max(MIN_CLIP_LENGTH);
        let Some(clip) = self.clip_mut(id) else { return false };
        clip.name = name;
        clip.start = 0.0;
        clip.offset = start;
        clip.length = length;
        clip.speed = speed;
        clip.pitch = 0.0;
        // At the original speed the file plays as it is, with nothing to make.
        clip.part = (speed != 1.0).then(|| ((start - MARGIN).max(0.0), (end + MARGIN).min(duration)));
        clip.fade_in = FADE.min(length / 2.0);
        clip.fade_out = FADE.min(length / 2.0);
        self.loop_region = Some(Region::new(0.0, length));
        self.loop_enabled = true;
        if let Some((t, _)) = self.locate_clip(id) {
            let on = self.tracks[t].id;
            if let Some(song) = self.song.as_mut() {
                song.clip = id;
                song.track = on;
            }
        }
        true
    }

    /// Sets how fast the song plays, in range, to whole percents.
    pub fn set_song_speed(&mut self, speed: f64) {
        let Some(song) = self.song.as_mut() else { return };
        song.speed = fit_song_speed(speed);
        self.apply_song();
    }

    /// Moves the chosen loop to `a`..`b` (seconds of the file, either order).
    pub fn set_song_range(&mut self, a: f64, b: f64) {
        let Some(duration) = self.song_media().map(|m| m.duration) else { return };
        let Some(song) = self.song.as_mut() else { return };
        let (start, end) = fit_loop(a, b, duration);
        let current = song.current.min(song.loops.len() - 1);
        // "Whole song" would be wrong for a part of it.
        if song.loops[current].name == WHOLE_SONG && (start > 0.0 || end < duration) {
            song.loops[current].name = free_loop_name(&song.loops, 1);
        }
        song.loops[current].start = start;
        song.loops[current].end = end;
        self.apply_song();
    }

    /// Adds a loop with the chosen loop's range and chooses it. `false` if the
    /// song has all the loops it can hold.
    pub fn add_song_loop(&mut self) -> bool {
        let Some(song) = self.song.as_mut().filter(|s| s.loops.len() < MAX_SONG_LOOPS) else { return false };
        let (start, end) = (song.current_loop().start, song.current_loop().end);
        let name = free_loop_name(&song.loops, song.loops.len() + 1);
        song.loops.push(SongLoop { name, start, end });
        song.current = song.loops.len() - 1;
        self.apply_song();
        true
    }

    pub fn select_song_loop(&mut self, index: usize) {
        let Some(song) = self.song.as_mut().filter(|s| index < s.loops.len()) else { return };
        song.current = index;
        self.apply_song();
    }

    /// Removes a loop. The last one cannot go.
    pub fn remove_song_loop(&mut self, index: usize) {
        let Some(song) = self.song.as_mut().filter(|s| s.loops.len() > 1 && index < s.loops.len()) else { return };
        song.loops.remove(index);
        if song.current > index || song.current >= song.loops.len() {
            song.current = song.current.saturating_sub(1).min(song.loops.len() - 1);
        }
        self.apply_song();
    }

    pub fn rename_song_loop(&mut self, index: usize, name: &str) {
        let Some(l) = self.song.as_mut().and_then(|s| s.loops.get_mut(index)) else { return };
        let name: String = name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
        if !name.trim().is_empty() {
            l.name = name;
        }
    }

    /// Repairs a song read from a file, or drops it if its file is not in the
    /// project. The song's clip is left as it is.
    pub(crate) fn sanitize_song(&mut self) {
        let Some(mut song) = self.song.take() else { return };
        let Some(duration) = self.media(song.media).map(|m| m.duration).filter(|d| *d >= MIN_SONG_LOOP) else { return };
        song.speed = fit_song_speed(song.speed);
        song.trainer = song.trainer.fitted();
        song.loops.truncate(MAX_SONG_LOOPS);
        for l in &mut song.loops {
            (l.start, l.end) = fit_loop(l.start, l.end, duration);
            l.name = l.name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
            if l.name.trim().is_empty() {
                l.name = "Loop".to_string();
            }
        }
        if song.loops.is_empty() {
            song.loops.push(SongLoop { name: WHOLE_SONG.to_string(), start: 0.0, end: duration });
        }
        song.current = song.current.min(song.loops.len() - 1);
        self.song = Some(song);
    }
}

/// The name of a new song's first loop.
const WHOLE_SONG: &str = "Whole song";

/// "Loop n" for the first n from `from` that no loop is called yet.
fn free_loop_name(loops: &[SongLoop], from: usize) -> String {
    (from..).map(|n| format!("Loop {n}")).find(|name| !loops.iter().any(|l| l.name == *name)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn project() -> (Project, MediaId) {
        let mut p = Project::default();
        let media = p.add_media(PathBuf::from("song.wav"), 200.0, 2, 44_100);
        (p, media)
    }

    #[test]
    fn opening_a_song_makes_a_track_with_the_whole_song_looped() {
        let (mut p, media) = project();
        assert!(p.open_song(media));
        let song = p.song.clone().unwrap();
        assert_eq!(song.loops.len(), 1);
        assert_eq!((song.loops[0].start, song.loops[0].end, song.speed), (0.0, 200.0, 1.0));
        let clip = p.song_clip().unwrap();
        assert_eq!((clip.start, clip.offset, clip.length, clip.speed), (0.0, 0.0, 200.0, 1.0));
        assert_eq!(clip.part, None, "nothing to stretch at the original speed");
        assert_eq!(p.loop_region, Some(Region::new(0.0, 200.0)));
        assert!(p.loop_enabled);
        assert_eq!(p.tracks.len(), 1);
        assert_eq!(p.tracks[0].name, "song");
    }

    #[test]
    fn a_file_that_is_not_in_the_project_or_is_too_short_is_refused() {
        let (mut p, _) = project();
        assert!(!p.open_song(MediaId(999)));
        let short = p.add_media(PathBuf::from("blip.wav"), 0.05, 1, 44_100);
        assert!(!p.open_song(short));
        assert!(p.song.is_none() && p.tracks.is_empty());
    }

    #[test]
    fn a_slowed_loop_is_longer_and_stretches_only_its_own_part() {
        let (mut p, media) = project();
        p.open_song(media);
        p.set_song_range(60.0, 80.0);
        p.set_song_speed(0.5);
        let clip = p.song_clip().unwrap();
        assert_eq!((clip.offset, clip.length, clip.speed, clip.pitch), (60.0, 40.0, 0.5, 0.0));
        assert_eq!(clip.part, Some((59.5, 80.5)), "half a second of margin each side");
        assert_eq!(clip.copy_from(), 59.5);
        assert_eq!(p.loop_region, Some(Region::new(0.0, 40.0)));
        // The whole loop is inside what is stretched.
        assert!(clip.offset >= clip.part.unwrap().0 && clip.offset + clip.source_length() <= clip.part.unwrap().1);

        // Back to the original speed: the file plays as it is.
        p.set_song_speed(1.0);
        let clip = p.song_clip().unwrap();
        assert_eq!((clip.length, clip.part, clip.copy_from()), (20.0, None, 0.0));
    }

    #[test]
    fn the_margin_stays_inside_the_file() {
        let (mut p, media) = project();
        p.open_song(media);
        p.set_song_range(0.0, 200.0);
        p.set_song_speed(0.7);
        assert_eq!(p.song_clip().unwrap().part, Some((0.0, 200.0)));
    }

    #[test]
    fn a_loop_can_be_a_tenth_of_a_second_and_then_needs_format_7() {
        let (mut p, _media) = project();
        assert!(p.open_song(_media));
        p.set_song_range(10.0, 10.5);
        assert!(!p.needs_format_7(), "half a second is as short as before");
        p.set_song_range(10.0, 10.2);
        let l = p.song.as_ref().unwrap().current_loop().clone();
        assert!((l.end - l.start - 0.2).abs() < 1e-9);
        assert!(p.needs_format_7(), "an older build would make it half a second long");
        p.set_song_speed(0.5);
        let clip = p.song_clip().unwrap();
        assert!((clip.length - 0.4).abs() < 1e-9);
        assert_eq!(clip.part, Some((9.5, 10.7)), "slowed with sound on each side");
    }

    #[test]
    fn a_new_file_for_the_song_can_keep_its_loops() {
        let (mut p, media) = project();
        p.open_song(media);
        p.set_song_range(60.0, 80.0);
        p.add_song_loop();
        p.set_song_range(150.0, 190.0);
        p.add_song_loop();
        p.set_song_range(170.0, 180.0);
        p.select_song_loop(1);
        p.set_song_speed(0.7);
        let shorter = p.add_media(PathBuf::from("live.wav"), 160.0, 2, 44_100);
        assert!(p.replace_song_keeping_loops(shorter));
        let song = p.song.clone().unwrap();
        assert_eq!(song.media, shorter);
        let ranges: Vec<(f64, f64)> = song.loops.iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(ranges, [(60.0, 80.0), (150.0, 160.0)], "a loop past the end goes, one over it is cut");
        assert_eq!(song.current, 1, "the chosen loop stays chosen");
        assert_eq!(song.speed, 0.7);
        assert_eq!(p.song_clip().unwrap().offset, 150.0);
        // None left: the whole song.
        let short = p.add_media(PathBuf::from("intro.wav"), 30.0, 2, 44_100);
        assert!(p.replace_song_keeping_loops(short));
        let song = p.song.clone().unwrap();
        assert_eq!(song.loops.len(), 1);
        assert_eq!((song.loops[0].start, song.loops[0].end), (0.0, 30.0));
        // The whole of the old song is the whole of the new.
        let (mut p, media) = project();
        p.open_song(media);
        let other = p.add_media(PathBuf::from("other.wav"), 120.0, 2, 44_100);
        assert!(p.replace_song_keeping_loops(other));
        assert_eq!(p.song.as_ref().unwrap().loops[0].end, 120.0);
    }

    #[test]
    fn only_the_song_and_the_guitar_are_heard_with_what_they_play_through() {
        let (mut p, media) = project();
        p.open_song(media);
        let song = p.song.as_ref().unwrap().track;
        let (guitar, bass, amp, drums) = (p.add_track("Guitar"), p.add_track("Bass"), p.add_track("Amp bus"), p.add_track("Drums"));
        p.set_track_output(guitar, Some(amp));
        p.set_track_output(bass, Some(amp));
        p.track_mut(drums).unwrap().solo = true;
        p.hear_only(&[song, guitar]);
        let heard = p.audible_tracks();
        assert!(heard.contains(&song) && heard.contains(&guitar) && heard.contains(&amp));
        assert!(!heard.contains(&bass) && !heard.contains(&drums));
    }

    #[test]
    fn ranges_and_speeds_are_kept_sensible() {
        assert_eq!(fit_loop(30.0, 10.0, 100.0), (10.0, 30.0), "either order");
        assert_eq!(fit_loop(10.0, 10.05, 100.0), (10.0, 10.1), "never shorter than the least");
        assert_eq!(fit_loop(99.95, 99.97, 100.0), (99.9, 100.0), "nor past the end");
        assert_eq!(fit_loop(-5.0, 500.0, 100.0), (0.0, 100.0));
        assert_eq!(fit_loop(f64::NAN, 3.0, 100.0), (0.0, 3.0));
        assert_eq!(fit_song_speed(0.7049), 0.7);
        assert_eq!(fit_song_speed(0.0), MIN_SONG_SPEED);
        assert_eq!(fit_song_speed(50.0), MAX_SONG_SPEED);
        assert_eq!(fit_song_speed(f64::NAN), 1.0);
    }

    #[test]
    fn several_named_loops_each_remember_their_range() {
        let (mut p, media) = project();
        p.open_song(media);
        p.set_song_range(10.0, 20.0);
        assert!(p.add_song_loop());
        p.set_song_range(100.0, 110.0);
        p.rename_song_loop(1, "Solo");
        let song = p.song.clone().unwrap();
        assert_eq!(song.current, 1);
        assert_eq!((song.loops[0].start, song.loops[0].end), (10.0, 20.0));
        assert_eq!((song.loops[1].name.as_str(), song.loops[1].start), ("Solo", 100.0));
        assert_eq!(p.song_clip().unwrap().offset, 100.0);

        p.select_song_loop(0);
        assert_eq!(p.song_clip().unwrap().offset, 10.0);
        p.rename_song_loop(0, "   ");
        assert_eq!(p.song.as_ref().unwrap().loops[0].name, "Loop 1", "a blank name is ignored");

        p.select_song_loop(1);
        p.remove_song_loop(0);
        let song = p.song.clone().unwrap();
        assert_eq!((song.loops.len(), song.current), (1, 0), "the chosen loop stays chosen");
        assert_eq!(song.loops[0].name, "Solo");
        p.remove_song_loop(0);
        assert_eq!(p.song.as_ref().unwrap().loops.len(), 1, "the last loop stays");
    }

    #[test]
    fn a_part_of_the_song_is_not_called_the_whole_song() {
        let (mut p, media) = project();
        p.open_song(media);
        assert_eq!(p.song.as_ref().unwrap().loops[0].name, "Whole song");
        p.set_song_range(0.0, 200.0);
        assert_eq!(p.song.as_ref().unwrap().loops[0].name, "Whole song", "still all of it");
        p.set_song_range(60.0, 80.0);
        assert_eq!(p.song.as_ref().unwrap().loops[0].name, "Loop 1");
        assert!(p.add_song_loop());
        assert_eq!(p.song.as_ref().unwrap().loops[1].name, "Loop 2");
        // A name of the user's own is kept.
        p.rename_song_loop(1, "Solo");
        p.set_song_range(100.0, 110.0);
        assert_eq!(p.song.as_ref().unwrap().loops[1].name, "Solo");
    }

    #[test]
    fn there_is_a_limit_to_the_loops() {
        let (mut p, media) = project();
        p.open_song(media);
        while p.add_song_loop() {}
        assert_eq!(p.song.as_ref().unwrap().loops.len(), MAX_SONG_LOOPS);
    }

    #[test]
    fn the_trainer_steps_to_its_target_and_holds() {
        let t = SongTrainer { enabled: true, ..SongTrainer::default() };
        let speeds = t.speeds();
        assert_eq!(speeds.len(), 9);
        assert_eq!((speeds[0], speeds[1], speeds[8]), (0.6, 0.65, 1.0));
        assert_eq!(t.next_speed(1.0), None, "it holds at the target");
        let odd = SongTrainer { from: 0.6, to: 0.72, step: 0.05, ..t };
        assert_eq!(odd.speeds(), vec![0.6, 0.65, 0.7, 0.72], "the last step stops at the target");
        let down = SongTrainer { from: 1.0, to: 0.8, step: 0.1, ..t };
        assert_eq!(down.speeds(), vec![1.0, 0.9, 0.8]);
        let wild = SongTrainer { from: f64::NAN, to: 9.0, step: -3.0, every: 0, enabled: true }.fitted();
        assert_eq!((wild.from, wild.to, wild.step, wild.every), (1.0, MAX_SONG_SPEED, 0.01, 1));
    }

    #[test]
    fn the_trainer_s_next_clip_is_worked_out_without_changing_the_song() {
        let (mut p, media) = project();
        p.open_song(media);
        p.set_song_range(60.0, 80.0);
        p.set_song_speed(0.6);
        let next = p.song_clip_at(0.65).unwrap();
        assert_eq!((next.speed, next.length), (0.65, 20.0 / 0.65));
        assert_eq!(p.song.as_ref().unwrap().speed, 0.6);
        assert_eq!(p.with_song_speed(0.7).song_clip().unwrap().speed, 0.7);
        assert_eq!(p.song_clip().unwrap().speed, 0.6);
    }

    #[test]
    fn a_deleted_clip_comes_back_and_the_same_song_keeps_its_settings() {
        let (mut p, media) = project();
        p.open_song(media);
        p.set_song_range(5.0, 15.0);
        p.set_song_speed(0.8);
        let id = p.song.as_ref().unwrap().clip;
        p.remove_clip(id);
        assert!(p.song_clip().is_none());
        // Opening the same file again puts it back as it was.
        assert!(p.open_song(media));
        let clip = p.song_clip().unwrap();
        assert_eq!((clip.offset, clip.speed), (5.0, 0.8));
        assert_eq!(p.tracks.len(), 1, "on the same track");
        assert_eq!(p.song.as_ref().unwrap().loops.len(), 1);
    }

    #[test]
    fn another_song_takes_the_place_of_the_first() {
        let (mut p, media) = project();
        p.open_song(media);
        let other = p.add_media(PathBuf::from("other.wav"), 90.0, 2, 44_100);
        assert!(p.open_song(other));
        assert_eq!(p.tracks.len(), 1);
        assert_eq!(p.tracks[0].clips.len(), 1);
        assert_eq!(p.tracks[0].name, "other", "the track is named for the new song");
        let song = p.song.as_ref().unwrap();
        assert_eq!((song.media, song.loops[0].end), (other, 90.0));
    }

    #[test]
    fn trimming_the_clip_out_of_its_part_gives_the_part_up() {
        let (mut p, media) = project();
        p.open_song(media);
        p.set_song_range(60.0, 80.0);
        p.set_song_speed(0.5);
        let id = p.song.as_ref().unwrap().clip;
        // Shorter is still inside.
        p.trim_clip_end(id, 30.0);
        assert!(p.clip(id).unwrap().part.is_some());
        // Longer than what was stretched: the whole file is stretched instead.
        p.trim_clip_end(id, 90.0);
        assert_eq!(p.clip(id).unwrap().part, None);
    }

    #[test]
    fn a_song_whose_file_is_gone_is_dropped() {
        let (mut p, media) = project();
        p.open_song(media);
        p.media.clear();
        assert!(!p.apply_song());
        assert!(p.song.is_none());
    }

    #[test]
    fn a_damaged_song_is_repaired_on_load() {
        let (mut p, media) = project();
        p.open_song(media);
        let song = p.song.as_mut().unwrap();
        song.speed = f64::NAN;
        song.current = 40;
        song.loops = vec![SongLoop { name: "\u{7}".into(), start: 900.0, end: -3.0 }];
        p.sanitize_song();
        let song = p.song.as_ref().unwrap();
        assert_eq!(song.speed, 1.0);
        assert_eq!(song.current, 0);
        assert_eq!((song.loops[0].start, song.loops[0].end), (0.0, 200.0), "put in order and in range");
        assert_eq!(song.loops[0].name, "Loop");

        p.song.as_mut().unwrap().loops.clear();
        p.sanitize_song();
        assert_eq!(p.song.as_ref().unwrap().loops.len(), 1);
        p.song.as_mut().unwrap().media = MediaId(77);
        p.sanitize_song();
        assert!(p.song.is_none());
    }
}
