//! What to do when Discord crashes: the newest code that runs inside of it stays off, until cutecord or Discord
//! changes or somebody turns it on again (Patch Helper).
use crate::settings::dir;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

static OFF: AtomicBool = AtomicBool::new(false);
pub const WHY: &str = "turned off because Discord crashed";

fn file() -> PathBuf {
    dir().join("crashed")
}
/// This Discord with this cutecord.
fn name(exe: &Path) -> String {
    let stamp = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()));
    format!("{exe:?} {:?} {:?}", stamp(exe), std::env::current_exe().ok().and_then(|p| stamp(&p)))
}
/// Exit codes of exceptions, like 0xc0000005. Ending it from outside isn't one: the task manager says 1, others -1, and closing a console or logging off 0xc000013a.
fn crash(code: u32) -> bool {
    code >= 0xc000_0000 && ![u32::MAX, 0xc000_013a].contains(&code)
}

/// Whether code that hasn't proven itself yet may be put into Discord. Looked up when it starts.
pub fn allowed() -> bool {
    !OFF.load(Ordering::Relaxed)
}
pub fn starting(exe: &Path) {
    OFF.store(std::fs::read_to_string(file()).is_ok_and(|t| t == name(exe)), Ordering::Relaxed)
}
pub fn ended(exe: &Path, code: u32) {
    if !crash(code) {
        return;
    }
    eprintln!("Discord crashed: the newest features stay off");
    let _ = std::fs::write(file(), name(exe));
}
pub fn retry() {
    let _ = std::fs::remove_file(file());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crashes_are_told_apart() {
        for c in [0xc000_0005, 0xc000_0409, 0xe06d_7363] {
            assert!(crash(c))
        }
        for c in [0, 1, 101, 0x4001_0004, 0xc000_013a, u32::MAX] {
            assert!(!crash(c))
        }
        let me = std::env::current_exe().unwrap();
        assert!(name(&me) == name(&me) && name(&me) != name(Path::new("other.exe")));
    }
}
