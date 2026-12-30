use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    pub color: [u32; DWORD],
}

pub const DWORD: usize = 22;
const fn place(n: u32) -> u32 {
    0x0100_0000 | n
}
pub const BACKDROP: u32 = place(0);
pub const SIDEBAR: u32 = place(1);
pub const TEXT: u32 = place(2);
pub const MUTED: u32 = place(3);
pub const ACCENT: u32 = place(4);
pub const GREEN: u32 = place(5);
pub const YELLOW: u32 = place(6);
pub const RED: u32 = place(7);
pub const DARK: u32 = place(8);
pub const SURFACE: u32 = place(9);
pub const HIGH: u32 = place(10);
pub const BRIGHT: u32 = place(11);
pub const LINE: u32 = place(12);
pub const RIM: u32 = place(13);
pub const TEXT2: u32 = place(14);
pub const TEXT3: u32 = place(15);
pub const ACCENT_LIGHT: u32 = place(16);
pub const ACTIVE: u32 = place(17);
pub const WINDOW: u32 = place(18);
pub const WINDOW_RIM: u32 = place(19);
pub const WARNING: u32 = place(20);
pub const SCRIM: u32 = place(21);

const fn mix(a: u32, b: u32, percent: u32) -> u32 {
    let (mut r, mut s) = (0, 0);
    while s < 24 {
        r |= (((a >> s & 0xFF) * (100 - percent) + (b >> s & 0xFF) * percent + 50) / 100) << s;
        s += 8;
    }
    r
}

const fn theme(id: &'static str, name: &'static str, dark: bool, t: [u32; 9]) -> Theme {
    let [backdrop, _, text, muted, accent, _, yellow, _, _] = t;
    let mut r = [0; DWORD];
    let mut i = 0;
    while i < 9 {
        r[i] = t[i];
        i += 1;
    }
    r[9] = mix(backdrop, text, 4);
    r[10] = mix(backdrop, text, 9);
    r[11] = mix(backdrop, text, 15);
    r[12] = mix(backdrop, text, 8);
    r[13] = mix(backdrop, text, 38);
    r[14] = mix(text, muted, 45);
    r[15] = mix(text, muted, 65);
    r[16] = mix(accent, if dark { 0xFFFFFF } else { 0 }, 22);
    r[17] = mix(backdrop, accent, 16);
    r[18] = mix(backdrop, text, 2);
    r[19] = mix(backdrop, text, 18);
    r[20] = mix(backdrop, yellow, 11);
    r[21] = mix(backdrop, 0, if dark { 55 } else { 70 });
    Theme { id, name, dark, color: r }
}

pub static THEMES: [Theme; 8] = [
    theme(
        "tokyo",
        "Tokyo Night",
        true,
        [0x1A1B26, 0x16161E, 0xD5DBF7, 0x8E98C2, 0x7AA2F7, 0x9ECE6A, 0xE0AF68, 0xF7768E, 0x15161E],
    ),
    theme(
        "graphite",
        "Graphite",
        true,
        [0x1E1E20, 0x18181A, 0xEDEDEF, 0xA2A2AA, 0x4CC2FF, 0x6CCB5F, 0xFFC857, 0xFF8A98, 0x0E0E10],
    ),
    theme(
        "black",
        "Black",
        true,
        [0x000000, 0x0B0B0C, 0xF2F2F2, 0x9C9CA3, 0xFF9E64, 0x7BD88F, 0xFFD166, 0xFF6B81, 0x000000],
    ),
    theme(
        "catppuccin",
        "Catppuccin",
        true,
        [0x1E1E2E, 0x181825, 0xCDD6F4, 0xA6ADC8, 0xCBA6F7, 0xA6E3A1, 0xF9E2AF, 0xF38BA8, 0x11111B],
    ),
    theme(
        "nord",
        "Nord",
        true,
        [0x2E3440, 0x272C36, 0xECEFF4, 0xB4BDCC, 0x88C0D0, 0xA3BE8C, 0xEBCB8B, 0xEC959D, 0x1F242D],
    ),
    theme(
        "gruvbox",
        "Gruvbox",
        true,
        [0x282828, 0x1D2021, 0xEBDBB2, 0xBDAE93, 0xFE8019, 0xB8BB26, 0xFABD2F, 0xFB7263, 0x1D2021],
    ),
    theme(
        "dracula",
        "Dracula",
        true,
        [0x282A36, 0x21222C, 0xF8F8F2, 0xABB2D4, 0xBD93F9, 0x50FA7B, 0xF1FA8C, 0xFF7F7F, 0x191A21],
    ),
    theme(
        "light",
        "Light theme",
        false,
        [0xF7F8FB, 0xECEEF4, 0x1F2335, 0x555D7C, 0x2F5FD0, 0x25692A, 0x7A4F00, 0xB3203A, 0xFFFFFF],
    ),
];

static SELECTED: AtomicUsize = AtomicUsize::new(0);
pub fn selected() -> usize {
    SELECTED.load(Ordering::Relaxed)
}
pub fn select(n: usize) {
    SELECTED.store(n.min(THEMES.len() - 1), Ordering::Relaxed);
}
pub fn current() -> &'static Theme {
    &THEMES[selected()]
}

pub fn color(r: u32) -> u32 {
    if r >> 24 == 1 { current().color[(r & 0xFF) as usize] } else { r }
}

pub fn reversed(r: u32) -> u32 {
    let r = color(r);
    (r & 0xFF) << 16 | r & 0xFF00 | r >> 16
}
