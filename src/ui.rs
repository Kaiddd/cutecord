//! What cutecord does with Discord's window: the settings page, context menus and MessageClickActions.
//!
//! Clicks come from Windows' accessibility events for Discord's window (no input hook, nothing global),
//! and Discord's own accessibility tree says what was clicked. Its ids don't depend on the language.
use crate::{
    app::App,
    cave, chatbar, clicks, copyfile, launch, page,
    pop::{self, Show},
    rawbar::{self, Main},
    tools::{self, Node, Role, Target},
    voice, wholefile,
};
use std::{
    cell::RefCell,
    sync::{
        atomic::Ordering,
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        System::{Com::*, Threading::GetCurrentThreadId, Variant::VARIANT},
        UI::{Accessibility::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const HIDE: u32 = WM_APP + 1;
/// One message per page: `SHOW + n`.
const SHOW: u32 = WM_APP + 2;
const SHOW_LAST: u32 = SHOW + crate::sidebar::ENTRIES.len() as u32 - 1;

/// `down`: a button was pressed, not let go.
struct Click {
    at: POINT,
    when: Instant,
    backspace: bool,
    modifier: bool,
    right: bool,
    down: bool,
    /// Discord opens the menu of this message.
    menu: Option<u64>,
}

thread_local! { static CLICKS: RefCell<Option<(Sender<Click>, isize)>> = const { RefCell::new(None) }; }

extern "system" fn on_event(_: HWINEVENTHOOK, e: u32, h: HWND, obj: i32, _: i32, _: u32, _: u32) {
    if e == EVENT_SYSTEM_CAPTUREEND || e == EVENT_SYSTEM_CAPTURESTART {
        let at = crate::win::cursor();
        CLICKS.with(|c| {
            if let Some((tx, _)) = &*c.borrow() {
                let _ = tx.send(Click {
                    at: POINT { x: at.0, y: at.1 },
                    when: Instant::now(),
                    backspace: at.2,
                    modifier: unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) < 0 || GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 },
                    right: unsafe { GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0 },
                    down: e == EVENT_SYSTEM_CAPTURESTART,
                    menu: None,
                });
            }
        });
    } else if obj == OBJID_WINDOW.0 && CLICKS.with(|c| c.borrow().as_ref().is_some_and(|c| c.1 == h.0 as isize)) {
        page::with(|p| p.follow());
        pop::follow();
    }
}

fn main_window(pid: u32) -> Option<HWND> {
    extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let out = unsafe { &mut *(l.0 as *mut (u32, i32, HWND)) };
        let (mut pid, mut r) = (0, RECT::default());
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == out.0 && IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).is_err() && GetWindowRect(h, &mut r).is_ok() {
                let area = (r.right - r.left) * (r.bottom - r.top);
                if area > out.1 {
                    (out.1, out.2) = (area, h)
                }
            }
        }
        true.into()
    }
    let mut out = (pid, 200_000, HWND::default());
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    (!out.2.is_invalid()).then_some(out.2)
}

