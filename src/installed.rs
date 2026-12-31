use crate::common::*;
use crate::programs::{self, Env, Program, UNINSTALL, inside};
use crate::reg::Key;
use crate::{admin, c, cf, leftovers};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR};

pub const PREFIX: &str = "program:";

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum RootKey {
    #[default]
    Lm64,
    Lm32,
    CurrentUser,
}
impl RootKey {
    fn short(self) -> &'static str {
        match self {
            RootKey::Lm64 => "64",
            RootKey::Lm32 => "32",
            RootKey::CurrentUser => "cu",
        }
    }
    pub fn open(self, o: &Env) -> Option<&Key> {
        match self {
            RootKey::Lm64 => Some(&o.lm64),
            RootKey::Lm32 => Some(&o.lm32),
            RootKey::CurrentUser => o.user.as_ref(),
        }
    }

    pub fn whole(self, path: &str) -> String {
        let sub = path.split_once('\\').filter(|(b, _)| self == RootKey::Lm32 && equal(b, "SOFTWARE")).map(|(_, a)| a);
        match (self, sub) {
            (RootKey::CurrentUser, _) => format!("HKEY_CURRENT_USER\\{path}"),
            (_, Some(a)) => format!("HKEY_LOCAL_MACHINE\\SOFTWARE\\WOW6432Node\\{a}"),
            _ => format!("HKEY_LOCAL_MACHINE\\{path}"),
        }
    }
}

pub fn parse(id: &str) -> Option<(RootKey, &str)> {
    let (k, a) = id.strip_prefix(PREFIX)?.split_once(':')?;
    let root = [RootKey::Lm64, RootKey::Lm32, RootKey::CurrentUser].into_iter().find(|x| x.short() == k)?;
    (!a.is_empty() && !a.contains(['\\', '/'])).then_some((root, a))
}

#[derive(Clone, Default, Debug)]
pub struct Installed {
    pub id: String,
    pub root: RootKey,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub date: String,
    pub place: PathBuf,
    pub exe: String,
    pub arg: String,
    pub icon: String,
    pub size: u64,
    pub silent: bool,
    pub lost: bool,
    pub hidden: bool,
    pub system: bool,
}
impl Installed {
    fn address(&self) -> bool {
        self.arg.contains("://")
    }
    pub fn steam_game(&self) -> bool {
        self.id.contains(":Steam App ")
    }
}

fn protected(key: &str, name: &str) -> bool {
    ["Microsoft Edge", "Microsoft EdgeWebView", "Microsoft Edge Update", "OneDriveSetup.exe"]
        .iter()
        .any(|k| equal(k, key))
        || key.to_lowercase().ends_with(".sdb")
        || name.contains("Update Health Tools")
}

fn guid(s: &str) -> Option<&str> {
    let s = &s[s.find('{')?..];
    let s = &s[..=s.find('}')?];
    (s.len() == 38
        && s[1..37]
            .bytes()
            .enumerate()
            .all(|(i, b)| if [8, 13, 18, 23].contains(&i) { b == b'-' } else { b.is_ascii_hexdigit() }))
    .then_some(s)
}

fn split_command(o: &Env, command: &str) -> (String, String) {
    let k = expand_env(command.trim());
    if let Some(r) = k.strip_prefix('"') {
        return r.split_once('"').map(|(e, a)| (e.replace("\\\\", "\\"), a.trim().into())).unwrap_or_default();
    }
    let lower = k.to_ascii_lowercase();
    let endings: Vec<usize> = lower.match_indices(".exe").map(|(i, _)| i + 4).collect();
    if let Some(n) = endings.iter().find(|n| k.is_char_boundary(**n) && is_file(&k[..**n])).or(endings.first()) {
        let (exe, arg) = (&k[..*n], k[*n..].trim());

        let exe = if exe.contains('\\') {
            exe.to_string()
        } else {
            o.win.join("System32").join(exe).to_string_lossy().into_owned()
        };
        return (exe, arg.into());
    }
    let (first, arg) = k.split_once(' ').unwrap_or((&k, ""));
    if first.is_empty() || first.contains(['\\', '/', ':']) {
        return Default::default();
    }
    if equal(first, "winget") {
        return (
            o.local.join("Microsoft\\WindowsApps\\winget.exe").to_string_lossy().into(),
            format!("{arg} --silent --disable-interactivity --accept-source-agreements"),
        );
    }
    (o.win.join("System32").join(format!("{first}.exe")).to_string_lossy().into(), arg.trim().into())
}

fn clean_path(s: &str) -> PathBuf {
    let s = expand_env(s.trim().trim_matches('"')).replace('/', "\\");
    let t = s.trim_end_matches('\\');
    PathBuf::from(if t.ends_with(':') { &s } else { t })
}

