use crate::choices::is_card;
use crate::common::exe_path;
use crate::download::{self, Trouble};
use crate::install::world::{SERVER, STAND_IN};
use crate::install::{End, checked_download, from_github};
use crate::journal::Record;
use crate::lang;
use crate::scan::ScanResult;
use crate::selftest::Report;
use crate::selftest_screens::*;
use crate::selftest_server::*;
use crate::ui::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

const WAIT: Duration = Duration::from_secs(20);
const GOOD: &str = "Mozilla.Firefox";
const BAD: &str = "VideoLAN.VLC";
const NEEDED: &str = "Test.Runtime.x64";
const UPDATED: [&str; 2] = ["7zip.7zip", "Test.Updated"];

fn ready_file(place: &Path, id: &str) -> PathBuf {
    place.join("temp").join(format!("{id}.1.0")).join(hash_of(id))
}

pub fn winget(a: &[String]) -> i32 {
    let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
    let id = a.get(2).map(String::as_str).unwrap_or_default();
    let place = PathBuf::from(exe_path()).parent().unwrap().to_path_buf();
    let is_here = |id: &str| place.join(format!("{id}.done")).exists();
    if a[0] == "list" {
        return if is_here(id) { 0 } else { 0x8A15_0014_u32 as i32 };
    }
    if a[0] == "upgrade" && a[1] != "--id" {
        println!("Name              Id              Version Available");
        println!("-------------------------------------------------");
        for (name, id) in [("7-Zip 26.06 (x64)", UPDATED[0]), ("Trial program", UPDATED[1])] {
            if !is_here(id) {
                println!("{name:<17} {id:<15} 26.06   26.07");
            }
        }
        println!("2 upgrades available.");
        return 0;
    }
    println!("Found {id} [{id}]");
    println!("Version: 1.0");
    if a[0] == "show" {
        let server = std::fs::read_to_string(place.join("server")).unwrap();
        let folder = if id == REFUSED { "refused" } else { "file" };
        println!("Installer:\n  Installer Url: {server}/{folder}/{id}\n  Installer SHA256: {}", hash_of(id));
        if id == BAD {
            println!("  Dependencies: \n    - Package Dependencies: \n        {NEEDED}");
        }
        return 0;
    }
    if ready_file(&place, id).exists() {
        println!("Existing installer file hash matches. Will use existing installer.");
    } else {
        println!("Downloading https://example.com/{id}.exe");
        println!("  \u{2588}\u{2588}\u{2592}\u{2592}  1.00 MB / 3.00 MB");
        pause(6000);
    }
    println!("Successfully verified installer hash");
    println!("Starting package install...");
    pause(if id == SLOW { 1500 } else { 400 });
    let first = place.join("first");
    if id == BAD && !first.exists() {
        std::fs::write(first, "").unwrap();
        println!("Installer failed with exit code: 1603");
        return 0x8A15_0006_u32 as i32;
    }
    std::fs::write(place.join(format!("{id}.done")), a.join(" ")).unwrap();
    0
}

fn select(s: &mut Stage, id: &str) -> Spot {
    let id = format!("store:{id}");
    let y = s.a.visible.iter().copied().find(|y| s.a.item(*y).is_some_and(|k| k.id == id)).expect("not on the page");
    s.a.set_focus(Action::Card(y));
    s.click(Action::Card(y));
    y
}

pub fn dialog_text(s: &Stage) -> String {
    let Some(p) = &s.a.dialog else { return String::new() };
    let rows: Vec<String> = p.rows.iter().map(|x| format!("{}: {}", x.name, x.sub)).collect();
    format!("{} / {} / {}", p.title, p.sub, rows.join(" ; "))
}

fn start(s: &mut Stage, ids: &[&str]) {
    s.go("install");
    for id in ids {
        select(s, id);
    }
    accept(s);
}

fn accept(s: &mut Stage) {
    s.a.perform(Action::Review);
    s.draw();
    assert!(s.click(Action::Accept), "did not start");
}

fn progress(a: &Ui) -> Option<Progress> {
    a.dialog.as_ref().and_then(|p| p.progress)
}
fn is_loading(a: &Ui) -> bool {
    progress(a).and_then(|g| g.ratio()).is_some_and(|o| o > 0.15)
}
fn is_installing(a: &Ui) -> bool {
    progress(a).is_some_and(|g| g.phase == Phase::Installing)
}
fn parts(folder: &Path) -> Vec<PathBuf> {
    let list = |p: &Path| std::fs::read_dir(p).into_iter().flatten().flatten().map(|f| f.path()).collect::<Vec<_>>();
    list(&folder.join("temp")).iter().flat_map(|d| list(d)).collect()
}

