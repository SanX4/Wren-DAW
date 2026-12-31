//! Stretch markers: places in an audio item's file pinned to places in the
//! item, so that one part of it plays faster or slower than the rest.
//!
//! A marker holds a place in the file (`source`) and where it falls in the
//! item's "unit time" (`at`): the time it would take to play at speed 1. The
//! file plays straight between markers, and at the item's own speed before the
//! first and after the last. The item's speed scales all of it, so changing the
//! speed keeps the markers' shares. Without markers, unit time is the file's
//! time, and nothing here is used.

use crate::model::*;
use serde::{Deserialize, Serialize};

/// A place in the file, in seconds, and where it falls in unit time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StretchMarker {
    pub source: f64,
    pub at: f64,
}

/// Markers closer than this in the file, in seconds, are one.
const CLOSEST_MARKERS: f64 = 0.01;
/// The most markers one item keeps.
pub const MAX_STRETCH_MARKERS: usize = 1_000;

/// Unit time of the place `source` in the file, with these markers.
pub fn unit_time(m: &[StretchMarker], source: f64) -> f64 {
    let (Some(first), Some(last)) = (m.first(), m.last()) else { return source };
    if source <= first.source {
        return first.at + (source - first.source);
    }
    if source >= last.source {
        return last.at + (source - last.source);
    }
    let i = m.partition_point(|k| k.source <= source);
    let (a, b) = (m[i - 1], m[i]);
    a.at + (source - a.source) * (b.at - a.at) / (b.source - a.source)
}

impl Clip {
    /// Unit time of the place `source` in the file.
    pub fn unit_time(&self, source: f64) -> f64 {
        unit_time(&self.stretch_markers, source)
    }

    /// The place in the file at unit time `at`.
    pub fn unit_source(&self, at: f64) -> f64 {
        let m = &self.stretch_markers;
        let (Some(first), Some(last)) = (m.first(), m.last()) else { return at };
        if at <= first.at {
            return first.source + (at - first.at);
        }
        if at >= last.at {
            return last.source + (at - last.at);
        }
        let i = m.partition_point(|k| k.at <= at);
        let (a, b) = (m[i - 1], m[i]);
        a.source + (at - a.at) * (b.source - a.source) / (b.at - a.at)
    }

    /// [`Clip::source_time`] for an item with markers.
    pub(crate) fn marked_source_time(&self, time: f64) -> f64 {
        self.unit_source(self.unit_time(self.offset) + (time - self.start) * self.speed)
    }

    /// [`Clip::timeline_time`] for an item with markers.
    pub(crate) fn marked_timeline_time(&self, source: f64) -> f64 {
        self.start + (self.unit_time(source) - self.unit_time(self.offset)) / self.speed
    }

    /// Where the item's stretched copy places the file's `source`, in seconds
    /// from where the copy begins, the file's `from`.
    pub fn copy_time(&self, from: f64, source: f64) -> f64 {
        if self.stretch_markers.is_empty() {
            (source - from) / self.speed
        } else {
            (self.unit_time(source) - self.unit_time(from)) / self.speed
        }
    }

    /// Moves the sound `seconds` later inside the item, which stays where it
    /// is, from when it played the file from `from_offset`. It stops where the
    /// item would play past either end of the file, `duration` long.
    pub fn slip(&mut self, from_offset: f64, seconds: f64, duration: f64) {
        let length = self.length * self.speed;
        let latest = self.unit_source(self.unit_time(duration) - length).max(0.0);
        let to = self.unit_source(self.unit_time(from_offset) - seconds * self.speed);
        self.offset = to.clamp(0.0, latest);
    }

    /// The places in the file where the speed changes between `from` and `to`,
    /// with the speed from each on: the item's own and the markers'. Starts
    /// with `from`.
    pub fn speed_pieces(&self, from: f64, to: f64) -> Vec<(f64, f64)> {
        let m = &self.stretch_markers;
        let speed_after = |i: Option<usize>| match i.map(|i| (m.get(i), m.get(i + 1))) {
            Some((Some(a), Some(b))) => self.speed * (b.source - a.source) / (b.at - a.at),
            _ => self.speed,
        };
        let mut pieces = vec![(from, speed_after(m.partition_point(|k| k.source <= from).checked_sub(1)))];
        for (i, marker) in m.iter().enumerate() {
            if marker.source > from && marker.source < to {
                pieces.push((marker.source, speed_after(Some(i))));
            }
        }
        pieces
    }
}

