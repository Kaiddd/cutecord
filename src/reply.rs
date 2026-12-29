//! NoReplyMention: whether a new reply mentions somebody, decided where Discord decides it.
//!
//! Its Reply (the button, the menu, the shortcut) mentions unless Shift is held. Ours runs just before that is looked at,
//! when Discord knows whose message it is, and tells it another Shift. Everything after that is Discord's own: the
//! @ ON or @ OFF above the message box, and clicking it. Who's listed is in memory shared with cutecord.
use crate::{
    launch,
    scan::{Patch, Pe},
    settings::Settings,
    sidebar::Extension,
    state::State,
};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::collections::{HashMap, HashSet};

/// The shared memory: +0 on, +1 whether listed people are the ones to ping, +2 whether Shift is the other way round,
/// +8 the message for which Shift doesn't count; then what's known (key, value): 1 for people and for members of a
/// server who are listed, and the server a channel is in.
pub const ROOM: usize = TABLE + SLOTS * 16;
const PLAIN: usize = 8;
const TABLE: usize = 0x1000;
const SLOTS: usize = 1 << 16;
const NEAR: usize = 64;
const HASH: u64 = 0x9E37_79B9_7F4A_7C15;

// In place of a call that drops the message's row (rcx), with registers that keep their values: r14 is whether Shift
// is held, r15 the author, rdi the message, rsi points to where the pane is. Only r14 is changed.
// The slots: the shared memory, Discord's function, where the channel is in the pane.
core::arch::global_asm!(
    r#"
.globl cc_reply
.globl cc_reply_slots
.globl cc_reply_end
.p2align 4
cc_reply:
    mov r10, [rip+cc_reply_slots]
    cmp byte ptr [r10], 0
    je 9f
    cmp [r10+8], rdi
    jne 2f
    mov qword ptr [r10+8], 0
    xor r14d, r14d
2:  mov rax, r15
    call 5f
    mov r9, rax
    mov rax, [rsi]
    mov r11, [rip+cc_reply_slots+16]
    mov rax, [rax+r11]
    call 5f
    test rax, rax
    je 3f
    movabs r11, 0x9E3779B97F4A7C15
    imul r11, r15
    xor rax, r11
    call 5f
    or r9, rax
// r8d: whether this one is to be pinged
3:  xor r8d, r8d
    test r9, r9
    setne r8b
    cmp [r10+1], r8b
    sete r8b
    movzx eax, r14b
    xor eax, 1
    and eax, r8d
    cmp byte ptr [r10+2], 0
    je 4f
    movzx eax, r14b
    xor eax, r8d
4:  xor eax, 1
    mov r14d, eax
9:  jmp [rip+cc_reply_slots+8]
// What's known about rax. Changes only rax, rdx, r8 and r11.
5:  test rax, rax
    je 8f
    movabs rdx, 0x9E3779B97F4A7C15
    imul rdx, rax
    shr rdx, 48
    mov r8d, 64
6:  mov r11d, edx
    shl r11, 4
    cmp [r10+r11+0x1000], rax
    je 7f
    cmp qword ptr [r10+r11+0x1000], 0
    je 8f
    inc edx
    and edx, 0xffff
    dec r8d
    jne 6b
8:  xor eax, eax
    ret
7:  mov rax, [r10+r11+0x1008]
    ret
.p2align 3
cc_reply_slots: .fill 3, 8, 0
cc_reply_end:
"#
);
extern "C" {
    fn cc_reply();
    static cc_reply_slots: u8;
    static cc_reply_end: u8;
}

fn code() -> (Vec<u8>, usize) {
    let at = |p: *const u8| p as usize - cc_reply as *const () as usize;
    unsafe { (std::slice::from_raw_parts(cc_reply as *const () as *const u8, at(&raw const cc_reply_end)).to_vec(), at(&raw const cc_reply_slots)) }
}

