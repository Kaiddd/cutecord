//! MessageLogger, UnsuppressEmbeds, ValidReply and ValidUser.
use crate::{
    dimmed::{EDITED, MARK},
    settings::Settings,
    sized,
    state::{now_secs, secs_from_iso, written, Json, Old, State},
};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

pub fn is_message(v: &Value) -> bool {
    v.s("id").is_some() && v.s("channel_id").is_some() && v.s("content").is_some() && v.get("author").is_some_and(Value::is_object)
}

fn author(m: &Value) -> &str {
    m.get("author").and_then(|a| a.s("id")).unwrap_or("")
}

fn logged(m: &Value, s: &Settings, st: &State) -> bool {
    s.plugins.message_logger
        && !(s.logger_ignore_self && author(m) == st.me)
        && !(s.logger_ignore_bots && m["author"]["bot"] == true)
        && !s.logger_ignore_users.iter().any(|u| u == author(m))
        // Vencord's own bot, where people ask for help with Vencord.
        && !(author(m) == "1017176847865352332" && m.s("channel_id").and_then(|c| st.guilds.get(st.channel_guild.get(c)?)?.channels.get(c).or(st.threads.get(c))?.s("parent_id")) == Some("1108135649699180705"))
        // Only shown to you, so never deleted for anybody else.
        && m["flags"].as_u64().unwrap_or(0) & 64 == 0
        && !m.s("channel_id").is_some_and(|c| {
            let guild = m.s("guild_id").or_else(|| st.channel_guild.get(c).map(String::as_str));
            // A thread's channel and a channel's category count too.
            let parent = guild.and_then(|g| st.guilds.get(g)?.channels.get(c).or(st.threads.get(c))?.s("parent_id"));
            s.logger_ignore_channels.iter().any(|x| x == c || Some(&**x) == parent) || s.logger_ignore_servers.iter().any(|g| Some(g.as_str()) == guild)
        })
}

/// UnsuppressEmbeds: whether to suppress or restore, and the flags to send. The menu also has to offer Delete.
pub fn embed_change(st: &State, ch: &str, id: &str) -> Option<(bool, u64)> {
    const SUPPRESSED: u64 = 1 << 2;
    let m = &st.messages.get(id).filter(|c| !c.removed)?.msg;
    if ch.parse::<u64>().is_err()
        || id.parse::<u64>().is_err()
        || m.s("channel_id") != Some(ch)
        || st.me.is_empty()
        || st.unseen(&[ch])
        || st.deleted.contains_key(id)
        || st.gone.contains(id)
    {
        return None;
    }
    let flags = match m.get("flags") {
        None => 0,
        Some(f) => f.as_u64()?,
    };
    let suppress = flags & SUPPRESSED == 0;
    if suppress && m.list("embeds").is_empty() && !m.list("message_snapshots").iter().any(|x| !x["message"].list("embeds").is_empty()) {
        return None;
    }
    let parent = match st.threads.get(ch) {
        Some(t) => t.s("parent_id")?,
        None => ch,
    };
    if st.unseen(&[parent]) {
        return None;
    }
    if m["author"].s("id")? == st.me && !may_embed(st, parent)? {
        return None;
    }
    Some((suppress, flags ^ SUPPRESSED))
}

/// Unknown permissions wait for ordinary channel data. Never look anything up for a menu.
fn may_embed(st: &State, ch: &str) -> Option<bool> {
    let Some(g) = st.channel_guild.get(ch) else { return st.dms.contains(ch).then_some(true) };
    let guild = st.guilds.get(g)?;
    let channel = guild.channels.get(ch)?;
    if guild.owner_id == st.me {
        return Some(true);
    }
    let bits = |p: &Value| p.is_u64() || p.as_str().is_some_and(|p| p.parse::<u64>().is_ok());
    let known = |r: &String| guild.roles.get(r).is_some_and(|v| bits(&v["permissions"]));
    if !guild.knows_me || !known(g) || !guild.my_roles.iter().all(known) {
        return None;
    }
    for o in channel["permission_overwrites"].as_array()? {
        if o.s("id").is_none() || !bits(&o["allow"]) || !bits(&o["deny"]) {
            return None;
        }
    }
    Some(guild.permissions(g, &st.me, channel) & crate::state::EMBED_LINKS != 0)
}

/// Flags and previews often arrive without the author or content.
pub fn embed_update(st: &mut State, d: &Value) {
    let Some(m) = d.s("id").and_then(|i| st.messages.get_mut(i)) else { return };
    if m.msg.s("channel_id") != d.s("channel_id") {
        return;
    }
    for k in ["flags", "embeds", "message_snapshots"] {
        if let Some(v) = d.get(k) {
            m.msg[k] = v.clone()
        }
    }
}

/// Every message that reaches the client, live or from history.
pub fn incoming(m: &mut Value, s: &Settings, st: &mut State) {
    let id = m.s("id").unwrap_or("").to_string();
    // Without the code for it, the edit box opens with the shown text, so the account's own messages stay as they are.
    let ours = author(m) != st.me || st.texts.on();
    if s.log_edits && s.log_attachments && m["attachments"].is_array() && ours && !st.deleted.contains_key(&id) && logged(m, s, st) {
        let gone: Vec<Value> = st
            .messages
            .get(&id)
            .map_or(&[][..], |c| c.msg.list("attachments"))
            .iter()
            .filter(|a| !m.list("attachments").iter().any(|b| b.s("id") == a.s("id")))
            .cloned()
            .collect();
        if !gone.is_empty() {
            st.newly_lost.extend(gone.iter().filter_map(|a| a.s("id").map(Into::into)));
            st.lost.entry(id.clone()).or_default().extend(gone)
        }
    }
    let old = st.messages.get(&id).filter(|c| !c.stored).and_then(|c| Some(Old { text: c.msg.s("content")?.into(), at: written(&c.msg).into() }));
    if let Some(old) = old {
        let changed = Some(old.text.as_str()) != m.s("content") && m.get("edited_timestamp").is_some_and(|t| !t.is_null());
        if changed && s.log_edits && logged(m, s, st) && ours {
            let e = st.edits.entry(id.clone()).or_default();
            if e.last().is_none_or(|l| l.text != old.text) {
                e.push(old)
            }
        }
    }
    // What a reply answered is known from before it was deleted.
    if let (true, Some(q)) = (
        s.plugins.message_logger && quotes(m).is_some() && m["referenced_message"].is_null(),
        st.messages.get(&id).map(|c| &c.msg["referenced_message"]).filter(|q| q.is_object()),
    ) {
        m["referenced_message"] = q.clone()
    }
    st.cache_message(m);
    if (s.plugins.valid_reply || s.plugins.message_logger) && m.get("referenced_message").map_or(m["type"] == 19, Value::is_null) {
        let r = m.get("message_reference").and_then(|r| r.s("message_id")).and_then(|r| st.messages.get(r)).map(|c| c.msg.clone());
        // Left undecorated: the tree walk reaches it next and treats it like any other message.
        // Null, for one that's gone, makes Discord say it was deleted.
        if let Some(r) = r.or_else(|| m["message_reference"].s("message_id").filter(|r| st.gone.contains(*r)).map(|_| Value::Null)) {
            m["referenced_message"] = r
        }
    }
    if s.plugins.fake_nitro {
        super::outgoing::unfake_noted(m, s, st);
        // Forwarded ones.
        for x in m.get_mut("message_snapshots").and_then(Value::as_array_mut).into_iter().flatten() {
            if x["message"].is_object() {
                super::outgoing::unfake_noted(&mut x["message"], s, st)
            }
        }
    }
    decorate(m, s, st);
}

