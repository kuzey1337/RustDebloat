use crate::command::NO_WINDOW;
use crate::common::*;
use crate::reg::{Key, RegValue, SZ};
use crate::{admin, c, cf, cleanup, command, installed, journal, task};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::UI::Shell::*;

pub type Runner = Box<dyn Fn(&str, &str) -> Res<i32>>;

pub struct Env {
    pub lm32: Key,
    pub lm64: Key,
    pub user: Option<Key>,
    pub x86: PathBuf,
    pub pf: PathBuf,
    pub win: PathBuf,
    pub program_data: PathBuf,
    pub common_desktop: PathBuf,
    pub exec: Runner,
    pub waiting: Duration,

    pub profile: PathBuf,
    pub local: PathBuf,
    pub roaming: PathBuf,
    pub local_low: PathBuf,
    pub desktop: PathBuf,
    pub personal: Vec<PathBuf>,
    pub backup: PathBuf,
    pub tasks: Box<dyn Fn() -> Vec<(String, String)>>,
    pub tool: Box<dyn Fn(&str, &str) -> Res<()>>,
    pub trash: Box<dyn Fn(&[PathBuf]) -> Res<()>>,
    pub skip_wait: Box<dyn Fn(&str) -> bool>,
}

pub fn personal_folders() -> Vec<PathBuf> {
    [
        FOLDERID_Desktop,
        FOLDERID_Documents,
        FOLDERID_Downloads,
        FOLDERID_Pictures,
        FOLDERID_Music,
        FOLDERID_Videos,
        FOLDERID_SavedGames,
        FOLDERID_PublicDocuments,
        FOLDERID_PublicDownloads,
    ]
    .iter()
    .map(folder)
    .chain(std::env::var_os("OneDrive").map(PathBuf::from))
    .collect()
}

pub fn all_known<'a>(l: impl IntoIterator<Item = &'a PathBuf>) -> Res<()> {
    if l.into_iter().all(|y| y.is_absolute()) {
        return Ok(());
    }
    Err(c!("Windows didn't say where your personal folders are, so nothing was deleted.").into())
}

impl Env {
    pub fn personal_known(&self) -> Res<()> {
        all_known(self.personal.iter().chain([&self.profile, &self.desktop]))
    }
    pub fn real(sid: Option<&str>) -> Env {
        Env {
            lm32: Key::hklm32(),
            lm64: Key::hklm(),
            user: match sid {
                None => Some(Key::hkcu()),
                Some(s) => Key::hku().open_write(s).ok().flatten(),
            },
            x86: folder(&FOLDERID_ProgramFilesX86),
            pf: folder(&FOLDERID_ProgramFilesX64),
            win: folder(&FOLDERID_Windows),
            program_data: folder(&FOLDERID_ProgramData),
            common_desktop: folder(&FOLDERID_PublicDesktop),
            exec: Box::new(run),
            waiting: Duration::from_secs(90),
            profile: folder(&FOLDERID_Profile),
            local: folder(&FOLDERID_LocalAppData),
            roaming: folder(&FOLDERID_RoamingAppData),
            local_low: folder(&FOLDERID_LocalAppDataLow),
            desktop: folder(&FOLDERID_Desktop),
            personal: personal_folders(),

            backup: if sid.is_some() {
                journal::folder_path().join("backup")
            } else {
                folder(&FOLDERID_LocalAppData).join("RustDebloat\\backup")
            },
            tasks: Box::new(task::all),
            tool: Box::new(command::required),
            trash: Box::new(cleanup::to_bin),
            skip_wait: Box::new(admin::was_skipped),
        }
    }
}

