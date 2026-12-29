//! NoTrack: Discord's crash reports. They're sent by a second program, or by the next start if that didn't work,
//! so changing the address in the client's memory (`Pe::crash_report_patches`) isn't enough. Discord has a switch
//! for all of it, which the programs it starts get too: with it no reporter is started, nothing is kept for
//! later and nothing that was kept is sent. The changed address stays, in case a build doesn't know the switch.
use std::path::Path;

/// The client with its helper, and the clip recorder, which has a switch and an address of its own.
const SWITCHES: [&str; 2] = ["DISCORD_DESKTOP_CRASH_REPORTS", "DISCORD_CLIPS_CRASH_REPORTS"];

/// For every program that's started from here on.
pub fn block(on: bool) {
    for s in SWITCHES {
        if on {
            std::env::set_var(s, "0")
        } else {
            std::env::remove_var(s)
        }
    }
}

/// Removes the reports that wait to be sent: a start without cutecord would send them. Discord mustn't be running.
/// How many there were.
pub fn drop_unsent(root: &Path) -> usize {
    let all = std::fs::read_dir(root.join("phoenix").join("crashes").join("sentry-queue"));
    all.into_iter().flatten().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "envelope") && std::fs::remove_file(f.path()).is_ok()).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn programs_get_the_switch() {
        let seen = || String::from_utf8(std::process::Command::new("cmd.exe").args(["/c", "set DISCORD_"]).output().unwrap().stdout).unwrap();
        block(true);
        let s = seen();
        assert!(SWITCHES.iter().all(|w| s.contains(&format!("{w}=0"))), "{s}");
        block(false);
        assert!(!seen().contains("CRASH_REPORTS"));
    }
    #[test]
    fn only_waiting_reports_are_removed() {
        let root = std::env::temp_dir().join(format!("cutecord-crashes-{}", std::process::id()));
        let q = root.join("phoenix").join("crashes").join("sentry-queue");
        assert_eq!(drop_unsent(&root), 0);
        std::fs::create_dir_all(&q).unwrap();
        for f in [q.join("1-dump.envelope"), q.join("2-dump.envelope"), q.join("other.txt"), q.parent().unwrap().join("sentry-user")] {
            std::fs::write(f, "x").unwrap()
        }
        assert_eq!(drop_unsent(&root), 2);
        assert!(q.join("other.txt").exists() && q.parent().unwrap().join("sentry-user").exists() && !q.join("1-dump.envelope").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
