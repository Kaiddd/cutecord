//! cutecord's pages inside Discord's own settings, laid out like Vencord's.
//!
//! Discord draws the entries in the sidebar (see `sidebar.rs`); this draws the page that belongs to
//! the open one, exactly over the empty settings content, in Discord's colours and font. It is a normal
//! window owned by Discord's, on cutecord's side.
use crate::{
    app::App,
    draw::*,
    notify,
    pop::{self, Block, Dialog, Press},
    settings::{info, option, Info, Kind, Opt, Rule, Settings, NOTIFICATIONS, OPTIONS, PLUGINS, REQUIRED},
};
use std::{
    cell::RefCell,
    sync::{atomic::Ordering, Arc},
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

/// The tag of plugins that are about the client itself. They're on the first page, not under Plugins.
const CLIENT: &str = "Client";
/// Posted to the page when something outside of it changed what it shows.
const REFRESH: u32 = WM_APP + 1;
const FILTERS: [&str; 5] = ["Show All", "Show Favorites", "Show Enabled", "Show Disabled", "Show New"];
/// All of Vencord's.
const TAGS: [&str; 21] = [
    "Accessibility",
    "Activity",
    "Appearance",
    "Chat",
    "Commands",
    "Console",
    "Customisation",
    "Developers",
    "Emotes",
    "Friends",
    "Fun",
    "Media",
    "Notifications",
    "Organisation",
    "Privacy",
    "Reactions",
    "Roles",
    "Servers",
    "Shortcuts",
    "Utility",
    "Voice",
];
/// How many entries of a dropdown are on screen at once.
const MOST: usize = 8;
/// Several lines of text.
const AREA: f32 = 84.;
/// How much lighter than the page an open window is.
const PANEL: f32 = 0.03;
pub struct Page {
    app: Arc<App>,
    hwnd: HWND,
    owner: HWND,
    d: Draw,
    rt: Option<ID2D1HwndRenderTarget>,
    base: Layer,
    /// The open window: a plugin's id, `ELEMENTS`, or an author's name. / Those under it.
    dialog: Option<(&'static str, Layer)>,
    back: Vec<(&'static str, Layer)>,
    menu: Option<(Act, Layer)>,
    width: f32,
    view: f32,
    hover: Option<Act>,
    drag: Option<(f32, f32)>,
    /// Where the mouse is, and the card under it: its place in the list, and how many things it's made of.
    mouse: (f32, f32),
    raised: Option<(usize, usize)>,
    /// What the open window is drawn on.
    glass: Option<Glass>,
    edit: Option<Edit>,
    search: String,
    filter: usize,
    tags: Vec<&'static str>,
    /// Plugins that came with an update of the last two days.
    new: Vec<&'static str>,
    /// The slider that's being moved. / The rule that's being dragged, where that began, and which one it goes before.
    slide: Option<&'static str>,
    grip: Option<(usize, f32, Option<usize>)>,
    /// TextReplace: the open rules, the searches, and the text to try them on.
    open: Vec<usize>,
    find: [String; 2],
    attempt: String,
    /// The settings when the plugins came on screen, to ask for a restart when they leave it.
    was: Option<Settings>,
    /// Where the page sits relative to Discord's window, to follow it while it's dragged.
    offset: (i32, i32),
    rect: RECT,
    pub visible: bool,
    /// The avatars on it.
    pictures: RefCell<Vec<crate::draw::Picture>>,
    /// Which of the pages in `sidebar::ENTRIES` this is.
    tab: usize,
}

/// A window over all of Discord's, for what Vencord shows as a modal.
struct Glass {
    hwnd: HWND,
    rt: ID2D1DCRenderTarget,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    at: RECT,
}
impl Glass {
    fn new(owner: HWND, at: RECT, d: &Draw) -> Result<Self> {
        unsafe {
            let (w, h) = ((at.right - at.left).max(1), (at.bottom - at.top).max(1));
            let hwnd = pop::window(owner, WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, at.left, at.top, w, h)?;
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bmp.into());
            let dpi = 96. * d.scale;
            let rt = d.d2.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: dpi,
                dpiY: dpi,
                ..Default::default()
            })?;
            Ok(Self { hwnd, rt, dc, bmp, old, at })
        }
    }
    fn size(&self) -> (i32, i32) {
        (self.at.right - self.at.left, self.at.bottom - self.at.top)
    }
}
impl Drop for Glass {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// The result of the last export or import.
static NOTE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

thread_local! { static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) }; }
pub fn with<T>(f: impl FnOnce(&mut Page) -> T) -> Option<T> {
    PAGE.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

/// Creates the (hidden) page on the calling thread, which must run a message loop.
pub fn create(app: Arc<App>, owner: HWND) -> Result<()> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst.into(),
            lpszClassName: w!("cutecord"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("cutecord"),
            w!("cutecord settings"),
            WS_POPUP,
            0,
            0,
            10,
            10,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )?;
        let d = Draw::new(&app.fonts.read().unwrap())?;
        let page = Page {
            d,
            app,
            hwnd,
            owner,
            rt: None,
            base: Layer::default(),
            dialog: None,
            back: vec![],
            menu: None,
            width: 0.,
            view: 0.,
            hover: None,
            drag: None,
            mouse: (-1., -1.),
            raised: None,
            glass: None,
            edit: None,
            search: String::new(),
            filter: 0,
            tags: vec![],
            new: new_plugins(),
            slide: None,
            grip: None,
            open: vec![],
            find: Default::default(),
            attempt: String::new(),
            was: None,
            offset: (0, 0),
            rect: RECT::default(),
            visible: false,
            pictures: Default::default(),
            tab: 0,
        };
        PAGE.with(|p| *p.borrow_mut() = Some(page));
        Ok(())
    }
}
pub fn destroy() {
    if let Some(p) = PAGE.with(|p| p.borrow_mut().take()) {
        unsafe {
            let _ = DestroyWindow(p.hwnd);
        }
    }
}

impl std::ops::Deref for Page {
    type Target = Draw;
    fn deref(&self) -> &Draw {
        &self.d
    }
}
impl std::ops::DerefMut for Page {
    fn deref_mut(&mut self) -> &mut Draw {
        &mut self.d
    }
}

