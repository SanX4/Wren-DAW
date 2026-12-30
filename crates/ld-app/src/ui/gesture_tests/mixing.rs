//! The transport's pause, and what is done to several selected tracks at once:
//! their buttons, pan, faders, menu and dragging. Folders that are closed, in
//! the lanes and in the mixer.

use super::*;

/// The widget showing `text` in the track list on track `row`.
fn in_row(h: &Harness, text: &str, row: usize) -> Pos2 {
    let (top, bottom) = (h.app.view.row_top(row), h.app.view.row_top(row) + h.app.view.track_height);
    let lanes = h.app.view.lanes_rect().left();
    h.widgets(text)
        .into_iter()
        .find(|p| p.x < lanes && (top..bottom).contains(&p.y))
        .unwrap_or_else(|| panic!("no {text:?} on track {row}"))
}

/// The widgets showing `text` in the mixer, below the lanes.
fn in_mixer(h: &Harness, text: &str) -> Vec<Pos2> {
    let bottom = h.app.view.lanes().bottom();
    h.widgets(text).into_iter().filter(|p| p.y > bottom).collect()
}

/// Two tracks selected out of three, with the screen reader's view on.
fn three_with_two_selected() -> (Harness, [TrackId; 3]) {
    let (mut h, first, second, _) = Harness::new();
    let third = h.app.session.project.add_track("C");
    h.app.session.checkpoint();
    h.ctx.enable_accesskit();
    h.app.session.select_tracks([first, second].into(), Some(first));
    h.settle();
    (h, [first, second, third])
}

#[test]
fn enter_pauses_where_the_song_is_and_plays_on_from_there() {
    let (mut h, ..) = Harness::new();
    h.app.session.cursor = 2.5;
    h.key(Key::Space);
    run(&mut h, 30);
    let at = h.app.position();
    assert!(at > 2.9, "{at}");
    h.key(Key::Enter);
    assert!(!h.app.playing);
    let paused = h.app.session.cursor;
    assert!((at..at + 0.25).contains(&paused), "paused at {paused}, the song was at {at}");
    close(h.app.position(), paused, 1.0e-9);

    // Enter again plays on from there, and Space still goes back to where
    // that started.
    h.key(Key::Enter);
    assert!(h.app.playing);
    run(&mut h, 20);
    assert!(h.app.position() > paused + 0.1);
    h.key(Key::Space);
    assert!(!h.app.playing);
    close(h.app.session.cursor, paused, 1.0e-9);

    // A recording paused stops there too.
    h.app.session.cursor = 1.0;
    h.app.play();
    h.app.recording_from = Some(1.0);
    run(&mut h, 30);
    h.key(Key::Enter);
    assert!(!h.app.playing && h.app.recording_from.is_none());
    assert!(h.app.session.cursor > 1.2, "{}", h.app.session.cursor);
}

#[test]
fn mute_solo_arm_and_pan_change_every_selected_track_as_one_step() {
    let (mut h, [first, second, third]) = three_with_two_selected();
    let track = |h: &Harness, id: TrackId| h.app.session.project.track(id).unwrap().clone();

    h.click(in_row(&h, "M", 1));
    assert!(track(&h, first).mute && track(&h, second).mute);
    assert!(!track(&h, third).mute);
    assert_eq!(h.app.session.undo_label(), Some("Mute tracks"));
    h.ctrl(Key::Z);
    assert!(!track(&h, first).mute && !track(&h, second).mute, "one step");

    h.click(in_row(&h, "S", 0));
    assert!(track(&h, first).solo && track(&h, second).solo);
    h.click(in_row(&h, "S", 0));
    assert!(!track(&h, first).solo && !track(&h, second).solo);

    // A track that is not selected changes by itself.
    h.click(in_row(&h, "M", 2));
    assert!(track(&h, third).mute && !track(&h, first).mute);

    h.click(in_row(&h, "R", 0));
    assert!(track(&h, first).armed && track(&h, second).armed && !track(&h, third).armed);
    h.click(in_row(&h, "R", 1));
    assert!(!track(&h, first).armed && !track(&h, second).armed);

    let knob = in_row(&h, "Pan", 1);
    h.drag(knob, knob + Vec2::new(0.0, -20.0));
    let (a, b) = (track(&h, first).pan, track(&h, second).pan);
    assert!(b > 0.1, "panned to {b}");
    assert_eq!(a, b, "both moved by the same amount");
    assert_eq!(track(&h, third).pan, 0.0);
    assert_eq!(h.app.session.undo_label(), Some("Pan of several tracks"));
    h.ctrl(Key::Z);
    assert_eq!((track(&h, first).pan, track(&h, second).pan), (0.0, 0.0));
}

