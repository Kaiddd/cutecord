//! Small changes to what's sent and shown: ClearURLs, Unindent, AnonymiseFileNames, iLoveSpam and NoProfileThemes.
use crate::{settings::Settings, state::Json};
use rand::Rng;
use regex::{Regex, RegexBuilder};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

// ---- ClearURLs ----

/// The same list Vencord uses, by the ClearURLs project (LGPL-3.0).
pub const RULES: &str = "https://raw.githubusercontent.com/ClearURLs/Rules/master/data.min.json";
/// For when that can't be loaded.
const BUILT_IN: &str = include_str!("../../assets/clearurls.json");

#[derive(serde::Deserialize)]
struct List {
    providers: BTreeMap<String, Site>,
}
#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Site {
    url_pattern: String,
    rules: Vec<String>,
    raw_rules: Vec<String>,
    exceptions: Vec<String>,
}
pub struct Rules {
    site: Regex,
    rules: Vec<Regex>,
    raw: Vec<Regex>,
    except: Vec<Regex>,
}

/// `None` if that isn't such a list. A rule that can't be read is only missing.
pub fn rules(text: &str) -> Option<Vec<Rules>> {
    let re = |t: &String| RegexBuilder::new(t).case_insensitive(true).build().ok();
    let all = |l: &[String]| l.iter().filter_map(re).collect();
    let l: List = serde_json::from_str(text).ok()?;
    let l: Vec<_> = l
        .providers
        .values()
        .filter_map(|p| Some(Rules { site: re(&p.url_pattern)?, rules: all(&p.rules), raw: all(&p.raw_rules), except: all(&p.exceptions) }))
        .collect();
    (!l.is_empty()).then_some(l)
}
static NOW: RwLock<Option<Arc<Vec<Rules>>>> = RwLock::new(None);
/// Rules that were just loaded.
pub fn use_rules(l: Vec<Rules>) {
    *NOW.write().unwrap() = Some(Arc::new(l))
}
fn current() -> Arc<Vec<Rules>> {
    if let Some(l) = &*NOW.read().unwrap() {
        return Arc::clone(l);
    }
    static OURS: OnceLock<Arc<Vec<Rules>>> = OnceLock::new();
    Arc::clone(OURS.get_or_init(|| Arc::new(rules(BUILT_IN).unwrap_or_default())))
}

