use crate::common::*;
use crate::engine::Catalog;
use crate::reg::Key;
use crate::{c, cf, games, nvidia};
use std::collections::{HashMap, HashSet};
use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
use windows::Win32::System::Power::*;

pub const LETTER: char = 's';

const DRAINS: [&str; 7] =
    ["plan-high", "cpu-parking", "usb-suspend", "pcie-link", "power-throttling", "wifi-power", "sleep-never"];
const SAVES: [&str; 2] = ["sleep-network", "battery-percent"];
const WARM: [&str; 1] = ["nv-performance"];

const PRINTING: [&str; 1] = ["svc-print"];
const XBOX: [&str; 9] = [
    "svc-xbox",
    "game-bar",
    "Microsoft.GamingApp",
    "Microsoft.XboxApp",
    "Microsoft.XboxGamingOverlay",
    "Microsoft.XboxGameOverlay",
    "Microsoft.XboxIdentityProvider",
    "Microsoft.Xbox.TCUI",
    "Microsoft.XboxSpeechToTextOverlay",
];
const LINUX: [&str; 4] = [
    "feature:Microsoft-Windows-Subsystem-Linux",
    "feature:VirtualMachinePlatform",
    "feature:HypervisorPlatform",
    "feature:Microsoft-Hyper-V-All",
];

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Facts {
    pub laptop: bool,
    pub nvidia: bool,
    pub amd: bool,
    pub intel: bool,
    pub games: bool,
    pub xbox: bool,
    pub printer: String,
    pub linux: bool,
}

fn on_battery_power() -> bool {
    let role = unsafe { PowerDeterminePlatformRoleEx(POWER_PLATFORM_ROLE_V2) };
    if [PlatformRoleMobile, PlatformRoleSlate].contains(&role) {
        return true;
    }
    let mut p = SYSTEM_POWER_STATUS::default();
    let read = unsafe { GetSystemPowerStatus(&mut p) }.is_ok();
    role == PlatformRoleUnspecified && read && p.BatteryFlag & 128 == 0
}

pub fn graphics() -> Vec<String> {
    let mut l = vec![];
    for n in 0..16 {
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(None, n, &mut d, 0) }.as_bool() {
            break;
        }
        let id = narrow(&d.DeviceID).to_lowercase();
        if let Some(maker) = id.split("ven_").nth(1).and_then(|r| r.get(..4)) {
            if !l.iter().any(|m| m == maker) {
                l.push(maker.to_string());
            }
        }
    }
    l
}

fn real_printer(name: &str, driver: &str, port: &str) -> bool {
    let text = format!("{name}|{driver}").to_lowercase();
    let made_up = ["print to pdf", "xps document", "xps class", "onenote", "fax", "pdf24", "pdfcreator", "cutepdf"];
    let nowhere = ["portprompt:", "nul:", "xpsport:", "shrfax:", "file:"];
    !name.is_empty()
        && !made_up.iter().any(|m| text.contains(m))
        && !nowhere.contains(&port.trim_end_matches(',').to_lowercase().as_str())
}

fn printer() -> String {
    let all = Key::hklm().look("SYSTEM\\CurrentControlSet\\Control\\Print\\Printers");
    let own = all.iter().flat_map(|all| {
        all.subkeys().into_iter().filter(|name| {
            let read = |v: &str| all.look(name).and_then(|k| k.s(v)).unwrap_or_default();
            real_printer(name, &read("Printer Driver"), &read("Port"))
        })
    });
    let shared = Key::hkcu().look("Printers\\Connections").map(|k| k.subkeys()).unwrap_or_default();
    let shared = shared.into_iter().filter_map(|s| s.rsplit(',').next().map(String::from));
    own.chain(shared).next().unwrap_or_default()
}

impl Facts {
    pub fn read() -> Facts {
        let makers = graphics();
        let has = |id: &str| makers.iter().any(|m| m == id);
        let filled = |k: Key, path: &str| k.look(path).is_some_and(|k| !k.subkeys().is_empty());
        let xbox = filled(Key::hklm(), "SOFTWARE\\Microsoft\\GamingServices\\PackageRepository\\Root");
        Facts {
            laptop: on_battery_power(),
            nvidia: has("10de") && nvidia::present(),
            amd: has("1002") || has("1022"),
            intel: has("8086"),
            games: xbox || games::any(),
            xbox,
            printer: printer(),
            linux: filled(Key::hkcu(), "Software\\Microsoft\\Windows\\CurrentVersion\\Lxss"),
        }
    }

    pub fn reasons(&self) -> Vec<(char, String)> {
        let mut l = vec![];
        if self.laptop {
            l.push(('\u{EBAA}', c!("Laptop: battery settings are in, the ones that drain it are out").to_string()));
        }
        if self.games && !self.laptop {
            l.push(('\u{E7FC}', c!("You play games: the gaming settings are in").into()));
        }
        if self.nvidia && self.games {
            l.push(('\u{E7F4}', c!("NVIDIA card: its performance settings are in").into()));
        }
        if self.xbox {
            l.push(('\u{E990}', c!("Xbox games are installed: Xbox apps and services stay").into()));
        }
        if !self.printer.is_empty() {
            l.push(('\u{E749}', cf!("{0} is set up: printing stays on", self.printer)));
        }
        if self.linux {
            l.push(('\u{E756}', c!("Linux (WSL) is in use: the virtual machine parts stay").into()));
        }
        if l.is_empty() {
            l.push(('\u{E73E}', c!("Nothing special found, so it follows Balanced").into()));
        }
        l
    }

