//! Lanes for the test plugin's "Gain": it is given each value at its place
//! inside the block, playing as the export does, inside Wren or in a helper,
//! and none of it counts as a change of the user's.

use super::*;
use ld_core::AutoTarget;
use ld_engine::{Controller, PLUGIN_GRID, Processor};

/// The gain rises from nothing to 1.0 over the 0.1 s an export takes: the lane
/// goes from the bottom to the middle of the setting's travel, 0 to 2.
fn automated(stored: Option<Blob>) -> Song {
    let mut song = song(stored);
    let track = song.project.tracks[0].id;
    let lane = AutoTarget::Param { fx: song.plugin, param: GAIN.into() };
    song.project.add_auto_point(Some(track), &lane, 0.0, 0.0).unwrap();
    song.project.add_auto_point(Some(track), &lane, 0.1, 0.5).unwrap();
    song
}

/// The gain the lane gives at a sample of the timeline: the plugin is given
/// the lane's value at each mark of the grid.
fn gain_at(sample: usize) -> f32 {
    let mark = sample - sample % PLUGIN_GRID;
    mark as f32 / 4_800.0
}

/// The reported delay is cut from the front of an export.
fn assert_follows_lane(output: &[f32]) {
    let source = source();
    assert_eq!(output.len(), source.len());
    for i in 0..source.len() - REPORTED_LATENCY {
        let at = i + REPORTED_LATENCY;
        let want = gain_at(at) * source[at];
        assert!((output[i] - want).abs() < 1.0e-5, "sample {i}: {} against {want}", output[i]);
    }
}

/// Plays the song in blocks of a length that is no multiple of the grid.
fn play(song: &Song, host: &mut PluginHost, controller: &mut Controller, processor: &mut Processor) -> Vec<f32> {
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), host));
    controller.seek(0.0);
    controller.play();
    let mut played = Vec::new();
    let mut block = (vec![0.0; 333], vec![0.0; 333]);
    while played.len() < source().len() + 1_000 {
        processor.process(&mut block.0, &mut block.1);
        played.extend_from_slice(&block.0);
    }
    played
}

/// Playing is late by the plugin's reported delay and starts with a short
/// fade-in; after that every sample is the export's.
fn assert_plays_as_exported(played: &[f32], exported: &[f32]) {
    for i in 1_000..exported.len() - REPORTED_LATENCY {
        let got = played[i + REPORTED_LATENCY];
        assert!((got - exported[i]).abs() < 1.0e-6, "sample {i}: playing {got} against the export {}", exported[i]);
    }
}

#[test]
fn a_lane_moves_a_vst3_setting_on_the_exact_sample() {
    let mut host = PluginHost::new(catalog());
    assert_follows_lane(&export(&automated(Some(settings(0.25))), &mut host));
}

#[cfg(windows)]
#[test]
fn a_lane_moves_a_setting_of_a_vst3_plugin_in_a_helper_too() {
    let mut host = PluginHost::new(catalog());
    host.set_helper(helper_program());
    let song = automated(Some(settings(0.25)));
    let exported = export(&song, &mut host);
    assert_follows_lane(&exported);
    let (mut controller, mut processor) = engine(SR);
    let played = play(&song, &mut host, &mut controller, &mut processor);
    assert!(host.helper_process_id(song.plugin).is_some());
    assert_plays_as_exported(&played, &exported);
}

#[test]
fn playing_an_automated_vst3_plugin_sounds_as_its_export() {
    let mut host = PluginHost::new(catalog());
    let song = automated(Some(settings(0.25)));
    let exported = export(&song, &mut host);
    let (mut controller, mut processor) = engine(SR);
    assert_plays_as_exported(&play(&song, &mut host, &mut controller, &mut processor), &exported);
    // A plugin made again keeps following its lane.
    host.restart(song.plugin);
    assert_plays_as_exported(&play(&song, &mut host, &mut controller, &mut processor), &exported);
}

#[test]
fn what_automation_moves_is_not_the_users_change() {
    let mut host = PluginHost::new(catalog());
    let mut song = automated(Some(settings(0.25)));
    let (mut controller, mut processor) = engine(SR);
    assert!(controller.update_with_plugins(&song.project, &song.library, LiveOptions::default(), &mut host));
    wait_for_settings();
    host.poll(&mut song.project);
    let before = song.project.clone();
    play(&song, &mut host, &mut controller, &mut processor);
    wait_for_settings();
    host.poll(&mut song.project);
    host.capture(&mut song.project);
    assert!(song.project.same_content(&before), "the project keeps the settings it had");
    assert!(host.take_user_changes().is_empty());
    assert_eq!(stored_value(&song.project.fx_slot(song.plugin).unwrap().state), 0.25);
}
