//! What the plugins share, and what they do with what passes through Discord: its messages (`dispatch`), what the
//! client says (`client_frame`), and its requests (`request`, `api_response`). Discord's own code connects and asks;
//! `link.rs` only shows cutecord what's in it. If anything here can't handle something, it stays as it is.
use crate::{
    author,
    authors::Person,
    colors, copyfile, favorites, gif, gradient, launch,
    link::{self, Link, Reply},
    logged,
    pace::Pace,
    plugins::{access, badges, channels, messages, outgoing, people, rewrite, small},
    pop::{self, Answer, Show},
    rawbar, reacted, reply,
    settings::Settings,
    since,
    state::*,
    tools::On,
    volume,
};
use anyhow::Result;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicU32, AtomicUsize, Ordering},
        Arc, Mutex, MutexGuard, RwLock,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

pub struct App {
    pub settings: RwLock<Settings>,
    st: Mutex<State>,
    pub http: reqwest::Client,
    pace: Pace,
    /// MessageClickActions: like Vencord's, what it deletes doesn't wait for what other plugins ask. And what's being deleted.
    deletes: Pace,
    deleting: Mutex<HashSet<String>>,
    /// Channels where Discord didn't let this account delete something.
    refused: Mutex<HashSet<String>>,
    /// The connection to the running Discord.
    link: RwLock<Option<Arc<Link>>>,
    /// The running Discord process, 0 when there is none.
    pub pid: AtomicU32,
    /// Set when the user asks for a restart on the settings page.
    pub restart: crate::win::Signal,
    pub updater: crate::update::Updater,
    /// The Discord folder.
    pub root: RwLock<std::path::PathBuf>,
    /// The thread that owns cutecord's windows.
    pub ui: AtomicU32,
    pub rt: tokio::runtime::Handle,
    /// Names of the rollout experiments in the installed client.
    pub rollout: RwLock<Vec<String>>,
    /// The experiment for Discord's voice message recorder.
    pub recorder: RwLock<Option<String>>,
    /// Discord's version, and what was found in it.
    pub report: RwLock<(String, crate::Report)>,
    /// The settings Discord was started with.
    pub started: RwLock<Option<Settings>>,
    /// FavoriteEmojiFirst: the memory shared with Discord, and how often it was written to.
    pub favorites: Mutex<Option<(usize, usize)>>,
    /// VoiceDownload: the memory shared with Discord. 0: there's no button in the player.
    pub voice: AtomicUsize,
    /// WhoReacted: what's in the memory shared with Discord.
    pub reacted: Mutex<reacted::Shown>,
    pub copied: Mutex<copyfile::Copied>,
    /// Small pictures of people on the page of a hidden voice channel, by address. None: on its way, or there's none.
    pub faces: Mutex<HashMap<String, Option<crate::draw::Picture>>>,
    /// Authors of plugins whose window was open: what Discord says about them, `None` while it's asked.
    pub authors: Mutex<HashMap<&'static str, Option<crate::authors::Person>>>,
    /// Where the memory shared with clicks.rs' and rawbar.rs' code is (0: not there).
    pub clicks: AtomicUsize,
    /// Where it is for input.rs. 0: Discord's loop doesn't tell clicks.
    pub input: AtomicUsize,
    /// The same for wholefile.rs.
    pub whole: AtomicUsize,
    pub raw_button: AtomicUsize,
    /// The messages Discord knows to have a history, for the button that clears it.
    history: Mutex<Vec<u64>>,
    /// UserVoiceShow: whose icon was clicked last, and when, and the channel to join once it's open, with its name.
    clicked: Mutex<Option<(u64, Instant)>>,
    pub joining: Mutex<Option<(String, Instant)>>,
    /// MessageLogger: the deleted messages Discord draws in red.
    pub logged: Mutex<logged::Marks>,
    /// The messages only the logger still shows, for the code that offers less for them.
    pub kept: Mutex<logged::Marks>,
    /// Collapse Deleted: the same, for those that are folded up.
    pub folded: Mutex<logged::Marks>,
    /// The same, for those whose pictures are grey.
    pub grey: Mutex<logged::Marks>,
    /// The same, for those whose embeds are red.
    pub embeds: Mutex<logged::Marks>,
    /// FakeNitro: the emojis and stickers whose popouts say that they're fake.
    pub fakes: Mutex<logged::Marks>,
    pub colors: Mutex<colors::Colors>,
    /// ShowMeYourName: the names Discord knows.
    pub author: Mutex<author::Names>,
    /// NoReplyMention: whom Discord mentions in new replies.
    pub reply: Mutex<reply::Replies>,
    /// SortFriendRequests: the dates of friend requests.
    pub since: Mutex<since::Dates>,
    /// FakeNitro without better streams: what to change in Discord while Nitro is only pretended, and whether it is.
    pub stream: Mutex<launch::Live>,
    /// PlatformIndicators' phones on avatars, and CallTimer's cards for people with nothing else on them.
    pub phones: Mutex<launch::Live>,
    /// The servers as Discord sent them.
    pub servers: Mutex<crate::servers::Servers>,
    pub relations: Mutex<crate::relations::Relations>,
    /// What to show as soon as Discord has a window.
    pub unseen: Mutex<Vec<Show>>,
    pub cards: Mutex<launch::Live>,
    /// Discord's own font files, from the installed client.
    pub fonts: RwLock<Vec<Vec<u8>>>,
    /// The icons next to names, in Discord's memory.
    pub icons: Mutex<Option<crate::cave::Table>>,
    /// What the file with hidden channels says.
    pub hidden: Mutex<String>,
    /// Where Discord's pictures are.
    pub cdn: String,
    /// Where FakeNitro's animated stickers come from, as in Vencord.
    media: String,
    /// FakeNitro: the message whose sticker was uploaded last, and what Discord calls the file, for when it's sent again.
    uploaded: tokio::sync::Mutex<Option<(String, String)>>,
    /// MemberCount: one server after the other.
    counting: tokio::sync::Mutex<()>,
    /// ServerInfo: who waits to hear which people are members of a server.
    asked: Mutex<Vec<(String, HashSet<String>, UnboundedSender<Value>)>>,
    /// Translate: when one's own message was last translated, for the tooltip that says so, and the memory shared with the button next to the text field.
    pub auto_translated: Mutex<Option<Instant>>,
    pub chat_bar: AtomicUsize,
    /// Where Discord reads how much to keep free under a menu, and for how many entries that is now.
    pub menu_room: Mutex<(usize, usize)>,
    /// ValidUser: who to look up next, with the channel and message, and whether that's going on.
    hovered: Mutex<(Vec<(String, String, String)>, bool)>,
    /// In tests: what the client would have got, and what Discord says to requests.
    #[cfg(test)]
    pub told: Mutex<Vec<Value>>,
    #[cfg(test)]
    pub discord: Mutex<Option<Box<dyn Fn(&str, &str) -> (u16, Value) + Send>>>,
}

type Shared = Arc<App>;

/// What Discord is started with to open a channel.
pub fn channel_link(g: &str, ch: &str) -> [std::ffi::OsString; 3] {
    ["--url", "--", format!("discord://-/channels/{g}/{ch}").trim_end_matches('/')].map(Into::into)
}

/// The favorites, where links have a server.
const FAVORITES: &str = "@favorites";
/// The channel to go back to after another account logged in: the one that was open, if this account has it too. If it doesn't,
/// the favorites can still be opened without one.
fn kept(was: &str, d: &Value, st: &State) -> Option<(String, String)> {
    let ch = st.open.as_deref().filter(|_| !was.is_empty() && was != st.me)?;
    let g = if d.list("private_channels").iter().any(|c| c.s("id") == Some(ch)) {
        Some("@me")
    } else {
        st.channel_guild.get(ch).filter(|_| !st.hidden.contains(ch)).map(|g| &**g)
    };
    if st.favorite {
        return Some((FAVORITES.into(), g.map_or("", |_| ch).into()));
    }
    Some((g?.into(), ch.into()))
}

