//! MessageClickActions: clicks, told the moment Discord reads them, and no more Backspace once there's nothing for it to do.
//!
//! Discord's window has one loop that takes Windows' messages, and one more place that takes waiting input in between. Both
//! are asked through here. A Backspace that's held repeats, and Discord's text field handles each one as a whole edit, also
//! when it's empty. So the repeats end there, and once a message is clicked: what's held then is for the click.
use crate::{
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;

/// Shared memory: the thread to tell, and at 4 whether Backspace doesn't repeat until it's let go.
pub const ROOM: usize = 0x1000;
/// The thread message for a mouse button: what's in `Press`, and where it was on the screen.
pub const PRESS: u32 = 0x8000 + 53;
const BACKSPACE: usize = 1;
const DOWN: usize = 2;
/// Shift and Ctrl, as Windows has them.
const MODIFIER: usize = 4 | 8;
/// Not the mouse: Ctrl+, was pressed.
const SETTINGS: usize = 16;

// The slots: where the addresses of GetMessageW, PeekMessageW, PostThreadMessageW and GetKeyState are, the shared memory,
// Discord's function that `back` replaces the call of, and where a text field has the length of its text.
core::arch::global_asm!(
    r#"
.globl cc_input
.globl cc_input_peek
.globl cc_input_back
.globl cc_input_slots
.globl cc_input_end
.p2align 4
// Instead of GetMessageW(rsi, 0, 0, 0).
cc_input:
    push rbx
    sub rsp, 0x30
    mov rbx, rsi
    mov rcx, rbx
    xor edx, edx
    xor r8d, r8d
    xor r9d, r9d
    mov rax, [rip+cc_input_slots]
    call [rax]
    jmp 1f
.p2align 4
// Instead of PeekMessageW(rdi, 0, 0, 0, PM_REMOVE | PM_QS_INPUT).
cc_input_peek:
    push rbx
    sub rsp, 0x30
    mov rbx, rdi
    mov dword ptr [rsp+0x20], 0x4070001
    mov rcx, rbx
    xor edx, edx
    xor r8d, r8d
    xor r9d, r9d
    mov rax, [rip+cc_input_slots+8]
    call [rax]
1:  test eax, eax
    jle 9f
    mov [rsp+0x28], eax
    mov ecx, [rbx+8]
    cmp ecx, 0x100
    je 5f
    // The left button: down, up, and down again.
    sub ecx, 0x201
    cmp ecx, 2
    ja 8f
    mov ecx, 8
    mov rax, [rip+cc_input_slots+24]
    call [rax]
    mov r8d, [rbx+16]
    and r8d, 12
    test ax, ax
    jns 2f
    or r8d, 1
    mov r10, [rip+cc_input_slots+32]
    mov byte ptr [r10+4], 1
2:  cmp dword ptr [rbx+8], 0x202
    je 3f
    or r8d, 2
3:  mov eax, [rbx+32]
    shl rax, 32
    or r8, rax
    mov r9, [rbx+36]
4:  mov rax, [rip+cc_input_slots+32]
    mov ecx, [rax]
    test ecx, ecx
    je 8f
    mov edx, 0x8035
    mov rax, [rip+cc_input_slots+16]
    call [rax]
    jmp 8f
    // A key. Bit 30: it was down already.
5:  mov rax, [rbx+16]
    cmp rax, 8
    jne 7f
    mov r10, [rip+cc_input_slots+32]
    test dword ptr [rbx+24], 0x40000000
    jne 6f
    mov byte ptr [r10+4], 0
    jmp 8f
6:  cmp byte ptr [r10+4], 0
    je 8f
    mov dword ptr [rbx+8], 0
    jmp 8f
7:  cmp rax, 0xbc
    jne 8f
    mov ecx, 0x11
    mov rax, [rip+cc_input_slots+24]
    call [rax]
    test ax, ax
    jns 8f
    mov r8d, 16
    xor r9d, r9d
    jmp 4b
8:  mov eax, [rsp+0x28]
9:  add rsp, 0x30
    pop rbx
    ret
.p2align 4
// Backspace in a text field (rcx).
cc_input_back:
    mov r10, [rip+cc_input_slots+48]
    cmp qword ptr [rcx+r10], 0
    jne 1f
    mov r10, [rip+cc_input_slots+32]
    mov byte ptr [r10+4], 1
1:  jmp [rip+cc_input_slots+40]
.p2align 3
cc_input_slots: .fill 7, 8, 0
cc_input_end:
"#
);
extern "C" {
    fn cc_input();
    fn cc_input_peek();
    fn cc_input_back();
    static cc_input_slots: u8;
    static cc_input_end: u8;
}
fn at(p: *const u8) -> usize {
    p as usize - cc_input as *const () as usize
}
fn parts() -> [usize; 3] {
    [cc_input as *const () as _, cc_input_peek as *const () as _, cc_input_back as *const () as _].map(at)
}
/// `functions`: the four of Windows', and Discord's. `length`: where a text field has it.
fn fill(functions: [usize; 5], length: u8, calls: Vec<(Patch, usize)>) -> Extension {
    let (n, slots) = (at(&raw const cc_input_end), at(&raw const cc_input_slots));
    let mut code = unsafe { std::slice::from_raw_parts(cc_input as *const () as *const u8, n) }.to_vec();
    code[slots + 48] = length;
    Extension::hooks(code, slots + 32, functions.iter().enumerate().map(|(i, f)| (slots + [0, 8, 16, 24, 40][i], *f)).collect(), calls)
}

pub fn find(pe: &Pe) -> Result<Extension> {
    let one = |what: &str, r: &str| -> Result<usize> {
        match pe.code_matches(&Regex::new(&format!("(?s-u){r}"))?)?[..] {
            [a] => Ok(a),
            ref l => bail!("input: {} places {what}", l.len()),
        }
    };
    // mov rcx, rsi; three zeros; call r14. Then keys are looked at first.
    let ask = one(
        "take messages",
        r"\x48\x89\xf1\x31\xd2\x45\x31\xc0\x45\x31\xc9\x41\xff\xd6\x48\x8b\x4d.\x4c\x8b\xa9....\x85\xc0\x0f\x84....\x8b\x45.\x83\xe0\xfb\x3d\x00\x01\x00\x00",
    )?;
    // The same with rdi and r12, and only for input.
    let peek = one(
        "take input",
        r"\xc7\x44\x24\x20\x01\x00\x07\x04\x48\x89\xf9\x31\xd2\x45\x31\xc0\x45\x31\xc9\x41\xff\xd4\x85\xc0\x0f\x84....\x8b\x45.\x83\xe0\xfb\x3d\x00\x01\x00\x00",
    )? + 8;
    let import = |n: &str| pe.import(n).with_context(|| format!("input: no {n}"));
    let windows = [import("GetMessageW")?, import("PeekMessageW")?, import("PostThreadMessageW")?, import("GetKeyState")?];
    // Both have the function in a register, which is loaded shortly before.
    for (at, load, f) in [(ask, *b"\x4c\x8b\x35", windows[0]), (peek, *b"\x4c\x8b\x25", windows[1])] {
        let d = pe.bytes(at - 0x60, 0x60).context("input: no code")?;
        let loaded = d
            .windows(7)
            .enumerate()
            .any(|(i, b)| b[..3] == load && (at - 0x60 + i + 7).wrapping_add(i32::from_le_bytes(b[3..].try_into().unwrap()) as isize as usize) == f);
        if !loaded {
            bail!("input: taken differently")
        }
    }
    // Backspace: whether the field's owner does something else (this call), then the text, its length, and what's marked in it.
    let r = r"\x48\x89\xf9\xe8(....)\x90\x84\xc0\x0f\x85....\x0f\xb6\x87....\xf6\xd0\x0f\xb6\xc0\x83\xe0\x01\x4c\x8b\x84\xc7....\x48\x8b\x4f.\x48\x8b\x57([\x00-\x7f])\x4c\x8b\xb7....\x4c\x8b\xbf....\x4d\x85\xff";
    let call = one("handle Backspace", r)? + 3;
    let c = pe.bytes(call - 3, 0x60).context("input: no code")?;
    let length = Regex::new(&format!("^(?s-u){r}"))?.captures(c).context("input: no code")?[2][0];
    let old = pe.bytes(call + 1, 4).context("input: no code")?;
    let owner = (call + 5).wrapping_add(i32::from_le_bytes(old.try_into()?) as isize as usize);
    let [a, b, back] = parts();
    let [w0, w1, w2, w3] = windows;
    let mut x = fill([w0, w1, w2, w3, owner], length, vec![(Patch { what: "input".into(), rva: call + 1, old: old.into(), new: vec![] }, back)]);
    x.instead_of(pe, ask, 14, a)?;
    x.instead_of(pe, peek, 14, b)?;
    Ok(x)
}

/// The left mouse button. `time` is Windows', in milliseconds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Press {
    pub at: (i32, i32),
    pub time: u32,
    pub down: bool,
    pub backspace: bool,
    pub modifier: bool,
}
/// What the thread was told. `None`: Ctrl+, was pressed.
pub fn told(w: usize, l: usize) -> Option<Press> {
    (w & SETTINGS == 0).then_some(Press {
        at: (l as u32 as i32, (l >> 32) as u32 as i32),
        time: (w >> 32) as u32,
        down: w & DOWN != 0,
        backspace: w & BACKSPACE != 0,
        modifier: w & MODIFIER != 0,
    })
}

