//! MessageLogger: pictures, emoji and stickers in deleted messages are grey until you point at them, like Vencord's.
//!
//! Discord makes what's in a message first and draws it later. When it has made a deleted one, our code puts itself
//! in front of the function that draws it, so that it's known while that runs. Every picture drawn then gets the
//! grey look that Discord's own pictures can have, unless the mouse is on it. Round ones are faces, and stay as they are.
//! In between, a picture is drawn twice for 150 ms: grey, and over that in its colours, less and less see-through.
//!
//! An attachment that was taken out of a message that's still there gets the same: when Discord makes the tile for one,
//! it turns its address into a picture, and in that address is its id.
use crate::{
    logged,
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::collections::HashMap;

/// The same ids in shared memory as in logged.rs, and before them its look: nothing is grey while that's 0.
/// Then how many deleted messages are being drawn inside each other (0x10), what draws one (0x40), and a copy of the
/// table with the functions of what's in a message (0x80). The same for a tile: whether the one being made is of a deleted
/// attachment (0x48), the table it's a copy of (0x50), what draws it (0x58), and the copy (0xc0). From 0x400 on, 64 pictures:
/// which one it is, since when it changes, how grey it was then (0 to 1), and whether it's getting grey.
pub const ROOM: usize = logged::ROOM;

// The slots: the shared memory, two functions of Discord's, then where the row is in what the first gets, where the id
// is in the row, and where the mouse is in the window. Then what turns an address into a picture, and what makes a tile.
// Last, what has the window drawn again (0: nothing fades), where in it is how see-through things are, and where the parts of it are that
// are being drawn.
core::arch::global_asm!(
    r#"
.globl cc_grey_made
.globl cc_grey_drawn
.globl cc_grey_picture
.globl cc_grey_address
.globl cc_grey_tile
.globl cc_grey_slots
.globl cc_grey_end
// (out, .., parts of a message): out is where it is, what it is, and the table.
.p2align 4
cc_grey_made:
    push rbx
    push rsi
    sub rsp, 0x28
    mov rsi, rcx
    mov rax, [rip+cc_grey_slots+24]
    mov rbx, [r8+rax]
    mov rax, [rip+cc_grey_slots+32]
    mov rbx, [rbx+rax]
    call [rip+cc_grey_slots+8]
    test rbx, rbx
    je 4f
    mov r9, [rip+cc_grey_slots]
    movabs rdx, 0x9E3779B97F4A7C15
    imul rdx, rbx
    shr rdx, 50
    mov r8d, 64
1:  mov r10, [r9+rdx*8+0x1000]
    test r10, r10
    je 4f
    cmp r10, rbx
    je 2f
    inc edx
    and edx, 0x3fff
    dec r8d
    jne 1b
    jmp 4f
2:  mov r8, [rsi+16]
    lea r11, [r9+0x80]
    cmp r8, r11
    je 4f
    mov rdx, [r8+0x30]
    mov [r9+0x40], rdx
    mov ecx, 7
3:  mov rdx, [r8+rcx*8]
    mov [r11+rcx*8], rdx
    dec ecx
    jns 3b
    lea rdx, [rip+cc_grey_drawn]
    mov [r11+0x30], rdx
    mov [rsi+16], r11
4:  add rsp, 0x28
    pop rsi
    pop rbx
    ret
.p2align 4
cc_grey_drawn:
    push rbx
    sub rsp, 0x20
    mov rbx, [rip+cc_grey_slots]
    cmp qword ptr [rbx], 0
    je 5f
    inc qword ptr [rbx+16]
    call [rbx+0x40]
    dec qword ptr [rbx+16]
    jmp 6f
5:  call [rbx+0x40]
6:  add rsp, 0x20
    pop rbx
    ret
// (window, where it may be, where it is, its corners, picture, which of its pictures, grey)
.p2align 4
cc_grey_picture:
    mov rax, [rip+cc_grey_slots]
    cmp qword ptr [rax+16], 0
    je 9f
    cmp byte ptr [rsp+0x38], 0
    jne 9f
// Round: twice the corner is the width.
    movss xmm0, [r9]
    addss xmm0, xmm0
    comiss xmm0, [r8+8]
    jae 9f
    mov rax, [rip+cc_grey_slots+40]
    movss xmm4, [rcx+rax]
    movss xmm5, [rcx+rax+4]
    mov rax, rdx
7:  movss xmm0, [rax]
    comiss xmm4, xmm0
    jb 8f
    addss xmm0, [rax+8]
    comiss xmm4, xmm0
    jae 8f
    movss xmm0, [rax+4]
    comiss xmm5, xmm0
    jb 8f
    addss xmm0, [rax+12]
    comiss xmm5, xmm0
    jae 8f
    cmp rax, r8
    je 2f
    mov rax, r8
    jmp 7b
8:  mov byte ptr [rsp+0x38], 1
2:  cmp qword ptr [rip+cc_grey_slots+64], 0
    jne 3f
9:  jmp [rip+cc_grey_slots+16]
// Which picture, by its address and where it is. One that's new, or was somewhere else, looks right at once.
3:  movzx r10d, byte ptr [rsp+0x38]
    mov [rsp+0x38], r10
    mov r10, [rsp+0x28]
    ror r10, 23
    xor r10, [r8]
    movabs r11, 0x9E3779B97F4A7C15
    imul r11, r10
    shr r11, 58
    shl r11, 5
    mov rax, [rip+cc_grey_slots]
    lea rax, [rax+r11+0x400]
// Windows counts the time here, in steps of 100 ns.
    mov r11, qword ptr [0x7ffe0008]
    cmp [rax], r10
    je 4f
    mov [rax], r10
    mov r10d, [rsp+0x38]
    cvtsi2ss xmm0, r10d
    jmp 5f
// How grey it is by now.
4:  mov r10, r11
    sub r10, [rax+8]
    cvtsi2ss xmm1, r10
    mulss xmm1, [rip+cc_grey_pace]
    movss xmm0, [rax+16]
    cmp dword ptr [rax+20], 0
    jne 1f
    subss xmm0, xmm1
    xorps xmm1, xmm1
    maxss xmm0, xmm1
    jmp 2f
1:  addss xmm0, xmm1
    minss xmm0, [rip+cc_grey_one]
2:  mov r10d, [rsp+0x38]
    cmp [rax+20], r10d
    je 6f
5:  mov [rax+8], r11
    movss [rax+16], xmm0
    mov [rax+20], r10d
6:  cvtsi2ss xmm1, r10d
    comiss xmm0, xmm1
    je 9b
// 1 - (3 - 2x)x²: slow at both ends.
    movss xmm1, [rip+cc_grey_three]
    subss xmm1, xmm0
    subss xmm1, xmm0
    mulss xmm1, xmm0
    mulss xmm1, xmm0
    movss xmm0, [rip+cc_grey_one]
    subss xmm0, xmm1
    push rbx
    push rsi
    push rdi
    push r14
    push r15
    sub rsp, 0x50
    movss [rsp+0x40], xmm0
    mov rbx, rcx
    mov rsi, rdx
    mov rdi, r8
    mov r14, r9
// Drawing gives the picture back, so it's needed once more.
    mov rax, [rsp+0xa0]
    lock inc qword ptr [rax]
    mov [rsp+0x20], rax
    mov rax, [rsp+0xa8]
    mov [rsp+0x28], rax
    mov qword ptr [rsp+0x30], 1
    call [rip+cc_grey_slots+16]
    mov rax, [rip+cc_grey_slots+72]
    movss xmm0, [rbx+rax]
    movss [rsp+0x44], xmm0
    mulss xmm0, [rsp+0x40]
    movss [rbx+rax], xmm0
    mov rcx, rbx
    mov rdx, rsi
    mov r8, rdi
    mov r9, r14
    mov rax, [rsp+0xa0]
    mov [rsp+0x20], rax
    mov rax, [rsp+0xa8]
    mov [rsp+0x28], rax
    mov qword ptr [rsp+0x30], 0
    call [rip+cc_grey_slots+16]
    mov r15, rax
    mov rax, [rip+cc_grey_slots+72]
    movss xmm0, [rsp+0x44]
    movss [rbx+rax], xmm0
    mov r8, [rip+cc_grey_slots+80]
    mov rax, [rbx+r8+8]
    test rax, rax
    je 7f
    mov r8, [rbx+r8]
    mov edx, [r8+rax*8-8]
    mov r8d, [r8+rax*8-4]
    mov rcx, rbx
    call [rip+cc_grey_slots+64]
7:  mov rax, r15
    add rsp, 0x50
    pop r15
    pop r14
    pop rdi
    pop rsi
    pop rbx
    ret
// (out, address, its length, ..): passed on as it is, after a look at the number behind "attachments/<channel>/".
.p2align 4
cc_grey_address:
    push rbx
    push rsi
    push r9
    mov r11, [rip+cc_grey_slots]
    mov qword ptr [r11+0x48], 0
    test rdx, rdx
    je 6f
    cmp r8, 64
    jb 6f
    cmp r8, 4096
    ja 6f
    movabs rax, 0x656d686361747461
    lea r10, [r8-32]
    xor ebx, ebx
1:  cmp [rdx+rbx], rax
    je 2f
    inc rbx
    cmp rbx, r10
    jb 1b
    jmp 6f
2:  add rbx, 12
3:  cmp rbx, r8
    jae 6f
    movzx eax, byte ptr [rdx+rbx]
    inc rbx
    cmp al, 0x2f
    jne 3b
    xor esi, esi
4:  cmp rbx, r8
    jae 6f
    movzx eax, byte ptr [rdx+rbx]
    inc rbx
    sub eax, 0x30
    cmp eax, 9
    ja 5f
    lea rsi, [rsi+rsi*4]
    lea rsi, [rax+rsi*2]
    jmp 4b
5:  test rsi, rsi
    je 6f
    movabs rax, 0x9E3779B97F4A7C15
    imul rax, rsi
    shr rax, 50
    mov r10d, 64
7:  mov r9, [r11+rax*8+0x1000]
    test r9, r9
    je 6f
    cmp r9, rsi
    je 8f
    inc eax
    and eax, 0x3fff
    dec r10d
    jne 7b
    jmp 6f
8:  mov qword ptr [r11+0x48], 1
6:  pop r9
    pop rsi
    pop rbx
    jmp [rip+cc_grey_slots+48]
// (out, tile): out as for a message.
.p2align 4
cc_grey_tile:
    push rbx
    sub rsp, 0x20
    mov rbx, rcx
    call [rip+cc_grey_slots+56]
    mov r9, [rip+cc_grey_slots]
    cmp qword ptr [r9+0x48], 0
    je 3f
    mov qword ptr [r9+0x48], 0
    mov r8, [rbx+16]
    lea r11, [r9+0xc0]
    cmp r8, [r9+0x50]
    je 2f
    mov rdx, [r8+0x30]
    mov [r9+0x58], rdx
    mov ecx, 7
1:  mov rdx, [r8+rcx*8]
    mov [r11+rcx*8], rdx
    dec ecx
    jns 1b
    lea rdx, [rip+cc_grey_tile_drawn]
    mov [r11+0x30], rdx
    mov [r9+0x50], r8
2:  mov [rbx+16], r11
3:  mov rax, rbx
    add rsp, 0x20
    pop rbx
    ret
.p2align 4
cc_grey_tile_drawn:
    push rbx
    sub rsp, 0x20
    mov rbx, [rip+cc_grey_slots]
    inc qword ptr [rbx+16]
    call [rbx+0x58]
    dec qword ptr [rbx+16]
    add rsp, 0x20
    pop rbx
    ret
.p2align 3
cc_grey_slots: .fill 11, 8, 0
cc_grey_pace: .float 6.6666667e-7
cc_grey_one: .float 1.0
cc_grey_three: .float 3.0
cc_grey_end:
"#
);
extern "C" {
    fn cc_grey_made();
    fn cc_grey_picture();
    fn cc_grey_address();
    fn cc_grey_tile();
    static cc_grey_slots: u8;
    static cc_grey_end: u8;
}

/// The instructions, where the parts for pictures, addresses and tiles start, and where the slots are.
fn code() -> (Vec<u8>, [usize; 3], usize) {
    unsafe {
        let a = cc_grey_made as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (
            std::slice::from_raw_parts(a, at(&raw const cc_grey_end)).to_vec(),
            [cc_grey_picture as *const (), cc_grey_address as *const (), cc_grey_tile as *const ()].map(|p| at(p as _)),
            at(&raw const cc_grey_slots),
        )
    }
}

pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "grey pictures";
    let number = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
    let to = |at: usize| -> Result<usize> { Ok((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4).context("code")?.try_into()?) as isize as usize)) };
    let body = |f: usize| -> Result<(usize, &[u8])> {
        let (a, z) = pe.function_range(f)?;
        Ok((a, pe.bytes(a, z - a).context("code")?))
    };
    let patch =
        |call: usize| -> Result<Patch> { Ok(Patch { what: WHAT.into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("code")?.into(), new: vec![] }) };
    let one = |mut v: Vec<usize>, what: &str| -> Result<usize> {
        v.sort_unstable();
        v.dedup();
        let [x] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
        Ok(x)
    };

    // What makes a message is called by a function that gives it its parts, and that by one that wraps what comes out.
    let row = logged::row(pe)?;
    let (gives, d) = body(one(pe.callers(pe.function_start(row.site)?)?, "ways to make a message")?)?;
    // mov rdx, [rbx + row]; mov r8, [rbx + row + 8]
    let c = Regex::new(r"(?s-u)\x48\x8b\x93(....)\x4c\x8b\x83(....)")?.captures(d).with_context(|| format!("{WHAT}: no row"))?;
    let part = number(&c[1]);
    if number(&c[2]) != part + 8 || part > 0x400 {
        bail!("{WHAT}: a different kind of parts")
    }
    let (made, d) = body(one(pe.callers(gives)?, "ways to give a message its parts")?)?;
    // mov r14, r8; .. mov rdx, r14: they come in r8 and are handed on as they are.
    if !d.windows(3).any(|w| w == [0x4d, 0x89, 0xc6]) || !d.windows(3).any(|w| w == [0x4c, 0x89, 0xf2]) {
        bail!("{WHAT}: a different way to give a message its parts")
    }
    let makers = pe.callers(made)?;
    if makers.is_empty() || makers.len() > 4 {
        bail!("{WHAT}: {} makers of messages", makers.len())
    }
    // Each has the row in its rdx: mov [rdi + row], rdx
    for m in &makers {
        if memchr::memmem::find(body(*m)?.1, &[&[0x48, 0x89, 0x97][..], &c[1]].concat()).is_none() {
            bail!("{WHAT}: a different maker of messages")
        }
    }

    // What it's wrapped in: the last call but those for errors, and in there: lea rax, [table]; mov [rsi + 16], rax; mov [rsi + 24], 0
    let table = Regex::new(r"(?s-u)\x48\x8d\x05(....)\x48\x89\x46\x10\x48\xc7\x46\x18\x00\x00\x00\x00")?;
    let mut tables = vec![];
    // mov rcx, rsi; mov rdx, [rbp + ..]; call
    for m in Regex::new(r"(?s-u)\x48\x89\xf1\x48\x8b\x95....\xe8")?.find_iter(d) {
        let (w, d) = body(to(made + m.end())?)?;
        for c in memchr::memchr_iter(0xe8, d) {
            let Ok((f, d)) = to(w + c + 1).and_then(body) else { continue };
            for c in table.captures_iter(d) {
                tables.push(to(f + c.get(1).unwrap().start())?)
            }
        }
    }
    let table = one(tables, "kinds of messages")?;
    let q = |i: usize| pe.u64_at(table + i * 8).unwrap_or(0);
    // How to drop it, its size and alignment, then five functions, the fourth draws it.
    if q(1) > 0x1000 || q(2) != 8 {
        bail!("{WHAT}: a different kind of message")
    }
    for i in [0, 3, 4, 5, 6, 7] {
        if !pe.is_code(q(i).wrapping_sub(pe.base))? {
            bail!("{WHAT}: a different kind of message")
        }
    }
    // The parts of an element are drawn with it: mov rcx, [r14 + 8]; mov rax, [r14 + 16]; mov rax, [rax + 0x30]; mov rdx, rdi; mov r8, rbx; call
    let divs = pe.users_of_file("elements\\div.rs")?;
    let mut draws = vec![];
    for at in pe.code_matches(&Regex::new(r"(?s-u)\x49\x8b\x4e\x08\x49\x8b\x46\x10\x48\x8b\x40\x30\x48\x89\xfa\x49\x89\xd8\xff\x15")?)? {
        let f = pe.function_start(at)?;
        if divs.contains(&f) {
            draws.push(f)
        }
    }
    if draws.is_empty() {
        bail!("{WHAT}: a different way to draw")
    }

    // Pictures in messages say whether they're grey: movzx ecx, [r10 + ..]; lea ..; mov [rsp + 0x30], cl; mov [rsp + 0x28], rax; mov [rsp + 0x20], r8;
    // lea rdx, ..; lea r8, ..; lea r9, ..; mov rcx, rsi; call
    let re = Regex::new(r"(?s-u)\x41\x0f\xb6\x8a....(?:.{0,12}?)\x88\x4c\x24\x30\x48\x89\x44\x24\x28\x4c\x89\x44\x24\x20.{8,24}?\x48\x89\xf1\xe8(....)")?;
    let (s, d) = pe.section(".text")?;
    let v: Vec<usize> = re.captures_iter(d).filter_map(|c| to(s.rva + c.get(1).unwrap().start()).ok()).collect();
    if v.len() < 2 {
        bail!("{WHAT}: found {} pictures", v.len())
    }
    let picture = one(v, "ways to draw a picture")?;
    let (_, d) = body(picture)?;
    // Eight registers are kept, then sub rsp, room; lea rbp, [rsp + frame]: what's grey is behind where it was called from. Used as movzx eax or ecx.
    let c = Regex::new(r"(?s-u)\x55\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x53\x48\x81\xec(....)\x48\x8d\xac\x24(....)")?
        .captures(d)
        .with_context(|| format!("{WHAT}: a different way to draw a picture"))?;
    let grey = ((number(&c[1]) - number(&c[2]) + 8 * 9 + 0x30) as u32).to_le_bytes();
    if ![0x85, 0x8d].iter().any(|r| memchr::memmem::find(d, &[&[0x0f, 0xb6, *r][..], &grey].concat()).is_some()) {
        bail!("{WHAT}: no grey pictures")
    }
    let pictures = pe.callers(picture)?;
    if pictures.len() < 5 || pictures.len() > 40 {
        bail!("{WHAT}: {} places that draw pictures", pictures.len())
    }

    // Where the mouse is: the function for input notes it with each kind of its events: movq xmm0, [r11 + ..]; movq [rdi + mouse], xmm0
    let re = Regex::new(r"(?s-u)\xf3\x41\x0f\x7e\x43.\x66\x0f\xd6\x87(....)")?;
    let (s, d) = pe.section(".text")?;
    let mut n: HashMap<(usize, usize), usize> = HashMap::new();
    for c in re.captures_iter(d) {
        *n.entry((pe.function_start(s.rva + c.get(0).unwrap().start())?, number(&c[1]))).or_default() += 1
    }
    let mouse = one(n.into_iter().filter(|(_, n)| *n >= 4).map(|((_, m), _)| m).collect(), "places for the mouse")?;

    let (mut code, [second, address, tile], slots) = code();
    for (i, n) in [part, row.id, mouse].into_iter().enumerate() {
        code[slots + 24 + i * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes())
    }
    let mut calls = vec![];
    for m in makers {
        calls.push((patch(m)?, 0))
    }
    for p in pictures {
        calls.push((patch(p)?, second))
    }
    let mut functions = vec![(slots + 8, made), (slots + 16, picture)];
    // Without this, they change at once.
    match fades(pe, d, &grey) {
        Ok([again, clear, parts]) => {
            functions.push((slots + 64, again));
            for (i, n) in [clear, parts].into_iter().enumerate() {
                code[slots + 72 + i * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes())
            }
        }
        Err(e) => eprintln!("fading of grey pictures: {e:#}"),
    }
    // Without this, only what's in deleted messages is grey.
    match tiles(pe) {
        Ok(t) => {
            for a in t.addresses {
                calls.push((patch(a)?, address))
            }
            for m in t.makes {
                calls.push((patch(m)?, tile))
            }
            functions.extend([(slots + 48, t.address), (slots + 56, t.make)]);
        }
        Err(e) => eprintln!("grey attachments: {e:#}"),
    }
    Ok(Extension::hooks(code, slots, functions, calls))
}

