//! Automation: settings that change as the song plays. Each setting that
//! changes has an envelope, a list of points in a lane under its track (or the
//! master); between points the value moves along a line, straight unless the
//! point before bends it.
//!
//! Values are stored as heights in the lane, from 0.0 at the bottom to 1.0 at
//! the top, so one envelope type serves every setting:
//!
//! - **Volume** and **send** levels follow the fader's travel
//!   ([`db_to_fader`]). The envelope is added to the fader, so moving the fader
//!   moves the whole line. The bottom of the lane is silence.
//! - **Pan**: the top is hard left and the bottom hard right. It is added to
//!   the pan knob.
//! - **Mute** and **solo** are switches: on from a point in the top half of
//!   the lane to the next point. They work beside the track's buttons, so a
//!   track is muted while either its button or its lane says so.
//! - **Effect settings** run from the setting's lowest value to its highest,
//!   the way its slider does. They replace the setting.

use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Fader travel follows a cube law, which gives the region around 0 dB the
/// most room and still reaches silence at the bottom.
const FADER_CURVE: f32 = 60.0;

/// The level at a fader position from 0.0 (silence) to 1.0 (the top).
pub fn fader_to_db(position: f32) -> f32 {
    if position <= 0.0 {
        MIN_VOLUME_DB
    } else {
        (FADER_CURVE * position.min(1.0).log10() + MAX_VOLUME_DB).max(MIN_VOLUME_DB)
    }
}

/// The fader position, 0.0 to 1.0, of a level.
pub fn db_to_fader(db: f32) -> f32 {
    if db <= MIN_VOLUME_DB { 0.0 } else { 10.0_f32.powf((db.min(MAX_VOLUME_DB) - MAX_VOLUME_DB) / FADER_CURVE) }
}

/// The pan, -1.0 (left) to 1.0 (right), at a height in a pan lane.
pub fn lane_to_pan(value: f32) -> f32 {
    (1.0 - 2.0 * value).clamp(-1.0, 1.0)
}

pub fn pan_to_lane(pan: f32) -> f32 {
    ((1.0 - pan) / 2.0).clamp(0.0, 1.0)
}

/// What an envelope changes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AutoTarget {
    Volume,
    Pan,
    /// On while the lane is high. The track is also muted while its button is.
    Mute,
    /// On while the lane is high. The track is also soloed while its button is.
    Solo,
    /// The level of the send to this track.
    Send { target: TrackId },
    /// The pan of the send to this track.
    SendPan { target: TrackId },
    /// A setting of a built-in effect, by the id the effect gives it.
    Param { fx: FxId, param: String },
}

impl AutoTarget {
    /// Mute and solo, which are either on or off.
    pub fn is_switch(&self) -> bool {
        matches!(self, AutoTarget::Mute | AutoTarget::Solo)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoPoint {
    pub time: f64,
    /// Height in the lane, 0.0 to 1.0.
    pub value: f32,
    /// How the line to the next point bends, from -1.0 to 1.0: 0.0 is
    /// straight, above it the line moves fast first and slows down, below it
    /// starts slowly. See [`bent`].
    #[serde(default, skip_serializing_if = "is_straight")]
    pub bend: f32,
}

fn is_straight(bend: &f32) -> bool {
    *bend == 0.0
}

impl AutoPoint {
    pub fn new(time: f64, value: f32) -> Self {
        AutoPoint { time, value, bend: 0.0 }
    }
}

/// How far along a line bent by `bend` it is at `t`, both from 0.0 to 1.0.
/// The audio thread uses this too, so playing and exporting agree.
pub fn bent(t: f32, bend: f32) -> f32 {
    if bend == 0.0 {
        return t;
    }
    t.clamp(0.0, 1.0).powf(2.0_f32.powf(-3.0 * bend.clamp(-1.0, 1.0)))
}

/// The points of one automated setting, in time order. An envelope always has
/// at least one point: one that loses its last point is removed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub target: AutoTarget,
    pub points: Vec<AutoPoint>,
    /// A switch or a list, which moves in steps ([`Envelope::step_at`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steps: bool,
}

impl Envelope {
    /// The height at `time`. Before the first point and after the last, the
    /// nearest point's value holds. Two points at the same time make a jump.
    /// One that moves in steps holds each point's value until the next.
    pub fn value_at(&self, time: f64) -> f32 {
        if self.steps {
            return self.step_at(time);
        }
        let after = self.points.partition_point(|p| p.time <= time);
        match (after.checked_sub(1).map(|i| self.points[i]), self.points.get(after)) {
            (Some(a), Some(b)) => {
                let t = ((time - a.time) / (b.time - a.time)) as f32;
                a.value + (b.value - a.value) * bent(t, a.bend)
            }
            (Some(a), None) => a.value,
            (None, Some(b)) => b.value,
            (None, None) => 0.0,
        }
    }

