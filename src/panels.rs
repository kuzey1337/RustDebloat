pub struct Panel {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub target: &'static str,
}

const fn panel(id: &'static str, name: &'static str, desc: &'static str, target: &'static str) -> Panel {
    Panel { id, name, desc, target }
}

pub const PANELS: [Panel; 18] = [
    panel("panel:control", "Control Panel", "The old settings window with every classic page", "control.exe"),
    panel("panel:programs", "Programs and Features", "The old uninstall list", "appwiz.cpl"),
    panel("panel:network", "Network connections", "Adapters, IP addresses and bridges", "ncpa.cpl"),
    panel("panel:sound", "Sound", "Playback and recording devices, sample rate, levels", "mmsys.cpl"),
    panel("panel:power", "Power options", "Plans, buttons and Fast Startup", "powercfg.cpl"),
    panel("panel:system", "System properties", "PC name, performance options and environment variables", "sysdm.cpl"),
    panel("panel:region", "Region", "Date, number and currency formats", "intl.cpl"),
    panel("panel:time", "Date and time", "Time zone and internet time", "timedate.cpl"),
    panel(
        "panel:printers",
        "Devices and Printers",
        "The old page for printers and connected devices",
        "shell:::{A8A91A66-3A7D-4424-8D24-04E180695C7A}",
    ),
    panel("panel:users", "User accounts", "Accounts, groups and automatic sign-in", "netplwiz.exe"),
    panel("panel:firewall", "Windows Firewall", "Allowed programs and rules", "firewall.cpl"),
    panel("panel:devices", "Device Manager", "Drivers and hardware", "devmgmt.msc"),
    panel("panel:disks", "Disk Management", "Partitions and drive letters", "diskmgmt.msc"),
    panel("panel:services", "Services", "Every background service and how it starts", "services.msc"),
    panel("panel:computer", "Computer Management", "Disks, users, events and tasks in one window", "compmgmt.msc"),
    panel("panel:events", "Event Viewer", "Error and warning records of Windows", "eventvwr.msc"),
    panel("panel:resources", "Resource Monitor", "Which program uses the CPU, disk and network", "resmon.exe"),
    panel("panel:information", "System Information", "Full hardware and driver list", "msinfo32.exe"),
];

pub fn locate(id: &str) -> Option<&'static Panel> {
    PANELS.iter().find(|p| p.id == id)
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let missing: Vec<&str> = PANELS
        .iter()
        .map(|p| p.target)
        .filter(|t| !t.starts_with("shell:") && !crate::common::system32().join(t).is_file())
        .collect();
    r.check(missing.is_empty(), format!("every classic window exists on this PC {missing:?}"));
}
