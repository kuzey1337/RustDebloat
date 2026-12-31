use crate::common::*;
use crate::deed::Deed;
use crate::download::Flow;
use crate::frame::*;
use crate::games::Background;
use crate::gaming::{Switch, Tuning};
use crate::hosts::{self, Hosts};
use crate::install::{self, StoreApp};
use crate::installed::Installed;
use crate::iso::{self, After, Source, Wishes};
use crate::menu::{self, Entry, PLACES};
use crate::net::{self, Backup, Reading, SERVERS};
use crate::roster::{self, Listed};
use crate::ui::*;
use crate::{admin, c, cf, dns, lang, scan};
use serde_json::json;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

pub struct Kit {
    pub id: &'static str,
    pub group: usize,
    pub page: &'static str,
    pub glyph: char,
    pub name: &'static str,
    pub desc: &'static str,
    pub benefit: &'static str,
    pub button: &'static str,
    pub admin: bool,
}

pub const GROUPS: [&str; 2] = ["Internet", "This PC"];

pub const KITS: [Kit; 7] = [
    Kit {
        id: "tool:dns",
        group: 0,
        page: "tools",
        glyph: '\u{EC4A}',
        name: "DNS speed",
        desc: "Measures DNS servers from this PC and switches to the one you pick",
        benefit: "Sites start opening sooner with a server that answers quickly. Downloads and ping in games stay the same.",
        button: "Measure",
        admin: true,
    },
    Kit {
        id: "tool:ping",
        group: 0,
        page: "tools",
        glyph: '\u{E9D9}',
        name: "Ping and packet loss",
        desc: "Tests your router, the internet and any address you type",
        benefit: "Shows where a slow or stuttering connection comes from. If your router already loses packets, the problem is at home and not at your provider.",
        button: "Test",
        admin: false,
    },
    Kit {
        id: "tool:hosts",
        group: 0,
        page: "tools",
        glyph: '\u{E774}',
        name: "HOSTS file",
        desc: "Blocks sites or sends a name to an address, in every browser and app",
        benefit: "Blocks a site for the whole PC without an extension, or gives a device at home a name.",
        button: "Edit",
        admin: true,
    },
    Kit {
        id: "tool:network",
        group: 0,
        page: "tools",
        glyph: '\u{E968}',
        name: "Network backup",
        desc: "Saves your addresses, DNS, proxy and HOSTS file, and brings them back",
        benefit: "Worth doing before a format or before trying network settings, so you don't have to type them again.",
        button: "Open",
        admin: true,
    },
    Kit {
        id: "tool:programs",
        group: 1,
        page: "tools",
        glyph: '\u{E71D}',
        name: "Program list",
        desc: "Saves what is installed, and installs what is missing from a saved list",
        benefit: "After a format, open the list and get your programs back in one go. It keeps names and versions, not your files or settings.",
        button: "Open",
        admin: false,
    },
    Kit {
        id: "tool:menu",
        group: 1,
        page: "menu",
        glyph: '\u{E8FD}',
        name: "Your own programs in the menu",
        desc: "Adds your own programs to the menu of files, folders and the desktop",
        benefit: "Opens a file or folder in the program you want with two clicks.",
        button: "Edit",
        admin: false,
    },
    Kit {
        id: "tool:iso",
        group: 1,
        page: "tools",
        glyph: '\u{E958}',
        name: "Windows ISO",
        desc: "Builds an install ISO with your account, choices and settings in it",
        benefit: "Windows installs with fewer questions and is already set up at the first sign-in.",
        button: "Build",
        admin: false,
    },
];

pub fn locate(id: &str) -> Option<&'static Kit> {
    KITS.iter().find(|t| t.id == id)
}

