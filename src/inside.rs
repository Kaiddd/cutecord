//! The part of cutecord that runs in Discord. Discord makes its own connection and requests; the few functions here
//! stand between Discord's code and its data, and ask cutecord whether something in it should be different.
//!
//! It's built as a program without a runtime (`inside/lib.rs`, `build.rs`) and put next to Discord's code; `link.rs`
//! is the other side. All it changes is in the [`Room`], memory that cutecord also reads and writes. Whenever cutecord
//! doesn't answer, or is gone, everything goes on as Discord made it.
use core::sync::atomic::{AtomicU32 as A32, AtomicUsize as A, Ordering::*};

/// Functions of Discord's and where it is, filled in by `link.rs`. The first is the [`Room`].
#[no_mangle]
pub static CC_CONFIG: [A; 14] = [const { A::new(0) }; 14];
pub const HANDLE: usize = 1; // (out, session, text, times, 2 more): takes a message of Discord's apart
pub const WAIT: usize = 2; // (out, what to wait for, context): the next thing to do for the connection
pub const ENCODE: usize = 3; // (out, session, text): the bytes of a message to Discord
pub const START: usize = 4; // (client, transport, request) -> boxed future: makes a request
pub const COPY: usize = 5; // (out, request)
pub const NO_HEADERS: usize = 6; // (out)
pub const DROP_HEADERS: usize = 7; // (headers)
pub const ALLOC: usize = 8; // (size, align)
pub const FREE: usize = 9; // (address, size, align)
pub const FROM: usize = 10; // Discord's first and last address
pub const TO: usize = 11;
pub const BASE: usize = 12; // this program
pub const TABLE: usize = 13; // how to unwind it

/// Windows' functions, at the same address in every process.
pub const WAIT_ANY: usize = 0;
pub const SET_EVENT: usize = 1;
pub const RELEASE: usize = 2;
pub const THREAD: usize = 3;
pub const UNWIND: usize = 4;

/// What cutecord is asked.
pub const INCOMING: usize = 1;
pub const OUTGOING: usize = 2;
pub const REQUEST: usize = 3;
pub const RESPONSE: usize = 4;
pub const RESULT: usize = 5;
/// What it answers: leave it, use this text, don't ask Discord but say this.
pub const CHANGED: usize = 1;
pub const LOCAL: usize = 2;

pub const QUEUE: usize = 1024;
pub const FEW: usize = 8;
pub const ZEROS: usize = 40;
const OWN: usize = 2;
const FUTURES: usize = 48;
pub const SLOTS: usize = 2 + OWN + FUTURES;
/// How long Discord waits for an answer about a message, in milliseconds.
const PATIENCE: u32 = 10_000;

/// A request of Discord's: its size, and where things are in it.
const REQ: usize = 0x140;
const BODY_KIND: usize = 0x60;
const BODY: usize = 0x68; // functions, address, length, owner
const URL: usize = 0x98; // capacity, address, length
const AGAIN: usize = 0xc8; // sends a second one when the first is slow
const METHOD: usize = 0xd0;
const EXTRAS: [usize; 2] = [0x100, 0x128]; // counted references that belong to one request
/// An answer: headers, body, status. Its first word says whether there is one.
const RESP: usize = 0x80;
const R_BODY: usize = 0x60; // capacity, address, length
const R_STATUS: usize = 0x78;
const PENDING: usize = -2isize as usize;
const FAILED: usize = -1isize as usize;

