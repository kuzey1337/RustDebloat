use crate::common::*;
use crate::download::{Flow, Trouble};
use crate::engine::{list, text_of};
use crate::programs::{Program, RUN, UNINSTALL};
use crate::reg::Key;
use crate::roster::Listed;
use crate::{c, cf, command, download};
use serde_json::Value;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

pub const PREFIX: &str = "store:";
pub const UPDATE: &str = "update:";
const LOOKUP: &str = "--exact --source winget --accept-source-agreements --disable-interactivity";
pub const TAGS: [(&str, &str, char); 11] = [
    ("web", "Browsers", '\u{E774}'),
    ("chat", "Chat", '\u{E8BD}'),
    ("media", "Media", '\u{E768}'),
    ("design", "Design", '\u{E790}'),
    ("office", "Office", '\u{E8A5}'),
    ("tools", "Tools", '\u{E90F}'),
    ("system", "System", '\u{E7F4}'),
    ("security", "Security", '\u{E72E}'),
    ("dev", "Developer", '\u{E943}'),
    ("runtime", "Runtimes", '\u{E950}'),
    ("rust", "Written in Rust", '\u{E9F5}'),
];

#[derive(Clone, Default, Debug)]
pub struct StoreApp {
    pub id: String,
    pub tag: String,
    pub name: String,
    pub desc: String,
    pub breaks: String,
    pub rust: bool,
    pub names: Vec<String>,
    pub codes: Vec<String>,
    pub families: Vec<String>,
    pub github: String,
    pub run: String,
    pub update: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Newer {
    pub id: String,
    pub name: String,
    pub from: String,
    pub to: String,
}

pub fn ours(id: &str) -> bool {
    id.starts_with(PREFIX) || id.starts_with(UPDATE) || id == crate::update::ID
}

pub fn same_name(a: &str, b: &str) -> bool {
    plain_name(a) == plain_name(b)
}

impl StoreApp {
    pub fn parse(x: &Value) -> Res<StoreApp> {
        let texts = |name: &str| list(x, name).iter().filter_map(|v| v.as_str().map(String::from)).collect();
        let a = StoreApp {
            id: text_of(x, "id"),
            tag: text_of(x, "tag"),
            name: text_of(x, "name"),
            desc: text_of(x, "desc"),
            breaks: text_of(x, "breaks"),
            rust: x["rust"].as_bool() == Some(true) || x["tag"] == "rust",
            names: texts("names"),
            codes: texts("codes"),
            families: texts("families"),
            github: text_of(x, "github"),
            run: text_of(x, "run"),
            update: false,
        };
        let clean = |s: &str, extra: &[u8]| s.bytes().all(|b| b.is_ascii_alphanumeric() || extra.contains(&b));
        let slashes = a.id.matches('/').count();
        let ok = clean(&a.id, b".-_+/")
            && slashes == !a.github.is_empty() as usize
            && clean(&a.github, b".-_")
            && clean(&a.run, b"-")
            && !a.id.is_empty()
            && !a.name.is_empty()
            && TAGS.iter().any(|t| t.0 == a.tag);
        if ok { Ok(a) } else { Err(format!("Bad app entry: {}", a.id)) }
    }

    pub fn item_id(&self) -> String {
        format!("{}{}", if self.update { UPDATE } else { PREFIX }, self.id)
    }

    fn fits(&self, e: &Entry) -> bool {
        let id = self.id.to_lowercase();
        let same_key = |k: &str| e.key == k || e.key.strip_prefix(&id).is_some_and(|r| r.starts_with('_'));
        let named = |n: &String| {
            if n.contains(['*', ' ', '.']) { wildcard(n, &e.lower) } else { *n == e.plain }
        };
        same_key(&id)
            || self.codes.iter().any(|c| *c == e.key)
            || self.names.iter().any(named)
            || !e.plain.is_empty() && plain_name(&self.name) == e.plain
    }
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub version: String,
    pub icon: String,
    pub folder: PathBuf,
}

#[derive(Clone, Default)]
pub struct Shelf {
    pub found: HashMap<String, Found>,
    pub browsers: Vec<(String, Found)>,
}

struct Entry {
    key: String,
    lower: String,
    plain: String,
    found: Found,
}
impl Entry {
    fn new(key: &str, found: Found) -> Entry {
        Entry { key: key.to_lowercase(), lower: found.name.to_lowercase(), plain: plain_name(&found.name), found }
    }
}

fn wildcard(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = text.strip_prefix(parts.next().unwrap_or_default()) else { return false };
    let parts: Vec<&str> = parts.collect();
    let Some((end, middle)) = parts.split_last() else { return rest.is_empty() };
    for part in middle {
        let Some(n) = rest.find(part) else { return false };
        rest = &rest[n + part.len()..];
    }
    rest.ends_with(end)
}

fn is_version(word: &str) -> bool {
    let digits = word.strip_prefix('v').unwrap_or(word);
    digits.contains('.') && digits.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn plain_name(name: &str) -> String {
    let (mut outside, mut depth) = (String::new(), 0);
    for c in name.to_lowercase().chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth = (depth - 1).max(0);
                outside.push(' ');
            }
            c if depth == 0 => outside.push(c),
            _ => {}
        }
    }
    let outside = outside.replace("64-bit", " ").replace("32-bit", " ");
    outside
        .split(|c: char| !c.is_alphanumeric() && c != '.')
        .map(|w| w.trim_matches('.'))
        .filter(|w| !["x64", "x86", "arm64", "version"].contains(w) && !is_version(w))
        .flat_map(str::chars)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn icon_path(raw: &str) -> String {
    expand_env(raw.trim()).replace('"', "")
}

