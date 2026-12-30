//! Translate: a message under its text on request, and one's own before they're sent. A translation is only kept as long as its message.
use crate::{
    app::App,
    plugins::{
        messages,
        translate::{translate, Translation},
    },
    pop::{self, Block, Dialog, Press, Show},
    rawbar,
    settings::AUTO_TRANSLATE,
    state::{Json, State},
};
use serde_json::Value;
use std::{sync::Arc, time::Instant};

pub mod private;

pub enum Entry {
    Pending(Arc<()>),
    Ready(String),
}

impl Entry {
    pub fn display(&self, original: &str) -> Option<String> {
        let Self::Ready(suffix) = self else { return None };
        Some(format!("{original}\n{suffix}"))
    }
}

fn source(m: &Value) -> Option<&str> {
    let text = |v: &Value| v.s("content").is_some_and(|s| !s.trim().is_empty());
    if text(m) {
        return m.s("content");
    }
    if let Some(snap) = m.list("message_snapshots").first().map(|s| &s["message"]).filter(|s| text(s)) {
        return snap.s("content");
    }
    m.list("embeds").iter().find(|e| e["type"] == "auto_moderation_message")?.s("description").filter(|t| !t.trim().is_empty())
}

fn message<'a>(st: &'a State, channel: &str, id: &str) -> Option<&'a str> {
    let c = st.messages.get(id)?;
    // Never send the hidden original of a locally edited message.
    if c.msg.s("channel_id")? != channel || st.faked.contains_key(id) || c.removed && !st.deleted.contains_key(id) {
        return None;
    }
    source(&c.msg)
}

pub fn action(st: &State, channel: &str, id: &str) -> Option<(u64, bool)> {
    message(st, channel, id)?;
    let account = st.me.parse().ok().filter(|n| *n != 0)?;
    match st.translations.get(id) {
        Some(Entry::Pending(_)) => None,
        ready => Some((account, ready.is_some())),
    }
}

/// The hover bar needs to know whether each button translates or dismisses.
pub fn eligible(st: &State) -> Vec<u64> {
    st.order
        .iter()
        .rev()
        .take(rawbar::ELIGIBLE)
        .filter_map(|id| {
            let n = id.parse::<u64>().ok().filter(|n| *n != 0 && *n < 1 << 63)?;
            let channel = st.messages.get(id)?.msg.s("channel_id")?;
            message(st, channel, id)?;
            let dismiss = matches!(st.translations.get(id), Some(Entry::Ready(_)));
            Some(n | (dismiss as u64) << 63)
        })
        .collect()
}

pub fn clear(app: &App) {
    let mut st = app.st();
    let old = std::mem::take(&mut st.translations);
    st.translation_dirty = true;
    let redraw: Vec<_> = old
        .into_iter()
        .filter_map(|(id, entry)| {
            if matches!(entry, Entry::Pending(_)) {
                return None;
            }
            Some((st.messages.get(&id)?.msg.s("channel_id")?.to_string(), id))
        })
        .collect();
    drop(st);
    for (ch, id) in redraw {
        app.show_message(&ch, &id)
    }
}

/// What goes under the message: the translation with its formatting, but links always show where they lead, like in Vencord.
fn suffix(t: &Translation, dimmed: bool) -> String {
    messages::aside(&format!("{}\n(translated from {})", t.text.trim_end().replace("](", "]\\("), t.source.replace(['\n', '\r'], " ")), dimmed)
}

fn dialog(t: Translation) -> Show {
    Show::Dialog(Dialog {
        title: "Translate".into(),
        width: 460.,
        blocks: vec![Block::Text(t.text), Block::Text(format!("(translated from {})", t.source))],
        buttons: vec![("Dismiss".into(), Press::Close)],
        ..Default::default()
    })
}

struct Request {
    account: u64,
    key: Arc<()>,
    text: String,
}

fn begin(st: &mut State, channel: &str, id: &str, account: u64) -> Option<Request> {
    if action(st, channel, id) != Some((account, false)) {
        return None;
    }
    let text = message(st, channel, id)?.to_string();
    let key = Arc::new(());
    st.translations.insert(id.into(), Entry::Pending(key.clone()));
    Some(Request { account, key, text })
}

fn finish(app: &App, channel: &str, id: &str, r: Request, result: Result<Translation, &'static str>) -> Show {
    let mut st = app.st();
    if !matches!(st.translations.get(id), Some(Entry::Pending(key)) if Arc::ptr_eq(key, &r.key)) {
        return Show::Nothing;
    }
    st.translations.remove(id);
    if !app.s().plugins.translate || action(&st, channel, id) != Some((r.account, false)) || message(&st, channel, id) != Some(r.text.as_str()) {
        return Show::Nothing;
    }
    let t = match result {
        Ok(t) => t,
        Err(reason) => return Show::Sorry(reason.into()),
    };
    // A forward has no top-level text to draw under. Keep the original untouched there too.
    if !st.texts.on() || st.messages[id].msg.s("content").is_none_or(str::is_empty) {
        return dialog(t);
    }
    let text = suffix(&t, st.dimmed);
    st.translations.insert(id.into(), Entry::Ready(text));
    st.translation_dirty = true;
    drop(st);
    app.show_message(channel, id);
    if app.st().translations.contains_key(id) {
        Show::Nothing
    } else {
        dialog(t)
    }
}

