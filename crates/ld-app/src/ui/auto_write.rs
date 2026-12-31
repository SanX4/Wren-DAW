//! Writing automation while the song plays: with **Write automation** on, a
//! fader, pan knob, send level or effect setting that is moved writes its
//! moves into its lane, and the control itself stays where it was. Each pass,
//! from play to stop, is one undo step.
//!
//! A level or a pan writes while it is held and goes back to its line when
//! let go. A switch or a list stays where it was put until the song stops.

use super::automation::{self, LaneKey, Owner};
use super::{App, theme};
use eframe::egui::{self, CornerRadius, Pos2, Rect, RichText, Stroke, StrokeKind, Ui, Vec2};
use ld_core::{AutoTarget, Envelope, MAX_VOLUME_DB, MIN_VOLUME_DB, TrackId, db_to_fader, fader_to_db, lane_to_pan, pan_to_lane};

/// One pass of writing, from play to stop.
#[derive(Default)]
pub(super) struct Pass {
    touches: Vec<Touch>,
    /// Where the song was last seen playing. Once stopped, the playhead has
    /// gone back to where it started, so this is where the pass ends.
    until: f64,
}

/// A setting being written.
struct Touch {
    key: LaneKey,
    /// When the last value was written, and the value.
    last: (f64, f32),
    /// The envelope as it was before, which the line goes back to.
    before: Option<Envelope>,
    /// The value with no envelope: the control itself.
    rest: f32,
    /// A switch or a list, which stays until the song stops.
    steps: bool,
    /// Written in this frame.
    fresh: bool,
    /// Moved in a plugin's window, which Wren does not see held: it goes on
    /// for [`LINGER`] seconds after the plugin last reported it moving.
    linger: bool,
    /// When it was last written.
    written: f64,
}

/// See [`Touch::linger`].
const LINGER: f64 = 0.5;

/// The song has jumped if it is this far on from where it was a frame ago, in
/// seconds, or this far back.
const JUMP_ON: f64 = 0.5;
const JUMP_BACK: f64 = 0.02;

/// Whether moving a control now writes automation.
pub(super) fn writing(app: &App) -> bool {
    app.auto_write && app.playing
}

/// Writes `height`, as the lane draws it, for a setting that is being moved.
/// True if it was written, in which case the control itself is left alone.
pub(super) fn touch(app: &mut App, owner: Owner, target: &AutoTarget, height: f32) -> bool {
    write(app, owner, target, height, false)
}

/// [`touch`] for a setting moved in a plugin's window.
pub(super) fn touch_from_plugin(app: &mut App, owner: Owner, target: &AutoTarget, height: f32) -> bool {
    write(app, owner, target, height, true)
}

fn write(app: &mut App, owner: Owner, target: &AutoTarget, height: f32, linger: bool) -> bool {
    if !writing(app) {
        return false;
    }
    follow_jump(app, true);
    let project = &app.session.project;
    let Some(kind) = automation::kind(project, owner, target, &app.view.plugin_settings) else { return false };
    if !project.can_automate(owner, target) {
        return false;
    }
    let value = automation::stored_height(kind, height);
    let time = app.position();
    let pass = match &mut app.auto_pass {
        Some(pass) => pass,
        None => {
            // Points are about to be added among those chosen.
            app.auto_chosen = None;
            app.session.hold("Record automation");
            app.auto_pass.insert(Pass { touches: Vec::new(), until: time })
        }
    };
    let key = (owner, target.clone());
    let project = &mut app.session.project;
    match pass.touches.iter_mut().find(|t| t.key == key) {
        Some(touch) => {
            project.write_auto(owner, target, touch.last.0, time.max(touch.last.0), value);
            touch.last = (time.max(touch.last.0), value);
            touch.fresh = true;
            touch.written = time;
        }
        None => {
            let before = project.envelope(owner, target).cloned();
            let rest = automation::stored_height(kind, automation::resting_height(kind));
            let was = before.as_ref().map_or(rest, |e| e.value_at(time));
            project.write_auto_start(owner, target, time, was, value);
            let steps = automation::is_steps(kind);
            if steps {
                project.set_auto_steps(owner, target);
            }
            pass.touches.push(Touch { key, last: (time, value), before, rest, steps, fresh: true, linger, written: time });
        }
    }
    true
}

/// Round a loop, or when the playhead is sent elsewhere, what was being
/// written ends where the song was, and what is still `held` goes on from
/// where it is now. What lies between is not written over.
fn follow_jump(app: &mut App, held: bool) {
    let position = app.position();
    let Some(pass) = app.auto_pass.as_mut().filter(|_| app.playing) else { return };
    if (pass.until - JUMP_BACK..=pass.until + JUMP_ON).contains(&position) {
        return;
    }
    let until = pass.until;
    let project = &mut app.session.project;
    pass.touches.retain_mut(|touch| {
        let (owner, target) = (touch.key.0, &touch.key.1);
        let (from, value) = touch.last;
        let end = until.max(from);
        let after = touch.before.as_ref().map_or(touch.rest, |e| e.value_at(end));
        project.write_auto_end(owner, target, from, end, value, after);
        if !(touch.steps || held || touch.linger) {
            return false;
        }
        touch.before = project.envelope(owner, target).cloned();
        let was = touch.before.as_ref().map_or(touch.rest, |e| e.value_at(position));
        project.write_auto_start(owner, target, position, was, value);
        touch.last = (position, value);
        true
    });
    pass.until = position;
}

