use crate::common::*;
use crate::{c, cf};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Foundation::ERROR_DISK_FULL;
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR, w};

const BLOCK: usize = 256 * 1024;
const BROKEN: Trouble = Trouble::Network(ERROR_WINHTTP_CONNECTION_ERROR);
const TRIES: u32 = 4;
const SPEED_WINDOW: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq)]
pub enum Trouble {
    Network(u32),
    Refused(u32),
    Busy(SystemTime),
    Other(String),
}
impl Trouble {
    pub fn text(&self) -> String {
        match self {
            Trouble::Network(n) => cf!("The download broke off, error {0}. Check the internet connection.", n),
            Trouble::Refused(404 | 410) => c!(
                "The publisher took this version down and WinGet doesn't know the new one yet. Try again in a few days."
            )
            .into(),
            Trouble::Refused(n) => cf!("The download address answered with error {0}.", n),
            Trouble::Busy(until) => {
                cf!("GitHub's request limit is reached. Try again at {0}.", crate::cleanup::clock(*until))
            }
            Trouble::Other(e) => e.clone(),
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Flow {
    pub done: u64,
    pub total: u64,
    pub speed: u64,
}

struct Link(*mut c_void);
impl Drop for Link {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
unsafe impl Send for Link {}

pub struct Reply {
    request: Link,
    _connection: Link,
    _session: Link,
    pub status: u32,
    pub size: u64,
}

fn split_address(url: &str) -> Option<(bool, &str, u16, &str)> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://")?),
    };
    let rest = rest.split('#').next()?;
    let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    match host.split_once(':') {
        Some((name, port)) => Some((secure, name, port.parse().ok()?, path)),
        None => Some((secure, host, if secure { 443 } else { 80 }, path)),
    }
}

fn cause(e: windows::core::Error) -> Trouble {
    Trouble::Network(e.code().0 as u32 & 0xFFFF)
}

impl Reply {
    pub fn open(url: &str, from: u64, checked_later: bool) -> Result<Reply, Trouble> {
        let (secure, host, port, path) = split_address(url).ok_or(Trouble::Network(ERROR_WINHTTP_INVALID_URL))?;
        let open = |h: *mut c_void| {
            if h.is_null() { Err(cause(windows::core::Error::from_thread())) } else { Ok(Link(h)) }
        };
        let none = PCWSTR::null();
        unsafe {
            let agent = w!("Downloader/1.0");
            let session = open(WinHttpOpen(agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, none, none, 0))?;
            let _ = WinHttpSetTimeouts(session.0, 15_000, 15_000, 15_000, 30_000);
            let redirects = if checked_later {
                WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS
            } else {
                WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP
            };
            for (option, value) in [(WINHTTP_OPTION_REDIRECT_POLICY, redirects), (WINHTTP_OPTION_IPV6_FAST_FALLBACK, 1)]
            {
                let _ = WinHttpSetOption(Some(session.0), option, Some(&value.to_ne_bytes()));
            }
            let connection = open(WinHttpConnect(session.0, &HSTRING::from(host), port, 0))?;
            let flags = WINHTTP_FLAG_REFRESH | if secure { WINHTTP_FLAG_SECURE } else { Default::default() };
            let path = HSTRING::from(path);
            let request =
                open(WinHttpOpenRequest(connection.0, w!("GET"), &path, none, none, std::ptr::null(), flags))?;
            let range: Vec<u16> = format!("Range: bytes={from}-\r\n").encode_utf16().collect();
            let headers = (from > 0).then_some(range.as_slice());
            WinHttpSendRequest(request.0, headers, None, 0, 0, 0).map_err(cause)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(cause)?;
            let (mut status, mut size) = (0u32, 0u64);
            let number = |query: u32, place: *mut c_void, mut length: u32| {
                let _ = WinHttpQueryHeaders(request.0, query, none, Some(place), &mut length, std::ptr::null_mut());
            };
            number(WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, &mut status as *mut _ as _, 4);
            number(WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64, &mut size as *mut _ as _, 8);
            Ok(Reply { request, _connection: connection, _session: session, status, size })
        }
    }

    fn header(&self, name: PCWSTR) -> Option<u64> {
        let mut text = [0u16; 32];
        let mut length = size_of_val(&text) as u32;
        let place = Some(text.as_mut_ptr() as *mut c_void);
        unsafe {
            WinHttpQueryHeaders(self.request.0, WINHTTP_QUERY_CUSTOM, name, place, &mut length, std::ptr::null_mut())
        }
        .ok()?;
        String::from_utf16_lossy(&text[..(length as usize / 2).min(text.len())]).trim().parse().ok()
    }

    fn busy_until(&self) -> Option<SystemTime> {
        if !matches!(self.status, 403 | 429) {
            return None;
        }
        let now = SystemTime::now();
        let until = match self.header(w!("Retry-After")) {
            Some(seconds) => now + Duration::from_secs(seconds.min(86_400)),
            None if self.header(w!("X-RateLimit-Remaining")) == Some(0) => {
                SystemTime::UNIX_EPOCH + Duration::from_secs(self.header(w!("X-RateLimit-Reset"))?.min(1 << 34))
            }
            None => return None,
        };
        Some(until.clamp(now, now + Duration::from_secs(86_400)))
    }

    fn address(&self) -> Option<String> {
        let mut text = vec![0u16; 2048];
        let mut length = (text.len() * 2) as u32;
        let place = Some(text.as_mut_ptr() as *mut c_void);
        unsafe { WinHttpQueryOption(self.request.0, WINHTTP_OPTION_URL, place, &mut length) }.ok()?;
        let end = text.iter().position(|c| *c == 0)?;
        Some(String::from_utf16_lossy(&text[..end]))
    }

    fn read(&self, block: &mut [u8]) -> Result<usize, Trouble> {
        let mut n = 0;
        unsafe { WinHttpReadData(self.request.0, block.as_mut_ptr() as *mut _, block.len() as u32, &mut n) }
            .map_err(cause)?;
        Ok(n as usize)
    }
}

#[derive(Default)]
struct Shared {
    done: AtomicU64,
    total: AtomicU64,
    quit: AtomicBool,
}

fn attempt(url: &str, file: &mut File, state: &Shared) -> Result<(), Trouble> {
    let disk = |e: std::io::Error| {
        Trouble::Other(if e.raw_os_error() == Some(ERROR_DISK_FULL.0 as i32) {
            c!("The disk is full.").into()
        } else {
            io_error(e)
        })
    };
    let mut done = state.done.load(Ordering::Relaxed);
    let reply = Reply::open(url, done, true)?;
    match reply.status {
        206 if done > 0 => {}
        200 => {
            done = 0;
            file.set_len(0).and_then(|_| file.seek(SeekFrom::Start(0))).map_err(disk)?;
        }
        416 => {
            state.done.store(0, Ordering::Relaxed);
            return Err(BROKEN);
        }
        n => return Err(Trouble::Refused(n)),
    }
    let total = if reply.size > 0 { done + reply.size } else { 0 };
    state.done.store(done, Ordering::Relaxed);
    state.total.store(total, Ordering::Relaxed);
    let mut block = vec![0u8; BLOCK];
    loop {
        let n = reply.read(&mut block)?;
        if state.quit.load(Ordering::Relaxed) {
            return Err(BROKEN);
        }
        if n == 0 {
            return if total > 0 && done < total { Err(BROKEN) } else { Ok(()) };
        }
        file.write_all(&block[..n]).map_err(disk)?;
        done += n as u64;
        state.done.store(done, Ordering::Relaxed);
    }
}

fn pull(url: &str, path: &Path, state: &Shared) -> Result<(), Trouble> {
    let mut file = File::create(path).map_err(|e| Trouble::Other(io_error(e)))?;
    let (mut tries, mut reached) = (0, 0);
    loop {
        let result = attempt(url, &mut file, state);
        let here = state.done.load(Ordering::Relaxed);
        if here > reached {
            (reached, tries) = (here, 0);
        }
        tries += 1;
        match result {
            Err(Trouble::Network(_)) if tries < TRIES && !state.quit.load(Ordering::Relaxed) => {
                std::thread::sleep(Duration::from_millis(400 * tries as u64));
            }
            r => return r,
        }
    }
}

pub fn to_file(url: &str, path: &Path, halt: &dyn Fn() -> bool, watch: &mut dyn FnMut(Flow)) -> Result<bool, Trouble> {
    let state = Arc::new(Shared::default());
    let (tx, rx) = channel();
    let (link, place, shared) = (url.to_string(), path.to_path_buf(), state.clone());
    std::thread::spawn(move || {
        let result = pull(&link, &place, &shared);
        if result.is_err() || shared.quit.load(Ordering::Relaxed) {
            let _ = std::fs::remove_file(&place);
        }
        let _ = tx.send(result);
    });
    let mut marks = VecDeque::from([(Instant::now(), 0u64)]);
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(result) => return result.map(|_| true),
            Err(RecvTimeoutError::Disconnected) => return Err(BROKEN),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if halt() {
            state.quit.store(true, Ordering::Relaxed);
            let _ = rx.recv_timeout(Duration::from_millis(250));
            return Ok(false);
        }
        let (now, done) = (Instant::now(), state.done.load(Ordering::Relaxed));
        if marks.back().is_some_and(|m| m.1 > done) {
            marks.clear();
        }
        marks.push_back((now, done));
        while marks.len() > 2 && now - marks[0].0 > SPEED_WINDOW {
            marks.pop_front();
        }
        let time = (now - marks[0].0).as_secs_f64();
        let speed = if time > 0.0 { ((done - marks[0].1) as f64 / time) as u64 } else { 0 };
        watch(Flow { done, total: state.total.load(Ordering::Relaxed), speed });
    }
}

fn accepted(url: &str) -> Result<Reply, Trouble> {
    let reply = Reply::open(url, 0, false)?;
    match reply.status {
        200 => Ok(reply),
        n => Err(reply.busy_until().map_or(Trouble::Refused(n), Trouble::Busy)),
    }
}

pub fn leads_to(url: &str) -> Result<String, Trouble> {
    accepted(url)?.address().ok_or(BROKEN)
}

pub fn to_memory(url: &str, most: usize) -> Result<Vec<u8>, Trouble> {
    let reply = accepted(url)?;
    let (mut all, mut block) = (vec![], vec![0u8; 64 * 1024]);
    loop {
        match reply.read(&mut block)? {
            0 => return Ok(all),
            n if all.len() + n > most => return Err(BROKEN),
            n => all.extend_from_slice(&block[..n]),
        }
    }
}

pub fn in_background<T: Send + 'static>(
    halt: &dyn Fn() -> bool,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = channel();
    std::thread::spawn(move || tx.send(work()));
    loop {
        match rx.recv_timeout(Duration::from_millis(60)) {
            Ok(x) => return Some(x),
            Err(RecvTimeoutError::Timeout) if !halt() => {}
            Err(_) => return None,
        }
    }
}
