use crate::common::*;
use crate::frame::{ButtonStyle, ENTRY, Frame, NORMAL, SMALL, Scroll};
use crate::prefs::Prefs;
use crate::reg::{Key, RegValue};
use crate::render::{Align, Painter, heading, rect};
use crate::theme::{self, BACKDROP, MUTED, RED, TEXT};
use crate::ui::{Action, Area};
use crate::{admin, c, cf, cli, command, executor, icon, lang, profile, task, update, window};
use serde_json::json;
use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, w};

pub const NAME: &str = "RustDebloat";
const FILE: &str = "RustDebloat.exe";
const KIND: &str = "RustDebloat.File";
const PAGE: &str = "https://github.com/kuzey1337/RustDebloat";
const DESKTOP: Action = Action::Choose(0);
pub const WIDTH: f32 = 480.0;
pub const HEIGHT: f32 = 276.0;
const LANGUAGE_SIZE: (f32, f32) = (WIDTH, 448.0);

impl Step {
    pub fn size(self) -> (f32, f32) {
        if self == Step::Language { LANGUAGE_SIZE } else { (WIDTH, HEIGHT) }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Language,
    Install,
    Installed,
    Remove,
    Removed,
}

pub struct Places {
    pub home: PathBuf,
    pub menu: PathBuf,
    pub desktop: PathBuf,
    pub key: String,
    pub classes: String,
}

fn same(a: &str, b: &Path) -> bool {
    let a = a.trim_matches('"');
    equal(a, &b.to_string_lossy())
        || matches!((Path::new(a).canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

impl Places {
    fn own() -> Places {
        #[cfg(feature = "selftest")]
        if let Some(f) = std::env::var_os("RUSTDEBLOAT_TEST_PLACES") {
            return Places::under(Path::new(&f));
        }
        Places {
            home: folder(&FOLDERID_LocalAppData).join("Programs").join(NAME),
            menu: folder(&FOLDERID_Programs),
            desktop: folder(&FOLDERID_Desktop),
            key: format!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{NAME}"),
            classes: "Software\\Classes".into(),
        }
    }
    #[cfg(feature = "selftest")]
    fn under(folder: &Path) -> Places {
        let at = |name: &str| {
            let f = folder.join(name);
            let _ = std::fs::create_dir_all(&f);
            f
        };
        Places {
            home: at("home & co").join(NAME),
            menu: at("menu"),
            desktop: at("desktop"),
            key: "Software\\RustDebloatTestSetup".into(),
            classes: "Software\\RustDebloatTestClasses".into(),
        }
    }
    fn kind(&self) -> String {
        format!("{}\\{KIND}", self.classes)
    }
    fn extension(&self) -> String {
        format!("{}\\.{}", self.classes, profile::EXTENSION)
    }
    fn opener(&self) -> String {
        format!("\"{}\" \"%1\"", self.exe().display())
    }
    pub fn exe(&self) -> PathBuf {
        self.home.join(FILE)
    }
    pub fn links(&self) -> [PathBuf; 2] {
        [&self.menu, &self.desktop].map(|f| f.join(format!("{NAME}.lnk")))
    }
    fn is_mine(&self, link: &Path) -> bool {
        icon::shortcut_target(&link.to_string_lossy()).is_ok_and(|t| same(&t, &self.exe()))
    }
    pub fn version(&self) -> Option<String> {
        self.exe().exists().then(|| Key::hkcu().look(&self.key)?.s("DisplayVersion")).flatten()
    }
}

pub fn asked(a: &[String], exe: &Path) -> Option<(Step, bool)> {
    let rest: Vec<&str> = a.iter().map(String::as_str).filter(|m| *m != "--quiet").collect();
    let step = match rest[..] {
        ["--uninstall"] => Step::Remove,
        ["--setup"] => Step::Language,
        [] if is_setup(exe) => Step::Language,
        _ => return None,
    };
    Some((step, rest.len() < a.len()))
}
pub fn is_setup(exe: &Path) -> bool {
    exe.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().contains("setup"))
}

fn link(path: &Path, exe: &Path) -> Res<()> {
    shortcut(path, exe, "", "")
}

pub fn shortcut(path: &Path, exe: &Path, argument: &str, icon: &str) -> Res<()> {
    let make = || unsafe {
        let k: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        k.SetPath(&HSTRING::from(exe))?;
        if !argument.is_empty() {
            k.SetArguments(&HSTRING::from(argument))?;
        }
        if !icon.is_empty() {
            k.SetIconLocation(&HSTRING::from(icon), 0)?;
        }
        k.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(exe)))?;
        k.cast::<IPersistFile>()?.Save(&HSTRING::from(path), true)
    };
    make().map_err(|e: windows::core::Error| e.message())
}

fn tell_explorer() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

fn associate(p: &Places) -> Res<()> {
    let icon = format!("\"{}\",0", p.exe().display());
    for (place, text) in [
        (p.kind(), c!("RustDebloat file")),
        (format!("{}\\DefaultIcon", p.kind()), &icon),
        (format!("{}\\shell\\open\\command", p.kind()), &p.opener()),
        (p.extension(), KIND),
    ] {
        Key::hkcu().make(&place)?.write("", &RegValue::string(1, text))?;
    }
    tell_explorer();
    Ok(())
}

fn dissociate(p: &Places) -> Res<()> {
    let root = Key::hkcu();
    let command = root.look(&format!("{}\\shell\\open\\command", p.kind())).and_then(|k| k.s(""));
    if !command.is_some_and(|c| equal(&c, &p.opener())) {
        return Ok(());
    }
    root.delete_branch(&p.kind())?;
    if let Some(k) = root.open_write(&p.extension())?.filter(|k| k.s("").as_deref() == Some(KIND)) {
        k.delete_value("")?;
        if k.is_blank() {
            root.delete_subkey(&p.extension())?;
        }
    }
    tell_explorer();
    Ok(())
}

fn register(p: &Places, version: &str) -> Res<()> {
    let exe = p.exe();
    let size = std::fs::metadata(&exe).map(|m| m.len() / 1024).unwrap_or(0);
    let k = Key::hkcu().make(&p.key)?;
    for (name, text) in [
        ("DisplayName", NAME.to_string()),
        ("DisplayVersion", version.to_string()),
        ("Publisher", "kuzey1337".to_string()),
        ("DisplayIcon", exe.display().to_string()),
        ("InstallLocation", p.home.display().to_string()),
        ("UninstallString", format!("\"{}\" --uninstall", exe.display())),
        ("QuietUninstallString", format!("\"{}\" --uninstall --quiet", exe.display())),
        ("URLInfoAbout", PAGE.to_string()),
    ] {
        k.write(name, &RegValue::string(1, &text))?;
    }
    for (name, n) in [("EstimatedSize", size as u32), ("NoModify", 1), ("NoRepair", 1)] {
        k.write(name, &RegValue::dword(n))?;
    }
    associate(p)
}

pub fn install(p: &Places, from: &Path, desktop: bool) -> Res<()> {
    let (exe, fresh) = (p.exe(), p.home.join("RustDebloat.update"));
    std::fs::create_dir_all(&p.home).map_err(io_error)?;
    let raw = std::fs::read(from).map_err(io_error)?;
    let placed = std::fs::write(&fresh, raw).map_err(io_error).and_then(|_| match exe.exists() {
        true => update::swap(&fresh, &exe),
        false => std::fs::rename(&fresh, &exe).map_err(io_error),
    });
    let _ = std::fs::remove_file(&fresh);
    placed?;
    let [menu, shortcut] = p.links();
    link(&menu, &exe)?;
    if desktop {
        link(&shortcut, &exe)?;
    } else if p.is_mine(&shortcut) {
        let _ = std::fs::remove_file(&shortcut);
    }
    register(p, update::CURRENT)
}

pub fn refresh() {
    let p = Places::own();
    if same(&exe_path(), &p.exe()) && p.version().is_some_and(|v| v != update::CURRENT) {
        let _ = register(&p, update::CURRENT);
    }
}

fn stop_watch(p: &Places) -> Res<()> {
    let exe = task::exe(executor::WATCH_TASK).unwrap_or_default();
    if !same(&exe, &p.exe()) {
        return Ok(());
    }
    let mut trouble = None;
    let plan = json!({ "watch": "off", "exe": exe, "lang": crate::lang::LANGS[crate::lang::selected()].0 });
    admin::run(&plan, &mut |kind, _, text| {
        if kind == 'H' {
            trouble = Some(text.to_string());
        }
    })?;
    trouble.map_or(Ok(()), Err)
}

pub fn remove(p: &Places, process: u32) -> Res<()> {
    stop_watch(p)?;
    for l in p.links().iter().filter(|l| p.is_mine(l)) {
        std::fs::remove_file(l).map_err(io_error)?;
    }
    dissociate(p)?;
    Key::hkcu().delete_branch(&p.key)?;
    if !p.exe().exists() {
        return Ok(());
    }
    let steps = "Wait-Process -Id $env:RD_PROCESS -Timeout 120 -ErrorAction SilentlyContinue; \
        Get-ChildItem -LiteralPath $env:RD_HOME -File | Where-Object Name -like 'RustDebloat.*' | Remove-Item -Force; \
        if (-not (Get-ChildItem -LiteralPath $env:RD_HOME -Force)) { Remove-Item -LiteralPath $env:RD_HOME }";
    command::program("powershell.exe")
        .raw_arg(format!("-NoProfile -NonInteractive -Command \"{steps}\""))
        .env("RD_PROCESS", process.to_string())
        .env("RD_HOME", &p.home)
        .current_dir(system32())
        .creation_flags(command::NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(io_error)
}

pub struct Sheet {
    pub frame: Frame,
    pub places: Places,
    pub step: Step,
    pub desktop: bool,
    pub trouble: String,
    scroll: Scroll,
    grip: Option<f32>,
}

impl Sheet {
    pub fn new(frame: Frame, places: Places, step: Step) -> Sheet {
        let desktop = places.version().is_none() || places.links()[1].exists();
        Sheet { frame, places, step, desktop, trouble: String::new(), scroll: Scroll::default(), grip: None }
    }

    fn texts(&self) -> (&'static str, String, &'static str) {
        let version = match self.places.version() {
            _ if self.step == Step::Language => c!("You can change it later in Options.").into(),
            Some(v) if self.step == Step::Install && v != update::CURRENT => {
                cf!("Version {0}, you have {1}", update::CURRENT, v)
            }
            _ => cf!("Version {0}", update::CURRENT),
        };
        match self.step {
            Step::Language => (c!("Choose your language"), version, ""),
            Step::Install => (
                c!("Install RustDebloat"),
                version,
                c!("It goes into your own user folder and the Start menu. No administrator permission is needed."),
            ),
            Step::Installed => (
                c!("RustDebloat is installed"),
                version,
                c!("You can find it in the Start menu. It tells you when a new version is out."),
            ),
            Step::Remove => (
                c!("Uninstall RustDebloat"),
                version,
                c!("The settings you applied stay as they are. To turn them back, undo them in History first."),
            ),
            Step::Removed => (
                c!("RustDebloat is uninstalled"),
                String::new(),
                c!("The history is kept, so you can still undo your settings if you install it again."),
            ),
        }
    }

    fn buttons(&self) -> (&'static str, Option<&'static str>) {
        match self.step {
            Step::Language => (c!("Next"), Some(c!("Cancel"))),
            Step::Install => (c!("Install"), Some(c!("Cancel"))),
            Step::Installed => (c!("Open"), Some(c!("Close"))),
            Step::Remove => (c!("Uninstall"), Some(c!("Cancel"))),
            Step::Removed => (c!("Close"), None),
        }
    }

    pub fn draw(&mut self) -> bool {
        let (title, version, body) = self.texts();
        let (main, other) = self.buttons();
        let (width, height) = self.step.size();
        let f = &mut self.frame;
        if !f.begin() {
            return false;
        }
        f.c.logo(rect(28.0, 24.0, 44.0, 44.0));
        let y = if version.is_empty() { 31.0 } else { 20.0 };
        f.c.write(title, heading(2000), TEXT, rect(88.0, y, width - 116.0, 30.0), Align::Leading);
        f.c.write(&version, SMALL, MUTED, rect(88.0, 49.0, width - 116.0, 20.0), Align::Leading);
        let mut y = 90.0;
        if self.step == Step::Language {
            let l: Vec<(&str, Action)> =
                lang::listed().into_iter().map(|i| (lang::LANGS[i].1, Action::Lang(i))).collect();
            let k = rect(28.0, y, width - 56.0, height - y - 78.0);
            f.choices(k, Area::Langs, &mut self.scroll, Action::Lang(lang::selected()), &l);
        } else {
            y += f.c.write_wrapped(body, NORMAL, MUTED, 28.0, 90.0, width - 56.0, Align::Leading) + 14.0;
        }
        if self.step == Step::Install {
            let width = f.c.width(c!("Desktop shortcut"), NORMAL) + 38.0;
            let k = rect(28.0, y, width, 28.0);
            let hovered = f.region(k, DESKTOP, true);
            f.checkbox(rect(k.x, y + 5.0, 18.0, 18.0), DESKTOP, self.desktop, hovered);
            f.c.write(c!("Desktop shortcut"), NORMAL, TEXT, rect(k.x + 28.0, y, width, 28.0), Align::Leading);
            f.draw_focus(k.grow(3.0), DESKTOP);
            y += 34.0;
        }
        if !self.trouble.is_empty() {
            f.c.write_wrapped(&self.trouble, SMALL, RED, 28.0, y, width - 56.0, Align::Leading);
        }
        let mut x = width - 28.0;
        for (text, look, e) in
            [(Some(main), ButtonStyle::Primary, Action::Accept), (other, ButtonStyle::Plain, Action::Cancel)]
        {
            let Some(text) = text else { continue };
            let w = f.button_width(text).max(96.0);
            x -= w;
            f.button(rect(x, height - 60.0, w, 36.0), text, look, e);
            x -= 8.0;
        }
        f.c.finish_up()
    }

    pub fn act(&mut self, e: Action) -> bool {
        self.trouble.clear();
        let result = match (e, self.step) {
            (DESKTOP, _) => {
                self.desktop = !self.desktop;
                return true;
            }
            (Action::Lang(n), Step::Language) => {
                lang::select(n);
                return true;
            }
            (Action::Accept, Step::Language) => Ok(Step::Install),
            (Action::Accept, Step::Install) => {
                install(&self.places, &PathBuf::from(exe_path()), self.desktop).map(|_| {
                    Prefs::keep_language();
                    Step::Installed
                })
            }
            (Action::Accept, Step::Installed) => match std::process::Command::new(self.places.exe()).spawn() {
                Ok(_) => return false,
                Err(e) => Err(io_error(e)),
            },
            (Action::Accept, Step::Remove) if in_use() => Err(c!("Close RustDebloat and try again.").into()),
            (Action::Accept, Step::Remove) => remove(&self.places, std::process::id()).map(|_| Step::Removed),
            _ => return false,
        };
        match result {
            Ok(next) => self.step = next,
            Err(t) => self.trouble = t,
        }
        true
    }

    fn walk(&mut self, by: isize) {
        let l = lang::listed();
        let n = l.iter().position(|i| *i == lang::selected()).unwrap_or(0);
        let n = n.saturating_add_signed(by).min(l.len() - 1);
        lang::select(l[n]);
        self.scroll.show(n as f32 * ENTRY, ENTRY);
        self.scroll.pos = self.scroll.target;
        if self.frame.focus_visible {
            self.frame.focus = Some(Action::Lang(l[n]));
        }
    }

    fn wheel(&mut self, lines: f32) {
        self.scroll.go(self.scroll.target - lines * ENTRY);
        self.scroll.pos = self.scroll.target;
    }

    fn next_focus(&mut self, back: bool) {
        let l: Vec<Action> = self.frame.regions.iter().map(|b| b.e).collect();
        let order: Vec<Action> = [Action::Lang(lang::selected()), DESKTOP, Action::Cancel, Action::Accept]
            .into_iter()
            .filter(|e| l.contains(e))
            .collect();
        let step = if back { order.len() - 1 } else { 1 };
        let now = self.frame.focus.and_then(|e| order.iter().position(|o| *o == e));
        self.frame.focus =
            Some(order[now.map_or(if back { order.len() - 1 } else { 0 }, |n| (n + step) % order.len())]);
        self.frame.focus_visible = true;
    }
}

fn in_use() -> bool {
    unsafe { FindWindowW(w!("RustDebloat"), PCWSTR::null()) }.is_ok_and(|h| !h.is_invalid())
}

struct Window {
    h: HWND,
    sheet: Sheet,
    pressed: Option<Action>,
}

thread_local! { static W: RefCell<Option<Window>> = const { RefCell::new(None) }; }

fn with_window<T>(f: impl FnOnce(&mut Window) -> T) -> Option<T> {
    W.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

impl Window {
    fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.h) }.max(96) as f32 / 96.0
    }
    fn draw(&mut self) {
        let (scale, mut r) = (self.scale(), RECT::default());
        let _ = unsafe { GetClientRect(self.h, &mut r) };
        for _ in 0..2 {
            let c = &mut self.sheet.frame.c;
            if c.to_window(self.h, r.right as u32, r.bottom as u32, scale).is_ok() && self.sheet.draw() {
                break;
            }
            self.sheet.frame.c.release();
        }
    }
    fn place(&self, l: LPARAM) -> (f32, f32) {
        let (x, y) = ((l.0 & 0xFFFF) as i16 as f32, (l.0 >> 16 & 0xFFFF) as i16 as f32);
        (x / self.scale(), y / self.scale())
    }
    fn under(&self, l: LPARAM) -> Option<Action> {
        let (x, y) = self.place(l);
        self.sheet.frame.locate(x, y).map(|b| b.e)
    }
}

