use crate::admin::is_running;
use crate::common::*;
use crate::programs::{all_known, personal_folders};
use crate::{c, cf, command, guard, lang};
use std::ffi::c_void;
use std::fs::{DirEntry, Metadata};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::UI::Shell::*;
use windows::core::PCWSTR;

pub struct Bucket {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub breaks: &'static str,
    pub admin: bool,
    pub risk: u8,
    pub kind: BucketKind,
    pub glyph: char,
}
#[derive(Clone, Copy, PartialEq)]
pub enum BucketKind {
    Single,
    Segmented,
    Personal,
}

#[allow(clippy::too_many_arguments)]
const fn bucket(
    id: &'static str,
    glyph: char,
    kind: BucketKind,
    admin: bool,
    risk: u8,
    name: &'static str,
    desc: &'static str,
    breaks: &'static str,
) -> Bucket {
    Bucket { id, name, desc, breaks, admin, risk, kind, glyph }
}

pub static BUCKETS: [Bucket; 12] = [
    bucket(
        "temp",
        '\u{E823}',
        BucketKind::Segmented,
        false,
        0,
        "Temporary files",
        "Leftovers from programs. Files changed in the last 24 hours are left alone.",
        "",
    ),
    bucket(
        "browser",
        '\u{E774}',
        BucketKind::Segmented,
        false,
        0,
        "Browser caches",
        "Images and scripts saved by websites. Your history, passwords and open sessions stay.",
        "Sites load a little slower the first time.",
    ),
    bucket(
        "app",
        '\u{E71D}',
        BucketKind::Segmented,
        false,
        0,
        "App caches",
        "Files piled up by Discord, Steam and similar apps. You stay signed in.",
        "The app loads a little slower the first time.",
    ),
    bucket(
        "trash",
        '\u{E74D}',
        BucketKind::Segmented,
        false,
        0,
        "Recycle Bin",
        "Files you deleted that still take up space.",
        "Items deleted here can't be recovered.",
    ),
    bucket(
        "downloads",
        '\u{E896}',
        BucketKind::Personal,
        false,
        0,
        "Downloads",
        "Files you downloaded. None are selected for you, you tick them one by one.",
        "What you pick goes to the Recycle Bin, space is freed once you empty it.",
    ),
    bucket(
        "shader",
        '\u{E7FC}',
        BucketKind::Segmented,
        false,
        1,
        "Shader cache",
        "Files games compile for your graphics card.",
        "Games may stutter on first launch, then it settles.",
    ),
    bucket(
        "dump",
        '\u{E7BA}',
        BucketKind::Segmented,
        false,
        0,
        "Crash dumps",
        "Memory dumps and error reports from crashed programs.",
        "If you're investigating a crash, the evidence goes.",
    ),
    bucket(
        "thumbs",
        '\u{E8B9}',
        BucketKind::Single,
        false,
        0,
        "Thumbnail cache",
        "Explorer's image previews. Rebuilt when needed.",
        "",
    ),
    bucket(
        "wu",
        '\u{E895}',
        BucketKind::Single,
        true,
        0,
        "Downloaded update files",
        "Setup packages of updates already installed.",
        "A pending update will download again.",
    ),
    bucket(
        "wintemp",
        '\u{E823}',
        BucketKind::Single,
        true,
        0,
        "Windows temp folder",
        "Old files in C:\\Windows\\Temp.",
        "",
    ),
    bucket(
        "do",
        '\u{E895}',
        BucketKind::Single,
        true,
        0,
        "Delivery Optimization cache",
        "Updates kept to send to other PCs.",
        "",
    ),
    bucket(
        "components",
        '\u{E90F}',
        BucketKind::Single,
        true,
        0,
        "Old Windows components",
        "System files that have been replaced. Uses DISM, takes 5 to 20 minutes.",
        "",
    ),
];
pub fn locate(id: &str) -> Option<&'static Bucket> {
    BUCKETS.iter().find(|o| o.id == id)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub name: String,
    pub paths: Vec<PathBuf>,
    pub size: u64,
    pub count: usize,
    pub when: Option<SystemTime>,
    pub folder: bool,
    pub program: &'static str,
}
impl Part {
    pub fn own_name(&self) -> String {
        if self.name.is_empty() {
            cf!("{0} item under 1 MB|{0} items under 1 MB", self.paths.len())
        } else {
            self.name.clone()
        }
    }
    pub fn describe(&self) -> String {
        let mut l = vec![];
        if self.name.is_empty() || self.folder {
            l.push(cf!("{0} file|{0} files", self.count));
        } else {
            let ext = Path::new(&self.name).extension().map(|u| u.to_string_lossy().to_lowercase()).unwrap_or_default();
            l.push(file_kind(&ext).0.into());
        }
        if let Some(z) = self.when.filter(|_| !self.name.is_empty() && self.program.is_empty()) {
            l.push(day(z));
        }
        l.join(", ")
    }
    pub fn glyph(&self) -> char {
        if self.name.is_empty() {
            return '\u{E8B7}';
        }
        if self.folder {
            return if self.program.is_empty() { '\u{E8B7}' } else { '\u{E71D}' };
        }
        file_kind(&Path::new(&self.name).extension().map(|u| u.to_string_lossy().to_lowercase()).unwrap_or_default()).1
    }
}

