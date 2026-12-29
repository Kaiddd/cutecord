//! WhoReacted: the avatars of the people who reacted, in each reaction after its count.
//!
//! They're drawn by what Discord draws overlapping avatars with elsewhere. Discord looks up who to show in memory
//! it shares with cutecord; a reaction it doesn't find there is asked for once. Texts and lists in that memory are
//! never changed or freed, since Discord may still be drawing them; a change is a new list.
use crate::{
    app::App,
    launch,
    scan::{Patch, Pe},
    sidebar::Extension,
    state::*,
};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc},
};
use windows_sys::Win32::{System::Threading::GetCurrentThreadId, UI::WindowsAndMessaging::*};

/// The shared memory: who to tell, how the avatars look, what makes them open profiles (0: nothing), then the reactions (key, list) and what they point to.
pub const ROOM: usize = 8 << 20;
const INDEX: usize = 0x1000;
const SLOTS: usize = 1 << 14;
const REST: usize = INDEX + SLOTS * 16;
/// The thread message that asks for a reaction: its key, and where in the shared memory its list goes.
const ASK: u32 = 0x8000 + 61;
/// At most 5, the last one being "+N" when there are more, 20 pixels big (Vencord: 24, scaled by 0.9).
const LOOK: u64 = 5 | 0x101 << 32 | 1 << 48;

// The last replaces the call that fills a reaction (rdi: message, rsi: its emoji: 1 and an id, or 0, then a name's
// address and length at 24 and 32, and whether it's a super reaction). Drawing avatars needs what Discord calls its
// context, which isn't there. The first two replace the calls that make the whole reaction, a moment earlier, in the
// two functions that do that (normal and super reactions). They have it in r12 or on their stack.
core::arch::global_asm!(
    r#"
.globl cc_reacted
.globl cc_reacted_one
.globl cc_reacted_two
.globl cc_reacted_slots
.globl cc_reacted_end
.p2align 4
cc_reacted_one:
    mov rax, [rip+cc_reacted_slots]
    mov [rax+8], r12
    jmp [rip+cc_reacted_slots+48]
.p2align 4
cc_reacted_two:
    mov rax, [rip+cc_reacted_slots+56]
    mov r10, [rbp+rax]
    mov rax, [rip+cc_reacted_slots]
    mov [rax+8], r10
    jmp [rip+cc_reacted_slots+48]
.p2align 4
cc_reacted:
    push rbx
    push r12
    push r13
    sub rsp, 0x90
    call [rip+cc_reacted_slots+8]
    mov rbx, rax
    mov [rsp+0x80], rdi
    movabs rax, 0xcbf29ce484222325
    lea rcx, [rsp+0x80]
    mov edx, 8
    call 7f
    lea rcx, [rsi+8]
    mov edx, 8
    cmp dword ptr [rsi], 1
    je 2f
    mov rcx, [rsi+24]
    mov rdx, [rsi+32]
2:  call 7f
    mov rcx, [rip+cc_reacted_slots+64]
    add rcx, rsi
    mov edx, 1
    call 7f
    mov r12, [rip+cc_reacted_slots]
    mov ecx, 64
    mov r10d, eax
3:  mov edx, r10d
    and edx, 0x3fff
    shl edx, 4
    lea r13, [r12+rdx+0x1000]
    cmp [r13], rax
    je 4f
    cmp qword ptr [r13], 0
    je 5f
    inc r10d
    dec ecx
    jne 3b
    jmp 9f
4:  mov r13, [r13+8]
    test r13, r13
    je 9f
    cmp qword ptr [r13], 0
    je 9f
    mov rcx, [r12+8]
    test rcx, rcx
    je 9f
    mov qword ptr [r12+8], 0
    call [rip+cc_reacted_slots+16]
    mov rdx, [rax+24]
    mov rcx, [rax+16]
    test rcx, rcx
    je 6f
    add rdx, 0x70
    cmp ecx, 1
    je 6f
    sub rdx, 0x60
6:  xorps xmm0, xmm0
    movups [rsp+0x30], xmm0
    movups [rsp+0x40], xmm0
    movups [rsp+0x50], xmm0
    movups [rsp+0x60], xmm0
    mov qword ptr [rsp+0x20], 0
    lea rcx, [r13+24]
    mov [rsp+0x28], rcx
    mov rcx, [r13]
    mov [rsp+0x30], rcx
    mov byte ptr [rsp+0x38], 0x18
    mov rcx, [r13+8]
    mov [rsp+0x40], rcx
    mov rcx, [r13+16]
    mov [rsp+0x48], rcx
    mov byte ptr [rsp+0x50], 0xff
    mov rcx, [r12+16]
    mov [rsp+0x70], rcx
    lea rcx, [rsp+0x20]
    call [rip+cc_reacted_slots+24]
    mov r10, [r12+24]
    test r10, r10
    je 8f
    mov rcx, rax
    mov rdx, r13
    call r10
8:  mov rcx, rbx
    mov rdx, rax
    call [rip+cc_reacted_slots+32]
    mov rbx, rax
    jmp 9f
5:  mov ecx, [r12]
    test ecx, ecx
    je 9f
    mov r12, rax
    mov edx, 0x803d
    mov r8, rax
    mov r9, r13
    mov rax, [rip+cc_reacted_slots+40]
    call [rax]
    test eax, eax
    je 9f
    mov [r13], r12
9:  mov rax, rbx
    add rsp, 0x90
    pop r13
    pop r12
    pop rbx
    ret
7:  movabs r9, 0x100000001b3
    jmp 6f
5:  movzx r8d, byte ptr [rcx]
    inc rcx
    xor rax, r8
    imul rax, r9
6:  sub rdx, 1
    jae 5b
    ret
.p2align 3
cc_reacted_slots: .fill 9, 8, 0
cc_reacted_end:
"#
);
extern "C" {
    fn cc_reacted();
    fn cc_reacted_one();
    fn cc_reacted_two();
    static cc_reacted_slots: u8;
    static cc_reacted_end: u8;
}

