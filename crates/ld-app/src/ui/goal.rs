//! The celebration when the Speed Trainer reaches its target tempo: a card
//! with a guitarist's words arrives in one of three ways, the screen shakes,
//! and the guitarist rocks to the beat.
//!
//! Everything is drawn in solid colours. Things leave by shrinking or moving
//! off the screen, never by turning see-through.

use super::theme;
use eframe::egui::{self, Color32, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};


#[derive(Default)]
pub(super) struct Goal {
    /// The quote on screen, how it arrived, and when, in `egui` time.
    playing: Option<(usize, Effect, f64)>,
    /// The quote and effect shown last, so the next ones differ.
    last: Option<(usize, Effect)>,
    /// The Speed Trainer was at its target last frame.
    was_at_target: bool,
    /// Shows this moment, frozen (screenshots).
    pub held: Option<Scene>,
    /// With this beat, frozen too.
    pub held_beat: Option<Beat>,
    /// The empty space left of the tempo, where the card sits.
    pub slot: Option<Rect>,
    /// Each guitarist's pixel portrait, loaded the first time it shows.
    portraits: [Option<egui::TextureHandle>; QUOTES.len()],
}

/// The beat the guitarist rocks to.
#[derive(Clone, Copy)]
pub(super) struct Beat {
    /// Seconds since the last beat.
    pub age: f32,
    pub first: bool,
    /// Beats since the click started.
    pub count: u64,
}

impl Beat {
    /// Leans left on one beat and right on the next.
    pub fn side(self) -> f32 {
        if self.count % 2 == 0 { 1.0 } else { -1.0 }
    }
}

/// Things great guitarists said, as sourced on Wikiquote. One shows when the
/// Speed Trainer reaches its target.
pub(super) const QUOTES: [(&str, &str); 11] = [
    ("Relax. Be yourself. Play a lot.", "Joe Satriani"),
    ("I'd spend hours and hours on the same track, back again, and back again.", "Keith Richards"),
    ("I don't have any magic where I just press a button and it happens. It'll either happen or it won't.", "Jeff Beck"),
    ("More and more as time has gone on, I realize that playing is really more about listening than it is about playing.", "Pat Metheny"),
    ("Blues is easy to play, but hard to feel.", "Jimi Hendrix"),
    ("Music survives everything, and like God, it is always present.", "Eric Clapton"),
    ("Progress is not possible without deviation.", "Frank Zappa"),
    ("I'd rather be at home playing my guitar.", "Eddie Van Halen"),
    ("The music is lyrical without lyrics.", "Jimmy Page"),
    ("Blues was my first love.", "Carlos Santana"),
    ("It's got to be loud. You're supposed to feel it all over.", "James Hetfield"),
];

/// A pixel portrait for each quote, in the same order: 64 x 64, one pixel per
/// art pixel. The larger pictures they were made from are not in the repository.
const PORTRAITS: [&[u8]; QUOTES.len()] = [
    include_bytes!("../../assets/guitarists/64/joe-satriani.png"),
    include_bytes!("../../assets/guitarists/64/keith-richards.png"),
    include_bytes!("../../assets/guitarists/64/jeff-beck.png"),
    include_bytes!("../../assets/guitarists/64/pat-metheny.png"),
    include_bytes!("../../assets/guitarists/64/jimi-hendrix.png"),
    include_bytes!("../../assets/guitarists/64/eric-clapton.png"),
    include_bytes!("../../assets/guitarists/64/frank-zappa.png"),
    include_bytes!("../../assets/guitarists/64/eddie-van-halen.png"),
    include_bytes!("../../assets/guitarists/64/jimmy-page.png"),
    include_bytes!("../../assets/guitarists/64/carlos-santana.png"),
    include_bytes!("../../assets/guitarists/64/james-hetfield.png"),
];

/// Shown at twice its size, so each art pixel is a sharp 2 x 2 block.
const PORTRAIT_SIZE: f32 = 128.0;

/// How long a quote stays up, in seconds, including its way out.
const QUOTE_SECONDS: f64 = 9.0;
/// How long the card takes to leave.
const EXIT: f32 = 0.28;

/// How the card arrives. One is chosen at random each time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Effect {
    /// Slams in from the side, with rings and confetti.
    #[default]
    Slam,
    /// Two lightning strikes, then a third splits the screen and the card
    /// bursts open where it hits.
    Thunder,
    /// An iron plate drops on chains between columns of stage fire.
    Pyro,
}

impl Effect {
    pub const ALL: [Effect; 3] = [Effect::Slam, Effect::Thunder, Effect::Pyro];

    /// When the card hits, in seconds.
    fn impact(self) -> f32 {
        match self {
            Effect::Slam => 0.22,
            Effect::Thunder => 0.95,
            Effect::Pyro => 0.40,
        }
    }

