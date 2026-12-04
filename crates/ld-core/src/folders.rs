//! Folder tracks. A folder is a track marked [`Track::folder`]; the tracks in
//! it are those that play into it ([`Track::output`]), so a folder is a bus
//! that also shows its tracks indented under it. Folders can hold folders.
//!
//! The track list is always kept in folder order: each folder's tracks come
//! straight after it, in the order they were in. Every edit that can change
//! which folder a track is in puts the list back in that order.

use crate::model::*;
use std::collections::HashMap;

impl Project {
    pub fn is_folder(&self, id: TrackId) -> bool {
        self.track(id).is_some_and(|t| t.folder)
    }

    /// The folder a track is in, if any.
    pub fn parent(&self, id: TrackId) -> Option<TrackId> {
        self.track(id)?.output.filter(|&to| self.is_folder(to))
    }

    /// How many folders a track is inside.
    pub fn depth(&self, id: TrackId) -> usize {
        let mut depth = 0;
        let mut at = id;
        while let Some(parent) = self.parent(at) {
            depth += 1;
            at = parent;
            if depth > self.tracks.len() {
                break;
            }
        }
        depth
    }

    /// The tracks directly in a folder, in order. `None` gives the top level.
    pub fn children(&self, folder: Option<TrackId>) -> Vec<TrackId> {
        self.tracks.iter().filter(|t| self.parent(t.id) == folder).map(|t| t.id).collect()
    }

    /// Whether `id` is inside `folder`, directly or through other folders.
    pub fn is_inside(&self, id: TrackId, folder: TrackId) -> bool {
        let mut at = id;
        for _ in 0..self.tracks.len() {
            match self.parent(at) {
                Some(parent) if parent == folder => return true,
                Some(parent) => at = parent,
                None => return false,
            }
        }
        false
    }

    /// Whether a track is hidden because a folder it is in is collapsed.
    pub fn is_hidden(&self, id: TrackId) -> bool {
        let mut at = id;
        for _ in 0..self.tracks.len() {
            match self.parent(at) {
                Some(parent) if self.track(parent).is_some_and(|t| t.collapsed) => return true,
                Some(parent) => at = parent,
                None => return false,
            }
        }
        false
    }

    /// Makes a track a folder, or an ordinary track again. Tracks already
    /// playing into it become its tracks. When it stops being a folder, its
    /// tracks move up into the folder it is in, or the top level, and play
    /// where it plays.
    pub fn set_folder(&mut self, id: TrackId, on: bool) {
        let Some(track) = self.track_mut(id) else { return };
        if track.folder == on {
            return;
        }
        let output = track.output;
        track.folder = on;
        track.collapsed = false;
        if !on {
            for t in &mut self.tracks {
                if t.output == Some(id) {
                    t.output = output;
                }
            }
        }
        self.arrange_folders();
    }

    /// Opens or closes a folder in the track list.
    pub fn set_collapsed(&mut self, id: TrackId, collapsed: bool) {
        if let Some(track) = self.track_mut(id).filter(|t| t.folder) {
            track.collapsed = collapsed;
        }
    }

    /// Puts a track into `folder` (`None` is the top level), just before
    /// `before` if that is given, else after the folder's last track. Its
    /// folders come with it. A track moved to the top level that played into
    /// a bus other than a folder keeps doing so. False, and nothing changes,
    /// if `folder` is not a folder or is the track itself or inside it.
    pub fn place_track(&mut self, id: TrackId, folder: Option<TrackId>, before: Option<TrackId>) -> bool {
        let Some(track) = self.track(id) else { return false };
        let output = match folder {
            Some(f) if !self.is_folder(f) || !self.can_route(id, f) => return false,
            Some(f) => Some(f),
            None if self.parent(id).is_some() => None,
            None => track.output,
        };
        if let Some(t) = self.track_mut(id) {
            t.output = output;
        }
        // The track and everything in it move as one block.
        let block: Vec<TrackId> =
            self.tracks.iter().filter(|t| t.id == id || self.is_inside(t.id, id)).map(|t| t.id).collect();
        let mut moving = Vec::new();
        self.tracks.retain(|t| {
            if block.contains(&t.id) {
                moving.push(t.clone());
                false
            } else {
                true
            }
        });
        let at = match before.filter(|b| !block.contains(b)).and_then(|b| self.track_index(b)) {
            Some(index) => index,
            None => match folder {
                // After the folder's last track, or the folder itself.
                Some(f) => {
                    let last = self.tracks.iter().rposition(|t| t.id == f || self.is_inside(t.id, f));
                    last.map_or(self.tracks.len(), |i| i + 1)
                }
                None => self.tracks.len(),
            },
        };
        for (offset, t) in moving.into_iter().enumerate() {
            self.tracks.insert(at + offset, t);
        }
        self.arrange_folders();
        true
    }

