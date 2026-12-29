//! RoleColorEverywhere: names in their role's colour, drawn by Discord itself.
//!
//! Each place gets our code in place of two calls Discord makes there: one that looks up the member (or role) the
//! place is about, to remember who that is, and one that is told a colour, to tell it another. Mentions know who
//! they are about, but not in which server; that's the one on screen. The colours are in memory shared with cutecord.
//!
//! Roles with more than one colour have a gradient, which Discord draws in chat and in the member list. Mentions have a
//! place for the colours of one; the other names become the element Discord has for such names.
use crate::{
    launch,
    scan::{Patch, Pe},
    settings::Settings,
    sidebar::Extension,
    state::{Guild, Json, State},
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::collections::{HashMap, HashSet};

/// The shared memory: which places are on, the server on screen, who each place is about, then the colours (key,
/// 0xrrggbbaa, number of the gradient or 0), then the gradients.
pub const ROOM: usize = GRADIENTS + MANY * GRADIENT;
const GUILD: usize = 8;
const TABLE: usize = 0x1000;
const SLOTS: usize = 1 << 17;
const NEAR: usize = 64;
const HASH: u64 = 0x9E37_79B9_7F4A_7C15;
const GRADIENTS: usize = TABLE + SLOTS * 16;
/// One gradient: its colours as Discord's Vec of hsla (0x18 bytes, for the list at 0x40), and from 0x28 as it has them
/// for mentions: 1, three times 0xrrggbb, how many.
const GRADIENT: usize = 128;
const MANY: usize = 4096;

// Everything here ends in a jump to Discord's function with its arguments as they were, except for the colour.
// The slots: the shared memory, then Discord's functions in the order they're used here, then what makes the colours
// of a role's mention in the message box, what makes a colour for that, where the id is in a user, which kind of text
// colour is one of your own, and what's needed for gradients: what copies a list of colours, makes a name of several
// colours, gets its parent ready, adds it, and says whether text has a fixed size; the heights of lines of small and
// normal text; and for names in voice: what sets a colour, makes text of several colours and adds that. Then Discord's
// functions for the last places here, and what makes text of a string and drops one.
core::arch::global_asm!(
    r#"
.globl cc_role
.globl cc_role_voter
.globl cc_role_reactor
.globl cc_role_voice
.globl cc_role_header
.globl cc_role_voter_text
.globl cc_role_reactor_text
.globl cc_role_voice_color
.globl cc_role_header_color
.globl cc_role_mention_back
.globl cc_role_mention_color
.globl cc_role_box
.globl cc_role_box_hovered
.globl cc_role_mention_gradient
.globl cc_role_header_text
.globl cc_role_voice_leaf
.globl cc_role_voice_other
.globl cc_role_voice_name
.globl cc_role_header_count
.globl cc_role_box_text
.globl cc_role_slots
.globl cc_role_end
.p2align 4
cc_role:
// Who: (.., user, whether there's a server, server)
cc_role_voter:
    mov rax, rdx
    lea r10, [rip+cc_role_slots+8]
    mov r11d, 4
    jmp 2f
// (.., the user's data, whether there's a server, server)
cc_role_reactor:
    mov rax, [rip+cc_role_slots+160]
    mov rax, [rdx+rax]
    lea r10, [rip+cc_role_slots+16]
    mov r11d, 3
    jmp 2f
// (.., .., whether there's a server, server, user)
cc_role_voice:
    mov rax, [rsp+0x28]
    lea r10, [rip+cc_role_slots+24]
    mov r11d, 2
    jmp 2f
// The name itself, which is drawn on its own: like the first
cc_role_voice_leaf:
    mov rax, rdx
    lea r10, [rip+cc_role_slots+120]
    mov r11d, 5
2:  push rcx
    movabs rcx, 0x9E3779B97F4A7C15
    imul rax, rcx
    xor rax, r9
    test r8b, 1
    jne 3f
    xor eax, eax
3:  mov rcx, [rip+cc_role_slots]
    mov [rcx+r11*8+16], rax
    pop rcx
    jmp [r10]
// Names in calls are drawn by the same function, but aren't in the list of channels.
cc_role_voice_other:
    mov rax, [rip+cc_role_slots]
    mov qword ptr [rax+56], 0
    jmp [rip+cc_role_slots+128]
// (name of the group, its length): a role's id, or something else
cc_role_header:
    push rcx
    push rdx
    xor eax, eax
2:  test rdx, rdx
    je 4f
    movzx r10d, byte ptr [rcx]
    sub r10d, 0x30
    cmp r10d, 9
    ja 3f
    lea rax, [rax+rax*4]
    lea rax, [r10+rax*2]
    inc rcx
    dec rdx
    jmp 2b
3:  xor eax, eax
4:  pop rdx
    pop rcx
    mov r10, [rip+cc_role_slots]
    mov [r10+24], rax
    jmp [rip+cc_role_slots+32]
// Texts: (style, kind of colour, colour, text, its length). With a gradient it's another element.
cc_role_voter_text:
    mov r11d, 4
    lea r10, [rip+cc_role_slots+40]
    jmp 2f
cc_role_reactor_text:
    mov r11d, 3
    lea r10, [rip+cc_role_slots+48]
2:  push r10
    call 6f
    je 3f
    mov r8d, eax
    mov edx, [rip+cc_role_slots+168]
    test r11, r11
    je 3f
    cmp qword ptr [rip+cc_role_slots+184], 0
    jne 4f
3:  pop r10
    jmp [r10]
4:  add rsp, 8
    sub rsp, 0x58
    mov byte ptr [rsp+0x20], 0x19
    mov [rsp+0x28], r9
    mov rax, [rsp+0x80]
    mov [rsp+0x30], rax
    mov [rsp+0x38], rcx
    mov [rsp+0x40], r11
    mov [rsp+0x48], r10
    call [rip+cc_role_slots+208]
    movzx r8d, al
    lea rcx, [rsp+0x20]
    mov rdx, [rsp+0x38]
    mov r9, [rsp+0x40]
    mov rax, [rsp+0x48]
    mov r10d, [rip+cc_role_slots+224]
    call 21f
    add rsp, 0x58
    ret
// (.., colour)
cc_role_voice_color:
    mov r11d, 2
    call 6f
    cmovne edx, eax
    jmp [rip+cc_role_slots+56]
cc_role_header_color:
    mov r11d, 1
    call 6f
    cmovne edx, eax
    jmp [rip+cc_role_slots+64]
// How many have the role, which is a text of its own behind the title: the same, but it's about something else.
cc_role_header_count:
    mov r11d, 1
    call 6f
    not r10
    jmp 2f
// The title in there: (parent, text). r14 says whether its size isn't fixed.
cc_role_header_text:
    mov r11d, 1
    call 6f
2:  test r11, r11
    je 3f
    cmp qword ptr [rip+cc_role_slots+184], 0
    jne 4f
3:  jmp [rip+cc_role_slots+112]
4:  sub rsp, 0x58
    mov [rsp+0x38], rdx
    mov [rsp+0x40], r11
    mov [rsp+0x48], r10
    call [rip+cc_role_slots+192]
    mov [rsp+0x30], rax
    movzx r8d, r14b
    xor r8d, 1
    mov rcx, [rsp+0x38]
    mov edx, 0x10
    mov r9, [rsp+0x40]
    mov rax, [rsp+0x48]
    mov r10d, [rip+cc_role_slots+216]
    call 21f
    mov rcx, [rsp+0x30]
    mov rdx, rax
    call [rip+cc_role_slots+200]
    add rsp, 0x58
    ret
// (where to, parent, text): in one colour that's set on the parent, which is where Discord sets the first one of several too.
cc_role_voice_name:
    mov r11d, 5
    call 6f
    jne 2f
    jmp [rip+cc_role_slots+136]
2:  sub rsp, 0xf8
    mov [rsp+0xe0], rcx
    mov [rsp+0xd8], rdx
    mov [rsp+0xd0], r8
    mov [rsp+0xc8], r11
    mov [rsp+0xc0], r10
    mov rcx, rdx
    mov r8d, eax
    call [rip+cc_role_slots+232]
    mov rdx, [rsp+0xc8]
    test rdx, rdx
    je 3f
    cmp qword ptr [rip+cc_role_slots+240], 0
    je 3f
    cmp qword ptr [rip+cc_role_slots+176], 0
    je 3f
    lea rcx, [rsp+0x50]
    call [rip+cc_role_slots+176]
    lea rcx, [rsp+0x68]
    mov rax, [rsp+0xc0]
    call 23f
    mov dword ptr [rsp+0x20], 0x10
    mov eax, [rip+cc_role_slots+216]
    mov [rsp+0x28], eax
    lea rax, [rsp+0x50]
    mov [rsp+0x30], rax
    mov dword ptr [rsp+0x38], 0
    mov dword ptr [rsp+0x40], 1
    lea rcx, [rsp+0x90]
    lea rdx, [rsp+0x68]
    mov r8, [rsp+0xd0]
    xor r9d, r9d
    call [rip+cc_role_slots+240]
    mov rcx, [rsp+0xe0]
    mov rdx, [rsp+0xd8]
    lea r8, [rsp+0x90]
    call [rip+cc_role_slots+248]
    add rsp, 0xf8
    ret
3:  mov rcx, [rsp+0xe0]
    mov rdx, [rsp+0xd8]
    mov r8, [rsp+0xd0]
    add rsp, 0xf8
    jmp [rip+cc_role_slots+136]
// Discord's element for a name in several colours: (the text, its style, whether its size is fixed, the gradient), what
// it's about in rax and the height of a line in r10d. Its own name and id have to be different for each on screen.
21: sub rsp, 0xd8
    mov [rsp+0x48], rcx
    mov [rsp+0x28], rdx
    mov [rsp+0x40], r8
    mov [rsp+0x30], r10
    mov qword ptr [rsp+0x20], 0
    lea rcx, [rsp+0xa8]
    mov [rsp+0x38], rcx
    mov byte ptr [rcx], 0xff
    lea rcx, [rsp+0x68]
    call 23f
    mov byte ptr [rsp+0x50], 16
    lea rcx, [rsp+0x51]
    mov edx, 16
22: mov r8d, eax
    and r8d, 15
    add r8d, 0x61
    mov [rcx], r8b
    inc rcx
    shr rax, 4
    dec edx
    jne 22b
    lea rcx, [rsp+0x90]
    mov rdx, r9
    call [rip+cc_role_slots+176]
    lea rcx, [rsp+0x50]
    lea rdx, [rsp+0x68]
    mov r8, [rsp+0x48]
    lea r9, [rsp+0x90]
    call [rip+cc_role_slots+184]
    add rsp, 0xd8
    ret
// An id at rcx: a number (rax) and a short text, "cutecord".
23: mov byte ptr [rcx], 5
    mov [rcx+8], rax
    movabs rdx, 0x726f636574756308
    mov [rcx+16], rdx
    mov byte ptr [rcx+24], 0x64
    ret
// (.., .., the colours of a gradient or none). There may be no mention in r12.
cc_role_mention_gradient:
    test r12, r12
    je 3f
    call 5f
    test r11, r11
    cmovne r8, r11
3:  jmp [rip+cc_role_slots+104]
cc_role_mention_back:
    call 5f
    cmovne edx, eax
    jmp [rip+cc_role_slots+72]
cc_role_mention_color:
    call 5f
    cmovne edx, eax
    jmp [rip+cc_role_slots+80]
// In the message box: (what's to have the colours of the mention of r12, app). Discord has other colours for one that's
// pointed at. With a colour, it's made by what does it for roles: (.., whether there's a colour and which, pointed at, app).
// The text is made right after these, so they also leave its gradient (or 0) and what it's about.
cc_role_box:
    xor r8d, r8d
    lea r9, [rip+cc_role_slots+88]
    jmp 2f
cc_role_box_hovered:
    mov r8d, 1
    lea r9, [rip+cc_role_slots+96]
2:  xor eax, eax
    mov r10, [rip+cc_role_slots]
    mov [r10+64], rax
    cmp byte ptr [r10], 0
    je 3f
    cmp qword ptr [r10+8], 0
    je 3f
    movabs rax, 0x9E3779B97F4A7C15
    imul rax, r12
    xor rax, [r10+8]
    call 7f
    jne 4f
3:  jmp [r9]
4:  sub rsp, 0x58
    mov [rsp+0x40], rcx
    mov [rsp+0x48], rdx
    mov [rsp+0x50], r8
    mov rcx, [rip+cc_role_slots]
    mov [rcx+64], r11
    mov [rcx+72], r10
    mov dword ptr [rsp+0x20], 1
    lea rcx, [rsp+0x24]
    mov edx, eax
    call [rip+cc_role_slots+152]
    mov rcx, [rsp+0x40]
    lea rdx, [rsp+0x20]
    mov r8, [rsp+0x50]
    mov r9, [rsp+0x48]
    call [rip+cc_role_slots+144]
    add rsp, 0x58
    ret
// The text of the mention that was just asked about, in the style it has there: (where to, text). The
// text is one that can grow, so as Discord does it, it's made into the usual kind and dropped.
cc_role_box_text:
    mov r10, [rip+cc_role_slots]
    xor r11d, r11d
    xchg r11, [r10+64]
    test r11, r11
    je 3f
    cmp qword ptr [rip+cc_role_slots+240], 0
    je 3f
    cmp qword ptr [rip+cc_role_slots+208], 0
    jne 4f
3:  jmp [rip+cc_role_slots+264]
4:  sub rsp, 0xd8
    mov [rsp+0xb8], rcx
    mov [rsp+0xb0], rdx
    mov [rsp+0xc0], r11
    mov rax, [r10+72]
    mov [rsp+0x90], rax
    lea rcx, [rsp+0x98]
    mov r8, [rdx+16]
    mov rdx, [rdx+8]
    call [rip+cc_role_slots+272]
    mov rcx, [rsp+0xb0]
    call [rip+cc_role_slots+280]
    lea rcx, [rsp+0x50]
    mov rdx, [rsp+0xc0]
    call [rip+cc_role_slots+176]
    lea rcx, [rsp+0x68]
    mov rax, [rsp+0x90]
    call 23b
    call [rip+cc_role_slots+208]
    movzx eax, al
    mov [rsp+0x40], eax
    mov dword ptr [rsp+0x38], 0
    lea rax, [rsp+0x50]
    mov [rsp+0x30], rax
    mov eax, [rip+cc_role_slots+224]
    mov [rsp+0x28], eax
    mov dword ptr [rsp+0x20], 0x13
    mov rcx, [rsp+0xb8]
    lea rdx, [rsp+0x68]
    lea r8, [rsp+0x98]
    xor r9d, r9d
    call [rip+cc_role_slots+240]
    add rsp, 0xd8
    ret
// The colour (eax, not zero if there is one) of the mention in r12, its gradient (r11) or 0, and the key (r10).
5:  xor eax, eax
    xor r11d, r11d
    cmp qword ptr [r12+16], 6
    jne 4f
    mov r10, [rip+cc_role_slots]
    cmp byte ptr [r10], 0
    je 4f
    cmp qword ptr [r10+8], 0
    je 4f
    movabs rax, 0x9E3779B97F4A7C15
    imul rax, [r12+24]
    xor rax, [r10+8]
    jmp 7f
// The same of who place r11 is about.
6:  xor eax, eax
    mov r10, [rip+cc_role_slots]
    cmp byte ptr [r10+r11], 0
    je 4f
    mov rax, [r10+r11*8+16]
7:  xor r11d, r11d
    test rax, rax
    je 4f
    push rcx
    push rdx
    movabs rcx, 0x9E3779B97F4A7C15
    imul rcx, rax
    shr rcx, 47
    mov edx, 64
2:  mov r11, rcx
    shl r11, 4
    mov r11, [r10+r11+0x1000]
    cmp r11, rax
    je 3f
    test r11, r11
    je 8f
    inc ecx
    and ecx, 0x1ffff
    dec edx
    jne 2b
8:  xor eax, eax
    xor r11d, r11d
    jmp 9f
3:  shl rcx, 4
    add rcx, r10
    mov r11d, [rcx+0x100c]
    and r11d, 0xfff
    je 2f
    shl r11, 7
    lea r11, [r10+r11+0x201000]
2:  mov r10, rax
    mov eax, [rcx+0x1008]
9:  pop rdx
    pop rcx
4:  test eax, eax
    ret
.p2align 3
cc_role_slots: .fill 36, 8, 0
cc_role_end:
"#
);
extern "C" {
    fn cc_role();
    fn cc_role_voter();
    fn cc_role_reactor();
    fn cc_role_voice();
    fn cc_role_header();
    fn cc_role_voter_text();
    fn cc_role_reactor_text();
    fn cc_role_voice_color();
    fn cc_role_header_color();
    fn cc_role_mention_back();
    fn cc_role_mention_color();
    fn cc_role_box();
    fn cc_role_box_hovered();
    fn cc_role_mention_gradient();
    fn cc_role_header_text();
    fn cc_role_voice_leaf();
    fn cc_role_voice_other();
    fn cc_role_voice_name();
    fn cc_role_header_count();
    fn cc_role_box_text();
    static cc_role_slots: u8;
    static cc_role_end: u8;
}
/// Our code by the slot of the function of Discord's it ends in.
const PARTS: [unsafe extern "C" fn(); 19] = [
    cc_role_voter,
    cc_role_reactor,
    cc_role_voice,
    cc_role_header,
    cc_role_voter_text,
    cc_role_reactor_text,
    cc_role_voice_color,
    cc_role_header_color,
    cc_role_mention_back,
    cc_role_mention_color,
    cc_role_box,
    cc_role_box_hovered,
    cc_role_mention_gradient,
    cc_role_header_text,
    cc_role_voice_leaf,
    cc_role_voice_other,
    cc_role_voice_name,
    cc_role_header_count,
    cc_role_box_text,
];
/// The slot of the function a part ends in: the first ones are together, the others are behind the rest.
fn slot(part: usize) -> usize {
    if part < 17 {
        1 + part
    } else {
        15 + part
    }
}
const ROLE: usize = 18;
const COLOR: usize = 19;
const ID: usize = 20;
const OWN: usize = 21;
const COPY: usize = 22;
const NAME: usize = 23;
const UNDER: usize = 24;
const ADD: usize = 25;
const FIXED: usize = 26;
const SMALL: usize = 27;
const NORMAL: usize = 28;
const SET: usize = 29;
const TEXT: usize = 30;
const PUT: usize = 31;
const MAKE: usize = 34;
const DROP: usize = 35;

fn at(p: *const u8) -> usize {
    p as usize - cc_role as *const () as usize
}
fn code() -> (Vec<u8>, usize) {
    unsafe { (std::slice::from_raw_parts(cc_role as *const () as *const u8, at(&raw const cc_role_end)).to_vec(), at(&raw const cc_role_slots)) }
}

/// What was found for one place: the calls (which part of ours, where the call is), numbers for the slots, and functions for them.
type Place = (Vec<(usize, usize)>, Vec<(usize, usize)>, Vec<(usize, usize)>);

struct Look<'a> {
    pe: &'a Pe,
}
impl<'a> Look<'a> {
    fn body(&self, f: usize) -> Result<(usize, &'a [u8])> {
        let (a, z) = self.pe.function_range(f)?;
        Ok((a, self.pe.bytes(a, z - a).context("no code")?))
    }
    /// The only match in the functions: where the match ends, and what its groups are.
    fn one(&self, fs: &[usize], re: &str, what: &str) -> Result<(usize, Vec<&'a [u8]>)> {
        let (re, mut v) = (Regex::new(&format!("(?s-u){re}"))?, vec![]);
        for f in fs {
            let (a, d) = self.body(*f)?;
            for c in re.captures_iter(d) {
                v.push((a + c.get(0).unwrap().end(), c.iter().skip(1).flatten().map(|g| g.as_bytes()).collect()))
            }
        }
        v.sort();
        v.dedup();
        if v.len() != 1 {
            bail!("found {} {what}", v.len())
        }
        Ok(v.remove(0))
    }
    /// The same for a match that ends with the first byte of a call: where that is.
    fn call(&self, fs: &[usize], re: &str, what: &str) -> Result<usize> {
        Ok(self.one(fs, &format!(r"{re}\xe8"), what)?.0 - 1)
    }
    /// Where a jump's or call's distance, which is the group that ends at `end`, goes.
    fn to(&self, end: usize) -> Result<usize> {
        self.target(end - 5)
    }
    fn target(&self, call: usize) -> Result<usize> {
        Ok((call + 5).wrapping_add(number(self.pe.bytes(call + 1, 4).context("no call")?) as i32 as isize as usize))
    }