impl Page {
    /// Discord's own page colour, so every theme matches.
    fn sample(&mut self, r: RECT) {
        unsafe {
            if GetForegroundWindow() != self.owner {
                return;
            }
            let dc = GetDC(None);
            let c = GetPixel(dc, r.left + 12, r.bottom - 24).0;
            ReleaseDC(None, dc);
            if c != CLR_INVALID {
                self.bg = [c & 255, c >> 8 & 255, c >> 16 & 255].map(|x| x as f32 / 255.)
            }
        }
    }
    pub fn show(&mut self, tab: usize, r: RECT) -> Result<()> {
        if self.visible && r == self.rect && tab == self.tab {
            return Ok(());
        }
        unsafe {
            if !self.visible {
                self.sample(r);
            }
            if !self.visible || tab != self.tab {
                self.left();
                self.was = (tab == 1).then(|| self.app.s());
                self.tags.clear();
                self.back.clear();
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
            if !self.visible {
                self.visible = true;
                self.mouse = (-1., -1.);
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        Ok(())
    }
    /// Plugins that were changed and need a restart are asked about when their page goes away, like in Vencord.
    fn left(&mut self) {
        let (Some(was), Some(then)) = (self.was.take(), self.app.started.read().unwrap().clone()) else { return };
        let (s, now) = (self.app.s(), self.app.s().restarts(&was));
        let names: Vec<_> = s.restarts(&then).into_iter().filter(|n| now.contains(n)).collect();
        if !names.is_empty() {
            restart(&self.app, vec![Block::Heading("The following plugins require a restart:".into()), Block::Text(names.join(", "))])
        }
    }
    pub fn hide(&mut self) {
        if self.visible {
            self.left();
            self.visible = false;
            self.drag = None;
            self.edit = None;
            self.dialog = None;
            self.back.clear();
            self.back_to_discord();
            self.glass = None;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
    pub fn follow(&mut self) {
        if !self.visible {
            return;
        }
        let mut o = RECT::default();
        unsafe {
            if GetWindowRect(self.owner, &mut o).is_err() {
                return;
            }
            let (x, y) = (o.left + self.offset.0, o.top + self.offset.1);
            if (x, y) == (self.rect.left, self.rect.top) {
                return;
            }
            self.rect = RECT { left: x, top: y, right: x + self.rect.right - self.rect.left, bottom: y + self.rect.bottom - self.rect.top };
            let _ = SetWindowPos(self.hwnd, None, x, y, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
            if let Some(g) = &mut self.glass {
                let (a, (w, h)) = (pop::area(self.owner), g.size());
                g.at = RECT { right: a.left + w, bottom: a.top + h, ..a };
                let _ = SetWindowPos(g.hwnd, None, a.left, a.top, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
            }
        }
    }

    fn build(&mut self) -> Result<()> {
        let s = self.app.s();
        self.pictures.borrow_mut().clear();
        self.raised = None;
        // As wide as what's on Discord's own pages.
        let cw = 696f32.min(self.width - 64.);
        let mut b = Build { page: self, s: &s, x: (self.width - cw) / 2., y: 24., w: cw, items: vec![] };
        b.tab(self.tab)?;
        let (items, y) = (b.items, b.y);
        self.base = Layer { items, height: y + 32., scroll: self.base.scroll, x: 0., y: 0., w: self.width, view: self.view };
        self.base.scroll = self.base.scroll.clamp(0., self.base.end());
        let (aw, ah) = self.room();
        if let Some((id, old)) = self.dialog.take() {
            // Vencord's sizes `xl`, `lg` and `md`.
            let w = if id == LOG {
                1000f32
            } else if info(id).is_some() || id == NOTES {
                800.
            } else {
                600.
            }
            .min(aw - 48.);
            let mut b = Build { page: self, s: &s, x: 24., y: 24., w: w - 48., items: vec![] };
            match info(id) {
                Some(p) => b.dialog(p)?,
                None if id == ELEMENTS => b.elements()?,
                None if id == NOTES => b.notifications()?,
                None if id == LOG => b.log()?,
                None => b.author(id)?,
            }
            let (items, h) = (b.items, b.y + 24.);
            let view = h.min(ah - 64.);
            let mut l = Layer { items, height: h, scroll: old.scroll, x: ((aw - w) / 2.).floor(), y: ((ah - view) / 2.).floor(), w, view };
            l.scroll = l.scroll.clamp(0., l.end());
            self.dialog = Some((id, l));
        }
        self.d.set_pictures(self.pictures.borrow().clone());
        // Several tags can be picked in a row.
        if let Some((Act::TagMenu, l)) = self.menu.take() {
            self.drop_down(Act::TagMenu)?;
            if let Some((_, n)) = &mut self.menu {
                n.scroll = l.scroll
            }
        }
        self.lift();
        Ok(())
    }
    /// How large the window is that takes the clicks now: the page's, or all of Discord's.
    fn room(&self) -> (f32, f32) {
        if self.dialog.is_none() {
            return (self.width, self.view);
        }
        let a = pop::area(self.owner);
        ((a.right - a.left) as f32 / self.scale, (a.bottom - a.top) as f32 / self.scale)
    }
    fn front(&self) -> HWND {
        self.glass.as_ref().filter(|_| self.dialog.is_some()).map_or(self.hwnd, |g| g.hwnd)
    }
    /// A plugin's card comes a pixel closer while the mouse is anywhere on it, on top of the others.
    fn lift(&mut self) {
        let ((x, y), was, open) = (self.mouse, self.raised.take(), self.menu.is_some());
        let l = if let Some(d) = &mut self.dialog { &mut d.1 } else { &mut self.base };
        if let Some((at, n)) = was {
            let mut c = l.items.split_off(l.items.len() - n);
            for i in &mut c {
                i.y += 1.
            }
            c[0].shape = Shape::Card;
            l.items.splice(at..at, c);
        }
        if open || x < l.x || y < l.y || x >= l.x + l.w || y >= l.y + l.view {
            return;
        }
        let (x, y) = (x - l.x, y - l.y + l.scroll);
        let Some(at) = l.items.windows(3).position(|i| i[0].shape == Shape::Card && matches!(i[2].shape, Shape::Svg(_) | Shape::New) && i[0].has(x, y)) else {
            return;
        };
        let c = &l.items[at];
        let (cx, cy, ex, ey) = (c.x, c.y, c.x + c.w, c.y + c.h);
        let n = 1 + l.items[at + 1..].iter().take_while(|i| i.x >= cx && i.x < ex && i.y >= cy && i.y < ey).count();
        let mut c: Vec<Item> = l.items.splice(at..at + n, []).collect();
        for i in &mut c {
            i.y -= 1.
        }
        c[0].shape = Shape::Raised;
        l.items.extend(c);
        self.raised = Some((at, n));
    }
    #[cfg(test)]
    fn list(&self) -> Vec<&'static str> {
        let s = self.app.s();
        Build { page: self, s: &s, x: 0., y: 0., w: 0., items: vec![] }.list().iter().map(|p| p.id).collect()
    }
    /// Opens a dropdown under the item that was clicked.
    fn drop_down(&mut self, a: Act) -> Result<()> {
        let s = self.app.s();
        let (names, now): (Vec<&str>, usize) = match a {
            Act::FilterMenu => (FILTERS.into(), self.filter),
            Act::TagMenu => (TAGS.into(), usize::MAX),
            Act::Choose(id) => match option(id).map(|o| o.kind) {
                Some(Kind::Choice(c)) => (c.iter().map(|c| c.1).collect(), {
                    let v = s.text(id);
                    c.iter().position(|c| c.0 == v).unwrap_or(usize::MAX)
                }),
                _ => return Ok(()),
            },
            _ => return Ok(()),
        };
        let l = self.dialog.as_ref().map_or(&self.base, |d| &d.1);
        let Some(i) = l.items.iter().find(|i| i.act == Some(a)) else { return Ok(()) };
        let (x, top, w) = (l.x + i.x, l.y + i.y - l.scroll, i.w);
        let (all, h) = (names.len() as f32 * 40. + 8., names.len().min(MOST) as f32 * 40. + 8.);
        let view = self.room().1;
        let y = if top + i.h + 4. + h > view { (top - h - 4.).max(4.) } else { top + i.h + 4. };
        let mut items = vec![];
        for (n, t) in names.iter().enumerate() {
            let picked = a == Act::TagMenu && self.tags.contains(t);
            if picked {
                let (l, ..) = self.text(DONE, -16., 400, 24., 1)?;
                items.push(Item {
                    shape: Shape::Icon,
                    act: None,
                    layout: Some(l),
                    x: w - 44.,
                    y: 12. + n as f32 * 40.,
                    w: 24.,
                    h: 24.,
                    dim: false,
                    marks: vec![],
                })
            }
            let (t, _, th) = self.text(t, 16., 400, w - 32., 1)?;
            items.push(Item {
                shape: Shape::Entry(n == now || picked),
                act: Some(Act::Pick(n)),
                layout: None,
                x: 4.,
                y: 4. + n as f32 * 40.,
                w: w - 8.,
                h: 40.,
                dim: false,
                marks: vec![],
            });
            items.push(Item {
                shape: Shape::Text(Ink::Text),
                act: None,
                layout: Some(t),
                x: 14.,
                y: 4. + n as f32 * 40. + (40. - th) / 2.,
                w: w - 28.,
                h: th,
                dim: false,
                marks: vec![],
            });
        }
        self.menu = Some((a, Layer { items, height: all, scroll: 0., x, y, w, view: h }));
        Ok(())
    }

    fn draw(&mut self) -> Result<()> {
        unsafe {
            if self.rt.is_none() {
                let mut c = RECT::default();
                GetClientRect(self.hwnd, &mut c)?;
                let d = 96. * self.scale;
                let p = D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_UNKNOWN, alphaMode: D2D1_ALPHA_MODE_UNKNOWN },
                    dpiX: d,
                    dpiY: d,
                    ..Default::default()
                };
                let h = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd: self.hwnd,
                    pixelSize: D2D_SIZE_U { width: c.right as u32, height: c.bottom as u32 },
                    presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                };
                self.rt = Some(self.d2.CreateHwndRenderTarget(&p, &h)?);
                // Pictures belong to what they were drawn on.
                self.d.set_pictures(self.pictures.borrow().clone());
            }
            let rt = self.rt.clone().unwrap();
            rt.BeginDraw();
            self.paint(&rt)?;
            // A lost graphics device is recreated on the next paint.
            if rt.EndDraw(None, None).is_err() {
                self.rt = None
            }
            self.draw_dialog()
        }
    }
    /// The open window lies over everything of Discord's, like in Vencord.
    fn draw_dialog(&mut self) -> Result<()> {
        // Only when it was just closed: the page itself has the keyboard while somebody types in its search.
        if self.dialog.is_none() {
            if self.glass.is_some() {
                self.back_to_discord();
                self.glass = None
            }
            return Ok(());
        }
        let at = pop::area(self.owner);
        let new = self.glass.as_ref().is_none_or(|g| g.at != at);
        if new {
            let g = Glass::new(self.owner, at, &self.d)?;
            if self.glass.is_some() {
                self.back_to_discord();
            }
            self.glass = Some(g)
        }
        let g = self.glass.as_ref().unwrap();
        let (w, h) = g.size();
        unsafe {
            // Pictures belong to what they were drawn on.
            self.d.set_pictures(self.pictures.borrow().clone());
            g.rt.BindDC(g.dc, &RECT { left: 0, top: 0, right: w, bottom: h })?;
            let rt: &ID2D1RenderTarget = &g.rt;
            rt.BeginDraw();
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            rt.Clear(Some(&D2D1_COLOR_F::default()));
            let r = self.paint_dialog(rt);
            rt.EndDraw(None, None)?;
            r?;
            self.d.set_pictures(self.pictures.borrow().clone());
            let (size, zero) = (SIZE { cx: w, cy: h }, POINT::default());
            UpdateLayeredWindow(
                g.hwnd,
                None,
                None,
                Some(&size),
                Some(g.dc),
                Some(&zero),
                COLORREF(0),
                Some(&BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() }),
                ULW_ALPHA,
            )?;
            if new {
                let _ = ShowWindow(g.hwnd, SW_SHOWNOACTIVATE);
                // For Escape, which would close all of Discord's settings.
                if std::env::var_os("CUTECORD_SANDBOX").is_none() {
                    let _ = SetForegroundWindow(g.hwnd);
                }
            }
        }
        Ok(())
    }
    /// Gives the keyboard back.
    fn back_to_discord(&self) {
        unsafe {
            let f = GetForegroundWindow();
            if f == self.hwnd || self.glass.as_ref().is_some_and(|g| g.hwnd == f) {
                let _ = SetForegroundWindow(self.owner);
            }
        }
    }
    fn paint(&self, rt: &ID2D1RenderTarget) -> Result<()> {
        unsafe {
            rt.Clear(Some(&col(self.bg, 1.)));
            self.layer(rt, &self.base, self.hover, self.edit.as_ref())?;
            if self.dialog.is_none() {
                self.paint_top(rt)?
            }
            Ok(())
        }
    }
    fn paint_dialog(&self, rt: &ID2D1RenderTarget) -> Result<()> {
        let Some((_, l)) = &self.dialog else { return Ok(()) };
        let (w, h) = self.room();
        unsafe {
            rt.FillRoundedRectangle(
                &round(0., 0., w, h, if IsZoomed(self.owner).as_bool() { 0. } else { 8. }),
                &rt.CreateSolidColorBrush(&col([0.; 3], 0.7), None)?,
            )
        }
        self.panel(rt, l, PANEL)?;
        self.layer(rt, l, self.hover, self.edit.as_ref())?;
        self.paint_top(rt)
    }
    fn paint_top(&self, rt: &ID2D1RenderTarget) -> Result<()> {
        self.tip(rt)?;
        if let Some((_, l)) = &self.menu {
            self.panel(rt, l, 0.055)?;
            self.layer(rt, l, self.hover, None)?;
        }
        Ok(())
    }
    /// What the thing under the mouse is for, above it.
    fn tip(&self, rt: &ID2D1RenderTarget) -> Result<()> {
        let name;
        let t = match self.hover {
            Some(Act::Favorite(p)) => {
                if self.app.s().favorites.iter().any(|f| f == p) {
                    "Unfavorite plugin"
                } else {
                    "Favorite plugin - pins it to the top of the plugin list"
                }
            }
            Some(Act::Website(_)) => "View more info",
            Some(Act::Source) if self.dialog.is_some() => "View source code",
            Some(Act::Author(n)) => {
                name = self.app.name_of(n);
                &name
            }
            Some(Act::Site | Act::Github) => {
                name = self
                    .dialog
                    .as_ref()
                    .and_then(|d| self.app.links_of(d.0))
                    .and_then(|l| if self.hover == Some(Act::Site) { l.site } else { l.github })
                    .unwrap_or_default();
                &name
            }
            Some(Act::Required(_)) if self.dialog.as_ref().is_none_or(|d| info(d.0).is_none()) => "This plugin is required for cutecord to function.",
            _ => return Ok(()),
        };
        let l = self.dialog.as_ref().map_or(&self.base, |d| &d.1);
        let Some(i) = l.items.iter().find(|i| i.act == self.hover) else { return Ok(()) };
        let (t, w, h) = self.text(t, 14., 500, 400., 1)?;
        let (w, h) = (w + 24., h + 16.);
        let y = l.y + i.y - l.scroll;
        let (x, y) = ((l.x + i.x + (i.w - w) / 2.).clamp(4., (self.room().0 - w - 4.).max(4.)), if y - h - 6. > 0. { y - h - 6. } else { y + i.h + 6. });
        let l = Layer {
            items: vec![Item { shape: Shape::Text(Ink::Text), act: None, layout: Some(t), x: 12., y: 8., w: w - 24., h: h - 16., dim: false, marks: vec![] }],
            height: h,
            scroll: 0.,
            x,
            y,
            w,
            view: h,
        };
        self.panel(rt, &l, 0.055)?;
        self.layer(rt, &l, None, None)
    }
    fn top(&mut self) -> &mut Layer {
        if let Some(m) = &mut self.menu {
            &mut m.1
        } else if let Some(d) = &mut self.dialog {
            &mut d.1
        } else {
            &mut self.base
        }
    }
    fn hit(&mut self, x: f32, y: f32) -> Option<Act> {
        let l = self.top();
        if x < l.x || x > l.x + l.w || y < l.y || y > l.y + l.view {
            return None;
        }
        let (x, y) = (x - l.x, y - l.y + l.scroll);
        l.items.iter().rev().filter(|i| i.act.is_some()).find(|i| i.has(x, y)).and_then(|i| i.act)
    }
    fn change(&mut self, f: impl FnOnce(&mut Settings)) {
        let look = |s: &Settings| (s.plugins.message_logger, s.delete_style.clone(), s.inline_edits);
        let before = look(&self.app.s());
        {
            let mut s = self.app.settings.write().unwrap();
            f(&mut s);
            s.save();
        }
        crate::relations::switched(&self.app);
        crate::reacted::refresh(&self.app);
        for marks in [&self.app.logged, &self.app.grey, &self.app.embeds] {
            marks.lock().unwrap().style(&self.app.s())
        }
        {
            let c = self.app.colors.lock().unwrap();
            c.style(&self.app.s());
            self.app.logged.lock().unwrap().roles(&c, &self.app.s());
        }
        self.app.author.lock().unwrap().style(&self.app.s());
        self.app.raw_button(&self.app.s(), self.app.pid.load(Ordering::Relaxed));
        self.app.style_chat_bar();
        {
            let st = self.app.st();
            self.app.reply.lock().unwrap().update(&st, &self.app.s());
        }
        if look(&self.app.s()) != before {
            self.app.show_logged()
        }
    }
    /// The nearest step of a slider.
    fn slid(&mut self, id: &'static str, x: f32) {
        let Some(Kind::Slider(c)) = option(id).map(|o| o.kind) else { return };
        let l = self.top();
        let Some((left, w)) = l.items.iter().find(|i| i.act == Some(Act::Slide(id))).map(|i| (l.x + i.x, i.w)) else { return };
        let n = ((x - left) / w * (c.len() - 1) as f32).round().clamp(0., (c.len() - 1) as f32) as usize;
        if self.app.s().text(id) != c[n].0 {
            self.change(|s| s.set_text(id, c[n].0));
            let _ = self.build();
        }
    }
    fn act(&mut self, a: Act, x: f32, y: f32) {
        if let Act::Edit(k) = a {
            return self.focus(k, x, y);
        }
        self.edit = None;
        // Rules with nothing in them go once nobody types in them, except for the last.
        if !matches!(a, Act::Rule(_) | Act::DropRule(_)) {
            self.tidy()
        }
        match a {
            Act::Slide(o) => {
                self.slide = Some(o);
                unsafe {
                    SetCapture(self.front());
                }
                return self.slid(o, x);
            }
            Act::Favorite(p) => self.change(|s| {
                if let Some(n) = s.favorites.iter().position(|f| f == p) {
                    s.favorites.remove(n);
                } else {
                    s.favorites.push(p.into())
                }
            }),
            Act::Rule(n) => {
                if let Some(i) = self.open.iter().position(|o| *o == n) {
                    self.open.remove(i);
                } else {
                    self.open.push(n)
                }
            }
            Act::Plugin(_) | Act::Option(_) => {
                self.change(|s| match a {
                    Act::Plugin(p) => {
                        let on = s.plugins.get(p) == Some(true);
                        s.plugins.set(p, !on)
                    }
                    Act::Option(o) => {
                        let on = s.option(o);
                        s.set_option(o, !on)
                    }
                    _ => {}
                });
                if a == Act::Plugin("translate") && !self.app.s().plugins.translate {
                    crate::translate::clear(&self.app)
                }
                // The first page asks right away.
                let then = self.app.started.read().unwrap().clone();
                if self.tab == 0 && then.is_some_and(|t| self.app.s().needs_restart(&t)) {
                    restart(&self.app, vec![])
                }
            }
            Act::CheckUpdates => crate::update::check(&self.app, false),
            Act::Unlog(id) => notify::forget(id),
            Act::ClearLog => return notify::clear(&self.app),
            Act::OpenFile => crate::win::open(&crate::settings::dir().join("settings.toml").display().to_string()),
            Act::OpenFolder => crate::win::open(&crate::settings::dir().display().to_string()),
            Act::Source => crate::win::open(env!("CARGO_PKG_REPOSITORY")),
            Act::Website(n) => return crate::win::open(&format!("https://vencord.dev/plugins/{n}")),
            Act::Export | Act::Import => transfer(self.app.clone(), self.owner, self.hwnd, a == Act::Export),
            Act::CopyReport => {
                let (version, report) = self.app.report.read().unwrap().clone();
                let lines: Vec<String> = report
                    .iter()
                    .map(|(w, r)| match r {
                        Ok(n) => format!("{w}: {n}"),
                        Err(e) => format!("{w}: missing ({e})"),
                    })
                    .collect();
                crate::win::copy(&format!("cutecord {} on Discord {version}\n{}", env!("CARGO_PKG_VERSION"), lines.join("\n")));
            }
            Act::Retry => {
                crate::safe::retry();
                return self.act(Act::Restart, x, y);
            }
            Act::Restart => {
                self.was = None;
                self.hide();
                self.app.restart.set()
            }
            Act::Details(p) | Act::Required(p) => {
                (self.open, self.find, self.attempt) = Default::default();
                self.enter(p)
            }
            Act::Author(n) => self.enter(n),
            Act::Site | Act::Github => {
                let Some(l) = self.dialog.as_ref().and_then(|d| self.app.links_of(d.0)) else { return };
                if let Some(u) = if a == Act::Site { l.site.map(|s| format!("https://{s}")) } else { l.github.map(|g| format!("https://github.com/{g}")) } {
                    crate::win::open(&u)
                }
                return;
            }
            Act::Vencord => return crate::win::open("https://vencord.dev/source"),
            Act::Close => {
                self.leave();
                self.done()
            }
            Act::Languages => return pop::send(&self.app, crate::translate::window()),
            Act::Choose(_) | Act::FilterMenu | Act::TagMenu => {
                let _ = self.drop_down(a);
                return;
            }
            Act::Pick(n) => match self.menu.take() {
                Some((Act::FilterMenu, _)) => self.filter = n,
                Some((Act::TagMenu, l)) => {
                    if let Some(i) = self.tags.iter().position(|t| *t == TAGS[n]) {
                        self.tags.remove(i);
                    } else {
                        self.tags.push(TAGS[n])
                    }
                    self.menu = Some((Act::TagMenu, l))
                }
                Some((Act::Choose(id), _)) => {
                    if let Some(Kind::Choice(c)) = option(id).map(|o| o.kind) {
                        self.change(|s| s.set_text(id, c[n].0))
                    }
                }
                _ => {}
            },
            Act::AddRule(regex) => {
                self.find[regex as usize].clear();
                self.change(|s| s.text_replace.push(Rule { regex, ..Default::default() }))
            }
            Act::DropRule(n) => self.remove(n),
            Act::Edit(_) | Act::Tool(_) | Act::Press(_) | Act::Profile(_) | Act::Tab(_) | Act::Reveal(_) | Act::When | Act::View(_) => {}
        }
        let _ = self.build();
    }

    /// Opens a window over the one that's there, and closes the topmost.
    fn enter(&mut self, id: &'static str) {
        self.back.extend(self.dialog.take());
        self.dialog = Some((id, Layer::default()));
        let page = self.hwnd.0 as isize;
        let done = move || unsafe {
            let _ = PostMessageW(Some(HWND(page as _)), REFRESH, WPARAM(0), LPARAM(0));
        };
        match info(id) {
            Some(p) => self.app.meet(crate::authors::of(p.id), false, done),
            None if id == ELEMENTS || id == NOTES => {}
            None if id == LOG => self.app.faces_of(log_icons(), done),
            None => self.app.meet(crate::authors::only(id), true, done),
        }
    }
    /// The log of notifications changed.
    pub fn logged(&mut self) {
        if self.dialog.as_ref().is_some_and(|d| d.0 == LOG) {
            let (page, icons) = (self.hwnd.0 as isize, log_icons());
            self.app.faces_of(icons, move || unsafe {
                let _ = PostMessageW(Some(HWND(page as _)), REFRESH, WPARAM(0), LPARAM(0));
            });
            let _ = self.build();
            let _ = self.draw();
        }
    }
    fn leave(&mut self) {
        self.dialog = self.back.pop();
        if self.dialog.is_some() {
            let _ = self.build();
        }
    }
    fn stored(&self, k: Key) -> String {
        let s = self.app.s();
        match k {
            Key::Message => String::new(),
            Key::Search => self.search.clone(),
            Key::Option(o) => s.text(o),
            Key::Rule(n, f) => s
                .text_replace
                .get(n)
                .map(|r| {
                    match f {
                        0 => &r.name,
                        1 => &r.find,
                        2 => &r.replace,
                        _ => &r.only_if_includes,
                    }
                    .clone()
                })
                .unwrap_or_default(),
            Key::Try => self.attempt.clone(),
            Key::Find(r) => self.find[r as usize].clone(),
        }
    }
    fn store(&mut self) {
        let Some(e) = &self.edit else { return };
        let (k, t) = (e.key, String::from_utf16_lossy(&e.text));
        match k {
            Key::Message => {}
            Key::Search => {
                self.search = t;
                self.base.scroll = 0.;
                let _ = self.build();
            }
            Key::Option(o @ ("deepl_api_key" | "kagi_session")) => {
                if crate::translate::private::store(o, &t) {
                    self.app.settings.write().unwrap().set_text(o, &t)
                } else {
                    self.edit = None;
                    pop::send(&self.app, pop::Show::Sorry("Couldn't save this key. Your previous setting is unchanged.".into()));
                }
                let _ = self.build();
            }
            Key::Option(o) => {
                self.change(|s| s.set_text(o, &t));
                let _ = self.build();
            }
            Key::Try => {
                self.attempt = t;
                let _ = self.build();
            }
            Key::Find(r) => {
                self.find[r as usize] = t;
                let _ = self.build();
            }
            Key::Rule(n, f) => self.change(|s| {
                if let Some(r) = s.text_replace.get_mut(n) {
                    *match f {
                        0 => &mut r.name,
                        1 => &mut r.find,
                        2 => &mut r.replace,
                        _ => &mut r.only_if_includes,
                    } = t
                }
            }),
        }
    }
    /// Starts typing in a field, at the clicked place.
    fn focus(&mut self, k: Key, x: f32, y: f32) {
        if self.edit.as_ref().is_none_or(|e| e.key != k) {
            if self.edit.take().is_some() {
                let _ = self.build();
            }
            let text = wide(&self.stored(k));
            self.edit = Some(Edit { key: k, at: text.len(), from: text.len(), text, shift: 0. });
            // The page never takes the keyboard on its own, only for typing.
            if std::env::var_os("CUTECORD_SANDBOX").is_none() {
                unsafe {
                    let _ = SetForegroundWindow(self.front());
                    let _ = SetFocus(Some(self.front()));
                }
            }
        }
        if let Some((left, top, _, t, _)) = self.area() {
            let e = self.edit.as_mut().unwrap();
            let to = nearest(&t, x - left, y - top + e.shift).min(e.text.len());
            return e.go(to, false);
        }
        let l = self.top();
        let Some(left) = l.items.iter().find(|i| i.shape == Shape::Field(k)).map(|i| l.x + i.x + 12.) else { return };
        let e = self.edit.as_ref().unwrap();
        if let Ok((t, ..)) = self.text(&e.displayed(), 16., 400, 1e5, 1) {
            let (mut trail, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
            unsafe {
                let _ = t.HitTestPoint(x - left + e.shift, 5., &mut trail, &mut inside, &mut m);
            }
            let at = (m.textPosition as usize + if trail.as_bool() { m.length as usize } else { 0 }).min(e.text.len());
            let e = self.edit.as_mut().unwrap();
            (e.at, e.from) = (at, at);
        }
    }
    /// The field that's being typed in, if it has several lines: where its text is, how high it is, the text and how high that is.
    fn area(&self) -> Option<(f32, f32, f32, IDWriteTextLayout, f32)> {
        let e = self.edit.as_ref()?;
        let l = if self.menu.is_none() { self.dialog.as_ref().map_or(&self.base, |d| &d.1) } else { return None };
        let i = l.items.iter().find(|i| i.shape == Shape::Field(e.key) && i.h > 44.)?;
        let (t, h) = self.lines(e, i.w - 24.).ok()?;
        Some((l.x + i.x + 12., l.y + i.y - l.scroll + 10., i.h - 20., t, h))
    }
    /// TextReplace: takes rules out, and keeps track of the open ones.
    fn remove(&mut self, n: usize) {
        self.change(|s| {
            if n < s.text_replace.len() {
                s.text_replace.remove(n);
            }
        });
        self.open.retain(|o| *o != n);
        for o in &mut self.open {
            if *o > n {
                *o -= 1
            }
        }
    }
    fn tidy(&mut self) {
        let r = self.app.s().text_replace;
        let gone: Vec<usize> =
            (0..r.len()).filter(|&n| r[n] == Rule { regex: r[n].regex, ..Default::default() } && r[n + 1..].iter().any(|o| o.regex == r[n].regex)).collect();
        for n in gone.into_iter().rev() {
            self.remove(n)
        }
    }
    /// Puts rule n before rule `to`.
    fn arrange(&mut self, n: usize, to: usize) {
        let to = if to > n { to - 1 } else { to };
        if to == n {
            return;
        }
        self.change(|s| {
            if n < s.text_replace.len() {
                let r = s.text_replace.remove(n);
                s.text_replace.insert(to.min(s.text_replace.len()), r)
            }
        });
        for o in &mut self.open {
            *o = if *o == n {
                to
            } else {
                let o = if *o > n { *o - 1 } else { *o };
                if o >= to {
                    o + 1
                } else {
                    o
                }
            }
        }
    }
    /// The rule a dragged one goes before when it's let go at this height.
    fn target(&self, n: usize, y: f32) -> Option<usize> {
        let (l, r) = (&self.dialog.as_ref()?.1, self.app.s().text_replace);
        let kind = r.get(n)?.regex;
        let at: Vec<(usize, f32, f32)> = l
            .items
            .iter()
            .filter_map(|i| match i.act {
                Some(Act::Rule(m)) if r.get(m)?.regex == kind => Some((m, l.y + i.y - l.scroll, i.h)),
                _ => None,
            })
            .collect();
        at.iter().find(|(_, top, h)| y < top + h / 2.).map(|a| a.0).or(at.last().map(|a| a.0 + 1))
    }
    fn done(&mut self) {
        if self.edit.take().is_some() {
            self.tidy();
            let _ = self.build();
        }
        if self.dialog.is_none() {
            self.back_to_discord()
        }
    }
    /// Keeps the cursor inside the field.
    fn reveal(&mut self) {
        if let Some((_, _, view, t, h)) = self.area() {
            let e = self.edit.as_mut().unwrap();
            let (_, y, line) = caret(&t, e.at);
            e.shift = e.shift.clamp((y + line - view).max(0.), y.max(0.)).min((h.max(y + line) - view).max(0.));
            return;
        }
        let Some(e) = &self.edit else { return };
        let (k, at, text) = (e.key, e.at, e.displayed());
        let w = self.top().items.iter().find(|i| i.shape == Shape::Field(k)).map_or(100., |i| i.w - 24.);
        if let Ok((t, ..)) = self.text(&text, 16., 400, 1e5, 1) {
            let (mut px, mut py, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
            unsafe {
                let _ = t.HitTestTextPosition(at as u32, false, &mut px, &mut py, &mut m);
            }
            let e = self.edit.as_mut().unwrap();
            e.shift = e.shift.clamp((px - w).max(0.), px.max(0.));
        }
    }
    fn char(&mut self, c: u16) {
        let Some(e) = &mut self.edit else { return };
        if c < 32 || c == 127 {
            return;
        }
        e.put(&[c]);
        self.store();
    }
    fn key(&mut self, k: VIRTUAL_KEY) -> bool {
        let (ctrl, shift) = unsafe { (GetKeyState(VK_CONTROL.0 as i32) < 0, GetKeyState(VK_SHIFT.0 as i32) < 0) };
        if k == VK_ESCAPE {
            if self.menu.take().is_none() && self.edit.is_none() {
                self.leave()
            }
            self.done();
            return true;
        }
        if let Some((.., t, _)) = self.area() {
            let e = self.edit.as_mut().unwrap();
            let (x, y, line) = caret(&t, e.at);
            match k {
                VK_RETURN => {
                    e.put(&[10]);
                    self.store();
                    return true;
                }
                VK_UP => {
                    let to = if y < 1. { 0 } else { nearest(&t, x, y - line / 2.) };
                    e.go(to, shift);
                    return true;
                }
                VK_DOWN => {
                    let to = nearest(&t, x, y + line * 1.5).min(e.text.len());
                    e.go(to, shift);
                    return true;
                }
                _ => {}
            }
        }
        if self.edit.is_some() && matches!(k, VK_RETURN | VK_TAB) {
            self.done();
            return true;
        }
        match self.edit.as_mut().and_then(|e| e.key(k, ctrl, shift)) {
            Some(changed) => {
                if changed {
                    self.store()
                }
                true
            }
            None => false,
        }
    }

    fn event(&mut self, m: u32, wp: WPARAM, lp: LPARAM) -> bool {
        let (x, y) = ((lp.0 & 0xffff) as i16 as f32 / self.scale, (lp.0 >> 16 & 0xffff) as i16 as f32 / self.scale);
        match m {
            WM_PAINT => unsafe {
                let _ = ValidateRect(Some(self.hwnd), None);
            },
            REFRESH => {
                let _ = self.build();
            }
            WM_MOUSEWHEEL => {
                if self.menu.as_ref().is_some_and(|m| m.1.end() == 0.) {
                    self.menu = None
                }
                let l = self.top();
                l.scroll = (l.scroll - (wp.0 >> 16 & 0xffff) as i16 as f32 / 120. * 100.).clamp(0., l.end());
                let (x, y) = self.mouse;
                self.hover = self.hit(x, y);
                self.lift()
            }
            WM_MOUSELEAVE => {
                self.mouse = (-1., -1.);
                self.hover = None;
                self.lift()
            }
            WM_LBUTTONDOWN => {
                let l = self.top();
                if l.thumb().is_some() && x > l.x + l.w - 16. && x <= l.x + l.w {
                    self.drag = Some((y, l.scroll));
                    unsafe {
                        SetCapture(self.front());
                    }
                } else if let Some(Act::Rule(n)) = self.hit(x, y) {
                    if self.edit.is_some() {
                        self.done();
                    }
                    // Opens when it's let go, unless it was dragged.
                    self.grip = Some((n, y, None));
                    unsafe {
                        SetCapture(self.front());
                    }
                } else if let Some(a) = self.hit(x, y) {
                    self.act(a, x, y);
                    self.reveal()
                } else if self.menu.take().is_none() {
                    // Next to the dialog closes it.
                    if self.dialog.as_ref().is_some_and(|(_, l)| x < l.x || x > l.x + l.w || y < l.y || y > l.y + l.view) {
                        self.leave()
                    }
                    self.done();
                }
            }
            WM_MOUSEMOVE => {
                if let Some((y0, s0)) = self.drag {
                    let l = self.top();
                    if let Some((_, h)) = l.thumb() {
                        l.scroll = (s0 + (y - y0) * l.end() / (l.view - 8. - h).max(1.)).clamp(0., l.end())
                    }
                } else if let Some(o) = self.slide {
                    self.slid(o, x)
                } else if let Some((n, y0, to)) = self.grip {
                    let search = self.app.s().text_replace.get(n).is_none_or(|r| !self.find[r.regex as usize].is_empty());
                    if search || to.is_none() && (y - y0).abs() < 5. {
                        return true;
                    }
                    self.grip = Some((n, y0, self.target(n, y)));
                    let _ = self.build();
                } else {
                    let h = self.hit(x, y);
                    self.mouse = (x, y);
                    let was = self.raised;
                    self.lift();
                    // The pretend mouse of a test is never really there.
                    if std::env::var_os("CUTECORD_SANDBOX").is_none() {
                        unsafe {
                            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: self.front(),
                                dwHoverTime: 0,
                            });
                        }
                    }
                    unsafe {
                        SetCursor(
                            LoadCursorW(
                                None,
                                match h {
                                    Some(Act::Edit(_)) => IDC_IBEAM,
                                    Some(_) => IDC_HAND,
                                    None => IDC_ARROW,
                                },
                            )
                            .ok(),
                        );
                    }
                    if h == self.hover && was == self.raised {
                        return true;
                    }
                    self.hover = h;
                }
            }
            WM_LBUTTONUP => {
                let grip = self.grip.take();
                if self.drag.take().is_some() || self.slide.take().is_some() || grip.is_some() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                match grip {
                    Some((n, _, None)) => {
                        if self.hit(x, y) == Some(Act::Rule(n)) {
                            self.act(Act::Rule(n), x, y)
                        }
                    }
                    Some((n, _, Some(to))) => {
                        self.arrange(n, to);
                        let _ = self.build();
                    }
                    None => return true,
                }
            }
            WM_CHAR => {
                self.char(wp.0 as u16);
                self.reveal()
            }
            WM_KEYDOWN => {
                if !self.key(VIRTUAL_KEY(wp.0 as u16)) {
                    return true;
                }
                self.reveal()
            }
            WM_KILLFOCUS => {
                if self.edit.take().is_some() {
                    self.tidy();
                    let _ = self.build();
                }
            }
            _ => return false,
        }
        let _ = self.draw();
        true
    }
}

/// Lays out one page or dialog from top to bottom.
const ELEMENTS: &str = "UI elements";
const NOTES: &str = "Notification Settings";
const LOG: &str = "Notification Log";
/// How many of them the log shows.
const LOGGED: usize = 300;
fn log_icons() -> Vec<String> {
    notify::log().into_iter().take(LOGGED).filter_map(|n| n.icon).collect()
}
struct Build<'a> {
    page: &'a Page,
    s: &'a Settings,
    x: f32,
    y: f32,
    w: f32,
    items: Vec<Item>,
}
impl Build<'_> {
    fn add(&mut self, shape: Shape, act: Option<Act>, layout: Option<IDWriteTextLayout>, x: f32, y: f32, w: f32, h: f32) -> &mut Item {
        self.items.push(Item { shape, act, layout, x, y, w, h, dim: false, marks: vec![] });
        self.items.last_mut().unwrap()
    }
    fn text(&mut self, t: &str, size: f32, weight: i32, ink: Ink, gap: f32) -> Result<()> {
        let (l, _, h) = self.page.text(t, size, weight, self.w, 0)?;
        self.add(Shape::Text(ink), None, Some(l), self.x, self.y, self.w, h);
        self.y += h + gap;
        Ok(())
    }
    fn heading(&mut self, t: &str) -> Result<()> {
        self.text(t, 16., 500, Ink::Text, 8.)
    }
    /// A heading between parts of a page.
    fn title(&mut self, t: &str) -> Result<()> {
        self.text(t, 16., 600, Ink::Text, 8.)
    }
    fn icon(&mut self, g: &str, a: Act, x: f32, y: f32) -> Result<()> {
        let (l, ..) = self.page.text(g, -17., 400, 24., 1)?;
        self.add(Shape::Icon, Some(a), Some(l), x, y, 24., 24.);
        Ok(())
    }
    fn button(&mut self, t: &str, a: Act, shape: Shape, x: f32, y: f32) -> Result<f32> {
        let (l, w, _) = self.page.text(t, 16., 500, 400., 1)?;
        let w = (w + 32.).max(100.);
        self.add(shape, Some(a), Some(l), x, y, w, 38.);
        Ok(w)
    }
    fn buttons(&mut self, b: &[(&str, Act)]) -> Result<()> {
        let mut x = self.x;
        for (t, a) in b {
            x += self.button(t, *a, Shape::Button(true), x, self.y)? + 8.
        }
        self.y += 38. + 24.;
        Ok(())
    }
    fn field(&mut self, k: Key, hint: &str, x: f32, w: f32, h: f32) -> Result<()> {
        let mut v = self.page.stored(k);
        if matches!(k, Key::Option("deepl_api_key" | "kagi_session")) {
            v = "\u{2022}".repeat(v.encode_utf16().count());
        }
        let (l, ..) = self.page.text(if v.is_empty() { hint } else { &v }, 16., 400, w - 24., (h < 44.) as u32)?;
        let y = self.y;
        self.add(Shape::Field(k), Some(Act::Edit(k)), Some(l), x, y, w, h).dim = v.is_empty();
        Ok(())
    }
    /// `None`: nothing was picked, and `hint` says what for.
    fn select(&mut self, a: Act, now: Option<&str>, hint: &str, x: f32, w: f32) -> Result<()> {
        let (l, ..) = self.page.text(now.unwrap_or(hint), 16., 400, w - 48., 1)?;
        let y = self.y;
        self.add(Shape::Select, Some(a), Some(l), x, y, w, 40.).dim = now.is_none();
        self.icon(DOWN, a, x + w - 34., y + 8.)
    }
    /// A name, what it does, and a switch. Without `act` it can't be used now.
    fn toggle(&mut self, act: Option<Act>, on: bool, name: &str, about: &str, gap: f32) -> Result<()> {
        let tw = self.w - 64.;
        let ((l, _, h1), (d, _, h2)) = (self.page.text(name, 16., 500, tw, 0)?, self.page.text(about, 14., 400, tw, 0)?);
        let (x, y, h) = (self.x, self.y, h1 + gap + h2);
        self.add(Shape::Text(Ink::Text), None, Some(l), x, y, tw, h1);
        self.add(Shape::Text(Ink::Muted), None, Some(d), x, y + h1 + gap, tw, h2);
        // A click anywhere in the row counts, like on a label.
        if act.is_some() {
            self.add(Shape::Blank, act, None, x, y, self.w, h);
        }
        self.add(Shape::Switch(on), act, None, x + self.w - 44., y + (h - 28.) / 2., 44., 28.).dim = act.is_none();
        self.y += h + 20.;
        Ok(())
    }
    /// A box around everything `f` adds.
    fn card(&mut self, shape: Shape, f: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        self.padded(shape, 16., f)
    }
    fn padded(&mut self, shape: Shape, by: f32, f: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let (n, y) = (self.items.len(), self.y);
        self.items.push(Item { shape, act: None, layout: None, x: self.x, y, w: self.w, h: 0., dim: false, marks: vec![] });
        (self.x, self.y, self.w) = (self.x + by, self.y + by, self.w - 2. * by);
        f(self)?;
        (self.x, self.y, self.w) = (self.x - by, self.y + by, self.w + 2. * by);
        self.items[n].h = self.y - y;
        Ok(())
    }
    fn line(&mut self) {
        self.add(Shape::Line, None, None, self.x, self.y, self.w, 1.);
    }

