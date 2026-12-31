use crate::common::*;
use crate::{c, cf, journal, programs};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, PWSTR};

static SKIP: Mutex<String> = Mutex::new(String::new());
pub fn skip_wait(id: &str) {
    *SKIP.lock().unwrap() = id.into();
}
pub fn was_skipped(id: &str) -> bool {
    *SKIP.lock().unwrap() == id
}
pub fn skip_file(plan: &Path) -> PathBuf {
    plan.with_extension("skip")
}

pub fn run(plan: &Value, handle: Notify) -> Res<()> {
    let num = new_number()?;
    let raw = serde_json::to_vec(plan).map_err(|e| e.to_string())?;
    let digest = sha256(&raw)?;
    let file = std::env::temp_dir().join(format!("rustdebloat-{num}.json"));
    std::fs::File::create_new(&file).and_then(|mut f| f.write_all(&raw)).map_err(io_error)?;
    let arg = format!("--helper \"{}\" {digest} {} {num}", file.display(), sid());
    let r = start_and_watch(&arg, &num, &skip_file(&file), handle);
    let _ = std::fs::remove_file(&file);
    let _ = std::fs::remove_file(skip_file(&file));
    r
}

fn start_and_watch(arg: &str, num: &str, skip_wait: &Path, handle: Notify) -> Res<()> {
    let verb = if cfg!(feature = "selftest") { "open" } else { "runas" };
    let (exe, arg, verb) = (HSTRING::from(exe_path()), HSTRING::from(arg), HSTRING::from(verb));
    let mut b = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(arg.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    if let Err(e) = unsafe { ShellExecuteExW(&mut b) } {
        return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
            c!("Administrator permission wasn't given.").into()
        } else {
            e.message()
        });
    }
    let (mut pos, mut last, mut passed) = (0u64, false, String::new());
    loop {
        let output = unsafe { WaitForSingleObject(b.hProcess, 60) } == WAIT_OBJECT_0;
        let g = SKIP.lock().unwrap().clone();
        if g != passed {
            let _ = std::fs::write(skip_wait, &g);
            passed = g;
        }

        if let Ok(mut f) = std::fs::File::open(journal::folder_path().join("jobs").join(format!("{num}.txt"))) {
            let mut t = vec![];
            if f.seek(SeekFrom::Start(pos)).is_ok() && f.read_to_end(&mut t).is_ok() {
                let whole = t.iter().rposition(|c| *c == b'\n').map(|c| c + 1).unwrap_or(0);
                pos += whole as u64;
                for s in String::from_utf8_lossy(&t[..whole]).lines() {
                    let q: Vec<&str> = s.split('\t').collect();
                    match (q.len(), q[0]) {
                        (3.., "S") => last = true,
                        (3.., a) if a.len() == 1 => handle(a.chars().next().unwrap(), q[1], q[2]),
                        _ => {}
                    }
                }
            }
        }
        if output {
            break;
        }
    }
    let mut code = 0;
    unsafe {
        let _ = GetExitCodeProcess(b.hProcess, &mut code);
        let _ = CloseHandle(b.hProcess);
    }
    match (last, code) {
        (true, _) => Ok(()),
        (_, 3) => Err(c!("The plan file changed after permission was given, stopped for safety.").into()),
        (_, 5) => Err(cf!(
            "Couldn't prepare the folder {0}. If an administrator didn't create it, check inside and delete it.",
            journal::folder_path().display()
        )),
        _ => Err(cf!("The administrator part stopped early (code {0}).", code)),
    }
}

pub fn show(path: &Path) -> Res<()> {
    use std::os::windows::process::CommandExt;
    let g = folder(&FOLDERID_Windows).join("explorer.exe");
    std::process::Command::new(g)
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(io_error)
}

