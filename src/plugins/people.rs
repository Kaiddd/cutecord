//! ShowMeYourName, PlatformIndicators, UserVoiceShow, SortFriendRequests.
use crate::{
    cave::{self, Icon, Room},
    settings::Settings,
    shapes,
    state::{Json, State, VIEW_CHANNEL},
};
use serde_json::{json, Value};

pub(super) const CONNECT: u64 = 1 << 20;

fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub fn with_username(nick: &str, username: &str, s: &Settings) -> String {
    let (a, b) = (plain(nick), plain(username));
    // "Kaede" / "kaede_" is the same name twice; an all-symbol nick still needs its username.
    if a == b && !a.is_empty() || username.is_empty() {
        return nick.into();
    }
    format(s).replace("{nick}", nick).replace("{username}", username)
}
fn format(s: &Settings) -> &str {
    match &*s.name_mode {
        "nick-user" => "{nick} ({username})",
        "user" => "{username}",
        "nick" => "{nick}",
        _ => "{username} ({nick})",
    }
}

/// Undoes `with_username`, for text the user edits and sends back (nicknames).
pub fn without_username(name: &str, username: &str, s: &Settings) -> String {
    let (pre, post) = format(s).split_once("{nick}").unwrap_or(("", ""));
    let (pre, post) = (pre.replace("{username}", username), post.replace("{username}", username));
    name.strip_prefix(&pre).and_then(|n| n.strip_suffix(&post)).unwrap_or(name).into()
}

/// Without our code where Discord draws authors, names are different everywhere.
pub fn names(v: &mut Value, s: &Settings, st: &State) {
    if !s.plugins.show_me_your_name || !st.names_everywhere {
        return;
    }
    let me = st.me.as_str();
    fn nick(m: &mut Value, key: &str, username: &str, s: &Settings) {
        if let Some(n) = m.s(key).filter(|n| !n.is_empty()) {
            let n = with_username(n, username, s);
            m[key] = n.into()
        }
    }
    if let (Some(id), Some(u)) = (v.s("id"), v.s("username").map(str::to_string)) {
        if id != me && v.get("discriminator").is_none_or(|d| d != "0000") {
            nick(v, "global_name", &u, s);
            if let Some(m) = v.get_mut("member").filter(|m| m.get("user").is_none()) {
                nick(m, "nick", &u, s)
            }
        }
        return;
    }
    // Messages and interactions carry the member next to its user.
    for who in ["author", "user"] {
        let Some((id, u)) = v.get(who).and_then(|a| Some((a.s("id")?.to_string(), a.s("username")?.to_string()))) else { continue };
        if id == me {
            continue;
        }
        if let Some(m) = v.get_mut("member").filter(|m| m.get("user").is_none()) {
            nick(m, "nick", &u, s)
        }
        if who == "user" {
            nick(v, "nick", &u, s);
            nick(v, "nickname", &u, s)
        }
        return;
    }
    // Deduplicated lists (READY) refer to users by id only.
    if let Some(id) = v.s("user_id").or(v.s("id").filter(|_| v.get("nickname").is_some())).map(str::to_string) {
        if id != me {
            if let Some(u) = st.users.get(&id) {
                nick(v, "nick", &u.username, s);
                nick(v, "nickname", &u.username, s)
            }
        }
    }
}

/// Remembers under which names people are shown, after `names` had its say.
pub fn seen(v: &Value, st: &mut State) {
    let id = |v: &Value| v.s("id").map(str::to_string);
    let mut note = |n: Option<&str>, i: Option<String>| {
        if let (Some(n), Some(i)) = (n.filter(|n| !n.is_empty()), i) {
            st.note_shown(n, &i)
        }
    };
    if let Some(u) = v.s("username") {
        note(v.s("global_name").filter(|n| !n.is_empty()).or(Some(u)), id(v))
    }
    let who = v.get("author").and_then(id).or(v.get("user").and_then(id)).or(v.s("user_id").map(Into::into)).or(v.s("username").and_then(|_| id(v)));
    note(v.s("nick"), who.clone());
    note(v.get("member").and_then(|m| m.s("nick")), who.clone());
    note(v.s("nickname"), who.or_else(|| id(v)));
}

