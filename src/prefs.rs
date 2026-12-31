use crate::journal::BACK;
use crate::reg::{Key, RegValue};
use crate::{guard, lang, legacy, theme};

#[cfg(not(feature = "selftest"))]
const PREFS_KEY: &str = "Software\\RustDebloat";
#[cfg(feature = "selftest")]
const PREFS_KEY: &str = "Software\\RustDebloatTestPrefs";
const CLEARED: &str = "ClearedHistory";
const PROTECTED: &str = "Protected";
const FOLDERS: &str = "ProtectedFolders";
const HELD: &str = "HeldUpdates";
const GAMES: &str = "OwnGames";
pub const EVERY: &str = "*";

pub const SIZES: [(&str, f32); 3] = [("100", 0.94), ("115", 1.08), ("130", 1.22)];

pub fn zoom(size: usize, width: f32, height: f32) -> f32 {
    let base = SIZES[size].1;
    base * if width / base >= 2300.0 && height / base >= 1250.0 {
        1.2
    } else if width / base >= 1700.0 && height / base >= 940.0 {
        1.06
    } else {
        1.0
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RestoreMode {
    Ask,
    Always,
    Never,
}
pub const RESTORE_MODES: [(RestoreMode, &str); 3] =
    [(RestoreMode::Ask, "ask"), (RestoreMode::Always, "always"), (RestoreMode::Never, "never")];

#[derive(Clone, Debug)]
pub struct Prefs {
    pub size: usize,
    pub restore_point: RestoreMode,
    pub last_point: String,
    pub animations: Option<bool>,
    pub updates: bool,
    pub cleared: Vec<String>,
    pub only_me: bool,
    pub protected: Vec<(String, String)>,
    pub folders: Vec<String>,
    pub held: Vec<(String, String)>,
    pub games: Vec<String>,
    pub before: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            size: 0,
            restore_point: RestoreMode::Ask,
            last_point: String::new(),
            animations: None,
            updates: true,
            cleared: vec![],
            only_me: false,
            protected: vec![],
            folders: vec![],
            held: vec![],
            games: vec![],
            before: String::new(),
        }
    }
}

impl Prefs {
    pub fn read() -> Prefs {
        legacy::move_lists(&Key::hkcu(), PREFS_KEY);
        let k = Key::hkcu().look(PREFS_KEY);
        let s =
            |name: &str| k.as_ref().and_then(|k| k.s(name).or_else(|| legacy::preference(k, name))).unwrap_or_default();
        lang::select(lang::locate(&s("Language")).unwrap_or_else(lang::system_lang));
        theme::select(theme::THEMES.iter().position(|t| t.id == s("Theme")).unwrap_or(0));
        let rows = |name: &str| -> Vec<String> {
            let value = k.as_ref().and_then(|k| k.value(name).ok().flatten());
            value.map(|v| v.rows()).unwrap_or_default()
        };
        let pairs = |name: &str| -> Vec<(String, String)> {
            let l = rows(name);
            l.iter().filter_map(|s| s.split_once('\t')).map(|(a, b)| (a.into(), b.into())).collect()
        };
        let folders = rows(FOLDERS);
        guard::keep(&folders);
        Prefs {
            size: SIZES.iter().position(|b| b.0 == s("Size")).unwrap_or(0),
            restore_point: RESTORE_MODES
                .iter()
                .find(|n| n.1 == s("RestorePoint"))
                .map(|n| n.0)
                .unwrap_or(RestoreMode::Ask),
            last_point: s("LastRestorePoint"),
            animations: match s("Animations").as_str() {
                "on" => Some(true),
                "off" => Some(false),
                _ => None,
            },
            updates: s("Updates") != "off",
            cleared: rows(CLEARED),
            only_me: s("RemoveFor") == "me",
            protected: pairs(PROTECTED),
            folders,
            held: pairs(HELD),
            games: rows(GAMES),
            before: s("Before"),
        }
    }
    pub fn keep_language() {
        if let Ok(k) = Key::hkcu().make(PREFS_KEY) {
            legacy::store_preferences(&k, &[("Language", lang::LANGS[lang::selected()].0)]);
        }
    }
    pub fn guards(&self, id: &str) -> bool {
        let id = id.strip_prefix(BACK).unwrap_or(id);
        self.protected.iter().any(|p| p.0 == id)
    }

    pub fn holds(&self, id: &str, version: &str) -> u8 {
        match self.held.iter().find(|h| h.0 == id) {
            Some(h) if h.1 == EVERY => 2,
            Some(h) if h.1 == version => 1,
            _ => 0,
        }
    }
    pub fn hold(&mut self, id: &str, version: Option<&str>) {
        self.held.retain(|h| h.0 != id);
        self.held.extend(version.map(|v| (id.into(), v.into())));
        self.write();
    }

    pub fn write(&self) {
        guard::keep(&self.folders);
        let Ok(k) = Key::hkcu().make(PREFS_KEY) else { return };
        let restore_point = RESTORE_MODES.iter().find(|n| n.0 == self.restore_point).map(|n| n.1).unwrap_or("ask");
        let size = SIZES[self.size].0;
        legacy::store_preferences(
            &k,
            &[
                ("Language", lang::LANGS[lang::selected()].0),
                ("Theme", theme::current().id),
                ("Size", size),
                ("RestorePoint", restore_point),
                ("LastRestorePoint", &self.last_point),
                ("Animations", self.animations.map_or("", |on| if on { "on" } else { "off" })),
                ("Updates", if self.updates { "on" } else { "off" }),
                ("RemoveFor", if self.only_me { "me" } else { "all" }),
                ("Before", &self.before),
            ],
        );
        let joined = |l: &[(String, String)]| l.iter().map(|(a, b)| format!("{a}\t{b}")).collect::<Vec<_>>();
        let (protected, held) = (joined(&self.protected), joined(&self.held));
        let lists = [
            (CLEARED, &self.cleared),
            (PROTECTED, &protected),
            (FOLDERS, &self.folders),
            (HELD, &held),
            (GAMES, &self.games),
        ];
        for (name, l) in lists {
            let _ = if l.is_empty() { k.delete_value(name) } else { k.write(name, &RegValue::multi(l)) };
        }
    }
}