    /// When the guitarist sets off.
    fn jump(self) -> f32 {
        match self {
            Effect::Slam => 0.34,
            Effect::Thunder => 1.0,
            Effect::Pyro => 0.70,
        }
    }

    /// When the guitarist lands.
    fn landing(self) -> f32 {
        match self {
            Effect::Slam => 0.56,
            Effect::Thunder => 1.0,
            Effect::Pyro => 1.10,
        }
    }

    /// When the words start to appear.
    fn words(self) -> f32 {
        self.landing() + 0.06
    }

    /// Where the card is, from its place.
    fn offset(self, t: f32, home: Rect, screen: Rect) -> Vec2 {
        let left = home.right() - screen.left() + 40.0;
        let up = home.bottom() - screen.top() + 40.0;
        // On its way out it winds up a little the other way first.
        let s = leaving(t);
        let out = s * s * (2.2 * s - 1.2);
        let before = 1.0 - (t / self.impact()).clamp(0.0, 1.0).powi(2);
        let since = (t - self.impact()).max(0.0);
        match self {
            Effect::Slam => Vec2::new(-left * before - left * out + 26.0 * (-7.0 * since).exp() * (30.0 * since).sin(), 0.0),
            Effect::Thunder => Vec2::ZERO,
            // Falls, jerks on its chains, and swings to rest.
            Effect::Pyro => Vec2::new(
                12.0 * (-2.2 * since).exp() * (7.0 * since).sin(),
                -up * before - up * out + 24.0 * (-6.0 * since).exp() * (24.0 * since).sin(),
            ),
        }
    }

    /// How far the card is open, from 0 to 1: lightning tears it open.
    fn open(self, t: f32) -> f32 {
        match self {
            Effect::Thunder if t < self.impact() => 0.0,
            Effect::Thunder => theme::ease_out(((t - self.impact()) / 0.18).min(1.0)) * (1.0 - leaving(t)),
            _ => 1.0,
        }
    }
}

/// 0 while the card stays, rising to 1 as it leaves.
fn leaving(t: f32) -> f32 {
    ((t - (QUOTE_SECONDS as f32 - EXIT)) / EXIT).clamp(0.0, 1.0)
}

/// What is on screen, and how many seconds in it is.
#[derive(Clone, Copy)]
pub(super) struct Scene {
    pub index: usize,
    pub effect: Effect,
    pub t: f32,
}

/// The first two bolts of Thunder: when, and how far across the window.
const STRIKES: [(f32, f32); 2] = [(0.05, 0.12), (0.50, 0.88)];

impl Goal {
    /// Starts the celebration the moment the target is reached.
    pub fn follow(&mut self, at_target: bool, now: f64) {
        if at_target && !self.was_at_target {
            let index = pick(now, 1, QUOTES.len(), self.last.map(|(i, _)| i));
            let last = self.last.and_then(|(_, e)| Effect::ALL.iter().position(|&x| x == e));
            let effect = Effect::ALL[pick(now, 2, Effect::ALL.len(), last)];
            self.last = Some((index, effect));
            self.playing = Some((index, effect, now));
        }
        self.was_at_target = at_target;
        if self.playing.is_some_and(|(.., at)| now - at > QUOTE_SECONDS) {
            self.playing = None;
        }
    }

    /// What is on screen now.
    pub fn current(&self, now: f64) -> Option<Scene> {
        self.held.or(self.playing.map(|(index, effect, at)| Scene { index, effect, t: (now - at) as f32 }))
    }

    /// Sends the card on its way out.
    fn dismiss(&mut self, now: f64) {
        if let Some((.., at)) = &mut self.playing {
            *at = at.min(now - QUOTE_SECONDS + f64::from(EXIT));
        }
    }

    /// How far the screen is shaken: hard as the card hits, again as the
    /// guitarist lands, and with every strike and burst of fire.
    pub fn shake(&self, now: f64) -> Vec2 {
        let Some(Scene { effect, t, .. }) = self.current(now) else { return Vec2::ZERO };
        let kick = |at: f32, size: f32, fade: f32| {
            let t = t - at;
            if !(0.0..1.2).contains(&t) {
                return Vec2::ZERO;
            }
            size * (-fade * t).exp() * Vec2::new((t * 83.0).cos(), (t * 67.0).sin())
        };
        match effect {
            Effect::Slam => kick(effect.impact(), 12.0, 7.0) + kick(effect.landing(), 6.0, 7.0),
            Effect::Thunder => {
                let bolts = STRIKES.iter().fold(Vec2::ZERO, |sum, &(at, _)| sum + kick(at, 7.0, 9.0));
                bolts + kick(effect.impact(), 18.0, 5.0)
            }
            Effect::Pyro => kick(effect.impact(), 15.0, 4.0) + kick(effect.landing(), 7.0, 7.0),
        }
    }

