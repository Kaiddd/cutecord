//! cutecord's own UI, built from Discord's: slash commands, context-menu entries and an ephemeral
//! settings message. The client renders all of it natively; the interactions never leave this PC.
use crate::{settings::{Rule, Settings, PLUGINS}, state::*};
use serde_json::{json, Value};

const VERSION: &str = "1000000000000000002";

/// (id, type, name, description, options). Type 1 is a slash command, 2 a user menu entry, 3 a message menu entry.
fn all(s: &Settings) -> Vec<Value> {
    let c = |n: u64, t: u64, name: &str, desc: &str, options: Value| json!({
        "id": (1_000_000_000_000_000_100 + n).to_string(), "application_id": APP_ID, "version": VERSION, "type": t, "name": name, "description": desc,
        "options": options, "integration_types": [0, 1], "contexts": [0, 1, 2], "dm_permission": true, "default_member_permissions": null, "nsfw": false, "global_popularity_rank": 1,
    });
    let text = |n: &str, d: &str, req: bool| json!({ "type": 3, "name": n, "description": d, "required": req });
    let mut v = vec![
        c(1, 1, "cutecord", "Turn cutecord plugins on and off", json!([])),
        c(2, 1, "textreplace", "Add or remove a TextReplace rule", json!([text("find", "Text to look for", true), text("replace", "What to send instead; leave out to remove the rule", false), { "type": 5, "name": "regex", "description": "Treat the text as a regular expression", "required": false }])),
        c(3, 1, "serverinfo", "Details about this server", json!([])),
    ];
    if s.plugins.user_tools { v.extend([c(10, 2, "Copy User URL", "", json!([])), c(11, 2, "View Icons", "", json!([])), c(12, 2, "View Raw User", "", json!([]))]) }
    if s.plugins.message_tools { v.extend([c(20, 3, "View Raw", "", json!([])), c(21, 3, "Copy File Contents", "", json!([])), c(22, 3, "Who Reacted", "", json!([])), c(23, 3, "Download Voice Message", "", json!([]))]) }
    v
}

/// Adds the commands to any `.../application-command-index` response.
pub fn index(v: &mut Value, s: &Settings) {
    let app = json!({ "id": APP_ID, "name": "cutecord", "description": "Your client mod", "icon": null, "bot_id": APP_ID, "bot": app_user(), "flags": 0, "permissions": { "user": true, "roles": {}, "channels": {} } });
    match &mut v["applications"] {
        Value::Array(a) => a.push(app),
        Value::Object(o) => { o.insert(APP_ID.into(), app); }
        x => *x = json!([app]),
    }
    if !v["application_commands"].is_array() { v["application_commands"] = json!([]) }
    v["application_commands"].as_array_mut().unwrap().extend(all(s));
}

pub fn settings_message(channel: &str, s: &Settings) -> Value {
    let mut groups: Vec<&str> = vec![];
    for p in PLUGINS { if !groups.contains(&p.2) { groups.push(p.2) } }
    let rows: Vec<Value> = groups.iter().map(|g| {
        let opts: Vec<Value> = PLUGINS.iter().filter(|p| p.2 == *g).map(|p| json!({ "label": p.1, "value": p.0, "description": p.3, "default": s.plugins.get(p.0) })).collect();
        json!({ "type": 1, "components": [{ "type": 3, "custom_id": format!("cc:{g}"), "placeholder": format!("{g}: all off"), "min_values": 0, "max_values": opts.len(), "options": opts }] })
    }).collect();
    let on = PLUGINS.iter().filter(|p| s.plugins.get(p.0) == Some(true)).count();
    local_message(channel, "", json!({
        "embeds": [{ "type": "rich", "title": "cutecord", "color": 0xf5a9b8,
            "description": format!("{on} of {} plugins are on. Pick the ones you want in each menu; changes apply right away unless a plugin says it needs a restart.\nMore options: `{}`", PLUGINS.len(), crate::settings::dir().join("settings.toml").display()) }],
        "components": rows,
    }))
}

/// A select menu was changed. Returns whether it was one of ours.
pub fn select(custom_id: &str, values: &[Value], s: &mut Settings) -> bool {
    let Some(g) = custom_id.strip_prefix("cc:") else { return false };
    for p in PLUGINS.iter().filter(|p| p.2 == g) { s.plugins.set(p.0, values.iter().any(|v| v == p.0)) }
    s.save();
    true
}

