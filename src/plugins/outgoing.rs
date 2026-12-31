//! What the user sends: NoReplyMention, TextReplace and FakeNitro.
use crate::{
    pop::{Answer, Asker, Block, Dialog, Press},
    settings::{Rule, Settings},
    state::{Json, State, Sticker, EXTERNAL_EMOJIS, EXTERNAL_STICKERS},
};
use regex::Regex;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

/// A rule's expression, written like in Vencord: `teh` or `/teh/gi`. Also whether it replaces every match.
pub fn pattern(find: &str) -> Result<(fancy_regex::Regex, bool), String> {
    let s = find.strip_prefix('/').filter(|s| !s.is_empty()).unwrap_or(find);
    let (p, flags) = s.rsplit_once('/').filter(|(p, f)| !p.is_empty() && f.chars().all(|c| "gimsuyv".contains(c))).map_or((s, None), |(p, f)| (p, Some(f)));
    let on: String = flags.unwrap_or("").chars().filter(|c| "ims".contains(*c)).collect();
    let re = if on.is_empty() { fancy_regex::Regex::new(p) } else { fancy_regex::Regex::new(&format!("(?{on}:{p})")) };
    re.map(|r| (r, flags.is_none_or(|f| f.contains('g')))).map_err(|e| e.to_string())
}

/// `$1`, `$&` and `$<name>` as JavaScript means them. `groups`: how many the expression has.
fn template(t: &str, groups: usize) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\$(?:(\$)|(&)|(\d{1,2})|<(\w+)>)?").unwrap())
        .replace_all(t, |m: &regex::Captures| {
            if m.get(2).is_some() {
                "${0}".into()
            } else if let Some(g) = m.get(4) {
                format!("${{{}}}", g.as_str())
            } else if let Some(g) = m.get(3) {
                // $10 is the first group and a 0 when there's no tenth.
                let has = |g: &str| g.parse::<usize>().is_ok_and(|n| n > 0 && n <= groups);
                let (g, rest) = if has(g.as_str()) { (g.as_str(), "") } else { g.as_str().split_at(1) };
                if has(g) {
                    format!("${{{g}}}{rest}")
                } else {
                    format!("$${g}{rest}")
                }
            } else {
                "$$".to_string()
            }
        })
        .into_owned()
}

/// Simple rules first, then regular expressions, each on what the ones before made of it.
pub fn replace(text: &str, rules: &[Rule]) -> String {
    let mut t = text.to_string();
    for r in [false, true].into_iter().flat_map(|x| rules.iter().filter(move |r| r.regex == x && !r.find.is_empty())) {
        if !r.only_if_includes.is_empty() && !t.contains(&r.only_if_includes) {
            continue;
        }
        let to = r.replace.replace("\\n", "\n");
        if r.regex {
            let Ok((re, all)) = pattern(&r.find) else { continue };
            let to = template(&to, re.captures_len() - 1);
            if let Ok(n) = re.try_replacen(&t, !all as usize, to.as_str()).map(|n| n.into_owned()) {
                t = n
            }
        } else {
            // The spaces around it let " brb " match at the ends too.
            let n = format!(" {t} ").replace(&r.find, &to);
            let n = n.strip_prefix(char::is_whitespace).unwrap_or(&n);
            t = n.strip_suffix(char::is_whitespace).unwrap_or(n).into();
        }
    }
    t.trim().into()
}
/// Where Vencord's server shares rules.
const RULES_CHANNEL: &str = "1102784112584040479";

/// Whether it's from the text field. Forwards, polls and voice messages don't go through what Vencord listens to.
pub fn written(b: &Value) -> bool {
    const IS_VOICE_MESSAGE: u64 = 1 << 13;
    b["message_reference"]["type"] != 1 && b.get("poll").is_none_or(Value::is_null) && b["flags"].as_u64().unwrap_or(0) & IS_VOICE_MESSAGE == 0
}

/// By this point the composer has already turned @silent into SUPPRESS_NOTIFICATIONS.
pub fn silent(b: &mut Value) -> bool {
    const SUPPRESS_NOTIFICATIONS: u64 = 1 << 12;
    if !b.is_object() {
        return false;
    }
    let flags = match b.get("flags") {
        None | Some(Value::Null) => 0,
        Some(v) => match v.as_u64() {
            Some(n) => n,
            None => return false,
        },
    };
    b["flags"] = (flags | SUPPRESS_NOTIFICATIONS).into();
    true
}

/// `POST /channels/{id}/messages` and `PATCH .../messages/{id}` bodies. Says whether FakeNitro put links into it.
pub fn message(b: &mut Value, channel: &str, editing: bool, s: &Settings, st: &State) -> bool {
    if s.plugins.text_replace && !editing && channel != RULES_CHANNEL {
        if let Some(c) = b.s("content").filter(|c| !c.is_empty()) {
            let n = replace(c, &s.text_replace);
            if !n.trim().is_empty() {
                b["content"] = n.into()
            }
        }
    }
    super::small::sending(b, s);
    let fake = s.plugins.fake_nitro && s.fake_nitro_emojis && nitro(b, channel, s, st);
    if s.plugins.no_reply_mention
        && !st.reply_default
        && !editing
        && b.get("message_reference").and_then(|r| r.s("message_id")).is_some()
        && b["message_reference"]["type"].as_u64().unwrap_or(0) == 0
    {
        let to = b["message_reference"].s("message_id").and_then(|m| st.messages.get(m)).and_then(|m| m.msg["author"].s("id")).unwrap_or("");
        let roles = st.channel_guild.get(channel).and_then(|g| st.member_roles.get(&(g.clone(), to.into())));
        let listed = s.reply_ping_users.iter().any(|u| u == to) || roles.is_some_and(|r| r.iter().any(|r| s.reply_ping_roles.contains(r)));
        if listed != s.reply_ping_listed {
            if !b["allowed_mentions"].is_object() {
                b["allowed_mentions"] = json!({ "parse": ["users", "roles", "everyone"] })
            }
            b["allowed_mentions"]["replied_user"] = false.into();
        }
    }
    fake
}

