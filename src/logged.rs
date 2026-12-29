//! MessageLogger: deleted messages in red, and RoleColorEverywhere's colours for messages, drawn by Discord itself.
//!
//! Before Discord lays out a message, it picks the colours for it (text, highlight, the bar in front of it).
//! Our code runs in place of that function: it calls it, looks the message up in memory shared with cutecord, and
//! changes the colours if it's there. For a red background the message is also drawn the way one that mentions
//! you is, since only those have one. "(edited)" is drawn elsewhere, always in grey: it's told beforehand whose it is.
use crate::{
    colors, launch,
    scan::{Patch, Pe},
    settings::Settings,
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::collections::{HashMap, HashSet};

/// The shared memory: the text's colour and the background's (0xrrggbbaa, 0: Discord's own), then what mixes colours, then
/// the ids.
pub const ROOM: usize = IDS + SLOTS * 8;
/// Where the people's colours are (0: off), and how much of them goes into a text (0 to 1).
const ROLES: usize = 8;
const SHARE: usize = 16;
//  At 24 is the colour for the "(edited)" that's drawn next, or 0. Only our code writes it.
/// Numbers for the mixing: see `numbers`.
const NUMBERS: usize = 0x20;
const IDS: usize = 0x1000;
const SLOTS: usize = 1 << 14;
const NEAR: usize = 64;
/// An id no message has.
const NOBODY: u64 = 1;
const HASH: u64 = 0x9E37_79B9_7F4A_7C15;
/// Vencord's `var(--status-danger, #f04747)`, where the first is taken from the theme if that's found, and `hsl(0 85% 61% / 15%)`.
const TEXT: u32 = 0xf047_47ff;
const OVERLAY: u32 = 0xf047_4726;

// The slots: the shared memory, the two functions of Discord's, then numbers: where the message's row is in the
// caller's frame, where the id is in the row, where it is in a message, and which highlight a mention has. Then where the
// message is in the row (0: not known), its author in that, and their id in that. For "(edited)": where its message is in
// the caller's frame, Discord's two functions that draw it, and the one that gives it a colour. Last, where the time's colour is in
// what has the colours, and where the theme's red is in there (0: not known).
core::arch::global_asm!(
    r#"
.globl cc_logged_colors
.globl cc_logged_kind
.globl cc_logged_edited
.globl cc_logged_edited_too
.globl cc_logged_small
.globl cc_logged_time
.globl cc_logged_time_too
.globl cc_logged_slots
.globl cc_logged_end
.p2align 4
cc_logged_colors:
    push rbx
    push rsi
    sub rsp, 0x28
    mov rax, [rip+cc_logged_slots+24]
    mov rsi, [rbp+rax]
    mov r10, [rip+cc_logged_slots+32]
    mov rbx, [rsi+r10]
// Red is what the theme on screen means by that. Its colours are what the function gets second.
    mov r10, [rip+cc_logged_slots+120]
    test r10, r10
    je 1f
    mov r11, [rip+cc_logged_slots]
    mov eax, [r11]
    test eax, eax
    je 1f
    mov r10d, [rdx+r10]
    test r10d, r10d
    je 1f
// Not if the look was changed just now.
    lock cmpxchg [r11], r10d
1:  call [rip+cc_logged_slots+8]
    call 6f
    mov rcx, rbx
    call 7f
    je 2f
    mov ecx, [r9]
    test ecx, ecx
    je 1f
    mov [rax], ecx
1:  mov ecx, [r9+4]
    test ecx, ecx
    je 2f
    mov [rax+4], ecx
    mov [rax+8], ecx
    mov dword ptr [rax+12], 0
2:  add rsp, 0x28
    pop rsi
    pop rbx
    ret
// Mixes the text's colour with the author's, in Oklab like CSS does. Changes only that, and none of rax, rbx and rsi.
6:  mov r9, [rip+cc_logged_slots]
    mov r11, [r9+8]
    test r11, r11
    je 9f
    mov r8, [r11+8]
    test r8, r8
    je 9f
    mov rcx, [rip+cc_logged_slots+56]
    test rcx, rcx
    je 9f
    mov rcx, [rsi+rcx]
    mov rdx, [rip+cc_logged_slots+64]
    mov rcx, [rcx+rdx]
    mov rdx, [rip+cc_logged_slots+72]
    mov rcx, [rcx+rdx]
// The author's colour on the server on screen: r8d.
    movabs rdx, 0x9E3779B97F4A7C15
    imul rcx, rdx
    xor rcx, r8
    imul rdx, rcx
    shr rdx, 47
    mov r8d, 64
2:  mov r10, rdx
    shl r10, 4
    add r10, r11
    cmp [r10+0x1000], rcx
    je 3f
    cmp qword ptr [r10+0x1000], 0
    je 9f
    inc edx
    and edx, 0x1ffff
    dec r8d
    jne 2b
    ret
3:  mov r8d, [r10+0x1008]
    test r8d, r8d
    je 9f
// How much of it goes in (xmm5), and how opaque both are together (r8d), with a text that may be see-through.
    mov edx, r8d
    call 8f
    movaps xmm4, xmm0
    mov edx, [rax]
    movzx ecx, dl
    cvtsi2ss xmm1, ecx
    divss xmm1, [r9+0xb0]
    movss xmm5, [r9+16]
    movss xmm2, [r9+0xb4]
    subss xmm2, xmm5
    mulss xmm2, xmm1
    addss xmm2, xmm5
    divss xmm5, xmm2
    mulss xmm2, [r9+0xb0]
    cvtss2si r8d, xmm2
    call 8f
    shufps xmm5, xmm5, 0
    subps xmm4, xmm0
    mulps xmm4, xmm5
    addps xmm0, xmm4
    movaps xmm1, xmm0
    mulps xmm1, xmm0
    mulps xmm1, xmm0
    movaps xmm0, xmm1
    shufps xmm0, xmm0, 0
    movups xmm2, [r9+0x50]
    mulps xmm0, xmm2
    movaps xmm3, xmm1
    shufps xmm3, xmm3, 0x55
    movups xmm2, [r9+0x60]
    mulps xmm3, xmm2
    addps xmm0, xmm3
    shufps xmm1, xmm1, 0xaa
    movups xmm2, [r9+0x70]
    mulps xmm1, xmm2
    addps xmm0, xmm1
// Back to a byte each: how many of the borders between them are below it.
    xor edx, edx
    mov r11d, 3
2:  xor ecx, ecx
    mov r10d, 128
3:  add ecx, r10d
    comiss xmm0, [r9+rcx*4+0x5fc]
    ja 4f
    sub ecx, r10d
4:  shr r10d, 1
    jne 3b
    shl edx, 8
    or edx, ecx
    shufps xmm0, xmm0, 0x39
    dec r11d
    jne 2b
    shl edx, 8
    or edx, r8d
    mov [rax], edx
9:  ret
// The colour edx as the cube roots of what the eye's cones get: xmm0. Changes xmm1, xmm2, xmm3, ecx and r10.
8:  mov r10d, edx
    shr r10d, 24
    movss xmm0, [r9+r10*4+0x200]
    shufps xmm0, xmm0, 0
    movups xmm1, [r9+0x20]
    mulps xmm0, xmm1
    mov r10d, edx
    shr r10d, 16
    movzx r10d, r10b
    movss xmm1, [r9+r10*4+0x200]
    shufps xmm1, xmm1, 0
    movups xmm2, [r9+0x30]
    mulps xmm1, xmm2
    addps xmm0, xmm1
    mov r10d, edx
    shr r10d, 8
    movzx r10d, r10b
    movss xmm1, [r9+r10*4+0x200]
    shufps xmm1, xmm1, 0
    movups xmm2, [r9+0x40]
    mulps xmm1, xmm2
    addps xmm0, xmm1
// A third of the number's bits is close, and Newton's method does the rest.
    cvtdq2ps xmm1, xmm0
    movups xmm3, [r9+0x80]
    mulps xmm1, xmm3
    cvtps2dq xmm1, xmm1
    movups xmm3, [r9+0x90]
    paddd xmm1, xmm3
    mov ecx, 4
2:  movaps xmm2, xmm1
    mulps xmm2, xmm2
    movaps xmm3, xmm0
    divps xmm3, xmm2
    addps xmm3, xmm1
    addps xmm3, xmm1
    movups xmm1, [r9+0x80]
    mulps xmm1, xmm3
    dec ecx
    jne 2b
    movaps xmm0, xmm1
    ret
.p2align 4
cc_logged_kind:
    push rbx
    sub rsp, 0x20
    mov rax, [rip+cc_logged_slots+40]
    mov rbx, [rcx+rax]
    call [rip+cc_logged_slots+16]
    mov rcx, rbx
    call 7f
    je 2f
    cmp dword ptr [r9+4], 0
    je 2f
    mov eax, [rip+cc_logged_slots+48]
2:  add rsp, 0x20
    pop rbx
    ret
// Whether the id in rcx is there: not zero. r9 is the shared memory; keeps rax.
7:  mov r9, [rip+cc_logged_slots]
    movabs rdx, 0x9E3779B97F4A7C15
    imul rdx, rcx
    shr rdx, 50
    mov r8d, 64
3:  mov r10, [r9+rdx*8+0x1000]
    test r10, r10
    je 5f
    cmp r10, rcx
    je 4f
    inc edx
    and edx, 0x3fff
    dec r8d
    jne 3b
    ret
4:  test rcx, rcx
5:  ret
// "(edited)" is about to be drawn, by the first or the second of the functions, which get everything as it was.
.p2align 4
cc_logged_edited:
    mov r11, [rip+cc_logged_slots+88]
    jmp 1f
cc_logged_edited_too:
    mov r11, [rip+cc_logged_slots+96]
1:  push rcx
    push rdx
    push r8
    push r9
    mov rax, [rip+cc_logged_slots+80]
    mov rax, [rbp+rax]
    mov rcx, [rip+cc_logged_slots+40]
    mov rcx, [rax+rcx]
    xor eax, eax
    call 7b
    je 2f
    mov eax, [r9]
2:  mov [r9+24], eax
    pop r9
    pop r8
    pop rdx
    pop rcx
    jmp r11
// In place of what gets a message's time its colour: mov r14d, [rax]; mov r12b, 1. The message's id is in rdi, and nothing else
// is in the registers that functions may change.
.p2align 4
cc_logged_time:
    mov r14d, [rax]
    mov r12b, 1
    mov rcx, rdi
    call 7b
    je 1f
    mov eax, [r9]
    test eax, eax
    cmovne r14d, eax
1:  ret
// The same where messages are laid out another way: mov edx, [rsi + colour]. r13 is where the id is, and rax is still needed.
.p2align 4
cc_logged_time_too:
    mov rdx, [rip+cc_logged_slots+112]
    mov edx, [rsi+rdx]
    push rdx
    mov rcx, [r13]
    call 7b
    pop rdx
    je 1f
    mov ecx, [r9]
    test ecx, ecx
    cmovne edx, ecx
1:  ret
// (what's drawn, its colour)
.p2align 4
cc_logged_small:
    mov r10, [rip+cc_logged_slots]
    xor eax, eax
    xchg eax, [r10+24]
    test eax, eax
    cmovne edx, eax
    jmp [rip+cc_logged_slots+104]
.p2align 3
cc_logged_slots: .fill 16, 8, 0
cc_logged_end:
"#
);
extern "C" {
    fn cc_logged_colors();
    fn cc_logged_kind();
    fn cc_logged_edited();
    fn cc_logged_edited_too();
    fn cc_logged_small();
    fn cc_logged_time();
    fn cc_logged_time_too();
    static cc_logged_slots: u8;
    static cc_logged_end: u8;
}

/// Where the parts for "(edited)" are: the two that come before Discord's, and the one for the colour.
fn small() -> [usize; 3] {
    [cc_logged_edited as *const () as usize, cc_logged_edited_too as *const () as usize, cc_logged_small as *const () as usize]
        .map(|a| a - cc_logged_colors as *const () as usize)
}

/// The instructions, where the second part starts and where the slots are.
fn code() -> (Vec<u8>, usize, usize) {
    unsafe {
        let a = cc_logged_colors as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_logged_end)).to_vec(), at(cc_logged_kind as *const () as _), at(&raw const cc_logged_slots))
    }
}

