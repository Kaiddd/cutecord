//! ShowHiddenChannels, MemberCount, TypingIndicator, ShowHiddenThings, OverrideForumDefaults.
use crate::{
    cave::{self, Icon, Typing},
    settings::Settings,
    state::*,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

const HISTORY: u64 = 1 << 16;
/// Discord withholds the name of a channel with this flag, and may make up the rest.
const OBFUSCATED: u64 = 1 << 17;
/// Everything that writes or connects, and what Vencord hides: inviting to it and editing it. The client greys these out itself, or leaves them out, when they're denied.
const WRITE: u64 = 1 | 1 << 4 | 1 << 11 | 1 << 6 | 1 << 20 | 1 << 21 | 1 << 35 | 1 << 36 | 1 << 38 | 1 << 13 | 1 << 14 | 1 << 15 | 1 << 31 | 1 << 46 | 1 << 49;
pub const TYPING_SECS: u64 = 10;

fn hideable(ch: &Value) -> bool {
    matches!(ch["type"].as_u64(), Some(0 | 2 | 5 | 13 | 14 | 15 | 16))
}

/// ShowHiddenChannels: whether a hidden channel is wanted in the list.
fn wanted(ch: &Value, s: &Settings, st: &State) -> bool {
    let voice = matches!(ch["type"].as_u64(), Some(2 | 13));
    s.plugins.show_hidden_channels
        && match s.channel_filter.as_str() {
            "voice" => voice,
            "voice_with_users" => voice && st.voice.values().any(|c| Some(c.as_str()) == ch.s("id")),
            _ => true,
        }
}

/// Events for hidden channels that come into the list or leave it with the settings, or with who's in them.
pub fn recheck_hidden(s: &Settings, st: &mut State) -> Vec<Value> {
    let by = (s.plugins.show_hidden_channels, s.channel_filter.clone());
    if !(std::mem::take(&mut st.moved) && s.channel_filter == "voice_with_users") && by == st.listed_by {
        return vec![];
    }
    st.listed_by = by;
    let all: Vec<String> = st.hidden.iter().cloned().collect();
    let (ids, mut events): (Vec<String>, Vec<Value>) = all
        .into_iter()
        .filter_map(|id| {
            let before = st.listed.contains(&id);
            let e = channel_event(&id, s, st)?;
            (before != st.listed.contains(&id)).then_some((id, e))
        })
        .unzip();
    events.extend(categories(&ids, s, st));
    events
}

/// How a hidden channel's row looks: Vencord's two ways. A voice channel's gets its lock from Discord itself.
pub fn icons(id: &str, s: &Settings, st: &State) -> Vec<Icon> {
    let forum =
        || st.listed.contains(id) && matches!(st.channel_guild.get(id).and_then(|g| st.guilds.get(g)?.channels.get(id)?["type"].as_u64()), Some(14..=16));
    let closed = (s.plugins.show_hidden_channels && (closed(id, st) || forum())).then_some(cave::OPENS_PAGE);
    look(st.listed.contains(id), closed, s)
}
fn look(listed: bool, closed: Option<Icon>, s: &Settings) -> Vec<Icon> {
    if !listed {
        return closed.into_iter().collect();
    }
    let icon = if s.show_mode == "eye" {
        Icon { name: "EyeSlash", places: cave::END | cave::MUTED, size: 20, color: cave::PLAIN }
    } else {
        Icon { name: "Lock", places: cave::CHANNEL, size: 20, color: cave::PLAIN }
    };
    [icon, closed.unwrap_or(cave::BARE_PAGE)].into()
}

/// Discord draws the last server before it logs in, from what it has stored. So this is for the next start: every channel that looks
/// different or opens a page, with whether it's a hidden one in the list and whether its row opens the page.
pub fn rows(s: &Settings, st: &State) -> String {
    let all: std::collections::BTreeSet<&String> = st.listed.iter().chain(&st.closed).collect();
    all.into_iter().map(|id| format!("{id} {} {}\n", st.listed.contains(id) as u8, icons(id, s, st).contains(&cave::OPENS_PAGE) as u8)).collect()
}
/// Which of those this account couldn't see.
pub fn unseen(rows: &str) -> impl Iterator<Item = String> + '_ {
    rows.lines().filter_map(|l| {
        let mut l = l.split(' ');
        let id = l.next()?;
        (l.next()? == "1").then(|| id.to_string())
    })
}
/// The icons of those until the login says what's so now.
pub fn first(rows: &str, s: &Settings) -> Vec<(String, Vec<Icon>)> {
    let on = s.plugins.show_hidden_channels;
    rows.lines()
        .filter_map(|l| {
            let mut l = l.split(' ');
            let (id, listed, opens) = (l.next()?, l.next()? == "1", l.next()? == "1");
            id.parse::<u64>().ok()?;
            Some((id.into(), if on { look(listed, opens.then_some(cave::OPENS_PAGE), s) } else { vec![] }))
        })
        .collect()
}

/// Whether it's a voice channel that shows a page instead of being joined: a hidden one, or one that can be seen but not joined, unless this account is in it.
fn closed(channel: &str, st: &State) -> bool {
    let kind = st.channel_guild.get(channel).and_then(|g| st.guilds.get(g)?.channels.get(channel)?["type"].as_u64());
    matches!(kind, Some(2 | 13))
        && st.voice.get(&st.me).map(String::as_str) != Some(channel)
        && (st.hidden.contains(channel) || super::people::locked(channel, st))
}

fn obfuscated(ch: &Value) -> bool {
    ch["flags"].as_u64().unwrap_or(0) & OBFUSCATED != 0
}
/// No where that isn't known: a channel that can be seen must never be closed.
fn is_hidden(ch: &Value, guild_id: &str, g: &Guild, me: &str) -> bool {
    obfuscated(ch) || g.known(guild_id, me) && g.permissions(guild_id, me, ch) & VIEW_CHANNEL == 0
}

