#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod app;
mod author;
mod authors;
mod autostart;
mod cave;
mod chatbar;
mod clicks;
mod colors;
mod copyfile;
mod crashes;
mod dimmed;
mod draw;
mod embeds;
mod fakes;
mod favorites;
mod folded;
mod gif;
mod gradient;
mod grey;
mod input;
#[allow(dead_code)]
mod inside;
mod install;
mod kept;
mod launch;
mod link;
mod logged;
mod markdown;
mod notify;
mod pace;
mod page;
mod plugins;
mod pop;
mod rawbar;
mod reacted;
mod relations;
mod reply;
mod room;
mod safe;
mod scan;
mod server;
mod servers;
mod settings;
mod shapes;
mod shown;
mod sidebar;
mod since;
mod sized;
mod spotify;
mod state;
mod stored;
mod tools;
mod translate;
mod ui;
mod update;
mod voice;
mod volume;
mod wholefile;
mod win;

use anyhow::{bail, Context, Result};
use std::sync::atomic::Ordering;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

/// The Discord folder and the version folder it will start next.
fn find_client(root: &Path) -> Result<PathBuf> {
    let exe = |v: &str| root.join(format!("phoenix-{v}")).join("Discord.exe");
    if let Ok(t) = std::fs::read_to_string(root.join("install-state").join("phoenix.toml")) {
        if let Some(v) = t.parse::<toml::Table>().ok().and_then(|t| t.get("next")?.as_str().map(str::to_string)) {
            if exe(&v).is_file() {
                return Ok(exe(&v));
            }
        }
    }
    let mut v: Vec<(Vec<u64>, PathBuf)> = std::fs::read_dir(root)
        .with_context(|| format!("no Discord at {}", root.display()))?
        .flatten()
        .filter_map(|e| {
            Some((e.file_name().to_str()?.strip_prefix("phoenix-")?.split('.').map(|n| n.parse().unwrap_or(0)).collect(), e.path().join("Discord.exe")))
        })
        .filter(|(_, p): &(_, PathBuf)| p.is_file())
        .collect();
    v.sort();
    v.pop().map(|v| v.1).context("this Discord install has no native (Phoenix) client")
}

/// What was found in this Discord version, for the Patch Helper page: what, and how many or why not.
pub type Report = Vec<(String, std::result::Result<usize, String>)>;

