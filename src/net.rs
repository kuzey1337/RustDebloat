use crate::common::*;
use crate::dns::{self, Adapter};
use crate::engine::{list, text_of};
use crate::reg::{Key, RegValue};
use crate::{c, command, hosts};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::*;

pub const SETTING: &str = "network-backup";
pub const OWN_DNS: &str = "dns-custom";
const LARGEST: u64 = 2 << 20;

pub const SERVERS: [(&str, &str, &str); 6] = [
    ("Cloudflare", "1.1.1.1,1.0.0.1", "dns-cloudflare"),
    ("Google", "8.8.8.8,8.8.4.4", "dns-google"),
    ("Quad9", "9.9.9.9,149.112.112.112", "dns-quad9"),
    ("AdGuard", "94.140.14.14,94.140.15.15", "dns-adguard"),
    ("OpenDNS", "208.67.222.222,208.67.220.220", ""),
    ("Control D", "76.76.2.0,76.76.10.0", ""),
];
const SITES: [&str; 6] = ["google.com", "youtube.com", "wikipedia.org", "microsoft.com", "github.com", "amazon.com"];
const ROUNDS: usize = 3;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Reading {
    pub ms: Option<f32>,
    pub jitter: f32,
    pub lost: u32,
}

impl Reading {
    fn of(l: &[Option<f32>]) -> Reading {
        let got: Vec<f32> = l.iter().flatten().copied().collect();
        let steps: Vec<f32> = got.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        let jitter = if steps.is_empty() { 0.0 } else { steps.iter().sum::<f32>() / steps.len() as f32 };
        let mut sorted = got.clone();
        sorted.sort_by(f32::total_cmp);
        let lost = if l.is_empty() { 100 } else { ((l.len() - got.len()) * 100).div_ceil(l.len()) as u32 };
        Reading { ms: sorted.get(sorted.len() / 2).copied(), jitter, lost }
    }
}

fn question(id: u16, site: &str) -> Vec<u8> {
    let mut b = vec![(id >> 8) as u8, id as u8, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for part in site.split('.') {
        b.push(part.len() as u8);
        b.extend(part.bytes());
    }
    b.extend([0, 0, 1, 0, 1]);
    b
}

fn ask_server(server: IpAddr, port: u16, id: u16, site: &str, wait: Duration) -> Option<f32> {
    let any: SocketAddr = if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }.parse().ok()?;
    let s = UdpSocket::bind(any).ok()?;
    s.connect((server, port)).ok()?;
    let started = Instant::now();
    s.send(&question(id, site)).ok()?;
    let mut b = [0u8; 1500];
    loop {
        s.set_read_timeout(Some(wait.checked_sub(started.elapsed()).filter(|d| !d.is_zero())?)).ok()?;
        let n = s.recv(&mut b).ok()?;
        if n >= 12 && b[..2] == [(id >> 8) as u8, id as u8] && b[2] & 0x80 != 0 {
            return Some(started.elapsed().as_secs_f32() * 1000.0);
        }
    }
}

fn measure_server(server: IpAddr, port: u16, wait: Duration) -> Reading {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.subsec_nanos());
    let mut l = vec![];
    for n in 0..ROUNDS * SITES.len() {
        let id = (seed as usize).wrapping_mul(31).wrapping_add(n * 7919) as u16;
        l.push(ask_server(server, port, id, SITES[n % SITES.len()], wait));
        if l.len() == 3 && l.iter().all(Option::is_none) {
            break;
        }
    }
    let warm = if l.len() > SITES.len() { &l[SITES.len()..] } else { &l[..] };
    Reading { lost: Reading::of(&l).lost, ..Reading::of(warm) }
}

fn first_answer(servers: &[IpAddr], port: u16, wait: Duration) -> Reading {
    let l = servers.iter().map(|x| measure_server(*x, port, wait));
    l.into_iter().find(|a| a.ms.is_some()).unwrap_or(Reading { lost: 100, ..Default::default() })
}

pub fn dns_speed(servers: &str) -> Reading {
    first_answer(&dns::addresses(servers), 53, Duration::from_millis(1200))
}

pub fn in_use() -> String {
    let l: Vec<String> =
        dns::adapters().first().map(|a| a.dns.iter().map(|x| x.to_string()).collect()).unwrap_or_default();
    l.join(",")
}

pub fn router() -> Option<IpAddr> {
    dns::adapters().iter().flat_map(|a| a.gateways.clone()).find(IpAddr::is_ipv4)
}

pub fn site(typed: &str) -> String {
    let s = typed.trim();
    let s = s.split_once("://").map_or(s, |x| x.1);
    s.split(['/', '?', ':', ' ']).next().unwrap_or_default().chars().filter(|c| !c.is_control()).collect()
}

