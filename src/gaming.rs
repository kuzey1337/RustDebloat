use crate::common::*;
use crate::engine::{Engine, Op, OpState};
use crate::frame::*;
use crate::games::{self, Background, Config, Game};
use crate::reg::Key;
use crate::scan::ScanResult;
use crate::tools::*;
use crate::ui::*;
use crate::{c, cf, cleanup, display, menu, nvidia, setup};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DRIVER: [&str; 5] = ["nv-performance", "nv-prerendered", "nv-frame-cap", "nv-vsync-off", "nv-texture"];
const GPU: &str = "gpu";
const FULLSCREEN: &str = "fullscreen";
const PRIORITY: &str = "priority";
const GPU_KEY: &str = "Software\\Microsoft\\DirectX\\UserGpuPreferences";
const GPU_FLAG: &str = "GpuPreference=";
const LAYERS: &str = "Software\\Microsoft\\Windows NT\\CurrentVersion\\AppCompatFlags\\Layers";
const LAYER: &str = "DISABLEDXMAXIMIZEDWINDOWEDMODE";
const EXECUTION: &str = "HKLM/SOFTWARE/Microsoft/Windows NT/CurrentVersion/Image File Execution Options";

const FAST: usize = 1000;
const SHORTCUT: usize = 1001;
const FORGET: usize = 1002;
const APPS: usize = 2000;

#[derive(Clone, Debug)]
pub struct Switch {
    pub key: &'static str,
    pub name: String,
    pub desc: String,
    pub op: String,
    pub on: bool,
    pub was: bool,
    pub ours: bool,
}

pub struct Tuning {
    pub game: Arc<Game>,
    pub l: Vec<Switch>,
    pub apps: Vec<Background>,
    pub config: Config,
    was: Config,
    ready: bool,
    linked: bool,
}

fn best_card(old: &str) -> String {
    let rest = old.split(';').filter(|p| !p.trim().is_empty() && !p.trim().starts_with(GPU_FLAG));
    rest.map(|p| format!("{p};")).collect::<String>() + GPU_FLAG + "2;"
}
fn with_layer(old: &str) -> String {
    let rest: Vec<&str> = old.split_whitespace().filter(|p| *p != "~" && !equal(p, LAYER)).collect();
    [&["~"], &rest[..], &[LAYER]].concat().join(" ")
}
fn text_at(place: &str, exe: &str) -> String {
    Key::hkcu().look(place).and_then(|k| k.s(exe)).unwrap_or_default()
}

impl Switch {
    fn read(&mut self, exe: &str) {
        self.was = match self.key {
            GPU => text_at(GPU_KEY, exe).split(';').any(|p| p.trim() == "GpuPreference=2"),
            FULLSCREEN => text_at(LAYERS, exe).split_whitespace().any(|p| equal(p, LAYER)),
            _ => Op::parse(&self.op).is_ok_and(|i| Engine::new(None).status([&i]) == OpState::Applied),
        };
        self.on = self.was;
    }
}

impl Tuning {
    fn changed(&self) -> bool {
        self.config != self.was || self.switched()
    }
    fn switched(&self) -> bool {
        self.l.iter().any(|s| s.on != s.was)
    }

    pub fn face(&self) -> Dialog {
        if !self.ready {
            return Dialog {
                title: self.game.name.clone(),
                sub: c!("Reading the settings of this game.").into(),
                cancel: Some((c!("Close"), Later::Close)),
                ..Default::default()
            };
        }
        let mut rows = vec![part(c!("For this game only"))];
        rows.extend(self.l.iter().enumerate().map(|(n, s)| Row {
            checked: Some(s.on),
            who: (n, 0),
            ..row(&s.name, &s.desc)
        }));
        rows.push(part(c!("While you play")));
        rows.push(Row {
            checked: Some(self.config.fast),
            who: (FAST, 0),
            ..row(c!("High performance power plan"), c!("Your own plan comes back when the game closes."))
        });
        rows.push(if self.linked {
            Row { right: c!("Added").into(), tone: Some(GREEN), ..row(c!("Desktop shortcut"), "") }
        } else {
            let sub = c!("Starts the game the same way, without opening RustDebloat.");
            Row { button: Some(c!("Add")), who: (SHORTCUT, 0), ..row(c!("Desktop shortcut"), sub) }
        });
        if !self.apps.is_empty() {
            rows.push(part(c!("Pause these apps while you play")));
        }
        rows.extend(self.apps.iter().enumerate().map(|(n, b)| Row {
            checked: Some(self.config.pause.iter().any(|f| equal(f, &b.file))),
            right: if b.ram > 0 { cleanup::format_size(b.ram) } else { c!("not open").into() },
            tone: Some(MUTED),
            who: (APPS + n, 0),
            ..row(&b.name, "")
        }));
        if self.game.store.is_empty() {
            let name = c!("You added this game");
            rows.push(Row {
                button: Some(c!("Remove")),
                who: (FORGET, 0),
                ..row(name, c!("Only the list forgets it."))
            });
        }
        let changed = self.changed();
        Dialog {
            title: self.game.name.clone(),
            sub: c!("The first part always works. The rest works when you start the game with Play or the shortcut, and ends when it closes.").into(),
            rows,
            footer: if self.switched() { c!("Windows will ask for permission once.").into() } else { String::new() },
            extra: Some(c!("Play")).filter(|_| !changed),
            accept: Some((c!("Save"), Later::Close)),
            blocked: !changed,
            cancel: Some((if changed { c!("Cancel") } else { c!("Close") }, Later::Close)),
            ..Default::default()
        }
    }

