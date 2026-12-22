//! What the user sends: NoReplyMention, TextReplace and FakeNitro.
use crate::{settings::{Rule, Settings}, state::{Json, State}};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;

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
    RE.get_or_init(|| Regex::new(r"\$(?:(\$)|(&)|(\d{1,2})|<(\w+)>)?").unwrap()).replace_all(t, |m: &regex::Captures| {
        if m.get(2).is_some() { "${0}".into() } else if let Some(g) = m.get(4) { format!("${{{}}}", g.as_str()) } else if let Some(g) = m.get(3) {
            // $10 is the first group and a 0 when there's no tenth.
            let has = |g: &str| g.parse::<usize>().is_ok_and(|n| n > 0 && n <= groups);
            let (g, rest) = if has(g.as_str()) { (g.as_str(), "") } else { g.as_str().split_at(1) };
            if has(g) { format!("${{{g}}}{rest}") } else { format!("$${g}{rest}") }
        } else { "$$".to_string() }
    }).into_owned()
}

/// Simple rules first, then regular expressions, each on what the ones before made of it.
pub fn replace(text: &str, rules: &[Rule]) -> String {
    let mut t = text.to_string();
    for r in [false, true].into_iter().flat_map(|x| rules.iter().filter(move |r| r.regex == x && !r.find.is_empty())) {
        if !r.only_if_includes.is_empty() && !t.contains(&r.only_if_includes) { continue }
        let to = r.replace.replace("\\n", "\n");
        if r.regex {
            let Ok((re, all)) = pattern(&r.find) else { continue };
            let to = template(&to, re.captures_len() - 1);
            if let Ok(n) = re.try_replacen(&t, !all as usize, to.as_str()).map(|n| n.into_owned()) { t = n }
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

/// `POST /channels/{id}/messages` and `PATCH .../messages/{id}` bodies.
pub fn message(b: &mut Value, channel: &str, editing: bool, s: &Settings, st: &State) {
    if s.plugins.text_replace && !s.text_replace.is_empty() && channel != RULES_CHANNEL {
        if let Some(c) = b.s("content").filter(|c| !c.is_empty()) { let n = replace(c, &s.text_replace); if !n.trim().is_empty() { b["content"] = n.into() } }
    }
    if s.plugins.fake_nitro && s.fake_nitro_emojis && st.premium == 0 { nitro(b, channel, s, st) }
    if s.plugins.no_reply_mention && !editing && b.get("message_reference").and_then(|r| r.s("message_id")).is_some() && b["message_reference"]["type"].as_u64().unwrap_or(0) == 0 {
        let to = b["message_reference"].s("message_id").and_then(|m| st.messages.get(m)).and_then(|m| m.msg["author"].s("id")).unwrap_or("");
        if !s.reply_ping_users.iter().any(|u| u == to) {
            if !b["allowed_mentions"].is_object() { b["allowed_mentions"] = json!({ "parse": ["users", "roles", "everyone"] }) }
            b["allowed_mentions"]["replied_user"] = false.into();
        }
    }
}

fn nitro(b: &mut Value, channel: &str, s: &Settings, st: &State) {
    static RE: OnceLock<Regex> = OnceLock::new();
    // An escaped emoji (`\<:x:1>`) is text the user wants to see.
    let re = RE.get_or_init(|| Regex::new(r"(\\?)<(a?):(\w{2,32}):(\d{17,20})>").unwrap());
    let here = st.channel_guild.get(channel);
    if let Some(c) = b.s("content") {
        let n = re.replace_all(c, |m: &regex::Captures| {
            let usable = &m[2] != "a" && here.is_some() && st.emojis.get(&m[4]) == here;
            if usable || !m[1].is_empty() { return m[0].to_string() }
            format!("[{}](https://cdn.discordapp.com/emojis/{}.{}?size={}&name={})", &m[3], &m[4], if &m[2] == "a" { "gif" } else { "webp" }, s.fake_nitro_emoji_size, &m[3])
        }).into_owned();
        if n != c { b["content"] = n.into() }
    }
}

/// Stickers from other servers become links. `foreign` says whether the account can't send one.
pub fn stickers(b: &mut Value, foreign: impl Fn(&str) -> bool) {
    let ids: Vec<String> = b.list("sticker_ids").iter().filter_map(|i| i.as_str().map(Into::into)).collect();
    let (bad, ok): (Vec<_>, Vec<_>) = ids.into_iter().partition(|i| foreign(i));
    if bad.is_empty() { return }
    let links: Vec<String> = bad.iter().map(|i| format!("https://media.discordapp.net/stickers/{i}.png?size=160")).collect();
    let c = b.s("content").unwrap_or("").to_string();
    b["content"] = format!("{c}\n{}", links.join("\n")).trim().into();
    if ok.is_empty() { b.as_object_mut().unwrap().remove("sticker_ids"); } else { b["sticker_ids"] = json!(ok) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replies_do_not_ping_unless_allowed() {
        let (mut s, mut st) = (Settings::default(), State::default());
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
        s.reply_ping_users = vec!["77".into()];
        let mut b = reply;
        message(&mut b, "2", false, &s, &st);
        assert!(b.get("allowed_mentions").is_none());
    }
    #[test]
    fn emoji_links_only_where_needed() {
        let (s, mut st) = (Settings::default(), State::default());
        st.channel_guild.insert("2".into(), "g".into());
        st.emojis.insert("11111111111111111".into(), "g".into());
        let mut b = json!({ "content": r"<:ok:11111111111111111> <a:ok:11111111111111111> <:no:22222222222222222> \<:no:22222222222222222>" });
        message(&mut b, "2", false, &s, &st);
        assert_eq!(b["content"], r"<:ok:11111111111111111> [ok](https://cdn.discordapp.com/emojis/11111111111111111.gif?size=48&name=ok) [no](https://cdn.discordapp.com/emojis/22222222222222222.webp?size=48&name=no) \<:no:22222222222222222>");
        st.premium = 2;
        let mut b = json!({ "content": "<a:ok:11111111111111111>" });
        message(&mut b, "2", false, &s, &st);
        assert_eq!(b["content"], "<a:ok:11111111111111111>");
    }
    #[test]
    fn text_rules() {
        let r = |f: &str, t: &str, regex, inc: &str| Rule { find: f.into(), replace: t.into(), regex, only_if_includes: inc.into() };
        assert_eq!(replace("teh cat 12", &[r("teh", "the", false, ""), r(r"(\d)(\d)", "$2$1", true, ""), r("cat", "dog", false, "nope"), r("(", "", true, "")]), "the cat 21");
        assert_eq!(replace("brb, brb", &[r("brb ", "be right back ", false, "")]), "brb, be right back");
        assert_eq!(replace("Teh teh", &[r("/teh/i", "the", true, "")]), "the teh");
        assert_eq!(replace("Teh teh", &[r("/teh/gi", "[$&]$x", true, "")]), "[Teh]$x [teh]$x");
        assert_eq!(replace("a1 b1", &[r(r"(?<=b)(\d)", r"$10\nx", true, "")]), "a1 b10\nx");
        // Simple ones come first, and later rules see what they made.
        assert_eq!(replace("one", &[r("two", "three", true, "two"), r("one", "two", false, "")]), "three");
    }
}
