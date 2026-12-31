use crate::common::*;
use crate::installed::{self, RootKey};
use crate::leftovers::{self, Leftover, Limits, Trace, What};
use crate::programs::{self, Env, Program, UNINSTALL};
use crate::reg::*;
use crate::selftest::Report;
use crate::{admin, command};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{GUID, HSTRING, Interface};

const ROOT: &str = "Software\\RustDebloatTestInstalled";

pub fn uninstaller(a: &[String]) -> i32 {
    let (place, key) = (PathBuf::from(&a[1]), a[2].as_str());
    let wait_for = |ms| std::thread::sleep(Duration::from_millis(ms));
    let delete_record = || Key::hkcu().delete_branch(key).is_ok();
    match a[0].as_str() {
        "copy" => {
            let au = place.parent().unwrap().join("Au_.exe");
            std::fs::copy(exe_path(), &au).unwrap();
            std::process::Command::new(&au).args(["--selftest", "uninstaller", "finish", &a[1], key]).spawn().unwrap();
        }
        "finish" => {
            wait_for(500);
            let _ = std::fs::remove_file(place.join("game.exe"));
            delete_record();
            wait_for(700);
            let _ = std::fs::remove_file(place.join("last.dll"));
        }
        "cancel" => {
            wait_for(200);
            return 2;
        }

        "handover" => std::fs::write(place.join("request"), "").unwrap(),
        "pending" => {
            let last = Instant::now() + Duration::from_secs(40);
            while !place.join("request").exists() {
                if Instant::now() > last {
                    return 1;
                }
                wait_for(50);
            }
            wait_for(6500);
            delete_record();
        }

        "stuck" => {
            let last = Instant::now() + Duration::from_secs(20);
            while !place.join("stop").exists() && Instant::now() < last {
                wait_for(50);
            }
        }
        "instant" => {
            delete_record();
        }
        _ => return 9,
    }
    0
}

fn write_shortcut(path: &Path, target: &Path) {
    unsafe {
        let k: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
        k.SetPath(&HSTRING::from(target)).unwrap();
        k.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(path), true).unwrap();
    }
}

struct World {
    o: Env,
    d: PathBuf,
    k: String,
    tools: Rc<RefCell<Vec<String>>>,
}
impl World {
    fn fresh(folder: &Path, name: &str) -> World {
        let (d, k) = (folder.join(name), format!("{ROOT}\\{name}"));
        for x in [
            "pf",
            "pf\\Common Files",
            "x86",
            "win",
            "data\\Microsoft\\Windows\\Start Menu\\Programs",
            "shared\\Desktop",
            "me\\AppData\\Local\\Programs",
            "me\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs",
            "me\\AppData\\LocalLow",
            "me\\Desktop",
            "me\\Documents",
        ] {
            std::fs::create_dir_all(d.join(x)).unwrap();
        }
        let on = |a: &str| Key::hkcu().make(&format!("{k}\\{a}")).unwrap();
        let tools = Rc::new(RefCell::new(vec![]));
        let (ar, x86) = (tools.clone(), d.join("x86"));
        let me = d.join("me");
        let o = Env {
            lm32: on("lm32"),
            lm64: on("lm64"),
            user: Some(on("user")),
            x86: d.join("x86"),
            pf: d.join("pf"),
            win: d.join("win"),
            program_data: d.join("data"),
            common_desktop: d.join("shared\\Desktop"),
            exec: Box::new(|_, _| Err("no runner given".into())),
            waiting: Duration::from_secs(1),
            local: me.join("AppData\\Local"),
            roaming: me.join("AppData\\Roaming"),
            local_low: me.join("AppData\\LocalLow"),
            desktop: me.join("Desktop"),
            personal: vec![me.join("Documents")],
            profile: me,
            backup: d.join("backup"),
            tasks: Box::new(move || {
                vec![
                    ("\\Trial Game Update".into(), format!("\"{}\"", x86.join("Trial Game\\update.exe").display())),
                    ("\\Other".into(), "C:\\Other\\x.exe".into()),
                ]
            }),
            tool: Box::new(move |e, a| {
                ar.borrow_mut().push(format!("{e} {a}"));
                Ok(())
            }),
            trash: Box::new(|l| {
                l.iter()
                    .try_for_each(|y| if y.is_dir() { std::fs::remove_dir_all(y) } else { std::fs::remove_file(y) })
                    .map_err(io_error)
            }),
            skip_wait: Box::new(|_| false),
        };
        World { o, d, k, tools }
    }
    fn file(&self, y: &str) -> PathBuf {
        let f = self.d.join(y);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "x").unwrap();
        f
    }
    fn value(&self, y: &str, name: &str, v: &str) {
        Key::hkcu().make(&format!("{}\\{y}", self.k)).unwrap().write(name, &RegValue::string(SZ, v)).unwrap();
    }
    fn exists(&self, y: &str) -> bool {
        Key::hkcu().look(&format!("{}\\{y}", self.k)).is_some()
    }

    fn install(&self, root: &str, key: &str, name: &str, place: &str, kind: &str) -> String {
        let exe = self.file(&format!("{place}\\uninstall.exe"));
        std::fs::copy(exe_path(), &exe).unwrap();
        let y = format!("{root}\\{UNINSTALL}{key}");
        self.value(&y, "DisplayName", name);
        self.value(&y, "Publisher", "Sample Software, Ltd");
        self.value(&y, "InstallLocation", &format!("{}\\", self.d.join(place).display()));
        self.value(
            &y,
            "UninstallString",
            &format!(
                "\"{}\" --selftest uninstaller {kind} \"{}\" \"{}\\{y}\"",
                exe.display(),
                self.d.join(place).display(),
                self.k
            ),
        );
        format!("program:{}:{key}", if root == "user" { "cu" } else { &root[2..] })
    }
    fn run_scan(&self) -> Vec<Program> {
        installed::run_scan(&self.o)
    }
    fn trace(&self, id: &str) -> Trace {
        Trace::new(self.run_scan().iter().find(|p| p.id == id).unwrap().desktop.as_ref().unwrap())
    }
}

