//! MessageLogger: a message's old versions, and links in deleted messages, in Vencord's colours.
//!
//! A line of small grey text ("-# ") that starts with `MARK` is one of ours. Where Discord asks for the colour of
//! small text, our code gives those lines the size and colour of normal text, a bit fainter. In a message whose text
//! is the red of a deleted one, all small text is red as well, and links and headings are of a darker red.
//!
//! "(edited)" behind an old version is underlined and struck through in what Discord gets (see `EDITED`). Such a piece of one
//! of our lines loses both when it's drawn, and gets the colour and size of Discord's own "(edited)". It's
//! also a link, only for the tooltip that says when: it doesn't look like one, and there's nothing to click.
use crate::{scan::{Patch, Pe}, sidebar::Extension};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;

/// Two spaces without a width.
pub const MARK: &str = "\u{200b}\u{200b}";
/// Goes behind an old version.
pub const EDITED: &str = "__~~(edited)~~__";
/// The shared memory, from 0x10 on, for the "(edited)" that's being drawn: the piece of text it is, its size, and whether what
/// was drawn last is one.
pub const ROOM: usize = 0x1000;

// The slots: the shared memory, two functions of Discord's, then where a piece of text says that it's in a heading, that it's
// muted, that it's a mention, five kinds with a colour of their own (the second, third and fifth are links), underlined, and struck through.
// Then two more functions: what comes after a piece's style, and what frees where a link leads.
// Discord's functions get everything the way they would have without us.
core::arch::global_asm!(r#"
.globl cc_dimmed_small
.globl cc_dimmed_piece
.globl cc_dimmed_size
.globl cc_dimmed_click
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
// Discord can underline all links.
    mov rax, [rip+cc_dimmed_slots+80]
    mov byte ptr [r10+rax], 0
    mov rax, [rip+cc_dimmed_slots]
    movss xmm0, [r9+0x10]
    mulss xmm0, [rip+cc_dimmed_edited]
    movss [rax+0x18], xmm0
    mov [rax+0x10], r10
    mov rax, r9
    call 7f
    movups xmm0, [r9]
    je 4f
    mov rax, [rip+cc_dimmed_slots+32]
    mov byte ptr [r10+rax], 1
    jmp 1f
5:  mov rax, [rip+cc_dimmed_slots]
    and qword ptr [rax+0x10], 0
    mov rax, r9
    call 7f
    jne 1f
// The first of the five that it is, in the order Discord asks for them.
    lea r11, [rip+cc_dimmed_slots+48]
2:  mov rax, [r11]
    cmp byte ptr [r10+rax], 0
    jne 6f
    add r11, 8
    lea rax, [rip+cc_dimmed_slots+88]
    cmp r11, rax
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
6:  lea rax, [rip+cc_dimmed_slots+48]
    cmp r11, rax
    je 1f
    add rax, 24
    cmp r11, rax
    je 1f
3:  movups xmm0, [rip+cc_dimmed_link]
4:  movups [rcx], xmm0
    mov rax, rcx
    ret
1:  jmp [rip+cc_dimmed_slots+16]
// (out, text, piece): what's drawn for a piece, right after its colour. "(edited)" gets its own size.
.p2align 4
cc_dimmed_size:
    mov rax, [rip+cc_dimmed_slots]
    xor r11d, r11d
    mov r10, [rax+0x10]
    mov [rax+0x10], r11
    test r10, r10
    je 1f
    cmp r10, r8
    jne 1f
    inc r11d
    mov r10d, [rax+0x18]
    mov dword ptr [rdx+0x38], 1
    mov [rdx+0x3c], r10d
1:  mov [rax+0x1c], r11d
    jmp [rip+cc_dimmed_slots+104]
// Instead of "cmp byte ptr [rdx], 0", which says whether a link does something. rax: what's drawn for it, which already has its
// tooltip and where the link leads. For an "(edited)" the answer is no, and it leads nowhere.
.p2align 4
cc_dimmed_click:
    mov rcx, [rip+cc_dimmed_slots]
    cmp dword ptr [rcx+0x1c], 1
    je 1f
    cmp byte ptr [rdx], 0
    ret
1:  mov rax, [rax+0x98]
    test rax, rax
    je 2f
    push rbx
    sub rsp, 0x20
    mov rbx, rax
    lea rcx, [rax+0x48]
    call [rip+cc_dimmed_slots+112]
    mov byte ptr [rbx+0x48], 0xff
    add rsp, 0x20
    pop rbx
    xor eax, eax
2:  ret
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
cc_dimmed_edited: .float 0.625
.p2align 3
cc_dimmed_slots: .fill 15, 8, 0
cc_dimmed_end:
"#);
extern "C" { fn cc_dimmed_small(); fn cc_dimmed_piece(); fn cc_dimmed_size(); fn cc_dimmed_click(); static cc_dimmed_slots: u8; static cc_dimmed_end: u8; }

/// The instructions, where the other three parts start and where the slots are.
fn code() -> (Vec<u8>, [usize; 3], usize) {
    unsafe {
        let a = cc_dimmed_small as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_dimmed_end)).to_vec(), [cc_dimmed_piece as *const (), cc_dimmed_size as *const (), cc_dimmed_click as *const ()].map(|p| at(p as _)), at(&raw const cc_dimmed_slots))
    }
}