fn patches(
    pe: &scan::Pe,
    s: &settings::Settings,
    sandbox: bool,
) -> Result<(
    Vec<scan::Patch>,
    Option<sidebar::Extension>,
    Option<room::Room>,
    Option<cave::Cave>,
    Option<(sidebar::Extension, Option<usize>)>,
    Vec<scan::Patch>,
    Report,
)> {
    // Everything that doesn't need the others is looked for at the same time.
    std::thread::scope(|sc| {
        let mut report = Report::new();
        let (link, section, room) = (
            sc.spawn(|| if safe::allowed() { link::find(pe) } else { Err(anyhow::anyhow!(safe::WHY)) }),
            sc.spawn(|| sidebar::find(pe)),
            sc.spawn(|| room::find(pe)),
        );
        let single = sc.spawn(|| singles(pe, s));
        let phones = sc.spawn(|| if safe::allowed() { pe.phone_patches(s.plugins.color_sighted) } else { Err(anyhow::anyhow!(safe::WHY)) });
        // Everything that needs to know what's going on in Discord goes through this.
        let link = match done(link) {
            Ok(x) => {
                report.push(("Connection".into(), Ok(x.0.changes())));
                Some(x)
            }
            Err(e) => {
                eprintln!("skipped: {e:#}");
                report.push(("Connection".into(), Err(format!("{e:#}"))));
                None
            }
        };
        // Everything else is optional: if an update moved it, the rest still works.
        let section = match done(section) {
            Ok(x) => {
                report.push(("Settings section".into(), Ok(x.changes())));
                Some(x)
            }
            Err(e) => {
                eprintln!("skipped: {e:#}");
                report.push(("Settings section".into(), Err(format!("{e:#}"))));
                None
            }
        };
        let room = match done(room) {
            Ok(x) => {
                report.push(("Context menus".into(), Ok(x.changes())));
                Some(x)
            }
            Err(e) => {
                eprintln!("skipped: {e:#}");
                report.push(("Context menus".into(), Err(format!("{e:#}"))));
                None
            }
        };
        let mut cave = cave::Cave::default();
        let tools = cave.tools(pe);
        for (what, find) in [
            ("Icons next to names", cave::Cave::names as fn(&mut cave::Cave, &scan::Pe) -> Result<()>),
            ("Channel rows", cave::Cave::text_rows),
            ("Ends of channel rows", cave::Cave::dots),
        ] {
            let before = cave.changes();
            report.push((
                what.into(),
                match &tools {
                    Ok(()) => find(&mut cave, pe).map(|_| cave.changes() - before).map_err(|e| format!("{e:#}")),
                    Err(e) => Err(format!("{e:#}")),
                },
            ));
            if let Some((_, Err(e))) = report.last() {
                eprintln!("skipped: {e}")
            }
        }
        // Not seen working in a client yet.
        for (what, find) in [
            ("PlatformIndicators' icons", cave::Cave::own_icons as fn(&mut cave::Cave, &scan::Pe) -> Result<()>),
            ("Typing dots in text channels", cave::Cave::text_dots),
            ("Muted look of voice channels", cave::Cave::looks),
            ("Icons in messages", cave::Cave::messages),
            ("Icons in direct messages", cave::Cave::dms),
            ("Icons on profiles", cave::Cave::profiles),
            ("PlatformIndicators as badges", cave::Cave::badges),
            ("PlatformIndicators over the user panel", cave::Cave::account),
            ("Icons on small profiles", cave::Cave::small_profiles),
            ("PlatformIndicators on embeds of profiles", cave::Cave::embeds),
            ("Texts of icons", cave::Cave::tips),
            ("Avatars of who is typing", cave::Cave::avatars),
            ("Avatars that are cut out where they overlap", cave::Cave::stacks),
            ("MemberCount on servers' tooltips", cave::Cave::servers),
            ("MemberCount above the list of members", cave::Cave::members),
            ("UserVoiceShow's tooltip", cave::Cave::rich),
            ("CallTimer on cards in voice channels", cave::Cave::times),
            ("ViewIcons on profiles", cave::Cave::pictures),
            ("ViewIcons in direct messages", cave::Cave::open_pictures),
            ("CallTimer in the voice panel", cave::Cave::panel),
            ("UserVoiceShow's colours", cave::Cave::colours),
            ("UserVoiceShow in the list of friends", cave::Cave::friends),
            ("UserVoiceShow's channel as a mention", cave::Cave::mentions),
            ("SortFriendRequests' dates before the buttons", cave::Cave::dates),
            ("Pages of voice channels that can't be joined", cave::Cave::openings),
            ("No chat button on voice channels that can't be joined", cave::Cave::chats),
            ("UserVoiceShow's double click", cave::Cave::joining),
            ("UserVoiceShow's double click for calls", cave::Cave::joining_calls),
            ("Opening profiles", cave::Cave::profile_links),
            ("Opening small profiles", cave::Cave::profile_popouts),
            ("Opening conversations", cave::Cave::conversations),
            ("Header of hidden channels", cave::Cave::header),
            ("KeepCurrentChannel on the page of friends", cave::Cave::home),
            ("KeepCurrentChannel in the favorites", cave::Cave::favorites),
            ("Member list of hidden channels", cave::Cave::bare),
        ] {
            let r = if !safe::allowed() { Err(safe::WHY.into()) } else { find(&mut cave, pe).map(|_| 1).map_err(|e| format!("{e:#}")) };
            if let Err(e) = &r {
                eprintln!("skipped: {e}")
            }
            report.push((what.into(), r));
        }
        let cave = (cave.changes() > 0).then_some(cave);
        let (mut p, more) = single.join().unwrap();
        report.extend(more);
        // Can be switched while Discord runs.
        let phones = done(phones);
        report.push((
            "PlatformIndicators' phones on avatars".into(),
            phones.as_ref().map(Vec::len).map_err(|e| {
                eprintln!("skipped: {e:#}");
                format!("{e:#}")
            }),
        ));
        // Only a test client talks to anything but Discord.
        if sandbox {
            p.push(pe.endpoint_override_patch()?);
            p.extend(pe.sandbox_patches()?)
        }
        Ok((p, section, room, cave, link, phones.unwrap_or_default(), report))
    })
}

/// Plugins that only change a few bytes.
fn singles(pe: &scan::Pe, s: &settings::Settings) -> (Vec<scan::Patch>, Report) {
    let (mut p, mut report) = (vec![], Report::new());
    let mut add = |id: &str, r: &dyn Fn() -> Result<Vec<scan::Patch>>| {
        if s.plugins.get(id) == Some(true) {
            let name = settings::info(id).map_or(id, |p| p.name).to_string();
            match r() {
                Ok(x) => {
                    match report.last_mut() {
                        Some((n, Ok(c))) if *n == name => *c += x.len(),
                        _ => report.push((name, Ok(x.len()))),
                    }
                    p.extend(x)
                }
                Err(e) => {
                    eprintln!("skipped: {e:#}");
                    report.push((name, Err(format!("{e:#}"))))
                }
            }
        }
    };
    add("volume_booster", &|| pe.volume_patches(s.volume_multiplier));
    if s.fake_nitro_stream_quality {
        add("fake_nitro", &|| pe.stream_patches().map(|[all, _]| all))
    }
    add("disable_call_idle", &|| pe.call_idle_patch());
    add("spotify_crack", &|| if safe::allowed() { spotify::listen_along(pe) } else { bail!(safe::WHY) });
    if s.no_spotify_auto_pause {
        add("spotify_crack", &|| if safe::allowed() { spotify::auto_pause(pe) } else { bail!(safe::WHY) })
    }
    if s.keep_spotify_activity_on_idle {
        add("spotify_crack", &|| if safe::allowed() { spotify::keep_activity(pe) } else { bail!(safe::WHY) })
    }
    add("no_unblock_to_jump", &|| pe.unblock_to_jump_patch());
    add("no_f1", &|| pe.f1_patch());
    add("permission_free_will", &|| pe.permission_patches(s.free_will_lockout, s.free_will_onboarding));
    add("force_owner_crown", &|| pe.crown_patch());
    add("message_logger", &|| if safe::allowed() { kept::stays(pe) } else { bail!(safe::WHY) });
    if s.show_timeouts {
        add("show_hidden_things", &|| pe.timeout_patch())
    }
    if s.show_invites_paused {
        add("show_hidden_things", &|| pe.invites_paused_patch())
    }
    if s.show_mod_view {
        add("show_hidden_things", &|| pe.mod_view_patch());
        add("show_hidden_things", &|| pe.own_mod_view_patch())
    }
    add("color_sighted", &|| pe.status_patches());
    add("no_onboarding_delay", &|| pe.onboarding_patch());
    add("no_track", &|| pe.crash_report_patches());
    add("loading_quotes", &|| pe.loading_line_patches(&s.loading_quotes, s.loading_preset_quotes, s.loading_discord_quotes, s.loading_event_quotes));
    (p, report)
}

