//! Drawing in Discord's style: its font and colours, and the few shapes cutecord's page, menus and dialogs are made of.
use windows::{core::*, Win32::{Foundation::*, Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Imaging::*}, System::Com::*}};
use windows_numerics::{Matrix3x2, Vector2};
use std::cell::RefCell;

/// Glyphs of Windows' icon font.
pub const COG: &str = "\u{E713}";
pub const INFO: &str = "\u{E946}";
pub const CLOSE: &str = "\u{E711}";
pub const DOWN: &str = "\u{E70D}";
pub const TRASH: &str = "\u{E74D}";
pub const FIND: &str = "\u{E721}";
pub const DONE: &str = "\u{E73E}";

#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    Plugin(&'static str), Option(&'static str), Restart, OpenFile, OpenFolder, Source, Export, Import, CopyReport,
    /// Opens a plugin's dialog; closes it.
    Details(&'static str), Close,
    /// Opens a dropdown; picks entry n of the open one.
    Choose(&'static str), FilterMenu, Pick(usize),
    Edit(Key), AddRule, DropRule(usize), RuleRegex(usize), AddLine, DropLine(usize), Website(&'static str),
    /// In cutecord's menus and dialogs: a menu entry; button n.
    Tool(crate::tools::Do), Press(usize),
}
/// A text field.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key { Search, Option(&'static str), Rule(usize, u8), Line(usize) }

#[derive(Clone, Copy, PartialEq)]
pub enum Ink { Text, Muted, Link }
#[derive(Clone, Copy, PartialEq)]
pub enum Shape { Text(Ink), Card, Warning, Chip, Line, Switch(bool), Button(bool), Icon, Field(Key), Code,
    /// Picture n, with rounded corners.
    Image(usize, f32), Select, Entry(bool) }
pub struct Item { pub shape: Shape, pub act: Option<Act>, pub layout: Option<IDWriteTextLayout>, pub x: f32, pub y: f32, pub w: f32, pub h: f32, pub dim: bool }
impl Item { pub fn has(&self, x: f32, y: f32) -> bool { x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h } }

/// Things that scroll together: the page, or the dialog on top of it.
#[derive(Default)]
pub struct Layer { pub items: Vec<Item>, pub height: f32, pub scroll: f32, pub x: f32, pub y: f32, pub w: f32, pub view: f32 }
impl Layer {
    pub fn end(&self) -> f32 { (self.height - self.view).max(0.) }
    pub fn thumb(&self) -> Option<(f32, f32)> { (self.height > self.view + 1.).then(|| { let h = (self.view * self.view / self.height).max(40.); (self.y + 4. + self.scroll / self.end() * (self.view - 8. - h), h) }) }
}

/// The text being edited, in UTF-16 like Windows counts it.
pub struct Edit { pub key: Key, pub text: Vec<u16>, pub at: usize, pub from: usize, pub shift: f32 }
impl Edit {
    pub fn span(&self) -> (usize, usize) { (self.at.min(self.from), self.at.max(self.from)) }
    pub fn put(&mut self, t: &[u16]) { let (a, b) = self.span(); self.text.splice(a..b, t.iter().copied()); (self.at, self.from) = (a + t.len(), a + t.len()) }
    /// The next place to the left or right, never inside an emoji.
    pub fn step(&self, right: bool) -> usize {
        let low = |i: usize| self.text.get(i).is_some_and(|c| (0xdc00..0xe000).contains(c));
        if right { let n = (self.at + 1).min(self.text.len()); if low(n) { n + 1 } else { n } } else { let n = self.at.saturating_sub(1); if n > 0 && low(n) { n - 1 } else { n } }
    }
}

pub fn col(c: [f32; 3], a: f32) -> D2D1_COLOR_F { D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a } }
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F { D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h } }
pub fn round(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT { D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: r, radiusY: r } }
pub fn wide(t: &str) -> Vec<u16> { t.encode_utf16().collect() }