fn number(b: &[u8]) -> usize {
    u32::from_le_bytes(b.try_into().unwrap()) as usize
}

/// What the mixing needs: how much red, green and blue light the eye's three cones get, and the way back; a third and
/// where cube roots start; 255 and 1; from 0x200 on how much light each byte of a colour is, and from 0x600 on where the
/// next byte starts.
fn numbers() -> Vec<u8> {
    let light = |x: f64| (if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }) as f32;
    let mut v = vec![0f32; 0x400];
    let rows = |at: usize, m: [f32; 9], v: &mut Vec<f32>| {
        for i in 0..9 {
            v[at / 4 + i % 3 * 4 + i / 3] = m[i]
        }
    };
    rows(0x20, [0.41222147, 0.53633254, 0.051445995, 0.2119035, 0.6806995, 0.10739696, 0.08830246, 0.28171884, 0.6299787], &mut v);
    rows(0x50, [4.0767417, -3.3077116, 0.23096994, -1.268438, 2.6097574, -0.3413194, -0.0041960863, -0.7034186, 1.7076147], &mut v);
    for i in 0..4 {
        (v[0x20 + i], v[0x24 + i]) = (1. / 3., f32::from_bits(0x2a51_19f2))
    }
    (v[0x2c], v[0x2d]) = (255., 1.);
    for i in 0..256 {
        v[0x80 + i] = light(i as f64 / 255.)
    }
    for i in 0..255 {
        v[0x180 + i] = light((i as f64 + 0.5) / 255.)
    }
    v[NUMBERS / 4..].iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Whether a function fills in the colours the way we change them: the text's first, then the background and
