//! FakeNitro: an animated sticker (APNG) as the GIF Vencord makes of it. Like there, every frame is a picture of its own
//! that the system reads, and they're drawn over each other here.
use crate::draw::Picture;

const HEAD: &[u8] = b"\x89PNG\r\n\x1a\n";
/// Vencord's `ApngDisposeOp` and `ApngBlendOp`.
const CLEAR: u8 = 1;
const BACK: u8 = 2;
const INSTEAD: u8 = 0;
/// Discord's are 320 pixels wide and take a few seconds.
const LARGEST: u32 = 2048;
const MOST: usize = 1000;

/// Where a frame goes, for how many milliseconds, what happens to its place after and before, and its own PNG.
struct Frame {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    delay: f64,
    dispose: u8,
    blend: u8,
    png: Vec<u8>,
}

fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
    let mut b = [&(data.len() as u32).to_be_bytes(), kind, data].concat();
    let crc = b[4..].iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { 0xedb8_8320 ^ c >> 1 } else { c >> 1 }));
    b.extend((!crc).to_be_bytes());
    b
}

/// The size of an animation, and its frames.
fn frames(b: &[u8]) -> Option<(u32, u32, Vec<Frame>)> {
    let word = |d: &[u8], o: usize| Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?));
    let mut rest = b.strip_prefix(HEAD)?;
    let (mut head, mut shared, mut all, mut moves) = (vec![], vec![], Vec::<Frame>::new(), false);
    while !rest.is_empty() {
        let n = word(rest, 0)? as usize;
        let (kind, d) = (rest.get(4..8)?, rest.get(8..n.checked_add(8)?)?);
        match kind {
            b"IHDR" => head = d.to_vec(),
            b"acTL" => moves = true,
            b"fcTL" => {
                let half = |o: usize| Some(u16::from_be_bytes(d.get(o..o + 2)?.try_into().ok()?) as f64);
                let delay = 1000. * half(20)? / Some(half(22)?).filter(|d| *d != 0.).unwrap_or(100.);
                all.push(Frame {
                    w: word(d, 4)?,
                    h: word(d, 8)?,
                    x: word(d, 12)?,
                    y: word(d, 16)?,
                    delay: if delay <= 10. { 100. } else { delay },
                    dispose: *d.get(24)?,
                    blend: *d.get(25)?,
                    png: vec![],
                });
            }
            // A picture before the first frame is only for those that can't show animations.
            b"IDAT" | b"fdAT" => {
                if let Some(f) = all.last_mut() {
                    f.png.extend(chunk(b"IDAT", if kind == b"fdAT" { d.get(4..)? } else { d }))
                }
            }
            b"IEND" => break,
            _ => shared.extend(chunk(kind, d)),
        }
        rest = rest.get(n + 12..)?;
    }
    let (w, h) = (word(&head, 0)?, word(&head, 4)?);
    let fits = |f: &Frame| f.w > 0 && f.h > 0 && f.x.checked_add(f.w).is_some_and(|r| r <= w) && f.y.checked_add(f.h).is_some_and(|b| b <= h);
    if !moves || all.is_empty() || all.len() > MOST || w.max(h) > LARGEST || !all.iter().all(fits) {
        return None;
    }
    for f in &mut all {
        head[..4].copy_from_slice(&f.w.to_be_bytes());
        head[4..8].copy_from_slice(&f.h.to_be_bytes());
        f.png = [HEAD, &chunk(b"IHDR", &head), &shared, &f.png, &chunk(b"IEND", &[])].concat();
    }
    Some((w, h, all))
}

