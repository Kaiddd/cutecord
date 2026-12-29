//! SortFriendRequests' dates: behind the name in the row of a friend request, when it was sent. Only for those that
//! can't be before the buttons there, like in Vencord (`cave::Table::date`).
//!
//! Discord draws that name with one of two functions, which get its text and own it. Our code runs in place of both:
//! for a request in the memory shared with cutecord it gives them a new text, made with Discord's own allocator, and
//! goes on to them. Everything else that uses the name (the menu, what a screen reader says) keeps it as it is.
use crate::{
    launch,
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;

/// For each request: the user's id, how long the date is, and the date.
const SIZE: usize = 64;
const SLOTS: usize = 512;
pub const ROOM: usize = SIZE * SLOTS;

// The slots: the shared memory, the two functions and Discord's allocator, then where the row has the user's id and
// what kind of row it is (3 and 4 are requests, and 3 is already taken off).
// A text is 16 bytes with two counters and then the letters; whoever has it holds one count of the first.
// The row holds one of the old text until it's drawn, so that giving ours back never is the last.
core::arch::global_asm!(
    r#"
.globl cc_since_plain
.globl cc_since_styled
.globl cc_since_slots
.globl cc_since_end
.p2align 4
cc_since_plain:
    lea r11, [rip+cc_since_slots+8]
    jmp 7f
.p2align 4
cc_since_styled:
    lea r11, [rip+cc_since_slots+16]
7:  mov rax, [rip+cc_since_slots+40]
    cmp byte ptr [rbp+rax], 1
    ja 9f
    mov rax, [rip+cc_since_slots+32]
    mov rax, [rbp+rax]
    test rax, rax
    je 9f
    cmp r9, 0x1000
    ja 9f
    push rcx
    push rdx
    push r8
    push r9
    push r11
    push rsi
    push rdi
    push rbx
    sub rsp, 40
    mov rbx, [rip+cc_since_slots]
    mov ecx, 512
1:  cmp [rbx], rax
    je 2f
    add rbx, 64
    dec ecx
    jne 1b
    jmp 8f
2:  mov rdi, [rbx+8]
    test rdi, rdi
    je 8f
    cmp rdi, 48
    ja 8f
    lea rcx, [r9+rdi+23]
    and rcx, -8
    mov edx, 8
    call [rip+cc_since_slots+24]
    test rax, rax
    je 8f
    mov qword ptr [rax], 1
    mov qword ptr [rax+8], 1
    mov r10, rdi
    mov r8, [rsp+80]
    mov r9, [rsp+72]
    lea rdi, [rax+16]
    lea rsi, [r8+16]
    mov rcx, r9
    rep movsb
    lea rsi, [rbx+16]
    mov rcx, r10
    rep movsb
    lock dec qword ptr [r8]
    add r9, r10
    mov [rsp+80], rax
    mov [rsp+72], r9
8:  add rsp, 40
    pop rbx
    pop rdi
    pop rsi
    pop r11
    pop r9
    pop r8
    pop rdx
    pop rcx
9:  jmp [r11]
.p2align 3
cc_since_slots: .fill 6, 8, 0
cc_since_end:
"#
);
extern "C" {
    fn cc_since_plain();
    fn cc_since_styled();
    static cc_since_slots: u8;
    static cc_since_end: u8;
}

/// The instructions, where the second part starts and where the slots are.
fn code() -> (Vec<u8>, usize, usize) {
    unsafe {
        let a = cc_since_plain as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_since_end)).to_vec(), at(cc_since_styled as *const () as _), at(&raw const cc_since_slots))
    }
}

/// Discord's allocator (size, align), the one that belongs to what a text is given back to.
fn allocator(pe: &Pe) -> Result<usize> {
    let to = |at: usize| Some((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4)?.try_into().ok()?) as isize as usize));
    let same = |v: Vec<usize>| -> Result<usize> {
        let f = *v.first().context("no allocator")?;
        if v.iter().any(|x| *x != f) {
            bail!("several allocators")
        }
        Ok(f)
    };
    // The end of a text: add rdx, 23; and rdx, -8; je; mov r8d, 8; jmp free. So it's 16 bytes and the letters, in eights.
    let free = same(
        pe.code_matches(&Regex::new(r"(?s-u)\x48\x83\xc2\x17\x48\x83\xe2\xf8\x74.\x41\xb8\x08\x00\x00\x00\xe9")?)?
            .into_iter()
            .filter_map(|a| to(a + 17))
            .collect(),
    )?;
    // Both use the same heap: lea rcx, [heap]
    let heaps = |f: usize| -> Result<Vec<usize>> {
        let (a, z) = pe.function_range(f)?;
        Ok(memchr::memmem::find_iter(pe.bytes(a, z - a).context("code")?, &[0x48, 0x8d, 0x0d]).filter_map(|i| to(a + i + 3)).collect())
    };
    let heap = same(heaps(free)?)?;
    // call; mov ecx, size; mov edx, 8; call alloc; test rax, rax. One that also clears the memory looks the same, but is rare.
    let mut n = std::collections::HashMap::new();
    for a in pe.code_matches(&Regex::new(r"(?s-u)\xe8....\xb9....\xba\x08\x00\x00\x00\xe8....\x48\x85\xc0")?)? {
        if let Some(t) = to(a + 16) {
            *n.entry(t).or_insert(0usize) += 1
        }
    }
    let all: usize = n.values().sum();
    let (f, most) = n.into_iter().max_by_key(|x| x.1).context("no allocator")?;
    if most < 1000 || most * 10 < all * 9 || !heaps(f)?.contains(&heap) {
        bail!("no allocator for texts")
    }
    Ok(f)
}

pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "dates of friend requests";
    let to = |at: usize| -> Result<usize> { Ok((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4).context("code")?.try_into()?) as isize as usize)) };
    let patch =
        |call: usize| -> Result<Patch> { Ok(Patch { what: WHAT.into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("code")?.into(), new: vec![] }) };
    let [f] = pe.users_of(b"friend-row-extras")?[..] else { bail!("{WHAT}: no row") };
    let (f, end) = pe.function_range(f)?;
    let d = pe.bytes(f, end - f).context("code")?;
    // The one match of an expression in the row: where it starts and ends, and its groups.
    let one = |re: &str, what: &str| -> Result<(usize, usize, Vec<Vec<u8>>)> {
        let v: Vec<_> = Regex::new(re)?
            .captures_iter(d)
            .map(|c| {
                let m = c.get(0).unwrap();
                (f + m.start(), f + m.end(), c.iter().skip(1).flatten().map(|g| g.as_bytes().to_vec()).collect())
            })
            .collect();
        let [x] = &v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
        Ok(x.clone())
    };
    // mov rax, [r14 + user]; ..; mov cl, [r14 + kind]; mov [rbp + ..], cl; ..; mov [rbp + ..], rax; mov [rbp + ..], rax; mov rax, [r14 + name]; lock inc [rax]; ..; mov [rbp + ..], rax
    let (.., row) = one(
        concat!(
            r"(?s-u)\x49\x8b\x46(.)\x49\x8b\x56.\x49\x8b\x4e.\x48\x89\x8d....\x41\x8a\x4e(.)\x88\x8d(....).{24}\x48\x89\x85....\x48\x89\x85(....)",
            r"\x49\x8b\x46.\xf0\x48\xff\x00.{50,100}?\x48\x89\x85(....)\x48\x89\x8d(....)"
        ),
        "rows",
    )?;
    let [_, _, kind, user, name, len] = &row[..] else { bail!("{WHAT}: other rows") };
    // movzx r15d, [rbp + kind]; ..; lea eax, [r15 - 3]; mov [rbp + ..], eax; cmp r15d, 4; ..; je; cmp r15d, 3; je
    let (_, z, k) = one(
        r"(?s-u)\x44\x0f\xb6\xbd(....).{40,80}?\x41\x8d\x47\xfd\x89\x85(....)\x41\x83\xff\x04\x4c\x89\xad....\x0f\x84(....)\x41\x83\xff\x03\x0f\x84(....)",
        "kinds",
    )?;
    if &k[0] != kind {
        bail!("{WHAT}: other kinds")
    }
    // Both lead to what a screen reader says about them: lea rax, [text]
    for (at, text) in [(z - 14, &b"View pending friend request to {name}"[..]), (z - 4, b"View pending friend request from {name}")] {
        let t = to(at)?;
        if pe.bytes(t, 3) != Some(&[0x48, 0x8d, 0x05]) || pe.bytes(to(t + 3)?, text.len()) != Some(text) {
            bail!("{WHAT}: other kinds of rows")
        }
    }
    // mov r8, [rbp + name]; lock inc [r8]; jle; mov r9, [rbp + len]; lea rax; mov word [rax + 2], 20; mov byte [rax], 0; ..; mov rcx, rdi; call; nop
    let (_, z, a) = one(
        r"(?s-u)\x4c\x8b\x85(....)\xf0\x49\xff\x00\x0f\x8e....\x4c\x8b\x8d(....)\x48\x8d\x85....\x66\xc7\x40\x02\x14\x00\xc6\x00\x00.{60,110}?\x48\x89\xf9\xe8....\x90",
        "styled names",
    )?;
    let styled = z - 6;
    // mov r8, [rbp + name]; mov r9, [rbp + len]; mov ..; mov ..; lea rax; mov [rsp + 32], rax; lea rcx; mov dx, 20; call; nop
    let (_, z, b) = one(
        r"(?s-u)\x4c\x8b\x85(....)\x4c\x8b\x8d(....)\xc6\x85....\x01\xc6\x85....\x00\x48\x8d\x05....\x48\x89\x44\x24\x20\x48\x8d\x8d....\x66\xba\x14\x00\xe8....\x90",
        "plain names",
    )?;
    let plain = z - 6;
    if [&a[0], &b[0]] != [name; 2] || [&a[1], &b[1]] != [len; 2] {
        bail!("{WHAT}: other names")
    }
    // The kind must still be there when the names are drawn: until then it's only compared. The user is only written once.
    if memchr::memmem::find_iter(&d[..plain - f], &k[1]).skip(1).any(|i| d[i - 2..i] != [0x80, 0xbd]) {
        bail!("{WHAT}: the kind changes")
    }
    if memchr::memmem::find_iter(d, user).filter(|i| matches!(d[i - 3..*i], [_, 0x89, m] if m & 0xc7 == 0x85)).count() != 1 {
        bail!("{WHAT}: the user changes")
    }
    // The letters start 16 bytes in: lea rdx, [r8 + 16]
    if !pe.bytes(to(plain + 1)?, 0x60).is_some_and(|b| b.windows(4).any(|w| w == [0x49, 0x8d, 0x50, 16])) {
        bail!("{WHAT}: other texts")
    }
    let n = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as u64;
    let alloc = allocator(pe).context(WHAT)?;
    let (mut code, second, slots) = code();
    for (i, v) in [n(user), n(&k[1])].into_iter().enumerate() {
        code[slots + 32 + i * 8..][..8].copy_from_slice(&v.to_le_bytes())
    }
    Ok(Extension::hooks(
        code,
        slots,
        vec![(slots + 8, to(plain + 1)?), (slots + 16, to(styled + 1)?), (slots + 24, alloc)],
        vec![(patch(plain)?, 0), (patch(styled)?, second)],
    ))
}

