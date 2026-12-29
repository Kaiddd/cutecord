//! MessageLogger: embeds, and whatever else is below the text of a deleted message, in Vencord's colours.
//!
//! Vencord gives a deleted message its own values for some of the names Discord's colours have, and everything in it picks
//! those up. The client has one list of colours for all of its window, and makes what's below a message's text in one call.
//! For a deleted one, our code has the same names mean Vencord's colours for as long as that call takes.
use crate::{
    logged,
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;

/// The same ids in shared memory as in logged.rs, and before them its look: the text's colour (0: nothing changes). At 0x10 is
/// whether a deleted message is being made.
pub const ROOM: usize = logged::ROOM;
/// What Vencord changes. The first three get the text's colour, the others a darker red. Titles have no name of their own
/// in the client: they're links or strong text.
const NAMES: [&str; 5] = ["text-default", "text-muted", "interactive-icon-default", "text-link", "text-strong"];
/// How many bytes are in front of the colours: two counters, and what the theme has before them.
const BEFORE: usize = 0x278;

// The slots: the shared memory, Discord's function, where the id is in a message, and where the theme is in the second thing the
// function gets. Then where the colours are in the theme, four bytes each.
core::arch::global_asm!(
    r#"
.globl cc_embeds_below
.globl cc_embeds_slots
.globl cc_embeds_names
.globl cc_embeds_end
// (message, what it's drawn with, ..)
.p2align 4
cc_embeds_below:
    mov rax, [rip+cc_embeds_slots]
    cmp dword ptr [rax], 0
    je 3f
    cmp qword ptr [rax+16], 0
    jne 3f
    mov r10, [rip+cc_embeds_slots+16]
    mov r10, [rcx+r10]
    test r10, r10
    je 3f
    movabs r9, 0x9E3779B97F4A7C15
    imul r9, r10
    shr r9, 50
    mov r11d, 64
1:  cmp [rax+r9*8+0x1000], r10
    je 2f
    cmp qword ptr [rax+r9*8+0x1000], 0
    je 3f
    inc r9d
    and r9d, 0x3fff
    dec r11d
    jne 1b
3:  jmp [rip+cc_embeds_slots+8]
2:  mov r10, [rip+cc_embeds_slots+24]
    mov r10, [rdx+r10]
    test r10, r10
    je 3b
    push rbx
    push rsi
    push rdi
    sub rsp, 0x40
    mov rbx, r10
    mov rsi, rax
    mov qword ptr [rsi+16], 1
    lea rdi, [rip+cc_embeds_names]
    xor r9d, r9d
4:  mov r10d, [rdi+r9*4]
    mov r11d, [rbx+r10]
    mov [rsp+r9*4+0x20], r11d
    mov eax, [rsi]
    cmp r9d, 3
    jb 5f
    mov eax, 0xbe3535ff
5:  mov [rbx+r10], eax
    inc r9d
    cmp r9d, 5
    jne 4b
    call [rip+cc_embeds_slots+8]
    xor r9d, r9d
6:  mov r10d, [rdi+r9*4]
    mov r11d, [rsp+r9*4+0x20]
    mov [rbx+r10], r11d
    inc r9d
    cmp r9d, 5
    jne 6b
    mov qword ptr [rsi+16], 0
    add rsp, 0x40
    pop rdi
    pop rsi
    pop rbx
    ret
.p2align 3
cc_embeds_slots: .fill 4, 8, 0
cc_embeds_names: .fill 5, 4, 0
cc_embeds_end:
"#
);
extern "C" {
    fn cc_embeds_below();
    static cc_embeds_slots: u8;
    static cc_embeds_names: u8;
    static cc_embeds_end: u8;
}

/// The instructions, and where the slots and the places of the colours are.
fn code() -> (Vec<u8>, usize, usize) {
    unsafe {
        let a = cc_embeds_below as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_embeds_end)).to_vec(), at(&raw const cc_embeds_slots), at(&raw const cc_embeds_names))
    }
}