fn clear(link: &str, rules: &[Rules]) -> String {
    let Ok(mut u) = reqwest::Url::parse(link) else { return link.into() };
    if u.query().is_none_or(str::is_empty) {
        return link.into();
    }
    let before = u.clone();
    for r in rules {
        if !r.site.is_match(u.as_str()) || r.except.iter().any(|e| e.is_match(u.as_str())) {
            continue;
        }
        let (all, keep): (usize, Vec<(String, String)>) = (
            u.query_pairs().count(),
            u.query_pairs().filter(|(k, _)| !r.rules.iter().any(|x| x.is_match(k))).map(|(k, v)| (k.into_owned(), v.into_owned())).collect(),
        );
        if keep.is_empty() {
            u.set_query(None)
        } else if keep.len() < all {
            u.query_pairs_mut().clear().extend_pairs(keep);
        }
        let t = r.raw.iter().fold(u.to_string(), |t, x| x.replace(&t, "").into_owned());
        if let Ok(n) = reqwest::Url::parse(&t) {
            u = n
        }
    }
    // Nothing to remove: it stays as it was typed.
    if u == before {
        link.into()
    } else {
        u.into()
    }
}
pub fn clear_links(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    if !text.contains("http") {
        return text.into();
    }
    let l = current();
    RE.get_or_init(|| Regex::new(r#"https?://[^\s<]+[^<.,:;"'>)|\]\s]"#).unwrap()).replace_all(text, |m: &regex::Captures| clear(&m[0], &l)).into_owned()
}

// ---- Unindent ----

fn unindent(t: &str) -> String {
    let t = t.replace('\t', "    ");
    let least = t.split('\n').filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start_matches(' ').len()).min().unwrap_or(0);
    if least == 0 {
        return t;
    }
    let by = " ".repeat(least);
    t.split('\n').map(|l| l.strip_prefix(&*by).unwrap_or(l)).collect::<Vec<_>>().join("\n")
}
/// Every code block with more than one line.
pub fn unindent_blocks(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    if !text.contains("```") {
        return text.into();
    }
    RE.get_or_init(|| Regex::new(r"(?s)```(.*?)```").unwrap())
        .replace_all(text, |m: &regex::Captures| match m[1].split_once('\n') {
            // The first line has the language.
            Some((first, rest)) => format!("```{first}\n{}```", unindent(rest)),
            None => m[0].to_string(),
        })
        .into_owned()
}

// ---- AnonymiseFileNames ----

/// Discord knows voice messages by it.
const VOICE: &str = "voice-message.ogg";
const SPOILER: &str = "SPOILER_";
fn anonymous(name: &str, s: &Settings) -> String {
    let (spoiler, name) = name.strip_prefix(SPOILER).map_or(("", name), |n| (SPOILER, n));
    static TAR: OnceLock<Regex> = OnceLock::new();
    let at = TAR.get_or_init(|| Regex::new(r"\.tar\.\w+$").unwrap()).find(name).map(|m| m.start()).or(name.rfind('.'));
    let new = match s.anonymise_method.as_str() {
        "consistent" => s.anonymise_name.clone(),
        "timestamp" => SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis()).to_string(),
        _ => {
            let c = b"0123456789bdfhjkmnpqrstvwxz";
            let mut r = rand::rng();
            (0..s.anonymise_length.clamp(1, 200)).map(|_| c[r.random_range(0..c.len())] as char).collect()
        }
    };
    format!("{spoiler}{new}{}", at.map_or("", |i| &name[i..]))
}
/// `POST /channels/{id}/attachments`: what the files are called where they're put.
pub fn rename_files(b: &mut Value, s: &Settings) {
    let Some(l) = b.get_mut("files").and_then(Value::as_array_mut) else { return };
    for f in l {
        if let Some(n) = f.s("filename").filter(|n| *n != VOICE).map(|n| anonymous(n, s)) {
            f["filename"] = n.into()
        }
    }
}
/// The message then calls them the same. Only files that are new have the second name.
fn rename_attachments(b: &mut Value) {
    let Some(l) = b.get_mut("attachments").and_then(Value::as_array_mut) else { return };
    for f in l {
        let (Some(n), Some(at)) =
            (f.s("filename").filter(|n| *n != VOICE), f.s("uploaded_filename").and_then(|u| u.rsplit('/').next()).filter(|u| !u.is_empty()))
        else {
            continue;
        };
        // Whether it's a spoiler can change after it was uploaded.
        let at = at.strip_prefix(SPOILER).unwrap_or(at);
        let new = if n.starts_with(SPOILER) { format!("{SPOILER}{at}") } else { at.into() };
        f["filename"] = new.into();
    }
}

/// A message that's sent or edited, as the user wrote it.
pub fn sending(b: &mut Value, s: &Settings) {
    if let Some(c) = b.s("content").filter(|c| !c.is_empty()) {
        let mut n = c.to_string();
        if s.plugins.clear_urls {
            n = clear_links(&n)
        }
        if s.plugins.unindent {
            n = unindent_blocks(&n)
        }
        if n != c {
            b["content"] = n.into()
        }
    }
    if s.plugins.anonymise_file_names {
        rename_attachments(b)
    }
}

// ---- what's shown ----

