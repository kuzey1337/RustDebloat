use crate::common::*;
use crate::download::Flow;
use crate::games::{self, Config, Game};
use crate::hosts;
use crate::install::{self, Newer};
use crate::iso::{After, Source};
use crate::measure::Before;
use crate::prefs::Prefs;
use crate::reg::{Key, RegValue};
use crate::roster::{self, Listed};
use crate::selftest::Report;
use crate::selftest_pages::{dialog_text, scanned};
use crate::selftest_screens::*;
use crate::tools::*;
use crate::ui::*;
use crate::{icon, lang, menu, net, portable};
use std::path::Path;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(25);

fn type_in(s: &mut Stage, m: &str) {
    s.a.name_changed(m.into());
    s.draw();
}
fn note(s: &Stage) -> String {
    s.a.dialog.as_ref().map(|p| p.note.clone()).unwrap_or_default()
}
fn blocked(s: &Stage) -> bool {
    s.a.dialog.as_ref().is_some_and(|p| p.blocked)
}
fn rows(s: &Stage) -> Vec<String> {
    s.a.dialog.iter().flat_map(|p| &p.rows).map(|x| x.name.clone()).collect()
}
fn start(s: &mut Stage, id: &str) -> bool {
    s.a.perform(Action::Cancel);
    s.go(if id == "tool:menu" { "menu" } else { "tools" });
    let name = lang::translate(locate(id).unwrap().name);
    let Some(y) = s.row(name) else { return false };
    s.click(Action::CardButton(y)) && s.a.work().is_some()
}
fn settled(a: &Ui) -> bool {
    match a.dialog.as_ref().and_then(|p| p.tool.as_ref()).map(|t| &t.work) {
        Some(Work::Dns { left, .. } | Work::Ping { left, .. }) => *left == 0,
        Some(Work::Programs(l)) => l.is_some(),
        _ => true,
    }
}
fn overlapping(s: &mut Stage) -> bool {
    s.draw();
    let place = |e: Action| s.a.frame.regions.iter().find(|b| b.e == e).map(|b| b.k);
    let l: Vec<_> = [Action::Extra, Action::Cancel, Action::Accept].into_iter().filter_map(place).collect();
    l.windows(2).any(|w| w[0].right() > w[1].x)
}

pub fn extras(r: &mut Report, folder: &Path) {
    let first = Prefs::read();
    Prefs::default().write();
    *install::world::STAND_IN.lock().unwrap() = Some(folder.join("missing.exe").to_string_lossy().into_owned());
    crate::gaming::check(r);
    let copy = |from: &str, to: &str| {
        let y = folder.join(to);
        std::fs::create_dir_all(y.parent().unwrap()).unwrap();
        std::fs::copy(system32().join(from), &y).unwrap();
        y
    };
    let exe = copy("PING.EXE", "Trial Game\\play.exe");
    *games::STAND_IN.lock().unwrap() = vec![Game {
        id: "game:steam:1".into(),
        name: "Trial Game".into(),
        store: "Steam".into(),
        folder: folder.join("Trial Game"),
        exe: exe.to_string_lossy().into_owned(),
        ..Default::default()
    }];
    let own = copy("notepad.exe", "Own Game\\own.exe");
    copy("notepad.exe", "loose\\Loose.exe");
    copy("notepad.exe", "loose\\Editor\\editor.exe");
    std::fs::write(folder.join("loose\\Editor\\data.bin"), vec![0; 5000]).unwrap();
    *portable::STAND_IN.lock().unwrap() = vec![(folder.join("loose"), 2)];
    let mut s = scanned(folder);
    play(r, &mut s, &exe.to_string_lossy(), &own.to_string_lossy());
    held(r, &mut s);
    loose(r, &mut s, folder);
    for (n, l) in lang::LANGS.iter().enumerate().skip(1) {
        s.a.perform(Action::Lang(n));
        s.a.handle_message(Message::Updates(Ok(vec![Newer {
            id: "Trial.App".into(),
            name: "Trial App".into(),
            from: "1.0".into(),
            to: "2.0".into(),
        }])));
        r.check(tune(&mut s, "Trial Game"), format!("the game in {}", l.0));
        s.shoot(&format!("4-game-{}", l.0));
        s.a.perform(Action::Cancel);
        s.go("install");
        s.a.perform(Action::Filter(UPDATES));
        let y = s.row("Trial App").unwrap();
        s.a.set_focus(Action::Card(y));
        s.shoot(&format!("4-update-{}", l.0));
    }
    s.a.perform(Action::Lang(0));
    first.write();
}