/// Which place these colours have among all of them. The program has its themes as text, with the names in the order the colours have in memory.
pub fn places(pe: &Pe, names: &[&str]) -> Result<Vec<usize>> {
    let all = Regex::new(r##""colors": ?\{((?:\s*"[a-z0-9-]+": ?"#[0-9a-f]{8}",?)+)\s*\}"##)?;
    let one = Regex::new(r##""([a-z0-9-]+)": ?"##)?;
    let mut lists = vec![];
    for at in pe.find_rdata(b"\"colors\": {")? {
        let Some(d) = (12..=17).rev().find_map(|n| pe.bytes(at, 1 << n)) else { continue };
        if let Some(c) = all.captures(d).filter(|c| c.get(0).unwrap().start() == 0) {
            lists.push(one.captures_iter(c.get(1).unwrap().as_bytes()).map(|c| c.get(1).unwrap().as_bytes()).collect::<Vec<_>>())
        }
    }
    let Some(l) = lists.first() else { bail!("no themes") };
    if lists.iter().any(|x| x != l) || !l.windows(2).all(|w| w[0] < w[1]) {
        bail!("themes with different colours")
    }
    names.iter().map(|n| l.iter().position(|x| *x == n.as_bytes()).with_context(|| format!("no colour {n}"))).collect()
}

pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "colours of embeds";
    let number = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
    let to = |at: usize, b: &[u8]| (at + 4).wrapping_add(i32::from_le_bytes(b.try_into().unwrap()) as isize as usize);

    // Makes what's below a message's text, with the message in r15 and what it's drawn with in r12: mov r8, [r12 + theme]; lea r13, [r8 + colours]
    let start = Regex::new(r"(?s-u)\x49\x89\xd4\x49\x89\xcf.*?\x4d\x8b\x84\x24(....)\x4d\x8d\xa8(....)")?;
    // Its embeds, if there are any: mov rsi, [r15 + number]; test rsi, rsi; je; mov rdi, [r15 + id]; mov r14, [r15 + embeds]
    let embeds = Regex::new(r"(?s-u)\x49\x8b\xb7(....)\x48\x85\xf6\x74.\x49\x8b\xbf(....)\x4d\x8b\xb7(....)")?;
    // A note that has the message's id in its name: mov rcx, [r15 + id]; ..; call
    let note = Regex::new(r"(?s-u)\x49\x8b\x8f(....).{0,48}?\xe8(....)")?;
    let notes = pe.users_of(b"\x1cthread-role-mention-failure-\xc0")?;
    let mut found = vec![];
    for f in notes.iter().map(|n| pe.callers(*n)).collect::<Result<Vec<_>>>()?.concat() {
        let (a, z) = pe.function_range(f)?;
        let d = pe.bytes(a, z - a).context("code")?;
        let (Some(s), Some(e)) = (start.captures(&d[..d.len().min(0x400)]), embeds.captures(d)) else { continue };
        if number(&e[3]) + 8 != number(&e[1]) || number(&s[2]) != BEFORE {
            continue;
        }
        if note.captures_iter(d).any(|c| c[1] == e[2] && notes.contains(&to(a + c.get(2).unwrap().start(), &c[2]))) {
            found.push((a, number(&e[2]), number(&s[1])))
        }
    }
    found.dedup();
    let [(below, id, theme)] = found[..] else { bail!("{WHAT}: found {} places below a message", found.len()) };
    // It calls itself for what's in a forwarded message, which belongs to the one it's in.
    let calls: Vec<_> = pe.callers(below)?.into_iter().filter(|c| pe.function_start(*c).is_ok_and(|f| f != below)).collect();
    if calls.is_empty() || calls.len() > 3 {
        bail!("{WHAT}: {} uses", calls.len())
    }

    let at = places(pe, &NAMES).with_context(|| WHAT.to_string())?;
    // Where text gets its colour, strong and muted text are at the places those names have: mov edx, [rdi + colour] for each.
    let strong =
        Regex::new(r"(?s-u)\x41\x80\x7f.\x00\x74.\x8b\x97(....)\xe9....\x41\x80\x7f.\x00\x74.\x8b\x97(....)\xe9....\x8b\x97....\xe9....\x41\x80\x7f.\x01")?;
    let (_, d) = pe.section(".text")?;
    let c = strong.captures(d).with_context(|| format!("{WHAT}: no colours to compare with"))?;
    if (number(&c[1]), number(&c[2])) != (at[4] * 4, at[1] * 4) {
        bail!("{WHAT}: the colours are somewhere else")
    }

    let (mut code, slots, names) = code();
    for (i, n) in [id, theme].into_iter().enumerate() {
        code[slots + 16 + i * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes())
    }
    for (i, n) in at.into_iter().enumerate() {
        code[names + i * 4..][..4].copy_from_slice(&((BEFORE + n * 4) as u32).to_le_bytes())
    }
    let calls = calls
        .into_iter()
        .map(|c| Ok((Patch { what: WHAT.into(), rva: c + 1, old: pe.bytes(c + 1, 4).context("code")?.into(), new: vec![] }, 0)))
        .collect::<Result<_>>()?;
    Ok(Extension::hooks(code, slots, vec![(slots + 8, below)], calls))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static SEEN: Mutex<Vec<[u32; 6]>> = Mutex::new(vec![]);
    static AGAIN: Mutex<usize> = Mutex::new(0);
    // A stand-in: what the colours are while it runs. For a forwarded message it runs once more, like Discord's.
    extern "win64" fn below(message: *const u64, with: *const *mut u32, small: u8) -> u64 {
        unsafe {
            let c = *with.add(1);
            SEEN.lock().unwrap().push(std::array::from_fn(|i| c.add(i).read_volatile()));
            let again = std::mem::take(&mut *AGAIN.lock().unwrap());
            if again != 0 {
                let f: extern "win64" fn(*const u64, *const *mut u32, u8) -> u64 = std::mem::transmute(again);
                assert_eq!(f(message, with, small), 7100)
            }
            *message.add(1) + small as u64 * 1000
        }
    }

    #[test]
    fn a_deleted_message_has_colours_of_its_own() {
        use windows_sys::Win32::System::Memory::*;
        let (mut c, slots, names) = code();
        let mut room = logged::tests::filled(&[100, 101]);
        let at = room.as_mut_ptr();
        for (i, v) in [at as usize, below as *const () as usize, 8, 8].into_iter().enumerate() {
            c[slots + i * 8..][..8].copy_from_slice(&(v as u64).to_le_bytes())
        }
        // The first of the six stays as it is.
        for i in 0..5u32 {
            c[names + i as usize * 4..][..4].copy_from_slice(&(4 + i * 4).to_le_bytes())
        }
        const PLAIN: [u32; 6] = [1, 2, 3, 4, 5, 6];
        const RED: [u32; 6] = [1, 0xf04747ff, 0xf04747ff, 0xf04747ff, 0xbe3535ff, 0xbe3535ff];
        unsafe {
            let code = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), code, c.len());
            let f: extern "win64" fn(*const u64, *const *mut u32, u8) -> u64 = std::mem::transmute(code);
            let colors = Box::into_raw(Box::new(PLAIN)) as *mut u32;
            let with = [std::ptr::null_mut(), colors];
            let run = |id: u64| -> Vec<[u32; 6]> {
                assert_eq!(f([9, id].as_ptr(), with.as_ptr(), 7), id + 7000);
                assert_eq!((std::array::from_fn(|i| colors.add(i).read_volatile()), at.add(2).read_volatile()), (PLAIN, 0));
                std::mem::take(&mut *SEEN.lock().unwrap())
            };
            // Only with a look for deleted messages that colours the text.
            assert_eq!(run(100), [PLAIN]);
            at.write_volatile(0xf04747ff);
            for id in [100, 101] {
                assert_eq!(run(id), [RED])
            }
            for id in [0, 102, u64::MAX - 8000] {
                assert_eq!(run(id), [PLAIN])
            }
            *AGAIN.lock().unwrap() = code as usize;
            assert_eq!(run(100), [RED, RED]);
            // Everything the caller counts on is kept.
            let kept: u64;
            std::arch::asm!("push rbx", "push rsi", "push rdi", "mov rbx, 5", "mov rsi, 6", "mov rdi, 7", "mov r15, rsp", "and rsp, -16", "sub rsp, 32", "call r14", "mov rsp, r15", "imul rbx, rbx, 100", "imul rsi, rsi, 10", "lea r15, [rbx+rsi]", "add r15, rdi", "pop rdi", "pop rsi", "pop rbx",
                in("r14") code, inout("rcx") [9u64, 100].as_ptr() => _, inout("rdx") with.as_ptr() => _, inout("r8") 7u64 => _, out("r15") kept, out("rax") _, out("r9") _, out("r10") _, out("r11") _, out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _);
            assert_eq!((kept, std::mem::take(&mut *SEEN.lock().unwrap())), (567, vec![RED]));
            drop(Box::from_raw(colors as *mut [u32; 6]));
            VirtualFree(code as _, 0, MEM_RELEASE);
        }
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        assert_eq!(places(&pe, &["activity-timebar-progress-background", "white"]).unwrap(), [0, 751]);
        assert!(places(&pe, &["no-such-colour"]).is_err());
        let (b, p) = find(&pe).unwrap().place(pe.base, pe.base + 0x3000_0000).unwrap();
        println!(
            "{:x?} {:x?}",
            b[code().1..].chunks(8).map(|c| c.iter().rev().fold(0u64, |n, b| n << 8 | *b as u64)).collect::<Vec<_>>(),
            p.iter().map(|p| p.rva).collect::<Vec<_>>()
        );
        assert_eq!(p.len(), 1);
    }
}
