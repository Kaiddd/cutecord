//! PhoenixAccess: the native client only opens for accounts in Discord's rollout. The rollout is an
//! experiment assignment in READY, so accounts without one get it here, on this PC only. Accounts that
//! already have it are never touched.
//!
//! `apex_experiments` = `{"assignments": {"1": {<user id>: {"evaluation_id", "assignments": [row]}}, "2": <servers>}}`
//! with `row` = `[murmur3(name), variant, flags, revision, tracked variant, config]`.
use serde_json::{json, Value};

/// Used if the names can't be read from the installed client.
pub const KNOWN: &[&str] = &["2026-11-phoenix-rollout", "2026-11-phoenix-app-access", "2026-12-phoenix-rollout-desktop", "2026-12-phoenix-app-access-desktop"];

/// MurmurHash3 x86 32-bit, seed 0: how Discord identifies experiments.
fn hash(name: &str) -> u32 {
    let mix = |k: u32| k.wrapping_mul(0xcc9e_2d51).rotate_left(15).wrapping_mul(0x1b87_3593);
    let mut h = 0u32;
    let chunks = name.as_bytes().chunks_exact(4);
    let tail = chunks.remainder().iter().rev().fold(0u32, |a, b| a << 8 | *b as u32);
    for c in chunks {
        h = (h ^ mix(u32::from_le_bytes(c.try_into().unwrap()))).rotate_left(13).wrapping_mul(5).wrapping_add(0xe654_6b64)
    }
    h ^= mix(tail);
    h ^= name.len() as u32;
    h = (h ^ h >> 16).wrapping_mul(0x85eb_ca6b);
    h = (h ^ h >> 13).wrapping_mul(0xc2b2_ae35);
    h ^ h >> 16
}

/// Adds experiments that belong together to READY if this account has none of them. Returns whether it did.
pub fn grant(ready: &mut Value, me: &str, names: &[String]) -> bool {
    let ids: Vec<u64> = names.iter().map(|n| hash(n) as u64).collect();
    let ours = |r: &Value| r[0].as_u64().is_some_and(|h| ids.contains(&h));
    let Some(d) = ready.as_object_mut() else { return false };
    let apex = d.entry("apex_experiments").or_insert(Value::Null);
    if apex.is_null() {
        *apex = json!({ "assignments": {} })
    }
    // Anything that doesn't look as expected is left exactly as Discord sent it.
    let Some(users) = apex.get_mut("assignments").and_then(Value::as_object_mut).map(|a| a.entry("1").or_insert_with(|| json!({}))) else { return false };
    if !users.is_object() {
        return false;
    }
    let unit = &mut users[me];
    if unit.is_null() {
        *unit = json!({ "evaluation_id": "", "assignments": [] })
    }
    let Some(rows) = unit.get_mut("assignments").and_then(Value::as_array_mut) else { return false };
    if me.is_empty() || rows.iter().any(|r| ours(r) && r[1].as_i64().unwrap_or(0) > 0) {
        return false;
    }
    rows.retain(|r| !ours(r));
    rows.extend(ids.iter().map(|h| json!([h, 1, 0, 1, 1, null])));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names() -> Vec<String> {
        KNOWN.iter().map(|n| n.to_string()).collect()
    }
    #[test]
    fn hashes_match_the_client() {
        assert_eq!(KNOWN.iter().map(|n| hash(n)).collect::<Vec<_>>(), [0x6494_4111, 0x1a0f_14d5, 0x3397_9dda, 0xdf53_fb00]);
    }
    #[test]
    fn supported_accounts_are_untouched() {
        let mut d = json!({ "apex_experiments": { "assignments": { "1": { "5": { "evaluation_id": "e", "assignments": [[7, 1, 0, 1, 1, null], [0x6494_4111u32, 2, 0, 3, 2, null]] } }, "2": {} } } });
        let before = d.clone();
        assert!(!grant(&mut d, "5", &names()));
        assert_eq!(d, before);
    }
    #[test]
    fn others_get_it_once_and_keep_their_experiments() {
        let mut d = json!({ "apex_experiments": { "assignments": { "1": { "5": { "evaluation_id": "e", "assignments": [[7, 1, 0, 1, 1, null], [0x6494_4111u32, 0, 0, 3, 0, null]] } } } } });
        assert!(grant(&mut d, "5", &names()));
        let rows = d["apex_experiments"]["assignments"]["1"]["5"]["assignments"].as_array().unwrap().clone();
        assert_eq!((rows.len(), &rows[0][0]), (5, &json!(7)));
        assert!(!grant(&mut d, "5", &names()));
        let mut none = json!({});
        assert!(grant(&mut none, "5", &names()));
    }
    #[test]
    fn unknown_formats_are_left_alone() {
        for v in [json!([1, 2]), json!("x"), json!({ "assignments": [1] }), json!({ "assignments": { "1": { "5": 3 } } })] {
            let mut d = json!({ "apex_experiments": v });
            let before = d.clone();
            assert!(!grant(&mut d, "5", &names()));
            assert_eq!(d["apex_experiments"]["assignments"]["1"]["5"]["assignments"], before["apex_experiments"]["assignments"]["1"]["5"]["assignments"]);
        }
    }
}
