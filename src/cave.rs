//! Small icons that Discord draws itself, next to names in its lists.
//!
//! Discord builds a row from boxes: it makes the name, then the line the name is in, then puts that line
//! into the row. A few instructions of ours watch those three steps (`name` runs in place of making the
//! name, `push` before anything is put into a box) and, right before the line is done, put icons into it
//! with Discord's own function for icons. So they scroll, clip, fade and resize like everything else.
//! Which icons somebody has is in a table in Discord's memory that cutecord fills.
//!
//! All of it or none of it: if any part isn't found exactly as expected, nothing is changed.
use crate::scan::{Patch, Pe};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::{collections::HashMap, ffi::c_void};

const WHAT: &str = "icons next to names";
/// The code is the first page, what it reads and writes comes after.
const CODE: usize = 0x1000;
const TABLE: usize = CODE + 0x100;
const ROWS: usize = 1 << 14;
/// An id and up to 15 icons.
const ROW: usize = 128;
const LEN: usize = TABLE + ROWS * ROW;

/// Where an icon is shown.
pub const MEMBERS: u8 = 1;
/// The colour of the text around the icon.
pub const PLAIN: u32 = u32::MAX;

/// One of Discord's icons, its size in pixels, and its colour (0xrrggbb).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Icon { pub name: &'static str, pub places: u8, pub size: u8, pub color: u32 }