/// its other look, then the bar, with the text's of a message that failed to send further on.
fn fits(d: &[u8]) -> bool {
    // mov [rsi + to], ecx after mov ecx, [rsp + s]; and mov [rsp + s], eax after mov eax, [rdx + color]
    let from = |to: &[u8]| {
        let s = d[d.windows(4 + to.len()).position(|w| w[..3] == [0x8b, 0x4c, 0x24] && &w[4..] == to)? + 3];
        let i = d.windows(10).position(|w| w[..2] == [0x8b, 0x82] && w[6..] == [0x89, 0x44, 0x24, s])?;
        Some(number(&d[i + 2..i + 6]))
    };
    let (Some(text), Some(back), Some(other), Some(_)) = (from(&[0x89, 0x0e]), from(&[0x89, 0x4e, 4]), from(&[0x89, 0x4e, 8]), from(&[0x89, 0x4e, 12])) else {
        return false;
    };
    let failed = [&[0x8b, 0xaf][..], &(text as u32 + 4).to_le_bytes()].concat();
    other == back + 4 && memchr::memmem::find(d, &failed).is_some() && memchr::memmem::find(d, &[0x89, 0x6e, 0x30]).is_some()
}

/// What lays out a message: what picks its colours, where that's called, where the row is in the caller's frame, and where a message's id is in the row.
pub struct Row {
    colors: usize,
    pub site: usize,
    row: usize,
    pub id: usize,
}

pub fn row(pe: &Pe) -> Result<Row> {
    let body = |f: usize| -> Result<(usize, &[u8])> {
        let (a, z) = pe.function_range(f)?;
        Ok((a, pe.bytes(a, z - a).context("deleted messages: no code")?))
    };
    let one = |mut v: Vec<usize>, what: &str| -> Result<usize> {
        v.sort_unstable();
        v.dedup();
        let [x] = v[..] else { bail!("deleted messages: found {} {what}", v.len()) };
        Ok(x)
    };

    // Three of the colours are written out in it.
    let mut v = vec![];
    for at in pe.code_matches(&Regex::new(r"(?s-u)\xba\xff\xc6\x47\x85\xe8")?)? {
        let (a, d) = body(at)?;
        if [0xb845_c1ffu32, 0xab5d_8aff].iter().all(|c| memchr::memmem::find(d, &[&[0xba][..], &c.to_le_bytes()].concat()).is_some()) && fits(d) {
            v.push(a)
        }
    }
    let colors = one(v, "ways to pick colours")?;
    let rows = pe.users_of_file("row_body.rs")?;
    let mut v = vec![];
    for at in pe.callers(colors)? {
        if rows.contains(&pe.function_start(at)?) {
            v.push(at)
        }
    }
    let site = one(v, "places that lay out a message")?;
    let (_, d) = body(site)?;
    // mov [rbp + row], rdx, once, before anything else is called with it.
    let re = Regex::new(r"(?s-u)\x48\x89\x95(....)")?;
    let v = re.captures_iter(&d[..d.len().min(0x80)]).map(|c| number(&c[1])).collect();
    let row = one(v, "rows")?;
    // mov rdx, [rsi + id]; mov r8b, [rsi + id + 9]; mov rcx, rdi; call: whether sending the message failed
    let v = pe
        .code_matches(&Regex::new(r"(?s-u)\x48\x8b\x96....\x44\x8a\x86....\x48\x89\xf9\xe8")?)?
        .into_iter()
        .filter_map(|at| {
            let b = pe.bytes(at, 14)?;
            let id = number(&b[3..7]);
            // mov rax, [rbp + row]; mov rdx, [rax + id]
            let used = [&[0x48, 0x8b, 0x85][..], &(row as u32).to_le_bytes(), &[0x48, 0x8b, 0x90], &b[3..7]].concat();
            (number(&b[10..14]) == id + 9 && memchr::memmem::find(d, &used).is_some()).then_some(id)
        })
        .collect();
    let id = one(v, "ids of a row")?;
    Ok(Row { colors, site, row, id })
}

pub fn find(pe: &Pe) -> Result<Extension> {
    let body = |f: usize| -> Result<(usize, &[u8])> {
        let (a, z) = pe.function_range(f)?;
        Ok((a, pe.bytes(a, z - a).context("deleted messages: no code")?))
    };
    let to = |at: usize, d: &[u8]| (at + 4).wrapping_add(i32::from_le_bytes(d.try_into().unwrap()) as isize as usize);
    let patch =
        |at: usize| -> Result<Patch> { Ok(Patch { what: "deleted messages".into(), rva: at, old: pe.bytes(at, 4).context("code")?.into(), new: vec![] }) };
    let Row { colors, site, row, id } = row(pe)?;
    let (_, d) = body(site)?;

    // mov rax, [r13 + id]; mov [..], rax; mov [..], rax; mov dl, [rbx + mentions]; mov rcx, r13; call; cmp al, 3; mov [..]; mov [..]; ja;
    // movzx eax, al; lea rcx, [table]; movsxd rax, [rcx + rax * 4]; add rax, rcx; jmp rax
    let re = Regex::new(concat!(
        r"(?s-u)\x49\x8b\x85(....)\x48\x89\x85....\x48\x89\x85....\x8a\x93....\x4c\x89\xe9\xe8(....)\x3c\x03.{14}\x0f\x87....",
        r"\x0f\xb6\xc0\x48\x8d\x0d(....)\x48\x63\x04\x81\x48\x01\xc8\xff\xe0"
    ))?;
    let mut v = vec![];
    for f in pe.users_of(b"message-preview")? {
        let (a, d) = body(f)?;
        for c in re.captures_iter(d) {
            let g = |i: usize| (a + c.get(i).unwrap().start(), &c[i]);
            let table = to(g(3).0, g(3).1);
            // mov eax, 12; mov ecx, 4: the bar and the background
            let kinds: Vec<usize> = (0..4)
                .filter(|i| {
                    pe.bytes(table + i * 4, 4).and_then(|b| pe.bytes(table.wrapping_add(i32::from_le_bytes(b.try_into().unwrap()) as isize as usize), 10))
                        == Some(&[0xb8, 12, 0, 0, 0, 0xb9, 4, 0, 0, 0])
                })
                .collect();
            if let [kind] = kinds[..] {
                v.push((g(2).0, to(g(2).0, g(2).1), number(&c[1]), kind))
            }
        }
    }
    let [(highlight, kind, message, mention)] = v[..] else { bail!("deleted messages: found {} highlights", v.len()) };

    // Without the author, only their colours are missing.
    let author = author(d, row).unwrap_or_else(|e| {
        eprintln!("RoleColorEverywhere in messages: {e:#}");
        [0; 3]
    });
    let (mut code, second, slots) = code();
    for (i, n) in [row, id, message, mention].into_iter().chain(author).enumerate() {
        code[slots + 24 + i * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes())
    }
    // Without this, it's the same red with every theme.
    match danger(pe, colors) {
        Ok(at) => code[slots + 120..][..8].copy_from_slice(&(at as u64).to_le_bytes()),
        Err(e) => eprintln!("red of the theme: {e:#}"),
    }
    let (mut functions, mut calls) = (vec![(slots + 8, colors), (slots + 16, kind)], vec![(patch(site + 1)?, 0), (patch(highlight)?, second)]);
    // Without this, only "(edited)" stays grey.
    match edited(pe, pe.function_start(highlight)?, message) {
        Ok(e) => {
            code[slots + 80..][..8].copy_from_slice(&(e.frame as u64).to_le_bytes());
            functions.extend([(slots + 88, e.draw), (slots + 96, e.other.unwrap_or(e.draw)), (slots + 104, e.color)]);
            for (at, part) in e.calls {
                calls.push((patch(at + 1)?, small()[part]))
            }
        }
        Err(e) => eprintln!("\"(edited)\" of deleted messages: {e:#}"),
    }
    let mut x = Extension::hooks(code, slots, functions, calls);
    // Without this, only when it was written stays grey.
    match time(pe) {
        Ok(at) => x.instead(pe, at, cc_logged_time as *const () as usize - cc_logged_colors as *const () as usize)?,
        Err(e) => eprintln!("times of deleted messages: {e:#}"),
    }
    match time_too(pe) {
        Ok((at, color)) => {
            x.instead(pe, at, cc_logged_time_too as *const () as usize - cc_logged_colors as *const () as usize)?;
            x.number(slots + 112, color)
        }
        Err(e) => eprintln!("times of deleted messages in the other layout: {e:#}"),
    }
    Ok(x)
}

