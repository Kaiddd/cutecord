#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod codec;
mod install;
mod launch;
mod page;
mod plugins;
mod proxy;
mod scan;
mod settings;
mod sidebar;
mod state;
mod ui;
mod volume;
mod win;

use anyhow::{bail, Context, Result};
use std::sync::atomic::Ordering;
use std::{path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};

/// The Discord folder and the version folder it will start next.
fn find_client(root: &Path) -> Result<PathBuf> {
    let exe = |v: &str| root.join(format!("phoenix-{v}")).join("Discord.exe");
    if let Ok(t) = std::fs::read_to_string(root.join("install-state").join("phoenix.toml")) {
        if let Some(v) = t.parse::<toml::Table>().ok().and_then(|t| t.get("next")?.as_str().map(str::to_string)) { if exe(&v).is_file() { return Ok(exe(&v)) } }
    }
    let mut v: Vec<(Vec<u64>, PathBuf)> = std::fs::read_dir(root).with_context(|| format!("no Discord at {}", root.display()))?.flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.strip_prefix("phoenix-")?.split('.').map(|n| n.parse().unwrap_or(0)).collect(), e.path().join("Discord.exe"))))
        .filter(|(_, p): &(_, PathBuf)| p.is_file()).collect();
    v.sort();
    v.pop().map(|v| v.1).context("this Discord install has no native (Phoenix) client")
}

/// What was found in this Discord version, for the Patch Helper page: what, and how many or why not.
pub type Report = Vec<(String, std::result::Result<usize, String>)>;

fn patches(exe: &Path, s: &settings::Settings, sandbox: bool) -> Result<(Vec<scan::Patch>, Option<sidebar::Extension>, Report)> {
    let pe = scan::Pe::open(exe)?;
    let mut p = vec![pe.endpoint_override_patch()?];
    let mut report: Report = vec![("Connection".into(), Ok(1))];
    // Everything else is optional: if an update moved it, the rest still works.
    let section = match sidebar::find(&pe) {
        Ok(x) => { report.push(("Settings section".into(), Ok(x.changes()))); Some(x) }
        Err(e) => { eprintln!("skipped: {e:#}"); report.push(("Settings section".into(), Err(format!("{e:#}")))); None }
    };
    let mut add = |id: &str, r: &dyn Fn() -> Result<Vec<scan::Patch>>| if s.plugins.get(id) == Some(true) {
        let name = settings::PLUGINS.iter().find(|p| p.0 == id).map_or(id, |p| p.1).to_string();
        match r() { Ok(x) => { report.push((name, Ok(x.len()))); p.extend(x) } Err(e) => { eprintln!("skipped: {e:#}"); report.push((name, Err(format!("{e:#}")))) } }
    };
    add("volume_booster", &|| pe.volume_patches());
    add("disable_call_idle", &|| pe.call_idle_patch());
    add("no_track", &|| pe.crash_report_patches());
    add("loading_quotes", &|| pe.loading_line_patches(&s.loading_quotes));
    if sandbox { p.extend(pe.sandbox_patches()?) }
    Ok((p, section, report))
}

/// The module that decodes video, and what to change in it.
fn video_module(exe: &Path) -> Result<(String, Vec<scan::Patch>)> {
    for f in std::fs::read_dir(exe.parent().context("no folder")?)?.flatten() {
        let p = f.path();
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")) { continue }
        if let Ok(x) = scan::Pe::open(&p).and_then(|pe| pe.video_decoder_patches()) { return Ok((f.file_name().to_string_lossy().into(), x)) }
    }
    bail!("DisableHardwareAcceleration: no video module found")
}

