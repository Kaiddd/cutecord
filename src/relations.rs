//! RelationshipNotifier: says when a friend, a group or a server removes this account, also when that happened while Discord wasn't
//! running. What's remembered for that stays on this PC, as in Vencord.
use crate::{
    app::App,
    notify::{self, Note},
    pop::{self, Show},
    settings::Settings,
    state::{Json, State},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::{Arc, MutexGuard, PoisonError},
    time::Duration,
};

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Place {
    name: String,
    icon: Option<String>,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Known {
    guilds: BTreeMap<String, Place>,
    groups: BTreeMap<String, Place>,
    friends: BTreeSet<String>,
    requests: BTreeSet<String>,
}
#[derive(Default)]
pub struct Relations {
    /// Whose `known` is. Empty: the plugin is off, or Discord hasn't said everything yet.
    me: String,
    known: Known,
    /// What this account leaves or removes itself.
    yours: HashSet<String>,
}
fn lock(app: &App) -> MutexGuard<'_, Relations> {
    app.relations.lock().unwrap_or_else(PoisonError::into_inner)
}

const FRIEND: u64 = 1;
const BLOCKED: u64 = 2;
const INCOMING: u64 = 3;
const OUTGOING: u64 = 4;

/// What to say: the text, with somebody's name in its middle if it's about a person.
#[derive(Clone, Debug, PartialEq)]
enum News {
    Place(String, Option<String>),
    Person(&'static str, String, &'static str),
}

