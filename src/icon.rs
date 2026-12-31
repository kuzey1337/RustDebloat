use crate::common::*;
use std::path::Path;
use std::sync::Arc;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, PrivateExtractIconsW};
use windows::core::{HSTRING, Interface, Result};

#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bytes: Arc<Vec<u8>>,
    packed: Option<&'static [u8]>,
}

thread_local! { static FACTORY: Option<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }; }
pub fn factory() -> Result<IWICImagingFactory> {
    FACTORY.with(|f| f.clone()).ok_or_else(windows::core::Error::from_thread)
}

fn take(source: &IWICBitmapSource, most: u32) -> Result<Image> {
    unsafe {
        let f = factory()?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(
            source,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut s: IWICBitmapSource = c.cast()?;
        if width.max(height) > most {
            let o = most as f32 / width.max(height) as f32;
            (width, height) = (((width as f32 * o).round() as u32).max(1), ((height as f32 * o).round() as u32).max(1));
            let k = f.CreateBitmapScaler()?;
            k.Initialize(&s, width, height, WICBitmapInterpolationModeFant)?;
            s = k.cast()?;
        }
        let mut b = vec![0u8; (width * height * 4) as usize];
        s.CopyPixels(std::ptr::null(), width * 4, &mut b)?;
        Ok(Image { width, height, bytes: Arc::new(b), packed: None })
    }
}

impl Image {
    pub fn packed(bytes: &'static [u8]) -> Option<Image> {
        let number = |from: usize| Some(u32::from_be_bytes(bytes.get(from..from + 4)?.try_into().ok()?));
        Some(Image { width: number(16)?, height: number(20)?, bytes: Arc::default(), packed: Some(bytes) })
    }

    pub fn key(&self) -> usize {
        self.packed.map_or(self.bytes.as_ptr(), |p| p.as_ptr()) as usize
    }

    pub fn set_scale(&self, px: u32) -> Result<Image> {
        if let Some(bytes) = self.packed {
            return picture(bytes).ok_or_else(windows::core::Error::from_thread)?.set_scale(px);
        }
        if self.width.max(self.height) <= px {
            return Ok(self.clone());
        }
        let b = unsafe {
            factory()?.CreateBitmapFromMemory(
                self.width,
                self.height,
                &GUID_WICPixelFormat32bppPBGRA,
                self.width * 4,
                &self.bytes,
            )?
        };
        take(&b.cast()?, px)
    }
}

fn find_number(name: &str, prefix: &str) -> Option<u32> {
    let r = &name[name.find(prefix)? + prefix.len()..];
    r[..r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len())].parse().ok()
}

pub fn package(folder: &Path) -> Option<Image> {
    let manifest = folder.join("AppxManifest.xml");
    if !answers(&manifest) {
        return None;
    }
    let m = std::fs::read_to_string(manifest).ok()?;
    let r = &m[m.find("Square44x44Logo=")? + 16..];
    let quote = r.chars().next().filter(|c| "\"'".contains(*c))?;
    let logo = folder.join(r[1..].split(quote).next()?);
    let (name, ext) =
        (logo.file_stem()?.to_string_lossy().to_lowercase(), logo.extension()?.to_string_lossy().to_lowercase());

    let score = |f: &str| {
        let order = match find_number(f, "targetsize-") {
            Some(b) if b >= 48 => b,
            Some(b) => 2000u32.saturating_sub(b),
            None => 1000,
        };
        order * 2 + if f.contains("unplated") { 0 } else { 1 }
    };
    let mut l: Vec<(u32, std::path::PathBuf)> = std::fs::read_dir(logo.parent()?)
        .ok()?
        .flatten()
        .filter_map(|f| {
            let a = f.file_name().to_string_lossy().to_lowercase();
            (a.starts_with(&name) && a.ends_with(&ext) && !a.contains("contrast-") && !a.contains("lightunplated"))
                .then(|| (score(&a), f.path()))
        })
        .collect();
    l.sort();
    image_file(&l.first()?.1).ok()
}

fn image_file(path: &Path) -> Result<Image> {
    unsafe {
        let d = factory()?.CreateDecoderFromFilename(
            &HSTRING::from(path),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        take(&d.GetFrame(0)?.cast()?, 64)
    }
}

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

pub fn bundled(id: &str) -> Option<&'static [u8]> {
    let id = id.replace('/', "_");
    ICONS.iter().find(|i| i.0 == id).map(|i| i.1)
}

pub fn picture(bytes: &[u8]) -> Option<Image> {
    unsafe {
        let f = factory().ok()?;
        let s = f.CreateStream().ok()?;
        s.InitializeFromMemory(bytes).ok()?;
        let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        take(&d.GetFrame(0).ok()?.cast().ok()?, 64).ok()
    }
}

pub fn file(path: &str) -> Option<Image> {
    let path = if path.to_lowercase().ends_with(".lnk") { shortcut_target(path).ok()? } else { path.to_string() };

    let (path, order) =
        match path.rsplit_once(',').and_then(|(y, n)| Some((y.trim().to_string(), n.trim().parse::<i32>().ok()?))) {
            Some(x) if !is_file(&path) => x,
            _ => (path, 0),
        };
    if !is_file(&path) {
        return None;
    }
    let g = wide(&path);
    let mut t = [0u16; 260];
    if g.len() >= t.len() {
        return None;
    }
    t[..g.len()].copy_from_slice(&g);
    unsafe {
        let mut h = [HICON::default()];
        if PrivateExtractIconsW(&t, order, 64, 64, Some(&mut h), None, 0) == 0 || h[0].is_invalid() {
            return None;
        }
        let r = factory().and_then(|f| f.CreateBitmapFromHICON(h[0])).and_then(|b| take(&b.cast()?, 64));
        let _ = DestroyIcon(h[0]);
        r.ok()
    }
}

pub fn shortcut_target(path: &str) -> Result<String> {
    unsafe {
        let k: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        k.cast::<IPersistFile>()?.Load(&HSTRING::from(path), STGM_READ)?;
        let mut b = [0u16; 1024];
        k.GetPath(&mut b, std::ptr::null_mut(), 0)?;
        Ok(narrow(&b))
    }
}