pub fn installed(r: &mut Report, folder: &Path) {
    let _ = Key::hkcu().delete_branch(ROOT);
    list(r, folder);
    removal(r, folder);
    leftover_list(r, folder);
    similar(r, folder);
    backup(r, folder);
    bounds(r, folder);
    let _ = Key::hkcu().delete_branch(ROOT);
    r.check(Key::hkcu().look(ROOT).is_none(), "test traces are removed");
}

fn list(r: &mut Report, folder: &Path) {
    let w = World::fresh(folder, "list");
    w.install("lm64", "Seven-Zip", "Seven-Zip 26.06 (x64)", "pf\\Seven-Zip", "instant");

    let steam_dir = w.install("lm32", "Steam", "Steam", "x86\\Steam", "instant");
    w.file("x86\\Steam\\steamapps\\appmanifest_10.acf");
    w.file("x86\\Steam\\steamapps\\appmanifest_20.acf");
    w.file("x86\\Steam\\steamapps\\appmanifest_228980.acf");
    let steam = w.file("x86\\Steam\\steam.exe");
    let y = format!("lm64\\{UNINSTALL}Steam App 10");
    std::fs::create_dir_all(w.d.join("x86\\Steam\\steamapps\\common\\Game")).unwrap();
    w.value(&y, "DisplayName", "Game");
    w.value(&y, "InstallLocation", &w.d.join("x86\\Steam\\steamapps\\common\\Game").to_string_lossy());
    w.value(&y, "UninstallString", &format!("\"{}\" steam://uninstall/10", steam.display()));
    let y = format!("user\\{UNINSTALL}Linked");
    w.value(&y, "DisplayName", "Linked");
    w.value(&y, "UninstallString", &format!("{} --delete", steam.display()));

    let msi = "{AA6A1236-6AF4-4137-AFD2-F1F2B8412664}";
    let y = format!("lm64\\{UNINSTALL}{msi}");
    w.value(&y, "DisplayName", "Setup Package");
    Key::hkcu().make(&format!("{}\\{y}", w.k)).unwrap().write("WindowsInstaller", &RegValue::dword(1)).unwrap();
    w.value(&y, "UninstallString", &format!("MsiExec.exe /I{msi}"));
    w.value(
        "lm64\\SOFTWARE\\Classes\\Installer\\Products\\6321A6AA4FA67314FA2D1F2F8B146246",
        "ProductIcon",
        "C:\\icon.ico",
    );
    for (a, name, v) in [
        ("Microsoft Edge", "", ""),
        ("Microsoft EdgeWebView", "", ""),
        ("OneDriveSetup.exe", "", ""),
        ("Part", "ParentKeyName", "Seven-Zip"),
        ("KB1", "ReleaseType", "Security Update"),
        ("{1}.sdb", "", ""),
    ] {
        let y = format!("lm64\\{UNINSTALL}{a}");
        w.value(&y, "DisplayName", &format!("Hidden {a}"));
        w.value(&y, "UninstallString", "C:\\x.exe");
        w.value(&y, name, v);
    }
    for (a, name) in [("System", "SystemComponent"), ("Fixed", "NoRemove")] {
        w.install("lm64", a, "Hidden", &format!("pf\\{a}"), "instant");
        Key::hkcu().make(&format!("{}\\lm64\\{UNINSTALL}{a}", w.k)).unwrap().write(name, &RegValue::dword(1)).unwrap();
    }
    w.value(&format!("lm64\\{UNINSTALL}NoCommand"), "DisplayName", "NoCommand");
    w.value(&format!("lm64\\{UNINSTALL}Lost"), "DisplayName", "Lost Uninstaller");
    w.value(&format!("lm64\\{UNINSTALL}Lost"), "UninstallString", "\"C:\\no-such-place\\x.exe\" /S");

    let l = w.run_scan();
    let mut names: Vec<&str> = l.iter().map(|p| p.name.as_str()).collect();
    names.sort();
    r.check(
        names == ["Game", "Linked", "Lost Uninstaller", "Setup Package", "Seven-Zip 26.06 (x64)", "Steam"],
        format!("only real programs are listed: {names:?}"),
    );
    let locate = |name: &str| l.iter().find(|p| p.name.starts_with(name)).unwrap();
    let s = locate("Steam");
    r.check(
        s.id == steam_dir && s.breaks.contains("the 2 installed games") && s.risk == 2,
        format!("Steam games are counted: {}", s.breaks),
    );
    let oy = locate("Game");
    r.check(
        !oy.admin && oy.arg == "steam://uninstall/10" && s.admin,
        "a game's uninstaller is not elevated, Steam's own is",
    );
    std::fs::remove_dir_all(w.d.join("x86\\Steam\\steamapps")).unwrap();
    r.check(
        w.run_scan().iter().any(|p| p.name == "Steam" && p.breaks.contains("Linked")),
        "the dependent program is named",
    );
    let b = locate("Linked");
    r.check(
        b.exe == steam.to_string_lossy() && b.arg == "--delete",
        format!("an unquoted command is split right: {} | {}", b.exe, b.arg),
    );
    let m = locate("Setup");
    r.check(
        m.arg == format!("/x{msi} /qb /norestart")
            && m.exe.ends_with("System32\\msiexec.exe")
            && m.icon == "C:\\icon.ico",
        format!("the MSI is removed, not repaired: {} {}", m.arg, m.icon),
    );
    r.check(locate("Lost").desktop.as_ref().unwrap().lost, "a program without its uninstaller is recognised");
    r.check(locate("Seven").desc == "Sample Software, Ltd", "the publisher is shown");
}

