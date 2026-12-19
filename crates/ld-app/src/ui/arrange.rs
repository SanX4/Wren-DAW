//! The timeline: ruler, track lanes, clips and the gestures that edit them.

use super::automation::{self, LaneKey};
use super::{Action, App, theme, tracks};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Event, FontId, Id, Key, MouseWheelUnit, PointerButton, Pos2, Rect,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use ld_core::time::format_clock;
use ld_core::{AutoTarget, Clip, ClipId, MarkerId, Project, TrackId};
use ld_dsp::util::db_to_gain;
use ld_engine::LoadedMedia;
use std::collections::HashSet;

pub const PANEL_WIDTH: f32 = 236.0;
const RULER_HEIGHT: f32 = 36.0;
const SCROLLBAR_SIZE: f32 = 13.0;
const MIN_THUMB: f32 = 24.0;
/// Following the playhead pages the view once it passes this part of it.
const FOLLOW_EDGE: f64 = 0.95;
const CLIP_HEADER: f32 = 14.0;
/// How close to an edge or handle the pointer must be to grab it, in points.
const GRAB: f32 = 6.0;
const MIN_ZOOM: f64 = 1.0;
const MAX_ZOOM: f64 = 20_000.0;
const MIN_TRACK_HEIGHT: f32 = 66.0;
const MAX_TRACK_HEIGHT: f32 = 260.0;
/// Grid lines closer than this are not drawn.
const MIN_GRID_SPACING: f64 = 12.0;

pub struct View {
    /// Horizontal zoom in points per second.
    pub zoom: f64,
    /// Time at the left edge.
    pub scroll: f64,
    pub scroll_y: f32,
    pub track_height: f32,
    /// Where the lanes were drawn last frame.
    lanes: Rect,
    /// A zoom still easing in: the zoom it is heading for and the x position
    /// whose time stays put.
    zoom_target: Option<(f64, f32)>,
    /// The user scrolled sideways by hand, so the view is left where they put
    /// it until the playhead is in it again or playback is restarted.
    looking_away: bool,
    /// The press holding each scrollbar.
    horizontal_hold: Option<Hold>,
    vertical_hold: Option<Hold>,
    /// Where the scrollbars were drawn last frame.
    horizontal_bar: Rect,
    vertical_bar: Rect,
    /// Tracks whose take lanes are shown.
    pub takes_open: HashSet<TrackId>,
    /// Automation lanes asked for, and lanes with points that were hidden.
    /// See [`automation::is_shown`].
    pub auto_shown: HashSet<LaneKey>,
    pub auto_hidden: HashSet<LaneKey>,
    /// Each track's place and the lanes under it. Worked out at the start of
    /// each frame.
    rows: Vec<Row>,
    /// The master's automation lanes, below the tracks.
    master: Vec<AutoTarget>,
}

/// One track in the list: its top, from the top of the list, how many take
/// lanes it shows and which automation lanes, below them.
struct Row {
    top: f32,
    takes: usize,
    autos: Vec<AutoTarget>,
    /// Inside a collapsed folder: the row takes no room and is not drawn.
    hidden: bool,
    /// How many folders the track is in.
    depth: usize,
}

impl Default for View {
    fn default() -> Self {
        View {
            zoom: 56.0,
            scroll: 0.0,
            scroll_y: 0.0,
            track_height: 84.0,
            lanes: Rect::NOTHING,
            zoom_target: None,
            looking_away: false,
            horizontal_hold: None,
            vertical_hold: None,
            horizontal_bar: Rect::NOTHING,
            vertical_bar: Rect::NOTHING,
            takes_open: HashSet::new(),
            auto_shown: HashSet::new(),
            auto_hidden: HashSet::new(),
            rows: Vec::new(),
            master: Vec::new(),
        }
    }
}

/// How quickly an eased zoom closes the gap: about 90% in an eighth of a second.
const ZOOM_EASE_PER_SECOND: f64 = 18.0;

impl View {
    pub fn x(&self, time: f64) -> f32 {
        self.lanes.left() + ((time - self.scroll) * self.zoom) as f32
    }

    pub fn time(&self, x: f32) -> f64 {
        self.scroll + f64::from(x - self.lanes.left()) / self.zoom
    }

    fn visible_seconds(&self) -> f64 {
        f64::from(self.lanes.width().max(1.0)) / self.zoom
    }

    /// Height of one take lane.
    pub fn take_height(&self) -> f32 {
        (self.track_height * 0.6).round().max(40.0)
    }

    /// Lays the tracks out for this frame, with the take and automation lanes
    /// that are open.
    pub fn layout(&mut self, project: &Project) {
        self.takes_open.retain(|id| project.track(*id).is_some_and(|t| !t.takes.is_empty()));
        let exists = |key: &LaneKey| project.can_automate(key.0, &key.1);
        self.auto_shown.retain(exists);
        self.auto_hidden.retain(exists);
        let mut top = 0.0;
        self.rows.clear();
        for track in &project.tracks {
            let hidden = project.is_hidden(track.id);
            let takes = if self.takes_open.contains(&track.id) && !hidden { track.takes.len() } else { 0 };
            let autos =
                if hidden { Vec::new() } else { automation::visible(&self.auto_shown, &self.auto_hidden, project, Some(track.id)) };
            let row = Row { top, takes, autos, hidden, depth: project.depth(track.id) };
            top += self.row_height(&row);
            self.rows.push(row);
        }
        self.master = automation::visible(&self.auto_shown, &self.auto_hidden, project, None);
    }

    fn row_height(&self, row: &Row) -> f32 {
        if row.hidden {
            return 0.0;
        }
        self.track_height + (row.takes + row.autos.len()) as f32 * self.take_height()
    }

    /// Whether a track is inside a collapsed folder, and so not shown.
    pub fn is_hidden(&self, index: usize) -> bool {
        self.rows.get(index).is_some_and(|r| r.hidden)
    }

    /// How many folders a track is in, for indenting it.
    pub fn depth(&self, index: usize) -> usize {
        self.rows.get(index).map_or(0, |r| r.depth)
    }

    /// Height of the laid-out tracks with their lanes.
    fn tracks_end(&self) -> f32 {
        self.rows.last().map_or(0.0, |row| row.top + self.row_height(row))
    }

    /// Height of the whole list: the tracks and the master's lanes.
    fn list_height(&self) -> f32 {
        self.tracks_end() + self.master.len() as f32 * self.take_height()
    }

    /// Distance of track row `index` from the top of the list. Rows past the
    /// last track, below the master's lanes, are a track high.
    fn row_offset(&self, index: usize) -> f32 {
        match self.rows.get(index) {
            Some(row) => row.top,
            None => self.list_height() + (index - self.rows.len()) as f32 * self.track_height,
        }
    }

    /// Top of a track's own row on screen.
    pub fn row_top(&self, index: usize) -> f32 {
        self.lanes.top() + self.row_offset(index) - self.scroll_y
    }

    /// How many take lanes a track shows.
    pub fn open_lanes(&self, index: usize) -> usize {
        self.rows.get(index).map_or(0, |r| r.takes)
    }

    /// The automation lanes a track shows, below its take lanes.
    pub fn auto_lanes(&self, index: usize) -> &[AutoTarget] {
        self.rows.get(index).map_or(&[], |r| &r.autos)
    }

    /// Top of one of a track's automation lanes on screen.
    pub fn auto_top(&self, index: usize, lane: usize) -> f32 {
        self.lane_top(index, self.open_lanes(index) + lane)
    }

    /// The master's automation lanes, below the tracks.
    pub fn master_lanes(&self) -> &[AutoTarget] {
        &self.master
    }

    pub fn master_top(&self, lane: usize) -> f32 {
        self.lanes.top() + self.tracks_end() - self.scroll_y + lane as f32 * self.take_height()
    }

    /// Bottom of a track and all its lanes on screen.
    pub fn row_bottom(&self, index: usize) -> f32 {
        let height = self.rows.get(index).map_or(self.track_height, |r| self.row_height(r));
        self.row_top(index) + height
    }

    /// Where the timeline's lanes are drawn.
    pub fn lanes_rect(&self) -> Rect {
        self.lanes
    }

    /// Top of one of a track's take lanes on screen.
    pub fn lane_top(&self, index: usize, lane: usize) -> f32 {
        self.row_top(index) + self.track_height + lane as f32 * self.take_height()
    }

    /// The track row under `y`, lanes counted as part of their track. It may
    /// be outside the track list; the master's lanes are past its end.
    fn row_at(&self, y: f32) -> isize {
        let offset = y - self.lanes.top() + self.scroll_y;
        if offset < 0.0 {
            return (offset / self.track_height).floor() as isize;
        }
        if offset >= self.tracks_end() {
            let below = (offset - self.list_height()).max(0.0);
            return self.rows.len() as isize + (below / self.track_height).floor() as isize;
        }
        self.rows.iter().rposition(|row| !row.hidden && row.top <= offset).unwrap_or(0) as isize
    }