impl Project {
    /// Pins the place in an audio item's file heard at `time` with a marker.
    /// The item's first marker pins its two ends as well, so that moving it
    /// stretches only what is between them. Returns the marker's index.
    pub fn add_stretch_marker(&mut self, clip: ClipId, time: f64) -> Option<usize> {
        let item = self.clip_mut(clip).filter(|c| !c.is_midi())?;
        if time <= item.start || time >= item.end() || item.stretch_markers.len() >= MAX_STRETCH_MARKERS {
            return None;
        }
        let source = item.source_time(time);
        if item.stretch_markers.is_empty() {
            let (from, to) = (item.offset, item.offset + item.source_length());
            item.stretch_markers = vec![StretchMarker { source: from, at: from }, StretchMarker { source: to, at: to }];
        }
        if item.stretch_markers.iter().any(|m| (m.source - source).abs() < CLOSEST_MARKERS) {
            return None;
        }
        let marker = StretchMarker { source, at: item.unit_time(source) };
        let index = item.stretch_markers.partition_point(|m| m.source < source);
        item.stretch_markers.insert(index, marker);
        Some(index)
    }

    /// Moves marker `index` of an item to be heard at `time`, keeping the
    /// file's place it pins. What lies between it and its neighbours plays
    /// faster or slower, within the speeds an item can have. The first and
    /// last markers stay where they are.
    pub fn move_stretch_marker(&mut self, clip: ClipId, index: usize, time: f64) -> bool {
        let Some(item) = self.clip_mut(clip) else { return false };
        let markers = &item.stretch_markers;
        if index == 0 || index + 1 >= markers.len() || !time.is_finite() {
            return false;
        }
        let (before, here, after) = (markers[index - 1], markers[index], markers[index + 1]);
        let wanted = item.unit_time(item.offset) + (time - item.start) * item.speed;
        // Each side's own speed, times the item's, stays within the limits.
        let speed = item.speed;
        let lowest = (before.at + speed * (here.source - before.source) / MAX_CLIP_SPEED)
            .max(after.at - speed * (after.source - here.source) / MIN_CLIP_SPEED);
        let highest = (before.at + speed * (here.source - before.source) / MIN_CLIP_SPEED)
            .min(after.at - speed * (after.source - here.source) / MAX_CLIP_SPEED);
        if lowest > highest {
            return false;
        }
        item.stretch_markers[index].at = wanted.clamp(lowest, highest);
        true
    }

    /// Takes marker `index` away. The last one left takes the others with it,
    /// and the item plays at its own speed again.
    pub fn remove_stretch_marker(&mut self, clip: ClipId, index: usize) -> bool {
        let Some(item) = self.clip_mut(clip) else { return false };
        if index >= item.stretch_markers.len() {
            return false;
        }
        item.stretch_markers.remove(index);
        if item.stretch_markers.len() < 3 && item.stretch_markers.iter().all(|m| m.at == m.source) {
            item.stretch_markers.clear();
        }
        true
    }

    /// Takes every marker away from an item: it plays at its own speed again,
    /// from the same start for the same length.
    pub fn clear_stretch_markers(&mut self, clip: ClipId) -> bool {
        let Some(item) = self.clip_mut(clip).filter(|c| !c.stretch_markers.is_empty()) else { return false };
        item.stretch_markers.clear();
        true
    }

