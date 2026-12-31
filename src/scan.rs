use crate::common::*;
use crate::engine::{AppInfo, Catalog, Engine, Op, OpState, info, text_of};
use crate::impact::{self, Cost};
use crate::insight::Facts;
use crate::install::{self, Shelf};
use crate::journal::{Journal, Record};
use crate::leftovers::Trace;
use crate::programs::{self, Env, Program};
use crate::reg::{BINARY, Key, RegValue, SZ};
use crate::{display, executor, icon, installed, nvidia, task};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::UI::Shell::*;
use windows::core::HSTRING;

#[derive(Clone)]
pub struct App {
    pub package: String,
    pub pfn: String,
    pub folder: PathBuf,
    pub version: String,
    pub visible: String,
    pub definition: Option<AppInfo>,
}

#[derive(Clone)]
pub struct StartupItem {
    pub id: String,
    pub name: String,
    pub company: String,
    pub source: &'static str,
    pub raw: String,
    pub exe: String,
    pub app: Option<App>,
    pub is_open: bool,
    pub lost: bool,
    pub cost: Option<Cost>,
}
impl StartupItem {
    pub fn target(&self) -> String {
        if !self.exe.to_lowercase().ends_with(".lnk") {
            return self.exe.clone();
        }
        icon::shortcut_target(&self.exe).unwrap_or_default()
    }
}

fn protected(package: &str) -> bool {
    let p = package.to_lowercase();
    if let Some(r) = p.strip_prefix("microsoft.") {
        return [
            "windowsstore",
            "storepurchaseapp",
            "desktopappinstaller",
            "sechealthui",
            "gamingservices",
            "applicationcompatibilityenhancements",
        ]
        .contains(&r)
            || [
                "languageexperiencepack",
                "winget.",
                "services.store.",
                "vclibs",
                "net.",
                "ui.xaml",
                "windowsappruntime",
            ]
            .iter()
            .any(|o| r.starts_with(o))
            || r.ends_with("extension")
            || r.ends_with("extensions");
    }
    if let Some(r) = p.strip_prefix("microsoftwindows.client.") {
        return ["cbs", "core", "coreai", "fileexp", "photon", "oobe"].contains(&r);
    }
    p == "microsoftwindows.undockeddevkit"
}

fn apps(cat: &Catalog) -> Vec<App> {
    let storage = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";
    let Some(d) = Key::hkcu().look(storage) else { return vec![] };
    let mut l: Vec<App> = vec![];
    let mut seen = HashSet::new();
    for whole in d.subkeys() {
        let p: Vec<&str> = whole.split('_').collect();

        if p.len() != 5 || p[3].starts_with("split.") || protected(p[0]) || seen.contains(&p[0].to_lowercase()) {
            continue;
        }
        let Some(k) = d.look(&whole) else { continue };
        if k.n("Framework") == Some(1) {
            continue;
        }
        let folder = k.s("PackageRootFolder").unwrap_or_default();
        if !folder.to_lowercase().contains("\\windowsapps\\") {
            continue;
        }
        let definition = identify(cat, p[0]);
        if definition.is_none() && k.subkeys().is_empty() {
            continue;
        }
        let visible = match &definition {
            Some(t) => t.name.clone(),
            None => caption(k.s("DisplayName").unwrap_or_default(), p[0], &whole),
        };
        seen.insert(p[0].to_lowercase());
        l.push(App {
            package: p[0].into(),
            pfn: format!("{}_{}", p[0], p[4]),
            folder: folder.into(),
            version: p[1].into(),
            visible,
            definition,
        });
    }
    l.sort_by(|a, b| sort_by_name(&a.visible, &b.visible));
    l
}

fn identify(cat: &Catalog, package: &str) -> Option<AppInfo> {
    let p = package.to_lowercase();
    if let Some(t) = cat.apps.iter().find(|t| t.package.to_lowercase() == p) {
        return Some(t.clone());
    }
    if p.starts_with("microsoft") {
        return None;
    }

    cat.apps
        .iter()
        .find(|t| {
            t.package.len() > 6 && !t.package.contains('.') && p.ends_with(&format!(".{}", t.package.to_lowercase()))
        })
        .cloned()
}