pub fn generic_folder(name: &str) -> bool {
    [
        "application",
        "app",
        "bin",
        "bin64",
        "x64",
        "x86",
        "win64",
        "uninstall",
        "uninstaller",
        "uninst",
        "_uninst",
        "setup",
        "installer",
        "install",
        "program",
        "current",
        "live",
    ]
    .contains(&name.to_lowercase().as_str())
}

fn find_place(o: &Env, limits: &leftovers::Limits, recorded: &str, exe: &str, icon: &str) -> PathBuf {
    let fits = |y: &Path| is_folder(y) && limits.safe(y);
    let y = clean_path(recorded);
    if fits(&y) {
        return y;
    }
    for f in [exe, icon.rsplit_once(',').map(|x| x.0).unwrap_or(icon)] {
        let f = Path::new(f);
        if !f.is_absolute() || inside(&f.to_string_lossy(), &o.win) {
            continue;
        }
        let mut k = f.parent();
        while let Some(y) = k.filter(|y| y.file_name().is_some_and(|a| generic_folder(&a.to_string_lossy()))) {
            k = y.parent();
        }
        if let Some(y) = k.filter(|y| fits(y)) {
            return y.into();
        }
    }
    PathBuf::new()
}

fn packaged(g: &str) -> String {
    let h: Vec<char> = g.chars().filter(|c| c.is_ascii_hexdigit()).map(|c| c.to_ascii_uppercase()).collect();
    let mut s = String::new();
    for (b, n) in [(0, 8), (8, 4), (12, 4)] {
        s.extend(h[b..b + n].iter().rev());
    }
    for c in h[16..].chunks(2) {
        s.extend(c.iter().rev());
    }
    s
}

fn find_icon(o: &Env, recorded: &str, msi: Option<&str>, place: &Path, exe: &str) -> String {
    let s = expand_env(recorded.trim()).replace('"', "");
    if !s.is_empty() {
        return s;
    }
    if let Some(g) = msi {
        let p = packaged(g);
        let user = o.user.as_ref().and_then(|k| k.look(&format!("Software\\Microsoft\\Installer\\Products\\{p}")));
        return o
            .lm64
            .look(&format!("SOFTWARE\\Classes\\Installer\\Products\\{p}"))
            .or(user)
            .and_then(|k| k.s("ProductIcon"))
            .map(|s| expand_env(&s))
            .unwrap_or_default();
    }

    let name = place
        .file_name()
        .map(|a| place.join(format!("{}.exe", a.to_string_lossy())))
        .map(|y| y.to_string_lossy().into_owned());
    name.filter(|y| is_file(y)).unwrap_or(exe.into())
}

fn read(o: &Env, limits: &leftovers::Limits, root: RootKey, key: &str, k: &Key) -> Option<Installed> {
    let s = |name: &str| k.s(name).map(|x| x.trim().to_string()).unwrap_or_default();
    let name = s("DisplayName");
    if name.is_empty() {
        return None;
    }
    let (normal, silent_form) = (s("UninstallString"), s("QuietUninstallString"));
    let msi = guid(key)
        .filter(|g| *g == key && k.n("WindowsInstaller") == Some(1))
        .or_else(|| guid(&normal).filter(|_| normal.to_lowercase().contains("msiexec")));
    let mut hidden = k.n("SystemComponent") == Some(1) || k.n("NoRemove") == Some(1) || !s("ParentKeyName").is_empty();
    hidden |= equal(key, crate::setup::NAME);
    hidden |= ["update", "hotfix", "security update", "servicepack"]
        .contains(&s("ReleaseType").to_lowercase().as_str())
        || protected(key, &name);
    let (exe, arg, silent) = match msi {
        Some(g) => {
            (o.win.join("System32\\msiexec.exe").to_string_lossy().into_owned(), format!("/x{g} /qb /norestart"), true)
        }
        None if !silent_form.is_empty() => {
            let (e, a) = split_command(o, &silent_form);
            (e, a, true)
        }
        None => {
            let (e, a) = split_command(o, &normal);
            let silent = a.contains("--silent");
            (e, a, silent)
        }
    };
    hidden |= exe.is_empty();
    let icon = s("DisplayIcon");
    let place =
        find_place(o, limits, &s("InstallLocation"), if msi.is_some() { "" } else { &exe }, icon.trim_matches('"'));
    let day = s("InstallDate");
    let date = if day.len() == 8 && day.bytes().all(|b| b.is_ascii_digit()) {
        format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..])
    } else {
        String::new()
    };
    Some(Installed {
        id: format!("{PREFIX}{}:{key}", root.short()),
        root,
        publisher: s("Publisher"),
        version: s("DisplayVersion"),
        date,
        icon: if hidden { String::new() } else { find_icon(o, &icon, msi, &place, &exe) },
        size: k.n("EstimatedSize").unwrap_or(0) as u64 * 1024,
        lost: is_missing(&exe),
        system: is_component(&name, &s("Publisher")),
        place,
        exe,
        arg,
        silent,
        hidden,
        name,
    })
}

