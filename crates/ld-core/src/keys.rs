//! Where a key (sidechain) is taken, whether it is lined up with the audio it
//! drives, and the pan of a send.
//!
//! A key set from before these existed is taken after its track's effects
//! and may come late through plugin delay, as it always did; a key chosen
//! now is lined up. Neither changes an older song.

use crate::model::*;
use serde::{Deserialize, Serialize};

/// Where on its track a key is taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyFrom {
    /// Before the track's effects, as its items and input sound.
    BeforeEffects,
    /// After its effects and before its fader, pan, mute and solo.
    #[default]
    AfterEffects,
    /// After its fader and pan, so mute and solo silence it.
    AfterFader,
}

impl KeyFrom {
    pub const ALL: [KeyFrom; 3] = [KeyFrom::BeforeEffects, KeyFrom::AfterEffects, KeyFrom::AfterFader];

    pub fn name(self) -> &'static str {
        match self {
            KeyFrom::BeforeEffects => "Before its effects",
            KeyFrom::AfterEffects => "After its effects",
            KeyFrom::AfterFader => "After its fader",
        }
    }
}

/// How an effect's key is taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyOptions {
    #[serde(skip_serializing_if = "is_after_effects")]
    pub from: KeyFrom,
    /// The audio the key drives is held back to meet it, when the key goes
    /// through more plugin delay. Off for keys from before it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lined_up: bool,
}

fn is_after_effects(from: &KeyFrom) -> bool {
    *from == KeyFrom::AfterEffects
}

impl KeyOptions {
    /// As a key from before these existed.
    pub fn is_old(&self) -> bool {
        *self == KeyOptions::default()
    }
}

/// Whether a send's pan is in the middle, and left out of files.
pub(crate) fn is_centre(pan: &f32) -> bool {
    *pan == 0.0
}

impl Project {
    /// Takes an effect's key from another point of its track.
    pub fn set_key_from(&mut self, fx: FxId, from: KeyFrom) -> bool {
        match self.fx_slot_mut(fx) {
            Some(slot) => {
                slot.key.from = from;
                true
            }
            None => false,
        }
    }

    /// Whether keys, sends or the effects that take keys use what a build
    /// that reads up to format 6 would not play the same.
    pub fn keys_need_format_7(&self) -> bool {
        let keyed = self.fx_slots().any(|f| {
            (f.sidechain.is_some() && (!f.key.is_old() || f.kind == "limiter")) || f.kind == "gate"
        });
        keyed || self.tracks.iter().flat_map(|t| &t.sends).any(|s| !is_centre(&s.pan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_new_key_is_lined_up_and_an_old_one_is_not() {
        let mut p = Project::default();
        let (a, b) = (p.add_track(""), p.add_track(""));
        let fx = p.add_fx(Some(b), "compressor", BTreeMap::new()).unwrap();
        assert!(!p.needs_format_7());
        p.set_fx_sidechain(fx, Some(a));
        assert!(p.fx_slot(fx).unwrap().key.lined_up);
        assert!(p.needs_format_7(), "an older build would play it late");
        let saved = serde_json::to_string(&p).unwrap();
        assert!(saved.contains(r#""key":{"lined_up":true}"#), "{saved}");
        let old: Project = serde_json::from_str(&saved.replace(r#","key":{"lined_up":true}"#, "")).unwrap();
        assert!(!old.fx_slot(fx).unwrap().key.lined_up, "a slot from before has none");
        assert!(!old.needs_format_7());
        assert!(!serde_json::to_string(&old).unwrap().contains(r#""key""#), "and is saved as it was");

        p.set_key_from(fx, KeyFrom::BeforeEffects);
        let saved = serde_json::to_string(&p).unwrap();
        assert!(saved.contains(r#""from":"before_effects""#));
    }

    #[test]
    fn keys_and_panned_sends_come_back_as_saved() {
        let mut p = Project::default();
        let (a, b, c) = (p.add_track("A"), p.add_track("B"), p.add_track("C"));
        let new = p.add_fx(Some(b), "gate", BTreeMap::new()).unwrap();
        let old = p.add_fx(Some(c), "compressor", BTreeMap::new()).unwrap();
        p.set_fx_sidechain(new, Some(a));
        p.set_key_from(new, KeyFrom::AfterFader);
        p.set_fx_sidechain(old, Some(a));
        p.fx_slot_mut(old).unwrap().key.lined_up = false;
        p.add_send(a, b);
        p.send_mut(a, b).unwrap().pan = 0.4;
        let dir = std::env::temp_dir().join(format!("wren-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("song.wren");
        crate::persist::save(&p, &file).unwrap();
        let back = crate::persist::load(&file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back.fx_slot(new).unwrap().key, KeyOptions { from: KeyFrom::AfterFader, lined_up: true });
        assert!(back.fx_slot(old).unwrap().key.is_old(), "an old key is not lined up by opening it");
        assert_eq!(back.send(a, b).unwrap().pan, 0.4);
    }
}