fn caption(mut raw: String, package: &str, whole: &str) -> String {
    if raw.is_empty() {
        return package.into();
    }
    if let Some(r) = raw.strip_prefix("ms-resource:") {
        let r = if r.starts_with('/') { r.to_string() } else { format!("/Resources/{r}") };
        raw = format!("@{{{whole}?ms-resource://{package}{r}}}");
    }
    if !raw.starts_with("@{") {
        return raw;
    }
    let mut b = [0u16; 256];
    if unsafe { SHLoadIndirectString(&HSTRING::from(raw), &mut b, None) }.is_ok() && b[0] != 0 {
        return narrow(&b);
    }
    package.split_once('.').map(|(_, a)| a).unwrap_or(package).into()
}

pub fn program_path(exe: &str) -> Option<String> {
    let y = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe}");
    let k = Key::hklm().look(&y).or_else(|| Key::hkcu().look(&y))?;
    Some(k.s("").unwrap_or_default().trim_matches('"').to_string())
}

fn startup_programs(apps: &[App]) -> Vec<StartupItem> {
    let mut l = vec![];
    let run = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    key(&mut l, &Key::hkcu(), run, "HKCU", "Run");
    key(&mut l, &Key::hklm(), run, "HKLM", "Run");
    key(&mut l, &Key::hklm(), "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run", "HKLM", "Run32");
    in_folder(&mut l, &folder(&FOLDERID_Startup), &Key::hkcu(), "HKCU");
    in_folder(&mut l, &folder(&FOLDERID_CommonStartup), &Key::hklm(), "HKLM");

    let app_model =
        "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\SystemAppData";
    if let Some(s) = Key::hkcu().look(app_model) {
        for u in apps {
            let Some(k) = s.look(&u.pfn) else { continue };
            for g in k.subkeys() {
                let Some(t) = k.look(&g) else { continue };
                let Some(d) = t.n("State") else { continue };
                if t.value("UserEnabledStartupOnce").ok().flatten().is_none()
                    && t.value("LastDisabledTime").ok().flatten().is_none()
                {
                    continue;
                }
                l.push(StartupItem {
                    id: format!("startup:{}:{g}", u.pfn),
                    name: u.visible.clone(),
                    company: String::new(),
                    source: "Store",
                    raw: format!("HKCU/{}/{}/{g}|State|d|1", app_model.replace('\\', "/"), u.pfn),
                    exe: String::new(),
                    app: Some(u.clone()),
                    is_open: d == 2 || d == 4,
                    lost: false,
                    cost: None,
                });
            }
        }
    }
    for b in l.iter_mut().filter(|b| !b.exe.is_empty()) {
        b.lost = is_missing(&b.exe);
    }
    l.sort_by(|a, b| b.is_open.cmp(&a.is_open).then_with(|| sort_by_name(&a.name, &b.name)));
    l
}

fn is_approved(root: &Key, sub: &str, name: &str) -> bool {
    let d = root
        .look(&format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\{sub}"))
        .and_then(|k| k.value(name).ok().flatten());
    !matches!(d, Some(RegValue { reg_type: BINARY, bytes }) if bytes.first().is_some_and(|b| b & 1 == 1))
}

fn key(l: &mut Vec<StartupItem>, root: &Key, path: &str, root_name: &str, sub: &str) {
    let Some(k) = root.look(path) else { return };
    for name in k.names() {
        if name.is_empty() || name.contains('|') {
            continue;
        }
        let exe = command_path(&expand_env(&k.s(&name).unwrap_or_default()));
        l.push(StartupItem {
            id: format!("startup:{root_name}:{sub}:{name}"),
            company: company(&exe).unwrap_or_default(),
            source: match (root_name, sub) {
                ("HKCU", _) => "User registry",
                (_, "Run") => "System registry",
                _ => "System registry, 32-bit",
            },
            is_open: is_approved(root, sub, &name),
            raw: format!("{root_name}/%CV%/Explorer/StartupApproved/{sub}|{name}|a|0"),
            app: None,
            lost: false,
            cost: None,
            exe,
            name,
        });
    }
}

fn in_folder(l: &mut Vec<StartupItem>, path: &Path, root: &Key, root_name: &str) {
    if !path.is_absolute() {
        return;
    }
    for f in std::fs::read_dir(path).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if equal(&name, "desktop.ini") || f.path().is_dir() {
            continue;
        }
        l.push(StartupItem {
            id: format!("startup:{root_name}:folder:{name}"),
            name: f.path().file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(name.clone()),
            company: String::new(),
            source: "Startup folder",
            is_open: is_approved(root, "StartupFolder", &name),
            raw: format!("{root_name}/%CV%/Explorer/StartupApproved/StartupFolder|{name}|a|0"),
            exe: f.path().to_string_lossy().into_owned(),
            app: None,
            lost: false,
            cost: None,
        });
    }
}

