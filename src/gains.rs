use crate::cleanup::format_size;
use crate::frame::*;
use crate::measure::{self, Before, Snapshot};
use crate::render::*;
use crate::screens::MEDIUM;
use crate::ui::*;
use crate::{c, cf, lang};
use serde_json::json;
use std::collections::HashSet;

const CELLS: f32 = 84.0;

pub struct Cell {
    name: &'static str,
    pub now: String,
    pub was: String,
    pub better: bool,
}

pub struct Gains {
    since: String,
    note: String,
    pub cells: Vec<Cell>,
}

fn seconds(ms: u32) -> String {
    cf!("{0} s", lang::decimal(format!("{:.1}", ms as f32 / 1000.0)))
}

impl Ui {
    pub fn note_before(&mut self) {
        if let Some(s) = self.last.as_ref().filter(|_| self.prefs.before.is_empty()) {
            self.prefs.before = Before::now(s.at_startup()).text();
            self.prefs.write();
        }
    }

    pub fn measure_now(&mut self) {
        self.now = self.last.as_ref().map(|s| Snapshot::take(s.at_startup()));
    }

    pub fn gains(&self) -> Option<Gains> {
        let (s, now, before) = (self.last.as_ref()?, self.now?, Before::parse(&self.prefs.before)?);
        let was = before.at;
        let cell = |name: &'static str, now: String, was: String, better: bool| Cell {
            name,
            now,
            was: if was.is_empty() { was } else { cf!("was {0}", was) },
            better,
        };
        let (first, last) = measure::boot_times(s.journal.metrics.as_ref(), &before.utc);
        let text = |ms: Option<u32>| ms.map(seconds);
        let cells = vec![
            cell(c!("RAM in use"), format_size(now.ram), format_size(was.ram), now.ram < was.ram),
            cell(
                c!("Running processes"),
                now.processes.to_string(),
                was.processes.to_string(),
                now.processes < was.processes,
            ),
            cell(
                c!("Windows startup"),
                text(last).unwrap_or("—".into()),
                text(first).unwrap_or_default(),
                first.zip(last).is_some_and(|(a, b)| b < a),
            ),
            cell(c!("Free disk space"), format_size(now.disk), format_size(was.disk), now.disk > was.disk),
        ];
        let mut note = c!("RAM and processes also depend on the apps you have open.").to_string();
        if last.is_none() {
            note = format!("{} {note}", c!("For the startup time, restart the PC and press Measure again."));
        }
        Some(Gains { since: lang::date(&before.when), note, cells })
    }

    pub fn measure_again(&mut self) {
        let Some(n) = self.last.as_ref().map(|s| s.at_startup()) else { return };
        let plan = json!({ "boots": true, "metrics": { "startup": n }, "lang": lang::LANGS[lang::selected()].0 });
        let done = Box::new(|_| c!("Measured").into());
        self.run(Some(plan), 1, c!("Measuring"), done, HashSet::new(), vec![]);
        self.stay_silent();
    }

    pub fn ask_start_over(&mut self) {
        let Some(b) = Before::parse(&self.prefs.before) else { return };
        self.open_dialog(Dialog {
            title: c!("Start over?").into(),
            sub: cf!("The first measurement, from {0}, is replaced by how the PC is now.", lang::date(&b.when)),
            accept: Some((c!("Start over"), Later::StartOver)),
            cancel: Some((c!("Cancel"), Later::Close)),
            ..Default::default()
        });
    }

    pub fn start_over(&mut self) {
        self.prefs.before.clear();
        self.note_before();
        self.measure_now();
    }
}

pub fn draw_gains(fr: &mut Frame, x: f32, top: f32, w: f32, g: &Gains) -> f32 {
    let (again, over) = (c!("Measure again"), c!("Start over"));
    let (aw, ow) = (fr.button_width(again), fr.button_width(over));
    fr.button(rect(x + w - aw, top, aw, 32.0), again, ButtonStyle::Plain, Action::MeasureAgain);
    fr.button(rect(x + w - aw - 4.0 - ow, top, ow, 32.0), over, ButtonStyle::Bare, Action::StartOver);
    let (name, room) = (c!("Before and after"), w - aw - ow - 20.0);
    let nw = fr.c.width(name, bold(1500)).min(room);
    fr.c.write(name, bold(1500), TEXT, rect(x, top, nw + 1.0, 32.0), Align::Leading);
    let since = cf!("since {0}", g.since);
    if fr.c.width(&since, MEDIUM) < room - nw - 14.0 {
        fr.c.write(&since, MEDIUM, MUTED, rect(x + nw + 14.0, top + 1.0, room - nw - 14.0, 32.0), Align::Leading);
    }
    let k = rect(x, top + 42.0, w, CELLS);
    fr.c.filled(k, ROUND, SURFACE);
    fr.c.outline(k, ROUND, LINE, 1.0);
    let cw = w / g.cells.len() as f32;
    for (n, c) in g.cells.iter().enumerate() {
        let (cx, inner) = (x + cw * n as f32, cw - 28.0);
        if n > 0 {
            fr.c.filled(rect(cx, k.y + 14.0, 1.0, k.h - 28.0), 0.0, LINE);
        }
        fr.c.write(c.name, SMALL, MUTED, rect(cx + 16.0, k.y + 9.0, inner, 18.0), Align::Leading);
        fr.c.write(&c.now, heading(1800), TEXT, rect(cx + 16.0, k.y + 28.0, inner, 26.0), Align::Leading);
        let color = if c.better { GREEN } else { MUTED };
        fr.c.write(&c.was, SMALL, color, rect(cx + 16.0, k.y + 57.0, inner, 18.0), Align::Leading);
    }
    let note = fr.c.write_wrapped(&g.note, SMALL, MUTED, x, k.bottom() + 8.0, w, Align::Leading);
    42.0 + CELLS + 8.0 + note + 22.0
}
