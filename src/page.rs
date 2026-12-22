//! cutecord's pages inside Discord's own settings, laid out like Vencord's.
//!
//! Discord draws the entries in the sidebar (see `sidebar.rs`); this draws the page that belongs to
//! the open one, exactly over the empty settings content, in Discord's colours and font. It is a normal
//! window owned by Discord's, on cutecord's side.
use crate::{proxy::App, settings::{info, Info, Kind, Rule, Settings, OPTIONS, PLUGINS}};
use std::{cell::RefCell, sync::{atomic::Ordering, Arc}};
use windows::{core::*, Win32::{Foundation::*, Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dxgi::Common::DXGI_FORMAT_UNKNOWN, Gdi::*},
    System::LibraryLoader::GetModuleHandleW, UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*}}};
use windows_numerics::Vector2;

/// The tag of plugins that are about the client itself. They're on the first page, not under Plugins.
const CLIENT: &str = "Client";
/// Posted to the page when something outside of it changed what it shows.
const REFRESH: u32 = WM_APP + 1;
const FILTERS: [&str; 3] = ["Show All", "Show Enabled", "Show Disabled"];
/// Glyphs of Windows' icon font.
const COG: &str = "\u{E713}";
const INFO: &str = "\u{E946}";
const CLOSE: &str = "\u{E711}";
const DOWN: &str = "\u{E70D}";
const TRASH: &str = "\u{E74D}";
const FIND: &str = "\u{E721}";

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Plugin(&'static str), Option(&'static str), Restart, OpenFile, OpenFolder, Source, Export, Import, CopyReport,
    /// Opens a plugin's dialog; closes it.
    Details(&'static str), Close,
    /// Opens a dropdown; picks entry n of the open one.
    Choose(&'static str), FilterMenu, Pick(usize),
    Edit(Key), AddRule, DropRule(usize), RuleRegex(usize), AddLine, DropLine(usize), Website(&'static str),
}
/// A text field.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Key { Search, Option(&'static str), Rule(usize, u8), Line(usize) }

#[derive(Clone, Copy, PartialEq)]
enum Ink { Text, Muted, Link }
#[derive(Clone, Copy, PartialEq)]
enum Shape { Text(Ink), Card, Warning, Chip, Line, Switch(bool), Button(bool), Icon, Field(Key), Select, Entry(bool) }
struct Item { shape: Shape, act: Option<Act>, layout: Option<IDWriteTextLayout>, x: f32, y: f32, w: f32, h: f32, dim: bool }
impl Item { fn has(&self, x: f32, y: f32) -> bool { x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h } }

/// Things that scroll together: the page, or the dialog on top of it.
#[derive(Default)]
struct Layer { items: Vec<Item>, height: f32, scroll: f32, x: f32, y: f32, w: f32, view: f32 }
impl Layer {
    fn end(&self) -> f32 { (self.height - self.view).max(0.) }
    fn thumb(&self) -> Option<(f32, f32)> { (self.height > self.view + 1.).then(|| { let h = (self.view * self.view / self.height).max(40.); (self.y + 4. + self.scroll / self.end() * (self.view - 8. - h), h) }) }
}

/// The text being edited, in UTF-16 like Windows counts it.
struct Edit { key: Key, text: Vec<u16>, at: usize, from: usize, shift: f32 }
impl Edit {
    fn span(&self) -> (usize, usize) { (self.at.min(self.from), self.at.max(self.from)) }
    fn put(&mut self, t: &[u16]) { let (a, b) = self.span(); self.text.splice(a..b, t.iter().copied()); (self.at, self.from) = (a + t.len(), a + t.len()) }
    /// The next place to the left or right, never inside an emoji.
    fn step(&self, right: bool) -> usize {
        let low = |i: usize| self.text.get(i).is_some_and(|c| (0xdc00..0xe000).contains(c));
        if right { let n = (self.at + 1).min(self.text.len()); if low(n) { n + 1 } else { n } } else { let n = self.at.saturating_sub(1); if n > 0 && low(n) { n - 1 } else { n } }
    }
}

pub struct Page {
    app: Arc<App>, hwnd: HWND, owner: HWND, dw: IDWriteFactory, d2: ID2D1Factory, rt: Option<ID2D1HwndRenderTarget>, fonts: Option<IDWriteFontCollection>,
    base: Layer, dialog: Option<(&'static str, Layer)>, menu: Option<(Act, Layer)>,
    width: f32, view: f32, bg: [f32; 3], hover: Option<Act>, drag: Option<(f32, f32)>, scale: f32,
    edit: Option<Edit>, search: String, filter: usize,
    /// Where the page sits relative to Discord's window, to follow it while it's dragged.
    offset: (i32, i32), rect: RECT, pub visible: bool,
    /// Which of the pages in `sidebar::ENTRIES` this is.
    tab: usize,
}

/// The result of the last export or import.
static NOTE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

thread_local! { static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) }; }
pub fn with<T>(f: impl FnOnce(&mut Page) -> T) -> Option<T> { PAGE.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f))) }

fn col(c: [f32; 3], a: f32) -> D2D1_COLOR_F { D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a } }
fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F { D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h } }
fn round(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT { D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: r, radiusY: r } }
fn wide(t: &str) -> Vec<u16> { t.encode_utf16().collect() }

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

/// Creates the (hidden) page on the calling thread, which must run a message loop.
pub fn create(app: Arc<App>, owner: HWND) -> Result<()> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("cutecord"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("cutecord"), w!("cutecord settings"), WS_POPUP, 0, 0, 10, 10, Some(owner), None, Some(inst.into()), None)?;
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
        let fonts = fonts(&dw, &app.fonts.read().unwrap()).ok();
        let page = Page {
            fonts, app, hwnd, owner, dw, d2: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?, rt: None,
            base: Layer::default(), dialog: None, menu: None, width: 0., view: 0., bg: [0.125, 0.125, 0.141], hover: None, drag: None, scale: 1.,
            edit: None, search: String::new(), filter: 0, offset: (0, 0), rect: RECT::default(), visible: false, tab: 0,
        };
        PAGE.with(|p| *p.borrow_mut() = Some(page));
        Ok(())
    }
}
pub fn destroy() { if let Some(p) = PAGE.with(|p| p.borrow_mut().take()) { unsafe { let _ = DestroyWindow(p.hwnd); } } }

