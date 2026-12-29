//! VolumeBooster: user volumes above 200%, up to that times the multiplier.
//!
//! What Discord keeps is loudness, not percent: they are the same at 200, but 400% is 794.
//! Discord syncs these volumes to the account. Boosted ones stay on this PC: Discord's servers are told
//! 200%, the most its own slider allows, and what comes back is turned into the boosted value again.
//! Both are the same length, so the settings (a protobuf) are changed in place and never re-encoded.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use std::collections::BTreeMap;

pub const NORMAL_MAX: f32 = 200.;
/// `PreloadedUserSettings.audio_context_settings`
const AUDIO: u64 = 16;

/// "user/<id>" or "stream/<id>" -> volume
pub type Boosts = BTreeMap<String, f32>;

fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0;
    for s in (0..64).step_by(7) {
        let x = *b.get(*at)?;
        *at += 1;
        v |= ((x & 127) as u64) << s;
        if x < 128 {
            return Some(v);
        }
    }
    None
}
/// (field number, wire type, value range) of each field in `b[from..to]`.
pub fn fields(b: &[u8], from: usize, to: usize) -> Option<Vec<(u64, u64, usize, usize)>> {
    let (mut at, mut out) = (from, vec![]);
    while at < to {
        let k = varint(b, &mut at)?;
        let n = match k & 7 {
            0 => {
                let s = at;
                varint(b, &mut at)?;
                let n = at - s;
                at = s;
                n
            }
            1 => 8,
            5 => 4,
            2 => varint(b, &mut at)? as usize,
            _ => return None,
        };
        if at.checked_add(n)? > to {
            return None;
        }
        out.push((k >> 3, k & 7, at, at + n));
        at += n;
    }
    Some(out)
}
/// Where every per-user and per-stream volume is.
fn volumes(b: &[u8]) -> Option<Vec<(String, usize)>> {
    let mut out = vec![];
    for (_, _, a, z) in fields(b, 0, b.len())?.into_iter().filter(|f| f.0 == AUDIO && f.1 == 2) {
        for (ctx, _, a, z) in fields(b, a, z)?.into_iter().filter(|f| f.0 <= 2 && f.1 == 2) {
            let e = fields(b, a, z)?;
            let id = e.iter().find(|f| f.0 == 1 && f.1 == 1).map(|f| u64::from_le_bytes(b[f.2..f.3].try_into().unwrap()));
            let (Some(id), Some(v)) = (id, e.iter().find(|f| f.0 == 2 && f.1 == 2)) else { continue };
            if let Some(f) = fields(b, v.2, v.3)?.iter().find(|f| f.0 == 2 && f.1 == 5) {
                out.push((format!("{}/{id}", if ctx == 1 { "user" } else { "stream" }), f.2))
            }
        }
    }
    Some(out)
}
fn edit(proto: &mut Value, mut f: impl FnMut(&str, f32) -> f32) -> bool {
    let Some(mut b) = proto.as_str().and_then(|s| STANDARD.decode(s).ok()) else { return false };
    let mut changed = false;
    for (k, at) in volumes(&b).unwrap_or_default() {
        let old = f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let new = f(&k, old);
        if new != old {
            b[at..at + 4].copy_from_slice(&new.to_le_bytes());
            changed = true
        }
    }
    if changed {
        *proto = STANDARD.encode(b).into()
    }
    changed
}

/// Settings on their way to Discord. Returns whether they were changed; `boosts` is updated. The slider is what limits them.
pub fn outgoing(proto: &mut Value, boosts: &mut Boosts) -> bool {
    edit(proto, |k, v| {
        if v > NORMAL_MAX {
            boosts.insert(k.into(), v);
            NORMAL_MAX
        } else {
            boosts.remove(k);
            v
        }
    })
}
/// Settings coming from Discord. A volume set lower on another device wins over the boost.
pub fn incoming(proto: &mut Value, boosts: &Boosts) {
    edit(proto, |k, v| if v == NORMAL_MAX { boosts.get(k).copied().unwrap_or(v) } else { v });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn len(f: u64, b: &[u8]) -> Vec<u8> {
        let mut o = vec![];
        let mut v = f << 3 | 2;
        while v > 127 {
            o.push(v as u8 | 128);
            v >>= 7
        }
        o.push(v as u8);
        o.push(b.len() as u8);
        o.extend(b);
        o
    }
    fn proto(v: f32) -> Value {
        let setting = [&[8u8, 1, 0x15][..], &v.to_le_bytes(), &[0x19, 1, 2, 3, 4, 5, 6, 7, 8]].concat();
        let entry = [&[9u8][..], &77u64.to_le_bytes(), &len(2, &setting)].concat();
        STANDARD.encode([len(1, &[8, 5]), len(AUDIO, &len(1, &entry)), len(20, b"hi")].concat()).into()
    }
    #[test]
    fn boosts_stay_here_and_come_back() {
        let (mut p, mut b) = (proto(794.), Boosts::new());
        assert!(outgoing(&mut p, &mut b));
        assert_eq!((&p, b.get("user/77")), (&proto(200.), Some(&794.)));
        incoming(&mut p, &b);
        assert_eq!(p, proto(794.));
        let mut lower = proto(80.);
        incoming(&mut lower, &b);
        assert_eq!(lower, proto(80.));
        assert!(!outgoing(&mut lower, &mut b) && b.is_empty());
    }
    #[test]
    fn anything_else_is_untouched() {
        for s in ["", "AAAA", "//////8=", "not base64!"] {
            let mut v = Value::from(s);
            assert!(!outgoing(&mut v, &mut Boosts::new()));
            assert_eq!(v, s)
        }
    }
}