/// Events for the categories of channels that came into the list or left it: they may have to come or go too.
pub fn categories(of: &[String], s: &Settings, st: &mut State) -> Vec<Value> {
    let l: std::collections::BTreeSet<String> =
        of.iter().filter_map(|id| Some(st.guilds.get(st.channel_guild.get(id)?)?.channels.get(id)?.s("parent_id")?.into())).collect();
    l.iter().filter_map(|c| channel_event(c, s, st)).collect()
}

/// OverrideForumDefaults: only change the local defaults. Discord keeps per-channel choices separately.
pub fn forum_defaults(s: &Settings) -> Option<(u64, u64)> {
    s.plugins.override_forum_defaults.then_some((if s.default_layout == 2 { 2 } else { 1 }, u64::from(s.default_sort_order == 1)))
}

pub fn forum(c: &mut Value, s: &Settings) {
    let Some((layout, sort)) = forum_defaults(s) else { return };
    if !matches!(c["type"].as_u64(), Some(15 | 16)) || c.s("id").is_none_or(str::is_empty) || obfuscated(c) {
        return;
    }
    if c["type"] == 15 {
        c["default_forum_layout"] = layout.into()
    }
    c["default_sort_order"] = sort.into();
}

/// When only changes are passed through, use just the channels in them, never an older copy.
pub fn forum_changes(g: &mut Value, s: &Settings, st: &mut State) {
    if g["data_mode"] == "partial" || g["unavailable"] == true {
        if let Some(x) = g.s("id").and_then(|i| st.guilds.get_mut(i)) {
            x.channels_current = false
        }
    }
    if !s.plugins.override_forum_defaults || g["unavailable"] == true {
        return;
    }
    for path in ["/channels", "/partial_updates/channels"] {
        if let Some(l) = g.pointer_mut(path).and_then(Value::as_array_mut) {
            for c in l {
                forum(c, s)
            }
        }
    }
}

/// Only when a setting changes, tell the client the new defaults or put back the originals.
pub fn recheck_forums(s: &Settings, st: &mut State) -> Vec<Value> {
    let by = forum_defaults(s);
    if st.forums_by == by {
        return vec![];
    }
    let was = std::mem::replace(&mut st.forums_by, by);
    let mut out = vec![];
    for (gid, g) in &st.guilds {
        if !g.channels_current {
            continue;
        }
        for (id, c) in &g.channels {
            if !matches!(c["type"].as_u64(), Some(15 | 16)) || st.hidden.contains(id) || obfuscated(c) {
                continue;
            }
            if c["type"] == 16 && was.map(|x| x.1) == by.map(|x| x.1) {
                continue;
            }
            let mut c = c.clone();
            forum(&mut c, s);
            out.push(update(c, gid));
        }
    }
    out
}

/// A channel as the client should see it.
pub fn view(ch: &Value, guild_id: &str, s: &Settings, st: &mut State) -> Value {
    let mut c = ch.clone();
    forum(&mut c, s);
    let id = c.s("id").unwrap_or("").to_string();
    let Some(g) = st.guilds.get(guild_id) else { return c };
    let hidden = is_hidden(&c, guild_id, g, &st.me);
    // A category is there for the channels in it.
    let holds = hidden
        && c["type"] == 4
        && g.channels.values().any(|x| x.s("parent_id") == Some(&id) && hideable(x) && is_hidden(x, guild_id, g, &st.me) && wanted(x, s, st));
    let hidden = hidden && hideable(&c);
    if hidden {
        st.hidden.insert(id.clone());
    } else {
        st.hidden.remove(&id);
    }
    let listed = hidden && wanted(&c, s, st);
    if if listed { st.listed.insert(id.clone()) } else { st.listed.remove(&id) } {
        st.changed.insert(id.clone());
    }
    if if closed(&id, st) { st.closed.insert(id.clone()) } else { st.closed.remove(&id) } {
        st.changed.insert(id);
    }
    if listed || holds {
        if !c["permission_overwrites"].is_array() {
            c["permission_overwrites"] = json!([])
        }
        let ow = c["permission_overwrites"].as_array_mut().unwrap();
        ow.retain(|o| o.s("id") != Some(&st.me));
        ow.push(json!({ "id": st.me, "type": 1, "allow": (VIEW_CHANNEL | HISTORY).to_string(), "deny": WRITE.to_string() }));
        // The client hides a channel with this flag whatever its permissions say. "No Access" is what it calls one.
        if obfuscated(&c) {
            c["flags"] = (c["flags"].as_u64().unwrap_or(0) & !OBFUSCATED).into();
            c["name"] = "No Access".into()
        }
        // Without this every hidden channel would look unread forever.
        c["last_message_id"] = Value::Null;
        // Discord would ask for your age before it shows the page. That one says so too.
        if c["nsfw"] == true {
            c["nsfw"] = false.into()
        }
    }
    c
}

/// Mentions in hidden channels don't count for their server: Discord goes by whether the account can see the channel, and here it can.
pub fn unmentioned(ready: &mut Value, st: &State) {
    let l = match ready.get_mut("read_state") {
        Some(Value::Object(o)) => o.get_mut("entries"),
        l => l,
    };
    for e in l.and_then(Value::as_array_mut).into_iter().flatten().filter(|e| e.s("id").is_some_and(|i| st.listed.contains(i))) {
        if bits(e.get("mention_count")) > 0 {
            e["mention_count"] = 0.into()
        }
    }
}

pub fn compact(n: u64) -> String {
    let s = n.to_string();
    s.as_bytes().rchunks(3).rev().map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(",")
}

/// MemberCount: online ("?" if Discord hasn't said), all members, and how many are in voice channels this account can see.
pub fn counts(guild_id: &str, st: &State) -> Option<[String; 3]> {
    let g = st.guilds.get(guild_id).filter(|g| g.members > 0)?;
    let voice = st.voice.values().filter(|c| g.channels.get(*c).is_some_and(|c| g.permissions(guild_id, &st.me, c) & VIEW_CHANNEL != 0)).count();
    let thread = st.open.as_ref().filter(|c| st.channel_guild.get(*c).is_some_and(|g| g == guild_id)).and_then(|c| st.thread_online.get(c).copied());
    let online = thread.or(g.online()).map_or("?".into(), compact);
    Some([online, compact(g.members), if voice > 0 { compact(voice as u64) } else { String::new() }])
}