fn command_path(command: &str) -> String {
    let k = command.trim();
    if let Some(r) = k.strip_prefix('"') {
        return r.split('"').next().unwrap_or("").into();
    }
    match k.to_ascii_lowercase().find(".exe") {
        Some(n) if n > 0 => k[..n + 4].into(),
        _ => k.into(),
    }
}

fn company(path: &str) -> Option<String> {
    file_text(path, "CompanyName")
}

pub fn file_text(path: &str, field: &str) -> Option<String> {
    if !answers(Path::new(path)) {
        return None;
    }
    let y = HSTRING::from(path);
    unsafe {
        let n = GetFileVersionInfoSizeW(&y, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&y, None, n, b.as_mut_ptr() as *mut _).ok()?;
        let read = |sub: &str| -> Option<(*const u8, u32)> {
            let (mut p, mut u) = (std::ptr::null_mut(), 0u32);
            let v = VerQueryValueW(b.as_ptr() as *const _, &HSTRING::from(sub), &mut p, &mut u).as_bool();
            (v && !p.is_null() && u > 0).then_some((p as *const u8, u))
        };
        let mut langs = vec!["040904B0".to_string(), "040904E4".into(), "04090000".into()];
        if let Some((p, u)) = read("\\VarFileInfo\\Translation").filter(|x| x.1 >= 4) {
            let d = std::slice::from_raw_parts(p, u as usize);
            langs.insert(0, format!("{:02X}{:02X}{:02X}{:02X}", d[1], d[0], d[3], d[2]));
        }
        langs.iter().find_map(|d| {
            let (p, u) = read(&format!("\\StringFileInfo\\{d}\\{field}"))?;
            Some(narrow(std::slice::from_raw_parts(p as *const u16, u as usize)).trim().to_string())
        })
    }
}

pub struct ScanResult {
    pub catalog: Catalog,
    pub states: HashMap<String, OpState>,
    pub apps: Vec<App>,
    pub startup_programs: Vec<StartupItem>,
    pub impact_time: String,
    pub installed: Vec<Program>,
    pub shelf: Shelf,
    pub journal: Journal,
    pub journal_error: Option<String>,
    pub reverted: Vec<Record>,
    pub watch_on: bool,
    pub facts: Facts,
}

#[cfg(not(feature = "selftest"))]
const IGNORED: &str = "Software\\RustDebloat\\Ignored";
#[cfg(not(feature = "selftest"))]
const REMOVED: &str = "Software\\RustDebloat\\Removed";
#[cfg(feature = "selftest")]
const IGNORED: &str = "Software\\RustDebloatTestPrefs\\Ignored";
#[cfg(feature = "selftest")]
pub const REMOVED: &str = "Software\\RustDebloatTestPrefs\\Removed";

#[cfg(feature = "selftest")]
pub const SOURCES: [&str; 5] =
    ["Store", "User registry", "System registry", "System registry, 32-bit", "Startup folder"];

