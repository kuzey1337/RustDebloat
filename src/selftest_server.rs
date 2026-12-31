use crate::common::sha256;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SIZE: usize = 3 << 20;
pub const SLOW: &str = "Vivaldi.Vivaldi";
pub const REFUSED: &str = "LibreWolf.LibreWolf";
pub const WRONG: &str = "Opera.Opera";

pub fn payload(id: &str) -> Vec<u8> {
    let seed = id.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    (0..SIZE as u32).map(|i| (seed.wrapping_add(i).wrapping_mul(2_654_435_761) >> 24) as u8).collect()
}

pub fn hash_of(id: &str) -> String {
    if id == WRONG { "0".repeat(64) } else { sha256(&payload(id)).unwrap() }
}

pub static BUSY: AtomicU64 = AtomicU64::new(0);

pub struct Server {
    pub address: String,
    pub log: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(vec![]));
        let (shared, base) = (log.clone(), address.clone());
        std::thread::spawn(move || {
            for link in listener.incoming().flatten() {
                let (shared, base) = (shared.clone(), base.clone());
                std::thread::spawn(move || serve(link, &shared, &base));
            }
        });
        Server { address, log }
    }
    pub fn count(&self, part: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|l| l.contains(part)).count()
    }
}

fn serve(mut link: TcpStream, log: &Mutex<Vec<String>>, base: &str) -> Option<()> {
    let mut l = BufReader::new(link.try_clone().ok()?).lines();
    let first = l.next()?.ok()?;
    let path = first.split(' ').nth(1)?.to_string();
    let mut from = 0;
    for line in l {
        let line = line.ok()?.to_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(range) = line.strip_prefix("range: bytes=") {
            from = range.trim_end_matches('-').parse().ok()?;
        }
    }
    log.lock().unwrap().push(format!("{path} from {from}"));
    let id = path.rsplit('/').next()?;
    let mut head = |status: &str, more: String| {
        link.write_all(format!("HTTP/1.1 {status}\r\n{more}Connection: close\r\n\r\n").as_bytes()).ok()
    };
    if path.starts_with("/missing/") {
        return head("404 Not Found", "Content-Length: 0\r\n".into());
    }
    if path.starts_with("/refused/") {
        return head("403 Forbidden", "Content-Length: 0\r\n".into());
    }
    if path.starts_with("/dead/") {
        return None;
    }
    if path.starts_with("/moved/") {
        return head("302 Found", format!("Location: {base}/file/{id}\r\nContent-Length: 0\r\n"));
    }
    if path.starts_with("/later/") {
        return head("429 Too Many Requests", "Retry-After: 120\r\nContent-Length: 0\r\n".into());
    }
    if path.ends_with("/RustDebloat/releases/latest") && !path.starts_with("/repos/") {
        let project = path.trim_end_matches("/releases/latest");
        return head("302 Found", format!("Location: {base}{project}/releases/tag/v99.0.1\r\nContent-Length: 0\r\n"));
    }
    if path.contains("/releases/tag/") {
        return head("200 OK", "Content-Length: 0\r\n".into());
    }
    let until = BUSY.load(Ordering::Relaxed);
    if path.starts_with("/repos/") && until > 0 {
        let limit = format!("X-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: {until}\r\n");
        return head("403 rate limit exceeded", format!("{limit}Content-Length: 0\r\n"));
    }
    if path.starts_with("/repos/") {
        let project = path.trim_start_matches("/repos/").trim_end_matches("/releases/latest");
        let asset = |name: &str, good: bool| {
            let digest = if good { hash_of(name) } else { "0".repeat(64) };
            serde_json::json!({ "name": name, "digest": format!("sha256:{digest}"),
                "browser_download_url": format!("{base}/{project}/releases/download/v1/{name}") })
        };
        let l = [asset("a.exe", true), asset("WinRust.exe", false), asset("RustDebloat.exe", true)];
        let tag = if project.ends_with("/RustDebloat") { "v99.0.1" } else { "v1" };
        let notes = "- NVIDIA has an automatic mode\n- Apps can be updated";
        let text = serde_json::json!({ "tag_name": tag, "body": notes, "assets": l }).to_string();
        head("200 OK", format!("Content-Length: {}\r\n", text.len()))?;
        return link.write_all(text.as_bytes()).ok();
    }
    let all = payload(id);
    let body = &all[from..];
    let length = format!("Content-Length: {}\r\n", body.len());
    if from > 0 {
        head("206 Partial Content", format!("{length}Content-Range: bytes {from}-{}/{}\r\n", SIZE - 1, SIZE))?;
    } else {
        head("200 OK", if path.starts_with("/unknown/") { String::new() } else { length })?;
    }
    let most = if path.starts_with("/broken/") && from == 0 { SIZE / 3 } else { body.len() };
    for part in body[..most].chunks(64 << 10) {
        link.write_all(part).ok()?;
        std::thread::sleep(Duration::from_millis(if id == SLOW { 60 } else { 6 }));
    }
    Some(())
}