/// The instructions, where the second and third part start and where the slots are.
fn code() -> (Vec<u8>, [usize; 2], usize) {
    unsafe {
        let a = cc_reacted_one as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (
            std::slice::from_raw_parts(a, at(&raw const cc_reacted_end)).to_vec(),
            [at(cc_reacted_two as *const () as _), at(cc_reacted as *const () as _)],
            at(&raw const cc_reacted_slots),
        )
    }
}

/// The function that lays out a reaction, its two callers and what draws overlapping avatars.
pub fn find(pe: &Pe) -> Result<Extension> {
    let regex = |s: &str| regex::bytes::RegexBuilder::new(&format!("(?s-u){s}")).size_limit(1 << 24).build();
    let body = |f: usize| -> Result<(usize, &[u8])> {
        let (a, z) = pe.function_range(f)?;
        Ok((a, pe.bytes(a, z - a).context("reactions: no code")?))
    };
    let to = |a: usize, m: regex::bytes::Match| (a + m.end()).wrapping_add(i32::from_le_bytes(m.as_bytes().try_into().unwrap()) as isize as usize);
    let patch = |a: usize, m: regex::bytes::Match| Patch { what: "reactions".into(), rva: a + m.start(), old: m.as_bytes().into(), new: vec![] };
    let number = |m: regex::bytes::Match| i32::from_le_bytes(m.as_bytes().try_into().unwrap()) as isize as usize;

    // mov rsi, rdx; mov rdi, rcx .. mov rcx, rax; call children; mov rbx, rax .. mov rcx, rdi; mov rdx, rsi; call; ..; mov rcx, rax; mov rdx, rbx; call add
    let fill = regex(concat!(
        r"^\x55\x41\x57.{30,50}\x48\x89\xd6\x48\x89\xcf.*\x48\x89\xc1\xe8(....)\x90\x48\x89\xc3.{40,70}\x48\x89\xf9\x48\x89\xf2\xe8(....)",
        r"\x90.{10,30}\x48\x89\xc1\xe8....\x90.{10,20}\x48\x89\xc1\x48\x89\xda\xe8(....)"
    ))?;
    // movzx r15d, [rdx+n]: "burst" or "normal".
    let kind = regex(r"^.{30,60}\x44\x0f\xb6\xba(....)")?;
    let mut found = vec![];
    // What a reaction is called tells normal ones and super reactions apart.
    for named in pe.users_of(b"normalburst")? {
        for at in pe.callers(named)? {
            let (a, d) = body(at)?;
            let Some(burst) = kind.captures(body(named)?.1).map(|c| number(c.get(1).unwrap())) else { continue };
            if let Some(c) = fill.captures(d) {
                let g = |i| c.get(i).unwrap();
                if to(a, g(2)) == named {
                    found.push((a, burst, patch(a, g(1)), to(a, g(1)), to(a, g(3))))
                }
            }
        }
    }
    let [(pill, burst, call, children, add)] = &found[..] else { bail!("reactions: found {}", found.len()) };

    // The callers get the context as their fourth argument, and pass it on as the seventh of what's called next.
    // mov r12, r9 .. call pill; ..; mov [rsp+30h], r12; mov ?, [rbp+n]; mov [rsp+28h], ?
    let one = regex(r"^\x55.{40,90}\x4d\x89\xcc.*\xe8(....)\x90.{0,30}\x4c\x89\x64\x24\x30\x48\x8b.....\x48\x89.\x24\x28")?;
    // mov r15, r9 .. mov [rbp+n], r15 .. call pill; ..; mov rdx, [rbp+n]; mov [rsp+30h], rdx; mov ?, [rbp+n]; mov [rsp+28h], ?
    let two = regex(
        r"^\x55.{40,120}\x4d\x89\xcf.{100,250}?\x4c\x89\xbd(....).*\xe8(....)\x90.{0,40}\x48\x8b\x95(....)\x48\x89\x54\x24\x30\x48\x8b.....\x48\x89.\x24\x28",
    )?;
    let (mut ones, mut twos) = (vec![], vec![]);
    let callers = pe.callers(*pill)?;
    for &at in &callers {
        let (a, d) = body(at)?;
        // The call these are about.
        let this = |m: regex::bytes::Match| a + m.start() == at + 1;
        if let Some(c) = one.captures(d).filter(|c| this(c.get(1).unwrap())) {
            ones.push(patch(a, c.get(1).unwrap()))
        } else if let Some(c) = two.captures(d).filter(|c| this(c.get(2).unwrap()) && c[1] == c[3]) {
            twos.push((patch(a, c.get(2).unwrap()), number(c.get(1).unwrap())))
        }
    }
    let ([one], [(two, frame)]) = (&ones[..], &twos[..]) else { bail!("reactions: made in other ways ({}, {})", ones.len(), twos.len()) };
    if callers.len() != 2 {
        bail!("reactions: made in {} places", callers.len())
    }

    // .. call theme; .. mov rcx, [rax+10h]; mov rdx, [rax+18h]; test rcx, rcx; je; cmp ecx, 1; jne; add rdx, 70h; jmp; add rdx, 10h; ..; call avatars
    let avatars = regex(
        r"\xe8(....)\x90.{0,24}?\x48\x8b\x48\x10\x48\x8b\x50\x18\x48\x85\xc9\x74\x0f\x83\xf9\x01\x75\x06\x48\x83\xc2\x70\xeb\x04\x48\x83\xc2\x10\xc6.{2,5}\x00\x48\x8d\x4d.\xe8(....)",
    )?;
    // The profile's mutual friends are drawn by the same.
    let mut users = vec![];
    for f in pe.users_of(b"profile-mutual-friend-avatars")? {
        let (a, d) = body(f)?;
        users.extend(
            memchr::memchr_iter(0xe8, d)
                .filter_map(|i| Some((a + i + 5).wrapping_add(i32::from_le_bytes(d.get(i + 1..i + 5)?.try_into().ok()?) as isize as usize))),
        )
    }
    let mut stacks = vec![];
    for s in users {
        if stacks.iter().any(|x: &(usize, usize)| x.0 == s) || pe.function_start(s).ok() != Some(s) {
            continue;
        }
        for at in pe.callers(s)? {
            let (a, d) = body(at)?;
            if let Some(c) = avatars.captures(d) {
                if to(a, c.get(2).unwrap()) == s {
                    stacks.push((s, to(a, c.get(1).unwrap())))
                }
            }
        }
    }
    stacks.sort_unstable();
    stacks.dedup();
    let [(stack, theme)] = stacks[..] else { bail!("reactions: found {} ways to draw avatars", stacks.len()) };
    let post = pe.import("PostThreadMessageW").context("reactions: no way to tell")?;
    let (mut code, [second, fill], slots) = code();
    for (i, n) in [(7, *frame), (8, *burst)] {
        code[slots + i * 8..][..8].copy_from_slice(&n.to_le_bytes())
    }
    let functions = [*children, theme, stack, *add, post, *pill].into_iter().enumerate().map(|(i, f)| (slots + 8 + i * 8, f)).collect();
    Ok(Extension::hooks(code, slots, functions, vec![(one.clone(), 0), (two.clone(), second), (call.clone(), fill)]))
}

