//! What cutecord shows on top of Discord: more entries for an open context menu, dialogs, and toasts.
//!
//! Discord draws its menu; the entries continue it in the same colours and sizes. The windows belong to
//! Discord's and never take the keyboard from it, except for an open dialog.
use crate::{
    app::App,
    draw::*,
    markdown::{Go, Kind as Look, Mark, Paint, Part},
    tools::{self, Do, Target},
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{atomic::Ordering, Arc, Mutex},
    time::Instant,
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

/// Thread message: a boxed `Show`.
pub const SHOW: u32 = WM_APP + 40;

#[derive(Clone)]
pub enum Press {
    Copy(String),
    Open(String),
    /// What's in the text field: use it, or go back to the original.
    Save,
    Reset,
    /// Opens a channel: its server, and itself.
    Go(String, String),
    /// Tells whoever asked, once.
    Answer(Asker, Answer),
    /// Turns an option off.
    Off(&'static str),
    Restart,
    Profile(u64),
    Close,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Answer {
    No,
    Yes,
    Always,
}
pub type Asker = Arc<Mutex<Option<tokio::sync::oneshot::Sender<Answer>>>>;
#[derive(Clone)]
pub enum Block {
    /// The dialog's text field.
    Input,
    Heading(String),
    Text(String),
    /// Like a message.
    Said(Vec<Part>),
    Code(String),
    /// Picture n across the dialog. / Name, value and a picture before it, three in a row. / Rows of people.
    Banner(usize),
    Info(Vec<(String, String, Option<usize>)>),
    Users(Vec<Person>),
    /// Rows that open a commit.
    Commits(Vec<Commit>),
    /// Translate: what a list of languages is for, the list for an option, and a line across.
    Label(String),
    Select(&'static str),
    Line,
    /// An option to turn on or off: its name and what it does.
    Switch(&'static str, String, String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub text: String,
    pub url: String,
}
#[derive(Clone)]
pub struct Person {
    /// What they're doing, and whether they're only there on their phone.
    pub doing: String,
    pub mobile: bool,
    pub picture: Option<usize>,
    pub name: String,
    pub user: String,
    pub status: [f32; 3],
    pub id: u64,
}
#[derive(Default, Clone)]
pub struct Dialog {
    pub title: String,
    pub width: f32,
    pub blocks: Vec<Block>,
    pub buttons: Vec<(String, Press)>,
    /// An option to tick, next to the buttons.
    pub check: Option<(&'static str, String)>,
    pub pictures: Vec<Picture>,
    /// Only the first picture, without a box around it. / The first picture goes next to the title.
    pub plain: bool,
    pub badge: bool,
    /// EditMessages: channel, message, and the text to start with.
    pub input: Option<(String, String, String)>,
    /// Under the title. / Pages with their names, which come after `blocks`, and the open one.
    pub about: Option<String>,
    pub tabs: Vec<(String, Vec<Block>)>,
    pub tab: usize,
    /// ServerInfo: the server, a number of its own, what a server without an icon shows, where pictures are in full size,
    /// the tabs that were asked for, and how far it's scrolled.
    pub server: String,
    /// Whose server it is.
    pub owner: u64,
    pub serial: u64,
    pub acronym: Option<String>,
    pub views: Vec<(usize, String)>,
    pub asked: Vec<usize>,
    pub scroll: f32,
    /// The spoilers of this tab that were opened.
    pub seen: Vec<usize>,
    /// What's shown again once this is closed.
    pub back: Option<Box<Dialog>>,
}
/// What a tab of an open dialog shows from now on. Its blocks count these pictures from 0.
pub struct Fill {
    pub serial: u64,
    pub tab: usize,
    pub name: String,
    pub blocks: Vec<Block>,
    pub pictures: Vec<Picture>,
}
/// `at`: Discord's menu on the screen.
pub struct Menu {
    pub at: RECT,
    pub icons: bool,
    pub target: Target,
    pub entries: Vec<Do>,
}
pub enum Show {
    Menu(Menu),
    NoMenu,
    Dialog(Dialog),
    Update(Dialog),
    Toast(String),
    /// A toast about something that didn't work.
    Sorry(String),
    Nothing,
    /// A notification, a bar at the top, and that the log of notifications changed.
    Note(crate::notify::Bubble),
    Notice(String),
    Logged,
    Fill(Fill),
    /// A picture in full size, and its address, over the dialog that's open.
    View(Picture, String),
    /// Anything else over the dialog that's open.
    Over(Dialog),
    /// How long this account has been in the voice channel, next to its name (`at`: that line, up to the buttons).
    Timer {
        at: RECT,
        name: String,
        since: u64,
    },
    NoTimer,
    /// A tooltip like Discord's, below the middle of `at`.
    Tip {
        at: RECT,
        text: String,
        above: bool,
    },
    NoTip,
    /// A hidden channel's page over its chat, with holes where something of Discord's is on top. `bg` is the chat's colour.
    Lock(Lock),
    NoLock,
}
#[derive(Clone, PartialEq)]
pub struct Lock {
    pub at: RECT,
    pub page: crate::plugins::channels::Page,
    /// Who's connected: name and picture, and how many of those are loaded.
    pub people: Vec<(String, String, u64)>,
    pub faces: usize,
    pub holes: Vec<RECT>,
    pub bg: u32,
    /// How much of its light Discord takes away behind a window of its own.
    pub dim: f32,
    /// The channel's topic, the pictures of the emojis in it, and which of its spoilers were opened.
    pub topic: Option<Part>,
    pub emojis: Vec<String>,
    pub seen: Vec<usize>,
}

/// Shows something from any thread.
pub fn send(app: &App, s: Show) {
    let _ = post(app, s);
}
/// Gives it back if there's no window of Discord's.
fn post(app: &App, s: Show) -> std::result::Result<(), Box<Show>> {
    let p = Box::into_raw(Box::new(s));
    let ui = app.ui.load(Ordering::Relaxed);
    if ui == 0 || unsafe { PostThreadMessageW(ui, SHOW, WPARAM(0), LPARAM(p as isize)) }.is_err() {
        return Err(unsafe { Box::from_raw(p) });
    }
    Ok(())
}
/// The same, but without a window it waits for the next one.
pub fn later(app: &App, s: Show) {
    let mut l = app.unseen.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(s) = post(app, s) {
        l.push(*s)
    }
}
/// There's a window now.
pub fn waiting(app: &App) {
    for s in std::mem::take(&mut *app.unseen.lock().unwrap_or_else(|e| e.into_inner())) {
        send(app, s)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Menu,
    Dialog,
    Toast,
    Timer,
    Tip,
    Lock,
    Note,
    Notice,
}
struct Pop {
    app: Arc<App>,
    kind: Kind,
    hwnd: HWND,
    owner: HWND,
    d: Draw,
    rt: ID2D1DCRenderTarget,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    w: i32,
    h: i32,
    offset: (i32, i32),
    body: Layer,
    foot: Layer,
    plain: bool,
    /// The menu grows upwards.
    /// The timer's start, and how wide the name before it is.
    since: u64,
    name: f32,
    up: bool,
    back: Option<Box<Dialog>>,
    hover: Option<Act>,
    drag: Option<(f32, f32)>,
    target: Option<Target>,
    press: Vec<Press>,
    confirm: Option<Act>,
    dialog: Option<Dialog>,
    /// The text field, and whether text is being selected with the mouse.
    edit: Option<Edit>,
    pick: bool,
    /// Where Discord's menu shows its colour.
    probe: (i32, i32),
    /// The hidden channel's page this is, if it's one, and whether somebody's small profile was opened next to something on it.
    lock: Option<Lock>,
    popout: bool,
    /// That was closed by the click that isn't over yet.
    pressed: bool,
    /// Changing a message needs both the press and the release on its entry.
    down: Option<Act>,
    /// The menu for somebody in ServerInfo's dialog, inside this window, and who that is.
    menu: Option<(Layer, Target)>,
    /// The languages for an option, inside this window.
    list: Option<List>,
    /// A notification: since when its time runs, how much of it is left, and whether the mouse is on it.
    start: Instant,
    left: f32,
    inside: bool,
}
/// What's searched for stays above the five that can be seen at once, as in Vencord.
struct List {
    id: &'static str,
    search: String,
    head: Layer,
    rows: Layer,
}
const HEAD: f32 = 40.;
/// The languages that fit, with their places in the whole list. Also by code; what starts with it comes first.
fn matching(all: &'static [(&'static str, &'static str)], search: &str) -> Vec<(usize, &'static str)> {
    let q = search.trim().to_lowercase();
    let mut l: Vec<_> = all.iter().enumerate().filter(|(_, (code, name))| code.eq_ignore_ascii_case(&q) || name.to_lowercase().contains(&q)).collect();
    if !q.is_empty() {
        l.sort_by_key(|(_, (code, name))| (!code.eq_ignore_ascii_case(&q), !name.to_lowercase().starts_with(&q)))
    }
    l.into_iter().map(|(n, x)| (n, x.1)).collect()
}
impl Drop for Pop {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

thread_local! {
    /// Notifications and bars come one after the other.
    static NOTES: RefCell<VecDeque<crate::notify::Bubble>> = const { RefCell::new(VecDeque::new()) };
    static NOTICES: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
    /// What they wait for: Discord's window, which is minimised.
    static MINIMISED: RefCell<Option<(Arc<App>, HWND)>> = const { RefCell::new(None) };
    static POPS: RefCell<Vec<Pop>> = const { RefCell::new(vec![]) };
    /// The page behind Discord's menu, for its colour.
    static MENU_BG: RefCell<[f32; 3]> = const { RefCell::new([40. / 255., 40. / 255., 45. / 255.]) };
}

/// Called on the thread that owns the windows, with what `send` sent.
pub fn receive(app: &Arc<App>, owner: HWND, l: LPARAM) {
    let r = match *unsafe { Box::from_raw(l.0 as *mut Show) } {
        Show::Menu(m) => menu(app, owner, m),
        Show::NoMenu => {
            close(Kind::Menu);
            Ok(())
        }
        Show::Dialog(d) => dialog(app, owner, d),
        Show::Update(d) => {
            // Never replace an open dialog, especially an unsaved edit.
            if POPS.with(|p| p.borrow().iter().any(|p| p.kind == Kind::Dialog)) {
                toast(app, owner, "There's a cutecord update. Choose Check for Updates in cutecord Settings.", DONE)
            } else {
                app.updater.shown();
                dialog(app, owner, d)
            }
        }
        Show::Toast(t) => toast(app, owner, &t, DONE),
        Show::Sorry(t) => toast(app, owner, &t, INFO),
        Show::Nothing => Ok(()),
        Show::Note(b) => {
            NOTES.with(|l| l.borrow_mut().push_back(b));
            if showing(Kind::Note) {
                Ok(())
            } else {
                next(app, owner, Kind::Note)
            }
        }
        Show::Notice(t) => {
            NOTICES.with(|l| l.borrow_mut().push_back(t));
            if showing(Kind::Notice) {
                Ok(())
            } else {
                next(app, owner, Kind::Notice)
            }
        }
        Show::Logged => {
            crate::page::with(|p| p.logged());
            Ok(())
        }
        Show::Fill(f) => fill(app, owner, f),
        Show::View(p, url) => match now_open() {
            Some(d) => dialog(app, owner, Dialog { back: Some(Box::new(d)), ..Dialog::picture(p, url) }),
            None => Ok(()),
        },
        Show::Over(d) => match now_open() {
            Some(o) => dialog(app, owner, Dialog { back: Some(Box::new(o)), ..d }),
            None => Ok(()),
        },
        Show::Timer { at, name, since } => timer(app, owner, at, &name, since),
        Show::NoTimer => {
            close(Kind::Timer);
            Ok(())
        }
        Show::Tip { at, text, above } => tip(app, owner, at, &text, above),
        Show::NoTip => {
            close(Kind::Tip);
            Ok(())
        }
        Show::Lock(l) => lock(app, owner, l),
        Show::NoLock => {
            close(Kind::Lock);
            close(Kind::Tip);
            Ok(())
        }
    };
    if let Err(e) = r {
        eprintln!("showing something failed: {e}")
    }
}

fn close(k: Kind) {
    // Dropped after the borrow ends: destroying a window sends it messages.
    let gone: Vec<Pop> = POPS.with(|p| {
        let mut p = p.borrow_mut();
        let (a, b) = std::mem::take(&mut *p).into_iter().partition(|x| x.kind == k);
        *p = b;
        a
    });
    for p in gone {
        unsafe {
            if GetForegroundWindow() == p.hwnd {
                let _ = SetForegroundWindow(p.owner);
            }
            let _ = DestroyWindow(p.hwnd);
        }
    }
}
pub fn close_all() {
    for k in [Kind::Menu, Kind::Dialog, Kind::Toast, Kind::Timer, Kind::Tip, Kind::Lock, Kind::Note, Kind::Notice] {
        close(k)
    }
    NOTES.with(|l| l.borrow_mut().clear());
    NOTICES.with(|l| l.borrow_mut().clear());
    MINIMISED.with(|m| m.borrow_mut().take());
}
fn showing(k: Kind) -> bool {
    POPS.with(|p| p.borrow().iter().any(|p| p.kind == k))
}
/// Follow the owner. Only the menu watcher knows whether Discord closed its menu.
pub fn follow() {
    let mut narrow = None;
    POPS.with(|p| {
        for p in p.borrow().iter() {
            unsafe {
                // These belong to the right side, or go all the way across.
                if matches!(p.kind, Kind::Note | Kind::Notice) {
                    let a = area(p.owner);
                    if p.kind == Kind::Notice && a.right - a.left != p.w {
                        narrow = p.dialog.as_ref().map(|d| (p.app.clone(), p.owner, d.title.clone()))
                    }
                    let (x, y) = corner(p.kind, a, p.w, p.h, p.d.scale, p.up);
                    let _ = SetWindowPos(p.hwnd, None, x, y, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
                    continue;
                }
                let mut o = RECT::default();
                if GetWindowRect(p.owner, &mut o).is_ok() {
                    let _ = SetWindowPos(p.hwnd, None, o.left + p.offset.0, o.top + p.offset.1, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
                }
            }
        }
    });
    if let Some((app, owner, t)) = narrow.filter(|(_, o, _)| unsafe { !IsIconic(*o).as_bool() }) {
        let _ = notice(&app, owner, t);
    }
    let back = MINIMISED.with(|m| m.borrow_mut().take_if(|m| unsafe { !IsIconic(m.1).as_bool() }));
    if let Some((app, owner)) = back {
        for k in [Kind::Note, Kind::Notice] {
            if !showing(k) {
                let _ = next(&app, owner, k);
            }
        }
    }
}

/// Colours on the screen, where Discord's window is in front. Tests run hidden, so they ask the window itself.
pub fn pixels<const N: usize>(owner: HWND, at: [(i32, i32); N]) -> Option<[u32; N]> {
    #[link(name = "user32")]
    extern "system" {
        fn PrintWindow(h: HWND, dc: HDC, flags: u32) -> BOOL;
    }
    unsafe {
        if std::env::var_os("CUTECORD_SANDBOX").is_some() {
            let mut r = RECT::default();
            GetWindowRect(owner, &mut r).ok()?;
            let dc = GetDC(None);
            let (mem, bmp) = (CreateCompatibleDC(Some(dc)), CreateCompatibleBitmap(dc, r.right - r.left, r.bottom - r.top));
            let old = SelectObject(mem, bmp.into());
            let c = PrintWindow(owner, mem, 2).as_bool().then(|| at.map(|(x, y)| GetPixel(mem, x - r.left, y - r.top).0));
            SelectObject(mem, old);
            let _ = (DeleteObject(bmp.into()), DeleteDC(mem));
            ReleaseDC(None, dc);
            return c;
        }
        if GetForegroundWindow() != owner {
            return None;
        }
        let dc = GetDC(None);
        let c = at.map(|(x, y)| GetPixel(dc, x, y).0);
        ReleaseDC(None, dc);
        Some(c)
    }
}

/// Discord's window without its frame, on the screen.
pub fn area(owner: HWND) -> RECT {
    unsafe {
        let (mut r, mut p) = (RECT::default(), POINT::default());
        let _ = GetClientRect(owner, &mut r);
        let _ = ClientToScreen(owner, &mut p);
        RECT { left: p.x, top: p.y, right: p.x + r.right, bottom: p.y + r.bottom }
    }
}

/// A window with transparency that belongs to Discord's. Those that aren't in `POPS` are the settings page's.
pub fn window(owner: HWND, style: WINDOW_EX_STYLE, x: i32, y: i32, w: i32, h: i32) -> Result<HWND> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst.into(),
            lpszClassName: w!("cutecord-pop"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        CreateWindowExW(style, w!("cutecord-pop"), w!("cutecord"), WS_POPUP, x, y, w, h, Some(owner), None, Some(inst.into()), None)
    }
}
/// A new, still invisible window.
fn open(app: &Arc<App>, owner: HWND, kind: Kind, r: RECT, d: Draw) -> Result<Pop> {
    unsafe {
        let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
        let style = WS_EX_LAYERED
            | WS_EX_NOACTIVATE
            | WS_EX_TOOLWINDOW
            | if matches!(kind, Kind::Toast | Kind::Timer | Kind::Tip) { WS_EX_TRANSPARENT } else { Default::default() };
        let hwnd = window(owner, style, r.left, r.top, w, h)?;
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
        let mut o = RECT::default();
        GetWindowRect(owner, &mut o)?;
        Ok(Pop {
            app: app.clone(),
            kind,
            hwnd,
            owner,
            d,
            rt,
            dc,
            bmp,
            old,
            w,
            h,
            offset: (r.left - o.left, r.top - o.top),
            body: Layer::default(),
            foot: Layer::default(),
            plain: false,
            up: false,
            since: 0,
            name: 0.,
            back: None,
            hover: None,
            drag: None,
            target: None,
            press: vec![],
            confirm: None,
            dialog: None,
            edit: None,
            pick: false,
            probe: (0, 0),
            lock: None,
            popout: false,
            pressed: false,
            down: None,
            menu: None,
            list: None,
            start: Instant::now(),
            left: 1.,
            inside: false,
        })
    }
}
/// Puts it on the screen, instead of any other of its kind.
fn present(p: Pop) -> Result<()> {
    p.draw()?;
    close(p.kind);
    unsafe {
        let _ = ShowWindow(p.hwnd, SW_SHOWNOACTIVATE);
        if p.kind == Kind::Timer {
            SetTimer(Some(p.hwnd), 1, 250, None);
        }
        // Discord's menu fades in; its colour is only right once that's over.
        if p.kind == Kind::Menu {
            SetTimer(Some(p.hwnd), 1, 180, None);
        }
        if p.kind == Kind::Note {
            SetTimer(Some(p.hwnd), 1, 30, None);
        }
        if p.kind == Kind::Toast {
            SetTimer(Some(p.hwnd), 1, 3000, None);
        }
        if p.kind == Kind::Dialog && std::env::var_os("CUTECORD_SANDBOX").is_none() {
            let _ = SetForegroundWindow(p.hwnd);
            if p.edit.is_some() {
                let _ = SetFocus(Some(p.hwnd));
            }
        }
    }
    POPS.with(|l| l.borrow_mut().push(p));
    Ok(())
}
fn drawing(app: &App, owner: HWND) -> Result<Draw> {
    let mut d = match crate::page::with(|p| p.another()) {
        Some(d) => d,
        None => Draw::new(&app.fonts.read().unwrap())?,
    };
    d.scale = unsafe { GetDpiForWindow(owner) } as f32 / 96.;
    Ok(d)
}
fn item(shape: Shape, act: Option<Act>, l: Option<windows::Win32::Graphics::DirectWrite::IDWriteTextLayout>, x: f32, y: f32, w: f32, h: f32) -> Item {
    Item { shape, act, layout: l, x, y, w, h, dim: false, marks: vec![] }
}

/// Where the entries go: under Discord's menu, or next to its end if the screen has no room there.
fn place(m: RECT, high: i32, over: i32, room: RECT) -> RECT {
    let below = RECT { left: m.left, top: m.bottom - over, right: m.right, bottom: m.bottom - over + high };
    if below.bottom <= room.bottom {
        return below;
    }
    let w = m.right - m.left;
    let left = if m.right + w <= room.right { m.right - 1 } else { m.left - w + 1 };
    RECT { left, top: m.bottom - high, right: left + w, bottom: m.bottom }
}

/// Its border and padding. The entries start where Discord's last one ends, and cover its rounded end.
const EDGE: f32 = 9.;
const GAP: f32 = 17.;
const fn row(icons: bool) -> f32 {
    if icons {
        36.
    } else {
        34.
    }
}
/// How much Discord keeps free below a message's menu for this many entries, and how much if the menu is very tall.
pub fn room(n: usize) -> (f32, f32) {
    if n == 0 {
        return (0., 0.);
    }
    (GAP + row(true) * n as f32, GAP + row(true) * n.min(4) as f32)
}

/// Discord's menu colour, seen on the menu itself.
fn menu_colour(owner: HWND, at: (i32, i32)) -> [f32; 3] {
    MENU_BG.with(|b| {
        if let Some([c]) = pixels(owner, [at]).filter(|c| c[0] != CLR_INVALID) {
            *b.borrow_mut() = [c & 255, c >> 8 & 255, c >> 16 & 255].map(|x| x as f32 / 255.)
        }
        *b.borrow()
    })
}

fn menu_items(d: &Draw, m: &Menu, w: f32) -> Result<Vec<Item>> {
    let row = row(m.icons);
    let mut items = vec![item(Shape::Line, None, None, EDGE, 8., w - 2. * EDGE, 1.)];
    for (n, &e) in m.entries.iter().enumerate() {
        let y = GAP + n as f32 * row;
        items.push(item(Shape::Entry(false), Some(Act::Tool(e)), None, EDGE, y, w - 2. * EDGE, row));
        let icon = e.label().0.filter(|_| m.icons);
        let left = if icon.is_some() { 45. } else { 17. };
        let (name, width) = (tools::name(e, &m.target), w - left - EDGE);
        // Keep the same row and click area even on a narrow menu.
        let label = d.text(name, 14., 500, width, 0)?;
        let (t, _, th) = if label.2 > row { d.text(name, 12., 500, width, 2)? } else { label };
        let red = tools::danger(e);
        items.push(item(Shape::Text(if red { Ink::Danger } else { Ink::Text }), None, Some(t), left, y + (row - th) / 2., width, th));
        if let Some(i) = icon {
            items.push(item(if red { Shape::DangerIcon(i) } else { Shape::Svg(i) }, None, None, 18., y + (row - 18.) / 2., 18., 18.))
        }
    }
    Ok(items)
}

fn menu(app: &Arc<App>, owner: HWND, m: Menu) -> Result<()> {
    let mut d = drawing(app, owner)?;
    let (row, k) = (row(m.icons), d.scale);
    let w = (m.at.right - m.at.left) as f32 / k;
    let h = EDGE + GAP + row * m.entries.len() as f32;
    let mut room = area(owner);
    unsafe {
        let mut i = MONITORINFO { cbSize: 40, ..Default::default() };
        if GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut i).as_bool() {
            room.bottom = i.rcWork.bottom
        }
    }
    let r = place(m.at, (h * k).round() as i32, (EDGE * k).round() as i32, room);
    let probe = (m.at.left + (4. * k) as i32, (m.at.top + m.at.bottom) / 2);
    d.bg = menu_colour(owner, probe);
    let items = menu_items(&d, &m, w)?;
    let mut p = open(app, owner, Kind::Menu, r, d)?;
    p.body = Layer { items, height: h, scroll: 0., x: 0., y: 0., w, view: h };
    (p.target, p.probe) = (Some(m.target), probe);
    present(p)
}

/// As Vencord writes it: "1d 02:03:04", or "1d 2h 3m 4s".
pub fn duration(s: u64, human: bool) -> String {
    let (d, h, m, s) = (s / 86400, s / 3600 % 24, s / 60 % 60, s % 60);
    let day = if d > 0 { format!("{d}d ") } else { String::new() };
    let hours = d > 0 || h > 0;
    day + &match (human, hours) {
        (true, true) => format!("{h}h {m}m {s}s"),
        (true, false) if m > 0 => format!("{m}m {s}s"),
        (true, false) => format!("{s}s"),
        (false, true) => format!("{h:02}:{m:02}:{s:02}"),
        (false, false) => format!("{m:02}:{s:02}"),
    }
}

fn timer(app: &Arc<App>, owner: HWND, at: RECT, name: &str, since: u64) -> Result<()> {
    let d = drawing(app, owner)?;
    let (_, w, _) = d.text(name, 12., 400, 2000., 1)?;
    let mut p = open(app, owner, Kind::Timer, at, d)?;
    (p.since, p.name) = (since, w);
    p.tick()?;
    present(p)
}

/// The triangle on top of a tooltip, and how much is free above it.
const ARROW: f32 = 5.;
const ABOVE: f32 = 8.;
fn tip(app: &Arc<App>, owner: HWND, at: RECT, t: &str, up: bool) -> Result<()> {
    let d = drawing(app, owner)?;
    let (l, w, h) = d.text(t, 14., 500, 400., 1)?;
    let (a, k) = (area(owner), d.scale);
    let (pw, ph) = (w + 24., h + 16. + ARROW);
    let middle = (at.left + at.right) / 2;
    let edge = (8. * k) as i32;
    let x = (middle - (pw * k) as i32 / 2).min(a.right - edge - (pw * k) as i32).max(a.left + edge);
    let y = if up { at.top - ((ph + ABOVE - ARROW) * k) as i32 } else { at.bottom + ((ABOVE - ARROW) * k) as i32 };
    let mut p = open(app, owner, Kind::Tip, RECT { left: x, top: y, right: x + (pw * k) as i32, bottom: y + (ph * k) as i32 }, d)?;
    p.d.bg = MENU_BG.with(|b| *b.borrow());
    (p.name, p.up) = ((middle - x) as f32 / k, up);
    p.body = Layer {
        items: vec![item(Shape::Text(Ink::Text), None, Some(l), 12., if up { 8. } else { ARROW + 8. }, w, h)],
        height: ph,
        scroll: 0.,
        x: 0.,
        y: 0.,
        w: pw,
        view: ph,
    };
    present(p)
}
/// Vencord's lock screen, measured like its style sheet.
fn lock(app: &Arc<App>, owner: HWND, l: Lock) -> Result<()> {
    // Only the holes changed: the page stays as it is, also where it's scrolled to.
    // Without what doesn't change how it looks.
    let look = |l: &Lock| Lock { holes: vec![], seen: vec![], dim: 0., ..l.clone() };
    let kept = POPS.with(|p| {
        p.borrow_mut()
            .iter_mut()
            .find(|p| p.kind == Kind::Lock && p.lock.as_ref().is_some_and(|o| look(o) == look(&l) && (l.seen.is_empty() || l.seen == o.seen)))
            .map(|p| {
                p.lock = Some(Lock { seen: p.lock.take().map(|o| o.seen).unwrap_or_default(), ..l.clone() });
                p.draw()
            })
    });
    if let Some(r) = kept {
        return r;
    }
    let mut d = drawing(app, owner)?;
    d.bg = [l.bg & 255, l.bg >> 8 & 255, l.bg >> 16 & 255].map(|c| c as f32 / 255.);
    let (w, h) = ((l.at.right - l.at.left) as f32 / d.scale, (l.at.bottom - l.at.top) as f32 / d.scale);
    let (faces, emojis): (Vec<_>, Vec<_>) = {
        let f = app.faces.lock().unwrap();
        (l.people.iter().map(|p| f.get(&p.1).cloned().flatten()).collect(), l.emojis.iter().map(|u| f.get(u).cloned().flatten()).collect())
    };
    let mut n = 0;
    let places: Vec<_> = faces
        .iter()
        .map(|f| {
            f.as_ref().map(|_| {
                n += 1;
                n - 1
            })
        })
        .collect();
    let mut all: Vec<Picture> = faces.into_iter().flatten().collect();
    let signs: Vec<_> = emojis
        .into_iter()
        .map(|p| {
            p.map(|p| {
                let at = (all.len(), p.w, p.h);
                all.push(p);
                at
            })
        })
        .collect();
    d.set_pictures(all);
    let mut links = vec![];
    let (items, height) = lock_items(&d, &l, &places, &signs, &mut links, w, h)?;
    let (scroll, popout) = POPS.with(|p| {
        p.borrow()
            .iter()
            .find(|p| p.kind == Kind::Lock && p.lock.as_ref().is_some_and(|o| o.page.title == l.page.title && o.page.details == l.page.details))
            .map_or((0., false), |p| (p.body.scroll, p.popout))
    });
    let mut p = open(app, owner, Kind::Lock, l.at, d)?;
    p.body = Layer { items, height, scroll: scroll.min((height - h).max(0.)), x: 0., y: 0., w, view: h };
    (p.lock, p.press, p.popout) = (Some(l), links, popout);
    present(p)
}
fn lock_items(
    d: &Draw,
    l: &Lock,
    faces: &[Option<usize>],
    signs: &[Option<(usize, u32, u32)>],
    links: &mut Vec<Press>,
    w: f32,
    h: f32,
) -> Result<(Vec<Item>, f32)> {
    let p = &l.page;
    let cw = w.min(560.) - 32.;
    let x = (w - cw) / 2.;
    let (mut items, mut y) = (vec![], 48.);
    items.push(item(Shape::Lock, None, None, x + (cw - 120.) / 2., y + 15., 120., 90.));
    y += 136.;
    for (t, size, weight, ink) in [(Some(&p.title), 24., 700, Ink::Text), (None, 16., 400, Ink::Text), (Some(&p.about), 16., 400, Ink::Muted)] {
        let Some(t) = t else {
            if let Some(t) = &l.topic {
                y = said(d, std::slice::from_ref(t), &Said { seen: &l.seen, pictures: signs, from: 0, center: true }, &mut items, links, (x, y, cw))? + 8.
            }
            continue;
        };
        let (l, _, th) = d.text(t, size, weight, cw, 0)?;
        unsafe { l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? }
        items.push(item(Shape::Text(ink), None, Some(l), x, y, cw, th));
        y += th + 8.;
    }
    if !p.tags.is_empty() {
        let t = p.tags.iter().map(|t| d.text(t, 12., 600, 300., 1)).collect::<Result<Vec<_>>>()?;
        let mut tx = x + (cw - t.iter().map(|t| t.1 + 16.).sum::<f32>() - 8. * (t.len() - 1) as f32) / 2.;
        for (l, tw, th) in t {
            items.push(item(Shape::Tag, None, Some(l), tx, y, tw + 16., th + 8.));
            tx += tw + 24.
        }
        y += 32.;
    }
    y += 8.;
    // A box with a heading and a grid of columns at least that wide; `cell` draws one and says how high it is.
    let card = |items: &mut Vec<Item>,
                y: &mut f32,
                heading: &str,
                n: usize,
                (least, gap): (f32, f32),
                cell: &dyn Fn(&mut Vec<Item>, usize, f32, f32, f32) -> Result<f32>|
     -> Result<()> {
        let (at, top) = (items.len(), *y);
        items.push(item(Shape::Card, None, None, x, top, cw, 0.));
        let (l, tw, th) = d.text(heading, 16., 600, cw - 34., 1)?;
        items.push(item(Shape::Text(Ink::Text), None, Some(l), x + 17., top + 17., tw, th));
        *y += 17. + th + 8.;
        let inner = cw - 34.;
        let columns = (((inner + 16.) / (least + 16.)) as usize).max(1);
        let one = (inner + 16.) / columns as f32 - 16.;
        for row in 0..n.div_ceil(columns) {
            let mut high = 0f32;
            for i in row * columns..n.min((row + 1) * columns) {
                high = high.max(cell(items, i, x + 17. + (i % columns) as f32 * (one + 16.), *y, one)?)
            }
            *y += high + gap;
        }
        *y += 17. - if n > 0 { gap } else { 0. };
        items[at].h = *y - top;
        *y += 16.;
        Ok(())
    };
    if p.connected.is_some() {
        let none = l.people.is_empty();
        card(
            &mut items,
            &mut y,
            &if none { "Connected".into() } else { format!("Connected - {}", l.people.len()) },
            l.people.len().max(1),
            (cw, 4.),
            &|items, i, cx, cy, one| {
                let Some((name, _, id)) = l.people.get(i) else {
                    let (l, tw, th) = d.text("Nobody is connected right now.", 14., 400, one, 0)?;
                    items.push(item(Shape::Text(Ink::Muted), None, Some(l), cx, cy, tw, th));
                    return Ok(th);
                };
                let (l, tw, th) = d.text(name, 16., 500, one - 48., 1)?;
                let tw = tw.min(one - 48.);
                items.push(item(Shape::Lit, Some(Act::Profile(*id)), None, cx - 8., cy, tw + 56., 40.));
                items.push(item(Shape::Text(Ink::Text), None, Some(l), cx + 40., cy + (40. - th) / 2., tw + 1., th));
                // Until the picture is there, a letter.
                if let Some(n) = faces[i] {
                    items.push(item(Shape::Image(n, 16.), None, None, cx, cy + 4., 32., 32.))
                } else {
                    let (l, ..) = d.text(&name.chars().take(1).collect::<String>().to_uppercase(), 14., 600, 32., 1)?;
                    items.push(item(Shape::Initial, None, Some(l), cx, cy + 4., 32., 32.));
                }
                Ok(40.)
            },
        )?;
    }
    card(&mut items, &mut y, "Details", p.details.len(), (192., 12.), &|items, i, cx, cy, one| {
        let (label, value) = &p.details[i];
        let (l, _, lh) = d.text(label, 12., 500, one, 1)?;
        items.push(item(Shape::Text(Ink::Muted), None, Some(l), cx, cy, one, lh));
        let (l, vw, vh) = d.text(value, 16., 500, one, 0)?;
        items.push(item(Shape::Text(Ink::Text), None, Some(l), cx, cy + lh + 4., one, vh));
        if *label == "Created" {
            items.push(item(Shape::Blank, Some(Act::When), None, cx, cy + lh + 4., vw, vh))
        }
        Ok(lh + 4. + vh)
    })?;
    let height = y + 32.;
    // In the middle if there's room.
    let down = ((h - height) / 2.).max(0.);
    for i in &mut items {
        i.y += down
    }
    Ok((items, height.max(h)))
}

fn toast(app: &Arc<App>, owner: HWND, t: &str, icon: &str) -> Result<()> {
    let d = drawing(app, owner)?;
    let (l, w, h) = d.text(t, 16., 500, 520., 1)?;
    let (icon, ..) = d.text(icon, -16., 400, 20., 1)?;
    let (a, k) = (area(owner), d.scale);
    let (pw, ph) = (w.min(520.) + 28. + 32., 44.);
    let (x, y) = ((a.left + a.right - (pw * k) as i32) / 2, a.top + (56. * k) as i32);
    let mut p = open(app, owner, Kind::Toast, RECT { left: x, top: y, right: x + (pw * k) as i32, bottom: y + (ph * k) as i32 }, d)?;
    p.d.bg = MENU_BG.with(|b| *b.borrow());
    p.body = Layer {
        items: vec![item(Shape::Icon, None, Some(icon), 14., 12., 20., 20.), item(Shape::Text(Ink::Text), None, Some(l), 42., (ph - h) / 2., w, h)],
        height: ph,
        scroll: 0.,
        x: 0.,
        y: 0.,
        w: pw,
        view: ph,
    };
    present(p)
}

/// Where a notification (`top`: in the upper corner) or the bar is on the screen, below Discord's title bar.
fn corner(k: Kind, a: RECT, w: i32, h: i32, scale: f32, top: bool) -> (i32, i32) {
    let by = |n: f32| (n * scale) as i32;
    match k {
        Kind::Notice => (a.left, a.top + by(32.)),
        _ => (a.right - by(16.) - w, if top { a.top + by(48.) } else { a.bottom - by(16.) - h }),
    }
}
/// Shows what's waiting, if anything is.
fn next(app: &Arc<App>, owner: HWND, k: Kind) -> Result<()> {
    if unsafe { IsIconic(owner).as_bool() } {
        MINIMISED.with(|m| *m.borrow_mut() = Some((app.clone(), owner)));
        return Ok(());
    }
    if k == Kind::Note {
        NOTES.with(|l| l.borrow_mut().pop_front()).map_or(Ok(()), |b| note(app, owner, b))
    } else {
        NOTICES.with(|l| l.borrow_mut().pop_front()).map_or(Ok(()), |t| notice(app, owner, t))
    }
}
/// A notification, measured like Vencord's style sheet.
fn note(app: &Arc<App>, owner: HWND, b: crate::notify::Bubble) -> Result<()> {
    let mut d = drawing(app, owner)?;
    d.bg = MENU_BG.with(|b| *b.borrow());
    d.bg = if d.light() { [0.984; 3] } else { [0.125, 0.125, 0.141] };
    let (a, k) = (area(owner), d.scale);
    let (aw, ah) = ((a.right - a.left) as f32 / k, (a.bottom - a.top) as f32 / k);
    // Never so narrow that nothing fits, in a tiny window.
    let w = (aw / 4.).clamp(200., 400.);
    let mut items = vec![item(Shape::Blank, Some(Act::Press(0)), None, 0., 0., w, 0.)];
    let x = if b.picture.is_some() {
        items.push(item(Shape::Image(0, 6.), None, None, 20., 20., 64., 64.));
        104.
    } else {
        20.
    };
    let cw = w - x - 20.;
    let (t, _, th) = d.text(&b.note.title.to_uppercase(), 16., 600, cw - 24., 0)?;
    items.push(item(Shape::Text(Ink::Text), None, Some(t), x, 20., cw - 24., th));
    items.push(item(Shape::Svg(Svg::Dismiss), Some(Act::Close), None, w - 44., 20., 24., 24.));
    let part = Part { kind: Look::Text, quote: false, depth: 0, point: String::new(), text: b.note.body, marks: vec![] };
    let (t, _, bh) = d.rich(&part, 16., 400, 22.4, cw)?;
    items.push(item(Shape::Text(Ink::Text), None, Some(t), x, 20. + th.max(24.) + 8., cw, bh));
    let h = (20. + (th.max(24.) + 8. + bh).max(if x > 20. { 64. } else { 0. }) + 20. + 4.).max(ah / 10.);
    items[0].h = h;
    d.set_pictures(b.picture.into_iter().collect());
    let (pw, ph, top) = ((w * k).round() as i32, (h * k).round() as i32, app.s().notification_position == "top-right");
    let (left, y) = corner(Kind::Note, a, pw, ph, k, top);
    let mut p = open(app, owner, Kind::Note, RECT { left, top: y, right: left + pw, bottom: y + ph }, d)?;
    p.up = top;
    p.press = vec![b.note.profile.map_or(Press::Close, Press::Profile)];
    p.body = Layer { items, height: h, scroll: 0., x: 0., y: 0., w, view: h };
    present(p)
}
/// Discord's yellow bar, over the top of what's under its title bar.
fn notice(app: &Arc<App>, owner: HWND, t: String) -> Result<()> {
    const HIGH: f32 = 36.;
    let mut d = drawing(app, owner)?;
    d.bg = [0.941, 0.698, 0.196];
    let (a, k) = (area(owner), d.scale);
    let w = (a.right - a.left) as f32 / k;
    let (b, bw, _) = d.text("Dismiss", 14., 500, 200., 1)?;
    let bw = bw + 20.;
    let (l, tw, th) = d.text(&t, 14., 500, w - bw - 100., 1)?;
    let tw = tw.min(w - bw - 100.);
    let x = (w - tw - 10. - bw) / 2.;
    let items = vec![
        item(Shape::Text(Ink::Text), None, Some(l), x, (HIGH - th) / 2., tw + 1., th),
        item(Shape::Outline, Some(Act::Close), Some(b), x + tw + 10., 6., bw, 24.),
        item(Shape::Svg(Svg::Dismiss), Some(Act::Close), None, w - 28., 10., 16., 16.),
    ];
    let (pw, ph) = (a.right - a.left, (HIGH * k).round() as i32);
    let (left, top) = corner(Kind::Notice, a, pw, ph, k, false);
    let mut p = open(app, owner, Kind::Notice, RECT { left, top, right: left + pw, bottom: top + ph }, d)?;
    p.dialog = Some(Dialog { title: t, ..Default::default() });
    p.body = Layer { items, height: HIGH, scroll: 0., x: 0., y: 0., w, view: HIGH };
    present(p)
}

impl Dialog {
    pub fn picture(p: Picture, url: String) -> Self {
        Self { plain: true, pictures: vec![p], buttons: vec![("Open in Browser".into(), Press::Open(url))], ..Default::default() }
    }
    /// Whether it was for this one.
    fn fill(&mut self, f: &mut Fill) -> bool {
        if self.serial != f.serial || f.tab >= self.tabs.len() {
            return false;
        }
        let from = self.pictures.len();
        self.pictures.append(&mut f.pictures);
        for b in &mut f.blocks {
            if let Block::Users(l) = b {
                for p in l {
                    if let Some(n) = &mut p.picture {
                        *n += from
                    }
                }
            }
        }
        self.tabs[f.tab] = (std::mem::take(&mut f.name), std::mem::take(&mut f.blocks));
        true
    }
}
/// The dialog with tabs that's open, as it is now.
fn now_open() -> Option<Dialog> {
    POPS.with(|p| {
        let p = p.borrow();
        let p = p.iter().find(|p| p.kind == Kind::Dialog)?;
        Some(Dialog { scroll: p.body.scroll, ..p.dialog.clone()? })
    })
}
fn fill(app: &Arc<App>, owner: HWND, mut f: Fill) -> Result<()> {
    // A picture may be on top of it.
    let under = POPS.with(|p| p.borrow_mut().iter_mut().find(|p| p.kind == Kind::Dialog).and_then(|p| p.back.as_mut()).is_some_and(|d| d.fill(&mut f)));
    let Some(mut d) = now_open().filter(|_| !under) else { return Ok(()) };
    if d.fill(&mut f) {
        dialog(app, owner, d)
    } else {
        Ok(())
    }
}

/// What a message is shown with: the spoilers that are open, where its emojis are among the pictures and how big they are,
/// how many buttons there are before its links, and whether it's in the middle.
struct Said<'a> {
    seen: &'a [usize],
    pictures: &'a [Option<(usize, u32, u32)>],
    from: usize,
    center: bool,
}
/// A message, below `y`; returns where it ends.
fn said(d: &Draw, parts: &[Part], c: &Said, it: &mut Vec<Item>, more: &mut Vec<Press>, (x, mut y, w): (f32, f32, f32)) -> Result<f32> {
    let quote = |it: &mut Vec<Item>, from: Option<f32>, to: f32| {
        if let Some(from) = from {
            it.push(item(Shape::Quote, None, None, x, from, 4., to - from))
        }
    };
    let (top, mut open) = (y, None);
    for p in parts {
        if p.quote && open.is_none() {
            open = Some(y)
        } else if !p.quote {
            quote(it, open.take(), y)
        }
        let left = x + if p.quote { 16. } else { 0. } + p.depth as f32 * 24.;
        let w = w - (left - x);
        if p.kind == Look::Code {
            if y > top {
                y += 6.
            }
            let (l, h) = d.code(&p.text, w - 18.)?;
            it.push(item(Shape::Code, None, None, left, y, w, h + 16.));
            it.push(item(Shape::Text(Ink::Text), None, Some(l), left + 9., y + 8., w - 18., h));
            y += h + 16.;
            continue;
        }
        let (size, weight, line, ink) = match p.kind {
            Look::Head(1) => (24., 700, 33., Ink::Text),
            Look::Head(2) => (20., 700, 27.5, Ink::Text),
            Look::Head(_) => (16., 700, 22., Ink::Text),
            Look::Small => (13., 400, 18., Ink::Muted),
            _ => (16., 400, 22., Ink::Text),
        };
        if matches!(p.kind, Look::Head(_)) && y > top {
            y += 16.
        }
        let (l, _, h) = d.rich(p, size, weight, line, w)?;
        if c.center {
            unsafe { l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? }
        }
        if !p.point.is_empty() {
            let (l, tw, h) = d.text(&p.point, 16., 400, 60., 1)?;
            it.push(item(Shape::Text(Ink::Text), None, Some(l), left - tw - 8., y, tw, h))
        }
        let hidden = |m: &Mark| m.spoiler.is_some_and(|s| !c.seen.contains(&s));
        let mut t = item(Shape::Text(ink), None, Some(l.clone()), left, y, w, h);
        for m in &p.marks {
            // What's under a spoiler shows once it's opened.
            if hidden(m) {
                t.marks.push((m.from, m.to, Tint::Unseen));
                continue;
            }
            if m.spoiler.is_some() {
                t.marks.push((m.from, m.to, Tint::Seen))
            }
            t.marks.extend(
                match m.paint {
                    Paint::Plain => None,
                    Paint::Link => Some(Tint::Link),
                    Paint::Mention(c) => Some(Tint::Mention(c)),
                    Paint::Code => Some(Tint::Code),
                    Paint::Time => Some(Tint::Time),
                    Paint::Emoji(_) => Some(Tint::Empty),
                }
                .map(|k| (m.from, m.to, k)),
            );
        }
        it.push(t);
        for m in &p.marks {
            let at = ranges(&l, m.from, m.to).into_iter().map(|r| (left + r.left, y + r.top, r.width, r.height));
            if hidden(m) {
                it.extend(at.map(|r| item(Shape::Blank, m.spoiler.map(Act::Reveal), None, r.0, r.1, r.2, r.3)));
                continue;
            }
            if let Paint::Emoji(n) = m.paint {
                let Some(&Some((n, w, h))) = c.pictures.get(n) else { continue };
                let k = 22. / w.max(h).max(1) as f32;
                let (pw, ph) = (w as f32 * k, h as f32 * k);
                it.extend(at.map(|r| item(Shape::Image(n, 0.), None, None, r.0 + (r.2 - pw) / 2., r.1 + (r.3 - ph) / 2., pw, ph)));
                continue;
            }
            let act = match m.go.clone() {
                Some(Go::Profile(id)) => Act::Profile(id),
                Some(go) => {
                    more.push(match go {
                        Go::Web(u) => Press::Open(u),
                        Go::Channel(g, ch) => Press::Go(g, ch),
                        Go::Profile(_) => unreachable!(),
                    });
                    Act::Press(c.from + more.len() - 1)
                }
                None => continue,
            };
            it.extend(at.map(|r| item(if m.paint == Paint::Link { Shape::Under } else { Shape::Blank }, Some(act), None, r.0, r.1, r.2, r.3)));
        }
        y += h + if matches!(p.kind, Look::Head(_)) { 8. } else { 0. };
    }
    quote(it, open, y);
    Ok(y)
}

/// How high the text field is.
const INPUT: f32 = 164.;

fn dialog(app: &Arc<App>, owner: HWND, c: Dialog) -> Result<()> {
    let options = c.check.is_some() || c.blocks.iter().any(|b| matches!(b, Block::Select(_) | Block::Switch(..)));
    let keep = (!c.tabs.is_empty() || options).then(|| c.clone());
    let s = app.s();
    let mut d = drawing(app, owner)?;
    d.bg = MENU_BG.with(|b| *b.borrow());
    let (a, k) = (area(owner), d.scale);
    let (aw, ah) = ((a.right - a.left) as f32 / k, (a.bottom - a.top) as f32 / k);
    let (mut body, mut foot) = (Layer::default(), Layer::default());
    // What links do, after the buttons.
    let mut more = vec![];
    if c.plain {
        let Some(p) = c.pictures.first() else { return Ok(()) };
        // Small pictures are enlarged a little, big ones fit the window.
        let (pw, ph) = (p.w as f32, p.h as f32);
        let s = (aw * 0.8 / pw).min((ah - 140.) / ph).min((512. / pw.max(ph)).max(1.));
        let (w, h) = (pw * s, ph * s);
        let (t, tw, th) = d.text(&c.buttons[0].0, 14., 500, 300., 1)?;
        body = Layer {
            items: vec![item(Shape::Image(0, 8.), None, None, 0., 0., w, h), item(Shape::Text(Ink::Link), Some(Act::Press(0)), Some(t), 0., h + 8., tw, th)],
            height: h + 8. + th,
            scroll: 0.,
            x: (aw - w) / 2.,
            y: (ah - h - 28.) / 2.,
            w: w.max(tw),
            view: h + 8. + th,
        };
    } else {
        let w = c.width.min(aw - 48.);
        let (x, cw) = (24., w - 48.);
        let mut y = 24.;
        let it = &mut body.items;
        // Pictures that can be opened in full size.
        let view = |n: usize| c.views.iter().position(|v| v.0 == n).map(Act::View);
        if let Some(t) = &c.acronym {
            let (l, ..) = d.text(t, 16., 500, 44., 1)?;
            it.push(item(Shape::Acronym, None, Some(l), x, y, 48., 48.))
        }
        let badge = c.badge || c.acronym.is_some();
        if c.badge {
            it.push(item(Shape::Image(0, 16.), view(0), None, x, y, 48., 48.))
        }
        let left = if badge { x + 60. } else { x };
        let (t, _, th) = d.text(&c.title, 20., 700, w - left - 60., 1)?;
        let about = c.about.as_ref().map(|a| d.text(a, 14., 400, w - left - 60., 2)).transpose()?;
        let high = th + about.as_ref().map_or(0., |a| a.2 + 3.);
        let top = if badge { y + (48. - high).max(0.) / 2. } else { y };
        it.push(item(Shape::Text(Ink::Text), None, Some(t), left, top, w - left - 60., th));
        if let Some((a, _, h)) = about {
            it.push(item(Shape::Text(Ink::Muted), None, Some(a), left, top + th + 3., w - left - 60., h))
        }
        let (t, ..) = d.text(CLOSE, -17., 400, 24., 1)?;
        it.push(item(Shape::Icon, Some(Act::Close), Some(t), w - 48., y, 24., 24.));
        y += if badge { high.max(48.) } else { high } + 20.;
        let mut tx = x;
        for (n, (name, _)) in c.tabs.iter().enumerate() {
            let on = n == c.tab;
            let (l, tw, h) = d.text(name, 16., 500, 300., 1)?;
            if tx > x && tx + tw > x + cw {
                (tx, y) = (x, y + h + 20.)
            }
            it.push(item(Shape::Text(if on { Ink::Text } else { Ink::Muted }), None, Some(l), tx, y, tw, h));
            if on {
                it.push(item(Shape::Mark, None, None, tx, y + h + 10., tw, 2.))
            }
            it.push(item(Shape::Hit, Some(Act::Tab(n)), None, tx - 12., y - 8., tw + 24., h + 20.));
            tx += tw + 40.;
        }
        if !c.tabs.is_empty() {
            it.push(item(Shape::Line, None, None, x, y + 32., cw, 1.));
            y += 32. + 17.
        }
        for b in c.blocks.iter().chain(c.tabs.get(c.tab).into_iter().flat_map(|t| &t.1)) {
            match b {
                Block::Input => {
                    it.push(item(Shape::Field(Key::Message), Some(Act::Edit(Key::Message)), None, x, y, cw, INPUT));
                    y += INPUT + 24.
                }
                Block::Heading(t) => {
                    let (l, _, h) = d.text(t, 16., 600, cw, 0)?;
                    it.push(item(Shape::Text(Ink::Text), None, Some(l), x, y, cw, h));
                    y += h + 8.
                }
                Block::Text(t) => {
                    let (l, _, h) = d.text(t, 14., 400, cw, 0)?;
                    it.push(item(Shape::Text(Ink::Muted), None, Some(l), x, y, cw, h));
                    y += h + 20.
                }
                Block::Said(parts) => {
                    y = said(
                        &d,
                        parts,
                        &Said {
                            seen: &c.seen,
                            pictures: &c.pictures.iter().enumerate().map(|(n, p)| Some((n, p.w, p.h))).collect::<Vec<_>>(),
                            from: c.buttons.len(),
                            center: false,
                        },
                        it,
                        &mut more,
                        (x, y, cw),
                    )? + 20.
                }
                Block::Code(t) => {
                    let (l, h) = d.code(t, cw - 24.)?;
                    it.push(item(Shape::Code, None, None, x, y, cw, h + 20.));
                    it.push(item(Shape::Text(Ink::Text), None, Some(l), x + 12., y + 10., cw - 24., h));
                    y += h + 40.
                }
                Block::Banner(n) => {
                    let h = (cw * 135. / 240.).min(334.);
                    it.push(item(Shape::Image(*n, 8.), view(*n), None, x, y, cw, h));
                    y += h + 20.
                }
                Block::Info(f) => {
                    let fw = cw / 3.;
                    for (i, (name, v, pic)) in f.iter().enumerate() {
                        let (fx, fy) = (x + (i % 3) as f32 * fw, y + (i / 3) as f32 * 66.);
                        let (a, _, h1) = d.text(name, 16., 600, fw - 12., 1)?;
                        it.push(item(Shape::Text(Ink::Text), None, Some(a), fx, fy, fw - 12., h1));
                        let left = if let Some(p) = pic {
                            it.push(item(Shape::Image(*p, 10.), view(*p), None, fx, fy + h1 + 7., 20., 20.));
                            25.
                        } else {
                            0.
                        };
                        let (b, b_w, h2) = d.text(v, 16., 400, fw - 12. - left, 1)?;
                        let mention = c.owner != 0 && i == 0 && v.starts_with('@');
                        if mention {
                            let w = b_w.min(fw - 12. - left);
                            let mut t = item(Shape::Text(Ink::Text), Some(Act::Profile(c.owner)), Some(b), fx + left, fy + h1 + 7., w, h2);
                            t.marks.push((0, v.encode_utf16().count(), Tint::Mention(None)));
                            it.push(t);
                            continue;
                        }
                        it.push(item(
                            Shape::Text(if v.starts_with("discord.gg/") { Ink::Link } else { Ink::Muted }),
                            None,
                            Some(b),
                            fx + left,
                            fy + h1 + 7.,
                            fw - 12. - left,
                            h2,
                        ));
                    }
                    y += f.len().div_ceil(3) as f32 * 66. + 8.;
                }
                Block::Users(l) => {
                    for (i, Person { doing, mobile, picture, name, user, status, id }) in l.iter().enumerate() {
                        let fy = y + i as f32 * 50.;
                        it.push(item(Shape::Lit, Some(Act::Profile(*id)), None, x, fy, cw, 50.));
                        it.push(item(Shape::Image(picture.unwrap_or(usize::MAX), 16.), None, None, x + 8., fy + 9., 32., 32.));
                        // Dots are drawn at two thirds of their size.
                        if *mobile {
                            it.push(item(Shape::Dot(d.bg), None, None, x + 24., fy + 25., 20., 20.));
                            it.push(item(Shape::Phone(*status), None, None, x + 30., fy + 28., 9., 14.))
                        } else {
                            for (c, s) in [(d.bg, 24.), (*status, 15.)] {
                                it.push(item(Shape::Dot(c), None, None, x + 35. - s / 2., fy + 36. - s / 2., s, s))
                            }
                        }
                        let ((a, w1, h1), (b, _, h2)) = (d.text(name, 16., 600, cw - 70., 1)?, d.text(doing, 14., 400, cw - 70., 1)?);
                        let h2 = if doing.is_empty() { 0. } else { h2 };
                        it.push(item(Shape::Text(Ink::Text), None, Some(a), x + 52., fy + (50. - h1 - h2) / 2., cw - 70., h1));
                        // The username, while the row is pointed at.
                        if w1 < cw - 130. {
                            let (u, uw, uh) = d.text(user, 14., 400, cw - 76. - w1, 1)?;
                            it.push(item(
                                Shape::Text(Ink::Hovered),
                                Some(Act::Profile(*id)),
                                Some(u),
                                x + 58. + w1,
                                fy + (50. - h1 - h2) / 2. + (h1 - uh) / 2.,
                                uw,
                                uh,
                            ))
                        }
                        it.push(item(Shape::Text(Ink::Muted), None, Some(b), x + 52., fy + (50. - h1 - h2) / 2. + h1, cw - 70., h2));
                    }
                    y += l.len() as f32 * 50. + 12.;
                }
                Block::Commits(l) => {
                    const ROW: f32 = 32.;
                    for (i, Commit { hash, text, url }) in l.iter().enumerate() {
                        let fy = y + i as f32 * ROW;
                        it.push(item(Shape::Lit, Some(Act::Press(c.buttons.len() + more.len())), None, x - 8., fy, cw + 16., ROW));
                        more.push(Press::Open(url.clone()));
                        let (a, _, h) = d.text(hash, 14., 500, 64., 1)?;
                        it.push(item(Shape::Text(Ink::Link), None, Some(a), x, fy + (ROW - h) / 2., 64., h));
                        let (b, _, h) = d.text(text, 14., 400, cw - 72., 1)?;
                        it.push(item(Shape::Text(Ink::Text), None, Some(b), x + 72., fy + (ROW - h) / 2., cw - 72., h));
                    }
                    y += l.len() as f32 * ROW + 12.
                }
                Block::Label(t) => {
                    let (l, _, h) = d.text(t, 16., 500, cw, 0)?;
                    it.push(item(Shape::Text(Ink::Text), None, Some(l), x, y, cw, h));
                    y += h + 8.
                }
                Block::Select(id) => {
                    let now = s.text(id);
                    let now = s.languages(id).iter().find(|l| l.0 == now).map(|l| l.1);
                    let (l, ..) = d.text(now.unwrap_or("Select a language"), 16., 400, cw - 48., 1)?;
                    let mut i = item(Shape::Select, Some(Act::Choose(id)), Some(l), x, y, cw, 40.);
                    i.dim = now.is_none();
                    it.push(i);
                    let (l, ..) = d.text(DOWN, -17., 400, 24., 1)?;
                    it.push(item(Shape::Icon, None, Some(l), x + cw - 34., y + 8., 24., 24.));
                    y += 40. + 16.
                }
                Block::Line => {
                    it.push(item(Shape::Line, None, None, x, y, cw, 1.));
                    y += 17.
                }
                Block::Switch(id, name, about) => {
                    let ((a, _, h1), (b, _, h2)) = (d.text(name, 16., 500, cw - 64., 0)?, d.text(about, 14., 400, cw - 64., 0)?);
                    it.push(item(Shape::Text(Ink::Text), None, Some(a), x, y, cw - 64., h1));
                    it.push(item(Shape::Text(Ink::Muted), None, Some(b), x, y + h1 + 4., cw - 64., h2));
                    it.push(item(Shape::Blank, Some(Act::Option(id)), None, x, y, cw, h1 + 4. + h2));
                    it.push(item(Shape::Switch(s.option(id)), Some(Act::Option(id)), None, x + cw - 44., y + (h1 + 4. + h2 - 28.) / 2., 44., 28.));
                    y += h1 + 4. + h2 + 24.
                }
            }
        }
        let fh = if c.buttons.is_empty() { 0. } else { 68. };
        // A dialog with tabs keeps its size when another one is opened.
        if !c.tabs.is_empty() {
            y = y.max(520.)
        }
        let view = y.min(ah - 64. - fh);
        let (px, py) = ((aw - w) / 2., (ah - view - fh) / 2.);
        (body.height, body.x, body.y, body.w, body.view) = (y, px, py, w, view);
        body.scroll = c.scroll.clamp(0., body.end());
        foot = Layer { items: vec![], height: fh, scroll: 0., x: px, y: py + view, w, view: fh };
        let mut right = w - 24.;
        for (n, (t, _)) in c.buttons.iter().enumerate() {
            let (l, tw, _) = d.text(t, 14., 500, 300., 1)?;
            right -= tw + 32.;
            foot.items.push(item(Shape::Button(n == 0), Some(Act::Press(n)), Some(l), right, 16., tw + 32., 36.));
            right -= 8.;
        }
        if let Some((id, t)) = &c.check {
            let (l, tw, h) = d.text(t, 14., 400, (right - 64.).max(40.), 1)?;
            foot.items.push(item(Shape::Check(s.option(id)), Some(Act::Option(id)), None, 24., 23., 22., 22.));
            foot.items.push(item(Shape::Text(Ink::Text), Some(Act::Option(id)), Some(l), 54., 16. + (36. - h) / 2., tw + 1., h));
        }
    }
    d.set_pictures(c.pictures);
    let mut p = open(app, owner, Kind::Dialog, a, d)?;
    (p.dialog, p.back) = (keep, c.back);
    if let Some((channel, id, text)) = c.input {
        let text = wide(&text);
        p.edit = Some(Edit { key: Key::Message, at: text.len(), from: text.len(), text, shift: 0. });
        p.target = Some(Target::Message { channel, id });
    }
    (p.body, p.foot, p.plain, p.press) = (body, foot, c.plain, c.buttons.into_iter().map(|b| b.1).chain(more).collect());
    p.reveal();
    present(p)
}

/// What a message leads to once the window isn't in use anymore.
enum After {
    Handled,
    Close,
    Run(Do, Target),
    Again(Dialog),
    /// A picture's address.
    View(String),
    /// A hidden channel's page.
    Page(Lock),
    /// EditMessages: the new text, or none for the original.
    Write(Target, Option<String>),
}

impl Pop {
    /// The timer's text for now. It goes behind the channel's name, or over its end if there's no room.
    fn tick(&mut self) -> Result<()> {
        let human = self.app.settings.read().is_ok_and(|s| s.timer_format == "human");
        let (w, h) = (self.w as f32 / self.d.scale, self.h as f32 / self.d.scale);
        // Digits of the same width, so that it doesn't move, in the colour of Discord's "Voice Connected".
        let (t, tw, th) = self.d.digits(&duration(crate::state::now_secs().saturating_sub(self.since), human), 12., 500, 200.)?;
        let x = (self.name + 8.).min(w - tw - 8.).max(0.);
        self.up = x < self.name;
        self.body = Layer {
            items: vec![item(Shape::Tint([0x45 as f32 / 255., 0xa3 as f32 / 255., 0x66 as f32 / 255.]), None, Some(t), x, (h - th) / 2., tw, th)],
            height: h,
            scroll: 0.,
            x: 0.,
            y: 0.,
            w,
            view: h,
        };
        Ok(())
    }
    /// The text field: where it is, and its text as it's drawn.
    fn field(&self) -> Option<(f32, f32, f32, windows::Win32::Graphics::DirectWrite::IDWriteTextLayout, f32)> {
        let i = self.body.items.iter().find(|i| i.shape == Shape::Field(Key::Message))?;
        let (t, h) = self.d.lines(self.edit.as_ref()?, i.w - 24.).ok()?;
        Some((self.body.x + i.x + 12., self.body.y + i.y + 10. - self.body.scroll, i.h - 20., t, h))
    }
    /// Scrolls the text field to the cursor.
    fn reveal(&mut self) {
        let Some((.., view, t, h)) = self.field() else { return };
        let e = self.edit.as_mut().unwrap();
        let (_, y, line) = caret(&t, e.at);
        e.shift = e.shift.clamp((y + line - view).max(0.), y.max(0.)).min((h.max(y + line) - view).max(0.));
    }
    /// Puts the cursor where the mouse is.
    fn point(&mut self, x: f32, y: f32, select: bool) {
        let Some((left, top, _, t, _)) = self.field() else { return };
        let e = self.edit.as_mut().unwrap();
        let to = nearest(&t, x - left, y - top + e.shift).min(e.text.len());
        e.go(to, select);
        self.reveal();
    }
    fn save(&self) -> Option<After> {
        Some(After::Write(self.target.clone()?, Some(self.edit.as_ref()?.text())))
    }
    fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<After> {
        if k == VK_RETURN && !shift {
            return self.save();
        }
        let t = self.field()?.3;
        let e = self.edit.as_mut()?;
        let (x, y, line) = caret(&t, e.at);
        match k {
            VK_RETURN => e.put(&[10]),
            VK_UP => {
                let to = if y < 1. { 0 } else { nearest(&t, x, y - line / 2.) };
                e.go(to, shift)
            }
            VK_DOWN => {
                let to = nearest(&t, x, y + line * 1.5).min(e.text.len());
                e.go(to, shift)
            }
            VK_HOME if !ctrl => {
                let to = nearest(&t, 0., y + line / 2.);
                e.go(to, shift)
            }
            VK_END if !ctrl => {
                let to = nearest(&t, 1e5, y + line / 2.).min(e.text.len());
                e.go(to, shift)
            }
            _ => {
                e.key(k, ctrl, shift)?;
            }
        }
        self.reveal();
        let _ = self.draw();
        Some(After::Handled)
    }
    fn draw(&self) -> Result<()> {
        unsafe {
            let rt: &ID2D1RenderTarget = &self.rt;
            self.rt.BindDC(self.dc, &RECT { left: 0, top: 0, right: self.w, bottom: self.h })?;
            rt.BeginDraw();
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            rt.Clear(Some(&D2D1_COLOR_F::default()));
            let (w, h) = (self.w as f32 / self.d.scale, self.h as f32 / self.d.scale);
            let brush = |c: [f32; 3], a: f32| rt.CreateSolidColorBrush(&col(c, a), None);
            let (bg, edge) = (self.d.bg, if self.d.light() { self.d.bg.map(|c| c - 0.09) } else { self.d.bg.map(|c| c + 0.053) });
            match self.kind {
                Kind::Menu => {
                    // Not rounded where it continues Discord's menu.
                    let r = round(0.5, -20.5, w - 1., h + 20., 8.);
                    rt.FillRoundedRectangle(&r, &brush(bg, 1.)?);
                    rt.DrawRoundedRectangle(&r, &brush(edge, 1.)?, 1., None);
                }
                Kind::Toast => {
                    let r = round(0.5, 0.5, w - 1., h - 1., 8.);
                    rt.FillRoundedRectangle(&r, &brush(bg, 1.)?);
                    rt.DrawRoundedRectangle(&r, &brush(edge, 1.)?, 1., None);
                }
                Kind::Tip => {
                    let r = round(0.5, if self.up { 0.5 } else { ARROW + 0.5 }, w - 1., h - ARROW - 1., 8.);
                    rt.FillRoundedRectangle(&r, &brush(bg, 1.)?);
                    rt.DrawRoundedRectangle(&r, &brush(edge, 1.)?, 1., None);
                    let m = self.name;
                    let (base, end) = if self.up { (h - ARROW - 1., h) } else { (ARROW + 1., 0.) };
                    rt.FillGeometry(&self.d.outline(&format!("M{} {base}L{m} {end}L{} {base}Z", m - ARROW, m + ARROW))?, &brush(bg, 1.)?, None);
                }
                Kind::Note => rt.FillRoundedRectangle(&round(0., 0., w, h, 6.), &brush(bg, 1.)?),
                Kind::Notice => rt.FillRectangle(&rect(0., 0., w, h), &brush(bg, 1.)?),
                // It reaches into the window's rounded corner.
                Kind::Lock => {
                    rt.FillRoundedRectangle(&round(-20., -20., w + 20., h + 20., if IsZoomed(self.owner).as_bool() { 0. } else { 8. }), &brush(bg, 1.)?)
                }
                Kind::Timer => {
                    if let (true, Some(i)) = (self.up, self.body.items.first()) {
                        rt.FillRectangle(&rect(i.x - 6., 0., w, h), &brush(bg, 1.)?)
                    }
                }
                Kind::Dialog => {
                    rt.FillRoundedRectangle(
                        &round(0., 0., w, h, if IsZoomed(self.owner).as_bool() { 0. } else { 8. }),
                        &brush([0.; 3], if self.plain { 0.85 } else { 0.7 })?,
                    );
                    if !self.plain {
                        let r = round(self.body.x + 0.5, self.body.y + 0.5, self.body.w - 1., self.body.view + self.foot.view - 1., 8.);
                        rt.FillRoundedRectangle(&r, &brush(bg, 1.)?);
                        rt.DrawRoundedRectangle(&r, &brush(edge, 1.)?, 1., None);
                        if self.foot.view > 0. {
                            rt.FillRectangle(&rect(self.foot.x + 1., self.foot.y, self.foot.w - 2., 1.), &brush(edge, 1.)?)
                        }
                    }
                }
            }
            self.d.layer(rt, &self.body, self.hover, self.edit.as_ref())?;
            self.d.layer(rt, &self.foot, self.hover, None)?;
            if self.kind == Kind::Note && self.timeout() > 0. {
                rt.PushAxisAlignedClip(&rect(0., h - 4., w * self.left, 4.), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                rt.FillRoundedRectangle(&round(0., 0., w, h, 6.), &brush([0.345, 0.396, 0.949], 1.)?);
                rt.PopAxisAlignedClip();
            }
            if let Some((l, _)) = &self.menu {
                let r = round(l.x + 0.5, l.y + 0.5, l.w - 1., l.view - 1., 8.);
                rt.FillRoundedRectangle(&r, &brush(bg, 1.)?);
                rt.DrawRoundedRectangle(&r, &brush(edge, 1.)?, 1., None);
                self.d.layer(rt, l, self.hover, None)?;
            }
            if let Some(l) = &self.list {
                let r = round(l.head.x + 0.5, l.head.y + 0.5, l.head.w - 1., l.head.view + l.rows.view - 1., 8.);
                rt.FillRoundedRectangle(&r, &brush(bg, 1.)?);
                rt.DrawRoundedRectangle(&r, &brush(edge, 1.)?, 1., None);
                self.d.layer(rt, &l.head, None, None)?;
                self.d.layer(rt, &l.rows, self.hover, None)?;
            }
            // Clicks go through what's fully clear as well.
            if let Some(l) = &self.lock {
                if l.dim > 0. {
                    rt.FillRoundedRectangle(&round(-20., -20., w + 20., h + 20., if IsZoomed(self.owner).as_bool() { 0. } else { 8. }), &brush([0.; 3], l.dim)?)
                }
                for r in &l.holes {
                    let k = self.d.scale;
                    rt.PushAxisAlignedClip(
                        &rect((r.left - l.at.left) as f32 / k, (r.top - l.at.top) as f32 / k, (r.right - r.left) as f32 / k, (r.bottom - r.top) as f32 / k),
                        D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                    rt.Clear(Some(&D2D1_COLOR_F::default()));
                    rt.PopAxisAlignedClip();
                }
            }
            rt.EndDraw(None, None)?;
            let (size, zero) = (SIZE { cx: self.w, cy: self.h }, POINT::default());
            UpdateLayeredWindow(
                self.hwnd,
                None,
                None,
                Some(&size),
                Some(self.dc),
                Some(&zero),
                COLORREF(0),
                Some(&BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() }),
                ULW_ALPHA,
            )
        }
    }
    /// How long a notification stays, in milliseconds. 0: until it's closed.
    fn timeout(&self) -> f32 {
        self.app.settings.read().map_or(0., |s| s.notification_timeout as f32)
    }
    /// Its time only runs while somebody could see it, and not while the mouse is on it. Whether it's over.
    fn runs_out(&mut self, seen: bool) -> bool {
        let all = self.timeout();
        if all == 0. || self.inside || !seen {
            (self.start, self.left) = (Instant::now(), 1.);
            return false;
        }
        self.left = 1. - self.start.elapsed().as_millis() as f32 / all;
        self.left <= 0.
    }
    /// Discord's own menu for somebody opens under this window, so this is one with what works from here.
    fn person(&self, id: u64, (x, y): (f32, f32)) -> Option<(Layer, Target)> {
        let server = self.dialog.as_ref().map(|d| &d.server).filter(|s| !s.is_empty())?;
        let t = Target::Member(server.clone(), id.to_string());
        let list = tools::entries(&self.app, &t);
        // Like Discord's, in parts: who it is, what there is about them, and their ID.
        let part = |e: Do| match e {
            Do::Profile | Do::Message => 0,
            Do::CopyId => 2,
            _ => 1,
        };
        let (mut items, w, mut h, row) = (vec![], 220., 8., row(false));
        for (n, e) in list.iter().enumerate() {
            if n > 0 && part(list[n - 1]) != part(*e) {
                items.push(item(Shape::Line, None, None, EDGE, h + 8., w - 2. * EDGE, 1.));
                h += GAP
            }
            items.push(item(Shape::Entry(false), Some(Act::Tool(*e)), None, EDGE, h, w - 2. * EDGE, row));
            let (l, _, lh) = self.d.text(tools::name(*e, &t), 14., 500, w - 17. - EDGE, 1).ok()?;
            items.push(item(Shape::Text(Ink::Text), None, Some(l), 17., h + (row - lh) / 2., w - 17. - EDGE, lh));
            h += row;
        }
        h += 8.;
        let (ww, wh) = (self.w as f32 / self.d.scale, self.h as f32 / self.d.scale);
        // On the mouse's other side where there's no room.
        let side = |at: f32, long: f32, end: f32| if at + long > end { (at - long).max(0.) } else { at };
        Some((Layer { items, height: h, scroll: 0., x: side(x, w, ww), y: side(y, h, wh), w, view: h }, t))
    }
    /// Opens the languages under what was clicked, or over it where there's no room, or shows those that fit what was typed.
    fn languages(&mut self, id: &'static str, search: String) -> Option<()> {
        let i = self.body.items.iter().find(|i| i.act == Some(Act::Choose(id)))?;
        let (x, top, w) = (self.body.x + i.x, self.body.y + i.y - self.body.scroll, i.w);
        let s = self.app.s();
        let (all, now) = (s.languages(id), s.text(id));
        let (fit, now) = (matching(all, &search), all.iter().position(|l| l.0 == now));
        const ROW: f32 = 40.;
        let most = |n: usize| n as f32 * ROW + 8.;
        // Its place doesn't change while there's less and less in it.
        let below = top + i.h + 4. + HEAD + most(5) <= self.h as f32 / self.d.scale;
        let view = most(fit.len().clamp(1, 5));
        let y = if below { top + i.h + 4. } else { (top - 4. - HEAD - view).max(4.) };
        let (t, _, th) = self.d.text(if search.is_empty() { "Search" } else { &search }, 16., 400, w - 28., 1).ok()?;
        let ink = if search.is_empty() { Ink::Muted } else { Ink::Text };
        let mut head = vec![item(Shape::Text(ink), None, Some(t), 14., (HEAD - th) / 2., w - 28., th)];
        head.push(item(Shape::Line, None, None, 1., HEAD - 1., w - 2., 1.));
        let mut rows = vec![];
        if fit.is_empty() {
            let (t, _, th) = self.d.text("No results found", 16., 400, w - 28., 1).ok()?;
            rows.push(item(Shape::Text(Ink::Muted), None, Some(t), 14., (view - th) / 2., w - 28., th))
        }
        for (row, (n, name)) in fit.iter().enumerate() {
            let (t, _, th) = self.d.text(name, 16., 400, w - 28., 1).ok()?;
            let y = 4. + row as f32 * ROW;
            rows.push(item(Shape::Entry(Some(*n) == now), Some(Act::Pick(*n)), None, 4., y, w - 8., ROW));
            rows.push(item(Shape::Text(Ink::Text), None, Some(t), 14., y + (ROW - th) / 2., w - 28., th));
        }
        let at = |items, y, view, height| Layer { items, height, scroll: 0., x, y, w, view };
        let mut rows = at(rows, y + HEAD, view, most(fit.len().max(1)));
        // The one that's picked is in the middle at first.
        if let Some(n) = now.filter(|_| search.is_empty()) {
            rows.scroll = (n as f32 * ROW - 2. * ROW).clamp(0., rows.end())
        }
        self.hover = None;
        self.list = Some(List { id, search, head: at(head, y, HEAD, HEAD), rows });
        Some(())
    }
    /// What the keyboard and the mouse do while the languages are open. Nothing else gets any of it.
    fn listed(&mut self, m: u32, wp: WPARAM, x: f32, y: f32) -> Option<After> {
        let l = self.list.as_mut()?;
        let inside = |l: &Layer| x >= l.x && x < l.x + l.w && y >= l.y && y < l.y + l.view;
        let mut pick = None;
        match m {
            WM_MOUSEWHEEL => {
                l.rows.scroll = (l.rows.scroll - (wp.0 >> 16 & 0xffff) as i16 as f32 / 120. * 100.).clamp(0., l.rows.end());
                self.hover = None
            }
            WM_CHAR => {
                let Some(c) = char::from_u32(wp.0 as u32).filter(|c| !c.is_control()) else { return Some(After::Handled) };
                let (id, search) = (l.id, format!("{}{c}", l.search));
                self.languages(id, search);
            }
            WM_KEYDOWN => match VIRTUAL_KEY(wp.0 as u16) {
                VK_ESCAPE => self.list = None,
                VK_BACK => {
                    let (id, mut search) = (l.id, std::mem::take(&mut l.search));
                    search.pop();
                    self.languages(id, search);
                }
                VK_RETURN => pick = l.rows.items.iter().find_map(|i| i.act),
                _ => return Some(After::Handled),
            },
            WM_LBUTTONDOWN if inside(&l.head) || inside(&l.rows) => return Some(After::Handled),
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => (self.list, self.pressed, self.hover) = (None, m == WM_LBUTTONDOWN, None),
            WM_LBUTTONUP => match self.hit(x, y) {
                Some(a) => pick = Some(a),
                None => return Some(After::Handled),
            },
            _ => return None,
        }
        if let Some(Act::Pick(n)) = pick {
            let id = self.list.take()?.id;
            {
                let mut s = self.app.settings.write().unwrap_or_else(|e| e.into_inner());
                if let Some((code, _)) = s.languages(id).get(n) {
                    s.set_text(id, code);
                    s.save()
                }
            }
            return self.again();
        }
        let _ = self.draw();
        Some(After::Handled)
    }
    /// The same dialog, after something it shows changed.
    fn again(&mut self) -> Option<After> {
        let mut d = self.dialog.take()?;
        (d.scroll, d.back) = (self.body.scroll, self.back.take());
        Some(After::Again(d))
    }
    fn hit(&self, x: f32, y: f32) -> Option<Act> {
        let all = match (&self.menu, &self.list) {
            (_, Some(l)) => vec![&l.rows],
            (Some((m, _)), _) => vec![m],
            _ => vec![&self.body, &self.foot],
        };
        all.into_iter()
            .filter(|l| x >= l.x && x < l.x + l.w && y >= l.y && y < l.y + l.view)
            .find_map(|l| l.items.iter().rev().filter(|i| i.act.is_some()).find(|i| i.has(x - l.x, y - l.y + l.scroll))?.act)
    }
    /// Where something on a hidden channel's page is in Discord's window, in its pixels.
    fn beside(&self, a: Act) -> Option<[f32; 4]> {
        let (l, i, k, o) = (self.lock.as_ref()?, self.body.items.iter().find(|i| i.act == Some(a))?, self.d.scale, area(self.owner));
        Some([(l.at.left - o.left) as f32 / k + self.body.x + i.x, (l.at.top - o.top) as f32 / k + self.body.y + i.y - self.body.scroll, i.w, i.h])
    }
    /// Something else is pointed at. The date on a hidden channel's page says more then.
    fn point_at(&mut self, h: Option<Act>) {
        let was = std::mem::replace(&mut self.hover, h);
        if (was == Some(Act::When)) == (h == Some(Act::When)) {
            return;
        }
        let tip = (|| {
            let (l, i) = (self.lock.as_ref()?, self.body.items.iter().find(|i| h == Some(Act::When) && i.act == h)?);
            let (k, top) = (self.d.scale, i.y - self.body.scroll);
            let at = RECT {
                left: l.at.left + (i.x * k) as i32,
                top: l.at.top + (top * k) as i32,
                right: l.at.left + ((i.x + i.w) * k) as i32,
                bottom: l.at.top + ((top + i.h) * k) as i32,
            };
            Some(Show::Tip { at, text: crate::server::full_date(l.page.created), above: true })
        })();
        send(&self.app, tip.unwrap_or(Show::NoTip));
    }
    fn event(&mut self, m: u32, wp: WPARAM, lp: LPARAM) -> Option<After> {
        let (x, y) = ((lp.0 & 0xffff) as i16 as f32 / self.d.scale, (lp.0 >> 16 & 0xffff) as i16 as f32 / self.d.scale);
        match m {
            WM_MOUSEMOVE => self.inside = true,
            WM_MOUSELEAVE => self.inside = false,
            _ => {}
        }
        // A confirmation can appear under the pointer in the middle of another click.
        if m == WM_LBUTTONDOWN && self.kind == Kind::Dialog {
            self.confirm = self.hit(x, y)
        } else if m == WM_MOUSELEAVE {
            self.confirm = None
        }
        let confirmation = if m == WM_LBUTTONUP { self.confirm.take() } else { None };
        if let Some(a) = self.listed(m, wp, x, y) {
            return Some(a);
        }
        let l = &mut self.body;
        match m {
            WM_MOUSEMOVE if self.pick => self.point(x, y, true),
            WM_MOUSEMOVE => {
                if let Some((y0, s0)) = self.drag {
                    if let Some((_, h)) = l.thumb() {
                        l.scroll = (s0 + (y - y0) * l.end() / (l.view - 8. - h).max(1.)).clamp(0., l.end())
                    }
                } else {
                    let h = self.hit(x, y);
                    unsafe {
                        SetCursor(
                            LoadCursorW(
                                None,
                                if matches!(h, Some(Act::Edit(_))) {
                                    IDC_IBEAM
                                } else if h.is_some() && h != Some(Act::When) {
                                    IDC_HAND
                                } else {
                                    IDC_ARROW
                                },
                            )
                            .ok(),
                        );
                        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: self.hwnd,
                            dwHoverTime: 0,
                        });
                    }
                    if h == self.hover {
                        return Some(After::Handled);
                    }
                    self.point_at(h);
                }
            }
            WM_MOUSELEAVE => {
                self.down = None;
                self.point_at(None)
            }
            WM_RBUTTONUP if self.kind == Kind::Note => return Some(After::Close),
            WM_RBUTTONUP if self.kind == Kind::Dialog => {
                self.menu = None;
                self.menu = match self.hit(x, y) {
                    Some(Act::Profile(id)) => self.person(id, (x, y)),
                    _ => None,
                };
                self.point_at(None)
            }
            // Until it's closed, nothing else does anything. A click next to it only closes it.
            WM_LBUTTONDOWN if self.menu.is_some() => {
                if self.menu.as_ref().is_some_and(|(m, _)| x >= m.x && x < m.x + m.w && y >= m.y && y < m.y + m.view) {
                    return Some(After::Handled);
                }
                (self.menu, self.pressed) = (None, true);
            }
            WM_KEYDOWN if self.menu.is_some() => {
                if VIRTUAL_KEY(wp.0 as u16) == VK_ESCAPE {
                    self.menu = None
                }
            }
            WM_MOUSEWHEEL if self.menu.is_some() => {}
            WM_MOUSEWHEEL if matches!(self.hover, Some(Act::Edit(_))) => {
                if let Some((.., view, _, h)) = self.field() {
                    let e = self.edit.as_mut().unwrap();
                    e.shift = (e.shift - (wp.0 >> 16 & 0xffff) as i16 as f32 / 120. * 60.).clamp(0., (h - view).max(0.));
                }
            }
            WM_CHAR => {
                let c = wp.0 as u16;
                let e = self.edit.as_mut()?;
                if c >= 32 && c != 127 {
                    e.put(&[c]);
                    self.reveal()
                }
            }
            WM_MOUSEWHEEL => {
                l.scroll = (l.scroll - (wp.0 >> 16 & 0xffff) as i16 as f32 / 120. * 100.).clamp(0., l.end());
                self.point_at(None)
            }
            // Like in Vencord, a click next to the small profile only closes it.
            WM_LBUTTONDOWN if self.popout && self.lock.as_ref().is_some_and(|l| !l.holes.is_empty()) => {
                self.popout = false;
                self.pressed = true;
                escape(self.owner);
                return Some(After::Handled);
            }
            WM_LBUTTONUP if std::mem::take(&mut self.pressed) => return Some(After::Handled),
            WM_LBUTTONDOWN if self.kind == Kind::Menu => {
                self.down = self.hit(x, y);
                return Some(After::Handled);
            }
            WM_LBUTTONDOWN => {
                if l.thumb().is_some() && x > l.x + l.w - 16. && x <= l.x + l.w && y >= l.y && y <= l.y + l.view {
                    self.drag = Some((y, l.scroll));
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                } else if self.edit.is_some() {
                    if std::env::var_os("CUTECORD_SANDBOX").is_none() {
                        unsafe {
                            let _ = SetForegroundWindow(self.hwnd);
                            let _ = SetFocus(Some(self.hwnd));
                        }
                    }
                    if !matches!(self.hit(x, y), Some(Act::Edit(_))) {
                        return Some(After::Handled);
                    }
                    self.pick = true;
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.point(x, y, wp.0 & 4 != 0);
                    let _ = self.draw();
                }
                return Some(After::Handled);
            }
            WM_LBUTTONUP => {
                if self.drag.take().is_some() || std::mem::take(&mut self.pick) {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    return Some(After::Handled);
                }
                let whole = self.body.view + self.foot.view;
                let down = self.down.take();
                return Some(match self.hit(x, y) {
                    hit @ Some(Act::Tool(Do::Embeds { .. } | Do::Translate { .. })) if down != hit => After::Handled,
                    Some(Act::Tool(d)) if self.menu.is_some() => {
                        let t = self.menu.take()?.1;
                        let Target::Member(_, id) = &t else { return None };
                        match d {
                            Do::Profile => {
                                self.app.open_profile(id.parse().unwrap_or(0));
                                After::Close
                            }
                            Do::Message => {
                                self.app.open_messages(id.parse().unwrap_or(0));
                                After::Close
                            }
                            _ => {
                                self.hover = None;
                                let _ = self.draw();
                                After::Run(d, t)
                            }
                        }
                    }
                    Some(Act::Tool(d)) => After::Run(d, self.target.clone()?),
                    Some(Act::Profile(id)) if self.kind == Kind::Lock => {
                        self.popout = true;
                        self.app.open_profile_by(id, self.beside(Act::Profile(id)));
                        After::Handled
                    }
                    Some(Act::Profile(id)) => {
                        self.app.open_profile(id);
                        After::Close
                    }
                    Some(Act::Press(n)) => match self.press.get(n)? {
                        Press::Copy(t) => {
                            crate::win::copy(t);
                            send(&self.app, Show::Toast("Copied to clipboard!".into()));
                            After::Handled
                        }
                        Press::Open(u) => {
                            crate::win::open(u);
                            After::Handled
                        }
                        Press::Go(g, ch) => {
                            self.app.go_to(g, ch, std::time::Duration::ZERO);
                            if self.kind == Kind::Lock {
                                After::Handled
                            } else {
                                After::Close
                            }
                        }
                        Press::Save => self.save()?,
                        Press::Reset => After::Write(self.target.clone()?, None),
                        Press::Restart if confirmation != Some(Act::Press(n)) => After::Handled,
                        Press::Restart => {
                            self.app.restart.set();
                            After::Close
                        }
                        Press::Close => After::Close,
                        Press::Profile(id) => {
                            self.app.open_profile(*id);
                            After::Close
                        }
                        Press::Off(id) => {
                            self.app.switch(id, false);
                            After::Close
                        }
                        Press::Answer(_, Answer::Yes) if confirmation != Some(Act::Press(n)) => After::Handled,
                        Press::Answer(to, a) => {
                            if let Some(to) = to.lock().unwrap().take() {
                                let _ = to.send(*a);
                            }
                            After::Close
                        }
                    },
                    Some(Act::Tab(n)) => {
                        let mut d = self.dialog.take()?;
                        if n == d.tab {
                            self.dialog = Some(d);
                            After::Handled
                        } else {
                            (d.tab, d.scroll) = (n, 0.);
                            d.seen.clear();
                            // Like in Vencord, who's in the server is only looked up for a tab that's opened, and once.
                            if !d.server.is_empty() && n > 0 && !d.asked.contains(&n) {
                                d.asked.push(n);
                                let (app, server, serial) = (self.app.clone(), d.server.clone(), d.serial);
                                self.app.rt.spawn(async move { crate::server::people(&app, &server, serial, n).await });
                            }
                            After::Again(d)
                        }
                    }
                    Some(Act::When) => After::Handled,
                    Some(Act::Choose(id)) => {
                        self.languages(id, String::new());
                        if std::env::var_os("CUTECORD_SANDBOX").is_none() {
                            unsafe {
                                let _ = SetForegroundWindow(self.hwnd);
                                let _ = SetFocus(Some(self.hwnd));
                            }
                        }
                        let _ = self.draw();
                        After::Handled
                    }
                    Some(Act::Option(id)) => {
                        self.app.switch(id, !self.app.s().option(id));
                        self.again()?
                    }
                    Some(Act::Reveal(n)) if self.kind == Kind::Lock => {
                        let mut l = self.lock.clone()?;
                        l.seen.push(n);
                        After::Page(l)
                    }
                    Some(Act::Reveal(n)) => {
                        let mut d = self.dialog.take()?;
                        d.seen.push(n);
                        d.scroll = self.body.scroll;
                        After::Again(d)
                    }
                    Some(Act::View(n)) => After::View(self.dialog.as_ref()?.views.get(n)?.1.clone()),
                    Some(Act::Edit(_)) => After::Handled,
                    Some(_) => After::Close,
                    None if self.menu.is_none()
                        && self.kind == Kind::Dialog
                        && (x < self.body.x || x > self.body.x + self.body.w || y < self.body.y || y > self.body.y + whole) =>
                    {
                        After::Close
                    }
                    None => After::Handled,
                });
            }
            WM_KEYDOWN if VIRTUAL_KEY(wp.0 as u16) == VK_ESCAPE => return Some(After::Close),
            WM_KEYDOWN if self.edit.is_some() => {
                let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
                return self.key(VIRTUAL_KEY(wp.0 as u16), down(VK_CONTROL), down(VK_SHIFT));
            }
            WM_TIMER if self.kind == Kind::Timer => {
                let _ = self.tick();
            }
            WM_TIMER if self.kind == Kind::Menu => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), 1);
                }
                self.d.bg = menu_colour(self.owner, self.probe)
            }
            WM_TIMER if self.kind == Kind::Note => {
                let was = self.left;
                if self.runs_out(crate::notify::focused(&self.app)) {
                    return Some(After::Close);
                }
                if was == self.left {
                    return Some(After::Handled);
                }
            }
            WM_TIMER => return Some(After::Close),
            _ => return None,
        }
        let _ = self.draw();
        Some(After::Handled)
    }
}

/// Closes what Discord has on top.
fn escape(owner: HWND) {
    unsafe {
        for (m, l) in [(WM_KEYDOWN, 0x0001_0001), (WM_KEYUP, 0xc001_0001u32 as i32 as isize)] {
            let _ = PostMessageW(Some(owner), m, WPARAM(VK_ESCAPE.0 as usize), LPARAM(l));
        }
    }
}

extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        // Discord keeps the keyboard while its menu is open.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => return LRESULT(1),
        _ => {}
    }
    let done = POPS.with(|p| {
        let mut p = p.try_borrow_mut().ok()?;
        let p = p.iter_mut().find(|p| p.hwnd == h)?;
        Some((p.kind, p.owner, p.app.clone(), p.event(m, w, l)?))
    });
    match done {
        None if crate::page::over(h, m, w, l) => {}
        None => return unsafe { DefWindowProcW(h, m, w, l) },
        Some((_, _, _, After::Handled)) => {}
        Some((k, owner, app, After::Close)) => match POPS.with(|p| p.borrow_mut().iter_mut().find(|p| p.hwnd == h).and_then(|p| p.back.take())) {
            Some(d) => {
                if let Err(e) = dialog(&app, owner, *d) {
                    eprintln!("showing something failed: {e}");
                    close(k)
                }
            }
            None => {
                close(k);
                if matches!(k, Kind::Note | Kind::Notice) {
                    if let Err(e) = next(&app, owner, k) {
                        eprintln!("showing something failed: {e}")
                    }
                }
            }
        },
        Some((_, _, app, After::View(url))) => {
            let to = app.clone();
            // Animated ones are shown as they start.
            app.rt.spawn(async move {
                send(
                    &to,
                    match tools::picture(&to, &url.replace(".webp?", ".png?").replace("&animated=true", ""), 1024).await {
                        Some(p) => Show::View(p, url),
                        None => Show::Sorry("Couldn't load the image".into()),
                    },
                )
            });
        }
        Some((k, _, app, After::Write(t, text))) => {
            close(k);
            if let Target::Message { channel, id } = t {
                app.fake_message(&channel, &id, text)
            }
        }
        Some((_, owner, app, After::Page(l))) => {
            if let Err(e) = lock(&app, owner, l) {
                eprintln!("showing something failed: {e}")
            }
        }
        Some((_, owner, app, After::Again(d))) => {
            if let Err(e) = dialog(&app, owner, d) {
                eprintln!("showing something failed: {e}")
            }
        }
        Some((Kind::Dialog, _, app, After::Run(d, t))) => tools::over(&app, d, t),
        Some((k, owner, app, After::Run(d, t))) => {
            close(k);
            // Closes Discord's half of the menu.
            escape(owner);
            tools::start(&app, d, t);
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn durations_read_like_vencords() {
        assert_eq!([5, 65, 3725, 90061].map(|s| duration(s, false)), ["00:05", "01:05", "01:02:05", "1d 01:01:01"]);
        assert_eq!([5, 65, 3725, 90061].map(|s| duration(s, true)), ["5s", "1m 5s", "1h 2m 5s", "1d 1h 1m 1s"]);
    }
    #[test]
    fn entries_go_where_there_is_room() {
        let (room, r) = (RECT { left: 0, top: 0, right: 1000, bottom: 800 }, |top, bottom| RECT { left: 100, top, right: 300, bottom });
        assert_eq!(place(r(100, 300), 60, 9, room), RECT { left: 100, top: 291, right: 300, bottom: 351 });
        assert_eq!(place(r(10, 795), 60, 9, room), RECT { left: 299, top: 735, right: 499, bottom: 795 });
    }
    #[test]
    fn menu_icons_and_labels() {
        use windows::Win32::Graphics::DirectWrite::DWRITE_LINE_METRICS;
        let entries = vec![
            Do::Edit,
            Do::Highlight,
            Do::Forget,
            Do::History,
            Do::CopyFile,
            Do::SaveVoice,
            Do::Raw,
            Do::Embeds { suppress: true, account: 1 },
            Do::Embeds { suppress: false, account: 1 },
            Do::ServerInfo,
        ];
        let m = Menu { at: RECT::default(), target: Target::Message { channel: "1".into(), id: "2".into() }, icons: true, entries };
        let mut fonts = vec![];
        if let Some(p) = std::env::var_os("CUTECORD_TEST_EXE").and_then(|e| crate::scan::Pe::open(std::path::Path::new(&e)).ok()) {
            fonts = p.fonts("gg sans").iter().map(|(a, n)| p.bytes(*a, *n).unwrap().to_vec()).collect();
        }
        for (w, d) in [(158., Draw::new(&[]).unwrap()), (158., Draw::new(&fonts).unwrap()), (196., Draw::new(&fonts).unwrap())] {
            let items = menu_items(&d, &m, w).unwrap();
            let h = EDGE + GAP + row(true) * m.entries.len() as f32;
            let layer = Layer { items, w, height: h, view: h, ..Default::default() };
            let pic = d.snapshot(&layer).unwrap();
            if let Some(out) = std::env::var_os("CUTECORD_TEST_SHOTS") {
                std::fs::write(std::path::Path::new(&out).join(format!("menu_{w}x{h}.bgra")), &pic.px).unwrap()
            }
            let mut icons = std::collections::HashSet::new();
            for (n, &e) in m.entries.iter().enumerate() {
                let y = GAP as usize + n * row(true) as usize + 9;
                let icon: Vec<_> = pic.px.chunks_exact(w as usize * 4).skip(y).take(18).flat_map(|line| line[18 * 4..36 * 4].chunks_exact(4)).collect();
                assert!(icon.iter().filter(|p| p[2] > 110).count() > 20, "{e:?}");
                assert_eq!(icon.iter().any(|p| p[2] > 180 && p[1] < 100), tools::danger(e));
                assert!(icons.insert(icon), "duplicate icon for {e:?}");
            }
            for label in layer.items.iter().filter(|i| i.layout.is_some()) {
                assert!(label.h <= row(true));
                let (mut lines, mut count) = ([DWRITE_LINE_METRICS::default(); 2], 0);
                unsafe { label.layout.as_ref().unwrap().GetLineMetrics(Some(&mut lines), &mut count).unwrap() }
                assert!(count > 0 && lines[..count as usize].iter().all(|l| !l.isTrimmed.as_bool()));
            }
        }
    }
    /// Notifications and bars, off-screen: one after the other, and they go when they're clicked or their time is over.
    #[test]
    fn notifications() {
        let shots = std::env::var_os("CUTECORD_TEST_SHOTS");
        unsafe { std::env::set_var("CUTECORD_SANDBOX", "1") };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _in = rt.enter();
        let app = crate::app::App::new(crate::settings::Settings::busy()).unwrap();
        if let Some(p) = std::env::var_os("CUTECORD_TEST_EXE").and_then(|e| crate::scan::Pe::open(std::path::Path::new(&e)).ok()) {
            *app.fonts.write().unwrap() = p.fonts("gg sans").iter().map(|(a, n)| p.bytes(*a, *n).unwrap().to_vec()).collect()
        }
        unsafe {
            let owner = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("test"), WS_POPUP, -9000, 100, 1400, 800, None, None, None, None)
                .unwrap();
            let with = |k: Kind, f: &mut dyn FnMut(&mut Pop)| POPS.with(|p| f(p.borrow_mut().iter_mut().find(|p| p.kind == k).expect("not there")));
            let shot = |k: Kind, name: &str| {
                with(k, &mut |p| {
                    let _ = p.draw();
                    let mut bi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: p.w, biHeight: -p.h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                        ..Default::default()
                    };
                    let mut px = vec![0u8; (p.w * p.h * 4) as usize];
                    GetDIBits(p.dc, p.bmp, 0, p.h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
                    if let Some(out) = &shots {
                        std::fs::write(std::path::Path::new(out).join(format!("{name}_{}x{}.bgra", p.w, p.h)), px).unwrap()
                    }
                })
            };
            let say = |body: &str, profile, picture| {
                let note = crate::notify::Note { title: "Relationship Notifier".into(), body: body.into(), icon: None, profile };
                NOTES.with(|l| l.borrow_mut().push_back(crate::notify::Bubble { note, picture }))
            };
            say("ann.example removed you as a friend.", Some(5), Some(Picture::blank()));
            say("You were removed from the server A server with a name that takes more than one line.", None, None);
            next(&app, owner, Kind::Note).unwrap();
            let a = area(owner);
            with(Kind::Note, &mut |p| {
                let mut r = RECT::default();
                GetWindowRect(p.hwnd, &mut r).unwrap();
                let by = |n: f32| (n * p.d.scale) as i32;
                assert_eq!((a.right - r.right, a.bottom - r.bottom), (by(16.), by(16.)));
                assert!(matches!(p.press[0], Press::Profile(5)));
                // Its time only runs while it can be seen and isn't pointed at.
                p.start -= std::time::Duration::from_secs(2);
                assert!(!p.runs_out(true) && p.left < 0.61 && p.left > 0.4);
            });
            shot(Kind::Note, "note");
            with(Kind::Note, &mut |p| {
                p.start -= std::time::Duration::from_secs(9);
                assert!(!p.runs_out(false) && p.left == 1.);
                p.start -= std::time::Duration::from_secs(9);
                p.event(WM_MOUSEMOVE, WPARAM(0), LPARAM(0));
                assert!(!p.runs_out(true) && p.left == 1.);
                p.event(WM_MOUSELEAVE, WPARAM(0), LPARAM(0));
                p.start -= std::time::Duration::from_secs(9);
                assert!(p.runs_out(true));
                p.app.settings.write().unwrap().notification_timeout = 0;
                assert!(!p.runs_out(true));
                p.app.settings.write().unwrap().notification_timeout = 5000;
            });
            // A right click closes it, and the next one comes.
            let w = POPS.with(|p| p.borrow().iter().find(|p| p.kind == Kind::Note).unwrap().hwnd);
            SendMessageW(w, WM_RBUTTONUP, None, None);
            with(Kind::Note, &mut |p| assert!(matches!(p.press[0], Press::Close)));
            shot(Kind::Note, "note_long");
            let w = POPS.with(|p| p.borrow().iter().find(|p| p.kind == Kind::Note).unwrap().hwnd);
            SendMessageW(w, WM_RBUTTONUP, None, None);
            assert!(!showing(Kind::Note));

            NOTICES.with(|l| l.borrow_mut().extend(["ann.example removed you as a friend.".to_string(), "x".repeat(900)]));
            next(&app, owner, Kind::Notice).unwrap();
            shot(Kind::Notice, "notice");
            // As wide as Discord, also when that changes.
            SetWindowPos(owner, None, -9000, 100, 700, 800, SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
            follow();
            with(Kind::Notice, &mut |p| assert_eq!(p.w, 700));
            let (w, at) = POPS.with(|p| {
                let p = p.borrow();
                let p = p.iter().find(|p| p.kind == Kind::Notice).unwrap();
                let (b, k) = (p.body.items.iter().find(|i| i.shape == Shape::Outline).unwrap(), p.d.scale);
                (p.hwnd, LPARAM((((b.y + b.h / 2.) * k) as isize) << 16 | ((b.x + b.w / 2.) * k) as isize))
            });
            SendMessageW(w, WM_LBUTTONDOWN, None, Some(at));
            SendMessageW(w, WM_LBUTTONUP, None, Some(at));
            with(Kind::Notice, &mut |p| {
                let (t, b) = (&p.body.items[0], &p.body.items[1]);
                assert!(t.x >= 0. && t.x + t.w <= b.x && b.x + b.w < 672.);
            });
            shot(Kind::Notice, "notice_long");
            close_all();
            assert!(!showing(Kind::Notice));
            let _ = DestroyWindow(owner);
        }
    }
    /// The commits of an update, off-screen: every row opens its own, and the button stays below however many there are.
    #[test]
    fn update_dialog() {
        let Some(out) = std::env::var_os("CUTECORD_TEST_SHOTS") else { return };
        unsafe { std::env::set_var("CUTECORD_SANDBOX", "1") };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _in = rt.enter();
        let app = crate::app::App::new(crate::settings::Settings::busy()).unwrap();
        if let Some(p) = std::env::var_os("CUTECORD_TEST_EXE").and_then(|e| crate::scan::Pe::open(std::path::Path::new(&e)).ok()) {
            *app.fonts.write().unwrap() = p.fonts("gg sans").iter().map(|(a, n)| p.bytes(*a, *n).unwrap().to_vec()).collect()
        }
        unsafe {
            let owner =
                CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("test"), WS_POPUP, -9000, 100, 900, 700, None, None, None, None).unwrap();
            for n in [3, 60] {
                let (d, answer) = crate::update::example(n);
                dialog(&app, owner, d).unwrap();
                POPS.with(|p| {
                    let mut p = p.borrow_mut();
                    let p = p.iter_mut().find(|p| p.kind == Kind::Dialog).unwrap();
                    let mut bi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: p.w, biHeight: -p.h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                        ..Default::default()
                    };
                    let mut px = vec![0u8; (p.w * p.h * 4) as usize];
                    GetDIBits(p.dc, p.bmp, 0, p.h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
                    std::fs::write(std::path::Path::new(&out).join(format!("update{n}_{}x{}.bgra", p.w, p.h)), px).unwrap();
                    let rows: Vec<_> = p.body.items.iter().filter(|i| i.shape == Shape::Lit).map(|i| i.act).collect();
                    assert_eq!(rows.len(), n);
                    for (i, a) in rows.iter().enumerate() {
                        let Some(Act::Press(at)) = a else { panic!() };
                        assert!(matches!(&p.press[*at], Press::Open(u) if u.ends_with(&format!("/commit/{i:040x}"))))
                    }
                    assert!(p.foot.y + p.foot.view <= p.h as f32 / p.d.scale);
                    let b = &p.foot.items[0];
                    let at = LPARAM((((p.foot.y + b.y + b.h / 2.) * p.d.scale) as isize) << 16 | ((p.foot.x + b.x + b.w / 2.) * p.d.scale) as isize);
                    p.event(WM_LBUTTONDOWN, WPARAM(0), at);
                    assert!(matches!(p.event(WM_LBUTTONUP, WPARAM(0), at), Some(After::Close)));
                });
                assert_eq!(rt.block_on(answer).unwrap(), Answer::Yes);
                close_all()
            }
            let _ = DestroyWindow(owner);
        }
    }
    /// Translate's window, off-screen: a language is searched for and picked, and what's sent can be translated from there on.
    #[test]
    fn translate_dialog() {
        let shots = std::env::var_os("CUTECORD_TEST_SHOTS");
        unsafe { std::env::set_var("CUTECORD_SANDBOX", "1") };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _in = rt.enter();
        let mut s = crate::settings::Settings::busy();
        s.plugins.translate = true;
        s.translate_service = "google".into();
        (s.received_output, s.auto_translate, s.dismissed_auto_translate_alert) = ("en".into(), false, false);
        let app = crate::app::App::new(s).unwrap();
        if let Some(p) = std::env::var_os("CUTECORD_TEST_EXE").and_then(|e| crate::scan::Pe::open(std::path::Path::new(&e)).ok()) {
            *app.fonts.write().unwrap() = p.fonts("gg sans").iter().map(|(a, n)| p.bytes(*a, *n).unwrap().to_vec()).collect()
        }
        unsafe {
            let owner =
                CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("test"), WS_POPUP, -9000, 100, 900, 800, None, None, None, None).unwrap();
            let with = |f: &mut dyn FnMut(&mut Pop) -> Option<After>| {
                let r = POPS.with(|p| f(p.borrow_mut().iter_mut().find(|p| p.kind == Kind::Dialog).unwrap()));
                if let Some(After::Again(d)) = r {
                    dialog(&app, owner, d).unwrap();
                    return None;
                }
                r
            };
            // A click in the middle of something, on whichever part it's in.
            let click = |a: Act| {
                with(&mut |p| {
                    let of = |l: &Layer| l.items.iter().find(|i| i.act == Some(a)).map(|i| (l.x + i.x + i.w / 2., l.y + i.y - l.scroll + i.h / 2.));
                    let (x, y) =
                        p.list.as_ref().and_then(|l| of(&l.rows)).or_else(|| of(&p.body)).or_else(|| of(&p.foot)).unwrap_or_else(|| panic!("not there"));
                    let k = p.d.scale;
                    let at = LPARAM(((y * k) as isize) << 16 | (x * k) as isize);
                    p.event(WM_LBUTTONDOWN, WPARAM(0), at);
                    p.event(WM_LBUTTONUP, WPARAM(0), at)
                })
            };
            let shot = |name: &str| {
                with(&mut |p| {
                    let _ = p.draw();
                    let mut bi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: p.w, biHeight: -p.h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                        ..Default::default()
                    };
                    let mut px = vec![0u8; (p.w * p.h * 4) as usize];
                    GetDIBits(p.dc, p.bmp, 0, p.h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
                    if let Some(out) = &shots {
                        std::fs::write(std::path::Path::new(out).join(format!("{name}_{}x{}.bgra", p.w, p.h)), px).unwrap()
                    }
                    None
                });
            };
            let window = || {
                let Show::Dialog(d) = crate::translate::window() else { panic!() };
                dialog(&app, owner, d).unwrap()
            };
            window();
            shot("translate_window");
            for id in ["received_input", "received_output", "sent_input", "sent_output"] {
                assert!(click(Act::Choose(id)).is_none_or(|a| matches!(a, After::Handled)));
                with(&mut |p| {
                    assert_eq!(p.list.as_ref().map(|l| l.id), Some(id));
                    // Escape closes the list first.
                    p.event(WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
                    assert!(p.list.is_none());
                    None
                });
            }
            click(Act::Choose("received_output"));
            shot("translate_list");
            with(&mut |p| {
                for c in "germ".encode_utf16() {
                    p.event(WM_CHAR, WPARAM(c as usize), LPARAM(0));
                }
                assert_eq!(p.list.as_ref().unwrap().rows.items.iter().filter(|i| i.act.is_some()).count(), 1);
                None
            });
            shot("translate_search");
            with(&mut |p| p.event(WM_KEYDOWN, WPARAM(VK_RETURN.0 as usize), LPARAM(0)));
            assert_eq!(app.s().text("received_output"), "de");
            click(Act::Choose("received_output"));
            let all = app.s().languages("received_output");
            // It opens where the current one is.
            with(&mut |p| {
                assert!(p.list.as_ref().unwrap().rows.scroll > 0.);
                p.event(WM_MOUSEWHEEL, WPARAM(0x7ff8 << 16), LPARAM(0));
                p.event(WM_MOUSEWHEEL, WPARAM(0x7ff8 << 16), LPARAM(0));
                None
            });
            click(Act::Pick(1));
            assert_eq!(app.s().text("received_output"), all[1].0);
            click(Act::Option("auto_translate"));
            assert!(app.s().auto_translate);
            shot("translate_on");
            close_all();

            // What's said the first time it's turned on by the button, until it shouldn't be.
            app.switch("auto_translate", false);
            dialog(&app, owner, crate::translate::tests::alert_window()).unwrap();
            shot("translate_alert");
            click(Act::Option("dismissed_auto_translate_alert"));
            assert!(app.s().dismissed_auto_translate_alert);
            app.switch("auto_translate", true);
            let n = POPS.with(|p| p.borrow().iter().find(|p| p.kind == Kind::Dialog).unwrap().press.iter().position(|b| matches!(b, Press::Off(_)))).unwrap();
            assert!(matches!(click(Act::Press(n)), Some(After::Close)));
            assert!(!app.s().auto_translate);
            close_all();
            let _ = DestroyWindow(owner);
        }
    }
    /// ServerInfo's dialog, off-screen: tabs fill once they're opened, and pictures open over it.
    #[test]
    fn server_dialog() {
        let Some(out) = std::env::var_os("CUTECORD_TEST_SHOTS") else { return };
        unsafe { std::env::set_var("CUTECORD_SANDBOX", "1") };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _in = rt.enter();
        let app = crate::app::App::new(crate::settings::Settings::busy()).unwrap();
        if let Some(p) = std::env::var_os("CUTECORD_TEST_EXE").and_then(|e| crate::scan::Pe::open(std::path::Path::new(&e)).ok()) {
            *app.fonts.write().unwrap() = p.fonts("gg sans").iter().map(|(a, n)| p.bytes(*a, *n).unwrap().to_vec()).collect()
        }
        // No pictures: nothing is loaded from the network, and the owner is known.
        let guild = serde_json::json!({ "id": "9", "joined_at": "2024-01-01T00:00:00+00:00", "properties": { "name": "Cute server", "vanity_url_code": "cute", "description": "Hello", "owner_id": "5", "preferred_locale": "en-US" }, "roles": [{ "id": "9", "permissions": "1024" }], "channels": [{ "id": "1", "type": 0 }] });
        {
            let mut st = app.st();
            st.note_guild(&guild);
            st.me = "4".into();
            st.note_user(&serde_json::json!({ "id": "5", "username": "ann" }))
        }
        let Show::Dialog(mut d) = rt.block_on(crate::server::info(&app, "9")) else { panic!() };
        assert_eq!(
            (d.acronym.as_deref(), d.badge, d.tabs.iter().map(|t| t.0.as_str()).collect::<Vec<_>>()),
            (Some("Cs"), false, vec!["Server Info", "Friends", "Blocked Users", "Ignored Users"])
        );
        // One red dot, for the owner.
        let mut bmp = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        bmp.resize(54, 0);
        bmp.extend([0, 0, 255, 0]);
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let red = || Picture::decode(&bmp, 64).unwrap();
        let own = d.pictures.len();
        d.views = vec![(own, "https://example.invalid/a.webp?size=512".into())];
        d.pictures.push(red());
        if let Some(Block::Info(l)) = d.tabs[0].1.iter_mut().find(|b| matches!(b, Block::Info(_))) {
            assert_eq!(l[0].1, "@ann");
            l[0].2 = Some(own)
        } else {
            panic!()
        }
        let serial = d.serial;
        // Not asked for in a test.
        d.asked = vec![1];
        unsafe {
            let owner =
                CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("test"), WS_POPUP, -9000, 100, 900, 700, None, None, None, None).unwrap();
            let shot = |name: &str| {
                POPS.with(|p| {
                    let p = p.borrow();
                    let p = p.iter().find(|p| p.kind == Kind::Dialog).unwrap();
                    let mut bi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: p.w, biHeight: -p.h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                        ..Default::default()
                    };
                    let mut px = vec![0u8; (p.w * p.h * 4) as usize];
                    GetDIBits(p.dc, p.bmp, 0, p.h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
                    std::fs::write(std::path::Path::new(&out).join(format!("{name}_{}x{}.bgra", p.w, p.h)), px).unwrap();
                })
            };
            // Clicks the middle of whatever does this.
            let click = |a: Act| {
                POPS.with(|p| {
                    let mut p = p.borrow_mut();
                    let p = p.iter_mut().find(|p| p.kind == Kind::Dialog).unwrap();
                    let i = p.body.items.iter().find(|i| i.act == Some(a)).unwrap();
                    let (x, y) = ((p.body.x + i.x + i.w / 2.) * p.d.scale, (p.body.y + i.y + i.h / 2.) * p.d.scale);
                    p.event(WM_LBUTTONUP, WPARAM(0), LPARAM((y as isize) << 16 | x as isize))
                })
            };
            dialog(&app, owner, d).unwrap();
            shot("server");
            assert!(matches!(click(Act::View(0)), Some(After::View(u)) if u.ends_with("a.webp?size=512")));
            let Some(After::Again(d)) = click(Act::Tab(1)) else { panic!() };
            dialog(&app, owner, d).unwrap();
            let who = |n: usize| Fill {
                serial,
                tab: 1,
                name: format!("Friends ({n})"),
                blocks: vec![Block::Users(
                    (0..n)
                        .map(|i| Person {
                            picture: (i == 0).then_some(0),
                            name: format!("Friend {i}"),
                            doing: if i == 0 { "Playing Chess".into() } else { String::new() },
                            mobile: i == 1,
                            user: format!("friend{i}"),
                            status: [0.137, 0.647, 0.353],
                            id: i as u64 + 1,
                        })
                        .collect(),
                )],
                pictures: vec![red()],
            };
            fill(&app, owner, who(2)).unwrap();
            // One for another dialog changes nothing.
            fill(&app, owner, Fill { serial: serial + 1, ..who(5) }).unwrap();
            shot("server_friends");
            let now = now_open().unwrap();
            assert_eq!((now.tab, now.tabs[1].0.as_str(), now.pictures.len()), (1, "Friends (2)", own + 2));
            assert!(matches!(&now.tabs[1].1[0], Block::Users(l) if l[0].picture == Some(own + 1)));
            // A right click on somebody opens a menu, next to which nothing can be clicked until it's closed.
            let at = |a: Act, m: u32| {
                POPS.with(|p| {
                    let mut p = p.borrow_mut();
                    let p = p.iter_mut().find(|p| p.kind == Kind::Dialog).unwrap();
                    let l = match &p.menu {
                        Some((l, _)) if m != WM_RBUTTONUP => l,
                        _ => &p.body,
                    };
                    let i = l.items.iter().find(|i| i.act == Some(a)).unwrap();
                    let (x, y) = ((l.x + i.x + i.w / 2.) * p.d.scale, (l.y + i.y + i.h / 2.) * p.d.scale);
                    let r = p.event(m, WPARAM(0), LPARAM((y as isize) << 16 | x as isize));
                    (r, p.menu.as_ref().map(|(l, _)| l.items.iter().filter_map(|i| i.act).collect::<Vec<_>>()))
                })
            };
            app.st().with.insert("71".into(), "1".into());
            assert!(at(Act::Profile(1), WM_RBUTTONUP)
                .1
                .is_some_and(|l| l[..2] == [Act::Tool(Do::Profile), Act::Tool(Do::Message)] && l.last() == Some(&Act::Tool(Do::CopyId))));
            at(Act::Tool(Do::Message), WM_MOUSEMOVE);
            shot("server_menu");
            let next = |m: u32, x: i32, y: i32, k: u16| {
                POPS.with(|p| {
                    let mut p = p.borrow_mut();
                    let p = p.iter_mut().find(|p| p.kind == Kind::Dialog).unwrap();
                    let r = p.event(m, WPARAM(k as usize), LPARAM((y as isize) << 16 | x as isize));
                    (matches!(r, Some(After::Handled)), p.menu.is_some())
                })
            };
            assert_eq!([next(WM_LBUTTONDOWN, 2, 2, 0), next(WM_LBUTTONUP, 2, 2, 0)], [(true, false); 2]);
            at(Act::Profile(1), WM_RBUTTONUP);
            assert_eq!([next(WM_KEYDOWN, 0, 0, VK_RETURN.0), next(WM_KEYDOWN, 0, 0, VK_ESCAPE.0)], [(true, true), (true, false)]);
            at(Act::Profile(1), WM_RBUTTONUP);
            assert!(matches!(at(Act::Tool(Do::CopyId), WM_LBUTTONDOWN), (Some(After::Handled), Some(_))));
            assert!(matches!(at(Act::Tool(Do::CopyId), WM_LBUTTONUP), (Some(After::Run(Do::CopyId, Target::Member(g, u))), None) if g == "9" && u == "1"));
            // Somebody is found while a picture is on top, which leads back.
            dialog(&app, owner, Dialog { back: Some(Box::new(now)), ..Dialog::picture(red(), "u".into()) }).unwrap();
            fill(&app, owner, who(3)).unwrap();
            let h = POPS.with(|p| p.borrow().iter().find(|p| p.kind == Kind::Dialog && p.plain).unwrap().hwnd);
            proc(h, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
            assert_eq!(now_open().unwrap().tabs[1].0, "Friends (3)");
            close_all();
            assert!(now_open().is_none());
            let _ = DestroyWindow(owner);
        }
    }
    /// MessageLogger's old versions, off-screen, with every kind of formatting; a spoiler opens when it's clicked.
    #[test]
    fn edit_history() {
        let Some(out) = std::env::var_os("CUTECORD_TEST_SHOTS") else { return };
        unsafe { std::env::set_var("CUTECORD_SANDBOX", "1") };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _in = rt.enter();
        let app = crate::app::App::new(crate::settings::Settings::busy()).unwrap();
        if let Some(p) = std::env::var_os("CUTECORD_TEST_EXE").and_then(|e| crate::scan::Pe::open(std::path::Path::new(&e)).ok()) {
            *app.fonts.write().unwrap() = p.fonts("gg sans").iter().map(|(a, n)| p.bytes(*a, *n).unwrap().to_vec()).collect()
        }
        let mut st = crate::state::State::default();
        st.note_guild(&serde_json::json!({ "id": "9", "properties": { "name": "S" }, "roles": [{ "id": "7", "name": "mods", "color": 0xe91e63, "permissions": "0" }], "channels": [] }));
        st.note_user(&serde_json::json!({ "id": "3", "username": "ann", "global_name": "Ann" }));
        let text = "# Heading\nHello **bold** *italic* __under__ ~~gone~~ `code` 😀 <:a:22> and a [link **here**](https://a.b) <@3> <@&7> <t:1700000000:F> ||a secret 😀|| https://discord.com/a/rather/long/address/that/goes/on/and/on/until/the/line/is/full/and/then/some/more\n## Smaller\n> a quote\n> - with a point\n>   - and one below\n1. first\n2. second, which is so long that it needs another line to fit in here, and so it wraps around below itself, not below the number\n-# small text\n```rs\nfn main() {}\n```\nafter";
        let parts = crate::markdown::parse(
            text,
            &crate::markdown::Names { st: &st, msg: &serde_json::json!({ "guild_id": "9" }), emojis: &std::collections::HashMap::from([("22".into(), 0)]) },
        );
        let mut bmp = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        bmp.resize(54, 0);
        bmp.extend([0, 0, 255, 0]);
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            let owner =
                CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("test"), WS_POPUP, -9000, 100, 900, 900, None, None, None, None).unwrap();
            let shot = |name: &str| {
                POPS.with(|p| {
                    let p = p.borrow();
                    let p = p.iter().find(|p| p.kind == Kind::Dialog).unwrap();
                    let mut bi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: p.w, biHeight: -p.h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                        ..Default::default()
                    };
                    let mut px = vec![0u8; (p.w * p.h * 4) as usize];
                    GetDIBits(p.dc, p.bmp, 0, p.h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
                    std::fs::write(std::path::Path::new(&out).join(format!("{name}_{}x{}.bgra", p.w, p.h)), px).unwrap();
                })
            };
            dialog(
                &app,
                owner,
                Dialog {
                    title: "Message Edit History".into(),
                    width: 800.,
                    tabs: vec![("Today".into(), vec![Block::Said(parts)])],
                    pictures: vec![Picture::decode(&bmp, 64).unwrap()],
                    ..Default::default()
                },
            )
            .unwrap();
            shot("history");
            let d = POPS.with(|p| {
                let mut p = p.borrow_mut();
                let p = p.iter_mut().find(|p| p.kind == Kind::Dialog).unwrap();
                // The links go where they say.
                assert!(matches!(&p.press[..], [Press::Open(a), Press::Open(b), Press::Open(c)] if a == "https://a.b" && b == a && c.starts_with("https://discord.com/a/")));
                let i = p.body.items.iter().find(|i| i.act == Some(Act::Reveal(0))).unwrap();
                let (x, y) = ((p.body.x + i.x + i.w / 2.) * p.d.scale, (p.body.y + i.y + i.h / 2.) * p.d.scale);
                match p.event(WM_LBUTTONUP, WPARAM(0), LPARAM((y as isize) << 16 | x as isize)) { Some(After::Again(d)) => d, _ => panic!() }
            });
            assert_eq!(d.seen, [0]);
            dialog(&app, owner, d).unwrap();
            shot("history_seen");
            close_all();
            let _ = DestroyWindow(owner);
        }
    }
    /// Types into the message editor and draws it off-screen, without Discord: `CUTECORD_TEST_SHOTS=folder cargo test editor`.
    #[test]
    fn message_editor() {
        let Some(out) = std::env::var_os("CUTECORD_TEST_SHOTS") else { return };
        // Never takes the keyboard.
        unsafe { std::env::set_var("CUTECORD_SANDBOX", "1") };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _in = rt.enter();
        let app = crate::app::App::new(crate::settings::Settings::busy()).unwrap();
        if let Some(p) = std::env::var_os("CUTECORD_TEST_EXE").and_then(|e| crate::scan::Pe::open(std::path::Path::new(&e)).ok()) {
            *app.fonts.write().unwrap() = p.fonts("gg sans").iter().map(|(a, n)| p.bytes(*a, *n).unwrap().to_vec()).collect()
        }
        app.st().cache_message(&serde_json::json!({ "id": "5", "channel_id": "9", "content": "first line\nthe second one", "author": { "id": "2" } }));
        let t = Target::Message { channel: "9".into(), id: "5".into() };
        assert_eq!(tools::entries(&app, &t), [Do::Raw, Do::Edit]);
        app.st().faked.insert("5".into(), "first line\nthe second one".into());
        let Show::Dialog(d) = rt.block_on(tools::run(&app, Do::Edit, &t)) else { panic!() };
        unsafe {
            let owner =
                CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("test"), WS_POPUP, -9000, 100, 900, 600, None, None, None, None).unwrap();
            dialog(&app, owner, d).unwrap();
            let mut p = POPS.with(|p| p.borrow_mut().pop()).unwrap();
            let shot = |p: &mut Pop, name: &str| {
                p.draw().unwrap();
                let mut bi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: p.w, biHeight: -p.h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                    ..Default::default()
                };
                let mut px = vec![0u8; (p.w * p.h * 4) as usize];
                GetDIBits(p.dc, p.bmp, 0, p.h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
                assert!(px.chunks(4).any(|c| c[3] > 200));
                std::fs::write(std::path::Path::new(&out).join(format!("{name}_{}x{}.bgra", p.w, p.h)), px).unwrap();
            };
            let at = |p: &Pop| p.edit.as_ref().unwrap().at;
            let text = |p: &Pop| p.edit.as_ref().unwrap().text();
            assert_eq!(at(&p), 25);
            for (k, ctrl, want) in [
                (VK_HOME, false, 11),
                (VK_UP, false, 0),
                (VK_END, false, 10),
                (VK_DOWN, false, 0),
                (VK_END, true, 25),
                (VK_UP, false, 0),
                (VK_HOME, true, 0),
                (VK_UP, false, 0),
                (VK_DOWN, false, 11),
            ] {
                p.key(k, ctrl, false);
                if want > 0 || k == VK_HOME {
                    assert_eq!(at(&p), want, "{k:?}")
                }
            }
            p.key(VK_END, false, true);
            shot(&mut p, "editor");
            for (name, at) in
                [("tip", RECT { left: -8800, top: 200, right: -8700, bottom: 220 }), ("tip_above", RECT { left: -8600, top: 400, right: -8500, bottom: 420 })]
            {
                tip(
                    &app,
                    owner,
                    at,
                    if name == "tip" { "1,234 total server members".into() } else { crate::server::full_date(1_485_900_000) }.as_str(),
                    name != "tip",
                )
                .unwrap();
                let mut p = POPS.with(|p| p.borrow_mut().pop()).unwrap();
                shot(&mut p, name);
                if name == "tip_above" {
                    let mut r = RECT::default();
                    GetWindowRect(p.hwnd, &mut r).unwrap();
                    assert!(r.bottom < 400 && r.bottom > 390)
                }
                let _ = DestroyWindow(p.hwnd);
            }
            for c in wide("third") {
                p.event(WM_CHAR, WPARAM(c as usize), LPARAM(0));
            }
            assert_eq!(text(&p), "first line\nthird");
            for n in 0..12 {
                p.key(VK_RETURN, false, true);
                for c in wide(&format!("line {n}")) {
                    p.event(WM_CHAR, WPARAM(c as usize), LPARAM(0));
                }
            }
            assert!(p.edit.as_ref().unwrap().shift > 50.);
            // A click on the last visible line.
            let (left, top, view, ..) = p.field().unwrap();
            p.point(left + 1., top + view - 5., false);
            assert!(
                text(&p)[..at(&p)].ends_with("line 10\n") || text(&p)[..at(&p)].ends_with("line 11\n") || text(&p)[at(&p)..].starts_with("line 1"),
                "{:?}",
                &text(&p)[at(&p)..]
            );
            shot(&mut p, "editor_long");
            let Some(After::Write(Target::Message { id, .. }, Some(new))) = p.key(VK_RETURN, false, false) else { panic!() };
            assert!(id == "5" && new.starts_with("first line\nthird\nline 0\n") && new.ends_with("line 11"));
            app.fake_message("9", "5", Some(new.clone()));
            assert_eq!(app.st().faked["5"], new);
            // The original again is no edit at all.
            app.fake_message("9", "5", Some("first line\nthe second one".into()));
            assert!(app.st().faked.is_empty());
            let _ = DestroyWindow(p.hwnd);
            drop(p);
            let _ = DestroyWindow(owner);
        }
    }
    /// Draws a hidden channel's page off-screen: `CUTECORD_TEST_SHOTS=folder cargo test lock_screen`.
    #[test]
    fn lock_screen() {
        let Some(out) = std::env::var_os("CUTECORD_TEST_SHOTS") else { return };
        unsafe { std::env::set_var("CUTECORD_SANDBOX", "1") };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _in = rt.enter();
        let app = crate::app::App::new(crate::settings::Settings::busy()).unwrap();
        if let Some(p) = std::env::var_os("CUTECORD_TEST_EXE").and_then(|e| crate::scan::Pe::open(std::path::Path::new(&e)).ok()) {
            *app.fonts.write().unwrap() = p.fonts("gg sans").iter().map(|(a, n)| p.bytes(*a, *n).unwrap().to_vec()).collect()
        }
        let details = |d: &[(&'static str, &str)]| d.iter().map(|(a, b)| (*a, b.to_string())).collect::<Vec<_>>();
        let text = crate::plugins::channels::Page {
            title: "secret-plans".into(),
            topic: Some("What we **do** next, and when: https://example.com ||soon||".into()),
            about: "You don't have access to this text channel.".into(),
            tags: vec!["Age-restricted", "Spoiler"],
            connected: None,
            created: 1_485_900_000,
            details: details(&[
                ("Category", "Text"),
                ("Created", "January 31, 2017"),
                ("Slowmode", "1 hour and 30 minutes"),
                ("Hides inactive threads after", "3 days"),
            ]),
        };
        let voice = crate::plugins::channels::Page {
            title: "Staff".into(),
            topic: None,
            about: "You don't have access to this voice channel.".into(),
            tags: vec![],
            connected: Some(vec![]),
            created: 1_485_900_000,
            details: details(&[("Category", "None"), ("Created", "January 31, 2017"), ("Bitrate", "64 kbps")]),
        };
        let owner = unsafe {
            CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("test"), WS_POPUP, -9000, 100, 1280, 800, None, None, None, None).unwrap()
        };
        let people = vec!["Alice".to_string(), "Bob".into(), "Eve".into()];
        // One of them has a picture: a red one.
        let mut red = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        red.resize(54, 0);
        red.extend([0, 0, 255, 0]);
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        app.faces.lock().unwrap().insert("Bob".into(), Some(Picture::decode(&red, 64).unwrap()));
        for (name, w, h, page, people, holes) in [
            ("lock", 830, 710, &text, vec![], vec![]),
            ("lock_voice", 830, 710, &voice, people, vec![RECT { left: -8990, top: 110, right: -8800, bottom: 300 }]),
            ("lock_small", 360, 300, &voice, vec![], vec![]),
        ] {
            let clear = !holes.is_empty();
            lock(
                &app,
                owner,
                Lock {
                    at: RECT { left: -9000, top: 100, right: -9000 + w, bottom: 100 + h },
                    page: page.clone(),
                    faces: 0,
                    people: people.into_iter().map(|n: String| (n.clone(), n, 5)).collect(),
                    holes,
                    bg: 0x1e1a1a,
                    topic: page.topic.as_ref().map(|t| {
                        crate::markdown::topic(
                            t,
                            &crate::markdown::Names { st: &Default::default(), msg: &serde_json::Value::Null, emojis: &Default::default() },
                        )
                    }),
                    emojis: vec![],
                    seen: vec![],
                    dim: if clear { 0.5 } else { 0. },
                },
            )
            .unwrap();
            POPS.with(|l| {
                let mut l = l.borrow_mut();
                let p = l.iter_mut().find(|p| p.kind == Kind::Lock).unwrap();
                let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
                let mut px = vec![0u8; (w * h * 4) as usize];
                unsafe { GetDIBits(p.dc, p.bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS); }
                let alpha = |x: i32, y: i32| px[((y * w + x) * 4 + 3) as usize];
                assert!(px.chunks(4).any(|c| c[0] > if clear { 100 } else { 200 }) && alpha(w / 2, 2) == 255, "{name} is blank");
                assert_eq!(px.chunks(4).any(|c| c[2] > 125 && c[0] < 5 && c[1] < 5), clear, "{name}: the picture");
                assert_eq!((alpha(100, 100) == 0, alpha(205, 100)), (clear, 255));
                assert_eq!(px[((5 * w + w / 2) * 4) as usize], if clear { 0xf } else { 0x1e }, "{name}: how dark it is");
                std::fs::write(std::path::Path::new(&out).join(format!("{name}_{w}x{h}.bgra")), px).unwrap();
                // The date and the topic's spoiler are where they can be pointed at.
                let of = |a: Act| p.body.items.iter().find(|i| i.act == Some(a)).map(|i| (i.x + i.w / 2., i.y + i.h / 2.));
                let (x, y) = of(Act::When).unwrap();
                if h > 300 { assert!(p.hit(x, y) == Some(Act::When)) }
                assert!(of(Act::Reveal(0)).is_some() == (name == "lock") && p.press.len() == (name == "lock") as usize);
                if let Some((x, y)) = of(Act::Reveal(0)) { assert!(matches!(p.event(WM_LBUTTONUP, WPARAM(0), LPARAM(((y * p.d.scale) as isize) << 16 | (x * p.d.scale) as isize)), Some(After::Page(l)) if l.seen == [0])) }
                // Somebody's row, for the small profile next to it, and the click after that, which only closes it.
                if name == "lock_voice" {
                    let (row, b) = (p.body.items.iter().find(|i| i.act == Some(Act::Profile(5))).unwrap(), p.beside(Act::Profile(5)).unwrap());
                    assert_eq!(b, [row.x, row.y, row.w, 40.]);
                    let at = |x: f32, y: f32| LPARAM(((y * p.d.scale) as isize) << 16 | (x * p.d.scale) as isize);
                    let on = at(b[0] + 5., b[1] + 5.);
                    p.event(WM_LBUTTONDOWN, WPARAM(0), on);
                    assert!(matches!(p.event(WM_LBUTTONUP, WPARAM(0), on), Some(After::Handled)) && p.popout);
                    p.event(WM_LBUTTONDOWN, WPARAM(0), on);
                    assert!(!p.popout && p.pressed);
                    p.event(WM_LBUTTONUP, WPARAM(0), on);
                    assert!(!p.popout && !p.pressed);
                }
                // Only the small one has something to scroll to.
                p.event(WM_MOUSEWHEEL, WPARAM((-120i32 << 16) as u32 as usize), LPARAM(0));
                assert_eq!(p.body.scroll > 0., h == 300);
            });
        }
        close_all();
        unsafe {
            let _ = DestroyWindow(owner);
        }
    }
}
