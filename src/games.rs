use crate::common::*;
use crate::engine::{list, text_of};
use crate::reg::{Key, RegValue, SZ};
use crate::{admin, c, power, scan};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::*;
#[cfg(not(feature = "selftest"))]
use windows::Win32::UI::Shell::FOLDERID_LocalAppData;
use windows::Win32::UI::Shell::{FOLDERID_ProgramData, FOLDERID_Windows};
use windows::core::{PCSTR, w};

pub const PREFIX: &str = "game:";
const FAST_PLAN: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
const FOLDERS_SEEN: usize = 500;
const LEAST_RAM: u64 = 20 << 20;

#[cfg(not(feature = "selftest"))]
const CONFIGS: &str = "Software\\RustDebloat\\Games";
#[cfg(feature = "selftest")]
const CONFIGS: &str = "Software\\RustDebloatTestPrefs\\Games";

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub store: String,
    pub folder: PathBuf,
    pub exe: String,
    pub launch: String,
    pub argument: String,
}

impl Game {
    pub fn file(&self) -> String {
        Path::new(&self.exe).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

fn pairs(text: &str) -> Vec<(String, String)> {
    let pair = |s: &str| {
        let p: Vec<&str> = s.trim().split('"').collect();
        (p.len() >= 5).then(|| (p[1].to_lowercase(), p[3..p.len() - 1].join("\"").replace("\\\\", "\\")))
    };
    text.lines().filter_map(pair).collect()
}

fn of<'a>(l: &'a [(String, String)], name: &str) -> &'a str {
    l.iter().find(|p| p.0 == name).map(|p| p.1.as_str()).unwrap_or_default()
}

fn steam_folders() -> Vec<PathBuf> {
    let Some(home) = Key::hkcu().look("Software\\Valve\\Steam").and_then(|k| k.s("SteamPath")) else { return vec![] };
    let home = PathBuf::from(home.replace('/', "\\"));
    let text = std::fs::read_to_string(home.join("steamapps\\libraryfolders.vdf")).unwrap_or_default();
    let mut l: Vec<PathBuf> =
        pairs(&text).into_iter().filter(|p| p.0 == "path").map(|p| PathBuf::from(p.1).join("steamapps")).collect();
    if l.is_empty() {
        l.push(home.join("steamapps"));
    }
    l.retain(|k| files_in(k, "appmanifest_", ".acf").first().is_none_or(|f| answers(f)));
    l
}

pub fn steam_shaders() -> Vec<PathBuf> {
    steam_folders().into_iter().map(|y| y.join("shadercache")).filter(|y| is_folder(y)).collect()
}

fn files_in(k: &Path, start: &str, end: &str) -> Vec<PathBuf> {
    if !answers(k) {
        return vec![];
    }
    let fits = |y: &PathBuf| {
        let name = y.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        name.starts_with(start) && name.ends_with(end)
    };
    std::fs::read_dir(k).into_iter().flatten().flatten().map(|f| f.path()).filter(fits).collect()
}

fn steam_game(text: &str, library: &Path) -> Option<Game> {
    let l = pairs(text);
    let (id, name, sub) = (of(&l, "appid"), of(&l, "name"), of(&l, "installdir"));
    let tool = ["steamworks", "proton", "steam linux", "redistributable"];
    let whole = of(&l, "stateflags").parse::<u32>().is_ok_and(|n| n & 4 != 0);
    let fits = id.bytes().all(|b| b.is_ascii_digit()) && !id.is_empty() && !name.is_empty() && !sub.is_empty();
    let real = !tool.iter().any(|t| name.to_lowercase().contains(t));
    (fits && whole && real).then(|| Game {
        id: format!("{PREFIX}steam:{id}"),
        name: name.into(),
        store: "Steam".into(),
        folder: library.join("common").join(sub),
        launch: format!("steam://rungameid/{id}"),
        ..Default::default()
    })
}

