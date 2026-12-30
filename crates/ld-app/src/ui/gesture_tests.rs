//! Runs the real editor frame without a window and drives it with mouse and
//! keyboard events. The audio engine runs too, with the test in place of the
//! sound card.

use super::audio::Audio;
use super::shortcuts;
use super::{Action, App, autosave, dialogs};
use crate::session::Session;
use crate::settings::Settings;
use eframe::egui::{
    self, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, TouchPhase,
    Vec2, ViewportCommand, ViewportEvent, ViewportId,
};
use ld_core::persist::PendingTake;
use ld_core::time::Grid;
use ld_core::{AutoTarget, ClipId, Project, TrackId};
use ld_engine::{LoadedMedia, Processor, engine};
use ld_media::AudioData;
use std::path::PathBuf;
use std::time::{Duration, Instant};

mod mixing;

const RATE: u32 = 48_000;
const BLOCK: usize = 800;
const WINDOW: Vec2 = Vec2::new(1360.0, 820.0);
/// The smallest window Wren allows.
const SMALLEST: Vec2 = Vec2::new(900.0, 560.0);
/// A point on the clip that is clear of its handles and edges.
const BODY: f32 = 0.6;
/// A point just under the top edge: item volume and fade handles.
const TOP: f32 = 0.05;

struct Harness {
    ctx: egui::Context,
    app: App,
    processor: Processor,
    time: f64,
    /// Loudest sample the engine produced since the last reset.
    loudest: f32,
    /// What the last frame told screen readers, once that is switched on.
    access: Option<egui::accesskit::TreeUpdate>,
    /// How large the window is.
    window: Vec2,
    /// The last text put on the clipboard.
    copied: Option<String>,
}

impl Harness {
    /// Two tracks at 120 BPM. The first holds a clip from 2 s to 6 s, cut from
    /// an 8 s file.
    fn new() -> (Harness, TrackId, TrackId, ClipId) {
        Harness::with_settings(Settings::default())
    }

    fn with_settings(settings: Settings) -> (Harness, TrackId, TrackId, ClipId) {
        let tone: Vec<f32> = (0..RATE * 8)
            .map(|i| 0.25 * (i as f32 * 220.0 * std::f32::consts::TAU / RATE as f32).sin())
            .collect();
        let file = PathBuf::from("C:\\wren-test\\tone.wav");

        let mut project = Project::default();
        let first = project.add_track("A");
        let second = project.add_track("B");
        let media = project.add_media(file.clone(), 8.0, 1, RATE);
        let clip = project.add_audio_clip(first, media, 2.0).expect("clip");
        project.trim_clip_end(clip, 6.0);

        let ctx = egui::Context::default();
        let (controller, processor) = engine(RATE);
        let mut app = App::with_audio(&ctx, settings, Audio::detached(controller));
        app.audio.insert(file, LoadedMedia::new(AudioData::new(vec![tone], RATE), RATE));
        app.session = Session::open(project, None);

        let mut harness = Harness { ctx, app, processor, time: 0.0, loudest: 0.0, access: None, window: WINDOW, copied: None };
        harness.settle();
        (harness, first, second, clip)
    }

    /// One UI frame followed by one block of audio.
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.window)),
            time: Some(self.time),
            focused: true,
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.frame(ui));
        // There is no renderer to give the font texture to.
        output.textures_delta.clear();
        if let Some(update) = output.platform_output.accesskit_update.take() {
            self.access = Some(update);
        }
        for command in output.platform_output.commands.drain(..) {
            if let egui::OutputCommand::CopyText(text) = command {
                self.copied = Some(text);
            }
        }
        let (mut left, mut right) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        self.processor.process(&mut left, &mut right);
        self.loudest = left.iter().chain(&right).fold(self.loudest, |m, s| m.max(s.abs()));
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(Vec::new());
        }
    }

    /// The harness's own audio is not on disk, so a project opened from a file
    /// says that it is missing.
    fn close_missing_files(&mut self) {
        self.settle();
        assert!(matches!(self.app.dialog, Some(dialogs::Dialog::Missing(_))));
        self.key(Key::Escape);
        assert!(self.app.dialog.is_none());
    }

    fn button(pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) -> Event {
        Event::PointerButton { pos, button, pressed, modifiers }
    }

    fn click_with(&mut self, at: Pos2, modifiers: Modifiers) {
        // Long enough that this is not the second half of a double click.
        self.time += 1.0;
        self.frame(vec![Event::ModifiersChanged(modifiers), Event::PointerMoved(at)]);
        self.frame(vec![Self::button(at, PointerButton::Primary, true, modifiers)]);
        self.frame(vec![Self::button(at, PointerButton::Primary, false, modifiers)]);
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }

    fn click(&mut self, at: Pos2) {
        self.click_with(at, Modifiers::NONE);
    }

    fn right_click(&mut self, at: Pos2) {
        self.time += 1.0;
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![Self::button(at, PointerButton::Secondary, true, Modifiers::NONE)]);
        self.frame(vec![Self::button(at, PointerButton::Secondary, false, Modifiers::NONE)]);
        self.settle();
    }

    fn double_click(&mut self, at: Pos2) {
        self.time += 1.0;
        self.frame(vec![Event::PointerMoved(at)]);
        for _ in 0..2 {
            self.frame(vec![Self::button(at, PointerButton::Primary, true, Modifiers::NONE)]);
            self.frame(vec![Self::button(at, PointerButton::Primary, false, Modifiers::NONE)]);
        }
        self.settle();
    }

    fn drag_with(&mut self, from: Pos2, to: Pos2, modifiers: Modifiers) {
        self.time += 1.0;
        self.frame(vec![Event::ModifiersChanged(modifiers), Event::PointerMoved(from)]);
        self.frame(Vec::new());
        self.frame(vec![Self::button(from, PointerButton::Primary, true, modifiers)]);
        for step in 1..=8 {
            self.frame(vec![Event::PointerMoved(from + (to - from) * (step as f32 / 8.0))]);
        }
        self.frame(vec![Self::button(to, PointerButton::Primary, false, modifiers)]);
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        self.settle();
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.drag_with(from, to, Modifiers::NONE);
    }

    fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.frame(vec![Event::ModifiersChanged(modifiers), event(true)]);
        self.frame(vec![event(false), Event::ModifiersChanged(Modifiers::NONE)]);
        self.settle();
    }

    fn key(&mut self, key: Key) {
        self.key_with(key, Modifiers::NONE);
    }

    fn ctrl(&mut self, key: Key) {
        self.key_with(key, Modifiers::COMMAND);
    }

    /// The centres of the widgets showing `text`, left to right and then top
    /// to bottom, as the last frame described them for screen readers.
    fn widgets(&self, text: &str) -> Vec<Pos2> {
        let Some(update) = &self.access else { return Vec::new() };
        let mut found: Vec<Pos2> = update
            .nodes
            .iter()
            .filter(|(_, node)| node.label() == Some(text) || node.value() == Some(text))
            .filter_map(|(_, node)| node.bounds())
            .map(|b| Pos2::new(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
            .collect();
        found.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        found
    }

    /// The widget showing `text` that is closest below `anchor`, as in a list
    /// that opened there.
    fn below(&self, text: &str, anchor: Pos2) -> Pos2 {
        self.widgets(text)
            .into_iter()
            .filter(|p| p.y > anchor.y + 2.0)
            .min_by(|a, b| a.distance(anchor).total_cmp(&b.distance(anchor)))
            .unwrap_or_else(|| panic!("no {text:?} below {anchor:?}"))
    }

    fn at(&self, time: f64, row: usize, fraction: f32) -> Pos2 {
        self.app.view.point(time, row, fraction)
    }

    fn clip(&self, id: ClipId) -> ld_core::Clip {
        self.app.session.project.clip(id).expect("clip exists").clone()
    }

    fn clips_on(&self, row: usize) -> Vec<ld_core::Clip> {
        let mut clips = self.app.session.project.tracks[row].clips.clone();
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        clips
    }
}

#[track_caller]
fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!((actual - expected).abs() <= tolerance, "expected {expected}, got {actual}");
}

#[test]
fn dragging_an_item_moves_it_on_the_grid_as_one_undo_step() {
    let (mut h, _, _, clip) = Harness::new();
    h.drag(h.at(3.0, 0, BODY), h.at(5.07, 0, BODY));
    close(h.clip(clip).start, 4.0, 1.0e-9);
    close(h.clip(clip).length, 4.0, 1.0e-9);
    assert_eq!(h.app.session.undo_label(), Some("Move items"));

    h.ctrl(Key::Z);
    close(h.clip(clip).start, 2.0, 1.0e-9);
    assert_eq!(h.app.session.undo_label(), None, "the whole drag was a single step");
    h.ctrl(Key::Y);
    close(h.clip(clip).start, 4.0, 1.0e-9);
}

/// A second item on the first track, from 8 s to 12 s.
fn second_item(h: &mut Harness, track: TrackId) -> ClipId {
    let media = h.app.session.project.media[0].id;
    let clip = h.app.session.project.add_audio_clip(track, media, 8.0).expect("clip");
    h.app.session.project.trim_clip_end(clip, 12.0);
    h.settle();
    clip
}

#[test]
fn an_item_dragged_over_another_crossfades_with_it_as_one_undo_step() {
    let (mut h, first, _, a) = Harness::new();
    let b = second_item(&mut h, first);
    h.drag(h.at(9.0, 0, BODY), h.at(6.0, 0, BODY));
    close(h.clip(b).start, 5.0, 1.0e-9);
    close(h.clip(a).fade_out, 1.0, 1.0e-9);
    close(h.clip(b).fade_in, 1.0, 1.0e-9);

    h.ctrl(Key::Z);
    close(h.clip(b).start, 8.0, 1.0e-9);
    assert_eq!((h.clip(a).fade_out, h.clip(b).fade_in), (0.0, 0.0), "one step takes back the move and the fades");
}

#[test]
fn a_pasted_item_crossfades_with_the_one_it_lands_on() {
    let (mut h, first, _, a) = Harness::new();
    h.app.session.selection = [a].into();
    h.app.session.selected_track = Some(first);
    h.app.session.copy_selection();
    h.app.session.cursor = 5.0;
    h.frame(vec![Event::Paste(String::new())]);
    h.settle();
    let clips = h.clips_on(0);
    assert_eq!(clips.len(), 2);
    close(clips[0].fade_out, 1.0, 1.0e-9);
    close(clips[1].fade_in, 1.0, 1.0e-9);

    h.ctrl(Key::Z);
    assert_eq!(h.clips_on(0).len(), 1);
    assert_eq!(h.clip(a).fade_out, 0.0, "one step takes back the paste and the fades");
}

#[test]
fn crossfading_can_be_switched_off_in_the_options() {
    let (mut h, first, _, a) = Harness::new();
    let b = second_item(&mut h, first);
    h.ctx.enable_accesskit();
    h.settle();
    h.click(h.widgets("Options")[0]);
    h.settle();
    h.click(h.widgets("Crossfade overlapping items")[0]);
    h.settle();
    h.drag(h.at(9.0, 0, BODY), h.at(6.0, 0, BODY));
    close(h.clip(b).start, 5.0, 1.0e-9);
    assert_eq!((h.clip(a).fade_out, h.clip(b).fade_in), (0.0, 0.0));
    assert!(!h.app.settings.layout.crossfade, "and it is remembered");
}

#[test]
fn how_the_window_was_left_is_how_the_next_one_starts() {
    let (mut h, ..) = Harness::new();
    h.app.snap = false;
    h.app.grid = Grid::Bar;
    h.app.follow = false;
    h.app.show_mixer = false;
    h.app.view.track_height = 120.0;
    h.settle();

    let ctx = egui::Context::default();
    let (controller, _processor) = engine(RATE);
    let next = App::with_audio(&ctx, h.app.settings.clone(), Audio::detached(controller));
    assert_eq!((next.snap, next.grid, next.follow, next.show_mixer), (false, Grid::Bar, false, false));
    assert_eq!(next.view.track_height, 120.0);
}

#[test]
fn the_mixer_keeps_the_height_it_was_given() {
    let mut settings = Settings::default();
    settings.layout.mixer_height = 300.0;
    let (mut h, ..) = Harness::with_settings(settings);
    run(&mut h, 30);
    assert_eq!(h.app.settings.layout.mixer_height, 300.0, "it does not creep from one start to the next");

    let edge = Pos2::new(500.0, WINDOW.y - 300.0);
    h.drag(edge, edge - Vec2::new(0.0, 60.0));
    run(&mut h, 30);
    close(f64::from(h.app.settings.layout.mixer_height), 360.0, 3.0);
}

#[test]
fn the_smallest_window_shows_two_tracks_above_a_whole_mixer() {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.window = SMALLEST;
    run(&mut h, 30);
    // The transport starts some way above the middle of its "Record idea".
    let (second_ends, transport) = (h.at(1.0, 1, 1.0).y, h.widgets("Record idea")[0].y - 36.0);
    assert!(second_ends <= transport, "the second track ends at {second_ends}, the transport starts at {transport}");
    for name in ["Sends", "FX", "Master"] {
        let lowest = h.widgets(name).into_iter().map(|at| at.y).fold(0.0, f32::max);
        assert!(lowest > SMALLEST.y / 2.0 && lowest < SMALLEST.y - 30.0, "{name:?} in the mixer, at {lowest}");
    }
    assert_eq!(h.app.settings.layout.mixer_height, 238.0, "a small window does not change what was chosen");

    h.window = WINDOW;
    run(&mut h, 30);
    assert_eq!(h.app.settings.layout.mixer_height, 238.0);
    let edge = h.widgets("Sends").into_iter().map(|at| at.y).fold(0.0, f32::max);
    assert!(WINDOW.y - edge > 70.0, "and the mixer is as tall again: Sends at {edge}");
}

/// Where the take lanes are drawn: halfway down lane `lane` of track `row`.
fn take_point(h: &Harness, time: f64, row: usize, lane: usize) -> Pos2 {
    let view = &h.app.view;
    Pos2::new(view.x(time), view.lane_top(row, lane) + view.take_height() * 0.5)
}

/// Whether the comp plays the file aligned as the item from 2 s did (`true`)
/// or as the take recorded at 3 s, at `time`.
fn first_take_plays(h: &Harness, time: f64) -> bool {
    let clips = h.clips_on(0);
    let playing: Vec<_> = clips.iter().filter(|c| c.start <= time && c.end() > time).collect();
    assert_eq!(playing.len(), 1, "one clip at {time}: {clips:?}");
    (playing[0].start - playing[0].offset - 2.0).abs() < 1.0e-9
}

#[test]
fn takes_are_comped_by_dragging_or_clicking_in_their_lanes() {
    let (mut h, first, _, _) = Harness::new();
    let file = PathBuf::from("C:\\wren-test\\tone.wav");
    h.app.session.place_take(file, 2.0, 1, RATE, first, 3.0, None).unwrap();
    assert_eq!(h.app.session.project.tracks[0].takes.len(), 2);
    assert!(!first_take_plays(&h, 4.0), "the new take plays");
    h.app.view.takes_open.insert(first);
    h.settle();

    // Swiping across the first take brings it back there, on the grid.
    h.drag(take_point(&h, 3.55, 0, 0), take_point(&h, 4.45, 0, 0));
    assert!(first_take_plays(&h, 2.5) && first_take_plays(&h, 4.0));
    assert!(!first_take_plays(&h, 3.2) && !first_take_plays(&h, 4.8));
    assert_eq!(h.app.session.undo_label(), Some("Comp takes"));
    h.ctrl(Key::Z);
    assert!(!first_take_plays(&h, 4.0));
    assert_eq!(h.app.session.undo_label(), Some("Record"), "the swipe was one step");

    // A click plays the whole take under it.
    h.click(take_point(&h, 4.0, 0, 0));
    assert_eq!(h.clips_on(0).len(), 1);
    assert!(first_take_plays(&h, 4.0));
    // Clicks in an item's own row still do what they did.
    h.click(h.at(4.0, 0, BODY));
    assert_eq!(h.app.session.selection.len(), 1);

    // Hidden, the lanes give their room back to the tracks below.
    let below = h.app.view.row_top(1);
    h.app.view.takes_open.remove(&first);
    h.settle();
    assert!(h.app.view.row_top(1) < below);
}

/// Height `height` (0 at the bottom, 1 at the top) at `time` in automation
/// lane `lane` of track `row`.
fn auto_point(h: &Harness, time: f64, row: usize, lane: usize, height: f32) -> Pos2 {
    let view = &h.app.view;
    let (top, size, pad) = (view.auto_top(row, lane), view.take_height(), 5.0);
    Pos2::new(view.x(time), top + size - pad - height * (size - 2.0 * pad))
}

