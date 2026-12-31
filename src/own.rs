use crate::choices::is_card;
use crate::common::*;
use crate::frame::Scroll;
use crate::profile::{self, Wanted};
use crate::ui::*;
use crate::{c, cf, installed, lang, prefs};

pub struct Opening {
    pub wanted: Wanted,
    pub show: bool,
    pub release: bool,
}

#[derive(Clone, Copy)]
pub struct Kept {
    pub selectable: bool,
    turnable: bool,
    button: Option<&'static str>,
}

pub struct Choice {
    pub name: String,
    pub desc: String,
    pub left: usize,
}

const PAGE_ORDER: [&str; 9] =
    ["settings", "custom", "apps", "install", "features", "startup", "nvidia", "amd", "intel"];

impl Wanted {
    fn put(&mut self, id: &str, on: bool) {
        let (to, from) = if on { (&mut self.on, &mut self.off) } else { (&mut self.off, &mut self.on) };
        from.remove(id);
        to.insert(id.into());
    }
    fn forget(&mut self, id: &str) {
        self.on.remove(id);
        self.off.remove(id);
    }
    pub fn fits(&self, k: &Item) -> bool {
        !matches!(k.kind, "cleanup" | "update" | "portable")
            && if k.applied {
                (k.turnable || k.kind == "feature" && k.selectable) && self.off.contains(&k.id)
            } else {
                k.selectable && self.on.contains(&k.id)
            }
    }
}

impl Item {
    pub fn can_protect(&self) -> bool {
        match self.kind {
            "app" | "program" | "portable" | "startup" => true,
            "setting" => !is_card(&self.page),
            "feature" => !self.page.is_empty(),
            _ => false,
        }
    }
    fn protect(&mut self, on: bool) {
        match self.kept {
            None if on => {
                self.kept = Some(Kept { selectable: self.selectable, turnable: self.turnable, button: self.button });
                (self.selectable, self.turnable, self.selected, self.button) = (false, false, false, None);
            }
            Some(k) if !on => {
                (self.selectable, self.turnable, self.button) = (k.selectable, k.turnable, k.button);
                self.kept = None;
            }
            _ => {}
        }
    }
}

impl Ui {
    pub fn keep_items(&mut self) {
        for k in &mut self.items {
            k.protect(k.can_protect() && self.prefs.guards(&k.id));
        }
    }

    fn protection_changed(&mut self) {
        self.prefs.write();
        self.keep_items();
        self.refresh();
    }

    pub fn toggle_protection(&mut self) {
        let Some(k) = self.active.and_then(|y| self.item(y)).filter(|k| k.can_protect()) else { return };
        let (id, name) = (k.id.clone(), k.name.clone());
        if self.prefs.guards(&id) {
            self.prefs.protected.retain(|p| p.0 != id);
        } else {
            self.prefs.protected.push((id, name));
        }
        self.protection_changed();
    }

    pub fn hold_update(&mut self, every: bool) {
        let Some(k) = self.active.and_then(|y| self.item(y)) else { return };
        let Some((app, to)) = k.store.as_ref().map(|a| (a.id.clone(), k.option.clone())) else { return };
        let (id, wanted) = (k.id.clone(), if every { prefs::EVERY } else { &to });
        let on = k.held != if every { 2 } else { 1 };
        self.prefs.hold(&app, on.then_some(wanted));
        self.rebuild();
        self.show_item(&id);
    }

    pub fn show_item(&mut self, id: &str) {
        let place = self.items.iter().position(|k| k.id == id).map(Spot::Original);
        if let Some(y) = place.filter(|y| self.visible.contains(y)) {
            self.active = Some(y);
            self.build_details();
        }
    }

    pub fn stop_protecting(&mut self, id: &str) {
        self.prefs.protected.retain(|p| p.0 != id);
        self.protection_changed();
    }

    pub fn ask_unprotect(&mut self, y: Spot) {
        let Some(k) = self.item(y) else { return };
        let (name, id) = (k.name.clone(), k.id.clone());
        self.open_dialog(Dialog {
            title: cf!("{0} is protected", name),
            sub: c!("It's on your protection list, so nothing selects, removes or changes it.").into(),
            accept: Some((c!("Stop protecting"), Later::Unprotect(id))),
            cancel: Some((c!("Close"), Later::Close)),
            ..Default::default()
        });
    }