fn file_kind(ext: &str) -> (&'static str, char) {
    match ext {
        "exe" | "msi" | "msix" | "appx" | "msixbundle" => (c!("Program or installer"), '\u{E756}'),
        "zip" | "rar" | "7z" | "gz" | "tar" | "xz" | "cab" => (c!("Archive"), '\u{E8B7}'),
        "iso" | "img" | "vhd" | "vhdx" => (c!("Disk image"), '\u{E958}'),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "heic" | "svg" => (c!("Image"), '\u{EB9F}'),
        "mp4" | "mkv" | "avi" | "mov" | "webm" => (c!("Video"), '\u{E714}'),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => (c!("Audio"), '\u{E8D6}'),
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" => (c!("Document"), '\u{E8A5}'),
        "dmp" | "mdmp" | "hdmp" => (c!("Crash dump"), '\u{E7BA}'),
        _ => (c!("File"), '\u{E7C3}'),
    }
}

fn local_ticks(z: SystemTime) -> Option<u64> {
    let n = z.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    let t = n.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let mut y = FILETIME::default();
    unsafe { FileTimeToLocalFileTime(&f, &mut y) }.ok()?;
    Some((y.dwHighDateTime as u64) << 32 | y.dwLowDateTime as u64)
}

pub fn clock(z: SystemTime) -> String {
    let minutes = local_ticks(z).unwrap_or(0).div_ceil(600_000_000) % 1440;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

pub fn day(z: SystemTime) -> String {
    let Some(ticks) = local_ticks(z) else { return String::new() };
    let days = ticks / 864_000_000_000;
    let g = days as i64 + 584_694;
    let era = g.div_euclid(146_097);
    let d = g.rem_euclid(146_097);
    let year = (d - d / 1460 + d / 36_524 - d / 146_096) / 365;
    let yg = d - (365 * year + year / 4 - year / 100);
    let a = (5 * yg + 2) / 153;
    let (gn, month) = (yg - (153 * a + 2) / 5 + 1, if a < 10 { a + 3 } else { a - 9 });
    lang::date(&format!("{:04}-{month:02}-{gn:02} ", year + era * 400 + (month <= 2) as i64)).trim_end().into()
}

fn local(y: &str) -> PathBuf {
    folder(&FOLDERID_LocalAppData).join(y)
}
fn roaming(y: &str) -> PathBuf {
    folder(&FOLDERID_RoamingAppData).join(y)
}

fn only_temporary(y: &Path, system: &[PathBuf], personal: &[PathBuf]) -> bool {
    y.components().count() > 2
        && !system.iter().chain(personal).any(|k| guard::within(k, y))
        && !personal.iter().any(|k| guard::within(y, k))
}

fn temp() -> Vec<PathBuf> {
    static USUAL: OnceLock<bool> = OnceLock::new();
    let y = std::env::temp_dir();
    let usual = USUAL.get_or_init(|| {
        let system = [
            FOLDERID_Windows,
            FOLDERID_ProgramFilesX64,
            FOLDERID_ProgramFilesX86,
            FOLDERID_ProgramData,
            FOLDERID_Profile,
            FOLDERID_LocalAppData,
            FOLDERID_RoamingAppData,
        ];
        only_temporary(&y, &system.map(|id| folder(&id)), &personal_folders())
    });
    if *usual { vec![y] } else { vec![] }
}

pub fn paths(id: &str) -> Vec<PathBuf> {
    let win = |y: &str| folder(&FOLDERID_Windows).join(y);
    let l = match id {
        "temp" => temp(),
        "dump" => vec![
            local("CrashDumps"),
            local("Microsoft\\Windows\\WER\\ReportArchive"),
            local("Microsoft\\Windows\\WER\\ReportQueue"),
        ],
        "thumbs" => vec![local("Microsoft\\Windows\\Explorer")],
        "downloads" => vec![folder(&FOLDERID_Downloads)],
        "trash" => trash_bins(),
        "wintemp" => vec![win("Temp")],
        "wu" => vec![win("SoftwareDistribution\\Download")],
        _ => vec![],
    };
    l.into_iter().filter(|y| y.is_absolute() && answers(y)).collect()
}

fn trash_bins() -> Vec<PathBuf> {
    ('A'..='Z').map(|h| PathBuf::from(format!("{h}:\\$Recycle.Bin\\{}", sid()))).filter(|y| is_folder(y)).collect()
}

fn chromium(root: &Path) -> Vec<PathBuf> {
    [
        "Cache",
        "Code Cache",
        "GPUCache",
        "DawnCache",
        "DawnGraphiteCache",
        "DawnWebGPUCache",
        "ShaderCache",
        "GrShaderCache",
        "GraphiteDawnCache",
    ]
    .iter()
    .map(|k| root.join(k))
    .filter(|k| k.is_dir())
    .collect()
}
fn subkeys(k: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(k)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.file_type().is_ok_and(|t| t.is_dir()))
        .map(|f| f.path())
        .collect()
}
fn with_profile(root: PathBuf) -> Vec<PathBuf> {
    let mut l = chromium(&root);
    for p in subkeys(&root) {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name == "Default" || name.starts_with("Profile ") || name == "Guest Profile" {
            l.extend(chromium(&p));
        }
    }
    l
}