#[test]
fn automation_points_are_added_moved_and_deleted_in_their_lane() {
    let (mut h, first, _, _) = Harness::new();
    let below = h.app.view.row_top(1);
    h.app.view.auto_shown.insert((Some(first), AutoTarget::Pan));
    h.settle();
    assert_eq!(h.app.view.auto_lanes(0), [AutoTarget::Pan]);
    assert!(h.app.view.row_top(1) > below, "the lane makes room under its track");
    let points = |h: &Harness| -> Vec<(f64, f32)> {
        let envelope = h.app.session.project.envelope(Some(first), &AutoTarget::Pan);
        envelope.map(|e| e.points.iter().map(|p| (p.time, p.value)).collect()).unwrap_or_default()
    };

    // A click adds a point on the grid, at the height clicked: the top is left.
    h.click(auto_point(&h, 3.05, 0, 0, 1.0));
    let added = points(&h);
    assert_eq!(added.len(), 1);
    close(added[0].0, 3.0, 1e-9);
    close(f64::from(added[0].1), 1.0, 0.01);
    assert_eq!(h.app.session.undo_label(), Some("Add automation point"));

    // Dragging a point moves it, as one step.
    h.drag(auto_point(&h, 3.0, 0, 0, 1.0), auto_point(&h, 4.0, 0, 0, 0.5));
    let moved = points(&h);
    assert_eq!(moved.len(), 1);
    close(moved[0].0, 4.0, 1e-9);
    close(f64::from(moved[0].1), 0.5, 0.01);
    assert_eq!(h.app.session.undo_label(), Some("Move automation point"));

    // Dragging where there is none adds one and moves it.
    h.drag(auto_point(&h, 5.0, 0, 0, 0.2), auto_point(&h, 6.0, 0, 0, 0.0));
    let two = points(&h);
    assert_eq!(two.len(), 2);
    close(two[1].0, 6.0, 1e-9);
    assert_eq!(two[1].1, 0.0);

    // A right-click on a point deletes it.
    h.right_click(auto_point(&h, 6.0, 0, 0, 0.0));
    assert_eq!(points(&h).len(), 1);
    h.ctrl(Key::Z);
    assert_eq!(points(&h).len(), 2, "undo brings it back");

    // The pan knob moves the whole line: what is drawn at the top is still left.
    h.app.session.project.track_mut(first).unwrap().pan = 0.5;
    h.settle();
    h.click(auto_point(&h, 2.0, 0, 0, 1.0));
    close(f64::from(points(&h)[0].1), 1.0, 0.01);
    h.click(auto_point(&h, 1.0, 0, 0, 0.5));
    let centre = points(&h)[0].1;
    assert!((ld_core::lane_to_pan(centre) + 0.5).abs() < 0.02, "centre is the knob's 0.5 taken off: {centre}");

    // Clicks in the item's own row still select it.
    h.click(h.at(4.0, 0, BODY));
    assert_eq!(h.app.session.selection.len(), 1);

    // Hidden, the lane gives its room back but its points still play.
    let with_lane = h.app.view.row_top(1);
    super::automation::toggle(&mut h.app, Some(first), &AutoTarget::Pan);
    h.settle();
    assert!(h.app.view.row_top(1) < with_lane);
    assert!(!points(&h).is_empty());
}

#[test]
fn tracks_are_dragged_into_a_folder_which_closes_over_them() {
    let (mut h, first, second, clip) = Harness::new();
    h.app.session.project.set_folder(second, true);
    h.settle();
    let panel_left = h.app.view.lanes_rect().left() - super::arrange::PANEL_WIDTH;
    let height = h.app.view.track_height;

    // A track dragged by its name, or the dot before it, onto the middle of a
    // folder goes into it.
    let grab = Pos2::new(panel_left + 27.0, h.app.view.row_top(0) + 24.0);
    let onto = Pos2::new(panel_left + 120.0, h.app.view.row_top(1) + height * 0.5);
    h.drag(grab, onto);
    let project = &h.app.session.project;
    assert_eq!(project.tracks.iter().map(|t| t.id).collect::<Vec<_>>(), [second, first]);
    assert_eq!(project.track(first).unwrap().output, Some(second), "it plays into the folder");
    assert_eq!(h.app.view.depth(1), 1);
    assert_eq!(h.app.session.undo_label(), Some("Move track"));

    // The arrow closes the folder: the track inside takes no room.
    h.click(Pos2::new(panel_left + 29.0, h.app.view.row_top(0) + 22.0));
    assert!(h.app.session.project.track(second).unwrap().collapsed);
    assert!(h.app.view.is_hidden(1));
    assert_eq!(h.app.view.row_top(1), h.app.view.row_top(0) + height);
    assert_eq!(h.app.session.undo_label(), Some("Move track"), "closing a folder is not an undo step");
    // Nothing is drawn or clicked for the hidden track's item.
    h.click(Pos2::new(h.app.view.x(4.0), h.app.view.row_top(0) + height + 30.0));
    assert!(!h.app.session.selection.contains(&clip));

    h.ctrl(Key::Z);
    assert_eq!(h.app.session.project.tracks[0].id, first, "undo takes the track back out");
}

#[test]
fn shift_ignores_snap() {
    let (mut h, _, _, clip) = Harness::new();
    h.drag_with(h.at(3.0, 0, BODY), h.at(4.2, 0, BODY), Modifiers::SHIFT);
    close(h.clip(clip).start, 3.2, 0.03);
}

#[test]
fn items_move_between_tracks_but_not_before_the_start() {
    let (mut h, _, _, clip) = Harness::new();
    h.drag(h.at(5.0, 0, BODY), h.at(0.2, 1, BODY));
    assert!(h.clips_on(0).is_empty());
    assert_eq!(h.clips_on(1).len(), 1);
    close(h.clip(clip).start, 0.0, 1.0e-9);
}

#[test]
fn ctrl_drag_leaves_the_original_and_moves_a_copy() {
    let (mut h, _, _, clip) = Harness::new();
    h.drag_with(h.at(3.0, 0, BODY), h.at(9.0, 0, BODY), Modifiers::COMMAND);
    let clips = h.clips_on(0);
    assert_eq!(clips.len(), 2);
    close(h.clip(clip).start, 2.0, 1.0e-9);
    close(clips[1].start, 8.0, 1.0e-9);
}

#[test]
fn dragging_the_edges_trims() {
    let (mut h, _, _, clip) = Harness::new();
    let right = h.at(6.0, 0, BODY) - Vec2::new(2.0, 0.0);
    h.drag(right, h.at(5.0, 0, BODY));
    close(h.clip(clip).length, 3.0, 1.0e-9);

    let left = h.at(2.0, 0, BODY) + Vec2::new(2.0, 0.0);
    h.drag(left, h.at(3.0, 0, BODY));
    let trimmed = h.clip(clip);
    close(trimmed.start, 3.0, 1.0e-9);
    close(trimmed.offset, 1.0, 1.0e-9);
    close(trimmed.end(), 5.0, 1.0e-9);
}

#[test]
fn alt_dragging_the_right_edge_stretches_and_the_copy_is_made_in_the_background() {
    let (mut h, _, _, clip) = Harness::new();
    let right = h.at(6.0, 0, BODY) - Vec2::new(2.0, 0.0);
    h.drag_with(right, h.at(10.0, 0, BODY), Modifiers::ALT);
    let stretched = h.clip(clip);
    close(stretched.end(), 10.0, 1.0e-9);
    close(stretched.speed, 0.5, 1.0e-9);
    close(stretched.offset, 0.0, 1.0e-9);

    let path = h.app.session.project.media[0].path.clone();
    let began = Instant::now();
    while h.app.audio.library.for_clip(&path, &h.clip(clip)).is_none() {
        assert!(began.elapsed() < Duration::from_secs(20), "the stretched copy was not made");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
    let copy = h.app.audio.library.for_clip(&path, &h.clip(clip)).unwrap();
    assert_eq!(copy.audio.frames(), 16 * RATE as usize, "the whole 8 s file at half speed");
    assert_eq!(h.app.stretcher.busy(), 0);

    h.ctrl(Key::Z);
    close(h.clip(clip).speed, 1.0, 0.0);
    close(h.clip(clip).end(), 6.0, 1.0e-9);
    h.frame(Vec::new());
    assert_eq!(h.app.audio.library.stretched_count(), 0, "a copy no item plays is let go");
}

#[test]
fn fade_handles_item_volume_and_slip() {
    let (mut h, _, _, clip) = Harness::new();
    // An unused fade is grabbed in the item's top corner.
    h.drag(h.at(2.0, 0, TOP) + Vec2::new(4.0, 0.0), h.at(3.0, 0, TOP));
    close(h.clip(clip).fade_in, 1.0, 0.03);
    h.drag(h.at(6.0, 0, TOP) - Vec2::new(4.0, 0.0), h.at(5.5, 0, TOP));
    close(h.clip(clip).fade_out, 0.5, 0.03);

    // The top edge between the handles sets the item volume.
    let edge = h.at(4.0, 0, 0.04);
    h.drag(edge, edge + Vec2::new(0.0, 30.0));
    close(f64::from(h.clip(clip).gain_db), -6.0, 0.3);

    h.drag_with(h.at(4.0, 0, BODY), h.at(3.0, 0, BODY), Modifiers::ALT);
    let slipped = h.clip(clip);
    close(slipped.start, 2.0, 1.0e-9);
    close(slipped.offset, 1.0, 0.03);
}

#[test]
fn click_sets_the_cursor_then_split_delete_and_undo_work() {
    let (mut h, first, _, clip) = Harness::new();
    h.click(h.at(4.02, 0, BODY));
    close(h.app.session.cursor, 4.0, 1.0e-9);
    assert!(h.app.session.selection.contains(&clip));
    assert_eq!(h.app.session.selected_track, Some(first));

    h.key(Key::S);
    let halves = h.clips_on(0);
    assert_eq!(halves.len(), 2, "split at the cursor");
    close(halves[0].end(), 4.0, 1.0e-9);
    close(halves[1].offset, 2.0, 1.0e-9);

    h.click(h.at(5.0, 0, BODY));
    h.key(Key::Delete);
    assert_eq!(h.clips_on(0).len(), 1);
    h.ctrl(Key::Z);
    h.ctrl(Key::Z);
    assert_eq!(h.clips_on(0).len(), 1);
    close(h.clip(clip).length, 4.0, 1.0e-9);
}

#[test]
fn copy_paste_and_duplicate_shortcuts() {
    let (mut h, ..) = Harness::new();
    h.click(h.at(3.0, 0, BODY));
    h.ctrl(Key::D);
    assert_eq!(h.clips_on(0).len(), 2);

    h.ctrl(Key::A);
    // The platform layer sends these instead of key events.
    h.frame(vec![Event::Copy]);
    h.click(h.at(12.0, 1, BODY));
    h.frame(vec![Event::Paste("Wren clips".to_string())]);
    h.settle();
    let pasted = h.clips_on(1);
    assert_eq!(pasted.len(), 2, "pasted onto the selected track");
    close(pasted[0].start, 12.0, 1.0e-9);
}

#[test]
fn new_tracks_from_double_click_and_keyboard() {
    let (mut h, ..) = Harness::new();
    h.double_click(h.at(3.0, 2, BODY));
    assert_eq!(h.app.session.project.tracks.len(), 3);
    h.ctrl(Key::T);
    assert_eq!(h.app.session.project.tracks.len(), 4);
}

#[test]
fn double_clicking_an_item_opens_its_properties() {
    let (mut h, _, _, clip) = Harness::new();
    h.double_click(h.at(4.0, 0, BODY));
    assert_eq!(h.app.properties, Some(clip));
}

#[test]
fn dragging_the_ruler_selects_a_loop_and_escape_clears_it() {
    let (mut h, ..) = Harness::new();
    let ruler_y = h.app.view.lanes().top() - 12.0;
    let on_ruler = |h: &Harness, time| Pos2::new(h.app.view.x(time), ruler_y);
    h.drag(on_ruler(&h, 2.0), on_ruler(&h, 8.0));
    let region = h.app.session.project.loop_region.expect("loop region");
    close(region.start, 2.0, 1.0e-9);
    close(region.end, 8.0, 1.0e-9);

    h.key(Key::R);
    assert!(h.app.session.project.loop_enabled);
    h.key(Key::Escape);
    assert_eq!(h.app.session.project.loop_region, None);

    h.click(on_ruler(&h, 7.0));
    close(h.app.session.cursor, 7.0, 1.0e-9);
}

#[test]
fn the_wheel_zooms_around_the_pointer() {
    let (mut h, ..) = Harness::new();
    let at = h.at(5.0, 0, BODY);
    let zoom = h.app.view.zoom;
    h.frame(vec![Event::PointerMoved(at)]);
    h.frame(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: Vec2::new(0.0, 2.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    }]);
    h.settle();
    assert!(h.app.view.zoom > zoom);
    close(h.app.view.time(at.x), 5.0, 0.01);
}

#[test]
fn space_plays_the_project_through_the_engine_and_stops() {
    let (mut h, ..) = Harness::new();
    h.app.session.cursor = 2.5;
    h.loudest = 0.0;
    h.key(Key::Space);
    assert!(h.app.playing);
    for _ in 0..60 {
        h.frame(Vec::new());
    }
    let position = h.app.position();
    assert!(position > 3.3, "the playhead advanced to {position}");
    assert!(h.loudest > 0.1, "audio came out of the engine: {}", h.loudest);
    close(h.app.session.cursor, 2.5, 1.0e-9);

    h.key(Key::Space);
    assert!(!h.app.playing);
    close(h.app.position(), 2.5, 1.0e-9);

    // Space again plays from the same place.
    h.key(Key::Space);
    assert!(h.app.playing);
    let position = h.app.position();
    assert!((2.5..2.8).contains(&position), "played from the same place again, not from {position}");
}

/// Runs `frames` frames, a sixtieth of a second each.
fn run(h: &mut Harness, frames: usize) {
    for _ in 0..frames {
        h.frame(Vec::new());
    }
}

#[test]
fn stopping_goes_back_to_where_playing_started_or_was_sent_since() {
    let (mut h, ..) = Harness::new();
    // Round a loop too, from before it.
    h.app.session.set_loop(3.0, 3.5);
    h.app.session.project.loop_enabled = true;
    h.app.session.cursor = 2.75;
    h.app.play();
    run(&mut h, 90);
    assert!((3.0..3.6).contains(&h.app.position()), "round the loop: {}", h.app.position());
    h.key(Key::Space);
    close(h.app.session.cursor, 2.75, 1.0e-9);

    // A click in the timeline while playing starts from there anew.
    h.app.session.project.loop_enabled = false;
    h.app.play();
    run(&mut h, 20);
    h.click(h.at(5.0, 1, BODY));
    run(&mut h, 20);
    h.key(Key::Space);
    close(h.app.session.cursor, 5.0, 1.0e-9);

    // A right-click places the edit cursor but does not move the song.
    h.app.play();
    run(&mut h, 20);
    h.right_click(h.at(7.0, 1, BODY));
    h.key(Key::Escape);
    if h.app.playing {
        h.key(Key::Space);
    }
    close(h.app.session.cursor, 5.0, 1.0e-9);

    // Recording goes back to where it was started from, too.
    h.app.session.cursor = 1.5;
    h.app.play();
    h.app.recording_from = Some(1.5);
    run(&mut h, 60);
    h.key(Key::Space);
    assert!(!h.app.playing && h.app.recording_from.is_none());
    close(h.app.session.cursor, 1.5, 1.0e-9);
}

#[test]
fn stopping_brings_the_playhead_back_into_view_if_the_view_follows() {
    for follow in [true, false] {
        let (mut h, ..) = Harness::new();
        h.app.follow = follow;
        h.app.session.cursor = 1.0;
        h.app.play();
        run(&mut h, 5);
        h.app.view.scroll = 30.0;
        h.app.view.zoom = 400.0;
        // As it is once the song has gone on a few pages.
        let seen = |h: &Harness| h.app.view.lanes().x_range().contains(h.app.view.x(1.0));
        h.app.toggle_play();
        h.settle();
        assert_eq!(seen(&h), follow);
    }
}

/// Adds a short item to track `track` at `start`.
fn add_item(h: &mut Harness, track: TrackId, start: f64) -> ClipId {
    let media = h.app.session.project.media[0].id;
    let clip = h.app.session.project.add_audio_clip(track, media, start).unwrap();
    h.app.session.project.trim_clip_end(clip, start + 1.0);
    h.app.session.checkpoint();
    h.settle();
    clip
}

#[test]
fn a_box_from_empty_space_selects_items_which_then_move_together() {
    let (mut h, first, second, clip) = Harness::new();
    let near = add_item(&mut h, second, 3.0);
    let far = add_item(&mut h, second, 9.0);
    let notes = h.app.session.project.add_midi_clip(second, 5.0).unwrap();
    h.app.session.project.trim_clip_end(notes, 6.0);
    h.settle();
    let steps = h.app.session.undo_label().map(str::to_string);
    h.app.session.cursor = 0.5;

    // From the empty top left, down to the second track: what it touches.
    h.drag(h.at(1.0, 0, 0.3), h.at(5.5, 1, BODY));
    assert_eq!(h.app.session.selection, [clip, near, notes].into());
    assert_eq!(h.app.session.selected_track, Some(first), "the topmost one with an item");
    assert_eq!(h.app.session.project.loop_region, None, "the loop is marked in the ruler only");
    assert_eq!(h.app.session.undo_label().map(str::to_string), steps, "selecting is not an undo step");
    close(h.app.session.cursor, 0.5, 1.0e-9);

    // Dragging any of them moves them all, as one step.
    h.drag(h.at(3.5, 1, BODY), h.at(5.5, 1, BODY));
    let starts = |h: &Harness| [clip, near, notes, far].map(|c| h.clip(c).start);
    assert_eq!(starts(&h), [4.0, 5.0, 7.0, 9.0]);
    assert_eq!(h.app.session.undo_label(), Some("Move items"));
    // Left as far as the first can go: the spacing stays.
    h.drag(h.at(5.5, 1, BODY), h.at(0.1, 1, BODY));
    assert_eq!(starts(&h), [0.0, 1.0, 3.0, 9.0]);
    h.ctrl(Key::Z);
    h.ctrl(Key::Z);
    assert_eq!(starts(&h), [2.0, 3.0, 5.0, 9.0]);

    // Ctrl keeps what was selected, and a box over nothing selects nothing.
    h.drag_with(h.at(12.0, 1, 0.9), h.at(9.5, 1, 0.2), Modifiers::COMMAND);
    assert_eq!(h.app.session.selection, [clip, near, notes, far].into());
    h.drag(h.at(12.0, 0, BODY), h.at(14.0, 1, BODY));
    assert!(h.app.session.selection.is_empty());
}