    /// The track row and take lane under `y`, if it is in a take lane.
    fn take_lane_at(&self, y: f32) -> Option<(usize, usize)> {
        let row = usize::try_from(self.row_at(y)).ok()?;
        let lanes = self.open_lanes(row);
        let into = y - self.row_top(row) - self.track_height;
        let lane = (into / self.take_height()).floor();
        (into >= 0.0 && lane < lanes as f32).then_some((row, lane as usize))
    }

    /// The screen position of `time` on a track row; `fraction` runs from the
    /// top of the row to its bottom.
    #[cfg(test)]
    pub(super) fn point(&self, time: f64, row: usize, fraction: f32) -> Pos2 {
        Pos2::new(self.x(time), self.row_top(row) + fraction * self.track_height)
    }

    #[cfg(test)]
    pub(super) fn lanes(&self) -> Rect {
        self.lanes
    }

    #[cfg(test)]
    pub(super) fn horizontal_bar(&self) -> Rect {
        self.horizontal_bar
    }

    #[cfg(test)]
    pub(super) fn vertical_bar(&self) -> Rect {
        self.vertical_bar
    }

    /// Lets the view follow the playhead again, e.g. when playback starts.
    pub fn resume_following(&mut self) {
        self.looking_away = false;
    }

    /// Changes zoom while the time under `x` stays put.
    pub fn zoom_around(&mut self, factor: f64, x: f32) {
        let anchor = self.time(x);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.scroll = (anchor - f64::from(x - self.lanes.left()) / self.zoom).max(0.0);
    }

    pub fn zoom_about_center(&mut self, factor: f64) {
        let center = if self.lanes.is_positive() { self.lanes.center().x } else { 0.0 };
        self.zoom_smoothly(factor, center);
    }

    /// Like `zoom_around`, but glides there over the next few frames. Further
    /// zooms before it arrives add to the target.
    pub fn zoom_smoothly(&mut self, factor: f64, x: f32) {
        let from = self.zoom_target.map_or(self.zoom, |(target, _)| target);
        self.zoom_target = Some(((from * factor).clamp(MIN_ZOOM, MAX_ZOOM), x));
    }

    /// Moves an eased zoom along by `dt` seconds. True while it is still moving.
    pub fn ease_zoom(&mut self, dt: f64) -> bool {
        let Some((target, x)) = self.zoom_target else { return false };
        let ratio = target / self.zoom;
        if (ratio - 1.0).abs() < 0.002 {
            self.zoom_around(ratio, x);
            self.zoom_target = None;
            return false;
        }
        // Eases in log space, so zooming in and out feel the same.
        let step = ratio.powf(1.0 - (-ZOOM_EASE_PER_SECOND * dt.max(0.0)).exp());
        self.zoom_around(step, x);
        true
    }

    /// For file drops: the track (`None` below the last one) and time.
    pub fn lane_at(&self, pointer: Pos2, project: &Project) -> Option<(Option<TrackId>, f64)> {
        if !self.lanes.contains(pointer) {
            return None;
        }
        let track = usize::try_from(self.row_at(pointer.y))
            .ok()
            .and_then(|i| project.tracks.get(i))
            .map(|t| t.id);
        Some((track, self.time(pointer.x).max(0.0)))
    }
}

/// A gesture in progress.
pub enum Drag {
    Move {
        anchor_time: f64,
        anchor_row: isize,
        primary: ClipId,
        /// `(clip, track row, start)` when the drag began.
        origins: Vec<(ClipId, usize, f64)>,
    },
    TrimStart(ClipId),
    TrimEnd(ClipId),
    /// Alt+drag of the right edge: the same audio plays faster or slower.
    Stretch(ClipId),
    FadeIn(ClipId),
    FadeOut(ClipId),
    Gain { clip: ClipId, from_y: f32, from_db: f32 },
    /// Moves the audio inside a clip that stays where it is.
    Slip { clip: ClipId, anchor_time: f64, from_offset: f64 },
    Select { anchor: f64 },
    /// Swipes across a take lane, comping in what it passes over. `before` is
    /// the comp as it was, so each step of the swipe starts from it.
    Comp { track: TrackId, lane: usize, anchor: f64, to: f64, before: Vec<Clip> },
    /// Moves a point of an automation lane.
    Point { owner: Option<TrackId>, target: AutoTarget, index: usize },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Zone {
    FadeIn,
    FadeOut,
    Left,
    Right,
    Gain,
    Body,
}

/// Which part of a clip is under the pointer.
pub(super) fn zone_at(rect: Rect, pointer: Pos2, fade_in: f32, fade_out: f32) -> Zone {
    // Narrow clips keep a grabbable middle.
    let edge = GRAB.min(rect.width() / 4.0);
    let near_top = pointer.y <= rect.top() + 11.0;
    if near_top && rect.width() >= 18.0 {
        let in_handle = rect.left() + fade_in.max(4.0);
        let out_handle = rect.right() - fade_out.max(4.0);
        if (pointer.x - in_handle).abs() <= GRAB {
            return Zone::FadeIn;
        }
        if (pointer.x - out_handle).abs() <= GRAB {
            return Zone::FadeOut;
        }
    }
    if pointer.x <= rect.left() + edge {
        Zone::Left
    } else if pointer.x >= rect.right() - edge {
        Zone::Right
    } else if pointer.y <= rect.top() + 5.0 {
        Zone::Gain
    } else {
        Zone::Body
    }
}

fn clip_rect(view: &View, row: usize, clip: &Clip) -> Rect {
    let top = view.row_top(row);
    Rect::from_min_max(
        Pos2::new(view.x(clip.start), top + 2.0),
        Pos2::new(view.x(clip.end()).max(view.x(clip.start) + 1.0), top + view.track_height - 2.0),
    )
}

/// The topmost clip under the pointer, with the zone hit.
fn hit_test(view: &View, project: &Project, pointer: Pos2) -> Option<(ClipId, Zone)> {
    let row = usize::try_from(view.row_at(pointer.y)).ok()?;
    let track = project.tracks.get(row)?;
    track.clips.iter().rev().find_map(|clip| {
        let rect = clip_rect(view, row, clip);
        rect.contains(pointer).then(|| {
            let zone = zone_at(
                rect,
                pointer,
                (clip.fade_in * view.zoom) as f32,
                (clip.fade_out * view.zoom) as f32,
            );
            // A MIDI item has no fades or volume to drag.
            let zone = match zone {
                Zone::FadeIn | Zone::FadeOut | Zone::Gain if clip.is_midi() => Zone::Body,
                zone => zone,
            };
            (clip.id, zone)
        })
    })
}

/// The take lane under the pointer: its track, its index, and the extent of
/// the take clip there, if any.
fn take_hit(view: &View, project: &Project, pointer: Pos2) -> Option<(TrackId, usize, Option<(f64, f64)>)> {
    let (row, lane) = view.take_lane_at(pointer.y)?;
    let track = project.tracks.get(row)?;
    let time = view.time(pointer.x);
    let clip = track.takes.get(lane)?.clips.iter().rev().find(|c| time >= c.start && time < c.end());
    Some((track.id, lane, clip.map(|c| (c.start, c.end()))))
}

fn cursor_for(zone: Zone) -> CursorIcon {
    match zone {
        Zone::FadeIn | Zone::FadeOut => CursorIcon::PointingHand,
        Zone::Left | Zone::Right => CursorIcon::ResizeHorizontal,
        Zone::Gain => CursorIcon::ResizeVertical,
        Zone::Body => CursorIcon::Grab,
    }
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let frame = egui::Frame::NONE.fill(theme::BACKGROUND);
    egui::CentralPanel::default().frame(frame).show(ui, |ui| {
        let area = ui.available_rect_before_wrap();
        let split_x = (area.left() + PANEL_WIDTH).min(area.right());
        let lanes = Rect::from_min_max(
            Pos2::new(split_x, area.top() + RULER_HEIGHT),
            Pos2::new(area.right() - SCROLLBAR_SIZE, area.bottom() - SCROLLBAR_SIZE),
        );
        if !lanes.is_positive() {
            return;
        }
        app.view.lanes = lanes;
        app.view.layout(&app.session.project);
        let ruler = Rect::from_min_max(Pos2::new(split_x, area.top()), Pos2::new(lanes.right(), lanes.top()));
        let panel = Rect::from_min_max(Pos2::new(area.left(), lanes.top()), Pos2::new(split_x, lanes.bottom()));
        app.view.horizontal_bar =
            Rect::from_min_max(Pos2::new(split_x, lanes.bottom()), Pos2::new(lanes.right(), area.bottom()));
        app.view.vertical_bar =
            Rect::from_min_max(Pos2::new(lanes.right(), lanes.top()), Pos2::new(area.right(), lanes.bottom()));

        wheel(app, ui, area, panel);
        let dt = f64::from(ui.input(|i| i.stable_dt).min(0.1));
        if app.view.ease_zoom(dt) {
            ui.ctx().request_repaint();
        }
        follow_playhead(app);
        clamp_scroll(app);

        ruler_input(app, ui, ruler);
        lanes_input(app, ui, lanes);

        paint_lanes(app, ui, lanes);
        paint_ruler(app, ui, ruler);
        paint_cursors(app, ui, ruler.union(lanes));

        tracks::show(app, ui, panel);
        tracks::header(app, ui, Rect::from_min_max(area.min, Pos2::new(split_x, lanes.top())));
        horizontal_scrollbar(app, ui);
        vertical_scrollbar(app, ui);

        let painter = ui.painter_at(area);
        // The squares where the scrollbars meet the ruler and each other.
        for corner in [
            Rect::from_min_max(Pos2::new(lanes.right(), area.top()), Pos2::new(area.right(), lanes.top())),
            Rect::from_min_max(lanes.max, area.max),
        ] {
            painter.rect_filled(corner, CornerRadius::ZERO, theme::PANEL);
        }
        painter.vline(split_x, area.y_range(), Stroke::new(1.0, theme::BORDER));
        painter.hline(area.x_range(), lanes.top(), Stroke::new(1.0, theme::BORDER));
    });
}

/// Wheel: zoom. Alt or Shift: scroll sideways. Ctrl: track height.
/// Ctrl+Alt: scroll tracks. Over the track panel and the scrollbar beside the
/// lanes the wheel scrolls tracks.
fn wheel(app: &mut App, ui: &Ui, area: Rect, panel: Rect) {
    let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) else { return };
    // Ignores the wheel when a window or menu is above the timeline.
    let covered = ui.ctx().layer_id_at(pointer).is_some_and(|layer| layer != ui.layer_id());
    if !area.contains(pointer) || covered {
        return;
    }
    let events = ui.input(|i| i.events.clone());
    for event in events {
        let Event::MouseWheel { unit, delta, modifiers, .. } = event else { continue };
        let delta = match unit {
            MouseWheelUnit::Point => delta,
            MouseWheelUnit::Line => delta * 50.0,
            MouseWheelUnit::Page => delta * 400.0,
        };
        // Some systems report Shift+wheel as horizontal movement.
        let amount = if delta.y != 0.0 { delta.y } else { delta.x };
        if modifiers.command && modifiers.alt {
            app.view.scroll_y -= amount;
        } else if modifiers.command {
            app.view.track_height =
                (app.view.track_height * (amount * 0.002).exp()).clamp(MIN_TRACK_HEIGHT, MAX_TRACK_HEIGHT);
        } else if modifiers.alt || modifiers.shift {
            app.view.scroll -= f64::from(amount) / app.view.zoom;
            app.view.looking_away = true;
        } else if panel.contains(pointer) || app.view.vertical_bar.contains(pointer) {
            app.view.scroll_y -= delta.y;
        } else if delta.x.abs() > delta.y.abs() {
            app.view.scroll -= f64::from(delta.x) / app.view.zoom;
            app.view.looking_away = true;
        } else {
            app.view.zoom_smoothly(f64::from(delta.y * 0.004).exp(), pointer.x.max(app.view.lanes.left()));
        }
    }
}

