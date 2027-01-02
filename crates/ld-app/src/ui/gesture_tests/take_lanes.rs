//! Takes beyond comping one track: tracks recorded together, items turned into
//! takes, a take edited in its own lane, and crossfades that dragging alone
//! did not make.

use super::*;
use ld_core::COMP_CROSSFADE;

/// A menu line, with or without a shortcut beside it.
fn line(h: &Harness, text: &str) -> Pos2 {
    let found = [h.widgets(text), h.widgets(&format!("{text} "))].concat();
    *found.first().unwrap_or_else(|| panic!("no line {text:?}"))
}

/// The name of the file that plays on track `row` at `time`.
fn heard(h: &Harness, row: usize, time: f64) -> String {
    let project = &h.app.session.project;
    let clips = &project.tracks[row].clips;
    let clip = clips.iter().filter(|c| c.start <= time && c.end() > time).last().expect("something plays");
    let media = clip.source.media().expect("audio");
    project.media(media).unwrap().name.clone()
}

/// Records on both tracks at once, twice, over 3 to 5 seconds.
fn recorded_twice_together(h: &mut Harness, first: TrackId, second: TrackId) {
    for round in 1..=2 {
        for (name, track) in [("a", first), ("b", second)] {
            let file = PathBuf::from(format!("C:\\wren-test\\{name}{round}.wav"));
            h.app.session.place_take(file, 2.0, 1, RATE, track, 3.0, None, &[]).unwrap();
        }
    }
    h.app.view.takes_open.extend([first, second]);
    h.settle();
}

#[test]
fn tracks_recorded_together_are_comped_together_as_one_step() {
    let (mut h, first, second, _) = Harness::new();
    h.ctx.enable_accesskit();
    recorded_twice_together(&mut h, first, second);
    assert_eq!((heard(&h, 0, 4.0).as_str(), heard(&h, 1, 4.0).as_str()), ("a2", "b2"));
    assert_eq!(h.app.session.project.take_group(first), [first, second]);

    // The first round is in the second lane of the first track.
    h.drag(take_point(&h, 3.5, 0, 1), take_point(&h, 4.5, 0, 1));
    assert_eq!((heard(&h, 0, 4.0).as_str(), heard(&h, 1, 4.0).as_str()), ("a1", "b1"));
    assert_eq!(heard(&h, 1, 4.8), "b2");
    assert_eq!(h.app.session.undo_label(), Some("Comp takes"));
    h.ctrl(Key::Z);
    assert_eq!((heard(&h, 0, 4.0).as_str(), heard(&h, 1, 4.0).as_str()), ("a2", "b2"), "both in one step");

    // On its own, the second track is left alone.
    h.right_click(take_point(&h, 4.0, 1, 0));
    h.click(line(&h, "Comp this track on its own"));
    assert_eq!(h.app.session.project.take_group(second), [second]);
    h.click(take_point(&h, 4.0, 0, 1));
    assert_eq!((heard(&h, 0, 4.0).as_str(), heard(&h, 1, 4.0).as_str()), ("a1", "b2"));
}

#[test]
fn items_are_turned_into_takes_from_their_menu() {
    let (mut h, first, _, a) = Harness::new();
    h.ctx.enable_accesskit();
    let media = h.app.session.project.add_media("C:\\wren-test\\other.wav".into(), 8.0, 1, RATE);
    let b = h.app.session.project.add_audio_clip(first, media, 3.0).unwrap();
    h.app.session.project.trim_clip_end(b, 5.0);
    h.app.session.checkpoint();
    h.settle();
    h.click(h.at(2.5, 0, BODY));
    h.click_with(h.at(4.0, 0, TOP + 0.05), Modifiers::COMMAND);
    assert_eq!(h.app.session.selection.len(), 2);
    h.right_click(h.at(2.5, 0, BODY));
    h.click(line(&h, "Turn into takes"));
    let track = &h.app.session.project.tracks[0];
    assert_eq!(track.takes.len(), 2);
    assert_eq!(heard(&h, 0, 4.0), "tone", "the first plays");
    assert!(h.app.view.takes_open.contains(&first), "the takes are shown");
    assert_eq!(h.app.session.undo_label(), Some("Turn into takes"));
    h.ctrl(Key::Z);
    let track = &h.app.session.project.tracks[0];
    assert!(track.takes.is_empty() && track.clips.len() == 2);
    assert!(h.app.session.project.clip(a).is_some());
}