fn caches(id: &str) -> Vec<(&'static str, &'static str, Vec<PathBuf>)> {
    let mut l = match id {
        "browser" => vec![
            ("Google Chrome", "chrome.exe", with_profile(local("Google\\Chrome\\User Data"))),
            ("Microsoft Edge", "msedge.exe", with_profile(local("Microsoft\\Edge\\User Data"))),
            ("Brave", "brave.exe", with_profile(local("BraveSoftware\\Brave-Browser\\User Data"))),
            ("Vivaldi", "vivaldi.exe", with_profile(local("Vivaldi\\User Data"))),
            ("Opera", "opera.exe", with_profile(local("Opera Software\\Opera Stable"))),
            ("Opera GX", "opera.exe", with_profile(local("Opera Software\\Opera GX Stable"))),
            ("Yandex", "browser.exe", with_profile(local("Yandex\\YandexBrowser\\User Data"))),
            (
                "Firefox",
                "firefox.exe",
                subkeys(&local("Mozilla\\Firefox\\Profiles"))
                    .iter()
                    .map(|p| p.join("cache2"))
                    .filter(|k| k.is_dir())
                    .collect(),
            ),
        ],
        "app" => {
            let mut code = chromium(&roaming("Code"));
            code.extend(
                [roaming("Code\\CachedData"), roaming("Code\\CachedExtensionVSIXs")].into_iter().filter(|k| k.is_dir()),
            );
            vec![
                ("Discord", "Discord.exe", chromium(&roaming("discord"))),
                ("Discord Canary", "DiscordCanary.exe", chromium(&roaming("discordcanary"))),
                ("Discord PTB", "DiscordPTB.exe", chromium(&roaming("discordptb"))),
                ("Steam", "steamwebhelper.exe", with_profile(local("Steam\\htmlcache"))),
                (
                    "Epic Games",
                    "EpicGamesLauncher.exe",
                    subkeys(&local("EpicGamesLauncher\\Saved"))
                        .iter()
                        .filter(|k| k.file_name().is_some_and(|a| a.to_string_lossy().starts_with("webcache")))
                        .flat_map(|k| chromium(k))
                        .collect(),
                ),
                ("Slack", "slack.exe", chromium(&roaming("Slack"))),
                ("Visual Studio Code", "Code.exe", code),
                (
                    "Teams",
                    "ms-teams.exe",
                    with_profile(local("Packages\\MSTeams_8wekyb3d8bbwe\\LocalCache\\Microsoft\\MSTeams\\EBWebView")),
                ),
            ]
        }
        "shader" => {
            let var = |l: Vec<PathBuf>| l.into_iter().filter(|k| k.is_dir()).collect::<Vec<_>>();
            let local_low = folder(&FOLDERID_LocalAppDataLow);
            vec![
                ("DirectX", "", var(vec![local("D3DSCache")])),
                ("Steam", "steam.exe", crate::games::steam_shaders()),
                (
                    "NVIDIA",
                    "",
                    var(vec![
                        local("NVIDIA\\DXCache"),
                        local("NVIDIA\\GLCache"),
                        local_low.join("NVIDIA\\PerDriverVersion\\DXCache"),
                    ]),
                ),
                (
                    "AMD",
                    "",
                    var(vec![
                        local("AMD\\DxCache"),
                        local("AMD\\DxcCache"),
                        local("AMD\\GLCache"),
                        local("AMD\\VkCache"),
                    ]),
                ),
                ("Intel", "", var(vec![local_low.join("Intel\\ShaderCache")])),
            ]
        }
        _ => vec![],
    };
    l.retain(|x| !x.2.is_empty() && x.2.iter().all(|y| y.is_absolute()));
    l
}

