//! cutecord's pages inside Discord's own settings.
//!
//! Discord draws the entries in the sidebar (see `sidebar.rs`); this draws the page that belongs to
//! the open one, exactly over the empty settings content, in Discord's colours. It is a normal window
//! owned by Discord's, on cutecord's side.
use crate::{proxy::App, settings::{Settings, OPTIONS, PLUGINS}};
use std::{cell::RefCell, sync::{atomic::Ordering, Arc}};
use windows::{core::*, Win32::{Foundation::*, Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dxgi::Common::DXGI_FORMAT_UNKNOWN, Gdi::*},
    System::LibraryLoader::GetModuleHandleW, UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*}}};
use windows_numerics::Vector2;

/// Plugins that are about the client itself. They're on the first page, not under Plugins.
const CLIENT: &str = "Client";
/// Posted to the page when something outside of it changed what it shows.
const REFRESH: u32 = WM_APP + 1;

#[derive(Clone, Copy, PartialEq)]
enum Act { Plugin(&'static str), Option(&'static str), OpenFile, OpenFolder, Restart, Export, Import, CopyReport }

enum Kind { Text, Toggle(Act), Button(Act), Line }
struct Item { kind: Kind, layout: Option<IDWriteTextLayout>, sub: Option<IDWriteTextLayout>, x: f32, y: f32, w: f32, h: f32, dim: bool }

