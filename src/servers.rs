//! The servers as Discord sent them, without any plugin's changes.
//!
//! When Discord logs in it names the version it has of each server, and gets only what changed since. The plugins
//! need whole servers, and what Discord has stored is what the plugins made of them. So cutecord keeps its own copy,
//! and the differences become whole servers here. The login itself is only read, never changed: when cutecord has no
//! good copy of a server, Discord gets what Discord's servers sent, and the plugins make do with what is known.
//! The copies start with the first login after cutecord is installed: Discord's cache is emptied once before it, so
//! the client itself logs in like a new one. It's emptied again when cutecord is removed, so nothing of it stays.

use crate::state::Json;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Up to 2 they were made with logins that cutecord changed, and Discord's cache wasn't emptied before.
const FORMAT: u64 = 3;
/// Copies of an account that isn't used any more are removed after this.
const DAYS: u64 = 90;
/// Discord's cache isn't emptied for copies that are out of date more often than this, in seconds.
const AGAIN: u64 = 86400;
/// This can be many megabytes.
const EVERY: Duration = Duration::from_secs(600);
const LISTS: [(&str, &str); 4] =
    [("channels", "deleted_channel_ids"), ("roles", "deleted_role_ids"), ("emojis", "deleted_emoji_ids"), ("stickers", "deleted_sticker_ids")];
/// What Discord sends anew with each login.
const NOW: [&str; 8] = ["threads", "members", "presences", "voice_states", "stage_instances", "activity_instances", "guild_scheduled_events", "last_messages"];
/// What's only said when it's so: without it, it isn't.
const FLAGS: [&str; 4] = ["unavailable", "geo_restricted", "has_threads_subscription", "unable_to_sync_deletes"];
/// How a whole server is marked. Always as in the last one Discord sent whole.
const MARKS: [&str; 3] = ["data_mode", "partial_updates", "channel_updates"];

#[derive(Clone)]
struct Kept {
    /// The server's own version, and those of its parts that came later. 0: something is missing in it, so it's only for the plugins.
    version: u64,
    parts: HashSet<u64>,
    base: Arc<str>,
    /// Events that aren't in `base` yet.
    later: Vec<(String, Value)>,
}

#[derive(Default, Clone)]
pub struct Servers {
    me: String,
    all: HashMap<String, Kept>,
    /// A channel's last message and last pin.
    last: HashMap<String, (Option<String>, Option<String>)>,
    /// The versions Discord named in its login.
    said: HashMap<String, u64>,
    /// The server that came before the login's answer.
    first: Option<String>,
    /// When Discord's cache was emptied for this account.
    emptied: u64,
    /// Discord only sent what changed in a server that there's no copy of.
    lost: bool,
    /// Between a login and its answer. Half of that isn't written down: Discord may never send the rest again.
    waiting: bool,
    dirty: bool,
    saved: Option<Instant>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
fn num(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
fn partial(g: &Value) -> bool {
    g["data_mode"] == "partial"
}
fn newer(a: &Option<String>, b: &Option<String>) -> bool {
    let n = |x: &Option<String>| x.as_ref().and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
    n(a) > n(b)
}

/// Puts an item with an id in place of the older one.
fn put(g: &mut Value, list: &str, item: &Value) -> Option<()> {
    let id = item.s("id")?;
    let l = g.get_mut(list)?.as_array_mut()?;
    match l.iter_mut().find(|x| x.s("id") == Some(id)) {
        Some(x) => {
            let mut new = item.clone();
            for k in ["last_message_id", "last_pin_timestamp"] {
                if new.get(k).is_none() {
                    if let Some(v) = x.get(k) {
                        new[k] = v.clone()
                    }
                }
            }
            *x = new;
        }
        None => l.push(item.clone()),
    }
    Some(())
}
fn remove(g: &mut Value, list: &str, ids: &[Value]) -> Option<()> {
    let ids: HashSet<&str> = ids.iter().filter_map(Value::as_str).collect();
    g.get_mut(list)?.as_array_mut()?.retain(|x| x.s("id").is_none_or(|i| !ids.contains(i)));
    Some(())
}

/// One event's change to a server. `None` if it isn't understood.
fn apply(g: &mut Value, t: &str, d: &Value) -> Option<()> {
    match t {
        "GUILD_UPDATE" => {
            for (k, v) in d.as_object()? {
                if ["id", "guild_id", "version", "guild_hashes", "data_mode"].contains(&&**k) {
                    continue;
                }
                if LISTS.iter().any(|(l, _)| l == k) {
                    if v.is_array() {
                        g[k] = v.clone()
                    }
                    continue;
                }
                if let Some(x) = g.get_mut("properties").and_then(|p| p.get_mut(k)) {
                    *x = v.clone()
                } else if let Some(x) = g.get_mut(k) {
                    *x = v.clone()
                } else if !v.is_null() {
                    return None;
                }
            }
        }
        "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            let mut c = d.clone();
            c.as_object_mut()?.shift_remove("guild_id");
            put(g, "channels", &c)?
        }
        // Discord only compares these with its own.
        "CHANNEL_SYNC" if d["integrity_check"] == true => {}
        "CHANNEL_SYNC" => {
            for c in d["channels"].as_array()? {
                let mut c = c.clone();
                c.as_object_mut()?.shift_remove("guild_id");
                put(g, "channels", &c)?
            }
        }
        "CHANNEL_DELETE" => remove(g, "channels", std::slice::from_ref(&d["id"]))?,
        "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => put(g, "roles", &d["role"])?,
        "GUILD_ROLE_DELETE" => remove(g, "roles", std::slice::from_ref(&d["role_id"]))?,
        "GUILD_EMOJIS_UPDATE" => g["emojis"] = d.get("emojis").filter(|x| x.is_array())?.clone(),
        "GUILD_STICKERS_UPDATE" => g["stickers"] = d.get("stickers").filter(|x| x.is_array())?.clone(),
        // Despite its name: what still exists. Everything else is gone, and a list that isn't there says nothing.
        "DELETED_ENTITY_IDS" => {
            for (l, _) in LISTS {
                if let Some(ids) = d[l].as_array() {
                    // @everyone always exists.
                    if l == "roles" && ids.is_empty() {
                        return None;
                    }
                    let ids: HashSet<&str> = ids.iter().filter_map(Value::as_str).collect();
                    g.get_mut(l)?.as_array_mut()?.retain(|x| x.s("id").is_some_and(|i| ids.contains(i)));
                }
            }
        }
        "VOICE_CHANNEL_STATUS_UPDATE" => {
            if let Some(c) = g.get_mut("channels")?.as_array_mut()?.iter_mut().find(|c| c.s("id").is_some() && c["id"] == d["id"]) {
                c["status"] = d["status"].clone()
            }
        }
        _ => return None,
    }
    Some(())
}
/// The versions an event brings.
fn versions(d: &Value) -> impl Iterator<Item = u64> + '_ {
    [&d["version"], &d["role"]["version"]].into_iter().chain(d.list("channels").iter().map(|c| &c["version"])).filter_map(num)
}