/// The dates in the shared memory. `at` is 0 without the hook.
#[derive(Default)]
pub struct Dates {
    at: usize,
    pid: u32,
    ids: Vec<u64>,
}

impl Dates {
    pub fn new(at: usize, pid: u32) -> Self {
        Self { at, pid, ids: vec![] }
    }
    /// Notes a request, or with `None` that there's none anymore.
    pub fn set(&mut self, id: &str, since: Option<u64>) {
        let Ok(id) = id.parse() else { return };
        for (o, b) in self.change(id, since.map(|s| format!(" · {}", crate::server::day(s)))) {
            launch::poke(self.pid, self.at + o, &b)
        }
    }
    #[cfg(test)]
    pub fn has(&self, id: u64) -> bool {
        self.ids.contains(&id)
    }
    /// What to write where, in this order: Discord finds an id only after its date is there.
    fn change(&mut self, id: u64, date: Option<String>) -> Vec<(usize, Vec<u8>)> {
        if self.at == 0 || id == 0 {
            return vec![];
        }
        let was = self.ids.iter().position(|i| *i == id);
        let mut out = vec![];
        if let Some(s) = was {
            self.ids[s] = 0;
            out.push((s * SIZE, vec![0; 8]))
        }
        let Some(date) = date.filter(|d| d.len() <= SIZE - 16) else { return out };
        let s = was.or_else(|| self.ids.iter().position(|i| *i == 0)).unwrap_or(self.ids.len());
        if s >= SLOTS {
            return out;
        }
        if s == self.ids.len() {
            self.ids.push(0)
        }
        self.ids[s] = id;
        out.push((s * SIZE + 8, [&(date.len() as u64).to_le_bytes(), date.as_bytes()].concat()));
        out.push((s * SIZE, id.to_le_bytes().into()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        arch::asm,
        sync::atomic::{AtomicI64, AtomicUsize, Ordering},
    };

    // Stand-ins: the two functions give back what they got, and the allocator changes everything a function may change.
    core::arch::global_asm!(r#"
    cc_test_since:
        mov [rcx], rdx
        mov [rcx+8], r8
        mov [rcx+16], r9
        mov rax, [rsp+40]
        mov [rcx+24], rax
        ret
    cc_test_alloc:
        lea rax, [rsp+8]
        test al, 15
        jnz 2f
        sub rsp, 40
        call {alloc}
        add rsp, 40
        mov rcx, -1
        mov rdx, -1
        mov r8, -1
        mov r9, -1
        mov r10, -1
        mov r11, -1
        ret
    2:  ud2
    "#, alloc = sym alloc);
    extern "C" {
        fn cc_test_since();
        fn cc_test_alloc();
    }
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    static EMPTY: AtomicUsize = AtomicUsize::new(0);
    extern "win64" fn alloc(size: usize, align: usize) -> *mut u8 {
        assert_eq!((align, size % 8), (8, 0));
        ASKED.store(size, Ordering::Relaxed);
        if EMPTY.load(Ordering::Relaxed) != 0 {
            return std::ptr::null_mut();
        }
        let v = vec![0xaaaa_aaaa_aaaa_aaaau64; size / 8 + 1];
        v.leak().as_mut_ptr() as _
    }
    #[repr(C)]
    struct Text {
        strong: AtomicI64,
        weak: i64,
        letters: [u8; 40],
    }

    #[test]
    fn requests_have_a_date() {
        use windows_sys::Win32::System::Memory::*;
        let mut room = vec![0u8; ROOM];
        let mut dates = Dates::new(1, 0);
        let mut set = |room: &mut Vec<u8>, id, d: Option<&str>| {
            for (o, b) in dates.change(id, d.map(Into::into)) {
                room[o..o + b.len()].copy_from_slice(&b)
            }
        };
        for i in 1..=600u64 {
            set(&mut room, i, Some("  9/9/2024"))
        }
        set(&mut room, 7, None);
        set(&mut room, 900, Some(" · 1/2/2025"));
        set(&mut room, 5, Some("!"));
        set(&mut room, 6, Some(&"x".repeat(49)));
        assert_eq!(&room[6 * SIZE..][..8], &900u64.to_le_bytes());
        let (mut c, second, slots) = code();
        for (i, v) in [room.as_ptr() as u64, cc_test_since as *const () as u64, cc_test_since as *const () as u64, cc_test_alloc as *const () as u64, 8, 16]
            .into_iter()
            .enumerate()
        {
            c[slots + i * 8..][..8].copy_from_slice(&v.to_le_bytes())
        }
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
            // A row's id and kind, and its name. What the function got, and how many hold the old name after.
            let draw = |part: usize, id: u64, kind: u64, name: &str| -> (Vec<u8>, i64) {
                let mut t = Text { strong: AtomicI64::new(3), weak: 1, letters: [0; 40] };
                t.letters[..name.len()].copy_from_slice(name.as_bytes());
                let frame = [0, id, 0xffff_ff00 | (kind.wrapping_sub(3) & 0xff)];
                let mut got = [0u64; 4];
                let stack: u64;
                asm!("push rbx", "push rbp", "push rsi", "push rdi", "mov r12, rsp", "and rsp, -16", "sub rsp, 48", "mov qword ptr [rsp+32], 55", "mov rbp, r15", "mov rbx, 71", "mov rsi, 72", "mov rdi, 73", "call r14",
                    "sub rbp, r15", "add rbx, rsi", "add rbx, rdi", "add rbp, rbx", "mov r13, rbp", "mov rsp, r12", "pop rdi", "pop rsi", "pop rbp", "pop rbx",
                    in("r14") at.add(part), in("r15") frame.as_ptr(), inout("rcx") got.as_mut_ptr() => _, inout("rdx") 44u64 => _, inout("r8") &raw mut t => _, inout("r9") name.len() => _, out("r12") _, out("r13") stack, clobber_abi("win64"));
                let got = std::ptr::read_volatile(&got);
                assert_eq!((stack, got[0], got[3]), (216, 44, 55));
                let new = got[1] as *const Text;
                if new != &raw const t {
                    assert_eq!(((*new).strong.load(Ordering::Relaxed), (*new).weak, ASKED.load(Ordering::Relaxed)), (1, 1, (got[2] as usize + 23) & !7))
                }
                (std::slice::from_raw_parts((got[1] as *const u8).add(16), got[2] as usize).to_vec(), t.strong.load(Ordering::Relaxed))
            };
            for part in [0, second] {
                for kind in [3, 4] {
                    assert_eq!(draw(part, 900, kind, "bob"), ("bob · 1/2/2025".into(), 2));
                    assert_eq!(draw(part, 1, kind, ""), ("  9/9/2024".into(), 2));
                    assert_eq!(draw(part, 512, kind, "somebody"), ("somebody  9/9/2024".into(), 2));
                    assert_eq!(draw(part, 5, kind, "1234567"), ("1234567!".into(), 2));
                    for id in [0, 7, 6, 513, 600, 12345] {
                        assert_eq!(draw(part, id, kind, "bob"), ("bob".into(), 3), "{id}")
                    }
                }
                for kind in [0, 1, 2, 5, 6, 255] {
                    assert_eq!(draw(part, 900, kind, "bob"), ("bob".into(), 3))
                }
                EMPTY.store(1, Ordering::Relaxed);
                assert_eq!(draw(part, 900, 3, "bob"), ("bob".into(), 3));
                EMPTY.store(0, Ordering::Relaxed);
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
        assert_eq!(p.len(), 2);
    }
}
