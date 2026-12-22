//! What cutecord asks Discord itself: one request at a time with a pause after each, not before Discord says so when
//! that was too fast, and nothing for a while once it refuses the account.
use serde_json::Value;
use std::{future::Future, sync::Mutex, time::Duration};
use tokio::time::Instant;

/// Like the pause in Vencord's queues.
const GAP: Duration = Duration::from_millis(300);
/// Longer than this isn't worth waiting for: whoever asked goes without.
const PATIENCE: Duration = Duration::from_secs(10);
const REFUSED: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub struct Pace {
    /// When the next request may go out. Held during one, so there's only ever one.
    next: tokio::sync::Mutex<Option<Instant>>,
    /// The account Discord refused, and until when it's left alone.
    refused: Mutex<Option<(String, Instant)>>,
}

/// How long to wait after an answer.
fn wait(code: u16, body: &Value) -> Duration {
    let s = if code == 429 { body["retry_after"].as_f64().unwrap_or(5.) } else { 0. };
    // At most an hour, also for nonsense.
    GAP.max(Duration::try_from_secs_f64(s.min(3600.)).unwrap_or(GAP))
}
/// The session is over, or the account has to be verified first (40002): more requests would only make it worse.
fn refuses(code: u16, body: &Value) -> bool { code == 401 || code == 403 && body["code"] == 40002 }

impl Pace {
    /// Makes a request for this account when it's its turn. `None`: it didn't go out, or nothing came back.
    pub async fn send<F: Future<Output = Option<(u16, Value)>>>(&self, who: &str, make: impl Fn() -> F) -> Option<(u16, Value)> {
        // Nobody is logged in.
        if who.is_empty() { return None }
        // A second time only when the first was too early.
        for again in [true, false] {
            let mut next = self.next.lock().await;
            if self.refused.lock().unwrap().as_ref().is_some_and(|(w, t)| w == who && Instant::now() < *t) { return None }
            if let Some(t) = *next {
                if t.saturating_duration_since(Instant::now()) > PATIENCE { return None }
                tokio::time::sleep_until(t).await;
            }
            // Also if this is given up on halfway.
            *next = Some(Instant::now() + GAP);
            let r = make().await;
            *next = Some(Instant::now() + GAP);
            let (code, body) = r?;
            *next = Some(Instant::now() + wait(code, &body));
            if refuses(code, &body) {
                eprintln!("Discord refuses this account's requests ({code}); cutecord makes none for 15 minutes");
                *self.refused.lock().unwrap() = Some((who.into(), Instant::now() + REFUSED));
                return None;
            }
            if code != 429 { return Some((code, body)) }
            eprintln!("Discord asked cutecord to slow down");
            if !again { break }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    /// A stand-in for Discord: `answer` gets how many requests came before.
    struct Server { seen: Cell<usize>, now: Cell<usize>, answer: fn(usize) -> (u16, Value) }
    impl Server {
        fn new(answer: fn(usize) -> (u16, Value)) -> Self { Self { seen: Cell::new(0), now: Cell::new(0), answer } }
        async fn ask(&self) -> Option<(u16, Value)> {
            let n = self.seen.replace(self.seen.get() + 1);
            assert_eq!(self.now.replace(1), 0, "two at once");
            tokio::time::sleep(Duration::from_millis(20)).await;
            self.now.set(0);
            Some((self.answer)(n))
        }
    }

    #[tokio::test]
    async fn one_at_a_time_and_never_quickly() {
        let (s, p, t) = (Server::new(|_| (200, json!({}))), Pace::default(), Instant::now());
        let all = futures_util::future::join_all((0..4).map(|_| p.send("a", || s.ask()))).await;
        assert!(all.iter().all(|r| r.as_ref().is_some_and(|r| r.0 == 200)) && s.seen.get() == 4);
        assert!(t.elapsed() >= GAP * 3);
        // Nobody is logged in.
        assert!(p.send("", || s.ask()).await.is_none() && s.seen.get() == 4);
    }
    #[tokio::test]
    async fn too_fast_is_tried_once_more_and_later() {
        let (s, p, t) = (Server::new(|n| if n == 0 { (429, json!({ "retry_after": 0.6 })) } else { (200, json!({ "id": "1" })) }), Pace::default(), Instant::now());
        assert_eq!(p.send("a", || s.ask()).await.unwrap().1["id"], "1");
        assert!(t.elapsed() >= Duration::from_millis(600) && s.seen.get() == 2);
        // Too long to wait for, also for those after it.
        let (s, p) = (Server::new(|_| (429, json!({ "retry_after": 60 }))), Pace::default());
        for _ in 0..3 { assert!(p.send("a", || s.ask()).await.is_none()) }
        assert_eq!(s.seen.get(), 1);
    }
    #[tokio::test]
    async fn a_refused_account_is_left_alone() {
        for answer in [(|_| (401, json!({}))) as fn(usize) -> (u16, Value), |_| (403, json!({ "code": 40002 }))] {
            let (s, p) = (Server::new(answer), Pace::default());
            for _ in 0..3 { assert!(p.send("a", || s.ask()).await.is_none()) }
            assert_eq!(s.seen.get(), 1);
            // Another one isn't.
            p.send("b", || s.ask()).await;
            assert_eq!(s.seen.get(), 2);
        }
        // Only something it may not see.
        assert!(!refuses(403, &json!({ "code": 50001 })) && !refuses(404, &Value::Null));
    }
    #[test]
    fn waits_as_long_as_discord_says() {
        assert_eq!(wait(200, &json!({ "retry_after": 9 })), GAP);
        assert_eq!([json!({ "retry_after": 1.5 }), Value::Null, json!({ "retry_after": 1e300 }), json!({ "retry_after": -1 })].map(|b| wait(429, &b).as_secs_f64()), [1.5, 5., 3600., 0.3]);
    }
}
