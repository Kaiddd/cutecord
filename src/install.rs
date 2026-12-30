//! `cutecord install`: puts cutecord into Discord, like Vencord does.
//!
//! Everything that opens Discord (shortcuts, links, notifications, autostart) starts `Discord\Discord.exe`,
//! a small launcher that picks the installed version. cutecord takes its place and keeps the original next
//! to it: the stand-in starts cutecord, which has the original launch the client. If cutecord is gone or
//! fails, the stand-in just starts the original.
use anyhow::{bail, Context, Result};
use std::{
    ffi::OsString,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime},
};
use windows_sys::Win32::{
    Foundation::HMODULE,
    System::{LibraryLoader::*, Threading::DETACHED_PROCESS},
    UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY},
};

const ORIGINAL: &str = "discord-original.exe";
/// How cutecord recognizes itself. The second half tells Discord's updater what the launcher can do, as in Discord's own.
#[used]
static MARK: [u8; 59] = *b"cutecord-stand-in;discord-launcher-capability-version=2;\0\0\0";

fn var(k: &str) -> Result<PathBuf> {
    std::env::var_os(k).map(PathBuf::from).with_context(|| format!("%{k}% isn't set"))
}
pub fn program() -> Result<PathBuf> {
    Ok(var("LOCALAPPDATA")?.join("cutecord").join("cutecord.exe"))
}

fn is_ours(p: &Path) -> bool {
    std::fs::read(p).is_ok_and(|b| memchr::memmem::find(&b, &std::hint::black_box(&MARK)[..18]).is_some())
}

/// Discord's own launcher.
pub fn launcher(root: &Path) -> Result<PathBuf> {
    let (now, kept) = (root.join("Discord.exe"), root.join(ORIGINAL));
    if kept.is_file() && is_ours(&now) {
        return Ok(kept);
    }
    if now.is_file() {
        Ok(now)
    } else {
        bail!("no Discord at {}", root.display())
    }
}

/// When this is the stand-in: start cutecord, or else Discord as it is.
pub fn stand_in() -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    let (Some(root), true) = (me.parent(), me.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Discord.exe"))) else { return false };
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
    let ours = program().is_ok_and(|p| Command::new(p).arg("launch").arg(root).args(&args).current_dir(root).spawn().is_ok());
    if !ours {
        if let Err(e) = Command::new(root.join(ORIGINAL)).args(&args).current_dir(root).spawn() {
            crate::win::error(&format!("Discord's launcher is missing: {e}\n\nReinstall Discord from discord.com/download."))
        }
    }
    true
}

