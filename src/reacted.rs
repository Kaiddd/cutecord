//! WhoReacted: the avatars of the people who reacted, in each reaction after its count.
//!
//! They're drawn by what Discord draws overlapping avatars with elsewhere. Discord looks up who to show in memory
//! it shares with cutecord; a reaction it doesn't find there is asked for once. Texts and lists in that memory are
//! never changed or freed, since Discord may still be drawing them; a change is a new list.
use crate::{launch, proxy::App, scan::{Patch, Pe}, sidebar::Extension, state::*};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use windows_sys::Win32::{System::Threading::GetCurrentThreadId, UI::WindowsAndMessaging::*};
use std::{collections::HashMap, sync::{atomic::Ordering, Arc}, time::Duration};

/// The shared memory: who to tell, how the avatars look, then the reactions (key, list) and what they point to.
pub const ROOM: usize = 8 << 20;
const INDEX: usize = 0x1000;
const SLOTS: usize = 1 << 14;
const REST: usize = INDEX + SLOTS * 16;
/// The thread message that asks for a reaction: its key, and where in the shared memory its list goes.
const ASK: u32 = 0x8000 + 61;
/// How many are shown at most, and the smallest size, like the mutual friends in a profile.
const LOOK: u64 = 5 | 1 << 16 | 0x101 << 32;

// The first replaces a call Discord makes whenever it asks for the theme, to remember who's asked (rcx).
// The second replaces the call that fills a reaction (rdi: message, rsi: its emoji: 1 and an id, or 0, then a
// name's address and length at 24 and 32).
core::arch::global_asm!(r#"
.globl cc_reacted
.globl cc_reacted_context
.globl cc_reacted_slots
.globl cc_reacted_end
.p2align 4
cc_reacted_context:
    mov rax, [rip+cc_reacted_slots]
    mov [rax+8], rcx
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
    lea rcx, [r13+8]
    mov [rsp+0x28], rcx
    mov rcx, [r13]
    mov [rsp+0x30], rcx
    mov byte ptr [rsp+0x38], 0x18
    lea rcx, [rip+8f]
    mov [rsp+0x40], rcx
    mov qword ptr [rsp+0x48], 11
    mov byte ptr [rsp+0x50], 0xff
    mov rcx, [r12+16]
    mov [rsp+0x70], rcx
    lea rcx, [rsp+0x20]
    call [rip+cc_reacted_slots+24]
    mov rcx, rbx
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
8:  .ascii "who-reacted"
.p2align 3
cc_reacted_slots: .fill 7, 8, 0
cc_reacted_end:
"#);
extern "C" { fn cc_reacted(); fn cc_reacted_context(); static cc_reacted_slots: u8; static cc_reacted_end: u8; }

/// The instructions, where the second part starts and where the slots are.
fn code() -> (Vec<u8>, usize, usize) {
    unsafe {
        let a = cc_reacted_context as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_reacted_end)).to_vec(), at(cc_reacted as *const () as _), at(&raw const cc_reacted_slots))
    }
}

