use crate::common::*;
use crate::frame::Frame;
use crate::prefs::{Prefs, SIZES, zoom};
use crate::profile::{self, Wanted};
use crate::render::{Painter, Rect, rect};
use crate::scan::ScanResult;
use crate::screens::{TOP, search_box};
use crate::tools::FileKind;
use crate::ui::*;
use crate::{c, theme};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{EM_LIMITTEXT, EM_SETCUEBANNER, EM_SETSEL, MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PICKFOLDERS, FileOpenDialog,
    FileSaveDialog, IFileDialog, SHAppBarMessage, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, w};

const MESSAGE: u32 = WM_APP + 1;
const HINT_TIMER: usize = 1;
const CLOCK_TIMER: usize = 2;
const CLOSE_TIMER: usize = 3;
const LONGEST_FIELD: usize = 250;

struct Window {
    h: HWND,
    a: Ui,
    inbox: Receiver<Message>,
    has_message: Arc<AtomicBool>,
    scale: f32,
    edit: HWND,
    name: HWND,
    name_at: Option<Rect>,
    last_draw: Instant,
    is_scrolling: bool,
    hint_pending: Option<Action>,
    is_tracking: bool,
    clock: Option<u32>,
}

thread_local! { static P: RefCell<Option<Window>> = const { RefCell::new(None) }; }

fn with_window<T>(f: impl FnOnce(&mut Window) -> T) -> Option<T> {
    P.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

fn renew(h: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}
fn x_y(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xFFFF) as i16 as i32, (l.0 >> 16 & 0xFFFF) as i16 as i32)
}
fn client(h: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(h, &mut r);
    }
    (r.right.max(0) as u32, r.bottom.max(0) as u32)
}

pub fn error_box(m: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(m), &HSTRING::from(c!("RustDebloat hit an unexpected error")), MB_ICONERROR)
    };
}

pub fn run(presets: Option<ScanResult>, prefs: Prefs, file: Option<PathBuf>) -> i32 {
    let (tx, inbox) = channel();
    let has_message = Arc::new(AtomicBool::new(false));
    let window_id = Arc::new(std::sync::atomic::AtomicIsize::new(0));
    let (v, n) = (has_message.clone(), window_id.clone());
    let messenger = Messenger {
        tx,
        wake: Arc::new(move || {
            let h = n.load(Ordering::Acquire);
            if h != 0 && !v.swap(true, Ordering::AcqRel) {
                unsafe {
                    let _ = PostMessageW(Some(HWND(h as *mut _)), MESSAGE, WPARAM(0), LPARAM(0));
                }
            }
        }),
    };

    std::thread::spawn(|| {
        crate::games::recover();
        crate::update::tidy();
        crate::setup::refresh();
    });
    let t = messenger.clone();
    std::thread::spawn(move || {
        com();
        t.send(Message::Scanned(match presets {
            Some(s) => Ok(s),
            None => ScanResult::run_scan(),
        }));
    });
    match build_window(messenger, inbox, has_message, &window_id, prefs, file.as_deref()) {
        Ok(()) => main_loop(),
        Err(e) => {
            error_box(&e.message());
            1
        }
    }
}

