use crate::common::*;
use crate::frame::Frame;
use crate::prefs::Prefs;
use crate::profile::{self, Wanted};
use crate::render::Painter;
use crate::scan::ScanResult;
use crate::ui::*;
use crate::{admin, c, update};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE, WriteConsoleW,
};
use windows::core::w;

const DONE: i32 = 0;
const FAILED: i32 = 1;
const MISUSED: i32 = 2;
const REFUSED: i32 = 3;

const COMMANDS: [&str; 6] = ["--apply", "--list", "--export", "--version", "--help", "/?"];
const NAMES: [(&str, &str); 5] =
    [("suggested", "s"), ("light", "l"), ("balanced", "b"), ("gaming", "g"), ("strong", "x")];

const HELP: &str = "RustDebloat from the command line

  RustDebloat.exe --apply <what> [options]

    what             a .rustdebloat file, one of your own presets, or
                     suggested, light, balanced, gaming, strong
    --quiet          print nothing
    --log <file>     add what happens to a text file
    --restore-point  create a restore point first
    --no-restart     leave Explorer running, the taskbar changes later

  RustDebloat.exe --list            every id a file can hold, [x] is on
  RustDebloat.exe --export <file>   save what this PC has now
  RustDebloat.exe --version
  RustDebloat.exe --help

  RustDebloat.exe --setup [--quiet]      install it for this account
  RustDebloat.exe --uninstall [--quiet]  and take it away again

Windows asks for permission once, unless the console already runs as
administrator. The exit code is 0 when all went well, 1 when something
failed, 2 for a wrong command and 3 when permission wasn't given.
To wait for it in a script, use start /wait or Start-Process -Wait.";

#[derive(Default, Debug, PartialEq)]
struct Order {
    what: String,
    quiet: bool,
    point: bool,
    stay: bool,
    log: Option<PathBuf>,
}

fn read_order(a: &[String]) -> Res<Order> {
    let mut l = a.iter();
    let mut o = Order::default();
    while let Some(m) = l.next() {
        match m.as_str() {
            "--quiet" => o.quiet = true,
            "--restore-point" => o.point = true,
            "--no-restart" => o.stay = true,
            "--log" => o.log = Some(l.next().ok_or("--log needs a file.")?.into()),
            _ if m.starts_with("--") => return Err(format!("Unknown option: {m}")),
            _ if o.what.is_empty() => o.what = m.clone(),
            _ => return Err(format!("One thing at a time, {m} is too much.")),
        }
    }
    if o.what.is_empty() { Err("Say what to apply, for example --apply light.".into()) } else { Ok(o) }
}

enum Screen {
    Nothing,
    Pipe,
    Console(HANDLE),
}

struct Output {
    screen: Screen,
    log: Option<std::fs::File>,
}

impl Output {
    fn new() -> Output {
        let screen = unsafe {
            let piped = GetStdHandle(STD_OUTPUT_HANDLE).is_ok_and(|h| !h.is_invalid());
            let open = || {
                let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
                let access = (GENERIC_READ | GENERIC_WRITE).0;
                CreateFileW(w!("CONOUT$"), access, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
            };
            match () {
                _ if piped => Screen::Pipe,
                _ if AttachConsole(ATTACH_PARENT_PROCESS).is_ok() => open().map_or(Screen::Nothing, Screen::Console),
                _ => Screen::Nothing,
            }
        };
        Output { screen, log: None }
    }

    fn say(&mut self, m: &str) {
        let line = m.replace('\u{200B}', "").replace('\n', "\r\n") + "\r\n";
        match &self.screen {
            Screen::Nothing => {}
            Screen::Pipe => {
                let _ = std::io::stdout().write_all(line.as_bytes());
            }
            Screen::Console(h) => {
                let text: Vec<u16> = line.encode_utf16().collect();
                for part in text.chunks(8000) {
                    let _ = unsafe { WriteConsoleW(*h, part, None, None) };
                }
            }
        }
        if let Some(f) = &mut self.log {
            let _ = f.write_all(format!("{}  {line}", timestamp()).as_bytes());
        }
    }
}

pub fn report(result: Res<()>) -> i32 {
    let Err(e) = result else { return DONE };
    Output::new().say(&e);
    FAILED
}

struct Runner {
    a: Ui,
    rx: Receiver<Message>,
    out: Output,
    good: usize,
    bad: usize,
    fatal: Option<String>,
}

impl Runner {
    fn new(out: Output) -> Res<Runner> {
        let (tx, rx) = channel();
        let painter = Painter::new().map_err(|e| e.message())?;
        let mut a = Ui::new(Frame::new(painter), Messenger { tx, wake: Arc::new(|| {}) }, Prefs::read());
        a.unseen = true;
        a.load(ScanResult::run_scan()?);
        Ok(Runner { a, rx, out, good: 0, bad: 0, fatal: None })
    }

