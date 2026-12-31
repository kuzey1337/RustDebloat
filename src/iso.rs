use crate::common::*;
use crate::{c, cf};
use std::io::Write;
#[cfg(feature = "selftest")]
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, HANDLE, VARIANT_FALSE};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumeInformationW};
use windows::Win32::Storage::Imapi::*;
use windows::Win32::Storage::Vhd::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_VARIANT};
use windows::Win32::UI::Shell::{SHCreateMemStream, SHCreateStreamOnFileEx};
use windows::core::{BSTR, HSTRING, Interface, PWSTR};

const SECTOR: u64 = 2048;
const FOLDER: &str = "RustDebloat";
pub const LONGEST: usize = 20;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum After {
    ThisPc,
    Suggested,
    Nothing,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Wishes {
    pub account: String,
    pub old_hardware: bool,
    pub quiet: bool,
    pub after: After,
    pub setup: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub label: String,
    pub size: u64,
    pub arm: bool,
}

struct Disc {
    h: HANDLE,
    root: PathBuf,
}
impl Drop for Disc {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.h);
        }
    }
}

impl Disc {
    fn attach(path: &Path) -> Res<Disc> {
        let kind = VIRTUAL_STORAGE_TYPE {
            DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_ISO,
            VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT,
        };
        let mut h = HANDLE::default();
        let done = |e: windows::Win32::Foundation::WIN32_ERROR| if e.0 == 0 { Ok(()) } else { Err(error(e.0)) };
        unsafe {
            done(OpenVirtualDisk(
                &kind,
                &HSTRING::from(path),
                VIRTUAL_DISK_ACCESS_READ,
                OPEN_VIRTUAL_DISK_FLAG_NONE,
                None,
                &mut h,
            ))?;
            let mut disc = Disc { h, root: PathBuf::new() };
            let flags = ATTACH_VIRTUAL_DISK_FLAG_READ_ONLY | ATTACH_VIRTUAL_DISK_FLAG_NO_DRIVE_LETTER;
            done(AttachVirtualDisk(h, None, flags, 0, None, None))?;
            let mut b = [0u16; 260];
            let mut n = size_of_val(&b) as u32;
            done(GetVirtualDiskPhysicalPath(h, &mut n, PWSTR(b.as_mut_ptr())))?;
            disc.root = PathBuf::from(format!("{}\\", narrow(&b)));
            for _ in 0..50 {
                if std::fs::read_dir(&disc.root).is_ok() {
                    return Ok(disc);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        Err(c!("Windows couldn't open this ISO file.").into())
    }

    fn has(&self, file: &str) -> bool {
        self.root.join(file).is_file()
    }

    fn label(&self) -> String {
        let mut b = [0u16; 64];
        let root = HSTRING::from(self.root.as_path());
        let read = unsafe { GetVolumeInformationW(&root, Some(&mut b), None, None, None, None) };
        read.map(|_| narrow(&b)).unwrap_or_default()
    }
}

const BIOS_BOOT: &str = "boot\\etfsboot.com";
const UEFI_BOOT: &str = "efi\\microsoft\\boot\\efisys.bin";

pub fn inspect(path: &Path) -> Res<Source> {
    let size = std::fs::metadata(path).map_err(io_error)?.len();
    let disc = Disc::attach(path)?;
    let image = ["install.wim", "install.esd", "install.swm"].iter().any(|f| disc.has(&format!("sources\\{f}")));
    if !image || !disc.has("sources\\boot.wim") || !disc.has(UEFI_BOOT) {
        return Err(c!("This isn't a Windows 10 or 11 install ISO.").into());
    }
    let arm = disc.has("efi\\boot\\bootaa64.efi") && !disc.has("efi\\boot\\bootx64.efi");
    Ok(Source { path: path.into(), label: disc.label(), size, arm })
}

pub fn clean_account(s: &str) -> String {
    let bad = "\"/\\[]:;|=,+*?<>@%&'";
    let s: String = s.chars().filter(|h| !h.is_control() && !bad.contains(*h)).take(LONGEST).collect();
    let s = s.trim().trim_end_matches('.').trim().to_string();
    let taken = ["administrator", "guest", "system", "defaultaccount", "wdagutilityaccount", "none", "network service"];
    if taken.contains(&s.to_lowercase().as_str()) { String::new() } else { s }
}

fn commands(name: &str, l: &[String]) -> String {
    let (list, path) = if name == "FirstLogonCommands" {
        ("SynchronousCommand", "CommandLine")
    } else {
        ("RunSynchronousCommand", "Path")
    };
    let one = |(n, c): (usize, &String)| {
        let c = c.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        format!("<{list} wcm:action=\"add\"><Order>{}</Order><{path}>{c}</{path}></{list}>", n + 1)
    };
    format!("<{name}>{}</{name}>", l.iter().enumerate().map(one).collect::<String>())
}

pub fn answer(w: &Wishes, arm: bool) -> String {
    let arch = if arm { "arm64" } else { "amd64" };
    let part = |name: &str, body: String| {
        format!(
            "<component name=\"{name}\" processorArchitecture=\"{arch}\" language=\"neutral\" publicKeyToken=\"31bf3856ad364e35\" versionScope=\"nonSxS\">{body}</component>"
        )
    };
    let pass = |name: &str, body: String| {
        if body.is_empty() { String::new() } else { format!("<settings pass=\"{name}\">{body}</settings>") }
    };
    let add = |key: &str, name: &str| format!("reg add \"{key}\" /v {name} /t REG_DWORD /d 1 /f");

    let mut first = String::new();
    if w.old_hardware {
        let l: Vec<String> = ["BypassTPMCheck", "BypassSecureBootCheck", "BypassRAMCheck"]
            .iter()
            .map(|name| add("HKLM\\SYSTEM\\Setup\\LabConfig", name))
            .collect();
        let key = "<UserData><ProductKey><Key></Key></ProductKey></UserData>";
        first = part("Microsoft-Windows-Setup", format!("{key}{}", commands("RunSynchronous", &l)));
    }

    let mut middle = String::new();
    if !w.account.is_empty() {
        let l = [add("HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\OOBE", "BypassNRO")];
        middle = part("Microsoft-Windows-Deployment", commands("RunSynchronous", &l));
    }

    let mut last = String::new();
    if w.quiet {
        last += "<OOBE><ProtectYourPC>3</ProtectYourPC></OOBE>";
    }
    if !w.account.is_empty() {
        last += &format!(
            "<UserAccounts><LocalAccounts><LocalAccount wcm:action=\"add\"><Name>{0}</Name><DisplayName>{0}</DisplayName><Group>Administrators</Group><Password><Value></Value><PlainText>true</PlainText></Password></LocalAccount></LocalAccounts></UserAccounts>",
            w.account
        );
    }
    if w.after != After::Nothing {
        let home = format!("%SystemDrive%\\{FOLDER}");
        let what = if w.after == After::ThisPc { format!("\"{home}\\setup.rustdebloat\"") } else { "suggested".into() };
        let l = [
            format!(
                "cmd /c if exist \"{home}\\RustDebloat.exe\" \"{home}\\RustDebloat.exe\" --apply {what} --quiet --no-restart --log \"{home}\\log.txt\""
            ),
            format!(
                "icacls \"{home}\" /inheritance:r /grant:r *S-1-5-32-544:(OI)(CI)F *S-1-5-18:(OI)(CI)F *S-1-5-32-545:(OI)(CI)RX"
            ),
        ];
        last += &commands("FirstLogonCommands", &l);
    }
    let last = if last.is_empty() { last } else { part("Microsoft-Windows-Shell-Setup", last) };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<unattend xmlns=\"urn:schemas-microsoft-com:unattend\" xmlns:wcm=\"http://schemas.microsoft.com/WMIConfig/2002/State\">{}{}{}</unattend>\r\n",
        pass("windowsPE", first),
        pass("specialize", middle),
        pass("oobeSystem", last)
    )
}

fn said(e: windows::core::Error) -> String {
    let text = e.message();
    if text.is_empty() { format!("0x{:08X}", e.code().0) } else { text }
}

fn stream(path: &Path) -> Res<IStream> {
    let read = STGM_READ | STGM_SHARE_DENY_WRITE;
    unsafe { SHCreateStreamOnFileEx(&HSTRING::from(path), read.0, 0, false, None) }
        .map_err(|e| format!("{}: {}", path.display(), said(e)))
}

struct Tree {
    root: IFsiDirectoryItem,
    skip: Vec<String>,
}

impl Tree {
    fn folder(&self, name: &str) -> Res<()> {
        let mut whole = String::new();
        for part in name.split('\\') {
            whole = if whole.is_empty() { part.into() } else { format!("{whole}\\{part}") };
            if unsafe { self.root.get_Item(&BSTR::from(&whole)) }.is_err() {
                unsafe { self.root.AddDirectory(&BSTR::from(&whole)) }.map_err(|e| format!("{whole}: {}", said(e)))?;
            }
        }
        Ok(())
    }

    fn file(&self, name: &str, from: &Path) -> Res<()> {
        unsafe { self.root.AddFile(&BSTR::from(name), &stream(from)?) }.map_err(|e| format!("{name}: {}", said(e)))
    }

    fn copy(&self, from: &Path, name: &str) -> Res<()> {
        for f in std::fs::read_dir(from).map_err(io_error)? {
            let f = f.map_err(io_error)?;
            let own = f.file_name().to_string_lossy().into_owned();
            let whole = if name.is_empty() { own } else { format!("{name}\\{own}") };
            if self.skip.iter().any(|s| equal(s, &whole)) {
                continue;
            }
            if f.file_type().map_err(io_error)?.is_dir() {
                unsafe { self.root.AddDirectory(&BSTR::from(&whole)) }.map_err(|e| format!("{whole}: {}", said(e)))?;
                self.copy(&f.path(), &whole)?;
            } else {
                self.file(&whole, &f.path())?;
            }
        }
        Ok(())
    }
}

fn boot_option(image: &Path, platform: PlatformId) -> Res<IBootOptions> {
    unsafe {
        let b: IBootOptions = CoCreateInstance(&BootOptions, None, CLSCTX_INPROC_SERVER).map_err(said)?;
        let mut bytes = std::fs::read(image).map_err(io_error)?;
        bytes.resize(bytes.len().next_multiple_of(SECTOR as usize), 0);
        let from = SHCreateMemStream(Some(&bytes)).ok_or_else(|| c!("Something went wrong").to_string())?;
        b.AssignBootImage(&from).map_err(said)?;
        b.SetPlatformId(platform).map_err(said)?;
        b.SetEmulation(EmulationNone).map_err(said)?;
        b.SetManufacturer(&BSTR::from("Microsoft")).map_err(said)?;
        Ok(b)
    }
}

fn set_boot(image: &IFileSystemImage, l: &[IBootOptions]) -> Res<()> {
    unsafe {
        let image: IFileSystemImage2 = image.cast().map_err(said)?;
        let array = SafeArrayCreateVector(VT_VARIANT, 0, l.len() as u32);
        if array.is_null() {
            return Err(c!("Something went wrong").into());
        }
        let mut done = Ok(());
        for (n, b) in l.iter().enumerate() {
            let own: IDispatch = b.cast().map_err(said)?;
            let v = VARIANT::from(own);
            done = done.and_then(|_| SafeArrayPutElement(array, &(n as i32), &v as *const _ as *const _));
        }
        let done = done.and_then(|_| image.SetBootImageOptionsArray(array));
        let _ = SafeArrayDestroy(array);
        done.map_err(said)
    }
}

fn scratch() -> Res<PathBuf> {
    let k = std::env::temp_dir().join(format!("rustdebloat-iso-{}", new_number()?));
    std::fs::create_dir_all(&k).map_err(io_error)?;
    Ok(k)
}

struct Unfinished<'a>(&'a Path, bool);
impl Drop for Unfinished<'_> {
    fn drop(&mut self) {
        if !self.1 {
            let _ = std::fs::remove_file(self.0);
        }
    }
}