fn build_window(
    messenger: Messenger,
    inbox: Receiver<Message>,
    has_message: Arc<AtomicBool>,
    num: &std::sync::atomic::AtomicIsize,
    prefs: Prefs,
    file: Option<&Path>,
) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let myself: HINSTANCE = GetModuleHandleW(None)?.into();
        let icon = |side: i32| {
            LoadImageW(Some(myself), PCWSTR(1 as *const u16), IMAGE_ICON, side, side, LR_SHARED)
                .map(|h| HICON(h.0))
                .unwrap_or_default()
        };
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(message),
            hInstance: myself,
            hIcon: icon(GetSystemMetrics(SM_CXICON)),
            hIconSm: icon(GetSystemMetrics(SM_CXSMICON)),
            hbrBackground: CreateSolidBrush(COLORREF(theme::reversed(theme::BACKDROP))),
            lpszClassName: w!("RustDebloat"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let h = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("RustDebloat"),
            w!("RustDebloat"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1240,
            780,
            None,
            None,
            Some(myself),
            None,
        )?;
        let dpi = GetDpiForWindow(h) as f32 / 96.0;
        let mut scale = dpi * SIZES[prefs.size].1;
        outline_in(h);
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cyTopHeight: 1, ..Default::default() });

        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
        let a = m.rcWork;
        let frame_width = GetSystemMetricsForDpi(SM_CXSIZEFRAME, GetDpiForWindow(h))
            + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, GetDpiForWindow(h));
        let width = ((1240.0 * scale.max(dpi)) as i32 + 2 * frame_width).min(a.right - a.left);
        let height = ((780.0 * scale.max(dpi)) as i32 + frame_width).min(a.bottom - a.top);
        SetWindowPos(
            h,
            None,
            a.left + (a.right - a.left - width) / 2,
            a.top + (a.bottom - a.top - height) / 2,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )?;
        scale = find_scale(h, &prefs, scale);

        let field = || {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                PCWSTR::null(),
                WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                10,
                10,
                Some(h),
                None,
                Some(myself),
                None,
            )
        };
        let (edit, name) = (field()?, field()?);

        let mut animation = BOOL(1);
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut animation as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let lively = prefs.animations.unwrap_or(animation.as_bool());
        let mut a = Ui::new(Frame::new(Painter::new()?), messenger, prefs);
        a.animate(lively);
        if a.prefs.updates {
            a.ask_release();
        }
        a.frame.c.scale = scale;
        if let Some(y) = file {
            a.open_setup(Wanted::read(y));
        }

        if let Ok(x) = inbox.recv_timeout(Duration::from_millis(150)) {
            a.handle_message(x);
        }
        P.set(Some(Window {
            h,
            a,
            inbox,
            has_message,
            scale,
            edit,
            name,
            name_at: None,
            last_draw: Instant::now(),
            is_scrolling: false,
            hint_pending: None,
            is_tracking: false,
            clock: None,
        }));
        place_edit();
        num.store(h.0 as isize, Ordering::Release);
        let _ = ShowWindow(h, SW_SHOW);
        let _ = UpdateWindow(h);
        let _ = PostMessageW(Some(h), MESSAGE, WPARAM(0), LPARAM(0));
        Ok(())
    }
}

fn find_scale(h: HWND, t: &Prefs, present: f32) -> f32 {
    let dpi = unsafe { GetDpiForWindow(h) } as f32 / 96.0;
    let (width, height) = client(h);
    if width == 0 || height == 0 {
        return present;
    }
    dpi * zoom(t.size, width as f32 / dpi, height as f32 / dpi)
}
pub fn outline_in(h: HWND) {
    let (dark, rim) = (theme::current().dark as i32, COLORREF(theme::reversed(theme::WINDOW_RIM)));
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &rim as *const _ as *const _, 4);
    }
}

