use crate::guard;
use crate::journal::Record;
use crate::prefs::Prefs;
use crate::profile::{self, Wanted};
use crate::scan::ScanResult;
use crate::selftest::Report;
use crate::selftest_pages::{dialog_text, scanned};
use crate::selftest_screens::*;
use crate::ui::*;
use crate::{lang, theme};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);
const REMOVED: &str = "Trial.RemovedApp";

fn shows(s: &mut Stage, e: Action) -> bool {
    s.draw();
    s.a.frame.regions.iter().any(|b| b.e == e)
}
fn selected(s: &Stage) -> BTreeSet<String> {
    s.a.items.iter().filter(|k| k.selected).map(|k| k.id.clone()).collect()
}
fn set(l: &[&str]) -> BTreeSet<String> {
    l.iter().map(|s| s.to_string()).collect()
}
fn asked_to_save(s: &mut Stage) -> Option<(String, Wanted)> {
    std::mem::take(&mut s.a.requests).into_iter().find_map(|q| match q {
        Request::SaveFile(name, w) => Some((name, w)),
        _ => None,
    })
}
fn place_of(s: &Stage, id: &str) -> usize {
    s.a.items.iter().position(|k| k.id == id).unwrap()
}
fn record(id: &str, kind: &str) -> Record {
    Record {
        id: id.into(),
        name: "Trial".into(),
        kind: kind.into(),
        sid: crate::common::sid(),
        when: "2026-12-30 16:00".into(),
        ..Default::default()
    }
}

pub fn own(r: &mut Report, folder: &Path) {
    let first = Prefs::read();
    Prefs::default().write();
    guard::check(r, folder);
    let mut s = scanned(folder);
    profile::check(r, folder);
    presets(r, &mut s);
    protection(r, &mut s);
    whole_pc(r, &mut s);
    opening(r, &mut s);
    only_me(r, &mut s);
    in_every_language(r, &mut s);
    first.write();
}

fn choose(s: &mut Stage) -> BTreeSet<String> {
    s.a.perform(Action::Unselect);
    let mut kinds = vec![];
    for i in 0..s.a.items.len() {
        let k = &s.a.items[i];
        let fits = k.selectable && k.group.is_empty() && matches!(k.kind, "setting" | "install" | "app");
        if fits && kinds.iter().filter(|x| **x == k.kind).count() < 2 {
            kinds.push(k.kind);
            s.a.select(i, true);
        }
    }
    selected(s)
}