fn fit(h: HWND) {
    let (width, height) = size(h, unsafe { GetDpiForWindow(h) });
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    if (r.right - r.left, r.bottom - r.top) != (width, height) {
        let (x, y) = ((r.left + r.right - width) / 2, (r.top + r.bottom - height) / 2);
        let _ = unsafe { SetWindowPos(h, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE) };
    }
}

fn renew(h: HWND) {
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

fn do_it(h: HWND, e: Option<Action>) {
    let stay = e.is_none_or(|e| with_window(|w| w.sheet.act(e)).unwrap_or(true));
    if stay {
        fit(h);
        renew(h);
    } else {
        let _ = unsafe { DestroyWindow(h) };
    }
}

fn size(h: HWND, dpi: u32) -> (i32, i32) {
    let scale = dpi.max(96) as f32 / 96.0;
    let (width, height) = with_window(|w| w.sheet.step.size()).unwrap_or((WIDTH, HEIGHT));
    let mut r = RECT { left: 0, top: 0, right: (width * scale) as i32, bottom: (height * scale) as i32 };
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32);
        let _ = AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE(0), dpi.max(96));
    }
    (r.right - r.left, r.bottom - r.top)
}

fn work(p: &Places, step: Step) -> Res<()> {
    match step {
        Step::Remove if in_use() => Err(c!("Close RustDebloat and try again.").into()),
        Step::Remove => remove(p, std::process::id()),
        _ => install(p, &PathBuf::from(exe_path()), p.is_mine(&p.links()[1])),
    }
}