/// The function that lays out a reaction, the one that makes a message's reactions and what draws overlapping avatars.
pub fn find(pe: &Pe) -> Result<Extension> {
    let regex = |s: &str| regex::bytes::RegexBuilder::new(&format!("(?s-u){s}")).size_limit(1 << 24).build();
    let body = |f: usize| -> Result<(usize, &[u8])> { let (a, z) = pe.function_range(f)?; Ok((a, pe.bytes(a, z - a).context("reactions: no code")?)) };
    let to = |a: usize, m: regex::bytes::Match| (a + m.end()).wrapping_add(i32::from_le_bytes(m.as_bytes().try_into().unwrap()) as isize as usize);
    let patch = |a: usize, m: regex::bytes::Match| Patch { what: "reactions".into(), rva: a + m.start(), old: m.as_bytes().into(), new: vec![] };

    // mov rsi, rdx; mov rdi, rcx .. mov rcx, rax; call children; mov rbx, rax .. mov rcx, rdi; mov rdx, rsi; call; ..; mov rcx, rax; mov rdx, rbx; call add
    let fill = regex(concat!(r"^\x55\x41\x57.{30,50}\x48\x89\xd6\x48\x89\xcf.*\x48\x89\xc1\xe8(....)\x90\x48\x89\xc3.{40,70}\x48\x89\xf9\x48\x89\xf2\xe8(....)",
        r"\x90.{10,30}\x48\x89\xc1\xe8....\x90.{10,20}\x48\x89\xc1\x48\x89\xda\xe8(....)"))?;
    let mut found = vec![];
    // What a reaction is called tells normal ones and super reactions apart.
    for named in pe.users_of(b"normalburst")? { for at in pe.callers(named)? {
        let (a, d) = body(at)?;
        if let Some(c) = fill.captures(d) { let g = |i| c.get(i).unwrap(); if to(a, g(2)) == named { found.push((patch(a, g(1)), to(a, g(1)), to(a, g(3)))) } }
    } }
    let [(call, children, add)] = &found[..] else { bail!("reactions: found {}", found.len()) };

    // .. call theme; .. mov rcx, [rax+10h]; mov rdx, [rax+18h]; test rcx, rcx; je; cmp ecx, 1; jne; add rdx, 70h; jmp; add rdx, 10h; ..; call avatars
    let avatars = regex(r"\xe8(....)\x90.{0,24}?\x48\x8b\x48\x10\x48\x8b\x50\x18\x48\x85\xc9\x74\x0f\x83\xf9\x01\x75\x06\x48\x83\xc2\x70\xeb\x04\x48\x83\xc2\x10\xc6.{2,5}\x00\x48\x8d\x4d.\xe8(....)")?;
    // The profile's mutual friends are drawn by the same.
    let mut users = vec![];
    for f in pe.users_of(b"profile-mutual-friend-avatars")? { let (a, d) = body(f)?; users.extend(memchr::memchr_iter(0xe8, d).filter_map(|i| Some((a + i + 5).wrapping_add(i32::from_le_bytes(d.get(i + 1..i + 5)?.try_into().ok()?) as isize as usize)))) }
    let mut stacks = vec![];
    for s in users { if stacks.iter().any(|x: &(usize, usize)| x.0 == s) || pe.function_start(s).ok() != Some(s) { continue } for at in pe.callers(s)? {
        let (a, d) = body(at)?;
        if let Some(c) = avatars.captures(d) { if to(a, c.get(2).unwrap()) == s { stacks.push((s, to(a, c.get(1).unwrap()))) } }
    } }
    stacks.sort_unstable(); stacks.dedup();
    let [(stack, theme)] = stacks[..] else { bail!("reactions: found {} ways to draw avatars", stacks.len()) };
    // The first thing asking for the theme does with its argument: push ..; sub rsp, n; mov rsi, rcx; call
    let (a, d) = body(theme)?;
    let c = regex(r"^[\x50-\x57]{1,5}\x48\x81\xec....\x48\x89\xce\xe8(....)")?.captures(d).context("reactions: another theme")?;
    let (look, next) = (patch(a, c.get(1).unwrap()), to(a, c.get(1).unwrap()));
    let post = pe.import("PostThreadMessageW").context("reactions: no way to tell")?;
    let (code, fill, slots) = code();
    let functions = [*children, theme, stack, *add, post, next].into_iter().enumerate().map(|(i, f)| (slots + 8 + i * 8, f)).collect();
    Ok(Extension::hooks(code, slots, functions, vec![(call.clone(), fill), (look, 0)]))
}

