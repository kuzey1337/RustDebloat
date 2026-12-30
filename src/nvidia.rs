use crate::common::*;
use crate::{c, cf};
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{s, w};

const INITIALIZE: u32 = 0x0150_e828;
const CREATE_SESSION: u32 = 0x0694_d52e;
const DESTROY_SESSION: u32 = 0xdad9_cff8;
const LOAD_SETTINGS: u32 = 0x375d_bd6b;
const SAVE_SETTINGS: u32 = 0xfcbc_7e14;
const BASE_PROFILE: u32 = 0xda84_66a0;
const GET_SETTING: u32 = 0x73bf_8338;
const SET_SETTING: u32 = 0x577d_d202;
const RESTORE_DEFAULT: u32 = 0x53f0_381e;

const SETTING_NOT_FOUND: i32 = -160;
const INVALID_USER_PRIVILEGE: i32 = -137;

const REFRESH_CAP: &str = "$HZ";

type Status = i32;
type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Binary {
    length: u32,
    data: [u8; 4096],
}
#[repr(C)]
#[derive(Clone, Copy)]
union Content {
    number: u32,
    text: [u16; 2048],
    binary: Binary,
}
#[repr(C)]
struct Setting {
    version: u32,
    name: [u16; 2048],
    id: u32,
    kind: u32,
    location: u32,
    predefined_now: u32,
    predefined_valid: u32,
    predefined: Content,
    current: Content,
}
const SETTING_VERSION: u32 = size_of::<Setting>() as u32 | 1 << 16;

impl Setting {
    fn blank(id: u32) -> Box<Setting> {
        let mut s: Box<Setting> = unsafe { Box::new(std::mem::zeroed()) };
        (s.version, s.id) = (SETTING_VERSION, id);
        s
    }
}

fn function(id: u32) -> Option<*const c_void> {
    type Query = unsafe extern "C" fn(u32) -> *const c_void;
    static QUERY: OnceLock<Option<Query>> = OnceLock::new();
    let query = (*QUERY.get_or_init(|| unsafe {
        let library = LoadLibraryExW(w!("nvapi64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let address = GetProcAddress(library, s!("nvapi_QueryInterface"))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(address))
    }))?;
    Some(unsafe { query(id) }).filter(|p| !p.is_null())
}

macro_rules! call {
    ($id:expr $(, $a:expr => $t:ty)*) => {
        match function($id) {
            Some(p) => unsafe {
                std::mem::transmute::<*const c_void, unsafe extern "C" fn($($t),*) -> Status>(p)($($a),*)
            },
            None => -3,
        }
    };
}

fn accept(status: Status) -> Res<()> {
    match status {
        0 => Ok(()),
        INVALID_USER_PRIVILEGE => Err(c!("The NVIDIA driver wants administrator rights for this.").into()),
        n => Err(cf!("The NVIDIA driver refused the change (code {0}).", n)),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Value {
    n: u32,
    own: bool,
}

struct Session {
    session: Handle,
    profile: Handle,
}
unsafe impl Send for Session {}
impl Drop for Session {
    fn drop(&mut self) {
        call!(DESTROY_SESSION, self.session => Handle);
    }
}

pub fn present() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| function(INITIALIZE).is_some() && call!(INITIALIZE) == 0)
}

impl Session {
    fn open() -> Res<Session> {
        if !present() {
            return Err(c!("There is no NVIDIA driver on this PC.").into());
        }
        let mut s = Session { session: std::ptr::null_mut(), profile: std::ptr::null_mut() };
        accept(call!(CREATE_SESSION, &mut s.session => *mut Handle))?;
        accept(call!(LOAD_SETTINGS, s.session => Handle))?;
        accept(call!(BASE_PROFILE, s.session => Handle, &mut s.profile => *mut Handle))?;
        Ok(s)
    }

    fn read(&self, id: u32) -> Res<Option<Value>> {
        let mut b = Setting::blank(id);
        match call!(GET_SETTING, self.session => Handle, self.profile => Handle, id => u32, &mut *b => *mut Setting) {
            SETTING_NOT_FOUND => Ok(None),
            0 if b.kind == 0 => {
                Ok(Some(Value { n: unsafe { b.current.number }, own: b.location == 0 && b.predefined_now == 0 }))
            }
            0 => Ok(None),
            n => accept(n).map(|_| None),
        }
    }

    fn write(&self, id: u32, n: u32) -> Res<()> {
        let mut b = Setting::blank(id);
        b.current.number = n;
        accept(call!(SET_SETTING, self.session => Handle, self.profile => Handle, &mut *b => *mut Setting))
    }

    fn reset(&self, id: u32) -> Res<()> {
        match call!(RESTORE_DEFAULT, self.session => Handle, self.profile => Handle, id => u32) {
            SETTING_NOT_FOUND => Ok(()),
            n => accept(n),
        }
    }

    fn is_standard(&self, id: u32) -> Res<bool> {
        let Some(now) = self.read(id)?.filter(|v| v.own) else { return Ok(true) };
        self.reset(id)?;
        let standard = self.read(id);
        self.write(id, now.n)?;
        Ok(standard?.is_none_or(|v| v.n == now.n))
    }

    fn keep(&self) -> Res<()> {
        accept(call!(SAVE_SETTINGS, self.session => Handle))
    }
}

pub fn parse(id: &str, value: &str) -> Res<(u32, u32)> {
    let number = |s: &str| match s.strip_prefix("0x") {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    };
    let value = if value == REFRESH_CAP { Some(frame_cap(refresh_rate())) } else { number(value) };
    number(id).zip(value).ok_or_else(|| format!("Bad NVIDIA setting: {id} {value:?}"))
}

fn refresh_rate() -> u32 {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let read = unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut m) }.as_bool();
    if read && m.dmDisplayFrequency > 1 { m.dmDisplayFrequency } else { 60 }
}