pub type Progress<'a> = &'a mut dyn FnMut(u64, u64);

pub fn build(source: &Source, target: &Path, w: &Wishes, progress: Progress, halt: &dyn Fn() -> bool) -> Res<()> {
    if equal(&source.path.to_string_lossy(), &target.to_string_lossy()) {
        return Err(c!("Save it under another name, the original stays as it is.").into());
    }
    let mut free = u64::MAX;
    let home = target.parent().unwrap_or(target);
    unsafe {
        let _ = GetDiskFreeSpaceExW(&HSTRING::from(home), Some(&mut free), None, None);
    }
    if free < source.size + (64 << 20) {
        return Err(cf!("It needs {0} of free space there.", crate::cleanup::format_size(source.size)));
    }
    let k = scratch()?;
    let done = build_in(&k, source, target, w, progress, halt);
    let _ = std::fs::remove_dir_all(&k);
    done
}

fn build_in(
    k: &Path,
    source: &Source,
    target: &Path,
    w: &Wishes,
    progress: Progress,
    halt: &dyn Fn() -> bool,
) -> Res<()> {
    let xml = k.join("autounattend.xml");
    std::fs::write(&xml, answer(w, source.arm)).map_err(io_error)?;
    let setup = k.join("setup.rustdebloat");
    std::fs::write(&setup, &w.setup).map_err(io_error)?;
    let disc = Disc::attach(&source.path)?;
    let folder = format!("sources\\$OEM$\\$1\\{FOLDER}");
    unsafe {
        let image: IFileSystemImage =
            CoCreateInstance(&MsftFileSystemImage, None, CLSCTX_INPROC_SERVER).map_err(said)?;
        image.SetFreeMediaBlocks(i32::MAX).map_err(said)?;
        image.SetFileSystemsToCreate(FsiFileSystemUDF).map_err(said)?;
        image.SetStrictFileSystemCompliance(VARIANT_FALSE).map_err(said)?;
        image.SetStageFiles(VARIANT_FALSE).map_err(said)?;
        let name = if source.label.is_empty() { "WINDOWS" } else { &source.label };
        image.SetVolumeName(&BSTR::from(name)).map_err(said)?;
        let tree = Tree { root: image.Root().map_err(said)?, skip: vec!["autounattend.xml".into()] };
        tree.copy(&disc.root, "")?;
        tree.file("autounattend.xml", &xml)?;
        if w.after != After::Nothing {
            tree.folder(&folder)?;
            tree.file(&format!("{folder}\\RustDebloat.exe"), Path::new(&exe_path()))?;
            if w.after == After::ThisPc {
                tree.file(&format!("{folder}\\setup.rustdebloat"), &setup)?;
            }
        }
        let mut boots = vec![];
        if disc.has(BIOS_BOOT) && !source.arm {
            boots.push(boot_option(&disc.root.join(BIOS_BOOT), PlatformX86)?);
        }
        boots.push(boot_option(&disc.root.join(UEFI_BOOT), PlatformEFI)?);
        set_boot(&image, &boots)?;

        let result = image.CreateResultImage().map_err(said)?;
        let whole = result.TotalBlocks().map_err(said)? as u64 * result.BlockSize().map_err(said)? as u64;
        let from = result.ImageStream().map_err(said)?;
        let mut unfinished = Unfinished(target, false);
        let mut to = std::fs::File::create(target).map_err(io_error)?;
        let (mut b, mut written) = (vec![0u8; 4 << 20], 0u64);
        while written < whole {
            if halt() {
                return Err(c!("Cancelled").into());
            }
            let mut n = 0;
            from.Read(b.as_mut_ptr() as *mut _, b.len() as u32, Some(&mut n)).ok().map_err(said)?;
            if n == 0 {
                break;
            }
            to.write_all(&b[..n as usize]).map_err(io_error)?;
            written += n as u64;
            progress(written, whole);
        }
        to.sync_all().map_err(io_error)?;
        if written != whole {
            return Err(c!("The new ISO file isn't complete.").into());
        }
        unfinished.1 = true;
    }
    Ok(())
}