/// The key the instructions above make for a message and an emoji.
fn key(message: &str, emoji: &Value) -> Option<u64> {
    let hash = |h: u64, b: &[u8]| b.iter().fold(h, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
    let h = hash(0xcbf29ce484222325, &message.parse::<u64>().ok()?.to_le_bytes());
    Some(match emoji.s("id") { Some(i) => hash(h, &i.parse::<u64>().ok()?.to_le_bytes()), None => hash(h, emoji.s("name")?.as_bytes()) })
}

struct Reaction { slot: usize, message: String, channel: String, emoji: Value, users: Vec<String>, asked: bool }

/// What's in the shared memory. `at` is 0 without the hook.
#[derive(Default)]
pub struct Shown { pub at: usize, used: usize, reactions: HashMap<u64, Reaction>, waiting: Vec<u64>, busy: bool }

impl Shown {
    pub fn new(at: usize) -> Self { Self { at, used: REST, ..Default::default() } }

    /// A list for the shared memory, and where it goes: how many, then for each a name and a picture (0x18, address, length).
    fn list(&mut self, who: &[(String, String)]) -> Option<(usize, Vec<u8>)> {
        let (at, mut b, mut text) = (self.at + self.used, vec![], vec![]);
        let texts = at + 8 + who.len() * 48;
        b.extend((who.len() as u64).to_le_bytes());
        for t in who.iter().flat_map(|w| [&w.0, &w.1]) {
            for n in [0x18, texts + text.len(), t.len()] { b.extend((n as u64).to_le_bytes()) }
            text.extend(t.bytes());
        }
        b.extend(text);
        if self.used + b.len() > ROOM { return None }
        self.used += b.len().next_multiple_of(8);
        Some((at, b))
    }
}

/// Off unless asked for: nobody has seen these avatars drawn yet. Until then there's the "Who Reacted" menu entry.
pub fn wanted() -> bool { std::env::var_os("CUTECORD_REACTION_AVATARS").is_some() }

/// Waits for what Discord asks. That starts before it has a window, so it has its own thread.
pub fn listen(app: &Arc<App>, pid: u32) {
    let at = app.reacted.lock().unwrap().at;
    if at == 0 { return }
    let (tell, ready) = std::sync::mpsc::channel();
    let app = app.clone();
    std::thread::spawn(move || unsafe {
        let mut m = std::mem::zeroed();
        // Makes the thread able to get messages.
        PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        SetTimer(std::ptr::null_mut(), 0, 1000, None);
        let _ = tell.send(GetCurrentThreadId());
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            if m.message == ASK { ask(&app, m.wParam as u64, m.lParam as usize) }
            // Another Discord was started.
            if app.reacted.lock().unwrap().at != at { break }
        }
    });
    launch::poke(pid, at, &ready.recv().unwrap_or(0).to_le_bytes());
    launch::poke(pid, at + 16, &LOOK.to_le_bytes());
}

/// Discord draws a reaction nobody told it about yet.
fn ask(app: &Arc<App>, k: u64, slot: usize) {
    let found = app.st().messages.iter().find_map(|(id, m)| {
        let r = m.msg.list("reactions").iter().find(|r| key(id, &r["emoji"]) == Some(k))?;
        Some((id.clone(), m.msg.s("channel_id")?.to_string(), r["emoji"].clone()))
    });
    if std::env::var_os("CUTECORD_SANDBOX").is_some() { eprintln!("reaction: {found:?}") }
    let Some((message, channel, emoji)) = found else { return };
    let mut s = app.reacted.lock().unwrap();
    s.reactions.insert(k, Reaction { slot, message, channel, emoji, users: vec![], asked: false });
    drop(s);
    want(app, k);
}