/// A whole server from what changed in it and the copy. `None` if that can't be done with certainty.
fn whole(old: &Value, g: &Value) -> Option<Value> {
    let mut new = g.clone();
    let (o, n) = (old.as_object()?, new.as_object_mut()?);
    let up = g.get("partial_updates").unwrap_or(&Value::Null);
    // Threads that aren't mentioned may be there or not.
    if o.get("threads").is_some_and(Value::is_array) && !g["threads"].is_array() {
        return None;
    }
    for (k, v) in o {
        if MARKS.contains(&&**k) || FLAGS.contains(&&**k) || LISTS.iter().any(|(l, _)| l == k) {
            continue;
        }
        if n.get(k).is_none_or(Value::is_null) {
            n.insert(k.clone(), v.clone());
        }
    }
    if let (Some(a), Some(b)) = (o.get("properties").and_then(Value::as_object), n.get_mut("properties").and_then(Value::as_object_mut)) {
        for (k, v) in a {
            if !b.contains_key(k) {
                b.insert(k.clone(), v.clone());
            }
        }
    }
    for (l, del) in LISTS {
        let sent = !g.list(l).is_empty();
        if sent && !(up.list(l).is_empty() && up.list(del).is_empty()) {
            return None;
        }
        if !sent {
            match o.get(l) {
                Some(x) => new[l] = x.clone(),
                None => continue,
            }
        }
        for x in up.list(l) {
            put(&mut new, l, x)?
        }
        if !up.list(del).is_empty() {
            remove(&mut new, l, up.list(del))?
        }
    }
    if up.as_object().is_some_and(|u| u.iter().any(|(k, v)| !v.is_null() && !LISTS.iter().any(|(a, b)| a == k || b == k))) {
        return None;
    }
    let times = match &g["channel_updates"] {
        Value::Null => &[][..],
        Value::Array(a) => a,
        _ => return None,
    };
    if !times.is_empty() {
        let by: HashMap<&str, &Value> = times.iter().filter_map(|t| Some((t.s("id")?, t))).collect();
        for c in new.get_mut("channels")?.as_array_mut()? {
            let Some(t) = c.s("id").and_then(|i| by.get(i)) else { continue };
            for k in ["last_message_id", "last_pin_timestamp"] {
                if let Some(v) = t.get(k).filter(|v| !v.is_null()) {
                    c[k] = v.clone()
                }
            }
        }
    }
    let n = new.as_object_mut()?;
    for k in MARKS {
        match o.get(k) {
            Some(v) => {
                n.insert(k.into(), v.clone());
            }
            None => {
                n.shift_remove(k);
            }
        }
    }
    good(&new).then_some(new)
}
/// Whether this is a server with everything in it.
fn good(g: &Value) -> bool {
    let Some(id) = g.s("id") else { return false };
    !partial(g)
        && g["properties"].is_object()
        && g["channels"].is_array()
        && g.list("channels").iter().all(|c| c.s("id").is_some())
        && g.list("roles").iter().any(|r| r.s("id") == Some(id))
}

impl Servers {
    pub fn stamp_channel(&self, c: &mut Value) {
        let Some((m, p)) = c.s("id").and_then(|i| self.last.get(i)) else { return };
        if m.is_some() && newer(m, &c.s("last_message_id").map(Into::into)) {
            c["last_message_id"] = json!(m)
        }
        if p.is_some() {
            c["last_pin_timestamp"] = json!(p)
        }
    }
    fn stamp(&self, g: &mut Value) {
        for c in g.get_mut("channels").and_then(Value::as_array_mut).into_iter().flatten() {
            self.stamp_channel(c)
        }
    }
    /// The server as it is now, and whether every event was understood.
    fn copy(&self, k: &Kept) -> Option<(Value, bool)> {
        let mut g: Value = serde_json::from_str(&k.base).ok()?;
        let mut all = true;
        for (t, d) in &k.later {
            all &= apply(&mut g, t, d).is_some()
        }
        self.stamp(&mut g);
        Some((g, all))
    }
    fn keep(&mut self, id: &str, g: &Value) {
        self.dirty = true;
        let version = num(&g["version"]).filter(|_| good(g));
        let Some(version) = version else {
            self.all.remove(id);
            return;
        };
        for c in g.list("channels") {
            if let Some(i) = c.s("id") {
                self.last.remove(i);
            }
        }
        let mut g = g.clone();
        for k in NOW {
            if g[k].is_array() {
                g[k] = json!([])
            } else if g[k].is_null() {
                if let Some(o) = g.as_object_mut() {
                    o.shift_remove(k);
                }
            }
        }
        self.all.insert(
            id.into(),
            Kept {
                version,
                parts: g.list("channels").iter().chain(g.list("roles")).filter_map(|x| num(&x["version"])).filter(|v| *v > version).collect(),
                base: g.to_string().into(),
                later: vec![],
            },
        );
    }
    /// Puts the events into the copies. Gives back what those were, and how many events went in.
    fn fold(&mut self) -> Vec<(String, Arc<str>, usize)> {
        let was: Vec<_> = self.all.iter().filter(|(_, k)| !k.later.is_empty()).map(|(id, k)| (id.clone(), k.base.clone(), k.later.len())).collect();
        for (id, ..) in &was {
            let Some((g, all)) = self.copy(&self.all[id]).filter(|g| good(&g.0)) else {
                self.all.remove(id);
                continue;
            };
            if let Some(k) = self.all.get_mut(id) {
                k.base = g.to_string().into();
                k.later.clear();
                if !all {
                    k.version = 0
                }
            }
        }
        was
    }

