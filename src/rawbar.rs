//! MessageLogger, Translate and ViewRaw in the bar over a message, before Add Reaction.
//!
//! Discord makes it like its own, with a kind of button that it doesn't have. What a click does is in clicks.rs.
use crate::{
    app::App,
    clicks, launch, pop,
    scan::{Patch, Pe},
    settings::Settings,
    sidebar::Extension,
    state::*,
    tools::{self, Do, Target},
};
use anyhow::{bail, Context, Result};
use std::sync::{atomic::Ordering, Arc};

/// Shared memory: ViewRaw's icon (0: Discord's own), whether the mouse buttons are swapped, and whether it's hidden; the
/// history icon and whether to show history and Translate. At 8 the history count, 12 the Translate icon.
/// The messages with history start at IDS. At 0x20 the number with translatable text, listed at TEXT (bit 63 means Dismiss).
/// At `LAST` the message whose bar was made last, how many buttons come after its Edit or Reply button, and which it has.
pub const ROOM: usize = TEXT + ELIGIBLE * 8;
const LAST: usize = 0x10;
const IDS: usize = 0x40;
const TEXT: usize = 0x5000;
const MOST: usize = (TEXT - IDS) / 8;
pub const ELIGIBLE: usize = 1024;

// Replaces the call that adds the reaction button (rcx: the bar, rdx: whether there's one, r8: what all buttons are made with).
core::arch::global_asm!(
    r#"
// Adds a button: its text in [rsp+0x48], [rsp+0x50] and its icon in r9d. rbx: the bar, rdi: what it's made with.
.macro cc_raw_make kind, name, name_len, id, id_len, right=0
    mov byte ptr [rsp+0x40], 0x18
    lea rax, [rsp+0x40]
    mov [rsp+0x20], rax
    mov qword ptr [rsp+0x28], \kind
    mov qword ptr [rsp+0x30], 0
    mov qword ptr [rsp+0x38], 1
    mov rcx, [rdi]
    lea rdx, [rip+\name]
    mov r8d, \name_len
    call [rip+cc_raw_slots]
    mov rcx, rax
    lea rdx, [rip+\id]
    mov r8d, \id_len
    call [rip+cc_raw_slots+8]
.if \right
    // The message as a right click has it, with the highest bit to know ours.
    mov rcx, rax
    mov rax, [rdi]
    mov rdx, [rip+cc_raw_slots+48]
    mov rax, [rax+rdx]
    mov rdx, [rax]
    bts rdx, 63
    call [rip+cc_raw_slots+136]
.endif
    mov rcx, rbx
    mov rdx, rax
    call [rip+cc_raw_slots+16]
    mov rbx, rax
.endm
.globl cc_raw
.globl cc_raw_slots
.globl cc_raw_end
.p2align 4
cc_raw:
    push rbx
    push rsi
    push rdi
    sub rsp, 0x60
    mov rbx, rcx
    mov rdi, r8
    mov r10, [rip+cc_raw_slots+32]
    // rsi: what's in the bar. The buttons that come after Edit or Reply (the last one is there unless it's 2), then which of those it is.
    lea r11, [rip+cc_raw_slots+64]
    xor r9d, r9d
    mov ecx, 6
20: mov rax, [r11+rcx*8-8]
    cmp byte ptr [rsi+rax], 1
    jne 21f
    inc r9d
21: dec ecx
    jne 20b
    mov rax, [r11+48]
    cmp byte ptr [rsi+rax], 2
    je 22f
    inc r9d
22: mov rax, [r11+56]
    cmp byte ptr [rsi+rax], 1
    mov eax, 1
    je 23f
    mov rax, [r11+64]
    cmp byte ptr [rsi+rax], 1
    mov eax, 2
    je 23f
    xor eax, eax
23: mov [r10+0x10], rcx
    mov [r10+0x18], r9d
    mov [r10+0x1c], eax
    mov rax, [rdi]
    mov rcx, [rip+cc_raw_slots+48]
    mov rax, [rax+rcx]
    mov rax, [rax]
    mov [r10+0x10], rax
    mov rsi, rdx
    cmp byte ptr [r10+6], 0
    je 3f
    // The message, as the buttons find it.
    mov rax, [rdi]
    mov rcx, [rip+cc_raw_slots+48]
    mov rax, [rax+rcx]
    mov rax, [rax]
    mov ecx, [r10+8]
4:  test ecx, ecx
    je 3f
    dec ecx
    cmp [r10+rcx*8+0x40], rax
    jne 4b
    movzx r9d, word ptr [r10+4]
    test r9d, r9d
    jne 5f
    movzx r9d, word ptr [rip+cc_raw_slots+56]
5:  lea rax, [rip+15f]
    mov [rsp+0x48], rax
    mov qword ptr [rsp+0x50], 13
    cc_raw_make 0x5d, 16f, 13, 17f, 23
3:  mov r10, [rip+cc_raw_slots+32]
    cmp byte ptr [r10+7], 0
    je 8f
    mov rax, [r10+0x10]
    mov ecx, [r10+0x20]
    cmp ecx, {eligible}
    ja 8f
6:  test ecx, ecx
    je 8f
    dec ecx
    mov r11, [r10+rcx*8+{text}]
    mov rdx, r11
    btr rdx, 63
    cmp rdx, rax
    jne 6b
    movzx r9d, word ptr [r10+12]
    test r9d, r9d
    jne 7f
    movzx r9d, word ptr [rip+cc_raw_slots+144]
    test r9d, r9d
    je 8f
7:  test r11, r11
    js 24f
    lea rax, [rip+25f]
    mov [rsp+0x48], rax
    mov qword ptr [rsp+0x50], 9
    cc_raw_make 0x5e, 26f, 9, 27f, 19
    jmp 8f
24: lea rax, [rip+28f]
    mov [rsp+0x48], rax
    mov qword ptr [rsp+0x50], 7
    cc_raw_make 0x5f, 26f, 9, 27f, 19
8:  mov r10, [rip+cc_raw_slots+32]
    cmp byte ptr [r10+3], 0
    jne 9f
    lea rax, [rip+11f]
    cmp byte ptr [r10+2], 0
    je 1f
    lea rax, [rip+12f]
1:  mov [rsp+0x48], rax
    mov qword ptr [rsp+0x50], 46
    movzx r9d, word ptr [r10]
    test r9d, r9d
    jne 2f
    movzx r9d, word ptr [rip+cc_raw_slots+40]
2:  cc_raw_make 0x5c, 13f, 8, 14f, 18, 1
9:  mov rcx, rbx
    mov rdx, rsi
    mov r8, rdi
    add rsp, 0x60
    pop rdi
    pop rsi
    pop rbx
    jmp [rip+cc_raw_slots+24]
11: .ascii "View Raw (Left Click) / Copy Raw (Right Click)"
12: .ascii "Copy Raw (Left Click) / View Raw (Right Click)"
13: .ascii "view-raw"
14: .ascii "hover-bar-view-raw"
15: .ascii "Clear history"
16: .ascii "clear-history"
17: .ascii "hover-bar-clear-history"
25: .ascii "Translate"
26: .ascii "translate"
27: .ascii "hover-bar-translate"
28: .ascii "Dismiss"
.p2align 3
cc_raw_slots: .fill 19, 8, 0
cc_raw_end:
"#,
    eligible = const ELIGIBLE,
    text = const TEXT,
);
extern "C" {
    fn cc_raw();
    static cc_raw_slots: u8;
    static cc_raw_end: u8;
}