/// The key the instructions above make for a message, an emoji and whether it's a super reaction.
fn key(message: &str, emoji: &Value, burst: bool) -> Option<u64> {
    let hash = |h: u64, b: &[u8]| b.iter().fold(h, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
    let h = hash(0xcbf29ce484222325, &message.parse::<u64>().ok()?.to_le_bytes());
    let h = match emoji.s("id") {
        Some(i) => hash(h, &i.parse::<u64>().ok()?.to_le_bytes()),
        None => hash(h, emoji.s("name")?.as_bytes()),
    };
    Some(hash(h, &[burst as u8]))
}

struct Reaction {
    slot: usize,
    message: String,
    channel: String,
    emoji: Value,
    burst: bool,
    users: Vec<String>,
    asked: bool,
}

/// What's in the shared memory. `at` is 0 without the hook.
#[derive(Default)]
pub struct Shown {
    pub at: usize,
    opens: Option<u64>,
    used: usize,
    reactions: HashMap<u64, Reaction>,
    waiting: Vec<u64>,
    busy: bool,
}

impl Shown {
    pub fn new(at: usize) -> Self {
        Self { at, used: REST, ..Default::default() }
    }

    /// A list for the shared memory, and where it goes: how many, what Discord calls the element (address, length),
    /// then for each a name and a picture (0x18, address, length), and whose those are.
    fn list(&mut self, k: u64, who: &[(String, String, u64)]) -> Option<(usize, Vec<u8>)> {
        let (at, mut b, mut text) = (self.at + self.used, vec![], format!("who-reacted-{k:x}").into_bytes());
        let texts = at + 24 + who.len() * 56;
        for n in [who.len(), texts, text.len()] {
            b.extend((n as u64).to_le_bytes())
        }
        for t in who.iter().flat_map(|w| [&w.0, &w.1]) {
            for n in [0x18, texts + text.len(), t.len()] {
                b.extend((n as u64).to_le_bytes())
            }
            text.extend(t.bytes());
        }
        for w in who {
            b.extend(w.2.to_le_bytes())
        }
        b.extend(text);
        if self.used + b.len() > ROOM {
            return None;
        }
        self.used += b.len().next_multiple_of(8);
        Some((at, b))
    }
}

/// Waits for what Discord asks. That starts before it has a window, so it has its own thread.
pub fn listen(app: &Arc<App>, pid: u32) {
    let at = app.reacted.lock().unwrap().at;
    if at == 0 {
        return;
    }
    let (tell, ready) = std::sync::mpsc::channel();
    let app = app.clone();
    std::thread::spawn(move || unsafe {
        let mut m = std::mem::zeroed();
        // Makes the thread able to get messages.
        PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        SetTimer(std::ptr::null_mut(), 0, 1000, None);
        let _ = tell.send(GetCurrentThreadId());
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            if m.message == ASK {
                ask(&app, m.wParam as u64, m.lParam as usize)
            }
            // Another Discord was started.
            if app.reacted.lock().unwrap().at != at {
                break;
            }
        }
    });
    launch::poke(pid, at, &ready.recv().unwrap_or(0).to_le_bytes());
    launch::poke(pid, at + 16, &LOOK.to_le_bytes());
}

