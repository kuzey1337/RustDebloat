use crate::common::*;
use crate::download::{self, Trouble};
use crate::engine::text_of;
use crate::install::world::{myself, site};
use crate::install::{asset, checked_download};
use crate::{c, cf};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ID: &str = "rustdebloat";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "kuzey1337/RustDebloat";
const FILE: &str = "RustDebloat.exe";
const SPARES: usize = 9;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    link: String,
    hash: String,
}

fn numbers(tag: &str) -> Option<[u32; 3]> {
    let l: Vec<u32> = tag.trim_start_matches('v').split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let at = |n: usize| l.get(n).copied().unwrap_or(0);
    (l.len() <= 3).then(|| [at(0), at(1), at(2)])
}

fn plain(notes: &str) -> String {
    let l = notes.lines().map(|s| s.trim().trim_start_matches(['#', '*', '-', ' ']).replace(['*', '`'], ""));
    let text = l.filter(|s| !s.is_empty()).take(12).collect::<Vec<_>>().join("\n");
    text.chars().take(700).collect()
}

fn read(release: &Value, current: &str) -> Res<Option<Release>> {
    let tag = text_of(release, "tag_name");
    if numbers(&tag).is_none_or(|n| Some(n) <= numbers(current)) {
        return Ok(None);
    }
    let own = format!("{}/{REPO}/releases/download/", site("https://github.com"));
    let (link, hash, _) = asset(release, FILE)
        .filter(|a| a.0.starts_with(&own))
        .ok_or_else(|| c!("Its project page has no file that can be checked, nothing was downloaded.").to_string())?;
    let version = tag.trim_start_matches('v').to_string();
    Ok(Some(Release { version, notes: plain(&text_of(release, "body")), link, hash }))
}

pub fn latest() -> Res<Option<Release>> {
    let url = format!("{}/repos/{REPO}/releases/latest", site("https://api.github.com"));
    match download::to_memory(&url, 8 << 20) {
        Ok(b) => read(&serde_json::from_slice(&b).map_err(|e| e.to_string())?, CURRENT),
        Err(Trouble::Refused(404)) => Ok(None),
        Err(t) => Err(t.text()),
    }
}

fn spare(exe: &Path, n: usize) -> PathBuf {
    exe.with_extension(if n == 0 { "replaced".into() } else { format!("replaced{n}") })
}

pub fn swap(fresh: &Path, exe: &Path) -> Res<()> {
    let free = |p: &PathBuf| std::fs::remove_file(p).is_ok() || !p.exists();
    let old = (0..SPARES).map(|n| spare(exe, n)).find(free).ok_or("RustDebloat.replaced")?;
    std::fs::rename(exe, &old).map_err(io_error)?;
    std::fs::rename(fresh, exe).map_err(|e| {
        let _ = std::fs::rename(&old, exe);
        io_error(e)
    })
}

pub fn perform(r: &Release, notify: Notify) -> Res<bool> {
    let exe = myself();
    let fresh = exe.with_extension("update");
    if let Err(e) = std::fs::File::create(&fresh) {
        return Err(cf!(
            "Files in this folder can't be changed: {0} Move RustDebloat.exe to another folder and try again.",
            io_error(e)
        ));
    }
    let name = format!("RustDebloat {}", r.version);
    let whole = checked_download(&r.link, &fresh, &r.hash, (ID, &name), notify);
    let result = match whole {
        Ok(true) => swap(&fresh, &exe).map(|_| true),
        Ok(false) => Ok(false),
        Err(t) => Err(t.text()),
    };
    let _ = std::fs::remove_file(&fresh);
    result
}

pub fn restart() -> Res<()> {
    std::process::Command::new(myself()).spawn().map(|_| ()).map_err(io_error)
}

pub fn tidy() {
    let exe = myself();
    for n in 0..SPARES {
        let old = spare(&exe, n);
        for _ in 0..20 {
            if std::fs::remove_file(&old).is_ok() || !old.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, folder: &Path) {
    let versions = [("v0.7.1", true), ("0.8", true), ("v1", true), ("v0.7.0", false), ("v0.6.9", false)];
    let odd = [("nightly", false), ("v0.7.1-beta", false), ("", false), ("v1.2.3.4", false)];
    let digest = format!("sha256:{}", "a".repeat(64));
    let release = |tag: &str, link: &str, digest: &str| {
        let file = serde_json::json!({ "name": FILE, "digest": digest, "browser_download_url": link });
        serde_json::json!({ "tag_name": tag, "body": "## New\n\n- **Faster** start\n- `x`", "assets": [file] })
    };
    let good = format!("https://github.com/{REPO}/releases/download/v9/{FILE}");
    let wrong: Vec<_> = versions
        .iter()
        .chain(&odd)
        .filter(|(tag, newer)| read(&release(tag, &good, &digest), "0.7.0").is_ok_and(|r| r.is_some()) != *newer)
        .collect();
    r.check(wrong.is_empty(), format!("only a higher version is an update {wrong:?}"));
    let found = read(&release("v9", &good, &digest), "0.7.0").unwrap().unwrap();
    r.check(found.notes == "New\nFaster start\nx", format!("its notes are readable: {:?}", found.notes));
    let other = format!("https://github.com/other/RustDebloat/releases/download/v9/{FILE}");
    r.check(
        read(&release("v9", &other, &digest), "0.7.0").is_err() && read(&release("v9", &good, ""), "0.7.0").is_err(),
        "a file from another project or without a checksum is refused",
    );

    let place = folder.join("own");
    std::fs::create_dir_all(&place).unwrap();
    let (exe, fresh) = (place.join(FILE), place.join("RustDebloat.update"));
    std::fs::copy(system32().join("ping.exe"), &exe).unwrap();
    let mut running = std::process::Command::new(&exe)
        .args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::fs::write(&fresh, "first").unwrap();
    let first = swap(&fresh, &exe);
    std::fs::write(&fresh, "second").unwrap();
    let second = swap(&fresh, &exe);
    let now = std::fs::read_to_string(&exe).unwrap_or_default();
    r.check(
        first.is_ok() && second.is_ok() && now == "second" && spare(&exe, 1).exists(),
        format!("a running program can be replaced, even twice: {first:?} {second:?}"),
    );
    let missing = swap(&fresh, &exe);
    r.check(
        missing.is_err() && std::fs::read_to_string(&exe).is_ok_and(|m| m == "second"),
        format!("when it fails the old one stays: {missing:?}"),
    );
    let _ = running.kill();
    let _ = running.wait();
}