/// Where "(edited)" gets its size and stops being a link.
#[derive(Default)]
struct Mark { /// The function that comes after a piece's style, and the one that frees where a link leads.
    next: usize, free: usize, /// The calls of the first one.
    calls: Vec<usize>, /// Where it's checked whether a link does something, where that is in the function's own variables, and where what's drawn for the link is.
    checks: Vec<(usize, i32, i32)> }

/// `style`: the function that makes a piece's style.
fn mark(pe: &Pe, style: usize) -> Result<Mark> {
    const WHAT: &str = "size of (edited)";
    let i32_of = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap());
    let to = |at: usize, b: &[u8]| (at + 4).wrapping_add(i32_of(b) as isize as usize);
    // Discord does the same for code in a line: movss xmm0, [style + size]; mulss xmm0, 0.85; lea rdx, [text]; mov [rdx + 0x38], 1; movss [rdx + 0x3c], xmm0
    if pe.code_matches(&Regex::new(r"(?s-u)\xf3\x0f\x10\x47\x10\xf3\x0f\x59\x05....\x48\x8d\x55.\xc7\x42\x38\x01\x00\x00\x00\xf3\x0f\x11\x42\x3c")?)?.is_empty() { bail!("{WHAT}: no text with a size of its own") }
    // A link gets where it leads and a tooltip, then: mov r8d, 0xa8; lea [reg], [text]; mov rcx, [reg]; mov rdx, ..; call memcpy; cmp byte [does something], 0; je
    let link = Regex::new(r"(?s-u)\xe8(....)\x90?\x48\x8b\x85....\x48\x89\x85....\x0f\x10\x85....\x0f\x29\x85....\xc6\x85....\x00.{9}\xe8....\x90?\x41\xb8\xa8\x00\x00\x00(?:\x4c\x8d\xb5|\x48\x8d\x9d)(....).{6}\xe8....\x90?(\x80\xbd(....)\x00\x0f\x84(....))")?;
    // Where it leads isn't kept if it's no address: mov rcx, [rax + 0x98]; test rcx, rcx; je; add rcx, 0x48; mov [..], rcx; call free; mov rax, [..]; mov byte [rax], 0xff
    let no = Regex::new(r"(?s-u)\x48\x8b\x88\x98\x00\x00\x00\x48\x85\xc9\x74.\x48\x83\xc1\x48\x48\x89\x4d.\xe8(....)\x90?\x48\x8b\x45.\xc6\x00\xff")?;
    let (mut m, mut all) = (Mark::default(), vec![]);
    for call in pe.callers(style)? {
        let (from, end) = pe.function_range(call)?;
        let f = pe.bytes(from, end - from).context("code")?;
        // lea rdx, [piece]; ..; call style; ..; lea r8, [piece]; call
        let Some(p) = f[..call - from].windows(7).rev().find(|w| w[..3] == [0x48, 0x8d, 0x95]) else { bail!("{WHAT}: no piece") };
        let after: Vec<_> = f.windows(12).enumerate().filter(|(_, w)| w[..3] == [0x4c, 0x8d, 0x85] && w[3..7] == p[3..7] && w[7] == 0xe8).map(|(i, w)| (from + i + 7, to(from + i + 8, &w[8..]))).collect();
        let Some(next) = after.first().map(|a| a.1).filter(|n| after.iter().all(|a| a.1 == *n)) else { bail!("{WHAT}: a different way to draw a piece") };
        all.push((from, f, next, after));
    }
    // One of them has its own copy of that function, and never draws a message.
    m.next = all.iter().map(|a| a.2).max_by_key(|n| all.iter().filter(|a| a.2 == *n).count()).with_context(|| format!("{WHAT}: no pieces"))?;
    for (from, f, _, after) in all.into_iter().filter(|a| a.2 == m.next) {
        m.calls.extend(after.iter().map(|a| a.0));
        let mut links = link.captures_iter(f);
        let (Some(c), None) = (links.next(), links.next()) else { bail!("{WHAT}: a different link") };
        let leads = to(from + c.get(1).unwrap().start(), &c[1]);
        let (from2, end2) = pe.function_range(leads)?;
        let free = no.captures(pe.bytes(from2, end2 - from2).context("code")?).with_context(|| format!("{WHAT}: a different end of a link"))?;
        let free = to(from2 + free.get(1).unwrap().start(), &free[1]);
        if m.free != 0 && m.free != free { bail!("{WHAT}: links end in different ways") }
        m.free = free;
        // Without the first thing it does there's a second one, checked for in the same way.
        let (first, text) = (c.get(3).unwrap(), i32_of(&c[2]));
        let second = to(from + c.get(5).unwrap().start(), &c[5]);
        let b = pe.bytes(second, 9).context("code")?;
        if b[..2] != [0x80, 0xbd] || b[6..] != [0, 0x0f, 0x84] { bail!("{WHAT}: a link does something else") }
        m.checks.extend([(from + first.start(), i32_of(&c[4]), text), (second, i32_of(&b[2..6]), text)]);
    }
    if m.checks.len() > 24 { bail!("{WHAT}: {} links", m.checks.len()) }
    Ok(m)
}

