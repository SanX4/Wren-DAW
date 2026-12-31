//! Full editing: tracks, the mixer, markers, items, notes and effects. Every
//! value is checked here, since the window's controls are what keep them in
//! range otherwise. Names come from the assistant or the project and are only
//! ever stored and shown.

use super::catalog::Args;
use super::change::{Done, Work, time};
use super::{Failure, read};
use ld_core::midi::Note;
use ld_core::{ClipId, FxId, MarkerId, Project, TrackId};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Most notes in one item.
const MOST_NOTES: usize = 5000;

fn id(args: &Args, name: &str) -> u64 {
    args.whole(name).and_then(|n| u64::try_from(n).ok()).unwrap_or_default()
}

fn no_such(what: &str, number: u64, hint: &str) -> Failure {
    Failure::new("not_found", format!("There is no {what} {number}. {hint}"))
}

fn track_of(project: &Project, args: &Args) -> Result<TrackId, Failure> {
    let track = TrackId(id(args, "track"));
    project.track(track).map(|t| t.id).ok_or_else(|| no_such("track", track.0, "project.read with parts [\"tracks\"] lists them."))
}

fn item_of(project: &Project, args: &Args) -> Result<ClipId, Failure> {
    let item = ClipId(id(args, "item"));
    project.clip(item).map(|c| c.id).ok_or_else(|| no_such("item", item.0, "project.read with parts [\"items\"] lists them."))
}

fn pan(args: &Args) -> Option<f32> {
    args.number("pan").map(|p| (p / 100.0) as f32)
}

pub fn make(project: &mut Project, name: &str, args: &Args, work: &mut Work) -> Option<Done> {
    Some(match name {
        "track.add" => track_add(project, args),
        "track.set" => track_set(project, args),
        "track.remove" => track_of(project, args).map(|t| {
            project.remove_track(t);
            (json!({}), None)
        }),
        "master.set" => {
            project.master.volume_db = args.number("volume").unwrap_or_default() as f32;
            Ok((json!({}), None))
        }
        "marker.set" => marker_set(project, args),
        "marker.remove" => {
            let marker = MarkerId(id(args, "marker"));
            if project.markers.iter().all(|m| m.id != marker) {
                return Some(Err(no_such("marker", marker.0, "project.read with parts [\"markers\"] lists them.")));
            }
            project.remove_marker(marker);
            Ok((json!({}), None))
        }
        "item.set" => item_set(project, args),
        "item.move" => item_move(project, args),
        "item.split" => item_split(project, args),
        "item.remove" => item_of(project, args).map(|c| {
            project.remove_clip(c);
            (json!({}), None)
        }),
        "midi.add_item" => midi_add(project, args, work),
        "effect.add" => effect_add(project, args),
        "effect.set" => effect_set(project, args),
        "effect.bypass" => effect_slot(project, args).map(|slot| {
            slot.bypass = !args.flag("on").unwrap_or(true);
            (json!({}), None)
        }),
        "effect.remove" => effect_owner(project, args).map(|(owner, fx)| {
            project.remove_fx(owner, fx);
            (json!({}), None)
        }),
        _ => return None,
    })
}

fn track_add(project: &mut Project, args: &Args) -> Done {
    let name = args.text("name").map_or_else(|| format!("Track {}", project.tracks.len() + 1), str::to_string);
    let id = project.add_track(name);
    if let Some(track) = project.track_mut(id) {
        track.volume_db = args.number("volume").unwrap_or(0.0) as f32;
        track.pan = pan(args).unwrap_or(0.0);
    }
    Ok((json!({ "track": id.0 }), i64::try_from(id.0).ok()))
}

fn track_set(project: &mut Project, args: &Args) -> Done {
    let id = track_of(project, args)?;
    if !["name", "volume", "pan", "mute", "solo"].iter().any(|k| args.has(k)) {
        return Err(Failure::new("bad_value", "track.set needs at least one of name, volume, pan, mute, solo."));
    }
    let new_pan = pan(args);
    let Some(track) = project.track_mut(id) else { return Err(no_such("track", id.0, "")) };
    if let Some(name) = args.text("name") {
        track.name = name.to_string();
    }
    if let Some(volume) = args.number("volume") {
        track.volume_db = volume as f32;
    }
    if let Some(p) = new_pan {
        track.pan = p;
    }
    if let Some(mute) = args.flag("mute") {
        track.mute = mute;
    }
    if let Some(solo) = args.flag("solo") {
        track.solo = solo;
    }
    Ok((json!({ "track": id.0 }), None))
}

