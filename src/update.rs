//! Check the installed revision against upstream. Only an affirmative answer starts a build.
use crate::{
    app::App,
    install,
    pop::{self, Answer, Block, Dialog, Press, Show},
};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::{
    fs,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc, Mutex,
    },
    time::Duration,
};

#[derive(Default)]
pub struct Updater {
    started: AtomicBool,
    busy: AtomicBool,
    installed: AtomicBool,
}

fn valid(id: &str) -> bool {
    id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit())
}
pub fn revision() -> Option<&'static str> {
    option_env!("CUTECORD_REVISION").filter(|s| valid(s))
}

#[derive(Debug, PartialEq)]
struct Update {
    id: String,
    count: u64,
}

fn compare(current: &str, data: &Value) -> Result<Option<Update>> {
    ensure!(valid(current) && data["base_commit"]["sha"] == current, "Unexpected commit in the update check");
    match data["status"].as_str() {
        Some("identical") => return Ok(None),
        Some("ahead") if data["behind_by"] == 0 && data["merge_base_commit"]["sha"] == current => {}
        _ => anyhow::bail!("This build has changes outside cutecord's main branch. Update it from its source."),
    }
    let count = data["ahead_by"].as_u64().context("Missing commit count")?;
    let id = data["commits"].as_array().and_then(|l| l.last()).and_then(|c| c["sha"].as_str()).context("Missing update commit")?;
    ensure!(count > 0 && valid(id) && id != current, "Invalid update commit");
    Ok(Some(Update { id: id.into(), count }))
}

fn prompt(current: &str, next: &Update) -> (Dialog, tokio::sync::oneshot::Receiver<Answer>) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let number = if next.count == 1 { "1 new commit".into() } else { format!("{} new commits", next.count) };
    let changes = format!("{}/compare/{current}...{}", env!("CARGO_PKG_REPOSITORY"), next.id);
    let dialog = Dialog {
        title: "A cutecord update is available!".into(),
        width: 480.,
        about: Some(format!("{number} on Kaiddd/cutecord · {} → {}", &current[..8], &next.id[..8])),
        blocks: vec![Block::Text(
            "Build and install this commit with Git and Rust? Your settings stay in place. The update takes effect the next time you open Discord.".into(),
        )],
        buttons: vec![
            ("Update Now".into(), Press::Answer(Arc::new(Mutex::new(Some(tx))), Answer::Yes)),
            ("Not now".into(), Press::Close),
            ("View changes".into(), Press::Open(changes)),
        ],
        ..Default::default()
    };
    (dialog, rx)
}

pub fn startup(app: &Arc<App>) {
    if !app.s().check_updates || app.updater.started.swap(true, Relaxed) {
        return;
    }
    let a = app.clone();
    app.rt.spawn(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        check(&a, true)
    });
}

pub fn check(app: &Arc<App>, automatic: bool) {
    if std::env::var_os("CUTECORD_SANDBOX").is_some() || automatic && !app.s().check_updates {
        return;
    }
    if app.updater.installed.load(Relaxed) {
        pop::send(app, Show::Toast("Update installed. Quit Discord from the tray and reopen it.".into()));
        return;
    }
    if app.updater.busy.swap(true, Relaxed) {
        if !automatic {
            pop::send(app, Show::Toast("An update check or build is already in progress.".into()))
        }
        return;
    }
    let a = app.clone();
    app.rt.spawn(async move {
        if !automatic {
            pop::send(&a, Show::Toast("Checking for updates…".into()))
        }
        let result = run(&a, automatic).await;
        a.updater.busy.store(false, Relaxed);
        if let Err(e) = result {
            if !automatic {
                pop::send(&a, Show::Sorry(e.to_string()))
            }
        }
    });
}

