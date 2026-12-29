//! VoiceDownload: a download button in the player of voice messages, after its volume button.
//!
//! The button is made with the functions Discord makes the volume button with. A click on it is one of the
//! player's own actions with a mark of ours; it's caught before the player sees it and told to cutecord.
use crate::{
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};

pub const ROOM: usize = 0x1000;
/// The thread message a click sends, with the two halves of what the player shows.
pub const CLICK: u32 = 0x8000 + 60;

// The first replaces the call that adds the volume button to the player (rcx: player, rdx: button, rbp: the
// caller's variables). The second replaces the call that runs an action (r14: the action, r15: "it ran").
core::arch::global_asm!(
    r#"
.globl cc_voice
.globl cc_voice_click
.globl cc_voice_slots
.globl cc_voice_end
.p2align 4
cc_voice:
    push rbx
    push rsi
    push rdi
    sub rsp, 0x80
    call [rip+cc_voice_slots]
    mov rsi, rax
    call [rip+cc_voice_slots+8]
    lea rdx, [rip+7f]
    mov r8d, 14
    mov rcx, rax
    call [rip+cc_voice_slots+16]
    mov byte ptr [rsp+0x20], 0x18
    lea rcx, [rip+8f]
    mov [rsp+0x28], rcx
    mov qword ptr [rsp+0x30], 22
    lea rdx, [rsp+0x20]
    mov rcx, rax
    call [rip+cc_voice_slots+24]
    mov rcx, rax
    call [rip+cc_voice_slots+32]
    xorps xmm0, xmm0
    movups [rsp+0x50], xmm0
    movups [rsp+0x60], xmm0
    movups [rsp+0x70], xmm0
    mov rcx, [rip+cc_voice_slots+80]
    mov rcx, [rbp+rcx]
    mov rdx, [rip+cc_voice_slots+88]
    movups xmm0, [rcx+rdx]
    movups [rsp+0x40], xmm0
    mov ecx, [rip+cc_voice_slots+96]
    mov [rsp+0x50], ecx
    mov dword ptr [rsp+0x54], 0x63757465
    lea rdx, [rsp+0x40]
    mov rcx, rax
    call [rip+cc_voice_slots+40]
    xorps xmm0, xmm0
    movups [rsp+0x20], xmm0
    movups [rsp+0x30], xmm0
    mov dword ptr [rsp+0x20], 3
    mov rcx, [rip+cc_voice_slots+104]
    mov ecx, [rbp+rcx]
    mov [rsp+0x28], ecx
    mov ecx, [rip+cc_voice_slots+112]
    mov [rsp+0x38], cx
    mov word ptr [rsp+0x3a], 0x100
    lea rdx, [rsp+0x20]
    mov rcx, rax
    call [rip+cc_voice_slots+48]
    mov rcx, rsi
    mov rdx, rax
    call [rip+cc_voice_slots]
    add rsp, 0x80
    pop rdi
    pop rsi
    pop rbx
    ret
7:  .ascii "voice-download"
8:  .ascii "Download voice message"
.p2align 4
cc_voice_click:
    cmp dword ptr [r14+0x14], 0x63757465
    jne 9f
    mov eax, [rip+cc_voice_slots+96]
    cmp [r14+0x10], eax
    jne 9f
    sub rsp, 0x28
    mov rax, [rip+cc_voice_slots+72]
    mov ecx, [rax]
    mov edx, 0x803c
    mov r8, [r14]
    mov r9, [r14+8]
    mov rax, [rip+cc_voice_slots+64]
    call [rax]
    mov byte ptr [r15], 1
    add rsp, 0x28
    ret
9:  jmp [rip+cc_voice_slots+56]
.p2align 3
cc_voice_slots: .fill 15, 8, 0
cc_voice_end:
"#
);
extern "C" {
    fn cc_voice();
    fn cc_voice_click();
    static cc_voice_slots: u8;
    static cc_voice_end: u8;
}

/// What the instructions read, in this order: functions (add, button, id, label, pointer, click, icon, run),
/// where the address of PostThreadMessageW is, the shared memory, and numbers (where the caller keeps its
/// caller's r15, where the player keeps what it shows, the volume button's action, where its colour is, the icon).
struct Slots {
    functions: [usize; 9],
    numbers: [usize; 5],
}

