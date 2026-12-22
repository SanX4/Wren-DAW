//! The metronome drawing on the Practice screen: a steel coffin with a sword
//! swinging from a skull, and a guitar pick for its weight.
//!
//! It is quiet between beats. On each beat the skull's eyes light and its jaw
//! drops, a few sparks fly off the sword, and the body takes the hit; all of
//! it harder on the first beat. Solid colours only.

use super::theme;
use eframe::egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, Vec2};

const STEEL: Color32 = Color32::from_rgb(222, 222, 228);
const STEEL_DARK: Color32 = Color32::from_rgb(122, 122, 132);
const BONE: Color32 = Color32::from_rgb(206, 206, 212);

/// How far the sword leans at the end of its swing, in radians.
const REACH: f32 = 0.42;
/// One pixel of the skull.
const CELL: f32 = 4.0;

const SKULL: [&str; 12] = [
    "...#######...",
    "..#########..",
    ".###########.",
    ".###########.",
    ".###########.",
    ".##..###..##.",
    ".#....#....#.",
    ".#....#....#.",
    ".##..###..##.",
    "..####.####..",
    "..###...###..",
    "...#.#.#.#...",
];
const JAW: [&str; 3] = ["...#.#.#.#...", "...#######...", "....#####...."];

/// Everything the drawing depends on.
#[derive(Clone, Copy)]
pub(super) struct Pose {
    /// -1 at the left end of the swing, 1 at the right.
    pub swing: f32,
    /// Seconds since the last beat; `None` when stopped.
    pub beat: Option<f32>,
    /// The last beat was the first of its bar.
    pub first: bool,
    /// 0 when stopped, 1 when running, in between as it wakes.
    pub power: f32,
    /// How far up the blade the pick sits, from 0 (fastest) to 1 (slowest).
    pub weight: f32,
}

/// Where the sword is, `frac` of the way from one beat to the next: at one end
/// exactly on each beat. It hangs at the ends and whips through the middle.
pub(super) fn swing(frac: f32, side: f32) -> f32 {
    side * (std::f32::consts::FRAC_PI_2 * (std::f32::consts::PI * frac).cos()).sin()
}

pub(super) fn draw(painter: &Painter, rect: Rect, pose: Pose) {
    let force = if pose.first { 1.0 } else { 0.55 };
    let hit = pose.beat.map_or(0.0, |age| force * (-age / 0.13).exp());
    // The body takes the blow and springs back; its foot stays put.
    let body = rect.translate(Vec2::new(0.0, 3.0 * hit));
    let cx = rect.center().x;
    let pivot = Pos2::new(cx, body.bottom() - 84.0);

    coffin(painter, body);
    foot(painter, rect);
    // A blade rings for a moment after it stops dead.
    let ring = pose.beat.map_or(0.0, |age| 0.035 * force * (-age * 13.0).exp() * (age * 75.0).sin());
    let angle = pose.swing * REACH + ring;
    let length = pivot.y - body.top() - 6.0;
    marks(painter, pivot, length - 64.0, angle, pose.power);
    let hilt = sword(painter, pivot, angle, length, pose);
    skull(painter, Pos2::new(cx, pivot.y - 7.0), hit, pose.power);
    if let Some(age) = pose.beat {
        sparks(painter, hilt, pose.swing.signum(), age, pose.first);
    }
}

/// A rounded slab.
fn foot(painter: &Painter, rect: Rect) {
    let slab = Rect::from_min_max(Pos2::new(rect.left() + 12.0, rect.bottom() - 15.0), Pos2::new(rect.right() - 12.0, rect.bottom()));
    painter.rect_filled(slab, CornerRadius::same(7), theme::c().wood_edge);
}

/// A filled shape whose corners are round by `radius`.
fn rounded(painter: &Painter, points: Vec<Pos2>, radius: f32, color: Color32) {
    for &at in &points {
        painter.circle_filled(at, radius, color);
    }
    painter.add(Shape::convex_polygon(points, color, Stroke::new(2.0 * radius, color)));
}