#[test]
fn escape_calls_off_a_selection_being_drawn() {
    let (mut h, first, second, clip) = Harness::new();
    let near = add_item(&mut h, second, 3.0);
    h.app.session.set_loop(1.0, 2.0);
    h.app.session.selection = [near].into();
    let start = |h: &mut Harness, from: Pos2, to: Pos2| {
        h.time += 1.0;
        h.frame(vec![Event::PointerMoved(from)]);
        h.frame(vec![Harness::button(from, PointerButton::Primary, true, Modifiers::NONE)]);
        for step in 1..=4 {
            h.frame(vec![Event::PointerMoved(from + (to - from) * (step as f32 / 4.0))]);
        }
    };
    let (from, to) = (h.at(1.0, 0, 0.3), h.at(3.5, 0, BODY));
    start(&mut h, from, to);
    assert_eq!(h.app.session.selection, [clip].into());
    h.key(Key::Escape);
    assert_eq!(h.app.session.selection, [near].into());
    assert!(h.app.session.project.loop_region.is_some(), "the loop is left alone");
    h.frame(vec![Event::PointerMoved(h.at(3.0, 0, BODY))]);
    h.frame(vec![Harness::button(to, PointerButton::Primary, false, Modifiers::NONE)]);
    h.settle();
    assert_eq!(h.app.session.selection, [near].into());

    h.app.session.select_track(second, false);
    let (from, to) = (head(&h, 0), head(&h, 1));
    start(&mut h, from, to);
    assert_eq!(h.app.session.selected_tracks(), [first, second].into());
    h.key(Key::Escape);
    assert_eq!(h.app.session.selected_tracks(), [second].into());
    assert!(h.app.session.project.loop_region.is_some());
}

/// An empty part of the header of track `row`.
fn head(h: &Harness, row: usize) -> Pos2 {
    let left = h.app.view.lanes_rect().left() - super::arrange::PANEL_WIDTH;
    Pos2::new(left + 120.0, h.app.view.row_top(row) + h.app.view.track_height - 6.0)
}

/// The fader of track `row` in the track panel, as part of its length.
fn fader_at(h: &Harness, row: usize, part: f32) -> Pos2 {
    let left = h.app.view.lanes_rect().left() - super::arrange::PANEL_WIDTH;
    let top = h.app.view.row_top(row) + h.app.view.track_height * 0.5 + 16.0;
    Pos2::new(left + 30.0 + part * 90.0, top)
}

#[test]
fn a_drag_across_track_headers_selects_tracks_whose_faders_move_together() {
    let (mut h, first, second, _) = Harness::new();
    let third = h.app.session.project.add_track("C");
    let fourth = h.app.session.project.add_track("D");
    for (id, db) in [(first, 0.0), (second, -6.0), (third, -12.0), (fourth, -3.0)] {
        h.app.session.project.track_mut(id).unwrap().volume_db = db;
    }
    h.app.session.checkpoint();
    h.settle();
    let order: Vec<TrackId> = h.app.session.project.tracks.iter().map(|t| t.id).collect();
    let volumes = |h: &Harness| -> Vec<f32> { h.app.session.project.tracks.iter().map(|t| t.volume_db).collect() };
    let before = volumes(&h);

    h.drag(head(&h, 0), head(&h, 2));
    assert_eq!(h.app.session.selected_tracks(), [first, second, third].into());
    assert_eq!(h.app.session.selected_track, Some(first), "where the drag began");
    assert_eq!(h.app.session.project.tracks.iter().map(|t| t.id).collect::<Vec<_>>(), order, "none is moved");

    // One fader moves the three, and the fourth stays.
    h.drag(fader_at(&h, 1, 0.5), fader_at(&h, 1, 0.3));
    let after = volumes(&h);
    let by = after[1] - before[1];
    assert!(by < -3.0, "turned down by {by}");
    for i in [0, 2] {
        close(f64::from(after[i] - before[i]), f64::from(by), 1.0e-3);
    }
    assert_eq!(after[3], before[3]);
    assert_eq!(h.app.session.undo_label(), Some("Volume of several tracks"));
    h.ctrl(Key::Z);
    assert_eq!(volumes(&h), before, "one undo step");
    assert_eq!(h.app.session.selected_tracks().len(), 3, "still selected");

    // The fader of a track that is not selected moves only itself.
    h.drag(fader_at(&h, 3, 0.5), fader_at(&h, 3, 0.3));
    assert_eq!(volumes(&h)[..3], before[..3]);
    assert_ne!(volumes(&h)[3], before[3]);

    // A click selects one again; Ctrl and Shift add.
    h.click(head(&h, 1));
    assert_eq!(h.app.session.selected_tracks(), [second].into());
    h.click_with(head(&h, 3), Modifiers::COMMAND);
    assert_eq!(h.app.session.selected_tracks(), [second, fourth].into());
    h.click(head(&h, 0));
    h.click_with(head(&h, 2), Modifiers::SHIFT);
    assert_eq!(h.app.session.selected_tracks(), [first, second, third].into());

    // From below the tracks upwards works too, and a click there ends it.
    let below = Pos2::new(head(&h, 0).x, h.app.view.row_bottom(3) + 20.0);
    h.drag(below, head(&h, 2));
    assert_eq!(h.app.session.selected_tracks(), [third, fourth].into());
    assert_eq!(h.app.session.selected_track, Some(fourth));
    h.click(below);
    assert_eq!(h.app.session.selected_tracks(), [fourth].into());
}

#[test]
fn ctrl_p_opens_practice_where_space_runs_the_click_instead_of_the_song() {
    let (mut h, ..) = Harness::new();
    h.ctrl(Key::P);
    assert_eq!(h.app.screen, super::practice::Screen::Practice);
    h.loudest = 0.0;
    h.key(Key::Space);
    assert!(!h.app.playing, "the song stays stopped");
    for _ in 0..60 {
        h.frame(Vec::new());
    }
    let state = h.app.practice_state();
    assert!(state.running);
    // One second at 100 BPM: the beat that started it and one more.
    assert_eq!(state.beats, 2, "{state:?}");
    assert!(h.loudest > 0.01 && h.loudest < 0.5, "the click is heard, quietly: {}", h.loudest);

    h.key(Key::Space);
    assert!(!h.app.practice_state().running);

    // Back in Arrange, Space plays the song again; that stops a running click.
    h.key(Key::Space);
    assert!(h.app.practice_state().running);
    h.ctrl(Key::P);
    assert_eq!(h.app.screen, super::practice::Screen::Arrange);
    h.key(Key::Space);
    assert!(h.app.playing);
    h.settle();
    assert!(!h.app.practice_state().running, "one click at a time");
}

#[test]
fn clicking_start_on_the_practice_screen_plays_the_click() {
    let (mut h, ..) = Harness::new();
    h.ctrl(Key::P);
    h.settle();
    let start = h.app.practice.start_rect.expect("Start is drawn");
    h.loudest = 0.0;
    h.click(start.center());
    for _ in 0..60 {
        h.frame(Vec::new());
    }
    let state = h.app.practice_state();
    assert!(state.running, "{state:?}");
    assert!(h.loudest > 0.01, "the click is heard: {}", h.loudest);
    h.click(start.center());
    assert!(!h.app.practice_state().running);
}

#[test]
fn practice_keys_change_the_tempo_and_tap_sets_it() {
    let (mut h, ..) = Harness::new();
    h.ctrl(Key::P);
    h.key(Key::Plus);
    assert_eq!(h.app.settings.practice.bpm, 101.0);
    h.key(Key::Minus);
    h.key(Key::Minus);
    assert_eq!(h.app.settings.practice.bpm, 99.0);
    // The arrange keys do nothing here.
    let zoom = h.app.view.zoom;
    h.settle();
    assert_eq!(h.app.view.zoom, zoom);

    // Four taps half a second apart: 120 BPM.
    let base = h.time + 5.0;
    for i in 0..4 {
        h.time = base + f64::from(i) * 0.5 - 1.0 / 60.0;
        h.key(Key::T);
    }
    assert_eq!(h.app.settings.practice.bpm, 120.0);
    // The engine follows.
    h.key(Key::Space);
    h.settle();
    assert_eq!(h.app.practice_state().bpm, 120.0);
}

#[test]
fn the_speed_trainer_raises_the_tempo_each_bar_and_holds_at_the_target() {
    let (mut h, ..) = Harness::new();
    h.ctrl(Key::P);
    let trainer = &mut h.app.settings.practice.trainer;
    (trainer.enabled, trainer.start_bpm, trainer.target_bpm, trainer.step_bpm, trainer.every) = (true, 100.0, 110.0, 5.0, 1);
    h.key(Key::Space);
    let mut tempos = vec![h.app.practice_state().bpm];
    // 12 s: a bar at 100 BPM is 2.4 s.
    for _ in 0..720 {
        h.frame(Vec::new());
        let bpm = h.app.practice_state().bpm;
        if tempos.last() != Some(&bpm) {
            tempos.push(bpm);
        }
    }
    assert_eq!(tempos, [100.0, 105.0, 110.0]);
    let state = h.app.practice_state();
    assert!(state.at_target && state.running, "{state:?}");
    // The goal card came up, and left again by itself.
    let now = |h: &Harness| h.ctx.input(|i| i.time);
    assert!(h.app.practice.goal.current(now(&h)).is_some());
    for _ in 0..600 {
        h.frame(Vec::new());
    }
    assert!(h.app.practice.goal.current(now(&h)).is_none());
    // + and − change the start tempo while the trainer is on.
    h.key(Key::Plus);
    assert_eq!(h.app.settings.practice.trainer.start_bpm, 101.0);
    assert_eq!(h.app.settings.practice.bpm, 100.0);
}

#[test]
fn the_scrollbar_can_be_dragged_while_playing() {
    let (mut h, ..) = Harness::new();
    // A short view of a long song, so there is somewhere to scroll to.
    h.app.session.project.tracks[0].clips[0].start = 200.0;
    h.app.session.cursor = 1.0;
    h.app.play();
    h.settle();

    let bar = h.app.view.horizontal_bar();
    let thumb = Pos2::new(bar.left() + 8.0, bar.center().y);
    let to = Pos2::new(bar.center().x, bar.center().y);
    h.time += 1.0;
    h.frame(vec![Event::PointerMoved(thumb)]);
    h.frame(vec![Harness::button(thumb, PointerButton::Primary, true, Modifiers::NONE)]);
    for step in 1..=8 {
        h.frame(vec![Event::PointerMoved(thumb + (to - thumb) * (step as f32 / 8.0))]);
    }
    let dragged_to = h.app.view.scroll;
    assert!(dragged_to > 30.0, "moved away from the playhead: {dragged_to}");
    // Holding still must not let the view slide back.
    for _ in 0..30 {
        h.frame(Vec::new());
        close(h.app.view.scroll, dragged_to, 1.0e-6);
    }
    h.frame(vec![Harness::button(to, PointerButton::Primary, false, Modifiers::NONE)]);
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    close(h.app.view.scroll, dragged_to, 1.0e-6);
    assert!(h.app.playing && h.app.position() > 1.5, "playback carried on");

    // Playing again goes back to following.
    h.key(Key::Space);
    h.key(Key::Space);
    assert!(h.app.view.scroll < 1.0, "{}", h.app.view.scroll);
}

#[test]
fn the_thumb_stays_under_the_pointer() {
    let (mut h, ..) = Harness::new();
    h.app.session.project.tracks[0].clips[0].start = 200.0;
    h.settle();
    let bar = h.app.view.horizontal_bar();
    let grab = Pos2::new(bar.left() + 8.0, bar.center().y);
    // Past the far end and back to the start: it stops at both ends.
    h.drag(grab, Pos2::new(bar.right() + 300.0, bar.center().y));
    let end = h.app.view.scroll;
    assert!(end > 150.0 && end < 204.0, "{end}");
    h.drag(Pos2::new(bar.right() - 8.0, bar.center().y), Pos2::new(bar.left() - 300.0, bar.center().y));
    close(h.app.view.scroll, 0.0, 1.0e-9);
}

#[test]
fn following_resumes_when_the_playhead_comes_back_into_view() {
    let (mut h, ..) = Harness::new();
    h.app.session.project.tracks[0].clips[0].start = 200.0;
    h.app.session.cursor = 1.0;
    h.app.play();
    h.settle();
    let bar = h.app.view.horizontal_bar();
    // A click far along the bar looks there; a click at its start comes back.
    h.click(Pos2::new(bar.center().x, bar.center().y));
    assert!(h.app.view.scroll > 30.0);
    h.click(Pos2::new(bar.left() + 1.0, bar.center().y));
    close(h.app.view.scroll, 0.0, 1.0);
    // Run until the playhead passes the right edge: the view pages along.
    let visible = f64::from(h.app.view.lanes().width()) / h.app.view.zoom;
    for _ in 0..((visible + 2.0) * 60.0) as usize {
        h.frame(Vec::new());
    }
    assert!(h.app.view.scroll > visible * 0.5, "{}", h.app.view.scroll);
}

#[test]
fn the_tracks_scroll_with_their_own_bar() {
    let (mut h, ..) = Harness::new();
    for _ in 0..20 {
        h.app.session.add_track();
    }
    h.settle();
    let bar = h.app.view.vertical_bar();
    assert!(bar.height() > 100.0 && bar.left() >= h.app.view.lanes().right(), "{bar:?}");
    let grab = Pos2::new(bar.center().x, bar.top() + 6.0);
    h.drag(grab, Pos2::new(bar.center().x, bar.bottom() + 200.0));
    let rows = (h.app.session.project.tracks.len() + 1) as f32;
    let furthest = rows * h.app.view.track_height - h.app.view.lanes().height();
    assert!((h.app.view.scroll_y - furthest).abs() < 0.5, "{} of {furthest}", h.app.view.scroll_y);
    h.drag(Pos2::new(bar.center().x, bar.bottom() - 6.0), Pos2::new(bar.center().x, bar.top() - 200.0));
    assert_eq!(h.app.view.scroll_y, 0.0);
    // Dragging a scrollbar is not an edit.
    assert_eq!(h.app.session.project.loop_region, None);
}

#[test]
fn recording_needs_an_armed_track() {
    let (mut h, ..) = Harness::new();
    h.ctrl(Key::R);
    assert_eq!(h.app.recording_from, None);
    let (message, _, is_error) = h.app.status.as_ref().expect("a message");
    assert!(*is_error && message.contains("Arm a track"), "{message}");
}

#[test]
fn punch_needs_a_marked_part_and_does_not_record_notes() {
    let (mut h, first, ..) = Harness::new();
    h.app.session.project.track_mut(first).unwrap().armed = true;
    h.app.punch = true;
    h.ctrl(Key::R);
    assert_eq!(h.app.recording_from, None);
    let (message, _, is_error) = h.app.status.as_ref().expect("a message");
    assert!(*is_error && message.contains("drag in the ruler"), "{message}");
}

#[test]
fn typing_a_name_does_not_trigger_shortcuts() {
    let (mut h, first, ..) = Harness::new();
    h.app.renaming = Some((first, "A".to_string()));
    h.settle();
    let tracks = h.app.session.project.tracks.len();
    h.key(Key::Space);
    h.key(Key::S);
    h.key(Key::R);
    assert!(!h.app.playing);
    assert!(!h.app.session.project.loop_enabled);
    assert_eq!(h.app.session.project.tracks.len(), tracks);
    h.frame(vec![Event::Text("lto".to_string())]);
    h.key(Key::Enter);
    assert_eq!(h.app.renaming, None);
    assert!(h.app.session.project.tracks[0].name.contains("lto"));
    assert!(!h.app.playing, "the Enter that confirmed the name did not also pause or play");
}

#[test]
fn unsaved_changes_are_not_discarded_without_asking() {
    let (mut h, ..) = Harness::new();
    h.ctrl(Key::N);
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::NewProject(_))), "nothing to lose, so only a name is asked for");
    assert_eq!(h.app.session.project.tracks.len(), 2, "the open project stays until the new one is made");
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.dialog.is_none());

    let (mut h, ..) = Harness::new();
    h.ctrl(Key::T);
    h.ctrl(Key::N);
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Unsaved(_))));
    assert_eq!(h.app.session.project.tracks.len(), 3);
    h.key(Key::Escape);
    assert!(h.app.dialog.is_none());
    assert_eq!(h.app.session.project.tracks.len(), 3, "cancelling keeps the project");
}

/// The window library turns the smallest size into pixels only when the window
/// opens, so a screen with another scale needs it set again.
#[test]
fn the_smallest_window_size_follows_the_scale_of_the_screen() {
    /// One frame on a screen with this scale: the smallest size asked for.
    fn on_screen(h: &mut Harness, scale: f32, maximized: bool) -> Option<Vec2> {
        h.time += 1.0 / 60.0;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW)),
            time: Some(h.time),
            ..RawInput::default()
        };
        let window = input.viewports.entry(ViewportId::ROOT).or_default();
        window.native_pixels_per_point = Some(scale);
        window.maximized = Some(maximized);
        let app = &mut h.app;
        let mut output = h.ctx.run_ui(input, |ui| app.frame(ui));
        output.textures_delta.clear();
        output.viewport_output[&ViewportId::ROOT].commands.iter().find_map(|command| match command {
            ViewportCommand::MinInnerSize(size) => Some(*size),
            _ => None,
        })
    }

    let (mut h, ..) = Harness::new();
    let smallest = Some(Vec2::new(900.0, 560.0));
    assert_eq!(on_screen(&mut h, 1.0, false), smallest, "wherever the window opened");
    assert_eq!(on_screen(&mut h, 1.0, false), None, "only when the scale changes");
    assert_eq!(on_screen(&mut h, 1.25, false), smallest);
    assert_eq!(on_screen(&mut h, 1.25, false), None);
    // Setting it would take the window out of its maximized state.
    assert_eq!(on_screen(&mut h, 1.0, true), None);
    assert_eq!(on_screen(&mut h, 1.0, false), smallest, "once it is a normal window again");
}

#[test]
fn closing_the_window_with_unsaved_changes_is_held_back() {
    /// Asks the editor to close, as the title bar button does, and reports
    /// whether it refused.
    fn request_close(h: &mut Harness) -> bool {
        h.time += 1.0 / 60.0;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW)),
            time: Some(h.time),
            ..RawInput::default()
        };
        input.viewports.entry(ViewportId::ROOT).or_default().events.push(ViewportEvent::Close);
        let app = &mut h.app;
        let mut output = h.ctx.run_ui(input, |ui| app.frame(ui));
        output.textures_delta.clear();
        output.viewport_output[&ViewportId::ROOT].commands.contains(&ViewportCommand::CancelClose)
    }

    let (mut h, ..) = Harness::new();
    assert!(!request_close(&mut h), "an untouched project closes at once");

    let (mut h, ..) = Harness::new();
    h.ctrl(Key::T);
    assert!(request_close(&mut h));
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Unsaved(_))));
}

