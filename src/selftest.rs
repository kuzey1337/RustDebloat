use crate::common::*;
use crate::engine::{Catalog, Engine, Op, OpState, Previous, info};
use crate::executor::{self, Executor};
use crate::journal::{self, Journal};
use crate::programs::{self, Env};
use crate::reg::*;
use crate::scan::ScanResult;
use crate::{admin, cleanup, command, lang, selftest_installed, task, theme};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

static SO_FAR: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

#[derive(Default)]
pub struct Report {
    text: String,
    error: i32,
}
impl Report {
    pub fn write(&mut self, s: impl AsRef<str>) {
        self.text += s.as_ref();
        self.text += "\r\n";
        *SO_FAR.lock().unwrap() = self.text.clone();
    }
    pub fn check(&mut self, ok: bool, name: impl AsRef<str>) {
        if !ok {
            self.error += 1;
        }
        self.write(format!("  {}{}", if ok { "ok    " } else { "FAIL  " }, name.as_ref()));
    }
}

pub fn run(a: &[String]) -> i32 {
    com();
    if a[1] == "uninstaller" {
        return selftest_installed::uninstaller(&a[2..]);
    }
    let folder = PathBuf::from(&a[2]);
    let _ = std::fs::create_dir_all(&folder);
    let file = folder.join(format!("{}.txt", a[1]));
    let d2 = file.clone();
    std::panic::set_hook(Box::new(move |p| {
        let before = SO_FAR.lock().map(|t| t.clone()).unwrap_or_default();
        let _ = std::fs::write(&d2, format!("{before}PANIC {p}\r\nRESULT: 1 failed\r\n"));
    }));
    let mut r = Report::default();
    lang::select(0);
    let personal = !crate::leftovers::Limits::new(&crate::programs::Env::real(None)).safe(&folder.join("x"));
    match a[1].as_str() {
        "installed" | "uninstall" if personal => {
            r.check(false, "this folder is a personal one, where nothing may be deleted. Give the test another folder")
        }
        "catalog" => catalog(&mut r),
        "lang" => lang_list(&mut r, &folder),
        "engine" => {
            engine(&mut r, &folder);
            crate::impact::check(&mut r, &folder);
            crate::power::check(&mut r);
            crate::nvidia::check(&mut r);
            crate::dns::check(&mut r);
            crate::features::check(&mut r);
            crate::firmware::check(&mut r);
            crate::repair::check(&mut r, &folder);
            crate::install::check(&mut r, &folder);
            crate::update::check(&mut r, &folder);
            cleanup::check(&mut r, &folder);
            crate::panels::check(&mut r);
        }
        "tools" => {
            unsafe { std::env::set_var("RUSTDEBLOAT_TEST_JOURNAL", &folder) };
            crate::common::check(&mut r);
            crate::insight::check(&mut r);
            crate::measure::check(&mut r);
            crate::hosts::check(&mut r);
            crate::menu::check(&mut r);
            crate::net::check(&mut r);
            crate::display::check(&mut r);
            crate::roster::check(&mut r);
            crate::portable::check(&mut r, &folder);
            crate::games::check(&mut r, &folder);
        }
        "kits" => crate::selftest_tools::kits(&mut r, &folder),
        "extras" => crate::selftest_tools::extras(&mut r, &folder),
        "cli" => crate::cli::check(&mut r, &folder),
        "iso" => crate::iso::check(&mut r, &folder),
        "addresses" => crate::install::addresses(&mut r),
        "setup" => crate::setup::check(&mut r, &folder),
        "flow" => flow(&mut r, &folder),
        "program" => program(&mut r, &folder),
        "installed" => selftest_installed::installed(&mut r, &folder),
        "inspect" => selftest_installed::look(&mut r),
        "uninstall" => crate::selftest_screens::uninstall(&mut r, &folder),
        "scan" => run_scan(&mut r),
        "snapshots" => crate::selftest_screens::snapshots(&mut r, &folder),
        "pages" => crate::selftest_pages::pages(&mut r, &folder),
        "install" => crate::selftest_pages::install(&mut r, &folder),
        "updates" => crate::selftest_pages::updates(&mut r, &folder),
        "layout" => crate::selftest_pages::layout(&mut r, &folder),
        "own" => crate::selftest_own::own(&mut r, &folder),
        _ => r.check(false, "no such test"),
    }
    let last = if r.error == 0 { "RESULT: clean".to_string() } else { format!("RESULT: {} failed", r.error) };
    r.write(last);
    let _ = std::fs::write(file, &r.text);
    r.error
}

fn catalog(r: &mut Report) {
    let k = Catalog::load().unwrap();
    r.write(format!(
        "{} settings, {} operations, {} apps",
        k.settings.len(),
        k.settings.iter().map(|a| a.ops.len()).sum::<usize>(),
        k.apps.len()
    ));
    r.check(
        k.settings.iter().map(|a| &a.id).collect::<HashSet<_>>().len() == k.settings.len(),
        "setting ids are unique",
    );
    r.check(
        k.apps.iter().map(|a| a.package.to_lowercase()).collect::<HashSet<_>>().len() == k.apps.len(),
        "package names are unique",
    );
    r.check(
        k.categories.iter().all(|x| x.icon != '\u{E713}' && !x.desc.is_empty()),
        "every category has an icon and a description",
    );
    let cat: HashSet<_> = k.categories.iter().map(|x| x.id.as_str()).collect();
    for a in &k.settings {
        let single = |s: &str| a.presets.contains(s);
        if !cat.contains(a.category.as_str()) {
            r.check(false, format!("no category: {}", a.id));
        }
        if !a.gain.is_empty()
            && (a.benefit.is_empty()
                || crate::ui::Item { gain: a.gain.clone(), ..Default::default() }.gain_text().is_empty())
        {
            r.check(false, format!("bad gain or missing use text: {}", a.id));
        }
        if a.risk > 0 && a.breaks.is_empty() {
            r.check(false, format!("risky but does not say what breaks: {}", a.id));
        }
        if a.risk == 2 && !a.presets.is_empty() {
            r.check(false, format!("risky setting in a preset: {}", a.id));
        }
        if a.risk == 1 && (single("l") || single("b")) {
            r.check(false, format!("caution setting in Light/Balanced: {}", a.id));
        }
    }
    for a in k.apps.iter().filter(|a| a.risk == 2 && !a.presets.is_empty()) {
        r.check(false, format!("risky app in a preset: {}", a.package));
    }

    let feature_ids: HashSet<_> = k.features.iter().map(|f| f.id.as_str()).collect();
    r.check(feature_ids.len() == k.features.len(), format!("{} feature ids are unique", feature_ids.len()));
    let homes: HashSet<_> = k.categories.iter().filter(|c| c.page == "features").map(|c| c.id.as_str()).collect();
    for f in &k.features {
        if !homes.contains(f.category.as_str()) || f.on.is_empty() || f.off.is_empty() || f.desc.is_empty() {
            r.check(false, format!("incomplete feature: {}", f.id));
        }
    }

    let mut targets: HashMap<String, Vec<(&str, &str)>> = HashMap::new();
    for a in &k.settings {
        for i in &a.ops {
            targets.entry(i.target()).or_default().push((&a.id, &a.group));
        }
    }
    let mut common: Vec<_> = targets.into_values().filter(|v| v.len() > 1).collect();
    common.sort();
    for v in common {
        r.check(
            v.iter().all(|x| !x.1.is_empty() && x.1 == v[0].1),
            format!("shared value stays in one group: {}", v.iter().map(|x| x.0).collect::<Vec<_>>().join(", ")),
        );
    }
    let groups: HashSet<_> = k.settings.iter().map(|a| a.group.as_str()).filter(|g| !g.is_empty()).collect();
    for g in groups {
        for h in ["l", "b", "g", "x", "n"] {
            if k.settings.iter().filter(|a| a.group == g && a.presets.contains(h)).count() > 1 {
                r.check(false, format!("group {g} appears once in preset ({h})"));
            }
        }
    }
    for x in &k.choices {
        let l: Vec<_> = k.settings.iter().filter(|a| a.group == x.id).collect();
        let labels: HashSet<_> = l.iter().map(|a| a.option.as_str()).collect();
        let normal = l.iter().filter(|a| a.ops.iter().all(|i| i.raw.ends_with("|-"))).count();
        r.check(
            l.len() > 1 && labels.len() == l.len() && !labels.contains("") && normal == 1 && !x.desc.is_empty(),
            format!("{} has {} options and one default", x.name, l.len()),
        );
    }
    let of_nvidia = || k.settings.iter().filter(|a| a.category == "nvidia");
    r.check(
        of_nvidia().all(|a| k.choices.iter().any(|x| x.id == a.group) && !a.desc.is_empty()),
        format!("all {} NVIDIA options are in the menu", of_nvidia().count()),
    );
    let banned =
        ["windows defender", "wuauserv", "webview2", "\\windowsstore", "securityhealth", "windefend", "mpssvc"];
    for a in &k.settings {
        for i in &a.ops {
            let h = i.raw.to_lowercase();
            let agreed = a.id == "update-off" && a.risk == 2 && h.contains("wuauserv");
            if !agreed && banned.iter().any(|y| h.contains(y)) {
                r.check(false, format!("forbidden target: {}", i.raw));
            }
        }
    }
    for h in ["l", "b", "g", "x"] {
        r.write(format!(
            "  preset {h}: {} settings, {} apps",
            k.settings.iter().filter(|a| a.presets.contains(h)).count(),
            k.apps.iter().filter(|a| a.presets.contains(h)).count()
        ));
    }
    for (raw, why) in [
        ("HKCU", "no path"),
        ("HKXX/a|b|d|1", "wrong root"),
        ("HKCU/a|b|d|x", "not a number"),
        ("HKCU/a|b|z|1", "no such type"),
        ("HKCU/a|b|b|9", "half a byte"),
        ("service|a", "incomplete"),
    ] {
        r.check(Op::parse(raw).is_err(), format!("bad operation is rejected: {why}"));
    }
}

