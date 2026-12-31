use crate::common::*;
use crate::ui::Item;
use crate::{c, cf, cleanup, guard, scan};
use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::UI::Shell::*;
use windows::core::HSTRING;

pub const PREFIX: &str = "portable:";
const LEAST: u64 = 150 << 10;
const LARGEST: u64 = 4 << 30;
const FIXED: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Portable {
    pub name: String,
    pub version: String,
    pub company: String,
    pub exe: PathBuf,
    pub target: PathBuf,
    pub size: u64,
}

impl Portable {
    pub fn id(&self) -> String {
        format!("{PREFIX}{}", self.target.display())
    }
    pub fn whole_folder(&self) -> bool {
        self.target != self.exe
    }
}

const PASSED_BY: [&str; 34] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "users",
    "recovery",
    "perflogs",
    "$recycle.bin",
    "system volume information",
    "documents and settings",
    "drivers",
    "driver",
    "nvidia",
    "amd",
    "intel",
    "steamlibrary",
    "steamapps",
    "epic games",
    "gog games",
    "xboxgames",
    "riot games",
    "ubisoft",
    "ea games",
    "node_modules",
    "target",
    "venv",
    "env",
    "build",
    "dist",
    "obj",
    "msys64",
    "cygwin64",
    "windowsapps",
    "backup",
];
const PROJECT: [&str; 9] = [
    ".git",
    "cargo.toml",
    "package.json",
    "pyproject.toml",
    "requirements.txt",
    "cmakelists.txt",
    "go.mod",
    "makefile",
    "pom.xml",
];
const INSTALLERS: [&str; 9] =
    ["setup", "install", "update", "redist", "bootstrap", "self-extract", "sfx", "package launcher", "archive"];

fn away(m: &Metadata) -> bool {
    m.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000 | 0x2 | 0x4) != 0
}

fn unpacks_itself(y: &Path) -> bool {
    use std::io::Read;
    let mut b = vec![];
    let _ = std::fs::File::open(y).and_then(|f| f.take(4096).read_to_end(&mut b));
    b.windows(8).any(|w| w == b".wixburn" || w == b".ndata\0\0")
}

struct Looker<'a> {
    inside: &'a [PathBuf],
    until: Instant,
    found: Vec<Portable>,
}

fn is_app(name: &str, texts: &[String]) -> bool {
    let whole = format!("{name}|{}", texts.join("|")).to_lowercase();
    texts.iter().any(|t| !t.trim().is_empty()) && !INSTALLERS.iter().any(|w| whole.contains(w))
}

impl Looker<'_> {
    fn app(&self, y: &Path, m: &Metadata) -> Option<Portable> {
        let exe = y.to_string_lossy();
        if m.len() < LEAST || away(m) || !exe.to_lowercase().ends_with(".exe") {
            return None;
        }
        let read = |field: &str| scan::file_text(&exe, field).unwrap_or_default().trim().to_string();
        let stem = y.file_stem()?.to_string_lossy().into_owned();
        let (product, told, company) = (read("ProductName"), read("FileDescription"), read("CompanyName"));
        let texts = [product.clone(), told.clone(), read("OriginalFilename"), read("Comments")];
        if !is_app(&stem, &texts) || equal(&stem, "rustdebloat") || unpacks_itself(y) {
            return None;
        }
        let name = [product, told, stem].into_iter().find(|n| !n.is_empty())?;
        let version = [read("ProductVersion"), read("FileVersion")].into_iter().find(|v| !v.is_empty());
        Some(Portable {
            name,
            version: version.unwrap_or_default().replace(", ", "."),
            company,
            exe: y.into(),
            target: y.into(),
            size: m.len(),
        })
    }

    fn look(&mut self, k: &Path, depth: usize, loose: bool) {
        let known = |i: &PathBuf| equal(&i.to_string_lossy(), &k.to_string_lossy());
        if Instant::now() > self.until || self.inside.iter().any(known) {
            return;
        }
        let entries: Vec<_> = std::fs::read_dir(k).into_iter().flatten().flatten().collect();
        let name = |f: &std::fs::DirEntry| f.file_name().to_string_lossy().to_lowercase();
        if !loose && entries.iter().any(|f| PROJECT.contains(&name(f).as_str())) {
            return;
        }
        let mut apps: Vec<Portable> = entries.iter().filter_map(|f| self.app(&f.path(), &f.metadata().ok()?)).collect();
        apps.sort_by_key(|p| std::cmp::Reverse(p.size));
        let several = apps.windows(2).any(|w| !equal(&w[0].name, &w[1].name));
        if let Some(main) = apps.first().cloned().filter(|_| !loose && !several) {
            let size = cleanup::folder_size(k);
            let whole = if size <= LARGEST { Portable { target: k.into(), size, ..main } } else { main };
            self.found.push(whole);
            return;
        }
        self.found.extend(apps);
        for f in entries.iter().filter(|_| depth > 0) {
            let fits = |m: &Metadata| m.is_dir() && !away(m);
            if f.metadata().is_ok_and(|m| fits(&m))
                && !PASSED_BY.contains(&name(f).as_str())
                && !name(f).starts_with('.')
            {
                self.look(&f.path(), depth - 1, false);
            }
        }
    }
}