#[test]
fn ctrl_s_writes_the_project_and_reopening_restores_it() {
    let (mut h, _, _, clip) = Harness::new();
    let folder = std::env::temp_dir().join(format!("wren-save-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("song.wren");
    h.app.session.path = Some(file.clone());

    h.drag(h.at(3.0, 0, BODY), h.at(7.0, 0, BODY));
    assert!(h.app.session.is_dirty());
    h.ctrl(Key::S);
    assert!(!h.app.session.is_dirty());
    let saved = h.app.session.project.clone();

    h.app.load_project(&file);
    h.settle();
    assert!(h.app.session.project.same_content(&saved));
    close(h.clip(clip).start, 6.0, 1.0e-9);
    assert!(!h.app.session.is_dirty());

    // A file that cannot be read leaves the open project alone.
    h.app.load_project(&folder.join("absent.wren"));
    assert!(h.app.session.project.same_content(&saved));
    assert!(h.app.status.as_ref().is_some_and(|s| s.2));
    let _ = std::fs::remove_dir_all(folder);
}

/// A saved project open in the window, which another program then changes.
fn changed_elsewhere(folder: &std::path::Path) -> (Harness, PathBuf, String) {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    let file = folder.join("Night drive.wren");
    h.app.session.path = Some(file.clone());
    h.ctrl(Key::S);
    h.app.load_project(&file);
    h.close_missing_files();
    h.ctrl(Key::T);
    let mut other = ld_core::persist::load(&file).unwrap();
    other.set_tempo(93.0);
    ld_core::persist::save(&other, &file).unwrap();
    let theirs = std::fs::read_to_string(&file).unwrap();
    h.ctrl(Key::S);
    (h, file, theirs)
}

fn tempo_in(file: &std::path::Path) -> f64 {
    ld_core::persist::load(file).unwrap().tempo_bpm
}

#[test]
fn saving_over_another_programs_change_asks_first() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, file, theirs) = changed_elsewhere(&folder.0);
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Changed(_))));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs, "nothing is written yet");
    assert!(h.app.session.is_dirty());

    // Escape leaves both as they are, and the next save asks again.
    h.key(Key::Escape);
    assert!(h.app.dialog.is_none() && h.app.session.is_dirty());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
    h.ctrl(Key::S);

    // A new version keeps both.
    h.click(h.widgets("Save as a new version")[1]);
    let version = folder.0.join("Night drive 2.wren");
    assert!(h.app.dialog.is_none() && !h.app.session.is_dirty());
    assert_eq!(h.app.session.path.as_deref(), Some(version.as_path()));
    assert_eq!((tempo_in(&file), tempo_in(&version)), (93.0, 120.0));

    // From here on it is an ordinary save again.
    h.ctrl(Key::T);
    h.ctrl(Key::S);
    assert!(h.app.dialog.is_none() && !h.app.session.is_dirty());
}

#[test]
fn another_programs_change_can_be_replaced_and_the_save_carries_on() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, file, theirs) = changed_elsewhere(&folder.0);
    h.key(Key::Escape);

    // From the question about unsaved changes, which then goes on.
    h.ctrl(Key::N);
    h.settle();
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Unsaved(_))));
    h.click(h.widgets("Save")[0]);
    h.settle();
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Changed(_))));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
    h.click(h.widgets("Replace it")[1]);
    assert_eq!(tempo_in(&file), 120.0);
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::NewProject(_))), "and now the new project");
}

#[test]
fn an_open_project_is_marked_and_can_still_be_renamed() {
    use crate::on_disk::OpenMark;
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, ..) = Harness::new();
    let file = ld_core::home::create(&folder.0.join("Song")).unwrap();
    ld_core::persist::save(&Project::default(), &file).unwrap();
    h.app.load_project(&file);
    h.settle();
    assert!(OpenMark::is_held(&file));

    h.app.rename_project("Other song").unwrap();
    h.settle();
    let renamed = folder.0.join("Other song").join("Saves").join("Other song.wren");
    assert_eq!(h.app.session.path.as_deref(), Some(renamed.as_path()));
    assert!(OpenMark::is_held(&renamed));
    h.ctrl(Key::T);
    h.ctrl(Key::S);
    assert!(h.app.dialog.is_none() && !h.app.session.is_dirty(), "a rename is not a change");

    h.app.replace_session(Session::new());
    h.settle();
    assert!(!OpenMark::is_held(&renamed));
}

#[test]
fn the_last_project_is_offered_at_the_next_start() {
    let folder = std::env::temp_dir().join(format!("wren-reopen-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("last song.wren");

    let (mut h, ..) = Harness::new();
    assert_eq!(h.app.settings.last_project, None);
    // Nothing to offer before a project has had a file.
    h.app.offer_last_project();
    assert!(h.app.dialog.is_none());
    // Saving remembers the file.
    h.app.session.path = Some(file.clone());
    h.ctrl(Key::T);
    h.ctrl(Key::S);
    assert_eq!(h.app.settings.last_project, Some(file.clone()));
    let remembered = h.app.settings.clone();

    // The next start asks, and nothing opens until there is an answer.
    let next_start = || {
        let (mut next, ..) = Harness::new();
        next.app.settings = remembered.clone();
        next.app.offer_last_project();
        next.settle();
        assert!(matches!(next.app.dialog, Some(dialogs::Dialog::Reopen(_))));
        assert_eq!(next.app.session.path, None);
        next
    };
    let mut yes = next_start();
    yes.key(Key::Enter);
    yes.close_missing_files();
    assert_eq!(yes.app.session.path, Some(file.clone()));
    assert_eq!(yes.app.session.project.tracks.len(), 3);
    assert!(!yes.app.playing, "the Enter that answered did nothing else");

    // Turning it down keeps it for another time.
    let mut no = next_start();
    no.key(Key::Escape);
    assert!(no.app.dialog.is_none());
    assert_eq!(no.app.session.path, None);
    assert_eq!(no.app.settings.last_project, Some(file.clone()));

    // Opening a file remembers it too; a file that is gone is not offered.
    no.app.settings.last_project = None;
    no.app.load_project(&file);
    assert_eq!(no.app.settings.last_project, Some(file.clone()));
    std::fs::remove_dir_all(&folder).unwrap();
    let (mut gone, ..) = Harness::new();
    gone.app.settings = remembered.clone();
    gone.app.offer_last_project();
    assert!(gone.app.dialog.is_none());
    assert!(gone.app.status.as_ref().is_some_and(|s| s.0.contains("no longer")));
}

#[test]
fn every_effect_window_and_dialog_draws() {
    let (mut h, first, ..) = Harness::new();
    for spec in ld_dsp::EFFECTS {
        let slot = h.app.session.add_effect(Some(first), spec.kind).expect("added");
        h.app.fx_window = Some(Some(first));
        h.app.fx_selected = Some(slot);
        h.settle();
        assert_eq!(h.app.fx_selected, Some(slot));
    }
    // A project from a newer version can name effects this build lacks.
    let unknown = h.app.session.project.add_fx(None, "from_the_future", Default::default()).expect("added");
    h.app.fx_window = Some(None);
    h.app.fx_selected = Some(unknown);
    h.settle();

    h.app.properties = h.app.session.project.tracks[0].clips.first().map(|c| c.id);
    h.settle();
    assert!(h.app.properties.is_some());

    h.app.open_render_dialog();
    h.settle();
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Render(_))));
    h.app.dialog = Some(dialogs::Dialog::Help);
    h.settle();
    assert!(h.app.dialog.is_some());
    h.app.dialog = Some(dialogs::Dialog::About);
    h.settle();
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::About)));

    // With the chain full of effects, playback still produces sound.
    h.app.dialog = None;
    h.app.session.cursor = 2.0;
    h.loudest = 0.0;
    h.app.play();
    for _ in 0..60 {
        h.frame(Vec::new());
    }
    assert!(h.loudest > 0.001 && h.loudest.is_finite(), "{}", h.loudest);
}

#[test]
fn an_imported_file_is_decoded_and_placed() {
    let (mut h, _, second, _) = Harness::new();
    let folder = std::env::temp_dir().join(format!("wren-import-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("hit.wav");
    let audio = AudioData::new(vec![vec![0.5; 22_050]], 44_100);
    ld_media::write_wav(&file, &audio, ld_media::WavFormat::Pcm16).unwrap();

    h.app.import_files(vec![file, folder.join("missing.wav")], Some(second), 1.0);
    let began = Instant::now();
    while h.app.session.project.tracks[1].clips.is_empty() || h.app.status.as_ref().is_none_or(|s| !s.2) {
        assert!(began.elapsed() < Duration::from_secs(10), "import did not finish");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
    let clips = h.clips_on(1);
    assert_eq!(clips.len(), 1, "the missing file added nothing");
    close(clips[0].start, 1.0, 1.0e-9);
    close(clips[0].length, 0.5, 1.0e-3);
    assert!(h.app.session.is_dirty());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn unsaved_work_comes_back_after_a_crash_and_only_then() {
    let folder = crate::recovery::tests::TempDir::new();
    let with_autosave = |h: &mut Harness| h.app.autosave = Some(autosave::Autosave::new(folder.0.clone(), None));
    let copies = || {
        std::fs::read_dir(&folder.0)
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "recovery"))
            .count()
    };
    // Lets the autosave interval pass.
    let wait = |h: &mut Harness| {
        h.app.autosave.as_mut().unwrap().make_due();
        h.frame(Vec::new());
        h.app.autosave.as_mut().unwrap().flush();
    };

    let (mut h, _, _, clip) = Harness::new();
    with_autosave(&mut h);
    wait(&mut h);
    assert_eq!(copies(), 0, "nothing is unsaved yet");

    h.drag(h.at(3.0, 0, BODY), h.at(5.07, 0, BODY));
    wait(&mut h);
    assert_eq!(copies(), 1);

    // Undoing everything leaves nothing to keep.
    h.ctrl(Key::Z);
    wait(&mut h);
    assert_eq!(copies(), 0);
    h.ctrl(Key::Y);
    wait(&mut h);
    assert_eq!(copies(), 1);

    // Wren disappears without leaving the usual way.
    drop(h);
    let (mut next, ..) = Harness::new();
    with_autosave(&mut next);
    next.app.session = Session::new();
    next.app.offer_recovery(false);
    assert!(matches!(next.app.dialog, Some(dialogs::Dialog::Recover(_))));
    next.settle();
    next.key(Key::Enter);
    next.close_missing_files();
    close(next.clip(clip).start, 4.0, 1.0e-9);
    assert!(next.app.session.is_dirty(), "restored work still needs saving");
    assert_eq!(copies(), 1, "now held under the new run");

    // Closing properly, after choosing to drop the work, leaves nothing behind.
    next.app.allow_close = true;
    eframe::App::on_exit(&mut next.app, None);
    assert_eq!(copies(), 0);
}

/// The copy a run left in `folder`, once that run is over.
fn left_behind(folder: &std::path::Path) -> ld_core::persist::Recovery {
    crate::recovery::find_orphans(folder, None).remove(0).copy
}

fn with_autosave_in(folder: &std::path::Path) -> (Harness, TrackId, TrackId, ClipId) {
    let mut made = Harness::new();
    made.0.app.autosave = Some(autosave::Autosave::new(folder.to_path_buf(), None));
    made
}

#[test]
fn a_change_is_in_the_recovery_copy_a_moment_later() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, _, _, clip) = with_autosave_in(&folder.0);
    h.drag(h.at(3.0, 0, BODY), h.at(5.07, 0, BODY));
    // A second or so, far short of the half minute that plugins are asked at.
    h.app.autosave.as_mut().unwrap().make_soon_due();
    h.frame(Vec::new());
    // Wren disappears without leaving the usual way.
    drop(h);
    close(left_behind(&folder.0).project.clip(clip).unwrap().start, 4.0, 1.0e-9);
}

#[test]
fn notes_being_recorded_are_in_the_recovery_copy() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, _, second, _) = with_autosave_in(&folder.0);
    h.app.session.set_instrument(second, "synth", None);
    h.app.session.project.track_mut(second).unwrap().armed = true;
    h.app.recording_from = Some(0.0);
    let played = |seconds: f64, message| ld_engine::RecordedMidi { position: (seconds * f64::from(RATE)) as i64, message };
    h.app.midi_taken = vec![played(0.5, [0xB0, 64, 127]), played(1.0, [0x90, 40, 100]), played(1.5, [0x80, 40, 0])];
    h.app.autosave.as_mut().unwrap().make_soon_due();
    h.frame(Vec::new());
    assert!(h.app.session.project.track(second).unwrap().clips.is_empty(), "the project is left alone");
    drop(h);
    let copy = left_behind(&folder.0);
    let clips = &copy.project.track(second).unwrap().clips;
    assert_eq!(clips.len(), 1);
    let note = &clips[0].notes[0];
    assert_eq!((note.pitch, note.velocity), (40, 100));
    close(clips[0].start + note.start, 1.0, 1.0e-6);
    close(note.length, 0.5, 1.0e-6);
    let pedal = clips[0].controls[0];
    assert_eq!((pedal.number, pedal.value), (64, 127));
    close(clips[0].start + pedal.time, 0.5, 1.0e-6);
}

#[test]
fn a_take_being_recorded_is_named_in_the_recovery_copy() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, first, _, _) = with_autosave_in(&folder.0);
    let take = PendingTake { track: first, path: folder.0.join("A-1.wav"), start: 2.0, looped: None, punch: None };
    h.app.recording_takes = vec![take.clone()];
    h.app.recording_from = Some(2.0);
    h.app.recording_audio = true;
    h.app.autosave.as_mut().unwrap().make_soon_due();
    h.frame(Vec::new());
    drop(h);
    assert_eq!(left_behind(&folder.0).takes, [take], "even with nothing else unsaved");
}

