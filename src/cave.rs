//! Small icons that Discord draws itself, next to names in its lists.
//!
//! Discord builds a row from boxes: it makes the name, then the line the name is in, then puts that line
//! into the row. A few instructions of ours watch those three steps (`name` runs in place of making the
//! name, `push` before anything is put into a box) and, right before the line is done, put icons into it
//! with Discord's own function for icons. So they scroll, clip, fade and resize like everything else.
//! Which icons somebody has is in a table in Discord's memory that cutecord fills.
//!
//! Typing dots at the end of a channel's row work alike: `row` runs in place of making a row and sees whose it
//! is, `end_of_row` in place of finishing it.
//!
//! Each of the two is there completely or not at all: if any part isn't found exactly as expected, it's left out.
use crate::scan::{Patch, Pe};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::{collections::HashMap, ffi::c_void};

const WHAT: &str = "icons next to names";
/// The code is the first page, what it reads and writes comes after.
const CODE: usize = 0x1000;
const TABLE: usize = CODE + 0x1000;
/// The channels where somebody is typing: how many, then their ids.
const TYPING: usize = CODE + 0x100;
const MOST: usize = 256;
const ROWS: usize = 1 << 14;
/// An id and up to 15 icons.
const ROW: usize = 128;
const LEN: usize = TABLE + ROWS * ROW;

/// Where an icon is shown.
pub const MEMBERS: u8 = 1;
/// Instead of a channel's own.
pub const CHANNEL: u8 = 2;
/// At the end of a channel's row.
pub const END: u8 = 4;
/// Not a place: the channel looks muted.
pub const MUTED: u8 = 8;
/// The colour of the text around the icon.
pub const PLAIN: u32 = u32::MAX;

/// One of Discord's icons, its size in pixels, and its colour (0xrrggbb).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Icon { pub name: &'static str, pub places: u8, pub size: u8, pub color: u32 }

