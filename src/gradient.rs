//! FakeNitro: Discord's gradient themes, for accounts that can't have them.
//!
//! In Vencord, choosing one stays between it and the client, and settings from Discord get it back. The same here: the
//! settings the client sends go to Discord without the gradient, and what comes back has it again.
use crate::volume::fields;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `PreloadedUserSettings.appearance`, in it `theme` and `client_theme_settings`, and in that `background_gradient_preset_id`.
const APPEARANCE: u64 = 13;
const THEME: u64 = 1;
const CLIENT: u64 = 3;
const PRESET: u64 = 2;

/// Which gradient, and whether it goes with the light or the dark theme.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Gradient {
    pub preset: u32,
    pub theme: u32,
}

fn varint(mut v: u64) -> Vec<u8> {
    let mut o = vec![];
    while v > 127 {
        o.push(v as u8 | 128);
        v >>= 7
    }
    o.push(v as u8);
    o
}
fn number(b: &[u8]) -> u32 {
    b.iter().enumerate().take(5).fold(0u64, |v, (i, x)| v | ((x & 127) as u64) << (7 * i)) as u32
}
/// A field with bytes in it, and one with a number.
fn message(n: u64, b: &[u8]) -> Vec<u8> {
    [varint(n << 3 | 2), varint(b.len() as u64), b.to_vec()].concat()
}
fn count(n: u64, v: u32) -> Vec<u8> {
    [varint(n << 3), varint(v.into())].concat()
}
/// What a message has in a field. The parts of one that's there more than once belong together.
fn get(b: &[u8], n: u64, kind: u64) -> Option<Option<Vec<u8>>> {
    let all: Vec<&[u8]> = fields(b, 0, b.len())?.into_iter().filter(|f| (f.0, f.1) == (n, kind)).map(|f| &b[f.2..f.3]).collect();
    Some((!all.is_empty()).then(|| if kind == 0 { all[all.len() - 1].to_vec() } else { all.concat() }))
}
/// The message with another field in place of one, or without it.
fn with(b: &[u8], n: u64, new: &[u8]) -> Option<Vec<u8>> {
    let (mut out, mut from) = (vec![], 0);
    for f in fields(b, 0, b.len())? {
        if f.0 != n {
            out.extend(&b[from..f.3])
        }
        from = f.3;
    }
    out.extend(new);
    Some(out)
}
fn edit(proto: &mut Value, f: impl FnOnce(&[u8]) -> Option<Vec<u8>>) {
    let Some(b) = proto.as_str().and_then(|s| STANDARD.decode(s).ok()) else { return };
    if let Some(n) = f(&b).filter(|n| *n != b) {
        *proto = STANDARD.encode(n).into()
    }
}

/// Settings on their way to Discord. `kept` is the gradient from now on.
pub fn outgoing(proto: &mut Value, kept: &mut Option<Gradient>) {
    edit(proto, |b| {
        let look = get(b, APPEARANCE, 2)??;
        let client = get(&look, CLIENT, 2)?.unwrap_or_default();
        let Some(preset) = get(&client, PRESET, 2)? else {
            *kept = None;
            return None;
        };
        let theme = get(&look, THEME, 0)?.map_or(0, |t| number(&t));
        let preset = get(&preset, 1, 0)?.map_or(0, |p| number(&p));
        let client = with(&client, PRESET, &[])?;
        let out = with(b, APPEARANCE, &message(APPEARANCE, &with(&look, CLIENT, &if client.is_empty() { vec![] } else { message(CLIENT, &client) })?))?;
        *kept = Some(Gradient { preset, theme });
        Some(out)
    });
}
/// Settings coming from Discord. `all`: these are all of them, not only what changed.
pub fn incoming(proto: &mut Value, kept: Option<Gradient>, all: bool) {
    let Some(g) = kept else { return };
    edit(proto, |b| {
        let look = get(b, APPEARANCE, 2)?.or(all.then(Vec::new))?;
        let preset = message(PRESET, &if g.preset == 0 { vec![] } else { count(1, g.preset) });
        let client = with(&get(&look, CLIENT, 2)?.unwrap_or_default(), PRESET, &preset)?;
        let look = with(&with(&look, THEME, &if g.theme == 0 { vec![] } else { count(THEME, g.theme) })?, CLIENT, &message(CLIENT, &client))?;
        with(b, APPEARANCE, &message(APPEARANCE, &look))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn proto(look: Option<&[u8]>) -> Value {
        STANDARD.encode([message(1, &[8, 5]), message(20, b"hi"), look.map_or(vec![], |l| message(APPEARANCE, l))].concat()).into()
    }
    #[test]
    fn a_gradient_stays_here_and_comes_back() {
        // Light, for developers, with a gradient.
        let look = |client: &[u8]| [&[0x10u8, 1, 8, 2][..], client].concat();
        let chosen = proto(Some(&look(&[0x1a, 5, 0x12, 3, 8, 0xac, 2])));
        let (mut p, mut g) = (chosen.clone(), None);
        outgoing(&mut p, &mut g);
        assert_eq!((&p, g), (&proto(Some(&look(&[]))), Some(Gradient { preset: 300, theme: 2 })));
        // Discord says something else about the theme, or nothing.
        let back = proto(Some(&[0x10, 1, 8, 2, 0x1a, 5, 0x12, 3, 8, 0xac, 2]));
        for l in [&[0x10u8, 1, 8, 2][..], &[0x10, 1, 8, 1], &[0x10, 1]] {
            let mut p = proto(Some(l));
            incoming(&mut p, g, false);
            assert_eq!(p, back)
        }
        for (all, want) in [(false, proto(None)), (true, proto(Some(&[8, 2, 0x1a, 5, 0x12, 3, 8, 0xac, 2])))] {
            let mut p = proto(None);
            incoming(&mut p, g, all);
            assert_eq!(p, want)
        }
        // What else is in there stays, like colours of one's own.
        let mut p = proto(Some(&[0x1a, 4, 0x22, 2, 0x20, 1]));
        incoming(&mut p, g, false);
        assert_eq!(p, proto(Some(&[8, 2, 0x1a, 9, 0x22, 2, 0x20, 1, 0x12, 3, 8, 0xac, 2])));
        // The first one is number 0, which is as good as nothing in a protobuf.
        let (mut p, mut g) = (proto(Some(&[0x1a, 2, 0x12, 0])), None);
        outgoing(&mut p, &mut g);
        assert_eq!((&p, g), (&proto(Some(&[])), Some(Gradient { preset: 0, theme: 0 })));
        incoming(&mut p, g, false);
        assert_eq!(p, proto(Some(&[0x1a, 2, 0x12, 0])));
    }
    #[test]
    fn everything_else_goes_through() {
        let old = Some(Gradient { preset: 3, theme: 1 });
        // Another part of the settings, then a theme without a gradient, and one of one's own.
        for (look, kept) in [(None, old), (Some(&[8u8, 1][..]), None), (Some(&[0x1a, 4, 0x22, 2, 0x20, 1]), None)] {
            let (mut p, mut g) = (proto(look), old);
            outgoing(&mut p, &mut g);
            assert_eq!((p, g), (proto(look), kept));
        }
        for s in ["", "AAAA", "//////8=", "not base64!"] {
            let (mut v, mut g) = (Value::from(s), old);
            outgoing(&mut v, &mut g);
            incoming(&mut v, g, false);
            assert_eq!((v, g), (s.into(), old))
        }
        let mut p = proto(Some(&[8, 1]));
        incoming(&mut p, None, true);
        assert_eq!(p, proto(Some(&[8, 1])));
    }
}
