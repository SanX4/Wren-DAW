//! Screenshot presets for takes, keys, sends, the practice song and plugin
//! lanes: `--show NAME` and the script's `show NAME`. `ui-test` builds only,
//! as the rest of the screenshot code.

use super::{App, dialogs};
use ld_core::{AutoTarget, KeyFrom, TrackId};
use ld_vst::{ParamInfo, Taper, Unit};

/// What a plugin might say of its settings, for the picture of its lanes.
static SETTINGS: [ParamInfo; 4] = [
    ParamInfo { id: "drive", name: "Drive", min: 0.0, max: 10.0, default: 5.0, unit: Unit::None, taper: Taper::Linear, choices: &[] },
    ParamInfo { id: "cutoff", name: "Cutoff", min: 20.0, max: 20_000.0, default: 2_000.0, unit: Unit::Hz, taper: Taper::Log, choices: &[] },
    ParamInfo { id: "mode", name: "Mode", min: 0.0, max: 2.0, default: 0.0, unit: Unit::Choice, taper: Taper::Linear, choices: &["Clean", "Crunch", "Lead"] },
    ParamInfo { id: "mix", name: "Mix", min: 0.0, max: 100.0, default: 100.0, unit: Unit::Percent, taper: Taper::Linear, choices: &[] },
];

/// The first two tracks, made if the project has fewer.
fn two_tracks(app: &mut App) -> (TrackId, TrackId) {
    while app.session.project.tracks.len() < 2 {
        app.session.project.add_track("Bass");
    }
    (app.session.project.tracks[0].id, app.session.project.tracks[1].id)
}

/// A made-up take: plucked notes, two a second.
fn pretend_take(track: TrackId, seconds: f64) -> ld_engine::record::LiveTake {
    let rate = 48_000;
    let samples: Vec<f32> = (0..(seconds * f64::from(rate)) as u32)
        .map(|n| {
            let t = f64::from(n) / f64::from(rate);
            let hz = [110.0, 165.0, 220.0, 330.0][(t * 2.0) as usize % 4];
            ((t * hz * std::f64::consts::TAU).sin() * 0.8 * (-(t * 2.0).fract() * 4.0).exp()) as f32
        })
        .collect();
    let mut peaks = ld_media::LivePeaks::new(1);
    peaks.push(&samples, 1, &[0]);
    let path = std::path::PathBuf::from(format!("take-{}.wav", track.0));
    ld_engine::record::LiveTake { track, path, sample_rate: rate, peaks: std::sync::Arc::new(std::sync::Mutex::new(peaks)) }
}

/// Shows preset `name`. False if it is not one of these.
pub(super) fn show(app: &mut App, name: &str) -> bool {
    match name {
        // The first track's items turned into takes, with their lanes open.
        "take-lanes" => {
            let (first, _) = two_tracks(app);
            let clips: Vec<_> = app.session.project.track(first).map(|t| t.clips.iter().map(|c| c.id).collect()).unwrap_or_default();
            app.session.project.make_takes(first, &clips);
            app.view.takes_open.insert(first);
        }
        // A recording under way on the first track, and one just stopped and
        // still being read back on the second.
        // The sidebar, with something in every part of it.
        "sidebar-track" | "sidebar-item" | "sidebar-song" => {
            let (first, second) = two_tracks(app);
            app.session.add_effect(Some(first), "eq");
            app.session.add_effect(Some(first), "compressor");
            app.session.project.add_send(first, second);
            super::automation::toggle(app, Some(first), &ld_core::AutoTarget::Volume);
            app.session.selected_track = Some(first);
            app.fx_window = None;
            let item = app.session.project.tracks.iter().flat_map(|t| &t.clips).find(|c| !c.is_midi()).map(|c| c.id);
            match (name, item) {
                ("sidebar-item", Some(clip)) => super::inspector::open_item(app, clip),
                ("sidebar-song", _) => {
                    app.show_tempo = true;
                    app.session.project.put_tempo_change(16.0, 90.0);
                    app.session.project.put_tempo_change(32.0, 140.0);
                    app.session.project.set_tempo_gradual(1, true);
                    app.session.project.put_signature_change(5, ld_core::TimeSignature { numerator: 3, denominator: 4 });
                    super::inspector::open(app, super::inspector::Tab::Song);
                }
                _ => super::inspector::open(app, super::inspector::Tab::Track),
            }
        }
        "recording" => {
            let (first, second) = two_tracks(app);
            app.session.project.track_mut(first).unwrap().armed = true;
            app.recording_from = Some(2.0);
            app.session.cursor = 9.0;
            app.live = super::live_takes::Live { takes: vec![pretend_take(first, 6.9), pretend_take(second, 4.0)], start: 2.0, ..Default::default() };
        }
        // The same round a loop, half-way into the second time.
        "recording-loop" => {
            let (first, _) = two_tracks(app);
            app.session.project.track_mut(first).unwrap().armed = true;
            app.recording_from = Some(3.0);
            app.recording_loop = Some((2.0, 10.0));
            app.session.cursor = 6.0;
            app.live =
                super::live_takes::Live { takes: vec![pretend_take(first, 11.0)], start: 3.0, looped: Some((2.0, 10.0)), ..Default::default() };
        }
        // A gate on the second track keyed by the first after its fader.
        "keys" => {
            let (first, second) = two_tracks(app);
            let project = &mut app.session.project;
            let Some(gate) = project.add_fx(Some(second), "gate", Default::default()) else { return true };
            project.set_fx_sidechain(gate, Some(first));
            project.set_key_from(gate, KeyFrom::AfterFader);
            app.fx_window = Some(Some(second));
            app.fx_selected = Some(gate);
        }
        // A send with a pan, in the mixer.
        "send-pan" => {
            let (first, second) = two_tracks(app);
            app.session.project.add_send(first, second);
            if let Some(send) = app.session.project.send_mut(first, second) {
                send.pan = -0.45;
            }
            app.show_mixer = true;
        }
        // After `show song`: a file dropped on the Practice screen asks.
        "keep-loops" => {
            app.session.project.add_song_loop();
            app.session.project.add_song_loop();
            app.dialog = Some(dialogs::Dialog::KeepLoops(r"C:\Songs\Night drive (live).wav".into()));
        }
        // A plugin's panel with its settings, and two of their lanes.
        "plugin-lanes" => {
            let (first, _) = two_tracks(app);
            let project = &mut app.session.project;
            let Some(fx) = project.add_fx(Some(first), "vst3:screenshot", Default::default()) else { return true };
            if let Some(slot) = project.fx_slot_mut(fx) {
                slot.name = Some("Amp Room".into());
            }
            let cutoff = AutoTarget::Param { fx, param: "cutoff".into() };
            for (time, value) in [(0.5, 0.3), (2.0, 0.8), (3.5, 0.45), (5.0, 0.9)] {
                project.add_auto_point(Some(first), &cutoff, time, value);
            }
            let mode = AutoTarget::Param { fx, param: "mode".into() };
            for (time, value) in [(0.0, 0.0), (2.5, 0.5), (4.5, 1.0)] {
                project.add_auto_point(Some(first), &mode, time, value);
            }
            project.set_auto_steps(Some(first), &mode);
            app.view.plugin_settings.insert(fx, ("Amp Room".into(), &SETTINGS));
            app.fx_window = Some(Some(first));
            app.fx_selected = Some(fx);
        }
        _ => return false,
    }
    true
}
