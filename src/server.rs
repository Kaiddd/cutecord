//! ServerInfo: the dialog with a server's details, and which friends, blocked and ignored people are in it.
use crate::{
    app::App,
    pop::{self, Block, Dialog, Fill, Person, Show},
    state::*,
    tools::picture,
};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicU64, Ordering},
};

/// Whom a tab is about, by Discord's relationship type. Ignoring somebody is a mark of its own.
const PEOPLE: [(&str, fn(u64, bool) -> bool); 3] = [("Friends", |t, _| t == 1), ("Blocked Users", |t, _| t == 2), ("Ignored Users", |_, i| i)];

/// A moment as Windows writes it here: "1/31/2017 3:20 PM".
fn local(secs: u64) -> String {
    let (d, t) = parts(secs);
    format!("{d} {t}").trim_end().into()
}
/// "January 31, 2017", in Windows' language.
pub fn long_day(secs: u64) -> String {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Globalization::*,
        System::Time::*,
    };
    unsafe {
        let t = (secs + 11_644_473_600) * 10_000_000;
        let (mut utc, mut here): (SYSTEMTIME, SYSTEMTIME) = std::mem::zeroed();
        let (mut form, mut d) = ([0u16; 80], [0u16; 120]);
        if FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) == 0
        {
            return iso_from_secs(secs)[..10].into();
        }
        // The long form of this language, without the day of the week.
        let n = GetLocaleInfoEx(std::ptr::null(), LOCALE_SLONGDATE, form.as_mut_ptr(), 80);
        let form = String::from_utf16_lossy(&form[..(n - 1).max(0) as usize]).replace("dddd", "");
        let form: Vec<u16> = form.trim_matches(|c: char| c.is_whitespace() || ",.;".contains(c)).encode_utf16().chain([0]).collect();
        let n = GetDateFormatEx(std::ptr::null(), 0, &here, form.as_ptr(), d.as_mut_ptr(), 120, std::ptr::null());
        String::from_utf16_lossy(&d[..(n - 1).max(0) as usize])
    }
}
/// The same, as Discord says it for messages: "Today at 3:20 PM".
pub fn ago(secs: u64) -> String {
    let (d, t) = parts(secs);
    match now_secs() {
        n if d == day(n) => format!("Today at {t}"),
        n if d == day(n.saturating_sub(86400)) => format!("Yesterday at {t}"),
        _ => format!("{d} {t}").trim_end().into(),
    }
}
/// "Tuesday, January 31, 2017 at 3:20 PM".
pub fn full_date(secs: u64) -> String {
    format!("{}, {} at {}", week_day(secs), long_day(secs), parts(secs).1)
}
fn week_day(secs: u64) -> String {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Globalization::*,
        System::Time::*,
    };
    unsafe {
        let t = (secs + 11_644_473_600) * 10_000_000;
        let (mut utc, mut here): (SYSTEMTIME, SYSTEMTIME) = std::mem::zeroed();
        let (form, mut d): ([u16; 5], _) = ([100, 100, 100, 100, 0], [0u16; 80]);
        if FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) == 0
        {
            return String::new();
        }
        let n = GetDateFormatEx(std::ptr::null(), 0, &here, form.as_ptr(), d.as_mut_ptr(), 80, std::ptr::null());
        String::from_utf16_lossy(&d[..(n - 1).max(0) as usize])
    }
}
/// What Discord shows for `<t:…:style>`.
pub fn moment(secs: u64, style: &str) -> Option<String> {
    let (d, t) = parts(secs);
    Some(match style {
        "t" => t,
        "T" => match t.split_once(' ') {
            Some((a, b)) => format!("{a}:{:02} {b}", secs % 60),
            None => format!("{t}:{:02}", secs % 60),
        },
        "d" => d,
        "D" => long_day(secs),
        "f" => format!("{} {t}", long_day(secs)),
        "F" => format!("{}, {} {t}", week_day(secs), long_day(secs)),
        "s" => format!("{d}, {t}"),
        "R" => {
            let now = now_secs();
            let n = now.abs_diff(secs);
            let (n, unit) = [(31_536_000, "year"), (2_592_000, "month"), (86400, "day"), (3600, "hour"), (60, "minute"), (1, "second")]
                .into_iter()
                .find(|u| n >= u.0)
                .map_or((0, "second"), |u| (n / u.0, u.1));
            let n = format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
            if secs > now {
                format!("in {n}")
            } else {
                format!("{n} ago")
            }
        }
        _ => return None,
    })
}
/// Only the day.
pub fn day(secs: u64) -> String {
    parts(secs).0
}
fn parts(secs: u64) -> (String, String) {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Globalization::*,
        System::Time::*,
    };
    unsafe {
        let t = (secs + 11_644_473_600) * 10_000_000;
        let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let (mut utc, mut here): (SYSTEMTIME, SYSTEMTIME) = std::mem::zeroed();
        let (mut d, mut c) = ([0u16; 80], [0u16; 80]);
        if FileTimeToSystemTime(&f, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) == 0 {
            return (iso_from_secs(secs)[..10].into(), String::new());
        }
        let n = GetDateFormatEx(std::ptr::null(), DATE_SHORTDATE, &here, std::ptr::null(), d.as_mut_ptr(), 80, std::ptr::null());
        let m = GetTimeFormatEx(std::ptr::null(), TIME_NOSECONDS, &here, std::ptr::null(), c.as_mut_ptr(), 80);
        let s = |b: &[u16], n: i32| String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]);
        (s(&d, n), s(&c, m))
    }
}

