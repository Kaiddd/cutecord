//! MessageLogger: deleted messages in red, drawn by Discord itself.
//!
//! Before Discord lays out a message, it picks the colours for it (text, highlight, the bar in front of it).
//! Our code runs in place of that function: it calls it, looks the message up in memory shared with cutecord, and
//! changes the colours if it's there. For a red background the message is also drawn the way one that mentions
//! you is, since only those have one.
use crate::{launch, scan::{Patch, Pe}, settings::Settings, sidebar::Extension};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::collections::{HashMap, HashSet};

/// The shared memory: the text's colour and the background's (0xrrggbbaa, 0: Discord's own), then the ids.
pub const ROOM: usize = IDS + SLOTS * 8;
const IDS: usize = 0x1000;
const SLOTS: usize = 1 << 14;
const NEAR: usize = 64;
/// An id no message has.
const NOBODY: u64 = 1;
const HASH: u64 = 0x9E37_79B9_7F4A_7C15;
/// Vencord's `--status-danger` and `hsl(0 85% 61% / 15%)`.
const TEXT: u32 = 0xf047_47ff;
const OVERLAY: u32 = 0xf047_4726;

// The slots: the shared memory, the two functions of Discord's, then numbers: where the message's row is in the
// caller's frame, where the id is in the row, where it is in a message, and which highlight a mention has.
core::arch::global_asm!(r#"
.globl cc_logged_colors
.globl cc_logged_kind
.globl cc_logged_slots
.globl cc_logged_end
.p2align 4
cc_logged_colors:
    push rbx
    sub rsp, 0x20
    mov rax, [rip+cc_logged_slots+24]
    mov rax, [rbp+rax]
    mov r10, [rip+cc_logged_slots+32]
    mov rbx, [rax+r10]
    call [rip+cc_logged_slots+8]
    mov rcx, rbx
    call 7f
    je 2f
    mov ecx, [r9]
    test ecx, ecx
    je 1f
    mov [rax], ecx
1:  mov ecx, [r9+4]
    test ecx, ecx
    je 2f
    mov [rax+4], ecx
    mov [rax+8], ecx
    mov dword ptr [rax+12], 0
2:  add rsp, 0x20
    pop rbx
    ret
.p2align 4
cc_logged_kind:
    push rbx
    sub rsp, 0x20
    mov rax, [rip+cc_logged_slots+40]
    mov rbx, [rcx+rax]
    call [rip+cc_logged_slots+16]
    mov rcx, rbx
    call 7f
    je 2f
    cmp dword ptr [r9+4], 0
    je 2f
    mov eax, [rip+cc_logged_slots+48]
2:  add rsp, 0x20
    pop rbx
    ret
// Whether the id in rcx is there: not zero. r9 is the shared memory; keeps rax.
7:  mov r9, [rip+cc_logged_slots]
    movabs rdx, 0x9E3779B97F4A7C15
    imul rdx, rcx
    shr rdx, 50
    mov r8d, 64
3:  mov r10, [r9+rdx*8+0x1000]
    test r10, r10
    je 5f
    cmp r10, rcx
    je 4f
    inc edx
    and edx, 0x3fff
    dec r8d
    jne 3b
    ret
4:  test rcx, rcx
5:  ret
.p2align 3
cc_logged_slots: .fill 7, 8, 0
cc_logged_end:
"#);
extern "C" { fn cc_logged_colors(); fn cc_logged_kind(); static cc_logged_slots: u8; static cc_logged_end: u8; }

/// The instructions, where the second part starts and where the slots are.
fn code() -> (Vec<u8>, usize, usize) {
    unsafe {
        let a = cc_logged_colors as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_logged_end)).to_vec(), at(cc_logged_kind as *const () as _), at(&raw const cc_logged_slots))
    }
}

fn number(b: &[u8]) -> usize { u32::from_le_bytes(b.try_into().unwrap()) as usize }