// The data page: +0 push (its first bytes, then on to the rest), +10 id, +18 the name's box, +20 the line it's in, +28 where this is.
// Discord's functions, with the address for the result first: +30 new typing dots(name, length, colour), +38 dots to child(dots, source),
// +48 new box(source), +50 flex(box), +58 items-center(box), +60 pixels(u8), +68 gap(box, pixels), +70 add child(box, child), +78 box to child(box, source).
// +40 where the dots' size is, +80 where the end of a list item is, +88 what this row gets, +90 their colour, +a0 a source location,
// +c0 a name, +d0 the table's row of the channel being made, +d8 where a channel's id is in what its row is made from, +e0 its icon, +e8 whether it's muted,
// +f0 icon to child(icon, source), // +100 the channels with dots.
std::arch::global_asm!(r#"
.p2align 4
cute_cave:
.set D, cute_cave + 0x1000

// Calls r11 with the caller's arguments, of which up to four are on the stack; keeps rcx in rbx.
.macro forward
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
    call r11
.endm
.macro back
    add rsp, 0x50
    pop rbx
    ret
.endm

// Makes the name with the function in r11, and keeps the id in rcx, the resulting box, and r10, where this is.
cute_cave_name:
    mov [rip + D + 0x28], r10
    mov qword ptr [rip + D + 0x18], 0
    forward
    mov [rip + D + 0x10], rbx
    mov [rip + D + 0x18], rax
    mov qword ptr [rip + D + 0x20], 0
    back

// Before the child at rdx goes into the box at rcx.
cute_cave_push:
    cmp qword ptr [rip + D + 0x18], 0
    jne 2f
1:  jmp [rip + D]
2:  cmp dword ptr [rdx], 0
    jne 1b
    mov rax, [rdx + 8]
    cmp rax, [rip + D + 0x18]
    jne 3f
    mov [rip + D + 0x20], rcx
    jmp 1b
3:  add rax, 0x10
    cmp rax, [rip + D + 0x20]
    jne 1b
    // The line is done.
    mov qword ptr [rip + D + 0x18], 0
    mov r10, [rip + D + 0x10]
    call cute_cave_find
    test r10, r10
    jz 1b
    push rcx
    push rdx
    sub rsp, 0x28
    mov rcx, [rip + D + 0x20]
    mov rdx, r10
    mov r8d, [rip + D + 0x28]
    call cute_cave_icons
    add rsp, 0x28
    pop rdx
    pop rcx
    jmp 1b

// The table's row for the id in r10, or 0. Changes only rax.
cute_cave_find:
    push r8
    push r9
    push r11
    mov r8, r10
    xor r10d, r10d
    test r8, r8
    jz 3f
    movabs r9, 0x9E3779B97F4A7C15
    imul r9, r8
    shr r9, 50
    mov r11d, 32
1:  mov r10, r9
    shl r10, 7
    lea rax, [rip + D + 0x1000]
    add r10, rax
    cmp [r10], r8
    je 3f
    cmp qword ptr [r10], 0
    je 2f
    inc r9
    and r9d, 0x3fff
    dec r11d
    jnz 1b
2:  xor r10d, r10d
3:  pop r11
    pop r9
    pop r8
    ret

// Puts the icons in the table's row at rdx that belong into the place in r8 into the box at rcx.
cute_cave_icons:
    push rbx
    push rsi
    push rdi
    push r12
    sub rsp, 0x48
    mov r12, rcx
    mov edi, r8d
    lea rbx, [rdx + 8]
    mov esi, 15
1:  cmp word ptr [rbx], 0
    jz 3f
    test [rbx + 2], dil
    jz 2f
    // A child of the kind "icon": size in pixels, colour, number, and whether it has its own colour.
    mov cl, [rbx + 3]
    call [rip + D + 0x60]
    xorps xmm1, xmm1
    movups [rsp + 0x20], xmm1
    movups [rsp + 0x30], xmm1
    mov dword ptr [rsp + 0x20], 2
    mov dword ptr [rsp + 0x24], 6
    movss [rsp + 0x28], xmm0
    mov ecx, [rbx + 4]
    mov [rsp + 0x2c], ecx
    mov ax, [rbx]
    mov [rsp + 0x3c], ax
    mov eax, 0x100
    test ecx, ecx
    mov edx, 1
    cmovz eax, edx
    mov [rsp + 0x3e], ax
    mov rcx, r12
    lea rdx, [rsp + 0x20]
    call [rip + D]
2:  add rbx, 8
    dec esi
    jnz 1b
3:  add rsp, 0x48
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret

// Makes the row of the text channel at rcx with the function in r11, after changing its icon and look.
cute_cave_text_row:
    mov rax, [rip + D + 0xd8]
    mov r10, [rcx + rax]
    call cute_cave_find
    mov [rip + D + 0xd0], r10
    test r10, r10
    jz 4f
    push rdx
1:  add r10, 8
    mov dx, [r10]
    test dx, dx
    jz 3f
    test byte ptr [r10 + 2], 2
    jz 2f
    mov rax, [rip + D + 0xe0]
    mov [rcx + rax], dx
2:  test byte ptr [r10 + 2], 8
    jz 1b
    mov rax, [rip + D + 0xe8]
    mov byte ptr [rcx + rax], 1
    jmp 1b
3:  pop rdx
4:  forward
    mov qword ptr [rip + D + 0xd0], 0
    back

// Makes the line with its icon and name with the function in r11, and puts icons at its end.
cute_cave_text_line:
    push rbx
    sub rsp, 0x20
    call r11
    mov rbx, rax
    mov rdx, [rip + D + 0xd0]
    test rdx, rdx
    jz 1f
    lea rcx, [rax + 0x10]
    mov r8d, 4
    call cute_cave_icons
1:  mov rax, rbx
    add rsp, 0x20
    pop rbx
    ret

// Makes the row of the voice channel at rdx with the function in r11, and notes what goes to its end:
// 1 typing dots, 2 icons.
cute_cave_row:
    push rcx
    mov rax, [rip + D + 0xd8]
    mov r10, [rdx + rax]
    xor ecx, ecx
    mov eax, [rip + D + 0x100]
1:  dec eax
    js 2f
    push rdx
    lea rdx, [rip + D + 0x108]
    cmp r10, [rdx + rax * 8]
    pop rdx
    jne 1b
    mov ecx, 1
2:  call cute_cave_find
    mov [rip + D + 0xd0], r10
    test r10, r10
    jz 5f
3:  add r10, 8
    cmp word ptr [r10], 0
    jz 5f
    test byte ptr [r10 + 2], 4
    jz 4f
    or ecx, 2
4:  test byte ptr [r10 + 2], 8
    jz 3b
    mov rax, [rip + D + 0xe8]
    mov byte ptr [rdx + rax], 1
    jmp 3b
5:  mov [rip + D + 0x88], cl
    pop rcx
    forward
    mov byte ptr [rip + D + 0x88], 0
    mov qword ptr [rip + D + 0xd0], 0
    back

// Finishes the row's list item at rcx with the function in r11, and puts icons and typing dots at its end,
// after what may already be there.
cute_cave_end_of_row:
    cmp byte ptr [rip + D + 0x88], 0
    jne 1f
    jmp r11
1:  push rbx
    push rsi
    push rdi
    push r12
    sub rsp, 0x1c8
    mov rbx, rcx
    call r11
    mov rsi, [rip + D + 0x80]
    add rsi, rbx
    // A line for them all.
    lea rcx, [rsp + 0xa0]
    lea rdx, [rip + D + 0xa0]
    call [rip + D + 0x48]
    lea rcx, [rsp + 0x130]
    lea rdx, [rsp + 0xa0]
    call [rip + D + 0x50]
    lea rcx, [rsp + 0xa0]
    lea rdx, [rsp + 0x130]
    call [rip + D + 0x58]
    mov cl, 6
    call [rip + D + 0x60]
    movaps xmm2, xmm0
    lea rcx, [rsp + 0x130]
    lea rdx, [rsp + 0xa0]
    call [rip + D + 0x68]
    cmp qword ptr [rsi], 0
    je 2f
    lea rcx, [rsp + 0x130]
    mov rdx, rsi
    call [rip + D + 0x70]
2:  mov rdi, [rip + D + 0xd0]
    test byte ptr [rip + D + 0x88], 2
    jz 5f
    mov r12d, 15
3:  add rdi, 8
    cmp word ptr [rdi], 0
    jz 5f
    test byte ptr [rdi + 2], 4
    jz 4f
    // An icon: no id, then the same as in `cute_cave_icons`.
    mov cl, [rdi + 3]
    call [rip + D + 0x60]
    xorps xmm1, xmm1
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm1
    movups [rsp + 0x50], xmm1
    movups [rsp + 0x60], xmm1
    mov qword ptr [rsp + 0x30], 2
    mov dword ptr [rsp + 0x50], 6
    movss [rsp + 0x54], xmm0
    mov ecx, [rdi + 4]
    mov [rsp + 0x58], ecx
    mov ax, [rdi]
    mov [rsp + 0x68], ax
    mov eax, 0x100
    test ecx, ecx
    mov edx, 1
    cmovz eax, edx
    mov [rsp + 0x6a], ax
    lea rcx, [rsp + 0x80]
    lea rdx, [rsp + 0x30]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0xf0]
    lea rcx, [rsp + 0x130]
    lea rdx, [rsp + 0x80]
    call [rip + D + 0x70]
