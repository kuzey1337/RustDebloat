use std::path::PathBuf;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHash,
    BCryptHashData,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Com::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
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

pub fn sha256_file(path: &std::path::Path) -> Res<String> {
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

pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ı' | 'î' | 'ï' | 'í' | 'ì' => out.push('i'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'ğ' => out.push('g'),
            'ş' | 'š' | 'ś' => out.push('s'),
            'ö' | 'ô' | 'ó' | 'ò' | 'õ' | 'ø' => out.push('o'),
            'ü' | 'û' | 'ú' | 'ù' => out.push('u'),
            'â' | 'à' | 'á' | 'ä' | 'ã' | 'å' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'ñ' => out.push('n'),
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

pub fn com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}
