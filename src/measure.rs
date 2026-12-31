use crate::command;
use crate::common::*;
use crate::engine::{info, text_of};
use serde_json::{Value, json};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::GetSystemTime;
use windows::core::HSTRING;

const KEPT: usize = 40;
const COMPARED: usize = 3;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Snapshot {
    pub ram: u64,
    pub processes: u32,
    pub disk: u64,
    pub startup: u32,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Before {
    pub when: String,
    pub utc: String,
    pub at: Snapshot,
}

pub fn utc() -> String {
    let t = unsafe { GetSystemTime() };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
}

fn free_disk() -> u64 {
    let root = system32().ancestors().last().map(|r| r.to_path_buf()).unwrap_or_default();
    let mut free = 0u64;
    unsafe {
        let _ = GetDiskFreeSpaceExW(&HSTRING::from(root.as_path()), None, None, Some(&mut free));
    }
    free
}

impl Snapshot {
    pub fn take(startup: usize) -> Snapshot {
        let mut p = PERFORMANCE_INFORMATION { cb: size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
        unsafe {
            let _ = K32GetPerformanceInfo(&mut p, p.cb);
        }
        Snapshot { ram: info::used_ram(), processes: p.ProcessCount, disk: free_disk(), startup: startup as u32 }
    }
}

impl Before {
    pub fn now(startup: usize) -> Before {
        Before { when: timestamp(), utc: utc(), at: Snapshot::take(startup) }
    }

    pub fn text(&self) -> String {
        let a = &self.at;
        json!({ "when": self.when, "utc": self.utc, "ram": a.ram, "processes": a.processes, "disk": a.disk, "startup": a.startup })
            .to_string()
    }

    pub fn parse(text: &str) -> Option<Before> {
        let v: Value = serde_json::from_str(text).ok()?;
        let n = |name: &str| v[name].as_u64();
        let at = Snapshot {
            ram: n("ram")?,
            processes: n("processes")? as u32,
            disk: n("disk")?,
            startup: n("startup")? as u32,
        };
        Some(Before { when: text_of(&v, "when"), utc: text_of(&v, "utc"), at }).filter(|b| b.utc.len() == 16)
    }
}

type Boot = (String, u32);

fn boot(line: &str) -> Option<Boot> {
    let after = |mark: &str| line.split_once(mark).map(|x| x.1);
    let when = after("SystemTime='").or_else(|| after("SystemTime=\""))?.get(..16)?;
    let data = after("Name='BootTime'>").or_else(|| after("Name=\"BootTime\">"))?;
    let ms: u32 = data.split('<').next()?.trim().parse().ok()?;
    (1_000..900_000).contains(&ms).then(|| (when.to_string(), ms))
}

fn boots() -> Vec<Boot> {
    let arg =
        "qe Microsoft-Windows-Diagnostics-Performance/Operational /q:*[System[(EventID=100)]] /c:20 /rd:true /f:xml";
    match command::run("wevtutil.exe", arg, 20, None) {
        Ok((0, output)) => output.split("</Event>").filter_map(boot).collect(),
        _ => vec![],
    }
}

fn stored(metrics: Option<&Value>) -> Vec<Boot> {
    let l = metrics.and_then(|m| m["boots"].as_array()).map(Vec::as_slice).unwrap_or_default();
    l.iter().filter_map(|x| Some((x[0].as_str()?.to_string(), x[1].as_u64()? as u32))).collect()
}

fn merged(old: Vec<Boot>, new: Vec<Boot>) -> Vec<Boot> {
    let mut l = old;
    l.extend(new);
    l.sort();
    l.dedup();
    let extra = l.len().saturating_sub(KEPT);
    l.drain(..extra);
    l
}

pub fn note_boots(metrics: &mut Option<Value>) -> bool {
    let old = stored(metrics.as_ref());
    let l = merged(old.clone(), boots());
    if l == old {
        return false;
    }
    let m = metrics.get_or_insert_with(|| json!({}));
    m["boots"] = l.iter().map(|b| json!([b.0, b.1])).collect();
    true
}

fn middle(mut l: Vec<u32>) -> Option<u32> {
    l.sort_unstable();
    l.get(l.len() / 2).copied()
}

pub fn boot_times(metrics: Option<&Value>, since: &str) -> (Option<u32>, Option<u32>) {
    let l = stored(metrics);
    let split = l.partition_point(|b| b.0.as_str() <= since);
    let last = |l: &[Boot]| middle(l[l.len().saturating_sub(COMPARED)..].iter().map(|b| b.1).collect());
    (last(&l[..split]), last(&l[split..]))
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let b = Before::now(7);
    r.check(Before::parse(&b.text()).as_ref() == Some(&b), format!("a measurement comes back as it was saved: {b:?}"));
    let sane = b.at.ram > 1 << 28 && b.at.ram < info::total_ram() && b.at.processes > 20 && b.at.disk > 0;
    r.check(sane, "memory, processes and disk are read");
    for broken in ["", "{}", "[]", "{\"ram\":1,\"processes\":2,\"disk\":3,\"startup\":4,\"utc\":\"x\"}"] {
        r.check(Before::parse(broken).is_none(), format!("{broken:?} is no measurement"));
    }
    let event = |when: &str, ms: &str| {
        format!(
            "<Event xmlns='x'><System><EventID>100</EventID><TimeCreated SystemTime='{when}:07.1234567Z'/></System><EventData><Data Name='BootTsVersion'>2</Data><Data Name='BootTime'>{ms}</Data></EventData>"
        )
    };
    r.check(boot(&event("2026-12-30T10:11", "34567")) == Some(("2026-12-30T10:11".into(), 34567)), "a startup is read");
    r.check(boot(&event("2026-12-30T10:11", "0")).is_none() && boot("<Event>").is_none(), "a broken one is skipped");
    let day = |n: u32, ms: u32| (format!("2026-12-{n:02}T08:00"), ms);
    let metrics =
        json!({ "boots": [day(1, 90000), day(2, 40000), day(3, 42000), day(4, 41000), day(9, 30000), day(10, 28000)] });
    let times = boot_times(Some(&metrics), "2026-12-05T00:00");
    r.check(times == (Some(41000), Some(30000)), format!("startups before and after are compared: {times:?}"));
    r.check(boot_times(None, "2026").eq(&(None, None)), "without a record there is no time");
    let l = merged((1..=30).map(|n| day(n, n)).collect(), (20..=31).map(|n| day(n, n)).collect());
    r.check(
        l.len() == 31 && merged(l, (0..60).map(|n| (format!("2027-01-01T{n:05}"), n)).collect()).len() == KEPT,
        "the list is merged and stays short",
    );
}
