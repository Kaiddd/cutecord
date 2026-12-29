//! cutecord's side of `inside.rs`: finds the few functions of Discord's that see its connection and requests, puts that
//! program next to them, and answers what it asks. Nothing here opens a connection: Discord does all of that itself.
use crate::{
    inside::*,
    launch::Proc,
    scan::{Patch, Pe},
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    ffi::c_void,
    future::Future,
    mem::{offset_of, size_of},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use windows_sys::Win32::{
    Foundation::*,
    System::{
        Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory},
        LibraryLoader::{GetModuleHandleA, GetProcAddress},
        Memory::*,
        Threading::*,
    },
};

include!(concat!(env!("OUT_DIR"), "/inside_image.rs"));
const IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/inside.bin"));
pub const ROOM: usize = size_of::<Room>();

/// Code as hexadecimal bytes; `..` is any byte and `*4` any four, for what every version has somewhere else.
fn pattern(p: &str) -> Result<regex::bytes::Regex> {
    let t: String = p
        .split(' ')
        .map(|t| match t {
            ".." => ".".into(),
            _ => match t.strip_prefix('*') {
                Some(n) => format!(".{{{n}}}"),
                None => format!(r"\x{t}"),
            },
        })
        .collect();
    Ok(regex::bytes::Regex::new(&format!("(?s-u){t}"))?)
}
struct Code<'a> {
    pe: &'a Pe,
}
impl Code<'_> {
    fn all(&self, p: &str) -> Result<Vec<usize>> {
        self.pe.code_matches(&pattern(p)?)
    }
    fn one(&self, what: &str, p: &str) -> Result<usize> {
        let l = self.all(p)?;
        if l.len() == 1 {
            Ok(l[0])
        } else {
            bail!("connection: found {} places for {what}", l.len())
        }
    }
    /// Where the relative address at `at` leads.
    fn to(&self, at: usize) -> Result<usize> {
        let b = self.pe.bytes(at, 4).context("code")?;
        Ok((at as i64 + 4 + i32::from_le_bytes(b.try_into()?) as i64) as usize)
    }
}

/// Discord's allocator (size, align), and what gives its memory back (at, size, align).
pub fn allocator(pe: &Pe) -> Result<(usize, usize)> {
    let c = Code { pe };
    let alloc = *c
        .all("56 57 48 83 ec 28 48 89 d7 48 89 ce 48 8b 15 *4 48 85 d2 74 13 48 8d 0d *4 49 89 f0 e8 *4 84 c0 74 29 48 8d 0d *4 48 89 fa 49 89 f0 e8")?
        .first()
        .context("connection: no allocator")?;
    let free = c.one("the allocator", "56 48 83 ec 20 48 89 d6 48 89 ca 48 8d 0d *4 49 89 f1 e8 *4 48 8b 05 *4 48 85 c0 74 08 f0 48 29 35")?;
    Ok((alloc, free))
}

/// Discord's functions, by their place in the program's list; the calls to change; and the kind of the command that asks
/// for members. The patterns contain where things are in Discord's data, so if that changes, nothing is found.
fn places(pe: &Pe) -> Result<(Vec<(usize, usize)>, Vec<(usize, usize)>, Option<usize>)> {
    let c = Code { pe };
    let text = c.one("messages", "56 48 83 ec 70 48 89 ce 0f 28 84 24 a0 00 00 00 4c 89 4c 24 60 c6 44 24 68 01 48 c7 44 24 48 00 00 00 00 4c 89 44 24 38 4c 89 4c 24 40 0f 11 44 24 20 4c 8d 44 24 38 4c 8d 4c 24 48 e8")?;
    let handle = c.to(text + 0x3d)?;
    // The loop of the connection has a call for text messages, and the wait.
    let [t] = pe.callers(text)?[..] else { bail!("connection: the loop wasn't found") };
    let (from, to) = pe.function_range(t)?;
    let wait: Vec<usize> = c.all("4c 89 f1 4c 8b 85 *4 e8 *4 90 48 8b b5 *4 48 83 fe fe 0f 84")?.into_iter().filter(|a| (from..to).contains(a)).collect();
    let [wait] = wait[..] else { bail!("connection: found {} waits", wait.len()) };
    let wait = c.to(wait + 11)?;
    let (a, b) = pe.function_range(wait)?;
    let w = pe.bytes(a, b - a).context("code")?;
    // "A message came", "nothing yet", and the bit that says not to read.
    for (what, p) in [("message", "48 c7 06 1b 00 00 00"), ("nothing", "48 c7 06 fe ff ff ff"), ("bits", "0f b7 03")] {
        if !pattern(p)?.is_match(w) {
            bail!("connection: the wait has no {what}")
        }
    }
    let encode = c.one("what is sent", "48 89 d7 48 89 ce 49 8b 48 08 4c 89 45 .. 49 8b 50 10 *4 e8 *4 90 *4 48 8d 4d .. 48 89 fa 4c 8b 45 .. e8 *4 90 48 8b 45 .. 48 8b 4d .. 48 89 4e 18 0f 10 45 .. 0f 11 46 08 48 83 c8 02 48 89 06")?;
    let start = c.one("requests", "45 8b b1 c8 00 00 00 41 83 fe ff 74 .. 41 80 b9 d0 00 00 00 01 75")?;
    let copy = c.one("copies of requests", "48 89 d6 48 89 cb 0f b6 82 d0 00 00 00 83 f8 0a *6 0f 83 *4 48 8d 96 98 00 00 00")?;
    let headers = c.one("headers", "48 8d 4d .. e8 *4 90 48 8d 4d .. e8 *4 90 48 8d 7d .. b9 0c 00 00 00 4c 8b 85 *4 4c 89 c6 f3 48 a5 49 8b 50 60")?;
    let empty = c.one("empty headers", "48 8d 8d *4 e8 *4 90 48 8d 45 .. 44 89 68 70 0f 57 c0 0f 11 40 60")?;
    // An answer: 0x60 bytes of headers, the body, the status.
    c.one("answers", "48 8d 7b 28 48 8d 75 .. b9 0a 00 00 00 f3 48 a5 66 44 89 73 78")?;
    let (alloc, free) = allocator(pe)?;
    let (encode, start, copy) = (pe.function_start(encode)?, pe.function_start(start)?, pe.function_start(copy)?);
    let end = pe.sections.iter().map(|s| s.rva + s.vsize).max().context("sections")?;
    let functions = vec![
        (HANDLE, handle),
        (WAIT, wait),
        (ENCODE, encode),
        (START, start),
        (COPY, copy),
        (NO_HEADERS, c.to(empty + 8)?),
        (DROP_HEADERS, c.to(headers + 15)?),
        (ALLOC, alloc),
        (FREE, free),
        (FROM, 0),
        (TO, end),
    ];
    let mut calls = vec![];
    for (hook, f, most) in [(0, handle, 6), (1, wait, 1), (2, encode, 100), (3, start, 6)] {
        let l = pe.callers(f)?;
        if l.is_empty() || l.len() > most {
            bail!("connection: {} calls of part {hook}", l.len())
        }
        calls.extend(l.into_iter().map(|a| (a + 1, HOOKS[hook])));
    }
    Ok((functions, calls, members(&c)))
}

