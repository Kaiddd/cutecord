//! FavoriteEmojiFirst: favourites come first in the emoji suggestions of the message box.
//!
//! Discord collects every emoji matching `:name`, sorts them by a score and keeps the best. A few
//! instructions in front of that sort raise the score of favourites. Which ones those are is read from the
//! settings Discord syncs (`FrecencyUserSettings.favorite_emojis`) and kept in memory both can see.
use crate::{
    scan::{Patch, Pe},
    sidebar::Extension,
    volume::fields,
};
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;

/// The shared memory: where in it the current list is, then room for two lists (how many, then the keys).
pub const ROOM: usize = 0x10000;
const LISTS: [usize; 2] = [0x100, 0x8000];
const MOST: usize = (LISTS[1] - LISTS[0]) / 8 - 1;

// rcx: a Vec of 80-byte matches. A match has its name at 8 and 16, its score at 24, its kind at 32 (2: an
// emoji every device has, which goes by its name) and the id of a server's emoji at 64. Uses no stack.
core::arch::global_asm!(
    r#"
.globl cc_favorites
.globl cc_favorites_memory
.globl cc_favorites_next
.globl cc_favorites_end
.p2align 4
cc_favorites:
    mov [rsp+8], rcx
    mov [rsp+16], rdx
    mov r8, [rcx+8]
    mov r9, [rcx+16]
    mov r10, [rip+cc_favorites_memory]
    test r10, r10
    je 9f
    add r10, [r10]
2:  sub r9, 1
    jb 9f
    mov rax, [r8+64]
    cmp qword ptr [r8+32], 2
    jne 5f
    mov eax, 1
    mov r11, [r8+8]
    mov rcx, [r8+16]
3:  sub rcx, 1
    jb 5f
    movzx edx, byte ptr [r11]
    inc r11
    xor rax, rdx
    imul rax, rax, 0x5bd1e995
    rol rax, 29
    jmp 3b
5:  mov rcx, [r10]
6:  sub rcx, 1
    jb 8f
    cmp rax, [r10+rcx*8+8]
    jne 6b
    movsd xmm0, qword ptr [r8+24]
    addsd xmm0, qword ptr [rip+7f]
    movsd qword ptr [r8+24], xmm0
8:  add r8, 80
    jmp 2b
9:  mov rcx, [rsp+8]
    mov rdx, [rsp+16]
    jmp [rip+cc_favorites_next]
.p2align 3
7:  .double 1e9
cc_favorites_memory: .quad 0
cc_favorites_next: .quad 0
cc_favorites_end:
"#
);
extern "C" {
    fn cc_favorites();
    static cc_favorites_memory: u8;
    static cc_favorites_next: u8;
    static cc_favorites_end: u8;
}

/// The instructions, and where in them the shared memory's address and that of Discord's sort go.
fn code() -> (Vec<u8>, usize, usize) {
    unsafe {
        let a = cc_favorites as *const () as *const u8;
        let at = |p: *const u8| p as usize - a as usize;
        (std::slice::from_raw_parts(a, at(&raw const cc_favorites_end)).to_vec(), at(&raw const cc_favorites_memory), at(&raw const cc_favorites_next))
    }
}

/// How an emoji is found in the list: servers' emojis by id, the others by name.
fn key(e: &str) -> u64 {
    if e.len() > 14 {
        if let Ok(id) = e.parse() {
            return id;
        }
    }
    e.bytes().fold(1u64, |h, b| (h ^ b as u64).wrapping_mul(0x5bd1_e995).rotate_left(29))
}

/// The favourites in base64 `FrecencyUserSettings`; nothing if it doesn't say.
pub fn read(proto: &Value) -> Option<Vec<u64>> {
    let b = STANDARD.decode(proto.as_str()?).ok()?;
    let f = fields(&b, 0, b.len())?.into_iter().find(|f| f.0 == 5 && f.1 == 2)?;
    Some(fields(&b, f.2, f.3)?.iter().filter(|e| e.0 == 1 && e.1 == 2).filter_map(|e| Some(key(std::str::from_utf8(&b[e.2..e.3]).ok()?))).collect())
}

/// What to write to the shared memory, in this order. The list in use is never the one being changed.
pub fn writes(keys: &[u64], turn: usize) -> [(usize, Vec<u8>); 2] {
    let keys = &keys[..keys.len().min(MOST)];
    let at = LISTS[turn % 2];
    [(at, std::iter::once(keys.len() as u64).chain(keys.iter().copied()).flat_map(u64::to_le_bytes).collect()), (0, (at as u64).to_le_bytes().into())]
}

