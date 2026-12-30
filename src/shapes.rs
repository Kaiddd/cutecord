//! Icons that Discord doesn't have, for Discord to draw like its own.
//!
//! An icon is a number: its place in a table that says which file it is and how big. A second table says where a
//! file is among those packed into the program. Discord looks at both through a pointer each, so a longer copy of
//! each table goes next to Discord, with our icons at the end, and the pointers go there. One function has the first
//! table's place built in (for the file of an icon that changes while the mouse is over it): it gets the new place too.
use crate::scan::{Patch, Pe};
use anyhow::{bail, Context, Result};

/// PlatformIndicators' icons: the name, one of Discord's own to use without ours, where its shape begins and ends
/// (left, top, right, bottom, of 24), the picture's viewBox and its path, both from Vencord. All are drawn as squares there,
/// with the picture in the middle, so the viewBox of those that aren't square is made one the same way.
pub const PLATFORMS: [(&str, &str, [f32; 4], &str, &str); 5] = [
    ("desktop", "Screen", [2., 2.5, 22., 21.5], "0 0 24 24", "M4 2.5c-1.103 0-2 .897-2 2v11c0 1.104.897 2 2 2h7v2H7v2h10v-2h-4v-2h7c1.103 0 2-.896 2-2v-11c0-1.103-.897-2-2-2H4Zm16 2v9H4v-9h16Z"),
    ("web", "GlobeEarth", [2., 2., 22., 22.], "0 0 24 24", "M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2Zm-1 17.93c-3.95-.49-7-3.85-7-7.93 0-.62.08-1.21.21-1.79L9 15v1c0 1.1.9 2 2 2v1.93Zm6.9-2.54c-.26-.81-1-1.39-1.9-1.39h-1v-3c0-.55-.45-1-1-1H8v-2h2c.55 0 1-.45 1-1V7h2c1.1 0 2-.9 2-2v-.41c2.93 1.19 5 4.06 5 7.41 0 2.08-.8 3.97-2.1 5.39Z"),
    // "0 0 1000 1500"
    ("mobile", "MobilePhone", [4., 0., 20., 24.], "-250 0 1500 1500", "M 187 0 L 813 0 C 916.277 0 1000 83.723 1000 187 L 1000 1313 C 1000 1416.277 916.277 1500 813 1500 L 187 1500 C 83.723 1500 0 1416.277 0 1313 L 0 187 C 0 83.723 83.723 0 187 0 Z M 125 1000 L 875 1000 L 875 250 L 125 250 Z M 500 1125 C 430.964 1125 375 1180.964 375 1250 C 375 1319.036 430.964 1375 500 1375 C 569.036 1375 625 1319.036 625 1250 C 625 1180.964 569.036 1125 500 1125 Z"),
    ("embedded", "GameController", [0., 3.6, 24., 20.4], "0 0 24 24", "M3.06 20.4q-1.53 0-2.37-1.065T.06 16.74l1.26-9q.27-1.8 1.605-2.97T6.06 3.6h11.88q1.8 0 3.135 1.17t1.605 2.97l1.26 9q.21 1.53-.63 2.595T20.94 20.4q-.63 0-1.17-.225T18.78 19.5l-2.7-2.7H7.92l-2.7 2.7q-.45.45-.99.675t-1.17.225Zm14.94-7.2q.51 0 .855-.345T19.2 12q0-.51-.345-.855T18 10.8q-.51 0-.855.345T16.8 12q0 .51.345 .855T18 13.2Zm-2.4-3.6q.51 0 .855-.345T16.8 8.4q0-.51-.345-.855T15.6 7.2q-.51 0-.855.345T14.4 8.4q0 .51.345 .855T15.6 9.6ZM6.9 13.2h1.8v-2.1h2.1v-1.8h-2.1v-2.1h-1.8v2.1h-2.1v1.8h2.1v2.1Z"),
    // "0 4 24 16"
    ("vr", "VrHeadset", [1., 5., 23., 19.], "0 0 24 24", "M8.46 8.64a1 1 0 0 1 1 1c0 .44-.3.8-.72.92l-.11.07c-.08.06-.2.19-.2.41a.99.99 0 0 1-.98.86h-.06a1 1 0 0 1-.94-1.05l.02-.32c.05-1.06.92-1.9 1.99-1.9ZM15.55 5a5.5 5.5 0 0 1 5.15 3.67h.3a2 2 0 0 1 2 2v3.18a2 2 0 0 1-2 1.99h-.2A4.54 4.54 0 0 1 16.55 19a4.45 4.45 0 0 1-3.6-1.83 1.2 1.2 0 0 0-1.9 0 4.44 4.44 0 0 1-3.9 1.82 4.54 4.54 0 0 1-3.94-3.15H3a2 2 0 0 1-2-2v-3.18c0-1.1.9-1.99 2-1.99h.3A5.5 5.5 0 0 1 8.46 5h7.09Zm-7.1 2C6.6 7 5.06 8.5 4.97 10.41l-.02.66v3.18c0 1.43 1.05 2.66 2.34 2.74.85.06 1.63-.32 2.14-1.01a3.2 3.2 0 0 1 2.57-1.3c1 0 1.97.48 2.57 1.3.5.69 1.3 1.08 2.14 1.01 1.3-.08 2.34-1.31 2.34-2.74l-.02-3.84a3.54 3.54 0 0 0-3.49-3.43H8.45Z"),
];

