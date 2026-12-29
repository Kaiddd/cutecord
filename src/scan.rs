//! Finds things in Discord.exe by what they *are*, never by where they are.
//!
//! Every lookup starts from a string the client needs at runtime (an environment variable name, an
//! i18n key) and walks references from there, so ordinary recompiles don't invalidate it.
use anyhow::{bail, Context, Result};
use std::path::Path;

pub struct Section {
    pub name: String,
    pub rva: usize,
    pub vsize: usize,
    pub raw: usize,
    pub raw_size: usize,
}

pub struct Pe {
    map: memmap2::Mmap,
    pub sections: Vec<Section>,
    /// The address the file is written for.
    pub base: usize,
    /// Every call in the code, by what it calls: (target, site). Made when it's first needed.
    calls: std::sync::OnceLock<Vec<(u32, u32)>>,
}

fn u16_at(d: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?) as usize)
}
fn u32_at(d: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?) as usize)
}

/// Looks through a lot at once, on several cores. `find` gets a part and how much of it is its own (the rest is only there for
/// what goes on past the end), and gives back where things start and end in it. Not for what may repeat without a gap.
fn everywhere(d: &[u8], find: impl Fn(&[u8], usize) -> Vec<(usize, usize)> + Sync) -> Vec<(usize, usize)> {
    const MORE: usize = 1 << 12;
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(12);
    let step = d.len().div_ceil(threads).max(1 << 20);
    let parts: Vec<_> = std::thread::scope(|sc| {
        let find = &find;
        let hs: Vec<_> = (0..d.len()).step_by(step).map(|a| sc.spawn(move || (a, find(&d[a..d.len().min(a + step + MORE)], step)))).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut out: Vec<(usize, usize)> = vec![];
    // One after another, as if it had been a single look.
    for (a, v) in parts {
        for (x, y) in v {
            if out.last().is_none_or(|l| l.1 <= a + x) {
                out.push((a + x, a + y))
            }
        }
    }
    out
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct Patch {
    pub what: std::borrow::Cow<'static, str>,
    pub rva: usize,
    pub old: Vec<u8>,
    pub new: Vec<u8>,
}

impl Pe {
    pub fn open(path: &Path) -> Result<Self> {
        let f = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let map = unsafe { memmap2::Mmap::map(&f)? };
        let parse = || {
            let pe = u32_at(&map, 0x3c)?;
            if map.get(pe..pe + 4)? != b"PE\0\0" {
                return None;
            }
            let n = u16_at(&map, pe + 6)?;
            let table = pe + 24 + u16_at(&map, pe + 20)?;
            let sections = (0..n)
                .map(|i| {
                    let h = table + i * 40;
                    Some(Section {
                        name: String::from_utf8_lossy(map.get(h..h + 8)?).trim_end_matches('\0').to_string(),
                        vsize: u32_at(&map, h + 8)?,
                        rva: u32_at(&map, h + 12)?,
                        raw_size: u32_at(&map, h + 16)?,
                        raw: u32_at(&map, h + 20)?,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some((sections, u64::from_le_bytes(map.get(pe + 48..pe + 56)?.try_into().ok()?) as usize))
        };
        let (sections, base) = parse().context("not a 64-bit PE file")?;
        Ok(Self { map, sections, base, calls: Default::default() })
    }

    pub fn section(&self, name: &str) -> Result<(&Section, &[u8])> {
        let s = self.sections.iter().find(|s| s.name == name).with_context(|| format!("no {name} section"))?;
        let d = self.map.get(s.raw..s.raw + s.raw_size.min(s.vsize)).context("truncated section")?;
        Ok((s, d))
    }

    /// The font files of a family that are in the program: where, and how long.
    pub fn fonts(&self, family: &str) -> Vec<(usize, usize)> {
        let Ok((s, d)) = self.section(".rdata") else { return vec![] };
        let be = |o: usize, n: usize| d.get(o..o + n).map(|b| b.iter().fold(0usize, |a, b| a << 8 | *b as usize));
        let name: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let mut out = std::collections::BTreeMap::new();
        for at in memchr::memmem::find_iter(d, b"GDEF") {
            // One of the first entries of the table list, 12 bytes into the file.
            for i in 0..4 {
                let Some(o) = at.checked_sub(12 + 16 * i) else { break };
                if be(o, 4) != Some(0x10000) {
                    continue;
                }
                let n = be(o + 4, 2).unwrap_or(0);
                if !(8..=40).contains(&n) {
                    continue;
                }
                let tables: Vec<(&[u8], usize, usize)> = (0..n)
                    .filter_map(|t| {
                        let e = o + 12 + 16 * t;
                        Some((d.get(e..e + 4)?, be(e + 8, 4)?, be(e + 12, 4)?))
                    })
                    .collect();
                let len = tables.iter().map(|t| t.1 + t.2).max().unwrap_or(0);
                let named = tables
                    .iter()
                    .find(|t| t.0 == b"name")
                    .and_then(|t| d.get(o + t.1..o + t.1 + t.2))
                    .is_some_and(|b| memchr::memmem::find(b, &name).is_some());
                if named && len < 1 << 20 && o + len <= d.len() {
                    out.insert(d[o..o + len].to_vec(), (s.rva + o, len));
                }
            }
        }
        out.into_values().collect()
    }

    /// Where the address of an imported function is kept.
    pub fn import(&self, name: &str) -> Option<usize> {
        let u = |rva: usize| Some(u32::from_le_bytes(self.bytes(rva, 4)?.try_into().ok()?) as usize);
        let pe = u32_at(&self.map, 0x3c)?;
        let mut dll = u32_at(&self.map, pe + 24 + 120)?;
        loop {
            let (names, slots) = (u(dll)?, u(dll + 16)?);
            if slots == 0 {
                return None;
            }
            for i in 0.. {
                let e = u64::from_le_bytes(self.bytes(if names != 0 { names } else { slots } + i * 8, 8)?.try_into().ok()?);
                if e == 0 {
                    break;
                }
                if e >> 63 == 0 && self.bytes(e as usize + 2, name.len() + 1).is_some_and(|b| b[..name.len()] == *name.as_bytes() && b[name.len()] == 0) {
                    return Some(slots + i * 8);
                }
            }
            dll += 20;
        }
    }

    /// The displacements of every `call [rip+x]` through `slot`.
    pub fn calls_through(&self, slot: usize) -> Result<Vec<usize>> {
        let (s, d) = self.section(".text")?;
        Ok(memchr::memmem::find_iter(d, &[0xff, 0x15])
            .filter(|&i| i + 6 <= d.len() && (s.rva + i + 6) as i64 + i32::from_le_bytes(d[i + 2..i + 6].try_into().unwrap()) as i64 == slot as i64)
            .map(|i| s.rva + i + 2)
            .collect())
    }

    pub fn find_rdata(&self, needle: &[u8]) -> Result<Vec<usize>> {
        let (s, d) = self.section(".rdata")?;
        Ok(everywhere(d, |d, n| memchr::memmem::find_iter(d, needle).take_while(|o| *o < n).map(|o| (o, o + needle.len())).collect())
            .into_iter()
            .map(|m| s.rva + m.0)
            .collect())
    }

    /// `lea reg, [rip+x]` sites resolving to `target`.
    pub fn lea_refs(&self, target: usize) -> Result<Vec<usize>> {
        Ok(self.lea_refs_any(vec![target])?.into_iter().map(|r| r.0).collect())
    }

    /// The same for several targets at once: (site, target).
    pub fn lea_refs_any(&self, mut targets: Vec<usize>) -> Result<Vec<(usize, usize)>> {
        let (s, d) = self.section(".text")?;
        targets.sort_unstable();
        let (Some(&lo), Some(&hi)) = (targets.first(), targets.last()) else { return Ok(vec![]) };
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
        let step = d.len().div_ceil(threads);
        let mut out = std::thread::scope(|sc| {
            let targets = &targets;
            let hs: Vec<_> = (0..threads)
                .map(|t| {
                    sc.spawn(move || {
                        let (a, b) = (t * step, ((t + 1) * step).min(d.len().saturating_sub(7)));
                        (a..b)
                            .filter(|&i| (d[i] & 0xfb) == 0x48 && d[i + 1] == 0x8d && d[i + 2] & 0xc7 == 5)
                            .filter_map(|i| {
                                let to = ((s.rva + i + 7) as i64 + i32::from_le_bytes(d[i + 3..i + 7].try_into().unwrap()) as i64) as usize;
                                (to >= lo && to <= hi && targets.binary_search(&to).is_ok()).then_some((s.rva + i, to))
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            hs.into_iter().flat_map(|h| h.join().unwrap()).collect::<Vec<_>>()
        });
        out.sort_unstable();
        Ok(out)
    }

    pub fn is_code(&self, rva: usize) -> Result<bool> {
        let s = self.section(".text")?.0;
        Ok(rva >= s.rva && rva < s.rva + s.vsize)
    }
    /// Where a pattern is in the code.
    pub fn code_matches(&self, re: &regex::bytes::Regex) -> Result<Vec<usize>> {
        let (s, d) = self.section(".text")?;
        Ok(everywhere(d, |d, n| re.find_iter(d).map(|m| (m.start(), m.end())).take_while(|m| m.0 < n).collect()).into_iter().map(|m| s.rva + m.0).collect())
    }

    pub fn text_start(&self) -> Result<usize> {
        Ok(self.section(".text")?.0.rva)
    }

    /// Lists of icon names, each in the order of the icon numbers.
    pub fn icon_names(&self) -> Result<Vec<Vec<String>>> {
        let (_, d) = self.section(".rdata")?;
        let part = |b: u8| b == b' ' || b.is_ascii_alphanumeric();
        let mut out: Vec<Vec<String>> = memchr::memmem::find_iter(d, b" PuzzlePiece ")
            .map(|i| {
                let a = d[..i].iter().rposition(|b| !part(*b)).map_or(0, |a| a + 1);
                let b = d[i..].iter().position(|b| !part(*b)).map_or(d.len(), |b| i + b);
                String::from_utf8_lossy(&d[a..b]).split(' ').map(Into::into).collect()
            })
            .collect();
        out.retain(|l| l.len() > 100);
        Ok(out)
    }

    /// `call rel32` sites that target `f`.
    pub fn callers(&self, f: usize) -> Result<Vec<usize>> {
        let (s, d) = self.section(".text")?;
        let all = self.calls.get_or_init(|| {
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(12);
            let step = d.len().div_ceil(threads).max(1);
            let mut all: Vec<(u32, u32)> = std::thread::scope(|sc| {
                let hs: Vec<_> = (0..d.len())
                    .step_by(step)
                    .map(|a| {
                        sc.spawn(move || {
                            let mut v: Vec<_> = memchr::memchr_iter(0xe8, &d[a..d.len().min(a + step)])
                                .filter_map(|i| {
                                    let i = a + i;
                                    let to = (s.rva + i + 5) as i64 + i32::from_le_bytes(d.get(i + 1..i + 5)?.try_into().ok()?) as i64;
                                    (to >= s.rva as i64 && to < (s.rva + s.vsize) as i64).then_some((to as u32, (s.rva + i) as u32))
                                })
                                .collect();
                            v.sort_unstable();
                            v
                        })
                    })
                    .collect();
                hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
            });
            // Parts that are in order already.
            all.sort();
            all
        });
        let from = all.partition_point(|c| (c.0 as usize) < f);
        Ok(all[from..].iter().take_while(|c| c.0 as usize == f).map(|c| c.1 as usize).collect())
    }

    /// Start of the function containing `rva`, from the exception directory.
    pub fn function_start(&self, rva: usize) -> Result<usize> {
        let (_, d) = self.section(".pdata")?;
        let (mut lo, mut hi) = (0, d.len() / 12);
        while lo < hi {
            let m = (lo + hi) / 2;
            if u32_at(d, m * 12).unwrap() <= rva {
                lo = m + 1
            } else {
                hi = m
            }
        }
        if lo == 0 {
            bail!("no function covers {rva:#x}")
        }
        Ok(u32_at(d, (lo - 1) * 12).unwrap())
    }

    /// The function part covering `rva`.
    pub fn function_range(&self, rva: usize) -> Result<(usize, usize)> {
        let a = self.function_start(rva)?;
        let (_, d) = self.section(".pdata")?;
        let (mut lo, mut hi) = (0, d.len() / 12);
        while lo < hi {
            let m = (lo + hi) / 2;
            if u32_at(d, m * 12).unwrap() < a {
                lo = m + 1
            } else {
                hi = m
            }
        }
        Ok((a, u32_at(d, lo * 12 + 4).context("truncated function table")?))
    }

    /// `movss xmmN, [rip+x]` loading exactly `value`: (instruction, its displacement, N).
    fn float_loads(&self, value: f32) -> Result<Vec<(usize, usize, u8)>> {
        let (s, d) = self.section(".text")?;
        let (r, rd) = self.section(".rdata")?;
        Ok(memchr::memmem::find_iter(d, &[0x0f, 0x10])
            .filter_map(|i| {
                let rex = i >= 1 && d[i - 1] == 0x44;
                let start = i.checked_sub(1 + rex as usize)?;
                let m = *d.get(i + 2)?;
                if d[start] != 0xf3 || m & 0xc7 != 5 {
                    return None;
                }
                let to = (s.rva + i + 7) as i64 + i32::from_le_bytes(d.get(i + 3..i + 7)?.try_into().ok()?) as i64 - r.rva as i64;
                let b = rd.get(usize::try_from(to).ok()?..)?.get(..4)?;
                (b == value.to_le_bytes()).then_some((s.rva + start, s.rva + i + 3, (m >> 3 & 7) + if rex { 8 } else { 0 }))
            })
            .collect())
    }

    /// Where the first group of a pattern is that must be in the code exactly once.
    fn spot(&self, what: &str, re: &str) -> Result<usize> {
        let re = regex::bytes::Regex::new(&format!("(?s-u){re}"))?;
        let at = self.code_matches(&re)?;
        if at.len() != 1 {
            bail!("{what}: found {} places", at.len())
        }
        let c = re.captures(self.bytes(at[0], 256).context("at the end")?).context("cut off")?;
        Ok(at[0] + c.get(1).context("no group")?.start())
    }
    /// `minss a, b` where `a` is a maximum: made `movss a, b`, there is none. `at` is the byte that tells them apart.
    fn no_maximum(at: usize) -> Patch {
        Patch { what: "volume limit".into(), rva: at, old: vec![0x5d], new: vec![0x10] }
    }

    /// VolumeBooster: the user and stream volume sliders end at 200, and so does what they set. The sliders are
    /// in percent, everything after them in loudness (400% is 794), so only the sliders get another end.
    pub fn volume_patches(&self, multiplier: f32) -> Result<Vec<Patch>> {
        let new =
            self.find_rdata(&(crate::volume::NORMAL_MAX * multiplier).to_le_bytes())?.into_iter().find(|a| a % 4 == 0).context("volume: no constant to use")?;
        let loads = self.float_loads(crate::volume::NORMAL_MAX)?;
        let patch = |at: usize| Patch {
            what: "volume limit".into(),
            rva: at,
            old: self.bytes(at, 4).unwrap().into(),
            new: ((new as i64 - at as i64 - 4) as i32).to_le_bytes().into(),
        };
        // The setters: min(200), and shortly after that a division by 100.0 (the loudness curve).
        let clamps: Vec<Patch> = loads
            .iter()
            .filter(|l| {
                self.bytes(l.1 + 4, 3).is_some_and(|b| b[..2] == [0xf3, 0x0f] && b[2] == 0x5d)
                    && self.bytes(l.1 + 4, 64).is_some_and(|b| {
                        b.windows(4).enumerate().any(|(i, w)| {
                            w == [0xf2, 0x0f, 0x5e, 0x05] && {
                                let at = l.1 + 4 + i + 8;
                                let to = at as i64 + i32::from_le_bytes(b.get(i + 4..i + 8).map_or([0; 4], |x| x.try_into().unwrap())) as i64;
                                self.bytes(to as usize, 8) == Some(&100f64.to_le_bytes())
                            }
                        })
                    })
            })
            .map(|l| Self::no_maximum(l.1 + 6))
            .collect();
        // The sliders: whatever the code naming "User Volume" calls, and the small wrappers passing 200 as the maximum.
        let mut parts = vec![];
        for a in self.find_rdata(b"User VolumeUSER_VOLUMEuser-volume")? {
            for off in [0, 11, 22] {
                for r in self.lea_refs(a + off)? {
                    let f = self.function_range(r)?;
                    if !parts.contains(&f) {
                        parts.push(f)
                    }
                }
            }
        }
        let mut callees = std::collections::HashSet::new();
        for (a, b) in parts {
            let d = self.bytes(a, b - a).unwrap_or_default();
            for i in memchr::memchr_iter(0xe8, d) {
                if let Some(x) = d.get(i + 1..i + 5) {
                    callees.insert((a + i + 5) as i64 + i32::from_le_bytes(x.try_into().unwrap()) as i64);
                }
            }
        }
        let sliders: Vec<Patch> = loads
            .iter()
            .filter(|l| l.2 == 2 && self.function_range(l.0).is_ok_and(|(a, b)| callees.contains(&(a as i64)) || b - a < 64))
            .map(|l| patch(l.1))
            .collect();
        if !(1..=4).contains(&clamps.len()) || !(1..=6).contains(&sliders.len()) {
            bail!("volume limit: found {} setters and {} sliders", clamps.len(), sliders.len())
        }
        // Loudness back to percent, for where a slider starts: min(200.0), which is all that's left to do there.
        let percent = self.spot(
            "volume in percent",
            r"\x48\x83\xec\x28\x0f\x28\xc8\x0f\x57\xc0\x0f\x2e\xc1\x73..{60,110}?(\xf2\x0f\x5d\x05....)\xf2\x0f\x5a\xc0\x48\x83\xc4\x28\xc3",
        )?;
        let percent =
            Patch { what: "volume limit".into(), rva: percent, old: self.bytes(percent, 8).unwrap().into(), new: vec![0x0f, 0x1f, 0x84, 0, 0, 0, 0, 0] };
        // The slider in a stream's corner: what's drawn, what dragging sets, and its arrow keys.
        let drawn = self.spot("stream slider", r"\x0f\x2e.\x41.....\x44\x0f\x42.\xf3\x0f\x5e\x05(....)\x0f\x28\xf8")?;
        let dragged = self.spot("stream slider", r"\xf3\x0f\x5d\xf7.{6}\xe8....\x49\x89\xc6\x49\x89\xd7\xf3\x0f\x59\x35(....)\x0f\x28\xc6\xe8")?;
        let keys = self.spot(
            "volume keys",
            r"\xe8....\x0f\x28\xf0.{0,16}?\xf3\x0f\x58\x35....\xf3\x0f\x5d\x35(....)\xeb.\xf3\x0f\x58\x35....\x0f\x57\xc0\xf3\x0f\x5f\xf0",
        )?;
        // What a call keeps of a user's volume, and what it hands on.
        let call = self.spot("volume in calls", r"\x0f\x57\xd2\xf3\x0f\x5f\xd1\xf3\x0f\x10\x05....\xf3\x0f(\x5d)\xc2\x0f\x2e\xc0\x7a.\x0f\x2e\x81")?;
        let on = self.spot("volume in calls", r"\x0f\x57\xc9\xf3\x0f\x5f\xc8\xf3\x0f\x10\x35....\xf3\x0f(\x5d)\xf1\x48\xc7\x44\x24.\x01")?;
        Ok([clamps, sliders, vec![percent, patch(drawn), patch(dragged), patch(keys), Self::no_maximum(call), Self::no_maximum(on)]].concat())
    }

    /// VolumeBooster: the module that plays calls makes nothing louder than twice either. The way in, then where it's
    /// set for someone who is talking, for someone who joins, and for someone whose sound comes later.
    pub fn loudness_patches(&self) -> Result<Vec<Patch>> {
        [
            r"\x0f\x57\xc9\xf3\x0f\x5f\xc8\xf3\x0f\x10\x05....\xf3\x0f(\x5d)\xc1\xf3\x0f\x5e\x05....\xc3",
            r"\xf3\x0f\x5f\xc6\xf3\x0f\x10\x35....\xf3\x0f(\x5d)\xf0\xf3\x0f\x11\xb6..\xff\xff",
            r"\xf3\x0f\x5f\x89..\xff\xff\xf3\x0f\x10\x05....\xf3\x0f(\x5d)\xc1\x0f\xb6\x89..\xff\xff",
            r"\xf3\x0f\x5f\x85....\x48\x8b\x0f\xf3\x0f\x10\x0d....\xf3\x0f(\x5d)\xc8\x48\x83\xc1.\xe8",
        ]
        .iter()
        .map(|re| self.spot("loudness", re).map(Self::no_maximum))
        .collect()
    }

    /// DisableCallIdle: when the timer for being alone in a call fires, Discord checks that you still
    /// are. Make that check say no.
    pub fn call_idle_patch(&self) -> Result<Vec<Patch>> {
        let mut out = vec![];
        for a in self.find_rdata(b"call_idle_disconnect")? {
            for r in self.lea_refs(a)? {
                let (f, _) = self.function_range(r)?;
                let d = self.bytes(f, r - f).unwrap_or_default();
                // call; (nop); cmp rax, 1; jne
                for i in memchr::memmem::find_iter(d, &[0x48, 0x83, 0xf8, 0x01, 0x0f, 0x85]) {
                    if i >= 6 && (d[i - 5] == 0xe8 || d[i - 6] == 0xe8) {
                        out.push(Patch { what: "call idle".into(), rva: f + i + 4, old: vec![0x0f, 0x85], new: vec![0x90, 0xe9] })
                    }
                }
            }
        }
        if out.len() != 1 {
            bail!("call idle: found {} checks", out.len())
        }
        Ok(out)
    }

    /// NoF1: Discord's list of shortcuts opens the Help Center with Ctrl+Shift+H and F1. There are a few
    /// copies of that list; F1 comes last in it, so each is made one shorter.
    pub fn f1_patch(&self) -> Result<Vec<Patch>> {
        let mut out = vec![];
        for a in self.find_rdata(b"TOGGLE_HELP")? {
            let name = [((self.base + a) as u64).to_le_bytes(), 11u64.to_le_bytes()].concat();
            // The name, maybe a function, then the keys: address and count.
            for u in self.find_rdata(&name)? {
                for at in [u + 16, u + 24] {
                    let (Some(keys), Some(n @ 2..=8)) = (self.u64_at(at).and_then(|k| k.checked_sub(self.base)), self.u64_at(at + 8)) else { continue };
                    if self.text_at(keys + (n - 1) * 16) == Some(b"f1") {
                        out.push(Patch { what: "F1".into(), rva: at + 8, old: vec![n as u8], new: vec![n as u8 - 1] });
                        break;
                    }
                }
            }
        }
        if !(1..=8).contains(&out.len()) {
            bail!("F1: found {} shortcut lists", out.len())
        }
        Ok(out)
    }

    /// DisableHardwareAcceleration: Direct3D's names for "decode H.264/H.265/AV1/VP9 on the GPU".
    /// With names no driver knows, the engine finds no hardware decoder and uses its software ones.
    pub fn video_decoder_patches(&self) -> Result<Vec<Patch>> {
        let id = |a: u32, b: u16, c: u16, d: [u8; 8]| [&a.to_le_bytes()[..], &b.to_le_bytes(), &c.to_le_bytes(), &d].concat();
        let ids = [
            id(0x1b81be68, 0xa0c7, 0x11d3, [0xb9, 0x84, 0x00, 0xc0, 0x4f, 0x2e, 0x73, 0xc5]),
            id(0x5b11d51b, 0x2f4c, 0x4452, [0xbc, 0xc3, 0x09, 0xf2, 0xa1, 0x16, 0x0c, 0xc0]),
            id(0xb8be4ccb, 0xcf53, 0x46ba, [0x8d, 0x59, 0xd6, 0xb8, 0xa6, 0xda, 0x5d, 0x2a]),
            id(0x463707f8, 0xa1d0, 0x4585, [0x87, 0x6d, 0x83, 0xaa, 0x6d, 0x60, 0xb8, 0x9e]),
        ];
        let mut out = vec![];
        for i in ids {
            for rva in self.find_rdata(&i)? {
                let mut new = i.clone();
                new[8..].fill(0xcc);
                out.push(Patch { what: "video decoders".into(), rva, old: i.clone(), new })
            }
        }
        if out.is_empty() {
            bail!("no video decoder ids")
        }
        Ok(out)
    }

    pub fn bytes(&self, rva: usize, len: usize) -> Option<&[u8]> {
        let s = self.sections.iter().find(|s| rva >= s.rva && rva + len <= s.rva + s.raw_size)?;
        self.map.get(rva - s.rva + s.raw..rva - s.rva + s.raw + len)
    }

    /// The client reads its server addresses from `LIBDISCORD_*` variables, but shipped builds pass
    /// `allow_overrides = false`. Find that argument and make it `true`.
    pub fn endpoint_override_patch(&self) -> Result<Patch> {
        let anchors = self.find_rdata(b"LIBDISCORD_ENV")?;
        let mut hits = vec![];
        for a in anchors {
            for r in self.lea_refs(a)? {
                for c in self.callers(self.function_start(r)?)? {
                    // xor r8d,r8d right before the call == `false`
                    let old = [0x45u8, 0x31, 0xc0];
                    if self.bytes(c - 3, 3) == Some(&old) {
                        let p = Patch { what: "endpoint overrides".into(), rva: c - 3, old: old.into(), new: vec![0x41, 0xb0, 0x01] };
                        if !hits.contains(&p) {
                            hits.push(p)
                        }
                    }
                }
            }
        }
        match hits.len() {
            1 => Ok(hits.remove(0)),
            n => bail!("expected one endpoint gate, found {n}; this Discord build needs a cutecord update"),
        }
    }

    /// Crash reports go straight to Sentry, not through the API. Same-length, never-resolving hostnames
    /// keep them on this PC, along with the client-integrity report they carry. The second line behind
    /// the switch in `crashes`; the reporter Discord starts gets its address from here too.
    pub fn crash_report_patches(&self) -> Result<Vec<Patch>> {
        let (s, d) = self.section(".rdata")?;
        let re = regex::bytes::Regex::new(r"o\d+\.ingest(\.[a-z]{2})?\.sentry\.io").unwrap();
        let out: Vec<Patch> = re
            .find_iter(d)
            .map(|m| {
                let mut new = vec![b'x'; m.len()];
                let end = m.len() - b".invalid".len();
                new[end..].copy_from_slice(b".invalid");
                Patch { what: "crash reports".into(), rva: s.rva + m.start(), old: m.as_bytes().into(), new }
            })
            .collect();
        if out.is_empty() {
            bail!("no crash report address found")
        }
        Ok(out)
    }

    /// The loading lines sit in one run of text: `...LOADING_LINE_14<text>LOADING_LINE_15<text>...`,
    /// each followed by its key. Texts are replaced in place, padded to their old length. `preset` adds
    /// cutecord's own quotes, `discords` leaves Discord's in too, each line as likely as any other.
    /// `events` is for the one line that belongs to an event (the only one this client has).
    pub fn loading_line_patches(&self, quotes: &[String], preset: bool, discords: bool, events: bool) -> Result<Vec<Patch>> {
        let mut quotes: Vec<&str> =
            quotes.iter().map(|q| q.trim()).chain(crate::settings::QUOTES.iter().copied().filter(|_| preset)).filter(|q| !q.is_empty()).collect();
        if quotes.is_empty() {
            if discords {
                return Ok(vec![]);
            }
            quotes.push("Did you really disable all loading quotes? What a buffoon you are...");
        }
        let (s, d) = self.section(".rdata")?;
        let key = regex::bytes::Regex::new(r"(?:ACCESSIBILITY_)?LOADING_(?:LINE|TIP|KEYBIND_TIP)_\d+|[A-Z_]+_EASTER_EGG_LOADING_LINE").unwrap();
        let mut out = vec![];
        let mut seen = std::collections::HashSet::new();
        let keys: Vec<_> = key.find_iter(d).map(|m| (m.start(), m.end(), m.as_bytes().ends_with(b"_EGG_LOADING_LINE"))).collect();
        for w in keys.windows(2) {
            let (a, b) = (w[0].1, w[1].0);
            if w[1].2 && !events {
                continue;
            }
            let Some(text) = d.get(a..b) else { continue };
            // Only plain sentences: anything with placeholders or hooks is parsed by the client.
            let plain = (12..200).contains(&text.len()) && std::str::from_utf8(text).is_ok_and(|t| !t.contains(['{', '$', '[', '\0', '_']) && t.contains(' '));
            if !plain || !seen.insert(a) {
                continue;
            }
            let fits: Vec<&&str> = quotes.iter().filter(|q| q.len() <= text.len() && !q.contains(['{', '}', '$', '[', '<', '\''])).collect();
            let Some(q) = fits.get(out.len() % fits.len().max(1)) else { continue };
            let mut new = q.as_bytes().to_vec();
            new.resize(text.len(), b' ');
            out.push(Patch { what: "loading line".into(), rva: s.rva + a, old: text.into(), new });
        }
        if out.is_empty() {
            bail!("no loading lines found")
        }
        if discords {
            let (n, ours) = (out.len(), out.len() * quotes.len() / (out.len() + quotes.len()));
            let mut i = 0;
            out.retain(|_| {
                i += 1;
                i * ours / n > (i - 1) * ours / n
            });
        }
        Ok(out)
    }

    /// Names of the experiments that decide who may use the native client.
    pub fn rollout_experiments(&self) -> Result<Vec<String>> {
        let (_, d) = self.section(".rdata")?;
        let re = regex::bytes::Regex::new(r"20\d\d-\d\d-phoenix-(?:rollout|app-access)(?:-desktop)?").unwrap();
        let v: std::collections::BTreeSet<String> = re.find_iter(d).map(|m| String::from_utf8_lossy(m.as_bytes()).into()).collect();
        if v.is_empty() {
            bail!("no rollout experiment found")
        }
        Ok(v.into_iter().collect())
    }

    /// The experiment that turns on Discord's own voice message recorder.
    pub fn recorder_experiment(&self) -> Option<String> {
        let (_, d) = self.section(".rdata").ok()?;
        let re = regex::bytes::Regex::new(r"20\d\d-\d\d-[a-z-]*voice-message-recording").unwrap();
        re.find(d).map(|m| String::from_utf8_lossy(m.as_bytes()).into())
    }

    pub fn u64_at(&self, rva: usize) -> Option<usize> {
        Some(u64::from_le_bytes(self.bytes(rva, 8)?.try_into().ok()?) as usize)
    }
    /// A text the program points to: address, then length.
    fn text_at(&self, rva: usize) -> Option<&[u8]> {
        self.bytes(self.u64_at(rva)?.checked_sub(self.base)?, self.u64_at(rva + 8).filter(|n| *n < 1024)?)
    }

    /// The functions that mention a source file (for their error messages).
    pub fn users_of_file(&self, name: &str) -> Result<Vec<usize>> {
        let (s, d) = self.section(".rdata")?;
        let (lo, hi) = (self.base + s.rva, self.base + s.rva + d.len());
        let q = |o: usize| u64::from_le_bytes(d[o..o + 8].try_into().unwrap()) as usize;
        let at = (0..d.len().saturating_sub(24))
            .step_by(8)
            .filter(|&o| {
                let p = q(o);
                p >= lo && p < hi && {
                    let n = q(o + 8);
                    n > name.len() && n < 400 && d.get(p - lo..p - lo + n).is_some_and(|t| t.ends_with(name.as_bytes()))
                }
            })
            .map(|o| s.rva + o)
            .collect();
        let mut f = self.lea_refs_any(at)?.into_iter().map(|r| self.function_start(r.0)).collect::<Result<Vec<_>>>()?;
        f.sort_unstable();
        f.dedup();
        Ok(f)
    }

    /// ColorSighted: Discord's pictures are listed as (name, picture number). Every status gets the
    /// number of the round one; their colours aren't part of the picture.
    pub fn status_patches(&self) -> Result<Vec<Patch>> {
        let (s, d) = self.section(".rdata")?;
        let mut out = vec![];
        for name in self.find_rdata(b"mana/status-online.svg")? {
            for at in memchr::memmem::find_iter(d, &((self.base + name) as u64).to_le_bytes()).map(|o| s.rva + o) {
                let Some(round) = self.bytes(at + 16, 8) else { continue };
                // The list is sorted by name, so the others are close.
                for e in (0..64).flat_map(|i| [Some(at + i * 24), at.checked_sub(i * 24)]).flatten() {
                    let other = matches!(
                        self.text_at(e),
                        Some(b"mana/status-idle.svg" | b"mana/status-dnd.svg" | b"mana/status-offline.svg" | b"mana/status-streaming.svg")
                    );
                    if other {
                        out.push(Patch { what: "status icons".into(), rva: e + 16, old: self.bytes(e + 16, 8).context("no number")?.into(), new: round.into() })
                    }
                }
            }
        }
        if !(3..=8).contains(&out.len()) {
            bail!("status icons: found {}", out.len())
        }
        // The dots on avatars are drawn by code: `mov reg, status` for the shape, then `status == online` for the phone.
        let (n, mut dots) = (out.len(), vec![]);
        for f in self.users_of_file("avatar_status.rs")? {
            let d = self.bytes(f, 0x120).unwrap_or_default();
            for i in 0..d.len().saturating_sub(16) {
                let (r, high) = match d[i..i + 3] {
                    [0x44, 0x89, m] if m & 0xf8 == 0xc0 => (m & 7, false),
                    [0x45, 0x89, m] if m & 0xf8 == 0xc0 => (m & 7, true),
                    _ => continue,
                };
                if d[i + 3..i + 12].windows(3).any(|w| w == [0x45, 0x84, 0xc0]) && d[i + 3..i + 16].windows(2).any(|w| w == [0x0f, 0x94]) {
                    let zero = 0xc0 | r << 3 | r;
                    dots.push(Patch {
                        what: "status dots".into(),
                        rva: f + i,
                        old: d[i..i + 3].into(),
                        new: if high { vec![0x45, 0x31, zero] } else { vec![0x31, zero, 0x90] },
                    });
                }
            }
        }
        if dots.len() != 1 {
            bail!("status icons: found {} pictures and {} dots", n, dots.len())
        }
        out.extend(dots);
        // That was the dot while it changes. At rest, the function next to the one with the headset's outline picks
        // the shape: `movzx eax, dl` (the status), then a jump through a table.
        let mut rest = vec![];
        for f in self.users_of(b"M15.55 5a5.5 5.5 0 0 1 5.15 3.67h.3a2 2 0 0 1 2 2v3.18")? {
            let (a, b) = self.function_range(f)?;
            let d = self.bytes(a, b - a).context("function outside the file")?;
            for i in memchr::memchr_iter(0xe8, d).filter(|&i| i + 5 <= d.len()) {
                let Some(to) = (a + i + 5).checked_add_signed(i32::from_le_bytes(d[i + 1..i + 5].try_into().unwrap()) as isize) else { continue };
                let Some(c) = self.bytes(to, 0x80) else { continue };
                // movzx eax, dl; lea rcx, [table]; movsxd rax, [rcx+rax*4]; add rax, rcx; jmp rax
                let Some(j) = c
                    .windows(19)
                    .position(|w| w.starts_with(&[0x0f, 0xb6, 0xc2, 0x48, 0x8d, 0x0d]) && w[10..] == [0x48, 0x63, 0x04, 0x81, 0x48, 0x01, 0xc8, 0xff, 0xe0])
                else {
                    continue;
                };
                if !rest.contains(&(to + j)) {
                    rest.push(to + j)
                }
            }
        }
        if rest.len() != 1 {
            bail!("status icons: found {} shapes", rest.len())
        }
        out.push(Patch { what: "status shape".into(), rva: rest[0], old: vec![0x0f, 0xb6, 0xc2], new: vec![0x31, 0xc0, 0x90] });
        Ok(out)
    }

    /// PlatformIndicators: Discord's phone instead of the dot on avatars, which only people get who are online, for everybody who
    /// is on a phone (and neither online on a computer nor in VR), in the colour of their status. `round` is with ColorSighted.
    pub fn phone_patches(&self, round: bool) -> Result<Vec<Patch>> {
        let hex = |s: &str| (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..][..2], 16).unwrap()).collect::<Vec<u8>>();
        let one = |re: &str, inside: Option<usize>| -> Result<(usize, Vec<Vec<u8>>)> {
            let re = regex::bytes::Regex::new(&format!("(?s-u){re}"))?;
            let (from, d) = match inside {
                Some(f) => {
                    let (a, b) = self.function_range(f)?;
                    (a, self.bytes(a, b - a).context("no code")?)
                }
                None => {
                    let (s, d) = self.section(".text")?;
                    (s.rva, d)
                }
            };
            let mut v = re.captures_iter(d);
            let (Some(c), None) = (v.next(), v.next()) else { bail!("phones on avatars: not found") };
            Ok((from + c.get(0).unwrap().start(), c.iter().map(|x| x.map_or(vec![], |x| x.as_bytes().into())).collect()))
        };
        let int = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap()) as isize;
        let mut out = vec![];
        let mut add = |rva: usize, old: Vec<u8>, new: Vec<u8>| {
            assert_eq!(old.len(), new.len());
            out.push(Patch { what: "phones on avatars".into(), rva, old, new })
        };
        // The dot while it changes, from (.., size, status, phone, typing): mov ebx, status; mov rsi, rcx; test status; sete dil, which
        // is then only about the phone. The status counts as online if there's a phone: mov rsi, rcx; lea ebx, [phone - 1]; and bl, status; mov dil, 1.
        // ColorSighted does that for everybody.
        let dots = self
            .users_of_file("avatar_status.rs")?
            .into_iter()
            .filter_map(|f| {
                one(r"\x44\x89\xc3\x48\x89\xce\x45\x84\xc0\x40\x0f\x94\xc7\x0f\xb6\xc2.{300,900}\x44\x20\xcf\x40\x20\xc7\x40\x84\xff", Some(f))
                    .ok()
                    .map(|x| (f, x.0))
            })
            .collect::<Vec<_>>();
        let [(dot, at)] = dots[..] else { bail!("phones on avatars: found {} dots", dots.len()) };
        if !round {
            add(at, hex("4489c34889ce4584c0400f94c7"), hex("4889ce418d59ff4420c340b701"))
        }
        // What makes an avatar: where it has whether somebody is on a phone and in VR, and what it does with it:
        // mov eax, 2; test vr; jne; mov eax, [phone]; xor ecx, ecx; cmp [status], 0; mov [typing], 0; cmovne eax, ecx.
        let mut avatars: Vec<usize> = self.callers(dot)?.into_iter().map(|c| self.function_start(c)).collect::<Result<_>>()?;
        avatars.dedup();
        let [avatar] = avatars[..] else { bail!("phones on avatars: found {} avatars", avatars.len()) };
        let (_, c) = one(r"\x49\x8d\x8e(....)\x49\x8d\x86(....)\x49\x8d\x96(....)", Some(avatar))?;
        let phone = int(&c[1]);
        if (int(&c[2]), int(&c[3])) != (phone + 1, phone + 2) {
            bail!("phones on avatars: avatars look different")
        }
        let (at, c) =
            one(r"\xb8\x02\x00\x00\x00\x45\x84\xff\x75\x02\x8b\x01\x31\xc9(\x80\xbd....\x00)(\xc7\x85....\x00\x00\x00\x00)\x0f\x45\xc1", Some(avatar))?;
        // mov eax, [phone]; test vr; je; xor eax, eax; cmp [status], 0; sete al; add eax, eax; mov [typing], 0
        add(at, c[0].clone(), [hex("8b014584ff740e31c0"), c[1].clone(), hex("0f94c001c0"), c[2].clone(), hex("0f1f00")].concat());
        // The dot at rest, next to the one with the headset: with a phone, mov rcx, rsi; movaps xmm2, xmm3; mov phone, 1; call.
        let heads = self.users_of(b"M15.55 5a5.5 5.5 0 0 1 5.15 3.67h.3a2 2 0 0 1 2 2v3.18")?;
        let [head] = heads[..] else { bail!("phones on avatars: found {} headsets", heads.len()) };
        // movzx eax, what; lea rcx, [table]; movsxd rax, [rcx + rax * 4]; add rax, rcx; jmp rax
        let (table, t) = one(r"\x41\x0f\xb6\xc0\x48\x8d\x0d(....)\x48\x63\x04\x81\x48\x01\xc8\xff\xe0", Some(head))?;
        let table = (table + 11).wrapping_add_signed(int(&t[1]));
        let (at, _) = one(r"\x48\x89\xf1\x0f\x28\xd3\x41\xb1\x01\xe8", Some(head))?;
        // Its address is in rax, so that can say there's a phone, too: push rsi; pop rcx; movaps xmm2, xmm3; xor edx, edx; xchg eax, r9d.
        if at & 0xff == 0 || self.bytes(table + 4, 4).map(|b| table.wrapping_add_signed(int(b))) != Some(at) {
            bail!("phones on avatars: shapes look different")
        }
        add(at, hex("4889f10f28d341b101"), hex("56590f28d331d24191"));
        // Whether somebody is on a phone: that one is online, there is no computer or none that's online, and the same for VR.
        // cmp [phone], 0; je; xor eax, eax; and cmp [computer], 0; je; cmp [vr], 0; setne al. 0xff is none.
        let (at, _) = one(r"\x41\x80\x7d\xf9\x00\x74.\x31\xc0.{20,60}\x41\x80\x7d\xf8\x00\x74.\x41\x80\x7d\xfc\x00\x0f\x95\xc0\xeb", None)?;
        // Some that ask it put the answer right into an avatar: mov [.. + phone], al.
        let is = self.function_start(at)?;
        let sets = [vec![0x88, 0x82], (phone as i32).to_le_bytes().into()].concat();
        if !self.callers(is)?.iter().any(|c| self.bytes(*c, 0x60).is_some_and(|d| memchr::memmem::find(d, &sets).is_some())) {
            bail!("phones on avatars: nothing asks for them")
        }
        let jump = self.bytes(at + 6, 1).context("no code")?[0];
        add(at, vec![0x41, 0x80, 0x7d, 0xf9, 0, 0x74, jump], vec![0x41, 0x80, 0x7d, 0xf9, 0xff, 0x75, jump]);
        Ok(out)
    }

    /// NoOnboardingDelay: the first `sleep(3 seconds)` in the onboarding's source file is its welcome screen.
    pub fn onboarding_patch(&self) -> Result<Vec<Patch>> {
        let (s, d) = self.section(".text")?;
        let mut hits = vec![];
        // mov r8d, 3; xor r9d, r9d; call
        for i in memchr::memmem::find_iter(d, &[0x41, 0xb8, 3, 0, 0, 0, 0x45, 0x31, 0xc9, 0xe8]) {
            // Just before, the place in the source is loaded: its file, line and column.
            let Some(l) = (i.saturating_sub(40)..i).rev().find(|&l| d[l..].starts_with(&[0x48, 0x8d, 0x05])) else { continue };
            let Some(place) = (s.rva + l + 7).checked_add_signed(i32::from_le_bytes(d[l + 3..l + 7].try_into().unwrap()) as isize) else { continue };
            if self.text_at(place).is_some_and(|f| f.ends_with(b"onboarding_flow.rs")) {
                hits.push((self.bytes(place + 16, 4).and_then(|b| u32_at(b, 0)), s.rva + i + 2))
            }
        }
        let rva = hits.into_iter().min().context("onboarding: no delay found")?.1;
        Ok(vec![Patch { what: "onboarding delay".into(), rva, old: vec![3], new: vec![0] }])
    }

    /// The functions using a text of the client.
    pub fn users_of(&self, text: &[u8]) -> Result<Vec<usize>> {
        let at = self.find_rdata(text)?;
        let mut f = self.lea_refs_any(at)?.into_iter().map(|r| self.function_start(r.0)).collect::<Result<Vec<_>>>()?;
        f.sort_unstable();
        f.dedup();
        Ok(f)
    }

    /// Where a `jcc rel32` or `jcc rel8` at the start of `d` (its address is `at`) goes, and its length.
    fn jump(d: &[u8], at: usize) -> Option<(usize, usize)> {
        let (n, to) = match d {
            [0x0f, 0x84 | 0x85, a, b, c, e, ..] => (6, i32::from_le_bytes([*a, *b, *c, *e])),
            [0x74 | 0x75, a, ..] => (2, *a as i8 as i32),
            _ => return None,
        };
        Some(((at + n).checked_add_signed(to as isize)?, n))
    }

    /// ForceOwnerCrown: the member list has no crown for the owner if one of the server's roles is shown
    /// separately and has Administrator. The loop that looks for one never finds any.
    pub fn crown_patch(&self) -> Result<Vec<Patch>> {
        // test rax, rax; sete cl; test rdx, rdx; sete al; or al, cl; jne done; cmp byte [rdx + hoist], 1; jne next;
        // mov rcx, [rdx + permissions]; and ecx, 8; je next; done: mov rdx, [rsi + owner]; movzx eax, al
        let re = regex::bytes::Regex::new(
            r"(?s-u)\x48\x85\xc0\x0f\x94\xc1\x48\x85\xd2\x0f\x94\xc0\x08\xc8\x75\x12\x80\xba....\x01\x75.\x48\x8b\x4a.\x83\xe1\x08\x74.\x48\x8b\x96....\x0f\xb6\xc0",
        )?;
        let v = self.code_matches(&re)?;
        let [at] = v[..] else { bail!("owner crown: found {} checks", v.len()) };
        let d = self.bytes(at, 34).context("owner crown: no code")?;
        let (Some(a), Some(b)) = (Self::jump(&d[23..], at + 23), Self::jump(&d[32..], at + 32)) else { bail!("owner crown: no loop") };
        if a.0 != b.0 || a.0 >= at {
            bail!("owner crown: not a loop")
        }
        Ok(vec![Patch { what: "owner crown".into(), rva: at + 32, old: vec![0x74], new: vec![0xeb] }])
    }

    /// The one place with this code, and what replaces its `old` bytes at `from`.
    fn one(&self, what: &'static str, code: &str, from: usize, old: &[u8], new: &[u8]) -> Result<Vec<Patch>> {
        let v = self.code_matches(&regex::bytes::Regex::new(code)?)?;
        let [at] = v[..] else { bail!("{what}: found {} checks", v.len()) };
        if self.bytes(at + from, old.len()) != Some(old) {
            bail!("{what}: other code")
        }
        Ok(vec![Patch { what: what.into(), rva: at + from, old: old.into(), new: new.into() }])
    }
    /// ShowHiddenThings, timeout icons in chat: the end of "timed out until, if you may time them out", which
    /// asks for MODERATE_MEMBERS (`missing == -1; sete al`). The answer is always yes.
    pub fn timeout_patch(&self) -> Result<Vec<Patch>> {
        self.one(
            "timeout icons",
            r"(?s-u)\x49\xb8\x00\x00\x00\x00\x00\x01\x00\x00.{9}\xe8....\x48\x89\xc1\x31\xc0\x48\x83\xf9\xff\x0f\x94\xc0\xeb\x02\x31\xc0",
            33,
            &[0x0f, 0x94, 0xc0],
            &[0xb0, 1, 0x90],
        )
    }
    /// ShowHiddenThings, paused invites in the server list: only shown with MANAGE_GUILD (`test al, 0x20; jne`).
    pub fn invites_paused_patch(&self) -> Result<Vec<Patch>> {
        self.one("paused invites", r"(?s-u)\x41\xb1\x01\xe8....\xa8\x20\x75.\x31\xc0\x0f\x28", 10, &[0x75], &[0xeb])
    }
    /// ShowHiddenThings, "Open in Mod View": the function that asks for one of the permissions it takes.
    pub fn mod_view_patch(&self) -> Result<Vec<Patch>> {
        self.one(
            "mod view",
            r"(?s-u)\x48\xb9\x2e\x00\x00\x18\x00\x01\x00\x00\x48\x85\xc8\x0f\x95\xc0\x48\x83\xc4.\xc3",
            13,
            &[0x0f, 0x95, 0xc0],
            &[0xb0, 1, 0x90],
        )
    }

    /// ShowHiddenThings: the same button on your own profile. `own | busy; jne none`, and where Discord then takes for granted
    /// that it isn't your own.
    pub fn own_mod_view_patch(&self) -> Result<Vec<Patch>> {
        const WHAT: &str = "mod view on yourself";
        // mov dil, [own]; mov eax, esi; or al, dil; test al, 1; jne none; cmp [server], 1; jne no server
        let v = self.code_matches(&regex::bytes::Regex::new(r"(?s-u)\x40\x8a\xb9....\x89\xf0\x40\x08\xf8\xa8\x01\x0f\x85....\x41\x83\x7d\x00\x01\x0f\x85")?)?;
        let [at] = v[..] else { bail!("{WHAT}: found {} checks", v.len()) };
        let to = |i: usize| Some((at + i + 4).checked_add_signed(i32::from_le_bytes(self.bytes(at + i, 4)?.try_into().ok()?) as isize)?);
        let (Some(none), Some(no_server)) = (to(16), to(27)) else { bail!("{WHAT}: no code") };
        // Without a server: xor edi, edi; xor esi, esi; then what `none` does, [the button] = 0.
        if none != no_server + 4 || self.bytes(no_server, 6) != Some(&[0x31, 0xff, 0x31, 0xf6, 0xc7, 0x85]) {
            bail!("{WHAT}: another end")
        }
        // With one: the same, after the permission was asked for, and nothing before that changes edi.
        let d = self.bytes(at + 31, no_server.saturating_sub(at + 31).min(0x100)).context("no code")?;
        let Some(i) = d.windows(7).position(|w| w == [0x31, 0xff, 0x31, 0xf6, 0x48, 0x8b, 0x8d]) else { bail!("{WHAT}: another way") };
        let patch = |rva: usize, old: &[u8]| Patch { what: WHAT.into(), rva, old: old.into(), new: vec![0x90; old.len()] };
        Ok(vec![patch(at + 9, &[0x40, 0x08, 0xf8]), patch(at + 31 + i, &[0x31, 0xff]), patch(no_server, &[0x31, 0xff])])
    }

    /// NoUnblockToJump: the code that jumps to a message asks "is the author blocked", then either opens
    /// "Unblock to jump" or goes on. Make it always go on.
    pub fn unblock_to_jump_patch(&self) -> Result<Vec<Patch>> {
        let mut out = vec![];
        for f in self.users_of(b"UNBLOCK_TO_JUMP_TITLE")? {
            for c in self.callers(f)? {
                let d = self.bytes(c, 0x60).unwrap_or_default();
                // cmp reg, -1; je
                if let Some(i) = d.windows(6).position(|w| matches!(w, [0x48 | 0x49, 0x83, 0xf8..=0xff, 0xff, 0x0f, 0x84])) {
                    out.push(Patch { what: "unblock to jump".into(), rva: c + i + 4, old: vec![0x0f, 0x84], new: vec![0x90, 0xe9] })
                }
            }
        }
        if out.len() != 1 {
            bail!("unblock to jump: found {} checks", out.len())
        }
        Ok(out)
    }

    /// PermissionFreeWill: "you'd lock yourself out" and "this breaks the server's onboarding" when
    /// changing a channel's permissions. Each has one check that decides between saving and the warning.
    pub fn permission_patches(&self, lockout: bool, onboarding: bool) -> Result<Vec<Patch>> {
        let (s, d) = self.section(".text")?;
        let near = |text: &[u8], sites: Vec<usize>| -> Result<Option<usize>> {
            let mut by = vec![];
            for f in self.users_of(text)? {
                by.extend(self.callers(f)?)
            }
            Ok(sites
                .into_iter()
                .min_by_key(|a| by.iter().map(|b| a.abs_diff(*b)).min().unwrap_or(usize::MAX))
                .filter(|a| by.iter().any(|b| a.abs_diff(*b) < 16 << 20)))
        };
        // Lockout: `not rax; test rax, needed; jne warning`, in the part of the program with the warning's window.
        let sites = memchr::memmem::find_iter(d, &[0x48, 0xf7, 0xd0, 0x48, 0x85])
            .filter(|&i| d.get(i + 5..i + 8).is_some_and(|b| b[0] >= 0xc0 && b[1..] == [0x0f, 0x85]))
            .map(|i| s.rva + i + 6)
            .collect();
        let mut out = vec![];
        if lockout {
            let lock = near(b"SELF_DENY_PERMISSION_TITLE", sites)?.context("permission warnings: no lockout check")?;
            out.push(Patch { what: "lockout warning".into(), rva: lock, old: self.bytes(lock, 6).context("no code")?.into(), new: vec![0x90; 6] });
        }
        if !onboarding {
            return Ok(out);
        }
        let before = out.len();
        // Onboarding: the one window opened both as `f(.., 1, reg)` and as `f(.., 0, ..)`.
        let target = |i: usize| (s.rva + i + 5).checked_add_signed(i32::from_le_bytes(d.get(i + 1..i + 5)?.try_into().ok()?) as isize);
        let plain: std::collections::HashSet<usize> = memchr::memmem::find_iter(d, &[0x45, 0x31, 0xc0, 0xe8]).filter_map(|i| target(i + 3)).collect();
        let sites = memchr::memmem::find_iter(d, &[0x41, 0xb0, 0x01])
            .filter(|&i| d.get(i + 3..i + 7).is_some_and(|b| matches!(b, [0x41 | 0x44 | 0x45, 0x89, _, 0xe8])))
            .filter(|&i| target(i + 6).is_some_and(|t| plain.contains(&t)))
            .map(|i| s.rva + i + 6)
            .collect();
        let one = near(b"ONBOARDING_CHANNEL_THRESHOLD_WARNING", sites)?.context("permission warnings: no onboarding check")?;
        let opener = target(one - s.rva).context("no call")?;
        for c in self.callers(opener)? {
            if self.bytes(c - 6, 3) != Some(&[0x41, 0xb0, 0x01]) {
                continue;
            }
            let from = c - 0xa0;
            let d = self.bytes(from, 0xa0).unwrap_or_default();
            for i in 4..0x9a {
                let Some((to, n)) = Self::jump(&d[i..], from + i) else { continue };
                let old = d[i..i + n].to_vec();
                // cmp byte ptr [rbp+x], 1; jne warning
                let mem = d[i - 4..i - 2] == [0x80, 0x7d] || i >= 7 && d[i - 7..i - 5] == [0x80, 0xbd];
                if mem && d[i - 1] == 1 && matches!(old[..], [0x75, ..] | [0x0f, 0x85, ..]) && to > from + i && to <= c {
                    out.push(Patch { what: "onboarding warning".into(), rva: from + i, new: vec![0x90; n], old })
                }
                // cmp eax, 1; jne save
                else if d[i - 3..i] == [0x83, 0xf8, 0x01] && old[0] == 0x0f && old[1] == 0x85 && to > c {
                    out.push(Patch { what: "onboarding warning".into(), rva: from + i, old: vec![0x0f, 0x85], new: vec![0x90, 0xe9] })
                }
            }
        }
        if !(1..=2).contains(&(out.len() - before)) {
            bail!("permission warnings: found {} onboarding checks", out.len() - before)
        }
        Ok(out)
    }

    /// Test profile only: point the known-folder ids at throwaway locations so a test instance can
    /// never see the real profile.
    pub fn sandbox_patches(&self) -> Result<Vec<Patch>> {
        const LOCAL: [u8; 16] = [0x85, 0x27, 0xb3, 0xf1, 0xba, 0x6f, 0xcf, 0x4f, 0x9d, 0x55, 0x7b, 0x8e, 0x7f, 0x15, 0x70, 0x91];
        const ROAMING: [u8; 16] = [0xdb, 0x85, 0xb6, 0x3e, 0xf9, 0x65, 0xf6, 0x4c, 0xa0, 0x3a, 0xe3, 0xef, 0x65, 0x72, 0x9f, 0x3d];
        const LOCAL_LOW: [u8; 16] = [0xa4, 0xa1, 0x20, 0xa5, 0x80, 0x17, 0xf6, 0x4f, 0xbd, 0x18, 0x16, 0x73, 0x43, 0xc5, 0xaf, 0x16];
        const INET_CACHE: [u8; 16] = [0xe8, 0x81, 0x24, 0x35, 0xbe, 0x33, 0x51, 0x42, 0xba, 0x85, 0x60, 0x07, 0xca, 0xed, 0xcf, 0x9d];
        let mut out = vec![];
        for (what, from, to) in [("test local folder", LOCAL, LOCAL_LOW), ("test roaming folder", ROAMING, INET_CACHE)] {
            let hits = self.find_rdata(&from)?;
            if hits.is_empty() {
                bail!("{what}: id not found")
            }
            out.extend(hits.into_iter().map(|rva| Patch { what: what.into(), rva, old: from.into(), new: to.into() }));
        }
        Ok(out)
    }
    /// FakeNitro, stream quality: one function says who may stream how, from a table of resolution, frame rate, preset
    /// (0xff: any), and what that takes: a server with a level, the level, one kind of Nitro, the other. Two changes:
    /// nothing takes anything, and (for the option being off) Nitro doesn't count.
    pub fn stream_patches(&self) -> Result<[Vec<Patch>; 2]> {
        // movzx ebx, [who + one]; test [who + other], 1; je; mov ecx, 12; lea rsi, [table]; ...; cmp rcx, end; ...; test bl, 1; je
        let re = regex::bytes::Regex::new(
            r"(?s-u)\x56\x57\x55\x53\x44\x8b\x54\x24\x50\x44\x8b\x5c\x24\x48\x0f\xb6\x59(.)\xf6\x41(.)\x01\x0f\x84\x83\x00\x00\x00\xb9\x0c\x00\x00\x00\x48\x8d\x35(....)\xeb\x17.{6}\x48\x83\xc1\x10\x48\x81\xf9(....)\x0f\x84.{98}\xf6\xc3\x01\x0f\x84",
        )?;
        let v = self.code_matches(&re)?;
        let [f] = v[..] else { bail!("stream quality: found {} checks", v.len()) };
        let c = self.bytes(f, 0xa4).and_then(|d| re.captures(d)).context("stream quality: other code")?;
        let n = |i: usize| i32::from_le_bytes(c[i].try_into().unwrap()) as isize as usize;
        let table = (f + 0x28).wrapping_add(n(3));
        let rows = self.bytes(table, n(4).saturating_sub(12)).context("stream quality: no table")?;
        let mut all = vec![];
        for (i, r) in rows.chunks(16).enumerate() {
            let (height, rate) = (u32::from_le_bytes(r[..4].try_into()?), u32::from_le_bytes(r[4..8].try_into()?));
            if height > 4320
                || !(1..=240).contains(&rate)
                || !matches!(r[8], 0..=3 | 0xff)
                || r[9] > 1
                || r[10] > 3
                || r[11] > 1
                || r[12] > 1
                || r[13..] != [0; 3]
            {
                bail!("stream quality: other table")
            }
            if r[9..13] != [0; 4] {
                all.push(Patch { what: "stream quality".into(), rva: table + i * 16 + 9, old: r[9..13].into(), new: vec![0; 4] })
            }
        }
        // Some rows are for everybody, which shows that zeros mean that.
        if c[1][0] + 1 != c[2][0] || all.is_empty() || all.len() == rows.len() / 16 {
            bail!("stream quality: something else")
        }
        Ok([all, [0x15, 0xa1].map(|o| Patch { what: "stream quality".into(), rva: f + o, old: vec![1], new: vec![0] }).into()])
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn looking_on_several_cores_finds_the_same() {
        let mut d = vec![0u8; 5 << 20];
        let mut n = 7u32;
        for b in &mut d {
            n = n.wrapping_mul(1103515245).wrapping_add(12345);
            *b = (n >> 16) as u8 & 3
        }
        // Also what lies across the parts' ends.
        for i in 1..5 {
            d[(i << 20) - 3..(i << 20) + 3].copy_from_slice(&[9; 6])
        }
        for re in [r"(?s-u)\x09{6}", r"(?s-u)\x01\x02.\x01", r"(?s-u)\x03{2,9}"] {
            let re = regex::bytes::Regex::new(re).unwrap();
            let one: Vec<_> = re.find_iter(&d).map(|m| (m.start(), m.end())).collect();
            assert!(!one.is_empty() && one == everywhere(&d, |d, n| re.find_iter(d).map(|m| (m.start(), m.end())).take_while(|m| m.0 < n).collect()), "{re}");
        }
    }
    use super::*;
    fn hexed(b: &[u8]) -> String {
        b.iter().map(|b| format!("{b:02x}")).collect()
    }
    /// Against a real client, only where CUTECORD_TEST_EXE names one.
    #[test]
    fn options_change_what_is_patched() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(Path::new(&p)).unwrap();
        for m in [1., 1.5, 2., 2.5, 3., 3.5, 4., 4.5, 5.] {
            assert_eq!(pe.volume_patches(m).unwrap().len(), 11, "{m}")
        }
        let free = |a, b| pe.permission_patches(a, b).unwrap().len();
        assert_eq!((free(true, true), free(true, false), free(false, true), free(false, false)), (2, 1, 1, 0));
        let lines =
            |own: &[&str], preset, discords| pe.loading_line_patches(&own.iter().map(|q| q.to_string()).collect::<Vec<_>>(), preset, discords, true).unwrap();
        let all = lines(&[], true, false).len();
        let usual = pe.loading_line_patches(&[], true, false, false).unwrap();
        let event = |p: &Patch| String::from_utf8_lossy(&p.old).contains("Polls feature");
        assert!(usual.len() == all - 1 && !usual.iter().any(event) && lines(&[], true, false).iter().any(event));
        assert!(lines(&["hi there"], false, false).iter().all(|p| p.new.starts_with(b"hi there")));
        let some = lines(&[], true, true).len();
        assert!(some > 0 && some < all && lines(&[], false, true).is_empty() && !lines(&[], false, false).is_empty());
        assert!(!pe.f1_patch().unwrap().is_empty());
        let [all, none] = pe.stream_patches().unwrap();
        assert_eq!((all.len(), none.len()), (11, 2));
        assert_eq!([false, true].map(|round| pe.phone_patches(round).unwrap().len()), [4, 3]);
        if let Some(o) = std::env::var_os("CUTECORD_TEST_OUT") {
            std::fs::write(
                Path::new(&o).with_extension("phone"),
                pe.phone_patches(false).unwrap().iter().map(|x| format!("{:x} {} {}\n", x.rva, hexed(&x.old), hexed(&x.new))).collect::<String>(),
            )
            .unwrap()
        }
    }
}