fn at(p: *const u8) -> usize {
    p as usize - cc_raw as *const () as usize
}
/// `functions`: button, id, add, the reaction button, a right click. `icons`: those of Discord's to use without ours. `message`: where
/// what buttons are made with has the message. `model`: where the bar says which buttons it has: six of those after Edit
/// and Reply, the one that's different, Edit and Reply.
fn fill(functions: [usize; 5], icons: [usize; 3], message: usize, model: [usize; 9], calls: Vec<(Patch, usize)>) -> Extension {
    let (n, slots) = (at(&raw const cc_raw_end), at(&raw const cc_raw_slots));
    let mut code = unsafe { std::slice::from_raw_parts(cc_raw as *const () as *const u8, n) }.to_vec();
    for (i, n) in [icons[0], message, icons[1]].iter().chain(&model).enumerate() {
        code[slots + 40 + i * 8..][..8].copy_from_slice(&n.to_le_bytes())
    }
    code[slots + 144..][..8].copy_from_slice(&icons[2].to_le_bytes());
    Extension::hooks(code, slots + 32, functions.iter().enumerate().map(|(i, f)| (slots + [0, 8, 16, 24, 136][i], *f)).collect(), calls)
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
    let one = r"\x8a\x4e(.)\x48\x8d\x55.\x88\x0a\xc6\x45.\x01\x4c\x8d\x45.\x48\x89\xc1\xe8(....)";
    let c = regex::bytes::Regex::new(&format!(r"(?s-u)\x48\x89\xc1\x48\x8b\x55.\xe8....\x90{one}\x90{one}\x90{one}$"))?
        .captures(d)
        .context("raw button: another bar")?;
    let m = c.get(2).unwrap();
    // What's in the bar is in rsi, from the first argument. After these come forwarding, two for threads, an official message, publishing, deleting and the menu.
    let end = pe.function_range(from)?.1;
    let r = regex::bytes::Regex::new(&format!(r"(?s-u)^\x90{one}\x90{one}\x90\x8a\x4e(.)\x48\x8d\x55.\x88\x0a\xc6\x45.\x01\x48\x8d\x5d.\x48\x89\xc1\x49\x89\xd8\xe8....\x90\x8a\x8e(....).{{20,40}}\xe8....\x90\x44\x8a\x86(....).{{8,16}}\xe8....\x90{one}\x90{one}\x90"))?
        .captures(pe.bytes(call + 5, end - call - 5).context("raw button: no code")?).context("raw button: other buttons after it")?;
    if !regex::bytes::Regex::new(r"(?s-u)^.{1,70}\x48\x89\xce")?.is_match(d) {
        bail!("{WHAT}: another bar")
    }
    let far = |b: &[u8]| if b.len() == 1 { b[0] as usize } else { int(b) };
    let model = [far(&r[1]), far(&r[3]), far(&r[5]), far(&r[6]), far(&r[8]), far(&r[10]), far(&r[7]), far(&c[3]), far(&c[5])];
    if model.iter().any(|o| *o > 0x100) {
        bail!("{WHAT}: another bar")
    }
    let react = (from + m.end()).wrapping_add(int(m.as_bytes()));
    // It's the one with the reaction icon.
    let (a, z) = pe.function_range(react)?;
    let names = pe.icon_names()?;
    let c = regex::bytes::Regex::new(r"(?s-u)\x66\x41\xb9(..)\xe8")?
        .captures(pe.bytes(a, z - a).context("raw button: no code")?)
        .context("raw button: another reaction button")?;
    let n = u16::from_le_bytes(c[1].try_into().unwrap()) as usize;
    let list = names.iter().find(|l| l.get(n).is_some_and(|n| n == "Reaction")).context("raw button: another reaction button")?;
    let icon = list.iter().position(|n| n == "AngleBrackets").context("raw button: no icon")?;
    let clock = list.iter().position(|n| n == "Clock").unwrap_or(icon);
    let language = list.iter().position(|n| n == crate::shapes::TRANSLATE.1).unwrap_or(0);
    // What a button is made with is kept, and the message comes from there.
    let (a, z) = pe.function_range(bar.button)?;
    let c = regex::bytes::Regex::new(r"(?s-u)\x48\x89\x8d(....).*?\x48\x8b\x85(....)\x48\x8b\x78(.).*?\x48\x8b\x07\x48\xb9")?
        .captures(pe.bytes(a, z - a).context("raw button: no code")?)
        .context("raw button: another message")?;
    if c[1] != c[2] {
        bail!("{WHAT}: another message")
    }
    let message = c[3][0] as usize;
    let at = from + m.start();
    let patch = Patch { what: WHAT.into(), rva: at, old: m.as_bytes().into(), new: vec![] };
    Ok(fill([bar.button, bar.id, bar.add, react, bar.right], [icon, clock, language], message, model, vec![(patch, 0)]))
}

