//! What changed in this version, shown once the first time it opens after an
//! update, and again from **Help > What's new**. The words are the changelog's,
//! built into the program, so they are there without going online.

use super::controls::{self, Btn};
use super::{App, dialogs, theme};
use crate::update;
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Align, Align2, FontId, Id, Layout, RichText, Sense, TextFormat, Ui, Vec2};

/// The changelog this program was built with.
const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

/// This version's changes on GitHub.
pub(crate) const CHANGELOG_PAGE: &str =
    concat!("https://github.com/SanX4/Wren-DAW/blob/v", env!("CARGO_PKG_VERSION"), "/CHANGELOG.md");

/// Wren 0.8.1 and older did not note which version was opened. After an
/// update from one of them, what came after this version is shown.
const BEFORE_NOTING: &str = "0.8.0";

/// How long the window takes to come up, in seconds.
const RISE: f32 = 0.32;
/// How much later each part of it comes than the one before.
const STAGGER: f32 = 0.07;

/// One version's part of the changelog.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Release {
    pub version: String,
    /// As the changelog writes it, such as `2026-12-23`.
    pub date: String,
    pub groups: Vec<Group>,
}

/// The changes of one kind, such as those added.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Group {
    /// The changelog's name for them: `Added`, `Changed`, `Fixed` and so on.
    pub kind: String,
    pub items: Vec<Item>,
}

/// One change: a short title, and the rest of what the changelog says.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    pub title: String,
    /// The words after the title, each marked whether it was in bold.
    pub more: Vec<(String, bool)>,
}

/// The window, while it is open.
pub(super) struct WhatsNew {
    releases: Vec<Release>,
    /// The version this one replaced, when an update brought it and that is known.
    from: Option<String>,
    after_update: bool,
    /// When it was first drawn, for coming up.
    shown_at: Option<f64>,
}

impl WhatsNew {
    /// What changed since `from`, after an update. `None` is a version from
    /// before Wren noted which one was last opened.
    pub fn after_update(from: Option<String>) -> Option<Self> {
        let running = update::running();
        let since = from.as_deref().unwrap_or(BEFORE_NOTING);
        let releases = releases_between(CHANGELOG, Some(since), &running);
        (!releases.is_empty()).then_some(Self { releases, from, after_update: true, shown_at: None })
    }

    /// This version's changes, asked for from the Help menu.
    pub fn this_version() -> Self {
        let releases = releases_between(CHANGELOG, None, &update::running());
        Self { releases, from: None, after_update: false, shown_at: None }
    }
}

/// Whether to show what is new when this version starts, and since which
/// version. `had_settings` says Wren was used here before; `seen` is the
/// version last opened, which Wren 0.8.1 and older did not note.
pub(super) fn to_show(had_settings: bool, seen: Option<&str>, running: &str) -> Option<Option<String>> {
    let now = update::numbers(running)?;
    match seen {
        Some(seen) => update::numbers(seen).filter(|before| *before < now).map(|_| Some(seen.to_string())),
        // A first start shows nothing: everything is new.
        None => had_settings.then_some(None),
    }
}

/// The versions after `from` up to `to`, newest first. Without `from`, just `to`.
pub(super) fn releases_between(changelog: &str, from: Option<&str>, to: &str) -> Vec<Release> {
    let Some(last) = update::numbers(to) else { return Vec::new() };
    let first = from.and_then(update::numbers);
    parse(changelog)
        .into_iter()
        .filter(|release| {
            update::numbers(&release.version).is_some_and(|n| match first {
                Some(first) => n > first && n <= last,
                None => n == last,
            })
        })
        .collect()
}

