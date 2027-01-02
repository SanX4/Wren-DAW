//! What is being recorded, drawn on its track while it is recorded and until
//! the finished take is on the track.

use super::App;
use super::arrange;
use super::theme;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind};
use ld_core::Track;
use ld_engine::record::LiveTake;

/// The recording being drawn, and how it lies on the timeline.
#[derive(Default)]
pub(super) struct Live {
    pub(super) takes: Vec<LiveTake>,
    /// Where the files' first sample belongs, as far as is known.
    pub(super) start: f64,
    pub(super) looped: Option<(f64, f64)>,
    pub(super) punch: Option<(f64, f64)>,
    /// How long each time round the loop was, when the Speed Trainer ran.
    pub(super) laps: Vec<f64>,
}

/// A stretch of the timeline and the part of the file heard there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Piece {
    pub(super) from: f64,
    pub(super) to: f64,
    /// Seconds into the file at `from`.
    pub(super) file: f64,
    /// From this time round the loop, not the one before.
    pub(super) fresh: bool,
}

impl Live {
    /// Where `recorded` seconds of audio lie. Round a loop the newest time
    /// round is drawn over the one before it, which shows until it is reached.
    pub(super) fn pieces(&self, recorded: f64) -> Vec<Piece> {
        if recorded <= 0.0 {
            return Vec::new();
        }
        let start = self.start;
        let whole = |from: f64, to: f64, file: f64, fresh| Piece { from, to, file, fresh };
        let mut pieces = match self.looped {
            Some((loop_start, loop_end)) => {
                let lap = |round: usize| self.laps.get(round).or(self.laps.last()).copied().unwrap_or(loop_end - loop_start).max(0.01);
                let first = loop_start + lap(0) - start;
                if recorded <= first {
                    vec![whole(start, start + recorded, 0.0, true)]
                } else {
                    // Where this time round begins in the file, and the one before.
                    let (mut round, mut at) = (1, first);
                    while round < self.laps.len() && recorded - at > lap(round) {
                        at += lap(round);
                        round += 1;
                    }
                    let more = ((recorded - at) / lap(round)).ceil().max(1.0) - 1.0;
                    at += more * lap(round);
                    round += more as usize;
                    let now = loop_start + recorded - at;
                    let mut pieces = vec![whole(loop_start, now, at, true)];
                    if start < loop_start {
                        pieces.insert(0, whole(start, loop_start, 0.0, true));
                    }
                    // The first time round may have begun inside the loop.
                    let began = if round == 1 { start.max(loop_start) } else { loop_start };
                    let end = loop_start + lap(round - 1);
                    let from = now.max(began);
                    if from < end {
                        pieces.push(whole(from, end, at - (end - from), false));
                    }
                    pieces
                }
            }
            None => vec![whole(start, start + recorded, 0.0, true)],
        };
        let (from, to) = self.punch.unwrap_or((0.0, f64::INFINITY));
        for piece in &mut pieces {
            let cut = (from - piece.from).max(0.0);
            piece.from += cut;
            piece.file += cut;
            piece.to = piece.to.min(to);
        }
        pieces.retain(|p| p.to > p.from);
        pieces
    }
}

/// The place on the timeline is worked out anew as the driver reports its
/// delay; a smaller change than this is not worth a twitch in the picture.
const STEADY_SECONDS: f64 = 0.01;

impl App {
    /// Follows the running recording, and afterwards lets go of each take once
    /// it has been read back.
    pub(super) fn follow_live_takes(&mut self) {
        if self.recording_from.is_none() {
            let loading = &self.loading_takes;
            self.live.takes.retain(|t| loading.iter().any(|l| l.path == t.path));
            return;
        }
        let laps = self.session.project.song_laps(&self.trainer_speeds_so_far());
        if self.live.laps != laps {
            self.live.laps = laps;
        }
        if let Some(start) = self.recording_start()
            && (start - self.live.start).abs() > STEADY_SECONDS
        {
            self.live.start = start;
        }
    }
}

