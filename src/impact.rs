use crate::common::*;
use crate::engine::{list, text_of};
use crate::{c, journal};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Low,
    Medium,
    High,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Cost {
    pub cpu_ms: u64,
    pub disk: u64,
}
impl Cost {
    pub fn level(self) -> Level {
        match self {
            c if c.cpu_ms > 1000 || c.disk > 3 << 20 => Level::High,
            c if c.cpu_ms >= 300 || c.disk >= 300 << 10 => Level::Medium,
            _ => Level::Low,
        }
    }
}

struct Usage {
    path: String,
    cost: Cost,
}

fn store() -> PathBuf {
    journal::folder_path().join("impact.json")
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let rest = tag.split_once(&format!("{name}=\""))?.1;
    Some(unescape(rest.split('"').next()?))
}
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn amount(block: &str, tag: &str) -> u64 {
    let Some((open, rest)) = block.split_once(&format!("<{tag}")).and_then(|x| x.1.split_once('>')) else { return 0 };
    let n: f64 = rest.split('<').next().unwrap_or("").trim().parse().unwrap_or(0.0);
    let factor = match attribute(open, "Units").unwrap_or_default().to_lowercase().as_str() {
        "us" => 0.001,
        "s" => 1000.0,
        "kb" => 1024.0,
        "mb" => 1048576.0,
        _ => 1.0,
    };
    (n * factor) as u64
}

fn parse(xml: &str) -> Vec<Usage> {
    xml.split("<Process ")
        .skip(1)
        .filter_map(|block| {
            let block = block.split("</Process>").next()?;
            let path = attribute(block.split_once('>')?.0, "Name")?.to_lowercase();
            let cost = Cost { cpu_ms: amount(block, "CpuUsage"), disk: amount(block, "DiskUsage") };
            Some(Usage { path, cost })
        })
        .collect()
}

fn shared_folder(folder: &Path) -> bool {
    let root = crate::common::folder(&windows::Win32::UI::Shell::FOLDERID_Windows).to_string_lossy().to_lowercase();
    folder.components().count() < 4 || folder.to_string_lossy().to_lowercase().starts_with(&root)
}

fn cost_of(usage: &[Usage], target: &str) -> Option<Cost> {
    if target.is_empty() {
        return None;
    }
    let path = PathBuf::from(target.to_lowercase());
    let folder = if path.extension().is_some_and(|e| e == "exe") { path.parent()?.to_path_buf() } else { path.clone() };
    let own = |u: &&Usage| {
        let p = Path::new(&u.path);
        p == path || !shared_folder(&folder) && p.starts_with(&folder)
    };
    let found: Vec<Cost> = usage.iter().filter(own).map(|u| u.cost).collect();
    (!found.is_empty())
        .then(|| found.iter().fold(Cost::default(), |a, b| Cost { cpu_ms: a.cpu_ms + b.cpu_ms, disk: a.disk + b.disk }))
}

fn latest(folder: &Path, sid: &str) -> Res<(String, String)> {
    let missing = || c!("Windows hasn't measured a sign-in yet. Restart the PC and try again.").to_string();
    let newest = std::fs::read_dir(folder)
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { missing() } else { io_error(e) })?
        .flatten()
        .filter(|f| f.file_name().to_string_lossy().starts_with(&format!("{sid}_")))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .max()
        .ok_or_else(missing)?;
    let raw = std::fs::read(&newest.1).map_err(io_error)?;
    let text = if raw.starts_with(&[0xFF, 0xFE]) {
        String::from_utf16_lossy(
            &raw[2..].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(&raw).into_owned()
    };
    Ok((crate::cleanup::day(newest.0), text))
}

fn measure(folder: &Path, sid: &str, items: &[Value]) -> Res<Value> {
    let (time, text) = latest(folder, sid)?;
    let usage = parse(&text);
    let mut costs = serde_json::Map::new();
    for x in items {
        if let Some(c) = cost_of(&usage, &text_of(x, "path")) {
            costs.insert(text_of(x, "id"), json!([c.cpu_ms, c.disk]));
        }
    }
    Ok(json!({ "sid": sid, "time": time, "costs": costs }))
}