pub fn downloads(r: &mut Report, folder: &Path) {
    let server = Server::start();
    let base = &server.address;
    *STAND_IN.lock().unwrap() = Some(folder.join("winget.exe").to_string_lossy().into_owned());
    *SERVER.lock().unwrap() = Some(base.clone());
    let file = folder.join("got");
    let whole = |id: &str| std::fs::read(&file).is_ok_and(|b| b == payload(id));
    let mut flows = vec![];
    let sw = Instant::now();
    let result = download::to_file(&format!("{base}/file/x"), &file, &|| false, &mut |f| flows.push(f));
    r.check(result == Ok(true) && whole("x"), format!("a download arrives whole: {result:?} in {:?}", sw.elapsed()));
    r.check(
        flows.iter().any(|f| f.total == SIZE as u64 && f.done > 0 && f.done < f.total && f.speed > 100_000),
        format!("with its size and speed: {:?}", flows.get(flows.len() / 2)),
    );
    for (kind, name) in [("moved", "a moved address"), ("unknown", "an unknown size"), ("broken", "a broken link")] {
        let result = download::to_file(&format!("{base}/{kind}/{kind}"), &file, &|| false, &mut |_| {});
        r.check(result == Ok(true) && whole(kind), format!("{name} is no problem: {result:?}"));
    }
    let resumed = server.log.lock().unwrap().iter().any(|l| l.starts_with("/broken/") && !l.ends_with("from 0"));
    r.check(resumed, "a broken download goes on where it stopped");
    let result = download::to_file(&format!("{base}/missing/x"), &file, &|| false, &mut |_| {});
    r.check(result == Err(Trouble::Refused(404)) && !file.exists(), format!("a missing file is an error: {result:?}"));
    let sw = Instant::now();
    let result = download::to_file(&format!("{base}/dead/x"), &file, &|| false, &mut |_| {});
    let tries = server.count("/dead/");
    r.check(
        matches!(result, Err(Trouble::Network(_))) && tries >= 4 && !file.exists(),
        format!("a dead server is given up after {tries} tries, {:?}", sw.elapsed()),
    );
    let sw = Instant::now();
    let halt = || sw.elapsed() > Duration::from_millis(500);
    let result = download::to_file(&format!("{base}/file/{SLOW}"), &file, &halt, &mut |_| {});
    let took = sw.elapsed();
    std::thread::sleep(Duration::from_millis(300));
    r.check(
        result == Ok(false) && took < Duration::from_millis(1100) && !file.exists(),
        format!("cancelling is quick and leaves nothing: {took:?}"),
    );
    let wait = match download::to_memory(&format!("{base}/later/x"), 9) {
        Err(Trouble::Busy(until)) => until.duration_since(SystemTime::now()).map_or(0, |d| d.as_secs()),
        _ => 0,
    };
    r.check((100..=120).contains(&wait), format!("a server that wants a break is heard: {wait} s"));
    let mut quiet = |_: char, _: &str, _: &str| {};
    let link = format!("{base}/file/y");
    let result = checked_download(&link, &file, &hash_of("y"), ("", "y"), &mut quiet);
    r.check(result == Ok(true) && whole("y"), "the right checksum is accepted");
    std::fs::remove_file(&file).unwrap();
    let result = checked_download(&link, &file, &hash_of(WRONG), ("", "y"), &mut quiet);
    let clean = !std::fs::read_dir(folder).unwrap().flatten().any(|f| f.file_name().to_string_lossy().contains("got"));
    r.check(matches!(result, Err(Trouble::Other(_))) && clean, "the wrong checksum is refused and deleted");
    let store = crate::engine::Catalog::load().unwrap().store;
    let app = store.iter().find(|a| a.id == "HuhDept/WinRust").unwrap();
    let result = match from_github(app, &mut quiet) {
        Err(e) => e,
        Ok(End::Stopped) => "stopped".into(),
        Ok(End::Finished(..)) => "started".into(),
    };
    let left = std::fs::read_dir(folder.join("downloads")).unwrap().count();
    r.check(
        result.contains("isn't the one that was checked") && left == 0 && server.count("/releases/download/") == 1,
        format!("a changed file from GitHub is never started: {result}"),
    );
    *STAND_IN.lock().unwrap() = None;
    *SERVER.lock().unwrap() = None;
}