    /// Discord logs in: for which account, and with which versions of its servers.
    pub fn login(&mut self, d: &Value, dir: Option<&Path>) {
        let me = d.s("token").and_then(account).unwrap_or_default();
        if me != self.me {
            if let Some(d) = dir {
                if !self.waiting {
                    self.fold();
                    self.write(d)
                }
                tidy(d)
            }
            *self = me.is_empty().then(Self::default).or_else(|| Self::load(dir?, &me)).unwrap_or_default();
            self.me = me;
            // From now on this account's cache isn't emptied any more, whatever happens.
            if let Some(d) = dir.filter(|d| !kept(d, &self.me)) {
                self.write(d)
            }
        }
        (self.waiting, self.first) = (true, None);
        self.fold();
        self.said = d["client_state"]["guild_versions"].as_object().into_iter().flatten().filter_map(|(id, v)| Some((id.clone(), num(v)?))).collect();
    }

    /// A server from Discord, made whole for the client if that's certain to be right. If not, it stays as it is, and what's
    /// known about the server, for the plugins, comes back.
    pub fn arrived(&mut self, g: &mut Value) -> Option<Value> {
        let id = g.s("id")?.to_string();
        if g["unavailable"] == true {
            return None;
        }
        if !partial(g) {
            self.keep(&id, g);
            return None;
        }
        let Some(k) = self.all.get(&id) else {
            (self.lost, self.dirty) = (true, true);
            return None;
        };
        let ((old, all), version) = (self.copy(k)?, k.version);
        // The differences start at the version Discord has.
        let fits = all && version > 0 && self.said.get(&id).is_some_and(|v| *v <= version || k.parts.contains(v));
        self.dirty = true;
        let Some(mut new) = whole(&old, g) else {
            eprintln!("a server's changes weren't understood");
            if let Some(k) = self.all.get_mut(&id) {
                k.version = 0
            }
            return Some(old);
        };
        // Any number will do where there's none: the copy isn't for the client then.
        if num(&new["version"]).is_none() {
            new["version"] = version.max(1).into()
        }
        self.keep(&id, &new);
        // Something may be in the copy that's gone, which Discord finds out by itself.
        if !fits || g["unable_to_sync_deletes"] == true {
            if let Some(k) = self.all.get_mut(&id) {
                k.version = 0
            }
        }
        if !fits {
            return Some(new);
        }
        *g = new;
        None
    }

    /// The login's answer won't mention this server. Gives back whose login it is.
    pub fn first(&mut self, id: &str) -> String {
        self.first = Some(id.into());
        self.me.clone()
    }

    /// Something else happened in a server.
    pub fn event(&mut self, t: &str, d: &Value) {
        match t {
            "MESSAGE_CREATE" => self.seen(d.s("channel_id").filter(|_| d.s("guild_id").is_some()), d.s("id"), None),
            "CHANNEL_PINS_UPDATE" => {
                if d.s("guild_id").is_some() {
                    self.seen(d.s("channel_id"), None, d.s("last_pin_timestamp"))
                }
            }
            "CHANNEL_UNREAD_UPDATE" | "PASSIVE_UPDATE_V2" => {
                for k in ["channel_unread_updates", "updated_channels"] {
                    for c in d.list(k) {
                        self.seen(c.s("id"), c.s("last_message_id"), c.s("last_pin_timestamp"))
                    }
                }
            }
            "GUILD_DELETE" => {
                if d["unavailable"] != true {
                    if let Some(id) = d.s("id") {
                        self.dirty |= self.all.remove(id).is_some()
                    }
                }
            }
            "GUILD_UPDATE"
            | "CHANNEL_CREATE"
            | "CHANNEL_UPDATE"
            | "CHANNEL_SYNC"
            | "CHANNEL_DELETE"
            | "GUILD_ROLE_CREATE"
            | "GUILD_ROLE_UPDATE"
            | "GUILD_ROLE_DELETE"
            | "GUILD_EMOJIS_UPDATE"
            | "GUILD_STICKERS_UPDATE"
            | "DELETED_ENTITY_IDS"
            | "VOICE_CHANNEL_STATUS_UPDATE" => {
                let Some(k) = d.s("guild_id").or(d.s("id").filter(|_| t == "GUILD_UPDATE")).and_then(|g| self.all.get_mut(g)) else { return };
                k.parts.extend(versions(d));
                k.later.push((t.into(), d.clone()));
                self.dirty = true;
            }
            _ => {}
        }
    }
    fn seen(&mut self, ch: Option<&str>, m: Option<&str>, pin: Option<&str>) {
        let (m, pin) = (m.map(str::to_string), pin.map(str::to_string));
        self.dirty = true;
        let Some(ch) = ch else { return };
        let e = self.last.entry(ch.into()).or_default();
        if newer(&m, &e.0) {
            e.0 = m
        }
        if pin.is_some() {
            e.1 = pin
        }
    }
    /// After a login: only the servers this account is in.
    pub fn ready(&mut self, d: &Value) {
        // Written down right away: what comes with a login only comes once.
        (self.waiting, self.dirty, self.saved) = (false, true, None);
        let first = self.first.take();
        let here: HashSet<&str> = d.list("guilds").iter().filter_map(|g| g.s("id")).chain(first.as_deref()).collect();
        self.all.retain(|id, _| here.contains(&**id));
        // With every server just renewed, what's left is about threads and servers left behind.
        if !d.list("guilds").iter().any(|g| g["unavailable"] == true) {
            self.last.clear()
        }
    }