async fn run(app: &App, automatic: bool) -> Result<()> {
    let current = revision().context("No Git revision in this build. Rebuild from a Git clone.")?;
    let url = format!("https://api.github.com/repos/Kaiddd/cutecord/compare/{current}...main");
    let response = app.http.get(url).header("User-Agent", "cutecord").timeout(Duration::from_secs(15)).send().await.context("Could not reach GitHub")?;
    ensure!(response.status().is_success(), "GitHub could not compare this build ({})", response.status());
    let body = response.bytes().await.context("Could not read the update check")?;
    let Some(next) = compare(current, &serde_json::from_slice(&body)?)? else {
        if !automatic {
            pop::send(app, Show::Toast("No updates found!".into()))
        }
        return Ok(());
    };
    if automatic && !app.s().check_updates {
        return Ok(());
    }
    let (dialog, answer) = prompt(current, &next);
    pop::send(app, Show::Update(dialog));
    if !matches!(answer.await, Ok(Answer::Yes)) || automatic && !app.s().check_updates {
        return Ok(());
    }
    pop::send(app, Show::Toast("Building cutecord… This may take a few minutes.".into()));
    let built = tokio::task::spawn_blocking(move || apply(current, &next.id)).await;
    let message = match built {
        Ok(Ok(())) => {
            app.updater.installed.store(true, Relaxed);
            Show::Toast("Update installed! Quit Discord from the tray and reopen it.".into())
        }
        Ok(Err(e)) => Show::Sorry(e.to_string()),
        Err(_) => Show::Sorry("The update build stopped unexpectedly.".into()),
    };
    pop::send(app, message);
    Ok(())
}

// Build in a new directory next to the installed executable. Neither the user's checkout nor Discord's files are touched.
fn command(program: &str, dir: &Path) -> Command {
    let mut c = Command::new(program);
    c.current_dir(dir)
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never");
    for key in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY"] {
        c.env_remove(key);
    }
    c
}

fn git(dir: &Path, args: &[&str]) -> Result<()> {
    let status = command("git", dir)
        .args(["-c", "credential.helper=", "-c", "http.followRedirects=false"])
        .args(args)
        .status()
        .context("Could not start Git. Install Git for Windows to update.")?;
    ensure!(status.success(), "Git could not fetch or verify the update");
    Ok(())
}

fn checkout(dir: &Path, current: &str, next: &str) -> Result<()> {
    ensure!(valid(current) && valid(next) && current != next, "Invalid revision");
    // main may have moved while the dialog was open. Only build the exact revision the user approved.
    for (from, to) in [(current, next), (next, "refs/remotes/origin/main")] {
        git(dir, &["merge-base", "--is-ancestor", from, to])?;
    }
    git(dir, &["checkout", "--detach", "--quiet", next])
}

fn build(dir: &Path, current: &str, next: &str) -> Result<()> {
    git(dir, &["clone", "--quiet", "--no-checkout", "--single-branch", "--branch", "main", env!("CARGO_PKG_REPOSITORY"), "."])?;
    checkout(dir, current, next)?;
    let status = command("cargo", dir)
        .args(["build", "--release", "--locked", "--target-dir", "target"])
        .status()
        .context("Could not start Cargo. Install Rust to update.")?;
    ensure!(status.success(), "The update failed to build. Check your Rust toolchain and try again.");
    Ok(())
}

fn apply(current: &str, next: &str) -> Result<()> {
    let exe = install::program()?;
    ensure!(std::env::current_exe()? == exe, "Only installed copies of cutecord can update themselves.");
    stage(&exe, |dir| build(dir, current, next))
}