fn marker_set(project: &mut Project, args: &Args) -> Done {
    let marker = MarkerId(id(args, "marker"));
    if !args.has("at") && !args.has("name") {
        return Err(Failure::new("bad_value", "marker.set needs at, name or both."));
    }
    let at = time(project, args, "at")?;
    let Some(found) = project.markers.iter_mut().find(|m| m.id == marker) else {
        return Err(no_such("marker", marker.0, "project.read with parts [\"markers\"] lists them."));
    };
    if let Some(at) = at {
        found.position = at;
    }
    if let Some(name) = args.text("name") {
        found.name = name.to_string();
    }
    Ok((json!({ "marker": marker.0 }), None))
}

fn item_set(project: &mut Project, args: &Args) -> Done {
    let id = item_of(project, args)?;
    if !["name", "volume", "fade_in", "fade_out"].iter().any(|k| args.has(k)) {
        return Err(Failure::new("bad_value", "item.set needs at least one of name, volume, fade_in, fade_out."));
    }
    if let Some(clip) = project.clip_mut(id) {
        if let Some(name) = args.text("name") {
            clip.name = name.to_string();
        }
        if let Some(volume) = args.number("volume") {
            clip.gain_db = volume as f32;
        }
    }
    if args.has("fade_in") || args.has("fade_out") {
        project.set_clip_fades(id, args.number("fade_in"), args.number("fade_out"));
    }
    Ok((json!({ "item": id.0 }), None))
}

fn item_move(project: &mut Project, args: &Args) -> Done {
    let id = item_of(project, args)?;
    let at = time(project, args, "at")?.unwrap_or_default();
    let to = match args.has("track") {
        true => track_of(project, args)?,
        false => project.locate_clip(id).map(|(t, _)| project.tracks[t].id).ok_or_else(|| no_such("item", id.0, ""))?,
    };
    // A MIDI item plays on a track with an instrument; an audio item on any.
    project.move_clip(id, to, at);
    Ok((json!({ "item": id.0 }), None))
}

fn item_split(project: &mut Project, args: &Args) -> Done {
    let id = item_of(project, args)?;
    let at = time(project, args, "at")?.unwrap_or_default();
    match project.split_clip(id, at) {
        Some(right) => Ok((json!({ "items": [id.0, right.0] }), i64::try_from(right.0).ok())),
        None => Err(Failure::new("outside_item", "The cut has to be inside the item, not at its very start or end.")),
    }
}

/// `E2`, `F#3`, `Bb1`, or a number. 60 is C4, as in most keyboards' displays.
fn pitch(value: &Value) -> Option<u8> {
    if let Some(number) = value.as_i64() {
        return u8::try_from(number).ok().filter(|n| *n <= 127);
    }
    let text = value.as_str()?.trim();
    let mut chars = text.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    let base = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: String = chars.collect();
    let (shift, octave) = match rest.strip_prefix('#') {
        Some(octave) => (1, octave),
        None => match rest.strip_prefix('b') {
            Some(octave) => (-1, octave),
            None => (0, rest.as_str()),
        },
    };
    let octave: i32 = octave.parse().ok().filter(|o| (-1..=9).contains(o))?;
    u8::try_from(12 * (octave + 1) + base + shift).ok().filter(|n| *n <= 127)
}

fn midi_add(project: &mut Project, args: &Args, work: &mut Work) -> Done {
    let track = track_of(project, args)?;
    let at = time(project, args, "at")?.unwrap_or_default();
    let length = args.number("length").unwrap_or_default();
    let list = match args.get("notes") {
        Some(Value::Array(list)) if list.len() <= MOST_NOTES => list,
        _ => return Err(Failure::new("bad_value", format!("notes must be a list of at most {MOST_NOTES} notes."))),
    };
    let mut notes = Vec::with_capacity(list.len());
    for (index, note) in list.iter().enumerate() {
        let bad = |why: &str| Failure::new("bad_value", format!("Note {}: {why}", index + 1));
        let Some(note) = note.as_object() else { return Err(bad("each note is an object, such as {\"pitch\": \"E2\", \"at\": 0, \"length\": 0.5}.")) };
        let pitch = note.get("pitch").and_then(pitch).ok_or_else(|| bad("pitch is a name such as \"E2\" or \"F#3\", or a number from 0 to 127."))?;
        let start = note.get("at").and_then(Value::as_f64).filter(|s| (0.0..length).contains(s)).ok_or_else(|| bad("at is in seconds from the item's start, inside the item."))?;
        let long = note.get("length").and_then(Value::as_f64).filter(|l| *l > 0.0 && l.is_finite()).ok_or_else(|| bad("length is in seconds and more than 0."))?;
        let velocity = match note.get("velocity") {
            None => 100,
            Some(v) => v.as_i64().and_then(|v| u8::try_from(v).ok()).filter(|v| (1..=127).contains(v)).ok_or_else(|| bad("velocity is from 1 to 127."))?,
        };
        // What runs past the end is cut, as a note held too long would be.
        notes.push(Note { pitch, velocity, start, length: long.min(length - start) });
    }
    let name = args.text("name").unwrap_or("Notes").to_string();
    let Some(item) = project.add_midi_clip_with(track, at, length, name, notes) else { return Err(no_such("track", track.0, "")) };
    if project.track(track).is_some_and(|t| !t.has_instrument()) {
        work.warnings.push("This track has no instrument, so the notes make no sound until the user gives it one in Wren.".into());
    }
    Ok((json!({ "item": item.0, "notes": list.len() }), i64::try_from(item.0).ok()))
}

