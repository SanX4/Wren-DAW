//! Edits made to several selected tracks at once: naming them, moving them in
//! the list, putting them in a folder, panning them together, giving them the
//! same automation, and the balance of a group whose fader was pulled all the
//! way down.

use crate::automation::AutoTarget;
use crate::model::*;

impl Project {
    /// Names tracks together: "Guitar" makes them Guitar 1, Guitar 2 and so
    /// on, in list order, and "Take 05" goes on from Take 05. One track is
    /// given the name as it is.
    pub fn rename_tracks(&mut self, ids: &[TrackId], name: &str) {
        let name = name.trim();
        let chosen = self.tracks.iter_mut().filter(|t| ids.contains(&t.id));
        let words = name.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = &name[words.len()..];
        if ids.len() < 2 {
            chosen.for_each(|t| t.name = name.to_string());
            return;
        }
        // A number too long to count on from is part of the name.
        let (words, first) = match digits.parse::<u32>() {
            Ok(first) if first < u32::MAX / 2 => (words.to_string(), first),
            _ => (format!("{name} "), 1),
        };
        for (number, track) in (first..).zip(chosen) {
            track.name = format!("{words}{number:0width$}", width = if words.len() < name.len() { digits.len() } else { 0 });
        }
    }

    /// Gives `to` the points that `from` has for `target`, in place of their
    /// own. Those that do not have the setting are passed over.
    pub fn copy_automation(&mut self, from: TrackId, target: &AutoTarget, to: &[TrackId]) {
        let Some(envelope) = self.envelope(Some(from), target).cloned() else { return };
        for &id in to {
            if id == from || !self.can_automate(Some(id), target) {
                continue;
            }
            self.clear_envelope(Some(id), target);
            if let Some(automation) = self.automation_mut(Some(id)) {
                automation.push(envelope.clone());
            }
        }
    }

    /// Of `ids`, those that are not inside another of them, in list order. A
    /// folder moves with what is in it, so a track in a chosen folder is moved
    /// by the folder.
    pub fn outermost(&self, ids: &[TrackId]) -> Vec<TrackId> {
        self.tracks
            .iter()
            .map(|t| t.id)
            .filter(|&id| ids.contains(&id) && !ids.iter().any(|&other| self.is_inside(id, other)))
            .collect()
    }

    /// Puts several tracks, with what is in them, into `folder` just before
    /// `before`, in the order they are in now. False, and nothing changes, if
    /// one of them would go inside itself.
    pub fn place_tracks(&mut self, ids: &[TrackId], folder: Option<TrackId>, before: Option<TrackId>) -> bool {
        let moving = self.outermost(ids);
        if moving.is_empty() {
            return false;
        }
        let moves = |id: TrackId| moving.iter().any(|&m| id == m || self.is_inside(id, m));
        if folder.is_some_and(|f| moves(f) || !self.is_folder(f)) {
            return false;
        }
        // Before one of themselves: before the first track after it that stays,
        // in the same folder.
        let before = before.and_then(|b| {
            let from = self.track_index(b)?;
            self.tracks[from..].iter().map(|t| t.id).find(|&t| !moves(t) && self.parent(t) == folder)
        });
        for id in moving {
            if !self.place_track(id, folder, before) {
                return false;
            }
        }
        true
    }

    /// Moves several tracks past the track before or after each of them in its
    /// folder. One that is blocked by another of them stays with it.
    pub fn move_tracks_among_siblings(&mut self, ids: &[TrackId], later: bool) {
        let mut order = self.outermost(ids);
        if later {
            order.reverse();
        }
        let mut stuck: Vec<TrackId> = Vec::new();
        for id in order {
            let siblings = self.children(self.parent(id));
            let Some(place) = siblings.iter().position(|&t| t == id) else { continue };
            let next = if later { siblings.get(place + 1) } else { place.checked_sub(1).and_then(|p| siblings.get(p)) };
            match next {
                Some(n) if !stuck.contains(n) && !ids.contains(n) => self.move_among_siblings(id, later),
                _ => stuck.push(id),
            }
        }
    }

    /// Puts several tracks in one new folder, where the first of them was.
    /// Returns the folder.
    pub fn new_folder_around_tracks(&mut self, ids: &[TrackId]) -> Option<TrackId> {
        let moving = self.outermost(ids);
        let (&first, rest) = moving.split_first()?;
        let folder = self.new_folder_around(first)?;
        for &id in rest {
            self.place_track(id, Some(folder), None);
        }
        Some(folder)
    }