fn run(root: PathBuf, args: Vec<String>) -> Result<()> {
    let sandbox = std::env::var_os("CUTECORD_SANDBOX").is_some();
    if !sandbox {
        let running = win::processes_under(&root);
        if !running.is_empty() {
            if !win::ask("Discord is already running without cutecord. Restart it now?\n\nThis ends any call you're in.") { return Ok(()) }
            running.iter().for_each(|p| win::kill(*p));
            std::thread::sleep(Duration::from_millis(800));
        }
    }
    let rt = tokio::runtime::Runtime::new()?;
    let listener = rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))?;
    let _rt = rt.enter();
    let app = proxy::App::new(settings::Settings::load(), listener.local_addr()?.port())?;
    let base = format!("127.0.0.1:{}/{}", app.port, app.key);
    let router = proxy::router(Arc::clone(&app));
    rt.spawn(async move { axum::serve(listener, router).await });
    let env = vec![("LIBDISCORD_API_BASE".to_string(), format!("http://{base}/api/v9")), ("LIBDISCORD_GATEWAY_URL".into(), format!("ws://{base}/gw"))];

    let mut args = args;
    loop {
        let exe = find_client(&root)?;
        let s = app.settings.read().unwrap().clone();
        let t = Instant::now();
        if let Ok(n) = scan::Pe::open(&exe).and_then(|p| p.rollout_experiments()) { *app.rollout.write().unwrap() = n }
        let (p, section, mut report) = patches(&exe, &s, sandbox)?;
        eprintln!("{} patches found in {:?}", p.len(), t.elapsed());
        let video = s.plugins.disable_hardware_acceleration.then(|| video_module(&exe));
        if let Some(v) = &video { report.push(("DisableHardwareAcceleration".into(), match v { Ok(v) => Ok(v.1.len()), Err(e) => Err(format!("{e:#}")) })) }
        *app.report.write().unwrap() = (exe.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().replace("phoenix-", "")).unwrap_or_default(), report);
        let mut child = launch::start(&exe, &args, &env, &p, section.as_ref())?;
        eprintln!("Discord started (pid {})", child.id());
        app.pid.store(child.id(), Ordering::Relaxed);
        match video { Some(Ok((dll, p))) => launch::patch_module(child.id(), dll, p), Some(Err(e)) => eprintln!("skipped: {e:#}"), None => {} }
        ui::start(app.clone(), child.id());
        let code = loop {
            if let Some(c) = child.try_wait()? { break c }
            if app.restart.swap(false, Ordering::Relaxed) { let _ = child.kill(); break child.wait()? }
            std::thread::sleep(Duration::from_millis(200));
        };
        app.pid.store(0, Ordering::Relaxed);
        eprintln!("Discord exited: {code}");
        // After an update (or "restart Discord") the client starts itself again, without cutecord.
        // Catch that instance and start it properly.
        let end = Instant::now() + Duration::from_secs(15);
        let again = loop {
            if let Some(p) = win::processes_under(&root).first().copied() { break Some(p) }
            if Instant::now() > end || sandbox { break None }
            std::thread::sleep(Duration::from_millis(250));
        };
        let Some(pid) = again else { return Ok(()) };
        win::kill(pid);
        std::thread::sleep(Duration::from_millis(800));
        args.clear();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = std::env::var_os("CUTECORD_DISCORD").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Discord"));
    win::attach_console();
    let r = match args.first().map(String::as_str) {
        Some("check") => find_client(&root).and_then(|e| {
            let s = settings::Settings { plugins: settings::Plugins { no_track: true, loading_quotes: true, experiments: true, ..Default::default() }, ..Default::default() };
            let (p, _, report) = patches(&e, &s, false)?;
            println!("{}", e.display());
            for (what, r) in &report { match r { Ok(n) => println!("  {what}: {n}"), Err(e) => println!("  {what}: missing ({e})") } }
            match video_module(&e) { Ok((n, p)) => println!("  video decoders: {} in {n}", p.len()), Err(e) => println!("  {e:#}") }
            println!("  rollout experiments: {}", scan::Pe::open(&e)?.rollout_experiments().unwrap_or_default().join(", "));
            if p.len() < 3 || report.iter().any(|r| r.1.is_err()) { bail!("some patches are missing") }
            Ok(())
        }),
        Some("install") => install::install(),
        Some("uninstall") => install::uninstall(),
        _ => run(root, args),
    };
    if let Err(e) = r {
        eprintln!("{e:#}");
        if std::env::var_os("CUTECORD_SANDBOX").is_none() { win::error(&format!("{e:#}")) }
        std::process::exit(1);
    }
}