/// Runs until this Discord process ends. Failing here costs the page and click actions, nothing else.
pub fn start(app: Arc<App>, pid: u32) {
    std::thread::spawn(move || {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        while app.pid.load(Ordering::Relaxed) == pid {
            if let Some(h) = main_window(pid) {
                if let Err(e) = session(&app, pid, h) {
                    eprintln!("settings page: {e}");
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// A message for one of cutecord's windows. Pressed keys only become typed text with the first of these.
fn pass(m: &MSG) {
    unsafe {
        let _ = TranslateMessage(m);
        DispatchMessageW(m);
    }
}

/// One Discord window, from appearing to closing.
fn session(app: &Arc<App>, pid: u32, hwnd: HWND) -> Result<()> {
    page::create(app.clone(), hwnd)?;
    app.ui.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    crate::update::startup(app);
    if let at @ 1.. = app.voice.load(Ordering::Relaxed) {
        launch::poke(pid, at, &unsafe { GetCurrentThreadId() }.to_le_bytes())
    }
    if let Some(t) = &*app.icons.lock().unwrap() {
        t.listener(unsafe { GetCurrentThreadId() })
    }
    if let at @ 1.. = app.clicks.load(Ordering::Relaxed) {
        launch::poke(pid, at, &unsafe { GetCurrentThreadId() }.to_le_bytes())
    }
    if let at @ 1.. = app.whole.load(Ordering::Relaxed) {
        launch::poke(pid, at, &unsafe { GetCurrentThreadId() }.to_le_bytes())
    }
    if let at @ 1.. = app.chat_bar.load(Ordering::Relaxed) {
        launch::poke(pid, at, &unsafe { GetCurrentThreadId() }.to_le_bytes())
    }
    let (tx, rx) = channel();
    CLICKS.with(|c| *c.borrow_mut() = Some((tx, hwnd.0 as isize)));
    let (h, ui, a) = (hwnd.0 as isize, unsafe { GetCurrentThreadId() }, app.clone());
    // Accessibility calls wait for Discord, so they never happen on the thread that owns the page.
    let worker = std::thread::spawn(move || {
        if let Err(e) = watch(&a, HWND(h as _), ui, rx) {
            eprintln!("accessibility: {e}")
        }
    });
    unsafe {
        let hooks = [(EVENT_SYSTEM_CAPTURESTART, EVENT_SYSTEM_CAPTUREEND), (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE)]
            .map(|(a, b)| SetWinEventHook(a, b, None, Some(on_event), pid, 0, WINEVENT_OUTOFCONTEXT));
        SetTimer(None, 0, 500, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            match m.message {
                SHOW..=SHOW_LAST if m.hwnd.is_invalid() => {
                    let (w, l) = (m.wParam.0 as u64, m.lParam.0 as u64);
                    let r = RECT { left: w as u32 as i32, top: (w >> 32) as i32, right: l as u32 as i32, bottom: (l >> 32) as i32 };
                    if let Some(Err(e)) = page::with(|p| p.show((m.message - SHOW) as usize, r)) {
                        eprintln!("settings page: {e}")
                    }
                }
                pop::SHOW if m.hwnd.is_invalid() => pop::receive(app, hwnd, m.lParam),
                voice::CLICK if m.hwnd.is_invalid() => tools::save_shown(app, [m.wParam.0 as u64, m.lParam.0 as u64]),
                cave::CLICK if m.hwnd.is_invalid() && m.lParam.0 != 0 => tools::view(app, m.wParam.0 as u64, m.lParam.0 as u64),
                cave::CLICK if m.hwnd.is_invalid() => {
                    if let Some(t) = app.clicked_voice(m.wParam.0 as u64, Duration::from_millis(GetDoubleClickTime() as u64)) {
                        pop::send(app, Show::Sorry(t.into()))
                    }
                }
                clicks::COPY if m.hwnd.is_invalid() => copyfile::pressed(app, [m.wParam.0 as u64, m.lParam.0 as u64]),
                wholefile::CLICK if m.hwnd.is_invalid() => wholefile::pressed(app, m.wParam.0),
                clicks::CLEAR if m.hwnd.is_invalid() => rawbar::clear(app, m.wParam.0 as u64),
                clicks::TRANSLATE if m.hwnd.is_invalid() && matches!(m.lParam.0, 0 | 1) => rawbar::translate(app, m.wParam.0 as u64, m.lParam.0 == 1),
                chatbar::CLICK if m.hwnd.is_invalid() && m.wParam.0 == chatbar::SILENT_CLICK => app.toggle_silent_message(),
                // The right button does what Shift does.
                chatbar::CLICK if m.hwnd.is_invalid() && m.wParam.0 <= 1 => {
                    crate::translate::pressed(app, m.wParam.0 == 1 || GetAsyncKeyState(VK_SHIFT.0 as i32) < 0)
                }
                clicks::MENU if m.hwnd.is_invalid() => CLICKS.with(|c| {
                    if let Some((tx, _)) = &*c.borrow() {
                        let (x, y, _) = crate::win::cursor();
                        let (at, menu) = (POINT { x, y }, Some(m.wParam.0 as u64));
                        let _ = tx.send(Click { at, when: Instant::now(), backspace: false, modifier: false, right: true, down: true, menu });
                    }
                }),
                clicks::RAW if m.hwnd.is_invalid() => rawbar::pressed(app, m.wParam.0 as u64, m.lParam.0 == 1),
                HIDE if m.hwnd.is_invalid() => {
                    page::with(|p| p.hide());
                }
                WM_TIMER if m.hwnd.is_invalid() => {
                    if !IsWindow(Some(hwnd)).as_bool() || app.pid.load(Ordering::Relaxed) != pid {
                        break;
                    }
                }
                _ => pass(&m),
            }
        }
        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
    }
    CLICKS.with(|c| *c.borrow_mut() = None);
    page::destroy();
    pop::close_all();
    let _ = worker.join();
    Ok(())
}

struct Tree {
    hwnd: HWND,
    uia: IUIAutomation,
    root: IUIAutomationElement,
}
impl Tree {
    fn of(&self, t: UIA_CONTROLTYPE_ID) -> Option<IUIAutomationCondition> {
        unsafe { self.uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(t.0)).ok() }
    }
    fn by_id(&self, id: &str) -> Option<IUIAutomationElement> {
        unsafe {
            self.root.FindFirst(TreeScope_Descendants, &self.uia.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(BSTR::from(id))).ok()?).ok()
        }
    }
    fn by_name(&self, name: &str) -> Option<IUIAutomationElement> {
        unsafe {
            self.root.FindFirst(TreeScope_Descendants, &self.uia.CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(BSTR::from(name))).ok()?).ok()
        }
    }
    /// Everything on screen. With a menu open, Discord only lists the menu.
    #[allow(non_upper_case_globals)]
    fn nodes(&self) -> Option<Vec<Node>> {
        unsafe {
            let c = self.uia.CreateCacheRequest().ok()?;
            for p in [UIA_ControlTypePropertyId, UIA_AutomationIdPropertyId, UIA_NamePropertyId, UIA_BoundingRectanglePropertyId] {
                c.AddProperty(p).ok()?
            }
            let all = self.root.FindAllBuildCache(TreeScope_Descendants, &self.uia.CreateTrueCondition().ok()?, &c).ok()?;
            Some(
                (0..all.Length().ok()?)
                    .filter_map(|i| {
                        let e = all.GetElement(i).ok()?;
                        let (r, t) = (e.CachedBoundingRectangle().ok()?, e.CachedControlType().ok()?);
                        let kind = match t {
                            UIA_ListItemControlTypeId | UIA_TreeItemControlTypeId | UIA_ButtonControlTypeId | UIA_HyperlinkControlTypeId => Role::Row,
                            UIA_TextControlTypeId => Role::Text,
                            UIA_MenuControlTypeId => Role::Menu,
                            _ => Role::Other,
                        };
                        Some(Node {
                            kind,
                            id: e.CachedAutomationId().ok()?.to_string(),
                            name: e.CachedName().ok()?.to_string(),
                            r: [r.left, r.top, r.right, r.bottom],
                        })
                    })
                    .collect(),
            )
        }
    }
    fn menu(&self) -> Option<RECT> {
        unsafe { self.root.FindFirst(TreeScope_Descendants, &self.of(UIA_MenuControlTypeId)?).ok()?.CurrentBoundingRectangle().ok() }
    }
    /// Once a menu is open only the ids matter. Don't fetch every label and rectangle again.
    fn menu_ids(&self) -> Option<Vec<String>> {
        unsafe {
            let c = self.uia.CreateCacheRequest().ok()?;
            c.AddProperty(UIA_AutomationIdPropertyId).ok()?;
            let all = self.root.FindAllBuildCache(TreeScope_Descendants, &self.uia.CreateTrueCondition().ok()?, &c).ok()?;
            Some((0..all.Length().ok()?).filter_map(|i| Some(all.GetElement(i).ok()?.CachedAutomationId().ok()?.to_string())).collect())
        }
    }
    /// The text field of the chat on screen or one of its messages, the largest thing around that which starts right under the channel's
    /// header, and the channel, if a message says which.
    fn chat(&self) -> Option<(Option<String>, IUIAutomationElement, IUIAutomationElement)> {
        unsafe {
            let c = self.uia.CreateCacheRequest().ok()?;
            c.AddProperty(UIA_AutomationIdPropertyId).ok()?;
            let all = self.root.FindAllBuildCache(TreeScope_Descendants, &self.uia.CreateTrueCondition().ok()?, &c).ok()?;
            let (mut ch, mut at) = (None, None);
            for e in (0..all.Length().ok()?).filter_map(|i| all.GetElement(i).ok()) {
                let id = e.CachedAutomationId().ok()?.to_string();
                let of = id
                    .strip_prefix("chat-messages-")
                    .and_then(|x| x.split_once('-'))
                    .filter(|(c, m)| c.parse::<u64>().is_ok() && m.parse::<u64>().is_ok())
                    .map(|x| x.0.to_string());
                // Lists of posts have no messages, and announcements no text field.
                if at.is_none() && (of.is_some() || id == "chat-composer") {
                    at = Some(e)
                }
                if of.is_some() {
                    ch = of;
                    break;
                }
            }
            let at = at?;
            let walk = self.uia.ControlViewWalker().ok()?;
            let (area, k) = (pop::area(self.hwnd), GetDpiForWindow(self.hwnd) as i32);
            let (mut e, mut best) = (at.clone(), None);
            for _ in 0..24 {
                let Ok(up) = walk.GetParentElement(&e) else { break };
                if under_header(up.CurrentBoundingRectangle().ok()?, area, k) {
                    best = Some(up.clone())
                }
                e = up;
            }
            Some((ch, at, best?))
        }
    }
    /// Where Discord shows something on top. None if it covers everything.
    fn on_top(&self) -> Option<Vec<RECT>> {
        unsafe {
            let any = [UIA_WindowControlTypeId, UIA_MenuControlTypeId, UIA_ToolTipControlTypeId]
                .into_iter()
                .filter_map(|t| self.of(t))
                .reduce(|a, b| self.uia.CreateOrCondition(&a, &b).unwrap_or(a))?;
            let c = self.uia.CreateCacheRequest().ok()?;
            c.AddProperty(UIA_BoundingRectanglePropertyId).ok()?;
            let all = self.root.FindAllBuildCache(TreeScope_Descendants, &any, &c).ok()?;
            let r: Vec<RECT> = (0..all.Length().ok()?)
                .filter_map(|i| all.GetElement(i).ok()?.CachedBoundingRectangle().ok())
                .chain(self.by_id("search-popout").and_then(|e| e.CurrentBoundingRectangle().ok()))
                .filter(|r| r.right > r.left && r.bottom > r.top)
                .collect();
            let a = pop::area(self.hwnd);
            (!r.iter().any(|r| (r.right - r.left) * 10 > (a.right - a.left) * 9 && (r.bottom - r.top) * 10 > (a.bottom - a.top) * 9)).then_some(r)
        }
    }
    /// Something of Discord's is open on top that hides everything else from the tree. A tooltip doesn't.
    fn hides(&self) -> bool {
        self.by_id("search-popout").is_some()
            || [UIA_WindowControlTypeId, UIA_MenuControlTypeId]
                .into_iter()
                .any(|t| self.of(t).is_some_and(|c| unsafe { self.root.FindFirst(TreeScope_Descendants, &c).is_ok() }))
    }
    /// Which of our pages is open, and where its content goes.
    fn page(&self, title: IUIAutomationElement) -> Option<(usize, RECT)> {
        unsafe {
            let name = title.CurrentName().ok()?.to_string();
            let tab = crate::sidebar::ENTRIES.iter().position(|e| e.0 == name.trim())?;
            let t = title.CurrentBoundingRectangle().ok()?;
            // The settings card, then the largest pane in it: the part next to the sidebar.
            let walk = self.uia.ControlViewWalker().ok()?;
            let mut card = title;
            while card.CurrentControlType().ok()? != UIA_WindowControlTypeId {
                card = walk.GetParentElement(&card).ok()?
            }
            let c = card.CurrentBoundingRectangle().ok()?;
            let panes = card.FindAll(TreeScope_Descendants, &self.of(UIA_PaneControlTypeId)?).ok()?;
            (0..panes.Length().ok()?)
                .filter_map(|i| panes.GetElement(i).ok()?.CurrentBoundingRectangle().ok())
                .filter(|r| r.right - r.left > 200 && r.bottom - r.top > 100 && r.left > c.left + 100 && r.right > t.right)
                .max_by_key(|r| (r.right - r.left) * (r.bottom - r.top))
                // An empty page may have no pane. The title is centred in the bar above the content.
                .or(Some(RECT {
                    left: t.left - 17 * GetDpiForWindow(self.hwnd) as i32 / 96,
                    top: t.top + t.bottom - c.top + 1,
                    right: c.right,
                    bottom: c.bottom,
                }))
                .map(|r| (tab, r))
        }
    }
    /// The message under a point, unless the click was on something of its own (a button, link, image or text field).
    fn message(&self, at: POINT) -> Option<(IUIAutomationElement, String, String)> {
        unsafe {
            let walk = self.uia.ControlViewWalker().ok()?;
            let mut e = self.uia.ElementFromPoint(at).ok()?;
            for _ in 0..12 {
                let id = e.CurrentAutomationId().ok()?.to_string();
                if let Some((c, m)) = id.strip_prefix("chat-messages-").and_then(|x| x.rsplit_once('-')) {
                    return Some((e, c.into(), m.into()));
                }
                let t = e.CurrentControlType().ok()?;
                if [
                    UIA_ButtonControlTypeId,
                    UIA_HyperlinkControlTypeId,
                    UIA_ImageControlTypeId,
                    UIA_EditControlTypeId,
                    UIA_SliderControlTypeId,
                    UIA_MenuItemControlTypeId,
                ]
                .contains(&t)
                {
                    return None;
                }
                e = walk.GetParentElement(&e).ok()?;
            }
            None
        }
    }
    /// The message whose "(edited)" is at a point.
    fn edited(&self, at: POINT) -> Option<String> {
        let mark = |id: &str| id.strip_prefix("message-edited-").or(id.strip_prefix("edited-")).filter(|i| i.parse::<u64>().is_ok()).map(str::to_string);
        unsafe {
            let walk = self.uia.ControlViewWalker().ok()?;
            let mut e = self.uia.ElementFromPoint(at).ok()?;
            for _ in 0..12 {
                let id = e.CurrentAutomationId().ok()?.to_string();
                if let Some(m) = mark(&id) {
                    return Some(m);
                }
                // Not every element is found by where it is.
                if let Some((_, m)) = id.strip_prefix("chat-messages-").and_then(|x| x.rsplit_once('-')) {
                    let on = |e: IUIAutomationElement| {
                        e.CurrentBoundingRectangle().is_ok_and(|r| at.x >= r.left && at.x < r.right && at.y >= r.top && at.y < r.bottom)
                    };
                    return ["message-edited-", "edited-"].iter().filter_map(|p| self.by_id(&format!("{p}{m}"))).any(on).then(|| m.to_string());
                }
                e = walk.GetParentElement(&e).ok()?;
            }
            None
        }
    }
    /// Presses Edit (on your own message) or Reply (on others'), which has that many buttons after it.
    fn press_main_action(&self, msg: &IUIAutomationElement, after: usize) -> Option<()> {
        unsafe {
            let (groups, buttons) = (self.of(UIA_GroupControlTypeId)?, self.of(UIA_ButtonControlTypeId)?);
            let scope = self.uia.ControlViewWalker().ok()?.GetParentElement(msg).ok()?;
            for from in [msg, &scope] {
                let g = from.FindAll(TreeScope_Descendants, &groups).ok()?;
                for i in (0..g.Length().ok()?).rev() {
                    let b = g.GetElement(i).ok()?.FindAll(TreeScope_Children, &buttons).ok()?;
                    let n = b.Length().ok()?;
                    if n < after as i32 + 1 {
                        continue;
                    }
                    let last = b.GetElement(n - 1).ok()?.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId);
                    if last.is_err() {
                        continue;
                    }
                    return b.GetElement(n - 1 - after as i32).ok()?.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).ok()?.Invoke().ok();
                }
            }
            None
        }
    }
}

/// Whether something starts under a channel's header, which ends 80 below the window's top, and is large enough for a chat.
fn under_header(r: RECT, window: RECT, dpi: i32) -> bool {
    let d = |n: i32| n * dpi / 96;
    (d(56)..=d(150)).contains(&(r.top - window.top))
        && r.left - window.left >= d(60)
        && r.right <= window.right + 2
        && r.right - r.left >= d(200)
        && r.bottom - r.top >= d(150)
}

/// Discord's open context menu, and what it was opened on.
#[derive(Default)]
struct Menus {
    before: Vec<Node>,
    at: (i32, i32),
    shown: Option<RECT>,
    /// Discord can expose a menu's bounds before its entries.
    sent: bool,
    /// The message that Discord said a menu is opened on, and when.
    on: Option<(Target, Instant)>,
    /// Where the menu before that one is.
    old: Option<RECT>,
}
impl Menus {
    /// A new click can reopen a menu at exactly the same place, without a frame in between.
    fn press(&mut self, at: POINT, right: bool) -> bool {
        if !right && self.shown.is_some_and(|r| at.x >= r.left && at.x < r.right && at.y >= r.top && at.y < r.bottom) {
            return false;
        }
        self.at = (at.x, at.y);
        self.old = self.shown.take();
        self.sent = false;
        self.on = None;
        true
    }
    /// Discord said which message a menu is opened on. That's all there is to know, also if another menu hides the messages.
    fn open(&mut self, app: &App, at: POINT, id: u64) {
        // The click may have been seen already.
        let old = self.shown.or(self.old);
        self.press(at, true);
        self.old = old;
        let id = id.to_string();
        let channel = app.st().messages.get(&id).and_then(|c| Some(c.msg["channel_id"].as_str()?.to_string()));
        if let Some(channel) = channel {
            let t = Target::Message { channel, id };
            app.menu_room(tools::entries(app, &t).len());
            self.on = Some((t, Instant::now()))
        }
    }
    /// The same click can be told more than once on its way through Discord.
    fn knows(&self, at: POINT, id: u64) -> bool {
        self.at == (at.x, at.y)
            && self
                .on
                .as_ref()
                .is_some_and(|(t, when)| when.elapsed() < Duration::from_millis(50) && matches!(t, Target::Message { id: m, .. } if m.parse() == Ok(id)))
    }
    /// What's under the resting mouse says how much room its menu needs.
    fn rest(&self, app: &App, at: (i32, i32)) {
        let n = tools::message(&self.before, at).map_or(0, |(_, (c, m))| tools::entries(app, &Target::Message { channel: c.into(), id: m.into() }).len());
        app.menu_room(n)
    }
    /// Whether a menu is about to appear, or has appeared without entries yet.
    fn soon(&self) -> bool {
        !self.sent && self.on.as_ref().is_some_and(|o| o.1.elapsed() < Duration::from_millis(500))
    }
    fn remember(&mut self, app: &App, n: Vec<Node>) -> bool {
        // A tree in transition may already have lost its rows.
        if n.is_empty() || n.iter().any(|n| n.kind == Role::Menu || n.id.starts_with("cm") && n.id.contains("-root-")) {
            return false;
        }
        if let Some((ch, _)) = n.iter().find_map(|n| n.id.strip_prefix("chat-messages-")?.split_once('-')) {
            app.note_open(ch)
        }
        self.before = n;
        true
    }
    fn update(&mut self, app: &App, now: Option<RECT>, retry: bool, read: impl FnOnce() -> Option<Vec<String>>) -> Option<Show> {
        if now == self.shown && (now.is_none() || self.sent || !retry) {
            return None;
        }
        self.shown = now;
        let more = |at| {
            let open = read()?;
            let ids = || open.iter().map(String::as_str);
            let of = tools::menu_of(ids())?;
            let target = {
                match &self.on {
                    Some((t, _)) if of == tools::Of::Message => t.clone(),
                    _ => tools::menu_target(&open, of, &self.before, self.at, &app.st())?,
                }
            };
            let mut entries = tools::entries(app, &target);
            tools::only(&mut entries, of, ids(), &app.st());
            (!entries.is_empty()).then_some(pop::Menu { at, icons: matches!(of, tools::Of::Message | tools::Of::Header), target, entries })
        };
        let menu = now.and_then(more);
        let was = std::mem::replace(&mut self.sent, menu.is_some());
        menu.map(Show::Menu).or_else(|| was.then_some(Show::NoMenu))
    }
    fn check(&mut self, app: &App, t: &Tree, retry: bool) {
        let now = t.menu();
        // Not the one that is about to go, unless the new one is in the same place.
        if now.is_some() && now == self.old && self.on.as_ref().is_some_and(|o| o.1.elapsed() < Duration::from_millis(120)) {
            return;
        }
        if let Some(show) = self.update(app, now, retry, || t.menu_ids()) {
            pop::send(app, show)
        }
    }
}

/// Translate: says for two seconds, over its button next to the message box, that a message was translated before it was sent.
#[derive(Default)]
struct Told(Option<Instant>);
impl Told {
    /// Whether to look for the button and say it now, or to stop.
    fn next(&mut self, app: &App) -> Option<bool> {
        let sent = app.auto_translated.lock().unwrap_or_else(|e| e.into_inner()).take();
        if sent.is_some() && app.s().show_auto_translate_tooltip {
            self.0 = sent;
            return Some(true);
        }
        self.0.is_some_and(|t| t.elapsed() > Duration::from_secs(2)).then(|| {
            self.0 = None;
            false
        })
    }
    fn check(&mut self, app: &App, tree: impl Fn() -> Option<Tree>) {
        let Some(show) = self.next(app) else { return };
        let at = || {
            let t = tree()?;
            let b = t.by_id(chatbar::ID).or_else(|| t.by_name(chatbar::LABEL))?;
            unsafe { b.CurrentBoundingRectangle() }.ok().filter(|r| r.right > r.left)
        };
        match show.then(at) {
            Some(Some(at)) => pop::send(app, Show::Tip { at, text: "Auto Translate Enabled".into(), above: true }),
            Some(None) => self.0 = None,
            None => pop::send(app, Show::NoTip),
        }
    }
}

/// UserVoiceShow: joins the voice channel that's being opened with Discord's own button for that, "Join Voice".
#[derive(Default)]
struct Join {
    /// When it was asked for, and whether there was such a button before, which may be another channel's.
    at: Option<Instant>,
    before: bool,
    next: Option<Instant>,
}
impl Join {
    fn check(&mut self, app: &App, hwnd: HWND, tree: impl Fn() -> Option<Tree>) {
        let Some((name, at)) = app.joining.lock().unwrap().clone() else {
            self.at = None;
            return;
        };
        if at.elapsed() > Duration::from_secs(5) {
            *app.joining.lock().unwrap() = None;
            return;
        }
        if self.next.is_some_and(|n| Instant::now() < n) {
            return;
        }
        self.next = Some(Instant::now() + Duration::from_millis(150));
        let Some(t) = tree() else { return };
        let button = t.by_id("call-join");
        if self.at != Some(at) {
            (self.at, self.before) = (Some(at), button.is_some());
            return;
        }
        let Some(b) = button else {
            self.before = false;
            return;
        };
        let (mut w, dpi) = (RECT::default(), unsafe { GetDpiForWindow(hwnd) } as i32);
        if self.before && (unsafe { GetWindowRect(hwnd, &mut w) }.is_err() || !t.nodes().is_some_and(|n| titled(&n, &name, [w.left, w.top], dpi))) {
            return;
        }
        *app.joining.lock().unwrap() = None;
        unsafe {
            if let Ok(p) = b.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                let _ = p.Invoke();
            }
        }
    }
}
/// Whether the header over what's open, right of the servers and channels, says this name.
fn titled(nodes: &[Node], name: &str, [left, top]: [i32; 2], dpi: i32) -> bool {
    !name.is_empty() && nodes.iter().any(|n| n.name.trim() == name && n.r[0] - left > 200 * dpi / 96 && n.r[1] >= top && n.r[3] - top <= 90 * dpi / 96)
}

