use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHash,
    BCryptHashData,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_NO_BUFFERING, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::IOCTL_STORAGE_CHECK_VERIFY2;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR};

pub type Res<T> = Result<T, String>;

pub type Notify<'a> = &'a mut dyn FnMut(char, &str, &str);

pub fn narrow(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub fn error(code: u32) -> String {
    let m = std::io::Error::from_raw_os_error(code as i32).to_string();
    m.split(" (os error").next().unwrap_or("").to_string()
}
pub fn io_error(e: std::io::Error) -> String {
    match e.raw_os_error() {
        Some(k) => error(k as u32),
        None => e.to_string(),
    }
}

pub fn folder(id: &GUID) -> PathBuf {
    unsafe {
        let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) else { return PathBuf::new() };
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        PathBuf::from(s)
    }
}
pub fn system32() -> PathBuf {
    folder(&FOLDERID_System)
}

pub fn exe_path() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn timestamp() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
}

pub fn new_number() -> Res<String> {
    unsafe { CoCreateGuid() }.map(|g| format!("{:032x}", g.to_u128())).map_err(|e| e.message())
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}
pub fn hex_decode(s: &str) -> Res<Vec<u8>> {
    if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("Bad hex value: {s}"));
    }
    Ok((0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect())
}

pub fn sha256(b: &[u8]) -> Res<String> {
    let mut o = [0u8; 32];
    let r = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, b, &mut o) };
    if r.is_err() {
        return Err("Could not compute SHA-256".into());
    }
    Ok(hex(&o))
}

pub fn sha256_file(path: &Path) -> Res<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(io_error)?;
    let (mut hash, mut block, mut o) = (BCRYPT_HASH_HANDLE::default(), vec![0u8; 1 << 20], [0u8; 32]);
    unsafe {
        let mut fine = BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0).is_ok();
        while fine {
            match file.read(&mut block) {
                Ok(0) => break,
                Ok(n) => fine = BCryptHashData(hash, &block[..n], 0).is_ok(),
                Err(_) => fine = false,
            }
        }
        fine = fine && BCryptFinishHash(hash, &mut o, 0).is_ok();
        let _ = BCryptDestroyHash(hash);
        if fine { Ok(hex(&o)) } else { Err("Could not compute SHA-256".into()) }
    }
}

pub fn sid() -> String {
    static S: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    S.get_or_init(|| unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
            return String::new();
        }
        let mut b = [0u64; 32];
        let mut n = 0;
        let r = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr() as *mut _), 256, &mut n);
        let _ = CloseHandle(t);
        if r.is_err() {
            return String::new();
        }
        sid_string((*(b.as_ptr() as *const TOKEN_USER)).User.Sid)
    })
    .clone()
}
pub fn sid_string(s: windows::Win32::Security::PSID) -> String {
    unsafe {
        let mut p = PWSTR::null();
        if ConvertSidToStringSidW(s, &mut p).is_err() {
            return String::new();
        }
        let r = p.to_string().unwrap_or_default();
        let _ = LocalFree(Some(HLOCAL(p.0 as *mut _)));
        r
    }
}

pub fn expand_env(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let h = HSTRING::from(s);
    unsafe {
        let n = ExpandEnvironmentStringsW(&h, None);
        let mut b = vec![0u16; n as usize + 1];
        if ExpandEnvironmentStringsW(&h, Some(&mut b)) == 0 {
            return s.to_string();
        }
        narrow(&b)
    }
}

pub fn oem(b: &[u8]) -> String {
    if b.is_ascii() {
        return String::from_utf8_lossy(b).into_owned();
    }
    unsafe {
        let n = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None);
        let mut o = vec![0u16; n.max(0) as usize];
        MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut o));
        String::from_utf16_lossy(&o)
    }
}

pub fn sort_by_name(a: &str, b: &str) -> std::cmp::Ordering {
    let r = unsafe { CompareStringEx(PCWSTR::null(), NORM_IGNORECASE, &wide(a), &wide(b), None, None, None) };
    r.0.cmp(&2)
}

fn split_accents(s: &str) -> Option<String> {
    let from: Vec<u16> = s.encode_utf16().collect();
    let mut out = vec![0u16; from.len() * 4 + 4];
    let n = unsafe { FoldStringW(MAP_COMPOSITE, &from, Some(&mut out)) };
    (n > 0).then(|| String::from_utf16_lossy(&out[..n as usize]))
}

pub fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let s = split_accents(s).unwrap_or(s.into());
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ı' => out.push('i'),
            'đ' => out.push('d'),
            'ł' => out.push('l'),
            'ø' => out.push('o'),
            'ə' => out.push('e'),
            'ß' => out.push_str("ss"),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            '\u{300}'..='\u{36f}' => {}
            c => out.push(c),
        }
    }
    out
}

pub fn equal(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
}

pub fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(work()));
    rx.recv_timeout(limit).ok()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Reply {
    Fine,
    Unknown,
    Damaged,
    Gone,
}