    pub fn in_use(&self) -> HashMap<String, &'static str> {
        let mut m = HashMap::new();
        let mut warn = |l: &[&str], text: &'static str| m.extend(l.iter().map(|id| (id.to_string(), text)));
        if !self.printer.is_empty() {
            warn(&PRINTING, "You have a printer set up, it would stop printing.");
        }
        if self.xbox {
            warn(&XBOX, "You have Xbox games installed, they need this.");
        }
        if self.linux {
            warn(&LINUX, "Linux (WSL) is in use on this PC and needs this.");
        }
        m
    }

    pub fn advise(&self, catalog: &mut Catalog) {
        let kept = self.in_use();
        for a in &mut catalog.settings {
            if kept.contains_key(&a.id) {
                a.presets.clear();
            }
        }
        for a in &mut catalog.apps {
            if kept.contains_key(&a.package) {
                a.presets.clear();
            } else if a.presets.contains('b') {
                a.presets.push(LETTER);
            }
        }
        let mut groups: HashSet<String> = HashSet::new();
        let gaming = self.games && !self.laptop;
        let cards = self.games && self.nvidia;
        let wanted = |step: usize, id: &str, presets: &str| match step {
            0 => self.laptop && SAVES.contains(&id),
            1 => presets.contains('b'),
            2 => gaming && presets.contains('g'),
            _ => cards && presets.contains('n') && !(self.laptop && WARM.contains(&id)),
        };
        for step in 0..4 {
            for a in &mut catalog.settings {
                let out = self.laptop && DRAINS.contains(&a.id.as_str()) || kept.contains_key(&a.id);
                if out || a.presets.contains(LETTER) || !wanted(step, &a.id, &a.presets) {
                    continue;
                }
                if a.group.is_empty() || groups.insert(a.group.clone()) {
                    a.presets.push(LETTER);
                }
            }
        }
    }
}

#[cfg(feature = "selftest")]
pub fn static_texts() -> [&'static str; 3] {
    [
        "You have a printer set up, it would stop printing.",
        "You have Xbox games installed, they need this.",
        "Linux (WSL) is in use on this PC and needs this.",
    ]
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let picked = |f: &Facts| {
        let mut c = Catalog::load().unwrap();
        f.advise(&mut c);
        let settings =
            c.settings.iter().filter(|a| a.presets.contains(LETTER)).map(|a| (a.id.clone(), a.group.clone()));
        let apps = c.apps.iter().filter(|a| a.presets.contains(LETTER)).map(|a| (a.package.clone(), String::new()));
        (settings.chain(apps).collect::<Vec<_>>(), c)
    };
    let has = |l: &[(String, String)], id: &str| l.iter().any(|x| x.0 == id);
    let catalog = Catalog::load().unwrap();
    let known = |id: &&&str| {
        catalog.settings.iter().any(|a| a.id == ***id)
            || catalog.apps.iter().any(|a| a.package == ***id)
            || catalog.features.iter().any(|a| a.id == ***id)
    };
    let missing: Vec<_> =
        [&DRAINS[..], &SAVES, &WARM, &PRINTING, &XBOX, &LINUX].into_iter().flatten().filter(|id| !known(id)).collect();
    r.check(missing.is_empty(), format!("everything the advice names is in the catalog {missing:?}"));

    let plain = Facts::default();
    let (l, _) = picked(&plain);
    let balanced = catalog.settings.iter().filter(|a| a.presets.contains('b')).count()
        + catalog.apps.iter().filter(|a| a.presets.contains('b')).count();
    r.check(l.len() == balanced, format!("a plain PC gets the balanced list: {} of {balanced}", l.len()));

    let laptop = Facts { laptop: true, games: true, nvidia: true, ..Default::default() };
    let (l, _) = picked(&laptop);
    r.check(
        SAVES.iter().all(|id| has(&l, id)) && !DRAINS.iter().chain(&WARM).any(|id| has(&l, id)),
        "a laptop gets the battery settings and none that drain it",
    );
    let desk = Facts { games: true, nvidia: true, ..Default::default() };
    let (l, _) = picked(&desk);
    r.check(has(&l, "plan-high") && has(&l, "nv-performance"), "a gaming PC gets the gaming and NVIDIA settings");
    for f in [&laptop, &desk] {
        let (l, _) = picked(f);
        let mut groups: Vec<_> = l.iter().map(|x| x.1.clone()).filter(|g| !g.is_empty()).collect();
        let all = groups.len();
        groups.sort();
        groups.dedup();
        r.check(all == groups.len(), "never two choices of one group");
    }
    let busy = Facts { xbox: true, games: true, printer: "HP LaserJet".into(), linux: true, ..Default::default() };
    let (_, c) = picked(&busy);
    let spared = c.settings.iter().filter(|a| busy.in_use().contains_key(&a.id)).all(|a| a.presets.is_empty())
        && c.apps.iter().filter(|a| busy.in_use().contains_key(&a.package)).all(|a| a.presets.is_empty());
    r.check(spared, "no ready preset touches the printer, Xbox or Linux parts in use");
    r.check(busy.reasons().len() == 4 && plain.reasons().len() == 1, "the reasons are listed");
    let printers = [
        ("HP LaserJet", "HP Universal", "USB001", true),
        ("Microsoft Print to PDF", "Microsoft Print To PDF", "PORTPROMPT:", false),
        ("Fax", "Microsoft Shared Fax Driver", "SHRFAX:", false),
        ("OneNote", "Send to Microsoft OneNote 16 Driver", "nul:", false),
        ("Office", "Generic", "nul:", false),
    ];
    r.check(printers.iter().all(|p| real_printer(p.0, p.1, p.2) == p.3), "only a real printer counts");
    let started = std::time::Instant::now();
    let now = Facts::read();
    r.write(format!("  {} ms, cards {:?}, {now:?}", started.elapsed().as_millis(), graphics()));
}
