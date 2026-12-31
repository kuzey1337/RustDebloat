use crate::common::*;
use crate::{c, command, wmi};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const CAPABILITIES: [(&str, &str); 4] = [
    ("OpenSSH.Server", "OpenSSH\\sshd.exe"),
    ("OpenSSH.Client", "OpenSSH\\ssh.exe"),
    ("Microsoft.Windows.PowerShell.ISE", "WindowsPowerShell\\v1.0\\powershell_ise.exe"),
    ("WMIC", "wbem\\WMIC.exe"),
];

static STATES: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);
static RESTART: AtomicBool = AtomicBool::new(false);

fn capability(name: &str) -> Option<bool> {
    let base = name.split('~').next()?;
    let probe = CAPABILITIES.iter().find(|x| name.contains('~') && x.0 == base)?.1;
    Some(system32().join(probe).is_file())
}

pub fn load() -> Res<()> {
    let rows =
        wmi::query("ROOT\\CIMV2", "SELECT Name, InstallState FROM Win32_OptionalFeature", &["Name", "InstallState"])
            .map_err(|e| format!("{} {e}", c!("Windows didn't list its features.")))?;
    let states: HashMap<String, bool> =
        rows.into_iter().filter(|r| r[1] == "1" || r[1] == "2").map(|r| (r[0].to_lowercase(), r[1] == "1")).collect();
    if states.is_empty() {
        return Err(c!("Windows didn't list its features.").into());
    }
    *STATES.lock().unwrap() = Some(states);
    Ok(())
}
pub fn ready() -> bool {
    STATES.lock().unwrap().is_some()
}
pub fn forget() {
    *STATES.lock().unwrap() = None;
}

pub fn state(name: &str) -> Option<bool> {
    let recorded = STATES.lock().unwrap().as_ref().and_then(|s| s.get(&name.to_lowercase()).copied());
    recorded.or_else(|| capability(name))
}
fn remember(name: &str, on: bool) {
    STATES.lock().unwrap().get_or_insert_default().insert(name.to_lowercase(), on);
}

pub fn take_restart() -> bool {
    RESTART.swap(false, Ordering::Relaxed)
}
pub fn needs_restart() {
    RESTART.store(true, Ordering::Relaxed);
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
}

fn argument(name: &str, on: bool) -> String {
    let change = match (name.contains('~'), on) {
        (true, true) => format!("/Add-Capability /CapabilityName:{name}"),
        (true, false) => format!("/Remove-Capability /CapabilityName:{name}"),
        (false, true) => format!("/Enable-Feature /FeatureName:{name} /All"),
        (false, false) => format!("/Disable-Feature /FeatureName:{name}"),
    };
    format!("/Online /English /NoRestart {change}")
}

pub fn explain(code: i32, output: &str) -> String {
    let lower = output.to_lowercase();
    if ["0x800f081f", "0x800f0906", "0x800f0907", "0x800f0950", "0x800f0954", "0x80072ee7", "0x80070422"]
        .iter()
        .any(|x| lower.contains(x))
    {
        return c!("Windows couldn't download the files it needs. Check the internet connection and that Windows Update isn't turned off.").into();
    }
    let useful = |s: &&str| !s.is_empty() && !s.contains(".log") && !s.starts_with('[') && !s.starts_with("Error:");
    let last = output.lines().map(str::trim).filter(useful).next_back().unwrap_or_default();
    format!("DISM {code}: {last}")
}

pub fn set(name: &str, on: bool) -> Res<()> {
    if !valid(name) {
        return Err(format!("Bad feature name: {name}"));
    }
    let (code, output) = command::run("dism.exe", &argument(name, on), 3600, None)?;
    match code {
        0 => {}
        3010 => needs_restart(),
        _ => return Err(explain(code, &output)),
    }
    remember(name, on);
    Ok(())
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let started = std::time::Instant::now();
    let loaded = load();
    let n = STATES.lock().unwrap().as_ref().map_or(0, |s| s.len());
    match &loaded {
        Ok(()) => {
            r.check(n > 50, format!("{n} features in {} ms", started.elapsed().as_millis()));
            r.check(state("netfx4-advsrvs") == Some(true), "a feature that is on is read as on");
        }
        Err(e) => r.write(format!("  Windows doesn't list its features here, skipped: {e}")),
    }
    r.check(state("No-Such-Feature").is_none(), "an unknown feature has no state");
    r.check(capability("OpenSSH.Client~~~~0.0.1.0").is_some(), "optional tools are found by their file");
    r.check(
        argument("DirectPlay", true) == "/Online /English /NoRestart /Enable-Feature /FeatureName:DirectPlay /All"
            && argument("WMIC~~~~", false).ends_with("/Remove-Capability /CapabilityName:WMIC~~~~"),
        "the command turns a feature on with its parents and never restarts by itself",
    );
    r.check(set("a /b", true).is_err(), "a name with a space is rejected");
    r.check(
        explain(-2146498529, "Error: 0x800f081f\nThe source files could not be found.").contains("internet"),
        "a missing source is explained",
    );
    r.check(
        explain(
            87,
            "Error: 87\n\nThe enable-feature option is unknown.\n\nThe DISM log file can be found at C:\\dism.log",
        ) == "DISM 87: The enable-feature option is unknown.",
        "other errors keep their own sentence",
    );
    remember("Trial", true);
    r.check(state("trial") == Some(true), "a change is remembered until Windows is asked again");
    let _ = load();
}
