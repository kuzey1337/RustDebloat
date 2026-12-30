use crate::reg::Key;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

pub const LANGS: [(&str, &str, &str); 5] = [
    ("en", "English", "en-US"),
    ("tr", "Türkçe", "tr-TR"),
    ("de", "Deutsch", "de-DE"),
    ("es", "Español", "es-ES"),
    ("fr", "Français", "fr-FR"),
];

static SELECTED: AtomicUsize = AtomicUsize::new(0);

pub fn selected() -> usize {
    SELECTED.load(Ordering::Relaxed)
}
pub fn select(n: usize) {
    SELECTED.store(n.min(LANGS.len() - 1), Ordering::Relaxed);
}
pub fn locate(short: &str) -> Option<usize> {
    LANGS.iter().position(|d| d.0 == short)
}

pub fn system_lang() -> usize {
    let region = Key::hkcu().look("Control Panel\\International\\Geo").and_then(|k| k.s("Name")).unwrap_or_default();
    match unsafe { GetUserDefaultUILanguage() } & 0x3FF {
        _ if region == "TR" => 1,
        0x1F => 1,
        0x07 => 2,
        0x0A => 3,
        0x0C => 4,
        _ => 0,
    }
}

type Table = HashMap<&'static str, [&'static str; 4]>;
pub fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = Table::new();
        for s in include_str!("../assets/lang.tsv").lines() {
            let columns: Vec<&str> = s.split('\t').collect();
            if let [key, tr, de, es, fr] = columns[..] {
                t.insert(key, [tr, de, es, fr]);
            }
        }
        t
    })
}
fn lookup(key: &str) -> Option<&'static str> {
    let column = selected().checked_sub(1)?;
    let translated = table().get(key).map(|row| row[column]).filter(|s| !s.is_empty());
    #[cfg(feature = "selftest")]
    if translated.is_none() {
        MISSING.lock().unwrap().insert(key.into());
    }
    translated
}

#[cfg(feature = "selftest")]
pub static MISSING: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

pub fn translate(m: &'static str) -> &'static str {
    lookup(m).unwrap_or(m)
}

pub fn text(m: &str) -> String {
    lookup(m).map(String::from).unwrap_or(m.into())
}

pub fn setting(id: &str, field: &str, original: &str) -> String {
    if original.is_empty() || selected() == 0 {
        return original.into();
    }
    lookup(&format!("@{id}.{field}")).map(String::from).unwrap_or(original.into())
}

pub fn fill(m: &'static str, values: &[String]) -> String {
    let mut pattern = translate(m);
    if let Some((one, many)) = pattern.split_once('|') {
        pattern = if values.first().is_some_and(|x| x == "1") { one } else { many };
    }
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut rest = pattern;
    while let Some((before, after)) = rest.split_once('{') {
        out += before;
        let n = after.as_bytes().first().map(|b| b.wrapping_sub(b'0') as usize).unwrap_or(99);
        out += values.get(n).map(String::as_str).unwrap_or("");
        rest = after.get(2..).unwrap_or("");
    }
    out + rest
}

#[macro_export]
macro_rules! c {
    ($m:literal) => {
        $crate::lang::translate($m)
    };
}
#[macro_export]
macro_rules! cf {
    ($m:literal, $($a:expr),+ $(,)?) => { $crate::lang::fill($m, &[$($a.to_string()),+]) };
}

pub fn decimal(s: String) -> String {
    if selected() == 0 { s } else { s.replace('.', ",") }
}

pub fn date(z: &str) -> String {
    let p: Vec<&str> = z.splitn(3, ['-', ' ']).collect();
    match (p.as_slice(), z.get(8..10), z.get(10..)) {
        ([y, a, _], Some(g), Some(s)) if y.len() == 4 && a.len() == 2 => match selected() {
            0 => z.into(),
            3 | 4 => format!("{g}/{a}/{y}{s}"),
            _ => format!("{g}.{a}.{y}{s}"),
        },
        _ => z.into(),
    }
}

pub fn local() -> windows::core::HSTRING {
    LANGS[selected()].2.into()
}
