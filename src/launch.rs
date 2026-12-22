//! Has Discord's launcher start the client suspended, applies the verified patches in memory, and resumes it.
//! The client's files are never modified, so Discord's updater and code signature are unaffected.
use crate::{cave::{Cave, Table}, room::Room, scan::{Patch, Pe}, sidebar::Extension, win};
use anyhow::{bail, Context, Result};
use std::{collections::HashSet, ffi::{c_void, OsString}, os::windows::{io::AsRawHandle, process::CommandExt}, path::{Path, PathBuf}, process::Command, time::{Duration, Instant}};
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::{Debug::{FlushInstructionCache, ReadProcessMemory, WriteProcessMemory},
            ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32}},
        Memory::{VirtualAllocEx, VirtualProtectEx, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_READWRITE},
        ProcessStatus::{K32EnumProcessModulesEx, K32GetModuleBaseNameW, LIST_MODULES_64BIT},
        Threading::{GetExitCodeProcess, OpenProcess, OpenThread, ResumeThread, TerminateProcess, WaitForSingleObject, CREATE_SUSPENDED, PROCESS_ALL_ACCESS, PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE, THREAD_SUSPEND_RESUME},
    },
};

#[link(name = "ntdll")]
extern "system" { fn NtQueryInformationProcess(h: *mut c_void, class: u32, out: *mut c_void, len: u32, ret: *mut u32) -> i32; }

fn image_base(h: *mut c_void) -> Result<usize> {
    unsafe {
        // PROCESS_BASIC_INFORMATION: [status, peb, affinity, priority, pid, parent]
        let mut pbi = [0usize; 6];
        if NtQueryInformationProcess(h, 0, &mut pbi as *mut _ as _, size_of_val(&pbi) as u32, std::ptr::null_mut()) < 0 { bail!("NtQueryInformationProcess failed") }
        let mut base = 0usize;
        if ReadProcessMemory(h, (pbi[1] + 0x10) as _, &mut base as *mut _ as _, 8, std::ptr::null_mut()) == 0 { bail!("reading the PEB failed") }
        Ok(base)
    }
}

fn apply(h: *mut c_void, base: usize, p: &Patch) -> Result<()> {
    unsafe {
        let at = (base + p.rva) as *mut c_void;
        let mut cur = vec![0u8; p.old.len()];
        if ReadProcessMemory(h, at, cur.as_mut_ptr() as _, cur.len(), std::ptr::null_mut()) == 0 { bail!("{}: read failed", p.what) }
        if cur != p.old { bail!("{}: memory doesn't match the file, not patching", p.what) }
        let mut prot = 0;
        if VirtualProtectEx(h, at, p.new.len(), PAGE_EXECUTE_READWRITE, &mut prot) == 0 { bail!("{}: VirtualProtectEx failed", p.what) }
        let ok = WriteProcessMemory(h, at, p.new.as_ptr() as _, p.new.len(), std::ptr::null_mut());
        VirtualProtectEx(h, at, p.new.len(), prot, &mut prot);
        FlushInstructionCache(h, at, p.new.len());
        if ok == 0 { bail!("{}: write failed", p.what) }
        Ok(())
    }
}

/// Memory that code at `base` can reach (2 GB in each direction; Discord itself is well below that).
pub fn near(h: *mut c_void, base: usize, len: usize) -> Option<*mut c_void> {
    (1..0x6000).map(|i| unsafe { VirtualAllocEx(h, (base + i * 0x10000) as _, len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) }).find(|p| !p.is_null())
}