#[test]
fn a_take_that_was_being_recorded_comes_back() {
    let folder = crate::recovery::tests::TempDir::new();
    let file = folder.0.join("Guitar-1.wav");
    let audio = AudioData::new(vec![vec![0.5; RATE as usize]], RATE);
    ld_media::write_wav(&file, &audio, ld_media::WavFormat::Pcm16).unwrap();
    let mut work = Project::default();
    let track = work.add_track("Guitar");
    let take = PendingTake { track, path: file.clone(), start: 2.0, looped: None, punch: None };
    let mut slot = crate::recovery::Slot::new(&folder.0, None);
    slot.write(&work, None, &[take]).unwrap();
    drop(slot);

    let (mut h, ..) = with_autosave_in(&folder.0);
    h.app.offer_recovery(false);
    h.settle();
    h.key(Key::Enter);
    let began = Instant::now();
    while h.app.session.project.tracks[0].clips.is_empty() {
        assert!(began.elapsed() < Duration::from_secs(10), "the take did not load");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
    let clips = h.clips_on(0);
    close(clips[0].start, 2.0, 1.0e-9);
    close(clips[0].length, 1.0, 1.0e-6);
    h.app.autosave.as_mut().unwrap().make_soon_due();
    h.frame(Vec::new());
    drop(h);
    let copy = left_behind(&folder.0);
    assert_eq!(copy.takes, [], "it is part of the project now");
    assert_eq!(copy.project.media[0].path, file);
}

#[test]
fn escape_keeps_a_recovery_copy_for_later() {
    let folder = crate::recovery::tests::TempDir::new();
    let mut slot = crate::recovery::Slot::new(&folder.0, None);
    let mut work = Project::default();
    work.add_track("Left behind");
    slot.write(&work, None, &[]).unwrap();
    drop(slot);

    let (mut h, ..) = Harness::new();
    h.app.autosave = Some(autosave::Autosave::new(folder.0.clone(), None));
    h.app.offer_recovery(false);
    h.settle();
    h.key(Key::Escape);
    assert!(h.app.dialog.is_none());
    assert_eq!(h.app.session.project.tracks.len(), 2, "the open project was left alone");
    assert_eq!(crate::recovery::find_orphans(&folder.0, None).len(), 1);
}

#[test]
fn importing_extra_channels_asks_and_the_answer_can_be_undone() {
    let (mut h, _, second, _) = Harness::new();
    let folder = crate::recovery::tests::TempDir::new();
    let file = folder.0.join("four.wav");
    // Silence on the first two channels, sound only on the other two.
    let spec = hound::WavSpec { channels: 4, sample_rate: RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut writer = hound::WavWriter::create(&file, spec).unwrap();
    for i in 0..RATE * 4 {
        writer.write_sample(if i % 4 < 2 { 0_i16 } else { 8_000 }).unwrap();
    }
    writer.finalize().unwrap();

    // Waits for the engine to have the file as the project wants it.
    let loaded = |h: &mut Harness, mixed: bool| {
        let began = Instant::now();
        while h.app.audio.library.get(&file).is_none_or(|l| l.mix_down != mixed) {
            assert!(began.elapsed() < Duration::from_secs(10), "the file did not load");
            std::thread::sleep(Duration::from_millis(5));
            h.frame(Vec::new());
        }
        h.settle();
        let audio = h.app.audio.library.get(&file).unwrap().audio.memory().unwrap();
        audio.left().iter().fold(0.0_f32, |m, s| m.max(s.abs()))
    };

    h.app.import_files(vec![file.clone()], Some(second), 0.0);
    assert_eq!(loaded(&mut h, false), 0.0, "the first two channels are silent");
    assert!(matches!(&h.app.dialog, Some(dialogs::Dialog::Channels(files)) if files.len() == 1 && files[0].1 == 4));

    h.key(Key::Enter);
    assert!(h.app.dialog.is_none());
    assert!(loaded(&mut h, true) > 0.05, "all four are in the mix");

    h.ctrl(Key::Z);
    assert_eq!(loaded(&mut h, false), 0.0);
    h.ctrl(Key::Y);
    assert!(loaded(&mut h, true) > 0.05);

    // The same file again is not asked about, and stays mixed.
    h.app.import_files(vec![file.clone()], Some(second), 8.0);
    let began = Instant::now();
    while h.app.session.project.tracks[1].clips.len() < 2 {
        assert!(began.elapsed() < Duration::from_secs(10), "import did not finish");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
    h.settle();
    assert!(h.app.dialog.is_none());
    assert!(loaded(&mut h, true) > 0.05);
}

#[test]
fn the_channel_choice_is_saved_with_the_project() {
    let folder = crate::recovery::tests::TempDir::new();
    let path = folder.0.join("song.wren");
    let mut project = Project::default();
    let track = project.add_track("A");
    let media = project.add_media(folder.0.join("six.wav"), 1.0, 2, RATE);
    project.add_audio_clip(track, media, 0.0);
    ld_core::persist::save(&project, &path).unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains("mix_down"), "left out while off");

    let mut session = Session::open(project, Some(path.clone()));
    session.set_mix_down(&[folder.0.join("six.wav")], true);
    assert!(session.is_dirty());
    ld_core::persist::save(&session.project, &path).unwrap();
    assert!(ld_core::persist::load(&path).unwrap().media[0].mix_down);
}

/// Opens the shortcut window waiting for a key for `action`.
fn change_shortcut(h: &mut Harness, action: Action) {
    h.app.dialog = Some(dialogs::Dialog::Shortcuts(shortcuts::Form::waiting_for(action)));
    h.settle();
}

#[test]
fn a_changed_shortcut_replaces_the_old_key() {
    let (mut h, _, _, clip) = Harness::new();
    change_shortcut(&mut h, Action::Split);
    h.key(Key::K);
    assert_eq!(h.app.keys.text(Action::Split), "K");
    assert_eq!(h.app.settings.shortcuts["split"], ["K"], "kept with the settings");

    // Nothing is done to the song while the window is open.
    h.app.session.cursor = 4.0;
    h.app.session.select_clip(clip, false);
    h.key(Key::K);
    assert_eq!(h.clips_on(0).len(), 1);

    h.app.dialog = None;
    h.settle();
    h.key(Key::S);
    assert_eq!(h.clips_on(0).len(), 1, "the old key does nothing now");
    h.key(Key::K);
    assert_eq!(h.clips_on(0).len(), 2);
}

#[test]
fn keys_pressed_for_the_shortcut_window_stay_in_it() {
    let (mut h, ..) = Harness::new();
    let open = |h: &Harness| matches!(h.app.dialog, Some(dialogs::Dialog::Shortcuts(_)));

    // Escape gives up on the new key and leaves the window open.
    change_shortcut(&mut h, Action::Mixer);
    h.key(Key::Escape);
    assert!(open(&h));
    assert_eq!(h.app.keys.text(Action::Mixer), "Ctrl+M");

    // A modifier held down is not yet the key.
    change_shortcut(&mut h, Action::Mixer);
    h.key_with(Key::ControlLeft, Modifiers::COMMAND);
    assert_eq!(h.app.keys.text(Action::Mixer), "Ctrl+M");
    h.key_with(Key::K, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(h.app.keys.text(Action::Mixer), "Ctrl+Shift+K");

    // Copy stays copy.
    change_shortcut(&mut h, Action::Mixer);
    h.frame(vec![Event::Copy]);
    h.settle();
    assert!(open(&h));
    assert_eq!(h.app.keys.text(Action::Mixer), "Ctrl+Shift+K");
}

#[test]
fn saved_shortcuts_are_used_from_the_start() {
    let mut settings = Settings::default();
    settings.shortcuts.insert("new-track".into(), vec!["Q".into()]);
    let ctx = egui::Context::default();
    let (controller, processor) = engine(RATE);
    let app = App::with_audio(&ctx, settings, Audio::detached(controller));
    let mut h = Harness { ctx, app, processor, time: 0.0, loudest: 0.0, access: None, window: WINDOW, copied: None };
    h.settle();
    let tracks = h.app.session.project.tracks.len();
    h.ctrl(Key::T);
    assert_eq!(h.app.session.project.tracks.len(), tracks);
    h.key(Key::Q);
    assert_eq!(h.app.session.project.tracks.len(), tracks + 1);
}

#[test]
fn a_file_longer_than_five_minutes_is_drawn_and_played_from_disk() {
    let (mut h, _, second, _) = Harness::new();
    let folder = crate::recovery::tests::TempDir::new();
    let file = folder.0.join("long.wav");
    let spec = hound::WavSpec { channels: 1, sample_rate: 8_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut writer = hound::WavWriter::create(&file, spec).unwrap();
    for i in 0..8_000 * 301 {
        writer.write_sample(if i % 40 < 20 { 8_000_i16 } else { -8_000 }).unwrap();
    }
    writer.finalize().unwrap();

    h.app.import_files(vec![file.clone()], Some(second), 8.0);
    let began = Instant::now();
    while h.app.session.project.tracks[1].clips.is_empty() {
        assert!(began.elapsed() < Duration::from_secs(60), "the file did not load");
        std::thread::sleep(Duration::from_millis(10));
        h.frame(Vec::new());
    }
    assert!(h.app.audio.library.get(&file).unwrap().audio.memory().is_none());
    close(h.clips_on(1)[0].length, 301.0, 1.0e-6);

    // The waveform from far out to sample by sample.
    for zoom in [2.0, 200.0, 20_000.0] {
        h.app.view.zoom = zoom;
        h.app.view.scroll = 100.0;
        h.settle();
    }

    let held = std::sync::Arc::downgrade(h.app.audio.library.get(&file).unwrap());

    // Playing from well inside it.
    h.app.session.cursor = 200.0;
    h.settle();
    h.loudest = 0.0;
    h.key(Key::Space);
    let began = Instant::now();
    while h.loudest < 0.2 {
        assert!(began.elapsed() < Duration::from_secs(10), "nothing was heard");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }

    // A new project lets go of it, and so of its working copy, once the engine
    // has too.
    h.app.stop();
    h.app.replace_session(Session::open(Project::default(), None));
    assert!(h.app.audio.library.get(&file).is_none());
    let began = Instant::now();
    while held.upgrade().is_some() {
        assert!(began.elapsed() < Duration::from_secs(10), "the file was not let go");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
}

/// How long a frame takes to build and tessellate on a full HD screen while
/// playing, with more and more tracks of audio in view.
/// `cargo test --release --offline -p ld-app frame_time -- --ignored --nocapture`
#[test]
#[ignore = "a timing to read, not a check"]
fn frame_time() {
    let seconds = 30;
    let noise: Vec<Vec<f32>> = (0..2)
        .map(|c| (0..RATE * seconds).map(|i| ((i.wrapping_mul(2_654_435_761).wrapping_add(c) >> 8) as f32 / 16_777_216.0 - 0.5) * 0.5).collect())
        .collect();
    for (tracks, mixer) in [(1, false), (8, false), (24, false), (24, true), (64, false)] {
        let file = PathBuf::from("C:\\wren-test\\noise.wav");
        let mut project = Project::default();
        let media = project.add_media(file.clone(), f64::from(seconds), 2, RATE);
        for t in 0..tracks {
            let track = project.add_track(&format!("Track {t}"));
            for k in 0..8 {
                project.add_audio_clip(track, media, f64::from(k * seconds) + 0.5 * f64::from(t % 3)).expect("clip");
            }
        }
        let ctx = egui::Context::default();
        let (controller, processor) = engine(RATE);
        let mut app = App::with_audio(&ctx, Settings::default(), Audio::detached(controller));
        app.audio.insert(file, LoadedMedia::new(AudioData::new(noise.clone(), RATE), RATE));
        app.session = Session::open(project, None);
        app.show_mixer = mixer;
        let mut h = Harness { ctx, app, processor, time: 0.0, loudest: 0.0, access: None, window: WINDOW, copied: None };
        h.settle();
        h.app.view.zoom = 1500.0 / 60.0;
        h.key(Key::Space);
        let mut times = Vec::new();
        for _ in 0..240 {
            h.time += 1.0 / 60.0;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0))),
                time: Some(h.time),
                focused: true,
                ..RawInput::default()
            };
            let began = Instant::now();
            let app = &mut h.app;
            let mut output = h.ctx.run_ui(input, |ui| app.frame(ui));
            let shapes = std::mem::take(&mut output.shapes);
            let meshes = h.ctx.tessellate(shapes, output.pixels_per_point);
            times.push(began.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(meshes);
            output.textures_delta.clear();
            let (mut left, mut right) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
            h.processor.process(&mut left, &mut right);
        }
        times.drain(..40);
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        println!(
            "{tracks:>3} tracks{}: mean {mean:.2} ms, median {:.2} ms, worst {:.2} ms",
            if mixer { " + mixer" } else { "" },
            times[times.len() / 2],
            times[times.len() - 1]
        );
    }
}

#[test]
fn the_mixer_and_effect_window_set_up_buses_sends_and_sidechains() {
    let (mut h, first, second, _) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.show_mixer = true;
    h.settle();

    // Track A plays into track B instead of the master.
    let outputs = h.widgets("Master");
    assert!(outputs.len() >= 2, "{outputs:?}");
    let a_output = outputs[outputs.len() - 2];
    h.click(a_output);
    h.settle();
    h.click(h.below("B", a_output));
    h.settle();
    assert_eq!(h.app.session.project.track(first).unwrap().output, Some(second));
    assert_eq!(h.app.session.undo_label(), Some("Change output"));

    // B cannot then play into A: that would be a loop, so A is not offered.
    let b_output = *h.widgets("Master").last().unwrap();
    h.click(b_output);
    h.settle();
    assert!(h.widgets("A").iter().all(|p| p.y <= b_output.y + 2.0 || (p.x - b_output.x).abs() > 60.0));
    h.key(Key::Escape);

    // A send from B to A is refused for the same reason; one from A to B works.
    let sends = h.widgets("Sends");
    let a_sends = *sends.iter().min_by(|p, q| (p.x - a_output.x).abs().total_cmp(&(q.x - a_output.x).abs())).unwrap();
    h.click(a_sends);
    h.settle();
    let add = h.below("Add send to", a_sends);
    let elsewhere = h.widgets("B");
    h.frame(vec![Event::PointerMoved(add)]);
    h.settle();
    h.click(h.widgets("B").into_iter().find(|p| !elsewhere.contains(p)).expect("B is offered in the menu that opened"));
    h.settle();
    assert!(h.app.session.project.send(first, second).is_some());
    assert_eq!(h.app.session.undo_label(), Some("Add send"));
    h.key(Key::Escape);

    // A compressor on B, driven by A.
    let compressor = h.app.session.add_effect(Some(second), "compressor").expect("added");
    h.app.fx_window = Some(Some(second));
    h.app.fx_selected = Some(compressor);
    h.settle();
    let picker = *h.widgets("None").last().expect("the sidechain list");
    h.click(picker);
    h.settle();
    h.click(h.below("A", picker));
    h.settle();
    assert_eq!(h.app.session.project.fx_slot(compressor).unwrap().sidechain, Some(first));
    assert_eq!(h.app.session.undo_label(), Some("Change sidechain"));

    // It all plays.
    h.app.session.cursor = 2.0;
    h.loudest = 0.0;
    h.app.play();
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    assert!(h.loudest > 0.001 && h.loudest.is_finite(), "{}", h.loudest);

    h.ctrl(Key::Z);
    assert_eq!(h.app.session.project.fx_slot(compressor).unwrap().sidechain, None);
}

fn piano(h: &Harness) -> &super::piano::PianoRoll {
    h.app.piano.as_ref().expect("the piano roll is open")
}

fn notes_of(h: &Harness, clip: ClipId) -> Vec<(u8, u8, f64, f64)> {
    h.clip(clip).notes.iter().map(|n| (n.pitch, n.velocity, n.start, n.length)).collect()
}

#[test]
fn an_items_pedal_and_bend_can_be_removed_in_the_piano_roll() {
    let (mut h, _, second, _) = Harness::new();
    h.app.session.selected_track = Some(second);
    h.app.insert_midi_item();
    let clip = h.app.session.project.tracks[1].clips[0].id;
    let pedal = ld_core::Control { time: 0.0, number: 64, value: 127 };
    h.app.session.project.set_controls(clip, vec![pedal]);
    h.app.session.checkpoint();
    h.settle();

    super::piano::remove_controls(&mut h.app);
    h.settle();
    assert!(h.clip(clip).controls.is_empty());
    h.app.undo();
    assert_eq!(h.clip(clip).controls, [pedal]);
}

#[test]
fn notes_are_drawn_moved_lengthened_and_played_in_the_piano_roll() {
    let (mut h, _, second, _) = Harness::new();
    h.app.session.selected_track = Some(second);
    h.app.session.cursor = 0.0;
    h.app.insert_midi_item();
    let clip = h.app.session.project.tracks[1].clips[0].id;
    assert!(h.app.session.project.tracks[1].has_instrument(), "the track was given the synth");
    assert_eq!(h.app.session.project.tracks[1].fx[0].kind, "synth");
    h.settle();
    assert_eq!(piano(&h).clip, clip, "it opens on the new item");

    // A click draws a note one grid step (1/16 at 120 BPM) long, from the step before.
    let at = piano(&h).point(0.55, 60);
    h.click(at);
    assert_eq!(notes_of(&h, clip), [(60, 100, 0.5, 0.125)]);

    let (from, to) = (piano(&h).point(0.53, 60), piano(&h).point(1.03, 62));
    h.drag(from, to);
    assert_eq!(notes_of(&h, clip), [(62, 100, 1.0, 0.125)], "moved on the grid, two keys up");

    let (from, to) = (piano(&h).point(1.122, 62), piano(&h).point(1.622, 62));
    h.drag(from, to);
    let length = notes_of(&h, clip)[0].3;
    close(length, 0.625, 1e-9);

    let (from, to) = (piano(&h).velocity_point(1.0, 0.3), piano(&h).velocity_point(1.0, 1.0));
    h.drag(from, to);
    assert_eq!(notes_of(&h, clip)[0].1, 127, "dragged to the top of the velocity lane");

    // Copied and pasted at the cursor, which is at the item's start.
    h.frame(vec![Event::Copy]);
    h.frame(vec![Event::Paste("Wren notes".to_string())]);
    h.settle();
    assert_eq!(notes_of(&h, clip).iter().map(|n| n.2).collect::<Vec<_>>(), [0.0, 1.0]);
    assert_eq!(h.app.session.project.tracks[0].clips.len(), 1, "no audio item was pasted");

    // A box selects both; Delete takes them away, and undo brings them back.
    let (from, to) = (piano(&h).point(3.0, 66), piano(&h).point(0.05, 58));
    h.drag(from, to);
    assert_eq!(piano(&h).selected.len(), 2);
    h.key(Key::Delete);
    assert!(h.clip(clip).notes.is_empty());
    h.ctrl(Key::Z);
    assert_eq!(h.clip(clip).notes.len(), 2);

    let at = piano(&h).point(0.05, 62);
    h.right_click(at);
    assert_eq!(notes_of(&h, clip).iter().map(|n| n.2).collect::<Vec<_>>(), [1.0], "right-click deletes");

    // The synth plays the note at 1 s.
    h.app.seek(0.9);
    h.loudest = 0.0;
    h.key(Key::Space);
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    assert!(h.loudest > 0.01, "the synth sounded: {}", h.loudest);
    h.key(Key::Space);
}

#[test]
fn double_clicking_a_midi_item_opens_the_piano_roll_which_takes_delete_after_a_click_in_it() {
    let (mut h, first, second, audio) = Harness::new();
    h.app.session.selected_track = Some(second);
    h.app.session.cursor = 8.0;
    let clip = h.app.session.insert_midi_item().expect("inserted");
    h.settle();
    assert!(h.app.piano.is_none());
    h.double_click(h.at(9.0, 1, BODY));
    assert_eq!(h.app.piano.as_ref().map(|p| p.clip), Some(clip));
    assert!(h.app.properties.is_none());

    h.app.session.selected_track = Some(first);
    h.app.session.select_clip(audio, false);
    h.key(Key::Delete);
    assert!(h.app.session.project.clip(audio).is_some(), "Delete went to the piano roll");

    // A click outside the window gives the keys back to the timeline.
    h.click(Pos2::new(1300.0, 700.0));
    assert!(!piano(&h).active);
    h.app.session.select_clip(audio, false);
    h.key(Key::Delete);
    assert!(h.app.session.project.clip(audio).is_none());
}

/// A MIDI file with a tempo track and one part: a bass note held half a second.
fn bass_midi_file() -> Vec<u8> {
    let track = |events: &[u8]| {
        let mut chunk = b"MTrk".to_vec();
        chunk.extend((events.len() as u32).to_be_bytes());
        chunk.extend(events);
        chunk
    };
    let mut file = b"MThd".to_vec();
    file.extend([0, 0, 0, 6, 0, 1, 0, 2, 0x01, 0xE0]);
    file.extend(track(&[0, 0xFF, 0x51, 3, 0x07, 0xA1, 0x20, 0, 0xFF, 0x2F, 0]));
    file.extend(track(&[
        0, 0xFF, 0x03, 4, b'B', b'a', b's', b's', 0, 0x90, 40, 100, 0x83, 0x60, 0x80, 40, 64, 0, 0xFF, 0x2F, 0,
    ]));
    file
}

#[test]
fn a_midi_file_becomes_a_track_with_the_synth_and_a_midi_item() {
    let (mut h, ..) = Harness::new();
    let folder = std::env::temp_dir().join(format!("wren-midi-import-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("groove.mid");
    std::fs::write(&path, bass_midi_file()).unwrap();

    h.app.import_midi_files(std::slice::from_ref(&path), 2.0);
    h.settle();
    let track = h.app.session.project.tracks.last().unwrap().clone();
    assert_eq!(track.name, "groove", "one part takes the file's name");
    assert!(track.has_instrument());
    let clip = &track.clips[0];
    assert!(clip.is_midi());
    assert_eq!(clip.start, 2.0);
    let notes: Vec<(u8, u8, f64, f64)> = clip.notes.iter().map(|n| (n.pitch, n.velocity, n.start, n.length)).collect();
    assert_eq!(notes, [(40, 100, 0.0, 0.5)]);
    assert_eq!(h.app.session.undo_label(), Some("Import MIDI file"));

    std::fs::write(&path, b"not midi").unwrap();
    h.app.import_midi_files(std::slice::from_ref(&path), 0.0);
    assert!(h.app.status.as_ref().is_some_and(|s| s.2 && s.0.contains("Could not read")));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_effect_menu_leaves_out_instruments_and_the_track_menu_chooses_them() {
    let (mut h, first, ..) = Harness::new();
    assert!(h.app.session.set_instrument(first, "synth", None).is_some());
    let reverb = h.app.session.add_effect(Some(first), "reverb").unwrap();
    let track = h.app.session.project.track(first).unwrap();
    assert!(track.has_instrument() && track.fx[1].id == reverb);
    h.app.session.remove_instrument(first);
    assert!(!h.app.session.project.track(first).unwrap().has_instrument());
    assert_eq!(h.app.session.undo_label(), Some("Remove instrument"));
    // The synth's settings start at its defaults.
    h.app.session.set_instrument(first, "synth", None);
    let slot = &h.app.session.project.track(first).unwrap().fx[0];
    assert_eq!(slot.params.len(), ld_dsp::find("synth").unwrap().params.len());
}

/// A project with one file from outside its folder, not yet saved.
fn song_with_outside_audio(folder: &std::path::Path) -> (Harness, TrackId, PathBuf) {
    let source = folder.join("library").join("hit.wav");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    let audio = AudioData::new(vec![vec![0.5; RATE as usize]], RATE);
    ld_media::write_wav(&source, &audio, ld_media::WavFormat::Pcm16).unwrap();
    let (mut h, ..) = Harness::new();
    h.app.session = Session::new();
    let track = h.app.session.project.tracks[0].id;
    (h, track, source)
}

/// Runs frames until `done`, for work on other threads.
fn wait_until(h: &mut Harness, what: &str, done: impl Fn(&Harness) -> bool) {
    let began = Instant::now();
    while !done(h) {
        assert!(began.elapsed() < Duration::from_secs(10), "{what} did not finish");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
    h.settle();
}

fn paths(h: &Harness) -> Vec<PathBuf> {
    h.app.session.project.media.iter().map(|m| m.path.clone()).collect()
}

#[test]
fn a_new_song_gets_a_project_of_its_own_and_is_listed_under_songs() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, _, source) = song_with_outside_audio(&folder.0);
    let projects = folder.0.join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    h.app.settings.projects_dir = Some(projects.clone());
    let ctx = h.ctx.clone();
    h.app.perform(dialogs::Pending::NewSong(source.clone()), &ctx);
    let root = projects.join("hit");
    let file = root.join("Saves").join("hit.wren");
    assert_eq!(h.app.session.path.as_deref(), Some(file.as_path()));
    wait_until(&mut h, "reading the song", |h| h.app.session.project.song.is_some());
    assert_eq!(paths(&h), [root.join("Imported audio").join("hit.wav")], "the song is copied in");
    assert!(!h.app.session.is_dirty(), "saved with the song in it");
    let saved = ld_core::persist::load(&file).unwrap();
    assert!(saved.song.is_some());
    let first = &h.app.settings.practice_songs[0];
    assert_eq!((first.project.as_path(), first.song.as_str()), (file.as_path(), "hit"));

    // The same file again makes another project beside it.
    h.app.perform(dialogs::Pending::NewSong(source), &ctx);
    assert_eq!(h.app.session.path.as_deref(), Some(projects.join("hit 2").join("Saves").join("hit 2.wren").as_path()));
    wait_until(&mut h, "reading the song", |h| h.app.session.project.song.is_some());
    assert_eq!(h.app.settings.practice_songs.len(), 2);
}

#[test]
fn renaming_a_project_moves_its_folder_and_everything_follows() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, _, source) = song_with_outside_audio(&folder.0);
    let projects = folder.0.join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    h.app.settings.projects_dir = Some(projects.clone());
    let ctx = h.ctx.clone();
    h.app.perform(dialogs::Pending::NewSong(source), &ctx);
    wait_until(&mut h, "reading the song", |h| h.app.session.project.song.is_some());
    let old = projects.join("hit").join("Saves").join("hit.wren");
    assert_eq!(h.app.session.path.as_deref(), Some(old.as_path()));
    // An unsaved change, and an undo step that names the audio.
    h.app.change_song("Change loop", |p| p.set_song_range(0.0, 0.5));
    h.settle();

    h.app.name_anew();
    let Some(dialogs::Dialog::NewProject(mut form)) = h.app.dialog.take() else { panic!("no name is asked for") };
    assert_eq!(form.name, "hit");
    form.name = "Hit me".into();
    h.app.dialog = h.app.make_project(form, &ctx);
    assert!(h.app.dialog.is_none());
    h.settle();

    let root = projects.join("Hit me");
    let file = root.join("Saves").join("Hit me.wren");
    assert_eq!(h.app.session.path.as_deref(), Some(file.as_path()));
    assert!(file.is_file() && !projects.join("hit").exists());
    assert_eq!(paths(&h), [root.join("Imported audio").join("hit.wav")]);
    assert!(h.app.session.is_dirty(), "the change is still to be saved");
    assert_eq!(h.app.settings.practice_songs[0].project, file);
    assert!(h.app.audio.library.get(&root.join("Imported audio").join("hit.wav")).is_some(), "not read again");
    h.ctrl(Key::Z);
    assert_eq!(paths(&h), [root.join("Imported audio").join("hit.wav")], "undo knows the new place too");

    // The name in use is refused, and nothing moves.
    std::fs::create_dir(projects.join("Taken")).unwrap();
    h.app.name_anew();
    let Some(dialogs::Dialog::NewProject(mut form)) = h.app.dialog.take() else { panic!() };
    form.name = "Taken".into();
    h.app.dialog = h.app.make_project(form, &ctx);
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::NewProject(_))), "it says why and can be changed");
    assert_eq!(h.app.session.path.as_deref(), Some(file.as_path()));
}

