//! MessageLogger: what can't be done with a message that was deleted isn't offered for it.
//!
//! As in Vencord, its menu has no edit, reply, delete and so on, the up arrow edits the message before it, and
//! "+:emoji:" reacts to that one. Discord asks a function for each entry of the menu, one for the reactions on top
//! of it, one for the buttons that show up over a message and one for whether a message can be edited. Our code runs in place of those: for a message in the memory
//! shared with cutecord it gives the answer they have for "no", and for any other it goes on to them. The last
//! message, for the reaction, it looks for by itself, the way Discord does.
use crate::{
    logged,
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;

/// The shared memory is like the one for the red messages: a `logged::Marks` fills it.
pub const ROOM: usize = logged::ROOM;
/// The entries Vencord takes away.
const GONE: [&str; 11] = ["add-reaction", "edit", "reply", "forward", "thread", "pin", "delete", "mark-unread", "apps", "bookmark", "reminder"];

// The slots: the shared memory, four functions of Discord's, then numbers: which entries go (a bit each),
// where the message is in what an entry is made from, where it is in the menu, where the id is in a message, and
// where a channel has the ring of its messages: size, start of the memory, first one, how many.
// Everything Discord's functions get stays as it is, so that they can go on as if they had been called themselves.
core::arch::global_asm!(
    r#"
.globl cc_kept_entry
.globl cc_kept_quick
.globl cc_kept_edit
.globl cc_kept_last
.globl cc_kept_hover
.globl cc_kept_slots
.globl cc_kept_end
.p2align 4
cc_kept_entry:
    movzx eax, byte ptr [r8]
    cmp eax, 63
    ja 1f
    mov r10, [rip+cc_kept_slots+32]
    bt r10, rax
    jnc 1f
    mov rax, [rdx]
    add rax, [rip+cc_kept_slots+40]
    mov rax, [rax]
    mov rax, [rax]
    call 7f
    je 1f
    mov qword ptr [rcx], -1
    mov rax, rcx
    ret
1:  jmp [rip+cc_kept_slots+8]
.p2align 4
cc_kept_quick:
    mov rax, [rip+cc_kept_slots+48]
    mov rax, [rcx+rax]
    call 7f
    je 1f
    xor eax, eax
    ret
1:  jmp [rip+cc_kept_slots+16]
.p2align 4
cc_kept_edit:
    mov rax, rcx
    call 7f
    je 1f
    xor eax, eax
    ret
1:  jmp [rip+cc_kept_slots+24]
.p2align 4
cc_kept_last:
    mov rax, [rip+cc_kept_slots+88]
    mov r8, [rcx+rax]
2:  sub r8, 1
    jb 1f
    mov rax, [rip+cc_kept_slots+80]
    mov rax, [rcx+rax]
    add rax, r8
    mov rdx, [rip+cc_kept_slots+64]
    mov rdx, [rcx+rdx]
    cmp rax, rdx
    jb 3f
    sub rax, rdx
3:  shl rax, 4
    mov rdx, [rip+cc_kept_slots+72]
    add rax, [rcx+rdx]
    cmp byte ptr [rax+8], 0
    jne 2b
    mov rax, [rax]
    add rax, 16
    call 7f
    jne 2b
    mov rdx, r11
    mov eax, 1
    ret
1:  xor eax, eax
    ret
.p2align 4
cc_kept_hover:
    mov rax, r8
    call 7f
    je 1f
    xor eax, eax
    mov [rcx], rax
    mov [rcx+8], rax
    mov [rcx+15], rax
    mov rax, rcx
    ret
1:  jmp [rip+cc_kept_slots+96]
// Whether the message in rax is there: not zero. Only changes rax, r9, r10 and r11.
7:  add rax, [rip+cc_kept_slots+56]
    mov r11, [rax]
    mov r9, [rip+cc_kept_slots]
    movabs rax, 0x9E3779B97F4A7C15
    imul rax, r11
    shr rax, 50
    mov r10d, 64
3:  cmp qword ptr [r9+rax*8+0x1000], 0
    je 5f
    cmp [r9+rax*8+0x1000], r11
    je 4f
    inc eax
    and eax, 0x3fff
    dec r10d
    jne 3b
    ret
4:  test r11, r11
5:  ret
.p2align 3
cc_kept_slots: .fill 13, 8, 0
cc_kept_end:
"#
);
extern "C" {
    fn cc_kept_entry();
    fn cc_kept_quick();
    fn cc_kept_edit();
    fn cc_kept_last();
    fn cc_kept_hover();
    static cc_kept_slots: u8;
    static cc_kept_end: u8;
}

/// The instructions, where each of the five parts starts and where the slots are.
fn code() -> (Vec<u8>, [usize; 5], usize) {
    unsafe {
        let a = cc_kept_entry as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        let parts = [cc_kept_entry as *const (), cc_kept_quick as _, cc_kept_edit as _, cc_kept_last as _, cc_kept_hover as _].map(|p| at(p as _));
        (std::slice::from_raw_parts(a, at(&raw const cc_kept_end)).to_vec(), parts, at(&raw const cc_kept_slots))
    }
}

fn number(b: &[u8]) -> usize {
    u32::from_le_bytes(b.try_into().unwrap()) as usize
}

/// The id of each entry, from the code that returns them: `lea rax, [id]; mov edx, length; ret`, the last two
/// maybe shared with others. None for those that have two.
fn ids(pe: &Pe, table: usize) -> Vec<Option<String>> {
    let rel = |at: usize| Some((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4)?.try_into().ok()?) as isize as usize));
    let one = |at: usize| {
        if pe.bytes(at, 3)? != [0x48, 0x8d, 0x05] {
            return None;
        }
        let (text, mut t) = (rel(at + 3)?, at + 7);
        match pe.bytes(t, 1)?[0] {
            0xeb => t = (t + 2).wrapping_add(pe.bytes(t + 1, 1)?[0] as i8 as isize as usize),
            0xe9 => t = rel(t + 1)?,
            _ => {}
        }
        let d = pe.bytes(t, 6)?;
        if d[0] != 0xba || d[5] != 0xc3 {
            return None;
        }
        String::from_utf8(pe.bytes(text, Some(number(&d[1..5])).filter(|n| *n < 64)?)?.to_vec()).ok()
    };
    (0..64).map(|i| one((rel(table + i * 4)?).wrapping_sub(4 + i * 4))).collect()
}

pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "menu of deleted messages";
    let one = |v: Vec<usize>, what: &str| -> Result<usize> {
        let [x] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
        Ok(x)
    };
    let only = |re: &str, what: &str| -> Result<usize> { one(pe.code_matches(&Regex::new(re)?)?, what) };
    let to = |at: usize| -> Result<usize> { Ok((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4).context("code")?.try_into()?) as isize as usize)) };
    let n = |at: usize| -> Result<usize> { Ok(number(pe.bytes(at, 4).context("code")?)) };
    let patch =
        |call: usize| -> Result<Patch> { Ok(Patch { what: WHAT.into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("code")?.into(), new: vec![] }) };
    let has = |f: usize, what: &[u8]| -> Result<bool> {
        let (a, z) = pe.function_range(f)?;
        Ok(memchr::memmem::find(pe.bytes(a, z - a).context("code")?, what).is_some())
    };

    // What makes an entry: mov r13, [rdx]; movzx eax, byte [r8]; and a jump by that.
    let entry = pe.function_start(only(r"(?s-u)\x4c\x8b\x2a\x41\x0f\xb6\x00\x48\x8d\x0d....\x48\x63\x04\x81\x48\x01\xc8\xff\xe0", "ways to make an entry")?)?;
    let (_, end) = pe.function_range(entry)?;
    // "None" is mov [rsi], -1, with rsi from rcx.
    let none = |f| Ok::<_, anyhow::Error>(has(f, &[0x48, 0xc7, 0x06, 255, 255, 255, 255])? && has(f, &[0x48, 0x89, 0xce])?);
    if !none(entry)? {
        bail!("{WHAT}: every entry is always there")
    }
    // Its entries' ids, from a function it calls: movzx eax, byte [rcx]; and a jump by that.
    let mut bits = vec![];
    for at in pe.code_matches(&Regex::new(r"(?s-u)\x0f\xb6\x01\x48\x8d\x15....\x48\x63\x04\x82\x48\x01\xd0\xff\xe0")?)? {
        let ids = ids(pe, to(at + 6)?);
        if ids[0].as_deref() != Some(GONE[0]) || !pe.callers(at)?.iter().any(|c| (entry..end).contains(c)) {
            continue;
        }
        let mut b = 0u64;
        for g in GONE {
            let v: Vec<usize> = (0..64).filter(|i| ids[*i].as_deref() == Some(g)).collect();
            b |= 1 << one(v, g)?;
        }
        bits.push(b as usize);
    }
    let bits = one(bits, "lists of entries")?;
    // Both callers compare what they got with -1.
    let entries = pe.callers(entry)?;
    for c in &entries {
        let d = pe.bytes(c + 5, 16).context("code")?;
        if !d.windows(4).any(|w| matches!(w[0], 0x48 | 0x49) && w[1] == 0x83 && w[2] & 0xf8 == 0xf8 && w[3] == 255) {
            bail!("{WHAT}: unexpected use of an entry")
        }
    }
    if entries.is_empty() {
        bail!("{WHAT}: no entries")
    }

    // What makes the menu copies the message: mov rdx, [rdi + message]; lea rcx, ..; call; nop; lea rdx, ..; mov r8d, size
    let at = only(r"(?s-u)\x48\x8b\x97....\x48\x8d\x8d....\xe8....\x90\x48\x8d\x95....\x41\xb8....\x4c\x8b\xb5....\x4c\x89\xf1\xe8....\x4c\x89\xb5", "menus")?;
    let (message, copy, size) = (n(at + 3)?, to(at + 15)?, pe.bytes(at + 29, 4).context("code")?);
    // An entry copies it again: mov r12, [r13 + from]; call; mov .., rax; mov rdx, [r12]; lea rcx, ..; call the same; and the same size.
    let re = Regex::new(r"(?s-u)\x4d\x8b\x65(.)\xe8....\x48\x89\x85....\x49\x8b\x14\x24\x48\x8d\x8d....\xe8(....)\x90\x48\x8d\x95....\x41\xb8(....)")?;
    let v = re
        .captures_iter(pe.bytes(entry, end - entry).context("code")?)
        .filter(|c| to(entry + c.get(2).unwrap().start()).is_ok_and(|t| t == copy) && &c[3] == size)
        .map(|c| c[1][0] as usize)
        .collect();
    let from = one(v, "messages of an entry")?;

    // Whether there are reactions to pick from: not with a selection, else a check of [rcx + message].
    let quick = only(
        r"(?s-u)\x48\x83\x79.\xff\x74.\x31\xf6\xeb.\x48\x89\xce\x4c\x8d\x05....\x48\x8d\x7d.\x48\x89\xf9\xe8....\x48\x8b\x17\x48\x83\xc2\x10\x4c\x8b\x86....\x48\x8d\x4d.\xe8",
        "checks for reactions",
    )?;
    if n(quick + 43)? != message {
        bail!("{WHAT}: reactions for something else")
    }
    // That one looks its channel up: add rdi, channel. The message's own id is right before it.
    let check = to(quick + 52)?;
    let id = Regex::new(r"(?s-u)\x48\x81\xc7(....)\x4c\x89\xe1\x48\x89\xfa\xe8")?
        .captures(pe.bytes(check, 0x80).context("code")?)
        .map(|c| number(&c[1]))
        .context("menu of deleted messages: no channel")?
        - 8;
    // It says no to everything for messages it knows nothing about: xmm0 is zero; movdqu [rsi], xmm0; mov qword [rsi + 15], 0
    if !has(check, &[0xf3, 0x0f, 0x7f, 0x06, 0x48, 0xc7, 0x46, 15, 0, 0, 0, 0])? {
        bail!("{WHAT}: other permissions")
    }
    let quick = pe.function_start(quick)?;
    let quicks = pe.callers(quick)?;
    if quicks.is_empty() {
        bail!("{WHAT}: no reactions")
    }

    // The buttons over a message ask that too.
    let bars = pe.users_of(b"MessageHoverBar")?;
    let bar = one(pe.callers(check)?.into_iter().filter(|c| pe.function_start(*c).is_ok_and(|f| bars.contains(&f))).collect(), "bars with buttons")?;

    // The up arrow goes through the messages: lea rcx, [r12 + 16]; mov rdx, rsi; call; ..; test al, al; je
    let edit = only(
        r"(?s-u)\x4d\x8d\x77\xf0\x4d\x8b\x67\xf0\x49\x8d\x4c\x24\x10\x48\x89\xf2\xe8....\x48\x89\xe9\x4c\x89\xea\x84\xc0\x74",
        "searches for a message to edit",
    )? + 16;
    // and uses the id of the one it found: mov rcx, [r12 + 16 + id]
    if !has(edit, &[&[0x49, 0x8b, 0x8c, 0x24][..], &(id as u32 + 16).to_le_bytes()].concat())? {
        bail!("{WHAT}: ids are somewhere else")
    }

    // The last message of a channel, from the end of a ring: its length; no messages; the memory, the first one and the size.
    let last = only(
        r"(?s-u)\x48\x8b\x89....\x48\x8d\x15....\xe8....\x48\x29\xc2\x75.\x31\xc0\x31\xc9\x45\x31\xc0\x4c\x8b\x8e....\x4d\x85\xc0\x75.\xeb.\x48\x03\x86....\x48\x8b\x8e",
        "last messages",
    )?;
    let (len, start, first, size) = (n(last + 3)?, n(last + 34)?, n(last + 48)?, n(last + 55)?);
    let last = pe.function_start(last)?;
    // Goes back 16 bytes at a time to one with a zero in it: cmp [rdx + 8], 0; and gives its id: mov rax, [rdx]; mov rdx, [rax + 16 + id]
    if !has(last, &[0x48, 0x83, 0xc2, 0xf0])?
        || !has(last, &[0x80, 0x7a, 8, 0])?
        || !has(last, &[&[0x48, 0x8b, 0x02, 0x48, 0x8b, 0x90][..], &(id as u32 + 16).to_le_bytes(), &[0xb8, 1, 0, 0, 0]].concat())?
    {
        bail!("{WHAT}: the last message is found differently")
    }
    // Where "+:emoji:" asks for it: after looking for the plus and the colon.
    let v = pe
        .callers(last)?
        .into_iter()
        .filter(|c| b"+:".iter().all(|l| pe.function_start(*c).and_then(|f| has(f, &[0x41, 0xb8, *l, 0, 0, 0])).unwrap_or(false)))
        .collect();
    let react = one(v, "reactions by text")?;

    let (mut code, parts, slots) = code();
    for (i, n) in [bits, from, message, id, size, start, first, len].into_iter().enumerate() {
        code[slots + 32 + i * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes())
    }
    let mut calls = vec![(patch(edit)?, parts[2]), (patch(react)?, parts[3]), (patch(bar)?, parts[4])];
    for c in entries {
        calls.push((patch(c)?, parts[0]))
    }
    for c in quicks {
        calls.push((patch(c)?, parts[1]))
    }
    Ok(Extension::hooks(code, slots, vec![(slots + 8, entry), (slots + 16, quick), (slots + 24, to(edit + 1)?), (slots + 96, check)], calls))
}

