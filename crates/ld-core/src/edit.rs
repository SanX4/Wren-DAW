//! Editing operations. Every operation keeps the project valid: clips stay on
//! the timeline, inside their source, and fades never exceed the clip.

use crate::model::*;
use std::collections::BTreeMap;
use std::path::PathBuf;

impl Project {
    pub(crate) fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// True when two projects hold the same content. The id counter is ignored.
    pub fn same_content(&self, other: &Project) -> bool {
        self.format_version == other.format_version
            && self.tempo_bpm == other.tempo_bpm
            && self.time_signature == other.time_signature
            && self.media == other.media
            && self.tracks == other.tracks
            && self.master == other.master
            && self.loop_region == other.loop_region
            && self.loop_enabled == other.loop_enabled
            && self.markers == other.markers
    }

    // ---- tracks ---------------------------------------------------------

    pub fn add_track(&mut self, name: impl Into<String>) -> TrackId {
        let at = self.tracks.len();
        self.insert_track(at, name)
    }

    pub fn insert_track(&mut self, index: usize, name: impl Into<String>) -> TrackId {
        let id = TrackId(self.alloc_id());
        let mut name = name.into();
        if name.is_empty() {
            name = format!("Track {}", self.tracks.len() + 1);
        }
        let color = TRACK_COLORS[(id.0 as usize) % TRACK_COLORS.len()];
        let track = Track { id, name, color, ..Track::default() };
        self.tracks.insert(index.min(self.tracks.len()), track);
        id
    }

    pub fn remove_track(&mut self, id: TrackId) -> Option<Track> {
        let index = self.track_index(id)?;
        Some(self.tracks.remove(index))
    }

    /// Moves a track to `new_index`, clamped to the list.
    pub fn move_track(&mut self, id: TrackId, new_index: usize) {
        if let Some(index) = self.track_index(id) {
            let track = self.tracks.remove(index);
            self.tracks.insert(new_index.min(self.tracks.len()), track);
        }
    }

    pub fn track_index(&self, id: TrackId) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    // ---- media ----------------------------------------------------------