/// One that breaks on something unexpected is only missing, like one that finds nothing.
fn done<T>(h: std::thread::ScopedJoinHandle<Result<T>>) -> Result<T> {
    h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("broke while looking")))
}

/// Runs these at the same time.
fn together<T: Send>(pe: &scan::Pe, find: &[Option<fn(&scan::Pe) -> Result<T>>]) -> Vec<Option<Result<T>>> {
    std::thread::scope(|sc| {
        let hs: Vec<_> = find.iter().map(|f| f.map(|f| sc.spawn(move || f(pe)))).collect();
        hs.into_iter().map(|h| h.map(done)).collect()
    })
}

/// The module that plays calls and decodes video, with what `DisableHardwareAcceleration` changes in it.
fn media_module(exe: &Path) -> Result<(String, scan::Pe, Vec<scan::Patch>)> {
    for f in std::fs::read_dir(exe.parent().context("no folder")?)?.flatten() {
        let p = f.path();
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")) {
            continue;
        }
        if let Ok((pe, x)) = scan::Pe::open(&p).and_then(|pe| {
            let x = pe.video_decoder_patches()?;
            Ok((pe, x))
        }) {
            return Ok((f.file_name().to_string_lossy().into(), pe, x));
        }
    }
    bail!("no media module found")
}

/// What to change in that module, for the plugins that are on.
fn media(exe: &Path, software: bool, louder: bool) -> (Option<(String, Vec<scan::Patch>)>, Report) {
    if !software && !louder {
        return (None, vec![]);
    }
    let m = media_module(exe).map_err(|e| format!("{e:#}"));
    let (mut p, mut report) = (vec![], Report::new());
    let mut add = |on: bool, name: &str, r: std::result::Result<Vec<scan::Patch>, String>| {
        if on {
            report.push((
                name.into(),
                r.as_ref().map(Vec::len).map_err(|e| {
                    eprintln!("skipped: {name}: {e}");
                    e.clone()
                }),
            ));
            p.extend(r.unwrap_or_default());
        }
    };
    add(software, "DisableHardwareAcceleration", m.as_ref().map(|m| m.2.clone()).map_err(Clone::clone));
    add(louder, "VolumeBooster (above 200% in calls)", m.as_ref().map_err(Clone::clone).and_then(|m| m.1.loudness_patches().map_err(|e| format!("{e:#}"))));
    (m.ok().filter(|_| !p.is_empty()).map(|m| (m.0, p)), report)
}

/// Everything found in one Discord version. Looking takes a second, so it's kept until Discord, cutecord or a setting it depends on changes.
#[derive(serde::Serialize, serde::Deserialize)]
struct Found {
    key: String,
    patches: Vec<scan::Patch>,
    section: Option<sidebar::Extension>,
    room: Option<room::Room>,
    cave: Option<cave::Cave>,
    link: Option<(sidebar::Extension, Option<usize>)>,
    report: Report,
    rollout: Vec<String>,
    recorder: Option<String>,
    /// Where Discord's font files are in the program, and how long.
    fonts: Vec<(usize, usize)>,
    favorites: Option<sidebar::Extension>,
    voice: Option<sidebar::Extension>,
    reacted: Option<sidebar::Extension>,
    logged: Option<sidebar::Extension>,
    kept: Option<sidebar::Extension>,
    dimmed: Option<sidebar::Extension>,
    shown: Option<sidebar::Extension>,
    folded: Option<sidebar::Extension>,
    grey: Option<sidebar::Extension>,
    embeds: Option<sidebar::Extension>,
    colors: Option<sidebar::Extension>,
    author: Option<sidebar::Extension>,
    copy: Option<sidebar::Extension>,
    whole: Option<sidebar::Extension>,
    reply: Option<sidebar::Extension>,
    since: Option<sidebar::Extension>,
    sized: Option<sidebar::Extension>,
    fakes: Option<sidebar::Extension>,
    clicks: Option<sidebar::Extension>,
    raw: Option<sidebar::Extension>,
    input: Option<sidebar::Extension>,
    chat: Option<sidebar::Extension>,
    /// Makes a Nitro that's only pretended count for nothing in streams.
    stream: Vec<scan::Patch>,
    /// PlatformIndicators' phones on avatars.
    phones: Vec<scan::Patch>,
    /// What to change in the module that plays calls and decodes video, and its name.
    media: Option<(String, Vec<scan::Patch>)>,
}

