//! MessageLogger: pictures, emoji and stickers in deleted messages are grey until you point at them, like Vencord's.
//!
//! Discord makes what's in a message first and draws it later. When it has made a deleted one, our code puts itself
//! in front of the function that draws it, so that it's known while that runs. Every picture drawn then gets the
//! grey look that Discord's own pictures can have, unless the mouse is on it. Round ones are faces, and stay as they are.
use crate::{logged, scan::{Patch, Pe}, sidebar::Extension};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::collections::HashMap;

/// The same ids in shared memory as in logged.rs, and before them its look: nothing is grey while that's 0.
/// Then how many deleted messages are being drawn inside each other (0x10), what draws one (0x40), and a copy of the
/// table with the functions of what's in a message (0x80).
pub const ROOM: usize = logged::ROOM;

// The slots: the shared memory, two functions of Discord's, then where the row is in what the first gets, where the id
// is in the row, and where the mouse is in the window.
core::arch::global_asm!(r#"
.globl cc_grey_made
.globl cc_grey_drawn
.globl cc_grey_picture
.globl cc_grey_slots
.globl cc_grey_end
// (out, .., parts of a message): out is where it is, what it is, and the table.
.p2align 4
cc_grey_made:
    push rbx
    push rsi
    sub rsp, 0x28
    mov rsi, rcx
    mov rax, [rip+cc_grey_slots+24]
    mov rbx, [r8+rax]
    mov rax, [rip+cc_grey_slots+32]
    mov rbx, [rbx+rax]
    call [rip+cc_grey_slots+8]
    test rbx, rbx
    je 4f
    mov r9, [rip+cc_grey_slots]
    movabs rdx, 0x9E3779B97F4A7C15
    imul rdx, rbx
    shr rdx, 50
    mov r8d, 64
1:  mov r10, [r9+rdx*8+0x1000]
    test r10, r10
    je 4f
    cmp r10, rbx
    je 2f
    inc edx
    and edx, 0x3fff
    dec r8d
    jne 1b
    jmp 4f
2:  mov r8, [rsi+16]
    lea r11, [r9+0x80]
    cmp r8, r11
    je 4f
    mov rdx, [r8+0x30]
    mov [r9+0x40], rdx
    mov ecx, 7
3:  mov rdx, [r8+rcx*8]
    mov [r11+rcx*8], rdx
    dec ecx
    jns 3b
    lea rdx, [rip+cc_grey_drawn]
    mov [r11+0x30], rdx
    mov [rsi+16], r11
4:  add rsp, 0x28
    pop rsi
    pop rbx
    ret
.p2align 4
cc_grey_drawn:
    push rbx
    sub rsp, 0x20
    mov rbx, [rip+cc_grey_slots]
    cmp qword ptr [rbx], 0
    je 5f
    inc qword ptr [rbx+16]
    call [rbx+0x40]
    dec qword ptr [rbx+16]
    jmp 6f
5:  call [rbx+0x40]
6:  add rsp, 0x20
    pop rbx
    ret
// (window, where it may be, where it is, its corners, picture, which of its pictures, grey)
.p2align 4
cc_grey_picture:
    mov rax, [rip+cc_grey_slots]
    cmp qword ptr [rax+16], 0
    je 9f
// Round: twice the corner is the width.
    movss xmm0, [r9]
    addss xmm0, xmm0
    comiss xmm0, [r8+8]
    jae 9f
    mov rax, [rip+cc_grey_slots+40]
    movss xmm4, [rcx+rax]
    movss xmm5, [rcx+rax+4]
    mov rax, rdx
7:  movss xmm0, [rax]
    comiss xmm4, xmm0
    jb 8f
    addss xmm0, [rax+8]
    comiss xmm4, xmm0
    jae 8f
    movss xmm0, [rax+4]
    comiss xmm5, xmm0
    jb 8f
    addss xmm0, [rax+12]
    comiss xmm5, xmm0
    jae 8f
    cmp rax, r8
    je 9f
    mov rax, r8
    jmp 7b
8:  mov byte ptr [rsp+0x38], 1
9:  jmp [rip+cc_grey_slots+16]
.p2align 3
cc_grey_slots: .fill 6, 8, 0
cc_grey_end:
"#);
extern "C" { fn cc_grey_made(); fn cc_grey_picture(); static cc_grey_slots: u8; static cc_grey_end: u8; }

/// The instructions, where the part for pictures starts and where the slots are.
fn code() -> (Vec<u8>, usize, usize) {
    unsafe {
        let a = cc_grey_made as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_grey_end)).to_vec(), at(cc_grey_picture as *const () as _), at(&raw const cc_grey_slots))
    }
}

pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "grey pictures";
    let number = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
    let to = |at: usize| -> Result<usize> { Ok((at + 4).wrapping_add(i32::from_le_bytes(pe.bytes(at, 4).context("code")?.try_into()?) as isize as usize)) };
    let body = |f: usize| -> Result<(usize, &[u8])> { let (a, z) = pe.function_range(f)?; Ok((a, pe.bytes(a, z - a).context("code")?)) };
    let patch = |call: usize| -> Result<Patch> { Ok(Patch { what: WHAT.into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("code")?.into(), new: vec![] }) };
    let one = |mut v: Vec<usize>, what: &str| -> Result<usize> { v.sort_unstable(); v.dedup(); let [x] = v[..] else { bail!("{WHAT}: found {} {what}", v.len()) }; Ok(x) };

    // What makes a message is called by a function that gives it its parts, and that by one that wraps what comes out.
    let row = logged::row(pe)?;
    let (gives, d) = body(one(pe.callers(pe.function_start(row.site)?)?, "ways to make a message")?)?;
    // mov rdx, [rbx + row]; mov r8, [rbx + row + 8]
    let c = Regex::new(r"(?s-u)\x48\x8b\x93(....)\x4c\x8b\x83(....)")?.captures(d).with_context(|| format!("{WHAT}: no row"))?;
    let part = number(&c[1]);
    if number(&c[2]) != part + 8 || part > 0x400 { bail!("{WHAT}: a different kind of parts") }
    let (made, d) = body(one(pe.callers(gives)?, "ways to give a message its parts")?)?;
    // mov r14, r8; .. mov rdx, r14: they come in r8 and are handed on as they are.
    if !d.windows(3).any(|w| w == [0x4d, 0x89, 0xc6]) || !d.windows(3).any(|w| w == [0x4c, 0x89, 0xf2]) { bail!("{WHAT}: a different way to give a message its parts") }
    let makers = pe.callers(made)?;
    if makers.is_empty() || makers.len() > 4 { bail!("{WHAT}: {} makers of messages", makers.len()) }
    // Each has the row in its rdx: mov [rdi + row], rdx
    for m in &makers { if memchr::memmem::find(body(*m)?.1, &[&[0x48, 0x89, 0x97][..], &c[1]].concat()).is_none() { bail!("{WHAT}: a different maker of messages") } }

    // What it's wrapped in: the last call but those for errors, and in there: lea rax, [table]; mov [rsi + 16], rax; mov [rsi + 24], 0
    let table = Regex::new(r"(?s-u)\x48\x8d\x05(....)\x48\x89\x46\x10\x48\xc7\x46\x18\x00\x00\x00\x00")?;
    let mut tables = vec![];
    // mov rcx, rsi; mov rdx, [rbp + ..]; call
    for m in Regex::new(r"(?s-u)\x48\x89\xf1\x48\x8b\x95....\xe8")?.find_iter(d) {
        let (w, d) = body(to(made + m.end())?)?;
        for c in Regex::new(r"(?s-u)\xe8")?.find_iter(d) {
            let Ok((f, d)) = to(w + c.end()).and_then(body) else { continue };
            for c in table.captures_iter(d) { tables.push(to(f + c.get(1).unwrap().start())?) }
        }
    }
    let table = one(tables, "kinds of messages")?;
    let q = |i: usize| pe.u64_at(table + i * 8).unwrap_or(0);
    // How to drop it, its size and alignment, then five functions, the fourth draws it.
    if q(1) > 0x1000 || q(2) != 8 { bail!("{WHAT}: a different kind of message") }
    for i in [0, 3, 4, 5, 6, 7] { if !pe.is_code(q(i).wrapping_sub(pe.base))? { bail!("{WHAT}: a different kind of message") } }
    // The parts of an element are drawn with it: mov rcx, [r14 + 8]; mov rax, [r14 + 16]; mov rax, [rax + 0x30]; mov rdx, rdi; mov r8, rbx; call
    let divs = pe.users_of_file("elements\\div.rs")?;
    let mut draws = vec![];
    for at in pe.code_matches(&Regex::new(r"(?s-u)\x49\x8b\x4e\x08\x49\x8b\x46\x10\x48\x8b\x40\x30\x48\x89\xfa\x49\x89\xd8\xff\x15")?)? { let f = pe.function_start(at)?; if divs.contains(&f) { draws.push(f) } }
    if draws.is_empty() { bail!("{WHAT}: a different way to draw") }

    // Pictures in messages say whether they're grey: movzx ecx, [r10 + ..]; lea ..; mov [rsp + 0x30], cl; mov [rsp + 0x28], rax; mov [rsp + 0x20], r8;
    // lea rdx, ..; lea r8, ..; lea r9, ..; mov rcx, rsi; call
    let re = Regex::new(r"(?s-u)\x41\x0f\xb6\x8a....(?:.{0,12}?)\x88\x4c\x24\x30\x48\x89\x44\x24\x28\x4c\x89\x44\x24\x20.{8,24}?\x48\x89\xf1\xe8(....)")?;
    let (s, d) = pe.section(".text")?;
    let v: Vec<usize> = re.captures_iter(d).filter_map(|c| to(s.rva + c.get(1).unwrap().start()).ok()).collect();
    if v.len() < 2 { bail!("{WHAT}: found {} pictures", v.len()) }
    let picture = one(v, "ways to draw a picture")?;
    let (_, d) = body(picture)?;
    // Eight registers are kept, then sub rsp, room; lea rbp, [rsp + frame]: what's grey is behind where it was called from. Used as movzx eax or ecx.
    let c = Regex::new(r"(?s-u)\x55\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x53\x48\x81\xec(....)\x48\x8d\xac\x24(....)")?.captures(d).with_context(|| format!("{WHAT}: a different way to draw a picture"))?;
    let grey = ((number(&c[1]) - number(&c[2]) + 8 * 9 + 0x30) as u32).to_le_bytes();
    if ![0x85, 0x8d].iter().any(|r| memchr::memmem::find(d, &[&[0x0f, 0xb6, *r][..], &grey].concat()).is_some()) { bail!("{WHAT}: no grey pictures") }
    let pictures = pe.callers(picture)?;
    if pictures.len() < 5 || pictures.len() > 40 { bail!("{WHAT}: {} places that draw pictures", pictures.len()) }

    // Where the mouse is: the function for input notes it with each kind of its events: movq xmm0, [r11 + ..]; movq [rdi + mouse], xmm0
    let re = Regex::new(r"(?s-u)\xf3\x41\x0f\x7e\x43.\x66\x0f\xd6\x87(....)")?;
    let (s, d) = pe.section(".text")?;
    let mut n: HashMap<(usize, usize), usize> = HashMap::new();
    for c in re.captures_iter(d) { *n.entry((pe.function_start(s.rva + c.get(0).unwrap().start())?, number(&c[1]))).or_default() += 1 }
    let mouse = one(n.into_iter().filter(|(_, n)| *n >= 4).map(|((_, m), _)| m).collect(), "places for the mouse")?;

    let (mut code, second, slots) = code();
    for (i, n) in [part, row.id, mouse].into_iter().enumerate() { code[slots + 24 + i * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes()) }
    let mut calls = vec![];
    for m in makers { calls.push((patch(m)?, 0)) }
    for p in pictures { calls.push((patch(p)?, second)) }
    Ok(Extension::hooks(code, slots, vec![(slots + 8, made), (slots + 16, picture)], calls))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TABLE: [usize; 8] = [100, 0x68, 8, 103, 104, 105, 0, 107];
    static DRAWN: Mutex<Vec<(u64, u64, u64)>> = Mutex::new(vec![]);
    static ROOM_AT: Mutex<usize> = Mutex::new(0);
    // Stand-ins: what makes a message leaves its parts empty, and drawing it says whether it's known to be deleted.
    extern "win64" fn made(out: *mut u64, b: u8, parts: *mut u64) -> *mut u64 { unsafe { *parts.add(2) = 0; for (i, v) in [1, 2, *TABLE_AT.lock().unwrap() as u64, b as u64].into_iter().enumerate() { *out.add(i) = v } } out }
    extern "win64" fn draw(a: u64, window: u64, _: u64) { let deep = unsafe { std::ptr::read_volatile((*ROOM_AT.lock().unwrap() + 16) as *const u64) }; DRAWN.lock().unwrap().push((a, window, deep)) }
    extern "win64" fn picture(w: *const f32, a: *const f32, b: *const f32, c: *const f32, p: u64, n: u64, grey: u8) -> u64 { unsafe { assert_eq!((*w, *a, *b, *c.add(3)), (7., 10., 0., *c)) } p * 100 + n * 10 + grey as u64 }
    static TABLE_AT: Mutex<usize> = Mutex::new(0);

    #[test]
    fn pictures_in_deleted_messages_are_grey_until_pointed_at() {
        use windows_sys::Win32::System::Memory::*;
        let mut table = TABLE;
        table[6] = draw as *const () as usize;
        *TABLE_AT.lock().unwrap() = table.as_ptr() as usize;
        let (mut c, second, slots) = code();
        let mut room = logged::tests::filled(&[100]);
        let at = room.as_mut_ptr();
        *ROOM_AT.lock().unwrap() = at as usize;
        for (i, v) in [at as usize, made as *const () as usize, picture as *const () as usize, 16, 8, 4].into_iter().enumerate() { c[slots + i * 8..][..8].copy_from_slice(&(v as u64).to_le_bytes()) }
        unsafe {
            let code = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(c.as_ptr(), code, c.len());
            let make: extern "win64" fn(*mut u64, u8, *mut u64) -> *mut u64 = std::mem::transmute(code);
            let new = |id: u64| {
                let (row, mut out) = ([9u64, id], [0u64; 4]);
                let mut parts = [0u64, 0, row.as_ptr() as u64];
                let p = out.as_mut_ptr();
                assert_eq!(make(p, 5, parts.as_mut_ptr()), p);
                std::ptr::read_volatile(p as *const [u64; 4])
            };
            // Others stay as they are, and a deleted one only gets another function to draw it.
            for id in [200, 0] { assert_eq!(new(id), [1, 2, table.as_ptr() as u64, 5]) }
            let out = new(100);
            assert_eq!((out[0], out[1], out[2], out[3]), (1, 2, at as u64 + 0x80, 5));
            assert_eq!(new(100), out);
            let mut both = [0, 0, [9u64, 100].as_ptr() as u64, 0];
            assert_eq!((logged::tests::kept(code, both.as_mut_ptr()), std::ptr::read_volatile(both.as_ptr().add(2))), (0, out[2]));
            let mine = std::ptr::read_volatile(out[2] as *const [usize; 8]);
            assert_eq!((&mine[..6], mine[7]), (&table[..6], 107));
            let drawn: extern "win64" fn(u64, u64, u64) = std::mem::transmute(mine[6]);
            // Only with a look for deleted messages.
            drawn(3, 4, 5);
            at.write_volatile(1);
            drawn(3, 4, 5);
            assert_eq!(logged::tests::kept(mine[6] as _, both.as_mut_ptr()), 0);
            DRAWN.lock().unwrap().pop();
            assert_eq!((std::mem::take(&mut *DRAWN.lock().unwrap()), at.add(2).read_volatile()), (vec![(3, 4, 0), (3, 4, 1)], 0));

            let show: extern "win64" fn(*const f32, *const f32, *const f32, *const f32, u64, u64, u8) -> u64 = std::mem::transmute(code.add(second));
            let look = |(x, y): (f32, f32), corner: f32, grey: u8| show([7., x, y].as_ptr(), [10f32, 10., 100., 50.].as_ptr(), [0f32, 10., 90., 60.].as_ptr(), [corner; 4].as_ptr(), 2, 3, grey);
            // Outside of deleted messages nothing changes.
            assert_eq!([look((0., 0.), 0., 0), look((0., 0.), 0., 1)], [230, 231]);
            at.add(2).write_volatile(1);
            // Both rectangles have to have the mouse in them.
            for (p, grey) in [((10., 10.), 0), ((89., 59.), 0), ((90., 20.), 1), ((9., 20.), 1), ((20., 9.), 1), ((20., 60.), 1), ((-5., -5.), 1)] { assert_eq!(look(p, 8., 0), 230 + grey, "{p:?}") }
            // One that was grey before stays that, and faces are left alone.
            assert_eq!((look((20., 20.), 0., 1), look((0., 0.), 45., 0), look((0., 0.), 40., 0)), (231, 230, 231));
            VirtualFree(code as _, 0, MEM_RELEASE);
        }
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let (b, p) = find(&pe).unwrap().place(pe.base, pe.base + 0x3000_0000).unwrap();
        println!("{:x?} {:x?}", b[code().2..].chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>(), p.iter().map(|p| p.rva).collect::<Vec<_>>());
        assert_eq!(p.len(), 16);
    }
}