fn epic_folder() -> PathBuf {
    folder(&FOLDERID_ProgramData).join("Epic\\EpicGamesLauncher\\Data\\Manifests")
}

fn epic_game(text: &str) -> Option<Game> {
    let v: Value = serde_json::from_str(text).ok()?;
    let (app, name, place) = (text_of(&v, "AppName"), text_of(&v, "DisplayName"), text_of(&v, "InstallLocation"));
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    let game = list(&v, "AppCategories").iter().any(|c| c == "games");
    let parts = [text_of(&v, "CatalogNamespace"), text_of(&v, "CatalogItemId"), app.clone()];
    let address = if parts.iter().all(|p| plain(p)) { parts.join("%3A") } else { app.clone() };
    (game && plain(&app) && !name.is_empty() && !place.is_empty()).then(|| Game {
        id: format!("{PREFIX}epic:{app}"),
        name,
        store: "Epic Games".into(),
        exe: Path::new(&place).join(text_of(&v, "LaunchExecutable")).to_string_lossy().into_owned(),
        folder: place.into(),
        launch: format!("com.epicgames.launcher://apps/{address}?action=launch&silent=true"),
        ..Default::default()
    })
}

fn riot_game(id: &str, text: &str, client: &str) -> Option<Game> {
    let read = |name: &str| {
        let line = text.lines().find_map(|s| s.strip_prefix(name)?.strip_prefix(':'))?;
        Some(line.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty())
    };
    let (product, line) = id.rsplit_once('.')?;
    let place = read("product_install_full_path")?.replace('/', "\\");
    let name = read("shortcut_name").map(|s| s.trim_end_matches(".lnk").to_string()).unwrap_or(product.into());
    let plain = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    (plain(product) && plain(line) && !client.is_empty()).then(|| Game {
        id: format!("{PREFIX}riot:{product}"),
        name,
        store: "Riot Games".into(),
        folder: place.into(),
        launch: client.replace('/', "\\"),
        argument: format!("--launch-product={product} --launch-patchline={line}"),
        ..Default::default()
    })
}

fn riot() -> Vec<Game> {
    let home = folder(&FOLDERID_ProgramData).join("Riot Games");
    let read = |y: &Path| std::fs::read_to_string(y).ok();
    let v: Value =
        read(&home.join("RiotClientInstalls.json")).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let client = text_of(&v, "rc_default");
    let one = |k: PathBuf| {
        let id = k.file_name()?.to_string_lossy().into_owned();
        riot_game(&id, &read(&k.join(format!("{id}.product_settings.yaml")))?, &client)
    };
    let l = std::fs::read_dir(home.join("Metadata")).into_iter().flatten().flatten();
    l.map(|f| f.path()).filter_map(one).collect()
}

fn registry_games() -> Vec<Game> {
    let mut l = vec![];
    if let Some(all) = Key::hklm32().look("SOFTWARE\\GOG.com\\Games") {
        for id in all.subkeys() {
            let Some(k) = all.look(&id) else { continue };
            let read = |name: &str| k.s(name).unwrap_or_default();
            l.push(Game {
                id: format!("{PREFIX}gog:{id}"),
                name: read("gameName"),
                store: "GOG".into(),
                folder: read("path").into(),
                exe: read("exe"),
                launch: read("exe"),
                argument: read("launchParam"),
            });
        }
    }
    if let Some(all) = Key::hklm32().look("SOFTWARE\\Ubisoft\\Launcher\\Installs") {
        for id in all.subkeys() {
            let place = all.look(&id).and_then(|k| k.s("InstallDir")).unwrap_or_default().replace('/', "\\");
            let place = PathBuf::from(place.trim_end_matches('\\'));
            l.push(Game {
                id: format!("{PREFIX}ubisoft:{id}"),
                name: place.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                store: "Ubisoft".into(),
                folder: place,
                launch: format!("uplay://launch/{id}/0"),
                ..Default::default()
            });
        }
    }
    l
}