fn installed_entries(programs: &[Program]) -> Vec<Entry> {
    let mut l = vec![];
    for root in [Key::hklm(), Key::hklm32(), Key::hkcu()] {
        let Some(all) = root.look(UNINSTALL.trim_end_matches('\\')) else { continue };
        for key in all.subkeys() {
            let Some(k) = all.look(&key) else { continue };
            let Some(name) = k.s("DisplayName").filter(|n| !n.trim().is_empty()) else { continue };
            let known = || programs.iter().find(|p| p.id.ends_with(&format!(":{key}"))).map(|p| p.icon.clone());
            let icon = k.s("DisplayIcon").map(|i| icon_path(&i)).filter(|i| !i.is_empty()).or_else(known);
            let found = Found {
                name: name.trim().into(),
                version: k.s("DisplayVersion").unwrap_or_default().trim().into(),
                icon: icon.unwrap_or_default(),
                folder: PathBuf::new(),
            };
            l.push(Entry::new(&key, found));
        }
    }
    l
}

fn browsers() -> Vec<Entry> {
    let mut l: Vec<Entry> = vec![];
    for root in [Key::hklm(), Key::hkcu()] {
        let Some(all) = root.look("SOFTWARE\\Clients\\StartMenuInternet") else { continue };
        for key in all.subkeys().into_iter().filter(|k| !equal(k, "IEXPLORE.EXE")) {
            let read = |path: &str| all.look(path).and_then(|k| k.s("")).unwrap_or_default();
            let exe = icon_path(&read(&format!("{key}\\shell\\open\\command")));
            let name = read(&key).trim().to_string();
            if !name.is_empty() && is_file(&exe) && !l.iter().any(|e| equal(&e.found.name, &name)) {
                l.push(Entry::new(&key, Found { name, icon: exe, ..Default::default() }));
            }
        }
    }
    l
}

fn packages() -> HashMap<String, Found> {
    let storage = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";
    let Some(all) = Key::hkcu().look(storage) else { return HashMap::new() };
    let mut m = HashMap::new();
    for whole in all.subkeys() {
        let p: Vec<&str> = whole.split('_').collect();
        if p.len() == 5 && !p[3].starts_with("split.") {
            let found = Found { version: p[1].into(), folder: PathBuf::from(&whole), ..Default::default() };
            m.insert(format!("{}_{}", p[0], p[4]).to_lowercase(), found);
        }
    }
    for f in m.values_mut() {
        let root = all.look(&f.folder.to_string_lossy()).and_then(|k| k.s("PackageRootFolder"));
        f.folder = root.map(PathBuf::from).unwrap_or_default();
    }
    m
}

fn portable() -> Vec<Entry> {
    let Some(k) = Key::hkcu().look(RUN) else { return vec![] };
    let entry = |name: String| {
        let command = expand_env(&k.s(&name)?);
        let exe = command.trim_start_matches('"').split('"').next()?;
        let end = exe.to_lowercase().find(".exe")? + 4;
        let icon = exe.get(..end).filter(|y| is_file(y))?.to_string();
        Some(Entry::new("", Found { name, icon, ..Default::default() }))
    };
    k.names().into_iter().filter_map(entry).collect()
}

pub fn look(store: &[StoreApp], programs: &[Program]) -> Shelf {
    let (entries, web, families, own) = (installed_entries(programs), browsers(), packages(), portable());
    let mut shelf = Shelf::default();
    let mut known = vec![false; web.len()];
    for a in store {
        let browser = web.iter().position(|e| a.tag == "web" && a.fits(e));
        if let Some(n) = browser {
            known[n] = true;
        }
        let entry = entries.iter().find(|e| a.fits(e)).map(|e| e.found.clone());
        let running = || own.iter().find(|e| !a.github.is_empty() && a.fits(e)).map(|e| e.found.clone());
        let family = || a.families.iter().find_map(|f| families.get(f)).cloned();
        let by_browser = || browser.map(|n| web[n].found.clone());
        if let Some(found) = entry.or_else(by_browser).or_else(running).or_else(family) {
            shelf.found.insert(a.id.clone(), found);
        }
    }
    let rest = web.into_iter().zip(known).filter(|(_, k)| !k);
    shelf.browsers = rest.map(|(e, _)| (format!("browser:{}", e.key), e.found)).collect();
    shelf
}

