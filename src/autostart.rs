//! Starting with Windows. Discord's own entries don't use its launcher: the old client's runs `Update.exe`, which opens
//! the old client, and the native one's runs that version of it. So wherever Discord starts with Windows, cutecord does
//! instead. Nothing is added when it doesn't: whether it should stays Discord's setting, which only looks at whether
//! there's an entry.
use std::path::Path;
use windows_sys::Win32::System::Registry::*;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The old client's entry and the native one's.
const NAMES: [&str; 2] = ["Discord", "Discord (GPUI)"];
/// What cutecord is started with.
pub const COMMAND: &str = "signin";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn read(key: &str, name: &str) -> Option<String> {
    let (mut b, mut n) = (vec![0u16; 4096], 8192);
    let r =
        unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), b.as_mut_ptr() as _, &mut n) };
    (r == 0).then(|| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]))
}
fn write(key: &str, name: &str, value: &str) -> std::io::Result<()> {
    let v = wide(value);
    match unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr(), REG_SZ, v.as_ptr() as _, v.len() as u32 * 2) } {
        0 => Ok(()),
        e => Err(std::io::Error::from_raw_os_error(e as i32)),
    }
}

/// The program and the rest.
fn split(command: &str) -> Option<(&str, &str)> {
    let c = command.trim();
    let (exe, rest) = match c.strip_prefix('"') {
        Some(c) => c.split_once('"')?,
        None => c.split_at(c.to_ascii_lowercase().find(".exe")? + 4),
    };
    Some((exe, rest.trim()))
}
fn same(a: &str, b: &Path) -> bool {
    a.replace('/', "\\").eq_ignore_ascii_case(&b.display().to_string().replace('/', "\\"))
}
/// The arguments for Discord itself, out of those for `Update.exe`.
fn inner(args: &str) -> &str {
    if !args.contains("--processStart") {
        return args;
    }
    let Some((_, a)) = args.split_once("--process-start-args") else { return "" };
    let a = a.trim_start_matches([' ', '=']);
    a.strip_prefix('"').map_or(a, |a| a.split('"').next().unwrap_or(""))
}
fn ours(root: &Path, program: &Path) -> String {
    format!("\"{}\" {COMMAND} \"{}\"", program.display(), root.display())
}

/// Discord's entry with cutecord in it, unless it already is or it's for another Discord.
fn with_us(command: &str, root: &Path, program: &Path) -> Option<String> {
    let (exe, args) = split(command)?;
    let (dir, file) = exe.rsplit_once(['\\', '/'])?;
    // This Discord's, or one of its versions'.
    if !(same(dir, root) || Path::new(dir).parent().is_some_and(|p| same(&p.display().to_string(), root))) {
        return None;
    }
    if !["discord.exe", "update.exe"].contains(&&*file.to_ascii_lowercase()) {
        return None;
    }
    Some(format!("{} {}", ours(root, program), inner(args)).trim_end().into())
}
/// The way back.
fn without_us(command: &str, name: &str, root: &Path, program: &Path) -> Option<String> {
    let args = command.strip_prefix(&ours(root, program))?.trim();
    let update = root.join("Update.exe");
    if name != NAMES[0] || !update.is_file() {
        return Some(format!("\"{}\" {args}", root.join("Discord.exe").display()).trim_end().into());
    }
    let args = if args.is_empty() { String::new() } else { format!(" --process-start-args \"{args}\"") };
    Some(format!("\"{}\" --processStart Discord.exe{args}", update.display()))
}