    pub fn protected_rows(&self) -> Vec<(char, String)> {
        let name = |id: &str, saved: &str| {
            self.items.iter().find(|k| k.id == id && k.can_protect()).map_or(saved.to_string(), |k| k.name.clone())
        };
        let known = self.prefs.protected.iter().map(|(id, saved)| ('\u{EA18}', name(id, saved)));
        known.chain(self.prefs.folders.iter().map(|y| ('\u{E8B7}', y.clone()))).collect()
    }

    pub fn unprotect(&mut self, n: usize) {
        let first = self.prefs.protected.len();
        if n < first {
            self.prefs.protected.remove(n);
            return self.protection_changed();
        }
        if n - first < self.prefs.folders.len() {
            self.prefs.folders.remove(n - first);
            self.folders_changed();
        }
    }

    pub fn protect_folder(&mut self, y: String) {
        if !self.prefs.folders.iter().any(|x| equal(x, &y)) {
            self.prefs.folders.push(y);
            self.folders_changed();
        }
    }

    fn folders_changed(&mut self) {
        self.prefs.write();
        self.rebuild();
    }
}

impl Ui {
    pub fn in_preset(&self, n: usize, k: &Item) -> bool {
        match (PRESETS.get(n), self.own.get(n.wrapping_sub(PRESETS.len()))) {
            (Some(p), _) => k.selectable && k.presets.contains(p.0),
            (_, Some(o)) => o.wanted.fits(k),
            _ => false,
        }
    }
    pub fn own_preset(&self) -> Option<&profile::Own> {
        self.own.get(self.preset.checked_sub(PRESETS.len())?)
    }
    pub fn preset_count(&self) -> usize {
        PRESETS.len() + self.own.len()
    }

    pub fn choices(&self) -> Vec<Choice> {
        let ready = PRESETS.iter().map(|p| (lang::translate(p.1).to_string(), lang::translate(p.2).to_string()));
        let own = self.own.iter().map(|o| (o.name.clone(), cf!("Your preset, {0}", lang::date(&o.when))));
        let left = |n: usize| self.items.iter().filter(|k| self.in_preset(n, k)).count();
        ready.chain(own).enumerate().map(|(n, (name, desc))| Choice { name, desc, left: left(n) }).collect()
    }

    pub fn preset_content(&self) -> Vec<(String, Vec<String>)> {
        let own = self.own_preset().is_some();
        let page = |id: &str| if own { PAGE_ORDER.contains(&id) } else { id == "apps" || is_card(id) };
        let line = |k: &Item| match k.kind {
            "feature" | "startup" if k.applied == (k.kind == "startup") => format!("{}: {}", k.name, c!("On")),
            "feature" | "startup" => format!("{}: {}", k.name, c!("Off")),
            "setting" if k.applied => format!("{}: {}", k.name, c!("Undo")),
            _ => k.name.clone(),
        };
        self.categories
            .iter()
            .chain(self.pages.iter().filter(|s| page(&s.id)))
            .map(|s| {
                let l = self.items.iter().filter(|k| k.page == s.id && self.in_preset(self.preset, k));
                (s.name.clone(), l.map(line).collect::<Vec<_>>())
            })
            .filter(|x| !x.1.is_empty())
            .collect()
    }

    pub fn use_preset(&mut self, show: bool) {
        if let Some(o) = self.own_preset() {
            let wanted = o.wanted.clone();
            return self.bring(Opening { wanted, show, release: true });
        }
        let Some(p) = PRESETS.get(self.preset) else { return };
        self.select_only(|k| k.presets.contains(p.0));
        if show { self.show_selection() } else { self.review(true) }
    }

    fn show_selection(&mut self) {
        let counts = self.page_counts();
        let has = |id: &&str| self.pages.iter().zip(&counts).any(|(s, n)| s.id == *id && n.selected > 0);
        let page = PAGE_ORDER.into_iter().find(has).unwrap_or(PAGE_ORDER[0]);
        self.open(page);
        if let Some(n) = self.filters.iter().position(|f| f.0 == SELECTED.0) {
            self.perform(Action::Filter(n));
        }
    }

