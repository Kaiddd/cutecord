//! What the plugins need to remember about the account, kept only in memory.
use crate::cave::Typing;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub const VIEW_CHANNEL: u64 = 1 << 10;
pub const SEND_MESSAGES: u64 = 1 << 11;
pub const MANAGE_MESSAGES: u64 = 1 << 13;
pub const EMBED_LINKS: u64 = 1 << 14;
pub const ATTACH_FILES: u64 = 1 << 15;
pub const READ_MESSAGE_HISTORY: u64 = 1 << 16;
pub const EXTERNAL_EMOJIS: u64 = 1 << 18;
pub const EXTERNAL_STICKERS: u64 = 1 << 37;
const ADMINISTRATOR: u64 = 1 << 3;

/// The types of messages Discord has a Reply button for (Vencord's MessageTypeSets.REPLYABLE), from the table its client looks them up in.
pub fn replyable(kind: u64) -> bool {
    matches!(kind, 0 | 7 | 19 | 20 | 23..=25 | 32..=42 | 45 | 46 | 69)
}
/// Those that count as written by somebody, which is what it lets you edit when that's you.
pub fn editable(kind: u64) -> bool {
    matches!(kind, 0 | 19 | 20 | 23 | 26 | 41 | 45 | 47)
}

pub trait Json {
    fn s(&self, k: &str) -> Option<&str>;
    fn list(&self, k: &str) -> &[Value];
}
impl Json for Value {
    fn s(&self, k: &str) -> Option<&str> {
        self.get(k)?.as_str()
    }
    fn list(&self, k: &str) -> &[Value] {
        self.get(k).and_then(Value::as_array).map_or(&[], |v| v)
    }
}

pub fn bits(v: Option<&Value>) -> u64 {
    match v {
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        Some(v) => v.as_u64().unwrap_or(0),
        None => 0,
    }
}
pub fn snowflake_secs(id: &str) -> u64 {
    (id.parse::<u64>().unwrap_or(0) >> 22) / 1000 + 1_420_070_400
}
pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
pub fn secs_from_iso(t: &str) -> Option<u64> {
    let n = |a: usize, b: usize| t.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let y = y - i64::from(m <= 2);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + doy - 719_468;
    u64::try_from(days * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?).ok()
}
pub fn iso_from_secs(s: u64) -> String {
    let (days, t) = ((s / 86400) as i64, s % 86400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000000+00:00", yoe + era * 400 + i64::from(m <= 2), t / 3600, t / 60 % 60, t % 60)
}

#[derive(Default, Clone)]
pub struct Typer {
    pub id: String,
    pub until: u64,
    pub nick: Option<String>,
    pub avatar: Option<String>,
}
/// One old version of a message, and since when it said that.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Old {
    pub text: String,
    pub at: String,
}
/// Since when a message says what it does now.
pub fn written(m: &Value) -> &str {
    m.s("edited_timestamp").or(m.s("timestamp")).unwrap_or("")
}
#[derive(Clone, Default, Debug)]
pub struct User {
    pub bot: bool,
    pub font: u8,
    pub username: String,
    pub name: Option<String>,
    pub avatar: Option<String>,
    pub decoration: Option<String>,
    pub webhook: bool,
}

#[derive(Default)]
pub struct Guild {
    pub name: String,
    pub icon: Option<String>,
    pub banner: Option<String>,
    pub splash: Option<String>,
    pub owner_id: String,
    pub boosts: u64,
    pub features: Vec<String>,
    pub roles: HashMap<String, Value>,
    /// Channels exactly as Discord sent them.
    pub channels: HashMap<String, Value>,
    /// Don't send old channels back to a client with a newer copy.
    pub channels_current: bool,
    pub my_roles: Vec<String>,
    /// Whether Discord said which those are.
    pub knows_me: bool,
    pub members: u64,
    pub online: u64,
    /// Online members in the member list on screen.
    pub listed: Option<u64>,
    pub emojis: usize,
    pub stickers: usize,
    pub description: Option<String>,
    pub vanity: Option<String>,
    pub locale: Option<String>,
    pub verification: u64,
    pub tier: u64,
    pub joined: Option<String>,
    /// ViewRaw: what Discord said about it, without its lists.
    pub raw: Value,
}