/// Whether a function fills in the colours the way we change them: the text's first, then the background and
/// its other look, then the bar, with the text's of a message that failed to send further on.
fn fits(d: &[u8]) -> bool {
    // mov [rsi + to], ecx after mov ecx, [rsp + s]; and mov [rsp + s], eax after mov eax, [rdx + color]
    let from = |to: &[u8]| {
        let s = d[d.windows(4 + to.len()).position(|w| w[..3] == [0x8b, 0x4c, 0x24] && &w[4..] == to)? + 3];
        let i = d.windows(10).position(|w| w[..2] == [0x8b, 0x82] && w[6..] == [0x89, 0x44, 0x24, s])?;
        Some(number(&d[i + 2..i + 6]))
    };
    let (Some(text), Some(back), Some(other), Some(_)) = (from(&[0x89, 0x0e]), from(&[0x89, 0x4e, 4]), from(&[0x89, 0x4e, 8]), from(&[0x89, 0x4e, 12])) else { return false };
    let failed = [&[0x8b, 0xaf][..], &(text as u32 + 4).to_le_bytes()].concat();
    other == back + 4 && memchr::memmem::find(d, &failed).is_some() && memchr::memmem::find(d, &[0x89, 0x6e, 0x30]).is_some()
}

pub fn find(pe: &Pe) -> Result<Extension> {
    let body = |f: usize| -> Result<(usize, &[u8])> { let (a, z) = pe.function_range(f)?; Ok((a, pe.bytes(a, z - a).context("deleted messages: no code")?)) };
    let one = |mut v: Vec<usize>, what: &str| -> Result<usize> { v.sort_unstable(); v.dedup(); let [x] = v[..] else { bail!("deleted messages: found {} {what}", v.len()) }; Ok(x) };
    let to = |at: usize, d: &[u8]| (at + 4).wrapping_add(i32::from_le_bytes(d.try_into().unwrap()) as isize as usize);
    let patch = |at: usize| -> Result<Patch> { Ok(Patch { what: "deleted messages".into(), rva: at, old: pe.bytes(at, 4).context("code")?.into(), new: vec![] }) };

    // Three of the colours are written out in it.
    let mut v = vec![];
    for at in pe.code_matches(&Regex::new(r"(?s-u)\xba\xff\xc6\x47\x85\xe8")?)? {
        let (a, d) = body(at)?;
        if [0xb845_c1ffu32, 0xab5d_8aff].iter().all(|c| memchr::memmem::find(d, &[&[0xba][..], &c.to_le_bytes()].concat()).is_some()) && fits(d) { v.push(a) }
    }
    let colors = one(v, "ways to pick colours")?;
    let rows = pe.users_of_file("row_body.rs")?;
    let mut v = vec![];
    for at in pe.callers(colors)? { if rows.contains(&pe.function_start(at)?) { v.push(at) } }
    let site = one(v, "places that lay out a message")?;
    let (_, d) = body(site)?;
    // mov [rbp + row], rdx, once, before anything else is called with it.
    let re = Regex::new(r"(?s-u)\x48\x89\x95(....)")?;
    let v = re.captures_iter(&d[..d.len().min(0x80)]).map(|c| number(&c[1])).collect();
    let row = one(v, "rows")?;
    // mov rdx, [rsi + id]; mov r8b, [rsi + id + 9]; mov rcx, rdi; call: whether sending the message failed
    let v = pe.code_matches(&Regex::new(r"(?s-u)\x48\x8b\x96....\x44\x8a\x86....\x48\x89\xf9\xe8")?)?.into_iter().filter_map(|at| {
        let b = pe.bytes(at, 14)?;
        let id = number(&b[3..7]);
        // mov rax, [rbp + row]; mov rdx, [rax + id]
        let used = [&[0x48, 0x8b, 0x85][..], &(row as u32).to_le_bytes(), &[0x48, 0x8b, 0x90], &b[3..7]].concat();
        (number(&b[10..14]) == id + 9 && memchr::memmem::find(d, &used).is_some()).then_some(id)
    }).collect();
    let id = one(v, "ids of a row")?;

    // mov rax, [r13 + id]; mov [..], rax; mov [..], rax; mov dl, [rbx + mentions]; mov rcx, r13; call; cmp al, 3; mov [..]; mov [..]; ja;
    // movzx eax, al; lea rcx, [table]; movsxd rax, [rcx + rax * 4]; add rax, rcx; jmp rax
    let re = Regex::new(concat!(r"(?s-u)\x49\x8b\x85(....)\x48\x89\x85....\x48\x89\x85....\x8a\x93....\x4c\x89\xe9\xe8(....)\x3c\x03.{14}\x0f\x87....",
        r"\x0f\xb6\xc0\x48\x8d\x0d(....)\x48\x63\x04\x81\x48\x01\xc8\xff\xe0"))?;
    let mut v = vec![];
    for f in pe.users_of(b"message-preview")? {
        let (a, d) = body(f)?;
        for c in re.captures_iter(d) {
            let g = |i: usize| (a + c.get(i).unwrap().start(), &c[i]);
            let table = to(g(3).0, g(3).1);
            // mov eax, 12; mov ecx, 4: the bar and the background
            let kinds: Vec<usize> = (0..4).filter(|i| pe.bytes(table + i * 4, 4).and_then(|b| pe.bytes(table.wrapping_add(i32::from_le_bytes(b.try_into().unwrap()) as isize as usize), 10)) == Some(&[0xb8, 12, 0, 0, 0, 0xb9, 4, 0, 0, 0])).collect();
            if let [kind] = kinds[..] { v.push((g(2).0, to(g(2).0, g(2).1), number(&c[1]), kind)) }
        }
    }
    let [(highlight, kind, message, mention)] = v[..] else { bail!("deleted messages: found {} highlights", v.len()) };

    let (mut code, second, slots) = code();
    for (i, n) in [row, id, message, mention].into_iter().enumerate() { code[slots + 24 + i * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes()) }
    Ok(Extension::hooks(code, slots, vec![(slots + 8, colors), (slots + 16, kind)], vec![(patch(site + 1)?, 0), (patch(highlight)?, second)]))
}

