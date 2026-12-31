use crate::common::*;
use crate::{c, command, insight};
use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::sync::{Mutex, OnceLock};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{HSTRING, PCSTR};

const NAMES: [(&str, &[&str]); 2] = [
    ("amd", &["antilag", "chill", "sync", "vsync", "anisotropic", "tessellation"]),
    ("intel", &["latency", "vsync", "filter", "anisotropic"]),
];
const MAKERS: [(&str, &str, &str); 2] = [("amd", "1002", "amdadlx64.dll"), ("intel", "8086", "ControlLib.dll")];

pub fn known(maker: &str, name: &str) -> bool {
    NAMES.iter().any(|n| n.0 == maker && n.1.contains(&name))
}

pub fn normal(maker: &str, name: &str) -> u32 {
    (name == "vsync" || maker == "intel" && name == "filter") as u32
}

pub fn present(maker: &str) -> bool {
    static FOUND: OnceLock<Vec<&'static str>> = OnceLock::new();
    let look = || {
        let cards = insight::graphics();
        let fits = |m: &&(&str, &str, &str)| cards.iter().any(|c| c == m.1) && system32().join(m.2).is_file();
        MAKERS.iter().filter(fits).map(|m| m.0).collect()
    };
    FOUND.get_or_init(look).contains(&maker)
}

type Values = HashMap<String, u32>;
static READ: Mutex<Option<HashMap<String, Values>>> = Mutex::new(None);

pub fn refresh() {
    *READ.lock().unwrap() = None;
}

fn child(arg: &str) -> Res<String> {
    let (code, output) = command::run(&exe_path(), &format!("--display {arg}"), 20, None)?;
    match code {
        0 => Ok(output),
        _ if output.is_empty() => Err(c!("The graphics driver didn't answer.").into()),
        _ => Err(output),
    }
}

fn parsed(output: &str) -> Values {
    let row = |s: &str| s.split_once('=').and_then(|(k, v)| Some((k.to_string(), v.trim().parse().ok()?)));
    output.lines().filter_map(row).collect()
}

pub fn value(maker: &str, name: &str) -> Res<Option<u32>> {
    if !present(maker) {
        return Ok(None);
    }
    let mut read = READ.lock().unwrap();
    let all = read.get_or_insert_default();
    if !all.contains_key(maker) {
        all.insert(maker.into(), child(&format!("read {maker}")).map(|o| parsed(&o)).unwrap_or_default());
    }
    Ok(all[maker].get(name).copied())
}

pub fn set(maker: &str, name: &str, n: u32) -> Res<()> {
    let done = child(&format!("write {maker} {name} {n}"));
    refresh();
    done.map(|_| ())
}

pub fn answer(a: &[String]) -> i32 {
    let word = |n: usize| a.get(n).map(String::as_str).unwrap_or_default();
    let (step, maker, name) = (word(1), word(2), word(3));
    let done = match (step, maker) {
        ("read", "amd") => Amd::open().map(|d| d.read()),
        ("read", "intel") => Intel::open().map(|d| d.read()),
        ("write", _) if known(maker, name) => match word(4).parse() {
            Ok(n) if maker == "amd" => Amd::open().and_then(|d| d.write(name, n)).map(|_| vec![]),
            Ok(n) => Intel::open().and_then(|d| d.write(name, n)).map(|_| vec![]),
            Err(_) => return 2,
        },
        _ => return 2,
    };
    match done {
        Ok(l) => {
            for (name, n) in l {
                println!("{name}={n}");
            }
            0
        }
        Err(e) => {
            println!("{e}");
            1
        }
    }
}

fn refused(code: i32) -> String {
    crate::cf!("The graphics driver refused the change (code {0}).", code)
}