    pub fn load_own(&mut self) {
        let chosen = self.own_preset().map(|o| o.name.clone());
        self.own = profile::own();
        self.pick_own(chosen.as_deref());
    }
    fn pick_own(&mut self, name: Option<&str>) {
        let place = name.and_then(|name| self.own.iter().position(|o| equal(&o.name, name)));
        self.preset = match place {
            Some(n) => PRESETS.len() + n,
            None if self.preset < PRESETS.len() => self.preset,
            None => 0,
        };
        self.scroll_details = Scroll::default();
    }

    pub fn selection(&self) -> Wanted {
        let mut w = Wanted::default();
        for k in self.items.iter().filter(|k| k.selected && !matches!(k.kind, "cleanup" | "update" | "portable")) {
            w.put(&k.id, !k.applied);
        }
        w
    }

    pub fn ask_name(&mut self) {
        let w = self.selection();
        if w.is_empty() {
            return;
        }
        self.open_dialog(Dialog {
            title: c!("Save as preset").into(),
            sub: cf!("{0}. It goes to Home, next to the ready ones.", self.tally(&w)),
            input: Some(String::new()),
            accept: Some((c!("Save"), Later::Close)),
            cancel: Some((c!("Cancel"), Later::Close)),
            ..Default::default()
        });
        self.requests.push(Request::FocusName);
    }

    pub fn name_changed(&mut self, s: String) {
        if let Some(p) = self.dialog.as_mut().filter(|p| p.input.is_some()) {
            p.input = Some(s);
            p.note.clear();
            if let Some(t) = &mut p.tool {
                t.note.clear();
            }
        }
    }

    pub fn save_preset(&mut self, name: &str, replace: bool) {
        if !replace && self.own.iter().any(|o| equal(&o.name, name)) {
            return self.open_dialog(Dialog {
                title: cf!("Replace {0}?", name),
                sub: c!("You already have a preset with this name.").into(),
                accept: Some((c!("Replace"), Later::ReplacePreset(name.into()))),
                cancel: Some((c!("Cancel"), Later::Close)),
                ..Default::default()
            });
        }
        if let Err(e) = profile::save(name, &self.selection()) {
            return self.message(c!("Couldn't save"), &e);
        }
        self.close_dialog();
        self.own = profile::own();
        self.pick_own(Some(name));
        self.select_only(|_| false);
        self.open("overview");
    }

    pub fn ask_delete_preset(&mut self) {
        let Some(name) = self.own_preset().map(|o| o.name.clone()) else { return };
        self.open_dialog(Dialog {
            title: cf!("Delete {0}?", name),
            sub: c!("Only the preset goes. What it changed on this PC stays.").into(),
            accept: Some((c!("Delete"), Later::DeletePreset(name))),
            cancel: Some((c!("Cancel"), Later::Close)),
            ..Default::default()
        });
    }
    pub fn delete_preset(&mut self, name: &str) {
        let Some(o) = self.own.iter().find(|o| o.name == name) else { return };
        if let Err(e) = std::fs::remove_file(&o.path) {
            return self.message(c!("Couldn't delete"), &io_error(e));
        }
        self.own = profile::own();
        self.pick_own(None);
    }
}

impl Ui {
    pub fn whole_pc(&self) -> Wanted {
        let mut w = self.selection();
        let Some(s) = &self.last else { return w };
        for k in s.journal.records.iter().filter(|k| k.sid == sid()) {
            match k.kind.as_str() {
                _ if w.names(&k.id) => {}
                "app" | "startup" => w.put(&k.id, true),
                "program" if installed::parse(&k.id).is_none() => w.put(&k.id, true),
                "feature" => {
                    let Some(f) = s.catalog.features.iter().find(|f| f.id == k.id) else { continue };
                    let is = |l: &[crate::engine::Op]| k.previous.iter().map(|o| &o.raw).eq(l.iter().map(|i| &i.raw));
                    if is(&f.on) || is(&f.off) {
                        w.put(&k.id, is(&f.on));
                    }
                }
                _ => {}
            }
        }
        let replaced = |k: &Item| !k.group.is_empty() && self.items.iter().any(|x| x.selected && x.group == k.group);
        for k in self.items.iter().filter(|k| !k.selected) {
            match k.kind {
                "setting" | "startup" if k.applied && !k.is_default() && !replaced(k) => w.put(&k.id, true),
                "install" if k.applied && k.store.is_some() => w.put(&k.id, true),
                "feature" if !k.measuring && w.names(&k.id) => w.put(&k.id, k.applied),
                "setting" | "startup" | "app" | "program" => w.forget(&k.id),
                _ => {}
            }
        }
        w
    }