static STOP: AtomicBool = AtomicBool::new(false);
pub fn stop(on: bool) {
    STOP.store(on, Ordering::Relaxed);
}
pub fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

#[cfg(not(feature = "selftest"))]
pub mod world {
    use super::*;
    pub fn myself() -> PathBuf {
        exe_path().into()
    }
    pub fn winget() -> Option<String> {
        real_winget()
    }
    pub fn winget_temp() -> PathBuf {
        std::env::temp_dir().join("WinGet")
    }
    pub fn downloads() -> PathBuf {
        folder(&FOLDERID_LocalAppData).join("RustDebloat\\downloads")
    }
    pub fn site(address: &str) -> String {
        address.into()
    }
}
#[cfg(feature = "selftest")]
pub mod world {
    use super::*;
    use std::sync::Mutex;
    pub static STAND_IN: Mutex<Option<String>> = Mutex::new(None);
    pub static SERVER: Mutex<Option<String>> = Mutex::new(None);
    pub fn winget() -> Option<String> {
        STAND_IN.lock().unwrap().clone()
    }
    fn beside(name: &str) -> PathBuf {
        PathBuf::from(winget().unwrap()).parent().unwrap().join(name)
    }
    pub fn myself() -> PathBuf {
        beside("RustDebloat.exe")
    }
    pub fn winget_temp() -> PathBuf {
        beside("temp")
    }
    pub fn downloads() -> PathBuf {
        beside("downloads")
    }
    pub fn site(address: &str) -> String {
        SERVER.lock().unwrap().clone().unwrap_or(address.into())
    }
}
pub use world::winget;
use world::{downloads, site, winget_temp};

fn real_winget() -> Option<String> {
    let alias = folder(&FOLDERID_LocalAppData).join("Microsoft\\WindowsApps\\winget.exe");
    alias.symlink_metadata().ok().map(|_| alias.to_string_lossy().into_owned())
}

fn argument(a: &StoreApp) -> String {
    let (verb, id) = (if a.update { "upgrade" } else { "install" }, &a.id);
    format!(
        "{verb} --id {id} --exact --source winget --silent --disable-interactivity --accept-package-agreements --accept-source-agreements"
    )
}

fn newer_row(s: &str, starts: &[usize]) -> Option<Newer> {
    let h: Vec<char> = s.chars().collect();
    let straight = h.len() > starts[3] && starts[1..].iter().all(|n| h[n - 1] == ' ' && h[*n] != ' ');
    let cell = |n: usize| {
        let end = starts.get(n + 1).copied().unwrap_or(h.len());
        h[starts[n]..end].iter().collect::<String>().trim().to_string()
    };
    let [name, id, from, to] = if straight {
        [cell(0), cell(1), cell(2), cell(3)]
    } else {
        let w: Vec<&str> = s.split_whitespace().collect();
        let (to, rest) = w.split_last()?;
        let from =
            if rest.len() > 1 && rest[rest.len() - 2] == "<" { rest.len() - 2 } else { rest.len().checked_sub(1)? };
        let id = from.checked_sub(1)?;
        [rest[..id].join(" "), rest[id].into(), rest[from..].join(" "), to.to_string()]
    };
    (is_id(&id) && !name.is_empty() && !to.is_empty()).then_some(Newer { id, name, from, to })
}

pub fn is_id(id: &str) -> bool {
    let clean = id.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(&b));
    clean && id.trim_matches('.').contains('.') && !id.starts_with('-')
}

fn table(text: &str) -> Option<(Vec<usize>, Vec<&str>)> {
    let l: Vec<&str> = text.lines().map(|s| s.trim_end().rsplit('\r').next().unwrap_or_default()).collect();
    let n = l.iter().position(|s| s.len() > 20 && s.bytes().all(|b| b == b'-'))?;
    let head: Vec<char> = l[n.checked_sub(1)?].chars().collect();
    let starts = (0..head.len()).filter(|i| head[*i] != ' ' && (*i == 0 || head[i - 1] == ' ')).collect();
    Some((starts, l[n + 1..].to_vec()))
}

fn parse_newer(text: &str) -> Vec<Newer> {
    match table(text) {
        Some((starts, l)) if starts.len() == 4 => l.iter().map_while(|s| newer_row(s, &starts)).collect(),
        _ => vec![],
    }
}

fn known_row(s: &str, starts: &[usize]) -> Option<Listed> {
    let h: Vec<char> = s.chars().collect();
    let straight = h.len() > starts[2] && starts[1..3].iter().all(|n| h[n - 1] == ' ' && h[*n] != ' ');
    let cell = |n: usize| {
        let end = starts.get(n + 1).copied().unwrap_or(h.len()).min(h.len());
        h[starts[n]..end].iter().collect::<String>().trim().to_string()
    };
    let [name, id, version] = if straight {
        [cell(0), cell(1), cell(2)]
    } else {
        let w: Vec<&str> = s.split_whitespace().collect();
        let fits = |n: &usize| is_id(w[*n]) && w[*n].starts_with(|c: char| c.is_ascii_alphabetic());
        let n = (1..w.len()).rev().find(fits)?;
        [w[..n].join(" "), w[n].into(), w.get(n + 1).unwrap_or(&"").to_string()]
    };
    let whole = is_id(&id) && !id.ends_with('.') && !name.is_empty();
    whole.then_some(Listed { name, version, id, publisher: String::new() })
}

