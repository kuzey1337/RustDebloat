use crate::common::*;
use crate::install::StoreApp;
use crate::reg::*;
use crate::{admin, c, cf, command, display, dns, features, hosts, net, nvidia, power};
use serde_json::{Value, json};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    WriteText,
    Delete,
    Approval,
    Service,
    Task,
    Special,
    Power,
    Nvidia,
    Feature,
    Dns,
    Network,
    Hosts,
    Game,
    Display,
}
impl Kind {
    fn in_registry(self) -> bool {
        matches!(self, Kind::WriteText | Kind::Delete | Kind::Approval)
    }
}

const RESERVED: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\ReserveManager";
const OWN: &str = "SOFTWARE\\RustDebloat";
const LEGACY_MENU: &str = "LegacyBootMenu";

#[derive(Clone, Debug)]
pub struct Op {
    pub raw: String,
    pub kind: Kind,
    pub root: String,
    pub path: String,
    pub name: String,
    pub value: RegValue,
}

impl Op {
    pub fn target(&self) -> String {
        if self.root.is_empty() {
            format!("{:?}|{}|{}", self.kind, self.path, self.name).to_lowercase()
        } else {
            format!("{}\\{}|{}", self.root, self.path, self.name).to_lowercase()
        }
    }

    pub fn parse(raw: &str) -> Res<Op> {
        let p: Vec<&str> = raw.split('|').collect();
        let broken = || format!("Bad operation: {raw}");
        let take = |i: usize| p.get(i).copied().ok_or_else(broken);
        let mut i = Op {
            raw: raw.into(),
            kind: Kind::WriteText,
            root: String::new(),
            path: String::new(),
            name: String::new(),
            value: RegValue::dword(0),
        };
        match p[0] {
            "service" => {
                i.kind = Kind::Service;
                i.name = take(1)?.into();
                i.value = RegValue::dword(take(2)?.parse().map_err(|_| broken())?);
                return Ok(i);
            }
            "task" => {
                i.kind = Kind::Task;
                i.name = take(1)?.replace('/', "\\");
                return Ok(i);
            }
            "special" => {
                i.kind = Kind::Special;
                i.name = take(1)?.into();
                return Ok(i);
            }
            "power" => {
                i.kind = Kind::Power;
                i.name = take(1)?.into();
                match p[1] {
                    "plan" => i.value = RegValue::string(SZ, take(2)?),
                    "value" => {
                        i.path = take(2)?.into();
                        i.value = RegValue::dword(take(3)?.parse().map_err(|_| broken())?);
                    }
                    _ => return Err(broken()),
                }
                return Ok(i);
            }
            "nvidia" => {
                i.kind = Kind::Nvidia;
                i.name = take(1)?.into();
                i.value = match take(2)? {
                    "-" => RegValue::string(SZ, ""),
                    n => RegValue::dword(nvidia::parse(&i.name, n)?.1),
                };
                i.id()?;
                return Ok(i);
            }
            "feature" => {
                i.kind = Kind::Feature;
                i.name = take(1)?.into();
                i.value = RegValue::dword(match take(2)? {
                    "on" => 1,
                    "off" => 0,
                    _ => return Err(broken()),
                });
                return Ok(i);
            }
            "dns" => {
                i.kind = Kind::Dns;
                i.value = RegValue::string(SZ, take(1)?);
                return Ok(i);
            }
            "network" => {
                i.kind = Kind::Network;
                i.value = net::value(take(1)?)?;
                return Ok(i);
            }
            "hosts" => {
                i.kind = Kind::Hosts;
                i.value = RegValue { reg_type: BINARY, bytes: hex_decode(take(1)?)? };
                return Ok(i);
            }
            "game" => {
                i.kind = Kind::Game;
                (i.path, i.name) = (take(1)?.into(), take(3)?.into());
                i.root = format!("game:{}", take(2)?);
                i.value = RegValue::dword(nvidia::parse(&i.name, take(4)?)?.1);
                if i.path.is_empty() {
                    return Err(broken());
                }
                return Ok(i);
            }
            "display" => {
                i.kind = Kind::Display;
                (i.path, i.name) = (take(1)?.into(), take(2)?.into());
                let n = match take(3)? {
                    "-" => display::normal(&i.path, &i.name),
                    n => n.parse().map_err(|_| broken())?,
                };
                i.value = RegValue::dword(n);
                if !display::known(&i.path, &i.name) {
                    return Err(broken());
                }
                return Ok(i);
            }
            _ => {}
        }
        let path = p[0]
            .replace("%ADV%", "%CV%/Explorer/Advanced")
            .replace("%CV%", "Software/Microsoft/Windows/CurrentVersion")
            .replace("%POL%", "Software/Policies/Microsoft")
            .replace('/', "\\");
        let (root, sub) = path.split_once('\\').ok_or_else(broken)?;
        if !["HKLM", "HKCU", "HKU"].contains(&root) || sub.is_empty() {
            return Err(format!("Unknown root key: {raw}"));
        }
        i.root = root.into();
        i.path = sub.into();
        i.name = take(1)?.into();
        if take(2)? == "-" {
            i.kind = Kind::Delete;
            return Ok(i);
        }
        let d = take(3)?;
        i.value = match p[2] {
            "d" if d == "$RAM" => RegValue::dword((info::total_ram() / 1024).min(u32::MAX as u64) as u32),
            "d" => RegValue::dword(d.parse().map_err(|_| broken())?),
            "s" => RegValue::string(SZ, d),
            "x" => RegValue::string(EXPAND_SZ, d),
            "b" => RegValue { reg_type: BINARY, bytes: hex_decode(d)? },
            "a" => {
                i.kind = Kind::Approval;
                let mut b = vec![0u8; 11];
                b[0] = if d == "0" { 3 } else { 2 };
                RegValue { reg_type: BINARY, bytes: b }
            }
            _ => return Err(format!("Unknown value type: {raw}")),
        };
        Ok(i)
    }
}

