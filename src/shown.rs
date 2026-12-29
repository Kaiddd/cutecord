//! MessageLogger: a message's old versions, only where Discord draws it.
//!
//! What Discord knows of a message stays what it really says, so editing, copying, forwarding and answering it all
//! work with that, like in Vencord. Where Discord turns a message into something to draw, our code runs first: if the
//! message is in the memory shared with cutecord, Discord gets a copy of it with the text from there.
use crate::{
    launch,
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::collections::{HashMap, HashSet};

/// The shared memory: ids, each with where its text is, then the texts.
pub const ROOM: usize = TEXTS + (16 << 20);
const IDS: usize = 0x1000;
const TEXTS: usize = IDS + SLOTS * 16;
/// 1 << (64 - 50), like the code has it.
const SLOTS: usize = 1 << 14;
const NEAR: usize = 64;
const HASH: u64 = 0x9E37_79B9_7F4A_7C15;
/// How many users Discord's own counting thinks a text has: it never gets to none, so Discord never frees it.
const USED: u64 = 1 << 40;
/// The most a message may take up. Marks our copies, behind them.
const MOST: usize = 0x400;

// The slots: the shared memory, four functions of Discord's, then where a message's id and its text are in it, and how
// much of it there is, in eights. A text is its length, two counters and the letters; Discord keeps where the counters are.
core::arch::global_asm!(
    r#"
.globl cc_shown_row
.globl cc_shown_more
.globl cc_shown_plain
.globl cc_shown_clone
.globl cc_shown_slots
.globl cc_shown_end
// Two of the functions take the message as the second thing, one as the fourth.
.p2align 4
cc_shown_row:
    mov rax, [rip+cc_shown_slots+8]
    mov r10, rdx
    jmp 1f
.p2align 4
cc_shown_more:
    mov rax, [rip+cc_shown_slots+16]
    mov r10, rdx
    jmp 1f
.p2align 4
cc_shown_plain:
    mov rax, [rip+cc_shown_slots+24]
    mov r10, r9
// Whether the message is there. Four places above the return address are ours.
1:  mov [rsp+8], rcx
    mov [rsp+16], rdx
    mov [rsp+24], r8
    mov [rsp+32], r9
    mov rcx, [rip+cc_shown_slots+40]
    mov rcx, [r10+rcx]
    mov r11, [rip+cc_shown_slots]
    movabs rdx, 0x9E3779B97F4A7C15
    imul rdx, rcx
    shr rdx, 50
    mov r8d, 64
2:  mov r9, rdx
    shl r9, 4
    add r9, r11
    cmp [r9+0x1000], rcx
    je 3f
    cmp qword ptr [r9+0x1000], 0
    je 4f
    inc edx
    and edx, 0x3fff
    dec r8d
    jne 2b
4:  mov rcx, [rsp+8]
    mov rdx, [rsp+16]
    mov r8, [rsp+24]
    mov r9, [rsp+32]
    jmp rax
3:  mov r11, [r9+0x1008]
    test r11, r11
    je 4b
// The same call, with a copy: the other things it gets on the stack (up to 11), the message, and what's behind it.
    push rsi
    push rdi
    push rbp
    mov rbp, rsp
    sub rsp, 0x490
    cld
    lea rsi, [rbp+64]
    lea rdi, [rsp+0x20]
    mov ecx, 11
    rep movsq
    mov rsi, r10
    lea rdi, [rsp+0x80]
    mov rcx, [rip+cc_shown_slots+56]
    rep movsq
    lea rcx, [rip+cc_shown_slots]
    mov [rsp+0x480], rcx
    mov [rsp+0x488], r10
    mov rcx, [rip+cc_shown_slots+48]
    mov rdx, [r11]
    mov [rsp+rcx+0x88], rdx
    add r11, 8
    mov [rsp+rcx+0x80], r11
    lea r10, [rsp+0x80]
    mov rcx, [rbp+32]
    mov rdx, [rbp+40]
    mov r8, [rbp+48]
    mov r9, [rbp+56]
    cmp rax, [rip+cc_shown_slots+24]
    je 5f
    mov rdx, r10
    jmp 6f
5:  mov r9, r10
6:  call rax
    mov rsp, rbp
    pop rbp
    pop rdi
    pop rsi
    ret
// Discord keeps a message of its own here: the real one, or it would never look like the same again. Ours are on the stack, close by.
.p2align 4
cc_shown_clone:
    cmp rdx, rsp
    jb 7f
    lea rax, [rsp+0x4000]
    cmp rdx, rax
    ja 7f
    lea rax, [rip+cc_shown_slots]
    cmp [rdx+0x400], rax
    jne 7f
    mov rdx, [rdx+0x408]
7:  jmp [rip+cc_shown_slots+32]
.p2align 3
cc_shown_slots: .fill 8, 8, 0
cc_shown_end:
"#
);
extern "C" {
    fn cc_shown_row();
    fn cc_shown_more();
    fn cc_shown_plain();
    fn cc_shown_clone();
    static cc_shown_slots: u8;
    static cc_shown_end: u8;
}

/// The instructions, where the other three parts start and where the slots are.
fn code() -> (Vec<u8>, [usize; 3], usize) {
    unsafe {
        let a = cc_shown_row as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (
            std::slice::from_raw_parts(a, at(&raw const cc_shown_end)).to_vec(),
            [cc_shown_more as *const (), cc_shown_plain as _, cc_shown_clone as _].map(|p| at(p as _)),
            at(&raw const cc_shown_slots),
        )
    }
}

pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "text of messages";
    let number = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
    let to = |at: usize| -> Result<usize> { Ok((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4).context("code")?.try_into()?) as isize as usize)) };
    let patch =
        |call: usize| -> Result<Patch> { Ok(Patch { what: WHAT.into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("code")?.into(), new: vec![] }) };
    let hex = |n: usize| -> String { (n as u32).to_le_bytes().iter().map(|b| format!(r"\x{b:02x}")).collect() };

    // The function for a row of messages asks first whether the text is empty, for a thread's first message that of another one:
    // mov cl, [rbx + type]; mov rax, rbx; mov [..], cl; cmp cl, 21; jne; mov sil, 1; cmp [rbx + 0x60], 1; jne; mov rax, [rbx + 0x68]; cmp [rax + length], 0; sete sil
    let re = Regex::new(
        r"(?s-u)\x8a\x8b....\x48\x89\xd8\x88\x8d....\x80\xf9\x15\x75.\x40\xb6\x01\x83\x7b.\x01\x75.\x48\x8b\x43.\x48\x83\xb8(....)\x00\x40\x0f\x94\xc6",
    )?;
    let [at] = pe.code_matches(&re)?[..] else { bail!("{WHAT}: no rows") };
    let (row, end) = pe.function_range(at)?;
    let d = pe.bytes(row, end - row).context("code")?;
    let length = number(&re.captures(&d[at - row..]).context("code")?[1]);
    let text = length - 8;
    // It has the message in rbx, and keeps where it is: mov rbx, rdx; .. mov [rbp + message], rbx
    let head = Regex::new(r"(?s-u)\x48\x89\xd3")?;
    if !d.get(..0x40).is_some_and(|d| head.is_match(d)) {
        bail!("{WHAT}: a row's message comes from somewhere else")
    }
    let one = |re: &str, what: &str| -> Result<regex::bytes::Captures> {
        let re = Regex::new(re)?;
        let mut v = re.captures_iter(d);
        let (Some(c), None) = (v.next(), v.next()) else { bail!("{WHAT}: not one {what}") };
        Ok(c)
    };
    // mov rcx, [r14 + text]; mov rdx, [r14 + length]; add rcx, 16: the letters are behind two counters
    one(&format!(r"(?s-u)\x49\x8b\x8e{}\x49\x8b\x96{}\x48\x83\xc1\x10", hex(text), hex(length)), "text")?;
    // cmovne rcx, r14; movups xmm0, [rcx + author's]; mov rcx, [rcx + id]
    let id = number(&one(r"(?s-u)\x49\x0f\x45\xce\x0f\x10\x81....\x48\x8b\x89(....)", "id")?[1]);
    if id != length + 8 {
        bail!("{WHAT}: a different kind of message")
    }
    // A copy, when there's none it can share: mov rdx, [rbp + message]; call; nop; two counters of 1; call; mov ecx, size + 16; mov edx, 8
    let c = one(r"(?s-u)\x48\x8b\x95(....)(\xe8)....\x90\xb8\x01\x00\x00\x00\x48\x89\x85....\x48\x89\x85....\xe8....\xb9(....)\xba\x08\x00\x00\x00", "copy")?;
    let (keeps, copy, size) = (number(&c[1]), row + c.get(2).unwrap().start(), number(&c[3]) - 16);
    one(&format!(r"(?s-u)\x48\x89\x9d{}", hex(keeps)), "message")?;
    if size > MOST || size % 8 != 0 || size < id + 8 {
        bail!("{WHAT}: a message of {size:#x} bytes")
    }

    // What makes the parts of a text from it: mov rdx, [rbp + message]; mov r8d, eax; mov r9b, [..]; call
    let re = Regex::new(&format!(r"(?s-u)\x48\x8b\x95{}\x41\x89\xc0\x44\x8a\x8d....(\xe8)", hex(keeps)))?;
    let parts = to(row + re.captures(d).with_context(|| format!("{WHAT}: no parts"))?.get(1).unwrap().start() + 1)?;
    let mut users: Vec<usize> = pe.callers(parts)?.into_iter().map(|c| pe.function_start(c)).collect::<Result<_>>()?;
    users.sort_unstable();
    users.dedup();
    let which = |head: &str, body: &str, what: &str| -> Result<usize> {
        let (head, body) = (Regex::new(head)?, Regex::new(body)?);
        let mut v = vec![];
        for f in &users {
            let (a, z) = pe.function_range(*f)?;
            let d = pe.bytes(a, z - a).context("code")?;
            if a != row && head.is_match(&d[..d.len().min(0x48)]) && body.is_match(d) {
                v.push(a)
            }
        }
        let [f] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
        Ok(f)
    };
    // The rest of a row, for one that was drawn before: mov rdi, r8; mov rbx, rdx; mov rsi, rcx; then the text as above.
    let more = which(
        r"(?s-u)\x4c\x89\xc7\x48\x89\xd3\x48\x89\xce",
        &format!(r"(?s-u)\x48\x8b\x8b{}\x48\x8b\x93{}\x48\x83\xc1\x10", hex(text), hex(length)),
        "second looks at a text",
    )?;
    // What can be selected: mov rdi, r9; mov r15, r8; mov rbx, rdx; then mov rcx, rbx; mov rdx, rdi; mov r8d, eax; mov r9d, r14d; call
    let plain = which(r"(?s-u)\x4c\x89\xcf\x4d\x89\xc7\x48\x89\xd3", r"(?s-u)\x48\x89\xd9\x48\x89\xfa\x41\x89\xc0\x45\x89\xf1\xe8", "texts to select")?;

    let (mut code, [b, c, last], slots) = code();
    for (i, n) in [id, text, size / 8].into_iter().enumerate() {
        code[slots + 40 + i * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes())
    }
    let mut calls = vec![(patch(copy)?, last)];
    for (f, at, most) in [(row, 0, 6), (more, b, 4), (plain, c, 4)] {
        let v = pe.callers(f)?;
        if v.is_empty() || v.len() > most {
            bail!("{WHAT}: {} uses of one", v.len())
        }
        for x in v {
            calls.push((patch(x)?, at))
        }
    }
    Ok(Extension::hooks(code, slots, vec![(slots + 8, row), (slots + 16, more), (slots + 24, plain), (slots + 32, to(copy + 1)?)], calls))
}

