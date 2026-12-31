use crate::common::answers;
use std::path::Path;
use std::sync::RwLock;

static KEPT: RwLock<Vec<String>> = RwLock::new(Vec::new());

fn plain(y: &str) -> String {
    let y = y.to_lowercase();
    let y = match y.strip_prefix(r"\\?\unc\") {
        Some(rest) => format!(r"\\{rest}"),
        None => y.strip_prefix(r"\\?\").unwrap_or(&y).to_string(),
    };
    y.trim_end_matches('\\').into()
}

fn forms(y: &Path) -> Vec<String> {
    let mut l = vec![plain(&y.to_string_lossy())];
    let whole = if answers(y) { std::fs::canonicalize(y).ok() } else { None };
    l.extend(whole.map(|u| plain(&u.to_string_lossy())));
    l.dedup();
    l
}

fn inside(y: &str, k: &str) -> bool {
    y.strip_prefix(k).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

pub fn within(y: &Path, k: &Path) -> bool {
    let k = forms(k);
    forms(y).iter().any(|y| k.iter().any(|k| inside(y, k)))
}

pub fn keep(l: &[String]) {
    let l = l.iter().map(Path::new).filter(|y| y.is_absolute()).flat_map(forms).collect();
    *KEPT.write().unwrap_or_else(|e| e.into_inner()) = l;
}

fn any(y: impl FnOnce() -> Vec<String>, hit: impl Fn(&str, &str) -> bool) -> bool {
    let l = KEPT.read().unwrap_or_else(|e| e.into_inner());
    !l.is_empty() && y().iter().any(|y| l.iter().any(|k| hit(y, k)))
}

pub fn holds(y: &Path) -> bool {
    any(|| forms(y), inside)
}
pub fn holds_final(y: &str) -> bool {
    any(|| vec![plain(y)], inside)
}
pub fn touches(y: &Path) -> bool {
    any(|| forms(y), |y, k| inside(y, k) || inside(k, y))
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, folder: &Path) {
    use crate::cleanup::{clear_out, delete_path, to_bin, walk};
    let ground = folder.join("Kept test");
    let (kept, beside) = (ground.join("a\\Kept"), ground.join("a\\Kept too"));
    for k in [&kept, &beside] {
        std::fs::create_dir_all(k.join("sub")).unwrap();
        std::fs::write(k.join("sub\\f.txt"), "x").unwrap();
    }
    let here = |k: &Path| k.join("sub\\f.txt").is_file();
    let upper = kept.to_string_lossy().to_uppercase() + "\\";
    keep(&[upper, "relative".into(), String::new()]);
    r.check(holds(&kept) && holds(&kept.join("sub\\f.txt")), "a protected folder and what is in it are recognised");
    r.check(!holds(&beside) && !holds(&ground), "a folder with a similar name or around it isn't inside");
    r.check(touches(&ground) && !touches(&beside), "a folder that holds a protected one is touched");
    r.check(holds_final(&format!(r"\\?\{}\x", kept.display())), "so is the form Windows gives for an open file");
    let s = clear_out(&ground, &|_, _| true);
    r.check(here(&kept) && !here(&beside) && s.remaining == 0, "clearing a folder leaves the protected one in it");
    let s = delete_path("app", &kept);
    r.check(here(&kept) && s.bytes == 0, "deleting it by its own path does nothing");
    let refused = to_bin(&[ground.join("a")]);
    r.check(refused.is_err() && here(&kept), format!("neither does the Recycle Bin: {refused:?}"));
    let mut seen = 0;
    walk(&ground, &mut |_, _| seen += 1, &mut |_, _| {});
    r.check(seen == 1, "its size can still be measured");
    keep(&[]);
    clear_out(&ground, &|_, _| true);
    r.check(!here(&kept), "without protection it goes");
    let _ = std::fs::remove_dir_all(&ground);
}