impl Shown {
    /// Nothing waits to be asked any more.
    pub fn forget(&mut self) {
        self.waiting.clear()
    }
}

/// Discord draws a reaction nobody told it about yet.
fn ask(app: &Arc<App>, k: u64, slot: usize) {
    let found = app.st().messages.iter().find_map(|(id, m)| {
        let (e, burst) = m.msg.list("reactions").iter().flat_map(|r| [(&r["emoji"], false), (&r["emoji"], true)]).find(|(e, b)| key(id, e, *b) == Some(k))?;
        Some((id.clone(), m.msg.s("channel_id")?.to_string(), e.clone(), burst))
    });
    if std::env::var_os("CUTECORD_SANDBOX").is_some() {
        eprintln!("reaction: {found:?}")
    }
    let Some((message, channel, emoji, burst)) = found else { return };
    let mut s = app.reacted.lock().unwrap();
    s.reactions.insert(k, Reaction { slot, message, channel, emoji, burst, users: vec![], asked: false });
    drop(s);
    want(app, k);
}

/// Puts a reaction in front of those to look up, unless it's not to be shown.
fn want(app: &Arc<App>, k: u64) {
    let mut s = app.reacted.lock().unwrap();
    let Some(r) = s.reactions.get(&k).filter(|r| !r.asked) else { return };
    if !allowed(app, r) {
        return;
    }
    s.reactions.get_mut(&k).unwrap().asked = true;
    s.waiting.push(k);
    if std::mem::replace(&mut s.busy, true) {
        return;
    }
    let app2 = app.clone();
    app.rt.spawn(async move {
        loop {
            let next = {
                let mut s = app2.reacted.lock().unwrap();
                let n = s.waiting.pop();
                if n.is_none() {
                    s.busy = false
                }
                n
            };
            let Some(k) = next else { return };
            look_up(&app2, k).await;
        }
    });
}

