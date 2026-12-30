//! Updates like Vencord's: if GitHub has a newer release, its commits are shown, and it's installed when the user says so (or right away with
//! "Automatically update"). It's used from the next start of Discord.
//! A release only comes out when the version in Cargo.toml goes up (`.github/workflows/release.yml`), and only a higher one is installed.
use crate::{
    app::App,
    install,
    pop::{self, Answer, Block, Commit, Dialog, Press, Show},
};
use anyhow::{ensure, Context, Result};
use ring::digest::{digest, SHA256};
use serde_json::Value;
use std::{
    fs,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc, Mutex,
    },
    time::Duration,
};

const REPO: &str = "Kaiddd/cutecord";
const FILE: &str = "cutecord.exe";

#[derive(Default)]
pub struct Updater {
    started: AtomicBool,
    busy: AtomicBool,
    installed: AtomicBool,
    /// The update is on the screen, and the user didn't want it.
    asked: AtomicBool,
    denied: AtomicBool,
}
/// How long after a look for updates the next one comes.
const AGAIN: Duration = Duration::from_secs(30 * 60);
impl Updater {
    /// The user sees the update, rather than a hint that there's one.
    pub fn shown(&self) {
        self.asked.store(true, Relaxed)
    }
    /// Discord was closed and starts again: whoever said no is asked again.
    pub fn closed(&self) {
        self.denied.store(false, Relaxed)
    }
    fn answered(&self, yes: bool) {
        // Without having seen it nobody said no.
        if self.asked.swap(false, Relaxed) && !yes {
            self.denied.store(true, Relaxed)
        }
    }
    /// Whether to look for updates without being told to.
    fn looks(&self) -> bool {
        !self.installed() && !self.denied.load(Relaxed)
    }
    /// Whether the next start is a newer cutecord.
    pub fn installed(&self) -> bool {
        self.installed.load(Relaxed)
    }
}

/// The commit this was built from.
pub fn revision() -> Option<&'static str> {
    option_env!("CUTECORD_REVISION").filter(|id| id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

type Version = [u64; 3];
fn version(tag: &str) -> Option<Version> {
    let l: Vec<u64> =
        tag.strip_prefix('v').unwrap_or(tag).split('.').map(|n| n.parse().ok().filter(|_| n.bytes().all(|b| b.is_ascii_digit()))).collect::<Option<_>>()?;
    l.try_into().ok()
}

#[derive(Debug, PartialEq)]
struct Update {
    tag: String,
    size: u64,
    sha256: String,
}

/// What a release has for this version, if it's newer.
fn newer(current: &str, release: &Value, file: &str) -> Result<Option<Update>> {
    let tag = release["tag_name"].as_str().context("Unexpected answer from GitHub")?;
    let (Some(now), Some(next)) = (version(current), version(tag)) else { anyhow::bail!("Unexpected version: {tag}") };
    if next <= now {
        return Ok(None);
    }
    let asset = release["assets"].as_array().and_then(|l| l.iter().find(|a| a["name"] == file)).with_context(|| format!("{tag} has no {file}"))?;
    let sha256 = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).filter(|d| d.len() == 64).context("The update has no checksum")?;
    Ok(Some(Update { tag: tag.into(), size: asset["size"].as_u64().context("The update has no size")?, sha256: sha256.to_lowercase() }))
}

async fn get(url: String, within: Duration) -> Result<Vec<u8>> {
    // Downloads are on another host, so unlike `App::http` this follows redirects.
    let http = reqwest::Client::builder().https_only(true).build()?;
    let r = http.get(url).header("User-Agent", "cutecord").timeout(within).send().await.context("Could not reach GitHub")?;
    ensure!(r.status().is_success(), "GitHub answered {}", r.status());
    Ok(r.bytes().await.context("The connection to GitHub broke off")?.into())
}
async fn latest(repo: &str, current: &str, file: &str) -> Result<Option<Update>> {
    let b = get(format!("https://api.github.com/repos/{repo}/releases/latest"), Duration::from_secs(15)).await?;
    newer(current, &serde_json::from_slice(&b)?, file)
}
async fn download(repo: &str, u: &Update, file: &str) -> Result<Vec<u8>> {
    let b = get(format!("https://github.com/{repo}/releases/download/{}/{file}", u.tag), Duration::from_secs(600)).await?;
    verify(u, &b)?;
    Ok(b)
}
fn verify(u: &Update, b: &[u8]) -> Result<()> {
    let sum: String = digest(&SHA256, b).as_ref().iter().map(|b| format!("{b:02x}")).collect();
    ensure!(b.len() as u64 == u.size && sum == u.sha256, "The download is damaged");
    Ok(())
}

