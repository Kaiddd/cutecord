//! CopyFileContents: a copy button on the preview of a text file, after the button that opens the whole file.
//!
//! Made like that button, with the same functions of Discord's. A click on it is one of Discord's own message
//! actions with a mark of ours; it's caught before Discord sees it and told to cutecord, which copies the file and
//! then has the button show a check mark for two seconds.
use crate::{launch, proxy::App, scan::{Patch, Pe}, sidebar::Extension, state::*, tools};
use anyhow::{bail, Context, Result};
use std::{sync::{atomic::Ordering, Arc}, time::Duration};

/// Shared memory: the thread to tell, then the message and file that were just copied.
pub const ROOM: usize = 0x1000;
/// The thread message a click sends, with the message and the file.
pub const CLICK: u32 = 0x8000 + 62;

// The first replaces the call that adds the "whole file" button (rcx: where to, rdx: three pointers, to whether
// there's one, whether it's invisible, and what it's made of; rbp: the caller's variables).
// The others replace the calls that deliver a message action (r8: the action; or r9: an Rc of it).
core::arch::global_asm!(r#"
.globl cc_copy
.globl cc_copy_view
.globl cc_copy_one
.globl cc_copy_two
.globl cc_copy_slots
.globl cc_copy_end
.p2align 4
cc_copy:
    push rbx
    push rsi
    push rdi
    push r12
    sub rsp, 0x308
    mov rsi, [rdx]
    movzx esi, byte ptr [rsi]
    mov rbx, [rdx+8]
    mov rdi, [rdx+0x10]
    call [rip+cc_copy_slots+80]
    cmp sil, 1
    jne 9f
    mov r12, rax
    call [rip+cc_copy_slots]
    mov rsi, rax
    mov cl, 0x10
    call [rip+cc_copy_slots+8]
    movaps xmm1, xmm0
    mov rcx, rsi
    call [rip+cc_copy_slots+16]
    lea rdx, [rip+20f]
    mov r8d, 13
    mov rcx, rax
    call [rip+cc_copy_slots+24]
    mov rcx, rax
    call [rip+cc_copy_slots+32]
    cmp byte ptr [rbx], 1
    jne 2f
    mov rcx, rax
    call [rip+cc_copy_slots+40]
2:  mov rsi, rax
    mov rcx, [rdi+0x10]
    mov rcx, [rcx]
    mov [rsp+0x58], rcx
    mov rdx, [rdi+0x18]
    mov rdx, [rdx]
    mov [rsp+0x60], rdx
    xor ebx, ebx
    lea rax, [rip+22f]
    mov r8d, 18
    movzx r9d, word ptr [rip+cc_copy_slots+144]
    mov r10, [rip+cc_copy_slots+120]
    cmp [r10+8], rcx
    jne 3f
    cmp [r10+16], rdx
    jne 3f
    lea rax, [rip+23f]
    mov r8d, 7
    movzx r9d, word ptr [rip+cc_copy_slots+146]
3:  mov r10, [rip+cc_copy_slots+128]
    mov r10, [rbp+r10]
    cmp dword ptr [r10], 1
    jne 4f
    mov ebx, 1
    lea rax, [rip+24f]
    mov r8d, 22
    movzx r9d, word ptr [rip+cc_copy_slots+148]
4:  mov byte ptr [rsp+0x30], 0x18
    mov [rsp+0x38], rax
    mov [rsp+0x40], r8
    lea rax, [rsp+0x30]
    mov [rsp+0x20], rax
    lea rcx, [rsp+0xe0]
    lea rdx, [rip+21f]
    mov r8d, 9
    call [rip+cc_copy_slots+48]
    mov dword ptr [rsp+0xe0+0xf8], 0x41a00000
    mov rax, [rdi+8]
    mov rcx, [rip+cc_copy_slots+136]
    mov rax, [rax+rcx]
    mov dword ptr [rsp+0xe0+0xe8], 1
    mov [rsp+0xe0+0xec], rax
    mov byte ptr [rsp+0xe0+0x104], 0
    lea rcx, [rsp+0xe0]
    test ebx, ebx
    jne 5f
    mov rax, [rip+cc_copy_slots+152]
    mov [rsp+0x50], rax
    mov rax, [rip+25f]
    mov [rsp+0x68], rax
    mov [rsp+0x70], rax
    xorps xmm0, xmm0
    movups [rsp+0x78], xmm0
    movups [rsp+0x88], xmm0
    movups [rsp+0x98], xmm0
    movups [rsp+0xa8], xmm0
    movups [rsp+0xb8], xmm0
    movups [rsp+0xc8], xmm0
    mov rdx, rcx
    lea rcx, [rsp+0x1f0]
    lea r8, [rsp+0x50]
    call [rip+cc_copy_slots+56]
    lea rcx, [rsp+0x1f0]
5:  call [rip+cc_copy_slots+64]
    mov rcx, rsi
    mov rdx, rax
    call [rip+cc_copy_slots+72]
    mov rcx, r12
    mov rdx, rax
    call [rip+cc_copy_slots+72]
9:  add rsp, 0x308
    pop r12
    pop rdi
    pop rsi
    pop rbx
    ret
20: .ascii "text-copy-box"
21: .ascii "text-copy"
22: .ascii "Copy File Contents"
23: .ascii "Copied!"
24: .ascii "File too large to copy"
.p2align 3
25: .ascii "cutecopy"
.p2align 4
cc_copy_view:
    mov r10, r8
    mov rax, [rip+cc_copy_slots+88]
    jmp 6f
.p2align 4
cc_copy_one:
    mov r10, [r9]
    add r10, 0x10
    mov rax, [rip+cc_copy_slots+96]
    jmp 6f
.p2align 4
cc_copy_two:
    mov r10, [r9]
    add r10, 0x10
    mov rax, [rip+cc_copy_slots+104]
6:  mov r11, [rip+cc_copy_slots+152]
    cmp [r10], r11
    jne 7f
    mov r11, [rip+25b]
    cmp [r10+0x18], r11
    jne 7f
    cmp [r10+0x20], r11
    jne 7f
    sub rsp, 0x28
    mov rax, [rip+cc_copy_slots+120]
    mov ecx, [rax]
    mov edx, 0x803e
    mov r8, [r10+8]
    mov r9, [r10+0x10]
    mov rax, [rip+cc_copy_slots+112]
    call [rax]
    xor eax, eax
    add rsp, 0x28
    ret
7:  jmp rax
.p2align 3
cc_copy_slots: .fill 20, 8, 0
cc_copy_end:
"#);
extern "C" { fn cc_copy(); fn cc_copy_view(); fn cc_copy_one(); fn cc_copy_two(); static cc_copy_slots: u8; static cc_copy_end: u8; }

/// What the instructions read, in this order: functions (box, size, set size, id, flex, invisible, button, action,
/// finish, add, "whole file" button, the three deliveries), where the address of PostThreadMessageW is, the shared
/// memory, and numbers (where the caller keeps what's in the preview, where the colour is, the icons, the action).
struct Slots { functions: [usize; 15], numbers: [usize; 4] }

fn at(p: *const u8) -> usize { p as usize - cc_copy as *const () as usize }
/// Where the second, third and fourth part start.
fn parts() -> [usize; 3] { [cc_copy_view as *const () as _, cc_copy_one as *const () as _, cc_copy_two as *const () as _].map(at) }

impl Slots {
    fn fill(&self, calls: Vec<(Patch, usize)>) -> Extension {
        let (n, slots) = (at(&raw const cc_copy_end), at(&raw const cc_copy_slots));
        let mut code = unsafe { std::slice::from_raw_parts(cc_copy as *const () as *const u8, n) }.to_vec();
        for (i, n) in self.numbers.iter().enumerate() { code[slots + 128 + i * 8..][..8].copy_from_slice(&n.to_le_bytes()) }
        Extension::hooks(code, slots + 120, self.functions.iter().enumerate().map(|(i, f)| (slots + i * 8, *f)).collect(), calls)
    }
}

fn int(b: &[u8]) -> usize { i32::from_le_bytes(b.try_into().unwrap()) as isize as usize }
fn regex(s: &str) -> Result<regex::bytes::Regex> { Ok(regex::bytes::RegexBuilder::new(&format!("(?s-u){s}")).size_limit(1 << 24).build()?) }
fn code(pe: &Pe, f: usize) -> Result<(usize, &[u8])> { let (a, z) = pe.function_range(f)?; Ok((a, pe.bytes(a, z - a).context("file previews: no code")?)) }

/// The functions the "whole file" button is made with, the call that adds it, and those that deliver a click.
pub fn find(pe: &Pe) -> Result<Extension> {
    let [whole] = pe.users_of(b"text-whole-box")?[..] else { bail!("file previews: no button for the whole file") };
    let (a, d) = code(pe, whole)?;
    let c = regex(concat!(r"^.{30,60}?\x48\x8b\x0a\x80\x39\x01\x0f\x85....\x48\x8b\x7a\x08\x48\x8b\x5a\x10.{14}\xe8(....)\x90\x48\x89\xc6",
        r".{14}\xb1\x10\xe8(....)\x90.{7}\x48\x89\xf1\x0f\x28\xc8\xe8(....)\x90.{7}\x48\x8d\x15....\x41\xb8\x0e\x00\x00\x00\x48\x89\xc1\xe8(....)",
        r"\x90.{7}\x48\x89\xc1\xe8(....)\x90\x80\x3f\x01\x75\x10.{7}\x48\x89\xc1\xe8(....)\x90",
        r".{40,100}?\x48\x89\x54\x24\x20\x48\x8d\x15....\x41\xb8\x05\x00\x00\x00\x66\x41\xb9(..)\xe8(....)\x90\x48\x8d\xb5....\xc7\x86\xf8\x00\x00\x00\x00\x00\xa0\x41",
        r".{50,70}?\x48\x8b\x43\x08\x48\x8b\x80(....)\xc7\x87\xe8\x00\x00\x00\x01\x00\x00\x00\x48\x89\x87\xec\x00\x00\x00\xc6\x87\x04\x01\x00\x00\x00",
        r"\x48\x8b\x43\x10\x48\x8b\x4b\x18\x48\x8b\x38\x4c\x8b\x31",
        r".{600,800}?\x49\x89\x78\x50\x4d\x89\x70\x58.{8,30}?\x48\x8d\x55\xb0\xe8(....)\x90.{14}\x41\xb8\x08\x01\x00\x00\x48\x89\xf1\xe8....",
        r".{7}\x48\x89\xf1\xe8(....)\x90.{14}\x48\x89\xc2\xe8(....)\x90.{14}\x48\x89\xc2\xe8(....)\x90"))?.captures(d).context("file previews: another button")?;
    let to = |i: usize| { let m = c.get(i).unwrap(); (a + m.end()).wrapping_add(int(m.as_bytes())) };
    if to(12) != to(13) { bail!("file previews: another button") }
    let icons = pe.icon_names()?;
    let low = u16::from_le_bytes(c[7].try_into().unwrap()) as usize;
    let list = icons.iter().find(|l| l.get(low).is_some_and(|n| n == "Maximize")).context("file previews: no icons")?;
    let icon = |n: &str| list.iter().position(|x| x == n).context("file previews: no icon");
    let icons = icon("Copy")? | icon("CheckmarkLarge")? << 16 | icon("Deny")? << 32;

    // Its caller: mov rcx, [rbp+n]; cmp qword [rcx], -1; setne cl; and r14b, cl; ..; mov rcx, rax; call
    let [call] = pe.callers(whole)?[..] else { bail!("file previews: several places") };
    let (from, d) = code(pe, call)?;
    let shown = regex(r"\x48\x8b\x8d(....)\x48\x83\x39\xff\x0f\x95\xc1\x41\x20\xce\x44\x88\xb5.{20,80}\x48\x89\xc1\xe8$")?.captures(&d[..call + 1 - from]).context("file previews: another place")?;
    let patch = |call: usize| Ok::<_, anyhow::Error>(Patch { what: "file previews".into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("file previews: no call")?.into(), new: vec![] });

    // The button's action is copied into memory of its size: 88h bytes, with a function that drops it first.
    let (a, d) = code(pe, to(10))?;
    let c2 = regex(r"\x41\xb8\x88\x00\x00\x00.*\xba\x08\x00\x00\x00.*\x48\x8d\x15(....)\x48\x89\xf9.*\x48\x89\x82\xc8\x00\x00\x00")?.captures(d).context("file previews: another action")?;
    let m = c2.get(1).unwrap();
    let table = (a + m.end()).wrapping_add(int(m.as_bytes()));
    if pe.u64_at(table + 8) != Some(0x88) || pe.u64_at(table + 16) != Some(8) { bail!("file previews: another action") }
    let drop = pe.u64_at(table).and_then(|f| pe.bytes(f.checked_sub(pe.base)?, 24)).context("file previews: another action")?;

    // Who takes an action for a message: they all check its type with the same function.
    let [cast] = pe.users_of(b"discord_desktop_app_api::ui::message_row::MessagesMsg")?[..] else { bail!("file previews: no message actions") };
    let view = regex(r"\x48\x89\xd1\xe8(....).{5,9}\x48\x89\xc2\xe8(....).{20,50}?\xe8(....)\x90?(?:\x49\x89\x06|\x48\x89\x45.)\x48\x85\xc0")?;
    let pass = regex(r"^\x55\x48\x83\xec\x40\x48\x8d\x6c\x24\x40.{8}\x4d\x89\xc2\x48\x89\xd0\x48\x8b\x11\x48\x8b\x49\x08\x4c\x8d\x45\xe0\x48\x89\x55\xf0\x49\x89\x10\x49\x89\x48\x08\x4c\x89\xd1\x4c\x89\xca\x49\x89\xc1\xe8(....)\x90\x48\x8b\x45\xf0\x48\xff\x08")?;
    let (mut views, mut passes) = (vec![], vec![]);
    for u in pe.callers(cast)? {
        let (a, d) = code(pe, u)?;
        if let Some(c) = view.captures(d) {
            let to = |i: usize| { let m = c.get(i).unwrap(); (a + m.end()).wrapping_add(int(m.as_bytes())) };
            if to(1) == cast { views.push((a + c.get(3).unwrap().start() - 1, to(2), to(3))) }
        }
        for u in pe.callers(a)? {
            let (b, d) = code(pe, u)?;
            if pass.captures(d).is_some_and(|c| b + c.get(1).unwrap().start() == u + 1) { passes.push((u, a)) }
        }
    }
    let ([(v1, copy, view), (v2, copy2, view2)], [(p1, f1), (p2, f2)]) = (&views[..], &passes[..]) else { bail!("file previews: {} and {} places take clicks", views.len(), passes.len()) };
    if copy != copy2 || view != view2 { bail!("file previews: clicks are taken differently") }
    // The first kind of action is four plain numbers: nothing to share when it's copied, nothing to drop.
    let c3 = regex(r"^.{15}\x48\x8b\x02\x48\x2d(....)\xba....\x48\x0f\x43\xd0\x48\x89\xcb\x48\x8d\x05(....)\x48\x63\x0c\x90\x48\x01\xc1\xff\xe1(\x0f\x10\x46\x08\x0f\x10\x4e\x18\x0f\x11\x4b\x18\x0f\x11\x43\x08\x48\xc7\x03(....))")?;
    let (a, d) = code(pe, *copy)?;
    let c3 = c3.captures(d).context("file previews: another kind of action")?;
    let table = (a + c3.get(2).unwrap().end()).wrapping_add(int(&c3[2]));
    let first = table.wrapping_add(int(pe.bytes(table, 4).context("file previews: no actions")?));
    if first != a + c3.get(3).unwrap().start() || c3[1] != c3[4] || drop[..6] != *b"\x48\x8b\x11\x48\x81\xea" || drop[6..10] != c3[1] { bail!("file previews: another kind of action") }

    let post = pe.import("PostThreadMessageW").context("file previews: no way to tell")?;
    let [_, one, two] = parts();
    let functions = [to(1), to(2), to(3), to(4), to(5), to(6), to(8), to(10), to(11), to(12), whole, *view, *f1, *f2, post];
    let calls = vec![(patch(call)?, 0), (patch(*v1)?, parts()[0]), (patch(*v2)?, parts()[0]), (patch(*p1)?, one), (patch(*p2)?, two)];
    Ok(Slots { functions, numbers: [int(&shown[1]), int(&c[9]), icons, int(&c3[1])] }.fill(calls))
}

/// Where the shared memory is (0: there's no button), and what was copied last.
#[derive(Default)]
pub struct Copied { pub at: usize, last: [u64; 2] }
impl Copied { pub fn new(at: usize) -> Self { Self { at, last: [0; 2] } } }

/// The file a button belongs to: by its id, or its place in the message.
fn file(m: &serde_json::Value, a: u64) -> Option<&serde_json::Value> {
    let inside = m.list("message_snapshots").iter().flat_map(|s| s["message"].list("attachments"));
    let all: Vec<_> = m.list("attachments").iter().chain(inside).collect();
    all.iter().find(|x| x.s("id").and_then(|i| i.parse().ok()) == Some(a)).or(all.get(usize::try_from(a).ok()?)).copied()
}

/// The button was pressed, on the thread of the page.
pub fn pressed(app: &Arc<App>, [message, a]: [u64; 2]) {
    if app.copied.lock().unwrap().last == [message, a] { return }
    let app = app.clone();
    app.rt.clone().spawn(async move {
        let m = app.st().messages.get(&message.to_string()).map(|c| c.msg.clone());
        let r = match m.as_ref().and_then(|m| file(m, a)) { Some(f) => tools::copy_attachment(&app, f).await, None => Err("This message isn't loaded anymore".into()) };
        let done = r.is_ok();
        crate::pop::send(&app, tools::told(r));
        if !done { return }
        let channel = m.as_ref().and_then(|m| m.s("channel_id")).unwrap_or_default();
        show(&app, [message, a], channel);
        tokio::time::sleep(Duration::from_secs(2)).await;
        // Something else may have been copied since.
        if app.copied.lock().unwrap().last == [message, a] { show(&app, [0; 2], channel) }
        else { app.redraw(channel, &message.to_string()) }
    });

    fn show(app: &App, what: [u64; 2], channel: &str) {
        let mut c = app.copied.lock().unwrap();
        let message = if what[0] == 0 { c.last[0] } else { what[0] };
        c.last = what;
        launch::poke(app.pid.load(Ordering::Relaxed), c.at + 8, &what.map(u64::to_le_bytes).concat());
        drop(c);
        app.redraw(channel, &message.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::System::Memory::*;
    // Like in reacted.rs: the stand-ins destroy every register they may.
    core::arch::global_asm!(r#"
    .macro cc_copy_as name
    .globl cc_copy_\name
    cc_copy_\name:
        lea rax, [rip+cc_copy_do_\name]
        jmp cc_reacted_trash
    .endm
    cc_copy_as div
    cc_copy_as set_size
    cc_copy_as id
    cc_copy_as flex
    cc_copy_as hide
    cc_copy_as button
    cc_copy_as action
    cc_copy_as finish
    cc_copy_as add
    cc_copy_as whole
    cc_copy_as passed
    cc_copy_as post
    "#);
    extern "C" {
        fn cc_reacted_test(f: usize, regs: *const u64, out: *mut u64);
        fn cc_copy_div(); fn cc_copy_set_size(); fn cc_copy_id(); fn cc_copy_flex(); fn cc_copy_hide(); fn cc_copy_button(); fn cc_copy_action(); fn cc_copy_finish(); fn cc_copy_add(); fn cc_copy_whole(); fn cc_copy_passed(); fn cc_copy_post();
    }
    static DID: Mutex<Vec<String>> = Mutex::new(vec![]);
    static ACTION: Mutex<[u64; 17]> = Mutex::new([0; 17]);
    fn did(s: String) { DID.lock().unwrap().push(s) }
    fn read<T: Copy>(p: usize) -> T { unsafe { (p as *const T).read_unaligned() } }
    fn text(p: usize, n: usize) -> String { unsafe { String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, n)).into() } }
    #[no_mangle] extern "C" fn cc_copy_do_div() -> usize { 100 }
    // The size is whatever the function before left in xmm0.
    #[no_mangle] extern "C" fn cc_copy_do_set_size(e: usize, n: f32) -> usize { assert_eq!((e, n.to_bits()), (100, 0xdeaddead)); e }
    #[no_mangle] extern "C" fn cc_copy_do_id(e: usize, p: usize, n: usize) -> usize { did(text(p, n)); e }
    #[no_mangle] extern "C" fn cc_copy_do_flex(e: usize) -> usize { e }
    #[no_mangle] extern "C" fn cc_copy_do_hide(e: usize) -> usize { did("hide".into()); e }
    #[no_mangle] extern "C" fn cc_copy_do_button(out: *mut u8, p: usize, n: usize, icon: u16, label: usize) -> usize {
        assert_eq!(read::<u8>(label), 0x18);
        did(format!("{} {icon} {}", text(p, n), text(read(label + 8), read(label + 16))));
        unsafe { out.write_bytes(0xaa, 0x108) }
        out as usize
    }
    #[no_mangle] extern "C" fn cc_copy_do_action(out: *mut u8, b: *const u8, a: usize) -> usize {
        *ACTION.lock().unwrap() = read(a);
        unsafe { out.copy_from_nonoverlapping(b, 0x108); (out.add(0xc8) as *mut u64).write_unaligned(1) }
        out as usize
    }
    #[no_mangle] extern "C" fn cc_copy_do_finish(b: usize) -> usize {
        assert_eq!((read::<f32>(b + 0xf8), read::<u32>(b + 0xe8), read::<u64>(b + 0xec), read::<u32>(b + 0x104)), (20., 1, 0xc0102, 0xaaaaaa00));
        did(format!("button, click {}", read::<u64>(b + 0xc8) == 1));
        7
    }
    #[no_mangle] extern "C" fn cc_copy_do_add(p: usize, c: usize) -> usize { did(format!("add {c} to {p}")); p }
    #[no_mangle] extern "C" fn cc_copy_do_whole(p: usize, a: usize) -> usize { did(format!("whole {a:x}")); p }
    #[no_mangle] extern "C" fn cc_copy_do_passed(a: usize, b: usize, c: usize, d: usize) -> usize { did(format!("passed {a} {b} {c:x} {d:x}")); 3 }
    #[no_mangle] extern "C" fn cc_copy_do_post(t: u32, m: u32, w: usize, l: usize) -> i32 { did(format!("tell {t}: {m:x} {w} {l}")); 1 }

    #[test]
    fn the_button_is_added_and_its_clicks_are_told() {
        let mut mem = [42u64, 0, 0];
        let shared = mem.as_mut_ptr();
        let post = [cc_copy_post as *const () as usize];
        let functions = [cc_copy_div as *const () as usize, cc_copy_flex as *const () as usize, cc_copy_set_size as *const () as usize, cc_copy_id as *const () as usize, cc_copy_flex as *const () as usize, cc_copy_hide as *const () as usize, cc_copy_button as *const () as usize, cc_copy_action as *const () as usize, cc_copy_finish as *const () as usize, cc_copy_add as *const () as usize, cc_copy_whole as *const () as usize,
            cc_copy_passed as *const () as usize, cc_copy_passed as *const () as usize, cc_copy_passed as *const () as usize, post.as_ptr() as usize];
        let mut x = Slots { functions, numbers: [8, 16, 1 | 2 << 16 | 3 << 32, 0x93] }.fill(vec![]);
        x.share(shared as usize);
        let theme = [0u64, 0, 0xc0102];
        let (message, a) = (1234u64, 5678u64);
        let made = [0, theme.as_ptr() as u64, &message as *const _ as u64, &a as *const _ as u64];
        let took = || std::mem::take(&mut *DID.lock().unwrap());
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), x.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            // Placed as if Discord were at 0; the calls to change aren't part of this.
            let b = x.place(0, 0).unwrap().0;
            p.copy_from(b.as_ptr(), b.len());
            // Every register but the volatile ones is afterwards what it was.
            let call = |f: usize, set: &[(usize, u64)]| {
                let mut regs: [u64; 17] = std::array::from_fn(|i| 0x1111 * (i as u64 + 1));
                for (i, v) in set { regs[*i] = *v }
                let mut out = regs;
                cc_reacted_test(p as usize + f, regs.as_ptr(), out.as_mut_ptr());
                assert_eq!(out[1..], regs[1..]);
                out[0]
            };
            let draw = |shown: u8, hidden: u8, tag: i64| {
                let args = [&shown as *const _ as u64, &hidden as *const _ as u64, made.as_ptr() as u64];
                let frame = [0, &tag as *const _ as u64];
                assert_eq!(call(0, &[(2, 9), (3, args.as_ptr() as u64), (6, frame.as_ptr() as u64)]), 9);
                let mut d = took();
                assert_eq!(d.remove(0), format!("whole {:x}", args.as_ptr() as usize));
                d
            };
            let end = |click: bool| [format!("button, click {click}"), "add 7 to 100".into(), "add 100 to 9".into()];
            let like = |l: &[&str], click| l.iter().map(|s| s.to_string()).chain(end(click)).collect::<Vec<_>>();
            assert!(draw(0, 0, 2).is_empty());
            assert_eq!(draw(1, 0, 2), like(&["text-copy-box", "text-copy 1 Copy File Contents"], true));
            assert_eq!(draw(1, 1, 0), like(&["text-copy-box", "hide", "text-copy 1 Copy File Contents"], true));
            assert_eq!(draw(1, 0, 1), like(&["text-copy-box", "text-copy 3 File too large to copy"], false));
            let ours = *ACTION.lock().unwrap();
            // Another file, then this one was copied.
            shared.add(1).write_volatile(message);
            assert_eq!(draw(1, 0, 2)[1], "text-copy 1 Copy File Contents");
            shared.add(2).write_volatile(a);
            assert_eq!(draw(1, 0, 2)[1], "text-copy 2 Copied!");

            // Its clicks are told, in all three ways they're delivered; everything else goes on to Discord.
            let (mut same_kind, mut other) = (ours, ours);
            (same_kind[4], other[0]) = (1, 0x7b);
            for (i, part) in parts().into_iter().enumerate() {
                for (m, told) in [(&ours, true), (&same_kind, false), (&other, false)] {
                    let mut rc = [0u64; 19];
                    rc[2..].copy_from_slice(m);
                    let held = [rc.as_ptr() as u64, 0];
                    let (r8, r9) = if i == 0 { (m.as_ptr() as u64, 5) } else { (5, held.as_ptr() as u64) };
                    let r = call(part, &[(2, 1), (3, 2), (7, r8), (8, r9)]);
                    assert_eq!((r, took()), if told { (0, vec![format!("tell 42: {CLICK:x} 1234 5678")]) } else { (3, vec![format!("passed 1 2 {r8:x} {r9:x}")]) });
                }
            }
        }
    }

    #[test]
    fn the_right_file_is_found() {
        let m = serde_json::json!({ "attachments": [{ "id": "7", "n": 0 }, { "id": "8", "n": 1 }], "message_snapshots": [{ "message": { "attachments": [{ "id": "9", "n": 2 }] } }] });
        for (a, n) in [(7, 0), (8, 1), (9, 2), (0, 0), (1, 1)] { assert_eq!(file(&m, a).unwrap()["n"], n) }
        assert!(file(&m, 1234).is_none());
    }
}