fn ready(a: &Ui) -> bool {
    a.dialog.as_ref().is_some_and(|p| p.rows.len() > 2)
}
fn tune(s: &mut Stage, name: &str) -> bool {
    s.a.perform(Action::Cancel);
    s.go("games");
    let Some(y) = s.row(name) else { return false };
    s.click(Action::CardButton(y));
    s.wait_for(WAIT, ready);
    ready(&s.a)
}
fn turn(s: &mut Stage, name: &str) -> bool {
    let Some(n) = rows(s).iter().position(|m| m == name) else { return false };
    s.a.perform(Action::SelectDialogRow(n));
    s.draw();
    true
}
fn desc(s: &Stage, id: &str) -> String {
    s.a.items.iter().find(|k| k.id == id).map(|k| k.desc.clone()).unwrap_or_default()
}

fn play(r: &mut Report, s: &mut Stage, exe: &str, own: &str) {
    const FULL: &str = "Turn off full screen optimisations";
    let layers = "Software\\Microsoft\\Windows NT\\CurrentVersion\\AppCompatFlags\\Layers";
    let value = || Key::hkcu().look(layers).and_then(|k| k.s(exe));
    s.go("games");
    s.wait_for(WAIT, |a| a.games.is_some());
    s.wait_for(WAIT, |a| a.items.iter().all(|k| k.kind != "game" || !k.wait_images));
    s.shoot("1-games");
    r.check(s.rows().len() == 1 && desc(s, "game:steam:1") == "Steam", "the games on this PC have their own page");
    r.check(tune(s, "Trial Game") && blocked(s), format!("{:?}", rows(s)));
    s.shoot("1-game");
    r.check(turn(s, FULL) && !blocked(s), "a setting can be turned on for one game");
    s.shoot("1-game-changed");
    r.check(s.click(Action::Accept) && s.a.busy(), "Save applies it");
    s.wait_for(WAIT, |a| !a.busy());
    let on = value().is_some_and(|v| v.contains("DISABLEDXMAXIMIZEDWINDOWEDMODE"));
    r.check(
        on && desc(s, "game:steam:1") == "Steam, 1 setting on",
        format!("{} / {}", dialog_text(s), desc(s, "game:steam:1")),
    );
    s.a.perform(Action::Cancel);
    s.go("history");
    s.shoot("1-history");
    r.check(s.row(&format!("Trial Game: {FULL}")).is_some(), "History names the game");
    r.check(tune(s, "Trial Game") && turn(s, FULL) && s.click(Action::Accept), "turning it off undoes it");
    s.wait_for(WAIT, |a| !a.busy());
    r.check(value().is_none() && desc(s, "game:steam:1") == "Steam", format!("{} / {:?}", dialog_text(s), value()));

    Key::hkcu().make(layers).unwrap().write(exe, &RegValue::string(1, "~ DISABLEDXMAXIMIZEDWINDOWEDMODE")).unwrap();
    r.check(
        tune(s, "Trial Game") && turn(s, FULL) && blocked(s) && !note(s).is_empty(),
        format!("what others set stays: {}", note(s)),
    );
    let _ = Key::hkcu().make(layers).unwrap().delete_value(exe);

    r.check(tune(s, "Trial Game") && turn(s, "High performance power plan"), "the power plan can follow the game");
    let app = s.a.dialog.as_ref().and_then(|p| p.rows.iter().rposition(|x| x.checked.is_some() && x.who.0 >= 2000));
    if let Some(n) = app {
        s.a.perform(Action::SelectDialogRow(n));
    }
    s.shoot("1-game-paused");
    r.check(s.click(Action::Accept) && !s.a.busy(), "this part needs no permission");
    let config = Config::read("game:steam:1");
    r.check(
        config.fast && config.pause.len() == app.is_some() as usize,
        format!("{config:?} {}", desc(s, "game:steam:1")),
    );
    s.go("games");
    s.shoot("1-games-set");
    tune(s, "Trial Game");
    let n = rows(s).iter().position(|m| m == "Desktop shortcut").unwrap();
    r.check(s.click(Action::RowButton(n)), "a shortcut can be made");
    let link = crate::journal::folder_path().join("Trial Game (RustDebloat).lnk");
    let target = icon::shortcut_target(&link.to_string_lossy());
    let whole = |y: &str| std::fs::canonicalize(y).ok();
    let same = target.as_ref().is_ok_and(|t| whole(&t.to_string()) == whole(&exe_path()));
    r.check(same, format!("it starts RustDebloat {target:?}"));
    Config::default().write("game:steam:1");
    s.a.perform(Action::Cancel);

    s.go("games");
    r.check(s.click(Action::Batch), "a game can be added by hand");
    r.check(matches!(s.a.requests.last(), Some(Request::Pick(FileKind::Program))), "by picking its file");
    s.a.picked(FileKind::Program, "C:\\");
    r.check(dialog_text(s).starts_with("Couldn't add the game"), dialog_text(s));
    s.a.perform(Action::Cancel);
    s.a.picked(FileKind::Program, own);
    s.draw();
    let id = format!("game:own:{}", own.to_lowercase());
    r.check(s.rows().len() == 2 && desc(s, &id) == "Added by you" && Prefs::read().games == [own], desc(s, &id));
    let name = s.a.items.iter().find(|k| k.id == id).map(|k| k.name.clone()).unwrap_or_default();
    r.check(tune(s, &name), "it opens like the others");
    s.shoot("1-game-own");
    let last = rows(s).len() - 1;
    s.a.perform(Action::RowButton(last));
    r.check(s.rows().len() == 1 && Prefs::read().games.is_empty(), "and leaves the list again");
}

