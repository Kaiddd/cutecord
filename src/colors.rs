//! RoleColorEverywhere: names in their role's colour, drawn by Discord itself.
//!
//! Each place gets our code in place of two calls Discord makes there: one that looks up the member (or role) the
//! place is about, to remember who that is, and one that is told a colour, to tell it another. Mentions know who
//! they are about, but not in which server; that's the one on screen. The colours are in memory shared with cutecord.
use crate::{launch, scan::{Patch, Pe}, settings::Settings, sidebar::Extension, state::{Json, State}};
use anyhow::{bail, Context, Result};
use regex::bytes::Regex;
use std::collections::{HashMap, HashSet};

/// The shared memory: which places are on, the server on screen, who each place is about, then the colours (key,
/// 0xrrggbbaa).
pub const ROOM: usize = TABLE + SLOTS * 16;
const GUILD: usize = 8;
const TABLE: usize = 0x1000;
const SLOTS: usize = 1 << 17;
const NEAR: usize = 64;
const HASH: u64 = 0x9E37_79B9_7F4A_7C15;

// Everything here ends in a jump to Discord's function with its arguments as they were, except for the colour.
// The slots: the shared memory, then Discord's functions in the order they're used here, then what makes the colours
// of a role's mention in the message box, what makes a colour for that, where the id is in a user, and which kind of
// text colour is one of your own.
core::arch::global_asm!(r#"
.globl cc_role
.globl cc_role_voter
.globl cc_role_reactor
.globl cc_role_voice
.globl cc_role_header
.globl cc_role_voter_text
.globl cc_role_reactor_text
.globl cc_role_voice_color
.globl cc_role_header_color
.globl cc_role_mention_back
.globl cc_role_mention_color
.globl cc_role_box
.globl cc_role_box_hovered
.globl cc_role_slots
.globl cc_role_end
.p2align 4
cc_role:
// Who: (.., user, whether there's a server, server)
cc_role_voter:
    mov rax, rdx
    lea r10, [rip+cc_role_slots+8]
    mov r11d, 4
    jmp 2f
// (.., the user's data, whether there's a server, server)
cc_role_reactor:
    mov rax, [rip+cc_role_slots+120]
    mov rax, [rdx+rax]
    lea r10, [rip+cc_role_slots+16]
    mov r11d, 3
    jmp 2f
// (.., .., whether there's a server, server, user)
cc_role_voice:
    mov rax, [rsp+0x28]
    lea r10, [rip+cc_role_slots+24]
    mov r11d, 2
2:  push rcx
    movabs rcx, 0x9E3779B97F4A7C15
    imul rax, rcx
    xor rax, r9
    test r8b, 1
    jne 3f
    xor eax, eax
3:  mov rcx, [rip+cc_role_slots]
    mov [rcx+r11*8+16], rax
    pop rcx
    jmp [r10]
// (name of the group, its length): a role's id, or something else
cc_role_header:
    push rcx
    push rdx
    xor eax, eax
2:  test rdx, rdx
    je 4f
    movzx r10d, byte ptr [rcx]
    sub r10d, 0x30
    cmp r10d, 9
    ja 3f
    lea rax, [rax+rax*4]
    lea rax, [r10+rax*2]
    inc rcx
    dec rdx
    jmp 2b
3:  xor eax, eax
4:  pop rdx
    pop rcx
    mov r10, [rip+cc_role_slots]
    mov [r10+24], rax
    jmp [rip+cc_role_slots+32]
// Texts: (style, kind of colour, colour)
cc_role_voter_text:
    mov r11d, 4
    lea r10, [rip+cc_role_slots+40]
    jmp 2f
cc_role_reactor_text:
    mov r11d, 3
    lea r10, [rip+cc_role_slots+48]
2:  push r10
    call 6f
    pop r10
    je 3f
    mov r8d, eax
    mov edx, [rip+cc_role_slots+128]
3:  jmp [r10]
// (.., colour)
cc_role_voice_color:
    mov r11d, 2
    call 6f
    cmovne edx, eax
    jmp [rip+cc_role_slots+56]
cc_role_header_color:
    mov r11d, 1
    call 6f
    cmovne edx, eax
    jmp [rip+cc_role_slots+64]
cc_role_mention_back:
    call 5f
    cmovne edx, eax
    jmp [rip+cc_role_slots+72]
cc_role_mention_color:
    call 5f
    cmovne edx, eax
    jmp [rip+cc_role_slots+80]
// In the message box: (what's to have the colours of the mention of r12, app). Discord has other colours for one that's
// pointed at. With a colour, it's made by what does it for roles: (.., whether there's a colour and which, pointed at, app).
cc_role_box:
    xor r8d, r8d
    lea r9, [rip+cc_role_slots+88]
    jmp 2f
cc_role_box_hovered:
    mov r8d, 1
    lea r9, [rip+cc_role_slots+96]
2:  xor eax, eax
    mov r10, [rip+cc_role_slots]
    cmp byte ptr [r10], 0
    je 3f
    cmp qword ptr [r10+8], 0
    je 3f
    movabs rax, 0x9E3779B97F4A7C15
    imul rax, r12
    xor rax, [r10+8]
    call 7f
    jne 4f
3:  jmp [r9]
4:  sub rsp, 0x58
    mov [rsp+0x40], rcx
    mov [rsp+0x48], rdx
    mov [rsp+0x50], r8
    mov dword ptr [rsp+0x20], 1
    lea rcx, [rsp+0x24]
    mov edx, eax
    call [rip+cc_role_slots+112]
    mov rcx, [rsp+0x40]
    lea rdx, [rsp+0x20]
    mov r8, [rsp+0x50]
    mov r9, [rsp+0x48]
    call [rip+cc_role_slots+104]
    add rsp, 0x58
    ret
// The colour (eax, not zero if there is one) of the mention in r12.
5:  xor eax, eax
    cmp qword ptr [r12+16], 6
    jne 4f
    mov r10, [rip+cc_role_slots]
    cmp byte ptr [r10], 0
    je 4f
    cmp qword ptr [r10+8], 0
    je 4f
    movabs rax, 0x9E3779B97F4A7C15
    imul rax, [r12+24]
    xor rax, [r10+8]
    jmp 7f
// The colour of who place r11 is about.
6:  xor eax, eax
    mov r10, [rip+cc_role_slots]
    cmp byte ptr [r10+r11], 0
    je 4f
    mov rax, [r10+r11*8+16]
7:  test rax, rax
    je 4f
    push rcx
    push rdx
    movabs rcx, 0x9E3779B97F4A7C15
    imul rcx, rax
    shr rcx, 47
    mov edx, 64
2:  mov r11, rcx
    shl r11, 4
    mov r11, [r10+r11+0x1000]
    cmp r11, rax
    je 3f
    test r11, r11
    je 8f
    inc ecx
    and ecx, 0x1ffff
    dec edx
    jne 2b
8:  xor eax, eax
    jmp 9f
3:  shl rcx, 4
    mov eax, [r10+rcx+0x1008]
9:  pop rdx
    pop rcx
4:  test eax, eax
    ret
.p2align 3
cc_role_slots: .fill 17, 8, 0
cc_role_end:
"#);
extern "C" {
    fn cc_role(); fn cc_role_voter(); fn cc_role_reactor(); fn cc_role_voice(); fn cc_role_header(); fn cc_role_voter_text(); fn cc_role_reactor_text();
    fn cc_role_voice_color(); fn cc_role_header_color(); fn cc_role_mention_back(); fn cc_role_mention_color(); fn cc_role_box(); fn cc_role_box_hovered();
    static cc_role_slots: u8; static cc_role_end: u8;
}
/// Our code by the slot of the function of Discord's it ends in.
const PARTS: [unsafe extern "C" fn(); 12] = [cc_role_voter, cc_role_reactor, cc_role_voice, cc_role_header, cc_role_voter_text, cc_role_reactor_text, cc_role_voice_color, cc_role_header_color, cc_role_mention_back, cc_role_mention_color, cc_role_box, cc_role_box_hovered];
const ROLE: usize = 13;
const COLOR: usize = 14;
const ID: usize = 15;
const OWN: usize = 16;

fn at(p: *const u8) -> usize { p as usize - cc_role as *const () as usize }
fn code() -> (Vec<u8>, usize) { unsafe { (std::slice::from_raw_parts(cc_role as *const () as *const u8, at(&raw const cc_role_end)).to_vec(), at(&raw const cc_role_slots)) } }

/// What was found for one place: the calls (which part of ours, where the call is), numbers for the slots, and functions for them.
type Place = (Vec<(usize, usize)>, Vec<(usize, usize)>, Vec<(usize, usize)>);

struct Look<'a> { pe: &'a Pe }
impl<'a> Look<'a> {
    fn body(&self, f: usize) -> Result<(usize, &'a [u8])> { let (a, z) = self.pe.function_range(f)?; Ok((a, self.pe.bytes(a, z - a).context("no code")?)) }
    /// The only match in the functions: where the match ends, and what its groups are.
    fn one(&self, fs: &[usize], re: &str, what: &str) -> Result<(usize, Vec<&'a [u8]>)> {
        let (re, mut v) = (Regex::new(&format!("(?s-u){re}"))?, vec![]);
        for f in fs { let (a, d) = self.body(*f)?; for c in re.captures_iter(d) { v.push((a + c.get(0).unwrap().end(), c.iter().skip(1).flatten().map(|g| g.as_bytes()).collect())) } }
        v.sort(); v.dedup();
        if v.len() != 1 { bail!("found {} {what}", v.len()) }
        Ok(v.remove(0))
    }
    /// The same for a match that ends with the first byte of a call: where that is.
    fn call(&self, fs: &[usize], re: &str, what: &str) -> Result<usize> { Ok(self.one(fs, &format!(r"{re}\xe8"), what)?.0 - 1) }
    fn target(&self, call: usize) -> Result<usize> { Ok((call + 5).wrapping_add(number(self.pe.bytes(call + 1, 4).context("no call")?) as i32 as isize as usize)) }

    /// Text can have a colour of its own; which kind of colour that is.
    fn own(&self, text: usize) -> Result<usize> {
        let (a, d) = self.body(text)?;
        let mut v: Vec<usize> = vec![];
        for i in memchr::memchr_iter(0xe8, d).filter(|i| i + 5 <= d.len()) {
            let Ok((b, x)) = self.target(a + i).and_then(|t| self.body(t)) else { continue };
            // mov eax, [rdx + kind]; inc eax; lea rcx, [table]; movsxd rax, [rcx + rax * 4]; add rax, rcx; mov rcx, rdx; jmp rax
            let Some(m) = Regex::new(r"(?s-u)\x8b\x42(.)\xff\xc0\x48\x8d\x0d(....)\x48\x63\x04\x81\x48\x01\xc8\x48\x89\xd1\xff\xe0")?.captures(x) else { continue };
            let table = (b + m.get(2).unwrap().end()).wrapping_add(number(&m[2]) as i32 as isize as usize);
            // mov eax, [rcx + the number after the kind]
            v.extend((1..16).filter(|k| self.pe.bytes(table + k * 4, 4).and_then(|o| self.pe.bytes(table.wrapping_add(number(o) as i32 as isize as usize), 3)) == Some(&[0x8b, 0x41, m[1][0] + 4])).take(1).map(|k| k - 1));
        }
        v.sort(); v.dedup();
        let [k] = v[..] else { bail!("found {} kinds of text colour", v.len()) };
        Ok(k)
    }

    /// Who voted for an answer of a poll.
    fn voters(&self) -> Result<Place> {
        let fs = self.pe.users_of_file("poll_voters.rs")?;
        // mov rdx, user; mov r8, r14; mov r9, rdi: the name in the server; then a text with style 18 and no colour
        let who = self.call(&fs, r"\x4c\x89\xe2\x4d\x89\xf0(?:\x48\x8b\xbd....)?\x49\x89\xf9", "names of voters")?;
        let text = self.call(&[self.pe.function_start(who)?], r"\x66\xb9\x12\x00\x31\xd2\x49\x89.", "texts of voters")?;
        Ok((vec![(0, who), (4, text)], vec![(OWN, self.own(self.target(text)?)?)], vec![]))
    }
    /// Who reacted.
    fn reactors(&self) -> Result<Place> {
        let fs = self.pe.users_of(b"reactor-name")?;
        // lea r15, [r13 + id]; mov rdx, r15
        let id = self.one(&fs, r"\x4d\x8d\x7d(.)\x4c\x89\xfa\xe8", "ids of reactors")?.1[0][0];
        // mov rdx, r13; mov r8, rbx; mov r9, [rbp + server]
        let who = self.call(&fs, r"\x4c\x89\xea\x49\x89\xd8\x4c\x8b\x8d....", "names of reactors")?;
        let text = self.call(&fs, r"\x66\xb9\x13\x00\x31\xd2.{3}", "texts of reactors")?;
        // It may go through a function that's only a jump.
        let mut to = self.target(text)?;
        if self.pe.bytes(to, 1) == Some(&[0xe9]) { to = self.target(to)? }
        Ok((vec![(1, who), (5, text)], vec![(ID, id as usize), (OWN, self.own(to)?)], vec![]))
    }
    /// People in voice in the channel list.
    fn voice(&self) -> Result<Place> {
        // mov r8, [rbp + a]; mov r9, [rbp + a + 8]; mov [rsp + 0x20], rcx; lea rcx, [..]; mov rdx, r12
        let re = r"\x4c\x8b\x85(....)\x4c\x8b\x8d(....)(?:\xb0\x01(?:\x88\x85....)+)?\x48\x89\x4c\x24\x20\x48\x8d\x8d....\x4c\x89\xe2\xe8";
        let (end, g) = self.one(&self.pe.users_of_file("voice_rows.rs")?, re, "members in voice")?;
        if number(g[1]) != number(g[0]) + 8 { bail!("other members in voice") }
        // lea rcx, [r13 + ..]; add rcx, a colour of somebody speaking; jmp; the same for others; mov edx, [rcx]; mov rcx, rax
        let color = self.call(&self.pe.users_of(b"vu-username-text")?, r"\x48\x81\xc1....\xeb.\x49\x8d\x4d.\x48\x81\xc1....\x8b\x11(?:\xc6\x85....\x01)?\x48\x89\xc1", "colours in voice")?;
        Ok((vec![(2, end - 1), (6, color)], vec![], vec![]))
    }
    /// The names of roles in the member list.
    fn headers(&self) -> Result<Place> {
        let mut fs = self.pe.users_of(b"CHANNEL_MEMBERS_A11Y_LABEL")?;
        // The group that isn't a role: mov eax, "memb"; xor eax, [r14]
        fs.retain(|f| self.body(*f).is_ok_and(|(_, d)| memchr::memmem::find(d, b"\xb8memb\x41\x33\x06").is_some()));
        // mov rcx, r14; mov rdx, rbx; mov r8, rsi; mov r9, rax
        let who = self.call(&fs, r"\x48\x83\xc0\x10\x4c\x89\xf1\x48\x89\xda\x49\x89\xf0\x49\x89\xc1", "names of roles")?;
        // mov eax, [rax + colour]; mov [rbp + s], eax; and mov rcx, rax; mov edx, [rbp + s]
        let s = self.one(&fs, r"\x8b\x80....\x89\x45(.)\x89\x45.", "colours of roles")?.1[0][0];
        let color = self.call(&fs, &format!(r"\x48\x89\xc1\x8b\x55\x{s:02x}"), "colours of roles")?;
        Ok((vec![(3, who), (7, color)], vec![], vec![]))
    }
    /// Mentions in messages.
    fn mentions(&self) -> Result<Place> {
        let fs = self.pe.users_of_file(r"discord-desktop-markup/src\chat\tree.rs")?;
        // lea rax, [r12 + 16]; mov rdi, [rax], and which kinds are mentions; Discord's blurple for the background; mov edx, [text]
        let re = concat!(r"\x49\x8d\x44\x24\x10\x48\x8b\x38\x48\x89\xf8\x48\x83\xe8\x02\xb9\x07\x00\x00\x00\x48\x0f\x42\xc1\x48\x83\xf8\x0e\x77.\xb9....\x48\x0f\xa3\xc1\x73.",
            r"(?:\xc6\x85....\x01)?\x48\x8b\x8d....\xba\xff\xf2\x65\x58(\xe8)....\x90.{0,40}?\x89\xc2\xe8....\x90.{0,16}?\x8b\x90....(?:\xc6\x85....\x01)?\x4c\x89\xf9\xe8");
        let (end, _) = self.one(&fs, re, "backgrounds of mentions")?;
        let f = self.pe.function_start(end)?;
        let back = self.call(&[f], r"\xba\xff\xf2\x65\x58", "backgrounds of mentions")?;
        // cmp rax, 4; je: a user's, with mov rsi, [r12 + 24] for the id
        let (at, g) = self.one(&[f], r"\x48\x83\xe8\x02\xb9\x07\x00\x00\x00\x48\x0f\x42\xc1\x48\x83\xf8\x04\x0f\x84(....)", "kinds of mentions")?;
        let user = self.pe.bytes(at.wrapping_add(number(g[0]) as i32 as isize as usize), 0x20).context("no code")?;
        if memchr::memmem::find(user, &[0x49, 0x8b, 0x74, 0x24, 0x18]).is_none() { bail!("other mentions") }
        Ok((vec![(8, back), (9, end - 1)], vec![], vec![]))
    }
    /// People mentioned in the message box. Discord has their roles' mentions in colour there already.
    fn written(&self) -> Result<Place> {
        let fs = self.pe.users_of(b"text-area-user-mention")?;
        // lea rcx, [..]; (mov r14, [app];) mov rdx, r14; call; the same again for one that's pointed at; .. mov rcx, r12; mov rdx, rbx; mov r8, r13: whose it is
        let re = r"\x48\x8d\x8d....(?:\x4c\x8b\xb5....)?\x4c\x89\xf2(\xe8....)(?:\x90)?(?:\x88\x9d....)*\x48\x8d\x8d....\x4c\x89\xf2\xe8....(?:\x90)?.{40,300}?\x4c\x89\xe1\x48\x89\xda\x4d\x89\xe8";
        let whole = self.one(&fs, &format!("({re})"), "people in the message box")?;
        let from = whole.0 - whole.1[0].len();
        let calls: Vec<usize> = Regex::new(r"(?s-u)\x4c\x89\xf2\xe8")?.find_iter(whole.1[0]).map(|m| from + m.end() - 1).take(2).collect();
        let [plain, hovered] = calls[..] else { bail!("people in the message box look different") };
        let (a, b) = (self.target(plain)?, self.target(hovered)?);
        let users = |f: usize| -> Result<HashSet<usize>> { self.pe.callers(f)?.into_iter().map(|c| self.pe.function_start(c)).collect() };
        // cmp dword [rdx], 1; jne; movups xmm0, [rdx + 4]: takes a role's colour, and calls both of these without one
        let is = Regex::new(r"(?s-u)\x83\x3a\x01\x75.\x0f\x10\x42\x04")?;
        let mut role = users(a)?.intersection(&users(b)?).copied().collect::<Vec<_>>();
        role.retain(|f| self.body(*f).is_ok_and(|(_, d)| d.len() < 0x80 && is.is_match(d)));
        let [role] = role[..] else { bail!("found {} kinds of roles in the message box", role.len()) };
        // mov edx, [rax + colour]; lea rcx, [rsp + ..]; call
        let color = self.target(self.call(&[a], r"\x8b\x90....\x48\x8d\x4c\x24.", "colours in the message box")?)?;
        Ok((vec![(10, plain), (11, hovered)], vec![], vec![(ROLE, role), (COLOR, color)]))
    }
}
fn number(b: &[u8]) -> usize { u32::from_le_bytes(b.try_into().unwrap()) as usize }

/// The places that were found, or why each of them wasn't.
fn places(pe: &Pe) -> Vec<(&'static str, Result<Place>)> {
    let l = Look { pe };
    vec![("mentions", l.mentions()), ("mentions in the message box", l.written()), ("member list", l.headers()), ("voice", l.voice()), ("reactors", l.reactors()), ("poll results", l.voters())]
}
/// One missing place doesn't turn off the others.
pub fn find(pe: &Pe) -> Result<Extension> {
    let (mut code, slots) = code();
    let (mut functions, mut calls, mut missing) = (vec![], vec![], vec![]);
    for (name, p) in places(pe) {
        // Not seen working in a client yet.
        if name == "mentions in the message box" && !crate::safe::allowed() { eprintln!("skipped: role colours, {name}: {}", crate::safe::WHY); continue }
        let (c, n, f) = match p { Ok(x) => x, Err(e) => { eprintln!("skipped: role colours, {name}: {e:#}"); missing.push(format!("{name}: {e:#}")); continue } };
        for (slot, n) in n { code[slots + slot * 8..][..8].copy_from_slice(&(n as u64).to_le_bytes()) }
        functions.extend(f.into_iter().map(|(slot, f)| (slots + slot * 8, f)));
        for (part, call) in c {
            functions.push((slots + 8 + part * 8, Look { pe }.target(call)?));
            calls.push((Patch { what: "role colours".into(), rva: call + 1, old: pe.bytes(call + 1, 4).context("code")?.into(), new: vec![] }, at(PARTS[part] as *const () as _)));
        }
    }
    if calls.is_empty() { bail!("role colours: {}", missing.join(", ")) }
    Ok(Extension::hooks(code, slots, functions, calls))
}

fn id(s: &str) -> u64 { s.parse().unwrap_or(0) }
fn member(user: u64, guild: u64) -> u64 { user.wrapping_mul(HASH) ^ guild }

/// What's in the shared memory. `at` is 0 without the hook.
#[derive(Default)]
pub struct Colors { at: usize, pid: u32, used: HashSet<usize>, known: HashMap<u64, (usize, u32)>, guild: u64 }

impl Colors {
    pub fn new(at: usize, pid: u32) -> Self { Self { at, pid, ..Default::default() } }
    /// The shared memory, which logged.rs reads too.
    pub fn at(&self) -> usize { self.at }
    /// Where something has to be written for a colour, if it's new.
    fn set(&mut self, key: u64, color: u32) -> Option<(usize, [u8; 16])> {
        let slot = match self.known.get(&key) {
            Some((_, c)) if *c == color => return None,
            Some((s, _)) => *s,
            None if key == 0 || color == 0 => return None,
            None => {
                let h = (key.wrapping_mul(HASH) >> 47) as usize;
                (0..NEAR).map(|i| (h + i) % SLOTS).find(|s| !self.used.contains(s))?
            }
        };
        self.used.insert(slot);
        self.known.insert(key, (slot, color));
        let mut b = [0; 16];
        b[..8].copy_from_slice(&key.to_le_bytes());
        b[8..12].copy_from_slice(&color.to_le_bytes());
        Some((TABLE + slot * 16, b))
    }
    /// Writes what changed since the last time.
    pub fn update(&mut self, st: &mut State) {
        let who = std::mem::take(&mut st.recolor);
        if self.at == 0 { return }
        for (k, c) in changes(&who, st) { if let Some((o, b)) = self.set(k, c) { launch::poke(self.pid, self.at + o, &b) } }
        let guild = id(&st.screen);
        if guild != self.guild { self.guild = guild; launch::poke(self.pid, self.at + GUILD, &guild.to_le_bytes()) }
    }
    pub fn style(&self, s: &Settings) { if self.at != 0 { launch::poke(self.pid, self.at, &look(s)) } }
}
fn look(s: &Settings) -> [u8; 5] { [s.role_chat_mentions, s.role_member_list, s.role_voice_users, s.role_reactors_list, s.role_poll_results].map(|x| (x && s.plugins.role_color_everywhere) as u8) }

/// The keys and colours for (server, user), or for everybody and every role of a server: (server, "").
fn changes(who: &HashSet<(String, String)>, st: &State) -> Vec<(u64, u32)> {
    let mut out = vec![];
    let color = |g: &str, u: &str, r: &[String]| (member(id(u), id(g)), st.guilds.get(g).map_or(0, |x| top(&x.roles, r)));
    let whole: HashSet<&str> = who.iter().filter(|w| w.1.is_empty()).map(|w| &*w.0).collect();
    for g in &whole { if let Some(x) = st.guilds.get(*g) { out.extend(x.roles.keys().map(|r| (id(r), top(&x.roles, std::slice::from_ref(r))))) } }
    if !whole.is_empty() { out.extend(st.member_roles.iter().filter(|(k, _)| whole.contains(&*k.0)).map(|((g, u), r)| color(g, u, r))) }
    for k in who.iter().filter(|w| !whole.contains(&*w.0)) { if let Some(r) = st.member_roles.get(k) { out.push(color(&k.0, &k.1, r)) } }
    out
}
/// The colour of the highest role that has one: 0xrrggbbaa, or 0.
fn top(roles: &HashMap<String, serde_json::Value>, of: &[String]) -> u32 {
    of.iter().filter_map(|r| { let x = roles.get(r)?; let c = x["color"].as_u64().filter(|c| *c != 0)?; Some((x["position"].as_i64().unwrap_or(0), std::cmp::Reverse(id(r)), c)) }).max().map_or(0, |x| (x.2 as u32) << 8 | 0xff)
}
/// The members in READY and READY_SUPPLEMENTAL are in the order of the servers.
pub fn merged(d: &serde_json::Value, st: &mut State) {
    for (g, m) in d.list("guilds").iter().zip(d.list("merged_members")) {
        let Some(g) = g.s("id") else { continue };
        for m in m.as_array().into_iter().flatten() { if let Some(u) = m.s("user_id") { st.note_roles(g, u, m); st.note_member(g, u, m) } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::arch::asm;

    // Stands in for all of Discord's functions: keeps what it was called with.
    core::arch::global_asm!(r#"
    cc_role_test:
        mov rax, [rsp+0x28]
        mov [rbx], rcx
        mov [rbx+8], rdx
        mov [rbx+16], r8
        mov [rbx+24], r9
        mov [rbx+32], rax
        ret
    "#);
    extern "C" { fn cc_role_test(); }

    struct Code(*mut u8);
    impl Code {
        fn new(room: &[u64]) -> Self {
            use windows_sys::Win32::System::Memory::*;
            let (mut c, slots) = code();
            let mut n = [cc_role_test as *const () as u64; 17];
            (n[0], n[ID], n[OWN]) = (room.as_ptr() as u64, 16, 10);
            for (i, n) in n.iter().enumerate() { c[slots + i * 8..][..8].copy_from_slice(&n.to_le_bytes()) }
            unsafe {
                let at = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
                std::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
                Self(at)
            }
        }
        /// Calls one part with five arguments and r12, for what Discord's function gets.
        fn run(&self, part: usize, a: [u64; 5], r12: *const u64) -> [u64; 5] {
            let mut out = [0u64; 5];
            unsafe {
                let f = self.0.add(at(PARTS[part] as *const () as _));
                asm!("push rbx", "push r12", "mov rbx, r15", "mov r12, r13", "mov r13, rsp", "and rsp, -16", "sub rsp, 48", "mov [rsp+0x20], rax", "call r14", "mov rsp, r13", "pop r12", "pop rbx",
                    in("r14") f, in("r15") out.as_mut_ptr(), inout("r13") r12 => _, inout("rax") a[4] => _, inout("rcx") a[0] => _, inout("rdx") a[1] => _, inout("r8") a[2] => _, inout("r9") a[3] => _, out("r10") _, out("r11") _);
            }
            out
        }
    }

    const G: u64 = 1_100_000_000_000_000_001;
    const ALL: [u8; 8] = [1; 8];

    #[test]
    fn every_place_gets_its_own_color() {
        let mut room = vec![0u64; ROOM / 8];
        let mut c = Colors::default();
        let users: Vec<u64> = (1..9000).map(|i| 1_200_000_000_000_000_000 + (i << 22)).collect();
        let mut put = |room: &mut Vec<u64>, k: u64, v: u32| if let Some((o, b)) = c.set(k, v) { for i in 0..2 { room[o / 8 + i] = u64::from_le_bytes(b[i * 8..][..8].try_into().unwrap()) } };
        for (i, u) in users.iter().enumerate() { put(&mut room, member(*u, G), (i as u32 + 1) << 8 | 0xff) }
        put(&mut room, 777, 0xabcdefff);
        room[0] = u64::from_le_bytes(ALL);
        let x = Code::new(&room);
        let color = |i: usize| (i as u64 + 1) << 8 | 0xff;
        for i in [0, 1, 4500, 8998] {
            let u = users[i];
            let data = [0, 0, u];
            assert_eq!(x.run(0, [1, u, 1, G, 5], &0), [1, u, 1, G, 5]);
            assert_eq!(x.run(4, [0x12, 0, 3, 4, 5], &0), [0x12, 10, color(i), 4, 5]);
            let a = [1, data.as_ptr() as u64, 1, G, 5];
            assert_eq!(x.run(1, a, &0), a);
            assert_eq!(x.run(5, [0x13, 0, 3, 4, 5], &0), [0x13, 10, color(i), 4, 5]);
            assert_eq!(x.run(2, [1, 2, 1, G, u], &0), [1, 2, 1, G, u]);
            assert_eq!(x.run(6, [1, 2, 3, 4, 5], &0), [1, color(i), 3, 4, 5]);
        }
        // Not in a server, then somebody without a colour.
        for a in [[1, users[0], 0, G, 5], [1, 99, 1, G, 5]] {
            x.run(0, a, &0);
            assert_eq!(x.run(4, [0x12, 0, 3, 4, 5], &0), [0x12, 0, 3, 4, 5]);
        }
        // Headers of roles, and the others.
        for (name, want) in [("777", 0xabcdefff), ("778", 9), ("online", 9), ("777x", 9), ("", 9)] {
            let a = [name.as_ptr() as u64, name.len() as u64, 3, 4, 5];
            assert_eq!(x.run(3, a, &0), a);
            assert_eq!(x.run(7, [1, 9, 3, 4, 5], &0), [1, want, 3, 4, 5]);
        }
    }
    #[test]
    fn mentions_use_the_server_on_screen() {
        let mut room = vec![0u64; ROOM / 8];
        let mut c = Colors::default();
        let (o, b) = c.set(member(5, G), 0x112233ff).unwrap();
        for i in 0..2 { room[o / 8 + i] = u64::from_le_bytes(b[i * 8..][..8].try_into().unwrap()) }
        let (user, role) = ([0u64, 0, 6, 5], [0u64, 0, 7, 5]);
        for (on, guild, mention, want) in [(1, G, &user, 0x112233ff), (1, G, &role, 9), (1, 0, &user, 9), (1, G + 1, &user, 9), (0, G, &user, 9)] {
            (room[0], room[1]) = (on, guild);
            let x = Code::new(&room);
            for part in [8, 9] { assert_eq!(x.run(part, [1, 9, 3, 4, 5], mention.as_ptr()), [1, want, 3, 4, 5]) }
            // In the message box r12 is the person, and Discord's function for roles gets the colour in memory.
            for part in [10, 11] {
                let a = x.run(part, [1, 9, 3, 4, 5], 5 as *const u64);
                if on == 1 && guild == G { assert_eq!((a[0], a[2], a[3]), (1, part as u64 - 10, 9)); assert!(a[1] > 0x10000) } else { assert_eq!(a[..2], [1, 9]) }
                assert_eq!(x.run(part, [1, 9, 3, 4, 5], 6 as *const u64)[..2], [1, 9]);
            }
        }
    }
    #[test]
    fn the_highest_role_with_a_color_counts() {
        let mut st = State::default();
        st.note_guild(&json!({ "id": "7", "roles": [{ "id": "7", "color": 0, "position": 0 }, { "id": "8", "color": 0x112233, "position": 1 }, { "id": "9", "color": 0x445566, "position": 2 }, { "id": "10", "color": 0, "position": 3 }] }));
        merged(&json!({ "guilds": [{ "id": "7" }], "merged_members": [[{ "user_id": "1", "roles": ["8", "9", "10"] }, { "user_id": "2", "roles": ["10"] }]] }), &mut st);
        let mut c = Colors::default();
        let mut drain = |st: &mut State| { let who = std::mem::take(&mut st.recolor); let mut v: Vec<_> = changes(&who, st).into_iter().filter(|(k, x)| c.set(*k, *x).is_some()).collect(); v.sort(); v };
        let mut want = vec![(8, 0x112233ff), (9, 0x445566ff), (member(1, 7), 0x445566ff)];
        want.sort();
        assert_eq!(drain(&mut st), want);
        // The same again is nothing new; losing a role is.
        let m = |r: serde_json::Value| json!({ "user": { "id": "1" }, "roles": r });
        st.note_roles("7", "1", &m(json!(["8", "9", "10"])));
        assert!(st.recolor.is_empty() && drain(&mut st).is_empty());
        st.note_roles("7", "1", &m(json!(["8"])));
        assert_eq!(drain(&mut st), [(member(1, 7), 0x112233ff)]);
        st.note_roles("7", "1", &m(json!([])));
        assert_eq!(drain(&mut st), [(member(1, 7), 0)]);
    }
    #[test]
    fn options_turn_places_off() {
        let mut s = Settings { role_member_list: false, ..Default::default() };
        s.plugins.role_color_everywhere = true;
        assert_eq!(look(&s), [1, 0, 1, 1, 1]);
        s.plugins.role_color_everywhere = false;
        assert_eq!(look(&s), [0; 5]);
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        for (name, x) in places(&pe) {
            let (calls, numbers, functions) = x.unwrap_or_else(|e| panic!("{name}: {e:#}"));
            println!("{name}: {:x?} {numbers:x?} {functions:x?}", calls.iter().map(|(p, c)| (*p, *c, Look { pe: &pe }.target(*c).unwrap())).collect::<Vec<_>>());
        }
        find(&pe).unwrap().place(pe.base, pe.base + 0x3000_0000).unwrap();
    }
}
