//! Pages that lie side by side, such as the sidebar's tabs and the two
//! screens: turning to another slides it in from the side it lies on, while
//! the one before it leaves by the other.
//!
//! Only the picture moves. Everything can be clicked where it will be from the
//! first moment, so nobody waits for the slide.

use super::theme;
use eframe::egui::{self, LayerId, Rect, Ui, Vec2, emath::TSTransform, epaint::ClippedShape, layers::ShapeIdx};

/// How long a page takes to slide in, in seconds.
pub(super) const TURN: f32 = 0.42;

/// What is remembered of a row of pages from one frame to the next.
#[derive(Default)]
pub(super) struct Pages {
    /// The page that shows, by its place in the row, and when it last did.
    shown: Option<(usize, u64)>,
    /// What it looked like in the last frame.
    picture: Vec<ClippedShape>,
    turn: Option<Turn>,
}

/// A slide under way.
struct Turn {
    from: usize,
    picture: Vec<ClippedShape>,
    start: f64,
    /// How far along it began: more than 0 if it turns an unfinished one back.
    begin: f32,
}

impl Turn {
    /// How far along it is at `now`, from 0 to 1, and whether it is over.
    fn at(&self, now: f64) -> (f32, bool) {
        let t = ((now - self.start) as f32 / TURN).max(0.0);
        (self.begin + (1.0 - self.begin) * theme::spring(t), t >= 1.0)
    }
}

impl Pages {
    /// Draws page `place` with `add`. All of it is in `area`, which is what it
    /// slides across.
    pub fn show(&mut self, ui: &mut Ui, place: usize, area: Rect, add: impl FnOnce(&mut Ui)) {
        let ctx = ui.ctx().clone();
        let (now, frame, layer) = (ctx.input(|i| i.time), ctx.cumulative_frame_nr(), ui.layer_id());
        match self.shown {
            // After being out of sight it is simply there.
            Some((_, then)) if frame > then + 1 => *self = Pages::default(),
            Some((was, _)) if was != place => {
                let back = self.turn.as_ref().filter(|t| t.from == place).map(|t| 1.0 - t.at(now).0);
                let picture = std::mem::take(&mut self.picture);
                self.turn = Some(Turn { from: was, picture, start: now, begin: back.unwrap_or(0.0) });
            }
            _ => {}
        }
        self.shown = Some((place, frame));

        let first = next(&ctx, layer);
        add(ui);
        self.picture = ctx.graphics(|g| g.get(layer).map_or_else(Vec::new, |list| list.all_entries().skip(first.0).cloned().collect()));

        let Some(turn) = self.turn.take() else { return };
        let (gone, over) = turn.at(now);
        if over {
            return;
        }
        // To a page further right, everything moves to the left.
        let way = if place > turn.from { -1.0 } else { 1.0 };
        let width = area.width();
        slide(&ctx, layer, first, way * (gone - 1.0) * width, area);
        let second = next(&ctx, layer);
        ctx.graphics_mut(|g| {
            let list = g.entry(layer);
            for shape in &turn.picture {
                list.add(shape.clip_rect, shape.shape.clone());
            }
        });
        slide(&ctx, layer, second, way * gone * width, area);
        self.turn = Some(turn);
        ctx.request_repaint();
    }

    /// Whether a page is on its way.
    #[cfg(test)]
    pub fn turning(&self) -> bool {
        self.turn.is_some()
    }
}

/// Where the next shape of `layer` goes.
fn next(ctx: &egui::Context, layer: LayerId) -> ShapeIdx {
    ctx.graphics(|g| ShapeIdx(g.get(layer).map_or(0, |list| list.next_idx().0)))
}

/// Moves what was drawn since `first` by `by` points, cut off at `area`.
fn slide(ctx: &egui::Context, layer: LayerId, first: ShapeIdx, by: f32, area: Rect) {
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx();
        list.transform_after_rounding_range(first, end, TSTransform::from_translation(Vec2::new(by, 0.0)));
        for index in first.0..end.0 {
            list.mutate_shape(ShapeIdx(index), |shape| shape.clip_rect = shape.clip_rect.intersect(area));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, Pos2, Shape};

    const AREA: Rect = Rect { min: Pos2::new(100.0, 0.0), max: Pos2::new(300.0, 100.0) };
    const COLORS: [Color32; 3] = [Color32::RED, Color32::GREEN, Color32::BLUE];

    /// Draws page `place` at `time`, and returns how far each page that can be
    /// seen is from its place.
    fn draw(ctx: &egui::Context, pages: &mut Pages, place: usize, time: f64) -> Vec<(usize, f32)> {
        let input = egui::RawInput { time: Some(time), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            pages.show(ui, place, AREA, |ui| {
                ui.painter().rect_filled(AREA, 0.0, COLORS[place]);
            });
        });
        output.textures_delta.clear();
        let mut seen = Vec::new();
        for shape in &output.shapes {
            let Shape::Rect(rect) = &shape.shape else { continue };
            let Some(page) = COLORS.iter().position(|&c| c == rect.fill) else { continue };
            assert!(!pages.turning() || AREA.contains_rect(shape.clip_rect) || !shape.clip_rect.is_positive(), "drawn outside its area");
            seen.push((page, shape.transform_after_tessellation.translation.x));
        }
        seen
    }

    #[test]
    fn the_next_page_comes_from_the_right_and_pushes_the_last_one_out() {
        let (ctx, mut pages) = (egui::Context::default(), Pages::default());
        assert_eq!(draw(&ctx, &mut pages, 0, 1.0), [(0, 0.0)], "the first is simply there");
        assert_eq!(draw(&ctx, &mut pages, 1, 1.1), [(1, 200.0), (0, 0.0)]);
        let mut before = 200.0;
        for step in 1..8 {
            let seen = draw(&ctx, &mut pages, 1, 1.1 + f64::from(step) * 0.03);
            let &[(1, new), (0, old)] = &seen[..] else { panic!("{seen:?}") };
            assert!(new < before && new > 0.0, "{new}");
            assert!((old - (new - 200.0)).abs() < 0.01, "side by side");
            before = new;
        }
        assert_eq!(draw(&ctx, &mut pages, 1, 2.0), [(1, 0.0)]);
        // And back from the left.
        assert_eq!(draw(&ctx, &mut pages, 0, 2.1), [(0, -200.0), (1, 0.0)]);
    }

    #[test]
    fn turning_back_half_way_goes_on_from_where_the_pages_are() {
        let (ctx, mut pages) = (egui::Context::default(), Pages::default());
        draw(&ctx, &mut pages, 0, 1.0);
        draw(&ctx, &mut pages, 1, 1.1);
        let half = draw(&ctx, &mut pages, 1, 1.2);
        let back = draw(&ctx, &mut pages, 0, 1.2);
        let place = |seen: &[(usize, f32)], page| seen.iter().find(|s| s.0 == page).unwrap().1;
        for page in [0, 1] {
            assert!((place(&half, page) - place(&back, page)).abs() < 0.5, "{half:?} then {back:?}");
        }
    }

    #[test]
    fn a_page_changed_while_out_of_sight_does_not_slide() {
        let (ctx, mut pages) = (egui::Context::default(), Pages::default());
        draw(&ctx, &mut pages, 0, 1.0);
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
            output.textures_delta.clear();
        }
        assert_eq!(draw(&ctx, &mut pages, 2, 2.0), [(2, 0.0)]);
    }
}