pub fn run(step: Step, quiet: bool) -> i32 {
    com();
    Prefs::read();
    let places = Places::own();
    if quiet {
        return cli::report(work(&places, step));
    }
    match open(step, places, true) {
        Ok(_) => {
            let mut m = MSG::default();
            unsafe {
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
            }
            0
        }
        Err(e) => {
            window::error_box(&e.message());
            1
        }
    }
}

fn open(step: Step, places: Places, shown: bool) -> windows::core::Result<HWND> {
    unsafe {
        let myself: HINSTANCE = GetModuleHandleW(None)?.into();
        let icon = LoadImageW(Some(myself), PCWSTR(1 as *const u16), IMAGE_ICON, 0, 0, LR_SHARED | LR_DEFAULTSIZE)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(message),
            hInstance: myself,
            hIcon: HICON(icon.0),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: CreateSolidBrush(COLORREF(theme::reversed(BACKDROP))),
            lpszClassName: w!("RustDebloatSetup"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let (x, y) = (CW_USEDEFAULT, CW_USEDEFAULT);
        let none = WINDOW_EX_STYLE(0);
        let h = CreateWindowExW(
            none,
            class.lpszClassName,
            w!("RustDebloat"),
            style,
            x,
            y,
            480,
            320,
            None,
            None,
            Some(myself),
            None,
        )?;
        window::outline_in(h);
        let bar = COLORREF(theme::reversed(BACKDROP));
        let _ = DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, &bar as *const _ as *const _, 4);
        let sheet = Sheet::new(Frame::new(Painter::new()?), places, step);
        W.set(Some(Window { h, sheet, pressed: None }));
        let (width, height) = size(h, GetDpiForWindow(h));
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
        let a = m.rcWork;
        let (x, y) = ((a.left + a.right - width) / 2, (a.top + a.bottom - height) / 2);
        SetWindowPos(h, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE)?;
        if shown {
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetForegroundWindow(h);
        }
        Ok(h)
    }
}