fn file() -> std::path::PathBuf {
    #[cfg(test)]
    return std::env::temp_dir().join(format!("cutecord-relations-{}.json", std::process::id()));
    #[cfg(not(test))]
    crate::settings::dir().join("relationships.json")
}
type All = BTreeMap<String, Known>;
fn written() -> All {
    std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// What this account has now. `old` has the names of servers Discord only said the id of.
fn now(st: &State, old: &Known) -> Known {
    let mut k = Known::default();
    for (id, g) in &st.guilds {
        // One that's only being looked at.
        if g.raw["lurker"] == true || g.raw.get("joined_at").is_some_and(Value::is_null) {
            continue;
        }
        let place = if g.name.is_empty() {
            old.guilds.get(id).cloned()
        } else {
            Some(Place { name: g.name.clone(), icon: g.icon.as_ref().map(|h| format!("https://cdn.discordapp.com/icons/{id}/{h}.png")) })
        };
        k.guilds.extend(place.map(|p| (id.clone(), p)))
    }
    for (id, c) in &st.groups {
        let name = c.s("name").filter(|n| !n.is_empty()).map_or_else(
            || {
                let ids = c.list("recipients").iter().filter_map(|u| u.s("id")).chain(c.list("recipient_ids").iter().filter_map(Value::as_str));
                ids.filter_map(|i| st.users.get(i).map(|u| &*u.username)).collect::<Vec<_>>().join(", ")
            },
            Into::into,
        );
        k.groups.insert(id.clone(), Place { name, icon: c.s("icon").map(|h| format!("https://cdn.discordapp.com/channel-icons/{id}/{h}.png")) });
    }
    for (id, (kind, _)) in &st.relations {
        match *kind {
            FRIEND => k.friends.insert(id.clone()),
            INCOMING => k.requests.insert(id.clone()),
            _ => continue,
        };
    }
    k
}
/// What's gone since the last time.
fn gone(old: &Known, new: &Known, st: &State, s: &Settings) -> Vec<News> {
    let mut l = vec![];
    if !s.relation_offline {
        return l;
    }
    if s.relation_groups {
        for (_, p) in old.groups.iter().filter(|g| !new.groups.contains_key(g.0)) {
            l.push(News::Place(format!("You are no longer in the group {}.", p.name), p.icon.clone()))
        }
    }
    if s.relation_servers {
        // Also those that don't work at the moment are still there.
        for (_, p) in old.guilds.iter().filter(|g| !st.guilds.contains_key(g.0)) {
            l.push(News::Place(format!("You are no longer in the server {}.", p.name), p.icon.clone()))
        }
    }
    if s.relation_friends {
        for id in old.friends.difference(&new.friends) {
            l.push(News::Person("You are no longer friends with ", id.clone(), "."))
        }
    }
    if s.relation_requests {
        for id in old.requests.difference(&new.requests) {
            if !matches!(st.relations.get(id).map(|r| r.0), Some(FRIEND | BLOCKED | OUTGOING)) {
                l.push(News::Person("Friend request from ", id.clone(), " has been revoked."))
            }
        }
    }
    l
}

impl Relations {
    fn save(&self) {
        let mut all = written();
        all.insert(self.me.clone(), self.known.clone());
        if let Err(e) = notify::replace(&file(), &all) {
            eprintln!("RelationshipNotifier: what it knows couldn't be saved: {e:#}")
        }
    }
    fn sync(&mut self, st: &State) {
        let new = now(st, &self.known);
        if new != self.known {
            self.known = new;
            self.save()
        }
    }
    /// From here on it's known who and what there is.
    fn start(&mut self, st: &State, s: &Settings) -> Vec<News> {
        let old = written().remove(&st.me).unwrap_or_default();
        let new = now(st, &old);
        let news = gone(&old, &new, st, s);
        (self.me, self.known) = (st.me.clone(), new);
        self.save();
        news
    }
    /// An event, after `st` has heard of it.
    fn event(&mut self, t: &str, d: &Value, st: &State, s: &Settings) -> Vec<News> {
        match t {
            // The rest comes with the next one.
            "READY" => {
                self.me.clear();
                return vec![];
            }
            "READY_SUPPLEMENTAL" if !st.me.is_empty() => return self.start(st, s),
            _ if self.me.is_empty() || self.me != st.me => return vec![],
            _ => {}
        }
        let news = match t {
            "GUILD_CREATE" | "CHANNEL_CREATE" | "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => None,
            "GUILD_DELETE" if d["unavailable"] == true => return vec![],
            "GUILD_DELETE" => {
                let Some(id) = d.s("id") else { return vec![] };
                let mine = self.yours.remove(id);
                let p = self.known.guilds.get(id).filter(|_| !mine && s.relation_servers);
                p.map(|p| News::Place(format!("You were removed from the server {}.", p.name), p.icon.clone()))
            }
            "CHANNEL_DELETE" if d["type"] == 3 => {
                let Some(id) = d.s("id") else { return vec![] };
                let mine = self.yours.remove(id);
                let p = self.known.groups.get(id).filter(|_| !mine && s.relation_groups);
                p.map(|p| News::Place(format!("You were removed from the group {}.", p.name), p.icon.clone()))
            }
            "RELATIONSHIP_REMOVE" => {
                let Some(id) = d.s("id") else { return vec![] };
                let mine = self.yours.remove(id);
                match d["type"].as_u64() {
                    _ if mine => None,
                    Some(FRIEND) if s.relation_friends => Some(News::Person("", id.into(), " removed you as a friend.")),
                    Some(INCOMING) if s.relation_requests => Some(News::Person("A friend request from ", id.into(), " has been removed.")),
                    _ => None,
                }
            }
            _ => return vec![],
        };
        self.sync(st);
        news.into_iter().collect()
    }
}

/// Every event passes by here once `st` knows about it.
pub fn heard(app: &Arc<App>, s: &Settings, st: &State, t: &str, d: &Value) {
    if s.plugins.relationship_notifier {
        let news = lock(app).event(t, d, st, s);
        tell(app, news)
    }
}
/// A request of Discord's that leaves or removes something is this account's own doing.
pub fn asked(app: &App, method: &str, path: &[&str]) {
    let id = match (method, path) {
        ("DELETE", ["users", "@me", "relationships" | "guilds", id]) => id,
        ("DELETE", ["channels", id]) if app.st().groups.contains_key(*id) => id,
        _ => return,
    };
    lock(app).yours.insert(id.to_string());
}
/// The settings may have turned it on or off. Like in Vencord it looks for what's gone five seconds after it was turned on.
pub fn switched(app: &Arc<App>) {
    if !app.s().plugins.relationship_notifier {
        let mut r = lock(app);
        r.me.clear();
        r.yours.clear();
        return;
    }
    if !lock(app).me.is_empty() {
        return;
    }
    let app = app.clone();
    app.clone().rt.spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let s = app.s();
        let news = {
            let st = app.st();
            let mut r = lock(&app);
            if !s.plugins.relationship_notifier || st.me.is_empty() || !r.me.is_empty() {
                return;
            }
            r.start(&st, &s)
        };
        tell(&app, news)
    });
}