    /// The pans of `ids` now, for [`Project::move_pans`].
    pub fn pan_group(&self, ids: &[TrackId]) -> Vec<(TrackId, f32)> {
        ids.iter().filter_map(|&id| Some((id, self.track(id)?.pan))).collect()
    }

    /// Pans `held` to `to` and the other tracks of `from` by the same amount,
    /// each as far as it can go. `from` holds the pans when the knob was taken
    /// hold of.
    pub fn move_pans(&mut self, held: TrackId, to: f32, from: &[(TrackId, f32)]) {
        let Some(&(_, start)) = from.iter().find(|(id, _)| *id == held) else { return };
        for &(id, was) in from {
            if let Some(track) = self.track_mut(id) {
                track.pan = if id == held { to } else { was + (to - start) }.clamp(-1.0, 1.0);
            }
        }
    }
}

/// The volumes of groups of tracks just before their fader was pulled all the
/// way down, so that raising it again brings back the balance between them.
#[derive(Clone, Debug, Default)]
pub struct Balances(Vec<Vec<(TrackId, f32)>>);

fn same_tracks(a: &[(TrackId, f32)], b: &[(TrackId, f32)]) -> bool {
    a.len() == b.len() && a.iter().all(|(id, _)| b.iter().any(|(other, _)| other == id))
}

impl Balances {
    /// Notes `from`, the volumes a group's fader was taken hold of at, once the
    /// fader has reached the bottom. A group that was all silent has no balance.
    pub fn remember(&mut self, from: &[(TrackId, f32)]) {
        if from.len() < 2 || from.iter().all(|&(_, db)| db <= MIN_VOLUME_DB) {
            return;
        }
        self.0.retain(|kept| !same_tracks(kept, from));
        self.0.push(from.to_vec());
    }