fn follow_playhead(app: &mut App) {
    if !app.playing || !app.follow || app.drag.is_some() {
        return;
    }
    let position = app.position();
    let visible = app.view.visible_seconds();
    let in_view = position >= app.view.scroll && position <= app.view.scroll + visible * FOLLOW_EDGE;
    if app.view.looking_away {
        if in_view && app.view.horizontal_hold.is_none() {
            app.view.looking_away = false;
        }
    } else if !in_view {
        app.view.scroll = (position - visible * (1.0 - FOLLOW_EDGE)).max(0.0);
    }
}

/// Seconds the timeline can be scrolled through.
fn timeline_length(app: &App) -> f64 {
    let visible = app.view.visible_seconds();
    // While playing or recording the playhead may be past the last item.
    let playhead = if app.playing { app.position() } else { 0.0 };
    (app.session.project.content_end().max(playhead) + visible * 0.75).max(app.view.scroll + visible)
}

/// The tracks and one spare row below them, for dropping and double-clicking.
fn tracks_height(app: &App) -> f32 {
    app.view.list_height() + app.view.track_height
}

fn clamp_scroll(app: &mut App) {
    app.view.scroll = app.view.scroll.clamp(0.0, 1.0e6);
    app.view.scroll_y = app.view.scroll_y.clamp(0.0, (tracks_height(app) - app.view.lanes.height()).max(0.0));
}

/// A press on a scrollbar.
#[derive(Clone, Copy)]
struct Hold {
    /// Where on the thumb the pointer took hold, in points from its start.
    offset: f32,
    /// The length being scrolled through, fixed while held so that the thumb
    /// stays under the pointer even if the song grows.
    total: f64,
}

/// Where a scrollbar's thumb starts and how long it is, in points along a
/// track `length` points long that shows `visible` out of `total`.
fn thumb_span(length: f32, visible: f64, total: f64, scroll: f64) -> (f32, f32) {
    let size = ((visible / total.max(visible)) as f32 * length).max(MIN_THUMB).min(length);
    let spare = total - visible;
    let along = if spare > 0.0 { (scroll / spare).clamp(0.0, 1.0) as f32 } else { 0.0 };
    (along * (length - size), size)
}

/// The scroll position that makes the thumb start `start` points along.
fn scroll_for_thumb(length: f32, visible: f64, total: f64, start: f32) -> f64 {
    let (_, size) = thumb_span(length, visible, total, 0.0);
    let travel = length - size;
    if travel <= 0.0 {
        return 0.0;
    }
    f64::from((start / travel).clamp(0.0, 1.0)) * (total - visible).max(0.0)
}

/// One scrollbar. Pressing the thumb drags it; pressing beside it brings it
/// under the pointer. Returns the new scroll position while it is being used.
#[allow(clippy::too_many_arguments)]
fn scrollbar(
    ui: &mut Ui,
    id: &str,
    rect: Rect,
    vertical: bool,
    visible: f64,
    total: f64,
    scroll: f64,
    hold: &mut Option<Hold>,
) -> (Option<f64>, egui::Response) {
    let response = ui.interact(rect, Id::unique(id), Sense::click_and_drag());
    let length = if vertical { rect.height() } else { rect.width() };
    let down = response.is_pointer_button_down_on();
    let mut moved = None;
    if down || response.clicked() || response.drag_stopped() {
        if let Some(p) = response.interact_pointer_pos() {
            let along = if vertical { p.y - rect.top() } else { p.x - rect.left() };
            let held = *hold.get_or_insert_with(|| {
                let (start, size) = thumb_span(length, visible, total, scroll);
                let on_thumb = (start..=start + size).contains(&along);
                Hold { offset: if on_thumb { along - start } else { size / 2.0 }, total }
            });
            moved = Some(scroll_for_thumb(length, visible, held.total, along - held.offset));
        }
    }
    if !down {
        *hold = None;
    }

    let total = hold.map_or(total, |h| h.total);
    let (start, size) = thumb_span(length, visible, total, moved.unwrap_or(scroll));
    let thumb = if vertical {
        Rect::from_min_size(Pos2::new(rect.left() + 2.0, rect.top() + start), Vec2::new(rect.width() - 4.0, size))
    } else {
        Rect::from_min_size(Pos2::new(rect.left() + start, rect.top() + 2.0), Vec2::new(size, rect.height() - 4.0))
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, theme::LANE);
    let color = if response.hovered() || down { theme::TEXT_DIM } else { theme::BORDER };
    painter.rect_filled(thumb, CornerRadius::same(4), color);
    (moved, response)
}

fn horizontal_scrollbar(app: &mut App, ui: &mut Ui) {
    let (total, visible) = (timeline_length(app), app.view.visible_seconds());
    let (rect, scroll) = (app.view.horizontal_bar, app.view.scroll);
    let mut hold = app.view.horizontal_hold;
    let (moved, response) = scrollbar(ui, "timeline-scroll", rect, false, visible, total, scroll, &mut hold);
    app.view.horizontal_hold = hold;
    if let Some(to) = moved {
        app.view.scroll = to;
        app.view.looking_away = true;
        // The lanes above were painted before the bar moved.
        ui.ctx().request_repaint();
    }
    if response.double_clicked() {
        // Shows the whole project.
        let end = app.session.project.content_end().max(1.0);
        app.view.zoom = (f64::from(app.view.lanes.width()) / (end * 1.05)).clamp(MIN_ZOOM, MAX_ZOOM);
        app.view.scroll = 0.0;
    }
    clamp_scroll(app);
}

