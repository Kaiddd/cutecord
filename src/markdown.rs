//! Discord's formatting, for messages that cutecord's own dialogs show.
use crate::state::*;
use regex::Regex;
use serde_json::Value;
use std::{collections::HashMap, sync::OnceLock};

/// How characters look. Several at once are possible.
pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDER: u8 = 4;
pub const STRIKE: u8 = 8;
/// What clicking something does.
#[derive(Clone, PartialEq, Debug)]
pub enum Go {
    Web(String),
    Profile(u64),
    Channel(String, String),
}
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Paint {
    #[default]
    Plain,
    Link,
    /// In a role's colour, if it has one.
    Mention(Option<[f32; 3]>),
    Code,
    Time,
    /// Picture n.
    Emoji(usize),
}
/// Characters `from..to` of a part, counted like Windows does.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Mark {
    pub from: usize,
    pub to: usize,
    pub style: u8,
    pub paint: Paint,
    pub go: Option<Go>,
    /// Hidden until it's clicked, together with all others of this number.
    pub spoiler: Option<usize>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Text,
    Head(u8),
    Small,
    Code,
}
/// Some lines that look the same.
#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    pub kind: Kind,
    pub quote: bool,
    /// How deep it is in a list, and what's in front of it there.
    pub depth: usize,
    pub point: String,
    pub text: String,
    pub marks: Vec<Mark>,
}

/// Where names come from, and which pictures of emojis there are.
pub struct Names<'a> {
    pub st: &'a State,
    pub msg: &'a Value,
    pub emojis: &'a HashMap<String, usize>,
}
impl Names<'_> {
    fn guild(&self) -> Option<&str> {
        self.msg.s("guild_id").or_else(|| self.st.channel_guild.get(self.msg.s("channel_id")?).map(String::as_str))
    }
    fn user(&self, id: &str) -> String {
        let nick = self.guild().and_then(|g| self.st.member_nicks.get(&(g.into(), id.into()))).cloned();
        let said = || {
            self.msg
                .list("mentions")
                .iter()
                .find(|u| u.s("id") == Some(id))
                .and_then(|u| u["member"].s("nick").or(u.s("global_name")).or(u.s("username")))
                .map(String::from)
        };
        nick.or_else(said).or_else(|| self.st.users.get(id).map(|u| u.name.clone().unwrap_or(u.username.clone()))).unwrap_or("unknown-user".into())
    }
    fn role(&self, id: &str) -> (String, Option<[f32; 3]>) {
        let r = self.guild().and_then(|g| self.st.guilds.get(g)).and_then(|g| g.roles.get(id));
        let c = bits(r.and_then(|r| r.get("color")));
        (r.and_then(|r| r.s("name")).unwrap_or("unknown-role").into(), (c > 0).then(|| [16, 8, 0].map(|b| (c >> b & 255) as f32 / 255.)))
    }
    fn channel(&self, id: &str) -> Option<(String, String)> {
        let name = self.st.channel_names.get(id).cloned().or_else(|| self.st.threads.get(id)?.s("name").map(Into::into))?;
        Some((name, self.st.channel_guild.get(id).cloned().or_else(|| self.guild().map(Into::into)).unwrap_or("@me".into())))
    }
}

fn re(n: usize) -> &'static Regex {
    static ALL: OnceLock<Vec<Regex>> = OnceLock::new();
    &ALL.get_or_init(|| {
        [
            r"^<(a?):(\w+):(\d+)>",
            r"^<(@!?|@&|#)(\d+)>",
            r"^<t:(\d{1,12})(?::([a-zA-Z]))?>",
            r"^</([^:>\n]+):\d+>",
            r"^<id:(\w+)(?::\d+)?>",
            r"^<(https?://[^\s<>]+)>",
            r"^https?://[^\s<]+",
            r#"^\(\s*<?(https?://[^\s<>)]+(?:\([^\s<>)]*\)[^\s<>)]*)*)>?(?:\s+["'][^\n]*?["'])?\s*\)"#,
            r"^( *)([-*]|\d{1,9}\.)[ \t]+(.+)$",
            r"^(#{1,3})\s+(.+)$",
            r"^-#\s+(.+)$",
            r"^[a-zA-Z0-9_+\-.#]+$",
        ]
        .map(|r| Regex::new(r).unwrap())
        .into()
    })[n]
}
/// The custom emojis in a text, each once.
pub fn emojis(t: &str) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for (i, _) in t.match_indices('<') {
        if let Some(c) = re(0).captures(&t[i..]) {
            if !v.iter().any(|e| *e == c[3]) {
                v.push(c[3].into())
            }
        }
    }
    v
}