/// What's in the shared memory. `at` is 0 without the hook.
#[derive(Default)]
pub struct Marks { at: usize, pid: u32, used: HashSet<usize>, ids: HashMap<u64, usize> }

impl Marks {
    pub fn new(at: usize, pid: u32) -> Self { Self { at, pid, ..Default::default() } }
    /// Without the hook, deleted messages get a note instead.
    pub fn on(&self) -> bool { self.at != 0 }
    /// Where a new id goes: close to where its hash points, so that the code finds it.
    fn slot(&mut self, id: u64) -> Option<usize> {
        if id == 0 || self.ids.contains_key(&id) { return None }
        let h = (id.wrapping_mul(HASH) >> 50) as usize;
        let s = (0..NEAR).map(|i| (h + i) % SLOTS).find(|s| !self.used.contains(s))?;
        self.used.insert(s);
        self.ids.insert(id, s);
        Some(IDS + s * 8)
    }
    pub fn add<'a>(&mut self, ids: impl IntoIterator<Item = &'a String>) {
        if !self.on() { return }
        for id in ids.into_iter().filter_map(|i| i.parse().ok()) { if let Some(o) = self.slot(id) { launch::poke(self.pid, self.at + o, &id.to_le_bytes()) } }
    }
    /// Takes a message's highlight away, or gives it back. Its place stays taken, by no message's id, so that those after it are found.
    pub fn highlight(&mut self, id: &str, on: bool) {
        if !self.on() { return }
        match id.parse().ok().and_then(|n| self.change(n, on)) { Some((o, n)) => launch::poke(self.pid, self.at + o, &n.to_le_bytes()), None => if on { self.add([&id.to_string()]) } }
    }
    fn change(&self, id: u64, on: bool) -> Option<(usize, u64)> { Some((IDS + self.ids.get(&id)? * 8, if on { id } else { NOBODY })) }
    pub fn style(&self, s: &Settings) { if self.on() { launch::poke(self.pid, self.at, &look(s)) } }
}
fn look(s: &Settings) -> Vec<u8> { match (s.red_deletes(), &*s.delete_style) { (false, _) => [0, 0], (_, "overlay") => [0, OVERLAY], _ => [TEXT, 0] }.map(u32::to_le_bytes).concat() }

#[cfg(test)]
mod tests {
    use super::*;
    use std::arch::asm;