fn removal(r: &mut Report, folder: &Path) {
    let w = World::fresh(folder, "removal");
    let duplicate = w.install("user", "Copy", "Copied", "pf\\Copy", "copy");
    w.file("pf\\Copy\\game.exe");
    w.file("pf\\Copy\\last.dll");
    let s = installed::uninstall(&duplicate, &w.o);
    r.check(
        s == Ok(String::new()) && !w.d.join("pf\\Copy\\last.dll").exists(),
        format!("an uninstaller that copies itself is waited for: {s:?}"),
    );
    r.check(installed::uninstall(&duplicate, &w.o).is_err(), "a program that is gone is not removed twice");

    let cancel = w.install("user", "Cancel", "Cancelled", "pf\\Cancel", "cancel");
    let hand_over = w.install("user", "Handover", "Handing over", "pf\\Handover", "handover");
    let stuck = w.install("user", "Stuck", "Stuck one", "pf\\Stuck", "stuck");
    w.install("user", "Else", "Someone else", "pf\\Else", "stuck");
    let elsewhere = w.d.join("pf\\Else");
    let mut unrelated = std::process::Command::new(elsewhere.join("uninstall.exe"))
        .args(["--selftest", "uninstaller", "stuck", &elsewhere.to_string_lossy(), "none"])
        .spawn()
        .unwrap();
    let beside = w.d.join("pf\\Handover\\uninstall.exe").with_file_name("running.exe");
    std::fs::rename(w.d.join("pf\\Handover\\uninstall.exe"), &beside).unwrap();
    let y = format!("user\\{UNINSTALL}Handover");
    let command = Key::hkcu()
        .look(&format!("{}\\{y}", w.k))
        .unwrap()
        .s("UninstallString")
        .unwrap()
        .replace("uninstall.exe", "running.exe");
    w.value(&y, "UninstallString", &command);
    let mut is_open = std::process::Command::new(&beside)
        .args([
            "--selftest",
            "uninstaller",
            "pending",
            &w.d.join("pf\\Handover").to_string_lossy(),
            &format!("{}\\{y}", w.k),
        ])
        .spawn()
        .unwrap();
    let the_program =
        |id: &str| w.run_scan().iter().find(|p| p.id == id).unwrap().desktop.as_ref().unwrap().as_ref().clone();
    let k = w.k.clone();
    let standing = |a: &str| {
        let y = format!("{k}\\user\\{UNINSTALL}{a}");
        move || Key::hkcu().look(&y).is_none()
    };
    let ops = [
        (the_program(&cancel), standing("Cancel"), None),
        (the_program(&hand_over), standing("Handover"), None),
        (the_program(&stuck), standing("Stuck"), Some(Duration::from_secs(1))),
    ];
    let result: Vec<_> = ops
        .map(|(p, gone, duration)| {
            std::thread::spawn(move || {
                com();
                let head = Instant::now();
                (
                    installed::observe(&p, &gone, &|| duration.is_some_and(|s| head.elapsed() > s)),
                    head.elapsed().as_millis(),
                )
            })
        })
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect();
    let still_open = unrelated.try_wait().unwrap().is_none();
    std::fs::write(elsewhere.join("stop"), "").unwrap();
    let _ = unrelated.wait();
    r.check(
        result[0].0 == Ok(installed::Outcome::Standing(2)) && result[0].1 < 9000 && still_open,
        format!("cancelling is noticed while another uninstall.exe is open: {:?}", result[0]),
    );
    r.check(
        matches!(result[1].0, Ok(installed::Outcome::Gone(_))) && result[1].1 > 6000,
        format!("work handed to a running program is waited for: {:?}", result[1]),
    );
    r.check(
        result[2].0 == Ok(installed::Outcome::Skipped) && result[2].1 < 4000,
        format!("a stuck uninstaller can be left alone: {:?}", result[2]),
    );
    let _ = is_open.wait();
    w.value(&format!("user\\{UNINSTALL}Cancel"), "UninstallString", "\"C:\\no-such-place\\x.exe\"");
    r.check(
        installed::uninstall(&cancel, &w.o).is_ok() && installed::still_there(&cancel, &w.o),
        "a program without its uninstaller goes straight to leftovers",
    );
}

