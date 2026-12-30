//! The entries cutecord adds to Discord's own context menus, and what they do.
//!
//! What a menu belongs to comes from Discord's accessibility tree: messages carry their id, people and
//! servers are found by the name they're shown under. If that isn't certain, nothing is added.
use crate::{
    app::App,
    draw::{Picture, Svg},
    pop::{Block, Dialog, Press, Show},
    settings::Settings,
    state::*,
};
use bytes::Bytes;
use serde_json::Value;
use std::{
    sync::{atomic::Ordering, Arc},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do {
    Raw,
    CopyFile,
    SaveVoice,
    Edit,
    Highlight,
    History,
    Forget,
    ForgetAll,
    CopyUrl,
    Avatar,
    ServerAvatar,
    Decoration,
    Banner,
    ServerInfo,
    Translate {
        account: u64,
        dismiss: bool,
        native: bool,
    },
    Embeds {
        suppress: bool,
        account: u64,
    },
    /// Only in cutecord's own menu for somebody.
    Profile,
    Message,
    CopyId,
}

impl Do {
    /// Icon and name. Only message and server header menus have icons.
    pub fn label(self) -> (Option<Svg>, &'static str) {
        match self {
            Do::Raw => (Some(Svg::Raw), "View Raw"),
            Do::CopyFile => (Some(Svg::Copy), "Copy File Contents"),
            Do::SaveVoice => (Some(Svg::Download), "Download Voice Message"),
            Do::Edit => (Some(Svg::Pencil), "Edit Locally"),
            Do::Translate { dismiss, native, .. } => (
                Some(Svg::Translate),
                if dismiss {
                    "Dismiss"
                } else if native {
                    "Translate (cutecord)"
                } else {
                    "Translate"
                },
            ),
            Do::Embeds { suppress, .. } => {
                (Some(if suppress { Svg::ImageInvisible } else { Svg::ImageVisible }), if suppress { "Suppress Embeds" } else { "Unsuppress Embeds" })
            }
            Do::Highlight => (Some(Svg::Eye), "Toggle Deleted Highlight"),
            Do::History => (Some(Svg::History), "Message Edit History"),
            Do::Forget => (Some(Svg::History), "Clear Message History"),
            Do::ForgetAll => (None, "Clear Message Log"),
            Do::CopyUrl => (None, "Copy User URL"),
            Do::Avatar => (None, "View Avatar"),
            Do::ServerAvatar => (None, "View Server Avatar"),
            Do::Decoration => (None, "View Avatar Decoration"),
            Do::Banner => (None, "View Banner"),
            Do::ServerInfo => (Some(Svg::Info), "Server Info"),
            Do::Profile => (None, "Profile"),
            Do::Message => (None, "Message"),
            Do::CopyId => (None, "Copy User ID"),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    Message {
        channel: String,
        id: String,
    },
    User(String),
    Guild(String),
    Channel(String),
    /// One of several channels with this name: the one with a log.
    Log(String),
    Role {
        guild: String,
        id: String,
    },
    /// Somebody's open profile.
    Profile(String),
    /// Somebody in ServerInfo's dialog: the server, and who.
    Member(String, String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Of {
    Message,
    User,
    Guild,
    Channel,
    Role,
    Profile,
    /// The menu under the open server's name.
    Header,
    /// The one of the avatar in the editor of your own profile.
    Editor,
}

/// What a menu is for, by its entries' ids (`cm3-root-copy-link`), which don't depend on the language.
pub fn menu_of<'a>(ids: impl IntoIterator<Item = &'a str>) -> Option<Of> {
    let mut channel = None;
    ids.into_iter()
        .find_map(|i| {
            if ["copy", "invite", "ignore", "block", "unblock"].iter().any(|x| i.split_once("user-profile-overflow-").is_some_and(|(_, r)| r.starts_with(x))) {
                Some(Of::Profile)
            } else {
                match i.split_once("-root-").filter(|(a, _)| a.starts_with("cm"))?.1 {
                    "add-reaction" | "quick-0" | "forward" | "mark-unread" | "copy-text" => Some(Of::Message),
                    "user-profile" | "message-user" => Some(Of::User),
                    "premium-subscribe" | "app-directory" => Some(Of::Header),
                    "mark-guild-read" | "guild-notifications" | "hide-muted-channels" => Some(Of::Guild),
                    // Also in the menu of a direct message, which is somebody's.
                    "mark-channel-read" | "mute-channel" | "unmute-channel" | "edit-channel" | "channel-copy-link" => {
                        channel = Some(Of::Channel);
                        None
                    }
                    // What stays in the menu of a deleted picture.
                    "copy-link" => {
                        if channel != Some(Of::Channel) {
                            channel = Some(Of::Message)
                        }
                        None
                    }
                    "copy-role-id" | "view-as-role" => Some(Of::Role),
                    "change-avatar" | "change-decoration" | "reset-avatar" | "remove-avatar" | "reset-decoration" | "remove-decoration" => Some(Of::Editor),
                    // All there is when a role on a profile is clicked.
                    i if i.starts_with(COPY_ID) => {
                        channel = channel.or(Some(Of::Role));
                        None
                    }
                    _ => None,
                }
            }
        })
        .or(channel)
}

/// In developer mode menus say what they're for in an entry's id.
const COPY_ID: &str = "devmode-copy-id-";
pub fn exact<'a>(ids: impl IntoIterator<Item = &'a str>, of: Of, st: &State) -> Option<Target> {
    let id = ids.into_iter().find_map(|i| i.split_once(COPY_ID)).map(|(_, i)| i.to_string())?;
    match of {
        Of::Message if st.messages.contains_key(&id) => Some(Target::Message { channel: st.messages[&id].msg.s("channel_id")?.into(), id }),
        Of::User | Of::Profile if st.users.contains_key(&id) => Some(if of == Of::User { Target::User(id) } else { Target::Profile(id) }),
        Of::Guild if st.guilds.contains_key(&id) => Some(Target::Guild(id)),
        Of::Channel if channel(st, &id).is_some() => Some(Target::Channel(id)),
        Of::Role => st.guilds.iter().find(|(_, g)| g.roles.contains_key(&id)).map(|(g, _)| Target::Role { guild: g.clone(), id: id.clone() }),
        _ => None,
    }
}

/// A menu that identifies its message must never fall back to an older row under the mouse.
pub fn menu_target(ids: &[String], of: Of, before: &[Node], at: (i32, i32), st: &State) -> Option<Target> {
    let exact = exact(ids.iter().map(String::as_str), of, st);
    if of == Of::Message && ids.iter().any(|i| i.contains(COPY_ID)) {
        return exact;
    }
    exact.or_else(|| target(of, before, at, st))
}

/// One element of Discord's accessibility tree.
#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Role,
    pub id: String,
    pub name: String,
    /// left, top, right, bottom
    pub r: [i32; 4],
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    Row,
    Text,
    Menu,
    Other,
}
impl Node {
    fn has(&self, x: i32, y: i32) -> bool {
        x >= self.r[0] && x < self.r[2] && y >= self.r[1] && y < self.r[3]
    }
    fn area(&self) -> i64 {
        (self.r[2] - self.r[0]) as i64 * (self.r[3] - self.r[1]) as i64
    }
    fn inside(&self, o: &Node) -> bool {
        self.r[0] >= o.r[0] && self.r[1] >= o.r[1] && self.r[2] <= o.r[2] && self.r[3] <= o.r[3]
    }
}

/// Everybody shown under this name.
fn people<'a>(st: &'a State, name: &str) -> Vec<&'a str> {
    let n = name.trim();
    let n = n.strip_prefix('@').unwrap_or(n);
    if let Some(l) = st.shown.get(n) {
        return l.iter().map(String::as_str).collect();
    }
    // Avatars are called "username, Online".
    let Some((u, _)) = n.split_once(", ") else { return vec![] };
    st.users.iter().filter(|(_, x)| x.username == u).map(|(i, _)| i.as_str()).collect()
}

/// The message at a place: its element, channel and id.
pub fn message(nodes: &[Node], (x, y): (i32, i32)) -> Option<(&Node, (&str, &str))> {
    nodes.iter().filter(|n| n.has(x, y)).find_map(|n| Some((n, n.id.strip_prefix("chat-messages-")?.rsplit_once('-')?)))
}