/// A GIF of `size` pixels a side. `None` for anything that isn't an animated PNG.
pub fn from_sticker(b: &[u8], size: u32) -> Option<Vec<u8>> {
    let (w, h, frames) = frames(b)?;
    let size = size.clamp(1, LARGEST);
    // The longer side fills it, from the top left.
    let to = |n: u32| ((n as f64 * size as f64 / w.max(h) as f64).round() as u32).clamp(1, size);
    let mut now = Picture { w, h, px: vec![0; (w * h * 4) as usize] };
    let mut gif = Gif::new(size as u16);
    for f in &frames {
        let p = Picture::decode(&f.png, u32::MAX).ok()?;
        if (p.w, p.h) != (f.w, f.h) {
            return None;
        }
        let row = |y: u32| {
            let a = ((f.y + y) * w + f.x) as usize * 4;
            a..a + f.w as usize * 4
        };
        let before = (f.dispose == BACK).then(|| now.px.clone());
        for y in 0..f.h {
            let from = &p.px[(y * f.w * 4) as usize..][..f.w as usize * 4];
            let to = &mut now.px[row(y)];
            if f.blend == INSTEAD {
                to.copy_from_slice(from);
                continue;
            }
            for (to, from) in to.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
                let under = 255 - from[3] as u32;
                for i in 0..4 {
                    to[i] = (from[i] as u32 + (to[i] as u32 * under + 127) / 255).min(255) as u8
                }
            }
        }
        let small = now.scaled(to(w), to(h)).ok()?;
        let mut all = vec![0; (size * size * 4) as usize];
        for (to, from) in all.chunks_exact_mut(size as usize * 4).zip(small.px.chunks_exact(small.w as usize * 4)) {
            to[..from.len()].copy_from_slice(from)
        }
        gif.frame(&all, f.delay);
        if let Some(b) = before {
            now.px = b
        } else if f.dispose == CLEAR {
            for y in 0..f.h {
                now.px[row(y)].fill(0)
            }
        }
    }
    Some(gif.end())
}

/// The at most 255 colours that say the most about a picture, and which one each pixel has. 0 is for where nothing is.
///
/// Vencord's library takes its darkest colour for that, which leaves holes in black lines.
fn colors(px: &[u8]) -> (Vec<[u8; 3]>, Vec<u8>) {
    // Similar ones are counted together: how many, and their sums.
    let mut sums = vec![[0u32; 4]; 1 << 16];
    let keys: Vec<Option<u16>> = px
        .chunks_exact(4)
        .map(|p| {
            let a = p[3] as u32;
            if a < 128 {
                return None;
            }
            let [b, g, r] = [0, 1, 2].map(|i| ((p[i] as u32 * 255 + a / 2) / a).min(255));
            let k = (r >> 3 << 11 | g >> 2 << 5 | b >> 3) as u16;
            for (s, v) in sums[k as usize].iter_mut().zip([1, r, g, b]) {
                *s += v
            }
            Some(k)
        })
        .collect();
    type Bin = (usize, f64, [f64; 3]);
    let mean = |l: &[Bin]| {
        let n: f64 = l.iter().map(|b| b.1).sum();
        [0, 1, 2].map(|i| l.iter().map(|b| b.1 * b.2[i]).sum::<f64>() / n)
    };
    // How different the colours of a group are in one direction, that direction, and its middle.
    let spread = |l: &[Bin]| {
        let m = mean(l);
        [0, 1, 2].map(|i| (l.iter().map(|b| b.1 * (b.2[i] - m[i]).powi(2)).sum::<f64>(), i, m[i])).into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
    };
    let first: Vec<Bin> = sums
        .iter()
        .enumerate()
        .filter(|(_, s)| s[0] > 0)
        .map(|(k, s)| {
            let n = s[0] as f64;
            (k, n, [s[1] as f64 / n, s[2] as f64 / n, s[3] as f64 / n])
        })
        .collect();
    let mut groups = vec![];
    if !first.is_empty() {
        groups.push((spread(&first), first))
    }
    while groups.len() < 255 {
        let Some(at) =
            (0..groups.len()).filter(|i| groups[*i].0 .0 > 1e-3 && groups[*i].1.len() > 1).max_by(|a, b| groups[*a].0 .0.total_cmp(&groups[*b].0 .0))
        else {
            break;
        };
        let ((_, i, middle), l) = groups.swap_remove(at);
        let (a, b): (Vec<_>, Vec<_>) = l.into_iter().partition(|c| c.2[i] <= middle);
        for l in [a, b] {
            if !l.is_empty() {
                groups.push((spread(&l), l))
            }
        }
    }
    let mut palette = vec![[0; 3]];
    let mut of = vec![0u8; 1 << 16];
    for (_, l) in &groups {
        for c in l {
            of[c.0] = palette.len() as u8
        }
        palette.push(mean(l).map(|v| v.round() as u8))
    }
    (palette, keys.into_iter().map(|k| k.map_or(0, |k| of[k as usize])).collect())
}

