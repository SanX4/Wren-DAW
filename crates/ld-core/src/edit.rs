//! Editing operations. Every operation keeps the project valid: clips stay on
//! the timeline, inside their source, and fades never exceed the clip.

use crate::model::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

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
            && self.tempo_changes == other.tempo_changes
            && self.time_signature == other.time_signature
            && self.signature_changes == other.signature_changes
            && self.media == other.media
            && self.tracks == other.tracks
            && self.master == other.master
            && self.loop_region == other.loop_region
            && self.loop_enabled == other.loop_enabled
            && self.markers == other.markers
            && self.song == other.song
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
        self.arrange_folders();
        id
    }

    /// A new track at the end that records from `input` through a copy of
    /// `fx`, ready to record: armed, with its input monitored. The copies get
    /// ids of their own; an instrument or a sidechain is not kept.
    pub fn add_recording_track(&mut self, name: &str, input: InputRouting, fx: &[FxSlot]) -> TrackId {
        let id = self.add_track(name);
        self.set_recording_setup(id, input, fx);
        id
    }

    /// Gives `track` the input and a copy of the effects, armed with its input
    /// monitored. Effects it had are replaced.
    pub fn set_recording_setup(&mut self, track: TrackId, input: InputRouting, fx: &[FxSlot]) {
        let chain: Vec<FxSlot> = fx
            .iter()
            .filter(|slot| !slot.instrument)
            .map(|slot| FxSlot { id: FxId(self.alloc_id()), sidechain: None, ..slot.clone() })
            .collect();
        if let Some(track) = self.track_mut(track) {
            track.input = input;
            track.fx = chain;
            track.armed = true;
            track.monitor = true;
        }
    }

    /// Removes a track. Tracks that played into it play into the master
    /// instead, and sends and sidechains from or to it go.
    pub fn remove_track(&mut self, id: TrackId) -> Option<Track> {
        let index = self.track_index(id)?;
        let removed = self.tracks.remove(index);
        for track in &mut self.tracks {
            if track.output == Some(id) {
                track.output = None;
            }
            track.sends.retain(|s| s.target != id);
        }
        for slot in self.fx_slots_mut() {
            if slot.sidechain == Some(id) {
                slot.sidechain = None;
            }
        }
        self.drop_stale_automation();
        self.arrange_folders();
        Some(removed)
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
        self.media.push(Media { id, mix_down: false, path, name, duration, channels, sample_rate, fingerprint: None });
        id
    }

    pub fn media(&self, id: MediaId) -> Option<&Media> {
        self.media.iter().find(|m| m.id == id)
    }

    /// Plays `to` wherever `from` was played.
    pub fn relocate_media(&mut self, from: &Path, to: &Path) {
        // Entries for one file must agree on how its channels are mixed.
        let mixed = self.media.iter().find(|m| m.path == to).map(|m| m.mix_down);
        for media in self.media.iter_mut().filter(|m| m.path == from) {
            media.path = to.to_path_buf();
            media.mix_down = mixed.unwrap_or(media.mix_down);
        }
    }

    /// Length of the source behind a clip. `None` means unbounded or unknown.
    pub fn source_duration(&self, source: ClipSource) -> Option<f64> {
        match source {
            ClipSource::Audio { media } => self.media(media).map(|m| m.duration),
            ClipSource::Midi => None,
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
            speed: 1.0,
            pitch: 0.0,
            part: None,
            notes: Vec::new(),
            controls: Vec::new(),
            plays_held_notes: false,
            fades_notes: false,
            stretch_markers: Vec::new(),
            follows_tempo: false,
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

    /// After the items in `moved` were dragged or pasted, fades those that now
    /// lie over the end or the start of another into each other, and takes away
    /// the crossfades of those that have parted. `before` is the project as it
    /// was. A fade as long as the overlap counts as a crossfade; any other was
    /// made by hand and stays, as do the fades of two items that lie over each
    /// other as they did before.
    pub fn crossfade_overlaps(&mut self, before: &Project, moved: &[ClipId]) {
        let (was, now) = (overlaps(before, moved), overlaps(self, moved));
        let among = |pairs: &[(ClipId, ClipId, f64)], (first, second, length): (ClipId, ClipId, f64)| {
            pairs.iter().any(|&(a, b, over)| (a, b) == (first, second) && (over - length).abs() < SAME_TIME)
        };
        for &(first, second, length) in was.iter().filter(|&&pair| !among(&now, pair)) {
            let made = |id: ClipId, pick: fn(&Clip) -> f64| before.clip(id).is_some_and(|c| (pick(c) - length).abs() < SAME_TIME);
            if !made(first, |c| c.fade_out) || !made(second, |c| c.fade_in) {
                continue;
            }
            if self.clip(first).is_some_and(|c| (c.fade_out - length).abs() < SAME_TIME) {
                self.set_clip_fades(first, None, Some(0.0));
            }
            if self.clip(second).is_some_and(|c| (c.fade_in - length).abs() < SAME_TIME) {
                self.set_clip_fades(second, Some(0.0), None);
            }
        }
        for &(first, second, length) in now.iter().filter(|&&pair| !among(&was, pair)) {
            self.set_clip_fades(first, None, Some(length));
            self.set_clip_fades(second, Some(length), None);
        }
    }

    /// Drags the left edge. The audio stays where it is on the timeline.
    pub fn trim_clip_start(&mut self, id: ClipId, new_start: f64) -> bool {
        let Some(clip) = self.clip_mut(id) else { return false };
        let end = clip.end();
        let earliest = clip.timeline_time(0.0).max(0.0);
        let latest = (end - MIN_CLIP_LENGTH).max(earliest);
        let new_start = new_start.clamp(earliest, latest);
        clip.offset = clip.source_time(new_start).max(0.0);
        clip.start = new_start;
        clip.length = end - new_start;
        clip.fit_part();
        clamp_fades(clip);
        true
    }

    /// Drags the right edge, never past the end of the source.
    pub fn trim_clip_end(&mut self, id: ClipId, new_end: f64) -> bool {
        let Some(source) = self.clip(id).map(|c| c.source) else { return false };
        let duration = self.source_duration(source);
        let Some(clip) = self.clip_mut(id) else { return false };
        let longest = duration.map_or(f64::MAX, |d| {
            let left = if clip.stretch_markers.is_empty() { (d - clip.offset) / clip.speed } else { clip.timeline_time(d) - clip.start };
            left.max(MIN_CLIP_LENGTH)
        });
        clip.length = (new_end - clip.start).clamp(MIN_CLIP_LENGTH, longest);
        clip.fit_part();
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
        right.offset = original.source_time(at);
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

    /// Plays a clip faster or slower, keeping its start and the part of the
    /// file it plays, so it gets shorter or longer. Its fades keep their share
    /// of it. Speeds are kept to four decimals. A MIDI item's notes play as
    /// much faster or slower.
    pub fn set_clip_speed(&mut self, id: ClipId, speed: f64) -> bool {
        let Some(clip) = self.clip_mut(id) else { return false };
        if !speed.is_finite() {
            return false;
        }
        let speed = ((speed * 10_000.0).round() / 10_000.0).clamp(MIN_CLIP_SPEED, MAX_CLIP_SPEED);
        let scale = clip.speed / speed;
        clip.length = (clip.length * scale).max(MIN_CLIP_LENGTH);
        clip.fade_in *= scale;
        clip.fade_out *= scale;
        clip.speed = speed;
        clamp_fades(clip);
        true
    }

    /// Drags the right edge to stretch the clip: the same audio plays faster
    /// or slower to fill the new length.
    pub fn stretch_clip_end(&mut self, id: ClipId, new_end: f64) -> bool {
        let Some(clip) = self.clip(id) else { return false };
        let length = (new_end - clip.start).max(MIN_CLIP_LENGTH);
        let speed = clip.speed * clip.length / length;
        self.set_clip_speed(id, speed)
    }

    /// Moves a clip's pitch by semitones, kept to hundredths.
    pub fn set_clip_pitch(&mut self, id: ClipId, semitones: f64) -> bool {
        let Some(clip) = self.clip_mut(id).filter(|c| !c.is_midi()) else { return false };
        if !semitones.is_finite() {
            return false;
        }
        clip.pitch = ((semitones * 100.0).round() / 100.0).clamp(-MAX_CLIP_PITCH, MAX_CLIP_PITCH);
        true
    }

    /// Whether any clip plays stretched or pitch-shifted audio.
    pub fn has_stretched_clips(&self) -> bool {
        self.tracks.iter().flat_map(|t| &t.clips).any(Clip::is_stretched)
    }

    pub fn set_clip_fades(&mut self, id: ClipId, fade_in: Option<f64>, fade_out: Option<f64>) {
        let Some(clip) = self.clip_mut(id) else { return };
        // A MIDI item given fades now plays them, and none it kept unheard.
        if clip.is_midi() && !clip.fades_notes {
            (clip.fade_in, clip.fade_out, clip.fades_notes) = (0.0, 0.0, true);
        }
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
        let slot = FxSlot { id, kind: kind.to_string(), bypass: false, params, state: None, name: None, sidechain: None, key: Default::default(), instrument: false, sample: None, zones: Vec::new() };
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
        self.drop_stale_automation();
    }

    pub fn move_fx(&mut self, track: Option<TrackId>, id: FxId, new_index: usize) {
        let Some(chain) = self.fx_chain_mut(track) else { return };
        if let Some(index) = chain.iter().position(|f| f.id == id) {
            let slot = chain.remove(index);
            // The instrument stays first.
            let first = usize::from(chain.first().is_some_and(|f| f.instrument) && !slot.instrument);
            let new_index = if slot.instrument { 0 } else { new_index.max(first) };
            chain.insert(new_index.min(chain.len()), slot);
        }
    }

    // ---- routing --------------------------------------------------------

    /// The tracks `id` plays into directly: its output, the targets of its
    /// sends, and tracks with an effect it drives. The master is not counted.
    pub fn feeds(&self, id: TrackId) -> Vec<TrackId> {
        let Some(track) = self.track(id) else { return Vec::new() };
        let mut fed: Vec<TrackId> = track.output.into_iter().chain(track.sends.iter().map(|s| s.target)).collect();
        fed.extend(
            self.tracks
                .iter()
                .filter(|t| t.fx.iter().any(|f| f.sidechain == Some(id)))
                .map(|t| t.id),
        );
        fed
    }

    /// Whether sound from `from` reaches `to`, directly or through other tracks.
    pub fn reaches(&self, from: TrackId, to: TrackId) -> bool {
        let mut seen = HashSet::new();
        let mut waiting = vec![from];
        while let Some(t) = waiting.pop() {
            for next in self.feeds(t) {
                if next == to {
                    return true;
                }
                if seen.insert(next) {
                    waiting.push(next);
                }
            }
        }
        false
    }

    /// Whether `from` may play into `to`. Routing that would make a loop is
    /// refused.
    pub fn can_route(&self, from: TrackId, to: TrackId) -> bool {
        from != to && self.track(from).is_some() && self.track(to).is_some() && !self.reaches(to, from)
    }

    /// The tracks a track plays through on its way to the master, nearest first.
    fn plays_through(&self, id: TrackId) -> Vec<TrackId> {
        let mut through = Vec::new();
        let mut at = id;
        while let Some(next) = self.track(at).and_then(|t| t.output).filter(|n| !through.contains(n)) {
            through.push(next);
            at = next;
        }
        through
    }

    /// The tracks whose volume changes when the fader of `held` is moved with
    /// `chosen` selected, and their volumes now. A track that plays into
    /// another of them is left out, as it gets the change there: a folder and
    /// what is in it would otherwise change twice.
    pub fn volume_group(&self, held: TrackId, chosen: &BTreeSet<TrackId>) -> Vec<(TrackId, f32)> {
        let above = self.plays_through(held);
        let wanted = |id: TrackId| id == held || (chosen.contains(&id) && !above.contains(&id));
        self.tracks
            .iter()
            .filter(|t| wanted(t.id) && !self.plays_through(t.id).into_iter().any(wanted))
            .map(|t| (t.id, t.volume_db))
            .collect()
    }

    /// Moves the fader of `held` to `to` dB and the other tracks of `from` by
    /// the same number of dB, so the balance between them stays. `from` holds
    /// the volumes when the fader was taken hold of, from [`Project::volume_group`],
    /// so a fader pulled down and up again in one go brings the balance back.
    ///
    /// They all stop when the loudest reaches the top. With the held one at
    /// the bottom all are silent. A track that was silent stays so, unless the
    /// held one was silent too.
    pub fn move_volumes(&mut self, held: TrackId, to: f32, from: &[(TrackId, f32)]) {
        let silent = |db: f32| db <= MIN_VOLUME_DB;
        let Some(&(_, start)) = from.iter().find(|(id, _)| *id == held) else { return };
        let loudest = from.iter().map(|f| f.1).filter(|&db| !silent(db)).fold(MIN_VOLUME_DB, f32::max);
        for &(id, was) in from {
            let now = match (silent(to), silent(start), silent(was)) {
                (true, ..) => MIN_VOLUME_DB,
                // From silence there is no balance to keep.
                (false, true, true) => to,
                (false, true, false) | (false, false, true) => was,
                (false, false, false) => was + (to - start).min(MAX_VOLUME_DB - loudest),
            };
            if let Some(track) = self.track_mut(id) {
                track.volume_db = now.clamp(MIN_VOLUME_DB, MAX_VOLUME_DB);
            }
        }
    }

    /// Plays a track into another track, or into the master with `None`.
    /// False, and nothing changes, if that would make a loop.
    pub fn set_track_output(&mut self, id: TrackId, output: Option<TrackId>) -> bool {
        if output.is_some_and(|to| !self.can_route(id, to)) {
            return false;
        }
        match self.track_mut(id) {
            Some(track) => {
                track.output = output;
                // Into or out of a folder: the list follows.
                self.arrange_folders();
                true
            }
            None => false,
        }
    }

    /// Adds a post-fader send at 0 dB. False if there already is one to that
    /// track, or it would make a loop.
    pub fn add_send(&mut self, from: TrackId, to: TrackId) -> bool {
        if !self.can_route(from, to) || self.send(from, to).is_some() {
            return false;
        }
        let Some(track) = self.track_mut(from) else { return false };
        track.sends.push(TrackSend { target: to, volume_db: 0.0, pre_fader: false, pan: 0.0 });
        true
    }

    pub fn remove_send(&mut self, from: TrackId, to: TrackId) {
        if let Some(track) = self.track_mut(from) {
            track.sends.retain(|s| s.target != to);
        }
        self.drop_stale_automation();
    }

    pub fn send(&self, from: TrackId, to: TrackId) -> Option<&TrackSend> {
        self.track(from)?.sends.iter().find(|s| s.target == to)
    }

    pub fn send_mut(&mut self, from: TrackId, to: TrackId) -> Option<&mut TrackSend> {
        self.track_mut(from)?.sends.iter_mut().find(|s| s.target == to)
    }

    /// The chain an effect is in: `Some(None)` for the master bus.
    pub fn fx_owner(&self, id: FxId) -> Option<Option<TrackId>> {
        if self.master.fx.iter().any(|f| f.id == id) {
            return Some(None);
        }
        self.tracks.iter().find(|t| t.fx.iter().any(|f| f.id == id)).map(|t| Some(t.id))
    }

    /// Drives an effect from another track's sound, or from nothing with
    /// `None`. False, and nothing changes, if that would make a loop.
    pub fn set_fx_sidechain(&mut self, id: FxId, source: Option<TrackId>) -> bool {
        let Some(owner) = self.fx_owner(id) else { return false };
        if let Some(source) = source {
            let allowed = match owner {
                Some(owner) => self.can_route(source, owner),
                None => self.track(source).is_some(),
            };
            if !allowed {
                return false;
            }
        }
        match self.fx_slot_mut(id) {
            Some(slot) => {
                // A key chosen now is lined up with the audio it drives.
                if source.is_some() && source != slot.sidechain {
                    slot.key.lined_up = true;
                }
                slot.sidechain = source;
                true
            }
            None => false,
        }
    }

    /// Whether anything is routed other than every track straight into the
    /// master.
    pub fn has_routing(&self) -> bool {
        self.tracks.iter().any(|t| t.output.is_some() || !t.sends.is_empty())
            || self.fx_slots().any(|f| f.sidechain.is_some())
    }

    /// Whether some effect takes its key from this track.
    pub fn drives_effect(&self, id: TrackId) -> bool {
        self.fx_slots().any(|f| f.sidechain == Some(id))
    }

    /// The tracks that can be heard. A muted track cannot. While anything is
    /// soloed, a track can only be heard if it is soloed, plays into a soloed
    /// track, or a soloed track plays into it (through outputs and sends).
    ///
    /// This goes by the buttons; [`Project::audible_at`] by the lanes as well.
    pub fn audible_tracks(&self) -> HashSet<TrackId> {
        self.audible(|t| t.mute, |t| t.solo)
    }

    pub(crate) fn audible(&self, muted: impl Fn(&Track) -> bool, solo: impl Fn(&Track) -> bool) -> HashSet<TrackId> {
        let unmuted = self.tracks.iter().filter(|t| !muted(t)).map(|t| t.id);
        if !self.tracks.iter().any(&solo) {
            return unmuted.collect();
        }
        let carries = |t: &Track| -> Vec<TrackId> { t.output.into_iter().chain(t.sends.iter().map(|s| s.target)).collect() };
        let spread = |start: Vec<TrackId>, next: &dyn Fn(TrackId) -> Vec<TrackId>| {
            let mut found: HashSet<TrackId> = start.iter().copied().collect();
            let mut waiting = start;
            while let Some(t) = waiting.pop() {
                for n in next(t) {
                    if found.insert(n) {
                        waiting.push(n);
                    }
                }
            }
            found
        };
        let soloed: Vec<TrackId> = self.tracks.iter().filter(|t| solo(t)).map(|t| t.id).collect();
        let downstream = spread(soloed.clone(), &|id| self.track(id).map(carries).unwrap_or_default());
        let upstream = spread(soloed, &|id| {
            self.tracks.iter().filter(|t| carries(t).contains(&id)).map(|t| t.id).collect()
        });
        unmuted.filter(|id| downstream.contains(id) || upstream.contains(id)).collect()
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
            let old = self.tempo_map();
            self.tempo_bpm = bpm.clamp(MIN_TEMPO_BPM, MAX_TEMPO_BPM);
            self.follow_tempo(&old);
        }
    }
}

pub(crate) fn clamp_fades(clip: &mut Clip) {
    clip.fade_in = clip.fade_in.clamp(0.0, clip.length.max(0.0));
    clip.fade_out = clip.fade_out.clamp(0.0, (clip.length - clip.fade_in).max(0.0));
}

/// Times closer than this, in seconds, are the same.
const SAME_TIME: f64 = 1e-6;

/// Pairs of audio items on one track, at least one of them in `moved`, where the
/// second starts inside the first and ends after it: the first, the second and
/// how long they lie over each other.
fn overlaps(project: &Project, moved: &[ClipId]) -> Vec<(ClipId, ClipId, f64)> {
    let mut pairs = Vec::new();
    for track in &project.tracks {
        let audio = || track.clips.iter().filter(|c| !c.is_midi());
        for first in audio() {
            for second in audio() {
                let over = first.end() - second.start;
                if (moved.contains(&first.id) || moved.contains(&second.id))
                    && first.start + SAME_TIME < second.start
                    && over > SAME_TIME
                    && second.end() > first.end() + SAME_TIME
                {
                    pairs.push((first.id, second.id, over));
                }
            }
        }
    }
    pairs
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
    fn volumes_moved_together_keep_their_balance() {
        let mut p = Project::default();
        let ids: Vec<TrackId> = [0.0, -6.0, -20.0, MIN_VOLUME_DB].into_iter().map(|db| {
            let id = p.add_track("");
            p.track_mut(id).unwrap().volume_db = db;
            id
        }).collect();
        let from = p.volume_group(ids[1], &ids.iter().copied().collect());
        let volumes = |p: &Project| p.tracks.iter().map(|t| t.volume_db).collect::<Vec<_>>();
        p.move_volumes(ids[1], -10.0, &from);
        assert_eq!(volumes(&p), [-4.0, -10.0, -24.0, MIN_VOLUME_DB], "a silent track stays silent");
        p.move_volumes(ids[1], MAX_VOLUME_DB, &from);
        assert_eq!(volumes(&p), [12.0, 6.0, -8.0, MIN_VOLUME_DB], "all stop when the loudest is at the top");
        p.move_volumes(ids[1], -80.0, &from);
        assert_eq!(volumes(&p)[2], MIN_VOLUME_DB);
        p.move_volumes(ids[1], MIN_VOLUME_DB, &from);
        assert_eq!(volumes(&p), [MIN_VOLUME_DB; 4]);
        p.move_volumes(ids[1], -6.0, &from);
        assert_eq!(volumes(&p), [0.0, -6.0, -20.0, MIN_VOLUME_DB], "back up in one go brings the balance back");

        // From silence, only what is silent comes up.
        let from = p.volume_group(ids[3], &ids.iter().copied().collect());
        p.move_volumes(ids[3], -12.0, &from);
        assert_eq!(volumes(&p), [0.0, -6.0, -20.0, -12.0]);
    }

    #[test]
    fn a_folder_and_what_is_in_it_do_not_change_twice() {
        let mut p = Project::default();
        let (bus, a, b, other) = (p.add_track("bus"), p.add_track("a"), p.add_track("b"), p.add_track("other"));
        assert!(p.set_track_output(a, Some(bus)) && p.set_track_output(b, Some(bus)));
        let all = [bus, a, b, other].into();
        let group = |held| p.volume_group(held, &all).into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        assert_eq!(group(bus), [bus, other]);
        assert_eq!(group(other), [bus, other], "the two in it change through it");
        assert_eq!(group(a), [a, b, other], "with one of them held, they move and the folder does not");
        assert_eq!(p.volume_group(a, &BTreeSet::new()).len(), 1);
    }

    /// Two items of 10 s each on one track, the second starting at `second`
    /// after a move from well past the first.
    fn moved_together(second: f64) -> (Project, Project, ClipId, ClipId) {
        let (mut p, t, a) = fixture();
        let media = p.add_media("other.wav".into(), 10.0, 2, 48_000);
        let b = p.add_audio_clip(t, media, 30.0).unwrap();
        let before = p.clone();
        p.move_clip(b, t, second);
        (before, p, a, b)
    }

    fn fades(p: &Project, id: ClipId) -> (f64, f64) {
        let c = p.clip(id).unwrap();
        (c.fade_in, c.fade_out)
    }

    #[test]
    fn an_item_moved_over_the_end_of_another_crossfades_with_it() {
        let (before, mut p, a, b) = moved_together(9.0);
        p.crossfade_overlaps(&before, &[b]);
        assert_eq!((fades(&p, a), fades(&p, b)), ((0.0, 3.0), (3.0, 0.0)));
    }

    #[test]
    fn an_item_moved_over_the_start_of_another_crossfades_with_it() {
        let (before, mut p, a, b) = moved_together(0.0);
        p.crossfade_overlaps(&before, &[b]);
        assert_eq!((fades(&p, b), fades(&p, a)), ((0.0, 8.0), (8.0, 0.0)));
    }

    #[test]
    fn a_crossfade_goes_when_the_items_part() {
        let (before, mut p, a, b) = moved_together(9.0);
        p.crossfade_overlaps(&before, &[b]);
        let crossed = p.clone();
        let t = p.tracks[0].id;
        p.move_clip(b, t, 20.0);
        p.crossfade_overlaps(&crossed, &[b]);
        assert_eq!((fades(&p, a), fades(&p, b)), ((0.0, 0.0), (0.0, 0.0)));
    }

    #[test]
    fn a_fade_made_by_hand_stays_when_the_items_part() {
        let (_, mut p, a, b) = moved_together(9.0);
        p.set_clip_fades(a, None, Some(1.0));
        let overlapping = p.clone();
        let t = p.tracks[0].id;
        p.move_clip(b, t, 20.0);
        p.crossfade_overlaps(&overlapping, &[b]);
        assert_eq!(fades(&p, a), (0.0, 1.0));
    }

    #[test]
    fn items_that_lie_over_each_other_as_before_keep_their_fades() {
        let (_, mut p, a, b) = moved_together(9.0);
        p.set_clip_fades(a, None, Some(1.0));
        let overlapping = p.clone();
        // Picked up and put back, and then both moved together.
        p.crossfade_overlaps(&overlapping, &[b]);
        assert_eq!((fades(&p, a), fades(&p, b)), ((0.0, 1.0), (0.0, 0.0)));
        let t = p.tracks[0].id;
        p.move_clip(a, t, 12.0);
        p.move_clip(b, t, 19.0);
        p.crossfade_overlaps(&overlapping, &[a, b]);
        assert_eq!((fades(&p, a), fades(&p, b)), ((0.0, 1.0), (0.0, 0.0)));
    }

    #[test]
    fn an_item_wholly_inside_another_is_not_faded() {
        let (mut p, t, a) = fixture();
        let media = p.add_media("short.wav".into(), 2.0, 2, 48_000);
        let b = p.add_audio_clip(t, media, 30.0).unwrap();
        let before = p.clone();
        p.move_clip(b, t, 5.0);
        p.crossfade_overlaps(&before, &[b]);
        assert_eq!((fades(&p, a), fades(&p, b)), ((0.0, 0.0), (0.0, 0.0)));
    }

    #[test]
    fn items_of_notes_are_not_faded() {
        let mut p = Project::default();
        let t = p.add_track("");
        let a = p.add_midi_clip(t, 0.0).unwrap();
        let b = p.add_midi_clip(t, 30.0).unwrap();
        let before = p.clone();
        p.move_clip(b, t, 1.0);
        p.crossfade_overlaps(&before, &[b]);
        assert_eq!((fades(&p, a), fades(&p, b)), ((0.0, 0.0), (0.0, 0.0)));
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
    fn stretching_keeps_the_audio_and_changes_the_length() {
        let (mut p, _, c) = fixture();
        p.set_clip_fades(c, Some(1.0), Some(2.0));
        assert!(p.stretch_clip_end(c, 22.0), "twice as long");
        let clip = p.clip(c).unwrap();
        assert_eq!((clip.start, clip.length, clip.speed, clip.offset), (2.0, 20.0, 0.5, 0.0));
        assert_eq!((clip.fade_in, clip.fade_out), (2.0, 4.0), "fades keep their share");
        assert!(p.has_stretched_clips());

        // Trimming and splitting count in the file's own time.
        p.trim_clip_start(c, 6.0);
        let clip = p.clip(c).unwrap();
        assert_eq!((clip.offset, clip.length), (2.0, 16.0));
        p.trim_clip_end(c, 100.0);
        assert_eq!(p.clip(c).unwrap().end(), 22.0, "the end of the file is twice as far away");
        let right = p.split_clip(c, 10.0).unwrap();
        let right = p.clip(right).unwrap();
        assert_eq!((right.offset, right.speed), (4.0, 0.5));
        p.trim_clip_start(c, 0.0);
        assert_eq!(p.clip(c).unwrap().start, 2.0, "nothing before the file starts");

        assert!(p.set_clip_speed(c, 100.0));
        assert_eq!(p.clip(c).unwrap().speed, MAX_CLIP_SPEED);
        assert!(p.set_clip_speed(c, 1.0));
        assert!(!p.set_clip_speed(c, f64::NAN));
    }

    #[test]
    fn pitch_is_kept_within_two_octaves() {
        let (mut p, _, c) = fixture();
        p.set_clip_pitch(c, 3.456);
        assert_eq!(p.clip(c).unwrap().pitch, 3.46);
        assert_eq!(p.clip(c).unwrap().length, 10.0, "the length stays");
        p.set_clip_pitch(c, -40.0);
        assert_eq!(p.clip(c).unwrap().pitch, -MAX_CLIP_PITCH);
        assert!(p.has_stretched_clips());
        p.set_clip_pitch(c, 0.0);
        assert!(!p.has_stretched_clips());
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

    #[test]
    fn routing_that_would_make_a_loop_is_refused() {
        let mut p = Project::default();
        let (a, b, c) = (p.add_track("A"), p.add_track("B"), p.add_track("C"));
        assert!(p.set_track_output(a, Some(b)));
        assert!(p.add_send(b, c));
        assert!(!p.set_track_output(c, Some(a)), "C to A to B to C");
        assert!(!p.add_send(c, a));
        assert!(!p.set_track_output(a, Some(a)), "into itself");
        assert!(!p.add_send(b, c), "a second send to the same track");
        let fx = p.add_fx(Some(a), "compressor", BTreeMap::new()).unwrap();
        assert!(!p.set_fx_sidechain(fx, Some(c)), "a key from downstream is a loop too");
        assert!(!p.set_fx_sidechain(fx, Some(a)));
        let d = p.add_track("D");
        assert!(p.set_fx_sidechain(fx, Some(d)));
        assert!(!p.set_track_output(a, Some(d)), "D drives an effect on A");
        let master_fx = p.add_fx(None, "compressor", BTreeMap::new()).unwrap();
        assert!(p.set_fx_sidechain(master_fx, Some(c)));
        assert!(p.reaches(a, c) && p.reaches(d, c) && !p.reaches(c, a));
        assert!(p.has_routing());
    }

    #[test]
    fn removing_a_track_removes_routing_to_it() {
        let mut p = Project::default();
        let (a, bus) = (p.add_track("A"), p.add_track("Bus"));
        let other = p.add_track("Other");
        p.set_track_output(a, Some(bus));
        p.add_send(other, bus);
        let fx = p.add_fx(Some(a), "compressor", BTreeMap::new()).unwrap();
        p.set_fx_sidechain(fx, Some(bus));
        p.remove_track(bus);
        assert_eq!(p.track(a).unwrap().output, None);
        assert!(p.track(other).unwrap().sends.is_empty());
        assert_eq!(p.fx_slot(fx).unwrap().sidechain, None);
        assert!(!p.has_routing());
    }

    #[test]
    fn solo_lets_the_tracks_on_a_soloed_tracks_way_be_heard() {
        let mut p = Project::default();
        let (guitar, bus, reverb, drums) = (p.add_track("G"), p.add_track("Bus"), p.add_track("Rev"), p.add_track("D"));
        p.set_track_output(guitar, Some(bus));
        p.add_send(bus, reverb);
        assert_eq!(p.audible_tracks().len(), 4);
        p.track_mut(guitar).unwrap().solo = true;
        let heard = p.audible_tracks();
        assert!(heard.contains(&guitar) && heard.contains(&bus) && heard.contains(&reverb));
        assert!(!heard.contains(&drums));
        p.track_mut(guitar).unwrap().solo = false;
        p.track_mut(bus).unwrap().solo = true;
        let heard = p.audible_tracks();
        assert!(heard.contains(&guitar), "what plays into a soloed bus is heard");
        assert!(!heard.contains(&drums));
        p.track_mut(guitar).unwrap().mute = true;
        assert!(!p.audible_tracks().contains(&guitar));
    }
}