/// Puts something of cutecord's next to Discord's code. Everything is checked before anything
/// changes, so when this fails Discord is as it was. Its first part, `code`, is made executable.
fn extend(h: *mut c_void, base: usize, what: &str, (len, code): (usize, usize), place: impl Fn(usize) -> Result<(Vec<u8>, Vec<Patch>)>) -> Result<usize> {
    unsafe {
        let at = near(h, base, len).with_context(|| format!("{what}: no free memory near Discord's code"))?;
        let (blob, patches) = place(at as usize)?;
        for p in &patches {
            let mut cur = vec![0u8; p.old.len()];
            if ReadProcessMemory(h, (base + p.rva) as _, cur.as_mut_ptr() as _, cur.len(), std::ptr::null_mut()) == 0 || cur != p.old { bail!("{what}: memory doesn't match the file") }
        }
        let mut prot = 0;
        if WriteProcessMemory(h, at, blob.as_ptr() as _, blob.len(), std::ptr::null_mut()) == 0 || VirtualProtectEx(h, at, code, PAGE_EXECUTE_READ, &mut prot) == 0 { bail!("{what}: writing it failed") }
        patches.iter().try_for_each(|p| apply(h, base, p)).map_err(|e| e.context(Half))?;
        Ok(at as usize)
    }
}
/// Some of its patches are in and some aren't: Discord must not run like that.
#[derive(Debug)]
struct Half;
impl std::fmt::Display for Half { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("only partly written") } }

/// The patches belong to a DLL that Discord loads later: wait for it, then apply them.
pub fn patch_module(pid: u32, dll: String, patches: Vec<Patch>) {
    std::thread::spawn(move || unsafe {
        let h = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_VM_OPERATION, 0, pid);
        if h.is_null() { return }
        let (t, mut code, mut seen) = (std::time::Instant::now(), 259, std::collections::HashSet::new());
        while GetExitCodeProcess(h, &mut code) != 0 && code == 259 {
            let (mut mods, mut need) = (vec![std::ptr::null_mut::<c_void>(); 1024], 0u32);
            if K32EnumProcessModulesEx(h, mods.as_mut_ptr(), (mods.len() * 8) as u32, &mut need, LIST_MODULES_64BIT) != 0 {
                for m in mods.into_iter().take(need as usize / 8) {
                    if !seen.insert(m as usize) { continue }
                    let mut n = [0u16; 260];
                    let l = K32GetModuleBaseNameW(h, m, n.as_mut_ptr(), 260) as usize;
                    if l == 0 { seen.remove(&(m as usize)); continue }
                    if String::from_utf16_lossy(&n[..l]).eq_ignore_ascii_case(&dll) {
                        for p in &patches { if let Err(e) = apply(h, m as usize, p) { eprintln!("skipped: {e:#}") } }
                        eprintln!("{dll}: {} patches after {:?}", patches.len(), t.elapsed());
                        CloseHandle(h);
                        return;
                    }
                }
            }
            // It loads within the first seconds and uses these right away.
            std::thread::sleep(std::time::Duration::from_millis(if t.elapsed().as_secs() < 30 { 1 } else { 250 }));
        }
        CloseHandle(h);
    });
}

fn resume(pid: u32) -> Result<()> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE { bail!("thread snapshot failed") }
        let mut te: THREADENTRY32 = std::mem::zeroed();
        te.dwSize = size_of_val(&te) as u32;
        let (mut more, mut n) = (Thread32First(snap, &mut te) != 0, 0);
        while more {
            if te.th32OwnerProcessID == pid {
                let t = OpenThread(THREAD_SUSPEND_RESUME, 0, te.th32ThreadID);
                if !t.is_null() { ResumeThread(t); CloseHandle(t); n += 1; }
            }
            more = Thread32Next(snap, &mut te) != 0;
        }
        CloseHandle(snap);
        if n == 0 { bail!("no thread to resume") }
        Ok(())
    }
}

