//! ShowHiddenChannels, MemberCount, TypingIndicator, ForceOwnerCrown, ShowHiddenThings.
use crate::{cave::{self, Icon}, settings::Settings, state::*};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

const HISTORY: u64 = 1 << 16;
/// Everything that writes or connects. The client greys these out itself when they're denied.
const WRITE: u64 = 1 << 11 | 1 << 6 | 1 << 20 | 1 << 21 | 1 << 35 | 1 << 36 | 1 << 38 | 1 << 13 | 1 << 14 | 1 << 15 | 1 << 31 | 1 << 46 | 1 << 49;
pub const TYPING_SECS: u64 = 10;

fn hideable(ch: &Value) -> bool { matches!(ch["type"].as_u64(), Some(0 | 2 | 5 | 13 | 14 | 15 | 16)) }

/// ShowHiddenChannels: whether a hidden channel is wanted in the list.
fn wanted(ch: &Value, s: &Settings, st: &State) -> bool {
    let voice = matches!(ch["type"].as_u64(), Some(2 | 13));
    s.plugins.show_hidden_channels && match s.channel_filter.as_str() {
        "voice" => voice,
        "voice_with_users" => voice && st.voice.values().any(|c| Some(c.as_str()) == ch.s("id")),
        _ => true,
    }
}

/// Events for hidden channels that come into the list or leave it with the settings, or with who's in them.
pub fn recheck_hidden(s: &Settings, st: &mut State) -> Vec<Value> {
    let by = (s.plugins.show_hidden_channels, s.channel_filter.clone());
    if !(std::mem::take(&mut st.moved) && s.channel_filter == "voice_with_users") && by == st.listed_by { return vec![] }
    st.listed_by = by;
    let all: Vec<String> = st.hidden.iter().cloned().collect();
    all.iter().filter_map(|id| {
        let before = st.listed.contains(id);
        let e = channel_event(id, s, st);
        e.filter(|_| before != st.listed.contains(id))
    }).collect()
}

/// How a hidden channel's row looks: Vencord's two ways. A voice channel's gets its lock from Discord itself.
pub fn icons(id: &str, s: &Settings, st: &State) -> Vec<Icon> {
    if !st.listed.contains(id) { return vec![] }
    vec![if s.show_mode == "eye" { Icon { name: "EyeSlash", places: cave::END | cave::MUTED, size: 20, color: cave::PLAIN } }
        else { Icon { name: "Lock", places: cave::CHANNEL, size: 20, color: cave::PLAIN } }]
}

/// A channel as the client should see it.
pub fn view(ch: &Value, guild_id: &str, s: &Settings, st: &mut State) -> Value {
    let mut c = ch.clone();
    let id = c.s("id").unwrap_or("").to_string();
    let Some(g) = st.guilds.get(guild_id) else { return c };
    let hidden = hideable(&c) && g.permissions(guild_id, &st.me, &c) & VIEW_CHANNEL == 0;
    if hidden { st.hidden.insert(id.clone()); } else { st.hidden.remove(&id); }
    let listed = hidden && wanted(&c, s, st);
    if if listed { st.listed.insert(id.clone()) } else { st.listed.remove(&id) } { st.changed.insert(id); }
    if listed {
        if !c["permission_overwrites"].is_array() { c["permission_overwrites"] = json!([]) }
        let ow = c["permission_overwrites"].as_array_mut().unwrap();
        ow.retain(|o| o.s("id") != Some(&st.me));
        ow.push(json!({ "id": st.me, "type": 1, "allow": (VIEW_CHANNEL | HISTORY).to_string(), "deny": WRITE.to_string() }));
        // Without this every hidden channel would look unread forever.
        c["last_message_id"] = Value::Null;
    }
    c
}

fn compact(n: u64) -> String {
    let s = n.to_string();
    s.as_bytes().rchunks(3).rev().map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(",")
}