fn find(host: &str) -> Res<Ipv4Addr> {
    let l = (site(host).as_str(), 0u16).to_socket_addrs().map_err(|_| c!("No such address").to_string())?;
    let v4 = |a: SocketAddr| if let IpAddr::V4(x) = a.ip() { Some(x) } else { None };
    l.into_iter().find_map(v4).ok_or_else(|| c!("No such address").into())
}

pub fn ping(host: &str, times: usize, pause: Duration, stop: &dyn Fn() -> bool) -> Res<Reading> {
    let target = find(host)?;
    let h = unsafe { IcmpCreateFile() }.map_err(|e| e.message())?;
    let data = [b'r'; 32];
    let mut l = vec![];
    for n in 0..times {
        if stop() {
            break;
        }
        if n > 0 {
            std::thread::sleep(pause);
        }
        let mut answer = [0u64; 32];
        let started = Instant::now();
        let got = unsafe {
            IcmpSendEcho(
                h,
                u32::from_ne_bytes(target.octets()),
                data.as_ptr() as *const _,
                data.len() as u16,
                None,
                answer.as_mut_ptr() as *mut _,
                size_of_val(&answer) as u32,
                1000,
            )
        };
        let took = started.elapsed().as_secs_f32() * 1000.0;
        let reply = unsafe { &*(answer.as_ptr() as *const ICMP_ECHO_REPLY) };
        let fine = got > 0 && reply.Status == 0;
        l.push(fine.then(|| took.min(reply.RoundTripTime as f32 + 1.0)));
    }
    unsafe {
        let _ = IcmpCloseHandle(h);
    }
    Ok(Reading::of(&l))
}

#[derive(Clone, Default, PartialEq, Debug)]
struct Address {
    id: String,
    name: String,
    automatic: bool,
    ip: String,
    mask: String,
    gateway: String,
    dns: String,
}

fn address(a: &Adapter) -> Address {
    let k = Key::hklm().look(&format!("SYSTEM\\CurrentControlSet\\Services\\Tcpip\\Parameters\\Interfaces\\{}", a.id));
    let first = |name: &str| {
        let value = k.as_ref().and_then(|k| k.value(name).ok().flatten());
        value.map(|v| v.rows()).unwrap_or_default().into_iter().next().unwrap_or_default()
    };
    let automatic = k.as_ref().and_then(|k| k.n("EnableDHCP")) != Some(0);
    let given = |name: &str| if automatic { String::new() } else { first(name) };
    Address {
        id: a.id.clone(),
        name: a.name.clone(),
        automatic,
        ip: given("IPAddress"),
        mask: given("SubnetMask"),
        gateway: given("DefaultGateway"),
        dns: dns::configured_text(&a.id),
    }
}

impl Address {
    fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "automatic": self.automatic, "ip": self.ip, "mask": self.mask, "gateway": self.gateway, "dns": self.dns })
    }

    fn read(v: &Value) -> Option<Address> {
        let plain = |name: &str| text_of(v, name).parse::<Ipv4Addr>().map(|a| a.to_string()).unwrap_or_default();
        let id = text_of(v, "id");
        let fine = id.len() == 38 && id.bytes().all(|b| b.is_ascii_hexdigit() || b"{}-".contains(&b));
        let a = Address {
            id,
            name: text_of(v, "name").chars().filter(|c| !c.is_control()).take(80).collect(),
            automatic: v["automatic"].as_bool()?,
            ip: plain("ip"),
            mask: plain("mask"),
            gateway: plain("gateway"),
            dns: dns::joined(&dns::addresses(&text_of(v, "dns"))),
        };
        (fine && (a.automatic || !a.ip.is_empty() && !a.mask.is_empty())).then_some(a)
    }

    fn same(&self, o: &Address) -> bool {
        self.same_place(o) && self.dns == o.dns
    }
    fn same_place(&self, o: &Address) -> bool {
        self.automatic == o.automatic
            && (self.automatic || self.ip == o.ip && self.mask == o.mask && self.gateway == o.gateway)
    }

    fn command(&self, index: u32) -> String {
        if self.automatic {
            return format!("interface ipv4 set address name={index} source=dhcp");
        }
        let gateway = if self.gateway.is_empty() { "none" } else { &self.gateway };
        format!(
            "interface ipv4 set address name={index} source=static address={} mask={} gateway={gateway}",
            self.ip, self.mask
        )
    }
}

fn read_list(text: &str) -> Vec<Address> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    v.as_array().map(|l| l.iter().filter_map(Address::read).collect()).unwrap_or_default()
}

