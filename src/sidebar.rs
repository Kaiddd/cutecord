//! cutecord's own section in Discord's settings, above Billing, like Vencord's.
//!
//! Discord's sidebar is a table of sections, each with a list of page numbers. cutecord puts a longer
//! copy of that table next to Discord's code, with one more section and four more pages, and points
//! Discord at the copy. Discord then draws the section itself: headings, icons, search and all.
//! The pages are empty on Discord's side; `page.rs` draws what's in them.
//!
//! All of it or none of it: if any part isn't found exactly as expected, nothing is changed.
use crate::scan::{Patch, Pe};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::collections::HashSet;

const SECTION: &str = "cutecord Settings";
/// Name and icon of each page.
pub const ENTRIES: [(&str, &str); 4] = [("cutecord", "Settings"), ("Plugins", "PuzzlePiece"), ("Backup & Restore", "Refresh"), ("Patch Helper", "Wrench")];
/// Page numbers far above Discord's own. Discord's checks on ranges and bits treat them like an ordinary page.
const FIRST: usize = 0x60;
const PAGES: usize = FIRST + ENTRIES.len();
/// One section: heading hidden, key, its length, title, its length, key hash, pages, how many.
const RECORD: usize = 64;
const WHAT: &str = "settings section";

#[derive(serde::Serialize, serde::Deserialize)]
enum To {
    Image(usize),
    Blob(usize),
}

/// Data to put near Discord's code, and the places that should use it. Final once both addresses are known.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Extension {
    blob: Vec<u8>,
    #[serde(default)]
    memory: usize,
    pointers: Vec<(usize, To)>,
    offsets: Vec<(usize, usize, usize)>,
    leas: Vec<(usize, Vec<u8>, usize)>,
    patches: Vec<Patch>,
    /// Pointers of Discord's that lead to something of ours instead: where, what they lead to, and ours.
    #[serde(default)]
    moved: Vec<(usize, usize, usize)>,
    /// How far something of ours is behind something of Discord's: where that goes, ours, and Discord's.
    #[serde(default)]
    distances: Vec<(usize, usize, usize)>,
}

impl Extension {
    pub fn len(&self) -> usize {
        self.blob.len()
    }
    /// Whether a function of Discord's goes there.
    pub fn uses(&self, at: usize) -> bool {
        self.pointers.iter().any(|p| p.0 == at)
    }
    pub fn changes(&self) -> usize {
        self.leas.len() + self.patches.len() + self.moved.len()
    }
    fn align(&mut self, n: usize) -> usize {
        self.blob.resize(self.blob.len().next_multiple_of(n), 0);
        self.blob.len()
    }
    fn text(&mut self, t: &str) -> usize {
        let at = self.blob.len();
        self.blob.extend(t.bytes());
        at
    }