fn presets(r: &mut Report, s: &mut Stage) {
    s.a.perform(Action::Unselect);
    s.go("privacy");
    r.check(!shows(s, Action::SavePreset), "without a selection there is nothing to save as a preset");
    let l = choose(s);
    r.check(s.click(Action::SavePreset), format!("the footer offers to save a selection of {}", l.len()));
    s.shoot("1-preset-name");
    r.check(!s.click(Action::Accept) && s.a.field.is_some(), "a preset needs a name");
    s.a.name_changed("  <>?.  ".into());
    s.press_keys(&[13]);
    r.check(s.a.dialog.is_some() && s.a.own.is_empty(), "signs a file can't have aren't a name");
    s.a.name_changed("Oyun: PC".into());
    s.shoot("1-preset-named");
    r.check(s.click(Action::Accept) && s.a.dialog.is_none(), "with a name it is saved");
    let on_home = s.a.page == "overview" && s.a.selected_count() == 0 && s.a.preset == PRESETS.len();
    r.check(on_home, "Home opens with the new preset picked and nothing left selected");
    let o = s.a.own.first().cloned().unwrap_or_default();
    r.check(o.name == "Oyun PC" && o.path.is_file() && o.wanted.on == l, format!("it has the whole selection: {o:?}"));
    s.shoot("1-preset-home");
    let listed: usize = s.a.preset_content().iter().map(|x| x.1.len()).sum();
    r.check(listed == l.len(), format!("the panel lists all {listed}: {:?}", s.a.preset_content()));

    r.check(s.click(Action::ReviewPreset) && s.a.dialog.is_some() && selected(s) == l, "Apply opens the review for it");
    s.shoot("1-preset-review");
    s.a.perform(Action::Cancel);
    r.check(s.a.selected_count() == 0, "cancelling clears the selection");
    r.check(s.click(Action::SelectPreset) && selected(s) == l && s.a.dialog.is_none(), "it can be changed one by one");
    let only = s.rows().iter().all(|y| s.a.item(*y).unwrap().selected);
    r.check(only && !s.rows().is_empty(), "the list shows only what is selected");

    let more = s.a.items.iter().position(|k| k.kind == "setting" && k.selectable && !k.selected && k.group.is_empty());
    s.a.select(more.unwrap(), true);
    let l = selected(s);
    s.click(Action::SavePreset);
    s.a.name_changed("oyun pc".into());
    s.press_keys(&[13]);
    r.check(dialog_text(s).starts_with("Replace oyun pc?"), format!("a taken name asks first: {}", dialog_text(s)));
    s.click(Action::Accept);
    r.check(s.a.own.len() == 1 && s.a.own[0].wanted.on == l, "replacing keeps one with the new content");

    r.check(s.click(Action::ExportPreset), "it can be saved to a file");
    let saved = asked_to_save(s);
    let whole = saved.as_ref().is_some_and(|(name, w)| equal_name(name) && w.on == l);
    r.check(whole, format!("under its name: {:?}", saved.map(|x| x.0)));
    s.a.set_focus(Action::Preset(PRESETS.len()));
    s.draw();
    s.press_keys(&[40]);
    let last = s.a.preset;
    s.press_keys(&[38]);
    r.check(last == PRESETS.len() && s.a.preset == PRESETS.len() - 1, "the arrow keys reach it");
    s.press_keys(&[40]);
    s.click(Action::DeletePreset);
    s.shoot("1-preset-delete");
    s.click(Action::Cancel);
    r.check(s.a.own.len() == 1 && s.a.own[0].path.is_file(), "deleting asks first");
    let path = s.a.own[0].path.clone();
    s.click(Action::DeletePreset);
    s.click(Action::Accept);
    r.check(s.a.own.is_empty() && !path.exists() && s.a.preset == 0, "then the preset is gone");
    s.size(900.0, HEIGHT, 1.0);
    choose(s);
    s.go("apps");
    s.shoot("1-preset-narrow");
    s.a.perform(Action::Unselect);
    s.size(WIDTH, HEIGHT, 1.0);
}

fn equal_name(name: &str) -> bool {
    crate::common::equal(name, "Oyun PC")
}