    /// The height at `time` for a switch or a list, which goes in steps: each
    /// point's value holds until the next point.
    pub fn step_at(&self, time: f64) -> f32 {
        let after = self.points.partition_point(|p| p.time <= time);
        match after.checked_sub(1) {
            Some(i) => self.points[i].value,
            None => self.points.first().map_or(0.0, |p| p.value),
        }
    }
}

impl Track {
    /// Whether the track is muted at `time`, by its button or its lane.
    pub fn muted_at(&self, time: f64) -> bool {
        self.mute || self.switched_at(&AutoTarget::Mute, time)
    }

    /// Whether the track is soloed at `time`, by its button or its lane.
    pub fn soloed_at(&self, time: f64) -> bool {
        self.solo || self.switched_at(&AutoTarget::Solo, time)
    }

    fn switched_at(&self, target: &AutoTarget, time: f64) -> bool {
        self.automation.iter().any(|e| e.target == *target && e.step_at(time) >= 0.5)
    }
}

impl Project {
    /// The tracks that can be heard at `time`. See [`Project::audible_tracks`].
    pub fn audible_at(&self, time: f64) -> HashSet<TrackId> {
        self.audible(|t| t.muted_at(time), |t| t.soloed_at(time))
    }

    /// The tracks that can be heard from the start, and from each time that
    /// mute and solo lanes change them, in order.
    pub fn audible_changes(&self) -> Vec<(f64, HashSet<TrackId>)> {
        let lanes = self.tracks.iter().flat_map(|t| &t.automation).filter(|e| e.target.is_switch());
        let mut times: Vec<f64> = lanes.flat_map(|e| &e.points).map(|p| p.time).filter(|t| *t > 0.0).collect();
        times.sort_by(f64::total_cmp);
        times.dedup();
        let mut changes = vec![(0.0, self.audible_at(0.0))];
        for time in times {
            let heard = self.audible_at(time);
            if changes.last().is_some_and(|(_, before)| *before != heard) {
                changes.push((time, heard));
            }
        }
        changes
    }

    /// The envelopes of a track, or of the master with `None`.
    pub fn automation(&self, owner: Option<TrackId>) -> Option<&Vec<Envelope>> {
        match owner {
            Some(id) => self.track(id).map(|t| &t.automation),
            None => Some(&self.master.automation),
        }
    }

    pub fn automation_mut(&mut self, owner: Option<TrackId>) -> Option<&mut Vec<Envelope>> {
        match owner {
            Some(id) => self.track_mut(id).map(|t| &mut t.automation),
            None => Some(&mut self.master.automation),
        }
    }

    pub fn envelope(&self, owner: Option<TrackId>, target: &AutoTarget) -> Option<&Envelope> {
        self.automation(owner)?.iter().find(|e| e.target == *target)
    }

    pub(crate) fn envelope_mut(&mut self, owner: Option<TrackId>, target: &AutoTarget) -> Option<&mut Envelope> {
        self.automation_mut(owner)?.iter_mut().find(|e| e.target == *target)
    }

    pub fn has_automation(&self) -> bool {
        !self.master.automation.is_empty() || self.tracks.iter().any(|t| !t.automation.is_empty())
    }

    /// Whether `target` names something `owner` has: the master has no pan or
    /// sends, a send must exist, and an effect must be in the owner's chain.
    pub fn can_automate(&self, owner: Option<TrackId>, target: &AutoTarget) -> bool {
        match (owner, target) {
            (None, AutoTarget::Volume) => true,
            (Some(id), AutoTarget::Volume | AutoTarget::Pan | AutoTarget::Mute | AutoTarget::Solo) => self.track(id).is_some(),
            (Some(id), AutoTarget::Send { target } | AutoTarget::SendPan { target }) => self.send(id, *target).is_some(),
            (_, AutoTarget::Param { fx, .. }) => self.fx_chain(owner).is_some_and(|c| c.iter().any(|f| f.id == *fx)),
            _ => false,
        }
    }

    /// Adds a point, creating the envelope if needed, and returns its index.
    /// A point added at the time of others goes after them.
    pub fn add_auto_point(&mut self, owner: Option<TrackId>, target: &AutoTarget, time: f64, value: f32) -> Option<usize> {
        if !self.can_automate(owner, target) {
            return None;
        }
        let point = AutoPoint::new(time.max(0.0), value.clamp(0.0, 1.0));
        let automation = self.automation_mut(owner)?;
        let envelope = match automation.iter().position(|e| e.target == *target) {
            Some(i) => &mut automation[i],
            None => {
                automation.push(Envelope { target: target.clone(), points: Vec::new(), steps: target.is_switch() });
                automation.last_mut()?
            }
        };
        let index = envelope.points.partition_point(|p| p.time <= point.time);
        envelope.points.insert(index, point);
        Some(index)
    }

