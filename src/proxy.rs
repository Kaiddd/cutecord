//! The loopback proxy between Discord and discord.com. Addresses carry a random key, so nothing else
//! on this PC can use it. If anything here can't handle some traffic, that traffic passes unchanged.
use crate::{author, codec::Codec, colors, copyfile, favorites, launch, logged, pop::{self, Answer, Show}, reacted, reply, plugins::{access, badges, channels, messages, outgoing, people, rewrite}, pace::{self, Pace}, settings::Settings, since, state::*, volume};
use anyhow::Result;
use axum::{body::Body, extract::{ws::{self, WebSocket}, FromRequestParts, Request, State as Ax, WebSocketUpgrade}, http::{header, HeaderMap, Method, StatusCode}, response::{IntoResponse, Response}, Router};
use bytes::Bytes;
use reqwest::cookie::{CookieStore, Jar};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{collections::HashMap, panic::{catch_unwind, AssertUnwindSafe}, sync::{atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering}, Arc, Mutex, MutexGuard, RwLock}, time::Duration};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest, Message};

pub struct App {
    pub settings: RwLock<Settings>,
    st: Mutex<State>,
    pub http: reqwest::Client,
    /// Discord's cookies. The client loses some: it believes it talks to 127.0.0.1, and those are for discord.com.
    jar: Arc<Jar>,
    pace: Pace,
    clients: Mutex<HashMap<u64, UnboundedSender<Value>>>,
    pub key: String,
    pub port: u16,
    /// The running Discord process, 0 when there is none.
    pub pid: AtomicU32,
    /// Set when the user asks for a restart on the settings page.
    pub restart: AtomicBool,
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
    /// MessageLogger: the deleted messages Discord draws in red.
    pub logged: Mutex<logged::Marks>,
    /// The messages only the logger still shows, for the code that offers less for them.
    pub kept: Mutex<logged::Marks>,
    pub colors: Mutex<colors::Colors>,
    /// ShowMeYourName: the names Discord knows.
    pub author: Mutex<author::Names>,
    /// NoReplyMention: whom Discord mentions in new replies.
    pub reply: Mutex<reply::Replies>,
    /// SortFriendRequests: the dates of friend requests.
    pub since: Mutex<since::Dates>,
    /// FakeNitro without better streams: what to change in Discord while Nitro is only pretended, and whether it is.
    pub stream: Mutex<(Vec<crate::scan::Patch>, bool)>,
    /// Discord's own font files, from the installed client.
    pub fonts: RwLock<Vec<Vec<u8>>>,
    /// The icons next to names, in Discord's memory.
    pub icons: Mutex<Option<crate::cave::Table>>,
    /// Where Discord's pictures are.
    pub cdn: String,
    api: String,
    gateway: String,
    /// To Discord, on the open connection, and who waits for an answer there.
    up: Mutex<Option<UnboundedSender<Value>>>,
    asked: Mutex<HashMap<String, UnboundedSender<Value>>>,
}

type Shared = Arc<App>;

/// What Discord is started with to open a channel.
pub fn channel_link(g: &str, ch: &str) -> [std::ffi::OsString; 3] { ["--url", "--", &format!("discord://-/channels/{g}/{ch}")].map(Into::into) }

/// The channel to go back to after another account logged in: the one that was open, if this account has it too.
fn kept(was: &str, d: &Value, st: &State) -> Option<(String, String)> {
    let ch = st.open.as_deref().filter(|_| !was.is_empty() && was != st.me)?;
    if d.list("private_channels").iter().any(|c| c.s("id") == Some(ch)) { return Some(("@me".into(), ch.into())) }
    let g = st.channel_guild.get(ch).filter(|_| !st.hidden.contains(ch))?;
    Some((g.clone(), ch.into()))
}