/// CallTimer: finds the line with the voice channel's name above the user panel.
#[derive(Default)]
struct Timer {
    line: Option<(IUIAutomationElement, Option<IUIAutomationElement>, String)>,
    sent: Option<(RECT, u64)>,
    next: Option<Instant>,
}
impl Timer {
    fn check(&mut self, app: &App, tree: impl Fn() -> Option<Tree>, covered: bool) {
        // Usually it's a line of the panel itself.
        let own = app.icons.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|t| t.panel);
        let since = if covered || own || !app.s().plugins.call_timer { None } else { app.st().joined };
        if self.next.is_some_and(|n| Instant::now() < n) && (since.is_some() || self.sent.is_none()) {
            return;
        }
        self.next = Some(Instant::now() + Duration::from_millis(400));
        let at = since.and_then(|s| {
            // Once found, only its place is asked for, which costs Discord next to nothing.
            let place = |l: &(IUIAutomationElement, Option<IUIAutomationElement>, String)| unsafe {
                let r = l.0.CurrentBoundingRectangle().ok().filter(|r| r.right > r.left)?;
                let end = l.1.as_ref().and_then(|e| e.CurrentBoundingRectangle().ok()).map_or(r.right, |b| b.left);
                Some((RECT { right: end.max(r.right), ..r }, r.right))
            };
            let mut p = self.line.as_ref().and_then(place);
            if p.is_none() || self.sent.is_none() {
                self.line = tree().and_then(|t| {
                    let c = t.by_id("rtc-channel")?;
                    let n = unsafe { c.CurrentName().ok()? }.to_string();
                    Some((c, t.by_id("rtc-noise").or_else(|| t.by_id("rtc-disconnect")), n))
                });
                p = self.line.as_ref().and_then(place);
            }
            p.map(|p| (p.0, s))
        });
        if at == self.sent {
            return;
        }
        self.sent = at;
        pop::send(
            app,
            match (at, &self.line) {
                (Some((r, since)), Some(l)) => Show::Timer { at: r, name: l.2.clone(), since },
                _ => Show::NoTimer,
            },
        );
    }
}