/// A message you delete yourself stays where it is until Discord's server says that it's gone, which is when it gets red. Without this, the
/// client takes it out as soon as its own request went well, and showing it again would put it below the newest message.
///
/// What runs after such a request: take the message out of its channel, forget the one kept for it, then tell the rest of the client twice.
/// Only the first of these calls goes away.
pub fn stays(pe: &Pe) -> Result<Vec<Patch>> {
    let found = pe.code_matches(&Regex::new(
        r"(?s-u)\x48\x8d\x54\x24\x40\x4c\x8d\x4c\x24\x30\x41\xb8\x01\x00\x00\x00\xe8....\x48\x89\xf1\x48\x89\xda\x49\x89\xf8\xe8....\xc6\x44\x24\x40\x09\x48\x89\x5c\x24\x48\x48\x8d\x54\x24\x40\x48\x89\xf1\x45\x31\xc0\xe8....\x48\xb8\x0e\x00\x00\x00\x00\x00\x00\x80\x48\x89\x44\x24\x40",
    )?)?;
    let [at] = found[..] else { bail!("own deletions: found {} places", found.len()) };
    let call = at + 16;
    // It's only for deletions: the function has nothing else in it, and more than one way of deleting ends there.
    let (start, end) = pe.function_range(call)?;
    let callers = pe.callers(start)?.len();
    if end - start > 0xc0 || !(2..=10).contains(&callers) {
        bail!("own deletions: another function ({} bytes, {callers} callers)", end - start)
    }
    let old = pe.bytes(call, 5).context("own deletions: cut off")?;
    Ok(vec![Patch { what: "own deletions".into(), rva: call, old: old.into(), new: vec![0x0f, 0x1f, 0x44, 0, 0] }])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::arch::asm;

    // A stand-in for Discord's functions: says what it got, and changes everything a function may change.
    core::arch::global_asm!(
        r#"
    cc_kept_test:
        mov rax, rcx
        add rax, rdx
        add rax, r8
        add rax, 5
        xor ecx, ecx
        xor edx, edx
        mov r8, -1
        mov r9, -1
        mov r10, -1
        mov r11, -1
        ret
    "#
    );
    extern "C" {
        fn cc_kept_test();
    }

    #[test]
    fn deleted_messages_offer_less() {
        use windows_sys::Win32::System::Memory::*;
        let ids: Vec<u64> = (1..3000).map(|i| 1_400_000_000_000_000_000 + (i << 22)).collect();
        let room = logged::tests::filled(&ids);
        let (mut c, parts, slots) = code();
        for (i, v) in [
            room.as_ptr() as u64,
            cc_kept_test as *const () as u64,
            cc_kept_test as *const () as u64,
            cc_kept_test as *const () as u64,
            1 << 0 | 1 << 5 | 1 << 63,
            0x50,
            0x80,
            0x18,
            8,
            16,
            24,
            32,
            cc_kept_test as *const () as u64,
        ]
        .into_iter()
        .enumerate()
        {
            c[slots + i * 8..][..8].copy_from_slice(&v.to_le_bytes())
        }
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
            // Calls one part; the registers it must keep are checked.
            let call = |part: usize, a: u64, b: u64, x: u64| -> u64 {
                let (r, kept): (u64, u64);
                asm!("push rbx", "push rbp", "mov rbx, 77", "mov rbp, 78", "mov r12, rsp", "and rsp, -16", "sub rsp, 32", "call r14", "add rsp, 32", "mov r15, r12", "and r15, -16", "sub r15, rsp", "mov rsp, r12", "add r15, rbx", "add r15, rbp", "pop rbp", "pop rbx",
                    in("r14") at.add(part), in("rcx") a, in("rdx") b, in("r8") x, lateout("rax") r, lateout("r15") kept, out("r12") _, clobber_abi("win64"));
                assert_eq!(kept, 155);
                r
            };
            for (id, gone) in [(ids[0], true), (ids[2998], true), (ids[0] + 1, false), (0, false)] {
                let message = [0u64, 0, 0, id];
                let held = message.as_ptr() as u64;
                let mut env = [0u64; 20];
                env[10] = &raw const held as u64;
                env[16] = held;
                let env = env.as_ptr() as u64;
                for (tag, listed) in [(0u8, true), (5, true), (63, true), (1, false), (62, false), (64, false), (255, false)] {
                    let (mut out, action) = ([3u64; 2], [tag, 9]);
                    let (o, e, x) = (out.as_mut_ptr() as u64, &raw const env as u64, action.as_ptr() as u64);
                    let r = call(parts[0], o, e, x);
                    if gone && listed {
                        assert_eq!((r, std::ptr::read_volatile(&out)), (o, [u64::MAX, 3]))
                    } else {
                        assert_eq!((r, std::ptr::read_volatile(&out)), (o.wrapping_add(e).wrapping_add(x) + 5, [3, 3]))
                    }
                }
                assert_eq!(call(parts[1], env, 6, 7), if gone { 0 } else { env + 18 });
                assert_eq!(call(parts[2], held, 6, 7), if gone { 0 } else { held + 18 });
                let mut may = [1u8; 24];
                let m = may.as_mut_ptr() as u64;
                let r = call(parts[4], m, 6, held);
                let mut want = [0u8; 24];
                want[23] = 1;
                assert_eq!((r, std::ptr::read_volatile(&may)), if gone { (m, want) } else { (m.wrapping_add(held) + 11, [1; 24]) });
            }
            // The ring: from the third place on, over its end. Every fourth is one Discord skips by itself.
            let (a, b) = (ids[7], ids[0] + 1);
            for (list, last) in [
                (vec![], None),
                (vec![b], Some(b)),
                (vec![b, b + 1], Some(b + 1)),
                (vec![b, b + 1, a], Some(b + 1)),
                (vec![b, a, a, 5, a], Some(b)),
                (vec![a, a], None),
                (vec![b, b + 1, b + 2, 5], Some(b + 2)),
                (vec![b, b + 1, a, 5, a], Some(b + 1)),
            ] {
                let held: Vec<[u64; 6]> = list.iter().map(|i| [0, 0, 0, 0, 0, *i]).collect();
                let mut ring = [[1u64, 1]; 5];
                for (i, h) in held.iter().enumerate() {
                    ring[(i + 2) % 5] = [h.as_ptr() as u64, 0xff00 | (i % 4 == 3) as u64]
                }
                let channel = [0u64, 5, ring.as_ptr() as u64, 2, held.len() as u64];
                let (r, id): (u64, u64);
                asm!("mov r12, rsp", "and rsp, -16", "sub rsp, 32", "call r14", "mov rsp, r12", in("r14") at.add(parts[3]), in("rcx") channel.as_ptr(), lateout("rax") r, lateout("rdx") id, out("r12") _, clobber_abi("win64"));
                assert_eq!((r == 1).then_some(id), last);
            }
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
        assert_eq!(p.len(), 7);
        let own = stays(&pe).unwrap();
        println!("{own:x?}");
        assert!(own.len() == 1 && own[0].old[0] == 0xe8 && own[0].new.len() == 5);
        // What's called there takes a message out of a channel, for refused edits and deletions as well: those stay as they are.
        let to = (own[0].rva + 5) as i64 + i32::from_le_bytes(own[0].old[1..].try_into().unwrap()) as i64;
        assert!(pe.callers(to as usize).unwrap().len() > 1);
    }
}