fn held(r: &mut Report, s: &mut Stage) {
    let one =
        |id: &str, name: &str, to: &str| Newer { id: id.into(), name: name.into(), from: "1.0".into(), to: to.into() };
    let first = vec![one("7zip.7zip", "7-Zip", "26.05"), one("Trial.App", "Trial App", "2.0")];
    s.go("install");
    s.a.handle_message(Message::Updates(Ok(first)));
    s.click(Action::Filter(UPDATES));
    let due = |s: &Stage| s.a.items.iter().filter(|k| k.kind == "update").map(|k| k.name.clone()).collect::<Vec<_>>();
    r.check(due(s).len() == 2 && s.rows().len() == 2, format!("{:?}", due(s)));
    let y = s.row("Trial App").unwrap();
    s.a.set_focus(Action::Card(y));
    s.click(Action::Card(y));
    s.a.perform(Action::Unselect);
    s.a.perform(Action::Filter(UPDATES));
    let y = s.row("Trial App").unwrap();
    s.a.set_focus(Action::Card(y));
    s.draw();
    s.shoot("2-update");
    r.check(s.click(Action::SkipVersion) && due(s) == ["7-Zip"], format!("one version can be skipped {:?}", due(s)));
    s.shoot("2-skipped");
    r.check(s.click(Action::Batch) && s.a.selected_count() == 1, "Select all passes it by");
    s.a.perform(Action::Unselect);
    s.go("overview");
    s.shoot("2-home");
    s.a.handle_message(Message::Updates(Ok(vec![one("Trial.App", "Trial App", "2.1")])));
    r.check(due(s) == ["Trial App"], "a newer version is offered again");
    s.go("install");
    s.a.perform(Action::Filter(UPDATES));
    let y = s.row("Trial App").unwrap();
    s.a.set_focus(Action::Card(y));
    r.check(s.click(Action::NeverUpdate) && due(s).is_empty(), "an app can be left out for good");
    s.a.handle_message(Message::Updates(Ok(vec![one("Trial.App", "Trial App", "3.0")])));
    s.a.perform(Action::Filter(UPDATES));
    s.shoot("2-never");
    r.check(due(s).is_empty() && s.rows().len() == 1 && Prefs::read().held.len() == 1, "whatever comes out");
    r.check(
        s.click(Action::NeverUpdate) && due(s) == ["Trial App"] && Prefs::read().held.is_empty(),
        "until it's turned off",
    );
    s.a.handle_message(Message::Updates(Ok(vec![])));
}