/// FixImagesQuality: Discord shows its media proxy's small, compressed copy of a picture. With the code in sized.rs, it uses the
/// addresses Vencord makes: all of the picture, or at most 2000x1200 pixels of it. Without that, only links to originals
/// are used as they are.
pub fn picture(a: &mut Value, s: &Settings) {
    if a.s("filename").is_none() || !a.s("content_type").is_some_and(|t| t.starts_with("image/") && t != "image/gif") {
        return;
    }
    let size = |k: &str| a.get(k).and_then(Value::as_u64).unwrap_or(0);
    let pixels = size("width") * size("height");
    let Some(url) = a.s("url").filter(|u| u.starts_with("https://cdn.discordapp.com/attachments/")).map(str::to_string) else { return };
    let Some(proxy) = a.s("proxy_url").map(str::to_string) else { return };
    if pixels == 0 {
        return;
    }
    if sized::ON.load(Ordering::Relaxed) && !s.original_images_in_chat && proxy.starts_with("https://media.discordapp.net/attachments/") && proxy.contains('?')
    {
        if proxy.contains(sized::END) {
            return;
        }
        let less = (pixels as f64 / sized::LIMIT as f64).sqrt();
        let part = |k: &str| (size(k) as f64 / less).round();
        let less = if pixels > sized::LIMIT { format!("&width={}&height={}", part("width"), part("height")) } else { String::new() };
        a["proxy_url"] = format!("{}{}{less}", proxy.trim_end_matches('&'), sized::END).into();
        return;
    }
    if pixels <= sized::LIMIT || s.original_images_in_chat {
        a["proxy_url"] = url.into()
    }
}