unsafe extern "system" fn message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => unsafe {
            let mut s = PAINTSTRUCT::default();
            BeginPaint(h, &mut s);
            with_window(|w| w.draw());
            let _ = EndPaint(h, &s);
        },
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            let changed = with_window(|w| {
                if let (Some(grip), WM_MOUSEMOVE) = (w.sheet.grip, m) {
                    w.sheet.scroll.drag(w.place(l).1, grip);
                    return true;
                }
                let hot = if m == WM_MOUSEMOVE { w.under(l) } else { None };
                std::mem::replace(&mut w.sheet.frame.hot, hot) != hot
            });
            if changed == Some(true) {
                renew(h);
            }
            if m == WM_MOUSEMOVE {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut t) };
            }
        }
        WM_LBUTTONDOWN => {
            with_window(|w| {
                w.sheet.frame.focus_visible = false;
                w.pressed = w.under(l);
                if w.pressed.take_if(|e| matches!(e, Action::Bar(_))).is_some() {
                    let (y, scroll) = (w.place(l).1, &mut w.sheet.scroll);
                    let grip = scroll.grab(y);
                    scroll.drag(y, grip);
                    w.sheet.grip = Some(grip);
                    unsafe { SetCapture(h) };
                }
            });
            renew(h);
        }
        WM_MOUSEWHEEL => {
            let lines = (w.0 >> 16) as u16 as i16 as f32 / 40.0;
            with_window(|w| w.sheet.wheel(lines));
            renew(h);
        }
        WM_CAPTURECHANGED => {
            with_window(|w| w.sheet.grip = None);
        }
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            let e = with_window(|w| w.pressed.take().filter(|e| w.under(l) == Some(*e))).flatten();
            do_it(h, e);
        }
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(w.0 as u16);
            let focus = with_window(|w| w.sheet.frame.focus.filter(|_| w.sheet.frame.focus_visible)).flatten();
            match key {
                VK_ESCAPE => do_it(h, Some(Action::Cancel)),
                VK_RETURN => do_it(h, Some(focus.unwrap_or(Action::Accept))),
                VK_SPACE => do_it(h, focus),
                VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END => {
                    let by = match key {
                        VK_UP => -1,
                        VK_DOWN => 1,
                        VK_PRIOR => -8,
                        VK_NEXT => 8,
                        VK_HOME => -1000,
                        _ => 1000,
                    };
                    with_window(|w| {
                        if w.sheet.step == Step::Language {
                            w.sheet.walk(by);
                        }
                    });
                    renew(h);
                }
                VK_TAB => {
                    let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    with_window(|w| w.sheet.next_focus(back));
                    renew(h);
                }
                _ => {}
            }
        }
        WM_DPICHANGED => unsafe {
            let r = &*(l.0 as *const RECT);
            let (width, height) = size(h, (w.0 & 0xFFFF) as u32);
            let _ = SetWindowPos(h, None, r.left, r.top, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
            renew(h);
        },
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    LRESULT(0)
}