impl App {
    /// Notes when a friend request was sent, or that somebody is something else now.
    fn request(r: &Value, st: &mut State) {
        let (Some(id), Some(t)) = (r.s("id").or(r.s("user_id")), r["type"].as_u64()) else { return };
        let asked = matches!(t, 3 | 4);
        // An update may only say something else about it.
        if asked && r.s("since").is_none() {
            return;
        }
        st.requests.insert(id.into(), r.s("since").filter(|_| asked).and_then(secs_from_iso));
    }
    pub fn new(settings: Settings) -> Result<Shared> {
        Ok(Arc::new(Self {
            pace: Default::default(),
            deletes: Default::default(),
            deleting: Default::default(),
            refused: Default::default(),
            link: Default::default(),
            counting: Default::default(),
            asked: Default::default(),
            hovered: Default::default(),
            auto_translated: Default::default(),
            chat_bar: Default::default(),
            menu_room: Default::default(),
            settings: RwLock::new(settings),
            st: Default::default(),
            pid: Default::default(),
            restart: Default::default(),
            updater: Default::default(),
            root: Default::default(),
            ui: Default::default(),
            rt: tokio::runtime::Handle::current(),
            rollout: RwLock::new(access::KNOWN.iter().map(|n| n.to_string()).collect()),
            history: Default::default(),
            authors: Default::default(),
            servers: Default::default(),
            relations: Default::default(),
            unseen: Default::default(),
            report: Default::default(),
            recorder: Default::default(),
            started: Default::default(),
            favorites: Default::default(),
            voice: Default::default(),
            reacted: Default::default(),
            logged: Default::default(),
            kept: Default::default(),
            folded: Default::default(),
            grey: Default::default(),
            embeds: Default::default(),
            fakes: Default::default(),
            colors: Default::default(),
            author: Default::default(),
            reply: Default::default(),
            since: Default::default(),
            stream: Default::default(),
            phones: Default::default(),
            cards: Default::default(),
            copied: Default::default(),
            faces: Default::default(),
            clicks: Default::default(),
            input: Default::default(),
            whole: Default::default(),
            raw_button: Default::default(),
            clicked: Default::default(),
            joining: Default::default(),
            fonts: Default::default(),
            icons: Default::default(),
            hidden: Default::default(),
            http: reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build()?,
            // Another one only for tests.
            cdn: std::env::var("CUTECORD_UPSTREAM_CDN").unwrap_or_else(|_| "https://cdn.discordapp.com".into()),
            media: "https://media.discordapp.net".into(),
            uploaded: Default::default(),
            #[cfg(test)]
            told: Default::default(),
            #[cfg(test)]
            discord: Default::default(),
        }))
    }
    /// The running Discord, or none.
    pub fn connect(&self, l: Option<Arc<Link>>) {
        *self.link.write().unwrap() = l
    }
    pub fn link(&self) -> Option<Arc<Link>> {
        self.link.read().unwrap().clone()
    }
    pub fn s(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn st(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Has the client read this as if Discord had sent it. `s` is Discord's numbering, and only in its own messages.
    fn emit(&self, v: Value) {
        self.emit_all([v])
    }
    fn emit_all(&self, v: impl IntoIterator<Item = Value>) {
        let v: Vec<Value> = v
            .into_iter()
            .map(|mut e| {
                e["s"] = Value::Null;
                e
            })
            .collect();
        if v.is_empty() {
            return;
        }
        if let Some(l) = self.link() {
            l.send(v.iter().map(Value::to_string))
        }
        #[cfg(test)]
        self.told.lock().unwrap().extend(v);
    }

    /// Tells Discord about icons that changed, before it hears why and draws the row again.
    pub fn show_icons(&self, s: &Settings) {
        let pid = self.pid.load(Ordering::Relaxed);
        self.phones.lock().unwrap().set(pid, s.colored_phones());
        // Without cutecord's part of the card there would be nothing on it.
        self.cards.lock().unwrap().set(pid, s.times_on_cards());
        let mut events = channels::recheck_hidden(s, &mut self.st());
        let mut forums = channels::recheck_forums(s, &mut self.st());
        if !forums.is_empty() {
            // Activity can be newer than the last channel update.
            let servers = crate::servers::lock(&self.servers);
            for e in &mut forums {
                servers.stamp_channel(&mut e["d"])
            }
            events.extend(forums);
        }
        self.fill_icons(s, &mut events);
        // Only now, when what the client draws again is up to date.
        self.emit_all(events);
    }
    /// Hidden channels' icons from the last time, before Discord draws anything.
    pub fn first_icons(&self, s: &Settings) {
        let known = std::fs::read_to_string(crate::settings::dir().join("hidden.txt")).unwrap_or_default();
        if let Some(t) = self.icons.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            for (id, icons) in channels::first(&known, s) {
                t.set(id.parse().unwrap_or(0), &icons, None, 0)
            }
        }
        {
            let mut st = self.st();
            st.early.extend(channels::unseen(&known));
            st.marked.extend(channels::first(&known, s).into_iter().map(|x| x.0));
        }
        *self.hidden.lock().unwrap() = known;
    }
    /// Writes those down for the next start, if they're others now.
    pub fn keep_icons(&self) {
        let (s, st) = (self.s(), self.st());
        // Not before the login.
        if st.me.is_empty() || !s.plugins.show_hidden_channels {
            return;
        }
        let rows = channels::rows(&s, &st);
        drop(st);
        let mut was = self.hidden.lock().unwrap();
        if *was != rows && std::fs::write(crate::settings::dir().join("hidden.txt"), &rows).is_ok() {
            *was = rows
        }
    }
    fn fill_icons(&self, s: &Settings, events: &mut Vec<Value>) {
        let mut t = self.icons.lock().unwrap_or_else(|e| e.into_inner());
        let requests = std::mem::take(&mut self.st().requests);
        if !requests.is_empty() {
            // The option counts from when Discord starts, and without a place before the buttons dates are behind the names.
            let on = self.started.read().unwrap().as_ref().is_some_and(|s| s.plugins.sort_friend_requests && s.request_dates);
            let mut names = self.since.lock().unwrap();
            for (id, since) in requests {
                let shown = on && id.parse().is_ok_and(|n| t.as_mut().is_some_and(|t| t.date(n, since)));
                names.set(&id, since.filter(|_| !shown));
            }
        }
        let Some(t) = t.as_mut() else { return };
        reacted::clickable(self, t.reactors());
        let mut st = self.st();
        let times = s.times_on_cards();
        t.clickable(s.plugins.view_icons);
        t.joined(st.joined.filter(|_| s.plugins.call_timer));
        // Switching a plugin changes everyone's.
        if t.show(&[
            s.plugins.platform_indicators,
            s.platform_in_list,
            s.platform_in_messages,
            s.platform_as_badges,
            s.plugins.user_voice_show,
            s.voice_in_profile,
            s.voice_in_member_list,
            s.voice_in_messages,
            s.plugins.show_hidden_channels,
            s.show_mode == "eye",
            s.colored_phones(),
            times,
            s.timer_format == "human",
        ]) {
            t.letters(s.timer_format == "human");
            let all: Vec<String> = st.devices.keys().chain(st.voice.keys()).chain(&st.listed).chain(&st.closed).cloned().collect();
            st.changed.extend(all);
            let all: Vec<String> = st.voice.values().cloned().collect();
            st.rooms.extend(all);
        }
        if s.plugins.user_voice_show {
            for c in std::mem::take(&mut st.rooms) {
                if let Ok(n) = c.parse() {
                    t.room(n, &people::about_voice(&c, &st, &self.cdn))
                }
            }
        }
        for id in std::mem::take(&mut st.changed) {
            if let Ok(n) = id.parse() {
                if id == st.me {
                    t.set(crate::cave::OWN, &people::icons(&id, s, &st), None, 0)
                }
                t.set(
                    n,
                    &if st.channel_guild.contains_key(&id) { channels::icons(&id, s, &st) } else { people::icons(&id, s, &st) },
                    st.voice.get(&id).and_then(|c| c.parse().ok()),
                    st.since.get(&id).filter(|_| times).map_or(0, |t| *t as u32),
                )
            }
        }
        let on = s.plugins.member_count && s.count_in_tooltip;
        for (id, g) in &st.guilds {
            if let Ok(n) = id.parse() {
                t.count(n, (on && g.members > 0).then(|| (g.online(), g.members)))
            }
        }
        // Above the list of members. Another setting changes everyone's.
        let how = (s.plugins.member_count && s.count_in_list, s.voice_activity);
        if t.listing(how) {
            let all: Vec<String> = st.guilds.keys().cloned().collect();
            st.recount.extend(all)
        }
        for id in std::mem::take(&mut st.recount) {
            if let Ok(n) = id.parse() {
                t.listed(
                    n,
                    channels::counts(&id, &st).filter(|_| how.0).map(|mut c| {
                        if !how.1 {
                            c[2].clear()
                        }
                        c
                    }),
                )
            }
        }
        if let Some((who, e)) = channels::typing(s, &mut st, &self.cdn) {
            t.typing(&who);
            events.extend(e)
        }
    }

    pub fn is_mine(&self, id: &str) -> bool {
        let st = self.st();
        st.messages.get(id).and_then(|m| m.msg["author"].s("id")) == Some(&st.me)
    }
    /// Whether it's a message that Discord was told since it's open.
    pub fn knows(&self, id: &str) -> bool {
        self.st().messages.contains_key(id)
    }
    pub fn was_edited(&self, id: &str) -> bool {
        let st = self.st();
        st.edits.contains_key(id) || st.messages.get(id).is_some_and(|m| m.msg.s("edited_timestamp").is_some())
    }
    /// Whether Discord has a Reply button for a message, or an Edit button for one of yours: its own rules, read out of the client.
    pub fn can_answer(&self, ch: &str, id: &str) -> bool {
        let st = self.st();
        let plain = st.messages.get(id).is_none_or(|m| {
            let (kind, flags) = (m.msg["type"].as_u64().unwrap_or(0), bits(m.msg.get("flags")));
            // Voice messages can't be edited.
            if m.msg["author"].s("id") == Some(&st.me) {
                editable(kind) && flags & (64 | 1 << 13) == 0
            } else {
                replyable(kind) && flags & 64 == 0
            }
        });
        plain && st.can(ch, SEND_MESSAGES) && st.can(ch, READ_MESSAGE_HISTORY) && !st.deleted.contains_key(id)
    }

    /// UnsuppressEmbeds: check again when the click reaches the front of the queue.
    pub async fn set_embeds(&self, ch: &str, id: &str, account: u64, suppress: bool) -> bool {
        let who = account.to_string();
        self.pace
            .once(&who, || async {
                if !self.s().plugins.unsuppress_embeds {
                    return None;
                }
                let flags = {
                    let st = self.st();
                    if st.me != who {
                        return None;
                    }
                    let (next, flags) = messages::embed_change(&st, ch, id)?;
                    if next != suppress {
                        return None;
                    }
                    flags
                };
                let (code, reply) =
                    self.fetch("PATCH", &format!("/channels/{ch}/messages/{id}"), &json!({ "flags": flags }).to_string(), Some(account)).await?;
                // The reply can come before or after the gateway update.
                if ok(code) && reply.s("id") == Some(id) && reply.s("channel_id") == Some(ch) && reply["flags"] == flags {
                    let mut st = self.st();
                    if st.me == who && messages::embed_change(&st, ch, id) == Some((suppress, flags)) {
                        messages::embed_update(&mut st, &reply)
                    }
                }
                Some((code, reply))
            })
            .await
            .is_some_and(|r| ok(r.0))
    }

    /// MessageClickActions: only messages you may delete, exactly like Discord's own button. `edit`: Discord has an Edit button
    /// for it, so it's yours. Whether it may be deleted.
    pub fn delete_message(self: &Arc<Self>, ch: &str, id: &str, edit: bool) -> bool {
        {
            let mut st = self.st();
            if let Some(e) = self.dismiss(ch, id, &mut st) {
                drop(st);
                self.emit_all(e);
                return true;
            }
            // Also what an app of yours said when you used it.
            let mine = st.messages.get(id).is_some_and(|m| {
                [&m.msg["author"]["id"], &m.msg["interaction_metadata"]["authorizing_integration_owners"]["1"]].iter().any(|i| i.as_str() == Some(&st.me))
            });
            // Where that isn't known Discord decides, but it's not asked again and again.
            let manage = st.manages(ch).unwrap_or_else(|| !self.refused.lock().unwrap().contains(ch));
            if !mine && !manage && !edit {
                return false;
            }
        }
        // Clicked again before it was gone.
        if !self.deleting.lock().unwrap().insert(id.into()) {
            return true;
        }
        let (app, path, ch, id) = (self.clone(), format!("/channels/{ch}/messages/{id}"), ch.to_string(), id.to_string());
        self.rt.spawn(async move {
            match app.ask_in(&app.deletes, 5, "DELETE", &path, "").await {
                // 404: it's gone already.
                Some((c, _)) if ok(c) || c == 404 => {}
                r => {
                    let code = r.map(|r| r.0);
                    if code == Some(403) {
                        app.refused.lock().unwrap().insert(ch);
                    }
                    eprintln!("deleting a message failed: {}", code.map_or("no answer".into(), |c| c.to_string()))
                }
            }
            app.deleting.lock().unwrap().remove(&id);
        });
        true
    }

    /// RoleColorEverywhere: mentions have the colours of this server.
    fn on_screen(&self, g: Option<String>, st: &mut State) {
        st.screen = g.unwrap_or_default();
        self.recolor(st)
    }
    fn recolor(&self, st: &mut State) {
        self.tell_history(st, self.pid.load(Ordering::Relaxed));
        if !st.newly_lost.is_empty() {
            self.grey.lock().unwrap_or_else(|e| e.into_inner()).add(&std::mem::take(&mut st.newly_lost))
        }
        if !st.new_fakes.is_empty() {
            let mut f = self.fakes.lock().unwrap_or_else(|e| e.into_inner());
            for id in std::mem::take(&mut st.new_fakes) {
                f.highlight(&id, st.fakes[&id])
            }
        }
        self.reply.lock().unwrap_or_else(|e| e.into_inner()).update(st, &self.s());
        self.colors.lock().unwrap_or_else(|e| e.into_inner()).update(st);
        self.author.lock().unwrap_or_else(|e| e.into_inner()).update(st, &self.s());
    }

    pub fn tell_translatable(&self, st: &mut State) {
        self.tell_history(st, self.pid.load(Ordering::Relaxed))
    }
    fn tell_history(&self, st: &mut State, pid: u32) {
        let at = self.raw_button.load(Ordering::Relaxed);
        if at == 0 {
            return;
        }
        if pid != 0 && std::mem::take(&mut st.translation_dirty) {
            let s = self.settings.read().unwrap_or_else(|e| e.into_inner());
            if s.plugins.translate && s.translate_button {
                rawbar::tell_eligible(pid, at, &crate::translate::eligible(st));
            }
        }
        let (now, mut was) = (rawbar::history(st), self.history.lock().unwrap_or_else(|e| e.into_inner()));
        if *was != now && pid != 0 {
            rawbar::tell_history(pid, at, &now);
            *was = now
        }
    }

    /// The channel, thread or conversation in Discord's header, 1 for the list of friends, or none if that isn't known.
    pub fn header(&self) -> Option<u64> {
        self.icons.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|t| t.open())
    }
    /// Notes what's open as Discord says it. Threads next to a channel have a header too, so those don't count.
    pub fn check_open(&self) {
        let Some(id) = self.header() else { return };
        if id == 1 {
            return self.note_home();
        }
        let id = id.to_string();
        let known = Self::is_channel(&self.st(), &id);
        if known {
            self.note_open(&id)
        }
    }
    /// Whether it's a channel or conversation, and no thread.
    fn is_channel(st: &State, id: &str) -> bool {
        st.dms.contains(id) || st.channel_guild.get(id).and_then(|g| st.guilds.get(g)).is_some_and(|g| g.channels.contains_key(id))
    }
    /// KeepCurrentChannel: there's no channel to go back to from the list of friends.
    fn note_home(&self) {
        let mut st = self.st();
        if st.open.take().is_none() {
            return;
        }
        (st.dm, st.favorite) = (false, false);
        self.left_chat(&mut st);
        self.on_screen(None, &mut st);
        drop(st);
        if self.s().plugins.keep_current_channel {
            let _ = std::fs::write(crate::settings::dir().join("last-channel"), "@me");
        }
    }
    /// KeepCurrentChannel: remembers which channel is open.
    pub fn note_open(&self, ch: &str) {
        let favorite = self.icons.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|t| t.favorites());
        self.note_open_in(ch, favorite)
    }
    fn note_open_in(&self, ch: &str, favorite: bool) {
        let mut st = self.st();
        if st.open.as_deref() == Some(ch) && st.favorite == favorite {
            return;
        }
        if st.open.as_deref().is_some_and(|old| old != ch) {
            self.left_chat(&mut st);
        }
        (st.open, st.favorite) = (Some(ch.into()), favorite);
        st.dm = st.dms.contains(ch);
        let g = st.channel_guild.get(ch).cloned();
        // A thread has its own list.
        if let Some(g) = &g {
            st.recount.insert(g.clone());
        }
        self.on_screen(g.clone(), &mut st);
        drop(st);
        let g = if favorite { FAVORITES } else { g.as_deref().unwrap_or("@me") };
        if self.s().plugins.keep_current_channel {
            let _ = std::fs::write(crate::settings::dir().join("last-channel"), format!("{g} {ch}"));
        }
    }

    /// Opens a channel, like a link to it does.
    pub fn go_to(&self, g: &str, ch: &str, after: Duration) {
        let (root, link) = (self.root.read().unwrap().clone(), channel_link(g, ch));
        self.rt.spawn(async move {
            tokio::time::sleep(after).await;
            if let Err(e) = crate::install::launcher(&root).and_then(|l| launch::plain(&root, &l, &link)) {
                eprintln!("opening a channel: {e:#}")
            }
        });
    }
    /// Somebody's profile, as Discord opens it itself: its window is told to go where it is already, and opens that instead.
    pub fn open_profile(self: &Arc<Self>, user: u64) {
        self.open_profile_by(user, None)
    }
    /// The same, or the small one to the right of something, given where that is in Discord's window (x, y, width, height).
    pub fn open_profile_by(self: &Arc<Self>, user: u64, by: Option<[f32; 4]>) {
        // The whole one if there's no small one.
        self.instead(user, |t, g| by.is_some_and(|b| t.popout(user, g, b)) || t.profile(user));
    }
    /// The messages with somebody, like "Message" in Discord's menu for them: Discord makes the conversation if there's none.
    pub fn open_messages(self: &Arc<Self>, user: u64) {
        if self.instead(user, |t, _| t.message(user)) {
            return;
        }
        let there = crate::tools::dm(&self.st(), &user.to_string());
        if let Some(c) = there {
            self.go_to("@me", &c, Duration::ZERO)
        }
    }
    /// Whether conversations can be opened that aren't there yet.
    pub fn can_message(&self) -> bool {
        self.icons.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|t| t.messages())
    }
    /// Has Discord open something about somebody, given the open server, when it's told to go where it is already. Whether it can.
    fn instead(self: &Arc<Self>, user: u64, what: impl FnOnce(&crate::cave::Table, u64) -> bool) -> bool {
        let (g, c) = {
            let st = self.st();
            let c = st.open.clone();
            (c.as_ref().and_then(|c| st.channel_guild.get(c)).cloned().unwrap_or("@me".into()), c.unwrap_or_default())
        };
        if user == 0 || !self.icons.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|t| what(t, g.parse().unwrap_or(0))) {
            return false;
        }
        self.go_to(&g, &c, Duration::ZERO);
        let app = self.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            if let Some(t) = &*app.icons.lock().unwrap_or_else(|e| e.into_inner()) {
                t.stay(user)
            }
        });
        true
    }
    /// UserVoiceShow: a click on somebody's icon goes to the channel they're in, unless another one follows, which joins it.
    /// `double` is how far apart they can be. Returns what to say about it.
    pub fn clicked_voice(self: &Arc<Self>, user: u64, double: Duration) -> Option<&'static str> {
        let (g, c, name, locked, there) = {
            let st = self.st();
            let c = st.voice.get(&user.to_string())?;
            let g = st.channel_guild.get(c);
            let name = g.and_then(|g| st.guilds.get(g)?.channels.get(c)?.s("name")).or(st.channel_names.get(c).map(String::as_str)).unwrap_or_default();
            (g.cloned().unwrap_or("@me".into()), c.clone(), name.to_string(), people::locked(c, &st), st.voice.get(&st.me) == Some(c))
        };
        *self.joining.lock().unwrap() = None;
        let now = Instant::now();
        let mut last = self.clicked.lock().unwrap();
        if last.take().is_some_and(|(who, at)| who == user && now - at <= double) {
            if locked {
                return Some("You cannot join the user's Voice Channel");
            }
            if there {
                return None;
            }
            // Discord joins it itself, without going there. If how wasn't found, it's opened first.
            let id = c.parse().unwrap_or(0);
            if id != 0 && self.icons.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|t| t.join(id, g == "@me")) {
                let app = self.clone();
                self.rt.spawn(async move {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    if let Some(t) = &*app.icons.lock().unwrap_or_else(|e| e.into_inner()) {
                        t.stay(id)
                    }
                });
            } else {
                *self.joining.lock().unwrap() = Some((name, now))
            }
            self.go_to(&g, &c, Duration::ZERO);
            return None;
        }
        *last = Some((user, now));
        let app = self.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if *app.clicked.lock().unwrap() == Some((user, now)) {
                app.go_to(&g, &c, Duration::ZERO)
            }
        });
        None
    }

    /// Drops a deleted message that was still shown, if it's one: what to tell Discord then. Replies go on quoting it.
    fn dismiss(&self, ch: &str, id: &str, st: &mut State) -> Option<Vec<Value>> {
        if !st.deleted.contains_key(id) {
            return None;
        }
        let g = st.channel_guild.get(ch).cloned();
        let quotes = messages::quoting(&[id.into()], st);
        messages::dismiss(id, st);
        let gone = json!({ "op": 0, "t": "MESSAGE_DELETE", "d": { "id": id, "channel_id": ch, "guild_id": g } });
        let quotes = quotes.into_iter().map(|mut m| {
            rewrite(&mut m, &self.s(), st, g.as_deref());
            json!({ "op": 0, "t": "MESSAGE_UPDATE", "d": m })
        });
        Some(std::iter::once(gone).chain(quotes).collect())
    }
    /// Shows a message as Discord has it: without its edits, or not at all if it's deleted.
    pub fn forget_message(&self, ch: &str, id: &str) {
        let mut st = self.st();
        if let Some(e) = self.dismiss(ch, id, &mut st) {
            self.tell_history(&mut st, self.pid.load(Ordering::Relaxed));
            drop(st);
            return self.emit_all(e);
        }
        st.edits.remove(id);
        st.lost.remove(id);
        self.tell_history(&mut st, self.pid.load(Ordering::Relaxed));
        drop(st);
        self.show_message(ch, id);
    }
    /// The same for everything in a channel.
    pub fn forget_channel(&self, ch: &str) {
        let ids = self.st().log_of(ch);
        for id in ids {
            self.forget_message(ch, &id)
        }
    }
    /// Has Discord show a message as it should look now.
    pub(crate) fn show_message(&self, ch: &str, id: &str) {
        let mut st = self.st();
        let g = st.channel_guild.get(ch).cloned();
        let Some(mut m) = st.messages.get(id).map(|c| c.msg.clone()) else { return };
        rewrite(&mut m, &self.s(), &mut st, g.as_deref());
        self.tell_history(&mut st, self.pid.load(Ordering::Relaxed));
        drop(st);
        self.emit(json!({ "op": 0, "t": "MESSAGE_UPDATE", "d": m }));
    }
    /// MessageLogger: shows what it logged again, the newest first, after its look changed.
    pub fn show_logged(&self) {
        let st = self.st();
        let mut ids: Vec<(u64, String, String)> = st
            .deleted
            .keys()
            .chain(st.edits.keys())
            .filter_map(|i| Some((i.parse().ok()?, st.messages.get(i)?.msg.s("channel_id")?.into(), i.clone())))
            .collect();
        drop(st);
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.dedup();
        for (_, ch, id) in ids.iter().take(300) {
            self.show_message(ch, id)
        }
    }
    /// MessageLogger: takes the highlight from a deleted message, or gives it back.
    pub fn toggle_highlight(&self, ch: &str, id: &str) {
        let on = {
            let mut st = self.st();
            if !st.plain.remove(id) {
                st.plain.insert(id.into());
            }
            !st.plain.contains(id)
        };
        for marks in [&self.logged, &self.grey, &self.embeds] {
            marks.lock().unwrap().highlight(id, on)
        }
        self.show_message(ch, id);
    }
    /// EditMessages: changes what a message says on this screen, or back to what it really says.
    pub fn fake_message(&self, ch: &str, id: &str, text: Option<String>) {
        {
            let mut st = self.st();
            st.translations.remove(id);
            st.translation_dirty = true;
            let real = st.messages.get(id).and_then(|m| m.msg.s("content")).map(str::to_string);
            match text.filter(|t| Some(t) != real.as_ref()) {
                Some(t) => {
                    st.faked.insert(id.into(), t);
                }
                None => {
                    st.faked.remove(id);
                }
            }
        }
        self.show_message(ch, id);
    }

    /// Whether a small picture is loaded. If it was never asked for, it is now.
    pub fn face(self: &Arc<Self>, url: &str) -> bool {
        let mut f = self.faces.lock().unwrap();
        if let Some(p) = f.get(url) {
            return p.is_some();
        }
        if f.len() > 500 {
            f.clear()
        }
        f.insert(url.into(), None);
        let (app, url) = (self.clone(), url.to_string());
        self.rt.spawn(async move {
            if let Some(p) = crate::tools::picture(&app, &url, 64).await {
                app.faces.lock().unwrap().insert(url, Some(p));
            }
        });
        false
    }
    /// Loads small pictures that aren't there yet, one after the other. `done` is called for each.
    pub fn faces_of(self: &Arc<Self>, mut urls: Vec<String>, done: impl Fn() + Send + 'static) {
        {
            let mut f = self.faces.lock().unwrap();
            urls.retain(|u| !f.contains_key(u) && f.insert(u.clone(), None).is_none())
        }
        let app = self.clone();
        self.rt.spawn(async move {
            for u in urls {
                if let Some(p) = crate::tools::picture(&app, &u, 128).await {
                    app.faces.lock().unwrap().insert(u, Some(p));
                    done()
                }
            }
        });
    }
    /// What an author is called on Discord, or in the sources while that isn't known.
    pub fn name_of(&self, author: &str) -> String {
        if author == crate::authors::ME {
            return author.into();
        }
        self.authors.lock().unwrap().get(author).and_then(|p| p.as_ref()?.name.clone()).unwrap_or_else(|| author.into())
    }
    pub fn links_of(&self, author: &str) -> Option<crate::authors::Links> {
        self.authors.lock().unwrap().get(author)?.as_ref()?.links.clone()
    }
    /// The authors in a window that just opened, or the one whose own window did (`all`). Whatever isn't known yet is asked for as
    /// in Vencord, one after the other and never twice; `done` is called when there's something new to show.
    pub fn meet(self: &Arc<Self>, who: &'static [&'static str], all: bool, done: impl Fn() + Send + 'static) {
        let app = self.clone();
        self.rt.spawn(async move {
            for a in who.iter().take(6) {
                let id = crate::authors::id(a);
                let new = {
                    let mut l = app.authors.lock().unwrap();
                    let new = !l.contains_key(a);
                    if new {
                        l.insert(a, None);
                    }
                    new
                };
                if new {
                    let known =
                        |st: &State| id.and_then(|i| st.users.get(&i.to_string()).map(|u| Person::new(Some(u.username.clone()), i, u.avatar.as_deref())));
                    let mut p = known(&app.st());
                    if let (None, Some(i)) = (&p, id) {
                        match app.ask(&format!("/users/{i}")).await {
                            Some((c, v)) if ok(c) => {
                                app.st().note_user(&v);
                                p = known(&app.st())
                            }
                            Some(_) => {}
                            // It didn't go out. The next time the window opens is soon enough.
                            None => {
                                app.authors.lock().unwrap().remove(a);
                                break;
                            }
                        }
                    }
                    let p = p.unwrap_or_else(|| Person::new(None, 0, None));
                    let url = p.picture.clone();
                    app.authors.lock().unwrap().insert(a, Some(p));
                    let there = app.faces.lock().unwrap().get(&url).is_some_and(Option::is_some);
                    if id.is_some() && !there {
                        if let Some(f) = crate::tools::picture(&app, &url, 64).await {
                            app.faces.lock().unwrap().insert(url, Some(f));
                        }
                    }
                    done();
                }
                let (true, Some(i)) = (all, id) else { continue };
                // Without a name there's no such account.
                if !app.authors.lock().unwrap().get(a).is_some_and(|p| p.as_ref().is_some_and(|p| p.name.is_some() && p.links.is_none())) {
                    continue;
                }
                let links = |l| {
                    if let Some(Some(p)) = app.authors.lock().unwrap().get_mut(a) {
                        p.links = Some(l)
                    }
                };
                links(Default::default());
                match app.ask(&format!("/users/{i}/profile?with_mutual_guilds=false&with_mutual_friends_count=false")).await {
                    Some((c, v)) => {
                        if ok(c) {
                            links(crate::authors::links(&v));
                            done()
                        }
                    }
                    None => {
                        if let Some(Some(p)) = app.authors.lock().unwrap().get_mut(a) {
                            p.links = None
                        }
                    }
                }
            }
        });
    }
    /// Tells the buttons over messages about the settings and our icons.
    pub fn raw_button(&self, s: &Settings, pid: u32) {
        let icons = {
            let t = self.icons.lock().unwrap();
            ["raw", "history", "translate"].map(|n| t.as_ref().and_then(|t| t.number(n)))
        };
        rawbar::tell(pid, self.raw_button.load(Ordering::Relaxed), icons, s);
        // Discord may have started again.
        self.history.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let mut st = self.st();
        st.translation_dirty = true;
        self.tell_history(&mut st, pid);
    }
    /// A menu that opens now gets this many entries more.
    pub fn menu_room(&self, n: usize) {
        let mut r = self.menu_room.lock().unwrap_or_else(|e| e.into_inner());
        if r.1 != n {
            r.1 = n;
            crate::room::tell(self.pid.load(Ordering::Relaxed), r.0, crate::pop::room(n))
        }
    }
    fn tell_chat_bar(&self, s: &Settings, silent: bool) {
        crate::chatbar::tell(self.pid.load(Ordering::Relaxed), self.chat_bar.load(Ordering::Relaxed), s, silent)
    }
    pub fn style_chat_bar(&self) {
        let mut st = self.st();
        let s = self.s();
        if !s.plugins.silent_message_toggle || !s.silent_message_button {
            st.silent_message = false;
        }
        self.tell_chat_bar(&s, st.silent_message)
    }
    fn left_chat(&self, st: &mut State) {
        if st.silent_message {
            let s = self.s();
            if !s.silent_message_persist {
                st.silent_message = false;
                self.tell_chat_bar(&s, false)
            }
        }
    }
    pub fn toggle_silent_message(&self) {
        self.check_open();
        let mut st = self.st();
        let s = self.s();
        if s.plugins.silent_message_toggle && s.silent_message_button {
            st.silent_message = !st.silent_message;
            self.tell_chat_bar(&s, st.silent_message)
        }
    }
    /// Sends a new message without a notification if the button says so. `seen`: whether it's known for sure which channel is open.
    fn silence(&self, b: &mut Value, ch: &str, seen: bool, s: &Settings) {
        let mut st = self.st();
        let nonce = b.get("nonce").filter(|n| !n.is_null()).map(Value::to_string);
        if nonce.as_ref().is_some_and(|n| st.silenced.contains(n)) {
            outgoing::silent(b);
            return;
        }
        // Another channel's isn't from the text field on screen, but a thread's is.
        let elsewhere = seen && st.open.as_deref() != Some(ch) && Self::is_channel(&st, ch);
        if !st.silent_message || elsewhere && !s.silent_message_persist || !outgoing::written(b) || !outgoing::silent(b) {
            return;
        }
        if let Some(n) = nonce {
            if st.silenced.len() >= 50 {
                st.silenced.remove(0);
            }
            st.silenced.push(n)
        }
        if s.silent_message_auto_disable {
            st.silent_message = false;
            self.tell_chat_bar(s, false)
        }
    }
    /// Turns an option on or off from a window over Discord.
    pub fn switch(&self, id: &str, on: bool) {
        {
            let mut s = self.settings.write().unwrap_or_else(|e| e.into_inner());
            if s.option(id) != on {
                s.set_option(id, on);
                s.save()
            }
        }
        self.style_chat_bar()
    }
    /// Has Discord draw a message again.
    pub fn redraw(&self, ch: &str, id: &str) {
        let g = self.st().channel_guild.get(ch).cloned();
        self.emit(json!({ "op": 0, "t": "MESSAGE_UPDATE", "d": { "id": id, "channel_id": ch, "guild_id": g } }));
    }

    /// The account's favourite emojis, from the settings Discord syncs. `all`: these are all the settings.
    fn note_favorites(&self, proto: &Value, all: bool) {
        let Some(keys) = favorites::read(proto).or(all.then(Vec::new)) else { return };
        let Some(m) = &mut *self.favorites.lock().unwrap() else { return };
        for (o, b) in favorites::writes(&keys, m.1) {
            launch::poke(self.pid.load(Ordering::Relaxed), m.0 + o, &b)
        }
        m.1 += 1;
    }

    /// Something a plugin wants to know.
    pub async fn ask(&self, path: &str) -> Option<(u16, Value)> {
        self.ask_with("GET", path, "").await
    }
    /// The client makes the request like its own, with its account and its connection, one at a time.
    async fn ask_with(&self, method: &str, path: &str, body: &str) -> Option<(u16, Value)> {
        self.ask_in(&self.pace, 2, method, path, body).await
    }
    async fn ask_in(&self, pace: &Pace, tries: usize, method: &str, path: &str, body: &str) -> Option<(u16, Value)> {
        let who = self.st().me.clone();
        // By the time it's its turn it may be another account.
        pace.send(&who, tries, || async {
            if self.st().me != who {
                return None;
            }
            self.fetch(method, path, body, None).await
        })
        .await
    }
    async fn fetch(&self, method: &str, path: &str, body: &str, account: Option<u64>) -> Option<(u16, Value)> {
        #[cfg(test)]
        if let Some(d) = &*self.discord.lock().unwrap() {
            return Some(d(method, format!("{path} {body}").trim_end()));
        }
        self.link()?.fetch(method, path, body, account).await
    }
    pub async fn lookup_json(&self, path: &str) -> Option<Value> {
        self.ask(path).await.filter(|r| ok(r.0)).map(|r| r.1)
    }

    /// MemberCount: a server's tooltip is on the screen. Like Vencord's, it has the client open the member list of the server's
    /// first channel when Discord hasn't said yet how many are online: once, and never two servers at the same time.
    pub fn check_tooltip(self: &Arc<Self>) {
        self.check_open();
        let Some(g) = self.icons.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|t| t.pointed()).map(|g| g.to_string()) else { return };
        let s = self.s();
        if !s.plugins.member_count || !s.count_in_tooltip {
            return;
        }
        let ch = {
            let mut st = self.st();
            if st.guilds.get(&g).is_none_or(|x| x.online().is_some()) || st.counted.contains(&g) {
                return;
            }
            let ch = channels::first_channel(&g, &st);
            st.counted.insert(g.clone());
            ch
        };
        let (Some(ch), app) = (ch, self.clone()) else { return };
        self.rt.spawn(async move {
            let _one = app.counting.lock().await;
            if app.st().guilds.get(&g).is_none_or(|x| x.online().is_some()) {
                return;
            }
            let say = json!({ "op": 37, "d": { "subscriptions": { &g: { "channels": { ch: [[0, 99]] } } } } }).to_string();
            if app.link().and_then(|l| l.say(&say)).is_none() {
                app.st().counted.remove(&g);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        });
    }

    /// Which of these people are members of a server, asked like the client asks.
    pub async fn members(&self, guild: &str, mut ids: Vec<String>) -> Vec<Value> {
        ids.truncate(1000);
        let Some(link) = self.link() else { return vec![] };
        // Without a number of its own, since the client's and Vencord's requests have none: the answer names the same people.
        let (tx, mut rx) = unbounded_channel();
        self.asked.lock().unwrap().push((guild.into(), ids.iter().cloned().collect(), tx));
        let mut left = 0;
        for c in ids.chunks(100) {
            if left > 0 {
                tokio::time::sleep(Duration::from_millis(500)).await
            }
            let c: Vec<u64> = c.iter().filter_map(|i| i.parse().ok()).collect();
            if guild.parse().ok().and_then(|g| link.members(g, &c)).is_some() {
                left += 1
            }
        }
        let mut out = vec![];
        while left > 0 {
            let Ok(Some(d)) = tokio::time::timeout(Duration::from_secs(4), rx.recv()).await else { break };
            out.extend(d.list("members").iter().cloned());
            if d["chunk_index"].as_u64().unwrap_or(0) + 1 >= d["chunk_count"].as_u64().unwrap_or(1) {
                left -= 1
            }
        }
        drop(rx);
        self.asked.lock().unwrap().retain(|a| !a.2.is_closed());
        out
    }

    /// ValidUser and ValidReply: the mouse came to rest on a mention or on what a message replies to. Like in Vencord, that's the
    /// only time that is looked up, never by itself when a channel opens, a message arrives or the mouse is elsewhere on a message.
    pub fn rest_on(self: &Arc<Self>, ch: &str, id: &str, on: On) {
        let s = self.s();
        let st = self.st();
        let Some(m) = st.messages.get(id).map(|c| &c.msg).filter(|_| !st.deleted.contains_key(id)) else { return };
        let (app, ch, id) = (self.clone(), ch.to_string(), id.to_string());
        match on {
            On::Quote => {
                if let Some((of, to)) = messages::unloaded(m, &st).filter(|_| s.plugins.valid_reply) {
                    drop(st);
                    self.rt.spawn(async move {
                        if app.load_reply(&of, to).await {
                            app.show_message(&ch, &id)
                        }
                    });
                }
            }
            On::Mention(k, n) => {
                if let Some(u) = messages::unknown_mention(m, (k, n), &st).filter(|_| s.plugins.valid_user) {
                    drop(st);
                    // Like Vencord's queue: the latest is the next, and only five wait.
                    let mut q = self.hovered.lock().unwrap();
                    q.0.retain(|x| x.0 != u);
                    q.0.insert(0, (u, ch, id));
                    q.0.truncate(5);
                    if std::mem::replace(&mut q.1, true) {
                        return;
                    }
                    self.rt.spawn(async move {
                        loop {
                            let next = {
                                let mut q = app.hovered.lock().unwrap();
                                if q.0.is_empty() {
                                    q.1 = false;
                                    return;
                                }
                                q.0.remove(0)
                            };
                            app.meet_mentioned(next).await
                        }
                    });
                }
            }
        }
    }
    /// Gets what a message replies to. Whether that changed how it looks.
    async fn load_reply(&self, ch: &str, to: String) -> bool {
        if !self.st().unknown_users.insert(to.clone()) {
            return false;
        }
        let r = self.ask(&format!("/channels/{ch}/messages?limit=1&around={to}")).await;
        let mut st = self.st();
        match r {
            Some((c, l)) if ok(c) => {
                match l.get(0).filter(|m| m.s("id") == Some(&to)) {
                    Some(m) => st.cache_message(m),
                    None => {
                        st.gone.insert(to);
                    }
                }
                true
            }
            // Not for this account.
            Some((code, _)) if code != 429 => false,
            _ => {
                st.unknown_users.remove(&to);
                false
            }
        }
    }
    /// Gets who a message mentions, never the same one twice.
    async fn meet_mentioned(&self, (u, ch, id): (String, String, String)) {
        {
            let mut st = self.st();
            if st.users.contains_key(&u) || !st.unknown_users.insert(u.clone()) {
                return;
            }
        }
        let Some((_, v)) = self.ask(&format!("/users/{u}")).await.filter(|r| r.0 != 429) else {
            self.st().unknown_users.remove(&u);
            return;
        };
        if v.s("username").is_none() {
            return;
        }
        {
            let mut st = self.st();
            st.note_user(&v);
            if let Some(c) = st.messages.get_mut(&id) {
                messages::add_mentions(&mut c.msg, &[v])
            }
        }
        self.show_message(&ch, &id);
    }
}