pub fn run(exe: &str, arg: &str) -> Res<i32> {
    let mut c = std::process::Command::new(exe).raw_arg(arg).creation_flags(NO_WINDOW).spawn().map_err(io_error)?;
    let last = Instant::now() + Duration::from_secs(600);
    loop {
        if let Some(s) = c.try_wait().map_err(io_error)? {
            return Ok(s.code().unwrap_or(-1));
        }
        if Instant::now() >= last {
            return Err(c!("The uninstaller didn't finish in 10 minutes, it may still be running.").into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[derive(Clone, Default, Debug)]
pub struct Program {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub breaks: String,
    pub exe: String,
    pub arg: String,
    pub icon: String,
    pub blocker: Option<String>,
    pub risk: u8,
    pub admin: bool,
    pub folders: Vec<String>,
    pub desktop: Option<Arc<installed::Installed>>,
}

pub const UNINSTALL: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\";
pub const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
pub const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

pub fn run_scan(o: &Env) -> Vec<Program> {
    [edge(o), onedrive(o)].into_iter().flatten().chain(installed::run_scan(o)).collect()
}

pub fn uninstall(id: &str, o: &Env) -> Res<String> {
    match id {
        "edge" => remove_edge(o),
        "onedrive" => remove_onedrive(o),
        _ if installed::parse(id).is_some() => installed::uninstall(id, o),
        _ => Err(cf!("Unknown program: {0}", id)),
    }
}

pub fn uninstall_and_notify(id: &str, o: &Env, notify: Notify) {
    let m = match id {
        "edge" => cf!("Removing {0}", "Microsoft Edge"),
        "onedrive" => cf!("Removing {0}", "OneDrive"),
        _ => installed::removing(id, o),
    };
    notify('B', id, &m);
    match uninstall(id, o) {
        Ok(n) => notify('T', id, &n),
        Err(e) => notify('H', id, &e),
    }
}

fn split_command(command: &str) -> (String, String) {
    let k = command.trim();
    if let Some(r) = k.strip_prefix('"') {
        return r
            .split_once('"')
            .filter(|(e, _)| !e.is_empty())
            .map(|(e, a)| (e.into(), a.trim_start().into()))
            .unwrap_or_default();
    }
    match k.to_ascii_lowercase().find(".exe") {
        Some(n) if n > 0 => (k[..n + 4].into(), k[n + 4..].trim_start().into()),
        _ => Default::default(),
    }
}

pub fn inside(file: &str, folder: &Path) -> bool {
    let (Ok(d), Ok(k)) = (std::path::absolute(file), std::path::absolute(folder)) else { return false };
    let k = format!("{}\\", k.to_string_lossy().trim_end_matches('\\')).to_lowercase();
    d.to_string_lossy().to_lowercase().starts_with(&k)
}

pub fn own_name(path: &str) -> String {
    Path::new(path).file_name().map(|a| a.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn value(root: &Key, path: &str, name: &str) -> Option<String> {
    root.look(path)?.s(name)
}

fn edge_folder(o: &Env) -> PathBuf {
    o.x86.join("Microsoft\\Edge\\Application")
}
fn edge_exe(o: &Env) -> PathBuf {
    edge_folder(o).join("msedge.exe")
}
fn webview(o: &Env) -> Option<String> {
    value(&o.lm32, "SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}", "pv")
}

fn other_browser(o: &Env) -> bool {
    [Some(&o.lm64), Some(&o.lm32), o.user.as_ref()].into_iter().flatten().any(|root| {
        let Some(k) = root.look("SOFTWARE\\Clients\\StartMenuInternet") else { return false };
        k.subkeys().iter().map(|a| a.to_lowercase()).any(|a| !a.contains("edge") && !a.contains("iexplore"))
    })
}

fn edge(o: &Env) -> Option<Program> {
    let s = value(&o.lm32, &format!("{UNINSTALL}Microsoft Edge"), "UninstallString")?;
    if !edge_exe(o).exists() {
        return None;
    }
    let (exe, arg) = split_command(&s);
    Some(Program {
        id: "edge".into(),
        name: "Microsoft Edge".into(),
        risk: 2,
        admin: true,
        desc: c!("The browser itself goes. WebView2 stays, your bookmarks and passwords remain on disk.").into(),
        breaks: c!("Microsoft doesn't support this outside Europe. Links in Windows search and widgets won't open, and an update may bring Edge back. Close open Edge windows first.").into(),
        exe,
        arg,
        icon: edge_exe(o).to_string_lossy().into_owned(),
        blocker: if other_browser(o) { None } else { Some(c!("No other browser is installed. Install one first or you won't be able to go online.").into()) },
        folders: vec![],
        desktop: None,
    })
}

fn remove_edge(o: &Env) -> Res<String> {
    let p = edge(o).ok_or(c!("Edge isn't installed"))?;
    if let Some(e) = p.blocker {
        return Err(e);
    }

    if p.exe.is_empty()
        || !inside(&p.exe, &edge_folder(o))
        || own_name(&p.exe) != "setup.exe"
        || !Path::new(&p.exe).exists()
    {
        return Err(cf!("Uninstaller isn't where expected: {0}", p.exe));
    }
    let lower = p.arg.to_lowercase();
    if !lower.contains("--uninstall") || lower.contains("webview") {
        return Err(cf!("Unexpected uninstall command: {0}", p.arg));
    }
    let arg =
        if p.arg.contains("--force-uninstall") { p.arg.clone() } else { format!("{} --force-uninstall", p.arg.trim()) };
    let wv = webview(o);

    let code = {
        let _trace = EdgeTraces::put(o)?;
        (o.exec)(&p.exe, &arg)?
    };

    if ![0, 19, 29].contains(&code) {
        return Err(cf!("The Edge uninstaller stopped with code {0}, Edge is still there.", code));
    }
    if code != 29 && edge_exe(o).exists() {
        return Err(c!("The uninstaller said it was done but Edge is still there.").into());
    }
    for f in [
        o.program_data.join("Microsoft\\Windows\\Start Menu\\Programs\\Microsoft Edge.lnk"),
        o.common_desktop.join("Microsoft Edge.lnk"),
    ] {
        let _ = std::fs::remove_file(f);
    }
    for y in [RUN, APPROVED] {
        if let Some(k) = o.user.as_ref().and_then(|k| k.open_write(y).ok().flatten()) {
            for name in k.names().iter().filter(|a| a.to_lowercase().starts_with("microsoftedgeautolaunch_")) {
                let _ = k.delete_value(name);
            }
        }
    }
    if wv.is_some() && webview(o).is_none() {
        return Ok(
            c!("WebView2 seems to be gone too. If some apps won't open, reinstall it from microsoft.com.").into()
        );
    }
    Ok(if code == 29 { c!("Fully gone after a restart.").into() } else { String::new() })
}

struct EdgeTraces<'a> {
    o: &'a Env,
    key: bool,
    value: bool,
    folder: Option<PathBuf>,
    file: Option<PathBuf>,
}
const EDGE_DEV: &str = "SOFTWARE\\Microsoft\\EdgeUpdateDev";

impl<'a> EdgeTraces<'a> {
    fn put(o: &'a Env) -> Res<EdgeTraces<'a>> {
        let mut trace = EdgeTraces { o, key: false, value: false, folder: None, file: None };
        trace.key = o.lm32.open(EDGE_DEV)?.is_none();
        let k = o.lm32.make(EDGE_DEV)?;
        if k.value("AllowUninstall")?.is_none() {
            k.write("AllowUninstall", &RegValue::string(SZ, ""))?;
            trace.value = true;
        }
        let folder = o.win.join("SystemApps\\Microsoft.MicrosoftEdge_8wekyb3d8bbwe");
        let file = folder.join("MicrosoftEdge.exe");
        if !folder.exists() {
            std::fs::create_dir_all(&folder).map_err(io_error)?;
            trace.folder = Some(folder);
        }
        if !file.exists() {
            std::fs::write(&file, b"").map_err(io_error)?;
            trace.file = Some(file);
        }
        Ok(trace)
    }
}
impl Drop for EdgeTraces<'_> {
    fn drop(&mut self) {
        if let Some(d) = &self.file {
            let _ = std::fs::remove_file(d);
        }
        if let Some(k) = &self.folder {
            let _ = std::fs::remove_dir(k);
        }
        if self.value
            && let Ok(Some(k)) = self.o.lm32.open_write(EDGE_DEV)
        {
            let _ = k.delete_value("AllowUninstall");
        }
        if self.key && self.o.lm32.look(EDGE_DEV).is_some_and(|k| k.is_blank()) {
            let _ = self.o.lm32.delete_subkey(EDGE_DEV);
        }
    }
}

pub fn edge_shortcuts() {
    let quick = folder(&FOLDERID_RoamingAppData).join("Microsoft\\Internet Explorer\\Quick Launch");
    for k in [folder(&FOLDERID_Desktop), quick.clone(), quick.join("User Pinned\\TaskBar")] {
        if k.is_absolute() {
            let _ = std::fs::remove_file(k.join("Microsoft Edge.lnk"));
        }
    }
}

fn onedrive(o: &Env) -> Option<Program> {
    let y = format!("{UNINSTALL}OneDriveSetup.exe");
    let own_jobs = o.user.as_ref().and_then(|k| value(k, &y, "UninstallString"));
    let per_machine = own_jobs.is_none();
    let s =
        own_jobs.or_else(|| value(&o.lm64, &y, "UninstallString")).or_else(|| value(&o.lm32, &y, "UninstallString"))?;
    let (exe, arg) = split_command(&s);

    let mut folders = vec![];
    if let Some(h) = o.user.as_ref().and_then(|k| k.look("Software\\Microsoft\\OneDrive\\Accounts")) {
        for a in h.subkeys() {
            if let Some(y) = value(&h, &a, "UserFolder").filter(|y| !y.is_empty()) {
                folders.push(y.trim_end_matches('\\').to_string());
            }
        }
    }
    let moved = moved_items(o, &folders);
    let blocker = if moved.is_empty() {
        None
    } else {
        Some(cf!(
            "Your {0} folder is inside OneDrive. Stop the backup in OneDrive settings first so your files go back to their place.",
            moved.join(", ")
        ))
    };
    let extra = if per_machine {
        c!("It is removed for every account on this PC, and their folders can't be checked from here.")
    } else {
        ""
    };
    Some(Program {
        id: "onedrive".into(),
        name: "OneDrive".into(),
        risk: 1,
        admin: per_machine,
        desc: c!("The sync app goes. Your OneDrive folder and its files stay.").into(),
        breaks: format!("{} {extra}", c!("Your files are no longer backed up to the cloud.")).trim_end().into(),
        icon: exe.clone(),
        exe,
        arg,
        blocker,
        folders,
        desktop: None,
    })
}

fn onedrive_path(y: &str) -> bool {
    y.to_lowercase()
        .split('\\')
        .skip(1)
        .any(|p| p == "onedrive" || p.strip_prefix("onedrive - ").is_some_and(|s| !s.is_empty()))
}

fn moved_items(o: &Env, folders: &[String]) -> Vec<&'static str> {
    let names = [
        ("Desktop", c!("Desktop")),
        ("Personal", c!("Documents")),
        ("My Pictures", c!("Pictures")),
        ("My Music", c!("Music")),
        ("My Video", c!("Videos")),
        ("{374DE290-123F-4565-9164-39C4925E467B}", c!("Downloads")),
    ];
    let Some(k) = o
        .user
        .as_ref()
        .and_then(|k| k.look("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\User Shell Folders"))
    else {
        return vec![];
    };
    let inside = |y: String| {
        let y = expand_env(&y).to_lowercase() + "\\";
        onedrive_path(&y) || folders.iter().any(|c| y.starts_with(&(c.to_lowercase() + "\\")))
    };
    names.iter().filter(|(a, _)| k.s(a).is_some_and(inside)).map(|(_, t)| *t).collect()
}

fn remove_onedrive(o: &Env) -> Res<String> {
    let p = onedrive(o).ok_or(c!("OneDrive isn't installed"))?;
    if let Some(e) = p.blocker {
        return Err(e);
    }
    if own_name(&p.exe) != "onedrivesetup.exe"
        || !Path::new(&p.exe).exists()
        || !p.arg.to_lowercase().contains("/uninstall")
    {
        return Err(cf!("Uninstaller isn't where expected: {0}", format!("{} {}", p.exe, p.arg)));
    }

    if p.admin
        && !inside(&p.exe, &o.pf.join("Microsoft OneDrive"))
        && !inside(&p.exe, &o.x86.join("Microsoft OneDrive"))
    {
        return Err(cf!("Uninstaller is outside Program Files: {0}", p.exe));
    }
    let code = (o.exec)(&p.exe, &p.arg)?;

    let last = Instant::now() + o.waiting;
    while onedrive(o).is_some() {
        if Instant::now() >= last {
            return Err(cf!("The OneDrive uninstaller returned code {0} but OneDrive is still installed.", code));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let standing: Vec<_> = p.folders.into_iter().filter(|k| Path::new(k).is_dir()).collect();
    Ok(if standing.is_empty() { String::new() } else { cf!("Your files are still there: {0}", standing.join(", ")) })
}

pub fn reinstall(id: &str) -> String {
    if id != "onedrive" {
        return "ms-windows-store://pdp/?ProductId=XPFFTQ037JWMHS".into();
    }

    let win = folder(&FOLDERID_Windows);
    let local = ["System32", "SysWOW64"].iter().map(|k| win.join(k).join("OneDriveSetup.exe")).find(|f| f.exists());
    local
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or("https://www.microsoft.com/microsoft-365/onedrive/download".into())
}

pub fn cloud_only(folder: &Path) -> usize {
    let mut n = 0;
    let mut order = vec![folder.to_path_buf()];
    while let Some(d) = order.pop() {
        for f in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(t) = f.file_type() else { continue };
            if t.is_symlink() {
                continue;
            }
            if t.is_dir() {
                order.push(f.path());
            } else if f.metadata().is_ok_and(|m| m.file_attributes() & (0x40_0000 | 0x1000) != 0) {
                n += 1;
            }
        }
    }
    n
}