pub fn own_game(exe: &str) -> Option<Game> {
    let y = Path::new(exe);
    let is_exe = y.extension().is_some_and(|e| equal(&e.to_string_lossy(), "exe"));
    let folder = y.parent().filter(|p| p.parent().is_some())?;
    (is_exe && y.is_absolute()).then(|| Game {
        id: format!("{PREFIX}own:{}", exe.to_lowercase()),
        name: Some(scan::file_text(exe, "ProductName").unwrap_or_default())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| y.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        store: String::new(),
        folder: folder.into(),
        exe: exe.into(),
        launch: exe.into(),
        argument: String::new(),
    })
}

const HELPERS: [&str; 24] = [
    "unins",
    "crash",
    "setup",
    "install",
    "redist",
    "vcredist",
    "vc_",
    "dxsetup",
    "dotnet",
    "prereq",
    "anticheat",
    "battleye",
    "beservice",
    "easyanti",
    "report",
    "launcher",
    "updater",
    "helper",
    "webview",
    "cef",
    "overlay",
    "benchmark",
    "server",
    "tool",
];

fn main_exe(k: &Path) -> Option<String> {
    let (mut queue, mut next, mut best) = (vec![(k.to_path_buf(), 0)], 0, (0u64, None));
    while next < queue.len() && next < FOLDERS_SEEN {
        let (place, depth) = queue[next].clone();
        next += 1;
        for f in std::fs::read_dir(place).into_iter().flatten().flatten() {
            let Ok(m) = f.metadata() else { continue };
            let name = f.file_name().to_string_lossy().to_lowercase();
            if m.is_dir() && depth < 5 && !name.starts_with(['.', '_']) {
                queue.push((f.path(), depth + 1));
            } else if name.ends_with(".exe") && !HELPERS.iter().any(|h| name.contains(h)) && m.len() > best.0 {
                best = (m.len(), Some(f.path().to_string_lossy().into_owned()));
            }
        }
    }
    best.1
}

pub fn any() -> bool {
    steam_folders().iter().any(|k| {
        files_in(k, "appmanifest_", ".acf")
            .iter()
            .any(|f| std::fs::read_to_string(f).is_ok_and(|t| steam_game(&t, k).is_some()))
    }) || !files_in(&epic_folder(), "", ".item").is_empty()
        || !riot().is_empty()
        || !registry_games().is_empty()
}

#[cfg(feature = "selftest")]
pub static STAND_IN: std::sync::Mutex<Vec<Game>> = std::sync::Mutex::new(vec![]);

pub fn seek(own: &[String]) -> Vec<Game> {
    #[cfg(feature = "selftest")]
    return STAND_IN.lock().unwrap().iter().cloned().chain(own.iter().filter_map(|y| own_game(y))).collect();
    #[cfg(not(feature = "selftest"))]
    all(own)
}