pub struct Page {
    app: Arc<App>, hwnd: HWND, owner: HWND, dw: IDWriteFactory, d2: ID2D1Factory, rt: Option<ID2D1HwndRenderTarget>,
    items: Vec<Item>, width: f32, height: f32, view: f32, scroll: f32, bg: [f32; 3], hover: Option<Act>, drag: Option<(f32, f32)>, scale: f32,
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

/// Creates the (hidden) page on the calling thread, which must run a message loop.
pub fn create(app: Arc<App>, owner: HWND) -> Result<()> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("cutecord"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("cutecord"), w!("cutecord settings"), WS_POPUP, 0, 0, 10, 10, Some(owner), None, Some(inst.into()), None)?;
        let page = Page {
            app, hwnd, owner, dw: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?, d2: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?, rt: None,
            items: vec![], width: 0., height: 0., view: 0., scroll: 0., bg: [0.125, 0.125, 0.141], hover: None, drag: None, scale: 1., offset: (0, 0), rect: RECT::default(), visible: false, tab: 0,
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
            if !self.visible || tab != self.tab { (self.scroll, self.hover, self.tab) = (0., None, tab); NOTE.lock().unwrap().clear(); }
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
            self.build(w as f32 / self.scale, h as f32 / self.scale)?;
            self.draw()?;
            if !self.visible { self.visible = true; let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE); let _ = InvalidateRect(Some(self.hwnd), None, false); }
        }
        Ok(())
    }
    pub fn hide(&mut self) { if self.visible { self.visible = false; self.drag = None; unsafe { let _ = ShowWindow(self.hwnd, SW_HIDE); } } }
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

    fn text(&self, t: &str, size: f32, weight: i32, w: f32) -> Result<(IDWriteTextLayout, f32)> {
        unsafe {
            let f = self.dw.CreateTextFormat(w!("Segoe UI Variable Text"), None, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
            let l = self.dw.CreateTextLayout(&t.encode_utf16().collect::<Vec<_>>(), &f, w.max(10.), 10_000.)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, m.height))
        }
    }
    fn build(&mut self, w: f32, view: f32) -> Result<()> {
        let s = self.app.s();
        let cw = 696f32.min(w - 48.);
        let mut b = Build { page: self, s: &s, x: (w - cw) / 2., y: 40., w: cw, items: vec![] };
        let on = PLUGINS.iter().filter(|p| s.plugins.get(p.0) == Some(true)).count();
        let (version, report) = self.app.report.read().unwrap().clone();
        match self.tab {
            0 => {
                b.text("cutecord", 24., 600, false, 6.)?;
                b.text(&format!("Version {} on Discord {version}. {on} of {} plugins are on.", env!("CARGO_PKG_VERSION"), PLUGINS.len()), 14., 400, true, 16.)?;
                b.buttons(&[("Restart Discord", Act::Restart), ("Open settings file", Act::OpenFile), ("Open settings folder", Act::OpenFolder)])?;
                b.heading("Client")?;
                b.plugins(|g| g == CLIENT)?;
            }
            1 => {
                b.text("Plugins", 24., 600, false, 6.)?;
                b.text("Changes apply right away unless a plugin says it needs a restart.", 14., 400, true, 16.)?;
                b.buttons(&[("Restart Discord", Act::Restart)])?;
                let mut groups: Vec<&str> = vec![];
                for p in PLUGINS { if p.2 != CLIENT && !groups.contains(&p.2) { groups.push(p.2) } }
                for g in groups { b.heading(g)?; b.plugins(|x| x == g)?; }
            }
            2 => {
                b.text("Backup & Restore", 24., 600, false, 6.)?;
                b.text("Save your plugins, their options, TextReplace rules and loading quotes to a file, or load them from one. Importing replaces your current settings. Your login and saved messages are never part of it.", 14., 400, true, 16.)?;
                b.buttons(&[("Export settings", Act::Export), ("Import settings", Act::Import)])?;
                let note = NOTE.lock().unwrap().clone();
                if !note.is_empty() { b.text(&note, 14., 500, false, 8.)?; }
            }
            _ => {
                b.text("Patch Helper", 24., 600, false, 6.)?;
                b.text(&format!("What cutecord looked for in Discord {version} when it started. If an update moves something, it's listed as missing here, and everything else keeps working."), 14., 400, true, 16.)?;
                b.buttons(&[("Copy report", Act::CopyReport)])?;
                b.line();
                for (what, r) in &report {
                    b.text(what, 16., 500, false, 2.)?;
                    b.text(&match r { Ok(1) => "Found, 1 change".into(), Ok(n) => format!("Found, {n} changes"), Err(e) => format!("Missing: {e}") }, 14., 400, true, 18.)?;
                }
            }
        }
        let (items, y) = (b.items, b.y);
        (self.items, self.width, self.height, self.view) = (items, w, y + 40., view);
        self.scroll = self.scroll.clamp(0., (self.height - view).max(0.));
        Ok(())
    }
    fn is_on(s: &Settings, a: Act) -> bool { match a { Act::Plugin(p) => s.plugins.get(p) == Some(true), Act::Option(o) => s.option(o), _ => false } }

    fn thumb(&self) -> Option<(f32, f32)> {
        (self.height > self.view).then(|| { let h = (self.view * self.view / self.height).max(40.); (4. + self.scroll / (self.height - self.view) * (self.view - 8. - h), h) })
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
            let light = self.bg.iter().sum::<f32>() > 1.5;
            let ink = if light { [0.16, 0.16, 0.19] } else { [0.94, 0.94, 0.95] };
            let brush = |c: [f32; 3], a: f32| rt.CreateSolidColorBrush(&col(c, a), None);
            let (text, muted, faint, blurple, white) = (brush(ink, 1.)?, brush(ink, 0.64)?, brush(ink, 0.10)?, brush([0.345, 0.396, 0.949], 1.)?, brush([1.; 3], 1.)?);
            let (hover, off) = (brush(ink, 0.17)?, brush(ink, 0.30)?);
            let s = self.app.s();
            rt.BeginDraw();
            rt.Clear(Some(&col(self.bg, 1.)));
            for i in &self.items {
                let y = i.y - self.scroll;
                if y + i.h < 0. || y > self.view { continue }
                let put = |l: &IDWriteTextLayout, x: f32, y: f32, b: &ID2D1SolidColorBrush| rt.DrawTextLayout(Vector2 { X: x, Y: y }, l, b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                match i.kind {
                    Kind::Line => rt.FillRectangle(&rect(i.x, y, i.w, 1.), &faint),
                    Kind::Text => if let Some(l) = &i.layout { put(l, i.x, y, if i.dim { &muted } else { &text }) },
                    Kind::Button(a) => {
                        rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(i.x, y, i.w, i.h), radiusX: 8., radiusY: 8. }, if self.hover == Some(a) { &hover } else { &faint });
                        if let Some(l) = &i.layout { put(l, i.x + 16., y + 8., &text) }
                    }
                    Kind::Toggle(a) => {
                        if let Some(l) = &i.layout {
                            let mut m = DWRITE_TEXT_METRICS::default();
                            l.GetMetrics(&mut m)?;
                            put(l, i.x, y + 10., &text);
                            if let Some(d) = &i.sub { put(d, i.x, y + 12. + m.height, &muted) }
                        }
                        let (on, tx, ty) = (Self::is_on(&s, a), i.x + i.w - 44., y + (i.h - 24.) / 2.);
                        rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(tx, ty, 44., 24.), radiusX: 12., radiusY: 12. }, if on { &blurple } else { &off });
                        rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: if on { tx + 32. } else { tx + 12. }, Y: ty + 12. }, radiusX: 9., radiusY: 9. }, &white);
                    }
                }
            }
            if let Some((y, h)) = self.thumb() { rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(self.width - 12., y, 8., h), radiusX: 4., radiusY: 4. }, &off) }
            // A lost graphics device is recreated on the next paint.
            if rt.EndDraw(None, None).is_err() { self.rt = None }
            Ok(())
        }
    }
    fn hit(&self, x: f32, y: f32) -> Option<Act> {
        let y = y + self.scroll;
        self.items.iter().find_map(|i| match i.kind { Kind::Toggle(a) | Kind::Button(a) if x >= i.x && x <= i.x + i.w && y >= i.y && y < i.y + i.h => Some(a), _ => None })
    }
    fn act(&mut self, a: Act) {
        match a {
            Act::Plugin(_) | Act::Option(_) => {
                { let mut s = self.app.settings.write().unwrap(); let on = !Self::is_on(&s, a); match a { Act::Plugin(p) => s.plugins.set(p, on), Act::Option(o) => s.set_option(o, on), _ => {} } s.save(); }
                let _ = self.build(self.width, self.view);
            }
            Act::OpenFile => crate::win::open(&crate::settings::dir().join("settings.toml")),
            Act::OpenFolder => crate::win::open(&crate::settings::dir()),
            Act::Export | Act::Import => transfer(self.app.clone(), self.owner, self.hwnd, a == Act::Export),
            Act::CopyReport => {
                let (version, report) = self.app.report.read().unwrap().clone();
                let lines: Vec<String> = report.iter().map(|(w, r)| match r { Ok(n) => format!("{w}: {n}"), Err(e) => format!("{w}: missing ({e})") }).collect();
                crate::win::copy(&format!("cutecord {} on Discord {version}\n{}", env!("CARGO_PKG_VERSION"), lines.join("\n")));
            }
            Act::Restart => { self.hide(); self.app.restart.store(true, Ordering::Relaxed) }
        }
    }
    fn scroll_to(&mut self, y: f32) { self.scroll = y.clamp(0., (self.height - self.view).max(0.)); let _ = self.draw(); }
    fn event(&mut self, m: u32, wp: WPARAM, lp: LPARAM) -> bool {
        let (x, y) = ((lp.0 & 0xffff) as i16 as f32 / self.scale, (lp.0 >> 16 & 0xffff) as i16 as f32 / self.scale);
        match m {
            WM_PAINT => { let _ = self.draw(); unsafe { let _ = ValidateRect(Some(self.hwnd), None); } }
            REFRESH => { let _ = self.build(self.width, self.view); let _ = self.draw(); }
            WM_MOUSEWHEEL => self.scroll_to(self.scroll - (wp.0 >> 16 & 0xffff) as i16 as f32 / 120. * 100.),
            WM_LBUTTONDOWN => match self.thumb() {
                Some((_, h)) if x > self.width - 16. => { self.drag = Some((y, self.scroll)); let _ = h; unsafe { SetCapture(self.hwnd); } }
                _ => if let Some(a) = self.hit(x, y) { self.act(a); let _ = self.draw(); },
            },
            WM_MOUSEMOVE => if let (Some((y0, s0)), Some((_, h))) = (self.drag, self.thumb()) {
                self.scroll_to(s0 + (y - y0) * (self.height - self.view) / (self.view - 8. - h).max(1.));
            } else {
                let h = self.hit(x, y);
                unsafe { SetCursor(LoadCursorW(None, if h.is_some() { IDC_HAND } else { IDC_ARROW }).ok()); }
                if h != self.hover { self.hover = h; let _ = self.draw(); }
            },
            WM_LBUTTONUP => if self.drag.take().is_some() { unsafe { let _ = ReleaseCapture(); } },
            _ => return false,
        }
        true
    }
}