fn leftover_list(r: &mut Report, folder: &Path) {
    let w = World::fresh(folder, "leftovers");
    let id = w.install("lm32", "TrialGame", "Trial Game 2.1 (x64)", "x86\\Trial Game", "instant");
    w.install("lm64", "Other", "Other Program", "pf\\Other Program", "instant");
    let place = w.d.join("x86\\Trial Game");
    let service = place.join("service.exe").to_string_lossy().into_owned();

    w.file("me\\AppData\\Local\\Trial Game\\cache.bin");
    w.file("me\\AppData\\Roaming\\Sample Software\\Trial-Game\\Saves\\1.dat");
    w.file("me\\AppData\\LocalLow\\Sample Software\\Trial Game\\setting.txt");
    w.file("data\\TrialGame\\log.txt");
    let menu = "me\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs";
    std::fs::create_dir_all(w.d.join(menu).join("Trial")).unwrap();
    write_shortcut(&w.d.join(menu).join("Trial\\Trial Game.lnk"), &place.join("game.exe"));
    write_shortcut(&w.d.join("shared\\Desktop\\Trial Game.lnk"), &place.join("game.exe"));
    std::fs::write(
        w.d.join("me\\Desktop\\Play.url"),
        format!("[InternetShortcut]\r\nURL=x://1\r\nIconFile={}\r\n", place.join("a.ico").display()),
    )
    .unwrap();
    w.value("user\\SOFTWARE\\Sample Software\\Trial Game", "Language", "tr");
    w.value("lm32\\SOFTWARE\\TrialGame\\Sub", "", "default");
    w.value("lm64\\SOFTWARE\\Classes\\trialgame\\shell\\open\\command", "", &format!("\"{service}\" \"%1\""));
    w.value("lm64\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\game.exe", "", &service);

    let class = "user\\SOFTWARE\\Classes";
    w.value(&format!("{class}\\Directory\\shell"), "", "open");
    w.value(&format!("{class}\\Directory\\shell\\open\\command"), "", &format!("\"{service}\" \"%1\""));
    w.value(&format!("{class}\\Directory\\shell\\other\\command"), "", "\"C:\\other.exe\" \"%1\"");
    w.value(&format!("{class}\\mixed\\shell\\open\\command"), "", "\"C:\\other.exe\" \"%1\"");
    w.value(&format!("{class}\\mixed\\shell\\trial\\command"), "", &format!("\"{service}\" \"%1\""));
    for u in ["a", "b", "c", "d", "e"] {
        w.value(&format!("{class}\\TrialGame.{u}\\shell\\open\\command"), "", &format!("\"{service}\" \"%1\""));
    }

    let extra = format!("lm64\\{UNINSTALL}TrialAddon");
    w.value(&extra, "DisplayName", "Trial Addon Pack");
    w.value(&extra, "UninstallString", &format!("\"{}\"", place.join("absent.exe").display()));
    w.value("user\\Software\\Microsoft\\Windows\\CurrentVersion\\Run", "Trial", &format!("{service} -silent"));
    w.value("user\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run", "Trial", "x");
    w.value("lm64\\SYSTEM\\CurrentControlSet\\Services\\TrialService", "ImagePath", &format!("\\??\\{service}"));
    let firewall = "lm64\\SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\FirewallRules";
    for a in ["1", "2"] {
        w.value(firewall, a, &format!("v2.33|Action=Allow|App={service}|Name=Trial|"));
    }

    let someone_else = [
        "me\\AppData\\Local\\Trial Game 2\\x",
        "me\\AppData\\Local\\Trial\\x",
        "me\\AppData\\Roaming\\Sample Software\\Other\\x",
        "me\\Documents\\Trial Game\\thesis.docx",
        "pf\\Other Program\\x",
    ]
    .map(|y| w.file(y));
    write_shortcut(&w.d.join(menu).join("Other.lnk"), &w.d.join("pf\\Other Program\\x"));
    w.value("user\\Software\\Microsoft\\Windows\\CurrentVersion\\Run", "Other", "C:\\other.exe");
    w.value("user\\SOFTWARE\\Sample Software\\Other", "x", "1");
    w.value("lm64\\SYSTEM\\CurrentControlSet\\Services\\OtherService", "ImagePath", "C:\\Windows\\x.exe");
    w.value(firewall, "3", "v2.33|App=C:\\other.exe|");

    let trace = w.trace(&id);
    r.check(Trace::parse(&trace.json()).as_ref() == Some(&trace), "a trace is written and read back");
    Key::hkcu().delete_branch(&format!("{}\\lm32\\{UNINSTALL}TrialGame", w.k)).unwrap();
    let l = leftovers::lookup(&trace, &w.o);
    let tally = |b: usize| l.iter().filter(|a| a.section() == b).count();
    for a in &l {
        r.write(format!(
            "    {} {} | {} | {}",
            if a.selected { "[x]" } else { "[ ]" },
            a.name.replace(&*w.d.to_string_lossy(), "~"),
            a.sub,
            if a.admin { "admin" } else { "" }
        ));
    }
    r.check(
        (tally(0), tally(1), tally(2), tally(3)) == (5, 3, 8, 4),
        format!("every leftover is found: {:?}", (tally(0), tally(1), tally(2), tally(3))),
    );
    let unselected: Vec<&str> = l.iter().filter(|a| !a.selected).map(|a| a.sub.as_str()).collect();
    r.check(
        unselected.len() == 2
            && unselected.iter().any(|a| a.contains("Saves"))
            && unselected.iter().any(|a| a.contains("your game saves")),
        format!("saved games are not preselected: {unselected:?}"),
    );
    let entire = l.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join("\n");
    r.check(
        !entire.contains("Documents") && !entire.contains("Other") && !entire.contains("Trial Game 2"),
        "Documents and other programs' files are not listed",
    );
    r.check(
        l.iter().filter(|a| a.admin).count() == 10,
        format!("items needing an administrator are separate: {}", l.iter().filter(|a| a.admin).count()),
    );

    let mut event = vec![];
    let request = serde_json::json!({ "trace": trace.json(), "select": [format!("d:{}", w.d.join("pf\\Other Program").display()), format!("d:{}", w.d.join("me\\Documents\\Trial Game").display()), "h:OtherService", "k:HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft"] });
    leftovers::delete_chosen(&request, &w.o, &mut |t, id, m| event.push(format!("{t} {id} {m}")));
    r.check(
        someone_else.iter().all(|y| y.exists())
            && w.tools.borrow().is_empty()
            && event.last().is_some_and(|o| o.contains("0|0||")),
        format!("a request that was not listed is rejected: {:?}", event.last()),
    );

    let direction: Vec<String> = l.iter().filter(|a| a.selected && a.admin).map(Leftover::key_id).collect();
    event.clear();
    leftovers::delete_chosen(
        &serde_json::json!({ "trace": trace.json(), "select": direction }),
        &w.o,
        &mut |t, id, m| event.push(format!("{t} {id} {m}")),
    );
    r.check(
        event.last().is_some_and(|o| o.starts_with("A ") && o.contains("|10|") && o.ends_with('|')),
        format!("the administrator part deleted 10 items: {:?}", event.last()),
    );
    let user: Vec<Leftover> = l.iter().filter(|a| a.selected && !a.admin).cloned().collect();
    event.clear();
    leftovers::delete(&trace, &user, &w.o, &mut |t, id, m| event.push(format!("{t} {id} {m}")));
    r.check(
        event.last().is_some_and(|o| o.contains(&format!("|{}|", user.len())) && o.ends_with('|')),
        format!("the remaining {} items are deleted: {:?}", user.len(), event.last()),
    );
    r.check(
        !place.exists()
            && !w.d.join("data\\TrialGame").exists()
            && !w.d.join("me\\AppData\\Local\\Trial Game").exists()
            && !w.d.join(menu).join("Trial").exists(),
        "the folders and the emptied menu folder are gone",
    );
    r.check(
        w.d.join("me\\AppData\\Roaming\\Sample Software\\Trial-Game\\Saves\\1.dat").exists(),
        "unselected saves are still there",
    );
    r.check(
        someone_else.iter().all(|y| y.exists()) && w.d.join(menu).join("Other.lnk").exists(),
        "other programs' files are still there",
    );
    r.check(
        !w.exists("user\\SOFTWARE\\Sample Software\\Trial Game")
            && w.exists("user\\SOFTWARE\\Sample Software\\Other")
            && !w.exists("lm32\\SOFTWARE\\TrialGame")
            && !w.exists("lm64\\SOFTWARE\\Classes\\trialgame")
            && w.exists("lm64\\SOFTWARE\\Classes"),
        "only its own keys are gone",
    );
    let dir = Key::hkcu().look(&format!("{}\\{class}\\Directory\\shell", w.k)).unwrap();
    r.check(
        dir.subkeys() == ["other"]
            && dir.s("").is_none()
            && w.exists(&format!("{class}\\mixed\\shell\\open"))
            && !w.exists(&format!("{class}\\mixed\\shell\\trial"))
            && !w.exists(&format!("{class}\\TrialGame.c")),
        format!("shared classes only lose its own verb: {:?}", dir.subkeys()),
    );
    r.check(!w.exists(&extra), "the dead entry of its add-on is cleared");
    let run = w.o.user.as_ref().unwrap().look("Software\\Microsoft\\Windows\\CurrentVersion\\Run").unwrap().names();
    r.check(run == ["Other"], format!("only its startup entry is gone: {run:?}"));
    let ar = w.tools.borrow().join(" / ");
    r.check(
        ar.contains("sc.exe delete \"TrialService\"")
            && ar.contains("schtasks.exe /Delete /F /TN \"\\Trial Game Update\"")
            && ar.contains("netsh.exe advfirewall firewall delete rule name=all program=")
            && !ar.contains("Other"),
        format!("service, task and firewall commands are right: {ar}"),
    );
    let backups: Vec<String> = std::fs::read_dir(&w.o.backup)
        .unwrap()
        .flatten()
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .collect();
    r.check(
        backups.len() == 2 && backups.iter().all(|y| y.ends_with(".reg")),
        format!("both parts made a backup: {backups:?}"),
    );

    w.file("me\\AppData\\Local\\Outer\\Inner\\a");
    let inner = |y: &str| Leftover {
        what: What::Folder(w.d.join(y)),
        name: y.into(),
        sub: String::new(),
        warning: false,
        selected: true,
        size: 1,
        admin: false,
    };
    event.clear();
    leftovers::delete(
        &trace,
        &[inner("me\\AppData\\Local\\Outer"), inner("me\\AppData\\Local\\Outer\\Inner")],
        &w.o,
        &mut |t, id, m| event.push(format!("{t} {id} {m}")),
    );
    r.check(
        event.last().is_some_and(|o| o.contains("1|1||") && o.ends_with('|')),
        format!("nested folders are one deletion: {:?}", event.last()),
    );
}

