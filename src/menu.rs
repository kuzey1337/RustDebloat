use crate::c;
use crate::common::*;
use crate::reg::{Key, RegValue, SZ};
use std::path::Path;
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

#[cfg(not(feature = "selftest"))]
const CLASSES: &str = "Software\\Classes";
#[cfg(feature = "selftest")]
const CLASSES: &str = "Software\\RustDebloatTestPrefs\\Classes";
const MARK: &str = "RustDebloat.";
pub const LONGEST: usize = 60;

pub struct Place {
    pub name: &'static str,
    keys: &'static [(&'static str, &'static str)],
}

pub const PLACES: [Place; 3] = [
    Place { name: "On files", keys: &[("*", " \"%1\"")] },
    Place { name: "On folders", keys: &[("Directory", " \"%1\""), ("Directory\\Background", " \"%V\"")] },
    Place { name: "On the desktop", keys: &[("DesktopBackground", "")] },
];

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub slug: String,
    pub name: String,
    pub exe: String,
    pub places: Vec<usize>,
}

fn shell(key: &str) -> String {
    format!("{CLASSES}\\{key}\\shell")
}

pub fn runnable(exe: &str) -> bool {
    let kind = Path::new(exe).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    ["exe", "bat", "cmd"].contains(&kind.as_str()) && !exe.contains(['"', '%']) && Path::new(exe).is_absolute()
}

pub fn list() -> Vec<Entry> {
    let mut l: Vec<Entry> = vec![];
    for (n, place) in PLACES.iter().enumerate() {
        let Some(k) = Key::hkcu().look(&shell(place.keys[0].0)) else { continue };
        for key in k.subkeys() {
            let Some(slug) = key.strip_prefix(MARK) else { continue };
            if let Some(e) = l.iter_mut().find(|e| e.slug == slug) {
                e.places.push(n);
                continue;
            }
            let Some(own) = k.look(&key) else { continue };
            let command = own.look("command").and_then(|c| c.s("")).unwrap_or_default();
            let exe = command.trim_start_matches('"').split('"').next().unwrap_or_default().to_string();
            let name = own.s("MUIVerb").unwrap_or_default().replace("&&", "&");
            l.push(Entry { slug: slug.into(), name, exe, places: vec![n] });
        }
    }
    l.sort_by(|a, b| sort_by_name(&a.name, &b.name));
    l
}

pub fn clean_name(s: &str) -> String {
    s.chars().filter(|h| !h.is_control()).take(LONGEST).collect::<String>().trim().to_string()
}

pub fn add(name: &str, exe: &str, places: &[usize]) -> Res<()> {
    let name = clean_name(name);
    if name.is_empty() || !runnable(exe) || places.is_empty() {
        return Err(c!("Pick a program, a name and a place for it.").into());
    }
    let taken = list();
    let slug = (1..).map(|n| n.to_string()).find(|s| !taken.iter().any(|e| e.slug == *s)).unwrap_or_default();
    for (key, given) in places.iter().filter_map(|n| PLACES.get(*n)).flat_map(|p| p.keys) {
        let own = Key::hkcu().make(&format!("{}\\{MARK}{slug}", shell(key)))?;
        own.write("MUIVerb", &RegValue::string(SZ, &name.replace('&', "&&")))?;
        own.write("Icon", &RegValue::string(SZ, &format!("\"{exe}\"")))?;
        own.make("command")?.write("", &RegValue::string(SZ, &format!("\"{exe}\"{given}")))?;
    }
    tell_explorer();
    Ok(())
}

pub fn remove(slug: &str) -> Res<()> {
    if slug.is_empty() || !slug.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(());
    }
    for (key, _) in PLACES.iter().flat_map(|p| p.keys) {
        Key::hkcu().delete_branch(&format!("{}\\{MARK}{slug}", shell(key)))?;
    }
    tell_explorer();
    Ok(())
}

fn tell_explorer() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) }
}

#[cfg(feature = "selftest")]
pub fn static_texts() -> Vec<&'static str> {
    PLACES.iter().map(|p| p.name).collect()
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    Key::hkcu().delete_tree(CLASSES);
    let exe = "C:\\Tools\\My Editor\\edit.exe";
    let added = add("  Open in R&D Editor ", exe, &[0, 1]).and_then(|_| add("Calculator", "C:\\calc.exe", &[2]));
    let l = list();
    r.check(added.is_ok() && l.len() == 2, format!("two items are added {added:?} {l:?}"));
    let whole = l.iter().any(|e| e.name == "Open in R&D Editor" && e.exe == exe && e.places == [0, 1]);
    r.check(whole, "they are listed with their name, program and places");
    let read = |path: &str| Key::hkcu().look(&format!("{CLASSES}\\{path}")).and_then(|k| k.s("")).unwrap_or_default();
    r.check(
        read("*\\shell\\RustDebloat.1\\command") == format!("\"{exe}\" \"%1\"")
            && read("Directory\\Background\\shell\\RustDebloat.1\\command") == format!("\"{exe}\" \"%V\"")
            && read("DesktopBackground\\shell\\RustDebloat.2\\command") == "\"C:\\calc.exe\"",
        "the file or folder is handed to the program",
    );
    for (name, exe, places) in [
        ("", "C:\\a.exe", &[0][..]),
        ("x", "C:\\a.txt", &[0]),
        ("x", "a.exe", &[0]),
        ("x", "C:\\a\" & calc.exe", &[0]),
        ("x", "C:\\a.exe", &[]),
    ] {
        r.check(add(name, exe, places).is_err(), format!("{name:?} {exe:?} {places:?} is refused"));
    }
    let other = Key::hkcu().make(&format!("{CLASSES}\\*\\shell\\Other")).is_ok();
    let removed = remove("1").and_then(|_| remove("..\\Other"));
    let left = Key::hkcu().look(&format!("{CLASSES}\\*\\shell\\Other")).is_some();
    r.check(removed.is_ok() && list().len() == 1 && other && left, "only our own item is removed");
    Key::hkcu().delete_tree(CLASSES);
}