    /// The tempo's punch: 1 at the impact, settling to 0.
    pub fn punch(&self, now: f64) -> f32 {
        self.current(now).map_or(0.0, |s| impact_flash(s, 5.0))
    }

    /// Lightning lights up the background, once, as the last bolt hits.
    pub fn lightning(&self, now: f64) -> f32 {
        self.current(now).filter(|s| s.effect == Effect::Thunder).map_or(0.0, |s| 0.3 * impact_flash(s, 7.0))
    }

    /// Draws the celebration over the screen. A click on the card sends it
    /// away.
    pub fn show(&mut self, ctx: &egui::Context, now: f64, beat: Option<Beat>) {
        let Some(scene) = self.current(now) else { return };
        let beat = self.held_beat.or(beat);
        let Scene { index, effect, t } = scene;
        ctx.request_repaint();
        let screen = ctx.content_rect();
        let (text, who) = QUOTES[index];

        // The size comes from the whole quote, so the card never grows while
        // the words appear.
        let pad = Vec2::new(22.0, 18.0);
        let gap = 18.0;
        let room = self.slot.map_or(480.0, |s| s.width());
        let wrap = (room - 2.0 * pad.x - PORTRAIT_SIZE - gap).max(120.0);
        let quoted = format!("“{text}”");
        let letters = quoted.chars().count();
        let typed = typed_letters(letters, t - effect.words());
        let split = quoted.char_indices().nth(typed).map_or(quoted.len(), |(i, _)| i);
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = wrap;
        let format = |color| egui::TextFormat { font_id: FontId::proportional(17.0), color, ..Default::default() };
        // Words still to come are there already, in the card's own colour.
        let flash = impact_flash(scene, 9.0);
        let face = theme::mix(theme::c().island, theme::bright(), flash);
        job.append(&quoted[..split], 0.0, format(theme::c().text));
        job.append(&quoted[split..], 0.0, format(face));
        let behind = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, Id::unique("practice-goal-behind")));
        let front = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("practice-goal-front")));
        let words = behind.layout_job(job);
        let name = behind.layout_no_wrap(who.to_string(), FontId::proportional(14.0), theme::c().violet);
        let block = Vec2::new(words.size().x.max(name.size().x), words.size().y + 12.0 + name.size().y + 7.0);
        let size = Vec2::new(PORTRAIT_SIZE + gap + block.x, block.y.max(PORTRAIT_SIZE)) + 2.0 * pad;
        let home = match self.slot {
            Some(slot) => Rect::from_min_size(slot.min, size),
            None => Rect::from_min_size(Pos2::new(screen.center().x - size.x / 2.0, screen.bottom() - 36.0 - size.y), size),
        };
        let full = home.translate(effect.offset(t, home, screen) + self.shake(now));
        let open = effect.open(t);
        let card = Rect::from_center_size(full.center(), Vec2::new(full.width(), full.height() * open));

        match effect {
            Effect::Slam => rings(&behind, home.center(), t - effect.impact()),
            Effect::Thunder => cracks(&behind, screen, home.center(), t - effect.impact()),
            Effect::Pyro => fire(&behind, screen, t, beat.filter(|_| t > effect.words())),
        }

        if open > 0.0 {
            let clicked = egui::Area::new(Id::unique("practice-quote"))
                .order(egui::Order::Foreground)
                .fixed_pos(full.min)
                // It comes from outside the window, and it is solid from the start.
                .constrain(false)
                .fade_in(false)
                .show(ctx, |ui| {
                    let (_, response) = ui.allocate_exact_size(size, Sense::click());
                    let painter = ui.painter().with_clip_rect(screen);
                    let pulse = beat.map_or(0.0, |b| (-b.age / 0.16).exp());
                    let hit = pulse.max(flash);
                    if effect == Effect::Pyro {
                        for x in [full.left() + 46.0, full.right() - 46.0] {
                            chain(&painter, x, screen.top() - 20.0, full.top() + 4.0);
                        }
                    }
                    if effect == Effect::Thunder
                        && t > effect.words()
                        && let Some(beat) = beat
                    {
                        arcs(&painter, full, beat);
                    }
                    let edge = Stroke::new(1.0 + 2.0 * hit, theme::mix(theme::c().violet, theme::bright(), hit));
                    painter.rect(card, CornerRadius::same(22), face, edge, StrokeKind::Inside);

                    // While it opens, only the open part shows what is inside.
                    let inside = if open < 1.0 { painter.with_clip_rect(card) } else { painter.clone() };
                    if effect == Effect::Pyro {
                        for corner in [card.left_top(), card.right_top(), card.left_bottom(), card.right_bottom()] {
                            let at = corner + diagonal(card.center() - corner) * 11.0;
                            inside.circle_filled(at, 4.0, theme::c().knob_ring);
                            inside.circle_filled(at - Vec2::splat(1.0), 2.0, theme::c().dim);
                        }
                    }
                    let corner = Pos2::new(full.left() + pad.x, full.center().y - PORTRAIT_SIZE / 2.0);
                    let tile = Rect::from_min_size(corner, Vec2::splat(PORTRAIT_SIZE));
                    inside.rect_filled(tile, CornerRadius::same(14), theme::mix(theme::c().raised, theme::c().violet_soft, pulse));

                    let left = tile.right() + gap;
                    let top = full.center().y - block.y / 2.0;
                    inside.galley(Pos2::new(left, top), words.clone(), theme::c().text);
                    // The name arrives once the words are out, underlined by a
                    // bar that shoots across.
                    let signed = t - effect.words() - typing_seconds(letters);
                    if signed > 0.0 {
                        let y = top + words.size().y + 12.0;
                        let across = theme::ease_out((signed / 0.25).min(1.0));
                        inside.galley(Pos2::new(left, y), name.clone(), theme::c().violet);
                        let under = Pos2::new(left, y + name.size().y + 4.0);
                        let bar = Rect::from_min_size(under, Vec2::new(name.size().x * across, 3.0));
                        inside.rect_filled(bar, CornerRadius::ZERO, theme::c().violet);
                    }
                    // Last, so the guitarist arrives in front of the card.
                    if t > effect.jump()
                        && let Some(texture) = self.portrait(ui.ctx(), index)
                    {
                        guitarist(&inside, &texture, tile, screen, scene, beat);
                    }
                    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                })
                .inner;
            if clicked {
                self.dismiss(now);
            }
        }

        match effect {
            Effect::Slam => confetti(&front, screen, home.center(), t),
            Effect::Thunder => storm(&front, screen, home.center(), t),
            Effect::Pyro => embers(&front, screen, t),
        }
    }

    /// Decodes a portrait once and keeps it. Nearest-pixel scaling keeps the
    /// pixel art crisp. `None` if the picture cannot be read.
    fn portrait(&mut self, ctx: &egui::Context, index: usize) -> Option<egui::TextureHandle> {
        if self.portraits[index].is_none() {
            let icon = eframe::icon_data::from_png_bytes(PORTRAITS[index]).ok()?;
            let size = [icon.width as usize, icon.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
            self.portraits[index] = Some(ctx.load_texture(format!("guitarist-{index}"), image, egui::TextureOptions::NEAREST));
        }
        self.portraits[index].clone()
    }
}