/// MemberCount: online ("?" if Discord hasn't said), all members, and how many are in voice channels this account can see.
pub fn counts(guild_id: &str, st: &State) -> Option<[String; 3]> {
    let g = st.guilds.get(guild_id).filter(|g| g.members > 0)?;
    let voice = st.voice.values().filter(|c| g.channels.get(*c).is_some_and(|c| g.permissions(guild_id, &st.me, c) & VIEW_CHANNEL != 0)).count();
    let online = g.listed.or(Some(g.online).filter(|n| *n > 0)).map_or("?".into(), compact);
    Some([online, compact(g.members), if voice > 0 { compact(voice as u64) } else { String::new() }])
}

/// Rewrites a guild's channel list in READY and GUILD_CREATE. The guild must already be noted.
pub fn guild(g: &mut Value, s: &Settings, st: &mut State) {
    let Some(id) = g.s("id").map(str::to_string) else { return };
    let Some(list) = g.get_mut("channels").and_then(Value::as_array_mut) else { return };
    for c in list.iter_mut() { *c = view(c, &id, s, st) }
}

/// CHANNEL_UPDATE events for every channel whose visibility changed with the account's roles.
pub fn refresh(guild_id: &str, s: &Settings, st: &mut State) -> Vec<Value> {
    let chans: Vec<Value> = st.guilds.get(guild_id).map(|g| g.channels.values().cloned().collect()).unwrap_or_default();
    chans.iter().filter_map(|c| {
        let id = c.s("id")?;
        let before = st.hidden.contains(id);
        let v = view(c, guild_id, s, st);
        (before != st.hidden.contains(id)).then(|| update(v, guild_id))
    }).collect()
}

pub fn update(mut c: Value, guild_id: &str) -> Value { c["guild_id"] = guild_id.into(); json!({ "op": 0, "t": "CHANNEL_UPDATE", "d": c }) }

/// The current look of one known channel, as an event.
pub fn channel_event(id: &str, s: &Settings, st: &mut State) -> Option<Value> {
    let gid = st.channel_guild.get(id)?.clone();
    let raw = st.guilds.get(&gid)?.channels.get(id)?.clone();
    Some(update(view(&raw, &gid, s, st), &gid))
}

pub fn typing_start(d: &Value, st: &mut State) {
    let (Some(c), Some(u)) = (d.s("channel_id"), d.s("user_id")) else { return };
    if u != st.me && st.channel_guild.contains_key(c) { st.typing.entry(c.into()).or_default().insert(u.into(), now_secs() + TYPING_SECS); }
}

pub fn typing_stop(channel: &str, user: &str, st: &mut State) { if let Some(t) = st.typing.get_mut(channel) { t.remove(user); } }

/// Which channels a server's notification settings mute.
pub fn note_muted(e: &Value, st: &mut State) {
    let Some(g) = e.s("guild_id") else { return };
    st.muted.insert(g.into(), e.list("channel_overrides").iter().filter(|o| o["muted"] == true).filter_map(|o| Some(o.s("channel_id")?.into())).collect());
}

/// The channels whose rows get typing dots, if they aren't the same as last time, and events that make Discord draw the changed ones again.
pub fn typing(s: &Settings, st: &mut State) -> Option<(Vec<u64>, Vec<Value>)> {
    let now = now_secs();
    st.typing.retain(|_, t| { t.retain(|_, e| *e > now); !t.is_empty() });
    let seen = |c: &str, t: &HashMap<String, u64>| (s.typing_in_current_channel || st.open.as_deref() != Some(c))
        && (s.typing_in_muted_channels || !st.channel_guild.get(c).and_then(|g| st.muted.get(g)).is_some_and(|m| m.contains(c)))
        && t.keys().any(|u| { let r = st.relations.get(u).copied().unwrap_or_default(); (s.typing_by_blocked_users || r.0 != 2) && (s.typing_by_ignored_users || !r.1) });
    let dots: BTreeSet<String> = st.typing.iter().filter(|(c, t)| s.plugins.typing_indicator && seen(c, t)).map(|t| t.0.clone()).collect();
    if dots == st.dots { return None }
    let old = std::mem::replace(&mut st.dots, dots);
    let changed: Vec<String> = old.symmetric_difference(&st.dots).cloned().collect();
    Some((st.dots.iter().filter_map(|c| c.parse().ok()).collect(), changed.iter().filter_map(|c| channel_event(c, s, st)).collect()))
}