/// The running program can only be renamed. Its old copy goes away with the next update.
fn put(b: &[u8], exe: &Path) -> Result<()> {
    let new = exe.with_extension("new");
    install::clean(exe.parent().context("no folder")?);
    let r = fs::write(&new, b).context("Could not save the update").and_then(|_| install::replace(&new, exe));
    if r.is_err() {
        let _ = fs::remove_file(new);
    }
    r
}

/// What's new since this version, oldest first like in Vencord.
fn commits(compared: &Value) -> Vec<Commit> {
    let of = |c: &Value| {
        let id = c["sha"].as_str().filter(|id| id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let name = c["commit"]["message"].as_str()?.lines().next()?;
        let author = c["author"]["login"].as_str().or(c["commit"]["author"]["name"].as_str()).unwrap_or("Unknown Author");
        Some(Commit { hash: id[..7].into(), text: format!("{name} - {author}"), url: format!("https://github.com/{REPO}/commit/{id}") })
    };
    compared["commits"].as_array().into_iter().flatten().filter_map(of).collect()
}
async fn since(repo: &str, current: &str, tag: &str) -> Result<Vec<Commit>> {
    let b = get(format!("https://api.github.com/repos/{repo}/compare/{current}...{tag}"), Duration::from_secs(15)).await?;
    Ok(commits(&serde_json::from_slice(&b)?))
}

fn offer(u: &Update, new: Vec<Commit>) -> (Dialog, tokio::sync::oneshot::Receiver<Answer>) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = Dialog {
        title: "A cutecord update is available!".into(),
        width: 560.,
        about: Some(format!("{} → {}", env!("CARGO_PKG_VERSION"), u.tag)),
        // Without them there's still the release.
        blocks: if new.is_empty() { vec![] } else { vec![Block::Commits(new)] },
        buttons: vec![
            ("Update Now".into(), Press::Answer(Arc::new(Mutex::new(Some(tx))), Answer::Yes)),
            ("Not now".into(), Press::Close),
            ("View release".into(), Press::Open(format!("https://github.com/{REPO}/releases/tag/{}", u.tag))),
        ],
        ..Default::default()
    };
    (dialog, rx)
}
#[cfg(test)]
pub fn example(n: usize) -> (Dialog, tokio::sync::oneshot::Receiver<Answer>) {
    let l: Vec<_> = (0..n)
        .map(|i| {
            let name = if i == 1 {
                "A name that's much longer than the dialog is wide, so that it has to end in dots somewhere before the edge"
            } else {
                "Fix something"
            };
            serde_json::json!({ "sha": format!("{i:040x}"), "commit": { "message": format!("{name}\n\nMore about it") }, "author": { "login": "ann" } })
        })
        .collect();
    offer(&Update { tag: "9.0.0".into(), size: 1, sha256: String::new() }, commits(&serde_json::json!({ "commits": l })))
}
fn done() -> Dialog {
    Dialog {
        title: "cutecord has been updated!".into(),
        width: 440.,
        blocks: vec![Block::Text("The new version is used once Discord restarts.".into())],
        buttons: vec![
            ("Restart now".into(), Press::Restart),
            ("Later!".into(), Press::Close),
            ("View changes".into(), Press::Open(format!("https://github.com/{REPO}/releases/latest"))),
        ],
        ..Default::default()
    }
}

