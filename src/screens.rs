use crate::choices::{BANNER, CARDS, CHOICE, MODES, draw_choice, mode_text};
use crate::cleanup::{BucketKind, format_size};
use crate::engine::whole;
use crate::frame::*;
use crate::gains::draw_gains;
use crate::journal::Record;
use crate::prefs::{RESTORE_MODES, SIZES};
use crate::profile::clean_name;
use crate::render::*;
use crate::ui::*;
use crate::{c, cf, install, lang, theme, tools};

pub const SIDEBAR_WIDTH: f32 = 220.0;
pub const TOP: f32 = 60.0;
pub const ROW: f32 = 52.0;
pub const CATEGORY: f32 = 60.0;
pub const GROUP: f32 = 58.0;
pub const SECTION: f32 = 36.0;
const TILE: f32 = 60.0;
const TILE_GAP: f32 = 8.0;
const TILE_LEAST: f32 = 250.0;
const PRESET: f32 = 56.0;
const STATUS: f32 = 56.0;
const NAV: f32 = 36.0;
const NAV_GAP: f32 = 10.0;
const NAV_GROUPS: [&str; 3] = ["settings", "install", "tools"];
const VERSION: f32 = 30.0;
const PILL: f32 = 20.0;
const FOOTER: f32 = 56.0;
const COLUMN_WIDTH: f32 = 1180.0;
const WINDOW_BUTTONS: f32 = 46.0 * 3.0;
const ASK: f32 = 64.0;
pub const MEDIUM: Style = style(1300);
const TITLE: Style = heading(2200);
const SUBHEADING: Style = bold(1500);

pub fn search_box() -> Rect {
    rect(12.0, TOP, SIDEBAR_WIDTH - 24.0, 34.0)
}

pub fn row_height(k: &Item) -> f32 {
    if k.part.is_some() {
        42.0
    } else if k.warning_row() {
        ROW + 20.0
    } else {
        ROW
    }
}

pub fn column_width(fr: &mut Frame, c: Column) -> f32 {
    c.texts().iter().map(|m| fr.c.width(m, c.style()) + 2.0).fold(c.width(), f32::max)
}

fn column(q: Rect) -> (f32, f32) {
    let w = (q.w - 48.0).min(COLUMN_WIDTH);
    (q.x + ((q.w - w) / 2.0).round(), w)
}

fn draw_title(fr: &mut Frame, name: &str, sub: &str, x: f32, w: f32) {
    let aw = fr.c.width(name, TITLE).min(w);
    fr.c.write(name, TITLE, TEXT, rect(x, 12.0, aw + 1.0, 36.0), Align::Leading);

    let place = (w - aw - 14.0).max(0.0);
    let sub = [sub, sub.split_once(", ").map(|p| p.0).unwrap_or("")]
        .into_iter()
        .find(|m| fr.c.width(m, NORMAL) <= place)
        .unwrap_or("");
    fr.c.write(sub, NORMAL, MUTED, rect(x + aw + 14.0, 16.0, place, 32.0), Align::Leading);
}

pub fn two_lines(fr: &mut Frame, k: Rect, x: f32, w: f32, name: &str, sub: &str) {
    let tall = if fr.c.width(sub, MEDIUM) > w { fr.c.wrapped_height(sub, MEDIUM, w) } else { 0.0 };
    if tall > 0.0 && 22.0 + tall <= k.h {
        let head = k.y + (k.h - 22.0 - tall) / 2.0;
        fr.c.write(name, NAME, TEXT, rect(x, head, w, 22.0), Align::Leading);
        fr.c.write_wrapped(sub, MEDIUM, MUTED, x, head + 22.0, w, Align::Leading);
        return;
    }
    let head = k.y + (k.h - 42.0) / 2.0;
    fr.c.write(name, NAME, TEXT, rect(x, head, w, 22.0), Align::Leading);
    fr.c.write(sub, MEDIUM, MUTED, rect(x, head + 23.0, w, 19.0), Align::Leading);
}

struct StatusCard {
    glyph: char,
    name: &'static str,
    sub: String,
    value: String,
    ratio: Option<f32>,
}
fn status_row(fr: &mut Frame, k: Rect, d: &StatusCard, e: Action) {
    let hovered = fr.region(k, e, true);
    fr.surface(k, e, false, hovered);
    fr.c.glyph(d.glyph, 1700, MUTED, rect(k.x + 17.0, k.y, 20.0, k.h));
    let vw = fr.c.width(&d.value, NORMAL).max(if d.ratio.is_some() { 150.0 } else { 0.0 });
    let vx = k.right() - 44.0 - vw;
    match d.ratio {
        Some(o) => {
            fr.c.write(&d.value, NORMAL, TEXT, rect(vx, k.y + 9.0, vw + 1.0, 20.0), Align::Last);
            fr.fill_ratio(rect(vx, k.bottom() - 18.0, vw, 5.0), o, if o > 0.9 { RED } else { ACCENT });
        }
        None => fr.c.write(&d.value, NORMAL, TEXT, rect(vx, k.y, vw + 1.0, k.h), Align::Last),
    }
    two_lines(fr, k, k.x + 54.0, vx - k.x - 70.0, d.name, &d.sub);
    fr.c.glyph('\u{E76C}', 1000, MUTED, rect(k.right() - 32.0, k.y, 16.0, k.h));
    fr.draw_focus(k, e);
}

fn draw_watch(fr: &mut Frame, k: Rect, on: bool) {
    let hovered = fr.region(k, Action::Watch, true);
    fr.surface(k, Action::Watch, false, hovered);
    fr.c.glyph('\u{E895}', 1700, MUTED, rect(k.x + 17.0, k.y, 20.0, k.h));
    two_lines(
        fr,
        k,
        k.x + 54.0,
        k.w - 130.0,
        c!("Update watch"),
        c!("Tells you if a Windows update turns something back on."),
    );
    fr.key(rect(k.right() - 58.0, k.y + (k.h - 20.0) / 2.0, 40.0, 20.0), Action::Watch, on, hovered);
    fr.draw_focus(k, Action::Watch);
}

fn draw_pill(fr: &mut Frame, right: f32, y: f32, text: &str, color: u32) {
    let w = fr.c.width(text, MEDIUM) + PILL;
    let k = rect(right - w, y, w, 22.0);
    fr.c.filled_opaque(k, 11.0, color, 0.16);
    fr.c.write(text, MEDIUM, color, k, Align::Center);
}

impl Ui {
    pub fn draw(&mut self, width: f32, height: f32) -> bool {
        if !self.frame.begin() {
            return false;
        }
        self.frame.enabled = !self.covered();
        self.field = None;
        self.draw_sidebar(height);

        let any = self.selected_count() > 0;
        let footer = if any { (FOOTER * self.frame.enter(Motion::Footer)).round() } else { 0.0 };
        let main_area = rect(SIDEBAR_WIDTH, 0.0, width - SIDEBAR_WIDTH, height - footer);
        self.details_x = f32::MAX;

        let least = if self.in_choices() { 1100.0 } else { 940.0 };
        let detail_w = if width >= least { (width * 0.28).clamp(310.0, 480.0).round() } else { 0.0 };
        let list = rect(main_area.x, 0.0, main_area.w - detail_w, main_area.h);
        let panel = rect(main_area.right() - detail_w, 0.0, detail_w, main_area.h);
        let with_panel = detail_w > 0.0 && self.last.is_some() && !self.in_options();
        if with_panel {
            self.details_x = panel.x;
            self.frame.c.filled(panel, 0.0, SIDEBAR);
        }
        let shown = self.frame.ease(Motion::Page, 1.0);
        self.frame.c.opaque = shown;
        self.frame.c.slide(0.0, (1.0 - shown) * 14.0);
        if self.in_options() {
            self.draw_options(main_area, column(list).0);
        } else {
            if self.on_overview() {
                self.draw_overview(list, detail_w == 0.0);
            } else {
                self.draw_list(list, detail_w == 0.0);
            }
            if with_panel {
                if self.on_overview() { self.preset_details(panel) } else { self.draw_details(panel) }
            }
        }
        self.frame.c.opaque = 1.0;
        self.frame.c.slide(0.0, 0.0);
        if any {
            self.draw_footer(rect(SIDEBAR_WIDTH, height - footer, width - SIDEBAR_WIDTH, FOOTER), column(list).0);
        }
        self.frame.enabled = true;
        if self.covered() {
            let shown = self.frame.enter(Motion::Dialog);
            let shade = if theme::current().dark { 0.72 } else { 0.5 };
            self.frame.c.filled_opaque(rect(0.0, 0.0, width, height), 0.0, SCRIM, shade * shown);
            self.frame.c.opaque = shown;
            self.frame.c.slide(0.0, (1.0 - shown) * 18.0);
            self.draw_dialog(width, height);
            self.frame.c.opaque = 1.0;
            self.frame.c.slide(0.0, 0.0);
        }

        for (i, (g, e)) in [
            ('\u{E921}', Action::Minimize),
            (if self.large { '\u{E923}' } else { '\u{E922}' }, Action::Maximize),
            ('\u{E8BB}', Action::Close),
        ]
        .into_iter()
        .enumerate()
        {
            let k = rect(width - 46.0 * (3 - i) as f32, 0.0, 46.0, 32.0);
            let hovered = self.frame.region(k, e, false);
            let close = e == Action::Close;
            if hovered {
                self.frame.c.filled(k, 0.0, if close { 0xC42B1C } else { HIGH });
            }
            self.frame.c.glyph(
                g,
                1000,
                if hovered && close {
                    0xFFFFFF
                } else if hovered {
                    TEXT
                } else {
                    MUTED
                },
                k,
            );
        }
        self.frame.draw_hint(width, height);
        self.frame.c.finish_up()
    }