    pub fn tally(&self, w: &Wanted) -> String {
        let Some(s) = &self.last else { return String::new() };
        let ids = || w.on.iter().chain(&w.off);
        let kind = |id: &str| match () {
            _ if s.catalog.settings.iter().any(|a| a.id == id) => 0,
            _ if s.catalog.features.iter().any(|f| f.id == id) => 1,
            _ if id.starts_with("store:") => 3,
            _ if self.items.iter().any(|k| k.kind == "startup" && k.id == id)
                || s.journal.records.iter().any(|k| k.kind == "startup" && k.id == id) =>
            {
                4
            }
            _ => 2,
        };
        let n = |wanted: usize| ids().filter(|id| kind(id) == wanted).count();
        let parts = [
            (n(0), cf!("{0} setting|{0} settings", n(0))),
            (n(1), cf!("{0} Windows feature|{0} Windows features", n(1))),
            (n(2), cf!("{0} app to remove|{0} apps to remove", n(2))),
            (n(3), cf!("{0} app to install|{0} apps to install", n(3))),
            (n(4), cf!("{0} startup program|{0} startup programs", n(4))),
        ];
        parts.into_iter().filter(|x| x.0 > 0).map(|x| x.1).collect::<Vec<_>>().join(", ")
    }

    pub fn save_setup(&mut self) {
        let w = self.whole_pc();
        if w.is_empty() {
            return self.message(c!("Nothing to save"), c!("Select or apply a few things first."));
        }
        self.requests.push(Request::SaveFile(c!("This PC").into(), w));
    }
    pub fn export_preset(&mut self) {
        if let Some((name, w)) = self.own_preset().map(|o| (o.name.clone(), o.wanted.clone())) {
            self.requests.push(Request::SaveFile(name, w));
        }
    }
    pub fn saved(&mut self, w: &Wanted) {
        let sub = cf!(
            "{0}. Open the file after a fresh Windows install or on another PC. You see everything in it before it's applied.",
            self.tally(w)
        );
        self.message(c!("Saved"), &sub);
    }

    pub fn open_setup(&mut self, read: Res<Wanted>) {
        match read {
            Ok(wanted) => self.bring(Opening { wanted, show: false, release: false }),
            Err(e) => self.message(c!("Couldn't read the file"), &e),
        }
    }

    fn bring(&mut self, o: Opening) {
        if self.busy() {
            self.hidden = false;
            return;
        }
        self.opening = Some(o);
        self.go_on_opening();
    }

    pub fn names_features(&self) -> bool {
        let Some(s) = &self.last else { return false };
        let named = |w: &Wanted| s.catalog.features.iter().any(|f| w.names(&f.id));
        self.opening.as_ref().is_some_and(|o| named(&o.wanted)) || self.own.iter().any(|o| named(&o.wanted))
    }

    pub fn go_on_opening(&mut self) {
        let Some(o) = self.opening.take() else { return };
        if self.last.is_none() || self.unsettled(&o.wanted) {
            let shown = self.last.is_none() || self.dialog.is_some();
            self.opening = Some(o);
            self.read_features();
            if !shown {
                self.open_dialog(Dialog {
                    title: c!("Reading this PC").into(),
                    sub: c!("The list opens by itself in a few seconds.").into(),
                    cancel: Some((c!("Cancel"), Later::StopOpening)),
                    ..Default::default()
                });
            }
            return;
        }
        self.close_dialog();
        for k in &mut self.items {
            k.selected = false;
        }
        for i in 0..self.items.len() {
            if o.wanted.fits(&self.items[i]) {
                self.mark(i, true);
            }
        }
        self.build_details();
        if self.selected_count() == 0 {
            let m = c!("Everything in it is already applied or doesn't exist on this PC.");
            self.message(c!("Nothing to do"), m);
        } else if o.show {
            self.show_selection();
        } else {
            self.review(o.release);
        }
    }
}