fn library(name: &str) -> Res<windows::Win32::Foundation::HMODULE> {
    unsafe { LoadLibraryExW(&HSTRING::from(name), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.map_err(|e| e.message())
}

macro_rules! export {
    ($library:expr, $name:literal, $t:ty) => {
        unsafe {
            let name = PCSTR(concat!($name, "\0").as_ptr());
            let address = GetProcAddress($library, name).ok_or_else(|| format!("{} is missing", $name))?;
            std::mem::transmute::<unsafe extern "system" fn() -> isize, $t>(address)
        }
    };
}

type This = *mut c_void;

macro_rules! method {
    ($this:expr, $slot:expr $(, $a:expr => $t:ty)*) => {
        unsafe {
            let table = *($this as *const *const *const c_void);
            std::mem::transmute::<*const c_void, unsafe extern "system" fn(This $(, $t)*) -> i32>(*table.add($slot))($this $(, $a)*)
        }
    };
}

fn fine(code: i32) -> Res<()> {
    if (0..=2).contains(&code) { Ok(()) } else { Err(refused(code)) }
}

struct Part(This);
impl Drop for Part {
    fn drop(&mut self) {
        method!(self.0, 1);
    }
}
impl Part {
    fn flag(&self, slot: usize) -> Res<bool> {
        let mut b = 0u8;
        fine(method!(self.0, slot, &mut b => *mut u8))?;
        Ok(b != 0)
    }
    fn number(&self, slot: usize) -> Res<u32> {
        let mut n = 0i32;
        fine(method!(self.0, slot, &mut n => *mut i32))?;
        Ok(n as u32)
    }
    fn give(&self, slot: usize, n: u32) -> Res<()> {
        fine(method!(self.0, slot, n as i32 => i32))
    }
    fn turn(&self, slot: usize, on: bool) -> Res<()> {
        fine(method!(self.0, slot, on as u8 => u8))
    }
    fn inside(&self, slot: usize) -> Res<Part> {
        let mut p: This = std::ptr::null_mut();
        fine(method!(self.0, slot, &mut p => *mut This))?;
        if p.is_null() { Err(refused(3)) } else { Ok(Part(p)) }
    }
}

const SUPPORTED: usize = 3;
const ENABLED: usize = 4;

struct Amd {
    services: Part,
    card: Part,
}

impl Amd {
    fn open() -> Res<Amd> {
        let dll = library("amdadlx64.dll")?;
        let version = export!(dll, "ADLXQueryFullVersion", unsafe extern "C" fn(*mut u64) -> i32);
        let start = export!(dll, "ADLXInitialize", unsafe extern "C" fn(u64, *mut This) -> i32);
        let (mut full, mut system) = (0u64, std::ptr::null_mut());
        fine(unsafe { version(&mut full) })?;
        fine(unsafe { start(full, &mut system) })?;
        if system.is_null() {
            return Err(refused(3));
        }
        let system = std::mem::ManuallyDrop::new(Part(system));
        let cards = system.inside(1)?;
        let mut card: This = std::ptr::null_mut();
        fine(method!(cards.0, 11, 0u32 => u32, &mut card => *mut This))?;
        if card.is_null() {
            return Err(refused(12));
        }
        Ok(Amd { services: system.inside(7)?, card: Part(card) })
    }

    fn part(&self, name: &str) -> Res<Part> {
        let slot = match name {
            "antilag" => 3,
            "chill" => 4,
            "sync" => 7,
            "vsync" => 8,
            "anisotropic" => 12,
            _ => 13,
        };
        let mut p: This = std::ptr::null_mut();
        fine(method!(self.services.0, slot, self.card.0 => This, &mut p => *mut This))?;
        if p.is_null() {
            return Err(refused(12));
        }
        let p = Part(p);
        if p.flag(SUPPORTED)? { Ok(p) } else { Err(refused(12)) }
    }

    fn one(&self, name: &str) -> Res<u32> {
        let p = self.part(name)?;
        match name {
            "vsync" => p.number(5),
            "anisotropic" => Ok(if p.flag(ENABLED)? { p.number(5)? } else { 0 }),
            "tessellation" => Ok(match p.number(4)? {
                2 => p.number(5)?.max(2),
                mode => mode,
            }),
            _ => p.flag(ENABLED).map(u32::from),
        }
    }

    fn read(&self) -> Vec<(&'static str, u32)> {
        NAMES[0].1.iter().filter_map(|name| Some((*name, self.one(name).ok()?))).collect()
    }

    fn write(&self, name: &str, n: u32) -> Res<()> {
        let p = self.part(name)?;
        match name {
            "vsync" => p.give(6, n),
            "chill" => p.turn(8, n != 0),
            "anisotropic" => {
                p.turn(6, n != 0)?;
                if n == 0 { Ok(()) } else { p.give(7, n) }
            }
            "tessellation" if n < 2 => p.give(6, n),
            "tessellation" => {
                p.give(6, 2)?;
                p.give(7, n)
            }
            _ => p.turn(5, n != 0),
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct Start {
    size: u32,
    version: u8,
    app: u32,
    flags: u32,
    supported: u32,
    uid: (u32, u16, u16, [u8; 8]),
}

#[repr(C)]
struct Request {
    size: u32,
    version: u8,
    feature: i32,
    app: *const c_char,
    app_length: i8,
    set: bool,
    kind: i32,
    value: [u32; 2],
    own_size: i32,
    own: *mut c_void,
}

const CHOICE: i32 = 4;

struct Intel {
    ask: unsafe extern "C" fn(This, *mut Request) -> i32,
    cards: Vec<This>,
}

impl Intel {
    fn open() -> Res<Intel> {
        let dll = library("ControlLib.dll")?;
        let start = export!(dll, "ctlInit", unsafe extern "C" fn(*mut Start, *mut This) -> i32);
        let list = export!(dll, "ctlEnumerateDevices", unsafe extern "C" fn(This, *mut u32, *mut This) -> i32);
        let ask = export!(dll, "ctlGetSet3DFeature", unsafe extern "C" fn(This, *mut Request) -> i32);
        let mut s = Start { size: size_of::<Start>() as u32, app: 1 << 16, ..Default::default() };
        let (mut api, mut n) = (std::ptr::null_mut(), 0u32);
        let done = |code: i32| if code == 0 { Ok(()) } else { Err(refused(code)) };
        done(unsafe { start(&mut s, &mut api) })?;
        done(unsafe { list(api, &mut n, std::ptr::null_mut()) })?;
        let mut cards = vec![std::ptr::null_mut(); n as usize];
        done(unsafe { list(api, &mut n, cards.as_mut_ptr()) })?;
        cards.truncate(n as usize);
        Ok(Intel { ask, cards })
    }

    fn request(name: &str, n: Option<u32>) -> Request {
        let feature = match name {
            "latency" => 16,
            "vsync" => 9,
            "filter" => 5,
            _ => 3,
        };
        Request {
            size: size_of::<Request>() as u32,
            version: 0,
            feature,
            app: std::ptr::null(),
            app_length: 0,
            set: n.is_some(),
            kind: CHOICE,
            value: [n.unwrap_or(0), 0],
            own_size: 0,
            own: std::ptr::null_mut(),
        }
    }

    fn one(&self, name: &str, n: Option<u32>) -> Res<u32> {
        let mut last = 12;
        for card in &self.cards {
            let mut r = Intel::request(name, n);
            last = unsafe { (self.ask)(*card, &mut r) };
            if last == 0 {
                return Ok(r.value[0]);
            }
        }
        Err(refused(last))
    }

    fn read(&self) -> Vec<(&'static str, u32)> {
        NAMES[1].1.iter().filter_map(|name| Some((*name, self.one(name, None).ok()?))).collect()
    }

    fn write(&self, name: &str, n: u32) -> Res<()> {
        self.one(name, Some(n)).map(|_| ())
    }
}

#[cfg(feature = "selftest")]
fn card_name() -> String {
    use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, EnumDisplayDevicesW};
    for n in 0..16 {
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(None, n, &mut d, 0) }.as_bool() {
            break;
        }
        if d.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE) {
            return narrow(&d.DeviceString);
        }
    }
    String::new()
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let sizes = (size_of::<Start>(), std::mem::offset_of!(Start, uid), size_of::<Request>());
    r.check(sizes == (36, 20, 56), format!("the Intel structures have the size of the official header {sizes:?}"));
    let places = (
        std::mem::offset_of!(Request, feature),
        std::mem::offset_of!(Request, app),
        std::mem::offset_of!(Request, set),
        std::mem::offset_of!(Request, value),
        std::mem::offset_of!(Request, own),
    );
    r.check(places == (8, 16, 25, 32, 48), format!("and their fields sit where it says {places:?}"));

    let ops: Vec<_> = crate::engine::Catalog::load()
        .unwrap()
        .settings
        .into_iter()
        .flat_map(|a| a.ops)
        .filter(|i| i.kind == crate::engine::Kind::Display)
        .collect();
    let used = |maker: &str, name: &str| ops.iter().any(|i| i.path == maker && i.name == name);
    r.check(
        NAMES.iter().all(|(maker, l)| l.iter().all(|name| used(maker, name))),
        "every driver setting we can write is in the catalog",
    );
    r.check(
        parsed("antilag=1\nvsync=3\nbroken\nx=y") == Values::from([("antilag".into(), 1), ("vsync".into(), 3)]),
        "the answer of the driver process is read",
    );
    for (maker, _) in NAMES {
        let answer = command::run(&exe_path(), &format!("--display read {maker}"), 20, None);
        let plain = answer.as_ref().is_ok_and(|a| a.0 == if present(maker) { 0 } else { 1 } && !a.1.is_empty());
        r.check(plain, format!("asking for {maker} on this PC ends cleanly: {answer:?}"));
    }
    let wrong = command::run(&exe_path(), "--display write amd nonsense 1", 20, None);
    r.check(wrong.is_ok_and(|a| a.0 == 2), "an unknown setting never reaches the driver");

    let mut calls = fake::Card::default();
    let mut object = fake::object(&mut calls);
    let p = std::mem::ManuallyDrop::new(Part(&mut object as *mut _ as This));
    let done = p.turn(5, true).and_then(|_| p.give(6, 3)).and_then(|_| Ok((p.flag(4)?, p.number(7)?)));
    r.check(
        done == Ok((true, 3)) && calls.on == 1 && calls.mode == 3,
        format!("values reach a driver object and come back {done:?} {calls:?}"),
    );

    r.write(format!("  main card: {}", card_name()));
}

#[cfg(feature = "selftest")]
mod fake {
    use super::This;

    #[derive(Default, Debug)]
    pub struct Card {
        pub on: u8,
        pub mode: i32,
    }

    #[repr(C)]
    pub struct Object {
        table: *const [usize; 16],
        card: *mut Card,
    }

    unsafe extern "system" fn turn(this: This, on: u8) -> i32 {
        unsafe { (*(*(this as *mut Object)).card).on = on };
        0
    }
    unsafe extern "system" fn give(this: This, n: i32) -> i32 {
        unsafe { (*(*(this as *mut Object)).card).mode = n };
        0
    }
    unsafe extern "system" fn flag(this: This, on: *mut u8) -> i32 {
        unsafe { *on = (*(*(this as *mut Object)).card).on };
        0
    }
    unsafe extern "system" fn number(this: This, n: *mut i32) -> i32 {
        unsafe { *n = (*(*(this as *mut Object)).card).mode };
        0
    }

    pub fn object(card: &mut Card) -> Object {
        let mut table = [0usize; 16];
        table[4] = flag as *const () as usize;
        table[5] = turn as *const () as usize;
        table[6] = give as *const () as usize;
        table[7] = number as *const () as usize;
        Object { table: Box::leak(Box::new(table)), card }
    }
}