fn texts() -> Vec<String> {
    let mut l = vec![];
    for k in [
        include_str!("ui.rs"),
        include_str!("deed.rs"),
        include_str!("choices.rs"),
        include_str!("journal.rs"),
        include_str!("screens.rs"),
        include_str!("command.rs"),
        include_str!("engine.rs"),
        include_str!("window.rs"),
        include_str!("programs.rs"),
        include_str!("cleanup.rs"),
        include_str!("admin.rs"),
        include_str!("executor.rs"),
        include_str!("scan.rs"),
        include_str!("main.rs"),
        include_str!("installed.rs"),
        include_str!("leftovers.rs"),
        include_str!("impact.rs"),
        include_str!("nvidia.rs"),
        include_str!("power.rs"),
        include_str!("dns.rs"),
        include_str!("features.rs"),
        include_str!("firmware.rs"),
        include_str!("repair.rs"),
        include_str!("install.rs"),
        include_str!("download.rs"),
        include_str!("setup.rs"),
        include_str!("update.rs"),
        include_str!("profile.rs"),
        include_str!("own.rs"),
        include_str!("gains.rs"),
        include_str!("insight.rs"),
        include_str!("measure.rs"),
        include_str!("hosts.rs"),
        include_str!("menu.rs"),
        include_str!("net.rs"),
        include_str!("display.rs"),
        include_str!("games.rs"),
        include_str!("iso.rs"),
        include_str!("roster.rs"),
        include_str!("tools.rs"),
        include_str!("gaming.rs"),
        include_str!("cli.rs"),
        include_str!("portable.rs"),
    ] {
        for mark in ["c!(", "cf!("] {
            for (i, _) in k.match_indices(mark) {
                let (mut s, mut escaped) = (String::new(), false);
                let Some(rest) = k[i + mark.len()..].trim_start().strip_prefix('"') else { continue };
                for h in rest.chars() {
                    match (escaped, h) {
                        (false, '\\') => escaped = true,
                        (false, '"') => break,
                        (true, 'n') => (s, escaped) = (s + "\n", false),
                        _ => {
                            s.push(h);
                            escaped = false;
                        }
                    }
                }
                l.push(s);
            }
        }
    }
    l.extend(cleanup::BUCKETS.iter().flat_map(|o| [o.name, o.desc, o.breaks]).map(String::from));
    l.extend(theme::THEMES.iter().map(|t| t.name.to_string()));
    l.extend(crate::repair::REPAIRS.iter().flat_map(|x| [x.name, x.desc, x.steps, x.breaks, x.time]).map(String::from));
    l.extend(crate::panels::PANELS.iter().flat_map(|p| [p.name, p.desc]).map(String::from));
    l.extend(crate::install::TAGS.iter().map(|t| t.1.to_string()));
    l.extend(crate::ui::static_texts().into_iter().map(String::from));
    l.extend(crate::insight::static_texts().into_iter().map(String::from));
    l.extend(crate::menu::static_texts().into_iter().map(String::from));
    l.extend(crate::tools::static_texts().into_iter().map(String::from));
    l.extend(crate::gaming::static_texts().into_iter().map(String::from));
    l.extend(crate::update::NEWS.iter().flat_map(|x| x.1).map(|m| m.to_string()));
    l
}