impl App {
    /// Notes when a friend request was sent, or that somebody is something else now.
    fn request(&self, r: &Value) {
        let (Some(id), Some(t)) = (r.s("id").or(r.s("user_id")), r["type"].as_u64()) else { return };
        let asked = matches!(t, 3 | 4);
        // An update may only say something else about it.
        if asked && r.s("since").is_none() { return }
        self.since.lock().unwrap().set(id, r.s("since").filter(|_| asked).and_then(secs_from_iso));
    }
    pub fn new(settings: Settings, port: u16) -> Result<Shared> {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.into());
        let jar = Arc::new(Jar::default());
        Ok(Arc::new(Self {
            pace: Default::default(), up: Default::default(), asked: Default::default(), settings: RwLock::new(settings), st: Default::default(), clients: Default::default(), port, pid: Default::default(), restart: Default::default(), root: Default::default(), ui: Default::default(), rt: tokio::runtime::Handle::current(),
            rollout: RwLock::new(access::KNOWN.iter().map(|n| n.to_string()).collect()),
            report: Default::default(), recorder: Default::default(), started: Default::default(), favorites: Default::default(), voice: Default::default(), reacted: Default::default(), logged: Default::default(), kept: Default::default(), colors: Default::default(), author: Default::default(), reply: Default::default(), since: Default::default(), stream: Default::default(), copied: Default::default(), fonts: Default::default(), icons: Default::default(),
            http: reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).cookie_provider(jar.clone()).build()?, jar,
            key: (0..4).map(|_| format!("{:08x}", rand::random::<u32>())).collect(),
            // Only for testing against a mock server.
            cdn: env("CUTECORD_UPSTREAM_CDN", "https://cdn.discordapp.com"), api: env("CUTECORD_UPSTREAM_API", "https://discord.com"), gateway: env("CUTECORD_UPSTREAM_GATEWAY", "wss://gateway.discord.gg"),
        }))
    }
    pub fn s(&self) -> Settings { self.settings.read().unwrap_or_else(|e| e.into_inner()).clone() }
    pub fn st(&self) -> MutexGuard<'_, State> { self.st.lock().unwrap_or_else(|e| e.into_inner()) }
    fn emit(&self, v: Value) { self.clients.lock().unwrap().retain(|_, c| c.send(v.clone()).is_ok()) }
    fn emit_all(&self, v: impl IntoIterator<Item = Value>) { v.into_iter().for_each(|x| self.emit(x)) }

    /// Tells Discord about icons that changed, before it hears why and draws the row again.
    pub fn show_icons(&self, s: &Settings) {
        let mut events = channels::recheck_hidden(s, &mut self.st());
        self.fill_icons(s, &mut events);
        // Only now, when what the client draws again is up to date.
        self.emit_all(events);
    }
    fn fill_icons(&self, s: &Settings, events: &mut Vec<Value>) {
        let mut t = self.icons.lock().unwrap_or_else(|e| e.into_inner());
        let Some(t) = t.as_mut() else { return };
        let mut st = self.st();
        let times = s.plugins.call_timer && s.timer_in_card;
        // Switching a plugin changes everyone's.
        if t.show(&[s.plugins.platform_indicators, s.platform_in_list, s.platform_in_messages, s.platform_as_badges, s.plugins.user_voice_show, s.voice_in_profile, s.voice_in_member_list, s.voice_in_messages, s.show_mode == "eye", times, s.timer_format == "human"]) { t.letters(s.timer_format == "human"); let all: Vec<String> = st.devices.keys().chain(st.voice.keys()).chain(&st.listed).cloned().collect(); st.changed.extend(all); let all: Vec<String> = st.voice.values().cloned().collect(); st.rooms.extend(all); }
        if s.plugins.user_voice_show { for c in std::mem::take(&mut st.rooms) { if let Ok(n) = c.parse() { t.text(n, &people::about_voice(&c, &st)) } } }
        for id in std::mem::take(&mut st.changed) { if let Ok(n) = id.parse() { t.set(n, &if st.channel_guild.contains_key(&id) { channels::icons(&id, s, &st) } else { people::icons(&id, s, &st) }, st.voice.get(&id).and_then(|c| c.parse().ok()), st.since.get(&id).filter(|_| times).map_or(0, |t| *t as u32)) } }
        let on = s.plugins.member_count && s.count_in_tooltip;
        for (id, g) in &st.guilds { if let Ok(n) = id.parse() { t.count(n, (on && g.members > 0).then(|| (g.listed.or(Some(g.online).filter(|n| *n > 0)), g.members))) } }
        if let Some((who, e)) = channels::typing(s, &mut st, &self.cdn) { t.typing(&who); events.extend(e) }
    }

    /// Whether a message is a real one that can be replied to or edited.
    pub fn is_mine(&self, id: &str) -> bool { let st = self.st(); st.messages.get(id).and_then(|m| m.msg["author"].s("id")) == Some(&st.me) }
    pub fn can_answer(&self, ch: &str, id: &str) -> bool { let st = self.st(); st.can(ch, SEND_MESSAGES) && !st.local.contains_key(id) && !st.deleted.contains_key(id) }

    /// MessageClickActions: only messages you may delete, exactly like Discord's own button.
    pub fn delete_message(self: &Arc<Self>, ch: &str, id: &str) {
        let (g, auth) = {
            let mut st = self.st();
            let g = st.channel_guild.get(ch).cloned();
            if st.local.remove(id).is_some() || messages::dismiss(id, &mut st) {
                drop(st);
                self.emit(json!({ "op": 0, "t": "MESSAGE_DELETE", "d": { "id": id, "channel_id": ch, "guild_id": g } }));
                return;
            }
            let mine = st.messages.get(id).is_some_and(|m| m.msg["author"].s("id") == Some(&st.me));
            let manage = g.as_ref().and_then(|g| Some((g, st.guilds.get(g)?))).is_some_and(|(id, g)| g.channels.get(ch).is_some_and(|c| g.permissions(id, &st.me, c) & 1 << 13 != 0));
            if !mine && !manage { return }
            (g, st.auth.clone())
        };
        let _ = g;
        let (app, url) = (self.clone(), format!("{}/api/v9/channels/{ch}/messages/{id}", self.api));
        self.rt.spawn(async move { if !app.pace.send(auth, || app.http.delete(&url).timeout(Duration::from_secs(10))).await.is_some_and(|r| r.0.is_success()) { eprintln!("deleting a message failed") } });
    }

    /// RoleColorEverywhere: mentions have the colours of this server.
    fn on_screen(&self, g: Option<String>, st: &mut State) { st.screen = g.unwrap_or_default(); self.recolor(st) }
    fn recolor(&self, st: &mut State) {
        self.reply.lock().unwrap_or_else(|e| e.into_inner()).update(st, &self.s());
        self.colors.lock().unwrap_or_else(|e| e.into_inner()).update(st);
        self.author.lock().unwrap_or_else(|e| e.into_inner()).update(st, &self.s());
    }

    /// KeepCurrentChannel: remembers which channel is open.
    pub fn note_open(&self, ch: &str) {
        let mut st = self.st();
        if st.open.as_deref() == Some(ch) { return }
        st.open = Some(ch.into());
        st.dm = st.dms.contains(ch);
        let g = st.channel_guild.get(ch).cloned();
        self.on_screen(g.clone(), &mut st);
        drop(st);
        if self.s().plugins.keep_current_channel { let _ = std::fs::write(crate::settings::dir().join("last-channel"), format!("{} {ch}", g.as_deref().unwrap_or("@me"))); }
    }

    /// Opens a channel, like a link to it does.
    fn go_to(&self, g: &str, ch: &str, after: Duration) {
        let (root, link) = (self.root.read().unwrap().clone(), channel_link(g, ch));
        self.rt.spawn(async move {
            tokio::time::sleep(after).await;
            if let Err(e) = crate::install::launcher(&root).and_then(|l| launch::plain(&root, &l, &link)) { eprintln!("opening a channel: {e:#}") }
        });
    }
    /// MemberCount: a server's tooltip is on screen, but Discord didn't say how many are online, as it does for servers that were open.
    pub fn count_online(self: &Arc<Self>, guild: u64) {
        let app = self.clone();
        self.rt.spawn(async move {
            let id = guild.to_string();
            let Some(n) = app.lookup_json(&format!("/guilds/{id}?with_counts=true")).await.and_then(|g| g["approximate_presence_count"].as_u64()) else { return };
            if let Some(g) = app.st().guilds.get_mut(&id).filter(|g| g.online == 0) { g.online = n }
            app.show_icons(&app.s());
        });
    }
    /// UserVoiceShow: a click on somebody's icon goes to the channel they're in.
    pub fn go_to_voice(&self, user: u64) {
        let at = { let st = self.st(); st.voice.get(&user.to_string()).map(|c| (st.channel_guild.get(c).cloned(), c.clone())) };
        if let Some((g, c)) = at { self.go_to(g.as_deref().unwrap_or("@me"), &c, Duration::ZERO) }
    }

    /// Shows a message as Discord has it: without its edits, or not at all if it's deleted.
    pub fn forget_message(&self, ch: &str, id: &str) {
        let mut st = self.st();
        let g = st.channel_guild.get(ch).cloned();
        if messages::dismiss(id, &mut st) { drop(st); return self.emit(json!({ "op": 0, "t": "MESSAGE_DELETE", "d": { "id": id, "channel_id": ch, "guild_id": g } })) }
        st.edits.remove(id);
        st.lost.remove(id);
        drop(st);
        self.show_message(ch, id);
    }
    /// The same for everything in a channel.
    pub fn forget_channel(&self, ch: &str) { let ids = self.st().log_of(ch); for id in ids { self.forget_message(ch, &id) } }
    /// Has Discord show a message as it should look now.
    fn show_message(&self, ch: &str, id: &str) {
        let mut st = self.st();
        let g = st.channel_guild.get(ch).cloned();
        let Some(mut m) = st.messages.get(id).map(|c| c.msg.clone()) else { return };
        rewrite(&mut m, &self.s(), &mut st, g.as_deref());
        drop(st);
        self.emit(json!({ "op": 0, "t": "MESSAGE_UPDATE", "d": m }));
    }
    /// MessageLogger: takes the highlight from a deleted message, or gives it back.
    pub fn toggle_highlight(&self, ch: &str, id: &str) {
        let on = { let mut st = self.st(); if !st.plain.remove(id) { st.plain.insert(id.into()); } !st.plain.contains(id) };
        self.logged.lock().unwrap().highlight(id, on);
        self.show_message(ch, id);
    }
    /// EditMessages: changes what a message says on this screen, or back to what it really says.
    pub fn fake_message(&self, ch: &str, id: &str, text: Option<String>) {
        {
            let mut st = self.st();
            let real = st.messages.get(id).and_then(|m| m.msg.s("content")).map(str::to_string);
            match text.filter(|t| Some(t) != real.as_ref()) { Some(t) => { st.faked.insert(id.into(), t); } None => { st.faked.remove(id); } }
        }
        self.show_message(ch, id);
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
        for (o, b) in favorites::writes(&keys, m.1) { launch::poke(self.pid.load(Ordering::Relaxed), m.0 + o, &b) }
        m.1 += 1;
    }

    /// A read-only lookup with the account's own session.
    async fn lookup(&self, path: &str) -> Option<(StatusCode, Value)> {
        let (auth, url) = (self.st().auth.clone(), format!("{}/api/v9{path}", self.api));
        self.pace.send(auth, || self.http.get(&url).timeout(Duration::from_secs(5))).await
    }
    pub async fn lookup_json(&self, path: &str) -> Option<Value> { self.lookup(path).await.filter(|r| r.0.is_success()).map(|r| r.1) }

    /// Which of these people are members of a server, asked like the client asks.
    pub async fn members(&self, guild: &str, mut ids: Vec<String>) -> Vec<Value> {
        ids.truncate(1000);
        let nonce = rand::random::<u64>().to_string();
        let (tx, mut rx) = unbounded_channel();
        self.asked.lock().unwrap().insert(nonce.clone(), tx);
        let mut left = 0;
        let up = self.up.lock().unwrap().clone();
        for c in ids.chunks(100) {
            if left > 0 { tokio::time::sleep(Duration::from_millis(500)).await }
            if up.as_ref().is_some_and(|up| up.send(crate::server::question(guild, c, &nonce)).is_ok()) { left += 1 }
        }
        let mut out = vec![];
        while left > 0 {
            let Ok(Some(d)) = tokio::time::timeout(Duration::from_secs(4), rx.recv()).await else { break };
            out.extend(d.list("members").iter().cloned());
            if d["chunk_index"].as_u64().unwrap_or(0) + 1 >= d["chunk_count"].as_u64().unwrap_or(1) { left -= 1 }
        }
        self.asked.lock().unwrap().remove(&nonce);
        out
    }

    /// Finds out about the stickers in a message that no server list had: Discord's own, usually.
    async fn note_stickers(&self, b: &Value) {
        for id in b.list("sticker_ids").iter().filter_map(Value::as_str) {
            if self.st().stickers.contains_key(id) || !id.bytes().all(|c| c.is_ascii_digit()) { continue }
            if let Some(x) = self.lookup_json(&format!("/stickers/{id}")).await { let g = x.s("guild_id").unwrap_or("").to_string(); self.st().note_sticker(&x, &g) }
        }
    }

    /// ValidUser and ValidReply: the mouse came to rest on a message. Like in Vencord, that's the only time what's
    /// missing in one is looked up, never by itself when a channel opens or a message arrives.
    pub fn rest_on(self: &Arc<Self>, ch: &str, id: &str) {
        let s = self.s();
        let (users, reply) = {
            let st = self.st();
            let Some(m) = st.messages.get(id).map(|c| &c.msg).filter(|_| !st.local.contains_key(id) && !st.deleted.contains_key(id)) else { return };
            (if s.plugins.valid_user { messages::unknown_mentions(m, &st) } else { vec![] }, messages::unloaded(m, &st).filter(|_| s.plugins.valid_reply))
        };
        if users.is_empty() && reply.is_none() { return }
        let (app, ch, id) = (self.clone(), ch.to_string(), id.to_string());
        self.rt.spawn(async move { if app.fill_in(&id, users, reply).await { app.show_message(&ch, &id) } });
    }
    /// Whether anything was found out.
    async fn fill_in(&self, id: &str, users: Vec<String>, reply: Option<(String, String)>) -> bool {
        let mut new = false;
        if let Some((ch, to)) = reply {
            if self.st().unknown_users.insert(to.clone()) {
                let r = self.lookup(&format!("/channels/{ch}/messages?limit=1&around={to}")).await;
                let mut st = self.st();
                match r {
                    Some((c, l)) if c.is_success() => { match l.get(0).filter(|m| m.s("id") == Some(&to)) { Some(m) => st.cache_message(m), None => { st.gone.insert(to); } } new = true }
                    // Not for this account.
                    Some(_) => {}
                    None => { st.unknown_users.remove(&to); }
                }
            }
        }
        // At most a few at once, and never the same one twice.
        let mut found = vec![];
        for u in users.into_iter().take(5) {
            { let mut st = self.st(); if st.users.contains_key(&u) || !st.unknown_users.insert(u.clone()) { continue } }
            let Some((_, v)) = self.lookup(&format!("/users/{u}")).await else { self.st().unknown_users.remove(&u); break };
            if v.s("username").is_some() { self.st().note_user(&v); found.push(v) }
        }
        if !found.is_empty() { if let Some(c) = self.st().messages.get_mut(id) { messages::add_mentions(&mut c.msg, &found); new = true } }
        new
    }
}

