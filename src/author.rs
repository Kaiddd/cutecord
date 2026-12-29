//! ShowMeYourName: other names for the author above a message, drawn by Discord itself.
//!
//! Discord builds that name in one function, from a text and with calls to its own functions for the parts of a page.
//! Ours take the place of some of those calls: one remembers which message is drawn, one gives the text another name,
//! and one adds a second, dimmed text after it. The other names are in memory shared with cutecord.
use crate::{
    launch,
    scan::{Patch, Pe},
    settings::Settings,
    sidebar::Extension,
    state::{State, User},
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

/// The shared memory: the settings, the message being drawn, its two names, then who has which names (id, where), then
/// the names. Those are never written over, since Discord may be reading them.
pub const ROOM: usize = TEXTS + SIZE;
const TABLE: usize = 0x1000;
const SLOTS: usize = 1 << 16;
const TEXTS: usize = TABLE + SLOTS * 16;
const SIZE: usize = 4 << 20;
const NEAR: usize = 64;
const HASH: u64 = 0x9E37_79B9_7F4A_7C15;
/// The longest name in bytes. Longer ones stay as they are.
const LONGEST: usize = 200;

// The shared memory: +0 on, +1 mode, +2 which username, +3 friends' names; +0x10 author, +0x18 name, +0x20 message;
// +0x28 length of the first name (0: as it is), +0x30 of the second (0: none), +0x38 of both together (0: as it is);
// +0x40 how many spaces wider the first is than it would be without a font of its own;
// +0x100 the first, +0x300 the second, +0x500 both. +4 whether replies have them too, +0x720 the length of the second
// name in the reply that's drawn, +0x740 that name.
// The slots: the shared memory, Discord's functions as in `PARTS` and `HELPERS`, then `NUMBERS`, `PROBE`, and `REPLIES`.
core::arch::global_asm!(
    r#"
.globl cc_author
.globl cc_author_name
.globl cc_author_text
.globl cc_author_child
.globl cc_author_probe
.globl cc_author_style1
.globl cc_author_style2
.globl cc_reply_copy
.globl cc_reply_at
.globl cc_reply_plain
.globl cc_reply_styled
.globl cc_author_styled
.globl cc_author_slots
.globl cc_author_end
.p2align 4
// (&the message's row, ..): whose name comes next
cc_author:
    mov r10, [rip+cc_author_slots]
    mov rax, [rcx]
    mov r11, [rip+cc_author_slots+112]
    mov r11, [rax+r11]
    mov [r10+0x18], r11
    add rax, [rip+cc_author_slots+120]
    mov r11, [rax]
    mov [r10+0x20], r11
    mov r11, [rax+8]
    mov [r10+0x10], r11
    jmp [rip+cc_author_slots+8]
// (message, name, its length, ..)
cc_author_name:
    mov r10, [rip+cc_author_slots]
    cmp rcx, [r10+0x20]
    je 2f
    mov qword ptr [r10+0x10], 0
2:  call 5f
    mov r10, [rip+cc_author_slots]
    mov qword ptr [r10+0x10], 0
    mov qword ptr [r10+0x18], 0
    jmp [rip+cc_author_slots+16]
// (element, &text): the text is ours to drop
cc_author_text:
    mov r10, [rip+cc_author_slots]
    cmp qword ptr [r10+0x28], 0
    jne 2f
    jmp [rip+cc_author_slots+24]
2:  push rbx
    push rsi
    sub rsp, 0x58
    mov rbx, rcx
    mov rsi, rdx
    lea rcx, [rsp+0x20]
    lea rdx, [r10+0x100]
    mov r8, [r10+0x28]
    mov qword ptr [r10+0x28], 0
    call [rip+cc_author_slots+80]
// The caller has it too, so this is never the last one.
    cmp byte ptr [rsi], 0x19
    jne 3f
    mov rax, [rsi+8]
    lock dec qword ptr [rax]
3:  mov rcx, rbx
    lea rdx, [rsp+0x20]
    call [rip+cc_author_slots+24]
    add rsp, 0x58
    pop rsi
    pop rbx
    ret
// (element, what goes into it), with the theme in rbx. With a second name, a line with both goes into it: on their own
// they'd be below each other.
cc_author_child:
    mov r10, [rip+cc_author_slots]
    cmp qword ptr [r10+0x30], 0
    jne 2f
    jmp [rip+cc_author_slots+32]
2:  push rbx
    push rsi
    push rdi
    sub rsp, 0x40
    mov rax, [rip+cc_author_slots+128]
    mov edi, [rbx+rax]
    mov rbx, rcx
    mov [rsp+0x38], rdx
    call [rip+cc_author_slots+56]
    mov rcx, rax
    mov dl, 1
    call [rip+cc_author_slots+64]
    mov rcx, rax
    call [rip+cc_author_slots+96]
    mov rcx, rax
    call [rip+cc_author_slots+104]
    mov rcx, rax
    mov rdx, [rsp+0x38]
    call [rip+cc_author_slots+32]
    mov rsi, rax
    call [rip+cc_author_slots+56]
    mov rcx, rax
    mov dl, 1
    call [rip+cc_author_slots+64]
    mov rcx, rax
    mov edx, edi
    call [rip+cc_author_slots+72]
    mov rdi, rax
    mov r10, [rip+cc_author_slots]
    lea rcx, [rsp+0x20]
    lea rdx, [r10+0x300]
    mov r8, [r10+0x30]
    mov qword ptr [r10+0x30], 0
    call [rip+cc_author_slots+80]
    mov rcx, rdi
    lea rdx, [rsp+0x20]
    call [rip+cc_author_slots+24]
    mov rcx, rsi
    mov rdx, rax
    call [rip+cc_author_slots+32]
    mov rcx, rbx
    mov rdx, rax
    call [rip+cc_author_slots+32]
    add rsp, 0x40
    pop rdi
    pop rsi
    pop rbx
    ret
// The same for a name in a style of its own. Discord measures that name itself, without a hidden copy (see below), so with a
// second name there has to be one of both, and it has to come first: what comes after them would be over the second otherwise.
cc_author_styled:
    mov r10, [rip+cc_author_slots]
    cmp qword ptr [r10+0x30], 0
    jne 2f
    mov qword ptr [r10+0x38], 0
    jmp [rip+cc_author_slots+32]
2:  sub rsp, 0x1b8
    mov [rsp+0x1a8], rcx
    mov [rsp+0x1b0], rdx
    lea rcx, [rsp+0x20]
    lea rdx, [r10+0x500]
    mov r8, [r10+0x38]
    mov qword ptr [r10+0x38], 0
// The copy isn't in the name's font.
    mov eax, [r10+0x40]
3:  dec eax
    js 3f
    mov word ptr [rdx+r8], 0xa0c2
    add r8, 2
    jmp 3b
3:  call [rip+cc_author_slots+80]
    mov r10, [rip+cc_author_slots]
    lea rcx, [rsp+0x40]
    mov rdx, [r10+0x20]
    lea r8, [rsp+0x20]
    call [rip+cc_author_slots+136]
    mov rcx, [rsp+0x1a8]
    lea rdx, [rsp+0x40]
    call [rip+cc_author_slots+168]
    mov rcx, rax
    mov rdx, [rsp+0x1b0]
    call cc_author_child
    add rsp, 0x1b8
    ret
// (out, .., &text): makes a hidden copy of the name, which Discord measures to put what comes after the name (icons, the
// time) at its end. The text is ours to drop.
cc_author_probe:
    mov r10, [rip+cc_author_slots]
    cmp qword ptr [r10+0x38], 0
    jne 2f
    jmp [rip+cc_author_slots+136]
2:  push rbx
    push rsi
    push rdi
    sub rsp, 0x40
    mov rbx, rcx
    mov rdi, rdx
    mov rsi, r8
    lea rcx, [rsp+0x20]
    lea rdx, [r10+0x500]
    mov r8, [r10+0x38]
    mov qword ptr [r10+0x38], 0
    call [rip+cc_author_slots+80]
// The caller has it too, so this is never the last one.
    cmp byte ptr [rsi], 0x19
    jne 3f
    mov rax, [rsi+8]
    lock dec qword ptr [rax]
3:  mov rcx, rbx
    mov rdx, rdi
    lea r8, [rsp+0x20]
    call [rip+cc_author_slots+136]
    add rsp, 0x40
    pop rdi
    pop rsi
    pop rbx
    ret
// Both make the name in a reply, with what's replied to in rbx: (out, &name), and with an @ (out, how, [(&&name, ..)]).
// They get another name to copy. What the parts above remember is put back, since a message may be half drawn.
cc_reply_copy:
    lea rax, [rip+cc_author_slots+144]
    mov r11, rdx
    jmp 2f
cc_reply_at:
    lea rax, [rip+cc_author_slots+152]
    mov r11, [r8]
    mov r11, [r11]
2:  mov r10, [rip+cc_author_slots]
    mov qword ptr [r10+0x720], 0
    cmp byte ptr [r10+4], 0
    je 3f
    cmp byte ptr [rbx], 1
    je 4f
3:  jmp [rax]
4:  push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x738
    mov r12, rcx
    mov r13, rax
    mov [rsp+0x50], rdx
    mov [rsp+0x58], r8
    lea rsi, [r10+0x10]
    lea rdi, [rsp+0x90]
    mov ecx, 0xd2
    rep movsq
    mov rdx, [r11+8]
    sub rdx, 16
    mov r8, [r11+16]
    mov [r10+0x18], rdx
    mov rax, [rbx+8]
    mov [r10+0x10], rax
    call 5f
    mov r10, [rip+cc_author_slots]
    mov rcx, [r10+0x28]
    test rcx, rcx
    je 7f
    mov [rsp+0x20], rcx
    lea rax, [r10+0x100]
    mov [rsp+0x28], rax
    mov [rsp+0x30], rcx
    lea rax, [rsp+0x20]
    lea rcx, [rip+cc_author_slots+144]
    cmp r13, rcx
    jne 6f
    mov [rsp+0x50], rax
    jmp 7f
6:  mov [rsp+0x38], rax
    lea rax, [rsp+0x38]
    mov [rsp+0x40], rax
    mov rax, [rsp+0x58]
    mov rax, [rax+8]
    mov [rsp+0x48], rax
    lea rax, [rsp+0x40]
    mov [rsp+0x58], rax
7:  mov rcx, r12
    mov rdx, [rsp+0x50]
    mov r8, [rsp+0x58]
    call [r13]
    mov r10, [rip+cc_author_slots]
    mov rcx, [r10+0x30]
    mov [r10+0x720], rcx
    lea rsi, [r10+0x300]
    lea rdi, [r10+0x740]
    rep movsb
    lea rsi, [rsp+0x90]
    lea rdi, [r10+0x10]
    mov ecx, 0xd2
    rep movsq
    add rsp, 0x738
    pop r13
    pop r12
    pop rdi
    pop rsi
    ret
// (element, the name), as a text or an element, with the theme in rsi: puts the only thing into that element. With a
// second name, that comes next to it.
cc_reply_plain:
    lea rax, [rip+cc_author_slots+160]
    jmp 2f
cc_reply_styled:
    lea rax, [rip+cc_author_slots+32]
2:  mov r10, [rip+cc_author_slots]
    cmp qword ptr [r10+0x720], 0
    jne 3f
    jmp [rax]
3:  push rbx
    push rsi
    push rdi
    sub rsp, 0x50
    mov rbx, rax
    mov [rsp+0x40], rdx
    mov rax, [rip+cc_author_slots+128]
    mov edi, [rsi+rax]
    call [rip+cc_author_slots+96]
    mov rcx, rax
    call [rip+cc_author_slots+104]
    mov rcx, rax
    mov rdx, [rsp+0x40]
    call [rbx]
    mov rsi, rax
    call [rip+cc_author_slots+56]
    mov rcx, rax
    mov dl, 1
    call [rip+cc_author_slots+64]
    mov rcx, rax
    mov edx, edi
    call [rip+cc_author_slots+72]
    mov rdi, rax
    mov r10, [rip+cc_author_slots]
    lea rcx, [rsp+0x20]
    lea rdx, [r10+0x740]
    mov r8, [r10+0x720]
    mov qword ptr [r10+0x720], 0
    call [rip+cc_author_slots+80]
    mov rcx, rdi
    lea rdx, [rsp+0x20]
    call [rip+cc_author_slots+24]
    mov rcx, rsi
    mov rdx, rax
    call [rip+cc_author_slots+32]
    add rsp, 0x50
    pop rdi
    pop rsi
    pop rbx
    ret
// (.., .., name, its length, ..): a name in a style of its own; the name is ours to drop
cc_author_style1:
    lea r10, [rip+cc_author_slots+40]
    jmp 2f
cc_author_style2:
    lea r10, [rip+cc_author_slots+48]
2:  push r10
    push rcx
    push rdx
    push r8
    push r9
    sub rsp, 0x20
    mov rdx, r8
    mov r8, r9
    call 5f
    mov r10, [rip+cc_author_slots]
    mov rcx, [r10+0x28]
    test rcx, rcx
    je 3f
    call [rip+cc_author_slots+88]
    mov r10, [rip+cc_author_slots]
    push rsi
    push rdi
    lea rsi, [r10+0x100]
    lea rdi, [rax+16]
    mov rcx, [r10+0x28]
    rep movsb
    pop rdi
    pop rsi
    mov rcx, [r10+0x28]
    mov [rsp+0x20], rcx
// The row has it too, so this is never the last one.
    mov rcx, [rsp+0x28]
    lock dec qword ptr [rcx]
    mov [rsp+0x28], rax
3:  add rsp, 0x20
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop r10
    jmp [r10]
// Both names for the name rdx with the length r8. Changes only rax, r10 and r11.
5:  mov r10, [rip+cc_author_slots]
    xor eax, eax
    mov [r10+0x28], rax
    mov [r10+0x30], rax
    mov [r10+0x38], rax
    cmp byte ptr [r10], 0
    je 9f
    cmp rdx, [r10+0x18]
    jne 9f
    lea rax, [r8-1]
    cmp rax, 200
    jae 9f
    mov rax, [r10+0x10]
    test rax, rax
    je 9f
    push rcx
    push rdx
    push rbx
    push rsi
    push rdi
    push r12
    push r13
    push r14
// Whose names: r11.
    movabs rcx, 0x9E3779B97F4A7C15
    imul rcx, rax
    shr rcx, 48
    mov ebx, 64
2:  mov r11, rcx
    shl r11, 4
    cmp [r10+r11+0x1000], rax
    je 3f
    cmp qword ptr [r10+r11+0x1000], 0
    je 8f
    inc ecx
    and ecx, 0xffff
    dec ebx
    jne 2b
    jmp 8f
3:  mov r11, [r10+r11+0x1008]
    test r11, r11
    je 8f
    add r11, r10
// The name as it is: rbx, r14; or the friend's own one.
    lea rbx, [rdx+16]
    mov r14, r8
    movzx eax, byte ptr [r10+3]
    test eax, eax
    je 4f
    cmp byte ptr [r11+4], 0
    je 4f
    cmp eax, 1
    je 3f
    mov eax, 1
    call 6f
    call 7f
    jne 4f
3:  mov eax, 4
    call 6f
    mov rbx, r12
    mov r14, r13
// The username: r12, r13.
4:  movzx eax, byte ptr [r10+2]
    call 6f
    movzx eax, byte ptr [r10+1]
    cmp eax, 2
    je 3f
    call 7f
    je 2f
    cmp eax, 1
    je 4f
    jb 5f
// Only the nickname, only the username, the nickname first, the username first.
2:  xor r13d, r13d
    jmp 4f
3:  mov rbx, r12
    mov r14, r13
    jmp 2b
5:  xchg rbx, r12
    xchg r14, r13
4:  lea rax, [rdx+16]
    cmp rbx, rax
    je 3f
    mov rsi, rbx
    lea rdi, [r10+0x100]
    mov rcx, r14
    rep movsb
    mov [r10+0x28], r14
3:  test r13, r13
    je 2f
// What its font needs for each letter. Those it doesn't have are in Discord's.
    movzx eax, byte ptr [r11+5]
    xor ecx, ecx
    mov edi, 255
3:  cmp byte ptr [rbx+rcx], 0
    jl 4f
    add edi, eax
4:  inc rcx
    cmp rcx, r14
    jb 3b
    shr edi, 8
    cmp edi, 48
    jbe 3f
    mov edi, 48
3:  mov [r10+0x40], edi
// A space that's never at the end of a line.
    mov dword ptr [r10+0x300], 0x28a0c2
    mov rsi, r12
    lea rdi, [r10+0x303]
    mov rcx, r13
    rep movsb
    mov byte ptr [rdi], 0x29
    add r13, 4
    mov [r10+0x30], r13
2:  mov rcx, [r10+0x28]
    or rcx, r13
    je 8f
    mov rsi, rbx
    lea rdi, [r10+0x500]
    mov rcx, r14
    rep movsb
    lea rsi, [r10+0x300]
    mov rcx, r13
    rep movsb
    add r14, r13
    mov [r10+0x38], r14
8:  pop r14
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    pop rdx
    pop rcx
9:  ret
// Name number eax of r11: r12, r13.
6:  lea r12, [r11+6]
    xor ecx, ecx
2:  movzx r13d, byte ptr [r11+rcx]
    cmp ecx, eax
    je 3f
    add r12, r13
    inc ecx
    jmp 2b
3:  ret
// Whether both names are the same, except for the case. Keeps rax.
7:  cmp r13, r14
    jne 4f
    xor ecx, ecx
2:  movzx esi, byte ptr [rbx+rcx]
    movzx edi, byte ptr [r12+rcx]
    cmp esi, edi
    je 3f
    or esi, 0x20
    or edi, 0x20
    cmp esi, edi
    jne 4f
    sub esi, 0x61
    cmp esi, 25
    ja 5f
3:  inc rcx
    cmp rcx, r13
    jb 2b
    cmp eax, eax
4:  ret
5:  test esp, esp
    ret
.p2align 3
cc_author_slots: .fill 22, 8, 0
cc_author_end:
"#
);
extern "C" {
    fn cc_author();
    fn cc_author_name();
    fn cc_author_text();
    fn cc_author_child();
    fn cc_author_style1();
    fn cc_author_style2();
    fn cc_author_probe();
    fn cc_reply_copy();
    fn cc_reply_at();
    fn cc_reply_plain();
    fn cc_reply_styled();
    fn cc_author_styled();
    static cc_author_slots: u8;
    static cc_author_end: u8;
}
/// Our code by the slot of the function of Discord's it stands in for.
const PARTS: [unsafe extern "C" fn(); 12] = [
    cc_author,
    cc_author_name,
    cc_author_text,
    cc_author_child,
    cc_author_style1,
    cc_author_style2,
    cc_author_probe,
    cc_reply_copy,
    cc_reply_at,
    cc_reply_plain,
    cc_reply_styled,
    cc_author_styled,
];
fn slot(part: usize) -> usize {
    match part {
        STYLED | OWN_STYLE => 4,
        PROBE.. => NUMBERS + 3 + part - PROBE,
        _ => 1 + part,
    }
}
/// The part for the copy that's measured, which has the last slot.
const PROBE: usize = 6;
/// The parts for replies: the name, with an @, as a text, and in a style, which has the slot of what adds an element.
const REPLIES: usize = 7;
const STYLED: usize = 10;
/// An author's name in a style, which has the same slot.
const OWN_STYLE: usize = 11;
/// The other functions: a new element, what kind it is, its colour, a new text, memory for a name, and what puts
/// the things in an element next to each other, and in the middle of the line.
const HELPERS: usize = 7;
/// Where the name and the message are in a row, and the dimmed colour in the theme.
const NUMBERS: usize = 14;
/// What puts the copy that's measured into an element.
const PUT: usize = 21;

fn at(p: *const u8) -> usize {
    p as usize - cc_author as *const () as usize
}
fn code() -> (Vec<u8>, usize) {
    unsafe { (std::slice::from_raw_parts(cc_author as *const () as *const u8, at(&raw const cc_author_end)).to_vec(), at(&raw const cc_author_slots)) }
}

/// The calls (which part of ours, where the call is), the helpers and the numbers.
struct Header {
    calls: Vec<(usize, usize)>,
    helpers: [usize; 7],
    numbers: [usize; 3],
    strong: usize,
    put: usize,
}

struct Look<'a> {
    pe: &'a Pe,
}
impl<'a> Look<'a> {
    fn body(&self, f: usize) -> Result<(usize, &'a [u8])> {
        let (a, z) = self.pe.function_range(f)?;
        Ok((a, self.pe.bytes(a, z - a).context("no code")?))
    }
    /// The matches in a function: where each group starts, and what it is.
    fn all(&self, f: usize, re: &str) -> Result<Vec<Vec<(usize, &'a [u8])>>> {
        let (a, d) = self.body(f)?;
        Ok(Regex::new(&format!("(?s-u){re}"))?.captures_iter(d).map(|c| c.iter().skip(1).flatten().map(|g| (a + g.start(), g.as_bytes())).collect()).collect())
    }
    fn one(&self, f: usize, re: &str, what: &str) -> Result<Vec<(usize, &'a [u8])>> {
        let mut v = self.all(f, re)?;
        if v.len() != 1 {
            bail!("found {} {what}", v.len())
        }
        Ok(v.remove(0))
    }
    fn target(&self, call: usize) -> Result<usize> {
        Ok((call + 5).wrapping_add(number(self.pe.bytes(call + 1, 4).context("no call")?) as i32 as isize as usize))
    }