#[test]
fn a_mixer_fader_moves_every_selected_track() {
    let (mut h, [first, second, third]) = three_with_two_selected();
    h.app.session.project.track_mut(second).unwrap().volume_db = -6.0;
    h.app.session.checkpoint();
    h.app.show_mixer = true;
    h.settle();
    let faders = in_mixer(&h, "Volume");
    assert_eq!(faders.len(), 4, "the master and three tracks");
    let volume = |h: &Harness, id: TrackId| h.app.session.project.track(id).unwrap().volume_db;
    // The strips are in the order of the tracks, after the master.
    h.drag(faders[2], faders[2] + Vec2::new(0.0, 30.0));
    let by = volume(&h, second) + 6.0;
    assert!(by < -1.0, "turned down by {by}");
    close(f64::from(volume(&h, first)), f64::from(by), 1.0e-3);
    assert_eq!(volume(&h, third), 0.0);
    assert_eq!(h.app.session.undo_label(), Some("Volume of several tracks"));

    // An unselected one moves by itself.
    h.drag(faders[3], faders[3] + Vec2::new(0.0, 30.0));
    assert!(volume(&h, third) < 0.0);
    close(f64::from(volume(&h, first)), f64::from(by), 1.0e-3);
}

#[test]
fn a_group_let_go_at_the_bottom_comes_back_in_balance() {
    let (mut h, [first, second, _]) = three_with_two_selected();
    h.app.session.project.track_mut(second).unwrap().volume_db = -6.0;
    h.app.session.checkpoint();
    h.settle();
    let volume = |h: &Harness, id: TrackId| h.app.session.project.track(id).unwrap().volume_db;
    h.drag(fader_at(&h, 1, 0.5), fader_at(&h, 1, -0.5));
    assert_eq!((volume(&h, first), volume(&h, second)), (ld_core::MIN_VOLUME_DB, ld_core::MIN_VOLUME_DB));

    h.drag(fader_at(&h, 0, 0.1), fader_at(&h, 0, 0.4));
    let (a, b) = (volume(&h, first), volume(&h, second));
    assert!(a > ld_core::MIN_VOLUME_DB + 10.0, "raised to {a}");
    close(f64::from(a - b), 6.0, 1.0e-3);
}

#[test]
fn the_track_menu_works_on_every_selected_track() {
    let (mut h, [first, second, third]) = three_with_two_selected();
    h.right_click(head(&h, 0));
    let folder = h.widgets("Folder")[0];
    h.frame(vec![Event::PointerMoved(folder)]);
    h.settle();
    h.click(h.widgets("Put in a new folder")[0]);
    let project = &h.app.session.project;
    let made = project.parent(first).expect("in a folder");
    assert_eq!(project.children(Some(made)), [first, second]);
    assert_eq!(project.parent(third), None);
    assert_eq!(h.app.session.undo_label(), Some("New folder"));
    h.ctrl(Key::Z);

    h.app.session.select_tracks([first, second].into(), Some(first));
    // A menu line with no shortcut ends in a space.
    choose(&mut h, "Track", "Delete 2 selected tracks ");
    let left: Vec<TrackId> = h.app.session.project.tracks.iter().map(|t| t.id).collect();
    assert_eq!(left, [third]);
    assert_eq!(h.app.session.undo_label(), Some("Delete tracks"));
    h.ctrl(Key::Z);
    assert_eq!(h.app.session.project.tracks.len(), 3, "one step");
}

#[test]
fn selected_tracks_are_dragged_together() {
    let (mut h, first, second, _) = Harness::new();
    let third = h.app.session.project.add_track("C");
    let folder = h.app.session.project.add_track("D");
    h.app.session.project.set_folder(folder, true);
    h.app.session.checkpoint();
    h.app.session.select_tracks([first, third].into(), Some(first));
    h.settle();
    let panel_left = h.app.view.lanes_rect().left() - super::super::arrange::PANEL_WIDTH;
    let grab = Pos2::new(panel_left + 27.0, h.app.view.row_top(2) + 24.0);
    let onto = Pos2::new(panel_left + 120.0, h.app.view.row_top(3) + h.app.view.track_height * 0.5);
    h.drag(grab, onto);
    let project = &h.app.session.project;
    assert_eq!(project.tracks.iter().map(|t| t.id).collect::<Vec<_>>(), [second, folder, first, third]);
    assert_eq!(project.children(Some(folder)), [first, third]);
    assert_eq!(h.app.session.undo_label(), Some("Move tracks"));
    h.ctrl(Key::Z);
    assert_eq!(h.app.session.project.tracks[0].id, first, "one step");
}

