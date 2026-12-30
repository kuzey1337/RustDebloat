use crate::common::*;
use crate::reg::{Key, RegValue};
use crate::{admin, c, cf, command, features, journal, lang};
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, FOLDERID_Windows};

pub struct Repair {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub steps: &'static str,
    pub breaks: &'static str,
    pub time: &'static str,
    pub risk: u8,
    pub admin: bool,
}

const MINUTES: &str = "10 to 40 minutes";
const MINUTE: &str = "About a minute";
const SECONDS: &str = "A few seconds";

pub const REPAIRS: [Repair; 11] = [
    Repair {
        id: "repair:system",
        name: "Scan Windows for corruption",
        desc: "Finds damaged system files and puts healthy copies back.",
        steps: "Checks the Windows image with DISM, repairs it from Windows Update if it's damaged, then checks every system file with SFC. Your own files and programs aren't touched.",
        breaks: "",
        time: MINUTES,
        risk: 0,
        admin: true,
    },
    Repair {
        id: "repair:disk",
        name: "Check the Windows drive",
        desc: "Looks for file system errors while Windows keeps running.",
        steps: "Runs an online chkdsk scan on the drive Windows is on. If something can only be fixed offline, you're told so and nothing is forced.",
        breaks: "",
        time: "1 to 10 minutes",
        risk: 0,
        admin: true,
    },
    Repair {
        id: "repair:update",
        name: "Reset Windows Update",
        desc: "For updates that are stuck or keep failing.",
        steps: "Stops the update services, sets the download folder and the signature folder aside, then starts the services again. Windows builds both folders anew.",
        breaks: "The update history list in Settings starts empty. Installed updates stay.",
        time: MINUTE,
        risk: 1,
        admin: true,
    },
    Repair {
        id: "repair:network",
        name: "Reset the network",
        desc: "For internet that is connected but doesn't work.",
        steps: "Resets Winsock and TCP/IP, removes the system proxy and clears the DNS cache. The old network settings are saved to a file first.",
        breaks: "Fixed IP addresses are cleared and VPN programs may have to be reinstalled.",
        time: SECONDS,
        risk: 1,
        admin: true,
    },
    Repair {
        id: "repair:dns",
        name: "Clear the DNS cache",
        desc: "For a site that moved but still opens the old address.",
        steps: "Windows forgets the site addresses it remembered and asks for them again.",
        breaks: "",
        time: SECONDS,
        risk: 0,
        admin: true,
    },
    Repair {
        id: "repair:firewall",
        name: "Reset the firewall rules",
        desc: "For programs that can't connect because of an old rule.",
        steps: "Puts the Windows firewall rules back to how they were when Windows was installed. The current rules are saved to a file first.",
        breaks: "Rules you or your programs added are removed, programs may ask for permission again.",
        time: SECONDS,
        risk: 1,
        admin: true,
    },
    Repair {
        id: "repair:winget",
        name: "Reinstall WinGet",
        desc: "Install apps needs WinGet. Use this if it's missing or gives errors.",
        steps: "Registers the copy that is already on this PC. If there is none, downloads App Installer from Microsoft, checks its signature and installs it.",
        breaks: "",
        time: MINUTE,
        risk: 0,
        admin: false,
    },
    Repair {
        id: "repair:clock",
        name: "Synchronise the clock",
        desc: "A wrong clock breaks sign-ins and secure sites.",
        steps: "Starts the Windows time service and gets the time from its server right away.",
        breaks: "",
        time: SECONDS,
        risk: 0,
        admin: true,
    },
    Repair {
        id: "repair:icons",
        name: "Rebuild the icon cache",
        desc: "For wrong, blank or old icons.",
        steps: "Deletes the stored icons and thumbnails. Windows draws them again as you open folders.",
        breaks: "Explorer restarts and open folders close.",
        time: SECONDS,
        risk: 0,
        admin: false,
    },
    Repair {
        id: "repair:printer",
        name: "Clear the print queue",
        desc: "For a document that is stuck and blocks the printer.",
        steps: "Stops the print service, deletes the waiting documents and starts it again.",
        breaks: "Everything waiting to be printed is deleted.",
        time: SECONDS,
        risk: 0,
        admin: true,
    },
    Repair {
        id: "repair:search",
        name: "Rebuild the search index",
        desc: "For Start or Explorer search that misses files.",
        steps: "Windows throws the index away and builds it again in the background.",
        breaks: "Search finds less until the index is ready, which can take hours.",
        time: SECONDS,
        risk: 0,
        admin: true,
    },
];