fn store(r: &mut Report, s: &mut Stage, folder: &Path) {
    let done = |a: &Ui| !a.busy() && a.dialog.is_some();
    s.go("install");
    s.wait_for(WAIT, |a| a.items.iter().all(|k| k.kind != "install" || !k.wait_images));
    s.shoot("1-install");
    r.check(s.a.sections.len() == crate::install::TAGS.len(), format!("{} groups", s.a.sections.len()));
    let shown = (0..s.a.filters.len()).filter(|i| s.a.frame.regions.iter().any(|b| b.e == Action::Filter(*i))).count();
    r.check(shown == s.a.filters.len() - 2, format!("{shown} filters are on screen, only the empty ones are hidden"));
    let on_pc = |k: &&Item| k.kind == "install" && k.applied;
    r.check(
        s.a.items.iter().filter(on_pc).all(|k| !k.selectable && k.status().0 == "Installed on this PC")
            && s.a.items.iter().filter(on_pc).count() > 5,
        "apps on this PC say so and can't be selected again",
    );
    let y = select(s, GOOD);
    r.check(
        s.a.selected_count() == 1 && s.a.item(y).unwrap().status().0 == "Will be installed",
        "a tile selects on click",
    );
    s.shoot("1-install-selected");
    s.press_keys(&[39]);
    let right = s.a.active.unwrap();
    s.press_keys(&[37]);
    r.check(right != y && s.a.active == Some(y), "left and right walk the tiles");
    s.press_keys(&[40, 38]);
    r.check(s.a.active == Some(y), "down and up come back to the same tile");
    s.press_keys(&[35]);
    r.check(s.a.active == s.a.visible.last().copied() && s.a.scroll_list.pos > 0.0, "End goes to the last tile");
    s.draw();
    let last = s.a.frame.regions.iter().find(|b| Some(b.e) == s.a.active.map(Action::Card)).map(|b| b.k.bottom());
    r.check(last.is_some_and(|b| b <= s.height), format!("and scrolls it into view {last:?}"));
    s.press_keys(&[36]);
    r.check(s.click(Action::Filter(2)) && s.a.sections.is_empty(), "the Browsers filter has no headings");
    let web: Vec<(&str, bool)> =
        s.a.base
            .iter()
            .map(|i| &s.a.items[*i])
            .filter(|k| k.tag == "web")
            .map(|k| (k.name.as_str(), k.applied))
            .collect();
    r.check(
        web.iter().any(|x| x.1) && web.iter().filter(|x| !x.1).count() > 10,
        format!("browsers here and in the list: {web:?}"),
    );
    s.shoot("1-browsers");
    let rust = s.a.filters.iter().position(|f| f.0 == "Written in Rust").unwrap();
    r.check(s.click(Action::Filter(rust)) && s.rows().len() > 15, format!("{} apps written in Rust", s.rows().len()));
    select(s, "HuhDept/WinRust");
    r.check(
        s.a.frame.regions.iter().any(|b| b.e == Action::Website)
            && !s.a.items.iter().find(|k| k.name == "WinRust").unwrap().breaks.is_empty(),
        "a project from GitHub links its page and warns",
    );
    s.shoot("1-rust");
    s.a.perform(Action::Review);
    s.shoot("1-review");
    let text = dialog_text(s);
    r.check(text.starts_with("Install 2 apps") && text.contains("licence"), format!("the review: {text}"));
    let l: Vec<usize> = (0..s.a.items.len()).filter(|i| s.a.items[*i].selected).collect();
    let plan = s.a.plan(&l, false).to_string();
    r.check(
        !plan.contains("Firefox") && !plan.contains("WinRust"),
        "apps to install never go to the administrator part",
    );
    r.check(s.a.dialog.as_ref().unwrap().restore_point.is_none(), "no restore point question for installs");
    s.a.perform(Action::Cancel);
    s.a.perform(Action::Unselect);

    s.a.search_changed("browsers".into());
    let web = s.rows().len();
    s.a.search_changed("brave".into());
    r.check(web > 20 && s.rows().len() >= 2, format!("Brave and {web} browsers can be searched"));
    s.shoot("1-search");
    s.a.search_changed(String::new());

    start(s, &[GOOD]);
    r.check(dialog_text(s).starts_with("WinGet isn't on this PC"), format!("without WinGet: {}", dialog_text(s)));
    s.shoot("2-no-winget");
    s.a.perform(Action::Cancel);
    s.a.perform(Action::Unselect);

    let exe = folder.join("winget.exe");
    std::fs::copy(exe_path(), &exe).unwrap();
    *STAND_IN.lock().unwrap() = Some(exe.to_string_lossy().into_owned());
    let server = Server::start();
    std::fs::write(folder.join("server"), &server.address).unwrap();
    s.go("install");
    select(s, GOOD);
    select(s, BAD);
    let queue = |s: &Stage| {
        let rows = s.a.dialog.iter().flat_map(|p| &p.rows);
        rows.map(|x| (x.name.clone(), x.waiting, x.mark)).collect::<Vec<_>>()
    };
    r.check(s.a.review_label() == "Install 2 apps", format!("the button says {}", s.a.review_label()));
    s.shoot("2-button");
    accept(s);
    r.check(s.a.dialog.as_ref().is_some_and(|p| p.can_cancel() && p.hideable), "an install can be cancelled or hidden");
    s.wait_for(WAIT, is_loading);
    s.shoot("2-downloading");
    let texts = progress(&s.a).map(|g| g.texts()).unwrap_or_default();
    r.check(texts.0.ends_with(" of 3 MB") && texts.1.contains("/s"), format!("size and speed: {texts:?}"));
    s.wait_for(WAIT, is_installing);
    s.shoot("2-installing");
    let rows = queue(s);
    r.check(rows.len() == 2 && rows.iter().all(|x| x.1), format!("both are in the queue: {rows:?}"));
    s.wait_for(WAIT, |a| a.dialog.as_ref().is_some_and(|p| p.rows.iter().any(|x| x.mark.is_some())));
    s.shoot("2-second");
    let rows = queue(s);
    r.check(rows.len() == 2 && rows[0].2 == Some(true) && rows[1].1, format!("the first is ticked off: {rows:?}"));
    s.wait_for(WAIT, done);
    s.shoot("2-failed");
    let text = dialog_text(s);
    r.check(text.contains("1603") && text.contains("Mozilla Firefox"), format!("the reason is shown: {text}"));
    let arg = std::fs::read_to_string(folder.join(format!("{GOOD}.done"))).unwrap_or_default();
    r.check(arg.contains("--exact --source winget --silent"), format!("called with: {arg}"));
    let counts = [GOOD, BAD, NEEDED].map(|id| server.count(id));
    r.check(counts == [1, 1, 1], format!("each file and what it needs came down once: {counts:?}"));
    r.check(
        !ready_file(folder, GOOD).exists() && ready_file(folder, BAD).exists(),
        "only the failed one keeps its file",
    );
    let button = s.a.dialog.as_ref().unwrap().accept.as_ref().map(|x| x.0);
    r.check(button == Some("Try again") && s.click(Action::Accept), "it offers to try again");
    s.wait_for(WAIT, done);
    s.shoot("2-retried");
    r.check(
        dialog_text(s).starts_with("1 app installed") && folder.join(format!("{BAD}.done")).exists(),
        format!("the second try: {}", dialog_text(s)),
    );
    r.check(server.count(BAD) == 1 && parts(folder).is_empty(), format!("without a new download {:?}", parts(folder)));
    s.a.perform(Action::Cancel);

    start(s, &[SLOW, GOOD]);
    s.wait_for(WAIT, is_loading);
    let sw = Instant::now();
    let pressed = s.click(Action::StopInstall);
    s.shoot("2-cancelling");
    s.wait_for(WAIT, |a| !a.busy());
    let took = sw.elapsed();
    r.check(
        pressed && took < Duration::from_millis(1500) && s.a.dialog.is_none() && s.a.selected_count() == 2,
        format!("Cancel ends it in {took:?} and keeps the selection"),
    );
    std::thread::sleep(Duration::from_millis(300));
    r.check(
        parts(folder).is_empty() && !folder.join(format!("{SLOW}.done")).exists(),
        format!("nothing is left and nothing was installed {:?}", parts(folder)),
    );

    accept(s);
    s.wait_for(WAIT, is_loading);
    s.press_keys(&[27]);
    r.check(s.a.busy() && !s.a.covered(), "Esc hides it and it goes on");
    s.go("startup");
    s.shoot("2-hidden");
    s.a.perform(Action::Review);
    r.check(s.a.covered() && s.a.busy(), "applying something else shows the running one");
    r.check(s.click(Action::Hide) && !s.a.covered(), "the button hides it too");
    r.check(s.click(Action::ShowProgress) && s.a.covered(), "the small card opens it again");
    s.wait_for(WAIT, is_installing);
    let pressed = s.click(Action::StopInstall);
    s.shoot("2-stopping");
    s.wait_for(WAIT, done);
    let text = dialog_text(s);
    r.check(pressed && text.contains("You stopped it"), format!("stopping leaves the rest: {text}"));
    s.shoot("2-stopped");
    s.a.perform(Action::Cancel);
    r.check(s.a.selected_count() == 1, "the one that wasn't installed stays selected");
    accept(s);
    s.press_keys(&[27]);
    s.wait_for(WAIT, |a| !a.busy());
    r.check(s.a.covered() && dialog_text(s).starts_with("1 app installed"), "the result opens by itself");
    s.a.perform(Action::Cancel);

    start(s, &[WRONG]);
    s.wait_for(WAIT, done);
    let text = dialog_text(s);
    r.check(text.contains("isn't the one that was checked"), format!("a changed file is refused: {text}"));
    s.shoot("2-changed");
    s.a.perform(Action::Cancel);
    s.a.perform(Action::Unselect);

    start(s, &[REFUSED]);
    s.wait_for(WAIT, |_| server.count(REFUSED) == 1);
    s.wait_for(Duration::from_millis(1200), |_| false);
    let phase = progress(&s.a).map(|g| g.phase);
    let sw = Instant::now();
    let pressed = s.click(Action::StopInstall);
    s.wait_for(WAIT, |a| !a.busy());
    r.check(
        pressed
            && phase == Some(Phase::Preparing)
            && sw.elapsed() < Duration::from_millis(1500)
            && s.a.dialog.is_none(),
        format!("WinGet's own download can be cancelled as well: {phase:?}, {:?}", sw.elapsed()),
    );
    s.a.perform(Action::Unselect);

    s.go("install");
    select(s, SLOW);
    select(s, SLOW);
    let y = select(s, GOOD);
    s.a.perform(Action::Unselect);
    s.a.set_focus(Action::Card(y));
    s.shoot("2-one");
    r.check(s.click(Action::DetailButton), "the panel has an Install button");
    let text = dialog_text(s);
    r.check(text.starts_with("Install Mozilla Firefox"), format!("for that app alone: {text}"));
    s.a.perform(Action::Cancel);
    r.check(s.a.selected_count() == 0, "cancelling selects nothing");
    select(s, SLOW);
    s.a.set_focus(Action::Card(y));
    s.draw();
    r.check(!s.click(Action::DetailButton), "with a selection only the button at the bottom is left");
    s.a.perform(Action::Unselect);
}