pub fn save() -> String {
    Value::Array(dns::adapters().iter().map(|a| address(a).json()).collect()).to_string()
}

pub fn is_set(wanted: &str) -> Option<bool> {
    let now: Vec<Address> = dns::adapters().iter().map(address).collect();
    let l: Vec<bool> =
        read_list(wanted).iter().filter_map(|w| now.iter().find(|n| n.id == w.id).map(|n| n.same(w))).collect();
    (!l.is_empty()).then(|| l.iter().all(|same| *same))
}

pub fn set(wanted: &str) -> Res<()> {
    let l = read_list(wanted);
    for a in dns::adapters() {
        let Some(w) = l.iter().find(|w| w.id == a.id) else { continue };
        let now = address(&a);
        if !now.same_place(w) {
            command::required("netsh.exe", &w.command(a.index))?;
        }
        if now.dns != w.dns {
            dns::set_one(a.index, &w.dns)?;
        }
    }
    Ok(())
}

pub fn show(text: &str) -> String {
    let one = |a: &Address| if a.automatic { c!("automatic").to_string() } else { a.ip.clone() };
    read_list(text).iter().map(|a| format!("{}: {}", a.name, one(a))).collect::<Vec<_>>().join("; ")
}

const PROXY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
const PROXY_TEXTS: [&str; 3] = ["ProxyServer", "ProxyOverride", "AutoConfigURL"];

pub fn backup() -> Value {
    let k = Key::hkcu().look(PROXY);
    let text = |name: &str| k.as_ref().and_then(|k| k.s(name));
    let mut proxy = json!({ "ProxyEnable": k.as_ref().and_then(|k| k.n("ProxyEnable")).unwrap_or(0) });
    for name in PROXY_TEXTS {
        proxy[name] = json!(text(name));
    }
    let hosts = hosts::Hosts::read().map(|h| hex(&h.bytes())).unwrap_or_default();
    let adapters: Value = serde_json::from_str(&save()).unwrap_or_default();
    json!({ "rustdebloat_network": 1, "saved": timestamp(), "adapters": adapters, "proxy": proxy, "hosts": hosts })
}

pub struct Backup {
    pub saved: String,
    pub ops: Vec<String>,
    pub adapters: Vec<(String, String, String, bool)>,
}

pub fn open(path: &Path) -> Res<Backup> {
    let foreign = || c!("This isn't a network backup of RustDebloat.").to_string();
    if std::fs::metadata(path).map_err(io_error)?.len() > LARGEST {
        return Err(foreign());
    }
    let v: Value = serde_json::from_slice(&std::fs::read(path).map_err(io_error)?).map_err(|_| foreign())?;
    read_backup(&v).ok_or_else(foreign)
}

pub fn read_backup(v: &Value) -> Option<Backup> {
    if !v["rustdebloat_network"].is_number() {
        return None;
    }
    let l: Vec<Address> = list(v, "adapters").iter().filter_map(Address::read).collect();
    let here = dns::adapters();
    let mut ops = vec![];
    if l.iter().any(|a| here.iter().any(|h| h.id == a.id)) {
        let text = Value::Array(l.iter().map(Address::json).collect()).to_string();
        ops.push(format!("network|{}", hex(text.as_bytes())));
    }
    let bytes = hex_decode(&text_of(v, "hosts")).unwrap_or_default();
    if !bytes.is_empty() && bytes.len() <= hosts::LARGEST {
        ops.push(format!("hosts|{}", hex(&bytes)));
    }
    let root = format!("HKCU/{}", PROXY.replace('\\', "/"));
    if let Some(n) = v["proxy"]["ProxyEnable"].as_u64() {
        ops.push(format!("{root}|ProxyEnable|d|{}", n.min(1)));
        for name in PROXY_TEXTS {
            match v["proxy"][name].as_str().filter(|s| !s.contains(['|', '\r', '\n', '\0'])) {
                Some(s) => ops.push(format!("{root}|{name}|s|{s}")),
                None => ops.push(format!("{root}|{name}|-")),
            }
        }
    }
    let shown = |a: &Address| {
        let place = if a.automatic { c!("automatic").to_string() } else { a.ip.clone() };
        let dns = if a.dns.is_empty() { c!("automatic").to_string() } else { a.dns.replace(',', ", ") };
        (a.name.clone(), place, dns, here.iter().any(|h| h.id == a.id))
    };
    Some(Backup { saved: text_of(v, "saved"), adapters: l.iter().map(shown).collect(), ops })
}