#[cfg(feature = "selftest")]
fn settles(h: HWND) -> usize {
    let (started, mut m, mut n) = (std::time::Instant::now(), MSG::default(), 0);
    while started.elapsed().as_millis() < 300 {
        while started.elapsed().as_millis() < 300 && unsafe { PeekMessageW(&mut m, Some(h), 0, 0, PM_REMOVE) }.as_bool()
        {
            n += 1;
            unsafe { DispatchMessageW(&m) };
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    n
}

#[cfg(feature = "selftest")]
fn check_window(r: &mut crate::selftest::Report, places: Places) {
    let h = open(Step::Install, places, false).unwrap();
    settles(h);
    let send = |m: u32, w: usize, l: isize| unsafe { SendMessageW(h, m, Some(WPARAM(w)), Some(LPARAM(l))) };
    for (name, m) in [("the mouse moves over it", WM_MOUSEMOVE), ("the mouse leaves it", WM_MOUSELEAVE)] {
        send(m, 0, 20 << 16 | 20);
        let n = settles(h);
        r.check(n < 10, format!("the window comes to rest after {name}: {n} messages"));
    }
    for i in 0..40 {
        let _ = unsafe { SetWindowPos(h, None, i * 30 - 500, i * 10, 200 + i * 40, 100 + i * 20, SWP_NOACTIVATE) };
    }
    let mut small = RECT { left: 10, top: 10, right: 20, bottom: 20 };
    send(WM_DPICHANGED, 144 << 16 | 144, &raw mut small as isize);
    let mut now = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut now) };
    r.check(
        now.right == (WIDTH * 1.5) as i32 && now.bottom >= (HEIGHT * 1.5) as i32,
        format!("it follows the scale of another screen: {}x{}", now.right, now.bottom),
    );
    let n = settles(h);
    r.check(n < 30, format!("it comes to rest after moving and resizing: {n} messages"));
    let _ = unsafe { DestroyWindow(h) };
    settles(HWND::default());
    W.set(None);
}

