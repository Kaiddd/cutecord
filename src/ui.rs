//! What cutecord does with Discord's window: the settings page and MessageClickActions.
//!
//! Clicks come from Windows' accessibility events for Discord's window (no input hook, nothing global),
//! and Discord's own accessibility tree says what was clicked. Its ids don't depend on the language.
use crate::{page, proxy::App};
use std::{cell::RefCell, sync::{atomic::Ordering, mpsc::{channel, Receiver, RecvTimeoutError, Sender}, Arc}, time::{Duration, Instant}};
use windows::{core::*, Win32::{Foundation::*, System::{Com::*, Threading::GetCurrentThreadId, Variant::VARIANT}, UI::{Accessibility::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*}}};

const HIDE: u32 = WM_APP + 1;
/// One message per page: `SHOW + n`.
const SHOW: u32 = WM_APP + 2;
const SHOW_LAST: u32 = SHOW + crate::sidebar::ENTRIES.len() as u32 - 1;

struct Click { at: POINT, when: Instant, backspace: bool }

thread_local! { static CLICKS: RefCell<Option<(Sender<Click>, isize)>> = const { RefCell::new(None) }; }

extern "system" fn on_event(_: HWINEVENTHOOK, e: u32, h: HWND, obj: i32, _: i32, _: u32, _: u32) {
    if e == EVENT_SYSTEM_CAPTUREEND {
        let at = crate::win::cursor();
        CLICKS.with(|c| if let Some((tx, _)) = &*c.borrow() { let _ = tx.send(Click { at: POINT { x: at.0, y: at.1 }, when: Instant::now(), backspace: at.2 }); });
    } else if obj == OBJID_WINDOW.0 && CLICKS.with(|c| c.borrow().as_ref().is_some_and(|c| c.1 == h.0 as isize)) { page::with(|p| p.follow()); }
}

fn main_window(pid: u32) -> Option<HWND> {
    extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let out = unsafe { &mut *(l.0 as *mut (u32, i32, HWND)) };
        let (mut pid, mut r) = (0, RECT::default());
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == out.0 && IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).is_err() && GetWindowRect(h, &mut r).is_ok() {
                let area = (r.right - r.left) * (r.bottom - r.top);
                if area > out.1 { (out.1, out.2) = (area, h) }
            }
        }
        true.into()
    }
    let mut out = (pid, 200_000, HWND::default());
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize)); }
    (!out.2.is_invalid()).then_some(out.2)
}