/// What has the window drawn again, and where in the window is how see-through things are and which of its parts are being drawn.
/// `picture`: the function that draws a picture, `grey`: where it has whether that's grey.
fn fades(pe: &Pe, picture: &[u8], grey: &[u8; 4]) -> Result<[usize; 3]> {
    let number = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
    // Pictures that move ask for it: mov rax, [rcx + parts + 8]; test rax, rax; je; mov r8, [rcx + parts]; mov edx, [r8 + rax * 8 - 8]; mov r8d, [r8 + rax * 8 - 4]; call
    let re = Regex::new(r"(?s-u)\x48\x8b\x81(....)\x48\x85\xc0\x0f\x84....\x4c\x8b\x81(....)\x41\x8b\x54\xc0\xf8\x45\x8b\x44\xc0\xfc\xe8(....)")?;
    let (s, d) = pe.section(".text")?;
    let mut v: Vec<_> = re
        .captures_iter(d)
        .map(|c| ((s.rva + c.get(3).unwrap().end()).wrapping_add(i32::from_le_bytes(c[3].try_into().unwrap()) as isize as usize), number(&c[2]), number(&c[1])))
        .collect();
    v.sort_unstable();
    v.dedup();
    let [(again, parts, count)] = v[..] else { bail!("found {} ways to draw again", v.len()) };
    // movzx eax, [grey]; ..; movss xmm0, [rsi + see-through]; add rsi, ..: both go with the picture
    let grey: String = grey.iter().map(|b| format!(r"\x{b:02x}")).collect();
    let mut v: Vec<usize> =
        Regex::new(&format!(r"(?s-u)\x0f\xb6\x85{grey}.{{0,40}}?\xf3\x0f\x10\x86(....)\x48\x81\xc6"))?.captures_iter(picture).map(|c| number(&c[1])).collect();
    v.dedup();
    let [clear] = v[..] else { bail!("found {} ways to be see-through", v.len()) };
    if count != parts + 8 || parts > 0x8000 || clear > 0x8000 {
        bail!("a different kind of window")
    }
    Ok([again, clear, parts])
}

