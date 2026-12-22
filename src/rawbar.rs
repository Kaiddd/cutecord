//! ViewRaw: its button in the bar over a message, before Add Reaction, where Vencord puts it.
//!
//! Discord makes it like its own, with a kind of button that it doesn't have. What a click does is in clicks.rs.
use crate::{app::App, clicks, launch, pop, scan::{Patch, Pe}, settings::Settings, sidebar::Extension, state::*, tools::{self, Do, Target}};
use anyhow::{bail, Context, Result};
use std::sync::{atomic::Ordering, Arc};

/// Shared memory: the icon's number (0: Discord's own), then whether the mouse buttons are swapped, and whether it's hidden.
pub const ROOM: usize = 0x1000;

// Replaces the call that adds the reaction button (rcx: the bar, rdx: whether there's one, r8: what all buttons are made with).
core::arch::global_asm!(r#"
.globl cc_raw
.globl cc_raw_slots
.globl cc_raw_end
.p2align 4
cc_raw:
    mov r10, [rip+cc_raw_slots+32]
    cmp byte ptr [r10+3], 0
    jne 9f
    push rbx
    push rsi
    push rdi
    sub rsp, 0x60
    mov rbx, rcx
    mov rsi, rdx
    mov rdi, r8
    mov r10, [rip+cc_raw_slots+32]
    lea rax, [rip+11f]
    mov r8d, 46
    cmp byte ptr [r10+2], 0
    je 1f
    lea rax, [rip+12f]
1:  mov byte ptr [rsp+0x40], 0x18
    mov [rsp+0x48], rax
    mov [rsp+0x50], r8
    movzx r9d, word ptr [r10]
    test r9d, r9d
    jne 2f
    movzx r9d, word ptr [rip+cc_raw_slots+40]
2:  lea rax, [rsp+0x40]
    mov [rsp+0x20], rax
    mov qword ptr [rsp+0x28], 0x5c
    mov qword ptr [rsp+0x30], 0
    mov qword ptr [rsp+0x38], 1
    mov rcx, [rdi]
    lea rdx, [rip+13f]
    mov r8d, 8
    call [rip+cc_raw_slots]
    mov rcx, rax
    lea rdx, [rip+14f]
    mov r8d, 18
    call [rip+cc_raw_slots+8]
    mov rcx, rbx
    mov rdx, rax
    call [rip+cc_raw_slots+16]
    mov rcx, rax
    mov rdx, rsi
    mov r8, rdi
    add rsp, 0x60
    pop rdi
    pop rsi
    pop rbx
9:  jmp [rip+cc_raw_slots+24]
11: .ascii "View Raw (Left Click) / Copy Raw (Right Click)"
12: .ascii "Copy Raw (Left Click) / View Raw (Right Click)"
13: .ascii "view-raw"
14: .ascii "hover-bar-view-raw"
.p2align 3
cc_raw_slots: .fill 6, 8, 0
cc_raw_end:
"#);
extern "C" { fn cc_raw(); static cc_raw_slots: u8; static cc_raw_end: u8; }

fn at(p: *const u8) -> usize { p as usize - cc_raw as *const () as usize }
/// `functions`: button, id, add, the reaction button. `icon`: one of Discord's to use without ours.
fn fill(functions: [usize; 4], icon: usize, calls: Vec<(Patch, usize)>) -> Extension {
    let (n, slots) = (at(&raw const cc_raw_end), at(&raw const cc_raw_slots));
    let mut code = unsafe { std::slice::from_raw_parts(cc_raw as *const () as *const u8, n) }.to_vec();
    code[slots + 40..][..8].copy_from_slice(&icon.to_le_bytes());
    Extension::hooks(code, slots + 32, functions.iter().enumerate().map(|(i, f)| (slots + i * 8, *f)).collect(), calls)
}

/// The functions Discord makes these buttons with, and the call that adds the reaction button.
pub fn find(pe: &Pe) -> Result<Extension> {
    const WHAT: &str = "raw button";
    let int = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap()) as isize as usize;
    let bar = clicks::bar(pe)?;
    let [call] = pe.callers(bar.reply)?[..] else { bail!("{WHAT}: several bars") };
    let from = pe.function_range(call)?.0;
    let d = pe.bytes(from, call + 5 - from).context("raw button: no code")?;
    // The reaction, edit and reply buttons are added the same way, one after another.
    let one = r"\x8a\x4e.\x48\x8d\x55.\x88\x0a\xc6\x45.\x01\x4c\x8d\x45.\x48\x89\xc1\xe8(....)";
    let c = regex::bytes::Regex::new(&format!(r"(?s-u)\x48\x89\xc1\x48\x8b\x55.\xe8....\x90{one}\x90{one}\x90{one}$"))?.captures(d).context("raw button: another bar")?;
    let m = c.get(1).unwrap();
    let react = (from + m.end()).wrapping_add(int(m.as_bytes()));
    // It's the one with the reaction icon.
    let (a, z) = pe.function_range(react)?;
    let names = pe.icon_names()?;
    let c = regex::bytes::Regex::new(r"(?s-u)\x66\x41\xb9(..)\xe8")?.captures(pe.bytes(a, z - a).context("raw button: no code")?).context("raw button: another reaction button")?;
    let n = u16::from_le_bytes(c[1].try_into().unwrap()) as usize;
    let list = names.iter().find(|l| l.get(n).is_some_and(|n| n == "Reaction")).context("raw button: another reaction button")?;
    let icon = list.iter().position(|n| n == "AngleBrackets").context("raw button: no icon")?;
    let at = from + m.start();
    let patch = Patch { what: WHAT.into(), rva: at, old: m.as_bytes().into(), new: vec![] };
    Ok(fill([bar.button, bar.id, bar.add, react], icon, vec![(patch, 0)]))
}