pub fn all(own: &[String]) -> Vec<Game> {
    let read = |y: PathBuf| std::fs::read_to_string(y).ok();
    let mut l: Vec<Game> = vec![];
    for k in steam_folders() {
        l.extend(files_in(&k, "appmanifest_", ".acf").into_iter().filter_map(|y| steam_game(&read(y)?, &k)));
    }
    l.extend(files_in(&epic_folder(), "", ".item").into_iter().filter_map(|y| epic_game(&read(y)?)));
    l.extend(riot());
    l.extend(registry_games());
    l.extend(own.iter().filter_map(|y| own_game(y)));
    l.retain(|g| !g.name.is_empty() && is_folder(&g.folder));
    for g in &mut l {
        if g.exe.is_empty() || g.store == "Epic Games" {
            g.exe = main_exe(&g.folder).unwrap_or(std::mem::take(&mut g.exe));
        }
    }
    l.retain(|g| is_file(&g.exe));
    let mut seen = HashSet::new();
    l.retain(|g| seen.insert(g.id.clone()));
    l.sort_by(|a, b| sort_by_name(&a.name, &b.name));
    l
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Config {
    pub pause: Vec<String>,
    pub fast: bool,
}

impl Config {
    pub fn read(id: &str) -> Config {
        let text = Key::hkcu().look(CONFIGS).and_then(|k| k.s(id)).unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or_default();
        let pause = list(&v, "pause").iter().filter_map(|x| x.as_str().map(String::from)).collect();
        Config { pause, fast: v["fast"].as_bool() == Some(true) }
    }

    pub fn write(&self, id: &str) {
        let Ok(k) = Key::hkcu().make(CONFIGS) else { return };
        if *self == Config::default() {
            let _ = k.delete_value(id);
        } else {
            let text = json!({ "pause": self.pause, "fast": self.fast }).to_string();
            let _ = k.write(id, &RegValue::string(SZ, &text));
        }
    }

    pub fn is_blank(&self) -> bool {
        *self == Config::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Process {
    id: u32,
    since: u64,
    path: String,
    ram: u64,
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn born(h: &Handle) -> u64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, c, d] = &mut t;
    let read = unsafe { GetProcessTimes(h.0, a, b, c, d) }.is_ok();
    if read { (t[0].dwHighDateTime as u64) << 32 | t[0].dwLowDateTime as u64 } else { 0 }
}

fn running() -> Vec<Process> {
    let one = |(id, path): (u32, String)| {
        let h = Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }.ok()?);
        let mut m = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        unsafe {
            let _ = K32GetProcessMemoryInfo(h.0, &mut m, m.cb);
        }
        Some(Process { id, since: born(&h), path, ram: m.WorkingSetSize as u64 })
    };
    admin::running_paths().into_iter().filter_map(one).collect()
}

const LEFT_ALONE: [&str; 42] = [
    "steam",
    "epic",
    "riot",
    "league",
    "upc",
    "ubisoft",
    "uplay",
    "gog",
    "galaxy",
    "battle.net",
    "agent",
    "eadesktop",
    "eabackground",
    "origin",
    "xbox",
    "gaming",
    "gamebar",
    "vgtray",
    "vgc",
    "easyanti",
    "beservice",
    "nvidia",
    "nvcontainer",
    "nvsphelper",
    "radeon",
    "amdow",
    "igfx",
    "rtss",
    "afterburner",
    "realtek",
    "voicemeeter",
    "explorer",
    "sihost",
    "ctfmon",
    "textinput",
    "dwm",
    "rustdebloat",
    "securityhealth",
    "defender",
    "mbam",
    "avast",
    "claude",
];

fn may_pause(path: &str, windows: &str) -> bool {
    let y = path.to_lowercase();
    let name = y.rsplit('\\').next().unwrap_or_default().to_string();
    !y.starts_with(windows)
        && !y.contains("\\windowsapps\\microsoftwindows.")
        && !LEFT_ALONE.iter().any(|n| name.contains(n))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Background {
    pub file: String,
    pub name: String,
    pub path: String,
    pub ram: u64,
}

pub fn pausable() -> Vec<Background> {
    let windows = format!("{}\\", folder(&FOLDERID_Windows).to_string_lossy().to_lowercase());
    let mut l: Vec<Background> = vec![];
    for p in running() {
        if !may_pause(&p.path, &windows)
            || unsafe { OpenProcess(PROCESS_SUSPEND_RESUME, false, p.id) }.map(Handle).is_err()
        {
            continue;
        }
        let file = p.path.rsplit('\\').next().unwrap_or_default().to_string();
        match l.iter_mut().find(|b| equal(&b.file, &file)) {
            Some(b) => b.ram += p.ram,
            None => {
                let told = scan::file_text(&p.path, "FileDescription").filter(|n| !n.trim().is_empty());
                let name = told.unwrap_or_else(|| file.trim_end_matches(".exe").into());
                l.push(Background { file, name, path: p.path, ram: p.ram });
            }
        }
    }
    l.retain(|b| b.ram >= LEAST_RAM);
    l.sort_by(|a, b| b.ram.cmp(&a.ram));
    l
}

fn freeze(p: &Process, on: bool) -> bool {
    let name: &[u8] = if on { b"NtSuspendProcess\0" } else { b"NtResumeProcess\0" };
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SUSPEND_RESUME | PROCESS_QUERY_LIMITED_INFORMATION, false, p.id).map(Handle)
        else {
            return false;
        };
        let call = GetModuleHandleW(w!("ntdll.dll")).ok().and_then(|m| GetProcAddress(m, PCSTR(name.as_ptr())));
        let Some(call) = call.filter(|_| born(&h) == p.since) else { return false };
        std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(HANDLE) -> i32>(call)(h.0)
            >= 0
    }
}