pub fn old(m: &Metadata) -> bool {
    let limits = SystemTime::now() - Duration::from_secs(86400);
    m.modified().is_ok_and(|z| z < limits) && m.created().is_ok_and(|z| z < limits)
}

fn is_deletable(id: &str, name: &std::ffi::OsStr, m: &Metadata) -> bool {
    match id {
        "temp" | "wintemp" => old(m),
        "thumbs" => name.to_string_lossy().to_lowercase().starts_with("thumbcache_"),
        _ => true,
    }
}

fn junction(m: &Metadata) -> bool {
    m.file_attributes() & 0x400 != 0
}

type FileDone<'a> = &'a mut dyn FnMut(&DirEntry, &Metadata);
type FolderDone<'a> = &'a mut dyn FnMut(&Path, &Metadata);

pub fn walk(root: &Path, file: FileDone, folder_done: FolderDone) {
    walk_where(root, &|_| true, file, folder_done);
}
fn walk_free(root: &Path, file: FileDone, folder_done: FolderDone) {
    walk_where(root, &|y| !guard::holds(y), file, folder_done);
}
fn walk_where(root: &Path, enter: &dyn Fn(&Path) -> bool, file: FileDone, folder_done: FolderDone) {
    if !std::fs::symlink_metadata(root).is_ok_and(|m| m.is_dir() && !junction(&m)) || !enter(root) {
        return;
    }
    for f in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let Ok(m) = f.metadata() else { continue };
        if junction(&m) {
            continue;
        }
        if m.is_dir() {
            walk_where(&f.path(), enter, file, folder_done);
            folder_done(&f.path(), &m);
        } else {
            file(&f, &m);
        }
    }
}

