//! ShowHiddenChannels, MemberCount / ServerInfo, TypingIndicator, ForceOwnerCrown, ShowHiddenThings.
use crate::{settings::Settings, state::*};
use serde_json::{json, Value};

const HISTORY: u64 = 1 << 16;
/// Everything that writes or connects. The client greys these out itself when they're denied.
const WRITE: u64 = 1 << 11 | 1 << 6 | 1 << 20 | 1 << 21 | 1 << 35 | 1 << 36 | 1 << 38 | 1 << 13 | 1 << 14 | 1 << 15 | 1 << 31 | 1 << 46 | 1 << 49;
pub const TYPING_SECS: u64 = 10;

fn hideable(ch: &Value) -> bool { matches!(ch["type"].as_u64(), Some(0 | 2 | 5 | 13 | 14 | 15 | 16)) }

/// A channel as the client should see it.
pub fn view(ch: &Value, guild_id: &str, s: &Settings, st: &mut State) -> Value {
    let mut c = ch.clone();
    let id = c.s("id").unwrap_or("").to_string();
    let Some(g) = st.guilds.get(guild_id) else { return c };
    let hidden = hideable(&c) && g.permissions(guild_id, &st.me, &c) & VIEW_CHANNEL == 0;
    if hidden { st.hidden.insert(id.clone()); } else { st.hidden.remove(&id); }
    let mut name = c.s("name").unwrap_or("").to_string();
    if hidden && s.plugins.show_hidden_channels {
        if !c["permission_overwrites"].is_array() { c["permission_overwrites"] = json!([]) }
        let ow = c["permission_overwrites"].as_array_mut().unwrap();
        ow.retain(|o| o.s("id") != Some(&st.me));
        ow.push(json!({ "id": st.me, "type": 1, "allow": (VIEW_CHANNEL | HISTORY).to_string(), "deny": WRITE.to_string() }));
        // Without this every hidden channel would look unread forever.
        c["last_message_id"] = Value::Null;
        name = format!("🔒{name}");
    }
    if s.plugins.typing_indicator && st.typing.get(&id).is_some_and(|t| !t.is_empty()) { name += " 💬" }
    c["name"] = name.into();
    c
}

fn compact(n: u64) -> String {
    let s = n.to_string();
    s.as_bytes().rchunks(3).rev().map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(",")
}

pub fn info_channel(guild_id: &str, st: &State) -> Option<Value> {
    let g = st.guilds.get(guild_id)?;
    if g.members == 0 { return None }
    let online = if g.online > 0 { format!(" · 🟢 {}", compact(g.online)) } else { String::new() };
    Some(json!({
        // A locked voice channel: unlike a text channel, Discord never opens it by itself when you enter the server.
        "id": Guild::info_channel(guild_id), "guild_id": guild_id, "type": 2, "name": format!("👥 {}{online}", compact(g.members)), "position": 0,
        "bitrate": 64000, "user_limit": 0, "rtc_region": null, "parent_id": null, "last_message_id": null, "nsfw": false, "flags": 0, "rate_limit_per_user": 0,
        "permission_overwrites": [{ "id": st.me, "type": 1, "allow": (VIEW_CHANNEL | HISTORY).to_string(), "deny": WRITE.to_string() }],
    }))
}