#[test]
fn clean_up_lists_only_audio_that_nothing_needs() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, _, source) = song_with_outside_audio(&folder.0);
    let projects = folder.0.join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    h.app.settings.projects_dir = Some(projects.clone());
    let ctx = h.ctx.clone();
    h.app.perform(dialogs::Pending::NewSong(source.clone()), &ctx);
    wait_until(&mut h, "reading the song", |h| h.app.session.project.song.is_some());
    let root = projects.join("hit");
    let spare = root.join("Recordings").join("old take.wav");
    std::fs::copy(&source, &spare).unwrap();
    std::fs::write(root.join("Recordings").join("notes.txt"), "not audio").unwrap();

    h.app.show_clean_up();
    let Some(dialogs::Dialog::CleanUp(form)) = h.app.dialog.take() else { panic!("no clean-up window") };
    assert_eq!(form.listed(), [spare.clone()], "the song stays, and only audio is offered");

    // The spare file brought in and then removed is still an undo step away.
    let track = h.app.session.project.tracks[0].id;
    h.app.import_files(vec![spare.clone()], Some(track), 0.0);
    wait_until(&mut h, "the import", |h| h.app.session.project.media.len() == 2);
    h.ctrl(Key::Z);
    h.app.show_clean_up();
    let Some(dialogs::Dialog::CleanUp(form)) = h.app.dialog.take() else { panic!() };
    assert!(form.listed().is_empty(), "undo may bring it back");
    assert!(spare.is_file());
}

#[test]
fn clean_up_keeps_what_a_recovery_copy_left_for_later_needs() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, _, source) = song_with_outside_audio(&folder.0);
    let projects = folder.0.join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    h.app.settings.projects_dir = Some(projects.clone());
    let ctx = h.ctx.clone();
    h.app.perform(dialogs::Pending::NewSong(source.clone()), &ctx);
    wait_until(&mut h, "reading the song", |h| h.app.session.project.song.is_some());
    let root = projects.join("hit");
    // An earlier run recorded a take and brought in a file, then stopped
    // before saving, and its work was kept with "Not now".
    let take = root.join("Recordings").join("unsaved take.wav");
    let imported = root.join("Imported audio").join("unsaved import.wav");
    std::fs::create_dir_all(imported.parent().unwrap()).unwrap();
    std::fs::copy(&source, &take).unwrap();
    std::fs::copy(&source, &imported).unwrap();
    let copies = folder.0.join("recovery");
    let mut slot = crate::recovery::Slot::new(&copies, None);
    let mut work = h.app.session.project.clone();
    work.add_media(imported.clone(), 1.0, 1, RATE);
    let pending = PendingTake { track: work.tracks[0].id, path: take.clone(), start: 0.0, looped: None, punch: None };
    slot.write(&work, h.app.session.path.as_deref(), &[pending]).unwrap();
    drop(slot);
    h.app.autosave = Some(autosave::Autosave::new(copies.clone(), None));

    h.app.show_clean_up();
    let Some(dialogs::Dialog::CleanUp(form)) = h.app.dialog.take() else { panic!("no clean-up window") };
    assert!(form.listed().is_empty(), "restoring it later still finds its files: {:?}", form.listed());
    assert_eq!(crate::recovery::find_orphans(&copies, None).len(), 1, "the copy is still there to restore");
}

#[test]
fn audio_imported_into_a_saved_project_is_copied_into_its_folder() {
    let folder = crate::recovery::tests::TempDir::new();
    let song = folder.0.join("song");
    std::fs::create_dir_all(&song).unwrap();
    let (mut h, track, source) = song_with_outside_audio(&folder.0);
    h.app.session.path = Some(song.join("song.wren"));

    h.app.import_files(vec![source.clone()], Some(track), 0.0);
    wait_until(&mut h, "the import", |h| !h.app.session.project.media.is_empty());
    let copy = song.join("audio").join("hit.wav");
    assert_eq!(paths(&h), [copy.clone()]);
    assert!(copy.is_file() && source.is_file(), "the original stays");
    assert!(h.app.audio.library.get(&copy).is_some());

    // The same file again plays the same copy.
    h.app.import_files(vec![source.clone()], Some(track), 4.0);
    wait_until(&mut h, "the second import", |h| h.app.session.project.tracks[0].clips.len() == 2);
    assert_eq!(paths(&h), [copy]);
    assert_eq!(std::fs::read_dir(song.join("audio")).unwrap().count(), 1);

    // With copying off, the file is used where it is.
    h.app.set_copy_imports(false);
    std::fs::write(folder.0.join("library").join("other.wav"), std::fs::read(&source).unwrap()).unwrap();
    let other = folder.0.join("library").join("other.wav");
    h.app.import_files(vec![other.clone()], Some(track), 8.0);
    wait_until(&mut h, "the third import", |h| h.app.session.project.tracks[0].clips.len() == 3);
    assert_eq!(paths(&h)[1], other);
    h.ctrl(Key::S);
    assert!(h.app.dialog.is_none(), "saving in place copies nothing");

    // Until it is asked for.
    h.app.collect_files();
    wait_until(&mut h, "collecting", |h| h.app.dialog.is_none());
    assert_eq!(paths(&h)[1], song.join("audio").join("other.wav"));
    assert!(!h.app.session.is_dirty());
    let saved = ld_core::persist::load(&song.join("song.wren")).unwrap();
    assert_eq!(saved.media[1].path, song.join("audio").join("other.wav"));
    assert_ne!(h.app.session.undo_label(), Some("Collect files"));
}

#[test]
fn the_first_save_copies_the_audio_and_undo_keeps_the_copies() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, track, source) = song_with_outside_audio(&folder.0);
    h.app.import_files(vec![source.clone()], Some(track), 0.0);
    wait_until(&mut h, "the import", |h| !h.app.session.project.media.is_empty());
    assert_eq!(paths(&h), [source.clone()], "there is no folder to copy to yet");
    let clip = h.app.session.project.tracks[0].clips[0].id;
    h.app.session.begin("Move clip");
    h.app.session.project.move_clip(clip, track, 2.0);
    h.settle();

    let song = folder.0.join("song");
    std::fs::create_dir_all(&song).unwrap();
    let file = song.join("song.wren");
    assert!(!h.app.write_project(file.clone(), false), "the copy is still to be made");
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Collecting(_))));
    wait_until(&mut h, "saving", |h| h.app.dialog.is_none());
    let copy = song.join("audio").join("hit.wav");
    assert!(file.is_file());
    assert_eq!(paths(&h), [copy.clone()]);
    assert_eq!(h.app.session.path, Some(file));
    assert!(!h.app.session.is_dirty());
    assert!(h.app.audio.library.get(&copy).is_some(), "it need not be read again");

    h.ctrl(Key::Z);
    assert_eq!(h.app.session.project.clip(clip).unwrap().start, 0.0);
    assert_eq!(paths(&h), [copy], "undo does not go back to the file outside");
}

#[test]
fn lost_files_are_listed_on_opening_and_found_again() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, ..) = Harness::new();
    let audio = |path: &std::path::Path, seconds: u32| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let samples = AudioData::new(vec![vec![0.5; (RATE * seconds) as usize]], RATE);
        ld_media::write_wav(path, &samples, ld_media::WavFormat::Pcm16).unwrap();
    };
    let old = folder.0.join("old");
    let mut project = Project::default();
    let track = project.add_track("");
    for (i, name) in ["a.wav", "b.wav", "c.wav"].into_iter().enumerate() {
        let media = project.add_media(old.join(name), 1.0, 1, RATE);
        project.add_audio_clip(track, media, i as f64 * 2.0);
    }
    let file = folder.0.join("song.wren");
    ld_core::persist::save(&project, &file).unwrap();

    h.app.load_project(&file);
    h.settle();
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Missing(_))));

    // A search takes only what matches: c.wav there is another length.
    let moved = folder.0.join("moved");
    audio(&moved.join("deeper").join("a.wav"), 1);
    audio(&moved.join("c.wav"), 3);
    let (found, note) = h.app.relink_from_folder(&moved);
    assert_eq!(found, 1);
    assert!(note.unwrap().contains("not the right length"));
    assert_eq!(paths(&h)[0], moved.join("deeper").join("a.wav"));
    assert_eq!(paths(&h)[2], old.join("c.wav"));

    // Picking one file finds the others beside it.
    let picked = folder.0.join("picked");
    audio(&picked.join("b renamed.wav"), 1);
    audio(&picked.join("c.wav"), 1);
    let note = h.app.relink_file(&old.join("b.wav"), &picked.join("b renamed.wav")).unwrap();
    assert_eq!(note, None);
    assert_eq!(paths(&h)[1..], [picked.join("b renamed.wav"), picked.join("c.wav")]);
    assert!(ld_core::files::missing(&h.app.session.project).is_empty());
    assert!(h.app.session.is_dirty());

    h.app.dialog = None;
    wait_until(&mut h, "loading", |h| paths(h).iter().all(|p| h.app.audio.library.get(p).is_some()));
    h.app.session.cursor = 2.0;
    h.loudest = 0.0;
    h.app.play();
    for _ in 0..20 {
        h.frame(Vec::new());
    }
    assert!(h.loudest > 0.1, "the found file is heard: {}", h.loudest);
    h.app.stop();

    // One undo takes back one search.
    h.app.undo();
    assert_eq!(paths(&h)[1..], [old.join("b.wav"), old.join("c.wav")]);
    assert_eq!(paths(&h)[0], moved.join("deeper").join("a.wav"));
}

#[test]
fn a_chosen_file_that_differs_is_used_with_a_warning() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, ..) = Harness::new();
    let lost = std::path::Path::new("C:\\wren-test\\tone.wav");
    let text = folder.0.join("notes.wav");
    std::fs::write(&text, "not audio").unwrap();
    assert!(h.app.relink_file(lost, &text).is_err());
    assert_eq!(paths(&h), [lost.to_path_buf()]);

    let short = folder.0.join("short.wav");
    let samples = AudioData::new(vec![vec![0.5; RATE as usize]], RATE);
    ld_media::write_wav(&short, &samples, ld_media::WavFormat::Pcm16).unwrap();
    let note = h.app.relink_file(lost, &short).unwrap();
    assert!(note.unwrap().contains("not the same"));
    assert_eq!(h.app.session.project.media[0].duration, 1.0);
    // The item still reaches past the file's end, which plays as silence.
    wait_until(&mut h, "loading", |h| h.app.audio.library.get(&short).is_some());
    h.app.session.cursor = 4.0;
    h.loudest = 0.0;
    h.app.play();
    for _ in 0..20 {
        h.frame(Vec::new());
    }
    assert_eq!(h.loudest, 0.0);
}

#[test]
fn what_waited_for_a_save_happens_only_if_every_copy_was_made() {
    for blocked in [false, true] {
        let folder = crate::recovery::tests::TempDir::new();
        let (mut h, track, source) = song_with_outside_audio(&folder.0);
        h.app.import_files(vec![source.clone()], Some(track), 0.0);
        wait_until(&mut h, "the import", |h| !h.app.session.project.media.is_empty());
        let song = folder.0.join("song");
        std::fs::create_dir_all(&song).unwrap();
        if blocked {
            // A file where the audio folder should go.
            std::fs::write(song.join("audio"), "in the way").unwrap();
        }
        let file = song.join("song.wren");
        let mut job = h.app.start_collect(&file).expect("something to copy");
        job.then = Some(dialogs::Pending::New);
        h.app.dialog = Some(dialogs::Dialog::Collecting(job));
        wait_until(&mut h, "saving", |h| !matches!(h.app.dialog, Some(dialogs::Dialog::Collecting(_))));

        assert!(file.is_file(), "saved either way");
        if blocked {
            assert_eq!(paths(&h), [source], "the song still plays the original");
            assert!(h.app.status.as_ref().is_some_and(|s| s.2 && s.0.contains("could not be copied")));
        } else {
            assert!(matches!(h.app.dialog, Some(dialogs::Dialog::NewProject(_))), "the new project is being named");
        }
    }
}