    /// Registers a file, reusing the entry if the same path is already known.
    pub fn add_media(&mut self, path: PathBuf, duration: f64, channels: u16, sample_rate: u32) -> MediaId {
        if let Some(existing) = self.media.iter().find(|m| m.path == path) {
            return existing.id;
        }
        let id = MediaId(self.alloc_id());
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "audio".to_string());
        self.media.push(Media { id, mix_down: false, path, name, duration, channels, sample_rate });
        id
    }

    pub fn media(&self, id: MediaId) -> Option<&Media> {
        self.media.iter().find(|m| m.id == id)
    }

    /// Length of the source behind a clip. `None` means unbounded or unknown.
    pub fn source_duration(&self, source: ClipSource) -> Option<f64> {
        match source {
            ClipSource::Audio { media } => self.media(media).map(|m| m.duration),
        }
    }

    // ---- clips ----------------------------------------------------------

    /// Places a whole media file on a track.
    pub fn add_audio_clip(&mut self, track: TrackId, media: MediaId, start: f64) -> Option<ClipId> {
        let (name, duration) = {
            let m = self.media(media)?;
            (m.name.clone(), m.duration)
        };
        self.track(track)?;
        let id = ClipId(self.alloc_id());
        let clip = Clip {
            id,
            name,
            start: start.max(0.0),
            length: duration.max(MIN_CLIP_LENGTH),
            offset: 0.0,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            source: ClipSource::Audio { media },
        };
        self.track_mut(track)?.clips.push(clip);
        Some(id)
    }

    /// Inserts a copy of `template` with a fresh id (paste and copy-drag).
    pub fn insert_clip_copy(&mut self, track: TrackId, template: &Clip, start: f64) -> Option<ClipId> {
        self.track(track)?;
        template.source.media().map_or(Some(()), |m| self.media(m).map(|_| ()))?;
        let id = ClipId(self.alloc_id());
        let mut clip = template.clone();
        clip.id = id;
        clip.start = start.max(0.0);
        self.track_mut(track)?.clips.push(clip);
        Some(id)
    }

    /// `(track index, clip index)` of a clip.
    pub fn locate_clip(&self, id: ClipId) -> Option<(usize, usize)> {
        self.tracks.iter().enumerate().find_map(|(t, track)| {
            track.clips.iter().position(|c| c.id == id).map(|c| (t, c))
        })
    }

    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        let (t, c) = self.locate_clip(id)?;
        Some(&self.tracks[t].clips[c])
    }

    pub fn clip_mut(&mut self, id: ClipId) -> Option<&mut Clip> {
        let (t, c) = self.locate_clip(id)?;
        Some(&mut self.tracks[t].clips[c])
    }

    pub fn remove_clip(&mut self, id: ClipId) -> Option<Clip> {
        let (t, c) = self.locate_clip(id)?;
        Some(self.tracks[t].clips.remove(c))
    }

    /// Moves a clip in time and optionally to another track.
    pub fn move_clip(&mut self, id: ClipId, to_track: TrackId, start: f64) -> bool {
        let Some(dest) = self.track_index(to_track) else { return false };
        let Some((t, c)) = self.locate_clip(id) else { return false };
        if t == dest {
            self.tracks[t].clips[c].start = start.max(0.0);
        } else {
            let mut clip = self.tracks[t].clips.remove(c);
            clip.start = start.max(0.0);
            self.tracks[dest].clips.push(clip);
        }
        true
    }

    /// Drags the left edge. The audio stays where it is on the timeline.
    pub fn trim_clip_start(&mut self, id: ClipId, new_start: f64) -> bool {
        let Some(clip) = self.clip_mut(id) else { return false };
        let end = clip.end();
        let earliest = (clip.start - clip.offset).max(0.0);
        let latest = (end - MIN_CLIP_LENGTH).max(earliest);
        let new_start = new_start.clamp(earliest, latest);
        clip.offset = (clip.offset + (new_start - clip.start)).max(0.0);
        clip.start = new_start;
        clip.length = end - new_start;
        clamp_fades(clip);
        true
    }

    /// Drags the right edge, never past the end of the source.
    pub fn trim_clip_end(&mut self, id: ClipId, new_end: f64) -> bool {
        let Some(source) = self.clip(id).map(|c| c.source) else { return false };
        let duration = self.source_duration(source);
        let Some(clip) = self.clip_mut(id) else { return false };
        let longest = duration.map_or(f64::MAX, |d| (d - clip.offset).max(MIN_CLIP_LENGTH));
        clip.length = (new_end - clip.start).clamp(MIN_CLIP_LENGTH, longest);
        clamp_fades(clip);
        true
    }

    /// Cuts a clip at timeline position `at` and returns the new right-hand
    /// clip. The two halves play back exactly like the original.
    pub fn split_clip(&mut self, id: ClipId, at: f64) -> Option<ClipId> {
        let (t, c) = self.locate_clip(id)?;
        let original = &self.tracks[t].clips[c];
        if at < original.start + MIN_CLIP_LENGTH || at > original.end() - MIN_CLIP_LENGTH {
            return None;
        }
        let new_id = ClipId(self.alloc_id());
        let original = &mut self.tracks[t].clips[c];
        let end = original.end();
        let mut right = original.clone();
        right.id = new_id;
        right.start = at;
        right.offset = original.offset + (at - original.start);
        right.length = end - at;
        right.fade_in = 0.0;
        original.length = at - original.start;
        original.fade_out = 0.0;
        clamp_fades(original);
        clamp_fades(&mut right);
        self.tracks[t].clips.insert(c + 1, right);
        Some(new_id)
    }

    /// Copies a clip so the copy starts where the original ends.
    pub fn duplicate_clip(&mut self, id: ClipId) -> Option<ClipId> {
        let (t, c) = self.locate_clip(id)?;
        let template = self.tracks[t].clips[c].clone();
        let track = self.tracks[t].id;
        self.insert_clip_copy(track, &template, template.end())
    }

    pub fn set_clip_fades(&mut self, id: ClipId, fade_in: Option<f64>, fade_out: Option<f64>) {
        let Some(clip) = self.clip_mut(id) else { return };
        // The fade being edited yields to the one that is left alone.
        if let Some(v) = fade_in {
            clip.fade_in = v.clamp(0.0, (clip.length - clip.fade_out).max(0.0));
        }
        if let Some(v) = fade_out {
            clip.fade_out = v.clamp(0.0, (clip.length - clip.fade_in).max(0.0));
        }
    }

    /// End of the last clip, in seconds.
    pub fn content_end(&self) -> f64 {
        self.tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(Clip::end)
            .fold(0.0, f64::max)
    }

    // ---- effects --------------------------------------------------------

    /// Appends an effect to a track, or to the master bus when `track` is `None`.
    pub fn add_fx(&mut self, track: Option<TrackId>, kind: &str, params: BTreeMap<String, f32>) -> Option<FxId> {
        if let Some(t) = track {
            self.track(t)?;
        }
        let id = FxId(self.alloc_id());
        let slot = FxSlot { id, kind: kind.to_string(), bypass: false, params, state: None, name: None };
        self.fx_chain_mut(track)?.push(slot);
        Some(id)
    }

    pub fn fx_chain(&self, track: Option<TrackId>) -> Option<&Vec<FxSlot>> {
        match track {
            Some(id) => self.track(id).map(|t| &t.fx),
            None => Some(&self.master.fx),
        }
    }

    pub fn fx_chain_mut(&mut self, track: Option<TrackId>) -> Option<&mut Vec<FxSlot>> {
        match track {
            Some(id) => self.track_mut(id).map(|t| &mut t.fx),
            None => Some(&mut self.master.fx),
        }
    }

    pub fn remove_fx(&mut self, track: Option<TrackId>, id: FxId) {
        if let Some(chain) = self.fx_chain_mut(track) {
            chain.retain(|f| f.id != id);
        }
    }

    pub fn move_fx(&mut self, track: Option<TrackId>, id: FxId, new_index: usize) {
        let Some(chain) = self.fx_chain_mut(track) else { return };
        if let Some(index) = chain.iter().position(|f| f.id == id) {
            let slot = chain.remove(index);
            chain.insert(new_index.min(chain.len()), slot);
        }
    }

    // ---- markers and tempo ---------------------------------------------

    pub fn add_marker(&mut self, position: f64, name: impl Into<String>) -> MarkerId {
        let id = MarkerId(self.alloc_id());
        self.markers.push(Marker { id, position: position.max(0.0), name: name.into() });
        self.markers.sort_by(|a, b| a.position.total_cmp(&b.position));
        id
    }

    pub fn remove_marker(&mut self, id: MarkerId) {
        self.markers.retain(|m| m.id != id);
    }

    pub fn set_tempo(&mut self, bpm: f64) {
        if bpm.is_finite() {
            self.tempo_bpm = bpm.clamp(MIN_TEMPO_BPM, MAX_TEMPO_BPM);
        }
    }
}