    /// Text can have a colour of its own; which kind of colour that is.
    fn own(&self, text: usize) -> Result<usize> {
        let (a, d) = self.body(text)?;
        let mut v: Vec<usize> = vec![];
        // mov eax, [rdx + kind]; inc eax; lea rcx, [table]; movsxd rax, [rcx + rax * 4]; add rax, rcx; mov rcx, rdx; jmp rax
        let jump = Regex::new(r"(?s-u)\x8b\x42(.)\xff\xc0\x48\x8d\x0d(....)\x48\x63\x04\x81\x48\x01\xc8\x48\x89\xd1\xff\xe0")?;
        for i in memchr::memchr_iter(0xe8, d).filter(|i| i + 5 <= d.len()) {
            let Ok((b, x)) = self.target(a + i).and_then(|t| self.body(t)) else { continue };
            let Some(m) = jump.captures(x) else {
                continue;
            };
            let table = (b + m.get(2).unwrap().end()).wrapping_add(number(&m[2]) as i32 as isize as usize);
            // mov eax, [rcx + the number after the kind]
            v.extend(
                (1..16)
                    .filter(|k| {
                        self.pe.bytes(table + k * 4, 4).and_then(|o| self.pe.bytes(table.wrapping_add(number(o) as i32 as isize as usize), 3))
                            == Some(&[0x8b, 0x41, m[1][0] + 4])
                    })
                    .take(1)
                    .map(|k| k - 1),
            );
        }
        v.sort();
        v.dedup();
        let [k] = v[..] else { bail!("found {} kinds of text colour", v.len()) };
        Ok(k)
    }