/// The settings, and the icon if Discord has ours, for the shared memory at `at`.
pub fn tell(pid: u32, at: usize, icon: Option<u16>, s: &Settings) {
    if at == 0 { return }
    let [a, b] = icon.unwrap_or(0).to_le_bytes();
    launch::poke(pid, at, &[a, b, (s.raw_click == "Right") as u8, !s.raw_button as u8]);
}

/// The button was pressed, on the thread of the page.
pub fn pressed(app: &Arc<App>, message: u64, right: bool) {
    let id = message.to_string();
    let Some(m) = app.st().messages.get(&id).map(|c| c.msg.clone()) else { return pop::send(app, pop::Show::Sorry("This message isn't loaded anymore".into())) };
    if (app.s().raw_click == "Right") == right {
        return tools::start(app, Do::Raw, Target::Message { channel: m.s("channel_id").unwrap_or("").into(), id });
    }
    pop::send(app, match content(&m) {
        Some(t) => { crate::win::copy(t); pop::Show::Toast("Copied to clipboard!".into()) }
        None => pop::Show::Sorry("Can't copy empty message.".into()),
    });
}
/// The text of a message, or of the one it forwards.
fn content(m: &serde_json::Value) -> Option<&str> { m.list("message_snapshots").first().map_or(m, |s| &s["message"]).s("content").filter(|t| !t.is_empty()) }

