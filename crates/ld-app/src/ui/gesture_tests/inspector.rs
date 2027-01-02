//! The sidebar beside the lanes: it shows what was clicked last, stays as it
//! was left, and gives way in a small window.

use super::super::inspector::{self, Tab};
use super::super::toolbar;
use super::*;

/// The sidebar open, with the screen reader's view on.
fn with_sidebar() -> (Harness, TrackId, TrackId, ClipId) {
    let (mut h, first, second, clip) = Harness::new();
    h.ctx.enable_accesskit();
    inspector::toggle(&mut h.app);
    slid(&mut h);
    (h, first, second, clip)
}

/// Waits until the sidebar has slid open or closed.
fn slid(h: &mut Harness) {
    for _ in 0..40 {
        h.frame(Vec::new());
    }
}

/// The widget showing `text` in the sidebar.
#[track_caller]
fn in_sidebar(h: &Harness, text: &str) -> Pos2 {
    let edge = h.app.view.lanes().right();
    let found = h.widgets(text).into_iter().find(|p| p.x > edge && p.y > 54.0);
    found.unwrap_or_else(|| panic!("no {text:?} in the sidebar"))
}

#[test]
fn the_sidebar_shows_what_was_clicked_last() {
    let (mut h, first, second, clip) = with_sidebar();
    h.click(h.at(3.0, 0, BODY));
    assert_eq!(h.app.inspector.tab, Tab::Item);
    h.click(head(&h, 1));
    h.settle();
    assert_eq!((h.app.inspector.tab, h.app.session.selected_track), (Tab::Track, Some(second)));

    // The song's settings are about no track or item, so they stay.
    h.click(in_sidebar(&h, "Song"));
    h.click(h.at(3.0, 0, BODY));
    h.settle();
    assert_eq!((h.app.inspector.tab, h.app.session.selected_track), (Tab::Song, Some(first)));
    assert!(h.app.session.selection.contains(&clip));
}

#[test]
fn the_sidebar_takes_its_room_from_the_lanes_and_is_remembered() {
    let (mut h, ..) = with_sidebar();
    let beside = h.app.view.lanes().right();
    assert!(h.app.settings.layout.inspector);
    h.click(in_sidebar(&h, "Hide the sidebar"));
    slid(&mut h);
    assert!(!h.app.settings.layout.inspector);
    assert!(h.app.view.lanes().right() > beside + 250.0);
}

#[test]
fn a_small_window_leaves_the_sidebar_out_until_it_is_asked_for() {
    let (mut h, _, _, clip) = with_sidebar();
    h.window = SMALLEST;
    slid(&mut h);
    assert!(!inspector::is_shown(&h.app));
    let wide = h.app.view.lanes().right();

    h.double_click(h.at(3.0, 0, BODY));
    slid(&mut h);
    assert!(inspector::is_shown(&h.app) && h.app.inspector.tab == Tab::Item);
    assert!(h.app.view.lanes().right() < wide);
    assert!(h.app.session.selection.contains(&clip));

    // Closed there, it is still open in a large window.
    inspector::toggle(&mut h.app);
    h.window = WINDOW;
    slid(&mut h);
    assert!(inspector::is_shown(&h.app));
}

#[test]
fn a_track_is_armed_and_sent_from_the_sidebar() {
    let (mut h, first, second, _) = with_sidebar();
    h.click(head(&h, 0));
    h.settle();
    h.click(in_sidebar(&h, "Arm for recording"));
    assert!(h.app.session.project.track(first).unwrap().armed);

    h.click(in_sidebar(&h, "Add send"));
    h.settle();
    let line = h.widgets("B").into_iter().max_by(|a, b| a.x.total_cmp(&b.x)).expect("the other track");
    h.click(line);
    h.settle();
    assert!(h.app.session.project.send(first, second).is_some());
    h.click(in_sidebar(&h, "Remove send"));
    assert!(h.app.session.project.send(first, second).is_none());
    h.ctrl(Key::Z);
    assert!(h.app.session.project.send(first, second).is_some(), "one step");
}