/// MemberCount's, the same: a circle for who is online, a ring for all, with a line 4 wide, and who is in voice channels.
pub const COUNTS: [(&str, &str, [f32; 4], &str, &str); 3] = [
    ("disc", "", [4., 4., 20., 20.], "0 0 24 24", "M12 4a8 8 0 1 0 0 16 8 8 0 1 0 0-16Z"),
    ("ring", "", [2., 2., 22., 22.], "0 0 24 24", "M12 2a10 10 0 1 0 0 20 10 10 0 1 0 0-20Zm0 4a6 6 0 1 1 0 12 6 6 0 1 1 0-12Z"),
    ("mic", "", [3.75, 2.25, 19.75, 22.25], "0 0 32 32", "M15.6668 3C14.2523 3 12.8958 3.5619 11.8956 4.5621C10.8954 5.56229 10.3335 6.91884 10.3335 8.33333V13.6666C10.3335 15.0811 10.8954 16.4378 11.8956 17.438C12.8958 18.4381 14.2523 19 15.6668 19C17.0813 19 18.4378 18.4381 19.438 17.438C20.4382 16.4378 21.0001 15.0811 21.0001 13.6666V8.33333C21.0001 6.91884 20.4382 5.56229 19.438 4.5621C18.4378 3.5619 17.0813 3 15.6668 3Z M7.66667 13.6666C7.66667 13.313 7.52619 12.9739 7.27614 12.7238C7.02609 12.4738 6.68695 12.3333 6.33333 12.3333C5.97971 12.3333 5.64057 12.4738 5.39052 12.7238C5.14047 12.9739 5 13.313 5 13.6666C4.99911 16.2653 5.94692 18.7749 7.66545 20.7243C9.38399 22.6736 11.7551 23.9285 14.3334 24.2533V27H11.6667C11.3131 27 10.9739 27.1404 10.7239 27.3905C10.4738 27.6405 10.3334 27.9797 10.3334 28.3333C10.3334 28.6869 10.4738 29.0261 10.7239 29.2761C10.9739 29.5262 11.3131 29.6666 11.6667 29.6666H19.6667C20.0203 29.6666 20.3595 29.5262 20.6095 29.2761C20.8596 29.0261 21 28.6869 21 28.3333C21 27.9797 20.8596 27.6405 20.6095 27.3905C20.3595 27.1404 20.0203 27 19.6667 27H17V24.2533C19.5783 23.9285 21.9494 22.6736 23.6679 20.7243C25.3864 18.7749 26.3343 16.2653 26.3334 13.6666C26.3334 13.313 26.1929 12.9739 25.9428 12.7238C25.6928 12.4738 25.3536 12.3333 25 12.3333C24.6464 12.3333 24.3073 12.4738 24.0572 12.7238C23.8072 12.9739 23.6667 13.313 23.6667 13.6666C23.6667 15.7884 22.8238 17.8232 21.3235 19.3235C19.8233 20.8238 17.7884 21.6666 15.6667 21.6666C13.545 21.6666 11.5101 20.8238 10.0098 19.3235C8.50952 17.8232 7.66667 15.7884 7.66667 13.6666Z"),
];
/// ViewRaw's, "0 0 20 20" there.
pub const RAW: (&str, &str, [f32; 4], &str, &str) = ("raw", "AngleBrackets", [0.7, 3.7, 23.3, 20.3], "0 0 20 20", "M12.9297 3.25007C12.7343 3.05261 12.4154 3.05226 12.2196 3.24928L11.5746 3.89824C11.3811 4.09297 11.3808 4.40733 11.5739 4.60245L16.5685 9.64824C16.7614 9.84309 16.7614 10.1569 16.5685 10.3517L11.5739 15.3975C11.3808 15.5927 11.3811 15.907 11.5746 16.1017L12.2196 16.7507C12.4154 16.9477 12.7343 16.9474 12.9297 16.7499L19.2604 10.3517C19.4532 10.1568 19.4532 9.84314 19.2604 9.64832L12.9297 3.25007Z M8.42616 4.60245C8.6193 4.40733 8.61898 4.09297 8.42545 3.89824L7.78047 3.24928C7.58466 3.05226 7.26578 3.05261 7.07041 3.25007L0.739669 9.64832C0.5469 9.84314 0.546901 10.1568 0.739669 10.3517L7.07041 16.7499C7.26578 16.9474 7.58465 16.9477 7.78047 16.7507L8.42545 16.1017C8.61898 15.907 8.6193 15.5927 8.42616 15.3975L3.43155 10.3517C3.23869 10.1569 3.23869 9.84309 3.43155 9.64824L8.42616 4.60245Z");
/// MessageLogger's "Clear history", there a line 2.5 wide with round ends, here what that covers.
pub const HISTORY: (&str, &str, [f32; 4], &str, &str) = ("history", "Clock", [0., 1.75, 22.25, 22.25], "0 0 24 24", "M4.752 19.248A10.25 10.25 0 1 0 1.75 12V14A1.25 1.25 0 0 0 4.25 14V12A7.75 7.75 0 1 1 6.52 17.48A1.25 1.25 0 0 0 4.752 19.248Z M1.884 11.116A1.25 1.25 0 0 0 0.116 12.884L2.116 14.884A1.25 1.25 0 0 0 3.884 13.116Z M2.116 13.116A1.25 1.25 0 0 0 3.884 14.884L5.884 12.884A1.25 1.25 0 0 0 4.116 11.116Z");
/// Translate's icon, scaled from its "0 96 960 960" viewBox.
pub const TRANSLATE: (&str, &str, [f32; 4], &str, &str) = ("translate", "Language", [1., 2., 23.1, 22.], "0 0 24 24", "M11.875 22L16.4 10L18.45 10L23.1 22L20.925 22L19.9 18.85L15.1 18.85L13.925 22L11.875 22ZM15.65 17.1L19.2 17.1L17.45 12.25L17.4 12.25L15.65 17.1ZM4 19L2.625 17.625L7.725 12.525Q6.775 11.425 6.0375 10.3125Q5.3 9.2 4.75 8L6.925 8Q7.35 8.825 7.8625 9.5625Q8.375 10.3 9.025 11.075Q10.15 9.9 10.9 8.6375Q11.65 7.375 12.175 6L1 6L1 4L8 4L8 2L10 2L10 4L17 4L17 6L14.175 6Q13.625 7.725 12.7125 9.3875Q11.8 11.05 10.475 12.55L12.925 15.025L12.175 17.05L9 14L4 19Z");
/// All of them in the order of their numbers.
pub fn all() -> impl Iterator<Item = &'static (&'static str, &'static str, [f32; 4], &'static str, &'static str)> {
    PLATFORMS.iter().chain(&COUNTS).chain([&RAW, &HISTORY, &TRANSLATE])
}

