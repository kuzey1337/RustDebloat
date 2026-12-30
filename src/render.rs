use crate::icon::Image;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
#[cfg(feature = "selftest")]
use windows::Win32::Graphics::Imaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}
impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn inside(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    pub fn grow(&self, n: f32) -> Rect {
        rect(self.x - n, self.y - n, self.w + 2.0 * n, self.h + 2.0 * n)
    }
    pub fn clip_to(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
    pub fn center(&self, w: f32, h: f32) -> Rect {
        rect(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Text,
    Heading,
    Glyph,
    Code,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Style {
    family: Family,
    height: u32,
    bold: bool,
}
pub const fn style(height: u32) -> Style {
    Style { family: Family::Text, height, bold: false }
}
pub const fn bold(height: u32) -> Style {
    Style { family: Family::Text, height, bold: true }
}
pub const fn code(height: u32) -> Style {
    Style { family: Family::Code, height, bold: false }
}
pub const fn heading(height: u32) -> Style {
    Style { family: Family::Heading, height, bold: true }
}

#[derive(Clone, Copy, PartialEq, Hash)]
pub enum Align {
    Leading,
    Center,
    Last,
}

pub struct Painter {
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    text_family: HSTRING,
    heading_family: HSTRING,
    glyph_family: HSTRING,
    code_family: HSTRING,
    formats: HashMap<(Style, bool), IDWriteTextFormat>,
    layouts: HashMap<u64, (IDWriteTextLayout, f32, f32)>,
    target: Option<ID2D1RenderTarget>,
    window: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    mark: Option<ID2D1PathGeometry>,
    images: HashMap<(usize, u32), (Image, ID2D1Bitmap)>,
    pub scale: f32,
    pub opaque: f32,
}

fn color(r: u32, a: f32) -> D2D1_COLOR_F {
    let r = crate::theme::color(r);
    let k = |s: u32| (r >> s & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r: k(16), g: k(8), b: k(0), a }
}

impl Painter {
    pub fn new() -> Result<Painter> {
        unsafe {
            let d2d = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut families = None;
            dw.GetSystemFontCollection(&mut families, false)?;

            let checked = |name: PCWSTR, backup: PCWSTR| {
                let (mut n, mut var) = (0, BOOL(0));
                let was_found = families.as_ref().is_some_and(|a| a.FindFamilyName(name, &mut n, &mut var).is_ok())
                    && var.as_bool();
                HSTRING::from_wide((if was_found { name } else { backup }).as_wide())
            };
            Ok(Painter {
                text_family: checked(w!("Segoe UI Variable Text"), w!("Segoe UI")),
                heading_family: checked(w!("Segoe UI Variable Display"), w!("Segoe UI")),
                glyph_family: checked(w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets")),
                code_family: HSTRING::from("Consolas"),
                d2d,
                dw,
                formats: HashMap::new(),
                layouts: HashMap::new(),
                target: None,
                window: None,
                brush: None,
                mark: None,
                images: HashMap::new(),
                scale: 1.0,
                opaque: 1.0,
            })
        }
    }

    pub fn font(&self) -> &HSTRING {
        &self.text_family
    }

    fn attribute(&self, kind: D2D1_RENDER_TARGET_TYPE) -> D2D1_RENDER_TARGET_PROPERTIES {
        D2D1_RENDER_TARGET_PROPERTIES {
            r#type: kind,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0 * self.scale,
            dpiY: 96.0 * self.scale,
            ..Default::default()
        }
    }

    pub fn to_window(&mut self, h: HWND, width: u32, height: u32, scale: f32) -> Result<()> {
        if self.scale != scale {
            self.release();
            self.scale = scale;
        }
        let size = D2D_SIZE_U { width: width.max(1), height: height.max(1) };
        if let Some(p) = &self.window {
            return unsafe { p.Resize(&size) };
        }
        let props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: h,
            pixelSize: size,
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        let mut o = self.attribute(D2D1_RENDER_TARGET_TYPE_SOFTWARE);
        o.pixelFormat.alphaMode = D2D1_ALPHA_MODE_IGNORE;
        let p = unsafe { self.d2d.CreateHwndRenderTarget(&o, &props)? };
        self.target = Some(p.cast()?);
        self.window = Some(p);
        Ok(())
    }

    #[cfg(feature = "selftest")]
    pub fn to_image(&mut self, width: u32, height: u32) -> Result<IWICBitmap> {
        self.release();
        unsafe {
            let b = crate::icon::factory()?.CreateBitmap(
                width,
                height,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )?;
            self.target =
                Some(self.d2d.CreateWicBitmapRenderTarget(&b, &self.attribute(D2D1_RENDER_TARGET_TYPE_SOFTWARE))?);
            Ok(b)
        }
    }

    pub fn forget(&mut self) {
        self.formats.clear();
        self.layouts.clear();
    }

    pub fn release(&mut self) {
        self.target = None;
        self.window = None;
        self.brush = None;
        self.images.clear();
    }

    pub fn begin(&mut self, backdrop: u32) -> bool {
        let Some(h) = &self.target else { return false };
        unsafe {
            if self.brush.is_none() {
                self.brush = h.CreateSolidColorBrush(&color(0, 1.0), None).ok();
            }
            h.BeginDraw();
            h.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            h.Clear(Some(&color(backdrop, 1.0)));
        }
        if self.layouts.len() > 3000 {
            self.layouts.clear();
        }
        self.opaque = 1.0;
        self.brush.is_some()
    }

    pub fn finish_up(&mut self) -> bool {
        let r = match &self.target {
            Some(h) => unsafe { h.EndDraw(None, None).is_ok() },
            None => false,
        };
        if !r {
            self.release();
        }
        r
    }

    fn paint(&self, r: u32, a: f32) -> Option<(&ID2D1RenderTarget, &ID2D1SolidColorBrush)> {
        let (h, f) = (self.target.as_ref()?, self.brush.as_ref()?);
        unsafe { f.SetColor(&color(r, a * self.opaque)) };
        Some((h, f))
    }

    fn snap_to(&self, k: Rect) -> Rect {
        let n = |v: f32| (v * self.scale).round() / self.scale;
        rect(n(k.x), n(k.y), n(k.w), n(k.h))
    }

    pub fn filled(&self, k: Rect, radius: f32, r: u32) {
        self.filled_opaque(k, radius, r, 1.0);
    }
    pub fn slide(&self, x: f32, y: f32) {
        let n = |v: f32| (v * self.scale).round() / self.scale;
        if let Some(h) = &self.target {
            unsafe {
                h.SetTransform(&Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: n(x), M32: n(y) });
            }
        }
    }

    pub fn filled_opaque(&self, k: Rect, radius: f32, r: u32, a: f32) {
        if a <= 0.0 {
            return;
        }
        let Some((h, f)) = self.paint(r, a) else { return };
        let k = self.snap_to(k);
        unsafe {
            if radius == 0.0 {
                h.FillRectangle(&k.d2d(), f);
            } else {
                h.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: k.d2d(), radiusX: radius, radiusY: radius }, f);
            }
        }
    }

    pub fn outline(&self, k: Rect, radius: f32, r: u32, width: f32) {
        let Some((h, f)) = self.paint(r, 1.0) else { return };
        let inner = self.snap_to(k).grow(-width / 2.0);
        let y = radius - width / 2.0;
        unsafe {
            h.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: inner.d2d(), radiusX: y, radiusY: y }, f, width, None)
        };
    }

    pub fn clip(&self, k: Rect) {
        if let Some(h) = &self.target {
            unsafe { h.PushAxisAlignedClip(&k.d2d(), D2D1_ANTIALIAS_MODE_ALIASED) };
        }
    }
    pub fn clipping(&self) {
        if let Some(h) = &self.target {
            unsafe { h.PopAxisAlignedClip() };
        }
    }

    fn fmt(&mut self, s: Style, wrap: bool) -> Result<IDWriteTextFormat> {
        if let Some(b) = self.formats.get(&(s, wrap)) {
            return Ok(b.clone());
        }
        let family = match s.family {
            Family::Text => &self.text_family,
            Family::Heading => &self.heading_family,
            Family::Glyph => &self.glyph_family,
            Family::Code => &self.code_family,
        };
        let weight = if s.bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
        unsafe {
            let b = self.dw.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                s.height as f32 / 100.0,
                &crate::lang::local(),
            )?;
            b.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            if s.family != Family::Glyph {
                let ellipsis = self.dw.CreateEllipsisTrimmingSign(&b)?;
                b.SetTrimming(
                    &DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() },
                    &ellipsis,
                )?;
            }
            self.formats.insert((s, wrap), b.clone());
            Ok(b)
        }
    }

    fn layout(
        &mut self,
        m: &str,
        s: Style,
        w: f32,
        h: f32,
        wrap: bool,
        horizontal: Align,
    ) -> Option<(IDWriteTextLayout, f32, f32)> {
        let mut o = DefaultHasher::new();
        (m, s, w.to_bits(), h.to_bits(), wrap, horizontal).hash(&mut o);
        let num = o.finish();
        if let Some(d) = self.layouts.get(&num) {
            return Some(d.clone());
        }
        #[cfg(feature = "selftest")]
        WRITTEN.with(|y| y.borrow_mut().insert(m.to_string()));
        let b = self.fmt(s, wrap).ok()?;
        let g: Vec<u16> = m.encode_utf16().collect();
        unsafe {
            let l = self.dw.CreateTextLayout(&g, &b, w.max(0.0), h.max(0.0)).ok()?;
            let _ = l.SetTextAlignment(match horizontal {
                Align::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Last => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let mut t = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut t).ok()?;
            let d = (l, t.width, t.height);
            self.layouts.insert(num, d.clone());
            Some(d)
        }
    }

    fn draw_layout(&self, l: &IDWriteTextLayout, x: f32, y: f32, r: u32) {
        let Some((h, f)) = self.paint(r, 1.0) else { return };
        unsafe { h.DrawTextLayout(Vector2 { X: x, Y: y }, l, f, D2D1_DRAW_TEXT_OPTIONS_NONE) };
    }

    pub fn write(&mut self, m: &str, s: Style, r: u32, k: Rect, horizontal: Align) {
        if let Some((l, _, h)) = self.layout(m, s, k.w, 1000.0, false, horizontal) {
            self.draw_layout(&l, k.x, k.y + (k.h - h) / 2.0, r);
        }
    }
    pub fn width(&mut self, m: &str, s: Style) -> f32 {
        self.layout(m, s, 4000.0, 1000.0, false, Align::Leading).map(|d| d.1.ceil()).unwrap_or(0.0)
    }

    pub fn write_wrapped(&mut self, m: &str, s: Style, r: u32, x: f32, y: f32, w: f32, horizontal: Align) -> f32 {
        let Some((l, _, h)) = self.layout(m, s, w, 4000.0, true, horizontal) else { return 0.0 };
        self.draw_layout(&l, x, y, r);
        h
    }
    pub fn wrapped_height(&mut self, m: &str, s: Style, w: f32) -> f32 {
        if m.is_empty() {
            return 0.0;
        }
        self.layout(m, s, w, 4000.0, true, Align::Leading).map(|d| d.2).unwrap_or(0.0)
    }
    pub fn glyph(&mut self, g: char, height: u32, r: u32, k: Rect) {
        let s = Style { family: Family::Glyph, height, bold: false };
        if let Some((l, _, h)) = self.layout(&g.to_string(), s, k.w, 1000.0, false, Align::Center) {
            self.draw_layout(&l, k.x, k.y + (k.h - h) / 2.0, r);
        }
    }

    fn build_mark(&self) -> Result<ID2D1PathGeometry> {
        let point = |x: f32, y: f32| Vector2 { X: x, Y: y };
        let (left, middle, right) = (61.0, 117.0, 196.0);
        let (top, fold, leg, end) = (55.0, 143.0, 162.0, 201.0);
        let r = (fold - top) / 2.0;
        let curve = (0..=24).map(|i| (i as f32 / 24.0 - 0.5) * std::f32::consts::PI);
        let mut bowl = vec![point(middle, fold), point(middle, top)];
        bowl.extend(curve.map(|a| point(right - r + r * a.cos(), top + r + r * a.sin())));
        let stem = vec![point(left, top), point(left + 37.0, top), point(left + 37.0, end), point(left, end)];
        let foot = vec![point(middle, leg), point(middle + 42.0, leg), point(right, end), point(right - 47.0, end)];
        unsafe {
            let g = self.d2d.CreatePathGeometry()?;
            let s = g.Open()?;
            for l in [stem, bowl, foot] {
                s.BeginFigure(l[0], D2D1_FIGURE_BEGIN_FILLED);
                s.AddLines(&l[1..]);
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            s.Close()?;
            Ok(g)
        }
    }
    pub fn logo(&mut self, k: Rect) {
        if self.mark.is_none() {
            self.mark = self.build_mark().ok();
        }
        self.filled(k, k.w * 0.22, 0xE25C30);
        let o = k.w / 256.0;
        if let (Some(g), Some((h, f))) = (&self.mark, self.paint(0xFAF6F2, 1.0)) {
            unsafe {
                h.SetTransform(&Matrix3x2 { M11: o, M12: 0.0, M21: 0.0, M22: o, M31: k.x, M32: k.y });
                h.FillGeometry(g, f, None);
                h.SetTransform(&Matrix3x2::identity());
            }
        }
    }
    pub fn image(&mut self, original: &Image, k: Rect) {
        let px = (k.w.max(k.h) * self.scale).round() as u32;
        let key = (original.bytes.as_ptr() as usize, px);
        if !self.images.contains_key(&key) {
            let (Some(h), Ok(r)) = (&self.target, original.set_scale(px)) else { return };
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let Ok(b) = (unsafe {
                h.CreateBitmap(
                    D2D_SIZE_U { width: r.width, height: r.height },
                    Some(r.bytes.as_ptr() as *const _),
                    r.width * 4,
                    &props,
                )
            }) else {
                return;
            };
            self.images.insert(key, (original.clone(), b));
        }
        let ratio = (k.w / original.width as f32).min(k.h / original.height as f32);
        let y = self.snap_to(k.center(original.width as f32 * ratio, original.height as f32 * ratio));
        if let Some(h) = &self.target {
            unsafe {
                h.DrawBitmap(
                    &self.images[&key].1,
                    Some(&y.d2d()),
                    self.opaque,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                )
            };
        }
    }
}

#[cfg(feature = "selftest")]
thread_local! { pub static WRITTEN: std::cell::RefCell<std::collections::BTreeSet<String>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) }; }

#[cfg(feature = "selftest")]
pub fn write_png(b: &IWICBitmap, path: &std::path::Path) -> Result<()> {
    use windows::Win32::Foundation::GENERIC_WRITE;
    unsafe {
        let f = crate::icon::factory()?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut k = None;
        e.CreateNewFrame(&mut k, std::ptr::null_mut())?;
        let k = k.unwrap();
        k.Initialize(None)?;
        k.WriteSource(b, std::ptr::null())?;
        k.Commit()?;
        e.Commit()
    }
}