    /// Code to run instead of functions of Discord's, by changing calls of them. `memory`: where the address of the
    /// shared memory goes in it. `functions`: where the addresses of Discord's functions go, and the functions.
    /// `calls`: the calls, and where in the code they go now.
    pub fn hooks(code: Vec<u8>, memory: usize, functions: Vec<(usize, usize)>, calls: Vec<(Patch, usize)>) -> Self {
        Self {
            blob: code,
            memory,
            pointers: functions.into_iter().map(|(o, f)| (o, To::Image(f))).collect(),
            leas: calls.into_iter().map(|(c, o)| (c.rva, c.old, o)).collect(),
            ..Default::default()
        }
    }
    /// A whole program: `addresses` are where it needs those of its own parts, `config` where the shared memory's goes.
    /// `functions`: where in it, and Discord's functions. `own`: the same for parts of the program.
    pub fn program(
        image: &[u8],
        config: usize,
        addresses: &[(usize, usize)],
        functions: Vec<(usize, usize)>,
        own: &[(usize, usize)],
        calls: Vec<(Patch, usize)>,
    ) -> Self {
        let mut x = Self::hooks(image.into(), config, functions, calls);
        x.pointers.extend(addresses.iter().chain(own).map(|(o, to)| (*o, To::Blob(*to))));
        x
    }
    /// Replaces the first byte of six by a call to a part of ours at `to`, instead of what they do.
    pub fn instead(&mut self, pe: &Pe, at: usize, to: usize) -> Result<()> {
        self.instead_of(pe, at, 6, to)
    }
    /// The same for a different number of bytes.
    pub fn instead_of(&mut self, pe: &Pe, at: usize, len: usize, to: usize) -> Result<()> {
        let old = pe.bytes(at, len).context("code")?;
        let one = |i: usize, new: u8| Patch { what: WHAT.into(), rva: at + i, old: vec![old[i]], new: vec![new] };
        self.patches.push(one(0, 0xe8));
        self.patches.extend((5..len).map(|i| one(i, 0x90)));
        self.leas.push((at + 1, old[1..5].into(), to));
        Ok(())
    }
    /// More data, and where it is.
    pub fn append(&mut self, align: usize, b: &[u8]) -> usize {
        let at = self.align(align);
        self.blob.extend(b);
        at
    }
    /// The address of something, Discord's or our `own`, goes there.
    pub fn address(&mut self, at: usize, of: usize, own: bool) {
        self.pointers.push((at, if own { To::Blob(of) } else { To::Image(of) }))
    }
    pub fn distance(&mut self, at: usize, ours: usize, behind: usize) {
        self.distances.push((at, ours, behind))
    }
    pub fn pointer(&mut self, at: usize, old: usize, ours: usize) {
        self.moved.push((at, old, ours))
    }
    /// An instruction that has the place of something uses ours.
    pub fn lead(&mut self, at: Patch, ours: usize) {
        self.leas.push((at.rva, at.old, ours))
    }
    pub fn change(&mut self, p: Patch) {
        self.patches.push(p)
    }
    /// A number for one of the slots.
    pub fn number(&mut self, at: usize, n: usize) {
        self.blob[at..at + 8].copy_from_slice(&(n as u64).to_le_bytes())
    }
    pub fn share(&mut self, at: usize) {
        self.blob[self.memory..self.memory + 8].copy_from_slice(&(at as u64).to_le_bytes())
    }

    /// The bytes to write at `at`, and the patches, for a Discord loaded at `base`.
    pub fn place(&self, base: usize, at: usize) -> Result<(Vec<u8>, Vec<Patch>)> {
        let mut b = self.blob.clone();
        for (o, to) in &self.pointers {
            let p = match to {
                To::Image(r) => base + r,
                To::Blob(o) => at + o,
            };
            b[*o..o + 8].copy_from_slice(&(p as u64).to_le_bytes())
        }
        for (o, target, from) in &self.offsets {
            b[*o..o + 4].copy_from_slice(&i32::try_from((base + target) as i64 - (at + from) as i64)?.to_le_bytes())
        }
        for (o, ours, behind) in &self.distances {
            b[*o..o + 4].copy_from_slice(&u32::try_from((at + ours) as i64 - (base + behind) as i64)?.to_le_bytes())
        }
        let mut p = self.patches.clone();
        for (rva, old, ours) in &self.moved {
            p.push(Patch { what: WHAT.into(), rva: *rva, old: (base + old).to_le_bytes().into(), new: (at + ours).to_le_bytes().into() })
        }
        for (rva, old, o) in &self.leas {
            p.push(Patch {
                what: WHAT.into(),
                rva: *rva,
                old: old.clone(),
                new: i32::try_from((at + o) as i64 - (base + rva + 4) as i64)?.to_le_bytes().into(),
            })
        }
        Ok((b, p))
    }
}

fn i32_at(pe: &Pe, rva: usize) -> Option<i64> {
    Some(i32::from_le_bytes(pe.bytes(rva, 4)?.try_into().ok()?) as i64)
}
fn q(pe: &Pe, rva: usize) -> Option<usize> {
    Some(u64::from_le_bytes(pe.bytes(rva, 8)?.try_into().ok()?) as usize)
}
/// Where a `lea reg, [rip+x]` points.
fn lea(pe: &Pe, rva: usize) -> Option<usize> {
    let b = pe.bytes(rva, 3)?;
    (b[0] & 0xfb == 0x48 && b[1] == 0x8d && b[2] & 0xc7 == 5).then(|| (rva as i64 + 7 + i32_at(pe, rva + 3).unwrap_or(0)) as usize)
}
/// Where entry `i` of a jump table leads.
fn jump(pe: &Pe, table: usize, i: usize) -> Option<usize> {
    usize::try_from(table as i64 + i32_at(pe, table + i * 4)?).ok()
}

