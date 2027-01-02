//! Lanes for a plugin's settings: shown from the plugin's panel, drawn under
//! the track, kept with their names when the plugin is not running, and
//! written from the plugin's window while playing. No plugin is loaded: the
//! settings a running plugin would give are put in place by hand.

use super::*;
use ld_core::FxId;
use ld_vst::{ParamInfo, Taper, Unit};

static SETTINGS: [ParamInfo; 3] = [
    ParamInfo { id: "mix", name: "Mix", min: 0.0, max: 100.0, default: 100.0, unit: Unit::Percent, taper: Taper::Linear, choices: &[] },
    ParamInfo { id: "cutoff", name: "Cutoff", min: 0.0, max: 2.0, default: 1.0, unit: Unit::None, taper: Taper::Linear, choices: &[] },
    ParamInfo { id: "mode", name: "Mode", min: 0.0, max: 2.0, default: 0.0, unit: Unit::Choice, taper: Taper::Linear, choices: &["A", "B", "C"] },
];

/// A plugin on the first track whose settings are known, as when it runs.
fn with_plugin(h: &mut Harness, track: TrackId) -> FxId {
    let fx = h.app.session.project.add_fx(Some(track), "vst3:tester", Default::default()).unwrap();
    h.app.session.project.fx_slot_mut(fx).unwrap().name = Some("Tester".into());
    h.app.session.checkpoint();
    h.app.view.plugin_settings.insert(fx, ("Tester".into(), &SETTINGS));
    fx
}

#[test]
fn a_plugins_settings_get_lanes_from_its_panel() {
    let (mut h, first, ..) = Harness::new();
    let fx = with_plugin(&mut h, first);
    h.ctx.enable_accesskit();
    h.app.fx_window = Some(Some(first));
    h.app.fx_selected = Some(fx);
    h.settle();
    // The panel's chips come last: one for each setting.
    let all = h.widgets("A");
    assert!(all.len() >= 3);
    let chips = &all[all.len() - 3..];
    let rows: Vec<f32> = chips.iter().map(|c| c.y).collect();
    assert!(rows[0] < rows[1] && rows[1] < rows[2], "{rows:?}");
    h.click(chips[1]);
    h.settle();
    let cutoff = AutoTarget::Param { fx, param: "cutoff".into() };
    let shown = super::super::automation::visible(&h.app.view.auto_shown, &h.app.view.auto_hidden, &h.app.session.project, Some(first), &h.app.view.plugin_settings);
    assert_eq!(shown, vec![cutoff.clone()], "only the lane asked for");
    assert_eq!(super::super::automation::name(&h.app.session.project, Some(first), &cutoff, &h.app.view.plugin_settings), "Tester: Cutoff");
    h.app.fx_window = None;
    h.settle();
    h.click(auto_point(&h, 2.0, 0, 0, 0.75));
    let envelope = h.app.session.project.envelope(Some(first), &cutoff).expect("a point is drawn in the lane");
    assert!((envelope.points[0].value - 0.75).abs() < 0.05, "{:?}", envelope.points);
    assert!(h.app.session.project.needs_format_7());
}

#[test]
fn a_message_does_not_cover_the_effect_window() {
    let (mut h, first, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.report_error("Something went wrong.");
    h.settle();
    let dock = h.widgets("Record idea")[0].y;
    let above_dock = h.widgets("Something went wrong.")[0].y;
    assert!((dock - 100.0..dock).contains(&above_dock), "{above_dock} over the dock at {dock}");
    h.app.fx_window = Some(Some(first));
    h.settle();
    let title = h.widgets("Close").into_iter().map(|p| p.y).fold(0.0, f32::max);
    let beside_window = h.widgets("Something went wrong.")[0].y;
    assert!(beside_window < title - 30.0, "{beside_window} above the window's title at {title}");
}

#[test]
fn a_list_setting_of_a_plugin_goes_in_steps() {
    let (mut h, first, ..) = Harness::new();
    let fx = with_plugin(&mut h, first);
    let mode = AutoTarget::Param { fx, param: "mode".into() };
    h.app.view.auto_shown.insert((Some(first), mode.clone()));
    h.settle();
    h.click(auto_point(&h, 2.0, 0, 0, 0.6));
    let envelope = h.app.session.project.envelope(Some(first), &mode).expect("a point");
    assert!(envelope.steps, "a list goes in steps");
    assert_eq!(envelope.points[0].value, 0.5, "the middle of three choices");
}

#[test]
fn a_plugins_lane_stays_with_its_name_when_the_plugin_is_not_running() {
    let (mut h, first, ..) = Harness::new();
    let fx = with_plugin(&mut h, first);
    let cutoff = AutoTarget::Param { fx, param: "cutoff".into() };
    h.app.session.project.add_auto_point(Some(first), &cutoff, 1.0, 0.5).unwrap();
    h.settle();
    // The plugin stops: what it said of its settings is kept.
    h.settle();
    let names = |h: &Harness| super::super::automation::name(&h.app.session.project, Some(first), &cutoff, &h.app.view.plugin_settings);
    assert_eq!(names(&h), "Tester: Cutoff");
    // Never loaded in this session: the lane is there under the setting's id.
    h.app.view.plugin_settings.clear();
    h.settle();
    let shown = super::super::automation::visible(&h.app.view.auto_shown, &h.app.view.auto_hidden, &h.app.session.project, Some(first), &h.app.view.plugin_settings);
    assert_eq!(shown, vec![cutoff.clone()]);
    assert_eq!(names(&h), "Tester: cutoff");
}

#[test]
fn settings_moved_in_a_plugins_window_while_writing_go_into_their_lanes() {
    let (mut h, first, ..) = Harness::new();
    let fx = with_plugin(&mut h, first);
    let cutoff = AutoTarget::Param { fx, param: "cutoff".into() };
    // Not writing: the plugin keeps the change, and no lane is made.
    super::super::plugin_lanes::write(&mut h.app, fx, "cutoff", 1.5);
    assert!(h.app.session.project.envelope(Some(first), &cutoff).is_none());
    h.app.auto_write = true;
    h.settle();
    h.key(Key::Space);
    run(&mut h, 5);
    for value in [0.5, 1.0, 1.5] {
        super::super::plugin_lanes::write(&mut h.app, fx, "cutoff", value);
        run(&mut h, 5);
    }
    h.key(Key::Space);
    run(&mut h, 3);
    let envelope = h.app.session.project.envelope(Some(first), &cutoff).expect("written");
    let heights: Vec<f32> = envelope.points.iter().map(|p| p.value).collect();
    assert!(heights.contains(&0.25) && heights.contains(&0.75), "{heights:?}");
    assert_eq!(h.app.session.undo_label(), Some("Record automation"));
}
