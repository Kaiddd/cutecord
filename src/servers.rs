//! The servers as Discord sent them, without any plugin's changes.
//!
//! When Discord logs in it names the version it has of each server, and gets only what changed since. The plugins
//! need whole servers, and what Discord has stored is what the plugins made of them. So cutecord keeps its own copy:
//! Discord logs in the way it always does, and the differences become whole servers here. A server cutecord has no
//! good copy of is left out of that list, and Discord sends it whole, as it does after a server was joined elsewhere.

use crate::state::Json;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How old a copy may be.
const DAYS: u64 = 7;
/// How long whole servers are asked for after something arrived that isn't understood.
const ODD_DAYS: u64 = 14;
const EVERY: Duration = Duration::from_secs(300);
const LISTS: [(&str, &str); 4] = [("channels", "deleted_channel_ids"), ("roles", "deleted_role_ids"), ("emojis", "deleted_emoji_ids"), ("stickers", "deleted_sticker_ids")];
/// What Discord sends anew with each login.
const NOW: [&str; 8] = ["threads", "members", "presences", "voice_states", "stage_instances", "activity_instances", "guild_scheduled_events", "last_messages"];
/// How a whole server is marked. Always as in the last one Discord sent whole.
const MARKS: [&str; 3] = ["data_mode", "partial_updates", "channel_updates"];

#[derive(Clone)]
struct Kept {
    /// The server's own version, and those of its parts that came later. 0: not to be used.
    version: u64,
    parts: HashSet<u64>,
    base: Arc<str>,
    /// Events that aren't in `base` yet.
    later: Vec<(String, Value)>,
}

#[derive(Default)]
pub struct Servers {
    me: String,
    all: HashMap<String, Kept>,
    /// A channel's last message and last pin.
    last: HashMap<String, (Option<String>, Option<String>)>,
    /// The highest message id seen.
    highest: u64,
    odd: u64,
    dirty: bool,
    saved: Option<Instant>,
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }
fn num(v: &Value) -> Option<u64> { v.as_u64().or_else(|| v.as_str()?.parse().ok()) }
fn partial(g: &Value) -> bool { g["data_mode"] == "partial" }
fn newer(a: &Option<String>, b: &Option<String>) -> bool { let n = |x: &Option<String>| x.as_ref().and_then(|x| x.parse::<u64>().ok()).unwrap_or(0); n(a) > n(b) }

