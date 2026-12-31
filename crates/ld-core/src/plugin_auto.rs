//! Automation of a plugin's settings. A plugin's lane is an ordinary
//! [`AutoTarget::Param`] envelope on the plugin's slot, named by the id the
//! plugin gives the setting, with heights from the bottom of the setting's
//! travel to the top. Wren cannot know a plugin's settings without loading
//! it, so a lane is kept whatever happens to the plugin: one that is missing,
//! restarted or crashed keeps its lanes, and the engine passes over a lane
//! whose setting the running plugin does not have.

use crate::automation::AutoTarget;
use crate::model::*;

impl Project {
    /// Whether some lane changes a setting of the plugin in slot `fx`.
    pub fn plugin_is_automated(&self, fx: FxId) -> bool {
        self.fx_slot(fx).is_some_and(|slot| Project::is_plugin_kind(&slot.kind)) && self.lanes_of(fx).next().is_some()
    }

    /// The lanes of the effect in slot `fx`, by the settings they change.
    fn lanes_of(&self, fx: FxId) -> impl Iterator<Item = &str> {
        let envelopes = self.tracks.iter().flat_map(|t| &t.automation).chain(&self.master.automation);
        envelopes.filter_map(move |e| match &e.target {
            AutoTarget::Param { fx: of, param } if *of == fx => Some(param.as_str()),
            _ => None,
        })
    }

    /// Wren before format 7 kept a plugin's lanes but did not play them.
    pub(crate) fn plugin_automation_needs_format_7(&self) -> bool {
        self.fx_slots().any(|slot| self.plugin_is_automated(slot.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn with_plugin() -> (Project, TrackId, FxId) {
        let mut p = Project::default();
        let track = p.add_track("Guitar");
        let fx = p.add_fx(Some(track), "vst3:not-installed", BTreeMap::new()).unwrap();
        (p, track, fx)
    }

    #[test]
    fn a_plugin_lane_needs_format_7_and_a_built_in_one_does_not() {
        let (mut p, track, fx) = with_plugin();
        let gain = p.add_fx(Some(track), "gain", BTreeMap::new()).unwrap();
        p.add_auto_point(Some(track), &AutoTarget::Param { fx: gain, param: "gain_db".into() }, 1.0, 0.5);
        assert!(!p.needs_format_7());
        assert!(!p.plugin_is_automated(fx));
        p.add_auto_point(Some(track), &AutoTarget::Param { fx, param: "7".into() }, 1.0, 0.5).unwrap();
        assert!(p.plugin_is_automated(fx));
        assert!(!p.plugin_is_automated(gain), "a built-in effect is not a plugin");
        assert!(p.needs_format_7(), "an older build would not play it");
    }

    #[test]
    fn a_lane_of_a_plugin_that_is_not_installed_comes_back_as_saved() {
        let (mut p, track, fx) = with_plugin();
        let lane = AutoTarget::Param { fx, param: "cutoff".into() };
        p.add_auto_point(Some(track), &lane, 0.5, 0.25).unwrap();
        p.add_auto_point(Some(track), &lane, 2.0, 0.75).unwrap();
        let dir = std::env::temp_dir().join(format!("wren-plugin-lanes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("song.wren");
        crate::persist::save(&p, &file).unwrap();
        let back = crate::persist::load(&file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let points = &back.envelope(Some(track), &lane).expect("the lane is kept").points;
        assert_eq!(points.iter().map(|p| (p.time, p.value)).collect::<Vec<_>>(), vec![(0.5, 0.25), (2.0, 0.75)]);
    }
}