fn parse_known(text: &str) -> Vec<Listed> {
    match table(text) {
        Some((starts, l)) if starts.len() > 2 => l.iter().filter_map(|s| known_row(s, &starts)).collect(),
        _ => vec![],
    }
}

pub fn known() -> Option<Vec<Listed>> {
    let arg = "list --source winget --accept-source-agreements --disable-interactivity";
    let (code, output) = command::run(&winget()?, arg, 120, None).ok()?;
    (code == 0).then(|| parse_known(&output))
}

pub fn newer() -> Res<Vec<Newer>> {
    let Some(exe) = winget() else { return Ok(vec![]) };
    let arg = "upgrade --source winget --accept-source-agreements --disable-interactivity";
    let (code, output) = command::run(&exe, arg, 120, None)?;
    match code as u32 {
        0 => Ok(parse_newer(&output)),
        0x8A15_0014 | 0x8A15_002B => Ok(vec![]),
        _ if code == -1 => Err(output),
        n => ending(n, &output).map(|_| vec![]),
    }
}

fn inner_code(output: &str) -> Option<i64> {
    let line = output.lines().map(str::trim).filter(|s| !s.is_empty()).next_back()?;
    let tail = line.trim_end_matches(['.', ' ']).rsplit([' ', ':']).next()?;
    match tail.strip_prefix("0x") {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => tail.parse().ok(),
    }
}

fn ending(code: u32, output: &str) -> Res<(String, bool)> {
    let fine = |note: &str| Ok((note.to_string(), false));
    let cancelled = || Err(c!("You cancelled it, or permission wasn't given.").to_string());
    let busy = || Err(c!("Another install is running. Wait for it to finish.").to_string());
    if code >> 16 != 0x8A15 {
        return match code {
            0 => fine(""),
            1641 | 3010 => Ok((String::new(), true)),
            1602 | 1223 | 0x8007_04C7 | 0x8007_0642 => cancelled(),
            1618 | 0x8007_0652 => busy(),
            n => Err(cf!("Its installer stopped with error {0}.", n as i32)),
        };
    }
    let reason = match code & 0xFFFF {
        0x002B | 0x0061 | 0x010D => return fine(c!("It was already installed.")),
        0x010E => return fine(c!("A newer version was already installed.")),
        0x0109 | 0x010B => return Ok((String::new(), true)),
        0x0005 | 0x010C | 0x006A => return cancelled(),
        0x0102 => return busy(),
        0x0006 | 0x0049 | 0x0108 => {
            return match inner_code(output) {
                Some(n) if n != 0 && n as u32 != code => ending(n as u32, ""),
                _ => Err(c!("Its installer gave an error. Try the installer from its own site.").into()),
            };
        }
        0x0008 | 0x002E | 0x006B | 0x0086 => c!("The download broke off. Check the internet connection."),
        0x0107 => c!("There is no internet connection."),
        0x000F | 0x0045 | 0x004B | 0x006D => {
            c!(
                "The WinGet catalogue can't be reached. If it keeps happening, use Reinstall WinGet under Features and repair."
            )
        }
        0x0010 => c!("There is no version of it for this PC."),
        0x0014 => c!("It's no longer in the WinGet catalogue."),
        0x0011 | 0x005E => {
            c!(
                "The downloaded file isn't the one that was checked, so it wasn't opened. The publisher may have just updated it, try again later."
            )
        }
        0x002D | 0x0060 => c!("The downloaded file didn't pass the security check, so it wasn't opened."),
        0x0019 => c!("It has to be installed as administrator."),
        0x0056 => c!("It can't be installed as administrator."),
        0x003A | 0x010F => c!("A rule on this PC blocks it."),
        0x005C => c!("The downloaded archive couldn't be opened."),
        0x0101 => c!("The program is open. Close it and try again."),
        0x0103 => c!("One of its files is in use. Close the program or restart the PC."),
        0x0104 | 0x0110 => c!("Something it depends on couldn't be installed."),
        0x0105 => c!("The disk is full."),
        0x0106 => c!("There isn't enough memory."),
        0x010A => c!("The PC has to restart before this can be installed."),
        _ => return Err(cf!("WinGet stopped with error {0}.", format!("0x{code:08X}"))),
    };
    Err(reason.into())
}

struct Source {
    id: String,
    version: String,
    url: String,
    hash: String,
    needs: Vec<String>,
}

pub enum End {
    Finished(String, bool),
    Stopped,
}

fn hash_in(line: &str) -> Option<String> {
    let word = line.split_whitespace().next_back()?;
    (word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit())).then(|| word.to_lowercase())
}

fn link_in(line: &str) -> Option<&str> {
    line.split_whitespace().next_back().filter(|w| w.starts_with("https://") || w.starts_with("http://"))
}