    pub fn turn(&mut self, n: usize) -> Option<&'static str> {
        match n {
            FAST => self.config.fast = !self.config.fast,
            _ if n >= APPS => {
                let file = self.apps.get(n - APPS)?.file.clone();
                match self.config.pause.iter().position(|f| equal(f, &file)) {
                    Some(i) => drop(self.config.pause.remove(i)),
                    None => self.config.pause.push(file),
                }
                self.config.pause.sort();
            }
            _ => {
                let s = self.l.get_mut(n)?;
                if s.was && !s.ours {
                    return Some(c!("This wasn't set with RustDebloat, so it stays."));
                }
                s.on = !s.on;
            }
        }
        None
    }

    fn id_of(&self, s: &Switch) -> String {
        format!("{}/{}", self.game.id, s.key)
    }

    pub fn work(&self) -> (Vec<Change>, Vec<String>) {
        let fresh = self.l.iter().filter(|s| s.on && !s.was).map(|s| Change {
            id: self.id_of(s),
            name: format!("{}: {}", self.game.name, s.name),
            kind: "game",
            group: String::new(),
            ops: vec![s.op.clone()],
        });
        let back = self.l.iter().filter(|s| !s.on && s.was).map(|s| self.id_of(s));
        (fresh.collect(), back.collect())
    }

    pub fn told(&mut self, l: Vec<Switch>, mut apps: Vec<Background>) {
        for file in &self.config.pause {
            if !apps.iter().any(|b| equal(&b.file, file)) {
                let name = file.trim_end_matches(".exe").into();
                apps.push(Background { file: file.clone(), name, path: String::new(), ram: 0 });
            }
        }
        (self.l, self.apps, self.ready) = (l, apps, true);
    }
}

fn desktop() -> PathBuf {
    #[cfg(feature = "selftest")]
    return crate::journal::folder_path();
    #[cfg(not(feature = "selftest"))]
    folder(&windows::Win32::UI::Shell::FOLDERID_Desktop)
}

fn settings_on(s: &ScanResult, g: &Game) -> Vec<String> {
    let (start, title) = (format!("{}/", g.id), format!("{}: ", g.name));
    let ours = s.journal.records.iter().filter(|k| k.sid == sid() && k.id.starts_with(&start));
    ours.map(|k| k.name.strip_prefix(&title).unwrap_or(&k.name).to_string()).collect()
}

pub fn item(s: &ScanResult, g: &Arc<Game>) -> Item {
    let (on, config) = (settings_on(s, g).len(), Config::read(&g.id));
    let mut about = vec![if g.store.is_empty() { c!("Added by you").to_string() } else { g.store.clone() }];
    if on > 0 {
        about.push(cf!("{0} setting on|{0} settings on", on));
    }
    if !config.pause.is_empty() {
        about.push(cf!("pauses {0} app|pauses {0} apps", config.pause.len()));
    }
    Item {
        id: g.id.clone(),
        kind: "game",
        page: "games".into(),
        name: g.name.clone(),
        desc: about.join(", "),
        benefit: c!("Set it up once. Play starts the game, pauses the apps you picked and puts everything back when the game closes.").into(),
        button: Some("Set up"),
        wait_images: true,
        game: Some(g.clone()),
        ..Default::default()
    }
}

pub fn facts(s: &ScanResult, g: &Game) -> Vec<(&'static str, String)> {
    let config = Config::read(&g.id);
    let mut playing = vec![];
    if config.fast {
        playing.push(c!("High performance power plan").to_string());
    }
    playing.extend(config.pause.iter().map(|f| cf!("{0} paused", f.trim_end_matches(".exe"))));
    vec![
        (c!("Settings"), settings_on(s, g).join("\n")),
        (c!("While you play"), playing.join("\n")),
        (c!("Program"), g.exe.clone()),
    ]
}