/// PlatformIndicators, UserVoiceShow: remembers what the icons next to a name depend on.
pub fn presence(v: &Value, st: &mut State) {
    let Some(id) = v.get("user").and_then(|u| u.s("id")).or(v.s("user_id")) else { return };
    if let Some(a) = v.get("activities").and_then(Value::as_array) {
        match doing(a) {
            Some(t) => {
                st.doing.insert(id.into(), t);
            }
            None => {
                st.doing.remove(id);
            }
        }
    }
    let Some(d) = v.get("client_status").filter(|d| d.is_object()) else { return };
    if id != st.me && st.devices.get(id) != Some(d) {
        st.devices.insert(id.into(), d.clone());
        st.changed.insert(id.into());
    }
}

/// A custom status, or else what somebody plays, streams, listens to or watches.
fn doing(all: &[Value]) -> Option<String> {
    let kind = |a: &Value| a["type"].as_u64();
    if let Some(a) = all.iter().find(|a| kind(a) == Some(4)) {
        let e = &a["emoji"];
        let e = e.s("name").map(|n| if e.s("id").is_some() { format!(":{n}:") } else { n.into() });
        let t: Vec<String> = e.into_iter().chain(a.s("state").map(Into::into)).filter(|t| !t.is_empty()).collect();
        if !t.is_empty() {
            return Some(t.join(" "));
        }
    }
    let a = all.iter().find(|a| matches!(kind(a), Some(0..=3 | 5)))?;
    let what = match kind(a)? {
        0 => "Playing",
        1 => "Streaming",
        2 => "Listening to",
        3 => "Watching",
        _ => "Competing in",
    };
    Some(format!("{what} {}", a.s("name")?))
}

/// Your own devices come as sessions. Of several on one kind of device the most active one counts.
pub fn sessions(list: &[Value], st: &mut State) {
    let mut d = json!({});
    let mut list: Vec<&Value> = list.iter().collect();
    list.sort_by_key(|x| match x.s("status") {
        Some("online") => 2,
        Some("idle") => 1,
        _ => 0,
    });
    for x in list {
        if let (Some(c), Some(s)) = (x["client_info"].s("client"), x.s("status").filter(|_| x.s("session_id") != Some("all"))) {
            d[c] = s.into()
        }
    }
    st.devices.insert(st.me.clone(), d);
    st.changed.insert(st.me.clone());
}

/// The icons next to somebody's name.
pub fn icons(id: &str, s: &Settings, st: &State) -> Vec<Icon> {
    let mut out = vec![];
    if s.plugins.platform_indicators && !st.users.get(id).is_some_and(|u| u.bot) {
        // In the order Discord has them in.
        for (name, status) in st.devices.get(id).and_then(|d| d.as_object()).into_iter().flatten() {
            let Some(name) = shapes::PLATFORMS.iter().map(|p| p.0).find(|p| p == name) else { continue };
            let phone = name == "mobile";
            let color = match status.as_str() {
                Some("online") => 0x45a366,
                Some("idle") => 0xffc04e,
                Some("dnd") => 0xda3e44,
                Some("invisible") => 0x80848e,
                _ => continue,
            };
            if s.platform_in_list {
                out.push(Icon { name, places: cave::MEMBERS | cave::DMS, size: if phone { 14 } else { 17 }, color })
            }
            let places = if s.platform_in_messages { cave::MESSAGES } else { 0 } | if s.platform_as_badges { cave::BADGES } else { 0 };
            if places != 0 {
                out.push(Icon { name, places, size: if phone { 17 } else { 20 }, color })
            }
        }
    }
    if s.plugins.user_voice_show {
        // Vencord doesn't tell about channels you can't see without ShowHiddenChannels.
        if let Some(c) = st.voice.get(id).filter(|c| s.plugins.show_hidden_channels || !hidden(c, st)) {
            let name = match st.silent.get(id) {
                _ if locked(c, st) => "VoiceLock",
                Some(true) => "HeadphonesSlash",
                Some(false) => "MicrophoneSlash",
                None => "VoiceNormal",
            };
            if s.voice_in_member_list {
                out.push(Icon { name, places: cave::MEMBERS | cave::DMS, size: 16, color: cave::PLAIN })
            }
            if s.voice_in_profile {
                out.push(Icon { name, places: cave::PROFILE, size: 16, color: cave::PLAIN })
            }
            if s.voice_in_messages {
                out.push(Icon { name, places: cave::MESSAGES, size: 20, color: cave::PLAIN })
            }
        }
    }
    out
}