#[cfg(feature = "selftest")]
pub static STAND_IN: std::sync::Mutex<Vec<(PathBuf, usize)>> = std::sync::Mutex::new(vec![]);

fn places() -> Vec<(PathBuf, usize)> {
    #[cfg(feature = "selftest")]
    return STAND_IN.lock().unwrap().clone();
    #[cfg(not(feature = "selftest"))]
    real_places()
}

fn real_places() -> Vec<(PathBuf, usize)> {
    let mut l: Vec<(PathBuf, usize)> = [&FOLDERID_Desktop, &FOLDERID_Downloads, &FOLDERID_Documents]
        .iter()
        .map(|id| (folder(id), 2))
        .filter(|p| p.0.is_absolute() && answers(&p.0))
        .collect();
    let drives = unsafe { GetLogicalDrives() };
    for n in (0..26u8).filter(|n| drives >> n & 1 == 1) {
        let root = format!("{}:\\", (b'A' + n) as char);
        if unsafe { GetDriveTypeW(&HSTRING::from(&root)) } == FIXED && answers(Path::new(&root)) {
            l.push((root.into(), 2));
        }
    }
    l
}

fn look_in(places: &[(PathBuf, usize)], inside: &[PathBuf], time: Duration) -> Vec<Portable> {
    let mut l = Looker { inside, until: Instant::now() + time, found: vec![] };
    for (k, depth) in places {
        l.look(k, *depth, true);
    }
    let mut found = l.found;
    found.sort_by(|a, b| a.target.cmp(&b.target));
    found.dedup_by(|a, b| a.target == b.target);
    found.sort_by(|a, b| sort_by_name(&a.name, &b.name));
    found
}

fn careful(l: Vec<Portable>, inside: &[PathBuf]) -> Vec<Portable> {
    let shared = |p: &Portable| inside.iter().any(|i| guard::within(i, &p.target));
    let one = |p: Portable| {
        if !p.whole_folder() || !shared(&p) {
            return p;
        }
        let size = std::fs::metadata(&p.exe).map_or(0, |m| m.len());
        Portable { target: p.exe.clone(), size, ..p }
    };
    l.into_iter().map(one).filter(|p| !guard::touches(&p.target)).collect()
}

pub fn find(inside: &[PathBuf]) -> Vec<Portable> {
    careful(look_in(&places(), inside, Duration::from_secs(6)), inside)
}

pub fn item(p: &std::sync::Arc<Portable>) -> Item {
    let place = p.target.to_string_lossy().into_owned();
    Item {
        id: p.id(),
        kind: "portable",
        page: "apps".into(),
        name: p.name.clone(),
        desc: if p.version.is_empty() { place } else { format!("{}, {place}", p.version) },
        selectable: true,
        size: Some(p.size),
        wait_images: true,
        portable: Some(p.clone()),
        ..Default::default()
    }
}