/// A member's picture; `own` is the one they have only in this server.
pub fn face(cdn: &str, guild: &str, id: &str, own: Option<&str>, hash: Option<&str>) -> String {
    still(&avatar(cdn, own.map(|_| guild), id, own.or(hash), 64), 64)
}
/// Somebody's picture, or Discord's for those without one. `hash` may be of a server's own.
fn avatar(cdn: &str, guild: Option<&str>, id: &str, hash: Option<&str>, size: u32) -> String {
    let own = guild.map_or(String::new(), |g| format!("/guilds/{g}/users/{id}"));
    match hash {
        Some(h) => large(&if guild.is_some() { format!("{cdn}{own}/avatars/{h}") } else { format!("{cdn}/avatars/{id}/{h}") }, h, size),
        None => format!("{cdn}/embed/avatars/{}.png", (id.parse::<u64>().unwrap_or(0) >> 22) % 6),
    }
}
/// Only webp moves here; names of animated pictures start with a_.
fn large(base: &str, hash: &str, size: u32) -> String {
    format!("{base}.webp?size={size}{}", if hash.starts_with("a_") { "&animated=true" } else { "" })
}
/// The same picture as Windows can always read it.
fn still(url: &str, size: u32) -> String {
    url.split_once(".webp?").map_or(url.into(), |(a, _)| format!("{a}.png?size={size}"))
}

/// "S" and "Cs" for "S" and "Cute server", as Discord shortens names.
fn acronym(name: &str) -> String {
    let (mut out, mut word) = (String::new(), false);
    for c in name.replace("'s ", " ").chars() {
        let w = c.is_ascii_alphanumeric() || c == '_';
        if !(w && word || c.is_whitespace()) {
            out.push(c)
        }
        word = w;
    }
    out
}

/// Vencord's fields, in its order. The owner's name and picture come first and take a request.
fn fields(id: &str, g: &Guild, me: &str) -> Vec<(&'static str, String)> {
    let or = |t: &Option<String>| t.clone().unwrap_or("-".into());
    // Discord's own count: what you can see, with the categories.
    let channels = g.channels.values().filter(|c| g.permissions(id, me, c) & VIEW_CHANNEL != 0).count();
    vec![
        ("Created At", local(snowflake_secs(id))),
        ("Joined At", g.joined.as_deref().and_then(secs_from_iso).map_or("-".into(), local)),
        ("Vanity Link", g.vanity.as_ref().map_or("-".into(), |v| format!("discord.gg/{v}"))),
        ("Preferred Locale", or(&g.locale)),
        ("Verification Level", ["None", "Low", "Medium", "High", "Highest"].get(g.verification as usize).unwrap_or(&"?").to_string()),
        ("Server Boosts", format!("{} (Level {})", g.boosts, g.tier)),
        ("Channels", if channels > 0 { channels.to_string() } else { "?".into() }),
        ("Roles", g.roles.len().saturating_sub(1).to_string()),
    ]
}

