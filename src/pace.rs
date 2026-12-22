//! What cutecord asks Discord itself: one request at a time with a pause after each, not before Discord says so when
//! that was too fast, and nothing for a while once it refuses the account.
use axum::http::{header, HeaderMap, StatusCode};
use serde_json::Value;
use std::{sync::Mutex, time::Duration};
use tokio::time::Instant;

/// Like the pause in Vencord's queues.
const GAP: Duration = Duration::from_millis(300);
/// Longer than this isn't worth waiting for: whoever asked goes without.
const PATIENCE: Duration = Duration::from_secs(10);
const REFUSED: Duration = Duration::from_secs(15 * 60);

/// The client's headers that are the same for all its requests. The others belong to one request (captchas, 2FA codes).
const SAME: [&str; 11] = ["authorization", "user-agent", "accept", "accept-language", "origin", "referer", "x-super-properties", "x-discord-locale", "x-discord-timezone", "x-debug-options", "x-installation-id"];
pub fn own_headers(h: &HeaderMap) -> HeaderMap { h.iter().filter(|(k, _)| SAME.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect() }

#[derive(Default)]
pub struct Pace {
    /// When the next request may go out. Held during one, so there's only ever one.
    next: tokio::sync::Mutex<Option<Instant>>,
    /// The session Discord refused, and until when it's left alone.
    refused: Mutex<Option<(header::HeaderValue, Instant)>>,
}

/// How long to wait after an answer, in seconds.
fn wait(code: StatusCode, h: &HeaderMap, body: &Value) -> Duration {
    let num = |k: &str| h.get(k).and_then(|v| v.to_str().ok()?.trim().parse::<f64>().ok());
    let s = if code == StatusCode::TOO_MANY_REQUESTS { body["retry_after"].as_f64().or(num("retry-after")).unwrap_or(5.) }
        else if num("x-ratelimit-remaining") == Some(0.) { num("x-ratelimit-reset-after").unwrap_or(0.) } else { 0. };
    // At most an hour, also for nonsense.
    GAP.max(Duration::try_from_secs_f64(s.min(3600.)).unwrap_or(GAP))
}
/// The session is over, or the account has to be verified first (40002): more requests would only make it worse.
fn refuses(code: StatusCode, body: &Value) -> bool { code == StatusCode::UNAUTHORIZED || code == StatusCode::FORBIDDEN && body["code"] == 40002 }

impl Pace {
    /// Sends a request with these headers when it's its turn. `None`: it didn't go out, or nothing came back.
    pub async fn send(&self, auth: HeaderMap, make: impl Fn() -> reqwest::RequestBuilder) -> Option<(StatusCode, Value)> {
        let who = auth.get(header::AUTHORIZATION)?.clone();
        // A second time only when the first was too early.
        for again in [true, false] {
            let mut next = self.next.lock().await;
            if self.refused.lock().unwrap().as_ref().is_some_and(|(w, t)| *w == who && Instant::now() < *t) { return None }
            if let Some(t) = *next {
                if t.saturating_duration_since(Instant::now()) > PATIENCE { return None }
                tokio::time::sleep_until(t).await;
            }
            // Also if this is given up on halfway.
            *next = Some(Instant::now() + GAP);
            let r = make().headers(auth.clone()).send().await;
            *next = Some(Instant::now() + GAP);
            let r = r.map_err(|e| eprintln!("a request of cutecord's failed: {}", e.without_url())).ok()?;
            let (code, h) = (r.status(), r.headers().clone());
            let body = r.bytes().await.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
            *next = Some(Instant::now() + wait(code, &h, &body));
            if refuses(code, &body) {
                eprintln!("Discord refuses this account's requests ({code}); cutecord makes none for 15 minutes");
                *self.refused.lock().unwrap() = Some((who, Instant::now() + REFUSED));
                return None;
            }
            if code != StatusCode::TOO_MANY_REQUESTS { return Some((code, body)) }
            eprintln!("Discord asked cutecord to slow down");
            if !again { break }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{response::IntoResponse, Router};
    use serde_json::json;
    use std::sync::{atomic::{AtomicUsize, Ordering::SeqCst}, Arc};

    /// A stand-in for Discord: `answer` gets how many requests came before. Also: how many came, and the most at once.
    async fn server(answer: fn(usize) -> (u16, Value)) -> (String, Arc<[AtomicUsize; 3]>) {
        let seen: Arc<[AtomicUsize; 3]> = Default::default();
        let s = seen.clone();
        let app = Router::new().fallback(move || { let s = s.clone(); async move {
            s[1].fetch_max(s[2].fetch_add(1, SeqCst) + 1, SeqCst);
            tokio::time::sleep(Duration::from_millis(20)).await;
            s[2].fetch_sub(1, SeqCst);
            let (c, v) = answer(s[0].fetch_add(1, SeqCst));
            (StatusCode::from_u16(c).unwrap(), v.to_string()).into_response()
        } });
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (at, seen)
    }
    fn auth(t: &'static str) -> HeaderMap { HeaderMap::from_iter([(header::AUTHORIZATION, header::HeaderValue::from_static(t))]) }

    #[tokio::test]
    async fn one_at_a_time_and_never_quickly() {
        let (at, seen) = server(|_| (200, json!({}))).await;
        let (p, c, t) = (Pace::default(), reqwest::Client::new(), Instant::now());
        let all = futures_util::future::join_all((0..4).map(|_| p.send(auth("a"), || c.get(&at)))).await;
        assert!(all.iter().all(|r| r.as_ref().is_some_and(|r| r.0 == 200)));
        assert_eq!((seen[0].load(SeqCst), seen[1].load(SeqCst)), (4, 1));
        assert!(t.elapsed() >= GAP * 3);
        // Nobody is logged in.
        assert!(p.send(HeaderMap::new(), || c.get(&at)).await.is_none() && seen[0].load(SeqCst) == 4);
    }
    #[tokio::test]
    async fn too_fast_is_tried_once_more_and_later() {
        let (at, seen) = server(|n| if n == 0 { (429, json!({ "retry_after": 0.6 })) } else { (200, json!({ "id": "1" })) }).await;
        let (p, c, t) = (Pace::default(), reqwest::Client::new(), Instant::now());
        assert_eq!(p.send(auth("a"), || c.get(&at)).await.unwrap().1["id"], "1");
        assert!(t.elapsed() >= Duration::from_millis(600) && seen[0].load(SeqCst) == 2);
        // Too long to wait for, also for those after it.
        let (at, seen) = server(|_| (429, json!({ "retry_after": 60 }))).await;
        let p = Pace::default();
        for _ in 0..3 { assert!(p.send(auth("a"), || c.get(&at)).await.is_none()) }
        assert_eq!(seen[0].load(SeqCst), 1);
    }
    #[tokio::test]
    async fn a_refused_account_is_left_alone() {
        for answer in [(|_| (401, json!({}))) as fn(usize) -> (u16, Value), |_| (403, json!({ "code": 40002 }))] {
            let (at, seen) = server(answer).await;
            let (p, c) = (Pace::default(), reqwest::Client::new());
            for _ in 0..3 { assert!(p.send(auth("a"), || c.get(&at)).await.is_none()) }
            assert_eq!(seen[0].load(SeqCst), 1);
            // Another one isn't.
            p.send(auth("b"), || c.get(&at)).await;
            assert_eq!(seen[0].load(SeqCst), 2);
        }
        // Only something it may not see.
        assert!(!refuses(StatusCode::FORBIDDEN, &json!({ "code": 50001 })) && !refuses(StatusCode::NOT_FOUND, &Value::Null));
    }
    #[test]
    fn waits_as_long_as_discord_says() {
        let h = |l: &[(&'static str, &'static str)]| l.iter().map(|(k, v)| (header::HeaderName::from_static(k), header::HeaderValue::from_static(v))).collect::<HeaderMap>();
        let ok = |l: &[(&'static str, &'static str)]| wait(StatusCode::OK, &h(l), &Value::Null);
        assert_eq!([ok(&[]), ok(&[("x-ratelimit-remaining", "1"), ("x-ratelimit-reset-after", "9")]), ok(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset-after", "2.5")])], [GAP, GAP, Duration::from_millis(2500)]);
        let slow = |l: &[(&'static str, &'static str)], b: Value| wait(StatusCode::TOO_MANY_REQUESTS, &h(l), &b).as_secs_f64();
        assert_eq!([slow(&[], json!({ "retry_after": 1.5 })), slow(&[("retry-after", "7")], Value::Null), slow(&[], Value::Null), slow(&[], json!({ "retry_after": 1e300 })), slow(&[], json!({ "retry_after": -1 }))], [1.5, 7., 5., 3600., 0.3]);
    }
    #[test]
    fn only_what_every_request_has_is_used_again() {
        let l = [("authorization", "t"), ("x-installation-id", "i"), ("origin", "o"), ("cookie", "c"), ("content-type", "j"), ("x-captcha-key", "k"), ("x-discord-mfa-authorization", "m"), ("x-context-properties", "p")];
        let h: HeaderMap = l.iter().map(|(k, v)| (header::HeaderName::from_static(k), header::HeaderValue::from_static(v))).collect();
        assert_eq!(own_headers(&h).keys().map(|k| k.as_str()).collect::<Vec<_>>(), ["authorization", "x-installation-id", "origin"]);
    }
}