/// Runs until this Discord process ends. Failing here costs the page and click actions, nothing else.
pub fn start(app: Arc<App>, pid: u32) {
    std::thread::spawn(move || {
        unsafe { let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
        while app.pid.load(Ordering::Relaxed) == pid {
            if let Some(h) = main_window(pid) { if let Err(e) = session(&app, pid, h) { eprintln!("settings page: {e}"); return } }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// One Discord window, from appearing to closing.
fn session(app: &Arc<App>, pid: u32, hwnd: HWND) -> Result<()> {
    page::create(app.clone(), hwnd)?;
    let (tx, rx) = channel();
    CLICKS.with(|c| *c.borrow_mut() = Some((tx, hwnd.0 as isize)));
    let (h, ui, a) = (hwnd.0 as isize, unsafe { GetCurrentThreadId() }, app.clone());
    // Accessibility calls wait for Discord, so they never happen on the thread that owns the page.
    let worker = std::thread::spawn(move || if let Err(e) = watch(&a, HWND(h as _), ui, rx) { eprintln!("accessibility: {e}") });
    unsafe {
        let hooks = [(EVENT_SYSTEM_CAPTUREEND, EVENT_SYSTEM_CAPTUREEND), (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE)]
            .map(|(a, b)| SetWinEventHook(a, b, None, Some(on_event), pid, 0, WINEVENT_OUTOFCONTEXT));
        SetTimer(None, 0, 500, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            match m.message {
                SHOW..=SHOW_LAST if m.hwnd.is_invalid() => {
                    let (w, l) = (m.wParam.0 as u64, m.lParam.0 as u64);
                    let r = RECT { left: w as u32 as i32, top: (w >> 32) as i32, right: l as u32 as i32, bottom: (l >> 32) as i32 };
                    if let Some(Err(e)) = page::with(|p| p.show((m.message - SHOW) as usize, r)) { eprintln!("settings page: {e}") }
                }
                HIDE if m.hwnd.is_invalid() => { page::with(|p| p.hide()); }
                WM_TIMER if m.hwnd.is_invalid() => if !IsWindow(Some(hwnd)).as_bool() || app.pid.load(Ordering::Relaxed) != pid { break },
                _ => { DispatchMessageW(&m); }
            }
        }
        for h in hooks { let _ = UnhookWinEvent(h); }
    }
    CLICKS.with(|c| *c.borrow_mut() = None);
    page::destroy();
    let _ = worker.join();
    Ok(())
}

/// The channel whose messages are on screen, asked from Discord's accessibility tree. Blocks for a moment.
pub fn open_channel(pid: u32) -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let root = uia.ElementFromHandle(main_window(pid)?).ok()?;
        let cache = uia.CreateCacheRequest().ok()?;
        cache.AddProperty(UIA_AutomationIdPropertyId).ok()?;
        let any = uia.CreateTrueCondition().ok()?;
        // The tree can be missing parts while Discord redraws.
        (0..6).find_map(|n| {
            if n > 0 { std::thread::sleep(Duration::from_millis(100)) }
            let all = root.FindAllBuildCache(TreeScope_Descendants, &any, &cache).ok()?;
            (0..all.Length().ok()?).find_map(|i| channel_of(&all.GetElement(i).ok()?.CachedAutomationId().ok()?.to_string()).map(str::to_string))
        })
    }
}
/// `chat-messages-<channel>-<message>`
fn channel_of(id: &str) -> Option<&str> { Some(id.strip_prefix("chat-messages-")?.rsplit_once('-')?.0).filter(|c| !c.is_empty() && c.bytes().all(|b| b.is_ascii_digit())) }

struct Tree { hwnd: HWND, uia: IUIAutomation, root: IUIAutomationElement }
impl Tree {
    fn of(&self, t: UIA_CONTROLTYPE_ID) -> Option<IUIAutomationCondition> { unsafe { self.uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(t.0)).ok() } }
    fn by_id(&self, id: &str) -> Option<IUIAutomationElement> {
        unsafe { self.root.FindFirst(TreeScope_Descendants, &self.uia.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(BSTR::from(id))).ok()?).ok() }
    }
    /// Which of our pages is open, and where its content goes.
    fn page(&self) -> Option<(usize, RECT)> {
        unsafe {
            let title = self.by_id("settings-page-title")?;
            let name = title.CurrentName().ok()?.to_string();
            let tab = crate::sidebar::ENTRIES.iter().position(|e| e.0 == name.trim())?;
            let t = title.CurrentBoundingRectangle().ok()?;
            // The settings card, then the largest pane in it: the part next to the sidebar.
            let walk = self.uia.ControlViewWalker().ok()?;
            let mut card = title;
            while card.CurrentControlType().ok()? != UIA_WindowControlTypeId { card = walk.GetParentElement(&card).ok()? }
            let c = card.CurrentBoundingRectangle().ok()?;
            let panes = card.FindAll(TreeScope_Descendants, &self.of(UIA_PaneControlTypeId)?).ok()?;
            (0..panes.Length().ok()?).filter_map(|i| panes.GetElement(i).ok()?.CurrentBoundingRectangle().ok())
                .filter(|r| r.right - r.left > 200 && r.bottom - r.top > 100 && r.left > c.left + 100 && r.right > t.right).max_by_key(|r| (r.right - r.left) * (r.bottom - r.top))
                // An empty page may have no pane. The title is centred in the bar above the content.
                .or(Some(RECT { left: t.left - 17 * GetDpiForWindow(self.hwnd) as i32 / 96, top: t.top + t.bottom - c.top + 1, right: c.right, bottom: c.bottom }))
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
                if let Some((c, m)) = id.strip_prefix("chat-messages-").and_then(|x| x.rsplit_once('-')) { return Some((e, c.into(), m.into())) }
                let t = e.CurrentControlType().ok()?;
                if [UIA_ButtonControlTypeId, UIA_HyperlinkControlTypeId, UIA_ImageControlTypeId, UIA_EditControlTypeId, UIA_SliderControlTypeId, UIA_MenuItemControlTypeId].contains(&t) { return None }
                e = walk.GetParentElement(&e).ok()?;
            }
            None
        }
    }
    /// Presses Edit (on your own message) or Reply (on others'): always the third button from the end.
    fn press_main_action(&self, msg: &IUIAutomationElement) -> Option<()> {
        unsafe {
            let (groups, buttons) = (self.of(UIA_GroupControlTypeId)?, self.of(UIA_ButtonControlTypeId)?);
            let scope = self.uia.ControlViewWalker().ok()?.GetParentElement(msg).ok()?;
            for from in [msg, &scope] {
                let g = from.FindAll(TreeScope_Descendants, &groups).ok()?;
                for i in (0..g.Length().ok()?).rev() {
                    let b = g.GetElement(i).ok()?.FindAll(TreeScope_Children, &buttons).ok()?;
                    let n = b.Length().ok()?;
                    if n < 3 { continue }
                    let last = b.GetElement(n - 1).ok()?.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId);
                    if last.is_err() { continue }
                    return b.GetElement(n - 3).ok()?.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).ok()?.Invoke().ok();
                }
            }
            None
        }
    }
}