/// Replaces a file that may be running: a running program can be renamed, not overwritten.
pub fn replace(new: &Path, at: &Path) -> Result<()> {
    if std::fs::rename(new, at).is_ok() {
        return Ok(());
    }
    let old = at.with_extension(format!("old{}", SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_millis()));
    std::fs::rename(at, &old).with_context(|| format!("replacing {}", at.display()))?;
    if let Err(e) = std::fs::rename(new, at) {
        let _ = std::fs::rename(&old, at);
        return Err(e).with_context(|| format!("replacing {}", at.display()));
    }
    let _ = std::fs::remove_file(old);
    Ok(())
}
pub fn clean(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = f.path();
        if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.strip_prefix("old").is_some_and(|n| n.len() > 9 && n.bytes().all(|b| b.is_ascii_digit()))) {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Puts the stand-in where Discord's launcher is.
fn patch(root: &Path) -> Result<()> {
    let (now, kept, tmp) = (root.join("Discord.exe"), root.join(ORIGINAL), root.join("discord-cutecord.tmp"));
    if !now.is_file() {
        bail!("no Discord at {}", root.display())
    }
    if !is_ours(&now) {
        std::fs::copy(&now, &tmp).context("keeping Discord's launcher")?;
        replace(&tmp, &kept)?;
    } else if !kept.is_file() {
        bail!("Discord's own launcher is gone; reinstall Discord from discord.com/download")
    }
    std::fs::copy(std::env::current_exe()?, &tmp).context("copying cutecord")?;
    if let Err(e) = resources(&kept, &tmp) {
        eprintln!("icon: {e:#}")
    }
    replace(&tmp, &now)?;
    clean(root);
    Ok(())
}

/// Gives the stand-in the launcher's icons, so shortcuts keep looking the same, and its settings, which the updater reads.
fn resources(from: &Path, to: &Path) -> Result<()> {
    unsafe extern "system" fn name(_: HMODULE, _: *const u16, n: *const u16, l: isize) -> i32 {
        unsafe {
            (*(l as *mut Vec<usize>)).push(n as usize);
        }
        1
    }
    let w = |p: &Path| p.display().to_string().encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe {
        let m = LoadLibraryExW(w(from).as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE);
        if m.is_null() {
            bail!("reading the launcher's resources failed")
        }
        let up = BeginUpdateResourceW(w(to).as_ptr(), 0);
        let mut ok = !up.is_null();
        // icons, settings, icon groups
        for kind in [3usize, 10, 14] {
            let mut names: Vec<usize> = vec![];
            EnumResourceNamesW(m, kind as _, Some(name), &mut names as *mut _ as isize);
            for n in names.into_iter().filter(|n| *n < 0x10000) {
                let r = FindResourceW(m, n as _, kind as _);
                if r.is_null() {
                    continue;
                }
                let (d, len) = (LockResource(LoadResource(m, r)), SizeofResource(m, r));
                ok &= !d.is_null() && UpdateResourceW(up, kind as _, n as _, 1033, d, len) != 0;
            }
        }
        if !up.is_null() {
            ok &= EndUpdateResourceW(up, !ok as i32) != 0;
        }
        windows_sys::Win32::Foundation::FreeLibrary(m);
        if !ok {
            bail!("writing them failed")
        }
    }
    Ok(())
}

/// Discord's updater puts its launcher back every now and then. While cutecord runs, it takes that place again.
pub fn keep(root: PathBuf) {
    std::thread::spawn(move || {
        let stamp = |p: &Path| std::fs::metadata(p).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
        let exe = root.join("Discord.exe");
        let (mut good, mut last) = (None, None);
        loop {
            let s = stamp(&exe);
            // Only once it has stopped changing.
            if s.is_some() && s != good && s == last {
                settle(&root);
                good = stamp(&exe)
            }
            autostart(&root);
            last = s;
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}
/// Takes the launcher's place again if it lost it, as long as cutecord is installed.
pub fn settle(root: &Path) {
    if !root.join(ORIGINAL).is_file() || is_ours(&root.join("Discord.exe")) {
        return;
    }
    match patch(root) {
        Ok(()) => eprintln!("put cutecord back after Discord's updater"),
        Err(e) => eprintln!("putting cutecord back: {e:#}"),
    }
}
/// Discord writes its entry again too.
fn autostart(root: &Path) {
    if let (true, Ok(p)) = (root.join(ORIGINAL).is_file(), program()) {
        if p.is_file() {
            crate::autostart::take(root, &p)
        }
    }
}
/// For a Discord that was already open when cutecord was installed: `keep` until it's closed.
pub fn wait(root: &Path) {
    if crate::win::claim(WAITS) {
        keep(root.into());
        stay(root)
    }
}
/// The same for the old client, whose updater also puts the launcher back. `keep` runs already.
pub fn wait_for_other(root: &Path) {
    if root.join(ORIGINAL).is_file() && crate::win::claim(WAITS) {
        stay(root)
    }
}
/// Only one cutecord waits.
const WAITS: u32 = u32::MAX;
/// Only one starts with Windows, even if both clients want to.
pub const SIGNIN: u32 = u32::MAX - 1;

fn stay(root: &Path) {
    // It may be starting itself again.
    let mut gone = 0;
    while gone < 10 {
        gone = if crate::win::alone(root) { 0 } else { gone + 1 };
        std::thread::sleep(Duration::from_secs(1))
    }
    settle(root);
    autostart(root)
}

pub fn install(root: &Path) -> Result<()> {
    let exe = program()?;
    let dir = exe.parent().context("no folder")?;
    std::fs::create_dir_all(dir)?;
    let me = std::env::current_exe()?;
    if me != exe {
        let tmp = dir.join("cutecord.tmp");
        std::fs::copy(&me, &tmp).context("copying cutecord")?;
        replace(&tmp, &exe)?;
        clean(dir);
    }
    patch(root)?;
    autostart(root);
    // Earlier versions had their own shortcut.
    let _ = std::fs::remove_file(var("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs\cutecord.lnk"));
    if crate::win::alone(root) {
        Command::new(&exe)
            .arg("wait")
            .arg(root)
            .current_dir(dir)
            .creation_flags(DETACHED_PROCESS)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
    }
    println!("Installed. Open Discord as usual; if it's open now, quit it from the tray first.");
    Ok(())
}

/// Settings stay, so installing again picks up where you left off.
pub fn uninstall(root: &Path) -> Result<()> {
    let (now, kept, exe) = (root.join("Discord.exe"), root.join(ORIGINAL), program()?);
    if kept.is_file() {
        if is_ours(&now) {
            replace(&kept, &now)?
        } else {
            std::fs::remove_file(&kept)?
        }
    }
    clean(root);
    crate::autostart::give_back(root, &exe);
    if exe.exists() {
        let old = exe.with_extension("old0000000000");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&exe, &old)?;
        let _ = std::fs::remove_file(old);
    }
    println!("Uninstalled. Discord has its own launcher back.");
    // Its cache still has what the plugins made of the servers.
    let store = root.join("phoenix").join("store");
    let open = !crate::win::processes_under(root).is_empty();
    // Discord on its own would send the crash reports of the time with cutecord.
    if !open && crate::settings::Settings::load().plugins.no_track {
        crate::crashes::drop_unsent(root);
    }
    if open || !crate::servers::forget(&store, &crate::settings::dir()) {
        println!(
            "Discord is open. Quit it from the tray, then run this again or delete {}, so that nothing of cutecord's stays in Discord's cache.",
            store.display()
        )
    }
    Ok(())
}