/// What the mouse can be on in a message that Vencord looks up: one of its mentions (which, and of how many), or the line with what it replies to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum On {
    Mention(usize, usize),
    Quote,
}
/// That, with the channel and the message.
pub fn pointed(nodes: &[Node], (x, y): (i32, i32)) -> Option<(&str, &str, On)> {
    let (n, (ch, id)) = message(nodes, (x, y))?;
    // Everything in it follows it.
    let at = nodes.iter().position(|m| std::ptr::eq(m, n))? + 1;
    let own = || nodes[at..].iter().take_while(|c| !c.id.starts_with("chat-messages-")).filter(|c| c.inside(n));
    let text = own().find(|c| c.id.strip_prefix("message-content-") == Some(id));
    let within = |c: &Node| text.is_some_and(|t| c.inside(t));
    let mentions: Vec<&Node> = own().filter(|c| c.kind == Role::Row && c.name.starts_with('@') && within(c)).collect();
    if let Some(k) = mentions.iter().position(|c| c.has(x, y)) {
        return Some((ch, id, On::Mention(k, mentions.len())));
    }
    // That line is above the author's name.
    own().find(|c| c.kind == Role::Row).filter(|c| c.has(x, y) && !within(c)).map(|_| (ch, id, On::Quote))
}

/// What was right-clicked, from the tree as it was before the menu opened.
pub fn target(of: Of, nodes: &[Node], (x, y): (i32, i32), st: &State) -> Option<Target> {
    let msg = message(nodes, (x, y));
    let row = || nodes.iter().filter(|n| n.kind == Role::Row && n.has(x, y)).min_by_key(|n| n.area());
    match (of, msg) {
        (Of::Message, Some((_, (channel, id)))) => Some(Target::Message { channel: channel.into(), id: id.into() }),
        (Of::Message, None) => {
            // Some rows expose just their text while the rest of the tree is being built.
            let id = nodes.iter().filter(|n| n.has(x, y)).find_map(|n| n.id.strip_prefix("message-content-"))?;
            Some(Target::Message { channel: st.messages.get(id)?.msg.s("channel_id")?.into(), id: id.into() })
        }
        (Of::User, Some((n, (_, id)))) => {
            let m = &st.messages.get(id)?.msg;
            let author = m["author"].s("id")?;
            let near: Vec<&str> = std::iter::once(author)
                .chain(m.list("mentions").iter().chain(m.get("referenced_message").and_then(|r| r.get("author"))).filter_map(|u| u.s("id")))
                .collect();
            let mut under: Vec<&Node> =
                nodes.iter().filter(|c| c.has(x, y) && c.inside(n) && !c.id.starts_with("chat-") && !c.id.starts_with("message-")).collect();
            under.sort_by_key(|c| c.area());
            for c in under {
                let l = people(st, &c.name);
                if let Some(p) = near.iter().find(|p| l.contains(*p)) {
                    return Some(Target::User(p.to_string()));
                }
                // ShowMeYourName may show the author's username.
                if m["author"].s("username") == Some(c.name.trim()) {
                    return Some(Target::User(author.into()));
                }
                if let [one] = l[..] {
                    return Some(Target::User(one.into()));
                }
                // Somebody is named here, but it isn't clear who.
                if !l.is_empty() || c.name.starts_with('@') {
                    return None;
                }
            }
            // The avatar has no element of its own.
            Some(Target::User(author.into()))
        }
        (Of::User, None) => {
            let row = row()?;
            let mut found: Option<&str> = None;
            for c in std::iter::once(row).chain(nodes.iter().filter(|c| c.kind != Role::Row && c.inside(row))) {
                let mut l = people(st, &c.name);
                if l.len() > 1 {
                    l.retain(|i| st.voice.contains_key(*i))
                }
                match (l[..].first(), found) {
                    (Some(a), Some(b)) if *a != b => return None,
                    (Some(_), None) if l.len() == 1 => found = Some(l[0]),
                    _ => {}
                }
            }
            found.map(|i| Target::User(i.into()))
        }
        (Of::Role, _) => {
            let row = nodes.iter().filter(|n| n.kind != Role::Menu && n.has(x, y)).min_by_key(|n| n.area())?;
            let names: Vec<&str> = nodes.iter().filter(|c| c.inside(row)).map(|c| c.name.trim()).collect();
            let guild = st.open.as_ref().and_then(|c| st.channel_guild.get(c))?;
            let mut l = st.guilds.get(guild)?.roles.iter().filter(|(_, r)| r.s("name").is_some_and(|n| names.contains(&n.trim())));
            match (l.next(), l.next()) {
                (Some((i, _)), None) => Some(Target::Role { guild: guild.clone(), id: i.clone() }),
                _ => None,
            }
        }
        // The largest avatar.
        (Of::Profile, _) => {
            let of = |n: &Node| match people(st, &n.name)[..] {
                [one] if n.name.contains(", ") => Some(one.to_string()),
                _ => None,
            };
            nodes.iter().filter(|n| n.kind == Role::Other).filter_map(|n| Some((n.area(), of(n)?))).max_by_key(|n| n.0).map(|n| Target::Profile(n.1))
        }
        (Of::Editor, _) => (!st.me.is_empty()).then(|| Target::User(st.me.clone())),
        (Of::Header, _) => match &st.open {
            Some(c) => st.channel_guild.get(c).cloned(),
            None => st.subscribed.clone(),
        }
        .map(Target::Guild),
        (Of::Channel, _) => {
            let row = row()?;
            let names: Vec<&str> = nodes.iter().filter(|c| c.inside(row)).map(|c| c.name.trim()).collect();
            if st.dm {
                // Groups without a name are called like who's in them.
                let called = |c: &Value| {
                    c.s("name").filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| {
                        let ids = c.list("recipients").iter().filter_map(|u| u.s("id")).chain(c.list("recipient_ids").iter().filter_map(Value::as_str));
                        ids.filter_map(|i| st.users.get(i)).map(|u| u.name.clone().unwrap_or_else(|| u.username.clone())).collect::<Vec<_>>().join(", ")
                    })
                };
                let mut l = st.groups.iter().filter(|(_, c)| names.contains(&called(c).trim()));
                return match (l.next(), l.next()) {
                    (Some((i, _)), None) => Some(Target::Channel(i.clone())),
                    _ => None,
                };
            }
            // Of those with one name, the one with a log.
            let threads =
                st.threads.iter().filter(|(_, c)| c.s("guild_id").or(c.s("id").and_then(|i| st.channel_guild.get(i)).map(String::as_str)) == Some(&st.screen));
            let named: Vec<&String> = st
                .guilds
                .get(&st.screen)?
                .channels
                .iter()
                .chain(threads)
                .filter(|(_, c)| c.s("name").is_some_and(|n| names.contains(&n)))
                .map(|(i, _)| i)
                .collect();
            if let [one] = named[..] {
                return Some(Target::Channel(one.clone()));
            }
            let mut l = st.guilds.get(&st.screen)?.channels.iter().filter(|(i, c)| c.s("name").is_some_and(|n| names.contains(&n)) && !st.log_of(i).is_empty());
            match (l.next(), l.next()) {
                (Some((i, _)), None) => Some(Target::Log(i.clone())),
                _ => None,
            }
        }
        (Of::Guild, _) => {
            let row = row()?;
            let names: Vec<&str> = nodes.iter().filter(|c| c.inside(row)).map(|c| c.name.trim()).collect();
            let mut l = st.guilds.iter().filter(|(_, g)| !g.name.is_empty() && names.contains(&g.name.trim()));
            match (l.next(), l.next()) {
                (Some((i, _)), None) => Some(Target::Guild(i.clone())),
                _ => None,
            }
        }
    }
}

fn voice_file(m: &Value) -> Option<&Value> {
    m.list("attachments").iter().find(|a| a.get("waveform").is_some_and(|w| !w.is_null()))
}
fn text_file(m: &Value) -> Option<&Value> {
    const EXT: &[&str] = &[
        "txt", "md", "json", "toml", "yaml", "yml", "xml", "html", "css", "js", "ts", "tsx", "jsx", "lua", "luau", "py", "rs", "c", "h", "cpp", "hpp", "cs",
        "java", "kt", "go", "rb", "php", "sh", "bat", "ps1", "sql", "ini", "cfg", "conf", "log", "csv", "diff", "patch", "svg",
    ];
    m.list("attachments").iter().find(|a| {
        a.s("content_type").is_some_and(|c| c.starts_with("text/") || c.starts_with("application/json"))
            || a.s("filename").and_then(|f| f.rsplit_once('.')).is_some_and(|(_, e)| EXT.contains(&e.to_lowercase().as_str()))
    })
}