/// Which press is the second of two, as Windows counts it: by when and where the button went down, not up.
#[derive(Default)]
pub struct Pair(Option<Press>);
impl Pair {
    pub fn second(&mut self, p: Press, within: u32, near: i32) -> bool {
        let two = self.0.is_some_and(|l| p.time.wrapping_sub(l.time) <= within && close(l.at, p.at, near));
        self.0 = (!two).then_some(p);
        two
    }
    pub fn forget(&mut self) {
        self.0 = None
    }
}
pub fn close(a: (i32, i32), b: (i32, i32), near: i32) -> bool {
    (a.0 - b.0).abs() < near && (a.1 - b.1).abs() < near
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::{System::Memory::*, UI::WindowsAndMessaging::*};

    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let x = find(&pe).unwrap();
        let (code, patches) = x.place(0, 0).unwrap();
        assert_eq!(code[at(&raw const cc_input_slots) + 48], 0x40);
        // Three calls, and nothing where the rest of two of them was.
        assert_eq!(patches.iter().map(|p| p.new.len()).sum::<usize>(), 4 + 2 * 14);
    }

    // Stand-ins that destroy every register they may, like in clicks.rs. What's asked for is handed out by `NEXT`.
    core::arch::global_asm!(
        r#"
    .globl cc_input_t_get
    cc_input_t_get: lea rax, [rip+cc_input_do_get]
        jmp cc_reacted_trash
    .globl cc_input_t_key
    cc_input_t_key: lea rax, [rip+cc_input_do_key]
        jmp cc_reacted_trash
    .globl cc_input_t_post
    cc_input_t_post: lea rax, [rip+cc_input_do_post]
        jmp cc_reacted_trash
    .globl cc_input_t_owner
    cc_input_t_owner: lea rax, [rip+cc_input_do_owner]
        jmp cc_reacted_trash
    "#
    );
    extern "C" {
        fn cc_reacted_test(f: usize, regs: *const u64, out: *mut u64);
        fn cc_input_t_get();
        fn cc_input_t_key();
        fn cc_input_t_post();
        fn cc_input_t_owner();
    }
    /// What's asked for next (the message, wParam, lParam), which keys are down, and what was told.
    static NEXT: Mutex<(i32, u32, usize, isize)> = Mutex::new((0, 0, 0, 0));
    static HELD: Mutex<Vec<i32>> = Mutex::new(vec![]);
    static DID: Mutex<Vec<(u32, u32, usize, usize)>> = Mutex::new(vec![]);
    #[no_mangle]
    extern "C" fn cc_input_do_get(m: *mut MSG, h: usize, a: u32, b: u32) -> i32 {
        assert_eq!((h, a, b), (0, 0, 0));
        let (r, message, w, l) = *NEXT.lock().unwrap();
        unsafe {
            (*m).message = message;
            ((*m).wParam, (*m).lParam, (*m).time) = (w, l, 0xF000_0001);
            ((*m).pt.x, (*m).pt.y) = (-5, 700);
        }
        r
    }
    #[no_mangle]
    extern "C" fn cc_input_do_key(k: i32) -> i16 {
        if HELD.lock().unwrap().contains(&k) {
            -127
        } else {
            1
        }
    }
    #[no_mangle]
    extern "C" fn cc_input_do_post(t: u32, m: u32, w: usize, l: usize) -> i32 {
        DID.lock().unwrap().push((t, m, w, l));
        1
    }
    #[no_mangle]
    extern "C" fn cc_input_do_owner(field: usize, cx: usize) -> usize {
        DID.lock().unwrap().push((0, 0, field, cx));
        7
    }

    #[test]
    fn clicks_are_told_and_backspace_stops() {
        let import = |f: unsafe extern "C" fn()| Box::leak(Box::new(f as *const () as usize)) as *const usize as usize;
        let mut x = fill(
            [import(cc_input_t_get), import(cc_input_t_get), import(cc_input_t_post), import(cc_input_t_key), cc_input_t_owner as *const () as usize],
            0x40,
            vec![],
        );
        let mut shared = [42u32, 0];
        x.share(shared.as_mut_ptr() as usize);
        let shared = &raw mut shared;
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), x.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            let b = x.place(0, 0).unwrap().0;
            p.copy_from(b.as_ptr(), b.len());
            let quiet = || shared.cast::<u32>().add(1).read_volatile() & 0xff != 0;
            for part in &parts()[..2] {
                // Answers with what came of the message, and what was told.
                let ask = |r: i32, message: u32, w: usize, l: isize, held: &[i32]| {
                    *NEXT.lock().unwrap() = (r, message, w, l);
                    *HELD.lock().unwrap() = held.into();
                    let mut m: MSG = std::mem::zeroed();
                    let mut regs: [u64; 17] = std::array::from_fn(|i| 0x1111 * (i as u64 + 1));
                    // rsi and rdi.
                    (regs[4], regs[5]) = (&raw mut m as u64, &raw mut m as u64);
                    let mut out = regs;
                    cc_reacted_test(p as usize + part, regs.as_ptr(), out.as_mut_ptr());
                    assert_eq!(out[1..], regs[1..]);
                    assert_eq!(out[0] as i32, r);
                    ((&raw const m.message).read_volatile(), std::mem::take(&mut *DID.lock().unwrap()))
                };
                let pt = 700usize << 32 | 0xffff_fffb;
                let press = |flags: usize| vec![(42, PRESS, 0xF000_0001 << 32 | flags, pt)];
                assert_eq!(ask(1, WM_LBUTTONDOWN, 1, 0, &[]), (WM_LBUTTONDOWN, press(DOWN)));
                assert_eq!(ask(1, WM_LBUTTONDBLCLK, 1 | 4, 0, &[]), (WM_LBUTTONDBLCLK, press(DOWN | 4)));
                assert_eq!(ask(1, WM_LBUTTONUP, 8, 0, &[]), (WM_LBUTTONUP, press(8)));
                assert!(!quiet());
                // Nothing came, an error, and what's none of ours.
                for (r, m) in [(0, WM_LBUTTONDOWN), (-1, WM_LBUTTONDOWN), (1, WM_MOUSEMOVE), (1, WM_RBUTTONDOWN), (1, WM_KEYUP), (1, WM_CHAR)] {
                    assert_eq!(ask(r, m, 8, 1 << 30, &[8, 0x11]), (m, vec![]))
                }
                let (first, again) = (1, 1 << 30 | 1);
                // Backspace repeats as ever while there's text.
                assert_eq!(ask(1, WM_KEYDOWN, 8, first, &[8]).0, WM_KEYDOWN);
                assert_eq!(ask(1, WM_KEYDOWN, 8, again, &[8]).0, WM_KEYDOWN);
                // From a click on it doesn't, until it's pressed anew. Other keys go on.
                assert_eq!(ask(1, WM_LBUTTONDOWN, 1, 0, &[8]).1, press(DOWN | BACKSPACE));
                assert!(quiet());
                assert_eq!(ask(1, WM_KEYDOWN, 8, again, &[8]), (WM_NULL, vec![]));
                assert_eq!(ask(1, WM_KEYDOWN, 0x41, again, &[8]).0, WM_KEYDOWN);
                assert_eq!(ask(1, WM_KEYDOWN, 8, first, &[8]).0, WM_KEYDOWN);
                assert!(!quiet());
                // The same once a field is empty.
                for (len, stops) in [(3u64, false), (0, true)] {
                    let mut field = [9u64; 16];
                    field[8] = len;
                    let f: extern "C" fn(*const u64, usize) -> usize = std::mem::transmute(p as usize + parts()[2]);
                    assert_eq!(f(field.as_ptr(), 5), 7);
                    assert_eq!(std::mem::take(&mut *DID.lock().unwrap()), [(0, 0, field.as_ptr() as usize, 5)]);
                    assert_eq!((quiet(), ask(1, WM_KEYDOWN, 8, again, &[8]).0), (stops, if stops { WM_NULL } else { WM_KEYDOWN }));
                }
                ask(1, WM_KEYDOWN, 8, first, &[8]);
                // Ctrl+, opens the settings; a comma doesn't.
                assert_eq!(ask(1, WM_KEYDOWN, 0xbc, first, &[0x11]).1, [(42, PRESS, SETTINGS, 0)]);
                assert_eq!(ask(1, WM_KEYDOWN, 0xbc, first, &[]).1, []);
                // Nobody to tell yet.
                shared.cast::<u32>().write_volatile(0);
                assert_eq!(ask(1, WM_LBUTTONDOWN, 1, 0, &[]).1, []);
                shared.cast::<u32>().write_volatile(42);
            }
        }
        assert_eq!(told(SETTINGS, 0), None);
        let p = told(0xF000_0001 << 32 | DOWN | 8, 700 << 32 | 0xffff_fffb).unwrap();
        assert_eq!(p, Press { at: (-5, 700), time: 0xF000_0001, down: true, backspace: false, modifier: true });
    }
    #[test]
    fn two_presses_make_a_double_click() {
        let p = |time, x| Press { at: (x, 9), time, down: true, backspace: false, modifier: false };
        let mut d = Pair::default();
        let mut second = |time, x| d.second(p(time, x), 500, 5);
        assert_eq!(
            [second(100, 0), second(600, 4), second(700, 4), second(1201, 4), second(1300, 9), second(1301, 9)],
            [false, true, false, false, false, true]
        );
        // Windows' clock starts over after 49 days.
        assert_eq!([second(u32::MAX - 10, 0), second(20, 0)], [false, true]);
        d.second(p(1, 0), 500, 5);
        d.forget();
        assert!(!d.second(p(2, 0), 500, 5));
    }
}