    fn tab(&mut self, tab: usize) -> Result<()> {
        let (version, report) = self.page.app.report.read().unwrap().clone();
        let restart = self.page.app.started.read().unwrap().as_ref().is_some_and(|then| self.s.needs_restart(then));
        match tab {
            0 => {
                self.heading("Quick Actions")?;
                self.padded(Shape::Card, 8., |b| {
                    let n = if (pop::area(b.page.owner).right - pop::area(b.page.owner).left) as f32 / b.page.scale > 1040. { 3 } else { 2 };
                    let w = (b.w - 8. * (n - 1) as f32) / n as f32;
                    let all = [
                        ("Notification Log", Svg::Log, Act::Details(LOG)),
                        ("Open Settings File", Svg::Log, Act::OpenFile),
                        ("Relaunch Discord", Svg::Restart, Act::Restart),
                        ("Open Settings Folder", Svg::Folder, Act::OpenFolder),
                        ("View Source Code", Svg::Github, Act::Source),
                        ("Check for Updates", Svg::Restart, Act::CheckUpdates),
                    ];
                    for (i, (t, g, a)) in all.iter().enumerate() {
                        let (l, ..) = b.page.text(t, 16., 400, w - 50., 1)?;
                        b.add(Shape::Pill(*g), Some(*a), Some(l), b.x + (i % n) as f32 * (w + 8.), b.y + (i / n) as f32 * 48., w, 40.);
                    }
                    b.y += all.len().div_ceil(n) as f32 * 48. - 8.;
                    Ok(())
                })?;
                self.y += 16.;
                self.line();
                self.y += 16.;
                self.heading("Settings")?;
                self.text("Hint: every plugin is on the Plugins page. These are about the client itself.", 14., 400, Ink::Muted, 20.)?;
                self.toggle(
                    Some(Act::Option("update_without_asking")),
                    self.s.update_without_asking,
                    "Automatically update",
                    "Automatically update cutecord without confirmation prompt",
                    8.,
                )?;
                self.toggle(
                    Some(Act::Option("disable_analytics")),
                    self.s.disable_analytics,
                    "Block Discord Analytics",
                    "Block Discord's tracking analytics",
                    8.,
                )?;
                for p in PLUGINS.iter().filter(|p| p.tags.contains(&CLIENT)) {
                    self.toggle(Some(Act::Plugin(p.id)), self.s.plugins.get(p.id) == Some(true), p.name, p.about, 8.)?
                }
                self.title("Notifications")?;
                self.text("Settings for Notifications sent by cutecord. This does NOT include Discord notifications (messages, etc)", 16., 400, Ink::Text, 8.)?;
                self.buttons(&[("Notification Settings", Act::Details(NOTES)), ("View Notification Log", Act::Details(LOG))])?;
                self.line();
                self.y += 16.;
                let commit = crate::update::revision().map_or_else(String::new, |id| format!(" ({})", &id[..8]));
                self.text(&format!("cutecord {}{commit} on Discord {version}", env!("CARGO_PKG_VERSION")), 12., 400, Ink::Muted, 0.)?;
            }
            1 => {
                let top = self.y;
                self.card(if restart { Shape::Warning } else { Shape::Card }, |b| {
                    if restart {
                        b.text("Restart required!", 16., 600, Ink::Text, 4.)?;
                        b.text("Restart now to apply new plugins and their settings", 14., 400, Ink::Text, 12.)?;
                        b.button("Restart", Act::Restart, Shape::Idle, b.x, b.y)?;
                        b.items.last_mut().unwrap().w = b.w;
                    } else {
                        b.text("Plugin Management", 16., 600, Ink::Text, 4.)?;
                        b.text("Press the cog wheel or info icon to get more info on a plugin", 14., 400, Ink::Text, 4.)?;
                        b.text("Plugins with a cog wheel have settings you can modify!", 14., 400, Ink::Text, 0.)?;
                    }
                    b.y = top + 128. - 16.;
                    Ok(())
                })?;
                self.y += 8.;
                self.elements_card()?;
                self.y += 20.;
                self.title("Filters")?;
                self.field(Key::Search, "Search for a plugin...", self.x, self.w, 40.)?;
                self.y += 48.;
                let half = (self.w - 10.) / 2.;
                self.select(Act::FilterMenu, Some(FILTERS[self.page.filter]), "Filter by Type", self.x, half)?;
                let tags = self.page.tags.join(", ");
                self.select(Act::TagMenu, (!tags.is_empty()).then_some(&tags), "Filter by Tags", self.x + half + 10., half)?;
                self.y += 40. + 20.;
                self.text("Plugins", 16., 600, Ink::Text, 16.)?;
                let (must, list): (Vec<_>, Vec<_>) = self.list().into_iter().partition(|p| REQUIRED.contains(&p.id));
                self.grid(&list, 9)?;
                self.y += 20.;
                self.line();
                self.y += 20.;
                self.text("Required Plugins", 16., 600, Ink::Text, 16.)?;
                self.grid(&must, 9)?;
            }
            2 => {
                self.card(Shape::Warning, |b| {
                    b.text("Warning", 16., 600, Ink::Text, 0.)?;
                    b.text("Importing a settings file will overwrite your current settings.", 14., 400, Ink::Text, 0.)
                })?;
                self.y += 8.;
                self.text("You can import and export your cutecord settings as a TOML file. This allows you to easily transfer your settings to another device, or recover your settings after reinstalling cutecord or Discord.", 16., 400, Ink::Text, 16.)?;
                self.title("Settings Export contains:")?;
                self.text("\u{2014} Plugin Settings\n\u{2014} TextReplace Rules\n\u{2014} Loading Quotes", 16., 400, Ink::Text, 16.)?;
                self.buttons(&[("Import Settings", Act::Import), ("Export Settings", Act::Export)])?;
                let note = NOTE.lock().unwrap().clone();
                if !note.is_empty() {
                    self.text(&note, 14., 500, Ink::Text, 8.)?;
                }
            }
            _ => {
                self.title("Patch Helper")?;
                self.text(&format!("What cutecord looked for in Discord {version} when it started. If an update moves something, it's listed as missing here, and everything else keeps working."), 14., 400, Ink::Muted, 16.)?;
                let mut buttons = vec![("Copy Report", Act::CopyReport)];
                if !crate::safe::allowed() {
                    self.text(
                        "Discord crashed the last time, so the newest features are off until the next update. You can also try them again now.",
                        14.,
                        400,
                        Ink::Text,
                        16.,
                    )?;
                    buttons.push(("Turn On and Relaunch", Act::Retry));
                }
                self.buttons(&buttons)?;
                self.card(Shape::Card, |b| {
                    for (n, (what, r)) in report.iter().enumerate() {
                        if n > 0 {
                            b.line();
                            b.y += 12.;
                        }
                        b.text(what, 16., 500, Ink::Text, 2.)?;
                        b.text(
                            &match r {
                                Ok(1) => "Found, 1 change".into(),
                                Ok(n) => format!("Found, {n} changes"),
                                Err(e) if e == crate::safe::WHY => "Turned off because Discord crashed".into(),
                                Err(e) => format!("Missing: {e}"),
                            },
                            14.,
                            400,
                            Ink::Muted,
                            12.,
                        )?;
                    }
                    b.y -= 12.;
                    Ok(())
                })?;
            }
        }
        Ok(())
    }
    /// The plugins that fit the search and both filters, those with a star first.
    fn list(&self) -> Vec<&'static Info> {
        let (s, p) = (self.s, self.page);
        let star = |i: &Info| s.favorites.iter().any(|f| f == i.id);
        let mut l: Vec<&'static Info> = PLUGINS
            .iter()
            .filter(|i| {
                !i.tags.contains(&CLIENT)
                    && p.tags.iter().all(|t| i.tags.contains(t))
                    && fits(i, &p.search)
                    && match p.filter {
                        1 => star(i),
                        2 => s.plugins.get(i.id) == Some(true),
                        3 => s.plugins.get(i.id) == Some(false),
                        4 => p.new.contains(&i.id),
                        _ => true,
                    }
            })
            .collect();
        l.sort_by_key(|i| !star(i));
        l
    }
    fn grid(&mut self, list: &[&'static Info], most: u8) -> Result<()> {
        const GAP: f32 = 16.;
        const HIGH: f32 = 96.;
        if list.is_empty() {
            return self.text("No plugins meet the search criteria.", 14., 400, Ink::Text, 0.);
        }
        let n = ((self.w + GAP) / (250. + GAP)).floor().clamp(1., most as f32);
        let w = (self.w - GAP * (n - 1.)) / n;
        for (i, p) in list.iter().enumerate() {
            let (x, y) = (self.x + (i % n as usize) as f32 * (w + GAP), self.y + (i / n as usize) as f32 * (HIGH + GAP));
            let must = REQUIRED.contains(&p.id);
            self.add(Shape::Card, must.then_some(Act::Required(p.id)), None, x, y, w, HIGH);
            let new = !must && self.page.new.contains(&p.id);
            let room = w - 24. - 44. - 8. - 24. - 16. - if new { 44. } else { 0. };
            let (l, tw, h) = self.page.text(p.name, 16., 700, room, 1)?;
            self.add(Shape::Text(Ink::Text), None, Some(l), x + 12., y + 12. + (28. - h) / 2., room, h).dim = must;
            if new {
                let (l, ..) = self.page.text("NEW", 12., 500, 40., 1)?;
                self.add(Shape::New, None, Some(l), x + 12. + tw.min(room) + 8., y + 18., 36., 16.);
            }
            self.add(
                Shape::Svg(if OPTIONS.iter().any(|o| o.plugin == p.id) { Svg::Cog } else { Svg::Info }),
                Some(Act::Details(p.id)),
                None,
                x + w - 12. - 44. - 16. - 24.,
                y + 14.,
                24.,
                24.,
            )
            .dim = must;
            self.add(Shape::Switch(self.s.plugins.get(p.id) == Some(true)), (!must).then_some(Act::Plugin(p.id)), None, x + w - 12. - 44., y + 12., 44., 28.)
                .dim = must;
            let (l, _, h) = self.page.text(p.about, 14., 400, w - 24., 2)?;
            self.add(Shape::Text(Ink::Text), None, Some(l), x + 12., y + 47., w - 24., h.min(38.)).dim = must;
        }
        self.y += list.len().div_ceil(n as usize) as f32 * (HIGH + GAP) - GAP;
        Ok(())
    }

    fn dialog(&mut self, p: &'static Info) -> Result<()> {
        let (l, _, h) = self.page.text(p.name, 20., 600, self.w - 160., 1)?;
        self.add(Shape::Text(Ink::Text), None, Some(l), self.x, self.y + (32. - h) / 2., self.w - 160., h);
        let end = self.x + self.w;
        self.icon(CLOSE, Act::Close, end - 24., self.y + 4.)?;
        let star = self.s.favorites.iter().any(|f| f == p.id);
        // EditMessages is cutecord's own, so Vencord's site knows nothing of it.
        let links = [
            Some((Svg::Star(star), Act::Favorite(p.id))),
            (p.id != "edit_messages").then_some((Svg::Website, Act::Website(p.name))),
            Some((Svg::Github, Act::Source)),
        ];
        let mut x = end - 40.;
        for (g, a) in links.into_iter().flatten().rev() {
            x -= 32.;
            self.add(Shape::Round(g), Some(a), None, x, self.y, 32., 32.);
            x -= 3.;
        }
        self.y += 32. + 8.;
        self.text(p.about, 14., 400, Ink::Text, 8.)?;
        let mut x = self.x;
        for t in p.tags {
            let (l, w, h) = self.page.text(t, 14., 400, 200., 1)?;
            if x + w + 26. > end {
                (x, self.y) = (self.x, self.y + h + 18.)
            }
            self.add(Shape::Chip, None, Some(l), x, self.y, w + 26., h + 14.);
            x += w + 30.;
        }
        self.y += if p.tags.is_empty() { 16. } else { 32. + 16. };
        self.text("Authors", 20., 600, Ink::Text, 8.)?;
        for (n, a) in crate::authors::of(p.id).iter().take(6).enumerate() {
            let x = self.x + n as f32 * 20.;
            // They overlap, each cut out where the next one is. A dot fills two thirds of its place.
            if n > 0 {
                let c = self.page.raised(PANEL);
                self.add(Shape::Dot(c), None, None, x - 9., self.y - 9., 42., 42.);
            }
            self.face(a, Some(Act::Author(a)), x, self.y, 24.)?
        }
        self.y += 24. + 16.;
        match p.id {
            "fix_images_quality" => self.card(Shape::Card, |b| {
                b.text("The default behaviour is the following:", 14., 400, Ink::Text, 4.)?;
                b.text("\u{2014} In chat, optimised but full resolution images will be loaded.\n\u{2014} In the image modal, the original image will be loaded.", 14., 400, Ink::Text, 8.)?;
                b.text("You can also enable original image in chat, but beware of the following caveats:", 14., 400, Ink::Text, 4.)?;
                b.text("\u{2014} Animated images (GIF, WebP, etc.) in chat will always animate, regardless of if the App is focused.\n\u{2014} May cause lag.", 14., 400, Ink::Text, 0.)
            }).map(|_| self.y += 16.)?,
            "show_hidden_channels" => self.card(Shape::Warning, |b| {
                b.text("Limited Functionality", 16., 600, Ink::Text, 8.)?;
                b.text("Discord patched most of this plugin's functionality. Hidden channels now show up as \"No Access\" instead, and seeing things like the name, topic, or people with access is no longer possible.", 14., 400, Ink::Text, 8.)?;
                b.text("There is nothing we can do to fix this. However, you can still know that channels exist and see who's connected to private voice channels.", 14., 400, Ink::Text, 0.)
            }).map(|_| self.y += 16.)?,
            // Vencord has this above Discord's own list of experiments.
            "experiments" => self.card(Shape::Warning, |b| {
                b.text("Hold on!!", 16., 600, Ink::Text, 8.)?;
                b.text("Experiments are unreleased Discord features. They might not work, or even break your client or get your account disabled.", 14., 400, Ink::Text, 8.)?;
                b.text("Only use experiments if you know what you're doing. cutecord is not responsible for any damage caused by enabling experiments. If you don't know what an experiment does, ignore it. Do not ask us what experiments do either, we probably don't know.", 14., 400, Ink::Text, 8.)?;
                b.text("You cannot use server-side features like checking the \"Send to Client\" box.", 14., 700, Ink::Text, 0.)
            }).map(|_| self.y += 16.)?,
            _ => {}
        }
        self.text("Settings", 20., 600, Ink::Text, 8.)?;
        let options: Vec<_> = OPTIONS.iter().filter(|o| o.plugin == p.id).collect();
        if options.is_empty() {
            return self.text("There are no settings for this plugin.", 14., 400, Ink::Text, 0.);
        }
        for o in options {
            match o.id {
                "deepl_api_key" if !self.s.translate_service.starts_with("deepl") => continue,
                "kagi_session" if self.s.translate_service != "kagi" => continue,
                _ => {}
            }
            if o.kind == Kind::Languages {
                self.button(o.name, Act::Languages, Shape::Button(true), self.x, self.y)?;
                self.y += 38. + 20.;
                continue;
            }
            if o.kind == Kind::Switch {
                let off = o.id == "allow_badge_tracking" && !self.s.disable_analytics;
                self.toggle((!off).then_some(Act::Option(o.id)), self.s.option(o.id), o.name, o.about, 4.)?;
                continue;
            }
            if o.kind == Kind::Rules {
                self.rules()?;
                continue;
            }
            self.option(o)?;
        }
        self.y -= 20.;
        Ok(())
    }
    /// One that isn't just on or off.
    fn option(&mut self, o: &Opt) -> Result<()> {
        {
            self.text(o.name, 16., 500, Ink::Text, 4.)?;
            if !o.about.is_empty() {
                self.text(o.about, 14., 400, Ink::Muted, 8.)?
            }
            let v = self.s.text(o.id);
            match o.kind {
                Kind::Choice(c) => {
                    self.select(Act::Choose(o.id), c.iter().find(|c| c.0 == v).map(|c| c.1), "Select an option", self.x, self.w)?;
                    self.y += 40.
                }
                Kind::Slider(c) => {
                    let step = (self.w - 24.) / (c.len() - 1) as f32;
                    for (n, (_, t)) in c.iter().enumerate() {
                        let (l, w, h) = self.page.text(t, 12., 500, 60., 1)?;
                        self.add(Shape::Text(Ink::Muted), None, Some(l), self.x + 12. + n as f32 * step - w / 2., self.y, w + 1., h);
                    }
                    self.y += 20.;
                    let now = c.iter().position(|c| c.0 == v || c.0.parse::<f32>().is_ok_and(|a| Ok(a) == v.parse())).unwrap_or(0);
                    self.add(Shape::Slider(c.len(), now), Some(Act::Slide(o.id)), None, self.x + 12., self.y, self.w - 24., 28.);
                    self.y += 28.;
                }
                Kind::Lines => {
                    self.field(Key::Option(o.id), "Enter a value", self.x, self.w, AREA)?;
                    self.y += AREA
                }
                Kind::Ids if o.plugin == "no_reply_mention" => {
                    self.field(Key::Option(o.id), "Enter a value", self.x, self.w, AREA)?;
                    self.y += AREA
                }
                _ => {
                    self.field(Key::Option(o.id), if v.parse::<u32>().is_ok() { "Enter a number" } else { "Enter a value" }, self.x, self.w, 40.)?;
                    self.y += 40.;
                    if self.page.edit.as_ref().is_some_and(|e| e.key == Key::Option(o.id) && self.s.bad(o.id, &e.text())) {
                        self.y += 8.;
                        self.text("Invalid input provided", 14., 400, Ink::Danger, 0.)?;
                    }
                }
            }
            self.y += 20.;
        }
        Ok(())
    }
    fn notifications(&mut self) -> Result<()> {
        self.icon(CLOSE, Act::Close, self.x + self.w - 24., self.y + 4.)?;
        self.y += 4.;
        self.text(NOTES, 20., 600, Ink::Text, 24.)?;
        for o in NOTIFICATIONS {
            let n = self.items.len();
            self.option(o)?;
            // Windows decides those itself.
            if self.s.notification_style == "always" && matches!(o.id, "notification_position" | "notification_timeout") {
                for i in &mut self.items[n..] {
                    (i.act, i.dim) = (None, true)
                }
            }
        }
        self.y -= 20.;
        Ok(())
    }
    /// Every notification there was, the newest first.
    fn log(&mut self) -> Result<()> {
        self.icon(CLOSE, Act::Close, self.x + self.w - 24., self.y + 4.)?;
        self.y += 4.;
        self.text(LOG, 20., 600, Ink::Text, 16.)?;
        let all = notify::log();
        let w = self.button("Notification Settings", Act::Details(NOTES), Shape::Button(true), self.x, self.y)?;
        self.button("Clear Notification Log", Act::ClearLog, Shape::Danger, self.x + w + 8., self.y)?;
        self.y += 38. + 24.;
        if all.is_empty() {
            if let Some(i) = self.items.last_mut() {
                (i.act, i.dim) = (None, true)
            }
            return self.text("No notifications yet", 16., 400, Ink::Text, 8.);
        }
        // Without an end to them, the last few hundred are enough to look at.
        for n in all.iter().take(LOGGED) {
            let (x, y, w) = (self.x, self.y, self.w);
            self.add(Shape::Card, None, None, x, y, w, 104.);
            let left = if let Some(u) = &n.icon {
                let p = self.page.app.faces.lock().unwrap().get(u).cloned().flatten();
                let at = p.map_or(usize::MAX, |p| {
                    let mut l = self.page.pictures.borrow_mut();
                    l.push(p);
                    l.len() - 1
                });
                self.add(Shape::Image(at, 6.), None, None, x + 20., y + 20., 64., 64.);
                104.
            } else {
                20.
            };
            let cw = w - left - 20.;
            let (l, _, h) = self.page.text(&n.title.to_uppercase(), 16., 600, cw - 32., 1)?;
            self.add(Shape::Text(Ink::Text), None, Some(l), x + left, y + 20., cw - 32., h);
            self.add(Shape::Svg(Svg::Dismiss), Some(Act::Unlog(n.id)), None, x + w - 44., y + 20., 24., 24.);
            let (l, _, h) = self.page.text(&n.body, 16., 400, cw, 1)?;
            self.add(Shape::Text(Ink::Text), None, Some(l), x + left, y + 44., cw, h);
            let when = crate::server::moment(n.id / 1000, "f").unwrap_or_default();
            let (l, tw, h) = self.page.text(&when, 12.8, 300, cw, 1)?;
            self.add(Shape::Text(Ink::Text), None, Some(l), x + w - 20. - tw, y + 66., tw + 1., h);
            self.y += 120.
        }
        self.y -= 16.;
        Ok(())
    }

    /// Somebody's avatar, or a stand-in until it's there.
    fn face(&mut self, name: &str, act: Option<Act>, x: f32, y: f32, size: f32) -> Result<()> {
        let url = self.page.app.authors.lock().unwrap().get(name).and_then(|p| p.as_ref().map(|p| p.picture.clone()));
        if let Some(p) = url.and_then(|u| self.page.app.faces.lock().unwrap().get(&u).cloned().flatten()) {
            let n = {
                let mut l = self.page.pictures.borrow_mut();
                l.push(p);
                l.len() - 1
            };
            self.add(Shape::Image(n, size / 2.), act, None, x, y, size, size);
            return Ok(());
        }
        let (l, ..) = self.page.text(&name.chars().take(1).collect::<String>().to_uppercase(), size / 2., 500, size, 1)?;
        self.add(Shape::Initial, act, Some(l), x, y, size, size);
        Ok(())
    }
    fn elements_card(&mut self) -> Result<()> {
        let n = self.items.len();
        self.card(Shape::Card, |b| {
            b.add(Shape::Svg(Svg::Next), None, None, b.x + b.w - 24., b.y + 6., 24., 24.);
            b.text("Manage plugin UI elements", 16., 600, Ink::Text, 0.)?;
            b.text("Allows you to hide buttons you don't like", 12., 400, Ink::Text, 0.)
        })?;
        self.items[n].act = Some(Act::Details(ELEMENTS));
        Ok(())
    }
    /// Which buttons plugins add to Discord.
    fn elements(&mut self) -> Result<()> {
        self.icon(CLOSE, Act::Close, self.x + self.w - 24., self.y + 4.)?;
        self.y += 4.;
        self.text("Manage plugin UI elements", 20., 600, Ink::Text, 24.)?;
        let mut raw = vec![];
        if self.s.plugins.message_logger {
            raw.push(("MessageLogger", Svg::History, "history_button"))
        }
        let mut bar = vec![];
        if self.s.plugins.silent_message_toggle {
            bar.push(("SilentMessageToggle", Svg::SilentMessage, "silent_message_button"))
        }
        if self.s.plugins.translate {
            raw.push(("Translate", Svg::Translate, "translate_button"));
            bar.push(("Translate", Svg::Translate, "translate_chat_button"))
        }
        if self.s.plugins.view_raw {
            raw.push(("ViewRaw", Svg::Raw, "raw_button"))
        }
        for (title, about, all) in [
            ("Chatbar Buttons", "These are the buttons on the right side of the chat input bar", bar),
            ("Message Popover Buttons", "These are the floating buttons on the right when you hover over a message", raw),
        ] {
            self.text(title, 20., 600, Ink::Text, 8.)?;
            self.text(about, 14., 400, Ink::Muted, 20.)?;
            if all.is_empty() {
                self.text("Buttons of enabled plugins will appear here.", 16., 500, Ink::Muted, 16.)?;
            }
            for (name, icon, option) in all {
                self.add(Shape::Svg(icon), None, None, self.x, self.y + 4., 20., 20.);
                let (l, _, h) = self.page.text(name, 16., 600, self.w - 100., 1)?;
                self.add(Shape::Text(Ink::Text), None, Some(l), self.x + 36., self.y + (28. - h) / 2., self.w - 100., h);
                self.add(Shape::Switch(self.s.option(option)), Some(Act::Option(option)), None, self.x + self.w - 44., self.y, 44., 28.);
                self.y += 28. + 16.;
            }
            self.y += 16.;
        }
        self.y -= 32.;
        Ok(())
    }
    /// An author's window: everything they made, as on the page.
    fn author(&mut self, name: &'static str) -> Result<()> {
        let at = self.items.len();
        self.face(name, None, self.x, self.y, 32.)?;
        // Their name is on a plate that goes on behind the avatar.
        let (l, w, h) = self.page.text(&self.page.app.name_of(name), 20., 600, self.w - 180., 1)?;
        self.items
            .insert(at, Item { shape: Shape::Plate, act: None, layout: None, x: self.x, y: self.y, w: 32. + 10. + w + 16., h: 32., dim: false, marks: vec![] });
        self.add(Shape::Text(Ink::Text), None, Some(l), self.x + 42., self.y + (32. - h) / 2., self.w - 180., h);
        self.icon(CLOSE, Act::Close, self.x + self.w - 24., self.y + 4.)?;
        let links = self.page.app.links_of(name).unwrap_or_default();
        let mut x = self.x + self.w - 40.;
        for (g, a) in [links.github.map(|_| (Svg::Github, Act::Github)), links.site.map(|_| (Svg::Website, Act::Site))].into_iter().flatten() {
            x -= 32.;
            self.add(Shape::Round(g), Some(a), None, x, self.y, 32., 32.);
            x -= 3.;
        }
        self.y += 32. + 8.;
        let all = crate::authors::plugins(name);
        let link = if crate::authors::vencord(name) { Act::Vencord } else { Act::Source };
        let (mut x, mut high) = (self.x, 0f32);
        for (t, act) in
            [("This person has", None), ("contributed", Some(link)), (&*format!("to {} plugin{}!", all.len(), if all.len() == 1 { "" } else { "s" }), None)]
        {
            let (l, w, h) = self.page.text(t, 14., 400, self.w, 1)?;
            self.add(Shape::Text(if act.is_some() { Ink::Link } else { Ink::Text }), act, Some(l), x, self.y, w + 1., h);
            (x, high) = (x + w + 4., h);
        }
        self.y += high + 16.;
        self.grid(&all, 1)
    }

    /// TextReplace: something to try the rules on, then simple rules and those with regular expressions.
    fn rules(&mut self) -> Result<()> {
        let all = &self.s.text_replace;
        self.heading("Rule Tester")?;
        self.field(Key::Try, "Type a message to test rules on", self.x, self.w, 40.)?;
        self.y += 46.;
        let result = crate::plugins::outgoing::replace(&self.page.attempt, all);
        let (l, ..) = self.page.text(if result.is_empty() { "Message with rules applied" } else { &result }, 16., 400, self.w - 24., 1)?;
        self.add(Shape::Select, None, Some(l), self.x, self.y, self.w, 40.).dim = true;
        self.y += 40. + 20.;
        for (regex, title, about) in [
            (false, "Simple Replacements", "Simple find and replace rules. For example, find 'brb' and replace it with 'be right back'"),
            (
                true,
                "Regex Replacements",
                "More powerful replacements using Regular Expressions. This section is for advanced users. If you don't understand it, just ignore it",
            ),
        ] {
            self.heading(title)?;
            self.text(about, 14., 400, Ink::Text, 8.)?;
            self.field(Key::Find(regex), "Search for a rule...", self.x, self.w, 40.)?;
            self.y += 48.;
            let find = self.page.find[regex as usize].trim().to_lowercase();
            let mine: Vec<(usize, usize, &Rule)> = all.iter().enumerate().filter(|r| r.1.regex == regex).enumerate().map(|(i, (n, r))| (i, n, r)).collect();
            let shown: Vec<_> = mine
                .iter()
                .filter(|(.., r)| find.is_empty() || [&r.name, &r.find, &r.replace, &r.only_if_includes].iter().any(|t| t.to_lowercase().contains(&find)))
                .collect();
            if shown.is_empty() && !find.is_empty() {
                self.text("No rules match your search criteria.", 14., 400, Ink::Text, 8.)?
            }
            let to = self.page.grip.and_then(|g| Some((g.0, g.2?))).filter(|g| all.get(g.0).is_some_and(|r| r.regex == regex));
            for (i, n, r) in shown {
                if to.is_some_and(|t| t.1 == *n) {
                    self.add(Shape::Drop, None, None, self.x, self.y - 5., self.w, 2.);
                }
                let open = self.page.open.contains(n);
                let (x, w) = (self.x, self.w);
                self.padded(Shape::Card, 0., |b| {
                    let name = if !r.name.is_empty() {
                        r.name.clone()
                    } else if r.find.is_empty() {
                        format!("Empty Rule {}", i + 1)
                    } else {
                        format!("Rule {} - {}", i + 1, r.find)
                    };
                    let (l, _, h) = b.page.text(&name, 16., 500, w - 80., 1)?;
                    b.add(Shape::Entry(open), Some(Act::Rule(*n)), None, x + 4., b.y + 4., w - 8., h + 24.);
                    b.add(Shape::Text(Ink::Text), None, Some(l), x + 20., b.y + 16., w - 80., h).dim = to.is_some_and(|t| t.0 == *n);
                    let (l, ..) = b.page.text(if open { DOWN } else { RIGHT }, -14., 400, 24., 1)?;
                    b.add(Shape::Icon, None, Some(l), x + w - 44., b.y + 16. + (h - 24.) / 2., 24., 24.);
                    b.y += h + 32.;
                    if !open {
                        return Ok(());
                    }
                    b.y += 8.;
                    for (f, (label, hint)) in [
                        ("Name", "An optional name to help you identify this rule."),
                        ("Find", if regex { "The regex pattern" } else { "The text to replace" }),
                        ("Replace", "The text to replace the found text with"),
                        ("Only if includes", "Optionally, only apply this rule if the message includes this text."),
                    ]
                    .iter()
                    .enumerate()
                    {
                        let (l, _, h) = b.page.text(label, 16., 500, 130., 1)?;
                        b.add(Shape::Text(Ink::Text), None, Some(l), x + 16., b.y + (40. - h) / 2., 130., h);
                        b.field(Key::Rule(*n, f as u8), hint, x + 16. + 130., w - 32. - 130., 40.)?;
                        b.y += 44.;
                    }
                    if let Some(e) = regex.then(|| crate::plugins::outgoing::pattern(&r.find).err()).flatten().filter(|_| !r.find.is_empty()) {
                        (b.x, b.w) = (x + 16., w - 32.);
                        b.text(&e, 14., 400, Ink::Danger, 0.)?;
                        (b.x, b.w) = (x, w);
                    }
                    b.y += 8.;
                    b.button("Delete Rule", Act::DropRule(*n), Shape::Danger, x + 16., b.y)?;
                    b.items.last_mut().unwrap().w = w - 32.;
                    b.y += 38. + 16.;
                    Ok(())
                })?;
                self.y += 8.;
            }
            if to.is_some_and(|t| mine.last().is_some_and(|l| t.1 == l.1 + 1)) {
                self.add(Shape::Drop, None, None, self.x, self.y - 5., self.w, 2.);
            }
            let ready = mine.last().is_none_or(|(.., r)| !r.find.is_empty());
            self.button("Add Rule", Act::AddRule(regex), Shape::Button(true), self.x, self.y)?;
            let b = self.items.last_mut().unwrap();
            (b.w, b.dim) = (self.w, !ready);
            if !ready {
                b.act = None
            }
            self.y += 38. + 20.;
        }
        Ok(())
    }
}

