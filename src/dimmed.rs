//! MessageLogger: a message's old versions, and links in deleted messages, in Vencord's colours.
//!
//! A line of small grey text ("-# ") that starts with `MARK` is one of ours. Where Discord asks for the colour of
//! small text, our code gives those lines the size and colour of normal text, a bit fainter. In a message whose text
//! is the red of a deleted one, all small text is red as well, and links are of a darker red.
//!
//! "(edited)" behind an old version is underlined and struck through in what Discord gets (see `EDITED`). Such a piece of one
//! of our lines loses both when it's drawn, and gets the grey that small text has: that of Discord's own "(edited)". It's also a
//! link, only for the tooltip that says when, and doesn't look like one.
use crate::{scan::{Patch, Pe}, sidebar::Extension};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;

/// Two spaces without a width.
pub const MARK: &str = "\u{200b}\u{200b}";
/// Goes behind an old version. Discord has one size for all of a line, so this can only have another colour.
pub const EDITED: &str = "__~~(edited)~~__";
/// The shared memory: the colour of small text.
pub const ROOM: usize = 0x1000;

// The slots: the shared memory, two functions of Discord's, then where a piece of text says that it's a link, that it's
// normal text, that it's a mention, that it's something with a colour of its own (five of them), underlined, and struck through.
// Discord's functions get everything the way they would have without us.
core::arch::global_asm!(r#"
.globl cc_dimmed_small
.globl cc_dimmed_piece
.globl cc_dimmed_slots
.globl cc_dimmed_end
// (out, colour), with the text in rsi, the normal style in rbx (colour, size, height of a line) and the size and height to use in xmm6 and xmm7.
.p2align 4
cc_dimmed_small:
    cmp qword ptr [rsi+0x18], 6
    jb 1f
    mov rax, [rsi+0x10]
    cmp dword ptr [rax], 0xE28B80E2
    jne 1f
    cmp word ptr [rax+4], 0x8B80
    jne 1f
    push rcx
    sub rsp, 0x20
    call [rip+cc_dimmed_slots+8]
    movups xmm0, [rax]
    mov rax, [rip+cc_dimmed_slots]
    movups [rax], xmm0
    add rsp, 0x20
    pop rcx
    movss xmm6, [rbx+0x10]
    movss xmm7, [rbx+0x14]
    movups xmm0, [rbx]
    movups [rcx], xmm0
    movss xmm0, [rcx+12]
    movss xmm1, [rcx+8]
    comiss xmm1, [rip+cc_dimmed_half]
    jb 2f
    mulss xmm0, [rip+cc_dimmed_most]
    jmp 3f
2:  mulss xmm0, [rip+cc_dimmed_half]
// The end of how opaque it is can't be seen, and says that it's one of our lines.
3:  movd eax, xmm0
    and eax, 0xfffff000
    or eax, 0xced
    mov [rcx+12], eax
    mov rax, rcx
    ret
1:  mov rax, rbx
    call 7f
    jne 4f
    movups xmm0, [rbx]
    movups [rcx], xmm0
    mov rax, rcx
    ret
4:  jmp [rip+cc_dimmed_slots+8]
// (out, theme, more of it, normal colour, piece)
.p2align 4
cc_dimmed_piece:
    mov r10, [rsp+0x28]
    mov eax, [r9+12]
    and eax, 0xfff
    cmp eax, 0xced
    jne 5f
    mov rax, [rip+cc_dimmed_slots+88]
    mov r11, [rip+cc_dimmed_slots+96]
    cmp byte ptr [r10+rax], 0
    je 5f
    cmp byte ptr [r10+r11], 0
    je 5f
    mov byte ptr [r10+rax], 0
    mov byte ptr [r10+r11], 0
    mov rax, r9
    call 7f
    movups xmm0, [r9]
    je 4f
    mov rax, [rip+cc_dimmed_slots]
    movups xmm0, [rax]
    jmp 4f
5:  mov rax, r9
    call 7f
    jne 1f
    lea r11, [rip+cc_dimmed_slots+40]
    mov eax, 5
2:  push rcx
    mov rcx, [r11+rax*8]
    cmp byte ptr [r10+rcx], 0
    pop rcx
    jne 1f
    dec eax
    jne 2b
    mov rax, [rip+cc_dimmed_slots+40]
    cmp dword ptr [r10+rax], -1
    jne 1f
    mov rax, [rip+cc_dimmed_slots+24]
    cmp byte ptr [r10+rax], 0
    jne 3f
    mov rax, [rip+cc_dimmed_slots+32]
    cmp byte ptr [r10+rax], 0
    je 1f
    movups xmm0, [r9]
    jmp 4f
3:  movups xmm0, [rip+cc_dimmed_link]
4:  movups [rcx], xmm0
    mov rax, rcx
    ret
1:  jmp [rip+cc_dimmed_slots+16]
// Whether the colour at rax is that of a deleted message's text, however faint. Only changes xmm0, xmm1 and the flags.
7:  movups xmm0, [rax]
    movups xmm1, [rip+cc_dimmed_red]
    subps xmm0, xmm1
    movups xmm1, [rip+cc_dimmed_sign]
    andps xmm0, xmm1
    movups xmm1, [rip+cc_dimmed_near]
    cmpleps xmm1, xmm0
    movmskps eax, xmm1
    test eax, eax
    ret
.p2align 4
cc_dimmed_red: .float 0.0, 0.8492, 0.6098, 0.5
cc_dimmed_near: .float 0.004, 0.008, 0.008, 0.51
cc_dimmed_sign: .long 0x7fffffff, 0x7fffffff, 0x7fffffff, 0x7fffffff
cc_dimmed_link: .float 0.0, 0.5638, 0.4765, 1.0
cc_dimmed_half: .float 0.5
cc_dimmed_most: .float 0.8
.p2align 3
cc_dimmed_slots: .fill 13, 8, 0
cc_dimmed_end:
"#);
extern "C" { fn cc_dimmed_small(); fn cc_dimmed_piece(); static cc_dimmed_slots: u8; static cc_dimmed_end: u8; }

/// The instructions, where the second part starts and where the slots are.
fn code() -> (Vec<u8>, usize, usize) {
    unsafe {
        let a = cc_dimmed_small as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_dimmed_end)).to_vec(), at(cc_dimmed_piece as *const () as _), at(&raw const cc_dimmed_slots))
    }
}

pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "look of old versions";
    let to = |at: usize| -> Result<usize> { Ok((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4).context("code")?.try_into()?) as isize as usize)) };
    let patch = |call: usize| -> Result<Patch> { Ok(Patch { what: WHAT.into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("code")?.into(), new: vec![] }) };

    // Small text: movss xmm6, [small size]; movss xmm7, 1.375; mulss xmm7, xmm6; mov rax, [theme]; mov edx, [rax + colour]; lea rdi, ..; mov rcx, rdi; call.
    // Then size, height and small size go into the new style: right after the colour.
    let small = Regex::new(r"(?s-u)\xf3\x0f\x10\xb5(....)\xf3\x0f\x10\x3d....\xf3\x0f\x59\xfe\x48\x8b\x85....\x8b\x90....\x48\x8d\xbd....\x48\x89\xf9\xe8....\xf3\x0f\x11\x75.\xf3\x0f\x11\x7d.\xf3\x0f\x11\x75.\x0f\x10\x07")?;
    // Its function has the text in rsi and the style in rbx: mov rsi, rcx; movups xmm0, [rdx + style]; movaps [copy], xmm0; lea rbx, [rdx + style]; cmp [rsi + 0x18], 0
    let start = Regex::new(r"(?s-u)\x48\x89\xce.{1,60}\x0f\x10\x42(.)\x0f\x29\x85(....).{1,60}\x48\x8d\x5a(.).{1,120}\x48\x83\x7e\x18\x00")?;
    let mut calls = vec![];
    let mut color = None;
    for at in pe.code_matches(&small)? {
        let f = pe.function_start(at)?;
        let copy = pe.bytes(f, at - f).and_then(|b| start.captures(b)).filter(|c| c[1] == c[3]).map(|c| i32::from_le_bytes(c[2].try_into().unwrap()));
        let size = i32::from_le_bytes(pe.bytes(at + 4, 4).context("code")?.try_into()?);
        if copy != Some(size - 0x18) { bail!("{WHAT}: a different style of text") }
        let call = at + 43;
        let c = to(call + 1)?;
        if *color.get_or_insert(c) != c { bail!("{WHAT}: more than one way to a colour") }
        calls.push((patch(call)?, 0));
    }
    let color = color.with_context(|| format!("{WHAT}: no small text"))?;

    // The colour of a piece: those with one of their own, mentions, then: cmp byte [r15 + link], 0; je; mov edx, [rdi + colour]; jmp; the same for normal text.
    let re = Regex::new(r"(?s-u)\x41\x80\x7f(.)\x00\x74.\x8b\x97....\xe9....\x41\x80\x7f(.)\x00\x74.\x8b\x97....\xe9....\x8b\x97....\xe9....\x41\x80\x7f.\x01")?;
    let [at] = pe.code_matches(&re)?[..] else { bail!("{WHAT}: no colour of links") };
    let (from, end) = pe.function_range(at)?;
    let pieces = pe.callers(from)?;
    let f = pe.bytes(from, end - from).context("code")?;
    let first = Regex::new(r"(?s-u)\x4c\x8b\xbc\x24\xa0\x00\x00\x00\x41\x80\x7f(.)\x00\x74.\x8b\x97....\x48\x89\xf1\xe8....\xeb.\xb8....\x41\x80\x7f(.)\x00\x75.\x41\x80\x7f(.)\x00\x75.\xb8....\x41\x80\x7f(.)\x00\x75.\x41\x80\x7f(.)\x00\xb8....\x74.")?;
    let own = first.captures(f).with_context(|| format!("{WHAT}: other kinds of pieces"))?;
    let mention = Regex::new(r"(?s-u)\x4c\x89\xcb\x41\x8b\x47(.)\x83\xf8\xff\x74")?.captures(f).with_context(|| format!("{WHAT}: no mentions"))?[1][0];
    // How a piece is drawn comes after its colour, for the same copy of it: mov al, [r14 + underlined]; mov [..], al; mov al, [r14 + struck]; mov [..], al; mov al, [r14 + code]
    let looks: Vec<(u8, u8)> = pe.code_matches(&Regex::new(r"(?s-u)\x41\x8a\x46.\x88\x44\x24.\x41\x8a\x46.\x88\x44\x24.\x41\x8a\x46.\x88\x44\x24")?)?.into_iter()
        .filter(|at| pe.function_range(*at).is_ok_and(|(a, z)| pieces.iter().any(|c| (a..z).contains(c)))).filter_map(|at| { let b = pe.bytes(at, 20)?; Some((b[3], b[11])) }).collect();
    // Bold, .., underlined, italic, struck through, code.
    let [(under, struck)] = looks[..] else { bail!("{WHAT}: {} ways to draw a piece", looks.len()) };
    if struck != under + 2 { bail!("{WHAT}: a different way to draw a piece") }
    let b = |i: usize| -> Result<u8> { Ok(pe.bytes(at + i, 1).context("code")?[0]) };
    let numbers = [b(3)?, b(21)?, mention, own[1][0], own[2][0], own[3][0], own[4][0], own[5][0], under, struck];

    let (mut code, piece, slots) = code();
    for (i, n) in numbers.into_iter().enumerate() { code[slots + 24 + i * 8] = n }
    if pieces.is_empty() || pieces.len() > 12 { bail!("{WHAT}: {} uses of a colour", pieces.len()) }
    for c in pieces { calls.push((patch(c)?, piece)) }
    Ok(Extension::hooks(code, slots, vec![(slots + 8, color), (slots + 16, from)], calls))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::arch::asm;

    // A stand-in for Discord's functions: writes a grey, and changes everything a function may change.
    core::arch::global_asm!(r#"
    cc_dimmed_test:
        mov dword ptr [rcx], 0x3f800000
        mov dword ptr [rcx+4], edx
        mov rax, rcx
        xor ecx, ecx
        xor edx, edx
        mov r8, -1
        mov r9, -1
        mov r10, -1
        mov r11, -1
        xorps xmm0, xmm0
        xorps xmm1, xmm1
        ret
    "#);
    extern "C" { fn cc_dimmed_test(); }

    const RED: [f32; 4] = [0., 0.849_246_2, 0.609_803_9, 1.];
    const WHITE: [f32; 4] = [0.66, 0.05, 0.87, 1.];

    #[test]
    fn old_versions_and_links() {
        use windows_sys::Win32::System::Memory::*;
        let (mut c, piece, slots) = code();
        let test = cc_dimmed_test as *const () as u64;
        let grey_at = [0f32; 4];
        for (i, v) in [grey_at.as_ptr() as u64, test, test, 0x4e, 0x4c, 0x28, 0x57, 0x54, 0x55, 0x53, 0x4a, 0x46, 0x48].into_iter().enumerate() { c[slots + i * 8..][..8].copy_from_slice(&v.to_le_bytes()) }
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
            // The colour, size and height for small text.
            let small = |text: &str, color: [f32; 4]| -> ([f32; 4], f32, f32) {
                let block = [2u64, 0, text.as_ptr() as u64, text.len() as u64];
                let style = [color[0], color[1], color[2], color[3], 16., 22.];
                let mut out = [9f32; 4];
                let (mut size, mut high) = (12f32, 16.5f32);
                let (r, same): (u64, u64);
                asm!("push rbx", "push rsi", "mov rbx, r12", "mov rsi, r13", "mov r15, rsp", "and rsp, -16", "sub rsp, 32", "call r14", "mov rsp, r15", "xor rbx, r12", "xor rsi, r13", "mov r15, rbx", "or r15, rsi", "pop rsi", "pop rbx",
                    in("r12") style.as_ptr(), in("r13") block.as_ptr(), in("r14") at, inout("rcx") out.as_mut_ptr() => _, inout("rdx") 7u64 => _, out("rax") r, out("r15") same,
                    inout("xmm6") size, inout("xmm7") high, out("r8") _, out("r9") _, out("r10") _, out("r11") _, out("xmm0") _, out("xmm1") _);
                assert_eq!((r, same), (out.as_ptr() as u64, 0));
                (std::ptr::read_volatile(&out), size, high)
            };
            let grey = [1., f32::from_bits(7), 9., 9.];
            let old = format!("{MARK}old");
            assert_eq!(small("normal small text", WHITE), (grey, 12., 16.5));
            for t in ["", "\u{200b}", "\u{200b}\u{200c}x"] { assert_eq!(small(t, WHITE).0, grey) }
            let ours = |a: f32| f32::from_bits(a.to_bits() & !0xfff | 0xced);
            assert!((ours(0.8) - 0.8).abs() < 0.0005 && (ours(0.5) - 0.5).abs() < 0.0005);
            assert_eq!(small(&old, WHITE), ([0.66, 0.05, 0.87, ours(0.8)], 16., 22.));
            assert_eq!(std::ptr::read_volatile(&grey_at)[..2], grey[..2]);
            assert_eq!(small(&old, [0.66, 0.05, 0.2, 1.]), ([0.66, 0.05, 0.2, ours(0.5)], 16., 22.));
            // Deleted: old versions are fainter, and small text isn't grey.
            assert_eq!(small(&old, RED), ([RED[0], RED[1], RED[2], ours(0.8)], 16., 22.));
            assert_eq!(small("small", RED), (RED, 12., 16.5));

            let colored = |flags: &[usize], mention: i32, color: [f32; 4]| -> [f32; 4] {
                let mut p = [0u8; 0x60];
                p[0x28..0x2c].copy_from_slice(&mention.to_le_bytes());
                for f in flags { p[*f] = 1 }
                let mut out = [9f32; 4];
                let f: extern "win64" fn(*mut f32, usize, usize, *const f32, *const u8) -> *mut f32 = std::mem::transmute(at.add(piece));
                assert_eq!(f(out.as_mut_ptr(), 7, 8, color.as_ptr(), p.as_ptr()), out.as_mut_ptr());
                std::ptr::read_volatile(&out)
            };
            let link = [0., 0.5638, 0.4765, 1.];
            let faint = [RED[0], RED[1], RED[2], 0.8];
            for red in [RED, faint] { assert_eq!((colored(&[0x4e], -1, red), colored(&[0x4c], -1, red)), (link, red)) }
            for (flags, mention, color) in [(&[0x4e][..], -1, WHITE), (&[0x4c], -1, WHITE), (&[], -1, RED), (&[0x4e], 3, RED), (&[0x4e, 0x57], -1, RED), (&[0x4e, 0x4a], -1, RED), (&[0x4c, 0x53], -1, RED), (&[0x49], -1, RED)] {
                assert_eq!(colored(flags, mention, color), grey, "{flags:x?}");
            }
            // "(edited)" in one of our lines: grey, or red in a deleted message, and neither underlined nor struck through. The rest of the line stays.
            let line = [0.66, 0.05, 0.87, ours(0.8)];
            let edited = |flags: [u8; 4], color: [f32; 4], link: u8| -> ([f32; 4], [u8; 4]) {
                let mut p = [0u8; 0x60];
                p[0x4e] = link;
                p[0x28..0x2c].copy_from_slice(&(-1i32).to_le_bytes());
                p[0x46..0x4a].copy_from_slice(&flags);
                let mut out = [9f32; 4];
                let f: extern "win64" fn(*mut f32, usize, usize, *const f32, *mut u8) -> *mut f32 = std::mem::transmute(at.add(piece));
                assert_eq!(f(out.as_mut_ptr(), 7, 8, color.as_ptr(), p.as_mut_ptr()), out.as_mut_ptr());
                (std::ptr::read_volatile(&out), std::ptr::read_volatile(p.as_ptr().add(0x46) as *const [u8; 4]))
            };
            let muted = std::ptr::read_volatile(&grey_at);
            let red = [RED[0], RED[1], RED[2], ours(0.8)];
            for link in [0, 1] { assert_eq!((edited([1, 0, 1, 0], line, link), edited([1, 1, 1, 0], red, link)), ((muted, [0; 4]), (red, [0, 1, 0, 0]))) }
            for (flags, color) in [([1, 0, 0, 0], line), ([0, 0, 1, 0], line), ([1, 0, 1, 0], WHITE)] { assert_eq!(edited(flags, color, 0), (grey, flags)) }
            // Another red isn't ours.
            assert_eq!(colored(&[0x4e], -1, [0., 0.9, 0.5, 1.]), grey);
            VirtualFree(at as _, 0, MEM_RELEASE);
        }
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let (b, p) = find(&pe).unwrap().place(pe.base, pe.base + 0x3000_0000).unwrap();
        println!("{:x?} {:x?}", b[code().2..].chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>(), p.iter().map(|p| p.rva).collect::<Vec<_>>());
        assert_eq!(p.len(), 11);
    }
}
