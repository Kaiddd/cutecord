//! Room under Discord's context menus, for cutecord's entries.
//!
//! Discord moves a menu that would go over the window's bottom edge up until it fits. Here that edge is
//! higher by what cutecord adds to the menu, as if the entries were Discord's own. cutecord says how much that is
//! for the message under the mouse; other menus stay where Discord puts them.
//! A few of Discord's instructions read the window's height for this: where it puts something next to a point
//! (there are two such functions), and where a menu decides how tall it can be. Each then goes through a copy
//! that subtracts the room.
use crate::{
    launch,
    scan::{Patch, Pe},
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;

const WHAT: &str = "room under menus";

/// An instruction that loads the window's height, alone or as the second half of a size.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
struct Load {
    rva: usize,
    old: Vec<u8>,
    reg: u8,
    second: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct Room {
    loads: Vec<Load>,
}

/// Where the numbers are, on a page that can change: 0, room, 0, 0 (to subtract from a size), then the other room alone.
/// The copies come before.
pub const DATA: usize = 0x1000;

fn numbers((below, least): (f32, f32)) -> Vec<u8> {
    [0., least, 0., 0., below, 0., 0., 0.].map(f32::to_le_bytes).concat()
}
/// `below` is kept free under a menu, and one that's too tall for that scrolls once less than `least` would be.
pub fn tell(pid: u32, at: usize, room: (f32, f32)) {
    if at != 0 {
        launch::poke(pid, at + DATA, &numbers(room))
    }
}

impl Room {
    pub fn changes(&self) -> usize {
        self.loads.len()
    }
    pub fn len(&self) -> usize {
        DATA + 32
    }
    /// The bytes to write at `at`, and the patches, for a Discord loaded at `base`. At first no room is kept.
    pub fn place(&self, base: usize, at: usize) -> Result<(Vec<u8>, Vec<Patch>)> {
        let mut b = vec![];
        let to = |from: usize, to: usize| Ok::<_, anyhow::Error>(i32::try_from(to as i64 - from as i64)?.to_le_bytes());
        let mut out = vec![];
        for l in &self.loads {
            let start = at + b.len();
            b.extend(&l.old);
            // subps reg, [the size] or subss reg, [the height]
            if !l.second {
                b.push(0xf3)
            }
            if l.reg > 7 {
                b.push(0x44)
            }
            b.extend([0x0f, 0x5c, 5 | (l.reg & 7) << 3]);
            let next = at + b.len() + 4;
            b.extend(to(next, at + if l.second { DATA } else { DATA + 16 })?);
            b.push(0xe9);
            let next = at + b.len() + 4;
            b.extend(to(next, base + l.rva + l.old.len())?);
            let mut new = vec![0xe9];
            new.extend(to(base + l.rva + 5, start)?);
            new.resize(l.old.len(), 0x90);
            out.push(Patch { what: WHAT.into(), rva: l.rva, old: l.old.clone(), new });
        }
        if b.len() > DATA {
            bail!("{WHAT}: too long")
        }
        b.resize(DATA, 0);
        b.extend(numbers((0., 0.)));
        Ok((b, out))
    }
}

/// Every `movss xmmN, [rsp+x]` in `d`: its x, where it is, how long, and N.
fn stack_loads(d: &[u8]) -> Vec<(u32, usize, usize, u8)> {
    let mut out = vec![];
    for i in memchr::memmem::find_iter(d, &[0x0f, 0x10]) {
        let high = i >= 1 && d[i - 1] == 0x44;
        let Some(s) = i.checked_sub(1 + high as usize) else { continue };
        let (Some(m), Some(0x24), 0xf3, Some(x)) = (d.get(i + 2), d.get(i + 3), d[s], d.get(i + 4..i + 8)) else { continue };
        let (x, n) = match m & 0xc7 {
            0x44 if x[0] < 128 => (x[0] as u32, 5),
            0x84 => (u32::from_le_bytes(x.try_into().unwrap()), 8),
            _ => continue,
        };
        out.push((x, s, i + n - s, (m >> 3 & 7) + if high { 8 } else { 0 }));
    }
    out
}

/// Where a function takes the window's height, if it's f(.., width, height, the window's width, its height, margin, ..):
/// five numbers in a row, each read once.
fn window_height(f: &[u8]) -> Option<(usize, usize, u8)> {
    let l = stack_loads(f);
    let once = |x: u32| {
        let mut m = l.iter().filter(|l| l.0 == x);
        m.next().filter(|_| m.next().is_none())
    };
    let mut rows = l.iter().filter(|l| l.0 >= 0x48 && (0..5).all(|i| once(l.0 + i * 8).is_some()));
    match (rows.next(), rows.next()) {
        (Some(r), None) => once(r.0 + 24).map(|l| (l.1, l.2, l.3)),
        _ => None,
    }
}

pub fn find(pe: &Pe) -> Result<Room> {
    // Which corner ends up at the point when it's flipped to its other side: a small table in the function.
    let (text, d) = pe.section(".text")?;
    let mut loads: Vec<Load> = vec![];
    for i in memchr::memmem::find_iter(d, &[1, 0, 3, 2, 4, 5, 7, 6]) {
        let (a, b) = pe.function_range(text.rva + i)?;
        if b - a > 0x800 {
            continue;
        }
        let f = pe.bytes(a, b - a).context("function outside the file")?;
        if let Some((s, n, reg)) = window_height(f) {
            let l = Load { rva: a + s, old: f[s..s + n].into(), reg, second: false };
            if !loads.contains(&l) {
                loads.push(l)
            }
        }
    }
    if !(1..=3).contains(&loads.len()) {
        bail!("{WHAT}: found {} functions that place something", loads.len())
    }

    // The menu takes `Some(the window's size)` for its own limit: `mov word [window+..], 0x101; mov dword [menu+..], 1; movsd xmmN, [window+..]`.
    let re = Regex::new(r"(?s-u)\x66\x41?\xc7[\x80-\x87].{4}\x01\x01\x41?\xc7[\x80-\x87].{4}\x01\x00\x00\x00(\xf2\x41?\x0f\x10[\x80-\xbf].{4})\xf2").unwrap();
    let mut found = vec![];
    for a in pe.users_of(b"ManaMenuSurface")? {
        let (a, b) = pe.function_range(a)?;
        found.extend(re.captures_iter(pe.bytes(a, b - a).unwrap_or_default()).map(|c| {
            let m = c.get(1).unwrap();
            let b = m.as_bytes();
            Load { rva: a + m.start(), old: b.into(), reg: b[b.len() - 5] >> 3 & 7, second: true }
        }));
    }
    match found.len() {
        1 => loads.append(&mut found),
        n => eprintln!("{WHAT}: found {n} height limits"),
    }
    Ok(Room { loads })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn goes_through_a_copy_that_leaves_room() {
        let one = Load { rva: 0x1000, old: vec![0xf3, 0x0f, 0x10, 0xac, 0x24, 0x98, 0, 0, 0], reg: 5, second: false };
        let two = Load { rva: 0x2000, old: vec![0xf2, 0x0f, 0x10, 0x83, 0x20, 0x3c, 0, 0], reg: 0, second: true };
        let arg = |x: u8| [0xf3, 0x0f, 0x10, 0xac, 0x24, x, 0, 0, 0];
        assert_eq!(window_height(&[0x80, 0x88, 0x90, 0x98, 0xa0].map(arg).concat()), Some((27, 9, 5)));
        assert_eq!(window_height(&[0x80, 0x88, 0x90, 0x98].map(arg).concat()), None);
        let (b, p) = Room { loads: vec![one.clone(), two] }.place(0x100000, 0x200000).unwrap();
        // No room until cutecord says how much.
        assert!(b.len() == DATA + 32 && b[DATA..].iter().all(|b| *b == 0));
        let n = numbers((190., 80.));
        assert_eq!((&n[4..8], &n[16..20], n.len()), (&80f32.to_le_bytes()[..], &190f32.to_le_bytes()[..], 32));
        assert_eq!(p[0].new[..5], [0xe9, 0xfb, 0xef, 0x0f, 0]);
        assert_eq!((p[0].new.len(), p[1].new.len()), (9, 8));
        // The copy: the same load, subss xmm5 from the number at DATA + 16, back to after the load.
        assert_eq!(b[..9], one.old);
        assert_eq!(b[9..13], [0xf3, 0x0f, 0x5c, 0x2d]);
        let to = |i: usize| i32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as i64 + i as i64 + 4;
        assert_eq!(to(13), DATA as i64 + 16);
        assert_eq!(to(18) + 0x200000, 0x101009);
        // subps xmm0 from the size at DATA.
        assert_eq!((&b[30..33], to(33)), (&[0x0f, 0x5c, 0x05][..], DATA as i64));
    }
}