/// Puts a reaction in front of those to look up, unless it's not to be shown.
fn want(app: &Arc<App>, k: u64) {
    let mut s = app.reacted.lock().unwrap();
    let Some(r) = s.reactions.get(&k).filter(|r| !r.asked) else { return };
    if !allowed(app, r) { return }
    s.reactions.get_mut(&k).unwrap().asked = true;
    s.waiting.push(k);
    if std::mem::replace(&mut s.busy, true) { return }
    let app2 = app.clone();
    app.rt.spawn(async move {
        loop {
            let next = { let mut s = app2.reacted.lock().unwrap(); let n = s.waiting.pop(); if n.is_none() { s.busy = false } n };
            let Some(k) = next else { return };
            look_up(&app2, k).await;
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    });
}

/// The options about messages: how many reactions it has, and whether you can write there.
fn allowed(app: &App, r: &Reaction) -> bool {
    let (s, st) = (app.s(), app.st());
    if !s.plugins.who_reacted || st.messages.get(&r.message).is_some_and(|m| m.msg.list("reactions").len() > s.reaction_limit as usize) { return false }
    let g = st.channel_guild.get(&r.channel).and_then(|g| Some((g, st.guilds.get(g)?)));
    !(s.who_reacted_not_read_only && g.is_some_and(|(id, g)| g.channels.get(&r.channel).is_some_and(|c| g.permissions(id, &st.me, c) & 1 << 11 == 0)))
}

async fn look_up(app: &Arc<App>, k: u64) {
    let Some((ch, id, e, burst)) = ({
        let (s, st) = (app.reacted.lock().unwrap(), app.st());
        s.reactions.get(&k).map(|r| (r.channel.clone(), r.message.clone(), r.emoji.clone(), st.messages.get(&r.message).is_some_and(|m| m.msg.list("reactions").iter().any(|x| same_emoji(&x["emoji"], &r.emoji) && x["count_details"]["burst"].as_u64().is_some_and(|n| n > 0)))))
    }) else { return };
    let path = match (e.s("name").unwrap_or("_"), e.s("id")) { (n, Some(i)) => format!("{n}:{i}"), (n, None) => n.into() };
    let path: String = path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let mut users = vec![];
    // Super reactions are listed separately.
    for kind in 0..1 + burst as u8 {
        let Some(l) = app.lookup_json(&format!("/channels/{ch}/messages/{id}/reactions/{path}?limit=100&type={kind}")).await else { continue };
        let mut st = app.st();
        for u in l.as_array().into_iter().flatten() { st.note_user(u); if let Some(i) = u.s("id") { users.push(i.to_string()) } }
    }
    { let mut s = app.reacted.lock().unwrap(); let Some(r) = s.reactions.get_mut(&k) else { return }; for u in std::mem::take(&mut r.users) { if !users.contains(&u) { users.push(u) } } r.users = users; }
    show(app, k);
    app.redraw(&ch, &id);
}

/// Writes who reacted to where Discord looks.
fn show(app: &App, k: u64) {
    let mut s = app.reacted.lock().unwrap();
    let Some(r) = s.reactions.get(&k) else { return };
    let most = app.s().reactor_limit as usize;
    let few = allowed(app, r) && (most == 0 || r.users.len() <= most);
    let who: Vec<_> = { let st = app.st(); r.users.iter().filter(|_| few).map(|i| {
        let u = st.users.get(i);
        (u.and_then(|u| u.name.clone().or(Some(u.username.clone()))).unwrap_or_else(|| i.clone()), match u.and_then(|u| u.avatar.as_ref()) {
            Some(h) => format!("{}/avatars/{i}/{h}.webp?size=64", app.cdn),
            None => format!("{}/embed/avatars/{}.png", app.cdn, (i.parse::<u64>().unwrap_or(0) >> 22) % 6),
        })
    }).collect() };
    let slot = r.slot;
    let Some((at, b)) = s.list(&who) else { return };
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
        if d["emoji"].is_object() && !same_emoji(&r.emoji, &d["emoji"]) { continue }
        match (by, u) { (0, _) => r.users.clear(), (n, Some(u)) => { r.users.retain(|x| x != u); if n > 0 { r.users.push(u.into()) } } _ => {} }
    }
    drop(s);
    for k in keys { want(app, k); show(app, k) }
}