fn parse_show(id: &str, text: &str) -> Option<Source> {
    let l: Vec<&str> = text.lines().collect();
    let tail = format!("[{}]", id.to_lowercase());
    let first = l.iter().position(|s| s.trim_end().to_lowercase().ends_with(&tail))?;
    let exact = l[first].trim_end().trim_end_matches(']').rsplit('[').next()?;
    let version = l.get(first + 1)?.split_once(':')?.1.trim();
    let n = (1..l.len()).rev().find(|n| hash_in(l[*n]).is_some() && link_in(l[*n - 1]).is_some())?;
    let plain = |w: &str| w.bytes().all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b));
    let safe =
        |w: &str| !w.is_empty() && !w.contains("..") && !w.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']);
    let needs = l[n + 1..]
        .iter()
        .filter(|s| s.starts_with("        "))
        .filter_map(|s| s.split_whitespace().next())
        .filter(|w| w.contains('.') && plain(w))
        .map(String::from)
        .collect();
    (safe(version) && safe(exact)).then(|| Source {
        id: exact.into(),
        version: version.into(),
        url: link_in(l[n - 1]).unwrap_or_default().into(),
        hash: hash_in(l[n]).unwrap_or_default(),
        needs,
    })
}

impl Source {
    fn ask(exe: &str, id: &str) -> Res<Option<Source>> {
        let arg = format!("show --id {id} {LOOKUP}");
        let (code, output) = command::run_until(exe, &arg, 120, None, &stopped)?;
        match code {
            0 => Ok(parse_show(id, &output)),
            command::HALTED => Ok(None),
            -1 => Err(output),
            n => ending(n as u32, &output).map(|_| None),
        }
    }

    fn place(&self) -> PathBuf {
        winget_temp().join(format!("{}.{}", self.id, self.version))
    }

    fn ready(&self) -> bool {
        let Ok(files) = std::fs::read_dir(self.place()) else { return false };
        let whole = |f: &std::fs::DirEntry| {
            let name = f.file_name().to_string_lossy().to_lowercase();
            name == self.hash || name.starts_with(&format!("{}.{}.", self.id, self.version).to_lowercase())
        };
        files.flatten().filter(whole).any(|f| sha256_file(&f.path()).is_ok_and(|h| equal(&h, &self.hash)))
    }

    fn fetch(&self, item: &str, name: &str, notify: Notify) -> Result<bool, Trouble> {
        if self.ready() {
            return Ok(true);
        }
        let place = self.place();
        let disk = |e| Trouble::Other(io_error(e));
        std::fs::create_dir_all(&place).map_err(disk)?;
        let file = place.join(&self.hash);
        let fine = checked_download(&self.url, &file, &self.hash, (item, name), notify);
        if !matches!(fine, Ok(true)) {
            let _ = std::fs::remove_dir(&place);
        }
        fine
    }

    fn clean(&self) {
        let _ = std::fs::remove_file(self.place().join(&self.hash));
        let _ = std::fs::remove_dir(self.place());
    }
}

pub fn checked_download(
    url: &str,
    file: &Path,
    hash: &str,
    (item, name): (&str, &str),
    notify: Notify,
) -> Result<bool, Trouble> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let mut part = file.as_os_str().to_os_string();
    part.push(format!(".{}.part", COUNT.fetch_add(1, Ordering::Relaxed)));
    let part = PathBuf::from(part);
    notify('B', item, &cf!("Downloading {0}", name));
    let mut watch = |f: Flow| notify('D', item, &format!("{}|{}|{}", f.done, f.total, f.speed));
    if !download::to_file(url, &part, &stopped, &mut watch)? {
        return Ok(false);
    }
    notify('B', item, &cf!("Checking {0}", name));
    if !sha256_file(&part).is_ok_and(|h| equal(&h, hash)) {
        let _ = std::fs::remove_file(&part);
        return Err(Trouble::Other(
            c!(
                "The downloaded file isn't the one that was checked, so it wasn't opened. The publisher may have just updated it, try again later."
            )
            .into(),
        ));
    }
    std::fs::rename(&part, file).map_err(|e| Trouble::Other(io_error(e)))?;
    Ok(true)
}

fn installer_began(line: &str) -> bool {
    !line.contains(['\u{2588}', '\u{2592}']) && line.chars().filter(|h| h.is_alphabetic()).count() > 8
}

fn on_this_pc(exe: &str, id: &str) -> bool {
    let arg = format!("list --id {id} {LOOKUP}");
    command::run_until(exe, &arg, 60, None, &stopped).is_ok_and(|(code, _)| code == 0)
}