    /// Keeps only markers that make sense: in order, apart, finite, and at
    /// speeds an item can have.
    pub(crate) fn sanitize_stretch_markers(&mut self) {
        for clip in self.tracks.iter_mut().flat_map(|t| t.clips.iter_mut().chain(t.takes.iter_mut().flat_map(|l| &mut l.clips))) {
            let markers = &mut clip.stretch_markers;
            markers.retain(|m| m.source.is_finite() && m.at.is_finite());
            markers.sort_by(|a, b| a.source.total_cmp(&b.source));
            markers.truncate(MAX_STRETCH_MARKERS);
            let mut kept: Vec<StretchMarker> = Vec::with_capacity(markers.len());
            for m in markers.drain(..) {
                let fits = kept.last().is_none_or(|k| {
                    let ratio = (m.source - k.source) / (m.at - k.at);
                    m.source - k.source >= CLOSEST_MARKERS && m.at > k.at && (MIN_CLIP_SPEED..=MAX_CLIP_SPEED).contains(&ratio)
                });
                if fits {
                    kept.push(m);
                }
            }
            *markers = kept;
            if clip.is_midi() {
                clip.stretch_markers.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An audio item of 4 s from 1 s, playing its file from 0.
    fn item() -> (Project, ClipId) {
        let mut p = Project::default();
        let track = p.add_track("");
        let media = p.add_media("a.wav".into(), 10.0, 1, 48_000);
        let clip = p.add_audio_clip(track, media, 1.0).unwrap();
        p.trim_clip_end(clip, 5.0);
        (p, clip)
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1.0e-9, "{a} is not {b}");
    }

    #[test]
    fn a_first_marker_pins_the_ends_and_changes_nothing_heard() {
        let (mut p, c) = item();
        assert_eq!(p.add_stretch_marker(c, 3.0), Some(1));
        let clip = p.clip(c).unwrap();
        let sources: Vec<f64> = clip.stretch_markers.iter().map(|m| m.source).collect();
        assert_eq!(sources, [0.0, 2.0, 4.0]);
        for t in [1.0, 2.5, 4.9] {
            close(clip.source_time(t), t - 1.0);
            close(clip.timeline_time(t - 1.0), t);
        }
        assert!(clip.is_stretched(), "it is played from a copy made with its markers");
        assert_eq!(p.add_stretch_marker(c, 3.005), None, "too close to another");
        assert_eq!(p.add_stretch_marker(c, 6.0), None, "outside the item");
    }

    #[test]
    fn moving_a_marker_stretches_both_sides_and_keeps_the_ends() {
        let (mut p, c) = item();
        p.add_stretch_marker(c, 3.0);
        assert!(p.move_stretch_marker(c, 1, 4.0));
        let clip = p.clip(c).unwrap();
        close(clip.source_time(4.0), 2.0);
        close(clip.source_time(2.5), 1.0);
        close(clip.source_time(4.5), 3.0);
        close(clip.end(), 5.0);
        close(clip.source_time(5.0), 4.0);
        assert_eq!(clip.speed_pieces(0.0, 4.0), [(0.0, 2.0 / 3.0), (2.0, 2.0)]);
        // No faster than four times: the right side is 2 s of the file.
        assert!(p.move_stretch_marker(c, 1, 4.9));
        let clip = p.clip(c).unwrap();
        close(clip.source_time(4.5), 2.0);
        close(clip.timeline_time(2.0), 4.5);
        assert!(!p.move_stretch_marker(c, 0, 2.0), "the ends stay");
    }

    #[test]
    fn a_marker_keeps_its_share_when_the_speed_changes() {
        let (mut p, c) = item();
        p.add_stretch_marker(c, 3.0);
        p.move_stretch_marker(c, 1, 4.0);
        assert!(p.set_clip_speed(c, 2.0));
        let clip = p.clip(c).unwrap();
        close(clip.length, 2.0);
        close(clip.timeline_time(2.0), 2.5);
        close(clip.source_time(clip.end()), 4.0);
    }

    #[test]
    fn removing_markers_brings_the_item_back() {
        let (mut p, c) = item();
        p.add_stretch_marker(c, 3.0);
        assert!(p.remove_stretch_marker(c, 1));
        assert!(p.clip(c).unwrap().stretch_markers.is_empty(), "only the ends were left, unmoved");
        p.add_stretch_marker(c, 3.0);
        p.move_stretch_marker(c, 1, 4.0);
        assert!(p.clear_stretch_markers(c));
        let clip = p.clip(c).unwrap();
        assert!(!clip.is_stretched());
        close(clip.source_time(4.0), 3.0);
    }

    #[test]
    fn markers_that_cannot_be_played_are_dropped_when_loading() {
        let (mut p, c) = item();
        let m = |source, at| StretchMarker { source, at };
        p.clip_mut(c).unwrap().stretch_markers = vec![m(2.0, 2.0), m(0.0, 0.0), m(2.001, 2.5), m(3.0, 10.0), m(f64::NAN, 1.0), m(4.0, 3.0)];
        p.sanitize_stretch_markers();
        assert_eq!(p.clip(c).unwrap().stretch_markers, [m(0.0, 0.0), m(2.0, 2.0), m(4.0, 3.0)]);
    }

    #[test]
    fn slipping_moves_the_sound_with_its_markers_and_stops_at_the_files_ends() {
        let mut p = Project::default();
        let t = p.add_track("");
        let m = p.add_media("a.wav".into(), 10.0, 1, 48_000);
        let id = p.add_audio_clip(t, m, 0.0).unwrap();
        let clip = p.clip_mut(id).unwrap();
        // Between 2 and 6 s of the file, half as fast.
        clip.stretch_markers = vec![StretchMarker { source: 2.0, at: 2.0 }, StretchMarker { source: 6.0, at: 10.0 }];
        (clip.offset, clip.length) = (4.0, 3.0);
        // What was heard at 0 s is heard one second later.
        clip.slip(4.0, 1.0, 10.0);
        assert!((clip.source_time(1.0) - 4.0).abs() < 1.0e-9);
        clip.slip(4.0, 100.0, 10.0);
        assert_eq!(clip.offset, 0.0);
        clip.slip(4.0, -100.0, 10.0);
        assert!((clip.source_time(clip.end()) - 10.0).abs() < 1.0e-9);
        // Without markers, as always.
        clip.stretch_markers.clear();
        clip.speed = 2.0;
        clip.slip(1.0, -1.0, 10.0);
        assert_eq!(clip.offset, 3.0);
        clip.slip(1.0, -9.0, 10.0);
        assert_eq!(clip.offset, 4.0);
    }
}