/// The window that names a project, made to put it in `folder`.
fn naming<'a>(h: &'a mut Harness, folder: &std::path::Path) -> &'a mut super::new_project::Form {
    let Some(dialogs::Dialog::NewProject(form)) = &mut h.app.dialog else { panic!("no name is asked for") };
    form.location = folder.to_path_buf();
    form
}

#[test]
fn a_new_project_is_named_and_gets_its_own_folders() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, _, source) = song_with_outside_audio(&folder.0);
    let projects = folder.0.join("projects");
    h.app.session = Session::new();
    h.ctrl(Key::N);
    naming(&mut h, &projects);
    h.settle();
    // The offered name is chosen whole, so typing replaces it.
    h.frame(vec![Event::Text("Night drive".into())]);
    h.settle();
    assert_eq!(naming(&mut h, &projects).name, "Night drive");
    h.key(Key::Enter);
    h.settle();
    assert!(h.app.dialog.is_none());

    let root = projects.join("Night drive");
    let file = root.join("Saves").join("Night drive.wren");
    assert_eq!(h.app.session.path.as_deref(), Some(file.as_path()));
    assert!(file.is_file() && !h.app.session.is_dirty(), "it is on disk from the start");
    assert_eq!(h.app.session.title(), "Night drive - Wren");
    assert_eq!(h.app.recordings_dir(), root.join("Recordings"));
    assert_eq!(h.app.settings.projects_dir, Some(projects.clone()), "the next one is offered the same place");
    assert!(!h.app.playing, "the Enter did not also play");

    let track = h.app.session.project.tracks[0].id;
    h.app.import_files(vec![source.clone()], Some(track), 0.0);
    wait_until(&mut h, "the import", |h| !h.app.session.project.media.is_empty());
    assert_eq!(paths(&h), [root.join("Imported audio").join("hit.wav")]);

    // The same name again is refused, and nothing is touched.
    let before = std::fs::read(&file).unwrap();
    h.ctrl(Key::S);
    h.ctrl(Key::N);
    naming(&mut h, &projects).name = "Night drive".into();
    let Some(dialogs::Dialog::NewProject(form)) = h.app.dialog.take() else { panic!() };
    let ctx = h.ctx.clone();
    h.app.dialog = h.app.make_project(form, &ctx);
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::NewProject(_))));
    assert_eq!(h.app.session.path.as_deref(), Some(file.as_path()));
    assert_ne!(std::fs::read(&file).unwrap(), before, "only the save changed it");
}

#[test]
fn the_first_save_asks_for_a_name_and_sorts_the_audio() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, track, source) = song_with_outside_audio(&folder.0);
    // As recorded before the project had a folder.
    let take = folder.0.join("Recordings").join("take.wav");
    std::fs::create_dir_all(take.parent().unwrap()).unwrap();
    std::fs::copy(&source, &take).unwrap();
    h.app.import_files(vec![source.clone(), take.clone()], Some(track), 0.0);
    wait_until(&mut h, "the import", |h| h.app.session.project.media.len() == 2);

    // Started from the question about unsaved changes, which then goes on.
    h.ctrl(Key::N);
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Unsaved(_))));
    assert!(!h.app.save(), "it needs a name first");
    let projects = folder.0.join("projects");
    let form = naming(&mut h, &projects);
    form.name = "Song".into();
    form.carry_on_with(dialogs::Pending::New);
    let Some(dialogs::Dialog::NewProject(form)) = h.app.dialog.take() else { panic!() };
    let ctx = h.ctx.clone();
    h.app.dialog = h.app.make_project(form, &ctx);
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Collecting(_))), "the audio is copied first");
    wait_until(&mut h, "saving", |h| !matches!(h.app.dialog, Some(dialogs::Dialog::Collecting(_))));

    let root = projects.join("Song");
    assert_eq!(paths(&h), [root.join("Imported audio").join("hit.wav"), root.join("Recordings").join("take.wav")]);
    assert!(source.is_file() && take.is_file(), "the originals stay");
    assert!(root.join("Saves").join("Song.wren").is_file() && !h.app.session.is_dirty());
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::NewProject(_))), "and now the new project");
}

#[test]
fn a_project_that_cannot_be_made_leaves_the_open_one_alone() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, ..) = Harness::new();
    // A file where the projects should go.
    let blocked = folder.0.join("blocked");
    std::fs::write(&blocked, "in the way").unwrap();
    h.ctrl(Key::N);
    naming(&mut h, &blocked).name = "Song".into();
    let Some(dialogs::Dialog::NewProject(form)) = h.app.dialog.take() else { panic!() };
    let ctx = h.ctx.clone();
    h.app.dialog = h.app.make_project(form, &ctx);
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::NewProject(_))), "it says why and can be changed");
    assert_eq!(h.app.session.project.tracks.len(), 2);
    assert_eq!(std::fs::read_to_string(&blocked).unwrap(), "in the way");
}

#[test]
fn the_calibration_window_silences_the_song_until_it_is_gone() {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    // The harness has no device, so the engine is driven past the window.
    let hear = |h: &mut Harness| {
        let controller = h.app.audio.controller.as_mut().unwrap();
        controller.seek(2.5);
        controller.play();
        h.loudest = 0.0;
        h.settle();
        h.loudest
    };
    assert!(hear(&mut h) > 0.1);

    let window = h.app.begin_calibration();
    h.app.dialog = Some(window);
    h.settle();
    assert!(!h.widgets("Calibrate recording").is_empty());
    assert!(!h.widgets("There is no audio device. Choose one in Options > Audio settings.").is_empty());
    assert_eq!(hear(&mut h), 0.0, "neither the song nor anything on its way in");

    h.key(Key::Escape);
    assert!(h.app.dialog.is_none());
    assert!(hear(&mut h) > 0.1);

    // However the window goes, as when the program is asked to close.
    let window = h.app.begin_calibration();
    h.app.dialog = Some(window);
    h.settle();
    h.app.dialog = Some(dialogs::Dialog::About);
    h.settle();
    assert!(hear(&mut h) > 0.1);
}

/// The Practice screen with the 8 s test file open as the song.
fn practising() -> Harness {
    let (mut h, ..) = Harness::new();
    let file = h.app.session.project.media[0].path.clone();
    h.app.song_loaded(file, 8.0, 1, RATE);
    let ctx = h.ctx.clone();
    h.app.switch_screen(super::practice::Screen::Practice, &ctx, false);
    h.settle();
    h
}

/// Runs frames until the slowed copy the song's clip plays has been made.
fn wait_for_the_slowed_copy(h: &mut Harness) -> std::sync::Arc<LoadedMedia> {
    let began = Instant::now();
    loop {
        let project = &h.app.session.project;
        let (clip, path) = (project.song_clip().unwrap().clone(), project.song_media().unwrap().path.clone());
        if let Some(copy) = h.app.audio.library.for_clip(&path, &clip) {
            return copy.clone();
        }
        assert!(began.elapsed() < Duration::from_secs(20), "the slowed loop was not made");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
}

#[test]
fn the_song_speed_trainer_steps_up_as_the_loop_goes_round_and_holds() {
    let mut h = practising();
    h.app.change_song("Change loop", |p| p.set_song_range(0.0, 1.0));
    let trainer = ld_core::SongTrainer { enabled: true, from: 0.5, to: 0.7, step: 0.1, every: 1 };
    h.app.change_song("Change Speed Trainer", |p| p.set_song_trainer(trainer));
    h.settle();
    assert_eq!(h.app.song_play_speed(), Some((0.5, true)));
    let made = |h: &Harness, speed: f64| {
        let project = &h.app.session.project;
        let clip = project.song_clip_at(speed).unwrap();
        h.app.audio.library.has_stretched(&ld_engine::StretchKey::of(&project.song_media().unwrap().path, &clip))
    };
    wait_until(&mut h, "the first speed's slowed copy", |h| made(h, 0.5));

    h.app.toggle_song();
    let mut heard = vec![0.5];
    let began = Instant::now();
    while heard.len() < 3 {
        assert!(began.elapsed() < Duration::from_secs(30), "the trainer stopped at {heard:?}");
        std::thread::sleep(Duration::from_millis(1));
        h.frame(Vec::new());
        let (speed, _) = h.app.song_play_speed().unwrap();
        if (speed - heard[heard.len() - 1]).abs() > 1e-9 {
            heard.push(speed);
        }
    }
    close(heard[1], 0.6, 1e-9);
    close(heard[2], 0.7, 1e-9);
    // The target holds, and the song's own speed was never touched.
    for _ in 0..150 {
        h.frame(Vec::new());
    }
    close(h.app.song_play_speed().unwrap().0, 0.7, 1e-9);
    assert_eq!(h.app.session.project.song.as_ref().unwrap().speed, 1.0);
    assert_eq!(h.app.session.undo_label(), Some("Change Speed Trainer"));

    // A change to the song starts the run over.
    h.app.change_song("Change loop", |p| p.set_song_range(0.0, 1.5));
    h.frame(Vec::new());
    close(h.app.song_play_speed().unwrap().0, 0.5, 1e-9);

    // Stopped, Play loop starts from the first speed again; Record uses the
    // Speed row's.
    h.app.toggle_song();
    h.settle();
    assert!(!h.app.playing);
    assert_eq!(h.app.song_play_speed(), Some((0.5, true)));
}

#[test]
fn opening_a_song_loops_all_of_it_and_a_track_of_its_own_plays_it() {
    let h = practising();
    let project = &h.app.session.project;
    let song = project.song.as_ref().expect("the song is open");
    assert_eq!((song.loops.len(), song.speed), (1, 1.0));
    close(song.loops[0].end, 8.0, 1.0e-9);
    assert!(project.loop_enabled);
    let guitar_candidates = project.tracks.iter().filter(|t| t.id != song.track).count();
    assert_eq!(guitar_candidates, 2, "the song's track is kept apart from the others");
    assert_eq!(h.app.session.undo_label(), Some("Open song"));
}

#[test]
fn dragging_on_the_waveform_picks_the_loop_and_its_edges_adjust_it() {
    let mut h = practising();
    let wave = h.app.practice.song.wave_rect.expect("the waveform is drawn");
    let at = |t: f64| Pos2::new(wave.left() + (t / 8.0) as f32 * wave.width(), wave.center().y);
    let range = |h: &Harness| {
        let song = h.app.session.project.song.clone().unwrap();
        (song.loops[0].start, song.loops[0].end)
    };

    h.drag(at(2.0), at(4.0));
    let (start, end) = range(&h);
    close(start, 2.0, 0.05);
    close(end, 4.0, 0.05);
    let clip = h.app.session.project.song_clip().unwrap().clone();
    close(clip.offset, start, 1.0e-9);
    close(clip.length, end - start, 1.0e-9);
    assert_eq!(h.app.session.undo_label(), Some("Change loop"));
    assert_eq!(h.app.session.project.loop_region.map(|r| r.end), Some(clip.length));

    // Taking hold of the right edge moves only that edge.
    h.drag(at(end) + Vec2::new(-3.0, 0.0), at(6.0));
    let (moved_start, moved_end) = range(&h);
    close(moved_start, start, 1.0e-9);
    close(moved_end, 6.0, 0.05);

    // Double-clicking takes the whole song back.
    h.double_click(at(1.0));
    assert_eq!(range(&h), (0.0, 8.0));

    // Each change is one step back.
    h.ctrl(Key::Z);
    close(range(&h).1, 6.0, 0.05);
    h.ctrl(Key::Z);
    close(range(&h).1, end, 1.0e-9);
}

#[test]
fn a_slowed_loop_is_made_in_the_background_from_only_its_part_and_plays() {
    let mut h = practising();
    h.app.change_song("Change loop", |p| p.set_song_range(3.0, 5.0));
    h.app.change_song("Change song speed", |p| p.set_song_speed(0.7));
    h.settle();
    let clip = h.app.session.project.song_clip().unwrap().clone();
    close(clip.length, 2.0 / 0.7, 1.0e-9);
    assert_eq!(clip.part, Some((2.5, 5.5)));

    let copy = wait_for_the_slowed_copy(&mut h);
    assert_eq!(copy.audio.frames(), (3.0 * f64::from(RATE) / 0.7).round() as usize, "3 s of the 8 s file, slowed");
    assert_eq!(h.app.stretcher.busy(), 0);

    h.app.toggle_song();
    h.loudest = 0.0;
    h.settle();
    assert!(h.app.playing);
    assert!(h.loudest > 0.1, "the loop is heard: {}", h.loudest);
    h.app.toggle_song();
    assert!(!h.app.playing);

    // Back to the original speed: nothing is kept that nobody plays.
    h.app.change_song("Change song speed", |p| p.set_song_speed(1.0));
    h.settle();
    assert_eq!(h.app.audio.library.stretched_count(), 0);
}

#[test]
fn a_loop_and_its_speed_come_back_after_the_project_is_saved_and_opened() {
    let mut h = practising();
    h.app.change_song("Change loop", |p| p.set_song_range(1.0, 4.5));
    h.app.change_song("Change song speed", |p| p.set_song_speed(0.6));
    h.app.change_song("Add loop", |p| {
        p.add_song_loop();
    });
    h.app.change_song("Change loop", |p| p.set_song_range(5.0, 7.0));
    h.app.session.edit_song("Rename loop", |p| p.rename_song_loop(1, "Solo"));
    h.settle();
    let before = h.app.session.project.clone();

    let dir = std::env::temp_dir().join(format!("wren-song-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("practice.wren");
    ld_core::persist::save(&before, &file).unwrap();
    let after = ld_core::persist::load(&file).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(after, before);

    // The project opens again, and the loop is ready to play at its speed.
    h.app.session = Session::open(after, None);
    h.settle();
    let song = h.app.session.project.song.clone().unwrap();
    assert_eq!((song.speed, song.current, song.loops.len()), (0.6, 1, 2));
    assert_eq!(song.loops[1].name, "Solo");
    let copy = wait_for_the_slowed_copy(&mut h);
    assert_eq!(copy.audio.frames(), (3.0 * f64::from(RATE) / 0.6).round() as usize, "2 s with half a second on each side, slowed");
}

/// A harness whose recordings go to a folder of its own.
fn recording_harness(name: &str) -> (Harness, PathBuf) {
    let (mut h, ..) = Harness::new();
    let folder = std::env::temp_dir().join(format!("wren-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    h.app.session.path = Some(folder.join("song.wren"));
    (h, folder)
}

#[test]
fn one_press_arms_a_new_idea_track_and_says_why_it_cannot_record() {
    let (mut h, folder) = recording_harness("idea");
    let tracks = h.app.session.project.tracks.len();
    assert!(h.app.session.project.tracks.iter().all(|t| !t.armed), "nothing is armed to begin with");
    h.key_with(Key::R, Modifiers::COMMAND | Modifiers::SHIFT);
    let project = &h.app.session.project;
    assert_eq!(project.tracks.len(), tracks + 1);
    let idea = project.tracks.last().unwrap();
    assert_eq!((idea.name.as_str(), idea.armed, idea.monitor), ("Idea", true, true));
    // The test has no sound card: the reason is shown, not swallowed.
    let (message, _, is_error) = h.app.status.as_ref().expect("a message");
    assert!(*is_error && message.contains("No audio device"), "{message}");
    assert_eq!(h.app.recording_from, None);
    // A second press uses the same track.
    h.key_with(Key::R, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(h.app.session.project.tracks.len(), tracks + 1);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn record_on_the_song_arms_the_guitar_track_itself() {
    let mut h = practising();
    h.ctx.enable_accesskit();
    h.settle();
    let song = h.app.session.project.song.as_ref().unwrap().track;
    assert!(h.app.session.project.tracks.iter().all(|t| !t.armed), "nothing is armed to begin with");
    let guitar = h.app.practice.track.expect("the Guitar section has a track");
    assert_ne!(guitar, song);
    let record = h.widgets("Record over it");
    assert_eq!(record.len(), 1, "one button for it, named for screen readers");
    h.click(record[0]);
    let track = h.app.session.project.track(guitar).unwrap();
    assert!(track.armed && track.monitor, "one press arms the Guitar section's track");
    assert!(!h.app.session.project.track(song).unwrap().armed, "never the song's own track");
    // The test has no sound card: the reason is shown, not swallowed.
    assert!(h.app.status.as_ref().is_some_and(|s| s.2), "{:?}", h.app.status);
}

#[test]
fn the_button_is_in_the_toolbar() {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.settle();
    assert_eq!(h.widgets("Record idea").len(), 1, "the toolbar button");
}

#[test]
fn an_idea_file_is_named_by_the_time_and_never_overwrites() {
    let folder = std::env::temp_dir().join(format!("wren-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let name = crate::clock::Stamp { year: 2026, month: 12, day: 12, hour: 14, minute: 30 }.idea_name();
    let first = super::free_file(&folder, &name);
    assert_eq!(first.file_name().unwrap().to_str(), Some("Idea 2026-12-12 14-30.wav"));
    std::fs::write(&first, b"x").unwrap();
    let second = super::free_file(&folder, &name);
    assert_eq!(second.file_name().unwrap().to_str(), Some("Idea 2026-12-12 14-30 (2).wav"));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn the_setup_of_the_track_recorded_on_is_remembered() {
    let (mut h, _folder) = recording_harness("setup");
    let first = h.app.session.project.tracks[0].id;
    h.app.session.project.track_mut(first).unwrap().input = ld_core::InputRouting::Mono { channel: 1 };
    h.app.remember_setup(first);
    let setup = h.app.settings.idea_setup.clone().expect("remembered");
    assert_eq!(setup.input, ld_core::InputRouting::Mono { channel: 1 });
    // The next idea track gets it.
    h.app.session.project.track_mut(first).unwrap().armed = false;
    h.app.session.project.tracks.retain(|t| t.id == first);
    h.app.session.prepare_idea(h.app.settings.idea_setup.as_ref());
    assert_eq!(h.app.session.project.tracks.len(), 2);
    assert_eq!(h.app.session.project.tracks[1].input, ld_core::InputRouting::Mono { channel: 1 });
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("wren-setup-{}", std::process::id())));
}

/// A release that both kinds of copy can be updated to.
fn release() -> crate::update::Release {
    let asset = crate::update::Asset { size: 7 << 20, sha256: [0; 32] };
    crate::update::Release { version: "9.0.0".into(), setup: Some(asset.clone()), portable: Some(asset) }
}

#[test]
fn a_newer_version_is_noted_in_the_menu_bar_and_opens_the_window() {
    use crate::update::{Answer, Check};
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.update_check = Some(Check::answered(Answer::Newer(release())));
    h.settle();
    assert_eq!(h.app.update_answer, Some(Answer::Newer(release())));
    assert!(h.app.dialog.is_none(), "nothing gets in the way");

    let note = h.widgets("Wren 9.0.0 is out");
    assert_eq!(note.len(), 1);
    h.click(note[0]);
    h.settle();
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Update)));
    // It is not known how to replace a copy that was only built.
    assert_eq!(h.widgets("Open the download page").len(), 1);
    assert!(h.widgets("Update now").is_empty());

    // Checking at start is on until it is unticked.
    assert!(!h.app.settings.no_update_check);
    let tick = h.widgets("Check when Wren starts");
    h.click(tick[0]);
    assert!(h.app.settings.no_update_check);
    h.settle();
    let close = h.widgets("Close");
    h.click(close[0]);
    h.settle();
    assert!(h.app.dialog.is_none());
}

#[test]
fn a_copy_that_can_be_replaced_offers_to_update_itself() {
    use crate::install::Kind;
    use crate::update::{Answer, Release};
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.kind = Some(Kind::Portable);
    h.app.update_answer = Some(Answer::Newer(release()));
    h.app.dialog = Some(dialogs::Dialog::Update);
    h.settle();
    assert_eq!(h.widgets("Update now").len(), 1);
    let later = h.widgets("Later");
    h.click(later[0]);
    h.settle();
    assert!(h.app.dialog.is_none() && h.app.download.is_none());

    // A release without a file it can check is left to the person.
    h.app.update_answer = Some(Answer::Newer(Release { portable: None, ..release() }));
    h.app.dialog = Some(dialogs::Dialog::Update);
    h.settle();
    assert!(h.widgets("Update now").is_empty());
    assert_eq!(h.widgets("Open the download page").len(), 1);
}

#[test]
fn a_download_goes_on_behind_the_work_and_can_be_cancelled() {
    use crate::update::Download;
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.download = Some(Download::at("9.0.0", 25, 100, None));
    h.app.dialog = Some(dialogs::Dialog::Update);
    h.settle();
    let work = h.widgets("Go on working");
    h.click(work[0]);
    h.settle();
    assert!(h.app.dialog.is_none() && h.app.download.is_some());

    let note = h.widgets("Updating 25%");
    h.click(note[0]);
    h.settle();
    let cancel = h.widgets("Cancel");
    h.click(cancel[0]);
    h.settle();
    assert!(h.app.dialog.is_none() && h.app.download.is_none());
}

#[test]
fn a_failed_update_says_why_and_keeps_this_version() {
    use crate::update::{Answer, Download};
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.update_answer = Some(Answer::Newer(release()));
    h.app.download = Some(Download::at("9.0.0", 0, 100, Some(Err("No connection.".into()))));
    h.settle();
    let note = h.widgets("Update failed");
    h.click(note[0]);
    h.settle();
    assert_eq!(h.widgets("No connection.").len(), 1);
    assert_eq!((h.widgets("Try again").len(), h.widgets("Open the download page").len()), (1, 1));
    let close = h.widgets("Close");
    h.click(close[0]);
    h.settle();
    assert!(h.app.dialog.is_none() && h.app.download.is_none());
    assert_eq!(h.widgets("Wren 9.0.0 is out").len(), 1, "it can be tried again");
}

#[test]
fn an_update_asks_about_unsaved_work_and_waits_for_a_recording() {
    use crate::install::Ready;
    use crate::update::Download;
    let (mut h, first, ..) = Harness::new();
    h.ctx.enable_accesskit();
    let ready = || Some(Download::at("9.0.0", 100, 100, Some(Ok(Ready::for_tests()))));
    h.app.download = ready();
    h.settle();
    let note = h.widgets("Restart to update");
    h.click(note[0]);
    h.settle();

    // Recording: the button does nothing.
    h.app.recording_from = Some(0.0);
    h.settle();
    assert_eq!(h.widgets("Stop recording first.").len(), 1);
    let restart = h.widgets("Restart and update");
    h.click(restart[0]);
    h.settle();
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Update)));
    h.app.recording_from = None;

    // Unsaved work: asked about, and cancelling keeps Wren open.
    h.app.session.project.track_mut(first).unwrap().name = "Changed".into();
    h.settle();
    let restart = h.widgets("Restart and update");
    h.click(restart[0]);
    h.settle();
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Unsaved(dialogs::Pending::Update))));
    let cancel = h.widgets("Cancel");
    h.click(cancel[0]);
    h.settle();
    assert!(h.app.dialog.is_none() && !h.app.allow_close && h.app.download.is_some());

    // The new version has gone from the disk: Wren says so and stays open.
    h.app.close_for_update(&h.ctx.clone());
    assert!(!h.app.allow_close);
    assert!(h.app.status.as_ref().is_some_and(|s| s.2 && s.0.contains("Download it again")));
}

