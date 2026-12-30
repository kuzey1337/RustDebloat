use crate::reg::{Key, RegValue};
use crate::{lang, legacy, theme};

#[cfg(not(feature = "selftest"))]
const PREFS_KEY: &str = "Software\\RustDebloat";
#[cfg(feature = "selftest")]
const PREFS_KEY: &str = "Software\\RustDebloatTestPrefs";
const CLEARED: &str = "ClearedHistory";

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
            cleared: k
                .as_ref()
                .and_then(|k| k.value(CLEARED).ok().flatten())
                .map(|v| v.rows().iter().map(|s| s.to_string()).collect())
                .unwrap_or_default(),
        }
    }
    pub fn write(&self) {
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
            ],
        );
        let _ = if self.cleared.is_empty() {
            k.delete_value(CLEARED)
        } else {
            k.write(CLEARED, &RegValue::multi(&self.cleared))
        };
    }
}