    fn header(&self) -> Result<Header> {
        let pe = self.pe;
        // The author's name: the only user of the element that measures it.
        let probe = one(&pe.users_of(b"\x0bname-probe-\xc0")?, "measures of names")?;
        let measured = one(&pe.callers(probe)?, "names")?;
        let name = pe.function_start(measured)?;
        // It keeps the text it's given (r8) for later: mov [rbp + ..], r8
        if self.all(probe, r"\x4c\x89\x85....")?.is_empty() {
            bail!("another measure of names")
        }
        // mov edx, [rbx + normal text]; ..; lea r13, [..]; mov rcx, r13
        let strong = number(self.one(name, r"\x8b\x93(....)\xc6\x85....\x01\x4c\x8d\x6d.\x4c\x89\xe9\xe8", "colours of names")?[0].1);
        // A name in a style of its own: test r15, r15; je; ..; mov rcx, r14; mov rdx, r15; call
        let styled = self.one(name, r"\x4d\x85\xff\x74.\xb0\x01(?:\x88\x85....|\xc6\x85....\x00)+\x4c\x89\xf1\x4c\x89\xfa(\xe8)", "styled names")?[0].0;
        // Or a new element: call new; ..; mov rcx, rax; mov dl, 1; call kind; nop; mov r15, rax
        let new = self.one(name, r"(\xe8)....\x90\xc6\x85....\x01\x48\x89\xc1\xb2\x01(\xe8)....\x90\x49\x89\xc7", "elements of names")?;
        // with mov rcx, r15; call text; nop; ..; mov rcx, r14; mov rdx, rax; call child; nop; mov r14, rax
        let plain = self.one(name, r"\x4c\x89\xf9(\xe8)....\x90\xc6\x85....\x00\x4c\x89\xf1\x48\x89\xc2(\xe8)....\x90\x49\x89\xc6", "texts of names")?;
        let (text, child) = (plain[0].0, plain[1].0);
        if self.target(styled)? != self.target(child)? || !(styled < new[0].0 && new[1].0 < text) {
            bail!("other names")
        }
        // The theme is still in rbx after all of that: cmp byte [rbx + ..], 0
        if !self.all(name, r"\x80\xbb(....)\x00")?.iter().any(|g| g[0].0 > child && number(g[0].1).abs_diff(strong) < 0x400) {
            bail!("the theme is somewhere else")
        }

        // The copy that's measured: call; nop; ..; lea rdx, [..]; mov rcx, r14; call put
        let put = self.one(name, r"(\xe8)....\x90(?:\xc6\x85.....)*\x48\x8d\x55.\x4c\x89\xf1(\xe8)....\x90", "places of what's measured")?;
        if put[0].0 != measured {
            bail!("something else is measured")
        }
        let put = put[1].0;

        // Who draws it, in the two ways a message can look; the compact one has dimmed text, seven colours before the normal one.
        let (muted, by) = (strong.wrapping_sub(7 * 4), pe.callers(name)?);
        if by.len() != 2 {
            bail!("{} places draw names", by.len())
        }
        // mov edx, [rbx + dimmed text]; ..; mov rcx, rax; call colour
        let re = format!(r"\x8b\x93{}(?:\xb1\x01)?(?:\x88\x8d....)*\x48\x89\xc1(\xe8)", hex(muted));
        let color = by.iter().flat_map(|c| self.all(*c, &re).unwrap_or_default()).map(|g| self.target(g[0].0)).collect::<Result<HashSet<_>>>()?;
        let color = one(&color.into_iter().collect::<Vec<_>>(), "colours of dimmed text")?;

        // The row's part, which makes names with a style: mov r15, [rcx]; cmp qword [r15 + ..], -1
        let mut row = pe.users_of(b"\x05name-\xc0")?;
        row.retain(|f| self.all(*f, r"\x4c\x8b\x39\x49\x83\xbf....\xff").is_ok_and(|v| v.len() == 1));
        let row = one(&row, "styles of names")?;
        // mov r8, [r15 + name]; lock inc [r8]; jle; mov r9, [r15 + length], twice, and the calls that get them
        let names = self.all(row, r"\x4d\x8b\x87(....)\xf0\x49\xff\x00(?:\x0f\x8e....|\x7e.)\x4d\x8b\x8f(....)")?;
        let [a, b] = &names[..] else { bail!("{} styled names", names.len()) };
        let offset = number(a[0].1);
        if [a, b].iter().any(|g| number(g[0].1) != offset || number(g[1].1) != offset + 8) {
            bail!("other styled names")
        }
        let first = self.one(row, r"\x48\x8d\x4d.\x48\x8d\x95....(\xe8)....\x90\x4d\x8b\x87", "styled names")?[0].0;
        let second = self.one(row, r"\x48\x8d\x8d....\x48\x8d\x55.(\xe8)....\x90\x31\xc0", "styled names")?[0].0;
        if !(a[1].0 < first && first < b[0].0 && b[1].0 < second) {
            bail!("other styled names")
        }
        // mov rax, [r15 + message]; lea rcx, [..]; mov [rcx], rax; the author is next to it
        let message = number(self.one(row, r"\x49\x8b\x87(....)\x48\x8d\x8d....\x48\x89\x01", "messages of names")?[0].1);
        let drawn = pe.callers(row)?;
        if drawn.len() != 2 {
            bail!("{} places style names", drawn.len())
        }
        let both = format!(r"\x48\x8b\x8a{}\x48\x8b\x92({})", hex(message), hex(message + 8));
        if !drawn.iter().any(|c| self.all(*c, &both).is_ok_and(|v| !v.is_empty())) {
            bail!("no authors of messages")
        }

        // SmolStr::new(out, text, length): mov rdi, r8; mov rbx, rdx; mov rsi, rcx; .. mov rcx, rdi; call memory; .. mov byte [rsi], 0x19
        let short = self.target(self.one(name, r"\x48\x83\xc2\x10\xc6\x85....\x01\x48\x8d\x8d....(\xe8)", "short texts")?[0].0)?;
        let re = r"\x4c\x89\xc7\x48\x89\xd3\x48\x89\xce.{0,16}?\xe8.{0,40}?\x48\x89\xf9(\xe8)....\x49\x89\xc6\x49\x89\xd7\x48\x8d\x48\x10\x48\x89\xda\x49\x89\xf8\xe8....\x4c\x89\x76\x08\x4c\x89\x7e\x10\xc6\x06\x19";
        let mut texts: Vec<(usize, usize)> =
            pe.callers(short)?.into_iter().filter_map(|c| Some((pe.function_start(c).ok()?, self.one(c, re, "").ok()?[0].0))).collect();
        texts.sort();
        texts.dedup();
        let [(smol, memory)] = texts[..] else { bail!("found {} ways to make a text", texts.len()) };

        // How the names and tags on profiles are next to each other. Those are the same elements as here: new ones come from
        // one place. (Discord also has styles as text, like "display:inline-flex;", but what takes them does nothing.)
        let new_one = self.target(new[0].0)?;
        let through = |f: usize| match pe.bytes(f, 5) {
            Some([0xe9, to @ ..]) => (f + 5).wrapping_add(number(to) as i32 as isize as usize),
            _ => f,
        };
        // There can be copies of it, which do the same.
        let [_, flex, center, ..] =
            crate::cave::lines(pe)?.into_iter().map(|l| l.2).find(|l| through(l[0]) == through(new_one)).context("no lines with names")?;

        let mut calls = vec![(2, text), (3, child), (OWN_STYLE, styled), (4, first), (5, second), (PROBE, measured)];
        calls.extend(by.into_iter().map(|c| (1, c)).chain(drawn.into_iter().map(|c| (0, c))));
        Ok(Header {
            calls,
            helpers: [self.target(new[0].0)?, self.target(new[1].0)?, color, smol, self.target(memory)?, flex, center],
            numbers: [offset, message, muted],
            strong,
            put: self.target(put)?,
        })
    }
    /// The calls for the name in the line above a reply, all in one function. Its text is put into nothing else there: no
    /// copy of it is measured.
    fn replies(&self, h: &Header) -> Result<Vec<(usize, usize)>> {
        let pe = self.pe;
        let f = one(&pe.users_of(b"\x0breply-name-\xc0")?, "names in replies")?;
        // cmp byte [rbx + with an @], 0; je; lea rax, [&name]; lea r8, [..]; mov [r8], rax; lea rax, [how]; mov [r8 + 8], rax; ..;
        // lea rdx, ["@{}"]; lea rcx, [..]; call; nop; ..; movaps [text], xmm0; ..; jmp; ..; lea rcx, [text]; mov rdx, rdi; call
        let v = self.one(f, r"\x80\xbb....\x00\x74.\x48\x8d\x85(....)\x4c\x8d\x45.\x49\x89\x00\x48\x8d\x05....\x49\x89\x40\x08.{0,20}?\x48\x8d\x15(....)\x48\x8d\x8d....(\xe8)....\x90\x0f\x10\x85....\x0f\x29\x85(....).{14}\xeb..{0,20}?\x48\x8d\x8d(....)\x48\x89\xfa(\xe8)", "ways to make names")?;
        let [cell, how, at, text, same, copy] = v[..] else { bail!("no names") };
        if text.1 != same.1 || pe.bytes((how.0 + 4).wrapping_add(number(how.1) as i32 as isize as usize), 3) != Some(b"\x01@\xc0") {
            bail!("other ways to make names")
        }
        // lea rdi, [rbx + name]; mov [&name], rdi
        self.one(f, &format!(r"\x48\x8d\x7b.\x48\x89\xbd({})", hex(number(cell.1))), "names to show")?;
        // The author: cmp byte [rbx], 0; je; ..; mov r14, [rbx + 8]. The theme: mov edx, [rsi + normal text]
        self.one(f, r"(\x80\x3b\x00)\x0f\x84.{4,60}?\x4c\x8b\x73\x08", "authors")?;
        if self.all(f, &format!(r"\x8b\x96({})", hex(h.strong)))?.is_empty() {
            bail!("the theme is somewhere else")
        }
        // cmp qword [rbx + style], -1; je; .., then one of: mov rcx, r13; call child (made before);
        let made = self.one(f, r"\x48\x85\xd2\x0f\x84.{4,30}?\x4c\x89\xe9(\xe8)....\x90\x44\x8a", "made names")?[0].0;
        // call row; ..; mov r15, rax; ..; call styled; ..; mov rcx, r15; mov rdx, rax; call child; ..; mov rcx, r13; mov rdx, rax; call child;
        let s = self.one(f, r"\x66\x89\x7c\x24\x20\xc7\x44\x24\x28\x00\x00\x90\x41.{18}\xe8....\x90.{0,20}?\x4c\x89\xf9\x48\x89\xc2(\xe8)....\x90.{0,20}?\x4c\x89\xe9\x48\x89\xc2(\xe8)", "styled names")?;
        // call row; nop; ..; lea rdx, [..]; mov [rdx + 16], rcx; movaps xmm0, [text]; movaps [rdx], xmm0; ..; mov rcx, rax; call text;
        // ..; mov rcx, r13; mov rdx, rax; call child
        let p = self.one(
            f,
            &format!(
                r"\x48\x89\x4a\x10\x0f\x28\x85{}\x0f\x29\x02(?:\xc6\x85.....)+\x48\x89\xc1(\xe8)....\x90.{{0,20}}?\x4c\x89\xe9\x48\x89\xc2(\xe8)",
                hex(number(text.1))
            ),
            "plain names",
        )?;
        let child = self.target(h.calls.iter().find(|c| c.0 == 3).context("no names")?.1)?;
        for c in [made, s[0].0, s[1].0, p[1].0] {
            if self.target(c)? != child {
                bail!("other elements")
            }
        }
        Ok(vec![(REPLIES, copy.0), (REPLIES + 1, at.0), (REPLIES + 2, p[0].0), (STYLED, s[0].0), (STYLED, made)])
    }
}
fn number(b: &[u8]) -> usize {
    u32::from_le_bytes(b.try_into().unwrap()) as usize
}
fn hex(n: usize) -> String {
    (n as u32).to_le_bytes().iter().map(|b| format!(r"\x{b:02x}")).collect()
}
fn one(v: &[usize], what: &str) -> Result<usize> {
    if let [x] = v {
        Ok(*x)
    } else {
        bail!("found {} {what}", v.len())
    }
}