impl ScanResult {
    pub fn run_scan() -> Res<ScanResult> {
        let mut catalog = Catalog::load()?;
        let facts = Facts::read();
        facts.advise(&mut catalog);
        let apps = apps(&catalog);
        let mut startup_programs = startup_programs(&apps);
        let (impact_time, costs) = impact::stored(&sid());
        for b in &mut startup_programs {
            b.cost = costs.get(&b.id).copied();
        }
        let installed = programs::run_scan(&Env::real(None));
        let shelf = install::look(&catalog.store, &installed);
        let (mut journal, journal_error) = match Journal::read() {
            Ok(d) => (d, None),
            Err(e) => (Journal::default(), Some(e)),
        };
        if let Some(k) = Key::hkcu().look(REMOVED) {
            for id in k.names() {
                let raw = k.s(&id).unwrap_or_default();
                let (name, when) = match id.as_str() {
                    "edge" => ("Microsoft Edge".into(), raw),
                    "onedrive" => ("OneDrive".into(), raw),
                    _ => {
                        let v: Value = serde_json::from_str(&raw).unwrap_or_default();
                        (text_of(&v["trace"], "name"), text_of(&v, "time"))
                    }
                };
                if !name.is_empty() {
                    journal.records.push(Record {
                        name,
                        kind: "program".into(),
                        sid: sid(),
                        when,
                        id,
                        ..Default::default()
                    });
                }
            }
        }

        nvidia::refresh();
        display::refresh();
        let m = Engine::new(None);
        let mut states = HashMap::new();
        let mut present: HashMap<&str, bool> = HashMap::new();
        for a in &catalog.settings {
            if a.min > info::build_number() || a.max > 0 && a.max < info::build_number() {
                continue;
            }
            let is_present = |exe: &str| program_path(exe).is_some();
            if !a.requires.is_empty() && !*present.entry(&a.requires).or_insert_with(|| is_present(&a.requires)) {
                continue;
            }
            if a.id.starts_with("nv-") && !nvidia::present() {
                continue;
            }
            let h = m.status(&a.ops);
            if h != OpState::Absent {
                states.insert(a.id.clone(), h);
            }
        }

        let ignored: HashSet<String> =
            Key::hkcu().look(IGNORED).map(|k| k.names().into_iter().collect()).unwrap_or_default();
        let reverted = journal.records.iter().filter(|k| k.sid == sid()).filter(|k| match k.kind.as_str() {
            "program" => installed::parse(&k.id).is_none() && installed.iter().any(|p| p.id == k.id),
            "app" => !ignored.contains(&k.id) && apps.iter().any(|u| u.package == k.id),
            "feature" | "back" | "tool" | "game" => false,
            _ => {
                let ops: Vec<Op> = k.previous.iter().filter_map(|o| Op::parse(&o.raw).ok()).collect();
                matches!(m.status(&ops), OpState::On | OpState::Partial)
            }
        });
        let reverted = reverted.cloned().collect();
        let watch_on = task::exe(executor::WATCH_TASK).is_some_and(|e| equal(e.trim_matches('"'), &exe_path()));
        Ok(ScanResult {
            catalog,
            states,
            apps,
            startup_programs,
            impact_time,
            installed,
            shelf,
            journal,
            journal_error,
            reverted,
            watch_on,
            facts,
        })
    }

    pub fn at_startup(&self) -> usize {
        self.startup_programs.iter().filter(|b| b.is_open).count()
    }
    pub fn from_us(&self, id: &str) -> bool {
        self.journal.order(id, &sid()).is_some()
    }
}

pub fn mark_removed(id: &str) {
    let _ = Key::hkcu().make(REMOVED).and_then(|k| k.write(id, &RegValue::string(SZ, &timestamp())));
}

pub fn program_removed(trace: &Trace) {
    let m = json!({ "time": timestamp(), "trace": trace.json() }).to_string();
    let _ = Key::hkcu().make(REMOVED).and_then(|k| k.write(&trace.id, &RegValue::string(SZ, &m)));
}
pub fn removed_trace(id: &str) -> Option<Trace> {
    Trace::parse(&serde_json::from_str::<Value>(&Key::hkcu().look(REMOVED)?.s(id)?).ok()?["trace"])
}
pub fn clear_removed(id: &str) {
    let _ = Key::hkcu().make(REMOVED).and_then(|k| k.delete_value(id));
}
pub fn ignore(id: &str) {
    let _ = Key::hkcu().make(IGNORED).and_then(|k| k.write(id, &RegValue::dword(1)));
}
