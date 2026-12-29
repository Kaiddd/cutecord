//! MessageLogger: Collapse Deleted. Deleted messages are folded up to a line that says how many, like those of people you blocked.
//!
//! Discord asks for every message whether it belongs into such a group, and into which. For a deleted one our code
//! answers with a kind of group of its own. Where Discord writes a group's line, ours gets the look of a blocked
//! group's, and its own text.
use crate::{
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;

/// The same ids in shared memory as in logged.rs.
pub const ROOM: usize = crate::logged::ROOM;
/// Our kind of group. Discord has a few, counted from 0; 0xff is none.
#[cfg(test)]
const DELETED: u8 = 0x43;

// The slots: the shared memory, four functions of Discord's, then where a message's id is in it, and the kind for blocked people.
// A number of messages with bit 40 is one of deleted ones, on the way through Discord's function for the line.
core::arch::global_asm!(
    r#"
.globl cc_folded_kind
.globl cc_folded_line
.globl cc_folded_other
.globl cc_folded_text
.globl cc_folded_slots
.globl cc_folded_end
// (.., message, ..): the kind of group in al.
.p2align 4
cc_folded_kind:
    push rbx
    sub rsp, 0x20
    mov rax, [rip+cc_folded_slots+40]
    mov rbx, [rdx+rax]
    call [rip+cc_folded_slots+8]
    cmp al, 0xff
    jne 3f
    mov r9, [rip+cc_folded_slots]
    movabs rdx, 0x9E3779B97F4A7C15
    imul rdx, rbx
    shr rdx, 50
    mov r8d, 64
1:  mov r10, [r9+rdx*8+0x1000]
    test r10, r10
    je 3f
    cmp r10, rbx
    je 2f
    inc edx
    and edx, 0x3fff
    dec r8d
    jne 1b
    jmp 3f
2:  test rbx, rbx
    je 3f
    mov eax, 0x43
3:  add rsp, 0x20
    pop rbx
    ret
// (out, kind, how many, ..), twice.
.p2align 4
cc_folded_line:
    mov rax, [rip+cc_folded_slots+16]
    jmp 4f
.p2align 4
cc_folded_other:
    mov rax, [rip+cc_folded_slots+24]
4:  cmp dl, 0x43
    jne 5f
    mov edx, [rip+cc_folded_slots+48]
    bts r8, 40
5:  jmp rax
// (out, kind, how many, ..): the name of a text and the text, with what goes in it.
.p2align 4
cc_folded_text:
    btr r8, 40
    jc 6f
    jmp [rip+cc_folded_slots+32]
6:  push rbx
    sub rsp, 0x30
    mov rbx, rcx
    mov rax, [rsp+0x60]
    mov [rsp+0x20], rax
    call [rip+cc_folded_slots+32]
    lea rcx, [rip+cc_folded_name]
    mov [rbx], rcx
    lea rdx, [rip+cc_folded_says]
    mov [rbx+16], rdx
    sub rdx, rcx
    mov [rbx+8], rdx
    lea rcx, [rip+cc_folded_over]
    sub rcx, [rbx+16]
    mov [rbx+24], rcx
    add rsp, 0x30
    pop rbx
    ret
cc_folded_name: .ascii "CUTECORD_DELETED_MESSAGE_COUNT"
cc_folded_says: .ascii "{{count, plural, =0 {{No deleted messages}} one {{# deleted message}} other {{# deleted messages}}}}"
cc_folded_over:
.p2align 3
cc_folded_slots: .fill 7, 8, 0
cc_folded_end:
"#
);
extern "C" {
    fn cc_folded_kind();
    fn cc_folded_line();
    fn cc_folded_other();
    fn cc_folded_text();
    static cc_folded_slots: u8;
    static cc_folded_end: u8;
}

/// The instructions, where the other three parts start and where the slots are.
fn code() -> (Vec<u8>, [usize; 3], usize) {
    unsafe {
        let a = cc_folded_kind as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (
            std::slice::from_raw_parts(a, at(&raw const cc_folded_end)).to_vec(),
            [cc_folded_line as *const (), cc_folded_other as _, cc_folded_text as _].map(|p| at(p as _)),
            at(&raw const cc_folded_slots),
        )
    }
}

pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "collapsed deleted messages";
    let to = |at: usize| -> Result<usize> { Ok((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4).context("code")?.try_into()?) as isize as usize)) };
    let patch =
        |call: usize| -> Result<Patch> { Ok(Patch { what: WHAT.into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("code")?.into(), new: vec![] }) };

    // Which group a message belongs to: that of its author, or: lea rcx, [rdi + ..]; lea rdx, [rsi + channel]; .. dec al; or al, 4; jmp; .. dec al; or al, 3
    let re = Regex::new(
        r"(?s-u)\x56\x57\x53\x48\x83\xec\x20\x44\x89\xc3\x48\x89\xd6\x48\x89\xcf\xe8....\x3c\xff\x75.\x48\x8d\x8f....\x48\x8d\x96(....)\xe8.{30,70}?\xfe\xc8\x0c\x04\xeb.\x48\x89\xf9\x48\x89\xf2\xe8....\xfe\xc8\x0c\x03\x48\x83\xc4\x20\x5b\x5f\x5e\xc3",
    )?;
    let [kind] = pe.code_matches(&re)?[..] else { bail!("{WHAT}: no kinds of groups") };
    // A message's channel comes right after its id.
    let id = u32::from_le_bytes(re.captures(pe.bytes(kind, 0x100).context("code")?).context("code")?[1].try_into()?) as usize - 8;
    if pe.function_start(kind)? != kind || !(0x100..0x400).contains(&id) {
        bail!("{WHAT}: a different kind of message")
    }

    // What a group's line says: movzx eax, dl; lea rcx, [table]; movsxd rax, [rcx + rax * 4]; add rax, rcx; jmp rax
    let mut v: Vec<usize> = pe.users_of(b"BLOCKED_MESSAGE_COUNT{count")?;
    v.sort_unstable();
    v.dedup();
    let [text] = v[..] else { bail!("{WHAT}: found {} texts for groups", v.len()) };
    let (_, end) = pe.function_range(text)?;
    let d = pe.bytes(text, end - text).context("code")?;
    let c = Regex::new(r"(?s-u)\x0f\xb6\xc2\x48\x8d\x0d(....)\x48\x63\x04\x81\x48\x01\xc8\xff\xe0")?
        .captures(d)
        .with_context(|| format!("{WHAT}: no kinds of texts"))?;
    let table = to(text + c.get(1).unwrap().start())?;
    // mov edi, length; lea r12, [name]; mov r15d, length; lea r14, [text]
    let blocked: Vec<usize> = (0..5)
        .filter(|i| {
            (|| {
                let at = to(table + i * 4).ok()?.wrapping_sub(table + i * 4 + 4).wrapping_add(table);
                let b = pe.bytes(at, 12)?;
                (b[0] == 0xbf && b[5..8] == [0x4c, 0x8d, 0x25] && pe.bytes(to(at + 8).ok()?, 21)? == b"BLOCKED_MESSAGE_COUNT").then_some(())
            })()
            .is_some()
        })
        .collect();
    let [blocked] = blocked[..] else { bail!("{WHAT}: found {} kinds of blocked groups", blocked.len()) };
    // Where they go: mov [rsi], r12; mov [rsi + 8], r15; mov [rsi + 16], r14; mov [rsi + 24], rdi
    if memchr::memmem::find(d, &[0x4c, 0x89, 0x26, 0x4c, 0x89, 0x7e, 8, 0x4c, 0x89, 0x76, 16, 0x48, 0x89, 0x7e, 24]).is_none() {
        bail!("{WHAT}: a different kind of text")
    }

    // Both functions that make a line leave the kind and how many there are as they are for it: movzx edx, dl first in one, and nothing but the way out before the call.
    let uses = pe.callers(text)?;
    let mut lines = vec![];
    // No move into r8 or rdx, and no call.
    let touched = Regex::new(r"(?s-u)[\x4c\x4d][\x89\x8b\x8d][\xc0-\xc7\x00-\x07\x40-\x47\x80-\x87]|[\x44\x45][\x89\x8b\x31][\xc0-\xc7]|\xe8....")?;
    for c in &uses {
        let (a, _) = pe.function_range(*c)?;
        let b = pe.bytes(a, c - a).context("code")?;
        if b.len() > 0x60 || touched.is_match(b) {
            bail!("{WHAT}: a different way to write a line")
        }
        lines.push(a);
    }
    let [first, other] = lines[..] else { bail!("{WHAT}: {} ways to write a line", lines.len()) };

    let (mut code, [line, second, says], slots) = code();
    for (i, n) in [id, blocked].into_iter().enumerate() {
        code[slots + 40 + i * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes())
    }
    let mut calls = vec![];
    for (f, at, most) in [(kind, 0, 8), (first, line, 6), (other, second, 6), (text, says, 2)] {
        let v = pe.callers(f)?;
        if v.is_empty() || v.len() > most {
            bail!("{WHAT}: {} uses of one", v.len())
        }
        for x in v {
            calls.push((patch(x)?, at))
        }
    }
    Ok(Extension::hooks(code, slots, vec![(slots + 8, kind), (slots + 16, first), (slots + 24, other), (slots + 32, text)], calls))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Stand-ins: a message of kind 3 has that number behind its id.
    extern "win64" fn kind(a: u64, m: *const u64, b: u8) -> u64 {
        assert_eq!((a, b), (7, 1));
        unsafe { 0xabcd00 | *m.add(3) }
    }
    static LINE: std::sync::Mutex<(u64, u64, u64, u64, u64, u64)> = std::sync::Mutex::new((0, 0, 0, 0, 0, 0));
    extern "win64" fn line(a: u64, kind: u64, n: u64, c: u64, d: u64) -> u64 {
        *LINE.lock().unwrap() = (1, a, kind, n, c, d);
        70
    }
    extern "win64" fn other(a: u64, kind: u64, n: u64, c: u64, d: u64) -> u64 {
        *LINE.lock().unwrap() = (2, a, kind, n, c, d);
        71
    }
    extern "win64" fn text(out: *mut u64, kind: u64, n: u64, c: u64, d: u64) -> *mut u64 {
        unsafe {
            for (i, v) in [1, 2, 3, 4, kind, n, c, d].into_iter().enumerate() {
                *out.add(i) = v
            }
        }
        out
    }

    #[test]
    fn deleted_messages_are_a_group_of_their_own() {
        use windows_sys::Win32::System::Memory::*;
        let (mut c, [l, o, t], slots) = code();
        let room = crate::logged::tests::filled(&[100, 300]);
        for (i, v) in
            [room.as_ptr() as usize, kind as *const () as usize, line as *const () as usize, other as *const () as usize, text as *const () as usize, 16, 1]
                .into_iter()
                .enumerate()
        {
            c[slots + i * 8..][..8].copy_from_slice(&(v as u64).to_le_bytes())
        }
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
            let f: extern "win64" fn(u64, *const u64, u8) -> u8 = std::mem::transmute(at);
            // Only deleted ones that aren't in another group already.
            for (id, was, is) in [(100, 0xff, DELETED), (200, 0xff, 0xff), (300, 1, 1), (0, 0xff, 0xff), (400, 3, 3)] {
                assert_eq!(f(7, [9, 9, id, was].as_ptr(), 1), is, "{id}")
            }
            type Line = extern "win64" fn(u64, u64, u64, u64, u64) -> u64;
            let (a, b) = (std::mem::transmute::<*mut u8, Line>(at.add(l)), std::mem::transmute::<*mut u8, Line>(at.add(o)));
            let many = 1 << 40 | 5;
            assert_eq!((a(1, 2, 5, 4, 6), *LINE.lock().unwrap()), (70, (1, 1, 2, 5, 4, 6)));
            assert_eq!((a(1, DELETED as u64, 5, 4, 6), *LINE.lock().unwrap()), (70, (1, 1, 1, many, 4, 6)));
            assert_eq!((b(1, DELETED as u64, 5, 4, 6), *LINE.lock().unwrap()), (71, (2, 1, 1, many, 4, 6)));
            let g: extern "win64" fn(*mut u64, u64, u64, u64, u64) -> *mut u64 = std::mem::transmute(at.add(t));
            let mut out = [0u64; 8];
            let p = out.as_mut_ptr();
            assert_eq!((g(p, 1, 5, 6, 7), std::ptr::read_volatile(p as *const [u64; 8])), (p, [1, 2, 3, 4, 1, 5, 6, 7]));
            assert_eq!(g(p, 1, many, 6, 7), p);
            let out = std::ptr::read_volatile(p as *const [u64; 8]);
            assert_eq!(out[4..], [1, 5, 6, 7]);
            let s = |i: usize| std::str::from_utf8(std::slice::from_raw_parts(out[i] as *const u8, out[i + 1] as usize)).unwrap();
            assert_eq!(
                (s(0), s(2)),
                ("CUTECORD_DELETED_MESSAGE_COUNT", "{count, plural, =0 {No deleted messages} one {# deleted message} other {# deleted messages}}")
            );
            VirtualFree(at as _, 0, MEM_RELEASE);
        }
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let (b, p) = find(&pe).unwrap().place(pe.base, pe.base + 0x3000_0000).unwrap();
        println!(
            "{:x?} {:x?}",
            b[code().2..].chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>(),
            p.iter().map(|p| p.rva).collect::<Vec<_>>()
        );
        assert_eq!(p.len(), 12);
    }
}