/// The options about messages: how many reactions it has, and whether you can write there.
fn allowed(app: &App, r: &Reaction) -> bool {
    let (s, st) = (app.s(), app.st());
    if !s.plugins.who_reacted || st.messages.get(&r.message).is_some_and(|m| m.msg.list("reactions").len() > s.reaction_limit as usize) {
        return false;
    }
    let g = st.channel_guild.get(&r.channel).and_then(|g| Some((g, st.guilds.get(g)?)));
    !(s.who_reacted_not_read_only && g.is_some_and(|(id, g)| g.channels.get(&r.channel).is_some_and(|c| g.permissions(id, &st.me, c) & 1 << 11 == 0)))
}

async fn look_up(app: &Arc<App>, k: u64) {
    let Some((ch, id, e, burst)) = app.reacted.lock().unwrap().reactions.get(&k).map(|r| (r.channel.clone(), r.message.clone(), r.emoji.clone(), r.burst))
    else {
        return;
    };
    let path = match (e.s("name").unwrap_or("_"), e.s("id")) {
        (n, Some(i)) => format!("{n}:{i}"),
        (n, None) => n.into(),
    };
    let path: String =
        path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let mut users = vec![];
    let l = match app.ask(&format!("/channels/{ch}/messages/{id}/reactions/{path}?limit=100&type={}", burst as u8)).await {
        Some((200..=299, l)) => l,
        // Discord said no. As in Vencord it isn't asked again.
        Some(_) => return,
        // It didn't go out. Again when something about the message changes, not right away.
        None => {
            if let Some(r) = app.reacted.lock().unwrap().reactions.get_mut(&k) {
                r.asked = false
            }
            return;
        }
    };
    {
        let mut st = app.st();
        for u in l.as_array().into_iter().flatten() {
            st.note_user(u);
            if let Some(i) = u.s("id") {
                users.push(i.to_string())
            }
        }
    }
    {
        let mut s = app.reacted.lock().unwrap();
        let Some(r) = s.reactions.get_mut(&k) else { return };
        for u in std::mem::take(&mut r.users) {
            if !users.contains(&u) {
                users.push(u)
            }
        }
        r.users = users;
    }
    show(app, k);
    app.redraw(&ch, &id);
}

/// Writes who reacted to where Discord looks.
fn show(app: &App, k: u64) {
    let mut s = app.reacted.lock().unwrap();
    let Some(r) = s.reactions.get(&k) else { return };
    let most = app.s().reactor_limit as usize;
    // Without having asked it's only known who reacted just now.
    let few = r.asked && allowed(app, r) && (most == 0 || r.users.len() <= most);
    let who: Vec<_> = {
        let st = app.st();
        r.users
            .iter()
            .filter(|_| few)
            .map(|i| {
                let u = st.users.get(i);
                (
                    u.and_then(|u| u.name.clone().or(Some(u.username.clone()))).unwrap_or_else(|| i.clone()),
                    match u.and_then(|u| u.avatar.as_ref()) {
                        Some(h) => format!("{}/avatars/{i}/{h}.webp?size=64", app.cdn),
                        None => format!("{}/embed/avatars/{}.png", app.cdn, (i.parse::<u64>().unwrap_or(0) >> 22) % 6),
                    },
                    i.parse().unwrap_or(0),
                )
            })
            .collect()
    };
    let slot = r.slot;
    let Some((at, b)) = s.list(k, &who) else { return };
    let pid = app.pid.load(Ordering::Relaxed);
    launch::poke(pid, at, &b);
    launch::poke(pid, slot + 8, &at.to_le_bytes());
}

/// Somebody reacted, or took it back: `by` is 1 or -1; 0 removes the emoji, or all of them without one.
pub fn changed(app: &Arc<App>, d: &Value, by: i64) {
    let (Some(id), u) = (d.s("message_id"), d.s("user_id")) else { return };
    let mut s = app.reacted.lock().unwrap();
    let mut keys = vec![];
    for (k, r) in s.reactions.iter_mut().filter(|(_, r)| r.message == id) {
        // The others may be shown or not because of how many there are.
        keys.push(*k);
        if d["emoji"].is_object() && !same_emoji(&r.emoji, &d["emoji"]) {
            continue;
        }
        if by != 0 && r.burst != (d["burst"] == true || d["type"] == 1) {
            continue;
        }
        match (by, u) {
            (0, _) => r.users.clear(),
            (n, Some(u)) => {
                r.users.retain(|x| x != u);
                if n > 0 {
                    r.users.push(u.into())
                }
            }
            _ => {}
        }
    }
    drop(s);
    for k in keys {
        want(app, k);
        show(app, k)
    }
}