fn stage(exe: &Path, build: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let stamp = || -> Result<_> {
        let file = fs::metadata(exe)?;
        Ok((file.len(), file.modified()?))
    };
    let before = stamp()?;
    let dir = exe.with_file_name(format!("update-{:016x}", rand::random::<u64>()));
    fs::create_dir(&dir).context("Could not create the update directory")?;
    let result = build(&dir).and_then(|_| {
        let built = dir.join("target/release/cutecord.exe");
        ensure!(built.is_file() && built.metadata()?.len() > 0, "Build produced no executable");
        ensure!(stamp()? == before, "The installed copy changed during the update");
        install::replace(&built, exe).context("Could not replace the installed copy")
    });
    let _ = fs::remove_dir_all(dir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_fast_forward_can_prompt() {
        let (here, next) = ("a".repeat(40), "b".repeat(40));
        let mut reply = json!({"status":"ahead","base_commit":{"sha":here},"merge_base_commit":{"sha":here},
            "ahead_by":2,"behind_by":0,"commits":[{"sha":"c".repeat(40)},{"sha":next}]});
        assert_eq!(compare(&here, &reply).unwrap(), Some(Update { id: next.clone(), count: 2 }));
        for bad in ["--help", "../other", &here] {
            reply["commits"][1]["sha"] = bad.into();
            assert!(compare(&here, &reply).is_err());
        }
        reply["commits"][1]["sha"] = next.clone().into();
        assert!(compare(&next, &reply).is_err());
        for status in ["behind", "diverged", ""] {
            reply["status"] = status.into();
            assert!(compare(&here, &reply).is_err())
        }
        reply["status"] = "identical".into();
        assert!(compare(&here, &reply).unwrap().is_none())
    }

    #[tokio::test]
    async fn only_update_now_approves_a_build() {
        let mut settings = crate::settings::Settings::default();
        assert!(!settings.check_updates);
        settings.set_option("check_updates", true);
        assert!(settings.check_updates);
        let here = "a".repeat(40);
        let next = Update { id: "b".repeat(40), count: 1 };
        let (d, answer) = prompt(&here, &next);
        assert!(matches!(&d.buttons[1].1, Press::Close));
        assert!(matches!(&d.buttons[2].1, Press::Open(url) if url.ends_with(&next.id)));
        drop(d);
        assert!(answer.await.is_err());
        let (d, answer) = prompt(&here, &next);
        let Press::Answer(tx, choice) = &d.buttons[0].1 else { panic!() };
        tx.lock().unwrap().take().unwrap().send(*choice).unwrap();
        assert_eq!(answer.await.unwrap(), Answer::Yes);
        assert!(tx.lock().unwrap().is_none())
    }

    #[test]
    fn only_the_selected_commit_is_checked_out() {
        let dir = std::env::temp_dir().join(format!("cc-git-{:016x}", rand::random::<u64>()));
        fs::create_dir(&dir).unwrap();
        git(&dir, &["init", "--quiet", "--initial-branch=main"]).unwrap();
        let commit = || {
            git(
                &dir,
                &["-c", "user.name=Example", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-qm", "Test"],
            )
            .unwrap();
            fs::read_to_string(dir.join(".git/refs/heads/main")).unwrap().trim().to_string()
        };
        let (first, selected, latest) = (commit(), commit(), commit());
        git(&dir, &["update-ref", "refs/remotes/origin/main", &latest]).unwrap();
        assert!(checkout(&dir, &latest, &first).is_err());
        git(&dir, &["update-ref", "refs/remotes/origin/main", &first]).unwrap();
        assert!(checkout(&dir, &first, &selected).is_err());
        git(&dir, &["update-ref", "refs/remotes/origin/main", &latest]).unwrap();
        checkout(&dir, &first, &selected).unwrap();
        assert_eq!(fs::read_to_string(dir.join(".git/HEAD")).unwrap().trim(), selected);
        fs::remove_dir_all(dir).unwrap()
    }

    #[test]
    fn failed_builds_leave_the_installed_copy_alone() {
        let dir = std::env::temp_dir().join(format!("cc-stage-{:016x}", rand::random::<u64>()));
        fs::create_dir(&dir).unwrap();
        let exe = dir.join("stand-in");
        fs::write(&exe, b"old").unwrap();
        assert!(stage(&exe, |_| anyhow::bail!("interrupted")).is_err());
        assert!(stage(&exe, |_| Ok(())).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        let built = |dir: &Path| -> Result<()> {
            fs::create_dir_all(dir.join("target/release"))?;
            fs::write(dir.join("target/release/cutecord.exe"), b"new")?;
            Ok(())
        };
        assert!(stage(&exe, |dir| {
            fs::write(&exe, b"newer copy")?;
            built(dir)
        })
        .is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"newer copy");
        stage(&exe, built).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap()
    }
}