/// The settings, and the icons if Discord has ours, for the shared memory at `at`.
pub fn tell(pid: u32, at: usize, icons: [Option<u16>; 3], s: &Settings) {
    if at == 0 {
        return;
    }
    let [[a, b], [c, d], language] = icons.map(|i| i.unwrap_or(0).to_le_bytes());
    let on = |x| x as u8;
    launch::poke(pid, at + 12, &language);
    launch::poke(
        pid,
        at,
        &[
            a,
            b,
            on(s.raw_click == "Right"),
            on(!(s.plugins.view_raw && s.raw_button)),
            c,
            d,
            on(s.plugins.message_logger && s.history_button),
            on(s.plugins.translate && s.translate_button),
        ],
    );
}
/// The messages that have a history, the newest if there are too many.
pub fn history(st: &State) -> Vec<u64> {
    let mut l: Vec<u64> =
        st.deleted.keys().chain(st.edits.keys()).chain(st.lost.keys()).filter(|i| st.messages.contains_key(*i)).filter_map(|i| i.parse().ok()).collect();
    l.sort_unstable_by(|a, b| b.cmp(a));
    l.dedup();
    l.truncate(MOST);
    l
}
/// What goes where for these: none while they change.
fn listed(count: usize, start: usize, l: &[u64]) -> [(usize, Vec<u8>); 3] {
    [(count, vec![0; 4]), (start, l.iter().flat_map(|i| i.to_le_bytes()).collect()), (count, (l.len() as u32).to_le_bytes().into())]
}
fn tell_list(pid: u32, at: usize, count: usize, start: usize, l: &[u64]) {
    if at != 0 {
        for (o, b) in listed(count, start, l) {
            launch::poke(pid, at + o, &b)
        }
    }
}
pub fn tell_history(pid: u32, at: usize, l: &[u64]) {
    tell_list(pid, at, 8, IDS, &l[..l.len().min(MOST)])
}
pub fn tell_eligible(pid: u32, at: usize, l: &[u64]) {
    tell_list(pid, at, 0x20, TEXT, &l[..l.len().min(ELIGIBLE)])
}