fn watch(app: &Arc<App>, hwnd: HWND, ui: u32, rx: Receiver<Click>) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        // Fetched anew each time: the client only builds its tree once somebody has asked for it.
        let tree = || uia.ElementFromHandle(hwnd).ok().map(|root| Tree { hwnd, uia: uia.clone(), root });
        let (mut shown, mut until) = (None::<(usize, RECT)>, Instant::now());
        let mut last: Option<Click> = None;
        loop {
            // Idle unless the page is open or something was just clicked.
            let wait = if shown.is_some() || Instant::now() < until { Duration::from_millis(40) } else { Duration::from_secs(3600) };
            match rx.recv_timeout(wait) {
                Ok(c) => {
                    until = Instant::now() + Duration::from_millis(900);
                    let Some(t) = tree() else { continue };
                    if app.s().plugins.message_click_actions && shown.is_none() {
                        let double = last.as_ref().is_some_and(|l| c.when - l.when < Duration::from_millis(GetDoubleClickTime() as u64) && (c.at.x - l.at.x).abs() < 5 && (c.at.y - l.at.y).abs() < 5);
                        if double || c.backspace {
                            if let Some((e, ch, id)) = t.message(c.at) { let s = app.s(); if c.backspace { if s.click_to_delete { app.delete_message(&ch, &id) } } else if app.can_answer(&id) && if app.is_mine(&id) { s.click_to_edit } else { s.click_to_reply } { t.press_main_action(&e); } }
                        }
                        last = (!double).then_some(c);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            let now = if IsIconic(hwnd).as_bool() { None } else { tree().and_then(|t| t.page()) };
            if now != shown {
                match now {
                    Some((n, r)) => { let _ = PostThreadMessageW(ui, SHOW + n as u32, WPARAM((r.left as u32 as u64 | (r.top as u32 as u64) << 32) as usize), LPARAM((r.right as u32 as u64 | (r.bottom as u32 as u64) << 32) as isize)); }
                    None => { let _ = PostThreadMessageW(ui, HIDE, WPARAM(0), LPARAM(0)); until = Instant::now() + Duration::from_millis(600) }
                }
                shown = now;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn message_ids_name_their_channel() {
        assert_eq!(super::channel_of("chat-messages-12-34"), Some("12"));
        assert_eq!(super::channel_of("chat-messages-list"), None);
        assert_eq!(super::channel_of("chat-messages-divider-34"), None);
    }
}