#[derive(Clone, Default, Debug, PartialEq)]
struct Held {
    owner: (u32, u64),
    plan: String,
    paused: Vec<(u32, u64)>,
}

fn note() -> PathBuf {
    #[cfg(feature = "selftest")]
    return crate::journal::folder_path().join("game.json");
    #[cfg(not(feature = "selftest"))]
    folder(&FOLDERID_LocalAppData).join("RustDebloat\\game.json")
}

impl Held {
    fn write(&self) -> Res<()> {
        let text = json!({ "owner": self.owner, "plan": self.plan, "paused": self.paused }).to_string();
        let y = note();
        std::fs::create_dir_all(y.parent().unwrap_or(&y)).and_then(|_| std::fs::write(&y, text)).map_err(io_error)
    }

    fn read() -> Option<Held> {
        let v: Value = serde_json::from_slice(&std::fs::read(note()).ok()?).ok()?;
        let pair = |x: &Value| Some((x[0].as_u64()? as u32, x[1].as_u64()?));
        let paused = list(&v, "paused").iter().filter_map(pair).collect();
        Some(Held { owner: pair(&v["owner"])?, plan: text_of(&v, "plan"), paused })
    }

    fn release(&self) {
        for (id, since) in &self.paused {
            freeze(&Process { id: *id, since: *since, path: String::new(), ram: 0 }, false);
        }
        if !self.plan.is_empty() {
            let _ = power::restore_active(&self.plan);
        }
        let _ = std::fs::remove_file(note());
    }

    fn is_live(&self) -> bool {
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, self.owner.0) }.map(Handle);
        h.is_ok_and(|h| born(&h) == self.owner.1)
    }
}

pub fn recover() {
    if let Some(h) = Held::read().filter(|h| !h.is_live()) {
        h.release();
    }
}

fn hold(game: &Game, config: &Config) -> Res<Held> {
    let mut h = Held { owner: (std::process::id(), 0), ..Default::default() };
    h.owner.1 = born(&Handle(unsafe { GetCurrentProcess() }));
    if config.fast && !power::is_active(FAST_PLAN)? {
        h.plan = power::save_active()?;
    }
    let windows = format!("{}\\", folder(&FOLDERID_Windows).to_string_lossy().to_lowercase());
    let inside =
        |p: &Process| Path::new(&p.path.to_lowercase()).starts_with(game.folder.to_string_lossy().to_lowercase());
    let asked = |p: &Process| {
        let file = p.path.rsplit('\\').next().unwrap_or_default();
        config.pause.iter().any(|f| equal(f, file)) && may_pause(&p.path, &windows)
    };
    let chosen: Vec<Process> = running().into_iter().filter(|p| asked(p) && !inside(p)).collect();
    h.paused = chosen.iter().map(|p| (p.id, p.since)).collect();
    h.write()?;
    if !h.plan.is_empty() {
        let _ = power::activate(FAST_PLAN);
    }
    for p in &chosen {
        freeze(p, true);
    }
    Ok(h)
}

fn is_playing(game: &Game) -> bool {
    let (folder, file) = (game.folder.to_string_lossy().to_lowercase(), game.file());
    admin::running_names().iter().any(|n| equal(n, &file))
        || admin::running_paths().iter().any(|(_, y)| Path::new(&y.to_lowercase()).starts_with(&folder))
}