fn main_loop() -> i32 {
    let mut m = MSG::default();
    unsafe {
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_KEYDOWN && key_down(&m) {
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    m.wParam.0 as i32
}

fn key_down(m: &MSG) -> bool {
    let vk = m.wParam.0 as u32;
    let held = |t: VIRTUAL_KEY| unsafe { GetKeyState(t.0 as i32) } < 0;
    let ctrl = held(VK_CONTROL);
    let use_brush = with_window(|p| {
        let (searching, naming) = (m.hwnd == p.edit, m.hwnd == p.name);
        let passed = vk == 9 || vk == 27 || searching && vk == 0x46 && ctrl || naming && vk == 13;
        if (searching || naming) && !passed {
            return None;
        }
        if searching {
            p.a.frame.focus = Some(Action::Search);
        } else if naming {
            let enters = p.a.dialog.as_ref().is_some_and(|d| d.enter.is_some());
            p.a.frame.focus = Some(match vk {
                13 if enters => Action::Enter,
                13 => Action::Accept,
                _ => Action::Name,
            });
        }
        let r = p.a.key_down(vk, ctrl, held(VK_SHIFT));

        let stays = p.a.requests.iter().any(|i| matches!(i, Request::FocusSearch | Request::FocusName));
        Some((r || naming, (searching || naming) && r && !stays, p.h))
    });
    let Some(Some((r, refocus, h))) = use_brush else { return false };
    if refocus {
        unsafe {
            let _ = SetFocus(Some(h));
        }
    }
    if r {
        handle(h);
    }
    r
}

fn handle(h: HWND) {
    loop {
        let Some(i) =
            with_window(|p| if p.a.requests.is_empty() { None } else { Some(p.a.requests.remove(0)) }).flatten()
        else {
            break;
        };
        let edit = with_window(|p| p.edit).unwrap_or_default();
        unsafe {
            match i {
                Request::Close => {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                Request::Minimize => {
                    let _ = ShowWindow(h, SW_MINIMIZE);
                }
                Request::Maximize => {
                    let _ = ShowWindow(h, if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                }
                Request::ClearSearch => {
                    let _ = SetWindowTextW(edit, w!(""));
                }
                Request::FocusSearch => {
                    let _ = ShowWindow(edit, SW_SHOW);
                    let _ = SetFocus(Some(edit));
                    SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                Request::FocusName => {
                    let name = with_window(|p| p.name).unwrap_or_default();
                    if IsWindowVisible(name).as_bool() {
                        let _ = SetFocus(Some(name));
                    }
                }
                Request::FillName(text) => {
                    let name = with_window(|p| p.name).unwrap_or_default();
                    let _ = SetWindowTextW(name, &HSTRING::from(text));
                }
                Request::Pick(kind) => {
                    if let Some(y) = ask_path(h, Ask::Open(kind)) {
                        with_window(|p| p.a.picked(kind, &y));
                    }
                }
                Request::SaveText(name, text, note) => {
                    if let Some(y) = ask_path(h, Ask::Save(&name, FileKind::Data)) {
                        let r = std::fs::write(y, text).map_err(io_error);
                        with_window(|p| match r {
                            Ok(()) => p.a.message(c!("Saved"), note),
                            Err(e) => p.a.message(c!("Couldn't save"), &e),
                        });
                    }
                }
                Request::SaveIso(name) => {
                    if let Some(y) = ask_path(h, Ask::Save(&name, FileKind::Iso)) {
                        with_window(|p| p.a.build_iso(y.into()));
                    }
                }
                Request::OpenFile => {
                    if let Some(y) = ask_path(h, Ask::Open(FileKind::Setup)) {
                        with_window(|p| p.a.open_setup(Wanted::read(y.as_ref())));
                    }
                }
                Request::PickFolder => {
                    if let Some(y) = ask_path(h, Ask::Folder) {
                        with_window(|p| p.a.protect_folder(y));
                    }
                }
                Request::Restart => match crate::update::restart() {
                    Ok(()) => {
                        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    Err(e) => _ = with_window(|p| p.a.message(c!("Something went wrong"), &e)),
                },
                Request::Appearance => {
                    with_window(|p| p.scale = find_scale(h, &p.a.prefs, p.scale));
                    place_edit();
                    outline_in(h);
                    let _ = InvalidateRect(Some(edit), None, true);
                }
                Request::SaveFile(name, wanted) => {
                    if let Some(y) = ask_path(h, Ask::Save(&name, FileKind::Setup)) {
                        let r = std::fs::write(y, wanted.text()).map_err(io_error);
                        with_window(|p| match r {
                            Ok(()) => p.a.saved(&wanted),
                            Err(e) => p.a.message(c!("Couldn't save"), &e),
                        });
                    }
                }
            }
        }
    }
    show_edit();
    renew(h);
}

fn show_edit() {
    let Some((h, edit, show)) = with_window(|p| {
        let focused = unsafe { GetFocus() } == p.edit;
        let show = !p.a.covered() && (focused || !p.a.search.is_empty());
        p.a.native_search = show;
        (p.h, p.edit, show)
    }) else {
        return;
    };
    unsafe {
        if IsWindowVisible(edit).as_bool() != show {
            if !show && GetFocus() == edit {
                let _ = SetFocus(Some(h));
            }
            let _ = ShowWindow(edit, if show { SW_SHOWNA } else { SW_HIDE });
        }
    }
}

fn place_edit() {
    let k = search_box();
    if let Some(edit) = with_window(|p| p.edit) {
        put_edit(edit, rect(k.x + 36.0, k.y, k.w - 44.0, k.h));
    }
    with_window(|p| p.name_at = None);
}

fn place_name(h: HWND) {
    let Some((name, wanted, placed, text, hint, most)) = with_window(|p| {
        let wanted = p.a.field.filter(|_| p.a.covered());
        let d = p.a.dialog.as_ref();
        let text = d.and_then(|d| d.input.clone()).unwrap_or_default();
        let hint = d.map(|d| d.hint).filter(|m| !m.is_empty()).unwrap_or(c!("Name"));
        let most = if d.is_some_and(|d| d.tool.is_some()) { LONGEST_FIELD } else { profile::LONGEST };
        let ready = !p.is_scrolling || p.name_at.is_some();
        let placed = std::mem::replace(&mut p.name_at, wanted.filter(|_| ready));
        (p.name, wanted.filter(|_| ready), placed, text, hint, most)
    }) else {
        return;
    };
    let shown = unsafe { IsWindowVisible(name) }.as_bool();
    match wanted {
        Some(k) => {
            if placed != Some(k) {
                put_edit(name, rect(k.x + 12.0, k.y, k.w - 24.0, k.h));
            }
            if !shown {
                with_window(|p| p.a.native_name = true);
                unsafe {
                    SendMessageW(name, EM_LIMITTEXT, Some(WPARAM(most)), None);
                    let hint = HSTRING::from(hint);
                    SendMessageW(name, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(hint.as_ptr() as isize)));
                    let _ = SetWindowTextW(name, &HSTRING::from(text));
                    let _ = ShowWindow(name, SW_SHOWNA);
                    let _ = SetFocus(Some(name));
                }
                renew(h);
            }
        }
        None if shown => {
            with_window(|p| p.a.native_name = false);
            unsafe {
                if GetFocus() == name {
                    let _ = SetFocus(Some(h));
                }
                let _ = ShowWindow(name, SW_HIDE);
            }
            renew(h);
        }
        None => {}
    }
}

fn put_edit(edit: HWND, k: Rect) {
    let Some((scale, family)) = with_window(|p| (p.scale, p.a.frame.c.font().clone())) else { return };
    let height = 20.0;
    unsafe {
        let f = CreateFontW(
            -(14.0 * scale).round() as i32,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            &family,
        );
        let old = SendMessageW(edit, WM_GETFONT, None, None);
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(0)));
        if old.0 != 0 {
            let _ = DeleteObject(HGDIOBJ(old.0 as *mut _));
        }
        let n = |v: f32| (v * scale).round() as i32;
        let _ = MoveWindow(edit, n(k.x), n(k.y + (k.h - height) / 2.0 - 0.5), n(k.w), n(height), false);
    }
}

enum Ask<'a> {
    Open(FileKind),
    Save(&'a str, FileKind),
    Folder,
}

fn file_types(kind: FileKind, open: bool) -> (&'static str, String, &'static str) {
    match kind {
        FileKind::Setup => {
            let own = format!("*.{}", profile::EXTENSION);
            (c!("RustDebloat file"), if open { format!("{own};*.json") } else { own }, profile::EXTENSION)
        }
        FileKind::Data => (c!("RustDebloat file"), "*.json".into(), "json"),
        FileKind::Program => (c!("Program"), "*.exe;*.bat;*.cmd".into(), "exe"),
        FileKind::Iso => (c!("ISO file"), "*.iso".into(), "iso"),
    }
}

fn ask_path(h: HWND, ask: Ask) -> Option<String> {
    let answer = || unsafe {
        let kind = if matches!(ask, Ask::Save(..)) { &FileSaveDialog } else { &FileOpenDialog };
        let d: IFileDialog = CoCreateInstance(kind, None, CLSCTX_INPROC_SERVER)?;
        let options = d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
        match ask {
            Ask::Folder => d.SetOptions(options | FOS_PICKFOLDERS)?,
            Ask::Open(kind) | Ask::Save(_, kind) => {
                let (name, every, own) = file_types(kind, matches!(ask, Ask::Open(_)));
                let (name, every) = (HSTRING::from(name), HSTRING::from(every));
                let types = COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(every.as_ptr()) };
                d.SetOptions(options)?;
                d.SetFileTypes(&[types])?;
                d.SetDefaultExtension(&HSTRING::from(own))?;
            }
        }
        if let Ask::Save(name, _) = ask {
            d.SetFileName(&HSTRING::from(name))?;
        }
        d.Show(Some(h))?;
        let path = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = path.to_hstring();
        CoTaskMemFree(Some(path.0 as *const _));
        windows::core::Result::Ok(text.to_string())
    };
    answer().ok()
}

impl Window {
    fn place(&self, l: LPARAM) -> (f32, f32) {
        let (x, y) = x_y(l);
        (x as f32 / self.scale, y as f32 / self.scale)
    }

    fn draw(&mut self) {
        let (width, height) = client(self.h);
        if width == 0 || height == 0 {
            return;
        }
        let elapsed = self.last_draw.elapsed().as_secs_f32();
        self.last_draw = Instant::now();

        self.is_scrolling = self.a.step(if self.is_scrolling { elapsed.min(0.05) } else { 0.008 });
        for _ in 0..2 {
            if self.a.frame.c.to_window(self.h, width, height, self.scale).is_ok()
                && self.a.draw(width as f32 / self.scale, height as f32 / self.scale)
            {
                break;
            }
            self.a.frame.c.release();
        }
        self.is_scrolling |= self.a.frame.moving();
        self.set_clock();

        let mut n = POINT::default();
        let hovered = unsafe {
            let _ = GetCursorPos(&mut n);
            let ours = WindowFromPoint(n) == self.h;
            let _ = ScreenToClient(self.h, &mut n);
            ours
        };
        let place = (hovered || self.is_tracking).then_some((n.x as f32 / self.scale, n.y as f32 / self.scale));
        if self.is_scrolling || self.a.mouse(place) {
            renew(self.h);
        }
        self.build_hint();
    }

    fn build_hint(&mut self) {
        let candidate = self.a.frame.hint_candidate();
        if candidate != self.hint_pending {
            self.hint_pending = candidate;
            unsafe {
                match candidate {
                    Some(_) => _ = SetTimer(Some(self.h), HINT_TIMER, 300, None),
                    None => _ = KillTimer(Some(self.h), HINT_TIMER),
                }
            }
        }
    }

    fn set_clock(&mut self) {
        let clock = self.a.clock();
        if clock != self.clock {
            self.clock = clock;
            unsafe {
                match clock {
                    Some(ms) => _ = SetTimer(Some(self.h), CLOCK_TIMER, ms, None),
                    None => _ = KillTimer(Some(self.h), CLOCK_TIMER),
                }
            }
        }
    }

    fn track_mouse(&mut self, nc: bool) {
        if !self.is_tracking {
            self.is_tracking = true;
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: if nc { TME_LEAVE | TME_NONCLIENT } else { TME_LEAVE },
                hwndTrack: self.h,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut t);
            }
        }
    }

    fn which_part(&self, l: LPARAM) -> Option<u32> {
        let (x, y) = x_y(l);
        let mut n = POINT { x, y };
        unsafe {
            let _ = ScreenToClient(self.h, &mut n);
            let rim = GetSystemMetricsForDpi(SM_CYSIZEFRAME, GetDpiForWindow(self.h)) + 2;
            let (width, _) = client(self.h);
            if n.x < 0 || n.y < 0 || n.x >= width as i32 {
                return None;
            }
            if n.y < rim && !IsZoomed(self.h).as_bool() {
                return Some(if n.x < 2 * rim {
                    HTTOPLEFT
                } else if n.x > width as i32 - 2 * rim {
                    HTTOPRIGHT
                } else {
                    HTTOP
                });
            }
        }
        let (x, y) = (n.x as f32 / self.scale, n.y as f32 / self.scale);
        match self.a.frame.locate(x, y).map(|b| b.e) {
            Some(Action::Maximize) => Some(HTMAXBUTTON),
            Some(_) => Some(HTCLIENT),
            None if y < TOP => Some(HTCAPTION),
            None => Some(HTCLIENT),
        }
    }
}