/// Scrolls the tracks, beside the lanes.
fn vertical_scrollbar(app: &mut App, ui: &mut Ui) {
    let rect = app.view.vertical_bar;
    let visible = f64::from(app.view.lanes.height());
    let total = f64::from(tracks_height(app)).max(visible);
    let scroll = f64::from(app.view.scroll_y);
    let mut hold = app.view.vertical_hold;
    let (moved, _) = scrollbar(ui, "track-scroll", rect, true, visible, total, scroll, &mut hold);
    app.view.vertical_hold = hold;
    if let Some(to) = moved {
        app.view.scroll_y = to as f32;
        ui.ctx().request_repaint();
    }
    clamp_scroll(app);
}

/// Click sets the edit cursor; drag makes the loop selection.
fn ruler_input(app: &mut App, ui: &mut Ui, rect: Rect) {
    let response = ui.interact(rect, Id::unique("ruler"), Sense::click_and_drag());
    let shift = ui.input(|i| i.modifiers.shift);
    let pointer = response.interact_pointer_pos();
    if response.drag_started_by(PointerButton::Primary) {
        if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
            let anchor = app.snapped(app.view.time(origin.x), shift);
            app.session.begin("Set loop");
            app.drag = Some(Drag::Select { anchor });
        }
    }
    if let (Some(Drag::Select { anchor }), Some(p), true) = (&app.drag, pointer, response.dragged()) {
        let (anchor, to) = (*anchor, app.snapped(app.view.time(p.x), shift));
        app.session.set_loop(anchor, to);
    }
    if response.drag_stopped() {
        app.drag = None;
    }
    if response.clicked() {
        if let Some(p) = pointer {
            let time = app.snapped(app.view.time(p.x), shift);
            app.seek(time);
        }
    }

    let hovered_time = response.hover_pos().map(|p| app.view.time(p.x).max(0.0));
    let near_marker: Option<MarkerId> = response.hover_pos().and_then(|p| {
        app.session
            .project
            .markers
            .iter()
            .find(|m| (app.view.x(m.position) - p.x).abs() <= GRAB * 1.5)
            .map(|m| m.id)
    });
    // The menu keeps the target of the click that opened it.
    let memory = Id::unique("ruler-menu-target");
    if response.secondary_clicked() {
        ui.data_mut(|d| d.insert_temp(memory, (hovered_time.unwrap_or(0.0), near_marker)));
    }
    response.context_menu(|ui| {
        let (time, marker) = ui.data(|d| d.get_temp::<(f64, Option<MarkerId>)>(memory)).unwrap_or_default();
        if ui.button("Add marker here").clicked() {
            let cursor = app.session.cursor;
            app.session.cursor = app.snapped(time, false);
            app.session.add_marker();
            app.session.cursor = cursor;
            ui.close();
        }
        if let Some(marker) = marker {
            if ui.button("Delete marker").clicked() {
                app.session.begin("Delete marker");
                app.session.project.remove_marker(marker);
                ui.close();
            }
        }
        if ui.button(app.keys.hint("Toggle loop playback", Action::Loop)).clicked() {
            app.toggle_loop();
            ui.close();
        }
        if ui.button("Clear loop selection").clicked() {
            app.session.begin("Clear loop");
            app.session.project.loop_region = None;
            app.session.project.loop_enabled = false;
            ui.close();
        }
    });
}

fn lanes_input(app: &mut App, ui: &mut Ui, rect: Rect) {
    let response = ui.interact(rect, Id::unique("lanes"), Sense::click_and_drag());
    let modifiers = ui.input(|i| i.modifiers);
    let pointer = response.interact_pointer_pos();

    if app.drag.is_none() {
        if let Some(p) = response.hover_pos() {
            if let Some((_, zone)) = hit_test(&app.view, &app.session.project, p) {
                ui.ctx().set_cursor_icon(cursor_for(zone));
            } else if take_hit(&app.view, &app.session.project, p).is_some_and(|h| h.2.is_some()) {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }
    }

    if response.drag_started_by(PointerButton::Primary) {
        if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
            start_drag(app, origin, modifiers);
        }
    }
    if response.dragged() {
        if let Some(p) = pointer {
            update_drag(app, ui, p, modifiers.shift);
        }
    }
    if response.drag_stopped() {
        app.drag = None;
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        app.drag = None;
    }

    if automation::input(app, ui, &response, modifiers.shift) {
        response.context_menu(|ui| lane_menu(app, ui));
        return;
    }
    let hit = pointer.and_then(|p| hit_test(&app.view, &app.session.project, p));
    let take = pointer.and_then(|p| take_hit(&app.view, &app.session.project, p));
    let row_track = pointer
        .and_then(|p| usize::try_from(app.view.row_at(p.y)).ok())
        .and_then(|i| app.session.project.tracks.get(i))
        .map(|t| t.id);

    if let Some((track, lane, clip)) = take {
        // A click in a take lane plays that take there, and moves the cursor.
        if response.clicked() {
            app.session.selected_track = Some(track);
            if let Some((from, to)) = clip {
                app.session.comp(track, lane, from, to);
            }
            if let Some(p) = pointer {
                let time = app.snapped(app.view.time(p.x), modifiers.shift);
                app.seek(time);
            }
        }
        if response.secondary_clicked() {
            app.session.selected_track = Some(track);
            app.menu_clip = None;
            app.menu_auto = None;
            app.menu_take = Some((track, lane, clip));
        }
        response.context_menu(|ui| lane_menu(app, ui));
        return;
    }

    if response.double_clicked() {
        match hit {
            Some((clip, _)) if app.session.project.clip(clip).is_some_and(|c| c.is_midi()) => {
                super::piano::open(app, clip);
            }
            Some((clip, _)) => app.properties = Some(clip),
            None if row_track.is_none() => {
                app.session.add_track();
            }
            None => {}
        }
    } else if response.clicked() {
        match hit {
            Some((clip, _)) => app.session.select_clip(clip, modifiers.command),
            None => {
                app.session.selection.clear();
                if row_track.is_some() {
                    app.session.selected_track = row_track;
                }
            }
        }
        if let Some(p) = pointer {
            if !modifiers.command {
                let time = app.snapped(app.view.time(p.x), modifiers.shift);
                app.seek(time);
            }
        }
    }

    if response.secondary_clicked() {
        app.menu_take = None;
        app.menu_auto = None;
        app.menu_clip = hit.map(|h| h.0);
        match app.menu_clip {
            Some(clip) => app.session.select_clip(clip, false),
            None => {
                if row_track.is_some() {
                    app.session.selected_track = row_track;
                }
            }
        }
        if let Some(p) = pointer {
            app.session.cursor = app.snapped(app.view.time(p.x), modifiers.shift);
        }
    }
    response.context_menu(|ui| lane_menu(app, ui));
}

fn lane_menu(app: &mut App, ui: &mut Ui) {
    let item = |ui: &mut Ui, text: &str| {
        let clicked = ui.button(text).clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    let hint = |app: &App, words, action| app.keys.hint(words, action);
    if let Some((track, lane, clip)) = app.menu_take {
        take_menu(app, ui, track, lane, clip);
        return;
    }
    if let Some((owner, target)) = app.menu_auto.clone() {
        automation::lane_menu(app, ui, owner, &target);
        return;
    }
    if let Some(clip) = app.menu_clip.filter(|&c| app.session.project.clip(c).is_some()) {
        if item(ui, &hint(app, "Split at cursor", Action::Split)) {
            app.session.split_at_cursor();
        }
        if item(ui, &hint(app, "Duplicate", Action::Duplicate)) {
            app.session.duplicate_selection();
        }
        if item(ui, "Copy (Ctrl+C)") {
            app.copy(&ui.ctx().clone());
        }
        if item(ui, &hint(app, "Delete", Action::Delete)) {
            app.session.delete_selection();
        }
        ui.separator();
        if item(ui, "Reset item volume") {
            app.session.begin("Reset item volume");
            if let Some(c) = app.session.project.clip_mut(clip) {
                c.gain_db = 0.0;
            }
        }
        if item(ui, "Remove fades") {
            app.session.begin("Remove fades");
            app.session.project.set_clip_fades(clip, Some(0.0), Some(0.0));
        }
        let midi = app.session.project.clip(clip).is_some_and(|c| c.is_midi());
        if midi {
            if item(ui, "Edit notes...") {
                super::piano::open(app, clip);
            }
        } else {
            ui.menu_button("Speed and pitch", |ui| speed_menu(app, ui, clip));
        }
        if item(ui, &hint(app, "Item properties", Action::Properties)) {
            app.properties = Some(clip);
        }
    } else {
        if item(ui, "Insert audio file...") {
            app.pick_and_import();
        }
        if item(ui, "Insert MIDI item") {
            app.insert_midi_item();
        }
        if item(ui, &hint(app, "Add track", Action::NewTrack)) {
            app.session.add_track();
        }
        if item(ui, "Paste at cursor (Ctrl+V)") {
            app.session.paste();
        }
        ui.separator();
        ui.menu_button("Master automation", |ui| automation::choose_menu(app, ui, None));
    }
}

/// Typed speed and pitch for a clip. Alt+drag of its right edge stretches it
/// by hand.
fn speed_menu(app: &mut App, ui: &mut Ui, clip: ClipId) {
    let Some(current) = app.session.project.clip(clip).cloned() else { return };
    egui::Grid::new("speed-menu").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        speed_fields(app, ui, clip, &current);
    });
    ui.label(egui::RichText::new("Alt+drag an item's right edge to stretch it.").size(11.0).color(theme::TEXT_DIM));
    ui.separator();
    let normal = !current.is_stretched();
    if ui.add_enabled(!normal, egui::Button::new("Normal speed and pitch")).clicked() {
        app.session.begin("Reset speed and pitch");
        app.session.project.set_clip_speed(clip, 1.0);
        app.session.project.set_clip_pitch(clip, 0.0);
        ui.close();
    }
}

