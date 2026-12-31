//! Small Windows helpers.
use std::path::Path;
use windows_sys::Win32::{
    Foundation::*,
    System::{Console::*, DataExchange::*, Diagnostics::ToolHelp::*, Memory::*, Ole::CF_UNICODETEXT, Threading::*},
    UI::WindowsAndMessaging::*,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn copy(text: &str) {
    let w = wide(text);
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return;
        }
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        if !h.is_null() {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                GlobalUnlock(h);
            }
            if SetClipboardData(CF_UNICODETEXT as u32, h).is_null() {
                GlobalFree(h);
            }
        }
        CloseClipboard();
    }
}

/// What the clipboard holds, if it's text.
pub fn paste() -> Option<String> {
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let h = GetClipboardData(CF_UNICODETEXT as u32);
        let p = if h.is_null() { std::ptr::null() } else { GlobalLock(h) as *const u16 };
        let t = (!p.is_null()).then(|| {
            let max = GlobalSize(h) / 2;
            let all = std::slice::from_raw_parts(p, max);
            let t = String::from_utf16_lossy(&all[..all.iter().position(|c| *c == 0).unwrap_or(max)]);
            GlobalUnlock(h);
            t
        });
        CloseClipboard();
        t
    }
}

/// Opens a file, folder or web page.
pub fn open(p: &str) {
    unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            std::ptr::null_mut(),
            wide("open").as_ptr(),
            wide(p).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Where the mouse is, and whether Backspace is held. Tests can say so without touching the real ones.
pub fn cursor() -> (i32, i32, bool) {
    if std::env::var_os("CUTECORD_SANDBOX").is_some() {
        if let Some((x, y, b)) = std::fs::read_to_string(crate::settings::dir().join("cursor")).ok().and_then(|t| {
            let v: Vec<i32> = t.trim().split(',').filter_map(|n| n.parse().ok()).collect();
            Some((*v.first()?, *v.get(1)?, v.len() > 2))
        }) {
            return (x, y, b);
        }
    }
    let mut p = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut p);
    }
    (p.x, p.y, unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(8) } < 0)
}

/// Something that one thread waits for and another says.
pub struct Signal(usize);
impl Default for Signal {
    fn default() -> Self {
        // It stays set until it's asked for.
        Self(unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) } as usize)
    }
}
impl Signal {
    pub fn handle(&self) -> HANDLE {
        self.0 as _
    }
    pub fn set(&self) {
        unsafe {
            SetEvent(self.handle());
        }
    }
    /// Whether it was set. Then it isn't any more.
    pub fn take(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle(), 0) == 0 && ResetEvent(self.handle()) != 0 }
    }
}
impl Drop for Signal {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle());
        }
    }
}

/// Calls `f` now, and whenever something changes right in a folder.
pub fn follow(folder: &Path, mut f: impl FnMut() -> bool) {
    use windows_sys::Win32::Storage::FileSystem::*;
    let name = wide(&folder.to_string_lossy());
    loop {
        // Asked for before looking, so nothing is missed.
        let h =
            unsafe { FindFirstChangeNotificationW(name.as_ptr(), 0, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE) };
        let there = h != INVALID_HANDLE_VALUE;
        loop {
            if !f() {
                if there {
                    unsafe { FindCloseChangeNotification(h) };
                }
                return;
            }
            if !there || unsafe { WaitForSingleObject(h, INFINITE) != 0 || FindNextChangeNotification(h) == 0 } {
                break;
            }
        }
        if there {
            unsafe { FindCloseChangeNotification(h) };
        }
        // There's no such folder yet, as before Discord's first start, or it went away.
        std::thread::sleep(std::time::Duration::from_secs(2))
    }
}
/// Messages go to the terminal cutecord was started from, or to cutecord.log without one.
pub fn attach_console() {
    use std::os::windows::io::IntoRawHandle;
    unsafe {
        let h = GetStdHandle(STD_ERROR_HANDLE);
        if AttachConsole(ATTACH_PARENT_PROCESS) != 0 || !h.is_null() && h != INVALID_HANDLE_VALUE {
            return;
        }
        let d = crate::settings::dir();
        let _ = std::fs::create_dir_all(&d);
        let p = d.join("cutecord.log");
        if std::fs::metadata(&p).is_ok_and(|m| m.len() > 512 << 10) {
            let _ = std::fs::remove_file(&p);
        }
        if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            SetStdHandle(STD_ERROR_HANDLE, f.into_raw_handle());
        }
    }
}
pub fn error(t: &str) {
    unsafe {
        MessageBoxW(std::ptr::null_mut(), wide(t).as_ptr(), wide("cutecord").as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
    }
}

pub fn kill(pid: u32) {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            TerminateProcess(h, 0);
            WaitForSingleObject(h, 5000);
            CloseHandle(h);
        }
    }
}