struct Record {
    pages: Vec<u8>,
    key: String,
}
fn record(pe: &Pe, rva: usize) -> Option<Record> {
    let v: Vec<usize> = (0..8).map(|i| q(pe, rva + i * 8)).collect::<Option<_>>()?;
    let text = |p: usize, n: usize| String::from_utf8(pe.bytes(p.checked_sub(pe.base)?, (1..=80).contains(&n).then_some(n)?)?.to_vec()).ok();
    let key = text(v[1], v[2])?;
    if v[0] > 1 || !key.bytes().all(|c| c.is_ascii_uppercase() || c == b'_') || !(1..=40).contains(&v[7]) {
        return None;
    }
    text(v[3], v[4])?;
    let pages = pe.bytes(v[6].checked_sub(pe.base)?, v[7])?.to_vec();
    pages.iter().all(|p| (*p as usize) < FIRST).then_some(Record { pages, key })
}

pub fn find(pe: &Pe) -> Result<Extension> {
    let mut x = Extension::default();

    // The tables of sections, found by the key of one that has always been there.
    let mut tables: Vec<(usize, Vec<Record>)> = vec![];
    for s in pe.find_rdata(b"USER_SETTINGS_STAFF_ONLY_SECTION")? {
        for p in pe.find_rdata(&(pe.base + s).to_le_bytes())? {
            let mut start = p - 8;
            if record(pe, start).is_none() {
                continue;
            }
            while record(pe, start - RECORD).is_some() {
                start -= RECORD
            }
            let v: Vec<Record> = (0..).map_while(|i| record(pe, start + i * RECORD)).collect();
            if v.len() >= 3 && !tables.iter().any(|t| t.0 == start) {
                tables.push((start, v))
            }
        }
    }
    if tables.is_empty() {
        bail!("{WHAT}: no table of sections")
    }
    let logout = pe.find_rdata(b"logout_sidebar_item")?;
    let panel = pe.find_rdata(b"experiments_panel")?;
    let titled = pe.find_rdata(b"Build Overrides")?;
    let inside = tables.iter().flat_map(|(t, v)| (0..v.len()).map(move |i| t + i * RECORD));
    let refs = pe.lea_refs_any(inside.chain([&logout[..], &panel, &titled].concat()).collect())?;

    // The desktop sidebar is the code that uses a table and ends with "Log Out".
    let with_logout: HashSet<usize> = refs.iter().filter(|r| logout.contains(&r.1)).filter_map(|r| pe.function_start(r.0).ok()).collect();
    let mut found = refs
        .iter()
        .filter_map(|r| {
            let f = pe.function_start(r.0).ok()?;
            Some((f, tables.iter().find(|t| t.0 == r.1)?))
        })
        .filter(|f| with_logout.contains(&f.0));
    let (sidebar, (table, sections)) = found.next().context("settings section: sidebar code not found")?;
    if found.any(|f| f.0 != sidebar || f.1 .0 != *table) {
        bail!("{WHAT}: more than one sidebar")
    }
    let n = sections.len();
    let before = sections.iter().position(|s| s.key == "BILLING").context("settings section: no Billing section")?;

    // Every loop over the table: use the copy, and end one section later.
    let mut functions: Vec<(usize, Vec<usize>)> = vec![];
    for (r, t) in refs.iter().filter(|r| (*table..table + n * RECORD).contains(&r.1)) {
        // The last section is also used by itself; the original does for that.
        if *t == table + (n - 1) * RECORD {
            continue;
        }
        if t != table {
            bail!("{WHAT}: unexpected use of the table at {r:#x}")
        }
        let f = pe.function_start(*r)?;
        match functions.iter_mut().find(|x| x.0 == f) {
            Some(x) => x.1.push(*r),
            None => functions.push((f, vec![*r])),
        }
    }
    let ends = Regex::new(&format!(r"(?s-u)[\x48\x49]\x81[\xf8-\xff]{}", hex(&((n * RECORD) as u32).to_le_bytes())))?;
    for (f, uses) in &functions {
        let (_, end) = pe.function_range(*f)?;
        let (a, b) = (uses.iter().min().unwrap().saturating_sub(0x80).max(*f), (uses.iter().max().unwrap() + 0x80).min(end));
        let mut any = false;
        for m in ends.find_iter(pe.bytes(a, b - a).context("code")?) {
            any = true;
            let at = a + m.start() + 3;
            x.patches.push(Patch {
                what: WHAT.into(),
                rva: at,
                old: ((n * RECORD) as u32).to_le_bytes().into(),
                new: (((n + 1) * RECORD) as u32).to_le_bytes().into(),
            });
            if *f == sidebar {
                // After the loop, the number of the last section shown decides on a divider above "Log Out".
                let to = pe.bytes(at + 4, 2).filter(|b| b == b"\x0f\x84").and_then(|_| i32_at(pe, at + 6)).context("settings section: end of the loop")?
                    + at as i64
                    + 10;
                let d = pe.bytes(to as usize, 0x100).context("code")?;
                let last: Vec<usize> = (0..d.len() - 6)
                    .filter(|i| {
                        d[*i] & 0xfe == 0x48
                            && d[i + 1] == 0x83
                            && d[i + 2] & 0xf8 == 0xf8
                            && d[i + 3] as usize == n - 1
                            && (d[i + 4] == 0x74 || d[i + 4] == 0x0f && d[i + 5] == 0x84)
                    })
                    .collect();
                if last.len() != 1 {
                    bail!("{WHAT}: found {} checks for the last section", last.len())
                }
                x.patches.push(Patch { what: WHAT.into(), rva: to as usize + last[0] + 3, old: vec![n as u8 - 1], new: vec![n as u8] });
            }
        }
        if !any {
            bail!("{WHAT}: a loop over the sections has no end")
        }
        x.leas.extend(uses.iter().map(|u| (u + 3, vec![], 0)));
    }

    // The new table.
    let (key, title) = (x.text("CUTECORD_SETTINGS_SECTION"), x.text(SECTION));
    let list = x.blob.len();
    x.blob.extend((FIRST..PAGES).map(|p| p as u8));
    let at = x.align(16);
    for l in &mut x.leas {
        l.2 = at
    }
    for i in 0..=n {
        let o = at + i * RECORD;
        if i == before {
            x.blob.extend([0, 0, 25, 0, SECTION.len() as u64, u64::from_le_bytes(*b"cutecord"), 0, ENTRIES.len() as u64].iter().flat_map(|v| v.to_le_bytes()));
            x.pointers.extend([(o + 8, To::Blob(key)), (o + 24, To::Blob(title)), (o + 48, To::Blob(list))]);
        } else {
            let from = table + (i - (i > before) as usize) * RECORD;
            x.blob.extend(pe.bytes(from, RECORD).context("table")?);
            for f in [8, 24, 48] {
                x.pointers.push((o + f, To::Image(q(pe, from + f).context("table")? - pe.base)))
            }
        }
    }
    let last = 1 + sections.iter().flat_map(|s| &s.pages).copied().max().unwrap_or(0) as usize;

    // Titles: one function turns a page number into its name. Ours are plain text, like "Build Overrides".
    let switch = Regex::new(r"(?s-u)\x48\x8d\x0d....\x48\x63\x04\x81\x48\x01\xc8\xff\xe0")?;
    let (mut names, mut plain) = (None, None);
    for (r, _) in refs.iter().filter(|r| titled.contains(&r.1)) {
        let f = pe.function_start(*r)?;
        let Some(m) = pe.bytes(f, 0x40).and_then(|d| switch.find(d)) else { continue };
        let t = lea(pe, f + m.start()).context("titles")?;
        // lea rdx, "Build Overrides"; mov r8d, 15; ...
        let b = pe.bytes(*r, 13).context("titles")?;
        if (0..last).any(|i| jump(pe, t, i) == Some(*r)) && b[2] == 0x15 && b[7..13] == [0x41, 0xb8, 15, 0, 0, 0] {
            if names.is_some() {
                bail!("{WHAT}: more than one title function")
            }
            (names, plain) = (Some((f + m.start(), t)), Some(*r));
        }
    }
    let ((name_lea, name_table), plain) = (names.context("settings section: title function not found")?, plain.unwrap());
    let mut stubs = vec![];
    for (name, _) in ENTRIES {
        let text = x.text(name);
        let s = x.align(16);
        x.blob.extend([0x48, 0x8d, 0x15]);
        x.blob.extend((text as i32 - (s + 7) as i32).to_le_bytes());
        x.blob.extend([0x41, 0xb8, name.len() as u8, 0, 0, 0, 0xe9, 0, 0, 0, 0]);
        x.offsets.push((s + 14, plain + 13, s + 18));
        stubs.push(s);
    }
    let t = x.align(4);
    for i in 0..FIRST {
        x.offsets.push((t + i * 4, jump(pe, name_table, i).filter(|_| i < last).unwrap_or(plain), t));
        x.blob.extend([0; 4])
    }
    for s in &stubs {
        x.blob.extend((*s as i32 - t as i32).to_le_bytes())
    }
    x.leas.push((name_lea + 3, vec![], t));

    // Icons: a list of icon numbers by page. The names of all icons are in the client too, in order;
    // "Notifications" having the bell proves that it's the right list.
    let (a, b) = pe.function_range(sidebar)?;
    let code = pe.bytes(a, b - a).context("code")?;
    let icon = Regex::new(r"(?s-u)[\x48\x4c]\x8d[\x05\x0d\x15\x1d\x35\x3d]....\x66[\x40-\x47]?\x8b[\x04\x0c\x14\x1c\x24\x2c\x34\x3c][\x40-\x7f]")?;
    let hits: Vec<usize> = icon.find_iter(code).map(|m| a + m.start()).collect();
    let [icon_lea] = hits[..] else { bail!("{WHAT}: found {} icon lists", hits.len()) };
    let icons = lea(pe, icon_lea).context("icons")?;
    let icon_of = |p: usize| pe.bytes(icons + p * 2, 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let page_named = |t: &str| (0..last).find(|p| jump(pe, name_table, *p).and_then(|h| lea(pe, h)).and_then(|s| pe.bytes(s, t.len())) == Some(t.as_bytes()));
    let bell = page_named("Notifications").and_then(icon_of);
    let names = pe.icon_names()?.into_iter().find(|l| bell.is_some() && l.iter().position(|n| n == "Bell").map(|i| i as u16) == bell);
    let spare = page_named("Build Overrides").and_then(icon_of).context("settings section: no icon")?;
    let t = x.align(4);
    for p in 0..FIRST {
        x.blob.extend(icon_of(p).filter(|_| p < last).unwrap_or(spare).to_le_bytes())
    }
    for (_, name) in ENTRIES {
        x.blob.extend(names.as_ref().and_then(|l| l.iter().position(|n| n == name)).map_or(spare, |i| i as u16).to_le_bytes())
    }
    x.leas.push((icon_lea + 3, vec![], t));

    // What a page shows: switches over the open page's number, a field of the settings view.
    // Most pages need nothing special there, and that is what ours get.
    let field_switch = Regex::new(r"(?s-u)\x0f\xb6[\x80-\xbf]\x24?(....)\x48\x8d\x0d....\x48\x63\x04\x81\x48\x01\xc8\xff\xe0")?;
    let mut field = None;
    for (r, _) in refs.iter().filter(|r| panel.contains(&r.1)) {
        let (a, b) = pe.function_range(*r)?;
        if a.abs_diff(sidebar) > 1 << 20 {
            continue;
        }
        if let Some(c) = field_switch.captures(pe.bytes(a, b - a).unwrap_or_default()) {
            field = Some(c[1].to_vec())
        }
    }
    let field = hex(&field.context("settings section: page switch not found")?);
    let near = sidebar.saturating_sub(1 << 20).max(pe.text_start()?);
    let d = pe.bytes(near, 2 << 20).context("code")?;
    let (mut jumps, mut bytes) = (HashSet::new(), HashSet::new());
    let tail = |rest: &str| Regex::new(&format!(r"(?s-u)\x0f\xb6[\x80-\xbf]\x24?{field}(\x48\x8d\x0d....){rest}"));
    for c in tail(r"\x48\x63\x04\x81\x48\x01\xc8\xff\xe0")?.captures_iter(d) {
        jumps.extend(lea(pe, near + c.get(1).unwrap().start()));
    }
    for c in tail(r"\x8a[\x00-\x3f][\x00-\x3f]")?.captures_iter(d) {
        bytes.extend(lea(pe, near + c.get(1).unwrap().start()));
    }
    if jumps.is_empty() || jumps.len() + bytes.len() > 8 {
        bail!("{WHAT}: found {} page switches", jumps.len())
    }
    let uses = pe.lea_refs_any(jumps.iter().chain(&bytes).copied().collect())?;
    let own = page_named("Build Overrides").context("settings section: no plain page")?;
    let mut all: Vec<usize> = jumps.iter().chain(&bytes).copied().collect();
    all.sort_unstable();
    for table in all {
        let t = x.align(4);
        if jumps.contains(&table) {
            let to: Vec<usize> = (0..last).map(|i| jump(pe, table, i)).collect::<Option<_>>().context("page switch")?;
            let usual = *to.iter().max_by_key(|a| to.iter().filter(|b| a == b).count()).unwrap();
            if to.iter().filter(|a| **a == usual).count() < 3 {
                bail!("{WHAT}: no usual case in a page switch")
            }
            for i in 0..PAGES {
                x.offsets.push((t + i * 4, to.get(i).copied().unwrap_or(usual), t));
                x.blob.extend([0; 4])
            }
        } else {
            let v = pe.bytes(table, last).context("page list")?;
            x.blob.extend((0..PAGES).map(|i| v.get(i).copied().unwrap_or(v[own])));
        }
        x.leas.extend(uses.iter().filter(|u| u.1 == table).map(|u| (u.0 + 3, vec![], t)));
    }
    for l in &mut x.leas {
        l.1 = pe.bytes(l.0, 4).context("code")?.into()
    }
    Ok(x)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!(r"\x{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_are_filled_in() {
        let mut x = Extension { blob: vec![0; 24], ..Default::default() };
        x.pointers.extend([(0, To::Image(0x10)), (8, To::Blob(4))]);
        x.offsets.push((16, 0x2000, 16));
        x.leas.push((0x100, vec![1, 2, 3, 4], 8));
        let (b, p) = x.place(0x10000, 0x20000).unwrap();
        assert_eq!((&b[..8], &b[8..16], &b[16..20]), (&0x10010u64.to_le_bytes()[..], &0x20004u64.to_le_bytes()[..], &(0x12000i32 - 0x20010).to_le_bytes()[..]));
        assert_eq!((p[0].rva, &p[0].new[..]), (0x100, &(0x20008i32 - 0x10104).to_le_bytes()[..]));
        assert!(x.place(0, 1 << 40).is_err());
    }
    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let x = find(&pe).unwrap();
        let (base, at) = (pe.base, pe.base + 0x3000_0000);
        let (b, p) = x.place(base, at).unwrap();
        if let Some(o) = std::env::var_os("CUTECORD_TEST_OUT") {
            let list: Vec<_> = p.iter().map(|p| serde_json::json!({ "rva": p.rva, "old": p.old, "new": p.new })).collect();
            std::fs::write(o, serde_json::to_vec(&serde_json::json!({ "at": at, "base": base, "blob": b, "patches": list })).unwrap()).unwrap();
        }
    }
}