/// Speed and pitch rows for a two-column grid.
pub(super) fn speed_fields(app: &mut App, ui: &mut Ui, clip: ClipId, current: &Clip) {
    let (mut speed, mut pitch) = (current.speed, current.pitch);
    ui.label("Speed");
    let field = egui::DragValue::new(&mut speed)
        .range(ld_core::MIN_CLIP_SPEED..=ld_core::MAX_CLIP_SPEED)
        .speed(0.005)
        .max_decimals(4)
        .suffix("x");
    let response = ui.add(field).on_hover_text("2x plays twice as fast and is half as long. The pitch stays.");
    // One undo step for a whole drag or typed value.
    if response.drag_started() || response.gained_focus() {
        app.session.begin("Item speed");
    }
    if response.changed() {
        app.session.project.set_clip_speed(clip, speed);
    }
    ui.end_row();
    ui.label("Pitch");
    let field = egui::DragValue::new(&mut pitch)
        .range(-ld_core::MAX_CLIP_PITCH..=ld_core::MAX_CLIP_PITCH)
        .speed(0.05)
        .max_decimals(2)
        .suffix(" st");
    let response = ui.add(field).on_hover_text("Semitones up or down. The speed stays.");
    if response.drag_started() || response.gained_focus() {
        app.session.begin("Item pitch");
    }
    if response.changed() {
        app.session.project.set_clip_pitch(clip, pitch);
    }
    ui.end_row();
}

