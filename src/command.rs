use crate::common::*;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

pub const NO_WINDOW: u32 = 0x0800_0000;

pub const HALTED: i32 = i32::MIN;

pub fn run(exe: &str, arg: &str, seconds: u64, row: Option<&mut dyn FnMut(&str)>) -> Res<(i32, String)> {
    run_until(exe, arg, seconds, row, &|| false)
}

pub fn program(exe: &str) -> Command {
    if exe != "powershell.exe" {
        return Command::new(system32().join(exe));
    }
    let home = system32().join("WindowsPowerShell\\v1.0");
    let mut c = Command::new(home.join(exe));
    c.env("PSModulePath", home.join("Modules"));
    for name in ["COR_ENABLE_PROFILING", "COR_PROFILER", "COR_PROFILER_PATH"] {
        c.env_remove(name);
    }
    c
}

pub fn run_until(
    exe: &str,
    arg: &str,
    seconds: u64,
    mut row: Option<&mut dyn FnMut(&str)>,
    halt: &dyn Fn() -> bool,
) -> Res<(i32, String)> {
    let utf8 = exe == "powershell.exe" || exe.ends_with("winget.exe");
    let mut c = program(exe)
        .raw_arg(arg)
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{exe}: {}", io_error(e)))?;

    let (g, take) = mpsc::channel::<Vec<u8>>();
    let pipes: [Box<dyn Read + Send>; 2] = [Box::new(c.stdout.take().unwrap()), Box::new(c.stderr.take().unwrap())];
    for mut b in pipes {
        let g = g.clone();
        std::thread::spawn(move || {
            let (mut part, mut t) = (vec![], [0u8; 4096]);
            while let Ok(n) = b.read(&mut t) {
                if n == 0 {
                    break;
                }
                part.extend_from_slice(&t[..n]);
                while let Some(s) = part.iter().position(|x| *x == b'\n') {
                    let _ = g.send(part.drain(..=s).collect());
                }
            }
            if !part.is_empty() {
                let _ = g.send(part);
            }
        });
    }
    drop(g);

    let last = Instant::now() + Duration::from_secs(seconds);
    let (mut output, mut code, mut wait_for) = (String::new(), None, last);
    loop {
        match take.recv_timeout(Duration::from_millis(40)) {
            Ok(b) => {
                let s = if utf8 { String::from_utf8_lossy(&b).into_owned() } else { oem(&b) };
                let s = s.trim_end_matches(['\r', '\n']).trim_start_matches('\u{feff}');
                output.push_str(s);
                output.push('\n');
                if let Some(f) = row.as_mut() {
                    f(s);
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) if code.is_some() => break,
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(5)),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if code.is_some() {
            if Instant::now() >= wait_for {
                break;
            }
            continue;
        }
        code = c.try_wait().map_err(io_error)?.map(|s| s.code().unwrap_or(-1));
        if code.is_some() {
            wait_for = Instant::now() + Duration::from_secs(3);
        } else if halt() || Instant::now() >= last {
            let halted = Instant::now() < last;
            let _ = c.kill();
            let _ = c.wait();
            return Ok(if halted { (HALTED, output) } else { (-1, crate::c!("Timed out").into()) });
        }
    }
    Ok((code.unwrap_or(-1), output.trim().to_string()))
}

pub fn required(exe: &str, arg: &str) -> Res<()> {
    let (k, c) = run(exe, arg, 300, None)?;
    if k == 0 { Ok(()) } else { Err(format!("{exe} {k}: {}", c.replace('\n', " "))) }
}