fn with_winget(a: &StoreApp, notify: Notify) -> Res<End> {
    let exe = winget().ok_or_else(|| c!("WinGet isn't on this PC.").to_string())?;
    let id = a.item_id();
    let source = Source::ask(&exe, &a.id)?;
    let (mut ready, mut fetched, mut refused) = (false, vec![], None);
    if let Some(s) = source {
        for need in s.needs.iter().filter(|n| !stopped() && !on_this_pc(&exe, n)) {
            if let Ok(Some(other)) = Source::ask(&exe, need) {
                let _ = other.fetch(&id, need, notify);
                fetched.push(other);
            }
        }
        if !stopped() {
            ready = match s.fetch(&id, &a.name, notify) {
                Err(t @ Trouble::Refused(_)) => {
                    refused = Some(t.text());
                    false
                }
                other => other.map_err(|t| t.text())?,
            };
        }
        fetched.push(s);
    }
    if stopped() {
        return Ok(End::Stopped);
    }
    let installing = Cell::new(false);
    let mut downloading = false;
    let install = |notify: &mut dyn FnMut(char, &str, &str)| {
        installing.set(true);
        notify('B', &id, &if a.update { cf!("Updating {0}", a.name) } else { cf!("Installing {0}", a.name) });
        notify('I', &id, "");
    };
    if ready {
        install(notify);
    }
    let mut row = |s: &str| {
        if s.contains("http") && !downloading && !installing.get() {
            downloading = true;
            notify('B', &id, &cf!("Downloading {0}", a.name));
        } else if downloading && !installing.get() && installer_began(s) {
            install(notify);
        }
    };
    let halt = || stopped() && !installing.get();
    let (code, output) = command::run_until(&exe, &argument(a), 3600, Some(&mut row), &halt)?;
    match code {
        command::HALTED => return Ok(End::Stopped),
        -1 => return Err(output),
        _ => {}
    }
    let result = ending(code as u32, &output);
    let (mut note, restart) = result.map_err(|e| refused.filter(|_| !installing.get()).unwrap_or(e))?;
    if a.update && !note.is_empty() {
        note = c!("It was already up to date.").into();
    }
    fetched.iter().for_each(Source::clean);
    Ok(End::Finished(note, restart))
}

pub fn project_page(id: &str) -> String {
    format!("https://github.com/{id}")
}

pub fn asset(release: &Value, name: &str) -> Option<(String, String, String)> {
    let a = list(release, "assets").iter().find(|a| a["name"] == name)?;
    let hash = hash_in(a["digest"].as_str()?.strip_prefix("sha256:")?)?;
    let link = text_of(a, "browser_download_url");
    let ours = link.starts_with(&format!("{}/", site("https://github.com"))) && link.contains("/releases/download/");
    ours.then(|| (link, hash, text_of(release, "tag_name")))
}

pub fn from_github(a: &StoreApp, notify: Notify) -> Res<End> {
    let id = a.item_id();
    let place = downloads();
    std::fs::create_dir_all(&place).map_err(io_error)?;
    let file = place.join(&a.github);
    let url = format!("{}/repos/{}/releases/latest", site("https://api.github.com"), a.id);
    let Some(answer) = download::in_background(&stopped, move || download::to_memory(&url, 8 << 20)) else {
        return Ok(End::Stopped);
    };
    let release: Value = serde_json::from_slice(&answer.map_err(|t| t.text())?).map_err(|e| e.to_string())?;
    let (link, hash, version) = asset(&release, &a.github)
        .ok_or_else(|| c!("Its project page has no file that can be checked, nothing was downloaded.").to_string())?;
    if !checked_download(&link, &file, &hash, (&id, &a.name), notify).map_err(|t| t.text())? {
        return Ok(End::Stopped);
    }
    let mut stream = file.clone().into_os_string();
    stream.push(":Zone.Identifier");
    let _ = std::fs::write(stream, format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={}\r\n", project_page(&a.id)));
    notify('B', &id, &cf!("Starting {0} {1}", a.name, version));
    notify('I', &id, "");
    start(&file, &a.run).map(|(note, restart)| End::Finished(note, restart))
}
fn start(file: &Path, arg: &str) -> Res<(String, bool)> {
    let (file, arg) = (HSTRING::from(file), HSTRING::from(arg));
    let mut b = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(arg.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    if let Err(e) = unsafe { ShellExecuteExW(&mut b) } {
        return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
            c!("You cancelled it, or permission wasn't given.").into()
        } else {
            e.message()
        });
    }
    if arg.is_empty() || b.hProcess.is_invalid() {
        unsafe {
            let _ = CloseHandle(b.hProcess);
        }
        return Ok((c!("Its installer is open, continue there.").into(), false));
    }
    let mut code = 0;
    unsafe {
        WaitForSingleObject(b.hProcess, 60_000);
        let _ = GetExitCodeProcess(b.hProcess, &mut code);
        let _ = CloseHandle(b.hProcess);
    }
    match code {
        259 => Ok((String::new(), false)),
        n => ending(n, ""),
    }
}