pub fn find(pe: &Pe) -> Result<Extension> {
    let l = Look { pe };
    let mut h = l.header().context("names of authors")?;
    // Without these, only replies stay as they are.
    match l.replies(&h) {
        Ok(c) => h.calls.extend(c),
        Err(e) => eprintln!("ShowMeYourName in replies: {e:#}"),
    }
    let (mut code, slots) = code();
    for (i, n) in h.numbers.iter().enumerate() {
        code[slots + (NUMBERS + i) * 8..][..8].copy_from_slice(&(*n as u64).to_le_bytes())
    }
    let mut functions: Vec<(usize, usize)> = h.helpers.iter().enumerate().map(|(i, f)| (slots + (HELPERS + i) * 8, *f)).collect();
    functions.push((slots + PUT * 8, h.put));
    let mut calls = vec![];
    for (part, call) in h.calls {
        functions.push((slots + slot(part) * 8, l.target(call)?));
        calls.push((
            Patch { what: "names of authors".into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("code")?.into(), new: vec![] },
            at(PARTS[part] as *const () as _),
        ));
    }
    Ok(Extension::hooks(code, slots, functions, calls))
}

/// What's in the shared memory. `at` is 0 without the hook.
#[derive(Default)]
pub struct Names {
    at: usize,
    pid: u32,
    used: HashSet<usize>,
    known: HashMap<u64, (usize, Vec<u8>)>,
    end: usize,
    look: [u8; 5],
    streamer: bool,
    dm: bool,
}

