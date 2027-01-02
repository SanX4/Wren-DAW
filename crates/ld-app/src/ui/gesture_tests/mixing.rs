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
fn selected_tracks_are_named_together_and_as_many_are_inserted() {
    let (mut h, [first, _, third]) = three_with_two_selected();
    let names = |h: &Harness| h.app.session.project.tracks.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
    h.right_click(head(&h, 0));
    h.settle();
    h.click(h.widgets("Rename 2 tracks")[0]);
    assert_eq!(h.app.renaming.as_ref().map(|(id, _)| *id), Some(first));
    h.app.renaming = Some((first, "Guitar".to_string()));
    h.settle();
    h.key(Key::Enter);
    assert_eq!(names(&h), ["Guitar 1", "Guitar 2", "C"]);
    assert_eq!(h.app.session.undo_label(), Some("Rename tracks"));
    h.ctrl(Key::Z);
    assert_eq!(names(&h), ["A", "B", "C"]);

    h.right_click(head(&h, 0));
    h.settle();
    h.click(h.widgets("Insert 2 tracks below")[0]);
    let order: Vec<TrackId> = h.app.session.project.tracks.iter().map(|t| t.id).collect();
    assert_eq!(order.len(), 5);
    assert_eq!(order[4], third, "below the last of them");
    assert_eq!(h.app.session.selected_tracks(), [order[2], order[3]].into(), "and now chosen");
    h.ctrl(Key::Z);
    assert_eq!(names(&h), ["A", "B", "C"], "one step");
}

#[test]
fn lanes_open_on_every_selected_track_and_a_line_is_copied_to_them() {
    let (mut h, [first, second, third]) = three_with_two_selected();
    h.app.session.project.add_auto_point(Some(first), &AutoTarget::Pan, 1.0, 0.9);
    h.app.session.checkpoint();
    h.right_click(head(&h, 0));
    h.settle();
    h.click(h.widgets("Automation")[0]);
    h.settle();
    h.click(h.widgets("Mute")[0]);
    h.key(Key::Escape);
    h.key(Key::Escape);
    h.settle();
    let lanes = |h: &Harness, row: usize| h.app.view.auto_lanes(row).to_vec();
    assert_eq!(lanes(&h, 0), [AutoTarget::Pan, AutoTarget::Mute]);
    assert_eq!(lanes(&h, 1), [AutoTarget::Mute]);
    assert!(lanes(&h, 2).is_empty());

    let pan = Pos2::new(h.app.view.x(7.0), h.app.view.auto_top(0, 0) + 10.0);
    h.right_click(pan);
    h.settle();
    h.click(h.widgets("Copy the line to the other selected track")[0]);
    h.settle();
    let points = |h: &Harness, id: TrackId| h.app.session.project.envelope(Some(id), &AutoTarget::Pan).map(|e| e.points.clone());
    assert!(points(&h, first).is_some());
    assert_eq!(points(&h, second), points(&h, first));
    assert_eq!(points(&h, third), None);
    h.ctrl(Key::Z);
    assert_eq!(points(&h, second), None);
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
    let shown = |h: &Harness, row: usize| -> Vec<(TrackId, ClipId)> {
        let drawn = super::super::arrange::drawn_items(&h.app.view, &h.app.session.project, row);
        drawn.into_iter().map(|(track, clip, _)| (track.id, clip.id)).collect()
    };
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
    let (above, below) = (strip_of(&h, clip), strip_of(&h, deep));
    assert!(above.x_range().intersects(below.x_range()), "they play at the same time");
    assert!(above.bottom() <= below.top(), "{above:?} and {below:?}");
    let (top, bottom) = (h.app.view.row_top(0), h.app.view.row_top(0) + h.app.view.track_height);
    assert!(above.top() >= top && below.bottom() <= bottom, "both within the folder's lane");

    // One track with items has the lane to itself, as an ordinary track does.
    h.app.session.project.remove_clip(deep);
    assert!(strip_of(&h, clip).height() > h.app.view.track_height - 5.0);
}

/// Folder B, closed, with track A (an item from 2 s to 6 s) and track Inner
/// (the same) in it, and track Beside after it. Gives A, Inner, Beside and the
/// two items.
fn closed_folder() -> (Harness, [TrackId; 3], [ClipId; 2]) {
    let (mut h, first, second, clip) = Harness::new();
    h.app.session.project.set_folder(second, true);
    h.app.session.project.place_track(first, Some(second), None);
    let inner = h.app.session.project.add_track("Inner");
    h.app.session.project.place_track(inner, Some(second), None);
    let beside = h.app.session.project.add_track("Beside");
    let deep = add_item(&mut h, inner, 2.0);
    h.app.session.project.trim_clip_end(deep, 6.0);
    h.app.session.project.set_collapsed(second, true);
    h.app.session.selection.clear();
    h.app.session.checkpoint();
    h.settle();
    (h, [first, inner, beside], [clip, deep])
}