/// GUILD_MEMBER_LIST_UPDATE: counts, the owner's crown, and timeouts.
pub fn member_list(d: &mut Value, s: &Settings, st: &mut State) {
    let Some(g) = d.s("guild_id").and_then(|g| st.guilds.get_mut(g)) else { return };
    if let Some(n) = d["member_count"].as_u64() { g.members = n }
    if let Some(n) = d["online_count"].as_u64() { g.online = n }
    // How many of them can see the open channel.
    let groups = d.list("groups");
    if !groups.is_empty() { g.listed = Some(groups.iter().filter(|g| g.s("id") != Some("offline")).filter_map(|g| g["count"].as_u64()).sum()) }
    let owner = g.owner_id.clone();
    fn members(v: &mut Value, f: &mut dyn FnMut(&mut Value)) {
        match v {
            Value::Array(a) => a.iter_mut().for_each(|x| members(x, f)),
            Value::Object(o) => for (k, x) in o.iter_mut() { if k == "member" && x.get("user").is_some() { f(x) } else if matches!(k.as_str(), "item" | "items") { members(x, f) } },
            _ => {}
        }
    }
    let now = iso_from_secs(now_secs());
    if let Some(ops) = d.get_mut("ops") {
        members(ops, &mut |m| {
            let u = &m["user"];
            let mut marks = String::new();
            if s.plugins.force_owner_crown && u.s("id") == Some(&owner) { marks += " 👑" }
            if s.plugins.show_hidden_things && m.s("communication_disabled_until").is_some_and(|t| t > now.as_str()) { marks += " ⏳" }
            if marks.is_empty() { return }
            let name = m.s("nick").or(u.s("global_name")).or(u.s("username")).unwrap_or("").to_string();
            m["nick"] = (name + &marks).into();
        });
    }
}

/// The messages of a hidden channel: what Discord told about it.
pub fn local_history(channel: &str, s: &Settings, st: &mut State) -> Option<Value> {
    if !s.plugins.show_hidden_channels || !st.hidden.contains(channel) { return None }
    let gid = st.channel_guild.get(channel)?;
    let g = st.guilds.get(gid)?;
    let c = g.channels.get(channel)?;
    let mut f = vec![field("Created", format!("<t:{}:f>", snowflake_secs(channel)))];
    if let Some(t) = c.s("topic").filter(|t| !t.is_empty()) { f.push(json!({ "name": "Topic", "value": t.chars().take(1000).collect::<String>(), "inline": false })) }
    if let Some(l) = c.s("last_message_id") { f.push(field(if matches!(c["type"].as_u64(), Some(15 | 16)) { "Last post" } else { "Last message" }, format!("<t:{}:R>", snowflake_secs(l)))) }
    if let Some(p) = c.s("last_pin_timestamp") { f.push(field("Last pin", p.get(..10).unwrap_or(p).into())) }
    if let Some(n) = c["rate_limit_per_user"].as_u64().filter(|n| *n > 0) { f.push(field("Slowmode", format!("{n} s"))) }
    if let Some(n) = c["bitrate"].as_u64().filter(|_| matches!(c["type"].as_u64(), Some(2 | 13))) { f.push(field("Bitrate", format!("{} kbps", n / 1000))) }
    if let Some(n) = c["user_limit"].as_u64().filter(|n| *n > 0) { f.push(field("User limit", n.to_string())) }
    if c["nsfw"] == true { f.push(field("Age-restricted", "Yes".into())) }
    let allowed: Vec<String> = c.list("permission_overwrites").iter().filter(|o| bits(o.get("allow")) & VIEW_CHANNEL != 0)
        .filter_map(|o| Some(if bits(o.get("type")) == 1 { format!("<@{}>", o.s("id")?) } else { format!("<@&{}>", o.s("id")?) })).take(40).collect();
    f.push(json!({ "name": "Who can see it", "value": if allowed.is_empty() { "Only admins".into() } else { allowed.join(" ") }, "inline": false }));
    let m = local_message(channel, "", json!({ "flags": 0, "embeds": [{ "type": "rich", "title": c.s("name").unwrap_or(""), "description": "You don't have access to this channel. Discord sent its details, but never its messages.", "color": 0xf5a9b8, "fields": f }] }));
    let m = backdate(m, channel);
    st.local.insert(m.s("id")?.into(), channel.into());
    Some(json!([m]))
}