/// Draws the recording on its track: with red round it while it runs, as an
/// item once it has stopped.
pub(super) fn paint(app: &App, painter: &egui::Painter, top: f32, track: &Track, base: Color32) {
    let view = &app.view;
    let recording = app.recording_from.is_some();
    let t = theme::c();
    for take in app.live.takes.iter().filter(|l| l.track == track.id) {
        let Ok(peaks) = take.peaks.lock() else { continue };
        let rate = f64::from(take.sample_rate);
        for piece in app.live.pieces(peaks.frames() as f64 / rate) {
            let area = Rect::from_min_max(
                Pos2::new(view.x(piece.from), top + 2.0),
                Pos2::new(view.x(piece.to), top + view.track_height - 2.0),
            );
            if !area.intersects(painter.clip_rect()) {
                continue;
            }
            // Opaque, so that what is being replaced does not show through.
            let shade = if recording { theme::mix(t.island, t.red, 0.2) } else { theme::mix(t.island, base, 0.2) };
            let corner = if recording { 0.0 } else { arrange::CLIP_RADIUS.min(area.width() / 2.0) };
            painter.rect_filled(area, CornerRadius::same(corner as u8), shade);
            // As high as in the finished item, so that nothing jumps.
            let wave = arrange::wave_area(area);
            // The time round before this one steps back.
            let ink = if piece.fresh { base } else { theme::mix(shade, base, 0.35) };
            arrange::paint_wave(painter, wave, wave.intersect(painter.clip_rect()), peaks.channels(), ink, |channel, x| {
                let from = (view.time(x) - piece.from).max(0.0);
                let to = (view.time(x + 1.0) - piece.from).min(piece.to - piece.from);
                (to > from).then(|| peaks.look(channel, (piece.file + from) * rate, (piece.file + to) * rate))
            });
        }
    }
}

/// The red outline of what is being recorded.
pub(super) fn outline(painter: &egui::Painter, area: Rect) {
    let corner = CornerRadius::same(arrange::CLIP_RADIUS.min(area.width() / 2.0) as u8);
    painter.rect_stroke(area, corner, Stroke::new(1.5, theme::c().red), StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(from: f64, to: f64, file: f64, fresh: bool) -> Piece {
        Piece { from, to, file, fresh }
    }

    #[test]
    fn a_recording_lies_where_it_began() {
        let live = Live { start: 2.0, ..Default::default() };
        assert_eq!(live.pieces(0.0), []);
        assert_eq!(live.pieces(1.5), [piece(2.0, 3.5, 0.0, true)]);
        let early = Live { start: -0.5, ..Default::default() };
        assert_eq!(early.pieces(1.5), [piece(0.0, 1.0, 0.5, true)], "what is before the start is cut off");
    }

    #[test]
    fn round_a_loop_the_newest_time_round_covers_the_one_before() {
        // From 3 s, round a loop from 2 to 6.
        let live = Live { start: 3.0, looped: Some((2.0, 6.0)), ..Default::default() };
        assert_eq!(live.pieces(2.0), [piece(3.0, 5.0, 0.0, true)]);
        // Half a second into the second time round, the first shows from 3 s.
        assert_eq!(live.pieces(3.5), [piece(2.0, 2.5, 3.0, true), piece(3.0, 6.0, 0.0, false)]);
        assert_eq!(live.pieces(5.0), [piece(2.0, 4.0, 3.0, true), piece(4.0, 6.0, 1.0, false)]);
        // A second into the third.
        assert_eq!(live.pieces(8.0), [piece(2.0, 3.0, 7.0, true), piece(3.0, 6.0, 4.0, false)]);
    }

    #[test]
    fn what_was_recorded_on_the_way_into_a_loop_stays() {
        let live = Live { start: 1.0, looped: Some((2.0, 4.0)), ..Default::default() };
        assert_eq!(live.pieces(3.5), [piece(1.0, 2.0, 0.0, true), piece(2.0, 2.5, 3.0, true), piece(2.5, 4.0, 1.5, false)]);
        assert_eq!(live.pieces(5.5), [piece(1.0, 2.0, 0.0, true), piece(2.0, 2.5, 5.0, true), piece(2.5, 4.0, 3.5, false)]);
    }

    #[test]
    fn times_round_of_different_lengths_are_followed() {
        // The Speed Trainer: 4 s, then 3, then 2 for all after.
        let live = Live { looped: Some((0.0, 4.0)), laps: vec![4.0, 3.0, 2.0], ..Default::default() };
        assert_eq!(live.pieces(5.0), [piece(0.0, 1.0, 4.0, true), piece(1.0, 4.0, 1.0, false)]);
        assert_eq!(live.pieces(9.5), [piece(0.0, 0.5, 9.0, true), piece(0.5, 2.0, 7.5, false)]);
    }

    #[test]
    fn a_punch_in_shows_only_what_it_replaces() {
        let live = Live { start: 1.0, punch: Some((3.0, 5.0)), ..Default::default() };
        assert_eq!(live.pieces(1.5), []);
        assert_eq!(live.pieces(3.0), [piece(3.0, 4.0, 2.0, true)]);
        assert_eq!(live.pieces(9.0), [piece(3.0, 5.0, 2.0, true)]);
    }
}