    // Stand-ins for Discord's two functions. They change everything a function may change.
    core::arch::global_asm!(r#"
    cc_test_colors:
        mov dword ptr [rcx], 1
        mov dword ptr [rcx+4], 2
        mov dword ptr [rcx+8], 3
        mov dword ptr [rcx+12], 4
        mov rax, rcx
        xor ecx, ecx
        xor edx, edx
        xor r8d, r8d
        mov r9, -1
        mov r10, -1
        mov r11, -1
        ret
    cc_test_kind:
        movzx eax, dl
        xor ecx, ecx
        mov r9, -1
        ret
    "#);
    extern "C" { fn cc_test_colors(); fn cc_test_kind(); }

    /// Runs the real instructions with a shared memory of ours.
    fn run(room: &[u64], id: u64) -> ([u32; 4], u8) {
        use windows_sys::Win32::System::Memory::*;
        let (mut c, second, slots) = code();
        let row = [0u64, id];
        let frame = [0u64, row.as_ptr() as u64];
        for (i, v) in [room.as_ptr() as u64, cc_test_colors as *const () as u64, cc_test_kind as *const () as u64, 8, 8, 8, 3].into_iter().enumerate() { c[slots + i * 8..][..8].copy_from_slice(&v.to_le_bytes()) }
        let (mut out, mut kind) = ([0u32; 4], 0u64);
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
            let (kept, back): (u64, u64);
            asm!("push rbp", "push rbx", "mov rbp, r13", "mov rbx, 77", "mov r12, rsp", "and rsp, -16", "sub rsp, 32", "call r14", "mov rsp, r12", "mov r15, rbx", "pop rbx", "pop rbp",
                in("r13") frame.as_ptr(), in("r14") at, lateout("r15") kept, in("rcx") out.as_mut_ptr(), in("rdx") 0u64, lateout("rax") back, out("r12") _, clobber_abi("win64"));
            assert_eq!((kept, back), (77, out.as_ptr() as u64));
            asm!("mov r12, rsp", "and rsp, -16", "sub rsp, 32", "call r14", "mov rsp, r12",
                in("r14") at.add(second), in("rcx") row.as_ptr(), in("rdx") 1u64, lateout("rax") kind, out("r12") _, clobber_abi("win64"));
            VirtualFree(at as _, 0, MEM_RELEASE);
        }
        (out, kind as u8)
    }

    #[test]
    fn only_logged_messages_change() {
        let mut m = Marks::default();
        let mut room = vec![0u64; ROOM / 8];
        // Many ids, so that some have to move over.
        let ids: Vec<u64> = (1..4000).map(|i| 1_400_000_000_000_000_000 + (i << 22)).collect();
        for id in &ids { let o = m.slot(*id).unwrap(); room[o / 8] = *id }
        assert_eq!((m.slot(ids[5]), m.slot(0)), (None, None));
        let mut style = |s: &str, on: bool| {
            let mut x = Settings { delete_style: s.into(), ..Default::default() };
            x.plugins.message_logger = on;
            room[0] = u64::from_le_bytes(look(&x).try_into().unwrap());
            room.clone()
        };
        let (text, overlay, off) = (style("text", true), style("overlay", true), style("text", false));
        for id in [ids[0], ids[1777], ids[3998]] {
            assert_eq!(run(&text, id), ([TEXT, 2, 3, 4], 1));
            assert_eq!(run(&overlay, id), ([1, OVERLAY, OVERLAY, 0], 3));
            assert_eq!(run(&off, id), ([1, 2, 3, 4], 1));
        }
        for id in [0, 5, ids[0] + 1] { assert_eq!((run(&text, id), run(&overlay, id)), (([1, 2, 3, 4], 1), ([1, 2, 3, 4], 1))) }
        // Without its highlight, and with it again. The others stay as they are.
        let mut some = text.clone();
        for id in &ids[1000..2000] { let (o, n) = m.change(*id, false).unwrap(); some[o / 8] = n }
        for (i, id) in ids.iter().enumerate() { assert_eq!(run(&some, *id).0[0], if (1000..2000).contains(&i) { 1 } else { TEXT }) }
        let (o, n) = m.change(ids[1500], true).unwrap();
        some[o / 8] = n;
        assert_eq!((run(&some, ids[1500]).0[0], m.change(3, true)), (TEXT, None));
        // A full neighbourhood ends the search too.
        let full = vec![7u64; ROOM / 8];
        assert_eq!(run(&full, 9), ([1, 2, 3, 4], 1));
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let x = find(&pe).unwrap();
        let (b, p) = x.place(pe.base, pe.base + 0x3000_0000).unwrap();
        let slots = code().2;
        println!("{:x?} {:x?}", b[slots..].chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>(), p.iter().map(|p| p.rva).collect::<Vec<_>>());
    }
}