fn effect_owner(project: &Project, args: &Args) -> Result<(Option<TrackId>, FxId), Failure> {
    let fx = FxId(id(args, "effect"));
    project.fx_owner(fx).map(|owner| (owner, fx)).ok_or_else(|| no_such("effect", fx.0, "project.read with parts [\"effects\"] lists them."))
}

fn effect_slot<'a>(project: &'a mut Project, args: &Args) -> Result<&'a mut ld_core::FxSlot, Failure> {
    let (_, fx) = effect_owner(project, args)?;
    project.fx_slot_mut(fx).ok_or_else(|| no_such("effect", fx.0, ""))
}

/// Settings as the effect keeps them: checked against its own ranges.
fn settings(spec: &ld_dsp::EffectSpec, given: &Value) -> Result<BTreeMap<String, f32>, Failure> {
    let Some(given) = given.as_object() else {
        return Err(Failure::new("bad_value", "settings must be an object, such as {\"ratio\": 4}."));
    };
    let mut out = BTreeMap::new();
    for (key, value) in given {
        let Some(param) = spec.params.iter().find(|p| p.id == key) else {
            let names: Vec<&str> = spec.params.iter().map(|p| p.id).collect();
            return Err(Failure::new("bad_value", format!("{} has no setting {key:?}. It has: {}.", spec.name, names.join(", "))));
        };
        let fits = |why: String| Failure::new("bad_value", format!("{}: {key} {why}", spec.name)).with("setting", key.as_str());
        let number = match param.scale {
            ld_dsp::Scale::Toggle => f32::from(u8::from(value.as_bool().ok_or_else(|| fits("is true or false.".into()))?)),
            ld_dsp::Scale::Choice(options) => {
                let found = value.as_str().and_then(|v| options.iter().position(|o| o.eq_ignore_ascii_case(v)));
                found.ok_or_else(|| fits(format!("is one of {}.", options.join(", "))))? as f32
            }
            _ => value
                .as_f64()
                .map(|v| v as f32)
                .filter(|v| (param.min..=param.max).contains(v))
                .ok_or_else(|| fits(format!("is a number from {} to {} ({}).", param.min, param.max, param.unit)))?,
        };
        out.insert(key.clone(), number);
    }
    Ok(out)
}

fn effect_add(project: &mut Project, args: &Args) -> Done {
    let owner = match (args.has("track"), args.flag("master").unwrap_or(false)) {
        (true, false) => Some(track_of(project, args)?),
        (false, true) => None,
        _ => return Err(Failure::new("bad_value", "effect.add needs either track or \"master\": true, not both.")),
    };
    let spec = ld_dsp::find(args.text("kind").unwrap_or_default()).filter(|s| !s.instrument).ok_or_else(|| Failure::new("bad_value", "That is not a built-in effect."))?;
    let mut params = spec.new_params();
    if let Some(given) = args.get("settings") {
        params.extend(settings(spec, given)?);
    }
    let id = project.add_fx(owner, spec.kind, params).ok_or_else(|| Failure::new("not_found", "There is no such track."))?;
    Ok((json!({ "effect": id.0 }), i64::try_from(id.0).ok()))
}

fn effect_set(project: &mut Project, args: &Args) -> Done {
    let slot = effect_slot(project, args)?;
    if Project::is_plugin_kind(&slot.kind) {
        return Err(Failure::new("use_plugin_set", "This is a plugin. Its settings are the user's to change in its window."));
    }
    let spec = ld_dsp::find(&slot.kind).ok_or_else(|| Failure::new("bad_value", "This effect has no settings Wren knows."))?;
    let changes = settings(spec, args.get("settings").unwrap_or(&Value::Null))?;
    slot.params.extend(changes);
    let shown = read::effect_settings(slot);
    Ok((json!({ "effect": slot.id.0, "settings": shown }), None))
}
