//! The "Plugins" page inside Discord's own settings.
//!
//! The entry in the sidebar is Discord's; this draws the page that belongs to it, exactly over the
//! settings content, in Discord's colours. It is a normal window owned by Discord's, on cutecord's
//! side: nothing runs inside Discord.
use crate::{proxy::App, settings::{Settings, OPTIONS, PLUGINS}};
use std::{cell::RefCell, sync::{atomic::Ordering, Arc}};
use windows::{core::*, Win32::{Foundation::*, Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dxgi::Common::DXGI_FORMAT_UNKNOWN, Gdi::*},
    System::LibraryLoader::GetModuleHandleW, UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*}}};
use windows_numerics::Vector2;

/// The renamed tab. Must not be longer than "Build Overrides".
pub const TAB: &str = "Plugins";

#[derive(Clone, Copy, PartialEq)]
enum Act { Plugin(&'static str), Option(&'static str), OpenFile, Restart }

enum Kind { Text, Toggle(Act), Button(Act), Line }
struct Item { kind: Kind, layout: Option<IDWriteTextLayout>, sub: Option<IDWriteTextLayout>, x: f32, y: f32, w: f32, h: f32, dim: bool }

pub struct Page {
    app: Arc<App>, hwnd: HWND, owner: HWND, dw: IDWriteFactory, d2: ID2D1Factory, rt: Option<ID2D1HwndRenderTarget>,
    items: Vec<Item>, width: f32, height: f32, view: f32, scroll: f32, bg: [f32; 3], hover: Option<Act>, drag: Option<(f32, f32)>, scale: f32,
    /// Where the page sits relative to Discord's window, to follow it while it's dragged.
    offset: (i32, i32), rect: RECT, pub visible: bool,
}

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
        let hwnd = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("cutecord"), w!("cutecord plugins"), WS_POPUP, 0, 0, 10, 10, Some(owner), None, Some(inst.into()), None)?;
        let page = Page {
            app, hwnd, owner, dw: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?, d2: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?, rt: None,
            items: vec![], width: 0., height: 0., view: 0., scroll: 0., bg: [0.125, 0.125, 0.141], hover: None, drag: None, scale: 1., offset: (0, 0), rect: RECT::default(), visible: false,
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
    pub fn show(&mut self, r: RECT) -> Result<()> {
        if self.visible && r == self.rect { return Ok(()) }
        unsafe {
            if !self.visible { self.sample(r); self.scroll = 0.; }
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
        let x = (w - cw) / 2.;
        let mut y = 40.;
        let mut v = vec![];
        let on = PLUGINS.iter().filter(|p| s.plugins.get(p.0) == Some(true)).count();
        let (l, h) = self.text("cutecord", 24., 600, cw)?;
        v.push(Item { kind: Kind::Text, layout: Some(l), sub: None, x, y, w: cw, h, dim: false }); y += h + 6.;
        let (l, h) = self.text(&format!("{on} of {} plugins are on. Changes apply right away unless a plugin says it needs a restart.", PLUGINS.len()), 14., 400, cw)?;
        v.push(Item { kind: Kind::Text, layout: Some(l), sub: None, x, y, w: cw, h, dim: true }); y += h + 16.;
        let mut bx = x;
        for (t, a) in [("Open settings file", Act::OpenFile), ("Restart Discord", Act::Restart)] {
            let (l, _) = self.text(t, 14., 500, 300.)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            unsafe { l.GetMetrics(&mut m)? }
            v.push(Item { kind: Kind::Button(a), layout: Some(l), sub: None, x: bx, y, w: m.width + 32., h: 36., dim: false });
            bx += m.width + 44.;
        }
        y += 36. + 28.;
        let mut group = "";
        for (id, name, g, desc) in PLUGINS {
            if *g != group {
                if !group.is_empty() { y += 14. }
                v.push(Item { kind: Kind::Line, layout: None, sub: None, x, y, w: cw, h: 1., dim: true }); y += 28.;
                let (l, h) = self.text(g, 20., 600, cw)?;
                v.push(Item { kind: Kind::Text, layout: Some(l), sub: None, x, y, w: cw, h, dim: false }); y += h + 12.;
                group = g;
            }
            let mut row = |act, name: &str, desc: &str, ind: f32| -> Result<()> {
                let tw = cw - 72. - ind;
                let (l, h1) = self.text(name, 16., 500, tw)?;
                let (d, h2) = self.text(desc, 14., 400, tw)?;
                let h = h1 + 2. + h2 + 20.;
                v.push(Item { kind: Kind::Toggle(act), layout: Some(l), sub: Some(d), x: x + ind, y, w: cw - ind, h, dim: false });
                y += h;
                Ok(())
            };
            row(Act::Plugin(id), name, desc, 0.)?;
            if s.plugins.get(id) == Some(true) { for (o, _, n, d) in OPTIONS.iter().filter(|o| o.1 == *id) { row(Act::Option(o), n, d, 24.)? } }
        }
        (self.items, self.width, self.height, self.view) = (v, w, y + 40., view);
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
            Act::Restart => { self.hide(); self.app.restart.store(true, Ordering::Relaxed) }
        }
    }
    fn scroll_to(&mut self, y: f32) { self.scroll = y.clamp(0., (self.height - self.view).max(0.)); let _ = self.draw(); }
    fn event(&mut self, m: u32, wp: WPARAM, lp: LPARAM) -> bool {
        let (x, y) = ((lp.0 & 0xffff) as i16 as f32 / self.scale, (lp.0 >> 16 & 0xffff) as i16 as f32 / self.scale);
        match m {
            WM_PAINT => { let _ = self.draw(); unsafe { let _ = ValidateRect(Some(self.hwnd), None); } }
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