    fn draw_sidebar(&mut self, height: f32) {
        let page_counts = self.page_counts();
        let this_page = if self.search.trim().is_empty() { Some(self.page_order()) } else { None };
        let warning = self.last.as_ref().is_some_and(|s| s.reverted.iter().any(|k| !self.prefs.guards(&k.id)));
        let fr = &mut self.frame;
        fr.c.filled(rect(0.0, 0.0, SIDEBAR_WIDTH, height), 0.0, SIDEBAR);
        fr.c.logo(rect(18.0, 20.0, 24.0, 24.0));
        fr.c.write("RustDebloat", bold(1500), TEXT, rect(52.0, 19.0, SIDEBAR_WIDTH - 60.0, 25.0), Align::Leading);

        let a = search_box();
        fr.region(a, Action::Search, true);
        fr.c.filled(a, ROUND, SURFACE);
        fr.c.outline(a, ROUND, LINE, 1.0);
        fr.c.glyph('\u{E721}', 1300, MUTED, rect(a.x + 11.0, a.y, 16.0, a.h));
        if !self.native_search {
            let (m, r) = if self.search.is_empty() { (c!("Search"), MUTED) } else { (self.search.as_str(), TEXT) };
            fr.c.write(m, NORMAL, r, rect(a.x + 37.0, a.y - 0.5, a.w - 44.0, a.h), Align::Leading);
        }
        fr.draw_focus(a, Action::Search);

        let top = a.bottom() + 14.0;
        let gaps = |l: &[Page]| l.iter().filter(|s| NAV_GROUPS.contains(&s.id.as_str())).count() as f32 * NAV_GAP;
        let height = height - VERSION - 2.0;
        self.draw_version(rect(12.0, height - 6.0, SIDEBAR_WIDTH - 24.0, VERSION));
        let fr = &mut self.frame;
        let room = height - top - gaps(&self.pages) - 12.0;
        let nav = (room / self.pages.len().max(1) as f32 - 2.0).min(NAV);
        let listed = |i: usize| top + (nav + 2.0) * i as f32 + gaps(&self.pages[..=i]);
        let place = |i: usize| {
            if self.pages[i].id == "options" { (height - nav - 12.0).max(listed(i)) } else { listed(i) }
        };
        if let Some(i) = this_page.filter(|i| *i < self.pages.len()) {
            let y = fr.ease(Motion::Nav, place(i));
            fr.c.filled(rect(12.0, y, SIDEBAR_WIDTH - 24.0, nav), ROUND, HIGH);
        }
        for (i, (s, n)) in self.pages.iter().zip(&page_counts).enumerate() {
            let k = rect(12.0, place(i), SIDEBAR_WIDTH - 24.0, nav);
            let hovered = fr.region(k, Action::Page(i), true);
            let current = this_page == Some(i);
            let glow = fr.glow(Action::Page(i), hovered && !current);
            fr.c.filled_opaque(k, ROUND, SURFACE, glow);
            fr.c.glyph(s.glyph, 1600, if current { ACCENT } else { MUTED }, rect(k.x + 10.0, k.y, 18.0, k.h));

            let (m, r) = match s.id.as_str() {
                "overview" if warning => ("!".to_string(), YELLOW),
                _ if n.selected > 0 => (n.selected.to_string(), ACCENT),
                _ => (String::new(), MUTED),
            };
            let mw = fr.c.width(&m, HALF);
            fr.c.write(
                &s.name,
                NORMAL,
                if current || hovered { TEXT } else { TEXT2 },
                rect(k.x + 37.0, k.y - 0.5, k.w - 55.0 - mw, k.h),
                Align::Leading,
            );
            fr.c.write(&m, HALF, r, rect(k.right() - 13.0 - mw, k.y - 0.5, mw + 1.0, k.h), Align::Last);
            fr.draw_focus(k, Action::Page(i));
        }
        if self.pages.is_empty() {
            return;
        }
        let last = self.pages.len() - 1;
        let free = place(last) - listed(last);
        let Some(p) = self.dialog.as_ref().filter(|_| self.hidden) else { return };
        let y = if free >= 78.0 { height - NAV - 12.0 - 72.0 } else { 4.0 };
        let (k, e) = (rect(12.0, y, SIDEBAR_WIDTH - 24.0, 62.0), Action::ShowProgress);
        let hovered = fr.region(k, e, true);
        fr.surface(k, e, false, hovered);
        let (x, w) = (k.x + 12.0, k.w - 24.0);
        fr.c.write(&p.sub, SMALL, TEXT, rect(x, k.y + 8.0, w, 18.0), Align::Leading);
        let (bar, ratio) = (rect(x, k.y + 32.0, w, 4.0), p.progress.and_then(|g| g.ratio()));
        let time = p.progress.map_or(0.0, |g| g.since.elapsed().as_secs_f32());
        match ratio {
            Some(o) => fr.fill_ratio(bar, o, ACCENT),
            None if fr.lively => fr.sweep(bar, time),
            None => fr.fill_ratio(bar, 0.0, ACCENT),
        }
        let (_, pace) = p.progress.map(|g| g.texts()).unwrap_or_default();
        let share = ratio.map(|o| format!("{}%", (o * 100.0) as u32)).unwrap_or_default();
        fr.c.write(&share, SMALL, MUTED, rect(x, k.y + 40.0, 40.0, 16.0), Align::Leading);
        let pace = pace.split(", ").next().unwrap_or_default();
        fr.c.write(pace, SMALL, MUTED, rect(x + 40.0, k.y + 40.0, w - 40.0, 16.0), Align::Last);
        fr.draw_focus(k, e);
    }

    fn draw_version(&mut self, k: Rect) {
        let fr = &mut self.frame;
        let (e, text) = match &self.release {
            Some(r) => (Action::UpdateSelf, cf!("Update to {0}", r.version)),
            None => (Action::News, cf!("Version {0}", crate::update::CURRENT)),
        };
        let hovered = fr.region(k, e, true);
        let glow = fr.glow(e, hovered);
        fr.c.filled_opaque(k, ROUND, SURFACE, glow);
        let place = |x: f32| rect(x, k.y - 0.5, k.right() - 13.0 - x, k.h);
        if self.release.is_some() {
            fr.c.glyph('\u{E896}', 1300, ACCENT, rect(k.x + 10.0, k.y, 18.0, k.h));
            fr.c.write(&text, SMALL, TEXT, place(k.x + 37.0), Align::Leading);
        } else {
            fr.c.write(&text, SMALL, MUTED, place(k.x + 11.0), Align::Leading);
            let color = if hovered { TEXT } else { TEXT2 };
            fr.c.write(c!("What's new"), SMALL, color, place(k.x + 80.0), Align::Last);
        }
        fr.draw_focus(k, e);
    }