#[cfg(feature = "selftest")]
fn boot_entries(path: &Path) -> Vec<(u8, u32)> {
    let Ok(mut f) = std::fs::File::open(path) else { return vec![] };
    let mut sector = |n: u64| {
        let mut b = vec![0u8; SECTOR as usize];
        f.seek(SeekFrom::Start(n * SECTOR)).and_then(|_| f.read_exact(&mut b)).ok().map(|_| b)
    };
    let four = |b: &[u8], n: usize| u32::from_le_bytes([b[n], b[n + 1], b[n + 2], b[n + 3]]);
    let Some(record) = sector(17).filter(|b| b[..6] == *b"\0CD001" && b[7..30] == *b"EL TORITO SPECIFICATION") else {
        return vec![];
    };
    let Some(b) = sector(four(&record, 0x47) as u64) else { return vec![] };
    let mut l = vec![(b[1], four(&b, 32 + 8))];
    let mut n = 64;
    while n + 64 <= b.len() && matches!(b[n], 0x90 | 0x91) {
        l.push((b[n + 1], four(&b, n + 32 + 8)));
        n += 64;
    }
    l
}

#[cfg(feature = "selftest")]
pub fn check(r: &mut crate::selftest::Report, place: &Path) {
    let all =
        Wishes { account: "Me".into(), old_hardware: true, quiet: true, after: After::ThisPc, setup: "{}".into() };
    let xml = answer(&all, false);
    let passes: Vec<bool> =
        ["windowsPE", "specialize", "oobeSystem"].iter().map(|p| xml.contains(&format!("pass=\"{p}\""))).collect();
    r.check(
        passes == [true; 3] && xml.contains("BypassTPMCheck") && xml.contains("<Name>Me</Name>"),
        "the answer file holds every wish",
    );
    let (starts, locks) = (xml.find("--apply"), xml.find("icacls"));
    r.check(starts.is_some() && starts < locks, "the folder of the app is locked after the first sign-in");
    let bare = Wishes {
        account: String::new(),
        old_hardware: false,
        quiet: false,
        after: After::Nothing,
        setup: String::new(),
    };
    r.check(!answer(&bare, true).contains("pass="), "and nothing that wasn't asked for");
    let script = format!(
        "$x=[xml](Get-Content -LiteralPath '{}' -Raw);$x.unattend.settings.Count",
        place.join("a.xml").display()
    );
    std::fs::write(place.join("a.xml"), &xml).unwrap();
    let read =
        crate::command::run("powershell.exe", &format!("-NoProfile -NonInteractive -Command \"{script}\""), 30, None);
    r.check(read == Ok((0, "3".into())), format!("Windows reads it as XML {read:?}"));
    for (given, name) in
        [(" Kid's PC? ", "Kids PC"), ("Administrator", ""), ("a@b\\c", "abc"), ("..", ""), ("<x>&", "x")]
    {
        r.check(clean_account(given) == name, format!("{given:?} becomes the account {:?}", clean_account(given)));
    }

    com();
    let (k, first) = (place.join("disc"), place.join("first.iso"));
    for f in [
        "sources\\boot.wim",
        BIOS_BOOT,
        UEFI_BOOT,
        "efi\\boot\\bootx64.efi",
        "autounattend.xml",
        "setup.exe",
        "sources\\a\\b\\deep.txt",
    ] {
        let y = k.join(f);
        std::fs::create_dir_all(y.parent().unwrap()).unwrap();
        let size = if f == BIOS_BOOT {
            4096
        } else if f == UEFI_BOOT {
            1_474_560
        } else {
            f.len() * 700
        };
        std::fs::write(&y, f.bytes().cycle().take(size).collect::<Vec<_>>()).unwrap();
    }
    let large: u64 = 4_400_000_000;
    let wim = k.join("sources\\install.wim");
    let f = std::fs::File::create(&wim).unwrap();
    let mut n = 0;
    unsafe {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_SPARSE};
        let _ = DeviceIoControl(HANDLE(f.as_raw_handle()), FSCTL_SET_SPARSE, None, 0, None, 0, Some(&mut n), None);
    }
    f.set_len(large).unwrap();
    let mut f = f;
    f.seek(SeekFrom::Start(large - 9)).unwrap();
    f.write_all(b"the end!\n").unwrap();
    drop(f);
    let made = plain_disc(&k, &first);
    r.check(made.is_ok(), format!("a small copy of a Windows ISO is made for the test {made:?}"));
    let started = std::time::Instant::now();
    let source = match inspect(&first) {
        Ok(s) => s,
        Err(e) => return r.check(false, format!("it is recognised: {e}")),
    };
    r.check(source.label == "TESTDISC" && !source.arm, format!("it is recognised {source:?}"));
    let foreign = place.join("foreign.iso");
    std::fs::write(&foreign, vec![0; 100_000]).unwrap();
    r.check(inspect(&foreign).is_err(), "a file that is no ISO isn't");
    r.check(build(&source, &first, &all, &mut |_, _| {}, &|| false).is_err(), "the original is never overwritten");
    let second = place.join("second.iso");
    let mut seen = (0, 0);
    let done = build(&source, &second, &all, &mut |now, whole| seen = (now, whole), &|| false);
    r.check(done.is_ok() && seen.0 == seen.1 && seen.1 > large, format!("a new one is built {done:?} {seen:?}"));
    r.write(format!("  {} ms for {} MB", started.elapsed().as_millis(), seen.1 >> 20));
    let entries = boot_entries(&second);
    r.check(
        entries.len() == 2 && entries[0].0 == 0 && entries[1].0 == 0xEF,
        format!("it starts on BIOS and on UEFI PCs {entries:?}"),
    );
    let same = |start: u32, file: &str| {
        let mut f = std::fs::File::open(&second).unwrap();
        let wanted = std::fs::read(k.join(file)).unwrap();
        let mut b = vec![0; wanted.len()];
        f.seek(SeekFrom::Start(start as u64 * SECTOR)).unwrap();
        f.read_exact(&mut b).is_ok() && b == wanted
    };
    r.check(
        entries.len() == 2 && same(entries[0].1, BIOS_BOOT) && same(entries[1].1, UEFI_BOOT),
        "with the boot files of the original",
    );
    match Disc::attach(&second) {
        Ok(d) => {
            let read = |f: &str| std::fs::read(d.root.join(f)).unwrap_or_default();
            r.check(read("autounattend.xml") == answer(&all, false).into_bytes(), "its answer file is ours");
            r.check(
                read("setup.exe") == std::fs::read(k.join("setup.exe")).unwrap()
                    && read("sources\\a\\b\\deep.txt").len() > 700,
                "the other files are the same",
            );
            let home = "sources\\$OEM$\\$1\\RustDebloat";
            r.check(
                read(&format!("{home}\\setup.rustdebloat")) == b"{}" && d.has(&format!("{home}\\RustDebloat.exe")),
                "the app and the setup file are inside",
            );
            let mut f = std::fs::File::open(d.root.join("sources\\install.wim")).unwrap();
            let mut end = [0; 9];
            let whole = f.metadata().is_ok_and(|m| m.len() == large);
            f.seek(SeekFrom::Start(large - 9)).unwrap();
            r.check(whole && f.read_exact(&mut end).is_ok() && &end == b"the end!\n", "a file over 4 GB stays whole");
        }
        Err(e) => r.check(false, format!("Windows opens the new ISO: {e}")),
    }
    let third = place.join("third.iso");
    let stopped = build(&source, &third, &bare, &mut |_, _| {}, &|| true);
    r.check(stopped.is_err() && !third.exists(), "a cancelled one leaves nothing behind");
    for y in [&first, &second, &wim] {
        let _ = std::fs::remove_file(y);
    }
}

#[cfg(feature = "selftest")]
fn plain_disc(k: &Path, target: &Path) -> Res<()> {
    unsafe {
        let image: IFileSystemImage =
            CoCreateInstance(&MsftFileSystemImage, None, CLSCTX_INPROC_SERVER).map_err(said)?;
        image.SetFreeMediaBlocks(i32::MAX).map_err(said)?;
        image.SetFileSystemsToCreate(FsiFileSystemUDF).map_err(said)?;
        image.SetVolumeName(&BSTR::from("TESTDISC")).map_err(said)?;
        Tree { root: image.Root().map_err(said)?, skip: vec![] }.copy(k, "")?;
        let result = image.CreateResultImage().map_err(said)?;
        let from = result.ImageStream().map_err(said)?;
        let mut to = std::fs::File::create(target).map_err(io_error)?;
        let mut b = vec![0u8; 4 << 20];
        loop {
            let mut n = 0;
            from.Read(b.as_mut_ptr() as *mut _, b.len() as u32, Some(&mut n)).ok().map_err(said)?;
            if n == 0 {
                return Ok(());
            }
            to.write_all(&b[..n as usize]).map_err(io_error)?;
        }
    }
}