/// Rewrites a guild's channel list in READY and GUILD_CREATE. The guild must already be noted.
pub fn guild(g: &mut Value, s: &Settings, st: &mut State) {
    let Some(id) = g.s("id").map(str::to_string) else { return };
    let Some(list) = g.get_mut("channels").and_then(Value::as_array_mut) else { return };
    for c in list.iter_mut() {
        *c = view(c, &id, s, st)
    }
}

/// CHANNEL_UPDATE events for every channel whose visibility changed with the account's roles.
pub fn refresh(guild_id: &str, s: &Settings, st: &mut State) -> Vec<Value> {
    let chans: Vec<Value> = st.guilds.get(guild_id).map(|g| g.channels.values().cloned().collect()).unwrap_or_default();
    let (ids, mut events): (Vec<String>, Vec<Value>) = chans
        .iter()
        .filter_map(|c| {
            let id = c.s("id")?;
            let before = st.hidden.contains(id);
            let v = view(c, guild_id, s, st);
            (before != st.hidden.contains(id)).then(|| (id.to_string(), update(v, guild_id)))
        })
        .unzip();
    events.extend(categories(&ids, s, st));
    events
}

pub fn update(mut c: Value, guild_id: &str) -> Value {
    c["guild_id"] = guild_id.into();
    json!({ "op": 0, "t": "CHANNEL_UPDATE", "d": c })
}

/// The current look of one known channel, as an event.
pub fn channel_event(id: &str, s: &Settings, st: &mut State) -> Option<Value> {
    let gid = st.channel_guild.get(id)?.clone();
    let raw = st.guilds.get(&gid)?.channels.get(id)?.clone();
    Some(update(view(&raw, &gid, s, st), &gid))
}

pub fn typing_start(d: &Value, st: &mut State) {
    let (Some(c), Some(u)) = (d.s("channel_id"), d.s("user_id")) else { return };
    if u == st.me || !st.channel_guild.contains_key(c) {
        return;
    }
    let (all, m) = (st.typing.entry(c.into()).or_default(), &d["member"]);
    let new = Typer { id: u.into(), until: now_secs() + TYPING_SECS, nick: m.s("nick").map(Into::into), avatar: m.s("avatar").map(Into::into) };
    match all.iter_mut().find(|t| t.id == u) {
        Some(t) => *t = new,
        None => all.push(new),
    }
}

pub fn typing_stop(channel: &str, user: &str, st: &mut State) {
    if let Some(t) = st.typing.get_mut(channel) {
        t.retain(|t| t.id != user)
    }
}

/// Events for a server that Discord gets the way it came: its hidden channels, and those that `were`, as they should look now.
pub fn again(guild_id: &str, were: &HashSet<String>, s: &Settings, st: &mut State) -> Vec<Value> {
    let l: Vec<String> = st
        .guilds
        .get(guild_id)
        .into_iter()
        .flat_map(|g| &g.channels)
        .filter(|(i, c)| c["type"] == 4 || st.hidden.contains(*i) || were.contains(*i))
        .map(|(i, _)| i.clone())
        .collect();
    l.iter().filter_map(|c| channel_event(c, s, st)).collect()
}

/// Which channels a server's notification settings mute.
pub fn note_muted(e: &Value, st: &mut State) {
    let Some(g) = e.s("guild_id") else { return };
    st.muted.insert(g.into(), e.list("channel_overrides").iter().filter(|o| o["muted"] == true).filter_map(|o| Some(o.s("channel_id")?.into())).collect());
}

/// The channels where somebody is typing and what their rows show, if that isn't the same as last time, and events that make Discord draw the changed ones again.
pub fn typing(s: &Settings, st: &mut State, cdn: &str) -> Option<(Vec<Typing>, Vec<Value>)> {
    let now = now_secs();
    st.typing.retain(|_, t| {
        t.retain(|t| t.until > now);
        !t.is_empty()
    });
    let seen = |c: &str| {
        s.plugins.typing_indicator
            && (s.typing_in_current_channel || st.open.as_deref() != Some(c))
            && (s.typing_in_muted_channels || !st.channel_guild.get(c).and_then(|g| st.muted.get(g)).is_some_and(|m| m.contains(c)))
    };
    let counts = |u: &str| {
        let r = st.relations.get(u).copied().unwrap_or_default();
        (s.typing_by_blocked_users || r.0 != 2) && (s.typing_by_ignored_users || !r.1)
    };
    let show = match &*s.typing_mode {
        "dots" => cave::TYPING_DOTS,
        "avatars" => cave::TYPING_AVATARS,
        _ => cave::TYPING_DOTS | cave::TYPING_AVATARS,
    };
    let dots: BTreeMap<String, Typing> = st
        .typing
        .iter()
        .filter(|(c, _)| seen(c))
        .filter_map(|(c, t)| {
            let who: Vec<&Typer> = t.iter().filter(|t| counts(&t.id)).collect();
            // Like Discord's lists of avatars: with more than there's room for, the last place says how many.
            let few = if who.len() > 3 { 2 } else { who.len() };
            let g = st.channel_guild.get(c)?;
            let avatars = who.iter().take(few).map(|t| small(&t.id, g, t.avatar.as_ref(), st, cdn)).collect();
            (few > 0).then(|| Some((c.clone(), Typing { channel: c.parse().ok()?, text: who_types(&who, st), avatars, more: who.len() - few, show })))?
        })
        .collect();
    if dots == st.dots {
        return None;
    }
    let old = std::mem::replace(&mut st.dots, dots);
    let changed: Vec<String> = old.keys().chain(st.dots.keys().filter(|c| !old.contains_key(*c))).filter(|c| old.get(*c) != st.dots.get(*c)).cloned().collect();
    Some((st.dots.values().cloned().collect(), changed.iter().filter_map(|c| channel_event(c, s, st)).collect()))
}