fn lang_list(r: &mut Report, folder: &Path) {
    let k = Catalog::load().unwrap();
    let tables: Vec<(&str, _)> = lang::LANGS
        .iter()
        .enumerate()
        .skip(1)
        .map(|(n, l)| {
            lang::select(n);
            (l.0, lang::table())
        })
        .collect();
    lang::select(0);

    let mut needed: Vec<(String, String)> = texts().into_iter().map(|m| (m.clone(), m)).collect();
    for x in &k.categories {
        needed.extend([(x.name.clone(), x.name.clone()), (x.desc.clone(), x.desc.clone())]);
    }
    for a in &k.apps {
        needed.push((a.desc.clone(), a.desc.clone()));
        if tables[0].1.contains_key(a.name.as_str()) {
            needed.push((a.name.clone(), a.name.clone()));
        }
    }
    let plain = |m: &String| (m.clone(), m.clone());
    needed.extend(k.choices.iter().flat_map(|x| [&x.name, &x.desc]).map(plain));
    needed.extend(k.settings.iter().map(|a| &a.option).map(plain));
    needed.extend(k.store.iter().flat_map(|a| [&a.desc, &a.breaks]).map(plain));
    needed.extend(k.features.iter().flat_map(|f| [&f.name, &f.desc, &f.breaks]).map(plain));
    for a in &k.settings {
        for (area, m) in [("name", &a.name), ("desc", &a.desc), ("breaks", &a.breaks), ("use", &a.benefit)] {
            needed.push((format!("@{}.{area}", a.id), m.clone()));
        }
    }
    needed.retain(|x| !x.1.is_empty());
    needed.sort();
    needed.dedup();
    let mut missing = vec![];
    let place = |m: &str| (0..4).filter(|i| m.contains(&format!("{{{i}}}"))).collect::<Vec<_>>();
    for (key, english) in &needed {
        for (name, t) in &tables {
            let Some(m) = t.get(key.as_str()) else {
                missing.push(format!("{name}\t{key}\t{english}"));
                continue;
            };

            if place(m.rsplit('|').next().unwrap()) != place(english.rsplit('|').next().unwrap()) {
                r.check(false, format!("{name} placeholders differ: {key} -> {m}"));
            }

            if !matches!(*name, "tr" | "az") && m.contains(['ğ', 'ş', 'ı', 'İ', 'Ğ', 'Ş']) {
                r.check(false, format!("{name} still has Turkish: {key} -> {m}"));
            }
            if m.contains('\u{2014}') {
                r.check(false, format!("{name} has a long dash: {key}"));
            }
        }
    }
    let _ = std::fs::write(folder.join("missing.tsv"), missing.join("\n"));
    let whole: Vec<String> = needed.iter().map(|x| format!("{}\t{}", x.0, x.1)).collect();
    let _ = std::fs::write(folder.join("needed.tsv"), whole.join("\n"));
    r.check(missing.is_empty(), format!("{} texts exist in every language, missing {}", needed.len(), missing.len()));
    let present: HashSet<&str> = needed.iter().map(|x| x.0.as_str()).collect();
    let names: HashSet<&str> = k.apps.iter().map(|a| a.name.as_str()).collect();
    let mut excess: Vec<&str> = tables.iter().flat_map(|t| t.1.keys().copied()).collect();
    excess.retain(|a| !present.contains(a) && !names.contains(a));
    excess.sort();
    excess.dedup();
    r.check(excess.is_empty(), format!("no unused translations {excess:?}"));
    let locales = [
        ("pt-BR", "pt-br"),
        ("pt-AO", "pt-pt"),
        ("zh-Hant-HK", "zh-tw"),
        ("zh-SG", "zh-cn"),
        ("nn-NO", "nb"),
        ("sr-Latn-RS", "sr"),
        ("xx-YY", "en"),
    ];
    let wrong: Vec<_> = locales.iter().filter(|l| lang::LANGS[lang::closest(l.0)].0 != l.1).collect();
    r.check(wrong.is_empty(), format!("Windows languages find their translation {wrong:?}"));
    let forms = [("ru", [0, 1, 2, 2, 0]), ("pl", [0, 1, 2, 2, 2]), ("de", [0, 1, 1, 1, 1])];
    for (short, expected) in forms {
        lang::select(lang::locate(short).unwrap());
        r.check([1, 3, 5, 12, 21].map(lang::form) == expected, format!("{short} counts with the right words"));
    }

    lang::select(0);
    r.check(try_cf(1) != try_cf(3), format!("singular and plural differ: {} / {}", try_cf(1), try_cf(3)));
    let en = (lang::date("2026-12-30 16:09"), cleanup::format_size(3 << 29));
    lang::select(2);
    let de = (lang::date("2026-12-30 16:09"), cleanup::format_size(3 << 29));
    lang::select(4);
    let fr = lang::date("2026-12-30 16:09");
    lang::select(0);
    r.check(
        en == ("2026-12-30 16:09".into(), "1.5 GB".into())
            && de == ("30.12.2026 16:09".into(), "1,5 GB".into())
            && fr == "30/12/2026 16:09",
        "dates and decimals follow the language",
    );

    let light = |r: u32| {
        let k = |v: u32| {
            let v = (v & 255) as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * k(r >> 16) + 0.7152 * k(r >> 8) + 0.0722 * k(r)
    };
    let ratio = |a: u32, b: u32| {
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    for t in &theme::THEMES {
        let color = |place: u32| t.color[(place & 0xFF) as usize];
        let mut bad = vec![];
        for (name, y, backdrops, least) in [
            (
                "text",
                theme::TEXT,
                &[theme::BACKDROP, theme::SURFACE, theme::HIGH, theme::ACTIVE, theme::WINDOW, theme::SIDEBAR][..],
                7.0,
            ),
            ("text2", theme::TEXT2, &[theme::BACKDROP, theme::SIDEBAR, theme::SURFACE], 4.5),
            (
                "muted",
                theme::MUTED,
                &[theme::BACKDROP, theme::SURFACE, theme::SIDEBAR, theme::WINDOW, theme::ACTIVE],
                4.5,
            ),
            ("accent", theme::ACCENT, &[theme::BACKDROP, theme::SURFACE, theme::SIDEBAR], 4.0),
            ("green", theme::GREEN, &[theme::BACKDROP, theme::SURFACE], 4.0),
            ("yellow", theme::YELLOW, &[theme::BACKDROP, theme::SURFACE, theme::WARNING, theme::SIDEBAR], 4.0),
            ("red", theme::RED, &[theme::BACKDROP, theme::SURFACE, theme::WINDOW], 4.0),
            ("button text", theme::DARK, &[theme::ACCENT, theme::ACCENT_LIGHT], 4.5),
        ] {
            for z in backdrops {
                let o = ratio(color(y), color(*z));
                if o < least {
                    bad.push(format!("{name} {:06X} / {:06X} = {o:.1}", color(y), color(*z)));
                }
            }
        }
        r.check(bad.is_empty(), format!("text is readable in {} {bad:?}", t.id));
    }
}
fn try_cf(n: usize) -> String {
    crate::cf!("{0} file|{0} files", n)
}

fn try_cleanup(r: &mut Report, folder: &Path) {
    let t = folder.join(format!("temporary-{}", new_number().unwrap()));
    for a in ["large", "mixed"] {
        std::fs::create_dir_all(t.join(a)).unwrap();
    }
    let e = SystemTime::now() - Duration::from_secs(5 * 86400);
    let make_old = |y: PathBuf| {
        let f = std::fs::OpenOptions::new().write(true).custom_flags(0x0200_0000).open(y).unwrap();
        f.set_times(std::fs::FileTimes::new().set_modified(e).set_created(e)).unwrap();
    };
    let write = |y: &str, n: usize, old: bool| {
        std::fs::write(t.join(y), vec![7u8; n]).unwrap();
        if old {
            make_old(t.join(y));
        }
    };
    write("large\\a.bin", 3 << 20, true);
    write("mixed\\old.bin", 2 << 20, true);
    write("mixed\\new.bin", 9 << 20, false);
    write("single.zip", 5 << 20, true);
    write("today.zip", 8 << 20, false);
    for i in 0..4 {
        write(&format!("small{i}.tmp"), 1000, true);
    }
    make_old(t.join("large"));
    make_old(t.join("mixed"));
    let (tmp, temp) = (std::env::var_os("TMP"), std::env::var_os("TEMP"));
    unsafe {
        std::env::set_var("TMP", &t);
        std::env::set_var("TEMP", &t);
    }
    let in_place = cleanup::paths("temp").first().is_some_and(|y| y.starts_with(&t));
    r.check(in_place, "the temp folder points at the test folder");
    if in_place {
        let l = cleanup::content("temp");
        let names: Vec<(&str, u64, usize)> = l.iter().map(|p| (p.name.as_str(), p.size >> 20, p.count)).collect();
        r.check(
            names == [("single.zip", 5, 1), ("large", 3, 1), ("mixed", 2, 1), ("", 0, 4)],
            format!("contents are sorted, small ones share a row, today's are left out: {names:?}"),
        );
        r.check(
            cleanup::permitted("temp", &t.join("single.zip"))
                && !cleanup::permitted("temp", &t)
                && !cleanup::permitted("temp", &t.join("large\\a.bin"))
                && !cleanup::permitted("temp", &t.join("..\\x"))
                && !cleanup::permitted("temp", Path::new("C:\\Windows")),
            "only direct children of the folder can be deleted",
        );
        let mut event = vec![];
        let checked = |name: &str| l.iter().find(|p| p.name == name).unwrap().clone();
        cleanup::delete(
            "temp",
            &[cleanup::Part { name: "x".into(), paths: vec!["C:\\Windows\\win.ini".into()], ..Default::default() }],
            &mut |t, _, m| event.push(format!("{t} {m}")),
        );
        r.check(
            event.last().is_some_and(|m| m.starts_with("H Unexpected")) && Path::new("C:\\Windows\\win.ini").exists(),
            "a path that was not listed is rejected",
        );
        cleanup::delete("temp", &[checked("large"), checked("mixed"), checked("")], &mut |t, _, m| {
            event.push(format!("{t} {m}"))
        });
        r.check(
            event.last().is_some_and(|m| m == "T 5 MB freed"),
            format!("the freed size is reported: {:?}", event.last()),
        );
        r.check(
            !t.join("large").exists() && !t.join("small0.tmp").exists() && !t.join("mixed\\old.bin").exists(),
            "selected items are deleted",
        );
        r.check(
            t.join("single.zip").exists() && t.join("today.zip").exists() && t.join("mixed\\new.bin").exists(),
            "unselected and today's items stay",
        );
    }
    unsafe {
        for (name, d) in [("TMP", tmp), ("TEMP", temp)] {
            match d {
                Some(d) => std::env::set_var(name, d),
                None => std::env::remove_var(name),
            }
        }
    }

    let name = format!("rustdebloat-test-{}.zip", new_number().unwrap());
    let y = folder.join(&name);
    std::fs::write(&y, vec![1u8; 2 << 20]).unwrap();
    let previous = cleanup::content("trash").len();
    r.check(cleanup::to_bin(&[y.clone()]).is_ok() && !y.exists(), "a personal file goes to the Recycle Bin");
    match cleanup::content("trash").into_iter().find(|p| p.name == name) {
        Some(p) => {
            r.check(p.size == 2 << 20 && p.count == 1 && p.paths.len() == 1, "the bin shows its old name and size");
            let meta_file =
                p.paths[0].with_file_name(p.paths[0].file_name().unwrap().to_string_lossy().replacen("$R", "$I", 1));
            let existed = meta_file.exists();
            cleanup::delete_path("trash", &p.paths[0]);
            r.check(
                existed && !meta_file.exists() && !p.paths[0].exists() && cleanup::content("trash").len() == previous,
                "only that item is removed from the bin",
            );
        }
        None if !cleanup::bin_is_readable() => r.write("  the Recycle Bin can't be read here, skipped"),
        None => r.check(false, "not found in the bin"),
    }
    let mut meta_file = vec![2u8, 0, 0, 0, 0, 0, 0, 0];
    meta_file.extend([0u8; 20]);
    meta_file.extend("C:\\a\\Holiday \u{15f}.jpg\0".encode_utf16().flat_map(|h| h.to_le_bytes()));
    r.check(
        cleanup::trash_name(&meta_file).as_deref() == Some("C:\\a\\Holiday \u{15f}.jpg")
            && cleanup::trash_name(&[2, 0]).is_none()
            && cleanup::trash_name(&[]).is_none(),
        "bin records are read, broken ones are skipped",
    );
    r.check(
        cleanup::day(SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_208_000)) == "2024-02-29"
            && cleanup::clock(SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_208_001)).ends_with(":01"),
        "leap day is right",
    );
}