/// The most entries a menu can get.
pub fn most(s: &crate::settings::Settings) -> usize {
    let p = &s.plugins;
    let n = |l: &[(bool, usize)]| l.iter().filter(|e| e.0).map(|e| e.1).sum::<usize>();
    // A message has text or a voice message, hardly ever a file of each.
    let message = n(&[
        (p.copy_file_contents || p.voice_download, 1),
        (p.view_raw, 1),
        (p.edit_messages, 1),
        (p.message_logger, 2),
        (s.red_deletes(), 1),
        (p.unsuppress_embeds, 1),
        (p.translate, 1),
    ]);
    let user = n(&[(p.view_icons, 4), (p.copy_user_urls, 1), (p.message_logger, 1), (p.view_raw, 1)]);
    message.max(user).max(n(&[(p.server_info, 1), (p.view_icons, 2), (p.view_raw, 1)]))
}

/// The entries for something, empty when none apply.
pub fn entries(app: &App, t: &Target) -> Vec<Do> {
    let can_message = matches!(t, Target::Member(..)) && app.can_message();
    let (s, st) = (app.s(), app.st());
    let p = &s.plugins;
    let list = match t {
        Target::Message { channel, id } => {
            let Some(m) = st.messages.get(id).map(|c| &c.msg) else { return vec![] };
            let mut entries = vec![
                (p.copy_file_contents && text_file(m).is_some(), Do::CopyFile),
                (p.voice_download && app.voice.load(Ordering::Relaxed) == 0 && voice_file(m).is_some(), Do::SaveVoice),
                (p.view_raw && (s.raw_message_menu || !crate::rawbar::shown(app)), Do::Raw),
                (p.edit_messages && m["author"].s("id") != Some(&st.me), Do::Edit),
                (st.red && s.red_deletes() && st.deleted.contains_key(id), Do::Highlight),
                (st.edits.contains_key(id), Do::History),
                (st.has_history(id), Do::Forget),
            ];
            if p.translate {
                if let Some((account, dismiss)) = crate::translate::action(&st, channel, id) {
                    entries.push((true, Do::Translate { account, dismiss, native: false }))
                }
            }
            if p.unsuppress_embeds {
                if let (Some((suppress, _)), Ok(account)) = (crate::plugins::messages::embed_change(&st, channel, id), st.me.parse()) {
                    entries.push((true, Do::Embeds { suppress, account }))
                }
            }
            entries
        }
        Target::User(id) | Target::Member(_, id) => {
            let u = st.users.get(id);
            let (own, server) = match t {
                Target::Member(g, _) => (true, st.member_avatars.contains_key(&(g.clone(), id.clone()))),
                _ => (false, st.server_avatar(id).is_some()),
            };
            // Like in Discord's menu, for everybody but yourself. If how it opens conversations wasn't found, only those that are there already.
            vec![
                (own, Do::Profile),
                (own && *id != st.me && (can_message || dm(&st, id).is_some()), Do::Message),
                (p.view_icons && u.is_some(), Do::Avatar),
                (p.view_icons && server, Do::ServerAvatar),
                (p.view_icons && u.is_some_and(|u| u.decoration.is_some()), Do::Decoration),
                (p.view_icons && st.banners.contains_key(id), Do::Banner),
                (p.copy_user_urls, Do::CopyUrl),
                (!own && p.message_logger && chat(id, &st).is_some_and(|c| !st.log_of(c).is_empty()), Do::ForgetAll),
                (p.view_raw && st.raw_users.contains_key(id), Do::Raw),
                (own, Do::CopyId),
            ]
        }
        Target::Channel(id) => vec![
            (p.view_icons && st.groups.contains_key(id), Do::Avatar),
            (p.message_logger && !st.log_of(id).is_empty(), Do::ForgetAll),
            (p.view_raw && channel(&st, id).is_some(), Do::Raw),
        ],
        Target::Log(_) => vec![(p.message_logger, Do::ForgetAll)],
        Target::Role { .. } => vec![(p.view_raw, Do::Raw)],
        Target::Profile(id) => vec![(p.view_raw && st.profiles.contains_key(id), Do::Raw)],
        Target::Guild(id) => {
            let Some(g) = st.guilds.get(id) else { return vec![] };
            vec![
                (p.server_info, Do::ServerInfo),
                (p.view_icons && g.icon.is_some(), Do::Avatar),
                (p.view_icons && g.banner.is_some(), Do::Banner),
                (p.view_raw, Do::Raw),
            ]
        }
    };
    list.into_iter().filter(|e| e.0).map(|e| e.1).collect()
}
/// The chat somebody's menu belongs to: the open channel of a server, or what's written with them. In a group it could be
/// either of the two.
fn chat<'a>(who: &str, st: &'a State) -> Option<&'a String> {
    let with = || st.with.iter().find(|(_, u)| *u == who).map(|w| w.0);
    match &st.open {
        Some(c) if st.channel_guild.contains_key(c) => Some(c),
        Some(c) if st.groups.contains_key(c) => with().is_none().then_some(c),
        Some(c) => with().or(Some(c)),
        None => with(),
    }
}
/// Those that Vencord adds to a menu, of all for what it's for.
pub fn only<'a>(list: &mut Vec<Do>, of: Of, ids: impl IntoIterator<Item = &'a str>, st: &State) {
    if of != Of::Message {
        list.retain(|e| !matches!(e, Do::Embeds { .. } | Do::Translate { .. }))
    }
    match of {
        Of::Message => {
            let (mut delete, mut copy, mut translate) = (false, false, false);
            for id in ids.into_iter().filter(|i| i.starts_with("cm")) {
                delete |= id.ends_with("-root-delete");
                copy |= id.ends_with("-root-copy-text");
                translate |= id.ends_with("-root-translate") || id.ends_with("-root-revert-translation");
            }
            list.retain_mut(|e| match e {
                Do::Embeds { .. } => delete,
                Do::Translate { native, .. } => {
                    *native = translate;
                    copy
                }
                _ => true,
            })
        }
        Of::Header => list.retain(|e| *e == Do::ServerInfo),
        Of::Editor => {
            // Only a profile for a server with an avatar of its own can be reset to the usual one. The menu doesn't say which server
            // that's for, so it has to be the only one with an avatar.
            let server = ids.into_iter().any(|i| i.ends_with("-root-reset-avatar")) && st.member_avatars.keys().filter(|k| k.1 == st.me).count() == 1;
            list.retain(|e| matches!(e, Do::Avatar | Do::Decoration) || *e == Do::ServerAvatar && server)
        }
        _ => {}
    }
}
/// Whether it's red in the menu, like in Vencord.
pub fn danger(d: Do) -> bool {
    matches!(d, Do::Forget | Do::ForgetAll | Do::Embeds { suppress: true, .. })
}
/// A channel, thread or group as Discord described it.
fn channel<'a>(st: &'a State, id: &str) -> Option<&'a Value> {
    if let Some(g) = st.groups.get(id) {
        return Some(g);
    }
    st.threads.get(id).or_else(|| st.guilds.get(st.channel_guild.get(id)?)?.channels.get(id))
}
/// The direct messages with somebody.
pub fn dm(st: &State, who: &str) -> Option<String> {
    st.with.iter().find(|w| w.1 == who).map(|w| w.0.clone())
}
/// Servers and groups have an icon, not an avatar.
pub fn name(d: Do, t: &Target) -> &'static str {
    if d == Do::Avatar && matches!(t, Target::Guild(_) | Target::Channel(_)) {
        "View Icon"
    } else {
        d.label().1
    }
}

pub fn start(app: &Arc<App>, d: Do, t: Target) {
    let app = app.clone();
    app.rt.clone().spawn(async move {
        let r = run(&app, d, &t).await;
        crate::pop::send(&app, r)
    });
}

/// The same from a dialog, which stays open under what this shows.
pub fn over(app: &Arc<App>, d: Do, t: Target) {
    let app = app.clone();
    app.rt.clone().spawn(async move {
        let r = match run(&app, d, &t).await {
            Show::Dialog(d) => Show::Over(d),
            r => r,
        };
        crate::pop::send(&app, r)
    });
}

