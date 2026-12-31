use crate::common::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::System::Power::*;
use windows::core::GUID;

const COPY_PREFIX: u128 = 0x52444c54_0000_4000_8000_000000000000;

fn guid(s: &str) -> Res<GUID> {
    let digits: String = s.chars().filter(|c| *c != '-').collect();
    u128::from_str_radix(&digits, 16)
        .ok()
        .filter(|_| digits.len() == 32)
        .map(GUID::from_u128)
        .ok_or_else(|| format!("Bad power id: {s}"))
}
fn text(g: &GUID) -> String {
    let h = format!("{:032x}", g.to_u128());
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

fn done(e: WIN32_ERROR) -> Res<()> {
    if e == ERROR_SUCCESS { Ok(()) } else { Err(error(e.0)) }
}

fn own_copy(plan: &GUID) -> GUID {
    GUID::from_u128(COPY_PREFIX | plan.to_u128() >> 80)
}

pub fn active() -> Res<GUID> {
    let mut p = std::ptr::null_mut();
    unsafe {
        done(PowerGetActiveScheme(None, &mut p))?;
        let g = *p;
        let _ = LocalFree(Some(HLOCAL(p as *mut _)));
        Ok(g)
    }
}

fn plans() -> Vec<GUID> {
    let mut l = vec![];
    for i in 0.. {
        let (mut g, mut n) = (GUID::zeroed(), 16u32);
        let r =
            unsafe { PowerEnumerate(None, None, None, ACCESS_SCHEME, i, Some(&mut g as *mut GUID as *mut u8), &mut n) };
        if r != ERROR_SUCCESS {
            break;
        }
        l.push(g);
    }
    l
}

pub fn is_active(plan: &str) -> Res<bool> {
    let (wanted, now) = (guid(plan)?, active()?);
    Ok(now == wanted || now == own_copy(&wanted))
}

fn duplicate(source: &GUID, copy: &GUID) -> Res<()> {
    let mut target = *copy;
    let mut p: *mut GUID = &mut target;
    done(unsafe { PowerDuplicateScheme(None, source, &mut p) })
}

pub fn activate(plan: &str) -> Res<()> {
    let wanted = guid(plan)?;
    let known = plans();
    let target = if known.contains(&wanted) { wanted } else { own_copy(&wanted) };
    if target != wanted && !known.contains(&target) {
        duplicate(&wanted, &target)?;
    }
    done(unsafe { PowerSetActiveScheme(None, Some(&target)) })
}

pub fn save_active() -> Res<String> {
    active().map(|g| text(&g))
}

pub fn restore_active(old: &str) -> Res<()> {
    let (old, now) = (guid(old)?, active()?);
    if old != now {
        done(unsafe { PowerSetActiveScheme(None, Some(&old)) })?;
        if now.to_u128() & COPY_PREFIX == COPY_PREFIX {
            let _ = unsafe { PowerDeleteScheme(None, &now) };
        }
    }
    Ok(())
}

fn ids(path: &str) -> Res<(GUID, GUID)> {
    let (group, setting) = path.split_once('/').ok_or_else(|| format!("Bad power setting: {path}"))?;
    Ok((guid(group)?, guid(setting)?))
}

fn read(plan: &GUID, path: &str) -> Res<Option<u32>> {
    let (group, setting) = ids(path)?;
    let mut n = 0;
    let r = unsafe { PowerReadACValueIndex(None, Some(plan), Some(&group), Some(&setting), &mut n) };
    Ok((r == ERROR_SUCCESS).then_some(n))
}
fn write(plan: &GUID, path: &str, n: u32) -> Res<()> {
    let (group, setting) = ids(path)?;
    done(unsafe { PowerWriteACValueIndex(None, plan, Some(&group), Some(&setting), n) })
}

pub fn value(path: &str) -> Res<Option<u32>> {
    read(&active()?, path)
}

pub fn save(path: &str) -> Res<Option<String>> {
    let plan = active()?;
    Ok(read(&plan, path)?.map(|n| format!("{} {n}", text(&plan))))
}

pub fn set(path: &str, n: u32) -> Res<()> {
    let plan = active()?;
    write(&plan, path, n)?;
    done(unsafe { PowerSetActiveScheme(None, Some(&plan)) })
}

pub fn restore(path: &str, old: &str) -> Res<()> {
    let (plan, n) = old.split_once(' ').ok_or_else(|| format!("Bad power record: {old}"))?;
    let (plan, n) = (guid(plan)?, n.parse().map_err(|_| format!("Bad power record: {old}"))?);
    if !plans().contains(&plan) {
        return Ok(());
    }
    write(&plan, path, n)?;
    if active()? == plan {
        done(unsafe { PowerSetActiveScheme(None, Some(&plan)) })?;
    }
    Ok(())
}

pub fn plan_name(plan: &str) -> String {
    let Ok(g) = guid(plan) else { return plan.into() };
    let (mut b, mut n) = ([0u8; 512], 512u32);
    let r = unsafe { PowerReadFriendlyName(None, Some(&g), None, None, Some(b.as_mut_ptr()), &mut n) };
    if r != ERROR_SUCCESS {
        return plan.into();
    }
    narrow(&b[..n as usize].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report) {
    const USB: &str = "2a737441-1930-4402-8d77-b2bebba308a3/48e6b7a6-50f5-4782-a5d4-53bb8f07e226";
    let before = active().unwrap();
    let trial = GUID::from_u128(0x52444c54_7e57_4000_8000_0000000000ff);
    r.write(format!("  active plan {} ({}), {} plans", text(&before), plan_name(&text(&before)), plans().len()));
    r.check(guid(&text(&before)).unwrap() == before && guid("1234").is_err(), "plan ids are read and written alike");
    let ready = duplicate(&before, &trial);
    if ready.is_err() && ready == done(windows::Win32::Foundation::ERROR_ACCESS_DENIED) {
        r.check(!plans().contains(&trial) && active().unwrap() == before, "a refused trial plan changes nothing");
        return r.write("  Windows doesn't allow a trial power plan here, skipped");
    }
    r.check(ready.is_ok() && plans().contains(&trial), format!("a trial plan is made {ready:?}"));
    let old = read(&trial, USB).unwrap();
    let new = 1 - old.unwrap_or(0).min(1);
    r.check(
        old.is_some() && write(&trial, USB, new).is_ok() && read(&trial, USB).unwrap() == Some(new),
        format!("a value is written to it: {old:?} -> {new}"),
    );
    let back = restore(USB, &format!("{} {}", text(&trial), old.unwrap_or(0)));
    r.check(back.is_ok() && read(&trial, USB).unwrap() == old, "and put back from the record");
    let _ = unsafe { PowerDeleteScheme(None, &trial) };
    r.check(
        !plans().contains(&trial) && active().unwrap() == before,
        "the trial plan is gone and the active plan was never touched",
    );
    r.check(restore(USB, &format!("{} 1", text(&trial))).is_ok(), "a plan deleted since then is not an error");
}