const ROOT: &str = "Software\\RustDebloatTest";

fn dump_inner(k: &Key, prefix: &str, s: &mut String) {
    let mut names = k.names();
    names.sort();
    for name in names {
        let d = k.value(&name).unwrap().unwrap();
        *s += &format!("{prefix}|{name}|{}|{}\n", d.reg_type, hex(&d.bytes));
    }
    let mut sub = k.subkeys();
    sub.sort();
    for a in sub {
        *s += &format!("[{prefix}\\{a}]\n");
        dump_inner(&k.look(&a).unwrap(), &format!("{prefix}\\{a}"), s);
    }
}
fn dump() -> String {
    let Some(k) = Key::hkcu().look(ROOT) else { return "(none)".into() };
    let mut s = String::new();
    dump_inner(&k, "", &mut s);
    s
}

pub fn open_journal(folder: &Path, name: &str) {
    let d = folder.join(format!("{name}-{}", new_number().unwrap()));
    std::fs::create_dir_all(d.join("jobs")).unwrap();
    unsafe { std::env::set_var("RUSTDEBLOAT_TEST_JOURNAL", &d) };
}

fn old_journal(r: &mut Report, folder: &Path) {
    let catalog = Catalog::load().unwrap();
    let names = include_str!("../assets/legacy.tsv");
    let old = |group: &str, new: &str| {
        let row = names.lines().map(|l| l.split('\t').collect::<Vec<_>>()).find(|c| c[0] == group && c[2] == new);
        row.unwrap()[1].to_string()
    };
    let (key, kind) = (|n: &str| old("key", n), old("kind", "setting"));
    let setting = catalog.settings.iter().find(|s| s.id == "sticky-keys").unwrap();
    let entry = json!({ key("raw"): setting.ops[0].raw, key("existed"): true, key("type"): 1, key("value"): "510", key("created"): [] });
    let service = json!({ key("raw"): format!("{}Fax|4", old("prefix", "service|")), key("existed"): false, key("type"): 0, key("value"): null, key("created"): [] });
    let records = json!([
        { "id": "x", key("name"): "x", key("kind"): kind, key("group"): "", "sid": "s", key("time"): "2026-12-30 18:15", "pfn": "", key("previous"): [entry] },
        { "id": "y", key("name"): "y", key("kind"): kind, key("group"): "", "sid": "s", key("time"): "", "pfn": "", key("previous"): [service] },
    ]);
    open_journal(folder, "legacy");
    let text = json!({ key("version"): 1, key("metrics"): { key("startup"): 6 }, key("records"): records }).to_string();
    std::fs::write(journal::folder_path().join(old("file", "journal.json")), text).unwrap();
    let journal = Journal::read().unwrap();
    let first = &journal.records[0];
    let value = first.previous[0].value.as_ref().and_then(|v| v.s());
    r.check(
        first.id == "sticky-keys"
            && first.name == setting.name
            && first.kind == "setting"
            && value.as_deref() == Some("510"),
        "an old journal is read and matched to today's setting",
    );
    r.check(
        journal.records[1].previous[0].raw == "service|Fax|4" && journal.metrics.is_some_and(|m| m["startup"] == 6),
        "old operations and metrics keep working",
    );
}

fn every_setting(r: &mut Report) {
    let (m, cu) = (Engine::new(None), Key::hkcu());
    let (mut tried, mut bad) = (0, vec![]);
    cu.delete_tree(ROOT);
    cu.make(ROOT).unwrap();
    let before = dump();
    for a in Catalog::load().unwrap().settings {
        let moved = |i: &Op| {
            let (_, rest) = i.raw.split_once('/').filter(|x| matches!(x.0, "HKCU" | "HKLM"))?;
            Op::parse(&format!("HKCU/Software/RustDebloatTest/Every/{rest}")).ok()
        };
        let ops: Vec<Op> = a.ops.iter().filter_map(moved).collect();
        if ops.is_empty() {
            continue;
        }
        let old: Vec<Previous> = ops.iter().map(|i| m.save(i).unwrap()).collect();
        let done = ops.iter().all(|i| m.apply(i).is_ok());
        if !done || m.status(&ops) != OpState::Applied {
            bad.push(format!("{} isn't applied", a.id));
        }
        for o in old.iter().rev() {
            if let Err(e) = m.undo(o) {
                bad.push(format!("{}: {e}", a.id));
            }
        }
        if dump() != before {
            bad.push(format!("{} leaves something behind", a.id));
            cu.delete_tree(ROOT);
            cu.make(ROOT).unwrap();
        }
        tried += 1;
    }
    cu.delete_tree(ROOT);
    r.check(tried > 200 && bad.is_empty(), format!("{tried} registry settings apply and undo cleanly {bad:?}"));
}