pub async fn run(app: &Arc<App>, d: Do, t: &Target) -> Show {
    let say = |t: &str| Show::Sorry(t.into());
    // Only the avatar depends on the server.
    let user = match t {
        Target::Member(_, id) if d != Do::ServerAvatar => Some(Target::User(id.clone())),
        _ => None,
    };
    match (d, user.as_ref().unwrap_or(t)) {
        (Do::CopyId, Target::User(id)) => {
            crate::win::copy(id);
            Show::Toast("Copied to clipboard!".into())
        }
        (Do::ServerAvatar, Target::Member(g, id)) => {
            let h = app.st().member_avatars.get(&(g.clone(), id.clone())).cloned();
            image(app, h.map(|h| ("guilds", format!("{g}/users/{id}/avatars"), h))).await
        }
        (Do::Raw, Target::Message { id, .. }) => match app.st().messages.get(id).map(|c| c.msg.clone()) {
            Some(m) => raw(m.clone(), "Message", m.s("content"), &app.s()),
            None => say("This message isn't loaded anymore"),
        },
        (Do::Raw, Target::User(id)) => match app.st().raw_users.get(id).and_then(|u| serde_json::from_str(u).ok()) {
            Some(u) => raw(u, "User", None, &app.s()),
            None => say("This user isn't loaded"),
        },
        (Do::Raw, Target::Guild(id)) => match app.st().guilds.get(id).map(|g| g.raw.clone()) {
            Some(g) => raw(g, "Guild", None, &app.s()),
            None => say("This server isn't loaded"),
        },
        (Do::Raw, Target::Channel(id)) => match channel(&app.st(), id).cloned() {
            Some(c) => raw(c, "Channel", None, &app.s()),
            None => say("This channel isn't loaded"),
        },
        (Do::Raw, Target::Role { guild, id }) => match app.st().guilds.get(guild).and_then(|g| g.roles.get(id)).cloned() {
            Some(r) => raw(r, "Role", None, &app.s()),
            None => say("This role isn't loaded"),
        },
        (Do::Raw, Target::Profile(id)) => match app.st().profiles.get(id).and_then(|p| serde_json::from_str(p).ok()) {
            Some(p) => raw(p, "Profile", None, &app.s()),
            None => say("This profile isn't loaded"),
        },
        (Do::CopyUrl, Target::User(id)) => {
            crate::win::copy(&format!("<https://discord.com/users/{id}>"));
            Show::Toast("Copied user URL to clipboard!".into())
        }
        (Do::Avatar, Target::User(id)) => {
            let h = app.st().users.get(id).and_then(|u| u.avatar.clone());
            image(
                app,
                Some(match h {
                    Some(h) => ("avatars", id.clone(), h),
                    None => ("embed", "avatars".into(), plain(id)),
                }),
            )
            .await
        }
        (Do::Avatar, Target::Channel(id)) => {
            let h = app.st().groups.get(id).and_then(|g| g.s("icon")).map(str::to_string);
            image(
                app,
                Some(match h {
                    Some(h) => ("channel-icons", id.clone(), h),
                    None => ("embed", "avatars".into(), plain(id)),
                }),
            )
            .await
        }
        (Do::ServerAvatar, Target::User(id)) => {
            let h = app.st().server_avatar(id);
            image(app, h.map(|(g, h)| ("guilds", format!("{g}/users/{id}/avatars"), h))).await
        }
        (Do::Decoration, Target::User(id)) => {
            let h = app.st().users.get(id).and_then(|u| u.decoration.clone());
            image(app, h.map(|h| ("avatar-decoration-presets", String::new(), h))).await
        }
        (Do::Banner, Target::User(id)) => {
            let h = app.st().banners.get(id).cloned();
            image(app, h.map(|h| ("banners", id.clone(), h))).await
        }
        (Do::Avatar, Target::Guild(id)) => {
            let h = app.st().guilds.get(id).and_then(|g| g.icon.clone());
            image(app, h.map(|h| ("icons", id.clone(), h))).await
        }
        (Do::Banner, Target::Guild(id)) => {
            let h = app.st().guilds.get(id).and_then(|g| g.banner.clone());
            image(app, h.map(|h| ("banners", id.clone(), h))).await
        }
        (Do::ServerInfo, Target::Guild(id)) => crate::server::info(app, id).await,
        (Do::Edit, Target::Message { channel, id }) => {
            let st = app.st();
            let Some(m) = st.messages.get(id) else { return say("This message isn't loaded anymore") };
            let fake = st.faked.get(id);
            Show::Dialog(Dialog {
                title: "Edit Message".into(),
                about: Some("Only you see this, until Discord restarts. Enter saves, Shift+Enter starts a new line.".into()),
                width: 600.,
                blocks: vec![Block::Input],
                buttons: [("Save", Press::Save)].into_iter().chain(fake.map(|_| ("Show Original", Press::Reset))).map(|(t, p)| (t.into(), p)).collect(),
                input: Some((channel.clone(), id.clone(), fake.map(String::as_str).or(m.msg.s("content")).unwrap_or("").into())),
                ..Default::default()
            })
        }
        (Do::Translate { account, dismiss, .. }, Target::Message { channel, id }) => {
            if !app.s().plugins.translate || crate::translate::action(&app.st(), channel, id) != Some((account, dismiss)) {
                return Show::Nothing;
            }
            crate::translate::received(app, channel, id, account, dismiss).await
        }
        (Do::Embeds { suppress, account }, Target::Message { channel, id }) => {
            if app.set_embeds(channel, id, account, suppress).await {
                Show::Nothing
            } else {
                say("Couldn't change embeds")
            }
        }
        (Do::Highlight, Target::Message { channel, id }) => {
            app.toggle_highlight(channel, id);
            Show::Nothing
        }
        (Do::History, Target::Message { id, .. }) => {
            // The emojis in it, as Discord's own client loads them. Without their pictures, their names are shown.
            let ids = {
                let st = app.st();
                let mut v: Vec<String> = st
                    .edits
                    .get(id)
                    .into_iter()
                    .flatten()
                    .map(|o| &o.text[..])
                    .chain(st.messages.get(id).and_then(|m| m.msg.s("content")))
                    .flat_map(crate::markdown::emojis)
                    .collect();
                v.sort();
                v.dedup();
                v.truncate(40);
                v
            };
            let urls: Vec<String> = ids.iter().map(|e| format!("{}/emojis/{e}.png?size=48", app.cdn)).collect();
            let load = futures_util::future::join_all(urls.iter().map(|u| tokio::time::timeout(Duration::from_secs(2), picture(app, u, 48))));
            let (mut pictures, mut known) = (vec![], std::collections::HashMap::new());
            for (e, p) in ids.into_iter().zip(load.await) {
                if let Ok(Some(p)) = p {
                    known.insert(e, pictures.len());
                    pictures.push(p)
                }
            }
            history(&app.st(), id, &known).map_or_else(|| say("This message isn't loaded anymore"), |d| Show::Dialog(Dialog { pictures, ..d }))
        }
        (Do::Forget, Target::Message { channel, id }) => {
            app.forget_message(channel, id);
            Show::Nothing
        }
        (Do::ForgetAll, Target::User(id)) => {
            let c = chat(id, &app.st()).cloned();
            if let Some(c) = c {
                app.forget_channel(&c)
            }
            Show::Nothing
        }
        (Do::ForgetAll, Target::Channel(id) | Target::Log(id)) => {
            app.forget_channel(id);
            Show::Nothing
        }
        (_, Target::Message { id, .. }) => {
            let Some(m) = app.st().messages.get(id).map(|c| c.msg.clone()) else { return say("This message isn't loaded anymore") };
            match d {
                Do::CopyFile => told(copy_file(app, &m).await),
                Do::SaveVoice => told(save_voice(app, &m).await),
                _ => Show::Nothing,
            }
        }
        _ => Show::Nothing,
    }
}

/// MessageLogger: everything a message said, each under the time it was written.
fn history(st: &State, id: &str, emojis: &std::collections::HashMap<String, usize>) -> Option<Dialog> {
    let m = &st.messages.get(id)?.msg;
    let old: Vec<Old> = st.edits.get(id).cloned().unwrap_or_default();
    let time = |t: &str| secs_from_iso(t).map_or("Unknown".into(), crate::server::ago);
    let mut tabs: Vec<(String, Vec<Block>)> = old
        .iter()
        .map(|o| (&o.at[..], &o.text[..]))
        .chain([(written(m), m.s("content").unwrap_or(""))])
        .map(|(at, t)| (time(at), vec![Block::Said(crate::markdown::parse(t, &crate::markdown::Names { st, msg: m, emojis }))]))
        .collect();
    // It was edited before anything was logged.
    let (first, sent) = (old.first().map_or(written(m), |o| &o.at), m.s("timestamp").unwrap_or(""));
    if secs_from_iso(first) != secs_from_iso(sent) {
        tabs.insert(0, (time(sent), vec![Block::Text("This edit state was not logged so it can't be displayed.".into())]))
    }
    Some(Dialog { title: "Message Edit History".into(), width: 800., tab: tabs.len() - 1, tabs, ..Default::default() })
}