impl Page {
    /// Discord's own page colour, so every theme matches.
    fn sample(&mut self, r: RECT) {
        unsafe {
            if GetForegroundWindow() != self.owner { return }
            let dc = GetDC(None);
            let c = GetPixel(dc, r.left + 12, r.bottom - 24).0;
            ReleaseDC(None, dc);
            if c != CLR_INVALID { self.bg = [c & 255, c >> 8 & 255, c >> 16 & 255].map(|x| x as f32 / 255.) }
        }
    }
    pub fn show(&mut self, tab: usize, r: RECT) -> Result<()> {
        if self.visible && r == self.rect && tab == self.tab { return Ok(()) }
        unsafe {
            if !self.visible { self.sample(r); }
            if !self.visible || tab != self.tab {
                (self.base.scroll, self.hover, self.tab, self.dialog, self.menu, self.edit, self.filter) = (0., None, tab, None, None, None, 0);
                self.search.clear();
                NOTE.lock().unwrap().clear();
            }
            let mut o = RECT::default();
            GetWindowRect(self.owner, &mut o)?;
            (self.offset, self.rect) = ((r.left - o.left, r.top - o.top), r);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            self.scale = GetDpiForWindow(self.owner) as f32 / 96.;
            // Discord's settings card has a rounded corner at the bottom right.
            let d = (24. * self.scale) as i32;
            let region = CreateRoundRectRgn(-d, -d, w + 1, h + 1, d, d);
            SetWindowRgn(self.hwnd, Some(region), false);
            SetWindowPos(self.hwnd, None, r.left, r.top, w, h, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOREDRAW)?;
            self.rt = None;
            (self.width, self.view) = (w as f32 / self.scale, h as f32 / self.scale);
            self.build()?;
            self.draw()?;
            if !self.visible { self.visible = true; let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE); let _ = InvalidateRect(Some(self.hwnd), None, false); }
        }
        Ok(())
    }
    pub fn hide(&mut self) { if self.visible { self.visible = false; self.drag = None; self.edit = None; unsafe { let _ = ShowWindow(self.hwnd, SW_HIDE); } } }
    pub fn follow(&mut self) {
        if !self.visible { return }
        let mut o = RECT::default();
        unsafe {
            if GetWindowRect(self.owner, &mut o).is_err() { return }
            let (x, y) = (o.left + self.offset.0, o.top + self.offset.1);
            if (x, y) == (self.rect.left, self.rect.top) { return }
            self.rect = RECT { left: x, top: y, right: x + self.rect.right - self.rect.left, bottom: y + self.rect.bottom - self.rect.top };
            let _ = SetWindowPos(self.hwnd, None, x, y, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
        }
    }

    /// `lines` 0 wraps freely, 1 never wraps; more than that ends in an ellipsis.
    fn text(&self, t: &str, size: f32, weight: i32, w: f32, lines: u32) -> Result<(IDWriteTextLayout, f32, f32)> {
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

    fn build(&mut self) -> Result<()> {
        let s = self.app.s();
        let cw = 740f32.min(self.width - 48.);
        let mut b = Build { page: self, s: &s, x: (self.width - cw) / 2., y: 24., w: cw, items: vec![] };
        b.tab(self.tab)?;
        let (items, y) = (b.items, b.y);
        self.base = Layer { items, height: y + 32., scroll: self.base.scroll, x: 0., y: 0., w: self.width, view: self.view };
        self.base.scroll = self.base.scroll.clamp(0., self.base.end());
        if let Some((id, old)) = self.dialog.take() {
            let w = 600f32.min(self.width - 48.);
            let mut b = Build { page: self, s: &s, x: 24., y: 24., w: w - 48., items: vec![] };
            b.dialog(info(id).unwrap())?;
            let (items, h) = (b.items, b.y + 24.);
            let view = h.min(self.view - 48.);
            let mut l = Layer { items, height: h, scroll: old.scroll, x: (self.width - w) / 2., y: (self.view - view) / 2., w, view };
            l.scroll = l.scroll.clamp(0., l.end());
            self.dialog = Some((id, l));
        }
        if let Some((Act::Choose(_) | Act::FilterMenu, _)) = &self.menu { self.menu = None }
        Ok(())
    }
    /// Opens a dropdown under the item that was clicked.
    fn drop_down(&mut self, a: Act) -> Result<()> {
        let s = self.app.s();
        let (names, now): (Vec<&str>, usize) = match a {
            Act::FilterMenu => (FILTERS.into(), self.filter),
            Act::Choose(id) => match OPTIONS.iter().find(|o| o.id == id).map(|o| o.kind) { Some(Kind::Choice(c)) => (c.iter().map(|c| c.1).collect(), { let v = s.text(id); c.iter().position(|c| c.0 == v).unwrap_or(usize::MAX) }), _ => return Ok(()) },
            _ => return Ok(()),
        };
        let l = self.dialog.as_ref().map_or(&self.base, |d| &d.1);
        let Some(i) = l.items.iter().find(|i| i.act == Some(a)) else { return Ok(()) };
        let (x, top, w) = (l.x + i.x, l.y + i.y - l.scroll, i.w);
        let h = names.len() as f32 * 40. + 8.;
        let y = if top + i.h + 4. + h > self.view { (top - h - 4.).max(4.) } else { top + i.h + 4. };
        let mut items = vec![];
        for (n, t) in names.iter().enumerate() {
            let (t, _, th) = self.text(t, 16., 400, w - 32., 1)?;
            items.push(Item { shape: Shape::Entry(n == now), act: Some(Act::Pick(n)), layout: None, x: 4., y: 4. + n as f32 * 40., w: w - 8., h: 40., dim: false });
            items.push(Item { shape: Shape::Text(Ink::Text), act: None, layout: Some(t), x: 14., y: 4. + n as f32 * 40. + (40. - th) / 2., w: w - 28., h: th, dim: false });
        }
        self.menu = Some((a, Layer { items, height: h, scroll: 0., x, y, w, view: h }));
        Ok(())
    }

    fn draw(&mut self) -> Result<()> {
        unsafe {
            if self.rt.is_none() {
                let mut c = RECT::default();
                GetClientRect(self.hwnd, &mut c)?;
                let d = 96. * self.scale;
                let p = D2D1_RENDER_TARGET_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_UNKNOWN, alphaMode: D2D1_ALPHA_MODE_UNKNOWN }, dpiX: d, dpiY: d, ..Default::default() };
                let h = D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd: self.hwnd, pixelSize: D2D_SIZE_U { width: c.right as u32, height: c.bottom as u32 }, presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY };
                self.rt = Some(self.d2.CreateHwndRenderTarget(&p, &h)?);
            }
            let rt = self.rt.clone().unwrap();
            rt.BeginDraw();
            rt.Clear(Some(&col(self.bg, 1.)));
            self.layer(&rt, &self.base)?;
            if let Some((_, l)) = &self.dialog {
                rt.FillRectangle(&rect(0., 0., self.width, self.view), &rt.CreateSolidColorBrush(&col([0.; 3], 0.7), None)?);
                self.panel(&rt, l, 0.03)?;
                self.layer(&rt, l)?;
            }
            if let Some((_, l)) = &self.menu { self.panel(&rt, l, 0.055)?; self.layer(&rt, l)?; }
            // A lost graphics device is recreated on the next paint.
            if rt.EndDraw(None, None).is_err() { self.rt = None }
            Ok(())
        }
    }
    fn light(&self) -> bool { self.bg.iter().sum::<f32>() > 1.5 }
    /// The background of something that lies on top: a little lighter than the page.
    fn raised(&self, by: f32) -> [f32; 3] { if self.light() { [1.; 3] } else { self.bg.map(|c| c + by) } }
    unsafe fn panel(&self, rt: &ID2D1HwndRenderTarget, l: &Layer, by: f32) -> Result<()> {
        let ink = if self.light() { [0.; 3] } else { [1.; 3] };
        let r = round(l.x + 0.5, l.y + 0.5, l.w - 1., l.view - 1., 8.);
        unsafe {
            rt.FillRoundedRectangle(&r, &rt.CreateSolidColorBrush(&col(self.raised(by), 1.), None)?);
            rt.DrawRoundedRectangle(&r, &rt.CreateSolidColorBrush(&col(ink, 0.12), None)?, 1., None);
        }
        Ok(())
    }
    unsafe fn layer(&self, rt: &ID2D1HwndRenderTarget, l: &Layer) -> Result<()> {
        unsafe {
            let light = self.light();
            let ink = if light { [0.16, 0.16, 0.19] } else { [0.94, 0.94, 0.95] };
            let brush = |c: [f32; 3], a: f32| rt.CreateSolidColorBrush(&col(c, a), None);
            let (blurple, link) = ([0.345, 0.396, 0.949], if light { [0., 0.4, 0.85] } else { [0.48, 0.66, 1.] });
            rt.PushAxisAlignedClip(&rect(l.x, l.y, l.w, l.view), D2D1_ANTIALIAS_MODE_ALIASED);
            for i in &l.items {
                let (x, y) = (l.x + i.x, l.y + i.y - l.scroll);
                if y + i.h < l.y || y > l.y + l.view { continue }
                let on = i.act.is_some() && i.act == self.hover;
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
                    Shape::Entry(now) => if now || on { rt.FillRoundedRectangle(&round(x, y, i.w, i.h, 4.), &brush(ink, if now { 0.12 } else { 0.07 })?) },
                    Shape::Select | Shape::Field(_) => {
                        let edit = self.edit.as_ref().filter(|e| i.shape == Shape::Field(e.key));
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

    fn top(&mut self) -> &mut Layer { if let Some(m) = &mut self.menu { &mut m.1 } else if let Some(d) = &mut self.dialog { &mut d.1 } else { &mut self.base } }
    fn hit(&mut self, x: f32, y: f32) -> Option<Act> {
        let l = self.top();
        if x < l.x || x > l.x + l.w || y < l.y || y > l.y + l.view { return None }
        let (x, y) = (x - l.x, y - l.y + l.scroll);
        l.items.iter().rev().filter(|i| i.act.is_some()).find(|i| i.has(x, y)).and_then(|i| i.act)
    }
    fn change(&mut self, f: impl FnOnce(&mut Settings)) { let mut s = self.app.settings.write().unwrap(); f(&mut s); s.save(); }
    fn act(&mut self, a: Act, x: f32) {
        if a != Act::CopyReport { if let Act::Edit(k) = a { return self.focus(k, x) } }
        self.edit = None;
        match a {
            Act::Plugin(p) => self.change(|s| { let on = s.plugins.get(p) == Some(true); s.plugins.set(p, !on) }),
            Act::Option(o) => self.change(|s| { let on = s.option(o); s.set_option(o, !on) }),
            Act::OpenFile => crate::win::open(&crate::settings::dir().join("settings.toml").display().to_string()),
            Act::OpenFolder => crate::win::open(&crate::settings::dir().display().to_string()),
            Act::Source => crate::win::open(env!("CARGO_PKG_REPOSITORY")),
            Act::Website(n) => crate::win::open(&format!("https://vencord.dev/plugins/{n}")),
            Act::Export | Act::Import => transfer(self.app.clone(), self.owner, self.hwnd, a == Act::Export),
            Act::CopyReport => {
                let (version, report) = self.app.report.read().unwrap().clone();
                let lines: Vec<String> = report.iter().map(|(w, r)| match r { Ok(n) => format!("{w}: {n}"), Err(e) => format!("{w}: missing ({e})") }).collect();
                crate::win::copy(&format!("cutecord {} on Discord {version}\n{}", env!("CARGO_PKG_VERSION"), lines.join("\n")));
            }
            Act::Restart => { self.hide(); self.app.restart.store(true, Ordering::Relaxed) }
            Act::Details(p) => self.dialog = Some((p, Layer::default())),
            Act::Close => { self.dialog = None; self.done() }
            Act::Choose(_) | Act::FilterMenu => { let _ = self.drop_down(a); return }
            Act::Pick(n) => match self.menu.take() {
                Some((Act::FilterMenu, _)) => self.filter = n,
                Some((Act::Choose(id), _)) => if let Some(Kind::Choice(c)) = OPTIONS.iter().find(|o| o.id == id).map(|o| o.kind) { self.change(|s| s.set_text(id, c[n].0)) },
                _ => {}
            },
            Act::AddRule => self.change(|s| s.text_replace.push(Rule::default())),
            Act::DropRule(n) => self.change(|s| if n < s.text_replace.len() { s.text_replace.remove(n); }),
            Act::RuleRegex(n) => self.change(|s| if let Some(r) = s.text_replace.get_mut(n) { r.regex = !r.regex }),
            Act::AddLine => self.change(|s| s.loading_quotes.push(String::new())),
            Act::DropLine(n) => self.change(|s| if n < s.loading_quotes.len() { s.loading_quotes.remove(n); }),
            Act::Edit(_) => {}
        }
        let _ = self.build();
        // Something new at the end should be on screen.
        if matches!(a, Act::AddRule | Act::AddLine) { let l = self.top(); l.scroll = l.end(); }
    }

    fn stored(&self, k: Key) -> String {
        let s = self.app.s();
        match k {
            Key::Search => self.search.clone(),
            Key::Option(o) => s.text(o),
            Key::Rule(n, f) => s.text_replace.get(n).map(|r| match f { 0 => &r.find, 1 => &r.replace, _ => &r.only_if_includes }.clone()).unwrap_or_default(),
            Key::Line(n) => s.loading_quotes.get(n).cloned().unwrap_or_default(),
        }
    }
    fn store(&mut self) {
        let Some(e) = &self.edit else { return };
        let (k, t) = (e.key, String::from_utf16_lossy(&e.text));
        match k {
            Key::Search => { self.search = t; self.base.scroll = 0.; let _ = self.build(); }
            Key::Option(o) => self.change(|s| s.set_text(o, &t)),
            Key::Rule(n, f) => self.change(|s| if let Some(r) = s.text_replace.get_mut(n) { *match f { 0 => &mut r.find, 1 => &mut r.replace, _ => &mut r.only_if_includes } = t }),
            Key::Line(n) => self.change(|s| if let Some(l) = s.loading_quotes.get_mut(n) { *l = t }),
        }
    }
    /// Starts typing in a field, at the clicked place.
    fn focus(&mut self, k: Key, x: f32) {
        if self.edit.as_ref().is_none_or(|e| e.key != k) {
            if self.edit.take().is_some() { let _ = self.build(); }
            let text = wide(&self.stored(k));
            self.edit = Some(Edit { key: k, at: text.len(), from: text.len(), text, shift: 0. });
            // The page never takes the keyboard on its own, only for typing.
            if std::env::var_os("CUTECORD_SANDBOX").is_none() { unsafe { let _ = SetForegroundWindow(self.hwnd); let _ = SetFocus(Some(self.hwnd)); } }
        }
        let l = self.top();
        let Some(left) = l.items.iter().find(|i| i.shape == Shape::Field(k)).map(|i| l.x + i.x + 12.) else { return };
        let e = self.edit.as_ref().unwrap();
        if let Ok((t, ..)) = self.text(&String::from_utf16_lossy(&e.text), 16., 400, 1e5, 1) {
            let (mut trail, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
            unsafe { let _ = t.HitTestPoint(x - left + e.shift, 5., &mut trail, &mut inside, &mut m); }
            let at = (m.textPosition as usize + if trail.as_bool() { m.length as usize } else { 0 }).min(e.text.len());
            let e = self.edit.as_mut().unwrap();
            (e.at, e.from) = (at, at);
        }
    }
    fn done(&mut self) { if self.edit.take().is_some() { let _ = self.build(); } unsafe { if GetForegroundWindow() == self.hwnd { let _ = SetForegroundWindow(self.owner); } } }
    /// Keeps the cursor inside the field.
    fn reveal(&mut self) {
        let Some(e) = &self.edit else { return };
        let (k, at, text) = (e.key, e.at, String::from_utf16_lossy(&e.text));
        let w = self.top().items.iter().find(|i| i.shape == Shape::Field(k)).map_or(100., |i| i.w - 24.);
        if let Ok((t, ..)) = self.text(&text, 16., 400, 1e5, 1) {
            let (mut px, mut py, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
            unsafe { let _ = t.HitTestTextPosition(at as u32, false, &mut px, &mut py, &mut m); }
            let e = self.edit.as_mut().unwrap();
            e.shift = e.shift.clamp((px - w).max(0.), px.max(0.));
        }
    }
    fn char(&mut self, c: u16) {
        let Some(e) = &mut self.edit else { return };
        if c < 32 || c == 127 { return }
        e.put(&[c]);
        self.store();
    }
    fn key(&mut self, k: VIRTUAL_KEY) -> bool {
        let (ctrl, shift) = unsafe { (GetKeyState(VK_CONTROL.0 as i32) < 0, GetKeyState(VK_SHIFT.0 as i32) < 0) };
        if k == VK_ESCAPE {
            if self.menu.take().is_none() && self.edit.is_none() { self.dialog = None }
            self.done();
            return true;
        }
        let Some(e) = &mut self.edit else { return false };
        let mut to = None;
        match k {
            VK_LEFT => to = Some(if e.at != e.from && !shift { e.span().0 } else { e.step(false) }),
            VK_RIGHT => to = Some(if e.at != e.from && !shift { e.span().1 } else { e.step(true) }),
            VK_HOME => to = Some(0),
            VK_END => to = Some(e.text.len()),
            VK_BACK | VK_DELETE => { if e.at == e.from { e.from = e.step(k == VK_DELETE) } e.put(&[]); self.store() }
            VK_RETURN | VK_TAB => self.done(),
            VK_A if ctrl => (e.from, e.at) = (0, e.text.len()),
            VK_C | VK_X if ctrl => { let (a, b) = e.span(); if a != b { crate::win::copy(&String::from_utf16_lossy(&e.text[a..b])); if k == VK_X { e.put(&[]); self.store() } } }
            VK_V if ctrl => if let Some(t) = crate::win::paste() { e.put(&wide(&t.replace(['\r', '\n'], " "))); self.store() },
            _ => return false,
        }
        if let (Some(t), Some(e)) = (to, &mut self.edit) { e.at = t; if !shift { e.from = t } }
        true
    }

    fn event(&mut self, m: u32, wp: WPARAM, lp: LPARAM) -> bool {
        let (x, y) = ((lp.0 & 0xffff) as i16 as f32 / self.scale, (lp.0 >> 16 & 0xffff) as i16 as f32 / self.scale);
        match m {
            WM_PAINT => unsafe { let _ = ValidateRect(Some(self.hwnd), None); },
            REFRESH => { let _ = self.build(); }
            WM_MOUSEWHEEL => { self.menu = None; let l = self.top(); l.scroll = (l.scroll - (wp.0 >> 16 & 0xffff) as i16 as f32 / 120. * 100.).clamp(0., l.end()); }
            WM_LBUTTONDOWN => {
                let l = self.top();
                if l.thumb().is_some() && x > l.x + l.w - 16. && x <= l.x + l.w { self.drag = Some((y, l.scroll)); unsafe { SetCapture(self.hwnd); } }
                else if let Some(a) = self.hit(x, y) { self.act(a, x); self.reveal() }
                else if self.menu.take().is_none() {
                    // Next to the dialog closes it.
                    if self.dialog.as_ref().is_some_and(|(_, l)| x < l.x || x > l.x + l.w || y < l.y || y > l.y + l.view) { self.dialog = None }
                    self.done();
                }
            }
            WM_MOUSEMOVE => if let Some((y0, s0)) = self.drag {
                let l = self.top();
                if let Some((_, h)) = l.thumb() { l.scroll = (s0 + (y - y0) * l.end() / (l.view - 8. - h).max(1.)).clamp(0., l.end()) }
            } else {
                let h = self.hit(x, y);
                unsafe { SetCursor(LoadCursorW(None, match h { Some(Act::Edit(_)) => IDC_IBEAM, Some(_) => IDC_HAND, None => IDC_ARROW }).ok()); }
                if h == self.hover { return true }
                self.hover = h;
            },
            WM_LBUTTONUP => { if self.drag.take().is_some() { unsafe { let _ = ReleaseCapture(); } } return true }
            WM_CHAR => { self.char(wp.0 as u16); self.reveal() }
            WM_KEYDOWN => { if !self.key(VIRTUAL_KEY(wp.0 as u16)) { return true } self.reveal() }
            WM_KILLFOCUS => if self.edit.take().is_some() { let _ = self.build(); },
            _ => return false,
        }
        let _ = self.draw();
        true
    }
}

/// Lays out one page or dialog from top to bottom.
struct Build<'a> { page: &'a Page, s: &'a Settings, x: f32, y: f32, w: f32, items: Vec<Item> }
impl Build<'_> {
    fn add(&mut self, shape: Shape, act: Option<Act>, layout: Option<IDWriteTextLayout>, x: f32, y: f32, w: f32, h: f32) -> &mut Item {
        self.items.push(Item { shape, act, layout, x, y, w, h, dim: false });
        self.items.last_mut().unwrap()
    }
    fn text(&mut self, t: &str, size: f32, weight: i32, ink: Ink, gap: f32) -> Result<()> {
        let (l, _, h) = self.page.text(t, size, weight, self.w, 0)?;
        self.add(Shape::Text(ink), None, Some(l), self.x, self.y, self.w, h);
        self.y += h + gap;
        Ok(())
    }
    fn heading(&mut self, t: &str) -> Result<()> { self.text(t, 20., 600, Ink::Text, 12.) }
    fn icon(&mut self, g: &str, a: Act, x: f32, y: f32) -> Result<()> { let (l, ..) = self.page.text(g, -17., 400, 24., 1)?; self.add(Shape::Icon, Some(a), Some(l), x, y, 24., 24.); Ok(()) }
    fn button(&mut self, t: &str, a: Act, main: bool, x: f32, y: f32) -> Result<f32> {
        let (l, w, _) = self.page.text(t, 14., 500, 400., 1)?;
        self.add(Shape::Button(main), Some(a), Some(l), x, y, w + 32., 36.);
        Ok(w + 32.)
    }
    fn buttons(&mut self, b: &[(&str, Act)]) -> Result<()> {
        let mut x = self.x;
        for (t, a) in b { x += self.button(t, *a, false, x, self.y)? + 8.; if x > self.x + self.w - 150. { (x, self.y) = (self.x, self.y + 44.) } }
        if x > self.x { self.y += 36. }
        self.y += 24.;
        Ok(())
    }
    fn field(&mut self, k: Key, hint: &str, x: f32, w: f32) -> Result<()> {
        let v = self.page.stored(k);
        let (l, ..) = self.page.text(if v.is_empty() { hint } else { &v }, 16., 400, w - 24., 1)?;
        let y = self.y;
        self.add(Shape::Field(k), Some(Act::Edit(k)), Some(l), x, y, w, 40.).dim = v.is_empty();
        Ok(())
    }
    fn select(&mut self, a: Act, now: &str, x: f32, w: f32) -> Result<()> {
        let (l, ..) = self.page.text(now, 16., 400, w - 48., 1)?;
        let y = self.y;
        self.add(Shape::Select, Some(a), Some(l), x, y, w, 40.);
        self.icon(DOWN, a, x + w - 34., y + 8.)
    }
    /// A name, what it does, and a switch.
    fn toggle(&mut self, act: Act, on: bool, name: &str, about: &str) -> Result<()> {
        let tw = self.w - 64.;
        let ((l, _, h1), (d, _, h2)) = (self.page.text(name, 16., 500, tw, 0)?, self.page.text(about, 14., 400, tw, 0)?);
        let (x, y, h) = (self.x, self.y, h1 + 2. + h2);
        self.add(Shape::Text(Ink::Text), None, Some(l), x, y, tw, h1);
        self.add(Shape::Text(Ink::Muted), None, Some(d), x, y + h1 + 2., tw, h2);
        self.add(Shape::Switch(on), Some(act), None, x + self.w - 44., y + (h - 24.) / 2., 44., 24.);
        self.y += h + 20.;
        Ok(())
    }
    /// A box around everything `f` adds.
    fn card(&mut self, shape: Shape, f: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let (n, y) = (self.items.len(), self.y);
        self.items.push(Item { shape, act: None, layout: None, x: self.x, y, w: self.w, h: 0., dim: false });
        (self.x, self.y, self.w) = (self.x + 16., self.y + 16., self.w - 32.);
        f(self)?;
        (self.x, self.y, self.w) = (self.x - 16., self.y + 16., self.w + 32.);
        self.items[n].h = self.y - y;
        Ok(())
    }

    fn tab(&mut self, tab: usize) -> Result<()> {
        let (version, report) = self.page.app.report.read().unwrap().clone();
        let restart = self.page.app.started.read().unwrap().as_ref().is_some_and(|then| self.s.needs_restart(then));
        match tab {
            0 => {
                if restart { self.restart()? }
                self.heading("Quick Actions")?;
                self.card(Shape::Card, |b| { b.buttons(&[("Relaunch Discord", Act::Restart), ("Open Settings File", Act::OpenFile), ("Open Settings Folder", Act::OpenFolder), ("View Source Code", Act::Source)])?; b.y -= 24.; Ok(()) })?;
                self.y += 24.;
                self.heading("Settings")?;
                self.text("Hint: every plugin is on the Plugins page. These are about the client itself.", 14., 400, Ink::Muted, 16.)?;
                for p in PLUGINS.iter().filter(|p| p.tags.contains(&CLIENT)) { self.toggle(Act::Plugin(p.id), self.s.plugins.get(p.id) == Some(true), p.name, p.about)? }
                self.add(Shape::Line, None, None, self.x, self.y, self.w, 1.);
                self.y += 16.;
                self.text(&format!("cutecord {} on Discord {version}", env!("CARGO_PKG_VERSION")), 12., 400, Ink::Muted, 0.)?;
            }
            1 => {
                if restart { self.restart()? } else {
                    self.card(Shape::Card, |b| {
                        b.text("Plugin Management", 16., 600, Ink::Text, 6.)?;
                        b.text("Press the cog wheel or info icon to get more info on a plugin", 14., 400, Ink::Muted, 2.)?;
                        b.text("Plugins with a cog wheel have settings you can modify!", 14., 400, Ink::Muted, 0.)
                    })?;
                }
                self.y += 24.;
                self.heading("Filters")?;
                let half = (self.w - 10.) / 2.;
                self.field(Key::Search, "Search for a plugin...", self.x, half)?;
                self.icon(FIND, Act::Edit(Key::Search), self.x + half - 34., self.y + 8.)?;
                self.select(Act::FilterMenu, FILTERS[self.page.filter], self.x + half + 10., half)?;
                self.y += 40. + 24.;
                self.heading("Plugins")?;
                self.grid()?;
            }
            2 => {
                self.heading("Backup & Restore")?;
                self.card(Shape::Warning, |b| {
                    b.text("Warning", 16., 600, Ink::Text, 4.)?;
                    b.text("Importing a settings file will overwrite your current settings.", 14., 400, Ink::Text, 0.)
                })?;
                self.y += 16.;
                self.text("You can import and export your cutecord settings as a TOML file. This allows you to easily transfer your settings to another device, or recover your settings after reinstalling.", 14., 400, Ink::Muted, 12.)?;
                self.text("Settings Export contains: your plugins, their options, TextReplace rules and loading quotes. Your login and saved messages are never part of it.", 14., 400, Ink::Muted, 16.)?;
                self.buttons(&[("Import Settings", Act::Import), ("Export Settings", Act::Export)])?;
                let note = NOTE.lock().unwrap().clone();
                if !note.is_empty() { self.text(&note, 14., 500, Ink::Text, 8.)?; }
            }
            _ => {
                self.heading("Patch Helper")?;
                self.text(&format!("What cutecord looked for in Discord {version} when it started. If an update moves something, it's listed as missing here, and everything else keeps working."), 14., 400, Ink::Muted, 16.)?;
                self.buttons(&[("Copy Report", Act::CopyReport)])?;
                self.card(Shape::Card, |b| {
                    for (n, (what, r)) in report.iter().enumerate() {
                        if n > 0 { b.add(Shape::Line, None, None, b.x, b.y, b.w, 1.); b.y += 12.; }
                        b.text(what, 16., 500, Ink::Text, 2.)?;
                        b.text(&match r { Ok(1) => "Found, 1 change".into(), Ok(n) => format!("Found, {n} changes"), Err(e) => format!("Missing: {e}") }, 14., 400, Ink::Muted, 12.)?;
                    }
                    b.y -= 12.;
                    Ok(())
                })?;
            }
        }
        Ok(())
    }
    fn restart(&mut self) -> Result<()> {
        self.card(Shape::Warning, |b| {
            b.text("Restart required!", 16., 600, Ink::Text, 6.)?;
            b.text("Restart now to apply new plugins and their settings", 14., 400, Ink::Text, 12.)?;
            b.button("Restart", Act::Restart, true, b.x, b.y)?;
            b.y += 36.;
            Ok(())
        })?;
        self.y += if self.page.tab == 0 { 24. } else { 0. };
        Ok(())
    }
    fn grid(&mut self) -> Result<()> {
        const GAP: f32 = 16.;
        const HIGH: f32 = 96.;
        let find = self.page.search.trim().to_lowercase();
        let list: Vec<&Info> = PLUGINS.iter().filter(|p| !p.tags.contains(&CLIENT) && match self.page.filter { 1 => self.s.plugins.get(p.id) == Some(true), 2 => self.s.plugins.get(p.id) == Some(false), _ => true })
            .filter(|p| find.is_empty() || p.name.to_lowercase().contains(&find.replace(' ', "")) || p.about.to_lowercase().contains(&find) || p.tags.iter().any(|t| t.to_lowercase().contains(&find))).collect();
        if list.is_empty() { return self.text("No plugins meet the search criteria.", 16., 400, Ink::Muted, 0.) }
        let n = ((self.w + GAP) / (250. + GAP)).floor().max(1.);
        let w = (self.w - GAP * (n - 1.)) / n;
        for (i, p) in list.iter().enumerate() {
            let (x, y) = (self.x + (i % n as usize) as f32 * (w + GAP), self.y + (i / n as usize) as f32 * (HIGH + GAP));
            self.add(Shape::Card, Some(Act::Details(p.id)), None, x, y, w, HIGH);
            let (l, _, h) = self.page.text(p.name, 16., 700, w - 24. - 80., 1)?;
            self.add(Shape::Text(Ink::Text), None, Some(l), x + 12., y + 12. + (24. - h) / 2., w - 104., h);
            self.icon(if OPTIONS.iter().any(|o| o.plugin == p.id) { COG } else { INFO }, Act::Details(p.id), x + w - 12. - 40. - 32., y + 12.)?;
            self.add(Shape::Switch(self.s.plugins.get(p.id) == Some(true)), Some(Act::Plugin(p.id)), None, x + w - 52., y + 13., 40., 22.);
            let (l, _, h) = self.page.text(p.about, 14., 400, w - 24., 2)?;
            self.add(Shape::Text(Ink::Muted), None, Some(l), x + 12., y + 46., w - 24., h.min(38.));
        }
        self.y += list.len().div_ceil(n as usize) as f32 * (HIGH + GAP) - GAP;
        Ok(())
    }

    fn dialog(&mut self, p: &'static Info) -> Result<()> {
        let (l, _, h) = self.page.text(p.name, 20., 700, self.w - 40., 1)?;
        self.add(Shape::Text(Ink::Text), None, Some(l), self.x, self.y, self.w - 40., h);
        self.icon(CLOSE, Act::Close, self.x + self.w - 24., self.y)?;
        self.y += h + 8.;
        self.text(p.about, 16., 400, Ink::Muted, 12.)?;
        let mut x = self.x;
        for t in p.tags {
            let (l, w, _) = self.page.text(t, 12., 500, 200., 1)?;
            self.add(Shape::Chip, None, Some(l), x, self.y, w + 16., 22.);
            x += w + 24.;
        }
        self.y += 22. + 20.;
        if !matches!(p.name, "PhoenixAccess" | "DisableHardwareAcceleration") {
            let (l, w, h) = self.page.text("View more info", 14., 500, 200., 1)?;
            self.add(Shape::Text(Ink::Link), Some(Act::Website(p.name)), Some(l), self.x, self.y, w, h);
            self.y += h + 20.;
        }
        self.toggle(Act::Plugin(p.id), self.s.plugins.get(p.id) == Some(true), "Enabled", if p.restart { "Changes take effect after a restart" } else { "Changes take effect right away" })?;
        self.add(Shape::Line, None, None, self.x, self.y, self.w, 1.);
        self.y += 20.;
        self.heading("Settings")?;
        let options: Vec<_> = OPTIONS.iter().filter(|o| o.plugin == p.id).collect();
        if options.is_empty() { return self.text("There are no settings for this plugin.", 16., 400, Ink::Muted, 0.) }
        for o in options {
            if o.kind == Kind::Switch { self.toggle(Act::Option(o.id), self.s.option(o.id), o.name, o.about)?; continue }
            self.text(o.name, 16., 500, Ink::Text, 2.)?;
            self.text(o.about, 14., 400, Ink::Muted, 8.)?;
            match o.kind {
                Kind::Choice(c) => { let v = self.s.text(o.id); let now = c.iter().find(|c| c.0 == v).map_or(v.as_str(), |c| c.1).to_string(); self.select(Act::Choose(o.id), &now, self.x, self.w)?; self.y += 40. + 20. }
                Kind::Ids => { self.field(Key::Option(o.id), "Enter a value", self.x, self.w)?; self.y += 40. + 20. }
                Kind::Lines => {
                    for n in 0..self.s.loading_quotes.len() {
                        self.field(Key::Line(n), "Quote", self.x, self.w - 36.)?;
                        self.icon(TRASH, Act::DropLine(n), self.x + self.w - 26., self.y + 8.)?;
                        self.y += 48.;
                    }
                    self.button("Add Quote", Act::AddLine, true, self.x, self.y)?;
                    self.y += 36. + 20.;
                }
                Kind::Rules => {
                    let w = (self.w - 36. - 16.) / 3.;
                    for (n, r) in self.s.text_replace.iter().enumerate() {
                        for (f, hint) in ["Find", "Replace", "Only if includes"].iter().enumerate() { self.field(Key::Rule(n, f as u8), hint, self.x + f as f32 * (w + 8.), w)? }
                        self.icon(TRASH, Act::DropRule(n), self.x + self.w - 26., self.y + 8.)?;
                        self.y += 48.;
                        self.toggle(Act::RuleRegex(n), r.regex, "Regex", match r.regex.then(|| regex::Regex::new(&r.find).err()).flatten() { Some(_) => "This regular expression doesn't work", None => "Treat Find as a regular expression" })?;
                    }
                    self.button("Add Rule", Act::AddRule, true, self.x, self.y)?;
                    self.y += 36. + 20.;
                }
                Kind::Switch => {}
            }
        }
        self.y -= 20.;
        Ok(())
    }
}

/// Asks for a file and exports to or imports from it, on its own thread: a dialog must not hold up the page.
fn transfer(app: Arc<App>, owner: HWND, page: HWND, export: bool) {
    let (owner, page) = (owner.0 as isize, page.0 as isize);
    std::thread::spawn(move || unsafe {
        use windows::Win32::{System::Com::*, UI::Shell::{Common::COMDLG_FILTERSPEC, *}};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let pick = || -> Result<std::path::PathBuf> {
            let d: IFileDialog = if export { CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?.cast()? } else { CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?.cast()? };
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("cutecord settings"), pszSpec: w!("*.toml") }])?;
            d.SetDefaultExtension(w!("toml"))?;
            if export { d.SetFileName(w!("cutecord-settings.toml"))? }
            d.Show(Some(HWND(owner as _)))?;
            let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let p = name.to_string().map(Into::into);
            CoTaskMemFree(Some(name.0 as _));
            Ok(p?)
        };
        // Cancelled.
        let Ok(path) = pick() else { return };
        let done = if export {
            toml::to_string_pretty(&app.s()).map_err(anyhow::Error::from).and_then(|t| Ok(std::fs::write(&path, t)?)).map(|_| format!("Exported to {}", path.display()))
        } else {
            std::fs::read_to_string(&path).map_err(anyhow::Error::from).and_then(|t| Settings::import(&t)).map(|new| { let mut s = app.settings.write().unwrap(); *s = new; s.save(); "Imported. Some plugins need a restart.".to_string() })
        };
        *NOTE.lock().unwrap() = done.unwrap_or_else(|e| format!("That didn't work: {e:#}"));
        let _ = PostMessageW(Some(HWND(page as _)), REFRESH, WPARAM(0), LPARAM(0));
    });
}

extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR => return LRESULT(1),
        _ => {}
    }
    if with(|p| p.event(m, w, l)) == Some(true) { return LRESULT(0) }
    unsafe { DefWindowProcW(h, m, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Draws every page off-screen, without Discord: `CUTECORD_TEST_SHOTS=folder cargo test pages`.
    #[test]
    fn pages_draw() {
        let Some(out) = std::env::var_os("CUTECORD_TEST_SHOTS") else { return };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _in = rt.enter();
        let app = crate::proxy::App::new(Settings::default(), 1).unwrap();
        if let Some(p) = std::env::var_os("CUTECORD_TEST_EXE").and_then(|e| crate::scan::Pe::open(std::path::Path::new(&e)).ok()) { *app.fonts.write().unwrap() = p.fonts("gg sans").iter().map(|(a, n)| p.bytes(*a, *n).unwrap().to_vec()).collect() }
        *app.started.write().unwrap() = Some(Settings::default());
        *app.report.write().unwrap() = ("2.0.101989".into(), vec![("Connection".into(), Ok(1)), ("Settings section".into(), Ok(12)), ("DisableCallIdle".into(), Err("call idle: found 0 checks".into()))]);
        unsafe {
            let owner = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("test"), WS_POPUP, -9000, 100, 1000, 700, None, None, None, None).unwrap();
            create(app, owner).unwrap();
            type Step = fn(&mut Page);
            let steps: &[(&str, usize, Step)] = &[("main", 0, |_| {}), ("plugins", 1, |_| {}), ("backup", 2, |_| NOTE.lock().unwrap().clear()), ("patches", 3, |_| {}),
                ("dialog", 1, |p| p.act(Act::Details("message_logger"), 0.)), ("choice", 1, |p| { p.act(Act::Details("show_me_your_name"), 0.); p.act(Act::Choose("name_format"), 0.) }),
                ("rules", 1, |p| { p.act(Act::Close, 0.); p.act(Act::Details("text_replace"), 0.); p.app.settings.write().unwrap().text_replace = vec![Rule { find: "teh".into(), replace: "the".into(), ..Default::default() }]; p.build().unwrap(); }),
                ("restart", 1, |p| { p.act(Act::Close, 0.); p.app.settings.write().unwrap().plugins.volume_booster = false; p.build().unwrap(); }),
                ("filter", 1, |p| p.act(Act::FilterMenu, 0.)), ("search", 1, |p| { p.menu = None; p.edit = Some(Edit { key: Key::Search, text: wide("voice"), at: 5, from: 2, shift: 0. }); p.store() })];
            const W: i32 = 990;
            const H: i32 = 800;
            for (name, tab, step) in steps {
                with(|p| { p.show(*tab, RECT { left: -9000, top: 100, right: -9000 + W, bottom: 100 + H }).unwrap(); step(p); p.draw().unwrap() }).unwrap();
                let (dc, hwnd) = (GetDC(None), with(|p| p.hwnd).unwrap());
                let (mem, bmp) = (CreateCompatibleDC(Some(dc)), CreateCompatibleBitmap(dc, W, H));
                SelectObject(mem, bmp.into());
                #[link(name = "user32")] extern "system" { fn PrintWindow(h: HWND, dc: HDC, flags: u32) -> BOOL; }
                assert!(PrintWindow(hwnd, mem, 2).as_bool());
                let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: W, biHeight: -H, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
                let mut px = vec![0u8; (W * H * 4) as usize];
                GetDIBits(mem, bmp, 0, H as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
                assert!(px.chunks(4).any(|c| c[0] > 200), "page {name} is blank");
                std::fs::write(std::path::Path::new(&out).join(format!("{name}.bgra")), px).unwrap();
            }
            destroy();
        }
    }
}
