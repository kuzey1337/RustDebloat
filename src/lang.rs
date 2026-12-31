use crate::common::fold;
use crate::reg::Key;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use windows::Win32::Storage::Compression::*;

pub const LANGS: [(&str, &str, &str); 32] = [
    ("en", "English", "en-US"),
    ("tr", "Türkçe", "tr-TR"),
    ("de", "Deutsch", "de-DE"),
    ("es", "Español", "es-ES"),
    ("fr", "Français", "fr-FR"),
    ("it", "Italiano", "it-IT"),
    ("pt-br", "Português (Brasil)", "pt-BR"),
    ("pt-pt", "Português (Portugal)", "pt-PT"),
    ("ca", "Català", "ca-ES"),
    ("nl", "Nederlands", "nl-NL"),
    ("pl", "Polski", "pl-PL"),
    ("cs", "Čeština", "cs-CZ"),
    ("sk", "Slovenčina", "sk-SK"),
    ("hu", "Magyar", "hu-HU"),
    ("ro", "Română", "ro-RO"),
    ("hr", "Hrvatski", "hr-HR"),
    ("sv", "Svenska", "sv-SE"),
    ("nb", "Norsk", "nb-NO"),
    ("da", "Dansk", "da-DK"),
    ("fi", "Suomi", "fi-FI"),
    ("id", "Bahasa Indonesia", "id-ID"),
    ("vi", "Tiếng Việt", "vi-VN"),
    ("az", "Azərbaycanca", "az-Latn-AZ"),
    ("el", "Ελληνικά", "el-GR"),
    ("bg", "Български", "bg-BG"),
    ("ru", "Русский", "ru-RU"),
    ("uk", "Українська", "uk-UA"),
    ("sr", "Српски", "sr-Cyrl-RS"),
    ("zh-cn", "简体中文", "zh-CN"),
    ("zh-tw", "繁體中文", "zh-TW"),
    ("ja", "日本語", "ja-JP"),
    ("ko", "한국어", "ko-KR"),
];

mod packed {
    include!(concat!(env!("OUT_DIR"), "/texts.rs"));
}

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

pub fn listed() -> Vec<usize> {
    let mut l: Vec<usize> = (0..LANGS.len()).collect();
    l.sort_by_cached_key(|n| Some(fold(LANGS[*n].1)).filter(|m| m.is_ascii()).ok_or(*n));
    l
}

pub fn closest(locale: &str) -> usize {
    let name = locale.to_lowercase();
    let main = match name.split('-').next().unwrap_or_default() {
        "zh" if ["hant", "tw", "hk", "mo"].iter().any(|r| name.contains(r)) => "zh-tw",
        "zh" => "zh-cn",
        "pt" if name == "pt-br" => "pt-br",
        "pt" => "pt-pt",
        "no" | "nn" => "nb",
        m => m,
    };
    locate(main).unwrap_or(0)
}

pub fn system_lang() -> usize {
    let region = Key::hkcu().look("Control Panel\\International\\Geo").and_then(|k| k.s("Name")).unwrap_or_default();
    if region == "TR" {
        return 1;
    }
    let mut name = [0; 85];
    let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, Some(&mut name), 0) };
    closest(&String::from_utf16_lossy(&name[..(n - 1).max(0) as usize]))
}

fn unpack(size: usize, data: &[u8]) -> Option<&'static str> {
    let mut out = vec![0u8; size];
    unsafe {
        let mut h = DECOMPRESSOR_HANDLE::default();
        CreateDecompressor(COMPRESS_ALGORITHM_LZMS, None, &mut h).ok()?;
        let (input, room) = (Some(data.as_ptr().cast()), Some(out.as_mut_ptr().cast()));
        let done = Decompress(h, input, data.len(), room, size, None);
        let _ = CloseDecompressor(h);
        done.ok()?;
    }
    String::from_utf8(out).ok().map(|s| &*s.leak())
}

type Table = HashMap<&'static str, &'static str>;
pub fn table() -> &'static Table {
    static KEYS: OnceLock<&'static str> = OnceLock::new();
    static T: [OnceLock<Table>; LANGS.len()] = [const { OnceLock::new() }; LANGS.len()];
    let n = selected();
    T[n].get_or_init(|| {
        let Some((_, size, data)) = packed::TEXTS.iter().find(|x| x.0 == LANGS[n].0) else { return Table::new() };
        let keys = KEYS.get_or_init(|| unpack(packed::KEYS.0, packed::KEYS.1).unwrap_or_default());
        keys.split('\n').zip(unpack(*size, data).unwrap_or_default().split('\n')).filter(|x| !x.1.is_empty()).collect()
    })
}
fn lookup(key: &str) -> Option<&'static str> {
    if selected() == 0 {
        return None;
    }
    let translated = table().get(key).copied();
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

pub fn form(n: u64) -> usize {
    let (ten, hundred) = (n % 10, n % 100);
    let few = (2..=4).contains(&ten) && !(12..=14).contains(&hundred);
    match LANGS[selected()].0 {
        "ru" | "uk" | "sr" | "hr" if ten == 1 && hundred != 11 => 0,
        "ru" | "uk" | "sr" | "hr" => 2 - few as usize,
        "pl" | "cs" | "sk" | "ro" if n == 1 => 0,
        "pl" => 2 - few as usize,
        "cs" | "sk" => 2 - (2..=4).contains(&n) as usize,
        "ro" => 2 - (n == 0 || (1..=19).contains(&hundred)) as usize,
        "pt-br" => (n > 1) as usize,
        _ => (n != 1) as usize,
    }
}

pub fn fill(m: &'static str, values: &[String]) -> String {
    let forms: Vec<&str> = translate(m).split('|').collect();
    let number = values.first().and_then(|x| x.parse().ok());
    let pattern = forms[number.map_or(forms.len() - 1, form).min(forms.len() - 1)];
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
    if matches!(LANGS[selected()].0, "en" | "zh-cn" | "zh-tw" | "ja" | "ko") { s } else { s.replace('.', ",") }
}

pub fn date(z: &str) -> String {
    let p: Vec<&str> = z.splitn(3, ['-', ' ']).collect();
    match (p.as_slice(), z.get(8..10), z.get(10..)) {
        ([y, a, _], Some(g), Some(s)) if y.len() == 4 && a.len() == 2 => match LANGS[selected()].0 {
            "en" | "sv" | "ko" => z.into(),
            "zh-cn" | "zh-tw" | "ja" => format!("{y}/{a}/{g}{s}"),
            "hu" => format!("{y}.{a}.{g}.{s}"),
            "nl" | "da" => format!("{g}-{a}-{y}{s}"),
            "es" | "fr" | "it" | "pt-br" | "pt-pt" | "ca" | "id" | "vi" | "el" => format!("{g}/{a}/{y}{s}"),
            _ => format!("{g}.{a}.{y}{s}"),
        },
        _ => z.into(),
    }
}

pub fn local() -> windows::core::HSTRING {
    LANGS[selected()].2.into()
}