/// iLoveSpam: nobody is a likely spammer.
pub fn no_spammer(u: &mut Value) {
    for k in ["flags", "public_flags"] {
        if let Some(f) = u[k].as_u64().filter(|f| f & 1 << 20 != 0) {
            u[k] = (f & !(1 << 20)).into()
        }
    }
}
/// NoProfileThemes: somebody else's profile without its colours.
pub fn plain_profile(v: &mut Value) {
    for k in ["user_profile", "guild_member_profile"] {
        if v[k].get("theme_colors").is_some_and(|c| !c.is_null()) {
            v[k]["theme_colors"] = Value::Null
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn links_lose_their_trackers() {
        let l = rules(BUILT_IN).unwrap();
        let all: usize = l.iter().map(|r| 1 + r.rules.len() + r.raw.len() + r.except.len()).sum();
        let of: List = serde_json::from_str(BUILT_IN).unwrap();
        // Every rule of theirs can be read.
        assert_eq!(all, of.providers.values().map(|p| 1 + p.rules.len() + p.raw_rules.len() + p.exceptions.len()).sum::<usize>());
        assert!(rules("404: Not Found").is_none() && rules("{\"providers\":{}}").is_none());
        for (a, b) in [
            ("see https://example.com/a?utm_source=x&id=5.", "see https://example.com/a?id=5."),
            ("https://example.com/a?fbclid=x", "https://example.com/a"),
            ("(https://example.com/a?q=a+b&x)", "(https://example.com/a?q=a+b&x)"),
            ("https://example.com", "https://example.com"),
            ("<https://www.youtube.com/watch?v=abc&si=def&t=4>", "<https://www.youtube.com/watch?v=abc&t=4>"),
            ("no link utm_source=x", "no link utm_source=x"),
        ] {
            assert_eq!(clear_links(a), b)
        }
    }
    #[test]
    fn code_moves_to_the_left() {
        for (a, b) in [
            ("a\n```rs\n    if x {\n\ty\n    }\n```", "a\n```rs\nif x {\ny\n}\n```"),
            ("```\n    a\n\n      b```", "```\na\n\n  b```"),
            ("```  one line```", "```  one line```"),
            ("```\na\n  b\n```", "```\na\n  b\n```"),
            ("    no code", "    no code"),
        ] {
            assert_eq!(unindent_blocks(a), b);
            assert_eq!(unindent_blocks(b), b)
        }
    }
    #[test]
    fn files_get_other_names() {
        let mut s = Settings::default();
        s.plugins.anonymise_file_names = true;
        let n = anonymous("my name.tar.gz", &s);
        assert!(n.ends_with(".tar.gz") && n.len() == 14 && !n.contains("name"), "{n}");
        assert!(anonymous("none", &s).len() == 7 && anonymous("SPOILER_a.png", &s).starts_with("SPOILER_"));
        s.anonymise_method = "consistent".into();
        let mut b = json!({ "files": [{ "id": "1", "filename": "a b.png", "file_size": 5 }, { "id": "2", "filename": VOICE }] });
        rename_files(&mut b, &s);
        assert_eq!(b, json!({ "files": [{ "id": "1", "filename": "image.png", "file_size": 5 }, { "id": "2", "filename": VOICE }] }));
        let mut b = json!({ "content": "", "attachments": [{ "id": "0", "filename": "a b.png", "uploaded_filename": "x-1/image.png" }, { "id": "1", "filename": "SPOILER_b.png", "uploaded_filename": "x-2/image.png" }, { "id": "77", "filename": "old.png" }, { "id": "2", "filename": VOICE, "uploaded_filename": "x-3/voice-message.ogg" }] });
        sending(&mut b, &s);
        assert_eq!(b.list("attachments").iter().map(|a| a.s("filename").unwrap()).collect::<Vec<_>>(), ["image.png", "SPOILER_image.png", "old.png", VOICE]);
        // Off: nothing changes.
        let (mut b, before) =
            (json!({ "content": "https://a.example/?utm_source=x ```\n  a```", "attachments": [{ "filename": "a", "uploaded_filename": "x/b" }] }), ());
        let was = b.clone();
        sending(&mut b, &Settings::default());
        assert_eq!((b, ()), (was, before));
    }
    #[test]
    fn people_look_plain() {
        let mut u = json!({ "id": "1", "username": "x", "public_flags": (1u64 << 20) + 64 });
        no_spammer(&mut u);
        assert_eq!(u, json!({ "id": "1", "username": "x", "public_flags": 64 }));
        let mut p = json!({ "user_profile": { "theme_colors": [1, 2], "bio": "x" }, "guild_member_profile": null });
        plain_profile(&mut p);
        assert_eq!(p, json!({ "user_profile": { "theme_colors": null, "bio": "x" }, "guild_member_profile": null }));
    }
}
