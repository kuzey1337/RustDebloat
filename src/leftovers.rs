use crate::common::*;
use crate::installed::{self, Installed, RootKey, generic_folder};
use crate::programs::{APPROVED, Env, RUN, UNINSTALL, inside};
use crate::reg::{DWORD, Key, SZ};
use crate::{c, cf, cleanup, guard, icon};
use serde_json::{Value, json};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

const SERVICES: &str = "SYSTEM\\CurrentControlSet\\Services";
const FIREWALL: &str = "SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\FirewallRules";
const APP_PATHS: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths";
const BROWSERS: &str = "SOFTWARE\\Clients\\StartMenuInternet";
const CLASSES: &str = "SOFTWARE\\Classes";

const SHARED_CLASSES: [&str; 14] = [
    "*",
    "directory",
    "folder",
    "drive",
    "allfilesystemobjects",
    "unknown",
    "desktopbackground",
    "libraryfolder",
    "systemfileassociations",
    "http",
    "https",
    "ftp",
    "mailto",
    "file",
];

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Trace {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub place: PathBuf,
    pub icon: String,
}
impl Trace {
    pub fn new(p: &Installed) -> Trace {
        Trace {
            id: p.id.clone(),
            name: p.name.trim().into(),
            publisher: p.publisher.clone(),
            place: p.place.clone(),
            icon: p.icon.clone(),
        }
    }