fn ok(code: u16) -> bool {
    (200..300).contains(&code)
}

/// Discord's own reporting endpoints. Matched by the last path parts, so they're caught under any API version.
fn is_tracking(parts: &[&str]) -> bool {
    matches!(parts, ["science"] | ["metrics", ..] | ["track"] | ["error-reporting-proxy", ..] | ["debug-logs", ..] | [.., "client-logs"])
}

/// What's left of a report with only the events Discord's badges count, if anything.
fn badge_events(body: &[u8]) -> Option<Vec<u8>> {
    let mut b: Value = serde_json::from_slice(body).ok()?;
    let l = b.get_mut("events")?.as_array_mut()?;
    l.retain(|e| match e.s("type") {
        Some("launch_game" | "running_game_heartbeat") => true,
        Some("media_session_joined" | "video_stream_started" | "video_stream_ended") => {
            e["properties"].s("context") == Some("stream") && e["properties"].s("participant_type") != Some("receiver")
        }
        _ => false,
    });
    if l.is_empty() {
        return None;
    }
    serde_json::to_vec(&b).ok()
}

impl link::Side for App {
    fn incoming(self: &Arc<Self>, text: &[u8]) -> Option<String> {
        let v: Value = serde_json::from_slice(text).ok()?;
        let s = self.s();
        let (t, before) = (v.s("t").map(str::to_string), v.clone());
        let mut events = guarded("message", || dispatch(self, &s, v)).unwrap_or_else(|| vec![before.clone()]).into_iter();
        let first = events.next();
        self.emit_all(events);
        self.show_icons(&s);
        // From now on the client takes what cutecord has for it.
        if let (Some("READY" | "RESUMED"), Some(l)) = (t.as_deref(), self.link()) {
            l.runs(t.as_deref() == Some("READY"), before["d"]["user"].s("id").and_then(|i| i.parse().ok()))
        }
        first.filter(|e| *e != before).map(|e| e.to_string())
    }
    fn outgoing(self: &Arc<Self>, text: &[u8]) -> Option<String> {
        guarded("client", || client_frame(self, std::str::from_utf8(text).ok()?)).flatten()
    }
    async fn request(self: Arc<Self>, r: Arc<link::Request>) -> Reply {
        request(&self, &r).await
    }
    async fn response(self: Arc<Self>, r: Arc<link::Request>, body: Vec<u8>) -> Option<Vec<u8>> {
        let (segs, query) = parts(&r.url);
        let v: Value = serde_json::from_slice(&body).ok()?;
        let new = api_response(&self, &self.s(), r.method, &segs, query, v.clone())?;
        (new != v).then(|| new.to_string().into_bytes())
    }
    fn tick(self: &Arc<Self>) {
        self.show_icons(&self.s())
    }
}

/// The parts of a request's path after the version, and its query.
fn parts(url: &str) -> (Vec<&str>, &str) {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let mut l: Vec<&str> = path.split_once("/api/").map_or(path, |p| p.1).split('/').filter(|x| !x.is_empty()).collect();
    if l.first().is_some_and(|v| v.len() > 1 && v.starts_with('v') && v[1..].bytes().all(|b| b.is_ascii_digit())) {
        l.remove(0);
    }
    (l, query)
}
fn said(v: &Value) -> Reply {
    Reply::Local(200, v.to_string().into_bytes())
}
const NOTHING: Reply = Reply::Local(204, vec![]);

/// A request of the client's, before it goes out.
async fn request(app: &Shared, r: &link::Request) -> Reply {
    let s = app.s();
    let (segs, _) = parts(&r.url);
    let (method, segs) = (r.method, &segs[..]);
    if s.plugins.relationship_notifier {
        crate::relations::asked(app, method, segs)
    }
    if s.plugins.no_track && is_tracking(segs) && (s.disable_analytics || !matches!(segs, ["science"] | ["track"])) {
        if !s.allow_badge_tracking || segs != ["science"] {
            return NOTHING;
        }
        return badge_events(&r.body).map_or(NOTHING, |b| Reply::Change(b, false));
    }

    // Discord's client doesn't know about channels this account can't see, so nothing about one goes out, whatever it is. Before the
    // login that goes by what was so the last time.
    if app.st().unseen_in(segs) {
        return if method == "GET" { said(&json!([])) } else { NOTHING };
    }
    if let (true, "POST", ["channels", ch, "typing"]) = (s.plugins.silent_typing, method, segs) {
        if !s.silent_typing_except.iter().any(|c| c == ch) {
            return NOTHING;
        }
    }
    if let ["channels", ch, tail @ ..] = segs {
        let mut st = app.st();
        // There's a page over these.
        if method == "GET" && tail == ["messages"] && channels::page(ch, &s, &st, |_| String::new()).is_some() {
            return said(&json!([]));
        }
        if let ["messages", id, more @ ..] = tail {
            // FakeNitro makes these look usable, but there are no links in reactions. Discord only takes them where one is already.
            if let ("PUT", ["reactions", e, ..], true) = (method, more, s.plugins.fake_nitro) {
                let e = e.rsplit(|c: char| !c.is_ascii_digit()).next().unwrap_or("");
                if st.locked_emojis.contains(e) && st.messages.get(*id).is_some_and(|m| !m.msg.list("reactions").iter().any(|r| r["emoji"].s("id") == Some(e)))
                {
                    return Reply::Local(400, json!({ "message": "Unknown Emoji", "code": 10014 }).to_string().into_bytes());
                }
            }
            if method == "DELETE" && more.is_empty() {
                if let Some(e) = app.dismiss(ch, id, &mut st) {
                    drop(st);
                    app.emit_all(e);
                    return NOTHING;
                }
            }
        }
    }

    let Ok(mut b) = serde_json::from_slice::<Value>(&r.body) else { return Reply::Pass(true) };
    let before = b.clone();
    match (method, segs) {
        ("POST" | "PATCH", ["channels", ch, "messages"] | ["channels", ch, "messages", _]) => {
            if let ("PATCH", Some(id)) = (method, segs.get(3)) {
                let st = app.st();
                messages::without_lost(&mut b, id, &st);
                if s.plugins.fake_nitro {
                    outgoing::refake(&mut b, id, &s, &st)
                }
            }
            let mut fake = outgoing::message(&mut b, ch, method == "PATCH", &s, &app.st());
            let mut animation = None;
            if s.plugins.fake_nitro && s.fake_nitro_stickers && method == "POST" {
                let (links, file) = outgoing::stickers(&mut b, ch, &s, &app.st());
                fake |= links;
                animation = file;
            }
            if animation.is_some() {
                let no = if !app.st().can(ch, ATTACH_FILES) {
                    Some((outgoing::NO_FILES, MISSING))
                } else if b.list("attachments").len() >= 10 {
                    Some((outgoing::TOO_MANY, UNSENT))
                } else {
                    None
                };
                if let Some(([title, why], say)) = no {
                    pop::send(app, Show::Dialog(outgoing::not_sent(title, why)));
                    return refused(say);
                }
            }
            // Consume the toggle once, before a translation or upload can yield to another send.
            if s.plugins.silent_message_toggle && s.silent_message_button && method == "POST" && segs.len() == 3 {
                app.silence(&mut b, ch, app.header().is_some(), &s)
            }
            if s.plugins.translate && s.auto_translate && method == "POST" && segs.len() == 3 {
                if let Some(text) = b.s("content").filter(|t| !t.trim().is_empty()) {
                    if let Some(t) = crate::translate::sent(app, text).await {
                        b["content"] = t.into()
                    }
                }
            }
            let ask = fake && !s.fake_nitro_no_embed_check && !app.st().can(ch, EMBED_LINKS);
            if too_long(&b, &s, &app.st()) {
                return Reply::Local(400, json!({ "message": "Invalid Form Body", "code": 50035, "errors": { "content": { "_errors": [{ "code": "BASE_TYPE_MAX_LENGTH", "message": "Must be 2000 or fewer in length." }] } } }).to_string().into_bytes());
            }
            // Discord's own answer to a message that isn't allowed: the text stays, marked as not sent.
            if ask && !anyway(app).await {
                return refused(MISSING);
            }
            // Last, when nothing else can keep the message from being sent.
            if let Some(id) = animation {
                let what = b.get("nonce").filter(|n| !n.is_null()).map(|n| format!("{ch} {id} {} {n}", s.fake_nitro_sticker_size));
                match send_animation(app, ch, &id, what, &s).await {
                    Ok(name) => outgoing::attach(&mut b, &format!("{id}.gif"), &name),
                    Err(r) => return refused(r),
                }
            }
        }
        // Marking a server as read.
        ("POST", ["read-states", ..]) => {
            let st = app.st();
            if let Some(l) = b.get_mut("read_states").and_then(Value::as_array_mut) {
                l.retain(|r| !r.s("channel_id").is_some_and(|c| st.unseen(&[c])))
            }
        }
        ("POST", ["channels", ch, "attachments"]) if too_big(&b, ch, &s, &app.st()) => return refused(TOO_LARGE),
        ("POST", ["channels", _, "attachments"]) if s.plugins.anonymise_file_names => small::rename_files(&mut b, &s),
        ("PATCH", ["users", "@me", "settings-proto", n]) => {
            if *n == "2" {
                app.note_favorites(&b["settings"], false)
            }
            if s.plugins.volume_booster {
                let mut now = app.settings.write().unwrap();
                let volumes = now.boosted_volumes.clone();
                volume::outgoing(&mut b["settings"], &mut now.boosted_volumes);
                if now.boosted_volumes != volumes {
                    now.save()
                }
            }
            if *n == "1" && s.plugins.fake_nitro && app.st().premium != 2 {
                let mut now = app.settings.write().unwrap();
                let old = now.gradient;
                gradient::outgoing(&mut b["settings"], &mut now.gradient);
                if now.gradient != old {
                    now.save()
                }
            }
        }
        ("PATCH", ["guilds", _, "members", u]) => {
            let name = app.st().users.get(*u).map(|u| u.username.clone());
            if let (true, Some(n), Some(name)) = (app.st().names_everywhere, b.s("nick"), name) {
                let n = people::without_username(n, &name, &s);
                b["nick"] = n.into()
            }
        }
        _ => {}
    }
    if b == before {
        Reply::Pass(true)
    } else {
        Reply::Change(b.to_string().into_bytes(), true)
    }
}