pub fn router(app: Shared) -> Router { Router::new().fallback(handle).with_state(app) }

async fn handle(Ax(app): Ax<Shared>, req: Request) -> Response {
    let path = req.uri().path().to_string();
    let Some(rest) = path.strip_prefix('/').and_then(|p| p.strip_prefix(app.key.as_str())).map(str::to_string) else { return StatusCode::NOT_FOUND.into_response() };
    if rest.starts_with("/gw") || rest.starts_with("/resume") {
        let query = req.uri().query().unwrap_or("").to_string();
        let host = if rest.starts_with("/resume") { app.st().resume_host.clone() } else { None }.unwrap_or_else(|| app.gateway.clone());
        let headers = gateway_headers(req.headers());
        let (mut parts, _) = req.into_parts();
        return match WebSocketUpgrade::from_request_parts(&mut parts, &app).await {
            Ok(up) => up.max_message_size(1 << 28).max_frame_size(1 << 28).on_upgrade(move |ws| async move { if let Err(e) = gateway(app, ws, host, query, headers).await { eprintln!("gateway: {e}") } }),
            Err(e) => e.into_response(),
        };
    }
    rest_call(app, rest, req).await.unwrap_or_else(|e| { eprintln!("api: {e:#}"); StatusCode::BAD_GATEWAY.into_response() })
}

fn json_response(code: StatusCode, v: &Value) -> Response { (code, [(header::CONTENT_TYPE, "application/json")], v.to_string()).into_response() }
fn no_content() -> Response { StatusCode::NO_CONTENT.into_response() }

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
        Some("media_session_joined" | "video_stream_started" | "video_stream_ended") => e["properties"].s("context") == Some("stream") && e["properties"].s("participant_type") != Some("receiver"),
        _ => false,
    });
    if l.is_empty() { return None }
    serde_json::to_vec(&b).ok()
}

