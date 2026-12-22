//! `cutecord install`: a copy in %LOCALAPPDATA%\cutecord and a Start menu entry. Discord isn't changed.
use anyhow::{Context, Result};
use std::path::PathBuf;
use windows::{core::{Interface, HSTRING}, Win32::{System::Com::*, UI::Shell::{IShellLinkW, ShellLink}}};

fn paths() -> Result<(PathBuf, PathBuf)> {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from).with_context(|| format!("%{k}% isn't set"));
    Ok((var("LOCALAPPDATA")?.join("cutecord").join("cutecord.exe"), var("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs\cutecord.lnk")))
}

pub fn install() -> Result<()> {
    let (exe, link) = paths()?;
    let dir = exe.parent().context("no folder")?;
    std::fs::create_dir_all(dir)?;
    let me = std::env::current_exe()?;
    if me != exe { std::fs::copy(&me, &exe).context("copying cutecord (is it running?)")?; }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe.as_os_str()))?;
        l.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        l.SetDescription(&HSTRING::from("Discord with cutecord"))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(link.as_os_str()), true)?;
    }
    println!("Installed. Start \"cutecord\" from the Start menu instead of Discord.");
    Ok(())
}

/// Settings stay, so installing again picks up where you left off.
pub fn uninstall() -> Result<()> {
    let (exe, link) = paths()?;
    for p in [link, exe] { if p.exists() { std::fs::remove_file(&p).with_context(|| format!("removing {}", p.display()))? } }
    println!("Uninstalled. Discord itself was never changed.");
    Ok(())
}