/// Whether it's a server's channel that you can't see.
fn hidden(c: &str, st: &State) -> bool {
    st.channel_guild.get(c).and_then(|g| {
        let x = st.guilds.get(g)?;
        Some(x.permissions(g, &st.me, x.channels.get(c)?) & VIEW_CHANNEL == 0)
    }) == Some(true)
}

/// Whether it's a server's channel that you can't join. No where that isn't known: Discord says so itself then.
pub fn locked(c: &str, st: &State) -> bool {
    st.channel_guild.get(c).and_then(|g| {
        let x = st.guilds.get(g).filter(|x| x.known(g, &st.me))?;
        Some(x.permissions(g, &st.me, x.channels.get(c)?) & (VIEW_CHANNEL | CONNECT) != VIEW_CHANNEL | CONNECT)
    }) == Some(true)
}

/// UserVoiceShow: what the icon of somebody in a voice channel says about it. Empty when nobody is there anymore.
pub fn about_voice(c: &str, st: &State, cdn: &str) -> Room {
    let mut who: Vec<_> =
        st.voice.iter().filter(|v| v.1 == c).map(|v| (st.users.get(v.0).map_or("Unknown User", |u| u.name.as_deref().unwrap_or(&u.username)), v.0)).collect();
    if who.is_empty() {
        return Room::default();
    }
    who.sort_by_key(|n| (n.0.to_lowercase(), n.1));
    // Up to 13; with more, the last place says how many.
    let all = who.len();
    if all > 13 {
        who.truncate(12)
    }
    let more = all - who.len();
    let g = st.channel_guild.get(c).and_then(|g| Some((g, st.guilds.get(g)?)));
    let raw = g.and_then(|g| g.1.channels.get(c));
    let stage = raw.is_some_and(|c| c["type"] == 13);
    let title = if hidden(c, st) { format!("In a hidden {} channel", if stage { "stage" } else { "voice" }) } else { "In Voice Chat".into() };
    let channel = raw.and_then(|r| r.s("name")).or(st.channel_names.get(c).map(String::as_str)).unwrap_or_default().to_string();
    let name = match g {
        Some((_, g)) if !channel.is_empty() => format!("{channel} ({})", g.name),
        _ => channel.clone(),
    };
    let locked = locked(c, st);
    // Like Discord's in mentions. Calls in direct messages have none.
    let icon = if raw.is_none() {
        ""
    } else if locked {
        "Lock"
    } else if stage {
        "Stage"
    } else {
        "VoiceNormal"
    };
    let (names, rest) = (who.iter().map(|w| w.0).collect::<Vec<_>>().join(", "), if more > 0 { format!(" +{more}") } else { String::new() });
    let text = [&title, &name, &(names + &rest)].into_iter().filter(|t| !t.is_empty()).map(String::as_str).collect::<Vec<_>>().join("\n");
    let avatars = who
        .iter()
        .map(|(_, id)| {
            let g = g.map_or("", |g| g.0);
            super::channels::small(id, g, st.member_avatars.get(&(g.to_string(), id.to_string())), st, cdn)
        })
        .collect();
    Room { text, title, name, channel, icon, locked, avatars, more }
}