/// A question. The first half is written here, the second by cutecord.
#[repr(C)]
pub struct Slot {
    /// The number of the question. Written last.
    pub id: A,
    pub kind: A,
    pub num: A,
    pub a: [A; 2],
    pub b: [A; 2],
    used: A32,
    lock: A32,
    dropped: A32,
    stage: A32,
    waker: [A; 2],
    /// The number again once the rest is there. `mem` is given back here.
    pub answered: A,
    pub answer: A,
    pub code: A,
    pub text: [A; 2],
    pub mem: A,
    // For requests: what they're made with, the future, and the request or its answer.
    client: A,
    transport: [A; 2],
    inner: [A; 2],
    more: A,
    data: [A; REQ / 8],
}
#[repr(C)]
pub struct Room {
    pub ask: A,
    pub kick: A,
    pub done: A,
    pub cute: A,
    pub os: [A; 5],
    pub unwind: A,
    /// Counts sessions; written by cutecord. Requests of an older one aren't used as a pattern.
    pub epoch: A,
    /// Set until Discord's session has begun: nothing may be added to it before.
    pub hold: A32,
    started: A32,
    pub gone: A32,
    lock: A32,
    next: A,
    waker: [A; 2],
    /// Messages for Discord: address, length, and what to free after it. `queued` counts all there were, `taken` those used.
    pub queued: A,
    pub taken: A,
    pub queue: [[A; 3]; QUEUE],
    fed: [A; 2],
    /// Commands for the connection.
    pub commands: A,
    pub commands_taken: A,
    pub command: [[A; 12]; FEW],
    /// What to say instead of a command (address, length; 0: the command itself), and that for the one Discord has now.
    pub instead: [[A; 2]; FEW],
    swap: [A; 2],
    /// Requests to make: number, method, address, length, and the body's.
    pub wants: A,
    pub wants_taken: A,
    pub want: [[A; 6]; FEW],
    patterns: [Pattern; 2],
    kept: [A; 16],
    pub slots: [Slot; SLOTS],
}
/// A request to copy, of which session it is, and what it was made with. The first is for requests without a body, the
/// second was a new message: its headers are those of a request with JSON.
#[repr(C)]
struct Pattern {
    lock: A32,
    of: A,
    client: A,
    transport: [A; 2],
    data: [A; REQ / 8],
}

core::arch::global_asm!(
    r#"
.globl cc_pair
.globl cc_start
.def cc_pair
.scl 2
.type 32
.endef
.p2align 4
.seh_proc cc_pair
cc_pair:
    push rbx
    .seh_pushreg rbx
    sub rsp, 32
    .seh_stackalloc 32
    .seh_endprologue
    mov rbx, rdx
    mov rax, rcx
    mov rcx, [rbx]
    mov rdx, [rbx+8]
    mov r8, [rbx+16]
    call rax
    mov [rbx], rax
    mov [rbx+8], rdx
    add rsp, 32
    pop rbx
    ret
.seh_endproc
.def cc_start
.scl 2
.type 32
.endef
.p2align 4
.seh_proc cc_start
cc_start:
    sub rsp, 56
    .seh_stackalloc 56
    .seh_endprologue
    lea r9, [rsp+40]
    call cc_started
    mov rax, [rsp+40]
    mov rdx, [rsp+48]
    add rsp, 56
    ret
.seh_endproc
"#
);
extern "win64" {
    fn cc_pair(f: usize, args: *mut [usize; 3]);
    pub fn cc_start();
}

/// What Discord's calls go to: `HANDLE`, `WAIT`, `ENCODE` and `START`.
#[no_mangle]
pub static CC_HOOKS: Hooks = Hooks(cc_incoming, cc_wait, cc_outgoing, cc_start);
#[repr(C)]
pub struct Hooks(
    pub unsafe extern "win64" fn(usize, usize, *const [usize; 2], usize, usize, usize) -> usize,
    pub unsafe extern "win64" fn(P, *const *const u16, usize) -> usize,
    pub unsafe extern "win64" fn(usize, usize, *mut [usize; 3]) -> usize,
    pub unsafe extern "win64" fn(),
);

type P = *mut u8;
fn f(i: usize) -> usize {
    CC_CONFIG[i].load(Relaxed)
}
fn room() -> &'static Room {
    unsafe { &*(f(0) as *const Room) }
}
unsafe fn call(f: usize, a: usize, b: usize, c: usize) -> usize {
    core::mem::transmute::<usize, extern "win64" fn(usize, usize, usize) -> usize>(f)(a, b, c)
}
/// Calls a function that returns two words.
unsafe fn pair(f: usize, a: usize, b: usize, c: usize) -> [usize; 2] {
    let mut x = [a, b, c];
    cc_pair(f, &mut x);
    [x[0], x[1]]
}
unsafe fn get(p: P, o: usize) -> usize {
    (p.add(o) as *const usize).read_unaligned()
}
unsafe fn put(p: P, o: usize, v: usize) {
    (p.add(o) as *mut usize).write_unaligned(v)
}
unsafe fn copy(from: usize, to: usize, n: usize) {
    core::ptr::copy_nonoverlapping(from as *const u8, to as *mut u8, n)
}
unsafe fn free(p: usize, size: usize, align: usize) {
    if size != 0 {
        call(f(FREE), p, size, align);
    }
}
fn lock(l: &A32) {
    while l.compare_exchange_weak(0, 1, Acquire, Relaxed).is_err() {
        core::hint::spin_loop()
    }
}
fn unlock(l: &A32) {
    l.store(0, Release)
}