pub fn locate(id: &str) -> Option<&'static Repair> {
    REPAIRS.iter().find(|r| r.id == id)
}

fn windows() -> PathBuf {
    folder(&FOLDERID_Windows)
}

fn quiet(exe: &str, arg: &str) {
    let _ = command::run(exe, arg, 60, None);
}

fn last_line(output: &str) -> String {
    let clean = output.replace('\0', "");
    clean.lines().map(str::trim).filter(|s| !s.is_empty()).next_back().unwrap_or_default().to_string()
}

fn stop(service: &str) {
    quiet("sc.exe", &format!("stop {service}"));
    for _ in 0..40 {
        match command::run("sc.exe", &format!("query {service}"), 10, None) {
            Ok((_, m)) if m.contains(": 1 ") || m.contains(": 1  ") || m.contains("STOPPED") => return,
            Ok((0, _)) => std::thread::sleep(std::time::Duration::from_millis(250)),
            _ => return,
        }
    }
}
fn start(service: &str) {
    quiet("sc.exe", &format!("start {service}"));
}

fn backup(name: &str) -> Res<PathBuf> {
    let place = journal::folder_path().join("backup");
    std::fs::create_dir_all(&place).map_err(io_error)?;
    Ok(place.join(name.replace("{}", &timestamp().replace([' ', ':'], "-"))))
}

fn image_state(output: &str) -> Option<bool> {
    let m = output.to_lowercase();
    match () {
        _ if m.contains("no component store corruption") => Some(true),
        _ if m.contains("repairable") || m.contains("component store corruption") => Some(false),
        _ => None,
    }
}

fn system(id: &str, notify: Notify) -> Res<String> {
    notify('B', id, c!("Checking the Windows image"));
    let (code, output) = command::run("dism.exe", "/Online /English /Cleanup-Image /ScanHealth", 5400, None)?;
    if code != 0 {
        return Err(features::explain(code, &output));
    }
    let healthy = image_state(&output) != Some(false);
    if !healthy {
        notify('B', id, c!("Repairing the Windows image"));
        let (code, output) = command::run("dism.exe", "/Online /English /Cleanup-Image /RestoreHealth", 7200, None)?;
        if code != 0 {
            return Err(features::explain(code, &output));
        }
    }
    notify('B', id, c!("Checking system files"));
    let (_, output) = command::run("sfc.exe", "/scannow", 5400, None)?;
    let image = if healthy { c!("The Windows image is healthy.") } else { c!("The Windows image was repaired.") };
    Ok(format!("{image} {}", last_line(&output)).trim().into())
}

fn disk() -> Res<String> {
    let drive = windows().to_string_lossy().chars().take(2).collect::<String>();
    let (code, output) = command::run("chkdsk.exe", &format!("{drive} /scan"), 5400, None)?;
    match code {
        0 => Ok(cf!("No errors on {0}", drive)),
        1 => Ok(cf!("Errors on {0} were found and fixed", drive)),
        2 | 3 => {
            Err(cf!("{0} has errors that need a restart to fix. Run chkdsk {0} /spotfix as administrator.", drive))
        }
        _ => Err(last_line(&output)),
    }
}

fn set_aside(folder: &Path) -> Res<()> {
    let aside = folder.with_extension("rustdebloat-old");
    if aside.is_dir() {
        std::fs::remove_dir_all(&aside).map_err(io_error)?;
    }
    for attempt in 0.. {
        match std::fs::rename(folder, &aside) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) if attempt == 20 => return Err(format!("{}: {}", folder.display(), io_error(e))),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(500)),
            Ok(()) => break,
        }
    }
    Ok(())
}