fn protection(r: &mut Report, s: &mut Stage) {
    let recommended =
        |k: &Item| k.kind == "setting" && k.recommended() && k.presets.contains('x') && k.group.is_empty();
    let id = s.a.items.iter().find(|k| recommended(k)).unwrap().id.clone();
    let i = place_of(s, &id);
    let (page, y) = (s.a.items[i].page.clone(), Spot::Original(i));
    s.a.select(i, true);
    s.go(&page);
    s.a.set_focus(Action::Card(y));
    s.a.select(i, true);
    r.check(s.click(Action::Protect), "the details panel has a Protect switch");
    let k = &s.a.items[i];
    r.check(
        !k.selected && !k.selectable && k.label().0 == "Protected",
        format!("{id} is protected and no longer selected"),
    );
    r.check(Prefs::read().protected.iter().any(|p| p.0 == id), "it is still protected the next time");
    s.shoot("2-protected");
    s.a.perform(Action::Batch);
    r.check(!s.a.items[i].selected && s.a.selected_count() > 0, "Select recommended passes over it");
    s.a.perform(Action::Preset(4));
    s.a.perform(Action::ReviewPreset);
    r.check(s.a.selected_count() > 20 && !selected(s).contains(&id), "so do the presets");
    s.a.perform(Action::Cancel);
    s.a.open_setup(Ok(Wanted { on: [id.clone()].into(), ..Default::default() }));
    r.check(!selected(s).contains(&id) && dialog_text(s).starts_with("Nothing to do"), "and an opened file");
    s.a.perform(Action::Cancel);
    let mut result = ScanResult::run_scan().unwrap();
    result.reverted = vec![record(&id, "setting")];
    s.a.handle_message(Message::Scanned(Ok(result)));
    s.go("overview");
    let quiet = !shows(s, Action::ReapplyReverted);
    r.check(quiet && !s.a.items[place_of(s, &id)].selectable, "a new scan keeps it and doesn't warn about it");
    s.a.perform(Action::Lang(1));
    r.check(!s.a.items[place_of(s, &id)].selectable, "so does another language");
    s.a.perform(Action::Lang(0));

    let l: Vec<usize> = (0..s.a.items.len()).filter(|i| s.a.items[*i].kind == "app").take(1).collect();
    if let Some(i) = l.first() {
        s.go("apps");
        s.a.set_focus(Action::Card(Spot::Original(*i)));
        s.click(Action::Protect);
        let y = Spot::Original(*i);
        s.a.set_focus(Action::Card(y));
        s.shoot("2-protected-app");
        r.check(!shows(s, Action::DetailButton), "a protected app has no Uninstall button");
    }
    s.go(&page);
    let i = place_of(s, &id);
    let y = Spot::Original(i);
    s.a.set_focus(Action::Card(y));
    r.check(s.click(Action::SelectCard(y)) && dialog_text(s).contains("is protected"), "its shield says why");
    s.shoot("2-protected-why");
    r.check(s.click(Action::Accept) && s.a.items[i].selectable, "and can end the protection");

    let kept = s.folder.join("Kept by me").to_string_lossy().into_owned();
    std::fs::create_dir_all(&kept).unwrap();
    s.go("options");
    s.a.requests.clear();
    s.a.perform(Action::ProtectFolder);
    r.check(s.a.requests.iter().any(|q| matches!(q, Request::PickFolder)), "a folder is picked in a window");
    s.a.requests.clear();
    s.a.protect_folder(kept.clone());
    s.a.protect_folder(kept.to_uppercase());
    let rows = s.a.protected_rows();
    r.check(rows.len() == l.len() + 1 && rows.last().unwrap().1 == kept, format!("the list: {rows:?}"));
    r.check(guard::holds(&Path::new(&kept).join("x")) && Prefs::read().folders == [kept.clone()], "the folder is kept");
    r.check(s.a.plan(&[], false)["keep"][0] == kept, "the helper is told about it");
    s.a.scroll_overview.go(f32::MAX);
    s.shoot("2-protection-list");
    for _ in 0..rows.len() {
        s.a.set_focus(Action::Unprotect(0));
        s.click(Action::Unprotect(0));
    }
    let left = Prefs::read();
    let empty = left.protected.is_empty() && left.folders.is_empty() && !guard::holds(Path::new(&kept));
    r.check(empty && s.a.protected_rows().is_empty(), "the list can be emptied there");
    r.check(s.a.items.iter().all(|k| k.kept.is_none()), "nothing stays locked");
}