/// The menu of a take lane. Also used by the lane's header in the track panel.
pub(super) fn take_menu(app: &mut App, ui: &mut Ui, track: TrackId, lane: usize, clip: Option<(f64, f64)>) {
    let item = |ui: &mut Ui, text: &str| {
        let clicked = ui.button(text).clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    if app.session.project.track(track).is_none_or(|t| lane >= t.takes.len()) {
        ui.label("This take is gone.");
        return;
    }
    if let Some((from, to)) = clip {
        if item(ui, "Play this take here") {
            app.session.comp(track, lane, from, to);
        }
    }
    if item(ui, "Play this take everywhere") {
        app.session.use_take(track, lane);
    }
    ui.separator();
    if item(ui, "Delete this take") {
        app.session.delete_take(track, lane);
    }
    if item(ui, "Crop to comp (keep only what plays)") {
        app.session.crop_to_comp(track);
    }
    if item(ui, "Hide takes") {
        app.view.takes_open.remove(&track);
    }
}

fn start_drag(app: &mut App, origin: Pos2, modifiers: egui::Modifiers) {
    if automation::start_drag(app, origin, modifiers.shift) {
        return;
    }
    let anchor_time = app.view.time(origin.x);
    if let Some((track, lane, _)) = take_hit(&app.view, &app.session.project, origin) {
        let Some(before) = app.session.project.track(track).map(|t| t.clips.clone()) else { return };
        let anchor = app.snapped(anchor_time, modifiers.shift);
        app.session.selection.clear();
        app.session.selected_track = Some(track);
        app.session.begin("Comp takes");
        app.drag = Some(Drag::Comp { track, lane, anchor, to: anchor, before });
        return;
    }
    let Some((clip, zone)) = hit_test(&app.view, &app.session.project, origin) else {
        let anchor = app.snapped(anchor_time, modifiers.shift);
        app.session.selection.clear();
        app.session.begin("Set loop");
        app.drag = Some(Drag::Select { anchor });
        return;
    };
    if !app.session.selection.contains(&clip) {
        app.session.select_clip(clip, modifiers.command);
    }
    let Some(snapshot) = app.session.project.clip(clip).cloned() else { return };
    app.drag = Some(match zone {
        Zone::Left => {
            app.session.begin("Trim item start");
            Drag::TrimStart(clip)
        }
        Zone::Right if modifiers.alt && !snapshot.is_midi() => {
            app.session.begin("Stretch item");
            Drag::Stretch(clip)
        }
        Zone::Right => {
            app.session.begin("Trim item end");
            Drag::TrimEnd(clip)
        }
        Zone::FadeIn => {
            app.session.begin("Fade in");
            Drag::FadeIn(clip)
        }
        Zone::FadeOut => {
            app.session.begin("Fade out");
            Drag::FadeOut(clip)
        }
        Zone::Gain => {
            app.session.begin("Item volume");
            Drag::Gain { clip, from_y: origin.y, from_db: snapshot.gain_db }
        }
        Zone::Body if modifiers.alt => {
            app.session.begin("Slip item contents");
            Drag::Slip { clip, anchor_time, from_offset: snapshot.offset }
        }
        Zone::Body => {
            let mut primary = clip;
            if modifiers.command {
                // Ctrl+drag leaves the originals and moves copies.
                app.session.begin("Copy items");
                let mut copies = std::collections::BTreeSet::new();
                for id in app.session.selection.clone() {
                    let Some((row, index)) = app.session.project.locate_clip(id) else { continue };
                    let template = app.session.project.tracks[row].clips[index].clone();
                    let track = app.session.project.tracks[row].id;
                    if let Some(copy) = app.session.project.insert_clip_copy(track, &template, template.start) {
                        if id == clip {
                            primary = copy;
                        }
                        copies.insert(copy);
                    }
                }
                app.session.selection = copies;
            } else {
                app.session.begin("Move items");
            }
            let project = &app.session.project;
            let origins = app
                .session
                .selection
                .iter()
                .filter_map(|&id| {
                    let (row, index) = project.locate_clip(id)?;
                    Some((id, row, project.tracks[row].clips[index].start))
                })
                .collect();
            Drag::Move { anchor_time, anchor_row: app.view.row_at(origin.y), primary, origins }
        }
    });
}

/// Applies the pointer position to the gesture in progress. Shift ignores snap.
fn update_drag(app: &mut App, ui: &Ui, pointer: Pos2, free: bool) {
    // Dragging past either edge scrolls the timeline.
    let lanes = app.view.lanes;
    let beyond = (pointer.x - (lanes.right() - 16.0)).max(0.0) - (lanes.left() + 16.0 - pointer.x).max(0.0);
    if beyond != 0.0 {
        app.view.scroll = (app.view.scroll + f64::from(beyond) * 0.3 / app.view.zoom).max(0.0);
        app.view.looking_away = true;
        ui.ctx().request_repaint();
    }

    let time = app.view.time(pointer.x);
    let snapped = app.snapped(time, free);
    let row = app.view.row_at(pointer.y);
    if matches!(app.drag, Some(Drag::Point { .. })) {
        automation::update_drag(app, pointer, free);
        return;
    }
    let Some(mut drag) = app.drag.take() else { return };
    if let Drag::Comp { track, lane, anchor, to, before } = &mut drag {
        // Each step starts again from the comp as it was, so swiping back undoes.
        if let Some(t) = app.session.project.track_mut(*track) {
            t.clips = before.clone();
        }
        *to = snapped;
        app.session.project.comp(*track, *lane, *anchor, snapped);
        app.drag = Some(drag);
        return;
    }
    match &drag {
        Drag::Move { anchor_time, anchor_row, primary, origins } => {
            if let Some(&(_, _, primary_start)) = origins.iter().find(|o| o.0 == *primary) {
                let target = app.snapped(primary_start + (time - anchor_time), free);
                let earliest = origins.iter().map(|o| o.2).fold(f64::MAX, f64::min);
                let shift = (target - primary_start).max(-earliest);
                let rows = app.session.project.tracks.len() as isize;
                let top = origins.iter().map(|o| o.1 as isize).min().unwrap_or(0);
                let bottom = origins.iter().map(|o| o.1 as isize).max().unwrap_or(0);
                // The whole selection stays within the existing tracks.
                let move_rows = (row - anchor_row).clamp(-top, (rows - 1 - bottom).max(-top));
                for &(id, from_row, start) in origins {
                    let to = (from_row as isize + move_rows) as usize;
                    // Items do not land on tracks hidden in a closed folder.
                    let to = if app.view.is_hidden(to) { from_row } else { to };
                    if let Some(track) = app.session.project.tracks.get(to).map(|t| t.id) {
                        app.session.project.move_clip(id, track, start + shift);
                    }
                }
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
        }
        Drag::TrimStart(clip) => {
            app.session.project.trim_clip_start(*clip, snapped);
        }
        Drag::TrimEnd(clip) => {
            app.session.project.trim_clip_end(*clip, snapped);
        }
        Drag::Stretch(clip) => {
            app.session.project.stretch_clip_end(*clip, snapped);
        }
        Drag::FadeIn(clip) => {
            if let Some(start) = app.session.project.clip(*clip).map(|c| c.start) {
                app.session.project.set_clip_fades(*clip, Some(time - start), None);
            }
        }
        Drag::FadeOut(clip) => {
            if let Some(end) = app.session.project.clip(*clip).map(Clip::end) {
                app.session.project.set_clip_fades(*clip, None, Some(end - time));
            }
        }
        Drag::Gain { clip, from_y, from_db } => {
            let mut db = (from_db - (pointer.y - from_y) * 0.2).clamp(-60.0, ld_core::MAX_CLIP_GAIN_DB);
            if db.abs() < 0.5 {
                db = 0.0;
            }
            if let Some(c) = app.session.project.clip_mut(*clip) {
                c.gain_db = db;
            }
        }
        Drag::Slip { clip, anchor_time, from_offset } => {
            if let Some((source, length)) = app.session.project.clip(*clip).map(|c| (c.source, c.source_length())) {
                let longest = app.session.project.source_duration(source).map_or(0.0, |d| (d - length).max(0.0));
                if let Some(c) = app.session.project.clip_mut(*clip) {
                    c.offset = (from_offset - (time - anchor_time) * c.speed).clamp(0.0, longest);
                    c.fit_part();
                }
            }
        }
        Drag::Select { anchor } => app.session.set_loop(*anchor, snapped),
        Drag::Comp { .. } | Drag::Point { .. } => {}
    }
    app.drag = Some(drag);
}

/// Calls `line(time, is_bar, bar_index)` for every grid line in view.
fn for_grid_lines(app: &App, mut line: impl FnMut(f64, bool, i64)) {
    let project = &app.session.project;
    let (view, bar) = (&app.view, project.bar_seconds());
    let end = view.scroll + view.visible_seconds();

    // When bars get crowded, only every 2nd, 4th, ... is drawn.
    let mut bars_per_line = 1_i64;
    while bar * bars_per_line as f64 * view.zoom < MIN_GRID_SPACING && bars_per_line < 1 << 20 {
        bars_per_line *= 2;
    }
    let step = project.grid_seconds(app.grid).max(project.beat_seconds() / 8.0);
    let mut fine = None;
    for candidate in [step, project.beat_seconds()] {
        if candidate < bar && candidate * view.zoom >= MIN_GRID_SPACING {
            fine = Some(candidate);
            break;
        }
    }
    match fine {
        Some(step) if bars_per_line == 1 => {
            let mut i = (view.scroll / step).floor() as i64;
            while (i as f64) * step <= end {
                let time = i as f64 * step;
                let bars = time / bar;
                let is_bar = (bars - bars.round()).abs() < 1.0e-6;
                line(time, is_bar, bars.round() as i64);
                i += 1;
            }
        }
        _ => {
            let spacing = bar * bars_per_line as f64;
            let mut i = (view.scroll / spacing).floor() as i64;
            while (i as f64) * spacing <= end {
                line(i as f64 * spacing, true, i * bars_per_line);
                i += 1;
            }
        }
    }
}

fn paint_ruler(app: &App, ui: &Ui, rect: Rect) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, theme::PANEL);
    let project = &app.session.project;

    if let Some(region) = project.loop_region {
        // With Punch on, the mark is what a recording will replace.
        let color = match (app.punch, project.loop_enabled) {
            (true, _) => theme::RECORD,
            (false, true) => theme::LOOP,
            (false, false) => theme::BORDER,
        };
        let strip = Rect::from_min_max(
            Pos2::new(app.view.x(region.start), rect.bottom() - 7.0),
            Pos2::new(app.view.x(region.end), rect.bottom() - 1.0),
        );
        painter.rect_filled(strip, CornerRadius::same(2), color);
        // Where a punch-in starts and stops replacing, named.
        if app.punch {
            for (time, words, align) in [(region.start, "In", Align2::LEFT_BOTTOM), (region.end, "Out", Align2::RIGHT_BOTTOM)] {
                let x = app.view.x(time);
                let galley = painter.layout_no_wrap(words.to_string(), FontId::proportional(10.0), Color32::WHITE);
                let size = galley.size() + Vec2::new(8.0, 0.0);
                let flag = align.anchor_size(Pos2::new(x, rect.bottom() - 7.0), size);
                painter.rect_filled(flag, CornerRadius::same(2), theme::RECORD);
                painter.galley(flag.min + Vec2::new(4.0, 0.0), galley, Color32::WHITE);
            }
        }
    }

    let mut last_label = f32::NEG_INFINITY;
    for_grid_lines(app, |time, is_bar, bar| {
        let x = app.view.x(time);
        let height = if is_bar { 11.0 } else { 5.0 };
        painter.vline(x, rect.bottom() - height..=rect.bottom(), Stroke::new(1.0, theme::BORDER));
        if is_bar && x - last_label >= 62.0 {
            last_label = x;
            painter.text(
                Pos2::new(x + 3.0, rect.top() + 2.0),
                Align2::LEFT_TOP,
                (bar + 1).to_string(),
                FontId::proportional(12.0),
                theme::TEXT,
            );
            painter.text(
                Pos2::new(x + 3.0, rect.top() + 15.0),
                Align2::LEFT_TOP,
                format_clock(time),
                FontId::proportional(9.5),
                theme::TEXT_DIM,
            );
        }
    });

    for marker in &project.markers {
        let x = app.view.x(marker.position);
        painter.vline(x, rect.y_range(), Stroke::new(1.0, theme::ACCENT));
        let galley = painter.layout_no_wrap(marker.name.clone(), FontId::proportional(10.0), Color32::BLACK);
        let flag = Rect::from_min_size(Pos2::new(x, rect.top() + 1.0), galley.size() + Vec2::new(6.0, 1.0));
        painter.rect_filled(flag, CornerRadius::ZERO, theme::ACCENT);
        painter.galley(flag.min + Vec2::new(3.0, 0.0), galley, Color32::BLACK);
    }
}

