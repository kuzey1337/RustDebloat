use crate::common::Res;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::*;
use windows::core::{BSTR, HSTRING, Result};

const AUTHN_WINNT: u32 = 10;

#[cfg(feature = "selftest")]
pub static BLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn connect(namespace: &str) -> Result<IWbemServices> {
    #[cfg(feature = "selftest")]
    if BLOCKED.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(windows::Win32::Foundation::E_ACCESSDENIED.into());
    }
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let blank = BSTR::new();
        let s = locator.ConnectServer(&BSTR::from(namespace), &blank, &blank, &blank, 0, &blank, None)?;
        CoSetProxyBlanket(
            &s,
            AUTHN_WINNT,
            0,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        Ok(s)
    }
}

fn rows(namespace: &str, query: &str, fields: &[&str]) -> Result<Vec<Vec<String>>> {
    let mut l = vec![];
    unsafe {
        let s = connect(namespace)?;
        let found = s.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(query),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )?;
        loop {
            let (mut row, mut n) = ([None], 0);
            found.Next(WBEM_INFINITE, &mut row, &mut n).ok()?;
            let Some(object) = row[0].take().filter(|_| n > 0) else { break };
            let read = |name: &&str| {
                let mut v = VARIANT::default();
                let read = object.Get(&HSTRING::from(*name), 0, &mut v, None, None);
                read.ok().and_then(|_| BSTR::try_from(&v).ok()).map(|b| b.to_string()).unwrap_or_default()
            };
            l.push(fields.iter().map(read).collect());
        }
    }
    Ok(l)
}

pub fn query(namespace: &str, query: &str, fields: &[&str]) -> Res<Vec<Vec<String>>> {
    crate::common::com();
    rows(namespace, query, fields).map_err(|e| e.message())
}

pub fn exists(namespace: &str, class: &str) -> bool {
    crate::common::com();
    let look = || unsafe {
        let mut object = None;
        connect(namespace)?.GetObject(&BSTR::from(class), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut object), None)?;
        Result::Ok(object.is_some())
    };
    look().unwrap_or(false)
}