4:  dec r12d
    jnz 3b
5:  test byte ptr [rip + D + 0x88], 1
    jz 6f
    lea rcx, [rsp + 0x30]
    lea rdx, [rip + D + 0xc0]
    mov r8d, 15
    lea r9, [rip + D + 0x90]
    call [rip + D + 0x30]
    mov rax, [rip + D + 0x40]
    mov dword ptr [rsp + rax + 0x30], 0x40c00000
    lea rcx, [rsp + 0x80]
    lea rdx, [rsp + 0x30]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x38]
    lea rcx, [rsp + 0x130]
    lea rdx, [rsp + 0x80]
    call [rip + D + 0x70]
6:  mov rcx, rsi
    lea rdx, [rsp + 0x130]
    lea r8, [rip + D + 0xa0]
    call [rip + D + 0x78]
    mov rax, rbx
    add rsp, 0x1c8
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret
cute_cave_end:
"#);
extern "C" { static cute_cave: u8; static cute_cave_name: u8; static cute_cave_push: u8; static cute_cave_row: u8; static cute_cave_text_row: u8; static cute_cave_text_line: u8; static cute_cave_end_of_row: u8; static cute_cave_end: u8; }
fn addr(p: *const u8) -> usize { p as usize }
fn code() -> &'static [u8] { unsafe { std::slice::from_raw_parts(&raw const cute_cave, addr(&raw const cute_cave_end) - addr(&raw const cute_cave)) } }