/// A running process.
pub struct Proc { pub h: *mut c_void, pub pid: u32 }
impl Proc {
    fn open(pid: u32) -> Result<Self> {
        let h = unsafe { OpenProcess(PROCESS_ALL_ACCESS, 0, pid) };
        if h.is_null() { bail!("opening process {pid} failed") }
        Ok(Self { h, pid })
    }
    /// The exit code once it has ended.
    pub fn ended(&self) -> Option<u32> { unsafe { let mut c = 0; (WaitForSingleObject(self.h, 0) == 0 && GetExitCodeProcess(self.h, &mut c) != 0).then_some(c) } }
    pub fn kill(&self) { unsafe { TerminateProcess(self.h, 0); WaitForSingleObject(self.h, 5000); } }
}
impl Drop for Proc { fn drop(&mut self) { unsafe { CloseHandle(self.h); } } }

pub enum Launched {
    /// The native client, not running any code yet.
    Client(Proc, PathBuf),
    /// The launcher picked something cutecord isn't for (the old client), or nothing.
    Other,
}

/// Lets Discord's own launcher pick and start the client, and catches the client before it runs. That
/// way updates and version choice stay Discord's business.
pub fn via_launcher(root: &Path, launcher: &Path, args: &[OsString]) -> Result<Launched> {
    let mut l = Command::new(launcher).args(args).current_dir(root).stdout(out()).stderr(out()).creation_flags(CREATE_SUSPENDED).spawn().context("starting Discord's launcher")?;
    if let Err(e) = hold_children(l.as_raw_handle() as _, launcher).and_then(|_| resume(l.id())) { let _ = l.kill(); return Err(e) }
    let (mut seen, t) = (HashSet::new(), Instant::now());
    loop {
        let done = l.try_wait()?.is_some();
        for (pid, parent, _) in win::processes() {
            if parent != l.id() || !seen.insert(pid) { continue }
            let Some(exe) = win::image(pid) else { continue };
            if win::is_client(root, &exe) { win::claim(pid); return Ok(Launched::Client(Proc::open(pid)?, exe)) }
            // Also the old client, which is none of cutecord's business.
            resume(pid)?;
        }
        if done { return Ok(Launched::Other) }
        std::thread::sleep(Duration::from_millis(if t.elapsed().as_secs() < 5 { 5 } else { 100 }));
    }
}

/// Discord without cutecord.
pub fn plain(root: &Path, launcher: &Path, args: &[OsString]) -> Result<()> { Command::new(launcher).args(args).current_dir(root).spawn().context("starting Discord")?; Ok(()) }

/// Makes a suspended launcher start its programs suspended: its one import for that goes through a few
/// bytes that add CREATE_SUSPENDED to the flags.
fn hold_children(h: *mut c_void, launcher: &Path) -> Result<()> {
    let pe = Pe::open(launcher)?;
    let slot = pe.import("CreateProcessW").context("the launcher doesn't import CreateProcessW")?;
    let calls = pe.calls_through(slot)?;
    if calls.is_empty() { bail!("the launcher never calls CreateProcessW") }
    let base = image_base(h)?;
    unsafe {
        let at = near(h, base, 64).context("no free memory near the launcher")?;
        // or dword ptr [rsp+30h], 4 / jmp [rip -> the launcher's own import]
        let mut b = ((at as usize + 8) as u64).to_le_bytes().to_vec();
        b.extend([0x83, 0x4c, 0x24, 0x30, 4, 0xff, 0x25]);
        b.extend(i32::try_from((base + slot) as i64 - (at as usize + b.len() + 4) as i64)?.to_le_bytes());
        let mut prot = 0;
        if WriteProcessMemory(h, at, b.as_ptr() as _, b.len(), std::ptr::null_mut()) == 0 || VirtualProtectEx(h, at, b.len(), PAGE_EXECUTE_READ, &mut prot) == 0 { bail!("writing to the launcher failed") }
        for c in calls {
            let new = i32::try_from(at as i64 - (base + c + 4) as i64)?;
            apply(h, base, &Patch { what: "launcher".into(), rva: c, old: pe.bytes(c, 4).context("no code")?.into(), new: new.to_le_bytes().into() })?;
        }
    }
    Ok(())
}