/// Marks a Discord process as started by cutecord, so another cutecord leaves it alone. Lasts as long as this process.
/// Says whether nobody had it.
pub fn claim(pid: u32) -> bool {
    unsafe {
        let name = wide(&format!("Local\\cutecord-{pid}"));
        let h = CreateEventW(std::ptr::null(), 1, 0, name.as_ptr());
        !h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}
pub fn claimed(pid: u32) -> bool {
    unsafe {
        let h = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide(&format!("Local\\cutecord-{pid}")).as_ptr());
        if h.is_null() {
            false
        } else {
            CloseHandle(h);
            true
        }
    }
}

/// The program a process runs.
pub fn image(pid: u32) -> Option<std::path::PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let (mut b, mut len) = ([0u16; 1024], 1024);
        let ok = QueryFullProcessImageNameW(h, 0, b.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&b[..len as usize]).into())
    }
}

/// Every process: its id, its parent's, and its file name.
pub fn processes() -> Vec<(u32, u32, String)> {
    let mut out = vec![];
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of_val(&e) as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            out.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// Whether this is a native client (`<root>\phoenix-*\Discord.exe`) of this install.
pub fn is_client(root: &Path, exe: &Path) -> bool {
    exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Discord.exe"))
        && exe.display().to_string().to_lowercase().starts_with(&format!("{}\\phoenix-", root.display()).to_lowercase().replace('/', "\\"))
}

/// Whether a client, the old one or the native one, runs that no cutecord looks after.
pub fn alone(root: &Path) -> bool {
    clients(root).iter().any(|p| !claimed(*p))
}
/// Whether either client runs.
pub fn running(root: &Path) -> bool {
    !clients(root).is_empty()
}
fn clients(root: &Path) -> Vec<u32> {
    let root = format!("{}\\", root.display()).to_lowercase().replace('/', "\\");
    // Not the launcher, which is directly in there.
    let client = |e: std::path::PathBuf| e.display().to_string().to_lowercase().strip_prefix(&root).is_some_and(|e| e.contains('\\'));
    processes().into_iter().filter(|p| p.2.eq_ignore_ascii_case("Discord.exe") && image(p.0).is_some_and(client)).map(|p| p.0).collect()
}

/// Running native clients (`<root>\phoenix-*\Discord.exe`) of this install.
pub fn processes_under(root: &Path) -> Vec<u32> {
    processes().into_iter().filter(|p| p.2.eq_ignore_ascii_case("Discord.exe") && image(p.0).is_some_and(|e| is_client(root, &e))).map(|p| p.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn waiting_ends_when_something_happens() {
        let s = Signal::default();
        assert!(!s.take());
        s.set();
        assert!(s.take() && !s.take());
        let d = std::env::temp_dir().join(format!("cutecord-follow-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let (dir, file) = (d.clone(), d.join("a"));
        let t = std::thread::spawn(move || {
            follow(&dir, || tx.send(std::fs::read_to_string(&file).unwrap_or_default()).is_ok() && !file.with_extension("end").exists())
        });
        let within = std::time::Duration::from_secs(10);
        assert_eq!(rx.recv_timeout(within).unwrap(), "");
        std::fs::write(d.join("a"), "new").unwrap();
        while rx.recv_timeout(within).expect("the change wasn't seen") != "new" {}
        std::fs::write(d.join("a.end"), "").unwrap();
        t.join().unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }
}
