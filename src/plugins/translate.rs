//! Translate only the message chosen in the menu.
use crate::settings::Settings;
use reqwest::{
    header::{HeaderValue, AUTHORIZATION, CONTENT_TYPE, COOKIE},
    Client, Request,
};
use serde_json::{json, Value};
use std::{sync::OnceLock, time::Duration};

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

#[derive(Clone)]
pub struct Translation {
    pub source: String,
    pub text: String,
}

type Result<T> = std::result::Result<T, &'static str>;
const FAILED: &str = "Failed to translate the message";
const INVALID: &str = "Unexpected answer from the translation provider";
const NO_DEEPL: &str = "DeepL API key is not set";
const NO_KAGI: &str = "Kagi session token is not set";

fn header(prefix: &str, value: &str, missing: &'static str) -> Result<HeaderValue> {
    let value = value.trim();
    if value.is_empty() || value.contains(';') || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(missing);
    }
    let mut h = HeaderValue::from_str(&format!("{prefix}{value}")).map_err(|_| missing)?;
    h.set_sensitive(true);
    Ok(h)
}

fn request(http: &Client, s: &Settings, text: &str) -> Result<Request> {
    if !s.plugins.translate || text.trim().is_empty() {
        return Err("Nothing to translate");
    }
    let service = s.translate_service.as_str();
    let (from, to) = (&s.received_input, &s.received_output);
    let langs = languages(service);
    if !langs.iter().any(|(code, _)| *code == from) || !langs[1..].iter().any(|(code, _)| *code == to) {
        return Err("Select a language");
    }
    let post = |url: &str, data: Value| http.post(url).header(CONTENT_TYPE, "application/json").body(data.to_string());
    let r = match service {
        // Keep the text out of the URL, even for long messages.
        "google" => http
            .post("https://translate.googleapis.com/translate_a/single")
            .query(&[("client", "gtx"), ("dt", "t"), ("sl", from.as_str()), ("tl", to.as_str())])
            .form(&[("q", text)]),
        "deepl" | "deepl-pro" => {
            let url = if service == "deepl" { "https://api-free.deepl.com/v2/translate" } else { "https://api.deepl.com/v2/translate" };
            let mut data = json!({"text":[text], "target_lang":to});
            if !from.is_empty() {
                data["source_lang"] = from.split('-').next().unwrap_or_default().into();
            }
            post(url, data).header(AUTHORIZATION, header("DeepL-Auth-Key ", &s.deepl_api_key, NO_DEEPL)?)
        }
        "kagi" => post("https://translate.kagi.com/api/translate", json!({"text":text,"from":from,"to":to,"model":"standard"}))
            .header(COOKIE, header("kagi_session=", &s.kagi_session, NO_KAGI)?),
        _ => return Err("Unknown translation provider"),
    };
    r.build().map_err(|_| FAILED)
}

fn language(service: &str, source: &str) -> String {
    languages(service).iter().find(|(id, _)| id.eq_ignore_ascii_case(source)).map_or(source, |(_, name)| *name).to_string()
}

fn read(service: &str, data: &[u8]) -> Result<Translation> {
    let v: Value = serde_json::from_slice(data).map_err(|_| INVALID)?;
    let (source, text) = match service {
        "google" => {
            let mut text = String::new();
            for part in v[0].as_array().ok_or(INVALID)? {
                text.push_str(part[0].as_str().ok_or(INVALID)?);
            }
            (language(service, v[2].as_str().ok_or(INVALID)?), text)
        }
        "deepl" | "deepl-pro" => {
            let first = &v["translations"][0];
            (language(service, first["detected_source_language"].as_str().ok_or(INVALID)?), first["text"].as_str().ok_or(INVALID)?.into())
        }
        "kagi" => (v["detected_language"]["label"].as_str().ok_or(INVALID)?.to_string(), v["translation"].as_str().ok_or(INVALID)?.into()),
        _ => return Err(INVALID),
    };
    if source.trim().is_empty() || text.trim().is_empty() {
        return Err(INVALID);
    }
    Ok(Translation { source, text })
}