/// The options changed.
pub fn refresh(app: &Arc<App>) {
    let all: Vec<_> = app.reacted.lock().unwrap().reactions.iter().map(|(k, r)| (*k, r.channel.clone(), r.message.clone())).collect();
    for (k, ch, id) in all { want(app, k); show(app, k); app.redraw(&ch, &id) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;
    use windows_sys::Win32::System::Memory::*;
    // Calls rcx(rdx) with rdi and rsi as given.
    core::arch::global_asm!(r#"
    .globl cc_reacted_test
    cc_reacted_test:
        push rdi
        push rsi
        sub rsp, 0x28
        mov rax, rcx
        mov rcx, rdx
        mov rdi, r8
        mov rsi, r9
        call rax
        add rsp, 0x28
        pop rsi
        pop rdi
        ret
    "#);
    extern "C" { fn cc_reacted_test(f: usize, a: usize, rdi: u64, rsi: usize) -> usize; }
    static DID: Mutex<Vec<String>> = Mutex::new(vec![]);
    static ASKED: Mutex<[usize; 2]> = Mutex::new([0; 2]);
    fn did(s: String) { DID.lock().unwrap().push(s) }
    fn read<T: Copy>(p: usize) -> T { unsafe { (p as *const T).read_unaligned() } }
    fn text(p: usize) -> String { unsafe { String::from_utf8_lossy(std::slice::from_raw_parts(read::<usize>(p + 8) as *const u8, read(p + 16))).into() } }
    extern "C" fn children(row: usize) -> usize { did(format!("children {row}")); row }
    static THEME: [usize; 4] = [0, 0, 2, 1000];
    extern "C" fn theme(cx: usize) -> usize { did(format!("theme {cx}")); THEME.as_ptr() as usize }
    extern "C" fn next(cx: usize) -> usize { cx + 1 }
    extern "C" fn stack(p: usize, theme: usize) -> usize {
        assert_eq!((read::<usize>(p), read::<u8>(p + 0x18), read::<u8>(p + 0x30), read::<usize>(p + 0x48), read::<u64>(p + 0x50)), (0, 0x18, 0xff, 0, LOOK));
        let l: Vec<_> = (0..read::<usize>(p + 16)).map(|i| read::<usize>(p + 8) + i * 48).map(|i| format!("{}={}", text(i), text(i + 24))).collect();
        did(format!("{} {} {theme}", text(p + 0x18), l.join(" ")));
        77
    }
    extern "C" fn add(p: usize, c: usize) -> usize { did(format!("add {c}")); p + 1 }
    extern "C" fn post(t: u32, m: u32, k: usize, slot: usize) -> i32 { did(format!("ask {t} {m:x}")); *ASKED.lock().unwrap() = [k, slot]; 1 }

    #[test]
    fn avatars_are_asked_for_once_and_then_drawn() {
        let mut mem = vec![0u64; ROOM / 8];
        let at = mem.as_mut_ptr() as usize;
        let post = [post as *const () as usize];
        let (mut code, fill, slots) = code();
        for (i, f) in [at, children as *const () as usize, theme as *const () as usize, stack as *const () as usize, add as *const () as usize, post.as_ptr() as usize, next as *const () as usize].into_iter().enumerate() { code[slots + i * 8..][..8].copy_from_slice(&f.to_le_bytes()) }
        let took = || std::mem::take(&mut *DID.lock().unwrap());
        let name = "👍";
        let plain = [0usize, 9, 9, name.as_ptr() as usize, name.len()];
        let custom = [1usize, 1234567890123456789, 0, 0, 0];
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            p.copy_from(code.as_ptr(), code.len());
            let draw = |e: &[usize; 5]| cc_reacted_test(p as usize + fill, 5, 42, e.as_ptr() as usize);
            ((at + 16) as *mut u64).write_volatile(LOOK);
            // Nobody to ask yet.
            assert_eq!((draw(&plain), took()), (5, vec!["children 5".to_string()]));
            (at as *mut u32).write_volatile(3);
            assert_eq!((draw(&plain), took()), (5, vec!["children 5".to_string(), format!("ask 3 {ASK:x}")]));
            assert_eq!((draw(&plain), took()), (5, vec!["children 5".to_string()]));
            let [k, slot] = *ASKED.lock().unwrap();
            assert_eq!(Some(k as u64), key("42", &json!({ "id": null, "name": name })));
            let mut s = Shown::new(at);
            let mut put = |who: &[(String, String)]| { let (a, b) = s.list(who).unwrap(); (a as *mut u8).copy_from(b.as_ptr(), b.len()); ((slot + 8) as *mut usize).write_volatile(a) };
            put(&[("Bob".into(), "http://a/1".into()), ("Ann".into(), "http://a/2".into())]);
            // Without a context there's nothing to ask for the theme.
            assert_eq!((draw(&plain), took()), (5, vec!["children 5".to_string()]));
            assert_eq!(cc_reacted_test(p as usize, 8, 0, 0), 9);
            assert_eq!((draw(&plain), took()), (6, ["children 5", "theme 8", "who-reacted Bob=http://a/1 Ann=http://a/2 1016", "add 77"].map(String::from).to_vec()));
            put(&[]);
            assert_eq!((draw(&plain), took()), (5, vec!["children 5".to_string()]));
            draw(&custom);
            assert_eq!(Some(ASKED.lock().unwrap()[0] as u64), key("42", &json!({ "id": "1234567890123456789", "name": "x" })));
        }
    }
}
