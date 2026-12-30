use std::cell::RefCell;
use windows::Win32::System::Com::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface, Result};

thread_local! { static SCHEDULER: RefCell<Option<ITaskService>> = const { RefCell::new(None) }; }

pub fn scheduler() -> Result<ITaskService> {
    SCHEDULER.with_borrow_mut(|s| {
        if let Some(x) = s {
            return Ok(x.clone());
        }
        let x: ITaskService = unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)? };
        let b = VARIANT::default();
        unsafe { x.Connect(&b, &b, &b, &b)? };
        *s = Some(x.clone());
        Ok(x)
    })
}

fn locate(path: &str) -> Result<IRegisteredTask> {
    let (k, name) = path.rsplit_once('\\').unwrap_or(("", path));
    let k = if k.is_empty() { "\\" } else { k };
    unsafe { scheduler()?.GetFolder(&BSTR::from(k))?.GetTask(&BSTR::from(name)) }
}

pub fn status(path: &str) -> i32 {
    locate(path).and_then(|g| unsafe { g.State() }).map(|s| s.0).unwrap_or(-1)
}

pub fn exe(path: &str) -> Option<String> {
    the_program(&locate(path).ok()?)
}
fn the_program(g: &IRegisteredTask) -> Option<String> {
    unsafe {
        let a = g.Definition().ok()?.Actions().ok()?.get_Item(1).ok()?;
        let mut p = BSTR::new();
        a.cast::<IExecAction>().ok()?.Path(&mut p).ok()?;
        Some(p.to_string())
    }
}

pub fn all() -> Vec<(String, String)> {
    fn walk(k: &ITaskFolder, l: &mut Vec<(String, String)>) -> Result<()> {
        unsafe {
            let g = k.GetTasks(TASK_ENUM_HIDDEN.0)?;
            for i in 1..=g.Count()? {
                let Ok(g) = g.get_Item(&VARIANT::from(i)) else { continue };
                if let (Ok(path), Some(exe)) = (g.Path(), the_program(&g)) {
                    l.push((path.to_string(), exe));
                }
            }
            let a = k.GetFolders(0)?;
            for i in 1..=a.Count()? {
                let Ok(k) = a.get_Item(&VARIANT::from(i)) else { continue };
                if k.Path().is_ok_and(|y| y != "\\Microsoft") {
                    let _ = walk(&k, l);
                }
            }
        }
        Ok(())
    }
    let mut l = vec![];
    let _ = scheduler().and_then(|s| unsafe { s.GetFolder(&BSTR::from("\\")) }).and_then(|k| walk(&k, &mut l));
    l
}
