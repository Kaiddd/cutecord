//! Asks a translation service, the way Vencord's Translate does.
use crate::{
    app::App,
    pop::{self, Show},
    settings::Settings,
};
use reqwest::{
    header::{HeaderValue, AUTHORIZATION, CONTENT_TYPE, COOKIE},
    Client, Request,
};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
    time::Duration,
};

mod languages;

pub fn languages(service: &str) -> &'static [(&'static str, &'static str)] {
    match service {
        "deepl" | "deepl-pro" => languages::DEEPL,
        "kagi" => languages::KAGI,
        _ => languages::GOOGLE,
    }
}

pub fn defaults(service: &str) -> (&'static str, &'static str) {
    match service {
        "deepl" | "deepl-pro" => ("", "en-us"),
        _ => ("auto", "en"),
    }
}

#[derive(Clone, Debug)]
pub struct Translation {
    pub source: String,
    pub text: String,
}

type Result<T> = std::result::Result<T, &'static str>;
const FAILED: &str = "Failed to translate the message";
const INVALID: &str = "Unexpected answer from the translation provider";
const NO_KEY: &str = "DeepL API key is not set. Resetting to Google";
const QUOTA: &str = "DeepL API quota exceeded. Falling back to Google Translate";
const NO_KAGI: &str = "Invalid or expired Kagi session token";

/// What Google calls a language of DeepL's.
fn for_google(language: &str) -> &str {
    match language {
        "" => "auto",
        "nb" => "no",
        "zh-hans" => "zh-CN",
        "zh-hant" => "zh-TW",
        "en-us" | "en-gb" => "en",
        "pt-br" | "pt-pt" => "pt",
        l => l,
    }
}

fn header(prefix: &str, value: &str, wrong: &'static str) -> Result<HeaderValue> {
    let value = value.trim();
    if value.is_empty() || value.contains(';') || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(wrong);
    }
    let mut h = HeaderValue::from_str(&format!("{prefix}{value}")).map_err(|_| wrong)?;
    h.set_sensitive(true);
    Ok(h)
}

/// The same requests as Vencord's.
fn request(http: &Client, s: &Settings, service: &str, (from, to): (&str, &str), text: &str) -> Result<Request> {
    let post = |url: &str, data: Value| http.post(url).header(CONTENT_TYPE, "application/json").body(data.to_string());
    let r = match service {
        "deepl" | "deepl-pro" => {
            let url = if service == "deepl" { "https://api-free.deepl.com/v2/translate" } else { "https://api.deepl.com/v2/translate" };
            let mut data = json!({"text":[text], "target_lang":to});
            if !from.is_empty() {
                data["source_lang"] = from.split('-').next().unwrap_or_default().into();
            }
            post(url, data).header(AUTHORIZATION, header("DeepL-Auth-Key ", &s.deepl_api_key, "Invalid DeepL API key or version")?)
        }
        "kagi" => post("https://translate.kagi.com/api/translate", json!({"text":text,"from":from,"to":to,"model":"standard"}))
            .header(COOKIE, header("kagi_session=", &s.kagi_session, NO_KAGI)?),
        _ => http.get("https://translate-pa.googleapis.com/v1/translate").query(&[
            ("params.client", "gtx"),
            ("dataTypes", "TRANSLATION"),
            // Not a secret: it's in Vencord's source, and the same for everybody.
            ("key", "AIzaSyDLEeFI5OtFBwYBIoK_jj5m32rZK5CkCXA"),
            ("query.sourceLanguage", from),
            ("query.targetLanguage", to),
            ("query.text", text),
        ]),
    };
    r.build().map_err(|_| FAILED)
}

fn language(service: &str, source: &str) -> String {
    languages(service).iter().find(|(id, _)| id.eq_ignore_ascii_case(source)).map_or(source, |(_, name)| *name).to_string()
}

