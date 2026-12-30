use crate::reg::Key;
use crate::{c, cf, wmi};
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::{IsProcessorFeaturePresent, PROCESSOR_FEATURE_ID};
use windows::Win32::System::TpmBaseServices::{TPM_DEVICE_INFO, Tbsi_GetDeviceInfo};

const VIRTUALIZATION: PROCESSOR_FEATURE_ID = PROCESSOR_FEATURE_ID(21);

const OFFICIAL: [(&str, &str, &str); 3] = [
    ("Lenovo", "ROOT\\WMI", "Lenovo_SetBiosSetting"),
    ("HP", "ROOT\\HP\\InstrumentedBIOS", "HP_BIOSSettingInterface"),
    ("Dell", "ROOT\\dcim\\sysman\\biosattributes", "BIOSAttributeInterface"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Verdict {
    Plain,
    Good,
    Look,
}

pub struct Fact {
    pub name: &'static str,
    pub value: String,
    pub verdict: Verdict,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Stick {
    mb: u64,
    rated: u32,
    actual: u32,
}

fn board(name: &str) -> String {
    let k = Key::hklm().look("HARDWARE\\DESCRIPTION\\System\\BIOS");
    k.and_then(|k| k.s(name)).unwrap_or_default().trim().to_string()
}

pub fn uefi() -> bool {
    let mut kind = FIRMWARE_TYPE::default();
    unsafe { GetFirmwareType(&mut kind) }.is_ok() && kind == FirmwareTypeUefi
}

fn secure_boot() -> bool {
    Key::hklm().look("SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State").and_then(|k| k.n("UEFISecureBootEnabled"))
        == Some(1)
}

fn tpm() -> Option<u32> {
    let mut i = TPM_DEVICE_INFO { structVersion: 1, ..Default::default() };
    let r = unsafe { Tbsi_GetDeviceInfo(size_of::<TPM_DEVICE_INFO>() as u32, &mut i as *mut _ as *mut _) };
    (r == 0).then_some(i.tpmVersion)
}

fn smbios() -> Vec<u8> {
    let provider = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));
    unsafe {
        let n = GetSystemFirmwareTable(provider, 0, None);
        let mut b = vec![0u8; n as usize];
        let read = GetSystemFirmwareTable(provider, 0, Some(&mut b));
        b.truncate(read as usize);
        b
    }
}

fn sticks(table: &[u8]) -> Vec<Stick> {
    let mut l = vec![];
    let mut b = table.get(8..).unwrap_or(&[]);
    while b.len() > 4 && b[1] >= 4 && b.len() >= b[1] as usize {
        let (kind, n) = (b[0], b[1] as usize);
        let word = |i: usize| if i + 2 <= n { u16::from_le_bytes([b[i], b[i + 1]]) as u32 } else { 0 };
        if kind == 17 && word(12) != 0 {
            let mb = match word(12) {
                0x7FFF if n >= 32 => u32::from_le_bytes([b[28], b[29], b[30], b[31]]) as u64,
                x if x & 0x8000 != 0 => (x & 0x7FFF) as u64 / 1024,
                x => x as u64,
            };
            l.push(Stick { mb, rated: word(21), actual: word(32) });
        }
        let end = b[n..].windows(2).position(|x| x == [0, 0]).map(|i| n + i + 2).unwrap_or(b.len());
        b = &b[end..];
    }
    l
}

fn memory(l: &[Stick]) -> Option<Fact> {
    let speed = l.iter().map(|s| s.actual).filter(|s| *s > 0).min()?;
    let rated = l.iter().map(|s| s.rated).max().unwrap_or(0);
    let total = l.iter().map(|s| s.mb).sum::<u64>() / 1024;
    let mut value = cf!("{0} GB, {1} stick at {2} MT/s|{0} GB, {1} sticks at {2} MT/s", total, l.len(), speed);
    let slow = speed + 50 < rated || [2133, 2400, 4800].contains(&speed);
    if slow {
        value += &format!(
            ". {}",
            c!("If the sticks are sold as faster, turn on the memory profile (XMP, EXPO or DOCP) in the BIOS.")
        );
    }
    Some(Fact { name: c!("Memory"), value, verdict: if slow { Verdict::Look } else { Verdict::Plain } })
}

fn entry_key(maker: &str) -> &'static str {
    let m = maker.to_lowercase();
    match () {
        _ if m.contains("hewlett") || m == "hp" => "F10",
        _ if m.contains("lenovo") => "F1, F2",
        _ if m.contains("dell") || m.contains("acer") || m.contains("asrock") => "F2",
        _ if m.contains("asus") => "F2, Del",
        _ => "Del, F2",
    }
}