/// The instructions, where the second part starts and where the slots are.
fn code() -> (Vec<u8>, usize, usize) {
    unsafe {
        let a = cc_voice as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_voice_end)).to_vec(), at(cc_voice_click as *const () as _), at(&raw const cc_voice_slots))
    }
}

fn int(b: &[u8]) -> usize {
    i32::from_le_bytes(b.try_into().unwrap()) as isize as usize
}
fn regex(s: &str) -> Result<regex::bytes::Regex> {
    Ok(regex::bytes::RegexBuilder::new(&format!("(?s-u){s}")).size_limit(1 << 24).build()?)
}

/// The functions the volume button is made with, and the two calls to change.
pub fn find(pe: &Pe) -> Result<Extension> {
    // button; id "mute"; ..; label; pointer; click(kind); ..; icon(colour, number); add to its box; add to the player
    let button = regex(concat!(
        r"\xe8(....)\x90\xc6\x85....\x01\x48\x8d\x15(....)\x41\xb8\x04\x00\x00\x00\x48\x89\xc1\xe8(....)",
        r".{60,140}?\x48\x8d\x95....\x4c\x89\xf1\xe8(....)\x90\xc6\x85....\x01\x48\x89\xc1\xe8(....)",
        r"\x90\x48\x8d\x95....\xc7\x42\x10(....)\xc6\x85....\x01\x48\x89\xc1\xe8(....)",
        r".{150,260}?\xc7\x02\x03\x00\x00\x00\x8b\x8d(....)\x89\x4a\x08\x66\x44\x89\x7a\x18\x66\xc7\x42\x1a\x00\x01\xc6\x85....\x01\x48\x89\xc1\xe8(....)",
        r"\x90\xc6\x85....\x00\x48\x89\xd9\x48\x89\xc2\xe8(....)\x90\xc6\x85....\x00\x48\x89\xf1\x48\x89\xc2\xe8(....)"
    ))?;
    // push rbp, r15, r14, r13, r12, rsi, rdi, rbx; sub rsp, n; lea rbp, [rsp+80h]
    let frame = regex(r"^\x55\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x53\x48\x81\xec(....)\x48\x8d\xac\x24\x80\x00\x00\x00")?;
    let mut found = vec![];
    for f in pe.users_of(b"VOICE_MESSAGES_PLAYBACK_RATE_LABEL")? {
        let (a, z) = pe.function_range(f)?;
        let d = pe.bytes(a, z - a).context("voice messages: no code")?;
        let (Some(c), Some(s)) = (button.captures(d), frame.captures(d)) else { continue };
        let to = |i: usize| {
            let m = c.get(i).unwrap();
            (a + m.end()).wrapping_add(int(m.as_bytes()))
        };
        if pe.bytes(to(2), 4) != Some(b"mute") || to(10) != to(11) {
            continue;
        }
        // The volume button's icon says which list of icons the numbers are for.
        let low = regex(r"\x66\x41\xbf(..)")?.captures(d).map(|c| u16::from_le_bytes(c[1].try_into().unwrap()) as usize).context("voice messages: no icon")?;
        let icon = pe
            .icon_names()?
            .iter()
            .find(|l| l.get(low).is_some_and(|n| n == "VoiceX"))
            .and_then(|l| l.iter().position(|n| n == "Download"))
            .context("voice messages: no download icon")?;
        let last = c.get(11).unwrap();
        found.push((
            a,
            Patch { what: "voice messages".into(), rva: a + last.start(), old: last.as_bytes().into(), new: vec![] },
            [to(11), to(1), to(3), to(4), to(5), to(7), to(9)],
            [int(&s[1]) - 0x50, int(&c[6]), int(&c[8]), icon],
        ));
    }
    let [(draw, add, f, n)] = &found[..] else { bail!("voice messages: found {} players", found.len()) };

    // The player's id has what it shows in it: lea rcx, [rdx+n]; ..; mov rdx, [r14+n+8]
    let ids = pe.users_of(b"voice-message-{}-{}-{}")?;
    let [id] = ids[..] else { bail!("voice messages: {} ids", ids.len()) };
    let (a, z) = pe.function_range(id)?;
    let c = regex(r"\x49\x89\xd6.{0,8}?\x48\x8d\x8a(....).*?\x49\x8b\x96(....)")?
        .captures(pe.bytes(a, z - a).context("voice messages: no id")?)
        .context("voice messages: another id")?;
    let shown = int(&c[1]);
    if int(&c[2]) != shown + 8 {
        bail!("voice messages: another id")
    }
    // Whoever draws it has the player in r15.
    let [from] = pe.callers(*draw)?[..] else { bail!("voice messages: drawn in several places") };
    let (a, z) = pe.function_range(from)?;
    let d = pe.bytes(a, z - a).context("voice messages: no code")?;
    if !d.windows(8).enumerate().any(|(i, w)| w[..4] == [0x4c, 0x89, 0xfa, 0xe8] && (a + i + 8).wrapping_add(int(&w[4..])) == id) {
        bail!("voice messages: another player")
    }

    // mov [..], r14; mov [..], rbx; mov byte [x], 0; mov [..], r12; mov [..], rdx; mov [..], r15; the action's code; its call
    let run = regex(
        r"\x4c\x8d\x7d(.).*\x4c\x89\x75.\x48\x89\x5d.\xc6\x45(.)\x00\x4c\x89\x65.\x48\x89\x55.\x4c\x89\x7d.\x48\x8d\x05(....)\x48\x89\x44\x24\x28\x48\x89\x7c\x24\x20\x4c\x8d\x05....\x41\xb9....\x48\x89\xf1\xe8(....)",
    )?;
    let mut calls = vec![];
    for f in pe.users_of(b"discord_desktop_chat::voice_messages::player::VoiceMessageView")? {
        let (a, z) = pe.function_range(f)?;
        let Some(c) = pe.bytes(a, z - a).and_then(|d| run.captures(d)) else { continue };
        let to = |i: usize| {
            let m = c.get(i).unwrap();
            (a + m.end()).wrapping_add(int(m.as_bytes()))
        };
        // mov eax, [r12+10h]; mov edx, eax; sub edx, 2: looks at the kind of action
        let kinds = (3..5).filter_map(|i| pe.u64_at(to(3) + i * 8)?.checked_sub(pe.base)).any(|f| {
            pe.function_range(f)
                .ok()
                .and_then(|(a, z)| pe.bytes(a, z - a))
                .is_some_and(|d| memchr::memmem::find(d, b"\x41\x8b\x44\x24\x10\x89\xc2\x83\xea\x02").is_some())
        });
        if c[1] == c[2] && kinds {
            let m = c.get(4).unwrap();
            calls.push((Patch { what: "voice messages".into(), rva: a + m.start(), old: m.as_bytes().into(), new: vec![] }, to(4)))
        }
    }
    let [(call, run)] = &calls[..] else { bail!("voice messages: found {} click handlers", calls.len()) };
    let post = pe.import("PostThreadMessageW").context("voice messages: no way to tell")?;
    let (code, click, slots) = code();
    Ok(Slots { functions: [f[0], f[1], f[2], f[3], f[4], f[5], f[6], *run, post], numbers: [n[0], shown, n[1], n[2], n[3]] }.fill(
        code,
        click,
        slots,
        add.clone(),
        call.clone(),
    ))
}