/// The question before links are sent where nobody will see a picture.
pub fn hold_on(to: &Asker) -> Dialog {
    Dialog {
        title: "Hold on!".into(), width: 480.,
        blocks: vec![Block::Text("You are trying to send/edit a message that contains a FakeNitro emoji or sticker, however you do not have permissions to embed links in the current channel. Are you sure you want to send this message? Your FakeNitro items will appear as a link only.".into())],
        buttons: [("Send Anyway", Answer::Yes), ("Cancel", Answer::No), ("Don't Show Again", Answer::Always)].map(|(t, a)| (t.into(), Press::Answer(Arc::clone(to), a))).into(),
        ..Default::default()
    }
}

/// What Vencord says instead of sending an animated sticker, and Discord about too many files.
pub fn not_sent(title: &str, why: &str) -> Dialog {
    Dialog { title: title.into(), width: 480., blocks: vec![Block::Text(why.into())], buttons: vec![("OK".into(), Press::Close)], ..Default::default() }
}
pub const NO_FILES: [&str; 2] = ["Hold on!", "You cannot send this message because it contains an animated FakeNitro sticker, and you do not have permissions to attach files in the current channel. Please remove the sticker to proceed."];
pub const TOO_MANY: [&str; 2] = ["Too many uploads!", "You can only upload 10 files at a time!"];

/// NoReplyMention's role list and RoleColorEverywhere need to know who has which roles, ViewIcons and ShowHiddenChannels how people look in a server.
pub fn note_roles(v: &Value, guild: Option<&str>, st: &mut State) {
    let Some(g) = guild else { return };
    let (m, who) = if let (Some(m), Some(u)) = (v.get("member"), v["author"].s("id")) {
        (m, u)
    } else if let Some(u) = v["user"].s("id") {
        (v, u)
    } else if let (Some(m), Some(u)) = (v.get("member"), v.s("id")) {
        (m, u)
    } else {
        return;
    };
    st.note_roles(g, who, m);
    st.note_member(g, who, m);
}

/// A link the way FakeNitro writes it, set apart from the text around it.
fn link(url: &str, size: u32, name: &str, s: &Settings) -> String {
    let url =
        reqwest::Url::parse_with_params(url, [("size", size.to_string().as_str()), ("name", name), ("lossless", "true")]).map(String::from).unwrap_or_default();
    if s.fake_nitro_links {
        format!("[{}]({url})", s.fake_nitro_link_text.replace("{{NAME}}", name))
    } else {
        url
    }
}
/// The code in a message, where nothing means anything.
const CODE: &str = r"```.*?```|``.+?``|`[^`]+`";
fn space(next: Option<char>) -> &'static str {
    if next.is_none_or(char::is_whitespace) {
        ""
    } else {
        " "
    }
}

fn nitro(b: &mut Value, channel: &str, s: &Settings, st: &State) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Code and what's behind a backslash (`\<:x:1>`) is text the user wants to see.
    let re = RE.get_or_init(|| Regex::new(&format!(r"(?s){CODE}|\\.|<(a?):(\w{{2,32}}):(\d{{17,20}})>")).unwrap());
    let here = st.channel_guild.get(channel);
    if let Some(c) = b.s("content") {
        let n = re
            .replace_all(c, |m: &regex::Captures| {
                let (Some(a), Some(name), Some(id)) = (m.get(1), m.get(2), m.get(3)) else { return m[0].to_string() };
                let (a, name, id) = (a.as_str() == "a", name.as_str(), id.as_str());
                let from = st.emojis.get(id);
                let usable = !st.locked_emojis.contains(id)
                    && if st.premium > 0 || st.has_role_emoji(id) {
                        from.is_none() || from == here || st.can(channel, EXTERNAL_EMOJIS)
                    } else {
                        !a && here.is_some() && from == here
                    };
                // One that doesn't exist is text too.
                if usable || from.is_none() && !st.partly {
                    return m[0].to_string();
                }
                let all = m.get(0).unwrap();
                let l = link(&format!("https://cdn.discordapp.com/emojis/{id}.{}", if a { "gif" } else { "webp" }), s.fake_nitro_emoji_size, name, s);
                format!("{}{l}{}", space(c[..all.start()].chars().next_back()), space(c[all.end()..].chars().next()))
            })
            .into_owned();
        if n != c {
            b["content"] = n.into();
            return true;
        }
    }
    false
}

/// Vencord's `getStickerLink`, without what's only for whoever reads it.
fn sticker(id: &str, format: u64) -> String {
    format!("https://media.discordapp.net/stickers/{id}.{}", if format == 4 { "gif" } else { "png" })
}
/// Where the animation is that becomes a file.
pub fn animation(id: &str, s: &Settings) -> String {
    format!("{}?size={}", sticker(id, 2), s.fake_nitro_sticker_size)
}