#[derive(Clone, Default)]
pub struct Setting {
    pub id: String,
    pub category: String,
    pub name: String,
    pub desc: String,
    pub breaks: String,
    pub benefit: String,
    pub gain: String,
    pub presets: String,
    pub effect: String,
    pub group: String,
    pub option: String,
    pub requires: String,
    pub risk: u8,
    pub min: u32,
    pub max: u32,
    pub ops: Vec<Op>,
    pub back: Vec<Previous>,
}

fn blank_keys(i: &Op) -> Vec<String> {
    let parts: Vec<&str> = i.path.split('\\').collect();
    let class = parts.len() > 2 && equal(parts[0], "Software") && equal(parts[1], "Classes");
    let least = match parts.get(2) {
        Some(p) if class && equal(p, "CLSID") => 4,
        Some(p) if class && !equal(p, "Local Settings") => 3,
        _ if i.path.contains("\\Overrides\\8\\") => parts.len(),
        _ => return vec![],
    };
    (least..=parts.len()).rev().map(|n| parts[..n].join("\\")).collect()
}

fn way_back(ops: &[Op], given: &Value) -> Res<Vec<Previous>> {
    if given.is_string() {
        return Ok(vec![]);
    }
    let given = given.as_array();
    if given.is_some_and(|l| l.len() != ops.len()) {
        return Err(format!("{}: default needs one entry per operation", ops[0].raw));
    }
    let mut back = vec![];
    for (n, i) in ops.iter().enumerate() {
        let value = match (given.and_then(|l| l.get(n)).and_then(Value::as_str), i.kind) {
            (Some(v), _) => Some(Op::parse(&format!("HKCU/x|x|{v}"))?.value),
            (None, Kind::Task) => Some(RegValue::dword(0)),
            (None, Kind::Special) => Some(RegValue::dword(1)),
            (None, Kind::Approval) => {
                let mut bytes = vec![0; 12];
                bytes[0] = 2;
                Some(RegValue { reg_type: BINARY, bytes })
            }
            (None, k) if k.in_registry() => None,
            _ => return Ok(vec![]),
        };
        let fresh = if value.is_none() { blank_keys(i) } else { vec![] };
        back.push(Previous { raw: i.raw.clone(), value, fresh });
    }
    Ok(back)
}

pub fn turned_on(raw: &str) -> Vec<Previous> {
    let Ok(i) = Op::parse(raw) else { return vec![] };
    let stored = if i.kind == Kind::Approval { json!(null) } else { json!(["d|2"]) };
    way_back(&[i], &stored).unwrap_or_default()
}

#[derive(Clone)]
pub struct AppInfo {
    pub package: String,
    pub name: String,
    pub desc: String,
    pub presets: String,
    pub risk: u8,
}

#[derive(Clone)]
pub struct Category {
    pub id: String,
    pub page: String,
    pub name: String,
    pub icon: char,
    pub desc: String,
}

