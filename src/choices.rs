use crate::frame::*;
use crate::render::*;
use crate::screens::{MEDIUM, TOP, two_lines};
use crate::ui::*;
use crate::{c, cf, lang};

pub const CHOICE: f32 = 62.0;
pub const BANNER: f32 = 66.0;
const BAR: f32 = 36.0;
const LEAST: f32 = 288.0;

pub const CARDS: [(&str, &str); 3] = [("nvidia", "NVIDIA"), ("amd", "AMD"), ("intel", "Intel")];

pub fn is_card(page: &str) -> bool {
    CARDS.iter().any(|c| c.0 == page)
}

pub const MODES: [(&str, &str); 3] = [("n", "Performance"), ("q", "Best picture"), ("", "Driver default")];

pub fn mode_text(mode: Option<usize>) -> &'static str {
    match mode {
        Some(0) => c!("The driver is set up for speed."),
        Some(1) => c!("The driver is set up for the best picture."),
        Some(_) => c!("The driver uses its own values."),
        None => c!("Pick one and it fills in the rows below."),
    }
}

struct Part<'a> {
    e: Action,
    text: &'a str,
    current: bool,
    chosen: bool,
}

fn draw_parts(fr: &mut Frame, bar: Rect, parts: &[Part]) {
    fr.c.filled(bar, ROUND, SIDEBAR);
    fr.c.outline(bar, ROUND, LINE, 1.0);
    let w = (bar.w - 6.0) / parts.len() as f32;
    for (n, p) in parts.iter().enumerate() {
        let hit = rect(bar.x + 3.0 + w * n as f32, bar.y, w, bar.h);
        let part = rect(hit.x, hit.y + 3.0, hit.w, hit.h - 6.0);
        let hovered = fr.region(hit, p.e, true);
        let glow = fr.glow(p.e, hovered && !p.current && !p.chosen);
        fr.c.filled_opaque(part, ROUND - 2.0, HIGH, glow);
        let lit = fr.ease(Motion::Active(p.e), p.current as u8 as f32);
        fr.c.filled_opaque(part, ROUND - 2.0, BRIGHT, lit);
        let chosen = fr.ease(Motion::Check(p.e), p.chosen as u8 as f32);
        fr.c.filled_opaque(part, ROUND - 2.0, ACCENT, chosen);
        let color = match () {
            _ if p.chosen => DARK,
            _ if p.current || hovered => TEXT,
            _ => MUTED,
        };
        fr.c.write(p.text, if p.chosen || p.current { HALF } else { NORMAL }, color, part, Align::Center);
        fr.draw_focus(part, p.e);
    }
}

impl Ui {
    pub fn card(&self) -> &str {
        if is_card(&self.page) { &self.page } else { CARDS[0].0 }
    }

    fn mode_targets(&self, page: &str, mode: usize) -> Vec<usize> {
        let letter = MODES[mode].0;
        let fits = |k: &Item| if letter.is_empty() { k.is_default() } else { k.presets.contains(letter) };
        let l = self.items.iter().enumerate();
        l.filter(|(_, k)| k.page == page && k.kind == "setting" && fits(k)).map(|(i, _)| i).collect()
    }

    pub fn mode(&self) -> Option<usize> {
        self.mode_of(self.card())
    }
    pub fn mode_of(&self, page: &str) -> Option<usize> {
        let picked = |group: &str| self.items.iter().any(|k| k.selected && k.group == group);
        let stays = |k: &Item| k.selected || k.applied && !picked(&k.group);
        (0..MODES.len()).find(|m| {
            let l = self.mode_targets(page, *m);
            !l.is_empty() && l.iter().all(|i| stays(&self.items[*i]))
        })
    }

    pub fn set_mode(&mut self, mode: usize) {
        let page = self.card().to_string();
        for k in self.items.iter_mut().filter(|k| k.page == page) {
            k.selected = false;
        }
        for i in self.mode_targets(&page, mode) {
            self.select(i, true);
        }
        self.frame.start(Motion::Page, 0.6);
    }

    pub fn choice_width(&mut self) -> f32 {
        let mut most = LEAST;
        for b in &self.sections {
            let widest = b.l.iter().map(|i| self.frame.c.width(&self.items[*i].option, HALF)).fold(0.0, f32::max);
            most = most.max(b.l.len() as f32 * (widest + 24.0));
        }
        most.ceil()
    }