// data: +0 push (its first bytes, then back to it), +8 icon, +10 source location,
// +20 id, +28 name box, +30 line, +38 where this is
std::arch::global_asm!(r#"
.globl cute_cave
.globl cute_cave_name
.globl cute_cave_push
.globl cute_cave_end
.p2align 4
cute_cave:
.set D, cute_cave + 0x1000

// Makes the name with the function in r11: its arguments are passed on, the id in rcx and the resulting
// box are kept, and r10, where this is.
cute_cave_name:
    push rbx
    sub rsp, 0x50
    mov rbx, rcx
    mov rax, [rsp + 0x80]
    mov [rsp + 0x20], rax
    mov rax, [rsp + 0x88]
    mov [rsp + 0x28], rax
    mov rax, [rsp + 0x90]
    mov [rsp + 0x30], rax
    mov rax, [rsp + 0x98]
    mov [rsp + 0x38], rax
    mov [rip + D + 0x38], r10
    mov qword ptr [rip + D + 0x28], 0
    call r11
    mov [rip + D + 0x20], rbx
    mov [rip + D + 0x28], rax
    mov qword ptr [rip + D + 0x30], 0
    add rsp, 0x50
    pop rbx
    ret

// Before the child at rdx goes into the box at rcx.
cute_cave_push:
    cmp qword ptr [rip + D + 0x28], 0
    jne 2f
1:  jmp [rip + D]
2:  cmp dword ptr [rdx], 0
    jne 1b
    mov rax, [rdx + 8]
    cmp rax, [rip + D + 0x28]
    jne 3f
    mov [rip + D + 0x30], rcx
    jmp 1b
3:  add rax, 0x10
    cmp rax, [rip + D + 0x30]
    jne 1b
    // The line is done: find the id's icons.
    mov qword ptr [rip + D + 0x28], 0
    mov r8, [rip + D + 0x20]
    movabs r9, 0x9E3779B97F4A7C15
    imul r9, r8
    shr r9, 50
    mov r11d, 32
4:  mov r10, r9
    shl r10, 7
    lea rax, [rip + D + 0x100]
    add r10, rax
    cmp [r10], r8
    je 5f
    cmp qword ptr [r10], 0
    je 1b
    inc r9
    and r9d, 0x3fff
    dec r11d
    jnz 4b
    jmp 1b
5:  push rbx
    push rsi
    push rdi
    push r12
    push r13
    sub rsp, 0x50
    mov rdi, rcx
    mov r13, rdx
    mov r12, [rip + D + 0x30]
    lea rbx, [r10 + 8]
    mov esi, 15
6:  movzx eax, word ptr [rbx]
    test eax, eax
    jz 8f
    mov ecx, [rip + D + 0x38]
    test [rbx + 2], cl
    jz 7f
    // A child of the kind "icon": size in pixels, colour, number.
    xorps xmm0, xmm0
    movups [rsp + 0x30], xmm0
    movups [rsp + 0x40], xmm0
    mov dword ptr [rsp + 0x30], 2
    mov dword ptr [rsp + 0x34], 6
    movzx ecx, byte ptr [rbx + 3]
    cvtsi2ss xmm0, ecx
    movss [rsp + 0x38], xmm0
    mov ecx, [rbx + 4]
    mov [rsp + 0x3c], ecx
    mov [rsp + 0x4c], ax
    mov eax, 0x100
    test ecx, ecx
    mov edx, 1
    cmovz eax, edx
    mov [rsp + 0x4e], ax
    mov rcx, r12
    lea rdx, [rsp + 0x30]
    call [rip + D]
7:  add rbx, 8
    dec esi
    jnz 6b
8:  mov rcx, rdi
    mov rdx, r13
    add rsp, 0x50
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbx
    jmp 1b
cute_cave_end:
"#);
extern "C" { static cute_cave: u8; static cute_cave_name: u8; static cute_cave_push: u8; static cute_cave_end: u8; }
fn addr(p: *const u8) -> usize { p as usize }
fn code() -> &'static [u8] { unsafe { std::slice::from_raw_parts(&raw const cute_cave, addr(&raw const cute_cave_end) - addr(&raw const cute_cave)) } }

/// A call that makes a name.
#[derive(serde::Serialize, serde::Deserialize)]
struct Name { at: usize, old: Vec<u8>, to: usize, place: u8 }
/// What was found in Discord: the function that puts a child into a box, the one that turns an icon into a child, and the names.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Cave { push: usize, start: Vec<u8>, icon: usize, names: Vec<Name>, numbers: HashMap<String, u16> }

/// The only match in the code.
fn only(pe: &Pe, re: &str, what: &str) -> Result<usize> {
    let v = pe.code_matches(&Regex::new(re)?)?;
    let [at] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
    Ok(at)
}

pub fn find(pe: &Pe) -> Result<Cave> {
    // A list with room for one 32-byte child inside: "if full, grow", then append.
    let push = only(pe, r"(?s-u)\x55\x56\x57\x53\x48\x83\xec.\x48\x8d\x6c\x24.\x48\xc7\x45.\xfe\xff\xff\xff\x48\x89\xce\x48\x8d\x99....\x48\x8b\x81....\x48\x83\xf8\x02\x48\x8b\x89....\x48\x0f\x42\xc8\x41\xb8\x01\x00\x00\x00\x4c\x0f\x43\xc0\x4c\x39\xc1\x75", "functions that add a child")?;
    // Several functions name the icon type; the one everybody calls turns an icon into a child.
    let mut icons: Vec<(usize, usize)> = pe.users_of(b"leyline::hosted::icon::Icon")?.into_iter().map(|f| Ok((pe.callers(f)?.len(), f))).collect::<Result<_>>()?;
    icons.sort_unstable();
    let icon = icons.pop().filter(|i| i.0 > 50 && icons.last().is_none_or(|j| j.0 * 10 < i.0)).context("icons next to names: icon function not found")?.1;
    // Names in the member list are made by the function that knows role gradients, called from the rows.
    let rows = pe.users_of(b"member-row")?;
    let mut names = vec![];
    for to in pe.users_of(b"member-role-name-gradient")? {
        for at in pe.callers(to)? {
            if pe.function_start(at).is_ok_and(|s| rows.contains(&s)) { names.push(Name { at, old: pe.bytes(at, 5).context("code")?.into(), to, place: MEMBERS }) }
        }
    }
    if names.is_empty() { bail!("{WHAT}: member rows not found") }
    // Some code has a list with more icons than the rest; what most agree on is the client's.
    let lists = pe.icon_names()?;
    let list = lists.iter().max_by_key(|a| lists.iter().filter(|b| a == b).count()).context("icons next to names: no list of icons")?;
    let numbers = list.iter().enumerate().map(|(i, n)| (n.clone(), i as u16)).collect();
    Ok(Cave { push, start: pe.bytes(push, 8).context("code")?.into(), icon, names, numbers })
}

impl Cave {
    pub const LEN: usize = LEN;
    pub const CODE: usize = CODE;
    pub fn changes(&self) -> usize { self.names.len() + 1 }
    /// The bytes to write at `at`, and the patches, for a Discord loaded at `base`.
    pub fn place(&self, base: usize, at: usize) -> Result<(Vec<u8>, Vec<Patch>)> {
        let mut b = code().to_vec();
        let rel = |to: usize, from: usize| -> Result<[u8; 4]> { Ok(i32::try_from(to as i64 - from as i64)?.to_le_bytes()) };
        b.resize(b.len().next_multiple_of(16), 0xcc);
        let old = b.len();
        b.extend(&self.start);
        b.push(0xe9);
        let next = at + b.len() + 4;
        b.extend(rel(base + self.push + self.start.len(), next)?);
        let entry = |p: *const u8| at + addr(p) - addr(&raw const cute_cave);
        let patch = |rva: usize, old: &[u8], op: u8, to: usize| -> Result<Patch> {
            let mut new = vec![op];
            new.extend(rel(to, base + rva + 5)?);
            new.resize(old.len(), 0x90);
            Ok(Patch { what: WHAT.into(), rva, old: old.into(), new })
        };
        let mut p = vec![patch(self.push, &self.start, 0xe9, entry(&raw const cute_cave_push))?];
        for n in &self.names {
            b.resize(b.len().next_multiple_of(16), 0xcc);
            let s = at + b.len();
            // lea r11, [name]; mov r10d, place; jmp cute_cave_name
            b.extend([0x4c, 0x8d, 0x1d]); b.extend(rel(base + n.to, s + 7)?);
            b.extend([0x41, 0xba, n.place, 0, 0, 0, 0xe9]); b.extend(rel(entry(&raw const cute_cave_name), s + 18)?);
            p.push(patch(n.at, &n.old, 0xe8, s)?);
        }
        if b.len() > CODE { bail!("{WHAT}: too much code") }
        b.resize(LEN, 0);
        let file = b"cutecord";
        for (i, v) in [at + old, base + self.icon, at + CODE + 0x40].into_iter().enumerate() { b[CODE + i * 8..][..8].copy_from_slice(&(v as u64).to_le_bytes()) }
        b[CODE + 0x40..][..16].copy_from_slice(&[((at + CODE + 0x60) as u64).to_le_bytes(), (file.len() as u64).to_le_bytes()].concat());
        b[CODE + 0x50..][..8].copy_from_slice(&[1, 0, 0, 0, 1, 0, 0, 0]);
        b[CODE + 0x60..][..file.len()].copy_from_slice(file);
        Ok((b, p))
    }
}

/// The table in Discord's memory.
pub struct Table { process: *mut c_void, at: usize, numbers: HashMap<String, u16>, rows: HashMap<u64, usize>, used: Vec<u64>, plugins: Vec<bool> }
unsafe impl Send for Table {}
impl Table {
    pub fn new(process: *mut c_void, at: usize, c: &Cave) -> Self { Self { process, at: at + TABLE, numbers: c.numbers.clone(), rows: HashMap::new(), used: vec![0; ROWS], plugins: vec![] } }
    /// Where an id's row is or will be: close to where its hash points, so that the code finds it.
    fn row(&mut self, id: u64) -> Option<usize> {
        if let Some(r) = self.rows.get(&id) { return Some(*r) }
        let h = (id.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 50) as usize;
        let r = (0..32).map(|i| (h + i) % ROWS).find(|r| self.used[*r] == 0)?;
        self.used[r] = id;
        self.rows.insert(id, r);
        Some(r)
    }
    /// Notes which plugins want icons; whether that changed.
    pub fn show(&mut self, plugins: &[bool]) -> bool { let new = self.plugins != plugins; if new { self.plugins = plugins.into() } new }
    pub fn set(&mut self, id: u64, icons: &[Icon]) {
        if id == 0 || icons.is_empty() && !self.rows.contains_key(&id) { return }
        let Some(r) = self.row(id) else { return };
        let mut b = [0u8; ROW];
        for (i, (n, x)) in icons.iter().filter_map(|x| Some((*self.numbers.get(x.name)?, x))).take(15).enumerate() {
            b[8 + i * 8..][..8].copy_from_slice(&(n as u64 | (x.places as u64) << 16 | (x.size as u64) << 24 | (if x.color == PLAIN { 0 } else { x.color << 8 | 0xff } as u64) << 32).to_le_bytes());
        }
        b[..8].copy_from_slice(&id.to_le_bytes());
        unsafe { windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory(self.process, (self.at + r * ROW) as _, b.as_ptr() as _, ROW, std::ptr::null_mut()); }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let c = find(&pe).unwrap();
        let (b, p) = c.place(pe.base, pe.base + 0x3000_0000).unwrap();
        if let Some(o) = std::env::var_os("CUTECORD_TEST_OUT") { std::fs::write(o, &b[..TABLE]).unwrap(); for x in &p { println!("{:x} {:02x?} -> {:02x?}", x.rva, x.old, x.new) } }
    }
}