/// Whether a search finds a plugin: in its name, the capitals of it (BF finds BetterFolders), or what it does.
fn fits(p: &Info, search: &str) -> bool {
    let find = search.to_lowercase();
    find.is_empty()
        || p.name.to_lowercase().contains(&find)
        || p.name.chars().filter(char::is_ascii_uppercase).collect::<String>().to_lowercase().contains(&find)
        || p.about.to_lowercase().contains(&find)
}

/// Plugins this PC first saw in the last two days. After a fresh install that's all of them, so none counts.
fn new_plugins() -> Vec<&'static str> {
    let file = crate::settings::dir().join("plugins-seen.json");
    let old: std::collections::BTreeMap<String, u64> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let now = crate::state::now_secs();
    let seen: std::collections::BTreeMap<String, u64> = PLUGINS.iter().map(|p| (p.id.into(), old.get(p.id).copied().unwrap_or(now))).collect();
    if seen != old {
        if let Ok(b) = serde_json::to_vec(&seen) {
            let _ = std::fs::write(file, b);
        }
    }
    let new: Vec<_> = PLUGINS.iter().map(|p| p.id).filter(|p| seen[*p] + 2 * 24 * 3600 > now).collect();
    if new.len() == PLUGINS.len() {
        vec![]
    } else {
        new
    }
}