    /// Moves a point. It stays between its neighbours, so its index does not
    /// change.
    pub fn move_auto_point(&mut self, owner: Option<TrackId>, target: &AutoTarget, index: usize, time: f64, value: f32) {
        let Some(envelope) = self.envelope_mut(owner, target) else { return };
        if index >= envelope.points.len() {
            return;
        }
        let earliest = index.checked_sub(1).map_or(0.0, |i| envelope.points[i].time);
        let latest = envelope.points.get(index + 1).map_or(f64::MAX, |p| p.time);
        let bend = envelope.points[index].bend;
        envelope.points[index] = AutoPoint { time: time.clamp(earliest, latest), value: value.clamp(0.0, 1.0), bend };
    }

    /// Removes a point, and the envelope with its last point.
    pub fn remove_auto_point(&mut self, owner: Option<TrackId>, target: &AutoTarget, index: usize) {
        let Some(automation) = self.automation_mut(owner) else { return };
        let Some(e) = automation.iter().position(|e| e.target == *target) else { return };
        if index < automation[e].points.len() {
            automation[e].points.remove(index);
        }
        if automation[e].points.is_empty() {
            automation.remove(e);
        }
    }

    /// Removes a whole envelope: the setting stops changing.
    pub fn clear_envelope(&mut self, owner: Option<TrackId>, target: &AutoTarget) {
        if let Some(automation) = self.automation_mut(owner) {
            automation.retain(|e| e.target != *target);
        }
    }