fn read(service: &str, data: &[u8]) -> Result<Translation> {
    let v: Value = serde_json::from_slice(data).map_err(|_| INVALID)?;
    let (source, text) = match service {
        "deepl" | "deepl-pro" => {
            let first = &v["translations"][0];
            (first["detected_source_language"].as_str().map(|l| language(service, l)), &first["text"])
        }
        "kagi" => (v["detected_language"]["label"].as_str().map(str::to_string), &v["translation"]),
        _ => (v["sourceLanguage"].as_str().map(|l| language(service, l)), &v["translation"]),
    };
    let text = text.as_str().filter(|t| !t.trim().is_empty()).ok_or(INVALID)?;
    Ok(Translation { source: source.ok_or(INVALID)?, text: text.into() })
}

enum Answer {
    Text(Translation),
    /// DeepL won't translate more this month.
    Quota,
}

/// Errors never say what was asked: a message may be in there.
async fn ask(s: &Settings, service: &str, languages: (&str, &str), text: &str) -> Result<Answer> {
    static HTTP: OnceLock<Result<Client>> = OnceLock::new();
    let http = HTTP
        .get_or_init(|| {
            Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .no_proxy()
                .timeout(Duration::from_secs(8))
                .build()
                .map_err(|_| FAILED)
        })
        .clone()?;
    let r = request(&http, s, service, languages, text)?;
    let deepl = service.starts_with("deepl");
    let mut response = http.execute(r).await.map_err(|_| if deepl { "Failed to connect to DeepL API" } else { FAILED })?;
    match (service, response.status().as_u16()) {
        (_, 200) => {}
        (_, 403) if deepl => return Err("Invalid DeepL API key or version"),
        (_, 456) if deepl => return Ok(Answer::Quota),
        ("kagi", 401) => return Err(NO_KAGI),
        _ => return Err(FAILED),
    }
    let mut data = vec![];
    while let Some(chunk) = response.chunk().await.map_err(|_| FAILED)? {
        if data.len() + chunk.len() > 256 * 1024 {
            return Err(INVALID);
        }
        data.extend_from_slice(&chunk);
    }
    read(service, &data).map(Answer::Text)
}