fn loose(r: &mut Report, s: &mut Stage, folder: &Path) {
    s.go("apps");
    let found = |a: &Ui| a.items.iter().filter(|k| k.kind == "portable").count();
    s.wait_for(WAIT, |a| found(a) > 0);
    r.check(found(&s.a) == 2, format!("{} portable programs", found(&s.a)));
    let n = s.a.filters.iter().position(|f| f.0 == "Portable").unwrap();
    r.check(s.click(Action::Filter(n)) && s.rows().len() == 2, "they have a filter");
    s.shoot("3-portable");
    for y in s.rows() {
        s.a.perform(Action::SelectCard(y));
    }
    s.a.perform(Action::Review);
    s.shoot("3-review");
    let text = dialog_text(s).replace('\u{200B}', "");
    r.check(text.contains("The whole folder goes") && text.contains("Only this file goes"), text);
    r.check(s.click(Action::Accept), "they can be removed");
    s.wait_for(WAIT, |a| !a.busy());
    s.shoot("3-removed");
    let gone = !folder.join("loose\\Editor").exists() && !folder.join("loose\\Loose.exe").exists();
    r.check(gone && found(&s.a) == 0 && dialog_text(s).starts_with("2 apps uninstalled"), dialog_text(s));
    s.a.perform(Action::Cancel);
}

pub fn kits(r: &mut Report, folder: &Path) {
    let first = Prefs::read();
    Prefs::default().write();
    let mut s = scanned(folder);
    s.go("tools");
    let there = KITS.iter().filter(|t| t.page == "tools").count();
    r.check(
        s.rows().len() == there && s.a.sections.len() == GROUPS.len(),
        format!("{there} tools have their own page"),
    );
    s.shoot("0-tools");
    connection(r, &mut s);
    hosts_file(r, &mut s);
    network(r, &mut s, folder);
    right_click(r, &mut s);
    programs(r, &mut s, folder);
    windows_iso(r, &mut s, folder);
    before_and_after(r, &mut s);
    in_every_language(r, &mut s);
    first.write();
}

