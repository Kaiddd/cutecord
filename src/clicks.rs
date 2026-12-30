//! Clicks on buttons that cutecord adds to messages. Discord delivers what was pressed as an action to the message
//! list; ours are caught right before that and told to cutecord's thread, and everything else goes on untouched.
use crate::{
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};

/// Shared memory: the thread to tell.
pub const ROOM: usize = 0x1000;
/// The thread message for CopyFileContents' button, with the message and the file.
pub const COPY: u32 = 0x8000 + 62;
/// The thread message for ViewRaw's button, with the message and whether it was the right mouse button.
pub const RAW: u32 = 0x8000 + 59;
/// The thread message for MessageLogger's "Clear history" button, with the message.
pub const CLEAR: u32 = 0x8000 + 56;
/// A right click on a message, which goes on to Discord.
pub const MENU: u32 = 0x8000 + 54;
/// Translate's button, with the message and whether to dismiss an existing translation.
pub const TRANSLATE: u32 = 0x8000 + 57;
/// ViewRaw, then MessageLogger, Translate and Dismiss. Discord's own in that bar are numbered from 0.
#[cfg(test)]
pub const KIND: u8 = 0x5c;

// These replace the calls that deliver a message action (r8: the action; or r9: an Rc of it).
core::arch::global_asm!(
    r#"
.globl cc_click_view
.globl cc_click_one
.globl cc_click_two
.globl cc_click_slots
.globl cc_click_end
.p2align 4
cc_click_view:
    mov r10, r8
    mov rax, [rip+cc_click_slots]
    jmp 1f
.p2align 4
cc_click_one:
    mov r10, [r9]
    add r10, 0x10
    mov rax, [rip+cc_click_slots+8]
    jmp 1f
.p2align 4
cc_click_two:
    mov r10, [r9]
    add r10, 0x10
    mov rax, [rip+cc_click_slots+16]
1:  mov r11, [r10]
    cmp r11, [rip+cc_click_slots+40]
    jne 2f
    mov r11, [rip+cc_click_mark]
    cmp [r10+0x18], r11
    jne 9f
    cmp [r10+0x20], r11
    jne 9f
    mov edx, 0x803e
    mov r8, [r10+8]
    mov r9, [r10+0x10]
    jmp 5f
2:  cmp r11, [rip+cc_click_slots+48]
    je 8f
    // A right click: ours is on a message with the highest bit set.
    cmp r11, [rip+cc_click_slots+72]
    jne 9f
    mov r11, [r10+8]
    btr r11, 63
    jnc 12f
    mov r8, r11
    mov edx, 0x803b
    mov r9d, 1
    jmp 5f
8:
    mov r11, [r10+8]
    cmp r11, [rip+cc_click_slots+56]
    jne 3f
    cmp byte ptr [r10+0x18], 0x5e
    je 11f
    cmp byte ptr [r10+0x18], 0x5f
    je 11f
    cmp byte ptr [r10+0x18], 0x5d
    je 6f
    cmp byte ptr [r10+0x18], 0x5c
    jne 9f
    xor r9d, r9d
    mov edx, 0x803b
    mov r8, [r10+0x10]
    jmp 5f
    // Where a button is on screen, told whenever that changes. Discord wouldn't know whose place it is.
3:  cmp r11, [rip+cc_click_slots+64]
    jne 9f
    cmp byte ptr [r10+0x28], 0x5c
    jb 9f
    cmp byte ptr [r10+0x28], 0x5f
    jbe 7f
    jmp 9f
5:  sub rsp, 0x28
    mov rax, [rip+cc_click_slots+32]
    mov ecx, [rax]
    mov rax, [rip+cc_click_slots+24]
    call [rax]
    xor eax, eax
    add rsp, 0x28
    ret
11: movzx r9d, byte ptr [r10+0x18]
    sub r9d, 0x5e
    mov edx, 0x8039
    mov r8, [r10+0x10]
    jmp 5b
6:  xor r9d, r9d
    mov edx, 0x8038
    mov r8, [r10+0x10]
    jmp 5b
7:  xor eax, eax
    ret
    // On a message: told, and then Discord's as if nothing happened.
12: sub rsp, 0x48
    mov [rsp+0x20], rax
    mov [rsp+0x28], rcx
    mov [rsp+0x30], rdx
    mov [rsp+0x38], r8
    mov [rsp+0x40], r9
    mov edx, 0x8036
    mov r8, r11
    xor r9d, r9d
    mov rax, [rip+cc_click_slots+32]
    mov ecx, [rax]
    mov rax, [rip+cc_click_slots+24]
    call [rax]
    mov rax, [rsp+0x20]
    mov rcx, [rsp+0x28]
    mov rdx, [rsp+0x30]
    mov r8, [rsp+0x38]
    mov r9, [rsp+0x40]
    add rsp, 0x48
9:  jmp rax
.p2align 3
cc_click_mark: .ascii "cutecopy"
cc_click_slots: .fill 10, 8, 0
cc_click_end:
"#
);
extern "C" {
    fn cc_click_view();
    fn cc_click_one();
    fn cc_click_two();
    static cc_click_slots: u8;
    static cc_click_end: u8;
}