fn engine(r: &mut Report, folder: &Path) {
    old_journal(r, folder);
    every_setting(r);
    open_journal(folder, "journal");
    let cu = Key::hkcu();
    cu.delete_tree(ROOT);
    let present = cu.make(&format!("{ROOT}\\Has")).unwrap();
    let write = |name: &str, d: RegValue| present.write(name, &d).unwrap();
    write("number", RegValue::dword(7));
    write("large", RegValue::dword(0xFFFF_FFFE));
    write("string", RegValue::string(SZ, "old \"value\" \\ \u{15f}"));
    write("expand", RegValue::string(EXPAND_SZ, "%TEMP%\\x"));
    write("binary", RegValue { reg_type: BINARY, bytes: vec![1, 2, 0xFF, 0] });
    write("multi", RegValue::multi(&["one".into(), "".into(), "three".into()]));
    write("q", RegValue::qword(5_000_000_000));
    write("retyped", RegValue::string(SZ, "text"));
    write("doomed", RegValue::dword(3));
    write("approved", RegValue { reg_type: BINARY, bytes: vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] });
    write("untouched", RegValue::string(SZ, "neighbour"));
    write("mode", RegValue::dword(2));

    write("unterminated", RegValue { reg_type: SZ, bytes: vec![b'a', 0, b'b', 0] });
    write("onebyte", RegValue { reg_type: SZ, bytes: vec![b'a', 0, b'b'] });
    write("shortnumber", RegValue { reg_type: DWORD, bytes: vec![1, 2] });
    write("untyped", RegValue { reg_type: 0, bytes: vec![9] });
    write("blank", RegValue { reg_type: SZ, bytes: vec![] });
    let mut cut = vec![b'a', 0, b'b', 0, 0, 0];
    cut.truncate(4);
    write("unterminated", RegValue { reg_type: SZ, bytes: cut });
    let kept = present.value("unterminated").ok().flatten().map(|d| d.bytes.len());
    r.check(kept == Some(4), format!("Windows adds nothing to a text without an end: {kept:?}"));
    let before = dump();

    let event = RefCell::new(Vec::<String>::new());
    let last = || event.borrow().last().cloned().unwrap_or_default();
    let mut b = |t: char, id: &str, m: &str| event.borrow_mut().push(format!("{t} {id} {m}"));
    let records = || Journal::read().unwrap().records;
    macro_rules! fresh {
        () => {
            Executor::new("S-1-5-21-1", None, Journal::read().unwrap(), &mut b)
        };
    }
    let k = "HKCU/Software/RustDebloatTest/";
    let h = |l: &[&str]| -> Vec<String> { l.iter().map(|s| format!("{k}{s}")).collect() };
    let ops = h(&[
        "Has|number|d|0",
        "Has|large|d|1",
        "Has|string|s|new",
        "Has|expand|s|plain",
        "Has|binary|b|9012",
        "Has|multi|s|single",
        "Has|q|d|1",
        "Has|retyped|d|1",
        "Has|doomed|-",
        "Has|approved|a|0",
        "Has|wasabsent|d|1",
        "Has|unterminated|s|c",
        "Has|onebyte|s|c",
        "Has|shortnumber|d|1",
        "Has|untyped|d|1",
        "Has|blank|s|x",
        "New/Deep/Path|a|d|1",
        "New/Deep/Path||s|",
        "New/Deep|b|x|%SystemRoot%\\x",
    ]);
    let m = Engine::new(None);
    let status = || m.status(&ops.iter().map(|i| Op::parse(i).unwrap()).collect::<Vec<_>>());
    r.check(status() == OpState::On, "shows as on at first");
    fresh!().apply_setting("t1", "Trial", "setting", "", &ops);
    r.check(last().starts_with("T t1"), format!("applied: {}", last()));
    r.check(status() == OpState::Applied, "shows as applied afterwards");
    r.check(dump() != before, "the registry really changed");
    r.check(present.s("untouched").as_deref() == Some("neighbour"), "the neighbouring value is untouched");

    write("number", RegValue::dword(99));
    r.check(status() == OpState::Partial, "a reverted setting is noticed");
    fresh!().apply_setting("t1", "Trial", "setting", "", &ops);
    r.check(records().len() == 1, "applying again keeps a single record");
    fresh!().back("t1");
    r.check(dump() == before, "undo restores the exact old state");
    if dump() != before {
        r.write(format!("BEFORE\n{before}AFTER\n{}", dump()));
    }
    r.check(records().is_empty(), "the journal is empty again");

    write("number", RegValue::dword(0));
    let before_default = dump();
    let way = |op: &str, value| Previous { raw: format!("{k}{op}"), value, fresh: vec![] };
    let values = [way("Has|number|d|0", Some(RegValue::dword(20))), way("Has|string|s|new", None)];
    fresh!().to_default("t3", "Trial", &values);
    r.check(last().starts_with("T t3"), format!("back to the Windows value: {}", last()));
    r.check(present.n("number") == Some(20) && present.s("string").is_none(), "one value is written, one is deleted");
    r.check(records().len() == 1 && records()[0].id == "back:t3", "and it has its own record");
    fresh!().back("back:t3");
    r.check(dump() == before_default && records().is_empty(), "which undoes it exactly");
    write("number", RegValue::dword(7));
    r.check(dump() == before, "the trial values are as they were");

    fresh!().apply_setting("gA", "A", "setting", "g", &h(&["Has|mode|d|0"]));
    fresh!().apply_setting("gB", "B", "setting", "g", &h(&["Has|mode|d|1"]));
    r.check(records().len() == 1 && records()[0].id == "gB", "a group keeps a single record");
    fresh!().back("gB");
    r.check(dump() == before, "undo after switching options restores the first state");
    fresh!().apply_setting("gA", "A", "setting", "g", &h(&["Has|mode|d|0", "Has|number|d|0"]));
    fresh!().apply_setting("gB", "B", "setting", "g", &h(&["Has|mode|d|1"]));
    r.check(present.n("number") == Some(7), "extra values of the replaced option are restored");
    fresh!().back("gB");
    r.check(dump() == before, "undo in a group with different values restores the first state");

    fresh!().apply_setting("t2", "Neighbour", "setting", "", &h(&["Other/Sub|x|d|1"]));
    cu.open_write(&format!("{ROOT}\\Other")).unwrap().unwrap().write("user", &RegValue::string(SZ, "mine")).unwrap();
    fresh!().back("t2");
    let other = cu.look(&format!("{ROOT}\\Other"));
    r.check(
        other.is_some_and(|k| k.s("user").as_deref() == Some("mine") && k.subkeys().is_empty()),
        "a key holding someone else's value stays, an empty one goes",
    );

    fresh!().apply_setting(
        "t3",
        "No access",
        "setting",
        "",
        &["HKLM/SOFTWARE/Policies/Microsoft/RustDebloatTest|x|d|1".into()],
    );
    r.check(last().starts_with("H t3") && records().is_empty(), format!("missing permission is reported: {}", last()));

    fresh!().apply_setting(
        "t4",
        "Partial",
        "setting",
        "",
        &[format!("{k}Has|mode|d|9"), "HKLM/SOFTWARE/Policies/Microsoft/RustDebloatTest|x|d|1".into()],
    );
    r.check(
        last().starts_with("H t4") && records().len() == 1 && records()[0].previous.len() == 1,
        "the finished part of a failed setting is recorded",
    );
    fresh!().back("t4");
    r.check(present.n("mode") == Some(2), "a half applied setting can be undone");
    fresh!().remove_apps(&[json!({ "package": "x';calc;'", "name": "bad" })], false);
    r.check(last().starts_with("H ") && last().contains("Invalid"), "a bad package name is rejected");
    drop(present);
    cu.delete_tree(ROOT);
    let _ = cu.delete_subkey(ROOT);
    r.check(dump() == "(none)", "test traces are removed");

    let old = json!({ "raw": "HKCU/a|b|d|1", "existed": true, "type": 4, "value": -2, "created": ["a"] });
    r.check(
        Previous::read(&old).unwrap().value == Some(RegValue::dword(0xFFFF_FFFE)),
        "a record from an older version is read",
    );

    let t = folder.join(format!("cleanup-{}", new_number().unwrap()));
    let outer = folder.join(format!("outside-{}", new_number().unwrap()));
    std::fs::create_dir_all(t.join("old")).unwrap();
    std::fs::create_dir_all(&outer).unwrap();
    std::fs::write(t.join("old\\a.tmp"), "1234567890").unwrap();
    std::fs::write(t.join("new.tmp"), "x").unwrap();
    std::fs::write(outer.join("important.txt"), "must stay").unwrap();
    let e = SystemTime::now() - Duration::from_secs(5 * 86400);
    let make_old = |y: PathBuf| {
        let f = std::fs::OpenOptions::new().write(true).custom_flags(0x0200_0000).open(y).unwrap();
        f.set_times(std::fs::FileTimes::new().set_modified(e).set_created(e)).unwrap();
    };
    make_old(t.join("old\\a.tmp"));
    make_old(outer.join("important.txt"));
    let _ = command::run(
        "cmd.exe",
        &format!("/c mklink /J \"{}\" \"{}\"", t.join("junction").display(), outer.display()),
        10,
        None,
    );
    r.check(t.join("junction").exists(), "the test junction was created");
    make_old(t.join("old"));
    let blank = cleanup::clear_out(&t, &|_, m| cleanup::old(m)).bytes;
    r.check(blank == 10 && !t.join("old\\a.tmp").exists(), "the old file is deleted");
    r.check(!t.join("old").exists(), "the emptied old folder is deleted");
    r.check(t.join("new.tmp").exists(), "the new file stays");
    r.check(outer.join("important.txt").exists(), "the file behind the junction stays");

    try_cleanup(r, folder);

    let (k, c) = command::run("cmd.exe", "/c echo first& echo last 1>&2& exit 7", 10, None).unwrap();
    r.check(k == 7 && c.contains("first") && c.contains("last"), "the exit code and both outputs are read");
    let sw = Instant::now();
    let (k, _) = command::run("ping.exe", "-n 30 127.0.0.1", 1, None).unwrap();
    r.check(k == -1 && sw.elapsed().as_secs() < 5, "a command that runs out of time is stopped");
}

