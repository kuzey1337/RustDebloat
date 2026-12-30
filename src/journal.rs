use crate::common::*;
use crate::engine::{Previous, list, text_of};
use crate::{cf, legacy};
use serde_json::{Value, json};
use std::io::Write;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::CreateDirectoryW;
use windows::Win32::UI::Shell::FOLDERID_ProgramData;
use windows::core::{HSTRING, w};

pub const BACK: &str = "back:";

#[derive(Clone, Default, Debug)]
pub struct Record {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub group: String,
    pub sid: String,
    pub when: String,
    pub pfn: String,
    pub previous: Vec<Previous>,
}

#[derive(Clone, Default)]
pub struct Journal {
    pub records: Vec<Record>,
    pub metrics: Option<Value>,
}

pub fn folder_path() -> PathBuf {
    #[cfg(feature = "selftest")]
    if let Some(d) = std::env::var_os("RUSTDEBLOAT_TEST_JOURNAL") {
        return d.into();
    }
    folder(&FOLDERID_ProgramData).join("RustDebloat")
}

impl Journal {
    pub fn read() -> Res<Journal> {
        let k = match std::fs::read_to_string(folder_path().join("journal.json")) {
            Ok(m) => serde_json::from_str(m.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => match legacy::journal(&folder_path())? {
                Some(old) => old,
                None => return Ok(Journal::default()),
            },
            Err(e) => return Err(io_error(e)),
        };
        let mut d = Journal { records: vec![], metrics: k.get("metrics").filter(|o| o.is_object()).cloned() };
        for x in list(&k, "records") {
            let previous = list(x, "previous").iter().map(Previous::read).collect::<Res<Vec<_>>>()?;
            d.records.push(Record {
                id: text_of(x, "id"),
                name: text_of(x, "name"),
                kind: text_of(x, "kind"),
                group: text_of(x, "group"),
                sid: text_of(x, "sid"),
                when: text_of(x, "time"),
                pfn: text_of(x, "pfn"),
                previous,
            });
        }
        Ok(d)
    }

    pub fn order(&self, id: &str, sid: &str) -> Option<usize> {
        self.records.iter().position(|k| k.id == id && k.sid == sid)
    }

    pub fn write(&self) -> Res<()> {
        let l: Vec<Value> = self
            .records
            .iter()
            .map(|k| {
                json!({ "id": k.id, "name": k.name, "kind": k.kind, "group": k.group, "sid": k.sid, "time": k.when, "pfn": k.pfn,
                    "previous": k.previous.iter().map(Previous::json).collect::<Vec<_>>() })
            })
            .collect();
        let m = serde_json::to_string_pretty(&json!({ "version": 1, "metrics": self.metrics, "records": l }))
            .map_err(|e| e.to_string())?;
        let file = folder_path().join("journal.json");
        let temporary = file.with_extension("json.new");
        let write = || {
            let mut f = std::fs::File::create(&temporary)?;
            f.write_all(m.as_bytes())?;
            f.sync_all()?;
            drop(f);
            if file.exists() {
                std::fs::copy(&file, file.with_extension("json.bak"))?;
            }
            std::fs::rename(&temporary, &file)
        };
        write().map_err(|e: std::io::Error| cf!("Couldn't write the undo record: {0}", io_error(e)))
    }
}

struct Rights(PSECURITY_DESCRIPTOR);
impl Rights {
    fn admins_only() -> Res<Rights> {
        let mut g = PSECURITY_DESCRIPTOR::default();
        let text = w!("O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1200a9;;;BU)(A;OICI;0x1200a9;;;OW)");
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(text, SDDL_REVISION_1, &mut g, None) }
            .map_err(|e| e.message())?;
        Ok(Rights(g))
    }

    fn create(&self, k: &Path) -> Res<()> {
        let o = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        };
        unsafe { CreateDirectoryW(&HSTRING::from(k), Some(&o)) }
            .map_err(|e| format!("{}: {}", k.display(), e.message()))
    }

    fn set(&self, k: &Path) -> Res<()> {
        let (mut has, mut list, mut usual) = (false.into(), std::ptr::null_mut(), false.into());
        unsafe {
            GetSecurityDescriptorDacl(self.0, &mut has, &mut list, &mut usual).map_err(|e| e.message())?;
            let e = SetNamedSecurityInfoW(
                &HSTRING::from(k),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(list),
                None,
            );
            if e.is_err() { Err(error(e.0)) } else { Ok(()) }
        }
    }
}
impl Drop for Rights {
    fn drop(&mut self) {
        let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

pub fn prepare_folder() -> Res<()> {
    let k = folder_path();
    let rights = Rights::admins_only()?;
    match std::fs::symlink_metadata(&k) {
        Ok(m) => {
            ensure_safe(&k, m.file_attributes())?;
            rights.set(&k)?;
        }
        Err(_) => rights.create(&k)?,
    }
    std::fs::create_dir_all(k.join("jobs")).map_err(io_error)
}

fn ensure_safe(k: &Path, attrs: u32) -> Res<()> {
    if attrs & 0x400 != 0 {
        return Err(cf!("{0} is a link, not safe.", k.display()));
    }
    unsafe {
        let (mut owner, mut g) = (PSID::default(), PSECURITY_DESCRIPTOR::default());
        let e = GetNamedSecurityInfoW(
            &HSTRING::from(k),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            &mut g,
        );
        if e.is_err() {
            return Err(error(e.0));
        }
        let s = sid_string(owner);
        let _ = LocalFree(Some(HLOCAL(g.0)));
        if s != "S-1-5-32-544" && s != "S-1-5-18" {
            return Err(cf!(
                "The folder {0} wasn't created by an administrator. Check inside and delete it.",
                k.display()
            ));
        }
    }
    Ok(())
}