pub fn find(pe: &Pe) -> Result<Extension> { look(pe, false) }
/// The same, but it has to find also what makes "(edited)" small.
pub fn find_all(pe: &Pe) -> Result<Extension> { look(pe, true) }

fn look(pe: &Pe, all: bool) -> Result<Extension> {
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
    // How a piece is drawn comes after its colour, for the same copy of it: cmp byte [r14 + underlined], 0; jne; cmp byte [r14 + link], 1; jne; mov r13b, [underline links];
    // jmp; xor r13d, r13d; then mov al, [r14 + italic]; mov [..], al; the same for struck through and code.
    let looks: Vec<(usize, u8, u8, u8)> = pe.code_matches(&Regex::new(r"(?s-u)\x41\x80\x7e.\x00\x75.\x41\x80\x7e.\x01\x75.\x45\x8a\xaf....\xeb.\x45\x31\xed\x41\x8a\x46.\x88\x44\x24.\x41\x8a\x46.\x88\x44\x24.\x41\x8a\x46.\x88\x44\x24")?)?.into_iter()
        .filter(|at| pe.function_range(*at).is_ok_and(|(a, z)| pieces.iter().any(|c| (a..z).contains(c)))).filter_map(|at| { let b = pe.bytes(at, 50)?; Some((at, b[3], b[10], b[37])) }).collect();
    let [(drawn, under, link, struck)] = looks[..] else { bail!("{WHAT}: {} ways to draw a piece", looks.len()) };
    if link != own[5][0] { bail!("{WHAT}: a different way to draw a piece") }
    let b = |i: usize| -> Result<u8> { Ok(pe.bytes(at + i, 1).context("code")?[0]) };
    let numbers = [b(3)?, b(21)?, mention, own[1][0], own[2][0], own[3][0], own[4][0], own[5][0], under, struck];

    let (mut code, [piece, size, click], slots) = code();
    for (i, n) in numbers.into_iter().enumerate() { code[slots + 24 + i * 8] = n }
    if pieces.is_empty() || pieces.len() > 12 { bail!("{WHAT}: {} uses of a colour", pieces.len()) }
    for c in pieces { calls.push((patch(c)?, piece)) }
    let mut functions = vec![(slots + 8, color), (slots + 16, from)];
    let m = match mark(pe, pe.function_start(drawn)?) { Ok(m) => m, Err(e) if all => return Err(e), Err(_) => Mark::default() };
    let mut checks = vec![];
    if !m.calls.is_empty() {
        functions.extend([(slots + 104, m.next), (slots + 112, m.free)]);
        for c in m.calls { calls.push((patch(c)?, size)) }
        // Each check has its own: lea rax, [rbp + text]; lea rdx, [rbp + does something]; jmp click
        for (at, does, text) in m.checks {
            let own = code.len();
            code.extend([0x48, 0x8d, 0x85].into_iter().chain(text.to_le_bytes()).chain([0x48, 0x8d, 0x95]).chain(does.to_le_bytes()).chain([0xe9]));
            code.extend((click as i32 - (code.len() + 4) as i32).to_le_bytes());
            checks.push((at, own));
        }
    }
    let mut x = Extension::hooks(code, slots, functions, calls);
    for (at, own) in checks { x.instead_of(pe, at, 7, own)? }
    Ok(x)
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
    // Frees where a link leads: says that it did, and that the stack is right.
    core::arch::global_asm!(r#"
    cc_dimmed_test_free:
        test rsp, 7
        jnz 1f
        lea rax, [rsp+8]
        test rax, 15
        jnz 1f
        inc byte ptr [rcx+1]
    1:  xor ecx, ecx
        xor edx, edx
        mov r8, -1
        mov r9, -1
        mov r10, -1
        mov r11, -1
        ret
    "#);
    extern "C" { fn cc_dimmed_test(); fn cc_dimmed_test_free(); }

    const RED: [f32; 4] = [0., 0.849_246_2, 0.609_803_9, 1.];
    const WHITE: [f32; 4] = [0.66, 0.05, 0.87, 1.];

    #[test]
    fn old_versions_and_links() {
        use windows_sys::Win32::System::Memory::*;
        let (mut c, [piece, size, click], slots) = code();
        let test = cc_dimmed_test as *const () as u64;
        let free = cc_dimmed_test_free as *const () as u64;
        let shared = [0f32; 8];
        for (i, v) in [shared.as_ptr() as u64, test, test, 0x4e, 0x4c, 0x28, 0x57, 0x54, 0x55, 0x53, 0x4a, 0x47, 0x48, test, free].into_iter().enumerate() { c[slots + i * 8..][..8].copy_from_slice(&v.to_le_bytes()) }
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
            for red in [RED, faint] {
                for f in [&[0x4e][..], &[0x4a], &[0x54], &[0x55], &[0x4a, 0x47, 0x4c], &[0x54, 0x53]] { assert_eq!(colored(f, -1, red), link, "{f:x?}") }
                assert_eq!(colored(&[0x4c], -1, red), red);
            }
            for (flags, mention, color) in [(&[0x4e][..], -1, WHITE), (&[0x4c], -1, WHITE), (&[], -1, RED), (&[0x4e], 3, RED), (&[0x4e, 0x57], -1, RED), (&[0x4a, 0x57], -1, RED), (&[0x4a, 0x53], -1, RED), (&[0x4c, 0x53], -1, RED), (&[0x49], -1, RED), (&[0x4a], -1, WHITE), (&[0x46, 0x47, 0x48], -1, RED)] {
                assert_eq!(colored(flags, mention, color), grey, "{flags:x?}");
            }
            // "(edited)" in one of our lines: Discord's colour for muted text, or red in a deleted message, neither underlined nor struck through, and no link. The rest of the line stays.
            let line = [0.66, 0.05, 0.87, ours(0.8)];
            let edited = |flags: [u8; 8], color: [f32; 4]| -> ([f32; 4], [u8; 8]) {
                let mut p = [0u8; 0x60];
                p[0x28..0x2c].copy_from_slice(&(-1i32).to_le_bytes());
                p[0x46..0x4e].copy_from_slice(&flags);
                let mut out = [9f32; 4];
                let f: extern "win64" fn(*mut f32, usize, usize, *const f32, *mut u8) -> *mut f32 = std::mem::transmute(at.add(piece));
                assert_eq!(f(out.as_mut_ptr(), 7, 8, color.as_ptr(), p.as_mut_ptr()), out.as_mut_ptr());
                (std::ptr::read_volatile(&out), std::ptr::read_volatile(p.as_ptr().add(0x46) as *const [u8; 8]))
            };
            let red = [RED[0], RED[1], RED[2], ours(0.8)];
            for link in [0, 1] { assert_eq!((edited([0, 1, 1, 0, link, 0, 0, 0], line), edited([1, 1, 1, 0, link, 0, 0, 0], red)), ((grey, [0, 0, 0, 0, 0, 0, 1, 0]), (red, [1, 0, 0, 0, 0, 0, 0, 0]))) }
            for (flags, color) in [([0, 1, 0, 0, 1, 0, 0, 0], line), ([1, 0, 1, 0, 0, 0, 0, 0], line), ([0, 1, 1, 0, 1, 0, 0, 0], WHITE)] { assert_eq!(edited(flags, color), (grey, flags)) }
            // What's drawn for it has a size of its own, unlike what's drawn for anything else, and as a link it does nothing.
            let next: extern "win64" fn(*mut f32, *mut u32, *const u8) -> *mut f32 = std::mem::transmute(at.add(size));
            let sized = |p: *const u8| -> [u32; 2] {
                let (mut out, mut text) = ([9f32; 4], [0u32; 42]);
                assert_eq!(next(out.as_mut_ptr(), text.as_mut_ptr(), p), out.as_mut_ptr());
                assert!(text.iter().enumerate().all(|(i, x)| *x == 0 || i == 14 || i == 15));
                [std::ptr::read_volatile(&text[14]), std::ptr::read_volatile(&text[15])]
            };
            // Whether it does something, and where it leads afterwards. The first byte of `does` says what Discord thinks.
            let does = |does: u8, link: bool| -> (bool, [u8; 2]) {
                let mut more = [0u8; 0x270];
                more[0x48] = 7;
                let mut text = [0u64; 21];
                if link { text[19] = more.as_mut_ptr() as u64 }
                let (yes, same): (u8, u64);
                asm!("push rbx", "mov rbx, 77", "mov r15, rsp", "and rsp, -16", "call r14", "setne r12b", "mov rsp, r15", "mov r15, rbx", "pop rbx",
                    in("r14") at.add(click), inout("rax") text.as_ptr() => _, inout("rdx") &does as *const u8 => _, inout("r12b") 0u8 => yes, out("r15") same, out("rcx") _, out("r8") _, out("r9") _, out("r10") _, out("r11") _);
                assert_eq!(same, 77);
                (yes == 1, [std::ptr::read_volatile(&more[0x48]), std::ptr::read_volatile(&more[0x49])])
            };
            let style = [0.66, 0.05, 0.87, ours(0.8), 16., 22.];
            let color: extern "win64" fn(*mut f32, usize, usize, *const f32, *mut u8) -> *mut f32 = std::mem::transmute(at.add(piece));
            let mut piece = [0u8; 0x60];
            (piece[0x47], piece[0x48], piece[0x4a]) = (1, 1, 1);
            piece[0x28..0x2c].copy_from_slice(&(-1i32).to_le_bytes());
            let other = piece;
            for _ in 0..2 {
                (piece[0x47], piece[0x48]) = (1, 1);
                color([9f32; 4].as_mut_ptr(), 7, 8, style.as_ptr(), piece.as_mut_ptr());
                assert_eq!(sized(piece.as_ptr()), [1, 10f32.to_bits()]);
                // Asked twice, once for each thing a link may do.
                assert_eq!((does(1, true), does(1, true), does(1, false)), ((false, [0xff, 1]), (false, [0xff, 1]), (false, [7, 0])));
                assert_eq!(sized(piece.as_ptr()), [0, 0]);
                assert_eq!((does(1, true), does(0, true)), ((true, [7, 0]), (false, [7, 0])));
            }
            // Another piece came next.
            (piece[0x47], piece[0x48]) = (1, 1);
            color([9f32; 4].as_mut_ptr(), 7, 8, style.as_ptr(), piece.as_mut_ptr());
            assert_eq!((sized(other.as_ptr()), does(1, true).0, sized(piece.as_ptr())), ([0, 0], true, [0, 0]));
            // Another red isn't ours.
            assert_eq!(colored(&[0x4a], -1, [0., 0.9, 0.5, 1.]), grey);
            VirtualFree(at as _, 0, MEM_RELEASE);
        }
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let (b, p) = find_all(&pe).unwrap().place(pe.base, pe.base + 0x3000_0000).unwrap();
        println!("{:x?} {:x?}", b[code().2..].chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>(), p.iter().map(|p| p.rva).collect::<Vec<_>>());
        // Seven kinds of lines and four uses of a piece's colour; ten functions draw pieces, with two calls each, and in each are two checks of a link, changed in four parts.
        assert_eq!(p.len(), 7 + 4 + 10 * 2 + 10 * 2 * 4);
    }
}
