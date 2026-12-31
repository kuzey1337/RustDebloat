use crate::common::{Res, error};
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PCWSTR, PWSTR};

pub const SZ: u32 = 1;
pub const EXPAND_SZ: u32 = 2;
pub const BINARY: u32 = 3;
pub const DWORD: u32 = 4;
pub const MULTI_SZ: u32 = 7;
pub const LARGE: u32 = 11;

#[derive(Clone, Debug, PartialEq)]
pub struct RegValue {
    pub reg_type: u32,
    pub bytes: Vec<u8>,
}

fn char_bytes(h: impl Iterator<Item = u16>) -> Vec<u8> {
    h.flat_map(u16::to_le_bytes).collect()
}

impl RegValue {
    pub fn dword(n: u32) -> Self {
        RegValue { reg_type: DWORD, bytes: n.to_le_bytes().to_vec() }
    }
    pub fn qword(n: u64) -> Self {
        RegValue { reg_type: LARGE, bytes: n.to_le_bytes().to_vec() }
    }
    pub fn string(reg_type: u32, s: &str) -> Self {
        RegValue { reg_type, bytes: char_bytes(s.encode_utf16().chain([0])) }
    }
    pub fn multi(l: &[String]) -> Self {
        let mut bytes: Vec<u8> = l.iter().flat_map(|s| char_bytes(s.encode_utf16().chain([0]))).collect();
        bytes.extend([0, 0]);
        RegValue { reg_type: MULTI_SZ, bytes }
    }

    pub fn n(&self) -> Option<u32> {
        if self.reg_type != DWORD {
            return None;
        }
        Some(u32::from_le_bytes(self.bytes.as_slice().try_into().ok()?))
    }
    pub fn n64(&self) -> Option<u64> {
        if self.reg_type != LARGE {
            return None;
        }
        Some(u64::from_le_bytes(self.bytes.as_slice().try_into().ok()?))
    }
    fn letters(&self) -> Vec<u16> {
        self.bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
    }
    pub fn s(&self) -> Option<String> {
        if self.reg_type != SZ && self.reg_type != EXPAND_SZ {
            return None;
        }
        let mut h = self.letters();
        while h.last() == Some(&0) {
            h.pop();
        }
        Some(String::from_utf16_lossy(&h))
    }
    pub fn rows(&self) -> Vec<String> {
        let mut l: Vec<String> = self.letters().split(|c| *c == 0).map(String::from_utf16_lossy).collect();
        for _ in 0..2 {
            if l.last().is_some_and(|s| s.is_empty()) {
                l.pop();
            }
        }
        l
    }
}

pub struct Key {
    h: HKEY,
    g: REG_SAM_FLAGS,
    close: bool,
}

impl Drop for Key {
    fn drop(&mut self) {
        if self.close {
            unsafe {
                let _ = RegCloseKey(self.h);
            }
        }
    }
}

fn absent(e: WIN32_ERROR) -> bool {
    e == ERROR_FILE_NOT_FOUND || e == ERROR_PATH_NOT_FOUND
}
fn result(e: WIN32_ERROR) -> Res<()> {
    if e.is_ok() { Ok(()) } else { Err(error(e.0)) }
}

impl Key {
    fn root(h: HKEY, g: REG_SAM_FLAGS) -> Self {
        Key { h, g, close: false }
    }
    pub fn hklm() -> Self {
        Self::root(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY)
    }
    pub fn hklm32() -> Self {
        Self::root(HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY)
    }
    pub fn hkcu() -> Self {
        Self::root(HKEY_CURRENT_USER, KEY_WOW64_64KEY)
    }
    pub fn hku() -> Self {
        Self::root(HKEY_USERS, KEY_WOW64_64KEY)
    }

    fn open_access(&self, path: &str, y: REG_SAM_FLAGS) -> Res<Option<Key>> {
        let mut h = HKEY::default();
        let e = unsafe { RegOpenKeyExW(self.h, &HSTRING::from(path), None, y | self.g, &mut h) };
        if e.is_ok() {
            return Ok(Some(Key { h, g: self.g, close: true }));
        }
        if absent(e) {
            return Ok(None);
        }
        Err(format!("{path}: {}", error(e.0)))
    }
    pub fn open(&self, path: &str) -> Res<Option<Key>> {
        self.open_access(path, KEY_READ)
    }
    pub fn open_write(&self, path: &str) -> Res<Option<Key>> {
        self.open_access(path, KEY_READ | KEY_WRITE)
    }