/// What the instructions read, in this order: functions (the three deliveries, where the address of
/// PostThreadMessageW is), the shared memory, and numbers (CopyFileContents' action, the action of the buttons over a
/// message, which one of those a click and a button's place are, and the action of a right click).
struct Slots {
    functions: [usize; 4],
    numbers: [u64; 5],
}

fn at(p: *const u8) -> usize {
    p as usize - cc_click_view as *const () as usize
}
fn parts() -> [usize; 3] {
    [cc_click_view as *const () as _, cc_click_one as *const () as _, cc_click_two as *const () as _].map(at)
}

impl Slots {
    fn fill(&self, calls: Vec<(Patch, usize)>) -> Extension {
        let (n, slots) = (at(&raw const cc_click_end), at(&raw const cc_click_slots));
        let mut code = unsafe { std::slice::from_raw_parts(cc_click_view as *const () as *const u8, n) }.to_vec();
        for (i, n) in self.numbers.iter().enumerate() {
            code[slots + 40 + i * 8..][..8].copy_from_slice(&n.to_le_bytes())
        }
        Extension::hooks(code, slots + 32, self.functions.iter().enumerate().map(|(i, f)| (slots + i * 8, *f)).collect(), calls)
    }
}

fn int(b: &[u8]) -> usize {
    i32::from_le_bytes(b.try_into().unwrap()) as isize as usize
}
fn regex(s: &str) -> Result<regex::bytes::Regex> {
    Ok(regex::bytes::RegexBuilder::new(&format!("(?s-u){s}")).size_limit(1 << 24).build()?)
}
fn code(pe: &Pe, f: usize) -> Result<(usize, &[u8])> {
    let (a, z) = pe.function_range(f)?;
    Ok((a, pe.bytes(a, z - a).context("clicks: no code")?))
}
/// Where the offset that is group `i` of a match in the code at `a` leads.
fn to(a: usize, c: &regex::bytes::Captures, i: usize) -> usize {
    let m = c.get(i).unwrap();
    (a + m.end()).wrapping_add(int(m.as_bytes()))
}

/// The first kind of message action, which is four plain numbers, from the function that attaches one to a button: it's
/// copied into memory of its size, 88h bytes, with a function that drops it first.
pub fn first_action(pe: &Pe, attach: usize) -> Result<usize> {
    let (a, d) = code(pe, attach)?;
    let c = regex(r"\x41\xb8\x88\x00\x00\x00.*\xba\x08\x00\x00\x00.*\x48\x8d\x15(....)\x48\x89\xf9.*\x48\x89\x82\xc8\x00\x00\x00")?
        .captures(d)
        .context("clicks: another action")?;
    action_of(pe, to(a, &c, 1))
}
fn action_of(pe: &Pe, table: usize) -> Result<usize> {
    if pe.u64_at(table + 8) != Some(0x88) || pe.u64_at(table + 16) != Some(8) {
        bail!("clicks: another action")
    }
    let drop = pe.u64_at(table).and_then(|f| pe.bytes(f.checked_sub(pe.base)?, 24)).context("clicks: another action")?;
    if drop[..6] != *b"\x48\x8b\x11\x48\x81\xea" {
        bail!("clicks: another action")
    }
    Ok(int(&drop[6..10]))
}