/// A little after Discord opened, like Vencord, and then every half hour until there's an update that the user doesn't want.
pub fn startup(app: &Arc<App>) {
    if app.updater.started.swap(true, Relaxed) {
        return;
    }
    let a = app.clone();
    app.rt.spawn(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        loop {
            if a.updater.looks() {
                check(&a, true)
            }
            tokio::time::sleep(AGAIN).await
        }
    });
}

pub fn check(app: &Arc<App>, automatic: bool) {
    if std::env::var_os("CUTECORD_SANDBOX").is_some() {
        return;
    }
    if app.updater.installed() {
        pop::send(app, Show::Update(done()));
        return;
    }
    if app.updater.busy.swap(true, Relaxed) {
        if !automatic {
            pop::send(app, Show::Toast("Already checking for updates.".into()))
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
            eprintln!("update: {e:#}");
            if !automatic {
                pop::send(&a, Show::Sorry(e.to_string()))
            }
        }
    });
}

async fn run(app: &App, automatic: bool) -> Result<()> {
    let exe = install::program()?;
    if std::env::current_exe()? != exe {
        // Somebody's own build, started from where it was built.
        ensure!(automatic, "Only an installed cutecord can update itself.");
        return Ok(());
    }
    let Some(next) = latest(REPO, env!("CARGO_PKG_VERSION"), FILE).await? else {
        if !automatic {
            pop::send(app, Show::Toast("No updates found!".into()))
        }
        return Ok(());
    };
    if !automatic || !app.s().update_without_asking {
        let new = since(REPO, env!("CARGO_PKG_VERSION"), &next.tag).await.unwrap_or_else(|e| {
            eprintln!("the update's commits: {e:#}");
            vec![]
        });
        let (dialog, answer) = offer(&next, new);
        app.updater.asked.store(false, Relaxed);
        pop::send(app, Show::Update(dialog));
        let yes = matches!(answer.await, Ok(Answer::Yes));
        app.updater.answered(yes);
        if !yes {
            return Ok(());
        }
        pop::send(app, Show::Toast("Updating cutecord…".into()));
    }
    let b = download(REPO, &next, FILE).await?;
    tokio::task::spawn_blocking(move || put(&b, &exe)).await??;
    eprintln!("updated to {}", next.tag);
    app.updater.installed.store(true, Relaxed);
    pop::send(app, Show::Update(done()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_higher_version_is_an_update() {
        let sum = "AB".repeat(32);
        let release = |tag: &str| json!({ "tag_name": tag, "assets": [{ "name": "other" }, { "name": FILE, "size": 3, "digest": format!("sha256:{sum}") }] });
        let newer = |tag| newer("1.9.0", &release(tag), FILE);
        for tag in ["1.10.0", "2.0.0", "v1.9.1"] {
            assert_eq!(newer(tag).unwrap(), Some(Update { tag: tag.into(), size: 3, sha256: sum.to_lowercase() }))
        }
        for tag in ["1.9.0", "1.8.99", "0.10.0"] {
            assert_eq!(newer(tag).unwrap(), None)
        }
        for tag in ["devbuild", "2.0", "2.0.0.0", "2.0.0-beta", "2.+1.0", "../2.0.0", ""] {
            assert!(newer(tag).is_err(), "{tag}")
        }
        let mut r = release("2.0.0");
        r["assets"][1]["digest"] = Value::Null;
        assert!(super::newer("1.9.0", &r, FILE).is_err());
        r["assets"] = json!([]);
        assert!(super::newer("1.9.0", &r, FILE).is_err());
        assert!(super::newer("1.9.0", &json!({ "message": "Not Found" }), FILE).is_err());
        assert!(version(env!("CARGO_PKG_VERSION")).is_some())
    }

    #[test]
    fn commits_have_a_name_and_a_link() {
        let id = "0123456789abcdef0123456789abcdef01234567";
        let l = commits(&json!({ "commits": [
            { "sha": id, "commit": { "message": "Fix it\n\nWhy", "author": { "name": "Ann" } }, "author": { "login": "ann" } },
            { "sha": id, "commit": { "message": "Again", "author": { "name": "Ann" } }, "author": null },
            { "sha": "../../x", "commit": { "message": "Bad" } }
        ] }));
        assert_eq!(l.iter().map(|c| (&*c.hash, &*c.text)).collect::<Vec<_>>(), [("0123456", "Fix it - ann"), ("0123456", "Again - Ann")]);
        assert_eq!(l[0].url, format!("https://github.com/Kaiddd/cutecord/commit/{id}"));
        assert!(commits(&json!({ "message": "Not Found" })).is_empty())
    }

    #[test]
    fn no_means_no_until_discord_is_closed() {
        let u = Updater::default();
        assert!(u.looks());
        // There was something else on the screen, so nobody was asked.
        u.answered(false);
        assert!(u.looks());
        u.shown();
        u.answered(true);
        assert!(u.looks());
        u.shown();
        u.answered(false);
        assert!(!u.looks());
        u.closed();
        assert!(u.looks());
        u.installed.store(true, Relaxed);
        assert!(!u.looks())
    }

    #[test]
    fn a_damaged_download_is_refused() {
        let u = Update { tag: "2.0.0".into(), size: 3, sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into() };
        assert!(verify(&u, b"abc").is_ok());
        assert!(verify(&u, b"abd").is_err() && verify(&u, b"").is_err());
        assert!(verify(&Update { size: 4, ..u }, b"abc").is_err())
    }

    #[test]
    fn a_running_program_is_replaced() {
        let dir = std::env::temp_dir().join(format!("cc-update-{:016x}", rand::random::<u64>()));
        fs::create_dir(&dir).unwrap();
        let exe = dir.join(FILE);
        fs::copy(std::env::var_os("ComSpec").unwrap(), &exe).unwrap();
        let mut running =
            std::process::Command::new(&exe).args(["/c", "pause"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        put(b"new", &exe).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        drop(running.stdin.take());
        let _ = running.kill();
        running.wait().unwrap();
        // The old copy is gone after the next one.
        put(b"newer", &exe).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"newer");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap()
    }

    #[tokio::test]
    async fn nothing_but_update_now_is_a_yes() {
        assert!(!crate::settings::Settings::default().update_without_asking);
        // What 1.0.1 may have saved without being asked to.
        assert!(!toml::from_str::<crate::settings::Settings>("auto_update = true").unwrap().update_without_asking);
        let u = Update { tag: "2.0.0".into(), size: 1, sha256: String::new() };
        let (d, answer) = offer(&u, vec![]);
        assert!(d.blocks.is_empty() && matches!(&d.buttons[1].1, Press::Close));
        assert!(matches!(&d.buttons[2].1, Press::Open(url) if url.ends_with("/tag/2.0.0")));
        drop(d);
        assert!(answer.await.is_err());
        let (d, answer) = offer(&u, vec![]);
        let Press::Answer(tx, choice) = &d.buttons[0].1 else { panic!() };
        tx.lock().unwrap().take().unwrap().send(*choice).unwrap();
        assert_eq!(answer.await.unwrap(), Answer::Yes)
    }

    /// Asks GitHub: `CUTECORD_TEST_UPDATE="owner/repo file" cargo test`.
    #[tokio::test]
    async fn a_real_release_downloads() {
        let Ok(t) = std::env::var("CUTECORD_TEST_UPDATE") else { return };
        let (repo, file) = t.split_once(' ').unwrap();
        let u = latest(repo, "0.0.1", file).await.unwrap().unwrap();
        println!("{u:?}");
        assert_eq!(download(repo, &u, file).await.unwrap().len() as u64, u.size);
        assert_eq!(latest(repo, "9999.0.0", file).await.unwrap(), None);
        if repo == REPO {
            let l = since(repo, "1.0.0", "1.0.1").await.unwrap();
            assert_eq!(
                l.iter().map(|c| &*c.text).collect::<Vec<_>>(),
                ["Credit BSTaipan for OverrideForumDefaults and UnsuppressEmbeds - Kaiddd", "1.0.1 - Kaiddd"]
            )
        }
    }
}