// An icon: its name (address, length), its layers (the same; a layer is 6 numbers, with the file's name at the 4th), their looks
// (the same), then its shape's edges, its width and height, and 0.
const ICON: usize = 0x50;
const LAYER: usize = 0x30;
/// What our files' names start with.
const FOLDER: &str = "icons/Cutecord";
// A file's name (address, length) and its number, sorted by name. And by number: from, to and unpacked size in the data, whether it's
// packed, and with what dictionary.
const FILE: usize = 24;
const ENTRY: usize = 16;

/// The tables as they are in the file, an icon like most, before which file ours come, the pointers to the tables, what those point to,
/// and what the second one leads to.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Shapes {
    base: usize,
    icons: Vec<u8>,
    files: Vec<u8>,
    entries: Vec<u8>,
    usual: usize,
    before: usize,
    pointers: [usize; 2],
    old: [usize; 2],
    pack: Vec<usize>,
    /// Code with the first table's place built in: where that is, and what it says.
    direct: Vec<(usize, [u8; 4])>,
}

fn number(b: &[u8], at: usize) -> usize {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap()) as usize
}

/// `names`: Discord's icons in the order of their numbers.
pub fn find(pe: &Pe, names: &[String]) -> Result<Shapes> {
    const WHAT: &str = "icons of our own";
    let (r, d) = pe.section(".rdata")?;
    let at = |rva: usize| ((pe.base + rva) as u64).to_le_bytes();
    let text = |b: &[u8], o: usize| pe.bytes(number(b, o).checked_sub(pe.base)?, Some(number(b, o + 8)).filter(|n| *n < 256)?);
    let known = names.iter().position(|n| n == "PuzzlePiece").context("icons of our own: no list of icons")?;
    // Both tables lead to a file's name, each to its own copy of it.
    let (mut icons, mut files) = (vec![], vec![]);
    let name = b"icons/PuzzlePiece.svg";
    for f in pe.find_rdata(name)? {
        for p in pe.find_rdata(&[at(f), (name.len() as u64).to_le_bytes()].concat())? {
            // As an icon's layer:
            for l in p.checked_sub(24).map_or(Ok(vec![]), |l| pe.find_rdata(&[at(l), 1u64.to_le_bytes()].concat()))? {
                let Some(first) = l.checked_sub(16 + known * ICON) else { continue };
                let Some(t) = pe.bytes(first, names.len() * ICON) else { continue };
                if t.chunks(ICON).zip(names).all(|(i, n)| text(i, 0) == Some(n.as_bytes())) {
                    // One layer, with only a file.
                    if pe.bytes(p - 24, LAYER).is_none_or(|l| l[..24].iter().chain(&l[40..]).any(|b| *b != 0)) || number(&t[known * ICON..], 40) != 1 {
                        bail!("{WHAT}: icons look different")
                    }
                    icons.push((first, t));
                }
            }
            // Among all files:
            let file = |a: usize| pe.bytes(a, FILE).filter(|f| text(f, 0).is_some_and(|n| n.ends_with(b".svg")));
            if file(p).is_none() || number(file(p).unwrap(), 16) > 4096 {
                continue;
            }
            let (mut a, mut b) = (p, p);
            while a >= r.rva + FILE && file(a - FILE).is_some_and(|f| number(f, 16) <= 4096) {
                a -= FILE
            }
            while file(b).is_some_and(|f| number(f, 16) <= 4096) {
                b += FILE
            }
            if (b - a) / FILE > 100 {
                files.push((a, &d[a - r.rva..b - r.rva]))
            }
        }
    }
    let ([(icons_at, icons)], [(files_at, files)]) = (&icons[..], &files[..]) else {
        bail!("{WHAT}: found {} tables of icons and {} of files", icons.len(), files.len())
    };
    let sorted: Vec<_> = files.chunks(FILE).map(|f| text(f, 0).unwrap_or_default()).collect();
    if !sorted.is_sorted() || sorted.iter().any(|f| f.starts_with(FOLDER.as_bytes())) {
        bail!("{WHAT}: the files look different")
    }
    let before = sorted.partition_point(|f| *f < FOLDER.as_bytes());
    // The same picture isn't packed twice.
    let count = files.chunks(FILE).map(|f| number(f, 16)).max().unwrap_or(0) + 1;
    let single = |v: Vec<usize>, what: &str| -> Result<usize> {
        let [x] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
        Ok(x)
    };
    let list = |a: usize, n: usize| [at(a), (n as u64).to_le_bytes()].concat();
    let icons_list = single(pe.find_rdata(&list(*icons_at, names.len()))?, "lists of icons")?;
    let pack_at = single(pe.find_rdata(&list(*files_at, files.len() / FILE))?, "lists of files")?;
    // Files, entries, dictionaries and data, each an address and how many.
    let pack: Vec<usize> = (0..8).filter_map(|i| pe.u64_at(pack_at + i * 8)).collect();
    if pack.len() != 8 || pack[3] != count {
        bail!("{WHAT}: the packed files look different")
    }
    let place = |i: usize| pack[i].checked_sub(pe.base).context("icons of our own: the packed files look different");
    let entries = pe.bytes(place(2)?, count * ENTRY).context("icons of our own: no packed files")?;
    let end = |e: &[u8]| (u32::from_le_bytes(e[..4].try_into().unwrap()) as usize, u32::from_le_bytes(e[4..8].try_into().unwrap()) as usize);
    if !entries.chunks(ENTRY).all(|e| end(e).0 < end(e).1 && end(e).1 <= pack[7] && e[12] <= 1 && e[13] as usize <= pack[5]) {
        bail!("{WHAT}: the packed files look different")
    }
    place(6)?;
    // The pointers aren't constants for Discord, but it only reads them: mov r64, [rip + ..].
    let (s, data) = pe.section(".data")?;
    let pointer =
        |to: usize, what: &str| -> Result<usize> { single(memchr::memmem::find_iter(data, &at(to)).map(|i| s.rva + i).filter(|a| a % 8 == 0).collect(), what) };
    let pointers = [pointer(icons_list, "pointers to icons")?, pointer(pack_at, "pointers to files")?];
    let (c, code) = pe.section(".text")?;
    let mut reads = [0; 2];
    for (i, x) in code.windows(4).enumerate() {
        let to = (c.rva + i + 4).wrapping_add(i32::from_le_bytes(x.try_into().unwrap()) as isize as usize);
        let Some(p) = pointers.iter().position(|p| *p == to) else { continue };
        if i < 3 || code[i - 3] & 0xfb != 0x48 || code[i - 2] != 0x8b || code[i - 1] & 0xc7 != 5 {
            bail!("{WHAT}: the pointers are used differently")
        }
        reads[p] += 1;
    }
    if reads.contains(&0) {
        bail!("{WHAT}: nobody uses the pointers")
    }
    // Where the table's place is built in: an icon by its number (mov rcx, [row + 16]), which has to know ours, or one by its
    // name (mov r64, count), which doesn't. Anything else could go past the table's end.
    let mut direct = vec![];
    for r in pe.lea_refs(*icons_at)? {
        let (a, z) = pe.function_range(r)?;
        let (all, next) = (pe.bytes(a, z - a).unwrap_or_default(), pe.bytes(r, 12).unwrap_or_default());
        if next.starts_with(&[0x48, 0x8d, 0x0d]) && next[7..] == [0x48, 0x8b, 0x4c, 0x08, 0x10] {
            direct.push((r + 3, next[3..7].try_into()?))
        } else if !all.windows(4).any(|w| w == (names.len() as u32).to_le_bytes()) {
            bail!("{WHAT}: the icons are used differently")
        }
    }
    if direct.is_empty() {
        bail!("{WHAT}: the icons are used differently")
    }
    if !pe.lea_refs(*files_at)?.is_empty() {
        bail!("{WHAT}: the files are used differently")
    }
    Ok(Shapes {
        direct,
        base: pe.base,
        icons: icons.to_vec(),
        files: files.to_vec(),
        entries: entries.to_vec(),
        usual: known,
        before,
        pointers,
        old: [icons_list, pack_at],
        pack,
    })
}