/// Our code that runs instead of a function of Discord's.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
enum With { Name, Row, EndOfRow, TextRow, TextLine }
/// A call that goes through our code.
#[derive(serde::Serialize, serde::Deserialize)]
struct Call { at: usize, old: Vec<u8>, to: usize, with: With, place: u8 }
/// What was found in Discord: its functions by their place in the data page, plain values for there, the function
/// that puts a child into a box (its address and first bytes), and the calls to change.
#[derive(serde::Serialize, serde::Deserialize, Default)]
pub struct Cave { functions: Vec<(usize, usize)>, values: Vec<(usize, u64)>, push: Option<(usize, Vec<u8>)>, calls: Vec<Call>, numbers: HashMap<String, u16> }

const SPACING: usize = 0x60;

/// The only match in the code.
fn only(pe: &Pe, re: &str, what: &str) -> Result<usize> {
    let v = pe.code_matches(&Regex::new(re)?)?;
    let [at] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) };
    Ok(at)
}
/// The `call`s in some code: where, and to what.
fn calls(pe: &Pe, from: usize, to: usize) -> Vec<(usize, usize)> {
    let d = pe.bytes(from, to - from).unwrap_or_default();
    memchr::memchr_iter(0xe8, d).filter_map(|i| {
        let t = usize::try_from((from + i + 5) as i64 + i32::from_le_bytes(d.get(i + 1..i + 5)?.try_into().ok()?) as i64).ok()?;
        // Small functions aren't in the exception directory, but they aren't inside another one.
        let (a, b) = pe.function_range(t).ok()?;
        (a == t || t >= b && pe.is_code(t).unwrap_or(false)).then_some((from + i, t))
    }).collect()
}
/// Discord's way to say something, from what its own code calls most often after a function.
fn usual(pe: &Pe, after: &[usize], fits: &dyn Fn(usize) -> bool) -> Option<usize> {
    let mut n: HashMap<usize, usize> = HashMap::new();
    for c in after { if let Some((_, t)) = calls(pe, c + 5, c + 85).first() { if fits(*t) { *n.entry(*t).or_default() += 1 } } }
    n.into_iter().max_by_key(|n| n.1).filter(|n| n.1 > 20).map(|n| n.0)
}
fn call(pe: &Pe, at: usize, to: usize, with: With, place: u8) -> Result<Call> { Ok(Call { at, old: pe.bytes(at, 5).context("code")?.into(), to, with, place }) }

/// Where a channel's row gets its end (the row has a part for buttons, made by a function of its own), that function, and the row's.
fn channel_row(pe: &Pe) -> Result<(usize, usize, usize)> {
    let rows = pe.users_of(b"sidebar-channel")?;
    let mut ends = vec![];
    for f in pe.users_of(b"ch-actions")? { for c in pe.callers(f)? { let r = pe.function_start(c)?; if rows.contains(&r) { ends.push((c, f, r)) } } }
    let [x] = ends[..] else { bail!("{WHAT}: found {} channel rows", ends.len()) };
    Ok(x)
}

impl Cave {
    /// Functions to build a line of things with, as Discord's own code does it.
    pub fn tools(&mut self, pe: &Pe) -> Result<()> {
        // A plain box is what the rows make most, and what follows gives it its style.
        let row = channel_row(pe)?.2;
        let (a, b) = pe.function_range(row)?;
        let located = Regex::new(r"(?s-u)\x48\x8d\x15....\x48[\x8d\x89].{1,7}?\xe8")?;
        let mut n: HashMap<usize, usize> = HashMap::new();
        for m in located.find_iter(pe.bytes(a, b - a).context("code")?) { if let Some((_, t)) = calls(pe, a + m.end() - 1, a + m.end() + 4).first() { *n.entry(*t).or_default() += 1 } }
        let new = n.into_iter().max_by_key(|n| n.1).filter(|n| n.1 > 5).context("icons next to names: boxes not found")?.0;
        let after = pe.callers(new)?;
        let flex = usual(pe, &after, &|_| true).context("icons next to names: style not found")?;
        // mov byte [rax + align], 4
        let four = Regex::new(r"(?s-u)\xc6\x80....\x04")?;
        let sets = |t: usize| pe.function_range(t).ok().and_then(|r| pe.bytes(r.0, (r.1 - r.0).min(0x60))).is_some_and(|b| four.is_match(b));
        let after = pe.callers(flex)?;
        let center = usual(pe, &after, &sets).context("icons next to names: style not found")?;
        let after = pe.callers(center)?;
        let spacing = usual(pe, &after, &|t| !sets(t)).context("icons next to names: style not found")?;
        let after: Vec<usize> = after.into_iter().filter_map(|c| calls(pe, c + 5, c + 85).first().filter(|x| x.1 == spacing).map(|x| x.0)).collect();
        let gap = usual(pe, &after, &|_| true).context("icons next to names: style not found")?;
        self.functions.extend([(0x48, new), (0x50, flex), (0x58, center), (SPACING, spacing), (0x68, gap)]);
        Ok(())
    }