pub fn open(target: &str) -> Res<()> {
    let r = unsafe {
        ShellExecuteW(None, PCWSTR::null(), &HSTRING::from(target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
    };
    if r.0 as usize > 32 { Ok(()) } else { Err(windows::core::Error::from_thread().message()) }
}
pub fn open_with(exe: &str, argument: &str, home: &Path) -> Res<()> {
    let (exe, argument, home) = (HSTRING::from(exe), HSTRING::from(argument), HSTRING::from(home));
    let r = unsafe { ShellExecuteW(None, PCWSTR::null(), &exe, &argument, &home, SW_SHOWNORMAL) };
    if r.0 as usize > 32 { Ok(()) } else { Err(windows::core::Error::from_thread().message()) }
}
pub fn reinstall(id: &str) -> Res<()> {
    open(&programs::reinstall(id))
}

pub fn elevated() -> bool {
    let mut t = HANDLE::default();
    let (mut e, mut n) = (TOKEN_ELEVATION::default(), 0);
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
            return false;
        }
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let read = GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as *mut _), size, &mut n);
        let _ = CloseHandle(t);
        read.is_ok() && e.TokenIsElevated != 0
    }
}

pub fn is_running(exe: &str) -> bool {
    !processes(exe).is_empty()
}

pub fn is_open(path: &str) -> bool {
    let real = std::fs::canonicalize(path).map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_string());
    running_exes().iter().any(|y| equal(y, path) || real.as_ref().is_ok_and(|p| equal(y, p)))
}

fn walk_processes(look: &mut dyn FnMut(&PROCESSENTRY32W)) {
    unsafe {
        let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(h, &mut p).is_ok();
        while more {
            look(&p);
            more = Process32NextW(h, &mut p).is_ok();
        }
        let _ = CloseHandle(h);
    }
}
fn session_of(id: u32) -> Option<u32> {
    let mut o = 0;
    unsafe { ProcessIdToSessionId(id, &mut o) }.ok().map(|_| o)
}

fn processes(exe: &str) -> Vec<u32> {
    let (mut l, session) = (vec![], session_of(std::process::id()));
    walk_processes(&mut |p| {
        if equal(&narrow(&p.szExeFile), exe) && session_of(p.th32ProcessID) == session {
            l.push(p.th32ProcessID);
        }
    });
    l
}

pub fn process_tree() -> Vec<(u32, u32)> {
    let mut l = vec![];
    walk_processes(&mut |p| l.push((p.th32ProcessID, p.th32ParentProcessID)));
    l
}

#[cfg(feature = "selftest")]
pub fn is_suspended(process: u32) -> bool {
    let mut l = vec![];
    unsafe {
        let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return false };
        let mut t = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(h, &mut t).is_ok();
        while more {
            if t.th32OwnerProcessID == process {
                l.push(t.th32ThreadID);
            }
            more = Thread32Next(h, &mut t).is_ok();
        }
        let _ = CloseHandle(h);
        !l.is_empty()
            && l.iter().all(|id| {
                let Ok(h) = OpenThread(THREAD_SUSPEND_RESUME, false, *id) else { return false };
                let before = SuspendThread(h);
                ResumeThread(h);
                let _ = CloseHandle(h);
                before > 0 && before != u32::MAX
            })
    }
}

pub fn running_names() -> Vec<String> {
    let mut l = vec![];
    walk_processes(&mut |p| l.push(narrow(&p.szExeFile)));
    l
}

pub fn running_exes() -> Vec<String> {
    running_paths().into_iter().map(|p| p.1).collect()
}

pub fn running_paths() -> Vec<(u32, String)> {
    let (mut l, session) = (vec![], session_of(std::process::id()));
    walk_processes(&mut |p| unsafe {
        if session_of(p.th32ProcessID) != session {
            return;
        }
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p.th32ProcessID) else { return };
        let (mut b, mut n) = ([0u16; 1024], 1024);
        if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok() {
            l.push((p.th32ProcessID, String::from_utf16_lossy(&b[..n as usize])));
        }
        let _ = CloseHandle(h);
    });
    l
}

pub fn restart_explorer() {
    stop_explorer();
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        start_explorer();
    });
}
pub fn start_explorer() {
    if !is_running("explorer.exe") {
        let _ = std::process::Command::new(folder(&FOLDERID_Windows).join("explorer.exe")).spawn();
    }
}
pub fn stop_explorer() {
    for id in processes("explorer.exe") {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, id) {
                let _ = TerminateProcess(h, 1);
                let _ = CloseHandle(h);
            }
        }
    }
}