/// Whether Discord has the button; without it there's an entry in the message's menu.
pub fn shown(app: &App) -> bool { app.raw_button.load(Ordering::Relaxed) != 0 }

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::System::Memory::*;
    core::arch::global_asm!(r#"
    .macro cc_raw_as name
    .globl cc_raw_\name
    cc_raw_\name:
        lea rax, [rip+cc_raw_do_\name]
        jmp cc_reacted_trash
    .endm
    cc_raw_as id
    cc_raw_as add
    cc_raw_as react
    // Has more arguments than the others.
    .globl cc_raw_button
    cc_raw_button: jmp cc_raw_do_button
    "#);
    extern "C" { fn cc_reacted_test(f: usize, regs: *const u64, out: *mut u64); fn cc_raw_button(); fn cc_raw_id(); fn cc_raw_add(); fn cc_raw_react(); }
    static DID: Mutex<Vec<String>> = Mutex::new(vec![]);
    fn did(s: String) { DID.lock().unwrap().push(s) }
    fn read<T: Copy>(p: usize) -> T { unsafe { (p as *const T).read_unaligned() } }
    fn text(p: usize, n: usize) -> String { unsafe { String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, n)).into() } }
    #[no_mangle] extern "C" fn cc_raw_do_button(ctx: usize, p: usize, n: usize, icon: u16, label: usize, kind: u8, a: u8, b: u8) -> usize {
        assert_eq!(read::<u8>(label), 0x18);
        did(format!("{ctx} {} {icon} {} {kind:x} {a} {b}", text(p, n), text(read(label + 8), read(label + 16))));
        7
    }
    #[no_mangle] extern "C" fn cc_raw_do_id(e: usize, p: usize, n: usize) -> usize { did(format!("{e} {}", text(p, n))); 8 }
    #[no_mangle] extern "C" fn cc_raw_do_add(p: usize, c: usize) -> usize { did(format!("add {c} to {p}")); 9 }
    #[no_mangle] extern "C" fn cc_raw_do_react(p: usize, a: usize, c: usize) -> usize { did(format!("react {p} {a} {}", read::<u64>(c))); 10 }

    #[test]
    fn the_button_is_before_the_reaction() {
        let mut room = [0u8; 16];
        let shared = room.as_mut_ptr();
        let mut x = fill([cc_raw_button as *const () as usize, cc_raw_id as *const () as usize, cc_raw_add as *const () as usize, cc_raw_react as *const () as usize], 7, vec![]);
        x.share(shared as usize);
        let ctx = 77u64;
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), x.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            let b = x.place(0, 0).unwrap().0;
            p.copy_from(b.as_ptr(), b.len());
            for (icon, swapped, seen, label) in [(0u16, 0, 7, "View Raw (Left Click) / Copy Raw (Right Click)"), (720, 1, 720, "Copy Raw (Left Click) / View Raw (Right Click)")] {
                (shared as *mut u16).write_volatile(icon);
                shared.add(2).write_volatile(swapped);
                let mut regs: [u64; 17] = std::array::from_fn(|i| 0x1111 * (i as u64 + 1));
                for (i, v) in [(2, 5), (3, 6), (7, &ctx as *const _ as u64)] { regs[i] = v }
                let mut out = regs;
                cc_reacted_test(p as usize, regs.as_ptr(), out.as_mut_ptr());
                assert_eq!((out[0], &out[1..]), (10, &regs[1..]));
                assert_eq!(std::mem::take(&mut *DID.lock().unwrap()), [format!("77 view-raw {seen} {label} 5c 0 1"), "7 hover-bar-view-raw".into(), "add 8 to 5".into(), "react 9 6 77".into()]);
                // Hidden: only Discord's own.
                shared.add(3).write_volatile(1);
                cc_reacted_test(p as usize, regs.as_ptr(), out.as_mut_ptr());
                assert_eq!((out[0], &out[1..]), (10, &regs[1..]));
                assert_eq!(std::mem::take(&mut *DID.lock().unwrap()), ["react 5 6 77"]);
                shared.add(3).write_volatile(0);
            }
        }
    }

    #[test]
    fn the_text_is_the_forwarded_one() {
        use serde_json::json;
        assert_eq!(content(&json!({ "content": "hi" })), Some("hi"));
        assert_eq!(content(&json!({ "content": "", "message_snapshots": [{ "message": { "content": "there" } }] })), Some("there"));
        assert_eq!(content(&json!({ "content": "" })), None);
    }
}