/// `sent`: one's own message, before it goes out. Without a key for DeepL, or with nothing left of what it allows, Google does it, as in Vencord.
pub async fn translate(app: &App, sent: bool, text: &str) -> Result<Translation> {
    static TOLD: AtomicBool = AtomicBool::new(false);
    let s = app.s();
    let (from, to) = if sent { (&*s.sent_input, &*s.sent_output) } else { (&*s.received_input, &*s.received_output) };
    let mut service = s.translate_service.as_str();
    if service.starts_with("deepl") && s.deepl_api_key.trim().is_empty() {
        pop::send(app, Show::Sorry(NO_KEY.into()));
        let mut now = app.settings.write().unwrap_or_else(|e| e.into_inner());
        now.set_text("translate_service", "google");
        now.save();
        service = "google";
    }
    if service == s.translate_service {
        if let Answer::Text(t) = ask(&s, service, (from, to), text).await? {
            return Ok(t);
        }
        if !TOLD.swap(true, Ordering::Relaxed) {
            pop::send(app, Show::Sorry(QUOTA.into()))
        }
    }
    match ask(&s, "google", (for_google(from), for_google(to)), text).await? {
        Answer::Text(t) => Ok(t),
        Answer::Quota => Err(FAILED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> Settings {
        Settings { deepl_api_key: "example".into(), kagi_session: "example".into(), ..Default::default() }
    }

    #[test]
    fn language_defaults_exist_and_detection_is_input_only() {
        for provider in ["google", "deepl", "deepl-pro", "kagi"] {
            let languages = languages(provider);
            let (from, to) = defaults(provider);
            assert_eq!(languages[0], (from, "Detect language"));
            assert!(languages[1..].iter().any(|(code, _)| *code == to));
        }
        // What DeepL calls differently has one of Google's to fall back to; the rest stays as it is, like in Vencord.
        for (code, name) in languages("deepl").iter().filter(|l| for_google(l.0) != l.0) {
            assert!(languages("google").iter().any(|g| g.0 == for_google(code)), "{code} {name}")
        }
    }

    #[test]
    fn google_is_asked_like_vencord_asks() {
        let text = "a&b + \u{3042}";
        let r = request(&Client::new(), &keys(), "google", ("en", "ja"), text).unwrap();
        assert_eq!((r.method().as_str(), r.url().host_str(), r.url().path()), ("GET", Some("translate-pa.googleapis.com"), "/v1/translate"));
        let asked: Vec<(String, String)> = r.url().query_pairs().map(|(k, v)| (k.into(), v.into())).collect();
        let is = |n: usize, k: &str, v: &str| asked[n] == (k.into(), v.into());
        assert!(is(0, "params.client", "gtx") && is(1, "dataTypes", "TRANSLATION") && asked[2].0 == "key" && asked.len() == 6);
        assert!(is(3, "query.sourceLanguage", "en") && is(4, "query.targetLanguage", "ja") && is(5, "query.text", text));
        assert!(!r.headers().contains_key(AUTHORIZATION) && !r.headers().contains_key(COOKIE));
    }

    #[test]
    fn provider_credentials_are_sent_only_to_their_service() {
        let http = Client::new();
        let mut s = keys();
        let body = |r: &Request| serde_json::from_slice::<Value>(r.body().unwrap().as_bytes().unwrap()).unwrap();
        let r = request(&http, &s, "kagi", ("auto", "en"), "a").unwrap();
        assert_eq!(r.url().host_str(), Some("translate.kagi.com"));
        assert_eq!(body(&r), json!({"text":"a", "from":"auto", "to":"en", "model":"standard"}));
        assert!(r.headers()[COOKIE].is_sensitive() && !r.headers().contains_key(AUTHORIZATION));
        for (service, host) in [("deepl", "api-free.deepl.com"), ("deepl-pro", "api.deepl.com")] {
            let r = request(&http, &s, service, ("", "en-us"), "a").unwrap();
            assert_eq!(r.url().host_str(), Some(host));
            assert_eq!(body(&r), json!({"text":["a"],"target_lang":"en-us"}));
            assert!(r.headers()[AUTHORIZATION].is_sensitive() && !r.headers().contains_key(COOKIE));
        }
        assert_eq!(body(&request(&http, &s, "deepl", ("pt-br", "fr"), "a").unwrap())["source_lang"], "pt");
        (s.kagi_session, s.deepl_api_key) = ("a;b".into(), String::new());
        for service in ["kagi", "deepl", "deepl-pro"] {
            assert!(request(&http, &s, service, ("auto", "en"), "a").is_err())
        }
    }

    #[test]
    fn answers_of_each_service() {
        let of = |service, data: &str| read(service, data.as_bytes()).map(|t| (t.text, t.source));
        let is = |text: &str, source: &str| Ok((text.to_string(), source.to_string()));
        assert_eq!(of("google", r#"{"translation":"a b\n","sourceLanguage":"de"}"#), is("a b\n", "German"));
        assert_eq!(of("google", r#"{"translation":"a","sourceLanguage":"xx"}"#), is("a", "xx"));
        assert_eq!(of("deepl", r#"{"translations":[{"text":"b","detected_source_language":"JA"}]}"#), is("b", "Japanese"));
        assert_eq!(of("kagi", r#"{"detected_language":{"label":"French"},"translation":"c"}"#), is("c", "French"));
        for (service, data) in
            [("google", r#"{"translation":"a"}"#), ("google", "[]"), ("deepl-pro", r#"{"translations":[]}"#), ("kagi", r#"{"translation":"x"}"#)]
        {
            assert!(of(service, data).is_err())
        }
    }
}