/// Every released version in a changelog written as Keep a Changelog asks.
pub(super) fn parse(changelog: &str) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    let mut item: Option<String> = None;
    let finish = |releases: &mut Vec<Release>, item: &mut Option<String>| {
        if let (Some(text), Some(group)) = (item.take(), releases.last_mut().and_then(|r| r.groups.last_mut())) {
            group.items.push(split(&text));
        }
    };
    for line in changelog.lines() {
        if let Some(head) = line.strip_prefix("## [") {
            finish(&mut releases, &mut item);
            let (version, rest) = head.split_once(']').unwrap_or((head, ""));
            let date = rest.trim_start_matches([' ', '-']).trim().to_string();
            // Unreleased work is not in this program's version yet.
            if update::numbers(version).is_some() {
                releases.push(Release { version: version.to_string(), date, groups: Vec::new() });
            } else {
                releases.push(Release { version: String::new(), date, groups: Vec::new() });
            }
        } else if let Some(kind) = line.strip_prefix("### ") {
            finish(&mut releases, &mut item);
            if let Some(release) = releases.last_mut() {
                release.groups.push(Group { kind: kind.trim().to_string(), items: Vec::new() });
            }
        } else if let Some(text) = line.strip_prefix("- ") {
            finish(&mut releases, &mut item);
            item = Some(text.trim().to_string());
        } else if line.starts_with("  ") && item.is_some() {
            if let Some(text) = item.as_mut() {
                text.push(' ');
                text.push_str(line.trim());
            }
        } else {
            finish(&mut releases, &mut item);
        }
    }
    finish(&mut releases, &mut item);
    releases.retain(|r| !r.version.is_empty());
    for release in &mut releases {
        release.groups.retain(|g| !g.items.is_empty());
    }
    releases
}

/// Splits one change into a title and one sentence more; the rest is in the
/// full changelog. A name in bold at the start, such as a feature or a menu,
/// is the title. Otherwise the first sentence is.
fn split(text: &str) -> Item {
    let words = spans(text);
    if let Some((first, true)) = words.first() {
        // A full stop ends the name, but "..." is part of a menu's name.
        let title = match first.strip_suffix('.') {
            Some(cut) if !cut.ends_with('.') => cut,
            _ => first.as_str(),
        };
        let mut more = words[1..].to_vec();
        if let Some((t, _)) = more.first_mut() {
            let rest = t.trim_start_matches([':', ',', ';']).trim_start();
            let mut letters = rest.chars();
            *t = letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default();
        }
        more.retain(|(t, _)| !t.is_empty());
        return Item { title: title.trim().to_string(), more: first_sentence(&more) };
    }
    let plain: String = words.iter().map(|(t, _)| t.as_str()).collect();
    match sentence_end(&plain) {
        Some(end) => Item { title: plain[..end].trim().to_string(), more: first_sentence(&after(&words, end)) },
        None => Item { title: plain.trim().to_string(), more: Vec::new() },
    }
}

/// Where the first sentence ends: after a full stop and a space, but not in "...".
fn sentence_end(plain: &str) -> Option<usize> {
    plain
        .char_indices()
        .find(|&(i, c)| c == '.' && plain[i + 1..].starts_with(' ') && !plain[..i].ends_with('.'))
        .map(|(i, _)| i + 1)
}

/// The words up to the end of the first sentence.
fn first_sentence(words: &[(String, bool)]) -> Vec<(String, bool)> {
    let plain: String = words.iter().map(|(t, _)| t.as_str()).collect();
    let Some(end) = sentence_end(&plain) else { return words.to_vec() };
    let mut kept = Vec::new();
    let mut at = 0;
    for (t, bold) in words {
        if at >= end {
            break;
        }
        let piece = &t[..(end - at).min(t.len())];
        at += t.len();
        kept.push((piece.to_string(), *bold));
    }
    kept
}

/// The words after byte `from`, without the space that starts them.
fn after(words: &[(String, bool)], from: usize) -> Vec<(String, bool)> {
    let mut rest = Vec::new();
    let mut at = 0;
    for (t, bold) in words {
        let start = at;
        at += t.len();
        if at <= from {
            continue;
        }
        let piece = &t[from.saturating_sub(start)..];
        let piece = if start < from { piece.trim_start() } else { piece };
        if !piece.is_empty() {
            rest.push((piece.to_string(), *bold));
        }
    }
    rest
}