    /// Who voted for an answer of a poll.
    fn voters(&self) -> Result<Place> {
        let fs = self.pe.users_of_file("poll_voters.rs")?;
        // mov rdx, user; mov r8, r14; mov r9, rdi: the name in the server; then a text with style 18 and no colour
        let who = self.call(&fs, r"\x4c\x89\xe2\x4d\x89\xf0(?:\x48\x8b\xbd....)?\x49\x89\xf9", "names of voters")?;
        let text = self.call(&[self.pe.function_start(who)?], r"\x66\xb9\x12\x00\x31\xd2\x49\x89.", "texts of voters")?;
        Ok((vec![(0, who), (4, text)], vec![(OWN, self.own(self.target(text)?)?)], vec![]))
    }
    /// Who reacted.
    fn reactors(&self) -> Result<Place> {
        let fs = self.pe.users_of(b"reactor-name")?;
        // lea r15, [r13 + id]; mov rdx, r15
        let id = self.one(&fs, r"\x4d\x8d\x7d(.)\x4c\x89\xfa\xe8", "ids of reactors")?.1[0][0];
        // mov rdx, r13; mov r8, rbx; mov r9, [rbp + server]
        let who = self.call(&fs, r"\x4c\x89\xea\x49\x89\xd8\x4c\x8b\x8d....", "names of reactors")?;
        let text = self.call(&fs, r"\x66\xb9\x13\x00\x31\xd2.{3}", "texts of reactors")?;
        // It may go through a function that's only a jump.
        let mut to = self.target(text)?;
        if self.pe.bytes(to, 1) == Some(&[0xe9]) {
            to = self.target(to)?
        }
        Ok((vec![(1, who), (5, text)], vec![(ID, id as usize), (OWN, self.own(to)?)], vec![]))
    }
    /// People in voice in the channel list.
    fn voice(&self) -> Result<Place> {
        // mov r8, [rbp + a]; mov r9, [rbp + a + 8]; mov [rsp + 0x20], rcx; lea rcx, [..]; mov rdx, r12
        let re = r"\x4c\x8b\x85(....)\x4c\x8b\x8d(....)(?:\xb0\x01(?:\x88\x85....)+)?\x48\x89\x4c\x24\x20\x48\x8d\x8d....\x4c\x89\xe2\xe8";
        let (end, g) = self.one(&self.pe.users_of_file("voice_rows.rs")?, re, "members in voice")?;
        if number(g[1]) != number(g[0]) + 8 {
            bail!("other members in voice")
        }
        // lea rcx, [r13 + ..]; add rcx, a colour of somebody speaking; jmp; the same for others; mov edx, [rcx]; mov rcx, rax
        let color = self.call(
            &self.pe.users_of(b"vu-username-text")?,
            r"\x48\x81\xc1....\xeb.\x49\x8d\x4d.\x48\x81\xc1....\x8b\x11(?:\xc6\x85....\x01)?\x48\x89\xc1",
            "colours in voice",
        )?;
        Ok((vec![(2, end - 1), (6, color)], vec![], vec![]))
    }
    /// The names of roles in the member list.
    fn headers(&self) -> Result<Place> {
        let mut fs = self.pe.users_of(b"CHANNEL_MEMBERS_A11Y_LABEL")?;
        // The group that isn't a role: mov eax, "memb"; xor eax, [r14]
        fs.retain(|f| self.body(*f).is_ok_and(|(_, d)| memchr::memmem::find(d, b"\xb8memb\x41\x33\x06").is_some()));
        // mov rcx, r14; mov rdx, rbx; mov r8, rsi; mov r9, rax
        let who = self.call(&fs, r"\x48\x83\xc0\x10\x4c\x89\xf1\x48\x89\xda\x49\x89\xf0\x49\x89\xc1", "names of roles")?;
        // mov eax, [rax + colour]; mov [rbp + s], eax; and mov rcx, rax; mov edx, [rbp + s]
        let s = self.one(&fs, r"\x8b\x80....\x89\x45(.)\x89\x45.", "colours of roles")?.1[0][0];
        let color = self.call(&fs, &format!(r"\x48\x89\xc1\x8b\x55\x{s:02x}"), "colours of roles")?;
        Ok((vec![(3, who), (7, color)], vec![], vec![]))
    }
    /// Mentions in messages.
    fn mentions(&self) -> Result<Place> {
        let fs = self.pe.users_of_file(r"discord-desktop-markup/src\chat\tree.rs")?;
        // lea rax, [r12 + 16]; mov rdi, [rax], and which kinds are mentions; Discord's blurple for the background; mov edx, [text]
        let re = concat!(
            r"\x49\x8d\x44\x24\x10\x48\x8b\x38\x48\x89\xf8\x48\x83\xe8\x02\xb9\x07\x00\x00\x00\x48\x0f\x42\xc1\x48\x83\xf8\x0e\x77.\xb9....\x48\x0f\xa3\xc1\x73.",
            r"(?:\xc6\x85....\x01)?\x48\x8b\x8d....\xba\xff\xf2\x65\x58(\xe8)....\x90.{0,40}?\x89\xc2\xe8....\x90.{0,16}?\x8b\x90....(?:\xc6\x85....\x01)?\x4c\x89\xf9\xe8"
        );
        let (end, _) = self.one(&fs, re, "backgrounds of mentions")?;
        let f = self.pe.function_start(end)?;
        let back = self.call(&[f], r"\xba\xff\xf2\x65\x58", "backgrounds of mentions")?;
        // cmp rax, 4; je: a user's, with mov rsi, [r12 + 24] for the id
        let (at, g) = self.one(&[f], r"\x48\x83\xe8\x02\xb9\x07\x00\x00\x00\x48\x0f\x42\xc1\x48\x83\xf8\x04\x0f\x84(....)", "kinds of mentions")?;
        let user = self.pe.bytes(at.wrapping_add(number(g[0]) as i32 as isize as usize), 0x20).context("no code")?;
        if memchr::memmem::find(user, &[0x49, 0x8b, 0x74, 0x24, 0x18]).is_none() {
            bail!("other mentions")
        }
        Ok((vec![(8, back), (9, end - 1)], vec![], vec![]))
    }
    /// Mentions of roles with a gradient have it for their text already: what makes it from the colours.
    fn mention_gradients(&self) -> Result<Place> {
        let fs = self.pe.users_of_file(r"discord-desktop-markup/src\chat\tree.rs")?;
        // lea rax, [r12 + 16]; cmp dword [rax], 12, in the same step for the same mention; .. lea rcx, [..]; mov rdx, [..]; lea r8, [..]; call; cmp qword [..], -2
        let re = r"\x4d\x85\xe4.{0,20}?\x49\x8d\x44\x24\x10\x83\x38\x0c.{0,1200}?\x48\x8d\x8d....\x48\x8b\x95....\x4c\x8d\x85....\xe8(....)\x90?\x48\x83\xbd....\xfe";
        let (end, _) = self.one(&fs, re, "gradients of mentions")?;
        let f = self.body(self.pe.function_start(end)?)?;
        let calls: Vec<usize> = Regex::new(r"(?s-u)\x4c\x8d\x85....\xe8....\x90?\x48\x83\xbd....\xfe")?
            .find_iter(f.1)
            .filter(|m| f.0 + m.end() == end)
            .map(|m| f.0 + m.start() + 7)
            .collect();
        let [call] = calls[..] else { bail!("gradients of mentions look different") };
        // mov eax, [r8 + 0x28]; cmp eax, -1; .. cmp eax, 1; .. movups xmm0, [r8 + 0x2c]
        let d = self.body(self.target(call)?)?.1;
        if !Regex::new(r"(?s-u)\x41\x8b\x40\x28\x83\xf8\xff.{2,6}\x83\xf8\x01.{2,12}\x41\x0f\x10\x40\x2c")?.is_match(d) {
            bail!("other gradients of mentions")
        }
        Ok((vec![(12, call)], vec![], vec![]))
    }
    /// What Discord makes names with a gradient of in the member list. Without it, names have their main colour.
    fn gradient_names(&self) -> Result<Place> {
        // There are two of these for two kinds of rows, which are the same.
        let fs = self.pe.users_of(b"member-role-name-gradient")?;
        let fs = fs.get(..1).context("no names with gradients")?;
        // mov rdx, r15; call; mov bl, [r15 + 0x18]; ..; mov rcx, r12; call: copies the colours, and gets the parent ready
        let g = self.one(fs, r"\x4c\x89\xfa\xe8(....)\x90?\x41\x8a\x5f\x18.{0,60}?\x4c\x89\xe1\xe8(....)", "colours of names with gradients")?;
        let (copy, under) = (self.to(self.after(fs[0], g.1[0])?)?, self.to(g.0)?);
        // [rsp + 0x40] = whether the size is fixed; 0x38: group; 0x20: kind; 0x30: height, 20.0; 0x28: style, 19; name; id; text; colours; call; mov rcx, r15; mov rdx, rax; call
        let re = concat!(
            r"\x88\x44\x24\x40\x48\x89\x4c\x24\x38\x88\x5c\x24\x20\xc7\x44\x24\x30\x00\x00\xa0\x41\x66\xc7\x44\x24\x28\x13\x00",
            r"\x48\x8d\x8d....\x48\x8d\x95....\x4c\x8d\x45.\x4c\x8d\x4d.\xe8(....).{0,20}?\x4c\x89\xf9\x48\x89\xc2\xe8(....)"
        );
        let g = self.one(fs, re, "names with gradients")?;
        let (name, add) = (self.to(self.after(fs[0], g.1[0])?)?, self.to(g.0)?);
        // movzx eax, bx; lea rax, [rax + rax * 4]; lea rcx, [styles]; movss xmm6, [rcx + rax * 8 + 0x14]; ..; call; ..; mov [rsp + 0x40], al
        let fs = self.pe.users_of(b"leaderboard-role-gradient")?;
        let (_, g) = self.one(
            &fs,
            r"\x0f\xb7\xc3\x48\x8d\x04\x80\x48\x8d\x0d(....)\xf3\x0f\x10\x74\xc1\x14.{0,16}?\xe8(....)\x90?\x31\xc9(?:\x88\x8d....)?\x88\x44\x24\x40",
            "sizes of text",
        )?;
        let (styles, fixed) = (self.after_any(&fs, g[0])?, self.to(self.after_any(&fs, g[1])?)?);
        let styles = styles.wrapping_add(number(g[0]) as i32 as isize as usize);
        let height = |style: usize| -> Result<usize> {
            let h = number(self.pe.bytes(styles + style * 40 + 0x14, 4).context("no heights of lines")?);
            if !(10. ..40.).contains(&f32::from_bits(h as u32)) {
                bail!("other heights of lines")
            }
            Ok(h)
        };
        if height(18)? != height(19)? {
            bail!("other heights of lines")
        }
        Ok((vec![], vec![(SMALL, height(16)?), (NORMAL, height(18)?)], vec![(COPY, copy), (NAME, name), (UNDER, under), (ADD, add), (FIXED, fixed)]))
    }
    /// The titles of roles in the member list, for their gradients.
    fn titles(&self) -> Result<Place> {
        let mut fs = self.pe.users_of(b"CHANNEL_MEMBERS_A11Y_LABEL")?;
        fs.retain(|f| self.body(*f).is_ok_and(|(_, d)| memchr::memmem::find(d, b"\xb8memb\x41\x33\x06").is_some()));
        // mov r14b, [r15 + 10]; ..; mov rcx, [..]; lea rdx, [rbp + s]; mov [rdx + 16], rcx; movaps xmm0, [..]; movaps [rdx], xmm0; ..; mov rcx, rax: the first text after it
        let (end, _) = self.one(&fs, r"\x45\x8a\x77\x0a.{0,240}?\x48\x8b\x8d....\x48\x8d\x55.\x48\x89\x4a\x10\x0f\x28\x85....\x0f\x29\x02(?:\x40\x88\xb5....|\xc6\x85....\x00)*\x48\x89\xc1\xe8", "titles of roles")?;
        // xor r14b, bl; ..; mov dx, 16; mov r8d, r14d: the style, and whether its size is fixed
        self.one(&fs, r"\x41\x30\xde.{0,40}?\x66\xba\x10\x00\x45\x89\xf0\xe8", "styles of roles")?;
        Ok((vec![(13, end - 1)], vec![], vec![]))
    }
    /// The number behind them, which is the next text in there, in a box of its own.
    fn counts(&self) -> Result<Place> {
        let title = self.titles()?.0[0].1;
        let (a, d) = self.body(self.pe.function_start(title)?)?;
        // lea rdx, [rbp + ..]; mov rcx, rax; call
        let is = Regex::new(r"(?s-u)^\x48\x8d\x55.\x48\x89\xc1$")?;
        let calls: Vec<usize> = memchr::memchr_iter(0xe8, d)
            .filter(|i| *i >= 7 && a + i > title && i + 5 <= d.len() && self.target(a + i).ok() == self.target(title).ok())
            .collect();
        let [i] = calls[..] else { bail!("found {} texts behind titles of roles", calls.len()) };
        if !is.is_match(&d[i - 7..i]) || a + i - title > 0x200 {
            bail!("other texts behind titles of roles")
        }
        Ok((vec![(17, a + i)], vec![], vec![]))
    }
    /// Names in voice in the channel list, which are drawn on their own, in a colour of their own.
    fn voice_names(&self) -> Result<Place> {
        let mut fs = self.pe.users_of(b"vu-tag")?;
        // lea r8, [text]; mov [r8 + 16], rax; movups xmm0, [rcx]; movaps [r8], xmm0; ..; lea rcx, [..]; lea rdx, [..]; call; xor ebx, ebx
        let re =
            r"\x4c\x8d\x85....\x49\x89\x40\x10\x0f\x10\x01\x41\x0f\x29\x00(?:\xc6\x85....[\x00\x01])*\x48\x8d\x8d....\x48\x8d\x95....\xe8(....)\x90?\x31\xdb";
        let is = Regex::new(&format!("(?s-u){re}"))?;
        fs.retain(|f| self.body(*f).is_ok_and(|(_, d)| is.is_match(d)));
        let [f] = fs[..] else { bail!("found {} kinds of names in voice", fs.len()) };
        let text = self.after(f, self.one(&[f], re, "names in voice")?.1[0])? - 5;
        // mov r8d, r12d; call: its colour; ..; mov r12, [r14 + user]; mov r15, [r14 + server]; ..; mov r8d, 1; mov rdx, r12; mov r9, r15
        let leaf = Regex::new(
            r"(?s-u)\x48\x8d\x8d....\x48\x8d\x95....\x45\x89\xe0\xe8(....)\x90?\x4d\x8b\xa6(....)\x4d\x8b\xbe(....).{0,500}?\x41\xb8\x01\x00\x00\x00\x4c\x89\xe2\x4d\x89\xf9(\xe8)",
        )?;
        let (mut calls, mut set) = (vec![(16, text)], vec![]);
        for c in self.pe.callers(f)? {
            let (a, d) = self.body(self.pe.function_start(c)?)?;
            let here = leaf.captures(d).filter(|m| a + m.get(4).unwrap().start() == c && number(&m[3]) == number(&m[2]) + 8);
            if let Some(m) = &here {
                set.push(self.to(a + m.get(1).unwrap().end())?)
            }
            calls.push((if here.is_some() { 14 } else { 15 }, c));
        }
        let [set] = set[..] else { bail!("found {} lists with names in voice", set.len()) };
        // mov dword [rax + 0x88], 1: text has a colour
        if memchr::memmem::find(self.body(set)?.1, b"\xc7\x80\x88\x00\x00\x00\x01\x00\x00\x00").is_none() {
            bail!("other colours of names in voice")
        }
        Ok((calls, vec![], vec![(SET, set)]))
    }
    /// The same as in names with gradients, for what's drawn on its own.
    fn gradient_texts(&self) -> Result<Place> {
        // mov [rsp + 0x40], al; 0x38: pointed at; 0x30: colours; 0x28: height; 0x20: style; result; id; text; kind; call; ..; to; parent; result; call
        let re = concat!(
            r"\x88\x44\x24\x40\x88\x5c\x24\x38\x4c\x89\x7c\x24\x30\xf3\x0f\x11\x74\x24\x28\x66\x44\x89\x64\x24\x20",
            r"\x48\x8d\x8d....\x48\x8d\x55.\x4c\x8d\x85....\x45\x89\xf1\xe8(....)\x90?(?:\xc6\x85....\x00)?\x48\x8d\x4d.\x48\x8d\x55.\x4c\x8d\x85....\xe8(....)"
        );
        let re = Regex::new(&format!("(?s-u){re}"))?;
        // Parts of the client have copies of the first one. Each match shows how its copy is called, so any of them will do.
        let mut v = vec![];
        for a in self.pe.code_matches(&re)? {
            let d = self.pe.bytes(a, 128).context("no code")?;
            let m = re.captures(d).context("no code")?;
            v.push((self.to(a + m.get(1).unwrap().end())?, self.to(a + m.get(2).unwrap().end())?));
        }
        v.sort();
        v.dedup();
        let Some(&(text, put)) = v.first().filter(|f| v.iter().all(|x| x.1 == f.1)) else { bail!("found {} kinds of text with gradients", v.len()) };
        Ok((vec![], vec![], vec![(TEXT, text), (PUT, put)]))
    }
    /// Where a group of a match in a function ends.
    fn after(&self, f: usize, group: &[u8]) -> Result<usize> {
        let (a, d) = self.body(f)?;
        Ok(a + (group.as_ptr() as usize).checked_sub(d.as_ptr() as usize).filter(|o| *o < d.len()).context("not in there")? + group.len())
    }
    fn after_any(&self, fs: &[usize], group: &[u8]) -> Result<usize> {
        fs.iter().find_map(|f| self.after(*f, group).ok()).context("not in there")
    }
    /// People mentioned in the message box. Discord has their roles' mentions in colour there already.
    fn written(&self) -> Result<Place> {
        let fs = self.pe.users_of(b"text-area-user-mention")?;
        // lea rcx, [..]; (mov r14, [app];) mov rdx, r14; call; the same again for one that's pointed at; .. mov rcx, r12; mov rdx, rbx; mov r8, r13: whose it is
        let re = r"\x48\x8d\x8d....(?:\x4c\x8b\xb5....)?\x4c\x89\xf2(\xe8....)(?:\x90)?(?:\x88\x9d....)*\x48\x8d\x8d....\x4c\x89\xf2\xe8....(?:\x90)?.{40,300}?\x4c\x89\xe1\x48\x89\xda\x4d\x89\xe8";
        let whole = self.one(&fs, &format!("({re})"), "people in the message box")?;
        let from = whole.0 - whole.1[0].len();
        let calls: Vec<usize> = Regex::new(r"(?s-u)\x4c\x89\xf2\xe8")?.find_iter(whole.1[0]).map(|m| from + m.end() - 1).take(2).collect();
        let [plain, hovered] = calls[..] else { bail!("people in the message box look different") };
        let (a, b) = (self.target(plain)?, self.target(hovered)?);
        let users = |f: usize| -> Result<HashSet<usize>> { self.pe.callers(f)?.into_iter().map(|c| self.pe.function_start(c)).collect() };
        // cmp dword [rdx], 1; jne; movups xmm0, [rdx + 4]: takes a role's colour, and calls both of these without one
        let is = Regex::new(r"(?s-u)\x83\x3a\x01\x75.\x0f\x10\x42\x04")?;
        let mut role = users(a)?.intersection(&users(b)?).copied().collect::<Vec<_>>();
        role.retain(|f| self.body(*f).is_ok_and(|(_, d)| d.len() < 0x80 && is.is_match(d)));
        let [role] = role[..] else { bail!("found {} kinds of roles in the message box", role.len()) };
        // mov edx, [rax + colour]; lea rcx, [rsp + ..]; call
        let color = self.target(self.call(&[a], r"\x8b\x90....\x48\x8d\x4c\x24.", "colours in the message box")?)?;
        Ok((vec![(10, plain), (11, hovered)], vec![], vec![(ROLE, role), (COLOR, color)]))
    }
    /// Their text, for gradients. What's asked for the colours right before is what makes the text.
    fn written_texts(&self) -> Result<Place> {
        let plain = self.written()?.0[0].1;
        let (a, d) = self.body(self.pe.function_start(plain)?)?;
        // lea r15, [what makes the text]; mov [..], r15; ..; lea rcx, [..]; mov r14, [app]; mov rdx, r14
        let re = Regex::new(r"(?s-u)\x4c\x8d\x3d(....)\x4c\x89\xbd....(?:\xb3\x01)?(?:\x88\x9d....)*\x48\x8d\x8d....(?:\x4c\x8b\xb5....)?\x4c\x89\xf2$")?;
        let from = (plain - a).saturating_sub(100);
        let m = re.captures(&d[from..plain - a]).context("no texts of people in the message box")?;
        let table = (a + from + m.get(1).unwrap().end()).wrapping_add(number(&m[1]) as i32 as isize as usize);
        // Dropping, 24 bytes, aligned to 8, and what makes it
        if (self.pe.u64_at(table + 8), self.pe.u64_at(table + 16)) != (Some(24), Some(8)) {
            bail!("other texts of people in the message box")
        }
        let make = self.pe.u64_at(table + 24).and_then(|f| f.checked_sub(self.pe.base)).context("nothing makes texts of people in the message box")?;
        // mov rsi, rcx; mov rcx, [rdx + 16]; lea rax, [rsp + 32]; mov [rax + 16], rcx; movups xmm0, [rdx]; movaps [rax], xmm0; mov rcx, rsi; mov rdx, rax; call; and nothing else
        let call = self.call(
            &[make],
            r"^\x56\x48\x83\xec\x40\x48\x89\xce\x48\x8b\x4a\x10\x48\x8d\x44\x24\x20\x48\x89\x48\x10\x0f\x10\x02\x0f\x29\x00\x48\x89\xf1\x48\x89\xc2",
            "texts of people in the message box",
        )?;
        if self.body(make)?.1.len() > 0x30 {
            bail!("other texts of people in the message box")
        }
        // lea rcx, [text]; call, from what's in the string; its copy; (nothing;) mov rcx, the string; call
        let to = self.target(call)?;
        let (end, g) = self.one(&[to], r"\x48\x8b\x52\x08.{0,8}?\x4c\x8b\x40\x10\x48\x8d\x4d.\xe8(....)\x90?\x48\x8b\x45.\x48\x89\x45.\x0f\x10\x45.\x0f\x29\x45.(?:\x48\x8b\x4d.\xe8....(?:\xf3?\x90)?)?\x48\x8b\x4d.\xe8(....)\xf3?\x90?\x48\x8b\x45", "strings in the message box")?;
        let (make, drop) = (self.to(self.after(to, g[0])?)?, self.to(self.after(to, g[1])?)?);
        // mov edx, 1; mov r8d, 1; jmp: a string's bytes
        if end - to > 0x78 || self.pe.bytes(drop, 12) != Some(b"\xba\x01\0\0\0\x41\xb8\x01\0\0\0\xe9") {
            bail!("other strings in the message box")
        }
        Ok((vec![(18, call)], vec![], vec![(MAKE, make), (DROP, drop)]))
    }
}
fn number(b: &[u8]) -> usize {
    u32::from_le_bytes(b.try_into().unwrap()) as usize
}