    /// Puts a track in a new folder of its own, where it was. Returns the
    /// folder.
    pub fn new_folder_around(&mut self, id: TrackId) -> Option<TrackId> {
        let index = self.track_index(id)?;
        let folder = TrackId(self.alloc_id());
        let color = TRACK_COLORS[(folder.0 as usize) % TRACK_COLORS.len()];
        // In the same folder as the track, so it lands where the track was.
        let output = self.parent(id);
        let track = Track { id: folder, name: "Folder".into(), color, folder: true, output, ..Track::default() };
        self.tracks.insert(index, track);
        self.place_track(id, Some(folder), None);
        Some(folder)
    }

    /// Moves a track, with what is in it, past the track before or after it
    /// in the same folder.
    pub fn move_among_siblings(&mut self, id: TrackId, later: bool) {
        let siblings = self.children(self.parent(id));
        let Some(place) = siblings.iter().position(|&t| t == id) else { return };
        let folder = self.parent(id);
        if later {
            if siblings.get(place + 1).is_some() {
                let after_next = siblings.get(place + 2).copied();
                self.place_track(id, folder, after_next);
            }
        } else if let Some(&previous) = place.checked_sub(1).and_then(|p| siblings.get(p)) {
            self.place_track(id, folder, Some(previous));
        }
    }

