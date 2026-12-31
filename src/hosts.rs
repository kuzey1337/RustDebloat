use crate::c;
use crate::common::*;
use std::net::IpAddr;
use std::path::PathBuf;

pub const LARGEST: usize = 512 * 1024;
pub const SETTING: &str = "hosts-file";

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub on: bool,
    pub address: String,
    pub names: String,
    note: String,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Line {
    Other(String),
    Entry(Entry),
}

pub fn path() -> PathBuf {
    #[cfg(feature = "selftest")]
    return crate::journal::folder_path().join("hosts");
    #[cfg(not(feature = "selftest"))]
    system32().join("drivers\\etc\\hosts")
}

fn wide_text(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}
fn plain_bytes(text: &str) -> Vec<u8> {
    text.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect()
}

fn valid_name(s: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.len() <= 63
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            && !p.starts_with('-')
    };
    s.len() <= 253 && s.split('.').all(part)
}

fn entry(line: &str) -> Option<Entry> {
    let (on, rest) = match line.trim_start_matches("\u{ef}\u{bb}\u{bf}").trim().strip_prefix('#') {
        Some(rest) => (false, rest.trim_start_matches('#')),
        None => (true, line.trim_start_matches("\u{ef}\u{bb}\u{bf}")),
    };
    let (body, note) = rest.split_once('#').map_or((rest, ""), |(b, n)| (b, n));
    let mut words = body.split_whitespace();
    let address = words.next()?;
    let names: Vec<&str> = words.collect();
    let fits = address.parse::<IpAddr>().is_ok() && !names.is_empty() && names.iter().all(|n| valid_name(n));
    fits.then(|| Entry { on, address: address.into(), names: names.join(" "), note: note.trim().into() })
}