/// "Alice and Bob are typing...", as Discord says it.
fn who_types(who: &[&Typer], st: &State) -> String {
    let name = |t: &Typer| {
        t.nick
            .clone()
            .filter(|n| !n.is_empty())
            .or_else(|| st.users.get(&t.id).map(|u| u.name.clone().unwrap_or_else(|| u.username.clone())))
            .unwrap_or_else(|| "Unknown User".into())
    };
    match who {
        [a] => format!("{} is typing...", name(a)),
        [a, b] => format!("{} and {} are typing...", name(a), name(b)),
        [a, b, c] => format!("{}, {}, and {} are typing...", name(a), name(b), name(c)),
        _ => "Several people are typing...".into(),
    }
}

/// GUILD_MEMBER_LIST_UPDATE: counts.
pub fn member_list(d: &Value, st: &mut State) {
    let Some(g) = d.s("guild_id").and_then(|g| st.guilds.get_mut(g)) else { return };
    if let Some(n) = d["member_count"].as_u64() {
        g.members = n
    }
    if let Some(n) = d["online_count"].as_u64() {
        g.online = n
    }
    // How many of them can see the open channel.
    let groups = d.list("groups");
    if !groups.is_empty() {
        g.listed = Some(groups.iter().filter(|g| g.s("id") != Some("offline")).filter_map(|g| g["count"].as_u64()).sum())
    }
}

/// THREAD_MEMBER_LIST_UPDATE: who's in an open thread.
pub fn thread_list(d: &Value, st: &mut State) {
    let Some(t) = d.s("thread_id") else { return };
    let on = d.list("members").iter().filter(|m| m["presence"].s("status").is_some_and(|s| s != "offline")).count();
    st.thread_online.insert(t.into(), on as u64);
}

/// Where a server opens when nothing else was open in it: its first text channel this account can see.
pub fn first_channel(guild_id: &str, st: &State) -> Option<String> {
    let g = st.guilds.get(guild_id)?;
    let place = |c: &Value| c["position"].as_i64().unwrap_or(0);
    let under = |c: &Value| c.s("parent_id").and_then(|p| g.channels.get(p)).map_or(-1, place);
    g.channels
        .iter()
        .filter(|(i, c)| {
            matches!(c["type"].as_u64(), Some(0 | 5)) && !st.hidden.contains(*i) && !obfuscated(c) && g.permissions(guild_id, &st.me, c) & VIEW_CHANNEL != 0
        })
        .min_by_key(|(i, c)| (under(c), place(c), i.parse::<u64>().unwrap_or(0)))
        .map(|(i, _)| i.clone())
}