unsafe extern "system" fn message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let default_value = || unsafe { DefWindowProcW(h, m, w, l) };
    match m {
        WM_NCCALCSIZE if w.0 != 0 => unsafe {
            let p = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
            let top = p.rgrc[0].top;
            let r = default_value();
            p.rgrc[0].top = top;
            if IsZoomed(h).as_bool() {
                let d = GetDpiForWindow(h);
                p.rgrc[0].top +=
                    GetSystemMetricsForDpi(SM_CYSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d);
                let mut b = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
                if SHAppBarMessage(ABM_GETSTATE, &mut b) as u32 & ABS_AUTOHIDE != 0 {
                    p.rgrc[0].bottom -= 2;
                }
            }
            r
        },
        WM_NCHITTEST => {
            with_window(|p| p.which_part(l)).flatten().map(|n| LRESULT(n as isize)).unwrap_or_else(default_value)
        }
        WM_GETMINMAXINFO => {
            let o = unsafe { GetDpiForWindow(h) } as f32 / 96.0;
            let b = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
            b.ptMinTrackSize = POINT { x: (876.0 * o) as i32, y: (588.0 * o) as i32 };
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            if with_window(|p| p.a.frame.regions.is_empty()) == Some(false) {
                LRESULT(1)
            } else {
                default_value()
            }
        }
        WM_PAINT => {
            unsafe {
                let mut s = PAINTSTRUCT::default();
                BeginPaint(h, &mut s);
                let is_scrolling = with_window(|p| {
                    p.draw();
                    p.is_scrolling
                });
                let _ = EndPaint(h, &s);
                place_name(h);
                if is_scrolling == Some(true) {
                    renew(h);
                    let _ = DwmFlush();
                }
            }
            LRESULT(0)
        }
        WM_SIZE => {
            let changed = with_window(|p| {
                p.a.large = w.0 as u32 == SIZE_MAXIMIZED;
                let o = find_scale(h, &p.a.prefs, p.scale);
                std::mem::replace(&mut p.scale, o) != o
            });
            if changed == Some(true) {
                place_edit();
            }
            renew(h);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            with_window(|p| p.scale = find_scale(h, &p.a.prefs, p.scale));
            place_edit();
            unsafe {
                let r = &*(l.0 as *const RECT);
                let _ = SetWindowPos(
                    h,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            renew(h);
            LRESULT(0)
        }
        MESSAGE => {
            with_window(|p| {
                p.has_message.store(false, Ordering::Release);
                while let Ok(x) = p.inbox.try_recv() {
                    p.a.handle_message(x);
                }
            });
            handle(h);
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_NCMOUSEMOVE => {
            let nc = m == WM_NCMOUSEMOVE;
            let changed = with_window(|p| {
                p.track_mouse(nc);
                let place = if nc {
                    let (x, y) = x_y(l);
                    let mut n = POINT { x, y };
                    unsafe {
                        let _ = ScreenToClient(h, &mut n);
                    }
                    (n.x as f32 / p.scale, n.y as f32 / p.scale)
                } else {
                    p.place(l)
                };
                p.a.mouse(Some(place))
            });
            if changed == Some(true) {
                renew(h);
            }
            if nc { default_value() } else { LRESULT(0) }
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            with_window(|p| {
                p.is_tracking = false;
                p.a.mouse(None);
            });
            renew(h);
            LRESULT(0)
        }
        WM_SETCURSOR if l.0 as u32 & 0xFFFF == HTCLIENT => {
            let hand = with_window(|p| {
                let s = p.a.frame.hot;
                let typed = matches!(s, Some(Action::Search | Action::Name));
                p.a.frame.regions.iter().any(|b| b.clickable && Some(b.e) == s && !typed)
            });
            unsafe {
                SetCursor(LoadCursorW(None, if hand == Some(true) { IDC_HAND } else { IDC_ARROW }).ok());
            }
            LRESULT(1)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            unsafe {
                SetCapture(h);
                let _ = SetFocus(Some(h));
            }
            with_window(|p| {
                let (x, y) = p.place(l);
                p.a.mouse(Some((x, y)));
                p.a.press(x, y)
            });
            handle(h);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            with_window(|p| {
                let (x, y) = p.place(l);
                p.a.release(x, y)
            });
            handle(h);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            with_window(|p| {
                let (x, y) = p.place(l);
                p.a.right_click(x, y)
            });
            renew(h);
            LRESULT(0)
        }

        WM_NCLBUTTONDOWN if w.0 as u32 == HTMAXBUTTON => LRESULT(0),
        WM_NCLBUTTONUP if w.0 as u32 == HTMAXBUTTON => {
            with_window(|p| p.a.perform(Action::Maximize));
            handle(h);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = (w.0 >> 16) as u16 as i16 as f32 / 120.0;
            let mut row = 3u32;
            unsafe {
                let _ = SystemParametersInfoW(
                    SPI_GETWHEELSCROLLLINES,
                    0,
                    Some(&mut row as *mut _ as *mut _),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
            }
            with_window(|p| p.a.wheel(-delta * row.min(12) as f32 * 27.0));
            renew(h);
            LRESULT(0)
        }
        WM_TIMER if w.0 == CLOSE_TIMER => {
            unsafe {
                let _ = KillTimer(Some(h), CLOSE_TIMER);
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_TIMER if w.0 == HINT_TIMER => {
            with_window(|p| {
                unsafe {
                    let _ = KillTimer(Some(h), HINT_TIMER);
                }
                p.a.frame.hint_open = p.a.frame.hint_candidate();
            });
            renew(h);
            LRESULT(0)
        }
        WM_TIMER if w.0 == CLOCK_TIMER => {
            renew(h);
            LRESULT(0)
        }
        WM_COMMAND => {
            let from = HWND(l.0 as *mut _);
            let naming = with_window(|p| p.name == from) == Some(true);
            match (w.0 >> 16) as u32 {
                EN_CHANGE => {
                    let mut b = [0u16; 256];
                    let n = unsafe { GetWindowTextW(from, &mut b) }.max(0) as usize;
                    let s = String::from_utf16_lossy(&b[..n]);
                    with_window(|p| if naming { p.a.name_changed(s) } else { p.a.search_changed(s) });
                    renew(h);
                }
                EN_SETFOCUS | EN_KILLFOCUS if !naming => {
                    with_window(|p| {
                        p.a.frame.focus_visible = false;
                        p.a.frame.focus = None;
                    });
                    show_edit();
                    renew(h);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => unsafe {
            thread_local! { static F: RefCell<(u32, HBRUSH)> = const { RefCell::new((u32::MAX, HBRUSH(std::ptr::null_mut()))) }; }
            let (backdrop, d) = (theme::reversed(theme::SURFACE), HDC(w.0 as *mut _));
            SetTextColor(d, COLORREF(theme::reversed(theme::TEXT)));
            SetBkColor(d, COLORREF(backdrop));
            LRESULT(F.with(|f| {
                let mut f = f.borrow_mut();
                if f.0 != backdrop {
                    let _ = DeleteObject(HGDIOBJ(f.1.0));
                    *f = (backdrop, CreateSolidBrush(COLORREF(backdrop)));
                }
                f.1.0 as isize
            }))
        },
        WM_CLOSE => {
            let Some(leave) = with_window(|p| p.a.leave()) else {
                unsafe { SetTimer(Some(h), CLOSE_TIMER, 100, None) };
                return LRESULT(0);
            };
            if leave == Leave::Stay {
                renew(h);
                return LRESULT(0);
            }
            if leave == Leave::AfterDownload {
                std::thread::sleep(Duration::from_millis(400));
            }
            unsafe {
                let _ = DestroyWindow(h);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => default_value(),
    }
}