pub async fn info(app: &App, id: &str) -> Show {
    let (fields, name, about, icon, banner, owner, known) = {
        let st = app.st();
        let Some(g) = st.guilds.get(id) else { return Show::Sorry("This server isn't loaded".into()) };
        let url = |kind: &str, h: &Option<String>, size| h.as_ref().map(|h| large(&format!("{}/{kind}/{id}/{h}", app.cdn), h, size));
        (
            fields(id, g, &st.me),
            g.name.clone(),
            g.description.clone(),
            url("icons", &g.icon, 512),
            url("banners", &g.banner, 1024),
            g.owner_id.clone(),
            st.users.contains_key(&g.owner_id),
        )
    };
    if !known {
        if let Some(u) = app.lookup_json(&format!("/users/{owner}")).await {
            app.st().note_user(&u)
        }
    }
    let (who, face) = {
        let st = app.st();
        let u = st.users.get(&owner);
        let own = st.member_avatars.get(&(id.to_string(), owner.clone()));
        (
            u.map_or(owner.clone(), |u| format!("@{}", u.name.as_ref().unwrap_or(&u.username))),
            avatar(&app.cdn, own.map(|_| id), &owner, own.map(String::as_str).or(u.and_then(|u| u.avatar.as_deref())), 512),
        )
    };
    let img = |u: Option<String>, size: u32| async move {
        let u = u?;
        Some((picture(app, &still(&u, size), size).await?, u))
    };
    let whose = owner.parse().unwrap_or(0);
    let (icon, banner, face) = tokio::join!(img(icon, 128), img(banner, 1024), img(Some(face), 64));
    let (mut pictures, mut views) = (vec![], vec![]);
    let (badge, short) = (icon.is_some(), acronym(&name));
    let mut load = |p: Option<(crate::draw::Picture, String)>| {
        p.map(|(p, u)| {
            pictures.push(p);
            views.push((pictures.len() - 1, u));
            pictures.len() - 1
        })
    };
    load(icon);
    let mut list = vec![("Server Owner".to_string(), who, load(face))];
    list.extend(fields.into_iter().map(|(a, b)| (a.to_string(), b, None)));
    let mut first: Vec<Block> = load(banner).map(Block::Banner).into_iter().collect();
    first.push(Block::Info(list));
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    let tabs = [("Server Info".to_string(), first)].into_iter().chain(PEOPLE.map(|p| (p.0.to_string(), vec![]))).collect();
    Show::Dialog(Dialog {
        title: name,
        about,
        width: 800.,
        badge,
        acronym: (!badge).then_some(short),
        pictures,
        views,
        tabs,
        server: id.into(),
        owner: whose,
        serial: SERIAL.fetch_add(1, Ordering::Relaxed),
        ..Default::default()
    })
}