/// Where the row is dropped, and where the channel is in the pane.
fn place(pe: &Pe) -> Result<(usize, u8)> {
    // (&(&the pane, ..), what to do, message, whether Shift is held): mov r15, [rcx]; cmp dword [r15], 1; jne;
    // mov r14d, r9d; mov rdi, r8; mov r12d, edx; mov rsi, rcx; mov rbx, [r15 + channel]
    let head = Regex::new(r"(?s-u)\x4c\x8b\x39\x41\x83\x3f\x01\x0f\x85....\x45\x89\xce\x4c\x89\xc7\x41\x89\xd4\x48\x89\xce\x49\x8b\x5f([\x00-\x7f])")?;
    // A copy of the row, the author's id, and dropping it: call copy; mov rax, [rbx + message]; mov r15, [rax + author]; mov rcx, rbx; call
    let row = Regex::new(r"(?s-u)\x48\x89\xd9\xe8....\x48\x8b\x83....\x4c\x8b\x78.\x48\x89\xd9(\xe8)....\x90")?;
    // Whether it's yours: sete r15b; lea rcx, [..]; call; nop; and no mention then or with Shift: or r14b, r15b; xor r14b, 1;
    // or bl, r15b; not bl; and bl, 1; mov rcx, rsi; mov rdx, rdi; mov r8d, r14d; mov r9d, ebx; call
    let end = Regex::new(
        r"(?s-u)\x41\x0f\x94\xc7\x48\x8d\x8d....\xe8....\x90\x45\x08\xfe\x41\x80\xf6\x01\x44\x08\xfb\xf6\xd3\x80\xe3\x01\x48\x89\xf1\x48\x89\xfa\x45\x89\xf0\x41\x89\xd9\xe8",
    )?;
    let mut all = vec![];
    for f in pe.users_of(b"message-actions")? {
        let (a, z) = pe.function_range(f)?;
        let d = pe.bytes(a, z - a).context("no code")?;
        let once = |r: &Regex| {
            let mut c = r.captures_iter(d);
            c.next().filter(|_| c.next().is_none())
        };
        if let (Some(h), Some(r), Some(e)) = (once(&head), once(&row), once(&end)) {
            let call = r.get(1).unwrap().start();
            if h.get(0).unwrap().end() < call && call < e.get(0).unwrap().start() {
                all.push((a + call, h[1][0]))
            }
        }
    }
    if let [x] = all[..] {
        Ok(x)
    } else {
        bail!("found {} places that start a reply", all.len())
    }
}

pub fn find(pe: &Pe) -> Result<Extension> {
    let (call, channel) = place(pe).context("replies")?;
    let (mut code, slots) = code();
    code[slots + 16] = channel;
    let old = pe.bytes(call + 1, 4).context("code")?;
    let to = (call + 5).wrapping_add(i32::from_le_bytes(old.try_into()?) as isize as usize);
    Ok(Extension::hooks(code, slots, vec![(slots + 8, to)], vec![(Patch { what: "replies".into(), rva: call + 1, old: old.into(), new: vec![] }, 0)]))
}

/// What's in the shared memory. `at` is 0 without the hook.
#[derive(Default)]
pub struct Replies {
    at: usize,
    pid: u32,
    used: HashSet<usize>,
    known: HashMap<u64, (usize, u64)>,
    look: [u8; 3],
    lists: (Vec<String>, Vec<String>),
    channels: usize,
}

impl Replies {
    pub fn new(at: usize, pid: u32) -> Self {
        Self { at, pid, ..Default::default() }
    }
    pub fn on(&self) -> bool {
        self.at != 0
    }
    /// What has to be written where, so that this is all that's known.
    fn set(&mut self, want: &HashMap<u64, u64>) -> Vec<(usize, [u8; 16])> {
        let gone: Vec<(u64, u64)> = self.known.iter().filter(|(k, v)| v.1 != 0 && !want.contains_key(k)).map(|(k, _)| (*k, 0)).collect();
        want.iter()
            .map(|(k, v)| (*k, *v))
            .chain(gone)
            .filter_map(|(key, value)| {
                let slot = match self.known.get(&key) {
                    Some((_, v)) if *v == value => return None,
                    Some((s, _)) => *s,
                    None if key == 0 => return None,
                    None => {
                        let h = (key.wrapping_mul(HASH) >> 48) as usize;
                        (0..NEAR).map(|i| (h + i) % SLOTS).find(|s| !self.used.contains(s))?
                    }
                };
                self.used.insert(slot);
                self.known.insert(key, (slot, value));
                let mut b = [0; 16];
                b[..8].copy_from_slice(&key.to_le_bytes());
                b[8..].copy_from_slice(&value.to_le_bytes());
                Some((TABLE + slot * 16, b))
            })
            .collect()
    }
    /// Writes what changed since the last time. Comes before the role colours, which take the list of changed members.
    pub fn update(&mut self, st: &State, s: &Settings) {
        if self.at == 0 {
            return;
        }
        let l = look(s);
        let lists = self.lists.0 != s.reply_ping_users || self.lists.1 != s.reply_ping_roles;
        if lists || !s.reply_ping_roles.is_empty() && (!st.recolor.is_empty() || st.channel_guild.len() != self.channels) {
            self.lists = (s.reply_ping_users.clone(), s.reply_ping_roles.clone());
            self.channels = st.channel_guild.len();
            for (o, b) in self.set(&listed(st, s)) {
                launch::poke(self.pid, self.at + o, &b)
            }
        }
        if l != self.look {
            self.look = l;
            launch::poke(self.pid, self.at, &l)
        }
    }
    /// The next reply to this message is one without Shift, whether it's held or not. 0: none.
    pub fn plain(&self, message: u64) {
        if self.at != 0 {
            launch::poke(self.pid, self.at + PLAIN, &message.to_le_bytes())
        }
    }
}
fn look(s: &Settings) -> [u8; 3] {
    [s.plugins.no_reply_mention, s.reply_ping_listed, s.inverse_shift_reply].map(|x| x as u8)
}