impl Shapes {
    /// The number of our first icon.
    pub fn first(&self) -> usize {
        self.icons.len() / ICON
    }
    pub fn len(&self) -> usize {
        self.icons.len() + self.files.len() + self.entries.len() + 0x3000
    }
    /// The bytes to write at `at`, and the patches, for a Discord loaded at `base`.
    pub fn place(&self, base: usize, at: usize) -> Result<(Vec<u8>, Vec<Patch>)> {
        let here = |p: usize| p.wrapping_sub(self.base).wrapping_add(base);
        let moved = |b: &mut [u8], o: usize| {
            let p = here(number(b, o));
            b[o..o + 8].copy_from_slice(&p.to_le_bytes())
        };
        let list = |v: &[usize]| v.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        // First what the two pointers lead to (80 bytes), then our texts.
        let mut b = vec![0u8; 80];
        let mut icons = self.icons.clone();
        for i in icons.chunks_mut(ICON) {
            for o in [0, 16, 32] {
                moved(i, o)
            }
        }
        let mut files = self.files.clone();
        for f in files.chunks_mut(FILE) {
            moved(f, 0)
        }
        let mut files: Vec<(Vec<u8>, Vec<u8>)> = files.chunks(FILE).map(|f| (vec![], f.to_vec())).collect();
        let mut entries = self.entries.clone();
        // The packed data stays where it is, and ours is far behind it.
        let data = here(self.pack[6]);
        let mut layers = vec![];
        let mut ours = vec![];
        for &(name, _, edges, view, path) in all() {
            let file = format!("{FOLDER}{name}.svg");
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="{view}" width="24" height="24"><path fill="#000" d="{path}" /></svg>"##
            );
            let mut put = |t: &str| {
                let a = at + b.len();
                b.extend(t.bytes());
                [a, t.len()]
            };
            let (n, f, s) = (put(name), put(&file), put(&svg));
            layers.extend(list(&[0, 0, 0, f[0], f[1], 0]));
            ours.push((n, edges));
            let from = u32::try_from(s[0].checked_sub(data).context("icons of our own: too low in memory")?)?;
            files.push((file.into_bytes(), list(&[f[0], f[1], entries.len() / ENTRY])));
            for n in [from, from.checked_add(s[1] as u32).context("icons of our own: too high in memory")?, s[1] as u32, 0] {
                entries.extend(n.to_le_bytes())
            }
        }
        let part = |b: &mut Vec<u8>, x: &[u8]| {
            b.resize(b.len().next_multiple_of(16), 0);
            let a = at + b.len();
            b.extend(x);
            a
        };
        let layers = part(&mut b, &layers);
        for (i, (name, edges)) in ours.into_iter().enumerate() {
            // The looks of a usual icon's layer.
            let usual = number(&icons, self.usual * ICON + 32);
            icons.extend(list(&[name[0], name[1], layers + i * LAYER, 1, usual, 1]));
            icons.extend(edges.into_iter().chain([24., 24.]).flat_map(f32::to_le_bytes));
            icons.extend([0; 8]);
        }
        let mut own = files.split_off(self.files.len() / FILE);
        own.sort();
        for (i, f) in own.into_iter().enumerate() {
            files.insert(self.before + i, f)
        }
        let count = files.len();
        let files: Vec<u8> = files.into_iter().flat_map(|f| f.1).collect();
        let (icons_at, files_at, entries_at) = (part(&mut b, &icons), part(&mut b, &files), part(&mut b, &entries));
        // How long the data is only serves to refuse what's beyond it.
        let heads = list(&[
            icons_at,
            self.first() + all().count(),
            files_at,
            count,
            entries_at,
            entries.len() / ENTRY,
            here(self.pack[4]),
            self.pack[5],
            data,
            u32::MAX as usize,
        ]);
        b[..80].copy_from_slice(&heads);
        if b.len() > self.len() {
            bail!("icons of our own: too long")
        }
        let patch = |i: usize, to: usize| Patch {
            what: "icons of our own".into(),
            rva: self.pointers[i],
            old: (base + self.old[i]).to_le_bytes().into(),
            new: to.to_le_bytes().into(),
        };
        let mut patches = vec![patch(0, at), patch(1, at + 16)];
        for (rva, old) in &self.direct {
            let to = i32::try_from(icons_at as i64 - (base + rva + 4) as i64).context("icons of our own: too far away")?;
            patches.push(Patch { what: "icons of our own".into(), rva: *rva, old: old.to_vec(), new: to.to_le_bytes().into() });
        }
        Ok((b, patches))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let lists = pe.icon_names().unwrap();
        let names = lists.iter().max_by_key(|a| lists.iter().filter(|b| a == b).count()).unwrap();
        let s = find(&pe, names).unwrap();
        // Loaded elsewhere than the file says.
        let (base, at) = (pe.base + 0x1234_0000, pe.base + 0x4000_0000);
        let (b, p) = s.place(base, at).unwrap();
        let read = |a: usize, n: usize| -> &[u8] {
            if a >= at {
                &b[a - at..][..n]
            } else {
                pe.bytes(a - base, n).unwrap()
            }
        };
        // Windows moves the addresses in Discord's own memory when it's loaded elsewhere.
        let address = |a: usize| number(read(a, 8), 0) + if a >= at { 0 } else { base - pe.base };
        let text = |a: usize| std::str::from_utf8(read(address(a), number(read(a + 8, 8), 0))).unwrap();
        assert!(p.len() == 3 && p[..2].iter().all(|p| p.old.len() == 8 && p.new.len() == 8));
        // Icons, looked up as Discord does it: all of its own as before, then ours.
        let list = number(&p[0].new, 0);
        let (icons, n) = (number(read(list, 8), 0), number(read(list + 8, 8), 0));
        assert_eq!(n, names.len() + all().count());
        let file = |i: usize| text(number(read(icons + i * ICON + 16, 8), 0) + 24);
        // The place that's built in leads there too.
        let to = i32::from_le_bytes(p[2].new[..].try_into().unwrap());
        assert_eq!((base + p[2].rva + 4).wrapping_add_signed(to as isize), icons);
        for (i, name) in names.iter().enumerate() {
            assert_eq!((text(icons + i * ICON), file(i).split(['/', '.']).nth(1)), (&name[..], Some(&name[..])))
        }
        let pack = number(&p[1].new, 0);
        let q: Vec<usize> = (0..8).map(|i| number(read(pack + i * 8, 8), 0)).collect();
        let files: Vec<&str> = (0..q[1]).map(|i| text(q[0] + i * FILE)).collect();
        assert!(files.is_sorted() && q[1] == s.files.len() / FILE + all().count());
        let entry = |f: &str| {
            let i = files.binary_search(&f).unwrap();
            read(q[2] + number(read(q[0] + i * FILE + 16, 8), 0) * ENTRY, ENTRY)
        };
        for (i, x) in all().enumerate() {
            let e = entry(file(s.first() + i));
            let n = |o: usize| u32::from_le_bytes(e[o..o + 4].try_into().unwrap()) as usize;
            let svg = std::str::from_utf8(read(q[6] + n(0), n(4) - n(0))).unwrap();
            assert!(svg.contains(x.4) && svg.ends_with("</svg>") && n(12) == 0 && n(4) <= q[7] && text(icons + (s.first() + i) * ICON) == x.0);
        }
        assert_eq!((q[3], entry("icons/PuzzlePiece.svg")[12]), (s.entries.len() / ENTRY + all().count(), 1));
        if let Some(o) = std::env::var_os("CUTECORD_TEST_OUT") {
            // For a Discord that is where the file says.
            let (b, p) = s.place(pe.base, pe.base + 0x3100_0000).unwrap();
            let o = o.into_string().unwrap() + ".shapes";
            std::fs::write(&o, b).unwrap();
            std::fs::write(
                o + ".txt",
                p.iter().map(|x| format!("{:x} {}\n", x.rva, x.new.iter().map(|b| format!("{b:02x}")).collect::<String>())).collect::<String>(),
            )
            .unwrap();
        }
    }
}