/// The buttons in the bar over a message, as the reply button is made.
/// `right`: attaches a right click to one of these, given the message.
pub struct Bar {
    pub button: usize,
    pub id: usize,
    pub add: usize,
    pub reply: usize,
    pub right: usize,
    action: u64,
    press: u64,
    place: u64,
    menu: u64,
}
pub fn bar(pe: &Pe) -> Result<Bar> {
    let [reply] = pe.users_of(b"hover-bar-reply")?[..] else { bail!("buttons over messages: no reply button") };
    let (a, d) = code(pe, reply)?;
    let c = regex(concat!(
        r"\x88\x44\x24\x38\x48\x89\x5c\x24\x20\xc6\x44\x24\x30\x00\xc6\x44\x24\x28\x02\x41\xb8\x05\x00\x00\x00\x66\x41\xb9..\xe8(....)\x90",
        r".{4}\x48\x8d\x15....\x41\xb8\x0f\x00\x00\x00\x48\x89\xc1\xe8(....)\x90.{4}\x48\x89\xf1\x48\x89\xc2\xe8(....)\x90"
    ))?
    .captures(d)
    .context("buttons over messages: another reply button")?;
    let (button, id, add) = (to(a, &c, 1), to(a, &c, 2), to(a, &c, 3));
    // A click: the action, which one, the message, the kind of button. Then its place, told when it's drawn.
    let (a, d) = code(pe, button)?;
    let c = regex(concat!(r"\x48\x8b\x07\x48\xb9(.{8})\x4c\x8d\x45.\x49\x89\x48\x08\x49\x89\x40\x10\x8a\x85(....)\x41\x88\x40\x18\x49\xc7\x00(....).{14}\x4c\x89\xf2\xe8(....)\x90",
        r".{80,140}?\x48\x8b\x17.{7}\x48\x89\xc1\x44\x8a\x85(....)\xe8(....)\x90"))?.captures(d).context("buttons over messages: another click")?;
    if c[2] != c[5] {
        bail!("buttons over messages: another click")
    }
    let (action, press) = (int(&c[3]) as u64, u64::from_le_bytes(c[1].try_into().unwrap()));
    let first = first_action(pe, to(a, &c, 4)).or_else(|_| attached(pe, to(a, &c, 4)))?;
    let (a, d) = code(pe, to(a, &c, 6))?;
    let c = regex(r"\x48\x89\x70\x10\x88\x58\x18.{8}\x48\x8d\x05(....)")?.captures(d).context("buttons over messages: another right click")?;
    let made = pe.u64_at(to(a, &c, 1) + 24).and_then(|f| f.checked_sub(pe.base)).context("buttons over messages: another right click")?;
    let (a, d) = code(pe, made)?;
    let c =
        regex(r"\x48\x8b\x01\x8a\x49\x08.*\x48\xc7\x45(.)(....)\x48\xba(.{8})\x48\x89\x55(.)\x48\x89\x45(.)\x88\x4d(.)\xe8.*\x48\x8d\x15(....)\x48\x89\xf0")?
            .captures(d)
            .context("buttons over messages: another right click")?;
    let from = |i: usize| c[i][0].wrapping_sub(c[1][0]);
    if (from(4), from(5), from(6)) != (8, 0x10, 0x28) || int(&c[2]) as u64 != action || action_of(pe, to(a, &c, 7))? != first {
        bail!("buttons over messages: another right click")
    }
    let place = u64::from_le_bytes(c[3].try_into().unwrap());
    let (right, menu) = right(pe, first)?;
    if place == press || first as u64 == action || [action, first as u64].contains(&menu) {
        bail!("buttons over messages: clicks look the same")
    }
    Ok(Bar { button, id, add, reply, right, action, press, place, menu })
}
/// What a message has for its menu: the function that attaches a right click, given the message, and the action, which
/// has the message and where the mouse is.
fn right(pe: &Pe, first: usize) -> Result<(usize, u64)> {
    let made = regex(
        r"\x48\x8b\x01\xb9\x01\x00\x00\x00\x48\x89\x4d.\x48\x89\x4d.\x48\xc7\x45(.)(....)\x48\x89\x45(.)\xf3\x0f\x11\x4d(.)\xf3\x0f\x11\x55(.)\xe8.*?\x48\x8d\x15(....)\x48\x89\xf0",
    )?;
    let attach = regex(concat!(
        r"^\x55\x56\x48\x83\xec\x58.{13}\x48\x89\xd6\x48\x89\x4d.\xe8....\xb9\x18\x00\x00\x00\xba\x08\x00\x00\x00\xe8....\x48\x85\xc0\x74.\xb9\x01\x00\x00\x00",
        r"\x48\x89\x08\x48\x89\x48\x08\x48\x89\x70\x10.{8}\x48\x8d\x05(....).{8}\x48\x8d\x4d.\xe8....\x90"
    ))?;
    for m in pe.code_matches(&made)? {
        let (a, d) = code(pe, m)?;
        let Some(c) = made.captures(d) else { continue };
        let from = |i: usize| c[i][0].wrapping_sub(c[1][0]);
        if (from(3), from(4), from(5)) != (8, 0x10, 0x14) || action_of(pe, to(a, &c, 6)).ok() != Some(first) {
            continue;
        }
        // The first of the ways to call it is the fourth thing in its table.
        for t in pe.find_rdata(&((pe.base + a) as u64).to_le_bytes().repeat(3))? {
            for l in pe.lea_refs(t - 24)? {
                let (f, d) = code(pe, l)?;
                if attach.captures(d).is_some_and(|c| to(f, &c, 1) == t - 24) {
                    return Ok((f, int(&c[2]) as u64));
                }
            }
        }
    }
    bail!("buttons over messages: no right click")
}
/// Like `first_action`, for the function the buttons over a message use.
fn attached(pe: &Pe, attach: usize) -> Result<usize> {
    let (a, d) = code(pe, attach)?;
    let c = regex(r"\x41\xb8\x88\x00\x00\x00.*\xb9\x98\x00\x00\x00\xba\x08\x00\x00\x00.*?\x48\x8d\x15(....)\x48\x89\xf9.*\x48\x89\x82\xc8\x00\x00\x00")?
        .captures(d)
        .context("clicks: another action")?;
    action_of(pe, to(a, &c, 1))
}

