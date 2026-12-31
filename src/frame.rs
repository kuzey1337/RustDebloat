use crate::render::*;
use crate::ui::{Action, Area};
use std::collections::HashMap;

pub use crate::theme::*;
pub const RISK: [u32; 3] = [MUTED, YELLOW, RED];

pub const NORMAL: Style = style(1400);
pub const HALF: Style = bold(1400);
pub const SMALL: Style = style(1250);
pub const NAME: Style = style(1500);
pub const ROUND: f32 = 6.0;
pub const ENTRY: f32 = 34.0;

#[derive(Default, Clone)]
pub struct Scroll {
    pub pos: f32,
    pub target: f32,
    content: f32,
    pub viewport: f32,
    trace: Rect,
}
impl Scroll {
    fn most(&self) -> f32 {
        (self.content - self.viewport).max(0.0)
    }
    pub fn measure(&mut self, content: f32, viewport: f32) {
        (self.content, self.viewport) = (content, viewport);
        self.target = self.target.clamp(0.0, self.most());
        self.pos = self.pos.clamp(0.0, self.most());
    }
    pub fn go(&mut self, y: f32) {
        self.target = y.clamp(0.0, self.most());
    }
    pub fn to_end(&mut self) {
        self.target = self.most();
        self.pos = self.target;
    }

    pub fn show(&mut self, top: f32, height: f32) {
        if top < self.target {
            self.go(top);
        } else if top + height > self.target + self.viewport {
            self.go(top + height - self.viewport);
        }
    }
    fn thumb(&self) -> Option<Rect> {
        if self.most() < 1.0 {
            return None;
        }
        let h = (self.trace.h * self.viewport / self.content).max(36.0);
        Some(rect(self.trace.x, self.trace.y + (self.trace.h - h) * self.pos / self.most(), self.trace.w, h))
    }

    pub fn grab(&self, y: f32) -> f32 {
        self.thumb().map(|t| if y >= t.y && y < t.bottom() { y - t.y } else { t.h / 2.0 }).unwrap_or(0.0)
    }
    pub fn drag(&mut self, y: f32, grip: f32) {
        if let Some(t) = self.thumb() {
            self.go((y - grip - self.trace.y) / (self.trace.h - t.h).max(1.0) * self.most());
            self.pos = self.target;
        }
    }

