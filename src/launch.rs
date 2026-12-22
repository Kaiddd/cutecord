//! Starts Discord suspended, applies the verified patches in memory, and resumes it.
//! Files on disk are never modified, so Discord's updater and code signature are unaffected.
use crate::{scan::Patch, sidebar::Extension};
use anyhow::{bail, Context, Result};
use std::{ffi::c_void, os::windows::process::CommandExt, os::windows::io::AsRawHandle, path::Path, process::{Child, Command}};
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::{Debug::{FlushInstructionCache, ReadProcessMemory, WriteProcessMemory},
            ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32}},
        Memory::{VirtualAllocEx, VirtualProtectEx, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_READWRITE},
        ProcessStatus::{K32EnumProcessModulesEx, K32GetModuleBaseNameW, LIST_MODULES_64BIT},
        Threading::{GetExitCodeProcess, OpenProcess, OpenThread, ResumeThread, CREATE_SUSPENDED, PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE, THREAD_SUSPEND_RESUME},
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

/// Puts cutecord's settings section next to Discord's code. Everything is checked before anything
/// changes, so when this fails Discord is as it was.
fn extend(h: *mut c_void, base: usize, x: &Extension) -> Result<()> {
    unsafe {
        // Discord's code reaches 2 GB in each direction; the image itself is well below that.
        let at = (1..0x6000).map(|i| VirtualAllocEx(h, (base + i * 0x10000) as _, x.len(), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE)).find(|p| !p.is_null()).context("settings section: no free memory near Discord's code")?;
        let (blob, patches) = x.place(base, at as usize)?;
        for p in &patches {
            let mut cur = vec![0u8; p.old.len()];
            if ReadProcessMemory(h, (base + p.rva) as _, cur.as_mut_ptr() as _, cur.len(), std::ptr::null_mut()) == 0 || cur != p.old { bail!("settings section: memory doesn't match the file") }
        }
        let mut prot = 0;
        if WriteProcessMemory(h, at, blob.as_ptr() as _, blob.len(), std::ptr::null_mut()) == 0 || VirtualProtectEx(h, at, blob.len(), PAGE_EXECUTE_READ, &mut prot) == 0 { bail!("settings section: writing it failed") }
        patches.iter().try_for_each(|p| apply(h, base, p)).map_err(|e| e.context(Half))
    }
}
/// Some of the section's patches are in and some aren't: Discord must not run like that.
#[derive(Debug)]
struct Half;
impl std::fmt::Display for Half { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("settings section: only partly written") } }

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

pub fn start(exe: &Path, args: &[String], env: &[(String, String)], patches: &[Patch], section: Option<&Extension>) -> Result<Child> {
    // Discord writes its own logs; its output stays out of cutecord's, except in tests.
    let out = || if std::env::var_os("CUTECORD_SANDBOX").is_some() { std::process::Stdio::inherit() } else { std::process::Stdio::null() };
    let mut child = Command::new(exe).stdout(out()).stderr(out()).args(args).envs(env.iter().cloned()).current_dir(exe.parent().context("exe has no folder")?)
        .creation_flags(CREATE_SUSPENDED).spawn().context("starting Discord")?;
    let h = child.as_raw_handle() as *mut c_void;
    let r = image_base(h).and_then(|b| {
        patches.iter().try_for_each(|p| apply(h, b, p))?;
        match section.map(|x| extend(h, b, x)) { Some(Err(e)) if e.is::<Half>() => Err(e), Some(Err(e)) => { eprintln!("skipped: {e:#}"); Ok(()) } _ => Ok(()) }
    }).and_then(|_| resume(child.id()));
    if let Err(e) = r { let _ = child.kill(); return Err(e) }
    Ok(child)
}