#[derive(Clone)]
pub struct Feature {
    pub id: String,
    pub category: String,
    pub name: String,
    pub desc: String,
    pub breaks: String,
    pub on: Vec<Op>,
    pub off: Vec<Op>,
}

#[derive(Clone)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub desc: String,
}

#[derive(Clone, Default)]
pub struct Catalog {
    pub categories: Vec<Category>,
    pub choices: Vec<Choice>,
    pub settings: Vec<Setting>,
    pub features: Vec<Feature>,
    pub apps: Vec<AppInfo>,
    pub store: Vec<StoreApp>,
}

pub fn text_of(v: &Value, name: &str) -> String {
    v.get(name).and_then(Value::as_str).unwrap_or("").to_string()
}
pub fn list<'a>(v: &'a Value, name: &str) -> &'a [Value] {
    v.get(name).and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[])
}
pub fn whole(v: &Value, name: &str) -> i64 {
    v.get(name).and_then(Value::as_i64).unwrap_or(0)
}

impl Catalog {
    pub fn load() -> Res<Catalog> {
        Catalog::parse(include_str!("../catalog.json"))
    }

    pub fn parse(json: &str) -> Res<Catalog> {
        let root: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        let mut k = Catalog::default();
        let risk = |x: i64| x.clamp(0, 2) as u8;
        let ops = |x: &Value, name: &str| -> Res<Vec<Op>> {
            list(x, name).iter().map(|h| Op::parse(h.as_str().unwrap_or(""))).collect()
        };
        for x in list(&root, "categories") {
            let icon = u32::from_str_radix(&text_of(x, "icon"), 16).ok().and_then(char::from_u32).unwrap_or('\u{E713}');
            k.categories.push(Category {
                id: text_of(x, "id"),
                page: Some(text_of(x, "page")).filter(|p| !p.is_empty()).unwrap_or("settings".into()),
                name: text_of(x, "name"),
                icon,
                desc: text_of(x, "desc"),
            });
        }
        for x in list(&root, "choices") {
            k.choices.push(Choice { id: text_of(x, "id"), name: text_of(x, "name"), desc: text_of(x, "desc") });
        }
        for x in list(&root, "settings") {
            let own = ops(x, "ops")?;
            k.settings.push(Setting {
                back: way_back(&own, &x["default"])?,
                id: text_of(x, "id"),
                category: text_of(x, "category"),
                name: text_of(x, "name"),
                desc: text_of(x, "desc"),
                breaks: text_of(x, "breaks"),
                benefit: text_of(x, "use"),
                gain: text_of(x, "gain"),
                presets: text_of(x, "presets"),
                effect: text_of(x, "restart"),
                group: text_of(x, "group"),
                option: text_of(x, "option"),
                requires: text_of(x, "requires"),
                risk: risk(whole(x, "risk")),
                min: whole(x, "min") as u32,
                max: whole(x, "max") as u32,
                ops: own,
            });
        }
        for x in list(&root, "features") {
            let feature = text_of(x, "feature");
            let toggle = |state: &str| match feature.as_str() {
                "" => ops(x, state),
                f => Ok(vec![Op::parse(&format!("feature|{f}|{state}"))?]),
            };
            k.features.push(Feature {
                id: Some(text_of(x, "id")).filter(|i| !i.is_empty()).unwrap_or(format!("feature:{feature}")),
                category: text_of(x, "category"),
                name: text_of(x, "name"),
                desc: text_of(x, "desc"),
                breaks: text_of(x, "breaks"),
                on: toggle("on")?,
                off: toggle("off")?,
            });
        }
        for x in list(&root, "store") {
            k.store.push(StoreApp::parse(x)?);
        }
        for x in list(&root, "apps") {
            k.apps.push(AppInfo {
                package: text_of(x, "package"),
                name: text_of(x, "name"),
                desc: text_of(x, "desc"),
                risk: risk(whole(x, "risk")),
                presets: text_of(x, "presets"),
            });
        }
        Ok(k)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum OpState {
    On,
    Partial,
    Applied,
    Absent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Previous {
    pub raw: String,
    pub value: Option<RegValue>,
    pub fresh: Vec<String>,
}

impl Previous {
    pub fn json(&self) -> Value {
        let Some(d) = &self.value else {
            return json!({ "raw": self.raw, "existed": false, "type": 0, "value": null, "created": self.fresh });
        };
        let v = match d.reg_type {
            DWORD if d.n().is_some() => json!(d.n().unwrap() as i32),
            LARGE if d.n64().is_some() => json!(d.n64().unwrap() as i64),
            SZ | EXPAND_SZ => json!(d.s()),
            MULTI_SZ => json!(d.rows()),
            _ => json!(hex(&d.bytes)),
        };
        let mut s = json!({ "raw": self.raw, "existed": true, "type": d.reg_type, "value": v, "created": self.fresh });

        if Self::build(d.reg_type, &s["value"]).as_ref() != Some(d) {
            s["data"] = json!(hex(&d.bytes));
        }
        s
    }

    fn build(reg_type: u32, v: &Value) -> Option<RegValue> {
        Some(match reg_type {
            DWORD if v.is_i64() => RegValue::dword(v.as_i64()? as u32),
            LARGE if v.is_i64() => RegValue::qword(v.as_i64()? as u64),
            SZ | EXPAND_SZ => RegValue::string(reg_type, v.as_str()?),
            MULTI_SZ => {
                RegValue::multi(&v.as_array()?.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect::<Vec<_>>())
            }
            _ => RegValue { reg_type, bytes: hex_decode(v.as_str()?).ok()? },
        })
    }

    pub fn read(s: &Value) -> Res<Previous> {
        let raw = text_of(s, "raw");
        let fresh = list(s, "created").iter().filter_map(|x| x.as_str().map(String::from)).collect();
        if s["existed"].as_bool() != Some(true) {
            return Ok(Previous { raw, value: None, fresh });
        }
        let reg_type = whole(s, "type").max(0) as u32;
        let value = match s["data"].as_str() {
            Some(b) => RegValue { reg_type, bytes: hex_decode(b)? },
            None => Self::build(reg_type, &s["value"])
                .ok_or_else(|| cf!("Couldn't read a value in the undo record: {0}", raw))?,
        };
        Ok(Previous { raw, value: Some(value), fresh })
    }

    fn number(&self) -> Option<i32> {
        self.value.as_ref()?.n().map(|n| n as i32)
    }
}

pub struct Engine {
    sid: Option<String>,
}

impl Engine {
    pub fn new(sid: Option<String>) -> Self {
        Engine { sid }
    }

    fn root(&self, root: &str) -> (Key, String) {
        match (root, &self.sid) {
            ("HKLM", _) => (Key::hklm(), String::new()),
            ("HKU", _) => (Key::hku(), String::new()),
            (_, None) => (Key::hkcu(), String::new()),
            (_, Some(s)) => (Key::hku(), format!("{s}\\")),
        }
    }

    fn service(name: &str) -> Res<Option<Key>> {
        Key::hklm().open(&format!("SYSTEM\\CurrentControlSet\\Services\\{name}"))
    }

    pub fn accept(&self, i: &Op) -> Res<Option<bool>> {
        match i.kind {
            Kind::Service => {
                return Ok(Self::service(&i.name)?.and_then(|k| k.n("Start")).map(|s| Some(s) >= i.value.n()));
            }
            Kind::Task => {
                let h = crate::task::status(&i.name);
                return Ok(if h < 0 { None } else { Some(h == 1) });
            }
            Kind::Special => {
                let (y, d) = match i.name.as_str() {
                    "legacy-menu" => return Ok(Some(legacy_menu())),
                    "modern-menu" => return Ok(Some(!legacy_menu())),
                    "hibernate" => ("SYSTEM\\CurrentControlSet\\Control\\Power", "HibernateEnabled"),
                    _ => (RESERVED, "ShippedWithReserves"),
                };
                return Ok(Key::hklm().open(y)?.and_then(|k| k.n(d)).map(|s| s == 0));
            }
            Kind::Power if i.name == "plan" => return power::is_active(&i.value.s().unwrap_or_default()).map(Some),
            Kind::Power => return Ok(power::value(&i.path)?.map(|n| Some(n) == i.value.n())),
            Kind::Nvidia => {
                return match i.value.n() {
                    Some(wanted) => Ok(nvidia::value(i.id()?)?.map(|n| n == wanted)),
                    None => nvidia::is_standard(i.id()?),
                };
            }
            Kind::Feature => return Ok(features::state(&i.name).map(|on| Some(on as u32) == i.value.n())),
            Kind::Dns => return Ok(dns::is_set(&i.value.s().unwrap_or_default())),
            Kind::Network => return Ok(net::is_set(&i.value.s().unwrap_or_default())),
            Kind::Hosts => return Ok(Some(std::fs::read(hosts::path()).unwrap_or_default() == i.value.bytes)),
            Kind::Game => return nvidia::game_has(&i.path, i.id()?, i.value.n().unwrap_or(0)),
            Kind::Display => return Ok(display::value(&i.path, &i.name)?.map(|n| Some(n) == i.value.n())),
            _ => {}
        }
        let (b, prefix) = self.root(&i.root);
        let v = match b.open(&format!("{prefix}{}", i.path))? {
            Some(k) => k.value(&i.name)?,
            None => None,
        };
        let Some(v) = v else { return Ok(Some(i.kind == Kind::Delete)) };
        Ok(Some(match i.kind {
            Kind::Delete => false,
            Kind::Approval => v.reg_type == BINARY && !v.bytes.is_empty() && v.bytes[0] & 1 == i.value.bytes[0] & 1,
            _ if i.value.reg_type == DWORD => v.n().is_some() && v.n() == i.value.n(),
            _ if i.value.reg_type == BINARY => (v.reg_type == BINARY || v.reg_type == 0) && v.bytes == i.value.bytes,
            _ => v.s().is_some() && v.s() == i.value.s(),
        }))
    }

    pub fn status<'a>(&self, ops: impl IntoIterator<Item = &'a Op>) -> OpState {
        let (mut yes, mut other) = (0, 0);
        for i in ops {
            match self.accept(i) {
                Ok(Some(true)) => yes += 1,
                Ok(None) => {}
                _ => other += 1,
            }
        }
        match (yes, other) {
            (0, 0) => OpState::Absent,
            (_, 0) => OpState::Applied,
            (0, _) => OpState::On,
            _ => OpState::Partial,
        }
    }

    pub fn save(&self, i: &Op) -> Res<Previous> {
        let mut o = Previous { raw: i.raw.clone(), value: None, fresh: vec![] };
        match i.kind {
            Kind::Service => {
                if let Some(k) = Self::service(&i.name)?
                    && let Some(s) = k.n("Start")
                {
                    let delayed = s == 2 && k.n("DelayedAutostart") == Some(1);
                    o.value = Some(RegValue::dword(if delayed { 20 } else { s }));
                }
                return Ok(o);
            }
            Kind::Task => {
                let h = crate::task::status(&i.name);
                if h >= 0 {
                    o.value = Some(RegValue::dword(h as u32));
                }
                return Ok(o);
            }
            Kind::Special => {
                o.value = self.accept(i)?.map(|t| RegValue::dword(if t { 0 } else { 1 }));
                return Ok(o);
            }
            Kind::Power => {
                let old = if i.name == "plan" { Some(power::save_active()?) } else { power::save(&i.path)? };
                o.value = old.map(|m| RegValue::string(SZ, &m));
                return Ok(o);
            }
            Kind::Nvidia => {
                o.value = nvidia::save(i.id()?)?.map(RegValue::dword);
                return Ok(o);
            }
            Kind::Feature => {
                o.value = features::state(&i.name).map(|on| RegValue::dword(on as u32));
                return Ok(o);
            }
            Kind::Dns => {
                o.value = Some(RegValue::string(SZ, &dns::save()));
                return Ok(o);
            }
            Kind::Network => {
                o.value = Some(RegValue::string(SZ, &net::save()));
                return Ok(o);
            }
            Kind::Hosts => {
                o.value = std::fs::read(hosts::path()).ok().map(|bytes| RegValue { reg_type: BINARY, bytes });
                return Ok(o);
            }
            Kind::Game => {
                o.value = nvidia::save_game(&i.path, i.id()?)?.map(RegValue::dword);
                return Ok(o);
            }
            Kind::Display => {
                o.value = display::value(&i.path, &i.name)?.map(RegValue::dword);
                return Ok(o);
            }
            _ => {}
        }
        let (b, prefix) = self.root(&i.root);
        if let Some(k) = b.open(&format!("{prefix}{}", i.path))? {
            o.value = k.value(&i.name)?;
            return Ok(o);
        }

        let mut y = i.path.as_str();
        while !y.is_empty() && b.open(&format!("{prefix}{y}"))?.is_none() {
            o.fresh.push(y.into());
            y = y.rfind('\\').map(|c| &y[..c]).unwrap_or("");
        }
        Ok(o)
    }

    pub fn apply(&self, i: &Op) -> Res<()> {
        if !i.kind.in_registry() && self.accept(i)? != Some(false) {
            return Ok(());
        }
        match i.kind {
            Kind::Service => {
                let n = i.value.n().unwrap_or(4);
                set_service(&i.name, n)?;
                if n == 4 {
                    let _ = command::run("sc.exe", &format!("stop \"{}\"", i.name), 20, None);
                }
                return Ok(());
            }
            Kind::Task => {
                return command::required("schtasks.exe", &format!("/Change /TN \"{}\" /DISABLE", i.name));
            }
            Kind::Power if i.name == "plan" => return power::activate(&i.value.s().unwrap_or_default()),
            Kind::Power => return power::set(&i.path, i.value.n().unwrap_or(0)),
            Kind::Nvidia => {
                return match i.value.n() {
                    Some(n) => nvidia::set(i.id()?, n),
                    None => nvidia::restore(i.id()?, None),
                };
            }
            Kind::Feature => return features::set(&i.name, i.value.n() == Some(1)),
            Kind::Dns => return dns::set(&i.value.s().unwrap_or_default()),
            Kind::Network => return net::set(&i.value.s().unwrap_or_default()),
            Kind::Hosts => return hosts::write(Some(&i.value.bytes)),
            Kind::Game => return nvidia::set_game(&i.path, i.title(), i.id()?, i.value.n().unwrap_or(0)),
            Kind::Display => return display::set(&i.path, &i.name, i.value.n().unwrap_or(0)),
            Kind::Special => {
                return match i.name.as_str() {
                    "legacy-menu" => set_legacy_menu(true),
                    "modern-menu" => set_legacy_menu(false),
                    "hibernate" => command::required("powercfg.exe", "/hibernate off"),
                    "reserved" => command::required("dism.exe", "/Online /Set-ReservedStorageState /State:Disabled"),
                    _ => Err(format!("Unknown special operation: {}", i.name)),
                };
            }
            _ => {}
        }
        let (b, prefix) = self.root(&i.root);
        let path = format!("{prefix}{}", i.path);
        if i.kind == Kind::Delete {
            return match b.open_write(&path)? {
                Some(k) => k.delete_value(&i.name),
                None => Ok(()),
            };
        }
        b.make(&path)?.write(&i.name, &i.value)
    }

    pub fn undo(&self, o: &Previous) -> Res<()> {
        let i = Op::parse(&o.raw)?;
        match i.kind {
            Kind::Service => {
                let Some(s) = o.number() else { return Ok(()) };
                set_service(&i.name, s as u32)?;
                if s == 2 || s == 20 {
                    let _ = command::run("sc.exe", &format!("start \"{}\"", i.name), 20, None);
                }
                return Ok(());
            }
            Kind::Task => {
                return match o.number() {
                    Some(1) | None => Ok(()),
                    _ => command::required("schtasks.exe", &format!("/Change /TN \"{}\" /ENABLE", i.name)),
                };
            }
            Kind::Special => {
                return match (o.number(), i.name.as_str()) {
                    (None | Some(0), _) => Ok(()),
                    (_, "legacy-menu") => set_legacy_menu(false),
                    (_, "modern-menu") => set_legacy_menu(true),
                    (_, "hibernate") => command::required("powercfg.exe", "/hibernate on"),
                    _ => command::required("dism.exe", "/Online /Set-ReservedStorageState /State:Enabled"),
                };
            }
            Kind::Nvidia => return nvidia::restore(i.id()?, o.number().map(|n| n as u32)),
            Kind::Feature => return o.number().map_or(Ok(()), |n| features::set(&i.name, n == 1)),
            Kind::Hosts => return hosts::write(o.value.as_ref().map(|v| v.bytes.as_slice())),
            Kind::Game => return nvidia::restore_game(&i.path, i.id()?, o.number().map(|n| n as u32)),
            Kind::Display => return o.number().map_or(Ok(()), |n| display::set(&i.path, &i.name, n as u32)),
            Kind::Power | Kind::Dns | Kind::Network => {
                let Some(old) = o.value.as_ref().and_then(|d| d.s()) else { return Ok(()) };
                return match (i.kind, i.name.as_str()) {
                    (Kind::Dns, _) => dns::restore(&old),
                    (Kind::Network, _) => net::set(&old),
                    (_, "plan") => power::restore_active(&old),
                    _ => power::restore(&i.path, &old),
                };
            }
            _ => {}
        }
        let (b, prefix) = self.root(&i.root);
        let path = format!("{prefix}{}", i.path);
        if let Some(d) = &o.value {
            return b.make(&path)?.write(&i.name, d);
        }
        if let Some(k) = b.open_write(&path)? {
            k.delete_value(&i.name)?;
        }
        for y in &o.fresh {
            let y = format!("{prefix}{y}");
            if b.open(&y)?.is_some_and(|k| k.is_blank()) {
                b.delete_subkey(&y)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct Step {
    pub place: String,
    pub name: String,
    pub now: String,
    pub fresh: String,
}

fn write_value(kind: Kind, d: Option<&RegValue>) -> String {
    let Some(d) = d else { return if kind == Kind::Approval { c!("on") } else { c!("none") }.into() };
    match (kind, d.n()) {
        (Kind::Service, Some(n)) => match n {
            2 => c!("automatic"),
            20 => c!("delayed"),
            3 => c!("manual"),
            4 => c!("off"),
            _ => c!("system"),
        }
        .into(),
        (Kind::Feature, Some(n)) => if n == 0 { c!("off") } else { c!("on") }.into(),
        (Kind::Task, Some(n)) => if n == 1 { c!("off") } else { c!("on") }.into(),
        (Kind::Special, Some(n)) => if n == 0 { c!("off") } else { c!("on") }.into(),
        (Kind::Approval, _) => if d.bytes.first().is_some_and(|b| b & 1 == 1) { c!("off") } else { c!("on") }.into(),
        (_, Some(n)) if d.reg_type == DWORD => {
            if n > 0xFFFF {
                format!("0x{n:X}")
            } else {
                n.to_string()
            }
        }
        _ => match (d.reg_type, d.s(), d.n64()) {
            (SZ | EXPAND_SZ, Some(s), _) => {
                if s.is_empty() {
                    c!("empty").into()
                } else {
                    format!("\"{s}\"")
                }
            }
            (LARGE, _, Some(n)) => n.to_string(),
            _ => {
                let s = hex(&d.bytes);
                if s.len() > 16 { format!("{}…", &s[..16]) } else { s }
            }
        },
    }
}

impl Engine {
    pub fn describe(&self, i: &Op, old: Option<&Previous>) -> Step {
        let place = match i.kind {
            Kind::Power => c!("Power plan"),
            Kind::Nvidia => c!("NVIDIA driver"),
            Kind::Dns => c!("DNS servers"),
            Kind::Network => c!("Network adapters"),
            Kind::Hosts => c!("HOSTS file"),
            Kind::Game => c!("NVIDIA driver"),
            Kind::Display => c!("Graphics driver"),
            _ => "",
        };
        if !place.is_empty() {
            let shown = |o: &Previous| match (i.kind, &o.value) {
                (Kind::Nvidia | Kind::Game, None) => c!("driver default").into(),
                (_, None) => c!("none").into(),
                (Kind::Dns, Some(d)) => dns::show(&d.s().unwrap_or_default()),
                (Kind::Network, Some(d)) => net::show(&d.s().unwrap_or_default()),
                (Kind::Hosts, Some(d)) => entries(d),
                (Kind::Power, Some(d)) if i.name == "plan" => power::plan_name(&d.s().unwrap_or_default()),
                (Kind::Power, Some(d)) => d.s().and_then(|m| Some(m.split_once(' ')?.1.into())).unwrap_or_default(),
                (kind, d) => write_value(kind, d.as_ref()),
            };
            let wanted = match (i.kind, i.name.as_str()) {
                (Kind::Dns, _) => i.value.s().unwrap_or_default().replace(',', ", "),
                (Kind::Network, _) => net::show(&i.value.s().unwrap_or_default()),
                (Kind::Hosts, _) => entries(&i.value),
                (_, "plan") => power::plan_name(&i.value.s().unwrap_or_default()),
                (Kind::Nvidia, _) if i.value.n().is_none() => c!("driver default").into(),
                _ => write_value(i.kind, Some(&i.value)),
            };
            let name = match i.kind {
                Kind::Power if i.name == "plan" => c!("Active plan"),
                Kind::Power => i.path.as_str(),
                Kind::Dns | Kind::Network => c!("Connected adapters"),
                Kind::Hosts => "hosts",
                _ => i.name.as_str(),
            };
            let now = self.save(i).map(|o| shown(&o)).unwrap_or(c!("unreadable").into());
            return Step { place: place.into(), name: name.into(), now, fresh: old.map(shown).unwrap_or(wanted) };
        }
        let (place, name) = match (i.kind, i.name.as_str()) {
            (Kind::Feature, a) => (c!("Windows feature").into(), a),
            (Kind::Special, "legacy-menu") => (c!("Command").into(), "bcdedit /set {current} bootmenupolicy legacy"),
            (Kind::Special, "modern-menu") => (c!("Command").into(), "bcdedit /set {current} bootmenupolicy standard"),
            (Kind::Service, a) => (c!("Service").into(), a),
            (Kind::Task, a) => (c!("Scheduled task").into(), a),
            (Kind::Special, "hibernate") => (c!("Command").into(), "powercfg /hibernate off"),
            (Kind::Special, _) => (c!("Command").into(), "dism /Set-ReservedStorageState /State:Disabled"),
            (_, "") => (format!("{}\\{}", i.root, i.path), c!("(Default)")),
            (_, a) => (format!("{}\\{}", i.root, i.path), a),
        };
        let now = self.save(i).map(|o| write_value(i.kind, o.value.as_ref())).unwrap_or(c!("unreadable").into());
        let fresh = match (old, i.kind) {
            (Some(o), _) => write_value(i.kind, o.value.as_ref()),
            (_, Kind::Delete) => c!("none").into(),
            (_, Kind::Task | Kind::Special) => c!("off").into(),
            _ => write_value(i.kind, Some(&i.value)),
        };
        Step { place, name: name.into(), now, fresh }
    }
}

fn entries(d: &RegValue) -> String {
    cf!("{0} line|{0} lines", hosts::Hosts::parse(&d.bytes).entries().iter().filter(|e| e.1.on).count())
}

impl Op {
    fn id(&self) -> Res<u32> {
        nvidia::parse(&self.name, "0").map(|x| x.0)
    }
    fn title(&self) -> &str {
        self.root.strip_prefix("game:").unwrap_or_default()
    }
}

fn legacy_menu() -> bool {
    if admin::elevated()
        && let Ok((0, output)) = command::run("bcdedit.exe", "/enum {current}", 20, None)
    {
        return output.lines().any(|s| {
            let s = s.to_lowercase();
            s.starts_with("bootmenupolicy") && s.ends_with("legacy")
        });
    }
    Key::hklm().look(OWN).and_then(|k| k.n(LEGACY_MENU)) == Some(1)
}

fn set_legacy_menu(on: bool) -> Res<()> {
    let policy = if on { "legacy" } else { "standard" };
    command::required("bcdedit.exe", &format!("/set {{current}} bootmenupolicy {policy}"))?;
    Key::hklm().make(OWN)?.write(LEGACY_MENU, &RegValue::dword(on as u32))
}

fn set_service(name: &str, start: u32) -> Res<()> {
    let t = match start {
        2 => "auto",
        20 => "delayed-auto",
        3 => "demand",
        _ => "disabled",
    };
    command::required("sc.exe", &format!("config \"{name}\" start= {t}"))
}

pub mod info {
    use super::*;
    use std::sync::OnceLock;

    fn memory() -> MEMORYSTATUSEX {
        let mut b = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe {
            let _ = GlobalMemoryStatusEx(&mut b);
        }
        b
    }
    pub fn total_ram() -> u64 {
        memory().ullTotalPhys
    }
    pub fn used_ram() -> u64 {
        let m = memory();
        m.ullTotalPhys - m.ullAvailPhys
    }

    fn version_key() -> Option<Key> {
        Key::hklm().look("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion")
    }
    pub fn build_number() -> u32 {
        static Y: OnceLock<u32> = OnceLock::new();
        *Y.get_or_init(|| version_key().and_then(|k| k.s("CurrentBuild")).and_then(|s| s.parse().ok()).unwrap_or(0))
    }
    #[cfg(feature = "selftest")]
    pub fn version() -> String {
        let k = version_key();
        let name = k.as_ref().and_then(|k| k.s("DisplayVersion")).unwrap_or_default();

        let mut windows = k.as_ref().and_then(|k| k.s("ProductName")).unwrap_or("Windows 10".into());
        if build_number() >= 22000 {
            windows = windows.replace("Windows 10", "Windows 11");
        }
        format!("{windows} {name} ({}.{})", build_number(), k.and_then(|k| k.n("UBR")).unwrap_or(0))
    }
}