fn whole_pc(r: &mut Report, s: &mut Stage) {
    let mut result = ScanResult::run_scan().unwrap();
    let feature = result.catalog.features.iter().find(|f| !f.on.is_empty()).unwrap().clone();
    let previous =
        feature.on.iter().map(|i| crate::engine::Previous { raw: i.raw.clone(), value: None, fresh: vec![] }).collect();
    result.journal.records.push(record(REMOVED, "app"));
    result.journal.records.push(record("edge", "program"));
    result.journal.records.push(Record { previous, ..record(&feature.id, "feature") });
    let edge = result.installed.iter().any(|p| p.id == "edge");
    s.a.handle_message(Message::Scanned(Ok(result)));
    s.a.perform(Action::Unselect);
    s.go("overview");
    s.a.requests.clear();
    r.check(s.click(Action::SaveSelection), "Home has a button to save this PC");
    let Some((name, w)) = asked_to_save(s) else { return r.check(false, "nothing was saved") };
    let of = |f: &dyn Fn(&Item) -> bool| s.a.items.iter().filter(|k| f(k)).map(|k| k.id.clone()).collect::<Vec<_>>();
    let applied = of(&|k| k.kind == "setting" && k.applied && !k.is_default());
    let here = of(&|k| k.kind == "install" && k.applied && k.store.is_some());
    let off = of(&|k| k.kind == "startup" && k.applied);
    let all = |l: &[String]| l.iter().all(|id| w.on.contains(id));
    r.check(all(&applied) && !applied.is_empty(), format!("{name}: all {} applied settings are in it", applied.len()));
    r.check(all(&here), format!("{} installed apps from the list too", here.len()));
    r.check(all(&off), format!("{} startup programs that are off too", off.len()));
    r.check(w.on.contains(REMOVED) && w.on.contains("edge") != edge, "removed apps are in it unless they came back");
    r.check(w.names(&feature.id), format!("a changed Windows feature is in it: {}", feature.id));
    let never = of(&|k| k.is_default() || k.kind == "cleanup" || matches!(k.kind, "app" | "program"));
    r.check(!never.iter().any(|id| w.names(id)), "defaults, cleanup and apps that are here aren't");
    s.a.saved(&w);
    s.shoot("3-saved");
    r.check(dialog_text(s).contains("settings"), format!("it says what was saved: {}", dialog_text(s)));
    s.a.perform(Action::Cancel);

    let group = s.a.items.iter().find(|k| k.kind == "setting" && k.applied && !k.is_default() && !k.group.is_empty());
    if let Some((id, group)) = group.map(|k| (k.id.clone(), k.group.clone()))
        && let Some(i) = s.a.items.iter().position(|k| k.group == group && k.selectable)
    {
        s.a.select(i, true);
        let other = s.a.items[i].id.clone();
        s.a.perform(Action::SaveSelection);
        let one = asked_to_save(s).is_some_and(|(_, w)| w.on.contains(&other) && !w.names(&id));
        r.check(one, format!("of {group} only the selected value is saved: {other}, not {id}"));
        s.a.perform(Action::Unselect);
    }

    let before: Vec<(bool, bool, bool)> = s.a.items.iter().map(|k| (k.applied, k.selectable, k.turnable)).collect();
    for k in s.a.items.iter_mut().filter(|k| k.applied && k.kind != "feature") {
        (k.applied, k.selectable, k.turnable) = (false, k.kind != "install" || k.store.is_some(), false);
    }
    s.a.open_setup(Wanted::parse(&w.text()));
    s.wait_for(WAIT, |a| a.opening.is_none());
    s.shoot("3-opened");
    let chosen = selected(s);
    let back = applied.iter().chain(&here).chain(&off).filter(|id| !chosen.contains(*id)).collect::<Vec<_>>();
    r.check(back.is_empty(), format!("on a fresh PC all of it is selected, {} in all, missing {back:?}", chosen.len()));
    r.check(
        s.a.dialog.as_ref().is_some_and(|p| p.accept.is_some()) && !s.a.busy(),
        "it is only reviewed, never applied",
    );
    s.a.perform(Action::Cancel);
    r.check(selected(s) == chosen, "after Cancel the selection stays and can be changed");
    s.a.perform(Action::Unselect);
    for (k, b) in s.a.items.iter_mut().zip(before) {
        (k.applied, k.selectable, k.turnable) = b;
    }
}