/// ShowHiddenChannels: Vencord's lock screen, over the chat of a channel this account can't open or join, its message box and the member list.
/// Whatever isn't found where it should be leaves the message with the same text that's underneath.
#[derive(Default)]
struct Locked {
    channel: String,
    /// What's in Discord's header, if that's known.
    header: Option<u64>,
    /// When that last changed.
    since: Option<Instant>,
    found: Option<(IUIAutomationElement, IUIAutomationElement)>,
    sent: Option<pop::Lock>,
    /// The chat's colour, and that of the header above it.
    ground: [u32; 2],
    next: Option<Instant>,
    look: Option<Instant>,
}
impl Locked {
    fn check(&mut self, app: &Arc<App>, hwnd: HWND, tree: impl Fn() -> Option<Tree>, covered: bool, clicked: bool) {
        let on = !covered && app.s().plugins.show_hidden_channels && {
            let st = app.st();
            !st.listed.is_empty() || !st.closed.is_empty()
        };
        if self.next.is_some_and(|n| Instant::now() < n) && (on || self.sent.is_none()) {
            return;
        }
        self.next = Some(Instant::now() + Duration::from_millis(80));
        let want = if on { self.want(app, hwnd, tree, clicked) } else { None };
        if want == self.sent {
            return;
        }
        pop::send(
            app,
            match &want {
                Some(l) => Show::Lock(l.clone()),
                None => Show::NoLock,
            },
        );
        self.sent = want;
    }
    /// Where the page goes, and what's on top of it. With a menu open that's all that is known (`Err`).
    fn find(&mut self, tree: impl Fn() -> Option<Tree>, clicked: bool) -> Option<std::result::Result<(RECT, Vec<RECT>), Vec<RECT>>> {
        let rect = |e: &IUIAutomationElement| unsafe { e.CurrentBoundingRectangle() }.ok().filter(|r| r.right > r.left && r.bottom > r.top);
        let open = |f: &(IUIAutomationElement, IUIAutomationElement)| {
            rect(&f.0)?;
            rect(&f.1)
        };
        let mut at = self.found.as_ref().and_then(open);
        // Looking around costs more, so without a click or another channel it only happens now and then.
        let new = self.since.is_some_and(|s| s.elapsed() < Duration::from_millis(2500));
        if self.sent.is_none() && !clicked && !new && self.look.is_some_and(|l| Instant::now() < l) {
            return None;
        }
        self.look = Some(Instant::now() + Duration::from_millis(1500));
        let t = tree()?;
        let holes = t.on_top()?;
        if at.is_none() {
            match t.chat() {
                Some((c, msg, around)) => {
                    if self.header.is_none() {
                        self.channel = c?
                    }
                    self.found = Some((msg, around));
                    at = self.found.as_ref().and_then(open)
                }
                // A menu hides everything else from the tree, but not from the screen.
                None if !holes.is_empty() && t.hides() => return Some(Err(holes)),
                // The next channel's chat isn't there right away.
                None if self.sent.is_some() && self.since.is_some_and(|s| s.elapsed() < Duration::from_millis(700)) => return Some(Err(holes)),
                None => return None,
            }
        }
        Some(Ok((at?, holes)))
    }
    /// How much darker Discord's header is than it was, if that can be told: behind its own windows everything is.
    fn dim(&self, hwnd: HWND, at: &RECT, holes: &[RECT]) -> Option<f32> {
        if holes.is_empty() || self.sent.is_none() {
            return Some(0.);
        }
        let p = (at.left + 4, at.top - 6);
        if holes.iter().any(|h| h.left <= p.0 && h.right > p.0 && h.top <= p.1 && h.bottom > p.1) {
            return None;
        }
        let light = |c: u32| (0..3).map(|i| c >> (i * 8) & 255).sum::<u32>() as f32;
        let d = 1. - light(pop::pixels(hwnd, [p])?[0]) / light(self.ground[1]).max(1.);
        Some(if d > 0.1 { (d * 50.).round() / 50. } else { 0. })
    }
    fn want(&mut self, app: &Arc<App>, hwnd: HWND, tree: impl Fn() -> Option<Tree>, clicked: bool) -> Option<pop::Lock> {
        let header = app.header();
        let other = header != self.header;
        if other {
            (self.header, self.look, self.since) = (header, None, Some(Instant::now()))
        }
        if let Some(h) = header {
            self.channel = h.to_string();
            crate::plugins::channels::page(&self.channel, &app.s(), &app.st(), |_| String::new())?;
        }
        let area = pop::area(hwnd);
        let (at, holes) = match &self.sent {
            // From one of these pages to the next only what it says is different.
            Some(l) if other && header.is_some() => (l.at, l.holes.clone()),
            _ => match self.find(tree, clicked)? {
                Ok(f) => f,
                Err(holes) => return self.sent.clone().map(|l| pop::Lock { dim: self.dim(hwnd, &l.at, &holes).unwrap_or(l.dim), holes, ..l }),
            },
        };
        let (page, people, topic, emojis) = {
            let (s, st) = (app.s(), app.st());
            let page = crate::plugins::channels::page(&self.channel, &s, &st, crate::server::long_day)?;
            let people: Vec<_> = page
                .connected
                .iter()
                .flatten()
                .map(|i| {
                    let (name, picture) = crate::plugins::channels::member(i, &self.channel, &st, &app.cdn);
                    (name, picture, i.parse().unwrap_or(0))
                })
                .collect();
            // Its emojis, once their pictures are there.
            let raw = page.topic.as_deref().unwrap_or("");
            let mut emojis = vec![];
            let known = crate::markdown::emojis(raw)
                .into_iter()
                .take(20)
                .filter_map(|e| {
                    let u = format!("{}/emojis/{e}.png?size=48", app.cdn);
                    app.face(&u).then(|| {
                        emojis.push(u);
                        (e, emojis.len() - 1)
                    })
                })
                .collect();
            let msg = serde_json::json!({ "channel_id": self.channel });
            let topic = page.topic.as_ref().map(|t| crate::markdown::topic(t, &crate::markdown::Names { st: &st, msg: &msg, emojis: &known }));
            (page, people, topic, emojis)
        };
        if !under_header(at, area, unsafe { GetDpiForWindow(hwnd) } as i32) {
            return None;
        }
        if self.sent.is_none() {
            // Something on top elsewhere, like the tooltip of the server that was clicked, doesn't matter.
            if holes.iter().any(|h| h.left <= at.left + 4 && h.right > at.left + 4 && h.top <= at.top + 4 && h.bottom > at.top + 4) {
                return None;
            }
            self.ground = pop::pixels(hwnd, [(at.left + 4, at.top + 4), (at.left + 4, at.top - 6)])?;
        }
        // Enough to fill a few screens; the rest go without a picture.
        let faces = people.iter().take(100).filter(|p| app.face(&p.1)).count();
        Some(pop::Lock {
            faces,
            at: RECT { right: area.right, bottom: area.bottom, ..at },
            page,
            people,
            topic,
            emojis,
            seen: vec![],
            dim: self.dim(hwnd, &at, &holes).unwrap_or(self.sent.as_ref().map_or(0., |l| l.dim)),
            holes,
            bg: self.ground[0],
        })
    }
}