fn program(r: &mut Report, folder: &Path) {
    let num = new_number().unwrap();
    let top = format!("{ROOT}Program");
    let root = format!("{top}\\{num}");
    let d = folder.join(format!("program-{num}"));
    let uninstall_key = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\";
    let edge_dev = "SOFTWARE\\Microsoft\\EdgeUpdateDev";
    let wv = "SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let run = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    let stub = "SystemApps\\Microsoft.MicrosoftEdge_8wekyb3d8bbwe";
    let edge_path = "Microsoft\\Edge\\Application";
    let cu = Key::hkcu();
    let order = Cell::new(0);
    let runs = Rc::new(Cell::new(0));
    let last_arg = Rc::new(RefCell::new(String::new()));
    let trace_existed = Rc::new(Cell::new(false));
    let write = |p: PathBuf, m: &str| std::fs::write(p, m).unwrap();
    let on = |o: &Key, y: &str| o.make(y).unwrap();
    let value = |o: &Key, y: &str, name: &str, v: &str| on(o, y).write(name, &RegValue::string(SZ, v)).unwrap();
    let user = |o: &Env, y: &str| o.user.as_ref().unwrap().look(y);

    let fresh = || {
        order.set(order.get() + 1);
        runs.set(0);
        let (k, y) = (format!("{root}\\{}", order.get()), d.join(order.get().to_string()));
        for x in [
            "x86\\Microsoft\\Edge\\Application\\1.0\\Installer",
            "pf",
            "win\\SystemApps",
            "data\\Microsoft\\Windows\\Start Menu\\Programs",
            "desktop",
        ] {
            std::fs::create_dir_all(y.join(x)).unwrap();
        }
        Env {
            lm32: on(&cu, &format!("{k}\\lm32")),
            lm64: on(&cu, &format!("{k}\\lm64")),
            user: Some(on(&cu, &format!("{k}\\user"))),
            x86: y.join("x86"),
            pf: y.join("pf"),
            win: y.join("win"),
            program_data: y.join("data"),
            common_desktop: y.join("desktop"),
            exec: Box::new(|_, _| Err("no runner given".into())),
            waiting: Duration::from_secs(1),
            ..Env::real(None)
        }
    };
    let setup_edge = |o: &Env| {
        let e = o.x86.join(edge_path);
        write(e.join("msedge.exe"), "x");
        write(e.join("1.0\\Installer\\setup.exe"), "x");
        value(
            &o.lm32,
            &format!("{uninstall_key}Microsoft Edge"),
            "UninstallString",
            &format!(
                "\"{}\" --uninstall --msedge --channel=stable --system-level --verbose-logging",
                e.join("1.0\\Installer\\setup.exe").display()
            ),
        );
        value(&o.lm32, wv, "pv", "159.0");
        on(&o.lm64, "SOFTWARE\\Clients\\StartMenuInternet\\Brave");
        write(o.common_desktop.join("Microsoft Edge.lnk"), "x");
        write(o.common_desktop.join("Other.lnk"), "x");
        value(o.user.as_ref().unwrap(), run, "MicrosoftEdgeAutoLaunch_AB12", "x");
        value(o.user.as_ref().unwrap(), run, "Discord", "x");
    };
    let no_trace = |o: &Env| o.lm32.look(edge_dev).is_none() && !o.win.join(stub).exists();
    let runner = |code: Res<i32>, delete: bool| -> programs::Runner {
        let k = format!("{root}\\{}", order.get());
        let y = d.join(order.get().to_string());
        let (runs, last_arg, trace) = (runs.clone(), last_arg.clone(), trace_existed.clone());
        Box::new(move |_, arg| {
            runs.set(runs.get() + 1);
            *last_arg.borrow_mut() = arg.into();
            let g = Key::hkcu().look(&format!("{k}\\lm32\\{edge_dev}"));
            trace.set(
                g.is_some_and(|g| g.s("AllowUninstall").is_some())
                    && y.join("win").join(stub).join("MicrosoftEdge.exe").exists(),
            );
            if delete {
                let _ = std::fs::remove_file(y.join("x86").join(edge_path).join("msedge.exe"));
            }
            code.clone()
        })
    };
    let attempt = |id: &str, o: &Env| match programs::uninstall(id, o) {
        Ok(s) => format!("OK:{s}"),
        Err(e) => format!("ERR:{e}"),
    };

    let mut o = fresh();
    r.check(programs::run_scan(&o).is_empty(), "the list is empty when neither is installed");
    setup_edge(&o);
    o.exec = runner(Ok(19), true);
    r.check(
        programs::run_scan(&o).len() == 1 && programs::run_scan(&o)[0].blocker.is_none(),
        "Edge is found and another browser exists",
    );
    let s = attempt("edge", &o);
    r.check(s == "OK:", format!("Edge is removed: {s}"));
    r.check(trace_existed.get() && no_trace(&o), "temporary traces existed during removal and are gone after");
    r.check(
        last_arg.borrow().ends_with("--force-uninstall") && !last_arg.borrow().contains("delete-profile"),
        format!("the profile is not deleted: {}", last_arg.borrow()),
    );
    r.check(
        !o.common_desktop.join("Microsoft Edge.lnk").exists() && o.common_desktop.join("Other.lnk").exists(),
        "only the Edge shortcut is deleted",
    );
    r.check(user(&o, run).unwrap().names() == ["Discord"], "only the Edge startup entry is deleted");
    r.check(o.lm32.look(wv).is_some(), "the WebView2 entry is still there");

    let mut o = fresh();
    setup_edge(&o);
    o.lm64.delete_tree("SOFTWARE\\Clients");
    o.exec = runner(Ok(0), true);
    on(&o.lm64, "SOFTWARE\\Clients\\StartMenuInternet\\Microsoft Edge");
    on(&o.lm64, "SOFTWARE\\Clients\\StartMenuInternet\\IEXPLORE.EXE");
    r.check(
        attempt("edge", &o).contains("No other browser") && runs.get() == 0,
        "Edge stays when it is the only browser",
    );

    let mut o = fresh();
    setup_edge(&o);
    o.exec = runner(Ok(93), false);
    let s = attempt("edge", &o);
    r.check(
        s.contains("93") && no_trace(&o) && o.common_desktop.join("Microsoft Edge.lnk").exists(),
        format!("traces and shortcuts are right after an error code: {s}"),
    );
    o.exec = runner(Ok(0), false);
    r.check(attempt("edge", &o).contains("still there"), "an uninstaller that only claims success is noticed");
    o.exec = runner(Ok(29), false);
    r.check(attempt("edge", &o).contains("after a restart"), "a restart code becomes a note");
    o.exec = runner(Err("crashed".into()), false);
    r.check(
        attempt("edge", &o).contains("crashed") && no_trace(&o),
        "traces are removed even if the uninstaller crashes",
    );

    let mut o = fresh();
    setup_edge(&o);
    o.exec = runner(Ok(0), true);
    value(&o.lm32, edge_dev, "AllowUninstall", "old");
    std::fs::create_dir_all(o.win.join(stub)).unwrap();
    write(o.win.join(stub).join("MicrosoftEdge.exe"), "real");
    attempt("edge", &o);
    r.check(
        o.lm32.look(edge_dev).and_then(|k| k.s("AllowUninstall")).as_deref() == Some("old")
            && std::fs::read_to_string(o.win.join(stub).join("MicrosoftEdge.exe")).unwrap() == "real",
        "things that were there before are untouched",
    );

    let mut o = fresh();
    setup_edge(&o);
    o.exec = runner(Ok(0), true);
    write(d.join("setup.exe"), "x");
    let write_command =
        |o: &Env, s: String| value(&o.lm32, &format!("{uninstall_key}Microsoft Edge"), "UninstallString", &s);
    write_command(&o, format!("\"{}\" --uninstall", d.join("setup.exe").display()));
    r.check(
        attempt("edge", &o).contains("isn't where expected") && runs.get() == 0,
        "an uninstaller outside the folder is not run",
    );
    write(o.x86.join("setup.exe"), "x");
    write_command(&o, format!("\"{}\\..\\..\\..\\setup.exe\" --uninstall", o.x86.join(edge_path).display()));
    r.check(
        attempt("edge", &o).contains("isn't where expected") && runs.get() == 0,
        "a path that climbs up is not run",
    );
    write_command(
        &o,
        format!(
            "\"{}\" --uninstall --msedgewebview --system-level",
            o.x86.join(edge_path).join("1.0\\Installer\\setup.exe").display()
        ),
    );
    r.check(attempt("edge", &o).contains("Unexpected") && runs.get() == 0, "a command aimed at WebView2 is not run");

    let installer = d.join("local\\OneDriveSetup.exe");
    let files = d.join("OneDrive");
    std::fs::create_dir_all(d.join("local")).unwrap();
    std::fs::create_dir_all(&files).unwrap();
    write(installer.clone(), "x");
    write(files.join("thesis.docx"), "important");
    let usf = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\User Shell Folders";
    let od_entry = format!("{uninstall_key}OneDriveSetup.exe");
    let setup_onedrive = |o: &mut Env, deletes: bool| {
        let k = o.user.as_ref().unwrap();
        value(k, &od_entry, "UninstallString", &format!("\"{}\"  /uninstall ", installer.display()));
        value(k, "Software\\Microsoft\\OneDrive\\Accounts\\Personal", "UserFolder", &files.to_string_lossy());
        value(k, usf, "Desktop", "%USERPROFILE%\\Desktop");
        let (runs, y) = (runs.clone(), format!("{root}\\{}\\user\\{od_entry}", order.get()));
        o.exec = Box::new(move |_, _| {
            runs.set(runs.get() + 1);
            if deletes {
                Key::hkcu().delete_subkey(&y)?;
            }
            Ok(0)
        });
    };
    let mut o = fresh();
    setup_onedrive(&mut o, true);
    let p = &programs::run_scan(&o)[0];
    r.check(
        !p.admin && p.blocker.is_none() && p.folders == [files.to_string_lossy()],
        "a per-user OneDrive is found and needs no administrator",
    );
    let s = attempt("onedrive", &o);
    r.check(
        s.starts_with("OK:")
            && s.contains(&*files.to_string_lossy())
            && std::fs::read_to_string(files.join("thesis.docx")).unwrap() == "important",
        format!("OneDrive is removed, files are still there: {s}"),
    );

    let mut o = fresh();
    setup_onedrive(&mut o, true);
    value(o.user.as_ref().unwrap(), usf, "Desktop", "%USERPROFILE%\\OneDrive\\Desktop");
    value(o.user.as_ref().unwrap(), usf, "Personal", &files.join("Documents").to_string_lossy());
    let s = attempt("onedrive", &o);
    r.check(
        s.contains("Desktop, Documents") && runs.get() == 0,
        format!("it is not removed while folders live inside OneDrive: {s}"),
    );
    value(o.user.as_ref().unwrap(), usf, "Desktop", "D:\\OneDriveBackup\\Desktop");
    value(o.user.as_ref().unwrap(), usf, "Personal", "%USERPROFILE%\\OneDrive - School\\Documents");
    r.check(
        programs::run_scan(&o)[0].blocker.as_ref().is_some_and(|e| e.contains("Your Documents folder")),
        "a similar folder name is not mixed up, a work account is recognised",
    );

    let mut o = fresh();
    setup_onedrive(&mut o, false);
    r.check(
        attempt("onedrive", &o).contains("still installed"),
        "an uninstaller that returns without removing is noticed",
    );
    o.user.as_ref().unwrap().delete_subkey(&od_entry).unwrap();
    value(&o.lm64, &od_entry, "UninstallString", &format!("\"{}\" /uninstall /allusers", installer.display()));
    runs.set(0);
    r.check(
        programs::run_scan(&o)[0].admin && attempt("onedrive", &o).contains("outside Program Files") && runs.get() == 0,
        "an elevated uninstaller outside Program Files is not run",
    );

    let offline = |y: PathBuf| {
        std::fs::OpenOptions::new().write(true).create_new(true).attributes(0x1000).open(y).unwrap();
    };
    std::fs::create_dir_all(files.join("sub")).unwrap();
    offline(files.join("sub\\remote.txt"));
    let outside = d.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    offline(outside.join("b.txt"));
    let _ = command::run(
        "cmd.exe",
        &format!("/c mklink /J \"{}\" \"{}\"", files.join("junction").display(), outside.display()),
        10,
        None,
    );
    let n = programs::cloud_only(&files);
    r.check(
        n == 1 && files.join("junction").exists(),
        format!("only the cloud file is counted, the junction is not followed: {n}"),
    );
    r.check(
        programs::run(&system32().join("cmd.exe").to_string_lossy(), "/c exit 19") == Ok(19),
        "running a real process returns its exit code",
    );
    drop(o);
    cu.delete_tree(&top);
    let _ = cu.delete_subkey(&top);
    r.check(cu.look(&top).is_none(), "test traces are removed");
}