/// Where an item in the first track's lane, a folder's, is drawn.
fn strip_of(h: &Harness, item: ClipId) -> egui::Rect {
    let drawn = super::super::arrange::drawn_items(&h.app.view, &h.app.session.project, 0);
    drawn.into_iter().find(|(_, clip, _)| clip.id == item).unwrap().2
}

/// A place in an item's strip of the closed folder's lane.
fn in_strip(h: &Harness, item: ClipId, time: f64) -> Pos2 {
    let rect = strip_of(h, item);
    Pos2::new(h.app.view.x(time), rect.top() + rect.height() * 0.6)
}

fn place_of(h: &Harness, item: ClipId) -> (TrackId, f64, f64) {
    let (row, index) = h.app.session.project.locate_clip(item).unwrap();
    let track = &h.app.session.project.tracks[row];
    (track.id, track.clips[index].start, track.clips[index].end())
}

#[test]
fn an_item_in_a_closed_folder_is_picked_moved_and_trimmed_on_its_own_track() {
    let (mut h, [first, inner, _], [clip, deep]) = closed_folder();
    h.click(in_strip(&h, deep, 3.0));
    assert!(h.app.session.selection.contains(&deep) && !h.app.session.selection.contains(&clip));
    h.click(in_strip(&h, clip, 3.0));
    assert!(h.app.session.selection.contains(&clip) && !h.app.session.selection.contains(&deep));

    let end = place_of(&h, deep).2;
    h.drag(in_strip(&h, deep, 3.0), in_strip(&h, deep, 4.0));
    let (track, start, _) = place_of(&h, deep);
    assert_eq!(track, inner, "it stays on its track");
    close(start, 3.0, 1.0e-6);
    // Up into the strip of another track of the folder: only the time counts.
    h.drag(in_strip(&h, deep, 4.0), in_strip(&h, clip, 5.0));
    assert_eq!(place_of(&h, deep).0, inner);
    assert_eq!(place_of(&h, clip).0, first);
    h.ctrl(Key::Z);
    h.ctrl(Key::Z);
    close(place_of(&h, deep).1, 2.0, 1.0e-6);

    let edge = in_strip(&h, deep, end) - Vec2::new(2.0, 0.0);
    h.drag(edge, in_strip(&h, deep, end - 1.0));
    close(place_of(&h, deep).2, end - 1.0, 1.0e-6);
}

#[test]
fn an_item_is_dragged_out_of_a_closed_folder_and_a_box_reaches_into_it() {
    let (mut h, [_, inner, beside], [clip, deep]) = closed_folder();
    // The track after the folder is the fourth, and the second that shows.
    let below = Pos2::new(h.app.view.x(3.0), h.app.view.row_top(3) + h.app.view.track_height * BODY);
    h.drag(in_strip(&h, deep, 3.0), below);
    assert_eq!(place_of(&h, deep).0, beside);
    h.ctrl(Key::Z);
    assert_eq!(place_of(&h, deep).0, inner);

    let from = Pos2::new(h.app.view.x(1.0), h.app.view.row_top(0) + 1.0);
    h.drag(from, in_strip(&h, clip, 2.5));
    assert!(h.app.session.selection.contains(&clip) && !h.app.session.selection.contains(&deep), "only the strip it touches");
    h.drag(from, in_strip(&h, deep, 2.5));
    assert!(h.app.session.selection.contains(&clip) && h.app.session.selection.contains(&deep));
}

#[test]
fn a_low_strip_has_no_hidden_handles() {
    let (mut h, .., [clip, deep]) = closed_folder();
    h.app.view.track_height = 40.0;
    h.settle();
    // Where the volume and the fades of an item in a lane of its own are.
    let rect = strip_of(&h, deep);
    let top = Pos2::new(h.app.view.x(4.0), rect.top() + 2.0);
    h.drag(top, top + Vec2::new(0.0, 14.0));
    assert_eq!(h.app.session.project.clip(deep).unwrap().gain_db, h.app.session.project.clip(clip).unwrap().gain_db);
    let corner = Pos2::new(rect.left() + 6.0, rect.top() + 2.0);
    h.drag(corner, corner + Vec2::new(40.0, 0.0));
    assert_eq!(h.app.session.project.clip(deep).unwrap().fade_in, 0.0);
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