pub fn update(sid: &str, items: &[Value]) -> Res<()> {
    let fresh = measure(&system32().join("wdi\\LogFiles\\StartupInfo"), sid, items)?;
    let mut users: Vec<Value> = std::fs::read_to_string(store())
        .ok()
        .and_then(|m| serde_json::from_str::<Value>(&m).ok())
        .map(|v| list(&v, "users").to_vec())
        .unwrap_or_default();
    users.retain(|u| text_of(u, "sid") != sid);
    users.push(fresh);
    std::fs::write(store(), json!({ "users": users }).to_string()).map_err(io_error)
}

pub fn stored(sid: &str) -> (String, HashMap<String, Cost>) {
    let read = std::fs::read_to_string(store()).ok().and_then(|m| serde_json::from_str::<Value>(&m).ok());
    let Some(v) = read else { return Default::default() };
    let Some(user) = list(&v, "users").iter().find(|u| text_of(u, "sid") == sid) else { return Default::default() };
    let costs = user["costs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, c)| Some((id.clone(), Cost { cpu_ms: c.get(0)?.as_u64()?, disk: c.get(1)?.as_u64()? })));
    (text_of(user, "time"), costs.collect())
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, folder: &Path) {
    let xml = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><StartupData>\
        <Process Name=\"C:\\Users\\a\\AppData\\Local\\Chat\\Update.exe\" PID=\"10\" StartedInTraceSec=\"4.2\"><CommandLine><![CDATA[x]]></CommandLine><DiskUsage Units=\"bytes\">1048576</DiskUsage><CpuUsage Units=\"us\">250000</CpuUsage></Process>\
        <Process Name=\"C:\\Users\\a\\AppData\\Local\\Chat\\app-1.2\\Chat.exe\" PID=\"11\"><DiskUsage Units=\"bytes\">5242880</DiskUsage><CpuUsage Units=\"us\">900000</CpuUsage></Process>\
        <Process Name=\"C:\\Program Files\\A &amp; B\\small.exe\" PID=\"12\"><DiskUsage Units=\"bytes\">1000</DiskUsage><CpuUsage Units=\"us\">20000</CpuUsage></Process>\
        <Process Name=\"C:\\Windows\\System32\\rundll32.exe\" PID=\"13\"><DiskUsage Units=\"bytes\">400000</DiskUsage><CpuUsage Units=\"us\">1000</CpuUsage></Process></StartupData>";
    let mut raw = vec![0xFF, 0xFE];
    raw.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(folder.join("S-1-5-21-7_StartupInfo3.xml"), raw).unwrap();
    std::fs::write(folder.join("S-1-5-21-70_StartupInfo1.xml"), "<StartupData/>").unwrap();
    let items: Vec<Value> = [
        ("chat", "C:\\Users\\a\\AppData\\Local\\Chat\\Update.exe"),
        ("small", "C:\\Program Files\\A & B\\small.exe"),
        ("system", "C:\\Windows\\System32\\RunDll32.exe"),
        ("other", "C:\\Windows\\System32\\other.exe"),
        ("empty", ""),
    ]
    .map(|(id, path)| json!({ "id": id, "path": path }))
    .into();
    let v = measure(folder, "S-1-5-21-7", &items).unwrap();
    let level = |id: &str| {
        let c = v["costs"].get(id)?;
        Some(Cost { cpu_ms: c[0].as_u64()?, disk: c[1].as_u64()? }.level())
    };
    r.check(
        level("chat") == Some(Level::High) && v["costs"]["chat"] == json!([1150, 6291456]),
        format!("a program's helpers count towards it: {}", v["costs"]["chat"]),
    );
    r.check(
        level("small") == Some(Level::Low) && level("system") == Some(Level::Medium),
        "low and medium impact are told apart",
    );
    r.check(level("other").is_none() && level("empty").is_none(), "programs without data stay unknown");
    r.check(measure(folder, "S-1-5-21-9", &items).is_err(), "a user without measurements gets an explanation");
}