/// A random choice below `count`, never the one made last. `salt` keeps
/// choices made at the same moment apart.
fn pick(now: f64, salt: u64, count: usize, last: Option<usize>) -> usize {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ now.to_bits();
    // A quick integer hash, so close seeds land far apart.
    let mut x = seed.wrapping_add(salt << 40).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    // Choose among the others, so each of them is equally likely.
    match last {
        Some(last) if count > 1 => {
            let i = (x % (count as u64 - 1)) as usize;
            if i >= last { i + 1 } else { i }
        }
        _ => (x % count as u64) as usize,
    }
}

/// Typing takes at most 1.4 s, however long the quote.
fn typing_seconds(letters: usize) -> f32 {
    (letters as f32 / 42.0).min(1.4)
}

/// How many letters are out, this long after typing began.
fn typed_letters(letters: usize, since: f32) -> usize {
    let done = (since / typing_seconds(letters).max(0.01)).clamp(0.0, 1.0);
    (done * letters as f32) as usize
}

/// 1 as the card hits, fading at once. It happens only once.
fn impact_flash(scene: Scene, fade: f32) -> f32 {
    let since = scene.t - scene.effect.impact();
    if since < 0.0 { 0.0 } else { (-fade * since).exp() }
}

/// Arrives, lands with a squash, then hops and leans on every beat.
fn guitarist(painter: &egui::Painter, texture: &egui::TextureHandle, tile: Rect, screen: Rect, scene: Scene, beat: Option<Beat>) {
    let Scene { effect, t, .. } = scene;
    let s = ((t - effect.jump()) / (effect.landing() - effect.jump()).max(0.001)).clamp(0.0, 1.0);
    let mut lift = match effect {
        // Falls from above the window.
        Effect::Slam => (1.0 - s * s) * (tile.bottom() + 20.0),
        // Stands there the moment the card bursts open.
        Effect::Thunder => 0.0,
        // Leaps out of the fire, over the card and down onto it.
        Effect::Pyro => (screen.bottom() - tile.bottom() + 150.0) * (1.0 - s) * (2.2 * s - 1.0),
    };
    let mut squash = 0.0;
    let mut lean = 0.0;
    let since = t - effect.landing();
    if since >= 0.0 {
        squash = 0.34 * (-8.0 * since).exp() * (26.0 * since).cos();
        if let Some(beat) = beat.filter(|_| since > 0.4) {
            const HOP: f32 = 0.24;
            let height = if beat.first { 26.0 } else { 15.0 };
            if beat.age < HOP {
                let up = (std::f32::consts::PI * beat.age / HOP).sin();
                lift += height * up;
                squash -= 0.08 * up;
            } else {
                squash += 0.16 * (-14.0 * (beat.age - HOP)).exp();
            }
            lean = beat.side() * 12.0 * (-beat.age / 0.3).exp();
        }
    }
    let width = tile.width() * (1.0 + squash * 0.6);
    let height = tile.height() * (1.0 - squash);
    // Feet on the ground of the tile; only the top leans.
    let bottom = tile.bottom() - lift;
    let x = tile.center().x;
    let mut mesh = egui::Mesh::with_texture(texture.id());
    for (dx, y, shear, uv) in [
        (-0.5, bottom - height, lean, Pos2::new(0.0, 0.0)),
        (0.5, bottom - height, lean, Pos2::new(1.0, 0.0)),
        (0.5, bottom, 0.0, Pos2::new(1.0, 1.0)),
        (-0.5, bottom, 0.0, Pos2::new(0.0, 1.0)),
    ] {
        let pos = Pos2::new(x + dx * width + shear, y);
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: Color32::WHITE });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
}