pub fn folder_size(k: &Path) -> u64 {
    let mut t = 0;
    walk(k, &mut |_, m| t += m.len(), &mut |_, _| {});
    t
}

fn measure(id: &str, y: &Path) -> (u64, usize, Option<SystemTime>) {
    let (mut b, mut n, mut z) = (0, 0, None);
    let mut add = |name: &std::ffi::OsStr, m: &Metadata| {
        if is_deletable(id, name, m) {
            b += m.len();
            n += 1;
            z = z.max(m.modified().ok());
        }
    };
    match std::fs::symlink_metadata(y) {
        Ok(m) if m.is_file() && !junction(&m) => add(y.file_name().unwrap_or_default(), &m),
        Ok(m) if m.is_dir() => walk_free(y, &mut |f, m| add(&f.file_name(), m), &mut |_, _| {}),
        _ => {}
    }
    (b, n, z)
}

pub fn size(id: &str) -> u64 {
    paths(id).iter().map(|y| measure(id, y).0).sum()
}

pub fn content(id: &str) -> Vec<Part> {
    let gather = |name: &str, program: &'static str, paths: Vec<PathBuf>| {
        let mut p = Part { name: name.into(), program, folder: true, ..Default::default() };
        for y in &paths {
            let (b, n, z) = measure(id, y);
            (p.size, p.count, p.when) = (p.size + b, p.count + n, p.when.max(z));
        }
        p.paths = paths;
        p
    };
    let mut l: Vec<Part> = match id {
        "browser" | "app" | "shader" => {
            caches(id).into_iter().map(|(name, exe, y)| gather(name, exe, y)).filter(|p| p.count > 0).collect()
        }
        "trash" => paths(id).iter().flat_map(|k| trashed_items(k)).collect(),
        _ => {
            let mut l = vec![];
            for f in paths(id).iter().flat_map(|k| std::fs::read_dir(k).into_iter().flatten().flatten()) {
                let Ok(m) = f.metadata() else { continue };
                let name = f.file_name().to_string_lossy().into_owned();
                if junction(&m) || equal(&name, "desktop.ini") || guard::touches(&f.path()) {
                    continue;
                }
                let (size, count, when) = measure(id, &f.path());

                if count > 0 || id == "downloads" || m.is_dir() && is_deletable(id, &f.file_name(), &m) {
                    l.push(Part {
                        name,
                        paths: vec![f.path()],
                        size,
                        count,
                        when: when.or(m.modified().ok()),
                        folder: m.is_dir(),
                        program: "",
                    });
                }
            }
            l
        }
    };

    if matches!(id, "temp" | "dump" | "trash") {
        let (small, mut big): (Vec<_>, Vec<_>) = l.into_iter().partition(|p| p.size < 1 << 20);
        if small.len() > 1 {
            let mut t = Part { folder: true, ..Default::default() };
            for p in small {
                (t.size, t.count) = (t.size + p.size, t.count + p.count);
                t.paths.extend(p.paths);
            }
            big.sort_by_key(|p| std::cmp::Reverse(p.size));
            big.push(t);
            return big;
        }
        l = big;
        l.extend(small);
    }
    l.sort_by_key(|p| std::cmp::Reverse(p.size));
    l
}

#[cfg(feature = "selftest")]
pub fn bin_is_readable() -> bool {
    trash_bins().iter().any(|y| std::fs::read_dir(y).is_ok())
}