struct Gif {
    size: u16,
    out: Vec<u8>,
    /// The runs of pixels that have a code by now: by the code of all but the last one, and that one. Those of an older `turn` don't count.
    codes: Vec<u32>,
    turn: u32,
}
impl Gif {
    fn new(size: u16) -> Self {
        let s = size.to_le_bytes();
        // Without colours for all frames. It never stops.
        let out = [b"GIF89a", &s[..], &s, &[0x70, 0, 0], b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0\0"].concat();
        Self { size, out, codes: vec![0; 4096 << 8], turn: 0 }
    }
    fn frame(&mut self, px: &[u8], delay: f64) {
        let (mut palette, index) = colors(px);
        let bits = (1..8).find(|b| palette.len() <= 1 << b).unwrap_or(8);
        palette.resize(1 << bits, [0; 3]);
        let ([d, e], [s, t]) = (((delay / 10.).round() as u16).to_le_bytes(), self.size.to_le_bytes());
        // Each one is there alone, and colour 0 is nothing.
        self.out.extend([0x21, 0xf9, 4, 2 << 2 | 1, d, e, 0, 0, 0x2c, 0, 0, 0, 0, s, t, s, t, 0x80 | (bits as u8 - 1)]);
        self.out.extend(palette.concat());
        let l = self.pack(&index);
        self.out.push(8);
        for c in l.chunks(255) {
            self.out.push(c.len() as u8);
            self.out.extend(c)
        }
        self.out.push(0);
    }
    /// LZW as in GIFs.
    fn pack(&mut self, index: &[u8]) -> Vec<u8> {
        const FRESH: u32 = 256;
        const END: u32 = 257;
        let (mut out, mut bits, mut n) = (vec![], 0u32, 0);
        let mut put = |code: u32, width: u32| {
            bits |= code << n;
            n += width;
            while n >= 8 {
                out.push(bits as u8);
                bits >>= 8;
                n -= 8
            }
        };
        let (mut next, mut width) = (END + 1, 9);
        self.turn += 1;
        put(FRESH, width);
        let mut now = index[0] as u32;
        for p in &index[1..] {
            let at = (now << 8 | *p as u32) as usize;
            if self.codes[at] >> 12 == self.turn {
                now = self.codes[at] & 0xfff;
                continue;
            }
            put(now, width);
            if next < 4096 {
                self.codes[at] = self.turn << 12 | next;
                if next == 1 << width {
                    width += 1
                }
                next += 1;
            } else {
                put(FRESH, width);
                self.turn += 1;
                (next, width) = (END + 1, 9);
            }
            now = *p as u32;
        }
        put(now, width);
        if next == 1 << width && width < 12 {
            width += 1
        }
        put(END, width);
        // What's left of the last byte.
        put(0, 7);
        out
    }
    fn end(mut self) -> Vec<u8> {
        self.out.push(0x3b);
        self.out
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A frame to make a sticker of: its place, delay (a fraction), what happens after and before, and its pixels.
    type Part<'a> = ([u32; 4], [u16; 2], u8, u8, &'a [[u8; 4]]);
    /// Pixels as a PNG has them, not packed.
    fn data(w: u32, px: &[[u8; 4]]) -> Vec<u8> {
        let raw: Vec<u8> = px.chunks(w as usize).flat_map(|r| [vec![0], r.concat()].concat()).collect();
        let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), v| {
            let a = (a + *v as u32) % 65521;
            (a, (b + a) % 65521)
        });
        let mut z = vec![0x78, 1];
        for (i, c) in raw.chunks(60000).enumerate() {
            z.push(((i + 1) * 60000 >= raw.len()) as u8);
            z.extend((c.len() as u16).to_le_bytes());
            z.extend((!(c.len() as u16)).to_le_bytes());
            z.extend(c)
        }
        z.extend((b << 16 | a).to_be_bytes());
        z
    }
    /// An animated PNG.
    pub fn sticker(w: u32, h: u32, parts: &[Part]) -> Vec<u8> {
        let mut b = [
            HEAD,
            &chunk(b"IHDR", &[&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 6, 0, 0, 0]].concat()),
            &chunk(b"acTL", &[&(parts.len() as u32).to_be_bytes()[..], &[0; 4]].concat()),
        ]
        .concat();
        let mut n = 0u32;
        for (i, ([x, y, w, h], [num, den], dispose, blend, px)) in parts.iter().enumerate() {
            b.extend(chunk(
                b"fcTL",
                &[&[n, *w, *h, *x, *y].map(u32::to_be_bytes).concat()[..], &num.to_be_bytes(), &den.to_be_bytes(), &[*dispose, *blend]].concat(),
            ));
            n += 1;
            let d = data(*w, px);
            // In two pieces, as they may be.
            for d in [&d[..5], &d[5..]] {
                b.extend(if i == 0 {
                    chunk(b"IDAT", d)
                } else {
                    n += 1;
                    chunk(b"fdAT", &[&(n - 1).to_be_bytes()[..], d].concat())
                })
            }
        }
        b.extend(chunk(b"IEND", &[]));
        b
    }
    const R: [u8; 4] = [255, 0, 0, 255];
    const G: [u8; 4] = [0, 255, 0, 255];
    const K: [u8; 4] = [0, 0, 0, 255];
    const N: [u8; 4] = [0; 4];
    /// The pixels of a frame of a GIF as Windows reads it, as RGBA.
    fn seen(gif: &[u8], n: u32) -> Vec<[u8; 4]> {
        Picture::frame(gif, n, u32::MAX).unwrap().px.chunks(4).map(|p| [p[2], p[1], p[0], p[3]]).collect()
    }
    /// How long each frame stays.
    fn delays(gif: &[u8]) -> Vec<u16> {
        gif.windows(6).filter(|w| w[..4] == [0x21, 0xf9, 4, 9]).map(|w| u16::from_le_bytes([w[4], w[5]])).collect()
    }

    #[test]
    fn frames_are_drawn_over_each_other_like_in_vencord() {
        let one = [0, 0, 1, 1];
        let b = sticker(
            2,
            2,
            &[
                ([0, 0, 2, 2], [1, 10], 0, 0, &[R, K, N, R]),
                // Over it, and gone after it.
                (one, [1, 0], CLEAR, 1, &[G]),
                // What was there comes back after this one.
                ([1, 0, 1, 2], [0, 100], BACK, 0, &[N, G]),
                // Nothing over something changes nothing.
                ([0, 0, 2, 1], [1, 100], 0, 1, &[G, N]),
            ],
        );
        let gif = from_sticker(&b, 2).unwrap();
        assert_eq!([0, 1, 2, 3].map(|n| seen(&gif, n)), [[R, K, N, R], [G, K, N, R], [N, N, N, G], [G, K, N, R]]);
        // Without a second number it's hundredths, and up to 10 ms become 100.
        assert_eq!(delays(&gif), [10; 4]);
        // Two pixels wide and high, for ever, and nothing after the last frame.
        assert!(gif.starts_with(b"GIF89a\x02\0\x02\0") && gif.windows(19).any(|w| w == b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0\0"));
        assert!(gif.ends_with(&[0, 0x3b]) && gif.iter().filter(|b| **b == 0x2c).count() >= 4);
        assert_eq!(
            delays(&from_sticker(&sticker(1, 1, &[(one, [2, 100], 0, 0, &[R]), (one, [333, 1000], 0, 0, &[R]), (one, [25, 1000], 0, 0, &[R])]), 1).unwrap()),
            [2, 33, 3]
        );
    }
    #[test]
    fn half_of_a_color_lets_the_one_below_through() {
        let gif = from_sticker(&sticker(1, 1, &[([0, 0, 1, 1], [1, 10], 0, 0, &[R]), ([0, 0, 1, 1], [1, 10], 0, 1, &[[0, 255, 0, 128]])]), 1).unwrap();
        let [r, g, b, a] = seen(&gif, 1)[0];
        assert!((126..=128).contains(&r) && (127..=129).contains(&g) && (b, a) == (0, 255), "{r} {g}");
    }
    #[test]
    fn it_gets_the_size_that_was_chosen() {
        // Four fields of a colour, twice as wide as high.
        let px: Vec<_> = (0..32).flat_map(|y| (0..64).map(move |x| if (x < 32) == (y < 16) { R } else { K })).collect();
        let b = sticker(64, 32, &[([0, 0, 64, 32], [1, 10], 0, 0, &px)]);
        for size in [16, 160] {
            let p = seen(&from_sticker(&b, size).unwrap(), 0);
            let at = |x: u32, y: u32| p[(y * size / 16 * size + x * size / 16) as usize];
            assert_eq!((p.len() as u32, at(2, 2), at(13, 2), at(2, 6), at(13, 6), at(2, 12)), (size * size, R, K, K, R, N), "{size}");
        }
    }
    #[test]
    fn many_colors_become_few_and_long_ones_fit() {
        // More colours than a GIF has, and enough of them for the codes to run out several times.
        let px: Vec<[u8; 4]> = (0..200u32).flat_map(|y| (0..200u32).map(move |x| [x as u8, y as u8, ((x * 7 + y * 13) & 63) as u8, 255])).collect();
        let gif = from_sticker(&sticker(200, 200, &[([0, 0, 200, 200], [1, 10], 0, 0, &px)]), 200).unwrap();
        let off: f64 =
            seen(&gif, 0).iter().zip(&px).map(|(a, b)| (0..4).map(|i| (a[i] as f64 - b[i] as f64).abs()).sum::<f64>()).sum::<f64>() / px.len() as f64;
        assert!(off < 25., "{off}");
        // The width of the codes grows in the middle of any length.
        let mut g = Gif::new(1);
        for n in (1..1200).chain([5000, 70000]) {
            let l: Vec<u8> = (0..n as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
            assert_eq!(unpack(&g.pack(&l)), l, "{n}");
        }
    }
    /// The other way round, by the book.
    fn unpack(b: &[u8]) -> Vec<u8> {
        let (mut table, mut width, mut at, mut last, mut out) = (Vec::<Vec<u8>>::new(), 9, 0, None::<Vec<u8>>, vec![]);
        loop {
            let code = (0..width).fold(0, |c, i| c | (b[(at + i) / 8] as usize >> ((at + i) % 8) & 1) << i);
            at += width;
            if code == 256 {
                table = (0..258).map(|i| vec![i as u8]).collect();
                (width, last) = (9, None);
                continue;
            }
            if code == 257 {
                assert!(at.div_ceil(8) == b.len());
                return out;
            }
            let now = match (table.get(code), &last) {
                (Some(t), _) => t.clone(),
                (None, Some(l)) => {
                    assert_eq!(code, table.len());
                    [&l[..], &l[..1]].concat()
                }
                _ => panic!(),
            };
            if let Some(l) = last {
                if table.len() < 4096 {
                    table.push([&l[..], &now[..1]].concat())
                }
            }
            if table.len() == 1 << width && width < 12 {
                width += 1
            }
            out.extend(&now);
            last = Some(now);
        }
    }
    #[test]
    fn anything_else_is_refused() {
        let one: Part = ([0, 0, 1, 1], [1, 10], 0, 0, &[R]);
        let b = sticker(1, 1, &[one]);
        assert!(from_sticker(&b, 160).is_some());
        // A still picture, one that's cut off anywhere, a frame outside, and too large ones.
        let still = [HEAD, &chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]), &chunk(b"IDAT", &data(1, &[R])), &chunk(b"IEND", &[])].concat();
        assert!(from_sticker(&still, 160).is_none() && from_sticker(b"GIF89a", 160).is_none() && from_sticker(&[], 160).is_none());
        for n in 0..b.len() - 12 {
            let _ = from_sticker(&b[..n], 160);
        }
        for at in [[1, 0, 1, 1], [0, u32::MAX, 1, 1], [0, 0, 1, 2]] {
            assert!(from_sticker(&sticker(1, 1, &[(at, [1, 10], 0, 0, &[R])]), 160).is_none())
        }
        assert!(from_sticker(&sticker(100_000, 1, &[one]), 160).is_none());
    }
    /// `CUTECORD_TEST_STICKER=in.png,out.gif` makes a file to look at.
    #[test]
    fn a_file_to_look_at() {
        let Ok(p) = std::env::var("CUTECORD_TEST_STICKER") else { return };
        let (from, to) = p.split_once(',').unwrap();
        let t = std::time::Instant::now();
        std::fs::write(to, from_sticker(&std::fs::read(from).unwrap(), 160).unwrap()).unwrap();
        println!("{:?}", t.elapsed());
    }
}