impl Guild {
    /// How many are online, as far as Discord said.
    pub fn online(&self) -> Option<u64> {
        self.listed.or(Some(self.online).filter(|n| *n > 0))
    }
    /// Whether everything `permissions` goes by is there.
    pub fn known(&self, guild_id: &str, me: &str) -> bool {
        self.owner_id == me
            || self.roles.contains_key(guild_id) && (self.knows_me || !self.my_roles.is_empty()) && self.my_roles.iter().all(|r| self.roles.contains_key(r))
    }
    /// A role that's gone. Nobody has it any more.
    pub fn drop_role(&mut self, id: &str) {
        self.roles.remove(id);
        self.my_roles.retain(|r| r != id)
    }
    pub fn permissions(&self, guild_id: &str, me: &str, ch: &Value) -> u64 {
        if self.owner_id == me {
            return u64::MAX;
        }
        let role = |id: &str| bits(self.roles.get(id).and_then(|r| r.get("permissions")));
        let mut p = self.my_roles.iter().fold(role(guild_id), |a, r| a | role(r));
        if p & ADMINISTRATOR != 0 {
            return u64::MAX;
        }
        let ow = ch.list("permission_overwrites");
        let ad = |o: &Value| (bits(o.get("allow")), bits(o.get("deny")));
        if let Some(o) = ow.iter().find(|o| o.s("id") == Some(guild_id)) {
            let (a, d) = ad(o);
            p = p & !d | a;
        }
        let (a, d) = ow
            .iter()
            .filter(|o| o.s("id").is_some_and(|i| i != guild_id && self.my_roles.iter().any(|r| r == i)))
            .map(ad)
            .fold((0, 0), |x, y| (x.0 | y.0, x.1 | y.1));
        p = p & !d | a;
        if let Some(o) = ow.iter().find(|o| o.s("id") == Some(me)) {
            let (a, d) = ad(o);
            p = p & !d | a;
        }
        p
    }
}

/// A server's sticker. `guild` is empty for Discord's own, which are free to use.
#[derive(Clone, Default)]
pub struct Sticker {
    pub guild: String,
    pub name: String,
    pub format: u64,
    pub available: bool,
}

pub struct Cached {
    pub msg: Value,
    /// No menu actions after a deletion, even with logging off.
    pub removed: bool,
    /// Only from what Discord has on this PC, which may be as a plugin changed it.
    pub stored: bool,
}

