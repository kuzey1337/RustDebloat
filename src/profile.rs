use crate::c;
use crate::common::*;
use crate::engine::{list, text_of};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const EXTENSION: &str = "rustdebloat";
const LARGEST: u64 = 1 << 20;
pub const LONGEST: usize = 40;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Wanted {
    pub on: BTreeSet<String>,
    pub off: BTreeSet<String>,
}

#[derive(Clone, Default, Debug)]
pub struct Own {
    pub name: String,
    pub when: String,
    pub wanted: Wanted,
    pub path: PathBuf,
}

impl Wanted {
    pub fn is_empty(&self) -> bool {
        self.on.is_empty() && self.off.is_empty()
    }
    pub fn names(&self, id: &str) -> bool {
        self.on.contains(id) || self.off.contains(id)
    }
    pub fn text(&self) -> String {
        let v = json!({ "rustdebloat": 1, "saved": timestamp(), "selection": self.on, "off": self.off });
        serde_json::to_string_pretty(&v).unwrap_or_default()
    }
    #[cfg(feature = "selftest")]
    pub fn parse(text: &str) -> Res<Wanted> {
        Ok(Wanted::with_date(text)?.0)
    }
    fn with_date(text: &str) -> Res<(Wanted, String)> {
        let foreign = || c!("This isn't a RustDebloat file.").to_string();
        let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| foreign())?;
        if !v["rustdebloat"].is_number() || !v["selection"].is_array() {
            return Err(foreign());
        }
        let ids = |name: &str| list(&v, name).iter().filter_map(|x| x.as_str().map(String::from)).collect();
        Ok((Wanted { on: ids("selection"), off: ids("off") }, text_of(&v, "saved")))
    }
    pub fn read(path: &Path) -> Res<Wanted> {
        Ok(load(path)?.0)
    }
}

fn load(path: &Path) -> Res<(Wanted, String)> {
    if std::fs::metadata(path).map_err(io_error)?.len() > LARGEST {
        return Err(c!("This isn't a RustDebloat file.").into());
    }
    Wanted::with_date(&String::from_utf8_lossy(&std::fs::read(path).map_err(io_error)?))
}

pub fn is_file(y: &Path) -> bool {
    y.extension().is_some_and(|e| equal(&e.to_string_lossy(), EXTENSION))
}

pub fn folder_path() -> PathBuf {
    #[cfg(feature = "selftest")]
    let home = std::env::var_os("RUSTDEBLOAT_TEST_JOURNAL")
        .map_or(std::env::temp_dir().join("rustdebloat-test"), PathBuf::from);
    #[cfg(not(feature = "selftest"))]
    let home = folder(&windows::Win32::UI::Shell::FOLDERID_LocalAppData).join("RustDebloat");
    home.join("presets")
}

pub fn clean_name(s: &str) -> String {
    let s: String = s.chars().filter(|h| !h.is_control() && !"<>:\"/\\|?*".contains(*h)).take(LONGEST).collect();
    let s = s.trim().trim_end_matches(['.', ' ']);
    let stem = s.split('.').next().unwrap_or_default().trim().to_uppercase();
    let numbered = |l: &str| stem.strip_prefix(l).is_some_and(|n| n.chars().count() == 1 && n != "0");
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT") {
        format!("{stem}_")
    } else {
        s.into()
    }
}

pub fn place(name: &str) -> PathBuf {
    folder_path().join(format!("{name}.{EXTENSION}"))
}

pub fn save(name: &str, wanted: &Wanted) -> Res<()> {
    std::fs::create_dir_all(folder_path()).map_err(io_error)?;
    std::fs::write(place(name), wanted.text()).map_err(io_error)
}

pub fn own() -> Vec<Own> {
    let mut l: Vec<Own> = std::fs::read_dir(folder_path())
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|y| is_file(y))
        .filter_map(|path| {
            let name = path.file_stem()?.to_string_lossy().into_owned();
            let (wanted, when) = load(&path).ok()?;
            Some(Own { name, when, wanted, path })
        })
        .collect();
    l.sort_by(|a, b| sort_by_name(&a.name, &b.name));
    l
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, folder: &Path) {
    let set = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
    let wanted = Wanted { on: set(&["ads", "store:7zip.7zip"]), off: set(&["wsl"]) };
    r.check(Wanted::parse(&wanted.text()).as_ref() == Ok(&wanted), "a file comes back as it was saved");
    let old = Wanted::parse("\u{feff}{\"rustdebloat\":1,\"selection\":[\"ads\",3,null]}");
    r.check(old == Ok(Wanted { on: set(&["ads"]), off: set(&[]) }), format!("files of older versions open: {old:?}"));
    for foreign in ["", "[]", "{}", "MZ", "{\"rustdebloat\":1}", "{\"selection\":[\"ads\"]}"] {
        r.check(Wanted::parse(foreign).is_err(), format!("{foreign:?} is refused"));
    }
    let large = folder.join("large.rustdebloat");
    std::fs::write(&large, vec![b' '; LARGEST as usize + 1]).unwrap();
    r.check(Wanted::read(&large).is_err(), "a huge file isn't read");
    for (given, name) in [
        ("  Gaming PC. ", "Gaming PC"),
        ("C:\\Windows\\a/b*?", "CWindowsab"),
        ("con", "CON_"),
        ("LPT1.x", "LPT1_"),
        ("\u{7}<>|\"", ""),
        ("..", ""),
        ("\u{c7}al\u{131}\u{15f}ma", "\u{c7}al\u{131}\u{15f}ma"),
    ] {
        r.check(clean_name(given) == name, format!("{given:?} is saved as {:?}", clean_name(given)));
    }
    r.check(clean_name(&"\u{11f}".repeat(90)).chars().count() == LONGEST, "a long name is cut");
    let names = |l: &[Own]| l.iter().map(|o| o.name.clone()).collect::<Vec<_>>();
    let done = save("Work", &wanted).and_then(|_| save("Gaming PC", &Wanted::default()));
    std::fs::write(folder_path().join("broken.rustdebloat"), "x").unwrap();
    std::fs::write(folder_path().join("notes.txt"), "x").unwrap();
    let l = own();
    r.check(done.is_ok() && names(&l) == ["Gaming PC", "Work"], format!("own presets are listed: {:?}", names(&l)));
    let whole = l.last().is_some_and(|o| o.wanted == wanted && o.when.len() == timestamp().len());
    r.check(whole, "with what they hold and when they were saved");
    let _ = std::fs::remove_dir_all(folder_path());
}