pub fn perform(a: &StoreApp, notify: Notify) -> bool {
    let id = a.item_id();
    notify('B', &id, &cf!("Preparing {0}", a.name));
    match if a.github.is_empty() { with_winget(a, notify) } else { from_github(a, notify) } {
        Ok(End::Stopped) => return false,
        Ok(End::Finished(note, restart)) => {
            notify('T', &id, &note);
            if restart {
                notify('R', &id, "");
            }
        }
        Err(e) => notify('H', &id, &e),
    }
    true
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, folder: &Path) {
    let cat = crate::engine::Catalog::load().unwrap();
    let ids: std::collections::HashSet<String> = cat.store.iter().map(|a| a.id.to_lowercase()).collect();
    r.check(ids.len() == cat.store.len() && ids.len() > 700, format!("{} different apps to install", ids.len()));
    r.check(
        TAGS.iter().all(|t| cat.store.iter().any(|a| a.tag == t.0)) && cat.store.iter().all(|a| !a.desc.is_empty()),
        "every group has apps and every app has a description",
    );
    let table = concat!(
        "Ad                Kimlik          S\u{fc}r\u{fc}m    Kullan\u{131}labilir\r\n",
        "--------------------------------------------------\r\n",
        "7-Zip 26.06 (x64) 7zip.7zip       26.06    26.07\r\n",
        "Kiro \u{2026}            Amazon.Kiro     < 1.7.76 1.7.115\r\n",
        "\u{5fae}\u{4fe1} App         Tencent.WeChat  4.0      4.1 beta\r\n",
        "\u{5fae}\u{4fe1}\u{5fae}\u{4fe1}         Tencent.Weixin  4.0      4.1\r\n",
        "4 y\u{fc}kseltme kullan\u{131}labilir.\r\n\r\n",
        "Ad  Kimlik\r\n--------------------------------------------------\r\nDiscord Discord.Discord 1.0 1.1\r\n",
    );
    let l = parse_newer(table);
    let short: Vec<String> = l.iter().map(|x| format!("{} {} {}>{}", x.name, x.id, x.from, x.to)).collect();
    r.check(
        l.len() == 4
            && short[0] == "7-Zip 26.06 (x64) 7zip.7zip 26.06>26.07"
            && l[1].from == "< 1.7.76"
            && l[3].id == "Tencent.Weixin",
        format!("the list of newer versions is read in any language: {short:?}"),
    );
    r.check(parse_newer("No installed package found matching input criteria.").is_empty(), "so is an empty one");
    let bad = serde_json::json!({ "id": "a & calc", "tag": "web", "name": "x", "desc": "" });
    r.check(StoreApp::parse(&bad).is_err(), "an id with a space is rejected");
    for (name, plain) in [
        ("7-Zip 24.08 (x64 edition)", "7zip"),
        ("Mozilla Firefox (x64 tr)", "mozillafirefox"),
        ("Node.js", "nodejs"),
        ("paint.net", "paintnet"),
        ("VLC media player", "vlcmediaplayer"),
        ("Git version 2.51.0", "git"),
    ] {
        r.check(plain_name(name) == plain, format!("{name} -> {}", plain_name(name)));
    }
    r.check(
        wildcard("python 3.13*", "python 3.13.1 (64-bit)")
            && wildcard("*(x64)*", "visual c++ (x64) - 14")
            && !wildcard("node.js", "node.js tools")
            && !wildcard("a*b", "ac"),
        "name patterns",
    );
    let app = |id: &str| cat.store.iter().find(|a| a.id == id).unwrap();
    let entry = |key: &str, name: &str| Entry::new(key, Found { name: name.into(), ..Default::default() });
    r.check(
        app("Brave.Brave").fits(&entry("x", "Brave"))
            && !app("Brave.Brave").fits(&entry("x", "Brave Nightly"))
            && app("Mozilla.Firefox").fits(&entry("mozilla firefox 147.0 (x64 tr)", "Mozilla Firefox (x64 tr)"))
            && app("Discord.Discord").fits(&entry("Discord", "Discord"))
            && app("7zip.7zip").fits(&entry("7-Zip", "7-Zip 24.08 (x64)"))
            && app("fursonek/smooth").fits(&entry("", "Smooth"))
            && app("BurntSushi.ripgrep.MSVC")
                .fits(&entry("BurntSushi.ripgrep.MSVC_Microsoft.Winget.Source_8wekyb3d8bbwe", "RipGrep MSVC")),
        "installed programs are matched to the catalogue",
    );
    let started = std::time::Instant::now();
    let shelf = look(&cat.store, &crate::programs::run_scan(&crate::programs::Env::real(None)));
    let mut names: Vec<&str> = shelf.found.keys().map(String::as_str).collect();
    names.sort();
    r.write(format!("  {} ms, installed: {}", started.elapsed().as_millis(), names.join(", ")));
    r.write(format!("  other browsers: {:?}", shelf.browsers));
    r.write(format!("  winget: {:?}", real_winget()));
    r.check(
        ending(0, "") == Ok((String::new(), false)) && ending(3010, "") == Ok((String::new(), true)),
        "a clean finish",
    );
    r.check(ending(0x8A15_0109, "").is_ok_and(|x| x.1), "a restart is passed on");
    r.check(ending(0x8A15_0061, "").is_ok_and(|x| !x.0.is_empty()), "already installed isn't an error");
    let failed = "Starting package install...\nInstaller failed with exit code: 1603";
    r.check(ending(0x8A15_0006, failed).is_err_and(|e| e.contains("1603")), "the installer's own error is shown");
    r.check(
        ending(0x8A15_0006, "Installer failed with exit code: 1602").is_err_and(|e| e.contains("cancelled")),
        "a cancelled installer",
    );
    let reasons = [
        8, 0x10, 0x11, 0x14, 0x19, 0x2D, 0x3A, 0x45, 0x56, 0x5C, 0x60, 0x101, 0x103, 0x104, 0x105, 0x106, 0x107, 0x10A,
    ];
    let texts: std::collections::HashSet<String> =
        reasons.iter().filter_map(|n| ending(0x8A15_0000 | n, "").err()).collect();
    r.check(
        texts.len() >= reasons.len() - 1 && texts.iter().all(|m| !m.contains("0x")),
        "every known failure has a reason",
    );
    r.check(ending(0x8A15_0999, "").is_err_and(|e| e.contains("0x8A150999")), "an unknown failure shows its code");
    let bare: Vec<&str> = cat
        .store
        .iter()
        .map(|a| a.id.as_str())
        .filter(|id| crate::icon::bundled(id).and_then(crate::icon::picture).is_none())
        .collect();
    r.check(bare.is_empty(), format!("every app has an icon, except {bare:?}"));
    r.check(
        crate::icon::ICONS
            .iter()
            .all(|i| ids.contains(&i.0.to_lowercase().replace('_', "/")) || ids.contains(&i.0.to_lowercase())),
        "no icon is left from a removed app",
    );
    let hash = "4ECF269CF8D492DF9A1E5C8B52658A2B531BB18CB7739045229707FA3D8C76B6";
    let text = format!(
        "Bulundu yt-dlp [yt-dlp.yt-dlp]\nSürüm: 2026.12.12\nAna Sayfa: https://example.com\nYükleyici:\n  Yükleyici Url: https://example.com/a/yt-dlp.exe\n  Yükleyici SHA256: {hash}\n  Bağımlılıklar: \n    - Paket Bağımlılıkları: \n        DenoLand.Deno\n        Microsoft.VCRedist.2015+.x64 [>= 14.51.0]\n"
    );
    let s = parse_show("yt-dlp.yt-dlp", &text);
    r.check(
        s.is_some_and(|s| {
            s.version == "2026.12.12"
                && s.url == "https://example.com/a/yt-dlp.exe"
                && s.hash == hash.to_lowercase()
                && s.needs == ["DenoLand.Deno", "Microsoft.VCRedist.2015+.x64"]
        }),
        "the installer's address, checksum and needs are read in any language",
    );
    r.check(
        parse_show("yt-dlp.yt-dlp", &text.replace("2026.12.12", "..\\..\\x")).is_none()
            && parse_show("other.app", &text).is_none(),
        "a version that isn't a folder name is refused",
    );
    let release = serde_json::json!({ "tag_name": "v1", "assets": [
        { "name": "a.exe", "digest": format!("sha256:{hash}"), "browser_download_url": "https://github.com/a/b/releases/download/v1/a.exe" },
        { "name": "b.exe", "digest": null, "browser_download_url": "https://github.com/a/b/releases/download/v1/b.exe" },
        { "name": "c.exe", "digest": format!("sha256:{hash}"), "browser_download_url": "https://github.com.example.com/a/releases/download/v1/c.exe" },
    ] });
    r.check(
        asset(&release, "a.exe").is_some_and(|x| x.1 == hash.to_lowercase() && x.2 == "v1")
            && asset(&release, "b.exe").is_none()
            && asset(&release, "c.exe").is_none(),
        "a release without a checksum or from another address is refused",
    );
    crate::selftest_pages::downloads(r, folder);
}