#[derive(Default)]
pub struct State {
    pub me: String,
    /// The account's real Nitro level, before FakeNitro changes what the client sees.
    pub premium: u64,
    pub users: HashMap<String, User>,
    /// ViewRaw: what Discord said about them.
    pub raw_users: HashMap<String, Box<str>>,
    /// ViewIcons: the banners in the profiles that were opened.
    pub banners: HashMap<String, String>,
    /// ViewRaw: the profiles that were opened.
    pub profiles: HashMap<String, Box<str>>,
    /// Threads, as Discord sent them.
    pub threads: HashMap<String, Value>,
    /// Group chats, as Discord sent them.
    pub groups: HashMap<String, Value>,
    /// How many members of a thread are online, if its member list was opened.
    pub thread_online: HashMap<String, u64>,
    /// MemberCount: the servers whose online members were asked for.
    pub counted: HashSet<String>,
    /// Names as the client shows them, and whose they are.
    pub shown: HashMap<String, Vec<String>>,
    pub guilds: HashMap<String, Guild>,
    /// Relationship type, and whether the person is ignored.
    pub relations: HashMap<String, (u64, bool)>,
    pub channel_guild: HashMap<String, String>,
    pub channel_names: HashMap<String, String>,
    pub hidden: HashSet<String>,
    /// The hidden ones that are in the list anyway, what the settings were then, and whether somebody moved between voice channels since.
    pub listed: HashSet<String>,
    pub listed_by: (bool, String),
    /// The forum defaults the client last saw.
    pub forums_by: Option<(u64, u64)>,
    /// Voice channels that can't be joined.
    pub closed: HashSet<String>,
    pub moved: bool,
    pub voice: HashMap<String, String>,
    /// MemberCount: the servers with other numbers than before.
    pub recount: HashSet<String>,
    /// Channels this account couldn't see or join the last time, until the login says what's so now.
    pub early: HashSet<String>,
    /// The server Discord opened with. It comes before the login's answer, which doesn't mention it then. Also whether the client still
    /// has to hear about its hidden channels.
    pub first: Option<(Value, bool)>,
    /// All channels that have something in their row from the last time.
    pub marked: HashSet<String>,
    /// The voice channels where somebody came or went.
    pub rooms: HashSet<String>,
    /// Who in voice is deafened (true) or only muted (false).
    pub silent: HashMap<String, bool>,
    /// When this account joined the voice channel it's in, in seconds.
    pub joined: Option<u64>,
    /// The same for everyone, as far as that's known.
    pub since: HashMap<String, u64>,
    /// The channel on screen, as far as known.
    pub open: Option<String>,
    /// SilentMessageToggle only lasts for this session.
    pub silent_message: bool,
    /// The last messages that went out silent, by their nonce: Discord sends one again when that failed.
    pub silenced: Vec<String>,
    /// Whether it's open in the favorites.
    pub favorite: bool,
    /// The server whose member list the client asked for last.
    pub subscribed: Option<String>,
    /// ServerInfo: what somebody is doing, as it's said under their name.
    pub doing: HashMap<String, String>,
    /// On which devices somebody is, with the status of each.
    pub devices: HashMap<String, Value>,
    /// Friend requests that are new, with when they were sent, or not there anymore.
    pub requests: HashMap<String, Option<u64>>,
    /// Whose icons may have to change.
    pub changed: HashSet<String>,
    pub emojis: HashMap<String, String>,
    pub emoji_names: HashMap<String, String>,
    /// Whether only the changes of a server arrived, so that some of its emojis may not be known.
    pub partly: bool,
    /// The ones among them that can't be used right now, and those that come with one of these roles, like a Twitch subscription's.
    pub locked_emojis: HashSet<String>,
    pub role_emojis: HashMap<String, Vec<String>>,
    pub stickers: HashMap<String, Sticker>,
    /// (server, user) -> roles, as far as seen.
    pub member_roles: HashMap<(String, String), Vec<String>>,
    /// (server, user) -> their avatar in that server, as far as seen.
    pub member_avatars: HashMap<(String, String), String>,
    /// Names people have only in a server, by server and user.
    pub member_nicks: HashMap<(String, String), String>,
    /// Whose colour may have changed: (server, user), or a whole server without a user.
    pub recolor: HashSet<(String, String)>,
    /// The server on screen, as far as known. Empty: none.
    pub screen: String,
    /// ShowMeYourName: whether names are changed in Discord's data, since they can't be where Discord draws authors.
    pub names_everywhere: bool,
    /// NoReplyMention: whether Discord itself knows whom replies mention, so that nothing sent is changed.
    pub reply_default: bool,
    /// Whose names may have changed.
    pub renamed: HashSet<String>,
    /// What this account calls its friends.
    pub nicknames: HashMap<String, String>,
    /// The private channels, and whether one is on screen.
    pub dms: HashSet<String>,
    /// Who a direct message is with.
    pub with: HashMap<String, String>,
    pub dm: bool,
    /// EditMessages: message id -> what it says instead, only here
    pub faked: HashMap<String, String>,
    /// Whether Discord can draw deleted messages in red.
    pub red: bool,
    pub messages: HashMap<String, Cached>,
    pub order: VecDeque<String>,
    pub translations: HashMap<String, crate::translate::Entry>,
    pub translation_dirty: bool,
    /// message id -> when it was deleted
    pub deleted: HashMap<String, u64>,
    /// A quote of a cleared message shouldn't cache it again.
    pub cleared: HashSet<String>,
    /// The deleted messages that aren't highlighted anymore.
    pub plain: HashSet<String>,
    /// Whether attachments an edit took away can be grey.
    pub greyed: bool,
    /// Whether Discord can draw old versions like normal text, only fainter.
    pub dimmed: bool,
    /// What Discord draws instead of messages' own text.
    pub texts: crate::shown::Texts,
    pub deleted_by_channel: HashMap<String, Vec<String>>,
    /// What messages said before they were edited, the oldest first.
    pub edits: HashMap<String, Vec<Old>>,
    /// Files that an edit took from a message.
    pub lost: HashMap<String, Vec<Value>>,
    /// The ids of those the client hasn't been told about yet.
    pub newly_lost: Vec<String>,
    /// FakeNitro: the emojis and stickers in messages by their ids, and whether they were only ever links. Then those for which that's new.
    pub fakes: HashMap<String, bool>,
    pub new_fakes: Vec<String>,
    /// Who is typing where, in the order they started.
    pub typing: HashMap<String, Vec<Typer>>,
    /// The channels whose rows say now that somebody is typing, and what they show.
    pub dots: BTreeMap<String, Typing>,
    /// The muted channels of each server.
    pub muted: HashMap<String, HashSet<String>>,
    /// The people and messages that were asked for already.
    pub unknown_users: HashSet<String>,
    /// ValidReply: the messages that turned out to be gone.
    pub gone: HashSet<String>,
}

const MAX_MESSAGES: usize = 20_000;