pub fn items() -> Vec<Item> {
    let one = |t: &Kit| Item {
        id: t.id.into(),
        kind: "tool",
        page: t.page.into(),
        name: lang::translate(t.name).into(),
        desc: lang::translate(t.desc).into(),
        benefit: lang::translate(t.benefit).into(),
        button: Some(t.button),
        ..Default::default()
    };
    KITS.iter().map(one).collect()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FileKind {
    Setup,
    Program,
    Iso,
    Data,
}

pub struct Change {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub group: String,
    pub ops: Vec<String>,
}
impl Change {
    fn tool(id: &str, name: &str, ops: Vec<String>) -> Change {
        Change { id: id.into(), name: name.into(), kind: "tool", group: String::new(), ops }
    }
}

pub enum News {
    Speed(String, Reading),
    Ping(String, Res<Reading>),
    Here(Vec<Listed>),
    Source(Res<Source>),
    Written(u64, u64),
    Built(PathBuf, Res<()>),
    Game(Vec<Switch>, Vec<Background>),
}

pub struct Server {
    pub name: String,
    pub addresses: String,
    pub id: &'static str,
    pub read: Option<Reading>,
}

pub struct Target {
    pub name: String,
    pub host: String,
    pub read: Option<Res<Reading>>,
}

pub struct Maker {
    pub source: Option<Source>,
    pub checking: bool,
    pub quiet: bool,
    pub old_hardware: bool,
    pub after: After,
    pub target: PathBuf,
    pub building: Option<(Instant, Flow)>,
}

pub enum Work {
    Dns { l: Vec<Server>, now: String, chosen: String, left: usize },
    Ping { l: Vec<Target>, left: usize },
    Hosts { now: Hosts, was: Hosts },
    Network(Backup),
    Restore(Backup),
    Menu(Vec<Entry>),
    NewEntry { exe: String, places: [bool; PLACES.len()] },
    Programs(Option<Vec<Listed>>),
    Missing { l: Vec<Listed>, chosen: Vec<bool> },
    Iso(Maker),
    Game(Tuning),
}

pub struct Tool {
    pub no: u32,
    pub work: Work,
    pub note: String,
    stop: Arc<AtomicBool>,
}

impl Tool {
    pub fn new(work: Work) -> Tool {
        static COUNT: AtomicU32 = AtomicU32::new(1);
        Tool { no: COUNT.fetch_add(1, Ordering::Relaxed), work, note: String::new(), stop: Default::default() }
    }
    pub fn halt(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn is_building(&self) -> bool {
        matches!(&self.work, Work::Iso(m) if m.building.is_some())
    }
}
impl Drop for Tool {
    fn drop(&mut self) {
        self.halt();
    }
}

#[derive(Clone)]
pub struct Line {
    no: u32,
    stop: Arc<AtomicBool>,
    messenger: Messenger,
}
impl Line {
    pub fn tell(&self, n: News) {
        self.messenger.send(Message::News(self.no, n));
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

const MOST_ROWS: usize = 300;
const PINGS: usize = 20;
const BLOCKING: [&str; 4] = ["0.0.0.0", "127.0.0.1", "::", "::1"];
const DOWNLOAD_PAGE: &str = "https://www.microsoft.com/software-download/windows11";

const CHOOSE: usize = 1;
const PAGE: usize = 2;
const QUIET: usize = 3;
const OLD: usize = 4;
const AFTER: usize = 5;
const AFTERS: [(After, &str, &str); 3] = [
    (After::ThisPc, "Apply what this PC has now", "Settings, removed apps and apps from the catalogue"),
    (After::Suggested, "Apply what suits that PC", "The same as Suggested for this PC on Home"),
    (After::Nothing, "Leave Windows as it is", ""),
];

pub fn row(name: &str, sub: &str) -> Row {
    Row { name: name.into(), sub: sub.into(), ..Default::default() }
}
pub fn part(name: &str) -> Row {
    Row { name: name.into(), section: true, ..Default::default() }
}

fn time(ms: f32) -> String {
    let n = if ms < 9.95 { lang::decimal(format!("{ms:.1}")) } else { format!("{ms:.0}") };
    cf!("{0} ms", n)
}
fn answer(read: Option<&Reading>) -> String {
    match read.map(|r| r.ms) {
        None => c!("measuring").into(),
        Some(None) => c!("no answer").into(),
        Some(Some(ms)) => time(ms),
    }
}

fn place(automatic: &str, dns: &str) -> String {
    format!("{automatic}, DNS {dns}")
}

fn known(l: &[Server], addresses: &str) -> Option<String> {
    let given = dns::addresses(addresses);
    let first = |s: &&Server| dns::addresses(&s.addresses).first().is_some_and(|a| given.contains(a));
    l.iter().find(first).map(|s| s.addresses.clone())
}

impl Work {
    pub fn dns() -> Work {
        let one =
            |s: &(&str, &str, &'static str)| Server { name: s.0.into(), addresses: s.1.into(), id: s.2, read: None };
        let mut l: Vec<Server> = SERVERS.iter().map(one).collect();
        let mut now = net::in_use();
        match known(&l, &now) {
            Some(addresses) => now = addresses,
            None if !now.is_empty() => {
                let name = c!("Your DNS").into();
                l.insert(0, Server { name, addresses: now.clone(), id: "", read: None });
            }
            None => {}
        }
        Work::Dns { l, chosen: now.clone(), now, left: 0 }
    }

    pub fn ping() -> Work {
        let one = |name: &str, host: String| Target { name: name.into(), host, read: None };
        let mut l: Vec<Target> = net::router().map(|a| one(c!("Your router"), a.to_string())).into_iter().collect();
        l.push(one("Cloudflare", "1.1.1.1".into()));
        l.push(one("Google", "8.8.8.8".into()));
        Work::Ping { l, left: 0 }
    }

    fn face(&self) -> Dialog {
        let close = Some((c!("Close"), Later::Close));
        let cancel = Some((c!("Cancel"), Later::Close));
        match self {
            Work::Dns { l, now, chosen, left } => {
                let best = l.iter().filter_map(|s| s.read?.ms).fold(f32::MAX, f32::min);
                let one = |(n, s): (usize, &Server)| {
                    let mut sub = s.addresses.replace(',', ", ");
                    if let Some(r) = s.read.filter(|r| r.ms.is_some() && r.lost > 0) {
                        sub += &format!(", {}", cf!("{0}% lost", r.lost));
                    }
                    let fastest = *left == 0 && s.read.is_some_and(|r| r.ms == Some(best));
                    Row {
                        name: if s.addresses == *now { cf!("{0}, in use", s.name) } else { s.name.clone() },
                        sub,
                        right: answer(s.read.as_ref()),
                        tone: Some(if fastest { GREEN } else { TEXT2 }),
                        checked: Some(s.addresses == *chosen),
                        radio: true,
                        who: (n, 0),
                        ..Default::default()
                    }
                };
                Dialog {
                    title: c!("DNS speed").into(),
                    sub: c!("How long each server takes to answer from this PC, less is better. It changes how fast sites start opening, not your download speed.").into(),
                    rows: l.iter().enumerate().map(one).collect(),
                    input: Some(String::new()),
                    hint: c!("Another DNS address"),
                    enter: Some(c!("Add")),
                    extra: Some(c!("Measure again")).filter(|_| *left == 0),
                    accept: Some((c!("Use this DNS"), Later::Close)),
                    blocked: chosen == now || chosen.is_empty(),
                    cancel: close,
                    ..Default::default()
                }
            }
            Work::Ping { l, left } => {
                let one = |t: &Target| {
                    let (mut sub, mut risk, mut right) = (vec![], 0, c!("measuring").to_string());
                    if t.name != t.host {
                        sub.push(t.host.clone());
                    }
                    match &t.read {
                        Some(Ok(r)) => {
                            if r.ms.is_some() {
                                sub.push(cf!("jitter {0}", time(r.jitter)));
                            }
                            sub.push(cf!("{0}% lost", r.lost));
                            (risk, right) = ((r.lost > 0) as u8, answer(Some(r)));
                        }
                        Some(Err(e)) => {
                            sub.push(e.clone());
                            (risk, right) = (1, String::new());
                        }
                        None => {}
                    }
                    Row { right, risk, tone: Some(TEXT), ..row(&t.name, &sub.join(", ")) }
                };
                Dialog {
                    title: c!("Ping and packet loss").into(),
                    sub: c!("Ping is how long an answer takes and jitter is how much that changes. Lost packets are what you notice as stutter in games and calls.").into(),
                    rows: l.iter().map(one).collect(),
                    input: Some(String::new()),
                    hint: c!("A site or an address"),
                    enter: Some(c!("Test")),
                    extra: Some(c!("Test again")).filter(|_| *left == 0),
                    cancel: close,
                    ..Default::default()
                }
            }
            Work::Hosts { now, was } => {
                let l = now.entries();
                let one = |(n, e): &(usize, hosts::Entry)| {
                    let blocks = BLOCKING.contains(&e.address.as_str());
                    let sub = if blocks { cf!("Blocked, {0}", e.address) } else { e.address.clone() };
                    Row { checked: Some(e.on), button: Some(c!("Remove")), who: (*n, 0), ..row(&e.names, &sub) }
                };
                let mut rows: Vec<Row> = l.iter().rev().take(MOST_ROWS).map(one).collect();
                if l.len() > MOST_ROWS {
                    let more = cf!("{0} older lines aren't shown, they stay in the file.", l.len() - MOST_ROWS);
                    rows.push(row(&more, ""));
                }
                Dialog {
                    title: c!("HOSTS file").into(),
                    sub: c!(
                        "Windows looks here before it asks DNS. Type a site to block it, or an address and a name."
                    )
                    .into(),
                    rows,
                    input: Some(String::new()),
                    hint: c!("example.com, or 192.168.1.5 nas"),
                    enter: Some(c!("Add")),
                    accept: Some((c!("Save"), Later::Close)),
                    blocked: now == was,
                    cancel: if now == was { close } else { cancel },
                    ..Default::default()
                }
            }
            Work::Network(b) => Dialog {
                title: c!("Network backup").into(),
                sub: c!(
                    "Your addresses, DNS, proxy and HOSTS file go into one file. Open it here later to bring them back."
                )
                .into(),
                rows: b.adapters.iter().map(|a| row(&a.0, &place(&a.1, &a.2))).collect(),
                extra: Some(c!("Open a backup")),
                accept: Some((c!("Save to a file"), Later::Close)),
                cancel: close,
                ..Default::default()
            },
            Work::Restore(b) => {
                let one = |a: &(String, String, String, bool)| Row {
                    right: if a.3 { "" } else { c!("not on this PC") }.into(),
                    ..row(&a.0, &place(&a.1, &a.2))
                };
                Dialog {
                    title: c!("Restore the network").into(),
                    sub: cf!(
                        "Saved on {0}. Addresses, DNS, proxy and the HOSTS file go back to this. You can undo it from History.",
                        lang::date(&b.saved)
                    ),
                    rows: b.adapters.iter().map(one).collect(),
                    accept: Some((c!("Restore"), Later::Close)),
                    blocked: b.ops.is_empty(),
                    cancel,
                    ..Default::default()
                }
            }
            Work::Menu(l) => {
                let one = |(n, e): (usize, &Entry)| {
                    let places: Vec<&str> = e.places.iter().map(|p| lang::translate(PLACES[*p].name)).collect();
                    let sub = format!("{}\n{}", places.join(", "), e.exe.replace('\\', "\\\u{200B}"));
                    Row { button: Some(c!("Remove")), who: (n, 0), ..row(&e.name, &sub) }
                };
                let about = c!(
                    "Your own programs in the right-click menu. In Windows 11 they are under Show more options, unless you use the classic menu."
                );
                let none = c!("Nothing is added yet.");
                Dialog {
                    title: c!("Right-click menu").into(),
                    sub: if l.is_empty() { format!("{about} {none}") } else { about.into() },
                    rows: l.iter().enumerate().map(one).collect(),
                    accept: Some((c!("Add a program"), Later::Close)),
                    cancel: close,
                    ..Default::default()
                }
            }
            Work::NewEntry { exe, places } => {
                let one = |(n, on): (usize, &bool)| Row {
                    checked: Some(*on),
                    who: (n, 0),
                    ..row(lang::translate(PLACES[n].name), "")
                };
                Dialog {
                    title: c!("Add to the right-click menu").into(),
                    sub: exe.replace('\\', "\\\u{200B}"),
                    rows: places.iter().enumerate().map(one).collect(),
                    input: Some(program_name(exe)),
                    hint: c!("Name in the menu"),
                    accept: Some((c!("Add"), Later::Close)),
                    blocked: !places.contains(&true),
                    cancel,
                    ..Default::default()
                }
            }
            Work::Programs(l) => Dialog {
                title: c!("Program list").into(),
                sub: match l {
                    None => c!("Reading the installed programs, it takes a few seconds.").into(),
                    Some(l) => {
                        let free = l.iter().filter(|x| !x.id.is_empty()).count();
                        cf!(
                            "{0} programs are installed, WinGet can bring back {1} of them. Save the list, then open it after a format to install what is missing.",
                            l.len(),
                            free
                        )
                    }
                },
                extra: Some(c!("Open a list")).filter(|_| l.is_some()),
                accept: Some((c!("Save to a file"), Later::Close)),
                blocked: l.is_none(),
                cancel: close,
                ..Default::default()
            },
            Work::Missing { l, chosen } => {
                let about = |x: &Listed| {
                    let parts = [x.publisher.as_str(), x.version.as_str()];
                    parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
                };
                let mut rows = vec![];
                let (own, other): (Vec<usize>, Vec<usize>) = (0..l.len()).partition(|n| !l[*n].id.is_empty());
                let count = chosen.iter().filter(|on| **on).count();
                if !own.is_empty() {
                    rows.push(Row { right: own.len().to_string(), ..part(c!("Can be installed")) });
                }
                for n in own {
                    rows.push(Row { checked: Some(chosen[n]), who: (n, 0), ..row(&l[n].name, &about(&l[n])) });
                }
                if !other.is_empty() {
                    let name = c!("Not in WinGet, get these from their own site");
                    rows.push(Row { right: other.len().to_string(), ..part(name) });
                }
                rows.extend(other.into_iter().map(|n| row(&l[n].name, &about(&l[n]))));
                Dialog {
                    title: cf!("{0} program is missing|{0} programs are missing", l.len()),
                    sub: c!("The newest versions are installed. Installing means you accept each app's licence terms.")
                        .into(),
                    rows,
                    footer: cf!("{0} selected", count),
                    accept: Some((c!("Install"), Later::Close)),
                    blocked: count == 0,
                    cancel,
                    ..Default::default()
                }
            }
            Work::Iso(m) => m.face(),
            Work::Game(t) => t.face(),
        }
    }
}

impl Maker {
    pub fn new() -> Maker {
        Maker {
            source: None,
            checking: false,
            quiet: true,
            old_hardware: false,
            after: After::ThisPc,
            target: PathBuf::new(),
            building: None,
        }
    }

    fn face(&self) -> Dialog {
        if let Some((since, flow)) = self.building {
            let phase = if flow.total > 0 { Phase::Downloading } else { Phase::Preparing };
            return Dialog {
                title: c!("Building the ISO").into(),
                sub: self.target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                bar: Some((0, 1)),
                progress: Some(Progress { phase, since, flow }),
                stop: Some(false),
                ..Default::default()
            };
        }
        let about = match &self.source {
            _ if self.checking => c!("Checking").into(),
            Some(s) => {
                let name = s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                format!("{name}, {}", crate::cleanup::format_size(s.size))
            }
            None => c!("Not chosen yet").into(),
        };
        let button = |code: usize, m: &'static str, name: &str, sub: &str| Row {
            button: Some(m),
            who: (code, 0),
            ..row(name, sub)
        };
        let tick =
            |code: usize, on: bool, name: &str, sub: &str| Row { checked: Some(on), who: (code, 0), ..row(name, sub) };
        let mut rows = vec![
            button(CHOOSE, c!("Choose"), c!("Windows 10 or 11 ISO"), &about),
            button(PAGE, c!("Open page"), c!("Don't have one?"), c!("Microsoft offers it for free on its own site.")),
            part(c!("During setup")),
            tick(QUIET, self.quiet, c!("Skip the privacy questions"), c!("They are answered with no.")),
            tick(
                OLD,
                self.old_hardware,
                c!("Install on PCs Windows 11 doesn't support"),
                c!("Skips the TPM, Secure Boot and memory checks. Microsoft doesn't promise updates for such PCs."),
            ),
            part(c!("At the first sign-in")),
        ];
        rows.extend(AFTERS.iter().enumerate().map(|(n, a)| Row {
            radio: true,
            ..tick(
                AFTER + n,
                self.after == a.0,
                lang::translate(a.1),
                if a.2.is_empty() { "" } else { lang::translate(a.2) },
            )
        }));
        Dialog {
            title: c!("Windows ISO").into(),
            sub: c!("Makes a changed copy, your own ISO stays as it is. Type a name to get a local account without a password, or leave it empty and Windows asks as usual.").into(),
            rows,
            input: Some(String::new()),
            hint: c!("Account name"),
            accept: Some((c!("Build"), Later::Close)),
            blocked: self.source.is_none() || self.checking,
            cancel: Some((c!("Close"), Later::Close)),
            ..Default::default()
        }
    }
}

fn program_name(exe: &str) -> String {
    let told = scan::file_text(exe, "FileDescription").filter(|n| !n.trim().is_empty());
    let stem = || Path::new(exe).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    menu::clean_name(&told.unwrap_or_else(stem))
}

impl Ui {
    pub fn work(&mut self) -> Option<&mut Work> {
        Some(&mut self.dialog.as_mut()?.tool.as_mut()?.work)
    }
    pub fn line(&self) -> Option<Line> {
        let t = self.dialog.as_ref()?.tool.as_ref()?;
        Some(Line { no: t.no, stop: t.stop.clone(), messenger: self.messenger.clone() })
    }
    fn typed(&self) -> String {
        self.dialog.as_ref().and_then(|p| p.input.clone()).unwrap_or_default().trim().to_string()
    }
    pub fn say(&mut self, note: &str) {
        if let Some(t) = self.dialog.as_mut().and_then(|p| p.tool.as_mut()) {
            t.note = note.into();
        }
        self.renew_tool();
    }
    fn empty_field(&mut self) {
        if let Some(p) = &mut self.dialog {
            p.input = Some(String::new());
        }
        self.requests.push(Request::FillName(String::new()));
        self.requests.push(Request::FocusName);
    }

    pub fn open_tool(&mut self, work: Work) {
        let mut p = work.face();
        p.tool = Some(Tool::new(work));
        settle(&mut p);
        self.open_dialog(p);
    }

    fn renew_tool(&mut self) {
        let Some(mut old) = self.dialog.take() else { return };
        let Some(tool) = old.tool.take() else {
            self.dialog = Some(old);
            return;
        };
        let mut p = tool.work.face();
        p.input = p.input.map(|own| old.input.take().unwrap_or(own));
        (p.scroll, p.order, p.note) = (old.scroll, old.order, tool.note.clone());
        if tool.stop.load(Ordering::Relaxed) {
            p.stop = p.stop.map(|_| true);
        }
        p.tool = Some(tool);
        settle(&mut p);
        self.dialog = Some(p);
    }

    pub fn start_tool(&mut self, id: &str) {
        match id {
            "tool:dns" => {
                self.open_tool(Work::dns());
                self.ask_servers(None);
            }
            "tool:ping" => {
                self.open_tool(Work::ping());
                self.ask_hosts(None);
            }
            "tool:hosts" => match Hosts::read() {
                Ok(now) => self.open_tool(Work::Hosts { was: now.clone(), now }),
                Err(e) => self.message(c!("HOSTS file"), &e),
            },
            "tool:network" => {
                if let Some(b) = net::read_backup(&net::backup()) {
                    self.open_tool(Work::Network(b));
                }
            }
            "tool:menu" => self.open_tool(Work::Menu(menu::list())),
            "tool:programs" => {
                self.open_tool(Work::Programs(None));
                let here = |s: &scan::ScanResult| -> Vec<Installed> {
                    s.installed.iter().filter_map(|p| p.desktop.as_deref().cloned()).collect()
                };
                let l = self.last.as_ref().map(here).unwrap_or_default();
                if let Some(line) = self.line() {
                    std::thread::spawn(move || line.tell(News::Here(roster::gather(&l))));
                }
            }
            "tool:iso" => self.open_tool(Work::Iso(Maker::new())),
            _ => {}
        }
    }

    fn ask_servers(&mut self, only: Option<&str>) {
        let Some(line) = self.line() else { return };
        if let Some(Work::Dns { l, left, .. }) = self.work() {
            for s in l.iter_mut().filter(|s| only.is_none_or(|o| o == s.addresses)) {
                (s.read, *left) = (None, *left + 1);
                let (line, addresses) = (line.clone(), s.addresses.clone());
                std::thread::spawn(move || {
                    let read = net::dns_speed(&addresses);
                    line.tell(News::Speed(addresses, read));
                });
            }
        }
        self.renew_tool();
    }

    fn ask_hosts(&mut self, only: Option<&str>) {
        let Some(line) = self.line() else { return };
        if let Some(Work::Ping { l, left }) = self.work() {
            for t in l.iter_mut().filter(|t| only.is_none_or(|o| o == t.host)) {
                (t.read, *left) = (None, *left + 1);
                let (line, host) = (line.clone(), t.host.clone());
                std::thread::spawn(move || {
                    let read = net::ping(&host, PINGS, Duration::from_millis(100), &|| line.stopped());
                    line.tell(News::Ping(host, read));
                });
            }
        }
        self.renew_tool();
    }

    pub fn news(&mut self, no: u32, n: News) {
        if self.dialog.as_ref().and_then(|p| p.tool.as_ref()).is_none_or(|t| t.no != no) {
            return;
        }
        let mut chosen = None;
        match (self.work(), n) {
            (Some(Work::Dns { l, left, .. }), News::Speed(addresses, read)) => {
                if let Some(s) = l.iter_mut().find(|s| s.addresses == addresses) {
                    (s.read, *left) = (Some(read), left.saturating_sub(1));
                }
                if *left == 0 {
                    let ms = |s: &Server| s.read.and_then(|r| r.ms).unwrap_or(f32::MAX);
                    l.sort_by(|a, b| ms(a).total_cmp(&ms(b)));
                }
            }
            (Some(Work::Ping { l, left }), News::Ping(host, read)) => {
                if let Some(t) = l.iter_mut().find(|t| t.host == host) {
                    (t.read, *left) = (Some(read), left.saturating_sub(1));
                }
            }
            (Some(Work::Programs(l)), News::Here(here)) => *l = Some(here),
            (Some(Work::Game(t)), News::Game(l, apps)) => t.told(l, apps),
            (Some(Work::Iso(m)), News::Source(read)) => {
                m.checking = false;
                match read {
                    Ok(s) => m.source = Some(s),
                    Err(e) => return self.say(&e),
                }
            }
            (Some(Work::Iso(m)), News::Written(done, total)) => {
                if let Some((since, flow)) = &mut m.building {
                    if flow.total == 0 {
                        *since = Instant::now();
                    }
                    let speed = (done as f32 / since.elapsed().as_secs_f32().max(0.5)) as u64;
                    *flow = Flow { done, total, speed };
                }
            }
            (Some(Work::Iso(_)), News::Built(target, r)) => chosen = Some((target, r)),
            _ => return,
        }
        let Some((target, r)) = chosen else { return self.renew_tool() };
        let halted = self.line().is_some_and(|l| l.stopped());
        self.close_dialog();
        match r {
            Ok(()) => self.open_dialog(Dialog {
                title: c!("The ISO is ready").into(),
                sub: c!("Write it to a USB drive and start the PC from that drive. Setup erases only the disk you pick there.").into(),
                rows: vec![row(&target.to_string_lossy().replace('\\', "\\\u{200B}"), "")],
                accept: Some((c!("Show in folder"), Later::Show(target))),
                cancel: Some((c!("Close"), Later::Close)),
                ..Default::default()
            }),
            Err(_) if halted => {}
            Err(e) => self.message(c!("Couldn't build the ISO"), &e),
        }
    }

    pub fn tool_row(&mut self, i: usize) {
        let Some(p) = &mut self.dialog else { return };
        let Some(n) = p.rows.get(i).filter(|s| s.checked.is_some()).map(|s| s.who.0) else { return };
        p.order = i;
        match self.work() {
            Some(Work::Dns { l, chosen, .. }) => *chosen = l[n].addresses.clone(),
            Some(Work::Hosts { now, .. }) => now.turn(n),
            Some(Work::NewEntry { places, .. }) => places[n] = !places[n],
            Some(Work::Missing { chosen, .. }) => chosen[n] = !chosen[n],
            Some(Work::Game(t)) => {
                let note = t.turn(n).unwrap_or_default();
                return self.say(note);
            }
            Some(Work::Iso(m)) => match n {
                QUIET => m.quiet = !m.quiet,
                OLD => m.old_hardware = !m.old_hardware,
                _ => m.after = AFTERS[n - AFTER].0,
            },
            _ => return,
        }
        self.say("");
    }

    pub fn tool_button(&mut self, i: usize) {
        let Some(n) = self.dialog.as_ref().and_then(|p| p.rows.get(i)).map(|s| s.who.0) else { return };
        match self.work() {
            Some(Work::Hosts { now, .. }) => now.remove(n),
            Some(Work::Game(_)) => return self.game_button(n),
            Some(Work::Menu(l)) => {
                let slug = l[n].slug.clone();
                match menu::remove(&slug) {
                    Ok(()) => *l = menu::list(),
                    Err(e) => return self.say(&e),
                }
            }
            Some(Work::Iso(_)) if n == CHOOSE => return self.requests.push(Request::Pick(FileKind::Iso)),
            Some(Work::Iso(_)) => {
                if let Err(e) = admin::open(DOWNLOAD_PAGE) {
                    return self.say(&e);
                }
            }
            _ => return,
        }
        self.say("");
    }

    pub fn tool_enter(&mut self) {
        let typed = self.typed();
        if typed.is_empty() {
            return;
        }
        match self.work() {
            Some(Work::Dns { l, chosen, .. }) => {
                let given = dns::joined(&dns::addresses(&typed));
                if given.is_empty() {
                    return self.say(c!("Type the address in numbers, for example 9.9.9.9."));
                }
                *chosen = known(l, &given).unwrap_or(given.clone());
                if *chosen == given && !l.iter().any(|s| s.addresses == given) {
                    let name = c!("Your own").into();
                    l.push(Server { name, addresses: given.clone(), id: "", read: None });
                    self.empty_field();
                    self.say("");
                    return self.ask_servers(Some(&given));
                }
            }
            Some(Work::Ping { l, .. }) => {
                let host = net::site(&typed);
                if l.iter().any(|t| t.host == host && t.read.is_none()) {
                    return;
                }
                if !l.iter().any(|t| t.host == host) {
                    l.push(Target { name: host.clone(), host: host.clone(), read: None });
                }
                self.empty_field();
                self.say("");
                return self.ask_hosts(Some(&host));
            }
            Some(Work::Hosts { now, .. }) => {
                if let Err(e) = now.add(&typed) {
                    return self.say(&e);
                }
            }
            _ => return,
        }
        self.empty_field();
        self.say("");
    }

    pub fn tool_extra(&mut self) {
        match self.work() {
            Some(Work::Dns { .. }) => self.ask_servers(None),
            Some(Work::Ping { .. }) => self.ask_hosts(None),
            Some(Work::Game(_)) => self.play(),
            Some(Work::Network(_) | Work::Programs(_)) => self.requests.push(Request::Pick(FileKind::Data)),
            _ => {}
        }
    }

    pub fn tool_accept(&mut self) {
        let typed = self.typed();
        let Some(p) = self.dialog.as_mut().filter(|p| !p.blocked) else { return };
        let Some(t) = &mut p.tool else { return };
        match &mut t.work {
            Work::Dns { l, chosen, .. } => {
                let Some(s) = l.iter().find(|s| s.addresses == *chosen) else { return };
                let (id, name, addresses) = (s.id, s.name.clone(), s.addresses.clone());
                let change = self.dns_change(id, &name, &addresses);
                self.change_one(change);
            }
            Work::Hosts { now, .. } => {
                let op = now.op();
                self.change_one(Change::tool(hosts::SETTING, c!("HOSTS file"), vec![op]));
            }
            Work::Network(_) => {
                let text = serde_json::to_string_pretty(&net::backup()).unwrap_or_default();
                let note = c!("Open it from Network backup when you want these settings back.");
                self.requests.push(Request::SaveText(c!("Network backup").into(), text, note));
            }
            Work::Restore(b) => {
                let ops = b.ops.clone();
                self.change_one(Change::tool(net::SETTING, c!("Network backup"), ops));
            }
            Work::Menu(_) => self.requests.push(Request::Pick(FileKind::Program)),
            Work::NewEntry { exe, places } => {
                let l: Vec<usize> = (0..places.len()).filter(|n| places[*n]).collect();
                match menu::add(&typed, exe, &l) {
                    Ok(()) => self.open_tool(Work::Menu(menu::list())),
                    Err(e) => self.say(&e),
                }
            }
            Work::Programs(Some(l)) => {
                let text = roster::text(l);
                let note = c!("Open it from Program list after a format to install what is missing.");
                self.requests.push(Request::SaveText(c!("Program list").into(), text, note));
            }
            Work::Programs(None) | Work::Ping { .. } => {}
            Work::Game(_) => self.save_game(),
            Work::Missing { l, chosen } => {
                let wanted = l.iter().zip(chosen.iter()).filter(|x| *x.1).map(|x| Arc::new(roster::as_app(x.0)));
                let apps = wanted.collect();
                self.install_lent(apps);
            }
            Work::Iso(m) => {
                if !typed.is_empty() && iso::clean_account(&typed).is_empty() {
                    return self.say(c!("Windows doesn't allow this account name."));
                }
                let label = m.source.as_ref().map(|s| s.label.clone()).filter(|l| !l.is_empty());
                let name = format!("{}-RustDebloat", label.unwrap_or("Windows".into()));
                self.requests.push(Request::SaveIso(name));
            }
        }
    }

    pub fn dns_change(&self, id: &str, name: &str, addresses: &str) -> Change {
        match self.items.iter().find(|k| k.id == id && !k.raws.is_empty()) {
            Some(k) => Change {
                id: id.into(),
                name: k.name.clone(),
                kind: "setting",
                group: k.group.clone(),
                ops: k.raws.clone(),
            },
            None => Change {
                id: net::OWN_DNS.into(),
                name: format!("DNS: {name}"),
                kind: "setting",
                group: "dns".into(),
                ops: vec![format!("dns|{addresses}")],
            },
        }
    }

    pub fn change_one(&mut self, x: Change) {
        self.run_changes(vec![x], vec![]);
    }

    pub fn run_changes(&mut self, l: Vec<Change>, undo: Vec<String>) {
        self.close_dialog();
        self.named.extend(l.iter().map(|x| (x.id.clone(), x.name.clone())));
        let deed = match (l.is_empty(), undo.is_empty()) {
            (false, true) => Deed::Apply,
            (true, _) => Deed::Undo,
            _ => Deed::Mixed,
        };
        let one = |x: &Change| json!({ "id": x.id, "name": x.name, "kind": x.kind, "group": x.group, "ops": x.ops });
        let plan = json!({
            "lang": lang::LANGS[lang::selected()].0,
            "keep": self.prefs.folders,
            "settings": l.iter().map(one).collect::<Vec<_>>(),
            "undo": undo,
        });
        let total = l.len() + undo.len();
        self.run(Some(plan), total, deed.running(), Box::new(move |n| deed.done(n)), HashSet::new(), vec![]);
    }
    pub fn install_lent(&mut self, apps: Vec<Arc<StoreApp>>) {
        if install::winget().is_none() {
            return self.offer_winget();
        }
        self.close_dialog();
        self.lent = apps.clone();
        let deed = Deed::Install;
        let jobs: Vec<OwnJob> = apps.into_iter().map(OwnJob::Install).collect();
        self.run(None, jobs.len(), deed.running(), Box::new(move |n| deed.done(n)), HashSet::new(), jobs);
    }

    pub fn picked(&mut self, kind: FileKind, path: &str) {
        if kind == FileKind::Program && self.dialog.is_none() {
            return self.add_game(path);
        }
        match (kind, self.work()) {
            (FileKind::Program, Some(Work::Menu(_))) => {
                if menu::runnable(path) {
                    self.open_tool(Work::NewEntry { exe: path.into(), places: [true; PLACES.len()] });
                } else {
                    self.say(c!("This program can't be added."));
                }
            }
            (FileKind::Data, Some(Work::Network(_))) => match net::open(path.as_ref()) {
                Ok(b) => self.open_tool(Work::Restore(b)),
                Err(e) => self.say(&e),
            },
            (FileKind::Data, Some(Work::Programs(Some(here)))) => {
                let read = roster::read(path.as_ref()).map(|l| roster::missing(&l, here));
                match read {
                    Ok(l) if l.is_empty() => {
                        self.message(c!("Nothing is missing"), c!("Every program in the list is already on this PC."))
                    }
                    Ok(l) => {
                        let chosen = l.iter().map(|x| !x.id.is_empty()).collect();
                        self.open_tool(Work::Missing { l, chosen });
                    }
                    Err(e) => self.say(&e),
                }
            }
            (FileKind::Iso, Some(Work::Iso(m))) => {
                (m.source, m.checking) = (None, true);
                let (line, path) = (self.line(), PathBuf::from(path));
                if let Some(line) = line {
                    std::thread::spawn(move || {
                        com();
                        line.tell(News::Source(iso::inspect(&path)));
                    });
                }
                self.say("");
            }
            _ => {}
        }
    }

    pub fn build_iso(&mut self, target: PathBuf) {
        let (account, setup) = (iso::clean_account(&self.typed()), self.whole_pc().text());
        let Some(line) = self.line() else { return };
        let Some(Work::Iso(m)) = self.work() else { return };
        let Some(source) = m.source.clone() else { return };
        let w = Wishes { account, old_hardware: m.old_hardware, quiet: m.quiet, after: m.after, setup };
        (m.target, m.building) = (target.clone(), Some((Instant::now(), Flow::default())));
        std::thread::spawn(move || {
            com();
            let mut last = Instant::now();
            let mut told = |done: u64, total: u64| {
                if last.elapsed() > Duration::from_millis(120) || done == total {
                    last = Instant::now();
                    line.tell(News::Written(done, total));
                }
            };
            let r = iso::build(&source, &target, &w, &mut told, &|| line.stopped());
            line.tell(News::Built(target, r));
        });
        self.say("");
    }
}

fn settle(p: &mut Dialog) {
    let fits = |s: &Row| s.checked.is_some();
    if !p.rows.get(p.order).is_some_and(fits) {
        p.order = p.rows.iter().position(fits).unwrap_or(0);
    }
}

#[cfg(feature = "selftest")]
pub fn static_texts() -> Vec<&'static str> {
    let mut l: Vec<&str> = KITS.iter().flat_map(|t| [t.name, t.desc, t.benefit, t.button]).collect();
    l.extend(AFTERS.iter().flat_map(|a| [a.1, a.2]).filter(|m| !m.is_empty()));
    l.extend(GROUPS);
    l
}