/// What's in the shared memory. `at` is 0 without the hook.
#[derive(Default)]
pub struct Texts {
    at: usize,
    pid: u32,
    used: HashSet<usize>,
    ids: HashMap<u64, Seen>,
    end: usize,
}
#[derive(Default)]
struct Seen {
    slot: usize,
    text: Option<String>,
    look: String,
    times: u32,
}

impl Texts {
    pub fn new(at: usize, pid: u32) -> Self {
        Self { at, pid, ..Default::default() }
    }
    /// Without the hook, old versions go into the message itself.
    pub fn on(&self) -> bool {
        self.at != 0
    }
    /// Has Discord draw `text` for a message, or what it says. `look`: everything else about how it's drawn. How often any of
    /// it changed so far, or nothing if there's no room.
    pub fn show(&mut self, id: &str, text: Option<String>, look: &str) -> Option<u32> {
        let n: u64 = id.parse().ok().filter(|n| *n != 0)?;
        if !self.on() {
            return None;
        }
        if let Some(x) = self.ids.get(&n) {
            if (&x.text, &*x.look) == (&text, look) {
                return Some(x.times);
            }
        } else if text.is_none() && look.is_empty() {
            return Some(0);
        }
        let at = match &text {
            None => 0,
            Some(t) => {
                let at = (TEXTS + self.end).next_multiple_of(16);
                if at + 24 + t.len() > ROOM {
                    return None;
                }
                at
            }
        };
        let slot = match self.ids.get(&n) {
            Some(x) => x.slot,
            None => {
                let h = (n.wrapping_mul(HASH) >> 50) as usize;
                (0..NEAR).map(|i| (h + i) % SLOTS).find(|s| !self.used.contains(s))?
            }
        };
        if let Some(t) = &text {
            // Never used again: Discord may still have an earlier one.
            self.end = at + 24 + t.len() - TEXTS;
            launch::poke(self.pid, self.at + at, &[&(t.len() as u64).to_le_bytes()[..], &USED.to_le_bytes(), &USED.to_le_bytes(), t.as_bytes()].concat());
        }
        let to = if at == 0 { 0 } else { (self.at + at) as u64 };
        launch::poke(self.pid, self.at + IDS + slot * 16 + 8, &to.to_le_bytes());
        if self.used.insert(slot) {
            launch::poke(self.pid, self.at + IDS + slot * 16, &n.to_le_bytes())
        }
        let x = self.ids.entry(n).or_default();
        *x = Seen { slot, text, look: look.into(), times: x.times + 1 };
        Some(x.times)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::*;

    /// Texts in this process.
    pub fn here() -> Texts {
        Texts::new(unsafe { VirtualAlloc(std::ptr::null(), ROOM, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize, std::process::id())
    }
    /// The text Discord would draw for a message.
    pub fn drawn(t: &Texts, id: u64) -> Option<String> {
        t.ids.get(&id).and_then(|x| x.text.clone())
    }

    const ID: usize = 0x1e8;
    const TEXT: usize = 0x1d8;
    const SIZE: usize = 0x2b0;
    static SAW: std::sync::Mutex<Vec<(Vec<u8>, Vec<u64>)>> = std::sync::Mutex::new(vec![]);

    // Stand-ins: note what they got, and return something.
    fn note(m: *const u8, args: Vec<u64>) {
        SAW.lock().unwrap().push((unsafe { std::slice::from_raw_parts(m, SIZE) }.to_vec(), args))
    }
    extern "win64" fn row(
        a: u64,
        m: *const u8,
        b: u64,
        c: u64,
        d1: u64,
        d2: u64,
        d3: u64,
        d4: u64,
        d5: u64,
        d6: u64,
        d7: u64,
        d8: u64,
        d9: u64,
        d10: u64,
        d11: u64,
    ) -> u64 {
        note(m, vec![a, b, c, d1, d2, d3, d4, d5, d6, d7, d8, d9, d10, d11]);
        77
    }
    extern "win64" fn plain(a: u64, b: u64, c: u64, m: *const u8, d: u64) -> u64 {
        note(m, vec![a, b, c, d & 0xff]);
        78
    }
    // Copies what it's given, through the code for copies.
    static CLONE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    extern "win64" fn copies(a: u64, m: *const u8, b: u64, c: u64) -> u64 {
        let f: extern "win64" fn(u64, *const u8) -> u64 = unsafe { std::mem::transmute(CLONE.load(std::sync::atomic::Ordering::Relaxed)) };
        note(m, vec![a, b, c]);
        f(5, m)
    }
    extern "win64" fn clone(a: u64, m: *const u8) -> u64 {
        assert_eq!(a, 5);
        m as u64
    }

    #[test]
    fn discord_draws_ours_and_keeps_its_own() {
        let (mut c, [b, p, last], slots) = code();
        let mut t = here();
        assert_eq!((t.show("100", Some("old\nnew".into()), ""), t.show("200", None, "red"), t.show("300", None, "")), (Some(1), Some(1), Some(0)));
        for (i, v) in
            [t.at, row as *const () as usize, copies as *const () as usize, plain as *const () as usize, clone as *const () as usize, ID, TEXT, SIZE / 8]
                .into_iter()
                .enumerate()
        {
            c[slots + i * 8..][..8].copy_from_slice(&(v as u64).to_le_bytes())
        }
        let at = unsafe {
            let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
            at as usize
        };
        CLONE.store(at + last, std::sync::atomic::Ordering::Relaxed);
        let message = |id: u64| {
            let mut m: Vec<u64> = (0..SIZE as u64 / 8).collect();
            m[ID / 8] = id;
            m
        };
        let bytes = |m: &[u64]| -> Vec<u8> { m.iter().flat_map(|x| x.to_le_bytes()).collect() };
        // Whether the function got the message itself or one that only has another text.
        let check = |m: &[u64], text: Option<&str>| -> Vec<u64> {
            let (mut got, args) = SAW.lock().unwrap().pop().unwrap();
            if let Some(t) = text {
                let q = |i: usize| u64::from_le_bytes(got[i..i + 8].try_into().unwrap());
                let (p, n) = (q(TEXT) as *const u64, q(TEXT + 8) as usize);
                unsafe {
                    assert_eq!((*p, *p.add(1)), (USED, USED));
                    assert_eq!(std::str::from_utf8(std::slice::from_raw_parts(p.add(2) as *const u8, n)).unwrap(), t);
                }
                got[TEXT..TEXT + 16].copy_from_slice(&bytes(&m[TEXT / 8..TEXT / 8 + 2]));
            }
            assert_eq!(got, bytes(m));
            args
        };
        unsafe {
            let f: extern "win64" fn(u64, *const u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> u64 = std::mem::transmute(at);
            let g: extern "win64" fn(u64, *const u64, u64, u64) -> u64 = std::mem::transmute(at + b);
            let h: extern "win64" fn(u64, u64, u64, *const u64, u64) -> u64 = std::mem::transmute(at + p);
            for (id, text) in [(100, Some("old\nnew")), (200, None), (300, None), (400, None)] {
                let m = message(id);
                assert_eq!(f(1, m.as_ptr(), 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14), 77);
                assert_eq!(check(&m, text), (1..=14).collect::<Vec<u64>>());
                // What Discord keeps is the real one.
                assert_eq!(g(1, m.as_ptr(), 2, 3), m.as_ptr() as u64);
                assert_eq!(check(&m, text), [1, 2, 3]);
                assert_eq!(h(1, 2, 3, m.as_ptr(), 4), 78);
                assert_eq!(check(&m, text), [1, 2, 3, 4]);
            }
            // Every register a function has to keep.
            let m = message(100);
            for (o, second) in [(0, true), (b, true), (p, false)] {
                let (mut bad, sp) = (0u64, 0u64);
                std::arch::asm!("push rbx", "push rbp", "mov rax, rsp", "sub rsp, 0xa0", "and rsp, -16", "mov [rsp+0x90], rax",
                    "mov rbx, 11", "mov rbp, 12", "mov rsi, 13", "mov rdi, 14", "mov r12, 15", "mov r13, 16", "mov r15, 18", "movq xmm6, rbx", "call r14",
                    "xor rbx, 11", "xor rbp, 12", "xor rsi, 13", "xor rdi, 14", "xor r12, 15", "xor r13, 16", "xor r15, 18", "or rbx, rbp", "or rbx, rsi", "or rbx, rdi", "or rbx, r12", "or rbx, r13", "or rbx, r15",
                    "movq rcx, xmm6", "xor rcx, 11", "or rbx, rcx", "mov rcx, rbx", "mov rsp, [rsp+0x90]", "pop rbp", "pop rbx",
                    in("r14") at + o, inout("rcx") 1u64 => bad, in("rdx") if second { m.as_ptr() as u64 } else { 2 }, in("r8") 3u64, in("r9") if second { 3 } else { m.as_ptr() as u64 },
                    out("rsi") _, out("rdi") _, out("r12") _, out("r13") _, out("r15") _, out("xmm6") _, clobber_abi("win64"));
                assert_eq!((bad, sp), (0, 0));
                check(&m, Some("old\nnew"));
            }
        }
    }
    #[test]
    fn texts_change_and_go() {
        let mut t = here();
        let read = |o: usize| unsafe { *((t.at + o) as *const u64) };
        assert_eq!(read(IDS), 0);
        let slot = IDS + (100u64.wrapping_mul(HASH) >> 50) as usize * 16;
        let at = t.at;
        let read = |o: usize| unsafe { *((at + o) as *const u64) };
        assert_eq!(
            (t.show("100", Some("a".into()), "x"), t.show("100", Some("a".into()), "x"), t.show("100", Some("a".into()), "y")),
            (Some(1), Some(1), Some(2))
        );
        let first = read(slot + 8);
        assert!(read(slot) == 100 && first != 0);
        assert_eq!(t.show("100", Some("b".into()), "y"), Some(3));
        // An earlier text stays where it was.
        assert_eq!((read(slot + 8) != first, unsafe { *((first + 24) as *const u8) }), (true, b'a'));
        assert_eq!((t.show("100", None, ""), read(slot + 8)), (Some(4), 0));
        // No room, and no hook.
        assert_eq!((t.show("5", Some("x".repeat(ROOM)), ""), Texts::default().show("5", Some("x".into()), "")), (None, None));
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
    }
}