impl Portable {
    pub fn removal(&self) -> String {
        let place = self.target.to_string_lossy().replace('\\', "\\\u{200B}");
        if self.whole_folder() {
            cf!("The whole folder goes to the Recycle Bin: {0}", place)
        } else {
            cf!("Only this file goes to the Recycle Bin: {0}", place)
        }
    }

    pub fn discard(&self, notify: &mut dyn FnMut(char, &str, &str)) {
        let id = self.id();
        notify('B', &id, &cf!("Removing {0}", self.name));
        match cleanup::to_bin(std::slice::from_ref(&self.target)) {
            Ok(()) => notify('T', &id, c!("In the Recycle Bin")),
            Err(e) => notify('H', &id, &e),
        }
    }
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, place: &Path) {
    let k = place.join("portable");
    let tool = system32().join("notepad.exe");
    let other = system32().join("charmap.exe");
    let put = |from: &Path, to: &str| {
        let y = k.join(to);
        std::fs::create_dir_all(y.parent().unwrap()).unwrap();
        std::fs::copy(from, &y).unwrap();
        y
    };
    put(&tool, "Loose.exe");
    put(&tool, "Editor\\editor.exe");
    std::fs::write(k.join("Editor\\data.bin"), vec![0; 5000]).unwrap();
    put(&tool, "Setup\\editor-setup.exe");
    put(&tool, "Project\\out\\made.exe");
    std::fs::write(k.join("Project\\Cargo.toml"), "").unwrap();
    put(&tool, "Known\\known.exe");
    put(&tool, "steamapps\\game.exe");
    std::fs::create_dir_all(k.join("Plain")).unwrap();
    std::fs::write(k.join("Plain\\plain.exe"), vec![0; 300_000]).unwrap();
    let l = look_in(&[(k.clone(), 2)], &[k.join("Known")], Duration::from_secs(20));
    let short: Vec<String> = l.iter().map(|p| p.target.strip_prefix(&k).unwrap().display().to_string()).collect();
    r.check(
        short.len() == 2 && short.contains(&"Loose.exe".into()) && short.contains(&"Editor".into()),
        format!(
            "a loose program and one in its own folder are found, no installer, project, game or known one {short:?}"
        ),
    );
    let editor = l.iter().find(|p| p.whole_folder());
    r.check(
        editor.is_some_and(|p| {
            p.size > 5000 + LEAST && !p.name.is_empty() && !p.version.is_empty() && !p.company.is_empty()
        }),
        format!("with name, version, maker and size {editor:?}"),
    );
    if other.is_file() {
        put(&other, "Editor\\charmap.exe");
        let l = look_in(&[(k.clone(), 2)], &[k.join("Known")], Duration::from_secs(20));
        let shared = l.iter().filter(|p| p.exe.starts_with(k.join("Editor"))).all(|p| !p.whole_folder());
        r.check(shared, "a folder with several programs is never taken as one");
    }
    let outer = Portable { exe: k.join("Editor\\editor.exe"), target: k.join("Editor"), ..Default::default() };
    let kept = careful(vec![outer.clone()], &[k.join("Editor\\Installed")]);
    r.check(
        kept.len() == 1 && !kept[0].whole_folder() && careful(vec![outer.clone()], &[k.join("Other")]) == [outer],
        "a folder that also holds an installed program never goes as a whole",
    );
    let started = Instant::now();
    let now = careful(look_in(&real_places(), &[], Duration::from_secs(6)), &[]);
    r.write(format!(
        "  {} ms on this PC\r\n    {}",
        started.elapsed().as_millis(),
        now.iter().map(|p| format!("{} {}", p.name, p.target.display())).collect::<Vec<_>>().join("\r\n    ")
    ));
}