/// Stickers the account can't send here become links, and an animated one a file. Ones nothing is known about are left to
/// Discord. Says whether there are links now, and which sticker has to be sent as a file.
pub fn stickers(b: &mut Value, channel: &str, s: &Settings, st: &State) -> (bool, Option<String>) {
    let here = st.channel_guild.get(channel);
    let ids: Vec<String> = b.list("sticker_ids").iter().filter_map(|i| i.as_str().map(Into::into)).collect();
    let (ok, mut bad): (Vec<_>, Vec<_>) = ids.into_iter().partition(|i| {
        st.stickers.get(i).is_none_or(|x| x.guild.is_empty() || x.available && (Some(&x.guild) == here || st.premium > 1 && st.can(channel, EXTERNAL_STICKERS)))
    });
    if bad.is_empty() {
        return (false, None);
    }
    // The picker only gives one. Should there be more, there's still only one file.
    let file = bad.iter().position(|i| st.stickers[i].format == 2).map(|n| bad.remove(n));
    let mut c = b.s("content").unwrap_or("").to_string();
    for i in &bad {
        let x = &st.stickers[i];
        c = format!("{c}{}{}", space(c.chars().next_back()), link(&sticker(i, x.format), s.fake_nitro_sticker_size, &x.name, s));
    }
    if !bad.is_empty() {
        b["content"] = c.into()
    }
    if ok.is_empty() {
        b.as_object_mut().unwrap().remove("sticker_ids");
    } else {
        b["sticker_ids"] = json!(ok)
    }
    (!bad.is_empty(), file)
}
/// Adds an uploaded file to a message, after those it has.
pub fn attach(b: &mut Value, name: &str, uploaded: &str) {
    if !b["attachments"].is_array() {
        b["attachments"] = json!([])
    }
    let l = b["attachments"].as_array_mut().unwrap();
    let id = l.iter().filter_map(|a| a["id"].as_u64().or_else(|| a.s("id")?.parse().ok())).max().map_or(0, |n: u64| n.saturating_add(1));
    l.push(json!({ "id": id.to_string(), "filename": name, "uploaded_filename": uploaded }));
}

/// What a server lost with its boosts can be picked: sounds, and emojis and stickers, which then become links. `State` has
/// seen what Discord really said about them before.
pub fn unlock(v: &mut Value, s: &Settings) {
    let has = |k: &str| v.get(k).is_some();
    let sound = has("sound_id");
    let sticker = v.s("id").is_some() && has("format_type") && s.fake_nitro_stickers;
    let emoji = v.s("id").is_some() && has("require_colons") && has("animated") && s.fake_nitro_emojis;
    if sound || sticker || emoji {
        v["available"] = true.into()
    }
}

/// Animated stickers come as a file with the sticker's id for a name. Only known ones, so that no other picture is taken for one.
fn moving<'a>(a: &'a Value, known: &HashMap<String, Sticker>) -> Option<&'a str> {
    a.s("filename")?.strip_suffix(".gif").filter(|i| a.s("content_type") == Some("image/gif") && known.contains_key(*i))
}
fn animated(m: &mut Value, known: &HashMap<String, Sticker>) -> Vec<String> {
    let ids: Vec<String> = m.list("attachments").iter().filter_map(|a| moving(a, known)).map(Into::into).collect();
    if ids.is_empty() {
        return ids;
    }
    m["attachments"].as_array_mut().unwrap().retain(|a| moving(a, known).is_none());
    add(m, ids.iter().map(|i| json!({ "name": known[i].name, "id": i, "format_type": 2 })));
    ids
}
fn add(m: &mut Value, stickers: impl IntoIterator<Item = Value>) {
    if !m["sticker_items"].is_array() {
        m["sticker_items"] = json!([])
    }
    m["sticker_items"].as_array_mut().unwrap().extend(stickers);
}

/// A link that stands for an emoji, or for a sticker, as the message then has it.
struct Fake {
    id: String,
    link: String,
    sticker: Option<Value>,
}
/// A text with emojis where FakeNitro's links were and without those of stickers, and what they were.
fn real(c: &str, s: &Settings, st: &State) -> (String, Vec<Fake>) {
    static RE: OnceLock<[Regex; 3]> = OnceLock::new();
    let [any, emoji, sticker] = RE.get_or_init(|| {
        [&*format!(r"(?s){CODE}|\[[^\]\n]+\]\((<?)(https?://[^\s<>)]+)>?\)|(<?)(https?://[^\s<>)]+)>?"), r"/emojis/(\d+)\.(png|webp|gif)", r"/stickers/(\d+)\."]
            .map(|r| Regex::new(r).unwrap())
    });
    let c = c.trim();
    let mut done = vec![];
    if !s.fake_nitro_transform_compound && any.find(c).is_none_or(|f| f.len() != c.len()) {
        return (String::new(), done);
    }
    let text = any
        .replace_all(c, |l: &regex::Captures| {
            // Links in code are text.
            let Some(url) = l.get(2).or(l.get(4)).map(|u| u.as_str()) else { return l[0].to_string() };
            // Discord shows no picture for a link in <>, so it stays a link.
            let hidden = l.get(1).or(l.get(3)).is_some_and(|x| !x.is_empty());
            let param = |k: &str| reqwest::Url::parse(url).ok()?.query_pairs().find(|p| p.0 == k).map(|p| p.1.into_owned());
            if let Some(x) = sticker.captures(url).filter(|_| s.fake_nitro_transform_stickers && !hidden) {
                let name = st.stickers.get(&x[1]).map(|k| k.name.clone()).or_else(|| param("name")).unwrap_or("FakeNitroSticker".into());
                done.push(Fake { id: x[1].into(), link: l[0].into(), sticker: Some(json!({ "id": &x[1], "name": name, "format_type": 1 })) });
                return String::new();
            }
            let Some(x) = emoji.captures(url).filter(|_| s.fake_nitro_transform_emojis) else { return l[0].to_string() };
            let name: String = st
                .emoji_names
                .get(&x[1])
                .cloned()
                .or_else(|| param("name"))
                .unwrap_or_default()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .take(32)
                .collect();
            done.push(Fake { id: x[1].into(), link: l[0].into(), sticker: None });
            format!(
                "<{}:{}:{}>",
                if &x[2] == "gif" || param("animated").as_deref() == Some("true") { "a" } else { "" },
                if name.len() < 2 { "FakeNitroEmoji" } else { &name },
                &x[1]
            )
        })
        .trim()
        .to_string();
    (text, done)
}