impl State {
    /// Whether any of these is a channel this account can't see.
    pub fn unseen(&self, ids: &[&str]) -> bool {
        ids.iter().any(|i| self.hidden.contains(*i) || self.early.contains(*i))
    }
    /// Whether a request is about such a channel. A server and its first channel can have the same id, and so has its first role.
    pub fn unseen_in(&self, path: &[&str]) -> bool {
        path.iter().enumerate().any(|(i, p)| !(i > 0 && ["guilds", "roles", "permissions"].contains(&path[i - 1])) && self.unseen(&[p]))
    }
    /// Whether the account has a permission in a channel. Yes where that isn't known, like in DMs and threads.
    pub fn can(&self, ch: &str, bit: u64) -> bool {
        let known = || {
            let id = self.channel_guild.get(ch)?;
            let g = self.guilds.get(id).filter(|g| g.roles.contains_key(id))?;
            Some(g.permissions(id, &self.me, g.channels.get(ch)?))
        };
        known().is_none_or(|p| p & bit != 0)
    }
    /// Whether this account may delete others' messages somewhere. `None`: Discord didn't say enough about the server.
    pub fn manages(&self, ch: &str) -> Option<bool> {
        let Some(id) = self.channel_guild.get(ch) else { return self.dms.contains(ch).then_some(false) };
        let g = self.guilds.get(id)?;
        // A thread has what its channel has.
        let c = g.channels.get(ch).or_else(|| g.channels.get(self.threads.get(ch)?.s("parent_id")?));
        let p = g.permissions(id, &self.me, c.unwrap_or(&Value::Null));
        // The owner and administrators may everywhere.
        (p == u64::MAX || c.is_some() && g.known(id, &self.me)).then_some(p & MANAGE_MESSAGES != 0)
    }
    /// Remembers a sticker as Discord describes it.
    pub fn note_sticker(&mut self, x: &Value, guild: &str) {
        let Some(id) = x.s("id") else { return };
        self.stickers.insert(
            id.into(),
            Sticker {
                guild: guild.into(),
                name: x.s("name").unwrap_or("").into(),
                format: x["format_type"].as_u64().unwrap_or(1),
                available: x["available"] != false,
            },
        );
    }
    pub fn note_user(&mut self, u: &Value) {
        if let (Some(id), Some(name)) = (u.s("id"), u.s("username")) {
            let e = self.users.entry(id.into()).or_default();
            let font = u.get("display_name_styles").map(|s| s["font_id"].as_u64().unwrap_or(0) as u8);
            if e.username != name || u.get("global_name").is_some_and(|n| n.as_str() != e.name.as_deref()) || font.is_some_and(|f| f != e.font) {
                self.renamed.insert(id.into());
            }
            if let Some(f) = font {
                e.font = f
            }
            e.username = name.into();
            e.webhook = u["discriminator"] == "0000";
            // Partial users leave things out; that isn't the same as not having them.
            if let Some(b) = u.get("bot") {
                e.bot = *b == true
            }
            if let Some(v) = u.get("global_name") {
                e.name = v.as_str().map(Into::into)
            }
            if let Some(v) = u.get("avatar") {
                e.avatar = v.as_str().map(Into::into)
            }
            if let Some(v) = u.get("avatar_decoration_data") {
                e.decoration = v.s("asset").map(Into::into)
            }
            if e.webhook {
                return;
            }
            let new = u.to_string().into_boxed_str();
            match self.raw_users.get_mut(id) {
                None => {
                    self.raw_users.insert(id.into(), new);
                }
                Some(old) if *old == new => {}
                Some(old) => {
                    if let (Ok(Value::Object(mut o)), Some(n)) = (serde_json::from_str(old), u.as_object()) {
                        o.extend(n.clone());
                        *old = Value::Object(o).to_string().into();
                    }
                }
            }
        }
    }