/// An old version of a message, line by line, as text that dimmed.rs makes look like Vencord's: normal, only fainter.
/// Code blocks can't be made of that, and stay as they are. `mark` is the "(edited)" that goes behind it.
fn dimmed(old: &str, mark: &str) -> String {
    let (mut out, fences) = faint(old);
    // "(edited)" goes after the last line, or below a code block or a heading.
    match out.last_mut() {
        Some((l, true)) => {
            // One of these left open in the text would end at the first one of ours.
            let own = ["__", "~~"].iter().all(|x| l.matches(x).count() % 2 == 0);
            *l += &format!(" {}", if own { mark } else { "(edited)" })
        }
        Some((l, _)) if (!l.trim_end().ends_with("```") || fences % 2 == 1) && !l.starts_with('#') => *l += " (edited)",
        // Also for a picture that got a text later.
        _ => out.push((format!("-# {mark}"), true)),
    }
    out.iter().map(|(l, ours)| if *ours { format!("{l}{}{MARK}\n", base(l)) } else { format!("{l}\n") }).collect()
}
/// The same for a translation: also in italics. `ours`: whether there's the code for that look.
pub fn aside(text: &str, ours: bool) -> String {
    let lines = faint(text).0.into_iter().map(|(l, small)| {
        if !small {
            return l;
        }
        let (start, t) = l.split_at(if l.starts_with("-# \u{2022} ") { "-# \u{2022} ".len() } else { 3 });
        // Whichever of the two isn't in there already.
        let by = ["*", "_"].into_iter().find(|x| !t.contains(x) && !t.ends_with('\\')).unwrap_or("");
        let l = format!("{start}{by}{t}{by}");
        if ours {
            format!("{l}{}{MARK}", base(&l))
        } else {
            l
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}
/// Its lines, and which of them are to look fainter. Also how many fences of code there are.
fn faint(old: &str) -> (Vec<(String, bool)>, usize) {
    let fences = old.matches("```").count();
    let (mut out, mut open) = (vec![], false);
    for l in old.lines() {
        let n = if fences.is_multiple_of(2) { l.matches("```").count() } else { 0 };
        let (t, heading) = (l.trim(), l.trim_start_matches('#'));
        if open || n > 0 {
            out.push((l.to_string(), false))
        }
        // These have a size of their own, and can't be both.
        else if t.starts_with("-# ") || heading.starts_with(' ') && (1..=3).contains(&(l.len() - heading.len())) && !heading.trim().is_empty() {
            out.push((t.into(), false))
        } else if let Some(x) = ["- ", "* "].iter().find_map(|x| t.strip_prefix(x)) {
            out.push((format!("-# \u{2022} {x}"), true))
        } else if !t.is_empty() {
            out.push((format!("-# {t}"), true))
        }
        open ^= n % 2 == 1;
    }
    (out, fences)
}

/// What goes between a line and `MARK`: a blank letter if Discord wouldn't keep the mark behind that line's last one, or if the line
/// ends with a link, which the mark would become part of.
fn base(l: &str) -> &'static str {
    let hidden = |c: char| matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e0000}'..='\u{e0fff}');
    if l.ends_with(hidden) || l.rsplit(char::is_whitespace).next().is_some_and(|w| w.contains("://") && !w.ends_with([')', '>'])) {
        " \u{2800}"
    } else {
        ""
    }
}

/// "(edited)" with a tooltip that says when, like Vencord's: a link with a title. It would lead to the message itself, but dimmed.rs takes that away.
fn edited(m: &Value, st: &State, at: &str) -> String {
    let (Some(id), Some(ch), Some(at)) = (m.s("id"), m.s("channel_id"), secs_from_iso(at)) else { return EDITED.into() };
    let g = m.s("guild_id").or(st.channel_guild.get(ch).map(|g| &**g)).unwrap_or("@me");
    // Either kind of quote would end it.
    format!("[{EDITED}](<https://discord.com/channels/{g}/{ch}/{id}> \"{}\")", crate::server::full_date(at).replace('\'', "\u{2019}").replace('"', ""))
}

/// Puts a message's old versions above its text, and files an edit took from it back. Without the code for Vencord's look, or
/// with cutecord's own style, they're Discord's small grey text. With the code for it (see shown.rs), only what's drawn changes.
pub fn decorate(m: &mut Value, s: &Settings, st: &mut State) {
    let id = &m.s("id").unwrap_or("").to_string();
    let mut text = String::new();
    let fake = st.faked.get(id).filter(|_| s.plugins.edit_messages);
    let olds = st.edits.get(id).filter(|_| s.inline_edits && fake.is_none()).map_or(&[][..], |e| e);
    for (i, Old { text: old, .. }) in olds.iter().enumerate() {
        // Until when it said that.
        if st.dimmed && s.delete_style != "cutecord" {
            text += &dimmed(old, &edited(m, st, olds.get(i + 1).map_or(written(m), |n| &n.at)));
            continue;
        }
        let lines: Vec<_> = old.lines().filter(|l| !l.trim().is_empty()).map(|l| format!("-# {l}")).collect();
        text += &if lines.is_empty() { "-# (edited)\n".into() } else { format!("{} (edited)\n", lines.join("\n")) };
    }
    let lost = st.lost.get(id).filter(|_| s.log_attachments).cloned().unwrap_or_default();
    // Pictures are grey instead, like in Vencord.
    let grey = |a: &Value| st.greyed && s.red_deletes() && a.s("content_type").is_some_and(|t| t.starts_with("image/"));
    for a in lost.iter().filter(|a| !grey(a)) {
        text += &format!("-# {} (deleted)\n", a.s("filename").unwrap_or("file").replace(['_', '*', '~', '`', '|'], " "))
    }
    let says = fake.map(String::as_str).or(m.s("content")).unwrap_or("").to_string();
    text += &says;
    if let Some(at) = st.deleted.get(id) {
        if !st.red || !s.red_deletes() {
            text += &format!("\n-# deleted <t:{at}:R>")
        }
        // Discord only draws a message in red (see logged.rs) once something about it is different; this can't be seen.
        else if !text.is_empty() && !st.plain.contains(id) {
            text.push(' ')
        }
    }
    let text = text.trim_start_matches('\n').to_string();
    // What's different about how it's drawn, apart from its text.
    let look = if st.deleted.contains_key(id) {
        format!("{} {}", s.delete_style, st.plain.contains(id))
    } else if lost.iter().any(grey) {
        "grey".into()
    } else {
        String::new()
    };
    // A translation must never become part of an edit, reply or logged version.
    let translation = st.translations.get(id).filter(|_| s.plugins.translate).and_then(|t| t.display(&text));
    let times = if let Some(translation) = translation {
        st.texts.show(id, Some(translation), &look).or_else(|| {
            st.translations.remove(id);
            st.translation_dirty = true;
            st.texts.show(id, (text != says).then(|| text.clone()), &look)
        })
    } else {
        st.texts.show(id, (text != says).then(|| text.clone()), &look)
    };
    m["content"] = if times.is_some() || st.texts.on() && author(m) == st.me && look.is_empty() { says } else { text }.into();
    if let Some(n) = times.filter(|n| *n > 0) {
        differ(m, n)
    }
    if let Some(a) = m.get_mut("attachments").and_then(Value::as_array_mut) {
        for l in lost {
            if !a.iter().any(|b| b.s("id") == l.s("id")) {
                a.push(l)
            }
        }
    }
}

/// Discord only draws a message again if something in it changed that can be seen, and it doesn't count when it was written.
/// Which roles it mentions does count, and one that no server has shows nowhere.
fn differ(m: &mut Value, n: u32) {
    if !m["mention_roles"].is_array() {
        m["mention_roles"] = json!([])
    }
    m["mention_roles"].as_array_mut().unwrap().push(n.to_string().into());
}

/// Editing a message sends its files back. Discord doesn't have those that only the logger still shows.
pub fn without_lost(b: &mut Value, id: &str, st: &State) {
    let (Some(lost), Some(a)) = (st.lost.get(id), b.get_mut("attachments").and_then(Value::as_array_mut)) else { return };
    a.retain(|x| !lost.iter().any(|l| l.s("id") == x.s("id")));
}

/// A new message with an older one's id as its nonce takes that one's place, which isn't an edit and so wouldn't be logged.
pub fn nonce(m: &mut Value, st: &State) {
    let takes = |n: &str| Some(n) != m.s("id") && st.messages.contains_key(n);
    if author(m) != st.me && m.s("nonce").is_some_and(takes) {
        m.as_object_mut().unwrap().remove("nonce");
    }
}

/// MESSAGE_DELETE / MESSAGE_DELETE_BULK: messages to show again (not decorated yet), and the ids that really go away.
pub fn deleted(d: &Value, s: &Settings, st: &mut State) -> (Vec<Value>, Vec<String>) {
    let ids: Vec<String> = d.s("id").map(|i| vec![i.to_string()]).unwrap_or_else(|| d.list("ids").iter().filter_map(|i| i.as_str().map(Into::into)).collect());
    let (mut keep, mut gone) = (vec![], vec![]);
    for id in ids {
        let Some(mut m) = st.messages.get(&id).map(|c| c.msg.clone()) else {
            gone.push(id);
            continue;
        };
        if let Some(g) = d.s("guild_id") {
            m["guild_id"] = g.into()
        }
        if !s.log_deletes || !logged(&m, s, st) {
            gone.push(id);
            continue;
        }
        if let std::collections::hash_map::Entry::Vacant(e) = st.deleted.entry(id.clone()) {
            e.insert(now_secs());
            st.deleted_by_channel.entry(m.s("channel_id").unwrap_or("").into()).or_default().push(id);
        }
        keep.push(m);
    }
    (keep, gone)
}

/// The message that one answers or, as the start of a thread, belongs to. Forwarding isn't that.
fn quotes(m: &Value) -> Option<&str> {
    m["message_reference"].s("message_id").filter(|_| m["message_reference"]["type"].as_u64().unwrap_or(0) == 0)
}
/// Discord takes a message that's gone out of the replies to it. In Vencord they go on saying what it said, so these are
/// the replies to show again after that, with it in them (not decorated yet).
pub fn quoting(ids: &[String], st: &mut State) -> Vec<Value> {
    let mut l: Vec<(u64, String, Value)> = st
        .messages
        .iter()
        .filter_map(|(i, c)| {
            let to = quotes(&c.msg).filter(|t| ids.iter().any(|x| x == t))?;
            let q = st.messages.get(to).map(|q| &q.msg).or(Some(&c.msg["referenced_message"]).filter(|q| q.is_object()))?;
            Some((i.parse().unwrap_or(0), i.clone(), q.clone()))
        })
        .collect();
    l.sort_unstable_by_key(|x| std::cmp::Reverse(x.0));
    l.truncate(50);
    l.into_iter()
        .filter_map(|(_, i, q)| {
            let m = &mut st.messages.get_mut(&i)?.msg;
            m["referenced_message"] = q;
            Some(m.clone())
        })
        .collect()
}

/// The user deleted a message that only the logger still shows.
pub fn dismiss(id: &str, st: &mut State) -> bool {
    if st.deleted.remove(id).is_none() {
        return false;
    }
    st.edits.remove(id);
    st.lost.remove(id);
    st.plain.remove(id);
    st.translations.remove(id);
    st.translation_dirty = true;
    if let Some(m) = st.messages.remove(id) {
        st.cleared.insert(id.into());
        if let Some(l) = m.msg.s("channel_id").and_then(|c| st.deleted_by_channel.get_mut(c)) {
            l.retain(|x| x != id)
        }
    }
    true
}

/// `GET /channels/{id}/messages`: puts logged messages back where they were.
pub fn history(list: &mut Value, channel: &str, query: &str, st: &State) {
    let Some(a) = list.as_array_mut() else { return };
    let id = |m: &Value| m.s("id").and_then(|i| i.parse::<u64>().ok()).unwrap_or(0);
    let has = |k: &str| query.split('&').any(|p| p.starts_with(k));
    let limit = query.split('&').find_map(|p| p.strip_prefix("limit=")?.parse().ok()).unwrap_or(50);
    // The page covers everything up to its newest message, and everything at all where it hits an end.
    let lo = if a.len() < limit && !has("after=") { 0 } else { a.iter().map(id).min().unwrap_or(0) };
    let hi = if !has("before=") && !has("around=") && !has("after=") { u64::MAX } else { a.iter().map(id).max().unwrap_or(0) };
    for d in st.deleted_by_channel.get(channel).into_iter().flatten() {
        let n = d.parse().unwrap_or(0);
        if n < lo || n > hi || a.iter().any(|m| id(m) == n) {
            continue;
        }
        if let Some(c) = st.messages.get(d) {
            a.push(c.msg.clone())
        }
    }
    a.sort_by_key(|m| std::cmp::Reverse(id(m)));
}

/// "Message could not be loaded": a reply Discord sent without the message it answers. Channel and id of that one.
pub fn unloaded(m: &Value, st: &State) -> Option<(String, String)> {
    if m["type"] != 19 || m.get("referenced_message").is_some() {
        return None;
    }
    let r = &m["message_reference"];
    let (ch, id) = (r.s("channel_id").or(m.s("channel_id"))?, r.s("message_id")?);
    (!st.messages.contains_key(id) && !st.gone.contains(id)).then(|| (ch.into(), id.into()))
}

/// Who a mention is about, if the message doesn't describe them and the client may not know them: the `k`th of the `n` shown in it.
pub fn unknown_mention(m: &Value, (k, n): (usize, usize), st: &State) -> Option<String> {
    let c = m.s("content").unwrap_or("");
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    // Those of roles look the same.
    let all: Vec<&str> = c.split("<@").skip(1).filter_map(|p| Some(p.split_once('>')?.0)).filter(|t| digits(t.trim_start_matches(['!', '&']))).collect();
    let unknown = |t: &&str| {
        let id = t.trim_start_matches('!');
        ((17..=20).contains(&id.len())
            && digits(id)
            && !m.list("mentions").iter().any(|u| u.s("id") == Some(id))
            && !st.users.contains_key(id)
            && !st.unknown_users.contains(id))
        .then(|| id.to_string())
    };
    if all.len() == n {
        return all.get(k).and_then(unknown);
    }
    // Some aren't shown as mentions, like those in code. Only without a doubt who it is.
    let mut l: Vec<String> = all.iter().filter_map(unknown).collect();
    l.dedup();
    if l.len() == 1 {
        l.pop()
    } else {
        None
    }
}

pub fn add_mentions(m: &mut Value, users: &[Value]) {
    let c = m.s("content").unwrap_or("").to_string();
    if !m["mentions"].is_array() {
        m["mentions"] = json!([])
    }
    let have: Vec<String> = m.list("mentions").iter().filter_map(|u| u.s("id").map(Into::into)).collect();
    for u in users {
        let Some(id) = u.s("id") else { continue };
        if (c.contains(&format!("<@{id}>")) || c.contains(&format!("<@!{id}>"))) && !have.iter().any(|h| h == id) {
            m["mentions"].as_array_mut().unwrap().push(u.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shown;
    #[test]
    fn pictures_load_as_they_are_unless_huge() {
        let a = |w: u64, t: &str| json!({ "filename": "a", "content_type": t, "url": "https://cdn.discordapp.com/attachments/1/2/a?ex=1", "proxy_url": "https://media.discordapp.net/attachments/1/2/a?ex=1", "width": w, "height": 1000 });
        let fixed = |mut v: Value, all: bool| {
            let was = v["proxy_url"].clone();
            picture(&mut v, &Settings { original_images_in_chat: all, ..Settings::busy() });
            v["proxy_url"] != was
        };
        assert!(fixed(a(1000, "image/png"), false) && fixed(a(4000, "image/png"), true));
        assert!(!fixed(a(4000, "image/png"), false) && !fixed(a(10, "image/gif"), true) && !fixed(a(10, "video/mp4"), true));
        // Like Vencord's, and only once.
        sized::ON.store(true, Ordering::Relaxed);
        let to = |w: u64| {
            let mut v = a(w, "image/png");
            v["proxy_url"] = "https://media.discordapp.net/attachments/1/2/a?ex=1&".into();
            for _ in 0..2 {
                picture(&mut v, &Settings::busy())
            }
            v["proxy_url"].as_str().unwrap().to_string()
        };
        let got = (to(1000), to(4000), fixed(a(10, "image/gif"), false));
        sized::ON.store(false, Ordering::Relaxed);
        assert_eq!(
            got,
            (
                "https://media.discordapp.net/attachments/1/2/a?ex=1&animated=true".into(),
                "https://media.discordapp.net/attachments/1/2/a?ex=1&animated=true&width=3098&height=775".into(),
                false
            )
        );
    }
    fn msg(id: u64, content: &str, edited: bool) -> Value {
        json!({ "id": id.to_string(), "channel_id": "9", "content": content, "author": { "id": "2", "username": "bob" }, "edited_timestamp": if edited { json!("x") } else { Value::Null }, "attachments": [], "mentions": [] })
    }
    #[test]
    fn embeds_in_forwards_and_channels() {
        let mut st = State { me: "5".into(), ..Default::default() };
        let change = |st: &State| embed_change(st, "9", "1");
        let mut m = json!({ "id": "1", "channel_id": "9", "author": { "id": "5" }, "embeds": [] });
        st.dms.insert("9".into());
        st.cache_message(&m);
        assert_eq!(change(&st), None);
        m["message_snapshots"] = json!([{ "message": {} }, { "message": { "embeds": [{}] } }]);
        st.cache_message(&m);
        assert_eq!(change(&st), Some((true, 4)));
        assert_eq!(embed_change(&st, "8", "1"), None);
        st.dms.clear();
        assert_eq!(may_embed(&st, "9"), None);
        st.note_guild(&json!({ "id": "3", "channels": [{ "id": "9", "permission_overwrites": [] }], "roles": [{ "id": "3", "permissions": "1024" }] }));
        assert_eq!(may_embed(&st, "9"), None);
        assert_eq!(change(&st), None);
        st.guilds.get_mut("3").unwrap().knows_me = true;
        assert_eq!(may_embed(&st, "9"), Some(false));
        assert_eq!(change(&st), None);
        st.guilds.get_mut("3").unwrap().my_roles.push("8".into());
        assert_eq!(may_embed(&st, "9"), None);
        st.guilds.get_mut("3").unwrap().roles.insert("8".into(), json!({ "permissions": "16384" }));
        assert_eq!(change(&st), Some((true, 4)));
        st.guilds.get_mut("3").unwrap().my_roles.clear();
        m["author"]["id"] = "6".into();
        st.cache_message(&m);
        assert_eq!(change(&st), Some((true, 4)));
        st.hidden.insert("9".into());
        assert_eq!(change(&st), None);
        st.hidden.clear();
        st.note_thread(&json!({ "id": "9", "parent_id": "8" }), "3");
        st.hidden.insert("8".into());
        assert_eq!(change(&st), None);
        st.hidden.clear();
        st.deleted.insert("1".into(), 1);
        assert_eq!(change(&st), None);
    }

    #[test]
    fn deleted_and_edited_messages_stay_and_come_back_in_history() {
        let (s, mut st) = (Settings::busy(), State { me: "1".into(), ..Default::default() });
        for i in [100, 200, 300] {
            incoming(&mut msg(i, &format!("m{i}"), false), &s, &mut st)
        }
        let mut e = msg(200, "new", true);
        incoming(&mut e, &s, &mut st);
        assert_eq!(e["content"], "-# m200 (edited)\nnew");
        // Seeing the same edit again (history, reactions) doesn't add it twice.
        let mut again = msg(200, "new", true);
        incoming(&mut again, &s, &mut st);
        assert_eq!(again["content"], e["content"]);
        let (keep, gone) = deleted(&json!({ "id": "200", "channel_id": "9", "guild_id": "4" }), &s, &mut st);
        let mut keep = keep;
        crate::plugins::rewrite(&mut keep[0], &s, &mut st, None);
        assert!(gone.is_empty() && keep[0]["content"].as_str().unwrap().starts_with("-# m200 (edited)\nnew\n-# deleted <t:") && keep[0]["guild_id"] == "4");
        let mut page = json!([msg(300, "m300", false), msg(100, "m100", false)]);
        history(&mut page, "9", "limit=50", &st);
        assert_eq!(page.as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect::<Vec<_>>(), ["300", "200", "100"]);
        let mut old = json!([msg(100, "m100", false)]);
        history(&mut old, "9", "before=150&limit=1", &st);
        assert_eq!(old.as_array().unwrap().len(), 1);
        assert!(dismiss("200", &mut st) && !dismiss("200", &mut st));
        assert_eq!(deleted(&json!({ "ids": ["777"] }), &s, &mut st), (vec![], vec!["777".to_string()]));
    }
    #[test]
    fn files_an_edit_took_away_stay() {
        let (mut s, mut st) = (Settings::busy(), State { me: "1".into(), ..Default::default() });
        let with = |files: &[&str]| {
            let mut m = msg(100, "hi", true);
            m["attachments"] = files.iter().map(|f| json!({ "id": f, "filename": format!("{f}_.png") })).collect();
            m
        };
        let shown = |m: Value, s: &Settings, st: &mut State| {
            let mut m = m;
            incoming(&mut m, s, st);
            (m["content"].as_str().unwrap().to_string(), m.list("attachments").iter().map(|a| a["id"].as_str().unwrap().to_string()).collect::<Vec<_>>())
        };
        assert_eq!(shown(with(&["a", "b"]), &s, &mut st), ("hi".into(), vec!["a".into(), "b".into()]));
        for _ in 0..2 {
            assert_eq!(shown(with(&["b"]), &s, &mut st), ("-# a .png (deleted)\nhi".into(), vec!["b".into(), "a".into()]))
        }
        assert!(st.has_history("100") && st.log_of("9") == ["100"] && st.log_of("8").is_empty());
        // What's remembered is what Discord has.
        assert_eq!(st.messages["100"].msg.list("attachments").len(), 1);
        // A picture that's grey needs no words, unlike other files.
        st.greyed = true;
        assert!(shown(with(&["b"]), &s, &mut st).0.contains("(deleted)"));
        st.lost.get_mut("100").unwrap()[0]["content_type"] = "image/png".into();
        assert_eq!(shown(with(&["b"]), &s, &mut st), ("hi".into(), vec!["b".into(), "a".into()]));
        s.delete_style = "cutecord".into();
        assert!(shown(with(&["b"]), &s, &mut st).0.contains("(deleted)"));
        (s.delete_style, s.log_attachments) = ("text".into(), false);
        assert_eq!(shown(with(&["b"]), &s, &mut st), ("hi".into(), vec!["b".into()]));
        // Deleting it afterwards and clearing that leaves nothing behind.
        deleted(&json!({ "id": "100", "channel_id": "9" }), &s, &mut st);
        assert!(dismiss("100", &mut st) && !st.has_history("100"));
        // The account's own.
        let mut st = State { me: "2".into(), ..Default::default() };
        s.log_attachments = true;
        shown(with(&["a"]), &s, &mut st);
        assert_eq!(shown(with(&[]), &s, &mut st), ("hi".into(), vec![]));
    }
    #[test]
    fn nothing_takes_another_messages_place() {
        let (s, mut st) = (Settings::busy(), State { me: "1".into(), ..Default::default() });
        incoming(&mut msg(100, "a", false), &s, &mut st);
        let after = |n: &str, by: &str| {
            let mut m = msg(200, "", false);
            m["nonce"] = n.into();
            m["author"]["id"] = by.into();
            nonce(&mut m, &st);
            m.get("nonce").is_some()
        };
        assert!(!after("100", "2") && after("100", "1") && after("55", "2") && after("200", "2"));
    }
    #[test]
    fn edited_here_but_not_in_the_log() {
        let (mut s, mut st) = (Settings::busy(), State::default());
        let shown = |m: Value, s: &Settings, st: &mut State| {
            let mut m = m;
            incoming(&mut m, s, st);
            m["content"].as_str().unwrap().to_string()
        };
        shown(msg(100, "real", false), &s, &mut st);
        st.faked.insert("100".into(), "made up".into());
        assert_eq!(shown(msg(100, "real", false), &s, &mut st), "made up");
        // The author's own edits stay hidden behind it, and nothing made up is remembered as theirs.
        assert_eq!(shown(msg(100, "newer", true), &s, &mut st), "made up");
        assert_eq!((st.messages["100"].msg.s("content"), &st.edits["100"][0].text[..], st.edits["100"].len()), (Some("newer"), "real", 1));
        // A picture without a text said nothing, which counts too.
        shown(msg(101, "", false), &s, &mut st);
        assert_eq!(shown(msg(101, "text", true), &s, &mut st), "-# (edited)\ntext");
        s.plugins.edit_messages = false;
        assert_eq!(shown(msg(100, "newer", true), &s, &mut st), "-# real (edited)\nnewer");
    }
    #[test]
    fn options_say_what_is_logged() {
        let mut st = State { me: "1".into(), ..Default::default() };
        st.channel_guild.insert("9".into(), "4".into());
        st.guilds.entry("4".into()).or_default().channels.insert("9".into(), json!({ "id": "9", "parent_id": "8" }));
        let is = |m: &Value, s: Settings| logged(m, &s, &st);
        let m = msg(1, "a", false);
        let mut bot = m.clone();
        bot["author"]["bot"] = true.into();
        let mut private = m.clone();
        private["flags"] = 64.into();
        assert!(
            is(&m, Settings::busy())
                && !is(&bot, Settings::busy())
                && is(&bot, Settings { logger_ignore_bots: false, ..Settings::busy() })
                && !is(&private, Settings::busy())
        );
        for c in ["9", "8"] {
            assert!(!is(&m, Settings { logger_ignore_channels: vec![c.into()], ..Settings::busy() }))
        }
        assert!(
            !is(&m, Settings { logger_ignore_servers: vec!["4".into()], ..Settings::busy() })
                && !is(&m, Settings { logger_ignore_users: vec!["2".into()], ..Settings::busy() })
        );
        // A thread's channel, and Vencord's bot in the channels for help.
        st.channel_guild.insert("7".into(), "4".into());
        st.threads.insert("7".into(), json!({ "id": "7", "parent_id": "9" }));
        st.channel_guild.insert("6".into(), "4".into());
        st.guilds.get_mut("4").unwrap().channels.insert("6".into(), json!({ "id": "6", "parent_id": "1108135649699180705" }));
        let is = |ch: &str, who: &str, s: Settings| {
            let mut m = m.clone();
            (m["channel_id"], m["author"]["id"]) = (ch.into(), who.into());
            logged(&m, &s, &st)
        };
        assert!(is("7", "2", Settings::busy()) && !is("7", "2", Settings { logger_ignore_channels: vec!["9".into()], ..Settings::busy() }));
        assert!(is("6", "2", Settings::busy()) && !is("6", "1017176847865352332", Settings::busy()) && is("9", "1017176847865352332", Settings::busy()));
        st.edits.insert("1".into(), ["one\ntwo", "three"].map(|t| Old { text: t.into(), ..Default::default() }).into());
        let mut shown = |inline_edits| {
            let mut m = m.clone();
            decorate(&mut m, &Settings { inline_edits, ..Settings::busy() }, &mut st);
            m["content"].clone()
        };
        assert_eq!((shown(true), shown(false)), (json!("-# one\n-# two (edited)\n-# three (edited)\na"), json!("a")));
    }
    #[test]
    fn replies_to_deleted_messages_are_filled_in() {
        let (s, mut st) = (Settings::busy(), State::default());
        incoming(&mut msg(100, "original", false), &s, &mut st);
        deleted(&json!({ "id": "100" }), &s, &mut st);
        let mut r = msg(101, "reply", false);
        r["message_reference"] = json!({ "message_id": "100" });
        r["referenced_message"] = Value::Null;
        crate::plugins::rewrite(&mut r, &s, &mut st, None);
        let c = r["referenced_message"]["content"].as_str().unwrap();
        assert!(c.starts_with("original\n-# ") && c.matches("deleted").count() == 1);
        // In red, there's no note, as long as Discord really has the code for it.
        let red = Settings::busy();
        let shown = |s: &Settings, st: &mut State| {
            let mut m = msg(100, "original", false);
            decorate(&mut m, s, st);
            m["content"].as_str().unwrap().contains("deleted")
        };
        assert!(shown(&red, &mut st));
        st.red = true;
        assert!(!shown(&red, &mut st) && shown(&Settings { delete_style: "cutecord".into(), ..Settings::busy() }, &mut st));
        // Discord only draws a message again if it's different, also when its highlight goes.
        let text = |st: &mut State| {
            let mut m = msg(100, "original", false);
            decorate(&mut m, &red, st);
            m["content"].as_str().unwrap().to_string()
        };
        assert_eq!(text(&mut st), "original ");
        st.plain.insert("100".into());
        assert_eq!(text(&mut st), "original");
        assert!(dismiss("100", &mut st) && st.plain.is_empty());
    }
    #[test]
    fn replies_go_on_saying_what_a_deleted_message_said() {
        let (mut s, mut st) = (Settings::busy(), State::default());
        s.plugins.valid_reply = false;
        let reply = |id: u64, kind: u64, how: u64| {
            let mut m = msg(id, "x", false);
            m["type"] = kind.into();
            m["message_reference"] = json!({ "type": how, "message_id": "100", "channel_id": "9" });
            if how == 0 {
                m["referenced_message"] = msg(100, "said", false)
            }
            m
        };
        for mut m in [msg(100, "said", false), reply(101, 19, 0), reply(102, 21, 0), reply(103, 0, 1), msg(104, "y", false)] {
            crate::plugins::rewrite(&mut m, &s, &mut st, None)
        }
        let ids = |l: Vec<Value>| l.iter().map(|m| (m["id"].as_str().unwrap().to_string(), m["referenced_message"]["content"] == "said")).collect::<Vec<_>>();
        assert_eq!(ids(quoting(&["100".into()], &mut st)), [("102".into(), true), ("101".into(), true)]);
        assert!(quoting(&["104".into()], &mut st).is_empty());
        // Also when Discord sends the reply again, and the message itself was forgotten.
        st.messages.remove("100");
        let again = |s: &Settings, st: &mut State| {
            let mut m = reply(101, 19, 0);
            m["referenced_message"] = Value::Null;
            incoming(&mut m, s, st);
            m["referenced_message"]["content"] == "said"
        };
        assert!(again(&s, &mut st) && again(&s, &mut st));
        assert_eq!(quoting(&["100".into()], &mut st).len(), 2);
        s.plugins.message_logger = false;
        assert!(!again(&s, &mut st));
    }
    #[test]
    fn replies_that_were_not_loaded_are_filled_in() {
        let (s, mut st) = (Settings::busy(), State::default());
        let reply = |to: &str| {
            let mut m = msg(5, "x", false);
            m["type"] = 19.into();
            m["message_reference"] = json!({ "message_id": to, "channel_id": "9" });
            m
        };
        incoming(&mut msg(3, "here", false), &s, &mut st);
        let mut gone = reply("4");
        gone["referenced_message"] = Value::Null;
        let mut page = json!([reply("1"), reply("1"), reply("2"), reply("3"), gone, msg(6, "y", false)]);
        let missing = |st: &State| page.as_array().unwrap().iter().filter_map(|m| unloaded(m, st)).collect::<Vec<_>>();
        assert_eq!(missing(&st), ["1", "1", "2"].map(|i| ("9".to_string(), i.to_string())));
        st.cache_message(&msg(1, "found", false));
        st.gone.insert("2".into());
        assert!(missing(&st).is_empty());
        crate::plugins::rewrite(&mut page, &s, &mut st, None);
        let shown: Vec<_> = page.as_array().unwrap().iter().map(|m| m["referenced_message"].s("content").unwrap_or("-")).collect();
        assert_eq!(shown, ["found", "found", "-", "here", "-", "-"]);
        assert!(page[2]["referenced_message"].is_null() && page[5].get("referenced_message").is_none());
    }
    #[test]
    fn old_versions_look_like_vencords() {
        let (mut s, mut st) = (Settings::busy(), State { dimmed: true, ..Default::default() });
        for (i, t) in ["one\n\n# two", "```rs\nlet a;\n\nb\n```", "x ```a``` y\nz", "``` open\nb", "now"].iter().enumerate() {
            incoming(&mut msg(1, t, i > 0), &s, &mut st);
        }
        let text = |s: &Settings, st: &mut State| {
            let mut m = msg(1, "now", true);
            decorate(&mut m, s, st);
            m["content"].as_str().unwrap().replace(MARK, "~").replace(EDITED, "(E)")
        };
        assert_eq!(text(&s, &mut st), "-# one~\n# two\n-# (E)~\n```rs\nlet a;\n\nb\n```\n-# (E)~\nx ```a``` y\n-# z (E)~\n-# ``` open~\n-# b (E)~\nnow");
        for (old, new) in [
            ("", "-# (E)~\n"),
            ("a __b", "-# a __b (edited)~\n"),
            ("a __b__ ~~c~~", "-# a __b__ ~~c~~ (E)~\n"),
            ("a\nx ```b``` c", "-# a~\nx ```b``` c (edited)\n"),
            ("- a\n* b", "-# \u{2022} a~\n-# \u{2022} b (E)~\n"),
            ("## h\n#no\n#### no\n-# small", "## h\n-# #no~\n-# #### no~\n-# small (edited)\n"),
            (
                "see https://a.b/c \n\u{2764}\u{fe0f}\n[a](https://a.b)\n<https://a.b>\nd",
                "-# see https://a.b/c \u{2800}~\n-# \u{2764}\u{fe0f} \u{2800}~\n-# [a](https://a.b)~\n-# <https://a.b>~\n-# d (E)~\n",
            ),
        ] {
            assert_eq!(dimmed(old, EDITED).replace(MARK, "~").replace(EDITED, "(E)"), new)
        }
        // Each says when it was replaced: by the next one, the last by what's there now.
        st.edits.insert(
            "1".into(),
            vec![Old { text: "a".into(), at: "2026-01-02T03:04:05+00:00".into() }, Old { text: "b".into(), at: "2026-01-05T12:00:00+00:00".into() }],
        );
        st.channel_guild.insert("9".into(), "4".into());
        let mut m = msg(1, "now", true);
        m["edited_timestamp"] = "2026-02-07T12:00:00+00:00".into();
        decorate(&mut m, &s, &mut st);
        let date = |t: &str| crate::server::full_date(secs_from_iso(t).unwrap()).replace('\'', "\u{2019}");
        let line = |t: &str, at: &str| format!("-# {t} [__~~(edited)~~__](<https://discord.com/channels/4/9/1> \"{}\"){MARK}\n", date(at));
        assert_eq!(m["content"], line("a", "2026-01-05T12:00:00+00:00") + &line("b", "2026-02-07T12:00:00+00:00") + "now");
        s.delete_style = "cutecord".into();
        assert!(!text(&s, &mut st).contains('~'));
        (s.delete_style, st.dimmed) = ("text".into(), false);
        assert!(!text(&s, &mut st).contains('~'));
    }
    #[test]
    fn own_edits_are_logged_and_only_the_look_changes() {
        let (mut s, mut st) = (Settings::busy(), State { me: "2".into(), dimmed: true, red: true, texts: shown::tests::here(), ..Default::default() });
        let see = |m: Value, s: &Settings, st: &mut State| {
            let mut m = m;
            incoming(&mut m, s, st);
            (
                m["content"].as_str().unwrap().to_string(),
                m.list("mention_roles").last().map_or(String::new(), |r| r.as_str().unwrap().into()),
                shown::tests::drawn(&st.texts, m["id"].as_str().unwrap().parse().unwrap()).unwrap_or_default().replace(MARK, "~").replace(EDITED, "(edited)"),
            )
        };
        let is = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        assert_eq!(see(msg(1, "a", false), &s, &mut st), is("a", "", ""));
        // Discord keeps the real text, also in the edit box, and draws the other.
        for _ in 0..2 {
            assert_eq!(see(msg(1, "b", true), &s, &mut st), is("b", "1", "-# a (edited)~\nb"))
        }
        // Deleting it, taking the highlight off, and forgetting all that make it look different each time.
        deleted(&json!({ "id": "1", "channel_id": "9" }), &s, &mut st);
        assert_eq!(see(msg(1, "b", true), &s, &mut st), is("b", "2", "-# a (edited)~\nb "));
        st.plain.insert("1".into());
        assert_eq!(see(msg(1, "b", true), &s, &mut st), is("b", "3", "-# a (edited)~\nb"));
        dismiss("1", &mut st);
        assert_eq!(see(msg(1, "b", true), &s, &mut st), is("b", "4", ""));
        // Files an edit took away are only here.
        let with = |files: &[&str]| {
            let mut m = msg(5, "x", true);
            m["attachments"] = files.iter().map(|f| json!({ "id": f, "filename": f })).collect();
            m
        };
        see(with(&["p", "q"]), &s, &mut st);
        assert_eq!(see(with(&["q"]), &s, &mut st), is("x", "1", "-# p (deleted)\nx"));
        let mut b = json!({ "content": "y", "attachments": [{ "id": "q" }, { "id": "p" }] });
        without_lost(&mut b, "5", &st);
        assert_eq!(b["attachments"], json!([{ "id": "q" }]));
        // A grey picture says it's different without words.
        st.greyed = true;
        let pic = |files: &[&str]| {
            let mut m = msg(6, "x", true);
            m["attachments"] = files.iter().map(|f| json!({ "id": f, "filename": f, "content_type": "image/png" })).collect();
            m
        };
        see(pic(&["p"]), &s, &mut st);
        for _ in 0..2 {
            assert_eq!(see(pic(&[]), &s, &mut st), is("x", "1", ""))
        }
        s.logger_ignore_self = true;
        see(msg(3, "a", false), &s, &mut st);
        assert_eq!(see(msg(3, "b", true), &s, &mut st), is("b", "", ""));
    }
    #[test]
    fn own_edits_are_left_alone_without_the_code_for_it() {
        let (s, mut st) = (Settings::busy(), State { me: "2".into(), ..Default::default() });
        incoming(&mut msg(1, "a", false), &s, &mut st);
        let mut e = msg(1, "b", true);
        incoming(&mut e, &s, &mut st);
        assert_eq!(e["content"], "b");
    }
    #[test]
    fn mentions() {
        let mut st = State::default();
        let mut m = msg(1, "<@123456789012345678> <@!223456789012345678> <@123456789012345678> <@12> <@&323456789012345678>", false);
        let who = |m: &Value, k, n, st: &State| unknown_mention(m, (k, n), st).unwrap_or_default();
        assert_eq!([0, 1, 2, 3, 4, 5].map(|k| who(&m, k, 5, &st)), ["123456789012345678", "223456789012345678", "123456789012345678", "", "", ""]);
        // It's not clear which of them is shown.
        assert_eq!(who(&m, 0, 1, &st), "");
        st.unknown_users.insert("223456789012345678".into());
        assert_eq!((who(&m, 1, 5, &st), who(&m, 0, 1, &st)), (String::new(), "123456789012345678".into()));
        add_mentions(&mut m, &[json!({ "id": "123456789012345678" }), json!({ "id": "999" })]);
        assert_eq!(m["mentions"].as_array().unwrap().len(), 1);
    }
}