fn trashed_items(k: &Path) -> Vec<Part> {
    let mut l = vec![];
    for f in std::fs::read_dir(k).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let Some(last) = name.strip_prefix("$I") else { continue };
        let Ok(b) = std::fs::read(f.path()) else { continue };
        let Some(original) = trash_name(&b) else { continue };
        let content = k.join(format!("$R{last}"));
        let folder = content.is_dir();
        let (size, count, _) = measure("trash", &content);
        l.push(Part {
            name: original.rsplit('\\').next().unwrap_or(&original).into(),
            paths: vec![content],
            size,
            count,
            when: f.metadata().ok().and_then(|m| m.modified().ok()),
            folder,
            program: "",
        });
    }
    l
}
pub fn trash_name(b: &[u8]) -> Option<String> {
    let head = match b.first()? {
        1 => 24,
        2 => 28,
        _ => return None,
    };
    let g: Vec<u16> = b.get(head..)?.chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]])).collect();
    Some(narrow(&g)).filter(|s| !s.is_empty())
}

struct Ground(String);
impl Ground {
    fn new(k: &Path) -> Option<Ground> {
        let whole = std::fs::canonicalize(k).ok()?.to_string_lossy().to_lowercase();
        Some(Ground(format!("{}\\", whole.trim_end_matches('\\'))))
    }

    fn delete(&self, path: &Path) -> bool {
        let open = std::fs::OpenOptions::new()
            .access_mode((DELETE | FILE_READ_ATTRIBUTES).0)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
            .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
            .open(path);
        let Ok(f) = open else { return false };
        let h = HANDLE(f.as_raw_handle());
        let mut name = vec![0u16; 1024];
        let mut n = unsafe { GetFinalPathNameByHandleW(h, &mut name, FILE_NAME_NORMALIZED) } as usize;
        if n >= name.len() {
            name.resize(n + 1, 0);
            n = unsafe { GetFinalPathNameByHandleW(h, &mut name, FILE_NAME_NORMALIZED) } as usize;
        }
        if n == 0 || n >= name.len() {
            return false;
        }
        let name = narrow(&name[..n]);
        if !name.to_lowercase().starts_with(&self.0) || guard::holds_final(&name) {
            return false;
        }
        let flags = [
            FILE_DISPOSITION_FLAG_DELETE,
            FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
            FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
        ];
        let modern = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_INFO_EX_FLAGS(flags.iter().fold(0, |all, f| all | f.0)),
        };
        let older = FILE_DISPOSITION_INFO { DeleteFile: true };
        let set = |kind, info: *const c_void, size: usize| unsafe {
            SetFileInformationByHandle(h, kind, info, size as u32).is_ok()
        };
        set(FileDispositionInfoEx, &modern as *const _ as _, size_of_val(&modern))
            || set(FileDispositionInfo, &older as *const _ as _, size_of_val(&older))
    }
}

#[derive(Default, Clone, Copy)]
pub struct Deleted {
    pub bytes: u64,
    pub remaining: usize,
}

pub fn clear_out(k: &Path, fits: &dyn Fn(&DirEntry, &Metadata) -> bool) -> Deleted {
    let mut s = Deleted::default();
    let Some(ground) = Ground::new(k) else { return s };
    walk_free(
        k,
        &mut |f, m| {
            if fits(f, m) {
                if ground.delete(&f.path()) { s.bytes += m.len() } else { s.remaining += 1 }
            }
        },
        &mut |y, m| {
            if old(m) {
                ground.delete(y);
            }
        },
    );
    s
}

pub fn format_size(b: u64) -> String {
    if b >= 1 << 30 {
        lang::decimal(format!("{:.1} GB", b as f64 / (1u64 << 30) as f64))
    } else if b >= 1 << 20 {
        format!("{} MB", b >> 20)
    } else {
        format!("{} KB", b.div_ceil(1024))
    }
}

pub fn permitted(id: &str, y: &Path) -> bool {
    if !y.is_absolute() || y.components().any(|p| matches!(p, Component::ParentDir | Component::CurDir)) {
        return false;
    }
    caches(id).iter().any(|o| o.2.iter().any(|k| k == y)) || paths(id).iter().any(|k| y.parent() == Some(k))
}