impl Ui {
    fn switches(&self, g: &Game) -> Vec<Switch> {
        let file = g.file();
        let mut l = vec![];
        let mut add = |key: &'static str, name: &str, desc: &str, op: String| {
            let ours = self.last.as_ref().is_some_and(|s| s.from_us(&format!("{}/{key}", g.id)));
            l.push(Switch { key, name: name.into(), desc: desc.into(), op, on: false, was: false, ours });
        };
        let own = |id: &str| self.items.iter().find(|k| k.id == id);
        for id in DRIVER.iter().filter(|_| nvidia::present()) {
            let Some(k) = own(id) else { continue };
            if let Some(rest) = k.raws.first().and_then(|r| r.strip_prefix("nvidia|")) {
                add(id, &k.name, &k.desc, format!("game|{file}|{}|{rest}", g.name.replace('|', " ")));
            }
        }
        let cards = nvidia::present() as u8 + display::present("amd") as u8 + display::present("intel") as u8;
        if cards > 1 {
            add(
                GPU,
                c!("Use the fast graphics card"),
                c!("Windows doesn't start the game on the power saving one."),
                format!("HKCU\\{GPU_KEY}|{}|s|{}", g.exe, best_card(&text_at(GPU_KEY, &g.exe))),
            );
        }
        add(
            PRIORITY,
            c!("High CPU priority"),
            c!("The game goes first when background apps want the processor too."),
            format!("{EXECUTION}/{file}/PerfOptions|CpuPriorityClass|d|3"),
        );
        add(
            FULLSCREEN,
            c!("Turn off full screen optimisations"),
            c!("Helps some older games that stutter in full screen. Leave it off if yours runs well."),
            format!("HKCU\\{LAYERS}|{}|s|{}", g.exe, with_layer(&text_at(LAYERS, &g.exe))),
        );
        l
    }

    pub fn tune(&mut self, g: &Arc<Game>) {
        let config = Config::read(&g.id);
        let (was, game) = (config.clone(), g.clone());
        let work = Tuning { game, l: vec![], apps: vec![], config, was, ready: false, linked: false };
        self.open_tool(Work::Game(work));
        let (mut l, exe) = (self.switches(g), g.exe.clone());
        if let Some(line) = self.line() {
            std::thread::spawn(move || {
                for s in &mut l {
                    s.read(&exe);
                }
                line.tell(News::Game(l, games::pausable()));
            });
        }
    }

    pub fn save_game(&mut self) {
        let Some(Work::Game(t)) = self.work() else { return };
        t.config.write(&t.game.id);
        let (fresh, back) = t.work();
        if fresh.is_empty() && back.is_empty() {
            self.close_dialog();
            return self.rebuild();
        }
        self.run_changes(fresh, back);
    }

    pub fn play(&mut self) {
        let of_dialog = match self.work() {
            Some(Work::Game(t)) => Some(t.game.clone()),
            _ => None,
        };
        let current = || self.active.and_then(|y| self.item(y)).and_then(|k| k.game.clone());
        let Some(g) = of_dialog.or_else(current) else { return };
        self.close_dialog();
        if let Err(e) = games::launch(&g) {
            self.message(c!("Couldn't start the game"), &e);
        }
    }

    pub fn game_button(&mut self, n: usize) {
        let Some(Work::Game(t)) = self.work() else { return };
        let game = t.game.clone();
        if n == FORGET {
            self.prefs.games.retain(|y| !equal(y, &game.exe));
            self.prefs.write();
            Config::default().write(&game.id);
            self.games.iter_mut().for_each(|l| l.retain(|g| g.id != game.id));
            self.close_dialog();
            return self.rebuild();
        }
        let file = format!("{} (RustDebloat).lnk", menu::clean_name(&game.name));
        let start = format!("--game \"{}\"", game.id);
        match setup::shortcut(&desktop().join(file), Path::new(&exe_path()), &start, &game.exe) {
            Ok(()) => t.linked = true,
            Err(e) => return self.say(&e),
        }
        self.say("");
    }

    pub fn add_game(&mut self, exe: &str) {
        let Some(g) = games::own_game(exe) else {
            return self.message(c!("Couldn't add the game"), c!("Pick the .exe file that starts the game."));
        };
        let known = |x: &&Arc<Game>| x.id == g.id || equal(&x.exe, exe);
        let id = match self.games.iter().flatten().find(known) {
            Some(x) => x.id.clone(),
            None => {
                self.prefs.games.push(exe.into());
                self.prefs.write();
                let id = g.id.clone();
                let l = self.games.get_or_insert_default();
                l.push(Arc::new(g));
                l.sort_by(|a, b| sort_by_name(&a.name, &b.name));
                self.rebuild();
                id
            }
        };
        self.show_item(&id);
    }
}

#[cfg(feature = "selftest")]
pub fn static_texts() -> Vec<&'static str> {
    vec!["Set up"]
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    r.check(
        best_card("") == "GpuPreference=2;"
            && best_card("SwapEffectUpgradeEnable=1;GpuPreference=1;") == "SwapEffectUpgradeEnable=1;GpuPreference=2;",
        "the graphics card choice keeps what else is there",
    );
    r.check(
        with_layer("") == format!("~ {LAYER}")
            && with_layer("~ RUNASADMIN HIGHDPIAWARE") == format!("~ RUNASADMIN HIGHDPIAWARE {LAYER}"),
        "and so does the full screen one",
    );
}