/// The call of the sort, in the function that collects matching emojis.
pub fn find(pe: &Pe) -> Result<Extension> {
    let mut found = vec![];
    // mov ecx, 10; lea rsi, [match]; rep movsq
    let add = regex::bytes::Regex::new(r"(?s-u)\xb9\x0a\x00\x00\x00\x48\x8d\xb5(....)\xf3\x48\xa5")?;
    // lea rcx, [matches]; mov rdx, [limit]; call
    let sort = regex::bytes::Regex::new(r"(?s-u)\x48\x8d\x8d....\x48\x8b\x95....\xe8(....)")?;
    let int = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap());
    for f in pe.users_of_file(r"crates/expressions/src\autocomplete.rs")? {
        let (a, z) = pe.function_range(f)?;
        let d = pe.bytes(a, z - a).context("favourites: no code")?;
        let adds: Vec<_> = add.captures_iter(d).collect();
        let [one, two] = &adds[..] else { continue };
        let m = int(&one[1]);
        // Its score, its kind and its id are where the instructions above expect them.
        let has = |op: &[u8], at: i32, end: &[u8]| memchr::memmem::find(d, &[op, &(m + at).to_le_bytes(), end].concat()).is_some();
        let id = d.windows(7).any(|w| w[0] & 0xfb == 0x48 && w[1] == 0x89 && w[2] & 0xc7 == 0x85 && w[3..] == (m + 64).to_le_bytes());
        if int(&two[1]) != m || !id || !has(&[0x66, 0x0f, 0xd6, 0xb5], 24, &[]) || !has(&[0x48, 0xc7, 0x85], 32, &[2, 0, 0, 0]) {
            continue;
        }
        let from = two.get(0).unwrap().end();
        let Some(c) = sort.captures(&d[from..]) else { continue };
        let at = a + from + c.get(1).unwrap().start();
        found.push((at, c[1].to_vec(), (at as i64 + 4 + int(&c[1]) as i64) as usize));
    }
    let [(at, old, sort)] = &found[..] else { bail!("favourites: found {} sorts", found.len()) };
    if pe.callers(*sort)?.len() != 1 || pe.function_start(*sort)? != *sort {
        bail!("favourites: the sort isn't what it was")
    }
    let (code, memory, next) = code();
    Ok(Extension::hooks(code, memory, vec![(next, *sort)], vec![(Patch { what: "favourites first".into(), rva: *at, old: old.clone(), new: vec![] }, 0)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn proto(list: Option<&[&str]>) -> Value {
        let len = |f: u8, b: &[u8]| [&[f << 3 | 2, b.len() as u8], b].concat();
        let mut p = len(1, b"");
        if let Some(l) = list {
            p.extend(len(5, &l.iter().flat_map(|e| len(1, e.as_bytes())).collect::<Vec<_>>()))
        }
        STANDARD.encode(p).into()
    }
    #[test]
    fn favourites_are_read() {
        assert_eq!(read(&proto(Some(&["123456789012345678", "smile"]))), Some(vec![123456789012345678, key("smile")]));
        assert_eq!((read(&proto(Some(&[]))), read(&proto(None)), read(&Value::Null)), (Some(vec![]), None, None));
        assert_ne!(key("smile"), key("smiley"));
    }
    #[test]
    fn favourites_get_the_best_scores() {
        #[repr(C)]
        struct Match {
            room: usize,
            name: *const u8,
            len: usize,
            score: f64,
            kind: u64,
            x: [u64; 3],
            id: u64,
            y: u64,
        }
        let one = |name: &'static str, kind, id, score| Match { room: 0, name: name.as_ptr(), len: name.len(), score, kind, x: [0; 3], id, y: 0 };
        let v = [one("smile", 2, 0, 3.), one("smirk", 2, 0, 2.), one("mine", 1, 123456789012345678, 1.), one("smile", 1, 5, 4.)];
        let vec = [v.len(), v.as_ptr() as usize, v.len()];
        let mut mem = vec![0u8; ROOM];
        // The instructions as they'd be in Discord, going on to a function that changes nothing.
        extern "C" fn sort(v: *const usize, limit: usize) -> usize {
            unsafe { *v.add(2) + limit }
        }
        let (mut c, memory, next) = code();
        c[memory..memory + 8].copy_from_slice(&(mem.as_ptr() as u64).to_le_bytes());
        c[next..next + 8].copy_from_slice(&(sort as *const () as u64).to_le_bytes());
        let run = || unsafe {
            use windows_sys::Win32::System::Memory::*;
            let p = VirtualAlloc(std::ptr::null(), c.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            p.copy_from(c.as_ptr(), c.len());
            assert_eq!(std::mem::transmute::<*mut u8, extern "C" fn(*const usize, usize) -> usize>(p)(vec.as_ptr(), 10), 14);
            v.iter().map(|m| std::ptr::read_volatile(&m.score) > 1e8).collect::<Vec<_>>()
        };
        assert_eq!(run(), [false; 4]);
        for (at, b) in writes(&[key("smirk"), 123456789012345678], 1) {
            mem[at..at + b.len()].copy_from_slice(&b)
        }
        assert_eq!(run(), [false, true, true, false]);
    }
}