fn flow(r: &mut Report, folder: &Path) {
    open_journal(folder, "flow");
    let mut event: Vec<String> = vec![];
    macro_rules! send {
        ($p:expr) => {{
            event.clear();
            admin::run(&$p, &mut |t, id, m| event.push(format!("{t} {id} {m}")))
        }};
    }
    let tally = |o: &[String], t: char| o.iter().filter(|x| x.starts_with(t)).count();
    let m = Engine::new(Some(sid()));
    let root = "HKCU/Software/RustDebloatTestFlow";
    let h = Op::parse(&format!("{root}|x|d|5")).unwrap();
    let settings: Vec<Value> = (0..40)
        .map(|i| json!({ "id": format!("a{i}"), "name": format!("Running \u{131}\u{11f}\u{15f} {i}"), "kind": "setting", "group": "", "ops": [if i == 0 { h.raw.clone() } else { format!("{root}|y{i}|d|{i}") }] }))
        .collect();
    let sw = Instant::now();
    let s = send!(json!({ "restore_point": false, "metrics": { "operation": 5 }, "settings": settings }));
    r.write(format!("  40 settings {} ms", sw.elapsed().as_millis()));
    r.check(s.is_ok(), format!("the helper ended cleanly: {s:?}"));
    r.check(
        tally(&event, 'T') == 40 && tally(&event, 'H') == 0,
        format!("all 40 settings were reported, {} events", event.len()),
    );
    r.check(event.iter().any(|x| x.contains("Running \u{131}\u{11f}\u{15f} 7")), "non-ASCII letters survive");
    r.check(m.accept(&h) == Ok(Some(true)), "the value went into the user's hive");
    let d = Journal::read().unwrap();
    r.check(d.records.len() == 40 && d.metrics.is_some_and(|o| o["operation"] == 5), "the journal has the records");
    let s = send!(json!({ "undo": (0..40).rev().map(|i| format!("a{i}")).collect::<Vec<_>>() }));
    r.check(s.is_ok() && tally(&event, 'T') == 40, "40 settings are undone");
    r.check(
        m.accept(&h) == Ok(Some(false)) && Journal::read().unwrap().records.is_empty(),
        "the values and the journal are clean",
    );
    r.check(Key::hkcu().look("Software\\RustDebloatTestFlow").is_none(), "no empty key is left behind");
    r.check(
        !std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().any(|f| {
            f.file_name().to_string_lossy().starts_with("rustdebloat-")
                && f.file_name().to_string_lossy().ends_with(".json")
        }),
        "no temporary plan file is left",
    );

    let s = send!(json!({ "programs": ["no-such"], "cleanup": ["no-such"], "undo": ["absent"] }));
    r.check(
        s.is_ok() && event.iter().any(|x| x.starts_with("H no-such") && x.contains("Unknown program")),
        "the program list reaches the helper and its error comes back",
    );
    r.check(tally(&event, 'H') == 3, "an unknown cleanup or record also fails");
    std::fs::write(journal::folder_path().join("journal.json"), "{broken").unwrap();
    let s = send!(json!({ "undo": ["a"] }));
    r.check(s.is_ok() && tally(&event, 'X') == 1, "a damaged journal stops everything");

    let plan = folder.join("plan.json");
    std::fs::write(&plan, "{}").unwrap();
    let plan = plan.to_string_lossy();
    let attempt = |digest: &str, sid: &str, num: &str| {
        programs::run(&exe_path(), &format!("--helper \"{plan}\" {digest} {sid} {num}"))
    };
    let num = new_number().unwrap();
    r.check(attempt(&"0".repeat(64), &sid(), &num) == Ok(3), "a plan with the wrong hash is rejected");
    r.check(attempt("0", "S-1-5-18", &num) == Ok(2), "the system account's id is rejected");
    r.check(attempt("0", &sid(), "..\\..\\x") == Ok(2), "a job id that escapes its folder is rejected");

    let b = windows::Win32::System::Variant::VARIANT::default();
    match task::scheduler().and_then(|s| unsafe { s.GetFolder(&"\\".into()) }) {
        Ok(f) => {
            let g = unsafe {
                f.RegisterTask(
                    &"RustDebloat Test".into(),
                    &executor::watch_xml(&sid(), "C:\\One & Two\\rustdebloat.exe").into(),
                    1,
                    &b,
                    &b,
                    windows::Win32::System::TaskScheduler::TASK_LOGON_INTERACTIVE_TOKEN,
                    &b,
                )
            };
            let valid = g.as_ref().err().is_none_or(|e| e.code().is_ok());
            r.check(valid, format!("the watch task definition is valid {:?}", g.err()));
        }
        Err(e) => r.write(format!("  Task Scheduler can't be reached here, skipped: {e}")),
    }
    r.check(task::status("\\RustDebloat Test") == -1, "validation left no task");

    let l: Vec<String> = ["Real.App", "Stubborn.App", "Failing.App"].map(String::from).into();
    for (name, only_me) in [("removal.ps1", false), ("removal-me.ps1", true)] {
        let script = executor::removal_script(&l, "S-1-5-21-1", only_me);
        r.check(script.contains("-AllUsers") != only_me, format!("{name} removes only what was asked for"));
        std::fs::write(folder.join(name), format!("\u{feff}{script}")).unwrap();
    }
}