/// Discord's font, straight from the installed client. Without it, Windows' own is used.
fn fonts(dw: &IDWriteFactory, files: &[Vec<u8>]) -> Result<IDWriteFontCollection> {
    unsafe {
        if files.is_empty() { return Err(E_FAIL.into()) }
        let f: IDWriteFactory5 = dw.cast()?;
        let loader = f.CreateInMemoryFontFileLoader()?;
        f.RegisterFontFileLoader(&loader)?;
        let set = f.CreateFontSetBuilder()?;
        // The factory outlives this page, and the loader copies the data.
        for b in files { set.AddFontFile(&loader.CreateInMemoryFontFileReference(&f, b.as_ptr() as _, b.len() as u32, None)?)?; }
        Ok(f.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?.cast()?)
    }
}

/// A decoded picture: size, and premultiplied BGRA.
#[derive(Clone)]
pub struct Picture { pub w: u32, pub h: u32, px: Vec<u8> }
impl Picture {
    /// Any format Windows knows, scaled down to at most `max` pixels a side. Of an animation, the first frame.
    pub fn decode(data: &[u8], max: u32) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let s = wic.CreateStream()?;
            s.InitializeFromMemory(data)?;
            let f = wic.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
            let (mut w, mut h) = (0, 0);
            f.GetSize(&mut w, &mut h)?;
            if w == 0 || h == 0 { return Err(E_FAIL.into()) }
            let k = (max as f32 / w.max(h) as f32).min(1.);
            let (w, h) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
            let small = wic.CreateBitmapScaler()?;
            small.Initialize(&f, w, h, WICBitmapInterpolationModeFant)?;
            let c = wic.CreateFormatConverter()?;
            c.Initialize(&small, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
            let mut px = vec![0; (w * h * 4) as usize];
            c.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
            Ok(Self { w, h, px })
        }
    }
}

