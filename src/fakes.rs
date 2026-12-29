//! FakeNitro: the popout of an emoji or sticker that's only a link says so, like Vencord's.
//!
//! What a popout says about its emoji or sticker is a list of texts, made by one function for each of the two. Our code
//! runs in place of that function: it calls it, and if the id is in the memory shared with cutecord, it puts another text
//! behind the others. The list belongs to Discord then, so it's in memory from Discord's own allocator.
use crate::{
    link, logged,
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;

/// The same ids in shared memory as in logged.rs.
pub const ROOM: usize = logged::ROOM;

// The slots: the shared memory, what describes an emoji and a sticker, Discord's allocator (size, align) and what gives its
// memory back (at, size, align). Then where the id is: of an emoji, a sticker, and a sticker that Discord knows nothing of.
core::arch::global_asm!(
    r#"
.globl cc_fakes_emoji
.globl cc_fakes_sticker
.globl cc_fakes_unknown
.globl cc_fakes_slots
.globl cc_fakes_end
// (out, kind): what the popout is about is in r13, for stickers in rax or r15.
.p2align 4
cc_fakes_emoji:
    mov r8, [rip+cc_fakes_slots+40]
    mov r8, [r13+r8]
    mov r10, [rip+cc_fakes_slots+8]
    lea r9, [rip+90f]
    lea r11, [rip+91f]
    sub r11, r9
    jmp 5f
.p2align 4
cc_fakes_sticker:
    mov r8, [rip+cc_fakes_slots+48]
    mov r8, [rax+r8]
    jmp 4f
.p2align 4
cc_fakes_unknown:
    mov r8, [rip+cc_fakes_slots+56]
    mov r8, [r15+r8]
4:  mov r10, [rip+cc_fakes_slots+16]
    lea r9, [rip+91f]
    lea r11, [rip+92f]
    sub r11, r9
5:  push rbx
    push rsi
    push rdi
    push r12
    push r14
    sub rsp, 0x20
    mov rbx, rcx
    mov rsi, r8
    mov rdi, r9
    mov r12, r11
    call r10
    test rsi, rsi
    je 9f
    mov r9, [rip+cc_fakes_slots]
    movabs rdx, 0x9E3779B97F4A7C15
    imul rdx, rsi
    shr rdx, 50
    mov r8d, 64
1:  mov r10, [r9+rdx*8+0x1000]
    test r10, r10
    je 9f
    cmp r10, rsi
    je 2f
    inc edx
    and edx, 0x3fff
    dec r8d
    jne 1b
    jmp 9f
// The list: how many fit, where they are, how many there are. 0x38 bytes each.
2:  mov rcx, [rbx+16]
    lea rax, [rcx-1]
    cmp rax, 64
    jae 9f
    inc rcx
    imul rcx, rcx, 0x38
    mov edx, 8
    call [rip+cc_fakes_slots+24]
    test rax, rax
    je 9f
    mov r14, rax
    mov r8, [rbx+8]
    mov rcx, [rbx+16]
    imul rcx, rcx, 7
    xor edx, edx
3:  mov r9, [r8+rdx*8]
    mov [r14+rdx*8], r9
    inc rdx
    cmp rdx, rcx
    jne 3b
// A text that's always there, 0x18: where it is and how long. Without a look of its own (0xff).
    lea rcx, [r14+rdx*8]
    mov qword ptr [rcx], 0x18
    mov [rcx+8], rdi
    mov [rcx+0x10], r12
    mov qword ptr [rcx+0x18], 0xff
    xor eax, eax
    mov [rcx+0x20], rax
    mov [rcx+0x28], rax
    mov [rcx+0x30], rax
    mov rdx, [rbx]
    test rdx, rdx
    je 6f
    mov rcx, r8
    imul rdx, rdx, 0x38
    mov r8d, 8
    call [rip+cc_fakes_slots+32]
6:  mov rcx, [rbx+16]
    inc rcx
    mov [rbx], rcx
    mov [rbx+8], r14
    mov [rbx+16], rcx
9:  mov rax, rbx
    add rsp, 0x20
    pop r14
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret
90: .ascii " This is a FakeNitro emoji and renders like a real emoji only for you. Appears as a link to non-plugin users."
91: .ascii " This is a FakeNitro sticker and renders like a real sticker only for you. Appears as a link to non-plugin users."
92:
.p2align 3
cc_fakes_slots: .fill 8, 8, 0
cc_fakes_end:
"#
);
extern "C" {
    fn cc_fakes_emoji();
    fn cc_fakes_sticker();
    fn cc_fakes_unknown();
    static cc_fakes_slots: u8;
    static cc_fakes_end: u8;
}

/// The instructions, where the parts for stickers start, and where the slots are.
fn code() -> (Vec<u8>, [usize; 2], usize) {
    unsafe {
        let a = cc_fakes_emoji as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (
            std::slice::from_raw_parts(a, at(&raw const cc_fakes_end)).to_vec(),
            [cc_fakes_sticker as *const (), cc_fakes_unknown as *const ()].map(|p| at(p as _)),
            at(&raw const cc_fakes_slots),
        )
    }
}

pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "notices of fake emojis";
    let to = |at: usize| -> Result<usize> { Ok((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4).context("code")?.try_into()?) as isize as usize)) };
    let number = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
    // The one match of an expression in the function at `f`: where it ends, and its groups.
    let one = |f: usize, re: &str, what: &str| -> Result<(usize, Vec<Vec<u8>>)> {
        let (a, z) = pe.function_range(f)?;
        let v: Vec<_> = Regex::new(re)?
            .captures_iter(pe.bytes(a, z - a).context("code")?)
            .map(|c| (a + c.get(0).unwrap().end(), c.iter().skip(1).flatten().map(|g| g.as_bytes().to_vec()).collect()))
            .collect();
        let [x] = &v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
        Ok(x.clone())
    };
    // What makes the texts, and the popout that has them, which has another text.
    let function = |text: &[u8], what: &str| -> Result<usize> {
        let v = pe.users_of(text)?;
        let [f] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
        Ok(f)
    };
    let emoji = function(b"EMOJI_POPOUT_UNJOINED_PRIVATE_GUILD_DESCRIPTION", "texts for emojis")?;
    let sticker = function(b"STICKER_POPOUT_UNJOINED_PRIVATE_GUILD_DESCRIPTION", "texts for stickers")?;
    let popout = function(b"EMOJI_POPOUT_STANDARD_EMOJI_DESCRIPTION", "popouts of emojis")?;
    let stickers = function(b"sticker-popout-unavailable", "popouts of stickers")?;

    // lea rdx, [r12 + kind]; mov byte [rbp + ..], 1; lea rcx, [rbp + out]; call; nop; mov byte [rbp + ..], 1; mov rcx, r13; call; nop; lea rdx, [r13 + 38h]
    let (z, _) = one(
        popout,
        r"(?s-u)\x49\x8d\x94\x24....\xc6\x85....\x01\x48\x8d\x8d....\xe8....\x90\xc6\x85....\x01\x4c\x89\xe9\xe8....\x90\x49\x8d\x55\x38",
        "emojis with a text",
    )?;
    let e = z - 25;
    // Which emoji it is, its kind and its id: xor ecx, ecx; cmp [r13 + kind], -1; sete cl; mov rdx, [r13 + id]; movups xmm0, [r13 + 38h]
    let (_, id) = one(popout, r"(?s-u)\x49\x83\xbd(....)\xff\x0f\x94\xc1\x49\x8b\x95(....)\x41\x0f\x10\x45\x38", "ids of emojis")?;
    let emoji_id = number(&id[1]);
    // The same one is what its picture is asked for with: mov rax, [r13 + ..]; test rax, rax; je; mov rcx, [r13 + id]; lock inc [rax]
    let (_, again) = one(popout, r"(?s-u)\x49\x8b\x85....\x48\x85\xc0\x0f\x84....\x49\x8b\x8d(....)\xf0\x48\xff\x00", "emojis that are loaded")?;
    if again[0] != id[1] {
        bail!("{WHAT}: other ids of emojis")
    }

    // mov rax, [rbp + sticker]; mov dl, [rax + kind]; lea rcx, [rbp + out]; call; nop
    let (z, a) = one(stickers, r"(?s-u)\x48\x8b\x85(....)\x8a\x90....\x48\x8d\x8d....\xe8....\x90", "stickers with a text")?;
    let s = z - 5;
    // mov r8, [rbp + sticker]; mov rax, [r8 + id]; movzx ecx, byte [r8 + format]; lea edx, [rcx - 1]; cmp dl, 4
    let (_, b) = one(stickers, r"(?s-u)\x4c\x8b\x85(....)\x49\x8b\x80(....)\x41\x0f\xb6\x88....\x8d\x51\xff\x80\xfa\x04", "ids of stickers")?;
    if a[0] != b[0] {
        bail!("{WHAT}: other stickers")
    }
    let sticker_id = number(&b[1]);
    // For one that isn't known: lea rdx, [r15 + name]; mov [rbp + ..], rax; mov rax, [r15 + id]; .. lea rcx, [rbp + out]; mov dl, 7; call; nop; .. mov rcx, r15; call
    let (z, c) = one(
        stickers,
        r"(?s-u)\x49\x8d\x97....\x48\x89\x85....\x49\x8b\x87(....)\x48\x89\x85.{100,160}?\x48\x8d\x8d....\xb2\x07\xe8....\x90.{30,50}?\x4c\x89\xf9\xe8",
        "unknown stickers",
    )?;
    let (d, from) = (pe.bytes(z - 60, 60).context("code")?, z - 60);
    let Some(i) = memchr::memmem::find(d, &[0xb2, 0x07, 0xe8]) else { bail!("{WHAT}: no unknown stickers") };
    let u = from + i + 3;
    let unknown_id = number(&c[0]);

    if to(e)? != emoji || to(s)? != sticker || to(u)? != sticker {
        bail!("{WHAT}: made by other functions")
    }
    if [emoji_id, sticker_id, unknown_id].iter().any(|i| *i > 0x1000 || i % 8 != 0) {
        bail!("{WHAT}: other popouts")
    }
    // Both lists are made the same way: call; mov ecx, 38h; mov edx, 8; call alloc; .. mov byte [part + 18h], ff; mov byte [part + 30h], 0; mov eax, 1;
    // mov [out], 1; mov [out + 8], part; mov [out + 16], 1
    let (alloc, free) = link::allocator(pe).context(WHAT)?;
    let part = Regex::new(r"(?s-u)\xb9\x38\x00\x00\x00\xba\x08\x00\x00\x00\xe8(....)\x48\x85\xc0")?;
    let list = Regex::new(
        r"(?s-u)\xc6[\x40\x41]\x18\xff\xc6[\x40\x41]\x30\x00[\xb8\xb9]\x01\x00\x00\x00\x48\x89[\x06\x0e]\x48\x89[\x46\x4e]\x08\x48\x89[\x46\x4e]\x10",
    )?;
    for f in [emoji, sticker] {
        let (a, z) = pe.function_range(f)?;
        let d = pe.bytes(a, z - a).context("code")?;
        let mut makes = 0;
        for i in memchr::memchr_iter(0xe8, d) {
            let Ok((a, z)) = to(a + i + 1).and_then(|t| pe.function_range(t)) else { continue };
            let Some(d) = pe.bytes(a, z - a).filter(|d| d.len() < 0x400) else { continue };
            let Some(m) = part.captures(d) else { continue };
            if to(a + m.get(1).unwrap().start())? != alloc {
                bail!("{WHAT}: another allocator")
            }
            if list.is_match(d) {
                makes += 1
            }
        }
        if makes == 0 {
            bail!("{WHAT}: other lists of texts")
        }
    }
    let patch = |at: usize| -> Result<Patch> { Ok(Patch { what: WHAT.into(), rva: at, old: pe.bytes(at, 4).context("code")?.into(), new: vec![] }) };
    let (mut code, [second, third], slots) = code();
    for (i, n) in [emoji_id, sticker_id, unknown_id].into_iter().enumerate() {
        code[slots + 40 + i * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes())
    }
    Ok(Extension::hooks(
        code,
        slots,
        vec![(slots + 8, emoji), (slots + 16, sticker), (slots + 24, alloc), (slots + 32, free)],
        vec![(patch(e)?, 0), (patch(s)?, second), (patch(u)?, third)],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        alloc::Layout,
        sync::atomic::{AtomicBool, AtomicIsize, Ordering::*},
    };

    // Stand-ins change everything a function may change. `cc_test_fakes` calls r9 with every register a function has to keep
    // set to something, and says how many it didn't keep.
    core::arch::global_asm!(r#"
    .macro cc_fakes_stand_in name, to
    \name:
        lea rax, [rsp+8]
        test al, 15
        jnz 2f
        sub rsp, 40
        call \to
        add rsp, 40
        mov rcx, -1
        mov rdx, -1
        mov r8, -1
        mov r9, -1
        mov r10, -1
        mov r11, -1
        pcmpeqd xmm0, xmm0
        pcmpeqd xmm5, xmm5
        ret
    2:  ud2
    .endm
    cc_fakes_stand_in cc_test_describe_emoji, {emoji}
    cc_fakes_stand_in cc_test_describe_sticker, {sticker}
    cc_fakes_stand_in cc_test_fakes_alloc, {alloc}
    cc_fakes_stand_in cc_test_fakes_free, {free}
    // (out, kind, what the popout is about, code)
    cc_test_fakes:
        push rbx
        push rsi
        push rdi
        push rbp
        push r12
        push r13
        push r14
        push r15
        sub rsp, 0x28
        mov [rsp+0x20], rcx
        mov rbx, 11
        mov rsi, 12
        mov rdi, 13
        mov rbp, 14
        mov r12, 15
        mov r14, 16
        mov r13, r8
        mov r15, r8
        mov rax, r8
        call r9
        xor r8d, r8d
        cmp rax, [rsp+0x20]
        setne r8b
        xor r13, r15
        lea rbx, [rbx+rsi]
        add rbx, rdi
        add rbx, rbp
        add rbx, r12
        add rbx, r14
        add rbx, r13
        sub rbx, 81
        mov rax, rbx
        add rax, r8
        add rsp, 0x28
        pop r15
        pop r14
        pop r13
        pop r12
        pop rbp
        pop rdi
        pop rsi
        pop rbx
        ret
    "#, emoji = sym describe_emoji, sticker = sym describe_sticker, alloc = sym alloc, free = sym free);
    extern "C" {
        fn cc_test_describe_emoji();
        fn cc_test_describe_sticker();
        fn cc_test_fakes_alloc();
        fn cc_test_fakes_free();
        fn cc_test_fakes(out: *mut [usize; 3], kind: u64, popout: *const u64, code: *const u8) -> u64;
    }
    static LIVE: AtomicIsize = AtomicIsize::new(0);
    static EMPTY: AtomicBool = AtomicBool::new(false);
    extern "win64" fn alloc(size: usize, align: usize) -> usize {
        if EMPTY.load(SeqCst) {
            return 0;
        }
        LIVE.fetch_add(size as isize, SeqCst);
        unsafe {
            let p = std::alloc::alloc(Layout::from_size_align(size, align).unwrap());
            std::ptr::write_bytes(p, 0xaa, size);
            p as usize
        }
    }
    extern "win64" fn free(at: usize, size: usize, align: usize) {
        LIVE.fetch_sub(size as isize, SeqCst);
        unsafe { std::alloc::dealloc(at as _, Layout::from_size_align(size, align).unwrap()) }
    }
    /// `kind` is how many texts there are and how many more there's room for. Their words are numbers.
    fn describe(out: *mut [usize; 3], kind: usize, first: u64) {
        let (n, room) = (kind & 0xff, kind >> 8);
        let p = if n + room == 0 { 8 } else { unsafe { std::alloc::alloc(Layout::from_size_align((n + room) * 0x38, 8).unwrap()) as usize } };
        LIVE.fetch_add(((n + room) * 0x38) as isize, SeqCst);
        unsafe {
            for i in 0..n * 7 {
                (p as *mut u64).add(i).write(first + i as u64)
            }
            *out = [n + room, p, n]
        }
    }
    extern "win64" fn describe_emoji(out: *mut [usize; 3], kind: usize) {
        describe(out, kind, 1000)
    }
    extern "win64" fn describe_sticker(out: *mut [usize; 3], kind: usize) {
        describe(out, kind, 2000)
    }

    #[test]
    fn fake_ones_say_so() {
        use windows_sys::Win32::System::Memory::*;
        let (mut c, [second, third], slots) = code();
        let room = logged::tests::filled(&[100, 300, 500]);
        for (i, v) in [
            room.as_ptr() as u64,
            cc_test_describe_emoji as *const () as u64,
            cc_test_describe_sticker as *const () as u64,
            cc_test_fakes_alloc as *const () as u64,
            cc_test_fakes_free as *const () as u64,
            8,
            16,
            24,
        ]
        .into_iter()
        .enumerate()
        {
            c[slots + i * 8..][..8].copy_from_slice(&v.to_le_bytes())
        }
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
            // How many texts there are after, and the last one if it's new. The others have to be as they were.
            let show = |part: usize, ids: [u64; 3], n: usize, more: usize| -> (usize, Option<String>) {
                let (mut out, popout) = ([0usize; 3], [0, ids[0], ids[1], ids[2]]);
                assert_eq!(cc_test_fakes(&mut out, (n | more << 8) as u64, popout.as_ptr(), at.add(part)), 0);
                let [cap, p, len] = std::ptr::read_volatile(&out);
                let words = std::slice::from_raw_parts(p as *const u64, len * 7);
                let first = if part == 0 { 1000 } else { 2000 };
                assert!(words[..n * 7].iter().enumerate().all(|(i, w)| *w == first + i as u64));
                assert_eq!(cap, if len > n { len } else { n + more });
                let new = (len > n).then(|| {
                    let w = &words[n * 7..];
                    assert_eq!((w[0], &w[3..]), (0x18, &[0xff, 0, 0, 0][..]));
                    String::from_utf8(std::slice::from_raw_parts(w[1] as *const u8, w[2] as usize).to_vec()).unwrap()
                });
                if cap > 0 {
                    free(p, cap * 0x38, 8)
                }
                assert_eq!(LIVE.load(SeqCst), 0);
                (len, new)
            };
            let says =
                |what: &str| Some(format!(" This is a FakeNitro {what} and renders like a real {what} only for you. Appears as a link to non-plugin users."));
            for (part, i, what) in [(0, 0, "emoji"), (second, 1, "sticker"), (third, 2, "sticker")] {
                // Only the id in its own place counts.
                let ids = |id: u64| {
                    let mut l = [500; 3];
                    l[i] = id;
                    l
                };
                for (n, more) in [(1, 0), (3, 0), (2, 5), (64, 0)] {
                    assert_eq!(show(part, ids(100), n, more), (n + 1, says(what)));
                    for id in [0, 1, 200, u64::MAX] {
                        assert_eq!(show(part, ids(id), n, more), (n, None))
                    }
                }
                // Nothing said, or too much, stays as it is.
                for n in [0, 65] {
                    assert_eq!(show(part, ids(300), n, 0), (n, None))
                }
                EMPTY.store(true, SeqCst);
                assert_eq!(show(part, ids(300), 1, 0), (1, None));
                EMPTY.store(false, SeqCst);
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
        assert_eq!(p.len(), 3);
    }
}