    fn draw_overview(&mut self, q: Rect, narrow: bool) {
        let (x, w) = column(q);
        let page_counts = self.page_counts();
        let to_free = self.to_free();
        let has = |id: &str| self.pages.iter().any(|s| s.id == id);
        let cards: Vec<_> = CARDS
            .iter()
            .filter(|c| has(c.0))
            .map(|c| (c.0, c.1, self.mode_of(c.0), self.boost(c.0).map_or(0, |l| l.len())))
            .collect();
        let gains = self.gains();
        let heights = self.group_sizes();
        let disk = self.disk;
        let choices = self.choices();
        let own = self.own_preset().is_some();
        let fr = &mut self.frame;
        let Some(s) = &self.last else {
            fr.c.write(c!("Scanning this PC"), NORMAL, MUTED, q, Align::Center);
            return;
        };
        let head_w = if narrow { w.min(q.right() - WINDOW_BUTTONS - x) } else { w };
        let ow = fr.button_width(c!("Open a file"));
        draw_title(fr, c!("Quick setup"), "", x, head_w - ow - 8.0);
        let place = rect(x + head_w - ow, 13.0, ow, 34.0);
        fr.button(place, c!("Open a file"), ButtonStyle::Plain, Action::OpenSelection);
        let g = rect(q.x, TOP, q.w, q.h - TOP);
        let head = g.y - self.scroll_overview.pos;
        fr.clip(g);
        let mut y = head;

        let warning = |fr: &mut Frame, y: &mut f32, m: &str, button: Option<(&str, Action)>| {
            let dw = button.map_or(0.0, |(d, _)| fr.button_width(d));
            let mw = w - 36.0 - if dw > 0.0 { dw + 16.0 } else { 0.0 };
            let mh = fr.c.wrapped_height(m, NORMAL, mw);
            let k = rect(x, *y, w, mh.max(32.0) + 20.0);
            fr.c.filled(k, ROUND, WARNING);
            fr.c.write_wrapped(m, NORMAL, YELLOW, k.x + 18.0, k.y + (k.h - mh) / 2.0, mw, Align::Leading);
            if let Some((d, e)) = button {
                fr.button(rect(k.right() - 10.0 - dw, k.y + (k.h - 32.0) / 2.0, dw, 32.0), d, ButtonStyle::Plain, e);
            }
            *y += k.h + 16.0;
        };
        if let Some(e) = &s.journal_error {
            warning(fr, &mut y, &cf!("Couldn't read the undo record: {0}", e), None);
        }
        let reverted: Vec<&Record> = s.reverted.iter().filter(|k| !self.prefs.guards(&k.id)).collect();
        if !reverted.is_empty() {
            let mut names = reverted.iter().take(3).map(|k| record_name(s, k)).collect::<Vec<_>>().join(", ");
            if reverted.len() > 3 {
                names = cf!("{0} and {1} more", names, reverted.len() - 3);
            }
            warning(
                fr,
                &mut y,
                &cf!("Windows turned these back on: {0}.", names),
                Some((c!("Turn off again"), Action::ReapplyReverted)),
            );
        }

        for (i, choice) in choices.iter().enumerate() {
            let k = rect(x, y, w, PRESET);
            let e = Action::Preset(i);
            let hovered = fr.region(k, e, true);
            let current = self.preset == i;
            fr.surface(k, e, current, hovered);
            fr.option(rect(k.x + 18.0, k.y + (k.h - 18.0) / 2.0, 18.0, 18.0), e, current, hovered);
            let n = choice.left;
            let m = if n == 0 { c!("Applied").to_string() } else { cf!("{0} change|{0} changes", n) };
            let mw = fr.c.width(&m, NORMAL);
            fr.c.write(
                &m,
                NORMAL,
                if n == 0 {
                    GREEN
                } else if current {
                    TEXT
                } else {
                    MUTED
                },
                rect(k.right() - 19.0 - mw, k.y, mw + 1.0, k.h),
                Align::Last,
            );
            two_lines(fr, k, k.x + 54.0, w - 54.0 - mw - 36.0, &choice.name, &choice.desc);
            fr.draw_focus(k, e);
            y += PRESET + 4.0;
        }
        y += 8.0;
        let left = choices.get(self.preset).map_or(0, |c| c.left);
        let apply = cf!("Apply {0} change|Apply {0} changes", left);
        let usable = |t: ButtonStyle| if left == 0 { ButtonStyle::Off } else { t };
        let mut buttons = vec![
            (apply.as_str(), usable(ButtonStyle::Primary), Action::ReviewPreset),
            (c!("Pick one by one"), usable(ButtonStyle::Plain), Action::SelectPreset),
        ];
        if own {
            buttons.push((c!("Export"), ButtonStyle::Plain, Action::ExportPreset));
            buttons.push((c!("Delete"), ButtonStyle::Plain, Action::DeletePreset));
        }
        let mut dx = x;
        for (m, button_style, e) in buttons {
            let dw = fr.button_width(m) + 8.0;
            if dx + dw > x + w && dx > x {
                (dx, y) = (x, y + 44.0);
            }
            fr.button(rect(dx, y, dw, 36.0), m, button_style, e);
            dx += dw + 8.0;
        }
        y += 36.0 + 24.0;
        if let Some(g) = &gains {
            y += draw_gains(fr, x, y, w, g);
        }

        let sw = fr.button_width(c!("Save to a file"));
        fr.c.write(c!("This PC"), SUBHEADING, TEXT, rect(x, y, w - sw - 8.0, 32.0), Align::Leading);
        let place = rect(x + w - sw, y, sw, 32.0);
        fr.button(place, c!("Save to a file"), ButtonStyle::Plain, Action::SaveSelection);
        y += 42.0;
        let page = |id: &str| self.pages.iter().position(|s| s.id == id).map(Action::Shortcut);
        let both = self.pages.iter().zip(&page_counts).filter(|x| matches!(x.0.id.as_str(), "settings" | "custom"));
        let (applied, total) = both.fold((0, 0), |a, x| (a.0 + x.1.applied_count, a.1 + x.1.total));
        let shown = |k: &&Record| k.sid == crate::common::sid() && !self.prefs.cleared.contains(&history_key(k));
        let last_record = s.journal.records.iter().filter(shown).max_by(|a, b| a.when.cmp(&b.when));

        let is_open = s.at_startup() as i64;
        let before = s.journal.metrics.as_ref().map(|o| whole(o, "startup")).filter(|n| *n != is_open);
        let opened =
            s.startup_programs.iter().filter(|b| b.is_open).map(|b| b.name.as_str()).collect::<Vec<_>>().join(", ");
        let leftovers = match to_free {
            Some(0) => c!("No leftovers to delete").to_string(),
            Some(b) => cf!(
                "{0} can be freed: {1}",
                format_size(b),
                heights
                    .iter()
                    .take(3)
                    .map(|(o, b)| format!("{} {}", lang::translate(o.name), format_size(*b)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            None => c!("Measuring leftover files").into(),
        };
        let mut rows = vec![(
            StatusCard {
                glyph: '\u{E770}',
                name: c!("Applied settings"),
                sub: last_record
                    .map(|k| cf!("Last: {0}, {1}", record_name(s, k), lang::date(&k.when)))
                    .unwrap_or(c!("No recent changes.").into()),
                value: format!("{applied} / {total}"),
                ratio: None,
            },
            page("settings"),
        )];
        rows.extend(cards.iter().map(|(id, name, mode, boost)| {
            let sub = match mode {
                None if *boost > 0 => {
                    cf!("{0} setting can be set up for speed|{0} settings can be set up for speed", *boost)
                }
                _ => mode_text(*mode).into(),
            };
            let value = mode.map(|m| lang::translate(MODES[m].1).into()).unwrap_or_default();
            (StatusCard { glyph: '\u{E7F4}', name, sub, value, ratio: None }, page(id))
        }));
        rows.extend([
            (
                StatusCard {
                    glyph: '\u{E7E8}',
                    name: c!("Starts with Windows"),
                    sub: opened,
                    value: before
                        .map(|n| cf!("{0} programs, was {1}", is_open, n))
                        .unwrap_or_else(|| cf!("{0} program|{0} programs", is_open)),
                    ratio: None,
                },
                page("startup"),
            ),
            (
                StatusCard {
                    glyph: '\u{EDA2}',
                    name: c!("Disk"),
                    sub: leftovers,
                    value: disk.map(|d| cf!("{0} free", format_size(d.0))).unwrap_or_default(),
                    ratio: disk.map(|d| 1.0 - d.0 as f32 / d.1.max(1) as f32),
                },
                page("cleanup"),
            ),
        ]);
        let l: Vec<&str> = self.items.iter().filter(|k| k.kind == "update").map(|k| k.name.as_str()).collect();
        if !l.is_empty() {
            let card = StatusCard {
                glyph: '\u{E895}',
                name: c!("Updates"),
                sub: l.join(", "),
                value: cf!("{0} app|{0} apps", l.len()),
                ratio: None,
            };
            rows.push((card, Some(Action::Updates)));
        }
        for (d, e) in &rows {
            let Some(e) = e else { continue };
            status_row(fr, rect(x, y, w, STATUS), d, *e);
            y += STATUS + 4.0;
        }

        self.scroll_overview.measure(y - head + 20.0, g.h);
        fr.bar(Area::Overview, &mut self.scroll_overview, rect(q.right() - 12.0, g.y, 12.0, g.h));
        fr.clipping();
    }

    fn preset_details(&mut self, q: Rect) {
        let content: Vec<(String, String, usize)> =
            self.preset_content().into_iter().map(|(name, l)| (name, l.join("\n"), l.len())).collect();
        let Some(choice) = self.choices().into_iter().nth(self.preset) else { return };
        let reasons = self.last.as_ref().filter(|_| self.preset == 0).map(|s| s.facts.reasons()).unwrap_or_default();
        let (x, w) = (q.x + 24.0, q.w - 48.0);
        let fr = &mut self.frame;
        let g = rect(q.x, TOP - 8.0, q.w, q.h - TOP + 8.0);
        fr.clip(g);
        let head = g.y + 8.0 - self.scroll_details.pos;
        let mut y = head;
        y += fr.c.write_wrapped(&choice.name, heading(1800), TEXT, x, y, w, Align::Leading) + 8.0;
        y += fr.c.write_wrapped(&choice.desc, NORMAL, TEXT2, x, y, w, Align::Leading) + 18.0;
        for (glyph, text) in &reasons {
            fr.c.glyph(*glyph, 1500, ACCENT, rect(x, y, 18.0, 19.0));
            y += fr.c.write_wrapped(text, NORMAL, TEXT, x + 30.0, y, w - 30.0, Align::Leading).max(19.0) + 9.0;
        }
        y += if reasons.is_empty() { 0.0 } else { 7.0 };
        if content.is_empty() {
            y += fr.c.write_wrapped(
                c!("Everything in this selection is already applied."),
                NORMAL,
                GREEN,
                x,
                y,
                w,
                Align::Leading,
            );
        }
        for (name, l, n) in &content {
            fr.horizontal(x, y, w);
            fr.c.write(name, HALF, TEXT, rect(x, y + 10.0, w - 50.0, 20.0), Align::Leading);
            fr.c.write(&n.to_string(), HALF, ACCENT, rect(x + w - 50.0, y + 10.0, 50.0, 20.0), Align::Last);
            y += 35.0;
            y += fr.c.write_wrapped(l, MEDIUM, MUTED, x, y, w, Align::Leading) + 14.0;
        }
        self.scroll_details.measure(y - head + 20.0, g.h);
        fr.bar(Area::Details, &mut self.scroll_details, rect(g.right() - 12.0, g.y, 12.0, g.h));
        fr.clipping();
    }

    fn draw_options(&mut self, q: Rect, x: f32) {
        let w = (q.right() - 28.0 - x).min(COLUMN_WIDTH);
        let t = self.prefs.clone();
        let watch = self.last.as_ref().is_some_and(|s| s.watch_on);
        let lively = self.smooth;
        let all_langs = self.all_langs;
        let release = self.release_text();
        let kept = self.protected_rows();
        let fr = &mut self.frame;
        draw_title(fr, c!("Options"), "", x, w.min(q.right() - WINDOW_BUTTONS - x));
        let g = rect(q.x, TOP, q.w, q.h - TOP);
        let head = g.y - self.scroll_overview.pos;
        fr.clip(g);
        let mut y = head;

        let side_by_side = w >= 720.0;
        let (dx, dw) = if side_by_side { (x + 300.0, w - 300.0) } else { (x, w) };
        let begin = |fr: &mut Frame, y: f32, name: &str, sub: &str| -> (f32, f32) {
            let aw = if side_by_side { 268.0 } else { w };
            fr.c.write(name, SUBHEADING, TEXT, rect(x, y + 6.0, aw, 24.0), Align::Leading);
            let h = 32.0
                + if sub.is_empty() {
                    0.0
                } else {
                    fr.c.write_wrapped(sub, MEDIUM, MUTED, x, y + 32.0, aw, Align::Leading)
                };
            if side_by_side { (y, h) } else { (y + h + 10.0, 0.0) }
        };
        let finish_up = |fr: &mut Frame, y: &mut f32, footer: f32, h: f32| {
            *y = (*y + h).max(footer) + 22.0;
            fr.horizontal(x, *y, w);
            *y += 18.0;
        };

        let (dy, h) = begin(fr, y, c!("Language"), "");
        let (lw, below) = (dw.min(280.0), (dx, dy + 42.0));
        let style = if all_langs { ButtonStyle::Selected } else { ButtonStyle::Plain };
        fr.button(rect(dx, dy, lw, 36.0), "", style, Action::Langs);
        let name = lang::LANGS[lang::selected()].1;
        fr.c.write(name, NORMAL, TEXT, rect(dx + 16.0, dy - 0.5, lw - 52.0, 36.0), Align::Leading);
        fr.c.glyph(if all_langs { '\u{E70E}' } else { '\u{E70D}' }, 1000, MUTED, rect(dx + lw - 34.0, dy, 20.0, 36.0));
        finish_up(fr, &mut y, dy + 36.0, h);

        let (dy, h) = begin(fr, y, c!("Colour theme"), "");
        let number = ((dw + 10.0) / 170.0).floor().clamp(2.0, 4.0);
        let kw = ((dw - 10.0 * (number - 1.0)) / number).min(210.0);
        let mut footer = dy;
        for (i, t) in theme::THEMES.iter().enumerate() {
            let k = rect(dx + (i as f32 % number) * (kw + 10.0), dy + (i as f32 / number).floor() * 96.0, kw, 86.0);
            draw_themes(fr, k, i, t);
            footer = k.bottom();
        }
        finish_up(fr, &mut y, footer, h);

        let (dy, h) = begin(fr, y, c!("Text and interface size"), "");
        let heights = [c!("Normal"), c!("Large"), c!("Very large")];
        let l: Vec<(&str, Action)> = (0..SIZES.len()).map(|i| (heights[i], Action::Size(i))).collect();
        let dh = fr.segments(dx, dy, dw, t.size, &l);
        finish_up(fr, &mut y, dy + dh, h);

        let sub = c!("Pages, groups and buttons move softly. Off means everything appears at once.");
        let (dy, h) = begin(fr, y, c!("Animations"), sub);
        let l = [(c!("On"), Action::Animations(true)), (c!("Off"), Action::Animations(false))];
        let dh = fr.segments(dx, dy, dw, !lively as usize, &l);
        finish_up(fr, &mut y, dy + dh, h);

        let mut on = c!("Lets you roll all of Windows back to today and takes about a minute to make. Even without it, settings can be undone one by one in History.").to_string();
        if !t.last_point.is_empty() {
            on = format!("{on}\n{}", cf!("Last one: {0}", lang::date(&t.last_point)));
        }
        let (dy, h) = begin(fr, y, c!("Restore point"), &on);
        let names = [c!("Ask every time"), c!("Always"), c!("Never")];
        let l: Vec<(&str, Action)> = names.iter().enumerate().map(|(i, a)| (*a, Action::SetRestoreMode(i))).collect();
        let dh = fr.segments(dx, dy, dw, RESTORE_MODES.iter().position(|n| n.0 == t.restore_point).unwrap_or(0), &l);
        finish_up(fr, &mut y, dy + dh, h);

        let sub = c!(
            "Asks at every start whether RustDebloat (GitHub) or your apps (WinGet) have a newer version. Nothing is downloaded until you say so."
        );
        let (dy, h) = begin(fr, y, c!("Updates"), sub);
        let l = [(c!("On"), Action::AutoUpdate(true)), (c!("Off"), Action::AutoUpdate(false))];
        let dh = fr.segments(dx, dy, dw, !t.updates as usize, &l) + 10.0;
        let (m, button_style, e) = match &self.release {
            Some(r) => (cf!("Update to {0}", r.version), ButtonStyle::Primary, Action::UpdateSelf),
            None => (c!("Check RustDebloat now").into(), ButtonStyle::Plain, Action::CheckUpdate),
        };
        let mw = fr.button_width(&m);
        fr.button(rect(dx, dy + dh, mw, 36.0), &m, button_style, e);
        let place = (dx + mw + 14.0, dy + dh + 8.0, dw - mw - 14.0);
        let used = fr.c.write_wrapped(&release, NORMAL, MUTED, place.0, place.1, place.2, Align::Leading);
        finish_up(fr, &mut y, dy + dh + (used + 8.0).max(36.0), h);

        let (dy, h) = begin(
            fr,
            y,
            c!("New or another PC"),
            c!(
                "Saves this PC's settings, the apps you removed and the apps it has from the list. Open the file after a fresh Windows install or on another PC, look through it and apply."
            ),
        );
        let mut dx = dx;
        for (m, e) in [(c!("Save to a file"), Action::SaveSelection), (c!("Open a file"), Action::OpenSelection)] {
            let dw = fr.button_width(m);
            fr.button(rect(dx, dy, dw, 36.0), m, ButtonStyle::Plain, e);
            dx += dw + 6.0;
        }
        finish_up(fr, &mut y, dy + 36.0, h);

        let sub = c!(
            "What's here is never selected, removed or changed, and cleanup leaves these folders alone. Turn on Protect in an app's or a setting's details to add it. A program's own uninstaller doesn't know this list."
        );
        let (mut dy, h) = begin(fr, y, c!("Protection list"), sub);
        let dx = if side_by_side { x + 300.0 } else { x };
        for (n, (glyph, name)) in kept.iter().enumerate() {
            let k = rect(dx, dy, dw, 38.0);
            fr.c.filled(k, ROUND, SURFACE);
            fr.c.glyph(*glyph, 1400, MUTED, rect(k.x + 12.0, k.y, 18.0, k.h));
            fr.c.write(name, NORMAL, TEXT, rect(k.x + 42.0, k.y - 0.5, k.w - 88.0, k.h), Align::Leading);
            let (b, e) = (rect(k.right() - 35.0, k.y + 4.0, 30.0, 30.0), Action::Unprotect(n));
            let hovered = fr.region(b, e, true);
            let glow = fr.glow(e, hovered);
            fr.c.filled_opaque(b, ROUND, HIGH, glow);
            fr.c.glyph('\u{E711}', 1000, if hovered { TEXT } else { MUTED }, b);
            fr.draw_focus(b, e);
            dy += 42.0;
        }
        let m = c!("Add a folder");
        let mw = fr.button_width(m);
        fr.button(rect(dx, dy + 2.0, mw, 36.0), m, ButtonStyle::Plain, Action::ProtectFolder);
        finish_up(fr, &mut y, dy + 38.0, h);

        draw_watch(fr, rect(x, y, w, STATUS), watch);
        y += STATUS + 22.0;
        let m = c!("Open history folder");
        let mw = fr.button_width(m);
        fr.c.write(
            &format!("RustDebloat {}", env!("CARGO_PKG_VERSION")),
            NORMAL,
            MUTED,
            rect(x, y, w - mw - 16.0, 36.0),
            Align::Leading,
        );
        fr.button(rect(x + w - mw, y, mw, 36.0), m, ButtonStyle::Plain, Action::OpenJournal);
        y += 36.0;

        self.scroll_overview.measure(y - head + 24.0, g.h);
        fr.bar(Area::Overview, &mut self.scroll_overview, rect(q.right() - 12.0, g.y, 12.0, g.h));
        fr.clipping();
        if all_langs {
            fr.region(g, Action::Langs, true);
            let rows = ((g.bottom() - below.1 - 20.0) / ENTRY).floor().clamp(3.0, 10.0);
            let l: Vec<(&str, Action)> =
                lang::listed().into_iter().map(|i| (lang::LANGS[i].1, Action::Lang(i))).collect();
            let k = rect(below.0, below.1, lw, rows * ENTRY + 8.0);
            fr.choices(k, Area::Langs, &mut self.scroll_langs, Action::Lang(lang::selected()), &l);
        }
    }

    fn draw_list(&mut self, q: Rect, narrow: bool) {
        let (x, w) = column(q);
        let leftover_list = self.leftovers_selected();
        let updates = self.updates_selected();
        let any_selected = self.items.iter().any(|k| k.selected);
        let in_store = self.in_store();
        let bar = if self.in_choices() { Some(self.choice_width()) } else { None };
        let fr = &mut self.frame;
        let mut bw = if narrow { w.min(q.right() - WINDOW_BUTTONS - x) } else { w };
        if self.head.clear {
            let m = c!("Clear history");
            let e = fr.button_width(m);
            fr.button(rect(x + bw - e, 13.0, e, 34.0), m, ButtonStyle::Plain, Action::ClearHistory);
            bw -= e + 8.0;
        }

        let below = self.head.batch == Some(Batch::Leftover);
        let batch = self.head.batch.map(|t| {
            let m = match t {
                Batch::Impact => c!("Read startup impact"),
                Batch::Recommended => c!("Select recommended"),
                Batch::Updates if updates => c!("Unselect all"),
                Batch::Updates => c!("Select all"),
                Batch::Leftover if leftover_list => c!("Unselect leftovers"),
                Batch::Leftover => c!("Select leftovers"),
                Batch::Undo(_) => c!("Undo all"),
                Batch::Features => c!("Try again"),
                Batch::AddGame => c!("Add a game"),
                Batch::Look => c!("Windows 10 look"),
            };
            (t, m, fr.button_width(m))
        });
        if let Some((_, m, e)) = batch.filter(|_| !below) {
            fr.button(rect(x + bw - e, 13.0, e, 34.0), m, ButtonStyle::Plain, Action::Batch);
            bw -= e + 16.0;
        }
        draw_title(fr, &self.head.name, &self.head.sub, x, bw);
        let mut y = TOP;
        if bar.is_some() {
            self.draw_banner(rect(x, y, w, BANNER));
            y += BANNER + 14.0;
        }
        let fr = &mut self.frame;

        if !self.filters.is_empty() || below {
            if let Some((_, m, bw)) = batch.filter(|_| below) {
                fr.button(rect(x + w - bw, y, bw, 34.0), m, ButtonStyle::Plain, Action::Batch);
                fr.c.write(
                    c!("Click a group to see what's inside and pick items one by one."),
                    MEDIUM,
                    MUTED,
                    rect(x, y, w - bw - 16.0, 34.0),
                    Align::Leading,
                );
            }
            let mut sx = x;
            for (i, (name, fits)) in self.filters.iter().enumerate() {
                let current = self.filter_no == i;
                let shown = || self.base.iter().map(|i| &self.items[*i]).filter(|k| fits(k));
                if shown().next().is_none() && !current && i > 0 {
                    continue;
                }
                let n = shown().filter(|k| k.kind != "held").count();
                let m = lang::translate(name);
                let m = if i == 0 || n == 0 { m.to_string() } else { format!("{m}  {n}") };
                let mut k = rect(sx, y, fr.c.width(&m, NORMAL) + if in_store { 22.0 } else { 26.0 }, 34.0);
                if k.right() > x + w {
                    if !in_store {
                        break;
                    }
                    y += 36.0;
                    k = rect(x, y, k.w, k.h);
                }
                let e = Action::Filter(i);
                let hovered = fr.region(k, e, true);
                if current || hovered {
                    fr.c.filled(k, ROUND, if current { HIGH } else { SURFACE });
                }
                fr.c.write(&m, NORMAL, if current || hovered { TEXT } else { MUTED }, k, Align::Center);
                fr.draw_focus(k, e);
                sx = k.right() + 4.0;
            }
            y += 34.0 + 12.0;
        }

        let columns: Vec<(Column, f32)> = self.columns.iter().map(|c| (*c, column_width(fr, *c))).collect();
        if self.head.sorted {
            let mut title = |n: usize, name: &str, k: Rect, align: Align| {
                let e = Action::Column(n);
                let hovered = fr.region(k, e, true);
                let current = self.arrange.filter(|s| s.0 == n);
                fr.c.write(name, SMALL, if hovered || current.is_some() { TEXT } else { MUTED }, k, align);
                if let Some((_, descending)) = current {
                    let aw = fr.c.width(name, SMALL);
                    let ox = if align == Align::Last { k.right() - aw - 16.0 } else { k.x + aw + 6.0 };
                    fr.c.glyph(if descending { '\u{E70D}' } else { '\u{E70E}' }, 800, ACCENT, rect(ox, k.y, 10.0, k.h));
                }
                fr.draw_focus(k.grow(2.0), e);
            };
            title(0, c!("Name"), rect(x + 54.0, y, 120.0, 22.0), Align::Leading);
            let mut right = x + w - 16.0;
            for (n, (c, cw)) in columns.iter().enumerate().rev() {
                let name = match c {
                    Column::Size => c!("Size"),
                    Column::Impact => c!("Startup impact"),
                    _ => "",
                };
                if !name.is_empty() {
                    title(n + 1, name, rect(right - cw, y, *cw, 22.0), Align::Last);
                }
                right -= cw + 16.0;
            }
            y += 26.0;
        }

        let l = rect(q.x, y, q.w, (q.bottom() - y).max(0.0));
        if self.visible.is_empty() {
            fr.c.write(self.head.blank, NORMAL, MUTED, rect(x, l.y, w, 90.0), Align::Center);
            return;
        }
        if in_store {
            return self.draw_store(l, x, w, narrow);
        }
        self.scroll_list.measure(*self.tops.last().unwrap() + 16.0, l.h);
        let pos = self.scroll_list.pos;
        fr.clip(l);
        let opened = fr.ease(Motion::Fold, 1.0);
        let (head_row, extra) = self.unfolding.filter(|_| opened < 1.0).unwrap_or((usize::MAX, 0.0));
        let missing = extra * (1.0 - opened);
        let inside = match self.visible.get(head_row) {
            Some(Spot::Section(i)) if extra > 0.0 => head_row + 1..head_row + 1 + self.sections[*i].l.len(),
            _ => 0..0,
        };
        let first_row = self.tops.partition_point(|u| *u <= pos).saturating_sub(1);
        let last_row = self.tops.partition_point(|u| *u < pos + l.h + missing.max(0.0)).min(self.visible.len());
        let mut behind_curtain = false;

        let hidden = self
            .active
            .and_then(|s| self.visible.iter().position(|y| *y == s))
            .filter(|n| *n < first_row || *n >= last_row);
        for n in hidden.into_iter().chain(first_row..last_row) {
            let place = self.visible[n];

            let gap = self.gaps.get(n).copied().unwrap_or(0.0);
            let mut k = rect(x, l.y + self.tops[n] + gap - pos, w, self.tops[n + 1] - self.tops[n] - gap);
            if inside.contains(&n) != behind_curtain {
                behind_curtain = !behind_curtain;
                fr.clipping();
                let top = l.y + self.tops[head_row.saturating_add(1).min(self.visible.len())] - pos;
                let curtain = rect(l.x, top, l.w, (extra - missing).max(0.0)).clip_to(&l);
                fr.clip(if behind_curtain { curtain } else { l });
            }
            if n > head_row && !behind_curtain {
                k.y -= missing;
            }
            let current = self.active == Some(place);
            match place {
                Spot::Section(i) if bar.is_some() => {
                    let k = rect(k.x, k.y, k.w, CHOICE - 4.0);
                    draw_choice(fr, &self.sections[i], &self.items, place, k, current, bar.unwrap_or(0.0));
                }
                Spot::Section(i) if self.head.foldable => {
                    let b = &self.sections[i];
                    let selected =
                        if any_selected { b.l.iter().filter(|i| self.items[**i].selected).count() } else { 0 };
                    let is_open = self.is_open.contains(&b.id);
                    if b.bucket.is_some() {
                        let size: u64 = b.l.iter().filter_map(|i| self.items[*i].size).sum();
                        draw_group(fr, b, place, rect(k.x, k.y, k.w, GROUP - 4.0), current, is_open, selected, size);
                    } else {
                        let applied_count = self.items.iter().filter(|k| k.page == b.id && k.applied).count();
                        let (count, applied) = if self.page == "features" {
                            (cf!("{0} item|{0} items", b.l.len()), cf!("{0} on", applied_count))
                        } else {
                            (cf!("{0} setting|{0} settings", b.l.len()), cf!("{0} applied", applied_count))
                        };
                        let top = if selected > 0 { cf!("{0} selected", selected) } else { count };
                        let below = if applied_count > 0 { applied } else { String::new() };
                        let texts = (top.as_str(), below.as_str(), selected > 0);
                        draw_category(fr, b, place, rect(k.x, k.y, k.w, CATEGORY - 4.0), current, is_open, texts);
                    }
                }
                Spot::Section(i) => fr.c.write(
                    &self.sections[i].name,
                    HALF,
                    MUTED,
                    rect(k.x + 4.0, k.y + 8.0, k.w, k.h - 8.0),
                    Align::Leading,
                ),
                Spot::Original(i) => {
                    draw_row(fr, &self.items[i], place, k, current, self.head.with_icon, narrow, &columns)
                }
                Spot::Temporary(i) => {
                    draw_row(fr, &self.temporary[i], place, k, current, self.head.with_icon, narrow, &columns)
                }
            }
        }
        fr.bar(Area::List, &mut self.scroll_list, rect(l.right() - 12.0, l.y, 12.0, l.h));
        fr.clipping();
    }

    fn draw_store(&mut self, l: Rect, x: f32, w: f32, narrow: bool) {
        let count = ((w + TILE_GAP) / (TILE_LEAST + TILE_GAP)).floor().max(1.0);
        let tw = ((w - TILE_GAP * (count - 1.0)) / count).floor();
        self.cells.clear();
        let (mut y, mut n) = (0.0, 0.0);
        for place in &self.visible {
            if n == count || matches!(place, Spot::Section(_)) && n > 0.0 {
                (y, n) = (y + TILE + TILE_GAP, 0.0);
            }
            if matches!(place, Spot::Section(_)) {
                self.cells.push(rect(x, y, w, SECTION));
                y += SECTION;
            } else {
                self.cells.push(rect(x + n * (tw + TILE_GAP), y, tw, TILE));
                n += 1.0;
            }
        }
        let fr = &mut self.frame;
        self.scroll_list.measure(y + TILE + 16.0, l.h);
        let pos = self.scroll_list.pos;
        fr.clip(l);
        for (place, cell) in self.visible.iter().copied().zip(&self.cells) {
            let k = rect(cell.x, l.y + cell.y - pos, cell.w, cell.h);
            let current = self.active == Some(place);
            if !current && (k.bottom() < l.y || k.y > l.bottom()) {
                continue;
            }
            match place {
                Spot::Section(i) => fr.c.write(
                    &self.sections[i].name,
                    HALF,
                    MUTED,
                    rect(k.x + 4.0, k.y + 8.0, k.w, k.h - 8.0),
                    Align::Leading,
                ),
                Spot::Original(i) => draw_tile(fr, &self.items[i], place, k, current, narrow),
                Spot::Temporary(_) => {}
            }
        }
        fr.bar(Area::List, &mut self.scroll_list, rect(l.right() - 12.0, l.y, 12.0, l.h));
        fr.clipping();
    }

    fn draw_details(&mut self, q: Rect) {
        let (x, w) = (q.x + 24.0, q.w - 48.0);
        if let Some(Spot::Section(i)) = self.active {
            return if self.in_choices() {
                self.choice_details(i, q, x, w)
            } else if self.sections.get(i).is_some_and(|b| b.bucket.is_some()) {
                self.group_details(i, q, x, w)
            } else {
                self.category_details(i, q, x, w)
            };
        }
        let Some(y) = self.active else { return };
        let Some(k) = self.item(y).cloned() else { return };
        let direct = self.direct(y);
        let fr = &mut self.frame;
        let button = k.button.map(lang::translate).or(direct.map(|d| d.0.verb()));
        let show = k.reveal_path().is_some();
        let website = k.website().is_some();
        let play = k.game.is_some();
        let number = button.is_some() as u8 + show as u8 + website as u8 + play as u8;
        let reserved = if number > 0 { 24.0 + 44.0 * number as f32 } else { 0.0 };
        let g = rect(q.x, TOP - 8.0, q.w, q.h - reserved - TOP + 8.0);
        fr.clip(g);
        let head = g.y + 8.0 - self.scroll_details.pos;
        let mut y = head;

        if let Some(r) = &k.image {
            fr.c.image(r, rect(x, y, 40.0, 40.0));
            y += 52.0;
        }
        y += fr.c.write_wrapped(&k.name.replace('_', "_\u{200B}"), heading(1800), TEXT, x, y, w, Align::Leading) + 8.0;
        y += fr.c.write_wrapped(&k.desc, NORMAL, TEXT2, x, y, w, Align::Leading) + 16.0;
        if !k.benefit.is_empty() {
            fr.c.write(c!("What it's for"), HALF, TEXT, rect(x, y, w, 20.0), Align::Leading);
            y += 24.0;
            y += fr.c.write_wrapped(&k.benefit, NORMAL, TEXT2, x, y, w, Align::Leading) + 18.0;
        }
        if !k.breaks.is_empty() {
            let color = if k.risk == 0 { YELLOW } else { RISK[k.risk as usize] };
            fr.c.glyph('\u{E7BA}', 1400, color, rect(x, y, 16.0, 20.0));
            y += fr.c.write_wrapped(&k.breaks, NORMAL, color, x + 26.0, y, w - 26.0, Align::Leading) + 16.0;
        }
        fr.horizontal(x, y, w);
        y += 14.0;
        draw_info(fr, &mut y, x, w, &self.details.info);
        if k.can_protect() {
            y += 4.0;
            y += draw_protect(fr, x - 8.0, y, w + 16.0, k.kept.is_some()) + 4.0;
        }
        if matches!(k.kind, "update" | "held") {
            y += 4.0;
            for (name, sub, e, on) in [
                (c!("Skip this version"), c!("Offered again at the next version"), Action::SkipVersion, k.held == 1),
                (c!("Never update"), c!("Its updates are no longer offered"), Action::NeverUpdate, k.held == 2),
            ] {
                y += draw_switch(fr, x - 8.0, y, w + 16.0, '\u{E769}', name, sub, e, on) + 4.0;
            }
        }

        if !(self.details.technical.is_empty() && self.details.ops.is_empty()) {
            y += 6.0;
            let b = rect(x - 8.0, y, w + 16.0, 32.0);
            let hovered = fr.region(b, Action::ToggleTechnical, true);
            if hovered {
                fr.c.filled(b, ROUND, SURFACE);
            }
            let color = if hovered { TEXT } else { MUTED };
            fr.c.write(c!("Technical details"), NORMAL, color, rect(x, y - 0.5, w - 24.0, 32.0), Align::Leading);
            fr.c.glyph(
                if self.technical_open { '\u{E70E}' } else { '\u{E70D}' },
                1000,
                color,
                rect(x + w - 16.0, y, 16.0, 32.0),
            );
            fr.draw_focus(b, Action::ToggleTechnical);
            y += 40.0;
        }
        if self.technical_open {
            draw_info(fr, &mut y, x, w, &self.details.technical);
            if !self.details.ops.is_empty() {
                y += 6.0;
                fr.c.write(self.details.job_title, SMALL, MUTED, rect(x, y, w, 18.0), Align::Leading);
                y += 24.0;
            }
            let mut previous = "";
            for a in &self.details.ops {
                if a.place != previous {
                    previous = &a.place;
                    y += fr.c.write_wrapped(
                        &a.place.replace('\\', "\\\u{200B}"),
                        code(1150),
                        MUTED,
                        x,
                        y,
                        w,
                        Align::Leading,
                    ) + 5.0;
                }
                y += fr.c.write_wrapped(
                    &a.name.replace('\\', "\\\u{200B}"),
                    code(1200),
                    TEXT,
                    x + 12.0,
                    y,
                    w - 12.0,
                    Align::Leading,
                ) + 2.0;

                let mut dx = x + 12.0;
                let same = a.now == a.fresh;
                let now = if same { cf!("already {0}", a.now) } else { a.now.clone() };
                let sw = fr.c.width(&now, code(1200)).min(w * 0.45);
                fr.c.write(
                    &now,
                    code(1200),
                    if same { GREEN } else { MUTED },
                    rect(dx, y, sw + 1.0, 16.0),
                    Align::Leading,
                );
                if !same {
                    dx += sw + 8.0;
                    fr.c.glyph('\u{E72A}', 900, MUTED, rect(dx, y, 12.0, 16.0));
                    dx += 20.0;
                    fr.c.write(&a.fresh, code(1200), ACCENT, rect(dx, y, x + w - dx, 16.0), Align::Leading);
                }
                y += 26.0;
            }
        }
        self.scroll_details.measure(y - head + 24.0, g.h);
        fr.bar(Area::Details, &mut self.scroll_details, rect(g.right() - 12.0, g.y, 12.0, g.h));
        fr.clipping();
        let mut by = q.bottom() - 18.0 - 44.0 * number as f32 + 8.0;
        if show {
            fr.button(rect(x, by, w, 36.0), c!("Show in folder"), ButtonStyle::Plain, Action::Reveal);
            by += 44.0;
        }
        if website {
            fr.button(rect(x, by, w, 36.0), c!("Open project page"), ButtonStyle::Plain, Action::Website);
            by += 44.0;
        }
        if play {
            fr.button(rect(x, by, w, 36.0), c!("Play"), ButtonStyle::Primary, Action::Play);
            by += 44.0;
        }
        if let Some(d) = button {
            let main = direct.is_some() && k.selectable || k.kind == "tool";
            let button_style = if main { ButtonStyle::Primary } else { ButtonStyle::Plain };
            fr.button(rect(x, by, w, 36.0), d, button_style, Action::DetailButton);
        }
    }

    fn category_details(&mut self, i: usize, q: Rect, x: f32, w: f32) {
        let suggestion = self.section_direct(i);
        let Some(b) = self.sections.get(i) else { return };
        let closed = !self.is_open.contains(&b.id);
        let current = || self.items.iter().filter(|k| closed && k.page == b.id);
        let fr = &mut self.frame;
        let reserved = if suggestion.is_empty() { 0.0 } else { 68.0 };
        let g = rect(q.x, TOP - 8.0, q.w, q.h - reserved - TOP + 8.0);
        fr.clip(g);
        let head = g.y + 8.0 - self.scroll_details.pos;
        let mut y = head;
        fr.c.glyph(b.glyph, 2400, ACCENT, rect(x, y, 28.0, 28.0));
        y += 40.0;
        y += fr.c.write_wrapped(&b.name, heading(1800), TEXT, x, y, w, Align::Leading) + 8.0;
        y += fr.c.write_wrapped(&b.desc, NORMAL, TEXT2, x, y, w, Align::Leading) + 14.0;
        if closed {
            fr.horizontal(x, y, w);
            y += 14.0;
        }
        for k in current() {
            let (g, r) = if k.applied {
                ('\u{E73E}', GREEN)
            } else if k.selected {
                ('\u{E73E}', ACCENT)
            } else if k.recommended() {
                ('\u{E915}', ACCENT)
            } else {
                (' ', MUTED)
            };
            fr.c.glyph(g, if g == '\u{E915}' { 800 } else { 1100 }, r, rect(x, y, 14.0, 20.0));
            y += fr.c.write_wrapped(
                &k.name,
                MEDIUM,
                if k.applied { MUTED } else { TEXT2 },
                x + 24.0,
                y + 1.0,
                w - 24.0,
                Align::Leading,
            ) + 7.0;
        }
        self.scroll_details.measure(y - head + 20.0, g.h);
        fr.bar(Area::Details, &mut self.scroll_details, rect(g.right() - 12.0, g.y, 12.0, g.h));
        fr.clipping();
        if !suggestion.is_empty() {
            let place = rect(x, q.bottom() - 54.0, w, 36.0);
            fr.button(place, c!("Apply recommended"), ButtonStyle::Primary, Action::DetailButton);
        }
    }

    fn group_details(&mut self, i: usize, q: Rect, x: f32, w: f32) {
        let all = self.section_direct(i);
        let delete = self.label_of(&all);
        let b = &self.sections[i];
        let Some(o) = b.bucket else { return };
        let inside_item = || b.l.iter().map(|i| &self.items[*i]);
        let size: u64 = inside_item().filter_map(|k| k.size).sum();
        let count: usize = inside_item().filter_map(|k| k.part.as_ref()).map(|p| p.count).sum();
        let fr = &mut self.frame;
        let mut y = TOP;
        fr.c.glyph(b.glyph, 2400, ACCENT, rect(x, y, 28.0, 28.0));
        y += 40.0;
        y += fr.c.write_wrapped(&b.name, heading(1800), TEXT, x, y, w, Align::Leading) + 8.0;
        y += fr.c.write_wrapped(&b.desc, NORMAL, TEXT2, x, y, w, Align::Leading) + 14.0;
        if !o.breaks.is_empty() {
            fr.c.glyph('\u{E7BA}', 1400, YELLOW, rect(x, y, 16.0, 20.0));
            y += fr.c.write_wrapped(lang::translate(o.breaks), NORMAL, YELLOW, x + 26.0, y, w - 26.0, Align::Leading)
                + 14.0;
        }
        if !b.measuring {
            draw_info(
                fr,
                &mut y,
                x,
                w,
                &[(c!("Size"), format_size(size), TEXT), (c!("Files"), count.to_string(), TEXT)],
            );
            y += 4.0;
            fr.horizontal(x, y, w);
            fr.c.write(c!("Largest"), HALF, TEXT, rect(x, y + 12.0, w, 20.0), Align::Leading);
            y += 40.0;
            let most = inside_item().filter_map(|k| k.size).max().unwrap_or(1).max(1);
            for k in inside_item().take(((q.bottom() - 74.0 - y) / 40.0).max(0.0) as usize) {
                let m = k.size_text();
                let mw = fr.c.width(&m, MEDIUM);
                fr.c.write(&k.name, MEDIUM, TEXT2, rect(x, y, w - mw - 14.0, 20.0), Align::Leading);
                fr.c.write(&m, MEDIUM, MUTED, rect(x + w - mw - 1.0, y, mw + 1.0, 20.0), Align::Last);
                fr.fill_ratio(rect(x, y + 24.0, w, 4.0), k.size.unwrap_or(0) as f32 / most as f32, ACCENT);
                y += 40.0;
            }
        }
        let place = rect(x, q.bottom() - 54.0, w, 36.0);
        if o.kind == BucketKind::Personal {
            fr.button(place, c!("Open folder"), ButtonStyle::Plain, Action::DetailButton);
        } else if !all.is_empty() {
            fr.button(place, &delete, ButtonStyle::Primary, Action::DetailButton);
        }
    }

    fn draw_footer(&mut self, q: Rect, x: f32) {
        let n = self.selected_count();
        let extra = self.chosen_names();
        let label = self.review_label();
        let savable = !self.selection().is_empty();
        let fr = &mut self.frame;
        fr.c.filled(q, 0.0, SIDEBAR);
        fr.horizontal(q.x, q.y, q.w);
        let cy = q.y + 12.0;
        let uw = fr.button_width(&label) + 8.0;
        let bw = fr.button_width(c!("Clear selection"));
        let ux = q.right() - 24.0 - uw;
        let mut bx = ux - 8.0 - bw;
        let m = cf!("{0} selected", n);
        let mw = fr.c.width(&m, HALF);
        fr.button(rect(bx, cy, bw, 36.0), c!("Clear selection"), ButtonStyle::Bare, Action::Unselect);
        let sw = fr.button_width(c!("Save as preset"));
        if savable {
            bx -= 4.0 + sw;
            fr.button(rect(bx, cy, sw, 36.0), c!("Save as preset"), ButtonStyle::Bare, Action::SavePreset);
        }
        if x + mw < bx {
            fr.c.write(&m, HALF, TEXT, rect(x, cy, mw + 1.0, 36.0), Align::Leading);
        }
        let room = bx - x - mw - 28.0;
        if room > 70.0 {
            fr.c.write(&extra, NORMAL, MUTED, rect(x + mw + 14.0, cy, room, 36.0), Align::Leading);
        }
        fr.button(rect(ux, cy, uw, 36.0), &label, ButtonStyle::Primary, Action::Review);
    }

    fn draw_dialog(&mut self, width: f32, height: f32) {
        let in_progress = self.busy();
        let last_point = self.prefs.last_point.clone();
        let (fr, Some(p)) = (&mut self.frame, &mut self.dialog) else { return };

        let wide = p.rows.len() > 1 || p.bar.is_some();
        let is_choice = p.rows.iter().any(|s| s.checked.is_some());
        let w = (width - 40.0).min(if p.tool.is_some() {
            if p.rows.is_empty() { 560.0 } else { 700.0 }
        } else if is_choice {
            780.0
        } else if wide {
            680.0
        } else if p.restore_point.is_some() || p.only_me.is_some() {
            560.0
        } else {
            480.0
        });
        let inner = w - 56.0;
        let bh = fr.c.wrapped_height(&p.title, heading(2000), inner);
        let ah = if p.bar.is_some() { 20.0 } else { fr.c.wrapped_height(&p.sub, NORMAL, inner) };
        let detail = p.detailed();
        let ih = if p.input.is_some() { 50.0 } else { 0.0 };
        let top = 24.0
            + bh
            + ih
            + if ah > 0.0 { 6.0 + ah } else { 0.0 }
            + if p.bar.is_some() { 24.0 } else { 0.0 }
            + if detail.is_some() { 26.0 } else { 0.0 }
            + 18.0;
        let has_button = p.accept.is_some() || p.cancel.is_some() || p.skippable || p.stop.is_some() || p.hideable;
        let enter = p.enter.map(|m| (m, fr.button_width(m).max(84.0)));
        let mut asks = vec![];
        if let Some(n) = p.only_me {
            let sub = if n { c!("Other accounts keep them.") } else { c!("All accounts, new ones too.") };
            let options = [(c!("Everyone"), Action::OnlyMe(false)), (c!("Only me"), Action::OnlyMe(true))];
            asks.push((c!("Remove the apps for"), sub.to_string(), options, n));
        }
        if let Some(n) = p.restore_point {
            let sub = if last_point.is_empty() {
                c!("Takes about a minute. Settings can be undone without it.").to_string()
            } else {
                cf!("Takes about a minute. Last one: {0}", lang::date(&last_point))
            };
            let options = [(c!("No"), Action::RestoreMode(false)), (c!("Yes"), Action::RestoreMode(true))];
            asks.push((c!("Make a restore point first?"), sub, options, n));
        }
        let footer = ASK * asks.len() as f32 + if has_button { 72.0 } else { 16.0 };
        let mut places = vec![];
        let whole = dialog_rows(fr, p, 0.0, 0.0, w, None, &mut places);
        p.places = places;

        let most = (height - 80.0 - top - footer).max(0.0);
        let gh = match p.bar {
            Some((_, 1)) if p.rows.is_empty() => 0.0,
            Some((_, t)) => most.min(300.0).min(t as f32 * 44.0 + 24.0),
            None => whole.min(most.min(520.0)),
        };
        let k = rect(
            ((width - w) / 2.0).round(),
            (34.0 + (height - 34.0 - top - footer - gh) / 2.0).round(),
            w,
            top + footer + gh,
        );
        fr.c.filled(k, 10.0, WINDOW);
        fr.c.outline(k, 10.0, WINDOW_RIM, 1.0);

        let (x, mut y) = (k.x + 28.0, k.y + 24.0);
        fr.c.write_wrapped(&p.title, heading(2000), TEXT, x, y, inner, Align::Leading);
        y += bh + 6.0;
        if let Some((n, t)) = p.bar {
            let here = if p.stop.is_some() { (n + 1).min(t) } else { n };
            let m = if t > 1 { format!("{here} / {t}") } else { String::new() };
            let mw = fr.c.width(&m, NORMAL);
            fr.c.write(&p.sub, NORMAL, MUTED, rect(x, y, inner - mw - 16.0, 20.0), Align::Leading);
            fr.c.write(&m, NORMAL, MUTED, rect(x + inner - mw - 1.0, y, mw + 1.0, 20.0), Align::Last);
            let bar = rect(x, y + 32.0, inner, 4.0);
            match detail.map(|g| (g, g.ratio())) {
                None => {
                    let o = fr.ease(Motion::Bar(0), n as f32 / t as f32);
                    fr.fill_ratio(bar, o, ACCENT);
                }
                Some((_, Some(o))) => {
                    let o = fr.ease(Motion::Bar(n + 1), o);
                    fr.fill_ratio(bar, o, ACCENT);
                }
                Some((g, None)) if fr.lively => fr.sweep(bar, g.since.elapsed().as_secs_f32()),
                Some(_) => fr.fill_ratio(bar, 0.0, ACCENT),
            }
            if let Some(g) = detail {
                let (done, pace) = g.texts();
                let half = inner / 2.0;
                fr.c.write(&done, SMALL, TEXT2, rect(x, y + 43.0, half, 18.0), Align::Leading);
                fr.c.write(&pace, SMALL, MUTED, rect(x + half, y + 43.0, half - 1.0, 18.0), Align::Last);
            }
        } else {
            fr.c.write_wrapped(&p.sub, NORMAL, MUTED, x, y, inner, Align::Leading);
        }
        if let Some(typed) = &p.input {
            let beside = enter.map_or(0.0, |(_, bw)| bw + 8.0);
            let (k, e) = (rect(x, y + ah + 14.0, inner - beside, 36.0), Action::Name);
            let hovered = fr.region(k, e, true);
            fr.c.filled(k, ROUND, SURFACE);
            fr.c.outline(k, ROUND, if self.native_name || hovered { ACCENT } else { RIM }, 1.0);
            if !self.native_name {
                let hint = if p.hint.is_empty() { c!("Name") } else { p.hint };
                let (m, r) = if typed.is_empty() { (hint, MUTED) } else { (typed.as_str(), TEXT) };
                fr.c.write(m, NORMAL, r, rect(k.x + 13.0, k.y - 0.5, k.w - 26.0, k.h), Align::Leading);
            }
            self.field = Some(k);
            if let Some((m, bw)) = enter {
                let button_style = if typed.trim().is_empty() { ButtonStyle::Off } else { ButtonStyle::Plain };
                fr.button(rect(x + inner - bw, k.y, bw, k.h), m, button_style, Action::Enter);
            }
        }

        let g = rect(k.x + 1.0, k.y + top, w - 2.0, gh);
        p.scroll.measure(whole, gh);
        if in_progress {
            match p.rows.iter().position(|s| s.waiting).map(|n| p.places[n]) {
                Some((top, h)) => p.scroll.show(top, h),
                None => p.scroll.to_end(),
            }
        }
        if gh > 0.0 {
            fr.horizontal(g.x, g.y, g.w);
            fr.clip(rect(g.x, g.y + 1.0, g.w, g.h - 1.0));
            let pos = p.scroll.pos;
            dialog_rows(fr, p, k.x, g.y - pos, w, Some(g), &mut vec![]);
            fr.bar(Area::Dialog, &mut p.scroll, rect(g.right() - 12.0, g.y, 12.0, gh));
            fr.clipping();
        }
        if !has_button {
            return;
        }
        if gh > 0.0 {
            fr.horizontal(g.x, g.bottom(), g.w);
        }

        let mut ny = k.bottom() - footer;
        for (name, sub, options, n) in &asks {
            let dw = fr.segment_width(&[options[0].0, options[1].0]);
            two_lines(fr, rect(x, ny, inner, ASK), x, inner - dw - 16.0, name, sub);
            fr.segments(x + inner - dw, ny + 14.0, dw + 1.0, *n as usize, options);
            ny += ASK;
            fr.horizontal(g.x, ny, g.w);
        }

        let y = k.bottom() - 72.0 + 18.0;
        if p.bar.is_some() {
            let on = |enabled: bool| if enabled { ButtonStyle::Plain } else { ButtonStyle::Off };
            let mut l = vec![];
            if let Some(pressed) = p.stop.filter(|_| p.passed.is_none()) {
                let more = p.bar.is_some_and(|(n, t)| n + 1 < t);
                if p.can_cancel() {
                    let m = if pressed { c!("Cancelling") } else { c!("Cancel") };
                    l.push((m, on(!pressed), Action::StopInstall));
                } else if more {
                    let m = if pressed { c!("Stopping after this one") } else { c!("Stop after this one") };
                    l.push((m, on(!pressed), Action::StopInstall));
                }
            } else if p.skippable {
                l.push((c!("Stop waiting"), on(p.passed.is_some()), Action::SkipWait));
            }
            if p.hideable {
                l.push((c!("Continue in background"), ButtonStyle::Plain, Action::Hide));
            }
            let mut right = x + inner;
            for (m, button_style, e) in l {
                let dw = fr.button_width(m).max(84.0);
                fr.button(rect(right - dw, y, dw, 36.0), m, button_style, e);
                right -= dw + 8.0;
            }
            return;
        }
        let main_area = p.accept.as_ref().map(|(m, _)| (m, fr.button_width(m).max(104.0)));
        let right = x + inner - main_area.map_or(0.0, |(_, dw)| dw);
        let (told, color) = if p.note.is_empty() { (&p.footer, TEXT2) } else { (&p.note, YELLOW) };
        if !told.is_empty() {
            let blank = right - x - p.cancel.as_ref().map_or(0.0, |(m, _)| fr.button_width(m).max(84.0) + 8.0) - 16.0;
            fr.c.write(told, NORMAL, color, rect(x, y, blank.max(0.0), 36.0), Align::Leading);
        } else if let Some(m) = p.extra {
            let dw = fr.button_width(m).max(84.0);
            fr.button(rect(x, y, dw, 36.0), m, ButtonStyle::Plain, Action::Extra);
        }
        if let Some((m, _)) = &p.cancel {
            let dw = fr.button_width(m).max(84.0);
            let gap = if main_area.is_some() { 8.0 } else { 0.0 };
            fr.button(rect(right - gap - dw, y, dw, 36.0), m, ButtonStyle::Plain, Action::Cancel);
        }
        if let Some((m, dw)) = main_area {
            let nameless = p.tool.is_none() && p.input.as_ref().is_some_and(|s| clean_name(s).is_empty());
            let button_style = if nameless || p.blocked { ButtonStyle::Off } else { ButtonStyle::Primary };
            fr.button(rect(right, y, dw, 36.0), m, button_style, Action::Accept);
        }
    }
}

fn draw_protect(fr: &mut Frame, x: f32, y: f32, w: f32, on: bool) -> f32 {
    let sub = if on { c!("On your protection list") } else { c!("Never selected, removed or changed") };
    draw_switch(fr, x, y, w, '\u{EA18}', c!("Protect"), sub, Action::Protect, on)
}

fn draw_switch(fr: &mut Frame, x: f32, y: f32, w: f32, glyph: char, name: &str, sub: &str, e: Action, on: bool) -> f32 {
    let room = w - 38.0 - 60.0;
    let tall = if fr.c.width(sub, MEDIUM) > room { fr.c.wrapped_height(sub, MEDIUM, room) } else { 0.0 };
    let k = rect(x, y, w, (tall + 34.0).ceil().max(50.0));
    let hovered = fr.region(k, e, true);
    let glow = fr.glow(e, hovered);
    fr.c.filled_opaque(k, ROUND, SURFACE, glow);
    fr.c.glyph(glyph, 1500, if on { GREEN } else { MUTED }, rect(k.x + 8.0, k.y, 18.0, k.h));
    two_lines(fr, k, k.x + 38.0, room, name, sub);
    fr.key(rect(k.right() - 48.0, k.y + (k.h - 20.0) / 2.0, 40.0, 20.0), e, on, hovered);
    fr.draw_focus(k, e);
    k.h
}

fn draw_control(fr: &mut Frame, k: &Item, q: Rect, right: f32, hovered: bool, ed: Action) -> f32 {
    if let Some(d) = k.button {
        let m = lang::translate(d);
        let w = fr.button_width(m).max(84.0);
        fr.button(rect(right - w, q.y + (ROW - 30.0) / 2.0, w, 30.0), m, ButtonStyle::Plain, ed);
        return right - w - 16.0;
    }
    if k.kind != "feature" {
        return right;
    }
    let settled = !k.selected && !k.waiting && !k.measuring && k.kept.is_none();
    let mut left = right;
    if k.kept.is_some() {
        left -= 40.0;
        fr.region(rect(left, q.y, 40.0, ROW), ed, true);
        fr.c.glyph('\u{EA18}', 1300, GREEN, rect(left, q.y, 40.0, ROW));
        left -= 14.0;
    } else if !k.measuring {
        left -= 40.0;
        let place = rect(left, q.y + (ROW - 20.0) / 2.0, 40.0, 20.0);
        fr.key(place, ed, k.applied != k.selected, hovered && k.selectable);
        left -= 14.0;
    }
    if !settled {
        let (m, color) = k.status();
        let w = fr.c.width(m, MEDIUM) + 1.0;
        left -= w;
        fr.c.write(m, MEDIUM, color, rect(left, q.y, w, ROW), Align::Last);
        left -= 16.0;
    }
    left
}

fn draw_themes(fr: &mut Frame, k: Rect, i: usize, t: &theme::Theme) {
    let e = Action::Theme(i);
    let hovered = fr.region(k, e, true);
    let r = |place: u32| t.color[(place & 0xFF) as usize];
    let selected = theme::selected() == i;
    fr.c.filled(k, ROUND, r(BACKDROP));
    fr.c.filled(rect(k.x + 1.0, k.y + 1.0, 34.0, k.h - 2.0), ROUND, r(SIDEBAR));
    fr.c.filled(rect(k.x + 10.0, k.y + 14.0, 16.0, 5.0), 2.5, r(ACCENT));
    for j in 0..3 {
        fr.c.filled(rect(k.x + 10.0, k.y + 27.0 + 11.0 * j as f32, 16.0, 4.0), 2.0, r(RIM));
    }
    let (x, w) = (k.x + 46.0, k.w - 58.0);
    fr.c.write(lang::translate(t.name), HALF, r(TEXT), rect(x, k.y + 10.0, w - 18.0, 20.0), Align::Leading);
    fr.c.filled(rect(x, k.y + 40.0, w, 14.0), 4.0, r(HIGH));
    fr.c.filled(rect(x, k.y + 60.0, w * 0.45, 12.0), 4.0, r(ACCENT));
    for (j, color) in [GREEN, YELLOW, RED].into_iter().enumerate() {
        fr.c.filled(rect(x + w - 12.0 - 17.0 * j as f32, k.y + 60.0, 12.0, 12.0), 6.0, r(color));
    }
    if selected {
        fr.c.glyph('\u{E73E}', 1300, r(ACCENT), rect(k.right() - 28.0, k.y + 10.0, 16.0, 20.0));
    }
    fr.c.outline(
        k,
        ROUND,
        if selected {
            ACCENT
        } else if hovered {
            RIM
        } else {
            LINE
        },
        if selected { 2.0 } else { 1.0 },
    );
    fr.draw_focus(k.grow(3.0), e);
}

fn draw_info(fr: &mut Frame, y: &mut f32, x: f32, w: f32, l: &[(&'static str, String, u32)]) {
    let aw = l.iter().map(|b| fr.c.width(b.0, MEDIUM)).fold(80.0, f32::max).min(w * 0.42) + 14.0;
    for (name, value, color) in l {
        fr.c.write(name, MEDIUM, MUTED, rect(x, *y, aw - 8.0, 19.0), Align::Leading);
        let h = fr.c.write_wrapped(
            &value.replace('\\', "\\\u{200B}"),
            MEDIUM,
            *color,
            x + aw,
            *y + 0.5,
            w - aw,
            Align::Leading,
        );
        *y += h.max(17.0) + 9.0;
    }
}

fn dialog_rows(
    fr: &mut Frame,
    p: &Dialog,
    x: f32,
    head: f32,
    w: f32,
    visible: Option<Rect>,
    places: &mut Vec<(f32, f32)>,
) -> f32 {
    if p.rows.is_empty() {
        return 0.0;
    }
    let mut y = head + 6.0;
    let current = p.rows.iter().position(|s| s.waiting);
    for (n, s) in p.rows.iter().enumerate() {
        let approved = |fr: &mut Frame, y: f32, h: f32, cy: f32| {
            let Some(selected) = s.checked else { return };
            let (e, k) = (Action::SelectDialogRow(n), rect(x + 12.0, y, w - 28.0, h));
            let hovered = fr.region(k, e, true);
            if hovered {
                fr.c.filled(k, ROUND, SURFACE);
            }
            let place = rect(x + 28.0, cy - 9.0, 18.0, 18.0);
            if s.radio {
                fr.option(place, e, selected, hovered)
            } else {
                fr.checkbox(place, e, selected, hovered)
            }
            fr.draw_focus(k, e);
        };
        let checked = if s.checked.is_some() { 30.0 } else { 0.0 };
        if s.section {
            places.push((y - head, 38.0));
            if visible.is_some_and(|g| y + 38.0 > g.y && y < g.bottom()) {
                approved(fr, y + 6.0, 32.0, y + 22.0);
                fr.c.write(
                    &s.name,
                    HALF,
                    MUTED,
                    rect(x + 28.0 + checked, y + 10.0, w - 160.0 - checked, 24.0),
                    Align::Leading,
                );
                fr.c.write(&s.right, NORMAL, MUTED, rect(x + w - 128.0, y + 10.0, 100.0, 24.0), Align::Last);
            }
            y += 38.0;
            continue;
        }
        let inner = if s.mark.is_some() || s.waiting { 26.0 } else { checked };
        let is_queued = s.waiting && current != Some(n);
        let right = if is_queued { c!("Waiting") } else { s.right.as_str() };
        let sw = if right.is_empty() { 0.0 } else { 110.0 };
        let button = s.button.map(|m| (m, fr.button_width(m).max(84.0)));
        let bw = button.map_or(0.0, |(_, bw)| bw + 14.0);
        let (tx, tw) = (x + 28.0 + inner, w - 56.0 - inner - sw - bw);
        let below = if p.tool.is_some() { tw } else { tw + sw };
        let ah = fr.c.wrapped_height(&s.name, NORMAL, tw);
        let bh = fr.c.wrapped_height(&s.sub, SMALL, below);
        let filled = 12.0 + ah + if bh > 0.0 { bh + 2.0 } else { 0.0 };
        let h = if button.is_some() { filled.max(46.0) } else { filled };
        let down = ((h - filled) / 2.0).round();
        places.push((y - head, h));
        if visible.is_some_and(|g| y + h > g.y && y < g.bottom()) {
            approved(fr, y, h, y + h / 2.0);
            if let Some(succeeded) = s.mark {
                fr.c.glyph(
                    if succeeded { '\u{E73E}' } else { '\u{E711}' },
                    1200,
                    if succeeded { GREEN } else { RED },
                    rect(x + 28.0, y + 6.0, 14.0, ah),
                );
            }
            if s.waiting {
                let dot = rect(x + 28.0, y + 6.0, 14.0, ah).center(6.0, 6.0);
                fr.c.filled(dot, 3.0, if is_queued { RIM } else { ACCENT });
            }
            let color = if is_queued { MUTED } else { TEXT };
            fr.c.write_wrapped(&s.name, NORMAL, color, tx, y + 6.0 + down, tw, Align::Leading);
            match s.tone {
                Some(tone) => fr.c.write(right, NORMAL, tone, rect(x + w - 28.0 - sw, y, sw, h), Align::Last),
                None => fr.c.write(right, SMALL, MUTED, rect(x + w - 28.0 - sw - bw, y + 6.0, sw, ah), Align::Last),
            }
            if bh > 0.0 {
                let color = RISK[s.risk as usize];
                fr.c.write_wrapped(&s.sub, SMALL, color, tx, y + 8.0 + ah + down, below, Align::Leading);
            }
            if let Some((m, bw)) = button {
                let place = rect(x + w - 28.0 - bw, y + (h - 30.0) / 2.0, bw, 30.0);
                fr.button(place, m, ButtonStyle::Plain, Action::RowButton(n));
            }
        }
        y += h;
    }
    y - head + 8.0
}

fn draw_tile(fr: &mut Frame, k: &Item, place: Spot, q: Rect, active: bool, narrow: bool) {
    let e = Action::Card(place);
    let hovered = fr.region(q, e, true);
    fr.surface(q, e, active, hovered);
    if k.selected {
        fr.c.outline(q, ROUND, ACCENT, 1.0);
    }
    if narrow {
        fr.explain(q, e, &k.desc, &k.breaks, k.risk);
    }
    let icon = rect(q.x + 14.0, q.y + (q.h - 32.0) / 2.0, 32.0, 32.0);
    match &k.image {
        Some(i) => fr.c.image(i, icon),
        None if k.wait_images => {}
        None => {
            let glyph = install::TAGS.iter().find(|t| t.0 == k.tag).map_or('\u{ECAA}', |t| t.2);
            fr.c.glyph(glyph, 2200, TEXT2, icon);
        }
    }
    let mark = rect(q.right() - 32.0, q.y + (q.h - 18.0) / 2.0, 18.0, 18.0);
    if k.held > 0 {
        fr.c.glyph('\u{E769}', 1300, MUTED, mark);
    } else if k.applied {
        fr.c.glyph('\u{E73E}', 1300, GREEN, mark);
    } else {
        fr.checkbox(mark, e, k.selected, hovered);
    }
    let (x, head) = (q.x + 58.0, q.y + (q.h - 40.0) / 2.0);
    let w = mark.x - x - 10.0;
    fr.c.write(&k.name, NAME, TEXT, rect(x, head, w, 21.0), Align::Leading);
    let version = k.found.as_ref().map(|f| f.version.as_str()).unwrap_or_default();
    let installed = if version.is_empty() { k.status().0.into() } else { format!("{}, {version}", k.status().0) };
    let (sub, color) = match () {
        _ if k.applied => (installed, GREEN),
        _ if k.held > 1 => (k.status().0.into(), MUTED),
        _ => (k.desc.clone(), MUTED),
    };
    fr.c.write(&sub, MEDIUM, color, rect(x, head + 21.0, w, 19.0), Align::Leading);
    fr.draw_focus(q, e);
}

fn draw_category(
    fr: &mut Frame,
    b: &Section,
    place: Spot,
    k: Rect,
    active: bool,
    is_open: bool,
    (top, sub, selected): (&str, &str, bool),
) {
    let e = Action::Card(place);
    let hovered = fr.region(k, e, true);
    fr.surface(k, e, active, hovered);
    fr.c.glyph(b.glyph, 1800, if active || is_open { ACCENT } else { MUTED }, rect(k.x + 17.0, k.y, 20.0, k.h));
    let vw = fr.c.width(top, MEDIUM).max(fr.c.width(sub, MEDIUM)) + 1.0;
    let vx = k.right() - 46.0 - vw;
    let uy = if sub.is_empty() { k.y + (k.h - 21.0) / 2.0 } else { k.y + (k.h - 42.0) / 2.0 };
    fr.c.write(top, MEDIUM, if selected { ACCENT } else { TEXT2 }, rect(vx, uy, vw, 21.0), Align::Last);
    fr.c.write(sub, MEDIUM, GREEN, rect(vx, uy + 22.0, vw, 20.0), Align::Last);
    two_lines(fr, k, k.x + 54.0, vx - k.x - 70.0, &b.name, &b.desc);
    fr.c.glyph(if is_open { '\u{E70E}' } else { '\u{E70D}' }, 1000, MUTED, rect(k.right() - 32.0, k.y, 16.0, k.h));
    fr.draw_focus(k, e);
}

#[allow(clippy::too_many_arguments)]
fn draw_group(
    fr: &mut Frame,
    b: &Section,
    place: Spot,
    k: Rect,
    active: bool,
    is_open: bool,
    selected: usize,
    size: u64,
) {
    let (e, es) = (Action::Card(place), Action::SelectSection(place));
    fr.region(k, e, true);
    let hovered = fr.hovering(e) || fr.hovering(es);
    fr.surface(k, e, active, hovered);
    let approved = rect(k.x + 16.0, k.y + (k.h - 18.0) / 2.0, 18.0, 18.0);
    if b.bucket.is_some_and(|o| o.kind == BucketKind::Segmented) && !b.measuring {
        let current = fr.region(rect(k.x, k.y, 46.0, k.h), es, true);
        if selected > 0 && selected < b.l.len() {
            fr.checkbox_partial(approved)
        } else {
            fr.checkbox(approved, es, selected > 0, current)
        }
    }
    fr.c.glyph(b.glyph, 1700, if active || is_open { ACCENT } else { MUTED }, rect(k.x + 50.0, k.y, 20.0, k.h));
    let m = if b.measuring { c!("measuring").to_string() } else { format_size(size) };
    let mw = fr.c.width(&m, NORMAL) + 1.0;
    let vx = k.right() - 46.0 - mw;
    fr.c.write(&m, NORMAL, if b.measuring { MUTED } else { TEXT }, rect(vx, k.y, mw, k.h), Align::Last);
    let mut right = vx;
    if selected > 0 {
        let s = cf!("{0} selected", selected);
        let sw = fr.c.width(&s, MEDIUM) + 1.0;
        right -= sw + 18.0;
        fr.c.write(&s, MEDIUM, ACCENT, rect(right, k.y, sw, k.h), Align::Last);
    }
    two_lines(fr, k, k.x + 84.0, right - k.x - 100.0, &b.name, &b.desc);
    fr.c.glyph(if is_open { '\u{E70E}' } else { '\u{E70D}' }, 1000, MUTED, rect(k.right() - 32.0, k.y, 16.0, k.h));
    fr.draw_focus(k, e);
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    fr: &mut Frame,
    k: &Item,
    place: Spot,
    q: Rect,
    active: bool,
    with_icon: bool,
    narrow: bool,
    columns: &[(Column, f32)],
) {
    let (e, es, ed) = (Action::Card(place), Action::SelectCard(place), Action::CardButton(place));
    let cleanup = k.kind == "cleanup";

    let boxed = cleanup && k.part.is_none();
    let q = if boxed { rect(q.x, q.y, q.w, q.h - 4.0) } else { q };
    fr.region(q, e, true);
    let hovered = fr.hovering(e) || fr.hovering(es) || fr.hovering(ed);
    if boxed {
        fr.surface(q, e, active, hovered);
    } else {
        let b = rect(q.x, q.y + 1.0, q.w, q.h - 2.0);
        let (glow, lit) = (fr.glow(e, hovered || k.selected), fr.ease(Motion::Active(e), active as u8 as f32));
        fr.c.filled_opaque(b, ROUND, SURFACE, glow);
        fr.c.filled_opaque(b, ROUND, ACTIVE, lit);
    }
    if narrow {
        let on = if k.benefit.is_empty() { k.desc.clone() } else { format!("{}\n{}", k.desc, k.benefit) };
        fr.explain(q, e, &on, &k.breaks, k.risk);
    }

    let indent = if k.part.is_some() { 34.0 } else { 0.0 };
    let approved = rect(q.x + 16.0 + indent, q.y + (q.h - 18.0) / 2.0, 18.0, 18.0);
    let mut x = q.x + if cleanup { 50.0 } else { 54.0 } + indent;
    if let Some(t) = tools::locate(&k.id) {
        fr.c.glyph(t.glyph, 1700, if active { ACCENT } else { MUTED }, rect(q.x + 17.0, q.y, 20.0, q.h));
    } else if k.record.is_some() || k.is_control() && columns.is_empty() {
        x = q.x + 16.0;
    } else if k.is_control() {
    } else if k.kept.is_some() {
        fr.region(rect(q.x, q.y, 46.0, q.h), es, true);
        fr.c.glyph('\u{EA18}', 1300, GREEN, approved);
    } else if k.blocker().is_some() {
        fr.region(rect(q.x, q.y, 46.0, q.h), es, true);
        fr.c.glyph('\u{E72E}', 1300, YELLOW, approved);
    } else if k.applied && k.turnable {
        fr.region(rect(q.x, q.y, 46.0 + indent, q.h), es, true);
        fr.tick(approved, es, !k.selected, hovered);
    } else if k.applied {
        fr.c.glyph('\u{E73E}', 1300, GREEN, approved);
    } else if k.selectable {
        fr.region(rect(q.x, q.y, 46.0 + indent, q.h), es, true);
        fr.checkbox(approved, es, k.selected, hovered);
    }
    if cleanup {
        let g = k.part.as_ref().map(|p| p.glyph()).or(crate::cleanup::locate(k.bucket).map(|o| o.glyph)).unwrap_or(' ');
        fr.c.glyph(g, 1600, MUTED, rect(x, q.y, 20.0, q.h));
        x += 34.0;
    }
    if with_icon {
        let r = rect(x, q.y + (ROW - 28.0) / 2.0, 28.0, 28.0);
        match &k.image {
            Some(i) => fr.c.image(i, r),
            None if k.wait_images => {}
            None => fr.c.glyph('\u{ECAA}', 2000, RIM, r),
        }
        x += 42.0;
    }

    let head = if k.part.is_some() {
        q.y + 1.0
    } else if k.warning_row() {
        q.y + 5.0
    } else {
        q.y + (q.h - 42.0) / 2.0
    };
    let mut right = q.right() - if cleanup { 46.0 } else { 16.0 };
    let mut warning_right = None;
    if k.is_control() {
        right = draw_control(fr, k, q, right, hovered, ed);
    }
    for (s, width) in columns.iter().rev() {
        let c = rect(right - width, q.y, *width, q.h);
        match s {
            Column::Label => {
                let ((m, color), gain) = (k.label(), k.gain_text());
                let single = m.is_empty() || gain.is_empty();
                if !m.is_empty() {
                    let y = if single { c.y + (c.h - 22.0) / 2.0 } else { head - 1.0 };
                    draw_pill(fr, c.right(), y, m, color);
                }
                let below = if single { c } else { rect(c.x, head + 23.0, c.w, 19.0) };
                fr.c.write(&gain, MEDIUM, MUTED, below, Align::Last);

                warning_right = Some(right);
                let pill = if m.is_empty() { 0.0 } else { fr.c.width(m, MEDIUM) + PILL };
                let filled = pill.max(fr.c.width(&gain, MEDIUM)).min(*width);
                right -= if filled > 0.0 { filled + 20.0 } else { 0.0 };
                continue;
            }
            Column::Status => {
                let (m, color) = k.status();
                fr.c.write(m, MEDIUM, color, c, Align::Last);
            }
            Column::Impact => {
                let (m, color) = k.impact();
                fr.c.write(m, MEDIUM, color, c, Align::Last);
            }
            Column::Size => fr.c.write(
                &k.size_text(),
                if cleanup { NORMAL } else { MEDIUM },
                if k.size.is_some_and(|b| b > 0) { TEXT } else { MUTED },
                c,
                Align::Last,
            ),
            Column::When => fr.c.write(&k.when(), MEDIUM, MUTED, c, Align::Last),
            Column::Button => {
                if let Some(d) = k.button {
                    let b = fr.region(c, ed, true);
                    fr.c.write(lang::translate(d), NORMAL, if b { ACCENT_LIGHT } else { ACCENT }, c, Align::Last);
                }
            }
        }
        right -= width + 16.0;
    }
    let w = (right - x).max(0.0);
    let muted_name = k.applied && !k.selected && k.record.is_none() && !k.is_control();
    if k.part.is_some() {
        fr.c.write(&k.name, NORMAL, TEXT, rect(x, head + 1.0, w, 20.0), Align::Leading);
        fr.c.write(&k.desc, SMALL, MUTED, rect(x, head + 21.0, w, 17.0), Align::Leading);
    } else {
        fr.c.write(&k.name, NAME, if muted_name { TEXT3 } else { TEXT }, rect(x, head, w, 22.0), Align::Leading);
        fr.c.write(&k.desc, MEDIUM, MUTED, rect(x, head + 23.0, w, 19.0), Align::Leading);
        if k.warning_row() {
            let color = if k.risk == 2 { RED } else { YELLOW };
            fr.c.glyph('\u{E7BA}', 1100, color, rect(x, head + 44.0, 13.0, 19.0));
            fr.c.write(
                &k.breaks,
                MEDIUM,
                color,
                rect(x + 20.0, head + 43.0, (warning_right.unwrap_or(right) - x - 20.0).max(0.0), 19.0),
                Align::Leading,
            );
        }
    }
    fr.draw_focus(q.grow(-1.0), e);
}