#[test]
fn a_take_is_moved_trimmed_split_and_deleted_in_its_lane() {
    let (mut h, first, _, _) = Harness::new();
    h.ctx.enable_accesskit();
    let file = PathBuf::from("C:\\wren-test\\tone.wav");
    h.app.session.place_take(file, 2.0, 1, RATE, first, 3.0, None, &[]).unwrap();
    h.app.view.takes_open.insert(first);
    h.settle();
    let comp = h.app.session.project.tracks[0].clips.clone();
    let take = |h: &Harness| h.app.session.project.tracks[0].takes[1].clips.clone();
    assert_eq!(take(&h).len(), 1);

    // Alt moves the take, on the grid.
    h.drag_with(take_point(&h, 4.0, 0, 1), take_point(&h, 6.0, 0, 1), Modifiers::ALT);
    close(take(&h)[0].start, 5.0, 1e-9);
    assert_eq!(h.app.session.undo_label(), Some("Move take"));
    assert_eq!(h.app.session.project.tracks[0].clips, comp, "what plays stays");

    // Its edge trims it.
    let edge = Pos2::new(h.app.view.x(7.0) - 2.0, take_point(&h, 6.0, 0, 1).y);
    h.drag(edge, Pos2::new(h.app.view.x(6.0), edge.y));
    close(take(&h)[0].end(), 6.0, 1e-9);
    assert_eq!(h.app.session.undo_label(), Some("Trim take"));

    // Split where it was clicked, then delete one part.
    h.right_click(take_point(&h, 5.5, 0, 1));
    h.click(line(&h, "Split here"));
    assert_eq!(take(&h).len(), 2);
    close(take(&h)[1].start, 5.5, 1e-9);
    h.right_click(take_point(&h, 5.75, 0, 1));
    h.click(line(&h, "Delete this part"));
    assert_eq!(take(&h).len(), 1);
    close(take(&h)[0].end(), 5.5, 1e-9);
    assert_eq!(h.app.session.project.tracks[0].clips, comp, "what plays stays");
    h.ctrl(Key::Z);
    assert_eq!(take(&h).len(), 2);
}

#[test]
fn an_item_dropped_inside_another_crossfades_at_both_ends() {
    let (mut h, first, _, a) = Harness::new();
    let b = add_item(&mut h, first, 8.0);
    h.drag(h.at(8.5, 0, BODY), h.at(3.5, 0, BODY));
    close(h.clip(b).start, 3.0, 1e-9);
    let clips = h.clips_on(0);
    assert_eq!(clips.len(), 3, "the outer item is cut round it");
    close(h.clip(a).end(), 3.0 + COMP_CROSSFADE, 1e-9);
    close(h.clip(b).fade_in, COMP_CROSSFADE, 1e-9);
    h.ctrl(Key::Z);
    assert_eq!(h.clips_on(0).len(), 2, "one step takes it all back");
    close(h.clip(a).end(), 6.0, 1e-9);
}

#[test]
fn overlaps_already_there_are_crossfaded_from_the_edit_menu() {
    let (mut h, first, _, a) = Harness::new();
    h.ctx.enable_accesskit();
    let media = h.app.session.project.media[0].id;
    let b = h.app.session.project.add_audio_clip(first, media, 5.0).unwrap();
    h.app.session.project.trim_clip_end(b, 7.0);
    h.app.session.checkpoint();
    h.settle();
    h.click(line(&h, "Edit"));
    h.settle();
    h.click(line(&h, "Crossfade overlapping items X"));
    close(h.clip(a).fade_out, 1.0, 1e-9);
    close(h.clip(b).fade_in, 1.0, 1e-9);
    assert_eq!(h.app.session.undo_label(), Some("Crossfade overlaps"));
}