/// As old as its channel, so it never makes the channel look unread.
fn backdate(mut m: Value, channel: &str) -> Value {
    m["id"] = (channel.parse::<u64>().unwrap_or(0) + 1).to_string().into();
    m["timestamp"] = iso_from_secs(snowflake_secs(channel)).into();
    m
}

fn field(name: &str, value: String) -> Value { json!({ "name": name, "value": value, "inline": true }) }

/// Lazy-load requests must not name channels Discord knows the account can't open.
pub fn strip_hidden(d: &mut Value, st: &State) {
    let drop = |id: &str| st.hidden.contains(id);
    match d {
        Value::Object(o) => for (k, v) in o.iter_mut() {
            if k == "channels" { if let Some(c) = v.as_object_mut() { c.retain(|id, _| !drop(id)); continue } }
            strip_hidden(v, st);
        },
        Value::Array(a) => { a.retain(|v| !v.as_str().is_some_and(drop)); a.iter_mut().for_each(|v| strip_hidden(v, st)) }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (Settings, State, Value) {
        let mut st = State { me: "5".into(), ..Default::default() };
        let g = json!({ "id": "175928847299117063", "member_count": 12345, "properties": { "name": "S", "owner_id": "9", "icon": "a_x" },
            "roles": [{ "id": "175928847299117063", "permissions": "1024" }, { "id": "2", "permissions": "0" }],
            "channels": [{ "id": "175928847299117100", "type": 0, "name": "open", "permission_overwrites": [] },
                { "id": "175928847299117200", "type": 0, "name": "staff", "topic": "t", "last_message_id": "175928847299117300", "permission_overwrites": [{ "id": "175928847299117063", "type": 0, "allow": "0", "deny": "1024" }, { "id": "2", "type": 0, "allow": "1024", "deny": "0" }] },
                { "id": "175928847299117400", "type": 4, "name": "cat", "permission_overwrites": [{ "id": "175928847299117063", "type": 0, "allow": "0", "deny": "1024" }] }] });
        st.note_guild(&g);
        (Settings::default(), st, g)
    }
    const G: &str = "175928847299117063";

    #[test]
    fn hidden_channels_are_listed_and_explained() {
        let (s, mut st, mut g) = setup();
        guild(&mut g, &s, &mut st);
        let c = g["channels"].as_array().unwrap();
        assert_eq!(icons("175928847299117200", &s, &st).iter().map(|i| i.name).collect::<Vec<_>>(), ["Lock"]);
        assert!(icons("175928847299117100", &s, &st).is_empty());
        assert_eq!(c.iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(), ["open", "staff", "cat"]);
        // What the client computes from the result: visible, but read-only.
        let p = st.guilds[G].permissions(G, "5", &c[1]);
        assert!(p & VIEW_CHANNEL != 0 && p & (1 << 11) == 0 && c[1]["last_message_id"].is_null());
        let m = local_history("175928847299117200", &s, &mut st).unwrap();
        assert!(m[0]["embeds"][0]["fields"].to_string().contains("<@&2>"));
        assert!(local_history("175928847299117100", &s, &mut st).is_none());
    }
    #[test]
    fn the_filter_decides_which_hidden_channels_are_listed() {
        let (mut s, mut st, mut g) = setup();
        let v = "175928847299117201";
        let mut c = g["channels"][1].clone();
        (c["id"], c["type"]) = (v.into(), 2.into());
        g["channels"].as_array_mut().unwrap().push(c);
        st.note_guild(&g);
        guild(&mut g, &s, &mut st);
        recheck_hidden(&s, &mut st);
        assert!(st.listed.len() == 2 && recheck_hidden(&s, &mut st).is_empty());
        s.channel_filter = "voice".into();
        assert!(recheck_hidden(&s, &mut st).len() == 1 && st.listed.contains(v));
        s.channel_filter = "voice_with_users".into();
        assert!(recheck_hidden(&s, &mut st).len() == 1 && st.listed.is_empty() && st.hidden.len() == 2);
        st.note_voice(&json!({ "user_id": "3", "channel_id": v }));
        assert!(recheck_hidden(&s, &mut st).len() == 1 && st.listed.contains(v));
        s.plugins.show_hidden_channels = false;
        assert!(recheck_hidden(&s, &mut st).len() == 1 && st.listed.is_empty());
    }
    #[test]
    fn gaining_a_role_reveals_the_channel() {
        let (s, mut st, mut g) = setup();
        guild(&mut g, &s, &mut st);
        st.guilds.get_mut(G).unwrap().my_roles = vec!["2".into()];
        let u = refresh(G, &s, &mut st);
        assert!(u.len() == 1 && u[0]["d"]["name"] == "staff" && u[0]["d"]["guild_id"] == G && refresh(G, &s, &mut st).is_empty());
    }
    #[test]
    fn typing_dots_come_and_go() {
        let (mut s, mut st, _) = setup();
        let c = "175928847299117100";
        let d = json!({ "channel_id": c, "user_id": "3" });
        typing_start(&d, &mut st);
        let (ids, e) = typing(&s, &mut st).unwrap();
        assert!(ids == [175928847299117100] && e.len() == 1 && e[0]["d"]["name"] == "open" && typing(&s, &mut st).is_none());
        typing_stop(c, "3", &mut st);
        assert!(typing(&s, &mut st).unwrap().0.is_empty());
        // Neither blocked people nor muted channels, unless wanted.
        typing_start(&d, &mut st);
        st.note_relation(&json!({ "id": "3", "type": 2 }));
        assert!(typing(&s, &mut st).is_none());
        s.typing_by_blocked_users = true;
        note_muted(&json!({ "guild_id": G, "channel_overrides": [{ "channel_id": c, "muted": true }] }), &mut st);
        assert!(typing(&s, &mut st).is_none());
        s.typing_in_muted_channels = true;
        assert!(typing(&s, &mut st).is_some());
        st.typing.get_mut(c).unwrap().insert("3".into(), 0);
        assert!(typing(&s, &mut st).unwrap().0.is_empty());
    }
    #[test]
    fn requests_never_mention_hidden_channels() {
        let (s, mut st, mut g) = setup();
        guild(&mut g, &s, &mut st);
        let mut d = json!({ "subscriptions": { G: { "channels": { "175928847299117200": [[0, 99]], "175928847299117100": [[0, 99]] } } } });
        strip_hidden(&mut d, &st);
        assert_eq!(d["subscriptions"][G]["channels"].as_object().unwrap().keys().collect::<Vec<_>>(), ["175928847299117100"]);
    }
    #[test]
    fn member_list_counts_and_marks() {
        let (s, mut st, _) = setup();
        let mut d = json!({ "guild_id": G, "member_count": 20000, "online_count": 4, "groups": [{ "id": "2", "count": 1 }, { "id": "online", "count": 1 }, { "id": "offline", "count": 7 }], "ops": [{ "op": "SYNC", "items": [{ "group": { "id": "online" } }, { "member": { "user": { "id": "9", "username": "own" }, "nick": null } }, { "member": { "user": { "id": "3", "username": "x" }, "nick": "N", "communication_disabled_until": "2999-01-01" } }] }] });
        assert_eq!(counts(G, &st).unwrap(), ["?", "12,345", ""]);
        member_list(&mut d, &s, &mut st);
        // Only voice channels the account can see count.
        for (u, c) in [("7", "175928847299117100"), ("8", "175928847299117200")] { st.voice.insert(u.into(), c.into()); }
        assert_eq!(counts(G, &st).unwrap(), ["2", "20,000", "1"]);
        assert_eq!(d["ops"][0]["items"][1]["member"]["nick"], "own 👑");
        assert_eq!(d["ops"][0]["items"][2]["member"]["nick"], "N ⏳");
    }
}