/// The places that were found, or why each of them wasn't.
fn places(pe: &Pe) -> Vec<(&'static str, Result<Place>)> {
    let l = Look { pe };
    vec![
        ("mentions", l.mentions()),
        ("mentions in the message box", l.written()),
        ("member list", l.headers()),
        ("voice", l.voice()),
        ("reactors", l.reactors()),
        ("poll results", l.voters()),
        ("gradients of mentions", l.mention_gradients()),
        ("texts in the message box", l.written_texts()),
        ("titles in the member list", l.titles()),
        ("counts in the member list", l.counts()),
        ("gradients of names", l.gradient_names()),
        ("names in voice", l.voice_names()),
        ("gradients in voice", l.gradient_texts()),
    ]
}
/// Not seen working in a client yet.
const NEW: [&str; 8] = [
    "mentions in the message box",
    "texts in the message box",
    "gradients of mentions",
    "titles in the member list",
    "counts in the member list",
    "gradients of names",
    "names in voice",
    "gradients in voice",
];
/// One missing place doesn't turn off the others.
pub fn find(pe: &Pe) -> Result<Extension> {
    let (mut code, slots) = code();
    let (mut functions, mut calls, mut missing) = (vec![], vec![], vec![]);
    for (name, p) in places(pe) {
        if NEW.contains(&name) && !crate::safe::allowed() {
            eprintln!("skipped: role colours, {name}: {}", crate::safe::WHY);
            continue;
        }
        let (c, n, f) = match p {
            Ok(x) => x,
            Err(e) => {
                eprintln!("skipped: role colours, {name}: {e:#}");
                missing.push(format!("{name}: {e:#}"));
                continue;
            }
        };
        for (slot, n) in n {
            code[slots + slot * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes())
        }
        functions.extend(f.into_iter().map(|(slot, f)| (slots + slot * 8, f)));
        for (part, call) in c {
            functions.push((slots + slot(part) * 8, Look { pe }.target(call)?));
            calls.push((
                Patch { what: "role colours".into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("code")?.into(), new: vec![] },
                at(PARTS[part] as *const () as _),
            ));
        }
    }
    if calls.is_empty() {
        bail!("role colours: {}", missing.join(", "))
    }
    Ok(Extension::hooks(code, slots, functions, calls))
}