/// After each frame: what is held goes on being written, what was let go
/// goes back to its line, and a pass ends when the song stops.
pub(super) fn after_frame(app: &mut App, held: bool) {
    follow_jump(app, held);
    let playing = app.playing;
    let position = app.position();
    let Some(pass) = &mut app.auto_pass else { return };
    if playing {
        pass.until = pass.until.max(position);
    }
    let now = pass.until;
    let ending = !(app.auto_write && app.playing);
    let project = &mut app.session.project;
    pass.touches.retain_mut(|touch| {
        let (owner, target) = (&touch.key.0, &touch.key.1);
        let lingering = touch.linger && now - touch.written < LINGER;
        let going_on = !ending && (touch.steps || held || lingering);
        if !touch.fresh && now > touch.last.0 {
            project.write_auto(*owner, target, touch.last.0, now, touch.last.1);
            touch.last.0 = now;
        }
        touch.fresh = false;
        if !going_on {
            let after = touch.before.as_ref().map_or(touch.rest, |e| e.value_at(touch.last.0));
            project.write_auto_end(*owner, target, touch.last.0, touch.last.0, touch.last.1, after);
        }
        going_on
    });
    if ending {
        app.auto_pass = None;
        app.session.let_go();
    }
}

/// Ends a pass at once, as when the song stops and before undo, so that what
/// is done next is a step of its own.
pub(super) fn finish(app: &mut App) {
    if app.auto_pass.is_some() {
        let playing = app.playing;
        app.playing = false;
        after_frame(app, false);
        app.playing = playing;
    }
}

/// The level a fader shows: while automation is being written, what the lane plays.
pub(super) fn heard_volume(app: &App, owner: Owner, fader: f32) -> f32 {
    heard(app, owner, &AutoTarget::Volume).map_or(fader, fader_to_db)
}

/// The pan a knob shows: while automation is being written, what the lane plays.
pub(super) fn heard_pan(app: &App, owner: Owner, knob: f32) -> f32 {
    heard(app, owner, &AutoTarget::Pan).map_or(knob, lane_to_pan)
}

fn heard(app: &App, owner: Owner, target: &AutoTarget) -> Option<f32> {
    // Otherwise moving the control sets the control, so that is what it shows.
    if !writing(app) {
        return None;
    }
    let project = &app.session.project;
    let envelope = project.envelope(owner, target)?;
    let kind = automation::kind(project, owner, target, &app.view.plugin_settings)?;
    Some(automation::shown_height(kind, envelope.value_at(app.position())))
}

/// Writes a level or a pan for track `held`, set to `to`, and for the other
/// tracks moving with it by as much.
pub(super) fn touch_tracks(app: &mut App, held: TrackId, tracks: &[TrackId], target: &AutoTarget, to: f32) {
    let now = |app: &App, id: TrackId| {
        let track = app.session.project.track(id);
        match target {
            AutoTarget::Pan => heard_pan(app, Some(id), track.map_or(0.0, |t| t.pan)),
            _ => heard_volume(app, Some(id), track.map_or(0.0, |t| t.volume_db)),
        }
    };
    let by = to - now(app, held);
    for &id in tracks {
        let value = if id == held { to } else { now(app, id) + by };
        let height = match target {
            AutoTarget::Pan => pan_to_lane(value.clamp(-1.0, 1.0)),
            _ => db_to_fader(value.clamp(MIN_VOLUME_DB, MAX_VOLUME_DB)),
        };
        touch(app, Some(id), target, height);
    }
}

/// While writing is on, the timeline has a red edge and says so in its corner.
pub(super) fn show_writing(app: &App, ui: &mut Ui, lanes: Rect) {
    if !app.auto_write {
        return;
    }
    let red = theme::c().red;
    ui.painter().rect_stroke(lanes.shrink(1.0), CornerRadius::same(4), Stroke::new(2.0, red), StrokeKind::Inside);
    let words = "Writing automation";
    let text = RichText::new(words).size(11.5).color(theme::c().text);
    let galley = ui.painter().layout_no_wrap(words.to_string(), theme::medium(11.5), theme::c().text);
    let size = galley.size() + Vec2::new(20.0, 8.0);
    let place = Rect::from_min_size(Pos2::new(lanes.right() - size.x - 10.0, lanes.top() + 8.0), size);
    ui.painter().rect_filled(place, CornerRadius::same(10), red.gamma_multiply(0.85));
    let label = ui.put(place, egui::Label::new(text.font(theme::medium(11.5))).selectable(false));
    label.on_hover_text("Faders, knobs and effect settings moved while playing are written into their lanes. Switch it off with the button beside Record.");
}
