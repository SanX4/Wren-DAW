//! The keys of commands that are otherwise in a menu, the dock or the sidebar.

use super::*;
use crate::ui::inspector::Tab;

fn shift(h: &mut Harness, key: Key) {
    h.key_with(key, Modifiers::SHIFT);
}

fn alt(h: &mut Harness, key: Key) {
    h.key_with(key, Modifiers::ALT);
}

#[test]
fn what_is_switched_on_in_the_dock_has_a_key() {
    let (mut h, ..) = Harness::new();
    h.key(Key::C);
    assert!(h.app.metronome);
    h.key(Key::P);
    assert!(h.app.punch);
    let snap = h.app.snap;
    alt(&mut h, Key::S);
    assert_eq!(h.app.snap, !snap);
    let follow = h.app.follow;
    shift(&mut h, Key::F);
    assert_eq!(h.app.follow, !follow);
    alt(&mut h, Key::T);
    assert!(h.app.show_tempo);
    // And off again.
    h.key(Key::C);
    h.key(Key::P);
    alt(&mut h, Key::T);
    assert!(!h.app.metronome && !h.app.punch && !h.app.show_tempo);
}

#[test]
fn the_count_in_comes_back_with_the_bars_it_had() {
    let (mut h, ..) = Harness::with_settings(Settings { count_in_bars: 2, ..Settings::default() });
    shift(&mut h, Key::C);
    assert_eq!(h.app.settings.count_in_bars, 0);
    shift(&mut h, Key::C);
    assert_eq!(h.app.settings.count_in_bars, 2);

    let (mut h, ..) = Harness::new();
    shift(&mut h, Key::C);
    assert_eq!(h.app.settings.count_in_bars, 1);
}

#[test]
fn tracks_are_switched_opened_and_deleted_from_the_keyboard() {
    let (mut h, first, second, _) = Harness::new();
    h.app.session.select_track(first, false);
    h.app.session.select_track(second, true);
    h.key(Key::F5);
    h.key(Key::F6);
    h.key(Key::F7);
    assert!(h.app.session.project.tracks.iter().all(|t| t.mute && t.solo && t.armed));
    h.key(Key::F5);
    assert!(h.app.session.project.tracks.iter().all(|t| !t.mute));

    h.key(Key::F);
    assert_eq!(h.app.fx_window, Some(Some(second)));
    h.key(Key::F);
    assert_eq!(h.app.fx_window, None);

    h.ctrl(Key::Delete);
    assert!(h.app.session.project.tracks.is_empty());
    h.ctrl(Key::Z);
    assert_eq!(h.app.session.project.tracks.len(), 2);
    // With no track selected it says what to do.
    h.app.session.select_tracks(Default::default(), None);
    h.key(Key::F5);
    assert!(h.app.status.as_ref().unwrap().0.contains("Select a track"));
}

#[test]
fn the_tempo_changes_at_the_cursor() {
    let (mut h, ..) = Harness::new();
    h.app.session.cursor = 4.0;
    shift(&mut h, Key::T);
    assert_eq!(h.app.session.project.tempo_changes.len(), 1);
    assert!(h.app.show_tempo);
    let ctx = h.ctx.clone();
    h.app.do_shortcut(Action::SignatureChange, &ctx);
    h.settle();
    assert_eq!(h.app.session.project.signature_changes.len(), 1);
    assert_eq!(h.app.inspector.tab, Tab::Song);
}

#[test]
fn items_are_changed_from_the_keyboard() {
    let (mut h, _, _, clip) = Harness::new();
    h.app.session.select_clip(clip, false);
    h.app.session.cursor = 4.0;
    shift(&mut h, Key::W);
    let marked = h.clip(clip).stretch_markers.clone();
    assert!(!marked.is_empty());
    // Outside the item there is nothing to mark.
    h.app.session.cursor = 20.0;
    shift(&mut h, Key::W);
    assert_eq!(h.clip(clip).stretch_markers, marked);

    // An audio item has no notes.
    h.key(Key::E);
    assert!(h.app.piano.is_none());
    let steps = h.app.session.undo_label().map(str::to_string);
    h.key(Key::X);
    assert_eq!(h.app.session.undo_label().map(str::to_string), steps, "nothing overlaps");

    let ctx = h.ctx.clone();
    h.app.do_shortcut(Action::TurnIntoTakes, &ctx);
    assert!(!h.app.session.project.tracks[0].takes.is_empty());
    h.app.session.select_clip(clip, false);
    h.app.session.project.tracks[0].clips.clear();
    h.app.do_shortcut(Action::TurnIntoTakes, &ctx);
    h.settle();
}

#[test]
fn the_sidebar_and_the_list_of_keys_open() {
    let (mut h, ..) = Harness::new();
    h.key(Key::F3);
    assert_eq!((h.app.show_inspector, h.app.inspector.tab), (true, Tab::Track));
    h.key(Key::F4);
    assert_eq!(h.app.inspector.tab, Tab::Song);
    h.key(Key::F1);
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Help)));
    h.key(Key::Escape);
    assert!(h.app.dialog.is_none());
}