fn change(key: &str, f: impl Fn(&str, &str) -> Option<String>) {
    for name in NAMES {
        if let Some(new) = read(key, name).and_then(|c| f(name, &c)) {
            match write(key, name, &new) {
                Ok(()) => eprintln!("changed what starts with Windows ({name})"),
                Err(e) => eprintln!("changing what starts with Windows ({name}): {e}"),
            }
        }
    }
}
pub fn take(root: &Path, program: &Path) {
    change(RUN, |_, c| with_us(c, root, program))
}
pub fn give_back(root: &Path, program: &Path) {
    change(RUN, |name, c| without_us(c, name, root, program))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = r"C:\Users\a b\AppData\Local\Discord";
    const US: &str = r"C:\Users\a b\AppData\Local\cutecord\cutecord.exe";
    const ENTRY: &str = r#""C:\Users\a b\AppData\Local\cutecord\cutecord.exe" signin "C:\Users\a b\AppData\Local\Discord""#;

    #[test]
    fn discords_entries_start_cutecord() {
        let to = |c: &str| with_us(&c.replace('~', ROOT), Path::new(ROOT), Path::new(US));
        for c in [
            r#""~\Update.exe" --processStart Discord.exe"#,
            r"~\Update.exe --processStart Discord.exe",
            r#""~\phoenix-2.0.1\Discord.exe""#,
            r#""~\Discord.exe""#,
        ] {
            assert_eq!(to(c).as_deref(), Some(ENTRY), "{c}");
        }
        let hidden = format!("{ENTRY} --start-minimized");
        for c in [
            r#""~\Update.exe" --processStart Discord.exe --process-start-args "--start-minimized""#,
            r"~\Update.exe --processStart Discord.exe --process-start-args --start-minimized",
            r#""~\phoenix-2.0.1\Discord.exe" --start-minimized"#,
        ] {
            assert_eq!(to(c).as_deref(), Some(&*hidden), "{c}");
        }
        assert_eq!(to(&to(r#""~\phoenix-2.0.1\DISCORD.EXE" --start-inactive --start-minimized"#).unwrap()), None);
        for c in [
            ENTRY,
            "",
            "\"",
            "Discord.exe",
            r#""~PTB\Update.exe" --processStart DiscordPTB.exe"#,
            r#""~\other.exe""#,
            r#""~\a\b\Discord.exe""#,
            r#""C:\Discord.exe""#,
        ] {
            assert_eq!(to(c), None, "{c}");
        }
    }

    #[test]
    fn uninstalling_gives_them_back() {
        let dir = std::env::temp_dir().join(format!("cutecord autostart {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let back = |c: &str, name| without_us(&with_us(c, &dir, Path::new(US)).unwrap(), name, &dir, Path::new(US)).unwrap();
        let (d, u) = (dir.join("Discord.exe").display().to_string(), dir.join("Update.exe").display().to_string());
        let old = format!("\"{u}\" --processStart Discord.exe");
        assert_eq!(back(&old, NAMES[0]), format!("\"{d}\""));
        std::fs::write(&u, "").unwrap();
        for c in [old.clone(), format!("{old} --process-start-args \"--start-minimized\"")] {
            assert_eq!(back(&c, NAMES[0]), c);
        }
        assert_eq!(back(&format!("\"{d}\" --start-minimized"), NAMES[1]), format!("\"{d}\" --start-minimized"));
        assert_eq!(without_us(&old, NAMES[0], &dir, Path::new(US)), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_the_first_one_starts() {
        // No process has this number: they're multiples of four.
        let id = u32::MAX - 6;
        assert!(!crate::win::claimed(id));
        assert_eq!([crate::win::claim(id), crate::win::claim(id)], [true, false]);
        assert!(crate::win::claimed(id));
    }

    #[test]
    fn only_entries_that_exist_change() {
        // Not where Windows looks.
        let key = format!(r"Software\cutecord-test-{}", std::process::id());
        write(&key, NAMES[1], "ä 1").unwrap();
        write(&key, "Steam", "1").unwrap();
        change(&key, |name, c| Some(format!("{name}: {c}")));
        let got = [NAMES[0], NAMES[1], "Steam"].map(|n| read(&key, n));
        assert_eq!(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) }, 0);
        assert_eq!(got, [None, Some("Discord (GPUI): ä 1".into()), Some("1".into())]);
    }
}