/// The main button in the bar over a message.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Main {
    Edit,
    Reply,
    None,
}
/// Which one that message has and how many buttons come after it, if its bar was the last to be made.
pub fn main_button(app: &App, message: &str) -> Option<(Main, usize)> {
    let (pid, at) = (app.pid.load(Ordering::Relaxed), app.raw_button.load(Ordering::Relaxed));
    if at == 0 || pid == 0 {
        return None;
    }
    main_of(&launch::peek(pid, at + LAST, 16)?, message)
}
fn main_of(b: &[u8], message: &str) -> Option<(Main, usize)> {
    let n = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    if message.parse() != Ok(u64::from_le_bytes(b[..8].try_into().unwrap())) || n(8) > 7 {
        return None;
    }
    Some((
        match n(12) {
            1 => Main::Edit,
            2 => Main::Reply,
            _ => Main::None,
        },
        n(8) as usize,
    ))
}

/// "Clear history" was pressed.
pub fn clear(app: &Arc<App>, message: u64) {
    let id = message.to_string();
    let ch = app.st().messages.get(&id).and_then(|c| c.msg.s("channel_id").map(str::to_string));
    if let Some(ch) = ch {
        app.forget_message(&ch, &id)
    }
}

/// A stale Dismiss button must never start a translation.
pub fn translate(app: &Arc<App>, message: u64, dismiss: bool) {
    let s = app.s();
    if !s.plugins.translate || !s.translate_button {
        return;
    }
    let id = message.to_string();
    let (channel, account) = {
        let st = app.st();
        let Some(ch) = st.messages.get(&id).and_then(|m| m.msg.s("channel_id")) else { return };
        let Some((account, now)) = crate::translate::action(&st, ch, &id) else { return };
        if dismiss != now {
            return;
        }
        (ch.to_string(), account)
    };
    tools::start(app, Do::Translate { account, dismiss, native: false }, Target::Message { channel, id })
}