/// What the client says when it connects to the gateway, without what belongs to the connection to cutecord.
fn gateway_headers(h: &HeaderMap) -> HeaderMap { copy_headers(h, false).into_iter().filter_map(|(k, v)| Some((k?, v))).filter(|(k, _)| !k.as_str().starts_with("sec-websocket-")).collect() }

/// The client does keep cookies that don't name a domain. Puts those in the jar too, so every request has them all.
fn adopt(jar: &Jar, url: &reqwest::Url, theirs: Option<header::HeaderValue>) {
    let ours = jar.cookies(url);
    let names: Vec<&str> = ours.iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).filter_map(|c| c.trim().split('=').next()).collect();
    for c in theirs.iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).map(str::trim) {
        if c.split_once('=').is_some_and(|(n, _)| !names.contains(&n)) { jar.add_cookie_str(&format!("{c}; Path=/"), url) }
    }
}

fn copy_headers(h: &HeaderMap, body_changed: bool) -> HeaderMap {
    let mut o = h.clone();
    for k in ["host", "connection", "content-length", "transfer-encoding", "keep-alive", "upgrade", "te", "accept-encoding"] { o.remove(k); }
    // The client believes it talks to a local server; Discord expects its own origin.
    for (k, v) in [("origin", "https://discord.com"), ("referer", "https://discord.com/channels/@me")] {
        if o.get(k).is_some_and(|x| x.to_str().is_ok_and(|x| x.contains("127.0.0.1"))) { o.insert(k, header::HeaderValue::from_static(v)); }
    }
    if body_changed { o.remove("content-md5"); }
    o
}

async fn rest_call(app: Shared, rest: String, req: Request) -> Result<Response> {
    let query = req.uri().query().unwrap_or("").to_string();
    let (parts, body) = req.into_parts();
    let s = app.s();
    let segs: Vec<&str> = rest.split('/').filter(|x| !x.is_empty()).skip_while(|x| *x == "api").collect();
    let segs = match segs.split_first() { Some((v, r)) if v.starts_with('v') && v[1..].bytes().all(|b| b.is_ascii_digit()) => r, _ => &segs[..] };
    let method = parts.method.clone();
    let badges = s.plugins.no_track && s.allow_badge_tracking && segs == ["science"];
    if s.plugins.no_track && is_tracking(segs) && !badges { return Ok(no_content()) }

    if parts.headers.contains_key(header::AUTHORIZATION) {
        app.st().auth = pace::own_headers(&copy_headers(&parts.headers, false));
    }

    // Channels and messages that only exist here, or that Discord would refuse.
    if let ["channels", ch, tail @ ..] = segs {
        let local = { let mut st = app.st(); if method == Method::GET && tail == ["messages"] { channels::local_history(ch, &s, &mut st) } else { None } };
        if let Some(mut v) = local { { let mut st = app.st(); rewrite(&mut v, &s, &mut st, None); } return Ok(json_response(StatusCode::OK, &v)) }
        let blocked = { let st = app.st(); s.plugins.show_hidden_channels && st.hidden.contains(*ch) };
        if blocked { return Ok(if method == Method::GET { json_response(StatusCode::OK, &json!([])) } else { no_content() }) }
        if let ["messages", id, more @ ..] = tail {
            let mut st = app.st();
            if st.local.contains_key(*id) { return Ok(no_content()) }
            if method == Method::DELETE && more.is_empty() && messages::dismiss(id, &mut st) {
                let g = st.channel_guild.get(*ch).cloned();
                drop(st);
                app.emit(json!({ "op": 0, "t": "MESSAGE_DELETE", "d": { "id": id, "channel_id": ch, "guild_id": g } }));
                return Ok(no_content());
            }
        }
    }

    let mut bytes = axum::body::to_bytes(body, 1 << 30).await?;
    let mut changed = false;
    if badges { let Some(b) = badge_events(&bytes) else { return Ok(no_content()) }; bytes = b.into(); changed = true }
    if let (["users", "@me", "settings-proto", "2"], &Method::PATCH) = (segs, &method) { if let Ok(b) = serde_json::from_slice::<Value>(&bytes) { app.note_favorites(&b["settings"], false) } }
    match segs {
        ["channels", ch, "messages"] | ["channels", ch, "messages", _] if method == Method::POST || method == Method::PATCH => {
            if let Ok(mut b) = serde_json::from_slice::<Value>(&bytes) {
                let before = b.clone();
                let mut fake = outgoing::message(&mut b, ch, method == Method::PATCH, &s, &app.st());
                if s.plugins.fake_nitro && s.fake_nitro_stickers && method == Method::POST {
                    app.note_stickers(&b).await;
                    fake |= outgoing::stickers(&mut b, ch, &s, &app.st());
                }
                let ask = fake && !s.fake_nitro_no_embed_check && !app.st().can(ch, EMBED_LINKS);
                // Discord's own answer to a message that isn't allowed: the text stays, marked as not sent.
                if ask && !anyway(&app).await { return Ok(json_response(StatusCode::FORBIDDEN, &json!({ "message": "Missing Permissions", "code": 50013 }))) }
                if b != before { bytes = serde_json::to_vec(&b)?.into(); changed = true }
            }
        }
        ["users", "@me", "settings-proto", _] if method == Method::PATCH && s.plugins.volume_booster => {
            if let Ok(mut b) = serde_json::from_slice::<Value>(&bytes) {
                let mut now = app.settings.write().unwrap();
                let (before, by) = (now.boosted_volumes.clone(), now.volume_multiplier);
                if volume::outgoing(&mut b["settings"], &mut now.boosted_volumes, by) { bytes = serde_json::to_vec(&b)?.into(); changed = true }
                if now.boosted_volumes != before { now.save() }
            }
        }
        ["guilds", _, "members", u] if method == Method::PATCH => {
            if let Ok(mut b) = serde_json::from_slice::<Value>(&bytes) {
                let name = app.st().users.get(*u).map(|u| u.username.clone());
                if let (true, Some(n), Some(name)) = (app.st().names_everywhere, b.s("nick"), name) { let n = people::without_username(n, &name, &s); b["nick"] = n.into(); bytes = serde_json::to_vec(&b)?.into(); changed = true }
            }
        }
        _ => {}
    }

    let url = format!("{}{rest}{}{query}", app.api, if query.is_empty() { "" } else { "?" });
    let url = reqwest::Url::parse(&url)?;
    let mut headers = copy_headers(&parts.headers, changed);
    adopt(&app.jar, &url, headers.remove(header::COOKIE));
    let up = app.http.request(method.clone(), url).headers(headers).body(bytes).send().await?;
    let status = up.status();
    let mut headers = up.headers().clone();
    for k in ["content-encoding", "content-length", "transfer-encoding", "connection"] { headers.remove(k); }
    let is_json = headers.get(header::CONTENT_TYPE).is_some_and(|c| c.to_str().is_ok_and(|c| c.contains("json")));
    if !is_json || !status.is_success() {
        let mut r = Response::new(Body::from_stream(up.bytes_stream()));
        *r.status_mut() = status; *r.headers_mut() = headers;
        return Ok(r);
    }
    let raw = up.bytes().await?;
    let out = match serde_json::from_slice::<Value>(&raw) {
        Ok(v) => { let segs: Vec<String> = segs.iter().map(|x| x.to_string()).collect(); api_response(&app, &s, &method, &segs, &query, v).map_or(raw, |v| Bytes::from(v.to_string())) }
        Err(_) => raw,
    };
    let mut r = Response::new(Body::from(out));
    *r.status_mut() = status; *r.headers_mut() = headers;
    Ok(r)
}