pub fn delete_path(id: &str, y: &Path) -> Deleted {
    let Ok(m) = std::fs::symlink_metadata(y) else { return Deleted::default() };
    if guard::holds(y) {
        return Deleted::default();
    }
    let name = y.file_name().unwrap_or_default();
    let mut s = Deleted::default();
    let Some(ground) = y.parent().and_then(Ground::new) else { return s };
    if m.is_file() {
        if is_deletable(id, name, &m) {
            if ground.delete(y) { s.bytes = m.len() } else { s.remaining = 1 }
        }
    } else if m.is_dir() && !junction(&m) {
        s = if id == "trash" { empty_trash(y) } else { clear_out(y, &|f, m| is_deletable(id, &f.file_name(), m)) };

        if matches!(id, "temp" | "dump" | "trash") && (id != "temp" || old(&m)) {
            ground.delete(y);
        }
    }
    if id == "trash" && s.remaining == 0 {
        if let Some(last) = name.to_string_lossy().strip_prefix("$R") {
            ground.delete(&y.with_file_name(format!("$I{last}")));
        }
    }
    s
}
fn empty_trash(k: &Path) -> Deleted {
    let mut s = Deleted::default();
    let Some(ground) = Ground::new(k) else { return s };
    walk(k, &mut |f, m| if ground.delete(&f.path()) { s.bytes += m.len() } else { s.remaining += 1 }, &mut |y, _| {
        ground.delete(y);
    });
    s
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, folder: &Path) {
    let (inside, outside) = (folder.join("ground"), folder.join("outside"));
    std::fs::create_dir_all(inside.join("real")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(inside.join("real\\a.txt"), "a").unwrap();
    std::fs::write(outside.join("a.txt"), "a").unwrap();
    let link = inside.join("link");
    let made = crate::command::run(
        "cmd.exe",
        &format!("/c mklink /J \"{}\" \"{}\"", link.display(), outside.display()),
        20,
        None,
    );
    let ground = Ground::new(&inside).unwrap();
    r.check(
        link.join("a.txt").is_file() && !ground.delete(&link.join("a.txt")) && outside.join("a.txt").is_file(),
        format!("a file reached through a link is left alone: {made:?}"),
    );
    r.check(!ground.delete(&outside.join("a.txt")), "so is one outside the folder");
    let mut locked = std::fs::metadata(inside.join("real\\a.txt")).unwrap().permissions();
    locked.set_readonly(true);
    std::fs::set_permissions(inside.join("real\\a.txt"), locked).unwrap();
    r.check(!ground.delete(&inside.join("real")), "a folder that isn't empty stays");
    r.check(
        ground.delete(&inside.join("real\\a.txt")) && ground.delete(&inside.join("real")),
        "a read-only file and its empty folder are deleted",
    );
    let _ = std::fs::remove_dir(&link);

    let (system, own) = (["C:\\Windows".into(), "C:\\Users\\Me".into()], ["D:\\Files\\Documents".into()]);
    let fits = |y: &str| only_temporary(Path::new(y), &system, &own);
    let usual = ["C:\\Users\\Me\\AppData\\Local\\Temp", "C:\\Temp", "D:\\Files\\Temp"];
    r.check(usual.iter().all(|y| fits(y)), "a usual temporary folder is cleaned");
    let wrong = ["D:\\", "C:\\Windows", "C:\\Users", "D:\\Files", "D:\\Files\\Documents", "d:\\files\\documents\\tmp"];
    let open: Vec<_> = wrong.iter().filter(|y| fits(y)).collect();
    r.check(open.is_empty(), format!("one set to a drive, to Windows or to personal files isn't {open:?}"));
    r.check(paths("temp") == [std::env::temp_dir()], "the one of this PC is a usual one");
    r.check(all_known(&personal_folders()).is_ok(), "Windows tells where the personal folders are");
}

pub fn to_bin(l: &[PathBuf]) -> Res<()> {
    if let Some(y) = l.iter().find(|y| guard::touches(y)) {
        return Err(cf!("{0} is on your protection list, left alone", y.display()));
    }
    let mut g: Vec<u16> = vec![];
    for y in l {
        g.extend(wide(&y.to_string_lossy()));
        g.push(0);
    }
    g.push(0);
    let mut i = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(g.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING).0 as u16,
        ..Default::default()
    };
    let code = unsafe { SHFileOperationW(&mut i) };
    let standing = l.iter().filter(|y| y.exists()).count();
    match (code, standing) {
        (_, 0) => Ok(()),
        (_, n) => Err(cf!(
            "{0} file couldn't be deleted, another program may be using it.|{0} files couldn't be deleted, another program may be using them.",
            n
        )),
    }
}