fn paint_lanes(app: &App, ui: &Ui, rect: Rect) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, theme::BACKGROUND);
    let view = &app.view;
    let project = &app.session.project;

    for (row, track) in project.tracks.iter().enumerate() {
        let top = view.row_top(row);
        let lane = Rect::from_x_y_ranges(rect.x_range(), top..=top + view.track_height);
        if top > rect.bottom() || view.row_bottom(row) < rect.top() || view.is_hidden(row) {
            continue;
        }
        let mut fill = if row % 2 == 0 { theme::LANE } else { theme::LANE_ALT };
        if app.session.selected_track == Some(track.id) {
            fill = theme::shade(fill, 1.2);
        }
        painter.rect_filled(lane, CornerRadius::ZERO, fill);
        let below = top + view.track_height;
        if view.row_bottom(row) > below {
            let lanes = Rect::from_x_y_ranges(rect.x_range(), below..=view.row_bottom(row));
            painter.rect_filled(lanes, CornerRadius::ZERO, theme::shade(fill, 0.78));
        }
    }
    if !view.master_lanes().is_empty() {
        let (top, bottom) = (view.master_top(0), view.master_top(view.master_lanes().len()));
        let lanes = Rect::from_x_y_ranges(rect.x_range(), top..=bottom);
        painter.rect_filled(lanes, CornerRadius::ZERO, theme::shade(theme::LANE_ALT, 0.78));
    }

    for_grid_lines(app, |time, is_bar, _| {
        let color = if is_bar { theme::GRID_BAR } else { theme::GRID_BEAT };
        painter.vline(view.x(time), rect.y_range(), Stroke::new(1.0, color));
    });

    if let Some(region) = project.loop_region {
        let area = Rect::from_x_y_ranges(view.x(region.start)..=view.x(region.end), rect.y_range());
        if app.punch {
            // With Punch on, the mark is what a recording replaces: red, with
            // its edges drawn down through the tracks.
            painter.rect_filled(area, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(222, 74, 74, 18));
            for x in [area.left(), area.right()] {
                painter.vline(x, rect.y_range(), Stroke::new(1.0, theme::RECORD.gamma_multiply(0.7)));
            }
        } else {
            let alpha = if project.loop_enabled { 30 } else { 14 };
            painter.rect_filled(area, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(255, 255, 255, alpha / 2));
        }
    }

    let moving = matches!(app.drag, Some(Drag::Move { .. }));
    for (row, track) in project.tracks.iter().enumerate() {
        let top = view.row_top(row);
        if top > rect.bottom() || view.row_bottom(row) < rect.top() || view.is_hidden(row) {
            continue;
        }
        painter.hline(rect.x_range(), top + view.track_height, Stroke::new(1.0, theme::BORDER));
        let base = theme::color(track.color);
        let base = if track.mute { theme::mix(theme::MUTED, base, 0.15) } else { base };
        paint_takes(app, &painter, rect, row, track, base);
        for clip in &track.clips {
            let bounds = clip_rect(view, row, clip);
            if !bounds.intersects(rect) {
                continue;
            }
            let path = clip.source.media().and_then(|id| project.media(id)).map(|m| &m.path);
            let media = path.and_then(|p| app.audio.library.get(p));
            let note = match path {
                Some(p) if app.failed.contains_key(p) => "file missing or unreadable",
                _ => "loading...",
            };
            let selected = app.session.selection.contains(&clip.id);
            let ctx = painter.ctx();
            let lit = theme::fade(ctx, egui::Id::unique(("clip-selected", clip.id)), selected);
            let lift = theme::fade(ctx, egui::Id::unique(("clip-lifted", clip.id)), selected && moving);
            if lift > 0.0 {
                // Clips being moved rise a little over a flat, hard-edged shadow.
                let shadow = bounds.translate(Vec2::new(0.0, 3.0 * lift));
                painter.rect_filled(shadow, CornerRadius::same(3), theme::BACKGROUND);
            }
            let bounds = bounds.translate(Vec2::new(0.0, -1.5 * lift));
            // Silent until its stretched copy is made.
            let waiting = media.is_some() && path.is_some_and(|p| app.audio.library.for_clip(p, clip).is_none());
            paint_clip(&painter, view, bounds, base, selected, lit, clip, media.map(|m| &**m), note, waiting);
        }

        if let (Some(from), true) = (app.recording_from, track.armed) {
            // Round a loop, the whole loop is being recorded.
            let (from, to) = match (&app.punching, app.recording_loop) {
                // A punch-in replaces only its mark, so only that lights up.
                (Some(punch), _) => (punch.from, app.position().clamp(punch.from, punch.to)),
                (None, Some((start, end))) if from < end => (from.min(start), end),
                _ => (from, app.position()),
            };
            let area = Rect::from_min_max(
                Pos2::new(view.x(from), top + 2.0),
                Pos2::new(view.x(to), top + view.track_height - 2.0),
            );
            painter.rect_filled(area, CornerRadius::same(2), Color32::from_rgba_unmultiplied(222, 74, 74, 70));
            painter.rect_stroke(area, CornerRadius::same(2), Stroke::new(1.0, theme::RECORD), StrokeKind::Inside);
        }
    }

    automation::paint(app, &painter, rect);

    if project.content_end() == 0.0 && app.recording_from.is_none() {
        let (import, record) = (app.keys.text(Action::Import), app.keys.text(Action::Record));
        let import = if import.is_empty() { "use File > Insert".into() } else { format!("press {import} to import") };
        let record = if record.is_empty() { "the record button".into() } else { format!("press {record}") };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            format!("Drop audio files here, {import}, or arm a track and {record} to record."),
            FontId::proportional(14.0),
            theme::TEXT_DIM,
        );
    }
}

/// A track's open take lanes: the takes greyed, with the stretches that play
/// lit in the track's colour, and the swipe in progress.
fn paint_takes(app: &App, painter: &egui::Painter, rect: Rect, row: usize, track: &ld_core::Track, base: Color32) {
    let view = &app.view;
    let project = &app.session.project;
    let height = view.take_height();
    let dim = theme::mix(theme::MUTED, base, 0.35);
    for lane in 0..view.open_lanes(row).min(track.takes.len()) {
        let top = view.lane_top(row, lane);
        if top > rect.bottom() || top + height < rect.top() {
            continue;
        }
        painter.hline(rect.x_range(), top + height, Stroke::new(1.0, theme::shade(theme::BORDER, 0.8)));
        let heard: Vec<Rect> = track
            .heard_parts(lane)
            .into_iter()
            .map(|(from, to)| Rect::from_min_max(Pos2::new(view.x(from), top + 2.0), Pos2::new(view.x(to), top + height - 2.0)))
            .collect();
        for clip in &track.takes[lane].clips {
            let bounds = Rect::from_min_max(
                Pos2::new(view.x(clip.start), top + 2.0),
                Pos2::new(view.x(clip.end()).max(view.x(clip.start) + 1.0), top + height - 2.0),
            );
            if !bounds.intersects(rect) {
                continue;
            }
            let path = clip.source.media().and_then(|id| project.media(id)).map(|m| &m.path);
            let media = path.and_then(|p| app.audio.library.get(p));
            let note = match path {
                Some(p) if app.failed.contains_key(p) => "file missing or unreadable",
                _ => "loading...",
            };
            let media = media.map(|m| &**m);
            paint_clip(painter, view, bounds, dim, false, 0.0, clip, media, note, false);
            // What plays is drawn again in the track's own colour.
            for lit in heard.iter().filter(|lit| lit.intersects(bounds)) {
                let lit_painter = painter.with_clip_rect(lit.intersect(painter.clip_rect()));
                paint_clip(&lit_painter, view, bounds, base, false, 0.0, clip, media, note, false);
            }
        }
        for lit in &heard {
            let bar = Rect::from_min_max(lit.min, Pos2::new(lit.right(), lit.top() + 2.0));
            painter.rect_filled(bar, CornerRadius::ZERO, theme::shade(base, 1.5));
        }
        if let Some(Drag::Comp { track: id, lane: swiped, anchor, to, .. }) = &app.drag {
            if *id == track.id && *swiped == lane {
                let (a, b) = (anchor.min(*to), anchor.max(*to));
                let area = Rect::from_min_max(Pos2::new(view.x(a), top + 1.0), Pos2::new(view.x(b), top + height - 1.0));
                painter.rect_stroke(area, CornerRadius::same(2), Stroke::new(1.5, Color32::WHITE), StrokeKind::Inside);
            }
        }
    }
}

/// Level of a clip's fades at `at` seconds from its start.
fn fade_level(clip: &Clip, at: f64) -> f32 {
    let mut level = 1.0;
    if at < clip.fade_in {
        level *= (at / clip.fade_in).max(0.0);
    }
    let left = clip.length - at;
    if left < clip.fade_out {
        level *= (left / clip.fade_out).max(0.0);
    }
    level as f32
}