pub fn official() -> Option<&'static str> {
    OFFICIAL.iter().find(|(_, namespace, class)| wmi::exists(namespace, class)).map(|x| x.0)
}

pub fn facts() -> Vec<Fact> {
    let fact = |name: &'static str, value: String, verdict: Verdict| Fact { name, value, verdict };
    let state = |on: bool| if on { c!("On") } else { c!("Off") };
    let maker = board("BaseBoardManufacturer");
    let mut l = vec![
        fact(c!("Motherboard"), format!("{maker} {}", board("BaseBoardProduct")).trim().into(), Verdict::Plain),
        fact(c!("BIOS version"), format!("{}, {}", board("BIOSVersion"), board("BIOSReleaseDate")), Verdict::Plain),
        fact(c!("Boot mode"), if uefi() { "UEFI" } else { "Legacy BIOS" }.into(), Verdict::Plain),
    ];
    l.push(if secure_boot() {
        fact(c!("Secure Boot"), state(true).into(), Verdict::Good)
    } else {
        fact(
            c!("Secure Boot"),
            format!("{}. {}", state(false), c!("Some games with anti-cheat want it on.")),
            Verdict::Look,
        )
    });
    l.push(match tpm() {
        Some(2) => fact("TPM", "2.0".into(), Verdict::Good),
        Some(_) => fact("TPM", "1.2".into(), Verdict::Look),
        None => fact("TPM", state(false).into(), Verdict::Look),
    });
    let on = unsafe { IsProcessorFeaturePresent(VIRTUALIZATION) }.as_bool();
    l.push(if on {
        fact(c!("Virtualization"), state(true).into(), Verdict::Good)
    } else {
        let why = c!("Hyper-V, WSL and Windows Sandbox need it (SVM on AMD, VT-x on Intel).");
        fact(c!("Virtualization"), format!("{}. {why}", state(false)), Verdict::Look)
    });
    l.extend(memory(&sticks(&smbios())));
    l.push(fact(c!("Key at power-on"), entry_key(&maker).into(), Verdict::Plain));
    l
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let l = facts();
    r.write(format!("  {}", l.iter().map(|f| format!("{}: {}", f.name, f.value)).collect::<Vec<_>>().join(" | ")));
    r.write(format!("  official interface: {:?}", official()));
    r.check(l.len() >= 7 && l.iter().all(|f| !f.value.is_empty()), "the BIOS facts are read without changing anything");
    let stick = |size: u16, rated: u16, actual: u16| {
        let mut b = vec![17u8, 34, 0, 0];
        b.resize(34, 0);
        b[12..14].copy_from_slice(&size.to_le_bytes());
        b[21..23].copy_from_slice(&rated.to_le_bytes());
        b[32..34].copy_from_slice(&actual.to_le_bytes());
        b.extend(b"DIMM\0\0");
        b
    };
    let mut table = vec![0u8; 8];
    table.extend([0u8, 4, 0, 0, 0, 0]);
    table.extend(stick(8192, 3200, 2133));
    table.extend(stick(0, 0, 0));
    let found = sticks(&table);
    r.check(found == [Stick { mb: 8192, rated: 3200, actual: 2133 }], format!("memory sticks are parsed: {found:?}"));
    r.check(memory(&found).is_some_and(|f| f.verdict == Verdict::Look), "slow memory is pointed out");
}