/// The words of one line of Markdown, marked whether they are in bold, with
/// code marks and links taken off.
fn spans(text: &str) -> Vec<(String, bool)> {
    let mut plain = String::new();
    let mut rest = text;
    // A link keeps its words: "[words](address)".
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        match after.find("](").and_then(|close| after[close + 2..].find(')').map(|end| (close, close + 2 + end))) {
            Some((close, end)) => {
                plain.push_str(&rest[..open]);
                plain.push_str(&after[..close]);
                rest = &after[end + 1..];
            }
            None => {
                plain.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    plain.push_str(rest);
    let plain = plain.replace('`', "");
    let mut out = Vec::new();
    for (n, part) in plain.split("**").enumerate() {
        if !part.is_empty() {
            out.push((part.to_string(), n % 2 == 1));
        }
    }
    out
}

/// "23 December 2026" for "2026-12-23".
fn long_date(date: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
        "December",
    ];
    let mut parts = date.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?.parse::<usize>().ok()?, parts.next()?.parse::<u32>().ok()?);
    Some(format!("{day} {} {year}", MONTHS.get(month.checked_sub(1)?)?))
}

/// What the changelog's name for a kind of change is called here, and the
/// colour of its mark.
fn kind_name(kind: &str) -> (&str, egui::Color32) {
    let t = theme::c();
    match kind {
        "Added" => ("NEW", t.violet),
        "Changed" => ("BETTER", t.green),
        "Fixed" => ("FIXED", t.gold),
        "Removed" => ("REMOVED", t.dim),
        "Security" => ("SAFER", t.green),
        "Deprecated" => ("GOING AWAY", t.dim),
        _ => (kind, t.dim),
    }
}

impl App {
    /// Notes this version as seen, and keeps what is new in it for when no
    /// other window is in the way. `had_settings` says Wren was used here before.
    pub(super) fn note_version(&mut self, had_settings: bool, updated: bool) {
        let running = update::running();
        if self.settings.seen_version.as_deref() == Some(running.as_str()) {
            return;
        }
        let show = to_show(had_settings || updated, self.settings.seen_version.as_deref(), &running);
        self.whats_new = show.and_then(WhatsNew::after_update);
        self.settings.seen_version = Some(running);
        if let Err(e) = self.settings.save() {
            self.report_error(format!("Could not save settings: {e}"));
        }
    }

    /// Opens what is new once nothing else is asking something.
    pub(super) fn show_whats_new_when_free(&mut self) {
        if self.dialog.is_none() && self.whats_new.is_some() {
            self.dialog = self.whats_new.take().map(dialogs::Dialog::WhatsNew);
        }
    }
}

/// Draws the window; gives it back while it stays open.
pub(super) fn show(app: &mut App, ctx: &egui::Context, mut window: WhatsNew) -> Option<WhatsNew> {
    let now = ctx.input(|i| i.time);
    let age = (now - *window.shown_at.get_or_insert(now)) as f32;
    let up = theme::ease_out((age / RISE).clamp(0.0, 1.0));
    let parts = window.releases.iter().map(|r| r.groups.len()).sum::<usize>() + 2;
    if age < RISE + STAGGER * parts as f32 {
        ctx.request_repaint();
    }
    // Each part fades in a moment after the one before it.
    let part = |n: usize| theme::ease_out(((age - STAGGER * n as f32) / RISE).clamp(0.0, 1.0));

    let t = theme::c();
    let id = Id::unique("whats-new");
    let area = egui::Modal::default_area(id).anchor(Align2::CENTER_CENTER, Vec2::new(0.0, (1.0 - up) * 18.0));
    let mut close = false;
    let mut open_page = false;
    let modal = egui::Modal::new(id)
        .area(area)
        .frame(controls::window_frame())
        .backdrop_color(t.veil.gamma_multiply(up))
        .show(ctx, |ui| {
            ui.set_width(460.0);
            ui.multiply_opacity(up);
            let running = update::running();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                dialogs::bird(ui, 44.0);
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.heading("What's new");
                        ui.add_space(2.0);
                        pill(ui, &running);
                    });
                    let date = window.releases.first().and_then(|r| long_date(&r.date));
                    let line = match (&window.from, window.after_update, date) {
                        (Some(from), _, _) => format!("Wren is now {running}, up from {from}."),
                        (None, true, _) => format!("Wren is now {running}."),
                        (None, false, Some(date)) => format!("Wren {running}, out on {date}."),
                        (None, false, None) => format!("Wren {running}."),
                    };
                    ui.label(RichText::new(line).color(t.dim));
                });
            });
            ui.add_space(14.0);
            let line = ui.available_rect_before_wrap();
            ui.painter().hline(line.x_range(), line.top(), egui::Stroke::new(1.0, t.line));
            ui.add_space(4.0);

            let height = (ctx.content_rect().height() * 0.62).clamp(180.0, 480.0);
            egui::ScrollArea::vertical().max_height(height).auto_shrink([false, true]).show(ui, |ui| {
                let several = window.releases.len() > 1;
                let mut n = 1;
                for release in &window.releases {
                    if several {
                        ui.add_space(10.0);
                        ui.scope(|ui| {
                            ui.multiply_opacity(part(n));
                            pill(ui, &release.version);
                        });
                    }
                    if release.groups.is_empty() {
                        ui.add_space(10.0);
                        ui.label(RichText::new("Small fixes.").color(t.dim));
                    }
                    for group in &release.groups {
                        ui.scope(|ui| {
                            let shown = part(n);
                            ui.multiply_opacity(shown);
                            ui.add_space(12.0 + (1.0 - shown) * 6.0);
                            draw_group(ui, group);
                        });
                        n += 1;
                    }
                }
                ui.add_space(6.0);
            });

            ui.scope(|ui| {
                ui.multiply_opacity(part(parts - 1));
                controls::footer(ui, |ui| {
                    close = ui.add(Btn::main("Got it")).clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        open_page = ui.link("Full changelog").on_hover_text(CHANGELOG_PAGE).clicked();
                    });
                });
            });
        });
    if open_page
        && let Err(e) = update::open_page(CHANGELOG_PAGE)
    {
        app.report_error(e);
    }
    (!close && !modal.should_close()).then_some(window)
}