pub fn value(wanted_hex: &str) -> Res<RegValue> {
    let bytes = hex_decode(wanted_hex)?;
    Ok(RegValue::string(crate::reg::SZ, &String::from_utf8(bytes).map_err(|e| e.to_string())?))
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let ms = |l: &[i32]| l.iter().map(|n| (*n >= 0).then_some(*n as f32)).collect::<Vec<_>>();
    let a = Reading::of(&ms(&[10, 12, -1, 11, 30]));
    r.check(
        a.ms == Some(12.0) && a.lost == 20 && (a.jitter - 22.0 / 3.0).abs() < 0.01,
        format!("median, jitter and loss are worked out {a:?}"),
    );
    r.check(Reading::of(&ms(&[-1, -1])) == Reading { ms: None, jitter: 0.0, lost: 100 }, "no answer is all lost");
    r.check(Reading::of(&[]).lost == 100, "so is no question");
    let q = question(0x1234, "a.example.com");
    r.check(
        q[..4] == [0x12, 0x34, 1, 0] && q[12..] == *b"\x01a\x07example\x03com\x00\x00\x01\x00\x01",
        "a name question is built",
    );

    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let answering = std::thread::spawn(move || {
        let mut b = [0u8; 600];
        server.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        for n in 0..ROUNDS * SITES.len() {
            let Ok((len, from)) = server.recv_from(&mut b) else { return n };
            let mut wrong = b[..len].to_vec();
            (wrong[0], wrong[2]) = (!wrong[0], 0x80);
            let _ = server.send_to(&wrong, from);
            b[2] |= 0x80;
            if n != 4 {
                let _ = server.send_to(&b[..len], from);
            }
        }
        ROUNDS * SITES.len()
    });
    let both = dns::addresses("fe80::3e6a:d2ff:fead:1,127.0.0.1");
    let a = first_answer(&both, port, Duration::from_millis(300));
    r.check(both.len() == 2 && a.ms.is_some(), "a DNS address that can't be reached doesn't hide the next one");
    let asked = answering.join().unwrap();
    r.check(
        asked == ROUNDS * SITES.len() && a.ms.is_some_and(|m| m < 100.0) && a.lost == 6,
        format!("a server is timed, a foreign answer is ignored {a:?}"),
    );
    let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
    let started = Instant::now();
    let a =
        measure_server("127.0.0.1".parse().unwrap(), silent.local_addr().unwrap().port(), Duration::from_millis(60));
    r.check(a.lost == 100 && started.elapsed().as_millis() < 1500, format!("a silent one is given up soon {a:?}"));

    let a = ping("127.0.0.1", 4, Duration::ZERO, &|| false);
    r.check(
        a.as_ref().is_ok_and(|a| a.lost == 0 && a.ms.is_some_and(|m| m < 50.0)),
        format!("this PC answers a ping {a:?}"),
    );
    r.check(ping("no such host!", 1, Duration::ZERO, &|| false).is_err(), "an unknown name is said");
    r.check(
        site(" https://www.example.com:8080/a?b ") == "www.example.com" && site("1.1.1.1") == "1.1.1.1",
        "an address typed as a link works",
    );

    let id = "{11111111-2222-3333-4444-555555555555}";
    let fixed = json!({ "id": id, "name": "Ethernet", "automatic": false, "ip": "192.168.1.20", "mask": "255.255.255.0", "gateway": "192.168.1.1", "dns": "1.1.1.1" });
    let a = Address::read(&fixed).unwrap();
    r.check(a.json() == fixed, "an adapter comes back as it was saved");
    r.check(
        a.command(7)
            == "interface ipv4 set address name=7 source=static address=192.168.1.20 mask=255.255.255.0 gateway=192.168.1.1"
            && Address { automatic: true, ..a.clone() }.command(7) == "interface ipv4 set address name=7 source=dhcp",
        "a fixed and an automatic address are written",
    );
    let mut bad = fixed.clone();
    bad["ip"] = json!("1.2.3.4 & calc");
    r.check(Address::read(&bad).is_none(), "an address that is none is refused");
    bad["automatic"] = json!(true);
    bad["id"] = json!("..\\..\\x");
    r.check(Address::read(&bad).is_none(), "so is a strange adapter");
    let now = save();
    r.write(format!("  {}, dns {}, router {:?}", show(&now), in_use(), router()));
    r.check(dns::adapters().is_empty() || is_set(&now) == Some(true), "the present settings count as set");
    let whole = backup();
    let back = read_backup(&whole).unwrap();
    let ops: Vec<_> = back.ops.iter().map(|o| crate::engine::Op::parse(o)).collect();
    r.check(
        ops.iter().all(|o| o.is_ok()) && back.ops.len() >= 4,
        format!("a backup turns into {} operations", ops.len()),
    );
    r.check(read_backup(&json!({ "rustdebloat": 1 })).is_none(), "another file is refused");
}