    /// Puts the track list in folder order: each folder followed by its
    /// tracks, otherwise keeping the order the tracks are in.
    pub(crate) fn arrange_folders(&mut self) {
        if !self.tracks.iter().any(|t| t.folder) {
            return;
        }
        let parents: HashMap<TrackId, Option<TrackId>> = self.tracks.iter().map(|t| (t.id, self.parent(t.id))).collect();
        let mut order: Vec<usize> = Vec::with_capacity(self.tracks.len());
        let mut placed = vec![false; self.tracks.len()];
        fn visit(project: &Project, parents: &HashMap<TrackId, Option<TrackId>>, folder: Option<TrackId>, order: &mut Vec<usize>, placed: &mut [bool]) {
            for (i, t) in project.tracks.iter().enumerate() {
                if !placed[i] && parents.get(&t.id).copied().flatten() == folder {
                    placed[i] = true;
                    order.push(i);
                    visit(project, parents, Some(t.id), order, placed);
                }
            }
        }
        visit(self, &parents, None, &mut order, &mut placed);
        // Routing never makes a loop, but anything left over keeps its place.
        order.extend((0..self.tracks.len()).filter(|&i| !placed[i]));
        let mut old: Vec<Option<Track>> = std::mem::take(&mut self.tracks).into_iter().map(Some).collect();
        self.tracks = order.into_iter().filter_map(|i| old[i].take()).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(p: &Project) -> Vec<String> {
        p.tracks.iter().map(|t| format!("{}{}", "  ".repeat(p.depth(t.id)), t.name)).collect()
    }

    /// Drums (folder) with Kick and Snare, then Bass.
    fn band() -> (Project, [TrackId; 4]) {
        let mut p = Project::default();
        let kick = p.add_track("Kick");
        let snare = p.add_track("Snare");
        let bass = p.add_track("Bass");
        let drums = p.new_folder_around(kick).unwrap();
        p.track_mut(drums).unwrap().name = "Drums".into();
        assert!(p.place_track(snare, Some(drums), None));
        (p, [drums, kick, snare, bass])
    }

    #[test]
    fn tracks_in_a_folder_play_into_it_and_are_listed_under_it() {
        let (p, [drums, kick, snare, bass]) = band();
        assert_eq!(names(&p), ["Drums", "  Kick", "  Snare", "Bass"]);
        assert_eq!(p.track(kick).unwrap().output, Some(drums));
        assert_eq!(p.track(snare).unwrap().output, Some(drums));
        assert_eq!(p.parent(bass), None);
        assert_eq!(p.children(Some(drums)), [kick, snare]);
    }

    #[test]
    fn folders_nest_and_cannot_go_inside_themselves() {
        let (mut p, [drums, kick, snare, _]) = band();
        let toms = p.new_folder_around(snare).unwrap();
        p.track_mut(toms).unwrap().name = "Toms".into();
        assert_eq!(names(&p), ["Drums", "  Kick", "  Toms", "    Snare", "Bass"]);
        assert!(p.is_inside(snare, drums));
        assert!(!p.place_track(drums, Some(toms), None), "a folder cannot go inside itself");
        assert!(!p.place_track(drums, Some(kick), None), "only into a folder");

        // Moving a folder takes what is in it along.
        assert!(p.place_track(toms, None, None));
        assert_eq!(names(&p), ["Drums", "  Kick", "Bass", "Toms", "  Snare"]);
    }

    #[test]
    fn leaving_a_folder_plays_into_the_master_and_a_bus_is_kept() {
        let (mut p, [drums, kick, _, bass]) = band();
        assert!(p.place_track(kick, None, Some(bass)));
        assert_eq!(names(&p), ["Drums", "  Snare", "Kick", "Bass"]);
        assert_eq!(p.track(kick).unwrap().output, None);

        let bus = p.add_track("Reverb bus");
        assert!(p.set_track_output(bass, Some(bus)));
        assert!(p.place_track(bass, None, Some(drums)));
        assert_eq!(p.track(bass).unwrap().output, Some(bus), "reordering keeps a plain bus");
        assert_eq!(names(&p)[0], "Bass");
    }

    #[test]
    fn routing_into_a_folder_from_the_mixer_moves_the_track_into_it() {
        let (mut p, [drums, _, _, bass]) = band();
        assert!(p.set_track_output(bass, Some(drums)));
        assert_eq!(names(&p), ["Drums", "  Kick", "  Snare", "  Bass"]);
        assert!(p.set_track_output(bass, None));
        assert_eq!(names(&p), ["Drums", "  Kick", "  Snare", "Bass"]);
    }

    #[test]
    fn a_folder_that_stops_being_one_hands_its_tracks_up() {
        let (mut p, [drums, kick, snare, bass]) = band();
        let outer = p.new_folder_around(drums).unwrap();
        p.set_folder(drums, false);
        assert_eq!(p.parent(kick), Some(outer));
        assert_eq!(p.parent(snare), Some(outer));
        assert_eq!(p.track(drums).unwrap().output, Some(outer));
        // A bus made a folder gathers the tracks playing into it.
        p.set_folder(outer, false);
        p.set_track_output(kick, Some(bass));
        p.set_folder(bass, true);
        assert_eq!(p.children(Some(bass)), [kick]);
        assert_eq!(p.tracks.last().unwrap().id, kick);
    }

    #[test]
    fn collapsing_hides_what_is_inside_and_moving_keeps_to_one_folder() {
        let (mut p, [drums, kick, snare, bass]) = band();
        p.set_collapsed(drums, true);
        assert!(p.is_hidden(kick) && p.is_hidden(snare));
        assert!(!p.is_hidden(drums) && !p.is_hidden(bass));
        p.set_collapsed(kick, true);
        assert!(!p.track(kick).unwrap().collapsed, "only a folder collapses");

        p.move_among_siblings(snare, false);
        assert_eq!(p.children(Some(drums)), [snare, kick]);
        p.move_among_siblings(snare, false);
        assert_eq!(p.children(Some(drums)), [snare, kick], "it stays in its folder");
        p.move_among_siblings(drums, true);
        assert_eq!(names(&p), ["Bass", "Drums", "  Snare", "  Kick"]);
    }

    #[test]
    fn deleting_a_folder_keeps_its_tracks() {
        let (mut p, [drums, kick, snare, _]) = band();
        p.remove_track(drums);
        assert_eq!(names(&p), ["Kick", "Snare", "Bass"]);
        assert_eq!(p.track(kick).unwrap().output, None);
        assert_eq!(p.track(snare).unwrap().output, None);
    }
}