impl Room {
    fn os(&self, i: usize) -> usize {
        self.os[i].load(Relaxed)
    }
    fn off(&self) -> bool {
        self.gone.load(Relaxed) != 0
    }
    unsafe fn signal(&self, e: &A) {
        call(self.os(SET_EVENT), e.load(Relaxed), 0, 0);
    }
    unsafe fn release(&self, mem: usize) {
        if mem != 0 {
            call(self.os(RELEASE), mem, 0, 0x8000);
        }
    }
    /// The first call of all: Windows learns to walk through this code, and the thread that wakes Discord up starts.
    unsafe fn begin(&self) {
        if self.started.load(Relaxed) != 0 || self.started.swap(1, AcqRel) != 0 {
            return;
        }
        call(self.os(UNWIND), f(TABLE), self.unwind.load(Relaxed), f(BASE));
        let t: extern "win64" fn(usize, usize, usize, usize, usize, usize) -> usize = core::mem::transmute(self.os(THREAD));
        if t(0, 0, helper as *const () as usize, 0, 0, 0) == 0 {
            self.gone.store(1, Release)
        }
    }
}

// ---- wakers ----

/// The functions of a waker: they're in Discord, the other word is on the heap.
fn functions(w: [usize; 2]) -> (usize, usize) {
    if (f(FROM)..f(TO)).contains(&w[0]) {
        (w[0], w[1])
    } else {
        (w[1], w[0])
    }
}
/// 1: wake, and give it back. 3: only give it back.
unsafe fn use_waker(w: [usize; 2], what: usize) {
    if w != [0, 0] {
        let (t, d) = functions(w);
        call(*(t as *const usize).add(what), d, 0, 0);
    }
}
unsafe fn waker_of(cx: usize) -> [usize; 2] {
    *(*(cx as *const usize) as *const [usize; 2])
}
fn swap(l: &A32, at: &[A; 2], new: [usize; 2]) -> [usize; 2] {
    lock(l);
    let old = [at[0].swap(new[0], Relaxed), at[1].swap(new[1], Relaxed)];
    unlock(l);
    old
}
/// Whoever polls with this context is woken by [`helper`].
unsafe fn register(l: &A32, at: &[A; 2], cx: usize) {
    let w = waker_of(cx);
    if [at[0].load(Relaxed), at[1].load(Relaxed)] == w {
        return;
    }
    let (t, d) = functions(w);
    let new = pair(*(t as *const usize), d, 0, 0);
    use_waker(swap(l, at, new), 3);
}

/// Waits for cutecord, for as long as Discord runs.
unsafe extern "win64" fn helper(_: usize) -> usize {
    let r = room();
    let on = [r.kick.load(Relaxed), r.cute.load(Relaxed)];
    loop {
        let w: extern "win64" fn(u32, usize, u32, u32) -> u32 = core::mem::transmute(r.os(WAIT_ANY));
        let over = w(2, on.as_ptr() as usize, 0, u32::MAX) != 0;
        if over {
            r.gone.store(1, SeqCst)
        }
        for s in &r.slots {
            if s.used.load(Acquire) == 0 || !(over || s.answered()) {
                continue;
            }
            if s.dropped.swap(0, AcqRel) == 1 {
                s.leave(r)
            } else {
                use_waker(swap(&s.lock, &s.waker, [0, 0]), 1)
            }
        }
        let own = r.slots[2..2 + OWN].iter().any(|s| s.stage.load(Relaxed) == 3 && s.answered());
        if over
            || own
            || r.queued.load(Acquire) != r.taken.load(Relaxed)
            || r.commands.load(Acquire) != r.commands_taken.load(Relaxed)
            || r.wants.load(Acquire) != r.wants_taken.load(Relaxed)
        {
            use_waker(swap(&r.lock, &r.waker, [0, 0]), 1);
        }
        if over {
            return 0;
        }
    }
}