fn is_driver(name: &str) -> bool {
    let a = name.to_lowercase();
    ["driver", "chipset", "amd software", "radeon software"].iter().any(|k| a.contains(k))
        && !["driver booster", "driver easy", "driver settings"].iter().any(|k| a.contains(k))
}
fn is_component(name: &str, publisher: &str) -> bool {
    let a = name.to_lowercase();
    let ms = publisher.to_lowercase().contains("microsoft")
        && ["visual c++", "runtime", "redistributable", ".net ", "gameinput", "xbox", "directx"]
            .iter()
            .any(|k| a.contains(k));
    ms || is_driver(name) || ["physx", "vulkan run time", "openal"].iter().any(|k| a.contains(k))
}

pub fn all(o: &Env) -> Vec<Installed> {
    let limits = leftovers::Limits::new(o);
    let mut l = vec![];
    for root in [RootKey::Lm64, RootKey::Lm32, RootKey::CurrentUser] {
        let Some(k) = root.open(o).and_then(|k| k.look(UNINSTALL.trim_end_matches('\\'))) else { continue };
        l.extend(k.subkeys().iter().filter_map(|a| read(o, &limits, root, a, &k.look(a)?)));
    }
    l
}

fn steam_games(place: &Path) -> usize {
    if !answers(place) {
        return 0;
    }
    std::fs::read_dir(place.join("steamapps"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| {
            let a = f.file_name().to_string_lossy().to_lowercase();
            a.starts_with("appmanifest_") && a != "appmanifest_228980.acf"
        })
        .count()
}

pub fn run_scan(o: &Env) -> Vec<Program> {
    let l: Vec<Installed> = all(o).into_iter().filter(|p| !p.hidden).collect();
    l.iter()
        .map(|p| {
            let owner_of = |x: &Installed| x.place.file_name().is_some_and(|a| leftovers::normalize(&a.to_string_lossy()) == leftovers::program_name(&x.name));
            let dependents: Vec<&str> = l.iter().filter(|x| x.id != p.id && !p.place.as_os_str().is_empty() && (x.place != p.place || owner_of(p) && !owner_of(x)) && !x.steam_game() && inside(&x.exe, &p.place)).map(|x| x.name.trim()).collect();
            let game = if p.id.ends_with(":Steam") { steam_games(&p.place) } else { 0 };
            let anti_cheat = ["vanguard", "easyanticheat", "battleye", "faceit"].iter().any(|k| p.name.to_lowercase().contains(k));
            let (risk, mut breaks) = match () {
                _ if game > 0 => (2, cf!("Steam's uninstaller also deletes the {0} installed game. Saves not in the cloud go with it.|Steam's uninstaller also deletes the {0} installed games. Saves not in the cloud go with them.", game)),
                _ if is_driver(&p.name) => (2, c!("Driver. If you remove it, its hardware may not work properly.").into()),
                _ if p.system => (1, c!("Games and other programs rely on this, some may stop opening if you remove it.").into()),
                _ if anti_cheat => (1, c!("Anti-cheat. Games that need it won't start without it.").into()),
                _ if !dependents.is_empty() => (1, cf!("Won't work without it: {0}.", dependents.join(", "))),
                _ => (0, String::new()),
            };
            if p.lost {
                breaks = format!("{} {breaks}", c!("Its uninstaller is gone. The files left behind are found and you're asked about them.")).trim_end().into();
            }
            let mut describe: Vec<&str> = vec![];
            if p.steam_game() {
                describe.push(c!("Steam game"));
            }
            describe.push(&p.publisher);
            if !p.name.contains(&p.version) {
                describe.push(&p.version);
            }
            describe.retain(|a| !a.is_empty());
            Program {
                id: p.id.clone(),
                name: p.name.trim().into(),
                desc: if describe.is_empty() { c!("No publisher given").into() } else { describe.join(", ") },
                breaks,
                exe: p.exe.clone(),
                arg: p.arg.clone(),
                icon: p.icon.clone(),
                blocker: None,
                risk,
                admin: p.root != RootKey::CurrentUser && !p.address(),
                folders: vec![],
                desktop: Some(Arc::new(p.clone())),
            }
        })
        .collect()
}

fn locate(id: &str, o: &Env) -> Option<Installed> {
    let (root, key) = parse(id)?;
    read(o, &leftovers::Limits::new(o), root, key, &root.open(o)?.look(&format!("{UNINSTALL}{key}"))?)
}
pub fn removing(id: &str, o: &Env) -> String {
    match locate(id, o) {
        Some(p) if p.silent || p.lost => cf!("Removing {0}", p.name.trim()),
        Some(p) => cf!("Removing {0}. If its own window opens, continue there.", p.name.trim()),
        None => cf!("Removing {0}", id),
    }
}

pub fn still_there(id: &str, o: &Env) -> bool {
    parse(id)
        .and_then(|(root, a)| root.open(o)?.look(&format!("{UNINSTALL}{a}"))?.s("DisplayName"))
        .is_some_and(|a| !a.trim().is_empty())
}

pub fn uninstall(id: &str, o: &Env) -> Res<String> {
    let p = locate(id, o).filter(|p| !p.hidden).ok_or(c!("The program no longer appears to be installed."))?;
    if p.lost {
        return Ok(c!("It had no uninstaller, leftovers were searched.").into());
    }
    match observe(&p, &|| !still_there(id, o), &|| (o.skip_wait)(id))? {
        Outcome::Gone(3010 | 1641) | Outcome::Standing(3010 | 1641) => Ok(c!("Fully gone after a restart.").into()),
        Outcome::Gone(_) => Ok(String::new()),
        Outcome::Standing(1602 | 1223) => Err(c!("You cancelled, the program is still installed.").into()),
        Outcome::Standing(k) => Err(cf!(
            "The uninstaller closed with code {0} but the program is still installed. If you didn't cancel, close the program and try again.",
            k
        )),
        Outcome::Skipped => Err(c!("You stopped waiting, the uninstaller may still be running.").into()),
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Gone(i32),
    Standing(i32),
    Skipped,
}

pub fn observe(p: &Installed, gone: &dyn Fn() -> bool, skip_wait: &dyn Fn() -> bool) -> Res<Outcome> {
    let hands_over = p.address() || admin::is_open(&p.exe);
    let mut others: HashSet<u32> = admin::process_tree().into_iter().map(|p| p.0).collect();
    let hidden = programs::own_name(&p.exe) == "winget.exe";
    let (exe, arg) = (HSTRING::from(p.exe.as_str()), HSTRING::from(p.arg.as_str()));
    let folder = HSTRING::from(Path::new(&p.exe).parent().unwrap_or(Path::new("")));
    let mut b = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(arg.as_ptr()),
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: if hidden { SW_HIDE.0 } else { SW_SHOWNORMAL.0 },
        ..Default::default()
    };
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        if let Err(e) = ShellExecuteExW(&mut b) {
            return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
                c!("Administrator permission wasn't given.").into()
            } else {
                e.message()
            });
        }
    }
    let root = unsafe { GetProcessId(b.hProcess) };
    let mut lineage: HashSet<u32> = [root].into_iter().filter(|p| *p != 0).collect();
    let mut code = None;
    let head = Instant::now();
    let (mut gone_at, mut calm) = (None::<Instant>, None::<Instant>);
    let last = loop {
        std::thread::sleep(Duration::from_millis(150));
        if code.is_none() && !b.hProcess.is_invalid() && unsafe { WaitForSingleObject(b.hProcess, 0) } == WAIT_OBJECT_0
        {
            let mut k = 0;
            let _ = unsafe { GetExitCodeProcess(b.hProcess, &mut k) };
            code = Some(k as i32);
        }
        let all = admin::process_tree();
        let alive: HashSet<u32> = all.iter().map(|p| p.0).collect();
        others.retain(|p| alive.contains(p));
        while all.iter().any(|(p, top)| lineage.contains(top) && !others.contains(p) && lineage.insert(*p)) {}
        let ongoing = all.iter().any(|(p, _)| lineage.contains(p) && !(*p == root && code.is_some()));
        let k = code.unwrap_or(0);
        if gone() {
            if !ongoing || gone_at.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(30) {
                break Outcome::Gone(k);
            }
            continue;
        }
        gone_at = None;
        if skip_wait() || head.elapsed() > Duration::from_secs(3600) {
            break Outcome::Skipped;
        }
        if ongoing {
            calm = None;
        } else if calm.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(5) && !hands_over {
            break Outcome::Standing(k);
        }
    };
    if !b.hProcess.is_invalid() {
        let _ = unsafe { CloseHandle(b.hProcess) };
    }
    Ok(last)
}
