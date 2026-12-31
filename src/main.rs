#![windows_subsystem = "windows"]
mod admin;
mod choices;
mod cleanup;
mod cli;
mod command;
mod common;
mod deed;
mod display;
mod dns;
mod download;
mod engine;
mod executor;
mod features;
mod firmware;
mod frame;
mod gains;
mod games;
mod gaming;
mod guard;
mod hosts;
mod icon;
mod impact;
mod insight;
mod install;
mod installed;
mod iso;
mod journal;
mod lang;
mod leftovers;
mod legacy;
mod measure;
mod menu;
mod net;
mod nvidia;
mod own;
mod panels;
mod portable;
mod power;
mod prefs;
mod profile;
mod programs;
mod reg;
mod render;
mod repair;
mod roster;
mod scan;
mod screens;
#[cfg(feature = "selftest")]
mod selftest;
#[cfg(feature = "selftest")]
mod selftest_installed;
#[cfg(feature = "selftest")]
mod selftest_own;
#[cfg(feature = "selftest")]
mod selftest_pages;
#[cfg(feature = "selftest")]
mod selftest_screens;
#[cfg(feature = "selftest")]
mod selftest_server;
#[cfg(feature = "selftest")]
mod selftest_tools;
mod setup;
mod task;
mod theme;
mod tools;
mod ui;
mod update;
mod window;
mod wmi;

use std::path::PathBuf;
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

#[repr(C, align(16))]
pub struct LoadConfig([u32; 80]);

#[used]
#[unsafe(no_mangle)]
pub static _load_config_used: LoadConfig = {
    let mut fields = [0; 80];
    fields[0] = size_of::<LoadConfig>() as u32;
    fields[19] = LOAD_LIBRARY_SEARCH_SYSTEM32.0 << 16;
    LoadConfig(fields)
};

fn main() {
    let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    let a: Vec<String> = std::env::args().skip(1).collect();
    let code = match a.first().map(String::as_str) {
        Some("--helper") if a.len() == 5 => executor::helper(&a),
        Some("--display") => display::answer(&a),
        Some("--game") if a.len() == 2 => games::play(&a[1]),
        Some(_) if cli::asked(&a) => cli::run(&a),
        #[cfg(feature = "selftest")]
        Some("--selftest") => selftest::run(&a),
        #[cfg(feature = "selftest")]
        Some("install" | "upgrade" | "show" | "list") => selftest_pages::winget(&a),
        s => match setup::asked(&a, std::path::Path::new(&common::exe_path())) {
            Some((step, quiet)) => setup::run(step, quiet),
            None => run_ui(s == Some("--watch"), s.map(PathBuf::from).filter(|y| a.len() == 1 && profile::is_file(y))),
        },
    };

    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), code as u32);
    }
}

fn run_ui(watch: bool, file: Option<PathBuf>) -> i32 {
    std::panic::set_hook(Box::new(|p| window::error_box(&p.to_string())));
    let prefs = prefs::Prefs::read();
    if !watch {
        return window::run(None, prefs, file);
    }

    common::com();
    match scan::ScanResult::run_scan() {
        Ok(s) if s.reverted.iter().any(|k| !prefs.guards(&k.id)) => window::run(Some(s), prefs, None),
        _ => 0,
    }
}