fn opening(r: &mut Report, s: &mut Stage) {
    s.a.open_setup(Wanted::parse("no"));
    r.check(dialog_text(s).contains("This isn't a RustDebloat file."), format!("a foreign file: {}", dialog_text(s)));
    s.a.perform(Action::Cancel);
    s.a.open_setup(Ok(Wanted { on: set(&["no-such-setting"]), ..Default::default() }));
    r.check(dialog_text(s).starts_with("Nothing to do"), "a file with nothing for this PC says so");
    s.a.perform(Action::Cancel);

    crate::features::forget();
    let mut fresh = scanned(&s.folder.clone());
    let l: Vec<String> =
        fresh.a.items.iter().filter(|k| k.kind == "feature" && k.measuring).map(|k| k.id.clone()).collect();
    let Some(id) = l.first() else { return r.write("  Windows features are read already, skipped") };
    let w = Wanted { on: set(&[id]), off: l.iter().skip(1).cloned().collect() };
    fresh.a.open_setup(Ok(w.clone()));
    r.check(fresh.a.opening.is_some() && fresh.a.selected_count() == 0, "features are read first");
    fresh.shoot("3-reading");
    r.check(fresh.click(Action::Cancel) && fresh.a.opening.is_none(), "waiting for them can be cancelled");
    fresh.a.open_setup(Ok(w));
    fresh.wait_for(WAIT, |a| a.opening.is_none());
    let right = fresh.a.items.iter().filter(|k| l.contains(&k.id)).all(|k| {
        let wanted = if k.id == *id { !k.applied } else { k.applied };
        k.selected == (wanted && k.selectable)
    });
    r.check(
        right && fresh.a.dialog.is_some(),
        format!("then the ones that differ are selected: {:?}", selected(&fresh)),
    );
    fresh.shoot("3-features");
}

fn apart(s: &mut Stage, l: &[Action]) -> bool {
    s.draw();
    let place = |e: &Action| s.a.frame.regions.iter().find(|b| b.e == *e).map(|b| b.k);
    let mut found: Vec<_> = l.iter().filter_map(place).collect();
    found.sort_by(|a, b| a.x.total_cmp(&b.x));
    found.len() == l.len()
        && found.windows(2).all(|w| w[0].right() + 4.0 <= w[1].x)
        && found[l.len() - 1].right() < s.width
}