/// ServerInfo: which of the client's commands is "members with these ids".
fn members(c: &Code) -> Option<usize> {
    let f = c.one("commands", "56 48 83 ec 60 49 89 d0 48 89 ce 48 8b 02 48 83 e8 02 b9 01 00 00 00 48 0f 43 c8 0f b6 52 50 48 8d 05 *4 48 63 0c 88").ok()?;
    let table = c.to(f + 0x22).ok()?;
    let is = pattern("41 0f 10 40 10 41 0f 10 48 28 49 83 78 38 ff 49 8b 40 48 0f 84").ok()?;
    let mut l = (0..40).filter(|i| {
        c.pe.bytes(table + i * 4, 4).is_some_and(|b| {
            let to = table as i64 + i32::from_le_bytes(b.try_into().unwrap()) as i64;
            c.pe.bytes(to as usize, 21).is_some_and(|b| is.is_match(b))
        })
    });
    let n = l.next()?;
    l.next().is_none().then_some(n + 2)
}

pub fn find(pe: &Pe) -> Result<(Extension, Option<usize>)> {
    let (functions, calls, members) = places(pe)?;
    let at = |i: usize| CONFIG + i * 8;
    let calls = calls
        .into_iter()
        .map(|(rva, to)| Ok((Patch { what: "connection".into(), rva, old: pe.bytes(rva, 4).context("code")?.into(), new: vec![] }, to)))
        .collect::<Result<_>>()?;
    Ok((
        Extension::program(IMAGE, CONFIG, ADDRESSES, functions.into_iter().map(|(i, f)| (at(i), f)).collect(), &[(at(BASE), 0), (at(TABLE), UNWIND.0)], calls),
        members,
    ))
}

/// What to do with a request of Discord's.
pub enum Reply {
    /// Let it go out like this, and show the answer if asked to.
    Pass(bool),
    Change(Vec<u8>, bool),
    /// It doesn't go out: this is the answer.
    Local(u16, Vec<u8>),
}
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub body: Vec<u8>,
}
/// Who answers.
pub trait Side: Send + Sync + 'static {
    /// A message to Discord's client, or from it. `None`: it stays as it is.
    fn incoming(self: &Arc<Self>, text: &[u8]) -> Option<String>;
    fn outgoing(self: &Arc<Self>, text: &[u8]) -> Option<String>;
    fn request(self: Arc<Self>, r: Arc<Request>) -> impl Future<Output = Reply> + Send;
    fn response(self: Arc<Self>, r: Arc<Request>, body: Vec<u8>) -> impl Future<Output = Option<Vec<u8>>> + Send;
    /// Every two seconds.
    fn tick(self: &Arc<Self>);
}

const METHODS: [&str; 9] = ["OPTIONS", "GET", "POST", "PUT", "DELETE", "HEAD", "TRACE", "CONNECT", "PATCH"];
/// Memory that Discord may still use after the request that got it.
const LATER: Duration = Duration::from_secs(600);

#[derive(Default)]
struct Out {
    backlog: VecDeque<String>,
    queued: usize,
    wants: usize,
    commands: usize,
    epoch: usize,
    number: usize,
    later: VecDeque<(Instant, usize)>,
    waiting: HashMap<usize, oneshot::Sender<(u16, Vec<u8>)>>,
    watched: BTreeMap<usize, Arc<Request>>,
    /// Where the API is, from Discord's own requests.
    api: String,
    /// Cleared before cancelling pending work on an account switch.
    account: Option<u64>,
}

/// The connection to one running Discord.
pub struct Link {
    h: HANDLE,
    room: usize,
    ask: HANDLE,
    kick: HANDLE,
    done: HANDLE,
    members: Option<usize>,
    out: Mutex<Out>,
}
unsafe impl Send for Link {}
unsafe impl Sync for Link {}
impl Drop for Link {
    fn drop(&mut self) {
        unsafe {
            for h in [self.h, self.ask, self.kick, self.done] {
                CloseHandle(h);
            }
        }
    }
}

impl Link {
    /// `room`: the shared memory of a Discord that doesn't run yet.
    pub fn new(p: &Proc, room: usize, members: Option<usize>) -> Result<Arc<Self>> {
        unsafe { Self::with(p.h, room, members) }
    }
    unsafe fn with(process: HANDLE, room: usize, members: Option<usize>) -> Result<Arc<Self>> {
        let me = GetCurrentProcess();
        let give = |h: HANDLE, access: u32, how: u32| {
            let mut o = std::ptr::null_mut();
            if DuplicateHandle(me, h, process, &mut o, access, 0, how) == 0 {
                bail!("connection: sharing an event failed")
            }
            Ok(o as usize)
        };
        let event = || CreateEventW(std::ptr::null(), 0, 0, std::ptr::null());
        let mut h = std::ptr::null_mut();
        if DuplicateHandle(me, process, me, &mut h, 0, 0, DUPLICATE_SAME_ACCESS) == 0 {
            bail!("connection: no access to Discord")
        }
        let l = Self { h, room, ask: event(), kick: event(), done: event(), members, out: Default::default() };
        // cutecord itself, only to notice when it's gone.
        for (o, v) in [
            (offset_of!(Room, ask), give(l.ask, 0, DUPLICATE_SAME_ACCESS)?),
            (offset_of!(Room, kick), give(l.kick, 0, DUPLICATE_SAME_ACCESS)?),
            (offset_of!(Room, done), give(l.done, 0, DUPLICATE_SAME_ACCESS)?),
            (offset_of!(Room, cute), give(me, PROCESS_SYNCHRONIZE, 0)?),
            (offset_of!(Room, unwind), UNWIND.1),
        ] {
            l.write(o, &[v])?
        }
        let k = GetModuleHandleA(c"kernel32.dll".as_ptr() as _);
        for (i, n) in [c"WaitForMultipleObjects", c"SetEvent", c"VirtualFree", c"CreateThread", c"RtlAddFunctionTable"].into_iter().enumerate() {
            l.write(offset_of!(Room, os) + i * 8, &[GetProcAddress(k, n.as_ptr() as _).context("kernel32")? as usize])?
        }
        l.poke(room + offset_of!(Room, hold), &1u32.to_le_bytes())?;
        Ok(Arc::new(l))
    }

