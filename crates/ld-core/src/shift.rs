//! Moving recordings by a measured delay.

use crate::model::*;
use std::path::PathBuf;

impl Project {
    /// Moves every clip that plays one of the recordings in `files`, in the
    /// tracks and in their takes, `seconds` earlier (later when negative). A clip
    /// pushed before zero is trimmed there, as a recording placed too early is.
    /// Returns how many clips moved.
    pub fn move_recordings(&mut self, files: &[PathBuf], seconds: f64) -> usize {
        let wanted: Vec<MediaId> = self.media.iter().filter(|m| files.contains(&m.path)).map(|m| m.id).collect();
        let mut moved = 0;
        for track in &mut self.tracks {
            let lanes = track.takes.iter_mut().flat_map(|l| l.clips.iter_mut());
            for clip in track.clips.iter_mut().chain(lanes) {
                if clip.source.media().is_some_and(|m| wanted.contains(&m)) && move_clip_earlier(clip, seconds) {
                    moved += 1;
                }
            }
        }
        moved
    }
}

fn move_clip_earlier(clip: &mut Clip, seconds: f64) -> bool {
    let start = clip.start - seconds;
    if start >= 0.0 {
        clip.start = start;
        return true;
    }
    // What would fall before zero is cut off the front.
    let cut = -start;
    let length = clip.length - cut;
    if length < MIN_CLIP_LENGTH {
        return false;
    }
    clip.offset = clip.source_time(clip.start + cut);
    clip.start = 0.0;
    clip.length = length;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_take(start: f64) -> (Project, PathBuf) {
        let mut p = Project::default();
        let track = p.add_track("Guitar");
        let file = PathBuf::from("C:/take.wav");
        let media = p.add_media(file.clone(), 4.0, 1, 48_000);
        p.record_takes(track, media, &[crate::takes::Pass { start, length: 4.0, offset: 0.0 }], 0).unwrap();
        (p, file)
    }

    #[test]
    fn a_recording_moves_earlier_and_back() {
        let (mut p, file) = with_take(2.0);
        assert_eq!(p.move_recordings(&[file.clone()], 0.0125), 1);
        assert!((p.tracks[0].clips[0].start - 1.9875).abs() < 1e-9);
        p.move_recordings(&[file], -0.0125);
        assert!((p.tracks[0].clips[0].start - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_move_past_the_start_trims_the_front_and_other_files_stay() {
        let (mut p, file) = with_take(0.005);
        let other = p.add_media(PathBuf::from("C:/other.wav"), 1.0, 1, 48_000);
        let track = p.tracks[0].id;
        p.record_takes(track, other, &[crate::takes::Pass { start: 10.0, length: 1.0, offset: 0.0 }], 0).unwrap();
        assert_eq!(p.move_recordings(&[file], 0.020), 1);
        let clip = &p.tracks[0].clips[0];
        assert_eq!(clip.start, 0.0);
        assert!((clip.offset - 0.015).abs() < 1e-9 && (clip.length - 3.985).abs() < 1e-9);
        assert_eq!(p.tracks[0].clips[1].start, 10.0);
    }

    #[test]
    fn a_recording_with_stretch_markers_cut_at_the_start_stays_in_step() {
        let (mut p, file) = with_take(0.0);
        let id = p.tracks[0].clips[0].id;
        p.tracks[0].takes.clear();
        assert!(p.add_stretch_marker(id, 1.0).is_some());
        assert!(p.move_stretch_marker(id, 1, 1.5));
        let was = p.clip(id).unwrap().source_time(2.0);
        assert_eq!(p.move_recordings(&[file], 0.5), 1);
        let now = p.clip(id).unwrap().source_time(1.5);
        assert!((now - was).abs() < 1.0e-9, "{now} is not {was}");
    }
}