/// The calls that deliver a click.
pub fn find(pe: &Pe) -> Result<Extension> {
    let bar = bar(pe)?;
    // Who takes an action for a message: they all check its type with the same function.
    let [cast] = pe.users_of(b"discord_desktop_app_api::ui::message_row::MessagesMsg")?[..] else { bail!("clicks: no message actions") };
    let view = regex(r"\x48\x89\xd1\xe8(....).{5,9}\x48\x89\xc2\xe8(....).{20,50}?\xe8(....)\x90?(?:\x49\x89\x06|\x48\x89\x45.)\x48\x85\xc0")?;
    let pass = regex(
        r"^\x55\x48\x83\xec\x40\x48\x8d\x6c\x24\x40.{8}\x4d\x89\xc2\x48\x89\xd0\x48\x8b\x11\x48\x8b\x49\x08\x4c\x8d\x45\xe0\x48\x89\x55\xf0\x49\x89\x10\x49\x89\x48\x08\x4c\x89\xd1\x4c\x89\xca\x49\x89\xc1\xe8(....)\x90\x48\x8b\x45\xf0\x48\xff\x08",
    )?;
    let (mut views, mut passes) = (vec![], vec![]);
    for u in pe.callers(cast)? {
        let (a, d) = code(pe, u)?;
        if let Some(c) = view.captures(d) {
            if to(a, &c, 1) == cast {
                views.push((a + c.get(3).unwrap().start() - 1, to(a, &c, 2), to(a, &c, 3)))
            }
        }
        for u in pe.callers(a)? {
            let (b, d) = code(pe, u)?;
            if pass.captures(d).is_some_and(|c| b + c.get(1).unwrap().start() == u + 1) {
                passes.push((u, a))
            }
        }
    }
    let ([(v1, copy, view), (v2, copy2, view2)], [(p1, f1), (p2, f2)]) = (&views[..], &passes[..]) else {
        bail!("clicks: {} and {} places take clicks", views.len(), passes.len())
    };
    if copy != copy2 || view != view2 {
        bail!("clicks: taken differently")
    }
    // A press in the bar comes by a jump to the same two functions instead, with the action in the same place.
    let jumps = pe.code_matches(&regex(r"\x48\x89\xd0\x49\x89\xca\x4c\x89\xc1\x4c\x89\xca\x4d\x89\xd0\x49\x89\xc1\xe9")?)?;
    let jump =
        |f: usize| match jumps.iter().map(|j| j + 18).filter(|j| pe.bytes(j + 1, 4).is_some_and(|b| (j + 5).wrapping_add(int(b)) == f)).collect::<Vec<_>>()[..]
        {
            [j] => Ok(j),
            _ => bail!("clicks: no jump to where they are taken"),
        };
    let (j1, j2) = (jump(*f1)?, jump(*f2)?);
    // The first kind of action is four plain numbers: nothing to share when it's copied, nothing to drop.
    let (a, d) = code(pe, *copy)?;
    let c = regex(r"^.{15}\x48\x8b\x02\x48\x2d(....)\xba....\x48\x0f\x43\xd0\x48\x89\xcb\x48\x8d\x05(....)\x48\x63\x0c\x90\x48\x01\xc1\xff\xe1(\x0f\x10\x46\x08\x0f\x10\x4e\x18\x0f\x11\x4b\x18\x0f\x11\x43\x08\x48\xc7\x03(....))")?
        .captures(d).context("clicks: another kind of action")?;
    let table = to(a, &c, 2);
    let first = table.wrapping_add(int(pe.bytes(table, 4).context("clicks: no actions")?));
    if first != a + c.get(3).unwrap().start() || c[1] != c[4] {
        bail!("clicks: another kind of action")
    }

    let post = pe.import("PostThreadMessageW").context("clicks: no way to tell")?;
    let patch = |call: usize| {
        Ok::<_, anyhow::Error>(Patch { what: "clicks".into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("clicks: no call")?.into(), new: vec![] })
    };
    let [zero, one, two] = parts();
    let calls = vec![(patch(*v1)?, zero), (patch(*v2)?, zero), (patch(*p1)?, one), (patch(*p2)?, two), (patch(j1)?, one), (patch(j2)?, two)];
    Ok(Slots { functions: [*view, *f1, *f2, post], numbers: [int(&c[1]) as u64, bar.action, bar.press, bar.place, bar.menu] }.fill(calls))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::System::Memory::*;
    // Like in reacted.rs: the stand-ins destroy every register they may.
    core::arch::global_asm!(
        r#"
    .globl cc_click_passed
    cc_click_passed:
        lea rax, [rip+cc_click_do_passed]
        jmp cc_reacted_trash
    .globl cc_click_post
    cc_click_post:
        lea rax, [rip+cc_click_do_post]
        jmp cc_reacted_trash
    "#
    );
    extern "C" {
        fn cc_reacted_test(f: usize, regs: *const u64, out: *mut u64);
        fn cc_click_passed();
        fn cc_click_post();
    }
    static DID: Mutex<Vec<String>> = Mutex::new(vec![]);
    #[no_mangle]
    extern "C" fn cc_click_do_passed(a: usize, b: usize, c: usize, d: usize) -> usize {
        DID.lock().unwrap().push(format!("passed {a} {b} {c:x} {d:x}"));
        3
    }
    #[no_mangle]
    extern "C" fn cc_click_do_post(t: u32, m: u32, w: usize, l: usize) -> i32 {
        DID.lock().unwrap().push(format!("tell {t}: {m:x} {w} {l}"));
        1
    }

    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let bar = bar(&pe).unwrap();
        let (code, calls) = find(&pe).unwrap().place(0, 0).unwrap();
        assert_eq!(calls.len(), 6);
        let slots = at(&raw const cc_click_slots);
        for (i, n) in [bar.action, bar.press, bar.place, bar.menu].into_iter().enumerate() {
            assert_eq!(code[slots + 48 + 8 * i..][..8], n.to_le_bytes());
        }
    }

    #[test]
    fn our_clicks_are_told_and_others_go_on() {
        let thread = [42u64];
        let post = [cc_click_post as *const () as usize];
        let passed = cc_click_passed as *const () as usize;
        let mut x = Slots { functions: [passed, passed, passed, post.as_ptr() as usize], numbers: [0x93, 0xab, 0x800000000000003e, 0x8000000000000047, 0xb8] }
            .fill(vec![]);
        x.share(thread.as_ptr() as usize);
        let mark = u64::from_le_bytes(*b"cutecopy");
        let action = |l: &[(usize, u64)]| {
            let mut a = [0xaaaa_aaaa_aaaa_aaaau64; 17];
            for (i, v) in l {
                a[*i] = *v
            }
            a
        };
        let kind = 0xaaaa_aaaa_aaaa_aa00 | KIND as u64;
        let (press, place) = (0x800000000000003e, 0x8000000000000047);
        let all = [
            (action(&[(0, 0x93), (1, 1234), (2, 5678), (3, mark), (4, mark)]), Some((COPY, 1234, 5678))),
            (action(&[(0, 0x93), (1, 1234), (2, 5678), (3, mark), (4, 1)]), None),
            (action(&[(0, 0x7b), (1, 1234), (2, 5678), (3, mark), (4, mark)]), None),
            (action(&[(0, 0xab), (1, press), (2, 99), (3, kind)]), Some((RAW, 99, 0))),
            (action(&[(0, 0xab), (1, press), (2, 99), (3, 2)]), None),
            (action(&[(0, 0xab), (1, press), (2, 99), (3, 2), (5, kind)]), None),
            (action(&[(0, 0xab), (1, press), (2, 99), (3, kind + 2)]), Some((TRANSLATE, 99, 0))),
            (action(&[(0, 0xab), (1, press), (2, 99), (3, kind + 3)]), Some((TRANSLATE, 99, 1))),
            (action(&[(0, 0xab), (1, press), (2, 99), (3, kind + 4)]), None),
            // Where the buttons are isn't told to anyone.
            (action(&[(0, 0xab), (1, place), (2, 99), (5, kind)]), Some((0, 0, 0))),
            (action(&[(0, 0xab), (1, place), (2, 99), (5, kind + 1)]), Some((0, 0, 0))),
            (action(&[(0, 0xab), (1, place), (2, 99), (5, kind + 2)]), Some((0, 0, 0))),
            (action(&[(0, 0xab), (1, place), (2, 99), (5, kind + 3)]), Some((0, 0, 0))),
            (action(&[(0, 0xab), (1, place), (2, 99), (5, kind + 4)]), None),
            (action(&[(0, 0xab), (1, place), (2, 99), (3, kind), (5, 2)]), None),
            // A right click on ours, and on a message.
            (action(&[(0, 0xb8), (1, 1 << 63 | 99), (2, 5)]), Some((RAW, 99, 1))),
            (action(&[(0, 0xb8), (1, 99), (2, 5)]), Some((MENU, 99, 0))),
            (action(&[(0, 0xab), (1, press), (2, 99), (3, kind + 1)]), Some((CLEAR, 99, 0))),
            (action(&[(0, 0xab), (1, 0x8000000000000001), (2, 99), (3, kind), (5, kind)]), None),
        ];
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), x.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            // Placed as if Discord were at 0; the calls to change aren't part of this.
            let b = x.place(0, 0).unwrap().0;
            p.copy_from(b.as_ptr(), b.len());
            for (i, part) in parts().into_iter().enumerate() {
                for (m, told) in &all {
                    let mut rc = [0u64; 19];
                    rc[2..].copy_from_slice(m);
                    let held = [rc.as_ptr() as u64, 0];
                    let (r8, r9) = if i == 0 { (m.as_ptr() as u64, 5) } else { (5, held.as_ptr() as u64) };
                    let mut regs: [u64; 17] = std::array::from_fn(|i| 0x1111 * (i as u64 + 1));
                    for (i, v) in [(2, 1), (3, 2), (7, r8), (8, r9)] {
                        regs[i] = v
                    }
                    let mut out = regs;
                    cc_reacted_test(p as usize + part, regs.as_ptr(), out.as_mut_ptr());
                    // Every register but the volatile ones is afterwards what it was.
                    assert_eq!(out[1..], regs[1..]);
                    let did = std::mem::take(&mut *DID.lock().unwrap());
                    assert_eq!(
                        (out[0], did),
                        match told {
                            Some((0, ..)) => (0, vec![]),
                            Some((MENU, a, _)) => (3, vec![format!("tell 42: {MENU:x} {a} 0"), format!("passed 1 2 {r8:x} {r9:x}")]),
                            Some((n, a, b)) => (0, vec![format!("tell 42: {n:x} {a} {b}")]),
                            None => (3, vec![format!("passed 1 2 {r8:x} {r9:x}")]),
                        }
                    );
                }
            }
        }
    }
}