pub fn told(r: Result<String, String>) -> Show {
    match r {
        Ok(t) => Show::Toast(t),
        Err(t) => Show::Sorry(t),
    }
}

fn sorted(v: Value) -> Value {
    match v {
        Value::Array(a) => a.into_iter().map(sorted).collect(),
        Value::Object(o) => {
            let mut l: Vec<_> = o.into_iter().map(|(k, v)| (k, sorted(v))).collect();
            l.sort_by_key(|(k, _)| k.to_lowercase());
            Value::Object(l.into_iter().collect())
        }
        v => v,
    }
}
/// ViewRaw's text for something.
fn json_text(mut v: Value, s: &Settings) -> String {
    if s.raw_strip {
        let hide = |v: &mut Value| {
            if let Some(o) = v.as_object_mut() {
                for k in ["email", "phone", "store_country", "personal_connection_id"] {
                    o.shift_remove(k);
                }
            }
        };
        for k in ["author", "user"] {
            if let Some(u) = v.get_mut(k) {
                hide(u)
            }
        }
        if v.s("username").is_some() {
            hide(&mut v)
        }
    }
    if s.raw_sort {
        v = sorted(v)
    }
    let mut out = vec![];
    let mut w = serde_json::Serializer::with_formatter(&mut out, serde_json::ser::PrettyFormatter::with_indent(b"    "));
    let _ = serde::Serialize::serialize(&v, &mut w);
    String::from_utf8(out).unwrap_or_default()
}

fn raw(v: Value, kind: &str, content: Option<&str>, s: &Settings) -> Show {
    let json = json_text(v, s);
    let mut d = Dialog { title: format!("Raw {kind} Data"), width: 800., ..Default::default() };
    d.buttons.push((format!("Copy {kind} Data"), Press::Copy(json.clone())));
    if let Some(c) = content.filter(|c| !c.is_empty()) {
        d.blocks.extend([Block::Heading("Message Content".into()), Block::Code(c.into()), Block::Heading("Message Data".into())]);
        d.buttons.push(("Copy Raw Content".into(), Press::Copy(c.into())));
    }
    d.blocks.push(Block::Code(json));
    Show::Dialog(d)
}

/// Only used with addresses made here, on Discord's image host.
pub async fn picture(app: &App, url: &str, max: u32) -> Option<Picture> {
    let r = app.http.get(url.replacen("https://cdn.discordapp.com", &app.cdn, 1)).timeout(Duration::from_secs(15)).send().await.ok()?;
    if !r.status().is_success() {
        return None;
    }
    let b = r.bytes().await.ok()?;
    tokio::task::spawn_blocking(move || Picture::decode(&b, max).ok()).await.ok()?
}

/// The picture of somebody without one.
fn plain(id: &str) -> String {
    ((id.parse::<u64>().unwrap_or(0) >> 22) % 6).to_string()
}

/// The picture somebody's profile shows: their avatar (1) or banner (2), with the kind of profile above that. Only the whole
/// profile and a popout can be the one for a server.
fn on_profile(st: &State, id: &str, what: u64) -> Option<(&'static str, String, String)> {
    let own: Option<Value> = st.profiles.get(id).filter(|_| what >> 8 != 2).and_then(|p| serde_json::from_str(p).ok());
    let guild = own.as_ref().and_then(|p| p.s("guild_id"));
    if what & 0xff == 2 {
        return guild
            .zip(own.as_ref().and_then(|p| p.s("banner")))
            .map(|(g, h)| ("guilds", format!("{g}/users/{id}/banners"), h.into()))
            .or_else(|| Some(("banners", id.into(), st.banners.get(id)?.clone())));
    }
    let server = guild.and_then(|g| Some(("guilds", format!("{g}/users/{id}/avatars"), st.member_avatars.get(&(g.into(), id.into()))?.clone())));
    server.or_else(|| {
        Some(match &st.users.get(id)?.avatar {
            Some(h) => ("avatars", id.into(), h.clone()),
            None => ("embed", "avatars".into(), plain(id)),
        })
    })
}
/// Whose picture the direct message that's open shows.
fn opened(st: &State) -> Option<Target> {
    let c = st.open.as_ref()?;
    if st.groups.contains_key(c) {
        Some(Target::Channel(c.clone()))
    } else {
        st.with.get(c).map(|u| Target::User(u.clone()))
    }
}
/// ViewIcons: an avatar or a banner on a profile was clicked, or the picture of the direct message that's open. WhoReacted: or somebody who reacted.
pub fn view(app: &Arc<App>, id: u64, what: u64) {
    if what & 0xff == 5 {
        return app.open_profile(id);
    }
    if what & 0xff > 2 {
        app.check_open();
        let of = opened(&app.st());
        return match of {
            Some(t) => start(app, Do::Avatar, t),
            None => crate::pop::send(app, Show::Sorry("There is no image".into())),
        };
    }
    let i = on_profile(&app.st(), &id.to_string(), what);
    let app = app.clone();
    app.rt.clone().spawn(async move {
        let r = image(&app, i).await;
        crate::pop::send(&app, r)
    });
}

/// (kind, owner, hash)
async fn image(app: &App, i: Option<(&str, String, String)>) -> Show {
    let Some((kind, id, h)) = i else { return Show::Sorry("There is no image".into()) };
    let base = if id.is_empty() { format!("{}/{kind}/{h}", app.cdn) } else { format!("{}/{kind}/{id}/{h}", app.cdn) };
    let s = app.s();
    // Animated pictures (their names start with a_) only move as webp or gif.
    let link = |size: u32| {
        if kind == "embed" {
            format!("{base}.png")
        } else if id.is_empty() {
            format!("{base}.png?size={size}")
        } else if h.starts_with("a_") {
            format!("{base}.webp?size={size}&animated=true")
        } else {
            format!("{base}.{}?size={size}", if matches!(s.icon_format.as_str(), "png" | "jpg") { &s.icon_format } else { "webp" })
        }
    };
    // Shown here as png, which Windows always reads. Decorations only exist as png.
    match picture(app, &format!("{base}.png?size={}", s.icon_size.clamp(16, 4096)), 1024).await {
        Some(p) => {
            Show::Dialog(Dialog { plain: true, pictures: vec![p], buttons: vec![("Open in Browser".into(), Press::Open(link(4096)))], ..Default::default() })
        }
        None => Show::Sorry("Couldn't load the image".into()),
    }
}

/// Only Discord's own file hosts, so a message can't point cutecord somewhere else.
async fn fetch_attachment(app: &App, a: &Value, max: u64) -> Option<Bytes> {
    let u = reqwest::Url::parse(a.s("url")?).ok()?;
    if u.scheme() != "https" || !matches!(u.host_str()?, "cdn.discordapp.com" | "media.discordapp.net") || a["size"].as_u64()? > max {
        return None;
    }
    let r = app.http.get(u.as_str().replacen("https://cdn.discordapp.com", &app.cdn, 1)).timeout(Duration::from_secs(20)).send().await.ok()?;
    if r.status().is_success() {
        r.bytes().await.ok()
    } else {
        None
    }
}

async fn copy_file(app: &App, m: &Value) -> Result<String, String> {
    copy_attachment(app, text_file(m).ok_or("This message has no text file")?).await
}
pub async fn copy_attachment(app: &App, a: &Value) -> Result<String, String> {
    if a["size"].as_u64() > Some(5 << 20) {
        return Err("Files over 5 MB aren't copied".into());
    }
    let b = fetch_attachment(app, a, 5 << 20).await.ok_or("Couldn't download the file")?;
    crate::win::copy(std::str::from_utf8(&b).map_err(|_| "This isn't a text file")?);
    Ok("Copied to clipboard!".into())
}

/// The download button of a voice message was pressed. `shown`: what its player shows.
pub fn save_shown(app: &Arc<App>, shown: [u64; 2]) {
    if std::env::var_os("CUTECORD_SANDBOX").is_some() {
        eprintln!("voice message: {shown:?}")
    }
    let is = |v: &Value| v.s("id").and_then(|i| i.parse().ok()).is_some_and(|i: u64| shown.contains(&i));
    let id = app.st().messages.iter().find(|(_, c)| voice_file(&c.msg).is_some_and(|f| is(&c.msg) || is(f))).map(|(i, _)| i.clone());
    start(app, Do::SaveVoice, Target::Message { channel: String::new(), id: id.unwrap_or_default() });
}