/// Whether what was found works for attachments, too.
pub fn attachments(x: &Extension) -> bool {
    x.uses(code().2 + 56)
}

/// What makes the tiles of attachments: the function that turns an address into a picture and where it's called, and the same
/// for the one that makes what comes out.
struct Tiles {
    address: usize,
    addresses: Vec<usize>,
    make: usize,
    makes: Vec<usize>,
}
fn tiles(pe: &Pe) -> Result<Tiles> {
    let to = |at: usize| -> Result<usize> { Ok((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4).context("code")?.try_into()?) as isize as usize)) };
    let body = |f: usize| -> Result<(usize, &[u8])> {
        let (a, z) = pe.function_range(f)?;
        Ok((a, pe.bytes(a, z - a).context("code")?))
    };
    let users = pe.users_of_file("row_attachments\\tiles.rs")?;
    // movss [rsp + 20h], xmm7; lea rcx, [rbp + ..]; mov rdx, rax; movaps xmm3, xmm6; call: address and length are in rdx and r8.
    let re = Regex::new(r"(?s-u)\xf3\x0f\x11\x7c\x24\x20\x48\x8d\x8d....(?:\x48\x89\xc2)?\x0f\x28\xde\xe8")?;
    let mut found = vec![];
    for f in &users {
        let (a, d) = body(*f)?;
        for m in re.find_iter(d) {
            found.push((*f, to(a + m.end())?))
        }
    }
    let Some((_, address)) = found.first().copied() else { bail!("no addresses") };
    if found.len() < 2 || found.iter().any(|f| f.1 != address) {
        bail!("{} places with addresses", found.len())
    }
    // Those that use it, or have it used by one that they call.
    let mut tiles: Vec<usize> = found.iter().map(|f| f.0).collect();
    let mut addresses = vec![];
    for c in pe.callers(address)? {
        let f = pe.function_start(c)?;
        if users.contains(&f) {
            addresses.push(c);
            continue;
        }
        let up: Vec<usize> = pe.callers(f)?.into_iter().map(|c| pe.function_start(c)).collect::<Result<_>>()?;
        if !up.is_empty() && up.iter().all(|u| users.contains(u)) {
            addresses.push(c);
            tiles.extend(up)
        }
    }
    tiles.sort_unstable();
    tiles.dedup();
    // The last thing they do is to make what comes out of them: mov rcx, <out>; call; nop; mov rax, <out>
    let last = Regex::new(r"(?s-u)(?:\x48\x89.|\x48\x8b\x8d....)\xe8(....)\x90?(?:\x48\x89[\xd8\xf0\xf8]|\x48\x8b\x85....)\x0f\x28\xb5")?;
    let mut make = None;
    for t in &tiles {
        let (a, d) = body(*t)?;
        for c in last.captures_iter(d) {
            let f = to(a + c.get(1).unwrap().start())?;
            if *make.get_or_insert(f) != f {
                bail!("different kinds of tiles")
            }
        }
    }
    let make = make.context("no tiles")?;
    let all = pe.callers(make)?;
    let mut makes = vec![];
    for t in tiles {
        let (a, d) = body(t)?;
        let l: Vec<usize> = all.iter().copied().filter(|c| (a..a + d.len()).contains(c)).collect();
        let [at] = l[..] else { bail!("{} ends of a tile", l.len()) };
        makes.push(at);
    }
    // It may be only a jump to it. The table goes where one for a message goes.
    let real = if pe.bytes(make, 1) == Some(&[0xe9]) { to(make + 1)? } else { make };
    let d = body(real)?.1;
    if !Regex::new(r"(?s-u)\x48\x8d\x05....\x48\x89[\x41\x43\x46\x47]\x10\x48\xc7[\x41\x43\x46\x47]\x18\x00\x00\x00\x00")?.is_match(d) {
        bail!("a different kind of tile")
    }
    Ok(Tiles { address, addresses, make, makes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TABLE: [usize; 8] = [100, 0x68, 8, 103, 104, 105, 0, 107];
    static DRAWN: Mutex<Vec<(u64, u64, u64)>> = Mutex::new(vec![]);
    static ROOM_AT: Mutex<usize> = Mutex::new(0);
    // Stand-ins: what makes a message leaves its parts empty, and drawing it says whether it's known to be deleted.
    extern "win64" fn made(out: *mut u64, b: u8, parts: *mut u64) -> *mut u64 {
        unsafe {
            *parts.add(2) = 0;
            for (i, v) in [1, 2, *TABLE_AT.lock().unwrap() as u64, b as u64].into_iter().enumerate() {
                *out.add(i) = v
            }
        }
        out
    }
    extern "win64" fn draw(a: u64, window: u64, _: u64) {
        let deep = unsafe { std::ptr::read_volatile((*ROOM_AT.lock().unwrap() + 16) as *const u64) };
        DRAWN.lock().unwrap().push((a, window, deep))
    }
    extern "win64" fn picture(w: *const f32, a: *const f32, b: *const f32, c: *const f32, p: u64, n: u64, grey: u8) -> u64 {
        unsafe { assert_eq!((*w, *a, *b, *c.add(3)), (7., 10., 0., *c)) }
        p * 100 + n * 10 + grey as u64
    }
    extern "win64" fn asked(a: u64, _: *const u8, n: u64, d: u64) -> u64 {
        a + n + d
    }
    extern "win64" fn tiled(out: *mut u64, b: u64) -> u64 {
        unsafe {
            for (i, v) in [1, b, *TABLE_AT.lock().unwrap() as u64, 0].into_iter().enumerate() {
                *out.add(i) = v
            }
        }
        0
    }
    static TABLE_AT: Mutex<usize> = Mutex::new(0);
    // For fading: whether it's drawn grey and how see-through it is, and what was asked to be drawn again. A picture is used up by drawing it.
    static FADED: Mutex<Vec<(u64, f32)>> = Mutex::new(vec![]);
    static ASKED: Mutex<Vec<(u32, u32)>> = Mutex::new(vec![]);
    extern "win64" fn faded(w: *const f32, a: *const f32, b: *const f32, c: *const f32, p: *mut u64, n: u64, grey: u64) -> u64 {
        unsafe {
            assert_eq!((*w, *a, *b, *c, n), (7., 10., 0., 8., 3));
            *p -= 1;
            FADED.lock().unwrap().push((grey, w.add(3).read_volatile()))
        }
        40 + grey
    }
    extern "win64" fn again(w: *const f32, a: u32, b: u32) {
        assert_eq!(unsafe { *w }, 7.);
        ASKED.lock().unwrap().push((a, b))
    }

    #[test]
    fn it_takes_a_moment_to_get_grey() {
        use windows_sys::Win32::System::Memory::*;
        let (mut c, [second, ..], slots) = code();
        let mut room = vec![0u64; ROOM / 8];
        let at = room.as_mut_ptr();
        for (i, v) in [at as usize, 0, faded as *const () as usize, 0, 0, 4, 0, 0, again as *const () as usize, 12, 16].into_iter().enumerate() {
            c[slots + i * 8..][..8].copy_from_slice(&(v as u64).to_le_bytes())
        }
        unsafe {
            let code = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), code, c.len());
            let show: extern "win64" fn(*const u8, *const f32, *const f32, *const f32, *mut u64, u64, u64) -> u64 = std::mem::transmute(code.add(second));
            at.write_volatile(1);
            at.add(2).write_volatile(1);
            // Pictures share places in the memory by their address and where they are. One that shares none with itself elsewhere.
            let mut pictures = vec![1000u64; 256];
            let place = |p: *const u64, y: f32| ((p as u64).rotate_right(23) ^ (y.to_bits() as u64) << 32).wrapping_mul(0x9E3779B97F4A7C15) >> 58;
            let picture = pictures.iter_mut().find(|p| place(&**p, 0.) != place(&**p, 1.) && place(&**p, 0.) != place(&**p, 5.)).unwrap();
            let parts = [1u32, 2, 3, 4];
            // The window: a number, where the mouse is, how see-through things are, and the list of parts.
            let mut look = |on: bool, y: f32, parts_now: usize| {
                let (x, m) = (if on { 20f32 } else { 500. }, 20f32);
                let mut w = [0u8; 32];
                for (i, v) in [7f32, x, m, 0.5].into_iter().enumerate() {
                    w[i * 4..][..4].copy_from_slice(&v.to_le_bytes())
                }
                w[16..24].copy_from_slice(&(parts.as_ptr() as u64).to_le_bytes());
                w[24..].copy_from_slice(&(parts_now as u64).to_le_bytes());
                let before = *picture;
                // What's above the last argument's byte isn't said to be 0.
                let r = show(w.as_ptr(), [10f32, 0., 100., 50.].as_ptr(), [0f32, y, 90., 60.].as_ptr(), [8f32; 4].as_ptr(), &raw mut *picture, 3, 0xffffff00);
                assert_eq!(std::ptr::read_volatile(w.as_ptr().add(12) as *const f32), 0.5);
                let drawn = std::mem::take(&mut *FADED.lock().unwrap());
                // It's given back once, however often it was drawn.
                assert_eq!(before - std::ptr::read_volatile(&*picture), 1);
                (r, drawn, std::mem::take(&mut *ASKED.lock().unwrap()))
            };
            // As if this much time had passed for all of them.
            let later = |ms: u64| {
                for i in 0..64 {
                    let p = at.add(0x80 + i * 4 + 1);
                    if p.read_volatile() != 0 {
                        p.write_volatile(p.read_volatile() - ms * 10_000)
                    }
                }
            };
            // At first it is how it should be.
            assert_eq!(look(false, 0., 2), (41, vec![(1, 0.5)], vec![]));
            assert_eq!(look(true, 1., 2), (40, vec![(0, 0.5)], vec![]));
            // Pointed at: from grey to colours.
            let (r, d, a) = look(true, 0., 2);
            assert_eq!((r, d[0], d[1].0, a), (40, (1, 0.5), 0, vec![(3, 4)]));
            assert!(d.len() == 2 && d[1].1 < 0.1, "{d:?}");
            later(75);
            let (_, d, a) = look(true, 0., 1);
            assert_eq!((d[0], d[1].0, a), ((1, 0.5), 0, vec![(1, 2)]));
            assert!((0.2..0.4).contains(&d[1].1), "{d:?}");
            // Back again before it was done: it goes on from there, and nothing is asked if nobody is drawn.
            let (_, half, _) = look(false, 0., 2);
            assert!((half[1].1 - d[1].1).abs() < 0.1, "{half:?}");
            later(30);
            let (_, d, a) = look(false, 0., 0);
            assert!(d.len() == 2 && d[1].1 < half[1].1 && a.is_empty(), "{d:?}");
            later(150);
            for _ in 0..2 {
                assert_eq!(look(false, 0., 2), (41, vec![(1, 0.5)], vec![]))
            }
            // However long ago that was, it starts from the beginning.
            later(100_000);
            assert!(look(true, 0., 2).1[1].1 < 0.1);
            later(150);
            assert_eq!(look(true, 0., 2), (40, vec![(0, 0.5)], vec![]));
            // One that moved with the list is right at once.
            assert_eq!(look(false, 5., 2), (41, vec![(1, 0.5)], vec![]));
            VirtualFree(code as _, 0, MEM_RELEASE);
        }
    }

    #[test]
    fn pictures_in_deleted_messages_are_grey_until_pointed_at() {
        use windows_sys::Win32::System::Memory::*;
        let mut table = TABLE;
        table[6] = draw as *const () as usize;
        *TABLE_AT.lock().unwrap() = table.as_ptr() as usize;
        let (mut c, [second, address, tile], slots) = code();
        let mut room = logged::tests::filled(&[100]);
        let at = room.as_mut_ptr();
        *ROOM_AT.lock().unwrap() = at as usize;
        for (i, v) in
            [at as usize, made as *const () as usize, picture as *const () as usize, 16, 8, 4, asked as *const () as usize, tiled as *const () as usize]
                .into_iter()
                .enumerate()
        {
            c[slots + i * 8..][..8].copy_from_slice(&(v as u64).to_le_bytes())
        }
        unsafe {
            let code = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), code, c.len());
            let make: extern "win64" fn(*mut u64, u8, *mut u64) -> *mut u64 = std::mem::transmute(code);
            let new = |id: u64| {
                let (row, mut out) = ([9u64, id], [0u64; 4]);
                let mut parts = [0u64, 0, row.as_ptr() as u64];
                let p = out.as_mut_ptr();
                assert_eq!(make(p, 5, parts.as_mut_ptr()), p);
                std::ptr::read_volatile(p as *const [u64; 4])
            };
            // Others stay as they are, and a deleted one only gets another function to draw it.
            for id in [200, 0] {
                assert_eq!(new(id), [1, 2, table.as_ptr() as u64, 5])
            }
            let out = new(100);
            assert_eq!((out[0], out[1], out[2], out[3]), (1, 2, at as u64 + 0x80, 5));
            assert_eq!(new(100), out);
            let mut both = [0, 0, [9u64, 100].as_ptr() as u64, 0];
            assert_eq!((logged::tests::kept(code, both.as_mut_ptr()), std::ptr::read_volatile(both.as_ptr().add(2))), (0, out[2]));
            let mine = std::ptr::read_volatile(out[2] as *const [usize; 8]);
            assert_eq!((&mine[..6], mine[7]), (&table[..6], 107));
            let drawn: extern "win64" fn(u64, u64, u64) = std::mem::transmute(mine[6]);
            // Only with a look for deleted messages.
            drawn(3, 4, 5);
            at.write_volatile(1);
            drawn(3, 4, 5);
            assert_eq!(logged::tests::kept(mine[6] as _, both.as_mut_ptr()), 0);
            DRAWN.lock().unwrap().pop();
            assert_eq!((std::mem::take(&mut *DRAWN.lock().unwrap()), at.add(2).read_volatile()), (vec![(3, 4, 0), (3, 4, 1)], 0));

            let show: extern "win64" fn(*const f32, *const f32, *const f32, *const f32, u64, u64, u8) -> u64 = std::mem::transmute(code.add(second));
            let look = |(x, y): (f32, f32), corner: f32, grey: u8| {
                show([7., x, y].as_ptr(), [10f32, 10., 100., 50.].as_ptr(), [0f32, 10., 90., 60.].as_ptr(), [corner; 4].as_ptr(), 2, 3, grey)
            };
            // Outside of deleted messages nothing changes.
            assert_eq!([look((0., 0.), 0., 0), look((0., 0.), 0., 1)], [230, 231]);
            at.add(2).write_volatile(1);
            // Both rectangles have to have the mouse in them.
            for (p, grey) in [((10., 10.), 0), ((89., 59.), 0), ((90., 20.), 1), ((9., 20.), 1), ((20., 9.), 1), ((20., 60.), 1), ((-5., -5.), 1)] {
                assert_eq!(look(p, 8., 0), 230 + grey, "{p:?}")
            }
            // One that was grey before stays that, and faces are left alone.
            assert_eq!((look((20., 20.), 0., 1), look((0., 0.), 45., 0), look((0., 0.), 40., 0)), (231, 230, 231));

            // A tile is grey if the address in it is a deleted attachment's.
            at.add(2).write_volatile(0);
            let ask: extern "win64" fn(u64, *const u8, usize, u64) -> u64 = std::mem::transmute(code.add(address));
            let make: extern "win64" fn(*mut u64, u64) -> *mut u64 = std::mem::transmute(code.add(tile));
            let tile = |url: &str| {
                let mut out = [0u64; 4];
                assert_eq!(ask(1, url.as_ptr(), url.len(), 4), 1 + url.len() as u64 + 4);
                let p = out.as_mut_ptr();
                assert_eq!(make(p, 7), p);
                std::ptr::read_volatile(p as *const [u64; 4])
            };
            let same = [1, 7, table.as_ptr() as u64, 0];
            for u in [
                "",
                "https://media.discordapp.net/attachments/100/5/a.png?ex=1234567890",
                "https://media.discordapp.net/attachments/5/1000/a.png?ex=1234567890",
                "https://media.discordapp.net/ephemeral/5/100/a.png?ex=1234567890123",
                "https://media.discordapp.net/attachments/55555555555555555555555555555555",
            ] {
                assert_eq!(tile(u), same, "{u}")
            }
            for _ in 0..2 {
                assert_eq!(tile("https://media.discordapp.net/attachments/5/100/a.png?ex=1234567890"), [1, 7, at as u64 + 0xc0, 0])
            }
            // One without an address isn't mistaken for it.
            let mut out = [0u64; 4];
            make(out.as_mut_ptr(), 7);
            assert_eq!(std::ptr::read_volatile(&out), same);
            let mine = std::ptr::read_volatile((at as usize + 0xc0) as *const [usize; 8]);
            assert_eq!((&mine[..6], mine[7]), (&table[..6], 107));
            let drawn: extern "win64" fn(u64, u64, u64) = std::mem::transmute(mine[6]);
            at.write_volatile(0);
            drawn(3, 4, 5);
            assert_eq!((std::mem::take(&mut *DRAWN.lock().unwrap()), at.add(2).read_volatile()), (vec![(3, 4, 1)], 0));
            VirtualFree(code as _, 0, MEM_RELEASE);
        }
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let x = find(&pe).unwrap();
        assert!(attachments(&x) && !attachments(&Extension::default()));
        let (b, p) = x.place(pe.base, pe.base + 0x3000_0000).unwrap();
        println!(
            "{:x?} {:x?}",
            b[code().2..].chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>(),
            p.iter().map(|p| p.rva).collect::<Vec<_>>()
        );
        assert_eq!(p.len(), 22);
        assert!(x.uses(code().2 + 64));
        let t = tiles(&pe).unwrap();
        println!("{:x} {:x?} {:x} {:x?}", t.address, t.addresses, t.make, t.makes);
        assert_eq!((t.addresses.len(), t.makes.len()), (3, 3));
    }
}