fn nvidia(r: &mut Report, s: &mut Stage) {
    s.go("overview");
    let Some(l) = s.a.boost("nvidia") else { return r.write("  no NVIDIA driver, skipped") };
    let ids: Vec<&str> = l.iter().map(|i| s.a.items[*i].id.as_str()).collect();
    r.check(!ids.contains(&"nv-vsync-on") && !ids.contains(&"nv-frame-cap"), format!("NVIDIA will get: {ids:?}"));
    let plan = s.a.plan(&l, false);
    let text = plan["settings"].to_string();
    r.check(
        l.is_empty() || plan["settings"].as_array().is_some_and(|a| a.len() == l.len()) && text.contains("nvidia|"),
        "all of them are in the plan",
    );
    s.shoot("4-nvidia-home");
    r.check(s.click(Action::Shortcut(s.page_no("nvidia"))) && s.a.page == "nvidia", "the row on Home opens its page");
    s.shoot("4-nvidia-page");
    let modes = |s: &Stage| (0..3).all(|m| s.a.frame.regions.iter().any(|b| b.e == Action::Mode(m)));
    r.check(modes(s), "the automatic modes are on the page");
    for (m, name) in ["performance", "picture", "default"].into_iter().enumerate() {
        r.check(s.click(Action::Mode(m)) && s.a.mode() == Some(m), format!("{name} is picked with one click"));
        s.shoot(&format!("4-nvidia-{name}"));
        let l: Vec<usize> = (0..s.a.items.len()).filter(|i| s.a.items[*i].selected).collect();
        let groups: std::collections::HashSet<&str> = l.iter().map(|i| s.a.items[*i].group.as_str()).collect();
        let fresh = l.iter().all(|i| !s.a.items[*i].applied);
        r.check(fresh && groups.len() == l.len(), format!("{} rows change, one value each", l.len()));
    }
    s.click(Action::Mode(1));
    let other = |s: &Stage, b: &Section| {
        let free = |i: &usize| !s.a.items[*i].selected && s.a.items[*i].selectable;
        b.l.iter().any(|i| s.a.items[*i].selected).then(|| b.l.iter().copied().find(free))?
    };
    if let Some(own) = s.a.sections.iter().find_map(|b| other(s, b)) {
        s.click(Action::Choose(own));
        let name = &s.a.items[own].name;
        r.check(s.a.items[own].selected && s.a.mode().is_none(), format!("a row can still be changed by hand: {name}"));
        s.shoot("4-nvidia-by-hand");
    }
    s.a.perform(Action::Unselect);
    menu(r, s);
    let before: Vec<bool> = s.a.items.iter().map(|k| k.applied).collect();
    for i in &l {
        let group = s.a.items[*i].group.clone();
        s.a.items.iter_mut().filter(|k| k.group == group).for_each(|k| k.applied = false);
        s.a.items[*i].applied = true;
    }
    s.go("nvidia");
    s.shoot("4-nvidia-done");
    let done = s.a.boost("nvidia").is_some_and(|l| l.is_empty()) && s.a.mode() == Some(0);
    r.check(done && modes(s), "once done the mode is marked and the others stay in reach");
    for (k, applied) in s.a.items.iter_mut().zip(before) {
        k.applied = applied;
    }
    s.go("overview");
}

fn menu(r: &mut Report, s: &mut Stage) {
    let names: Vec<String> = s.a.sections.iter().map(|b| b.name.clone()).collect();
    r.check(names.len() == 9 && s.a.page == "nvidia", format!("the NVIDIA page has its own menu: {names:?}"));
    let shown = |s: &Stage| s.a.sections.iter().all(|b| b.l.iter().filter(|i| s.a.items[**i].applied).count() <= 1);
    r.check(shown(s), "every setting shows at most one current value");
    let free = |s: &Stage, n: usize| -> Vec<usize> {
        s.a.sections[n].l.iter().copied().filter(|i| s.a.items[*i].selectable).collect()
    };
    let n = (0..names.len()).max_by_key(|n| free(s, *n).len()).unwrap();
    let l = free(s, n);
    s.a.set_focus(Action::Card(Spot::Section(n)));
    r.check(s.click(Action::Choose(l[0])) && s.a.items[l[0]].selected, "a value is picked with one click");
    r.check(s.click(Action::Choose(l[1])) && s.a.selected_count() == 1, "another value takes its place");
    r.check(s.a.review_label() == "Apply 1 setting", format!("the button says {}", s.a.review_label()));
    s.shoot("4-nvidia-picked");
    let chosen: Vec<usize> = (0..s.a.items.len()).filter(|i| s.a.items[*i].selected).collect();
    let ops = s.a.plan(&chosen, false)["settings"][0]["ops"].to_string();
    r.check(chosen == [l[1]] && ops.contains("nvidia|"), format!("the plan has only that value: {ops}"));
    r.check(s.click(Action::Choose(l[1])) && s.a.selected_count() == 0, "a second click takes it back");
    s.a.set_focus(Action::Card(Spot::Section(n)));
    s.draw();
    let now = s.a.sections[n].l.iter().position(|i| s.a.items[*i].applied).unwrap_or(0);
    s.press_keys(&[if now == 0 { 39 } else { 37 }]);
    r.check(s.a.selected_count() == 1, "the arrow keys pick the value beside it");
    s.press_keys(&[40, 38]);
    r.check(s.a.active == Some(Spot::Section(n)) || n == names.len() - 1, "up and down walk the settings");
    s.a.perform(Action::Unselect);
}