/// The changes of one kind: a quiet name, then each change with a coloured mark.
fn draw_group(ui: &mut Ui, group: &Group) {
    let t = theme::c();
    let (name, mark) = kind_name(&group.kind);
    ui.label(RichText::new(name).font(theme::semibold(11.0)).color(t.dim).extra_letter_spacing(1.2));
    ui.add_space(4.0);
    for item in &group.items {
        ui.add_space(6.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let (spot, _) = ui.allocate_exact_size(Vec2::new(8.0, 18.0), Sense::hover());
            ui.painter().circle_filled(egui::pos2(spot.center().x, spot.top() + 9.0), 3.5, mark);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(egui::Label::new(RichText::new(&item.title).font(theme::semibold(13.5)).color(t.text)).wrap());
                if !item.more.is_empty() {
                    let mut job = LayoutJob::default();
                    for (words, bold) in &item.more {
                        let font = if *bold { theme::semibold(12.5) } else { FontId::proportional(12.5) };
                        let color = if *bold { t.text } else { t.dim };
                        job.append(words, 0.0, TextFormat { font_id: font, color, line_height: Some(18.0), ..Default::default() });
                    }
                    ui.add(egui::Label::new(job).wrap());
                }
            });
        });
    }
}

/// A version number in a soft violet capsule.
fn pill(ui: &mut Ui, version: &str) {
    let t = theme::c();
    let galley = ui.painter().layout_no_wrap(version.to_string(), theme::semibold(12.0), t.violet_text);
    let size = galley.size() + Vec2::new(18.0, 6.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let rect = Align2::CENTER_CENTER.align_size_within_rect(size, rect);
    ui.painter().rect_filled(rect, size.y / 2.0, t.violet_soft);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, t.violet_text);
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "# Changelog

Some words.

## [Unreleased]

### Added

- Not out yet.

## [0.8.1] - 2026-12-23

### Added

- **Several practice songs.** Each song lives in a project of its own. The
  **Songs** menu lists them.
- **File > Rename project...** renames the folder and the file together. Everything
  follows.
- **Eight ready sounds for the synth**: Keys, Pluck and `Bell`.

### Fixed

- See [the guide](docs/GUIDE.md) for more.

## [0.8.0] - 2026-12-22

### Changed

- Wren checks when it starts.

## [0.7.0] - 2026-12-21

### Added

- Something older.

[0.8.1]: https://example.com
";

    fn item(title: &str, more: &[(&str, bool)]) -> Item {
        Item { title: title.into(), more: more.iter().map(|(t, b)| (t.to_string(), *b)).collect() }
    }

    #[test]
    fn this_versions_changes_are_built_in() {
        let running = update::running();
        let mine = releases_between(CHANGELOG, None, &running);
        assert_eq!(mine.len(), 1, "CHANGELOG.md has no section for {running}");
        assert!(!mine[0].groups.is_empty());
        assert!(mine[0].groups.iter().flat_map(|g| &g.items).all(|i| !i.title.is_empty()));
        assert!(long_date(&mine[0].date).is_some(), "{running} has no date in CHANGELOG.md");
    }

    #[test]
    fn unreleased_work_and_links_are_left_out() {
        let all = parse(LOG);
        let versions: Vec<_> = all.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(versions, ["0.8.1", "0.8.0", "0.7.0"]);
        assert_eq!(all[0].date, "2026-12-23");
        let kinds: Vec<_> = all[0].groups.iter().map(|g| g.kind.as_str()).collect();
        assert_eq!(kinds, ["Added", "Fixed"]);
    }

    #[test]
    fn a_name_in_bold_is_the_title() {
        let added = &parse(LOG)[0].groups[0].items;
        assert_eq!(
            added[0],
item("Several practice songs", &[("Each song lives in a project of its own.", false)])
        );
        assert_eq!(added[2], item("Eight ready sounds for the synth", &[("Keys, Pluck and Bell.", false)]));
    }

    #[test]
    fn a_menu_in_bold_is_the_title_and_keeps_its_dots() {
        let added = &parse(LOG)[0].groups[0].items;
        assert_eq!(added[1], item("File > Rename project...", &[("Renames the folder and the file together.", false)]));
    }

    #[test]
    fn no_text_of_this_version_starts_with_a_comma_or_a_small_letter() {
        let mine = releases_between(CHANGELOG, None, &update::running());
        for change in mine[0].groups.iter().flat_map(|g| &g.items) {
            let Some(first) = change.more.first().and_then(|(t, _)| t.chars().next()) else { continue };
            assert!(!first.is_ascii_punctuation() || first == '(', "{}: {:?}", change.title, change.more);
            assert!(!first.is_lowercase(), "{}: {:?}", change.title, change.more);
        }
    }

    #[test]
    fn without_bold_the_first_sentence_is_the_title() {
        let log = "## [1.0.0] - 2027-01-01\n\n### Changed\n\n- Text is easier to read. In the dark theme, **violet** text is\n  nearly white. Grey is brighter.\n";
        assert_eq!(
            parse(log)[0].groups[0].items[0],
            item("Text is easier to read.", &[("In the dark theme, ", false), ("violet", true), (" text is nearly white.", false)])
        );
    }

    #[test]
    fn links_keep_their_words() {
        assert_eq!(parse(LOG)[0].groups[1].items[0], item("See the guide for more.", &[]));
    }

    #[test]
    fn an_update_shows_every_version_since_the_last_one_opened() {
        let versions = |from| releases_between(LOG, from, "0.8.1").into_iter().map(|r| r.version).collect::<Vec<_>>();
        assert_eq!(versions(Some("0.7.0")), ["0.8.1", "0.8.0"]);
        assert_eq!(versions(Some("0.8.0")), ["0.8.1"]);
        assert_eq!(versions(None), ["0.8.1"]);
        assert!(releases_between(LOG, None, "0.9.0").is_empty());
    }

    #[test]
    fn shown_after_an_update_and_never_on_a_first_start() {
        assert_eq!(to_show(false, None, "0.8.1"), None);
        assert_eq!(to_show(true, None, "0.8.1"), Some(None));
        assert_eq!(to_show(true, Some("0.8.0"), "0.8.1"), Some(Some("0.8.0".into())));
        assert_eq!(to_show(true, Some("0.8.1"), "0.8.1"), None);
        // Going back to an older version is not news.
        assert_eq!(to_show(true, Some("0.9.0"), "0.8.1"), None);
    }

    #[test]
    fn an_update_from_an_unknown_version_shows_everything_since_0_8_0() {
        let versions: Vec<_> = releases_between(CHANGELOG, Some(BEFORE_NOTING), "0.8.2").into_iter().map(|r| r.version).collect();
        assert_eq!(versions, ["0.8.2", "0.8.1"]);
    }

    #[test]
    fn dates_read_as_words() {
        assert_eq!(long_date("2026-12-23").as_deref(), Some("23 December 2026"));
        assert_eq!(long_date("soon"), None);
    }
}