/// The same as `unfake`, and notes which emojis and stickers were real ones and which weren't.
pub fn unfake_noted(m: &mut Value, s: &Settings, st: &mut State) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(&format!(r"(?s){CODE}|<a?:\w+:(\d+)>")).unwrap());
    let mut seen: Vec<String> = re.captures_iter(m.s("content").unwrap_or("")).filter_map(|c| Some(c.get(1)?.as_str().into())).collect();
    seen.extend(m.list("sticker_items").iter().filter_map(|x| x.s("id").map(Into::into)));
    for id in seen {
        st.note_fake(&id, false)
    }
    for id in unfake(m, s, st) {
        st.note_fake(&id, true)
    }
}
/// Turns FakeNitro's links back into emojis and stickers, only in what this client gets to see. Says which.
pub fn unfake(m: &mut Value, s: &Settings, st: &State) -> Vec<String> {
    let mut ids = if s.fake_nitro_transform_stickers { animated(m, &st.stickers) } else { vec![] };
    let (text, done) = real(m.s("content").unwrap_or(""), s, st);
    if done.is_empty() {
        return ids;
    }
    ids.extend(done.iter().map(|d| d.id.clone()));
    m["content"] = text.into();
    let gone: Vec<_> = done.iter().map(|d| format!("/{}/{}.", if d.sticker.is_some() { "stickers" } else { "emojis" }, d.id)).collect();
    if let Some(e) = m.get_mut("embeds").and_then(Value::as_array_mut) {
        e.retain(|e| e.s("type") != Some("image") || !e.s("url").is_some_and(|u| gone.iter().any(|d| u.contains(d))))
    }
    if done.iter().any(|d| d.sticker.is_some()) {
        add(m, done.into_iter().filter_map(|d| d.sticker))
    }
    ids
}