fn tell(app: &Arc<App>, news: Vec<News>) {
    if news.is_empty() {
        return;
    }
    let app = app.clone();
    app.clone().rt.spawn(async move {
        for n in news {
            let (body, icon, profile) = match n {
                News::Place(text, icon) => (text, icon, None),
                News::Person(before, id, after) => {
                    let Some((name, icon)) = person(&app, &id).await else { continue };
                    (format!("{before}{name}{after}"), Some(icon), id.parse().ok())
                }
            };
            if app.s().relation_notices {
                pop::later(&app, Show::Notice(body.clone()))
            }
            notify::show(&app, Note { title: "Relationship Notifier".into(), body, icon, profile }).await
        }
    });
}
/// Somebody's unique name, and where their avatar is.
fn named(st: &State, id: &str) -> Option<(String, String)> {
    let u: Value = serde_json::from_str(st.raw_users.get(id)?).ok()?;
    let name = u.s("username")?;
    let name = match u.s("discriminator") {
        Some(d) if d.bytes().any(|b| b != b'0') => format!("{name}#{d}"),
        _ => name.into(),
    };
    Some((name, crate::authors::Person::new(None, id.parse().ok()?, u.s("avatar")).picture))
}
/// Somebody Discord didn't mention is looked up, like in Vencord.
async fn person(app: &App, id: &str) -> Option<(String, String)> {
    // Right after a login the client may not have made a request yet that this one can be like.
    for _ in 0..10 {
        let known = named(&app.st(), id);
        if known.is_some() {
            return known;
        }
        match app.ask(&format!("/users/{id}")).await {
            Some((200, v)) if v.s("id") == Some(id) => {
                app.st().note_user(&v);
                return named(&app.st(), id);
            }
            Some((c, _)) if c != 429 => return None,
            _ => tokio::time::sleep(Duration::from_secs(3)).await,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    /// Both tests use the same file.
    static FILE: Mutex<()> = Mutex::new(());
    fn state() -> State {
        let mut st = State { me: "1".into(), ..Default::default() };
        st.note_guild(&json!({ "id": "10", "joined_at": "2024-01-01T00:00:00+00:00", "properties": { "name": "Cats", "icon": "aa" } }));
        st.note_guild(&json!({ "id": "11", "joined_at": "2024-01-01T00:00:00+00:00", "properties": { "name": "Dogs" } }));
        st.note_guild(&json!({ "id": "12", "joined_at": null, "properties": { "name": "Only looking" } }));
        for (id, n) in [("2", "ann"), ("3", "bob"), ("4", "cat"), ("5", "dan")] {
            st.note_user(&json!({ "id": id, "username": n, "discriminator": "0" }))
        }
        st.groups.insert("20".into(), json!({ "id": "20", "type": 3, "name": null, "recipient_ids": ["2", "3"], "icon": "bb" }));
        st.groups.insert("21".into(), json!({ "id": "21", "type": 3, "name": "Us" }));
        for (id, t) in [("2", 1), ("3", 1), ("4", 3), ("5", 3)] {
            st.note_relation(&json!({ "id": id, "type": t }))
        }
        st
    }
    fn place(t: &str, icon: Option<&str>) -> News {
        News::Place(t.into(), icon.map(Into::into))
    }

    #[test]
    fn it_says_what_vencord_says() {
        let _one = FILE.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = std::fs::remove_file(file());
        let (s, mut st, mut r) = (Settings::default(), state(), Relations::default());
        // Nothing is known the first time, so nothing is missing. Nothing counts before everything was said.
        assert!(r.event("GUILD_DELETE", &json!({ "id": "10" }), &st, &s).is_empty());
        assert!(r.event("READY_SUPPLEMENTAL", &json!({}), &st, &s).is_empty());
        assert_eq!(r.known.guilds.keys().collect::<Vec<_>>(), ["10", "11"]);
        assert_eq!(r.known.groups["20"], Place { name: "ann, bob".into(), icon: Some("https://cdn.discordapp.com/channel-icons/20/bb.png".into()) });

        // A server that doesn't work for a while, one that removes this account, and one it leaves.
        assert!(r.event("GUILD_DELETE", &json!({ "id": "10", "unavailable": true }), &st, &s).is_empty());
        st.guilds.remove("10");
        let said = r.event("GUILD_DELETE", &json!({ "id": "10" }), &st, &s);
        assert_eq!(said, [place("You were removed from the server Cats.", Some("https://cdn.discordapp.com/icons/10/aa.png"))]);
        st.guilds.remove("11");
        r.yours.insert("11".into());
        assert!(r.event("GUILD_DELETE", &json!({ "id": "11" }), &st, &s).is_empty() && r.yours.is_empty());

        // Groups. A conversation with one person and a server's channel are none.
        for (d, n) in [(json!({ "id": "21", "type": 1 }), 0), (json!({ "id": "21", "type": 0, "guild_id": "10" }), 0), (json!({ "id": "21", "type": 3 }), 1)] {
            if n == 1 {
                st.groups.remove("21");
            }
            let said = r.event("CHANNEL_DELETE", &d, &st, &s);
            assert_eq!(said.len(), n);
            assert!(said.iter().all(|n| *n == place("You were removed from the group Us.", None)))
        }

        // People.
        for (id, t, mine, text) in [
            ("2", 1, false, Some(("", " removed you as a friend."))),
            ("3", 1, true, None),
            ("4", 3, false, Some(("A friend request from ", " has been removed."))),
            ("9", 2, false, None),
            ("9", 4, false, None),
        ] {
            st.relations.remove(id);
            if mine {
                r.yours.insert(id.into());
            }
            let said = r.event("RELATIONSHIP_REMOVE", &json!({ "id": id, "type": t }), &st, &s);
            assert_eq!(said, text.map(|(a, b)| News::Person(a, id.into(), b)).into_iter().collect::<Vec<_>>())
        }
        assert_eq!((r.known.friends.len(), r.known.requests.len()), (0, 1));
        // Accepted: that's not one that was removed.
        st.note_relation(&json!({ "id": "5", "type": 1 }));
        assert!(r.event("RELATIONSHIP_ADD", &json!({ "id": "5", "type": 1 }), &st, &s).is_empty());
        assert!(r.known.friends.contains("5") && r.known.requests.is_empty());

        // Each has its own switch.
        let off = Settings { relation_friends: false, ..Default::default() };
        st.relations.remove("5");
        assert!(r.event("RELATIONSHIP_REMOVE", &json!({ "id": "5", "type": 1 }), &st, &off).is_empty());
        assert!(written()["1"].friends.is_empty());
    }

    #[test]
    fn what_happened_meanwhile_is_said_once() {
        let _one = FILE.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = std::fs::remove_file(file());
        let (s, st) = (Settings::default(), state());
        let login = |st: &State, s: &Settings| {
            let mut r = Relations::default();
            assert!(r.event("READY", &json!({}), st, s).is_empty());
            r.event("READY_SUPPLEMENTAL", &json!({}), st, s)
        };
        assert!(login(&st, &s).is_empty());
        let mut later = state();
        // Cats isn't named or doesn't work, which isn't gone.
        later.guilds.clear();
        later.note_guild(&json!({ "id": "10", "unavailable": true }));
        later.groups.remove("20");
        later.relations.remove("2");
        later.relations.remove("4");
        later.note_relation(&json!({ "id": "5", "type": 1 }));
        // Another account has nothing to do with it.
        assert!(login(&State { me: "7".into(), ..Default::default() }, &s).is_empty());
        let before = std::fs::read(file()).unwrap();
        assert!(login(&later, &Settings { relation_offline: false, ..Default::default() }).is_empty());
        std::fs::write(file(), before).unwrap();
        assert_eq!(
            login(&later, &s),
            [
                place("You are no longer in the group ann, bob.", Some("https://cdn.discordapp.com/channel-icons/20/bb.png")),
                place("You are no longer in the server Dogs.", None),
                News::Person("You are no longer friends with ", "2".into(), "."),
                News::Person("Friend request from ", "4".into(), " has been revoked."),
            ]
        );
        assert!(login(&later, &s).is_empty());
        // Its name is still known once it's really gone.
        later.guilds.clear();
        assert_eq!(login(&later, &s), [place("You are no longer in the server Cats.", Some("https://cdn.discordapp.com/icons/10/aa.png"))]);
    }

    /// Discord gets the server it opens with before the login's answer, which leaves that one out.
    #[tokio::test]
    async fn the_server_discord_opens_with_is_still_there() {
        use crate::link::Side;
        let _one = FILE.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = std::fs::remove_file(file());
        let mut s = Settings::default();
        (s.plugins.relationship_notifier, s.plugins.show_hidden_channels) = (true, true);
        let app = App::new(s).unwrap();
        let server = |id: &str, name: &str| {
            let secret = json!({ "id": format!("{id}1"), "type": 0, "name": "secret", "permission_overwrites": [{ "id": id, "type": 0, "allow": "0", "deny": "1024" }] });
            json!({ "id": id, "version": 1, "data_mode": "full", "joined_at": "2024-01-01T00:00:00+00:00", "properties": { "name": name, "owner_id": "9" }, "member_count": 3, "threads": [],
                "roles": [{ "id": id, "permissions": "1024" }, { "id": "7", "permissions": "0" }], "channels": [secret], "members": [{ "user_id": "1", "roles": ["7"] }] })
        };
        let hear = |t: &str, d: Value| app.incoming(json!({ "op": 0, "t": t, "d": d }).to_string().as_bytes());
        let login = |first: Option<Value>, rest: Value| {
            app.outgoing(json!({ "op": 2, "d": { "token": "t" } }).to_string().as_bytes());
            app.told.lock().unwrap().clear();
            if let Some(g) = first {
                hear("INITIAL_GUILD", g);
            }
            hear("READY", json!({ "user": { "id": "1", "username": "me" }, "guilds": rest }));
            hear("READY_SUPPLEMENTAL", json!({}));
            lock(&app).known.guilds.keys().cloned().collect::<Vec<_>>()
        };
        assert_eq!(login(None, json!([server("10", "Cats"), server("11", "Dogs")])), ["10", "11"]);
        assert_eq!(login(Some(server("10", "Cats")), json!([server("11", "Dogs")])), ["10", "11"]);
        {
            // The plugins know as much about it as about the others.
            let st = app.st();
            let g = |id: &str| (st.guilds[id].knows_me, st.guilds[id].my_roles.clone(), st.guilds[id].channels.len(), st.hidden.contains(&format!("{id}1")));
            assert_eq!(g("10"), (true, vec!["7".to_string()], 1, true));
            assert_eq!(g("10"), g("11"));
            assert_eq!(st.channel_guild["101"], "10");
        }
        assert!(app.told.lock().unwrap().iter().any(|e| e["t"] == "CHANNEL_UPDATE" && e["d"]["id"] == "101"));
        // It's only for the login it came with: one that's really gone is.
        assert_eq!(login(None, json!([server("11", "Dogs")])), ["11"]);
        // A login that didn't get an answer doesn't count.
        hear("INITIAL_GUILD", server("10", "Cats"));
        assert_eq!(login(None, json!([server("11", "Dogs")])), ["11"]);
    }

    #[test]
    fn names_are_the_unique_ones() {
        let mut st = state();
        st.note_user(&json!({ "id": "6", "username": "Bot", "discriminator": "1234", "global_name": "x", "avatar": "cc" }));
        assert_eq!(named(&st, "6"), Some(("Bot#1234".into(), "https://cdn.discordapp.com/avatars/6/cc.png?size=80".into())));
        assert_eq!(named(&st, "2").unwrap().0, "ann");
        assert!(named(&st, "99").is_none());
    }
}