impl Names {
    pub fn new(at: usize, pid: u32) -> Self {
        Self { at, pid, ..Default::default() }
    }
    pub fn on(&self) -> bool {
        self.at != 0
    }
    /// What has to be written where for somebody's names, if they're new: the names, and then who has them.
    fn set(&mut self, id: u64, names: Vec<u8>) -> Option<[(usize, Vec<u8>); 2]> {
        let old = self.known.get(&id);
        if id == 0 || old.is_some_and(|o| o.1 == names) || self.end + names.len() > SIZE {
            return None;
        }
        let slot = match old {
            Some(o) => o.0,
            None => {
                let h = (id.wrapping_mul(HASH) >> 48) as usize;
                (0..NEAR).map(|i| (h + i) % SLOTS).find(|s| !self.used.contains(s))?
            }
        };
        let to = TEXTS + self.end;
        self.end += names.len();
        self.used.insert(slot);
        self.known.insert(id, (slot, names.clone()));
        Some([(to, names), (TABLE + slot * 16, [id, to as u64].iter().flat_map(|n| n.to_le_bytes()).collect())])
    }
    /// Writes what changed since the last time.
    pub fn update(&mut self, st: &mut State, s: &Settings) {
        let who = std::mem::take(&mut st.renamed);
        if self.at == 0 {
            return;
        }
        for id in who {
            let Some(n) = st.users.get(&id).and_then(|u| names(u, st.nicknames.get(&id))) else { continue };
            for (o, b) in self.set(id.parse().unwrap_or(0), n).into_iter().flatten() {
                launch::poke(self.pid, self.at + o, &b)
            }
        }
        self.dm = st.dm;
        self.style(s);
    }
    pub fn style(&mut self, s: &Settings) {
        let l = look(s, self.streamer, self.dm);
        if self.at != 0 && l != self.look {
            self.look = l;
            launch::poke(self.pid, self.at, &l)
        }
    }
    pub fn streamer(&mut self, on: bool, s: &Settings) {
        self.streamer = on;
        self.style(s)
    }
}
fn look(s: &Settings, streamer: bool, dm: bool) -> [u8; 5] {
    let mode = ["user-nick", "nick-user", "user", "nick"].iter().position(|m| *m == s.name_mode).unwrap_or(0);
    let friends = match &*s.friend_nicknames {
        "always" => 1,
        "fallback" => 2,
        _ => dm as u8,
    };
    [s.plugins.show_me_your_name as u8, mode as u8, s.display_names as u8 + 2 * streamer as u8, friends, s.names_in_replies as u8]
}
/// How much wider a letter is in each font for names than in Discord's own, in 256ths of a space. The one narrower font has more room.
const WIDER: [u8; 13] = [0, 0, 0, 76, 0, 0, 40, 76, 84, 0, 22, 0, 44];
/// Somebody's names: how long each is, how wide the font is, then all of them. The username, the display name, both as streamer mode shows
/// them, and what you call that friend. Webhooks have another name in every message.
fn names(u: &User, friend: Option<&String>) -> Option<Vec<u8>> {
    if u.webhook || u.username.is_empty() {
        return None;
    }
    let name = u.name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&u.username);
    let short = |n: &str| n.chars().take(1).chain(['…']).collect::<String>();
    let all = [u.username.clone(), name.into(), short(&u.username), short(name), friend.cloned().unwrap_or_default()];
    if all.iter().any(|n| n.len() > LONGEST) {
        return None;
    }
    Some(all.iter().map(|n| n.len() as u8).chain([WIDER.get(u.font as usize).copied().unwrap_or(0)]).chain(all.iter().flat_map(|n| n.bytes())).collect())
}