fn update() -> Res<String> {
    let services = ["bits", "wuauserv", "usosvc", "cryptsvc"];
    services.iter().for_each(|x| stop(x));
    let done = set_aside(&windows().join("SoftwareDistribution")).and_then(|_| set_aside(&system32().join("catroot2")));
    services.iter().rev().for_each(|x| start(x));
    done.map(|_| String::new())
}

fn network() -> Res<String> {
    let file = backup("network-{}.txt")?;
    let (_, dump) = command::run("netsh.exe", "interface dump", 60, None)?;
    std::fs::write(&file, dump).map_err(io_error)?;
    command::required("netsh.exe", "winsock reset")?;
    quiet("netsh.exe", "int ip reset");
    quiet("netsh.exe", "winhttp reset proxy");
    quiet("ipconfig.exe", "/flushdns");
    features::needs_restart();
    Ok(cf!("Old settings: {0}", file.display()))
}

fn firewall() -> Res<String> {
    let file = backup("firewall-{}.wfw")?;
    command::required("netsh.exe", &format!("advfirewall export \"{}\"", file.display()))?;
    command::required("netsh.exe", "advfirewall reset")?;
    Ok(cf!("Old rules: {0}", file.display()))
}

pub const WINGET: [&str; 3] = [
    "$ErrorActionPreference='Stop';$ProgressPreference='SilentlyContinue';[Console]::OutputEncoding=[Text.Encoding]::UTF8;$n='Microsoft.DesktopAppInstaller';try{",
    "if(Get-AppxPackage -Name $n){Add-AppxPackage -DisableDevelopmentMode -ForceApplicationShutdown -Register ((Get-AppxPackage -Name $n).InstallLocation+'\\AppxManifest.xml')}else{try{Add-AppxPackage -RegisterByFamilyName -MainPackage ($n+'_8wekyb3d8bbwe')}catch{$f=Join-Path $env:TEMP ('winget-'+[guid]::NewGuid()+'.msixbundle');try{Invoke-WebRequest -UseBasicParsing 'https://aka.ms/getwinget' -OutFile $f;$g=Get-AuthenticodeSignature $f;if($g.Status -ne 'Valid' -or $g.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation'){throw 'Bad signature'};Add-AppxPackage $f}finally{Remove-Item $f -ErrorAction SilentlyContinue}}};",
    "(Get-AppxPackage -Name $n).Version}catch{$_.Exception.Message -replace '\\s+',' ';exit 1}",
];

fn winget() -> Res<String> {
    let arg = format!("-NoProfile -NonInteractive -Command \"{}\"", WINGET.concat());
    let (code, output) = command::run("powershell.exe", &arg, 900, None)?;
    if code == 0 { Ok(cf!("App Installer {0}", last_line(&output))) } else { Err(last_line(&output)) }
}

fn clock() -> Res<String> {
    start("w32time");
    let (code, output) = command::run("w32tm.exe", "/resync /force", 60, None)?;
    if code == 0 { Ok(String::new()) } else { Err(last_line(&output)) }
}