/// Where the theme's red is in the colours that `colors` gets.
fn danger(pe: &Pe, colors: usize) -> Result<usize> {
    let p = crate::embeds::places(pe, &["status-danger", "text-default"])?;
    // The first it takes is the text's: mov eax, [rdx + colour]
    let first = Regex::new(r"(?s-u)\x8b\x82(....)")?.captures(pe.bytes(colors, 0x60).context("code")?).map(|c| number(&c[1]));
    if first != Some(p[1] * 4) {
        bail!("the colours are somewhere else")
    }
    Ok(p[0] * 4)
}

/// Where the colour of a message's time is picked.
fn time(pe: &Pe) -> Result<usize> {
    // mov rdi, [r15 + id]; mov [rbp + id], rdi; ..; one of two colours: add rax, ..; jmp; ..; add rax, ..; mov r14d, [rax]; mov r12b, 1; ..;
    // lea rcx, ..; call. And then the id goes into the name: lea r12, [rbp + id]
    let re = Regex::new(concat!(
        r"(?s-u)\x49\x8b\xbf....\x48\x89\xbd(....).{20,90}?\x48\x05....\xeb.\x48\x83\xc0.\x48\x05....(\x44\x8b\x30\x41\xb4\x01)",
        r"\x44\x88\xa5....\xc6\x85....\x00\x44\x88\xa5....\x48\x8d\x8d....\xe8.*?\x4c\x8d\xa5(....)"
    ))?;
    let mut v = vec![];
    for f in pe.users_of(b"\x0dmessage-time-\xc0")? {
        let (a, z) = pe.function_range(f)?;
        if let Some(c) = re.captures(pe.bytes(a, z - a).context("code")?).filter(|c| c[1] == c[3]) {
            v.push(a + c.get(2).unwrap().start())
        }
    }
    let [at] = v[..] else { bail!("found {}", v.len()) };
    Ok(at)
}

/// The same for the other layout, and where the colour is.
fn time_too(pe: &Pe) -> Result<(usize, usize)> {
    // The id is what's in the time's name: mov rax, [rcx + id]; mov [rbp + ..], rax; ..; lea r13, [rbp + ..]
    let first = Regex::new(r"(?s-u)\x48\x8b\x81(....)\x48\x89\x85(....).{20,140}?\x4c\x8d\xad(....)")?;
    // mov edx, [rsi + colour]; ..; mov rcx, rax; call; nop; mov r15, rax; mov [..], rax; lea r8, ..; mov [r8], r13; mov [r8 + 8], r14; ..; lea rdx, "message-time-"
    let re = Regex::new(
        r"(?s-u)(\x8b\x96(....))\xc6\x85....\x00\x48\x89\xc1\xe8....\x90\x49\x89\xc7\x48\x89\x45.\x4c\x8d\x45.\x4d\x89\x28\x4d\x89\x70\x08\xc6\x85.....\x48\x8d\x15(....)",
    )?;
    let names = pe.find_rdata(b"\x0dmessage-time-\xc0")?;
    let mut v = vec![];
    for f in pe.users_of(b"\x0dmessage-time-\xc0")? {
        let (a, z) = pe.function_range(f)?;
        let d = pe.bytes(a, z - a).context("code")?;
        if !first.captures(&d[..d.len().min(0x140)]).is_some_and(|c| c[2] == c[3]) {
            continue;
        }
        for c in re.captures_iter(d) {
            let g = c.get(3).unwrap();
            let name = (a + g.end()).wrapping_add(i32::from_le_bytes(g.as_bytes().try_into().unwrap()) as isize as usize);
            if names.contains(&name) {
                v.push((a + c.get(1).unwrap().start(), u32::from_le_bytes(c[2].try_into().unwrap()) as usize))
            }
        }
    }
    let [one] = v[..] else { bail!("found {}", v.len()) };
    if one.1 > 0x2000 {
        bail!("no colour")
    }
    Ok(one)
}

/// What draws "(edited)": where the message is in the frame of the function that lays it out, the function that draws it,
/// another that only calls that one, what gives it its colour, and the calls with the part of ours each gets.
struct Edited {
    frame: usize,
    draw: usize,
    other: Option<usize>,
    color: usize,
    calls: Vec<(usize, usize)>,
}