/// The coffin's outline, `inset` pixels in from its edge.
fn outline(rect: Rect, inset: f32) -> Vec<Pos2> {
    let cx = rect.center().x;
    let (top, bottom) = (rect.top() + inset, rect.bottom() - 14.0 - inset);
    let shoulder = rect.top() + 62.0;
    [(34.0, top), (70.0, shoulder), (42.0, bottom)]
        .into_iter()
        .flat_map(|(half, y)| [(1.0, half, y), (-1.0, half, y)])
        .map(|(side, half, y)| Pos2::new(cx + side * (half - inset), y))
        .collect::<Vec<_>>()
        .chunks(2)
        .flat_map(|pair| pair.to_vec())
        .collect()
}

fn coffin(painter: &Painter, rect: Rect) {
    // Right side down, left side back up.
    let ring = |inset: f32| {
        let p = outline(rect, inset);
        vec![p[0], p[2], p[4], p[5], p[3], p[1]]
    };
    let t = theme::c();
    rounded(painter, ring(9.0), 9.0, t.wood_edge);
    rounded(painter, ring(11.0), 9.0, t.wood);
    rounded(painter, ring(17.0), 6.0, t.wood_inside);
}

/// The violet that shows on the dark inside, in either theme.
fn violet() -> Color32 {
    theme::of(true).violet
}

/// Notches on an arc. Those the sword passes light up.
fn marks(painter: &Painter, pivot: Pos2, radius: f32, angle: f32, power: f32) {
    for i in -3..=3 {
        let at = i as f32 / 3.0 * REACH;
        let near = (1.0 - (at - angle).abs() / 0.26).max(0.0) * power;
        let dir = Vec2::new(at.sin(), -at.cos());
        let long = if i % 3 == 0 { 10.0 } else { 6.0 };
        let color = theme::mix(theme::mix(theme::c().wood_inside, STEEL_DARK, 0.6), violet(), near);
        painter.line_segment([pivot + dir * radius, pivot + dir * (radius + long)], Stroke::new(2.0, color));
    }
}

/// The sword, point down in the skull. Returns its pommel.
fn sword(painter: &Painter, pivot: Pos2, angle: f32, length: f32, pose: Pose) -> Pos2 {
    let dir = Vec2::new(angle.sin(), -angle.cos());
    let across = Vec2::new(dir.y, -dir.x);
    let at = |along: f32, side: f32| pivot + dir * along + across * side;
    let polygon = |points: &[(f32, f32)], color: Color32| {
        let points = points.iter().map(|&(along, side)| at(along, side)).collect();
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    };
    let guard = length - 30.0;
    // Two flat halves, one in shade, make the blade's ridge.
    polygon(&[(0.0, 0.0), (guard, 0.0), (guard, 4.5), (0.0, 2.5)], STEEL);
    polygon(&[(0.0, 0.0), (guard, 0.0), (guard, -4.5), (0.0, -2.5)], STEEL_DARK);
    // Grip, crossguard with swept ends, pommel.
    painter.line_segment([at(guard, 0.0), at(length - 4.0, 0.0)], Stroke::new(5.0, theme::mix(theme::c().wood_inside, STEEL_DARK, 0.4)));
    for i in 0..3 {
        let up = guard + 8.0 + i as f32 * 6.0;
        painter.line_segment([at(up, -3.0), at(up + 2.0, 3.0)], Stroke::new(1.0, STEEL_DARK));
    }
    for side in [-1.0, 1.0] {
        polygon(&[(guard - 3.0, 0.0), (guard + 4.0, 0.0), (guard - 1.0, side * 18.0), (guard - 6.0, side * 18.0)], STEEL);
    }
    let pommel = at(length - 2.0, 0.0);
    painter.circle_filled(pommel, 5.0, STEEL);
    painter.circle_filled(pommel, 2.0, STEEL_DARK);

    // The pick grips the blade, its point down.
    let mid = 34.0 + (guard - 62.0) * pose.weight.clamp(0.0, 1.0);
    let pick = [(-13.0, 0.0), (-4.0, 8.5), (6.0, 10.5), (9.5, 6.0), (10.0, 0.0), (9.5, -6.0), (6.0, -10.5), (-4.0, -8.5)];
    let points = pick.iter().map(|&(along, side)| at(mid + along, side)).collect();
    painter.add(Shape::convex_polygon(points, violet(), Stroke::new(1.5, theme::c().wood_inside)));
    pommel
}