fn motion(r: &mut Report, s: &mut Stage) {
    let still = |s: &mut Stage, r: &mut Report, name: &str| {
        s.a.draw(s.width, s.height);
        r.check(!s.a.frame.moving(), format!("without animations {name} is there at once"));
    };
    for id in ["overview", "settings", "install"] {
        s.a.open(id);
        still(s, r, id);
    }
    s.go("options");
    s.shoot("5-options");
    s.a.set_focus(Action::Animations(true));
    s.shoot("5-options-end");
    r.check(
        s.click(Action::Animations(true)) && s.a.smooth && s.a.prefs.animations == Some(true),
        "they can be turned on",
    );
    r.check(crate::prefs::Prefs::read().animations == Some(true), "and it is kept");
    let mut play = |s: &mut Stage, name: &str| {
        let sw = Instant::now();
        let mut n = 0;
        s.a.draw(s.width, s.height);
        while s.a.step(0.016) && n < 200 {
            s.a.draw(s.width, s.height);
            if n == 4 {
                let place = s.folder.join(format!("5-{name}-half.png"));
                crate::render::write_png(&s.image, &place).unwrap();
            }
            n += 1;
        }
        s.a.draw(s.width, s.height);
        let ms = sw.elapsed().as_secs_f32() * 1000.0 / n.max(1) as f32;
        r.check((5..60).contains(&n), format!("{name} moves for {n} frames, {ms:.1} ms each, and stops"));
    };
    s.a.open("settings");
    play(s, "page");
    let section = (0..s.a.sections.len()).max_by_key(|i| s.a.sections[*i].l.len().min(9)).unwrap();
    s.a.perform(Action::Card(Spot::Section(section)));
    play(s, "group");
    s.a.perform(Action::Card(Spot::Section(section)));
    play(s, "group-closing");
    s.a.perform(Action::Card(Spot::Section(section)));
    play(s, "group-again");
    let y = s.rows().into_iter().find(|y| s.a.item(*y).unwrap().selectable).unwrap();
    s.a.perform(Action::SelectCard(y));
    play(s, "selection");
    s.a.perform(Action::Review);
    play(s, "dialog");
    let place = s.folder.join("5-moved.png");
    crate::render::write_png(&s.image, &place).unwrap();
    s.a.animate(false);
    s.shoot("5-still");
    let same = std::fs::read(place).unwrap() == std::fs::read(s.folder.join("5-still.png")).unwrap();
    r.check(same, "it ends exactly where it would be without animations");
    s.a.perform(Action::Cancel);
    s.a.perform(Action::Unselect);
}

fn features(r: &mut Report, s: &mut Stage) {
    s.go("features");
    s.shoot("3-features-reading");
    let ready =
        |a: &Ui| a.bios.is_some() && a.items.iter().all(|k| k.kind != "feature" || !k.measuring || k.page.is_empty());
    s.wait_for(WAIT, ready);
    r.check(ready(&s.a), "the page is done asking Windows");
    s.shoot("3-features");
    let count = s.a.items.iter().filter(|k| k.kind == "feature" && !k.page.is_empty()).count();
    if crate::features::ready() {
        r.check(count > 35 && s.a.sections.len() == 8, format!("{count} features in {} groups", s.a.sections.len()));
    } else {
        r.write(format!("  Windows doesn't list its features here, {count} are known without it"));
    }
    for id in ["f-dev", "f-old", "f-media", "f-network", "f-recovery", "f-repair", "f-panels"] {
        s.go("features");
        if !s.a.sections.iter().any(|b| b.id == id) {
            r.check(!crate::features::ready(), format!("{id} is left out"));
            continue;
        }
        s.go(id);
        s.shoot(&format!("3-{id}"));
        let Action::Card(section) = s.section(id) else { unreachable!() };
        s.a.perform(Action::Card(section));
    }
    if s.a.items.iter().any(|k| k.name == "Windows Sandbox" && !k.page.is_empty()) {
        sandbox(r, s);
    } else {
        r.write("  Windows Sandbox isn't offered here, skipped");
    }
    bios_and_repairs(r, s);
}

fn sandbox(r: &mut Report, s: &mut Stage) {
    s.go("f-dev");
    let y = s.row("Windows Sandbox").unwrap();
    let was_on = s.a.item(y).unwrap().applied;
    s.click(Action::Card(y));
    let expected = if was_on { "Will be turned off" } else { "Will be turned on" };
    r.check(s.a.item(y).unwrap().status().0 == expected, format!("Sandbox: {expected}"));
    s.shoot("3-feature-selected");
    let l: Vec<usize> = (0..s.a.items.len()).filter(|i| s.a.items[*i].selected).collect();
    let plan = s.a.plan(&l, false);
    let op = format!("feature|Containers-DisposableClientVM|{}", if was_on { "off" } else { "on" });
    r.check(plan["settings"][0]["ops"][0] == op, format!("the plan: {}", plan["settings"]));
    s.a.perform(Action::Review);
    s.shoot("3-feature-review");
    s.a.perform(Action::Cancel);
    s.a.perform(Action::Unselect);
}