    pub fn draw_banner(&mut self, k: Rect) {
        let mode = self.mode();
        let waiting = self.items.iter().filter(|k| k.page == self.page && k.selected).count();
        let fr = &mut self.frame;
        fr.c.filled(k, ROUND, SURFACE);
        fr.c.outline(k, ROUND, LINE, 1.0);
        let names = MODES.map(|m| lang::translate(m.1));
        let widest = names.iter().map(|m| fr.c.width(m, HALF)).fold(0.0, f32::max);
        let w = ((widest + 28.0) * names.len() as f32 + 6.0).min(k.w * 0.6);
        let bar = rect(k.right() - 14.0 - w, k.y + (k.h - BAR) / 2.0, w, BAR);
        fr.c.glyph('\u{E945}', 1700, ACCENT, rect(k.x + 17.0, k.y, 20.0, k.h));
        let sub = match waiting {
            0 => mode_text(mode).into(),
            n => cf!("{0} value picked, not applied yet|{0} values picked, not applied yet", n),
        };
        two_lines(fr, k, k.x + 54.0, bar.x - k.x - 70.0, c!("Automatic"), &sub);
        let part = |i: usize| Part {
            e: Action::Mode(i),
            text: names[i],
            current: mode == Some(i) && waiting == 0,
            chosen: mode == Some(i) && waiting > 0,
        };
        draw_parts(fr, bar, &[part(0), part(1), part(2)]);
    }

    pub fn choice_details(&mut self, i: usize, q: Rect, x: f32, w: f32) {
        let undo = self.undoable(i).is_some();
        let Some(b) = self.sections.get(i) else { return };
        let fr = &mut self.frame;
        let g = rect(q.x, TOP - 8.0, q.w, q.h - TOP + 8.0 - if undo { 68.0 } else { 0.0 });
        fr.clip(g);
        let head = g.y + 8.0 - self.scroll_details.pos;
        let mut y = head;
        y += fr.c.write_wrapped(&b.name, heading(1800), TEXT, x, y, w, Align::Leading) + 8.0;
        y += fr.c.write_wrapped(&b.desc, NORMAL, TEXT2, x, y, w, Align::Leading) + 16.0;
        for i in &b.l {
            let k = &self.items[*i];
            fr.horizontal(x, y, w);
            y += 13.0;
            let (state, color) = if k.selected || k.applied { k.status() } else { ("", MUTED) };
            let sw = fr.c.width(state, MEDIUM) + 1.0;
            fr.c.write(&k.option, HALF, TEXT, rect(x, y, w - sw - 12.0, 20.0), Align::Leading);
            fr.c.write(state, MEDIUM, color, rect(x + w - sw, y, sw, 20.0), Align::Last);
            y += 24.0;
            y += fr.c.write_wrapped(&k.desc, NORMAL, TEXT2, x, y, w, Align::Leading);
            for (text, color) in [(&k.benefit, MUTED), (&k.breaks, YELLOW)] {
                if !text.is_empty() {
                    y += 5.0 + fr.c.write_wrapped(text, MEDIUM, color, x, y + 5.0, w, Align::Leading);
                }
            }
            y += 14.0;
        }
        self.scroll_details.measure(y - head + 12.0, g.h);
        fr.bar(Area::Details, &mut self.scroll_details, rect(g.right() - 12.0, g.y, 12.0, g.h));
        fr.clipping();
        if undo {
            fr.button(rect(x, q.bottom() - 54.0, w, 36.0), c!("Undo"), ButtonStyle::Plain, Action::DetailButton);
        }
    }
}

pub fn draw_choice(fr: &mut Frame, b: &Section, items: &[Item], place: Spot, k: Rect, active: bool, width: f32) {
    let e = Action::Card(place);
    fr.region(k, e, true);
    let hovered = fr.hovering(e) || b.l.iter().any(|i| fr.hovering(Action::Choose(*i)));
    fr.surface(k, e, active, hovered);
    let width = width.min(k.w * 0.6);
    let bar = rect(k.right() - 12.0 - width, k.y + (k.h - BAR) / 2.0, width, BAR);
    two_lines(fr, k, k.x + 18.0, bar.x - k.x - 34.0, &b.name, &b.desc);
    let pending = b.l.iter().any(|i| items[*i].selected);
    let part = |i: &usize| {
        let k = &items[*i];
        Part { e: Action::Choose(*i), text: &k.option, current: k.applied && !pending, chosen: k.selected }
    };
    draw_parts(fr, bar, &b.l.iter().map(part).collect::<Vec<_>>());
    fr.draw_focus(k, e);
}