    fn inside(&self, y: &Path) -> bool {
        !self.place.as_os_str().is_empty()
            && (lower(y) == lower(&self.place) || inside(&y.to_string_lossy(), &self.place))
    }
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "publisher": self.publisher, "place": self.place.to_string_lossy(), "icon": self.icon })
    }
    pub fn parse(v: &Value) -> Option<Trace> {
        let s = |name: &str| v[name].as_str().unwrap_or_default().to_string();
        installed::parse(v["id"].as_str()?)?;
        Some(Trace {
            id: s("id"),
            name: s("name"),
            publisher: s("publisher"),
            place: s("place").into(),
            icon: s("icon"),
        })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum What {
    Folder(PathBuf),
    Shortcut(PathBuf),
    Key(RootKey, String),
    Classes(RootKey, Vec<String>),
    RegValue(RootKey, String, String),
    Service(String),
    Task(String),
    Firewall(Vec<String>),
}
#[derive(Clone, PartialEq, Debug)]
pub struct Leftover {
    pub what: What,
    pub name: String,
    pub sub: String,
    pub warning: bool,
    pub selected: bool,
    pub size: u64,
    pub admin: bool,
}
impl Leftover {
    pub fn key_id(&self) -> String {
        match &self.what {
            What::Folder(y) | What::Shortcut(y) => format!("d:{}", y.display()),
            What::Key(k, y) => format!("k:{}", k.whole(y)),
            What::Classes(k, _) => format!("c:{}", k.whole(CLASSES)),
            What::RegValue(k, y, a) => format!("v:{}|{a}", k.whole(y)),
            What::Service(a) => format!("h:{a}"),
            What::Task(a) => format!("g:{a}"),
            What::Firewall(_) => "f:".into(),
        }
    }

    pub fn section(&self) -> usize {
        match self.what {
            What::Folder(_) => 0,
            What::Shortcut(_) => 1,
            What::Key(..) | What::Classes(..) => 2,
            _ => 3,
        }
    }
}

pub struct Limits {
    top: Vec<String>,
    inner: Vec<String>,
    users: Vec<String>,
    profile: Vec<String>,
    blind: bool,
}

const PERSONAL: [&str; 16] = [
    "documents",
    "my documents",
    "downloads",
    "desktop",
    "pictures",
    "music",
    "videos",
    "saved games",
    "favorites",
    "contacts",
    "links",
    "searches",
    "3d objects",
    "dropbox",
    "google drive",
    "icloud drive",
];

fn lower(y: &Path) -> String {
    y.to_string_lossy().trim_end_matches('\\').to_lowercase()
}
fn long(y: &Path) -> Option<String> {
    let u = if answers(y) { std::fs::canonicalize(y).ok()? } else { return None };
    let u = u.to_string_lossy();
    Some(u.strip_prefix(r"\\?\").unwrap_or(&u).trim_end_matches('\\').to_lowercase())
}

impl Limits {
    pub fn new(o: &Env) -> Limits {
        let l = |l: Vec<PathBuf>| {
            l.iter().filter(|y| y.is_absolute()).flat_map(|y| [Some(lower(y)), long(y)]).flatten().collect::<Vec<_>>()
        };
        let common = |y: &Path| y.join("Common Files");
        let top = |y: &Path| y.parent().map(Path::to_path_buf).unwrap_or_default();
        Limits {
            top: l(vec![
                o.pf.clone(),
                o.x86.clone(),
                common(&o.pf),
                common(&o.x86),
                o.program_data.clone(),
                o.profile.clone(),
                top(&o.profile),
                top(&o.local),
                o.local.clone(),
                o.roaming.clone(),
                o.local_low.clone(),
                o.local.join("Programs"),
                top(&o.common_desktop),
                std::env::temp_dir(),
                top(Path::new(&exe_path())),
            ]),
            inner: l([
                o.personal.clone(),
                vec![
                    o.win.clone(),
                    o.desktop.clone(),
                    o.common_desktop.clone(),
                    common(&o.pf).join("microsoft shared"),
                    common(&o.x86).join("microsoft shared"),
                    o.pf.join("WindowsApps"),
                    o.pf.join("ModifiableWindowsApps"),
                ],
                vec![o.program_data.join("Packages"), o.local.join("Packages")],
                [&o.pf, &o.x86, &o.program_data, &o.local, &o.roaming, &o.local_low]
                    .iter()
                    .flat_map(|k| ["Microsoft", "Package Cache", "Internet Explorer", "RustDebloat"].map(|a| k.join(a)))
                    .collect(),
            ]
            .concat()),
            users: l([&o.profile, &top(&o.common_desktop)]
                .iter()
                .map(|y| top(y))
                .filter(|y| y.parent().is_some())
                .collect()),
            profile: l(vec![o.profile.clone()]),
            blind: o.personal_known().is_err(),
        }
    }
    pub fn deletable(&self, y: &Path) -> bool {
        self.safe(y) && !guard::touches(y)
    }
    fn belongs_to_someone(&self, k: &str) -> bool {
        let inside = |s: &String| k.strip_prefix(&format!("{s}\\"));
        let personal = |l: &str| {
            let name = l.split('\\').next().unwrap_or_default();
            match name {
                "appdata" => l.split('\\').count() < 3,
                _ => PERSONAL.contains(&name) || name.starts_with("onedrive"),
            }
        };
        self.profile.iter().filter_map(inside).any(personal)
            || self.users.iter().filter_map(inside).any(|l| l.split_once('\\').is_none_or(|x| personal(x.1)))
    }
    pub fn safe(&self, y: &Path) -> bool {
        let clean = y.is_absolute()
            && y.components().all(|p| !matches!(p, Component::ParentDir | Component::CurDir))
            && !y.to_string_lossy().starts_with(r"\\");

        if self.blind || !clean || std::fs::symlink_metadata(y).is_ok_and(|m| m.file_attributes() & 0x400 != 0) {
            return false;
        }
        [Some(lower(y)), long(y)].into_iter().flatten().all(|k| {
            let system = self
                .top
                .iter()
                .take(4)
                .any(|s| k.strip_prefix(&format!("{s}\\")).is_some_and(|a| a.starts_with("windows")));
            let part = k.split('\\').filter(|p| !p.is_empty()).count();
            part >= 2
                && !system
                && !self.belongs_to_someone(&k)
                && !self.top.iter().chain(&self.inner).any(|s| *s == k || s.starts_with(&format!("{k}\\")))
                && !self.inner.iter().any(|s| k.starts_with(&format!("{s}\\")))
        })
    }
}

pub fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn generic_name(s: &str) -> bool {
    const L: [&str; 62] = [
        "microsoft",
        "windows",
        "windowsapps",
        "packages",
        "programs",
        "programfiles",
        "commonfiles",
        "common",
        "data",
        "temp",
        "cache",
        "logs",
        "system",
        "system32",
        "users",
        "user",
        "public",
        "default",
        "defaultuser",
        "apps",
        "client",
        "clients",
        "launcher",
        "update",
        "updater",
        "updates",
        "browser",
        "desktop",
        "games",
        "game",
        "server",
        "service",
        "services",
        "runtime",
        "software",
        "classes",
        "policies",
        "wow6432node",
        "odbc",
        "registeredapplications",
        "google",
        "adobe",
        "intel",
        "amd",
        "nvidia",
        "nvidiacorporation",
        "mozilla",
        "apple",
        "oracle",
        "jetbrains",
        "electronicarts",
        "ubisoft",
        "epicgames",
        "riotgames",
        "java",
        "driver",
        "drivers",
        "tools",
        "settings",
        "backup",
        "documents",
        "downloads",
    ];
    s.chars().count() < 3 || L.contains(&s) || generic_folder(s)
}

fn local_data(name: &str) -> bool {
    const L: [&str; 39] = [
        "simplex",
        "signal",
        "session",
        "threema",
        "element",
        "wire",
        "tox",
        "qtox",
        "thunderbird",
        "electrum",
        "exodus",
        "bitcoin",
        "litecoin",
        "dogecoin",
        "monero",
        "atomic",
        "ledgerlive",
        "wasabiwallet",
        "keepass",
        "keepassxc",
        "obsidian",
        "logseq",
        "joplin",
        "joplindesktop",
        "anki",
        "anki2",
        "zotero",
        "obsstudio",
        "audacity",
        "notepad++",
        "sublimetext",
        "stickynotes",
        "prismlauncher",
        "polymc",
        "multimc",
        "filezilla",
        "winscp",
        "putty",
        "dbeaver",
    ];
    L.iter().any(|x| normalize(x) == name)
}

pub fn program_name(name: &str) -> String {
    let (mut s, mut deep) = (String::new(), 0);
    for c in name.chars() {
        match c {
            '(' | '[' => deep += 1,
            ')' | ']' => deep -= 1,
            _ if deep <= 0 => s.push(c),
            _ => {}
        }
    }
    let version = |p: &str| {
        let r = p.trim_start_matches(['v', 'V']);
        r.starts_with(|c: char| c.is_ascii_digit()) && r.chars().all(|c| c.is_ascii_digit() || ".+-_".contains(c))
            || p.contains('.') && p.chars().filter(|c| c.is_ascii_digit()).count() * 2 >= p.chars().count()
    };
    let l: Vec<&str> = s
        .split_whitespace()
        .enumerate()
        .filter(|(i, p)| {
            !(*i > 0 && version(p))
                && !["version", "x64", "x86", "64-bit", "32-bit", "amd64"].contains(&p.to_lowercase().as_str())
        })
        .map(|x| x.1)
        .collect();
    normalize(&l.concat())
}

struct Names {
    name: Vec<String>,
    company: Vec<String>,
}

fn names_of(trace: &Trace, sure: bool) -> Names {
    let mut name = vec![program_name(&trace.name)];
    let mut company = vec![normalize(&trace.publisher)];
    let extras = [
        "inc",
        "llc",
        "ltd",
        "limited",
        "corporation",
        "corp",
        "gmbh",
        "co",
        "company",
        "ab",
        "bv",
        "sa",
        "srl",
        "the",
        "fzllc",
        "pty",
        "as",
    ];
    company.push(trace.publisher.split([' ', ',']).map(normalize).filter(|p| !extras.contains(&p.as_str())).collect());
    let key = installed::parse(&trace.id).map(|x| x.1).unwrap_or("");
    if !key.contains([' ', '{']) && !key.contains("_is1") {
        name.push(normalize(key));
    }
    if sure && !trace.place.as_os_str().is_empty() {
        let mut k = Some(trace.place.as_path());
        while let Some(y) = k.filter(|y| y.file_name().is_some_and(|a| generic_folder(&a.to_string_lossy()))) {
            k = y.parent();
        }
        let last = |y: Option<&Path>| {
            y.and_then(|y| y.file_name()).map(|a| normalize(&a.to_string_lossy())).unwrap_or_default()
        };
        name.push(last(k));

        if normalize(key) == format!("{}{}", last(k.and_then(Path::parent)), last(k)) {
            company.push(last(k.and_then(Path::parent)));
        }
    }
    let s = Path::new(trace.icon.rsplit_once(',').map(|x| x.0).unwrap_or(&trace.icon));
    if s.extension().is_some_and(|u| u.eq_ignore_ascii_case("exe"))
        && !trace.place.as_os_str().is_empty()
        && inside(&s.to_string_lossy(), &trace.place)
    {
        let a = normalize(&s.file_stem().unwrap_or_default().to_string_lossy());
        if !a.starts_with("unins") && !a.contains("setup") && !a.contains("update") {
            name.push(a);
        }
    }
    name.retain(|a| !generic_name(a));
    name.sort();
    name.dedup();
    company
        .retain(|s| s.chars().count() >= 3 && !["microsoft", "microsoftcorporation", "windows"].contains(&s.as_str()));
    company.sort();
    company.dedup();
    Names { name, company }
}

struct Other {
    name: String,
    normalize: String,
    paths: Vec<PathBuf>,
}

fn the_rest(o: &Env, trace: &Trace) -> Vec<Other> {
    installed::all(o)
        .into_iter()
        .filter(|p| p.id != trace.id && (!p.lost || p.hidden || is_folder(&p.place) && !trace.inside(&p.place)))
        .map(|p| {
            let mut paths = vec![p.place.clone()];
            if !p.lost && !p.exe.is_empty() && !inside(&p.exe, &o.win) {
                paths.push(p.exe.clone().into());
            }
            paths.retain(|y| y.is_absolute());
            Other { normalize: program_name(&p.name), name: p.name.trim().into(), paths }
        })
        .collect()
}

fn measure(y: &Path) -> (u64, usize) {
    let (mut b, mut n) = (0, 0);
    cleanup::walk(y, &mut |_, m| (b, n) = (b + m.len(), n + 1), &mut |_, _| {});
    (b, n)
}

fn personal(root: &Path, per_user: bool) -> Option<String> {
    const FOLDER: [&str; 21] = [
        "user data",
        "userdata",
        "saves",
        "save",
        "savegames",
        "savegame",
        "savedgames",
        "saved games",
        "savedata",
        "savesdir",
        "worlds",
        "profiles",
        "tdata",
        "backup",
        "backups",
        "screenshots",
        "steamapps",
        "recordings",
        "projects",
        "wallets",
        "keystore",
    ];
    const EXTENSIONS: [&str; 11] =
        ["sav", "save", "kdbx", "wallet", "pst", "vmdk", "vdi", "vhd", "vhdx", "qcow2", "ova"];
    const DOCUMENT_EXTS: [&str; 7] = ["docx", "xlsx", "pptx", "odt", "psd", "blend", "one"];
    let (mut order, mut viewed) = (std::collections::VecDeque::from([(root.to_path_buf(), 0)]), 0);
    while let Some((k, deep)) = order.pop_front() {
        for f in std::fs::read_dir(&k).into_iter().flatten().flatten() {
            viewed += 1;
            if viewed > 4000 {
                return None;
            }
            let Ok(t) = f.file_type() else { continue };
            let name = f.file_name().to_string_lossy().into_owned();
            let sub = name.to_lowercase();
            if t.is_dir() {
                if FOLDER.contains(&sub.as_str()) && measure(&f.path()).1 > 0 {
                    return Some(name);
                }
                if deep < 3 {
                    order.push_back((f.path(), deep + 1));
                }
            } else if sub == "wallet.dat"
                || sub
                    .rsplit_once('.')
                    .is_some_and(|(_, u)| EXTENSIONS.contains(&u) || per_user && DOCUMENT_EXTS.contains(&u))
            {
                return Some(name);
            }
        }
    }
    None
}

fn subfolders(k: &Path) -> Vec<PathBuf> {
    if !k.is_absolute() {
        return vec![];
    }
    std::fs::read_dir(k)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.file_type().is_ok_and(|t| t.is_dir()))
        .map(|f| f.path())
        .collect()
}
fn leaf(y: &Path) -> String {
    y.file_name().map(|a| a.to_string_lossy().into_owned()).unwrap_or_default()
}

fn path_of(o: &Env, command: &str) -> String {
    let k = expand_env(command.trim());
    let k = k.strip_prefix("\\??\\").unwrap_or(&k);
    let k = match k.get(..12) {
        Some(b) if equal(b, "\\SystemRoot\\") => &o.win.join(&k[12..]).to_string_lossy().into_owned(),
        _ => k,
    };
    if let Some(r) = k.strip_prefix('"') {
        return r.split('"').next().unwrap_or("").into();
    }
    let lower = k.to_ascii_lowercase();
    match [".exe", ".sys", ".dll"].iter().filter_map(|u| lower.find(u)).min() {
        Some(n) => k[..n + 4].into(),
        None => k.into(),
    }
}

pub fn lookup(trace: &Trace, o: &Env) -> Vec<Leftover> {
    let limits = Limits::new(o);
    let others = the_rest(o, trace);
    let is_others = |y: &Path| {
        others.iter().any(|b| b.paths.iter().any(|x| lower(x) == lower(y) || inside(&x.to_string_lossy(), y)))
    };

    let profile = long(&o.profile).unwrap_or_default();
    let user_side = |y: &Path| {
        o.profile.is_absolute()
            && (inside(&y.to_string_lossy(), &o.profile)
                || !profile.is_empty() && long(y).is_some_and(|u| u.starts_with(&format!("{profile}\\"))))
    };
    let place = Some(trace.place.as_path()).filter(|y| limits.safe(y));

    let roots = [&o.pf, &o.x86, &o.local, &o.roaming, &o.program_data].map(|y| lower(y));
    let sure = place.is_some_and(|y| {
        let top = y.parent().map(lower).unwrap_or_default();
        let name = normalize(&leaf(y));
        let known = names_of(trace, false);

        let versioned = known.name.iter().any(|a| {
            a.chars().count() > 3
                && name.strip_prefix(a.as_str()).is_some_and(|k| k.chars().all(|c| c.is_ascii_digit()))
        });
        let in_company = y.parent().is_some_and(|p| known.company.contains(&normalize(&leaf(p))));
        versioned
            || in_company
            || roots.contains(&top)
            || top == lower(&o.local.join("Programs"))
            || top.ends_with("\\steamapps\\common")
            || known.name.contains(&name)
            || generic_folder(&leaf(y)) && y.parent().is_some_and(|p| limits.safe(p))
    });

    let names = names_of(
        trace,
        sure && place.is_some_and(|y| !others.iter().any(|b| b.paths.iter().any(|x| lower(x) == lower(y)))),
    );
    let mut l: Vec<Leftover> = vec![];

    let mut folder = |y: PathBuf, kind: &str, doubt: Option<String>| {
        if !y.is_dir()
            || !limits.deletable(&y)
            || is_others(&y)
            || l.iter().any(|a| matches!(&a.what, What::Folder(k) if lower(k) == lower(&y)))
        {
            return;
        }
        let (size, count) = measure(&y);
        let doubt = doubt
            .or_else(|| {
                (user_side(&y) && Some(y.as_path()) != place && local_data(&normalize(&leaf(&y))))
                    .then(|| c!("this may be the only copy of your data").into())
            })
            .or_else(|| personal(&y, user_side(&y)).map(|name| cf!("May contain your personal data: {0}", name)));
        let sub = [Some(kind.to_string()), Some(cf!("{0} file|{0} files", count)), doubt.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ");
        l.push(Leftover {
            name: y.to_string_lossy().into_owned(),
            sub,
            warning: doubt.is_some(),
            selected: doubt.is_none(),
            size,
            admin: !user_side(&y),
            what: What::Folder(y),
        });
    };
    if let Some(y) = place {
        folder(
            y.into(),
            c!("Install folder"),
            (!sure).then(|| c!("the name doesn't match the program, look inside first").into()),
        );
    }

    let common = |top: &Path, name: &str| {
        let b = others.iter().find(|b| {
            b.normalize == name
                || b.normalize.starts_with(name) && !subfolders(top).iter().any(|k| normalize(&leaf(k)) == b.normalize)
        })?;
        Some(cf!("{0} may use it too", b.name))
    };
    let roots = [
        (o.local.clone(), false),
        (o.roaming.clone(), false),
        (o.local_low.clone(), true),
        (o.local.join("Programs"), false),
        (o.program_data.clone(), false),
        (o.pf.clone(), false),
        (o.x86.clone(), false),
        (o.pf.join("Common Files"), false),
        (o.x86.join("Common Files"), false),
    ];
    for (root, game) in &roots {
        for y in subfolders(root) {
            let name = normalize(&leaf(&y));
            let mut look = |y: PathBuf, top: &Path, name: &str| {
                let doubt = common(top, name).or_else(|| game.then(|| c!("your game saves may be here").into()));
                folder(y, c!("Program data"), doubt);
            };
            if names.name.contains(&name) {
                look(y, root, &name);
            } else if names.company.contains(&name) {
                for a in subfolders(&y) {
                    let sub = normalize(&leaf(&a));
                    if names.name.contains(&sub) {
                        look(a, &y, &sub);
                    }
                }
            }
        }
    }

    let tops: Vec<PathBuf> = l
        .iter()
        .filter(|a| a.selected)
        .filter_map(|a| if let What::Folder(y) = &a.what { Some(y.clone()) } else { None })
        .collect();
    l.retain(|a| !matches!(&a.what, What::Folder(y) if tops.iter().any(|u| inside(&y.to_string_lossy(), u))));

    let mut places: Vec<PathBuf> = l
        .iter()
        .filter(|a| a.selected)
        .filter_map(|a| if let What::Folder(y) = &a.what { Some(y.clone()) } else { None })
        .collect();
    places.extend(place.filter(|y| sure && !is_others(y)).map(Path::to_path_buf));
    let belongs = |y: &str| {
        !y.is_empty()
            && places.iter().any(|k| inside(y, k))
            && !others.iter().any(|b| b.paths.iter().any(|x| equal(&x.to_string_lossy(), y)))
    };

    let game = installed::parse(&trace.id)
        .and_then(|x| x.1.strip_prefix("Steam App "))
        .map(|n| format!("steam://rungameid/{n}"));
    let quick = o.roaming.join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned");
    let menu = "Microsoft\\Windows\\Start Menu";
    for (k, kind) in [
        (o.roaming.join(menu), c!("Start menu shortcut")),
        (o.program_data.join(menu), c!("Start menu shortcut")),
        (o.desktop.clone(), c!("Desktop shortcut")),
        (o.common_desktop.clone(), c!("Desktop shortcut")),
        (quick, c!("Taskbar shortcut")),
    ] {
        if !k.is_absolute() {
            continue;
        }
        let desktop = k == o.desktop || k == o.common_desktop;
        let mut files: Vec<PathBuf> = vec![];
        if desktop {
            files.extend(std::fs::read_dir(&k).into_iter().flatten().flatten().map(|f| f.path()));
        } else {
            cleanup::walk(&k, &mut |f, _| files.push(f.path()), &mut |_, _| {});
        }
        for f in files {
            let ext = f.extension().map(|u| u.to_string_lossy().to_lowercase()).unwrap_or_default();
            let yes = match ext.as_str() {
                "lnk" => icon::shortcut_target(&f.to_string_lossy()).is_ok_and(|h| belongs(&h)),
                "url" => {
                    let m = String::from_utf8_lossy(&std::fs::read(&f).unwrap_or_default()).into_owned();
                    let row = |name: &str| {
                        m.lines().find_map(|s| s.trim().strip_prefix(name)).unwrap_or("").trim().to_string()
                    };
                    belongs(&row("IconFile=")) || game.as_ref().is_some_and(|a| row("URL=") == *a)
                }
                _ => false,
            };
            if yes {
                let name = f.file_stem().map(|a| a.to_string_lossy().into_owned()).unwrap_or_default();
                l.push(Leftover {
                    name,
                    sub: kind.into(),
                    warning: false,
                    selected: true,
                    size: 0,
                    admin: !user_side(&f),
                    what: What::Shortcut(f),
                });
            }
        }
    }

    let mut record = |root: RootKey, path: String, kind: &str, doubt: Option<String>| {
        let sub = [Some(kind.to_string()), doubt.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ");
        let name = root.whole(&path).replace("HKEY_CURRENT_USER", "HKCU").replace("HKEY_LOCAL_MACHINE", "HKLM");
        l.push(Leftover {
            name,
            sub,
            warning: doubt.is_some(),
            selected: doubt.is_none(),
            size: 0,
            admin: root != RootKey::CurrentUser,
            what: What::Key(root, path),
        });
    };
    if let Some((root, a)) = installed::parse(&trace.id)
        && root.open(o).and_then(|k| k.look(&format!("{UNINSTALL}{a}"))).is_some()
    {
        record(root, format!("{UNINSTALL}{a}"), c!("Its entry in the uninstall list"), None);
    }

    for p in installed::all(o).iter().filter(|p| {
        p.id != trace.id
            && p.lost
            && !p.hidden
            && trace.inside(Path::new(&p.exe))
            && (!is_folder(&p.place) || trace.inside(&p.place))
    }) {
        if let Some((root, a)) = installed::parse(&p.id) {
            record(root, format!("{UNINSTALL}{a}"), &cf!("Dead entry left in the uninstall list: {0}", p.name), None);
        }
    }
    let roots = [RootKey::CurrentUser, RootKey::Lm64, RootKey::Lm32];
    let mut batch = vec![];
    for root in roots {
        let Some(software) = root.open(o).and_then(|k| k.look("SOFTWARE")) else { continue };
        let doubt = |name: &str| {
            others.iter().find(|b| b.normalize.starts_with(name)).map(|b| cf!("{0} may use it too", b.name))
        };
        for a in software.subkeys() {
            let s = normalize(&a);
            if names.name.contains(&s) {
                record(root, format!("SOFTWARE\\{a}"), c!("Program settings"), doubt(&s));
            } else if names.company.contains(&s) {
                for b in software.look(&a).map(|k| k.subkeys()).unwrap_or_default() {
                    if names.name.contains(&normalize(&b)) {
                        record(root, format!("SOFTWARE\\{a}\\{b}"), c!("Program settings"), doubt(&normalize(&b)));
                    }
                }
            }
        }

        if root == RootKey::Lm32 {
            continue;
        }
        for a in software.look(&APP_PATHS[9..]).map(|k| k.subkeys()).unwrap_or_default() {
            if value(&software, &format!("{}\\{a}", &APP_PATHS[9..]), "").is_some_and(|y| belongs(&path_of(o, &y))) {
                record(root, format!("{APP_PATHS}\\{a}"), c!("App path"), None);
            }
        }
        for a in software.look(&BROWSERS[9..]).map(|k| k.subkeys()).unwrap_or_default() {
            if value(&software, &format!("{}\\{a}\\shell\\open\\command", &BROWSERS[9..]), "")
                .is_some_and(|y| belongs(&path_of(o, &y)))
            {
                record(root, format!("{BROWSERS}\\{a}"), c!("Browser registration"), None);
            }
        }
        if let Some(k) = software.look("Classes") {
            let commands = |a: &str| {
                let (mut v, mut all) = (vec![], true);
                if let Some(s) = k.look(&format!("{a}\\shell")) {
                    for f in s.subkeys() {
                        match value(&s, &format!("{f}\\command"), "").map(|y| belongs(&path_of(o, &y))) {
                            Some(true) => v.push(format!("{CLASSES}\\{a}\\shell\\{f}")),
                            Some(false) => all = false,
                            None => {}
                        }
                    }
                }
                (v, all)
            };
            let generic = if root == RootKey::CurrentUser { o.lm64.look(CLASSES) } else { None };
            let app = k
                .look("Applications")
                .map(|k| k.subkeys())
                .unwrap_or_default()
                .into_iter()
                .map(|a| format!("Applications\\{a}"));
            let mut whole = vec![];
            for a in k
                .subkeys()
                .into_iter()
                .chain(app)
                .chain(["Directory\\Background".into()])
                .filter(|a| !a.starts_with('.'))
            {
                let (v, all) = commands(&a);
                if v.is_empty() {
                    continue;
                }
                let common = SHARED_CLASSES.contains(&a.to_lowercase().split('\\').next().unwrap_or(""))
                    || generic.as_ref().is_some_and(|g| g.look(&a).is_some());
                if all && !common {
                    whole.push(format!("{CLASSES}\\{a}"));
                } else {
                    v.into_iter().for_each(|y| record(root, y, c!("Right-click menu or open command"), None));
                }
            }
            if whole.len() > 3 {
                batch.push((root, whole));
            } else {
                whole.into_iter().for_each(|y| record(root, y, c!("File or link type"), None));
            }
        }
    }
    for (root, whole) in batch {
        let names: Vec<&str> = whole.iter().take(4).filter_map(|y| y.rsplit('\\').next()).collect();
        let sub = format!("{}: {}…", c!("File or link type"), names.join(", "));
        l.push(Leftover {
            name: cf!("{0} file type entry|{0} file type entries", whole.len()),
            sub,
            warning: false,
            selected: true,
            size: 0,
            admin: root != RootKey::CurrentUser,
            what: What::Classes(root, whole),
        });
    }

    let mut add = |what: What, name: String, kind: &str, admin: bool| {
        l.push(Leftover { name, sub: kind.into(), warning: false, selected: true, size: 0, admin, what })
    };
    for root in roots {
        for path in [RUN.to_string(), format!("{RUN}Once")] {
            let Some(k) = root.open(o).and_then(|k| k.look(&path)) else { continue };
            for a in k.names().into_iter().filter(|a| k.s(a).is_some_and(|y| belongs(&path_of(o, &y)))) {
                add(
                    What::RegValue(root, path.clone(), a.clone()),
                    a,
                    c!("Startup entry"),
                    root != RootKey::CurrentUser,
                );
            }
        }
    }
    if let Some(h) = o.lm64.look(SERVICES) {
        for a in h.subkeys() {
            let Some(k) = h.look(&a) else { continue };
            if k.s("ImagePath").is_some_and(|y| belongs(&path_of(o, &y))) {
                let name = k.s("DisplayName").filter(|d| !d.is_empty() && !d.starts_with('@')).unwrap_or(a.clone());
                add(What::Service(a), name, c!("Service"), true);
            }
        }
    }
    for (path, exe) in (o.tasks)() {
        if belongs(&path_of(o, &exe)) {
            add(What::Task(path.clone()), path, c!("Scheduled task"), true);
        }
    }
    if let Some(k) = o.lm64.look(FIREWALL) {
        let mut exes: Vec<String> = k
            .names()
            .iter()
            .filter_map(|a| Some(expand_env(k.s(a)?.split('|').find_map(|p| p.strip_prefix("App="))?)))
            .filter(|y| belongs(y))
            .collect();
        let n = exes.len();
        exes.sort();
        exes.dedup_by(|a, b| equal(a, b));
        if n > 0 {
            let names = exes.iter().map(|y| leaf(Path::new(y))).collect::<Vec<_>>().join(", ");
            add(What::Firewall(exes), cf!("{0} firewall rule|{0} firewall rules", n), &names, true);
        }
    }
    l.sort_by_key(|a| a.section());
    l
}

fn value(root: &Key, path: &str, name: &str) -> Option<String> {
    root.look(path)?.s(name).filter(|s| !s.is_empty())
}

fn back_up(k: &Key, whole: &str, alone: Option<&str>, m: &mut String) -> Res<()> {
    let escape = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    *m += &format!("[{whole}]\r\n");
    for a in k.names().iter().filter(|a| alone.is_none_or(|y| y == *a)) {
        let Some(d) = k.value(a)? else { continue };
        let name = if a.is_empty() { "@".into() } else { format!("\"{}\"", escape(a)) };
        let text_of = d.s().filter(|s| d.reg_type == SZ && !s.contains(['\r', '\n', '\0']));
        let v = match (text_of, d.n()) {
            (Some(s), _) => format!("\"{}\"", escape(&s)),
            (_, Some(n)) if d.reg_type == DWORD => format!("dword:{n:08x}"),
            _ => format!(
                "hex({:x}):{}",
                d.reg_type,
                d.bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(",")
            ),
        };
        *m += &format!("{name}={v}\r\n");
    }
    *m += "\r\n";
    if alone.is_none() {
        for a in k.subkeys() {
            let sub = k.open(&a)?.ok_or_else(|| a.clone())?;
            back_up(&sub, &format!("{whole}\\{a}"), None, m)?;
        }
    }
    Ok(())
}

fn write_backup(trace: &Trace, l: &[&Leftover], o: &Env) -> Res<Option<PathBuf>> {
    let mut m = String::new();
    for a in l {
        let to_write = match &a.what {
            What::Key(k, y) => vec![(*k, y.clone(), None)],
            What::Classes(k, l) => l.iter().map(|y| (*k, y.clone(), None)).collect(),
            What::RegValue(k, y, name) => vec![(*k, y.clone(), Some(name.as_str()))],
            What::Service(h) => vec![(RootKey::Lm64, format!("{SERVICES}\\{h}"), None)],
            _ => continue,
        };
        for (root, path, name) in to_write {
            let Some(kk) = root.open(o) else { continue };
            if let Some(k) = kk.open(&path)? {
                back_up(&k, &root.whole(&path), name, &mut m)?;
            }
            if let Some((top, k)) = default_command(kk, &path) {
                back_up(&k, &root.whole(top), Some(""), &mut m)?;
            }
        }
    }
    if m.is_empty() {
        return Ok(None);
    }
    std::fs::create_dir_all(&o.backup).map_err(io_error)?;
    let name: String =
        trace.name.chars().map(|c| if c.is_alphanumeric() || " .-".contains(c) { c } else { '_' }).take(60).collect();
    let when = timestamp().replace(':', ".");
    let f = (1..)
        .map(|n| o.backup.join(if n == 1 { format!("{when} {name}.reg") } else { format!("{when} {name} {n}.reg") }))
        .find(|f| !f.exists())
        .unwrap();
    let mut b = vec![0xFF, 0xFE];
    b.extend(format!("Windows Registry Editor Version 5.00\r\n\r\n{m}").encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(&f, b).map_err(io_error)?;
    Ok(Some(f))
}

pub fn delete_chosen(v: &Value, o: &Env, notify: Notify) {
    let Some(trace) = Trace::parse(&v["trace"]) else {
        return notify('H', "leftovers", c!("The leftover record is damaged"));
    };
    let checked: Vec<&str> = v["select"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
    let l: Vec<Leftover> = lookup(&trace, o).into_iter().filter(|a| checked.contains(&a.key_id().as_str())).collect();
    delete(&trace, &l, o, notify);
}

pub fn delete(trace: &Trace, l: &[Leftover], o: &Env, notify: Notify) {
    notify('B', "leftovers", &cf!("Deleting {0} leftovers", trace.name));
    if let Err(e) = o.personal_known() {
        return notify('H', "leftovers", &e);
    }
    let limits = Limits::new(o);
    let mut remaining: Vec<String> = vec![];
    let (mut bytes, mut count) = (0, 0);

    let folders: Vec<&Path> =
        l.iter().filter_map(|a| if let What::Folder(y) = &a.what { Some(y.as_path()) } else { None }).collect();
    let l: Vec<&Leftover> = l
        .iter()
        .filter(|a| !matches!(&a.what, What::Folder(y) if folders.iter().any(|k| inside(&y.to_string_lossy(), k))))
        .collect();

    let backup = write_backup(trace, &l, o);
    let mut file: Vec<PathBuf> = vec![];
    for a in &l {
        let recorded = matches!(a.what, What::Key(..) | What::Classes(..) | What::RegValue(..) | What::Service(_));
        if let (true, Err(e)) = (recorded, &backup) {
            remaining.push(cf!("{0}: couldn't be backed up, left alone. {1}", a.name, e));
            continue;
        }
        let r = match &a.what {
            What::Folder(y) if !limits.deletable(y) => Err(c!("Unexpected location").to_string()),
            What::Folder(y) | What::Shortcut(y) => {
                file.push(y.clone());
                continue;
            }
            What::Key(root, path) => delete_key(root.open(o), path),
            What::Classes(root, l) => l.iter().try_for_each(|y| delete_key(root.open(o), y)),
            What::RegValue(root, path, name) => {
                let approved =
                    APPROVED.trim_end_matches("Run").to_string() + if *root == RootKey::Lm32 { "Run32" } else { "Run" };
                if let Some(k) = (if *root == RootKey::Lm32 { Some(&o.lm64) } else { root.open(o) })
                    .and_then(|k| k.open_write(&approved).ok().flatten())
                {
                    let _ = k.delete_value(name);
                }
                root.open(o)
                    .map(|k| k.open_write(path))
                    .transpose()
                    .map(Option::flatten)
                    .and_then(|k| k.map_or(Ok(()), |k| k.delete_value(name)))
            }
            What::Service(name) | What::Task(name) if name.contains('"') => Err(c!("Unexpected location").to_string()),
            What::Service(name) => {
                let _ = (o.tool)("sc.exe", &format!("stop \"{name}\""));
                (o.tool)("sc.exe", &format!("delete \"{name}\""))
            }
            What::Task(name) => (o.tool)("schtasks.exe", &format!("/Delete /F /TN \"{name}\"")),
            What::Firewall(l) => l.iter().try_for_each(|y| {
                (o.tool)("netsh.exe", &format!("advfirewall firewall delete rule name=all program=\"{y}\""))
            }),
        };
        match r {
            Ok(()) => count += 1,
            Err(e) => remaining.push(format!("{}: {e}", a.name)),
        }
    }
    if !file.is_empty() {
        let error = (o.trash)(&file).err();
        for a in &l {
            let (What::Folder(y) | What::Shortcut(y)) = &a.what else { continue };
            if !file.contains(y) {
                continue;
            }
            if y.exists() {
                remaining.push(a.name.clone());
            } else {
                (bytes, count) = (bytes + a.size, count + 1);
                prune_empty_parents(y, &limits);
            }
        }
        if let Some(e) = error.filter(|_| !remaining.is_empty()) {
            remaining.push(e);
        }
    }
    let backup = backup.ok().flatten().map(|y| y.to_string_lossy().into_owned()).unwrap_or_default();
    notify('A', &trace.id, &format!("{bytes}|{count}|{backup}|{}", remaining.join("; ").replace('|', "/")));
}

fn default_command<'a>(root: &Key, path: &'a str) -> Option<(&'a str, Key)> {
    let (top, name) = path.rsplit_once('\\')?;
    let k = root.look(top).filter(|_| top.to_lowercase().ends_with("\\shell"))?;
    k.s("").is_some_and(|v| equal(&v, name)).then_some((top, k))
}

fn delete_key(root: Option<&Key>, path: &str) -> Res<()> {
    let Some(root) = root else { return Ok(()) };

    let top = path
        .rsplit_once('\\')
        .filter(|x| !x.0.is_empty() && !x.1.is_empty())
        .map(|x| x.0)
        .ok_or(c!("Unexpected location"))?;
    let default_value = default_command(root, path).is_some();
    root.delete_branch(path)?;
    if default_value && let Some(k) = root.open_write(top)? {
        k.delete_value("")?;
    }

    if top.split('\\').count() == 2
        && !generic_name(&normalize(top.rsplit('\\').next().unwrap_or("")))
        && root.look(top).is_some_and(|k| k.is_blank())
    {
        let _ = root.delete_subkey(top);
    }
    Ok(())
}

fn prune_empty_parents(y: &Path, limits: &Limits) {
    let Some(u) = y.parent() else { return };
    let in_menu = |k: &str| k.contains("\\start menu\\programs\\") && !k.ends_with("\\startup");
    let known = u.parent().is_some_and(|k| limits.top.contains(&lower(k)));
    if in_menu(&lower(u)) || known && limits.deletable(u) {
        let _ = std::fs::remove_dir(u);
    }
}