// ---- questions ----

impl Slot {
    fn answered(&self) -> bool {
        self.answered.load(Acquire) == self.id.load(Relaxed)
    }
    fn take(&self) -> bool {
        self.used.compare_exchange(0, 1, AcqRel, Relaxed).is_ok()
    }
    unsafe fn ask(&self, r: &Room, kind: usize, num: usize, a: [usize; 2], b: [usize; 2]) {
        self.kind.store(kind, Relaxed);
        self.num.store(num, Relaxed);
        for i in 0..2 {
            self.a[i].store(a[i], Relaxed);
            self.b[i].store(b[i], Relaxed);
        }
        self.id.store(r.next.fetch_add(1, Relaxed) + 1, SeqCst);
        r.signal(&r.ask);
    }
    unsafe fn forget_answer(&self, r: &Room) {
        r.release(self.mem.swap(0, Relaxed))
    }
    unsafe fn leave(&self, r: &Room) {
        self.forget_answer(r);
        use_waker(swap(&self.lock, &self.waker, [0, 0]), 3);
        self.stage.store(0, Relaxed);
        self.used.store(0, Release);
    }
    /// Nobody waits for the answer any more. Until it's there, cutecord may still write to this.
    unsafe fn abandon(&self, r: &Room) {
        self.dropped.store(1, SeqCst);
        if (self.answered() || r.off()) && self.dropped.swap(0, AcqRel) == 1 {
            self.leave(r)
        }
    }
    /// Asks and waits. The slot is this one's if there is an answer.
    unsafe fn answer_now(&self, r: &Room, kind: usize, text: [usize; 2]) -> bool {
        if r.off() || !self.take() {
            return false;
        }
        self.ask(r, kind, 0, [0, 0], text);
        let on = [r.done.load(Relaxed), r.cute.load(Relaxed)];
        let w: extern "win64" fn(u32, usize, u32, u32) -> u32 = core::mem::transmute(r.os(WAIT_ANY));
        // The event may still be set from an answer that came too late.
        while !self.answered() {
            if w(2, on.as_ptr() as usize, 0, PATIENCE) != 0 {
                self.abandon(r);
                return false;
            }
        }
        true
    }
}

// ---- the connection ----

/// Instead of `HANDLE`. The text is borrowed: a pointer to its owner after a zero, or address and length.
#[no_mangle]
pub unsafe extern "win64" fn cc_incoming(out: usize, session: usize, text: *const [usize; 2], times: usize, a: usize, b: usize) -> usize {
    let r = room();
    r.begin();
    let handle: extern "win64" fn(usize, usize, *const [usize; 2], usize, usize, usize) -> usize = core::mem::transmute(f(HANDLE));
    let t = *text;
    let [at, len] = if t[0] == 0 {
        let v = *(t[1] as *const [usize; 3]);
        [v[1], v[2]]
    } else {
        t
    };
    let s = &r.slots[0];
    // One of ours goes on as it is.
    if len == 0 || at == r.fed[0].load(Relaxed) || *(at as *const u8) != b'{' || !s.answer_now(r, INCOMING, [at, len]) {
        return handle(out, session, text, times, a, b);
    }
    let new = [s.text[0].load(Relaxed), s.text[1].load(Relaxed)];
    let x = handle(out, session, if s.answer.load(Relaxed) == CHANGED { &new } else { text }, times, a, b);
    s.leave(r);
    x
}

/// Instead of `ENCODE`: some of what Discord says, by the number at its start.
#[no_mangle]
pub unsafe extern "win64" fn cc_outgoing(out: usize, session: usize, text: *mut [usize; 3]) -> usize {
    let r = room();
    r.begin();
    let [_, at, len] = *text;
    let t = core::slice::from_raw_parts(at as *const u8, len);
    let op = t.strip_prefix(b"{\"op\":").map_or(0, |t| t.iter().take_while(|c| c.is_ascii_digit()).take(4).fold(0, |n, c| n * 10 + (c - b'0') as u32));
    // A session begins, or goes on.
    if matches!(op, 2 | 6) {
        r.hold.store(1, SeqCst)
    }
    // A command that only stands for something else has a number that starts with many zeros.
    if op == 8 && r.swap[1].load(Relaxed) != 0 && t.windows(ZEROS).any(|w| w.iter().all(|c| *c == b'0')) {
        let n = r.swap[1].swap(0, Relaxed);
        if n <= len {
            copy(r.swap[0].load(Relaxed), at, n);
            (*text)[2] = n
        }
    }
    let s = &r.slots[1];
    if matches!(op, 2 | 6 | 14 | 36 | 37) && s.answer_now(r, OUTGOING, [at, len]) {
        let n = s.text[1].load(Relaxed);
        if s.answer.load(Relaxed) == CHANGED && n <= len {
            copy(s.text[0].load(Relaxed), at, n);
            (*text)[2] = n
        }
        s.leave(r);
    }
    call(f(ENCODE), out, session, text as usize)
}