/// Rewrites a guild's channel list in READY and GUILD_CREATE. The guild must already be noted.
pub fn guild(g: &mut Value, s: &Settings, st: &mut State) {
    let Some(id) = g.s("id").map(str::to_string) else { return };
    let Some(list) = g.get_mut("channels").and_then(Value::as_array_mut) else { return };
    for c in list.iter_mut() { *c = view(c, &id, s, st) }
    if s.plugins.member_count { if let Some(mut i) = info_channel(&id, st) { i.as_object_mut().unwrap().remove("guild_id"); list.push(i) } }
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

pub fn typing_start(d: &Value, s: &Settings, st: &mut State) -> Option<Value> {
    let (c, u) = (d.s("channel_id")?, d.s("user_id")?);
    if !s.plugins.typing_indicator || u == st.me || !st.guilds.get(st.channel_guild.get(c)?)?.channels.contains_key(c) { return None }
    let t = st.typing.entry(c.into()).or_default();
    let first = t.is_empty();
    t.insert(u.into(), now_secs() + TYPING_SECS);
    if first { channel_event(c, s, st) } else { None }
}

pub fn typing_stop(channel: &str, user: &str, s: &Settings, st: &mut State) -> Option<Value> {
    let t = st.typing.get_mut(channel)?;
    t.remove(user)?;
    if t.is_empty() { st.typing.remove(channel); channel_event(channel, s, st) } else { None }
}

pub fn typing_expire(s: &Settings, st: &mut State) -> Vec<Value> {
    let now = now_secs();
    let done: Vec<String> = st.typing.iter_mut().filter_map(|(c, t)| { t.retain(|_, e| *e > now); t.is_empty().then(|| c.clone()) }).collect();
    done.iter().filter_map(|c| { st.typing.remove(c); channel_event(c, s, st) }).collect()
}

/// GUILD_MEMBER_LIST_UPDATE: counts, the owner's crown, and timeouts.
pub fn member_list(d: &mut Value, s: &Settings, st: &mut State) -> Option<Value> {
    let gid = d.s("guild_id")?.to_string();
    let g = st.guilds.get_mut(&gid)?;
    let old = (g.members, g.online);
    if let Some(n) = d["member_count"].as_u64() { g.members = n }
    if let Some(n) = d["online_count"].as_u64() { g.online = n }
    let changed = old != (g.members, g.online);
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
    (changed && s.plugins.member_count).then(|| info_channel(&gid, st)).flatten().map(|c| json!({ "op": 0, "t": "CHANNEL_UPDATE", "d": c }))
}

/// The messages of a channel that only cutecord can fill: hidden channels and the server-info channel.
pub fn local_history(channel: &str, s: &Settings, st: &mut State) -> Option<Value> {
    if let Some(gid) = info_guild(channel, st) { let m = server_info(&gid, channel, st)?; return Some(json!([backdate(m, channel)])) }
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
    let m = local_message(channel, "", json!({ "flags": 0, "embeds": [{ "type": "rich", "title": format!("🔒 {}", c.s("name").unwrap_or("")), "description": "You don't have access to this channel. Discord sent its details, but never its messages.", "color": 0xf5a9b8, "fields": f }] }));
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

pub fn info_guild(channel: &str, st: &State) -> Option<String> {
    let g = channel.parse::<u64>().ok()?.checked_sub(7)?.to_string();
    st.guilds.contains_key(&g).then_some(g)
}

pub fn server_info(gid: &str, channel: &str, st: &mut State) -> Option<Value> {
    let g = st.guilds.get(gid)?;
    let count = |t: &[u64]| g.channels.values().filter(|c| c["type"].as_u64().is_some_and(|x| t.contains(&x))).count();
    let hidden = g.channels.keys().filter(|c| st.hidden.contains(*c)).count();
    let img = |kind: &str, h: &Option<String>| h.as_ref().map(|h| format!("https://cdn.discordapp.com/{kind}/{gid}/{h}.{}?size=4096", if h.starts_with("a_") { "gif" } else { "png" }));
    let (icon, banner, splash) = (img("icons", &g.icon), img("banners", &g.banner), img("splashes", &g.splash));
    let mut f = vec![
        field("Owner", format!("<@{}>", g.owner_id)), field("Created", format!("<t:{}:D>", snowflake_secs(gid))),
        field("Members", if g.online > 0 { format!("{} ({} online)", compact(g.members), compact(g.online)) } else { compact(g.members) }),
        field("Channels", format!("{} text, {} voice, {} forum, {hidden} hidden", count(&[0, 5]), count(&[2, 13]), count(&[15, 16]))),
        field("Roles", g.roles.len().to_string()), field("Boosts", g.boosts.to_string()), field("Emoji and stickers", format!("{} / {}", g.emojis, g.stickers)),
    ];
    let links: Vec<String> = [("Icon", &icon), ("Banner", &banner), ("Splash", &splash)].iter().filter_map(|(n, u)| Some(format!("[{n}]({})", (*u).as_ref()?))).collect();
    if !links.is_empty() { f.push(field("Images", links.join(" · "))) }
    if !g.features.is_empty() { f.push(json!({ "name": "Features", "value": g.features.join(", ").to_lowercase().replace('_', " ").chars().take(1000).collect::<String>(), "inline": false })) }
    let mut e = json!({ "type": "rich", "title": g.name, "color": 0xf5a9b8, "fields": f, "footer": { "text": format!("Server ID {gid}") } });
    if let Some(i) = icon { e["thumbnail"] = json!({ "url": i, "proxy_url": i, "width": 256, "height": 256 }) }
    let m = local_message(channel, "", json!({ "embeds": [e] }));
    st.local.insert(m.s("id")?.into(), channel.into());
    Some(m)
}

/// Lazy-load requests must not name channels Discord knows the account can't open.
pub fn strip_hidden(d: &mut Value, st: &State) {
    let drop = |id: &str| st.hidden.contains(id) || info_guild(id, st).is_some();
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
        assert_eq!(c.iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(), ["open", "🔒staff", "cat", "👥 12,345"]);
        // What the client computes from the result: visible, but read-only.
        let p = st.guilds[G].permissions(G, "5", &c[1]);
        assert!(p & VIEW_CHANNEL != 0 && p & (1 << 11) == 0 && c[1]["last_message_id"].is_null());
        let m = local_history("175928847299117200", &s, &mut st).unwrap();
        assert!(m[0]["embeds"][0]["fields"].to_string().contains("<@&2>"));
        assert!(local_history("175928847299117100", &s, &mut st).is_none());
        assert!(local_history(&Guild::info_channel(G), &s, &mut st).unwrap()[0]["embeds"][0]["fields"].to_string().contains("1 hidden"));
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
    fn typing_marks_and_unmarks() {
        let (s, mut st, _) = setup();
        let d = json!({ "channel_id": "175928847299117100", "user_id": "3" });
        assert_eq!(typing_start(&d, &s, &mut st).unwrap()["d"]["name"], "open 💬");
        assert!(typing_start(&d, &s, &mut st).is_none());
        assert_eq!(typing_stop("175928847299117100", "3", &s, &mut st).unwrap()["d"]["name"], "open");
        typing_start(&d, &s, &mut st);
        st.typing.get_mut("175928847299117100").unwrap().insert("3".into(), 0);
        assert_eq!(typing_expire(&s, &mut st).len(), 1);
    }
    #[test]
    fn requests_never_mention_hidden_channels() {
        let (s, mut st, mut g) = setup();
        guild(&mut g, &s, &mut st);
        let mut d = json!({ "subscriptions": { G: { "channels": { "175928847299117200": [[0, 99]], "175928847299117100": [[0, 99]], "175928847299117070": [[0, 99]] } } } });
        strip_hidden(&mut d, &st);
        assert_eq!(d["subscriptions"][G]["channels"].as_object().unwrap().keys().collect::<Vec<_>>(), ["175928847299117100"]);
    }
    #[test]
    fn member_list_counts_and_marks() {
        let (s, mut st, _) = setup();
        let mut d = json!({ "guild_id": G, "member_count": 20, "online_count": 4, "ops": [{ "op": "SYNC", "items": [{ "group": { "id": "online" } }, { "member": { "user": { "id": "9", "username": "own" }, "nick": null } }, { "member": { "user": { "id": "3", "username": "x" }, "nick": "N", "communication_disabled_until": "2999-01-01" } }] }] });
        assert_eq!(member_list(&mut d, &s, &mut st).unwrap()["d"]["name"], "👥 20 · 🟢 4");
        assert_eq!(d["ops"][0]["items"][1]["member"]["nick"], "own 👑");
        assert_eq!(d["ops"][0]["items"][2]["member"]["nick"], "N ⏳");
        assert!(member_list(&mut d.clone(), &s, &mut st).is_none());
    }
}