fn bios_and_repairs(r: &mut Report, s: &mut Stage) {
    s.go("f-recovery");
    let y = s.row("BIOS").unwrap();
    s.a.right_click(-1.0, -1.0);
    s.a.set_focus(Action::Card(y));
    s.shoot("3-bios");
    let names: Vec<&str> = s.a.details.info.iter().map(|x| x.0).collect();
    r.check(names.len() > 5 && names.contains(&"BIOS version"), format!("the BIOS panel: {names:?}"));
    if s.a.item(y).unwrap().button.is_some() {
        s.press_keys(&[13]);
        r.check(dialog_text(s).starts_with("Restart into the BIOS?"), "Enter asks before restarting");
        s.shoot("3-restart");
        s.a.perform(Action::Cancel);
    }
    s.go("f-repair");
    let y = s.row("Scan Windows for corruption").unwrap();
    r.check(s.click(Action::CardButton(y)), "the Start button of a repair");
    s.shoot("3-repair");
    let text = dialog_text(s);
    r.check(text.contains("DISM") && text.contains("10 to 40 minutes"), format!("it explains itself first: {text}"));
    s.a.perform(Action::Cancel);
    let y = s.row("Clear the DNS cache").unwrap();
    s.click(Action::CardButton(y));
    s.click(Action::Accept);
    s.wait_for(WAIT, |a| !a.busy() && a.dialog.is_some());
    let text = dialog_text(s);
    r.check(text.contains("Clear the DNS cache"), format!("a repair runs or says why it couldn't: {text}"));
    s.shoot("3-repaired");
    s.a.perform(Action::Cancel);
}

fn undo(r: &mut Report, s: &mut Stage) {
    let known = s.a.items.iter().find(|k| k.kind == "feature" && k.applied && !k.page.is_empty()).cloned();
    match known {
        Some(k) => undo_feature(r, s, k),
        None => r.write("  no feature is known to be on, skipped"),
    }
    turned_back(r, s);
}

fn undo_feature(r: &mut Report, s: &mut Stage, k: Item) {
    s.go("install");
    let last = select(s, GOOD);
    let mut result = ScanResult::run_scan().unwrap();
    let f = result.catalog.features.iter().find(|f| f.id == k.id).unwrap().clone();
    let previous =
        f.on.iter().map(|i| crate::engine::Previous { raw: i.raw.clone(), value: None, fresh: vec![] }).collect();
    result.journal.records.push(Record {
        id: k.id.clone(),
        name: k.name.clone(),
        kind: "feature".into(),
        sid: crate::common::sid(),
        when: "2026-12-30 16:00".into(),
        previous,
        ..Default::default()
    });
    s.wait_for(WAIT, |a| a.items.iter().all(|k| k.kind != "install" || !k.wait_images));
    let with_image = |s: &Stage| s.a.items.iter().filter(|k| k.kind == "install" && k.image.is_some()).count();
    let before = with_image(s);
    s.a.handle_message(Message::Scanned(Ok(result)));
    r.check(before > 200 && with_image(s) == before, format!("{before} icons stay during a new scan"));
    s.wait_for(WAIT, |a| a.items.iter().all(|k| k.kind != "install" || !k.wait_images));
    let is_same = s.a.active.and_then(|y| s.a.item(y)).is_some_and(|x| x.id == format!("store:{GOOD}") && x.selected);
    r.check(is_same, format!("a new scan keeps the active row and the selection {last:?}"));
    let on_pc = s.a.items.iter().filter(|x| x.kind == "install" && x.applied).count();
    let icons = s.a.items.iter().filter(|x| x.kind == "install" && x.applied && x.image.is_some()).count();
    r.check(icons == on_pc, format!("{icons} of {on_pc} installed apps show an icon"));
    s.a.perform(Action::Unselect);
    s.go("features");
    s.wait_for(WAIT, |a| a.items.iter().all(|k| k.kind != "feature" || !k.measuring));
    let i = s.a.items.iter().position(|x| x.id == k.id).unwrap();
    let plan = s.a.plan(&[i], false);
    r.check(
        s.a.items[i].undo == k.id
            && plan["undo"][0] == k.id
            && plan["settings"].as_array().is_some_and(|a| a.is_empty()),
        format!("turning off what we turned on is an undo: {}", k.name),
    );
}

fn turned_back(r: &mut Report, s: &mut Stage) {
    let settings = |s: &Stage| -> Vec<(String, String, bool, bool)> {
        let l = s.a.items.iter().filter(|k| k.kind == "setting" && !is_card(&k.page) && k.applied);
        l.map(|k| (k.id.clone(), k.page.clone(), k.turnable, !k.undo.is_empty())).collect()
    };
    let l = settings(s);
    let catalog = crate::engine::Catalog::load().unwrap();
    let all: Vec<_> = catalog.settings.iter().filter(|a| !is_card(&a.category)).collect();
    let one_way: Vec<&str> = all.iter().filter(|a| a.back.is_empty()).map(|a| a.id.as_str()).collect();
    r.check(
        one_way.len() * 5 < all.len(),
        format!("{} of {} settings have no Windows value to go back to: {one_way:?}", one_way.len(), all.len()),
    );
    let fixed: Vec<&str> = l.iter().filter(|k| !k.2).map(|k| k.0.as_str()).collect();
    r.check(
        fixed.iter().all(|id| one_way.contains(id)),
        format!("{} applied settings, these can't be undone: {fixed:?}", l.len()),
    );
    let Some((id, page, ..)) = l.iter().find(|k| k.2 && !k.3).cloned() else {
        return r.write("  no setting was applied before, skipped");
    };
    s.go(&page);
    let i = s.a.items.iter().position(|k| k.id == id).unwrap();
    let y = Spot::Original(i);
    s.a.set_focus(Action::Card(y));
    r.check(s.click(Action::Card(y)) && s.a.items[i].selected, format!("an applied setting can be pressed: {id}"));
    s.shoot("6-turned-back");
    let plan = s.a.plan(&[i], false);
    r.check(
        s.a.review_label() == "Undo 1 setting"
            && s.a.items[i].status().0 == "Will be undone"
            && plan["defaults"][0]["id"] == id
            && plan["defaults"][0]["values"].as_array().is_some_and(|v| v.len() == s.a.items[i].raws.len())
            && plan["settings"].as_array().is_some_and(|v| v.is_empty()),
        format!("it goes back to the Windows value: {}", plan["defaults"]),
    );
    s.a.perform(Action::Review);
    s.shoot("6-turned-back-review");
    s.a.perform(Action::Cancel);
    r.check(s.click(Action::Card(y)) && s.a.selected_count() == 0, "pressing it again leaves it as it is");

    let mut result = ScanResult::run_scan().unwrap();
    let record = |id: &str, kind: &str| Record {
        id: id.into(),
        name: "Trial".into(),
        kind: kind.into(),
        sid: crate::common::sid(),
        when: "2026-12-30 16:00".into(),
        ..Default::default()
    };
    let off = s.a.items.iter().find(|k| k.kind == "setting" && k.selectable && k.group.is_empty()).unwrap().id.clone();
    result.journal.records.push(record(&id, "setting"));
    result.journal.records.push(record(&format!("back:{off}"), "back"));
    s.a.handle_message(Message::Scanned(Ok(result)));
    let at = |s: &Stage, id: &str| s.a.items.iter().position(|k| k.id == id).unwrap();
    let (ours, returned) = (at(s, &id), at(s, &off));
    let plan = s.a.plan(&[ours, returned], false);
    let empty = |name: &str| plan[name].as_array().is_some_and(|v| v.is_empty());
    r.check(
        plan["undo"] == serde_json::json!([id, format!("back:{off}")]) && empty("settings") && empty("defaults"),
        format!("with a record both ways are an exact undo: {}", plan["undo"]),
    );
    s.go("history");
    s.shoot("6-history");
    r.check(s.a.temporary.iter().any(|k| k.name.starts_with("Windows default: ")), "History names it");

    s.go("startup");
    let Some(i) = s.a.items.iter().position(|k| k.kind == "startup" && k.applied) else {
        return r.write("  no startup program is off, skipped");
    };
    s.a.perform(Action::SelectCard(Spot::Original(i)));
    s.shoot("6-startup-on");
    let plan = s.a.plan(&[i], false);
    r.check(
        s.a.review_label() == "Turn on 1 program" && plan["defaults"].as_array().is_some_and(|v| v.len() == 1),
        format!("a startup program can be turned on again: {}", plan["defaults"]),
    );
    s.a.perform(Action::Unselect);
}