pub async fn received(app: &Arc<App>, channel: &str, id: &str, account: u64, dismiss: bool) -> Show {
    if !app.s().plugins.translate {
        return Show::Nothing;
    }
    if dismiss {
        let mut st = app.st();
        if action(&st, channel, id) == Some((account, true)) {
            st.translations.remove(id);
            st.translation_dirty = true;
            drop(st);
            app.show_message(channel, id)
        }
        return Show::Nothing;
    }
    let Some(r) = begin(&mut app.st(), channel, id, account) else { return Show::Nothing };
    let result = translate(app, false, &r.text).await;
    finish(app, channel, id, r, result)
}

/// One's own message in the other language. If that fails it goes out as it was written, like in Vencord.
pub async fn sent(app: &App, text: &str) -> Option<String> {
    *app.auto_translated.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    match translate(app, true, text).await {
        Ok(t) => Some(t.text),
        Err(e) => {
            pop::send(app, Show::Sorry(e.into()));
            None
        }
    }
}

/// The languages, and whether to translate what's sent.
pub fn window() -> Show {
    let select = |id, name: &str| [Block::Label(name.into()), Block::Select(id)];
    Show::Dialog(Dialog {
        title: "Translate".into(),
        width: 480.,
        blocks: [
            select("received_input", "Language incoming messages are translated from"),
            select("received_output", "Language incoming messages are translated to"),
            select("sent_input", "Language your messages are translated from"),
            select("sent_output", "Language your messages are translated to"),
        ]
        .into_iter()
        .flatten()
        .chain([Block::Line, Block::Switch("auto_translate", "Auto Translate".into(), AUTO_TRANSLATE.into())])
        .collect(),
        ..Default::default()
    })
}

fn alert() -> Show {
    Show::Dialog(Dialog {
        title: "cutecord Auto-Translate Enabled".into(),
        width: 480.,
        blocks: vec![Block::Text("You just enabled Auto Translate! Any message will automatically be translated before being sent.".into())],
        buttons: vec![("Disable Auto-Translate".into(), Press::Off("auto_translate")), ("Got it".into(), Press::Close)],
        check: Some(("dismissed_auto_translate_alert", "Don't show again".into())),
        ..Default::default()
    })
}