fn watch(app: &Arc<App>, hwnd: HWND, ui: u32, rx: Receiver<Click>) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        // Fetched anew each time: the client only builds its tree once somebody has asked for it.
        let tree = || uia.ElementFromHandle(hwnd).ok().map(|root| Tree { hwnd, uia: uia.clone(), root });
        let sandbox = std::env::var_os("CUTECORD_SANDBOX").is_some();
        let (mut shown, mut until) = (None::<(usize, RECT)>, Instant::now());
        let (mut last, mut down, mut context) = (None::<Click>, POINT::default(), false);
        let mut menus = Menus::default();
        // Discord's settings are open, on whichever page, and when to look at them next.
        let (mut settings, mut next) = (false, Instant::now());
        let (mut mouse, mut moved) = ((0, 0), false);
        let (mut timer, mut locked, mut join, mut told) = (Timer::default(), Locked::default(), Join::default(), Told::default());
        // What came while looking for a menu.
        let mut held: Option<Click> = None;
        loop {
            // Discord draws the menu right after it said so: nothing else matters until its entries are there.
            while held.is_none() && menus.soon() {
                if let Some(t) = tree() {
                    menus.check(app, &t, true)
                }
                match rx.recv_timeout(Duration::from_millis(if menus.soon() { 8 } else { 0 })) {
                    Ok(c) => held = Some(c),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
            let busy = shown.is_some() || menus.shown.is_some() || Instant::now() < until;
            let front = sandbox || GetForegroundWindow() == hwnd;
            let mut checked = false;
            let wait = Duration::from_millis(if busy {
                40
            } else if front {
                60
            } else {
                300
            });
            match held.take().map_or_else(|| rx.recv_timeout(wait), Ok) {
                Ok(Click { menu: Some(id), at, .. }) => {
                    until = Instant::now() + Duration::from_millis(900);
                    context = true;
                    if menus.knows(at, id) {
                        continue;
                    }
                    if menus.sent {
                        pop::send(app, Show::NoMenu)
                    }
                    menus.open(app, at, id);
                    continue;
                }
                Ok(c) if c.down => {
                    until = Instant::now() + Duration::from_millis(900);
                    (down, context) = (c.at, c.right || menus.shown.is_some());
                    let was = menus.sent;
                    if menus.press(c.at, c.right) {
                        if was {
                            pop::send(app, Show::NoMenu)
                        }
                        // Reading everything takes a while, and isn't needed if Discord says what was clicked.
                        if c.right {
                            held = rx.recv_timeout(Duration::from_millis(15)).ok();
                            if held.as_ref().is_some_and(|h| h.menu.is_some()) {
                                continue;
                            }
                        }
                        if let Some(nodes) = tree().and_then(|t| t.nodes()) {
                            // Sometimes the first tree after the press is already the menu.
                            if let Some(n) = nodes.iter().find(|n| n.kind == Role::Menu) {
                                let [left, top, right, bottom] = n.r;
                                if !was && right > left && bottom > top {
                                    let at = RECT { left, top, right, bottom };
                                    if let Some(show) = menus.update(app, Some(at), true, || Some(nodes.into_iter().map(|n| n.id).collect())) {
                                        pop::send(app, show)
                                    }
                                }
                            } else {
                                menus.remember(app, nodes);
                            }
                        }
                    }
                    continue;
                }
                Ok(c) => {
                    until = Instant::now() + Duration::from_millis(900);
                    let Some(t) = tree() else { continue };
                    // Give the context menu priority over edited marks, double clicks and settings.
                    menus.check(app, &t, true);
                    if context || c.right || menus.shown.is_some() {
                        last = None;
                        continue;
                    }
                    checked = true;
                    // As in Vencord, a click on "(edited)" shows what a message said before. With a menu open there's nothing but that in the tree.
                    if app.s().plugins.message_logger
                        && shown.is_none()
                        && menus.shown.is_none()
                        && !c.backspace
                        && (c.at.x - down.x).abs() < 5
                        && (c.at.y - down.y).abs() < 5
                    {
                        if let Some(id) = t.edited(c.at) {
                            tools::start(app, tools::Do::History, tools::Target::Message { channel: String::new(), id });
                            last = None;
                            continue;
                        }
                    }
                    if app.s().plugins.message_click_actions && shown.is_none() && menus.shown.is_none() {
                        let double = last.as_ref().is_some_and(|l| {
                            c.when - l.when < Duration::from_millis(GetDoubleClickTime() as u64) && (c.at.x - l.at.x).abs() < 5 && (c.at.y - l.at.y).abs() < 5
                        });
                        if double || c.backspace {
                            if let Some((e, ch, id)) = t.message(c.at) {
                                let s = app.s();
                                if c.backspace {
                                    if s.click_to_delete {
                                        app.delete_message(&ch, &id)
                                    }
                                } else if (c.modifier || !s.click_needs_modifier)
                                    && app.can_answer(&ch, &id)
                                    && if app.is_mine(&id) { s.click_to_edit } else { s.click_to_reply }
                                {
                                    // Usually there's Forward (or a button for threads) and the menu after it. What has no such button has nothing to press.
                                    let (main, after) = rawbar::main_button(app, &id).unwrap_or((if app.is_mine(&id) { Main::Edit } else { Main::Reply }, 2));
                                    if (main == Main::Edit) != app.is_mine(&id) || main == Main::None {
                                        last = None;
                                        continue;
                                    }
                                    // Vencord's reply doesn't look at Shift when it's what a double click needs.
                                    let plain = |m| app.reply.lock().unwrap_or_else(|e| e.into_inner()).plain(m);
                                    if s.click_needs_modifier {
                                        plain(id.parse().unwrap_or(0))
                                    }
                                    if t.press_main_action(&e, after).is_none() && s.click_needs_modifier {
                                        plain(0)
                                    }
                                }
                            }
                        }
                        last = (!double).then_some(c);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    // Discord's menu replaces everything else in the tree, so what's under the mouse is noted when it comes to rest.
                    if front && menus.shown.is_none() && shown.is_none() {
                        let p = crate::win::cursor();
                        if (p.0, p.1) != mouse {
                            (mouse, moved) = ((p.0, p.1), true)
                        } else if std::mem::take(&mut moved) && tree().and_then(|t| t.nodes()).is_some_and(|n| menus.remember(app, n)) {
                            menus.rest(app, mouse);
                            if let Some((ch, id, on)) = tools::pointed(&menus.before, mouse) {
                                app.rest_on(ch, id, on)
                            }
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            if front {
                if menus.shown.is_none() {
                    app.check_tooltip()
                }
                // Ctrl+, opens the settings too.
                if GetAsyncKeyState(VK_OEM_COMMA.0 as i32) < 0 && GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 {
                    until = Instant::now() + Duration::from_millis(900)
                }
            }
            // The arrow keys and a slow PC open a page long after the last click.
            let busy = shown.is_some() || menus.shown.is_some() || Instant::now() < until || settings && Instant::now() > next;
            let t = (busy && !IsIconic(hwnd).as_bool()).then(tree).flatten();
            if !checked {
                if let Some(t) = &t {
                    menus.check(app, t, Instant::now() < until)
                }
            }
            join.check(app, hwnd, tree);
            told.check(app, tree);
            if front || shown.is_some() {
                timer.check(app, tree, shown.is_some() || menus.shown.is_some());
                locked.check(app, hwnd, tree, shown.is_some(), Instant::now() < until)
            }
            if !busy || menus.shown.is_some() {
                continue;
            }
            next = Instant::now() + Duration::from_millis(250);
            let now = t.and_then(|t| {
                let title = t.by_id("settings-page-title");
                settings = title.is_some();
                t.page(title?)
            });
            if now != shown {
                match now {
                    Some((n, r)) => {
                        let _ = PostThreadMessageW(
                            ui,
                            SHOW + n as u32,
                            WPARAM((r.left as u32 as u64 | (r.top as u32 as u64) << 32) as usize),
                            LPARAM((r.right as u32 as u64 | (r.bottom as u32 as u64) << 32) as isize),
                        );
                    }
                    None => {
                        let _ = PostThreadMessageW(ui, HIDE, WPARAM(0), LPARAM(0));
                        until = Instant::now() + Duration::from_millis(600)
                    }
                }
                shown = now;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// With a menu open there's nothing else in the tree, so what Discord says is all there is.
    #[tokio::test]
    async fn a_second_message_gets_its_entries_while_a_menu_is_open() {
        use crate::tools::Do;
        let mut s = crate::settings::Settings::busy();
        s.plugins.edit_messages = true;
        let app = App::new(s).unwrap();
        for id in ["7", "8"] {
            app.st().cache_message(&serde_json::json!({ "id": id, "channel_id": "5", "content": "a", "author": { "id": "2" } }));
        }
        let at = |y| Some(RECT { left: 100, top: y, right: 300, bottom: y + 240 });
        // Without a name for the message, as when developer mode is off.
        let open = || Some(vec!["cm3-root-copy-text".into()]);
        let mut menus = Menus::default();
        for (id, y) in [(7, 20), (8, 90), (7, 90)] {
            menus.press(POINT { x: 100, y }, true);
            menus.open(&app, POINT { x: 100, y }, id);
            assert!(menus.soon() && !menus.sent);
            assert!(menus.knows(POINT { x: 100, y }, id) && !menus.knows(POINT { x: 101, y }, id) && !menus.knows(POINT { x: 100, y }, 1));
            assert!(menus.update(&app, None, true, || panic!()).is_none());
            let Some(Show::Menu(m)) = menus.update(&app, at(y), true, open) else { panic!("no entries on {id}") };
            assert_eq!(m.target, Target::Message { channel: "5".into(), id: id.to_string() });
            assert!(m.entries.contains(&Do::Edit) && !menus.soon());
            // As much room as they need.
            let r = app.menu_room.lock().unwrap().1;
            assert!(r >= m.entries.len() && r == tools::entries(&app, &m.target).len());
        }
        // The one that's still there for a moment is known, whether or not the click was seen first.
        assert!(menus.shown == at(90));
        menus.open(&app, POINT { x: 100, y: 200 }, 8);
        assert!(menus.old == at(90) && menus.shown.is_none());
        menus.open(&app, POINT { x: 100, y: 200 }, 8);
        assert!(menus.old == at(90));
        // Another kind of menu isn't the message's.
        assert!(menus.update(&app, at(200), true, || Some(vec!["cm3-root-mark-guild-read".into()])).is_none());
        // A message nobody knows is left to what's under the mouse.
        menus.open(&app, POINT { x: 100, y: 200 }, 9);
        assert!(menus.on.is_none() && !menus.soon());
        // Next to nothing no room is kept.
        menus.rest(&app, (5, 5));
        assert_eq!(app.menu_room.lock().unwrap().1, 0);
        menus.before = vec![Node { kind: Role::Other, id: "chat-messages-5-7".into(), name: String::new(), r: [0, 0, 600, 50] }];
        menus.rest(&app, (5, 5));
        assert!(app.menu_room.lock().unwrap().1 > 0);
    }
    #[tokio::test]
    async fn reopening_a_deleted_message_menu_does_not_need_a_new_rectangle() {
        use crate::tools::{Do, Target};
        use serde_json::json;
        let mut s = crate::settings::Settings::busy();
        s.plugins.keep_current_channel = false;
        s.plugins.view_raw = false;
        let app = App::new(s).unwrap();
        let mut menus = Menus::default();
        let node = |id: &str, y| Node { kind: Role::Other, id: id.into(), name: String::new(), r: [0, y, 600, y + 50] };
        let at = Some(RECT { left: 100, top: 20, right: 300, bottom: 240 });
        let open = || Some(vec!["cm3-root-copy-text".into(), "cm3-root-copy-link".into()]);
        {
            let mut st = app.st();
            st.red = true;
            for id in ["7", "8"] {
                st.cache_message(&json!({ "id": id, "channel_id": "5", "author": { "id": "2" } }));
                st.deleted.insert(id.into(), 1);
            }
        }
        assert!(menus.remember(&app, vec![node("chat-messages-5-7", 0), node("chat-messages-5-8", 50)]));
        // A failed tree read and a menu with no items yet both used to suppress all later attempts.
        for i in 0..16 {
            let (id, y) = if i % 4 < 2 { ("7", 20) } else { ("8", 70) };
            assert!(menus.press(POINT { x: 100, y }, true));
            assert!(menus.update(&app, at, true, || None).is_none());
            assert!(menus.update(&app, at, true, || Some(vec![])).is_none());
            assert!(!menus.remember(&app, vec![node("cm3-root-copy-text", 0)]));
            let Some(Show::Menu(m)) = menus.update(&app, at, true, open) else { panic!("missing entries on click {i}") };
            assert_eq!(m.target, Target::Message { channel: "5".into(), id: id.into() });
            assert_eq!(m.entries, [Do::Edit, Do::Highlight, Do::Forget]);
            assert!(!menus.press(POINT { x: 110, y: 50 }, false));
            assert!(menus.update(&app, at, true, || panic!("already shown")).is_none());
        }
        assert!(matches!(menus.update(&app, None, false, || panic!()), Some(Show::NoMenu)));
        assert!(menus.update(&app, None, false, || panic!()).is_none());
    }
    #[test]
    fn pressed_keys_become_text() {
        unsafe {
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap();
            PostMessageW(Some(h), WM_KEYDOWN, WPARAM(b'7' as usize), LPARAM(0x0008_0001)).unwrap();
            let mut m = MSG::default();
            let mut got = vec![];
            while PeekMessageW(&mut m, Some(h), 0, 0, PM_REMOVE).as_bool() {
                got.push(m.message);
                pass(&m)
            }
            assert!(got.starts_with(&[WM_KEYDOWN, WM_CHAR]), "{got:?}");
            DestroyWindow(h).unwrap();
        }
    }
    #[test]
    fn a_header_says_which_channel_is_open() {
        let n = |name: &str, r| Node { kind: Role::Text, id: String::new(), name: name.into(), r };
        // The header's name; then the row in the channel list, and somebody's message.
        assert!(titled(&[n("General ", [430, 60, 500, 90])], "General", [100, 50], 96));
        for r in [[180, 60, 260, 90], [430, 300, 500, 330]] {
            assert!(!titled(&[n("General", r)], "General", [100, 50], 96))
        }
        assert!(!titled(&[n("Other", [430, 60, 500, 90])], "General", [100, 50], 96) && !titled(&[n("", [430, 60, 500, 90])], "", [100, 50], 96));
    }
    #[test]
    fn a_chat_starts_under_its_header() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let w = r(100, 50, 1380, 850);
        // The messages, with or without the member list. Then the header too, the whole window, one message, and a short list at the bottom.
        for c in [r(412, 130, 1380, 780), r(412, 130, 1140, 780), r(172, 130, 1380, 850)] {
            assert!(under_header(c, w, 96))
        }
        for c in [r(412, 82, 1380, 850), w, r(412, 700, 1140, 780), r(412, 400, 1140, 780), r(1200, 130, 1380, 850)] {
            assert!(!under_header(c, w, 96))
        }
        assert!(under_header(r(724, 210, 2660, 1510), r(100, 50, 2660, 1650), 192) && !under_header(r(724, 114, 2660, 1510), r(100, 50, 2660, 1650), 192));
    }
}