/// FakeNitro: with the pretended Nitro, Discord offers what its servers then refuse. Without it none of that is sent.
fn too_long(b: &Value, s: &Settings, st: &State) -> bool {
    s.plugins.fake_nitro && st.premium == 0 && b.s("content").is_some_and(|c| c.chars().count() > 2000)
}
/// The same for files. Without Nitro it's 10 MB, or what the server's boosts allow; there's some room for if that's raised.
fn too_big(b: &Value, ch: &str, s: &Settings, st: &State) -> bool {
    let g = st.channel_guild.get(ch).and_then(|g| st.guilds.get(g)).map(|g| &g.raw);
    let tier = g.and_then(|g| g["properties"]["premium_tier"].as_u64().or(g["premium_tier"].as_u64())).unwrap_or(0);
    let most: u64 = match tier {
        0 | 1 => 25,
        2 => 50,
        _ => 100,
    };
    s.plugins.fake_nitro && st.premium == 0 && b.list("files").iter().any(|f| bits(f.get("file_size")) > most << 20)
}

/// How Discord says no: the message stays, marked as not sent.
type No = (u16, u32, &'static str);
const MISSING: No = (403, 50013, "Missing Permissions");
const TOO_LARGE: No = (413, 40005, "Request entity too large");
const UNSENT: No = (400, 50035, "Invalid Form Body");
fn refused((status, code, message): No) -> Reply {
    Reply::Local(status, json!({ "message": message, "code": code }).to_string().into_bytes())
}

/// FakeNitro: makes a GIF of an animated sticker and uploads it like Discord's client uploads files: it asks where to, puts
/// it there, and the message then names it. Says what Discord calls it. `what` is the message: if the client sends the same
/// one again, the file is there already. Nothing here is tried again.
async fn send_animation(app: &App, ch: &str, id: &str, what: Option<String>, s: &Settings) -> Result<String, No> {
    let mut last = app.uploaded.lock().await;
    if let Some((w, name)) = &*last {
        if Some(w) == what.as_ref() {
            return Ok(name.clone());
        }
    }
    let failed = |why: &str| {
        eprintln!("an animated sticker wasn't sent: {why}");
        pop::send(app, Show::Sorry("Couldn't send the animated sticker".into()));
        UNSENT
    };
    let url = outgoing::animation(id, s).replacen("https://media.discordapp.net", &app.media, 1);
    // Discord's are at most half a megabyte.
    let got = async {
        let r = app.http.get(url).timeout(Duration::from_secs(15)).send().await.ok()?;
        if !r.status().is_success() || r.content_length().is_some_and(|n| n > 8 << 20) {
            return None;
        }
        r.bytes().await.ok()
    }
    .await
    .ok_or_else(|| failed("it didn't load"))?;
    let size = s.fake_nitro_sticker_size;
    let file = tokio::task::spawn_blocking(move || gif::from_sticker(&got, size)).await.ok().flatten().ok_or_else(|| failed("it couldn't be converted"))?;
    let ask = json!({ "files": [{ "id": "0", "filename": format!("{id}.gif"), "file_size": file.len() }] });
    if too_big(&ask, ch, s, &app.st()) {
        return Err(TOO_LARGE);
    }
    let slot = match app.ask_with("POST", &format!("/channels/{ch}/attachments"), &ask.to_string()).await {
        Some((c, v)) if ok(c) => v,
        Some((403, _)) => return Err(MISSING),
        Some((413, _)) => return Err(TOO_LARGE),
        r => return Err(failed(&format!("no place for it ({:?})", r.map(|r| r.0)))),
    };
    let slot = &slot["attachments"][0];
    let (Some(to), Some(name)) = (slot.s("upload_url").filter(|u| u.starts_with("https://") || cfg!(test)), slot.s("upload_filename")) else {
        return Err(failed("no place for it"));
    };
    // Only the address says whose it is.
    let r = app.http.put(to).header("content-type", "application/octet-stream").timeout(Duration::from_secs(60)).body(file).send().await;
    if !r.is_ok_and(|r| r.status().is_success()) {
        return Err(failed("the upload failed"));
    }
    *last = what.map(|w| (w, name.into()));
    Ok(name.into())
}

/// FakeNitro: asks whether to send links that won't show a picture. Closing the dialog is a no.
async fn anyway(app: &App) -> bool {
    if app.ui.load(Ordering::Relaxed) == 0 {
        return true;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx = Arc::new(Mutex::new(Some(tx)));
    pop::send(app, Show::Dialog(outgoing::hold_on(&tx)));
    drop(tx);
    let r = rx.await.unwrap_or(Answer::No);
    if r == Answer::Always {
        let mut s = app.settings.write().unwrap();
        s.fake_nitro_no_embed_check = true;
        s.save()
    }
    r != Answer::No
}

fn guarded<T>(what: &str, f: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|_| eprintln!("{what}: a plugin failed; passing it through unchanged")).ok()
}

fn api_response(app: &App, s: &Settings, method: &str, segs: &[&str], query: &str, mut v: Value) -> Option<Value> {
    if let ("GET", ["channels", ch, "messages"], true) = (method, segs, s.plugins.message_logger) {
        messages::history(&mut v, ch, query, &app.st())
    }
    if let ["users", "@me", "settings-proto", "2"] = segs {
        app.note_favorites(&v["settings"], method == "GET")
    }
    guarded("api", || {
        let mut st = app.st();
        if let (["channels", ch, "messages"], "GET") = (segs, method) {
            st.screen = st.channel_guild.get(*ch).cloned().unwrap_or_default();
            st.dm = st.dms.contains(*ch)
        }
        if let ["users", id, "profile"] = segs {
            st.note_profile(id, &v);
            match v["user"].s("banner") {
                Some(b) => {
                    st.banners.insert(id.to_string(), b.into());
                }
                None => {
                    st.banners.remove(*id);
                }
            }
        }
        rewrite(&mut v, s, &mut st, None);
        app.recolor(&mut st);
        if let (["users", "@me", "settings-proto", "1"], true) = (segs, s.plugins.fake_nitro && st.premium != 2) {
            gradient::incoming(&mut v["settings"], app.s().gradient, method == "GET")
        }
        match segs {
            // One's own account, after changing something about it.
            ["users", "@me"] if v.s("id") == Some(&st.me) => {
                if let Some(p) = v["premium_type"].as_u64() {
                    st.premium = p
                }
                pretend(app, s, &st, &mut v)
            }
            ["users", id, "profile"] => {
                if s.plugins.no_profile_themes && *id != st.me {
                    small::plain_profile(&mut v)
                }
                badges::profile(&mut v, id)
            }
            ["channels", id] if method == "GET" && v.s("id") == Some(id) => channels::forum(&mut v, s),
            ["guilds", _, "channels"] if method == "GET" => {
                if let Some(l) = v.as_array_mut() {
                    for c in l {
                        channels::forum(c, s)
                    }
                }
            }
            ["users", "@me", "settings-proto", ..] if s.plugins.volume_booster => volume::incoming(&mut v["settings"], &app.s().boosted_volumes),
            _ => {}
        }
        v
    })
}

// ---- the connection ----

/// What the client tells Discord. `None` means "send it as it was".
fn client_frame(app: &App, text: &str) -> Option<String> {
    let mut v: Value = serde_json::from_str(text).ok()?;
    match v["op"].as_u64()? {
        // The login goes out as it is. See `servers`.
        2 => {
            if let Some(l) = app.link() {
                l.logs_in()
            }
            app.st().first = None;
            crate::servers::lock(&app.servers).login(&v["d"], Some(&crate::settings::dir()));
            None
        }
        14 | 36 | 37 => {
            let mut st = app.st();
            if let Some((g, _)) =
                v["d"]["subscriptions"].as_object().and_then(|s| s.iter().find(|(_, x)| x["channels"].as_object().is_some_and(|c| !c.is_empty())))
            {
                st.subscribed = Some(g.clone());
                st.dm = false;
                app.on_screen(Some(g.clone()), &mut st)
            }
            let before = v.clone();
            channels::strip_hidden(v.get_mut("d")?, &st);
            (v != before).then(|| v.to_string())
        }
        _ => None,
    }
}

/// FakeNitro: an account without Nitro looks like it has it, which also unlocks the app icons. The client keeps the
/// chosen one in its own settings. If Discord lists what an account may do, the client goes by that and not by its
/// kind of Nitro; without the list, the kind decides.
fn pretend(app: &App, s: &Settings, st: &State, user: &mut Value) {
    let on = s.plugins.fake_nitro && st.premium == 0;
    if on {
        user["premium_type"] = 2.into();
        user.as_object_mut().map(|u| u.remove("perks"));
    }
    app.stream.lock().unwrap().set(app.pid.load(Ordering::Relaxed), on);
}

/// Gives back the servers that Discord gets as they came, while the plugins know more about them.
fn ready(app: &App, s: &Settings, d: &mut Value, st: &mut State) -> Vec<String> {
    let mut through = vec![];
    let users = std::mem::take(&mut st.users);
    // A new session replaces everything Discord sends again; the logger's messages stay.
    let old = std::mem::take(st);
    *st = State {
        users,
        raw_users: old.raw_users,
        banners: old.banners,
        profiles: old.profiles,
        shown: old.shown,
        open: old.open,
        favorite: old.favorite,
        red: old.red,
        dimmed: old.dimmed,
        greyed: old.greyed,
        texts: old.texts,
        fakes: old.fakes,
        new_fakes: old.new_fakes,
        lost: old.lost,
        names_everywhere: old.names_everywhere,
        reply_default: old.reply_default,
        renamed: old.renamed,
        nicknames: old.nicknames,
        messages: old.messages,
        order: old.order,
        translations: old.translations,
        translation_dirty: true,
        deleted: old.deleted,
        cleared: old.cleared,
        plain: old.plain,
        deleted_by_channel: old.deleted_by_channel,
        edits: old.edits,
        faked: old.faked,
        unknown_users: old.unknown_users,
        gone: old.gone,
        ..Default::default()
    };
    st.forums_by = channels::forum_defaults(s);
    st.me = d["user"].s("id").unwrap_or("").into();
    if old.silent_message {
        st.silent_message = old.me == st.me && !st.me.is_empty() && s.plugins.silent_message_toggle && s.silent_message_button;
        app.tell_chat_bar(s, st.silent_message);
    }
    if old.me != st.me {
        for id in st.translations.keys() {
            st.texts.show(id, None, "");
        }
        st.translations.clear();
    }
    st.premium = d["user"]["premium_type"].as_u64().unwrap_or(0);
    for u in d.list("users") {
        st.note_user(u)
    }
    let g = &d["user_guild_settings"];
    for e in g.as_array().unwrap_or(g["entries"].as_array().unwrap_or(&vec![])) {
        channels::note_muted(e, st)
    }
    // Friends may have lost their nicknames meanwhile.
    for id in std::mem::take(&mut st.nicknames).into_keys() {
        st.renamed.insert(id);
    }
    for r in d.list("relationships") {
        st.note_relation(r);
        App::request(r, st)
    }
    st.dms = d.list("private_channels").iter().filter_map(|c| c.s("id").map(Into::into)).collect();
    for c in d.list("private_channels") {
        st.note_private(c)
    }
    // Which servers this account has an avatar in.
    for (g, m) in d.list("guilds").iter().zip(d.list("merged_members")) {
        let (id, me) = (g.s("id"), m.as_array().and_then(|m| m.iter().find(|m| m.s("user_id") == Some(&st.me))));
        if let (Some(g), Some(m)) = (id, me) {
            let me = st.me.clone();
            st.note_member(g, &me, m)
        }
    }
    let mine: Vec<Option<Vec<String>>> = d
        .list("merged_members")
        .iter()
        .map(|m| m.as_array().and_then(|m| m.iter().find(|m| m.s("user_id") == Some(&st.me))).filter(|m| m["roles"].is_array()).map(role_ids))
        .collect();
    if let Some((mut g, told)) = old.first {
        if let Some(id) = g.s("id").map(str::to_string) {
            st.partly |= g["data_mode"] == "partial";
            st.note_guild(&g);
            colors::merged(&json!({ "guilds": [{ "id": id }], "merged_members": [g["members"]] }), st);
            // The client has it already.
            channels::guild(&mut g, s, st);
            if g["data_mode"] == "partial" || g["unavailable"] == true {
                channels::forum_changes(&mut g, s, st)
            }
            if told {
                through.push(id)
            }
        }
    }
    if let Some(gs) = d.get_mut("guilds").and_then(Value::as_array_mut) {
        for (i, payload) in gs.iter_mut().enumerate() {
            let mut old = crate::servers::lock(&app.servers).arrived(payload);
            if old.is_some() {
                through.extend(payload.s("id").map(Into::into))
            }
            let g = old.as_mut().unwrap_or(payload);
            st.partly |= g["data_mode"] == "partial";
            st.note_guild(g);
            if let (Some(Some(r)), Some(e)) = (mine.get(i), g.s("id").and_then(|id| st.guilds.get_mut(id))) {
                (e.my_roles, e.knows_me) = (r.clone(), true)
            }
            channels::guild(g, s, st);
            if payload["data_mode"] == "partial" || payload["unavailable"] == true {
                channels::forum_changes(payload, s, st)
            }
        }
    }
    // The same account again: how many are online was asked and heard already.
    if old.me == st.me {
        st.counted = old.counted;
        for (id, g) in &mut st.guilds {
            g.listed = g.listed.or(old.guilds.get(id).and_then(|g| g.listed))
        }
    }
    crate::servers::lock(&app.servers).ready(d);
    channels::unmentioned(d, st);
    if s.plugins.phoenix_access && access::grant(d, &st.me, &app.rollout.read().unwrap()) {
        eprintln!("this account isn't in the native client's rollout; added it locally")
    }
    if s.plugins.voice_messages {
        if let Some(n) = app.recorder.read().unwrap().as_ref() {
            access::grant(d, &st.me, std::slice::from_ref(n));
        }
    }
    if s.plugins.volume_booster {
        volume::incoming(&mut d["user_settings_proto"], &s.boosted_volumes)
    }
    if s.plugins.fake_nitro && st.premium != 2 {
        gradient::incoming(&mut d["user_settings_proto"], s.gradient, true)
    }
    people::sort_requests(d, s);
    people::sessions(d.list("sessions"), st);
    pretend(app, s, st, &mut d["user"]);
    if s.plugins.experiments {
        for k in ["flags", "public_flags"] {
            d["user"][k] = (d["user"][k].as_u64().unwrap_or(0) | 1).into()
        }
    }
    through
}

/// One event from Discord to the events the client gets.
fn dispatch(app: &Shared, s: &Settings, mut v: Value) -> Vec<Value> {
    if v["op"] != 0 {
        return vec![v];
    }
    let t = v.s("t").unwrap_or("").to_string();
    // An answer to a question of cutecord's. The client can use it too.
    if t == "GUILD_MEMBERS_CHUNK" {
        let d = &v["d"];
        for (g, ids, tx) in app.asked.lock().unwrap().iter() {
            if d.s("guild_id") == Some(g)
                && d.list("members").iter().map(|m| &m["user"]["id"]).chain(d.list("not_found")).all(|i| i.as_str().is_some_and(|i| ids.contains(i)))
            {
                let _ = tx.send(d.clone());
            }
        }
    }
    if let Some(by) = match t.as_str() {
        "MESSAGE_REACTION_ADD" => Some(1),
        "MESSAGE_REACTION_REMOVE" => Some(-1),
        "MESSAGE_REACTION_REMOVE_ALL" | "MESSAGE_REACTION_REMOVE_EMOJI" => Some(0),
        _ => None,
    } {
        {
            let mut st = app.st();
            st.note_user(&v["d"]["member"]["user"]);
            st.react(&v["d"], by);
        }
        reacted::changed(app, &v["d"], by);
    }
    // Another account isn't to ask what the last one wanted to know.
    if t == "READY" && v["d"]["user"].s("id") != Some(&app.st().me) {
        app.reacted.lock().unwrap().forget();
        app.hovered.lock().unwrap().0.clear()
    }
    let mut st = app.st();
    let st = &mut *st;
    let mut after = vec![];
    let gid = v["d"].s("guild_id").map(str::to_string);
    // Whatever may change who's there or what this account can see. It's only counted after this.
    if let Some(g) = gid.as_ref().filter(|_| ["GUILD_", "CHANNEL_", "THREAD_MEMBER_LIST"].iter().any(|k| t.starts_with(k))) {
        st.recount.insert(g.clone());
    }
    crate::servers::lock(&app.servers).event(&t, &v["d"]);
    if t == "USER_SETTINGS_PROTO_UPDATE" && v["d"]["settings"]["type"] == 2 {
        app.note_favorites(&v["d"]["settings"]["proto"], v["d"]["partial"] != true)
    }
    {
        let d = &mut v["d"];
        match t.as_str() {
            "READY" => {
                let was = st.me.clone();
                let early = std::mem::take(&mut st.early);
                // What the rows have from before the login may not be so anymore.
                let marked: Vec<String> =
                    std::mem::take(&mut st.marked).into_iter().chain(std::mem::take(&mut st.listed)).chain(std::mem::take(&mut st.closed)).collect();
                let through = ready(app, s, d, st);
                crate::stored::load(app);
                st.changed.extend(early.iter().cloned().chain(marked));
                // Discord has some servers as the plugins left them the last time, not as they are now.
                for g in through {
                    after.extend(channels::again(&g, &early, s, st))
                }
                // Nothing is known about these, except that this account couldn't see them.
                st.early = early.into_iter().filter(|c| !st.channel_guild.contains_key(c)).collect();
                // Discord goes home after it switched.
                if s.plugins.keep_current_channel {
                    if let Some((g, ch)) = kept(&was, d, st) {
                        app.go_to(&g, &ch, Duration::from_millis(1500))
                    }
                }
                if s.plugins.role_color_everywhere || s.plugins.show_hidden_channels {
                    colors::merged(d, st)
                }
            }
            "READY_SUPPLEMENTAL" => {
                for c in d.list("lazy_private_channels") {
                    st.note_private(c)
                }
                for g in d.list("guilds") {
                    for x in g.list("voice_states") {
                        st.voice(x, false)
                    }
                }
                if s.plugins.role_color_everywhere || s.plugins.show_hidden_channels {
                    colors::merged(d, st)
                }
            }
            "USER_SETTINGS_PROTO_UPDATE" => {
                if s.plugins.volume_booster {
                    volume::incoming(&mut d["settings"]["proto"], &s.boosted_volumes)
                }
                if s.plugins.fake_nitro && st.premium != 2 && d["settings"]["type"] == 1 {
                    let all = d["partial"] != true;
                    gradient::incoming(&mut d["settings"]["proto"], s.gradient, all)
                }
            }
            "INITIAL_GUILD" => {
                let Some(id) = d.s("id").map(str::to_string) else { return vec![v] };
                let (me, mut old) = {
                    let mut all = crate::servers::lock(&app.servers);
                    (all.first(&id), all.arrived(d))
                };
                let told = old.is_some() || me.is_empty();
                let g = old.as_mut().unwrap_or(d);
                let whole = g.clone();
                // What's known is still from before this login, maybe another account's.
                let was = std::mem::replace(&mut st.me, me);
                st.note_guild(g);
                channels::guild(g, s, st);
                if d["data_mode"] == "partial" || d["unavailable"] == true {
                    channels::forum_changes(d, s, st)
                }
                st.me = was;
                st.first = Some((whole, told))
            }
            "GUILD_CREATE" => {
                let mut old = crate::servers::lock(&app.servers).arrived(d);
                let through = old.is_some();
                let g = old.as_mut().unwrap_or(d);
                st.partly |= g["data_mode"] == "partial";
                st.note_guild(g);
                channels::guild(g, s, st);
                if d["data_mode"] == "partial" || d["unavailable"] == true {
                    channels::forum_changes(d, s, st)
                }
                if let (true, Some(g)) = (through, d.s("id")) {
                    after = {
                        let early = std::mem::take(&mut st.early);
                        let l = channels::again(g, &early, s, st);
                        st.early = early;
                        l
                    }
                }
                let State { early, channel_guild, .. } = &mut *st;
                early.retain(|c| !channel_guild.contains_key(c));
            }
            // It may have another owner now.
            "GUILD_UPDATE" => {
                st.note_guild(d);
                channels::forum_changes(d, s, st);
                if let Some(g) = d.s("id") {
                    after = channels::refresh(g, s, st)
                }
            }
            "GUILD_DELETE" => {
                if d["unavailable"] == true {
                    channels::forum_changes(d, s, st)
                } else if let Some(id) = d.s("id") {
                    st.guilds.remove(id);
                    st.forget_emojis(id)
                }
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" if gid.is_none() => st.note_private(d),
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
                if let (Some(g), Some(id)) = (&gid, d.s("id").map(str::to_string)) {
                    st.channel_guild.insert(id.clone(), g.clone());
                    if let Some(n) = d.s("name") {
                        st.channel_names.insert(id.clone(), n.into());
                    }
                    let i = id.clone();
                    if let Some(x) = st.guilds.get_mut(g) {
                        x.channels.insert(id, d.clone());
                    }
                    let was = st.listed.contains(&i);
                    *d = channels::view(d, g, s, st);
                    if was != st.listed.contains(&i) {
                        after = channels::categories(&[i], s, st)
                    }
                }
            }
            "CHANNEL_DELETE" => {
                if let (Some(g), Some(id)) = (&gid, d.s("id")) {
                    if let Some(x) = st.guilds.get_mut(g) {
                        x.channels.remove(id);
                    }
                    st.hidden.remove(id);
                } else if let Some(id) = d.s("id") {
                    st.groups.remove(id);
                }
            }
            "CHANNEL_SYNC" if d["integrity_check"] != true => {
                if let Some(g) = &gid {
                    if let Some(l) = d.get_mut("channels").and_then(Value::as_array_mut) {
                        for c in l {
                            let Some(id) = c.s("id").map(str::to_string) else { continue };
                            st.channel_guild.insert(id.clone(), g.clone());
                            if let Some(n) = c.s("name") {
                                st.channel_names.insert(id.clone(), n.into());
                            }
                            if let Some(x) = st.guilds.get_mut(g) {
                                x.channels.insert(id, c.clone());
                            }
                            *c = channels::view(c, g, s, st);
                        }
                    }
                }
            }
            // The ids of what still exists. A list that isn't there says nothing.
            "DELETED_ENTITY_IDS" => {
                if let Some(x) = gid.as_ref().and_then(|g| st.guilds.get_mut(g)) {
                    let here = |k: &str| d[k].as_array().map(|l| l.iter().filter_map(Value::as_str).collect::<std::collections::HashSet<_>>());
                    if let Some(l) = here("channels") {
                        x.channels.retain(|i, _| {
                            l.contains(&**i) || {
                                st.hidden.remove(i);
                                false
                            }
                        })
                    }
                    if let Some(l) = here("roles") {
                        x.roles.retain(|i, _| l.contains(&**i));
                        x.my_roles.retain(|i| l.contains(&**i))
                    }
                }
            }
            "THREAD_CREATE" | "THREAD_UPDATE" => {
                if let Some(g) = &gid {
                    st.note_thread(d, g)
                }
            }
            "THREAD_LIST_SYNC" => {
                if let Some(g) = &gid {
                    for x in d.list("threads") {
                        st.note_thread(x, g)
                    }
                }
            }
            "THREAD_DELETE" => {
                if let Some(id) = d.s("id") {
                    st.threads.remove(id);
                }
            }
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
                if let Some(g) = &gid {
                    if let (Some(x), Some(id)) = (st.guilds.get_mut(g), d["role"].s("id")) {
                        x.roles.insert(id.into(), d["role"].clone());
                    }
                    st.recolor.insert((g.clone(), String::new()));
                    after = channels::refresh(g, s, st);
                }
            }
            "GUILD_ROLE_DELETE" => {
                if let Some(g) = &gid {
                    if let (Some(x), Some(id)) = (st.guilds.get_mut(g), d.s("role_id")) {
                        x.drop_role(id);
                    }
                    st.recolor.insert((g.clone(), String::new()));
                    after = channels::refresh(g, s, st)
                }
            }
            "GUILD_MEMBER_UPDATE" if d["user"].s("id") == Some(&st.me) && d["roles"].is_array() => {
                if let Some(g) = &gid {
                    if let Some(x) = st.guilds.get_mut(g) {
                        (x.my_roles, x.knows_me) = (role_ids(d), true)
                    }
                    after = channels::refresh(g, s, st)
                }
            }
            "GUILD_MEMBER_LIST_UPDATE" => channels::member_list(d, st),
            "THREAD_MEMBER_LIST_UPDATE" => channels::thread_list(d, st),
            "GUILD_EMOJIS_UPDATE" => {
                if let Some(g) = &gid {
                    st.note_emojis(d.list("emojis"), g)
                }
            }
            "GUILD_STICKERS_UPDATE" => {
                if let Some(g) = &gid {
                    for x in d.list("stickers") {
                        st.note_sticker(x, g)
                    }
                }
            }
            "USER_UPDATE" if d.s("id") == Some(&st.me) => {
                if let Some(p) = d["premium_type"].as_u64() {
                    st.premium = p
                }
                pretend(app, s, st, d);
                if s.plugins.experiments {
                    for k in ["flags", "public_flags"] {
                        d[k] = (d[k].as_u64().unwrap_or(0) | 1).into()
                    }
                }
            }
            "USER_GUILD_SETTINGS_UPDATE" => channels::note_muted(d, st),
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                st.note_relation(d);
                App::request(d, st)
            }
            "RELATIONSHIP_REMOVE" => {
                if let Some(id) = d.s("id") {
                    st.relations.remove(id);
                    st.call(id, None);
                    st.requests.insert(id.into(), None);
                }
            }
            "VOICE_STATE_UPDATE" => st.note_voice(d),
            "SESSIONS_REPLACE" => people::sessions(d.as_array().map_or(&[], |a| a), st),
            "TYPING_START" => channels::typing_start(d, st),
            "MESSAGE_UPDATE" if !messages::is_message(d) => messages::embed_update(st, d),
            "MESSAGE_CREATE" => {
                if let Some(id) = d.s("id") {
                    st.cleared.remove(id);
                }
                if s.plugins.message_logger {
                    messages::nonce(d, st)
                }
                if let (Some(c), Some(u)) = (d.s("channel_id"), d["author"].s("id")) {
                    channels::typing_stop(c, u, st)
                }
            }
            "MESSAGE_DELETE" | "MESSAGE_DELETE_BULK" => {
                for id in d.s("id").into_iter().chain(d.list("ids").iter().filter_map(Value::as_str)) {
                    if let Some(c) = st.messages.get_mut(id) {
                        c.removed = true
                    }
                }
                if !s.plugins.message_logger {
                    return vec![v];
                }
                let (keep, gone) = messages::deleted(d, s, st);
                // Before Discord draws them again.
                for marks in [&app.logged, &app.kept, &app.folded, &app.grey, &app.embeds] {
                    marks.lock().unwrap().add(keep.iter().filter_map(|m| match &m["id"] {
                        Value::String(i) => Some(i),
                        _ => None,
                    }))
                }
                let seq = v["s"].clone();
                let mut out: Vec<Value> = keep
                    .into_iter()
                    .map(|mut m| {
                        rewrite(&mut m, s, st, None);
                        json!({ "op": 0, "t": "MESSAGE_UPDATE", "d": m })
                    })
                    .collect();
                if !gone.is_empty() {
                    let mut d = json!({ "channel_id": v["d"]["channel_id"], "guild_id": v["d"]["guild_id"] });
                    if t == "MESSAGE_DELETE" {
                        d["id"] = gone[0].clone().into()
                    } else {
                        d["ids"] = json!(gone)
                    }
                    out.push(json!({ "op": 0, "t": t, "d": d }));
                    for mut m in messages::quoting(&gone, st) {
                        rewrite(&mut m, s, st, gid.as_deref());
                        out.push(json!({ "op": 0, "t": "MESSAGE_UPDATE", "d": m }))
                    }
                }
                for o in &mut out {
                    o["s"] = seq.clone()
                }
                return out;
            }
            _ => {}
        }
    }
    crate::relations::heard(app, s, st, &t, &v["d"]);
    rewrite(&mut v["d"], s, st, gid.as_deref());
    app.recolor(st);
    let mut out = vec![v];
    for mut a in after {
        a["s"] = Value::Null;
        out.push(a)
    }
    out
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn embeds_change_only_on_a_matching_click() {
        use crate::tools::{self, Do, Of, Target};
        let app = App::new(quiet()).unwrap();
        let sent = Arc::new(Mutex::new(vec![]));
        let log = sent.clone();
        *app.discord.lock().unwrap() = Some(Box::new(move |method, at| {
            let mut l = log.lock().unwrap();
            l.push(format!("{method} {at}"));
            if l.len() == 1 {
                (200, json!({ "id": "1", "channel_id": "9", "flags": 4100 }))
            } else {
                (429, json!({ "retry_after": 0.1 }))
            }
        }));
        app.st().me = "5".into();
        app.st().dms.insert("9".into());
        let target = Target::Message { channel: "9".into(), id: "1".into() };
        let hear = |t, d| {
            dispatch(&app, &app.s(), json!({ "op": 0, "t": t, "d": d }));
        };
        let menu = |entry| {
            let mut l = tools::entries(&app, &target);
            tools::only(&mut l, Of::Message, [entry], &app.st());
            l.into_iter().find(|e| matches!(e, Do::Embeds { .. }))
        };
        let item = || menu("cm3-root-delete");
        hear("MESSAGE_CREATE", json!({ "id": "1", "channel_id": "9", "author": { "id": "5" }, "content": "", "flags": 4096, "embeds": [{}] }));
        assert_eq!(item(), None);
        app.settings.write().unwrap().plugins.unsuppress_embeds = true;
        assert_eq!(menu("cm3-root-edit"), None);
        let hide = item().unwrap();
        app.st().dms.clear();
        hear("CHANNEL_UPDATE", json!({ "id": "9" }));
        tools::run(&app, hide, &target).await;
        assert!(sent.lock().unwrap().is_empty());
        hear("CHANNEL_CREATE", json!({ "id": "9", "type": 1 }));
        assert!(tools::danger(hide) && hide.label().1 == "Suppress Embeds");
        assert!(sent.lock().unwrap().is_empty());
        assert!(matches!(tools::run(&app, hide, &target).await, Show::Nothing));
        assert_ne!(item(), Some(hide));
        hear("MESSAGE_UPDATE", json!({ "id": "1", "channel_id": "9", "embeds": [] }));
        let show = item().unwrap();
        assert!(!tools::danger(show) && show.label().1 == "Unsuppress Embeds");
        // A stale menu, a rate limit, a different account and a disabled plugin.
        tools::run(&app, hide, &target).await;
        assert!(matches!(tools::run(&app, show, &target).await, Show::Sorry(_)));
        app.st().me = "6".into();
        tools::run(&app, show, &target).await;
        app.st().me = "5".into();
        app.settings.write().unwrap().plugins.unsuppress_embeds = false;
        tools::run(&app, show, &target).await;
        assert_eq!(*sent.lock().unwrap(), [r#"PATCH /channels/9/messages/1 {"flags":4100}"#, r#"PATCH /channels/9/messages/1 {"flags":4096}"#]);
        assert_eq!(app.st().messages["1"].msg["flags"], 4100);
        hear("MESSAGE_UPDATE", json!({ "id": "1", "channel_id": "9", "flags": 0, "embeds": [{}] }));
        hear("MESSAGE_UPDATE", json!({ "id": "1", "channel_id": "9", "author": { "id": "5" }, "content": "edit" }));
        app.settings.write().unwrap().plugins.unsuppress_embeds = true;
        assert_eq!(item(), Some(hide));
        app.settings.write().unwrap().plugins.message_logger = false;
        hear("MESSAGE_DELETE_BULK", json!({ "channel_id": "9", "ids": ["1"] }));
        assert_eq!(item(), None);
        tools::run(&app, hide, &target).await;
        assert_eq!(sent.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn clicks_answer_and_delete_what_vencord_does() {
        let app = App::new(quiet()).unwrap();
        let asked = Arc::new(Mutex::new(vec![]));
        let log = asked.clone();
        *app.discord.lock().unwrap() = Some(Box::new(move |how, at| {
            log.lock().unwrap().push(format!("{how} {at}"));
            (204, Value::Null)
        }));
        {
            let mut st = app.st();
            st.me = "5".into();
            st.dms.insert("9".into());
            for (id, who, kind, flags, by) in
                [("1", "5", 0, 0, ""), ("2", "6", 19, 0, ""), ("3", "6", 6, 0, ""), ("4", "6", 20, 64, "5"), ("7", "6", 20, 0, "5"), ("8", "6", 20, 0, "6")]
            {
                st.cache_message(&json!({ "id": id, "channel_id": "9", "type": kind, "flags": flags, "author": { "id": who }, "interaction_metadata": { "authorizing_integration_owners": { "1": by } } }));
            }
        }
        assert_eq!(["1", "2", "3", "4", "7", "8"].map(|i| app.can_answer("9", i)), [true, true, false, false, true, true]);
        // The types and flags Discord has no button for: others' and your own.
        {
            let mut st = app.st();
            for i in 0..80 {
                for (at, who) in [(1000, "6"), (2000, "5")] {
                    st.cache_message(&json!({ "id": (at + i).to_string(), "channel_id": "9", "type": i, "author": { "id": who } }));
                }
            }
            st.cache_message(&json!({ "id": "3000", "channel_id": "9", "type": 0, "flags": 8192, "author": { "id": "5" } }));
            st.cache_message(&json!({ "id": "3001", "channel_id": "9", "type": 0, "flags": 8192, "author": { "id": "6" } }));
        }
        let of = |at: u64| (0..80).filter(|i| app.can_answer("9", &(at + i).to_string())).collect::<Vec<_>>();
        assert_eq!(of(1000), [0, 7, 19, 20, 23, 24, 25, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 45, 46, 69]);
        assert_eq!(of(2000), [0, 19, 20, 23, 26, 41, 45, 47]);
        assert_eq!(["3000", "3001"].map(|i| app.can_answer("9", i)), [false, true]);
        for i in ["1", "2", "7", "8"] {
            app.delete_message("9", i, false);
        }
        // Once is enough.
        assert!(app.delete_message("9", "7", false));
        // One that isn't known, and has no Edit button.
        assert!(!app.delete_message("9", "5000", false));
        // Requests keep a distance.
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if asked.lock().unwrap().len() > 1 {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut asked = asked.lock().unwrap().clone();
        asked.sort();
        assert_eq!(asked, ["DELETE /channels/9/messages/1", "DELETE /channels/9/messages/7"]);
        // Somewhere nothing is known about Discord decides. Once it said no, that's it.
        *app.discord.lock().unwrap() = Some(Box::new(|_, _| (403, json!({}))));
        assert!(app.delete_message("20", "21", false));
        for _ in 0..100 {
            if app.refused.lock().unwrap().contains("20") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!app.delete_message("20", "22", false));
    }
    use super::*;
    #[tokio::test]
    async fn authors_are_asked_about_once() {
        let app = App::new(quiet()).unwrap();
        app.st().me = "1".into();
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let log = seen.clone();
        *app.discord.lock().unwrap() = Some(Box::new(move |how, at| {
            log.lock().unwrap().push(format!("{how} {at}"));
            if at.contains("/profile") {
                return (200, json!({ "connected_accounts": [{ "type": "github", "name": "ann" }] }));
            }
            if at.ends_with("150745989836308480") {
                return (404, Value::Null);
            }
            (200, json!({ "id": at.rsplit('/').next(), "username": "ann", "avatar": null }))
        }));
        // Discord has told about this one already.
        app.st().note_user(&json!({ "id": "586808226058862623", "username": "uly", "avatar": null }));
        app.faces.lock().unwrap().extend((0..6).map(|n| (format!("https://cdn.discordapp.com/embed/avatars/{n}.png"), Some(crate::draw::Picture::blank()))));
        let wait = || async {
            let mut n = usize::MAX;
            loop {
                tokio::time::sleep(Duration::from_millis(700)).await;
                let l = seen.lock().unwrap().len();
                if l == n {
                    break;
                }
                n = l
            }
        };
        for all in [false, false, true, true] {
            app.meet(if all { &["Nuckyz"] } else { &["Cynosphere", "UlyssesZhan", "Nuckyz", "rini"] }, all, || {});
            if all {
                wait().await
            }
        }
        assert_eq!(
            *seen.lock().unwrap(),
            [
                "GET /users/150745989836308480",
                "GET /users/235834946571337729",
                "GET /users/235834946571337729/profile?with_mutual_guilds=false&with_mutual_friends_count=false"
            ]
        );
        let l = app.authors.lock().unwrap();
        let name = |a: &str| l[a].as_ref().unwrap().name.clone();
        assert_eq!((name("UlyssesZhan"), name("Cynosphere"), name("rini"), name("Nuckyz")), (Some("uly".into()), None, None, Some("ann".into())));
        assert_eq!(l["Nuckyz"].as_ref().unwrap().links.as_ref().unwrap().github.as_deref(), Some("ann"));
    }
    #[test]
    fn tracking_is_recognised_under_any_version() {
        for p in ["science", "metrics/v2", "metrics", "debug-logs/x"] {
            assert!(is_tracking(&p.split('/').collect::<Vec<_>>()), "{p}")
        }
        for p in ["users/@me", "channels/1/messages", "channels/1/science"] {
            assert!(!is_tracking(&p.split('/').collect::<Vec<_>>()), "{p}")
        }
    }
    #[test]
    fn another_account_keeps_the_channel_if_it_has_it() {
        let d = json!({ "private_channels": [{ "id": "7" }] });
        let mut st = State { me: "2".into(), ..Default::default() };
        for (c, g) in [("5", "9"), ("6", "9")] {
            st.channel_guild.insert(c.into(), g.into());
        }
        st.hidden.insert("6".into());
        let mut at = |was: &str, open: Option<&str>| {
            st.open = open.map(Into::into);
            kept(was, &d, &st).map(|(g, c)| format!("{g}/{c}"))
        };
        assert_eq!((at("1", Some("5")), at("1", Some("7"))), (Some("9/5".into()), Some("@me/7".into())));
        // The same account again, the first one, and channels it can't see.
        assert_eq!([at("2", Some("5")), at("", Some("5")), at("1", None), at("1", Some("6")), at("1", Some("8"))], [const { None }; 5]);
        assert_eq!(
            (channel_link("9", "5")[2].to_str(), channel_link("@me", "")[2].to_str()),
            (Some("discord://-/channels/9/5"), Some("discord://-/channels/@me"))
        );
        // In the favorites it goes back to those, with the channel if there is one.
        st.favorite = true;
        let mut at = |was: &str, open: Option<&str>| {
            st.open = open.map(Into::into);
            kept(was, &d, &st).map(|(g, c)| channel_link(&g, &c)[2].to_str().unwrap().rsplit_once("channels/").unwrap().1.to_string())
        };
        assert_eq!(["5", "7", "6", "8"].map(|c| at("1", Some(c)).unwrap()), ["@favorites/5", "@favorites/7", "@favorites", "@favorites"]);
        assert_eq!([at("2", Some("5")), at("", Some("5")), at("1", None)], [const { None }; 3]);
    }
    #[test]
    fn only_badge_events_pass() {
        let ev = |t: &str, p: Value| json!({ "type": t, "properties": p });
        let (game, sent) = (ev("launch_game", json!({})), ev("video_stream_ended", json!({ "context": "stream", "participant_type": "streamer" })));
        let b = json!({ "token": "t", "events": [ev("channel_opened", json!({})), game, sent, ev("video_stream_ended", json!({ "context": "stream", "participant_type": "receiver" })), ev("media_session_joined", json!({ "context": "default" }))] });
        let out: Value = serde_json::from_slice(&badge_events(b.to_string().as_bytes()).unwrap()).unwrap();
        assert_eq!(out, json!({ "token": "t", "events": [game, sent] }));
        assert!(badge_events(br#"{"events":[{"type":"channel_opened"}]}"#).is_none() && badge_events(b"\x1f\x8b").is_none());
    }
    fn req(method: &'static str, path: &str, body: Value) -> Arc<link::Request> {
        Arc::new(link::Request {
            method,
            url: format!("https://discord.com/api/v9{path}"),
            body: if body.is_null() { vec![] } else { body.to_string().into_bytes() },
        })
    }
    #[tokio::test]
    async fn no_channel_on_the_page_of_friends() {
        let app = App::new(quiet()).unwrap();
        {
            let mut st = app.st();
            st.channel_guild.insert("5".into(), "9".into());
            st.dms.insert("7".into());
        }
        let now = || {
            let st = app.st();
            (st.open.clone().unwrap_or_default(), st.screen.clone(), st.dm)
        };
        let is = |a: &str, b: &str, c| (a.to_string(), b.to_string(), c);
        app.note_open("5");
        assert_eq!(now(), is("5", "9", false));
        app.note_open("7");
        assert_eq!(now(), is("7", "", true));
        // The same channel in the favorites, and in its server again.
        for f in [true, false, true] {
            app.note_open_in("5", f);
            assert_eq!((now(), app.st().favorite), (is("5", "9", false), f))
        }
        app.note_home();
        assert_eq!((now(), app.st().favorite), (is("", "", false), false));
    }
    fn quiet() -> Settings {
        Settings {
            plugins: crate::settings::Plugins { keep_current_channel: false, fake_nitro: true, ..crate::settings::Settings::busy().plugins },
            ..crate::settings::Settings::busy()
        }
    }
    /// The client loads messages, then the mouse rests on one. Notes what's asked in Discord's name.
    #[tokio::test]
    async fn nothing_is_looked_up_before_the_mouse_rests_on_it() {
        use link::Side;
        const WHO: &str = "123456789012345678";
        const MISSING: &str = "223456789012345678";
        let m = |id: &str| json!({ "id": id, "channel_id": "9", "content": format!("<@{WHO}>"), "author": { "id": "2", "username": "bob" }, "mentions": [] });
        let app = App::new(quiet()).unwrap();
        app.st().me = "1".into();
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let log = seen.clone();
        *app.discord.lock().unwrap() = Some(Box::new(move |how, at| {
            log.lock().unwrap().push(format!("{how} {at}"));
            (200, if at.contains("around=") { json!([m(MISSING)]) } else { json!({ "id": WHO, "username": "ann" }) })
        }));
        let r = req("GET", "/channels/9/messages?limit=50", Value::Null);
        assert!(matches!(app.clone().request(r.clone()).await, Reply::Pass(true)));
        let mut a = m("5");
        a["type"] = 19.into();
        a["message_reference"] = json!({ "message_id": MISSING, "channel_id": "9" });
        app.clone().response(r, json!([a]).to_string().into_bytes()).await;
        let mut b = m("6");
        b["type"] = 0.into();
        dispatch(&app, &app.s(), json!({ "op": 0, "t": "MESSAGE_CREATE", "d": b }));
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(seen.lock().unwrap().is_empty());
        // Twice, as when the mouse comes back before there's an answer.
        for _ in 0..2 {
            for on in [On::Quote, On::Mention(0, 1)] {
                app.rest_on("9", "5", on)
            }
        }
        // One may be told before the other is done.
        let told = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(m) = app.told.lock().unwrap().iter().find(|m| !m["d"].list("mentions").is_empty()) {
                    break m.clone();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            (&told["t"], &told["s"], &told["d"]["mentions"][0]["username"], &told["d"]["referenced_message"]["id"]),
            (&json!("MESSAGE_UPDATE"), &Value::Null, &json!("ann"), &json!(MISSING))
        );
        for i in ["5", "6", "7"] {
            for on in [On::Quote, On::Mention(0, 1)] {
                app.rest_on("9", i, on)
            }
        }
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert_eq!(*seen.lock().unwrap(), [format!("GET /channels/9/messages?limit=1&around={MISSING}"), format!("GET /users/{WHO}")]);
    }
    /// The mouse goes over many mentions quickly: like in Vencord only the last few are looked up, the latest first.
    #[tokio::test]
    async fn only_the_last_few_mentions_wait() {
        let app = App::new(quiet()).unwrap();
        app.st().me = "1".into();
        let who = |i: usize| format!("12345678901234567{i}");
        for i in 0..9 {
            app.st().cache_message(&json!({ "id": i.to_string(), "type": 0, "channel_id": "9", "content": format!("<@{}>", who(i)), "author": { "id": "2", "username": "bob" }, "mentions": [] }))
        }
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let log = seen.clone();
        *app.discord.lock().unwrap() = Some(Box::new(move |_, at| {
            log.lock().unwrap().push(at.to_string());
            (404, Value::Null)
        }));
        for _ in 0..2 {
            for i in 0..9 {
                app.rest_on("9", &i.to_string(), On::Mention(0, 1))
            }
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
        let seen = seen.lock().unwrap();
        // The first may have gone out before the others came.
        let l = &seen[seen.len() - 5..];
        assert!(seen.len() <= 6 && l == [8, 7, 6, 5, 4].map(|i| format!("/users/{}", who(i))), "{seen:?}");
    }
    /// What still waits for its turn when the account changes isn't asked by the new one.
    #[tokio::test]
    async fn another_account_does_not_ask_for_the_one_before() {
        let app = App::new(quiet()).unwrap();
        app.st().me = "1".into();
        let n = Arc::new(AtomicUsize::new(0));
        let log = n.clone();
        *app.discord.lock().unwrap() = Some(Box::new(move |_, _| {
            log.fetch_add(1, Ordering::Relaxed);
            (200, json!({}))
        }));
        let l: Vec<_> = (0..3)
            .map(|i| {
                let app = app.clone();
                tokio::spawn(async move { app.ask(&format!("/users/{i}")).await })
            })
            .collect();
        tokio::time::sleep(Duration::from_millis(100)).await;
        app.st().me = "2".into();
        for (i, r) in l.into_iter().enumerate() {
            assert_eq!(r.await.unwrap().is_some(), i == 0)
        }
        assert_eq!(n.load(Ordering::Relaxed), 1);
        assert!(app.ask("/users/9").await.is_some());
    }
    #[test]
    fn requests_are_told_apart_by_path() {
        assert_eq!(parts("https://discord.com/api/v9/channels/9/messages?limit=50"), (vec!["channels", "9", "messages"], "limit=50"));
        assert_eq!(parts("https://discord.com/api/voice/regions"), (vec!["voice", "regions"], ""));
        assert_eq!(parts("https://discord.com/api/v10/science"), (vec!["science"], ""));
    }
    /// Only what a plugin is for differs from what the client does without cutecord.
    #[tokio::test]
    async fn dates_of_friend_requests_are_in_one_place() {
        let mut s = quiet();
        (s.plugins.sort_friend_requests, s.request_dates) = (true, true);
        let app = App::new(s.clone()).unwrap();
        *app.since.lock().unwrap() = since::Dates::new(1, 0);
        let behind = |id: u64| app.since.lock().unwrap().has(id);
        let hear = |t: &str, d: Value| {
            dispatch(&app, &s, json!({ "op": 0, "t": t, "s": 1, "d": d }));
            app.show_icons(&s)
        };
        let asks = |id: &str| json!({ "id": id, "type": 3, "since": "2024-05-01T10:00:00.000000+00:00", "user": { "id": id, "username": "a" } });
        // Without a place before the buttons they're behind the names.
        hear("RELATIONSHIP_ADD", asks("11"));
        assert!(behind(11));
        *app.icons.lock().unwrap() = Some(crate::cave::Table::dated(0));
        *app.started.write().unwrap() = Some(s.clone());
        hear("RELATIONSHIP_ADD", asks("11"));
        assert!(!behind(11) && app.st().requests.is_empty());
        // Neither with the option off when Discord started.
        *app.started.write().unwrap() = Some(quiet());
        hear("RELATIONSHIP_ADD", asks("12"));
        assert!(behind(12));
        // A friend now, or taken back.
        hear("RELATIONSHIP_ADD", json!({ "id": "12", "type": 1, "since": "2024-05-01T10:00:00.000000+00:00" }));
        assert!(!behind(12));
        hear("RELATIONSHIP_ADD", asks("12"));
        hear("RELATIONSHIP_REMOVE", json!({ "id": "12", "type": 3 }));
        assert!(!behind(12));
    }

    #[tokio::test]
    async fn forum_choices_stay_here_and_changes_are_reversible() {
        use link::Side;
        let mut s = quiet();
        s.plugins.override_forum_defaults = true;
        let app = App::new(s.clone()).unwrap();
        let raw = json!({ "id": "7", "name": "Forum", "type": 15, "default_forum_layout": 2, "default_sort_order": 1 });
        let guild = json!({ "id": "9", "version": 1, "channels": [raw], "properties": { "owner_id": "5" }, "roles": [{ "id": "9", "permissions": "1024" }] });
        let mine = json!({ "channel_id": "7", "forum_layout": 2, "forum_sort_order": 1 });
        let hear = |s: &Settings, t: &str, d: Value| dispatch(&app, s, json!({ "op": 0, "t": t, "d": d }))[0]["d"].clone();
        let ready =
            hear(&s, "READY", json!({ "user": { "id": "5" }, "guilds": [guild], "user_guild_settings": [{ "guild_id": "9", "channel_overrides": [mine] }] }));
        let choices = |c: &Value| (c["default_forum_layout"].as_u64(), c["default_sort_order"].as_u64());
        let list = (Some(1), Some(0));
        assert_eq!(choices(&ready["guilds"][0]["channels"][0]), list);
        assert_eq!(ready["user_guild_settings"][0]["channel_overrides"][0], mine);
        assert_eq!(app.st().guilds["9"].channels["7"], raw);
        let updates = |s: &Settings| {
            app.show_icons(s);
            std::mem::take(&mut *app.told.lock().unwrap())
        };
        assert!(updates(&s).is_empty());
        s.default_layout = 2;
        let changed = updates(&s);
        assert_eq!(changed.len(), 1);
        assert_eq!(choices(&changed[0]["d"]), (Some(2), Some(0)));
        assert!(updates(&s).is_empty());
        let mut latest = raw.clone();
        latest["guild_id"] = "9".into();
        latest["default_forum_layout"] = 1.into();
        for t in ["CHANNEL_CREATE", "CHANNEL_UPDATE"] {
            assert_eq!(choices(&hear(&s, t, latest.clone())), (Some(2), Some(0)))
        }
        let sync = json!({ "guild_id": "9", "channels": [latest], "integrity_check": true });
        assert_eq!(hear(&s, "CHANNEL_SYNC", sync.clone()), sync);
        assert_eq!(choices(&hear(&s, "CHANNEL_SYNC", json!({ "guild_id": "9", "channels": [latest] }))["channels"][0]), (Some(2), Some(0)));
        hear(&s, "CHANNEL_UNREAD_UPDATE", json!({ "guild_id": "9", "channel_unread_updates": [{ "id": "7", "last_message_id": "21" }] }));
        hear(&s, "CHANNEL_PINS_UPDATE", json!({ "guild_id": "9", "channel_id": "7", "last_pin_timestamp": "2026-01-03T00:00:00Z" }));
        s.plugins.override_forum_defaults = false;
        latest["last_message_id"] = "21".into();
        latest["last_pin_timestamp"] = "2026-01-03T00:00:00Z".into();
        assert_eq!(updates(&s)[0]["d"], latest);
        assert!(matches!(app.clone().request(req("PATCH", "/channels/7", json!({ "default_forum_layout": 2 }))).await, Reply::Pass(_)));
        s.plugins.override_forum_defaults = true;
        assert_eq!(choices(&updates(&s)[0]["d"]), (Some(2), Some(0)));
        // Only changes came through. Don't send back any channels from the older copy.
        let part = json!({ "id": "9", "data_mode": "partial", "partial_updates": { "channels": [raw] } });
        assert_eq!(choices(&hear(&s, "GUILD_CREATE", part)["partial_updates"]["channels"][0]), (Some(2), Some(0)));
        s.default_layout = 1;
        assert!(updates(&s).is_empty());
        let get = |at: &[&str], data| api_response(&app, &s, "GET", at, "", data).unwrap();
        assert_eq!(choices(&get(&["channels", "7"], raw.clone())), list);
        assert_eq!(choices(&get(&["guilds", "9", "channels"], json!([raw]))[0]), list);
    }

    #[tokio::test]
    async fn one_click_on_a_voice_icon_opens_and_two_join() {
        let app = App::new(quiet()).unwrap();
        // Nothing can be started from there.
        *app.root.write().unwrap() = "Z:\\there is no such folder".into();
        let mut g = crate::state::Guild { owner_id: "5".into(), knows_me: true, ..Default::default() };
        g.roles.insert("9".into(), json!({ "permissions": "1049600" }));
        for c in ["7", "8"] {
            g.channels.insert(c.into(), json!({ "id": c, "type": 2, "name": format!("Room {c}"), "permission_overwrites": if c == "8" { json!([{ "id": "9", "type": 0, "allow": "0", "deny": "1048576" }]) } else { json!([]) } }));
        }
        {
            let mut st = app.st();
            st.guilds.insert("9".into(), g);
            for c in ["7", "8"] {
                st.channel_guild.insert(c.into(), "9".into());
            }
            for (u, c) in [("2", "7"), ("3", "8")] {
                st.note_voice(&json!({ "user_id": u, "channel_id": c }))
            }
        }
        let (double, joining) = (Duration::from_millis(500), || app.joining.lock().unwrap().as_ref().map(|j| j.0.clone()));
        assert!(app.clicked_voice(4, double).is_none() && app.clicked.lock().unwrap().is_none());
        // Somebody else's icon starts anew.
        assert!(app.clicked_voice(3, double).is_none() && app.clicked_voice(2, double).is_none() && joining().is_none());
        assert!(app.clicked_voice(2, double).is_none() && joining().as_deref() == Some("Room 7") && app.clicked.lock().unwrap().is_none());
        // Already there.
        app.st().note_voice(&json!({ "user_id": "5", "channel_id": "7" }));
        app.st().me = "5".into();
        assert!(app.clicked_voice(2, double).is_none() && app.clicked_voice(2, double).is_none() && joining().is_none());
        app.st().note_voice(&json!({ "user_id": "5", "channel_id": null }));
        app.st().me.clear();
        // A third click is a first one again, and one too late as well.
        assert!(app.clicked_voice(2, double).is_none() && joining().is_none());
        assert!(app.clicked_voice(2, Duration::ZERO).is_none() && joining().is_none());
        // Where you can't connect.
        assert!(app.clicked_voice(3, double).is_none());
        assert!(app.clicked_voice(3, double) == Some("You cannot join the user's Voice Channel") && joining().is_none());
    }
    #[tokio::test]
    async fn silent_messages_only_change_a_new_send_once() {
        use link::Side;
        let app = App::new(Settings::default()).unwrap();
        let ask = |m, p: &str, b| app.clone().request(req(m, p, b));
        let msg = json!({"content":"test","flags":4,"nonce":"1"});
        let send = || ask("POST", "/channels/9/messages", msg.clone());
        app.note_open("9");
        app.toggle_silent_message();
        assert!(matches!(send().await, Reply::Pass(_)));
        app.settings.write().unwrap().plugins.silent_message_toggle = true;
        let s = app.s();
        assert!(s.silent_message_auto_disable && !s.silent_message_persist && s.silent_message_button);
        app.toggle_silent_message();
        for (m, p) in [("PATCH", "/channels/9/messages/1"), ("POST", "/channels/9/typing"), ("POST", "/channels/9/attachments")] {
            assert!(matches!(ask(m, p, msg.clone()).await, Reply::Pass(_)));
        }
        // None of these are from the text field.
        for b in [json!({"message_reference":{"type":1,"message_id":"3"}}), json!({"poll":{"answers":[]}}), json!({"flags":8192})] {
            assert!(matches!(ask("POST", "/channels/9/messages", b).await, Reply::Pass(_)));
        }
        let (a, b) = tokio::join!(send(), ask("POST", "/channels/9/messages", json!({"content":"test","flags":4,"nonce":"2"})));
        let changed = match (a, b) {
            (Reply::Change(b, true), Reply::Pass(_)) | (Reply::Pass(_), Reply::Change(b, true)) => b,
            _ => panic!("expected one silent send"),
        };
        let changed: Value = serde_json::from_slice(&changed).unwrap();
        assert_eq!(changed["flags"], 4100);
        // Sent again after a failure it's still silent, and the button stays off or on.
        for on in [false, true] {
            assert_eq!(app.st().silent_message, on);
            let r = ask("POST", "/channels/9/messages", json!({"content":"test","flags":4,"nonce":changed["nonce"]})).await;
            let Reply::Change(b, true) = r else { panic!() };
            assert_eq!(serde_json::from_slice::<Value>(&b).unwrap(), changed);
            app.toggle_silent_message();
        }
        assert!(!app.st().silent_message);
        // With another channel open, only a thread's text field can be on screen.
        app.st().dms.insert("8".into());
        for (ch, seen, silent) in [("8", true, false), ("8", false, true), ("7", true, true)] {
            app.st().silent_message = true;
            let mut b = json!({"content":"a"});
            app.silence(&mut b, ch, seen, &s);
            assert_eq!((b["flags"] == 4096, app.st().silent_message), (silent, !silent), "{ch}");
        }
        app.st().silent_message = false;
        app.toggle_silent_message();
        assert!(matches!(ask("POST", "/channels/9/messages", json!({"content":"a","flags":4096})).await, Reply::Pass(_)));
        assert!(!app.st().silent_message);
        assert!(app.told.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn silent_toggle_follows_the_channel_and_the_button() {
        use link::Side;
        let mut s = Settings::default();
        s.plugins.silent_message_toggle = true;
        let app = App::new(s).unwrap();
        app.note_open("8");
        app.toggle_silent_message();
        app.note_open("8");
        assert!(app.st().silent_message);
        app.note_open("9");
        assert!(!app.st().silent_message);
        app.toggle_silent_message();
        app.note_home();
        assert!(!app.st().silent_message);
        {
            let mut s = app.settings.write().unwrap();
            s.silent_message_persist = true;
            s.silent_message_auto_disable = false;
        }
        app.note_open("8");
        app.toggle_silent_message();
        app.note_open("9");
        for _ in 0..2 {
            let r = app.clone().request(req("POST", "/channels/9/messages", json!({"attachments":[{"id":"1"}]}))).await;
            let Reply::Change(b, true) = r else { panic!() };
            assert_eq!(serde_json::from_slice::<Value>(&b).unwrap(), json!({"attachments":[{"id":"1"}],"flags":4096}));
        }
        assert!(app.st().silent_message);
        app.settings.write().unwrap().silent_message_button = false;
        app.style_chat_bar();
        app.toggle_silent_message();
        assert!(!app.st().silent_message);
    }

    #[tokio::test]
    async fn only_new_messages_with_text_are_translated() {
        use link::Side;
        let mut s = Settings::default();
        s.plugins.translate = true;
        // Fails before anything is asked, so the message goes out as it is.
        s.translate_service = "kagi".into();
        let app = App::new(s).unwrap();
        for on in [false, true] {
            app.settings.write().unwrap().auto_translate = on;
            for (method, path, text) in [
                ("POST", "/channels/9/messages", "test"),
                ("POST", "/channels/9/messages", ""),
                ("PATCH", "/channels/9/messages/5", "test"),
                ("DELETE", "/channels/9/messages/5", ""),
            ] {
                let body = if method == "DELETE" { Value::Null } else { json!({ "content": text }) };
                assert!(matches!(app.clone().request(req(method, path, body)).await, Reply::Pass(_)));
                assert_eq!(app.auto_translated.lock().unwrap().take().is_some(), on && method == "POST" && !text.is_empty());
            }
        }
        assert!(app.told.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn requests_stay_the_clients_own() {
        use link::Side;
        let app = App::new(quiet()).unwrap();
        let ask = |m, p: &str, b| app.clone().request(req(m, p, b));
        let same = |r: Reply| matches!(r, Reply::Pass(_));
        // The small plugins are off unless somebody wants them.
        {
            let mut s = app.settings.write().unwrap();
            (s.plugins.silent_typing, s.plugins.anonymise_file_names, s.plugins.clear_urls) = (true, true, true);
            s.silent_typing_except = vec!["8".into()];
        }
        assert!(
            matches!(ask("POST", "/channels/9/typing", Value::Null).await, Reply::Local(204, _)) && same(ask("POST", "/channels/8/typing", Value::Null).await)
        );
        match ask("POST", "/channels/9/attachments", json!({ "files": [{ "id": "1", "filename": "my face.png", "file_size": 5 }] })).await {
            Reply::Change(b, _) => {
                let b = String::from_utf8(b).unwrap();
                assert!(!b.contains("face") && b.contains(".png\""), "{b}")
            }
            _ => panic!(),
        }
        match ask("PATCH", "/channels/9/messages/5", json!({ "content": "https://example.com/?utm_source=a&b=1" })).await {
            Reply::Change(b, _) => assert_eq!(b, br#"{"content":"https://example.com/?b=1"}"#),
            _ => panic!(),
        }
        {
            let mut s = app.settings.write().unwrap();
            (s.plugins.silent_typing, s.plugins.anonymise_file_names, s.plugins.clear_urls) = (false, false, false);
        }
        for (m, p, b) in [
            ("GET", "/users/@me/settings-proto/1", Value::Null),
            ("POST", "/channels/9/messages", json!({ "content": "hi", "nonce": "1", "tts": false })),
            ("DELETE", "/channels/9/messages/5", Value::Null),
            ("POST", "/channels/9/typing", Value::Null),
            ("PATCH", "/guilds/3/members/4", json!({ "nick": "x" })),
            ("PUT", "/channels/9/messages/5/reactions/a/@me", Value::Null),
        ] {
            assert!(same(ask(m, p, b).await), "{m} {p}");
        }
        // A body that isn't JSON.
        assert!(same(
            app.clone()
                .request(Arc::new(link::Request { method: "POST", url: "https://discord.com/api/v9/channels/9/messages".into(), body: vec![0x1f, 0x8b] }))
                .await
        ));
        // NoTrack.
        assert!(matches!(ask("POST", "/science", json!({ "events": [{ "type": "channel_opened" }] })).await, Reply::Local(204, _)));
        app.settings.write().unwrap().disable_analytics = false;
        assert!(same(ask("POST", "/science", json!({ "events": [{ "type": "channel_opened" }] })).await));
        assert!(matches!(ask("POST", "/metrics/v2", json!({ "metrics": [] })).await, Reply::Local(204, _)));
        app.settings.write().unwrap().disable_analytics = true;
        app.settings.write().unwrap().plugins.no_track = false;
        assert!(same(ask("POST", "/science", json!({ "events": [{ "type": "channel_opened" }] })).await));
        // An emoji its server lost isn't one to react with.
        app.st().note_emojis(
            &[json!({ "id": "11111111111111111", "name": "aA", "available": false }), json!({ "id": "11111111111111112", "name": "b", "available": true })],
            "3",
        );
        let react = |e: &'static str| {
            let app = app.clone();
            async move { matches!(app.request(req("PUT", &format!("/channels/9/messages/5/reactions/{e}/@me"), Value::Null)).await, Reply::Local(400, _)) }
        };
        assert_eq!(
            [
                react("aA:11111111111111111").await,
                react("aA%3A11111111111111111").await,
                react("aA%3a11111111111111111").await,
                react("b:11111111111111112").await,
                react("%F0%9F%98%80").await
            ],
            [false; 5]
        );
        app.st().cache_message(&json!({ "id": "5", "channel_id": "9", "content": "hey", "author": { "id": "2", "username": "bob" } }));
        assert_eq!(
            [
                react("aA:11111111111111111").await,
                react("aA%3A11111111111111111").await,
                react("aA%3a11111111111111111").await,
                react("b:11111111111111112").await,
                react("%F0%9F%98%80").await
            ],
            [true, true, true, false, false]
        );
        app.st().react(&json!({ "message_id": "5", "emoji": { "id": "11111111111111111", "name": "aA" } }), 1);
        assert!(!react("aA:11111111111111111").await);
        // What only exists here never reaches Discord.
        app.settings.write().unwrap().plugins.show_hidden_channels = true;
        app.st().hidden.insert("7".into());
        assert!(matches!(ask("GET", "/channels/7/messages?limit=50", Value::Null).await, Reply::Local(200, b) if b.starts_with(b"[")));
        assert!(matches!(ask("POST", "/channels/7/typing", Value::Null).await, Reply::Local(204, _)));
        // Nor does anything about a channel this account can't see, with the plugin or without. Before the login it goes by the last time.
        app.st().early.insert("8".into());
        for on in [false, true] {
            app.settings.write().unwrap().plugins.show_hidden_channels = on;
            for c in ["7", "8"] {
                for p in ["messages?limit=50", "messages/pins", "threads/archived/public", "users/7/x"] {
                    assert!(matches!(ask("GET", &format!("/channels/{c}/{p}"), Value::Null).await, Reply::Local(200, b) if b == b"[]"), "{c} {p}")
                }
                for (m, p) in [("POST", "typing"), ("POST", "messages/5/ack"), ("PUT", "messages/5/reactions/a/@me")] {
                    assert!(matches!(ask(m, &format!("/channels/{c}/{p}"), json!({})).await, Reply::Local(204, _)), "{c} {p}")
                }
                let l = app
                    .outgoing(json!({ "op": 37, "d": { "subscriptions": { "3": { "typing": true, "channels": { c: [[0, 99]] } } } } }).to_string().as_bytes())
                    .unwrap();
                assert_eq!(serde_json::from_str::<Value>(&l).unwrap()["d"]["subscriptions"], json!({ "3": { "typing": true } }));
                // It has to fit in the place of what the client said.
                let was = json!({ "op": 37, "d": { "subscriptions": { "3": { "channels": { c: [[0, 99]] } } } } }).to_string();
                let l = app.outgoing(was.as_bytes()).unwrap();
                assert!(l.len() <= was.len() && l.contains(r#"{"3":{"typing":true}}"#), "{l}");
                // A server or role with the same id isn't the channel.
                for p in [format!("/guilds/{c}/members/4"), format!("/channels/9/permissions/{c}")] {
                    assert!(same(ask("PATCH", &p, json!({ "nick": "x" })).await), "{p}")
                }
            }
            let read = |l: &[&str]| json!({ "read_states": l.iter().map(|c| json!({ "channel_id": c, "message_id": "1", "read_state_type": 0 })).collect::<Vec<_>>() });
            assert!(
                matches!(ask("POST", "/read-states/ack-bulk", read(&["6", "7", "8"])).await, Reply::Change(b, _) if serde_json::from_slice::<Value>(&b).unwrap() == read(&["6"]))
            );
            assert!(same(ask("POST", "/read-states/ack-bulk", read(&["6"])).await));
        }
        app.st().cache_message(&json!({ "id": "5", "channel_id": "9", "content": "hey", "author": { "id": "2", "username": "bob" } }));
        dispatch(&app, &app.s(), json!({ "op": 0, "t": "MESSAGE_DELETE", "d": { "id": "5", "channel_id": "9" } }));
        assert!(matches!(ask("DELETE", "/channels/9/messages/5", Value::Null).await, Reply::Local(204, _)));
        assert_eq!(app.told.lock().unwrap().last().unwrap()["t"], "MESSAGE_DELETE");
    }
    #[tokio::test]
    async fn gradients_are_only_for_this_client() {
        use link::Side;
        // Chosen before, so that nothing has to be saved.
        let g = gradient::Gradient { preset: 300, theme: 2 };
        let app = App::new(Settings { gradient: Some(g), ..quiet() }).unwrap();
        let (with, without) = ("agsQAQgCGgUSAwisAg==", "agQQAQgC");
        let sent = || async {
            match app.clone().request(req("PATCH", "/users/@me/settings-proto/1", json!({ "settings": with }))).await {
                Reply::Change(b, _) => serde_json::from_slice::<Value>(&b).unwrap()["settings"].clone(),
                _ => json!(with),
            }
        };
        // With Nitro it's Discord's.
        app.st().premium = 2;
        assert_eq!((sent().await, app.s().gradient), (json!(with), Some(g)));
        app.st().premium = 0;
        assert_eq!((sent().await, app.s().gradient), (json!(without), Some(g)));
        let said = app
            .clone()
            .response(req("PATCH", "/users/@me/settings-proto/1", Value::Null), json!({ "settings": without }).to_string().into_bytes())
            .await
            .unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&said).unwrap()["settings"], with);
        // Those of another kind have something else there.
        assert!(app
            .clone()
            .response(req("PATCH", "/users/@me/settings-proto/2", Value::Null), json!({ "settings": without }).to_string().into_bytes())
            .await
            .is_none());
        let event = |kind: u64| {
            dispatch(
                &app,
                &app.s(),
                json!({ "op": 0, "t": "USER_SETTINGS_PROTO_UPDATE", "d": { "partial": true, "settings": { "type": kind, "proto": without } } }),
            )[0]["d"]["settings"]["proto"]
                .clone()
        };
        assert_eq!((event(1), event(2)), (json!(with), json!(without)));
        let r = dispatch(
            &app,
            &app.s(),
            json!({ "op": 0, "t": "READY", "d": { "user": { "id": "1", "username": "me", "premium_type": 0 }, "user_settings_proto": without } }),
        );
        assert_eq!(r[0]["d"]["user_settings_proto"], with);
    }
    /// Stands in for where stickers come from and where files go: notes what it's asked, and what came with it.
    async fn host(sticker: Vec<u8>, put: Arc<AtomicU32>) -> (String, Arc<Mutex<Vec<(String, Vec<u8>)>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (at, seen) = (format!("http://{}", l.local_addr().unwrap()), Arc::new(Mutex::new(vec![])));
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let (mut c, _) = l.accept().await.unwrap();
                let mut b = vec![];
                let (head, body) = loop {
                    if c.read_buf(&mut b).await.unwrap() == 0 {
                        break Default::default();
                    }
                    let Some(n) = b.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                    let head = String::from_utf8_lossy(&b[..n]).to_lowercase();
                    let len: usize = head.split("content-length: ").nth(1).map_or(0, |l| l.lines().next().unwrap().parse().unwrap());
                    if b.len() >= n + 4 + len {
                        break (head, b[n + 4..].to_vec());
                    }
                };
                let (code, say) = if head.starts_with("get /stickers/2.png") {
                    (200, &sticker[..])
                } else if head.starts_with("put ") {
                    (put.load(Ordering::Relaxed), &b""[..])
                } else {
                    (404, &b""[..])
                };
                log.lock().unwrap().push((head, body));
                c.write_all(&[format!("HTTP/1.1 {code} x\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", say.len()).as_bytes(), say].concat())
                    .await
                    .unwrap();
            }
        });
        (at, seen)
    }
    /// Everything that's asked for one message with an animated sticker, and that nothing is asked again.
    #[tokio::test]
    async fn an_animated_sticker_is_uploaded_once() {
        use link::Side;
        let png = crate::gif::tests::sticker(1, 1, &[([0, 0, 1, 1], [1, 10], 0, 0, &[[255, 0, 0, 255]]), ([0, 0, 1, 1], [1, 10], 0, 0, &[[0, 0, 255, 255]])]);
        let put = Arc::new(AtomicU32::new(200));
        let (at, files) = host(png.clone(), put.clone()).await;
        let mut app = App::new(quiet()).unwrap();
        Arc::get_mut(&mut app).unwrap().media = at.clone();
        let asked: Arc<Mutex<Vec<String>>> = Default::default();
        let says = Arc::new(AtomicU32::new(200));
        let (log, code, to) = (asked.clone(), says.clone(), at.clone());
        *app.discord.lock().unwrap() = Some(Box::new(move |how, what| {
            log.lock().unwrap().push(format!("{how} {what}"));
            (
                code.load(Ordering::Relaxed) as u16,
                json!({ "attachments": [{ "id": 0, "upload_url": format!("{to}/here?key=1"), "upload_filename": "u-1/2.gif" }] }),
            )
        }));
        {
            let mut st = app.st();
            st.me = "1".into();
            let mut g = crate::state::Guild { owner_id: "5".into(), ..Default::default() };
            g.roles.insert("9".into(), json!({ "permissions": "52224" }));
            for (c, deny) in [("7", "0"), ("8", "32768")] {
                g.channels.insert(c.into(), json!({ "id": c, "permission_overwrites": [{ "id": "9", "type": 0, "allow": "0", "deny": deny }] }));
                st.channel_guild.insert(c.into(), "9".into());
            }
            st.guilds.insert("9".into(), g);
            for i in ["2", "3"] {
                st.note_sticker(&json!({ "id": i, "name": "x", "format_type": 2 }), "other")
            }
        }
        let send = |ch: &str, body: Value| {
            let r = app.clone().request(req("POST", &format!("/channels/{ch}/messages"), body));
            async {
                match r.await {
                    Reply::Change(b, true) => Ok(serde_json::from_slice::<Value>(&b).unwrap()),
                    Reply::Local(c, _) => Err(c),
                    _ => panic!(),
                }
            }
        };
        let took = || (std::mem::take(&mut *asked.lock().unwrap()), std::mem::take(&mut *files.lock().unwrap()));
        let with = |sticker: &str, nonce: &str| json!({ "content": "", "nonce": nonce, "sticker_ids": [sticker] });

        let sent = json!({ "content": "", "nonce": "1", "attachments": [{ "id": "0", "filename": "2.gif", "uploaded_filename": "u-1/2.gif" }] });
        assert_eq!(send("7", with("2", "1")).await, Ok(sent.clone()));
        let gif = crate::gif::from_sticker(&png, 160).unwrap();
        let (a, f) = took();
        assert_eq!(a, [format!("POST /channels/7/attachments {}", json!({ "files": [{ "id": "0", "filename": "2.gif", "file_size": gif.len() }] }))]);
        assert_eq!(f.iter().map(|f| f.0.lines().next().unwrap()).collect::<Vec<_>>(), ["get /stickers/2.png?size=160 http/1.1", "put /here?key=1 http/1.1"]);
        assert!(
            f[1].0.contains("content-type: application/octet-stream")
                && f[1].1 == gif
                && !f.iter().any(|f| f.0.contains("authorization") || f.0.contains("cookie"))
        );
        // The client sends the same message again: the file is there. Another message has another one.
        assert_eq!((send("7", with("2", "1")).await, took()), (Ok(sent), (vec![], vec![])));
        assert!(send("7", with("2", "2")).await.is_ok() && took().1.len() == 2);

        // Where files aren't allowed, or with ten already, nothing is asked at all.
        assert_eq!((send("8", with("2", "3")).await, took()), (Err(403), (vec![], vec![])));
        let mut full = with("2", "4");
        full["attachments"] = (0..10).map(|i| json!({ "id": i.to_string(), "filename": "a", "uploaded_filename": "a" })).collect();
        assert_eq!((send("7", full.clone()).await, took()), (Err(400), (vec![], vec![])));
        full["attachments"].as_array_mut().unwrap().pop();
        assert_eq!(send("7", full).await.unwrap()["attachments"][9]["id"], "9");
        took();

        // Whatever fails, the message isn't sent, and nothing is tried twice.
        let n = |(a, f): (Vec<String>, Vec<(String, Vec<u8>)>)| (a.len(), f.len());
        assert_eq!((send("7", with("3", "5")).await, n(took())), (Err(400), (0, 1)));
        for (code, err) in [(500, 400), (403, 403), (413, 413)] {
            says.store(code, Ordering::Relaxed);
            assert_eq!((send("7", with("2", "6")).await, n(took())), (Err(err), (1, 1)), "{code}")
        }
        says.store(200, Ordering::Relaxed);
        put.store(500, Ordering::Relaxed);
        assert_eq!((send("7", with("2", "7")).await, n(took())), (Err(400), (1, 2)));
        // Without the option, or when the account may send it, it's Discord's.
        app.settings.write().unwrap().fake_nitro_stickers = false;
        assert!(matches!(app.clone().request(req("POST", "/channels/7/messages", with("2", "8"))).await, Reply::Pass(true)));
        app.settings.write().unwrap().fake_nitro_stickers = true;
        app.st().stickers.get_mut("2").unwrap().guild = "9".into();
        assert!(matches!(app.clone().request(req("POST", "/channels/7/messages", with("2", "9"))).await, Reply::Pass(true)) && n(took()) == (0, 0));
    }
    #[tokio::test]
    async fn messages_only_change_when_a_plugin_changes_them() {
        use link::Side;
        let app = App::new(quiet()).unwrap();
        for v in [
            json!({ "op": 11 }),
            json!({ "op": 10, "d": { "heartbeat_interval": 41250 } }),
            json!({ "op": 0, "s": 5, "t": "SOMETHING_NEW", "d": { "a": [1, 2.5, "x"] } }),
        ] {
            assert_eq!(app.incoming(v.to_string().as_bytes()), None, "{v}")
        }
        assert!(app.incoming(b"not json").is_none() && app.outgoing(b"not json").is_none() && app.outgoing(br#"{"op":1,"d":5}"#).is_none());
        // An answer to cutecord's own question reaches both.
        let (tx, mut rx) = unbounded_channel();
        app.asked.lock().unwrap().push(("3".into(), ["77".into(), "78".into()].into(), tx));
        let answer = |g: &str, no: &str| json!({ "op": 0, "s": 6, "t": "GUILD_MEMBERS_CHUNK", "d": { "guild_id": g, "members": [], "not_found": [no, "78"], "chunk_index": 0, "chunk_count": 1 } });
        let chunk = answer("3", "77");
        // The client's own questions are about others.
        for v in [&answer("4", "77"), &answer("3", "79"), &chunk] {
            assert_eq!(app.incoming(v.to_string().as_bytes()), None)
        }
        assert_eq!(rx.try_recv().unwrap(), chunk["d"]);
        assert!(rx.try_recv().is_err());
        // The login goes out the way Discord wrote it.
        assert!(app
            .outgoing(
                json!({ "op": 2, "d": { "token": "t", "properties": { "a": 1 }, "client_state": { "guild_versions": { "3": 1 } } } }).to_string().as_bytes()
            )
            .is_none());
    }
    #[tokio::test]
    async fn an_account_without_nitro_looks_like_it_has_it() {
        let app = App::new(quiet()).unwrap();
        app.settings.write().unwrap().plugins.experiments = false;
        let list = |mask: &str| json!({ "active_perks_bitmask": mask, "config_by_perk": {}, "rules_version": 1 });
        let user = |kind: u64, perks: Value| json!({ "id": "1", "username": "me", "premium_type": kind, "perks": perks });
        let fake = json!({ "id": "1", "username": "me", "premium_type": 2 });
        let ready = |u: Value| dispatch(&app, &app.s(), json!({ "op": 0, "t": "READY", "d": { "user": u } }))[0]["d"]["user"].clone();
        let update = |u: Value| dispatch(&app, &app.s(), json!({ "op": 0, "t": "USER_UPDATE", "d": u }))[0]["d"].clone();
        let answer = |u: Value| api_response(&app, &app.s(), "PATCH", &["users", "@me"], "", u).unwrap();
        // Before the login it isn't known whose account it is.
        assert_eq!(answer(user(0, list("0"))), user(0, list("0")));
        for f in [&ready as &dyn Fn(Value) -> Value, &update, &answer] {
            assert_eq!((f(user(0, list("0"))), app.st().premium), (fake.clone(), 0));
            assert_eq!(f(user(0, Value::Null)), fake);
            // Those that pay keep what they have.
            for kind in 1..4 {
                assert_eq!((f(user(kind, list("134217728"))), app.st().premium), (user(kind, list("134217728")), kind))
            }
        }
        // Someone else's account is left alone, and so is one's own without the plugin.
        ready(user(0, Value::Null));
        let other = json!({ "id": "2", "premium_type": 0, "perks": list("0") });
        assert_eq!((answer(other.clone()), update(other.clone())), (other.clone(), other));
        app.settings.write().unwrap().plugins.fake_nitro = false;
        assert_eq!((ready(user(0, list("0"))), answer(user(0, list("0")))), (user(0, list("0")), user(0, list("0"))));
    }
    #[tokio::test]
    async fn voice_channels_that_can_be_joined_are_joined_with_a_click() {
        const V: &str = "175928847299117201";
        let ow = |id: &str, allow: u64, deny: u64| json!({ "id": id, "type": 0, "allow": allow.to_string(), "deny": deny.to_string() });
        // Everybody sees it, only role 8 may join.
        let channel = json!({ "id": V, "guild_id": "50", "type": 2, "name": "v", "permission_overwrites": [ow("50", 1 << 10, 1 << 20), ow("8", 1 << 20, 0)] });
        let server = json!({ "id": "50", "version": 1, "data_mode": "full", "properties": { "name": "S", "owner_id": "2" }, "roles": [{ "id": "50", "permissions": "1049600" }, { "id": "8", "permissions": "0" }], "channels": [channel], "threads": [] });
        let new = || {
            let app = App::new(Settings {
                plugins: crate::settings::Plugins { show_hidden_channels: true, ..crate::settings::Settings::busy().plugins },
                ..crate::settings::Settings::busy()
            })
            .unwrap();
            *app.icons.lock().unwrap() = Some(crate::cave::Table::locks(vec![0u8; crate::cave::LEN].leak().as_ptr() as usize));
            app
        };
        let hear = |app: &Shared, t: &str, d: Value| {
            let s = app.s();
            dispatch(app, &s, json!({ "op": 0, "s": 1, "t": t, "d": d }));
            app.show_icons(&s);
        };
        let ready = |app: &Shared, me: &str, members: Value| {
            hear(app, "READY", json!({ "user": { "id": me, "username": "x" }, "guilds": [server], "merged_members": [members] }))
        };
        let is = |me: &str, roles: Value| json!([{ "user_id": me, "roles": roles }]);
        let opens = |app: &Shared| app.icons.lock().unwrap().as_ref().unwrap().opens(V.parse().unwrap());
        // It couldn't be joined the last time, and can be now.
        let app = new();
        let (was, s) = (format!("{V} 0 1\n"), app.s());
        for (id, i) in channels::first(&was, &s) {
            app.icons.lock().unwrap().as_mut().unwrap().set(id.parse().unwrap(), &i, None, 0);
            app.st().marked.insert(id);
        }
        assert!(opens(&app));
        ready(&app, "1", is("1", json!(["8"])));
        assert!(!opens(&app));
        // Another account, or the same one with another role.
        ready(&app, "3", is("3", json!([])));
        assert!(opens(&app));
        ready(&app, "1", is("1", json!(["8"])));
        assert!(!opens(&app));
        hear(&app, "GUILD_MEMBER_UPDATE", json!({ "guild_id": "50", "user": { "id": "1" }, "nick": "a" }));
        assert!(!opens(&app));
        hear(&app, "GUILD_MEMBER_UPDATE", json!({ "guild_id": "50", "user": { "id": "1" }, "roles": [] }));
        assert!(opens(&app));
        hear(&app, "GUILD_UPDATE", json!({ "id": "50", "guild_id": "50", "owner_id": "1", "roles": null }));
        assert!(!opens(&app));
        // Which roles the account has isn't known.
        let app = new();
        ready(&app, "1", json!([]));
        assert!(!opens(&app) && !app.st().hidden.contains(V));
    }
    #[tokio::test]
    async fn your_own_delete_is_logged_once_and_clearing_it_is_local() {
        use link::Side;
        let app = App::new(quiet()).unwrap();
        app.st().me = "5".into();
        let s = app.s();
        let m = json!({ "id": "1", "channel_id": "9", "content": "test", "author": { "id": "5" } });
        dispatch(&app, &s, json!({ "op": 0, "t": "MESSAGE_CREATE", "d": m }));
        let reply = json!({ "id": "2", "channel_id": "9", "type": 19, "content": "reply", "author": { "id": "7" }, "message_reference": { "message_id": "1" }, "referenced_message": m });
        dispatch(&app, &s, json!({ "op": 0, "t": "MESSAGE_CREATE", "d": reply }));
        let delete = req("DELETE", "/channels/9/messages/1", Value::Null);
        assert!(matches!(app.clone().request(delete.clone()).await, Reply::Pass(true)));
        assert!(app.clone().response(delete.clone(), vec![]).await.is_none());
        // Nothing is logged before Discord says that it's gone.
        assert!(app.st().deleted.is_empty() && app.told.lock().unwrap().is_empty());

        let gone = json!({ "op": 0, "s": 4, "t": "MESSAGE_DELETE", "d": { "id": "1", "channel_id": "9" } });
        let r = dispatch(&app, &s, gone.clone());
        assert!(r.len() == 1 && r[0]["t"] == "MESSAGE_UPDATE" && r[0]["s"] == 4);
        assert!(r[0]["d"].s("content").unwrap().starts_with("test\n-# deleted <t:"));
        // Told again, it keeps its time and is there once.
        app.st().deleted.insert("1".into(), 10);
        assert_eq!(dispatch(&app, &s, gone.clone())[0]["t"], "MESSAGE_UPDATE");
        assert_eq!(app.st().deleted_by_channel["9"], ["1"]);
        assert_eq!(app.st().deleted["1"], 10);
        assert_eq!(app.st().messages["1"].msg, m);
        let page = || api_response(&app, &s, "GET", &["channels", "9", "messages"], "", json!([])).unwrap();
        assert_eq!(page().as_array().unwrap().len(), 1);

        // Neither loading the channel again nor a late deletion brings a cleared one back.
        assert!(matches!(app.clone().request(delete).await, Reply::Local(204, _)));
        let told = std::mem::take(&mut *app.told.lock().unwrap());
        assert_eq!(told[0]["t"], "MESSAGE_DELETE");
        assert_eq!(told[1]["d"]["referenced_message"]["content"], "test");
        assert!(!app.st().messages.contains_key("1"));
        assert_eq!(dispatch(&app, &s, gone)[0]["t"], "MESSAGE_DELETE");
        assert_eq!(page(), json!([]));
    }

    #[tokio::test]
    async fn ignored_servers_count_without_knowing_the_channel() {
        for (case, logs) in
            [("other", true), ("off", false), ("ignore", false), ("no deletes", false), ("ephemeral", false), ("cached guild", false), ("event guild", false)]
        {
            let mut s = quiet();
            s.plugins.message_logger = case != "off";
            s.logger_ignore_self = case == "ignore";
            s.log_deletes = case != "no deletes";
            s.logger_ignore_servers = vec!["8".into()];
            let app = App::new(s.clone()).unwrap();
            app.st().me = "5".into();
            let flags = if case == "ephemeral" { 64 } else { 0 };
            app.st().cache_message(&json!({ "id": "1", "channel_id": "9", "content": "test", "author": { "id": "5" }, "flags": flags }));
            if case == "cached guild" {
                app.st().messages.get_mut("1").unwrap().msg["guild_id"] = "8".into();
            }
            let mut e = json!({ "op": 0, "t": "MESSAGE_DELETE", "d": { "id": "1", "channel_id": "9" } });
            if case == "event guild" {
                e["d"]["guild_id"] = "8".into();
            }
            let r = dispatch(&app, &s, e);
            assert_eq!(r[0]["t"], if logs { "MESSAGE_UPDATE" } else { "MESSAGE_DELETE" }, "{case}");
            assert_eq!(app.st().deleted.is_empty(), !logs, "{case}");
        }
    }

    /// What an edit replaced can be cleared as long as Discord shows it: from the menu, the bar over the message and the whole channel,
    /// also when thousands of other messages came since.
    #[tokio::test]
    async fn edits_can_always_be_cleared() {
        use crate::tools::{self, Do, Target};
        let texts = crate::shown::tests::here;
        for (hook, others, whole) in [(false, 0, false), (true, 0, false), (true, 20_100, false), (true, 20_100, true)] {
            let s = crate::settings::Settings::busy();
            let app = App::new(s.clone()).unwrap();
            if hook {
                app.st().texts = texts();
            }
            let m = |id: &str, text: &str, at: Value| json!({ "id": id, "channel_id": "3", "type": 0, "content": text, "edited_timestamp": at, "timestamp": "2026-12-01T00:00:00+00:00", "author": { "id": "2", "username": "bob" }, "mentions": [], "mention_roles": [] });
            dispatch(&app, &s, json!({ "op": 0, "t": "MESSAGE_CREATE", "d": m("9", "before", Value::Null) }));
            dispatch(&app, &s, json!({ "op": 0, "t": "MESSAGE_UPDATE", "d": m("9", "after", "2026-12-01T00:01:00+00:00".into()) }));
            for i in 0..others {
                app.st().cache_message(&json!({ "id": (100 + i).to_string(), "channel_id": "4", "content": "x", "author": { "id": "2" } }))
            }
            let what = (hook, others, whole);
            let list = tools::entries(&app, &Target::Message { channel: "3".into(), id: "9".into() });
            assert!(list.contains(&Do::Forget) && list.contains(&Do::History), "{what:?}: {list:?}");
            assert_eq!(rawbar::history(&app.st()), [9], "{what:?}");
            assert!(app.st().messages.len() <= 20_001);
            app.told.lock().unwrap().clear();
            if whole {
                app.forget_channel("3")
            } else {
                app.forget_message("3", "9")
            }
            let told = app.told.lock().unwrap().clone();
            assert!(told.len() == 1 && told[0]["t"] == "MESSAGE_UPDATE" && told[0]["d"]["content"] == "after", "{what:?}: {told:?}");
            // Discord only draws it again if something is different.
            assert_eq!(told[0]["d"]["mention_roles"].as_array().unwrap().len(), hook as usize);
            assert!(!app.st().has_history("9") && rawbar::history(&app.st()).is_empty());
        }
    }

    #[tokio::test]
    async fn ready_and_delete_flow() {
        use link::Side;
        let app = App::new(Settings {
            plugins: crate::settings::Plugins { fake_nitro: true, experiments: true, keep_current_channel: false, ..crate::settings::Settings::busy().plugins },
            ..crate::settings::Settings::busy()
        })
        .unwrap();
        let s = app.s();
        let r = dispatch(
            &app,
            &s,
            json!({ "op": 0, "s": 1, "t": "READY", "d": { "user": { "id": "1", "username": "me", "premium_type": 0, "flags": 0 }, "users": [{ "id": "2", "username": "bob" }], "resume_gateway_url": "wss://x.discord.gg", "guilds": [{ "id": "175928847299117063", "roles": [], "channels": [], "properties": { "owner_id": "2" }, "member_count": 3 }], "merged_members": [[{ "user_id": "1", "roles": ["8"] }, { "user_id": "2", "nick": "B" }]] } }),
        );
        let d = &r[0]["d"];
        assert_eq!((&d["user"]["premium_type"], &d["user"]["flags"]), (&json!(2), &json!(1)));
        assert!(d["resume_gateway_url"] == "wss://x.discord.gg" && d["merged_members"][0][1]["nick"] == "B");
        assert_eq!(app.st().premium, 0);
        let m = json!({ "id": "9", "channel_id": "3", "content": "hey", "author": { "id": "2", "username": "bob" }, "mentions": [] });
        dispatch(&app, &s, json!({ "op": 0, "s": 2, "t": "MESSAGE_CREATE", "d": m }));
        let gone = json!({ "op": 0, "s": 3, "t": "MESSAGE_DELETE", "d": { "id": "9", "channel_id": "3" } });
        let r = dispatch(&app, &s, gone);
        assert!(r.len() == 1 && r[0]["t"] == "MESSAGE_UPDATE" && r[0]["s"] == 3 && r[0]["d"]["content"].as_str().unwrap().starts_with("hey\n-# deleted <t:"));
        // A reply goes on quoting it, also after it's cleared, and one to a bot's, which isn't logged.
        for (id, to) in [("10", "9"), ("12", "11")] {
            let quoted = json!({ "id": to, "channel_id": "3", "content": format!("I'm {to}"), "author": { "id": to, "username": "x", "bot": to == "11" }, "mentions": [] });
            if to == "11" {
                dispatch(&app, &s, json!({ "op": 0, "t": "MESSAGE_CREATE", "d": quoted }));
            }
            let r = json!({ "id": id, "channel_id": "3", "type": 19, "content": "yes", "author": { "id": "2", "username": "bob" }, "message_reference": { "message_id": to, "channel_id": "3" }, "referenced_message": quoted, "mentions": [] });
            dispatch(&app, &s, json!({ "op": 0, "t": "MESSAGE_CREATE", "d": r }));
        }
        let r = dispatch(&app, &s, json!({ "op": 0, "s": 4, "t": "MESSAGE_DELETE", "d": { "id": "11", "channel_id": "3" } }));
        let kinds = |r: &[Value]| {
            r.iter()
                .map(|e| {
                    format!(
                        "{} {} {}",
                        e["t"].as_str().unwrap(),
                        e["d"]["id"].as_str().unwrap(),
                        e["d"]["referenced_message"]["content"].as_str().unwrap_or("-")
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(&r), ["MESSAGE_DELETE 11 -", "MESSAGE_UPDATE 12 I'm 11"]);
        app.told.lock().unwrap().clear();
        app.forget_message("3", "9");
        assert_eq!(kinds(&app.told.lock().unwrap()), ["MESSAGE_DELETE 9 -", "MESSAGE_UPDATE 10 hey"]);
        dispatch(&app, &s, json!({ "op": 0, "t": "MESSAGE_CREATE", "d": m }));
        dispatch(&app, &s, json!({ "op": 0, "t": "MESSAGE_DELETE", "d": { "id": "9", "channel_id": "3" } }));
        // What only Nitro may send isn't sent.
        {
            let (st, n) = (app.st(), |n: usize| json!({ "content": "\u{fc}".repeat(n) }));
            assert_eq!((st.premium, [2000, 2001].map(|i| too_long(&n(i), &s, &st))), (0, [false, true]));
            assert_eq!([10u64, 26].map(|i| too_big(&json!({ "files": [{ "id": "0", "file_size": i << 20 }] }), "3", &s, &st)), [false, true]);
        }
        // A server Discord sends only the changes of is whole again for the plugins and the client.
        crate::servers::lock(&app.servers).arrived(&mut json!({ "id": "50", "version": 1, "data_mode": "full", "properties": { "name": "S" }, "roles": [{ "id": "50", "permissions": "1024" }], "channels": [{ "id": "51", "name": "a", "type": 0 }], "threads": [] }));
        let login = |v: Value| {
            assert!(app.outgoing(json!({ "op": 2, "d": { "token": "t", "client_state": { "guild_versions": v } } }).to_string().as_bytes()).is_none())
        };
        login(json!({ "50": 1 }));
        let r = dispatch(
            &app,
            &s,
            json!({ "op": 0, "t": "GUILD_CREATE", "d": { "id": "50", "version": 2, "data_mode": "partial", "threads": [], "partial_updates": { "channels": [{ "id": "52", "name": "b", "type": 0 }] } } }),
        );
        assert_eq!((&r[0]["d"]["data_mode"], r[0]["d"]["channels"].as_array().unwrap().len(), app.st().guilds["50"].channels.len()), (&json!("full"), 2, 2));
        // One the client has a newer version of stays as it came, and it's told what the plugins do with its hidden channels.
        login(json!({ "50": 9 }));
        app.st().guilds.get_mut("50").unwrap().knows_me = true;
        let secret = json!({ "id": "53", "name": "c", "type": 0, "permission_overwrites": [{ "id": "50", "type": 0, "allow": "0", "deny": "1024" }] });
        let part = json!({ "id": "50", "version": 10, "data_mode": "partial", "threads": [], "partial_updates": { "channels": [secret] } });
        let r = dispatch(&app, &s, json!({ "op": 0, "t": "GUILD_CREATE", "d": part }));
        assert_eq!(
            (&r[0]["d"], r[1..].iter().map(|e| format!("{} {}", e["t"].as_str().unwrap(), e["d"]["id"].as_str().unwrap())).collect::<Vec<_>>()),
            (&part, vec!["CHANNEL_UPDATE 53".to_string()])
        );
        assert!(app.st().hidden.contains("53") && app.st().guilds["50"].channels.len() == 3);
        // Discord names what still exists in a server.
        dispatch(&app, &s, json!({ "op": 0, "t": "DELETED_ENTITY_IDS", "d": { "guild_id": "50", "channels": ["52"], "roles": null } }));
        assert!(app.st().guilds["50"].channels.keys().eq(["52"]) && app.st().guilds["50"].roles.contains_key("50"));
        // A new session keeps the log, and whether names are changed here.
        app.st().names_everywhere = true;
        dispatch(&app, &s, json!({ "op": 0, "s": 1, "t": "READY", "d": { "user": { "id": "1", "username": "me" } } }));
        assert!(app.st().deleted.contains_key("9") && app.st().names_everywhere);
        // Whether a private channel is on screen.
        dispatch(&app, &s, json!({ "op": 0, "t": "CHANNEL_CREATE", "d": { "id": "70", "type": 1 } }));
        let on = |ch: &str| {
            app.note_open(ch);
            app.st().dm
        };
        assert!(on("70") && !on("3"));
    }
}