/// The button next to the text field. With Shift, or the right mouse button, it turns translating what's sent on or off.
pub fn pressed(app: &App, toggle: bool) {
    if !app.s().plugins.translate {
        return;
    }
    if !toggle {
        return pop::send(app, window());
    }
    let ask = {
        let mut s = app.settings.write().unwrap_or_else(|e| e.into_inner());
        s.auto_translate = !s.auto_translate;
        s.save();
        s.auto_translate && !s.dismissed_auto_translate_alert
    };
    app.style_chat_bar();
    if ask {
        pop::send(app, alert())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{
        settings::Settings,
        shown::tests::{drawn, here},
    };
    use serde_json::json;

    fn make() -> Arc<App> {
        let mut s = Settings::default();
        s.plugins.translate = true;
        let app = App::new(s).unwrap();
        app.st().me = "1".into();
        app.st().cache_message(&json!({"id":"7","channel_id":"5","content":"Bonjour","author":{"id":"2","username":"a"}}));
        app
    }

    pub fn alert_window() -> Dialog {
        let Show::Dialog(d) = alert() else { panic!() };
        d
    }

    fn answer() -> Translation {
        Translation { text: "Hello".into(), source: "French".into() }
    }

    #[tokio::test]
    async fn only_the_drawing_changes_and_dismiss_is_local() {
        let app = make();
        app.st().texts = here();
        let original = app.st().messages["7"].msg.clone();
        assert_eq!(eligible(&app.st()), [7]);
        let r = begin(&mut app.st(), "5", "7", 1).unwrap();
        assert_eq!(r.text, "Bonjour");
        assert_eq!(eligible(&app.st()), [7]);
        assert!(begin(&mut app.st(), "5", "7", 1).is_none());
        assert!(matches!(finish(&app, "5", "7", r, Ok(answer())), Show::Nothing));
        assert_eq!(action(&app.st(), "5", "7"), Some((1, true)));
        assert_eq!(eligible(&app.st()), [7 | (1 << 63)]);
        assert_eq!(drawn(&app.st().texts, 7).as_deref(), Some("Bonjour\n-# *Hello*\n-# *(translated from French)*"));
        assert!(matches!(received(&app, "5", "7", 1, true).await, Show::Nothing));
        assert!(matches!(received(&app, "5", "7", 1, true).await, Show::Nothing));
        assert_eq!(drawn(&app.st().texts, 7), None);
        assert_eq!(app.st().messages["7"].msg, original);
        assert_eq!(eligible(&app.st()), [7]);
        let told = app.told.lock().unwrap();
        assert_eq!(told.len(), 2);
        assert!(told.iter().all(|v| v["t"] == "MESSAGE_UPDATE" && v["d"]["content"] == "Bonjour"));
        assert!(app.st().edits.is_empty());
    }

    #[tokio::test]
    async fn old_answers_cannot_replace_a_new_request_or_cross_accounts() {
        let app = make();
        assert!(begin(&mut app.st(), "6", "7", 1).is_none());
        assert!(begin(&mut app.st(), "5", "7", 2).is_none());
        let start = || begin(&mut app.st(), "5", "7", 1).unwrap();
        let old = start();
        clear(&app);
        let new = start();
        let done = |r| finish(&app, "5", "7", r, Ok(answer()));
        assert!(matches!(done(old), Show::Nothing));
        assert_eq!(action(&app.st(), "5", "7"), None);
        app.st().me = "2".into();
        assert!(matches!(done(new), Show::Nothing));
        app.st().me = "1".into();
        let old = start();
        app.st().cache_message(&json!({"id":"7","channel_id":"5","content":"Salut","author":{"id":"2"}}));
        assert!(matches!(done(old), Show::Nothing));
        let old = start();
        app.settings.write().unwrap().plugins.translate = false;
        assert!(matches!(done(old), Show::Nothing));
        assert!(matches!(received(&app, "5", "7", 1, false).await, Show::Nothing));
        assert!(app.st().translations.is_empty());
        assert!(app.told.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn missing_display_hook_uses_a_dialog_and_failures_allow_retry() {
        let app = make();
        let start = || begin(&mut app.st(), "5", "7", 1).unwrap();
        assert!(matches!(finish(&app, "5", "7", start(), Err("error")), Show::Sorry(_)));
        let Show::Dialog(d) = finish(&app, "5", "7", start(), Ok(answer())) else { panic!() };
        assert!(matches!(&d.blocks[0],Block::Text(t) if t=="Hello"));
        assert!(app.st().translations.is_empty());
        assert!(app.told.lock().unwrap().is_empty());
    }

    #[test]
    fn forwarded_content_and_automod_but_no_other_embeds() {
        assert_eq!(source(&json!({"content":"", "message_snapshots":[{"message":{"content":"b"}}]})), Some("b"));
        assert_eq!(source(&json!({"embeds":[{"type":"auto_moderation_message","description":"a"}]})), Some("a"));
        assert_eq!(source(&json!({"content":" ", "embeds":[{"description":"a"}]})), None);
    }

    #[test]
    fn a_translation_keeps_its_formatting() {
        let t = |text: &str| suffix(&Translation { text: text.into(), source: "English".into() }, true).replace(crate::dimmed::MARK, "~");
        let end = "-# *(translated from English)*~";
        for (text, looks) in [
            ("a **b**", "-# _a **b**_~\n"),
            ("a\n\nb\n", "-# *a*~\n-# *b*~\n"),
            ("[a](b)", "-# *[a]\\(b)*~\n"),
            ("*a* _b_", "-# *a* _b_~\n"),
            ("- a", "-# \u{2022} *a*~\n"),
            ("```\na\n```", "```\na\n```\n"),
        ] {
            assert_eq!(t(text), format!("{looks}{end}"))
        }
    }

    #[tokio::test]
    async fn the_alert_comes_until_it_was_dismissed() {
        let app = make();
        for (dismissed, on) in [(false, true), (false, false), (true, true)] {
            app.settings.write().unwrap().dismissed_auto_translate_alert = dismissed;
            pressed(&app, true);
            assert_eq!(app.s().auto_translate, on);
        }
        pressed(&app, false);
        assert!(app.s().auto_translate);
        let Show::Dialog(d) = window() else { panic!() };
        let of: Vec<_> = d.blocks.iter().filter_map(|b| if let Block::Select(id) = b { Some(*id) } else { None }).collect();
        for (id, first) in of.iter().zip(["auto", "af", "auto", "af"]) {
            assert_eq!(app.s().languages(id)[0].0, first)
        }
        assert_eq!(of.len(), 4);
    }

    #[test]
    fn credentials_stay_out_of_settings_and_backups() {
        let mut s = Settings::default();
        assert_eq!((s.translate_service.as_str(), s.received_input.as_str(), s.received_output.as_str()), ("google", "auto", "en"));
        s.set_text("translate_service", "deepl");
        assert_eq!((&*s.received_input, &*s.received_output, &*s.sent_input, &*s.sent_output), ("", "en-us", "", "en-us"));
        s.set_text("deepl_api_key", "example");
        s.set_text("kagi_session", "sample");
        s.set_text("received_output", "fr");
        let backup = toml::to_string(&s).unwrap();
        assert!(!backup.contains("deepl_api_key") && !backup.contains("kagi_session"));
        let imported: Settings = toml::from_str(&backup).unwrap();
        assert!(imported.deepl_api_key.is_empty() && imported.kagi_session.is_empty());
        s.replace_settings(imported);
        assert_eq!(s.text("deepl_api_key"), "example");
        assert_eq!(s.text("kagi_session"), "sample");
        assert_eq!(s.received_output, "fr");
    }
}