#[cfg(feature = "selftest")]
fn waits(done: &dyn Fn() -> bool) -> bool {
    let last = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !done() && std::time::Instant::now() < last {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    done()
}

#[cfg(feature = "selftest")]
fn check_quiet(r: &mut crate::selftest::Report, folder: &Path) {
    let folder = folder.join("quiet");
    let p = Places::under(&folder);
    let start = |exe: &Path, a: &[&str]| {
        let done = std::process::Command::new(exe).args(a).env("RUSTDEBLOAT_TEST_PLACES", &folder).output().unwrap();
        (done.status.code().unwrap_or(-1), String::from_utf8_lossy(&done.stdout).trim().to_string())
    };
    let from = folder.join("kuzey1337.RustDebloat.exe");
    std::fs::copy(exe_path(), &from).unwrap();
    let first = start(&from, &["--setup", "--quiet"]);
    let [menu, desktop] = p.links();
    r.check(first == (0, String::new()) && p.exe().exists(), format!("it installs without a window {first:?}"));
    r.check(p.is_mine(&menu) && !desktop.exists(), "a quiet setup leaves the desktop alone");
    link(&desktop, &p.exe()).unwrap();
    let again = start(&from, &["--setup", "--quiet"]);
    r.check(again.0 == 0 && p.is_mine(&desktop), format!("a newer version keeps the desktop shortcut {again:?}"));
    let command = Key::hkcu().look(&p.key).and_then(|k| k.s("QuietUninstallString")).unwrap_or_default();
    r.check(
        command == format!("\"{}\" --uninstall --quiet", p.exe().display()),
        format!("Windows knows how: {command}"),
    );
    let busy = in_use();
    let gone = start(&p.exe(), &["--uninstall", "--quiet"]);
    if busy {
        r.check(gone.0 == 1 && !gone.1.is_empty() && p.exe().exists(), format!("an open window stops it {gone:?}"));
        r.check(remove(&p, 0).is_ok(), "and it goes afterwards");
    } else {
        r.check(gone == (0, String::new()), format!("it goes without a window {gone:?}"));
    }
    let nothing = || !p.home.exists() && !menu.exists() && !desktop.exists() && Key::hkcu().look(&p.key).is_none();
    r.check(waits(&nothing), "and leaves nothing behind");
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, folder: &Path) {
    let places = || Places::under(folder);
    let Places { key, classes, .. } = places();
    check_window(r, places());
    let names = [("RustDebloat-Setup.exe", true), ("rustdebloat-setup (1).exe", true), (FILE, false)];
    r.check(names.iter().all(|(n, yes)| is_setup(Path::new(n)) == *yes), "only the setup file opens the setup");

    let read = |a: &[&str], exe: &str| asked(&a.iter().map(|m| m.to_string()).collect::<Vec<_>>(), Path::new(exe));
    r.check(
        read(&[], "RustDebloat-Setup.exe") == Some((Step::Language, false))
            && read(&["--quiet"], "RustDebloat-Setup.exe") == Some((Step::Language, true))
            && read(&["--setup", "--quiet"], "kuzey1337.RustDebloat.exe") == Some((Step::Language, true))
            && read(&["--uninstall"], FILE) == Some((Step::Remove, false))
            && read(&["--uninstall", "--quiet"], FILE) == Some((Step::Remove, true)),
        "the setup is found by its name and by what it is told",
    );
    r.check(
        [&["--quiet"][..], &[], &["--setup", "now"], &["--watch"]].iter().all(|a| read(a, FILE).is_none()),
        "anything else opens the program",
    );
    check_quiet(r, folder);

    let from = folder.join("RustDebloat-Setup.exe");
    std::fs::copy(system32().join("ping.exe"), &from).unwrap();
    std::fs::write(format!("{}:Zone.Identifier", from.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    let mut s = Sheet::new(Frame::new(Painter::new().unwrap()), places(), Step::Install);
    let p = places();
    let mut shoot = |s: &mut Sheet, name: &str| {
        let (width, height) = s.step.size();
        for (n, short) in crate::lang::LANGS.iter().enumerate() {
            crate::lang::select(n);
            s.frame.c.scale = 1.5;
            s.scroll = Scroll::default();
            let image = s.frame.c.to_image((width * 1.5) as u32, (height * 1.5) as u32).unwrap();
            let drawn = s.draw();
            let _ = crate::render::write_png(&image, &folder.join(format!("{name}-{}.png", short.0)));
            let mut l: Vec<_> = s.frame.regions.iter().map(|b| b.k).collect();
            l.sort_by(|a, b| a.x.total_cmp(&b.x));
            let fits = l.iter().all(|k| k.x >= 20.0 && k.right() <= width - 20.0 && k.bottom() <= height - 20.0);
            let apart =
                l.windows(2).all(|k| k[0].right() <= k[1].x || k[0].bottom() <= k[1].y || k[1].bottom() <= k[0].y);
            r.check(drawn && fits && apart, format!("{name} in {} fits", short.0));
        }
        crate::lang::select(0);
    };
    s.step = Step::Language;
    shoot(&mut s, "0-language");
    let last = lang::LANGS.len() - 1;
    let picked = s.act(Action::Lang(last)) && lang::selected() == last;
    s.act(Action::Lang(0));
    let asked = picked && s.act(Action::Accept) && s.step == Step::Install;
    shoot(&mut s, "1-install");
    s.step = Step::Installed;
    shoot(&mut s, "2-installed");
    s.step = Step::Remove;
    s.trouble = c!("Close RustDebloat and try again.").into();
    shoot(&mut s, "3-remove");
    (s.step, s.trouble) = (Step::Removed, String::new());
    shoot(&mut s, "4-removed");

    r.check(asked, "the setup asks for the language first");
    s.step = Step::Language;
    let l = lang::listed();
    s.walk(-1000);
    let first = s.draw() && lang::selected() == l[0] && s.scroll.pos == 0.0;
    s.walk(1000);
    let seen = |s: &Sheet, n: usize| s.frame.regions.iter().any(|b| b.e == Action::Lang(n));
    let last = s.draw() && lang::selected() == l[l.len() - 1] && seen(&s, l[l.len() - 1]) && !seen(&s, l[0]);
    r.check(first && last, "the arrow keys reach every language");
    s.wheel(100.0);
    r.check(s.draw() && seen(&s, l[0]) && lang::selected() == l[l.len() - 1], "the wheel only moves the list");
    lang::select(0);
    s.step = Step::Install;
    let done = install(&p, &from, true);
    let [menu, desktop] = p.links();
    let exact = std::fs::read(p.exe()).ok() == std::fs::read(&from).ok();
    r.check(done.is_ok() && exact, format!("it installs {done:?}"));
    r.check(p.is_mine(&menu) && p.is_mine(&desktop), "both shortcuts open it");
    r.check(p.version().as_deref() == Some(update::CURRENT), "Windows lists it");
    r.check(
        std::fs::metadata(format!("{}:Zone.Identifier", p.exe().display())).is_err(),
        "the copy isn't marked as a download",
    );
    let command = Key::hkcu().look(&key).and_then(|k| k.s("UninstallString")).unwrap_or_default();
    r.check(command == format!("\"{}\" --uninstall", p.exe().display()), format!("its uninstall command: {command}"));
    let of = |y: &str| Key::hkcu().look(&format!("{classes}\\{y}")).and_then(|k| k.s("")).unwrap_or_default();
    let opener = of("RustDebloat.File\\shell\\open\\command");
    r.check(
        of(".rustdebloat") == KIND && opener == format!("\"{}\" \"%1\"", p.exe().display()),
        format!("its files open with it: {opener}"),
    );

    let mut running = std::process::Command::new(p.exe())
        .args(["-n", "30", "127.0.0.1"])
        .creation_flags(command::NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::fs::write(&from, "newer").unwrap();
    let again = install(&p, &from, false);
    let now = std::fs::read_to_string(p.exe()).unwrap_or_default();
    r.check(again.is_ok() && now == "newer", format!("it installs over a running copy {again:?}"));
    r.check(menu.exists() && !desktop.exists(), "without the tick the desktop shortcut goes");
    std::fs::write(&desktop, "mine").unwrap();
    let kept = install(&p, &from, false).is_ok() && desktop.exists();
    r.check(kept, "a shortcut that opens something else stays");

    std::fs::write(p.home.join("notes.txt"), "mine").unwrap();
    let gone = remove(&p, running.id());
    r.check(gone.is_ok() && !menu.exists() && desktop.exists(), format!("the shortcut goes {gone:?}"));
    r.check(Key::hkcu().look(&key).is_none(), "Windows doesn't list it any more");
    let empty = Key::hkcu().look(&classes).is_none_or(|k| k.is_blank());
    r.check(empty, "its files don't point to it any more");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    r.check(p.exe().exists(), "the file waits for the program to close");
    let _ = running.kill();
    let _ = running.wait();
    let files = || std::fs::read_dir(&p.home).map(|l| l.count()).unwrap_or(0);
    r.check(waits(&|| files() == 1), "only the file that isn't ours is left");
    let _ = std::fs::remove_file(p.home.join("notes.txt"));
    let other = |k: &str, text: &str| {
        let _ = Key::hkcu().make(&format!("{classes}\\{k}")).and_then(|k| k.write("", &RegValue::string(1, text)));
    };
    let whole = install(&p, &from, false).and_then(|_| {
        other(".rustdebloat", "Another.App");
        remove(&p, running.id())
    });
    r.check(whole.is_ok() && waits(&|| !p.home.exists()), format!("nothing is left of it {whole:?}"));
    r.check(of(".rustdebloat") == "Another.App", "a choice made for another program stays");
    let _ = Key::hkcu().delete_branch(&classes);
}