fn frame_cap(hz: u32) -> u32 {
    hz.saturating_sub((hz * hz).div_ceil(3600).max(2)).max(30)
}

static READER: Mutex<Option<Session>> = Mutex::new(None);

pub fn refresh() {
    *READER.lock().unwrap() = None;
}
fn ask<T>(question: impl Fn(&Session) -> Res<T>) -> Res<T> {
    let mut reader = READER.lock().unwrap();
    if reader.is_none() {
        *reader = Some(Session::open()?);
    }
    question(reader.as_ref().unwrap())
}
fn current(id: u32) -> Res<Option<Value>> {
    ask(|s| s.read(id))
}

pub fn value(id: u32) -> Res<Option<u32>> {
    if !present() {
        return Ok(None);
    }
    Ok(current(id)?.map(|v| v.n))
}

pub fn is_standard(id: u32) -> Res<Option<bool>> {
    if !present() {
        return Ok(None);
    }
    ask(|s| s.is_standard(id)).map(Some)
}

pub fn save(id: u32) -> Res<Option<u32>> {
    Ok(current(id)?.filter(|v| v.own).map(|v| v.n))
}

pub fn set(id: u32, n: u32) -> Res<()> {
    let s = Session::open()?;
    s.write(id, n)?;
    s.keep()?;
    refresh();
    Ok(())
}

pub fn restore(id: u32, old: Option<u32>) -> Res<()> {
    let s = Session::open()?;
    match old {
        Some(n) => s.write(id, n)?,
        None => s.reset(id)?,
    }
    s.keep()?;
    refresh();
    Ok(())
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    r.check(
        [(60, 58), (144, 138), (165, 157), (240, 224), (360, 324)].iter().all(|(hz, cap)| frame_cap(*hz) == *cap),
        "the frame cap stays under the refresh rate",
    );
    if !present() {
        return r.write("  no NVIDIA driver, skipped");
    }
    let started = std::time::Instant::now();
    let s = match Session::open() {
        Ok(s) => s,
        Err(e) => return r.check(false, format!("a driver session opens: {e}")),
    };
    let catalog = crate::engine::Catalog::load().unwrap();
    let ops: Vec<_> = catalog
        .settings
        .iter()
        .flat_map(|a| &a.ops)
        .filter(|i| i.kind == crate::engine::Kind::Nvidia)
        .map(|i| (parse(&i.name, "0").unwrap().0, i.value.n(), &i.raw))
        .collect();
    let ids: std::collections::BTreeSet<u32> = ops.iter().map(|x| x.0).collect();
    let list: Vec<String> = ids
        .iter()
        .map(|id| match s.read(*id) {
            Ok(Some(v)) => format!("{id:08x}={:x}{}", v.n, if v.own { " own" } else { "" }),
            other => format!("{id:08x}={other:?}"),
        })
        .collect();
    r.write(format!("  {} ms, refresh rate {}, {}", started.elapsed().as_millis(), refresh_rate(), list.join(", ")));
    r.check(ids.iter().all(|id| s.read(*id).is_ok()), "the driver understands the request format");
    let saved: Vec<_> = ids.iter().map(|id| s.read(*id).unwrap()).collect();
    for (id, n, raw) in ops {
        if let Some(n) = n {
            let done = s.write(id, n);
            let now = s.read(id).unwrap();
            r.check(
                done.is_ok() && now.is_some_and(|v| v.n == n),
                format!("the driver accepts {raw} in memory {done:?} {now:x?}"),
            );
        }
        let done = s.reset(id);
        let now = s.read(id).unwrap();
        r.check(done.is_ok() && !now.is_some_and(|v| v.own), format!("{raw} returns to its default {now:x?}"));
        let same = now.is_none_or(|v| s.write(id, v.n).is_ok() && s.read(id).unwrap().is_some_and(|v| v.own));
        r.check(same && s.is_standard(id) == Ok(true), "a default written by hand counts as the default");
        let other = n.filter(|n| now.is_some_and(|v| v.n != *n));
        if let Some(n) = other {
            s.write(id, n).unwrap();
            let kept = s.is_standard(id) == Ok(false) && s.read(id).unwrap().is_some_and(|v| v.n == n);
            r.check(kept, "another value doesn't, and asking leaves it alone");
        }
    }
    drop(s);
    let s = Session::open().unwrap();
    r.check(ids.iter().map(|id| s.read(*id).unwrap()).eq(saved), "nothing was saved to the driver");
}