#[test]
fn the_newest_version_is_not_noted() {
    use crate::update::{Answer, Check};
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.update_check = Some(Check::answered(Answer::Newest));
    h.app.dialog = Some(dialogs::Dialog::Update);
    h.settle();
    assert!(!h.widgets(&format!("You have the newest version, {}.", env!("CARGO_PKG_VERSION"))).is_empty());
    assert!(h.widgets("Open the download page").is_empty());
    h.key(Key::Escape);
    assert!(h.app.dialog.is_none());
}

#[test]
fn an_export_says_which_plugin_it_loads_before_the_window_stands_still() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, first, second, _) = Harness::new();
    h.ctx.enable_accesskit();
    // No plugin helper in tests, so these two have to load on this thread.
    h.app.session.add_plugin(Some(first), "vst3:nothing", "Amp");
    h.app.session.add_plugin(Some(second), "vst3:nothing", "Cab");
    h.app.open_render_dialog();
    let Some(dialogs::Dialog::Render(form)) = h.app.dialog.take() else { panic!("no export window") };
    let file = folder.0.join("mix.wav");
    let job = h.app.render_to(file.clone(), &form);
    h.app.dialog = Some(dialogs::Dialog::Rendering(job));
    // A new window shows itself from its second frame on.
    h.frame(Vec::new());
    h.frame(Vec::new());
    assert_eq!(h.widgets("Loading Amp (1 of 2)...").len(), 1);
    h.frame(Vec::new());
    assert_eq!(h.widgets("Loading Cab (2 of 2)...").len(), 1);
    let began = Instant::now();
    while h.app.dialog.is_some() {
        assert!(began.elapsed() < Duration::from_secs(10), "the export did not finish");
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
    // Neither exists, so nothing is written and both are named.
    let told = &h.app.status.as_ref().unwrap().0;
    assert!(told.contains("Amp:") && told.contains("Cab:"), "{told}");
    assert!(!file.is_file());
}

#[test]
fn a_sampler_takes_a_short_sound_into_the_project_and_turns_a_long_one_down() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, _, source) = song_with_outside_audio(&folder.0);
    let projects = folder.0.join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    h.app.settings.projects_dir = Some(projects.clone());
    let ctx = h.ctx.clone();
    h.app.perform(dialogs::Pending::NewSong(source), &ctx);
    wait_until(&mut h, "reading the song", |h| h.app.session.project.song.is_some());
    let track = h.app.session.add_track();
    let sampler = h.app.session.set_instrument(track, "sampler", None).unwrap();
    h.settle();

    let long = folder.0.join("library").join("long.wav");
    let minute = AudioData::new(vec![vec![0.1; RATE as usize * 61]], RATE);
    ld_media::write_wav(&long, &minute, ld_media::WavFormat::Pcm16).unwrap();
    h.app.choose_sample(sampler, long);
    wait_until(&mut h, "reading the long sound", |h| h.app.status.as_ref().is_some_and(|s| s.2));
    let (message, ..) = h.app.status.clone().unwrap();
    assert!(message.contains("long.wav is 1:01 long") && message.contains("up to a minute"), "{message}");
    assert_eq!(h.app.session.project.fx_slot(sampler).unwrap().sample, None);
    let imported = projects.join("hit").join("Imported audio");
    assert!(!imported.join("long.wav").exists(), "a sound turned down is not copied in");

    let kick = folder.0.join("library").join("kick.wav");
    ld_media::write_wav(&kick, &AudioData::new(vec![vec![0.5; RATE as usize / 4]], RATE), ld_media::WavFormat::Pcm16).unwrap();
    h.app.choose_sample(sampler, kick);
    wait_until(&mut h, "reading the kick", |h| h.app.session.project.fx_slot(sampler).unwrap().sample.is_some());
    let project = &h.app.session.project;
    let media = project.media(project.fx_slot(sampler).unwrap().sample.unwrap()).unwrap();
    assert_eq!(media.path, imported.join("kick.wav"), "copied into the project folder");
    assert!(h.app.audio.library.get(&media.path).is_some(), "and read, for the engine to play");
    assert_eq!(h.app.session.undo_label(), Some("Choose sampler sound"));
    h.app.session.undo();
    assert_eq!(h.app.session.project.fx_slot(sampler).unwrap().sample, None);
}

/// Opens a menu of the top bar and clicks one of its lines, described as its
/// words and then its key.
fn choose(h: &mut Harness, menu: &str, line: &str) {
    h.settle();
    let menu = *h.widgets(menu).iter().min_by(|a, b| a.y.total_cmp(&b.y)).expect("the menu's name");
    h.click(menu);
    h.settle();
    h.click(h.below(line, menu));
    h.settle();
}

#[test]
fn a_split_that_finds_nothing_says_why_from_every_place_it_is_offered() {
    let (mut h, first, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.session.selected_track = Some(first);
    let said = |h: &Harness| h.app.status.as_ref().is_some_and(|s| s.0.contains("to split it"));

    h.app.session.cursor = 0.5;
    choose(&mut h, "Edit", "Split at cursor S");
    assert!(said(&h), "the Edit menu: {:?}", h.app.status);

    h.app.status = None;
    h.app.session.selection.clear();
    let at = h.at(3.0, 0, BODY);
    h.right_click(at);
    h.app.session.cursor = 0.5;
    h.settle();
    h.click(h.below("Split at cursor S", at));
    h.settle();
    assert!(said(&h), "an item's own menu: {:?}", h.app.status);
    assert_eq!(h.clips_on(0).len(), 1);
}

#[test]
fn a_marker_can_be_deleted_by_a_right_click_anywhere_on_its_name() {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    let id = h.app.session.project.add_marker(1.0, "A marker with a long name");
    h.app.session.project.add_marker(6.0, "Next");
    h.settle();
    let on_name = Pos2::new(h.app.view.x(1.0) + 60.0, h.app.view.lanes().top() - 38.0);
    h.right_click(on_name);
    h.click(h.below("Delete marker", on_name));
    h.settle();
    assert!(h.app.session.project.markers.iter().all(|m| m.id != id), "the one clicked is gone");
    assert_eq!(h.app.session.project.markers.len(), 1, "and only that one");
}

#[test]
fn paste_is_offered_only_once_something_is_copied() {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.settle();
    let usable = |h: &Harness| {
        let update = h.access.as_ref().unwrap();
        let (_, line) = update.nodes.iter().find(|(_, n)| n.label() == Some("Paste Ctrl+V")).expect("the menu's line");
        !line.is_disabled()
    };
    let edit = h.widgets("Edit")[0];
    h.click(edit);
    h.settle();
    assert!(!usable(&h));
    // The menu is still open.
    h.app.session.select_all();
    assert_eq!(h.app.session.copy_selection(), 1);
    h.settle();
    assert!(usable(&h));
}

#[test]
fn opening_a_project_with_lost_files_tells_of_them_once() {
    let folder = crate::recovery::tests::TempDir::new();
    let (mut h, ..) = Harness::new();
    let mut project = Project::default();
    let track = project.add_track("");
    let lost = folder.0.join("lost.wav");
    let media = project.add_media(lost.clone(), 1.0, 1, RATE);
    project.add_audio_clip(track, media, 0.0);
    let file = folder.0.join("song.wren");
    ld_core::persist::save(&project, &file).unwrap();
    h.app.load_project(&file);
    wait_until(&mut h, "looking for the file", |h| h.app.failed.contains_key(&lost));
    assert!(matches!(h.app.dialog, Some(dialogs::Dialog::Missing(_))), "the window lists them");
    let error = h.app.status.as_ref().filter(|s| s.2);
    assert!(error.is_none(), "no second, raw message: {error:?}");
}

#[test]
fn every_control_can_be_reached_in_the_smallest_window() {
    let mut h = practising();
    h.ctx.enable_accesskit();
    h.window = SMALLEST;
    h.app.session.project.tracks[0].name = "A track".to_string();
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    for name in ["Record idea", "Songs", "Speed Trainer for the song", "100%", "Loop 1", "Volume"] {
        for at in h.widgets(name) {
            assert!(at.x < SMALLEST.x - 20.0, "{name:?} is outside the window, at {at:?}");
        }
    }
    let switch = h.widgets("Speed Trainer for the song");
    assert_eq!(switch.len(), 1);

    let window = Rect::from_min_size(Pos2::ZERO, SMALLEST);
    h.app.open_audio_settings();
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    for name in ["Audio settings", "Apply", "Cancel"] {
        assert!(h.widgets(name).iter().any(|at| window.shrink(12.0).contains(*at)), "{name:?}: {:?}", h.widgets(name));
    }
}

#[test]
fn the_text_that_connects_an_assistant_is_copied_from_the_options() {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.window = SMALLEST;
    h.settle();
    h.click(h.widgets("Options")[0]);
    h.settle();
    h.click(h.widgets("AI assistants...")[0]);
    // The tests run without a wren-cli beside them.
    let Some(dialogs::Dialog::Assistants(form)) = &mut h.app.dialog else { panic!("no window") };
    form.program = None;
    run(&mut h, 30);
    assert!(h.widgets("Copy").is_empty(), "nothing to connect to");
    let Some(dialogs::Dialog::Assistants(form)) = &mut h.app.dialog else { panic!("closed") };
    form.program = Some(PathBuf::from("C:\\Wren\\wren-cli.exe"));
    run(&mut h, 30);

    let mut buttons = h.widgets("Copy");
    buttons.sort_by(|a, b| a.y.total_cmp(&b.y));
    assert_eq!(buttons.len(), 2);
    h.click(buttons[0]);
    assert!(h.copied.take().unwrap().contains("mcpServers"));
    h.settle();
    assert_eq!((h.widgets("Copied").len(), h.widgets("Copy").len()), (1, 1));
    h.click(buttons[1]);
    assert!(h.copied.take().unwrap().starts_with("claude mcp add"));
    h.settle();
    assert_eq!(h.widgets("Copied")[0].y, buttons[1].y, "it says which one is on the clipboard");

    let done = h.widgets("Done")[0];
    assert!(done.y < SMALLEST.y - 20.0, "the window fits the smallest Wren: {done:?}");
    h.click(done);
    assert!(h.app.dialog.is_none());
}

#[test]
fn a_tracks_menu_opens_from_its_name_too() {
    let (mut h, first, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.session.project.track_mut(first).unwrap().name = "Guitar left".to_string();
    h.settle();
    let name = h.widgets("Guitar left")[0];
    h.right_click(name);
    h.settle();
    assert_eq!(h.widgets("Insert track below").len(), 1);
}

#[test]
fn renaming_a_loop_ends_with_enter_and_with_escape() {
    let mut h = practising();
    h.ctx.enable_accesskit();
    h.settle();
    let name = |h: &Harness| h.app.session.project.song.as_ref().unwrap().loops[0].name.clone();
    let before = name(&h);
    for (key, after) in [(Key::Escape, before.clone()), (Key::Enter, format!("{before} two"))] {
        let button = h.widgets("Rename")[0];
        h.click(button);
        h.settle();
        assert!(h.app.practice.song.renaming.is_some());
        h.frame(vec![Event::Text(" two".to_string())]);
        h.key(key);
        h.settle();
        assert!(h.app.practice.song.renaming.is_none(), "{key:?} ends it");
        assert_eq!(name(&h), after, "{key:?}");
    }
}

#[test]
fn a_long_effect_scrolls_in_the_smallest_window() {
    let (mut h, first, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.window = SMALLEST;
    let synth = h.app.session.set_instrument(first, "synth", None).unwrap();
    h.app.fx_window = Some(Some(first));
    h.app.fx_selected = Some(synth);
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    let over = h.widgets("Decay")[0];
    h.frame(vec![Event::PointerMoved(over)]);
    h.frame(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: Vec2::new(0.0, -2000.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    }]);
    for _ in 0..60 {
        h.frame(Vec::new());
    }
    let last = h.widgets("Reset to defaults");
    assert!(last.iter().any(|at| at.y < SMALLEST.y - 20.0), "the last button is out of reach at {last:?}");
}

#[test]
fn escape_closes_an_open_menu_and_leaves_the_loop() {
    let (mut h, ..) = Harness::new();
    h.ctx.enable_accesskit();
    h.app.session.set_loop(2.0, 8.0);
    h.right_click(h.at(7.0, 1, BODY));
    h.settle();
    assert!(egui::Popup::is_any_open(&h.ctx));
    h.key(Key::Escape);
    h.settle();
    assert!(!egui::Popup::is_any_open(&h.ctx), "the menu closes");
    assert!(h.app.session.project.loop_region.is_some(), "the loop stays");
    h.key(Key::Escape);
    assert!(h.app.session.project.loop_region.is_none(), "the next press clears it");
}