// Don't expose URLs, user text or provider responses in errors. No fallback sends text to another provider.
pub async fn translate(s: &Settings, text: &str) -> Result<Translation> {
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
    let r = request(&http, s, text)?;
    let mut response = http.execute(r).await.map_err(|_| FAILED)?;
    let service = s.translate_service.as_str();
    match (service, response.status().as_u16()) {
        (_, 200) => {}
        ("deepl" | "deepl-pro", 403) => return Err("Invalid DeepL API key or version"),
        ("deepl" | "deepl-pro", 456) => return Err("DeepL API quota exceeded"),
        ("kagi", 401) => return Err("Invalid or expired Kagi session token"),
        (_, 429) => return Err("Translation rate limit reached. Try again later."),
        _ => return Err(FAILED),
    }
    let mut data = vec![];
    while let Some(chunk) = response.chunk().await.map_err(|_| FAILED)? {
        if data.len() + chunk.len() > 256 * 1024 {
            return Err(INVALID);
        }
        data.extend_from_slice(&chunk);
    }
    read(service, &data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_defaults_exist_and_detection_is_input_only() {
        for provider in ["google", "deepl", "deepl-pro", "kagi"] {
            let languages = languages(provider);
            let (from, to) = defaults(provider);
            assert_eq!(languages[0], (from, "Detect language"));
            assert!(languages[1..].iter().any(|(code, _)| *code == to));
        }
    }

    #[test]
    fn only_enabled_and_configured_requests_can_be_built() {
        let http = Client::new();
        let mut s = Settings::default();
        assert!(request(&http, &s, "a").is_err());
        s.plugins.translate = true;
        assert!(request(&http, &s, " ").is_err());
        s.received_output = "auto".into();
        assert!(request(&http, &s, "a").is_err());
        for service in ["deepl", "deepl-pro", "kagi", "other"] {
            s.translate_service = service.into();
            let (from, to) = defaults(service);
            s.received_input = from.into();
            s.received_output = to.into();
            assert!(request(&http, &s, "a").is_err());
        }
    }

    #[test]
    fn google_keeps_long_messages_in_one_form_body() {
        let http = Client::new();
        let mut s = Settings::default();
        s.plugins.translate = true;
        s.deepl_api_key = "example".into();
        s.kagi_session = "example".into();
        s.received_input = "en".into();
        s.received_output = "ja".into();
        let text = "a&b + あ".repeat(500);
        let r = request(&http, &s, &text).unwrap();
        assert_eq!(r.url().host_str(), Some("translate.googleapis.com"));
        assert_eq!(r.method(), reqwest::Method::POST);
        let params: std::collections::HashMap<_, _> = r.url().query_pairs().collect();
        assert_eq!((params["sl"].as_ref(), params["tl"].as_ref()), ("en", "ja"));
        assert!(!params.contains_key("q"));
        assert_eq!(r.headers()[CONTENT_TYPE], "application/x-www-form-urlencoded");
        let encoded = format!("q={}", "a%26b+%2B+%E3%81%82".repeat(500));
        assert_eq!(r.body().unwrap().as_bytes().unwrap(), encoded.as_bytes());
        assert!(!r.headers().contains_key(AUTHORIZATION) && !r.headers().contains_key(COOKIE));
    }

    #[test]
    fn provider_credentials_are_sent_only_to_their_service() {
        let http = Client::new();
        let mut s = Settings::default();
        s.plugins.translate = true;
        s.deepl_api_key = "example".into();
        s.kagi_session = "example".into();
        let body = |r: &Request| serde_json::from_slice::<Value>(r.body().unwrap().as_bytes().unwrap()).unwrap();
        s.translate_service = "kagi".into();
        let r = request(&http, &s, "a").unwrap();
        assert_eq!(r.url().host_str(), Some("translate.kagi.com"));
        assert_eq!(body(&r), json!({"text":"a", "from":"auto", "to":"en", "model":"standard"}));
        assert!(r.headers()[COOKIE].is_sensitive() && !r.headers().contains_key(AUTHORIZATION));
        s.kagi_session = "a;b".into();
        assert!(request(&http, &s, "a").is_err());

        s.received_input.clear();
        s.received_output = "en-us".into();
        for (service, host) in [("deepl", "api-free.deepl.com"), ("deepl-pro", "api.deepl.com")] {
            s.translate_service = service.into();
            let r = request(&http, &s, "a").unwrap();
            assert_eq!(r.url().host_str(), Some(host));
            assert_eq!(body(&r), json!({"text":["a"],"target_lang":"en-us"}));
            assert!(r.headers()[AUTHORIZATION].is_sensitive() && !r.headers().contains_key(COOKIE));
        }
        s.received_input = "pt-br".into();
        assert_eq!(body(&request(&http, &s, "a").unwrap())["source_lang"], "pt");
    }

    #[test]
    fn translation_preserves_segments_and_rejects_incomplete_replies() {
        let google = read("google", br#"[[["a "],["b\n"]],null,"de"]"#).unwrap();
        assert_eq!((google.text.as_str(), google.source.as_str()), ("a b\n", "German"));
        let deepl = read("deepl", br#"{"translations":[{"text":"b","detected_source_language":"JA"}]}"#).unwrap();
        assert_eq!((deepl.text.as_str(), deepl.source.as_str()), ("b", "Japanese"));
        let kagi = read("kagi", br#"{"detected_language":{"label":"French"},"translation":"c"}"#).unwrap();
        assert_eq!((kagi.text.as_str(), kagi.source.as_str()), ("c", "French"));
        assert!(read("google", br#"[[["a"],[]],null,"de"]"#).is_err());
        assert!(read("deepl-pro", br#"{"translations":[]}"#).is_err());
        assert!(read("kagi", br#"{"translation":"x"}"#).is_err());
    }
}