#[test]
fn an_effect_in_the_sidebar_is_switched_off_and_opened() {
    let (mut h, first, ..) = with_sidebar();
    let slot = h.app.session.add_effect(Some(first), "gain").expect("added");
    h.app.session.selected_track = Some(first);
    h.settle();
    let bypassed = |h: &Harness| h.app.session.project.track(first).unwrap().fx[0].bypass;
    h.click(in_sidebar(&h, "Gain on"));
    assert!(bypassed(&h) && h.app.fx_window.is_none());
    h.click(in_sidebar(&h, "Gain"));
    assert_eq!((h.app.fx_window, h.app.fx_selected), (Some(Some(first)), Some(slot)));
}

#[test]
fn a_tempo_change_is_added_at_the_cursor_from_the_song_tab() {
    let (mut h, ..) = with_sidebar();
    h.app.session.cursor = 4.0;
    h.click(in_sidebar(&h, "Song"));
    h.settle();
    let of_song = |h: &Harness, text: &str| {
        let row = in_sidebar(h, "At cursor").y;
        let found = h.widgets(text).into_iter().find(|p| p.x > h.app.view.lanes().right() && (p.y - row).abs() < 20.0);
        found.unwrap_or_else(|| panic!("no {text:?} beside At cursor"))
    };
    h.click(of_song(&h, "Tempo"));
    let changes = &h.app.session.project.tempo_changes;
    assert_eq!(changes.len(), 1);
    close(changes[0].quarters, 8.0, 1.0e-9);
    assert!(h.app.show_tempo, "the lane shows what was added");
    h.ctrl(Key::Z);
    assert!(h.app.session.project.tempo_changes.is_empty());

    // Two seconds into the third bar, which the nearest bar line begins.
    h.settle();
    h.click(of_song(&h, "Signature"));
    assert_eq!(h.app.session.project.signature_changes.iter().map(|c| c.bar).collect::<Vec<_>>(), [2]);
}

#[test]
fn the_dock_fits_in_every_window_whatever_is_on() {
    let (mut h, ..) = with_sidebar();
    for (width, height) in [(1360.0, 820.0), (1300.0, 800.0), (1212.0, 700.0), (1180.0, 700.0), (1040.0, 700.0), (900.0, 560.0)] {
        for (sidebar, recording, writing) in [(true, false, false), (true, true, true), (false, false, false), (false, true, true)] {
            h.window = Vec2::new(width, height);
            h.app.recording_from = recording.then_some(0.0);
            h.app.auto_write = writing;
            slid(&mut h);
            if inspector::is_shown(&h.app) != sidebar {
                inspector::toggle(&mut h.app);
                slid(&mut h);
            }
            let dock = h.ctx.data(|d| d.get_temp::<f32>(toolbar::dock_width_id())).unwrap();
            // The lanes end this far from the end of the dock's row.
            let room = h.app.view.lanes().right() + 25.0;
            assert!(dock <= room - 8.0, "{width}, {sidebar} {recording} {writing}: {dock} in {room}");
        }
    }
    h.app.recording_from = None;
}

#[test]
fn the_tabs_and_the_screens_slide_from_one_to_the_next() {
    let (mut h, ..) = with_sidebar();
    assert!(!h.app.inspector.pages.turning());
    h.click(in_sidebar(&h, "Song"));
    assert!(h.app.inspector.pages.turning());
    slid(&mut h);
    assert!(!h.app.inspector.pages.turning());

    h.click(h.widgets("Practice")[0]);
    assert!(h.app.screens.turning() && !h.app.inspector.pages.turning());
    slid(&mut h);
    assert!(!h.app.screens.turning());
    // From the keyboard too, and the sidebar is there as it was left.
    h.ctrl(Key::P);
    assert!(h.app.screens.turning());
    slid(&mut h);
    assert!(!h.app.screens.turning() && !h.app.inspector.pages.turning());
}