/// Asks whether to restart now.
fn restart(app: &App, blocks: Vec<Block>) {
    pop::send(
        app,
        pop::Show::Dialog(Dialog {
            title: "Restart Required".into(),
            about: Some("A restart is required to apply this change".into()),
            width: 440.,
            blocks,
            buttons: vec![("Restart now".into(), Press::Restart), ("Later!".into(), Press::Close)],
            ..Default::default()
        }),
    );
}

/// Asks for a file and exports to or imports from it, on its own thread: a dialog must not hold up the page.
fn transfer(app: Arc<App>, owner: HWND, page: HWND, export: bool) {
    let (owner, page) = (owner.0 as isize, page.0 as isize);
    std::thread::spawn(move || unsafe {
        use windows::Win32::{
            System::Com::*,
            UI::Shell::{Common::COMDLG_FILTERSPEC, *},
        };
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let pick = || -> Result<std::path::PathBuf> {
            let d: IFileDialog = if export {
                CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?.cast()?
            } else {
                CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?.cast()?
            };
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("cutecord settings"), pszSpec: w!("*.toml") }])?;
            d.SetDefaultExtension(w!("toml"))?;
            if export {
                d.SetFileName(w!("cutecord-settings.toml"))?
            }
            d.Show(Some(HWND(owner as _)))?;
            let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let p = name.to_string().map(Into::into);
            CoTaskMemFree(Some(name.0 as _));
            Ok(p?)
        };
        // Cancelled.
        let Ok(path) = pick() else { return };
        let done = if export {
            toml::to_string_pretty(&app.s())
                .map_err(anyhow::Error::from)
                .and_then(|t| Ok(std::fs::write(&path, t)?))
                .map(|_| format!("Exported to {}", path.display()))
        } else {
            std::fs::read_to_string(&path).map_err(anyhow::Error::from).and_then(|t| Settings::import(&t)).map(|new| {
                let mut s = app.settings.write().unwrap();
                s.replace_settings(new);
                s.save();
                drop(s);
                let current = app.s();
                crate::relations::switched(&app);
                app.raw_button(&current, app.pid.load(Ordering::Relaxed));
                app.style_chat_bar();
                if !current.plugins.translate {
                    crate::translate::clear(&app)
                }
                "Imported. Some plugins need a restart.".to_string()
            })
        };
        *NOTE.lock().unwrap() = done.unwrap_or_else(|e| format!("That didn't work: {e:#}"));
        let _ = PostMessageW(Some(HWND(page as _)), REFRESH, WPARAM(0), LPARAM(0));
    });
}