/// The edit box has what `unfake` made of a message, so its links and its stickers' files go back into the edited one.
pub fn refake(b: &mut Value, id: &str, s: &Settings, st: &State) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let Some(m) = st.messages.get(id).map(|c| &c.msg) else { return };
    if let (true, Some(a)) = (s.fake_nitro_transform_stickers, b.get_mut("attachments").and_then(Value::as_array_mut)) {
        for x in m.list("attachments") {
            if moving(x, &st.stickers).is_some() && !a.iter().any(|y| y.s("id") == x.s("id")) {
                a.push(json!({ "id": x["id"] }))
            }
        }
    }
    let Some(c) = b.s("content") else { return };
    let (_, done) = real(m.s("content").unwrap_or(""), s, st);
    let mut n = RE
        .get_or_init(|| Regex::new(&format!(r"(?s){CODE}|\\.|<a?:\w+:(\d+)>")).unwrap())
        .replace_all(c, |e: &regex::Captures| {
            done.iter().find(|d| d.sticker.is_none() && e.get(1).is_some_and(|i| i.as_str() == d.id)).map_or(&e[0], |d| &d.link).to_string()
        })
        .into_owned();
    for d in done.iter().filter(|d| d.sticker.is_some()) {
        if !n.contains(&d.link) {
            n = format!("{n}{}{}", space(n.chars().next_back()), d.link)
        }
    }
    if n != c {
        b["content"] = n.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn nitro() -> Settings {
        Settings { plugins: crate::settings::Plugins { fake_nitro: true, ..crate::settings::Settings::busy().plugins }, ..crate::settings::Settings::busy() }
    }
    #[test]
    fn replies_do_not_ping_unless_allowed() {
        let (mut s, mut st) = (nitro(), State::default());
        let reply = json!({ "content": "x", "message_reference": { "message_id": "1", "channel_id": "2" } });
        let mut b = reply.clone();
        message(&mut b, "2", false, &s, &st);
        assert_eq!(b["allowed_mentions"], json!({ "parse": ["users", "roles", "everyone"], "replied_user": false }));
        let mut plain = json!({ "content": "x" });
        message(&mut plain, "2", false, &s, &st);
        assert!(plain.get("allowed_mentions").is_none());
        let mut fwd = json!({ "message_reference": { "message_id": "1", "type": 1 } });
        message(&mut fwd, "2", false, &s, &st);
        assert!(fwd.get("allowed_mentions").is_none());
        st.cache_message(&json!({ "id": "1", "channel_id": "2", "content": "", "author": { "id": "77" } }));
        let pings = |s: &Settings, st: &State| {
            let mut b = reply.clone();
            message(&mut b, "2", false, s, st);
            b.get("allowed_mentions").is_none()
        };
        s.reply_ping_users = vec!["77".into()];
        assert!(pings(&s, &st));
        s.reply_ping_listed = false;
        assert!(!pings(&s, &st));
        s.reply_ping_users = vec!["78".into()];
        assert!(pings(&s, &st));
        // By role, in the server the message is in.
        (s.reply_ping_roles, s.reply_ping_listed) = (vec!["5".into()], true);
        st.channel_guild.insert("2".into(), "g".into());
        assert!(!pings(&s, &st));
        crate::plugins::rewrite(&mut json!({ "guild_id": "g", "members": [{ "user": { "id": "77" }, "roles": ["4", "5"] }] }), &s, &mut st, None);
        assert!(pings(&s, &st));
    }
    #[test]
    fn emoji_links_only_where_needed() {
        let (s, mut st) = (nitro(), State::default());
        st.channel_guild.insert("2".into(), "g".into());
        let named = |id: &str| json!({ "id": id, "name": "x", "available": true });
        st.note_emojis(&[named("11111111111111111")], "g");
        st.note_emojis(&[named("22222222222222222")], "other");
        let mut b = json!({ "content": r"<:ok:11111111111111111> <a:ok:11111111111111111> <:no:22222222222222222> \<:no:22222222222222222>" });
        message(&mut b, "2", false, &s, &st);
        assert_eq!(
            b["content"],
            r"<:ok:11111111111111111> [ok](https://cdn.discordapp.com/emojis/11111111111111111.gif?size=48&name=ok&lossless=true) [no](https://cdn.discordapp.com/emojis/22222222222222222.webp?size=48&name=no&lossless=true) \<:no:22222222222222222>"
        );
        st.premium = 2;
        let mut b = json!({ "content": "<a:ok:11111111111111111>" });
        message(&mut b, "2", false, &s, &st);
        assert_eq!(b["content"], "<a:ok:11111111111111111>");
        // Emojis that aren't there (anymore) stay what was typed, unless not all are known.
        st.premium = 0;
        let sent = |st: &State| {
            let mut b = json!({ "content": "<:no:22222222222222222>" });
            (message(&mut b, "2", false, &s, st), b["content"] == "<:no:22222222222222222>")
        };
        assert_eq!(sent(&st), (true, false));
        // In code they're text, and a backslash can be escaped itself.
        for (c, same) in [
            ("`<:no:22222222222222222>`", true),
            ("```\n` <:no:22222222222222222>```", true),
            ("``a` <:no:22222222222222222>``", true),
            ("`a` <:no:22222222222222222>", false),
            (r"\\<:no:22222222222222222>", false),
            ("a` <:no:22222222222222222>", false),
        ] {
            let mut b = json!({ "content": c });
            assert_eq!((message(&mut b, "2", false, &s, &st), b["content"] == c), (!same, same), "{c}");
        }
        st.note_emojis(&[], "other");
        assert_eq!((sent(&st), st.emojis.len(), st.emoji_names.len()), ((false, true), 1, 1));
        st.partly = true;
        assert_eq!(sent(&st), (true, false));
    }
    #[test]
    fn emojis_of_roles_are_usable_and_locked_ones_are_not() {
        let (s, mut st) = (nitro(), State::default());
        st.channel_guild.insert("2".into(), "h".into());
        let e = |id: &str, more: Value| {
            let mut e = json!({ "id": id, "name": "ok", "available": true });
            e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            e
        };
        let (a, b, c) = ("11111111111111111", "11111111111111112", "11111111111111113");
        st.note_guild(&json!({ "id": "g", "emojis": [e(a, json!({ "managed": true, "roles": ["5"] })), e(b, json!({ "managed": true, "roles": ["6"] })), e(c, json!({ "available": false }))] }));
        st.guilds.get_mut("g").unwrap().my_roles = vec!["5".into()];
        let sent = |id: &str, st: &State| !message(&mut json!({ "content": format!("<a:ok:{id}>") }), "2", false, &s, st);
        assert_eq!([a, b, c].map(|i| sent(i, &st)), [true, false, false]);
        st.premium = 2;
        assert_eq!([a, b, c].map(|i| sent(i, &st)), [true, true, false]);
        st.note_emojis(&[e(c, json!({}))], "g");
        assert!(sent(c, &st) && !st.role_emojis.contains_key(a));
    }
    #[test]
    fn asks_before_links_without_a_picture() {
        let (s, mut st) = (nitro(), State::default());
        st.emojis.insert("22222222222222222".into(), "g".into());
        let sent = |c: &str| message(&mut json!({ "content": c }), "2", false, &s, &st);
        assert!(sent("<:no:22222222222222222>") && !sent(r"hi \<:no:22222222222222222>") && !sent("teh"));
        assert!(!stickers(&mut json!({ "sticker_ids": ["3"] }), "2", &s, &st).0);
        st.note_sticker(&json!({ "id": "3", "name": "a cat", "format_type": 4 }), "other");
        assert!(stickers(&mut json!({ "sticker_ids": ["3"] }), "2", &s, &st).0);
        let ask = || {
            let (tx, rx) = tokio::sync::oneshot::channel();
            (Arc::new(std::sync::Mutex::new(Some(tx))), rx)
        };
        for (n, want) in [Answer::Yes, Answer::No, Answer::Always].into_iter().enumerate() {
            let (tx, mut rx) = ask();
            let d = hold_on(&tx);
            let Press::Answer(to, a) = &d.buttons[n].1 else { panic!() };
            let _ = to.lock().unwrap().take().unwrap().send(*a);
            assert_eq!(rx.try_recv(), Ok(want));
        }
        // Closed without an answer.
        let (tx, rx) = ask();
        let d = hold_on(&tx);
        drop((tx, d));
        assert!(rx.blocking_recv().is_err());
    }
    #[test]
    fn fake_links_stand_apart_and_follow_the_options() {
        let (mut s, mut st) = (nitro(), State::default());
        st.emojis.insert("22222222222222222".into(), "g".into());
        s.fake_nitro_link_text = "e: {{NAME}}".into();
        let sent = |s: &Settings| {
            let mut b = json!({ "content": "a<:no:22222222222222222>b" });
            message(&mut b, "2", false, s, &st);
            b["content"].as_str().unwrap().to_string()
        };
        assert_eq!(sent(&s), "a [e: no](https://cdn.discordapp.com/emojis/22222222222222222.webp?size=48&name=no&lossless=true) b");
        s.fake_nitro_links = false;
        assert_eq!(sent(&s), "a https://cdn.discordapp.com/emojis/22222222222222222.webp?size=48&name=no&lossless=true b");
    }
    #[test]
    fn what_a_server_lost_can_be_picked() {
        let (mut s, mut st) = (nitro(), State::default());
        let g = json!({ "id": "5", "properties": {}, "emojis": [{ "id": "11111111111111111", "name": "ok", "animated": false, "require_colons": true, "available": false }], "stickers": [{ "id": "3", "name": "a cat", "format_type": 1, "available": false }], "soundboard_sounds": [{ "sound_id": "4", "name": "quack", "available": false }], "available": false });
        st.note_guild(&g);
        st.channel_guild.insert("2".into(), "5".into());
        let seen = |s: &Settings, st: &mut State| {
            let mut g = g.clone();
            crate::plugins::rewrite(&mut g, s, st, None);
            [&g["emojis"][0], &g["stickers"][0], &g["soundboard_sounds"][0], &g].map(|x| x["available"] == true)
        };
        assert_eq!(seen(&s, &mut st), [true, true, true, false]);
        // Sent, they're links, also in their own server.
        assert!(
            message(&mut json!({ "content": "<:ok:11111111111111111>" }), "2", false, &s, &st)
                && stickers(&mut json!({ "sticker_ids": ["3"] }), "2", &s, &st).0
        );
        (s.fake_nitro_emojis, s.fake_nitro_stickers) = (false, false);
        assert_eq!(seen(&s, &mut st), [false, false, true, false]);
        s.plugins.fake_nitro = false;
        assert_eq!(seen(&s, &mut st), [false; 4]);
    }
    #[test]
    fn only_stickers_that_need_it_become_links() {
        let (s, mut st) = (nitro(), State::default());
        st.channel_guild.insert("2".into(), "g".into());
        st.note_sticker(&json!({ "id": "1", "name": "mine", "format_type": 1 }), "g");
        st.note_sticker(&json!({ "id": "3", "name": "a cat", "format_type": 4 }), "other");
        st.note_sticker(&json!({ "id": "4", "name": "wumpus", "format_type": 3 }), "");
        let sent = |ids: Value, st: &State| {
            let mut b = json!({ "content": "hi", "sticker_ids": ids });
            stickers(&mut b, "2", &s, st);
            b
        };
        for id in ["1", "4", "5"] {
            assert_eq!(sent(json!([id]), &st), json!({ "content": "hi", "sticker_ids": [id] }))
        }
        let link = json!({ "content": "hi [a cat](https://media.discordapp.net/stickers/3.gif?size=160&name=a+cat&lossless=true)" });
        assert_eq!(sent(json!(["3"]), &st), link);
        st.premium = 1;
        assert_eq!(sent(json!(["3"]), &st), link);
        st.premium = 2;
        assert_eq!(sent(json!(["3"]), &st)["sticker_ids"], json!(["3"]));
    }
    #[test]
    fn animated_stickers_become_files() {
        let (s, mut st) = (Settings { fake_nitro_sticker_size: 320, ..nitro() }, State::default());
        for (i, f) in [("1", 1), ("2", 2), ("3", 2)] {
            st.note_sticker(&json!({ "id": i, "name": "x", "format_type": f }), "other")
        }
        let sent = |ids: Value| {
            let mut b = json!({ "content": "", "nonce": "1", "sticker_ids": ids });
            let r = stickers(&mut b, "9", &s, &st);
            (r, b)
        };
        // No link, and the text stays as it was.
        assert_eq!(sent(json!(["2"])), ((false, Some("2".into())), json!({ "content": "", "nonce": "1" })));
        assert_eq!(animation("2", &s), "https://media.discordapp.net/stickers/2.png?size=320");
        // Never more than one file.
        let ((links, file), b) = sent(json!(["1", "2", "3", "4"]));
        assert_eq!(
            (links, file.as_deref(), &b["sticker_ids"], b["content"].as_str().unwrap().matches("/stickers/").count()),
            (true, Some("2"), &json!(["4"]), 2)
        );
        // Behind the files that are there.
        let mut b = json!({ "attachments": [{ "id": "0", "filename": "a.png" }, { "id": "4", "filename": "b.png" }] });
        attach(&mut b, "2.gif", "u/2.gif");
        assert_eq!(b["attachments"][2], json!({ "id": "5", "filename": "2.gif", "uploaded_filename": "u/2.gif" }));
        let mut b = json!({});
        attach(&mut b, "2.gif", "u/2.gif");
        assert_eq!(b["attachments"], json!([{ "id": "0", "filename": "2.gif", "uploaded_filename": "u/2.gif" }]));
    }
    #[test]
    fn what_was_only_ever_a_link_is_known() {
        let (s, mut st) = (nitro(), State::default());
        let mut see = |m: Value| {
            crate::plugins::messages::incoming(&mut m.clone(), &s, &mut st);
            let mut l: Vec<_> = std::mem::take(&mut st.new_fakes).into_iter().map(|i| (st.fakes[&i], i)).collect();
            l.sort();
            l
        };
        let link = |i: u32| format!("https://cdn.discordapp.com/emojis/{i}.webp?size=48&name=ok");
        let no = |i: &str| (false, i.to_string());
        let yes = |i: &str| (true, i.to_string());
        assert_eq!(see(json!({ "id": "91", "channel_id": "2", "content": link(1) })), [yes("1")]);
        assert_eq!(see(json!({ "id": "92", "channel_id": "2", "content": link(1) })), []);
        // Real ones are only of interest once they were taken for fake ones, and stay real.
        assert_eq!(
            see(json!({ "id": "93", "channel_id": "2", "content": "<:ok:3> `<:ok:1>`", "sticker_items": [{ "id": "4", "name": "x", "format_type": 1 }] })),
            []
        );
        assert_eq!(see(json!({ "id": "94", "channel_id": "2", "content": "a <a:ok:1>" })), [no("1")]);
        for i in [1, 3] {
            assert_eq!(see(json!({ "id": "95", "channel_id": "2", "content": link(i) })), [])
        }
        assert_eq!(see(json!({ "id": "96", "channel_id": "2", "content": "https://media.discordapp.net/stickers/4.png?size=160&name=x" })), []);
        // Also in forwarded ones.
        assert_eq!(
            see(
                json!({ "id": "97", "channel_id": "2", "content": "", "message_snapshots": [{ "message": { "content": "https://media.discordapp.net/stickers/5.png?size=160&name=x" } }] })
            ),
            [yes("5")]
        );
    }
    #[test]
    fn fake_links_look_real_again() {
        let mut s = nitro();
        let e = "[ok](https://cdn.discordapp.com/emojis/11111111111111111.gif?size=48&name=ok&lossless=true)";
        let x = "[a cat](https://media.discordapp.net/stickers/3.png?size=160&name=a+cat&lossless=true)";
        let seen = |c: &str, s: &Settings| {
            let mut m = json!({ "content": c, "embeds": [{ "type": "image", "url": c.split_once("](").map_or("", |x| x.1.trim_end_matches(')')) }, { "type": "rich" }] });
            unfake(&mut m, s, &State::default());
            m
        };
        assert_eq!(seen(e, &s), json!({ "content": "<a:ok:11111111111111111>", "embeds": [{ "type": "rich" }] }));
        assert_eq!(seen(x, &s), json!({ "content": "", "embeds": [{ "type": "rich" }], "sticker_items": [{ "id": "3", "name": "a cat", "format_type": 1 }] }));
        assert_eq!(seen("https://cdn.discordapp.com/emojis/1.webp?size=48&animated=true", &s)["content"], "<a:FakeNitroEmoji:1>");
        // Forwarded.
        let mut m = json!({ "id": "1", "channel_id": "2", "author": { "id": "3" }, "content": "", "message_snapshots": [{ "message": { "content": e, "embeds": [] } }, { "message": { "content": x } }, {}] });
        crate::plugins::rewrite(&mut m, &s, &mut State::default(), None);
        assert_eq!(
            m["message_snapshots"],
            json!([{ "message": { "content": "<a:ok:11111111111111111>", "embeds": [] } }, { "message": { "content": "", "sticker_items": [{ "id": "3", "name": "a cat", "format_type": 1 }] } }, {}])
        );
        for c in [format!("look {e}"), "https://example.com/a.png".into(), "<https://media.discordapp.net/stickers/3.png>".into(), "hello".into()] {
            let m = seen(&c, &s);
            assert_eq!((&m["content"], m["embeds"].as_array().unwrap().len()), (&json!(c), 2))
        }
        s.fake_nitro_transform_compound = true;
        let m = seen(&format!("look {e} and {x}"), &s);
        assert_eq!((&m["content"], &m["sticker_items"][0]["id"]), (&json!("look <a:ok:11111111111111111> and"), &json!("3")));
        for c in [format!("`{e}`"), format!("```\n{e}\n```"), format!("``a ` {e}``")] {
            assert_eq!(seen(&c, &s)["content"], c)
        }
        assert_eq!(seen(&format!("`{e}` {e}"), &s)["content"], format!("`{e}` <a:ok:11111111111111111>"));
        s.fake_nitro_transform_emojis = false;
        assert_eq!(seen(e, &s)["content"], e);
    }
    #[test]
    fn animated_stickers_come_as_files() {
        let mut s = nitro();
        let mut known = State::default();
        known.stickers.insert("3".into(), Sticker { name: "a cat".into(), ..Default::default() });
        known.emoji_names.insert("5".into(), "real".into());
        let gif = |name: &str| json!({ "id": "1", "filename": name, "content_type": "image/gif" });
        let m = json!({ "content": "look at this", "attachments": [gif("3.gif"), gif("4.gif"), gif("cat.gif")] });
        let mut seen = m.clone();
        unfake(&mut seen, &s, &known);
        assert_eq!(
            seen,
            json!({ "content": "look at this", "attachments": [gif("4.gif"), gif("cat.gif")], "sticker_items": [{ "name": "a cat", "id": "3", "format_type": 2 }] })
        );
        s.fake_nitro_transform_stickers = false;
        let mut same = m.clone();
        unfake(&mut same, &s, &known);
        assert_eq!(same, m);
        // A known sticker has its real name.
        s.fake_nitro_transform_stickers = true;
        let mut l = json!({ "content": "https://media.discordapp.net/stickers/3.png?name=other" });
        unfake(&mut l, &s, &known);
        assert_eq!(l["sticker_items"][0]["name"], "a cat");
        let mut l = json!({ "content": "https://cdn.discordapp.com/emojis/5.webp?name=other" });
        unfake(&mut l, &s, &known);
        assert_eq!(l["content"], "<:real:5>");
    }
    #[test]
    fn editing_keeps_what_the_edit_box_does_not_show() {
        let (mut s, mut st) = (nitro(), State::default());
        s.fake_nitro_transform_compound = true;
        st.stickers.insert("3".into(), Sticker { name: "a cat".into(), ..Default::default() });
        let (e, x) = (
            "[ok](https://cdn.discordapp.com/emojis/11111111111111111.gif?size=48&name=ok&lossless=true)",
            "[a cat](https://media.discordapp.net/stickers/4.png?size=160&name=a+cat&lossless=true)",
        );
        let gif = json!({ "id": "8", "filename": "3.gif", "content_type": "image/gif" });
        st.cache_message(&json!({ "id": "1", "content": format!("hi {e} {x}"), "attachments": [gif, { "id": "9", "filename": "a.png" }] }));
        let edited = |b: Value, st: &State| {
            let mut b = b;
            refake(&mut b, "1", &s, st);
            b
        };
        let mut seen = st.messages["1"].msg.clone();
        unfake(&mut seen, &s, &st);
        assert_eq!((&seen["content"], seen.list("sticker_items").len()), (&json!("hi <a:ok:11111111111111111>"), 2));
        assert_eq!(
            edited(json!({ "content": "hello <a:ok:11111111111111111>`<a:ok:11111111111111111>`", "attachments": [{ "id": "9" }] }), &st),
            json!({ "content": format!("hello {e}`<a:ok:11111111111111111>` {x}"), "attachments": [{ "id": "9" }, { "id": "8" }] })
        );
        // The emoji was taken out, or the link typed again.
        assert_eq!(edited(json!({ "content": "" }), &st)["content"], x);
        assert_eq!(edited(json!({ "content": format!("{x} a") }), &st)["content"], format!("{x} a"));
        // Nothing but what's hidden, and nothing without a text.
        assert_eq!(edited(json!({ "flags": 4 }), &st), json!({ "flags": 4 }));
        st.cache_message(&json!({ "id": "1", "content": "plain" }));
        assert_eq!(edited(json!({ "content": "<a:ok:11111111111111111>" }), &st)["content"], "<a:ok:11111111111111111>");
    }
    #[test]
    fn text_rules() {
        let r = |f: &str, t: &str, regex, inc: &str| Rule { find: f.into(), replace: t.into(), regex, only_if_includes: inc.into(), ..Default::default() };
        assert_eq!(
            replace("teh cat 12", &[r("teh", "the", false, ""), r(r"(\d)(\d)", "$2$1", true, ""), r("cat", "dog", false, "nope"), r("(", "", true, "")]),
            "the cat 21"
        );
        assert_eq!(replace("brb, brb", &[r("brb ", "be right back ", false, "")]), "brb, be right back");
        assert_eq!(replace("Teh teh", &[r("/teh/i", "the", true, "")]), "the teh");
        assert_eq!(replace("Teh teh", &[r("/teh/gi", "[$&]$x", true, "")]), "[Teh]$x [teh]$x");
        assert_eq!(replace("a1 b1", &[r(r"(?<=b)(\d)", r"$10\nx", true, "")]), "a1 b10\nx");
        // Only on new messages, and not where rules are shared.
        let s = Settings { text_replace: vec![r("teh", "the", false, "")], ..Settings::busy() };
        let sent = |ch: &str, editing| {
            let mut b = json!({ "content": "teh" });
            message(&mut b, ch, editing, &s, &State::default());
            b["content"].as_str().unwrap().to_string()
        };
        assert_eq!([sent("2", false), sent("2", true), sent(RULES_CHANNEL, false)], ["the", "teh", "teh"]);
        // Simple ones come first, and later rules see what they made.
        assert_eq!(replace("one", &[r("two", "three", true, "two"), r("one", "two", false, "")]), "three");
    }
}