#[test]
fn a_closed_folder_shows_the_items_of_its_tracks_in_its_lane() {
    let (mut h, first, second, clip) = Harness::new();
    h.app.session.project.set_folder(second, true);
    h.app.session.project.place_track(first, Some(second), None);
    let inner = h.app.session.project.add_track("Inner");
    h.app.session.project.place_track(inner, Some(second), None);
    let deep = add_item(&mut h, inner, 9.0);
    h.settle();
    let shown = |h: &Harness, row: usize| super::super::arrange::lane_items(&h.app.session.project, row);
    assert!(shown(&h, 0).is_empty(), "an open folder shows only its own");
    h.app.session.project.set_collapsed(second, true);
    h.settle();
    assert_eq!(shown(&h, 0), [(first, clip), (inner, deep)]);
    assert_eq!(shown(&h, 1), [(first, clip)], "a hidden track keeps its own");
}

#[test]
fn tracks_in_a_closed_folder_do_not_cover_each_other() {
    let (mut h, first, second, clip) = Harness::new();
    h.app.session.project.set_folder(second, true);
    h.app.session.project.place_track(first, Some(second), None);
    let inner = h.app.session.project.add_track("Inner");
    h.app.session.project.place_track(inner, Some(second), None);
    let deep = add_item(&mut h, inner, 2.0);
    h.app.session.project.set_collapsed(second, true);
    h.settle();
    let place = |h: &Harness, row: usize, item: ClipId| super::super::arrange::lane_item_rect(&h.app.view, &h.app.session.project, row, item).unwrap();
    let (above, below) = (place(&h, 0, clip), place(&h, 0, deep));
    assert!(above.x_range().intersects(below.x_range()), "they play at the same time");
    assert!(above.bottom() <= below.top(), "{above:?} and {below:?}");
    let (top, bottom) = (h.app.view.row_top(0), h.app.view.row_top(0) + h.app.view.track_height);
    assert!(above.top() >= top && below.bottom() <= bottom, "both within the folder's lane");

    // One track with items has the lane to itself, as an ordinary track does.
    h.app.session.project.remove_clip(deep);
    assert!(place(&h, 0, clip).height() > h.app.view.track_height - 5.0);
}

#[test]
fn the_mixer_folds_a_closed_folder() {
    let (mut h, first, second, _) = Harness::new();
    h.app.session.project.set_folder(second, true);
    h.app.session.project.place_track(first, Some(second), None);
    h.app.session.checkpoint();
    h.app.show_mixer = true;
    h.ctx.enable_accesskit();
    h.settle();
    assert_eq!(in_mixer(&h, "Volume").len(), 3);
    let arrow = in_mixer(&h, "Close the folder (1 track inside)");
    assert_eq!(arrow.len(), 1);
    h.click(arrow[0]);
    assert!(h.app.session.project.track(second).unwrap().collapsed);
    assert_eq!(in_mixer(&h, "Volume").len(), 2, "the master and the folder");
    h.click(in_mixer(&h, "Open the folder (1 track inside)")[0]);
    assert_eq!(in_mixer(&h, "Volume").len(), 3);
}

#[test]
fn play_counts_in_first_and_then_the_song_starts_where_it_stood() {
    let (mut h, ..) = Harness::new();
    let counting = |h: &Harness| h.app.audio.controller.as_ref().unwrap().counting_in();
    // Off, playing starts at once, as it always has.
    h.key(Key::Space);
    run(&mut h, 10);
    assert!(counting(&h).is_none() && h.app.position() > 0.05);
    h.key(Key::Space);

    // One bar at 120 BPM: two seconds, 120 frames.
    h.app.settings.count_in_bars = 1;
    h.app.session.cursor = 2.5;
    h.settle();
    for key in [Key::Space, Key::Enter] {
        h.loudest = 0.0;
        h.key(key);
        run(&mut h, 40);
        assert!(h.app.playing && counting(&h).is_some_and(|beat| beat >= 2), "{key:?} counts: {:?}", counting(&h));
        close(h.app.position(), 2.5, 1.0e-9);
        assert!(h.loudest > 0.1, "the clicks are heard with the metronome off");
        run(&mut h, 110);
        assert!(counting(&h).is_none() && h.app.position() > 2.6, "then the song plays: {}", h.app.position());
        h.key(Key::Space);
        close(h.app.session.cursor, 2.5, 1.0e-9);
        run(&mut h, 5);
    }

    // Stopped while it counts.
    h.key(Key::Space);
    run(&mut h, 20);
    h.key(Key::Space);
    run(&mut h, 5);
    assert!(!h.app.playing && counting(&h).is_none());
    close(h.app.session.cursor, 2.5, 1.0e-9);

    // The loops of the Practice screen keep a tempo of their own.
    h.ctrl(Key::P);
    h.app.play();
    run(&mut h, 10);
    assert!(counting(&h).is_none() && h.app.position() > 2.5);
}