    /// Drops envelopes whose send or effect has gone.
    pub(crate) fn drop_stale_automation(&mut self) {
        let owners: Vec<Option<TrackId>> = std::iter::once(None).chain(self.tracks.iter().map(|t| Some(t.id))).collect();
        for owner in owners {
            let stale: Vec<AutoTarget> = self
                .automation(owner)
                .into_iter()
                .flatten()
                .filter(|e| !self.can_automate(owner, &e.target))
                .map(|e| e.target.clone())
                .collect();
            if let Some(automation) = self.automation_mut(owner) {
                automation.retain(|e| !stale.contains(&e.target));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(points: &[(f64, f32)]) -> Envelope {
        Envelope {
            target: AutoTarget::Volume,
            steps: false,
            points: points.iter().map(|&(time, value)| AutoPoint::new(time, value)).collect(),
        }
    }

    #[test]
    fn values_run_in_straight_lines_and_hold_past_the_ends() {
        let e = envelope(&[(1.0, 0.2), (3.0, 0.6), (3.0, 1.0), (4.0, 0.0)]);
        assert_eq!(e.value_at(0.0), 0.2);
        assert_eq!(e.value_at(1.0), 0.2);
        assert!((e.value_at(2.0) - 0.4).abs() < 1e-6);
        assert_eq!(e.value_at(3.0), 1.0, "two points at one time make a jump");
        assert!((e.value_at(3.5) - 0.5).abs() < 1e-6);
        assert_eq!(e.value_at(9.0), 0.0);
    }

    #[test]
    fn fader_travel_and_pan_round_trip() {
        assert_eq!(fader_to_db(0.0), MIN_VOLUME_DB);
        assert_eq!(fader_to_db(1.0), MAX_VOLUME_DB);
        for db in [-40.0, -6.0, 0.0, 6.0] {
            assert!((fader_to_db(db_to_fader(db)) - db).abs() < 1e-3);
        }
        assert_eq!(lane_to_pan(1.0), -1.0, "the top is left");
        assert_eq!(lane_to_pan(0.5), 0.0);
        assert_eq!(pan_to_lane(1.0), 0.0);
    }

    #[test]
    fn points_are_added_in_order_moved_between_neighbours_and_removed() {
        let mut p = Project::default();
        let t = p.add_track("a");
        let (owner, volume) = (Some(t), AutoTarget::Volume);
        assert_eq!(p.add_auto_point(owner, &volume, 2.0, 0.5), Some(0));
        assert_eq!(p.add_auto_point(owner, &volume, 1.0, 0.1), Some(0));
        assert_eq!(p.add_auto_point(owner, &volume, 3.0, 2.0), Some(2));
        let times = |p: &Project| p.envelope(owner, &volume).unwrap().points.iter().map(|x| x.time).collect::<Vec<_>>();
        assert_eq!(times(&p), vec![1.0, 2.0, 3.0]);
        assert_eq!(p.envelope(owner, &volume).unwrap().points[2].value, 1.0, "values are clamped");

        p.move_auto_point(owner, &volume, 1, 9.0, 0.3);
        assert_eq!(times(&p), vec![1.0, 3.0, 3.0], "a point cannot pass its neighbour");
        p.move_auto_point(owner, &volume, 0, -5.0, 0.3);
        assert_eq!(times(&p)[0], 0.0);

        for _ in 0..3 {
            p.remove_auto_point(owner, &volume, 0);
        }
        assert!(p.envelope(owner, &volume).is_none(), "the envelope goes with its last point");
        assert!(!p.has_automation());
    }

    #[test]
    fn only_settings_that_exist_can_be_automated() {
        let mut p = Project::default();
        let (a, b) = (p.add_track("a"), p.add_track("b"));
        let send = AutoTarget::Send { target: b };
        assert!(p.add_auto_point(None, &AutoTarget::Pan, 0.0, 0.5).is_none(), "the master has no pan");
        assert!(p.add_auto_point(Some(a), &send, 0.0, 0.5).is_none(), "there is no send yet");
        assert!(p.add_send(a, b));
        assert!(p.add_auto_point(Some(a), &send, 0.0, 0.5).is_some());
        let fx = p.add_fx(None, "eq", Default::default()).unwrap();
        let param = AutoTarget::Param { fx, param: "low_gain".into() };
        assert!(p.add_auto_point(Some(a), &param, 0.0, 0.5).is_none(), "the effect is on the master");
        assert!(p.add_auto_point(None, &param, 0.0, 0.5).is_some());
    }

    #[test]
    fn mute_and_solo_lanes_say_which_tracks_are_heard_and_when() {
        let mut p = Project::default();
        let (a, b, c) = (p.add_track("a"), p.add_track("b"), p.add_track("c"));
        assert!(p.add_auto_point(None, &AutoTarget::Mute, 0.0, 1.0).is_none(), "the master has neither");
        let heard = |p: &Project| -> Vec<(f64, Vec<TrackId>)> {
            p.audible_changes().into_iter().map(|(t, ids)| (t, [a, b, c].into_iter().filter(|i| ids.contains(i)).collect())).collect()
        };
        assert_eq!(heard(&p), [(0.0, vec![a, b, c])]);
        p.add_auto_point(Some(a), &AutoTarget::Mute, 1.0, 0.0);
        p.add_auto_point(Some(a), &AutoTarget::Mute, 2.0, 1.0);
        p.add_auto_point(Some(b), &AutoTarget::Solo, 3.0, 0.0);
        p.add_auto_point(Some(b), &AutoTarget::Solo, 4.0, 1.0);
        p.add_auto_point(Some(b), &AutoTarget::Solo, 5.0, 0.0);
        assert_eq!(heard(&p), [(0.0, vec![a, b, c]), (2.0, vec![b, c]), (4.0, vec![b]), (5.0, vec![b, c])]);
        assert!(p.track(a).unwrap().muted_at(2.0) && !p.track(a).unwrap().muted_at(1.9));
        // A button is as good as a lane that is always on.
        p.track_mut(c).unwrap().mute = true;
        assert_eq!(heard(&p), [(0.0, vec![a, b]), (2.0, vec![b])]);
        // They go in steps, which Wren 0.11 does not know.
        assert!(p.envelope(Some(a), &AutoTarget::Mute).unwrap().steps);
        assert!(p.automation_needs_format_7());
        // Hearing some tracks alone is not undone by a lane.
        p.hear_only(&[c]);
        p.track_mut(c).unwrap().mute = false;
        assert_eq!(heard(&p), [(0.0, vec![c])]);
    }

    #[test]
    fn a_send_s_pan_needs_the_send_and_format_7() {
        let mut p = Project::default();
        let (a, b) = (p.add_track("a"), p.add_track("b"));
        let pan = AutoTarget::SendPan { target: b };
        assert!(p.add_auto_point(Some(a), &pan, 0.0, 0.5).is_none());
        p.add_send(a, b);
        assert!(p.add_auto_point(Some(a), &pan, 0.0, 0.5).is_some());
        assert!(p.automation_needs_format_7());
        p.remove_send(a, b);
        assert!(p.envelope(Some(a), &pan).is_none());
    }

    #[test]
    fn removing_a_send_effect_or_track_removes_its_automation() {
        let mut p = Project::default();
        let (a, b) = (p.add_track("a"), p.add_track("b"));
        p.add_send(a, b);
        let fx = p.add_fx(Some(a), "gain", Default::default()).unwrap();
        let param = AutoTarget::Param { fx, param: "gain".into() };
        p.add_auto_point(Some(a), &AutoTarget::Send { target: b }, 0.0, 0.5);
        p.add_auto_point(Some(a), &param, 0.0, 0.5);
        p.add_auto_point(Some(a), &AutoTarget::Volume, 0.0, 0.5);

        p.remove_fx(Some(a), fx);
        assert!(p.envelope(Some(a), &param).is_none());
        p.remove_track(b);
        assert!(p.envelope(Some(a), &AutoTarget::Send { target: b }).is_none());
        assert!(p.envelope(Some(a), &AutoTarget::Volume).is_some());
    }
}