impl Entry {
    fn text(&self) -> String {
        let note = if self.note.is_empty() { String::new() } else { format!(" # {}", self.note) };
        format!("{}{} {}{note}", if self.on { "" } else { "# " }, self.address, self.names)
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Hosts {
    pub lines: Vec<Line>,
    raw: Vec<String>,
}

impl Hosts {
    pub fn parse(bytes: &[u8]) -> Hosts {
        let raw: Vec<String> = wide_text(bytes).lines().map(String::from).collect();
        let lines = raw.iter().map(|s| entry(s).map_or_else(|| Line::Other(s.clone()), Line::Entry)).collect();
        Hosts { lines, raw }
    }

    pub fn read() -> Res<Hosts> {
        match std::fs::read(path()) {
            Ok(b) if b.len() > LARGEST => {
                Err(c!("Your HOSTS file is a very long list. Edit it in Notepad instead.").into())
            }
            Ok(b) => Ok(Hosts::parse(&b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Hosts::default()),
            Err(e) => Err(io_error(e)),
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut text = String::new();
        for (n, line) in self.lines.iter().enumerate() {
            let old = self.raw.get(n).filter(|s| entry(s).as_ref() == self.entry(n));
            match (line, old) {
                (Line::Other(s), _) => text += s,
                (_, Some(s)) => text += s,
                (Line::Entry(e), None) => text += &e.text(),
            }
            text += "\r\n";
        }
        plain_bytes(&text)
    }

    pub fn entry(&self, n: usize) -> Option<&Entry> {
        match self.lines.get(n) {
            Some(Line::Entry(e)) => Some(e),
            _ => None,
        }
    }

    pub fn entries(&self) -> Vec<(usize, Entry)> {
        (0..self.lines.len()).filter_map(|n| Some((n, self.entry(n)?.clone()))).collect()
    }

    pub fn turn(&mut self, n: usize) {
        if let Some(Line::Entry(e)) = self.lines.get_mut(n) {
            e.on = !e.on;
        }
    }

    pub fn remove(&mut self, n: usize) {
        if n < self.lines.len() {
            self.lines.remove(n);
            if n < self.raw.len() {
                self.raw.remove(n);
            }
        }
    }

    pub fn add(&mut self, typed: &str) -> Res<()> {
        let words: Vec<&str> = typed.split_whitespace().collect();
        let given = words.first().is_some_and(|w| w.parse::<IpAddr>().is_ok());
        let (address, names) = if given { (words[0], &words[1..]) } else { ("0.0.0.0", &words[..]) };
        let site = |s: &str| {
            let s = s.split_once("://").map_or(s, |x| x.1);
            s.split(['/', '?', ':']).next().unwrap_or_default().to_lowercase()
        };
        let names: Vec<String> = names.iter().map(|n| site(n)).collect();
        if names.is_empty() || !names.iter().all(|n| valid_name(n)) {
            return Err(c!("Type a site name, or an address and a name.").into());
        }
        let known = |e: &Entry| names.iter().any(|n| e.names.split(' ').any(|o| equal(o, n)));
        if self.entries().iter().any(|(_, e)| known(e)) {
            return Err(c!("This name is already in the list.").into());
        }
        let e = Entry { on: true, address: address.into(), names: names.join(" "), note: String::new() };
        self.lines.push(Line::Entry(e));
        Ok(())
    }

    pub fn op(&self) -> String {
        format!("hosts|{}", hex(&self.bytes()))
    }
}

pub fn write(bytes: Option<&[u8]>) -> Res<()> {
    let y = path();
    if let Ok(m) = std::fs::metadata(&y) {
        let mut rights = m.permissions();
        if rights.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            rights.set_readonly(false);
            std::fs::set_permissions(&y, rights).map_err(io_error)?;
        }
    }
    match bytes {
        Some(b) => std::fs::write(&y, b).map_err(io_error),
        None => std::fs::remove_file(&y).map_err(io_error),
    }
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    let text = "# Copyright\r\n#\r\n#      102.54.94.97     rhino.acme.com          # source server\r\n\r\n127.0.0.1  localhost\r\n::1 localhost\r\n#0.0.0.0 ads.example.com\r\nnot an address\r\n";
    let mut h = Hosts::parse(text.as_bytes());
    r.check(h.bytes() == text.as_bytes(), "an untouched file is written back byte for byte");
    let l = h.entries();
    let seen: Vec<_> = l.iter().map(|(_, e)| (e.on, e.address.as_str(), e.names.as_str())).collect();
    let wanted = [
        (false, "102.54.94.97", "rhino.acme.com"),
        (true, "127.0.0.1", "localhost"),
        (true, "::1", "localhost"),
        (false, "0.0.0.0", "ads.example.com"),
    ];
    r.check(seen == wanted, format!("entries are told from comments {seen:?}"));
    h.turn(l[3].0);
    h.turn(l[0].0);
    let now = String::from_utf8(h.bytes()).unwrap();
    r.check(
        now.contains("\r\n0.0.0.0 ads.example.com\r\n")
            && now.contains("\r\n102.54.94.97 rhino.acme.com # source server\r\n")
            && now.contains("127.0.0.1  localhost\r\n"),
        "only the changed lines change",
    );
    h.turn(l[0].0);
    h.remove(l[1].0);
    r.check(
        h.entries().len() == 3 && !String::from_utf8(h.bytes()).unwrap().contains("127.0.0.1"),
        "a line is removed",
    );
    let added = h.add("https://Tracker.example.com/pixel?x=1").and_then(|_| h.add("192.168.1.5 nas files.home"));
    let now = String::from_utf8(h.bytes()).unwrap();
    r.check(
        added.is_ok() && now.ends_with("0.0.0.0 tracker.example.com\r\n192.168.1.5 nas files.home\r\n"),
        format!("a site is blocked and a name gets an address {added:?}"),
    );
    r.check(h.add("tracker.example.com").is_err(), "the same name isn't added twice");
    for wrong in ["", "1.2.3.4", "bad name!", "-x.com", "a..b", "1.2.3.4 x\u{131}.com"] {
        r.check(h.add(wrong).is_err(), format!("{wrong:?} is refused"));
    }
    let odd: Vec<u8> = b"\xef\xbb\xbf127.0.0.1 a.b\r\n# \xfd\xe7 caf\xe9\r\n".to_vec();
    let h = Hosts::parse(&odd);
    r.check(h.bytes() == odd && h.entries().len() == 1, "other letters in comments survive");
}