    /// The balance to start from when the fader of `group`, as
    /// [`Project::volume_group`] gives it, is taken hold of: the one noted for
    /// the same tracks, if they are all still silent.
    pub fn recall(&self, group: &[(TrackId, f32)]) -> Option<Vec<(TrackId, f32)>> {
        if group.iter().any(|&(_, db)| db > MIN_VOLUME_DB) {
            return None;
        }
        self.0.iter().find(|kept| same_tracks(kept, group)).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(p: &Project) -> Vec<String> {
        p.tracks.iter().map(|t| format!("{}{}", "  ".repeat(p.depth(t.id)), t.name)).collect()
    }

    /// A, B, C, D, E at the top level.
    fn five() -> (Project, [TrackId; 5]) {
        let mut p = Project::default();
        let ids = ["A", "B", "C", "D", "E"].map(|n| p.add_track(n));
        (p, ids)
    }

    #[test]
    fn several_tracks_are_named_with_numbers_in_list_order() {
        let (mut p, [a, b, c, ..]) = five();
        p.rename_tracks(&[c, a, b], " Guitar ");
        assert_eq!(names(&p), ["Guitar 1", "Guitar 2", "Guitar 3", "D", "E"]);
        p.rename_tracks(&[a, c], "Take 09");
        assert_eq!(names(&p), ["Take 09", "Guitar 2", "Take 10", "D", "E"]);
        p.rename_tracks(&[a, b], "99999999999999");
        assert_eq!(names(&p)[..2], ["99999999999999 1", "99999999999999 2"]);
        p.rename_tracks(&[a], "Bass");
        assert_eq!(names(&p)[0], "Bass", "one track has no number");
    }

    #[test]
    fn a_line_is_copied_to_the_tracks_that_have_the_setting() {
        let (mut p, [a, b, c, d, _]) = five();
        p.add_send(a, d);
        p.add_send(b, d);
        let send = AutoTarget::Send { target: d };
        p.add_auto_point(Some(a), &send, 1.0, 0.3);
        p.add_auto_point(Some(b), &send, 5.0, 0.9);
        p.copy_automation(a, &send, &[a, b, c]);
        let of = |p: &Project, t: TrackId| p.envelope(Some(t), &send).map(|e| e.points.clone());
        assert_eq!(of(&p, b), of(&p, a));
        assert_eq!(of(&p, b).unwrap().len(), 1, "in place of its own");
        assert_eq!(of(&p, c), None, "it has no such send");
    }

    #[test]
    fn several_tracks_move_together_and_keep_their_order() {
        let (mut p, [a, b, c, d, _]) = five();
        // B and D dropped before A.
        assert!(p.place_tracks(&[d, b], None, Some(a)));
        assert_eq!(names(&p), ["B", "D", "A", "C", "E"]);
        // Dropped before one of themselves: just after what is above it.
        assert!(p.place_tracks(&[a, c], None, Some(a)));
        assert_eq!(names(&p), ["B", "D", "A", "C", "E"]);
        // Into a folder, with what is in a chosen folder coming along once.
        p.set_folder(c, true);
        assert!(p.place_tracks(&[a, b], Some(c), None));
        assert_eq!(names(&p), ["D", "C", "  B", "  A", "E"]);
        assert!(!p.place_tracks(&[d, c], Some(c), None), "a folder cannot go inside itself");
        assert_eq!(names(&p), ["D", "C", "  B", "  A", "E"]);
        assert_eq!(p.outermost(&[a, c, d]), [d, c]);
    }

    #[test]
    fn several_tracks_move_up_and_down_among_their_neighbours() {
        let (mut p, [a, b, c, d, e]) = five();
        p.move_tracks_among_siblings(&[b, d], false);
        assert_eq!(names(&p), ["B", "A", "D", "C", "E"]);
        p.move_tracks_among_siblings(&[b, a], false);
        assert_eq!(names(&p), ["B", "A", "D", "C", "E"], "the top one is blocked, and so is the one under it");
        p.move_tracks_among_siblings(&[c, e], true);
        assert_eq!(names(&p), ["B", "A", "D", "C", "E"]);
        p.move_tracks_among_siblings(&[a, d], true);
        assert_eq!(names(&p), ["B", "C", "A", "D", "E"]);
    }

    #[test]
    fn several_tracks_go_in_one_new_folder() {
        let (mut p, [_, b, _, d, _]) = five();
        let folder = p.new_folder_around_tracks(&[d, b]).unwrap();
        assert_eq!(names(&p), ["A", "Folder", "  B", "  D", "C", "E"]);
        assert_eq!(p.children(Some(folder)), [b, d]);
    }

    #[test]
    fn pans_move_by_the_same_amount_each_as_far_as_it_can() {
        let (mut p, [a, b, c, ..]) = five();
        for (id, pan) in [(a, -0.3), (b, 0.3), (c, 0.9)] {
            p.track_mut(id).unwrap().pan = pan;
        }
        let from = p.pan_group(&[a, b, c]);
        let pans = |p: &Project| [a, b, c].map(|id| (p.track(id).unwrap().pan * 100.0).round() / 100.0);
        p.move_pans(b, 0.5, &from);
        assert_eq!(pans(&p), [-0.1, 0.5, 1.0]);
        p.move_pans(b, 0.3, &from);
        assert_eq!(pans(&p), [-0.3, 0.3, 0.9], "back where it was taken hold of");
    }

    #[test]
    fn a_group_pulled_to_the_bottom_comes_back_in_balance() {
        let (mut p, [a, b, c, ..]) = five();
        for (id, db) in [(a, 0.0), (b, -6.0), (c, -20.0)] {
            p.track_mut(id).unwrap().volume_db = db;
        }
        let chosen = [a, b, c].into();
        let mut balances = Balances::default();
        let from = p.volume_group(b, &chosen);
        p.move_volumes(b, MIN_VOLUME_DB, &from);
        balances.remember(&from);
        let volumes = |p: &Project| [a, b, c].map(|id| p.track(id).unwrap().volume_db);
        assert_eq!(volumes(&p), [MIN_VOLUME_DB; 3]);

        // Taken hold of again, by another of them.
        let now = p.volume_group(c, &chosen);
        let from = balances.recall(&now).expect("the balance is kept");
        p.move_volumes(c, -30.0, &from);
        assert_eq!(volumes(&p), [-10.0, -16.0, -30.0]);

        // Not for other tracks, nor once one of them has been raised.
        assert!(balances.recall(&p.volume_group(a, &[a, b].into())).is_none());
        assert!(balances.recall(&now).is_some());
        assert!(balances.recall(&p.volume_group(a, &chosen)).is_none(), "they are not silent now");
        // A group that was silent before has nothing to keep.
        let mut silent = Balances::default();
        silent.remember(&[(a, MIN_VOLUME_DB), (b, MIN_VOLUME_DB)]);
        assert!(silent.recall(&[(a, MIN_VOLUME_DB), (b, MIN_VOLUME_DB)]).is_none());
    }
}