/// Discord writes its own logs; its output stays out of cutecord's, except in tests.
fn out() -> std::process::Stdio { if std::env::var_os("CUTECORD_SANDBOX").is_some() { std::process::Stdio::inherit() } else { std::process::Stdio::null() } }

/// Without the launcher, if it changed too much.
pub fn direct(exe: &Path, args: &[OsString]) -> Result<Proc> {
    let c = Command::new(exe).stdout(out()).stderr(out()).args(args).current_dir(exe.parent().context("exe has no folder")?).creation_flags(CREATE_SUSPENDED).spawn().context("starting Discord")?;
    win::claim(c.id());
    Proc::open(c.id())
}

/// Puts a hook into a client that hasn't started, and says where the memory it shares with cutecord is.
/// `None` when that didn't work, but Discord can start; an error when it can't.
pub fn hook(p: &Proc, mut x: Extension, room: usize) -> Result<Option<usize>> {
    let at = unsafe { VirtualAllocEx(p.h, std::ptr::null(), room, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
    if at == 0 { eprintln!("skipped: no memory to share"); return Ok(None) }
    x.share(at);
    let b = image_base(p.h)?;
    Ok(optional(extend(p.h, b, "hook", (x.len(), x.len()), |to| x.place(b, to)))?.map(|_| at))
}
/// Discord also runs without this, unless it's half done.
fn optional(r: Result<usize>) -> Result<Option<usize>> { match r { Err(e) if e.is::<Half>() => Err(e), Err(e) => { eprintln!("skipped: {e:#}"); Ok(None) } Ok(at) => Ok(Some(at)) } }
/// Writes to memory shared with the running client.
pub fn poke(pid: u32, at: usize, b: &[u8]) {
    unsafe {
        let h = OpenProcess(PROCESS_VM_WRITE | PROCESS_VM_OPERATION, 0, pid);
        if h.is_null() { return }
        WriteProcessMemory(h, at as _, b.as_ptr() as _, b.len(), std::ptr::null_mut());
        CloseHandle(h);
    }
}

/// Reads memory shared with the running client.
pub fn peek(pid: u32, at: usize, len: usize) -> Option<Vec<u8>> {
    let mut b = vec![0; len];
    unsafe {
        let h = OpenProcess(PROCESS_VM_READ, 0, pid);
        if h.is_null() { return None }
        let ok = ReadProcessMemory(h, at as _, b.as_mut_ptr() as _, len, std::ptr::null_mut()) != 0;
        CloseHandle(h);
        ok.then_some(b)
    }
}

/// Patches the running client.
pub fn change(pid: u32, patches: &[Patch]) -> Result<()> { let p = Proc::open(pid)?; let b = image_base(p.h)?; patches.iter().try_for_each(|x| apply(p.h, b, x)) }

/// Patches a client that hasn't started running, and lets it run.
pub fn begin(p: &Proc, patches: &[Patch], section: Option<&Extension>, room: Option<(&Room, (f32, f32))>, cave: Option<&Cave>) -> Result<Option<Table>> {
    let b = image_base(p.h)?;
    patches.iter().try_for_each(|x| apply(p.h, b, x))?;
    if let Some(x) = section { optional(extend(p.h, b, "settings section", (x.len(), x.len()), |at| x.place(b, at)))?; }
    if let Some((x, n)) = room { optional(extend(p.h, b, "room under menus", (x.len(), x.len()), |at| x.place(b, at, n)))?; }
    let own = match cave.and_then(|c| c.shapes.as_ref()) { Some(x) => optional(extend(p.h, b, "icons of our own", (x.len(), x.len()), |at| x.place(b, at)))?.map(|_| x.first()), None => None };
    let mut table = match cave { Some(x) => optional(extend(p.h, b, "icons next to names", (Cave::LEN, Cave::CODE), |at| x.place(b, at)))?.map(|at| Table::new(p.h, at, x)), None => None };
    if let (Some(t), Some(first)) = (&mut table, own) { t.own_icons(first) }
    resume(p.pid)?;
    Ok(table)
}