    /// Remembers that somebody is shown under this name.
    pub fn note_shown(&mut self, name: &str, id: &str) {
        let e = self.shown.entry(name.trim().into()).or_default();
        if !e.iter().any(|x| x == id) {
            e.push(id.into())
        }
    }
    /// A direct message or a group.
    pub fn note_private(&mut self, c: &Value) {
        let Some(id) = c.s("id") else { return };
        match c["type"].as_u64() {
            Some(1) => {
                let who = c.list("recipient_ids").iter().find_map(Value::as_str).or(c.list("recipients").iter().find_map(|u| u.s("id")));
                self.with.extend(who.map(|w| (id.into(), w.into())))
            }
            Some(3) => {
                self.groups.insert(id.into(), c.clone());
            }
            _ => return,
        }
        self.dms.insert(id.into());
    }
    pub fn note_relation(&mut self, r: &Value) {
        let Some(id) = r.s("id").or(r.s("user_id")) else { return };
        let e = self.relations.entry(id.into()).or_default();
        if let Some(t) = r["type"].as_u64() {
            e.0 = t
        }
        if let Some(i) = r["user_ignored"].as_bool() {
            e.1 = i
        }
        if let Some(n) = r.get("nickname") {
            self.call(id, n.as_str())
        }
        if let Some(u) = r.get("user") {
            self.note_user(u)
        }
    }
    /// What this account calls a friend from now on.
    pub fn call(&mut self, id: &str, nick: Option<&str>) {
        let new = nick.filter(|n| !n.is_empty()).map(str::to_string);
        if self.nicknames.get(id) == new.as_ref() {
            return;
        }
        self.renamed.insert(id.into());
        match new {
            Some(n) => {
                self.nicknames.insert(id.into(), n);
            }
            None => {
                self.nicknames.remove(id);
            }
        }
    }
    /// Keeps a cached message's reactions current. `by` is 1 or -1; 0 removes the emoji, or all of them without one.
    pub fn react(&mut self, d: &Value, by: i64) {
        let Some(m) = d.s("message_id").and_then(|i| self.messages.get_mut(i)) else { return };
        if !m.msg["reactions"].is_array() {
            m.msg["reactions"] = json!([])
        }
        let l = m.msg["reactions"].as_array_mut().unwrap();
        let e = &d["emoji"];
        if by == 0 {
            if e.is_object() {
                l.retain(|r| !same_emoji(&r["emoji"], e))
            } else {
                l.clear()
            }
            return;
        }
        match l.iter_mut().find(|r| same_emoji(&r["emoji"], e)) {
            Some(r) => r["count"] = (r["count"].as_i64().unwrap_or(0) + by).into(),
            None if by > 0 => l.push(json!({ "emoji": e, "count": 1 })),
            None => {}
        }
        l.retain(|r| r["count"].as_i64().unwrap_or(0) > 0);
    }