/// What it takes to draw, for one window.
pub struct Draw { pub d2: ID2D1Factory, dw: IDWriteFactory, fonts: Option<IDWriteFontCollection>, pub scale: f32, pub bg: [f32; 3], pictures: RefCell<Vec<(Picture, Option<ID2D1Bitmap>)>> }
impl Draw {
    pub fn new(files: &[Vec<u8>]) -> Result<Self> {
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            Ok(Self { fonts: fonts(&dw, files).ok(), dw, d2: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?, scale: 1., bg: [0.125, 0.125, 0.141], pictures: Default::default() })
        }
    }
    pub fn set_pictures(&self, p: Vec<Picture>) { *self.pictures.borrow_mut() = p.into_iter().map(|p| (p, None)).collect() }
    fn bitmap(&self, rt: &ID2D1RenderTarget, n: usize) -> Option<ID2D1Bitmap> {
        let mut all = self.pictures.borrow_mut();
        let (p, b) = all.get_mut(n)?;
        if b.is_none() {
            let props = D2D1_BITMAP_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96., dpiY: 96. };
            *b = unsafe { rt.CreateBitmap(D2D_SIZE_U { width: p.w, height: p.h }, Some(p.px.as_ptr() as _), p.w * 4, &props) }.ok();
        }
        b.clone()
    }
    /// Raw text: every character as wide as the next, broken anywhere.
    pub fn code(&self, t: &str, w: f32) -> Result<(IDWriteTextLayout, f32)> {
        unsafe {
            let f = self.dw.CreateTextFormat(w!("Consolas"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 14., w!("en-us"))?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 18., 14.)?;
            let l = self.dw.CreateTextLayout(&wide(t), &f, w, 1e6)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, m.height))
        }
    }

    /// `lines` 0 wraps freely, 1 never wraps; more than that ends in an ellipsis.
    pub fn text(&self, t: &str, size: f32, weight: i32, w: f32, lines: u32) -> Result<(IDWriteTextLayout, f32, f32)> {
        unsafe {
            let (family, fonts) = if size < 0. { (w!("Segoe Fluent Icons"), None) } else if self.fonts.is_some() { (w!("gg sans"), self.fonts.as_ref()) } else { (w!("Segoe UI Variable Text"), None) };
            let f = self.dw.CreateTextFormat(family, fonts, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size.abs(), w!("en-us"))?;
            if lines == 1 { f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?; }
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size.abs() * 1.29, size.abs() * 1.01)?;
            if lines > 0 { f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &self.dw.CreateEllipsisTrimmingSign(&f)?)?; }
            let l = self.dw.CreateTextLayout(&wide(t), &f, w.max(10.), if lines == 0 { 10_000. } else { size.abs() * 1.3 * lines as f32 })?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, m.width, m.height))
        }
    }

    pub fn light(&self) -> bool { self.bg.iter().sum::<f32>() > 1.5 }
    /// The background of something that lies on top: a little lighter than the page.
    pub fn raised(&self, by: f32) -> [f32; 3] { if self.light() { [1.; 3] } else { self.bg.map(|c| c + by) } }
    pub fn panel(&self, rt: &ID2D1RenderTarget, l: &Layer, by: f32) -> Result<()> {
        let ink = if self.light() { [0.; 3] } else { [1.; 3] };
        let r = round(l.x + 0.5, l.y + 0.5, l.w - 1., l.view - 1., 8.);
        unsafe {
            rt.FillRoundedRectangle(&r, &rt.CreateSolidColorBrush(&col(self.raised(by), 1.), None)?);
            rt.DrawRoundedRectangle(&r, &rt.CreateSolidColorBrush(&col(ink, 0.12), None)?, 1., None);
        }
        Ok(())
    }
    pub fn layer(&self, rt: &ID2D1RenderTarget, l: &Layer, hover: Option<Act>, edit: Option<&Edit>) -> Result<()> {
        unsafe {
            let light = self.light();
            let ink = if light { [0.16, 0.16, 0.19] } else { [0.94, 0.94, 0.95] };
            let brush = |c: [f32; 3], a: f32| rt.CreateSolidColorBrush(&col(c, a), None);
            let (blurple, link) = ([0.345, 0.396, 0.949], if light { [0., 0.4, 0.85] } else { [0.48, 0.66, 1.] });
            rt.PushAxisAlignedClip(&rect(l.x, l.y, l.w, l.view), D2D1_ANTIALIAS_MODE_ALIASED);
            for i in &l.items {
                let (x, y) = (l.x + i.x, l.y + i.y - l.scroll);
                if y + i.h < l.y || y > l.y + l.view { continue }
                let on = i.act.is_some() && i.act == hover;
                let fade = if i.dim { 0.6 } else { 1. };
                let put = |t: &IDWriteTextLayout, x: f32, y: f32, b: &ID2D1SolidColorBrush| rt.DrawTextLayout(Vector2 { X: x, Y: y }, t, b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                let size = |t: &IDWriteTextLayout| { let mut m = DWRITE_TEXT_METRICS::default(); let _ = t.GetMetrics(&mut m); (m.width, m.height) };
                match i.shape {
                    Shape::Line => rt.FillRectangle(&rect(x, y, i.w, 1.), &brush(ink, 0.10)?),
                    Shape::Text(k) => if let Some(t) = &i.layout { put(t, x, y, &match k { Ink::Text => brush(ink, fade)?, Ink::Muted => brush(ink, 0.7 * fade)?, Ink::Link => brush(link, fade)? }) },
                    Shape::Card | Shape::Warning => {
                        let r = round(x + 0.5, y + 0.5, i.w - 1., i.h - 1., 8.);
                        rt.FillRoundedRectangle(&r, &if i.shape == Shape::Warning { brush([0.94, 0.70, 0.2], 0.12)? } else { brush(self.raised(0.022), 1.)? });
                        rt.DrawRoundedRectangle(&r, &if i.shape == Shape::Warning { brush([0.94, 0.70, 0.2], 0.55)? } else { brush(ink, 0.08)? }, 1., None);
                    }
                    Shape::Chip => {
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 4.), &brush(ink, 0.10)?);
                        if let Some(t) = &i.layout { let (tw, th) = size(t); put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &brush(ink, 0.85)?) }
                    }
                    Shape::Button(main) => {
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 8.), &if main { brush(blurple.map(|c| if on { c * 0.85 } else { c }), 1.)? } else { brush(ink, if on { 0.17 } else { 0.10 })? });
                        if let Some(t) = &i.layout { let (tw, th) = size(t); put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &if main { brush([1.; 3], 1.)? } else { brush(ink, 1.)? }) }
                    }
                    Shape::Icon => if let Some(t) = &i.layout { let (tw, th) = size(t); put(t, x + (i.w - tw) / 2., y + (i.h - th) / 2., &brush(ink, if on { 1. } else { 0.6 })?) },
                    Shape::Switch(v) => {
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, i.h / 2.), &if v { brush(blurple, fade)? } else { brush(ink, 0.28 * fade)? });
                        let r = i.h / 2.;
                        rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: if v { x + i.w - r } else { x + r }, Y: y + r }, radiusX: r - 3., radiusY: r - 3. }, &brush([1.; 3], 1.)?);
                    }
                    Shape::Code => rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 6.), &brush([0.; 3], if light { 0.05 } else { 0.22 })?),
                    Shape::Image(n, r) => if let Some(b) = self.bitmap(rt, n) {
                        let s = b.GetSize();
                        // Filled like CSS `cover`, so avatars stay round.
                        let k = (i.w / s.width).max(i.h / s.height);
                        let brush = rt.CreateBitmapBrush(&b, Some(&D2D1_BITMAP_BRUSH_PROPERTIES { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR }), None)?;
                        brush.SetTransform(&Matrix3x2 { M11: k, M12: 0., M21: 0., M22: k, M31: x + (i.w - s.width * k) / 2., M32: y + (i.h - s.height * k) / 2. });
                        rt.FillRoundedRectangle(&round(x, y, i.w, i.h, r), &brush);
                    } else { rt.FillRoundedRectangle(&round(x, y, i.w, i.h, r), &brush(ink, 0.1)?) },
                    Shape::Entry(now) => if now || on { rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 4.), &brush(ink, if now { 0.12 } else { 0.07 })?) },
                    Shape::Select | Shape::Field(_) => {
                        let edit = edit.filter(|e| i.shape == Shape::Field(e.key));
                        let r = round(x + 0.5, y + 0.5, i.w - 1., i.h - 1., 8.);
                        rt.FillRoundedRectangle(&r, &brush([0.; 3], if light { 0.03 } else { 0.16 })?);
                        rt.DrawRoundedRectangle(&r, &if edit.is_some() { brush(link, 1.)? } else { brush(ink, if on { 0.22 } else { 0.13 })? }, 1., None);
                        if let Some(e) = edit {
                            let (t, _, th) = self.text(&String::from_utf16_lossy(&e.text), 16., 400, 1e5, 1)?;
                            let at = |n: usize| { let (mut px, mut py, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default()); let _ = t.HitTestTextPosition(n as u32, false, &mut px, &mut py, &mut m); px };
                            let (tx, ty) = (x + 12. - e.shift, y + (i.h - th) / 2.);
                            rt.PushAxisAlignedClip(&rect(x + 10., y, i.w - 20., i.h), D2D1_ANTIALIAS_MODE_ALIASED);
                            let (a, b) = e.span();
                            if a != b { rt.FillRectangle(&rect(tx + at(a), ty, at(b) - at(a), th), &brush(blurple, 0.6)?) }
                            put(&t, tx, ty, &brush(ink, 1.)?);
                            rt.FillRectangle(&rect(tx + at(e.at), ty + 1., 1.2, th - 2.), &brush(ink, 1.)?);
                            rt.PopAxisAlignedClip();
                        } else if let Some(t) = &i.layout { put(t, x + 12., y + (i.h - size(t).1) / 2., &brush(ink, if i.dim { 0.5 } else { 1. })?) }
                    }
                }
            }
            if let Some((y, h)) = l.thumb() { rt.FillRoundedRectangle(&round(l.x + l.w - 12., y, 8., h, 4.), &brush(ink, 0.25)?) }
            rt.PopAxisAlignedClip();
            Ok(())
        }
    }
}