fn icons() -> Res<String> {
    let local = folder(&FOLDERID_LocalAppData);
    let caches = || -> Vec<PathBuf> {
        let inside = std::fs::read_dir(local.join("Microsoft\\Windows\\Explorer")).into_iter().flatten().flatten();
        let named = |p: &PathBuf| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            n.ends_with(".db") && (n.starts_with("iconcache") || n.starts_with("thumbcache"))
        };
        inside.map(|f| f.path()).filter(named).chain([local.join("IconCache.db")]).filter(|p| p.is_file()).collect()
    };
    admin::stop_explorer();
    for _ in 0..20 {
        let left = caches();
        if left.is_empty() {
            break;
        }
        for f in left {
            let _ = std::fs::remove_file(f);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    admin::start_explorer();
    Ok(String::new())
}

fn printer() -> Res<String> {
    stop("spooler");
    let queue = system32().join("spool\\PRINTERS");
    let mut n = 0;
    for f in std::fs::read_dir(queue).into_iter().flatten().flatten() {
        n += (std::fs::remove_file(f.path()).is_ok() && f.path().extension().is_some_and(|e| e == "SPL")) as usize;
    }
    start("spooler");
    Ok(cf!("{0} document deleted|{0} documents deleted", n))
}

fn search() -> Res<String> {
    Key::hklm()
        .make("SOFTWARE\\Microsoft\\Windows Search")?
        .write("SetupCompletedSuccessfully", &RegValue::dword(0))?;
    stop("wsearch");
    start("wsearch");
    Ok(String::new())
}

pub fn perform(id: &str, notify: Notify) {
    let Some(r) = locate(id) else { return notify('H', id, "Unknown repair") };
    notify('B', id, lang::translate(r.name));
    let done = match id {
        "repair:system" => system(id, notify),
        "repair:disk" => disk(),
        "repair:update" => update(),
        "repair:network" => network(),
        "repair:dns" => command::required("ipconfig.exe", "/flushdns").map(|_| String::new()),
        "repair:firewall" => firewall(),
        "repair:winget" => winget(),
        "repair:clock" => clock(),
        "repair:icons" => icons(),
        "repair:printer" => printer(),
        _ => search(),
    };
    match done {
        Ok(m) => notify('T', id, &m),
        Err(e) => notify('H', id, &e),
    }
    if features::take_restart() {
        notify('R', id, "");
    }
}

pub fn restart(target: &str) -> Res<()> {
    let how = if target == "bios" { "/fw" } else { "/o" };
    let (code, output) = command::run("shutdown.exe", &format!("/r {how} /t 30"), 20, None)?;
    match code {
        0 => Ok(()),
        203 => Err(c!("The BIOS of this PC can't be opened from Windows. Use the key shown while it starts.").into()),
        _ => Err(last_line(&output)),
    }
}
pub fn cancel_restart() {
    quiet("shutdown.exe", "/a");
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, folder: &Path) {
    let ids: std::collections::HashSet<_> = REPAIRS.iter().map(|x| x.id).collect();
    r.check(ids.len() == REPAIRS.len(), "repair ids are unique");
    r.check(
        REPAIRS.iter().all(|x| !x.steps.is_empty() && !x.time.is_empty() && (x.risk == 0 || !x.breaks.is_empty())),
        "every repair says what it does, how long it takes and what it breaks",
    );
    r.check(
        image_state("No component store corruption detected.\nThe operation completed successfully.") == Some(true)
            && image_state("The component store is repairable.") == Some(false)
            && image_state("").is_none(),
        "the image check is understood",
    );
    r.check(last_line("W\0i\0n\0\r\0\n\0D\0o\0n\0e\0\n\0") == "Done", "wide output is readable");
    let place = folder.join("trial");
    std::fs::create_dir_all(place.join("Store\\inside")).unwrap();
    std::fs::create_dir_all(place.join("Store.rustdebloat-old")).unwrap();
    std::fs::write(place.join("Store\\inside\\a.txt"), "a").unwrap();
    let done = set_aside(&place.join("Store"));
    r.check(
        done.is_ok() && !place.join("Store").exists() && place.join("Store.rustdebloat-old\\inside\\a.txt").is_file(),
        "a folder is set aside, not deleted",
    );
    r.check(set_aside(&place.join("Store")).is_ok(), "a missing folder is fine");
    let script = folder.join("winget.ps1");
    std::fs::write(&script, WINGET.concat()).unwrap();
    let parse = format!(
        "-NoProfile -Command \"$e=$null;[void][Management.Automation.Language.Parser]::ParseFile('{}',[ref]$null,[ref]$e);$e.Count\"",
        script.display()
    );
    let parsed = command::run("powershell.exe", &parse, 30, None);
    r.check(parsed == Ok((0, "0".into())), format!("the WinGet script has no syntax errors {parsed:?}"));
    r.check(!WINGET.concat().contains('"'), "and fits inside one quoted argument");
}