impl Slots {
    fn fill(&self, mut code: Vec<u8>, click: usize, at: usize, add: Patch, call: Patch) -> Extension {
        for (i, n) in self.numbers.iter().enumerate() {
            code[at + 80 + i * 8..][..8].copy_from_slice(&n.to_le_bytes())
        }
        Extension::hooks(code, at + 72, self.functions.iter().enumerate().map(|(i, f)| (at + i * 8, *f)).collect(), vec![(add, 0), (call, click)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::System::Memory::*;
    // Calls rcx(rdx, r8) with rbp, r14 and r15 as given.
    core::arch::global_asm!(
        r#"
    .globl cc_voice_test
    cc_voice_test:
        push rbp
        push r14
        push r15
        sub rsp, 0x20
        mov rax, rcx
        mov rcx, rdx
        mov rdx, r8
        mov rbp, r9
        mov r14, [rsp+0x60]
        mov r15, [rsp+0x68]
        call rax
        add rsp, 0x20
        pop r15
        pop r14
        pop rbp
        ret
    "#
    );
    extern "C" {
        fn cc_voice_test(f: usize, a: usize, b: usize, rbp: usize, r14: usize, r15: usize) -> usize;
    }
    static DID: Mutex<Vec<String>> = Mutex::new(vec![]);
    fn did(s: String) {
        DID.lock().unwrap().push(s)
    }
    fn text(p: usize, n: usize) -> String {
        unsafe { String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, n)).into() }
    }
    fn read<T: Copy>(p: usize) -> T {
        unsafe { (p as *const T).read_unaligned() }
    }
    extern "C" fn add(p: usize, c: usize) -> usize {
        did(format!("add {c} to {p}"));
        p
    }
    extern "C" fn button() -> usize {
        7
    }
    extern "C" fn id(e: usize, p: usize, n: usize) -> usize {
        did(format!("id {}", text(p, n)));
        e
    }
    extern "C" fn label(e: usize, p: usize) -> usize {
        did(format!("label {} {}", read::<u8>(p), text(read(p + 8), read(p + 16))));
        e
    }
    extern "C" fn pointer(e: usize) -> usize {
        e
    }
    static ACTION: Mutex<[u64; 8]> = Mutex::new([0; 8]);
    extern "C" fn click(e: usize, a: usize) -> usize {
        *ACTION.lock().unwrap() = read(a);
        e
    }
    extern "C" fn icon(e: usize, p: usize) -> usize {
        did(format!("icon {} {:x} {:x}", read::<u32>(p), read::<u32>(p + 8), read::<u32>(p + 24)));
        e
    }
    extern "C" fn run(a: usize) -> usize {
        did(format!("run {a}"));
        0
    }
    extern "C" fn post(t: u32, m: u32, w: usize, l: usize) -> i32 {
        did(format!("tell {t}: {m:x} {w} {l}"));
        1
    }

    #[test]
    fn the_button_is_added_and_its_clicks_are_told() {
        let (memory, post) = ([42u32], [post as *const () as usize]);
        let player = [0u64, 0, 1234, 5678];
        let (mut frame, mut ran) = ([0u64; 4], 0u8);
        (frame[1], frame[2]) = (player.as_ptr() as u64, 0xabcdef);
        let functions = [
            add as *const () as usize,
            button as *const () as usize,
            id as *const () as usize,
            label as *const () as usize,
            pointer as *const () as usize,
            click as *const () as usize,
            icon as *const () as usize,
            run as *const () as usize,
            post.as_ptr() as usize,
        ];
        let (code, second, slots) = code();
        let none = || Patch { what: "".into(), rva: 0, old: vec![], new: vec![] };
        let mut x = Slots { functions, numbers: [8, 16, 10, 16, 0xa6] }.fill(code, second, slots, none(), none());
        x.share(memory.as_ptr() as usize);
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), x.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            // Placed as if Discord were at 0; the calls to change aren't part of this.
            let b = x.place(0, 0).unwrap().0;
            p.copy_from(b.as_ptr(), b.len());
            assert_eq!(cc_voice_test(p as usize, 1, 2, frame.as_ptr() as usize, 0, 0), 1);
            let action = *ACTION.lock().unwrap();
            let press = |a: &[u64; 8], ran: &mut u8| cc_voice_test(p as usize + second, 9, 0, 0, a.as_ptr() as usize, ran as *mut u8 as usize);
            press(&action, &mut ran);
            assert_eq!(ran, 1);
            // The volume button's own action goes on to Discord.
            press(&[0, 0, 10, 0, 0, 0, 0, 0], &mut ran);
        }
        assert_eq!(
            *DID.lock().unwrap(),
            [
                "add 2 to 1",
                "id voice-download",
                "label 24 Download voice message",
                "icon 3 abcdef 10000a6",
                "add 7 to 1",
                &format!("tell 42: {CLICK:x} 1234 5678"),
                "run 9"
            ]
        );
    }
}