fn found(exe: &Path, s: &settings::Settings, sandbox: bool) -> Result<Found> {
    safe::starting(exe);
    let stamp = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()));
    let key = format!(
        "{exe:?} {:?} {:?} {sandbox} {:?} {} {}",
        stamp(exe),
        install::program().ok().filter(|p| p.is_file()).or_else(|| std::env::current_exe().ok()).and_then(|p| stamp(&p)),
        s.plugins,
        s.at_start(),
        safe::allowed()
    );
    let file = settings::dir().join("found.json");
    if let Some(f) = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Found>(&b).ok()) {
        if f.key == key {
            return Ok(f);
        }
    }
    let pe = scan::Pe::open(exe)?;
    type Find = fn(&scan::Pe) -> Result<sidebar::Extension>;
    // What's in the bar over messages is for these, and a double click has to find its button there.
    let (bar, bar_for) = (
        s.plugins.view_raw || s.plugins.message_logger || s.plugins.message_click_actions || s.plugins.translate,
        if s.plugins.view_raw {
            "ViewRaw"
        } else if s.plugins.message_logger {
            "MessageLogger"
        } else if s.plugins.translate {
            "Translate"
        } else {
            "MessageClickActions"
        },
    );
    let new = |find: Find| if safe::allowed() { find } else { |_: &scan::Pe| bail!(safe::WHY) };
    let hooks: [(bool, &str, Find); 22] = [
        (s.plugins.favorite_emoji_first, "FavoriteEmojiFirst", favorites::find),
        (s.plugins.voice_download, "VoiceDownload", voice::find),
        // Not seen working for long yet: off after a crash.
        (s.plugins.who_reacted, "WhoReacted", new(reacted::find)),
        (
            s.plugins.message_logger || s.colored_messages(),
            if s.plugins.message_logger { "MessageLogger" } else { "RoleColorEverywhere (messages)" },
            new(logged::find),
        ),
        (s.plugins.message_logger, "MessageLogger", new(kept::find)),
        (s.plugins.message_logger || s.plugins.translate, if s.plugins.message_logger { "MessageLogger" } else { "Translate" }, new(dimmed::find)),
        (s.plugins.message_logger || s.plugins.translate, if s.plugins.message_logger { "MessageLogger" } else { "Translate" }, new(shown::find)),
        (s.plugins.message_logger && s.collapse_deleted, "MessageLogger", new(folded::find)),
        (s.plugins.message_logger, "MessageLogger", new(grey::find)),
        (s.plugins.message_logger, "MessageLogger", new(embeds::find)),
        (s.plugins.role_color_everywhere, "RoleColorEverywhere", new(colors::find)),
        (s.plugins.show_me_your_name, "ShowMeYourName", new(author::find)),
        // Also says which message a menu is opened on.
        (
            s.plugins.copy_file_contents || bar || tools::on_messages(&s.plugins),
            if s.plugins.copy_file_contents {
                "CopyFileContents"
            } else if bar {
                bar_for
            } else {
                "messages' menus"
            },
            new(clicks::find),
        ),
        // Not without a way to know that they're pressed.
        (s.plugins.copy_file_contents, "CopyFileContents", new(copyfile::find)),
        (s.plugins.copy_file_contents, "CopyFileContents (whole files)", new(wholefile::find)),
        (bar, bar_for, new(rawbar::find)),
        (s.plugins.no_reply_mention, "NoReplyMention", new(reply::find)),
        (s.plugins.sort_friend_requests && s.request_dates, "SortFriendRequests", new(since::find)),
        (s.plugins.fix_images_quality, "FixImagesQuality", new(sized::find)),
        (s.plugins.fake_nitro, "FakeNitro", new(fakes::find)),
        (s.plugins.translate || s.plugins.silent_message_toggle, "SilentMessageToggle, Translate (chat bar)", new(chatbar::find)),
        (
            s.plugins.message_click_actions || s.plugins.message_logger,
            if s.plugins.message_click_actions { "MessageClickActions" } else { "MessageLogger" },
            new(input::find),
        ),
    ];
    let (first, got, media) = std::thread::scope(|sc| {
        let got = sc.spawn(|| together(&pe, &hooks.map(|h| h.0.then_some(h.2))));
        let media = sc.spawn(|| media(exe, s.plugins.disable_hardware_acceleration, s.plugins.volume_booster));
        (patches(&pe, s, sandbox), got.join().unwrap(), media.join().unwrap())
    });
    let (patches, section, room, cave, link, phones, mut report) = first?;
    let (media, more) = media;
    report.extend(more);
    let mut got: Vec<_> = hooks
        .iter()
        .zip(got)
        .map(|(h, r)| {
            r.and_then(|r| {
                report.push((h.1.into(), r.as_ref().map(|x| x.changes()).map_err(|e| format!("{e:#}"))));
                r.map_err(|e| eprintln!("skipped: {e:#}")).ok()
            })
        })
        .collect();
    let [favorites, voice, reacted, logged, kept, dimmed, shown, folded, grey, embeds, colors, author, clicks, mut copy, whole, mut raw, reply, since, sized, fakes, chat, input] =
        std::array::from_fn(|i| got[i].take());
    if clicks.is_none() {
        (copy, raw) = (None, None)
    }
    let (rollout, fonts) = (pe.rollout_experiments().unwrap_or_default(), pe.fonts("gg sans"));
    let stream = if s.plugins.fake_nitro && !s.fake_nitro_stream_quality { pe.stream_patches().map(|[_, none]| none).unwrap_or_default() } else { vec![] };
    let f = Found {
        key,
        patches,
        section,
        room,
        cave,
        link,
        phones,
        report,
        rollout,
        recorder: pe.recorder_experiment(),
        fonts,
        favorites,
        voice,
        reacted,
        logged,
        kept,
        dimmed,
        shown,
        folded,
        grey,
        embeds,
        colors,
        author,
        copy,
        whole,
        reply,
        since,
        sized,
        fakes,
        clicks,
        raw,
        chat,
        input,
        stream,
        media,
    };
    if let Ok(b) = serde_json::to_vec(&f) {
        let _ = std::fs::write(file, b);
    }
    Ok(f)
}