    pub fn step(&mut self, sn: f32, smooth: bool) -> bool {
        let diff = self.target - self.pos;
        if !smooth || diff.abs() < 0.5 {
            self.pos = self.target;
            return false;
        }
        self.pos += diff * (1.0 - (-sn / 0.045).exp());
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Motion {
    Hover(Action),
    Active(Action),
    Check(Action),
    Switch(Action),
    Bar(usize),
    Nav,
    Page,
    Fold,
    Footer,
    Dialog,
}

struct Ease {
    now: f32,
    target: f32,
    seen: bool,
}
impl Ease {
    fn settled(&self) -> bool {
        (self.target - self.now).abs() < 0.004 * self.target.abs().max(1.0)
    }
}

pub struct Region {
    #[cfg_attr(not(feature = "selftest"), allow(dead_code))]
    pub k: Rect,
    visible: Rect,
    pub e: Action,
    pub clickable: bool,
}

struct Hint {
    k: Rect,
    e: Action,
    text: String,
    breaks: String,
    risk: u8,
}

pub struct Frame {
    pub c: Painter,
    pub regions: Vec<Region>,
    pub hot: Option<Action>,
    pub focus: Option<Action>,
    pub focus_visible: bool,
    pub hint_open: Option<Action>,
    pub enabled: bool,
    pub lively: bool,
    eases: HashMap<Motion, Ease>,
    hint: Option<Hint>,
    clip: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum ButtonStyle {
    Primary,
    Plain,
    Bare,
    Selected,
    Off,
}

impl Frame {
    pub fn new(c: Painter) -> Frame {
        Frame {
            c,
            regions: vec![],
            hot: None,
            focus: None,
            focus_visible: false,
            hint_open: None,
            enabled: true,
            lively: false,
            eases: HashMap::new(),
            hint: None,
            clip: None,
        }
    }

    pub fn ease(&mut self, m: Motion, target: f32) -> f32 {
        if !self.lively || target == 0.0 && !self.eases.contains_key(&m) {
            return target;
        }
        let e = self.eases.entry(m).or_insert(Ease { now: target, target, seen: true });
        (e.target, e.seen) = (target, true);
        e.now
    }
    pub fn enter(&mut self, m: Motion) -> f32 {
        if self.lively && !self.eases.contains_key(&m) {
            self.start(m, 0.0);
        }
        self.ease(m, 1.0)
    }
    pub fn start(&mut self, m: Motion, from: f32) {
        if self.lively {
            self.eases.insert(m, Ease { now: from, target: 1.0, seen: true });
        }
    }
    pub fn moving(&self) -> bool {
        self.eases.values().any(|e| !e.settled())
    }
    pub fn step(&mut self, sn: f32) -> bool {
        self.eases.retain(|_, e| std::mem::take(&mut e.seen) && !(e.target == 0.0 && e.settled()));
        for (m, e) in &mut self.eases {
            let pace = if matches!(m, Motion::Hover(_) | Motion::Active(_)) { 0.04 } else { 0.065 };
            e.now += (e.target - e.now) * (1.0 - (-sn / pace).exp());
            if e.settled() {
                e.now = e.target;
            }
        }
        self.moving()
    }

    pub fn glow(&mut self, e: Action, on: bool) -> f32 {
        self.ease(Motion::Hover(e), on as u8 as f32)
    }
    pub fn surface(&mut self, k: Rect, e: Action, active: bool, hovered: bool) {
        let (glow, lit) = (self.glow(e, hovered), self.ease(Motion::Active(e), active as u8 as f32));
        self.c.filled(k, ROUND, SURFACE);
        self.c.filled_opaque(k, ROUND, HIGH, glow);
        self.c.filled_opaque(k, ROUND, ACTIVE, lit);
    }

    pub fn begin(&mut self) -> bool {
        self.regions.clear();
        self.hint = None;
        self.clip = None;
        self.enabled = true;
        self.c.begin(BACKDROP)
    }

    pub fn locate(&self, x: f32, y: f32) -> Option<&Region> {
        self.regions.iter().rev().find(|b| b.visible.inside(x, y))
    }
    pub fn hint_candidate(&self) -> Option<Action> {
        self.hint.as_ref().map(|i| i.e)
    }

    pub fn region(&mut self, k: Rect, e: Action, clickable: bool) -> bool {
        if !self.enabled {
            return false;
        }
        let visible = self.clip.map(|o| k.clip_to(&o)).unwrap_or(k);
        self.regions.push(Region { k, visible, e, clickable });
        self.hot == Some(e)
    }
    pub fn hovering(&self, e: Action) -> bool {
        self.enabled && self.hot == Some(e)
    }
    pub fn explain(&mut self, k: Rect, e: Action, text: &str, breaks: &str, risk: u8) {
        let here = self.hot == Some(e) || self.focus_visible && self.focus == Some(e);
        if self.enabled && here && !(text.is_empty() && breaks.is_empty()) {
            self.hint = Some(Hint { k, e, text: text.into(), breaks: breaks.into(), risk });
        }
    }
    pub fn draw_focus(&self, k: Rect, e: Action) {
        if self.enabled && self.focus_visible && self.focus == Some(e) {
            self.c.outline(k, ROUND, ACCENT, 1.5);
        }
    }

    pub fn clip(&mut self, k: Rect) {
        self.clip = Some(k);
        self.c.clip(k);
    }
    pub fn clipping(&mut self) {
        self.clip = None;
        self.c.clipping();
    }

    pub fn horizontal(&self, x: f32, y: f32, w: f32) {
        self.c.filled(rect(x, y, w, 1.0), 0.0, LINE);
    }

    pub fn button(&mut self, k: Rect, text: &str, t: ButtonStyle, e: Action) {
        let hovered = t != ButtonStyle::Off && self.region(k, e, true);
        let glow = self.glow(e, hovered);
        match t {
            ButtonStyle::Primary => {
                self.c.filled(k, ROUND, ACCENT);
                self.c.filled_opaque(k, ROUND, ACCENT_LIGHT, glow);
                self.c.write(text, HALF, DARK, k, Align::Center);
            }
            ButtonStyle::Plain => {
                self.c.filled(k, ROUND, HIGH);
                self.c.filled_opaque(k, ROUND, BRIGHT, glow);
                self.c.write(text, NORMAL, TEXT, k, Align::Center);
            }
            ButtonStyle::Selected => {
                self.c.filled(k, ROUND, ACTIVE);
                self.c.outline(k, ROUND, ACCENT, 1.0);
                self.c.write(text, NORMAL, TEXT, k, Align::Center);
            }
            ButtonStyle::Bare => {
                self.c.filled_opaque(k, ROUND, SURFACE, glow);
                self.c.write(text, NORMAL, if hovered { TEXT } else { MUTED }, k, Align::Center);
            }
            ButtonStyle::Off => {
                self.c.filled(k, ROUND, SURFACE);
                self.c.write(text, NORMAL, RIM, k, Align::Center);
            }
        }
        self.draw_focus(k.grow(3.0), e);
    }
    pub fn button_width(&mut self, text: &str) -> f32 {
        self.c.width(text, HALF) + 32.0
    }

    pub fn checkbox(&mut self, k: Rect, e: Action, selected: bool, hovered: bool) {
        let t = self.ease(Motion::Check(e), selected as u8 as f32);
        if t < 1.0 {
            self.c.outline(k, 4.0, if hovered { ACCENT } else { RIM }, 1.0);
        }
        if t > 0.0 {
            let before = self.c.opaque;
            self.c.opaque = before * t;
            self.c.filled(k.center(k.w * (0.5 + 0.5 * t), k.h * (0.5 + 0.5 * t)), 4.0, ACCENT);
            self.c.glyph('\u{E73E}', 1150, DARK, k);
            self.c.opaque = before;
        }
    }

    pub fn tick(&mut self, k: Rect, e: Action, on: bool, hovered: bool) {
        let t = self.ease(Motion::Check(e), on as u8 as f32);
        self.c.outline(k, 4.0, if hovered || !on { ACCENT } else { RIM }, 1.0);
        if t > 0.0 {
            let before = self.c.opaque;
            self.c.opaque = before * t;
            self.c.glyph('\u{E73E}', 1150, GREEN, k);
            self.c.opaque = before;
        }
    }

    pub fn checkbox_partial(&mut self, k: Rect) {
        self.c.filled(k, 4.0, ACCENT);
        self.c.filled(k.center(10.0, 2.0), 1.0, DARK);
    }

    pub fn segments(&mut self, x: f32, y: f32, w: f32, selected: usize, l: &[(&str, Action)]) -> f32 {
        let (mut cx, mut cy) = (x, y);
        for (i, (name, e)) in l.iter().enumerate() {
            let dw = self.c.width(name, NORMAL) + 30.0;
            if cx + dw > x + w && cx > x {
                (cx, cy) = (x, cy + 42.0);
            }
            self.button(
                rect(cx, cy, dw, 36.0),
                name,
                if i == selected { ButtonStyle::Selected } else { ButtonStyle::Plain },
                *e,
            );
            cx += dw + 6.0;
        }
        cy + 36.0 - y
    }
    pub fn choices(&mut self, k: Rect, area: Area, scroll: &mut Scroll, selected: Action, l: &[(&str, Action)]) {
        let q = rect(k.x + 4.0, k.y + 4.0, k.w - 8.0, k.h - 8.0);
        let fresh = scroll.viewport == 0.0;
        scroll.measure(l.len() as f32 * ENTRY, q.h);
        if fresh {
            let row = l.iter().position(|x| x.1 == selected).unwrap_or(0) as f32;
            scroll.go((row - (q.h / ENTRY / 2.0).floor()) * ENTRY);
            scroll.pos = scroll.target;
        }
        self.c.filled(k, ROUND, SURFACE);
        self.c.outline(k, ROUND, WINDOW_RIM, 1.0);
        self.clip(q);
        for (i, (name, e)) in l.iter().enumerate() {
            let r = rect(q.x, q.y + i as f32 * ENTRY - scroll.pos, q.w - 12.0, ENTRY);
            if r.bottom() <= q.y + 0.5 || r.y >= q.bottom() - 0.5 {
                continue;
            }
            let hovered = self.region(r, *e, true);
            let (glow, line) = (self.glow(*e, hovered), rect(r.x, r.y + 1.0, r.w, r.h - 2.0));
            self.c.filled_opaque(line, ROUND, HIGH, glow);
            if *e == selected {
                self.c.filled(line, ROUND, ACTIVE);
                self.c.glyph('\u{E73E}', 1200, ACCENT, rect(r.right() - 32.0, r.y, 20.0, r.h));
            }
            self.c.write(name, NORMAL, TEXT, rect(r.x + 12.0, r.y - 0.5, r.w - 48.0, r.h), Align::Leading);
            self.draw_focus(line, *e);
        }
        self.clipping();
        self.bar(area, scroll, rect(q.right() - 10.0, q.y, 12.0, q.h));
    }
    pub fn segment_width(&mut self, l: &[&str]) -> f32 {
        l.iter().map(|m| self.c.width(m, NORMAL) + 36.0).sum::<f32>() - 6.0
    }

    pub fn fill_ratio(&self, k: Rect, ratio: f32, color: u32) {
        self.c.filled(k, k.h / 2.0, BRIGHT);
        if ratio > 0.0 {
            self.c.filled(rect(k.x, k.y, (k.w * ratio.min(1.0)).max(k.h), k.h), k.h / 2.0, color);
        }
    }
    pub fn sweep(&self, k: Rect, time: f32) {
        self.c.filled(k, k.h / 2.0, BRIGHT);
        let part = k.w * 0.28;
        let t = (time / 1.5).fract();
        let left = k.x - part + (k.w + part) * t * t * (3.0 - 2.0 * t);
        self.c.filled(rect(left, k.y, part, k.h).clip_to(&k), k.h / 2.0, ACCENT);
    }
    pub fn option(&mut self, k: Rect, e: Action, selected: bool, hovered: bool) {
        let t = self.ease(Motion::Check(e), selected as u8 as f32);
        self.c.outline(k, k.w / 2.0, if selected || hovered { ACCENT } else { RIM }, 1.0);
        if t > 0.0 {
            self.c.filled_opaque(k.center(8.0 * t, 8.0 * t), 4.0 * t, ACCENT, t);
        }
    }

    pub fn key(&mut self, k: Rect, e: Action, on: bool, hovered: bool) {
        let t = self.ease(Motion::Switch(e), on as u8 as f32);
        if t < 1.0 {
            self.c.outline(k, k.h / 2.0, if hovered { TEXT } else { RIM }, 1.0);
        }
        self.c.filled_opaque(k, k.h / 2.0, ACCENT, t);
        let n = k.h - 8.0;
        let knob = rect(k.x + 4.0 + (k.w - n - 8.0) * t, k.y + 4.0, n, n);
        self.c.filled(knob, n / 2.0, if t > 0.5 { DARK } else { MUTED });
    }

    pub fn bar(&mut self, area: Area, k: &mut Scroll, trace: Rect) {
        k.trace = trace;
        let Some(t) = k.thumb() else { return };
        let hovered = self.region(trace, Action::Bar(area), false);
        let w = if hovered { 6.0 } else { 4.0 };
        self.c.filled(
            rect(trace.right() - w - 2.0, t.y + 2.0, w, t.h - 4.0),
            w / 2.0,
            if hovered { RIM } else { BRIGHT },
        );
    }

    pub fn draw_hint(&mut self, width: f32, height: f32) {
        let Some(i) = self.hint.as_ref().filter(|i| self.hint_open == Some(i.e)) else { return };
        let (text, breaks, risk, k) = (i.text.clone(), i.breaks.clone(), i.risk, i.k);
        let c = &mut self.c;
        let w = c.width(&text, SMALL).max(c.width(&breaks, SMALL)).min(320.0);
        let h1 = c.wrapped_height(&text, SMALL, w);
        let h2 = c.wrapped_height(&breaks, SMALL, w);
        let gap = if text.is_empty() || breaks.is_empty() { 0.0 } else { 5.0 };
        let h = 14.0 + h1 + gap + h2;
        let x = k.x.min(width - w - 20.0 - 8.0).max(8.0);
        let y = if k.bottom() + 4.0 + h > height - 8.0 { (k.y - 4.0 - h).max(8.0) } else { k.bottom() + 4.0 };
        let q = rect(x, y, w + 20.0, h);
        c.filled(q, ROUND, HIGH);
        c.outline(q, ROUND, WINDOW_RIM, 1.0);
        c.write_wrapped(&text, SMALL, TEXT, x + 10.0, y + 7.0, w, Align::Leading);
        c.write_wrapped(&breaks, SMALL, RISK[risk as usize], x + 10.0, y + 7.0 + h1 + gap, w, Align::Leading);
    }
}