fn edited(pe: &Pe, row: usize, id: usize) -> Result<Edited> {
    if !pe.users_of(b"\x0fmessage-edited-\xc0")?.contains(&row) {
        bail!("drawn somewhere else")
    }
    // mov edx, [rsi + muted]; mov bl, 1; ..; mov rcx, rax; call; ..; mov rcx, rax; mov dl, 0x33; call
    let re = Regex::new(r"(?s-u)\x8b\x96....\xb3\x01(?:\x88\x5d.){3}\x48\x89\xc1\xe8(....)\x90(?:\x88\x5d.){3}\x48\x89\xc1\xb2\x33\xe8")?;
    let [at] = pe.code_matches(&re)?[..] else { bail!("no text with that colour") };
    let (at, draw) = (at + 20, pe.function_start(at)?);
    let color = (at + 5).wrapping_add(i32::from_le_bytes(pe.bytes(at + 1, 4).context("code")?.try_into()?) as isize as usize);
    let (mut calls, mut other) = (vec![(at, 2)], vec![]);
    for c in pe.callers(draw)? {
        let f = pe.function_start(c)?;
        if f == row {
            calls.push((c, 0));
            continue;
        }
        let more = pe.callers(f)?;
        if !more.is_empty() && more.iter().all(|c| pe.function_start(*c).is_ok_and(|f| f == row)) {
            other.push(f);
            calls.extend(more.into_iter().map(|c| (c, 1)))
        }
    }
    if other.len() > 1 || !(2..=6).contains(&calls.len()) {
        bail!("{} functions and {} calls draw it", other.len(), calls.len())
    }
    // mov rax, [rbp + message]; lea r15, [rax + id]
    let (a, z) = pe.function_range(row)?;
    let d = pe.bytes(a, z - a).context("code")?;
    let id: String = (id as u32).to_le_bytes().iter().map(|b| format!(r"\x{b:02x}")).collect();
    let frames: HashSet<usize> = Regex::new(&format!(r"(?s-u)\x48\x8b\x85(....)\x4c\x8d\xb8{id}"))?.captures_iter(d).map(|c| number(&c[1])).collect();
    let Some(&frame) = frames.iter().next().filter(|_| frames.len() == 1) else { bail!("found {} messages in the frame", frames.len()) };
    // It's put there once: mov [rbp + message], r13
    let put = Regex::new(&format!(
        r"(?s-u)[\x48\x4c]\x89[\x85\x8d\x95\x9d\xa5\xad\xb5\xbd]{}",
        (frame as u32).to_le_bytes().iter().map(|b| format!(r"\x{b:02x}")).collect::<String>()
    ))?
    .find_iter(d)
    .count();
    if put != 1 {
        bail!("the message in the frame is set {put} times")
    }
    Ok(Edited { frame, draw, other: other.pop(), color, calls })
}

/// Where a message is in its row, the author in that, and their id in that.
fn author(d: &[u8], row: usize) -> Result<[usize; 3]> {
    let all = |re: &str| -> Result<HashSet<Vec<usize>>> {
        Ok(Regex::new(re)?
            .captures_iter(d)
            .map(|c| c.iter().skip(1).flatten().map(|g| g.as_bytes().iter().rev().fold(0, |n, b| n << 8 | *b as usize)).collect())
            .collect())
    };
    // mov rcx, [rbp + row]; mov r13, [rcx + message]; ..; test byte [r13 + ..], 1
    let row: String = (row as u32).to_le_bytes().iter().map(|b| format!(r"\x{b:02x}")).collect();
    let message = all(&format!(r"(?s-u)\x48\x8b\x8d{row}\x4c\x8b\xa9(....).{{20,60}}?\x41\xf6\x85....\x01"))?;
    // Whether it's your own: mov rcx, [r13 + author]; mov rcx, [rcx + id]; cmp [rax + ..], rcx; jne; and when it was
    // written, from its id: mov rax, [r13 + ..]; shr rax, 22
    let author = all(r"(?s-u)\x49\x8b\x8d(....)\x48\x8b\x49(.)\x48\x39\x48.\x0f\x85....\x49\x8b\x85....\x48\xc1\xe8\x16")?;
    let one = |v: HashSet<Vec<usize>>, what: &str| if v.len() == 1 { Ok(v.into_iter().next().unwrap()) } else { bail!("found {} {what}", v.len()) };
    let (m, a) = (one(message, "messages in a row")?, one(author, "authors")?);
    Ok([m[0], a[0], a[1]])
}

/// What's in the shared memory. `at` is 0 without the hook.
#[derive(Default)]
pub struct Marks {
    at: usize,
    pid: u32,
    used: HashSet<usize>,
    ids: HashMap<u64, usize>,
}