    pub fn due(&self) -> bool {
        self.dirty && !self.waiting && !self.me.is_empty() && self.saved.is_none_or(|t| t.elapsed() > EVERY)
    }

    /// Writes the copies down. Discord's events don't wait for it.
    pub fn save(this: &Mutex<Self>, dir: &Path) {
        let mut copy = {
            let mut s = lock(this);
            if !s.dirty || s.waiting || s.me.is_empty() {
                return;
            }
            (s.dirty, s.saved) = (false, Some(Instant::now()));
            s.clone()
        };
        let was = copy.fold();
        copy.write(dir);
        let mut s = lock(this);
        for (id, base, n) in was {
            let Some(k) = s.all.get_mut(&id).filter(|k| Arc::ptr_eq(&k.base, &base)) else { continue };
            match copy.all.remove(&id) {
                Some(new) => {
                    k.base = new.base;
                    if new.version == 0 {
                        k.version = 0
                    }
                    k.later.drain(..n);
                }
                None => {
                    s.all.remove(&id);
                }
            }
        }
    }
    /// A line about all of them, then two for each server.
    fn write(&self, dir: &Path) {
        static ONE: Mutex<()> = Mutex::new(());
        if self.me.is_empty() {
            return;
        }
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = json!({ "format": FORMAT, "when": now(), "emptied": self.emptied, "lost": self.lost, "last": self.last }).to_string();
        for (id, k) in self.all.iter() {
            out += &format!("\n{}\n{}", json!({ "id": id, "version": k.version, "parts": k.parts, "size": k.base.len() }), k.base)
        }
        let to = file(dir, &self.me);
        let r = std::fs::create_dir_all(dir).and_then(|_| {
            let tmp = to.with_extension("tmp");
            std::fs::write(&tmp, out)?;
            std::fs::rename(tmp, &to)
        });
        if let Err(e) = r {
            eprintln!("couldn't save the servers: {e}")
        }
    }
    fn load(dir: &Path, me: &str) -> Option<Self> {
        let t = std::fs::read_to_string(file(dir, me)).ok()?;
        let mut l = t.split('\n');
        let h: Value = serde_json::from_str(l.next()?).ok()?;
        if h["format"] != FORMAT {
            return None;
        }
        let mut s = Self {
            last: serde_json::from_value(h["last"].clone()).ok()?,
            emptied: h["emptied"].as_u64().unwrap_or(0),
            lost: h["lost"] == true,
            ..Default::default()
        };
        while let (Some(a), Some(b)) = (l.next(), l.next()) {
            let a: Value = serde_json::from_str(a).ok()?;
            if a["size"] != b.len() {
                return None;
            }
            s.all.insert(
                a.s("id")?.into(),
                Kept { version: a["version"].as_u64()?, parts: a.list("parts").iter().filter_map(Value::as_u64).collect(), base: b.into(), later: vec![] },
            );
        }
        Some(s)
    }
}