/// Which way a corner points: 1 or -1 along each axis.
fn diagonal(v: Vec2) -> Vec2 {
    Vec2::new(v.x.signum(), v.y.signum())
}

/// A random number from 0 to 1, always the same for the same `n`.
fn scatter(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297a_2d39);
    x ^= x >> 15;
    x as f32 / u32::MAX as f32
}

// ---- Slam ----

/// Three rings race out from the impact, thinning to nothing.
fn rings(painter: &egui::Painter, center: Pos2, since: f32) {
    for (i, color) in [theme::bright(), theme::c().violet, theme::c().dim].into_iter().enumerate() {
        let s = (since - i as f32 * 0.09) / 0.75;
        if (0.0..1.0).contains(&s) {
            let stroke = Stroke::new(16.0 * (1.0 - s).powi(2), color);
            painter.circle_stroke(center, 40.0 + 900.0 * theme::ease_out(s), stroke);
        }
    }
}

/// Pixel confetti: one burst from the card as it hits, then one from each
/// lower corner of the window. Pieces tumble and shrink away.
fn confetti(painter: &egui::Painter, screen: Rect, card: Pos2, t: f32) {
    let colors = [theme::bright(), theme::c().violet, theme::c().dim, theme::c().violet];
    let up = -std::f32::consts::FRAC_PI_2;
    let (impact, landing) = (Effect::Slam.impact(), Effect::Slam.landing());
    let bursts = [
        (card, impact, 80, up, std::f32::consts::PI, 1.0),
        (screen.left_bottom(), landing, 70, up + 0.45, 0.4, 1.8),
        (screen.right_bottom(), landing, 70, up - 0.45, 0.4, 1.8),
    ];
    let mut n = 0;
    for (from, start, count, aim, spread, power) in bursts {
        for _ in 0..count {
            n += 1;
            let r = |k: u32| scatter(n * 8 + k);
            let life = 1.5 + 1.2 * r(0);
            let age = t - start;
            if !(0.0..life).contains(&age) {
                continue;
            }
            let angle = aim + spread * (2.0 * r(1) - 1.0);
            let speed = power * (320.0 + 620.0 * r(2));
            // Air slows the burst, then it drifts down.
            let drag = 1.9;
            let travel = (1.0 - (-drag * age).exp()) / drag;
            let pos = from + speed * travel * Vec2::angled(angle) + Vec2::new(0.0, 260.0 * age * age);
            let size = (5.0 + 7.0 * r(3)) * (1.0 - (age / life).powi(3));
            let turn = (age * (6.0 + 10.0 * r(4)) + 6.0 * r(5)).cos().abs().max(0.15);
            let color = colors[(r(6) * 3.99) as usize];
            painter.rect_filled(Rect::from_center_size(pos, Vec2::new(size, size * turn)), CornerRadius::ZERO, color);
        }
    }
}

// ---- Thunder ----

/// A jagged line from one point to another.
fn jagged(from: Pos2, to: Pos2, steps: u32, wild: f32, seed: u32) -> Vec<Pos2> {
    let along = to - from;
    let across = along.normalized().rot90();
    (0..=steps)
        .map(|i| {
            let s = i as f32 / steps as f32;
            // The ends stay where they are.
            let free = if i == 0 || i == steps { 0.0 } else { 1.0 };
            from + along * s + across * (wild * free * (2.0 * scatter(seed.wrapping_mul(97).wrapping_add(i)) - 1.0))
        })
        .collect()
}