fn connection(r: &mut Report, s: &mut Stage) {
    r.check(start(s, "tool:dns") && blocked(s), "the servers are measured at once, the one in use is chosen");
    s.shoot("1-dns-measuring");
    s.wait_for(WAIT, settled);
    s.shoot("1-dns");
    let Some(Work::Dns { l, now, .. }) = s.a.work() else { return r.check(false, "still open") };
    let ms: Vec<f32> = l.iter().filter_map(|x| x.read?.ms).collect();
    let (count, now) = (l.len(), now.clone());
    let other = l.iter().position(|x| x.addresses != now && !x.id.is_empty()).unwrap();
    let id = l[other].id;
    r.check(ms.is_sorted() && l.iter().all(|x| x.read.is_some()), format!("the fastest is on top {ms:?}"));
    r.check(s.click(Action::SelectDialogRow(other)) && !blocked(s), "another one can be picked");
    let change = s.a.dns_change(id, "", "");
    let ready = s.a.items.iter().any(|k| k.id == id);
    r.check(
        !ready || change.id == id && change.group == "dns" && !change.ops.is_empty(),
        "it is the setting of the list",
    );
    let own = s.a.dns_change("", "Mine", "9.9.9.11,149.112.112.11");
    r.check(
        own.id == net::OWN_DNS && own.group == "dns" && own.ops == ["dns|9.9.9.11,149.112.112.11"],
        format!("any other address works too {:?}", own.ops),
    );
    type_in(s, "abc");
    r.check(s.click(Action::Enter) && !note(s).is_empty(), format!("a wrong address is refused: {}", note(s)));
    s.shoot("1-dns-refused");
    type_in(s, "9.9.9.11");
    r.check(note(s).is_empty() && s.click(Action::Enter) && !blocked(s), "a typed address is added and picked");
    s.wait_for(WAIT, settled);
    r.check(s.a.dialog.as_ref().is_some_and(|p| p.rows.len() == count + 1), "and measured");
    s.shoot("1-dns-own");
    let cleared = s.a.requests.iter().any(|q| matches!(q, Request::FillName(m) if m.is_empty()));
    r.check(cleared, "the field is empty again");

    r.check(start(s, "tool:ping"), "ping opens");
    s.shoot("2-ping-measuring");
    s.wait_for(WAIT, settled);
    type_in(s, "https://www.microsoft.com/windows");
    r.check(s.click(Action::Enter), "a site can be typed as a link");
    s.wait_for(WAIT, settled);
    let l = rows(s);
    r.check(l.contains(&"www.microsoft.com".to_string()), format!("{l:?}"));
    type_in(s, "no-such-place.invalid");
    s.a.perform(Action::Enter);
    s.wait_for(WAIT, settled);
    s.shoot("2-ping");
    r.check(dialog_text(s).contains("No such address"), dialog_text(s));
}

fn hosts_file(r: &mut Report, s: &mut Stage) {
    let path = hosts::path();
    std::fs::write(&path, "# Copyright\r\n127.0.0.1 localhost\r\n#10.0.0.7 printer\r\n").unwrap();
    r.check(start(s, "tool:hosts") && rows(s) == ["printer", "localhost"] && blocked(s), format!("{:?}", rows(s)));
    type_in(s, "https://ads.example.com/x");
    r.check(s.click(Action::Enter) && rows(s)[0] == "ads.example.com" && !blocked(s), "a site is blocked by its link");
    type_in(s, "ads.example.com");
    r.check(s.click(Action::Enter) && !note(s).is_empty(), format!("only once: {}", note(s)));
    r.check(s.click(Action::SelectDialogRow(1)) && s.click(Action::RowButton(2)), "a line is turned on, one removed");
    s.shoot("3-hosts");
    r.check(s.click(Action::Accept) && s.a.busy(), "Save applies it");
    s.wait_for(WAIT, |a| !a.busy());
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    r.check(
        text.contains("0.0.0.0 ads.example.com") && text.contains("\n10.0.0.7 printer") && !text.contains("localhost"),
        format!("{} / {text:?}", dialog_text(s)),
    );
    s.a.perform(Action::Cancel);
    s.go("history");
    let y = s.rows().into_iter().find(|y| s.a.item(*y).is_some_and(|k| k.id == hosts::SETTING));
    s.shoot("3-history");
    let undone = y.is_some_and(|y| s.click(Action::CardButton(y)));
    s.wait_for(WAIT, |a| !a.busy());
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    r.check(
        undone && text.starts_with("# Copyright\r\n127.0.0.1 localhost"),
        format!("History brings it back {text:?}"),
    );
    s.a.perform(Action::Cancel);
}

fn network(r: &mut Report, s: &mut Stage, folder: &Path) {
    r.check(start(s, "tool:network") && !rows(s).is_empty(), format!("{:?}", dialog_text(s)));
    s.shoot("4-network");
    s.a.requests.clear();
    s.click(Action::Accept);
    let saved = s.a.requests.iter().find_map(|q| match q {
        Request::SaveText(_, text, _) => Some(text.clone()),
        _ => None,
    });
    let file = folder.join("network.json");
    std::fs::write(&file, saved.unwrap_or_default()).unwrap();
    r.check(s.click(Action::Extra), "a backup can be opened");
    s.a.picked(FileKind::Data, &folder.join("nothing.json").to_string_lossy());
    r.check(!note(s).is_empty(), format!("a missing file: {}", note(s)));
    s.a.picked(FileKind::Data, &file.to_string_lossy());
    s.shoot("4-restore");
    r.check(matches!(s.a.work(), Some(Work::Restore(b)) if !b.ops.is_empty()) && !blocked(s), dialog_text(s));
}