pub fn text_replace(opts: &[Value], s: &mut Settings) -> String {
    let opt = |n: &str| opts.iter().find(|o| o.s("name") == Some(n)).map(|o| &o["value"]);
    let Some(find) = opt("find").and_then(Value::as_str) else { return "Nothing to look for.".into() };
    let regex = opt("regex").and_then(Value::as_bool).unwrap_or(false);
    if regex { if let Err(e) = regex::Regex::new(find) { return format!("That regular expression doesn't work:\n```\n{e}\n```") } }
    let had = s.text_replace.len();
    s.text_replace.retain(|r| r.find != find);
    let r = match opt("replace").and_then(Value::as_str) {
        Some(to) => { s.text_replace.push(Rule { find: find.into(), replace: to.into(), regex, only_if_includes: String::new() }); format!("`{find}` now becomes `{to}` when you send a message.") }
        None if s.text_replace.len() < had => format!("Removed the rule for `{find}`."),
        None => format!("There's no rule for `{find}`."),
    };
    s.save();
    r
}

pub fn raw(v: &Value) -> String {
    let mut t = serde_json::to_string_pretty(v).unwrap_or_default().replace("```", "`\u{200b}``");
    if t.chars().count() > 1800 { t = t.chars().take(1800).collect::<String>() + "\n… (all of it is on your clipboard)" }
    format!("```json\n{t}\n```")
}

pub fn icons(id: &str, guild: Option<&str>, profile: &Value) -> Vec<(&'static str, String)> {
    let u = profile.get("user").unwrap_or(profile);
    let m = profile.get("guild_member");
    let ext = |h: &str| if h.starts_with("a_") { "gif" } else { "png" };
    let mut o = vec![];
    if let Some(h) = u.s("avatar") { o.push(("Avatar", format!("https://cdn.discordapp.com/avatars/{id}/{h}.{}?size=4096", ext(h)))) }
    if let Some(h) = u.s("banner") { o.push(("Banner", format!("https://cdn.discordapp.com/banners/{id}/{h}.{}?size=4096", ext(h)))) }
    if let Some(g) = guild {
        if let Some(h) = m.and_then(|m| m.s("avatar")) { o.push(("Server avatar", format!("https://cdn.discordapp.com/guilds/{g}/users/{id}/avatars/{h}.{}?size=4096", ext(h)))) }
        if let Some(h) = m.and_then(|m| m.s("banner")) { o.push(("Server banner", format!("https://cdn.discordapp.com/guilds/{g}/users/{id}/banners/{h}.{}?size=4096", ext(h)))) }
    }
    if let Some(a) = u.get("avatar_decoration_data").and_then(|d| d.s("asset")) { o.push(("Decoration", format!("https://cdn.discordapp.com/avatar-decoration-presets/{a}.png?size=4096"))) }
    o
}

/// The gateway events that complete an interaction with an ephemeral reply.
pub fn reply_events(nonce: &Value, msg: Value) -> Vec<Value> {
    let id = new_snowflake();
    let mut m = msg;
    m["nonce"] = nonce.clone();
    vec![
        json!({ "op": 0, "t": "INTERACTION_CREATE", "d": { "id": id, "nonce": nonce } }),
        json!({ "op": 0, "t": "MESSAGE_CREATE", "d": m }),
        json!({ "op": 0, "t": "INTERACTION_SUCCESS", "d": { "id": id, "nonce": nonce } }),
    ]
}

/// The interaction JSON, from either a JSON body or a multipart form with `payload_json`.
pub fn parse_interaction(body: &[u8]) -> Option<Value> {
    if let Ok(v) = serde_json::from_slice(body) { return Some(v) }
    let at = memchr::memmem::find(body, b"name=\"payload_json\"")?;
    let start = at + memchr::memmem::find(&body[at..], b"\r\n\r\n")? + 4;
    serde_json::Deserializer::from_slice(&body[start..]).into_iter::<Value>().next()?.ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interactions_parse_in_both_forms() {
        assert_eq!(parse_interaction(br#"{"type":3}"#).unwrap()["type"], 3);
        let b = b"--x\r\nContent-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n{\"type\":2}\r\n--x--\r\n";
        assert_eq!(parse_interaction(b).unwrap()["type"], 2);
        assert!(parse_interaction(b"nope").is_none());
    }
    #[test]
    fn index_handles_both_shapes_and_menu_limits() {
        for mut v in [json!({}), json!({ "applications": [], "application_commands": [{}] }), json!({ "applications": {} })] {
            index(&mut v, &Settings::default());
            assert!(v["applications"].to_string().contains(APP_ID));
            for t in [2, 3] { assert!(v["application_commands"].as_array().unwrap().iter().filter(|c| c["type"] == t).count() <= 5) }
        }
        assert!(settings_message("1", &Settings::default())["components"].as_array().unwrap().len() <= 5);
    }
}