/// Puts an item with an id in place of the older one.
fn put(g: &mut Value, list: &str, item: &Value) -> Option<()> {
    let id = item.s("id")?;
    let l = g.get_mut(list)?.as_array_mut()?;
    match l.iter_mut().find(|x| x.s("id") == Some(id)) {
        Some(x) => {
            let mut new = item.clone();
            for k in ["last_message_id", "last_pin_timestamp"] { if new.get(k).is_none() { if let Some(v) = x.get(k) { new[k] = v.clone() } } }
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
        "GUILD_UPDATE" => for (k, v) in d.as_object()? {
            if ["id", "guild_id", "version", "guild_hashes", "data_mode"].contains(&&**k) { continue }
            if LISTS.iter().any(|(l, _)| l == k) { if v.is_array() { g[k] = v.clone() } continue }
            if let Some(x) = g.get_mut("properties").and_then(|p| p.get_mut(k)) { *x = v.clone() } else if let Some(x) = g.get_mut(k) { *x = v.clone() } else if !v.is_null() { return None }
        },
        "CHANNEL_CREATE" | "CHANNEL_UPDATE" => { let mut c = d.clone(); c.as_object_mut()?.shift_remove("guild_id"); put(g, "channels", &c)? }
        // Discord only compares these with its own.
        "CHANNEL_SYNC" if d["integrity_check"] == true => {}
        "CHANNEL_SYNC" => for c in d["channels"].as_array()? { let mut c = c.clone(); c.as_object_mut()?.shift_remove("guild_id"); put(g, "channels", &c)? },
        "CHANNEL_DELETE" => remove(g, "channels", std::slice::from_ref(&d["id"]))?,
        "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => put(g, "roles", &d["role"])?,
        "GUILD_ROLE_DELETE" => remove(g, "roles", std::slice::from_ref(&d["role_id"]))?,
        "GUILD_EMOJIS_UPDATE" => g["emojis"] = d.get("emojis").filter(|x| x.is_array())?.clone(),
        "GUILD_STICKERS_UPDATE" => g["stickers"] = d.get("stickers").filter(|x| x.is_array())?.clone(),
        // Despite its name: what still exists. Everything else is gone, and a list that isn't there says nothing.
        "DELETED_ENTITY_IDS" => for (l, _) in LISTS { if let Some(ids) = d[l].as_array() {
            // @everyone always exists.
            if l == "roles" && ids.is_empty() { return None }
            let ids: HashSet<&str> = ids.iter().filter_map(Value::as_str).collect();
            g.get_mut(l)?.as_array_mut()?.retain(|x| x.s("id").is_some_and(|i| ids.contains(i)));
        } },
        "VOICE_CHANNEL_STATUS_UPDATE" => if let Some(c) = g.get_mut("channels")?.as_array_mut()?.iter_mut().find(|c| c.s("id").is_some() && c["id"] == d["id"]) { c["status"] = d["status"].clone() },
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
    if o.get("threads").is_some_and(Value::is_array) && !g["threads"].is_array() { return None }
    for (k, v) in o {
        if MARKS.contains(&&**k) || LISTS.iter().any(|(l, _)| l == k) { continue }
        if n.get(k).is_none_or(Value::is_null) { n.insert(k.clone(), v.clone()); }
    }
    if let (Some(a), Some(b)) = (o.get("properties").and_then(Value::as_object), n.get_mut("properties").and_then(Value::as_object_mut)) {
        for (k, v) in a { if !b.contains_key(k) { b.insert(k.clone(), v.clone()); } }
    }
    for (l, del) in LISTS {
        let sent = !g.list(l).is_empty();
        if sent && !(up.list(l).is_empty() && up.list(del).is_empty()) { return None }
        if !sent { match o.get(l) { Some(x) => { new[l] = x.clone() } None => continue } }
        for x in up.list(l) { put(&mut new, l, x)? }
        if !up.list(del).is_empty() { remove(&mut new, l, up.list(del))? }
    }
    if up.as_object().is_some_and(|u| u.iter().any(|(k, v)| !v.is_null() && !LISTS.iter().any(|(a, b)| a == k || b == k))) { return None }
    let times = match &g["channel_updates"] { Value::Null => &[][..], Value::Array(a) => a, _ => return None };
    if !times.is_empty() {
        let by: HashMap<&str, &Value> = times.iter().filter_map(|t| Some((t.s("id")?, t))).collect();
        for c in new.get_mut("channels")?.as_array_mut()? {
            let Some(t) = c.s("id").and_then(|i| by.get(i)) else { continue };
            for k in ["last_message_id", "last_pin_timestamp"] { if let Some(v) = t.get(k).filter(|v| !v.is_null()) { c[k] = v.clone() } }
        }
    }
    let n = new.as_object_mut()?;
    for k in MARKS { match o.get(k) { Some(v) => { n.insert(k.into(), v.clone()); } None => { n.shift_remove(k); } } }
    good(&new).then_some(new)
}
/// Whether this is a server with everything in it.
fn good(g: &Value) -> bool {
    let Some(id) = g.s("id") else { return false };
    !partial(g) && g["properties"].is_object() && g["channels"].is_array() && g.list("channels").iter().all(|c| c.s("id").is_some()) && g.list("roles").iter().any(|r| r.s("id") == Some(id))
}

impl Servers {
    fn stamp(&self, g: &mut Value) {
        for c in g.get_mut("channels").and_then(Value::as_array_mut).into_iter().flatten() {
            let Some((m, p)) = c.s("id").and_then(|i| self.last.get(i)) else { continue };
            if m.is_some() && newer(m, &c.s("last_message_id").map(Into::into)) { c["last_message_id"] = json!(m) }
            if p.is_some() { c["last_pin_timestamp"] = json!(p) }
        }
    }
    fn copy(&self, k: &Kept) -> Option<Value> {
        let mut g: Value = serde_json::from_str(&k.base).ok()?;
        for (t, d) in &k.later { apply(&mut g, t, d)? }
        self.stamp(&mut g);
        Some(g)
    }
    fn keep(&mut self, id: &str, g: &Value) {
        self.dirty = true;
        let version = num(&g["version"]).filter(|_| good(g));
        let Some(version) = version else { self.all.remove(id); return };
        for c in g.list("channels") { if let Some(i) = c.s("id") { self.last.remove(i); } }
        let mut g = g.clone();
        for k in NOW { if g[k].is_array() { g[k] = json!([]) } else if g[k].is_null() { if let Some(o) = g.as_object_mut() { o.shift_remove(k); } } }
        self.all.insert(id.into(), Kept { version, parts: g.list("channels").iter().chain(g.list("roles")).filter_map(|x| num(&x["version"])).filter(|v| *v > version).collect(), base: g.to_string().into(), later: vec![] });
    }

    /// What the login says about the servers: only those with a copy here that is at least as new stay in the list.
    pub fn login(&mut self, d: &mut Value, dir: Option<&Path>) {
        let me = d.s("token").and_then(account).unwrap_or_default();
        if me != self.me { self.save(dir); *self = me.is_empty().then(Self::default).or_else(|| Self::load(dir?, &me)).unwrap_or_default(); self.me = me }
        let odd = self.odd + ODD_DAYS * 86400 > now();
        let state = &mut d["client_state"];
        let Some(l) = state.get_mut("guild_versions").and_then(Value::as_object_mut) else { return };
        let had = l.len();
        l.retain(|id, v| !odd && match (num(v), self.all.get(id)) { (Some(v), Some(k)) => k.version > 0 && (v <= k.version || k.parts.contains(&v)), _ => false });
        eprintln!("login: {} of {had} servers are up to date here", l.len());
        // Discord may have seen messages after the copy was saved.
        if !l.is_empty() {
            let h = &mut state["highest_last_message_id"];
            if num(h).is_some_and(|h| h > self.highest) { *h = if h.is_string() { self.highest.to_string().into() } else { self.highest.into() } }
        }
    }

    /// A server from Discord, made whole. If that fails it stays as it is, and the copy (for the plugins) comes back.
    pub fn arrived(&mut self, g: &mut Value) -> Option<Value> {
        let id = g.s("id")?.to_string();
        if g["unavailable"] == true { return None }
        if !partial(g) { self.keep(&id, g); return None }
        let old = self.all.get(&id).and_then(|k| self.copy(k));
        if let Some(mut new) = old.as_ref().and_then(|o| whole(o, g)) {
            if num(&new["version"]).is_none() { new["version"] = self.all[&id].version.into() }
            self.keep(&id, &new);
            *g = new;
            return None;
        }
        eprintln!("a server's changes weren't understood; whole servers from now on");
        self.all.remove(&id);
        (self.odd, self.dirty) = (now(), true);
        old
    }

    /// Something else happened in a server.
    pub fn event(&mut self, t: &str, d: &Value) {
        match t {
            "MESSAGE_CREATE" => self.seen(d.s("channel_id"), d.s("id"), None),
            "CHANNEL_PINS_UPDATE" => self.seen(d.s("channel_id"), None, d.s("last_pin_timestamp")),
            "CHANNEL_UNREAD_UPDATE" | "PASSIVE_UPDATE_V2" => for k in ["channel_unread_updates", "updated_channels"] { for c in d.list(k) { self.seen(c.s("id"), c.s("last_message_id"), c.s("last_pin_timestamp")) } },
            "GUILD_DELETE" => if d["unavailable"] != true { if let Some(id) = d.s("id") { self.dirty |= self.all.remove(id).is_some() } },
            "GUILD_UPDATE" | "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "CHANNEL_SYNC" | "CHANNEL_DELETE" | "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" | "GUILD_ROLE_DELETE" | "GUILD_EMOJIS_UPDATE" | "GUILD_STICKERS_UPDATE" | "DELETED_ENTITY_IDS" | "VOICE_CHANNEL_STATUS_UPDATE" => {
                let Some(k) = d.s("guild_id").or(d.s("id").filter(|_| t == "GUILD_UPDATE")).and_then(|g| self.all.get_mut(g)) else { return };
                k.parts.extend(versions(d));
                k.later.push((t.into(), d.clone()));
                self.dirty = true;
            }
            _ => {}
        }
    }
    fn seen(&mut self, ch: Option<&str>, m: Option<&str>, pin: Option<&str>) {
        let Some(ch) = ch else { return };
        let (m, pin) = (m.map(str::to_string), pin.map(str::to_string));
        self.highest = self.highest.max(m.as_ref().and_then(|m| m.parse().ok()).unwrap_or(0));
        let e = self.last.entry(ch.into()).or_default();
        if newer(&m, &e.0) { e.0 = m }
        if pin.is_some() { e.1 = pin }
        self.dirty = true;
    }
    /// The highest message id Discord knows after a login.
    pub fn ready(&mut self, d: &Value) {
        let all = d.list("guilds").iter().flat_map(|g| g.list("channels").iter().chain(g.list("threads"))).chain(d.list("private_channels"));
        self.highest = all.filter_map(|c| num(&c["last_message_id"])).max().unwrap_or(0).max(self.highest);
        let here: HashSet<&str> = d.list("guilds").iter().filter_map(|g| g.s("id")).collect();
        self.all.retain(|id, _| here.contains(&**id));
    }

    pub fn due(&self) -> bool { self.dirty && !self.me.is_empty() && self.saved.is_none_or(|t| t.elapsed() > EVERY) }

    /// Writes the copies down: a line about all of them, then one for each server.
    pub fn save(&mut self, dir: Option<&Path>) {
        let Some(dir) = dir.filter(|_| self.dirty && !self.me.is_empty()) else { return };
        (self.dirty, self.saved) = (false, Some(Instant::now()));
        let ids: Vec<String> = self.all.keys().cloned().collect();
        for id in ids {
            if self.all[&id].later.is_empty() { continue }
            let Some(g) = self.copy(&self.all[&id]) else { self.all.remove(&id); continue };
            if let Some(k) = self.all.get_mut(&id) { k.base = g.to_string().into(); k.later.clear() }
        }
        let mut out = json!({ "format": 1, "when": now(), "odd": self.odd, "highest": self.highest, "last": self.last }).to_string();
        for (id, k) in &self.all { out += &format!("\n{}\n{}", json!({ "id": id, "version": k.version, "parts": k.parts, "size": k.base.len() }), k.base) }
        let to = file(dir, &self.me);
        let r = std::fs::create_dir_all(dir).and_then(|_| { let tmp = to.with_extension("tmp"); std::fs::write(&tmp, out)?; std::fs::rename(tmp, &to) });
        if let Err(e) = r { eprintln!("couldn't save the servers: {e}") }
    }
    fn load(dir: &Path, me: &str) -> Option<Self> {
        let t = std::fs::read_to_string(file(dir, me)).ok()?;
        let mut l = t.split('\n');
        let h: Value = serde_json::from_str(l.next()?).ok()?;
        if h["format"] != 1 { return None }
        let mut s = Self { odd: h["odd"].as_u64()?, ..Default::default() };
        if h["when"].as_u64()? + DAYS * 86400 < now() { return Some(s) }
        s.highest = h["highest"].as_u64()?;
        s.last = serde_json::from_value(h["last"].clone()).ok()?;
        while let (Some(a), Some(b)) = (l.next(), l.next()) {
            let a: Value = serde_json::from_str(a).ok()?;
            if a["size"] != b.len() { return None }
            s.all.insert(a.s("id")?.into(), Kept { version: a["version"].as_u64()?, parts: a.list("parts").iter().filter_map(Value::as_u64).collect(), base: b.into(), later: vec![] });
        }
        Some(s)
    }
}

fn file(dir: &Path, me: &str) -> PathBuf { dir.join(format!("servers-{me}.txt")) }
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
    fn chan(id: &str, name: &str, last: &str) -> Value { json!({ "id": id, "name": name, "type": 0, "last_message_id": last, "version": 5 }) }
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
    fn login(s: &mut Servers, versions: Value, dir: Option<&Path>) -> Value {
        let mut d = json!({ "token": TOKEN, "client_state": { "guild_versions": versions, "highest_last_message_id": "999" } });
        s.login(&mut d, dir);
        d["client_state"].take()
    }
    fn ids(g: &Value, l: &str) -> Vec<String> { g.list(l).iter().map(|x| x.s("id").unwrap().into()).collect() }
    #[test]
    fn differences_become_a_whole_server() {
        let mut s = Servers::default();
        assert_eq!(login(&mut s, json!({ "3": 100 }), None)["guild_versions"], json!({}));
        let mut g = full();
        assert!(s.arrived(&mut g).is_none() && g == full());
        s.ready(&json!({ "guilds": [g] }));
        // Only a server that's as new here stays, and nothing newer than the copy is claimed.
        assert_eq!(login(&mut s, json!({ "3": 100, "4": 7 }), None), json!({ "guild_versions": { "3": 100 }, "highest_last_message_id": "51" }));
        assert_eq!(login(&mut s, json!({ "3": 101 }), None)["guild_versions"], json!({}));
        assert_eq!(login(&mut s, json!({ "3": "x" }), None)["guild_versions"], json!({}));
        let mut g = some();
        assert!(s.arrived(&mut g).is_none());
        assert_eq!((ids(&g, "channels"), ids(&g, "roles"), ids(&g, "emojis")), (vec!["10".into(), "12".into()], vec!["3".into()], vec!["40".into(), "41".into()]));
        assert_eq!((&g["channels"][0]["name"], &g["channels"][0]["last_message_id"], &g["properties"]["name"], &g["member_count"], &g["version"]), (&json!("chat"), &json!("70"), &json!("S"), &json!(10), &json!(120)));
        // Marked the way Discord marks whole ones.
        assert!(g["data_mode"] == "full" && g.get("partial_updates") == Some(&Value::Null) && g.get("channel_updates").is_none() && g["threads"] == json!([]) && g["presences"] == json!([]));
        assert_eq!(login(&mut s, json!({ "3": 120 }), None)["guild_versions"], json!({ "3": 120 }));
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
        s.event("GUILD_UPDATE", &json!({ "id": "3", "name": "T", "icon": null, "emojis": [], "version": 133, "roles": [{ "id": "3" }, { "id": "30", "name": "admin" }] }));
        s.event("MESSAGE_CREATE", &json!({ "channel_id": "10", "id": "80" }));
        s.event("MESSAGE_CREATE", &json!({ "channel_id": "10", "id": "79" }));
        s.event("PASSIVE_UPDATE_V2", &json!({ "guild_id": "3", "updated_channels": [{ "id": "13", "last_message_id": "85", "last_pin_timestamp": "p" }] }));
        for v in [90, 100, 130, 133] { assert_eq!(login(&mut s, json!({ "3": v }), None), json!({ "guild_versions": { "3": v }, "highest_last_message_id": "85" }), "{v}") }
        assert_eq!(login(&mut s, json!({ "3": 134 }), None)["guild_versions"], json!({}));
        let mut g = json!({ "id": "3", "version": 133, "data_mode": "partial", "threads": [] });
        assert!(s.arrived(&mut g).is_none());
        assert_eq!((ids(&g, "channels"), &g["channels"][0]["name"], &g["channels"][0]["last_message_id"], &g["channels"][1]["last_pin_timestamp"]), (vec!["10".into(), "13".into()], &json!("renamed"), &json!("80"), &json!("p")));
        assert!(g["channels"][0].get("guild_id").is_none() && g["properties"] == json!({ "name": "T", "icon": null, "owner_id": "2" }) && g["roles"][1]["name"] == "admin" && g["emojis"] == json!([]));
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
        // Seen in Discord's own code: it keeps what's listed, and a list that is missing or null changes nothing.
        s.event("DELETED_ENTITY_IDS", &json!({ "guild_id": "3", "channels": ["10", "77"], "roles": ["3", "30"], "emojis": [], "stickers": null }));
        s.event("CHANNEL_SYNC", &json!({ "guild_id": "3", "channels": [{ "id": "10" }], "integrity_check": true }));
        let mut g = json!({ "id": "3", "version": 120, "data_mode": "partial", "threads": [] });
        assert!(s.arrived(&mut g).is_none());
        assert_eq!((ids(&g, "channels"), ids(&g, "roles"), ids(&g, "emojis"), &g["channels"][0]["name"]), (vec!["10".into()], vec!["3".into(), "30".into()], vec![], &json!("general")));
        s.event("CHANNEL_SYNC", &json!({ "guild_id": "3", "channels": [{ "id": "10", "name": "new" }], "integrity_check": false }));
        assert_eq!(s.copy(&s.all["3"]).unwrap()["channels"][0]["name"], "new");
        s.event("DELETED_ENTITY_IDS", &json!({ "guild_id": "3", "roles": [] }));
        assert!(s.copy(&s.all["3"]).is_none());
    }
    #[test]
    fn what_is_not_understood_is_left_alone() {
        for (k, v) in [("threads", Value::Null), ("channel_updates", json!({ "a": 1 })), ("partial_updates", json!({ "soundboard": [1] })), ("channels", json!([chan("10", "a", "1")]))] {
            let mut s = Servers::default();
            login(&mut s, json!({}), None);
            s.arrived(&mut full());
            let mut g = some();
            g[k] = v;
            let was = g.clone();
            // The plugins get the copy, Discord its own message, and whole servers are asked for from then on.
            assert_eq!(s.arrived(&mut g).map(|o| o["properties"]["name"].clone()), Some(json!("S")), "{k}");
            assert_eq!(g, was);
            s.arrived(&mut full());
            assert_eq!(login(&mut s, json!({ "3": 100 }), None)["guild_versions"], json!({}));
        }
        let mut s = Servers::default();
        let mut g = some();
        assert!(s.arrived(&mut g).is_none() && g == some());
        // An unknown part of a server makes only its copy useless.
        let mut s = Servers::default();
        login(&mut s, json!({}), None);
        s.arrived(&mut full());
        s.event("GUILD_UPDATE", &json!({ "id": "3", "brand_new": 1 }));
        s.save(Some(&std::env::temp_dir().join("cutecord-servers-odd")));
        assert!(s.all.is_empty());
        let mut away = json!({ "id": "3", "unavailable": true });
        assert!(s.arrived(&mut away).is_none() && away == json!({ "id": "3", "unavailable": true }));
    }
    #[test]
    fn copies_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("cutecord-servers-{}", std::process::id()));
        let mut s = Servers::default();
        login(&mut s, json!({}), Some(&dir));
        s.arrived(&mut full());
        s.event("CHANNEL_UPDATE", &json!({ "guild_id": "3", "id": "10", "name": "line\nbreak", "version": 130 }));
        s.event("MESSAGE_CREATE", &json!({ "channel_id": "10", "id": "80" }));
        assert!(s.due());
        s.save(Some(&dir));
        assert!(!s.due());
        let mut s = Servers::default();
        assert_eq!(login(&mut s, json!({ "3": 130 }), Some(&dir)), json!({ "guild_versions": { "3": 130 }, "highest_last_message_id": "80" }));
        let mut g = some();
        assert!(s.arrived(&mut g).is_none() && ids(&g, "channels") == ["10", "12"]);
        // Too old, broken, or another account's: as without copies.
        let f = file(&dir, "175928847299117063");
        let t = std::fs::read_to_string(&f).unwrap();
        for bad in [t.replacen("\"when\":", "\"when\":1,\"w\":", 1), t[..t.len() / 2].to_string(), "x".into()] {
            std::fs::write(&f, bad).unwrap();
            let mut s = Servers::default();
            let l = login(&mut s, json!({ "3": 130 }), Some(&dir));
            let mut g = some();
            assert!(l["guild_versions"] == json!({}) && s.arrived(&mut g).is_none() && g == some());
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(account("mfa.abc").is_none() && account("t").is_none());
    }
}
