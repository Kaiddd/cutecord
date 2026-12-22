//! ServerInfo: the dialog with a server's details, and which friends, blocked and ignored people are in it.
use crate::{pop::{Block, Dialog, Show}, app::App, state::*, tools::picture};
use serde_json::Value;
use std::collections::HashMap;

/// Whom a tab is about, by Discord's relationship type. Ignoring somebody is a mark of its own.
const PEOPLE: [(&str, fn(u64, bool) -> bool); 3] = [("Friends", |t, _| t == 1), ("Blocked Users", |t, _| t == 2), ("Ignored Users", |_, i| i)];

/// A moment as Windows writes it here: "1/31/2017 3:20 PM".
fn local(secs: u64) -> String { let (d, t) = parts(secs); format!("{d} {t}").trim_end().into() }
/// "January 31, 2017", in Windows' language.
pub fn long_day(secs: u64) -> String {
    use windows_sys::Win32::{Foundation::{FILETIME, SYSTEMTIME}, Globalization::*, System::Time::*};
    unsafe {
        let t = (secs + 11_644_473_600) * 10_000_000;
        let (mut utc, mut here): (SYSTEMTIME, SYSTEMTIME) = std::mem::zeroed();
        let (mut form, mut d) = ([0u16; 80], [0u16; 120]);
        if FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) == 0 { return iso_from_secs(secs)[..10].into() }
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
    match now_secs() { n if d == day(n) => format!("Today at {t}"), n if d == day(n.saturating_sub(86400)) => format!("Yesterday at {t}"), _ => format!("{d} {t}").trim_end().into() }
}
/// Only the day.
pub fn day(secs: u64) -> String { parts(secs).0 }
fn parts(secs: u64) -> (String, String) {
    use windows_sys::Win32::{Foundation::{FILETIME, SYSTEMTIME}, Globalization::*, System::Time::*};
    unsafe {
        let t = (secs + 11_644_473_600) * 10_000_000;
        let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let (mut utc, mut here): (SYSTEMTIME, SYSTEMTIME) = std::mem::zeroed();
        let (mut d, mut c) = ([0u16; 80], [0u16; 80]);
        if FileTimeToSystemTime(&f, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) == 0 { return (iso_from_secs(secs)[..10].into(), String::new()) }
        let n = GetDateFormatEx(std::ptr::null(), DATE_SHORTDATE, &here, std::ptr::null(), d.as_mut_ptr(), 80, std::ptr::null());
        let m = GetTimeFormatEx(std::ptr::null(), TIME_NOSECONDS, &here, std::ptr::null(), c.as_mut_ptr(), 80);
        let s = |b: &[u16], n: i32| String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]);
        (s(&d, n), s(&c, m))
    }
}

/// `own`: their picture in this server.
pub fn avatar(cdn: &str, guild: &str, id: &str, own: Option<&str>, hash: Option<&str>) -> String {
    match (own, hash) {
        (Some(h), _) => format!("{cdn}/guilds/{guild}/users/{id}/avatars/{h}.png?size=64"),
        (_, Some(h)) => format!("{cdn}/avatars/{id}/{h}.png?size=64"),
        _ => format!("{cdn}/embed/avatars/{}.png", (id.parse::<u64>().unwrap_or(0) >> 22) % 6),
    }
}

/// Vencord's fields, in its order. The owner's name and picture come first and take a request.
fn fields(id: &str, g: &Guild) -> Vec<(&'static str, String)> {
    let or = |t: &Option<String>| t.clone().unwrap_or("-".into());
    vec![
        ("Created At", local(snowflake_secs(id))), ("Joined At", g.joined.as_deref().and_then(secs_from_iso).map_or("-".into(), local)),
        ("Vanity Link", g.vanity.as_ref().map_or("-".into(), |v| format!("discord.gg/{v}"))), ("Preferred Locale", or(&g.locale)),
        ("Verification Level", ["None", "Low", "Medium", "High", "Highest"].get(g.verification as usize).unwrap_or(&"?").to_string()),
        ("Server Boosts", format!("{} (Level {})", g.boosts, g.tier)),
        ("Channels", g.channels.values().filter(|c| c["type"] != 4).count().to_string()), ("Roles", g.roles.len().saturating_sub(1).to_string()),
    ]
}