/// A bolt: white, with a flat violet edge, thinning to nothing. It jumps to a
/// new shape a few times while it lasts.
fn bolt(painter: &egui::Painter, from: Pos2, to: Pos2, s: f32, size: f32, seed: u32) {
    if !(0.0..1.0).contains(&s) {
        return;
    }
    let seed = seed * 31 + (s * 5.0) as u32;
    let thick = size * (1.0 - s).sqrt();
    let trunk = jagged(from, to, 14, 46.0, seed);
    let mut lines = vec![(trunk.clone(), 1.0)];
    for b in 0..4 {
        let start = trunk[3 + b as usize * 2];
        let side = if b % 2 == 0 { 1.0 } else { -1.0 };
        let reach = Vec2::new(side * (70.0 + 120.0 * scatter(seed + b)), 90.0 + 90.0 * scatter(seed + 9 + b));
        lines.push((jagged(start, start + reach, 6, 22.0, seed + 50 + b), 0.4));
    }
    for (grow, color) in [(2.4, theme::c().violet), (1.0, theme::bright())] {
        for (points, part) in &lines {
            painter.line(points.clone(), Stroke::new(thick * part * grow, color));
        }
    }
}

/// Cracks race out from where the last bolt hit, then close again.
fn cracks(painter: &egui::Painter, screen: Rect, center: Pos2, since: f32) {
    const LIFE: f32 = 1.5;
    if !(0.0..LIFE).contains(&since) {
        return;
    }
    let grown = theme::ease_out((since / 0.25).min(1.0));
    let thick = 5.0 * (1.0 - since / LIFE).powf(0.7);
    let far = screen.size().length() * 0.8;
    const COUNT: u32 = 13;
    for i in 0..COUNT {
        let angle = std::f32::consts::TAU * (i as f32 + 0.7 * scatter(i + 400)) / COUNT as f32;
        let reach = far * (0.35 + 0.65 * scatter(i + 500));
        let mut points = jagged(center, center + reach * Vec2::angled(angle), 18, 26.0, i + 600);
        points.truncate((grown * 18.0) as usize + 1);
        let color = if i % 3 == 0 { theme::c().violet } else { theme::c().dim };
        // A side crack, once the main one has passed.
        if let Some(&fork) = points.get(8) {
            let turn = angle + if i % 2 == 0 { 0.7 } else { -0.7 };
            painter.line(jagged(fork, fork + reach * 0.22 * Vec2::angled(turn), 6, 14.0, i + 700), Stroke::new(thick * 0.55, color));
        }
        painter.line(points, Stroke::new(thick, color));
    }
}

/// The three bolts, and the shards each one throws up.
fn storm(painter: &egui::Painter, screen: Rect, card: Pos2, t: f32) {
    for (i, (at, across)) in STRIKES.into_iter().enumerate() {
        let i = i as u32;
        let ground = Pos2::new(screen.left() + screen.width() * across, screen.bottom() - 30.0);
        let from = Pos2::new(ground.x + 140.0 * (0.5 - across), screen.top());
        bolt(painter, from, ground, (t - at) / 0.34, 4.5, i + 1);
        shards(painter, ground, t - at, 26, i);
    }
    let since = t - Effect::Thunder.impact();
    bolt(painter, Pos2::new(card.x + 60.0, screen.top()), card, since / 0.45, 8.0, 7);
    bolt(painter, Pos2::new(card.x - 190.0, screen.top()), card, since / 0.36, 4.5, 8);
    shards(painter, card, since, 90, 9);
}

/// Spinning splinters that shrink as they fly.
fn shards(painter: &egui::Painter, from: Pos2, age: f32, count: u32, seed: u32) {
    let colors = [theme::c().dim, theme::bright(), theme::c().violet, theme::c().knob_ring];
    for n in 0..count {
        let r = |k: u32| scatter(seed * 5000 + n * 8 + k);
        let life = 0.7 + 0.9 * r(0);
        if !(0.0..life).contains(&age) {
            continue;
        }
        let angle = -std::f32::consts::FRAC_PI_2 + 2.6 * (2.0 * r(1) - 1.0);
        let travel = (1.0 - (-2.2 * age).exp()) / 2.2;
        let pos = from + (300.0 + 800.0 * r(2)) * travel * Vec2::angled(angle) + Vec2::new(0.0, 420.0 * age * age);
        let size = (6.0 + 14.0 * r(3)) * (1.0 - (age / life).powi(2));
        let spin = age * (14.0 * r(4) - 7.0) + 6.0 * r(5);
        let points = [(0.0, 1.0), (2.5, 0.5), (3.7, 0.4)].map(|(a, far): (f32, f32)| pos + size * far * Vec2::angled(spin + a));
        painter.add(egui::Shape::convex_polygon(points.to_vec(), colors[(r(6) * 3.99) as usize], Stroke::NONE));
    }
}