fn right_click(r: &mut Report, s: &mut Stage) {
    for e in menu::list() {
        let _ = menu::remove(&e.slug);
    }
    r.check(start(s, "tool:menu") && rows(s).is_empty(), dialog_text(s));
    s.a.picked(FileKind::Program, "C:\\Windows\\notes.txt");
    r.check(!note(s).is_empty(), format!("only programs: {}", note(s)));
    s.a.picked(FileKind::Program, &system32().join("notepad.exe").to_string_lossy());
    r.check(rows(s).len() == 3, "the places are asked");
    s.a.name_changed("Quick notes".into());
    s.click(Action::SelectDialogRow(1));
    s.shoot("5-menu-new");
    r.check(s.click(Action::Accept) && rows(s) == ["Quick notes"], format!("it is listed {:?}", rows(s)));
    s.shoot("5-menu");
    r.check(menu::list().first().is_some_and(|e| e.places == [0, 2]), "in the chosen places");
    r.check(s.click(Action::RowButton(0)) && menu::list().is_empty() && rows(s).is_empty(), "and removed again");
}

fn programs(r: &mut Report, s: &mut Stage, folder: &Path) {
    r.check(start(s, "tool:programs") && blocked(s), "the list is read first");
    s.wait_for(WAIT, settled);
    s.shoot("6-programs");
    r.check(!blocked(s), dialog_text(s));
    let one = |name: &str, id: &str| Listed {
        name: name.into(),
        id: id.into(),
        version: "1.2".into(),
        publisher: "Maker".into(),
    };
    let l = [one("Trial Alpha", "Trial.Alpha"), one("Trial Beta", "Trial.Beta"), one("Trial Gamma", "")];
    let file = folder.join("programs.json");
    std::fs::write(&file, roster::text(&l)).unwrap();
    s.a.picked(FileKind::Data, &file.to_string_lossy());
    s.shoot("6-missing");
    let footer = |s: &Stage| s.a.dialog.as_ref().map(|p| p.footer.clone()).unwrap_or_default();
    r.check(rows(s).len() == 5 && footer(s) == "2 selected", format!("{:?} {}", rows(s), footer(s)));
    r.check(s.click(Action::SelectDialogRow(1)) && footer(s) == "1 selected", "one can be left out");
    s.click(Action::SelectDialogRow(2));
    r.check(blocked(s) && !s.click(Action::Accept), "with none left there is nothing to install");
    std::fs::write(&file, roster::text(&[])).unwrap();
    s.a.perform(Action::Cancel);
    start(s, "tool:programs");
    s.wait_for(WAIT, settled);
    s.a.picked(FileKind::Data, &file.to_string_lossy());
    r.check(dialog_text(s).starts_with("Nothing is missing"), dialog_text(s));
}