/// FakeNitro: asks whether to send links that won't show a picture. Closing the dialog is a no.
async fn anyway(app: &App) -> bool {
    if app.ui.load(Ordering::Relaxed) == 0 { return true }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx = Arc::new(Mutex::new(Some(tx)));
    pop::send(app, Show::Dialog(outgoing::hold_on(&tx)));
    drop(tx);
    let r = rx.await.unwrap_or(Answer::No);
    if r == Answer::Always { let mut s = app.settings.write().unwrap(); s.fake_nitro_no_embed_check = true; s.save() }
    r != Answer::No
}

fn guarded<T>(what: &str, f: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|_| eprintln!("{what}: a plugin failed; passing it through unchanged")).ok()
}

fn api_response(app: &App, s: &Settings, method: &Method, segs: &[String], query: &str, mut v: Value) -> Option<Value> {
    let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
    if let (&Method::GET, ["channels", ch, "messages"], true) = (method, &segs[..], s.plugins.message_logger) { messages::history(&mut v, ch, query, &app.st()) }
    if let ["users", "@me", "settings-proto", "2"] = segs[..] { app.note_favorites(&v["settings"], method == Method::GET) }
    guarded("api", || {
        let mut st = app.st();
        if let (["channels", ch, "messages"], &Method::GET) = (&segs[..], method) { st.screen = st.channel_guild.get(*ch).cloned().unwrap_or_default(); st.dm = st.dms.contains(*ch) }
        rewrite(&mut v, s, &mut st, None);
        app.recolor(&mut st);
        match &segs[..] {
            ["users", id, "profile"] => badges::profile(&mut v, id),
            ["users", "@me", "settings-proto", ..] if s.plugins.volume_booster => volume::incoming(&mut v["settings"], &app.s().boosted_volumes),
            _ => {}
        }
        v
    })
}

// ---- gateway ----

async fn gateway(app: Shared, client: WebSocket, host: String, query: String, headers: HeaderMap) -> Result<()> {
    let q = |k: &str| query.split('&').find_map(|p| p.strip_prefix(k)?.strip_prefix('=')).map(str::to_string);
    let compress = q("compress");
    let json_wire = q("encoding").is_none_or(|e| e == "json");
    let mut codec = Codec::new(compress.as_deref());
    if !json_wire || codec.is_err() { eprintln!("gateway: unknown wire format ({query}); plugins that need live data are off") }
    let transparent = !json_wire || codec.is_err();

    let mut req = format!("{host}/?{query}").into_client_request()?;
    req.headers_mut().extend(headers);
    let cfg = tungstenite::protocol::WebSocketConfig::default().max_message_size(Some(1 << 28)).max_frame_size(Some(1 << 28));
    let (up, _) = tokio_tungstenite::connect_async_with_config(req, Some(cfg), false).await?;
    let ((mut up_tx, mut up_rx), (mut cl_tx, mut cl_rx)) = (up.split(), client.split());

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, mut injected) = unbounded_channel::<Value>();
    let (ask, mut asked) = unbounded_channel::<Value>();
    if !transparent { *app.up.lock().unwrap() = Some(ask) }
    app.clients.lock().unwrap().insert(id, tx);
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut ready = false;
    let mut waiting: Vec<Value> = vec![];

    let r: Result<()> = async { loop { tokio::select! {
        m = up_rx.next() => {
            let Some(m) = m else { break };
            let data = match m? {
                Message::Binary(b) => b, Message::Text(t) => Bytes::from(t),
                Message::Close(c) => { let c = c.map(|c| ws::CloseFrame { code: c.code.into(), reason: c.reason.as_str().into() }); cl_tx.send(ws::Message::Close(c)).await.ok(); break }
                Message::Ping(p) => { up_tx.send(Message::Pong(p)).await?; continue }
                _ => continue,
            };
            if transparent { cl_tx.send(ws::Message::Binary(data)).await?; continue }
            let codec = codec.as_mut().unwrap();
            let Some(plain) = codec.inflate(&data)? else { continue };
            let events = match serde_json::from_slice::<Value>(&plain) {
                Ok(v) => { let s = app.s(); if matches!(v.s("t"), Some("READY" | "RESUMED")) { ready = true } let keep = v.clone(); let e = guarded("gateway", || dispatch(&app, &s, v)).unwrap_or_else(|| vec![keep]); app.show_icons(&s); e }
                Err(_) => { send(&mut cl_tx, codec, &plain).await?; continue }
            };
            for e in events { send(&mut cl_tx, codec, e.to_string().as_bytes()).await?; }
            if ready { for e in waiting.drain(..) { send(&mut cl_tx, codec, e.to_string().as_bytes()).await?; } }
        }
        Some(mut e) = injected.recv() => {
            if transparent { continue }
            // `s` is Discord's numbering; the client only reads it from Discord's own events.
            e["s"] = Value::Null;
            if ready { send(&mut cl_tx, codec.as_mut().unwrap(), e.to_string().as_bytes()).await? } else { waiting.push(e) }
        }
        Some(q) = asked.recv() => if ready { up_tx.send(Message::Text(q.to_string().into())).await? },
        m = cl_rx.next() => {
            let Some(Ok(m)) = m else { break };
            match m {
                ws::Message::Text(t) => { let t = client_frame(&app, t.as_str()).unwrap_or_else(|| t.to_string()); up_tx.send(Message::Text(t.into())).await? }
                ws::Message::Binary(b) => up_tx.send(Message::Binary(b)).await?,
                ws::Message::Close(c) => { let c = c.map(|c| tungstenite::protocol::CloseFrame { code: c.code.into(), reason: c.reason.as_str().into() }); up_tx.send(Message::Close(c)).await.ok(); break }
                _ => {}
            }
        }
        _ = tick.tick() => { let s = app.s(); app.show_icons(&s) }
    } } Ok(()) }.await;
    app.clients.lock().unwrap().remove(&id);
    r
}

async fn send(tx: &mut (impl SinkExt<ws::Message, Error = axum::Error> + Unpin), codec: &mut Codec, plain: &[u8]) -> Result<()> {
    let m = if codec.is_plain() { ws::Message::Text(std::str::from_utf8(plain)?.into()) } else { ws::Message::Binary(codec.deflate(plain)?.into()) };
    Ok(tx.send(m).await?)
}

