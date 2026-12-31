use crate::c;
use crate::common::*;
use crate::engine::{list, text_of};
use crate::install::{self, StoreApp, same_name};
use crate::installed::Installed;
use serde_json::{Value, json};
use std::path::Path;

const LARGEST: u64 = 4 << 20;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Listed {
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub id: String,
}

fn joined(known: Vec<Listed>, installed: &[Installed]) -> Vec<Listed> {
    let mut l = known;
    for p in installed.iter().filter(|p| !p.hidden && !p.system && !p.name.is_empty()) {
        match l.iter_mut().find(|x| same_name(&x.name, &p.name)) {
            Some(x) => x.publisher = p.publisher.clone(),
            None => l.push(Listed {
                name: p.name.clone(),
                version: p.version.clone(),
                publisher: p.publisher.clone(),
                id: String::new(),
            }),
        }
    }
    l.sort_by(|a, b| sort_by_name(&a.name, &b.name));
    l
}

pub fn gather(installed: &[Installed]) -> Vec<Listed> {
    joined(install::known().unwrap_or_default(), installed)
}

pub fn text(l: &[Listed]) -> String {
    let one = |x: &Listed| json!({ "name": x.name, "version": x.version, "publisher": x.publisher, "winget": x.id });
    let v =
        json!({ "rustdebloat_programs": 1, "saved": timestamp(), "programs": l.iter().map(one).collect::<Vec<_>>() });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

pub fn read(path: &Path) -> Res<Vec<Listed>> {
    let foreign = || c!("This isn't a program list of RustDebloat.").to_string();
    if std::fs::metadata(path).map_err(io_error)?.len() > LARGEST {
        return Err(foreign());
    }
    parse(&std::fs::read(path).map_err(io_error)?).ok_or_else(foreign)
}

fn parse(bytes: &[u8]) -> Option<Vec<Listed>> {
    let v: Value = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).ok()?;
    if !v["rustdebloat_programs"].is_number() {
        return None;
    }
    let short = |x: &Value, name: &str| -> String {
        text_of(x, name).chars().filter(|c| !c.is_control()).take(120).collect::<String>().trim().into()
    };
    let one = |x: &Value| Listed {
        name: short(x, "name"),
        version: short(x, "version"),
        publisher: short(x, "publisher"),
        id: Some(short(x, "winget")).filter(|id| install::is_id(id)).unwrap_or_default(),
    };
    Some(list(&v, "programs").iter().map(one).filter(|x| !x.name.is_empty()).collect())
}

pub fn missing(l: &[Listed], here: &[Listed]) -> Vec<Listed> {
    let has = |x: &Listed| here.iter().any(|h| !x.id.is_empty() && equal(&h.id, &x.id) || same_name(&h.name, &x.name));
    l.iter().filter(|x| !has(x)).cloned().collect()
}

pub fn as_app(x: &Listed) -> StoreApp {
    StoreApp {
        id: x.id.clone(),
        tag: "tools".into(),
        name: x.name.clone(),
        desc: x.publisher.clone(),
        ..Default::default()
    }
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let one = |name: &str, id: &str| Listed {
        name: name.into(),
        version: "1.0".into(),
        publisher: String::new(),
        id: id.into(),
    };
    let program = |name: &str| Installed {
        name: name.into(),
        version: "2.0".into(),
        publisher: "Maker".into(),
        ..Default::default()
    };
    let known = vec![one("7-Zip 24.08 (x64)", "7zip.7zip"), one("Notepad++", "Notepad++.Notepad++")];
    let hidden = Installed { hidden: true, ..program("Driver part") };
    let l = joined(known, &[program("7-Zip"), program("Own Tool"), hidden]);
    let names: Vec<_> = l.iter().map(|x| (x.name.as_str(), x.id.as_str(), x.publisher.as_str())).collect();
    r.check(
        names
            == [
                ("7-Zip 24.08 (x64)", "7zip.7zip", "Maker"),
                ("Notepad++", "Notepad++.Notepad++", ""),
                ("Own Tool", "", "Maker"),
            ],
        format!("WinGet's names and the installed programs become one list {names:?}"),
    );
    r.check(parse(text(&l).as_bytes()).as_ref() == Some(&l), "it comes back as it was saved");
    r.check(parse(b"{\"rustdebloat\":1}").is_none() && parse(b"MZ").is_none(), "another file is refused");
    let strange = parse(
        b"{\"rustdebloat_programs\":1,\"programs\":[{\"name\":\"X\",\"winget\":\"a.b & calc\"},{\"name\":\"\"},7]}",
    );
    r.check(
        strange == Some(vec![Listed { name: "X".into(), ..Default::default() }]),
        format!("a strange id is dropped {strange:?}"),
    );
    let left = missing(&l, &[one("7-Zip", ""), one("Something", "Notepad++.Notepad++")]);
    r.check(left.len() == 1 && left[0].name == "Own Tool", "only what isn't here yet is offered");
}