/// The skull around the sword's point: `top` is the middle of its crown.
fn skull(painter: &Painter, top: Pos2, hit: f32, power: f32) {
    let bone = theme::mix(BONE, Color32::WHITE, hit);
    let left = top.x - CELL * 6.5;
    let pixels = |rows: &[&str], y: f32| {
        for (row, line) in rows.iter().enumerate() {
            // Runs of pixels in one piece, so no seams show.
            let mut start = None;
            for (i, c) in line.chars().chain(['.']).enumerate() {
                match (c, start) {
                    ('#', None) => start = Some(i),
                    ('.', Some(from)) => {
                        let min = Pos2::new(left + from as f32 * CELL, y + row as f32 * CELL);
                        let size = Vec2::new((i - from) as f32 * CELL, CELL);
                        painter.rect_filled(Rect::from_min_size(min, size), CornerRadius::ZERO, bone);
                        start = None;
                    }
                    _ => {}
                }
            }
        }
    };
    // A dark mouth and sockets, so the steel behind never shows through.
    let drop = (7.0 * hit).round();
    for (column, row, columns, rows, more) in [(2.0, 5.0, 9.0, 4.0, 0.0), (3.0, 9.0, 7.0, 4.0, drop)] {
        let min = Pos2::new(left + column * CELL, top.y + row * CELL);
        let back = Rect::from_min_size(min, Vec2::new(columns * CELL, rows * CELL + more));
        painter.rect_filled(back, CornerRadius::ZERO, theme::c().wood_inside);
    }
    pixels(&JAW, top.y + 12.0 * CELL + drop);
    pixels(&SKULL, top.y);
    // The eyes: dark when stopped, dim while it runs, full on the beat.
    let glow = power * (0.30 + 0.70 * hit);
    if glow > 0.01 {
        let color = theme::mix(theme::c().wood_inside, violet(), glow);
        for column in [3.0, 8.0] {
            let min = Pos2::new(left + column * CELL, top.y + 6.0 * CELL);
            painter.rect_filled(Rect::from_min_size(min, Vec2::splat(2.0 * CELL)), CornerRadius::ZERO, color);
        }
    }
}

/// A few pixels struck off the hilt at the end of the swing.
fn sparks(painter: &Painter, from: Pos2, side: f32, age: f32, first: bool) {
    const LIFE: f32 = 0.30;
    let s = age / LIFE;
    if !(0.0..1.0).contains(&s) {
        return;
    }
    let count = if first { 7 } else { 3 };
    for i in 0..count {
        let spread = (i as f32 + 0.5) / count as f32 * 2.0 - 1.0;
        let dir = Vec2::angled(-0.5 + spread * 0.9) * Vec2::new(side, 1.0);
        let far = (16.0 + 13.0 * ((i * 5 % 7) as f32 / 6.0)) * theme::ease_out(s);
        let pos = from + dir * (6.0 + far) + Vec2::new(0.0, 22.0 * s * s);
        let color = if i % 2 == 0 { theme::bright() } else { theme::c().violet };
        painter.rect_filled(Rect::from_center_size(pos, Vec2::splat(4.0 * (1.0 - s))), CornerRadius::ZERO, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sword_is_at_an_end_exactly_on_each_beat() {
        assert!((swing(0.0, 1.0) - 1.0).abs() < 1e-5);
        assert!(swing(0.5, 1.0).abs() < 1e-5);
        // The end of one beat is where the next one starts.
        assert!((swing(1.0, 1.0) - swing(0.0, -1.0)).abs() < 1e-5);
    }

    #[test]
    fn the_skull_is_drawn_on_an_even_grid() {
        for row in SKULL.iter().chain(&JAW) {
            assert_eq!(row.len(), 13);
            assert_eq!(**row, *row.chars().rev().collect::<String>(), "it is symmetric");
        }
    }
}