/// What the client tells Discord. `None` means "send it as it was".
fn client_frame(app: &App, text: &str) -> Option<String> {
    let mut v: Value = serde_json::from_str(text).ok()?;
    match v["op"].as_u64()? {
        // The client offers its cached servers so Discord can send only differences. The plugins need
        // the whole thing, and the cache holds rewritten data, so ask for everything, like a client without a cache.
        2 => { let c = v.get_mut("d")?.get_mut("client_state")?; c["guild_versions"] = json!({}); Some(v.to_string()) }
        14 | 36 | 37 => {
            let mut st = app.st();
            if let Some((g, _)) = v["d"]["subscriptions"].as_object().and_then(|s| s.iter().find(|(_, x)| x["channels"].as_object().is_some_and(|c| !c.is_empty()))) { st.subscribed = Some(g.clone()); st.dm = false; app.on_screen(Some(g.clone()), &mut st) }
            channels::strip_hidden(v.get_mut("d")?, &st);
            Some(v.to_string())
        }
        _ => None,
    }
}

/// FakeNitro: an account without Nitro looks like it has it.
fn pretend(app: &App, s: &Settings, st: &State, user: &mut Value) {
    let on = s.plugins.fake_nitro && st.premium == 0;
    if on { user["premium_type"] = 2.into() }
    let mut l = app.stream.lock().unwrap();
    if l.0.is_empty() || l.1 == on { return }
    match crate::launch::change(app.pid.load(Ordering::Relaxed), &l.0) {
        // The next change goes back.
        Ok(()) => { l.1 = on; for p in &mut l.0 { std::mem::swap(&mut p.old, &mut p.new) } }
        Err(e) => eprintln!("stream quality: {e:#}"),
    }
}

fn ready(app: &App, s: &Settings, d: &mut Value, st: &mut State) {
    let (users, auth) = (std::mem::take(&mut st.users), std::mem::take(&mut st.auth));
    // A new session replaces everything Discord sends again; the logger's messages stay.
    let old = std::mem::take(st);
    *st = State { users, shown: old.shown, auth, open: old.open, red: old.red, names_everywhere: old.names_everywhere, reply_default: old.reply_default, renamed: old.renamed, nicknames: old.nicknames, messages: old.messages, order: old.order, deleted: old.deleted, plain: old.plain, deleted_by_channel: old.deleted_by_channel, edits: old.edits, faked: old.faked, local: old.local, unknown_users: old.unknown_users, gone: old.gone, ..Default::default() };
    st.me = d["user"].s("id").unwrap_or("").into();
    st.premium = d["user"]["premium_type"].as_u64().unwrap_or(0);
    for u in d.list("users") { st.note_user(u) }
    let g = &d["user_guild_settings"];
    for e in g.as_array().unwrap_or(&g["entries"].as_array().unwrap_or(&vec![])) { channels::note_muted(e, st) }
    // Friends may have lost their nicknames meanwhile.
    for id in std::mem::take(&mut st.nicknames).into_keys() { st.renamed.insert(id); }
    for r in d.list("relationships") { st.note_relation(r); app.request(r) }
    st.dms = d.list("private_channels").iter().filter_map(|c| c.s("id").map(Into::into)).collect();
    if let Some(u) = d.s("resume_gateway_url") { st.resume_host = Some(u.trim_end_matches('/').into()); d["resume_gateway_url"] = format!("ws://127.0.0.1:{}/{}/resume", app.port, app.key).into() }
    let mine: Vec<Vec<String>> = d.list("merged_members").iter().map(|m| m.as_array().and_then(|m| m.iter().find(|m| m.s("user_id") == Some(&st.me))).map(role_ids).unwrap_or_default()).collect();
    if let Some(gs) = d.get_mut("guilds").and_then(Value::as_array_mut) {
        for (i, g) in gs.iter_mut().enumerate() {
            st.note_guild(g);
            if let (Some(r), Some(e)) = (mine.get(i), g.s("id").and_then(|id| st.guilds.get_mut(id))) { if !r.is_empty() { e.my_roles = r.clone() } }
            channels::guild(g, s, st);
        }
    }
    if s.plugins.phoenix_access && access::grant(d, &st.me, &app.rollout.read().unwrap()) { eprintln!("this account isn't in the native client's rollout; added it locally") }
    if s.plugins.voice_messages { if let Some(n) = app.recorder.read().unwrap().as_ref() { access::grant(d, &st.me, std::slice::from_ref(n)); } }
    if s.plugins.volume_booster { volume::incoming(&mut d["user_settings_proto"], &s.boosted_volumes) }
    people::sort_requests(d, s);
    people::sessions(d.list("sessions"), st);
    pretend(app, s, st, &mut d["user"]);
    if s.plugins.experiments { for k in ["flags", "public_flags"] { d["user"][k] = (d["user"][k].as_u64().unwrap_or(0) | 1).into() } }
}