fn run(root: PathBuf, mut args: Vec<OsString>) -> Result<()> {
    let sandbox = std::env::var_os("CUTECORD_SANDBOX").is_some();
    let rt = tokio::runtime::Runtime::new()?;
    let _rt = rt.enter();
    let app = app::App::new(settings::Settings::load())?;
    install::keep(root.clone());
    // ClearURLs' rules, from where Vencord has them. Discord isn't asked anything.
    if app.s().plugins.clear_urls && !sandbox {
        let a = Arc::clone(&app);
        rt.spawn(async move {
            let got = async {
                let r = a.http.get(plugins::small::RULES).timeout(Duration::from_secs(15)).send().await.ok()?;
                if !r.status().is_success() {
                    return None;
                }
                plugins::small::rules(&r.text().await.ok()?)
            }
            .await;
            match got {
                Some(l) => plugins::small::use_rules(l),
                None => eprintln!("ClearURLs: no new rules, so the built-in ones are used"),
            }
        });
    }
    // ShowMeYourName hides usernames in streamer mode.
    let (a, prefs) = (Arc::clone(&app), root.join("phoenix").join("device_prefs.json"));
    std::thread::spawn(move || {
        let mut last = None;
        win::follow(prefs.parent().unwrap_or(&prefs), || {
            let now = std::fs::metadata(&prefs).and_then(|m| m.modified()).ok();
            if now != last {
                last = now;
                let (on, s) = (author::streaming(&prefs), a.s());
                a.author.lock().unwrap().streamer(on, &s)
            }
            true
        })
    });
    *app.root.write().unwrap() = root.clone();

    // KeepCurrentChannel: opens Discord with a link to the last channel, unless it was opened for something else.
    let last = |args: &mut Vec<OsString>| {
        if !args.is_empty() || !app.s().plugins.keep_current_channel {
            return;
        }
        let Ok(t) = std::fs::read_to_string(settings::dir().join("last-channel")) else { return };
        if let [g, c] = t.split(' ').collect::<Vec<_>>()[..] {
            args.extend(app::channel_link(g, c))
        }
    };
    last(&mut args);
    loop {
        let before = win::processes_under(&root);
        let quiet = app.s().plugins.no_track;
        crashes::block(quiet);
        if quiet && before.is_empty() {
            let n = crashes::drop_unsent(&root);
            if n > 0 {
                eprintln!("NoTrack: {n} unsent crash reports removed")
            }
        }
        let (p, exe) = match launch::via_launcher(&root, &install::launcher(&root)?, &args) {
            Ok(launch::Launched::Client(p, exe)) => (p, exe),
            Ok(launch::Launched::Other) => {
                install::wait_for_other(&root);
                return Ok(());
            }
            Err(e) => {
                eprintln!("launcher: {e:#}");
                let exe = find_client(&root)?;
                (launch::direct(&exe, &args)?, exe)
            }
        };
        let t = Instant::now();
        let s = app.settings.read().unwrap().clone();
        let f = match found(&exe, &s, sandbox).and_then(|mut f| {
            // The new client hasn't begun yet, so nobody uses its cache.
            if before.is_empty() {
                (if f.link.is_some() { servers::fresh } else { servers::unguarded })(&root.join("phoenix").join("store"), &settings::dir())
            }
            let hook = |x: Option<sidebar::Extension>, room| x.map_or(Ok(None), |x| launch::hook(&p, x, room));
            let (link, members) = f.link.take().map_or((None, None), |(x, m)| (Some(x), m));
            app.connect(hook(link, link::ROOM)?.map(|at| link::Link::new(&p, at, members)).transpose()?);
            *app.favorites.lock().unwrap() = hook(f.favorites.take(), favorites::ROOM)?.map(|at| (at, 0));
            sized::ON.store(hook(f.sized.take(), sized::ROOM)?.is_some(), Ordering::Relaxed);
            app.voice.store(hook(f.voice.take(), voice::ROOM)?.unwrap_or(0), Ordering::Relaxed);
            *app.reacted.lock().unwrap() = reacted::Shown::new(hook(f.reacted.take(), reacted::ROOM)?.unwrap_or(0));
            reacted::listen(&app, p.pid);
            *app.copied.lock().unwrap() = copyfile::Copied::new(hook(f.copy.take(), copyfile::ROOM)?.unwrap_or(0));
            let clicks = hook(f.clicks.take(), clicks::ROOM)?.unwrap_or(0);
            app.clicks.store(clicks, Ordering::Relaxed);
            app.input.store(hook(f.input.take(), input::ROOM)?.unwrap_or(0), Ordering::Relaxed);
            app.whole.store(hook(f.whole.take(), wholefile::ROOM)?.unwrap_or(0), Ordering::Relaxed);
            app.raw_button.store(if clicks == 0 { 0 } else { hook(f.raw.take(), rawbar::ROOM)?.unwrap_or(0) }, Ordering::Relaxed);
            let mut marks = logged::Marks::new(hook(f.logged.take(), logged::ROOM)?.unwrap_or(0), p.pid);
            marks.style(&s);
            {
                let st = app.st();
                marks.add(st.deleted.keys().filter(|i| !st.plain.contains(*i)));
            }
            let mut kept = logged::Marks::new(hook(f.kept.take(), kept::ROOM)?.unwrap_or(0), p.pid);
            kept.add(app.st().deleted.keys());
            *app.kept.lock().unwrap() = kept;
            let mut folded = logged::Marks::new(hook(f.folded.take(), folded::ROOM)?.unwrap_or(0), p.pid);
            folded.add(app.st().deleted.keys());
            *app.folded.lock().unwrap() = folded;
            let tiles = f.grey.as_ref().is_some_and(grey::attachments);
            let mut grey = logged::Marks::new(hook(f.grey.take(), grey::ROOM)?.unwrap_or(0), p.pid);
            grey.style(&s);
            {
                let st = app.st();
                grey.add(st.deleted.keys().filter(|i| !st.plain.contains(*i)));
                let gone: Vec<String> = st.lost.values().flatten().filter_map(|a| Some(a.get("id")?.as_str()?.into())).collect();
                grey.add(&gone);
            }
            app.st().greyed = grey.on() && tiles;
            *app.grey.lock().unwrap() = grey;
            let mut embeds = logged::Marks::new(hook(f.embeds.take(), embeds::ROOM)?.unwrap_or(0), p.pid);
            embeds.style(&s);
            {
                let st = app.st();
                embeds.add(st.deleted.keys().filter(|i| !st.plain.contains(*i)));
            }
            *app.embeds.lock().unwrap() = embeds;
            let mut fakes = logged::Marks::new(hook(f.fakes.take(), fakes::ROOM)?.unwrap_or(0), p.pid);
            fakes.add(app.st().fakes.iter().filter(|x| *x.1).map(|x| x.0));
            *app.fakes.lock().unwrap() = fakes;
            {
                let on = hook(f.dimmed.take(), dimmed::ROOM)?.inspect(|at| launch::poke(p.pid, at + dimmed::RED, &marks.red().to_le_bytes())).is_some();
                let mut st = app.st();
                (st.red, st.dimmed) = (marks.on(), on);
                st.texts = shown::Texts::new(hook(f.shown.take(), shown::ROOM)?.unwrap_or(0), p.pid)
            }
            *app.logged.lock().unwrap() = marks;
            let colors = colors::Colors::new(hook(f.colors.take(), colors::ROOM)?.unwrap_or(0), p.pid);
            colors.style(&s);
            app.logged.lock().unwrap().roles(&colors, &s);
            *app.colors.lock().unwrap() = colors;
            let author = author::Names::new(hook(f.author.take(), author::ROOM)?.unwrap_or(0), p.pid);
            {
                let mut st = app.st();
                st.names_everywhere = s.plugins.show_me_your_name && !author.on();
                st.renamed = st.users.keys().cloned().collect();
            }
            *app.author.lock().unwrap() = author;
            let mut replies = reply::Replies::new(hook(f.reply.take(), reply::ROOM)?.unwrap_or(0), p.pid);
            {
                let mut st = app.st();
                st.reply_default = replies.on();
                replies.update(&st, &s);
            }
            *app.reply.lock().unwrap() = replies;
            *app.since.lock().unwrap() = since::Dates::new(hook(f.since.take(), since::ROOM)?.unwrap_or(0), p.pid);
            *app.stream.lock().unwrap() = launch::Live::new(std::mem::take(&mut f.stream), false);
            // From the first picture on.
            if s.colored_phones() {
                f.patches.extend(f.phones.iter().cloned())
            }
            *app.phones.lock().unwrap() = launch::Live::new(std::mem::take(&mut f.phones), s.colored_phones());
            let (icons, room) = launch::begin(&p, &f.patches, f.section.as_ref(), f.room.as_ref(), f.cave.as_ref())?;
            *app.icons.lock().unwrap() = icons;
            *app.menu_room.lock().unwrap() = (room, 0);
            app.first_icons(&s);
            app.raw_button(&s, p.pid);
            app.chat_bar.store(hook(f.chat.take(), chatbar::ROOM)?.unwrap_or(0), Ordering::Relaxed);
            app.st().silent_message = false;
            chatbar::tell(p.pid, app.chat_bar.load(Ordering::Relaxed), &s, false);
            *app.cards.lock().unwrap() =
                launch::Live::new(f.cave.as_ref().filter(|_| app.icons.lock().unwrap().is_some()).map(|c| c.cards()).unwrap_or_default(), false);
            Ok(f)
        }) {
            Ok(f) => f,
            Err(e) => {
                p.kill();
                return Err(e);
            }
        };
        eprintln!("Discord started (pid {}), {} patches in {:?}", p.pid, f.patches.len(), t.elapsed());
        app.pid.store(p.pid, Ordering::Relaxed);
        app.updater.closed();
        *app.started.write().unwrap() = Some(s);
        if let Ok(pe) = scan::Pe::open(&exe) {
            *app.fonts.write().unwrap() = f.fonts.iter().filter_map(|(at, n)| Some(pe.bytes(*at, *n)?.to_vec())).collect()
        }
        if !f.rollout.is_empty() {
            *app.rollout.write().unwrap() = f.rollout
        }
        *app.recorder.write().unwrap() = f.recorder;
        *app.report.write().unwrap() =
            (exe.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().replace("phoenix-", "")).unwrap_or_default(), f.report);
        if let Some((dll, x)) = f.media {
            launch::patch_module(p.pid, dll, x)
        }
        if let Some(l) = app.link() {
            let a = Arc::clone(&app);
            std::thread::spawn(move || l.serve(&a, &a.rt));
        }
        ui::start(app.clone(), p.pid);
        let mut again = false;
        let code = loop {
            // Ends right away when Discord does, or when it should start again.
            if let Some(c) = p.wait(&app.restart, 5000) {
                break c;
            }
            if servers::lock(&app.servers).due() {
                servers::Servers::save(&app.servers, &settings::dir())
            }
            app.keep_icons();
            if app.restart.take() {
                p.kill();
                again = true;
                break 0;
            }
        };
        app.pid.store(0, Ordering::Relaxed);
        app.connect(None);
        app.keep_icons();
        servers::Servers::save(&app.servers, &settings::dir());
        *app.icons.lock().unwrap() = None;
        install::settle(&root);
        eprintln!("Discord exited: {code}");
        safe::ended(&exe, code);
        app.st().faked.clear();
        args.clear();
        if again {
            last(&mut args);
            // After an update the new cutecord takes over.
            if app.updater.installed() {
                match install::program().and_then(|p| Ok(Command::new(p).arg("launch").arg(&root).args(&args).current_dir(&root).spawn()?)) {
                    Ok(_) => return Ok(()),
                    Err(e) => eprintln!("starting the new version: {e:#}"),
                }
            }
            continue;
        }
        // Discord was already open, and this one only told it what to do.
        if sandbox || !before.is_empty() {
            return Ok(());
        }
        // After an update (or "restart Discord") the client starts itself again. If that wasn't through
        // cutecord, start it properly.
        let end = Instant::now() + Duration::from_secs(15);
        let other = loop {
            if let Some(p) = win::processes_under(&root).first().copied() {
                break p;
            }
            if Instant::now() > end {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        std::thread::sleep(Duration::from_millis(500));
        if win::claimed(other) {
            return Ok(());
        }
        win::kill(other);
        std::thread::sleep(Duration::from_millis(800));
        last(&mut args);
    }
}

/// Whether something that isn't a command is for Discord.
fn starts(a: &str) -> bool {
    a.starts_with("discord:")
}

fn main() {
    if install::stand_in() {
        return;
    }
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let root = std::env::var_os("CUTECORD_DISCORD")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Discord"));
    win::attach_console();
    let r = match args.first().and_then(|a| a.to_str()) {
        Some("check") => find_client(&root).and_then(|e| {
            let s = settings::Settings {
                plugins: settings::Plugins {
                    no_track: true,
                    loading_quotes: true,
                    experiments: true,
                    no_unblock_to_jump: true,
                    permission_free_will: true,
                    force_owner_crown: true,
                    show_hidden_things: true,
                    color_sighted: true,
                    no_onboarding_delay: true,
                    spotify_crack: true,
                    ..Default::default()
                },
                keep_spotify_activity_on_idle: true,
                ..Default::default()
            };
            let pe = scan::Pe::open(&e)?;
            let (p, .., report) = patches(&pe, &s, false)?;
            println!("{}", e.display());
            for (what, r) in &report {
                match r {
                    Ok(n) => println!("  {what}: {n}"),
                    Err(e) => println!("  {what}: missing ({e})"),
                }
            }
            let (dll, media) = media(&e, true, true);
            for (what, r) in &media {
                match r {
                    Ok(n) => println!("  {what}: {n} in {}", dll.as_ref().map_or("", |d| &d.0)),
                    Err(e) => println!("  {what}: missing ({e})"),
                }
            }
            let hooks = [
                ("FavoriteEmojiFirst", favorites::find as fn(&scan::Pe) -> Result<sidebar::Extension>),
                ("VoiceDownload", voice::find),
                ("WhoReacted", reacted::find),
                ("MessageLogger", logged::find),
                ("MessageLogger", kept::find),
                ("MessageLogger, Translate", dimmed::find_all),
                ("MessageLogger, Translate", shown::find),
                ("MessageLogger", folded::find),
                ("MessageLogger", grey::find),
                ("MessageLogger", embeds::find),
                ("RoleColorEverywhere", colors::find),
                ("ShowMeYourName", author::find),
                ("CopyFileContents", copyfile::find),
                ("CopyFileContents (whole files)", wholefile::find),
                ("CopyFileContents, ViewRaw, MessageLogger, Translate", clicks::find),
                ("ViewRaw, MessageLogger, Translate", rawbar::find),
                ("NoReplyMention", reply::find),
                ("SortFriendRequests", since::find),
                ("FixImagesQuality", sized::find),
                ("FakeNitro", fakes::find),
                ("SilentMessageToggle, Translate (chat bar)", chatbar::find),
                ("MessageClickActions", input::find),
            ];
            for ((name, _), r) in hooks.iter().zip(together(&pe, &hooks.map(|h| Some(h.1)))) {
                if let Some(r) = r {
                    match r {
                        Ok(x) => println!("  {name}: {}", x.changes()),
                        Err(e) => println!("  {e:#}"),
                    }
                }
            }
            println!("  rollout experiments: {}", pe.rollout_experiments().unwrap_or_default().join(", "));
            if p.is_empty() || report.iter().any(|r| r.1.is_err()) {
                bail!("some patches are missing")
            }
            Ok(())
        }),
        Some("install") => install::install(&root).map(|_| {
            // So that the next start doesn't have to look for everything.
            if let Err(e) = find_client(&root).and_then(|e| found(&e, &settings::Settings::load(), false)) {
                eprintln!("{e:#}")
            }
        }),
        Some("uninstall") => install::uninstall(&root),
        Some("wait") if args.len() > 1 => {
            install::wait(Path::new(&args[1]));
            Ok(())
        }
        // Discord is already open, or the other client's entry was first.
        Some(autostart::COMMAND) if args.len() > 1 && (win::running(Path::new(&args[1])) || !win::claim(install::SIGNIN)) => Ok(()),
        // From the stand-in or with Windows. Whatever goes wrong here, the user gets Discord.
        Some("launch" | autostart::COMMAND) if args.len() > 1 => {
            let (root, args) = (PathBuf::from(&args[1]), args[2..].to_vec());
            run(root.clone(), args.clone()).or_else(|e| {
                eprintln!("starting Discord without cutecord: {e:#}");
                if win::processes_under(&root).is_empty() {
                    servers::unguarded(&root.join("phoenix").join("store"), &settings::dir())
                }
                launch::plain(&root, &install::launcher(&root)?, &args)
            })
        }
        // Starting Discord by accident is worse than not starting it.
        Some(a) if !starts(a) => {
            println!("cutecord [check | install | uninstall]\nWithout any of these, or with a discord:// link, it starts Discord.");
            Ok(())
        }
        _ => run(root, args),
    };
    if let Err(e) = r {
        eprintln!("{e:#}");
        if std::env::var_os("CUTECORD_SANDBOX").is_none() {
            win::error(&format!("{e:#}"))
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_words_do_not_start_discord() {
        assert_eq!(["--help", "-h", "instal", "", "discord://-/channels/@me"].map(starts), [false, false, false, false, true])
    }
    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn nothing_is_changed_twice() {
        let Some(exe) = std::env::var_os("CUTECORD_TEST_EXE").map(PathBuf::from) else { return };
        let mut s = settings::Settings::busy();
        for p in settings::PLUGINS {
            s.plugins.set(p.id, true);
        }
        s.keep_spotify_activity_on_idle = true;
        let (patches, section, room, cave, link, phones, report) = patches(&scan::Pe::open(&exe).unwrap(), &s, false).unwrap();
        assert!(report.iter().all(|r| r.1.is_ok()));
        assert!(report.iter().any(|(name, n)| name == "SpotifyCrack" && *n == Ok(9)));
        let pe = scan::Pe::open(&exe).unwrap();
        let (base, to) = (pe.base, pe.base + 0x3000_0000);
        let mut all: Vec<(usize, usize, &str)> = patches.iter().map(|p| (p.rva, p.old.len(), "patches")).collect();
        let mut add = |name, p: Vec<scan::Patch>| all.extend(p.iter().map(|p| (p.rva, p.old.len(), name)));
        add("link", link.unwrap().0.place(base, to).unwrap().1);
        add("section", section.unwrap().place(base, to).unwrap().1);
        add("room", room.unwrap().place(base, to).unwrap().1);
        let cave = cave.unwrap();
        add("icons", cave.shapes.as_ref().unwrap().place(base, to).unwrap().1);
        add("cave", cave.place(base, to).unwrap().1);
        add("phones", phones);
        assert_eq!(cave.cards().len(), 1);
        add("cards", cave.cards());
        for (name, find) in [
            ("favorites", favorites::find as fn(&scan::Pe) -> Result<sidebar::Extension>),
            ("voice", voice::find),
            ("reacted", reacted::find),
            ("logged", logged::find),
            ("kept", kept::find),
            ("dimmed", dimmed::find_all),
            ("shown", shown::find),
            ("folded", folded::find),
            ("grey", grey::find),
            ("embeds", embeds::find),
            ("colors", colors::find),
            ("author", author::find),
            ("copy", copyfile::find),
            ("whole", wholefile::find),
            ("clicks", clicks::find),
            ("raw", rawbar::find),
            ("reply", reply::find),
            ("since", since::find),
            ("sized", sized::find),
            ("fakes", fakes::find),
            ("chatbar", chatbar::find),
            ("input", input::find),
        ] {
            let mut x = find(&pe).unwrap();
            // To try one with Discord's own functions in an emulator: its bytes for `to`, with the shared memory a megabyte later.
            if let Some(o) = std::env::var_os("CUTECORD_TEST_HOOKS").map(PathBuf::from) {
                x.share(to + 0x100000);
                let (b, p) = x.place(base, to).unwrap();
                std::fs::write(o.join(format!("{name}.bin")), b).unwrap();
                std::fs::write(
                    o.join(format!("{name}.bin.txt")),
                    p.iter().map(|x| format!("{:x} {}\n", x.rva, x.new.iter().map(|b| format!("{b:02x}")).collect::<String>())).collect::<String>(),
                )
                .unwrap();
            }
            add(name, x.place(base, to).unwrap().1);
        }
        all.sort_unstable();
        for w in all.windows(2) {
            assert!(w[0].0 + w[0].1 <= w[1].0, "{:x?} and {:x?}", w[0], w[1])
        }
        assert!(all.len() > 100);
    }
}
