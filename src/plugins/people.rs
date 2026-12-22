//! ShowMeYourName, PlatformIndicators, UserVoiceShow, SortFriendRequests.
use crate::{settings::Settings, state::{Json, State}};
use serde_json::{json, Value};

fn plain(s: &str) -> String { s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() }

pub fn with_username(nick: &str, username: &str, s: &Settings) -> String {
    let (a, b) = (plain(nick), plain(username));
    // "Kaede" / "kaede_" is the same name twice; an all-symbol nick still needs its username.
    if a == b && !a.is_empty() || username.is_empty() { return nick.into() }
    s.name_format.replace("{nick}", nick).replace("{username}", username)
}

/// Undoes `with_username`, for text the user edits and sends back (nicknames).
pub fn without_username(name: &str, username: &str, s: &Settings) -> String {
    let (pre, post) = s.name_format.split_once("{nick}").unwrap_or(("", ""));
    let (pre, post) = (pre.replace("{username}", username), post.replace("{username}", username));
    name.strip_prefix(&pre).and_then(|n| n.strip_suffix(&post)).unwrap_or(name).into()
}

pub fn names(v: &mut Value, s: &Settings, st: &State) {
    if !s.plugins.show_me_your_name { return }
    let me = st.me.as_str();
    fn nick(m: &mut Value, key: &str, username: &str, s: &Settings) {
        if let Some(n) = m.s(key).filter(|n| !n.is_empty()) { let n = with_username(n, username, s); m[key] = n.into() }
    }
    if let (Some(id), Some(u)) = (v.s("id"), v.s("username").map(str::to_string)) {
        if id != me && v.get("discriminator").is_none_or(|d| d != "0000") {
            nick(v, "global_name", &u, s);
            if let Some(m) = v.get_mut("member").filter(|m| m.get("user").is_none()) { nick(m, "nick", &u, s) }
        }
        return;
    }
    // Messages and interactions carry the member next to its user.
    for who in ["author", "user"] {
        let Some((id, u)) = v.get(who).and_then(|a| Some((a.s("id")?.to_string(), a.s("username")?.to_string()))) else { continue };
        if id == me { continue }
        if let Some(m) = v.get_mut("member").filter(|m| m.get("user").is_none()) { nick(m, "nick", &u, s) }
        if who == "user" { nick(v, "nick", &u, s); nick(v, "nickname", &u, s) }
        return;
    }
    // Deduplicated lists (READY) refer to users by id only.
    if let Some(id) = v.s("user_id").or(v.s("id").filter(|_| v.get("nickname").is_some())).map(str::to_string) {
        if id != me { if let Some(u) = st.users.get(&id) { nick(v, "nick", &u.username, s); nick(v, "nickname", &u.username, s) } }
    }
}

/// Remembers under which names people are shown, after `names` had its say.
pub fn seen(v: &Value, st: &mut State) {
    let id = |v: &Value| v.s("id").map(str::to_string);
    let mut note = |n: Option<&str>, i: Option<String>| if let (Some(n), Some(i)) = (n.filter(|n| !n.is_empty()), i) { st.note_shown(n, &i) };
    if let Some(u) = v.s("username") { note(v.s("global_name").filter(|n| !n.is_empty()).or(Some(u)), id(v)) }
    let who = v.get("author").and_then(id).or(v.get("user").and_then(id)).or(v.s("user_id").map(Into::into)).or(v.s("username").and_then(|_| id(v)));
    note(v.s("nick"), who.clone());
    note(v.get("member").and_then(|m| m.s("nick")), who.clone());
    note(v.s("nickname"), who.or_else(|| id(v)));
}

fn platforms(cs: &Value) -> String {
    [("desktop", "🖥️"), ("web", "🌐"), ("mobile", "📱"), ("embedded", "🎮"), ("vr", "🥽")].iter()
        .filter(|(k, _)| cs.s(k).is_some_and(|x| x != "offline")).map(|(_, e)| *e).collect()
}

pub fn presence(v: &mut Value, s: &Settings, st: &State) {
    if !v.get("client_status").is_some_and(Value::is_object) || !v.get("activities").is_some_and(Value::is_array) { return }
    let id = v.get("user").and_then(|u| u.s("id")).or(v.s("user_id")).unwrap_or("");
    if id == st.me { return }
    let mut tag = if s.plugins.platform_indicators { platforms(&v["client_status"]) } else { String::new() };
    if s.plugins.user_voice_show {
        if let Some(c) = st.voice.get(id).and_then(|c| st.channel_names.get(c)) { tag += &format!("🔊 {c}"); }
    }
    if tag.is_empty() { return }
    let Some(acts) = v["activities"].as_array_mut() else { return };
    match acts.iter_mut().find(|a| a["type"] == 4) {
        Some(a) => { let old = a.s("state").unwrap_or("").to_string(); a["state"] = format!("{tag} {old}").trim_end().into() }
        None => acts.push(json!({ "id": "custom", "name": "Custom Status", "type": 4, "state": tag, "created_at": 0 })),
    }
}