/// On every beat, electricity jumps off the corners of the card.
fn arcs(painter: &egui::Painter, card: Rect, beat: Beat) {
    let s = beat.age / 0.2;
    if s >= 1.0 {
        return;
    }
    let reach = if beat.first { 95.0 } else { 55.0 };
    let seed = (beat.count % 100_000) as u32 * 11 + (s * 3.0) as u32 * 5;
    for (i, corner) in [card.left_top(), card.right_top(), card.left_bottom(), card.right_bottom()].into_iter().enumerate() {
        let i = i as u32;
        let out = diagonal(corner - card.center());
        let aim = Vec2::new(out.x * (0.4 + 0.6 * scatter(seed + i)), out.y * (0.4 + 0.6 * scatter(seed + i + 7)));
        let points = jagged(corner - out * 6.0, corner + reach * aim, 6, 13.0, seed + i);
        painter.line(points.clone(), Stroke::new(5.0 * (1.0 - s), theme::c().violet));
        painter.line(points, Stroke::new(2.2 * (1.0 - s), theme::bright()));
    }
}

// ---- Pyro ----

/// A steel chain hanging from `top` down to `bottom`: links seen flat and
/// edge-on in turn.
fn chain(painter: &egui::Painter, x: f32, top: f32, bottom: f32) {
    let mut y = bottom;
    let mut flat = true;
    while y > top {
        if flat {
            let link = Rect::from_center_size(Pos2::new(x, y - 9.0), Vec2::new(13.0, 22.0));
            painter.rect_stroke(link, CornerRadius::same(6), Stroke::new(4.0, theme::c().knob_ring), StrokeKind::Inside);
            painter.rect_stroke(link.translate(Vec2::new(-0.5, -0.5)), CornerRadius::same(6), Stroke::new(1.5, theme::c().dim), StrokeKind::Inside);
        } else {
            let link = Rect::from_center_size(Pos2::new(x, y - 9.0), Vec2::new(5.0, 22.0));
            painter.rect_filled(link, CornerRadius::same(2), theme::c().dim);
        }
        flat = !flat;
        y -= 15.0;
    }
}

/// A jet of pixel fire: white at its foot, then violet, dark at its tips.
fn jet(painter: &egui::Painter, foot: Pos2, age: f32, burn: f32, height: f32, seed: u32) {
    const RATE: f32 = 190.0;
    const GRID: f32 = 4.0;
    for k in 0..(burn * RATE) as u32 {
        let r = |n: u32| scatter(seed * 3000 + k * 5 + n);
        let life = 0.28 + 0.3 * r(0);
        let s = (age - k as f32 / RATE) / life;
        if !(0.0..1.0).contains(&s) {
            continue;
        }
        let rise = height * (0.55 + 0.45 * r(1)) * (1.0 - (1.0 - s).powi(2));
        let drift = (r(2) - 0.5) * (44.0 - 10.0 * s) + 8.0 * (age * 17.0 + 6.0 * r(3)).sin() * s;
        let size = (25.0 * (0.6 + 0.5 * r(4)) * (1.0 - s).powf(0.7) / GRID).ceil() * GRID;
        // On a coarse grid, like the pixel art.
        let snap = |v: f32| (v / GRID).round() * GRID;
        let pos = Pos2::new(snap(foot.x + drift), snap(foot.y - rise));
        let color = match s {
            s if s < 0.11 => theme::bright(),
            s if s < 0.28 => theme::mix(theme::c().violet, theme::bright(), 0.5),
            s if s < 0.72 => theme::c().violet,
            _ => theme::c().violet_soft,
        };
        painter.rect_filled(Rect::from_center_size(pos, Vec2::splat(size)), CornerRadius::ZERO, color);
    }
}

/// Stage fire along the bottom: from the sides to the middle as the plate
/// drops, all at once as the guitarist leaps, and again on every beat.
fn fire(painter: &egui::Painter, screen: Rect, t: f32, beat: Option<Beat>) {
    const JETS: u32 = 9;
    let foot = |i: u32| Pos2::new(screen.left() + screen.width() * (i as f32 + 0.5) / JETS as f32, screen.bottom() + 6.0);
    let tall = screen.height();
    for i in 0..JETS {
        let from_side = i.min(JETS - 1 - i);
        jet(painter, foot(i), t - 0.05 - 0.09 * from_side as f32, 0.45, tall * 0.5, i + 1);
        jet(painter, foot(i), t - Effect::Pyro.jump(), 0.7, tall * (0.5 + 0.06 * from_side as f32), i + 20);
        if let Some(beat) = beat {
            let edge = from_side == 0;
            if edge || beat.first {
                jet(painter, foot(i), beat.age, 0.12, tall * if edge { 0.42 } else { 0.24 }, i + 40);
            }
        }
    }
}