/// The button was pressed, on the thread of the page.
pub fn pressed(app: &Arc<App>, message: u64, right: bool) {
    let id = message.to_string();
    let Some(m) = app.st().messages.get(&id).map(|c| c.msg.clone()) else {
        return pop::send(app, pop::Show::Sorry("This message isn't loaded anymore".into()));
    };
    if (app.s().raw_click == "Right") == right {
        return tools::start(app, Do::Raw, Target::Message { channel: m.s("channel_id").unwrap_or("").into(), id });
    }
    pop::send(
        app,
        match content(&m) {
            Some(t) => {
                crate::win::copy(t);
                pop::Show::Toast("Copied to clipboard!".into())
            }
            None => pop::Show::Sorry("Can't copy empty message.".into()),
        },
    );
}
/// The text of a message, or of the one it forwards.
fn content(m: &serde_json::Value) -> Option<&str> {
    m.list("message_snapshots").first().map_or(m, |s| &s["message"]).s("content").filter(|t| !t.is_empty())
}

/// Whether Discord has the button; without it there's an entry in the message's menu.
pub fn shown(app: &App) -> bool {
    app.raw_button.load(Ordering::Relaxed) != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::System::Memory::*;
    core::arch::global_asm!(
        r#"
    .macro cc_raw_as name
    .globl cc_raw_\name
    cc_raw_\name:
        lea rax, [rip+cc_raw_do_\name]
        jmp cc_reacted_trash
    .endm
    cc_raw_as id
    cc_raw_as add
    cc_raw_as react
    cc_raw_as right
    // Has more arguments than the others.
    .globl cc_raw_button
    cc_raw_button: jmp cc_raw_do_button
    "#
    );
    extern "C" {
        fn cc_reacted_test(f: usize, regs: *const u64, out: *mut u64);
        fn cc_raw_button();
        fn cc_raw_id();
        fn cc_raw_add();
        fn cc_raw_react();
        fn cc_raw_right();
    }
    static DID: Mutex<Vec<String>> = Mutex::new(vec![]);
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
    extern "C" fn cc_raw_do_button(ctx: usize, p: usize, n: usize, icon: u16, label: usize, kind: u8, a: u8, b: u8) -> usize {
        assert_eq!(read::<u8>(label), 0x18);
        did(format!("{ctx} {} {icon} {} {kind:x} {a} {b}", text(p, n), text(read(label + 8), read(label + 16))));
        7
    }
    #[no_mangle]
    extern "C" fn cc_raw_do_id(e: usize, p: usize, n: usize) -> usize {
        did(format!("{e} {}", text(p, n)));
        8
    }
    #[no_mangle]
    extern "C" fn cc_raw_do_right(e: usize, m: u64) -> usize {
        did(format!("right {e} {m:x}"));
        11
    }
    #[no_mangle]
    extern "C" fn cc_raw_do_add(p: usize, c: usize) -> usize {
        did(format!("add {c} to {p}"));
        9
    }
    #[no_mangle]
    extern "C" fn cc_raw_do_react(p: usize, a: usize, c: usize) -> usize {
        did(format!("react {p} {a} {}", read::<u64>(c)));
        10
    }

    #[test]
    fn the_button_is_before_the_reaction() {
        let mut room = vec![0u64; ROOM / 8];
        let shared = room.as_mut_ptr() as *mut u8;
        let mut x = fill(
            [
                cc_raw_button as *const () as usize,
                cc_raw_id as *const () as usize,
                cc_raw_add as *const () as usize,
                cc_raw_react as *const () as usize,
                cc_raw_right as *const () as usize,
            ],
            [7, 9, 15],
            0x10,
            [0, 1, 2, 3, 4, 5, 6, 7, 8],
            vec![],
        );
        x.share(shared as usize);
        let message = 1234u64;
        let with = [0u64, 0, &message as *const _ as u64];
        let ctx = with.as_ptr() as u64;
        // Forward, and the menu; Reply.
        let mut bar = [1u8, 0, 0, 0, 0, 1, 2, 0, 1];
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), x.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            let b = x.place(0, 0).unwrap().0;
            p.copy_from(b.as_ptr(), b.len());
            for (icon, swapped, seen, label) in
                [(0u16, 0, 7, "View Raw (Left Click) / Copy Raw (Right Click)"), (720, 1, 720, "Copy Raw (Left Click) / View Raw (Right Click)")]
            {
                (shared as *mut u16).write_volatile(icon);
                shared.add(2).write_volatile(swapped);
                let mut regs: [u64; 17] = std::array::from_fn(|i| 0x1111 * (i as u64 + 1));
                for (i, v) in [(2, 5), (3, 6), (4, bar.as_ptr() as u64), (7, &ctx as *const _ as u64)] {
                    regs[i] = v
                }
                let mut out = regs;
                cc_reacted_test(p as usize, regs.as_ptr(), out.as_mut_ptr());
                assert_eq!((out[0], &out[1..]), (10, &regs[1..]));
                assert_eq!(
                    std::mem::take(&mut *DID.lock().unwrap()),
                    [
                        format!("{ctx} view-raw {seen} {label} 5c 0 1"),
                        "7 hover-bar-view-raw".into(),
                        "right 8 80000000000004d2".into(),
                        "add 11 to 5".into(),
                        format!("react 9 6 {ctx}")
                    ]
                );
                // What comes after its main button.
                let last = || main_of(std::slice::from_raw_parts(shared.add(LAST), 16), "1234").unwrap();
                assert_eq!(last(), (Main::Reply, 2));
                for (b, is) in [
                    ([0u8, 0, 0, 0, 0, 1, 2, 0, 1], (Main::Reply, 1)),
                    ([1, 0, 1, 0, 0, 1, 2, 1, 0], (Main::Edit, 3)),
                    ([1, 1, 1, 1, 1, 1, 0, 1, 1], (Main::Edit, 7)),
                    ([0, 0, 0, 0, 0, 0, 2, 0, 0], (Main::None, 0)),
                    ([1, 0, 0, 0, 0, 1, 2, 0, 1], (Main::Reply, 2)),
                ] {
                    bar = b;
                    std::hint::black_box(&mut bar);
                    cc_reacted_test(p as usize, regs.as_ptr(), out.as_mut_ptr());
                    assert_eq!((out[0], &out[1..], last()), (10, &regs[1..], is));
                }
                assert_eq!(main_of(std::slice::from_raw_parts(shared.add(LAST), 16), "1235"), None);
                DID.lock().unwrap().clear();
                // Hidden: only Discord's own.
                shared.add(3).write_volatile(1);
                cc_reacted_test(p as usize, regs.as_ptr(), out.as_mut_ptr());
                assert_eq!((out[0], &out[1..]), (10, &regs[1..]));
                assert_eq!(std::mem::take(&mut *DID.lock().unwrap()), [format!("react 5 6 {ctx}")]);
                // A message with a history, then only others with one.
                shared.add(6).write_volatile(1);
                for (l, own) in [(&[5u64, 1234, 6][..], 0u16), (&[1234], 721), (&[5], 0), (&[], 0)] {
                    (shared.add(4) as *mut u16).write_volatile(own);
                    for (o, b) in listed(8, IDS, l) {
                        shared.add(o).copy_from(b.as_ptr(), b.len())
                    }
                    cc_reacted_test(p as usize, regs.as_ptr(), out.as_mut_ptr());
                    assert_eq!((out[0], &out[1..]), (10, &regs[1..]));
                    let did = std::mem::take(&mut *DID.lock().unwrap());
                    if !l.contains(&1234) {
                        assert_eq!(did, [format!("react 5 6 {ctx}")]);
                        continue;
                    }
                    assert_eq!(
                        did,
                        [
                            format!("{ctx} clear-history {} Clear history 5d 0 1", if own == 0 { 9 } else { own }),
                            "7 hover-bar-clear-history".into(),
                            "add 8 to 5".into(),
                            format!("react 9 6 {ctx}")
                        ]
                    );
                }
                // Both, in Vencord's order.
                for (o, b) in listed(8, IDS, &[1234]) {
                    shared.add(o).copy_from(b.as_ptr(), b.len())
                }
                shared.add(3).write_volatile(0);
                cc_reacted_test(p as usize, regs.as_ptr(), out.as_mut_ptr());
                assert_eq!(
                    std::mem::take(&mut *DID.lock().unwrap()).iter().filter(|d| d.starts_with("add") || d.starts_with("react")).collect::<Vec<_>>(),
                    ["add 8 to 5", "add 11 to 9", &format!("react 9 6 {ctx}")]
                );
                // Translate before View Raw, only over messages with text.
                shared.add(7).write_volatile(1);
                for (l, own) in [(&[5u64, 1234, 6][..], 0u16), (&[1234 | 1 << 63], 722), (&[5], 0), (&[], 0)] {
                    (shared.add(12) as *mut u16).write_volatile(own);
                    for (o, b) in listed(0x20, TEXT, l) {
                        shared.add(o).copy_from(b.as_ptr(), b.len())
                    }
                    cc_reacted_test(p as usize, regs.as_ptr(), out.as_mut_ptr());
                    assert_eq!((out[0], &out[1..], last()), (10, &regs[1..], (Main::Reply, 2)));
                    let did = std::mem::take(&mut *DID.lock().unwrap());
                    let mut expected = vec![format!("{ctx} clear-history 9 Clear history 5d 0 1"), "7 hover-bar-clear-history".into(), "add 8 to 5".into()];
                    if let Some(id) = l.iter().find(|i| **i & !(1 << 63) == 1234) {
                        let action = if id >> 63 == 1 { "722 Dismiss 5f" } else { "15 Translate 5e" };
                        expected.extend([format!("{ctx} translate {action} 0 1"), "7 hover-bar-translate".into(), "add 8 to 9".into()]);
                    }
                    expected.extend([
                        format!("{ctx} view-raw {seen} {label} 5c 0 1"),
                        "7 hover-bar-view-raw".into(),
                        "right 8 80000000000004d2".into(),
                        "add 11 to 9".into(),
                        format!("react 9 6 {ctx}"),
                    ]);
                    assert_eq!(did, expected);
                }
                shared.add(7).write_volatile(0);
                shared.add(6).write_volatile(0);
            }
        }
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let mut x = find(&pe).unwrap();
        x.share(0);
        let b = x.place(0, 0).unwrap().0;
        let n = |i: usize| b[at(&raw const cc_raw_slots) + i * 8] as usize | (b[at(&raw const cc_raw_slots) + i * 8 + 1] as usize) << 8;
        println!("{:x?}", std::array::from_fn::<_, 9, _>(|i| n(8 + i)));
        assert_eq!(std::array::from_fn(|i| n(8 + i)), [0x69, 0x32, 0x33, 0x81, 0x34, 0x35, 0x89, 0x65, 0x66]);
        assert!(n(6) == 0x10 && n(5) != 0 && n(7) != 0 && n(5) != n(7), "{:?}", [n(5), n(6), n(7)]);
        assert!(pe.icon_names().unwrap().iter().any(|l| l.get(n(18)).is_some_and(|i| i == "Language")));
    }
    #[test]
    fn only_messages_with_a_history_are_listed() {
        let mut st = State::default();
        for i in ["1", "2", "3"] {
            st.cache_message(&serde_json::json!({ "id": i, "channel_id": "9", "content": "x" }));
        }
        assert!(history(&st).is_empty());
        st.lost.insert("3".into(), Default::default());
        st.edits.insert("2".into(), Default::default());
        st.edits.insert("3".into(), Default::default());
        st.edits.insert("4".into(), Default::default());
        assert_eq!(history(&st), [3, 2]);
    }
    #[test]
    fn the_text_is_the_forwarded_one() {
        use serde_json::json;
        assert_eq!(content(&json!({ "content": "hi" })), Some("hi"));
        assert_eq!(content(&json!({ "content": "", "message_snapshots": [{ "message": { "content": "there" } }] })), Some("there"));
        assert_eq!(content(&json!({ "content": "" })), None);
    }
}