fn windows_iso(r: &mut Report, s: &mut Stage, folder: &Path) {
    r.check(start(s, "tool:iso") && blocked(s), "an ISO has to be chosen");
    s.shoot("7-iso");
    let file = folder.join("wrong.iso");
    std::fs::write(&file, vec![0; 90_000]).unwrap();
    s.a.picked(FileKind::Iso, &file.to_string_lossy());
    s.wait_for(WAIT, |a| a.dialog.as_ref().is_some_and(|p| !p.note.is_empty()));
    r.check(blocked(s) && !note(s).is_empty(), format!("a wrong file: {}", note(s)));
    if let Some(Work::Iso(m)) = s.a.work() {
        let path = "D:\\Win11_25H2_English_x64.iso".into();
        m.source = Some(Source { path, label: "CCCOMA_X64".into(), size: 5_800_000_000, arm: false });
    }
    let row = |s: &Stage, m: &str| rows(s).iter().position(|x| x == m).unwrap();
    let (old, after) = (row(s, "Install on PCs Windows 11 doesn't support"), row(s, "Leave Windows as it is"));
    s.click(Action::SelectDialogRow(old));
    s.a.perform(Action::SelectDialogRow(after));
    r.check(
        matches!(s.a.work(), Some(Work::Iso(m)) if m.old_hardware && m.after == After::Nothing) && !blocked(s),
        "the choices are taken",
    );
    s.a.perform(Action::SelectDialogRow(after - 2));
    type_in(s, "Administrator");
    r.check(s.click(Action::Accept) && !note(s).is_empty(), format!("a taken name: {}", note(s)));
    type_in(s, "Test");
    s.shoot("7-iso-ready");
    s.a.requests.clear();
    s.click(Action::Accept);
    r.check(
        s.a.requests.iter().any(|q| matches!(q, Request::SaveIso(m) if m == "CCCOMA_X64-RustDebloat")),
        "it asks where to",
    );
    if let Some(Work::Iso(m)) = s.a.work() {
        let flow = Flow { done: 2_300_000_000, total: 5_800_000_000, speed: 410_000_000 };
        (m.target, m.building) = ("D:\\New.iso".into(), Some((Instant::now(), flow)));
    }
    s.a.news(u32::MAX, News::Here(vec![]));
    let no = s.a.dialog.as_ref().and_then(|p| p.tool.as_ref()).map(|t| t.no).unwrap();
    s.a.news(no, News::Written(2_300_000_000, 5_800_000_000));
    s.shoot("7-iso-building");
    r.check(s.a.leave() == Leave::Stay, "closing the window doesn't cut it off");
    r.check(s.click(Action::StopInstall), "it can be cancelled");
    s.a.news(no, News::Built("D:\\New.iso".into(), Err("x".into())));
    r.check(s.a.dialog.is_none(), "and then it's gone");
}

fn before_and_after(r: &mut Report, s: &mut Stage) {
    s.a.perform(Action::Cancel);
    let before = Before { when: "2026-12-30 16:00".into(), utc: "2026-12-30T13:00".into(), disk: 5 << 30 };
    s.a.prefs.before = before.text();
    let boots = serde_json::json!({ "boots": [["2026-12-30T08:00", 42000], ["2026-12-31T08:00", 31000]] });
    if let Some(l) = &mut s.a.last {
        l.journal.metrics = Some(boots);
    }
    s.go("overview");
    s.shoot("9-gains");
    let better = |s: &Stage| s.a.gains().map(|g| g.cells.iter().filter(|c| c.better).count());
    r.check(better(s) == Some(2), format!("Home shows what was gained {:?}", better(s)));
    let cases = [(1000, 1000), (999, 1000), (990, 1000), (989, 1000), (283, 285), (281, 285), (9, 0)];
    let counted: Vec<_> = cases.iter().map(|(now, was)| crate::gains::dropped(*now, *was)).collect();
    r.check(
        counted == [false, false, false, true, false, true, false],
        format!("a small change is no gain {counted:?}"),
    );
    r.check(s.click(Action::StartOver) && s.click(Action::Accept), "it can start over");
    r.check(better(s).is_none_or(|n| n == 0), format!("from now on {:?}", better(s)));
}

fn in_every_language(r: &mut Report, s: &mut Stage) {
    for (n, (short, ..)) in lang::LANGS.iter().enumerate() {
        s.a.perform(Action::Lang(n));
        s.go("tools");
        s.shoot(&format!("8-tools-{short}"));
        let mut crossed = vec![];
        for t in &KITS {
            if start(s, t.id) && overlapping(s) {
                crossed.push(t.id);
            }
            s.shoot(&format!("8-{}-{short}", t.id.trim_start_matches("tool:")));
        }
        r.check(crossed.is_empty(), format!("{short}: the buttons fit {crossed:?}"));
        s.a.perform(Action::Cancel);
    }
    s.a.perform(Action::Lang(0));
}
