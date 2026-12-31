use crate::common::*;
use crate::engine::{Engine, Kind, Op, Previous, list, text_of};
use crate::journal::{self, Journal, Record};
use crate::programs::{self, Env};
use crate::reg::{Key, RegValue};
use crate::{admin, c, cf, cleanup, command, features, guard, impact, lang, leftovers, measure, repair};
use serde_json::Value;
use std::collections::HashSet;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;

pub const WATCH_TASK: &str = "\\RustDebloat Watch";

pub struct Executor<'a> {
    sid: String,
    engine: Engine,
    pub journal: Journal,
    notify: Notify<'a>,
}

fn shorten(s: &str) -> String {
    s.replace(['\r', '\n'], " ").chars().take(300).collect()
}

fn valid_package_name(s: &str) -> bool {
    (3..=100).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

impl<'a> Executor<'a> {
    pub fn new(sid: &str, hive: Option<String>, journal: Journal, notify: Notify<'a>) -> Self {
        Executor { sid: sid.into(), engine: Engine::new(hive), journal, notify }
    }

    pub fn apply_setting(&mut self, id: &str, name: &str, kind: &str, group: &str, raws: &[String]) {
        (self.notify)('B', id, name);
        match self.make_setting(id, name, kind, group, raws) {
            Ok(()) => (self.notify)('T', id, ""),
            Err(e) => (self.notify)('H', id, &e),
        }
        self.tell_restart(id);
    }
    fn tell_restart(&mut self, id: &str) {
        if features::take_restart() {
            (self.notify)('R', id, "");
        }
    }

    fn make_setting(&mut self, id: &str, name: &str, kind: &str, group: &str, raws: &[String]) -> Res<()> {
        let ops = raws.iter().map(|h| Op::parse(h)).collect::<Res<Vec<_>>>()?;
        let old = self.journal.order(id, &self.sid);
        let mut previous = vec![];
        let mut formerly: HashSet<String> = HashSet::new();
        let known: Vec<Previous> = old.map(|e| self.journal.records[e].previous.clone()).unwrap_or_default();
        let same_place = |o: &Previous, i: &Op| Op::parse(&o.raw).is_ok_and(|p| p.target() == i.target());
        for i in &ops {
            let recorded =
                known.iter().find(|o| o.raw == i.raw).or_else(|| known.iter().find(|o| same_place(o, i))).cloned();
            if recorded.is_some() {
                formerly.insert(i.raw.clone());
            }
            previous.push(match recorded {
                Some(o) => Previous { raw: i.raw.clone(), ..o },
                None => self.engine.save(i)?,
            });
        }
        for o in known.iter().rev().filter(|o| !ops.iter().any(|i| same_place(o, i))) {
            self.engine.undo(o)?;
        }

        if !group.is_empty() {
            let targets: HashSet<String> = ops.iter().map(Op::target).collect();
            let same_values = |k: &Record| {
                k.group.is_empty()
                    && k.kind == kind
                    && k.previous.iter().all(|o| Op::parse(&o.raw).is_ok_and(|i| targets.contains(&i.target())))
            };
            while let Some(d) = self
                .journal
                .records
                .iter()
                .position(|k| k.sid == self.sid && k.id != id && (k.group == group || same_values(k)))
            {
                for o in self.journal.records[d].previous.clone().into_iter().rev() {
                    let target = Op::parse(&o.raw)?.target();
                    match ops.iter().position(|i| i.target() == target) {
                        Some(n) => {
                            formerly.insert(ops[n].raw.clone());
                            previous[n] = Previous { raw: ops[n].raw.clone(), ..o };
                        }
                        None => self.engine.undo(&o)?,
                    }
                }
                self.journal.records.remove(d);
            }
        }

        let k = Record {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
            group: group.into(),
            sid: self.sid.clone(),
            when: timestamp(),
            pfn: String::new(),
            previous,
        };
        let n = match self.journal.order(id, &self.sid) {
            Some(n) => {
                self.journal.records[n] = k;
                n
            }
            None => {
                self.journal.records.push(k);
                self.journal.records.len() - 1
            }
        };
        self.journal.write()?;

        let mut errors = vec![];
        for i in &ops {
            let r = self.engine.apply(i).and_then(|_| match self.engine.accept(i)? {
                Some(false) => Err(c!("Windows didn't accept the change").to_string()),
                _ => Ok(()),
            });
            if let Err(e) = r {
                errors.push(format!("{}: {e}", if i.name.is_empty() { &i.path } else { &i.name }));
                if !formerly.contains(&i.raw) {
                    self.journal.records[n].previous.retain(|o| o.raw != i.raw);
                }
            }
        }
        if errors.is_empty() {
            let is_back = |(i, o): (&Op, &Previous)| {
                matches!(i.kind, Kind::Nvidia | Kind::Display)
                    && self.engine.save(i).is_ok_and(|now| now.value == o.value)
            };
            if ops.iter().zip(&self.journal.records[n].previous).all(is_back) {
                self.journal.records.remove(n);
                self.journal.write()?;
            }
            return Ok(());
        }
        if self.journal.records[n].previous.is_empty() {
            self.journal.records.remove(n);
        }
        self.journal.write()?;
        Err(errors.join("; "))
    }

    pub fn to_default(&mut self, id: &str, name: &str, values: &[Previous]) {
        (self.notify)('B', id, name);
        match self.write_default(id, name, values) {
            Ok(()) => (self.notify)('T', id, ""),
            Err(e) => (self.notify)('H', id, &e),
        }
    }

    fn write_default(&mut self, id: &str, name: &str, values: &[Previous]) -> Res<()> {
        let now = |o: &Previous| self.engine.save(&Op::parse(&o.raw)?);
        let previous = values.iter().map(now).collect::<Res<Vec<_>>>()?;
        let own = format!("{}{id}", journal::BACK);
        self.journal.records.retain(|k| k.id != own || k.sid != self.sid);
        self.journal.records.push(Record {
            id: own,
            name: name.into(),
            kind: "back".into(),
            sid: self.sid.clone(),
            when: timestamp(),
            previous,
            ..Default::default()
        });
        self.journal.write()?;
        let errors: Vec<String> = values.iter().rev().filter_map(|o| self.engine.undo(o).err()).collect();
        if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
    }

    pub fn back(&mut self, id: &str) {
        let Some(n) = self.journal.order(id, &self.sid) else {
            return (self.notify)('H', id, c!("No undo record for this"));
        };
        let k = self.journal.records[n].clone();
        (self.notify)('B', id, &k.name);
        let mut errors: Vec<String> = k.previous.iter().rev().filter_map(|o| self.engine.undo(o).err()).collect();
        if errors.is_empty() {
            self.journal.records.remove(n);
            errors.extend(self.journal.write().err());
        }
        if errors.is_empty() {
            (self.notify)('T', id, "")
        } else {
            (self.notify)('H', id, &errors.join("; "))
        }
        self.tell_restart(id);
    }

    pub fn remove_apps(&mut self, l: &[Value], only_me: bool) {
        let mut clean: Vec<&Value> = vec![];
        for u in l {
            let p = text_of(u, "package");
            if !valid_package_name(&p) {
                (self.notify)('H', &p, c!("Invalid package name"));
            } else if !clean.iter().any(|t| text_of(t, "package") == p) {
                clean.push(u);
            }
        }
        if clean.is_empty() {
            return;
        }
        let names: Vec<String> = clean.iter().map(|u| text_of(u, "package")).collect();
        let script = removal_script(&names, &self.sid, only_me);
        let mut unfinished = names.clone();
        let arg = format!("-NoProfile -NonInteractive -ExecutionPolicy Bypass -Command \"{script}\"");
        let r = command::run(
            "powershell.exe",
            &arg,
            900,
            Some(&mut |s: &str| {
                let Some(s) = s.strip_prefix('~') else { return };
                let p: Vec<&str> = s.splitn(3, '|').collect();
                let Some(u) = p.get(1).and_then(|a| clean.iter().find(|u| text_of(u, "package") == *a)) else { return };
                let (id, name) = (p[1], text_of(u, "name"));
                if p[0] == "B" {
                    return (self.notify)('B', id, &cf!("Removing {0}", name));
                }
                unfinished.retain(|b| b != id);
                if p[0] == "H" {
                    return (self.notify)(
                        'H',
                        id,
                        p.get(2).copied().filter(|h| *h != "-").unwrap_or(c!("Windows didn't remove it")),
                    );
                }
                if let Some(n) = self.journal.order(id, &self.sid) {
                    self.journal.records.remove(n);
                }
                let (pfn, sid) = (text_of(u, "pfn"), self.sid.clone());
                self.journal.records.push(Record {
                    id: id.into(),
                    name,
                    kind: "app".into(),
                    sid,
                    pfn,
                    when: timestamp(),
                    ..Default::default()
                });
                match self.journal.write() {
                    Ok(()) => (self.notify)('T', id, ""),
                    Err(e) => (self.notify)('T', id, &e),
                }
            }),
        );
        let reason = match r {
            Ok((k, c)) => cf!("PowerShell stopped early ({0}): {1}", k, shorten(&c)),
            Err(e) => e,
        };
        for b in unfinished {
            (self.notify)('H', &b, &reason);
        }
    }

    pub fn watch(&mut self, on: bool, exe: &str) {
        (self.notify)('B', "watch", if on { c!("Turning the watch on") } else { c!("Turning the watch off") });
        let r = if on {
            self.set_watch(exe)
        } else {
            command::required("schtasks.exe", &format!("/Delete /F /TN \"{WATCH_TASK}\""))
        };
        match r {
            Ok(()) => (self.notify)('T', "watch", ""),
            Err(e) => (self.notify)('H', "watch", &e),
        }
    }

    fn set_watch(&self, exe: &str) -> Res<()> {
        let f = journal::folder_path().join("watch.xml");
        let mut b = vec![0xFF, 0xFE];
        b.extend(watch_xml(&self.sid, exe).encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(&f, b).map_err(io_error)?;
        let r = command::required("schtasks.exe", &format!("/Create /F /TN \"{WATCH_TASK}\" /XML \"{}\"", f.display()));
        let _ = std::fs::remove_file(&f);
        r
    }
}

pub fn removal_script(packages: &[String], sid: &str, only_me: bool) -> String {
    let l: Vec<String> = packages.iter().map(|p| format!("'{p}'")).collect();
    let mine = format!(
        "Get-AppxPackage -User '{sid}' -Name $n|ForEach-Object{{Remove-AppxPackage -User '{sid}' -Package $_.PackageFullName}};"
    );
    let (before, remove) = if only_me {
        ("", mine.as_str())
    } else {
        (
            "$prov=@(Get-AppxProvisionedPackage -Online);",
            "$prov|Where-Object{$_.DisplayName -eq $n}|ForEach-Object{Remove-AppxProvisionedPackage -Online -PackageName $_.PackageName|Out-Null};\
            Get-AppxPackage -AllUsers -Name $n|ForEach-Object{Remove-AppxPackage -AllUsers -Package $_.PackageFullName};",
        )
    };
    [
        "$ErrorActionPreference='Stop';$ProgressPreference='SilentlyContinue';[Console]::OutputEncoding=[Text.Encoding]::UTF8;",
        before,
        &format!("foreach($n in @({})){{'~B|'+$n;try{{", l.join(",")),
        remove,
        &format!("if(Get-AppxPackage -User '{sid}' -Name $n){{'~H|'+$n+'|-'}}else{{'~T|'+$n}}"),
        "}catch{'~H|'+$n+'|'+($_.Exception.Message -replace '\\s+',' ')}}",
    ]
    .concat()
}

pub fn watch_xml(sid: &str, exe: &str) -> String {
    let exe = exe
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;");
    let event = "&lt;QueryList&gt;&lt;Query Id=\"0\" Path=\"System\"&gt;&lt;Select Path=\"System\"&gt;*[System[Provider[@Name='Microsoft-Windows-WindowsUpdateClient'] and EventID=19]]&lt;/Select&gt;&lt;/Query&gt;&lt;/QueryList&gt;";
    [
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?><Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">",
        "<RegistrationInfo><Description>Checks whether a Windows update turned RustDebloat settings back on.</Description></RegistrationInfo>",
        &format!("<Triggers><LogonTrigger><Delay>PT3M</Delay><UserId>{sid}</UserId></LogonTrigger><EventTrigger><Delay>PT2M</Delay><Subscription>{event}</Subscription></EventTrigger></Triggers>"),
        &format!("<Principals><Principal id=\"A\"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>"),
        "<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit></Settings>",
        &format!("<Actions Context=\"A\"><Exec><Command>{exe}</Command><Arguments>--watch</Arguments></Exec></Actions></Task>"),
    ]
    .concat()
}

fn make_restore_point() -> Res<()> {
    let name = "SystemRestorePointCreationFrequency";
    let k = Key::hklm().make("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\SystemRestore")?;
    let old = k.value(name)?;
    k.write(name, &RegValue::dword(0))?;
    let script = "$ProgressPreference='SilentlyContinue';[Console]::OutputEncoding=[Text.Encoding]::UTF8;try{Checkpoint-Computer -Description 'RustDebloat' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop}catch{$_.Exception.Message;exit 1}";
    let r = command::run("powershell.exe", &format!("-NoProfile -NonInteractive -Command \"{script}\""), 300, None);
    match old {
        Some(d) => k.write(name, &d)?,
        None => k.delete_value(name)?,
    }
    let (code, c) = r?;
    if code == 0 { Ok(()) } else { Err(shorten(&c)) }
}

fn valid_sid(s: &str) -> bool {
    let Some(r) = s.strip_prefix("S-1-5-21-").or_else(|| s.strip_prefix("S-1-12-1-")) else { return false };
    !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}
fn valid_job_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn helper(a: &[String]) -> i32 {
    let (sid, num) = (&a[3], &a[4]);
    if !valid_sid(sid) || !valid_job_id(num) {
        return 2;
    }
    let Ok(raw) = std::fs::read(&a[1]) else { return 4 };
    if !sha256(&raw).is_ok_and(|o| equal(&o, &a[2])) {
        return 3;
    }
    let Ok(plan) = serde_json::from_slice::<Value>(&raw) else { return 4 };
    com();

    #[cfg(feature = "selftest")]
    let selftest = std::env::var_os("RUSTDEBLOAT_TEST_JOURNAL").is_some();
    #[cfg(not(feature = "selftest"))]
    let selftest = false;
    if !selftest && journal::prepare_folder().is_err() {
        return 5;
    }
    let ops = journal::folder_path().join("jobs");
    let one_month = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86400);
    for f in std::fs::read_dir(&ops).into_iter().flatten().flatten() {
        if f.metadata().and_then(|m| m.modified()).is_ok_and(|z| z < one_month) {
            let _ = std::fs::remove_file(f.path());
        }
    }

    let Ok(mut g) =
        std::fs::OpenOptions::new().write(true).create_new(true).share_mode(1).open(ops.join(format!("{num}.txt")))
    else {
        return 5;
    };
    let mut notify = |t: char, id: &str, m: &str| {
        let _ = g.write_all(format!("{t}\t{id}\t{}\r\n", m.replace(['\t', '\r', '\n'], " ")).as_bytes());
    };
    if let Err(e) = execute(&plan, sid, admin::skip_file(a[1].as_ref()), &mut notify) {
        notify('X', "", &e);
    }
    notify('S', "", "");
    0
}

fn execute(plan: &Value, sid: &str, skip_wait: PathBuf, notify: Notify) -> Res<()> {
    lang::select(lang::locate(&text_of(plan, "lang")).unwrap_or(0));
    let texts = |v: &Value, name: &str| -> Vec<String> {
        list(v, name).iter().filter_map(|x| x.as_str().map(String::from)).collect()
    };
    guard::keep(&texts(plan, "keep"));
    if plan["restore_point"].as_bool() == Some(true) {
        notify('B', "restore_point", c!("Making a restore point"));
        make_restore_point()
            .map_err(|e| cf!("Couldn't make a restore point, nothing was changed. Windows says: {0}", e))?;
        notify('T', "restore_point", "");
    }
    let mut journal = Journal::read()?;
    if journal.metrics.is_none() && plan["metrics"].is_object() {
        journal.metrics = Some(plan["metrics"].clone());
    }
    let boots = plan["boots"].as_bool() == Some(true);
    if boots {
        notify('B', "boots", c!("Reading how long Windows takes to start"));
    }
    if plan["metrics"].is_object() && measure::note_boots(&mut journal.metrics) {
        journal.write()?;
    }
    if boots {
        notify('T', "boots", "");
    }
    let undo = texts(plan, "undo");
    let recorded = journal.records.iter().filter(|k| undo.contains(&k.id)).flat_map(|k| &k.previous);
    let asks_features = recorded.map(|o| &o.raw).any(|m| m.starts_with("feature|"))
        || list(plan, "settings").iter().flat_map(|x| texts(x, "ops")).any(|m| m.starts_with("feature|"));
    if asks_features {
        features::load()?;
    }
    let mut y = Executor::new(sid, Some(sid.into()), journal, notify);
    for id in undo {
        y.back(&id);
    }
    for x in list(plan, "settings") {
        y.apply_setting(
            &text_of(x, "id"),
            &text_of(x, "name"),
            &text_of(x, "kind"),
            &text_of(x, "group"),
            &texts(x, "ops"),
        );
    }
    for x in list(plan, "defaults") {
        let values = list(x, "values").iter().map(Previous::read).collect::<Res<Vec<_>>>()?;
        y.to_default(&text_of(x, "id"), &text_of(x, "name"), &values);
    }
    y.remove_apps(list(plan, "apps"), plan["only_me"].as_bool() == Some(true));
    let (programs, leftover_list) = (texts(plan, "programs"), list(plan, "leftover_jobs"));
    if !programs.is_empty() || !leftover_list.is_empty() {
        let mut o = Env::real(Some(sid));
        o.skip_wait = Box::new(move |id| std::fs::read_to_string(&skip_wait).is_ok_and(|s| s == id));
        for p in programs {
            programs::uninstall_and_notify(&p, &o, y.notify);
        }
        for a in leftover_list {
            leftovers::delete_chosen(a, &o, y.notify);
        }
    }
    for t in texts(plan, "cleanup") {
        cleanup::perform(&t, y.notify);
    }
    if !list(plan, "impact").is_empty() {
        let alone = plan.as_object().is_some_and(|p| p.len() == 2);
        let read = impact::update(sid, list(plan, "impact"));
        if alone {
            match read {
                Ok(()) => (y.notify)('T', "impact", ""),
                Err(e) => (y.notify)('H', "impact", &e),
            }
        }
    }
    for id in texts(plan, "repairs") {
        repair::perform(&id, y.notify);
    }
    let target = text_of(plan, "restart");
    if !target.is_empty() {
        match repair::restart(&target) {
            Ok(()) => (y.notify)('T', "restart", ""),
            Err(e) => (y.notify)('H', "restart", &e),
        }
    }
    let n = text_of(plan, "watch");
    if !n.is_empty() {
        y.watch(n == "on", &text_of(plan, "exe"));
    }
    Ok(())
}