/// "1 day, 2 hours and 30 minutes".
fn lasting(secs: u64) -> String {
    let parts: Vec<String> = [(604_800, u64::MAX, "week"), (86400, 7, "day"), (3600, 24, "hour"), (60, 60, "minute"), (1, 60, "second")]
        .into_iter()
        .map(|(unit, most, name)| (secs / unit % most, name))
        .filter(|p| p.0 > 0)
        .map(|(n, name)| format!("{n} {name}{}", if n == 1 { "" } else { "s" }))
        .collect();
    match &parts[..] {
        [] => "Off".into(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Vencord's lock screen. `connected`: who's in a voice channel, or none if it isn't one.
#[derive(Clone, PartialEq, Debug)]
pub struct Page {
    pub title: String,
    pub topic: Option<String>,
    pub about: String,
    pub tags: Vec<&'static str>,
    pub connected: Option<Vec<String>>,
    pub details: Vec<(&'static str, String)>,
    /// When it was made.
    pub created: u64,
}

/// What the lock screen says about a hidden channel, from what Discord sent on its own. `day` writes a date.
pub fn page(channel: &str, s: &Settings, st: &State, day: impl Fn(u64) -> String) -> Option<Page> {
    if !s.plugins.show_hidden_channels {
        return None;
    }
    let g = st.guilds.get(st.channel_guild.get(channel)?)?;
    let c = g.channels.get(channel)?;
    let hidden = st.hidden.contains(channel);
    if !hidden && !closed(channel, st) {
        return None;
    }
    let n = |k: &str| c[k].as_u64().unwrap_or(0);
    let flag = |c: &Value, f: u64| c["flags"].as_u64().unwrap_or(0) & f != 0;
    let (kind, secret) = (n("type"), obfuscated(c));
    let (forum, voice) = (matches!(kind, 15 | 16), matches!(kind, 2 | 13));
    // Like Vencord, one that's withheld goes by its permissions: they may still say that it can be seen, but not joined.
    let hidden = hidden
        && !(secret && voice && {
            let p = g.permissions(st.channel_guild.get(channel)?, &st.me, c);
            p & VIEW_CHANNEL != 0 && p & super::people::CONNECT == 0
        });
    let name = match kind {
        0 => "text",
        2 => "voice",
        5 => "announcement",
        13 => "stage",
        15 => "forum",
        16 => "media",
        _ => "unknown",
    };
    let connected = voice.then(|| {
        let mut u: Vec<String> = st.voice.iter().filter(|v| v.1 == channel).map(|v| v.0.clone()).collect();
        u.sort_unstable();
        u
    });
    let mut f = vec![
        (
            "Category",
            match c.s("parent_id") {
                None => "None".into(),
                Some(p) => g.channels.get(p).filter(|p| !obfuscated(p)).and_then(|p| p.s("name")).unwrap_or("Hidden Category Name").into(),
            },
        ),
        ("Created", day(snowflake_secs(channel))),
    ];
    let mut tags = vec![];
    if !secret {
        if kind != 5 {
            f.push((if forum { "Post slowmode" } else { "Slowmode" }, lasting(n("rate_limit_per_user"))))
        }
        if forum {
            f.push(("Slowmode in posts", lasting(n("default_thread_rate_limit_per_user"))))
        }
        if forum || matches!(kind, 0 | 5) {
            f.push((
                if forum { "Hides inactive posts after" } else { "Hides inactive threads after" },
                lasting(60 * c["default_auto_archive_duration"].as_u64().unwrap_or(4320)),
            ))
        }
        if forum {
            let (layout, sort) = forum_defaults(s).unwrap_or((n("default_forum_layout"), n("default_sort_order")));
            if kind == 15 {
                f.push((
                    "Default layout",
                    match layout {
                        1 => "List",
                        2 => "Gallery",
                        _ => "Not set",
                    }
                    .into(),
                ))
            }
            f.push(("Default sort order", if sort == 1 { "Creation date" } else { "Latest activity" }.into()));
        }
        if voice {
            f.push(("Bitrate", format!("{} kbps", (if kind == 13 { n("bitrate").min(64000) } else { n("bitrate") } + 500) / 1000)));
            f.push((
                "User limit",
                match n("user_limit") {
                    0 => "Unlimited".into(),
                    l => format!("{l} users"),
                },
            ));
            f.push(("Video quality", if n("video_quality_mode") == 2 { "720p" } else { "Auto" }.into()));
            if kind == 2 && c.get("rtc_region").is_some() {
                f.push(("Region", c.s("rtc_region").unwrap_or("Automatic").into()))
            }
        }
        tags = [("Age-restricted", c["nsfw"] == true), ("Spoiler", flag(c, 1 << 21)), ("Posts require a tag", flag(c, 1 << 4))]
            .into_iter()
            .filter(|t| t.1)
            .map(|t| t.0)
            .collect();
    }
    Some(Page {
        title: if secret { format!("{} {name} channel", if hidden { "Hidden" } else { "Locked" }) } else { c.s("name").unwrap_or("").into() },
        topic: c.s("topic").filter(|t| !secret && !t.is_empty()).map(|t| t.chars().take(1024).collect()),
        about: if secret {
            if hidden { "You don't have access, so Discord hides its name and contents." } else { "You don't have permission to connect to this channel." }
                .into()
        } else {
            format!("You don't have {} this {name} channel.", if hidden { "access to" } else { "permission to connect to" })
        },
        tags,
        connected,
        details: f,
        created: snowflake_secs(channel),
    })
}

/// The address of somebody's picture where it's small. `own` is that for the server.
pub fn small(id: &str, guild: &str, own: Option<&String>, st: &State, cdn: &str) -> String {
    match (own, st.users.get(id).and_then(|u| u.avatar.as_ref())) {
        (Some(h), _) => format!("{cdn}/guilds/{guild}/users/{id}/avatars/{h}.webp?size=32"),
        (_, Some(h)) => format!("{cdn}/avatars/{id}/{h}.webp?size=32"),
        _ => format!("{cdn}/embed/avatars/{}.png", (id.parse::<u64>().unwrap_or(0) >> 22) % 6),
    }
}

/// What somebody in a voice channel is called there, and the address of their picture.
pub fn member(id: &str, channel: &str, st: &State, cdn: &str) -> (String, String) {
    let (u, g) = (st.users.get(id), st.channel_guild.get(channel).map_or("", String::as_str));
    let k = (g.to_string(), id.to_string());
    let name = st.member_nicks.get(&k).or(u.and_then(|u| u.name.as_ref().or(Some(&u.username)))).cloned();
    (
        name.unwrap_or_else(|| "Unknown user".into()),
        crate::server::face(cdn, g, id, st.member_avatars.get(&k).map(String::as_str), u.and_then(|u| u.avatar.as_deref())),
    )
}

/// Lazy-load requests must not name channels Discord knows the account can't open.
pub fn strip_hidden(d: &mut Value, st: &State) {
    let drop = |id: &str| st.unseen(&[id]);
    match d {
        Value::Object(o) => {
            let mut none = false;
            for (k, v) in o.iter_mut() {
                if k == "channels" {
                    if let Some(c) = v.as_object_mut() {
                        let had = c.len();
                        c.retain(|id, _| !drop(id));
                        none = had > 0 && c.is_empty();
                        continue;
                    }
                }
                strip_hidden(v, st);
            }
            // Discord's client doesn't ask about no channels at all.
            if none {
                o.remove("channels");
                // Nor sends nothing at all about a server.
                if o.is_empty() {
                    o.insert("typing".into(), true.into());
                }
            }
        }
        Value::Array(a) => {
            a.retain(|v| !v.as_str().is_some_and(drop));
            a.iter_mut().for_each(|v| strip_hidden(v, st))
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forum_defaults_only_change_what_the_channel_uses() {
        let mut s = Settings::busy();
        let apply = |mut c: Value, s: &Settings| {
            forum(&mut c, s);
            c
        };
        let c = json!({ "id": "7", "type": 15, "default_forum_layout": 2, "default_sort_order": 1, "flags": 16 });
        assert!(!s.plugins.override_forum_defaults && apply(c.clone(), &s) == c);
        s.plugins.override_forum_defaults = true;
        assert_eq!(apply(c, &s), json!({ "id": "7", "type": 15, "default_forum_layout": 1, "default_sort_order": 0, "flags": 16 }));
        s.set_text("default_layout", "2");
        s.set_text("default_sort_order", "1");
        let media = json!({ "id": "8", "type": 16, "default_forum_layout": 0, "default_sort_order": null });
        assert_eq!(apply(media, &s), json!({ "id": "8", "type": 16, "default_forum_layout": 0, "default_sort_order": 1 }));
        for v in [json!({ "id": "7", "type": 15, "flags": OBFUSCATED }), json!({ "id": "8", "type": 11 }), json!({ "id": "9" }), json!({ "type": 15 })] {
            assert_eq!(apply(v.clone(), &s), v)
        }
        let mut st = State::default();
        let raw = json!({ "id": "7", "type": 15 });
        st.note_guild(&json!({ "id": "9", "channels": [raw] }));
        st.hidden.insert("7".into());
        let details = page("7", &s, &st, |_| String::new()).unwrap().details;
        assert!(details.contains(&("Default layout", "Gallery".into())) && details.contains(&("Default sort order", "Creation date".into())));
        assert_eq!(st.guilds["9"].channels["7"], raw);
    }

    #[test]
    fn online_members() {
        let mut st = State { me: "1".into(), ..Default::default() };
        let c = |id: &str, kind: u64, position: i64, parent: Option<&str>, closed: bool| json!({ "id": id, "type": kind, "position": position, "parent_id": parent, "permission_overwrites": if closed { json!([{ "id": "9", "type": 0, "allow": "0", "deny": "1024" }]) } else { json!([]) } });
        st.note_guild(&json!({ "id": "9", "member_count": 1234, "roles": [{ "id": "9", "permissions": "1024" }], "properties": { "name": "S", "owner_id": "2" },
            "channels": [c("20", 4, 0, None, false), c("21", 0, 0, Some("20"), false), c("22", 0, 5, None, false), c("23", 0, 1, None, true), c("24", 2, 0, None, false)] }));
        // The first text channel this account can see; those outside of categories come first.
        assert_eq!(first_channel("9", &st), Some("22".into()));
        st.hidden.insert("22".into());
        assert_eq!(first_channel("9", &st), Some("21".into()));
        assert_eq!(counts("9", &st).unwrap()[0], "?");
        member_list(
            &json!({ "guild_id": "9", "groups": [{ "id": "online", "count": 5 }, { "id": "77", "count": 2 }, { "id": "offline", "count": 90 }] }),
            &mut st,
        );
        assert_eq!((counts("9", &st).unwrap(), st.guilds["9"].online()), (["7".into(), "1,234".into(), String::new()], Some(7)));
        // A thread has its own members.
        let m = |s: &str| json!({ "presence": { "status": s } });
        thread_list(&json!({ "guild_id": "9", "thread_id": "30", "members": [m("online"), m("dnd"), m("offline"), {}] }), &mut st);
        assert_eq!(counts("9", &st).unwrap()[0], "7");
        st.channel_guild.insert("30".into(), "9".into());
        st.open = Some("30".into());
        assert_eq!(counts("9", &st).unwrap()[0], "2");
    }
    fn setup() -> (Settings, State, Value) {
        let mut st = State { me: "5".into(), ..Default::default() };
        let g = json!({ "id": "175928847299117063", "member_count": 12345, "properties": { "name": "S", "owner_id": "9", "icon": "a_x" }, "members": [{ "user_id": "5", "roles": [] }],
            "roles": [{ "id": "175928847299117063", "permissions": "1024" }, { "id": "2", "permissions": "0" }],
            "channels": [{ "id": "175928847299117100", "type": 0, "name": "open", "permission_overwrites": [] },
                { "id": "175928847299117200", "type": 0, "name": "staff", "topic": "t", "last_message_id": "175928847299117300", "permission_overwrites": [{ "id": "175928847299117063", "type": 0, "allow": "0", "deny": "1024" }, { "id": "2", "type": 0, "allow": "1024", "deny": "0" }] },
                { "id": "175928847299117400", "type": 4, "name": "cat", "permission_overwrites": [{ "id": "175928847299117063", "type": 0, "allow": "0", "deny": "1024" }] }] });
        st.note_guild(&g);
        (Settings::busy(), st, g)
    }
    const G: &str = "175928847299117063";

    #[test]
    fn hidden_channels_are_listed_and_explained() {
        let (s, mut st, mut g) = setup();
        guild(&mut g, &s, &mut st);
        let c = g["channels"].as_array().unwrap();
        let look = |st: &State| {
            let i = icons("175928847299117200", &s, st);
            assert!(i.len() == 2 && i[0].places == cave::CHANNEL && i[0].name == "Lock");
            i[1]
        };
        assert_eq!(look(&st), cave::BARE_PAGE);
        for (kind, page) in [(5, cave::BARE_PAGE), (15, cave::OPENS_PAGE), (2, cave::OPENS_PAGE)] {
            st.guilds.get_mut(G).unwrap().channels.get_mut("175928847299117200").unwrap()["type"] = kind.into();
            assert_eq!(look(&st), page);
        }
        st.guilds.get_mut(G).unwrap().channels.get_mut("175928847299117200").unwrap()["type"] = 0.into();
        assert!(icons("175928847299117100", &s, &st).is_empty());
        assert_eq!(c.iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(), ["open", "staff", "cat"]);
        // What the client computes from the result: visible, but read-only.
        let p = st.guilds[G].permissions(G, "5", &c[1]);
        assert!(p & VIEW_CHANNEL != 0 && p & (1 << 11) == 0 && c[1]["last_message_id"].is_null());
        assert!(page("175928847299117200", &s, &st, |_| String::new()).is_some() && page("175928847299117100", &s, &st, |_| String::new()).is_none());
    }
    #[test]
    fn a_hidden_channel_asks_for_no_age_and_has_no_mentions() {
        let (s, mut st, g) = setup();
        for (id, old) in [("175928847299117100", true), ("175928847299117200", false)] {
            let mut c = g["channels"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone();
            c["nsfw"] = true.into();
            assert_eq!(view(&c, G, &s, &mut st)["nsfw"], old);
        }
        let entries = json!([{ "id": "175928847299117100", "mention_count": 2 }, { "id": "175928847299117200", "mention_count": 3 }]);
        for (mut r, at) in [
            (json!({ "read_state": entries.clone() }), "/read_state"),
            (json!({ "read_state": { "entries": entries } }), "/read_state/entries"),
            (json!({}), ""),
        ] {
            unmentioned(&mut r, &st);
            if !at.is_empty() {
                assert_eq!(r.pointer(at).unwrap().as_array().unwrap().iter().map(|e| e["mention_count"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 0])
            }
        }
    }
    #[test]
    fn a_hidden_channel_says_everything_vencord_does() {
        let (s, mut st, _) = setup();
        let mut show = |c: Value| {
            st.guilds.get_mut(G).unwrap().channels.insert("175928847299117200".into(), c);
            st.hidden.insert("175928847299117200".into());
            let p = page("175928847299117200", &s, &st, |_| String::new()).unwrap();
            (
                p.title,
                [p.topic.unwrap_or_default(), p.about, p.tags.join(" ")].join("|"),
                p.details.iter().map(|(n, v)| format!("{n}: {v}")).collect::<Vec<_>>().join("\n"),
            )
        };
        let (t, d, f) = show(
            json!({ "type": 0, "name": "staff", "topic": "t", "nsfw": true, "parent_id": "175928847299117400", "rate_limit_per_user": 5400, "permission_overwrites": [] }),
        );
        assert_eq!((&*t, &*d), ("staff", "t|You don't have access to this text channel.|Age-restricted"));
        for l in ["Category: cat", "Slowmode: 1 hour and 30 minutes", "Hides inactive threads after: 3 days"] {
            assert!(f.contains(l), "{f}")
        }
        let (_, d, f) = show(json!({ "type": 2, "name": "v", "bitrate": 64000, "user_limit": 5, "rtc_region": null }));
        assert_eq!(d, "|You don't have access to this voice channel.|");
        for l in ["Category: None", "Slowmode: Off", "Bitrate: 64 kbps", "User limit: 5 users", "Video quality: Auto", "Region: Automatic"] {
            assert!(f.contains(l), "{f}")
        }
        let (_, d, f) =
            show(json!({ "type": 15, "name": "f", "flags": 16, "default_forum_layout": 2, "default_sort_order": 1, "default_auto_archive_duration": 10080 }));
        assert!(d.ends_with("|Posts require a tag"));
        for l in [
            "Post slowmode: Off",
            "Slowmode in posts: Off",
            "Hides inactive posts after: 1 week",
            "Default layout: Gallery",
            "Default sort order: Creation date",
        ] {
            assert!(f.contains(l), "{f}")
        }
        // Discord keeps this one's name to itself.
        let (t, d, f) = show(json!({ "type": 0, "name": "___", "flags": 1 << 17, "topic": "x" }));
        assert!(t == "Hidden text channel" && d.starts_with("|You don't have access, so") && f.lines().count() == 2);
        assert_eq!(lasting(8 * 86400 + 61), "1 week, 1 day, 1 minute and 1 second");
    }
    #[test]
    fn a_voice_channel_that_can_be_seen_but_not_joined_is_locked() {
        let (mut s, mut st, _) = setup();
        let v = "175928847299117201";
        st.guilds.get_mut(G).unwrap().knows_me = true;
        st.channel_guild.insert(v.into(), G.into());
        let with = |st: &mut State, kind: u64, deny: u64| {
            st.guilds.get_mut(G).unwrap().channels.insert(v.into(), json!({ "id": v, "type": kind, "name": "v", "permission_overwrites": [{ "id": G, "type": 0, "allow": "1048576", "deny": "0" }, { "id": "5", "type": 1, "allow": "0", "deny": deny.to_string() }] }))
        };
        let about = |s: &Settings, st: &State| page(v, s, st, |_| String::new()).map(|p| p.about);
        with(&mut st, 2, 0);
        assert_eq!(about(&s, &st), None);
        with(&mut st, 2, 1 << 20);
        assert_eq!(about(&s, &st).unwrap(), "You don't have permission to connect to this voice channel.");
        assert_eq!(icons(v, &s, &st), [cave::OPENS_PAGE]);
        with(&mut st, 13, 1 << 20);
        assert_eq!(about(&s, &st).unwrap(), "You don't have permission to connect to this stage channel.");
        // Somebody moved this account into it.
        st.note_voice(&json!({ "user_id": "5", "channel_id": v }));
        assert!(about(&s, &st).is_none() && icons(v, &s, &st).is_empty() && st.changed.contains(v));
        st.changed.clear();
        st.note_voice(&json!({ "user_id": "5", "channel_id": null }));
        assert!(st.changed.contains(v));
        with(&mut st, 0, 1 << 20);
        assert_eq!(about(&s, &st), None);
        // Discord keeps its name to itself, whatever its permissions say.
        for (deny, title, says) in [
            (1u64 << 20, "Locked voice channel", "You don't have permission to connect to this channel."),
            (1 << 10, "Hidden voice channel", "You don't have access, so Discord hides its name and contents."),
        ] {
            with(&mut st, 2, deny);
            st.guilds.get_mut(G).unwrap().channels.get_mut(v).unwrap()["flags"] = OBFUSCATED.into();
            st.hidden.insert(v.into());
            let p = page(v, &s, &st, |_| String::new()).unwrap();
            assert_eq!((&*p.title, &*p.about), (title, says));
        }
        st.hidden.remove(v);
        with(&mut st, 2, 1 << 20);
        s.plugins.show_hidden_channels = false;
        assert!(about(&s, &st).is_none() && icons(v, &s, &st).is_empty());
    }
    #[test]
    fn people_in_a_channel_look_like_in_its_server() {
        let (s, mut st, _) = setup();
        let c = "175928847299117200";
        let state = |nick: Value, avatar: Value| json!({ "guild_id": G, "channel_id": c, "user_id": "8", "member": { "user": { "id": "8", "username": "bob", "global_name": "Bob", "avatar": "aa" }, "roles": [], "nick": nick, "avatar": avatar } });
        assert_eq!(member("8", c, &st, "x").0, "Unknown user");
        for (nick, avatar, name, at) in [
            (json!("Boss"), json!("bb"), "Boss", format!("x/guilds/{G}/users/8/avatars/bb.png?size=64")),
            (Value::Null, Value::Null, "Bob", "x/avatars/8/aa.png?size=64".into()),
        ] {
            super::super::rewrite(&mut state(nick, avatar), &s, &mut st, None);
            assert_eq!(member("8", c, &st, "x"), (name.to_string(), at));
        }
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
    /// What Discord sends for a channel this account can't see: the client hides it whatever its permissions say, as long as it has the flag.
    #[test]
    fn channels_discord_withholds_are_listed_without_their_flag() {
        let (mut s, mut st, mut g) = setup();
        let deny = json!([{ "id": G, "type": 0, "allow": "0", "deny": "1024" }]);
        let secret = |id: &str, kind: u64, parent: Value| json!({ "id": id, "type": kind, "name": "___hidden___", "flags": 1 << 17 | 1 << 4, "parent_id": parent, "permission_overwrites": deny });
        let (cat, text, voice, empty) = ("175928847299117500", "175928847299117501", "175928847299117502", "175928847299117503");
        g["channels"] = json!([secret(cat, 4, Value::Null), secret(text, 0, cat.into()), secret(voice, 2, cat.into()), secret(empty, 4, Value::Null)]);
        st.note_guild(&g);
        guild(&mut g, &s, &mut st);
        let sees = |c: &Value, st: &State| c["flags"].as_u64().unwrap() & OBFUSCATED == 0 && st.guilds[G].permissions(G, "5", c) & VIEW_CHANNEL != 0;
        for c in &g["channels"].as_array().unwrap()[..3] {
            assert!(sees(c, &st) && c["name"] == "No Access" && c["flags"] == 16, "{c}")
        }
        // A category without any channel stays away, and none of them has a channel's lock.
        assert!(!sees(&g["channels"][3], &st) && st.listed.len() == 2 && !st.hidden.contains(cat));
        assert_eq!(page(text, &s, &st, |_| String::new()).unwrap().title, "Hidden text channel");
        // With the last channel the category goes, and it comes back with the first.
        s.channel_filter = "voice_with_users".into();
        let e = recheck_hidden(&s, &mut st);
        assert!(e.len() == 3 && e.iter().all(|e| !sees(&e["d"], &st) && e["d"]["name"] == "___hidden___") && e[2]["d"]["id"] == cat, "{e:?}");
        s.channel_filter = "voice".into();
        let e = recheck_hidden(&s, &mut st);
        assert!(e.len() == 2 && e.iter().all(|e| sees(&e["d"], &st)) && e[1]["d"]["id"] == cat, "{e:?}");
        s.plugins.show_hidden_channels = false;
        assert!(recheck_hidden(&s, &mut st).iter().all(|e| !sees(&e["d"], &st)));
    }
    /// An old copy of a server may not have a role this account got since, or nothing says which roles it has.
    #[test]
    fn a_channel_is_not_hidden_on_a_guess() {
        let (s, mut st, g) = setup();
        let c = &g["channels"][1];
        let hidden = |st: &mut State| {
            let same = view(c, G, &s, st) == *c;
            assert_eq!(same, !st.hidden.contains("175928847299117200"));
            !same
        };
        assert!(hidden(&mut st));
        let set = |st: &mut State, roles: &[&str], known: bool| {
            let x = st.guilds.get_mut(G).unwrap();
            (x.my_roles, x.knows_me) = (roles.iter().map(|r| r.to_string()).collect(), known)
        };
        set(&mut st, &["77"], true);
        assert!(!hidden(&mut st));
        // That role is deleted: it's known again.
        st.guilds.get_mut(G).unwrap().drop_role("77");
        assert!(hidden(&mut st));
        set(&mut st, &[], false);
        assert!(!hidden(&mut st));
        // What Discord withholds is hidden in any case.
        let mut c = c.clone();
        c["flags"] = OBFUSCATED.into();
        view(&c, G, &s, &mut st);
        assert!(st.hidden.contains("175928847299117200"));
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
        let typing = |s: &Settings, st: &mut State| typing(s, st, "https://cdn");
        let (who, e) = typing(&s, &mut st).unwrap();
        assert!(who.len() == 1 && who[0].channel == 175928847299117100 && e.len() == 1 && e[0]["d"]["name"] == "open" && typing(&s, &mut st).is_none());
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
        st.typing.get_mut(c).unwrap()[0].until = 0;
        assert!(typing(&s, &mut st).unwrap().0.is_empty());
    }
    #[test]
    fn typing_says_who() {
        let (mut s, mut st, _) = setup();
        let c = "175928847299117100";
        st.note_user(&json!({ "id": "3", "username": "bob", "global_name": "Bob", "avatar": "b" }));
        st.note_user(&json!({ "id": "9", "username": "eve", "global_name": null, "avatar": null }));
        let start = |id: &str, member: Value, s: &Settings, st: &mut State| {
            typing_start(&json!({ "channel_id": c, "user_id": id, "member": member }), st);
            typing(s, st, "https://cdn").map(|(t, e)| {
                assert_eq!(e.len(), 1);
                t[0].clone()
            })
        };
        let t = start("9", json!({ "nick": "Eva", "avatar": "m" }), &s, &mut st).unwrap();
        assert_eq!(
            (&*t.text, &t.avatars[..], t.more, t.show),
            ("Eva is typing...", &[format!("https://cdn/guilds/{G}/users/9/avatars/m.webp?size=32")][..], 0, cave::TYPING_DOTS | cave::TYPING_AVATARS)
        );
        // In the order they started, and once each.
        let t = start("3", json!({ "nick": null }), &s, &mut st).unwrap();
        assert_eq!((&*t.text, &*t.avatars[1]), ("Eva and Bob are typing...", "https://cdn/avatars/3/b.webp?size=32"));
        assert!(start("9", json!({ "nick": "Eva", "avatar": "m" }), &s, &mut st).is_none());
        let t = start("4194304", Value::Null, &s, &mut st).unwrap();
        assert_eq!((&*t.text, &*t.avatars[2], t.more), ("Eva, Bob, and Unknown User are typing...", "https://cdn/embed/avatars/1.png", 0));
        let t = start("8", Value::Null, &s, &mut st).unwrap();
        assert_eq!((&*t.text, t.avatars.len(), t.more), ("Several people are typing...", 2, 2));
        // Other options change it as well.
        s.typing_mode = "avatars".into();
        let (t, e) = typing(&s, &mut st, "https://cdn").unwrap();
        assert!(e.len() == 1 && t[0].text == "Several people are typing..." && t[0].show == cave::TYPING_AVATARS);
        st.note_relation(&json!({ "id": "9", "type": 2 }));
        assert_eq!(typing(&s, &mut st, "https://cdn").unwrap().0[0].text, "Bob, Unknown User, and Unknown User are typing...");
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
    fn member_list_counts() {
        let (_, mut st, _) = setup();
        let d = json!({ "guild_id": G, "member_count": 20000, "online_count": 4, "groups": [{ "id": "2", "count": 1 }, { "id": "online", "count": 1 }, { "id": "offline", "count": 7 }], "ops": [] });
        assert_eq!(counts(G, &st).unwrap(), ["?", "12,345", ""]);
        member_list(&d, &mut st);
        // Only voice channels the account can see count.
        for (u, c) in [("7", "175928847299117100"), ("8", "175928847299117200")] {
            st.voice.insert(u.into(), c.into());
        }
        assert_eq!(counts(G, &st).unwrap(), ["2", "20,000", "1"]);
    }
}