/// A panic elsewhere mustn't end Discord's events.
pub fn lock(s: &Mutex<Servers>) -> MutexGuard<'_, Servers> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}
/// Removes the copies nobody can use any more, such as those of an account that was logged out.
fn tidy(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = || f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() > DAYS * 86400);
        if ours(&f.file_name().to_string_lossy()) && old() {
            let _ = std::fs::remove_file(f.path());
        }
    }
}
/// Whether there are copies for an account that this version made, even if of no server yet.
fn kept(dir: &Path, me: &str) -> bool {
    let mut first = String::new();
    std::fs::File::open(file(dir, me)).is_ok_and(|f| std::io::BufRead::read_line(&mut std::io::BufReader::new(f), &mut first).is_ok())
        && serde_json::from_str::<Value>(&first).is_ok_and(|h| h["format"] == FORMAT)
}
/// Empties the cache Discord has for an account: the servers, channels and messages it stored, not the login. The next login
/// is then like one on a new PC. Not while Discord runs.
fn empty(cache: &Path) -> std::io::Result<()> {
    for n in ["cache.sqlite", "cache.sqlite-wal", "cache.sqlite-shm"] {
        match std::fs::remove_file(cache.join(n)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}
fn caches(store: &Path) -> Vec<(String, PathBuf)> {
    std::fs::read_dir(store)
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| (f.file_name().to_string_lossy().into_owned(), f.path()))
        .filter(|(n, p)| n.bytes().all(|b| b.is_ascii_digit()) && p.is_dir())
        .collect()
}
/// Whether some copies are missing, or aren't what Discord has. When it logged in without cutecord that's so for all of them, and what changed then
/// is never sent again: a channel that can be seen since would stay hidden.
fn behind(dir: &Path, me: &str) -> bool {
    Servers::load(dir, me).is_some_and(|s| (s.lost || s.all.values().any(|k| k.version == 0)) && now().saturating_sub(s.emptied) > AGAIN)
}
/// Before Discord starts: empties the cache of every account that cutecord has no copies for, or only old ones, so that Discord sends whole servers.
pub fn fresh(store: &Path, dir: &Path) {
    for (me, cache) in caches(store) {
        let new = Servers { me: me.clone(), emptied: now(), ..Default::default() };
        if kept(dir, &me) {
            if behind(dir, &me) {
                // The old copies are better than none if this doesn't work.
                match empty(&cache) {
                    Ok(()) => {
                        eprintln!("cutecord doesn't have all servers, so Discord's cache starts anew");
                        new.write(dir)
                    }
                    Err(e) => eprintln!("Discord's cache stays as it is: {e}"),
                }
            }
            continue;
        }
        // First the note that it was done. Without one it isn't.
        new.write(dir);
        if !kept(dir, &me) {
            continue;
        }
        match empty(&cache) {
            Ok(()) => eprintln!("Discord's cache starts anew"),
            Err(e) => eprintln!("Discord's cache stays as it is: {e}"),
        }
    }
}
/// Discord starts without what keeps hidden channels out of its requests: it shouldn't have them in its cache then.
pub fn unguarded(store: &Path, dir: &Path) {
    if std::fs::read_dir(dir).into_iter().flatten().flatten().any(|f| ours(&f.file_name().to_string_lossy())) {
        eprintln!("cutecord isn't in the connection, so Discord's cache starts anew: {}", forget(store, dir))
    }
}
/// When cutecord is removed: Discord's cache has what the plugins made of the servers, so it's emptied and the copies go. Whether that worked for all.
pub fn forget(store: &Path, dir: &Path) -> bool {
    // Each is tried, also after one that failed.
    let all = caches(store).iter().filter(|c| empty(&c.1).is_err()).count() == 0;
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if ours(&f.file_name().to_string_lossy()) || f.file_name() == "hidden.txt" {
            let _ = std::fs::remove_file(f.path());
        }
    }
    all
}
fn ours(name: &str) -> bool {
    name.strip_prefix("servers-").and_then(|n| n.strip_suffix(".txt").or(n.strip_suffix(".tmp"))).is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
}
fn file(dir: &Path, me: &str) -> PathBuf {
    dir.join(format!("servers-{me}.txt"))
}
/// The account's id. It's the first part of what Discord logs in with; the rest isn't looked at.
fn account(t: &str) -> Option<String> {
    use base64::Engine;
    let id = base64::engine::general_purpose::STANDARD_NO_PAD.decode(t.split('.').next()?.trim_end_matches('=')).ok()?;
    String::from_utf8(id).ok().filter(|i| i.len() > 14 && i.len() < 21 && i.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    const TOKEN: &str = "MTc1OTI4ODQ3Mjk5MTE3MDYz.a.b";
    fn chan(id: &str, name: &str, last: &str) -> Value {
        json!({ "id": id, "name": name, "type": 0, "last_message_id": last, "version": 5 })
    }
    fn full() -> Value {
        json!({ "id": "3", "version": 100, "data_mode": "full", "partial_updates": null, "member_count": 9, "joined_at": "a", "properties": { "name": "S", "icon": "x", "owner_id": "2" },
            "channels": [chan("10", "general", "50"), chan("11", "old", "51")], "roles": [{ "id": "3", "name": "@everyone" }, { "id": "30", "name": "mod" }],
            "emojis": [{ "id": "40", "name": "e" }], "stickers": [], "threads": [{ "id": "90" }], "presences": [] })
    }
    fn some() -> Value {
        json!({ "id": "3", "version": 120, "data_mode": "partial", "member_count": 10, "joined_at": "a", "properties": null, "channels": null, "roles": null, "emojis": null, "stickers": null, "threads": [],
            "partial_updates": { "channels": [chan("10", "chat", "50"), chan("12", "new", "60")], "deleted_channel_ids": ["11"], "roles": [], "deleted_role_ids": ["30"], "emojis": [{ "id": "41" }], "deleted_emoji_ids": [], "stickers": [], "deleted_sticker_ids": [] },
            "channel_updates": [{ "id": "10", "last_message_id": "70", "last_pin_timestamp": null }], "unable_to_sync_deletes": false })
    }
    fn login(s: &mut Servers, versions: Value, dir: Option<&Path>) {
        s.login(&json!({ "token": TOKEN, "client_state": { "guild_versions": versions, "highest_last_message_id": "999" } }), dir)
    }
    /// Whether the client got a whole server, and what the plugins got if that's something else.
    fn sent(s: &mut Servers, mut g: Value) -> (Option<Value>, Option<Value>) {
        let was = g.clone();
        let old = s.arrived(&mut g);
        ((g != was).then_some(g), old)
    }
    fn ids(g: &Value, l: &str) -> Vec<String> {
        g.list(l).iter().map(|x| x.s("id").unwrap().into()).collect()
    }
    #[test]
    fn differences_become_a_whole_server() {
        let mut s = Servers::default();
        login(&mut s, json!({ "3": 100 }), None);
        let mut g = full();
        assert!(s.arrived(&mut g).is_none() && g == full());
        s.ready(&json!({ "guilds": [g] }));
        login(&mut s, json!({ "3": 100, "4": 7 }), None);
        let mut g = some();
        assert!(s.arrived(&mut g).is_none());
        assert_eq!(
            (ids(&g, "channels"), ids(&g, "roles"), ids(&g, "emojis")),
            (vec!["10".into(), "12".into()], vec!["3".into()], vec!["40".into(), "41".into()])
        );
        assert_eq!(
            (&g["channels"][0]["name"], &g["channels"][0]["last_message_id"], &g["properties"]["name"], &g["member_count"], &g["version"]),
            (&json!("chat"), &json!("70"), &json!("S"), &json!(10), &json!(120))
        );
        // Marked the way Discord marks whole ones.
        assert!(
            g["data_mode"] == "full"
                && g.get("partial_updates") == Some(&Value::Null)
                && g.get("channel_updates").is_none()
                && g["threads"] == json!([])
                && g["presences"] == json!([])
        );
        assert_eq!(s.all["3"].version, 120);
    }
    #[test]
    fn a_copy_that_does_not_fit_is_only_for_the_plugins() {
        // Discord has a newer version than the copy, or none that is known.
        for said in [json!({ "3": 101 }), json!({ "3": "x" }), json!({})] {
            let mut s = Servers::default();
            login(&mut s, json!({}), None);
            s.arrived(&mut full());
            login(&mut s, said, None);
            let (client, plugins) = sent(&mut s, some());
            assert!(client.is_none() && ids(&plugins.unwrap(), "channels") == ["10", "12"]);
            // Still so at the next login, until the server comes whole again.
            login(&mut s, json!({ "3": 120 }), None);
            assert!(sent(&mut s, some()).0.is_none());
            s.arrived(&mut full());
            login(&mut s, json!({ "3": 100 }), None);
            assert!(sent(&mut s, some()).0.is_some());
        }
    }
    #[test]
    fn events_are_kept_too() {
        let mut s = Servers::default();
        login(&mut s, json!({}), None);
        s.arrived(&mut full());
        s.event("CHANNEL_UPDATE", &json!({ "guild_id": "3", "id": "10", "name": "renamed", "version": 130 }));
        s.event("CHANNEL_CREATE", &json!({ "guild_id": "3", "id": "13", "name": "13", "version": 131 }));
        s.event("CHANNEL_DELETE", &json!({ "guild_id": "3", "id": "11" }));
        s.event("GUILD_ROLE_UPDATE", &json!({ "guild_id": "3", "role": { "id": "30", "name": "admin", "version": 132 } }));
        s.event(
            "GUILD_UPDATE",
            &json!({ "id": "3", "name": "T", "icon": null, "emojis": [], "version": 133, "roles": [{ "id": "3" }, { "id": "30", "name": "admin" }] }),
        );
        s.event("MESSAGE_CREATE", &json!({ "guild_id": "3", "channel_id": "10", "id": "80" }));
        s.event("MESSAGE_CREATE", &json!({ "guild_id": "3", "channel_id": "10", "id": "79" }));
        s.event("PASSIVE_UPDATE_V2", &json!({ "guild_id": "3", "updated_channels": [{ "id": "13", "last_message_id": "85", "last_pin_timestamp": "p" }] }));
        for (v, fits) in [(90, true), (100, true), (130, true), (133, true), (134, false)] {
            let mut s = s.clone();
            login(&mut s, json!({ "3": v }), None);
            assert_eq!(sent(&mut s, json!({ "id": "3", "version": 134, "data_mode": "partial", "threads": [] })).0.is_some(), fits, "{v}");
        }
        login(&mut s, json!({ "3": 133 }), None);
        let mut g = json!({ "id": "3", "version": 133, "data_mode": "partial", "threads": [] });
        assert!(s.arrived(&mut g).is_none());
        assert_eq!(
            (ids(&g, "channels"), &g["channels"][0]["name"], &g["channels"][0]["last_message_id"], &g["channels"][1]["last_pin_timestamp"]),
            (vec!["10".into(), "13".into()], &json!("renamed"), &json!("80"), &json!("p"))
        );
        assert!(
            g["channels"][0].get("guild_id").is_none()
                && g["properties"] == json!({ "name": "T", "icon": null, "owner_id": "2" })
                && g["roles"][1]["name"] == "admin"
                && g["emojis"] == json!([])
        );
        s.event("GUILD_DELETE", &json!({ "id": "3", "unavailable": true }));
        assert!(!s.all.is_empty());
        s.event("GUILD_DELETE", &json!({ "id": "3" }));
        assert!(s.all.is_empty());
    }
    #[test]
    fn lists_of_what_exists() {
        let mut s = Servers::default();
        login(&mut s, json!({}), None);
        s.arrived(&mut full());
        login(&mut s, json!({ "3": 100 }), None);
        // Seen in Discord's own code: it keeps what's listed, and a list that is missing or null changes nothing.
        s.event("DELETED_ENTITY_IDS", &json!({ "guild_id": "3", "channels": ["10", "77"], "roles": ["3", "30"], "emojis": [], "stickers": null }));
        s.event("CHANNEL_SYNC", &json!({ "guild_id": "3", "channels": [{ "id": "10" }], "integrity_check": true }));
        let mut g = json!({ "id": "3", "version": 120, "data_mode": "partial", "threads": [] });
        assert!(s.arrived(&mut g).is_none());
        assert_eq!(
            (ids(&g, "channels"), ids(&g, "roles"), ids(&g, "emojis"), &g["channels"][0]["name"]),
            (vec!["10".into()], vec!["3".into(), "30".into()], vec![], &json!("general"))
        );
        s.event("CHANNEL_SYNC", &json!({ "guild_id": "3", "channels": [{ "id": "10", "name": "new" }], "integrity_check": false }));
        assert!(s.copy(&s.all["3"]).is_some_and(|(g, all)| all && g["channels"][0]["name"] == "new"));
        s.event("DELETED_ENTITY_IDS", &json!({ "guild_id": "3", "roles": [] }));
        assert!(s.copy(&s.all["3"]).is_some_and(|(g, all)| !all && !ids(&g, "roles").is_empty()));
    }
    #[test]
    fn what_is_not_understood_is_left_alone() {
        for (k, v) in [
            ("threads", Value::Null),
            ("channel_updates", json!({ "a": 1 })),
            ("partial_updates", json!({ "soundboard": [1] })),
            ("channels", json!([chan("10", "a", "1")])),
        ] {
            let mut s = Servers::default();
            login(&mut s, json!({ "3": 100 }), None);
            s.arrived(&mut full());
            let mut g = some();
            g[k] = v;
            let was = g.clone();
            // The plugins get the copy, Discord its own message.
            assert_eq!(s.arrived(&mut g).map(|o| o["properties"]["name"].clone()), Some(json!("S")), "{k}");
            assert!(g == was && s.all["3"].version == 0);
        }
        let mut s = Servers::default();
        let mut g = some();
        assert!(s.arrived(&mut g).is_none() && g == some());
        // After an event with something unknown the copy is still good for the plugins.
        let mut s = Servers::default();
        login(&mut s, json!({ "3": 100 }), None);
        s.arrived(&mut full());
        s.event("GUILD_UPDATE", &json!({ "id": "3", "brand_new": 1 }));
        s.fold();
        let (client, plugins) = sent(&mut s, some());
        assert!(client.is_none() && plugins.is_some());
        let mut away = json!({ "id": "3", "unavailable": true });
        assert!(s.arrived(&mut away).is_none() && away == json!({ "id": "3", "unavailable": true }));
    }
    #[test]
    fn what_is_gone_and_what_is_not_said_any_more() {
        // Discord couldn't say what's gone: it hears about it now, and the copy isn't used for it again.
        let mut s = Servers::default();
        login(&mut s, json!({ "3": 100 }), None);
        s.arrived(&mut full());
        let mut g = some();
        g["unable_to_sync_deletes"] = json!(true);
        assert!(s.arrived(&mut g).is_none() && g["unable_to_sync_deletes"] == true && g["data_mode"] == "full");
        login(&mut s, json!({ "3": 120 }), None);
        assert!(sent(&mut s, some()).0.is_none());
        // What isn't said any more isn't so any more.
        let mut s = Servers::default();
        login(&mut s, json!({ "3": 100 }), None);
        let mut g = full();
        for k in FLAGS {
            if k != "unavailable" {
                g[k] = json!(true)
            }
        }
        s.arrived(&mut g);
        let mut g = some();
        g.as_object_mut().unwrap().shift_remove("unable_to_sync_deletes");
        assert!(s.arrived(&mut g).is_none() && FLAGS.iter().all(|k| g.get(k).is_none()));
    }
    #[test]
    fn without_the_connection_the_cache_is_emptied_once() {
        let d = std::env::temp_dir().join(format!("cutecord-unguarded-{}", std::process::id()));
        let (store, dir) = (d.join("store"), d.join("dir"));
        let cache = store.join("175928847299117063").join("cache.sqlite");
        std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
        let fill = || std::fs::write(&cache, "x").unwrap();
        // cutecord never ran with it.
        fill();
        unguarded(&store, &dir);
        assert!(cache.exists());
        fresh(&store, &dir);
        assert!(!cache.exists());
        fill();
        unguarded(&store, &dir);
        assert!(!cache.exists());
        // Later starts without it leave it alone, and the next with it begins anew, once.
        fill();
        unguarded(&store, &dir);
        assert!(cache.exists());
        fresh(&store, &dir);
        assert!(!cache.exists());
        fill();
        fresh(&store, &dir);
        assert!(cache.exists());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn a_login_is_written_down_whole() {
        let d = std::env::temp_dir().join(format!("cutecord-login-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (s, me) = (Mutex::new(Servers::default()), "175928847299117063");
        login(&mut lock(&s), json!({}), Some(&d));
        lock(&s).arrived(&mut full());
        // Another may come: nothing yet, also if Discord ends now.
        assert!(!lock(&s).due());
        Servers::save(&s, &d);
        assert!(Servers::load(&d, me).unwrap().all.is_empty());
        lock(&s).ready(&json!({ "guilds": [full()] }));
        assert!(lock(&s).due());
        Servers::save(&s, &d);
        assert!(Servers::load(&d, me).unwrap().all.contains_key("3") && !behind(&d, me));
        // Only what changed in a server without a copy: that's noted, and mended before a later start.
        login(&mut lock(&s), json!({ "4": 5 }), Some(&d));
        assert!(lock(&s).arrived(&mut json!({ "id": "4", "version": 6, "data_mode": "partial", "threads": [] })).is_none());
        lock(&s).ready(&json!({ "guilds": [{ "id": "3" }, { "id": "4" }] }));
        Servers::save(&s, &d);
        assert!(behind(&d, me));
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn copies_that_are_behind_are_made_anew() {
        let d = std::env::temp_dir().join(format!("cutecord-behind-{}", std::process::id()));
        let (store, dir, me) = (d.join("store"), d.join("dir"), "175928847299117063");
        let cache = store.join(me).join("cache.sqlite");
        std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
        let start = |old: bool| {
            std::fs::write(&cache, "x").unwrap();
            if old {
                let mut s = Servers::load(&dir, me).unwrap();
                (s.me, s.emptied) = (me.into(), s.emptied - AGAIN - 1);
                s.write(&dir);
            }
            fresh(&store, &dir);
            !cache.exists()
        };
        // One session: Discord names a version, and gets the server whole or only what changed.
        let session = |v: Value, mut g: Value| {
            let mut s = Servers::default();
            login(&mut s, v, Some(&dir));
            s.arrived(&mut g);
            s.fold();
            s.write(&dir);
            s.copy(&s.all["3"]).unwrap().0
        };
        assert!(start(false));
        session(json!({}), full());
        // Good copies stay, however old.
        assert!(!start(true));
        // Discord was open without cutecord and has a newer version. What changed until then isn't in the copy.
        let hears = json!({ "id": "3", "version": 160, "data_mode": "partial", "threads": [] });
        session(json!({ "3": 150 }), hears);
        assert_eq!(Servers::load(&dir, me).unwrap().all["3"].version, 0);
        assert!(start(false));
        // Then everything comes whole, and it's good again.
        let mut g = full();
        g["channels"][1]["name"] = json!("seen now");
        assert_eq!(session(json!({}), g)["channels"][1]["name"], "seen now");
        assert!(!start(true));
        // Not again and again.
        session(json!({ "3": 150 }), json!({ "id": "3", "version": 160, "data_mode": "partial", "threads": [] }));
        Servers { me: me.into(), emptied: now(), ..Servers::load(&dir, me).unwrap() }.write(&dir);
        assert!(!start(false) && start(true));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn the_cache_is_emptied_once_and_when_cutecord_goes() {
        let dir = std::env::temp_dir().join(format!("cutecord-servers-fresh-{}", std::process::id()));
        let (store, me) = (dir.join("store"), "175928847299117063");
        let cache = store.join(me);
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::create_dir_all(store.join("other")).unwrap();
        let fill = || {
            for f in ["cache.sqlite", "cache.sqlite-wal", "keep"] {
                std::fs::write(cache.join(f), "x").unwrap()
            }
        };
        let there = || {
            let mut l: Vec<_> = std::fs::read_dir(&cache).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            l.sort();
            l
        };
        // Copies from before count as none.
        std::fs::write(file(&dir, me), json!({ "format": 2 }).to_string()).unwrap();
        fill();
        fresh(&store, &dir);
        assert_eq!(there(), ["keep"]);
        fill();
        for _ in 0..3 {
            fresh(&store, &dir)
        }
        assert_eq!(there().len(), 3);
        // A login alone is enough of a note.
        std::fs::remove_file(file(&dir, me)).unwrap();
        login(&mut Servers::default(), json!({}), Some(&dir));
        fresh(&store, &dir);
        assert_eq!(there().len(), 3);
        std::fs::write(dir.join("hidden.txt"), "").unwrap();
        std::fs::write(dir.join("settings.toml"), "").unwrap();
        assert!(
            forget(&store, &dir) && there() == ["keep"] && !file(&dir, me).exists() && !dir.join("hidden.txt").exists() && dir.join("settings.toml").exists()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn events_while_saving() {
        let dir = std::env::temp_dir().join(format!("cutecord-servers-saving-{}", std::process::id()));
        let mut s = Servers::default();
        login(&mut s, json!({}), None);
        s.arrived(&mut full());
        let s = Mutex::new(s);
        std::thread::scope(|t| {
            t.spawn(|| {
                for i in 0..400 {
                    lock(&s).event("CHANNEL_CREATE", &json!({ "guild_id": "3", "id": format!("5{i}"), "version": 200 + i }));
                }
            });
            for _ in 0..40 {
                lock(&s).dirty = true;
                Servers::save(&s, &dir)
            }
        });
        let s = s.into_inner().unwrap();
        let l = ids(&s.copy(&s.all["3"]).unwrap().0, "channels");
        assert!(l.len() == 402 && l[2..].iter().enumerate().all(|(i, x)| *x == format!("5{i}")));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn little_is_left_on_the_disk() {
        let dir = std::env::temp_dir().join(format!("cutecord-servers-disk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (n, days) in [("servers-1.txt", 91), ("servers-2.tmp", 91), ("servers-3.txt", 8), ("servers-x.txt", 91), ("other.txt", 91)] {
            std::fs::File::create(dir.join(n)).unwrap().set_modified(SystemTime::now() - Duration::from_secs(days * 86400)).unwrap();
        }
        let mut s = Servers::default();
        login(&mut s, json!({}), Some(&dir));
        let mut l: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        l.sort();
        assert_eq!(l, ["other.txt", "servers-175928847299117063.txt", "servers-3.txt", "servers-x.txt"]);
        // Nothing of direct messages, and nothing about threads after a login.
        let mut g = full();
        s.arrived(&mut g);
        s.event("MESSAGE_CREATE", &json!({ "channel_id": "777", "id": "90" }));
        s.event("CHANNEL_PINS_UPDATE", &json!({ "channel_id": "777", "last_pin_timestamp": "p" }));
        assert!(s.last.is_empty());
        s.event("MESSAGE_CREATE", &json!({ "guild_id": "3", "channel_id": "888", "id": "91" }));
        s.ready(&json!({ "guilds": [g, { "id": "4", "unavailable": true }] }));
        assert_eq!(s.last.len(), 1);
        s.ready(&json!({ "guilds": [g] }));
        assert!(s.last.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn the_first_server_keeps_its_copy() {
        let mut s = Servers::default();
        login(&mut s, json!({}), None);
        assert_eq!(s.first("3"), "175928847299117063");
        s.arrived(&mut full());
        s.ready(&json!({ "guilds": [] }));
        assert!(s.all.contains_key("3"));
        // So what changed in it can be made whole the next time.
        login(&mut s, json!({ "3": 100 }), None);
        s.first("3");
        let mut g = some();
        assert!(s.arrived(&mut g).is_none() && ids(&g, "channels") == ["10", "12"] && !s.lost);
        s.ready(&json!({ "guilds": [] }));
        // Without it, the account isn't in that server anymore.
        login(&mut s, json!({ "3": 120 }), None);
        s.ready(&json!({ "guilds": [] }));
        assert!(s.all.is_empty());
    }
    #[test]
    fn copies_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("cutecord-servers-{}", std::process::id()));
        let mut s = Servers::default();
        login(&mut s, json!({}), Some(&dir));
        s.arrived(&mut full());
        s.ready(&json!({ "guilds": [full()] }));
        s.event("CHANNEL_UPDATE", &json!({ "guild_id": "3", "id": "10", "name": "line\nbreak", "version": 130 }));
        s.event("MESSAGE_CREATE", &json!({ "guild_id": "3", "channel_id": "10", "id": "80" }));
        assert!(s.due());
        let s = Mutex::new(s);
        Servers::save(&s, &dir);
        assert!(!lock(&s).due() && lock(&s).all["3"].later.is_empty());
        let mut s = Servers::default();
        login(&mut s, json!({ "3": 130 }), Some(&dir));
        let mut g = some();
        assert!(s.arrived(&mut g).is_none() && ids(&g, "channels") == ["10", "12"]);
        // Broken, or of before: as without copies.
        let f = file(&dir, "175928847299117063");
        let t = std::fs::read_to_string(&f).unwrap();
        for bad in [t.replacen("\"format\":3", "\"format\":2", 1), t[..t.len() / 2].to_string(), "x".into()] {
            std::fs::write(&f, bad).unwrap();
            let mut s = Servers::default();
            login(&mut s, json!({ "3": 130 }), Some(&dir));
            let mut g = some();
            assert!(s.arrived(&mut g).is_none() && g == some());
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(account("mfa.abc").is_none() && account("t").is_none());
    }
}
