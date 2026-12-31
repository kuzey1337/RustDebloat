use crate::choices::{CARDS, CHOICE, is_card};
use crate::cleanup::{Bucket, BucketKind, Part};
use crate::common::*;
use crate::deed::Deed;
use crate::download::Flow;
use crate::engine::{Catalog, Category, Engine, Feature, Kind, Op, OpState, Previous, Step, turned_on};
use crate::firmware::{self, Fact, Verdict};
use crate::frame::*;
use crate::games::{self, Game};
use crate::icon::{self, Image};
use crate::impact::Level;
use crate::install::{self, Found, Newer, StoreApp};
use crate::journal::{BACK, Record};
use crate::leftovers::{self, Leftover, Trace};
use crate::own::{Kept, Opening};
use crate::portable::{self, Portable};
use crate::prefs::{self, Prefs, RESTORE_MODES, RestoreMode};
use crate::profile::{self, Own, Wanted};
use crate::programs::{self, Env, Program};
use crate::render::{Rect, Style};
use crate::scan::{self, App, ScanResult, StartupItem};
use crate::screens::{CATEGORY, GROUP, MEDIUM, ROW, SECTION, row_height};
use crate::tools::{self, FileKind, News, Tool};
use crate::update::{self, Release};
use crate::{admin, c, cf, cleanup, features, gaming, installed, lang, panels, repair, theme};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::cmp::Ordering as CmpOrdering;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::HSTRING;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Spot {
    Original(usize),
    Temporary(usize),
    Section(usize),
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Area {
    Overview,
    List,
    Details,
    Dialog,
    Langs,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    Page(usize),
    Shortcut(usize),
    Search,
    Preset(usize),
    ReviewPreset,
    SelectPreset,
    SavePreset,
    ExportPreset,
    DeletePreset,
    Name,
    Protect,
    SkipVersion,
    NeverUpdate,
    Play,
    Unprotect(usize),
    ProtectFolder,
    Watch,
    MeasureAgain,
    StartOver,
    ReapplyReverted,
    Filter(usize),
    Column(usize),
    Card(Spot),
    SelectCard(Spot),
    CardButton(Spot),
    SelectSection(Spot),
    DetailButton,
    Reveal,
    ToggleTechnical,
    Batch,
    OpenSelection,
    SaveSelection,
    Unselect,
    Review,
    Accept,
    Cancel,
    Enter,
    Extra,
    RowButton(usize),
    SelectDialogRow(usize),
    SkipWait,
    StopInstall,
    Hide,
    ShowProgress,
    Mode(usize),
    Choose(usize),
    ClearHistory,
    Updates,
    UpdateSelf,
    CheckUpdate,
    News,
    AutoUpdate(bool),
    Animations(bool),
    Website,
    RestoreMode(bool),
    OnlyMe(bool),
    Lang(usize),
    Langs,
    Theme(usize),
    Size(usize),
    SetRestoreMode(usize),
    OpenJournal,
    Minimize,
    Maximize,
    Close,
    Bar(Area),
}

pub enum Request {
    Close,
    Minimize,
    Maximize,
    FocusSearch,
    FocusName,
    ClearSearch,
    OpenFile,
    SaveFile(String, Wanted),
    PickFolder,
    Pick(FileKind),
    SaveText(String, String, &'static str),
    SaveIso(String),
    FillName(String),
    Appearance,
    Restart,
}

pub enum Message {
    Scanned(Res<ScanResult>),
    Image(u32, usize, Option<Image>),
    Size(u32, usize, u64),
    CloudFiles(u32, usize, usize),
    Content(u32, &'static str, Vec<Part>),
    Features(Res<()>, Option<Bios>),
    Event(char, String, String),
    Updates(Res<Vec<Newer>>),
    Release(Res<Option<Release>>),
    Replaced,
    Leftover(Vec<(Trace, Vec<Leftover>)>),
    Cancelled,
    News(u32, News),
    Games(Vec<Game>),
    Portable(Vec<Portable>),
    Done(Res<ScanResult>),
}

pub struct Bios {
    pub facts: Vec<Fact>,
    pub official: Option<&'static str>,
}

#[derive(Clone, PartialEq)]
enum Reading {
    Idle,
    Busy,
    Ready,
    Failed(String),
}

#[derive(Clone)]
pub struct Messenger {
    pub tx: Sender<Message>,
    pub wake: Arc<dyn Fn() + Send + Sync>,
}
impl Messenger {
    pub fn send(&self, h: Message) {
        let _ = self.tx.send(h);
        (self.wake)();
    }
}

pub struct Page {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub glyph: char,
}

pub struct Section {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub glyph: char,
    pub l: Vec<usize>,
    pub bucket: Option<&'static Bucket>,
    pub measuring: bool,
}
#[derive(Clone, Copy, Default)]
pub struct PageCounts {
    pub total: usize,
    pub applied_count: usize,
    pub selected: usize,
}

pub const PRESETS: [(&str, &str, &str); 5] = [
    ("s", "Suggested for this PC", "Balanced, adjusted to this PC and to what you use on it."),
    ("l", "Light", "Turns off ads and telemetry, nothing you use daily goes missing."),
    ("b", "Balanced", "Everything in Light, plus Copilot, widgets and preinstalled apps go."),
    ("g", "Gaming", "Turns off interruptions, recording and background work during games."),
    ("x", "Strong", "Nearly everything. A feature you use may go too."),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Column {
    Label,
    Impact,
    Status,
    Size,
    When,
    Button,
}
impl Column {
    pub fn width(self) -> f32 {
        match self {
            Column::When | Column::Button => 130.0,
            Column::Label => 124.0,
            Column::Impact => 84.0,
            _ => 96.0,
        }
    }
    pub fn style(self) -> Style {
        if self == Column::Button { NORMAL } else { MEDIUM }
    }
    pub fn texts(self) -> Vec<&'static str> {
        match self {
            Column::Status => vec![c!("Will be turned off"), c!("Will be turned on"), c!("On"), c!("Off")],
            Column::Impact => vec![c!("Startup impact"), c!("Unknown"), c!("High"), c!("Medium"), c!("Low")],
            Column::Button => HISTORY_BUTTONS.iter().map(|m| lang::translate(m)).collect(),
            _ => vec![],
        }
    }
}

pub const HISTORY_BUTTONS: [&str; 4] = ["Undo", "Reinstall", "Open in Store", "Find leftovers"];
#[cfg(feature = "selftest")]
const CONTROL_BUTTONS: [&str; 2] = ["Start", "Restart"];
const RESTARTS: [(&str, &str, &str); 2] = [
    ("restart:bios", "BIOS", "What this PC's BIOS is set to, and a restart straight into it"),
    ("restart:advanced", "Advanced startup", "Restarts into the blue menu with safe mode, startup repair and USB boot"),
];

pub type Filter = (&'static str, fn(&Item) -> bool);
const ALL: Filter = ("All", |_| true);
const TABS: [&str; 3] = ["settings", "custom", "features"];
const RECOMMENDED: Filter = ("Recommended", |k| k.recommended());
pub const SELECTED: Filter = ("Selected", |k| k.selected);
const SETTING_FILTERS: [Filter; 5] =
    [ALL, RECOMMENDED, ("Speeds up", |k| !k.gain.is_empty()), ("Applied", |k| k.applied), SELECTED];
const APP_FILTERS: [Filter; 6] = [
    ALL,
    RECOMMENDED,
    ("Programs", |k| k.kind == "program"),
    ("Store", |k| k.kind == "app"),
    ("Portable", |k| k.kind == "portable"),
    SELECTED,
];
const STARTUP_FILTERS: [Filter; 5] = [
    ALL,
    ("On", |k| !k.applied),
    ("Off", |k| k.applied),
    ("High impact", |k| k.startup.as_ref().and_then(|s| s.cost).is_some_and(|c| c.level() == Level::High)),
    SELECTED,
];

pub const UPDATES: usize = 1;
const STORE_FILTERS: [Filter; 15] = [
    ("All", |k| !matches!(k.kind, "update" | "held")),
    ("Updates", |k| matches!(k.kind, "update" | "held")),
    ("Browsers", |k| k.tag == "web"),
    ("Chat", |k| k.tag == "chat"),
    ("Media", |k| k.tag == "media"),
    ("Design", |k| k.tag == "design"),
    ("Office", |k| k.tag == "office"),
    ("Tools", |k| k.tag == "tools"),
    ("System", |k| k.tag == "system"),
    ("Security", |k| k.tag == "security"),
    ("Developer", |k| k.tag == "dev"),
    ("Runtimes", |k| k.tag == "runtime"),
    ("Written in Rust", |k| k.store.as_ref().is_some_and(|a| a.rust)),
    ("On this PC", |k| k.applied),
    SELECTED,
];
const FEATURE_FILTERS: [Filter; 4] =
    [ALL, ("On", |k| k.kind == "feature" && k.applied), ("Off", |k| k.kind == "feature" && !k.applied), SELECTED];

#[derive(Clone, Default)]
pub struct Item {
    pub id: String,
    pub kind: &'static str,
    pub page: String,
    pub name: String,
    pub desc: String,
    pub breaks: String,
    pub benefit: String,
    pub gain: String,
    pub presets: String,
    pub group: String,
    pub option: String,
    pub effect: String,
    pub risk: u8,
    pub admin: bool,
    pub selectable: bool,
    pub selected: bool,
    pub applied: bool,
    pub partial: bool,
    pub measuring: bool,
    pub size: Option<u64>,
    pub button: Option<&'static str>,
    pub raws: Vec<String>,
    pub app: Option<App>,
    pub program: Option<Program>,
    pub startup: Option<StartupItem>,
    pub record: Option<Record>,
    pub image: Option<Image>,
    pub wait_images: bool,
    pub bucket: &'static str,
    pub part: Option<Arc<Part>>,
    pub cloud: usize,
    pub tag: &'static str,
    pub store: Option<Arc<StoreApp>>,
    pub found: Option<Found>,
    pub undo: String,
    pub back: Vec<Previous>,
    pub turnable: bool,
    pub waiting: bool,
    pub kept: Option<Kept>,
    pub held: u8,
    pub tab: &'static str,
    pub game: Option<Arc<Game>>,
    pub portable: Option<Arc<Portable>>,
}
impl Item {
    pub fn is_control(&self) -> bool {
        matches!(self.kind, "feature" | "repair" | "panel" | "restart" | "tool" | "game")
    }

    pub fn website(&self) -> Option<String> {
        self.store.as_ref().filter(|a| !a.github.is_empty()).map(|a| install::project_page(&a.id))
    }
    pub fn desktop(&self) -> Option<&installed::Installed> {
        self.program.as_ref()?.desktop.as_deref()
    }
    pub fn blocker(&self) -> Option<&str> {
        self.program.as_ref()?.blocker.as_deref()
    }
    pub fn old_look(&self) -> bool {
        self.selectable && self.presets.contains('w')
    }
    pub fn recommended(&self) -> bool {
        self.selectable && self.presets.contains('b')
    }
    pub fn is_default(&self) -> bool {
        let of_driver = |r: &str| r.starts_with("nvidia|") || r.starts_with("display|");
        !self.raws.is_empty() && self.raws.iter().all(|r| of_driver(r) && r.ends_with("|-"))
    }

    pub fn goes_back(&self) -> bool {
        self.kind == "setting" && self.applied
    }

    pub fn label(&self) -> (&'static str, u32) {
        match self.risk {
            _ if self.kept.is_some() => (c!("Protected"), GREEN),
            _ if self.kind == "install" && self.applied => (c!("Installed on this PC"), GREEN),
            _ if self.kind == "update" => (c!("Update available"), ACCENT),
            _ if self.goes_back() && self.selected => (c!("Will be undone"), YELLOW),
            _ if self.applied || self.blocker().is_some() || self.is_control() => ("", MUTED),
            2 => (c!("Risky"), RED),
            _ if self.recommended() => (c!("Recommended"), ACCENT),
            1 if self.kind != "app" => (c!("Caution"), YELLOW),
            _ => ("", MUTED),
        }
    }

    pub fn gain_text(&self) -> String {
        let n = self.gain.len().saturating_sub(1);
        let (area, level) = (self.gain.get(..n).unwrap_or(""), self.gain.get(n..).unwrap_or(""));
        let area = match area {
            "ram" => c!("RAM"),
            "startup" => c!("Startup time"),
            "gaming" => c!("Gaming"),
            "disk" => c!("Disk space"),
            "battery" => c!("Battery"),
            "response" => c!("Responsiveness"),
            "net" => c!("Internet"),
            "cpu" => c!("CPU"),
            _ => return String::new(),
        };
        let level = match level {
            "0" => c!("not noticeable"),
            "1" => c!("low"),
            "2" => c!("medium"),
            _ => c!("high"),
        };
        format!("{area}: {level}")
    }

    pub fn warning_row(&self) -> bool {
        let matters = self.kept.is_none() && (self.risk > 0 || self.blocker().is_some());
        matters && !self.breaks.is_empty() && !self.applied && self.record.is_none() && self.kind != "cleanup"
    }
    pub fn status(&self) -> (&'static str, u32) {
        match (self.kind, self.selected, self.applied) {
            ("install", true, _) => (c!("Will be installed"), ACCENT),
            ("install", _, true) => (c!("Installed on this PC"), GREEN),
            ("install", ..) => (c!("Not installed"), MUTED),
            ("update", true, _) => (c!("Will be updated"), ACCENT),
            ("update", ..) => (c!("Update available"), ACCENT),
            ("held", ..) if self.held > 1 => (c!("Never updated from here"), MUTED),
            ("held", ..) => (c!("Skipped"), MUTED),
            ("feature", ..) if self.waiting => (c!("After a restart"), YELLOW),
            ("feature", ..) if self.measuring => (c!("checking"), MUTED),
            ("feature", true, true) => (c!("Will be turned off"), ACCENT),
            ("feature", true, _) => (c!("Will be turned on"), ACCENT),
            ("feature", _, true) => (c!("On"), GREEN),
            ("feature", ..) => (c!("Off"), MUTED),
            ("app" | "program" | "portable", true, _) => (c!("Will be removed"), ACCENT),
            ("portable", ..) => (c!("Runs without being installed"), MUTED),
            ("app" | "program", ..) if self.blocker().is_some() => (c!("Can't be removed"), YELLOW),
            ("app" | "program", ..) => (c!("Installed"), MUTED),
            ("startup", true, true) => (c!("Will be turned on"), ACCENT),
            ("startup", true, _) => (c!("Will be turned off"), ACCENT),
            ("startup", _, true) => (c!("Off"), GREEN),
            ("startup", ..) => (c!("On"), MUTED),
            ("cleanup", true, _) => (c!("Will be cleaned"), ACCENT),
            ("cleanup", ..) => ("", MUTED),
            ("setting", true, true) => (c!("Will be undone"), ACCENT),
            (_, true, _) => (c!("Will be applied"), ACCENT),
            (_, _, true) => (c!("Applied"), GREEN),
            _ if self.partial => (c!("Partial"), YELLOW),
            _ => (c!("Not applied"), MUTED),
        }
    }
    pub fn impact(&self) -> (&'static str, u32) {
        match self.startup.as_ref().and_then(|s| s.cost).map(|c| c.level()) {
            Some(Level::High) => (c!("High"), RED),
            Some(Level::Medium) => (c!("Medium"), YELLOW),
            Some(Level::Low) => (c!("Low"), GREEN),
            None => (c!("Unknown"), MUTED),
        }
    }
    pub fn kind_name(&self) -> &'static str {
        match self.record.as_ref().map(|k| k.kind.as_str()).unwrap_or(self.kind) {
            "app" => c!("App"),
            "program" | "portable" => c!("Program"),
            "game" => c!("Game"),
            "startup" => c!("Startup"),
            "cleanup" => c!("Disk"),
            "install" | "update" => c!("App"),
            "feature" => c!("Windows feature"),
            _ => c!("Settings"),
        }
    }

    pub fn reveal_path(&self) -> Option<PathBuf> {
        if let Some(p) = self.desktop() {
            return Some(p.place.clone()).filter(|y| is_folder(y));
        }
        let found = self.game.as_ref().map(|g| g.exe.clone().into());
        if let Some(y) = found.or(self.portable.as_ref().map(|p| p.exe.clone())) {
            return Some(y);
        }
        let y = self
            .part
            .as_ref()
            .and_then(|p| p.paths.first().cloned())
            .or_else(|| self.startup.as_ref().filter(|a| !a.exe.is_empty()).map(|a| PathBuf::from(&a.exe)))?;
        (y.is_absolute() && !self.part.as_ref().is_some_and(|p| p.name.is_empty()) && self.bucket != "trash")
            .then_some(y)
    }
    pub fn size_text(&self) -> String {
        match self.size {
            _ if self.measuring => c!("measuring").into(),
            Some(b) if b > 0 => cleanup::format_size(b),
            Some(_) if self.kind == "cleanup" => c!("empty").into(),
            _ => "—".into(),
        }
    }
    pub fn when(&self) -> String {
        self.record.as_ref().map(|k| lang::date(&k.when)).unwrap_or_default()
    }
}

fn compare(a: &Item, b: &Item, s: Option<Column>) -> CmpOrdering {
    match s {
        Some(Column::Size) => a.size.cmp(&b.size),
        Some(Column::Impact) => {
            let weight =
                |k: &Item| k.startup.as_ref().and_then(|s| s.cost).map(|c| (c.level(), c.cpu_ms + c.disk / 3000));
            weight(a).cmp(&weight(b))
        }
        _ => sort_by_name(&a.name, &b.name),
    }
}

#[derive(Default)]
pub struct Details {
    pub info: Vec<(&'static str, String, u32)>,
    pub technical: Vec<(&'static str, String, u32)>,
    pub ops: Vec<Step>,
    pub job_title: &'static str,
}

#[derive(Clone, Default)]
pub struct Row {
    pub name: String,
    pub right: String,
    pub sub: String,
    pub risk: u8,
    pub section: bool,
    pub mark: Option<bool>,
    pub waiting: bool,
    pub checked: Option<bool>,
    pub radio: bool,
    pub button: Option<&'static str>,
    pub tone: Option<u32>,
    pub who: (usize, usize),
}

pub enum OwnJob {
    Program(String),
    Single(&'static str),
    Parts(&'static str, Vec<Part>),
    Leftover(Trace, Vec<Leftover>),
    Search(Vec<Trace>, bool),
    Install(Arc<StoreApp>),
    Discard(Arc<Portable>),
    Update(Release),
    Repair(String),
}

pub enum Later {
    Close,
    CloseAndRelease,
    Apply(Vec<usize>),
    Undo(Vec<String>),
    RestartExplorer,
    DeleteLeftovers,
    KeepLeftovers,
    Retry(Vec<String>),
    Repair(String),
    Restart(&'static str),
    CancelRestart,
    ClearHistory,
    UpdateSelf,
    CheckUpdate,
    ReplacePreset(String),
    DeletePreset(String),
    Unprotect(String),
    StopOpening,
    StartOver,
    Show(PathBuf),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Preparing,
    Downloading,
    Installing,
    Working,
}
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub phase: Phase,
    pub since: Instant,
    pub flow: Flow,
}
impl Progress {
    fn new(phase: Phase) -> Progress {
        Progress { phase, since: Instant::now(), flow: Flow::default() }
    }
    pub fn ratio(&self) -> Option<f32> {
        let f = self.flow;
        (self.phase == Phase::Downloading && f.total > 0).then(|| (f.done as f64 / f.total as f64) as f32)
    }
    pub fn texts(&self) -> (String, String) {
        let time = self.since.elapsed().as_secs();
        let running = if time < 3 { String::new() } else { duration(time) };
        let (f, size) = (self.flow, cleanup::format_size);
        match self.phase {
            Phase::Downloading => {
                let done =
                    if f.total > 0 { cf!("{0} of {1}", size(f.done), size(f.total)) } else { size(f.done).to_string() };
                let mut pace = vec![];
                if f.speed > 0 {
                    pace.push(cf!("{0}/s", size(f.speed)));
                    if f.total > f.done {
                        pace.push(cf!("{0} left", duration((f.total - f.done).div_ceil(f.speed))));
                    }
                }
                (done, pace.join(", "))
            }
            Phase::Installing => (c!("Its installer is running").into(), running),
            _ => (String::new(), running),
        }
    }
}
fn duration(seconds: u64) -> String {
    if seconds < 60 { cf!("{0} s", seconds) } else { cf!("{0} min {1} s", seconds / 60, seconds % 60) }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Leave {
    Now,
    AfterDownload,
    Stay,
}

#[derive(Default)]
pub struct Dialog {
    pub title: String,
    pub sub: String,
    pub rows: Vec<Row>,
    pub accept: Option<(&'static str, Later)>,
    pub cancel: Option<(&'static str, Later)>,
    pub restore_point: Option<bool>,
    pub only_me: Option<bool>,
    pub input: Option<String>,
    pub bar: Option<(usize, usize)>,
    pub scroll: Scroll,
    pub footer: String,
    pub order: usize,
    pub places: Vec<(f32, f32)>,
    pub skippable: bool,
    pub passed: Option<String>,
    pub stop: Option<bool>,
    pub progress: Option<Progress>,
    pub hideable: bool,
    pub tool: Option<Tool>,
    pub hint: &'static str,
    pub enter: Option<&'static str>,
    pub extra: Option<&'static str>,
    pub note: String,
    pub blocked: bool,
}
impl Dialog {
    pub fn detailed(&self) -> Option<Progress> {
        self.progress.filter(|g| g.phase != Phase::Working || self.bar.is_some_and(|b| b.1 == 1))
    }
    pub fn can_cancel(&self) -> bool {
        self.stop.is_some() && self.progress.is_some_and(|g| g.phase != Phase::Installing)
    }
}

#[derive(Default)]
struct Cleaned {
    name: String,
    bytes: u64,
    count: usize,
    backup: Vec<String>,
    remaining: Vec<String>,
}
struct Job {
    leftovers: Vec<(String, Cleaned)>,
    effect: HashSet<String>,
    log: Vec<Row>,
    applied_count: usize,
    failed: usize,
    retry: Vec<String>,
    restarting: bool,
    installs: bool,
    silent: bool,
    cancelled: bool,
    fatal: Option<String>,
    done: Box<dyn Fn(usize) -> String>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Batch {
    Impact,
    Recommended,
    Leftover,
    Updates,
    Undo(usize),
    Features,
    AddGame,
    Look,
}

#[derive(Default)]
pub struct Title {
    pub name: String,
    pub sub: String,
    pub batch: Option<Batch>,
    pub clear: bool,
    pub blank: &'static str,
    pub with_icon: bool,
    pub foldable: bool,
    pub sorted: bool,
    pub settings: bool,
}

pub struct Ui {
    pub frame: Frame,
    pub last: Option<ScanResult>,
    pub pages: Vec<Page>,
    pub categories: Vec<Page>,
    pub items: Vec<Item>,
    pub temporary: Vec<Item>,
    pub sections: Vec<Section>,
    pub is_open: HashSet<String>,
    pub visible: Vec<Spot>,
    pub tops: Vec<f32>,
    pub gaps: Vec<f32>,
    pub cells: Vec<Rect>,
    pub base: Vec<usize>,
    pub page: String,
    pub search: String,
    pub native_search: bool,
    pub native_name: bool,
    pub field: Option<Rect>,
    pub preset: usize,
    pub own: Vec<Own>,
    pub opening: Option<Opening>,
    pub filter_no: usize,
    pub filters: &'static [Filter],
    pub columns: &'static [Column],
    pub arrange: Option<(usize, bool)>,
    pub active: Option<Spot>,
    pub details: Details,
    pub technical_open: bool,
    pub details_x: f32,
    pub head: Title,
    pub dialog: Option<Dialog>,
    pub hidden: bool,
    pub unfolding: Option<(usize, f32)>,
    pub scroll_overview: Scroll,
    pub scroll_list: Scroll,
    pub scroll_details: Scroll,
    pub large: bool,
    pub smooth: bool,
    pub all_langs: bool,
    pub scroll_langs: Scroll,
    pub prefs: Prefs,
    pub contents: Vec<(&'static str, Vec<Part>)>,
    pub disk: Option<(u64, u64)>,
    pub free_disk: u64,
    pub bios: Option<Bios>,
    pub newer: Vec<Newer>,
    pub release: Option<Release>,
    looked: Reading,
    asked: Reading,
    features: Reading,
    awaiting: HashMap<String, bool>,
    pub requests: Vec<Request>,
    job: Option<Job>,
    pub leftover_list: Vec<(Trace, Vec<Leftover>)>,
    pending: Option<Job>,
    chosen_leftovers: Vec<(usize, usize)>,
    pub unseen: bool,
    pub games: Option<Vec<Arc<Game>>>,
    portables: Option<Vec<Arc<Portable>>>,
    sought: [bool; 2],
    pub lent: Vec<Arc<StoreApp>>,
    pub named: HashMap<String, String>,
    pub messenger: Messenger,
    generation: Arc<AtomicU32>,
    held: Option<Action>,
    drag: Option<(Area, f32)>,
    mouse_x: Option<f32>,
}

enum IconJob {
    Bundled,
    Package(PathBuf),
    FromFile(String),
}
enum MeasureJob {
    Folder(PathBuf),
    Cleanup(&'static str),
    CloudFiles(Vec<String>),
}

impl Ui {
    pub fn new(frame: Frame, messenger: Messenger, prefs: Prefs) -> Ui {
        Ui {
            frame,
            last: None,
            pages: vec![],
            categories: vec![],
            items: vec![],
            temporary: vec![],
            sections: vec![],
            is_open: HashSet::new(),
            visible: vec![],
            tops: vec![0.0],
            gaps: vec![],
            cells: vec![],
            base: vec![],
            page: "overview".into(),
            search: String::new(),
            native_search: false,
            native_name: false,
            field: None,
            preset: 0,
            own: vec![],
            opening: None,
            filter_no: 0,
            filters: &[],
            columns: &[],
            arrange: None,
            active: None,
            details: Details::default(),
            technical_open: false,
            details_x: f32::MAX,
            head: Title::default(),
            dialog: None,
            hidden: false,
            unfolding: None,
            scroll_overview: Scroll::default(),
            scroll_list: Scroll::default(),
            scroll_details: Scroll::default(),
            large: false,
            smooth: true,
            all_langs: false,
            scroll_langs: Scroll::default(),
            prefs,
            contents: vec![],
            disk: None,
            free_disk: 0,
            bios: None,
            newer: vec![],
            release: None,
            looked: Reading::Idle,
            asked: Reading::Idle,
            features: Reading::Idle,
            awaiting: HashMap::new(),
            requests: vec![],
            job: None,
            leftover_list: vec![],
            pending: None,
            chosen_leftovers: vec![],
            unseen: false,
            games: None,
            portables: None,
            sought: [false; 2],
            lent: vec![],
            named: HashMap::new(),
            messenger,
            generation: Arc::new(AtomicU32::new(0)),
            held: None,
            drag: None,
            mouse_x: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn covered(&self) -> bool {
        self.dialog.is_some() && !self.hidden
    }
    pub fn animate(&mut self, on: bool) {
        (self.smooth, self.frame.lively) = (on, on);
    }

    pub fn clock(&self) -> Option<u32> {
        let p = self.dialog.as_ref().filter(|p| self.busy() || p.tool.is_some())?;
        let waiting = p.detailed()?.ratio().is_none();
        waiting.then_some(if self.smooth { 33 } else { 1000 })
    }

    pub fn leave(&mut self) -> Leave {
        match &self.job {
            None if self.dialog.as_ref().and_then(|p| p.tool.as_ref()).is_some_and(Tool::is_building) => Leave::Stay,
            None => Leave::Now,
            Some(job) if job.installs => {
                install::stop(true);
                Leave::AfterDownload
            }
            Some(_) => {
                self.hidden = false;
                Leave::Stay
            }
        }
    }

    pub fn boost(&self, page: &str) -> Option<Vec<usize>> {
        let of_card = |k: &&Item| k.page == page && k.kind == "setting";
        if !self.items.iter().any(|k| of_card(&k)) {
            return None;
        }
        let taken = |group: &str| self.items.iter().any(|k| k.group == group && k.applied && !k.is_default());
        let waiting = |k: &Item| {
            of_card(&k)
                && k.presets.contains('n')
                && k.selectable
                && !k.applied
                && (k.group.is_empty() || !taken(&k.group))
        };
        Some((0..self.items.len()).filter(|i| waiting(&self.items[*i])).collect())
    }

    fn chosen(&self) -> impl Iterator<Item = &Item> + Clone {
        self.items.iter().filter(|k| k.selected)
    }
    pub fn review_label(&self) -> String {
        label(self.chosen())
    }
    pub fn chosen_names(&self) -> String {
        let mut l: Vec<&str> = vec![];
        for k in self.chosen() {
            let grouped = cleanup::locate(k.bucket).filter(|_| k.part.is_some() && k.bucket != "downloads");
            let name = grouped.map_or(k.name.as_str(), |o| lang::translate(o.name));
            if !l.contains(&name) {
                l.push(name);
            }
        }
        shorten(&l)
    }

    pub fn direct(&self, y: Spot) -> Option<(Deed, usize)> {
        let k = self.item(y)?;
        if k.button.is_some() || k.kind == "held" || self.chosen().next().is_some() {
            return None;
        }
        let i = match y {
            Spot::Original(i) if (k.selectable || k.turnable) && k.blocker().is_none() => i,
            _ => self.owner(k)?,
        };
        Some((Deed::of(&self.items[i]), i))
    }
    fn owner(&self, k: &Item) -> Option<usize> {
        let found = k.found.as_ref()?;
        self.items.iter().position(|x| {
            x.selectable
                && match (x.desktop(), &x.app) {
                    (Some(p), _) if x.kind == "program" => p.name == found.name && p.version == found.version,
                    (_, Some(a)) if x.kind == "app" => a.folder == found.folder,
                    _ => false,
                }
        })
    }

    pub fn in_choices(&self) -> bool {
        is_card(&self.page) && self.search.trim().is_empty() && self.last.is_some()
    }
    fn choose(&mut self, i: usize) {
        if let Some(n) = self.sections.iter().position(|b| b.l.contains(&i)) {
            self.look(Spot::Section(n));
        }
        let on = self.items[i].selectable && !self.items[i].selected;
        let group = self.items[i].group.clone();
        for k in self.items.iter_mut().filter(|k| k.group == group) {
            k.selected = false;
        }
        self.select(i, on);
    }
    fn choose_beside(&mut self, section: usize, back: bool) {
        let Some(l) = self.sections.get(section).map(|b| b.l.clone()) else { return };
        let at = |fits: fn(&Item) -> bool| l.iter().position(|i| fits(&self.items[*i]));
        let now = at(|k| k.selected).or(at(|k| k.applied)).unwrap_or(0);
        let next = if back { now.saturating_sub(1) } else { (now + 1).min(l.len() - 1) };
        if next != now {
            self.choose(l[next]);
        }
    }
    pub fn undoable(&self, section: usize) -> Option<String> {
        let b = self.sections.get(section)?;
        b.l.iter().map(|i| &self.items[*i]).find(|k| k.button == Some("Undo")).map(|k| k.id.clone())
    }
    fn undo_list(&self) -> Vec<String> {
        let l = if self.page == "history" { &self.temporary } else { &self.items };
        let here = l.iter().filter(|k| k.button == Some("Undo") && (k.record.is_some() || k.page == self.page));
        here.filter(|k| !self.prefs.guards(&k.id)).map(|k| k.id.clone()).collect()
    }
    pub fn item(&self, y: Spot) -> Option<&Item> {
        match y {
            Spot::Original(i) => self.items.get(i),
            Spot::Temporary(i) => self.temporary.get(i),
            Spot::Section(_) => None,
        }
    }

    pub fn selected_count(&self) -> usize {
        changes(self.chosen())
    }
    pub fn in_options(&self) -> bool {
        self.page == "options" && self.search.trim().is_empty() && self.last.is_some()
    }
    pub fn in_store(&self) -> bool {
        self.page == "install" && self.search.trim().is_empty() && self.last.is_some()
    }
    pub fn page_order(&self) -> usize {
        self.pages.iter().position(|s| s.id == self.page).unwrap_or(0)
    }
    pub fn on_overview(&self) -> bool {
        self.last.is_none() || self.page == "overview" && self.search.trim().is_empty()
    }

    pub fn page_counts(&self) -> Vec<PageCounts> {
        let mut l = vec![PageCounts::default(); self.pages.len()];
        for k in &self.items {
            for (s, n) in self.pages.iter().zip(&mut l) {
                if s.id == k.page || s.id == k.tab {
                    n.total += 1;
                    n.applied_count += k.applied as usize;
                }
            }
        }
        for (s, n) in self.pages.iter().zip(&mut l) {
            n.selected = changes(self.chosen().filter(|k| s.id == k.page || s.id == k.tab));
        }
        l
    }

    pub fn handle_message(&mut self, h: Message) {
        let is_current = |n: u32| n == self.generation.load(Ordering::Relaxed);
        match h {
            Message::Scanned(Ok(s)) => {
                self.load(s);
                self.go_on_opening();
            }
            Message::Scanned(Err(e)) => self.message(c!("Scan failed"), &e),
            Message::Image(n, i, r) if is_current(n) => {
                let k = &mut self.items[i];
                k.image = r;
                k.wait_images = false;
            }
            Message::Size(n, i, b) if is_current(n) => {
                let k = &mut self.items[i];
                k.size = Some(b);
                k.measuring = false;
                if self.arrange.is_some_and(|(s, _)| s > 0 && self.columns.get(s - 1) == Some(&Column::Size)) {
                    self.build_list();
                } else if self.active == Some(Spot::Original(i)) {
                    self.build_details();
                }
            }
            Message::CloudFiles(n, i, how_many) if is_current(n) => {
                let k = &mut self.items[i];
                write_cloud(k, how_many);
                k.measuring = false;
                match &mut k.kept {
                    Some(kept) => kept.selectable = true,
                    None => k.selectable = true,
                }
                self.build_details();
                self.go_on_opening();
            }
            Message::Content(n, id, l) if is_current(n) => {
                self.items.extend(l.iter().map(|p| part_item(id, p)));
                self.contents.push((id, l));
                if self.page == "cleanup" {
                    self.refresh();
                }
            }
            Message::Features(read, bios) => {
                self.features = read.map_or_else(Reading::Failed, |_| Reading::Ready);
                self.bios = bios.or(self.bios.take());
                self.place_features();
                self.go_on_opening();
            }
            Message::Event(t, id, m) => self.event(t, &id, m),
            Message::Updates(r) => self.place_updates(r),
            Message::Release(r) => {
                match r {
                    Ok(found) => (self.release, self.asked) = (found, Reading::Ready),
                    Err(e) => self.asked = Reading::Failed(e),
                }
                if self.dialog.as_ref().is_some_and(|d| matches!(d.accept, Some((_, Later::CheckUpdate)))) {
                    self.show_news();
                }
            }
            Message::Replaced => {
                self.job = None;
                self.close_dialog();
                self.requests.push(Request::Restart);
            }
            Message::Leftover(l) => self.leftover_list = l,
            Message::Cancelled => {
                self.job = None;
                self.close_dialog();
            }
            Message::News(no, n) => self.news(no, n),
            Message::Games(l) => {
                self.games = Some(l.into_iter().map(Arc::new).collect());
                self.add_found("game");
            }
            Message::Portable(l) => {
                self.portables = Some(l.into_iter().map(Arc::new).collect());
                self.add_found("portable");
            }
            Message::Done(s) => self.done(s),
            _ => {}
        }
    }

    pub fn load(&mut self, s: ScanResult) {
        let chosen = self.items.iter().filter(|k| k.selected && k.kind != "cleanup");
        let kept: HashMap<String, bool> = chosen.map(|k| (k.id.clone(), k.applied)).collect();
        let current = match self.active {
            Some(Spot::Original(i)) => self.items.get(i).map(|k| k.id.clone()),
            _ => None,
        };
        let old = std::mem::take(&mut self.items);
        let mut images: HashMap<String, Image> =
            old.into_iter().filter_map(|k| k.image.map(|image| (k.id, image))).collect();
        self.items = build_items(&s, &self.awaiting);
        self.items.extend(self.found_items(&s));
        for k in &mut self.items {
            k.image = images.remove(&k.id);
        }
        self.keep_items();
        if let Some(id) = current {
            self.active = self.items.iter().position(|k| k.id == id).map(Spot::Original);
        }
        for i in 0..self.items.len() {
            if kept.get(&self.items[i].id) == Some(&self.items[i].applied) {
                self.mark(i, true);
            }
        }
        (self.pages, self.categories) = build_pages(&s.catalog, &mut self.items);
        self.last = Some(s);
        self.load_own();
        self.contents.clear();
        self.disk = disk_space();
        self.measure_now();
        if !features::ready() && self.features != Reading::Busy {
            self.features = Reading::Idle;
        }
        self.read_features();
        self.read_updates();
        self.build_list();
        self.load_details();
    }

    fn read_updates(&mut self) {
        let wanted = self.prefs.updates || self.page == "install";
        if !wanted || self.unseen || self.looked != Reading::Idle || self.last.is_none() || self.busy() {
            return;
        }
        self.looked = Reading::Busy;
        let h = self.messenger.clone();
        std::thread::spawn(move || h.send(Message::Updates(install::newer())));
    }

    fn place_updates(&mut self, r: Res<Vec<Newer>>) {
        self.looked = Reading::Ready;
        let (Ok(l), true) = (r, self.last.is_some()) else { return };
        if l == self.newer {
            return;
        }
        let had = !self.newer.is_empty();
        self.newer = l;
        if had { self.rebuild() } else { self.add_found("update") }
    }

    fn found_items(&self, s: &ScanResult) -> Vec<Item> {
        let updates = self.newer.iter().map(|x| update_item(s, x, self.prefs.holds(&x.id, &x.to)));
        let games = self.games.iter().flatten().map(|g| gaming::item(s, g));
        let portable =
            self.portables.iter().flatten().filter(|p| answers(&p.target) && p.target.exists()).map(portable::item);
        updates.chain(games).chain(portable).collect()
    }

    fn add_found(&mut self, kind: &str) {
        let Some(s) = &self.last else { return };
        let fresh: Vec<Item> = self
            .found_items(s)
            .into_iter()
            .filter(|k| k.kind == kind || kind == "update" && k.kind == "held")
            .collect();
        let first = self.items.len();
        self.items.extend(fresh);
        self.keep_items();
        self.read_icons(self.generation.load(Ordering::Relaxed), first);
        self.refresh();
    }

    fn look_around(&mut self) {
        let Some(s) = self.last.as_ref().filter(|_| !self.unseen) else { return };
        if (self.page == "games" || !self.search.trim().is_empty()) && !self.sought[0] {
            self.sought[0] = true;
            let (h, own) = (self.messenger.clone(), self.prefs.games.clone());
            std::thread::spawn(move || h.send(Message::Games(games::seek(&own))));
        }
        if self.page == "apps" && !self.sought[1] {
            self.sought[1] = true;
            let places = s.installed.iter().filter_map(|p| Some(p.desktop.as_ref()?.place.clone()));
            let mut inside: Vec<PathBuf> = places.filter(|y| !y.as_os_str().is_empty()).collect();
            let h = self.messenger.clone();
            std::thread::spawn(move || {
                inside.extend(games::seek(&[]).into_iter().map(|g| g.folder));
                h.send(Message::Portable(portable::find(&inside)));
            });
        }
    }

    pub fn rebuild(&mut self) {
        if let Some(s) = self.last.take() {
            self.load(s);
        }
    }

    pub fn ask_release(&mut self) {
        if self.asked != Reading::Busy {
            self.asked = Reading::Busy;
            let h = self.messenger.clone();
            std::thread::spawn(move || h.send(Message::Release(update::latest())));
        }
    }

    fn show_news(&mut self) {
        if self.release.is_some() {
            return self.perform(Action::UpdateSelf);
        }
        let one = |x: &(&str, &[&'static str])| Row {
            name: x.0.into(),
            sub: x.1.iter().map(|m| lang::translate(m)).collect::<Vec<_>>().join("\n"),
            ..Default::default()
        };
        self.open_dialog(Dialog {
            title: c!("What's new").into(),
            sub: self.release_text(),
            rows: update::NEWS.iter().map(one).collect(),
            accept: Some((c!("Check for updates"), Later::CheckUpdate)),
            cancel: Some((c!("Close"), Later::Close)),
            ..Default::default()
        });
    }

    #[cfg(feature = "selftest")]
    pub fn refuse(&mut self, why: String) {
        self.asked = Reading::Failed(why);
    }

    pub fn release_text(&self) -> String {
        match (&self.asked, &self.release) {
            (Reading::Busy, _) => c!("Asking GitHub").into(),
            (Reading::Failed(e), _) => e.clone(),
            (_, Some(r)) => cf!("RustDebloat {0} is out, you have {1}.", r.version, update::CURRENT),
            (Reading::Ready, None) => c!("You have the newest version.").into(),
            _ => String::new(),
        }
    }

    pub fn updates_selected(&self) -> bool {
        self.items.iter().filter(|k| k.kind == "update").all(|k| k.selected)
    }

    pub fn unsettled(&self, w: &Wanted) -> bool {
        let reading = matches!(self.features, Reading::Idle | Reading::Busy);
        let waits = |k: &&Item| k.measuring && !k.selectable && k.kept.is_none();
        self.items.iter().filter(waits).any(|k| w.names(&k.id) && (k.kind != "feature" || reading))
    }

    pub fn read_features(&mut self) {
        self.look_around();
        let wanted = self.page == "features" || !self.search.trim().is_empty() || self.names_features();
        if !wanted || self.features != Reading::Idle || self.last.is_none() {
            return;
        }
        self.features = Reading::Busy;
        let (h, first) = (self.messenger.clone(), self.bios.is_none());
        std::thread::spawn(move || {
            com();
            let read = features::load();
            let bios = first.then(|| Bios { facts: firmware::facts(), official: firmware::official() });
            h.send(Message::Features(read, bios));
        });
    }

    fn place_features(&mut self) {
        let Some(s) = &self.last else { return };
        let used = s.facts.in_use();
        for f in &s.catalog.features {
            if let Some(k) = self.items.iter_mut().find(|k| k.kind == "feature" && k.id == f.id) {
                let mut fresh = feature_item(s, f, &self.awaiting);
                warn_of_use(&mut fresh, &used);
                let selected = k.selected && fresh.selectable && k.applied == fresh.applied;
                *k = Item { selected, tab: tab_of(&s.catalog, &fresh.page), ..fresh };
            }
        }
        if matches!(self.features, Reading::Failed(_)) {
            for k in self.items.iter_mut().filter(|k| k.kind == "feature" && k.measuring) {
                k.page.clear();
                k.tab = "";
            }
        }
        self.keep_items();
        self.refresh();
    }

    fn lang_changed(&mut self) {
        let Some(mut s) = self.last.take() else { return };

        for y in programs::run_scan(&Env::real(None)) {
            if let Some(p) = s.installed.iter_mut().find(|p| p.id == y.id) {
                *p = y;
            }
        }
        let mut old_ones = std::mem::take(&mut self.items);
        let mut l = build_items(&s, &self.awaiting);
        for (id, p) in &self.contents {
            l.extend(p.iter().map(|p| part_item(id, p)));
        }
        let found = |k: &Item| matches!(k.kind, "update" | "held" | "game" | "portable");
        for (n, k) in old_ones.iter().enumerate().filter(|x| found(x.1)) {
            let fresh = k.game.as_ref().map(|g| gaming::item(&s, g));
            l.insert(n.min(l.len()), fresh.unwrap_or_else(|| k.clone()));
        }
        for (y, e) in l.iter_mut().zip(&mut old_ones) {
            let selectable = e.kept.map_or(e.selectable, |k| k.selectable);
            (y.selected, y.selectable, y.size, y.measuring) = (e.selected, selectable, e.size, e.measuring);
            (y.image, y.wait_images) = (e.image.take(), e.wait_images);
            write_cloud(y, e.cloud);
        }
        self.items = l;
        self.keep_items();
        (self.pages, self.categories) = build_pages(&s.catalog, &mut self.items);
        self.last = Some(s);
        self.build_list();
    }
    fn option_changed(&mut self) {
        self.frame.c.forget();
        self.prefs.write();
        self.requests.push(Request::Appearance);
    }

    fn load_details(&self) {
        let n = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        if !self.unseen {
            self.read_icons(n, 0);
        }
        let (mut measures, mut last) = (vec![], vec![]);
        for (i, k) in self.items.iter().enumerate() {
            match (k.kind, &k.app, &k.program) {
                ("app", Some(a), _) => measures.push((i, MeasureJob::Folder(a.folder.clone()))),
                ("cleanup", ..) if k.measuring => measures.push((i, MeasureJob::Cleanup(k.bucket))),

                _ if k.measuring && k.desktop().is_some() => {
                    last.extend(k.desktop().map(|p| (i, MeasureJob::Folder(p.place.clone()))))
                }
                (_, _, Some(p)) if k.measuring => measures.push((i, MeasureJob::CloudFiles(p.folders.clone()))),
                _ => {}
            }
        }
        measures.extend(last);
        let (h, generation) = (self.messenger.clone(), self.generation.clone());
        std::thread::spawn(move || {
            for (i, o) in measures {
                if generation.load(Ordering::Relaxed) != n {
                    return;
                }
                h.send(match o {
                    MeasureJob::Folder(k) => Message::Size(n, i, cleanup::folder_size(&k)),
                    MeasureJob::Cleanup(id) => Message::Size(n, i, cleanup::size(id)),
                    MeasureJob::CloudFiles(l) => {
                        Message::CloudFiles(n, i, l.iter().map(|k| programs::cloud_only(k.as_ref())).sum())
                    }
                });
            }
        });
        let (h, generation) = (self.messenger.clone(), self.generation.clone());
        std::thread::spawn(move || {
            for o in cleanup::BUCKETS.iter().filter(|o| o.kind != BucketKind::Single) {
                if generation.load(Ordering::Relaxed) != n {
                    return;
                }
                h.send(Message::Content(n, o.id, cleanup::content(o.id)));
            }
        });
    }

    fn read_icons(&self, n: u32, first: usize) {
        let mut icons = vec![];
        for (i, k) in self.items.iter().enumerate().skip(first) {
            if let Some(a) = &k.app {
                icons.push((i, IconJob::Package(a.folder.clone()), None));
            } else if let Some(y) = k.program.as_ref().map(|p| &p.icon).or(k.startup.as_ref().map(|a| &a.exe)) {
                icons.push((i, IconJob::FromFile(y.clone()), None));
            } else if let Some(y) = k.reveal_path().filter(|_| k.game.is_some() || k.portable.is_some()) {
                icons.push((i, IconJob::FromFile(y.to_string_lossy().into_owned()), None));
            } else if k.wait_images {
                let own = k.store.as_ref().and_then(|a| icon::bundled(&a.id));
                let job = match &k.found {
                    Some(f) if !f.icon.is_empty() => IconJob::FromFile(f.icon.clone()),
                    Some(f) if !f.folder.as_os_str().is_empty() => IconJob::Package(f.folder.clone()),
                    _ => IconJob::Bundled,
                };
                icons.push((i, job, own));
            }
        }
        icons.sort_by_key(|x| !matches!(x.1, IconJob::Bundled));
        let (h, generation) = (self.messenger.clone(), self.generation.clone());
        std::thread::spawn(move || {
            com();
            for (i, s, own) in icons {
                if generation.load(Ordering::Relaxed) != n {
                    return;
                }
                let r = match s {
                    IconJob::Bundled => None,
                    IconJob::Package(k) => icon::package(&k),
                    IconJob::FromFile(y) => icon::file(&y),
                };
                h.send(Message::Image(n, i, r.or_else(|| own.and_then(Image::packed))));
            }
        });
    }

    pub fn open(&mut self, id: &str) {
        if self.page != id || !self.search.is_empty() {
            self.filter_no = 0;
        }
        if self.page != id {
            self.is_open.clear();
            self.scroll_overview = Scroll::default();
            self.frame.start(Motion::Page, 0.0);
        }
        self.page = id.into();
        if !self.search.is_empty() {
            self.search.clear();
            self.requests.push(Request::ClearSearch);
        }
        self.relist();
    }
    pub fn search_changed(&mut self, s: String) {
        if s != self.search {
            if s.trim().is_empty() != self.search.trim().is_empty() {
                self.filter_no = 0;
            }
            self.search = s;
            self.relist();
        }
    }
    fn relist(&mut self) {
        self.all_langs = false;
        self.scroll_list = Scroll::default();
        self.arrange = None;
        self.active = None;
        self.unfolding = None;
        self.read_features();
        self.read_updates();
        self.build_list();
    }

    pub fn refresh(&mut self) {
        let focus = self.frame.focus;
        self.build_list();
        self.frame.focus = focus;
    }

    fn build_list(&mut self) {
        let Some(last) = &self.last else { return };
        if matches!(
            self.frame.focus,
            Some(
                Action::Card(_)
                    | Action::SelectCard(_)
                    | Action::CardButton(_)
                    | Action::SelectSection(_)
                    | Action::DetailButton
            )
        ) {
            self.frame.focus = None;
        }
        self.temporary.clear();
        self.sections.clear();
        let q = self.search.trim();
        let id = if q.is_empty() { self.page.as_str() } else { "search" };
        let folded = fold(q);
        let words: Vec<&str> = folded.split_whitespace().collect();
        let mut l: Vec<usize> = (0..self.items.len())
            .filter(|i| {
                let k = &self.items[*i];
                match id {
                    "search" => {
                        let category = self.categories.iter().find(|c| c.id == k.page).map_or("", |c| c.name.as_str());
                        let tag = install::TAGS.iter().find(|t| t.0 == k.tag).map_or("", |t| lang::translate(t.1));
                        let rust = if k.store.as_ref().is_some_and(|a| a.rust) { "Rust" } else { "" };
                        let shown = [category, tag, rust, &k.name, &k.desc, &k.id, &k.breaks, &k.benefit];
                        k.kind != "cleanup" && !k.page.is_empty() && {
                            let text = fold(
                                &shown
                                    .into_iter()
                                    .chain(k.raws.iter().map(String::as_str))
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            );
                            words.iter().all(|w| text.contains(w))
                        }
                    }
                    tab if TABS.contains(&tab) => k.tab == id,
                    _ => k.page == id,
                }
            })
            .collect();
        let arrangement: (&'static [Column], &'static [Filter]) = match id {
            "overview" | "options" => (&[], &[]),
            card if is_card(card) => (&[], &[]),
            "tools" | "games" => (&[], &[]),
            "apps" => (&[Column::Label, Column::Size], &APP_FILTERS),
            "startup" => (&[Column::Impact, Column::Status], &STARTUP_FILTERS),
            "cleanup" => (&[Column::Size], &[]),
            "history" => (&[Column::When, Column::Button], &[]),
            "install" => (&[], &STORE_FILTERS),
            "features" => (&[], &FEATURE_FILTERS),
            _ => (&[Column::Label], &SETTING_FILTERS),
        };
        (self.columns, self.filters) = arrangement;

        let page = self.pages.iter().find(|s| s.id == id);
        let mut b = Title {
            name: page.map(|s| s.name.clone()).unwrap_or_default(),
            with_icon: matches!(id, "apps" | "startup" | "games"),
            foldable: id == "cleanup" || TABS.contains(&id),
            settings: TABS.contains(&id),
            sorted: matches!(id, "apps" | "startup"),
            ..Default::default()
        };
        let applied_count = l.iter().filter(|i| self.items[**i].applied).count();
        b.sub = match id {
            "overview" | "options" => String::new(),
            "search" => cf!("{0} result|{0} results", l.len()),
            "apps" => cf!("{0} installed", l.iter().filter(|i| self.items[**i].kind != "portable").count()),
            "games" if self.games.is_some() => cf!("{0} game|{0} games", l.len()),
            "games" => String::new(),
            "startup" => cf!("{0} on, {1} off", l.len() - applied_count, applied_count),
            "cleanup" => self
                .disk
                .map(|d| cf!("{0} free of {1}", cleanup::format_size(d.0), cleanup::format_size(d.1)))
                .unwrap_or_default(),
            "history" | "tools" => String::new(),
            "install" => cf!("{0} apps, {1} on this PC", l.len() - self.newer.len(), applied_count),
            card if is_card(card) => {
                let changed = l.iter().filter(|i| self.items[**i].applied && !self.items[**i].is_default()).count();
                let here = |id: &str| l.iter().any(|i| self.items[*i].group == id);
                cf!("{0} of {1} changed", changed, last.catalog.choices.iter().filter(|x| here(&x.id)).count())
            }
            "features" => match &self.features {
                Reading::Busy => c!("Asking Windows which features are on").into(),
                Reading::Failed(e) => e.clone(),
                _ => cf!("{0} features on", applied_count),
            },
            _ => cf!("{0} settings, {1} applied", l.len(), applied_count),
        };
        b.blank = if id == "search" { c!("Nothing like that on this PC.") } else { c!("Nothing matches this filter.") };
        if id == "search" {
            b.name = format!("“{q}”");
        }
        if id == "games" {
            let none = c!("No games found. Add one with its .exe file.");
            b.blank = if self.games.is_some() { none } else { c!("Looking for your games") };
            b.batch = Some(Batch::AddGame);
        }
        if !matches!(id, "search" | "cleanup") && l.iter().any(|i| self.items[*i].recommended()) {
            b.batch = Some(Batch::Recommended);
        }
        if id == "custom" {
            b.batch = l.iter().any(|i| self.items[*i].old_look()).then_some(Batch::Look);
        }
        if id == "startup" && !l.is_empty() {
            b.batch = Some(Batch::Impact);
        }
        if id == "features" && matches!(self.features, Reading::Failed(_)) {
            b.batch = Some(Batch::Features);
        }
        if id == "install" && self.filter_no == UPDATES && l.iter().any(|i| self.items[*i].kind == "update") {
            b.batch = Some(Batch::Updates);
        }
        if id == "cleanup" && self.contents.iter().any(|x| is_leftover(x.0) && !x.1.is_empty()) {
            b.batch = Some(Batch::Leftover);
        }

        let column = |n: usize| n.checked_sub(1).map(|n| self.columns[n]);
        if id == "history" {
            self.temporary = build_history(last, &self.prefs.cleared);
            if let Some((s, descending)) = self.arrange {
                let s = column(s);
                self.temporary.sort_by(|a, b| if descending { compare(b, a, s) } else { compare(a, b, s) });
            }
            let free = |k: &&Item| k.button == Some("Undo") && !self.prefs.guards(&k.id);
            let n = self.temporary.iter().filter(free).count();
            b.batch = (n > 0).then_some(Batch::Undo(n));
            b.clear = !self.temporary.is_empty();
            b.sub = cf!("{0} entry|{0} entries", self.temporary.len());
            b.blank = c!("Nothing here. What you change shows up on this page.");
        }
        if is_card(id) {
            let n = l.iter().filter(|i| self.items[**i].button == Some("Undo")).count();
            b.batch = (n > 0).then_some(Batch::Undo(n));
        }
        if let Some((s, descending)) = self.arrange {
            let s = column(s);
            l.sort_by(|a, b| {
                let (a, b) = (&self.items[*a], &self.items[*b]);
                if descending { compare(b, a, s) } else { compare(a, b, s) }
            });
        }
        self.base = l.clone();
        if let Some((_, fits)) = self.filters.get(self.filter_no) {
            l.retain(|i| fits(&self.items[*i]));
        }

        self.visible.clear();
        if id == "search" || TABS.contains(&id) {
            for s in self.categories.iter().chain(&self.pages) {
                let current: Vec<usize> = l.iter().copied().filter(|i| self.items[*i].page == s.id).collect();
                if !current.is_empty() {
                    self.visible.push(Spot::Section(self.sections.len()));
                    if !b.foldable || self.is_open.contains(&s.id) {
                        self.visible.extend(current.iter().map(|i| Spot::Original(*i)));
                    }
                    self.sections.push(Section {
                        id: s.id.clone(),
                        name: s.name.clone(),
                        desc: s.desc.clone(),
                        glyph: s.glyph,
                        l: current,
                        bucket: None,
                        measuring: false,
                    });
                }
            }
        } else if is_card(id) {
            for x in &last.catalog.choices {
                let current: Vec<usize> = l.iter().copied().filter(|i| self.items[*i].group == x.id).collect();
                if current.len() > 1 {
                    self.visible.push(Spot::Section(self.sections.len()));
                    self.sections.push(Section {
                        id: x.id.clone(),
                        name: lang::text(&x.name),
                        desc: lang::text(&x.desc),
                        glyph: ' ',
                        l: current,
                        bucket: None,
                        measuring: false,
                    });
                }
            }
        } else if id == "cleanup" {
            for o in &cleanup::BUCKETS {
                let current: Vec<usize> = l.iter().copied().filter(|i| self.items[*i].bucket == o.id).collect();
                let measuring = o.kind != BucketKind::Single && !self.contents.iter().any(|x| x.0 == o.id);
                if o.kind == BucketKind::Single {
                    self.visible.extend(current.iter().map(|i| Spot::Original(*i)));
                } else if measuring || !current.is_empty() {
                    self.visible.push(Spot::Section(self.sections.len()));
                    if self.is_open.contains(o.id) {
                        self.visible.extend(current.iter().map(|i| Spot::Original(*i)));
                    }
                    self.sections.push(Section {
                        id: o.id.into(),
                        name: lang::translate(o.name).into(),
                        desc: lang::translate(o.desc).into(),
                        glyph: o.glyph,
                        l: current,
                        bucket: Some(o),
                        measuring,
                    });
                }
            }
        } else if matches!(id, "install" | "tools") || id == "apps" && self.arrange.is_none() {
            let (names, group): (Vec<&str>, fn(&Item) -> usize) = if id == "install" {
                let last = [c!("Updates"), c!("Skipped")];
                (install::TAGS.iter().map(|t| lang::translate(t.1)).chain(last).collect(), |k| {
                    let end = install::TAGS.len() + (k.held > 0) as usize;
                    install::TAGS.iter().position(|t| t.0 == k.tag).unwrap_or(end)
                })
            } else if id == "tools" {
                let names = tools::GROUPS.iter().map(|m| lang::translate(m)).collect();
                (names, |k| tools::locate(&k.id).map_or(0, |t| t.group))
            } else {
                let names = [
                    c!("Suggested for removal"),
                    c!("Programs"),
                    c!("Store apps"),
                    c!("Drivers and runtimes"),
                    c!("Portable programs"),
                ];
                (names.to_vec(), app_group)
            };
            let groups: Vec<Vec<usize>> =
                (0..names.len()).map(|g| l.iter().copied().filter(|i| group(&self.items[*i]) == g).collect()).collect();
            let titled = groups.iter().filter(|g| !g.is_empty()).count() > 1;
            for (name, current) in names.iter().zip(groups).filter(|x| !x.1.is_empty()) {
                if titled {
                    self.visible.push(Spot::Section(self.sections.len()));
                    self.sections.push(Section {
                        id: String::new(),
                        name: name.to_string(),
                        desc: String::new(),
                        glyph: ' ',
                        l: current.clone(),
                        bucket: None,
                        measuring: false,
                    });
                }
                self.visible.extend(current.into_iter().map(Spot::Original));
            }
        } else {
            self.visible =
                l.into_iter().map(Spot::Original).chain((0..self.temporary.len()).map(Spot::Temporary)).collect();
        }
        self.tops = vec![0.0];
        let mut in_block = true;
        self.gaps.clear();
        for y in &self.visible {
            let block =
                matches!(y, Spot::Section(_)) || self.item(*y).is_some_and(|k| k.kind == "cleanup" && k.part.is_none());
            let gap = if b.foldable && block && !in_block { 8.0 } else { 0.0 };
            in_block = block;
            self.gaps.push(gap);
            self.tops.push(
                self.tops.last().unwrap()
                    + gap
                    + match y {
                        Spot::Section(_) if is_card(id) => CHOICE,
                        Spot::Section(_) if b.settings => CATEGORY,
                        Spot::Section(_) if b.foldable => GROUP,
                        Spot::Section(_) => SECTION,
                        y => self.item(*y).map(row_height).unwrap_or(ROW),
                    },
            );
        }
        self.head = b;
        if self.active.is_none_or(|y| !self.visible.contains(&y)) {
            self.active = self.visible.iter().copied().find(|y| self.walkable(*y));
            self.scroll_details = Scroll::default();
        }
        self.build_details();
    }

    fn fold(&mut self, i: usize) {
        let Some(id) = self.sections.get(i).map(|b| b.id.clone()) else { return };
        self.look(Spot::Section(i));
        let was_opened = !self.is_open.remove(&id);
        if was_opened {
            self.is_open.insert(id);
        }
        let (focus, before) = (self.frame.focus, *self.tops.last().unwrap());
        self.build_list();
        self.frame.focus = focus;
        self.unfolding = self
            .visible
            .iter()
            .position(|y| *y == Spot::Section(i))
            .map(|n| (n, *self.tops.last().unwrap() - before))
            .filter(|_| !self.sections[i].id.is_empty());
        self.frame.start(Motion::Fold, 0.0);
        let viewport = self.scroll_list.viewport;
        self.scroll_list.measure(*self.tops.last().unwrap(), viewport);
        if was_opened && let Some(n) = self.visible.iter().position(|y| *y == Spot::Section(i)) {
            let last = n + self.sections[i].l.len();
            self.scroll_list.show(self.tops[n], (self.tops[last + 1] - self.tops[n]).min(viewport));
        }
    }

    fn walkable(&self, y: Spot) -> bool {
        self.head.foldable || self.in_choices() || !matches!(y, Spot::Section(_))
    }

    pub fn section_direct(&self, i: usize) -> Vec<usize> {
        if self.chosen().next().is_some() {
            return vec![];
        }
        let Some(b) = self.sections.get(i) else { return vec![] };
        let fits = |k: &Item| match b.bucket {
            Some(o) => o.kind == BucketKind::Segmented && k.selectable,
            None => k.recommended(),
        };
        b.l.iter().copied().filter(|i| fits(&self.items[*i])).collect()
    }
    pub fn label_of(&self, l: &[usize]) -> String {
        label(l.iter().map(|i| &self.items[*i]))
    }

    pub fn to_free(&self) -> Option<u64> {
        let l = || self.items.iter().filter(|k| k.kind == "cleanup" && k.bucket != "downloads");
        let all = cleanup::BUCKETS.iter().filter(|o| o.kind != BucketKind::Single).count() == self.contents.len();
        (all && l().all(|k| !k.measuring)).then(|| l().filter_map(|k| k.size).sum())
    }

    pub fn group_sizes(&self) -> Vec<(&'static Bucket, u64)> {
        let mut l: Vec<_> = cleanup::BUCKETS
            .iter()
            .filter(|o| o.kind != BucketKind::Personal)
            .map(|o| (o, self.items.iter().filter(|k| k.bucket == o.id).filter_map(|k| k.size).sum()))
            .filter(|x: &(_, u64)| x.1 > 0)
            .collect();
        l.sort_by_key(|x| std::cmp::Reverse(x.1));
        l
    }

    fn look(&mut self, y: Spot) {
        if self.active != Some(y) {
            self.active = Some(y);
            self.scroll_details = Scroll::default();
            self.build_details();
        }
    }

    pub fn build_details(&mut self) {
        let (Some(last), Some(k)) = (&self.last, self.active.and_then(|y| self.item(y))) else {
            self.details = Details::default();
            return;
        };
        let m = Engine::new(None);
        let record_of = last.journal.records.iter().find(|x| x.id == k.id && x.sid == sid());
        let mut a = Details { job_title: c!("Values that will change"), ..Default::default() };
        let (mut info, mut technical) = (vec![], vec![]);
        let add = |l: &mut Vec<(&'static str, String, u32)>, name: &'static str, value: String, color: u32| {
            if !value.is_empty() {
                l.push((name, value, color));
            }
        };
        let presets = PRESETS
            .iter()
            .filter(|p| k.presets.contains(p.0))
            .map(|p| lang::translate(p.1))
            .collect::<Vec<_>>()
            .join(", ");
        let (status, color) = k.status();
        if k.risk > 0 {
            add(
                &mut info,
                c!("Risk"),
                ["", c!("Medium"), c!("High")][k.risk as usize].into(),
                [TEXT, YELLOW, RED][k.risk as usize],
            );
        }
        match k.kind {
            "setting" => {
                let extra = match (k.applied, record_of) {
                    (true, Some(x)) => format!(", {}", lang::date(&x.when)),
                    (true, None) if !k.selected => format!(", {}", c!("not with this tool")),
                    _ => String::new(),
                };
                info.insert(0, (c!("Status"), format!("{status}{extra}"), color));
                add(&mut info, c!("Gain"), k.gain_text(), GREEN);
                if k.applied && !k.turnable && !is_card(&k.page) {
                    let known = c!("Not from here. It's either how Windows comes or its old value isn't known.");
                    add(&mut info, c!("Undo"), known.into(), TEXT);
                }
                let after = match k.effect.as_str() {
                    "explorer" => c!("After Explorer restarts"),
                    "session" => c!("After signing out and in"),
                    "pc" => c!("After a restart"),
                    _ => c!("Right away"),
                };
                add(&mut info, c!("Takes effect"), after.into(), TEXT);
                let peers: Vec<&str> = self
                    .items
                    .iter()
                    .filter(|x| !k.group.is_empty() && x.group == k.group && x.id != k.id)
                    .map(|x| x.name.as_str())
                    .collect();
                add(&mut info, c!("Replaces"), peers.join(", "), TEXT);
                add(&mut technical, c!("Preset"), presets, TEXT);
            }
            "app" | "program" => {
                if k.selected || k.blocker().is_some() {
                    info.insert(0, (c!("Status"), status.into(), color));
                }
                if let Some(u) = &k.app {
                    add(&mut info, c!("Size"), k.size_text(), TEXT);
                    add(
                        &mut info,
                        c!("When removed"),
                        c!("Only for you, or for all accounts and new ones too. You pick before it starts.").into(),
                        TEXT,
                    );
                    add(&mut info, c!("Getting it back"), c!("Reinstall from the Store.").into(), TEXT);
                    add(&mut technical, c!("Preset"), presets, TEXT);
                    add(&mut info, c!("Version"), u.version.clone(), TEXT);
                    add(&mut technical, c!("Package"), u.package.clone(), TEXT);
                    add(&mut technical, c!("Folder"), u.folder.to_string_lossy().into_owned(), TEXT);
                } else if let Some(p) = k.desktop() {
                    if !p.place.as_os_str().is_empty()
                        && admin::running_exes().iter().any(|y| programs::inside(y, &p.place))
                    {
                        add(
                            &mut info,
                            c!("Right now"),
                            c!("The program is open. Close it before removing.").into(),
                            YELLOW,
                        );
                    }
                    add(&mut info, c!("Size"), k.size_text(), TEXT);
                    add(&mut info, c!("Publisher"), p.publisher.clone(), TEXT);
                    add(&mut info, c!("Version"), p.version.clone(), TEXT);
                    add(&mut info, c!("Installed on"), lang::date(&format!("{} ", p.date)).trim_end().into(), TEXT);
                    add(&mut info, c!("Folder"), p.place.to_string_lossy().into_owned(), TEXT);
                    let how = match () {
                        _ if p.lost => c!("It has no uninstaller, so only leftovers are searched."),
                        _ if p.silent => c!("Its own uninstaller runs without asking anything."),
                        _ => c!("Its own uninstaller window opens and you confirm there."),
                    };
                    let then = c!("Then you pick which of its leftovers to delete.");
                    add(&mut info, c!("When removed"), format!("{how} {then}"), TEXT);
                    add(&mut technical, c!("Uninstaller"), format!("{} {}", p.exe, p.arg), TEXT);
                    if let Some((root, a)) = installed::parse(&p.id) {
                        add(
                            &mut technical,
                            c!("Registry entry"),
                            root.whole(&format!("{}{a}", programs::UNINSTALL)),
                            TEXT,
                        );
                    }
                } else if let Some(p) = &k.program {
                    add(&mut info, c!("Getting it back"), c!("Reinstall with Microsoft's installer.").into(), TEXT);
                    add(&mut technical, c!("Uninstaller"), p.exe.clone(), TEXT);
                    add(&mut technical, c!("Folder"), p.folders.join("\n"), TEXT);
                }
            }
            "startup" => {
                info.insert(0, (c!("Status"), status.into(), color));
                add(
                    &mut info,
                    c!("When turned off"),
                    c!("The program stays, it just won't start with Windows.").into(),
                    TEXT,
                );
                if let Some(b) = &k.startup {
                    let (level, color) = k.impact();
                    let detail = match b.cost {
                        Some(c) => cf!(
                            "{0}, {1} s of CPU time and {2} of disk use at the last sign-in",
                            level,
                            lang::decimal(format!("{:.1}", c.cpu_ms as f32 / 1000.0)),
                            cleanup::format_size(c.disk)
                        ),
                        None if last.impact_time.is_empty() => {
                            cf!("{0}. Windows keeps this for administrators only, press Read startup impact.", level)
                        }
                        None => cf!("{0}. Windows has no measurement for it.", level),
                    };
                    add(&mut info, c!("Startup impact"), detail, if b.cost.is_some() { color } else { TEXT });
                    if b.cost.is_some() {
                        add(&mut info, c!("Measured"), lang::date(&last.impact_time), TEXT);
                    }
                    add(
                        &mut info,
                        c!("File"),
                        if b.lost { cf!("{0} (file missing)", b.exe) } else { b.exe.clone() },
                        if b.lost { YELLOW } else { TEXT },
                    );
                    add(&mut technical, c!("Source"), lang::translate(b.source).into(), TEXT);
                    add(
                        &mut technical,
                        c!("Package"),
                        b.app.as_ref().map(|a| a.package.clone()).unwrap_or_default(),
                        TEXT,
                    );
                }
            }
            "install" => {
                info.insert(0, (c!("Status"), status.into(), color));
                if let Some(f) = &k.found {
                    add(&mut info, c!("Version"), f.version.clone(), TEXT);
                    add(&mut technical, c!("Listed as"), f.name.clone(), TEXT);
                    add(&mut technical, c!("Folder"), f.folder.to_string_lossy().into_owned(), TEXT);
                }
                if let Some(a) = &k.store {
                    let (source, how) = if a.github.is_empty() {
                        (
                            c!("WinGet, Microsoft's app catalogue").into(),
                            c!(
                                "Downloaded from its publisher, checked, then installed without questions. Windows may ask for permission."
                            ),
                        )
                    } else {
                        (
                            format!("GitHub, {}", a.id),
                            c!(
                                "The newest release is downloaded from its project page, compared with the checksum there and started."
                            ),
                        )
                    };
                    add(&mut info, c!("Source"), source, TEXT);
                    if !k.applied {
                        add(&mut info, c!("How it installs"), how.into(), TEXT);
                        add(
                            &mut info,
                            c!("Licence"),
                            c!("Installing means you accept its licence terms.").into(),
                            TEXT,
                        );
                    }
                    add(&mut technical, c!("ID"), a.id.clone(), TEXT);
                }
            }
            "game" => {
                for (name, value) in k.game.iter().flat_map(|g| gaming::facts(last, g)) {
                    add(&mut info, name, value, TEXT);
                }
            }
            "portable" => {
                info.insert(0, (c!("Status"), status.into(), color));
                if let Some(p) = &k.portable {
                    add(&mut info, c!("Size"), k.size_text(), TEXT);
                    add(&mut info, c!("Publisher"), p.company.clone(), TEXT);
                    add(&mut info, c!("Version"), p.version.clone(), TEXT);
                    add(&mut info, c!("When removed"), p.removal(), TEXT);
                    let back = c!("Can be restored from the Recycle Bin.");
                    add(&mut info, c!("Getting it back"), back.into(), TEXT);
                }
            }
            "update" | "held" => {
                info.insert(0, (c!("Status"), status.into(), color));
                let from = k.found.as_ref().map(|f| f.version.clone()).unwrap_or_default();
                add(&mut info, c!("Version"), from, TEXT);
                add(&mut info, c!("New version"), k.option.clone(), TEXT);
                add(&mut info, c!("Source"), c!("WinGet, Microsoft's app catalogue").into(), TEXT);
                let how =
                    c!("Downloaded from its publisher, checked, then installed over the old one. Close the app first.");
                add(&mut info, c!("How it updates"), how.into(), TEXT);
                add(&mut technical, c!("ID"), k.store.as_ref().map(|a| a.id.clone()).unwrap_or_default(), TEXT);
            }
            "feature" => {
                info.insert(0, (c!("Status"), status.into(), color));
                if !k.applied {
                    let source = c!("Windows may download the files it needs from Windows Update.");
                    add(&mut info, c!("When turned on"), source.into(), TEXT);
                }
                add(&mut info, c!("Takes effect"), c!("Some features need a restart, you're told if so.").into(), TEXT);
                add(&mut info, c!("Getting it back"), c!("Use the same switch, or Undo in History.").into(), TEXT);
            }
            "repair" => {
                if let Some(r) = repair::locate(&k.id) {
                    add(&mut info, c!("What it does"), lang::translate(r.steps).into(), TEXT);
                    add(&mut info, c!("Takes"), lang::translate(r.time).into(), TEXT);
                    let asks = if r.admin { c!("Needs administrator rights") } else { c!("No permission needed") };
                    add(&mut info, c!("Permission"), asks.into(), TEXT);
                }
            }
            "tool" => {
                let asks = tools::locate(&k.id).is_some_and(|t| t.admin);
                let asks = if asks { c!("Only when you change something") } else { c!("No permission needed") };
                add(&mut info, c!("Permission"), asks.into(), TEXT);
            }
            "panel" => {
                let target = panels::locate(&k.id).map(|p| p.target).unwrap_or_default();
                add(&mut technical, c!("Command"), target.into(), TEXT);
            }
            "restart" if k.id == RESTARTS[0].0 => match &self.bios {
                Some(b) => {
                    info.extend(b.facts.iter().map(|f| {
                        let color = match f.verdict {
                            Verdict::Good => GREEN,
                            Verdict::Look => YELLOW,
                            Verdict::Plain => TEXT,
                        };
                        (f.name, f.value.clone(), color)
                    }));
                    let changing = match b.official {
                        Some(maker) => cf!("{0} documents a way to change them on its business PCs, but it differs by model, so RustDebloat only reads.", maker),
                        None => c!("Your manufacturer documents no way to do it from Windows. Forcing it can leave a PC that won't start, so RustDebloat only reads.").into(),
                    };
                    add(&mut info, c!("Changing them"), changing, TEXT);
                }
                None => add(&mut info, c!("Status"), c!("checking").into(), MUTED),
            },
            "restart" => {
                add(
                    &mut info,
                    c!("Takes effect"),
                    c!("30 seconds after you confirm. Save your work first.").into(),
                    TEXT,
                );
            }
            "cleanup" => {
                let unmeasurable = k.size.is_none() && !k.measuring;
                add(
                    &mut info,
                    c!("Size"),
                    if unmeasurable {
                        c!("Can't be measured without administrator rights").into()
                    } else {
                        k.size_text()
                    },
                    TEXT,
                );
                if let Some(p) = &k.part {
                    add(&mut info, c!("Files"), p.count.to_string(), TEXT);
                    add(&mut info, c!("Modified"), p.when.map(cleanup::day).unwrap_or_default(), TEXT);
                    if !p.program.is_empty() && admin::is_running(p.program) {
                        add(
                            &mut info,
                            c!("Right now"),
                            c!("The program is open. It is skipped unless you close it.").into(),
                            YELLOW,
                        );
                    }
                    let mut paths: Vec<String> = p.paths.iter().take(12).map(|y| long_path(y)).collect();
                    if p.paths.len() > 12 {
                        paths.push(cf!("and {0} more", p.paths.len() - 12));
                    }
                    add(&mut info, c!("Location"), paths.join("\n"), TEXT);
                } else {
                    add(
                        &mut info,
                        c!("Location"),
                        cleanup::paths(k.bucket).iter().map(|y| long_path(y)).collect::<Vec<_>>().join("\n"),
                        TEXT,
                    );
                    add(
                        &mut info,
                        c!("Permission"),
                        if k.admin { c!("Needs administrator rights") } else { c!("No permission needed") }.into(),
                        TEXT,
                    );
                }
                let back = if k.bucket == "downloads" {
                    c!("Can be restored from the Recycle Bin.")
                } else {
                    c!("None, deleted files can't be recovered.")
                };
                add(&mut info, c!("Getting it back"), back.into(), if k.bucket == "downloads" { TEXT } else { YELLOW });
            }
            _ => {
                add(&mut info, c!("Type"), k.kind_name().into(), TEXT);
                add(&mut info, c!("Applied"), k.when(), TEXT);
                if let Some(x) = &k.record {
                    add(&mut technical, c!("ID"), x.id.clone(), TEXT);
                    a.job_title = c!("Values restored by undo");
                    a.ops = x
                        .previous
                        .iter()
                        .rev()
                        .filter_map(|o| Some(m.describe(&Op::parse(&o.raw).ok()?, Some(o))))
                        .collect();
                }
            }
        }
        (a.info, a.technical) = (info, technical);
        for h in &k.raws {
            if let Ok(i) = Op::parse(h) {
                a.ops.push(m.describe(&i, None));
            }
        }

        let places: Vec<String> = a.ops.iter().map(|i| i.place.clone()).collect();
        a.ops.sort_by_key(|i| places.iter().position(|y| *y == i.place));
        if k.applied && !k.raws.is_empty() {
            a.job_title = c!("Values it changes");
        }
        self.details = a;
    }

    pub fn select(&mut self, i: usize, on: bool) {
        self.mark(i, on && self.items[i].selectable);
    }
    pub fn mark(&mut self, i: usize, on: bool) {
        let k = &self.items[i];
        if k.selected == on || on && !k.selectable && !k.turnable {
            return;
        }
        self.items[i].selected = on;
        let group = self.items[i].group.clone();
        if on && !group.is_empty() {
            for (j, k) in self.items.iter_mut().enumerate() {
                if j != i && k.group == group {
                    k.selected = false;
                }
            }
        }
    }
    pub fn select_only(&mut self, fits: impl Fn(&Item) -> bool) {
        for k in &mut self.items {
            k.selected = false;
        }
        for i in 0..self.items.len() {
            if fits(&self.items[i]) {
                self.select(i, true);
            }
        }
        self.build_details();
    }

    fn select_group(&mut self, y: Spot) {
        self.look(y);
        let Spot::Section(i) = y else { return };
        let Some(b) = self.sections.get(i).filter(|b| b.bucket.is_some_and(|o| o.kind == BucketKind::Segmented)) else {
            return;
        };
        let l = b.l.clone();
        let all = l.iter().all(|i| self.items[*i].selected);
        for i in l {
            self.select(i, !all);
        }
    }

    fn change(&mut self, y: Spot) {
        self.look(y);
        let Some(k) = self.item(y) else { return };
        if k.kept.is_some() {
            return self.ask_unprotect(y);
        }
        if let Some(e) = k.blocker() {
            let (b, a) = (cf!("{0} can't be removed right now", k.name), e.to_string());
            return self.message(&b, &a);
        }
        if let Spot::Original(i) = y {
            self.mark(i, !self.items[i].selected);
            self.build_details();
        }
    }

    fn summary(&self, chosen: &[usize]) -> String {
        let l = || chosen.iter().map(|i| &self.items[*i]);
        let tally = |t: &[&str]| l().filter(|k| t.contains(&k.kind)).count();
        let bytes = to_clean(l());
        let mut l = vec![];
        let (setting, app_count, program, startup) =
            (tally(&["setting"]), tally(&["app"]), tally(&["program", "portable"]), tally(&["startup"]));
        let (feature, new, newer) = (tally(&["feature"]), tally(&["install"]), tally(&["update"]));
        if new > 0 {
            l.push(cf!("{0} app to install|{0} apps to install", new));
        }
        if newer > 0 {
            l.push(cf!("{0} app to update|{0} apps to update", newer));
        }
        if feature > 0 {
            l.push(cf!("{0} Windows feature|{0} Windows features", feature));
        }
        if setting > 0 {
            l.push(cf!("{0} setting|{0} settings", setting));
        }
        if app_count > 0 {
            l.push(cf!("{0} app|{0} apps", app_count));
        }
        if program > 0 {
            l.push(cf!("{0} program|{0} programs", program));
        }
        if startup > 0 {
            l.push(cf!("{0} startup program|{0} startup programs", startup));
        }
        if tally(&["cleanup"]) > 0 {
            l.push(if bytes > 0 { cf!("{0} cleanup", cleanup::format_size(bytes)) } else { c!("disk cleanup").into() });
        }
        l.join(", ")
    }

    pub fn leftovers_selected(&self) -> bool {
        self.items.iter().filter(|k| is_leftover(k.bucket)).all(|k| k.selected)
    }

    pub fn open_dialog(&mut self, p: Dialog) {
        let running = self.hidden && self.busy();
        self.hidden = false;
        if running {
            return;
        }
        self.frame.focus =
            if p.accept.is_some() { Some(Action::Accept) } else { p.cancel.as_ref().map(|_| Action::Cancel) };
        self.frame.focus_visible = false;
        self.drag = None;
        self.dialog = Some(p);
    }
    pub fn close_dialog(&mut self) {
        self.dialog = None;
        self.hidden = false;
        self.frame.focus = None;
    }
    pub fn message(&mut self, title: &str, sub: &str) {
        self.open_dialog(Dialog {
            title: title.into(),
            sub: sub.into(),
            cancel: Some((c!("Close"), Later::Close)),
            ..Default::default()
        });
    }

    pub fn review(&mut self, release_on_cancel: bool) {
        self.review_these((0..self.items.len()).filter(|i| self.items[*i].selected).collect(), release_on_cancel);
    }

    fn review_these(&mut self, mut l: Vec<usize>, release_on_cancel: bool) {
        if l.is_empty() {
            return self.message(c!("Nothing to do"), c!("Everything in this selection is already applied."));
        }
        let section = |k: &Item| match k.kind {
            "cleanup" => 6,
            "update" => 5,
            "install" => 4,
            _ if k.applied && k.turnable => 1,
            _ if k.risk > 0 || !k.breaks.is_empty() => 0,
            "setting" | "feature" => 1,
            "app" | "program" | "portable" => 2,
            _ => 3,
        };
        l.sort_by_key(|i| (section(&self.items[*i]), std::cmp::Reverse(self.items[*i].risk)));
        let chosen = || l.iter().map(|i| &self.items[*i]);
        let admin = chosen().any(|k| k.admin);
        let mut rows = vec![];
        let place = |k: &Item| {
            k.desktop().map(|p| p.place.clone()).or(k.portable.as_ref().map(|p| p.target.clone())).unwrap_or_default()
        };
        let is_open = if chosen().any(|k| !place(k).as_os_str().is_empty()) { admin::running_exes() } else { vec![] };
        let mut previous = 9;
        for k in chosen().filter(|k| k.kind != "cleanup") {
            let b = section(k);
            if b != previous {
                previous = b;
                let n = chosen().filter(|k| section(k) == b).count();
                let name = [
                    c!("With side effects"),
                    c!("Other settings"),
                    c!("Apps to remove"),
                    c!("Will be removed from startup"),
                    c!("Apps to install"),
                    c!("Apps to update"),
                ][b];
                rows.push(Row { name: name.into(), right: n.to_string(), section: true, ..Default::default() });
            }
            let returns = k.applied && k.turnable;
            let mut sub = match k.kind {
                _ if returns => String::new(),
                "app" if k.risk > 0 => k.desc.clone(),
                "portable" => k.portable.as_ref().map(|p| p.removal()).unwrap_or_default(),
                _ => k.breaks.clone(),
            };
            let mut risk = if returns { 0 } else { k.risk };
            let folder = place(k);
            if !folder.as_os_str().is_empty() && is_open.iter().any(|y| programs::inside(y, &folder)) {
                sub = format!("{} {sub}", c!("It's open, close it first.")).trim_end().into();
                risk = risk.max(1);
            }
            let right = match k.kind {
                "feature" if k.applied => c!("Off").into(),
                "feature" => c!("On").into(),
                "startup" if returns => c!("On").into(),
                "setting" if returns => c!("Undo").into(),
                "update" => k.desc.clone(),
                "setting" => String::new(),
                _ if b == 0 => k.kind_name().into(),
                _ => String::new(),
            };
            rows.push(Row { name: k.name.clone(), right, sub, risk, ..Default::default() });
        }

        if chosen().any(|k| k.kind == "cleanup") {
            let b = to_clean(chosen());
            rows.push(Row {
                name: c!("To be deleted from disk").into(),
                right: if b > 0 { cleanup::format_size(b) } else { String::new() },
                section: true,
                ..Default::default()
            });
        }
        for o in &cleanup::BUCKETS {
            let mut group: Vec<&Item> = chosen().filter(|k| k.bucket == o.id).collect();
            group.sort_by_key(|k| std::cmp::Reverse(k.size));
            let total: u64 = group.iter().filter_map(|k| k.size).sum();
            let size_of = |b: u64| if b > 0 { cleanup::format_size(b) } else { String::new() };
            if o.kind == BucketKind::Personal {
                rows.extend(group.iter().map(|k| Row {
                    name: k.name.clone(),
                    right: size_of(k.size.unwrap_or(0)),
                    sub: c!("Goes from Downloads to the Recycle Bin").into(),
                    ..Default::default()
                }));
            } else if !group.is_empty() {
                let mut sub = String::new();
                if o.kind == BucketKind::Segmented {
                    sub = group.iter().take(3).map(|k| k.name.as_str()).collect::<Vec<_>>().join(", ");
                    if group.len() > 3 {
                        sub = cf!("{0} and {1} more", sub, group.len() - 3);
                    }
                    sub += ". ";
                }
                sub += lang::translate(o.breaks);
                rows.push(Row {
                    name: lang::translate(o.name).into(),
                    right: size_of(total),
                    sub: sub.trim_end().into(),
                    risk: o.risk,
                    ..Default::default()
                });
            }
        }

        let deed = Deed::common(chosen());
        let alone = chosen().next().filter(|_| l.len() == 1 && deed != Deed::Delete);
        let mut warning = match alone {
            Some(k) => {
                rows = rows.pop().into_iter().filter(|x| !x.sub.is_empty()).collect();
                for x in &mut rows {
                    let about = if k.kind == "app" { c!("About this app") } else { c!("Keep in mind") };
                    (x.name, x.right) = (about.into(), String::new());
                }
                let what = match k.kind {
                    "setting" if k.applied && k.undo.is_empty() => {
                        c!("It goes back to the value Windows comes with.").into()
                    }
                    "setting" if k.applied => c!("It goes back to how it was before RustDebloat.").into(),
                    "setting" | "feature" | "update" => k.desc.clone(),
                    _ => String::new(),
                };
                vec![what].into_iter().filter(|m| !m.is_empty()).collect()
            }
            _ if deed == Deed::Mixed => vec![format!("{}.", self.summary(&l))],
            _ => vec![],
        };
        if chosen().any(|k| k.desktop().is_some()) {
            warning
                .push(c!("Programs go with their own uninstaller, then you're asked about what's left behind.").into());
        }
        if chosen().any(|k| k.kind == "cleanup" && k.bucket != "downloads") {
            warning.push(c!("Disk cleanup can't be undone.").into());
        }
        if admin {
            warning.push(c!("Windows will ask for permission once.").into());
        }
        if chosen().any(|k| k.kind == "install") {
            warning.push(
                c!(
                    "Installing means you accept each app's licence terms. Windows may ask for permission for each one."
                )
                .into(),
            );
        }

        if chosen().any(|k| k.kind == "update") {
            let words = c!("Close the apps first. Windows may ask for permission for each one.");
            warning.push(words.into());
        }

        let system = chosen().any(|k| k.admin && k.kind != "cleanup");
        let restore_point = match self.prefs.restore_point {
            RestoreMode::Ask => Some(false),
            RestoreMode::Always => Some(true),
            RestoreMode::Never => None,
        };
        let p = Dialog {
            title: alone.map_or_else(|| label(chosen()), |k| deed.title(&k.name)),
            sub: warning.join(" "),
            rows,
            restore_point: restore_point.filter(|_| system),
            only_me: chosen().any(|k| k.kind == "app").then_some(self.prefs.only_me),
            accept: Some((deed.verb(), Later::Apply(l))),
            cancel: Some((c!("Cancel"), if release_on_cancel { Later::CloseAndRelease } else { Later::Close })),
            ..Default::default()
        };
        self.open_dialog(p);
    }

    fn after(&mut self, s: Later, restore_point: bool) {
        self.close_dialog();
        match s {
            Later::Close => {}
            Later::CloseAndRelease => self.select_only(|_| false),
            Later::StopOpening => self.opening = None,
            Later::StartOver => self.start_over(),
            Later::Show(y) => {
                if let Err(e) = admin::show(&y) {
                    self.message(c!("Couldn't open the folder"), &e);
                }
            }
            Later::ReplacePreset(name) => self.save_preset(&name, true),
            Later::DeletePreset(name) => self.delete_preset(&name),
            Later::Unprotect(id) => self.stop_protecting(&id),
            Later::RestartExplorer => admin::restart_explorer(),
            Later::KeepLeftovers => self.leftovers_done(),
            Later::DeleteLeftovers => self.delete_leftovers(),
            Later::Apply(l) if self.needs_winget(&l) => self.offer_winget(),
            Later::Apply(l) => self.apply(&l, restore_point),
            Later::Retry(ids) => {
                let l: Vec<usize> = (0..self.items.len())
                    .filter(|i| self.items[*i].selectable && ids.contains(&self.items[*i].id))
                    .collect();
                let known = |a: &Arc<StoreApp>| self.items.iter().any(|k| k.id == a.item_id());
                let lent: Vec<_> =
                    self.lent.iter().filter(|a| ids.contains(&a.item_id()) && !known(a)).cloned().collect();
                if !l.is_empty() {
                    self.apply(&l, false);
                } else if !lent.is_empty() {
                    self.install_lent(lent);
                }
            }
            Later::Repair(id) => {
                let Some(r) = repair::locate(&id) else { return };
                let name = lang::translate(r.name);
                let (plan, own_jobs) = if r.admin {
                    (Some(json!({ "repairs": [id], "lang": lang::LANGS[lang::selected()].0 })), vec![])
                } else {
                    (None, vec![OwnJob::Repair(id)])
                };
                let done = Box::new(move |_| cf!("{0}: done", name));
                self.run(plan, 1, name, done, HashSet::new(), own_jobs);
            }
            Later::Restart(target) => {
                let plan = json!({ "restart": target, "lang": lang::LANGS[lang::selected()].0 });
                let done = Box::new(|_| c!("The PC restarts in 30 seconds").into());
                self.run(Some(plan), 1, c!("Getting ready to restart"), done, HashSet::new(), vec![]);
                if let Some(job) = &mut self.job {
                    job.restarting = true;
                }
            }
            Later::CancelRestart => repair::cancel_restart(),
            Later::ClearHistory => self.clear_history(),
            Later::CheckUpdate => {
                self.ask_release();
                self.show_news();
            }
            Later::UpdateSelf => {
                let Some(r) = self.release.clone() else { return };
                let job = vec![OwnJob::Update(r)];
                self.run(None, 1, c!("Updating RustDebloat"), Box::new(|_| String::new()), HashSet::new(), job);
            }
            Later::Undo(ids) => {
                let (n, effect) = (ids.len(), self.effects(&ids));
                self.run(
                    Some(json!({ "undo": ids })),
                    n,
                    c!("Undoing"),
                    Box::new(|n| cf!("{0} setting undone|{0} settings undone", n)),
                    effect,
                    vec![],
                );
            }
        }
    }

    pub fn offer_winget(&mut self) {
        self.open_dialog(Dialog {
            title: c!("WinGet isn't on this PC").into(),
            sub: c!("Apps are installed with WinGet, a part of Windows that is missing here. RustDebloat can get it from Microsoft. Your selection stays.").into(),
            accept: Some((c!("Install WinGet"), Later::Repair("repair:winget".into()))),
            cancel: Some((c!("Cancel"), Later::Close)),
            ..Default::default()
        });
    }

    fn clear_history(&mut self) {
        let Some(s) = &mut self.last else { return };
        for k in self.temporary.iter().filter(|k| installed::parse(&k.id).is_some()) {
            scan::clear_removed(&k.id);
            s.journal.records.retain(|x| x.id != k.id);
        }
        self.prefs.cleared = s.journal.records.iter().filter(|k| k.sid == sid()).map(history_key).collect();
        self.prefs.write();
        self.active = None;
        self.build_list();
    }

    fn needs_winget(&self, l: &[usize]) -> bool {
        let from_winget = |k: &Item| k.store.as_ref().is_some_and(|a| a.github.is_empty());
        l.iter().any(|i| from_winget(&self.items[*i])) && install::winget().is_none()
    }

    fn effects(&self, ids: &[String]) -> HashSet<String> {
        let Some(s) = &self.last else { return HashSet::new() };
        let touched = |id: &str| ids.iter().any(|x| x.strip_prefix(BACK).unwrap_or(x) == id);
        s.catalog.settings.iter().filter(|a| touched(&a.id)).map(|a| a.effect.clone()).collect()
    }

    pub fn plan(&self, l: &[usize], restore_point: bool) -> Value {
        let checked = || l.iter().map(|i| &self.items[*i]);
        let id_list =
            |kind: &str| checked().filter(|k| k.kind == kind && k.admin).map(|k| k.id.clone()).collect::<Vec<_>>();
        let returns = |k: &&Item| k.undo.is_empty() && k.applied && !k.back.is_empty();
        let writes = |k: &&Item| !k.raws.is_empty() && k.undo.is_empty() && !returns(k);
        let values = |k: &Item| k.back.iter().map(Previous::json).collect::<Vec<_>>();
        json!({
            "restore_point": restore_point,
            "lang": lang::LANGS[lang::selected()].0,
            "metrics": self.last.as_ref().map(|s| json!({ "startup": s.at_startup() })),
            "undo": checked().filter(|k| !k.undo.is_empty()).map(|k| k.undo.clone()).collect::<Vec<_>>(),
            "settings": checked().filter(writes).map(|k| json!({ "id": k.id, "name": k.name, "kind": k.kind, "group": k.group, "ops": k.raws })).collect::<Vec<_>>(),
            "defaults": checked().filter(returns).map(|k| json!({ "id": k.id, "name": k.name, "values": values(k) })).collect::<Vec<_>>(),
            "keep": self.prefs.folders,
            "only_me": self.prefs.only_me,
            "apps": checked().filter(|k| k.kind == "app").map(|k| json!({ "package": k.id, "name": k.name, "pfn": k.app.as_ref().map(|a| a.pfn.as_str()) })).collect::<Vec<_>>(),
            "impact": self.impact_request(),
            "programs": id_list("program"),
            "cleanup": checked().filter(|k| k.kind == "cleanup" && k.admin).map(|k| k.bucket).collect::<Vec<_>>(),
        })
    }

    fn impact_request(&self) -> Vec<Value> {
        self.items
            .iter()
            .filter_map(|k| k.startup.as_ref())
            .map(|b| {
                let place = b.app.as_ref().map(|a| a.folder.to_string_lossy().into_owned()).unwrap_or(b.target());
                json!({ "id": b.id, "path": place })
            })
            .collect()
    }

    fn apply(&mut self, l: &[usize], restore_point: bool) {
        self.note_before();
        let checked = || l.iter().map(|i| &self.items[*i]);
        let plan = checked().any(|k| k.admin).then(|| self.plan(l, restore_point));
        let mut own_jobs: Vec<OwnJob> =
            checked().filter(|k| !k.admin && k.kind == "program").map(|k| OwnJob::Program(k.id.clone())).collect();
        let mut count = checked().filter(|k| k.kind != "cleanup").count() + restore_point as usize;
        for o in &cleanup::BUCKETS {
            let group: Vec<&Item> = checked().filter(|k| k.bucket == o.id).collect();
            count += !group.is_empty() as usize;
            if !group.is_empty() && !o.admin {
                own_jobs.push(if o.kind == BucketKind::Single {
                    OwnJob::Single(o.id)
                } else {
                    OwnJob::Parts(o.id, group.iter().filter_map(|k| k.part.as_deref().cloned()).collect())
                });
            }
        }
        let effect = checked().map(|k| k.effect.clone()).collect();
        let traces: Vec<Trace> = checked().filter_map(|k| k.desktop()).map(Trace::new).collect();
        if !traces.is_empty() {
            own_jobs.push(OwnJob::Search(traces, false));
        }
        own_jobs.extend(checked().filter_map(|k| k.portable.clone()).map(OwnJob::Discard));
        own_jobs.extend(checked().filter_map(|k| k.store.clone()).map(OwnJob::Install));
        let deed = Deed::common(checked());
        let single =
            checked().next().filter(|k| l.len() == 1 && Deed::of(k) == Deed::Uninstall).map(|k| k.name.clone());
        self.run(
            plan,
            count,
            deed.running(),
            Box::new(move |n| match &single {
                Some(name) if n == 1 => cf!("{0} removed", name),
                _ => deed.done(n),
            }),
            effect,
            own_jobs,
        );
    }

    pub fn stay_silent(&mut self) {
        if let Some(job) = &mut self.job {
            job.silent = true;
        }
    }

    pub fn run(
        &mut self,
        plan: Option<Value>,
        total: usize,
        in_progress: &str,
        done: Box<dyn Fn(usize) -> String>,
        effect: HashSet<String>,
        own_jobs: Vec<OwnJob>,
    ) {
        if self.busy() {
            self.hidden = false;
            return;
        }
        let sub = if plan.is_some() { c!("Waiting for the Windows permission prompt") } else { c!("Starting") };
        let skippable = own_jobs.iter().any(|b| matches!(b, OwnJob::Search(_, false)));
        let new = own_jobs.iter().filter(|b| matches!(b, OwnJob::Install(_) | OwnJob::Update(_))).count();
        let repairs = plan.as_ref().is_some_and(|p| p["repairs"].is_array())
            || own_jobs.iter().any(|b| matches!(b, OwnJob::Repair(_)));
        let installs = plan.is_none() && new == own_jobs.len();
        let queue = own_jobs.iter().filter_map(|b| match b {
            OwnJob::Install(a) if new > 1 => Some(Row { name: a.name.clone(), waiting: true, ..Default::default() }),
            _ => None,
        });
        install::stop(false);
        self.open_dialog(Dialog {
            title: in_progress.into(),
            sub: sub.into(),
            rows: queue.collect(),
            bar: Some((0, total.max(1))),
            skippable,
            stop: (new > 0).then_some(false),
            progress: Some(Progress::new(if installs { Phase::Preparing } else { Phase::Working })),
            hideable: new > 0 || repairs,
            ..Default::default()
        });
        admin::skip_wait("");
        self.job = Some(Job {
            leftovers: vec![],
            effect,
            log: vec![],
            applied_count: 0,
            failed: 0,
            retry: vec![],
            restarting: false,
            silent: false,
            installs,
            cancelled: false,
            fatal: None,
            done,
        });
        let h = self.messenger.clone();
        std::thread::spawn(move || {
            com();
            let (stopped, touched) = (Cell::new(false), Cell::new(false));
            let removed = RefCell::new(HashSet::new());
            let mut handle = |t: char, id: &str, m: &str| {
                stopped.set(stopped.get() || t == 'X');
                touched.set(touched.get() || matches!(t, 'T' | 'H' | 'A' | 'X'));
                if t == 'T' {
                    removed.borrow_mut().insert(id.to_string());
                }
                h.send(Message::Event(t, id.into(), m.into()));
            };
            if let Some(p) = plan {
                if let Err(e) = admin::run(&p, &mut handle) {
                    handle('X', "", &e);
                }
                if p.to_string().contains("feature") {
                    features::forget();
                }
            }
            if !stopped.get() {
                for b in own_jobs {
                    match b {
                        OwnJob::Program(id) => programs::uninstall_and_notify(&id, &Env::real(None), &mut handle),
                        OwnJob::Single(id) => cleanup::perform(id, &mut handle),
                        OwnJob::Parts(id, l) => cleanup::delete(id, &l, &mut handle),
                        OwnJob::Leftover(trace, l) => leftovers::delete(&trace, &l, &Env::real(None), &mut handle),
                        OwnJob::Repair(id) => repair::perform(&id, &mut handle),
                        OwnJob::Discard(p) => p.discard(&mut handle),
                        OwnJob::Update(r) => match update::perform(&r, &mut handle) {
                            Ok(true) => return h.send(Message::Replaced),
                            Ok(false) => return h.send(Message::Cancelled),
                            Err(e) => handle('H', update::ID, &e),
                        },
                        OwnJob::Install(a) => {
                            if install::stopped() || !install::perform(&a, &mut handle) {
                                if !touched.get() {
                                    return h.send(Message::Cancelled);
                                }
                                handle('C', "", "");
                                break;
                            }
                        }
                        OwnJob::Search(l, immediately) => {
                            let o = Env::real(None);
                            if let Err(e) = o.personal_known() {
                                handle('H', "leftovers", &e);
                            }
                            let mut found = vec![];
                            for trace in l
                                .into_iter()
                                .filter(|trace| immediately || removed.borrow().contains(&trace.id))
                                .collect::<Vec<_>>()
                            {
                                handle('B', "leftovers", &cf!("Looking for {0} leftovers", trace.name));
                                let a = leftovers::lookup(&trace, &o);
                                if !a.is_empty() {
                                    found.push((trace, a));
                                }
                            }
                            h.send(Message::Leftover(found));
                        }
                    }
                }
            }

            std::thread::spawn(|| {
                for s in ["Policy", "ImmersiveColorSet", "TraySettings"] {
                    let s = HSTRING::from(s);
                    unsafe {
                        SendMessageTimeoutW(
                            HWND_BROADCAST,
                            WM_SETTINGCHANGE,
                            WPARAM(0),
                            LPARAM(s.as_ptr() as isize),
                            SMTO_ABORTIFHUNG,
                            200,
                            None,
                        )
                    };
                }
                let _ =
                    unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
            });
            h.send(Message::Done(ScanResult::run_scan()));
        });
    }

    pub fn asks_leftovers(&self) -> bool {
        self.pending.is_some()
    }

    pub fn unselect_installs(&mut self) -> usize {
        let l: Vec<usize> =
            (0..self.items.len()).filter(|i| self.items[*i].selected && self.items[*i].kind == "install").collect();
        l.iter().for_each(|i| self.mark(*i, false));
        l.len()
    }

    pub fn own_name(&self, id: &str) -> String {
        let id = id.trim_start_matches("cleanup:");
        let in_journal =
            || self.last.iter().flat_map(|s| &s.journal.records).find(|k| k.id == id).map(|k| k.name.clone());
        match id {
            "restore_point" => c!("Restore point").into(),
            "impact" => c!("Startup impact").into(),
            "boots" => c!("Windows startup").into(),
            "watch" => c!("Update watch").into(),
            "restart" => c!("Restart").into(),
            update::ID => "RustDebloat".into(),
            _ if cleanup::locate(id).is_some() => {
                cleanup::locate(id).map(|o| lang::translate(o.name)).unwrap_or_default().into()
            }
            _ => {
                let item = self.items.iter().find(|k| k.id == id).map(|k| k.name.clone());
                let lent = || self.lent.iter().find(|a| a.item_id() == id).map(|a| a.name.clone());
                let named = self.named.get(id).cloned();
                named.or(item).or_else(lent).or_else(in_journal).unwrap_or(id.into())
            }
        }
    }

    fn event(&mut self, t: char, id: &str, m: String) {
        let id = id.strip_prefix(BACK).unwrap_or(id);
        let name = self.own_name(id);
        let mut target = None;
        if let Some(k) = self.items.iter_mut().find(|k| k.id == id) {
            target = (k.kind == "feature").then_some(!k.applied);
            k.selected &= !matches!(t, 'T' | 'H');
        }
        if t == 'T'
            && let Some(own) = id.strip_prefix(install::UPDATE)
        {
            self.newer.retain(|x| x.id != own);
        }
        let trace = self.items.iter().find(|k| k.id == id).and_then(|k| k.desktop()).map(Trace::new);
        let (Some(job), Some(p)) = (&mut self.job, &mut self.dialog) else { return };
        match t {
            'B' => {
                p.sub = m;
                p.passed = Some(id.to_string()).filter(|id| installed::parse(id).is_some());
                if install::ours(id) {
                    p.progress = Some(Progress::new(Phase::Preparing));
                }
            }
            'D' => {
                let mut l = m.split('|').map(|n| n.parse::<u64>().unwrap_or(0));
                let mut number = || l.next().unwrap_or(0);
                let flow = Flow { done: number(), total: number(), speed: number() };
                let since = p.progress.map_or_else(Instant::now, |g| g.since);
                p.progress = Some(Progress { phase: Phase::Downloading, since, flow });
            }
            'I' => p.progress = Some(Progress::new(Phase::Installing)),
            'C' => job.cancelled = true,

            'A' => {
                let q: Vec<&str> = m.splitn(4, '|').collect();
                let n = job.leftovers.iter().position(|a| a.0 == id).unwrap_or_else(|| {
                    let name =
                        self.leftover_list.iter().find(|a| a.0.id == id).map(|a| a.0.name.clone()).unwrap_or(name);
                    job.leftovers.push((id.into(), Cleaned { name, ..Default::default() }));
                    job.leftovers.len() - 1
                });
                let t = &mut job.leftovers[n].1;
                let number = |i: usize| q.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                (t.bytes, t.count) = (t.bytes + number(0), t.count + number(1) as usize);
                t.backup.extend(q.get(2).filter(|s| !s.is_empty()).map(|s| s.to_string()));
                t.remaining.extend(q.get(3).filter(|s| !s.is_empty()).map(|s| s.to_string()));
                if let Some(c) = &mut p.bar {
                    c.0 = (c.0 + 1).min(c.1);
                }
            }
            'T' | 'H' => {
                let succeeded = t == 'T';
                p.passed = None;
                if let Some(trace) = trace.filter(|_| succeeded) {
                    scan::program_removed(&trace);
                }
                job.applied_count += (succeeded && id != "restore_point") as usize;
                job.failed += !succeeded as usize;
                if !succeeded && install::ours(id) && id != update::ID {
                    job.retry.push(id.into());
                }
                let s = Row {
                    name,
                    sub: m,
                    risk: if succeeded { 0 } else { 2 },
                    mark: Some(succeeded),
                    ..Default::default()
                };
                job.log.push(s.clone());
                let next = p.rows.iter().position(|x| x.waiting).unwrap_or(p.rows.len());
                match p.rows.iter_mut().find(|x| x.waiting && x.name == s.name) {
                    Some(place) => *place = s,
                    None => p.rows.insert(next, s),
                }
                if let Some(c) = &mut p.bar {
                    c.0 = (c.0 + 1).min(c.1);
                }
                if succeeded && id == "restore_point" {
                    self.prefs.last_point = timestamp();
                    self.prefs.write();
                }
                if succeeded && (id == "edge" || id == "onedrive") {
                    scan::mark_removed(id);
                }
                if succeeded && id == "edge" {
                    programs::edge_shortcuts();
                }
            }
            'X' => job.fatal = Some(m),
            'R' => {
                job.effect.insert("pc".into());
                if let Some(on) = target {
                    self.awaiting.insert(id.into(), on);
                }
            }
            _ => {}
        }
    }

    fn done(&mut self, s: Res<ScanResult>) {
        let Some(mut job) = self.job.take() else { return };
        self.close_dialog();
        self.looked = Reading::Idle;
        match s {
            Ok(s) => self.load(s),
            Err(e) => return self.message(c!("Something went wrong"), &e),
        }
        for (_, t) in std::mem::take(&mut job.leftovers) {
            let mut sub = vec![];
            if t.count > 0 {
                sub.push(if t.bytes > 0 {
                    cf!(
                        "{0} item deleted, {1} is in the Recycle Bin.|{0} items deleted, {1} is in the Recycle Bin.",
                        t.count,
                        cleanup::format_size(t.bytes)
                    )
                } else {
                    cf!("{0} item deleted.|{0} items deleted.", t.count)
                });
            }
            sub.extend(t.backup.iter().map(|y| cf!("Registry backup: {0}", y)));
            if !t.remaining.is_empty() {
                sub.push(cf!(
                    "Couldn't delete: {0}. It may be in use, restart and search again from History.",
                    t.remaining.join("; ")
                ));
            }
            let succeeded = t.remaining.is_empty();
            job.failed += !succeeded as usize;
            job.log.push(Row {
                name: cf!("{0} leftovers", t.name),
                sub: sub.join(" "),
                risk: if succeeded { 0 } else { 2 },
                mark: Some(succeeded),
                ..Default::default()
            });
        }

        if let Some(e) = self.pending.take() {
            job.log.splice(0..0, e.log);
            if e.applied_count + e.failed > 0 {
                job.done = e.done;
            }
            (job.applied_count, job.failed) = (job.applied_count + e.applied_count, job.failed + e.failed);
            job.effect.extend(e.effect);
            job.retry.extend(e.retry);
            job.fatal = job.fatal.or(e.fatal);
        } else if !self.leftover_list.is_empty() {
            self.pending = Some(job);
            return self.ask_leftovers();
        }
        self.leftover_list.clear();
        if job.cancelled {
            job.fatal.get_or_insert(c!("You stopped it. The rest wasn't installed.").into());
        }
        self.show_result(job);
    }

    pub fn ask_leftovers(&mut self) {
        let n: usize = self.leftover_list.iter().map(|a| a.1.len()).sum();
        let many = self.leftover_list.len() > 1;
        let mut rows = vec![];
        for (i, (trace, l)) in self.leftover_list.iter().enumerate() {
            let mut previous = 9;
            for (j, a) in l.iter().enumerate() {
                if a.section() != previous {
                    previous = a.section();
                    let name =
                        [c!("Folders"), c!("Shortcuts"), c!("Registry"), c!("Startup, services and permissions")]
                            [previous];
                    rows.push(Row {
                        name: if many { format!("{}: {name}", trace.name) } else { name.into() },
                        section: true,
                        checked: Some(false),
                        ..Default::default()
                    });
                }
                let right = if a.size > 0 { cleanup::format_size(a.size) } else { String::new() };
                rows.push(Row {
                    name: a.name.replace('\\', "\\\u{200B}"),
                    right,
                    sub: a.sub.clone(),
                    risk: a.warning as u8,
                    checked: Some(a.selected),
                    who: (i, j),
                    ..Default::default()
                });
            }
        }
        let mut sub = vec![c!(
            "Checked items are deleted. Folders go to the Recycle Bin, and registry entries are backed up first."
        )];
        if self.leftover_list.iter().any(|a| a.1.iter().any(|x| x.admin)) {
            sub.push(c!("Windows may ask for permission again for some of them."));
        }
        let title = if many {
            cf!("{0} leftover from the removed programs|{0} leftovers from the removed programs", n)
        } else {
            cf!("{0} leftovers: {1}", self.leftover_list[0].0.name, n)
        };
        self.open_dialog(Dialog {
            title,
            sub: sub.join(" "),
            rows,
            accept: Some((c!("Delete selected"), Later::DeleteLeftovers)),
            cancel: Some((c!("Leave them"), Later::KeepLeftovers)),
            ..Default::default()
        });
        self.leftover_summary();
    }

    fn leftover_summary(&mut self) {
        let Some(p) = &mut self.dialog else { return };
        let (mut count, mut bytes, mut title) = (0, 0, None::<usize>);
        for i in 0..p.rows.len() {
            if p.rows[i].section {
                title = Some(i);
            } else if let (Some(selected), Some(b)) = (p.rows[i].checked, title) {
                let (n, m) = p.rows[i].who;
                (count, bytes) =
                    (count + selected as usize, bytes + if selected { self.leftover_list[n].1[m].size } else { 0 });
                let first = i == b + 1;
                p.rows[b].checked = Some(selected && (first || p.rows[b].checked == Some(true)));
            }
        }
        p.footer = if bytes > 0 {
            cf!("{0} item selected, {1}|{0} items selected, {1}", count, cleanup::format_size(bytes))
        } else {
            cf!("{0} item selected|{0} items selected", count)
        };
    }
    fn select_leftover(&mut self, i: usize) {
        let Some(p) = self.dialog.as_mut().filter(|p| p.rows.get(i).is_some_and(|s| s.checked.is_some())) else {
            return;
        };
        p.order = i;
        if p.rows[i].section {
            let last = (i + 1..p.rows.len()).find(|j| p.rows[*j].section).unwrap_or(p.rows.len());
            let l: Vec<usize> = (i + 1..last).filter(|j| p.rows[*j].risk == 0).collect();
            let all = l.iter().all(|j| p.rows[*j].checked == Some(true));
            for j in l {
                p.rows[j].checked = Some(!all);
            }
        } else {
            p.rows[i].checked = p.rows[i].checked.map(|s| !s);
        }
        self.leftover_summary();
    }
    fn leftovers_done(&mut self) {
        self.leftover_list.clear();
        if let Some(job) = self.pending.take().filter(|job| !job.log.is_empty()) {
            self.show_result(job);
        }
    }
    fn delete_leftovers(&mut self) {
        let chosen: Vec<(usize, usize)> = std::mem::take(&mut self.chosen_leftovers);
        let (mut plan, mut own_jobs) = (vec![], vec![]);
        for (i, (trace, l)) in self.leftover_list.iter().enumerate() {
            let checked = |y: bool| {
                l.iter()
                    .enumerate()
                    .filter(|(j, a)| a.admin == y && chosen.contains(&(i, *j)))
                    .map(|x| x.1.clone())
                    .collect::<Vec<_>>()
            };
            let (elevated, user) = (checked(true), checked(false));
            if !elevated.is_empty() {
                plan.push(json!({ "trace": trace.json(), "select": elevated.iter().map(Leftover::key_id).collect::<Vec<_>>() }));
            }
            if !user.is_empty() {
                own_jobs.push(OwnJob::Leftover(trace.clone(), user));
            }
        }
        let n = plan.len() + own_jobs.len();
        if n == 0 {
            return self.leftovers_done();
        }
        let plan = (!plan.is_empty()).then(
            || json!({ "lang": lang::LANGS[lang::selected()].0, "keep": self.prefs.folders, "leftover_jobs": plan }),
        );
        self.run(
            plan,
            n,
            c!("Deleting leftovers"),
            Box::new(|_| c!("Leftovers deleted").into()),
            HashSet::new(),
            own_jobs,
        );
    }

    fn show_result(&mut self, mut job: Job) {
        if job.silent && job.failed == 0 && job.fatal.is_none() {
            return;
        }
        let not = match (job.effect.contains("pc"), job.effect.contains("session")) {
            _ if job.applied_count == 0 => "",

            (true, _) => c!("Restart the PC for some of these."),
            (_, true) => c!("Sign out and back in for some of these."),
            _ => "",
        };
        job.log.sort_by_key(|s| s.mark == Some(true));
        let mut p =
            Dialog { sub: not.into(), rows: job.log, cancel: Some((c!("Close"), Later::Close)), ..Default::default() };
        p.title = match (job.fatal, job.failed) {
            (Some(o), _) => {
                p.sub = o;
                if job.applied_count == 0 {
                    c!("Nothing was changed").into()
                } else {
                    cf!("{0} done, the rest stopped", job.applied_count)
                }
            }
            (_, 0) => (job.done)(job.applied_count),
            (_, n) => cf!("{0} done, {1} failed", job.applied_count, n),
        };
        if job.effect.contains("explorer") && job.applied_count > 0 {
            p.sub =
                format!("{} {}", p.sub, c!("Explorer must restart for the taskbar changes, open folders will close."))
                    .trim()
                    .into();
            p.accept = Some((c!("Restart Explorer"), Later::RestartExplorer));
            p.cancel = Some((c!("Later"), Later::Close));
        } else if job.restarting && job.applied_count > 0 {
            p.accept = Some((c!("Cancel the restart"), Later::CancelRestart));
            p.rows.clear();
        } else if !job.retry.is_empty() {
            p.accept = Some((c!("Try again"), Later::Retry(job.retry)));
        }
        self.open_dialog(p);
    }

    pub fn perform(&mut self, e: Action) {
        match e {
            Action::Page(i) | Action::Shortcut(i) => {
                let id = self.pages[i].id.clone();
                self.is_open.clear();
                self.open(&id);
            }
            Action::Search => self.requests.push(Request::FocusSearch),
            Action::Preset(i) => self.preset = i,
            Action::ReviewPreset => self.use_preset(false),
            Action::SelectPreset => self.use_preset(true),
            Action::SavePreset => self.ask_name(),
            Action::ExportPreset => self.export_preset(),
            Action::DeletePreset => self.ask_delete_preset(),
            Action::Name => self.requests.push(Request::FocusName),
            Action::Protect => self.toggle_protection(),
            Action::SkipVersion => self.hold_update(false),
            Action::NeverUpdate => self.hold_update(true),
            Action::Play => self.play(),
            Action::Unprotect(n) => self.unprotect(n),
            Action::ProtectFolder => self.requests.push(Request::PickFolder),
            Action::OnlyMe(on) => {
                if let Some(p) = &mut self.dialog {
                    p.only_me = p.only_me.map(|_| on);
                    self.prefs.only_me = on;
                    self.prefs.write();
                }
            }
            Action::Watch => {
                let on = self.last.as_ref().is_some_and(|s| !s.watch_on);
                let (job, last) = if on {
                    (c!("Turning the watch on"), c!("Watch is on"))
                } else {
                    (c!("Turning the watch off"), c!("Watch is off"))
                };
                self.run(Some(json!({ "watch": if on { "on" } else { "off" }, "exe": exe_path(), "lang": lang::LANGS[lang::selected()].0 })), 1, job, Box::new(move |_| last.into()), HashSet::new(), vec![]);
            }
            Action::MeasureAgain => self.measure_again(),
            Action::StartOver => self.ask_start_over(),
            Action::ReapplyReverted => {
                let ids: HashSet<String> = self.last.iter().flat_map(|s| &s.reverted).map(|k| k.id.clone()).collect();
                self.select_only(|k| ids.contains(&k.id));
                self.review(true);
            }
            Action::Filter(i) => {
                self.filter_no = i;

                self.is_open =
                    if i > 0 { self.categories.iter().map(|k| k.id.clone()).collect() } else { HashSet::new() };
                self.active = None;
                self.unfolding = None;
                self.scroll_list = Scroll::default();
                self.frame.start(Motion::Page, 0.35);
                self.build_list();
            }

            Action::Column(n) => {
                let reversed =
                    n > 0 && matches!(self.columns.get(n - 1), Some(Column::Size | Column::When | Column::Impact));
                self.arrange = match self.arrange {
                    Some((s, a)) if s == n => (a == reversed).then_some((n, !reversed)),
                    _ => Some((n, reversed)),
                };
                self.active = None;
                self.scroll_list = Scroll::default();
                self.build_list();
            }
            Action::Card(y @ Spot::Section(_)) if self.in_choices() => self.look(y),
            Action::Card(Spot::Section(i)) => self.fold(i),

            Action::Card(y) if self.item(y).is_some_and(|k| k.selectable || k.turnable) => self.change(y),
            Action::Card(y) => self.look(y),
            Action::SelectSection(y) => self.select_group(y),
            Action::Reveal => {
                let path = self.active.and_then(|y| self.item(y)).and_then(|k| k.reveal_path());
                if let Some(Err(e)) = path.map(|y| admin::show(&y)) {
                    self.message(c!("Couldn't open the folder"), &e);
                }
            }
            Action::Website => {
                let page = self.active.and_then(|y| self.item(y)).and_then(Item::website);
                if let Some(Err(e)) = page.map(|p| admin::open(&p)) {
                    self.message(c!("Couldn't open the page"), &e);
                }
            }
            Action::StopInstall => {
                install::stop(true);
                if let Some(p) = &mut self.dialog {
                    p.stop = Some(true);
                    if let Some(t) = &p.tool {
                        t.halt();
                    }
                }
            }
            Action::Hide => {
                self.hidden = self.dialog.as_ref().is_some_and(|p| p.hideable) && self.busy();
                self.frame.focus = None;
            }
            Action::ShowProgress => self.hidden = false,
            Action::Mode(m) => self.set_mode(m),
            Action::Choose(i) => self.choose(i),
            Action::ClearHistory => self.open_dialog(Dialog {
                title: c!("Clear history").into(),
                sub: c!("The list is emptied. Your settings stay as they are, and you can still undo them on their own pages.").into(),
                accept: Some((c!("Clear"), Later::ClearHistory)),
                cancel: Some((c!("Cancel"), Later::Close)),
                ..Default::default()
            }),
            Action::Updates => {
                self.open("install");
                self.perform(Action::Filter(UPDATES));
            }
            Action::UpdateSelf => {
                let Some(r) = &self.release else { return };
                let notes = Row { name: c!("What's new").into(), sub: r.notes.clone(), ..Default::default() };
                let dialog = Dialog {
                    title: cf!("Update RustDebloat to {0}", r.version),
                    sub: cf!("You have {0}. The new one is downloaded from GitHub, compared with the checksum there and opened in place of this one.", update::CURRENT),
                    rows: Some(notes).into_iter().filter(|x| !x.sub.is_empty()).collect(),
                    accept: Some((c!("Update"), Later::UpdateSelf)),
                    cancel: Some((c!("Cancel"), Later::Close)),
                    ..Default::default()
                };
                self.open_dialog(dialog);
            }
            Action::CheckUpdate => self.ask_release(),
            Action::News => self.show_news(),
            Action::AutoUpdate(on) => {
                self.prefs.updates = on;
                self.prefs.write();
            }
            Action::Animations(on) => {
                self.prefs.animations = Some(on);
                self.prefs.write();
                self.animate(on);
            }
            Action::Langs => self.open_langs(!self.all_langs),
            Action::Lang(i) => {
                self.open_langs(false);
                lang::select(i);
                self.option_changed();
                self.lang_changed();
            }
            Action::Theme(i) => {
                theme::select(i);
                self.option_changed();
            }
            Action::Size(i) => {
                self.prefs.size = i;
                self.option_changed();
            }
            Action::SetRestoreMode(i) => {
                self.prefs.restore_point = RESTORE_MODES[i].0;
                self.prefs.write();
            }
            Action::OpenJournal => {
                if let Err(e) = admin::open(&crate::journal::folder_path().to_string_lossy()) {
                    self.message(c!("Couldn't open the folder"), &e);
                }
            }
            Action::ToggleTechnical => self.technical_open = !self.technical_open,
            Action::SelectCard(y) => self.change(y),
            Action::CardButton(y) => self.card_button(y),
            Action::DetailButton => match self.active {
                Some(Spot::Section(i)) if self.in_choices() => {
                    if let Some(id) = self.undoable(i) {
                        self.after(Later::Undo(vec![id]), false);
                    }
                }
                Some(Spot::Section(i))
                    if self.sections[i].bucket.is_some_and(|o| o.kind == BucketKind::Personal) =>
                {
                    if let Some(k) = cleanup::paths(&self.sections[i].id).first() {
                        let _ = admin::open(&k.to_string_lossy());
                    }
                }
                Some(Spot::Section(i)) => {
                    let l = self.section_direct(i);
                    if !l.is_empty() {
                        self.review_these(l, false);
                    }
                }
                Some(y) if self.item(y).is_some_and(|k| k.button.is_some()) => self.card_button(y),
                Some(y) => {
                    if let Some((_, i)) = self.direct(y) {
                        self.review_these(vec![i], false);
                    }
                }
                None => {}
            },
            Action::Batch => match self.head.batch {
                Some(Batch::Impact) => {
                    let plan = json!({ "impact": self.impact_request(), "lang": lang::LANGS[lang::selected()].0 });
                    self.run(
                        Some(plan),
                        1,
                        c!("Reading startup impact"),
                        Box::new(|_| c!("Startup impact is up to date").into()),
                        HashSet::new(),
                        vec![],
                    );
                }
                Some(m @ (Batch::Recommended | Batch::Look)) => {
                    for i in self.base.clone() {
                        let k = &self.items[i];
                        if if m == Batch::Look { k.old_look() } else { k.recommended() } {
                            self.select(i, true);
                        }
                    }
                    self.build_details();
                }
                Some(Batch::Updates) => {
                    let all = self.updates_selected();
                    for i in 0..self.items.len() {
                        if self.items[i].kind == "update" {
                            self.select(i, !all);
                        }
                    }
                    self.build_details();
                }
                Some(Batch::AddGame) => self.requests.push(Request::Pick(FileKind::Program)),
                Some(Batch::Features) => {
                    self.features = Reading::Idle;
                    self.read_features();
                    self.refresh();
                }
                Some(Batch::Leftover) => {
                    let all = self.leftovers_selected();
                    for i in 0..self.items.len() {
                        if is_leftover(self.items[i].bucket) {
                            self.select(i, !all);
                        }
                    }
                    self.build_details();
                }
                Some(Batch::Undo(n)) => {
                    let ids = self.undo_list();
                    let sub = if self.page == "history" {
                        c!("This doesn't bring back removed apps.")
                    } else {
                        c!("The driver goes back to how it was before RustDebloat.")
                    };
                    self.open_dialog(Dialog {
                        title: cf!("Restore {0} setting?|Restore {0} settings?", n),
                        sub: sub.into(),
                        accept: Some((c!("Undo"), Later::Undo(ids))),
                        cancel: Some((c!("Cancel"), Later::Close)),
                        ..Default::default()
                    });
                }
                None => {}
            },
            Action::OpenSelection => self.requests.push(Request::OpenFile),
            Action::SaveSelection => self.save_setup(),
            Action::Unselect => {
                self.select_only(|_| false);
                if self.filters.get(self.filter_no).is_some_and(|s| s.0 == SELECTED.0) {
                    self.perform(Action::Filter(0));
                }
            }
            Action::Review => self.review(false),
            Action::SelectDialogRow(i) if self.work().is_some() => self.tool_row(i),
            Action::SelectDialogRow(i) => self.select_leftover(i),
            Action::RowButton(i) => self.tool_button(i),
            Action::Enter => self.tool_enter(),
            Action::Extra => self.tool_extra(),
            Action::Accept if self.work().is_some() => self.tool_accept(),
            Action::SkipWait => {
                if let Some(id) = self.dialog.as_ref().and_then(|p| p.passed.clone()) {
                    admin::skip_wait(&id);
                }
            }
            Action::Accept | Action::Cancel => {
                let Some(p) = &mut self.dialog else { return };
                if let (Action::Accept, Some(typed)) = (e, &p.input) {
                    let name = profile::clean_name(typed);
                    if !name.is_empty() {
                        self.save_preset(&name, false);
                    }
                    return;
                }
                let restore_point = p.restore_point == Some(true);
                self.chosen_leftovers =
                    p.rows.iter().filter(|s| !s.section && s.checked == Some(true)).map(|s| s.who).collect();
                if let Some((_, s)) = if e == Action::Accept { p.accept.take() } else { p.cancel.take() } {
                    self.after(s, restore_point);
                }
            }
            Action::RestoreMode(n) => {
                if let Some(p) = &mut self.dialog {
                    p.restore_point = p.restore_point.map(|_| n);
                }
            }
            Action::Minimize => self.requests.push(Request::Minimize),
            Action::Maximize => self.requests.push(Request::Maximize),
            Action::Close => self.requests.push(Request::Close),
            Action::Bar(_) => {}
        }
    }

    fn card_button(&mut self, y: Spot) {
        self.look(y);
        let Some(k) = self.item(y) else { return };
        if k.kept.is_some() {
            return self.ask_unprotect(y);
        }
        let id = k.id.clone();
        match k.kind {
            "tool" => return self.start_tool(&id),
            "game" => {
                if let Some(g) = k.game.clone() {
                    self.tune(&g);
                }
                return;
            }
            "repair" => return self.ask_repair(&id),
            "restart" => return self.ask_restart(&id),
            "panel" => {
                if let Some(Err(e)) = panels::locate(&id).map(|p| admin::open(p.target)) {
                    self.message(c!("Couldn't open the window"), &e);
                }
                return;
            }
            _ => {}
        }
        match k.record.clone() {
            Some(k) if installed::parse(&k.id).is_some() => {
                let Some(trace) = scan::removed_trace(&id) else {
                    return self.message(c!("Couldn't look for leftovers"), c!("No undo record for this"));
                };
                let name = trace.name.clone();
                self.run(
                    None,
                    1,
                    c!("Looking for leftovers"),
                    Box::new(move |_| cf!("{0} left nothing behind", name)),
                    HashSet::new(),
                    vec![OwnJob::Search(vec![trace], true)],
                );
            }
            Some(k) if k.kind == "program" => match admin::reinstall(&id) {
                Ok(()) => {
                    scan::clear_removed(&id);
                    self.handle_message(Message::Scanned(ScanResult::run_scan()));
                }
                Err(e) => self.message(c!("Couldn't open the installer"), &e),
            },
            Some(k) if k.kind == "app" => {
                scan::ignore(&k.id);
                if let Err(e) = admin::open(&format!("ms-windows-store://pdp/?PFN={}", k.pfn)) {
                    self.message(c!("Couldn't open the Store"), &e);
                }
            }
            _ => {
                let ids = vec![id];
                let effect = self.effects(&ids);
                self.run(
                    Some(json!({ "undo": ids })),
                    1,
                    c!("Undoing"),
                    Box::new(|_| c!("Undone").into()),
                    effect,
                    vec![],
                );
            }
        }
    }

    fn ask_repair(&mut self, id: &str) {
        let Some(r) = repair::locate(id) else { return };
        let row =
            |name: &str, sub: &str, risk: u8| Row { name: name.into(), sub: sub.into(), risk, ..Default::default() };
        let mut rows =
            vec![row(c!("What it does"), lang::translate(r.steps), 0), row(c!("Takes"), lang::translate(r.time), 0)];
        if !r.breaks.is_empty() {
            rows.push(row(c!("Side effect"), lang::translate(r.breaks), r.risk.max(1)));
        }
        self.open_dialog(Dialog {
            title: lang::translate(r.name).into(),
            sub: lang::translate(r.desc).into(),
            rows,
            accept: Some((c!("Start"), Later::Repair(id.into()))),
            cancel: Some((c!("Cancel"), Later::Close)),
            ..Default::default()
        });
    }

    fn ask_restart(&mut self, id: &str) {
        let bios = id == RESTARTS[0].0;
        self.open_dialog(Dialog {
            title: if bios { c!("Restart into the BIOS?") } else { c!("Restart into advanced startup?") }.into(),
            sub: c!("The PC restarts 30 seconds after you confirm. Save your work first.").into(),
            accept: Some((c!("Restart"), Later::Restart(if bios { "bios" } else { "advanced" }))),
            cancel: Some((c!("Cancel"), Later::Close)),
            ..Default::default()
        });
    }

    fn open_langs(&mut self, on: bool) {
        self.all_langs = on;
        if on {
            self.scroll_langs = Scroll::default();
        }
        if self.frame.focus_visible {
            self.frame.focus = Some(if on { Action::Lang(lang::selected()) } else { Action::Langs });
        }
    }

    fn scroll(&mut self, a: Area) -> Option<&mut Scroll> {
        match a {
            Area::Overview => Some(&mut self.scroll_overview),
            Area::List => Some(&mut self.scroll_list),
            Area::Details => Some(&mut self.scroll_details),
            Area::Dialog => self.dialog.as_mut().map(|p| &mut p.scroll),
            Area::Langs => Some(&mut self.scroll_langs),
        }
    }
    fn area(&self) -> Area {
        match self.mouse_x {
            _ if self.covered() => Area::Dialog,
            _ if self.all_langs => Area::Langs,
            _ if self.on_overview() || self.in_options() => match self.mouse_x {
                Some(x) if x >= self.details_x => Area::Details,
                _ => Area::Overview,
            },
            Some(x) if x >= self.details_x => Area::Details,
            _ => Area::List,
        }
    }

    pub fn mouse(&mut self, place: Option<(f32, f32)>) -> bool {
        if let (Some((a, grip)), Some((_, y))) = (self.drag, place) {
            if let Some(k) = self.scroll(a) {
                k.drag(y, grip);
            }
            return true;
        }
        self.mouse_x = place.map(|y| y.0);
        let e = place.and_then(|(x, y)| self.frame.locate(x, y)).map(|b| b.e);
        let changed = e != self.frame.hot;
        if changed {
            self.frame.hot = e;
            self.frame.hint_open = None;
        }
        changed
    }
    pub fn press(&mut self, x: f32, y: f32) -> bool {
        self.held = self.frame.locate(x, y).map(|b| b.e);
        self.frame.hint_open = None;
        self.frame.focus_visible = false;
        if !self.covered() {
            self.frame.focus = None;
        }
        if let Some(Action::Bar(a)) = self.held
            && let Some(k) = self.scroll(a)
        {
            let grip = k.grab(y);
            k.drag(y, grip);
            self.drag = Some((a, grip));
        }
        true
    }
    pub fn release(&mut self, x: f32, y: f32) -> bool {
        self.drag = None;
        let b = self
            .frame
            .locate(x, y)
            .filter(|b| b.clickable || matches!(b.e, Action::Minimize | Action::Maximize | Action::Close))
            .map(|b| b.e);
        if let Some(e) = self.held.take()
            && Some(e) == b
        {
            self.perform(e);
        }
        true
    }

    pub fn right_click(&mut self, x: f32, y: f32) {
        if let Some(Action::Card(k) | Action::SelectCard(k) | Action::SelectSection(k)) =
            self.frame.locate(x, y).map(|b| b.e)
        {
            self.look(k);
        }
    }
    pub fn wheel(&mut self, pixel: f32) {
        self.frame.hint_open = None;
        let a = self.area();
        if let Some(k) = self.scroll(a) {
            k.go(k.target + pixel);
        }
    }

    pub fn step(&mut self, sn: f32) -> bool {
        let (y, moving) = (self.smooth, self.frame.step(sn));
        let mut l = vec![&mut self.scroll_overview, &mut self.scroll_list, &mut self.scroll_details];
        l.push(&mut self.scroll_langs);
        l.extend(self.dialog.as_mut().map(|p| &mut p.scroll));
        l.into_iter().fold(moving, |d, k| k.step(sn, y) || d)
    }

    fn is_tab_stop(&self, e: Action) -> bool {
        match e {
            Action::Page(i) => i == self.page_order(),
            Action::Preset(i) => i == self.preset,
            Action::Filter(i) => i == self.filter_no,
            Action::Lang(i) => match self.frame.focus {
                Some(Action::Lang(n)) => i == n,
                _ => i == lang::selected(),
            },
            Action::Theme(i) => i == theme::selected(),
            Action::Size(i) => i == self.prefs.size,
            Action::Animations(on) => on == self.smooth,
            Action::SetRestoreMode(i) => RESTORE_MODES[i].0 == self.prefs.restore_point,
            Action::RestoreMode(n) => self.dialog.as_ref().is_some_and(|p| p.restore_point == Some(n)),
            Action::OnlyMe(n) => self.dialog.as_ref().is_some_and(|p| p.only_me == Some(n)),
            Action::SelectDialogRow(i) => self.dialog.as_ref().is_some_and(|p| p.order == i),
            Action::Card(y) => self.active == Some(y) || self.active.is_none() && self.visible.first() == Some(&y),
            Action::SelectCard(_) | Action::CardButton(_) | Action::SelectSection(_) | Action::Choose(_) => false,
            _ => true,
        }
    }

    pub fn key_down(&mut self, vk: u32, ctrl: bool, shift: bool) -> bool {
        const TAB: u32 = 9;
        const ENTER: u32 = 13;
        const ESC: u32 = 27;
        const SPACE: u32 = 32;
        match vk {
            ESC if self.covered() => {
                self.perform(if self.busy() { Action::Hide } else { Action::Cancel });
            }
            ESC if self.all_langs => self.open_langs(false),
            ESC if !self.search.is_empty() => {
                let s = self.page.clone();
                self.open(&s);
            }
            0x46 if ctrl && !self.covered() => self.perform(Action::Search),
            TAB => {
                let l: Vec<Action> =
                    self.frame.regions.iter().filter(|b| b.clickable && self.is_tab_stop(b.e)).map(|b| b.e).collect();
                if l.is_empty() {
                    return false;
                }
                let n = self.frame.focus.and_then(|o| l.iter().position(|e| *e == o));
                let y = match (n, shift) {
                    (Some(n), false) => (n + 1) % l.len(),
                    (Some(n), true) => (n + l.len() - 1) % l.len(),
                    (None, false) => 0,
                    (None, true) => l.len() - 1,
                };
                self.set_focus(l[y]);
            }
            ENTER | SPACE => match self.frame.focus {
                Some(Action::Card(y @ Spot::Section(i)))
                    if vk == SPACE
                        && self
                            .sections
                            .get(i)
                            .is_some_and(|b| b.bucket.is_some_and(|o| o.kind == BucketKind::Segmented)) =>
                {
                    self.select_group(y)
                }
                Some(Action::Card(Spot::Section(_))) if self.in_choices() => return false,
                Some(Action::Card(Spot::Section(i))) => self.fold(i),
                Some(Action::RestoreMode(n)) => {
                    self.perform(Action::RestoreMode(!n));
                    self.set_focus(Action::RestoreMode(!n));
                }
                Some(Action::OnlyMe(n)) => {
                    self.perform(Action::OnlyMe(!n));
                    self.set_focus(Action::OnlyMe(!n));
                }
                Some(Action::Card(y)) if self.item(y).is_some_and(|k| k.is_control() && k.button.is_some()) => {
                    self.card_button(y)
                }
                Some(Action::Card(y)) => {
                    let fixed = |k: &Item| !k.selectable && !k.turnable && k.blocker().is_none() && k.kept.is_none();
                    if self.item(y).is_none_or(fixed) {
                        return false;
                    }
                    self.change(y);
                }
                Some(Action::Accept) if self.dialog.as_ref().is_some_and(|p| p.input.is_some()) => {
                    self.perform(Action::Accept)
                }
                Some(e) if self.frame.regions.iter().any(|b| b.e == e) => self.perform(e),
                _ => return false,
            },
            33..=40 => self.arrow(vk),
            _ => return false,
        }
        true
    }

    pub fn set_focus(&mut self, e: Action) {
        self.frame.focus = Some(e);
        self.frame.focus_visible = true;
        self.frame.hint_open = None;
        match e {
            Action::Search => self.requests.push(Request::FocusSearch),
            Action::Name => self.requests.push(Request::FocusName),
            Action::Lang(i) => {
                let row = lang::listed().iter().position(|n| *n == i).unwrap_or(0) as f32;
                self.scroll_langs.show(row * ENTRY, ENTRY);
            }
            Action::SelectDialogRow(i) => {
                if let Some(p) = &mut self.dialog {
                    p.order = i;
                    if let Some((y, h)) = p.places.get(i) {
                        p.scroll.show(*y, *h);
                    }
                }
            }
            Action::Card(y) => {
                self.look(y);
                let n = self.visible.iter().position(|g| *g == y);
                if self.in_store() {
                    if let Some(k) = n.and_then(|n| self.cells.get(n)) {
                        self.scroll_list.show(k.y - SECTION, k.h + SECTION + 8.0);
                    }
                } else if let Some(n) = n {
                    let n0 =
                        if n > 0 && matches!(self.visible[n - 1], Spot::Section(_)) && !matches!(y, Spot::Section(_)) {
                            n - 1
                        } else {
                            n
                        };
                    let (top, sub) = (self.tops[n0], self.tops[n + 1]);
                    self.scroll_list.show(top, sub - top);
                }
            }
            _ => {}
        }
    }

    fn arrow(&mut self, vk: u32) {
        let scroll_by = |n: usize, last: usize| match vk {
            38 => n.saturating_sub(1),
            40 => (n + 1).min(last),
            _ => n,
        };
        if let (Some(Action::RestoreMode(n)), 37 | 39) = (self.frame.focus, vk) {
            self.perform(Action::RestoreMode(!n));
            return self.set_focus(Action::RestoreMode(!n));
        }
        if let (Some(Action::OnlyMe(n)), 37 | 39) = (self.frame.focus, vk) {
            self.perform(Action::OnlyMe(!n));
            return self.set_focus(Action::OnlyMe(!n));
        }
        if let (Some(p), Some(Action::SelectDialogRow(i))) = (&self.dialog, self.frame.focus) {
            let l: Vec<usize> = (0..p.rows.len()).filter(|j| p.rows[*j].checked.is_some()).collect();
            let n = l.iter().position(|j| *j == i).unwrap_or(0);
            let y = match vk {
                36 => 0,
                35 => l.len() - 1,
                33 => n.saturating_sub(6),
                34 => (n + 6).min(l.len() - 1),
                _ => scroll_by(n, l.len() - 1),
            };
            return self.set_focus(Action::SelectDialogRow(l[y]));
        }
        if self.all_langs && !self.covered() {
            let l = lang::listed();
            let now = match self.frame.focus.filter(|_| self.frame.focus_visible) {
                Some(Action::Lang(i)) => i,
                _ => lang::selected(),
            };
            let (n, last) = (l.iter().position(|i| *i == now).unwrap_or(0), l.len() - 1);
            let page = ((self.scroll_langs.viewport / ENTRY) as usize).max(1);
            let n = match vk {
                33 => n.saturating_sub(page),
                34 => (n + page).min(last),
                35 => last,
                36 => 0,
                _ => scroll_by(n, last),
            };
            return self.set_focus(Action::Lang(l[n]));
        }
        if !self.covered() {
            let back = matches!(vk, 37 | 38);
            let in_order = |n: usize, number: usize| if back { n.saturating_sub(1) } else { (n + 1).min(number - 1) };
            let fresh = match self.frame.focus.filter(|_| self.frame.focus_visible && (37..=40).contains(&vk)) {
                Some(Action::Theme(i)) => Some(Action::Theme(in_order(i, theme::THEMES.len()))),
                Some(Action::Size(i)) => Some(Action::Size(in_order(i, prefs::SIZES.len()))),
                Some(Action::Animations(_)) => Some(Action::Animations(back)),
                Some(Action::SetRestoreMode(i)) => Some(Action::SetRestoreMode(in_order(i, RESTORE_MODES.len()))),
                _ => None,
            };
            if let Some(e) = fresh {
                self.perform(e);
                return self.set_focus(e);
            }
            match self.frame.focus.filter(|_| self.frame.focus_visible) {
                Some(Action::Page(i)) => {
                    let n = scroll_by(i, self.pages.len() - 1);
                    if n != i {
                        self.perform(Action::Page(n));
                        self.set_focus(Action::Page(n));
                    }
                    return;
                }
                Some(Action::Preset(i)) => {
                    self.preset = scroll_by(i, self.preset_count() - 1);
                    return self.set_focus(Action::Preset(self.preset));
                }
                Some(Action::Filter(i)) if vk == 37 || vk == 39 => {
                    let n = if vk == 37 { i.saturating_sub(1) } else { (i + 1).min(self.filters.len() - 1) };
                    self.perform(Action::Filter(n));
                    return self.set_focus(Action::Filter(n));
                }

                Some(Action::Card(Spot::Section(i))) if self.in_choices() && (vk == 37 || vk == 39) => {
                    return self.choose_beside(i, vk == 37);
                }
                Some(Action::Card(Spot::Section(i))) if self.head.foldable && (vk == 37 || vk == 39) => {
                    if self.sections.get(i).is_some_and(|b| self.is_open.contains(&b.id) == (vk == 37)) {
                        self.fold(i);
                    }
                    return;
                }
                _ => {}
            }
            if !self.on_overview() && !self.in_options() {
                let l: Vec<Spot> = self.visible.iter().copied().filter(|y| self.walkable(*y)).collect();
                if l.is_empty() {
                    return;
                }
                let Some(n) = self.active.and_then(|s| l.iter().position(|y| *y == s)) else {
                    return self.set_focus(Action::Card(l[0]));
                };
                if self.in_store() {
                    return self.set_focus(Action::Card(self.beside(l[n], vk)));
                }
                let page = ((self.scroll_list.viewport / ROW) as usize).saturating_sub(1).max(1);
                let y = match vk {
                    33 => n.saturating_sub(page),
                    34 => (n + page).min(l.len() - 1),
                    35 => l.len() - 1,
                    36 => 0,
                    37 | 39 => return,
                    _ => scroll_by(n, l.len() - 1),
                };
                return self.set_focus(Action::Card(l[y]));
            }
        }
        let a = if self.covered() { Area::Dialog } else { Area::Overview };
        let Some(k) = self.scroll(a) else { return };
        match vk {
            33 => k.go(k.target - k.viewport * 0.9),
            34 => k.go(k.target + k.viewport * 0.9),
            35 => k.go(f32::MAX),
            36 => k.go(0.0),
            38 => k.go(k.target - 60.0),
            40 => k.go(k.target + 60.0),
            _ => {}
        }
    }
}

impl Ui {
    fn beside(&self, from: Spot, vk: u32) -> Spot {
        let l: Vec<(Spot, Rect)> =
            self.visible.iter().copied().zip(self.cells.iter().copied()).filter(|x| self.walkable(x.0)).collect();
        let Some(n) = l.iter().position(|x| x.0 == from) else { return from };
        let (here, page) = (l[n].1, self.scroll_list.viewport * 0.8);
        let row = |y: Option<f32>| {
            let y = y.unwrap_or(here.y);
            let distance = |r: &Rect| (r.x - here.x).abs();
            l.iter().filter(|x| x.1.y == y).min_by(|a, b| distance(&a.1).total_cmp(&distance(&b.1))).map(|x| x.0)
        };
        let above = || l.iter().map(|x| x.1.y).filter(|y| *y < here.y);
        let below = || l.iter().map(|x| x.1.y).filter(|y| *y > here.y);
        match vk {
            37 => Some(l[n.saturating_sub(1)].0),
            39 => Some(l[(n + 1).min(l.len() - 1)].0),
            36 => Some(l[0].0),
            35 => Some(l[l.len() - 1].0),
            38 => row(above().fold(None, |a: Option<f32>, y| Some(a.map_or(y, |a| a.max(y))))),
            40 => row(below().fold(None, |a: Option<f32>, y| Some(a.map_or(y, |a| a.min(y))))),
            33 => row(above()
                .filter(|y| *y >= here.y - page)
                .fold(None, |a: Option<f32>, y| Some(a.map_or(y, |a| a.min(y))))),
            _ => row(below()
                .filter(|y| *y <= here.y + page)
                .fold(None, |a: Option<f32>, y| Some(a.map_or(y, |a| a.max(y))))),
        }
        .unwrap_or(from)
    }
}

fn long_path(y: &std::path::Path) -> String {
    let u = std::fs::canonicalize(y).unwrap_or(y.into());
    let u = u.to_string_lossy();
    u.strip_prefix(r"\\?\").unwrap_or(&u).into()
}

fn changes<'a>(l: impl Iterator<Item = &'a Item>) -> usize {
    let mut groups: Vec<&str> = vec![];
    let mut n = 0;
    for k in l {
        if k.part.is_none() || k.bucket == "downloads" {
            n += 1;
        } else if !groups.contains(&k.bucket) {
            groups.push(k.bucket);
        }
    }
    n + groups.len()
}
fn to_clean<'a>(l: impl Iterator<Item = &'a Item>) -> u64 {
    l.filter(|k| k.kind == "cleanup").filter_map(|k| k.size).sum()
}
fn label<'a>(l: impl Iterator<Item = &'a Item> + Clone) -> String {
    Deed::common(l.clone()).label(changes(l.clone()), to_clean(l))
}
fn shorten(l: &[&str]) -> String {
    let first = l.iter().take(3).copied().collect::<Vec<_>>().join(", ");
    if l.len() > 3 { cf!("{0} and {1} more", first, l.len() - 3) } else { first }
}
pub fn history_key(k: &Record) -> String {
    format!("{}@{}", k.id, k.when)
}

fn tab_of(cat: &Catalog, category: &str) -> &'static str {
    let home = cat.categories.iter().find(|c| c.id == category).map_or("", |c| c.page.as_str());
    TABS.into_iter().find(|t| *t == home).unwrap_or("")
}

fn build_pages(cat: &Catalog, items: &mut [Item]) -> (Vec<Page>, Vec<Page>) {
    for k in items.iter_mut() {
        k.tab = tab_of(cat, &k.page);
    }
    let s = |id: &str, name: &str, glyph: char| Page { id: id.into(), name: name.into(), desc: String::new(), glyph };
    let mut pages = vec![
        s("overview", c!("Home"), '\u{E80F}'),
        s("settings", c!("Windows settings"), '\u{E770}'),
        s("custom", c!("Customize"), '\u{E771}'),
        s("features", c!("Features and repair"), '\u{E90F}'),
        s("install", c!("Install and update"), '\u{E896}'),
        s("apps", c!("Uninstall apps"), '\u{E74D}'),
        s("startup", c!("Startup"), '\u{E7E8}'),
        s("cleanup", c!("Cleanup"), '\u{EA99}'),
        s("tools", c!("Tools"), '\u{EC7A}'),
        s("history", c!("History"), '\u{E81C}'),
        s("options", c!("Options"), '\u{E713}'),
    ];
    let present = |k: &&Category| items.iter().any(|x| x.page == k.id);
    let cards = CARDS.iter().filter_map(|c| cat.categories.iter().find(|k| k.id == c.0 && k.page == k.id));
    let mut place = 3;
    for k in cards.filter(present) {
        pages.insert(place, s(&k.id, &lang::text(&k.name), k.icon));
        place += 1;
    }
    pages.insert(place, s("games", c!("Games"), '\u{E7FC}'));
    let categories = cat
        .categories
        .iter()
        .filter(|k| present(k) && k.page != k.id)
        .map(|k| Page { desc: lang::text(&k.desc), ..s(&k.id, &lang::text(&k.name), k.icon) })
        .collect();
    (pages, categories)
}

pub fn record_name(last: &ScanResult, k: &Record) -> String {
    let setting = || last.catalog.settings.iter().find(|a| a.id == k.id).map(|a| lang::setting(&a.id, "name", &a.name));
    let app = || last.catalog.apps.iter().find(|a| a.package == k.id).map(|a| lang::text(&a.name));
    let feature = || last.catalog.features.iter().find(|f| f.id == k.id).map(|f| lang::text(&f.name));
    if let Some(id) = k.id.strip_prefix(BACK) {
        let own = last.catalog.settings.iter().find(|a| a.id == id);
        return match own.map(|a| lang::setting(&a.id, "name", &a.name)) {
            Some(name) => cf!("Windows default: {0}", name),
            None => cf!("Turned back on: {0}", k.name),
        };
    }
    setting().or_else(app).or_else(feature).unwrap_or(k.name.clone())
}

#[cfg(feature = "selftest")]
pub fn static_texts() -> Vec<&'static str> {
    let mut l: Vec<&str> = PRESETS.iter().flat_map(|p| [p.1, p.2]).collect();
    let filters = SETTING_FILTERS.iter().chain(&APP_FILTERS).chain(&STARTUP_FILTERS);
    l.extend(filters.chain(&STORE_FILTERS).chain(&FEATURE_FILTERS).map(|s| s.0));
    l.extend(crate::choices::MODES.iter().map(|m| m.1));
    l.extend(HISTORY_BUTTONS.iter().chain(&CONTROL_BUTTONS));
    l.extend(RESTARTS.iter().flat_map(|r| [r.1, r.2]));
    l.extend(crate::scan::SOURCES);
    l
}

fn app_group(k: &Item) -> usize {
    match k.kind {
        "portable" => 4,
        _ if k.recommended() => 0,
        "program" if k.desktop().is_some_and(|p| p.system) => 3,
        "program" => 1,
        _ => 2,
    }
}

fn is_leftover(bucket: &str) -> bool {
    matches!(bucket, "temp" | "browser" | "app" | "dump")
}

fn disk_space() -> Option<(u64, u64)> {
    let y = folder(&windows::Win32::UI::Shell::FOLDERID_Windows);
    let (mut blank, mut total) = (0u64, 0u64);
    unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            &HSTRING::from(y.as_path()),
            None,
            Some(&mut total),
            Some(&mut blank),
        )
    }
    .ok()?;
    Some((blank, total))
}

fn write_cloud(k: &mut Item, how_many: usize) {
    k.cloud = how_many;
    if how_many > 0 {
        k.breaks = format!(
            "{} {}",
            cf!(
                "{0} file is only in the cloud and won't open on this PC. First right-click the folder and choose 'Always keep on this device', or download it from onedrive.com.|{0} files are only in the cloud and won't open on this PC. First right-click the folder and choose 'Always keep on this device', or download them from onedrive.com.",
                how_many
            ),
            k.breaks
        );
    }
}

fn part_item(id: &'static str, p: &Part) -> Item {
    Item {
        id: p.paths.first().map(|y| y.to_string_lossy().into_owned()).unwrap_or_default(),
        kind: "cleanup",
        page: "cleanup".into(),
        name: p.own_name(),
        desc: p.describe(),
        size: Some(p.size),
        selectable: true,
        bucket: id,
        part: Some(Arc::new(p.clone())),
        ..Default::default()
    }
}

fn build_history(last: &ScanResult, cleared: &[String]) -> Vec<Item> {
    let shown = |k: &&Record| k.sid == sid() && !cleared.contains(&history_key(k));
    let mut l: Vec<&Record> = last.journal.records.iter().filter(shown).rev().collect();
    l.sort_by(|a, b| b.when.cmp(&a.when));
    l.into_iter()
        .map(|k| {
            let (button, desc) = match k.kind.as_str() {
                "app" => ("Open in Store", format!("{}, {}", c!("Removed"), k.id)),
                "program" if installed::parse(&k.id).is_some() => ("Find leftovers", c!("Removed").into()),
                "program" => ("Reinstall", c!("Removed").into()),
                "startup" => ("Undo", c!("Removed from startup").into()),
                _ => ("Undo", cf!("{0} value changed|{0} values changed", k.previous.len())),
            };
            Item {
                id: k.id.clone(),
                kind: "history",
                name: record_name(last, k),
                desc,
                applied: true,
                button: Some(button)
                    .filter(|_| button != "Find leftovers" || !last.installed.iter().any(|p| p.id == k.id)),
                record: Some(k.clone()),
                ..Default::default()
            }
        })
        .collect()
}

fn feature_item(s: &ScanResult, f: &Feature, awaiting: &HashMap<String, bool>) -> Item {
    let ready = features::ready() || !f.on.iter().any(|i| i.kind == Kind::Feature);
    let state = if ready { Engine::new(None).status(&f.on) } else { OpState::Absent };
    let waiting = awaiting.get(&f.id).copied();
    let on = waiting.unwrap_or(state == OpState::Applied);
    let (now, other) = if on { (&f.on, &f.off) } else { (&f.off, &f.on) };
    let ours = s.journal.order(&f.id, &sid()).map(|n| &s.journal.records[n].previous);
    Item {
        id: f.id.clone(),
        kind: "feature",
        page: if ready && state == OpState::Absent && waiting.is_none() { String::new() } else { f.category.clone() },
        name: lang::text(&f.name),
        desc: lang::text(&f.desc),
        breaks: if on { String::new() } else { lang::text(&f.breaks) },
        raws: other.iter().map(|i| i.raw.clone()).collect(),
        undo: ours
            .filter(|l| l.iter().map(|o| &o.raw).eq(now.iter().map(|i| &i.raw)))
            .map_or(String::new(), |_| f.id.clone()),
        admin: true,
        applied: on,
        measuring: !ready,
        waiting: waiting.is_some(),
        selectable: ready && waiting.is_none(),
        ..Default::default()
    }
}

fn feature_items(s: &ScanResult, awaiting: &HashMap<String, bool>) -> Vec<Item> {
    let control = |id: &str, kind: &'static str, page: &str, name: &'static str, desc: &'static str| Item {
        id: id.into(),
        kind,
        page: page.into(),
        name: lang::translate(name).into(),
        desc: lang::translate(desc).into(),
        ..Default::default()
    };
    let mut l: Vec<Item> = s.catalog.features.iter().map(|f| feature_item(s, f, awaiting)).collect();
    l.extend(RESTARTS.iter().map(|(id, name, desc)| Item {
        button: Some("Restart").filter(|_| *id != RESTARTS[0].0 || firmware::uefi()),
        ..control(id, "restart", "f-recovery", name, desc)
    }));
    l.extend(repair::REPAIRS.iter().map(|r| Item {
        button: Some("Start"),
        breaks: lang::translate(r.breaks).into(),
        risk: r.risk,
        admin: r.admin,
        ..control(r.id, "repair", "f-repair", r.name, r.desc)
    }));
    l.extend(
        panels::PANELS
            .iter()
            .map(|p| Item { button: Some("Open"), ..control(p.id, "panel", "f-panels", p.name, p.desc) }),
    );
    l
}

fn store_items(s: &ScanResult) -> Vec<Item> {
    let base = |id: String, tag: &'static str, found: Option<Found>| Item {
        id,
        tag,
        kind: "install",
        page: "install".into(),
        applied: found.is_some(),
        selectable: found.is_none(),
        wait_images: found.as_ref().is_some_and(|f| !f.icon.is_empty() || !f.folder.as_os_str().is_empty()),
        found,
        ..Default::default()
    };
    let known = s.catalog.store.iter().map(|a| Item {
        name: a.name.clone(),
        desc: lang::text(&a.desc),
        breaks: lang::text(&a.breaks),
        risk: !a.breaks.is_empty() as u8,
        store: Some(Arc::new(a.clone())),
        wait_images: true,
        ..base(
            a.item_id(),
            install::TAGS.iter().find(|t| t.0 == a.tag).map_or("", |t| t.0),
            s.shelf.found.get(&a.id).cloned(),
        )
    });
    let others = s.shelf.browsers.iter().map(|(id, found)| Item {
        name: found.name.clone(),
        desc: c!("Found on this PC, not in the list").into(),
        ..base(id.clone(), "web", Some(found.clone()))
    });
    known.chain(others).collect()
}

fn update_item(s: &ScanResult, x: &Newer, held: u8) -> Item {
    let known = s.catalog.store.iter().find(|a| equal(&a.id, &x.id));
    let program = s.installed.iter().find(|p| install::same_name(&p.name, &x.name));
    let icon = program.map(|p| Found { icon: p.icon.clone(), ..Default::default() });
    let found = known.and_then(|a| s.shelf.found.get(&a.id).cloned()).or(icon).unwrap_or_default();
    let name = known.map_or(&x.name, |a| &a.name).clone();
    let app = StoreApp { id: x.id.clone(), name: name.clone(), update: true, ..Default::default() };
    Item {
        id: app.item_id(),
        kind: if held > 0 { "held" } else { "update" },
        held,
        page: "install".into(),
        desc: format!("{} \u{2192} {}", x.from, x.to),
        option: x.to.clone(),
        name,
        selectable: held == 0,
        wait_images: true,
        found: Some(Found { version: x.from.clone(), ..found }),
        store: Some(Arc::new(app)),
        ..Default::default()
    }
}

fn way_to_undo(s: &ScanResult, id: &str, applied: bool) -> String {
    let record = if applied { id.to_string() } else { format!("{BACK}{id}") };
    if s.from_us(&record) { record } else { String::new() }
}

fn build_items(s: &ScanResult, awaiting: &HashMap<String, bool>) -> Vec<Item> {
    let mut l: Vec<Item> = s
        .apps
        .iter()
        .map(|u| {
            let k = Item {
                id: u.package.clone(),
                kind: "app",
                page: "apps".into(),
                name: if u.definition.is_some() { lang::text(&u.visible) } else { u.visible.clone() },
                app: Some(u.clone()),
                admin: true,
                selectable: true,
                wait_images: true,
                measuring: true,
                ..Default::default()
            };
            match &u.definition {
                Some(t) => Item { desc: lang::text(&t.desc), risk: t.risk, presets: t.presets.clone(), ..k },
                None => Item { desc: c!("Not recognised, you may have installed it.").into(), risk: 1, ..k },
            }
        })
        .collect();
    l.sort_by_key(|k| match &k.app.as_ref().unwrap().definition {
        None => 3,
        Some(t) if t.presets.contains('b') => 0,
        Some(t) => 1 + t.risk / 2,
    });

    let mut programs: Vec<&Program> = s.installed.iter().collect();
    programs.sort_by(|a, b| sort_by_name(&a.name, &b.name));
    for p in programs {
        let wait_for = p.blocker.is_none() && !p.folders.is_empty();
        let to_measure = p.desktop.as_ref().is_some_and(|m| m.size == 0 && !m.place.as_os_str().is_empty());
        let k = Item {
            id: p.id.clone(),
            kind: "program",
            page: "apps".into(),
            name: p.name.clone(),
            desc: p.desc.clone(),
            breaks: p.blocker.clone().unwrap_or(p.breaks.clone()),
            risk: p.risk,
            admin: p.admin,
            wait_images: true,
            selectable: p.blocker.is_none() && !wait_for,
            measuring: wait_for || to_measure,
            size: p.desktop.as_ref().map(|m| m.size).filter(|b| *b > 0),
            program: Some(p.clone()),
            ..Default::default()
        };
        l.push(k);
    }
    for a in &s.catalog.settings {
        let Some(h) = s.states.get(&a.id) else { continue };
        let applied = *h == OpState::Applied;
        l.push(Item {
            undo: way_to_undo(s, &a.id, applied),
            back: a.back.clone(),
            turnable: applied && !is_card(&a.category) && (s.from_us(&a.id) || !a.back.is_empty()),
            id: a.id.clone(),
            kind: "setting",
            page: a.category.clone(),
            name: lang::setting(&a.id, "name", &a.name),
            desc: lang::setting(&a.id, "desc", &a.desc),
            breaks: lang::setting(&a.id, "breaks", &a.breaks),
            benefit: lang::setting(&a.id, "use", &a.benefit),
            gain: a.gain.clone(),
            risk: a.risk,
            presets: a.presets.clone(),
            group: a.group.clone(),
            option: lang::text(&a.option),
            effect: a.effect.clone(),
            raws: a.ops.iter().map(|i| i.raw.clone()).collect(),
            admin: true,
            applied,
            partial: *h == OpState::Partial,
            selectable: !applied,
            button: (applied && s.from_us(&a.id)).then_some("Undo"),
            ..Default::default()
        });
    }
    l.extend(feature_items(s, awaiting));
    l.extend(store_items(s));
    l.extend(tools::items());
    for b in &s.startup_programs {
        let breaks = match b.name.as_str() {
            _ if !b.is_open => "",
            "SecurityHealth" => c!("Defender's tray icon. Protection stays on but you won't see its warnings."),
            a if a.to_lowercase().contains("vanguard") => {
                c!("Valorant's anti-cheat. The game may refuse to start if this is off.")
            }
            _ => "",
        };
        let desc = match (&b.app, b.exe.as_str()) {
            (Some(_), _) => c!("Store app").into(),
            (_, "") => c!("Empty command").into(),
            _ if b.lost => c!("Its file is gone, entry does nothing").into(),
            (_, e) if !b.company.is_empty() => format!("{}, {}", b.company, e.rsplit('\\').next().unwrap_or(e)),
            (_, e) => e.rsplit('\\').next().unwrap_or(e).into(),
        };
        l.push(Item {
            id: b.id.clone(),
            kind: "startup",
            page: "startup".into(),
            name: b.name.clone(),
            desc,
            breaks: breaks.into(),
            risk: !breaks.is_empty() as u8,
            raws: vec![b.raw.clone()],
            admin: true,
            applied: !b.is_open,
            selectable: b.is_open,
            undo: way_to_undo(s, &b.id, !b.is_open),
            back: turned_on(&b.raw),
            turnable: !b.is_open,
            app: b.app.clone(),
            startup: Some(b.clone()),
            wait_images: true,
            button: (!b.is_open && s.from_us(&b.id)).then_some("Undo"),
            ..Default::default()
        });
    }

    for t in cleanup::BUCKETS.iter().filter(|t| t.kind == BucketKind::Single) {
        l.push(Item {
            id: t.id.into(),
            bucket: t.id,
            kind: "cleanup",
            page: "cleanup".into(),
            name: lang::translate(t.name).into(),
            desc: lang::translate(t.desc).into(),
            breaks: lang::translate(t.breaks).into(),
            risk: t.risk,
            admin: t.admin,
            selectable: true,
            measuring: matches!(t.id, "thumbs" | "wu"),
            ..Default::default()
        });
    }
    let used = s.facts.in_use();
    for k in &mut l {
        warn_of_use(k, &used);
    }
    l
}

fn warn_of_use(k: &mut Item, used: &HashMap<String, &'static str>) {
    let Some(text) = used.get(&k.id).filter(|_| k.applied == (k.kind == "feature")) else { return };
    k.breaks = format!("{} {}", lang::translate(text), k.breaks).trim_end().into();
    k.risk = k.risk.max(1);
}