pub fn scanned(folder: &Path) -> Stage {
    crate::selftest::open_journal(folder, "journal");
    let mut s = Stage::new(folder);
    s.a.handle_message(Message::Scanned(ScanResult::run_scan()));
    s.draw();
    s
}

pub fn install(r: &mut Report, folder: &Path) {
    store(r, &mut scanned(folder), folder);
}

pub fn updates(r: &mut Report, folder: &Path) {
    let exe = folder.join("winget.exe");
    std::fs::copy(exe_path(), &exe).unwrap();
    let server = Server::start();
    std::fs::write(folder.join("server"), &server.address).unwrap();
    *STAND_IN.lock().unwrap() = Some(exe.to_string_lossy().into_owned());
    *SERVER.lock().unwrap() = Some(server.address.clone());
    let s = &mut scanned(folder);
    s.wait_for(WAIT, |a| !a.newer.is_empty());
    s.go("overview");
    s.shoot("1-home");
    r.check(
        s.click(Action::Updates) && s.a.page == "install" && s.rows().len() == 2,
        format!("Home leads to the apps with a newer version: {:?}", s.a.newer),
    );
    s.wait_for(WAIT, |a| a.items.iter().all(|k| k.kind != "update" || !k.wait_images));
    let pictured = s.a.items.iter().filter(|k| k.kind == "update" && k.image.is_some()).count();
    r.check(pictured == 1, "a known app has its icon");
    s.shoot("1-updates");
    r.check(s.click(Action::Filter(0)) && s.a.items.iter().any(|k| k.kind == "update"), "All is next to it");
    r.check(!s.rows().iter().any(|y| s.a.item(*y).unwrap().kind == "update"), "which doesn't list them twice");
    s.click(Action::Filter(UPDATES));
    r.check(
        s.click(Action::Batch) && s.a.selected_count() == 2 && s.a.review_label() == "Update 2 apps",
        format!("one press selects them all, the button says {}", s.a.review_label()),
    );
    s.shoot("1-selected");
    s.a.perform(Action::Review);
    s.shoot("1-review");
    let l: Vec<usize> = (0..s.a.items.len()).filter(|i| s.a.items[*i].selected).collect();
    let plan = s.a.plan(&l, false).to_string();
    r.check(
        dialog_text(s).contains("26.06") || dialog_text(s).starts_with("Update 2 apps") && !plan.contains("7zip"),
        format!("the review: {}", dialog_text(s)),
    );
    r.check(s.click(Action::Accept), "it starts");
    s.wait_for(WAIT, is_loading);
    s.shoot("1-downloading");
    s.wait_for(WAIT, |a| !a.busy() && a.dialog.is_some());
    s.shoot("1-updated");
    let arg = std::fs::read_to_string(folder.join(format!("{}.done", UPDATED[0]))).unwrap_or_default();
    r.check(
        dialog_text(s).starts_with("2 apps updated") && arg.starts_with("upgrade --id 7zip.7zip --exact"),
        format!("{} with {arg}", dialog_text(s)),
    );
    s.a.perform(Action::Cancel);
    s.wait_for(Duration::from_secs(3), |_| false);
    s.a.perform(Action::Filter(0));
    s.draw();
    let gone = !s.a.frame.regions.iter().any(|b| b.e == Action::Filter(UPDATES));
    r.check(s.a.newer.is_empty() && gone, "afterwards nothing is left to update");

    let own = folder.join("RustDebloat.exe");
    std::fs::write(&own, "old").unwrap();
    s.go("options");
    s.a.mouse(Some((600.0, 400.0)));
    s.a.wheel(480.0);
    s.shoot("2-options");
    let until = SystemTime::now() + Duration::from_secs(2400);
    let text = Trouble::Busy(until).text();
    let before = lang::selected();
    for (n, l) in lang::LANGS.iter().enumerate() {
        lang::select(n);
        s.a.refuse(Trouble::Busy(until).text());
        s.shoot(&format!("2-busy-{}", l.0));
    }
    lang::select(before);
    BUSY.store(until.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs(), Ordering::Relaxed);
    if !s.click(Action::CheckUpdate) {
        return r.check(false, "Options can ask GitHub now");
    }
    s.wait_for(WAIT, |a| a.release.is_some());
    r.check(s.a.release_text().starts_with("RustDebloat 99.0.1 is out"), "a busy GitHub still tells the version");
    let begun = s.click(Action::UpdateSelf) && s.click(Action::Accept);
    s.wait_for(WAIT, |a| !a.busy() && a.dialog.is_some());
    s.shoot("2-later");
    let kept = std::fs::read(&own).is_ok_and(|b| b == b"old");
    r.check(
        begun && kept && dialog_text(s).contains(&text),
        format!("but without a checksum nothing is downloaded: {}", dialog_text(s)),
    );
    s.a.perform(Action::Cancel);
    BUSY.store(0, Ordering::Relaxed);
    s.a.release = None;
    s.draw();
    let asked = s.click(Action::News) && s.click(Action::Accept);
    s.wait_for(WAIT, |a| a.release.is_some());
    r.check(
        asked && dialog_text(s).contains("Update RustDebloat to 99.0.1"),
        format!("the version row checks for updates and offers what it finds: {}", dialog_text(s)),
    );
    s.a.perform(Action::Cancel);
    s.a.release = None;
    s.go("options");
    s.a.mouse(Some((600.0, 400.0)));
    s.a.wheel(480.0);
    s.draw();
    if !s.click(Action::CheckUpdate) {
        return r.check(false, "Options can ask GitHub again");
    }
    s.wait_for(WAIT, |a| a.release.is_some());
    s.shoot("2-found");
    r.check(s.a.release_text().starts_with("RustDebloat 99.0.1 is out"), s.a.release_text());
    s.go("overview");
    s.shoot("2-sidebar");
    r.check(s.click(Action::UpdateSelf), "the menu offers the new version");
    s.shoot("2-dialog");
    r.check(s.click(Action::Accept), format!("with its notes: {}", dialog_text(s)));
    s.wait_for(WAIT, is_loading);
    s.shoot("2-downloading");
    let restarts = |a: &Ui| a.requests.iter().any(|q| matches!(q, Request::Restart));
    s.wait_for(WAIT, |a| restarts(a) || !a.busy());
    let old = folder.join("RustDebloat.replaced");
    let whole = std::fs::read(&own).is_ok_and(|b| b == payload("RustDebloat.exe"));
    r.check(restarts(&s.a) && whole, format!("the new version is in place and starts: {}", dialog_text(s)));
    r.check(std::fs::read(&old).is_ok_and(|b| b == b"old"), "the old one is set aside");
    crate::update::tidy();
    r.check(!old.exists() && own.exists(), "and deleted at the next start");
    s.a.perform(Action::AutoUpdate(false));
    r.check(!crate::prefs::Prefs::read().updates, "asking can be turned off");
    s.a.perform(Action::AutoUpdate(true));
}