/// Glowing bits that float up after the fire and shrink away.
fn embers(painter: &egui::Painter, screen: Rect, t: f32) {
    for n in 0..110 {
        let r = |k: u32| scatter(90_000 + n * 8 + k);
        let life = 1.2 + 1.6 * r(0);
        let age = t - 0.25 - 1.3 * r(1);
        if !(0.0..life).contains(&age) {
            continue;
        }
        let x = screen.left() + screen.width() * r(2) + 26.0 * (age * (2.0 + 3.0 * r(3)) + 6.0 * r(4)).sin();
        let y = screen.bottom() - age * (160.0 + 320.0 * r(5));
        let size = (3.0 + 5.0 * r(6)) * (1.0 - age / life).sqrt();
        let color = if r(7) < 0.3 { theme::bright() } else { theme::c().violet };
        painter.rect_filled(Rect::from_center_size(Pos2::new(x, y), Vec2::splat(size)), CornerRadius::ZERO, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neither_the_quote_nor_the_effect_comes_twice_in_a_row() {
        let mut goal = Goal::default();
        let mut last = None;
        let mut seen = Vec::new();
        for n in 0..200 {
            // Each run is long after the last card has gone.
            let now = f64::from(n) * 60.0;
            goal.follow(true, now);
            let scene = goal.current(now).expect("a card shows");
            assert!(scene.index < QUOTES.len() && scene.t == 0.0);
            if let Some((index, effect)) = last {
                assert_ne!(scene.index, index);
                assert_ne!(scene.effect, effect);
            }
            last = Some((scene.index, scene.effect));
            if !seen.contains(&scene.effect) {
                seen.push(scene.effect);
            }
            goal.follow(false, now + 30.0);
            assert!(goal.current(now + 30.0).is_none(), "the card has left");
        }
        assert_eq!(seen.len(), Effect::ALL.len(), "every effect gets its turn");
    }

    #[test]
    fn every_effect_brings_the_card_to_its_place_and_takes_it_away() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1360.0, 820.0));
        let home = Rect::from_min_size(Pos2::new(24.0, 100.0), Vec2::new(460.0, 164.0));
        let seen = |effect: Effect, t: f32| effect.open(t) > 0.001 && home.translate(effect.offset(t, home, screen)).intersects(screen);
        for effect in Effect::ALL {
            assert!(!seen(effect, 0.0), "{effect:?} starts out of sight");
            assert!(effect.offset(effect.impact(), home, screen).length() < 0.5, "{effect:?}");
            assert!(seen(effect, effect.impact() + 0.01) && effect.open(5.0) == 1.0, "{effect:?}");
            assert!(!seen(effect, QUOTE_SECONDS as f32), "{effect:?} leaves");
            assert!(effect.jump() <= effect.landing() && effect.landing() < effect.words());
            let goal = Goal { held: Some(Scene { index: 0, effect, t: 5.0 }), ..Default::default() };
            assert!(goal.shake(0.0).length() < 0.01 && goal.punch(0.0) < 0.01, "{effect:?} is still while you read");
        }
        assert_eq!(typed_letters(100, 3.0), 100);
    }

    #[test]
    fn a_click_sends_the_card_off_early() {
        let mut goal = Goal::default();
        goal.follow(true, 10.0);
        goal.dismiss(12.0);
        goal.follow(true, 12.1);
        assert!(goal.current(12.1).is_some(), "it is on its way out");
        goal.follow(true, 12.5);
        assert!(goal.current(12.5).is_none());
    }

    #[test]
    fn every_moment_of_every_effect_draws() {
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360.0, 820.0))),
            ..Default::default()
        };
        for effect in Effect::ALL {
            for step in 0..=180 {
                let t = step as f32 * 0.05;
                let mut goal = Goal { held: Some(Scene { index: step % QUOTES.len(), effect, t }), ..Default::default() };
                let beat = Beat { age: t % 0.5, first: step % 40 < 10, count: step as u64 / 10 };
                let mut output = ctx.run_ui(input(), |ui| goal.show(ui.ctx(), f64::from(t), Some(beat)));
                output.textures_delta.clear();
            }
        }
    }

    #[test]
    fn every_quote_has_a_portrait_that_loads() {
        for (bytes, (_, who)) in PORTRAITS.iter().zip(QUOTES) {
            let icon = eframe::icon_data::from_png_bytes(bytes).unwrap_or_else(|e| panic!("{who}: {e}"));
            assert_eq!((icon.width, icon.height), (64, 64), "{who}");
            // The corners are clear, so the picture sits on the card's tile.
            assert_eq!(icon.rgba[3], 0, "{who}");
        }
    }
}