/// Everybody on the lists. Roles only matter in their server, so for those it's also where the channels are.
fn listed(st: &State, s: &Settings) -> HashMap<u64, u64> {
    let id = |t: &str| t.parse::<u64>().unwrap_or(0);
    let mut out: HashMap<u64, u64> = s.reply_ping_users.iter().map(|u| (id(u), 1)).collect();
    if s.reply_ping_roles.is_empty() {
        return out;
    }
    let mut servers = HashSet::new();
    for ((g, u), r) in &st.member_roles {
        if r.iter().any(|r| s.reply_ping_roles.contains(r)) {
            servers.insert(&**g);
            out.insert(id(u).wrapping_mul(HASH) ^ id(g), 1);
        }
    }
    out.extend(st.channel_guild.iter().filter(|(_, g)| servers.contains(&***g)).map(|(c, g)| (id(c), id(g))));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::arch::asm;

    // Discord's function: keeps its argument, and leaves nothing in the registers it may change.
    core::arch::global_asm!(
        r#"
    .globl cc_reply_stand
    cc_reply_stand:
        mov [rbx], rcx
        lea rax, [rsp+8]
        and eax, 15
        mov [rbx+8], rax
        movabs rax, 0xdeadbeefdeadbeef
        mov rcx, rax
        mov rdx, rax
        mov r8, rax
        mov r9, rax
        mov r10, rax
        mov r11, rax
        ret
    "#
    );
    extern "C" {
        static cc_reply_stand: u8;
    }

    struct Code {
        at: *mut u8,
        room: Vec<u64>,
    }
    impl Code {
        fn new() -> Self {
            use windows_sys::Win32::System::Memory::*;
            let (mut c, slots) = code();
            let room = vec![0u64; ROOM / 8];
            for (i, n) in [room.as_ptr() as u64, &raw const cc_reply_stand as u64, 8].iter().enumerate() {
                c[slots + i * 8..][..8].copy_from_slice(&n.to_le_bytes())
            }
            unsafe {
                let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
                std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
                Self { at, room }
            }
        }
        fn write(&mut self, o: usize, b: &[u8]) {
            unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), (self.room.as_mut_ptr() as *mut u8).add(o), b.len()) }
        }
        /// Whether Discord mentions somebody in a reply.
        fn mentions(&self, author: u64, channel: u64, shift: bool) -> bool {
            let pane = [1u64, channel];
            let cx = [pane.as_ptr() as u64];
            let mut seen = [0u64; 2];
            let mut r = [0xabcd_ef00 | shift as u64, author, 77, cx.as_ptr() as u64, 0x5151, 0x5252];
            let want = [author, 77, cx.as_ptr() as u64, 0x5151, 0x5252];
            unsafe {
                asm!("push rbx", "push rbp", "mov rbx, rcx", "mov rbp, rsp", "and rsp, -16", "sub rsp, 32", "mov ecx, 0x1234", "call rax", "mov rsp, rbp", "pop rbp", "pop rbx",
                    inout("r14") r[0], inout("r15") r[1], inout("rdi") r[2], inout("rsi") r[3], inout("r12") r[4], inout("r13") r[5],
                    inout("rax") self.at => _, inout("rcx") seen.as_mut_ptr() => _, out("rdx") _, out("r8") _, out("r9") _, out("r10") _, out("r11") _);
            }
            assert_eq!((seen, &r[1..]), ([0x1234, 0], &want[..]));
            // or r14b, own; xor r14b, 1
            let no = r[0] as u8;
            assert!(no < 2);
            no ^ 1 == 1
        }
    }

    const BOB: u64 = 175_928_847_299_117_063;
    const HERE: u64 = 1_200_000_000_000_000_001;
    fn state() -> State {
        let mut st = State::default();
        for (c, g) in [(HERE, 9), (HERE + 1, 8)] {
            st.channel_guild.insert(c.to_string(), g.to_string());
        }
        for (g, u, r) in [("9", BOB, "5"), ("8", BOB, "6"), ("8", 3, "7")] {
            st.member_roles.insert((g.into(), u.to_string()), vec!["4".into(), r.into()]);
        }
        st
    }
    /// What Vencord's `shouldMention` says.
    fn vencord(s: &Settings, listed: bool, shift: bool) -> bool {
        let exempt = if s.reply_ping_listed { listed } else { !listed };
        if s.inverse_shift_reply {
            shift != exempt
        } else {
            !shift && exempt
        }
    }

    #[test]
    fn replies_mention_whom_vencord_mentions() {
        let (mut c, mut r, st) = (Code::new(), Replies::default(), state());
        let mut s = Settings::default();
        // Off: as Discord has it.
        for shift in [false, true] {
            assert_eq!(c.mentions(BOB, HERE, shift), !shift)
        }
        s.plugins.no_reply_mention = true;
        let lists: [(&[u64], &[&str], [bool; 4]); 6] = [
            (&[], &[], [false; 4]),
            (&[BOB], &[], [true, true, true, false]),
            (&[], &["5"], [true, false, false, false]),
            (&[], &["6", "7"], [false, true, false, false]),
            (&[3], &["5"], [true, false, false, true]),
            (&[], &["4"], [true, true, false, false]),
        ];
        for (users, roles, listed_) in lists {
            (s.reply_ping_users, s.reply_ping_roles) = (users.iter().map(u64::to_string).collect(), roles.iter().map(|r| r.to_string()).collect());
            for (o, b) in r.set(&listed(&st, &s)) {
                c.write(o, &b)
            }
            for (ping, inverse, shift) in (0..8).map(|n| (n & 1 != 0, n & 2 != 0, n & 4 != 0)) {
                (s.reply_ping_listed, s.inverse_shift_reply) = (ping, inverse);
                c.write(0, &look(&s));
                // Bob in both servers and in a channel nobody knows, then somebody else there.
                for ((who, ch), on) in [(BOB, HERE), (BOB, HERE + 1), (BOB, 12), (3, HERE)].into_iter().zip(listed_) {
                    assert_eq!(c.mentions(who, ch, shift), vencord(&s, on, shift), "{users:?} {roles:?} {ping} {inverse} {shift} {who} {ch}")
                }
            }
        }
    }
    #[test]
    fn shift_does_not_count_once_for_one_message() {
        let mut c = Code::new();
        let mut s = Settings::default();
        s.plugins.no_reply_mention = true;
        s.reply_ping_listed = false;
        c.write(0, &look(&s));
        c.write(PLAIN, &78u64.to_le_bytes());
        assert!(!c.mentions(BOB, HERE, true));
        c.write(PLAIN, &77u64.to_le_bytes());
        assert!(c.mentions(BOB, HERE, true));
        assert!(!c.mentions(BOB, HERE, true) && c.mentions(BOB, HERE, false));
    }
    #[test]
    fn many_people_and_nobody_twice() {
        let (mut c, mut r) = (Code::new(), Replies::default());
        let mut s = Settings::default();
        s.plugins.no_reply_mention = true;
        c.write(0, &look(&s));
        let all: HashMap<u64, u64> = (0..20_000).map(|i| (BOB + (i << 22), 1)).collect();
        for (o, b) in r.set(&all) {
            c.write(o, &b)
        }
        assert!(r.set(&all).is_empty());
        for i in (0..20_000).step_by(83) {
            assert!(c.mentions(BOB + (i << 22), HERE, false) && !c.mentions(BOB + (i << 22) + 1, HERE, false))
        }
        let one = HashMap::from([(BOB, 1)]);
        let gone = r.set(&one);
        assert_eq!(gone.len(), 19_999);
        for (o, b) in gone {
            c.write(o, &b)
        }
        assert!(c.mentions(BOB, HERE, false) && !c.mentions(BOB + (83 << 22), HERE, false));
        assert!(r.set(&HashMap::from([(BOB, 1), (0, 1)])).is_empty());
    }
    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        println!("{:x?}", place(&pe).unwrap());
        let mut x = find(&pe).unwrap();
        x.share(0x7000_0000_0000);
        let (b, p) = x.place(pe.base, pe.base + 0x3000_0000).unwrap();
        assert_eq!(p.len(), 1);
        // For running it in an emulator.
        if let Some(to) = std::env::var_os("CUTECORD_TEST_OUT") {
            std::fs::write(to, serde_json::json!({ "code": b, "patches": p }).to_string()).unwrap();
        }
    }
}