fn id(s: &str) -> u64 {
    s.parse().unwrap_or(0)
}
fn member(user: u64, guild: u64) -> u64 {
    user.wrapping_mul(HASH) ^ guild
}

/// The colour of a name, 0xrrggbbaa or 0, and those of its gradient (0xrrggbb) if it has one.
type Paint = (u32, Vec<u32>);

/// What's in the shared memory. `at` is 0 without the hook.
#[derive(Default)]
pub struct Colors {
    at: usize,
    pid: u32,
    used: HashSet<usize>,
    known: HashMap<u64, (usize, Paint)>,
    gradients: HashMap<Vec<u32>, u32>,
    guild: u64,
}

impl Colors {
    pub fn new(at: usize, pid: u32) -> Self {
        Self { at, pid, ..Default::default() }
    }
    /// The shared memory, which logged.rs reads too.
    pub fn at(&self) -> usize {
        self.at
    }
    /// The number of a gradient, and what has to be written where if it's a new one. They're never changed, because
    /// Discord could be reading them. 0 is none.
    fn gradient(&mut self, colors: &[u32]) -> (u32, Option<(usize, Vec<u8>)>) {
        if !(2..=3).contains(&colors.len()) {
            return (0, None);
        }
        if let Some(n) = self.gradients.get(colors) {
            return (*n, None);
        }
        let n = self.gradients.len() + 1;
        if n >= MANY {
            return (0, None);
        }
        self.gradients.insert(colors.into(), n as u32);
        let (at, len) = (GRADIENTS + n * GRADIENT, colors.len() as u64);
        let mut b = vec![0; GRADIENT];
        for (i, x) in [len, (self.at + at + 0x40) as u64, len].iter().enumerate() {
            b[i * 8..][..8].copy_from_slice(&x.to_le_bytes())
        }
        b[0x28] = 1;
        for (i, c) in colors.iter().enumerate() {
            b[0x2c + i * 4..][..4].copy_from_slice(&c.to_le_bytes());
            for (k, x) in hsla(*c).iter().enumerate() {
                b[0x40 + i * 16 + k * 4..][..4].copy_from_slice(&x.to_le_bytes())
            }
        }
        b[0x38] = len as u8;
        (n as u32, Some((at, b)))
    }
    /// What has to be written where for a colour, in this order, if it's new.
    fn set(&mut self, key: u64, paint: Paint) -> Vec<(usize, Vec<u8>)> {
        let slot = match self.known.get(&key) {
            Some((_, p)) if *p == paint => return vec![],
            Some((s, _)) => *s,
            None if key == 0 || paint.0 == 0 => return vec![],
            None => {
                let h = (key.wrapping_mul(HASH) >> 47) as usize;
                let Some(s) = (0..NEAR).map(|i| (h + i) % SLOTS).find(|s| !self.used.contains(s)) else { return vec![] };
                s
            }
        };
        let (n, new) = self.gradient(&paint.1);
        let mut b = key.to_le_bytes().to_vec();
        b.extend(paint.0.to_le_bytes());
        b.extend(n.to_le_bytes());
        self.used.insert(slot);
        self.known.insert(key, (slot, paint));
        new.into_iter().chain([(TABLE + slot * 16, b)]).collect()
    }
    /// Writes what changed since the last time.
    pub fn update(&mut self, st: &mut State) {
        let who = std::mem::take(&mut st.recolor);
        if self.at == 0 {
            return;
        }
        for (k, c) in changes(&who, st) {
            for (o, b) in self.set(k, c) {
                launch::poke(self.pid, self.at + o, &b)
            }
        }
        let guild = id(&st.screen);
        if guild != self.guild {
            self.guild = guild;
            launch::poke(self.pid, self.at + GUILD, &guild.to_le_bytes())
        }
    }
    pub fn style(&self, s: &Settings) {
        if self.at != 0 {
            launch::poke(self.pid, self.at, &look(s))
        }
    }
}
/// The last one is for names in voice that are drawn on their own.
fn look(s: &Settings) -> [u8; 6] {
    [s.role_chat_mentions, s.role_member_list, s.role_voice_users, s.role_reactors_list, s.role_poll_results, s.role_voice_users]
        .map(|x| (x && s.plugins.role_color_everywhere) as u8)
}