/// `GET /users/{id}/profile`
pub fn profile(v: &mut Value, id: &str, s: &Settings, st: &State) {
    if !s.plugins.user_voice_show { return }
    let Some(ch) = st.voice.get(id) else { return };
    let place = st.channel_guild.get(ch).and_then(|g| st.guilds.get(g)).map_or(String::new(), |g| format!(" in **{}**", g.name));
    for k in ["user_profile", "user"] {
        if let Some(p) = v.get_mut(k).filter(|p| p.get("bio").is_some()) {
            let bio = p.s("bio").unwrap_or("").to_string();
            p["bio"] = format!("🔊 <#{ch}>{place}\n{bio}").trim_end().into();
        }
    }
}

pub fn sort_requests(d: &mut Value, s: &Settings) {
    if !s.plugins.sort_friend_requests { return }
    if let Some(r) = d.get_mut("relationships").and_then(Value::as_array_mut) {
        r.sort_by(|a, b| {
            let key = |x: &Value| matches!(x["type"].as_u64(), Some(3 | 4)).then(|| x.s("since").unwrap_or("").to_string());
            key(b).cmp(&key(a))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::rewrite;
    fn st() -> State { State { me: "1".into(), ..Default::default() } }

    #[test]
    fn names_everywhere_exactly_once() {
        let (s, mut st) = (Settings::default(), st());
        let mut v = json!({ "id": "50", "channel_id": "5", "content": "hi", "author": { "id": "2", "username": "bob", "global_name": "Bobby" },
            "member": { "nick": "Boss" }, "mentions": [{ "id": "3", "username": "eve", "global_name": null, "member": { "nick": "E" } }] });
        rewrite(&mut v, &s, &mut st, None);
        assert_eq!(v["author"]["global_name"], "Bobby (bob)");
        assert_eq!(v["member"]["nick"], "Boss (bob)");
        assert_eq!(v["mentions"][0]["member"]["nick"], "E (eve)");
        assert_eq!(v["mentions"][0]["global_name"], Value::Null);
        // Members that name their user by id, as in READY.
        let mut m = json!([{ "user_id": "2", "nick": "Boss" }, { "user_id": "404", "nick": "X" }]);
        rewrite(&mut m, &s, &mut st, None);
        assert_eq!((&m[0]["nick"], &m[1]["nick"]), (&json!("Boss (bob)"), &json!("X")));
        let mut m = json!({ "user": { "id": "2", "username": "bob", "global_name": "Bobby" }, "nick": "Boss" });
        rewrite(&mut m, &s, &mut st, None);
        assert_eq!(m["nick"], "Boss (bob)");
        // The state keeps the real name, and never the account's own.
        assert_eq!(st.users["2"].username, "bob");
        let mut me = json!({ "id": "1", "username": "me", "global_name": "Myself" });
        rewrite(&mut me, &s, &mut st, None);
        assert_eq!(me["global_name"], "Myself");
    }
    #[test]
    fn same_name_is_not_repeated_and_nicks_round_trip() {
        let s = Settings::default();
        assert_eq!(with_username("Kaede", "kaede_", &s), "Kaede");
        assert_eq!(with_username("★", "star", &s), "★ (star)");
        assert_eq!(without_username(&with_username("Boss", "bob", &s), "bob", &s), "Boss");
        assert_eq!(without_username("Other", "bob", &s), "Other");
    }
    #[test]
    fn platforms_go_in_the_custom_status() {
        let (s, mut st) = (Settings::default(), st());
        st.voice.insert("2".into(), "7".into());
        st.channel_names.insert("7".into(), "Lounge".into());
        let mut p = json!({ "user": { "id": "2" }, "client_status": { "desktop": "online", "mobile": "idle" }, "activities": [{ "type": 4, "state": "zzz" }] });
        presence(&mut p, &s, &st);
        assert_eq!(p["activities"][0]["state"], "🖥️📱🔊 Lounge zzz");
        let mut p = json!({ "user": { "id": "1" }, "client_status": { "desktop": "online" }, "activities": [] });
        presence(&mut p, &s, &st);
        assert_eq!(p["activities"], json!([]));
    }
    #[test]
    fn newest_requests_first_without_moving_friends() {
        let mut d = json!({ "relationships": [{ "id": "a", "type": 1 }, { "id": "b", "type": 3, "since": "2025-01-01" }, { "id": "c", "type": 3, "since": "2026-01-01" }] });
        sort_requests(&mut d, &Settings::default());
        assert_eq!(d["relationships"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect::<String>(), "cba");
    }
}