fn similar(r: &mut Report, folder: &Path) {
    let w = World::fresh(folder, "similar");
    let decode = |l: &[Leftover]| {
        l.iter()
            .map(|a| format!("{}{}", if a.selected { "+" } else { "-" }, a.name.rsplit('\\').next().unwrap()))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let py =
        w.install("user", "{1}", "Pyton 3.14 (64-bit)", "me\\AppData\\Local\\Programs\\Pyton\\Pyton314", "instant");
    w.install("user", "{2}", "Pyton Launcher", "me\\AppData\\Local\\Programs\\Pyton\\Launcher", "instant");
    w.file("me\\AppData\\Roaming\\Pyton\\package.txt");
    let l = leftovers::lookup(&w.trace(&py), &w.o);
    r.check(
        l.iter().any(|a| a.name.ends_with("Pyton314") && a.selected)
            && l.iter().any(|a| a.name.ends_with("Roaming\\Pyton") && !a.selected && a.sub.contains("Pyton Launcher"))
            && !l.iter().any(|a| a.name.ends_with("Programs\\Pyton")),
        format!("a possibly shared folder is unticked, one holding others is not listed: {}", decode(&l)),
    );

    let a = w.install("user", "Diskord", "Diskord", "me\\AppData\\Local\\Diskord", "instant");
    w.install("user", "DiskordCanary", "Diskord Canary", "me\\AppData\\Local\\DiskordCanary", "instant");
    w.file("me\\AppData\\Roaming\\diskord\\x");
    w.file("me\\AppData\\Roaming\\diskordcanary\\x");
    let l = leftovers::lookup(&w.trace(&a), &w.o);
    r.check(
        l.iter().filter(|a| a.section() == 0 && a.selected).count() == 2
            && !l.iter().any(|a| a.name.to_lowercase().contains("canary")),
        format!("the other edition is untouched: {}", decode(&l)),
    );

    w.file("tools\\Portable\\other program.exe");
    let k = w.install("user", "Single", "Single File", "tools\\Portable", "instant");
    write_shortcut(&w.d.join("me\\Desktop\\Other.lnk"), &w.d.join("tools\\Portable\\other program.exe"));
    let l = leftovers::lookup(&w.trace(&k), &w.o);
    r.check(
        l.iter().any(|a| a.name.ends_with("Portable") && !a.selected && a.warning)
            && !l.iter().any(|a| matches!(a.what, What::Shortcut(_))),
        format!("a folder that does not look like the program is unticked: {}", decode(&l)),
    );

    let main_area = w.install("lm32", "Wolves", "Wolves", "x86\\Wolves", "instant");
    let extra = w.install("user", "Wolves_addon", "Cursed Forge", "x86\\Wolves", "instant");
    w.file("data\\Wolves\\x");
    r.check(
        w.run_scan().iter().any(|p| p.id == main_area && p.breaks.contains("Cursed"))
            && w.run_scan().iter().any(|p| p.id == extra && p.breaks.is_empty()),
        "an add-on in the same folder depends on the main program",
    );
    let l = leftovers::lookup(&w.trace(&extra), &w.o);
    r.check(
        !l.iter().any(|a| a.section() == 0),
        format!("removing the add-on does not list the main program's folders: {}", decode(&l)),
    );

    let g = w.install("user", "Signal", "Signal 8.1", "me\\AppData\\Local\\Programs\\signal-desktop", "instant");
    w.file("me\\AppData\\Roaming\\Signal\\sql\\db.sqlite");
    let l = leftovers::lookup(&w.trace(&g), &w.o);
    r.check(
        l.iter().any(|a| a.name.ends_with("Roaming\\Signal") && !a.selected)
            && l.iter().any(|a| a.name.ends_with("signal-desktop") && a.selected),
        format!("chat history is unticked: {}", decode(&l)),
    );

    let t = w.install("user", "Acme Surfer", "Surfer", "me\\AppData\\Local\\Acme\\Surfer\\Application", "instant");
    w.file("me\\AppData\\Local\\Acme\\Surfer\\User Data\\Default\\Bookmarks");
    let l = leftovers::lookup(&w.trace(&t), &w.o);
    r.check(
        l.iter().any(|a| a.name.ends_with("Acme\\Surfer") && !a.selected && a.sub.contains("User Data"))
            && l.iter().any(|a| a.name.ends_with("Application") && a.selected),
        format!("bookmarks are unticked, the program folder is ticked: {}", decode(&l)),
    );
}

fn backup(r: &mut Report, folder: &Path) {
    let w = World::fresh(folder, "backup");
    let mut o = w.o;
    o.user = Some(Key::hkcu());
    let y = "SOFTWARE\\RustDebloatTestInstalled\\undo";
    let k = Key::hkcu().make(&format!("{y}\\Sub \"quoted\"")).unwrap();
    let all = [
        ("", RegValue::string(SZ, "default \u{131}\u{11f}\u{15f}")),
        ("path\\\"x\"", RegValue::string(SZ, "C:\\a \"b\"\\")),
        ("many lines", RegValue::string(SZ, "a\r\nb")),
        ("expand", RegValue::string(EXPAND_SZ, "%TEMP%\\x")),
        ("number", RegValue::dword(4_000_000_001)),
        ("large", RegValue::qword(1 << 40)),
        ("multiple", RegValue::multi(&["one".into(), "two".into()])),
        ("binary", RegValue { reg_type: BINARY, bytes: (0..=255).collect() }),
    ];
    for (a, d) in &all {
        k.write(a, d).unwrap();
    }
    drop(k);
    let a = Leftover {
        what: What::Key(RootKey::CurrentUser, y.into()),
        name: "undo".into(),
        sub: String::new(),
        warning: false,
        selected: true,
        size: 0,
        admin: false,
    };
    let mut m = String::new();
    leftovers::delete(&Trace { name: "Undo: go/1".into(), ..Default::default() }, &[a], &o, &mut |_, _, x| {
        m = x.into()
    });
    let file = m.split('|').nth(2).unwrap_or("").to_string();
    r.check(
        Key::hkcu().look(y).is_none() && Path::new(&file).is_file(),
        format!("the key is deleted, its backup is {file}"),
    );
    let c = command::run("reg.exe", &format!("import \"{file}\""), 20, None);
    let g = Key::hkcu().look(&format!("{y}\\Sub \"quoted\""));
    let same = g.is_some_and(|g| {
        all.iter()
            .all(|(a, d)| g.value(a).ok().flatten().is_some_and(|x| x.reg_type == d.reg_type && x.bytes == d.bytes))
    });
    r.check(same, format!("Windows' own tool restores the backup exactly {:?}", c.map(|x| x.0)));
}

fn bounds(r: &mut Report, folder: &Path) {
    let o = Env::real(None);
    let s = Limits::new(&o);
    let p = |y: &Path, a: &str| if a.is_empty() { y.to_path_buf() } else { y.join(a) };
    let forbidden = [
        PathBuf::from("C:\\"),
        "C:".into(),
        "\\\\server\\share\\x".into(),
        "relative\\path".into(),
        PathBuf::new(),
        p(&o.win, ""),
        p(&o.win, "System32"),
        p(&o.win, "Temp\\x"),
        p(&o.pf, ""),
        p(&o.x86, ""),
        p(&o.pf, "WindowsApps\\x"),
        p(&o.pf, "Windows Defender"),
        p(&o.pf, "Common Files"),
        p(&o.pf, "..\\Windows"),
        p(&o.program_data, ""),
        p(&o.program_data, "Microsoft"),
        p(&o.program_data, "Microsoft\\Windows"),
        p(&o.program_data, "Package Cache\\x"),
        p(&o.profile, ""),
        p(o.profile.parent().unwrap(), ""),
        p(&o.profile, "AppData"),
        p(&o.profile, "Documents"),
        p(&o.profile, "Documents\\Game"),
        p(&o.desktop, "x"),
        p(&o.profile, "Downloads\\x"),
        p(&o.local, ""),
        p(&o.local, "Programs"),
        p(&o.local, "Microsoft\\x"),
        p(&o.local, "Packages\\x"),
        p(&o.roaming, ""),
        p(&o.roaming, "Microsoft\\Windows"),
        p(&o.local_low, ""),
        PathBuf::from(exe_path()).parent().unwrap().into(),
    ];
    let elapsed: Vec<_> = forbidden.iter().filter(|y| s.safe(y)).collect();
    r.check(
        elapsed.is_empty(),
        format!("{} system and personal folders can never be deleted {elapsed:?}", forbidden.len()),
    );
    let allowed = [
        p(&o.x86, "Steam"),
        p(&o.local, "Discord"),
        p(&o.local, "Programs\\Kiro"),
        p(&o.program_data, "Steam"),
        "D:\\Games\\X".into(),
        "C:\\Riot Games\\League of Legends".into(),
        p(&o.pf, "Common Files\\Steam"),
    ];
    let stuck: Vec<_> = allowed.iter().filter(|y| !s.safe(y)).collect();
    r.check(stuck.is_empty(), format!("program folders are not blocked {stuck:?}"));
    moved(r);
    unknown(r, folder);
    let (target, link) = (folder.join("target"), folder.join("link"));
    std::fs::create_dir_all(&target).unwrap();
    let _ = command::run("cmd.exe", &format!("/c mklink /J \"{}\" \"{}\"", link.display(), target.display()), 10, None);
    r.check(link.exists() && !s.safe(&link) && s.safe(&target), "a linked folder is not deleted");
    let _ = std::fs::remove_dir(&link);
}

fn unknown(r: &mut Report, folder: &Path) {
    let y = folder.join("unknown\\Trial");
    std::fs::create_dir_all(&y).unwrap();
    let trash = |_: &[PathBuf]| -> Res<()> { panic!("something was deleted") };
    let mut o = Env { trash: Box::new(trash), ..Env::real(None) };
    r.check(o.personal_known().is_ok() && Limits::new(&o).safe(&y), "with known personal folders cleanup works");
    o.personal[1] = PathBuf::new();
    let a = Leftover {
        what: What::Folder(y.clone()),
        name: "Trial".into(),
        sub: String::new(),
        warning: false,
        selected: true,
        size: 0,
        admin: false,
    };
    let mut event = vec![];
    let trace = Trace { name: "Trial".into(), place: y.clone(), ..Default::default() };
    leftovers::delete(&trace, &[a], &o, &mut |t, _, m| event.push(format!("{t} {m}")));
    let stopped = event.len() == 2 && event[1].starts_with("H Windows didn't say");
    r.check(stopped && y.is_dir(), format!("when one of them is unknown nothing is deleted: {event:?}"));
    let s = Limits::new(&o);
    r.check(!s.safe(&y) && !s.safe(Path::new("D:\\Games\\X")), "and no folder counts as safe");
    r.check(leftovers::lookup(&trace, &o).iter().all(|a| !matches!(a.what, What::Folder(_))), "none is offered either");
}

fn moved(r: &mut Report) {
    let mut o = Env::real(None);
    o.personal = vec!["D:\\Files\\Documents".into()];
    o.desktop = "D:\\Files\\Desktop".into();
    let s = Limits::new(&o);
    let users = o.profile.parent().unwrap().to_path_buf();
    let own = [
        "Documents",
        "Documents\\Game",
        "Downloads\\x",
        "Desktop\\x",
        "Pictures\\x",
        "Saved Games\\x",
        "OneDrive\\x",
        "OneDrive - School\\Documents\\x",
        "Dropbox\\x",
    ];
    let others = [
        "Somebody",
        "Somebody\\Documents\\x",
        "Somebody\\AppData",
        "Somebody\\AppData\\Local",
        "Public\\Documents\\x",
        "Public\\Downloads",
    ];
    let mut l: Vec<PathBuf> = own.iter().map(|a| o.profile.join(a)).collect();
    l.extend(others.iter().map(|a| users.join(a)));
    l.push("D:\\Files\\Documents\\x".into());
    let open: Vec<_> = l.iter().filter(|y| s.safe(y)).collect();
    r.check(open.is_empty(), format!("personal folders stay protected when Windows has them elsewhere {open:?}"));
    let l = [o.profile.join(".tool"), users.join("Somebody\\AppData\\Local\\Discord")];
    r.check(l.iter().all(|y| s.safe(y)), "program folders inside a profile are not blocked");
    o.profile = "D:\\Somebody".into();
    let s = Limits::new(&o);
    r.check(
        s.safe(Path::new("D:\\Steam")) && !s.safe(Path::new("D:\\Somebody\\Music\\x")),
        "a profile right under a drive doesn't block the whole drive",
    );
    let gone = GUID::from_u128(0x2c36c0aa_5812_4b87_bfd0_4cd0dfb19b39);
    r.check(folder(&gone).is_absolute(), format!("a known folder has a path: {}", folder(&gone).display()));
}

pub fn look(r: &mut Report) {
    let sw = Instant::now();
    let l = installed::run_scan(&Env::real(None));
    r.write(format!("scan {} ms, {} programs", sw.elapsed().as_millis(), l.len()));
    for p in &l {
        let m = p.desktop.as_ref().unwrap();
        r.write(format!(
            "  {} | {} | risk {} | {} | place={} | {} {} | icon={} {}{}{}",
            p.name,
            p.desc,
            p.risk,
            p.breaks,
            m.place.display(),
            m.exe,
            m.arg,
            m.icon,
            if m.lost { "LOST" } else { "" },
            if m.silent { "silent" } else { "" },
            if p.admin { "admin" } else { "" }
        ));
    }
    r.check(l.iter().all(|p| installed::parse(&p.id).is_some()), "ids resolve back");
    let order = std::sync::Mutex::new(l.iter().map(|p| Trace::new(p.desktop.as_ref().unwrap())).collect::<Vec<_>>());
    let leaving = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                com();
                let o = Env::real(None);
                loop {
                    let Some(trace) = order.lock().unwrap().pop() else { return };
                    let sw = Instant::now();
                    let a = leftovers::lookup(&trace, &o);
                    leaving.lock().unwrap().push((trace, a, sw.elapsed().as_millis()));
                }
            });
        }
    });
    let mut leaving = leaving.into_inner().unwrap();
    leaving.sort_by(|a, b| a.0.name.cmp(&b.0.name));
    for (trace, a, ms) in &leaving {
        r.write(format!("== {} ({ms} ms)", trace.name));
        for a in a {
            r.write(format!(
                "    {} {} | {} | {}{}",
                if a.selected { "[x]" } else { "[ ]" },
                a.name,
                a.sub,
                crate::cleanup::format_size(a.size),
                if a.admin { " | admin" } else { "" }
            ));
        }
    }
    let _ = (programs::UNINSTALL, admin::running_exes().len());
}