#[cfg(feature = "selftest")]
pub fn addresses(r: &mut crate::selftest::Report) {
    let cat = crate::engine::Catalog::load().unwrap();
    let Some(exe) = real_winget() else { return r.write("  WinGet isn't on this PC, no address was asked") };
    let queue = std::sync::Mutex::new(cat.store.iter().filter(|a| a.github.is_empty()).collect::<Vec<_>>());
    let results = std::sync::Mutex::new(vec![]);
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                loop {
                    let Some(a) = queue.lock().unwrap().pop() else { return };
                    let answer = match Source::ask(&exe, &a.id) {
                        Ok(Some(s)) => match download::Reply::open(&s.url, 0, true) {
                            Ok(x) if x.status == 200 => Ok(x.size),
                            Ok(x) => Err(format!("status {} from {}", x.status, s.url)),
                            Err(t) => Err(format!("{t:?} from {}", s.url)),
                        },
                        other => Err(format!("no address: {:?}", other.err())),
                    };
                    results.lock().unwrap().push((a.id.clone(), answer));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort();
    for (id, answer) in &results {
        r.check(answer.is_ok(), format!("{id}: {answer:?}"));
    }
    r.write(format!("  {} of {} answer", results.iter().filter(|x| x.1.is_ok()).count(), results.len()));
}