    fn poke(&self, at: usize, b: &[u8]) -> Result<()> {
        if unsafe { WriteProcessMemory(self.h, at as _, b.as_ptr() as _, b.len(), std::ptr::null_mut()) } == 0 {
            bail!("writing to Discord failed")
        }
        Ok(())
    }
    fn write(&self, o: usize, v: &[usize]) -> Result<()> {
        self.poke(self.room + o, unsafe { std::slice::from_raw_parts(v.as_ptr() as _, v.len() * 8) })
    }
    fn peek(&self, at: usize, n: usize) -> Option<Vec<u8>> {
        let mut b: Vec<u8> = Vec::with_capacity(n);
        unsafe {
            if n != 0 && ReadProcessMemory(self.h, at as _, b.as_mut_ptr() as _, n, std::ptr::null_mut()) == 0 {
                return None;
            }
            b.set_len(n)
        }
        Some(b)
    }
    fn words<const N: usize>(&self, o: usize) -> Option<[usize; N]> {
        let b = self.peek(self.room + o, N * 8)?;
        Some(std::array::from_fn(|i| usize::from_le_bytes(b[i * 8..][..8].try_into().unwrap())))
    }
    /// Puts bytes into Discord's memory.
    fn give(&self, b: &[u8]) -> Option<usize> {
        let at = unsafe { VirtualAllocEx(self.h, std::ptr::null(), b.len().max(1), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
        (at != 0 && self.poke(at, b).is_ok()).then_some(at)
    }
    fn wake(&self) {
        unsafe {
            SetEvent(self.kick);
        }
    }

    /// Answers a question. `stays`: Discord uses the text for longer than it takes to read.
    fn answer(&self, slot: usize, id: usize, what: usize, code: usize, text: Option<&[u8]>, stays: bool) {
        let at = match text {
            Some(t) => self.give(t),
            None => Some(0),
        };
        // Without memory for it, everything stays as it was.
        let v = match at {
            Some(at) => [what, code, at, text.map_or(0, <[u8]>::len), if stays { 0 } else { at }],
            None => [0; 5],
        };
        if stays {
            if let Some(at) = at.filter(|a| *a != 0) {
                self.out.lock().unwrap().later.push_back((Instant::now() + LATER, at))
            }
        }
        let o = offset_of!(Room, slots) + slot * size_of::<Slot>();
        if self.write(o + offset_of!(Slot, answer), &v).is_ok() {
            let _ = self.write(o + offset_of!(Slot, answered), &[id]);
        }
        unsafe {
            SetEvent(if slot < 2 { self.done } else { self.kick });
        }
    }

    /// Answers for as long as Discord runs.
    pub fn serve<S: Side>(self: &Arc<Self>, side: &Arc<S>, rt: &tokio::runtime::Handle) {
        let (mut seen, mut last) = ([0usize; SLOTS], Instant::now());
        const HEAD: usize = offset_of!(Slot, b) / 8 + 2;
        loop {
            let wait = if self.out.lock().unwrap().backlog.is_empty() { 2000 } else { 20 };
            let on = [self.ask, self.h];
            match unsafe { WaitForMultipleObjects(2, on.as_ptr(), 0, wait) } {
                WAIT_OBJECT_0 | WAIT_TIMEOUT => {}
                _ => return,
            }
            for (i, seen) in seen.iter_mut().enumerate() {
                let o = offset_of!(Room, slots) + i * size_of::<Slot>();
                let Some([id]) = self.words::<1>(o + offset_of!(Slot, id)) else { return };
                if id == *seen {
                    continue;
                }
                *seen = id;
                // Its number is written after all the rest.
                let Some([_, kind, num, a0, a1, b0, b1]) = self.words::<HEAD>(o) else { return };
                let (a, b) = (if kind == RESULT { vec![] } else { self.peek(a0, a1).unwrap_or_default() }, self.peek(b0, b1).unwrap_or_default());
                match kind {
                    INCOMING | OUTGOING => {
                        let new = if kind == INCOMING { side.incoming(&b) } else { side.outgoing(&b) };
                        self.answer(i, id, if new.is_some() { CHANGED } else { 0 }, 0, new.as_deref().map(str::as_bytes), false);
                    }
                    REQUEST => {
                        let r = Arc::new(Request { method: METHODS.get(num).copied().unwrap_or(""), url: String::from_utf8_lossy(&a).into(), body: b });
                        self.note_api(&r.url);
                        let (l, side) = (self.clone(), side.clone());
                        rt.spawn(async move {
                            let reply = side.request(r.clone()).await;
                            if let Reply::Pass(true) | Reply::Change(_, true) = reply {
                                let w = &mut l.out.lock().unwrap().watched;
                                w.insert(id, r);
                                while w.len() > 200 {
                                    w.pop_first();
                                }
                            }
                            match reply {
                                Reply::Pass(watch) => l.answer(i, id, 0, watch as usize, None, false),
                                Reply::Change(b, watch) => l.answer(i, id, CHANGED, watch as usize, Some(&b), true),
                                Reply::Local(code, b) => l.answer(i, id, LOCAL, code as usize, Some(&b), false),
                            }
                        });
                    }
                    RESPONSE => {
                        let Some(r) = self.out.lock().unwrap().watched.remove(&num) else {
                            self.answer(i, id, 0, 0, None, false);
                            continue;
                        };
                        let (l, side) = (self.clone(), side.clone());
                        rt.spawn(async move {
                            let new = side.response(r, b).await;
                            l.answer(i, id, if new.is_some() { CHANGED } else { 0 }, 0, new.as_deref(), false)
                        });
                    }
                    RESULT => {
                        if let Some(tx) = self.out.lock().unwrap().waiting.remove(&a0) {
                            let _ = tx.send((num as u16, b));
                        }
                        self.answer(i, id, 0, 0, None, false)
                    }
                    _ => self.answer(i, id, 0, 0, None, false),
                }
            }
            if last.elapsed() >= Duration::from_secs(2) {
                last = Instant::now();
                side.tick();
                self.clean()
            }
            self.flush();
        }
    }
    fn clean(&self) {
        let mut out = self.out.lock().unwrap();
        // One that still waits for the connection needs its memory.
        if self.words::<1>(offset_of!(Room, commands_taken)) != Some([out.commands]) {
            return;
        }
        while out.later.front().is_some_and(|l| l.0 < Instant::now()) {
            let (_, at) = out.later.pop_front().unwrap();
            unsafe {
                VirtualFreeEx(self.h, at as *mut c_void, 0, MEM_RELEASE);
            }
        }
    }

    // ---- messages for the client ----

    /// Discord logs in: what was meant for the session before is void, and so is what it was still to ask.
    pub fn logs_in(&self) {
        let mut out = self.out.lock().unwrap();
        out.account = None;
        out.backlog.clear();
        let Some([taken]) = self.words::<1>(offset_of!(Room, wants_taken)) else { return };
        for n in taken..out.wants {
            let entry = offset_of!(Room, want) + n % FEW * 48;
            if let Some([id]) = self.words::<1>(entry) {
                if self.write(entry, &[0]).is_ok() {
                    out.waiting.remove(&id);
                }
            }
        }
    }
    /// The session runs. `new`: it's another one, maybe with another account.
    pub fn runs(&self, new: bool, account: Option<u64>) {
        if new {
            let mut out = self.out.lock().unwrap();
            out.account = account;
            out.epoch += 1;
            let _ = self.write(offset_of!(Room, epoch), &[out.epoch]);
        }
        let _ = self.poke(self.room + offset_of!(Room, hold), &0u32.to_le_bytes());
    }
    /// Has the client read these as if Discord had sent them.
    pub fn send(&self, l: impl IntoIterator<Item = String>) {
        self.out.lock().unwrap().backlog.extend(l);
        self.flush()
    }
    fn flush(&self) {
        let mut out = self.out.lock().unwrap();
        if out.backlog.is_empty() {
            return;
        }
        let Some([taken]) = self.words::<1>(offset_of!(Room, taken)) else { return };
        let n = out.backlog.len().min(QUEUE.saturating_sub(out.queued - taken));
        if n == 0 {
            return;
        }
        let l: Vec<String> = out.backlog.drain(..n).collect();
        // All in one piece of memory, which the last of them gives back.
        let Some(at) = self.give(l.concat().as_bytes()) else { return };
        let mut o = at;
        for (i, t) in l.iter().enumerate() {
            let _ = self.write(offset_of!(Room, queue) + (out.queued + i) % QUEUE * 24, &[o, t.len(), if i + 1 == n { at } else { 0 }]);
            o += t.len();
        }
        out.queued += n;
        let _ = self.write(offset_of!(Room, queued), &[out.queued]);
        drop(out);
        self.wake();
    }

    // ---- questions to Discord, only when the user asks for something ----

    fn note_api(&self, url: &str) {
        let Some(i) = url.find("/api/v") else { return };
        let end = i + 6 + url[i + 6..].bytes().take_while(u8::is_ascii_digit).count();
        let mut out = self.out.lock().unwrap();
        if out.api != url[..end] {
            out.api = url[..end].into()
        }
    }
    /// Has Discord's client make a request, like one of its own. One with a body (JSON) needs a new message of the client's
    /// in this session, to be like that one.
    pub async fn fetch(&self, method: &str, path: &str, body: &str, account: Option<u64>) -> Option<(u16, Value)> {
        let m = METHODS.iter().position(|m| *m == method)?;
        let (rx, id, entry) = {
            let mut out = self.out.lock().unwrap();
            // Check under the same lock as logs_in, including time spent waiting our turn.
            if account.is_some() && out.account != account {
                return None;
            }
            let [taken] = self.words::<1>(offset_of!(Room, wants_taken))?;
            if out.api.is_empty() || out.wants - taken >= FEW {
                return None;
            }
            let url = format!("{}{path}", out.api);
            let at = self.give(&[url.as_bytes(), body.as_bytes()].concat())?;
            out.later.push_back((Instant::now() + LATER, at));
            out.number += 1;
            let (id, entry) = (out.number, offset_of!(Room, want) + out.wants % FEW * 48);
            let (tx, rx) = oneshot::channel();
            out.waiting.insert(id, tx);
            self.write(entry, &[id, m, at, url.len(), at + url.len(), body.len()]).ok()?;
            out.wants += 1;
            self.write(offset_of!(Room, wants), &[out.wants]).ok()?;
            (rx, id, entry)
        };
        self.wake();
        match tokio::time::timeout(Duration::from_secs(10), rx).await {
            Ok(Ok((code, b))) if code != 0 => Some((code, serde_json::from_slice(&b).unwrap_or(Value::Null))),
            Ok(_) => None,
            Err(_) => {
                // If it hasn't gone out by now, it won't.
                let mut out = self.out.lock().unwrap();
                out.waiting.remove(&id);
                if self.words::<1>(entry) == Some([id]) {
                    let _ = self.write(entry, &[0]);
                }
                None
            }
        }
    }
    /// Has the client ask for members of a server, exactly like it does itself. It gets the answer too.
    pub fn members(&self, guild: u64, ids: &[u64]) -> Option<()> {
        self.command(guild, ids, "", None)
    }
    /// Has the client say this to Discord: `{"op":..,"d":..}`. It goes out in place of a command it knows how to make.
    pub fn say(&self, text: &str) -> Option<()> {
        self.command(0, &[0], &"0".repeat(text.len().max(ZEROS)), Some(text))
    }
    fn command(&self, guild: u64, ids: &[u64], nonce: &str, instead: Option<&str>) -> Option<()> {
        let kind = self.members?;
        // Not without a session.
        if self.peek(self.room + offset_of!(Room, hold), 4)? != [0; 4] {
            return None;
        }
        let mut out = self.out.lock().unwrap();
        let [taken] = self.words::<1>(offset_of!(Room, commands_taken))?;
        if out.commands - taken >= FEW {
            return None;
        }
        let mut b: Vec<u8> = [guild].iter().chain(ids).flat_map(|i| i.to_le_bytes()).collect();
        b.extend(nonce.bytes());
        let text = b.len();
        b.extend(instead.unwrap_or("").bytes());
        let at = self.give(&b)?;
        out.later.push_back((Instant::now() + LATER, at));
        // Lists that own nothing: the servers, the people, the nonce (`NONE` as its size: it has none). Without presences.
        const NONE: usize = usize::MAX;
        let o = offset_of!(Room, command) + out.commands % FEW * 96;
        self.write(o, &[kind, 0, at, 1, 0, at + 8, ids.len(), if nonce.is_empty() { NONE } else { 0 }, at + 8 + ids.len() * 8, nonce.len(), 0, 0]).ok()?;
        self.write(offset_of!(Room, instead) + out.commands % FEW * 16, &[at + text, instead.map_or(0, str::len)]).ok()?;
        out.commands += 1;
        self.write(offset_of!(Room, commands), &[out.commands]).ok()?;
        drop(out);
        self.wake();
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        alloc::Layout,
        sync::atomic::{AtomicIsize, AtomicU64, AtomicUsize, Ordering::*},
        task::{Context as Cx, Poll, Waker},
    };

    // Stand-ins for Discord's functions, with the same data.
    static LIVE: AtomicIsize = AtomicIsize::new(0);
    static HEARD: Mutex<Vec<String>> = Mutex::new(vec![]);
    static SENT: Mutex<Vec<String>> = Mutex::new(vec![]);
    static MADE: Mutex<Vec<(u8, String, String)>> = Mutex::new(vec![]);
    static LET_GO: AtomicUsize = AtomicUsize::new(0);
    /// Which method the requests that were made had when they were copied.
    static LIKE: Mutex<Vec<usize>> = Mutex::new(vec![]);
    fn text(at: usize, len: usize) -> String {
        unsafe { String::from_utf8_lossy(std::slice::from_raw_parts(at as *const u8, len)).into() }
    }
    extern "win64" fn alloc(size: usize, align: usize) -> usize {
        LIVE.fetch_add(size as isize, SeqCst);
        unsafe { std::alloc::alloc(Layout::from_size_align(size, align).unwrap()) as usize }
    }
    extern "win64" fn free(at: usize, size: usize, align: usize) {
        LIVE.fetch_sub(size as isize, SeqCst);
        unsafe { std::alloc::dealloc(at as _, Layout::from_size_align(size, align).unwrap()) }
    }
    fn put_text(t: &str) -> [usize; 3] {
        if t.is_empty() {
            return [0, 1, 0];
        }
        let at = alloc(t.len(), 1);
        unsafe { std::ptr::copy_nonoverlapping(t.as_ptr(), at as *mut u8, t.len()) }
        [t.len(), at, t.len()]
    }
    extern "win64" fn handle(out: usize, session: usize, t: *const [usize; 2], times: usize, a: usize, b: usize) -> usize {
        assert_eq!((session, times, a, b), (2, 4, 5, 6));
        let t = unsafe { *t };
        HEARD.lock().unwrap().push(if t[0] == 0 {
            let v = unsafe { *(t[1] as *const [usize; 3]) };
            text(v[1], v[2])
        } else {
            text(t[0], t[1])
        });
        out
    }
    extern "win64" fn encode(out: usize, _: usize, t: *const [usize; 3]) -> usize {
        let t = unsafe { *t };
        SENT.lock().unwrap().push(text(t[1], t[2]));
        out
    }
    extern "win64" fn wait(out: *mut usize, _: usize, _: usize) -> usize {
        unsafe { *out = -2isize as usize }
        out as usize
    }
    // Headers are one allocation of 24 bytes.
    extern "win64" fn no_headers(out: *mut usize) {
        unsafe {
            *out = 0;
            *out.add(1) = alloc(24, 8)
        }
    }
    extern "win64" fn drop_headers(p: *const usize) {
        unsafe { free(*p.add(1), 24, 8) }
    }
    extern "win64" fn copy(out: *mut usize, from: *const usize) -> usize {
        unsafe {
            std::ptr::copy_nonoverlapping(from, out, 40);
            no_headers(out);
            let u = put_text(&text(*from.add(0xa0 / 8), *from.add(0xa8 / 8)));
            for i in 0..3 {
                *out.add(0x98 / 8 + i) = u[i]
            }
            for o in [0x100, 0x128] {
                let x = *from.add(o / 8);
                if x != 0 {
                    (*(x as *const AtomicUsize)).fetch_add(1, SeqCst);
                }
            }
            if *from.add(0x60 / 8) == 1 {
                *out.add(0x60 / 8) = 1;
                let f: extern "win64" fn(*mut usize, usize, usize, usize) = std::mem::transmute(*(*from.add(0x68 / 8) as *const usize));
                f(out.add(0x68 / 8), from as usize + 0x80, *from.add(0x70 / 8), *from.add(0x78 / 8))
            }
        }
        out as usize
    }
    #[repr(C)]
    struct Made {
        req: [usize; 40],
        polls: usize,
    }
    #[repr(C)]
    struct Table {
        drop: extern "win64" fn(*mut Made),
        size: usize,
        align: usize,
        poll: extern "win64" fn(*mut usize, *mut Made, *mut Cx) -> *mut usize,
    }
    static MADE_TABLE: Table = Table { drop: drop_made, size: size_of::<Made>(), align: 8, poll: poll_made };
    // A body of Discord's is copied by its first function and freed by its fifth.
    extern "win64" fn copy_bytes(out: *mut [usize; 4], _: usize, at: usize, len: usize) {
        unsafe { *out = [bytes_table(), put_text(&text(at, len))[1], len, OWNER] }
    }
    /// It gets the body's owner itself, not where that is.
    const OWNER: usize = 0x77;
    extern "win64" fn drop_bytes(owner: usize, at: usize, len: usize) {
        assert_eq!(owner, OWNER);
        free(at, len, 1)
    }
    fn bytes_table() -> usize {
        static T: std::sync::OnceLock<Box<[usize; 5]>> = std::sync::OnceLock::new();
        T.get_or_init(|| Box::new([copy_bytes as *const () as usize, 0, 0, 0, drop_bytes as *const () as usize])).as_ptr() as usize
    }
    extern "win64" fn drop_made(m: *mut Made) {
        unsafe {
            let r = &(*m).req;
            LET_GO.fetch_add(1, SeqCst);
            drop_headers(r.as_ptr());
            if r[0x98 / 8] != 0 {
                free(r[0xa0 / 8], r[0x98 / 8], 1)
            }
            if r[0x60 / 8] == 1 {
                let d: extern "win64" fn(usize, usize, usize) = std::mem::transmute(*(r[0x68 / 8] as *const usize).add(4));
                d(r[0x80 / 8], r[0x70 / 8], r[0x78 / 8])
            }
            for o in [0x100, 0x128] {
                if r[o / 8] != 0 {
                    (*(r[o / 8] as *const AtomicUsize)).fetch_sub(1, SeqCst);
                }
            }
        }
    }
    extern "win64" fn poll_made(out: *mut usize, m: *mut Made, cx: *mut Cx) -> *mut usize {
        unsafe {
            (*m).polls += 1;
            // Not ready the first time.
            if (*m).polls == 1 {
                (*cx).waker().wake_by_ref();
                *out = -2isize as usize;
                return out;
            }
            let r = &(*m).req;
            let (url, body) = (text(r[0xa0 / 8], r[0xa8 / 8]), if r[0x60 / 8] == 1 { text(r[0x70 / 8], r[0x78 / 8]) } else { String::new() });
            LIKE.lock().unwrap().push(r[0xb0 / 8]);
            MADE.lock().unwrap().push((r[0xd0 / 8] as u8, url.clone(), body));
            if url.contains("broken") {
                *out = -1isize as usize;
                return out;
            }
            no_headers(out);
            let b = put_text(if url.contains("empty") { "" } else { r#"{"from":"discord"}"# });
            for i in 0..3 {
                *out.add(0x60 / 8 + i) = b[i]
            }
            *out.add(0x78 / 8) = if url.contains("lost") { 404 } else { 200 };
        }
        out
    }
    static OWNERS: AtomicU64 = AtomicU64::new(0);
    extern "C" fn start(client: *const usize, transport: *const [usize; 2], req: *const [usize; 40]) -> u128 {
        unsafe {
            assert!((*(*client as *const AtomicUsize)).load(SeqCst) > 0 && (*transport)[1] == 77);
            OWNERS.fetch_add(1, SeqCst);
            let m = alloc(size_of::<Made>(), 8) as *mut Made;
            m.write(Made { req: *req, polls: 0 });
            // Two words come back in two registers; only the shim below can do that here.
            (&MADE_TABLE as *const _ as usize as u128) << 64 | m as usize as u128
        }
    }
    // rax and rdx, which `u128` isn't returned in on Windows.
    core::arch::global_asm!(".globl cc_link_test", "cc_link_test:", "sub rsp, 40", "call {f}", "movq rcx, xmm0", "psrldq xmm0, 8", "movq rdx, xmm0", "mov rax, rcx", "add rsp, 40", "ret", f = sym start);
    extern "C" {
        fn cc_link_test();
    }

    struct Fake {
        link: std::sync::OnceLock<Arc<Link>>,
        asked: Mutex<Vec<String>>,
        ticks: AtomicUsize,
    }
    impl Side for Fake {
        fn incoming(self: &Arc<Self>, t: &[u8]) -> Option<String> {
            let t = String::from_utf8_lossy(t);
            if t.contains("READY") {
                self.link.get().unwrap().runs(true, Some(5))
            }
            t.contains("longer").then(|| t.replace("longer", &"x".repeat(100_000)))
        }
        fn outgoing(self: &Arc<Self>, t: &[u8]) -> Option<String> {
            let t = String::from_utf8_lossy(t);
            t.contains("hidden").then(|| t.replace("hidden", ""))
        }
        async fn request(self: Arc<Self>, r: Arc<Request>) -> Reply {
            self.asked.lock().unwrap().push(format!("{} {} {}", r.method, r.url, String::from_utf8_lossy(&r.body)));
            tokio::time::sleep(Duration::from_millis(5)).await;
            if r.url.ends_with("science") {
                return Reply::Local(204, vec![]);
            }
            if r.url.ends_with("local") {
                return Reply::Local(200, b"[1]".into());
            }
            if r.method == "POST" {
                return Reply::Change(b"a body that is longer than before".into(), false);
            }
            Reply::Pass(!r.url.ends_with("ignored"))
        }
        async fn response(self: Arc<Self>, r: Arc<Request>, b: Vec<u8>) -> Option<Vec<u8>> {
            assert_eq!(b, br#"{"from":"discord"}"#);
            r.url.ends_with("changed").then(|| format!("[\"{}\"]", "y".repeat(5000)).into_bytes())
        }
        fn tick(self: &Arc<Self>) {
            self.ticks.fetch_add(1, SeqCst);
        }
    }

    /// Discord's side of a request: the client, the transport, what belongs to one request.
    struct Client {
        client: Box<[usize; 2]>,
        owner: usize,
        transport: [usize; 2],
        extra: Box<[usize; 2]>,
        hooks: [usize; 4],
    }
    impl Client {
        fn request(&self, method: u8, url: &str, body: Option<&str>) -> [usize; 2] {
            let mut r = [0usize; 40];
            no_headers(r.as_mut_ptr());
            for (i, v) in put_text(url).into_iter().enumerate() {
                r[0x98 / 8 + i] = v
            }
            if let Some(b) = body {
                let b = put_text(b);
                r[0x60 / 8] = 1;
                r[0x68 / 8] = bytes_table();
                (r[0x70 / 8], r[0x78 / 8], r[0x80 / 8]) = (b[1], b[2], OWNER)
            }
            r[0xc8 / 8] = 3;
            r[0xb0 / 8] = method as usize;
            r[0xd0 / 8] = method as usize;
            r[0x100 / 8] = self.extra.as_ptr() as usize;
            unsafe {
                (*(self.extra.as_ptr() as *const AtomicUsize)).fetch_add(1, SeqCst);
            }
            call_pair(self.hooks[3], &self.owner as *const _ as usize, &self.transport as *const _ as usize, r.as_ptr() as usize)
        }
        /// Polls a future to its end like an executor, and drops it: status and body, or nothing for an error.
        async fn run(&self, f: [usize; 2]) -> Option<(u16, String)> {
            let mut out = [0usize; 16];
            std::future::poll_fn(|cx| {
                poll_it(&mut out, f, cx);
                if out[0] == -2isize as usize {
                    Poll::Pending
                } else {
                    Poll::Ready(())
                }
            })
            .await;
            drop_it(f);
            if out[0] == -1isize as usize {
                return None;
            }
            let t = text(out[13], out[14]);
            drop_headers(out.as_ptr());
            if out[12] != 0 {
                free(out[13], out[12], 1)
            }
            Some((out[15] as u16, t))
        }
    }
    fn poll_it(out: &mut [usize; 16], f: [usize; 2], cx: &mut Cx) {
        unsafe {
            let p: extern "win64" fn(*mut usize, usize, *mut Cx) = std::mem::transmute((*(f[1] as *const [usize; 4]))[3]);
            p(out.as_mut_ptr(), f[0], cx)
        }
    }
    fn drop_it(f: [usize; 2]) {
        unsafe {
            let t = *(f[1] as *const [usize; 4]);
            let d: extern "win64" fn(usize) = std::mem::transmute(t[0]);
            d(f[0]);
            if t[1] != 0 {
                free(f[0], t[1], t[2])
            }
        }
    }
    fn call_pair(f: usize, a: usize, b: usize, c: usize) -> [usize; 2] {
        let (x, y);
        unsafe { core::arch::asm!("call {f}", f = in(reg) f, inout("rcx") a => _, inout("rdx") b => y, in("r8") c, lateout("rax") x, clobber_abi("win64")) }
        [x, y]
    }

    /// Puts the program that goes into Discord into this process, with stand-ins for Discord's functions.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_program_works() {
        let (client, link, side) = unsafe {
            let room = VirtualAlloc(std::ptr::null(), ROOM, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            let link = Link::with(GetCurrentProcess(), room, Some(6)).unwrap();
            let exe = GetModuleHandleA(std::ptr::null()) as usize;
            let f: [(usize, usize); 9] = [
                (HANDLE, handle as *const () as usize),
                (WAIT, wait as *const () as usize),
                (ENCODE, encode as *const () as usize),
                (START, cc_link_test as *const () as usize),
                (COPY, copy as *const () as usize),
                (NO_HEADERS, no_headers as *const () as usize),
                (DROP_HEADERS, drop_headers as *const () as usize),
                (ALLOC, alloc as *const () as usize),
                (FREE, free as *const () as usize),
            ];
            let at = |i: usize| CONFIG + i * 8;
            let mut x = Extension::program(
                IMAGE,
                CONFIG,
                ADDRESSES,
                f.iter().map(|(i, f)| (at(*i), f - exe)).chain([(at(FROM), 0), (at(TO), 1 << 30)]).collect(),
                &[(at(BASE), 0), (at(TABLE), UNWIND.0)],
                vec![],
            );
            x.share(room);
            let to = VirtualAlloc(std::ptr::null(), IMAGE.len(), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            let (b, _) = x.place(exe, to).unwrap();
            std::ptr::copy_nonoverlapping(b.as_ptr(), to as *mut u8, b.len());
            let mut old = 0;
            assert!(VirtualProtect(to as _, b.len(), PAGE_EXECUTE_READ, &mut old) != 0);
            let side = Arc::new(Fake { link: Default::default(), asked: Default::default(), ticks: Default::default() });
            let _ = side.link.set(link.clone());
            let (l, s, rt) = (link.clone(), side.clone(), tokio::runtime::Handle::current());
            std::thread::spawn(move || l.serve(&s, &rt));
            let c = Box::new([1usize, 0]);
            let t = Box::leak(Box::new([1usize, 0]));
            (
                Client { owner: c.as_ptr() as usize, client: c, transport: [t.as_ptr() as usize, 77], extra: Box::new([1, 0]), hooks: HOOKS.map(|h| to + h) },
                link,
                side,
            )
        };
        let hooks = client.hooks;
        let handle = move |t: [usize; 2]| {
            let f: extern "win64" fn(usize, usize, *const [usize; 2], usize, usize, usize) -> usize = unsafe { std::mem::transmute(hooks[0]) };
            assert_eq!(f(1, 2, &t, 4, 5, 6), 1)
        };
        let say = |t: &str| {
            let mut b = t.to_string().into_bytes();
            let mut v = [0, b.as_mut_ptr() as usize, b.len()];
            let f: extern "win64" fn(usize, usize, *mut [usize; 3]) -> usize = unsafe { std::mem::transmute(hooks[2]) };
            f(1, 2, &mut v);
        };
        let heard = || std::mem::take(&mut *HEARD.lock().unwrap());
        // One round of the connection's loop: what it would do next.
        let round = move |cx: &mut Cx, bits: u16| {
            let (mut out, bits) = ([0usize; 16], bits);
            let p = &bits;
            let f: extern "win64" fn(*mut usize, *const &u16, *mut Cx) -> usize = unsafe { std::mem::transmute(hooks[1]) };
            f(out.as_mut_ptr(), &p, cx);
            out
        };

        // Messages: borrowed in both ways, changed or not, and what isn't text.
        let t = [r#"{"op":0,"t":"A"}"#, r#"{"op":0,"t":"longer"}"#, "\u{1}x"];
        handle([t[0].as_ptr() as usize, t[0].len()]);
        let v = [t[1].len(), t[1].as_ptr() as usize, t[1].len()];
        handle([0, v.as_ptr() as usize]);
        handle([t[2].as_ptr() as usize, t[2].len()]);
        let h = heard();
        assert_eq!((h[0].as_str(), h[1].len(), h[2].as_str()), (t[0], t[1].len() - 6 + 100_000, t[2]));

        // Requests before there's a session go through and aren't copied.
        assert_eq!(client.run(client.request(1, "https://discord.com/api/v9/users/@me", None)).await, Some((200, r#"{"from":"discord"}"#.into())));
        assert!(link.fetch("DELETE", "/early", "", None).await.is_none());

        // Nothing is added before the session runs, or while Discord doesn't read.
        let mut noop = Cx::from_waker(Waker::noop());
        say(r#"{"op":2,"d":{}}"#);
        link.send(["{\"n\":1}".to_string(), "{\"n\":22}".into()]);
        assert_eq!(round(&mut noop, 0)[0], -2isize as usize);
        let r = r#"{"op":0,"t":"READY"}"#;
        handle([r.as_ptr() as usize, r.len()]);
        assert_eq!(round(&mut noop, 8)[0], -2isize as usize);
        heard();
        for want in ["{\"n\":1}", "{\"n\":22}"] {
            let o = round(&mut noop, 0);
            assert_eq!((o[0], o[1], o[2], o[4]), (0x1b, 2, 0, want.len()));
            // Discord gives it to the same function. It isn't asked about again.
            handle([o[3], o[4]]);
        }
        assert_eq!(heard(), ["{\"n\":1}", "{\"n\":22}"]);
        assert_eq!(round(&mut noop, 0)[0], -2isize as usize);

        // What the client says: shorter in place.
        say(r#"{"op":14,"d":"hidden"}"#);
        say(r#"{"op":1,"d":"hidden"}"#);
        assert_eq!(SENT.lock().unwrap()[1..], [r#"{"op":14,"d":""}"#, r#"{"op":1,"d":"hidden"}"#]);

        // The loop is woken up for messages; many come in order.
        let many: Vec<String> = (0..3000).map(|i| format!("{{\"i\":{i}}}")).collect();
        let l2 = link.clone();
        let m2 = many.clone();
        let task = tokio::spawn(async move {
            let mut got = vec![];
            std::future::poll_fn(|cx| loop {
                let o = round(cx, 0);
                if o[0] == -2isize as usize {
                    return Poll::Pending;
                }
                handle([o[3], o[4]]);
                got.push(text(o[3], o[4]));
                if got.len() == 3000 {
                    return Poll::Ready(());
                }
            })
            .await;
            got
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        l2.send(m2);
        assert!(tokio::time::timeout(Duration::from_secs(10), task).await.unwrap().unwrap() == many);

        // A command: the list of servers and of people.
        link.members(42, &[7, 8]).unwrap();
        let o = round(&mut noop, 0);
        assert_eq!((o[0], o[1], o[2], o[4], o[5], o[7], o[8], o[10], o[11] as u8), (2, 6, 0, 1, 0, 2, usize::MAX, 0, 0));
        unsafe { assert_eq!((*(o[3] as *const u64), *(o[6] as *const [u64; 2])), (42, [7, 8])) }
        say(r#"{"op":8,"d":{"guild_id":["42"],"user_ids":["7","8"],"nonce":"123"}}"#);
        // One that stands for something else, which goes out in its place, and nothing else does.
        let want = r#"{"op":37,"d":{"subscriptions":{"42":{"channels":{"43":[[0,99]]}}}}}"#;
        link.say(want).unwrap();
        let o = round(&mut noop, 0);
        let nonce = text(o[9], o[10]);
        assert!((o[0], o[1], o[7], o[10]) == (2, 6, 1, want.len()) && nonce.bytes().all(|c| c == b'0'));
        let other = r#"{"op":8,"d":{"guild_id":["42"],"user_ids":["7","8"],"nonce":"1230000000000"}}"#;
        say(other);
        for _ in 0..2 {
            say(&format!(r#"{{"op":8,"d":{{"guild_id":["0"],"user_ids":["0"],"nonce":"{nonce}"}}}}"#));
        }
        let sent = SENT.lock().unwrap()[4..].to_vec();
        assert!(sent[0] == other && sent[1] == want && sent[2].starts_with(r#"{"op":8"#));

        // Requests: what comes back is Discord's, changed, or ours; and what goes out.
        MADE.lock().unwrap().clear();
        let api = |p: &str| format!("https://discord.com/api/v9{p}");
        let get = async |p: &str| client.run(client.request(1, &api(p), None)).await;
        assert_eq!(get("/channels/1/x").await.unwrap().1, r#"{"from":"discord"}"#);
        assert_eq!(get("/channels/1/changed").await.unwrap().1.len(), 5004);
        assert_eq!(get("/local").await, Some((200, "[1]".into())));
        assert_eq!(client.run(client.request(2, &api("/science"), Some("events"))).await, Some((204, "".into())));
        assert_eq!(get("/lost").await.unwrap().0, 404);
        assert_eq!(get("/empty").await, Some((200, "".into())));
        assert_eq!(get("/broken").await, None);
        assert_eq!(get("/ignored").await.unwrap().0, 200);
        assert_eq!(client.run(client.request(2, &api("/channels/1/messages"), Some("short"))).await.unwrap().0, 200);
        assert_eq!(client.run(client.request(1, "https://cdn.discordapp.com/a.png", None)).await.unwrap().0, 200);
        let made = std::mem::take(&mut *MADE.lock().unwrap());
        assert_eq!(
            made.iter().map(|m| m.1.rsplit('/').next().unwrap()).collect::<Vec<_>>(),
            ["x", "changed", "lost", "empty", "broken", "ignored", "messages", "a.png"]
        );
        assert_eq!(made[6].2, "a body that is longer than before");
        assert!(
            side.asked.lock().unwrap().contains(&format!("POST {} short", api("/channels/1/messages")))
                && !side.asked.lock().unwrap().iter().any(|a| a.contains("cdn"))
        );

        // Given up on at every point: before the answer, while it's made, and while its answer is looked at.
        for polls in 0..4 {
            let f = client.request(1, &api("/channels/1/changed"), None);
            for _ in 0..polls {
                let mut out = [0usize; 16];
                poll_it(&mut out, f, &mut noop);
                assert_eq!(out[0], -2isize as usize);
                if polls < 3 {
                    tokio::time::sleep(Duration::from_millis(30)).await
                }
            }
            drop_it(f);
        }
        // More at once than there's room for: the rest goes by itself.
        let all = futures_util::future::join_all((0..120).map(|_| client.run(client.request(1, &api("/channels/1/changed"), None)))).await;
        assert!(all.iter().all(|a| a.as_ref().unwrap().0 == 200) && all.iter().filter(|a| a.as_ref().unwrap().1.len() == 5004).count() >= 40);
        MADE.lock().unwrap().clear();

        // cutecord's own requests, made by the client while it waits for something else.
        let stop = Arc::new(tokio::sync::Notify::new());
        let s2 = stop.clone();
        let task = tokio::spawn(async move {
            tokio::select! { _ = s2.notified() => {} _ = std::future::poll_fn(|cx| { assert_eq!(round(cx, 0)[0], -2isize as usize); Poll::<()>::Pending }) => {} }
        });
        assert_eq!(link.fetch("GET", "/users/5", "", None).await, Some((200, serde_json::json!({ "from": "discord" }))));
        assert_eq!(link.fetch("DELETE", "/channels/1/messages/lost", "", None).await.unwrap().0, 404);
        assert!(link.fetch("GET", "/broken", "", None).await.is_none());
        // One with a body is like the message from before, but has neither that one's body nor its address.
        LIKE.lock().unwrap().clear();
        assert_eq!(link.fetch("POST", "/channels/1/attachments", r#"{"files":[]}"#, None).await.unwrap().0, 200);
        assert_eq!(link.fetch("PATCH", "/channels/1/messages/2", r#"{"flags":4}"#, Some(5)).await.unwrap().0, 200);
        assert_eq!(link.fetch("GET", "/users/7", "", None).await.unwrap().0, 200);
        assert_eq!(*LIKE.lock().unwrap(), [2, 2, 1]);
        let made: Vec<_> = std::mem::take(&mut *MADE.lock().unwrap()).into_iter().map(|m| (m.0, m.1, m.2)).collect();
        assert_eq!(
            made,
            [
                (1, "/users/5", ""),
                (4, "/channels/1/messages/lost", ""),
                (1, "/broken", ""),
                (2, "/channels/1/attachments", r#"{"files":[]}"#),
                (8, "/channels/1/messages/2", r#"{"flags":4}"#),
                (1, "/users/7", "")
            ]
            .map(|(m, u, b)| (m, api(u), b.to_string()))
        );
        // The next login brings a new copy, and frees the old one.
        link.logs_in();
        let late = || link.fetch("PATCH", "/channels/1/messages/2", r#"{"flags":4}"#, Some(5));
        assert!(late().await.is_none());
        link.runs(true, Some(6));
        assert!(late().await.is_none());
        assert!(MADE.lock().unwrap().is_empty());
        get("/users/@me").await;
        assert!(link.fetch("GET", "/users/6", "", None).await.is_some());
        stop.notify_one();
        task.await.unwrap();

        // Nothing is left but the two copies (their headers), and nobody else's counts changed.
        tokio::time::sleep(Duration::from_millis(100)).await;
        round(&mut noop, 0);
        assert_eq!((LIVE.load(SeqCst), client.extra[0], client.client[0]), (48, 1, 2));
        assert_eq!(OWNERS.load(SeqCst) as usize, LET_GO.load(SeqCst));
        assert!(side.ticks.load(SeqCst) > 0);
    }

    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let (f, calls, members) = places(&pe).unwrap();
        println!("{f:x?} {calls:x?} {members:?}");
        assert!(members.is_some());
    }
}