    /// Typing dots at the end of the rows of channels.
    pub fn dots(&mut self, pe: &Pe) -> Result<()> {
        // "fw-typing" are the dots in the list of friends: made, then put into a box.
        let id = pe.find_rdata(b"fw-typing")?;
        let [(site, _)] = pe.lea_refs_any(id)?[..] else { bail!("{WHAT}: typing dots not found") };
        let c = calls(pe, site, site + 0x60);
        let [(_, new), (_, add), ..] = c[..] else { bail!("{WHAT}: typing dots not found") };
        // mov dword [rsi + size], 3.2
        let d = pe.bytes(site, 0x60).context("code")?;
        let size = memchr::memmem::find(d, &3.2f32.to_le_bytes()).filter(|i| d[i - 3..i - 1] == [0xc7, 0x46]).map(|i| d[i - 1]).context("icons next to names: size of the typing dots not found")?;
        let (a, b) = pe.function_range(add)?;
        let c = calls(pe, a, b);
        let [(_, dots), (_, child), ..] = c[..] else { bail!("{WHAT}: typing dots not found") };
        if !self.values.iter().any(|v| v.0 == 0xd8) { bail!("{WHAT}: a channel's id not found") }
        // Of what makes icons, one is used by far the most.
        let mut icons = pe.users_of(b"leyline::hosted::icon::Icon")?.into_iter().map(|f| Ok((pe.callers(f)?.len(), f))).collect::<Result<Vec<_>>>()?;
        icons.sort();
        let icon = icons.pop().filter(|i| i.0 > 50 && icons.last().is_none_or(|j| j.0 * 10 < i.0)).context("icons next to names: icon function not found")?.1;
        let functions = [(0x30, new), (0x38, dots), (0x70, child), (0xf0, icon)];
        let (end, end_fn, row) = channel_row(pe)?;
        // lea rax, [rcx + slot]; mov [rbp - 8], rax; cmp qword [rcx + slot], 0
        let slot = Regex::new(r"(?s-u)\x48\x8d\x81(....)\x48\x89\x45.\x48\x83\xb9....\x00")?;
        let (a, b) = pe.function_range(end_fn)?;
        let mut slots: Vec<(u32, usize)> = calls(pe, a, b).into_iter().filter_map(|(_, t)| {
            let (a, b) = pe.function_range(t).ok().filter(|r| r.1 - r.0 < 0xc0)?;
            Some((u32::from_le_bytes(slot.captures(pe.bytes(a, b - a)?)?[1].try_into().ok()?), calls(pe, a, b).first()?.1))
        }).collect();
        // There is one for buttons too; the one that takes a plain box is used by far the most.
        slots.sort_by_cached_key(|s| pe.callers(s.1).map_or(0, |c| c.len()));
        let Some(&(slot, any)) = slots.last() else { bail!("{WHAT}: end of a channel's row not found") };
        let mut c = vec![call(pe, end, end_fn, With::EndOfRow, 0)?];
        for at in pe.callers(row)? { c.push(call(pe, at, row, With::Row, 0)?) }
        self.functions.extend(functions);
        self.functions.push((0x78, any));
        self.values.extend([(0x40, size as u64), (0x80, slot as u64)]);
        self.calls.extend(c);
        Ok(())
    }