pub fn delete(id: &str, l: &[Part], notify: Notify) {
    let Some(o) = locate(id) else { return notify('H', id, c!("Unknown cleanup")) };
    let key_id = format!("cleanup:{id}");
    notify('B', &key_id, &cf!("Cleaning: {0}", lang::translate(o.name)));
    if let Err(e) = all_known(&personal_folders()) {
        return notify('H', &key_id, &e);
    }
    let path: Vec<PathBuf> = l
        .iter()
        .filter(|p| p.program.is_empty() || !is_running(p.program))
        .flat_map(|p| p.paths.iter().cloned())
        .collect();
    if let Some(y) = path.iter().find(|y| !permitted(id, y)) {
        return notify('H', &key_id, &cf!("Unexpected location, left alone: {0}", y.display()));
    }
    let is_open: Vec<&str> =
        l.iter().filter(|p| !p.program.is_empty() && is_running(p.program)).map(|p| p.name.as_str()).collect();
    if o.kind == BucketKind::Personal {
        let t = l.iter().map(|p| p.size).sum();
        return match to_bin(&path) {
            Ok(()) => notify('T', &key_id, &cf!("{0} moved to the Recycle Bin", format_size(t))),
            Err(e) => notify('H', &key_id, &e),
        };
    }
    let mut s = Deleted::default();
    for y in &path {
        let b = delete_path(id, y);
        (s.bytes, s.remaining) = (s.bytes + b.bytes, s.remaining + b.remaining);
    }
    let skipped =
        if is_open.is_empty() { String::new() } else { cf!("{0} was skipped because it is open.", is_open.join(", ")) };
    if path.is_empty() && !is_open.is_empty() {
        return notify('H', &key_id, &skipped);
    }
    notify('T', &key_id, format!("{} {skipped}", result(s)).trim());
}

fn result(s: Deleted) -> String {
    match (s.bytes, s.remaining) {
        (0, 0) => String::new(),
        (b, 0) => cf!("{0} freed", format_size(b)),
        (b, n) => cf!("{0} freed, {1} files in use were left", format_size(b), n),
    }
}

pub fn perform(id: &str, notify: Notify) {
    let Some(o) = locate(id).filter(|o| o.kind == BucketKind::Single) else {
        return notify('H', id, c!("Unknown cleanup"));
    };
    let key_id = format!("cleanup:{id}");
    notify('B', &key_id, &cf!("Cleaning: {0}", lang::translate(o.name)));
    if let Err(e) = all_known(&personal_folders()) {
        return notify('H', &key_id, &e);
    }
    let r = match id {
        "components" => {
            command::required("dism.exe", "/Online /Cleanup-Image /StartComponentCleanup").map(|_| Deleted::default())
        }
        "do" => command::required(
            "powershell.exe",
            "-NoProfile -NonInteractive -Command \"Delete-DeliveryOptimizationCache -Force -ErrorAction Stop\"",
        )
        .map(|_| Deleted::default()),
        _ => {
            if id == "wu" {
                let _ = command::run("net.exe", "stop wuauserv /y", 60, None);
            }
            let mut t = Deleted::default();
            for y in paths(id) {
                let b = clear_out(&y, &|f, m| is_deletable(id, &f.file_name(), m));
                (t.bytes, t.remaining) = (t.bytes + b.bytes, t.remaining + b.remaining);
            }
            Ok(t)
        }
    };
    match r {
        Ok(s) => notify('T', &key_id, &result(s)),
        Err(e) => notify('H', &key_id, &e),
    }
}