pub fn sort_requests(d: &mut Value, s: &Settings) {
    if !s.plugins.sort_friend_requests {
        return;
    }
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
    fn st() -> State {
        State { me: "1".into(), ..Default::default() }
    }

    #[test]
    fn it_is_known_since_when_people_are_in_voice() {
        let mut st = State::default();
        let at = |c: Value, t: Value| json!({ "user_id": "2", "channel_id": c, "connected_at": t });
        // Somebody who already was there, without when that began; then with, in milliseconds or seconds.
        st.voice(&at(json!("7"), Value::Null), false);
        assert!(st.since.is_empty());
        st.note_voice(&at(json!("7"), Value::Null));
        assert!(st.since.is_empty());
        for t in [1_700_000_000_000u64, 1_700_000_000] {
            st.voice(&at(json!("7"), json!(t)), false);
            assert_eq!(st.since["2"], 1_700_000_000)
        }
        // Muting doesn't begin it anew, but another channel does.
        st.note_voice(&at(json!("7"), Value::Null));
        assert_eq!(st.since["2"], 1_700_000_000);
        st.note_voice(&at(json!("8"), Value::Null));
        assert!(crate::state::now_secs() - st.since["2"] < 5);
        st.note_voice(&at(Value::Null, Value::Null));
        assert!(st.since.is_empty());
    }
    #[test]
    fn names_everywhere_exactly_once() {
        let (s, mut st) = (Settings { name_mode: "nick-user".into(), ..Default::default() }, State { names_everywhere: true, ..st() });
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
        // Discord's own names when it can draw the others itself.
        st.names_everywhere = false;
        let mut v = json!({ "id": "3", "username": "eve", "global_name": "Eve" });
        rewrite(&mut v, &s, &mut st, None);
        assert_eq!(v["global_name"], "Eve");
        assert_eq!(st.shown["Eve"], ["3"]);
    }
    #[test]
    fn same_name_is_not_repeated_and_nicks_round_trip() {
        let s = Settings::default();
        assert_eq!(with_username("Kaede", "kaede_", &s), "Kaede");
        assert_eq!(with_username("★", "star", &s), "star (★)");
        for (mode, want) in [("nick-user", "Boss (bob)"), ("user", "bob"), ("nick", "Boss")] {
            assert_eq!(with_username("Boss", "bob", &Settings { name_mode: mode.into(), ..Default::default() }), want)
        }
        assert_eq!(without_username(&with_username("Boss", "bob", &s), "bob", &s), "Boss");
        assert_eq!(without_username("Other", "bob", &s), "Other");
    }
    #[test]
    fn a_device_is_an_icon_in_the_colour_of_its_status() {
        let (mut s, mut st) = (Settings::default(), st());
        let list = |id: &str, place: u8, s: &Settings, st: &State| {
            icons(id, s, st).iter().filter(|i| i.places & place != 0).map(|i| (i.name, i.color, i.size)).collect::<Vec<_>>()
        };
        presence(&json!({ "user": { "id": "2" }, "client_status": { "desktop": "dnd", "mobile": "idle", "web": "offline" }, "activities": [] }), &mut st);
        assert!(st.changed.contains("2"));
        for place in [cave::MEMBERS, cave::DMS] {
            assert_eq!(list("2", place, &s, &st), [("desktop", 0xda3e44, 17), ("mobile", 0xffc04e, 14)])
        }
        for place in [cave::MESSAGES, cave::BADGES] {
            assert_eq!(list("2", place, &s, &st), [("desktop", 0xda3e44, 20), ("mobile", 0xffc04e, 17)])
        }
        s.platform_in_messages = false;
        assert!(list("2", cave::MESSAGES, &s, &st).is_empty() && [cave::DMS, cave::BADGES].iter().all(|p| list("2", *p, &s, &st).len() == 2));
        s.platform_as_badges = false;
        assert!(list("2", cave::BADGES, &s, &st).is_empty());
        s.platform_in_messages = true;
        sessions(
            &[
                json!({ "session_id": "all", "status": "dnd", "client_info": { "client": "unknown" } }),
                json!({ "session_id": "a", "status": "online", "client_info": { "client": "web" } }),
            ],
            &mut st,
        );
        assert_eq!(icons("1", &s, &st).iter().map(|i| i.name).collect::<Vec<_>>(), ["web"; 2]);
        let one = |c: &str, s: &str| json!({ "session_id": "a", "status": s, "client_info": { "client": c } });
        for (all, want) in [
            (vec![one("web", "online"), one("desktop", "idle"), one("web", "dnd")], vec![("web", 0x45a366, 20), ("desktop", 0xffc04e, 20)]),
            (vec![one("mobile", "invisible")], vec![("mobile", 0x80848e, 17)]),
        ] {
            sessions(&all, &mut st);
            assert_eq!(list("1", cave::BADGES, &Settings { platform_as_badges: true, ..Default::default() }, &st), want);
        }
        st.users.entry("2".into()).or_default().bot = true;
        assert!(icons("2", &s, &st).is_empty());
        let voice = |mute: bool| json!({ "user_id": "2", "channel_id": "7", "self_mute": mute });
        st.note_voice(&voice(false));
        assert_eq!(
            [cave::MEMBERS, cave::DMS, cave::MESSAGES].map(|p| list("2", p, &s, &st)),
            [vec![("VoiceNormal", cave::PLAIN, 16)], vec![("VoiceNormal", cave::PLAIN, 16)], vec![("VoiceNormal", cave::PLAIN, 20)]]
        );
        st.note_voice(&voice(true));
        for place in [cave::MEMBERS, cave::PROFILE] {
            assert_eq!(list("2", place, &s, &st), [("MicrophoneSlash", cave::PLAIN, 16)])
        }
        s.voice_in_profile = false;
        assert!(list("2", cave::PROFILE, &s, &st).is_empty());
        s.voice_in_member_list = false;
        assert_eq!(list("2", cave::MEMBERS | cave::DMS | cave::MESSAGES, &s, &st), [("MicrophoneSlash", cave::PLAIN, 20)]);
    }
    #[test]
    fn a_voice_icon_says_where_somebody_is() {
        let (mut s, mut st) = (Settings::default(), st());
        let mut g = crate::state::Guild { name: "Server".into(), knows_me: true, ..Default::default() };
        g.roles.insert("9".into(), json!({ "permissions": "1049600" }));
        g.channels.insert("7".into(), json!({ "id": "7", "type": 2, "name": "General" }));
        st.guilds.insert("9".into(), g);
        st.channel_guild.insert("7".into(), "9".into());
        for (i, n) in [("2", "bob"), ("3", "Alice")] {
            let u = st.users.entry(i.into()).or_default();
            u.username = n.into();
            st.note_voice(&json!({ "user_id": i, "channel_id": "7" }));
        }
        st.users.get_mut("2").unwrap().name = Some("Bobby".into());
        let about_voice = |c: &str, st: &State| about_voice(c, st, "https://cdn");
        let room = about_voice("7", &st);
        assert_eq!(
            (&*room.text, &*room.title, &*room.name, room.locked, room.more),
            ("In Voice Chat\nGeneral (Server)\nAlice, Bobby", "In Voice Chat", "General (Server)", false, 0)
        );
        assert_eq!((&*room.channel, room.icon), ("General", "VoiceNormal"));
        assert_eq!(room.avatars, ["https://cdn/embed/avatars/0.png"; 2]);
        for i in 10..22 {
            st.note_voice(&json!({ "user_id": i.to_string(), "channel_id": "7" }))
        }
        assert!(about_voice("7", &st).avatars.len() == 12 && about_voice("7", &st).more == 2);
        assert!(about_voice("7", &st).text.ends_with("Alice, Bobby, Unknown User, Unknown User, Unknown User, Unknown User, Unknown User, Unknown User, Unknown User, Unknown User, Unknown User, Unknown User +2"));
        for i in 10..22 {
            st.note_voice(&json!({ "user_id": i.to_string(), "channel_id": null }))
        }
        // One you can't see is only told with ShowHiddenChannels.
        st.guilds.get_mut("9").unwrap().roles.insert("9".into(), json!({ "permissions": "0" }));
        s.plugins.show_hidden_channels = false;
        assert!(icons("2", &s, &st).is_empty());
        s.plugins.show_hidden_channels = true;
        assert!(!icons("2", &s, &st).is_empty() && locked("7", &st) && !locked("8", &st));
        assert!(about_voice("7", &st).locked && about_voice("7", &st).icon == "Lock");
        assert_eq!(about_voice("7", &st).text, "In a hidden voice channel\nGeneral (Server)\nAlice, Bobby");
        let g = st.guilds.get_mut("9").unwrap();
        g.roles.insert("9".into(), json!({ "permissions": "1049600" }));
        g.channels.get_mut("7").unwrap()["type"] = json!(13);
        assert_eq!(about_voice("7", &st).icon, "Stage");
        // Somebody who moves changes both channels.
        st.rooms.clear();
        st.note_voice(&json!({ "user_id": "2", "channel_id": "8" }));
        assert!(st.rooms.len() == 2 && about_voice("8", &st).text == "In Voice Chat\nBobby");
        // A call in a direct message.
        st.channel_names.insert("8".into(), "Alice".into());
        let call = about_voice("8", &st);
        assert_eq!((&*call.name, &*call.channel, call.icon), ("Alice", "Alice", ""));
        st.note_voice(&json!({ "user_id": "2", "channel_id": null }));
        assert_eq!(about_voice("8", &st), Room::default());
    }
    #[test]
    fn newest_requests_first_without_moving_friends() {
        let mut d = json!({ "relationships": [{ "id": "a", "type": 1 }, { "id": "b", "type": 3, "since": "2025-01-01" }, { "id": "c", "type": 3, "since": "2026-01-01" }] });
        sort_requests(&mut d, &Settings::default());
        assert_eq!(d["relationships"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect::<String>(), "cba");
    }
}