    /// The rows of text channels, which are made in another way than those of voice channels.
    pub fn text_rows(&mut self, pe: &Pe) -> Result<()> {
        let one = |v: Vec<usize>, what: &str| -> Result<usize> { let [x] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) }; Ok(x) };
        let slop = pe.users_of(b"row-slop")?;
        let row = one(pe.users_of(b"sidebar-channel")?.into_iter().filter(|f| slop.contains(f)).collect(), "rows of text channels")?;
        let (a, b) = pe.function_range(row)?;
        let inside = calls(pe, a, b);
        // The row calls what makes that line, and that calls what makes the icon.
        let mut found = vec![];
        for icon in pe.users_of(b"DESKTOP_CHANNEL_ICON_A11Y_LABEL")? { for c in pe.callers(icon)? { let f = pe.function_start(c)?; if inside.iter().any(|c| c.1 == f) { found.push((icon, f)) } } }
        found.dedup();
        let [(icon, line)] = found[..] else { bail!("{WHAT}: found {} lines with an icon and a name", found.len()) };
        // Where things are in what the row is made from.
        let place = |f: usize, re: &str, what: &str| -> Result<u64> {
            let (a, b) = pe.function_range(f)?;
            let m = Regex::new(re)?;
            let m = m.captures(pe.bytes(a, b - a).context("code")?).with_context(|| format!("{WHAT}: a channel's {what} not found"))?;
            Ok(u32::from_le_bytes(m[1].try_into()?) as u64)
        };
        // mov rbx, rcx; mov rax, [rcx + id]
        let id = place(row, r"(?s-u)\x48\x89\xcb\x48\x8b\x81(..\x00\x00)", "id")?;
        // movzx eax, word [rdi + icon]; mov dword [..], 0
        let number = place(icon, r"(?s-u)\x0f\xb7\x87(..\x00\x00)\xc7\x45.\x00\x00\x00\x00", "icon")?;
        // mov dl, [rbx + muted]; mov byte [..], 1; mov [..], rcx; mov [..], dl; call: whether it's shown as muted
        let muted = place(row, r"(?s-u)\x8a\x93(..\x00\x00)\xc6\x85....\x01\x48\x89\x8d....\x88\x95....\xe8", "look")?;
        let mut c = vec![];
        for at in pe.callers(row)? { c.push(call(pe, at, row, With::TextRow, 0)?) }
        for at in inside.iter().filter(|c| c.1 == line) { c.push(call(pe, at.0, line, With::TextLine, 0)?) }
        self.values.extend([(0xd8, id), (0xe0, number), (0xe8, muted)]);
        self.calls.extend(c);
        Ok(())
    }

    /// The names in the member list.
    pub fn names(&mut self, pe: &Pe) -> Result<()> {
        // A list with room for one 32-byte child inside: "if full, grow", then append.
        let push = only(pe, r"(?s-u)\x55\x56\x57\x53\x48\x83\xec.\x48\x8d\x6c\x24.\x48\xc7\x45.\xfe\xff\xff\xff\x48\x89\xce\x48\x8d\x99....\x48\x8b\x81....\x48\x83\xf8\x02\x48\x8b\x89....\x48\x0f\x42\xc8\x41\xb8\x01\x00\x00\x00\x4c\x0f\x43\xc0\x4c\x39\xc1\x75", "functions that add a child")?;
        // They are made by the function that knows role gradients, called from the rows.
        let rows = pe.users_of(b"member-row")?;
        let mut names = vec![];
        for to in pe.users_of(b"member-role-name-gradient")? {
            for at in pe.callers(to)? { if pe.function_start(at).is_ok_and(|s| rows.contains(&s)) { names.push(call(pe, at, to, With::Name, MEMBERS)?) } }
        }
        if names.is_empty() { bail!("{WHAT}: member rows not found") }
        // Some code has a list with more icons than the rest; what most agree on is the client's.
        let lists = pe.icon_names()?;
        let list = lists.iter().max_by_key(|a| lists.iter().filter(|b| a == b).count()).context("icons next to names: no list of icons")?;
        self.numbers = list.iter().enumerate().map(|(i, n)| (n.clone(), i as u16)).collect();
        self.push = Some((push, pe.bytes(push, 8).context("code")?.into()));
        self.calls.extend(names);
        Ok(())
    }

    pub const LEN: usize = LEN;
    pub const CODE: usize = CODE;
    pub fn changes(&self) -> usize { self.calls.len() + self.push.is_some() as usize }
    /// The bytes to write at `at`, and the patches, for a Discord loaded at `base`.
    pub fn place(&self, base: usize, at: usize) -> Result<(Vec<u8>, Vec<Patch>)> {
        let mut b = code().to_vec();
        let rel = |to: usize, from: usize| -> Result<[u8; 4]> { Ok(i32::try_from(to as i64 - from as i64)?.to_le_bytes()) };
        let entry = |p: *const u8| at + addr(p) - addr(&raw const cute_cave);
        let patch = |rva: usize, old: &[u8], op: u8, to: usize| -> Result<Patch> {
            let mut new = vec![op];
            new.extend(rel(to, base + rva + 5)?);
            new.resize(old.len(), 0x90);
            Ok(Patch { what: WHAT.into(), rva, old: old.into(), new })
        };
        let (mut p, mut data) = (vec![], self.values.clone());
        data.extend(self.functions.iter().map(|(o, f)| (*o, (base + f) as u64)));
        if let Some((push, start)) = &self.push {
            // Its first bytes, then on to the rest of it.
            b.resize(b.len().next_multiple_of(16), 0xcc);
            data.push((0, (at + b.len()) as u64));
            b.extend(start);
            b.push(0xe9);
            let next = at + b.len() + 4;
            b.extend(rel(base + push + start.len(), next)?);
            p.push(patch(*push, start, 0xe9, entry(&raw const cute_cave_push))?);
        }
        for c in &self.calls {
            b.resize(b.len().next_multiple_of(16), 0xcc);
            let s = at + b.len();
            let with = match c.with { With::Name => &raw const cute_cave_name, With::Row => &raw const cute_cave_row, With::EndOfRow => &raw const cute_cave_end_of_row,
                With::TextRow => &raw const cute_cave_text_row, With::TextLine => &raw const cute_cave_text_line };
            // lea r11, [to]; mov r10d, place; jmp with
            b.extend([0x4c, 0x8d, 0x1d]); b.extend(rel(base + c.to, s + 7)?);
            b.extend([0x41, 0xba, c.place, 0, 0, 0, 0xe9]); b.extend(rel(entry(with), s + 18)?);
            p.push(patch(c.at, &c.old, 0xe8, s)?);
        }
        if b.len() > CODE { bail!("{WHAT}: too much code") }
        b.resize(LEN, 0);
        // Where our things are "in the source code", their name, and the colour of the dots.
        const NAME: &[u8; 15] = b"cutecord-typing";
        data.extend([(0xa0, (at + CODE + 0xc0) as u64), (0xa8, NAME.len() as u64), (0xb0, 1 | 1 << 32)]);
        for (o, v) in data { b[CODE + o..][..8].copy_from_slice(&v.to_le_bytes()) }
        b[CODE + 0xc0..][..NAME.len()].copy_from_slice(NAME);
        for (i, v) in [0f32, 0., 0.65, 1.].iter().enumerate() { b[CODE + 0x90 + i * 4..][..4].copy_from_slice(&v.to_le_bytes()) }
        Ok((b, p))
    }
}