    /// Whether MessageLogger has something to clear for a message.
    pub fn has_history(&self, id: &str) -> bool {
        self.deleted.contains_key(id) || self.edits.contains_key(id) || self.lost.contains_key(id)
    }
    /// The messages of a channel for which it does.
    pub fn log_of(&self, ch: &str) -> Vec<String> {
        let mut ids: Vec<_> = self
            .deleted
            .keys()
            .chain(self.edits.keys())
            .chain(self.lost.keys())
            .filter(|i| self.messages.get(*i).is_some_and(|m| m.msg.s("channel_id") == Some(ch)))
            .cloned()
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// An emoji or sticker in a message. Popouts only know which one it is, so one that was also seen as a real one isn't called fake.
    pub fn note_fake(&mut self, id: &str, fake: bool) {
        let before = self.fakes.get(id).copied();
        if before.is_some_and(|b| b == fake || !b) {
            return;
        }
        self.fakes.insert(id.into(), fake);
        if fake || before.is_some() {
            self.new_fakes.push(id.into())
        }
    }
    /// One that Discord has on this PC, if it isn't known.
    pub fn note_stored(&mut self, m: Value) {
        let Some(id) = m.s("id").map(str::to_string) else { return };
        if !self.messages.contains_key(&id) && !self.cleared.contains(&id) && !self.gone.contains(&id) {
            self.order.push_front(id.clone());
            self.messages.insert(id, Cached { msg: m, removed: false, stored: true });
            self.translation_dirty = true
        }
    }
    pub fn cache_message(&mut self, m: &Value) {
        let Some(id) = m.s("id") else { return };
        if self.deleted.contains_key(id) || self.cleared.contains(id) {
            return;
        }
        if let Some(c) = self.messages.get_mut(id) {
            if c.msg.get("content") != m.get("content")
                || c.msg.get("channel_id") != m.get("channel_id")
                || m.s("content").is_none_or(|s| s.trim().is_empty())
                    && ["embeds", "message_snapshots"].iter().any(|k| m.get(*k).is_some_and(|v| v != &c.msg[*k]))
            {
                self.translations.remove(id);
                self.translation_dirty = true;
            }
            c.stored = false;
            // An update with text and an author can still leave out the flags or previews.
            let mut old = std::mem::replace(&mut c.msg, m.clone());
            for k in ["flags", "embeds", "message_snapshots"] {
                if c.msg.get(k).is_none() {
                    if let Some(v) = old.get_mut(k) {
                        c.msg[k] = v.take()
                    }
                }
            }
        } else {
            self.messages.insert(id.into(), Cached { msg: m.clone(), removed: false, stored: false });
            self.order.push_back(id.into());
            self.translation_dirty = true;
            // What's logged stays for as long as Discord shows it, or there would be no way to clear it.
            for _ in 0..self.order.len() {
                if self.order.len() <= MAX_MESSAGES {
                    break;
                }
                let Some(old) = self.order.pop_front() else { break };
                // So does what can be seen, unless it's that much.
                let seen = self.open.is_some() && self.messages.get(&old).is_some_and(|m| m.msg.s("channel_id") == self.open.as_deref());
                if self.has_history(&old) || seen && self.order.len() < 2 * MAX_MESSAGES {
                    self.order.push_back(old);
                } else {
                    self.messages.remove(&old);
                    self.cleared.remove(&old);
                    self.translations.remove(&old);
                }
            }
        }
    }

    pub fn note_roles(&mut self, g: &str, who: &str, m: &Value) {
        if !m["roles"].is_array() {
            return;
        }
        let (k, r) = ((g.to_string(), who.to_string()), role_ids(m));
        if self.member_roles.get(&k) != Some(&r) {
            self.member_roles.insert(k.clone(), r);
            self.recolor.insert(k);
        }
    }
    /// How somebody looks in a server.
    pub fn note_member(&mut self, g: &str, who: &str, m: &Value) {
        if !m["roles"].is_array() {
            return;
        }
        for (key, all) in [("avatar", &mut self.member_avatars), ("nick", &mut self.member_nicks)] {
            let k = (g.to_string(), who.to_string());
            match m.get(key) {
                Some(Value::String(h)) if !h.is_empty() => {
                    all.insert(k, h.clone());
                }
                Some(_) => {
                    all.remove(&k);
                }
                None => {}
            }
        }
    }
    /// The avatar somebody has only in the server on screen, and the server.
    pub fn server_avatar(&self, who: &str) -> Option<(String, String)> {
        Some((self.screen.clone(), self.member_avatars.get(&(self.screen.clone(), who.to_string()))?.clone()))
    }
    /// All the emojis a server has now.
    pub fn note_emojis(&mut self, all: &[Value], guild: &str) {
        self.forget_emojis(guild);
        for e in all {
            let Some(i) = e.s("id") else { continue };
            self.emojis.insert(i.into(), guild.into());
            if let Some(n) = e.s("name") {
                self.emoji_names.insert(i.into(), n.into());
            }
            if e["available"] == false {
                self.locked_emojis.insert(i.into());
            } else {
                self.locked_emojis.remove(i);
            }
            if e["managed"] == true {
                self.role_emojis.insert(i.into(), role_ids(e));
            }
        }
    }
    pub fn forget_emojis(&mut self, guild: &str) {
        let gone: Vec<String> = self.emojis.iter().filter(|e| e.1 == guild).map(|e| e.0.clone()).collect();
        for i in gone {
            self.emojis.remove(&i);
            self.emoji_names.remove(&i);
            self.locked_emojis.remove(&i);
            self.role_emojis.remove(&i);
        }
    }
    /// Whether an emoji comes with a role this account has.
    pub fn has_role_emoji(&self, id: &str) -> bool {
        self.role_emojis.get(id).is_some_and(|r| self.emojis.get(id).and_then(|g| self.guilds.get(g)).is_some_and(|g| g.my_roles.iter().any(|m| r.contains(m))))
    }
    pub fn note_guild(&mut self, g: &Value) {
        let Some(id) = g.s("id") else { return };
        self.recount.insert(id.into());
        if g.get("roles").is_some() {
            self.recolor.insert((id.into(), String::new()));
        }
        if g["emojis"].is_array() {
            self.note_emojis(g.list("emojis"), id)
        }
        let props = g.get("properties").unwrap_or(g);
        let e = self.guilds.entry(id.into()).or_default();
        if !e.raw.is_object() {
            e.raw = json!({})
        }
        for (k, v) in [g, props].into_iter().filter_map(Value::as_object).flatten() {
            if k != "properties" && (k == "features" || !v.is_array()) {
                e.raw[k] = v.clone()
            }
        }
        let set = |t: &mut Option<String>, k: &str| {
            if let Some(v) = props.get(k) {
                *t = v.as_str().map(Into::into)
            }
        };
        if let Some(n) = props.s("name") {
            e.name = n.into()
        }
        if let Some(o) = props.s("owner_id") {
            e.owner_id = o.into()
        }
        set(&mut e.icon, "icon");
        set(&mut e.banner, "banner");
        set(&mut e.splash, "splash");
        set(&mut e.description, "description");
        set(&mut e.vanity, "vanity_url_code");
        set(&mut e.locale, "preferred_locale");
        let num = |k: &str| g.get(k).or(props.get(k)).and_then(Value::as_u64);
        if let Some(n) = num("premium_subscription_count") {
            e.boosts = n
        }
        if let Some(n) = num("member_count") {
            e.members = n
        }
        if let Some(n) = num("verification_level") {
            e.verification = n
        }
        if let Some(n) = num("premium_tier") {
            e.tier = n
        }
        if let Some(t) = g.s("joined_at") {
            e.joined = Some(t.into())
        }
        if props.get("features").is_some() {
            e.features = props.list("features").iter().filter_map(|f| f.as_str().map(Into::into)).collect()
        }
        if g["roles"].is_array() {
            e.roles = g.list("roles").iter().filter_map(|r| Some((r.s("id")?.to_string(), r.clone()))).collect()
        }
        if g.get("emojis").is_some() {
            e.emojis = g.list("emojis").len();
        }
        if g.get("stickers").is_some() {
            e.stickers = g.list("stickers").len();
        }
        for m in g.list("members") {
            if m.get("user").and_then(|u| u.s("id")).or(m.s("user_id")) == Some(&self.me) && m["roles"].is_array() {
                (e.my_roles, e.knows_me) = (role_ids(m), true)
            }
        }
        if g.get("channels").is_some() {
            e.channels_current = g["channels"].is_array() && g["data_mode"] != "partial" && g["unavailable"] != true;
            e.channels = g.list("channels").iter().filter_map(|c| Some((c.s("id")?.to_string(), c.clone()))).collect();
            for t in g.list("threads") {
                self.note_thread(t, id)
            }
            for c in g.list("channels").iter().chain(g.list("threads")) {
                if let Some(cid) = c.s("id") {
                    self.channel_guild.insert(cid.into(), id.into());
                    if let Some(n) = c.s("name") {
                        self.channel_names.insert(cid.into(), n.into());
                    }
                }
            }
        }
        for x in g.list("stickers") {
            self.note_sticker(x, id)
        }
        for v in g.list("voice_states") {
            self.voice(v, false)
        }
    }

    /// A thread that's new or changed.
    pub fn note_thread(&mut self, t: &Value, guild: &str) {
        let Some(id) = t.s("id") else { return };
        self.channel_guild.insert(id.into(), guild.into());
        let old = self.threads.entry(id.into()).or_insert_with(|| json!({ "guild_id": guild }));
        // Who's in it isn't part of a thread for Vencord.
        for (k, v) in t.as_object().into_iter().flatten() {
            if !matches!(k.as_str(), "member_ids_preview" | "newly_created") {
                old[k] = v.clone()
            }
        }
    }
    /// The answer to a request for somebody's profile: what of it Vencord calls that.
    pub fn note_profile(&mut self, id: &str, v: &Value) {
        let mut p = json!({ "user_id": id });
        let own = v["guild_member_profile"].as_object().filter(|p| p.contains_key("guild_id"));
        let main = || {
            v["user_profile"].as_object().into_iter().flatten().chain(v.as_object().into_iter().flatten().filter(|(k, _)| {
                matches!(
                    k.as_str(),
                    "connected_accounts"
                        | "application_role_connections"
                        | "premium_since"
                        | "premium_type"
                        | "premium_guild_since"
                        | "legacy_username"
                        | "badges"
                )
            }))
        };
        match own {
            Some(o) => {
                for (k, v) in o {
                    p[k] = v.clone()
                }
            }
            None => {
                for (k, v) in main() {
                    p[k] = v.clone()
                }
            }
        }
        // They're only for what's on screen.
        if self.profiles.len() > 200 {
            self.profiles.clear()
        }
        self.profiles.insert(id.into(), p.to_string().into());
    }

    pub fn note_voice(&mut self, v: &Value) {
        self.voice(v, true)
    }
    /// `now`: it just happened.
    pub fn voice(&mut self, v: &Value, now: bool) {
        let Some(u) = v.s("user_id") else { return };
        let at = v.get("connected_at").and_then(Value::as_u64).map(|t| if t > 100_000_000_000 { t / 1000 } else { t });
        let moved = v.s("channel_id") != self.voice.get(u).map(String::as_str);
        if v.s("channel_id").is_none() || moved {
            self.since.remove(u);
        }
        if let Some(t) = at.or((now && moved).then(now_secs)).filter(|_| v.s("channel_id").is_some()) {
            self.since.insert(u.into(), t);
        }
        if u == self.me && moved {
            // Which page a voice channel has depends on whether this account is in it.
            self.changed.extend(v.s("channel_id").map(Into::into).into_iter().chain(self.voice.get(u).cloned()));
            self.joined = v.s("channel_id").map(|_| at.unwrap_or_else(now_secs));
        }
        self.changed.insert(u.into());
        self.moved = true;
        let on = |k: &[&str]| k.iter().any(|k| v[*k] == true);
        if on(&["deaf", "self_deaf"]) {
            self.silent.insert(u.into(), true);
        } else if on(&["mute", "self_mute"]) {
            self.silent.insert(u.into(), false);
        } else {
            self.silent.remove(u);
        }
        let was = match v.s("channel_id") {
            Some(c) => self.voice.insert(u.into(), c.into()),
            None => self.voice.remove(u),
        };
        for c in was.iter().map(String::as_str).chain(v.s("channel_id")) {
            if let Some(g) = self.channel_guild.get(c) {
                self.recount.insert(g.clone());
            }
        }
        self.rooms.extend(was.into_iter().chain(v.s("channel_id").map(Into::into)));
    }
}

pub fn same_emoji(a: &Value, b: &Value) -> bool {
    a.s("id") == b.s("id") && (a.s("id").is_some() || a.s("name") == b.s("name"))
}

pub fn role_ids(m: &Value) -> Vec<String> {
    m.list("roles").iter().filter_map(|r| r.as_str().map(Into::into)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates() {
        assert_eq!(iso_from_secs(0), "1970-01-01T00:00:00.000000+00:00");
        assert_eq!(iso_from_secs(1_798_848_000), "2027-01-02T00:00:00.000000+00:00");
        assert_eq!(iso_from_secs(1_709_210_096), "2024-02-29T12:34:56.000000+00:00");
        assert_eq!(snowflake_secs("175928847299117063"), 1_462_015_105);
    }
    #[test]
    fn who_may_delete_others_messages() {
        let mut st = State { me: "5".into(), ..Default::default() };
        st.dms.insert("70".into());
        for (c, g) in [("10", "1"), ("11", "1"), ("12", "1"), ("20", "2")] {
            st.channel_guild.insert(c.into(), g.into());
        }
        st.threads.insert("11".into(), json!({ "parent_id": "10" }));
        let mut g = Guild { my_roles: vec!["3".into()], knows_me: true, ..Default::default() };
        g.channels.insert("10".into(), json!({ "id": "10", "permission_overwrites": [] }));
        g.roles.insert("1".into(), json!({ "permissions": "0" }));
        st.guilds.insert("1".into(), g);
        // Of the second server only the name is known, as when Discord has it in its cache and cutecord has no copy.
        st.guilds.insert("2".into(), Guild::default());
        let mut all = |mine: Option<&str>, owner: &str| {
            let g = st.guilds.get_mut("1").unwrap();
            g.owner_id = owner.into();
            g.roles.remove("3");
            if let Some(p) = mine {
                g.roles.insert("3".into(), json!({ "permissions": p }));
            }
            // A channel, its thread, a channel nothing is known about, another server, a DM, and what was never heard of.
            ["10", "11", "12", "20", "70", "99"].map(|c| st.manages(c))
        };
        let (yes, no) = (Some(true), Some(false));
        assert_eq!(all(Some("0"), "9"), [no, no, None, None, no, None]);
        assert_eq!(all(Some("8192"), "9"), [yes, yes, None, None, no, None]);
        assert_eq!(all(Some("8"), "9"), [yes, yes, yes, None, no, None]);
        assert_eq!(all(None, "9"), [None, None, None, None, no, None]);
        assert_eq!(all(None, "5"), [yes, yes, yes, None, no, None]);
    }
    #[test]
    fn permissions_follow_discords_order() {
        let mut g = Guild { owner_id: "9".into(), my_roles: vec!["2".into()], ..Default::default() };
        g.roles.insert("1".into(), json!({ "permissions": "1024" }));
        g.roles.insert("2".into(), json!({ "permissions": "0" }));
        let ch = |o: Value| json!({ "permission_overwrites": o });
        let sees = |g: &Guild, me: &str, c: Value| g.permissions("1", me, &c) & VIEW_CHANNEL != 0;
        assert!(sees(&g, "5", ch(json!([]))));
        assert!(!sees(&g, "5", ch(json!([{ "id": "1", "deny": "1024", "allow": "0" }]))));
        assert!(sees(&g, "5", ch(json!([{ "id": "1", "deny": "1024", "allow": "0" }, { "id": "2", "allow": "1024", "deny": "0" }]))));
        assert!(!sees(&g, "5", ch(json!([{ "id": "2", "allow": "1024", "deny": "0" }, { "id": "5", "allow": "0", "deny": "1024" }]))));
        assert!(sees(&g, "9", ch(json!([{ "id": "1", "deny": "1024", "allow": "0" }]))));
        g.roles.insert("2".into(), json!({ "permissions": "8" }));
        assert!(sees(&g, "5", ch(json!([{ "id": "1", "deny": "1024", "allow": "0" }]))));
    }
}