    pub fn look(&self, path: &str) -> Option<Key> {
        self.open(path).ok().flatten()
    }

    pub fn make(&self, path: &str) -> Res<Key> {
        let mut h = HKEY::default();
        let e = unsafe {
            RegCreateKeyExW(
                self.h,
                &HSTRING::from(path),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE | self.g,
                None,
                &mut h,
                None,
            )
        };
        if e.is_ok() { Ok(Key { h, g: self.g, close: true }) } else { Err(format!("{path}: {}", error(e.0))) }
    }

    pub fn value(&self, name: &str) -> Res<Option<RegValue>> {
        let name = HSTRING::from(name);
        loop {
            let (mut t, mut n) = (REG_VALUE_TYPE(0), 0u32);
            let e = unsafe { RegQueryValueExW(self.h, &name, None, Some(&mut t), None, Some(&mut n)) };
            if absent(e) {
                return Ok(None);
            }
            result(e)?;
            let mut b = vec![0u8; n as usize + 2];
            n = b.len() as u32;
            let e = unsafe { RegQueryValueExW(self.h, &name, None, Some(&mut t), Some(b.as_mut_ptr()), Some(&mut n)) };
            if e == ERROR_MORE_DATA {
                continue;
            }
            if absent(e) {
                return Ok(None);
            }
            result(e)?;
            b.truncate(n as usize);
            return Ok(Some(RegValue { reg_type: t.0, bytes: b }));
        }
    }
    pub fn n(&self, name: &str) -> Option<u32> {
        self.value(name).ok().flatten()?.n()
    }
    pub fn s(&self, name: &str) -> Option<String> {
        self.value(name).ok().flatten()?.s()
    }

    pub fn write(&self, name: &str, d: &RegValue) -> Res<()> {
        let guarded = [&d.bytes[..], &[1, 1]].concat();
        let bytes = &guarded[..d.bytes.len()];
        result(unsafe { RegSetValueExW(self.h, &HSTRING::from(name), None, REG_VALUE_TYPE(d.reg_type), Some(bytes)) })
    }
    pub fn delete_value(&self, name: &str) -> Res<()> {
        let e = unsafe { RegDeleteValueW(self.h, &HSTRING::from(name)) };
        if absent(e) { Ok(()) } else { result(e) }
    }

    pub fn delete_subkey(&self, path: &str) -> Res<()> {
        let e = unsafe { RegDeleteKeyExW(self.h, &HSTRING::from(path), self.g.0, None) };
        if absent(e) { Ok(()) } else { result(e) }
    }

    pub fn delete_branch(&self, path: &str) -> Res<()> {
        let (top, name) = path.rsplit_once('\\').ok_or("missing key path")?;
        if name.is_empty() {
            return Err("missing key path".into());
        }
        let Some(k) = self.open_write(top)? else { return Ok(()) };
        let e = unsafe { RegDeleteTreeW(k.h, &HSTRING::from(name)) };
        if absent(e) { Ok(()) } else { result(e) }
    }
    #[cfg(feature = "selftest")]
    pub fn delete_tree(&self, path: &str) {
        unsafe {
            let _ = RegDeleteTreeW(self.h, &HSTRING::from(path));
        }
    }

    pub fn subkeys(&self) -> Vec<String> {
        let mut l = vec![];
        let mut b = [0u16; 260];
        loop {
            let mut n = b.len() as u32;
            let e = unsafe {
                RegEnumKeyExW(self.h, l.len() as u32, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None)
            };
            if e.is_err() {
                return l;
            }
            l.push(String::from_utf16_lossy(&b[..n as usize]));
        }
    }
    pub fn names(&self) -> Vec<String> {
        let mut l = vec![];
        let mut b = vec![0u16; 16384];
        loop {
            let mut n = b.len() as u32;
            let e = unsafe {
                RegEnumValueW(self.h, l.len() as u32, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None)
            };
            if e.is_err() {
                return l;
            }
            l.push(String::from_utf16_lossy(&b[..n as usize]));
        }
    }
    pub fn is_blank(&self) -> bool {
        let (mut a, mut d) = (0u32, 0u32);
        let e = unsafe {
            RegQueryInfoKeyW(self.h, None, None, None, Some(&mut a), None, None, Some(&mut d), None, None, None, None)
        };
        e.is_ok() && a == 0 && d == 0
    }
}