/// What happens to the window of a plugin or an author. False: nothing of the page's.
pub fn over(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> bool {
    with(|p| p.dialog.is_some() && p.front() == h && p.event(m, w, l)) == Some(true)
}

extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR => return LRESULT(1),
        _ => {}
    }
    // With a window open, that gets everything.
    if with(|p| if p.dialog.is_some() && !matches!(m, WM_PAINT | REFRESH) { m != WM_KILLFOCUS } else { p.event(m, w, l) }) == Some(true) {
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn searches_like_vencord() {
        let hit = |id, t| fits(info(id).unwrap(), t);
        assert!(hit("text_replace", "TextR") && hit("text_replace", "tr") && hit("no_f1", "help bind") && hit("no_f1", ""));
        // Tags have their own filter.
        assert!(!hit("no_f1", "utility"));
    }
    /// Draws every page off-screen, without Discord: `CUTECORD_TEST_SHOTS=folder cargo test pages`.
    #[test]
    fn pages_draw() {
        let Some(out) = std::env::var_os("CUTECORD_TEST_SHOTS") else { return };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _in = rt.enter();
        let app = crate::app::App::new(Settings::busy()).unwrap();
        if let Some(p) = std::env::var_os("CUTECORD_TEST_EXE").and_then(|e| crate::scan::Pe::open(std::path::Path::new(&e)).ok()) {
            *app.fonts.write().unwrap() = p.fonts("gg sans").iter().map(|(a, n)| p.bytes(*a, *n).unwrap().to_vec()).collect()
        }
        *app.started.write().unwrap() = Some(Settings::busy());
        *app.report.write().unwrap() = (
            "2.0.101989".into(),
            vec![("Connection".into(), Ok(1)), ("Settings section".into(), Ok(12)), ("DisableCallIdle".into(), Err("call idle: found 0 checks".into()))],
        );
        unsafe {
            let owner = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("test"), WS_POPUP, -9000, 100, 1000, 700, None, None, None, None)
                .unwrap();
            create(app, owner).unwrap();
            std::env::set_var("CUTECORD_DIR", std::env::temp_dir().join("cutecord-page-test"));
            let _ = std::fs::create_dir_all(crate::settings::dir());
            type Step = fn(&mut Page);
            let steps: &[(&str, usize, Step)] = &[
                ("main", 0, |_| {}),
                ("main_end", 0, |p| p.base.scroll = p.base.end()),
                ("notifications", 0, |p| {
                    p.act(Act::Details(NOTES), 0., 0.);
                    let l = &p.dialog.as_ref().unwrap().1;
                    let x = l.items.iter().find(|i| i.act == Some(Act::Slide("notification_timeout"))).map(|i| l.x + i.x + i.w * 0.99).unwrap();
                    p.slid("notification_timeout", x);
                    assert_eq!(p.app.s().notification_timeout, 20000);
                }),
                ("notifications_always", 0, |p| {
                    p.change(|s| s.notification_style = "always".into());
                    p.build().unwrap();
                    let has = |p: &Page, a| p.dialog.as_ref().unwrap().1.items.iter().any(|i| i.act == Some(a));
                    assert!(!has(p, Act::Slide("notification_timeout")) && !has(p, Act::Choose("notification_position")));
                    assert!(has(p, Act::Slide("notification_log")) && has(p, Act::Choose("notification_style")));
                    let l = &mut p.dialog.as_mut().unwrap().1;
                    l.scroll = l.end();
                }),
                ("log_empty", 0, |p| {
                    p.change(|s| s.notification_style = "not-focused".into());
                    p.act(Act::Close, 0., 0.);
                    let _ = std::fs::remove_file(crate::settings::dir().join("notifications.json"));
                    p.act(Act::Details(LOG), 0., 0.);
                }),
                ("log", 0, |p| {
                    let face = "https://cdn.discordapp.com/embed/avatars/0.png";
                    p.app.faces.lock().unwrap().insert(face.into(), Some(crate::draw::Picture::blank()));
                    for (n, body) in ["ann.example removed you as a friend.", "You were removed from the group Us.", "x"].iter().enumerate() {
                        let note = notify::Note {
                            title: "Relationship Notifier".into(),
                            body: body.repeat(1 + 40 * (n / 2)),
                            icon: (n == 0).then(|| face.into()),
                            profile: None,
                        };
                        notify::keep(&note, 3)
                    }
                    notify::keep(&notify::Note::default(), 0);
                    let all = notify::log();
                    assert!(all.len() == 3 && all[0].id > all[1].id && all[0].body.starts_with('x'));
                    notify::keep(&notify::Note { title: "gone".into(), ..Default::default() }, notify::ALL);
                    p.logged();
                    p.act(Act::Unlog(notify::log()[0].id), 0., 0.);
                    assert_eq!(notify::log(), all);
                    p.logged();
                    assert_eq!(p.dialog.as_ref().unwrap().1.items.iter().filter(|i| matches!(i.act, Some(Act::Unlog(_)))).count(), 3);
                }),
                ("plugins", 1, |p| p.act(Act::Close, 0., 0.)),
                ("plugins_end", 1, |p| p.base.scroll = p.base.end()),
                ("backup", 2, |_| NOTE.lock().unwrap().clear()),
                ("patches", 3, |_| {}),
                ("dialog", 1, |p| p.act(Act::Details("message_logger"), 0., 0.)),
                ("choice", 1, |p| {
                    p.act(Act::Close, 0., 0.);
                    p.act(Act::Details("show_me_your_name"), 0., 0.);
                    p.act(Act::Choose("name_mode"), 0., 0.)
                }),
                ("translate", 1, |p| {
                    p.act(Act::Close, 0., 0.);
                    p.act(Act::Details("translate"), 0., 0.);
                }),
                ("text", 1, |p| {
                    p.act(Act::Close, 0., 0.);
                    p.act(Act::Details("fake_nitro"), 0., 0.)
                }),
                ("sliders", 1, |p| {
                    p.act(Act::Close, 0., 0.);
                    p.act(Act::Details("who_reacted"), 0., 0.);
                    // The middle of a slider with steps from 1 to 10.
                    let l = &p.dialog.as_ref().unwrap().1;
                    let x = l.items.iter().find(|i| i.act == Some(Act::Slide("reaction_limit"))).map(|i| l.x + i.x + i.w * 0.45).unwrap();
                    p.slid("reaction_limit", x);
                    assert_eq!(p.app.s().reaction_limit, 5);
                    p.edit = Some(Edit { key: Key::Option("reactor_limit"), text: wide("x"), at: 1, from: 1, shift: 0. });
                    p.store();
                }),
                ("lines", 1, |p| {
                    p.edit = None;
                    p.act(Act::Close, 0., 0.);
                    p.act(Act::Details("loading_quotes"), 0., 0.);
                    p.change(|s| s.set_text("loading_quotes", "one|two"));
                    p.act(Act::Edit(Key::Option("loading_quotes")), 0., 0.);
                    for _ in 0..4 {
                        p.key(VK_RETURN);
                    }
                    p.char(b'x' as u16);
                    assert!(p.area().is_some() && p.app.s().loading_quotes.len() == 2);
                    p.reveal();
                    let l = &mut p.dialog.as_mut().unwrap().1;
                    l.scroll = l.end();
                }),
                ("about", 1, |p| {
                    p.done();
                    p.act(Act::Close, 0., 0.);
                    p.act(Act::Details("fix_images_quality"), 0., 0.);
                    p.hover = Some(Act::Favorite("fix_images_quality"))
                }),
                ("author", 1, |p| {
                    p.act(Act::Close, 0., 0.);
                    p.act(Act::Details("no_track"), 0., 0.);
                    p.act(Act::Author("Cynosphere"), 0., 0.);
                }),
                ("silent_message", 1, |p| {
                    p.leave();
                    p.leave();
                    p.act(Act::Details("silent_message_toggle"), 0., 0.);
                    assert!(!p.app.s().silent_message_persist && p.app.s().silent_message_auto_disable);
                }),
                ("elements", 1, |p| {
                    p.leave();
                    p.act(Act::Details(ELEMENTS), 0., 0.);
                    assert!(p.app.s().silent_message_button);
                    p.act(Act::Option("silent_message_button"), 0., 0.);
                    assert!(!p.app.s().silent_message_button);
                    p.act(Act::Option("raw_button"), 0., 0.);
                    assert!(!p.app.s().raw_button);
                    p.act(Act::Option("translate_button"), 0., 0.);
                    p.act(Act::Option("translate_chat_button"), 0., 0.);
                    assert!(!p.app.s().translate_button && !p.app.s().translate_chat_button);
                }),
                ("experiments", 1, |p| {
                    p.leave();
                    p.leave();
                    p.act(Act::Details("experiments"), 0., 0.);
                }),
                ("authors", 1, |p| {
                    // Back to the plugin the author was opened from, then to the page.
                    p.act(Act::Close, 0., 0.);
                    p.act(Act::Details("no_track"), 0., 0.);
                    p.act(Act::Author(crate::authors::ME), 0., 0.);
                    p.act(Act::Close, 0., 0.);
                    assert_eq!(p.dialog.as_ref().unwrap().0, "no_track");
                    assert!(p.dialog.as_ref().unwrap().1.items.iter().filter(|i| matches!(i.act, Some(Act::Author(_)))).count() == 5);
                    p.hover = Some(Act::Author("Nuckyz"));
                }),
                // The same once Discord has said who they are.
                ("people", 1, |p| {
                    let face = "https://cdn.discordapp.com/embed/avatars/0.png";
                    p.app.faces.lock().unwrap().insert(face.into(), Some(crate::draw::Picture::blank()));
                    let mut a = crate::authors::Person::new(Some("ann.example".into()), 0, None);
                    p.app.authors.lock().unwrap().insert("Nuckyz", Some(a.clone()));
                    a.links = Some(crate::authors::Links { site: Some("ann.example".into()), github: Some("ann".into()) });
                    p.app.authors.lock().unwrap().insert("Cynosphere", Some(a));
                    p.build().unwrap();
                    let pictures = |p: &Page| p.dialog.as_ref().unwrap().1.items.iter().filter(|i| matches!(i.shape, Shape::Image(..))).count();
                    assert_eq!(pictures(p), 2);
                }),
                ("person", 1, |p| {
                    p.act(Act::Author("Cynosphere"), 0., 0.);
                    let l = &p.dialog.as_ref().unwrap().1;
                    assert!([Act::Site, Act::Github].iter().all(|a| l.items.iter().any(|i| i.act == Some(*a))));
                    p.hover = Some(Act::Github);
                }),
                ("rules", 1, |p| {
                    p.leave();
                    p.act(Act::Close, 0., 0.);
                    p.act(Act::Details("text_replace"), 0., 0.);
                    p.app.settings.write().unwrap().text_replace = vec![
                        Rule { find: "teh".into(), replace: "the".into(), ..Default::default() },
                        Rule { find: "(".into(), regex: true, ..Default::default() },
                        Rule { name: "Shrug".into(), find: "x".into(), ..Default::default() },
                    ];
                    p.attempt = "teh end".into();
                    p.act(Act::Rule(1), 0., 0.);
                    // Dragged to the top, then an empty one that goes again.
                    p.arrange(2, 0);
                    assert!(p.app.s().text_replace[0].name == "Shrug" && p.open == [2]);
                    p.act(Act::AddRule(false), 0., 0.);
                    p.act(Act::AddRule(false), 0., 0.);
                    p.tidy();
                    assert_eq!(p.app.s().text_replace.len(), 4);
                    p.grip = Some((1, 0., Some(0)));
                    p.build().unwrap();
                    let l = &mut p.dialog.as_mut().unwrap().1;
                    l.scroll = 120.;
                }),
                ("rules_open", 1, |p| {
                    p.grip = None;
                    let l = &mut p.dialog.as_mut().unwrap().1;
                    l.scroll = l.end();
                }),
                ("restart", 1, |p| {
                    p.act(Act::Close, 0., 0.);
                    p.new = vec!["who_reacted"];
                    p.app.settings.write().unwrap().plugins.volume_booster = false;
                    p.act(Act::Favorite("who_reacted"), 0., 0.);
                    assert_eq!(p.list()[0], "who_reacted");
                }),
                ("filter", 1, |p| p.act(Act::FilterMenu, 0., 0.)),
                ("tags", 1, |p| {
                    p.menu = None;
                    p.act(Act::TagMenu, 0., 0.);
                    p.act(Act::Pick(2), 0., 0.);
                    p.act(Act::Pick(3), 0., 0.);
                    assert_eq!(p.tags, ["Appearance", "Chat"]);
                    assert!(p.list().contains(&"fake_nitro") && !p.list().contains(&"no_f1"))
                }),
                ("search", 1, |p| {
                    p.menu = None;
                    p.tags.clear();
                    p.edit = Some(Edit { key: Key::Search, text: wide("voice"), at: 5, from: 2, shift: 0. });
                    p.store()
                }),
            ];
            const W: i32 = 990;
            const H: i32 = 800;
            for (name, tab, step) in steps {
                with(|p| {
                    p.show(*tab, RECT { left: -9000, top: 100, right: -9000 + W, bottom: 100 + H }).unwrap();
                    step(p);
                    p.draw().unwrap()
                })
                .unwrap();
                // Straight into a picture: what a window shows can't be read while the screen is off.
                let bi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: W, biHeight: -H, biPlanes: 1, biBitCount: 32, ..Default::default() },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let bmp = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
                let mem = CreateCompatibleDC(None);
                let old = SelectObject(mem, bmp.into());
                with(|p| {
                    p.d.set_pictures(p.pictures.borrow().clone());
                    let rt =
                        p.d2.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_IGNORE,
                            },
                            dpiX: 96. * p.scale,
                            dpiY: 96. * p.scale,
                            ..Default::default()
                        })
                        .unwrap();
                    rt.BindDC(mem, &RECT { left: 0, top: 0, right: W, bottom: H }).unwrap();
                    rt.BeginDraw();
                    p.paint(&rt).unwrap();
                    p.paint_dialog(&rt).unwrap();
                    rt.EndDraw(None, None).unwrap();
                    p.d.set_pictures(p.pictures.borrow().clone());
                })
                .unwrap();
                let _ = GdiFlush();
                let px = std::slice::from_raw_parts(bits as *const u8, (W * H * 4) as usize).to_vec();
                SelectObject(mem, old);
                let _ = (DeleteObject(bmp.into()), DeleteDC(mem));
                std::fs::write(std::path::Path::new(&out).join(format!("{name}.bgra")), &px).unwrap();
                assert!(px.chunks(4).any(|c| c[0] > 200), "page {name} is blank");
            }
            destroy();
        }
    }
}