/// The keys and colours for (server, user), or for everybody and every role of a server: (server, "").
fn changes(who: &HashSet<(String, String)>, st: &State) -> Vec<(u64, Paint)> {
    let mut out = vec![];
    let color = |g: &str, u: &str, r: &[String]| (member(id(u), id(g)), st.guilds.get(g).map_or((0, vec![]), |x| paint(x, r)));
    let whole: HashSet<&str> = who.iter().filter(|w| w.1.is_empty()).map(|w| &*w.0).collect();
    for g in &whole {
        if let Some(x) = st.guilds.get(*g) {
            out.extend(x.roles.keys().map(|r| (id(r), paint(x, std::slice::from_ref(r)))))
        }
    }
    if !whole.is_empty() {
        out.extend(st.member_roles.iter().filter(|(k, _)| whole.contains(&*k.0)).map(|((g, u), r)| color(g, u, r)))
    }
    for k in who.iter().filter(|w| !whole.contains(&*w.0)) {
        if let Some(r) = st.member_roles.get(k) {
            out.push(color(&k.0, &k.1, r))
        }
    }
    out
}
/// The colour of the highest role that has one, and its gradient. Like in Vencord, that needs a server that can have them.
fn paint(g: &Guild, of: &[String]) -> Paint {
    let top = of
        .iter()
        .filter_map(|r| {
            let x = g.roles.get(r)?;
            x["color"].as_u64().filter(|c| *c != 0)?;
            Some((x["position"].as_i64().unwrap_or(0), std::cmp::Reverse(id(r)), r))
        })
        .max();
    let Some(role) = top.map(|t| &g.roles[t.2]) else { return (0, vec![]) };
    let color = role["color"].as_u64().unwrap_or(0) as u32 & 0xff_ffff;
    let more = |k: &str| role["colors"][k].as_u64().map(|c| c as u32 & 0xff_ffff);
    let gradient = match more("secondary_color") {
        Some(second) if g.features.iter().any(|f| f == "ENHANCED_ROLE_COLORS") => {
            [Some(more("primary_color").unwrap_or(color)), Some(second), more("tertiary_color")].into_iter().flatten().collect()
        }
        _ => vec![],
    };
    (color << 8 | 0xff, gradient)
}
/// 0xrrggbb as Discord draws it: hue, saturation, lightness and alpha, all from 0 to 1.
fn hsla(c: u32) -> [f32; 4] {
    let [r, g, b] = [c >> 16, c >> 8, c].map(|x| (x & 0xff) as f32 / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (d, l) = (max - min, (max + min) / 2.);
    if d == 0. {
        return [0., 0., l, 1.];
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.)
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [h / 6., if l < 0.5 { d / (2. * l) } else { d / (2. - 2. * l) }, l, 1.]
}
/// The members in READY and READY_SUPPLEMENTAL are in the order of the servers.
pub fn merged(d: &serde_json::Value, st: &mut State) {
    for (g, m) in d.list("guilds").iter().zip(d.list("merged_members")) {
        let Some(g) = g.s("id") else { continue };
        for m in m.as_array().into_iter().flatten() {
            if let Some(u) = m.s("user_id") {
                st.note_roles(g, u, m);
                st.note_member(g, u, m)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::arch::asm;

    // Stands in for all of Discord's functions: keeps what it was called with.
    core::arch::global_asm!(
        r#"
    cc_role_test:
        mov rax, [rsp+0x28]
        mov [rbx], rcx
        mov [rbx+8], rdx
        mov [rbx+16], r8
        mov [rbx+24], r9
        mov [rbx+32], rax
        ret
    "#
    );
    extern "C" {
        fn cc_role_test();
    }

    // Those that make names with gradients: they keep what they were called with, in the order they were. Each is only
    // reached with an aligned stack, and leaves nothing in the registers it may change.
    core::arch::global_asm!(r#"
    .macro cc_role_stand_in name, to
    \name:
        lea rax, [rsp+8]
        test al, 15
        je 2f
        ud2
    2:  mov r10, -1
        mov r11, r10
        jmp \to
    .endm
    cc_role_stand_in cc_role_test_copy, {copy}
    cc_role_stand_in cc_role_test_name, {name}
    cc_role_stand_in cc_role_test_under, {under}
    cc_role_stand_in cc_role_test_add, {add}
    cc_role_stand_in cc_role_test_fixed, {fixed}
    cc_role_stand_in cc_role_test_set, {set}
    cc_role_stand_in cc_role_test_text, {text}
    cc_role_stand_in cc_role_test_put, {put}
    cc_role_stand_in cc_role_test_make, {make}
    cc_role_stand_in cc_role_test_drop, {drop}
    "#, copy = sym copy, name = sym name, under = sym under, add = sym add, fixed = sym fixed, set = sym set, text = sym text, put = sym put, make = sym make, drop = sym drop_string);
    extern "C" {
        fn cc_role_test_copy();
        fn cc_role_test_name();
        fn cc_role_test_under();
        fn cc_role_test_add();
        fn cc_role_test_fixed();
        fn cc_role_test_set();
        fn cc_role_test_text();
        fn cc_role_test_put();
        fn cc_role_test_make();
        fn cc_role_test_drop();
    }
    thread_local! { static CALLS: std::cell::RefCell<Vec<(&'static str, Vec<u64>)>> = const { std::cell::RefCell::new(vec![]) }; }
    fn called(what: &'static str, with: &[u64]) {
        CALLS.with_borrow_mut(|c| c.push((what, with.into())));
        unsafe {
            asm!("mov rcx, -1", "mov rdx, rcx", "mov r8, rcx", "mov r9, rcx", "mov r10, rcx", "mov r11, rcx", out("rcx") _, out("rdx") _, out("r8") _, out("r9") _, out("r10") _, out("r11") _)
        }
    }
    fn calls() -> Vec<(&'static str, Vec<u64>)> {
        CALLS.take()
    }
    /// An id: its number, if the rest is as Discord has it.
    unsafe fn number_of(id: *const u8) -> u64 {
        assert_eq!((*id, std::slice::from_raw_parts(id.add(16), 9)), (5, &b"\x08cutecord"[..]));
        (id.add(8) as *const u64).read_unaligned()
    }
    /// How many colours are in a list, and their first number.
    unsafe fn list(l: *const u64) -> [u64; 2] {
        [*l.add(2), *(*l.add(1) as *const f32) as f64 as u64]
    }
    unsafe extern "C" fn copy(out: *mut u64, l: *const u64) -> *mut u64 {
        for i in 0..3 {
            *out.add(i) = *l.add(i)
        }
        called("copy", &[]);
        out
    }
    #[allow(clippy::too_many_arguments)]
    unsafe extern "C" fn name(
        key: *const u8,
        id: *const u8,
        text: *const u64,
        l: *const u64,
        kind: u8,
        style: u16,
        height: f32,
        group: *const u8,
        fixed: u8,
    ) -> u64 {
        // The name has the same number, with a letter for every four bits.
        assert_eq!(*key, 16);
        let n = (0..16).fold(0, |n, i| n | ((*key.add(1 + i) - b'a') as u64) << (i * 4));
        assert_eq!((n, *group), (number_of(id), 0xff));
        called("name", &[n, *text as u8 as u64, *text.add(1), *text.add(2), list(l)[0], kind as u64, style as u64, height as u64, fixed as u64]);
        0xaaaa
    }
    extern "C" fn under(parent: u64) -> u64 {
        called("under", &[parent]);
        0xbbbb
    }
    extern "C" fn add(parent: u64, child: u64) -> u64 {
        called("add", &[parent, child]);
        0xcccc
    }
    extern "C" fn fixed() -> u64 {
        called("fixed", &[]);
        0xffff_ff01
    }
    extern "C" fn set(out: u64, parent: u64, color: u32) -> u64 {
        called("set", &[out, parent, color as u64]);
        out
    }
    #[allow(clippy::too_many_arguments)]
    unsafe extern "C" fn text(out: *mut u64, id: *const u8, text: u64, kind: u8, style: u16, height: f32, l: *const u64, hovered: u8, fixed: u8) -> *mut u64 {
        called("text", &[number_of(id), text, kind as u64, style as u64, height as u64, list(l)[0], hovered as u64, fixed as u64]);
        for i in 0..4 {
            *out.add(i) = 0xe0 + i as u64
        }
        out
    }
    unsafe extern "C" fn put(out: u64, parent: u64, child: *const u64) -> u64 {
        called("put", &[out, parent, *child, *child.add(3)]);
        0xdddd
    }

    extern "C" fn make(out: u64, from: u64, len: u64) -> u64 {
        called("make", &[out, from, len]);
        out
    }
    extern "C" fn drop_string(s: u64) {
        called("drop", &[s])
    }

    struct Code(*mut u8);
    impl Code {
        fn new(room: &[u64]) -> Self {
            use windows_sys::Win32::System::Memory::*;
            let (mut c, slots) = code();
            let mut n = [cc_role_test as *const () as u64; 36];
            (n[0], n[ID], n[OWN]) = (room.as_ptr() as u64, 16, 10);
            for (slot, f) in [
                (COPY, cc_role_test_copy as unsafe extern "C" fn()),
                (NAME, cc_role_test_name),
                (UNDER, cc_role_test_under),
                (ADD, cc_role_test_add),
                (FIXED, cc_role_test_fixed),
                (SET, cc_role_test_set),
                (TEXT, cc_role_test_text),
                (PUT, cc_role_test_put),
                (MAKE, cc_role_test_make),
                (DROP, cc_role_test_drop),
            ] {
                n[slot] = f as *const () as u64
            }
            (n[SMALL], n[NORMAL]) = (18f32.to_bits() as u64, 20f32.to_bits() as u64);
            for (i, n) in n.iter().enumerate() {
                c[slots + i * 8..][..8].copy_from_slice(&n.to_le_bytes())
            }
            unsafe {
                let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
                std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
                Self(at)
            }
        }
        /// Without one of Discord's functions, as if it hadn't been found.
        fn without(self, slot: usize) -> Self {
            unsafe { (self.0.add(code().1 + slot * 8) as *mut u64).write_unaligned(0) }
            self
        }
        /// Calls one part with five arguments and r12, for what Discord's function gets.
        fn run(&self, part: usize, a: [u64; 5], r12: *const u64) -> [u64; 5] {
            self.result(part, a, r12).0
        }
        /// The same, and what it gives back.
        fn result(&self, part: usize, a: [u64; 5], r12: *const u64) -> ([u64; 5], u64) {
            let mut out = [0u64; 5];
            let back: u64;
            unsafe {
                let f = self.0.add(at(PARTS[part] as *const () as _));
                asm!("push rbx", "push r12", "mov rbx, r15", "mov r12, r13", "mov r13, rsp", "and rsp, -16", "sub rsp, 48", "mov [rsp+0x20], rax", "call r14", "mov rsp, r13", "pop r12", "pop rbx",
                    in("r14") f, in("r15") out.as_mut_ptr(), inout("r13") r12 => _, inout("rax") a[4] => back, inout("rcx") a[0] => _, inout("rdx") a[1] => _, inout("r8") a[2] => _, inout("r9") a[3] => _, out("r10") _, out("r11") _, clobber_abi("C"));
            }
            (out, back)
        }
        fn at(&self, part: usize) -> u64 {
            self.0 as u64 + at(PARTS[part] as *const () as _) as u64
        }
    }
    fn write(room: &mut [u64], w: Vec<(usize, Vec<u8>)>) {
        for (o, b) in w {
            for (i, x) in b.chunks(8).enumerate() {
                room[o / 8 + i] = u64::from_le_bytes(x.try_into().unwrap())
            }
        }
    }

    const G: u64 = 1_100_000_000_000_000_001;
    const ALL: [u8; 8] = [1; 8];

    #[test]
    fn every_place_gets_its_own_color() {
        let mut room = vec![0u64; ROOM / 8];
        let mut c = Colors::default();
        let users: Vec<u64> = (1..9000).map(|i| 1_200_000_000_000_000_000 + (i << 22)).collect();
        let mut put = |room: &mut Vec<u64>, k: u64, v: u32| {
            let w = c.set(k, (v, vec![]));
            assert_eq!(w.len(), 1);
            write(room, w)
        };
        for (i, u) in users.iter().enumerate() {
            put(&mut room, member(*u, G), (i as u32 + 1) << 8 | 0xff)
        }
        put(&mut room, 777, 0xabcdefff);
        room[0] = u64::from_le_bytes(ALL);
        let x = Code::new(&room);
        let color = |i: usize| (i as u64 + 1) << 8 | 0xff;
        for i in [0, 1, 4500, 8998] {
            let u = users[i];
            let data = [0, 0, u];
            assert_eq!(x.run(0, [1, u, 1, G, 5], &0), [1, u, 1, G, 5]);
            assert_eq!(x.run(4, [0x12, 0, 3, 4, 5], &0), [0x12, 10, color(i), 4, 5]);
            let a = [1, data.as_ptr() as u64, 1, G, 5];
            assert_eq!(x.run(1, a, &0), a);
            assert_eq!(x.run(5, [0x13, 0, 3, 4, 5], &0), [0x13, 10, color(i), 4, 5]);
            assert_eq!(x.run(2, [1, 2, 1, G, u], &0), [1, 2, 1, G, u]);
            assert_eq!(x.run(6, [1, 2, 3, 4, 5], &0), [1, color(i), 3, 4, 5]);
        }
        // Not in a server, then somebody without a colour.
        for a in [[1, users[0], 0, G, 5], [1, 99, 1, G, 5]] {
            x.run(0, a, &0);
            assert_eq!(x.run(4, [0x12, 0, 3, 4, 5], &0), [0x12, 0, 3, 4, 5]);
        }
        // Headers of roles, and the others.
        for (name, want) in [("777", 0xabcdefff), ("778", 9), ("online", 9), ("777x", 9), ("", 9)] {
            let a = [name.as_ptr() as u64, name.len() as u64, 3, 4, 5];
            assert_eq!(x.run(3, a, &0), a);
            assert_eq!(x.run(7, [1, 9, 3, 4, 5], &0), [1, want, 3, 4, 5]);
        }
    }
    #[test]
    fn mentions_use_the_server_on_screen() {
        let mut room = vec![0u64; ROOM / 8];
        let mut c = Colors::default();
        write(&mut room, c.set(member(5, G), (0x112233ff, vec![])));
        let (user, role) = ([0u64, 0, 6, 5], [0u64, 0, 7, 5]);
        for (on, guild, mention, want) in [(1, G, &user, 0x112233ff), (1, G, &role, 9), (1, 0, &user, 9), (1, G + 1, &user, 9), (0, G, &user, 9)] {
            (room[0], room[1]) = (on, guild);
            let x = Code::new(&room);
            for part in [8, 9] {
                assert_eq!(x.run(part, [1, 9, 3, 4, 5], mention.as_ptr()), [1, want, 3, 4, 5])
            }
            // In the message box r12 is the person, and Discord's function for roles gets the colour in memory.
            for part in [10, 11] {
                let a = x.run(part, [1, 9, 3, 4, 5], std::ptr::without_provenance(5));
                if on == 1 && guild == G {
                    assert_eq!((a[0], a[2], a[3]), (1, part as u64 - 10, 9));
                    assert!(a[1] > 0x10000)
                } else {
                    assert_eq!(a[..2], [1, 9])
                }
                assert_eq!(x.run(part, [1, 9, 3, 4, 5], std::ptr::without_provenance(6))[..2], [1, 9]);
            }
        }
    }
    /// Shared memory in which user 5 has a gradient of three colours, user 6 only a colour, and role 777 a gradient of two.
    fn gradients() -> Vec<u64> {
        let mut room = vec![0u64; ROOM / 8];
        let mut c = Colors { at: room.as_ptr() as usize, ..Default::default() };
        write(&mut room, c.set(member(5, G), (0x112233ff, vec![0x112233, 0x445566, 0x778899])));
        write(&mut room, c.set(member(6, G), (0x112233ff, vec![])));
        write(&mut room, c.set(777, (0xabcdefff, vec![0xabcdef, 0x010203])));
        (room[0], room[1]) = (u64::from_le_bytes(ALL), G);
        room
    }
    #[test]
    fn mentions_get_the_colors_of_a_gradient() {
        let mut room = gradients();
        let x = Code::new(&room);
        let (five, six, role) = ([0u64, 0, 6, 5], [0u64, 0, 6, 6], [0u64, 0, 7, 5]);
        let out = x.run(12, [1, 2, 3, 4, 5], five.as_ptr());
        assert_eq!([out[0], out[1], out[3], out[4]], [1, 2, 4, 5]);
        // As Discord's function reads it.
        let b = unsafe { std::slice::from_raw_parts(out[2] as *const u8, 0x40) };
        assert_eq!([0x28, 0x2c, 0x30, 0x34].map(|o| u32::from_le_bytes(b[o..o + 4].try_into().unwrap())), [1, 0x112233, 0x445566, 0x778899]);
        assert_eq!(b[0x38], 3);
        for m in [six.as_ptr(), role.as_ptr(), std::ptr::null()] {
            assert_eq!(x.run(12, [1, 2, 3, 4, 5], m), [1, 2, 3, 4, 5])
        }
        // The background and the text still have the main colour.
        for part in [8, 9] {
            assert_eq!(x.run(part, [1, 9, 3, 4, 5], five.as_ptr()), [1, 0x112233ff, 3, 4, 5])
        }
        room[0] = 0;
        assert_eq!(Code::new(&room).run(12, [1, 2, 3, 4, 5], five.as_ptr()), [1, 2, 3, 4, 5]);
    }
    #[test]
    fn names_with_a_gradient_are_another_element() {
        let room = gradients();
        let x = Code::new(&room);
        // Voters and reactors: (style, kind, colour, text, length)
        for (who, part, style) in [(0, 4, 0x12), (1, 5, 0x13)] {
            let ask = |user: u64| {
                let data = [0, 0, user];
                let a = if who == 0 { [1, user, 1, G, 5] } else { [1, data.as_ptr() as u64, 1, G, 5] };
                x.run(who, a, &0);
            };
            ask(5);
            let (out, back) = x.result(part, [style, 0, 3, 0x7000, 30], &0);
            assert_eq!((out, back), ([0; 5], 0xaaaa));
            assert_eq!(calls(), [("fixed", vec![]), ("copy", vec![]), ("name", vec![member(5, G), 0x19, 0x7000, 30, 3, 0, style, 20, 1])]);
            // Without a gradient, or without what makes them, it's a colour as before.
            ask(6);
            assert_eq!(x.run(part, [style, 0, 3, 0x7000, 30], &0), [style, 10, 0x112233ff, 0x7000, 30]);
            assert!(calls().is_empty());
        }
        let x = x.without(NAME);
        x.run(0, [1, 5, 1, G, 5], &0);
        assert_eq!(x.run(4, [0x12, 0, 3, 0x7000, 30], &0), [0x12, 10, 0x112233ff, 0x7000, 30]);
        assert!(calls().is_empty());
    }
    #[test]
    fn titles_with_a_gradient_are_another_element() {
        let room = gradients();
        let x = Code::new(&room);
        let text = [0x18u64, 0x7000, 30];
        let title = |x: &Code, name: &str| {
            x.run(3, [name.as_ptr() as u64, name.len() as u64, 3, 4, 5], &0);
            x.result(13, [1, text.as_ptr() as u64, 3, 4, 5], &0)
        };
        assert_eq!(title(&x, "777"), ([0; 5], 0xcccc));
        // r14 is where the part is, here.
        assert_eq!(
            calls(),
            [
                ("under", vec![1]),
                ("copy", vec![]),
                ("name", vec![777, 0x18, 0x7000, 30, 2, 0, 0x10, 18, x.at(13) as u8 as u64 ^ 1]),
                ("add", vec![0xbbbb, 0xaaaa])
            ]
        );
        // The number behind it is another one of these.
        assert_eq!(x.result(17, [1, text.as_ptr() as u64, 3, 4, 5], &0), ([0; 5], 0xcccc));
        assert_eq!(
            calls(),
            [
                ("under", vec![1]),
                ("copy", vec![]),
                ("name", vec![!777, 0x18, 0x7000, 30, 2, 0, 0x10, 18, x.at(17) as u8 as u64 ^ 1]),
                ("add", vec![0xbbbb, 0xaaaa])
            ]
        );
        assert_eq!(title(&x, "online").0, [1, text.as_ptr() as u64, 3, 4, 5]);
        assert_eq!(x.run(17, [1, text.as_ptr() as u64, 3, 4, 5], &0), [1, text.as_ptr() as u64, 3, 4, 5]);
        assert_eq!(title(&x.without(NAME), "777").0, [1, text.as_ptr() as u64, 3, 4, 5]);
        assert!(calls().is_empty());
    }
    #[test]
    fn people_in_the_message_box_have_gradients() {
        let mut room = gradients();
        let x = Code::new(&room);
        // Discord asks for both kinds of colours, then makes the text: (where to, text)
        let ask = |x: &Code, user: u64| {
            for part in [10, 11] {
                x.run(part, [1, 9, 3, 4, 5], user as *const u64);
            }
        };
        let mut to = [0u64; 4];
        let string = [40u64, 0x7000, 30];
        let a = [to.as_mut_ptr() as u64, string.as_ptr() as u64, 3, 4, 5];
        ask(&x, 5);
        assert_eq!(x.result(18, a, &0), ([0; 5], a[0]));
        assert_eq!(to, [0xe0, 0xe1, 0xe2, 0xe3]);
        let c = calls();
        let text = c[0].1[0];
        assert_eq!(
            c,
            [
                ("make", vec![text, 0x7000, 30]),
                ("drop", vec![a[1]]),
                ("copy", vec![]),
                ("fixed", vec![]),
                ("text", vec![member(5, G), text, 0, 0x13, 20, 3, 0, 1])
            ]
        );
        // It's only for that one text, and not for people without a gradient, or without what makes them.
        assert_eq!(x.run(18, a, &0), a);
        for user in [6, 7] {
            ask(&x, 5);
            ask(&x, user);
            assert_eq!(x.run(18, a, &0), a)
        }
        for slot in [TEXT, FIXED] {
            let x = Code::new(&room).without(slot);
            ask(&x, 5);
            assert_eq!(x.run(18, a, &0), a)
        }
        ask(&x, 5);
        room[0] = 0;
        let x = Code::new(&room);
        ask(&x, 5);
        assert_eq!(x.run(18, a, &0), a);
        assert!(calls().is_empty());
    }
    #[test]
    fn names_in_voice_have_colors_and_gradients() {
        let room = gradients();
        let x = Code::new(&room);
        // (.., user, whether there's a server, server, text)
        let who = |x: &Code, part: usize, user: u64, server: u64| assert_eq!(x.run(part, [1, user, server, G, 5], &0), [1, user, server, G, 5]);
        who(&x, 14, 5, 1);
        assert_eq!(x.result(16, [1, 2, 0x7000, 4, 5], &0), ([0; 5], 0xdddd));
        let one = ("set", vec![2, 2, 0x112233ff]);
        assert_eq!(calls(), [one.clone(), ("copy", vec![]), ("text", vec![member(5, G), 0x7000, 0, 0x10, 18, 3, 0, 1]), ("put", vec![1, 2, 0xe0, 0xe3])]);
        who(&x, 14, 6, 1);
        assert_eq!(x.run(16, [1, 2, 0x7000, 4, 5], &0)[..3], [1, 2, 0x7000]);
        assert_eq!(calls(), std::slice::from_ref(&one));
        // Somebody without a colour, no server, and a name in a call after one in the list.
        for (part, user, server) in [(14, 9, 1), (14, 5, 0), (15, 5, 1)] {
            who(&x, 14, 5, 1);
            who(&x, part, user, server);
            assert_eq!(x.run(16, [1, 2, 0x7000, 4, 5], &0), [1, 2, 0x7000, 4, 5]);
            assert!(calls().is_empty());
        }
        for slot in [TEXT, COPY] {
            let x = Code::new(&room).without(slot);
            who(&x, 14, 5, 1);
            assert_eq!(x.run(16, [1, 2, 0x7000, 4, 5], &0)[..3], [1, 2, 0x7000]);
            assert_eq!(calls(), std::slice::from_ref(&one));
        }
    }
    #[test]
    fn gradients_are_written_once_and_never_changed() {
        let mut c = Colors { at: 0x10000, ..Default::default() };
        let (a, b) = ((0x112233ff, vec![0x112233, 0x445566]), (0x112233ff, vec![0x112233, 0x445566, 0x778899]));
        let w = c.set(1, a.clone());
        // The gradient comes before what points to it.
        assert_eq!(w.iter().map(|w| (w.0 >= GRADIENTS, w.1.len())).collect::<Vec<_>>(), [(true, GRADIENT), (false, 16)]);
        assert_eq!(w[0].0, GRADIENTS + GRADIENT);
        assert_eq!(w[0].1[..0x18], [2u64, (0x10000 + w[0].0 + 0x40) as u64, 2].map(u64::to_le_bytes).concat());
        assert_eq!(w[1].1[12..], 1u32.to_le_bytes());
        assert_eq!(c.set(2, a.clone()).len(), 1);
        assert!(c.set(2, a.clone()).is_empty());
        let w = c.set(1, b);
        assert_eq!((w[0].0, &w[1].1[12..]), (GRADIENTS + 2 * GRADIENT, &2u32.to_le_bytes()[..]));
        // No room for more: only the colour.
        for i in 0..2 * MANY as u32 {
            for (o, b) in c.set(3, (0xff, vec![i, i])) {
                assert!(o + b.len() <= ROOM)
            }
        }
        assert_eq!(c.set(4, (0xff, vec![7, 8]))[0].1[8..], [0xffu32, 0].map(u32::to_le_bytes).concat());
        assert_eq!(c.set(5, a)[0].1[12..], 1u32.to_le_bytes());
    }
    #[test]
    fn gradients_need_a_server_that_can_have_them() {
        let role = |id: &str, position: u64, colors: serde_json::Value| json!({ "id": id, "color": 0x112233, "position": position, "colors": colors });
        let two = json!({ "primary_color": 0x112233, "secondary_color": 0x445566, "tertiary_color": null });
        let three = json!({ "primary_color": 11127295, "secondary_color": 16759788, "tertiary_color": 16761760 });
        let one = json!({ "primary_color": 0x112233, "secondary_color": null, "tertiary_color": null });
        let mut st = State::default();
        let server = |features: serde_json::Value| json!({ "id": "7", "features": features, "roles": [role("8", 1, two.clone()), role("9", 2, three.clone()), role("10", 3, one.clone())] });
        st.note_guild(&server(json!(["ENHANCED_ROLE_COLORS"])));
        let of = |st: &State, r: &[&str]| paint(&st.guilds["7"], &r.iter().map(|r| r.to_string()).collect::<Vec<_>>());
        assert_eq!(of(&st, &["8"]), (0x112233ff, vec![0x112233, 0x445566]));
        assert_eq!(of(&st, &["8", "9"]), (0x112233ff, vec![0xa9c9ff, 0xffbbec, 0xffc3a0]));
        assert_eq!(of(&st, &["8", "9", "10"]), (0x112233ff, vec![]));
        assert_eq!(of(&st, &[]), (0, vec![]));
        st.note_guild(&server(json!([])));
        assert_eq!(of(&st, &["8"]), (0x112233ff, vec![]));
    }
    #[test]
    fn colors_as_discord_draws_them() {
        for (c, want) in [
            (0xff0000, [0., 1., 0.5]),
            (0x00ff00, [1. / 3., 1., 0.5]),
            (0x0000ff, [2. / 3., 1., 0.5]),
            (0xffffff, [0., 0., 1.]),
            (0, [0., 0., 0.]),
            (0xff0080, [0.916340, 1., 0.5]),
            (0x404040, [0., 0., 0.250980]),
            (0x99aabb, [0.583333, 0.2, 0.666667]),
        ] {
            for (a, b) in hsla(c).iter().zip(want.iter().chain(&[1.])) {
                assert!((a - b).abs() < 1e-5, "{c:06x}: {:?} {want:?}", hsla(c))
            }
        }
    }
    #[test]
    fn the_highest_role_with_a_color_counts() {
        let mut st = State::default();
        st.note_guild(&json!({ "id": "7", "roles": [{ "id": "7", "color": 0, "position": 0 }, { "id": "8", "color": 0x112233, "position": 1 }, { "id": "9", "color": 0x445566, "position": 2 }, { "id": "10", "color": 0, "position": 3 }] }));
        merged(
            &json!({ "guilds": [{ "id": "7" }], "merged_members": [[{ "user_id": "1", "roles": ["8", "9", "10"] }, { "user_id": "2", "roles": ["10"] }]] }),
            &mut st,
        );
        let mut c = Colors::default();
        let mut drain = |st: &mut State| {
            let who = std::mem::take(&mut st.recolor);
            let mut v: Vec<_> = changes(&who, st).into_iter().filter(|(k, x)| !c.set(*k, x.clone()).is_empty()).map(|(k, x)| (k, x.0)).collect();
            v.sort();
            v
        };
        let mut want = vec![(8, 0x112233ff), (9, 0x445566ff), (member(1, 7), 0x445566ff)];
        want.sort();
        assert_eq!(drain(&mut st), want);
        // The same again is nothing new; losing a role is.
        let m = |r: serde_json::Value| json!({ "user": { "id": "1" }, "roles": r });
        st.note_roles("7", "1", &m(json!(["8", "9", "10"])));
        assert!(st.recolor.is_empty() && drain(&mut st).is_empty());
        st.note_roles("7", "1", &m(json!(["8"])));
        assert_eq!(drain(&mut st), [(member(1, 7), 0x112233ff)]);
        st.note_roles("7", "1", &m(json!([])));
        assert_eq!(drain(&mut st), [(member(1, 7), 0)]);
    }
    #[test]
    fn options_turn_places_off() {
        let mut s = Settings { role_member_list: false, ..Default::default() };
        s.plugins.role_color_everywhere = true;
        assert_eq!(look(&s), [1, 0, 1, 1, 1, 1]);
        s.role_voice_users = false;
        assert_eq!(look(&s), [1, 0, 0, 1, 1, 0]);
        s.plugins.role_color_everywhere = false;
        assert_eq!(look(&s), [0; 6]);
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        for (name, x) in places(&pe) {
            let (calls, numbers, functions) = x.unwrap_or_else(|e| panic!("{name}: {e:#}"));
            println!(
                "{name}: {:x?} {numbers:x?} {functions:x?}",
                calls.iter().map(|(p, c)| (*p, *c, Look { pe: &pe }.target(*c).unwrap())).collect::<Vec<_>>()
            );
        }
        find(&pe).unwrap().place(pe.base, pe.base + 0x3000_0000).unwrap();
    }
}