/// Instead of `WAIT`: what cutecord has for Discord comes before what Discord waits for.
#[no_mangle]
pub unsafe extern "win64" fn cc_wait(out: P, on: *const *const u16, cx: usize) -> usize {
    let r = room();
    r.begin();
    register(&r.lock, &r.waker, cx);
    // The last one was read.
    if r.fed[0].swap(0, Relaxed) != 0 {
        r.release(r.fed[1].swap(0, Relaxed))
    }
    own_requests(r, cx);
    // Discord doesn't read right now if the bit for that is set.
    if !r.off() && r.hold.load(SeqCst) == 0 && **on & 8 == 0 {
        let n = r.taken.load(Relaxed);
        if r.queued.load(Acquire) != n {
            let [at, len, mem] = &r.queue[n % QUEUE];
            let (at, len) = (at.load(Relaxed), len.load(Relaxed));
            r.fed[0].store(at, Relaxed);
            r.fed[1].store(mem.load(Relaxed), Relaxed);
            // A text message, whose text isn't freed by whoever reads it.
            for (i, v) in [0x1b, 2, 0, at, len].into_iter().enumerate() {
                put(out, i * 8, v)
            }
            r.taken.store(n + 1, Release);
            return out as usize;
        }
        let n = r.commands_taken.load(Relaxed);
        if r.commands.load(Acquire) != n {
            put(out, 0, 2);
            for (i, v) in r.command[n % FEW].iter().enumerate() {
                put(out, 8 + i * 8, v.load(Relaxed))
            }
            for i in 0..2 {
                r.swap[i].store(r.instead[n % FEW][i].load(Relaxed), Relaxed)
            }
            r.commands_taken.store(n + 1, Release);
            return out as usize;
        }
    }
    let x = call(f(WAIT), out as usize, on as usize, cx);
    // The connection ended.
    if get(out, 0) == 0x1b && matches!(get(out, 8) as i64, -1 | -2) {
        r.hold.store(1, SeqCst)
    }
    x
}

// ---- requests ----

