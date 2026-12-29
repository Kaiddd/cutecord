//! Updates like Vencord's: the latest release on GitHub is downloaded and installed, and used from the next start of Discord.
//! A release only comes out when the version in Cargo.toml goes up (`.github/workflows/release.yml`), and only a higher one is installed.
use crate::{
    app::App,
    install,
    pop::{self, Answer, Block, Dialog, Press, Show},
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
}
impl Updater {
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

fn changes(tag: &str) -> Press {
    Press::Open(format!("https://github.com/{REPO}/releases/tag/{tag}"))
}
fn offer(u: &Update) -> (Dialog, tokio::sync::oneshot::Receiver<Answer>) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = Dialog {
        title: "A cutecord update is available!".into(),
        width: 440.,
        about: Some(format!("{} → {}", env!("CARGO_PKG_VERSION"), u.tag)),
        buttons: vec![
            ("Update Now".into(), Press::Answer(Arc::new(Mutex::new(Some(tx))), Answer::Yes)),
            ("Not now".into(), Press::Close),
            ("View changes".into(), changes(&u.tag)),
        ],
        ..Default::default()
    };
    (dialog, rx)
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

/// Once, a little after Discord opened, like Vencord.
pub fn startup(app: &Arc<App>) {
    if app.updater.started.swap(true, Relaxed) {
        return;
    }
    let a = app.clone();
    app.rt.spawn(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        check(&a, true)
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
    if !automatic || !app.s().auto_update {
        let (dialog, answer) = offer(&next);
        pop::send(app, Show::Update(dialog));
        if !matches!(answer.await, Ok(Answer::Yes)) {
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
        assert!(crate::settings::Settings::default().auto_update);
        let u = Update { tag: "2.0.0".into(), size: 1, sha256: String::new() };
        let (d, answer) = offer(&u);
        assert!(matches!(&d.buttons[1].1, Press::Close));
        assert!(matches!(&d.buttons[2].1, Press::Open(url) if url.ends_with("/tag/2.0.0")));
        drop(d);
        assert!(answer.await.is_err());
        let (d, answer) = offer(&u);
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
        assert_eq!(latest(repo, "9999.0.0", file).await.unwrap(), None)
    }
}