fn is_lost(code: u32) -> bool {
    let lost =
        [ERROR_NO_SUCH_DEVICE, ERROR_DEVICE_NOT_CONNECTED, ERROR_DEVICE_REMOVED, ERROR_NOT_READY, ERROR_DEV_NOT_EXIST];
    lost.contains(&WIN32_ERROR(code))
}

fn has_left(drive: &str) -> bool {
    let name = HSTRING::from(format!("\\\\.\\{drive}"));
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
    unsafe {
        let Ok(h) = CreateFileW(&name, 0, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else {
            return false;
        };
        let asked = DeviceIoControl(h, IOCTL_STORAGE_CHECK_VERIFY2, None, 0, None, 0, None, None);
        let _ = CloseHandle(h);
        asked.is_err_and(|e| is_lost(e.code().0 as u32 & 0xFFFF))
    }
}

fn first_page(path: &Path) -> Reply {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    #[repr(align(4096))]
    struct Page([u8; 4096]);
    let mut page = Page([0; 4096]);
    let opened = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_NO_BUFFERING.0).open(path);
    match opened.and_then(|mut f| f.read(&mut page.0)) {
        Ok(_) => Reply::Fine,
        Err(e) => match WIN32_ERROR(e.raw_os_error().unwrap_or(0) as u32) {
            WIN32_ERROR(n) if is_lost(n) => Reply::Gone,
            ERROR_IO_DEVICE | ERROR_CRC | ERROR_GEN_FAILURE => Reply::Damaged,
            _ => Reply::Unknown,
        },
    }
}

pub fn answers(file: &Path) -> bool {
    static DRIVES: Mutex<Vec<(String, Instant, bool)>> = Mutex::new(vec![]);
    let Some(Component::Prefix(drive)) = file.components().next() else { return true };
    let drive = match drive.kind() {
        Prefix::Disk(c) | Prefix::VerbatimDisk(c) => format!("{}:", c.to_ascii_lowercase() as char),
        _ => drive.as_os_str().to_string_lossy().to_lowercase(),
    };
    if std::env::var("SystemDrive").is_ok_and(|s| equal(&s, &drive)) {
        return true;
    }
    #[cfg(feature = "selftest")]
    if std::env::var("RUSTDEBLOAT_TEST_GONE").is_ok_and(|g| equal(&g, &drive)) {
        return false;
    }
    let recent = |x: &&(String, Instant, bool)| x.0 == drive && x.1.elapsed() < Duration::from_secs(60);
    if let Some(known) = DRIVES.lock().unwrap().iter().find(recent) {
        return known.2;
    }
    let (path, name) = (file.to_path_buf(), drive.clone());
    let ask = move || if has_left(&name) { Reply::Gone } else { first_page(&path) };
    let reply = within(Duration::from_secs(8), ask).unwrap_or(Reply::Gone);
    if matches!(reply, Reply::Fine | Reply::Gone) {
        let mut l = DRIVES.lock().unwrap();
        l.retain(|x| x.0 != drive);
        l.push((drive, Instant::now(), reply == Reply::Fine));
    }
    matches!(reply, Reply::Fine | Reply::Unknown)
}

pub fn is_file(path: &str) -> bool {
    answers(Path::new(path)) && Path::new(path).is_file()
}

pub fn is_folder(path: &Path) -> bool {
    answers(path) && path.is_dir()
}

pub fn is_missing(path: &str) -> bool {
    answers(Path::new(path)) && std::fs::symlink_metadata(path).is_err()
}

pub fn com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let slow = within(Duration::from_millis(60), || std::thread::sleep(Duration::from_secs(2)));
    r.check(
        slow.is_none() && within(Duration::from_secs(2), || 7) == Some(7),
        "work that never ends is given up after a while",
    );
    let file = system32().join("notepad.exe");
    let missing = system32().join("rustdebloat-no-such-file.exe");
    r.check(
        first_page(&file) == Reply::Fine && first_page(&missing) == Reply::Unknown && answers(&file),
        "a drive that works is told apart from a file that is missing",
    );
    let before = std::env::var("RUSTDEBLOAT_TEST_GONE").unwrap_or_default();
    unsafe { std::env::set_var("RUSTDEBLOAT_TEST_GONE", "q:") };
    r.check(
        !answers(Path::new("Q:\\a.exe"))
            && !is_file("Q:\\a.exe")
            && !is_folder(Path::new("\\\\?\\Q:\\a"))
            && !is_missing("Q:\\a.exe")
            && is_missing("C:\\no-such.exe"),
        "nothing is said about files on a drive that doesn't answer",
    );
    unsafe { std::env::set_var("RUSTDEBLOAT_TEST_GONE", before) };
    let begun = Instant::now();
    r.check(
        !has_left(&std::env::var("SystemDrive").unwrap()) && !has_left("q:") && begun.elapsed().as_millis() < 500,
        "asking a drive whether it is there reads nothing from it",
    );
    let drives: Vec<String> = ('D'..='Z').map(|c| format!("{c}:\\")).filter(|d| Path::new(d).is_dir()).collect();
    r.write(format!("  other drives here: {}", drives.join(" ")));
}