/// Whether a click on an avatar opens that profile, or does what one on the reaction does.
pub fn clickable(app: &App, opens: u64) {
    let opens = if app.s().who_reacted_clickable { opens } else { 0 };
    let mut s = app.reacted.lock().unwrap();
    if s.at != 0 && s.opens.replace(opens) != Some(opens) {
        launch::poke(app.pid.load(Ordering::Relaxed), s.at + 24, &opens.to_le_bytes())
    }
}

/// The options changed.
pub fn refresh(app: &Arc<App>) {
    let all: Vec<_> = app.reacted.lock().unwrap().reactions.iter().map(|(k, r)| (*k, r.channel.clone(), r.message.clone())).collect();
    for (k, ch, id) in all {
        want(app, k);
        show(app, k);
        app.redraw(&ch, &id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;
    use windows_sys::Win32::System::Memory::*;
    // cc_reacted_test(f, regs, out): calls f with every register (rax .. r15 without rsp, then xmm6) from `regs`, and
    // writes what they are afterwards to `out`.
    // The stand-ins do what Discord's functions may: they destroy the registers they needn't keep and the 32 bytes
    // their caller leaves for them. They also note a stack that isn't aligned.
    core::arch::global_asm!(
        r#"
    .globl cc_reacted_test
    cc_reacted_test:
        push rbx
        push rbp
        push rdi
        push rsi
        push r12
        push r13
        push r14
        push r15
        sub rsp, 0x58
        movups [rsp+0x40], xmm6
        mov [rsp+0x30], r8
        mov [rsp+0x28], rcx
        mov rax, rdx
        movups xmm6, [rax+0x78]
        mov rbx, [rax+0x08]
        mov rcx, [rax+0x10]
        mov rdx, [rax+0x18]
        mov rsi, [rax+0x20]
        mov rdi, [rax+0x28]
        mov rbp, [rax+0x30]
        mov r8, [rax+0x38]
        mov r9, [rax+0x40]
        mov r10, [rax+0x48]
        mov r11, [rax+0x50]
        mov r12, [rax+0x58]
        mov r13, [rax+0x60]
        mov r14, [rax+0x68]
        mov r15, [rax+0x70]
        call [rsp+0x28]
        mov r10, [rsp+0x30]
        mov [r10], rax
        mov [r10+0x08], rbx
        mov [r10+0x20], rsi
        mov [r10+0x28], rdi
        mov [r10+0x30], rbp
        mov [r10+0x58], r12
        mov [r10+0x60], r13
        mov [r10+0x68], r14
        mov [r10+0x70], r15
        movups [r10+0x78], xmm6
        movups xmm6, [rsp+0x40]
        add rsp, 0x58
        pop r15
        pop r14
        pop r13
        pop r12
        pop rsi
        pop rdi
        pop rbp
        pop rbx
        ret
    .macro cc_reacted_as name
    .globl cc_reacted_\name
    cc_reacted_\name:
        lea rax, [rip+cc_reacted_do_\name]
        jmp cc_reacted_trash
    .endm
    cc_reacted_as children
    cc_reacted_as theme
    cc_reacted_as stack
    cc_reacted_as add
    cc_reacted_as post
    cc_reacted_as pill
    .globl cc_reacted_trash
    cc_reacted_trash:
        test rsp, 7
        jne 2f
        test rsp, 8
        jne 3f
    2:  ud2
    3:  sub rsp, 0x38
        mov r10, [rsp+0x60]
        mov [rsp+0x20], r10
        call rax
        add rsp, 0x38
        movabs rcx, 0xdeaddeaddeaddead
        mov [rsp+0x08], rcx
        mov [rsp+0x10], rcx
        mov [rsp+0x18], rcx
        mov [rsp+0x20], rcx
        mov rdx, rcx
        mov r8, rcx
        mov r9, rcx
        mov r10, rcx
        mov r11, rcx
        movq xmm0, rcx
        movaps xmm1, xmm0
        movaps xmm2, xmm0
        movaps xmm3, xmm0
        movaps xmm4, xmm0
        movaps xmm5, xmm0
        ret
    "#
    );
    extern "C" {
        fn cc_reacted_test(f: usize, regs: *const u64, out: *mut u64);
        fn cc_reacted_children();
        fn cc_reacted_theme();
        fn cc_reacted_stack();
        fn cc_reacted_add();
        fn cc_reacted_post();
        fn cc_reacted_pill();
    }
    static DID: Mutex<Vec<String>> = Mutex::new(vec![]);
    static ASKED: Mutex<[usize; 2]> = Mutex::new([0; 2]);
    fn did(s: String) {
        DID.lock().unwrap().push(s)
    }
    fn read<T: Copy>(p: usize) -> T {
        unsafe { (p as *const T).read_unaligned() }
    }
    fn text(p: usize) -> String {
        unsafe { String::from_utf8_lossy(std::slice::from_raw_parts(read::<usize>(p + 8) as *const u8, read(p + 16))).into() }
    }
    #[no_mangle]
    extern "C" fn cc_reacted_do_children(row: usize, more: usize) -> usize {
        did(format!("children {row} {more}"));
        row
    }
    static THEME: [usize; 4] = [0, 0, 2, 1000];
    #[no_mangle]
    extern "C" fn cc_reacted_do_theme(cx: usize) -> usize {
        did(format!("theme {cx}"));
        THEME.as_ptr() as usize
    }
    #[no_mangle]
    extern "C" fn cc_reacted_do_pill(a: usize, b: usize, c: usize) -> usize {
        did(format!("pill {a} {b} {c}"));
        6
    }
    #[no_mangle]
    extern "C" fn cc_reacted_do_stack(p: usize, theme: usize) -> usize {
        assert_eq!((read::<usize>(p), read::<u8>(p + 0x18), read::<u8>(p + 0x30), read::<usize>(p + 0x48), read::<u64>(p + 0x50)), (0, 0x18, 0xff, 0, LOOK));
        let l: Vec<_> = (0..read::<usize>(p + 16))
            .map(|i| read::<usize>(p + 8) + i * 48)
            .map(|i| {
                assert_eq!((read::<usize>(i), read::<usize>(i + 24)), (0x18, 0x18));
                format!("{}={}", text(i), text(i + 24))
            })
            .collect();
        did(format!("{} {} {theme}", text(p + 0x18), l.join(" ")));
        77
    }
    #[no_mangle]
    extern "C" fn cc_reacted_do_add(p: usize, c: usize) -> usize {
        did(format!("add {c}"));
        p + 1
    }
    #[no_mangle]
    extern "C" fn cc_reacted_do_post(t: u32, m: u32, k: usize, slot: usize) -> i32 {
        did(format!("ask {t} {m:x}"));
        *ASKED.lock().unwrap() = [k, slot];
        1
    }

    #[tokio::test]
    async fn each_reaction_is_looked_up_once() {
        let app = App::new(crate::settings::Settings {
            plugins: crate::settings::Plugins { who_reacted: true, ..crate::settings::Settings::busy().plugins },
            ..crate::settings::Settings::busy()
        })
        .unwrap();
        app.st().me = "1".into();
        let asked: Arc<Mutex<Vec<String>>> = Default::default();
        let log = asked.clone();
        *app.discord.lock().unwrap() = Some(Box::new(move |_, at| {
            log.lock().unwrap().push(at.into());
            (200, json!([{ "id": "2", "username": "bob" }]))
        }));
        let r =
            Reaction { slot: 0, message: "5".into(), channel: "9".into(), emoji: json!({ "id": "7", "name": "x" }), burst: false, users: vec![], asked: false };
        *app.reacted.lock().unwrap() = Shown { reactions: [(1, r)].into(), ..Shown::new(8) };
        for _ in 0..2 {
            refresh(&app)
        }
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert_eq!(*asked.lock().unwrap(), ["/channels/9/messages/5/reactions/x%3A7?limit=100&type=0"]);
        assert_eq!(app.reacted.lock().unwrap().reactions[&1].users, ["2"]);
    }
    #[tokio::test]
    async fn a_no_is_not_asked_again() {
        let app = App::new(crate::settings::Settings {
            plugins: crate::settings::Plugins { who_reacted: true, ..crate::settings::Settings::busy().plugins },
            ..crate::settings::Settings::busy()
        })
        .unwrap();
        app.st().me = "1".into();
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let log = asked.clone();
        *app.discord.lock().unwrap() = Some(Box::new(move |_, _| {
            log.fetch_add(1, Ordering::Relaxed);
            (403, json!({ "message": "Missing Access", "code": 50001 }))
        }));
        let r =
            Reaction { slot: 0, message: "5".into(), channel: "9".into(), emoji: json!({ "id": "7", "name": "x" }), burst: false, users: vec![], asked: false };
        *app.reacted.lock().unwrap() = Shown { reactions: [(1, r)].into(), ..Shown::new(8) };
        refresh(&app);
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        // Others react.
        for u in ["3", "4"] {
            changed(&app, &json!({ "message_id": "5", "user_id": u, "emoji": { "id": "7", "name": "x" } }), 1);
            tokio::time::sleep(std::time::Duration::from_millis(400)).await
        }
        assert_eq!(asked.load(Ordering::Relaxed), 1);
    }
    #[test]
    fn avatars_are_asked_for_once_and_then_drawn() {
        let mut mem = vec![0u64; ROOM / 8];
        let at = mem.as_mut_ptr() as usize;
        let post = [cc_reacted_post as *const () as usize];
        let (mut code, [second, fill], slots) = code();
        let frame = [0u64, 0, 8];
        for (i, f) in [
            at,
            cc_reacted_children as *const () as usize,
            cc_reacted_theme as *const () as usize,
            cc_reacted_stack as *const () as usize,
            cc_reacted_add as *const () as usize,
            post.as_ptr() as usize,
            cc_reacted_pill as *const () as usize,
            -8isize as usize,
            40,
        ]
        .into_iter()
        .enumerate()
        {
            code[slots + i * 8..][..8].copy_from_slice(&f.to_le_bytes())
        }
        let took = || std::mem::take(&mut *DID.lock().unwrap());
        let name = "👍";
        let plain = [0usize, 9, 9, name.as_ptr() as usize, name.len(), 0];
        let (custom, burst) = ([1usize, 1234567890123456789, 0, 0, 0, 0], [0usize, 9, 9, name.as_ptr() as usize, name.len(), 1]);
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            p.copy_from(code.as_ptr(), code.len());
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
            let draw = |e: &[usize; 6]| call(fill, &[(2, 5), (3, 9), (5, 42), (4, e.as_ptr() as u64)]);
            let row = || "children 5 9".to_string();
            ((at + 16) as *mut u64).write_volatile(LOOK);
            // Nobody to ask yet.
            assert_eq!((draw(&plain), took()), (5, vec![row()]));
            (at as *mut u32).write_volatile(3);
            assert_eq!((draw(&plain), took()), (5, vec![row(), format!("ask 3 {ASK:x}")]));
            assert_eq!((draw(&plain), took()), (5, vec![row()]));
            let [k, slot] = *ASKED.lock().unwrap();
            assert_eq!(Some(k as u64), key("42", &json!({ "id": null, "name": name }), false));
            let mut s = Shown::new(at);
            let mut put = |who: &[(String, String, u64)]| {
                let (a, b) = s.list(0xab, who).unwrap();
                (a as *mut u8).copy_from(b.as_ptr(), b.len());
                ((slot + 8) as *mut usize).write_volatile(a);
                a
            };
            let two = put(&[("Bob".into(), "http://a/1".into(), 7), ("Ann".into(), "http://a/2".into(), 8)]);
            assert_eq!([0, 8].map(|i| read::<u64>(two + 24 + 2 * 48 + i)), [7, 8]);
            // Without a context there's nothing to ask for the theme.
            assert_eq!((draw(&plain), took()), (5, vec![row()]));
            // Both ways to make a reaction leave it, and pass on what they got.
            for (f, set) in [(0, (11, 8)), (second, (6, frame[2..].as_ptr() as u64 + 8))] {
                assert_eq!((call(f, &[(2, 1), (3, 2), (7, 3), set]), took()), (6, vec!["pill 1 2 3".to_string()]));
                assert_eq!(
                    (draw(&plain), took()),
                    (6, ["children 5 9", "theme 8", "who-reacted-ab Bob=http://a/1 Ann=http://a/2 1016", "add 77"].map(String::from).to_vec())
                );
                // It's for one reaction only.
                assert_eq!((draw(&plain), took()), (5, vec![row()]));
            }
            // With something that makes them clickable, what that returns is added.
            ((at + 24) as *mut usize).write_volatile(cc_reacted_pill as *const () as usize);
            call(0, &[(11, 8)]);
            took();
            assert_eq!(draw(&plain), 6);
            assert_eq!(took().split_off(3), [format!("pill 77 {two} {}", 0xdeaddeaddeaddeadu64), "add 6".into()]);
            ((at + 24) as *mut usize).write_volatile(0);
            put(&[]);
            call(0, &[(11, 8)]);
            took();
            assert_eq!((draw(&plain), took()), (5, vec![row()]));
            draw(&custom);
            assert_eq!(Some(ASKED.lock().unwrap()[0] as u64), key("42", &json!({ "id": "1234567890123456789", "name": "x" }), false));
            draw(&burst);
            assert_eq!(Some(ASKED.lock().unwrap()[0] as u64), key("42", &json!({ "id": null, "name": name }), true));
        }
    }
}
