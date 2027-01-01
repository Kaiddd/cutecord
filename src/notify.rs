//! Notifications like Vencord's: small windows in the corner of Discord's, Windows' own while Discord isn't in front, a log of all
//! of them, and the bar at the top.
use crate::{
    app::App,
    draw::Picture,
    pop::{self, Show},
    settings::dir,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex, PoisonError,
};
use std::time::Duration;

/// What one says. `icon` is an address on Discord's servers; `profile`: whose a click opens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub title: String,
    pub body: String,
    pub icon: Option<String>,
    pub profile: Option<u64>,
}
/// The same, with its picture.
pub struct Bubble {
    pub note: Note,
    pub picture: Option<Picture>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Logged {
    /// When that was, in milliseconds. No two have the same.
    pub id: u64,
    pub title: String,
    pub body: String,
    pub icon: Option<String>,
}
static LOG: Mutex<()> = Mutex::new(());
/// The setting that keeps all of them.
pub const ALL: u32 = 200;

fn file() -> std::path::PathBuf {
    dir().join("notifications.json")
}
/// The newest first.
pub fn log() -> Vec<Logged> {
    std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
fn change(f: impl FnOnce(&mut Vec<Logged>)) {
    let _one = LOG.lock().unwrap_or_else(PoisonError::into_inner);
    let mut l = log();
    f(&mut l);
    if let Err(e) = replace(&file(), &l) {
        eprintln!("the notification log couldn't be saved: {e:#}")
    }
}
/// Writes a file in one go, so that it's never there by half.
pub fn replace(to: &std::path::Path, what: &impl Serialize) -> anyhow::Result<()> {
    let new = to.with_extension("tmp");
    std::fs::write(&new, serde_json::to_vec(what)?)?;
    Ok(std::fs::rename(new, to)?)
}
pub fn keep(n: &Note, limit: u32) {
    if limit == 0 {
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    change(|l| {
        let id = l.first().map_or(now, |f| now.max(f.id + 1));
        l.insert(0, Logged { id, title: n.title.clone(), body: n.body.clone(), icon: n.icon.clone() });
        if limit != ALL {
            l.truncate(limit as usize)
        }
    })
}
pub fn forget(id: u64) {
    change(|l| l.retain(|n| n.id != id))
}
/// Asks first, as in Vencord.
pub fn clear(app: &Arc<App>) {
    let n = log().len();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx = Arc::new(Mutex::new(Some(tx)));
    pop::send(
        app,
        Show::Dialog(pop::Dialog {
            title: "Are you sure?".into(),
            width: 440.,
            blocks: vec![pop::Block::Text(format!(
                "This will permanently remove {n} notification{}. This action cannot be undone.",
                if n == 1 { "" } else { "s" }
            ))],
            buttons: vec![("Do it!".into(), pop::Press::Answer(tx, pop::Answer::Yes)), ("Cancel".into(), pop::Press::Close)],
            ..Default::default()
        }),
    );
    let app = app.clone();
    app.clone().rt.spawn(async move {
        if rx.await == Ok(pop::Answer::Yes) {
            change(Vec::clear);
            pop::send(&app, Show::Logged)
        }
    });
}

/// Whether Discord, or something of cutecord's on top of it, is what's being used.
pub fn focused(app: &App) -> bool {
    use windows_sys::Win32::{System::Threading::GetCurrentProcessId, UI::WindowsAndMessaging::*};
    let mut p = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut p);
        p != 0 && (p == app.pid.load(Ordering::Relaxed) || p == GetCurrentProcessId())
    }
}

/// Shows one the way the settings say.
pub async fn show(app: &Arc<App>, n: Note) {
    let s = app.s();
    keep(&n, s.notification_log);
    pop::send(app, Show::Logged);
    let file = match &n.icon {
        Some(u) => load(app, u).await,
        None => None,
    };
    let outside = match &*s.notification_style {
        "always" => true,
        "never" => false,
        _ => !focused(app),
    };
    if outside {
        let (app, n, file) = (app.clone(), n.clone(), file.clone());
        // Where Windows doesn't take it, it's one of cutecord's, like in Vencord without the permission.
        match tokio::task::spawn_blocking(move || native(&app, &n, file.as_deref())).await {
            Ok(Ok(())) => return,
            Ok(Err(e)) => eprintln!("Windows doesn't show notifications: {e}"),
            Err(_) => {}
        }
    }
    let picture = match file {
        Some(b) => tokio::task::spawn_blocking(move || Picture::decode(&b, 128).ok()).await.ok().flatten(),
        None => None,
    };
    pop::later(app, Show::Note(Bubble { note: n, picture }))
}
async fn load(app: &App, url: &str) -> Option<Vec<u8>> {
    let r = app.http.get(url.replacen("https://cdn.discordapp.com", &app.cdn, 1)).timeout(Duration::from_secs(10)).send().await.ok()?;
    if !r.status().is_success() {
        return None;
    }
    Some(r.bytes().await.ok()?.to_vec())
}

fn escaped(t: &str) -> String {
    t.chars().filter(|c| !c.is_control()).fold(String::new(), |mut o, c| {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c => o.push(c),
        }
        o
    })
}
/// What Windows is given: the title, the text and the picture, like a page's notification in the other client.
fn xml(n: &Note, picture: Option<&str>) -> String {
    let picture = picture.map_or(String::new(), |p| format!(r#"<image placement="appLogoOverride" src="{}"/>"#, escaped(p)));
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text>{picture}</binding></visual></toast>"#,
        escaped(&n.title),
        escaped(&n.body)
    )
}
/// The name Windows knows a Discord by, from its folder. They're in the client as well.
fn known_as(root: &std::path::Path) -> &'static str {
    match root.file_name().map(|n| n.to_string_lossy().to_lowercase()).as_deref() {
        Some("discordptb") => "com.squirrel.DiscordPtb.DiscordPtb",
        Some("discordcanary") => "com.squirrel.DiscordCanary.DiscordCanary",
        Some("discorddevelopment") => "com.squirrel.DiscordDevelopment.DiscordDevelopment",
        _ => "com.squirrel.Discord.Discord",
    }
}
/// As Discord's own notification.
fn native(app: &Arc<App>, n: &Note, picture: Option<&[u8]>) -> windows::core::Result<()> {
    use windows::{
        core::HSTRING,
        Data::Xml::Dom::XmlDocument,
        Foundation::TypedEventHandler,
        Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED},
        UI::Notifications::*,
    };
    // Clicks only arrive while it's still there.
    static SHOWN: Mutex<VecDeque<ToastNotification>> = Mutex::new(VecDeque::new());
    static FILES: AtomicUsize = AtomicUsize::new(0);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let by = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(known_as(&app.root.read().unwrap())))?;
    if by.Setting()? != NotificationSetting::Enabled {
        return Err(windows::core::Error::new(windows::core::HRESULT(0x80070005u32 as i32), "they're turned off for Discord"));
    }
    // Windows only takes files. There's one for each of the last few.
    let file = picture.and_then(|b| {
        let to = std::env::temp_dir().join(format!("cutecord-notification-{}.png", FILES.fetch_add(1, Ordering::Relaxed) % 8));
        std::fs::write(&to, b).ok()?;
        Some(format!("file:///{}", to.display().to_string().replace('\\', "/")))
    });
    let x = XmlDocument::new()?;
    x.LoadXml(&HSTRING::from(xml(n, file.as_deref())))?;
    let t = ToastNotification::CreateToastNotification(&x)?;
    if let Some(who) = n.profile {
        let app = app.clone();
        t.Activated(&TypedEventHandler::new(move |_, _| {
            app.open_profile(who);
            Ok(())
        }))?;
    }
    by.Show(&t)?;
    let mut l = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
    l.push_back(t);
    if l.len() > 50 {
        l.pop_front();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_cannot_add_anything_to_what_windows_gets() {
        let n = Note { title: "Relationship Notifier".into(), body: "You were removed from the server <b> & \"co\"\n.".into(), ..Default::default() };
        let x = xml(&n, Some("file:///C:/a&b.png"));
        assert!(x.contains("server &lt;b&gt; &amp; &quot;co&quot;.</text><image") && x.contains(r#"src="file:///C:/a&amp;b.png""#));
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let d = windows::Data::Xml::Dom::XmlDocument::new().unwrap();
        d.LoadXml(&windows::core::HSTRING::from(x)).unwrap();
        assert!(!xml(&n, None).contains("image"));
        assert_eq!(known_as(std::path::Path::new(r"C:\x\DiscordCanary")), "com.squirrel.DiscordCanary.DiscordCanary");
        assert_eq!(known_as(std::path::Path::new(r"C:\x\Discord")), "com.squirrel.Discord.Discord");
    }
}