pub async fn info(app: &App, id: &str) -> Show {
    let (fields, name, about, icon, banner, owner, wanted) = {
        let st = app.st();
        let Some(g) = st.guilds.get(id) else { return Show::Sorry("This server isn't loaded".into()) };
        let mut wanted: Vec<String> = st.relations.iter().filter(|(_, r)| PEOPLE.iter().any(|p| p.1(r.0, r.1))).map(|r| r.0.clone()).collect();
        wanted.push(g.owner_id.clone());
        (fields(id, g), g.name.clone(), g.description.clone(), g.icon.clone(), g.banner.clone(), g.owner_id.clone(), wanted)
    };
    let img = |kind: &'static str, h: Option<String>, size: u32| async move { crate::tools::picture(app, &format!("{}/{kind}/{id}/{}.png?size={size}", app.cdn, h?), size).await };
    let known = app.st().users.contains_key(&owner);
    let (icon, banner, members, who) = tokio::join!(img("icons", icon, 128), img("banners", banner, 1024), app.members(id, wanted), async { if known { None } else { app.lookup_json(&format!("/users/{owner}")).await } });
    if let Some(u) = who { app.st().note_user(&u) }
    let members: HashMap<String, Value> = members.into_iter().filter_map(|m| Some((m["user"].s("id")?.to_string(), m))).collect();

    // (id, name, username, picture)
    let person = |i: &str| {
        let st = app.st();
        let u = st.users.get(i);
        let m = members.get(i);
        let user = m.and_then(|m| m["user"].s("username")).or(u.map(|u| u.username.as_str())).unwrap_or(i).to_string();
        let name = m.and_then(|m| m.s("nick").or(m["user"].s("global_name"))).or(u.and_then(|u| u.name.as_deref())).unwrap_or(&user).to_string();
        let hash = m.and_then(|m| m["user"].s("avatar")).or(u.and_then(|u| u.avatar.as_deref()));
        (name, user, avatar(&app.cdn, id, i, m.and_then(|m| m.s("avatar")), hash))
    };
    let mut pics = vec![];
    let badge = icon.is_some();
    pics.extend(icon);
    let mut load = |p: Option<crate::draw::Picture>| p.map(|p| { pics.push(p); pics.len() - 1 });
    let (name1, _, url) = person(&owner);
    let mut list = vec![("Server Owner".to_string(), name1, load(picture(app, &url, 64).await))];
    list.extend(fields.into_iter().map(|(a, b)| (a.to_string(), b, None)));
    let mut first: Vec<Block> = load(banner).map(Block::Banner).into_iter().collect();
    first.push(Block::Info(list));
    let mut tabs = vec![("Server Info".to_string(), first)];
    for (title, is) in PEOPLE {
        let mut l: Vec<String> = { let st = app.st(); st.relations.iter().filter(|(i, r)| is(r.0, r.1) && members.contains_key(*i)).map(|r| r.0.clone()).collect() };
        l.sort_by_key(|i| person(i).0.to_lowercase());
        let who: Vec<_> = l.iter().map(|i| person(i)).collect();
        // Enough to fill a few screens; the rest go without a picture.
        let got = futures_util::future::join_all(who.iter().take(100).map(|w| picture(app, &w.2, 64))).await;
        let mut got = got.into_iter().chain(std::iter::repeat_with(|| None));
        let rows = who.into_iter().map(|(n, u, _)| (load(got.next().flatten()), n, u)).collect::<Vec<_>>();
        tabs.push((format!("{title} ({})", rows.len()), vec![Block::Users(rows)]));
    }
    Show::Dialog(Dialog { title: name, about, width: 800., badge, pictures: pics, tabs, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn fields_are_vencords() {
        let mut st = State::default();
        st.note_guild(&json!({ "id": "9", "joined_at": "2024-01-01T00:00:00.000000+00:00", "member_count": 5, "premium_subscription_count": 3, "properties": { "name": "S", "vanity_url_code": "s", "preferred_locale": "en-US", "verification_level": 2, "premium_tier": 1, "description": "d" },
            "roles": [{ "id": "9" }, { "id": "10" }], "channels": [{ "id": "1", "type": 0 }, { "id": "2", "type": 4 }] }));
        let f = fields("9", &st.guilds["9"]);
        assert_eq!(f.iter().map(|f| f.0).collect::<Vec<_>>(), ["Created At", "Joined At", "Vanity Link", "Preferred Locale", "Verification Level", "Server Boosts", "Channels", "Roles"]);
        assert_eq!(f[2..].iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), ["discord.gg/s", "en-US", "Medium", "3 (Level 1)", "1", "1"]);
        assert!(f[1].1.contains("2024") || f[1].1.contains("2023") || f[1].1.contains("24"));
        assert_eq!(secs_from_iso("2024-01-01T00:00:00.000000+00:00"), Some(1_704_067_200));
    }
}