pub fn pages(r: &mut Report, folder: &Path) {
    let mut s = scanned(folder);
    nvidia(r, &mut s);
    motion(r, &mut s);
    features(r, &mut s);
    undo(r, &mut s);
    without_wmi(r, folder);
}

fn answered(a: &Ui) -> bool {
    !a.head.sub.contains("Asking")
}

fn without_wmi(r: &mut Report, folder: &Path) {
    r.write("  the same pages when Windows refuses to answer");
    let place = folder.join("no-wmi");
    std::fs::create_dir_all(&place).unwrap();
    crate::wmi::BLOCKED.store(true, Ordering::Relaxed);
    crate::features::forget();
    let mut s = scanned(&place);
    features(r, &mut s);
    r.check(!crate::features::ready(), "nothing is guessed about the features");
    s.go("features");
    s.wait_for(WAIT, answered);
    r.check(
        s.a.head.batch == Some(Batch::Features) && s.a.head.sub.contains("didn't list its features"),
        format!("the page says why and offers to try again: {}", s.a.head.sub),
    );
    s.shoot("7-try-again");
    s.a.search_changed("sandbox".into());
    s.shoot("7-search");
    s.a.search_changed(String::new());
    undo(r, &mut s);
    s.go("features");
    s.wait_for(WAIT, answered);
    s.draw();
    crate::wmi::BLOCKED.store(false, Ordering::Relaxed);
    let few = s.a.sections.len();
    r.check(s.click(Action::Batch), "Try again can be pressed");
    s.wait_for(WAIT, answered);
    if crate::features::ready() {
        r.check(
            few < 8 && s.a.sections.len() == 8 && s.a.head.batch.is_none(),
            format!("trying again brings the missing groups back: {few} -> {}", s.a.sections.len()),
        );
        s.shoot("7-tried-again");
    } else {
        r.check(s.a.head.batch == Some(Batch::Features), "trying again can be repeated");
    }
    crate::features::forget();
}

pub fn layout(r: &mut Report, folder: &Path) {
    let mut s = scanned(folder);
    s.wait_for(WAIT, |a| a.items.iter().all(|k| k.kind != "install" || !k.wait_images));
    for (n, d) in lang::LANGS.iter().enumerate() {
        s.a.perform(Action::Lang(n));
        lang::MISSING.lock().unwrap().clear();
        for (width, extra) in [(WIDTH, ""), (900.0, "-narrow"), (1700.0, "-wide")] {
            s.size(width, HEIGHT, 1.0);
            for id in ["install", "features", "f-dev", "f-recovery", "f-repair", "f-panels"] {
                s.go(id);
                s.shoot(&format!("d-{}{extra}-{id}", d.0));
                if id.starts_with("f-") {
                    s.a.perform(s.section(id));
                }
            }
        }
        s.size(WIDTH, HEIGHT, 1.0);
        for id in ["install", "f-recovery", "f-repair", "f-panels"] {
            s.go(id);
            for y in s.rows().into_iter().take(12) {
                s.a.set_focus(Action::Card(y));
                s.draw();
            }
        }
        let l = lang::MISSING.lock().unwrap().iter().take(12).cloned().collect::<Vec<_>>();
        r.check(n == 0 || l.is_empty(), format!("nothing untranslated in {}: {l:?}", d.0));
    }
    s.a.perform(Action::Lang(0));
    s.go("install");
    let sw = std::time::Instant::now();
    for _ in 0..20 {
        s.a.wheel(-90.0);
        s.a.step(0.016);
        s.a.draw(s.width, s.height);
    }
    r.write(format!("  the app grid draws in {:.1} ms", sw.elapsed().as_secs_f32() * 50.0));
}