/// The table in Discord's memory.
pub struct Table { process: *mut c_void, base: usize, at: usize, numbers: HashMap<String, u16>, rows: HashMap<u64, usize>, used: Vec<u64>, plugins: Vec<bool> }
unsafe impl Send for Table {}
impl Table {
    pub fn new(process: *mut c_void, at: usize, c: &Cave) -> Self { Self { process, base: at, at: at + TABLE, numbers: c.numbers.clone(), rows: HashMap::new(), used: vec![0; ROWS], plugins: vec![] } }
    /// Where an id's row is or will be: close to where its hash points, so that the code finds it.
    fn row(&mut self, id: u64) -> Option<usize> {
        if let Some(r) = self.rows.get(&id) { return Some(*r) }
        let h = (id.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 50) as usize;
        let r = (0..32).map(|i| (h + i) % ROWS).find(|r| self.used[*r] == 0)?;
        self.used[r] = id;
        self.rows.insert(id, r);
        Some(r)
    }
    fn write(&self, at: usize, b: &[u8]) { unsafe { windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory(self.process, at as _, b.as_ptr() as _, b.len(), std::ptr::null_mut()); } }
    /// The channels that get typing dots.
    pub fn typing(&self, ids: &[u64]) {
        let ids = &ids[..ids.len().min(MOST)];
        self.write(self.base + TYPING, &std::iter::once(ids.len() as u64).chain(ids.iter().copied()).flat_map(u64::to_le_bytes).collect::<Vec<_>>());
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
        self.write(self.at + r * ROW, &b);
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
        let mut c = Cave::default();
        c.tools(&pe).unwrap();
        c.names(&pe).unwrap();
        c.text_rows(&pe).unwrap();
        c.dots(&pe).unwrap();
        println!("{:x?} {:x?}", c.functions, c.values);
        let (b, p) = c.place(pe.base, pe.base + 0x3000_0000).unwrap();
        if let Some(o) = std::env::var_os("CUTECORD_TEST_OUT") { std::fs::write(o, &b[..TABLE]).unwrap(); for x in &p { println!("{:x} {:02x?} -> {:02x?}", x.rva, x.old, x.new) } }
    }
}