unsafe fn drop_future([data, functions]: [usize; 2]) {
    if functions == 0 {
        return;
    }
    let v = &*(functions as *const [usize; 3]);
    if v[0] != 0 {
        call(v[0], data, 0, 0);
    }
    free(data, v[1], v[2]);
}
unsafe fn start(client: &A, transport: &[A; 2], req: P) -> [usize; 2] {
    pair(f(START), client as *const A as usize, transport as *const _ as usize, req as usize)
}
/// Drops a request, by making a future of it that nobody polls: nothing is sent.
unsafe fn drop_request(client: &A, transport: &[A; 2], req: P) {
    (req.add(AGAIN) as *mut u32).write_unaligned(u32::MAX);
    drop_future(start(client, transport, req))
}
unsafe fn drop_response(p: P) {
    call(f(DROP_HEADERS), p as usize, 0, 0);
    free(get(p, R_BODY + 8), get(p, R_BODY), 1);
}
/// Drops the body of a request, but not the request. The function wants the body's owner itself, the others where that is.
unsafe fn drop_body(p: P) {
    call(*(get(p, BODY) as *const usize).add(4), get(p, BODY + 24), get(p, BODY + 8), get(p, BODY + 16));
}
unsafe fn give_body(p: P, at: usize, len: usize) {
    for (i, v) in [&OURS as *const _ as usize, at, len, 0].into_iter().enumerate() {
        put(p, BODY + i * 8, v)
    }
}
unsafe fn set_body(p: P, at: usize, len: usize) {
    let to = if len == 0 { 1 } else { call(f(ALLOC), len, 1, 0) };
    // Out of memory: an empty answer.
    let len = if to == 0 { 0 } else { len };
    copy(at, to, len);
    for (i, v) in [len, to.max(1), len].into_iter().enumerate() {
        put(p, R_BODY + i * 8, v)
    }
}
impl Room {
    /// Keeps a counted thing of Discord's alive for good. There are few: one per login or so.
    unsafe fn keep(&self, p: usize) -> bool {
        for k in &self.kept {
            if k.load(Acquire) == p {
                return true;
            }
            if k.load(Relaxed) == 0 {
                (*(p as *const A)).fetch_add(1, Relaxed);
                match k.compare_exchange(0, p, AcqRel, Acquire) {
                    Ok(_) => return true,
                    Err(now) => {
                        (*(p as *const A)).fetch_sub(1, Relaxed);
                        if now == p {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
    /// Copies a plain request of this session, once, for those cutecord makes, and one with a body.
    unsafe fn remember(&self, client: usize, transport: [usize; 2], req: P, url: &[u8]) {
        let epoch = self.epoch.load(Acquire);
        let x = match (*req.add(METHOD), get(req, BODY_KIND)) {
            (1, 0) if [&b"/channels/"[..], b"/guilds/", b"/users/"].iter().any(|n| has(url, n)) => &self.patterns[0],
            (2, 1) if has(url, b"/channels/") && url.ends_with(b"/messages") => &self.patterns[1],
            _ => return,
        };
        if x.of.load(Relaxed) == epoch {
            return;
        }
        lock(&x.lock);
        if x.of.load(Relaxed) != epoch {
            let p = x.data.as_ptr() as P;
            if x.client.load(Relaxed) != 0 {
                drop_request(&x.client, &x.transport, p)
            }
            call(f(COPY), p as usize, req as usize, 0);
            if get(p, BODY_KIND) == 1 {
                drop_body(p);
                put(p, BODY_KIND, 0)
            }
            // Without what belongs to that request alone. The one it was copied from still has them.
            for o in EXTRAS {
                let x = get(p, o);
                if x != 0 {
                    (*(x as *const A)).fetch_sub(1, Relaxed);
                    put(p, o, 0)
                }
            }
            free(get(p, URL + 8), get(p, URL), 1);
            for (i, v) in [0, 1, 0].into_iter().enumerate() {
                put(p, URL + i * 8, v)
            }
            (p.add(AGAIN) as *mut u32).write_unaligned(u32::MAX);
            x.client.store(client, Relaxed);
            for i in 0..2 {
                x.transport[i].store(transport[i], Relaxed)
            }
            x.of.store(epoch, Release);
        }
        unlock(&x.lock);
    }
}
fn has(t: &[u8], what: &[u8]) -> bool {
    t.windows(what.len()).any(|w| w == what)
}

/// A future of ours. Its size is zero, so that nobody frees it: it's one of the slots.
#[no_mangle]
pub static CC_FUTURE: Future = Future { drop: dropped, size: 0, align: 8, poll };
#[repr(C)]
pub struct Future {
    drop: unsafe extern "win64" fn(&'static Slot),
    size: usize,
    align: usize,
    poll: unsafe extern "win64" fn(P, &'static Slot, usize) -> P,
}
/// The functions of a body in cutecord's memory, which stays until long after the request.
static OURS: Body = Body { clone: body_clone, vec: body_vec, bytes: body_mut, unique: body_unique, drop: body_drop };
#[repr(C)]
struct Body {
    clone: unsafe extern "win64" fn(*mut [usize; 4], usize, usize, usize),
    vec: unsafe extern "win64" fn(*mut [usize; 3], usize, usize, usize),
    bytes: unsafe extern "win64" fn(*mut [usize; 4], usize, usize, usize),
    unique: extern "win64" fn(usize) -> bool,
    drop: extern "win64" fn(usize, usize, usize),
}
unsafe extern "win64" fn body_clone(out: *mut [usize; 4], _: usize, at: usize, len: usize) {
    *out = [&OURS as *const _ as usize, at, len, 0]
}
unsafe extern "win64" fn body_vec(out: *mut [usize; 3], _: usize, at: usize, len: usize) {
    let to = if len == 0 { 1 } else { call(f(ALLOC), len, 1, 0) };
    copy(at, to, len);
    *out = [len, to, len]
}
unsafe extern "win64" fn body_mut(out: *mut [usize; 4], _: usize, at: usize, len: usize) {
    let to = if len == 0 { 1 } else { call(f(ALLOC), len, 1, 0) };
    copy(at, to, len);
    *out = [to, len, len, 1]
}
extern "win64" fn body_unique(_: usize) -> bool {
    false
}
extern "win64" fn body_drop(_: usize, _: usize, _: usize) {}

/// Instead of `START`, through `cc_start`.
#[no_mangle]
pub unsafe extern "win64" fn cc_started(client: &A, transport: &[A; 2], req: P, out: *mut [usize; 2]) {
    let r = room();
    r.begin();
    let url = core::slice::from_raw_parts(get(req, URL + 8) as *const u8, get(req, URL + 16));
    let (c, t) = (client.load(Relaxed), [transport[0].load(Relaxed), transport[1].load(Relaxed)]);
    if !r.off() && *req.add(METHOD) < 9 && has(url, b"/api/") && r.keep(c) && r.keep(t[0]) {
        r.remember(c, t, req, url);
        if let Some(s) = r.slots[2 + OWN..].iter().find(|s| s.take()) {
            s.client.store(c, Relaxed);
            for i in 0..2 {
                s.transport[i].store(t[i], Relaxed);
                s.inner[i].store(0, Relaxed)
            }
            let p = s.data.as_ptr() as P;
            copy(req as usize, p as usize, REQ);
            s.stage.store(1, Relaxed);
            let body = if get(p, BODY_KIND) == 1 { [get(p, BODY + 8), get(p, BODY + 16)] } else { [0, 0] };
            s.ask(r, REQUEST, *p.add(METHOD) as usize, [url.as_ptr() as usize, url.len()], body);
            *out = [s as *const Slot as usize, &CC_FUTURE as *const _ as usize];
            return;
        }
    }
    *out = start(client, transport, req);
}

unsafe extern "win64" fn poll(out: P, s: &'static Slot, cx: usize) -> P {
    let (r, p) = (room(), s.data.as_ptr() as P);
    loop {
        let stage = s.stage.load(Relaxed);
        if matches!(stage, 1 | 3) {
            register(&s.lock, &s.waker, cx);
            if !s.answered() && !r.off() {
                put(out, 0, PENDING);
                return out;
            }
        }
        let (what, [at, len]) = (if s.answered() { s.answer.load(Relaxed) } else { 0 }, [s.text[0].load(Relaxed), s.text[1].load(Relaxed)]);
        match stage {
            1 if what == LOCAL => {
                drop_request(&s.client, &s.transport, p);
                call(f(NO_HEADERS), out as usize, 0, 0);
                set_body(out, at, len);
                (out.add(R_STATUS) as *mut u16).write_unaligned(s.code.load(Relaxed) as u16);
                s.forget_answer(r);
                s.stage.store(4, Relaxed);
                return out;
            }
            1 => {
                if what == CHANGED && get(p, BODY_KIND) == 1 {
                    drop_body(p);
                    give_body(p, at, len);
                }
                s.more.store(if s.answered() { s.code.load(Relaxed) } else { 0 }, Relaxed);
                s.forget_answer(r);
                let x = start(&s.client, &s.transport, p);
                for i in 0..2 {
                    s.inner[i].store(x[i], Relaxed)
                }
                s.stage.store(2, Relaxed);
            }
            2 => {
                let inner = [s.inner[0].load(Relaxed), s.inner[1].load(Relaxed)];
                call(*(inner[1] as *const usize).add(3), out as usize, inner[0], cx);
                if get(out, 0) == PENDING {
                    return out;
                }
                s.stage.store(4, Relaxed);
                for i in &s.inner {
                    i.store(0, Relaxed)
                }
                drop_future(inner);
                if get(out, 0) == FAILED || s.more.load(Relaxed) == 0 || r.off() {
                    return out;
                }
                let (at, len) = (get(out, R_BODY + 8), get(out, R_BODY + 16));
                if !(200..300).contains(&(out.add(R_STATUS) as *const u16).read_unaligned()) || len < 2 || !matches!(*(at as *const u8), b'{' | b'[') {
                    return out;
                }
                copy(out as usize, p as usize, RESP);
                s.stage.store(3, Relaxed);
                // Its number is the request's.
                s.ask(r, RESPONSE, s.id.load(Relaxed), [0, 0], [at, len]);
            }
            3 => {
                if what == CHANGED {
                    free(get(p, R_BODY + 8), get(p, R_BODY), 1);
                    set_body(p, at, len)
                }
                s.forget_answer(r);
                copy(p as usize, out as usize, RESP);
                s.stage.store(4, Relaxed);
                return out;
            }
            // Nobody asks again after it was ready.
            _ => {
                put(out, 0, PENDING);
                return out;
            }
        }
    }
}
unsafe extern "win64" fn dropped(s: &'static Slot) {
    let (r, p) = (room(), s.data.as_ptr() as P);
    match s.stage.swap(4, Relaxed) {
        1 => drop_request(&s.client, &s.transport, p),
        2 => drop_future([s.inner[0].load(Relaxed), s.inner[1].load(Relaxed)]),
        3 => drop_response(p),
        _ => {}
    }
    s.abandon(r);
}

/// Makes the requests cutecord wants, as part of the connection's own work.
unsafe fn own_requests(r: &'static Room, cx: usize) {
    for s in &r.slots[2..2 + OWN] {
        let p = s.data.as_ptr() as P;
        if s.stage.load(Relaxed) == 3 && (s.answered() || r.off()) {
            if get(p, 0) != FAILED {
                drop_response(p)
            }
            s.leave(r)
        }
        let mut n = r.wants_taken.load(Relaxed);
        // Those cutecord gave up on.
        while r.wants.load(Acquire) != n && r.want[n % FEW][0].load(Relaxed) == 0 {
            n += 1;
            r.wants_taken.store(n, Release)
        }
        // Not before the session runs: until then it may still be about another account.
        if s.stage.load(Relaxed) == 0
            && r.hold.load(SeqCst) == 0
            && r.wants.load(Acquire) != n
            && !r.off()
            && r.epoch.load(Relaxed) != 0
            && r.patterns[(r.want[n % FEW][5].load(Relaxed) != 0) as usize].of.load(Acquire) == r.epoch.load(Acquire)
            && s.take()
        {
            let [id, method, at, len, body, size] = &r.want[n % FEW];
            let x = &r.patterns[(size.load(Relaxed) != 0) as usize];
            lock(&x.lock);
            call(f(COPY), p as usize, x.data.as_ptr() as usize, 0);
            for (i, v) in [0, at.load(Relaxed), len.load(Relaxed)].into_iter().enumerate() {
                put(p, URL + i * 8, v)
            }
            *p.add(METHOD) = method.load(Relaxed) as u8;
            if size.load(Relaxed) != 0 {
                put(p, BODY_KIND, 1);
                give_body(p, body.load(Relaxed), size.load(Relaxed))
            }
            let f = start(&x.client, &x.transport, p);
            unlock(&x.lock);
            for i in 0..2 {
                s.inner[i].store(f[i], Relaxed)
            }
            s.more.store(id.load(Relaxed), Relaxed);
            s.stage.store(2, Relaxed);
            r.wants_taken.store(n + 1, Release);
        }
        if s.stage.load(Relaxed) != 2 {
            continue;
        }
        let mut out = [0usize; RESP / 8];
        let (o, inner) = (out.as_mut_ptr() as P, [s.inner[0].load(Relaxed), s.inner[1].load(Relaxed)]);
        call(*(inner[1] as *const usize).add(3), o as usize, inner[0], cx);
        if out[0] == PENDING {
            continue;
        }
        for i in &s.inner {
            i.store(0, Relaxed)
        }
        drop_future(inner);
        copy(o as usize, p as usize, RESP);
        let ok = out[0] != FAILED;
        s.stage.store(3, Relaxed);
        s.ask(
            r,
            RESULT,
            if ok { (o.add(R_STATUS) as *const u16).read_unaligned() as usize } else { 0 },
            [s.more.load(Relaxed), 0],
            if ok { [get(o, R_BODY + 8), get(o, R_BODY + 16)] } else { [0, 0] },
        );
    }
}