pub fn parse(t: &str, names: &Names) -> Vec<Part> {
    let mut p = Parser { names, out: vec![], spoilers: 0 };
    p.lines(t, false);
    p.out
}

/// A channel's topic: one text without headings, lists or blocks.
pub fn topic(t: &str, names: &Names) -> Part {
    let mut p = Parser { names, out: vec![], spoilers: 0 };
    p.part(Kind::Text, false, 0, String::new(), t.trim());
    p.out.remove(0)
}

struct Parser<'a> {
    names: &'a Names<'a>,
    out: Vec<Part>,
    spoilers: usize,
}
#[derive(Clone, Default)]
struct Look {
    style: u8,
    go: Option<Go>,
    spoiler: Option<usize>,
}

impl Parser<'_> {
    fn lines(&mut self, t: &str, quote: bool) {
        let mut rest = t;
        let mut plain = String::new();
        while !rest.is_empty() {
            let (line, next) = rest.split_once('\n').unwrap_or((rest, ""));
            if let Some(q) = rest.strip_prefix(">>> ").filter(|_| !quote) {
                self.flush(&mut plain, quote);
                return self.lines(q, true);
            }
            if !quote && line.starts_with("> ") {
                self.flush(&mut plain, quote);
                let (mut all, mut left) = (vec![], rest);
                while let Some(l) = left.strip_prefix("> ") {
                    let (l, n) = l.split_once('\n').unwrap_or((l, ""));
                    all.push(l);
                    left = n
                }
                self.lines(&all.join("\n"), true);
                rest = left;
                continue;
            }
            // A code block may start in the middle of a line.
            if let Some((at, body, end)) = line.find("```").and_then(|at| {
                let b = &rest[at + 3..];
                let n = b.find("```")?;
                (!b[..n].trim().is_empty()).then_some((at, &b[..n], at + 6 + n))
            }) {
                plain += &rest[..at];
                self.flush(&mut plain, quote);
                let code = match body.split_once('\n') {
                    Some((lang, c)) if re(11).is_match(lang) && !c.trim().is_empty() => c,
                    _ => body,
                };
                self.out.push(Part { kind: Kind::Code, quote, depth: 0, point: String::new(), text: code.trim_matches('\n').into(), marks: vec![] });
                rest = &rest[end..];
                rest = rest.strip_prefix('\n').unwrap_or(rest);
                continue;
            }
            let own = if let Some(c) = re(9).captures(line) {
                Some((Kind::Head(c[1].len() as u8), 0, String::new(), c[2].to_string()))
            } else if let Some(c) = re(10).captures(line) {
                Some((Kind::Small, 0, String::new(), c[1].to_string()))
            } else {
                re(8).captures(line).map(|c| {
                    (
                        Kind::Text,
                        1 + c[1].len().div_ceil(2).min(10),
                        if c[2].ends_with('.') {
                            c[2].to_string()
                        } else if c[1].is_empty() {
                            "•".into()
                        } else {
                            "◦".into()
                        },
                        c[3].to_string(),
                    )
                })
            };
            match own {
                Some((kind, depth, point, t)) => {
                    self.flush(&mut plain, quote);
                    self.part(kind, quote, depth, point, &t)
                }
                None => {
                    plain += line;
                    plain.push('\n')
                }
            }
            rest = next;
        }
        self.flush(&mut plain, quote);
    }
    fn flush(&mut self, t: &mut String, quote: bool) {
        let t = std::mem::take(t);
        let t = t.strip_suffix('\n').unwrap_or(&t);
        if !t.is_empty() {
            self.part(Kind::Text, quote, 0, String::new(), t)
        }
    }
    fn part(&mut self, kind: Kind, quote: bool, depth: usize, point: String, t: &str) {
        let mut p = Part { kind, quote, depth, point, text: String::new(), marks: vec![] };
        self.inline(t, &Look::default(), &mut p);
        self.out.push(p);
    }
    fn add(&self, p: &mut Part, t: &str, l: &Look, paint: Paint) {
        if t.is_empty() {
            return;
        }
        let from = p.marks.last().map_or(0, |m| m.to);
        let to = from + t.encode_utf16().count();
        p.text += t;
        match p.marks.last_mut() {
            Some(m) if (m.style, m.paint, &m.go, m.spoiler) == (l.style, paint, &l.go, l.spoiler) && !matches!(paint, Paint::Emoji(_)) => m.to = to,
            _ => p.marks.push(Mark { from, to, style: l.style, paint, go: l.go.clone(), spoiler: l.spoiler }),
        }
    }
    fn inline(&mut self, t: &str, l: &Look, p: &mut Part) {
        // Text without a look of its own is colored like the link it's in.
        let base = if matches!(l.go, Some(Go::Web(_))) { Paint::Link } else { Paint::Plain };
        let (mut i, mut from) = (0, 0);
        while i < t.len() {
            let r = &t[i..];
            let c = r.chars().next().unwrap();
            let word = t[..i].chars().next_back().is_some_and(char::is_alphanumeric);
            let done = match c {
                '\\' => r[1..].chars().next().filter(char::is_ascii_punctuation).map(|e| {
                    self.add(p, &t[from..i], l, base);
                    self.add(p, &e.to_string(), l, base);
                    1 + e.len_utf8()
                }),
                '`' => {
                    let n = r.len() - r.trim_start_matches('`').len();
                    closing(&r[n..], n)
                        .map(|to| {
                            self.add(p, &t[from..i], l, base);
                            let s = &r[n..n + to];
                            // Spaces around something that starts or ends in a backtick aren't part of it.
                            let s = if s.trim().starts_with('`') || s.trim().ends_with('`') { s.trim() } else { s };
                            self.add(p, s, l, Paint::Code);
                            2 * n + to
                        })
                        .or_else(|| {
                            self.add(p, &t[from..i + n], l, base);
                            Some(n)
                        })
                }
                '*' | '_' | '~' | '|' => self.pair(r, c, word).map(|(n, to, style)| {
                    self.add(p, &t[from..i], l, base);
                    let mut l = Look { style: l.style | style, ..l.clone() };
                    if c == '|' && l.spoiler.is_none() {
                        l.spoiler = Some(self.spoilers);
                        self.spoilers += 1
                    }
                    self.inline(&r[n..n + to], &l, p);
                    2 * n + to
                }),
                '<' => self.tag(r).map(|(n, s, paint, go)| {
                    self.add(p, &t[from..i], l, base);
                    self.add(p, &s, &Look { go: go.or(l.go.clone()), ..l.clone() }, paint);
                    n
                }),
                '@' => ["@everyone", "@here"].into_iter().find(|m| r.starts_with(m)).map(|m| {
                    self.add(p, &t[from..i], l, base);
                    self.add(p, m, l, Paint::Mention(None));
                    m.len()
                }),
                '[' if l.go.is_none() => masked(r).map(|(text, url, n)| {
                    self.add(p, &t[from..i], l, base);
                    self.inline(text, &Look { go: Some(Go::Web(url)), ..l.clone() }, p);
                    n
                }),
                'h' if l.go.is_none() && !word => re(6).find(r).map(|m| {
                    let u = address(m.as_str());
                    self.add(p, &t[from..i], l, base);
                    self.add(p, u, &Look { go: Some(Go::Web(u.into())), ..l.clone() }, Paint::Link);
                    u.len()
                }),
                _ => None,
            };
            match done {
                Some(n) => {
                    i += n;
                    from = i
                }
                None => i += c.len_utf8(),
            }
        }
        self.add(p, &t[from..], l, base);
    }
    /// Text between two of the same: how long they are, where the second one is after the first, and what it does.
    fn pair(&self, r: &str, c: char, word: bool) -> Option<(usize, usize, u8)> {
        let n = r.len() - r.trim_start_matches(c).len();
        let tries: &[(usize, u8)] = match c {
            '*' => &[(3, BOLD | ITALIC), (2, BOLD), (1, ITALIC)],
            '_' => &[(3, UNDER | ITALIC), (2, UNDER), (1, ITALIC)],
            '~' => &[(2, STRIKE)],
            _ => &[(2, 0)],
        };
        tries.iter().filter(|(m, _)| *m <= n).find_map(|&(m, style)| {
            let b = &r[m..];
            // `2 * 3 * 4` and `snake_case_name` stay as they are.
            if m == 1 && (c == '*' && b.starts_with(char::is_whitespace) || c == '_' && word) {
                return None;
            }
            let (mut i, mut code) = (0, false);
            while i < b.len() {
                let ch = b[i..].chars().next().unwrap();
                if ch == '\\' {
                    i += 1;
                    i += b[i..].chars().next().map_or(0, char::len_utf8);
                    continue;
                }
                if ch == '`' {
                    code = !code && b[i + 1..].contains('`')
                }
                if ch == c && !code {
                    let run = b[i..].len() - b[i..].trim_start_matches(c).len();
                    let after = b[i + run..].chars().next();
                    let fits = match m {
                        1 => run % 2 == 1 && !(c == '_' && after.is_some_and(char::is_alphanumeric)) && !(c == '*' && b[..i].ends_with(char::is_whitespace)),
                        _ => run >= m,
                    };
                    if fits && !b[..i + run - m].trim_matches(c).is_empty() {
                        return Some((m, i + run - m, style));
                    }
                    i += run;
                    continue;
                }
                i += ch.len_utf8();
            }
            None
        })
    }
    /// Something in angle brackets: its length, what to show, and how.
    fn tag(&self, r: &str) -> Option<(usize, String, Paint, Option<Go>)> {
        if let Some(c) = re(0).captures(r) {
            return Some(match self.names.emojis.get(&c[3]) {
                Some(n) => (c[0].len(), "\u{2003}".into(), Paint::Emoji(*n), None),
                None => (c[0].len(), format!(":{}:", &c[2]), Paint::Plain, None),
            });
        }
        if let Some(c) = re(1).captures(r) {
            let id = &c[2];
            return Some(match &c[1] {
                "@&" => {
                    let (n, col) = self.names.role(id);
                    (c[0].len(), format!("@{n}"), Paint::Mention(col), None)
                }
                "#" => match self.names.channel(id) {
                    Some((n, g)) => (c[0].len(), format!("#{n}"), Paint::Mention(None), Some(Go::Channel(g, id.into()))),
                    None => (c[0].len(), "#unknown".into(), Paint::Mention(None), None),
                },
                _ => (c[0].len(), format!("@{}", self.names.user(id)), Paint::Mention(None), id.parse().ok().map(Go::Profile)),
            });
        }
        if let Some(c) = re(2).captures(r) {
            return Some((c[0].len(), crate::server::moment(c[1].parse().ok()?, c.get(2).map_or("f", |m| m.as_str()))?, Paint::Time, None));
        }
        if let Some(c) = re(3).captures(r) {
            return Some((c[0].len(), format!("/{}", &c[1]), Paint::Mention(None), None));
        }
        if let Some(c) = re(4).captures(r) {
            let name = match &c[1] {
                "customize" => "Channels & Roles",
                "browse" => "Browse Channels",
                "guide" => "Server Guide",
                "home" => "Home",
                "linked-roles" => "Linked Roles",
                _ => return None,
            };
            return Some((c[0].len(), name.into(), Paint::Mention(None), None));
        }
        re(5).captures(r).map(|c| (c[0].len(), c[1].to_string(), Paint::Link, Some(Go::Web(c[1].into()))))
    }
}
/// Where a run of exactly n backticks starts.
fn closing(t: &str, n: usize) -> Option<usize> {
    let mut i = 0;
    while let Some(at) = t[i..].find('`') {
        let run = t[i + at..].len() - t[i + at..].trim_start_matches('`').len();
        if run == n {
            return Some(i + at).filter(|a| *a > 0);
        }
        i += at + run;
    }
    None
}
/// `[text](address)`: both, and how long it is.
fn masked(r: &str) -> Option<(&str, String, usize)> {
    let mut deep = 0;
    let end = r.char_indices().find_map(|(i, c)| {
        match c {
            '[' => deep += 1,
            ']' => {
                deep -= 1;
                if deep == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        None
    })?;
    let c = re(7).captures(&r[end + 1..])?;
    let text = &r[1..end];
    (!text.trim().is_empty()).then(|| (text, c[1].to_string(), end + 1 + c[0].len()))
}
/// An address without what only follows it: "(see https://a.b/c)."
fn address(mut u: &str) -> &str {
    if let Some(i) = u.find("||").or_else(|| u.find("**")) {
        u = &u[..i]
    }
    loop {
        let end = u.chars().next_back();
        if !(end.is_some_and(|c| ".,:;\"'!?]".contains(c)) || end == Some(')') && u.matches(')').count() > u.matches('(').count()) {
            return u;
        }
        u = &u[..u.len() - 1];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn all(t: &str) -> Vec<Part> {
        let mut st = State::default();
        st.note_guild(&json!({ "id": "9", "properties": { "name": "S" }, "roles": [{ "id": "7", "name": "mods", "color": 0xff0000, "permissions": "0" }], "channels": [] }));
        st.note_user(&json!({ "id": "3", "username": "ann", "global_name": "Ann" }));
        st.channel_names.insert("5".into(), "general".into());
        st.channel_guild.insert("5".into(), "9".into());
        parse(t, &Names { st: &st, msg: &json!({ "channel_id": "5", "guild_id": "9" }), emojis: &HashMap::from([("22".to_string(), 1)]) })
    }
    /// The only part: its text, and what every piece of it looks like.
    fn one(t: &str) -> Vec<(String, u8, Paint)> {
        let p = all(t);
        assert_eq!(p.len(), 1, "{p:?}");
        let w: Vec<u16> = p[0].text.encode_utf16().collect();
        assert_eq!(p[0].marks.last().unwrap().to, w.len());
        p[0].marks.iter().map(|m| (String::from_utf16(&w[m.from..m.to]).unwrap(), m.style, m.paint)).collect()
    }
    fn plain(t: &str) -> (String, u8, Paint) {
        (t.into(), 0, Paint::Plain)
    }
    #[test]
    fn letters() {
        let s = |t: &str, y: u8| (t.to_string(), y, Paint::Plain);
        assert_eq!(
            one("a **b** *c* __d__ ~~e~~ _f_"),
            [s("a ", 0), s("b", BOLD), s(" ", 0), s("c", ITALIC), s(" ", 0), s("d", UNDER), s(" ", 0), s("e", STRIKE), s(" ", 0), s("f", ITALIC)]
        );
        assert_eq!(one("***x*** **a *b* c**"), [s("x", BOLD | ITALIC), s(" ", 0), s("a ", BOLD), s("b", BOLD | ITALIC), s(" c", BOLD)]);
        for t in ["snake_case_name", "2 * 3 * 4", "**", "a ** b", "****", "😀 ö *", "||", "~x~", "`", "<@x>", "[a](b)", "[", "\\", "ab\\"] {
            assert_eq!(one(t), [plain(t)])
        }
        assert_eq!(one(r"\*a\* \_"), [plain("*a* _")]);
        assert_eq!(one("`*a*` ``b`c``"), [("*a*".into(), 0, Paint::Code), plain(" "), ("b`c".into(), 0, Paint::Code)]);
        let p = all("a ||b **c**|| ||d||");
        assert_eq!(p[0].marks.iter().map(|m| m.spoiler).collect::<Vec<_>>(), [None, Some(0), Some(0), None, Some(1)]);
    }
    #[test]
    fn names() {
        assert_eq!(
            one("<@3> <@!4> <@&7> <#5> <#6> @everyone"),
            [
                ("@Ann".into(), 0, Paint::Mention(None)),
                plain(" "),
                ("@unknown-user".into(), 0, Paint::Mention(None)),
                plain(" "),
                ("@mods".into(), 0, Paint::Mention(Some([1., 0., 0.]))),
                plain(" "),
                ("#general".into(), 0, Paint::Mention(None)),
                plain(" "),
                ("#unknown".into(), 0, Paint::Mention(None)),
                plain(" "),
                ("@everyone".into(), 0, Paint::Mention(None))
            ]
        );
        assert_eq!(all("<#5>")[0].marks[0].go, Some(Go::Channel("9".into(), "5".into())));
        assert_eq!(one("<:a:22><a:b:33>"), [("\u{2003}".into(), 0, Paint::Emoji(1)), plain(":b:")]);
        assert_eq!(emojis("<:a:22> <a:b:33> <:a:22> <@3>"), ["22", "33"]);
        assert!(matches!(&one("<t:1700000000:R>")[..], [(t, 0, Paint::Time)] if t.ends_with(" ago")));
    }
    #[test]
    fn links() {
        let go = |t: &str| {
            all(t)[0]
                .marks
                .iter()
                .filter_map(|m| match &m.go {
                    Some(Go::Web(u)) => Some(u.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(go("(see https://a.b/c_d_(e)). <https://x.y> [t **u**](https://z.z)"), ["https://a.b/c_d_(e)", "https://x.y", "https://z.z", "https://z.z"]);
        assert_eq!(one("[t **u**](https://z.z)"), [("t ".into(), 0, Paint::Link), ("u".into(), BOLD, Paint::Link)]);
        assert_eq!(one("**https://a.b**"), [("https://a.b".into(), BOLD, Paint::Link)]);
    }
    #[test]
    fn blocks() {
        let look = |t: &str| all(t).into_iter().map(|p| (p.kind, p.quote, p.depth, p.point, p.text)).collect::<Vec<_>>();
        let p = |k, q, d, m: &str, t: &str| (k, q, d, m.to_string(), t.to_string());
        use Kind::*;
        assert_eq!(
            look("# A\nb\nc\n-# d\n> e\n> f\ng"),
            [
                p(Head(1), false, 0, "", "A"),
                p(Text, false, 0, "", "b\nc"),
                p(Small, false, 0, "", "d"),
                p(Text, true, 0, "", "e\nf"),
                p(Text, false, 0, "", "g")
            ]
        );
        assert_eq!(
            look("- a\n  - b\n2. c\n#d"),
            [p(Text, false, 1, "•", "a"), p(Text, false, 2, "◦", "b"), p(Text, false, 1, "2.", "c"), p(Text, false, 0, "", "#d")]
        );
        assert_eq!(look("x ```rs\n> *y*\n``` z"), [p(Text, false, 0, "", "x "), p(Code, false, 0, "", "> *y*"), p(Text, false, 0, "", " z")]);
        assert_eq!(look("```one``` ```"), [p(Code, false, 0, "", "one"), p(Text, false, 0, "", " ```")]);
        assert_eq!(look(">>> a\n```b```\n- c"), [p(Text, true, 0, "", "a"), p(Code, true, 0, "", "b"), p(Text, true, 1, "•", "c")]);
        assert_eq!(look("a\n\nb"), [p(Text, false, 0, "", "a\n\nb")]);
        assert_eq!(look(""), []);
        assert_eq!(topic("# a\n- **b** ", &Names { st: &State::default(), msg: &Value::Null, emojis: &HashMap::new() }).text, "# a\n- b");
    }
}