fn in_every_language(r: &mut Report, s: &mut Stage) {
    choose(s);
    s.a.perform(Action::SavePreset);
    s.a.name_changed("Oyun PC".into());
    s.a.perform(Action::Accept);
    let id = s.a.items.iter().find(|k| k.kind == "setting" && k.selectable).unwrap().id.clone();
    let kept = s.folder.join("Kept by me").to_string_lossy().into_owned();
    s.a.protect_folder(kept);
    for (n, d) in lang::LANGS.iter().enumerate() {
        s.a.perform(Action::Lang(n));
        lang::MISSING.lock().unwrap().clear();
        for (width, extra) in [(WIDTH, ""), (876.0, "-narrow")] {
            s.size(width, HEIGHT, 1.0);
            s.a.perform(Action::Unselect);
            s.go("overview");
            s.a.perform(Action::Preset(PRESETS.len()));
            let l = [Action::ReviewPreset, Action::SelectPreset, Action::ExportPreset, Action::DeletePreset];
            r.check(apart(s, &l), format!("{}{extra}: the buttons of an own preset fit", d.0));
            s.shoot(&format!("d-{}{extra}-home", d.0));
            choose(s);
            s.go("apps");
            let l = [Action::SavePreset, Action::Unselect, Action::Review];
            r.check(apart(s, &l), format!("{}{extra}: the buttons at the bottom fit", d.0));
            s.shoot(&format!("d-{}{extra}-footer", d.0));
            s.a.perform(Action::Unselect);
            if let Some(i) = s.a.items.iter().position(|k| k.kind == "app" && k.selectable) {
                s.a.select(i, true);
                s.a.perform(Action::Review);
                r.check(
                    apart(s, &[Action::OnlyMe(false), Action::OnlyMe(true)]),
                    format!("{}{extra}: who it is for", d.0),
                );
                s.shoot(&format!("d-{}{extra}-only-me", d.0));
                s.a.perform(Action::Cancel);
            }
            s.go("options");
            s.a.scroll_overview.go(f32::MAX);
            s.shoot(&format!("d-{}{extra}-options", d.0));
        }
        s.size(WIDTH, HEIGHT, 1.0);
        s.a.perform(Action::Unselect);
        choose(s);
        s.a.perform(Action::SavePreset);
        s.shoot(&format!("d-{}-name", d.0));
        s.a.name_changed("Oyun PC".into());
        s.a.perform(Action::Accept);
        s.shoot(&format!("d-{}-replace", d.0));
        s.a.perform(Action::Cancel);
        s.a.perform(Action::Unselect);
        let i = place_of(s, &id);
        let page = s.a.items[i].page.clone();
        s.go(&page);
        s.a.set_focus(Action::Card(Spot::Original(i)));
        s.draw();
        let room = s.a.frame.regions.iter().find(|b| b.e == Action::Protect).map_or(0.0, |b| b.k.w - 98.0);
        let texts = ["On your protection list", "Never selected, removed or changed"].map(lang::text);
        let cut: Vec<&String> = texts.iter().filter(|m| s.a.frame.c.width(m, crate::screens::MEDIUM) > room).collect();
        r.check(cut.is_empty(), format!("{}: the Protect switch isn't cut off {cut:?}", d.0));
        s.click(Action::Protect);
        s.shoot(&format!("d-{}-protected", d.0));
        s.a.set_focus(Action::Card(Spot::Original(i)));
        s.click(Action::Protect);
        s.a.saved(&Wanted { on: set(&[&id]), ..Default::default() });
        s.shoot(&format!("d-{}-saved", d.0));
        s.a.perform(Action::Cancel);
        let l = lang::MISSING.lock().unwrap().iter().take(12).cloned().collect::<Vec<_>>();
        r.check(n == 0 || l.is_empty(), format!("nothing untranslated in {}: {l:?}", d.0));
    }
    s.a.perform(Action::Lang(0));
    theme::select(theme::THEMES.iter().position(|t| !t.dark).unwrap());
    s.go("overview");
    s.a.perform(Action::Preset(PRESETS.len()));
    s.shoot("5-light-home");
    choose(s);
    s.a.perform(Action::SavePreset);
    s.shoot("5-light-name");
    s.a.perform(Action::Cancel);
    s.go("options");
    s.a.scroll_overview.go(f32::MAX);
    s.shoot("5-light-options");
    theme::select(0);
}

fn only_me(r: &mut Report, s: &mut Stage) {
    s.a.perform(Action::Unselect);
    let Some(i) = s.a.items.iter().position(|k| k.kind == "app" && k.selectable) else {
        return r.write("  no Store app, skipped");
    };
    let scope = |s: &Stage| s.a.dialog.as_ref().and_then(|p| p.only_me);
    s.a.select(i, true);
    s.a.perform(Action::Review);
    r.check(scope(s) == Some(false) && s.a.plan(&[i], false)["only_me"] == false, "apps go for everyone at first");
    s.shoot("4-everyone");
    r.check(s.click(Action::OnlyMe(true)) && scope(s) == Some(true), "Only me can be picked");
    s.shoot("4-only-me");
    r.check(s.a.plan(&[i], false)["only_me"] == true, "the helper is told");
    s.a.set_focus(Action::OnlyMe(true));
    s.press_keys(&[37]);
    r.check(scope(s) == Some(false), "the arrow keys change it");
    s.press_keys(&[39]);
    s.a.perform(Action::Cancel);
    s.a.perform(Action::Review);
    r.check(scope(s) == Some(true) && Prefs::read().only_me, "the choice is remembered");
    s.a.perform(Action::OnlyMe(false));
    s.a.perform(Action::Cancel);
    s.a.perform(Action::Unselect);
    let Some(i) = s.a.items.iter().position(|k| k.kind == "setting" && k.selectable) else { return };
    s.a.select(i, true);
    s.a.perform(Action::Review);
    r.check(scope(s).is_none(), "settings don't ask it");
    s.a.perform(Action::Cancel);
    s.a.perform(Action::Unselect);
}