fn run_scan(r: &mut Report) {
    let mut s = ScanResult::run_scan().unwrap();
    for _ in 0..3 {
        let sw = Instant::now();
        s = ScanResult::run_scan().unwrap();
        r.write(format!("scan {} ms", sw.elapsed().as_millis()));
    }
    let hidden = s.catalog.settings.len() - s.states.len();
    r.write(format!(
        "{}, {} apps, {} startup programs, {} settings, hidden {hidden}",
        info::version(),
        s.apps.len(),
        s.startup_programs.len(),
        s.states.len()
    ));
    r.write("-- apps");
    for u in &s.apps {
        let t = u.definition.as_ref().map(|t| format!("risk {} {}", t.risk, t.presets)).unwrap_or("unknown".into());
        r.write(format!("  {} | {} | {t}", u.visible, u.package));
    }
    r.write("-- startup");
    for u in &s.startup_programs {
        r.write(format!(
            "  {} {} | {}",
            if u.is_open { "on" } else { "off" },
            u.name,
            format!("{} {}", u.company, u.exe)
        ));
    }
    r.write("-- settings");
    for a in &s.catalog.settings {
        r.write(format!("  {} | {}", s.states.get(&a.id).map(|h| format!("{h:?}")).unwrap_or("hidden".into()), a.id));
    }
    for t in cleanup::BUCKETS.iter().filter(|t| t.kind != cleanup::BucketKind::Single) {
        let sw = Instant::now();
        let l = cleanup::content(t.id);
        r.write(format!(
            "  cleanup {} {} rows, {}, {} ms",
            t.id,
            l.len(),
            cleanup::format_size(l.iter().map(|p| p.size).sum()),
            sw.elapsed().as_millis()
        ));
        r.check(
            l.iter().all(|p| p.paths.iter().all(|y| cleanup::permitted(t.id, y))),
            "everything stays in its own folder",
        );
    }
}
