//! FixImagesQuality: Discord loads the pictures of messages the way Vencord asks for them.
//!
//! Discord makes the address of a picture for the size it's shown in, except on hosts whose addresses it leaves alone.
//! Where it looks at the host, our code also leaves alone the addresses `messages::picture` made. If there's more room
//! than a picture in chat ever gets (550x350), it's the big view, and that gets the original.
use crate::{
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::sync::atomic::AtomicBool;

/// Shared memory: whose turn it is, then room for 32 addresses, which Discord copies right away.
pub const ROOM: usize = 0x800 + 32 * 0x800;
/// Whether Discord has our code.
pub static ON: AtomicBool = AtomicBool::new(false);
/// Vencord's limit for pictures in chat.
pub const LIMIT: u64 = 2000 * 1200;
/// How our addresses end, maybe with a width and a height.
pub const END: &str = "&animated=true";

// In place of the function that says whether the host is one of those. The address is in rbx, its length in rdi, the size it's for
// in r15 (two doubles).
core::arch::global_asm!(
    r#"
.globl cc_sized
.globl cc_sized_memory
.globl cc_sized_hosts
.globl cc_sized_end
.p2align 4
cc_sized:
    sub rsp, 0x28
    call [rip+cc_sized_hosts]
    add rsp, 0x28
    test al, al
    jne 9f
    cmp rdi, 64
    jb 9f
    lea r8, [rbx+rdi-14]
    lea r9, [rbx+rdi-48]
    movabs r10, 0x6574616d696e6126 // "&animate"
1:  cmp [r8], r10
    jne 2f
    cmp dword ptr [r8+8], 0x72743d64 // "d=tr"
    jne 2f
    cmp word ptr [r8+12], 0x6575 // "ue"
    je 3f
2:  dec r8
    cmp r8, r9
    jae 1b
9:  ret
3:  movsd xmm0, qword ptr [r15]
    mulsd xmm0, qword ptr [r15+8]
    comisd xmm0, qword ptr [rip+8f]
    mov al, 1
    jbe 9b
// The original has the same address, but on another host.
    mov rdi, r8
    sub rdi, rbx
    xor eax, eax
    mov r9, [rip+cc_sized_memory]
    test r9, r9
    je 9b
    cmp rdi, 0x700
    ja 9b
    movabs r10, 0x69642e616964656d // "media.di"
    cmp [rbx+8], r10
    jne 9b
    inc eax
    lock xadd dword ptr [r9], eax
    and eax, 31
    inc eax
    shl eax, 11
    add r9, rax
    movups xmm0, [rip+7f]
    movups xmm1, [rip+7f+11]
    movups [r9], xmm0
    movups [r9+11], xmm1
    lea rcx, [rdi-29]
    sub rdi, 2
    push rsi
    push rdi
    lea rsi, [rbx+29]
    lea rdi, [r9+27]
    rep movsb
    pop rdi
    pop rsi
    mov rbx, r9
    mov al, 1
    ret
.p2align 3
8:  .double 600000
7:  .ascii "https://cdn.discordapp.com/"
.p2align 3
cc_sized_memory: .quad 0
cc_sized_hosts: .quad 0
cc_sized_end:
"#
);
extern "C" {
    fn cc_sized();
    static cc_sized_memory: u8;
    static cc_sized_hosts: u8;
    static cc_sized_end: u8;
}

/// The instructions, and where in them the shared memory's address and that of Discord's function go.
fn code() -> (Vec<u8>, usize, usize) {
    unsafe {
        let a = cc_sized as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_sized_end)).to_vec(), at(&raw const cc_sized_memory), at(&raw const cc_sized_hosts))
    }
}

pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "sizes of pictures";
    let int = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap());
    let to = |at: usize| -> Result<usize> { Ok((at + 4).wrapping_add_signed(int(pe.bytes(at, 4).context("code")?) as isize)) };
    // mov rdi, r8; mov rbx, rdx; ..; movss xmm6, [rbp + how many pixels one is]; mov r15, [rbp + size]
    let given = Regex::new(r"(?s-u)^.{20,80}\x4c\x89\xc7\x48\x89\xd3.{4,20}\xf3\x0f\x10\xb5(....)\x4c\x8b\xbd(....)")?;
    // The host: lea rcx, ..; mov [rcx], rax; mov [rcx + 8], rdx; lea rdx, hosts; mov r8d, how many; call; test al, al; je
    let host = Regex::new(r"(?s-u)\x48\x8d\x4d.\x48\x89\x01\x48\x89\x51\x08\x48\x8d\x15(....)\x41\xb8(.)\x00\x00\x00\xe8(....)\x84\xc0\x0f\x84")?;
    // How big it will be: mov rcx, r14; mov rdx, r15; movaps xmm2, xmm6; call. That starts with both of the size.
    let big = Regex::new(r"(?s-u)\x4c\x89\xf1\x4c\x89\xfa\x0f\x28\xd6\xe8(....)")?;
    // Left alone, it's copied: mov rdx, rbx; mov r8, rdi; call; ..; mov [r12 + 10h], rdi
    let copied = Regex::new(r"(?s-u)\x48\x89\xda\x49\x89\xf8\xe8....\x4c\x8b\x65.\x4d\x89\x34\x24\x4d\x89\x7c\x24\x08\x49\x89\x7c\x24\x10")?;
    let mut found = vec![];
    for at in pe.code_matches(&big)? {
        let (a, z) = pe.function_range(at)?;
        let d = pe.bytes(a, z - a).context("code")?;
        let (Some(g), Some(h), Some(b)) = (given.captures(d), host.captures(d), big.captures(d)) else { continue };
        if int(&g[1]) != int(&g[2]) + 8 || !copied.is_match(d) || host.find_iter(d).count() != 1 {
            continue;
        }
        let sizes = pe.bytes(to(a + b.get(1).unwrap().start())?, 0x60).context("code")?;
        if memchr::memmem::find(sizes, b"\xf2\x44\x0f\x10\x12\xf2\x44\x0f\x10\x4a\x08").is_none() {
            continue;
        }
        // The first host is the one of the originals.
        let list = to(a + h.get(1).unwrap().start())?;
        let name = pe.u64_at(list).and_then(|p| p.checked_sub(pe.base)).and_then(|p| pe.bytes(p, 18));
        if name != Some(b"cdn.discordapp.com") || pe.u64_at(list + 8) != Some(18) {
            continue;
        }
        let c = h.get(3).unwrap();
        found.push((a + c.start(), c.as_bytes().to_vec(), to(a + c.start())?));
    }
    let [(at, old, hosts)] = &found[..] else { bail!("{WHAT}: found {}", found.len()) };
    let (code, memory, next) = code();
    Ok(Extension::hooks(code, memory, vec![(next, *hosts)], vec![(Patch { what: WHAT.into(), rva: *at, old: old.clone(), new: vec![] }, 0)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_with_a_size_are_left_alone() {
        // Discord's: whether it's rcx's host.
        extern "C" fn hosts(h: *const [usize; 2], _: usize, n: usize) -> bool {
            assert_eq!(n, 2);
            unsafe { (*h)[1] == 1 }
        }
        let (mut c, memory, next) = code();
        let mut mem = vec![0u8; ROOM];
        c[next..next + 8].copy_from_slice(&(hosts as *const () as u64).to_le_bytes());
        let place = |c: &[u8]| unsafe {
            use windows_sys::Win32::System::Memory::*;
            let p = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            p.copy_from(c.as_ptr(), c.len());
            p
        };
        let without = place(&c);
        c[memory..memory + 8].copy_from_slice(&(mem.as_mut_ptr() as u64).to_le_bytes());
        let with = place(&c);
        let run = |p: *mut u8, known: bool, url: &str, size: [f64; 2]| {
            let (host, (mut al, mut at, mut len)) = ([0usize, known as usize], (p as u64, url.as_ptr() as u64, url.len() as u64));
            unsafe {
                std::arch::asm!("push rbx", "push r15", "push rbp", "mov rbx, r12", "mov r15, r13", "mov rbp, rsp", "and rsp, -16", "call rax", "mov rsp, rbp", "mov r12, rbx", "pop rbp", "pop r15", "pop rbx",
                    inout("rax") al, inout("r12") at, inout("rdi") len, in("r13") size.as_ptr(), inout("rcx") host.as_ptr() => _, inout("rdx") 0u64 => _, inout("r8") 2u64 => _, out("r9") _, out("r10") _, out("r11") _, out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _);
                (al as u8 != 0, String::from_utf8(std::slice::from_raw_parts(at as *const u8, len as usize).into()).unwrap())
            }
        };
        let own = format!("https://media.discordapp.net/attachments/1/2/a.png?ex=1&is=2&hm={}", "f".repeat(64));
        let (all, less) = (format!("{own}{END}"), format!("{own}{END}&width=1789&height=1342"));
        // Others are Discord's to decide.
        for (known, url) in [(true, &all), (false, &own), (true, &own)] {
            assert_eq!(run(with, known, url, [550., 350.]), (known, url.clone()))
        }
        assert_eq!(run(with, false, "data:", [550., 350.]), (false, "data:".into()));
        // In chat it's what we asked for, and in the big view the original.
        for url in [&all, &less] {
            assert_eq!(run(with, false, url, [550., 350.]), (true, url.clone()));
            for _ in 0..40 {
                assert_eq!(run(with, false, url, [1280., 640.]), (true, own.replace("media.discordapp.net", "cdn.discordapp.com")))
            }
            // Without memory, or if it's too long, the big view is as Discord wants it.
            assert_eq!(run(without, false, url, [1920., 1080.]), (false, own.clone()));
        }
        let long = format!("{own}{}", "x".repeat(0x700));
        assert_eq!(run(with, false, &format!("{long}{END}"), [1920., 1080.]), (false, long));
        assert!(mem[0] > 32);
    }
}
