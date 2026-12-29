//! CopyFileContents: the copy button in the window that shows a whole text file, before the buttons Discord has there.
//!
//! Made like those, with the same functions of Discord's. The text is in the window already: on a click it's put into
//! shared memory, and cutecord puts it on the clipboard. The button then shows a check mark for two seconds.
use crate::{
    app::App,
    copyfile, launch,
    pop::{self, Show},
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use std::{
    sync::{atomic::Ordering, Arc},
    time::Duration,
};

/// Shared memory: the thread to tell, where the text that was just copied is in Discord, its length, and from 20h on
/// the text. Discord loads 50000 bytes at most, which can get longer when they aren't UTF-8.
pub const ROOM: usize = 0x28000;
const LONGEST: usize = ROOM - 0x20;
/// The thread message a click sends, with the length.
pub const CLICK: u32 = 0x8000 + 58;

// The first replaces the call that adds the language button (rcx: where to, rdx: the button; rbp: the caller's
// variables). The second replaces the call that handles the window's actions (rcx: the window, rdx: the action, r8: the
// window's context). A window has its file at 100h: its text at 18h, the length at 20h, how much isn't loaded at 28h.
core::arch::global_asm!(r#"
.globl cc_whole
.globl cc_whole_click
.globl cc_whole_slots
.globl cc_whole_end
.p2align 4
cc_whole:
    push rbx
    push rsi
    push rdi
    sub rsp, 0x310
    mov rbx, rcx
    mov rsi, rdx
    mov rdi, [rip+cc_whole_slots+64]
    mov rdi, [rbp+rdi]
    mov rdi, [rdi+0x100]
    mov r10, [rip+cc_whole_slots+56]
    lea rax, [rip+22f]
    mov r8d, 18
    movzx r9d, word ptr [rip+cc_whole_slots+80]
    mov rcx, [r10+8]
    cmp rcx, [rdi+0x18]
    jne 2f
    lea rax, [rip+23f]
    mov r8d, 7
    movzx r9d, word ptr [rip+cc_whole_slots+82]
2:  xor ecx, ecx
    cmp [rdi+0x28], rcx
    jne 3f
    cmp qword ptr [rdi+0x20], {longest}
    jbe 4f
3:  mov ecx, 1
    lea rax, [rip+24f]
    mov r8d, 22
    movzx r9d, word ptr [rip+cc_whole_slots+84]
4:  mov edi, ecx
    mov byte ptr [rsp+0x30], 0x18
    mov [rsp+0x38], rax
    mov [rsp+0x40], r8
    lea rax, [rsp+0x30]
    mov [rsp+0x20], rax
    lea rcx, [rsp+0xe0]
    lea rdx, [rip+21f]
    mov r8d, 15
    call [rip+cc_whole_slots]
    mov dword ptr [rsp+0xe0+0xf8], 0x41a00000
    mov rcx, [rip+cc_whole_slots+72]
    mov rax, [rbp+rcx]
    mov dword ptr [rsp+0xe0+0xe8], 1
    mov [rsp+0xe0+0xec], rax
    mov byte ptr [rsp+0xe0+0x104], 0
    lea rcx, [rsp+0xe0]
    test edi, edi
    jne 5f
    mov rax, [rip+cc_whole_slots+88]
    mov [rsp+0x50], rax
    mov rax, [rip+25f]
    mov [rsp+0x58], rax
    mov [rsp+0x60], rax
    mov [rsp+0x68], rax
    xorps xmm0, xmm0
    movups [rsp+0x70], xmm0
    movups [rsp+0x80], xmm0
    movups [rsp+0x90], xmm0
    movups [rsp+0xa0], xmm0
    mov qword ptr [rsp+0xb0], 0
    mov rdx, rcx
    lea rcx, [rsp+0x1f0]
    lea r8, [rsp+0x50]
    call [rip+cc_whole_slots+8]
    lea rcx, [rsp+0x1f0]
5:  call [rip+cc_whole_slots+16]
    mov rcx, rbx
    mov rdx, rax
    call [rip+cc_whole_slots+24]
    mov rcx, rax
    mov rdx, rsi
    call [rip+cc_whole_slots+24]
    add rsp, 0x310
    pop rdi
    pop rsi
    pop rbx
    ret
21: .ascii "text-whole-copy"
22: .ascii "Copy File Contents"
23: .ascii "Copied!"
24: .ascii "File too large to copy"
.p2align 3
25: .ascii "cutecopy"
.p2align 4
cc_whole_click:
    mov rax, [rdx]
    cmp rax, [rip+cc_whole_slots+88]
    jne 9f
    mov rax, [rip+25b]
    cmp rax, [rdx+8]
    jne 9f
    cmp rax, [rdx+0x10]
    jne 9f
    cmp rax, [rdx+0x18]
    jne 9f
    push rsi
    push rdi
    sub rsp, 0x28
    mov rax, [rcx+0x100]
    mov rsi, [rax+0x18]
    mov rcx, [rax+0x20]
    mov r10, [rip+cc_whole_slots+56]
    cmp dword ptr [r10], 0
    je 8f
    cmp [r10+8], rsi
    je 8f
    cmp rcx, {longest}
    ja 8f
    cmp qword ptr [rax+0x28], 0
    jne 8f
    mov [rsp+0x20], r8
    mov [r10+0x10], rcx
    mov [r10+8], rsi
    mov r8, rcx
    lea rdi, [r10+0x20]
    rep movsb
    mov ecx, [r10]
    mov edx, 0x803a
    xor r9d, r9d
    mov rax, [rip+cc_whole_slots+48]
    call [rax]
    mov rax, [rsp+0x20]
    mov rcx, [rax]
    mov edx, [rax+8]
    mov r8d, [rax+0xc]
    call [rip+cc_whole_slots+40]
8:  add rsp, 0x28
    pop rdi
    pop rsi
    ret
9:  jmp [rip+cc_whole_slots+32]
.p2align 3
cc_whole_slots: .fill 12, 8, 0
cc_whole_end:
"#, longest = const LONGEST);
extern "C" {
    fn cc_whole();
    fn cc_whole_click();
    static cc_whole_slots: u8;
    static cc_whole_end: u8;
}

/// What the instructions read, in this order: functions (button, action, finish, add, the window's actions, draw again,
/// where the address of PostThreadMessageW is), the shared memory, and numbers (where the caller keeps the window and the
/// colour, the icons, the action).
struct Slots {
    functions: [usize; 7],
    numbers: [usize; 4],
}

fn at(p: *const u8) -> usize {
    p as usize - cc_whole as *const () as usize
}
impl Slots {
    fn fill(&self, calls: Vec<(Patch, usize)>) -> Extension {
        let (n, slots) = (at(&raw const cc_whole_end), at(&raw const cc_whole_slots));
        let mut code = unsafe { std::slice::from_raw_parts(cc_whole as *const () as *const u8, n) }.to_vec();
        for (i, n) in self.numbers.iter().enumerate() {
            code[slots + 64 + i * 8..][..8].copy_from_slice(&n.to_le_bytes())
        }
        Extension::hooks(code, slots + 56, self.functions.iter().enumerate().map(|(i, f)| (slots + i * 8, *f)).collect(), calls)
    }
}

fn int(b: &[u8]) -> usize {
    i32::from_le_bytes(b.try_into().unwrap()) as isize as usize
}
fn long(b: &[u8]) -> u64 {
    u64::from_le_bytes(b.try_into().unwrap())
}
fn regex(s: &str) -> Result<regex::bytes::Regex> {
    Ok(regex::bytes::RegexBuilder::new(&format!("(?s-u){s}")).size_limit(1 << 24).build()?)
}
fn code(pe: &Pe, f: usize) -> Result<(usize, &[u8])> {
    let (a, z) = pe.function_range(f)?;
    Ok((a, pe.bytes(a, z - a).context("whole files: no code")?))
}
/// Where the offset that is group `i` of a match in the code at `a` leads.
fn to(a: usize, c: &regex::bytes::Captures, i: usize) -> usize {
    let m = c.get(i).unwrap();
    (a + m.end()).wrapping_add(int(m.as_bytes()))
}

/// The functions the language button is made with, the call that adds it, and the one that takes the window's actions.
pub fn find(pe: &Pe) -> Result<Extension> {
    let another = |what: &str| format!("whole files: another {what}");
    let (like, icons) = copyfile::icons(pe)?;
    let users = pe.users_of(b"text-whole-language")?;
    // One draws the window (it has the button's name three times), one takes its actions.
    let draws = regex(concat!(
        r"\x4c\x89\x7c\x24\x20\x48\x8d\x8d....\x41\xb8\x13\x00\x00\x00\x66\x41\xb9..\xe8(....)\x90\x48\x8d\x9d....\xc7\x83\xf8\x00\x00\x00\x00\x00\xa0\x41",
        r".{50,90}?\x44\x8b\xa5(....)\x44\x8b\xad(....)\x41\xc7\x86\xe8\x00\x00\x00\x01\x00\x00\x00\x45\x89\xa6\xec\x00\x00\x00\x45\x89\xae\xf0\x00\x00\x00\x31\xc0\x41\x88\x86\x04\x01\x00\x00",
        r".{6}\x48\x8d\x8d....\x4c\x89\xf2\x4c\x8d\x85....\xe8(....)\x90.{7}\x41\xb8\x08\x01\x00\x00\x48\x89\xd9\xe8.{11}\x48\x89\xd9\xe8(....)\x90",
        r".{14}\x41\xb8\x13\x00\x00\x00\x48\x89\xc1\xe8....\x90.{14}\x41\xb8\x13\x00\x00\x00\x48\x89\xc1\xe8....\x90.{7}\x48\x89\xf9\x48\x89\xc2\xe8(....)\x90"
    ))?;
    let takes = regex(concat!(
        r"^.{50,80}?\x4c\x89\xc3\x49\x89\xce\x48\x8b\x02\x48\xb9(.{8})\x48\x39\xc8\x0f\x84....\x48\xb9(.{8})\x48\x39\xc8\x74.\x49\x89\xd1\x48\xb9(.{8})\x48\x39\xc8\x0f\x85",
        r".*?\x48\x8b\x0b\x8b\x53\x08\x44\x8b\x43\x0c\xe8(....)\xe9"
    ))?;
    let (mut window, mut taker) = (vec![], vec![]);
    for u in users {
        let (a, d) = code(pe, u)?;
        if let Some(c) = draws.captures(d) {
            window.push((a, d, c))
        } else if let Some(c) = takes.captures(d) {
            taker.push((a, c))
        }
    }
    let ([(a, d, c)], [(b, t)]) = (&window[..], &taker[..]) else { bail!("whole files: {} windows, {} take actions", window.len(), taker.len()) };
    let (a, b) = (*a, *b);
    if to(a, c, 1) != like {
        bail!(another("button"))
    }
    if int(&c[3]) != int(&c[2]) + 4 {
        bail!(another("colour"))
    }

    // The window is kept from the start: mov r12, rcx; ..; mov rcx, [r12+100h]; mov rdx, [rcx+28h] (what isn't loaded).
    // Later: mov rax, [rbp+n]; mov rax, [rax+100h]; mov rdx, [rax+18h]; mov r8, [rax+20h]
    if !regex(r"^.{30,60}?\x49\x89\xcc.*?\x49\x8b\x8c\x24\x00\x01\x00\x00\x48\x8b\x51\x28\x48\x85\xd2\x0f\x84")?.is_match(&d[..0x200.min(d.len())]) {
        bail!(another("window"))
    }
    let kept =
        regex(r"\x48\x8b\x85(....).{0,4}?\x48\x8b\x80\x00\x01\x00\x00\x48\x8b\x50\x18\x4c\x8b\x40\x20")?.captures(d).with_context(|| another("window"))?;
    if !d[..0x200].windows(7).any(|w| w[..3] == *b"\x4c\x89\xa5" && w[3..] == kept[1]) {
        bail!(another("window"))
    }

    // Its actions are any for messages, and three of its own with the numbers after those.
    let own = [long(&t[3]), long(&t[2]), long(&t[1])];
    let count = own[0] ^ 1 << 63;
    if count > 0x7d || own[1] != own[0] + 1 || own[2] != own[0] + 2 {
        bail!(another("kind of action"))
    }
    let (x, d) = code(pe, to(a, c, 4))?;
    let table = regex(r"\xb9\x0d\x00\x00\x00\xf3\x48\xa5.*\x48\x8d\x05(....)\x48\x89\x82\xd0\x00\x00\x00")?.captures(d).with_context(|| another("action"))?;
    let table = to(x, &table, 1);
    if pe.u64_at(table + 8) != Some(0x68) || pe.u64_at(table + 16) != Some(8) {
        bail!(another("action"))
    }

    // Copying one: a kind that is three plain numbers.
    let copies = regex(&format!(
        r"\x48\x89\xd6\x48\xb8\x00\x00\x00\x00\x00\x00\x00\x80\x48\x8b\x12\x48\x31\xc2\x48\x83\xfa\x{count:02x}\x41\xb8.\x00\x00\x00\x4c\x0f\x42\xc2\x48\x89\xcb\x48\x8d\x0d(....)\x4a\x63\x14\x81\x48\x01\xca\xff\xe2"
    ))?;
    let plain = regex(r"\x48\x8b\x46\x08\x48\x8b\x4e\x10\x48\x8b\x56\x18\x48\x89\x43\x08\x48\x89\x4b\x10\x48\x89\x53\x18\x48\xb8(.{8})\xe9")?;
    let hands = regex(&format!(
        r"\x48\x8b\x08\x48\xba{}\x48\x39\xd1\x74.\x48\xba{}\x48\x39\xd1\x74.\x48\xbf{}\x48\x39\xf9\x75.*\x48\x89\xc2\xe8(....).*\xb9\x0d\x00\x00\x00.{{0,8}}\xf3\x48\xa5",
        hex(&t[1]),
        hex(&t[2]),
        hex(&t[3])
    ))?;
    let mut kinds = vec![];
    for m in pe.code_matches(&copies)? {
        let (x, d) = code(pe, m)?;
        let (Some(c), Some(p)) = (copies.captures(d), plain.captures(d)) else { continue };
        let kind = long(&p[1]);
        let i = kind ^ 1 << 63;
        if i >= count || jump(pe, to(x, &c, 1), i as usize) != Some(x + p.get(0).unwrap().start()) {
            continue;
        }
        let handed = pe.callers(x)?.into_iter().any(|u| code(pe, u).is_ok_and(|(y, d)| hands.captures(d).is_some_and(|c| to(y, &c, 1) == x)));
        if handed {
            kinds.push(kind)
        }
    }
    let [kind] = kinds[..] else { bail!("whole files: {} plain actions", kinds.len()) };
    // And dropping one: nothing for that kind.
    let drop = pe.u64_at(table).and_then(|f| f.checked_sub(pe.base)).with_context(|| another("action"))?;
    let c2 = regex(r"^\x48\x8b\x01\x48\xba(.{8})\x48\x01\xc2\x48\x83\xfa\x02\x72.\x48\xba(.{8})\x48\x39\xd0\x0f\x85(....)")?
        .captures(pe.bytes(drop, 41).with_context(|| another("action"))?)
        .with_context(|| another("action"))?;
    if long(&c2[1]).wrapping_add(own[1]) != 0 || long(&c2[2]) != own[0] {
        bail!(another("action"))
    }
    let (x, d) = code(pe, to(drop, &c2, 3))?;
    let c2 = regex(&format!(r"^.{{18}}\x48\x89\xca\x48\xb9\x00\x00\x00\x00\x00\x00\x00\x80\x48\x33\x0a\x48\x83\xf9\x{count:02x}\xb8.\x00\x00\x00\x48\x0f\x42\xc1\x48\x8d\x48(.)\x48\x83\xf9(.)\x77.\x48\x8d\x05(....)\x48\x63\x0c\x88\x48\x01\xc1\xff\xe1"))?.captures(d).with_context(|| another("action"))?;
    let i = (kind ^ 1 << 63) as i64 + c2[1][0] as i8 as i64;
    let done = if (0..=c2[2][0] as i64).contains(&i) { jump(pe, to(x, &c2, 3), i as usize) } else { None };
    if done.and_then(|f| pe.bytes(f, 6)) != Some(b"\x48\x83\xc4\x30\x5d\xc3") {
        bail!(another("action"))
    }

    let [call] = pe.callers(b)?[..] else { bail!("whole files: actions are taken in several places") };
    let add = a + c.get(6).unwrap().start() - 1;
    let patch = |call: usize| {
        Ok::<_, anyhow::Error>(Patch {
            what: "whole files".into(),
            rva: call + 1,
            old: pe.bytes(call + 1, 4).context("whole files: no call")?.into(),
            new: vec![],
        })
    };
    let post = pe.import("PostThreadMessageW").context("whole files: no way to tell")?;
    let functions = [like, to(a, c, 4), to(a, c, 5), to(a, c, 6), b, to(b, t, 4), post];
    Ok(Slots { functions, numbers: [int(&kept[1]), int(&c[2]), icons, kind as usize] }
        .fill(vec![(patch(add)?, 0), (patch(call)?, at(cc_whole_click as *const () as _))]))
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!(r"\x{b:02x}")).collect()
}
fn jump(pe: &Pe, table: usize, i: usize) -> Option<usize> {
    Some(table.wrapping_add(int(pe.bytes(table + i * 4, 4)?)))
}

/// The button was pressed, on the thread of the page.
pub fn pressed(app: &Arc<App>, len: usize) {
    let (at, pid) = (app.whole.load(Ordering::Relaxed), app.pid.load(Ordering::Relaxed));
    if at == 0 || len > LONGEST {
        return;
    }
    let app = app.clone();
    app.rt.clone().spawn(async move {
        pop::send(
            &app,
            match launch::peek(pid, at + 0x20, len) {
                Some(b) => {
                    crate::win::copy(&String::from_utf8_lossy(&b));
                    Show::Toast("Copied to clipboard!".into())
                }
                None => Show::Sorry("Couldn't read the file".into()),
            },
        );
        tokio::time::sleep(Duration::from_secs(2)).await;
        launch::poke(pid, at + 8, &[0; 8]);
        // Drawing a message again draws the window again too.
        let last = {
            let st = app.st();
            st.open.clone().and_then(|ch| {
                let m = st.messages.iter().filter(|(_, c)| c.msg["channel_id"] == ch.as_str()).map(|(i, _)| i).max_by_key(|i| (i.len(), i.as_str())).cloned();
                Some((ch, m?))
            })
        };
        if let Some((ch, m)) = last {
            app.redraw(&ch, &m)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::System::Memory::*;
    // Like in reacted.rs: the stand-ins destroy every register they may.
    core::arch::global_asm!(
        r#"
    .macro cc_whole_as name
    .globl cc_whole_\name
    cc_whole_\name:
        lea rax, [rip+cc_whole_do_\name]
        jmp cc_reacted_trash
    .endm
    cc_whole_as button
    cc_whole_as action
    cc_whole_as finish
    cc_whole_as add
    cc_whole_as passed
    cc_whole_as again
    cc_whole_as post
    "#
    );
    extern "C" {
        fn cc_reacted_test(f: usize, regs: *const u64, out: *mut u64);
        fn cc_whole_button();
        fn cc_whole_action();
        fn cc_whole_finish();
        fn cc_whole_add();
        fn cc_whole_passed();
        fn cc_whole_again();
        fn cc_whole_post();
    }
    static DID: Mutex<Vec<String>> = Mutex::new(vec![]);
    static ACTION: Mutex<[u64; 13]> = Mutex::new([0; 13]);
    fn did(s: String) {
        DID.lock().unwrap().push(s)
    }
    fn read<T: Copy>(p: usize) -> T {
        unsafe { (p as *const T).read_unaligned() }
    }
    fn text(p: usize, n: usize) -> String {
        unsafe { String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, n)).into() }
    }
    #[no_mangle]
    extern "C" fn cc_whole_do_button(out: *mut u8, p: usize, n: usize, icon: u16, label: usize) -> usize {
        assert_eq!(read::<u8>(label), 0x18);
        did(format!("{} {icon} {}", text(p, n), text(read(label + 8), read(label + 16))));
        unsafe { out.write_bytes(0xaa, 0x108) }
        out as usize
    }
    #[no_mangle]
    extern "C" fn cc_whole_do_action(out: *mut u8, b: *const u8, a: usize) -> usize {
        *ACTION.lock().unwrap() = read(a);
        unsafe {
            out.copy_from_nonoverlapping(b, 0x108);
            (out.add(0xc8) as *mut u64).write_unaligned(1)
        }
        out as usize
    }
    #[no_mangle]
    extern "C" fn cc_whole_do_finish(b: usize) -> usize {
        assert_eq!((read::<f32>(b + 0xf8), read::<u32>(b + 0xe8), read::<u64>(b + 0xec), read::<u32>(b + 0x104)), (20., 1, 0xc0102, 0xaaaaaa00));
        did(format!("button, click {}", read::<u64>(b + 0xc8) == 1));
        7
    }
    #[no_mangle]
    extern "C" fn cc_whole_do_add(p: usize, c: usize) -> usize {
        did(format!("add {c} to {p}"));
        p + 1
    }
    #[no_mangle]
    extern "C" fn cc_whole_do_passed(a: usize, b: usize, c: usize) -> usize {
        did(format!("passed {a:x} {b:x} {c:x}"));
        3
    }
    #[no_mangle]
    extern "C" fn cc_whole_do_again(a: usize, b: u32, c: u32) {
        did(format!("draw {a} {b} {c}"))
    }
    #[no_mangle]
    extern "C" fn cc_whole_do_post(t: u32, m: u32, w: usize, l: usize) -> i32 {
        did(format!("tell {t}: {m:x} {w} {l}"));
        1
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let x = find(&Pe::open(std::path::Path::new(&p)).unwrap()).unwrap();
        assert_eq!(x.changes(), 2);
    }

    #[test]
    fn the_button_is_added_and_copies_the_text() {
        let mut mem = vec![0u64; ROOM / 8];
        let shared = mem.as_mut_ptr();
        let post = [cc_whole_post as *const () as usize];
        let functions = [
            cc_whole_button as *const () as usize,
            cc_whole_action as *const () as usize,
            cc_whole_finish as *const () as usize,
            cc_whole_add as *const () as usize,
            cc_whole_passed as *const () as usize,
            cc_whole_again as *const () as usize,
            post.as_ptr() as usize,
        ];
        let kind = 0x8000000000000025u64;
        let mut x = Slots { functions, numbers: [8, 16, 1 | 2 << 16 | 3 << 32, kind as usize] }.fill(vec![]);
        x.share(shared as usize);
        let took = || std::mem::take(&mut *DID.lock().unwrap());
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), x.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            // Placed as if Discord were at 0; the calls to change aren't part of this.
            let b = x.place(0, 0).unwrap().0;
            p.copy_from(b.as_ptr(), b.len());
            // Every register but the volatile ones is afterwards what it was.
            let call = |f: usize, set: &[(usize, u64)]| {
                let mut regs: [u64; 17] = std::array::from_fn(|i| 0x1111 * (i as u64 + 1));
                for (i, v) in set {
                    regs[*i] = *v
                }
                let mut out = regs;
                cc_reacted_test(p as usize + f, regs.as_ptr(), out.as_mut_ptr());
                assert_eq!(out[1..], regs[1..]);
                out[0]
            };
            let long = vec![b'x'; LONGEST + 1];
            // The file in a window: its counters, the text, and what isn't loaded.
            let file = |t: &[u8], left: u64| [1, 1, t.len() as u64, t.as_ptr() as u64, t.len() as u64, left];
            let window = |f: &[u64; 6]| {
                let mut w = [0x55u64; 80];
                w[32] = f.as_ptr() as u64;
                w
            };
            let draw = |f: &[u64; 6]| {
                let w = window(f);
                let frame = [0, w.as_ptr() as u64, 0xc0102];
                assert_eq!(call(0, &[(2, 100), (3, 9), (6, frame.as_ptr() as u64)]), 102);
                took()
            };
            let like = |name: &str, click| [format!("text-whole-copy {name}"), format!("button, click {click}"), "add 7 to 100".into(), "add 9 to 101".into()];
            let text = "fn main() { /* \u{1f980} */ }\n".as_bytes();
            let (ours, cut, big, full) = (file(text, 0), file(text, 1), file(&long, 0), file(&long[1..], 0));
            for f in [&cut, &big] {
                assert_eq!(draw(f), like("3 File too large to copy", false))
            }
            for f in [&full, &ours] {
                assert_eq!(draw(f), like("1 Copy File Contents", true))
            }

            let action = *ACTION.lock().unwrap();
            let cx = [77u64, 5 | 6 << 32];
            let click = |f: &[u64; 6], a: &[u64; 13]| {
                let w = window(f);
                let (w, a) = (w.as_ptr() as u64, a.as_ptr() as u64);
                let r = call(at(cc_whole_click as *const () as _), &[(2, w), (3, a), (7, cx.as_ptr() as u64)]);
                (r, took(), format!("passed {w:x} {a:x} {:x}", cx.as_ptr() as usize))
            };
            // Nobody to tell yet.
            assert!(click(&ours, &action).1.is_empty());
            shared.write_volatile(42);
            for f in [&cut, &big] {
                assert!(click(f, &action).1.is_empty())
            }
            assert_eq!(click(&ours, &action).1, [format!("tell 42: {CLICK:x} {} 0", text.len()), "draw 77 5 6".into()]);
            assert_eq!(std::slice::from_raw_parts(shared.add(4) as *const u8, text.len()), text);
            assert_eq!(draw(&ours), like("2 Copied!", true));
            assert_eq!(draw(&full), like("1 Copy File Contents", true));
            // Again while the check mark is there, then another file with as much as there's room for.
            assert!(click(&ours, &action).1.is_empty());
            assert_eq!(click(&full, &action).1[0], format!("tell 42: {CLICK:x} {LONGEST} 0"));
            assert_eq!((*mem.last().unwrap()).to_le_bytes(), *b"xxxxxxxx");
            // Everything else goes on to Discord.
            for i in 0..4 {
                let mut a = action;
                a[i] ^= 1;
                let (r, did, passed) = click(&ours, &a);
                assert_eq!((r, did), (3, vec![passed]))
            }
        }
    }
}
