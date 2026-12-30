use crate::common::*;
use crate::reg::Key;
use crate::{c, command};
use std::net::IpAddr;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::AF_UNSPEC;

const ETHERNET: u32 = 6;
const WIRELESS: u32 = 71;

struct Adapter {
    id: String,
    index: u32,
}

fn adapters() -> Vec<Adapter> {
    let mut buffer = vec![0u64; 4096];
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    for _ in 0..3 {
        let mut n = (buffer.len() * 8) as u32;
        let first = buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        match unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(first), &mut n) } {
            0 => {}
            111 => {
                buffer.resize(n as usize / 8 + 1, 0);
                continue;
            }
            _ => return vec![],
        }
        let (mut l, mut p) = (vec![], first as *const IP_ADAPTER_ADDRESSES_LH);
        while let Some(a) = unsafe { p.as_ref() } {
            let connected = a.OperStatus == IfOperStatusUp && !a.FirstGatewayAddress.is_null();
            if connected && [ETHERNET, WIRELESS].contains(&a.IfType) {
                let id = unsafe { a.AdapterName.to_string() }.unwrap_or_default();
                l.push(Adapter { id, index: unsafe { a.Anonymous1.Anonymous.IfIndex } });
            }
            p = a.Next;
        }
        return l;
    }
    vec![]
}

fn addresses(s: &str) -> Vec<IpAddr> {
    s.split([',', ' ']).filter_map(|x| x.trim().parse().ok()).collect()
}

fn configured(id: &str) -> Vec<IpAddr> {
    ["Tcpip", "Tcpip6"]
        .iter()
        .filter_map(|p| {
            Key::hklm()
                .look(&format!("SYSTEM\\CurrentControlSet\\Services\\{p}\\Parameters\\Interfaces\\{id}"))?
                .s("NameServer")
        })
        .flat_map(|s| addresses(&s))
        .collect()
}

fn v4(l: &[IpAddr]) -> Vec<IpAddr> {
    l.iter().copied().filter(IpAddr::is_ipv4).collect()
}

pub fn is_set(wanted: &str) -> Option<bool> {
    let (l, wanted) = (adapters(), v4(&addresses(wanted)));
    (!l.is_empty()).then(|| l.iter().all(|a| v4(&configured(&a.id)) == wanted))
}

pub fn save() -> String {
    adapters().iter().map(|a| format!("{}={}", a.id, joined(&configured(&a.id)))).collect::<Vec<_>>().join(";")
}
fn joined(l: &[IpAddr]) -> String {
    l.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
}

pub fn show(saved: &str) -> String {
    let mut l: Vec<&str> = saved.split(';').filter_map(|x| x.split_once('=')).map(|x| x.1).collect();
    l.dedup();
    let named = |x: &str| if x.is_empty() { c!("automatic").to_string() } else { x.replace(',', ", ") };
    l.into_iter().map(named).collect::<Vec<_>>().join("; ")
}

fn script(index: u32, servers: &[IpAddr]) -> String {
    if servers.is_empty() {
        return format!("Set-DnsClientServerAddress -InterfaceIndex {index} -ResetServerAddresses;");
    }
    let quoted = |v6: bool| {
        let l: Vec<String> = servers.iter().filter(|x| x.is_ipv6() == v6).map(|x| format!("'{x}'")).collect();
        l.join(",")
    };
    let mut s = String::new();
    if !quoted(false).is_empty() {
        s += &format!("Set-DnsClientServerAddress -InterfaceIndex {index} -ServerAddresses {};", quoted(false));
    }
    if !quoted(true).is_empty() {
        s += &format!(
            "Set-DnsClientServerAddress -InterfaceIndex {index} -ServerAddresses {} -ErrorAction SilentlyContinue;",
            quoted(true)
        );
    }
    s
}

fn change(body: &str) -> Res<()> {
    if body.is_empty() {
        return Ok(());
    }
    command::required(
        "powershell.exe",
        &format!("-NoProfile -NonInteractive -Command \"$ErrorActionPreference='Stop';{body}Clear-DnsClientCache\""),
    )
}

pub fn set(wanted: &str) -> Res<()> {
    let servers = addresses(wanted);
    change(&adapters().iter().map(|a| script(a.index, &servers)).collect::<String>())
}

pub fn restore(saved: &str) -> Res<()> {
    let l = adapters();
    let body = |x: &str| {
        let (id, servers) = x.split_once('=')?;
        Some(script(l.iter().find(|a| a.id == id)?.index, &addresses(servers)))
    };
    change(&saved.split(';').filter_map(body).collect::<String>())
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let saved = save();
    r.write(format!("  {} connected adapter(s), {}", adapters().len(), show(&saved)));
    r.check(adapters().is_empty() || saved.starts_with('{'), "the DNS record names the adapter");
    r.check(
        script(7, &addresses("1.1.1.1,1.0.0.1,2606:4700:4700::1111"))
            == "Set-DnsClientServerAddress -InterfaceIndex 7 -ServerAddresses '1.1.1.1','1.0.0.1';Set-DnsClientServerAddress -InterfaceIndex 7 -ServerAddresses '2606:4700:4700::1111' -ErrorAction SilentlyContinue;",
        "both address families are written",
    );
    r.check(script(7, &addresses("")).ends_with("-ResetServerAddresses;"), "an automatic address is restored");
    r.check(addresses("1.1.1.1';calc;'").is_empty(), "text that is no address never reaches the command");
}