    fn pump(&mut self, most: Duration, until: impl Fn(&Ui) -> bool) {
        let begun = Instant::now();
        while !until(&self.a) && begun.elapsed() < most {
            let Ok(h) = self.rx.recv_timeout(Duration::from_millis(50)) else { continue };
            if let Message::Event(t, id, m) = &h {
                self.tell(*t, id, m);
            }
            self.a.handle_message(h);
        }
    }

    fn tell(&mut self, t: char, id: &str, m: &str) {
        let line = |mark: &str, name: String| match m {
            "" => format!("  {mark}  {name}"),
            m => format!("  {mark}  {name}: {m}"),
        };
        match t {
            'T' => {
                self.good += (id != "restore_point") as usize;
                self.out.say(&line("ok    ", self.a.own_name(id)));
            }
            'H' => {
                self.bad += 1;
                self.out.say(&line("FAILED", self.a.own_name(id)));
            }
            'X' => {
                self.fatal = Some(m.into());
                self.out.say(m);
            }
            _ => {}
        }
    }

    fn wait(&mut self) {
        self.pump(Duration::MAX, |a| !a.busy());
        if self.a.asks_leftovers() {
            self.a.perform(Action::Cancel);
        }
    }

    fn wanted(&self, what: &str) -> Res<Wanted> {
        let named = NAMES.iter().find(|n| equal(n.0, what)).map(|n| n.1);
        if let Some(letter) = named {
            let on = self.a.items.iter().filter(|k| k.presets.contains(letter)).map(|k| k.id.clone()).collect();
            return Ok(Wanted { on, ..Default::default() });
        }
        if let Some(o) = profile::own().into_iter().find(|o| equal(&o.name, what)) {
            return Ok(o.wanted);
        }
        if !Path::new(what).is_file() {
            return Err(format!("There is no file or preset called {what}."));
        }
        Wanted::read(Path::new(what))
    }

    fn accept(&mut self, point: bool) -> bool {
        let Some(p) = self.a.dialog.as_mut().filter(|p| p.accept.is_some()) else { return false };
        p.restore_point = p.restore_point.map(|on| on || point);
        self.a.perform(Action::Accept);
        true
    }

    fn apply(&mut self, o: &Order) -> i32 {
        let wanted = match self.wanted(&o.what) {
            Ok(w) => w,
            Err(e) => {
                self.out.say(&e);
                return MISUSED;
            }
        };
        self.a.open_setup(Ok(wanted));
        self.pump(Duration::from_secs(120), |a| a.opening.is_none());
        let title = self.a.dialog.as_ref().map(|p| p.title.clone()).unwrap_or_default();
        self.out.say(&title);
        if !self.accept(o.point) {
            return DONE;
        }
        if !self.a.busy() && self.accept(false) {
            self.wait();
            (self.good, self.bad, self.fatal) = (0, 0, None);
            self.a.close_dialog();
            self.a.review(false);
            self.accept(o.point);
            if !self.a.busy() {
                self.bad += self.a.unselect_installs();
                self.a.close_dialog();
                self.a.review(false);
                self.accept(o.point);
            }
        }
        self.wait();
        self.finish(o)
    }