fn session(game: &Game, config: &Config, start: &dyn Fn() -> Res<()>, step: Duration, patience: u32) -> Res<()> {
    recover();
    if Held::read().is_some() {
        return start();
    }
    let held = hold(game, config)?;
    let started = start();
    if started.is_ok() {
        let begun = Instant::now();
        while !is_playing(game) && begun.elapsed() < step * patience {
            std::thread::sleep(step);
        }
        let mut gone = 0;
        while gone < 3 {
            std::thread::sleep(step);
            gone = if is_playing(game) { 0 } else { gone + 1 };
        }
    }
    held.release();
    started
}

pub fn play(id: &str) -> i32 {
    com();
    let own: Vec<String> =
        id.strip_prefix(PREFIX).and_then(|i| i.strip_prefix("own:")).map(String::from).into_iter().collect();
    let Some(game) = all(&own).into_iter().find(|g| g.id == id) else { return 2 };
    let start = || start(&game);
    match session(&game, &Config::read(id), &start, Duration::from_secs(4), 90) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

pub fn start(game: &Game) -> Res<()> {
    if game.launch.contains("://") {
        return admin::open(&game.launch);
    }
    let y = Path::new(&game.launch);
    admin::open_with(&game.launch, &game.argument, y.parent().unwrap_or(y))
}

pub fn launch(game: &Game) -> Res<()> {
    if Config::read(&game.id).is_blank() {
        return start(game);
    }
    if game.id.contains('"') {
        return Err(c!("Something went wrong").into());
    }
    use std::os::windows::process::CommandExt;
    std::process::Command::new(exe_path())
        .raw_arg(format!("--game \"{}\"", game.id))
        .spawn()
        .map(|_| ())
        .map_err(io_error)
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, place: &Path) {
    let acf = "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"name\"\t\t\"Counter-Strike 2\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"Counter-Strike Global Offensive\"\n}\n";
    let g = steam_game(acf, Path::new("D:\\SteamLibrary\\steamapps"));
    r.check(
        g.as_ref().is_some_and(|g| {
            g.id == "game:steam:730"
                && g.folder == Path::new("D:\\SteamLibrary\\steamapps\\common\\Counter-Strike Global Offensive")
                && g.launch == "steam://rungameid/730"
        }),
        format!("a Steam game is read {g:?}"),
    );
    r.check(
        steam_game(&acf.replace("Counter-Strike 2", "Steamworks Common Redistributables"), Path::new("D:\\")).is_none()
            && steam_game(&acf.replace("\"4\"", "\"1026\""), Path::new("D:\\")).is_none(),
        "a tool or a half downloaded game isn't listed",
    );
    let library = pairs("\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Steam Library\"\n");
    r.check(of(&library, "path") == "D:\\Steam Library", "a library folder is read");
    let item = json!({ "AppName": "Fortnite", "DisplayName": "Fortnite", "InstallLocation": "C:\\Games\\Fortnite", "LaunchExecutable": "a/b.exe", "CatalogNamespace": "fn", "CatalogItemId": "4fe7", "AppCategories": ["public", "games"] });
    let g = epic_game(&item.to_string());
    r.check(
        g.is_some_and(|g| g.launch == "com.epicgames.launcher://apps/fn%3A4fe7%3AFortnite?action=launch&silent=true"),
        "an Epic game is read",
    );
    let mut bad = item.clone();
    bad["AppName"] = json!("x\" & calc");
    r.check(epic_game(&bad.to_string()).is_none(), "a strange one is left out");
    let yaml =
        "product_install_full_path: \"C:/Riot Games/League of Legends\"\nshortcut_name: \"League of Legends.lnk\"\n";
    let g = riot_game("league_of_legends.live", yaml, "C:/Riot Games/Riot Client/RiotClientServices.exe");
    r.check(
        g.is_some_and(|g| {
            g.name == "League of Legends"
                && g.argument == "--launch-product=league_of_legends --launch-patchline=live"
                && g.folder == Path::new("C:\\Riot Games\\League of Legends")
        }),
        "a Riot game is read",
    );
    let started = Instant::now();
    let found = all(&[]);
    let names: Vec<_> = found.iter().map(|g| format!("{} ({}) {}", g.name, g.store, g.file())).collect();
    r.write(format!("  {} ms, any {}, {}", started.elapsed().as_millis(), any(), names.join("; ")));
    r.check(any() == !found.is_empty() || !found.is_empty(), "the quick look agrees with the list");

    let windows = "c:\\windows\\";
    r.check(
        may_pause("C:\\Users\\Me\\AppData\\Local\\Discord\\Discord.exe", windows)
            && ["C:\\Windows\\explorer.exe", "C:\\Program Files (x86)\\Steam\\steam.exe", "C:\\X\\vgtray.exe"]
                .iter()
                .all(|y| !may_pause(y, windows)),
        "launchers, drivers and Windows itself are never paused",
    );
    let l = pausable();
    r.write(format!("  could be paused: {}", l.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", ")));

    let c = Config { pause: vec!["Discord.exe".into()], fast: true };
    c.write("game:test:1");
    r.check(Config::read("game:test:1") == c, "what a game asks for is remembered");
    Config::default().write("game:test:1");
    r.check(Config::read("game:test:1").is_blank(), "and forgotten");

    let (home, other) = (place.join("Game"), place.join("Background"));
    for k in [&home, &other] {
        std::fs::create_dir_all(k.join("bin")).unwrap();
    }
    std::fs::copy(system32().join("PING.EXE"), home.join("bin\\play.exe")).unwrap();
    std::fs::write(home.join("setup.exe"), vec![0; 400_000]).unwrap();
    std::fs::copy(system32().join("PING.EXE"), other.join("backgroundapp.exe")).unwrap();
    let exe = main_exe(&home).unwrap_or_default();
    r.check(exe.ends_with("\\bin\\play.exe"), format!("the game itself is found, not its installer: {exe}"));
    let spawn = |y: PathBuf, seconds: u32| {
        use std::os::windows::process::CommandExt;
        std::process::Command::new(y)
            .args(["-n", &seconds.to_string(), "127.0.0.1"])
            .creation_flags(crate::command::NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .spawn()
    };
    let mut background = spawn(other.join("backgroundapp.exe"), 60).unwrap();
    let game = Game { id: "game:test:1".into(), folder: home.clone(), exe, ..Default::default() };
    let config = Config { pause: vec!["backgroundapp.exe".into()], fast: false };
    let paused = |id: u32| admin::is_suspended(id);
    let during = std::cell::Cell::new((false, false));
    let start = || {
        let mut child = spawn(home.join("bin\\play.exe"), 3).map_err(io_error)?;
        during.set((paused(background.id()), note().is_file()));
        std::thread::spawn(move || child.wait());
        Ok(())
    };
    let plan = power::save_active();
    let begun = Instant::now();
    let done = session(&game, &config, &start, Duration::from_millis(200), 20);
    r.check(
        done.is_ok() && during.get() == (true, true),
        format!("a chosen app is paused while the game runs {during:?}"),
    );
    r.check(
        !paused(background.id()) && !note().is_file() && begun.elapsed() > Duration::from_millis(1800),
        format!("and goes on when the game closes, after {} ms", begun.elapsed().as_millis()),
    );
    r.check(power::save_active() == plan, "the power plan is as before");
    let held = hold(&game, &config).unwrap();
    let mut lost = held.clone();
    lost.owner.1 = 1;
    lost.write().unwrap();
    r.check(paused(background.id()) && Held::read() == Some(lost), "a session that was cut off leaves a note");
    recover();
    r.check(!paused(background.id()) && !note().is_file(), "the next start wakes the apps up");
    let _ = background.kill();
    let _ = background.wait();
}