/// Lays out one page from top to bottom.
struct Build<'a> { page: &'a Page, s: &'a Settings, x: f32, y: f32, w: f32, items: Vec<Item> }
impl Build<'_> {
    fn text(&mut self, t: &str, size: f32, weight: i32, dim: bool, gap: f32) -> Result<()> {
        let (l, h) = self.page.text(t, size, weight, self.w)?;
        self.items.push(Item { kind: Kind::Text, layout: Some(l), sub: None, x: self.x, y: self.y, w: self.w, h, dim });
        self.y += h + gap;
        Ok(())
    }
    fn line(&mut self) { self.items.push(Item { kind: Kind::Line, layout: None, sub: None, x: self.x, y: self.y, w: self.w, h: 1., dim: true }); self.y += 28.; }
    fn heading(&mut self, t: &str) -> Result<()> { self.line(); self.text(t, 20., 600, false, 12.) }
    fn buttons(&mut self, b: &[(&str, Act)]) -> Result<()> {
        let mut x = self.x;
        for (t, a) in b {
            let (l, _) = self.page.text(t, 14., 500, 300.)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            unsafe { l.GetMetrics(&mut m)? }
            if x > self.x && x + m.width + 32. > self.x + self.w { (x, self.y) = (self.x, self.y + 44.) }
            self.items.push(Item { kind: Kind::Button(*a), layout: Some(l), sub: None, x, y: self.y, w: m.width + 32., h: 36., dim: false });
            x += m.width + 44.;
        }
        self.y += 36. + 28.;
        Ok(())
    }
    fn toggle(&mut self, act: Act, name: &str, desc: &str, indent: f32) -> Result<()> {
        let tw = self.w - 72. - indent;
        let ((l, h1), (d, h2)) = (self.page.text(name, 16., 500, tw)?, self.page.text(desc, 14., 400, tw)?);
        let h = h1 + 2. + h2 + 20.;
        self.items.push(Item { kind: Kind::Toggle(act), layout: Some(l), sub: Some(d), x: self.x + indent, y: self.y, w: self.w - indent, h, dim: false });
        self.y += h;
        Ok(())
    }
    fn plugins(&mut self, group: impl Fn(&str) -> bool) -> Result<()> {
        for (id, name, _, desc) in PLUGINS.iter().filter(|p| group(p.2)) {
            self.toggle(Act::Plugin(id), name, desc, 0.)?;
            if self.s.plugins.get(id) == Some(true) { for (o, _, n, d) in OPTIONS.iter().filter(|o| o.1 == *id) { self.toggle(Act::Option(o), n, d, 24.)? } }
        }
        self.y += 14.;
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
        *app.report.write().unwrap() = ("2.0.101989".into(), vec![("Connection".into(), Ok(1)), ("Settings section".into(), Ok(12)), ("DisableCallIdle".into(), Err("call idle: found 0 checks".into()))]);
        unsafe {
            let owner = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("test"), WS_POPUP, -9000, 100, 1000, 700, None, None, None, None).unwrap();
            create(app, owner).unwrap();
            for tab in 0..crate::sidebar::ENTRIES.len() {
                if tab == 2 { *NOTE.lock().unwrap() = String::new() }
                with(|p| p.show(tab, RECT { left: -9000, top: 100, right: -8070, bottom: 760 })).unwrap().unwrap();
                let (dc, hwnd) = (GetDC(None), with(|p| p.hwnd).unwrap());
                let (mem, bmp) = (CreateCompatibleDC(Some(dc)), CreateCompatibleBitmap(dc, 930, 660));
                SelectObject(mem, bmp.into());
                #[link(name = "user32")] extern "system" { fn PrintWindow(h: HWND, dc: HDC, flags: u32) -> BOOL; }
                assert!(PrintWindow(hwnd, mem, 2).as_bool());
                let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: 930, biHeight: -660, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
                let mut px = vec![0u8; 930 * 660 * 4];
                GetDIBits(mem, bmp, 0, 660, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
                assert!(px.chunks(4).any(|c| c[0] > 200), "page {tab} is blank");
                std::fs::write(std::path::Path::new(&out).join(format!("page{tab}.bgra")), px).unwrap();
            }
            destroy();
        }
    }
}