async fn save_voice(app: &App, m: &Value) -> Result<String, String> {
    let a = voice_file(m).ok_or("This isn't a voice message")?;
    let b = fetch_attachment(app, a, 200 << 20).await.ok_or("Couldn't download the voice message")?;
    let home = std::env::var_os("USERPROFILE").ok_or("There's no Downloads folder")?;
    let id: String = m.s("id").unwrap_or("0").chars().filter(char::is_ascii_digit).collect();
    let name = format!("voice-message-{id}.ogg");
    std::fs::write(std::path::Path::new(&home).join("Downloads").join(&name), b).map_err(|e| format!("Couldn't save it: {e}"))?;
    Ok(format!("Saved {name} to Downloads"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn n(kind: Role, id: &str, name: &str, x: i32, y: i32, w: i32, h: i32) -> Node {
        Node { kind, id: id.into(), name: name.into(), r: [x, y, x + w, y + h] }
    }
    fn state() -> State {
        let mut st = State { me: "1".into(), ..Default::default() };
        let s = crate::settings::Settings::busy();
        let mut m = json!({ "id": "77", "channel_id": "5", "content": "hi <@3>", "author": { "id": "2", "username": "bob", "global_name": "Bobby" }, "member": { "nick": "Boss" }, "mentions": [{ "id": "3", "username": "eve", "global_name": "Eve" }] });
        crate::plugins::rewrite(&mut m, &s, &mut st, None);
        st.guilds.insert("9".into(), Guild { name: "Home".into(), ..Default::default() });
        st
    }
    #[test]
    fn raw_data_is_sorted_and_has_nothing_private() {
        let v = json!({ "id": "1", "author": { "username": "a", "email": "x", "phone": null }, "Content": "hi" });
        let mut s = Settings::busy();
        assert_eq!(json_text(v.clone(), &s), "{\n    \"author\": {\n        \"username\": \"a\"\n    },\n    \"Content\": \"hi\",\n    \"id\": \"1\"\n}");
        (s.raw_sort, s.raw_strip) = (false, false);
        assert_eq!(serde_json::from_str::<Value>(&json_text(v.clone(), &s)).unwrap(), v);
        assert!(json_text(v, &s).starts_with("{\n    \"id\""));
    }
    #[tokio::test]
    async fn translate_needs_text_and_distinguishes_discords_menu_item() {
        let app = App::new(Settings::default()).unwrap();
        *app.st() = state();
        let target = Target::Message { channel: "5".into(), id: "77".into() };
        let button = Do::Translate { account: 1, dismiss: false, native: false };
        let list = |of, ids: &[&str]| {
            let mut l = entries(&app, &target);
            only(&mut l, of, ids.iter().copied(), &app.st());
            l.into_iter().find(|d| matches!(d, Do::Translate { .. })).map(Do::label)
        };
        let copy = "cm1-root-copy-text";
        assert_eq!(list(Of::Message, &[copy]), None);
        app.settings.write().unwrap().plugins.translate = true;
        assert_eq!(list(Of::Message, &[copy]), Some((Some(Svg::Translate), "Translate")));
        assert_eq!(list(Of::Message, &["cm1-root-copy-link"]), None);
        assert_eq!(list(Of::User, &[copy]), None);
        for item in ["cm1-root-translate", "cm1-root-revert-translation"] {
            assert_eq!(list(Of::Message, &[copy, item]), Some((Some(Svg::Translate), "Translate (cutecord)")));
        }
        assert_eq!(Do::Translate { account: 1, dismiss: true, native: true }.label().1, "Dismiss");
        app.st().me = "3".into();
        assert!(matches!(run(&app, button, &target).await, Show::Nothing));
        app.st().messages.get_mut("77").unwrap().msg["content"] = "".into();
        assert_eq!(list(Of::Message, &[copy]), None);
    }

    #[test]
    fn menus_are_told_apart() {
        assert_eq!(menu_of(["Item 1", "cm1-root-quick-0"]), Some(Of::Message));
        assert_eq!(menu_of(["cm12-root-user-profile"]), Some(Of::User));
        assert_eq!(menu_of(["cm3-root-mark-guild-read"]), Some(Of::Guild));
        assert_eq!(menu_of(["cm3-root-mark-channel-read", "cm3-root-edit-channel"]), Some(Of::Channel));
        assert_eq!(menu_of(["cm3-root-mark-channel-read", "cm3-root-user-profile"]), Some(Of::User));
        assert_eq!(menu_of(["rail-home", "cm1-root-premium-subscribe"]), Some(Of::Header));
        assert_eq!(menu_of(["cm3-root-copy-link", "cm3-root-copy-id"]), Some(Of::Message));
        for ids in [["cm3-root-devmode-copy-id-77", "cm3-root-copy-link"], ["cm3-root-copy-link", "cm3-root-devmode-copy-id-77"]] {
            assert_eq!(menu_of(ids), Some(Of::Message));
            assert_eq!(exact(ids, Of::Message, &state()), Some(Target::Message { channel: "5".into(), id: "77".into() }));
        }
        assert_eq!(menu_of(["cm3-root-something", "rail-home"]), None);
        assert_eq!(menu_of(["cm3-root-devmode-copy-id-1", "cm3-root-user-profile"]), Some(Of::User));
        for l in [&["cm3-root-duplicate-role", "cm3-root-view-as-role"][..], &["cm3-root-devmode-copy-id-1"]] {
            assert_eq!(menu_of(l.iter().copied()), Some(Of::Role))
        }
        for i in ["cm3-root-change-avatar", "cm3-root-reset-decoration"] {
            assert_eq!(menu_of([i]), Some(Of::Editor))
        }
        assert_eq!(menu_of(["cm3-root-change-banner", "change-avatar"]), None);
        for i in ["user-profile-overflow-copy-info-1", "cm1-root-user-profile-overflow-block"] {
            assert_eq!(menu_of([i]), Some(Of::Profile))
        }
        assert_eq!(menu_of(["user-profile-overflow-menu"]), None);
    }
    #[test]
    fn only_mentions_and_quotes_are_looked_up() {
        // As in Discord's tree: a reply to something that isn't loaded, with two mentions, and the message after it.
        let chat = [
            n(Role::Row, "", "bob , hi", 0, 0, 500, 90),
            n(Role::Other, "chat-messages-5-77", "bob , hi", 0, 10, 500, 70),
            n(Role::Row, "", "Message could not be loaded", 90, 12, 170, 18),
            n(Role::Text, "", "Message could not be loaded", 90, 12, 170, 18),
            n(Role::Text, "", "bob 2:48 AM", 70, 34, 400, 22),
            n(Role::Row, "", "bob", 70, 34, 60, 21),
            n(Role::Other, "message-content-77", "", 70, 56, 400, 22),
            n(Role::Row, "", "@unknown-user", 70, 56, 100, 21),
            n(Role::Text, "", " and ", 170, 56, 30, 22),
            n(Role::Row, "", "@unknown-user", 200, 56, 100, 21),
            n(Role::Row, "", "#general", 300, 56, 60, 21),
            n(Role::Other, "chat-messages-5-78", "bob , ho", 0, 80, 500, 48),
            n(Role::Row, "", "bob", 70, 82, 60, 21),
            n(Role::Other, "message-content-78", "ho", 70, 104, 400, 22),
        ];
        let on = |x, y| pointed(&chat, (x, y));
        assert_eq!(
            [on(100, 20), on(100, 60), on(250, 60)],
            [Some(("5", "77", On::Quote)), Some(("5", "77", On::Mention(0, 2))), Some(("5", "77", On::Mention(1, 2)))]
        );
        // The rest of the message, the author, a channel, and nothing at all.
        for (x, y) in [(400, 20), (90, 40), (180, 60), (320, 60), (450, 60), (100, 110), (100, 300)] {
            assert_eq!(on(x, y), None, "{x},{y}")
        }
    }
    #[test]
    fn finds_what_was_clicked() {
        let st = state();
        let chat = vec![
            n(Role::Row, "", "Boss (bob) , hi", 0, 0, 500, 60),
            n(Role::Other, "chat-messages-5-77", "Boss (bob) , hi", 0, 10, 500, 48),
            n(Role::Row, "", "Boss (bob)", 70, 12, 60, 20),
            n(Role::Text, "", "Boss (bob)", 70, 12, 60, 20),
            n(Role::Other, "message-content-77", "", 70, 34, 400, 22),
            n(Role::Text, "", "hi ", 70, 34, 20, 22),
            n(Role::Row, "", "@Eve", 90, 34, 40, 22),
        ];
        let user = |x, y| target(Of::User, &chat, (x, y), &st);
        assert_eq!(target(Of::Message, &chat, (200, 40), &st), Some(Target::Message { channel: "5".into(), id: "77".into() }));
        assert_eq!(
            (user(20, 30), user(80, 20), user(100, 40)),
            (Some(Target::User("2".into())), Some(Target::User("2".into())), Some(Target::User("3".into())))
        );
        assert_eq!(target(Of::Message, &chat, (200, 90), &st), None);
        assert_eq!(menu_target(&["cm3-root-devmode-copy-id-99".into()], Of::Message, &chat, (200, 40), &st), None);
        assert_eq!(target(Of::Message, &chat[4..], (200, 40), &st), target(Of::Message, &chat, (200, 40), &st));
        // The author's names as ShowMeYourName draws them, while somebody else is called like that.
        let mut st = state();
        st.note_shown("Boss", "2");
        st.note_shown("bob", "8");
        let chat = [
            n(Role::Other, "chat-messages-5-77", "bob\u{a0}(Boss) , hi", 0, 10, 500, 48),
            n(Role::Row, "", "bob\u{a0}(Boss)", 70, 12, 90, 20),
            n(Role::Text, "", "bob", 70, 12, 40, 20),
            n(Role::Text, "", "\u{a0}(Boss)", 110, 12, 50, 20),
        ];
        for x in [80, 120] {
            assert_eq!(target(Of::User, &chat, (x, 20), &st), Some(Target::User("2".into())))
        }
    }
    #[test]
    fn lists_and_servers() {
        let mut st = state();
        let list = vec![
            n(Role::Row, "", "bob, Online via mobile Boss (bob) In voice", 0, 0, 200, 40),
            n(Role::Other, "", "bob, Online via mobile", 5, 5, 30, 30),
            n(Role::Text, "", "Boss (bob)", 40, 5, 80, 20),
            n(Role::Row, "rail-guild", "Unread messages, Home", 0, 100, 70, 40),
            n(Role::Text, "", "Home", 0, 100, 1, 1),
            n(Role::Row, "", "Stranger", 0, 200, 70, 40),
        ];
        assert_eq!(target(Of::User, &list, (190, 20), &st), Some(Target::User("2".into())));
        assert_eq!(target(Of::User, &list, (30, 210), &st), None);
        assert_eq!(target(Of::Guild, &list, (30, 110), &st), Some(Target::Guild("9".into())));
        // Two servers with one name can't be told apart.
        st.guilds.insert("8".into(), Guild { name: "Home".into(), ..Default::default() });
        assert_eq!(target(Of::Guild, &list, (30, 110), &st), None);
    }
    #[test]
    fn channels_with_a_log() {
        let mut st = state();
        for (c, name) in [("5", "general"), ("6", "general"), ("7", "memes")] {
            st.guilds.get_mut("9").unwrap().channels.insert(c.into(), json!({ "id": c, "name": name }));
        }
        st.screen = "9".into();
        let list = vec![
            n(Role::Row, "", "general, unread", 0, 0, 200, 30),
            n(Role::Text, "", "general", 30, 5, 80, 20),
            n(Role::Row, "", "memes", 0, 30, 200, 30),
            n(Role::Text, "", "memes", 30, 35, 80, 20),
        ];
        assert_eq!(target(Of::Channel, &list, (50, 10), &st), None);
        st.edits.insert("77".into(), vec![Old::default()]);
        assert_eq!(target(Of::Channel, &list, (50, 10), &st), Some(Target::Log("5".into())));
        assert_eq!(target(Of::Channel, &list, (50, 40), &st), Some(Target::Channel("7".into())));
        // A thread, and one that the menu names itself.
        st.threads.insert("8".into(), json!({ "id": "8", "guild_id": "9", "name": "plans" }));
        let thread = [n(Role::Row, "", "plans", 0, 0, 200, 30)];
        assert_eq!(target(Of::Channel, &thread, (50, 10), &st), Some(Target::Channel("8".into())));
        assert_eq!(exact(["cm3-root-mute-channel", "cm3-root-devmode-copy-id-8"], Of::Channel, &st), Some(Target::Channel("8".into())));
        assert_eq!(exact(["cm3-root-devmode-copy-id-123"], Of::Channel, &st), None);
        for (c, g) in [("5", "9"), ("6", "9"), ("7", "9")] {
            st.channel_guild.insert(c.into(), g.into());
        }
        assert!(channel(&st, "8").is_some() && channel(&st, "7").is_some() && channel(&st, "123").is_none());
        // Groups: by their name, or by who's in them.
        st.dm = true;
        st.users.insert("4".into(), User { username: "eve".into(), name: Some("Eve".into()), ..Default::default() });
        st.groups.insert("70".into(), json!({ "id": "70", "type": 3, "name": "", "recipient_ids": ["2", "4"] }));
        st.groups.insert("71".into(), json!({ "id": "71", "type": 3, "name": "general" }));
        let list = vec![
            n(Role::Row, "", "", 0, 0, 200, 30),
            n(Role::Text, "", "Bobby, Eve", 30, 5, 80, 20),
            n(Role::Row, "", "", 0, 30, 200, 30),
            n(Role::Text, "", "general", 30, 35, 80, 20),
        ];
        assert_eq!([10, 40].map(|y| target(Of::Channel, &list, (50, y), &st)), ["70", "71"].map(|i| Some(Target::Channel(i.into()))));
        assert_eq!(name(Do::Avatar, &Target::Channel("70".into())), "View Icon");
    }
    #[tokio::test]
    async fn people_in_a_dialog_have_a_menu() {
        let app = App::new(Settings::busy()).unwrap();
        let list = |g: &str, id: &str| entries(&app, &Target::Member(g.into(), id.into()));
        {
            let mut st = app.st();
            st.note_user(&json!({ "id": "2", "username": "bob", "avatar": "aa" }));
            st.member_avatars.insert(("9".into(), "2".into()), "cc".into());
            st.with.insert("71".into(), "2".into());
            st.screen = "8".into()
        }
        // The avatar for the dialog's server, whichever is on the screen.
        let l = list("9", "2");
        assert!(l[..2] == [Do::Profile, Do::Message] && l.last() == Some(&Do::CopyId) && l.contains(&Do::Avatar) && l.contains(&Do::ServerAvatar));
        assert!(!list("8", "2").contains(&Do::ServerAvatar));
        // No conversation yet, and nothing known: only what still works.
        let l = list("9", "3");
        assert!(l[0] == Do::Profile && !l.contains(&Do::Message) && !l.contains(&Do::Avatar) && l.last() == Some(&Do::CopyId));
        // There's one with everybody but yourself if Discord can be told to open them.
        *app.icons.lock().unwrap() = Some(crate::cave::Table::talking());
        app.st().me = "4".into();
        assert_eq!(["2", "3", "4"].map(|id| list("9", id).contains(&Do::Message)), [true, true, false]);
        // Discord's own menu has these itself.
        assert!(!entries(&app, &Target::User("2".into())).iter().any(|d| matches!(d, Do::Profile | Do::Message | Do::CopyId)));
    }
    #[test]
    fn the_editors_avatar_can_be_viewed() {
        let mut st = state();
        st.me.clear();
        assert_eq!(target(Of::Editor, &[], (0, 0), &st), None);
        st.me = "2".into();
        assert_eq!(target(Of::Editor, &[], (0, 0), &st), Some(Target::User("2".into())));
        let left = |of: Of, id: &str, st: &State| {
            let mut l = vec![Do::Avatar, Do::ServerAvatar, Do::Decoration, Do::Banner, Do::CopyUrl, Do::Raw, Do::ServerInfo];
            only(&mut l, of, ["cm3-root-change-avatar", id], st);
            l
        };
        let (usual, all) = (vec![Do::Avatar, Do::Decoration], vec![Do::Avatar, Do::ServerAvatar, Do::Decoration]);
        assert_eq!(left(Of::Editor, "cm3-root-reset-avatar", &st), usual);
        // Somebody else's doesn't matter.
        for (g, who) in [("9", "2"), ("8", "4")] {
            st.member_avatars.insert((g.into(), who.into()), "cc".into());
        }
        assert_eq!([left(Of::Editor, "cm3-root-reset-avatar", &st), left(Of::Editor, "cm3-root-remove-avatar", &st)], [all, usual.clone()]);
        st.member_avatars.insert(("8".into(), "2".into()), "dd".into());
        assert_eq!(left(Of::Editor, "cm3-root-reset-avatar", &st), usual);
        assert_eq!((left(Of::Header, "", &st), left(Of::User, "", &st).len()), (vec![Do::ServerInfo], 7));
    }
    #[test]
    fn a_log_from_somebodys_menu() {
        let mut st = State::default();
        for (c, u) in [("70", "2"), ("71", "3")] {
            st.with.insert(c.into(), u.into());
        }
        st.groups.insert("80".into(), Value::Null);
        st.channel_guild.insert("10".into(), "9".into());
        let mut of = |open: Option<&str>| {
            st.open = open.map(Into::into);
            ["2", "4"].map(|u| chat(u, &st).cloned().unwrap_or_default())
        };
        // A server's channel, a chat with somebody, a group, and the list of friends.
        assert_eq!(
            (of(Some("10")), of(Some("71")), of(Some("80")), of(None)),
            (["10".into(), "10".into()], ["70".into(), "71".into()], [String::new(), "80".into()], ["70".into(), String::new()])
        );
    }
    #[test]
    fn pictures_on_profiles() {
        let mut st = state();
        // Direct messages: with somebody, and with a group.
        st.groups.insert("70".into(), json!({ "id": "70", "type": 3 }));
        st.with.insert("71".into(), "2".into());
        assert_eq!(
            ["70", "71", "72"].map(|c| {
                st.open = Some(c.into());
                opened(&st)
            }),
            [Some(Target::Channel("70".into())), Some(Target::User("2".into())), None]
        );
        let user = json!({ "id": "2", "username": "bob", "avatar": "aa" });
        st.note_user(&user);
        st.banners.insert("2".into(), "bb".into());
        let pic = |k: &'static str, o: &str, h: &str| Some((k, o.to_string(), h.to_string()));
        assert_eq!([0x101, 0x202, 0x002].map(|w| on_profile(&st, "2", w)), [pic("avatars", "2", "aa"), pic("banners", "2", "bb"), pic("banners", "2", "bb")]);
        // The profile for a server has that one's, but not in a direct message.
        st.member_avatars.insert(("9".into(), "2".into()), "cc".into());
        st.note_profile("2", &json!({ "user": user, "guild_member_profile": { "guild_id": "9", "banner": "dd" } }));
        assert_eq!(
            [0x101, 0x201, 0x102, 0x202].map(|w| on_profile(&st, "2", w)),
            [pic("guilds", "9/users/2/avatars", "cc"), pic("avatars", "2", "aa"), pic("guilds", "9/users/2/banners", "dd"), pic("banners", "2", "bb")]
        );
        assert_eq!([1, 2].map(|w| on_profile(&st, "77", w)), [None, None]);
    }
    #[test]
    fn roles_and_profiles() {
        let mut st = state();
        let mut g = Guild::default();
        for (i, name) in [("20", "Mods"), ("21", "Twins"), ("22", "Twins")] {
            g.roles.insert(i.into(), json!({ "id": i, "name": name }));
        }
        st.guilds.insert("9".into(), g);
        st.channel_guild.insert("5".into(), "9".into());
        st.open = Some("5".into());
        let list = [
            n(Role::Other, "", "", 0, 0, 400, 400),
            n(Role::Other, "", "bob, Online", 10, 10, 80, 80),
            n(Role::Other, "", "", 0, 100, 90, 20),
            n(Role::Text, "", "Mods", 20, 102, 60, 16),
            n(Role::Text, "", "Twins", 100, 102, 60, 16),
        ];
        let role = |i: &str| Some(Target::Role { guild: "9".into(), id: i.into() });
        assert_eq!([(30, 110), (110, 110)].map(|at| target(Of::Role, &list, at, &st)), [role("20"), None]);
        assert_eq!(exact(["cm3-root-devmode-copy-id-22"], Of::Role, &st), role("22"));
        assert_eq!(target(Of::Profile, &list, (300, 30), &st), Some(Target::Profile("2".into())));
        // What Vencord shows of a profile: the one for this server, or the usual one.
        st.note_profile("2", &json!({ "user": { "id": "2" }, "user_profile": { "bio": "hi" }, "premium_type": 2, "mutual_guilds": [] }));
        assert_eq!(serde_json::from_str::<Value>(&st.profiles["2"]).unwrap(), json!({ "user_id": "2", "bio": "hi", "premium_type": 2 }));
        st.note_profile("2", &json!({ "user": { "id": "2" }, "user_profile": { "bio": "hi" }, "guild_member_profile": { "guild_id": "9", "bio": "yo" } }));
        assert_eq!(serde_json::from_str::<Value>(&st.profiles["2"]).unwrap(), json!({ "user_id": "2", "guild_id": "9", "bio": "yo" }));
    }
    #[test]
    fn raw_data_is_what_discord_said() {
        let mut st = State::default();
        st.note_user(&json!({ "id": "2", "username": "bob", "bot": false, "avatar": "a" }));
        st.note_user(&json!({ "id": "2", "username": "bob", "avatar": "b" }));
        assert_eq!(serde_json::from_str::<Value>(&st.raw_users["2"]).unwrap(), json!({ "id": "2", "username": "bob", "bot": false, "avatar": "b" }));
        st.note_guild(&json!({ "id": "9", "member_count": 5, "channels": [{ "id": "1" }], "properties": { "name": "S", "features": ["X"] } }));
        st.note_guild(&json!({ "id": "9", "name": "T" }));
        assert_eq!(st.guilds["9"].raw, json!({ "id": "9", "member_count": 5, "name": "T", "features": ["X"] }));
    }
    #[test]
    fn everything_a_message_said() {
        let mut st = State::default();
        let names = |st: &State| {
            let d = history(st, "1", &Default::default()).unwrap();
            let t: Vec<String> = d
                .tabs
                .iter()
                .map(|(_, b)| match &b[..] {
                    [Block::Said(t)] => t[0].text.clone(),
                    _ => "-".into(),
                })
                .collect();
            (t, d.tab, d.tabs[0].0.clone())
        };
        assert!(history(&st, "1", &Default::default()).is_none());
        let s = Settings::busy();
        let mut see = |text: &str, edited: Value| {
            crate::plugins::rewrite(
                &mut json!({ "id": "1", "channel_id": "9", "author": { "id": "2" }, "content": text, "timestamp": "2026-01-02T12:00:00.123000+00:00", "edited_timestamp": edited }),
                &s,
                &mut st,
                None,
            )
        };
        see("a", Value::Null);
        see("b", "2026-01-03T12:00:00+00:00".into());
        see("c", "2026-01-04T12:00:00+00:00".into());
        assert_eq!(st.edits["1"].iter().map(|o| &o.at[8..10]).collect::<Vec<_>>(), ["02", "03"]);
        let day = |d: &str| crate::server::ago(secs_from_iso(&format!("2026-01-{d}T12:00:00")).unwrap());
        assert_eq!(names(&st), (["a", "b", "c"].map(String::from).to_vec(), 2, day("02")));
        // What it said first wasn't seen.
        st.edits.get_mut("1").unwrap().remove(0);
        assert_eq!(names(&st), (["-", "b", "c"].map(String::from).to_vec(), 2, day("02")));
        st.edits.clear();
        assert_eq!(names(&st), (["-", "c"].map(String::from).to_vec(), 1, day("02")));
    }
    #[test]
    fn avatars_of_one_server() {
        let (mut st, s) = (State { screen: "9".into(), ..Default::default() }, Settings::busy());
        let member = |st: &mut State, g: &str, a: Value| {
            crate::plugins::rewrite(
                &mut json!({ "guild_id": g, "members": [{ "user": { "id": "2", "username": "bob", "avatar": "x" }, "avatar": a, "roles": [] }] }),
                &s,
                st,
                None,
            )
        };
        member(&mut st, "8", "other".into());
        assert_eq!(st.server_avatar("2"), None);
        member(&mut st, "9", "a_1".into());
        assert_eq!(st.server_avatar("2"), Some(("9".into(), "a_1".into())));
        member(&mut st, "9", Value::Null);
        assert_eq!(st.server_avatar("2"), None);
    }
    #[test]
    fn reactions_are_counted() {
        let mut st = state();
        let e = |n: &str| json!({ "message_id": "77", "emoji": { "id": null, "name": n } });
        st.react(&e("a"), 1);
        st.react(&e("a"), 1);
        st.react(&e("b"), 1);
        st.react(&e("b"), -1);
        assert_eq!(st.messages["77"].msg["reactions"], json!([{ "emoji": { "id": null, "name": "a" }, "count": 2 }]));
        st.react(&json!({ "message_id": "77" }), 0);
        assert_eq!(st.messages["77"].msg["reactions"], json!([]));
    }
}