    fn finish(&mut self, o: &Order) -> i32 {
        if let Some(p) = &self.a.dialog {
            let explorer = matches!(p.accept, Some((_, Later::RestartExplorer)));
            let (title, sub) = (p.title.clone(), p.sub.clone());
            self.out.say(&title);
            if explorer && !o.stay && admin::is_running("explorer.exe") {
                admin::stop_explorer();
                std::thread::sleep(Duration::from_millis(2500));
                admin::start_explorer();
            } else if !sub.is_empty() && self.fatal.as_deref() != Some(&sub) {
                self.out.say(&sub);
            }
        }
        match &self.fatal {
            Some(m) if m == c!("Administrator permission wasn't given.") => REFUSED,
            Some(_) => FAILED,
            None if self.bad > 0 => FAILED,
            None => DONE,
        }
    }

    fn list(&mut self) {
        self.a.page = "features".into();
        self.a.read_features();
        let read = |a: &Ui| a.items.iter().all(|k| k.kind != "feature" || !k.measuring);
        self.pump(Duration::from_secs(30), read);
        let kinds = [
            ("Settings", "setting"),
            ("Windows features", "feature"),
            ("Apps to remove", "app"),
            ("Programs to remove", "program"),
            ("Startup programs to turn off", "startup"),
            ("Apps to install", "install"),
        ];
        for (title, kind) in kinds {
            let l: Vec<&Item> = self.a.items.iter().filter(|k| k.kind == kind && !k.page.is_empty()).collect();
            let wide = l.iter().map(|k| k.id.chars().count()).max().unwrap_or(0).min(44);
            let rows: Vec<String> = l
                .iter()
                .map(|k| format!("  [{}] {:wide$}  {}", if k.applied { 'x' } else { ' ' }, k.id, k.name))
                .collect();
            if !rows.is_empty() {
                self.out.say(&format!("{title}\n{}\n", rows.join("\n")));
            }
        }
    }
}

pub fn asked(a: &[String]) -> bool {
    a.first().is_some_and(|m| COMMANDS.contains(&m.as_str()))
}

pub fn run(a: &[String]) -> i32 {
    com();
    let mut out = Output::new();
    let misused = |out: &mut Output, m: &str| {
        out.say(&format!("{m}\n\n{HELP}"));
        MISUSED
    };
    let rest = &a[1..];
    let order = match a[0].as_str() {
        "--version" => {
            out.say(&format!("RustDebloat {}", update::CURRENT));
            return DONE;
        }
        "--help" | "/?" => {
            out.say(HELP);
            return DONE;
        }
        "--export" if rest.len() != 1 => return misused(&mut out, "--export needs a file."),
        "--apply" => match read_order(rest) {
            Ok(o) => Some(o),
            Err(e) => return misused(&mut out, &e),
        },
        _ => None,
    };
    if let Some(o) = &order {
        if o.quiet {
            out.screen = Screen::Nothing;
        }
        if let Some(y) = &o.log {
            match std::fs::OpenOptions::new().create(true).append(true).open(y) {
                Ok(f) => out.log = Some(f),
                Err(e) => return misused(&mut out, &format!("{}: {}", y.display(), io_error(e))),
            }
        }
    }
    let mut r = match Runner::new(out) {
        Ok(r) => r,
        Err(e) => {
            Output::new().say(&e);
            return FAILED;
        }
    };
    match order {
        Some(o) => r.apply(&o),
        None if a[0] == "--list" => {
            r.list();
            DONE
        }
        None => match std::fs::write(&rest[0], r.a.whole_pc().text()) {
            Ok(()) => {
                r.out.say(&format!("{}: {}", rest[0], r.a.tally(&r.a.whole_pc())));
                DONE
            }
            Err(e) => {
                r.out.say(&io_error(e));
                FAILED
            }
        },
    }
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, folder: &Path) {
    let l = |m: &str| m.split(' ').map(String::from).collect::<Vec<_>>();
    r.check(
        read_order(&l("light --quiet --log a.txt")).is_ok_and(|o| o.quiet && !o.stay && o.log == Some("a.txt".into())),
        "options are read in any order",
    );
    for wrong in ["", "--quiet", "light --log", "light --fast", "light strong"] {
        let a: Vec<String> = l(wrong).into_iter().filter(|m| !m.is_empty()).collect();
        r.check(read_order(&a).is_err(), format!("{wrong:?} is refused: {:?}", read_order(&a)));
    }
    r.check(PRESETS.iter().all(|p| NAMES.iter().any(|n| n.1 == p.0)), "every ready preset has a short name");

    let (exe, journal) = (exe_path(), folder.join("journal"));
    std::fs::create_dir_all(journal.join("jobs")).unwrap();
    let call = |a: &[&str]| {
        use std::os::windows::process::CommandExt;
        let done = std::process::Command::new(&exe)
            .args(a)
            .env("RUSTDEBLOAT_TEST_JOURNAL", &journal)
            .creation_flags(crate::command::NO_WINDOW)
            .output()
            .unwrap();
        (done.status.code().unwrap_or(-1), String::from_utf8_lossy(&done.stdout).into_owned())
    };
    let (code, text) = call(&["--version"]);
    r.check(code == DONE && text.trim() == format!("RustDebloat {}", update::CURRENT), text.trim());
    r.check(call(&["--help"]).1.contains("--apply <what>"), "help explains the commands");
    let (code, text) = call(&["--apply", "nothing-like-this"]);
    r.check(code == MISUSED, format!("an unknown preset: {}", text.trim()));

    let (code, text) = call(&["--list"]);
    let row = |id: &str, t: &str| t.lines().find(|s| s.contains(&format!("] {id} "))).map(|s| s.contains("[x]"));
    r.write(format!("  {} rows listed", text.lines().count()));
    r.check(code == DONE && row("store:7zip.7zip", &text).is_some(), "every id is listed");

    let catalog = crate::engine::Catalog::load().unwrap();
    let personal = |a: &&crate::engine::Setting| {
        a.group.is_empty() && a.risk == 0 && a.effect.is_empty() && a.ops.iter().all(|i| i.root == "HKCU")
    };
    let Some(trial) = catalog.settings.iter().filter(personal).find(|a| row(&a.id, &text) == Some(false)) else {
        return r.write("  every personal setting is applied already, skipped");
    };
    let (file, log) = (folder.join("one.rustdebloat"), folder.join("log.txt"));
    let path = file.to_string_lossy().into_owned();
    let mut wanted = Wanted::default();
    wanted.on.insert(trial.id.clone());
    std::fs::write(&file, wanted.text()).unwrap();
    let (code, text) = call(&["--apply", &path, "--log", &log.to_string_lossy()]);
    let told = std::fs::read_to_string(&log).unwrap_or_default();
    r.check(code == DONE && text.contains("ok") && told.lines().count() >= 3, format!("{} {}", trial.id, text.trim()));
    let (code, text) = call(&["--apply", &path, "--quiet"]);
    r.check(code == DONE && text.is_empty(), "quiet says nothing, and it's already applied");
    r.check(row(&trial.id, &call(&["--list"]).1) == Some(true), "the list shows it as on");

    let saved = folder.join("saved.rustdebloat");
    let (code, text) = call(&["--export", &saved.to_string_lossy()]);
    let holds = Wanted::read(&saved).is_ok_and(|w| w.on.contains(&trial.id));
    r.check(code == DONE && holds, format!("the export has it: {}", text.trim()));

    (wanted.on, wanted.off) = (Default::default(), std::mem::take(&mut wanted.on));
    std::fs::write(&file, wanted.text()).unwrap();
    let (code, text) = call(&["--apply", &path, "--no-restart"]);
    r.check(
        code == DONE && row(&trial.id, &call(&["--list"]).1) == Some(false),
        format!("a file can undo it: {}", text.trim()),
    );
}