/// Whether Discord's streamer mode is on. It keeps that in a file.
pub fn streaming(file: &Path) -> bool {
    let read = || serde_json::from_slice::<serde_json::Value>(&std::fs::read(file).ok()?).ok();
    let Some(v) = read().and_then(|v| v.get("StreamerModeStore").cloned()) else { return false };
    v.as_str().and_then(|t| serde_json::from_str(t).ok()).unwrap_or(v)["enabled"] == true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    // Every function of Discord's is `stand(its arguments, which one)`, and leaves nothing in the registers and the
    // stack it may change. `cc_author_call` calls ours with ten arguments and rbx, and checks what must stay.
    core::arch::global_asm!(r#"
    .globl cc_author_stands
    .globl cc_author_call
    .p2align 4
    cc_author_stands:
    .irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21
    .p2align 4
        mov [rsp+16], rdx
        mov eax, \n
        jmp 77f
    .endr
    77: mov [rsp+8], rcx
        mov [rsp+24], r8
        mov [rsp+32], r9
        lea rcx, [rsp+8]
        mov edx, eax
        sub rsp, 0x28
        call {stand}
        add rsp, 0x28
        movabs rcx, 0xdeadbeefdeadbeef
        mov rdx, rcx
        mov r8, rcx
        mov r9, rcx
        mov r10, rcx
        mov r11, rcx
        mov [rsp+8], rcx
        mov [rsp+16], rcx
        mov [rsp+24], rcx
        mov [rsp+32], rcx
        movq xmm0, rcx
        movaps xmm1, xmm0
        movaps xmm2, xmm0
        movaps xmm3, xmm0
        movaps xmm4, xmm0
        movaps xmm5, xmm0
        ret
    // (&(function, rsi), ten arguments, rbx, &how many registers changed)
    cc_author_call:
        push rbx
        push rsi
        push rdi
        push rbp
        push r12
        push r13
        push r14
        push r15
        sub rsp, 0x78
        mov rax, [rcx+8]
        mov [rsp+0x68], rax
        mov [rsp+0x58], r8
        mov [rsp+0x60], r9
        mov rax, [rcx]
        mov rbx, r8
        mov r10, rdx
        lea rsi, [rdx+32]
        lea rdi, [rsp+0x20]
        mov ecx, 6
        rep movsq
        mov rcx, [r10]
        mov rdx, [r10+8]
        mov r8, [r10+16]
        mov r9, [r10+24]
        mov rsi, [rsp+0x68]
        mov edi, 0x52
        mov ebp, 0x53
        mov r12d, 0x54
        mov r13d, 0x55
        mov r14d, 0x56
        mov r15d, 0x57
        call rax
        xor ecx, ecx
        xor edx, edx
    .macro cc_same r, v
        cmp \r, \v
        setne dl
        add ecx, edx
    .endm
        cc_same rbx, [rsp+0x58]
        cc_same rsi, [rsp+0x68]
        cc_same rdi, 0x52
        cc_same rbp, 0x53
        cc_same r12, 0x54
        cc_same r13, 0x55
        cc_same r14, 0x56
        cc_same r15, 0x57
        mov rdx, [rsp+0x60]
        mov [rdx], rcx
        add rsp, 0x78
        pop r15
        pop r14
        pop r13
        pop r12
        pop rbp
        pop rdi
        pop rsi
        pop rbx
        ret
    "#, stand = sym stand);
    extern "win64" {
        fn cc_author_call(f: *const u8, a: *const u64, rbx: u64, changed: *mut u64) -> u64;
    }
    extern "C" {
        static cc_author_stands: u8;
    }

    /// What a function got: which one, its arguments, and the text among them.
    type Seen = (usize, [u64; 10], String);
    thread_local! { static SEEN: RefCell<Vec<Seen>> = const { RefCell::new(vec![]) }; }

    fn arc(t: &str) -> *mut u64 {
        let mut v = vec![0u64; 2 + t.len().div_ceil(8) + 1];
        (v[0], v[1]) = (1, 1);
        let p = v.leak().as_mut_ptr();
        unsafe { std::ptr::copy_nonoverlapping(t.as_ptr(), p.add(2) as *mut u8, t.len()) }
        p
    }
    unsafe fn text(p: *const u8, n: u64) -> String {
        String::from_utf8(std::slice::from_raw_parts(p, n as usize).to_vec()).unwrap()
    }
    /// Discord's texts: up to 23 bytes inside, or a counted one.
    unsafe fn small(out: *mut u8, t: &str) {
        if t.len() < 24 {
            *out = t.len() as u8;
            std::ptr::copy_nonoverlapping(t.as_ptr(), out.add(1), t.len())
        } else {
            *out = 0x19;
            (out.add(8) as *mut u64).write_unaligned(arc(t) as u64);
            (out.add(16) as *mut u64).write_unaligned(t.len() as u64)
        }
    }
    unsafe fn read(p: *const u8) -> String {
        if *p < 24 {
            return text(p.add(1), *p as u64);
        }
        assert_eq!(*p, 0x19);
        text(((p.add(8) as *const u64).read_unaligned() + 16) as *const u8, (p.add(16) as *const u64).read_unaligned())
    }
    unsafe fn string(p: *const u64) -> String {
        text(*p.add(1) as _, *p.add(2))
    }
    unsafe extern "win64" fn stand(a: *const u64, which: u32) -> u64 {
        assert_eq!(a as usize % 16, 0, "the stack isn't aligned in {which}");
        let mut args = [0; 10];
        std::ptr::copy_nonoverlapping(a, args.as_mut_ptr(), if matches!(which, 2 | 5 | 6) { 10 } else { 4 });
        let (mut r, mut t) = (args[0], String::new());
        match which {
            3 => t = read(args[1] as _),
            17 => t = read(args[2] as _),
            5 | 6 => t = text((args[2] + 16) as _, args[3]),
            18 => t = string(args[1] as _),
            19 => {
                let a = args[2] as *const [u64; 2];
                assert_eq!(((*a)[1], args[1]), (0x456, 0x123));
                t = format!("@{}", string(*((*a)[0] as *const *const u64)))
            }
            20 => t = string(args[1] as _),
            7 => r = 900 + 10 * SEEN.with_borrow(|s| s.iter().filter(|s| s.0 == 7).count() as u64),
            8 => assert_eq!(args[1] as u8, 1),
            10 => {
                t = text(args[1] as _, args[2]);
                small(args[0] as _, &t)
            }
            11 => r = arc(&"?".repeat(args[0] as usize)) as u64,
            _ => {}
        }
        SEEN.with_borrow_mut(|s| s.push((which as usize, args, t)));
        r
    }

    struct Code {
        at: *mut u8,
        room: Vec<u64>,
        theme: Vec<u32>,
        wider: std::cell::Cell<usize>,
    }
    const MUTED: u32 = 0x9495_9cff;
    impl Code {
        fn new() -> Self {
            use windows_sys::Win32::System::Memory::*;
            let (mut c, slots) = code();
            let room = vec![0u64; ROOM / 8];
            let mut n = [0u64; 22];
            for (i, n) in n.iter_mut().enumerate() {
                *n = (&raw const cc_author_stands) as u64 + i as u64 * 16
            }
            (n[0], n[14], n[15], n[16]) = (room.as_ptr() as u64, 8, 32, 12);
            for (i, n) in n.iter().enumerate() {
                c[slots + i * 8..][..8].copy_from_slice(&n.to_le_bytes())
            }
            unsafe {
                let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
                std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
                Self { at, room, theme: vec![1, 2, 3, MUTED], wider: Default::default() }
            }
        }
        fn write(&mut self, o: usize, b: &[u8]) {
            unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), (self.room.as_mut_ptr() as *mut u8).add(o), b.len()) }
        }
        fn call(&self, part: usize, a: [u64; 10]) -> (u64, Vec<Seen>) {
            self.call_with(part, a, self.theme.as_ptr() as u64, 0x51)
        }
        fn call_with(&self, part: usize, a: [u64; 10], rbx: u64, rsi: u64) -> (u64, Vec<Seen>) {
            let mut changed = 9;
            let f = [self.at as u64 + at(PARTS[part] as *const () as _) as u64, rsi];
            let r = unsafe { cc_author_call(f.as_ptr() as _, a.as_ptr(), rbx, &mut changed) };
            assert_eq!(changed, 0);
            (r, SEEN.take())
        }
        /// Draws an author like Discord does: the texts it ends up with, with their colours.
        fn draw(&self, id: u64, name: &str, styled: bool) -> String {
            let n = arc(name);
            let row = [0, n as u64, name.len() as u64, 0, 77, id];
            let rows = [row.as_ptr() as u64];
            let mut a = [rows.as_ptr() as u64, 2, 3, 4, 5, 6, 7, 8, 9, 10];
            let (r, seen) = self.call(0, a);
            assert!(r == a[0] && seen[0].0 == 1 && seen[0].1[1..4] == a[1..4]);
            let mut out = String::new();
            if styled {
                for part in [4, 5] {
                    unsafe { *n += 1 }
                    a[2..4].copy_from_slice(&[n as u64, name.len() as u64]);
                    let (_, mut seen) = self.call(part, a);
                    let (which, got, t) = seen.pop().unwrap();
                    assert_eq!(which, part + 1);
                    assert!(got[..2] == a[..2] && got[4..] == a[4..]);
                    // The function got one name to drop: the same one, or another one of which there's only that.
                    if got[2] == n as u64 {
                        assert_eq!(unsafe { *n }, 2);
                        unsafe { *n -= 1 }
                    } else {
                        assert_eq!(unsafe { (*n, *(got[2] as *const u64)) }, (1, 1))
                    }
                    out = t;
                }
            }
            unsafe { *n += 1 }
            (a[0], a[1], a[2], a[3]) = (77, n as u64, name.len() as u64, 4);
            let (_, seen) = self.call(1, a);
            assert!(seen.len() == 1 && seen[0].0 == 2 && seen[0].1 == a);
            if !styled {
                let mut t = [0u64; 3];
                unsafe { small(t.as_mut_ptr() as _, name) }
                let long = (name.len() > 23).then_some(t[1] as *mut u64);
                if let Some(p) = long {
                    unsafe { *p += 1 }
                }
                let mut b = a;
                (b[0], b[1]) = (500, t.as_ptr() as u64);
                let (r, seen) = self.call(2, b);
                let (which, got, t) = seen.last().unwrap();
                assert_eq!((r, *which, got[0]), (500, 3, 500));
                if let Some(p) = long {
                    assert_eq!(unsafe { *p }, 1 + (got[1] == b[1]) as u64)
                }
                out = t.clone();
            }
            (a[0], a[1]) = (400, 500);
            let (r, mut seen) = self.call(if styled { OWN_STYLE } else { 3 }, a);
            assert_eq!(r, 400);
            // A styled name with a second one also gets the copy of both that's measured.
            let copy = (styled && seen.len() > 1).then(|| seen.drain(..3).collect::<Vec<_>>());
            if seen.len() == 1 {
                assert_eq!((seen[0].0, &seen[0].1[..2]), (4, &[400, 500][..]))
            } else {
                // A line (900) with the name (500) and then the second one (910), in what the name was for (400).
                assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), [7, 8, 12, 13, 4, 7, 8, 9, 10, 3, 4, 4]);
                assert_eq!([1, 2, 3].map(|i| seen[i].1[0]), [900; 3]);
                assert_eq!([4, 10, 11].map(|i| [seen[i].1[0], seen[i].1[1]]), [[900, 500], [900, 910], [400, 900]]);
                assert_eq!((seen[6].1[0], seen[7].1[0], seen[7].1[1] as u32, seen[9].1[0]), (910, 910, MUTED, 910));
                out += &format!("|{}", seen[9].2);
            }
            if let Some(mut c) = copy {
                let whole = c[1].2.trim_end_matches('\u{a0}').len();
                self.wider.set((c[1].2.len() - whole) / 2);
                c[1].2.truncate(whole);
                assert_eq!((c[0].0, c[1].0, c[1].1[1], &c[1].2, c[2].0, c[2].1[0], c[2].1[1]), (10, 17, 77, &out.replace('|', ""), 21, 400, c[1].1[0]))
            }
            if !styled {
                // What's measured is everything that's drawn. The second time, nothing is left from the first.
                for want in [out.replace('|', ""), name.into()] {
                    let mut t = [0u64; 3];
                    unsafe { small(t.as_mut_ptr() as _, name) }
                    let long = (name.len() > 23).then_some(t[1] as *mut u64);
                    if let Some(p) = long {
                        unsafe { *p += 1 }
                    }
                    let mut b = a;
                    (b[0], b[1], b[2]) = (600, 601, t.as_ptr() as u64);
                    let (r, seen) = self.call(PROBE, b);
                    let (which, got, t) = seen.last().unwrap();
                    assert_eq!((r, *which, got[0], got[1], t), (600, 17, 600, 601, &want));
                    if let Some(p) = long {
                        assert_eq!(unsafe { *p }, 1 + (got[2] == b[2]) as u64)
                    }
                }
            }
            // Nothing is left for the next one.
            assert_eq!(self.call(3, a).1.len(), 1);
            out
        }
        /// Draws the name in a reply, in one of the three ways (a text, an element, one that was made before).
        fn reply(&self, id: Option<u64>, name: &str, at: bool, way: usize) -> String {
            let (before, data) = (self.room[2..0xd4].to_vec(), [0xff00 + id.is_some() as u64, id.unwrap_or(5)]);
            let s = [name.len() as u64, name.as_ptr() as u64, name.len() as u64];
            let (cell, theme) = (s.as_ptr() as u64, self.theme.as_ptr() as u64);
            let args = [&raw const cell as u64, 0x456];
            let a = if at { [700, 0x123, args.as_ptr() as u64, 4, 5, 6, 7, 8, 9, 10] } else { [700, cell, 3, 4, 5, 6, 7, 8, 9, 10] };
            let (r, seen) = self.call_with(REPLIES + at as usize, a, data.as_ptr() as u64, 0x51);
            assert_eq!((r, seen.len(), seen[0].0, seen[0].1[0]), (700, 1, 18 + at as usize, 700));
            // Nothing changed for the author that's being drawn.
            assert_eq!(self.room[2..0xd4], before);
            let mut out = seen[0].2.clone();
            let first = out.clone();
            let t = [first.len() as u64, first.as_ptr() as u64, first.len() as u64];
            let (part, what) = if way == 0 { (REPLIES + 2, t.as_ptr() as u64) } else { (STYLED, 500) };
            let mut b = a;
            (b[0], b[1]) = (400, what);
            let (r, seen) = self.call_with(part, b, 0, theme);
            assert_eq!(r, 400);
            let adds = if way == 0 { 20 } else { 4 };
            if seen.len() == 1 {
                assert_eq!((seen[0].0, &seen[0].1[..2]), (adds, &[400, what][..]))
            } else {
                // The element (400) becomes a line with the name and then the second one (900).
                assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), [12, 13, adds, 7, 8, 9, 10, 3, 4]);
                assert_eq!([0, 1, 2, 8].map(|i| seen[i].1[0]), [400; 4]);
                assert_eq!((seen[2].1[1], seen[8].1[1]), (what, 900));
                assert_eq!((seen[4].1[0], seen[5].1[0], seen[5].1[1] as u32, seen[7].1[0]), (900, 900, MUTED, 900));
                out += &format!("|{}", seen[7].2);
            }
            // Nothing is left for the next one.
            assert_eq!(self.call_with(part, b, 0, theme).1.len(), 1);
            out
        }
    }

    fn user(username: &str, name: &str) -> User {
        User { username: username.into(), name: Some(name.to_string()).filter(|n| !n.is_empty()), ..Default::default() }
    }
    const BOB: u64 = 175_928_847_299_117_063;

    #[test]
    fn authors_have_the_names_of_the_mode() {
        let (mut c, mut n) = (Code::new(), Names::default());
        let long = "a_username_of_thirty_two_letters";
        let friend = "Bestie".to_string();
        for (id, u, f) in [
            (BOB, user("bob", "Bobby"), None),
            (2, user(long, ""), None),
            (3, user("kaede", "Kaede"), None),
            (4, user("pal", "Paul"), Some(&friend)),
            (5, user("zoë", "ÉMILE"), None),
        ] {
            for (o, b) in n.set(id, names(&u, f).unwrap()).unwrap() {
                c.write(o, &b)
            }
        }
        let s = |mode: &str| {
            let mut s = Settings { name_mode: mode.into(), ..Default::default() };
            s.plugins.show_me_your_name = true;
            s
        };
        let server = "A nickname that is longer than what fits";
        for styled in [false, true] {
            let mut all = |s: &Settings, streamer: bool, dm: bool, who: &[(u64, &str, &str)]| {
                c.write(0, &look(s, streamer, dm));
                for (id, name, want) in who {
                    assert_eq!(c.draw(*id, name, styled), want.replace('_', "\u{a0}").replace("%", long), "{} {id} {name}", s.name_mode)
                }
            };
            all(
                &s("user-nick"),
                false,
                false,
                &[
                    (BOB, "Boss", "bob|_(Boss)"),
                    (BOB, "BOB", "BOB"),
                    (BOB, server, &format!("bob|_({server})")),
                    (2, "Boss", "%|_(Boss)"),
                    (3, "Kaede", "Kaede"),
                    (3, "Kaedf", "kaede|_(Kaedf)"),
                    (3, "Kaed", "kaede|_(Kaed)"),
                    (99, "Boss", "Boss"),
                    (0, "Boss", "Boss"),
                    (4, "Paul", "pal|_(Paul)"),
                    (BOB, &"x".repeat(200), &format!("bob|_({})", "x".repeat(200))),
                    (BOB, &"x".repeat(201), &"x".repeat(201)),
                ],
            );
            all(
                &s("nick-user"),
                false,
                false,
                &[(BOB, "Boss", "Boss|_(bob)"), (BOB, "bob", "bob"), (BOB, server, &format!("{server}|_(bob)")), (2, server, &format!("{server}|_(%)"))],
            );
            all(&s("user"), false, false, &[(BOB, "Boss", "bob"), (3, "Kaede", "kaede"), (2, server, "%"), (99, server, server)]);
            all(&s("nick"), false, false, &[(BOB, "Boss", "Boss"), (4, "Paul", "Paul")]);
            // Streamer mode, and display names.
            all(&s("user-nick"), true, false, &[(BOB, "Boss", "b…|_(Boss)"), (3, "Kaede", "k…|_(Kaede)")]);
            let d = Settings { display_names: true, ..s("nick-user") };
            all(&d, false, false, &[(BOB, "Boss", "Boss|_(Bobby)"), (BOB, "Bobby", "Bobby"), (2, "Boss", "Boss|_(%)"), (5, "Zoe", "Zoe|_(ÉMILE)")]);
            all(&d, true, false, &[(BOB, "Boss", "Boss|_(B…)"), (5, "Zoe", "Zoe|_(É…)")]);
            // Friends.
            all(&s("nick"), false, true, &[(4, "Paul", "Bestie"), (BOB, "Boss", "Boss")]);
            all(
                &Settings { friend_nicknames: "always".into(), ..s("user-nick") },
                false,
                false,
                &[(4, "Server", "pal|_(Bestie)"), (BOB, "Boss", "bob|_(Boss)")],
            );
            all(
                &Settings { friend_nicknames: "fallback".into(), ..s("nick-user") },
                false,
                false,
                &[(4, "Server", "Server|_(pal)"), (4, "Paul", "Bestie|_(pal)")],
            );
            let mut off = s("user-nick");
            off.plugins.show_me_your_name = false;
            all(&off, false, false, &[(BOB, "Boss", "Boss")]);
        }
        // A name that isn't the message's.
        c.write(0, &look(&s("user"), false, false));
        assert_eq!(c.draw(BOB, "Boss", false), "bob");
        let mut a = [77, arc("Boss") as u64, 4, 0, 0, 0, 0, 0, 0, 0];
        c.call(1, a);
        assert_eq!(c.room[5..7], [0, 0]);
        let row = [0, a[1], 4, 0, 78, BOB];
        let rows = [row.as_ptr() as u64];
        c.call(0, [rows.as_ptr() as u64, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        a[0] = 77;
        c.call(1, a);
        assert_eq!(c.room[5..7], [0, 0]);
    }
    #[test]
    fn names_in_wide_fonts_keep_their_distance() {
        let (mut c, mut n) = (Code::new(), Names::default());
        let mut s = Settings { name_mode: "nick-user".into(), ..Default::default() };
        s.plugins.show_me_your_name = true;
        c.write(0, &look(&s, false, false));
        let long = "x".repeat(200);
        for font in [0u8, 3, 4, 8, 11, 12, 13, 255] {
            for (o, b) in n.set(BOB, names(&User { font, ..user("bob", "Bobby") }, None).unwrap()).into_iter().flatten() {
                c.write(o, &b)
            }
            let wide = WIDER.get(font as usize).map_or(0, |w| *w as usize);
            for (name, letters) in [("Boss", 4), ("Nicest Kaede", 12), ("Zoë", 2), ("かえで", 0), (&*long, 200)] {
                assert_eq!(c.draw(BOB, name, true), format!("{name}|\u{a0}(bob)"));
                assert_eq!(c.wider.get(), (letters * wide).div_ceil(256).min(48), "{font} {name}");
                assert_eq!(c.draw(BOB, name, false), format!("{name}|\u{a0}(bob)"));
            }
        }
    }
    #[test]
    fn replies_have_them_only_when_asked_for() {
        let (mut c, mut n) = (Code::new(), Names::default());
        for (id, u) in [(BOB, user("bob", "Bobby")), (3, user("kaede", "Kaede"))] {
            for (o, b) in n.set(id, names(&u, None).unwrap()).unwrap() {
                c.write(o, &b)
            }
        }
        let long = "A nickname that is longer than what fits".repeat(5);
        for (on, replies, mode) in [
            (true, true, "user-nick"),
            (true, true, "nick-user"),
            (true, true, "user"),
            (true, true, "nick"),
            (true, false, "user-nick"),
            (false, true, "user-nick"),
        ] {
            let mut s = Settings { name_mode: mode.into(), names_in_replies: replies, ..Default::default() };
            s.plugins.show_me_your_name = on;
            c.write(0, &look(&s, false, false));
            for (at, way) in (0..6).map(|i| (i > 2, i % 3)) {
                // An author who's half drawn meanwhile.
                c.write(0x10, &[7; 0x690]);
                for (id, name, both) in [
                    (Some(BOB), "Boss", true),
                    (Some(BOB), &*long, true),
                    (Some(BOB), "BOB", false),
                    (Some(3), "Kaede", false),
                    (Some(99), "Boss", false),
                    (None, "Boss", false),
                ] {
                    let want = match mode {
                        _ if !on || !replies || !both && mode != "user" => name.into(),
                        "user-nick" => format!("bob|\u{a0}({name})"),
                        "nick-user" => format!("{name}|\u{a0}(bob)"),
                        "nick" => name.into(),
                        _ => match id {
                            Some(BOB) => "bob".into(),
                            Some(3) => "kaede".into(),
                            _ => name.to_string(),
                        },
                    };
                    assert_eq!(c.reply(id, name, at, way), format!("{}{want}", if at { "@" } else { "" }), "{mode} {id:?}");
                }
                c.write(0x10, &[0; 0x690]);
                assert_eq!(c.draw(BOB, "Boss", false).contains("bob"), on && mode != "nick");
            }
        }
    }
    #[test]
    fn everybody_is_found_and_new_names_do_not_move_old_ones() {
        let (mut c, mut n) = (Code::new(), Names::default());
        let mut s = Settings { name_mode: "user".into(), ..Default::default() };
        s.plugins.show_me_your_name = true;
        c.write(0, &look(&s, false, false));
        let id = |i: u64| 1_200_000_000_000_000_000 + (i << 22);
        for i in 0..30_000 {
            for (o, b) in n.set(id(i), names(&user(&format!("u{i}"), ""), None).unwrap()).unwrap() {
                c.write(o, &b)
            }
        }
        for i in (0..30_000).step_by(97) {
            assert_eq!(c.draw(id(i), "x", false), format!("u{i}"))
        }
        assert!(n.set(id(5), names(&user("u5", ""), None).unwrap()).is_none());
        let before = n.end;
        let [names_at, who_at] = n.set(id(5), names(&user("new", ""), None).unwrap()).unwrap();
        assert!(names_at.0 == TEXTS + before && who_at.1.len() == 16);
        for (o, b) in [names_at, who_at] {
            c.write(o, &b)
        }
        assert_eq!(c.draw(id(5), "x", false), "new");
        // When it's full, those who aren't in it keep Discord's names.
        n.end = SIZE - 4;
        assert!(n.set(1, names(&user("a", ""), None).unwrap()).is_none() && n.set(0, vec![0; 5]).is_none());
    }
    #[test]
    fn only_people_whose_names_changed_are_written() {
        let mut st = State::default();
        let took = |st: &mut State| {
            let mut v: Vec<_> = std::mem::take(&mut st.renamed).into_iter().collect();
            v.sort();
            v
        };
        st.note_user(&json!({ "id": "2", "username": "bob", "global_name": "Bobby" }));
        assert_eq!(took(&mut st), ["2"]);
        st.note_user(&json!({ "id": "2", "username": "bob", "global_name": "Bobby" }));
        st.note_user(&json!({ "id": "2", "username": "bob" }));
        assert!(took(&mut st).is_empty());
        st.note_relation(&json!({ "id": "2", "type": 1, "nickname": "Pal" }));
        assert_eq!((took(&mut st), st.nicknames["2"].as_str()), (vec!["2".to_string()], "Pal"));
        st.note_relation(&json!({ "id": "2", "type": 1 }));
        st.note_relation(&json!({ "id": "2", "type": 1, "nickname": null }));
        assert_eq!((took(&mut st), st.nicknames.len()), (vec!["2".to_string()], 0));
        st.note_user(&json!({ "id": "9", "username": "Hook", "discriminator": "0000" }));
        assert!(names(&st.users["9"], None).is_none() && names(&st.users["2"], None).is_some());
        assert!(names(&user(&"x".repeat(201), ""), None).is_none());
    }
    #[test]
    fn streamer_mode_is_read_from_discords_file() {
        let f = std::env::temp_dir().join(format!("cutecord-prefs-{}", std::process::id()));
        for (t, on) in [
            (r#"{"StreamerModeStore":"{\"enabled\":true,\"x\":1}"}"#, true),
            (r#"{"StreamerModeStore":"{\"enabled\":false}"}"#, false),
            (r#"{"StreamerModeStore":{"enabled":true}}"#, true),
            (r#"{"a":"b"}"#, false),
            ("[]", false),
            ("{", false),
        ] {
            std::fs::write(&f, t).unwrap();
            assert_eq!(streaming(&f), on, "{t}");
        }
        let _ = std::fs::remove_file(&f);
        assert!(!streaming(&f));
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(Path::new(&p)).unwrap();
        let mut h = Look { pe: &pe }.header().unwrap();
        h.calls.extend(Look { pe: &pe }.replies(&h).unwrap());
        println!("{:x?} {:x?} {:x?}", h.calls.iter().map(|(p, c)| (*p, *c, Look { pe: &pe }.target(*c).unwrap())).collect::<Vec<_>>(), h.helpers, h.numbers);
        let mut x = find(&pe).unwrap();
        // For running it in an emulator.
        if let Some(to) = std::env::var_os("CUTECORD_TEST_OUT") {
            x.share(0x7000_0000_0000);
            let (b, p) = x.place(pe.base, pe.base + 0x3000_0000).unwrap();
            std::fs::write(to, json!({ "code": b, "patches": p }).to_string()).unwrap();
        }
        x.place(pe.base, pe.base + 0x3000_0000).unwrap();
    }
}