/// Fills a tab: first with those who are known to be in the server, then with those Discord says are as well.
pub async fn people(app: &App, guild: &str, serial: u64, tab: usize) {
    let Some((title, is)) = tab.checked_sub(1).and_then(|n| PEOPLE.get(n)) else { return };
    let (mut here, missing): (HashSet<String>, Vec<String>) = {
        let st = app.st();
        let (a, b): (Vec<_>, Vec<_>) =
            st.relations.iter().filter(|(_, r)| is(r.0, r.1)).map(|r| r.0.clone()).partition(|i| st.member_roles.contains_key(&(guild.to_string(), i.clone())));
        (a.into_iter().collect(), b)
    };
    let show = |here: &HashSet<String>, pictures: Vec<Option<crate::draw::Picture>>| {
        let (mut rows, _) = rows(app, here);
        let mut own = vec![];
        for (r, p) in rows.iter_mut().zip(pictures) {
            r.picture = p.map(|p| {
                own.push(p);
                own.len() - 1
            })
        }
        pop::send(app, Show::Fill(Fill { serial, tab, name: format!("{title} ({})", rows.len()), blocks: vec![Block::Users(rows)], pictures: own }));
    };
    show(&here, vec![]);
    if !missing.is_empty() {
        for m in app.members(guild, missing).await {
            if let Some(i) = m["user"].s("id") {
                app.st().note_user(&m["user"]);
                here.insert(i.into());
            }
        }
        show(&here, vec![]);
    }
    // Enough to fill a few screens; the rest go without a picture.
    let (_, urls) = rows(app, &here);
    if !urls.is_empty() {
        let mut got = vec![];
        for l in urls[..urls.len().min(100)].chunks(6) {
            got.extend(futures_util::future::join_all(l.iter().map(|u| picture(app, u, 64))).await)
        }
        show(&here, got)
    }
}
/// People by name, and where their pictures are.
fn rows(app: &App, who: &HashSet<String>) -> (Vec<Person>, Vec<String>) {
    let st = app.st();
    let mut l: Vec<_> = who
        .iter()
        .filter_map(|i| Some((i, st.users.get(i)?)))
        .map(|(i, u)| {
            let is = |s: &str| st.devices.get(i).and_then(|d| d.as_object()).is_some_and(|d| d.values().any(|v| v == s));
            let status = if is("online") {
                0x45a366
            } else if is("idle") {
                0xffc04e
            } else if is("dnd") {
                0xda3e44
            } else {
                0x84858d
            };
            let mobile = st.devices.get(i).and_then(|d| d.as_object()).is_some_and(|d| d.get("mobile").is_some_and(|m| m == "online") && d.len() == 1);
            let p = Person {
                doing: st.doing.get(i).cloned().unwrap_or_default(),
                mobile,
                picture: None,
                name: u.name.clone().unwrap_or(u.username.clone()),
                user: u.username.clone(),
                status: [16, 8, 0].map(|s| (status >> s & 255) as f32 / 255.),
                id: i.parse().unwrap_or(0),
            };
            (p, still(&avatar(&app.cdn, None, i, u.avatar.as_deref(), 64), 64), i)
        })
        .collect();
    l.sort_by_cached_key(|(p, _, i)| (p.name.to_lowercase(), i.to_string()));
    l.into_iter().map(|(p, u, _)| (p, u)).unzip()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn fields_are_vencords() {
        let mut st = State::default();
        st.note_guild(&json!({ "id": "9", "joined_at": "2024-01-01T00:00:00.000000+00:00", "member_count": 5, "premium_subscription_count": 3, "properties": { "name": "S", "vanity_url_code": "s", "preferred_locale": "en-US", "verification_level": 2, "premium_tier": 1, "description": "d" },
            "roles": [{ "id": "9", "permissions": "1024" }, { "id": "10" }], "channels": [{ "id": "1", "type": 0 }, { "id": "2", "type": 4 }, { "id": "3", "type": 0, "permission_overwrites": [{ "id": "9", "type": 0, "allow": "0", "deny": "1024" }] }] }));
        let f = fields("9", &st.guilds["9"], "5");
        assert_eq!(
            f.iter().map(|f| f.0).collect::<Vec<_>>(),
            ["Created At", "Joined At", "Vanity Link", "Preferred Locale", "Verification Level", "Server Boosts", "Channels", "Roles"]
        );
        assert_eq!(f[2..].iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), ["discord.gg/s", "en-US", "Medium", "3 (Level 1)", "2", "1"]);
        assert_eq!(fields("8", &Guild::default(), "5")[6].1, "?");
        assert!(f[1].1.contains("2024") || f[1].1.contains("2023") || f[1].1.contains("24"));
        assert_eq!(secs_from_iso("2024-01-01T00:00:00.000000+00:00"), Some(1_704_067_200));
    }
    #[test]
    fn names_are_shortened_like_discords() {
        assert_eq!(["Cute server", "Ann's place", "a_b c-d", "Привет мир", "x & y"].map(acronym), ["Cs", "Ap", "ac-d", "Приветмир", "x&y"]);
    }
    #[test]
    fn pictures_are_where_discord_has_them() {
        assert_eq!(avatar("c", None, "5", Some("a_1"), 512), "c/avatars/5/a_1.webp?size=512&animated=true");
        assert_eq!(still(&avatar("c", Some("9"), "5", Some("1"), 512), 64), "c/guilds/9/users/5/avatars/1.png?size=64");
        assert_eq!(still(&avatar("c", None, "8388608", None, 512), 64), "c/embed/avatars/2.png");
    }
    #[tokio::test]
    async fn rows_are_by_name_with_their_status() {
        let app = App::new(crate::settings::Settings::busy()).unwrap();
        {
            let mut st = app.st();
            for (i, n) in [("5", "bob"), ("6", "Ann"), ("7", "zoe")] {
                st.note_user(&json!({ "id": i, "username": n }))
            }
            st.devices.insert("6".into(), json!({ "web": "dnd" }));
            st.devices.insert("5".into(), json!({ "mobile": "online" }));
            crate::plugins::people::presence(&json!({ "user": { "id": "6" }, "activities": [{ "type": 0, "name": "Chess" }] }), &mut st);
        }
        let (r, urls) = rows(&app, &["5", "6", "404"].map(String::from).into());
        assert_eq!(r.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Ann", "bob"]);
        assert!(r[0].status[0] > 0.8 && r[1].status[0] < 0.6 && urls.len() == 2);
        assert_eq!(r.iter().map(|p| (p.doing.as_str(), p.mobile)).collect::<Vec<_>>(), [("Playing Chess", false), ("", true)]);
        // A custom status comes first; it goes away with the last activity.
        for (a, want) in [
            (json!([{ "type": 0, "name": "Chess" }, { "type": 4, "state": "hi", "emoji": { "name": "😀" } }]), "😀 hi"),
            (json!([{ "type": 4, "emoji": { "name": "ok", "id": "1" } }]), ":ok:"),
            (json!([]), ""),
        ] {
            crate::plugins::people::presence(&json!({ "user": { "id": "6" }, "activities": a }), &mut app.st());
            assert_eq!(rows(&app, &["6".to_string()].into()).0[0].doing, want);
        }
    }
}