impl Marks {
    pub fn new(at: usize, pid: u32) -> Self {
        Self { at, pid, ..Default::default() }
    }
    /// Without the hook, deleted messages get a note instead.
    pub fn on(&self) -> bool {
        self.at != 0
    }
    /// Where the text's colour is, for dimmed.rs.
    pub fn red(&self) -> usize {
        self.at
    }
    /// Where a new id goes: close to where its hash points, so that the code finds it.
    fn slot(&mut self, id: u64) -> Option<usize> {
        if id == 0 || self.ids.contains_key(&id) {
            return None;
        }
        let h = (id.wrapping_mul(HASH) >> 50) as usize;
        let s = (0..NEAR).map(|i| (h + i) % SLOTS).find(|s| !self.used.contains(s))?;
        self.used.insert(s);
        self.ids.insert(id, s);
        Some(IDS + s * 8)
    }
    pub fn add<'a>(&mut self, ids: impl IntoIterator<Item = &'a String>) {
        if !self.on() {
            return;
        }
        for id in ids.into_iter().filter_map(|i| i.parse().ok()) {
            if let Some(o) = self.slot(id) {
                launch::poke(self.pid, self.at + o, &id.to_le_bytes())
            }
        }
    }
    /// Takes a message's highlight away, or gives it back. Its place stays taken, by no message's id, so that those after it are found.
    pub fn highlight(&mut self, id: &str, on: bool) {
        if !self.on() {
            return;
        }
        match id.parse().ok().and_then(|n| self.change(n, on)) {
            Some((o, n)) => launch::poke(self.pid, self.at + o, &n.to_le_bytes()),
            None => {
                if on {
                    self.add([&id.to_string()])
                }
            }
        }
    }
    fn change(&self, id: u64, on: bool) -> Option<(usize, u64)> {
        Some((IDS + self.ids.get(&id)? * 8, if on { id } else { NOBODY }))
    }
    pub fn style(&self, s: &Settings) {
        if self.on() {
            launch::poke(self.pid, self.at, &look(s))
        }
    }
    /// Gives messages their author's colour, from the memory with everybody's.
    pub fn roles(&self, colors: &colors::Colors, s: &Settings) {
        if !self.on() {
            return;
        }
        let [(a, from), (b, share)] = mix(colors.at(), s);
        // What it's used with is there first.
        launch::poke(self.pid, self.at + NUMBERS, &numbers());
        launch::poke(self.pid, self.at + b, &share);
        launch::poke(self.pid, self.at + a, &from);
    }
}
fn mix(colors: usize, s: &Settings) -> [(usize, Vec<u8>); 2] {
    let share = s.role_message_saturation.min(100);
    let from = if s.colored_messages() && share > 0 { colors as u64 } else { 0 };
    [(ROLES, from.to_le_bytes().into()), (SHARE, (share as f32 / 100.).to_le_bytes().into())]
}
fn look(s: &Settings) -> Vec<u8> {
    match (s.red_deletes(), &*s.delete_style) {
        (false, _) => [0, 0],
        (_, "overlay") => [0, OVERLAY],
        _ => [TEXT, 0],
    }
    .map(u32::to_le_bytes)
    .concat()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::arch::asm;

    /// The shared memory with these ids in it.
    pub fn filled(ids: &[u64]) -> Vec<u64> {
        let (mut m, mut room) = (Marks::default(), vec![0u64; ROOM / 8]);
        for id in ids {
            let o = m.slot(*id).unwrap();
            room[o / 8] = *id
        }
        room
    }

    // Stand-ins for Discord's two functions. They change everything a function may change.
    core::arch::global_asm!(
        r#"
    .globl cc_test_text
    .globl cc_test_kept
    cc_test_colors:
        mov eax, [rip+cc_test_text]
        mov dword ptr [rcx], eax
        mov dword ptr [rcx+4], 2
        mov dword ptr [rcx+8], 3
        mov dword ptr [rcx+12], 4
        mov rax, rcx
        lea r10, [rsp+8]
        test r10b, 15
        je 1f
        int3
    1:  pcmpeqd xmm0, xmm0
        pcmpeqd xmm1, xmm1
        pcmpeqd xmm2, xmm2
        pcmpeqd xmm3, xmm3
        pcmpeqd xmm4, xmm4
        pcmpeqd xmm5, xmm5
        xor ecx, ecx
        xor edx, edx
        xor r8d, r8d
        mov r9, -1
        mov r10, -1
        mov r11, -1
        ret
    cc_test_kind:
        movzx eax, dl
        xor ecx, ecx
        mov r9, -1
        ret
    .data
    cc_test_text: .long 1
    .text
    // Calls r14 with every register a function has to keep set to something, and leaves how many it didn't keep in r12.
    cc_test_kept:
        push rbx
        push rsi
        push rdi
        push r12
        push r13
        push r14
        push r15
        push rbp
        sub rsp, 0xc8
        movups [rsp+0x20], xmm6
        movups [rsp+0x30], xmm7
        movups [rsp+0x40], xmm8
        movups [rsp+0x50], xmm15
        mov [rsp+0x60], rcx
        mov rax, rcx
        mov rbp, rdx
        mov rcx, r8
        mov rbx, 11
        mov rsi, 12
        mov rdi, 13
        mov r12, 14
        mov r13, 15
        mov r14, 16
        mov r15, 17
        movq xmm6, rbx
        movq xmm7, rsi
        movq xmm8, rdi
        movq xmm15, r12
        mov [rsp+0x68], rdx
        call rax
        xor edx, edx
        cmp rbx, 11
        setne dl
        cmp rsi, 12
        setne cl
        or dl, cl
        cmp rdi, 13
        setne cl
        or dl, cl
        cmp r12, 14
        setne cl
        or dl, cl
        cmp r13, 15
        setne cl
        or dl, cl
        cmp r14, 16
        setne cl
        or dl, cl
        cmp r15, 17
        setne cl
        or dl, cl
        cmp rbp, [rsp+0x68]
        setne cl
        or dl, cl
        movq r8, xmm6
        cmp r8, 11
        setne cl
        or dl, cl
        movq r8, xmm7
        cmp r8, 12
        setne cl
        or dl, cl
        movq r8, xmm8
        cmp r8, 13
        setne cl
        or dl, cl
        movq r8, xmm15
        cmp r8, 14
        setne cl
        or dl, cl
        movzx eax, dl
        movups xmm6, [rsp+0x20]
        movups xmm7, [rsp+0x30]
        movups xmm8, [rsp+0x40]
        movups xmm15, [rsp+0x50]
        add rsp, 0xc8
        pop rbp
        pop r15
        pop r14
        pop r13
        pop r12
        pop rdi
        pop rsi
        pop rbx
        ret
    "#
    );
    extern "C" {
        fn cc_test_colors();
        fn cc_test_kind();
        static mut cc_test_text: u32;
        fn cc_test_kept(code: *const u8, frame: *const u64, out: *mut u32) -> u64;
    }

    /// How many registers `code` doesn't keep that it has to. It gets `first` as its first and third argument.
    pub unsafe fn kept(code: *const u8, first: *mut u64) -> u64 {
        unsafe { cc_test_kept(code, first, first as _) }
    }

    /// The tests share the text's colour.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Mixes a text's colour in the row of a message by `author`, or in one where the author can't be found.
    fn mixed(room: &[u64], text: &[u32], id: u64, author: u64, found: bool) -> Vec<u32> {
        use windows_sys::Win32::System::Memory::*;
        let (mut c, _, slots) = code();
        let who = [0u64, 0, 0, author];
        let message = [0u64, 0, who.as_ptr() as u64];
        let row = [0u64, id, message.as_ptr() as u64];
        let frame = [0u64, row.as_ptr() as u64];
        for (i, v) in
            [room.as_ptr() as u64, cc_test_colors as *const () as u64, cc_test_kind as *const () as u64, 8, 8, 8, 3, if found { 16 } else { 0 }, 16, 24]
                .into_iter()
                .enumerate()
        {
            c[slots + i * 8..][..8].copy_from_slice(&v.to_le_bytes())
        }
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
            let out = text
                .iter()
                .map(|t| {
                    let mut o = [0u32; 4];
                    cc_test_text = *t;
                    assert_eq!(cc_test_kept(at, frame.as_ptr(), o.as_mut_ptr()), 0);
                    cc_test_text = 1;
                    assert_eq!(o[1..], [2, 3, 4]);
                    o[0]
                })
                .collect();
            VirtualFree(at as _, 0, MEM_RELEASE);
            out
        }
    }

    /// What CSS says color-mix(in oklab, role share%, text) is.
    fn css(role: u32, text: u32, share: f64) -> [f64; 4] {
        let lab = |c: u32| {
            let [r, g, b] = [24, 16, 8].map(|s| {
                let x = (c >> s & 255) as f64 / 255.;
                if x <= 0.04045 {
                    x / 12.92
                } else {
                    ((x + 0.055) / 1.055).powf(2.4)
                }
            });
            let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
            let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
            let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
            [
                0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
                1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
                0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
            ]
        };
        let (a, b, ta) = (lab(role), lab(text), (text & 255) as f64 / 255.);
        let alpha = share + (1. - share) * ta;
        let [l, x, y] = std::array::from_fn(|i| (a[i] * share + b[i] * (1. - share) * ta) / alpha);
        let c = [l + 0.3963377774 * x + 0.2158037573 * y, l - 0.1055613458 * x - 0.0638541728 * y, l - 0.0894841775 * x - 1.2914855480 * y].map(|v| v * v * v);
        let [r, g, b] =
            [[4.0767416621, -3.3077115913, 0.2309699292], [-1.2684380046, 2.6097574011, -0.3413193965], [-0.0041960863, -0.7034186147, 1.7076147010]].map(
                |m| {
                    let v = m[0] * c[0] + m[1] * c[1] + m[2] * c[2];
                    (if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 }).clamp(0., 1.) * 255.
                },
            );
        [r, g, b, alpha * 255.]
    }

    #[test]
    fn texts_get_their_authors_color() {
        let _one = ONE.lock();
        let (guild, author, message) = (7_000_000_001u64, 1_300_000_000_000_000_123u64, 1_400_000_000_000_000_000u64);
        let mut x = Settings { role_messages: true, ..Default::default() };
        x.plugins.role_color_everywhere = true;
        let mut colors = vec![0u64; colors::ROOM / 8];
        colors[1] = guild;
        // A color as colors.rs writes it, in the second place because the first is taken.
        let key = author.wrapping_mul(HASH) ^ guild;
        let slot = 0x1000 / 8 + (key.wrapping_mul(HASH) >> 47) as usize * 2;
        (colors[slot], colors[slot + 2]) = (1, key);
        let mut room = vec![0u64; ROOM / 8];
        for (i, n) in numbers().chunks(8).enumerate() {
            room[NUMBERS / 8 + i] = u64::from_le_bytes(n.try_into().unwrap())
        }
        let set = |room: &mut Vec<u64>, x: &Settings, colors: &[u64]| {
            for (o, b) in mix(colors.as_ptr() as usize, x) {
                let mut n = [0; 8];
                n[..b.len()].copy_from_slice(&b);
                room[o / 8] = u64::from_le_bytes(n)
            }
        };
        let mut seed = 5u64;
        let mut next = || {
            seed = seed.wrapping_mul(HASH).wrapping_add(0x1234567);
            (seed >> 32) as u32
        };
        let mut texts: Vec<u32> = vec![0xdbdee1ff, 0x313338ff, 0xffffffff, 0x000000ff, 0xff0000ff, 0x00ff00ff, 0x0000ffff, 0xdbdee180, 0x12345600, 0xffffff01];
        texts.extend((0..150).map(|i| next() | if i % 3 == 0 { 0 } else { 0xff }));
        let mut roles: Vec<u32> = vec![0xe74c3cff, 0x000001ff, 0xffffffff, 0x0000ffff, 0x00ff00ff, 0xff0000ff];
        roles.extend((0..40).map(|_| next() | 0xff));
        for share in [10, 30, 70, 100] {
            x.role_message_saturation = share;
            set(&mut room, &x, &colors);
            for role in &roles {
                colors[slot + 3] = *role as u64;
                for (t, got) in texts.iter().zip(mixed(&room, &texts, message, author, true)) {
                    let want = css(*role, *t, share as f64 / 100.);
                    for (i, w) in want.into_iter().enumerate() {
                        let g = (got >> (24 - i * 8) & 255) as f64;
                        assert!((g - w).abs() < 0.52, "{role:08x} {t:08x} {share}: {got:08x}, not {want:?}")
                    }
                }
            }
        }
        // Everything that leaves the text as it is.
        let same = |room: &[u64], author: u64, found: bool| assert_eq!(mixed(room, &texts, message, author, found), texts);
        same(&room, author + 1, true);
        same(&room, author, false);
        colors[slot + 3] = 0;
        same(&room, author, true);
        colors[slot + 3] = 0xe74c3cff;
        colors[1] = 0;
        same(&room, author, true);
        colors[1] = guild + 1;
        same(&room, author, true);
        colors[1] = guild;
        assert_ne!(mixed(&room, &texts[..1], message, author, true)[0], texts[0]);
        for (on, plugin, share) in [(false, true, 30), (true, false, 30), (true, true, 0)] {
            (x.role_messages, x.plugins.role_color_everywhere, x.role_message_saturation) = (on, plugin, share);
            set(&mut room, &x, &colors);
            same(&room, author, true);
        }
        // Deleted messages stay red.
        (x.role_messages, x.plugins.role_color_everywhere, x.role_message_saturation, x.plugins.message_logger, x.delete_style) =
            (true, true, 30, true, "text".into());
        set(&mut room, &x, &colors);
        room[0] = u64::from_le_bytes(look(&x).try_into().unwrap());
        let o = Marks::default().slot(message).unwrap();
        room[o / 8] = message;
        assert_eq!(mixed(&room, &texts[..1], message, author, true)[0], TEXT);
        assert_ne!(mixed(&room, &texts[..1], message + 1, author, true)[0], TEXT);
    }

    /// Runs the real instructions with a shared memory of ours.
    fn run(room: &[u64], id: u64) -> ([u32; 4], u8) {
        themed(room, id, &[])
    }
    /// With a theme, its red is the third colour.
    fn themed(room: &[u64], id: u64, theme: &[u32]) -> ([u32; 4], u8) {
        use windows_sys::Win32::System::Memory::*;
        let (mut c, second, slots) = code();
        let row = [0u64, id];
        let frame = [0u64, row.as_ptr() as u64];
        for (i, v) in [room.as_ptr() as u64, cc_test_colors as *const () as u64, cc_test_kind as *const () as u64, 8, 8, 8, 3].into_iter().enumerate() {
            c[slots + i * 8..][..8].copy_from_slice(&v.to_le_bytes())
        }
        if !theme.is_empty() {
            c[slots + 120..][..8].copy_from_slice(&8u64.to_le_bytes())
        }
        let (mut out, mut kind) = ([0u32; 4], 0u64);
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
            let (kept, back): (u64, u64);
            asm!("push rbp", "push rbx", "mov rbp, r13", "mov rbx, 77", "mov r12, rsp", "and rsp, -16", "sub rsp, 32", "call r14", "mov rsp, r12", "mov r15, rbx", "pop rbx", "pop rbp",
                in("r13") frame.as_ptr(), in("r14") at, lateout("r15") kept, in("rcx") out.as_mut_ptr(), in("rdx") theme.as_ptr(), lateout("rax") back, out("r12") _, clobber_abi("win64"));
            assert_eq!((kept, back), (77, out.as_ptr() as u64));
            asm!("mov r12, rsp", "and rsp, -16", "sub rsp, 32", "call r14", "mov rsp, r12",
                in("r14") at.add(second), in("rcx") row.as_ptr(), in("rdx") 1u64, lateout("rax") kind, out("r12") _, clobber_abi("win64"));
            VirtualFree(at as _, 0, MEM_RELEASE);
        }
        (out, kind as u8)
    }

    #[test]
    fn only_logged_messages_change() {
        let _one = ONE.lock();
        let mut m = Marks::default();
        let mut room = vec![0u64; ROOM / 8];
        // Many ids, so that some have to move over.
        let ids: Vec<u64> = (1..4000).map(|i| 1_400_000_000_000_000_000 + (i << 22)).collect();
        for id in &ids {
            let o = m.slot(*id).unwrap();
            room[o / 8] = *id
        }
        assert_eq!((m.slot(ids[5]), m.slot(0)), (None, None));
        let mut style = |s: &str, on: bool| {
            let mut x = Settings { delete_style: s.into(), ..Default::default() };
            x.plugins.message_logger = on;
            room[0] = u64::from_le_bytes(look(&x).try_into().unwrap());
            room.clone()
        };
        let (text, overlay, off) = (style("text", true), style("overlay", true), style("text", false));
        for id in [ids[0], ids[1777], ids[3998]] {
            assert_eq!(run(&text, id), ([TEXT, 2, 3, 4], 1));
            assert_eq!(run(&overlay, id), ([1, OVERLAY, OVERLAY, 0], 3));
            assert_eq!(run(&off, id), ([1, 2, 3, 4], 1));
        }
        for id in [0, 5, ids[0] + 1] {
            assert_eq!((run(&text, id), run(&overlay, id)), (([1, 2, 3, 4], 1), ([1, 2, 3, 4], 1)))
        }
        // The theme's red, unless it has none. Only where text is red, and it stays for what's drawn next.
        const RED: u32 = 0xda3e_44ff;
        for (theme, want) in [([1, 2, RED], RED), ([1, 2, 0], TEXT)] {
            let room = text.clone();
            assert_eq!(themed(&room, ids[0], &theme), ([want, 2, 3, 4], 1));
            assert_eq!(themed(&room, 5, &theme).0, [1, 2, 3, 4]);
            assert_eq!(unsafe { room.as_ptr().read_volatile() } as u32, want);
        }
        assert_eq!((themed(&overlay, ids[0], &[1, 2, RED]), themed(&off, ids[0], &[1, 2, RED])), (([1, OVERLAY, OVERLAY, 0], 3), ([1, 2, 3, 4], 1)));
        // Without its highlight, and with it again. The others stay as they are.
        let mut some = text.clone();
        for id in &ids[1000..2000] {
            let (o, n) = m.change(*id, false).unwrap();
            some[o / 8] = n
        }
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(run(&some, *id).0[0], if (1000..2000).contains(&i) { 1 } else { TEXT })
        }
        let (o, n) = m.change(ids[1500], true).unwrap();
        some[o / 8] = n;
        assert_eq!((run(&some, ids[1500]).0[0], m.change(3, true)), (TEXT, None));
        // A full neighbourhood ends the search too.
        let mut full = vec![7u64; ROOM / 8];
        full[ROLES / 8] = 0;
        assert_eq!(run(&full, 9), ([1, 2, 3, 4], 1));
    }

    // Stand-ins for what draws "(edited)", with its five arguments, and for what gives it a colour.
    core::arch::global_asm!(
        r#"
    .p2align 4
    cc_test_draw:
        mov rax, [rsp+0x28]
        add rax, rcx
        add rax, rdx
        add rax, r8
        add rax, r9
        ret
    cc_test_tint:
        mov eax, edx
        add rax, rcx
        ret
    "#
    );
    extern "C" {
        fn cc_test_draw();
        fn cc_test_tint();
    }

    #[test]
    fn edited_is_red_once() {
        use windows_sys::Win32::System::Memory::*;
        let id = 1_400_000_000_000_000_000u64;
        let mut room = filled(&[id]);
        let x = |s: &str| {
            let mut x = Settings { delete_style: s.into(), ..Default::default() };
            x.plugins.message_logger = true;
            u64::from_le_bytes(look(&x).try_into().unwrap())
        };
        let (mut c, _, slots) = code();
        let (draw, tint) = (cc_test_draw as *const () as u64, cc_test_tint as *const () as u64);
        for (i, v) in [(0, room.as_ptr() as u64), (5, 8), (10, 8), (11, draw), (12, draw), (13, tint), (14, 4)] {
            c[slots + i * 8..][..8].copy_from_slice(&v.to_le_bytes())
        }
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
            let [first, second, small] = small();
            let color = || -> [u64; 2] {
                std::array::from_fn(|_| {
                    let mut out = 0u64;
                    asm!("mov r12, rsp", "and rsp, -16", "sub rsp, 32", "call r14", "mov rsp, r12", in("r14") at.add(small), in("rcx") 1u64 << 40, in("rdx") 0x8081_86ffu64, lateout("rax") out, out("r12") _, clobber_abi("win64"));
                    out - (1 << 40)
                })
            };
            const GREY: u64 = 0x8081_86ff;
            assert_eq!(color(), [GREY; 2]);
            for (style, m, want) in [("text", id, TEXT as u64), ("text", id + 1, GREY), ("overlay", id, GREY), ("text", id, TEXT as u64)] {
                std::ptr::write_volatile(room.as_mut_ptr(), x(style));
                // When it was written.
                let (mut time, mut set) = (GREY as u32, 0u64);
                asm!("mov r14, r15", "mov r12, rsp", "and rsp, -16", "mov r13, r12", "call r14", "mov rsp, r13", in("r15") at.add(cc_logged_time as *const () as usize - cc_logged_colors as *const () as usize), in("rax") &time, in("rdi") m, lateout("r12") set, out("r13") _, lateout("r14") time, clobber_abi("win64"));
                assert_eq!((time as u64, set as u8), (want, 1), "{style}");
                let colors = [0u32, GREY as u32];
                let (mut time, same): (u64, u64);
                asm!("push rsi", "mov rsi, r15", "mov r12, rsp", "and rsp, -16", "call r14", "mov rsp, r12", "pop rsi", in("r15") colors.as_ptr(), in("r14") at.add(cc_logged_time_too as *const () as usize - cc_logged_colors as *const () as usize), in("r13") &m, inout("rax") 77u64 => same, lateout("rdx") time, out("r12") _, out("rcx") _, out("r8") _, out("r9") _, out("r10") _, out("r11") _);
                time &= 0xffff_ffff;
                assert_eq!((time, same), (want, 77), "{style}");
                let message = [0u64, m];
                let frame = [0u64, message.as_ptr() as u64];
                for part in [first, second] {
                    let sum: u64;
                    asm!("push rbp", "mov rbp, r13", "mov r12, rsp", "and rsp, -16", "sub rsp, 48", "mov qword ptr [rsp+0x20], 50000", "call r14", "mov rsp, r12", "pop rbp",
                        in("r13") frame.as_ptr(), in("r14") at.add(part), in("rcx") 1u64, in("rdx") 20u64, in("r8") 300u64, in("r9") 4000u64, lateout("rax") sum, out("r12") _, clobber_abi("win64"));
                    assert_eq!(sum, 54321);
                    // The next one is somebody else's.
                    assert_eq!(color(), [want, GREY], "{style}");
                    assert_eq!(kept(at.add(part), frame.as_ptr() as *mut u64), 0);
                    assert_eq!(color(), [want, GREY]);
                }
            }
            VirtualFree(at as _, 0, MEM_RELEASE);
        }
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let x = find(&pe).unwrap();
        let (b, p) = x.place(pe.base, pe.base + 0x3000_0000).unwrap();
        let slots = code().2;
        assert!(!b[slots + 56..slots + 112].chunks(8).any(|c| c == [0; 8]));
        assert_eq!(p.len(), 12);
        for at in [time(&pe).unwrap(), time_too(&pe).unwrap().0] {
            assert!([0, 1, 5].iter().all(|i| p.iter().any(|p| p.rva == at + i)))
        }
        println!(
            "{:x?} {:x?}",
            b[slots..].chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>(),
            p.iter().map(|p| p.rva).collect::<Vec<_>>()
        );
    }
}