/// One event from Discord to the events the client gets.
fn dispatch(app: &Shared, s: &Settings, mut v: Value) -> Vec<Value> {
    if v["op"] != 0 { return vec![v] }
    let t = v.s("t").unwrap_or("").to_string();
    // An answer to cutecord, which the client never asked for.
    if t == "GUILD_MEMBERS_CHUNK" { if let Some(tx) = v["d"].s("nonce").and_then(|n| app.asked.lock().unwrap().get(n).cloned()) { let _ = tx.send(v["d"].take()); return vec![] } }
    if let Some(by) = match t.as_str() { "MESSAGE_REACTION_ADD" => Some(1), "MESSAGE_REACTION_REMOVE" => Some(-1), "MESSAGE_REACTION_REMOVE_ALL" | "MESSAGE_REACTION_REMOVE_EMOJI" => Some(0), _ => None } {
        { let mut st = app.st(); st.note_user(&v["d"]["member"]["user"]); st.react(&v["d"], by); }
        reacted::changed(app, &v["d"], by);
    }
    let mut st = app.st();
    let st = &mut *st;
    let mut after = vec![];
    let gid = v["d"].s("guild_id").map(str::to_string);
    if t == "USER_SETTINGS_PROTO_UPDATE" && v["d"]["settings"]["type"] == 2 { app.note_favorites(&v["d"]["settings"]["proto"], v["d"]["partial"] != true) }
    {
        let d = &mut v["d"];
        match t.as_str() {
            "READY" => {
                let was = st.me.clone();
                ready(app, s, d, st);
                // Discord goes home after it switched.
                if s.plugins.keep_current_channel { if let Some((g, ch)) = kept(&was, d, st) { app.go_to(&g, &ch, Duration::from_millis(1500)) } }
                if s.plugins.role_color_everywhere { colors::merged(d, st) }
            }
            "READY_SUPPLEMENTAL" => { for g in d.list("guilds") { for x in g.list("voice_states") { st.voice(x, false) } } if s.plugins.role_color_everywhere { colors::merged(d, st) } }
            "USER_SETTINGS_PROTO_UPDATE" if s.plugins.volume_booster => volume::incoming(&mut d["settings"]["proto"], &s.boosted_volumes),
            "GUILD_CREATE" => { st.note_guild(d); channels::guild(d, s, st) }
            "GUILD_UPDATE" => st.note_guild(d),
            "GUILD_DELETE" => { if d["unavailable"] != true { if let Some(id) = d.s("id") { st.guilds.remove(id); } } }
            "CHANNEL_CREATE" if gid.is_none() => if let Some(id) = d.s("id") { st.dms.insert(id.into()); },
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => if let (Some(g), Some(id)) = (&gid, d.s("id").map(str::to_string)) {
                st.channel_guild.insert(id.clone(), g.clone());
                if let Some(n) = d.s("name") { st.channel_names.insert(id.clone(), n.into()); }
                if let Some(x) = st.guilds.get_mut(g) { x.channels.insert(id, d.clone()); }
                *d = channels::view(d, g, s, st);
            },
            "CHANNEL_DELETE" => if let (Some(g), Some(id)) = (&gid, d.s("id")) { if let Some(x) = st.guilds.get_mut(g) { x.channels.remove(id); } st.hidden.remove(id); },
            "THREAD_CREATE" => if let (Some(g), Some(id)) = (&gid, d.s("id")) { st.channel_guild.insert(id.into(), g.clone()); },
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => if let Some(g) = &gid {
                if let (Some(x), Some(id)) = (st.guilds.get_mut(g), d["role"].s("id")) { x.roles.insert(id.into(), d["role"].clone()); }
                st.recolor.insert((g.clone(), String::new()));
                after = channels::refresh(g, s, st);
            },
            "GUILD_ROLE_DELETE" => if let Some(g) = &gid { if let (Some(x), Some(id)) = (st.guilds.get_mut(g), d.s("role_id")) { x.roles.remove(id); } st.recolor.insert((g.clone(), String::new())); after = channels::refresh(g, s, st) },
            "GUILD_MEMBER_UPDATE" if d["user"].s("id") == Some(&st.me) => if let Some(g) = &gid { if let Some(x) = st.guilds.get_mut(g) { x.my_roles = role_ids(d) } after = channels::refresh(g, s, st) },
            "GUILD_MEMBER_LIST_UPDATE" => channels::member_list(d, st),
            "GUILD_EMOJIS_UPDATE" => if let Some(g) = &gid { for e in d.list("emojis") { if let Some(i) = e.s("id") { st.emojis.insert(i.into(), g.clone()); } } },
            "GUILD_STICKERS_UPDATE" => if let Some(g) = &gid { for x in d.list("stickers") { st.note_sticker(x, g) } },
            "USER_UPDATE" if d.s("id") == Some(&st.me) => {
                if let Some(p) = d["premium_type"].as_u64() { st.premium = p }
                pretend(app, s, st, d);
                if s.plugins.experiments { for k in ["flags", "public_flags"] { d[k] = (d[k].as_u64().unwrap_or(0) | 1).into() } }
            }
            "USER_GUILD_SETTINGS_UPDATE" => channels::note_muted(d, st),
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => { st.note_relation(d); app.request(d) }
            "RELATIONSHIP_REMOVE" => if let Some(id) = d.s("id") { st.relations.remove(id); st.call(id, None); app.since.lock().unwrap().set(id, None) },
            "VOICE_STATE_UPDATE" => st.note_voice(d),
            "SESSIONS_REPLACE" => people::sessions(d.as_array().map_or(&[], |a| a), st),
            "TYPING_START" => channels::typing_start(d, st),
            "MESSAGE_CREATE" => {
                if s.plugins.message_logger { messages::nonce(d, st) }
                if let (Some(c), Some(u)) = (d.s("channel_id"), d["author"].s("id")) { channels::typing_stop(c, u, st) }
            }
            "MESSAGE_DELETE" | "MESSAGE_DELETE_BULK" if s.plugins.message_logger => {
                let (keep, gone) = messages::deleted(d, s, st);
                // Before Discord draws them again.
                for marks in [&app.logged, &app.kept] { marks.lock().unwrap().add(keep.iter().filter_map(|m| match &m["id"] { Value::String(i) => Some(i), _ => None })) }
                let seq = v["s"].clone();
                let mut out: Vec<Value> = keep.into_iter().map(|mut m| { rewrite(&mut m, s, st, None); json!({ "op": 0, "t": "MESSAGE_UPDATE", "d": m }) }).collect();
                if !gone.is_empty() {
                    let mut d = json!({ "channel_id": v["d"]["channel_id"], "guild_id": v["d"]["guild_id"] });
                    if t == "MESSAGE_DELETE" { d["id"] = gone[0].clone().into() } else { d["ids"] = json!(gone) }
                    out.push(json!({ "op": 0, "t": t, "d": d }));
                }
                for o in &mut out { o["s"] = seq.clone() }
                return out;
            }
            _ => {}
        }
    }
    rewrite(&mut v["d"], s, st, gid.as_deref());
    app.recolor(st);
    let mut out = vec![v];
    for mut a in after { a["s"] = Value::Null; out.push(a) }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tracking_is_recognised_under_any_version() {
        for p in ["science", "metrics/v2", "metrics", "debug-logs/x"] { assert!(is_tracking(&p.split('/').collect::<Vec<_>>()), "{p}") }
        for p in ["users/@me", "channels/1/messages", "channels/1/science"] { assert!(!is_tracking(&p.split('/').collect::<Vec<_>>()), "{p}") }
    }
    #[test]
    fn another_account_keeps_the_channel_if_it_has_it() {
        let d = json!({ "private_channels": [{ "id": "7" }] });
        let mut st = State { me: "2".into(), ..Default::default() };
        for (c, g) in [("5", "9"), ("6", "9")] { st.channel_guild.insert(c.into(), g.into()); }
        st.hidden.insert("6".into());
        let mut at = |was: &str, open: Option<&str>| { st.open = open.map(Into::into); kept(was, &d, &st).map(|(g, c)| format!("{g}/{c}")) };
        assert_eq!((at("1", Some("5")), at("1", Some("7"))), (Some("9/5".into()), Some("@me/7".into())));
        // The same account again, the first one, and channels it can't see.
        assert_eq!([at("2", Some("5")), at("", Some("5")), at("1", None), at("1", Some("6")), at("1", Some("8"))], [const { None }; 5]);
        assert_eq!(channel_link("9", "5")[2], "discord://-/channels/9/5");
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
    #[test]
    fn the_gateway_hears_what_the_client_said() {
        let l = [("user-agent", "Discord"), ("origin", "http://127.0.0.1:5"), ("x-new", "1"), ("host", "127.0.0.1:5"), ("upgrade", "websocket"), ("connection", "Upgrade"), ("sec-websocket-key", "k"), ("sec-websocket-version", "13")];
        let h = |l: &[(&'static str, &'static str)]| l.iter().map(|(k, v)| (header::HeaderName::from_static(k), header::HeaderValue::from_static(v))).collect::<HeaderMap>();
        assert_eq!(gateway_headers(&h(&l)), h(&[("user-agent", "Discord"), ("origin", "https://discord.com"), ("x-new", "1")]));
    }
    /// Through the proxy to a stand-in for discord.com, which notes the path and headers of what it gets.
    #[tokio::test]
    async fn nothing_is_looked_up_before_the_mouse_rests_on_it() {
        const WHO: &str = "123456789012345678";
        const MISSING: &str = "223456789012345678";
        let seen: Arc<Mutex<Vec<(String, HeaderMap)>>> = Default::default();
        let log = seen.clone();
        let discord = Router::new().fallback(move |r: Request| { let log = log.clone(); async move {
            let at = r.uri().to_string();
            log.lock().unwrap().push((at.clone(), r.headers().clone()));
            let m = |id: &str| json!({ "id": id, "channel_id": "9", "content": format!("<@{WHO}>"), "author": { "id": "2", "username": "bob" }, "mentions": [] });
            let v = if at.contains("around=") { json!([m(MISSING)]) } else if at.contains("/users/") { json!({ "id": WHO, "username": "ann" }) }
                else { let mut a = m("5"); a["type"] = 19.into(); a["message_reference"] = json!({ "message_id": MISSING, "channel_id": "9" }); json!([a]) };
            ([(header::SET_COOKIE, "wide=1; Path=/; Domain=.discord.com"), (header::CONTENT_TYPE, "application/json")], v.to_string()).into_response()
        } });
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, discord).await.unwrap() });
        let mut app = App::new(Settings { plugins: crate::settings::Plugins { keep_current_channel: false, ..Default::default() }, ..Default::default() }, 1).unwrap();
        let a = Arc::get_mut(&mut app).unwrap();
        a.api = format!("http://discord.com:{}", at.port());
        a.http = reqwest::Client::builder().no_proxy().resolve("discord.com", at).cookie_provider(a.jar.clone()).build().unwrap();
        let (tx, mut told) = unbounded_channel();
        app.clients.lock().unwrap().insert(0, tx);
        let page = || async {
            let r = Request::builder().uri("/api/v9/channels/9/messages?limit=50").header("authorization", "t").header("origin", "http://127.0.0.1:1").header("x-installation-id", "i").header("cookie", "narrow=2").header("x-captcha-key", "k").body(Body::empty()).unwrap();
            let r = rest_call(app.clone(), "/api/v9/channels/9/messages".into(), r).await.unwrap();
            serde_json::from_slice::<Value>(&axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap()).unwrap()
        };
        assert!(page().await[0].get("referenced_message").is_none());
        dispatch(&app, &app.s(), json!({ "op": 0, "t": "MESSAGE_CREATE", "d": { "id": "6", "channel_id": "9", "content": format!("<@{WHO}>"), "author": { "id": "2", "username": "bob" }, "mentions": [] } }));
        page().await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(seen.lock().unwrap().len(), 2);
        // Twice, as when the mouse comes back before there's an answer.
        for _ in 0..2 { app.rest_on("9", "5") }
        // One may be told before the other is done.
        let m = tokio::time::timeout(Duration::from_secs(5), async { loop { let m = told.recv().await.unwrap(); if !m["d"].list("mentions").is_empty() { break m } } }).await.unwrap();
        assert_eq!((&m["t"], &m["d"]["mentions"][0]["username"], &m["d"]["referenced_message"]["id"]), (&json!("MESSAGE_UPDATE"), &json!("ann"), &json!(MISSING)));
        for i in ["5", "6", "7"] { app.rest_on("9", i) }
        tokio::time::sleep(Duration::from_millis(700)).await;
        let seen = seen.lock().unwrap();
        let paths: Vec<_> = seen.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(paths[2..], [format!("/api/v9/channels/9/messages?limit=1&around={MISSING}"), format!("/api/v9/users/{WHO}")]);
        let has = |i: usize, k: &str| seen[i].1.get(k).map_or("", |v| v.to_str().unwrap()).to_string();
        let cookies = |i| { let mut c: Vec<_> = has(i, "cookie").split("; ").map(str::to_string).collect(); c.sort(); c };
        assert_eq!((cookies(0), cookies(1)), (vec!["narrow=2".to_string()], vec!["narrow=2".to_string(), "wide=1".into()]));
        // cutecord's own look like the client's, without what was only for that one.
        for i in [2, 3] { assert_eq!((cookies(i), has(i, "authorization"), has(i, "origin"), has(i, "x-installation-id"), has(i, "x-captcha-key")), (cookies(1), "t".into(), "https://discord.com".into(), "i".into(), String::new())) }
    }
    #[tokio::test]
    async fn ready_and_delete_flow() {
        let app = App::new(Settings { plugins: crate::settings::Plugins { experiments: true, keep_current_channel: false, ..Default::default() }, ..Default::default() }, 1).unwrap();
        let s = app.s();
        let r = dispatch(&app, &s, json!({ "op": 0, "s": 1, "t": "READY", "d": { "user": { "id": "1", "username": "me", "premium_type": 0, "flags": 0 }, "users": [{ "id": "2", "username": "bob" }], "resume_gateway_url": "wss://x.discord.gg", "guilds": [{ "id": "175928847299117063", "roles": [], "channels": [], "properties": { "owner_id": "2" }, "member_count": 3 }], "merged_members": [[{ "user_id": "1", "roles": ["8"] }, { "user_id": "2", "nick": "B" }]] } }));
        let d = &r[0]["d"];
        assert_eq!((&d["user"]["premium_type"], &d["user"]["flags"]), (&json!(2), &json!(1)));
        assert!(d.s("resume_gateway_url").unwrap().starts_with("ws://127.0.0.1:1/") && d["merged_members"][0][1]["nick"] == "B");
        assert_eq!(app.st().premium, 0);
        let m = json!({ "id": "9", "channel_id": "3", "content": "hey", "author": { "id": "2", "username": "bob" }, "mentions": [] });
        dispatch(&app, &s, json!({ "op": 0, "s": 2, "t": "MESSAGE_CREATE", "d": m }));
        let gone = json!({ "op": 0, "s": 3, "t": "MESSAGE_DELETE", "d": { "id": "9", "channel_id": "3" } });
        let r = dispatch(&app, &s, gone);
        assert!(r.len() == 1 && r[0]["t"] == "MESSAGE_UPDATE" && r[0]["s"] == 3 && r[0]["d"]["content"].as_str().unwrap().starts_with("hey\n-# deleted <t:"));
        // A new session keeps the log, and whether names are changed here.
        app.st().names_everywhere = true;
        dispatch(&app, &s, json!({ "op": 0, "s": 1, "t": "READY", "d": { "user": { "id": "1", "username": "me" } } }));
        assert!(app.st().deleted.contains_key("9") && app.st().names_everywhere);
        // Whether a private channel is on screen.
        dispatch(&app, &s, json!({ "op": 0, "t": "CHANNEL_CREATE", "d": { "id": "70", "type": 1 } }));
        let on = |ch: &str| { app.note_open(ch); app.st().dm };
        assert!(on("70") && !on("3"));
    }
}