pub(crate) fn clamp_fades(clip: &mut Clip) {
    clip.fade_in = clip.fade_in.clamp(0.0, clip.length.max(0.0));
    clip.fade_out = clip.fade_out.clamp(0.0, (clip.length - clip.fade_in).max(0.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Project, TrackId, ClipId) {
        let mut p = Project::default();
        let t = p.add_track("");
        let m = p.add_media("take.wav".into(), 10.0, 2, 48_000);
        let c = p.add_audio_clip(t, m, 2.0).unwrap();
        (p, t, c)
    }

    #[test]
    fn split_produces_two_contiguous_windows_onto_the_same_audio() {
        let (mut p, _, c) = fixture();
        p.set_clip_fades(c, Some(1.0), Some(2.0));
        let right = p.split_clip(c, 5.0).unwrap();
        let (a, b) = (p.clip(c).unwrap(), p.clip(right).unwrap());
        assert_eq!((a.start, a.length, a.offset), (2.0, 3.0, 0.0));
        assert_eq!((b.start, b.length, b.offset), (5.0, 7.0, 3.0));
        assert_eq!((a.fade_in, a.fade_out), (1.0, 0.0), "no fade is added at the cut");
        assert_eq!((b.fade_in, b.fade_out), (0.0, 2.0));
        assert_ne!(a.id, b.id);
    }

    #[test]
    fn split_outside_the_clip_does_nothing() {
        let (mut p, _, c) = fixture();
        let before = p.clone();
        for at in [0.0, 2.0, 12.0, 20.0] {
            assert_eq!(p.split_clip(c, at), None, "split at {at}");
        }
        assert!(p.same_content(&before));
    }

    #[test]
    fn trimming_cannot_leave_the_source() {
        let (mut p, _, c) = fixture();
        p.trim_clip_start(c, 0.0);
        assert_eq!(p.clip(c).unwrap().start, 2.0, "nothing exists before the file starts");
        p.trim_clip_end(c, 100.0);
        assert_eq!(p.clip(c).unwrap().length, 10.0, "nothing exists after the file ends");
        p.trim_clip_start(c, 6.0);
        let clip = p.clip(c).unwrap();
        assert_eq!((clip.start, clip.offset, clip.length), (6.0, 4.0, 6.0));
        p.trim_clip_start(c, 3.0);
        let clip = p.clip(c).unwrap();
        assert_eq!((clip.start, clip.offset, clip.length), (3.0, 1.0, 9.0), "trimmed audio comes back");
    }

    #[test]
    fn trimming_past_the_other_edge_leaves_a_minimal_clip() {
        let (mut p, _, c) = fixture();
        p.trim_clip_start(c, 500.0);
        assert!((p.clip(c).unwrap().length - MIN_CLIP_LENGTH).abs() < 1e-9);
        let (mut p, _, c) = fixture();
        p.trim_clip_end(c, -500.0);
        assert!((p.clip(c).unwrap().length - MIN_CLIP_LENGTH).abs() < 1e-9);
    }

    #[test]
    fn fades_never_overlap() {
        let (mut p, _, c) = fixture();
        p.set_clip_fades(c, Some(7.0), None);
        p.set_clip_fades(c, None, Some(7.0));
        let clip = p.clip(c).unwrap();
        assert_eq!((clip.fade_in, clip.fade_out), (7.0, 3.0));
        p.trim_clip_end(c, 6.0);
        let clip = p.clip(c).unwrap();
        assert!(clip.fade_in + clip.fade_out <= clip.length + 1e-9);
    }

    #[test]
    fn moving_between_tracks_keeps_the_clip() {
        let (mut p, a, c) = fixture();
        let b = p.add_track("Second");
        assert!(p.move_clip(c, b, -4.0));
        assert!(p.track(a).unwrap().clips.is_empty());
        assert_eq!(p.track(b).unwrap().clips[0].start, 0.0);
        assert!(!p.move_clip(c, TrackId(999), 1.0));
        assert_eq!(p.track(b).unwrap().clips.len(), 1);
    }

    #[test]
    fn duplicate_starts_where_the_original_ends() {
        let (mut p, _, c) = fixture();
        let d = p.duplicate_clip(c).unwrap();
        assert_eq!(p.clip(d).unwrap().start, 12.0);
        assert_eq!(p.content_end(), 22.0);
    }

    #[test]
    fn importing_the_same_file_twice_shares_one_media_entry() {
        let (mut p, _, _) = fixture();
        let a = p.add_media("take.wav".into(), 10.0, 2, 48_000);
        assert_eq!(p.media.len(), 1);
        assert_eq!(a, p.media[0].id);
    }

    #[test]
    fn fx_can_be_reordered_on_tracks_and_master() {
        let (mut p, t, _) = fixture();
        for target in [Some(t), None] {
            let a = p.add_fx(target, "a", BTreeMap::new()).unwrap();
            let b = p.add_fx(target, "b", BTreeMap::new()).unwrap();
            p.move_fx(target, b, 0);
            let order: Vec<_> = p.fx_chain(target).unwrap().iter().map(|f| f.id).collect();
            assert_eq!(order, vec![b, a]);
            p.remove_fx(target, a);
            assert_eq!(p.fx_chain(target).unwrap().len(), 1);
        }
        assert!(p.add_fx(Some(TrackId(999)), "a", BTreeMap::new()).is_none());
    }
}