#[allow(clippy::too_many_arguments)]
fn paint_clip(
    painter: &egui::Painter,
    view: &View,
    bounds: Rect,
    base: Color32,
    selected: bool,
    // 0 to 1 as the selection fades in.
    lit: f32,
    clip: &Clip,
    media: Option<&LoadedMedia>,
    note: &str,
    // Stretched, and its copy is still being made.
    waiting: bool,
) {
    let radius = CornerRadius::same(3);
    let body = theme::shade(base, 0.38 + 0.14 * lit);
    painter.rect_filled(bounds, radius, body);
    let header = Rect::from_min_size(bounds.min, Vec2::new(bounds.width(), CLIP_HEADER));
    painter.rect_filled(header, radius, theme::shade(base, 0.72));

    let wave = Rect::from_min_max(Pos2::new(bounds.left(), header.bottom() + 1.0), bounds.max - Vec2::new(0.0, 1.0));
    let visible = bounds.intersect(painter.clip_rect());
    match media {
        _ if clip.is_midi() => paint_notes(painter, view, wave, visible, base, clip),
        Some(media) => {
            let rate = f64::from(media.audio.sample_rate());
            let channels = media.audio.channel_count();
            let lane = wave.height() / channels as f32;
            let gain = db_to_gain(clip.gain_db);
            let color = theme::shade(base, 1.45);
            // One mesh of thin rectangles: a shape per pixel column costs far
            // more to lay out on every frame.
            let mut mesh = egui::Mesh::default();
            let columns = (visible.width().max(0.0) as usize + 1) * channels;
            mesh.reserve_triangles(columns * 2);
            mesh.reserve_vertices(columns * 4);
            let mut x = visible.left().floor();
            while x < visible.right() {
                let from = (view.time(x) - clip.start).max(0.0);
                let to = (view.time(x + 1.0) - clip.start).min(clip.length);
                if to > from {
                    let level = gain * fade_level(clip, (from + to) / 2.0);
                    for channel in 0..channels {
                        let (low, high) = media.peaks.range(
                            &media.audio,
                            channel,
                            (clip.offset + from * clip.speed) * rate,
                            (clip.offset + to * clip.speed) * rate,
                        );
                        let middle = wave.top() + lane * (channel as f32 + 0.5);
                        let half = lane * 0.47;
                        let y_high = middle - (high * level).clamp(-1.0, 1.0) * half;
                        let y_low = middle - (low * level).clamp(-1.0, 1.0) * half;
                        let column = Rect::from_min_max(Pos2::new(x, y_high), Pos2::new(x + 1.0, y_low.max(y_high + 1.0)));
                        mesh.add_colored_rect(column, color);
                    }
                }
                x += 1.0;
            }
            painter.add(egui::Shape::mesh(mesh));
        }
        None => {
            painter.with_clip_rect(visible).text(
                wave.center(),
                Align2::CENTER_CENTER,
                note,
                FontId::proportional(11.0),
                theme::TEXT_DIM,
            );
        }
    }

    // Fade lines and their handles.
    let in_x = bounds.left() + (clip.fade_in * view.zoom) as f32;
    let out_x = bounds.right() - (clip.fade_out * view.zoom) as f32;
    let stroke = Stroke::new(1.2, theme::TEXT);
    if clip.fade_in > 0.0 {
        painter.line_segment([Pos2::new(bounds.left(), wave.bottom()), Pos2::new(in_x, wave.top())], stroke);
    }
    if clip.fade_out > 0.0 {
        painter.line_segment([Pos2::new(out_x, wave.top()), Pos2::new(bounds.right(), wave.bottom())], stroke);
    }
    if selected && bounds.width() >= 18.0 && !clip.is_midi() {
        for x in [in_x.max(bounds.left() + 4.0), out_x.min(bounds.right() - 4.0)] {
            let handle = Rect::from_center_size(Pos2::new(x, bounds.top() + 4.0), Vec2::splat(7.0));
            painter.rect_filled(handle, CornerRadius::same(1), theme::TEXT);
        }
    }

    let mut label = clip.name.clone();
    if clip.gain_db != 0.0 {
        label = format!("{label}  {}", theme::format_db(clip.gain_db));
    }
    if clip.speed != 1.0 {
        label = format!("{label}  {}", speed_text(clip.speed));
    }
    if clip.pitch != 0.0 {
        label = format!("{label}  {}", pitch_text(clip.pitch));
    }
    if waiting {
        label = format!("{label}  (stretching...)");
    }
    // The name stays readable when the clip starts off-screen.
    let text_x = visible.left().max(bounds.left()) + 9.0;
    painter.with_clip_rect(header.intersect(painter.clip_rect())).text(
        Pos2::new(text_x, header.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(10.5),
        Color32::WHITE,
    );

    let edge = Stroke::new(1.0 + 0.5 * lit, theme::mix(theme::shade(base, 0.9), Color32::WHITE, lit));
    painter.rect_stroke(bounds, radius, edge, StrokeKind::Inside);
}

/// A MIDI item's notes as small bars, spread over the pitches it uses.
fn paint_notes(painter: &egui::Painter, view: &View, area: Rect, visible: Rect, base: Color32, clip: &Clip) {
    let painter = painter.with_clip_rect(visible.intersect(area));
    let heard: Vec<_> = clip.heard_notes().collect();
    if heard.is_empty() {
        return;
    }
    let low = heard.iter().map(|(n, ..)| n.pitch).min().unwrap_or(60);
    let high = heard.iter().map(|(n, ..)| n.pitch).max().unwrap_or(60);
    // At least an octave tall, so a few notes do not fill the item.
    let (low, high) = (low.min(high.saturating_sub(12)), high.max(low.saturating_add(12)).min(127));
    let rows = f32::from(high - low + 1);
    let row = ((area.height() - 4.0) / rows).clamp(1.0, 6.0);
    let used = row * rows;
    let top = area.top() + (area.height() - used) / 2.0;
    let color = theme::shade(base, 1.6);
    for (note, on, off) in heard {
        let y = top + f32::from(high - note.pitch) * row;
        let rect = Rect::from_min_max(
            Pos2::new(view.x(on), y),
            Pos2::new(view.x(off).max(view.x(on) + 2.0), y + (row - 1.0).max(1.0)),
        );
        if rect.intersects(visible) {
            painter.rect_filled(rect, CornerRadius::ZERO, color);
        }
    }
}

/// A clip's speed as shown: "0.8x".
pub(super) fn speed_text(speed: f64) -> String {
    let text = format!("{speed:.4}");
    format!("{}x", text.trim_end_matches('0').trim_end_matches('.'))
}

/// A clip's pitch as shown: "+2 st".
pub(super) fn pitch_text(pitch: f64) -> String {
    let text = format!("{:.2}", pitch.abs());
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{}{text} st", if pitch < 0.0 { "-" } else { "+" })
}

/// The edit cursor, and the playhead while playing.
fn paint_cursors(app: &App, ui: &Ui, rect: Rect) {
    let painter = ui.painter_at(rect);
    let line = |time: f64, color: Color32| {
        let x = app.view.x(time);
        if rect.x_range().contains(x) {
            painter.vline(x, rect.y_range(), Stroke::new(1.0, color));
        }
    };
    line(app.session.cursor, theme::CURSOR);
    if app.playing {
        let color = if app.recording_from.is_some() { theme::RECORD } else { theme::PLAYHEAD };
        line(app.position(), color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_zones() {
        let rect = Rect::from_min_size(Pos2::new(100.0, 0.0), Vec2::new(200.0, 80.0));
        let at = |x, y| zone_at(rect, Pos2::new(x, y), 40.0, 0.0);
        assert_eq!(at(140.0, 4.0), Zone::FadeIn);
        assert_eq!(at(296.0, 4.0), Zone::FadeOut, "an unused fade is grabbed at the corner");
        assert_eq!(at(102.0, 40.0), Zone::Left);
        assert_eq!(at(298.0, 40.0), Zone::Right);
        assert_eq!(at(200.0, 3.0), Zone::Gain);
        assert_eq!(at(200.0, 40.0), Zone::Body);
        let sliver = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(8.0, 80.0));
        assert_eq!(zone_at(sliver, Pos2::new(4.0, 40.0), 0.0, 0.0), Zone::Body);
    }

    #[test]
    fn zooming_keeps_the_time_under_the_pointer() {
        let mut view = View { lanes: Rect::from_min_size(Pos2::new(200.0, 0.0), Vec2::new(800.0, 400.0)), ..View::default() };
        view.scroll = 10.0;
        let before = view.time(600.0);
        view.zoom_around(3.0, 600.0);
        assert!((view.time(600.0) - before).abs() < 1.0e-9);
        assert!((view.x(before) - 600.0).abs() < 1.0e-2);
        view.zoom_around(1.0e-9, 600.0);
        assert_eq!(view.zoom, MIN_ZOOM);
        assert_eq!(view.scroll, 0.0, "never before the start");
    }

    #[test]
    fn a_smooth_zoom_glides_to_its_target_and_keeps_the_time_under_the_pointer() {
        let mut view = View { lanes: Rect::from_min_size(Pos2::new(200.0, 0.0), Vec2::new(800.0, 400.0)), ..View::default() };
        view.scroll = 10.0;
        let (start, before) = (view.zoom, view.time(600.0));
        view.zoom_smoothly(2.0, 600.0);
        view.zoom_smoothly(1.5, 600.0);
        assert_eq!(view.zoom, start, "nothing moves until a frame passes");
        assert!(view.ease_zoom(1.0 / 60.0));
        let first = view.zoom;
        assert!(first > start && first < start * 3.0, "part of the way: {first}");
        let mut frames = 1;
        while view.ease_zoom(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 120, "never settles");
            assert!((view.time(600.0) - before).abs() < 1.0e-9);
        }
        assert!(frames < 30, "took {frames} frames");
        assert!((view.zoom - start * 3.0).abs() < 1.0e-9);
        assert!((view.time(600.0) - before).abs() < 1.0e-9);
    }
}
