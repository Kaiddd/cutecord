//! SpotifyCrack. Listening along is always on with the plugin, the voice timers and the activity list have separate switches.
use crate::scan::{Patch, Pe};
use anyhow::{bail, Context, Result};

// cmp rdi, rbx; jne cleanup; clear the timer flag; borrow the player; call; nop.
// The second timer can arm itself again for another 30 seconds before the same cleanup.
fn timer(code: &[u8]) -> Option<bool> {
    let [0x48, 0x39, 0xdf, 0x75, skip, 0x48, 0x8b, 0x45, _, 0xc6, 0x80, _, _, _, _, 0, 0x48, 0x8d, 0x4d, slot, 0xe8, _, _, _, _, 0x90, ..] = code else {
        return None;
    };
    let end = 5 + i8::try_from(*skip).ok()? as usize;
    if code.get(end..end + 8)? != [0x48, 0x8b, 0x45, *slot, 0xf0, 0x48, 0xff, 0x08] {
        return None;
    }
    let extra = code.get(26..end)?;
    if extra.is_empty() {
        return Some(false);
    }
    // Borrow the same player and arm the timer for 30,000 ms.
    let arm = [0x48, 0x8d, 0x4d, *slot, 0x41, 0xb8, 0x30, 0x75, 0, 0, 0xb2, 6, 0xe8];
    (extra.starts_with(&[0x48, 0x8d, 0x4d, *slot, 0xe8]) && memchr::memmem::find(extra, &arm).is_some()).then_some(true)
}

fn skip_call(rva: usize, call: &[u8]) -> Patch {
    Patch { what: "Spotify auto-pause".into(), rva, old: call.into(), new: vec![0x90; 5] }
}

pub fn auto_pause(pe: &Pe) -> Result<Vec<Patch>> {
    let handlers = pe.users_of(b"spotify: playback auto paused")?;
    let [pause] = handlers[..] else { bail!("Spotify auto-pause: found {} handlers", handlers.len()) };
    let calls = pe.callers(pause)?;
    let [a, b] = calls[..] else { bail!("Spotify auto-pause: expected two timer calls, found {}", calls.len()) };
    if pe.function_start(a)? == pe.function_start(b)? {
        bail!("Spotify auto-pause: expected separate timer callbacks")
    }
    let mut out = vec![];
    let mut seen = [false; 2];
    for call in calls {
        let (start, end) = pe.function_range(call)?;
        let at = call.checked_sub(20).filter(|&a| a >= start && a < end).context("Spotify auto-pause: incomplete timer")?;
        let code = pe.bytes(at, end - at).context("Spotify auto-pause: truncated timer")?;
        let repeats = timer(code).context("Spotify auto-pause: unexpected timer or cleanup")?;
        if std::mem::replace(&mut seen[repeats as usize], true) {
            bail!("Spotify auto-pause: duplicate timer")
        }
        out.push(skip_call(call, &code[20..25]))
    }
    Ok(out)
}

// test r15 (idle since); sete al; and al, [rsp + 0x298] (show Spotify); save the result.
const IDLE: &[u8] = b"\x4d\x85\xff\x0f\x94\xc0\x22\x84\x24\x98\x02\0\0\x88\x44\x24\x26";

fn idle_patch(at: usize) -> Patch {
    // mov al, 1; nop. Keep the AND, the status and the idle timestamp.
    Patch { what: "Spotify activity while idle".into(), rva: at + 3, old: IDLE[3..6].into(), new: vec![0xb0, 1, 0x90] }
}

pub fn keep_activity(pe: &Pe) -> Result<Vec<Patch>> {
    // Listening (2), seven bytes, "Spotify" compared as "Spot" and "tify".
    let names = pe.code_matches(&regex::bytes::Regex::new(
        r"(?s-u)\x80\xb9....\x02\x75.\x48\x83\xb9....\x07\x75.\x48\x8b\x81....\xbaSpot\x33\x50\x10\x41\xb8tify\x44\x33\x40\x13\x41\x09\xd0\x74",
    )?)?;
    let [spotify] = names[..] else { bail!("Spotify activity: found {} name checks", names.len()) };
    let caller = |target, before: &[u8], what: &str| -> Result<usize> {
        let mut calls = pe.callers(target)?;
        calls.retain(|at| at.checked_sub(before.len()).and_then(|a| pe.bytes(a, before.len())) == Some(before));
        let [call] = calls[..] else { bail!("Spotify activity: found {} calls to {what}", calls.len()) };
        pe.function_start(call)
    };
    // The iterator loads the captured flag into r13b before identifying Spotify.
    let filter = caller(spotify, b"\x48\x8b\x44\x24\x30\x44\x0f\xb6\x28\x48\x89\xd9", "the Spotify check")?;
    let collect = caller(filter, b"\x48\x8d\x8d\x90\x01\0\0", "the activity filter")?;
    let calls = pe.callers(collect)?;
    let [call] = calls[..] else { bail!("Spotify activity: found {} presence builders", calls.len()) };
    let (start, end) = pe.function_range(call)?;
    let code = pe.bytes(start, end - start).context("Spotify activity: truncated builder")?;
    let at = idle_site(code, call - start).context("Spotify activity: unexpected idle check or status fields")?;
    Ok(vec![idle_patch(start + at)])
}

// Capture the flag for the iterator. After collecting, return the status and idle timestamp.
const CAPTURE: &[u8] = b"\x48\x8d\x44\x24\x26\x48\x89\x84\x24\xe8\x01\0\0";
const STATUS: &[u8] = b"\x41\x0f\xb6\x84\x24\xf1\0\0\0\x40\x88\x6e\x21\x4c\x89\x7e\x18";

fn idle_site(code: &[u8], call: usize) -> Option<usize> {
    use memchr::memmem::{find, find_iter};
    let mut sites = find_iter(code.get(..call)?, IDLE);
    let at = sites.next()?;
    if sites.next().is_some() || code[call..].first() != Some(&0xe8) || !code.get(call + 5..)?.starts_with(STATUS) {
        return None;
    }
    find(&code[at + IDLE.len()..call], CAPTURE)?;
    Some(at)
}

// What Spotify's /me said, compared with "premium" (as "prem" and "mium"): once where the account is loaded, and in both
// copies of the code that listens along. Those test their own result, so changing only the saved one wouldn't do.
// test rax, rax (the product); je none; not text or not 7 letters: 0; compare; none: 0; save the result.
const PLAY: &str = r"(?s-u)\x48\x85\xc0\x74\x39\x31\xc9\x48\xba\x03\x00\x00\x00\x00\x00\x00\x80\x48\x39\x10\x75\x2a\x48\x83\x78\x18\x07\x4c\x8b\x85....\x75\x23\x48\x8b\x40\x10\xb9prem\x33\x08\xbamium\x33\x50\x03\x09\xca\x0f\x94\xc1\xeb\x09\x31\xc9\x4c\x8b\x85....\x48\x8d\x85....\x88\x08";
const LOAD: &str = r"(?s-u)\x48\x85\xc0\x74\x37\x48\xb9\x03\x00\x00\x00\x00\x00\x00\x80\x48\x39\x08\x4c\x8b\x85....\x75\x2c\x48\x83\x78\x18\x07\x75\x25\x48\x8b\x40\x10\xb9prem\x33\x08\xbamium\x33\x50\x03\x09\xca\x0f\x94\xc0\xeb\x0d\x31\xc0\x4c\x8b\x85....\xeb\x02\x31\xc0\x48\x8d\x8d....\x88\x01";
const PLAY_LEN: usize = 80;
const LOAD_LEN: usize = 82;

/// Always go where a missing product goes, and answer yes there: Vencord also sets the product, whatever it was.
fn premium_patches(at: usize, code: &[u8]) -> Option<[Patch; 2]> {
    let none = 5 + *code.get(4)? as usize;
    let yes = match code.get(none..none + 2)? {
        [0x31, 0xc9] => 0xb1, // mov cl, 1
        [0x31, 0xc0] => 0xb0, // mov al, 1
        _ => return None,
    };
    let patch = |o: usize, new: Vec<u8>| Patch { what: "Spotify listen along".into(), rva: at + o, old: code[o..o + 2].into(), new };
    (code[3] == 0x74).then(|| [patch(3, vec![0xeb, code[4]]), patch(none, vec![yes, 1])])
}

pub fn listen_along(pe: &Pe) -> Result<Vec<Patch>> {
    let to = |at: usize, len: usize| Some((at + len).wrapping_add_signed(i32::from_le_bytes(pe.bytes(at + len - 4, 4)?.try_into().ok()?) as isize));
    let find = |re| pe.code_matches(&regex::bytes::Regex::new(re)?);
    let (load, play) = (find(LOAD)?, find(PLAY)?);
    let ([load], [a, b]) = (&load[..], &play[..]) else { bail!("Spotify listen along: found {} and {} Premium checks", load.len(), play.len()) };
    let mut out = vec![];
    for (&at, len) in [(load, LOAD_LEN), (a, PLAY_LEN), (b, PLAY_LEN)] {
        // lea rdx, "product"; lea rcx, the reply; mov r8d, 7; call get; nop.
        let key = at - 26;
        if pe.bytes(key, 3) != Some(&[0x48, 0x8d, 0x15]) || to(key, 7).and_then(|k| pe.bytes(k, 7)) != Some(b"product") {
            bail!("Spotify listen along: not the product")
        }
        let code = pe.bytes(at, len).context("Spotify listen along: truncated check")?;
        out.extend(premium_patches(at, code).context("Spotify listen along: unexpected check")?)
    }
    // All three have to end up in the same place, and nothing else may write there.
    let next = |at: usize, len: usize, calls: &[usize]| calls.iter().any(|c| (at + len..at + len + 100).contains(c));
    let after = pe.bytes(load + LOAD_LEN, 100).context("Spotify listen along: truncated account")?;
    let call = memchr::memmem::find(after, b"\x41\xb9\x01\0\0\0\xe8").context("Spotify listen along: the account isn't saved")?;
    let save = to(load + LOAD_LEN + call + 6, 5).context("Spotify listen along: truncated call")?;
    let mut saves = pe.callers(save)?;
    saves.retain(|c| !next(*load, LOAD_LEN, &[*c]));
    let [shared] = saves[..] else { bail!("Spotify listen along: the account is saved from {} other places", saves.len()) };
    let calls = pe.callers(pe.function_start(shared)?)?;
    if calls.len() != 2 || !next(*a, PLAY_LEN, &calls) || !next(*b, PLAY_LEN, &calls) {
        bail!("Spotify listen along: unexpected users of the account")
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_only_for_enabled_options() {
        for (id, default) in [("no_spotify_auto_pause", true), ("keep_spotify_activity_on_idle", false)] {
            let mut s = crate::settings::Settings::default();
            let switch = crate::settings::OPTIONS.iter().find(|o| o.id == id).unwrap();
            assert_eq!(switch.plugin, "spotify_crack");
            assert!(switch.kind == crate::settings::Kind::Switch);
            assert!(!s.plugins.spotify_crack);
            assert_eq!(s.option(id), default);
            let off = s.clone();
            s.set_option(id, !default);
            assert!(!s.needs_restart(&off));
            assert_eq!(s.at_start(), off.at_start());
            s.plugins.spotify_crack = true;
            assert_eq!(s.restarts(&off), ["SpotifyCrack"]);
            let saved = crate::settings::Settings::import(&toml::to_string(&s).unwrap()).unwrap();
            assert!(saved.plugins.spotify_crack);
            assert_eq!(saved.option(id), !default);
            s.set_option(id, default);
            assert_eq!(s.restarts(&saved), ["SpotifyCrack"]);
            assert_ne!(s.at_start(), saved.at_start());
        }
    }

    fn run(code: &[u8], mut args: [u32; 2], input: u64) -> ([u32; 2], u64) {
        use windows_sys::Win32::System::Memory::*;
        unsafe {
            let p = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
            assert!(!p.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), p.cast(), code.len());
            let mut was = 0;
            assert_ne!(VirtualProtect(p, code.len(), PAGE_EXECUTE_READ, &mut was), 0);
            let f: extern "win64" fn(&mut [u32; 2], u64) -> u64 = std::mem::transmute(p);
            let result = f(&mut args, input);
            VirtualFree(p, 0, MEM_RELEASE);
            (args, result)
        }
    }

    /// Run a check on a product: whether it's text, and what it says. None: the profile has none.
    fn premium(check: &[u8], product: Option<(bool, &str)>) -> u32 {
        let value = product.map(|(text, s)| [0x8000_0000_0000_0003 - !text as u64, 0, s.as_ptr() as u64, s.len() as u64]);
        // push rbp; sub rsp, 0x1000; mov rbp, rsp; mov rax, rdx; mov r9, rcx.
        let mut code = b"\x55\x48\x81\xec\0\x10\0\0\x48\x89\xe5\x48\x89\xd0\x49\x89\xc9".to_vec();
        code.extend_from_slice(check);
        // movzx eax, byte ptr [the result]; mov [r9], eax; add rsp, 0x1000; pop rbp; ret.
        code.extend_from_slice(&[0x0f, 0xb6, 0x85]);
        code.extend_from_slice(&check[check.len() - 6..check.len() - 2]);
        code.extend_from_slice(b"\x41\x89\x01\x48\x81\xc4\0\x10\0\0\x5d\xc3");
        run(&code, [9; 2], value.as_ref().map_or(0, |v| v.as_ptr() as u64)).0[0]
    }

    #[test]
    fn listen_along_wants_a_known_check() {
        let mut code = [&[0x48, 0x85, 0xc0, 0x74, 2, 0x90, 0x90][..], &[0x31, 0xc9]].concat();
        let [jump, yes] = premium_patches(0x100, &code).unwrap();
        assert_eq!((jump.rva, jump.old, jump.new), (0x103, vec![0x74, 2], vec![0xeb, 2]));
        assert_eq!((yes.rva, yes.old, yes.new), (0x107, vec![0x31, 0xc9], vec![0xb1, 1]));
        assert!(premium_patches(0, &code[..8]).is_none());
        code[8] = 0xd2;
        assert!(premium_patches(0, &code).is_none());
    }

    #[test]
    fn idle_needs_one_check_and_both_status_fields() {
        let call = IDLE.len() + CAPTURE.len();
        let code = [IDLE, CAPTURE, &[0xe8, 0, 0, 0, 0], STATUS].concat();
        assert_eq!(idle_site(&code, call), Some(0));
        assert_eq!(idle_site(&[IDLE, &code].concat(), IDLE.len() + call), None);
        assert_eq!(idle_site(&code[..code.len() - 1], call), None);
        for at in [6, IDLE.len() + 4, call, code.len() - 1] {
            let mut changed = code.clone();
            changed[at] ^= 1;
            assert_eq!(idle_site(&changed, call), None);
        }
    }

    #[test]
    fn idle_keeps_the_timestamp_and_respects_sharing() {
        // Put idle since in r15 and the sharing flag on the stack. Return both the decision and r15.
        let mut code = vec![0x41, 0x57, 0x48, 0x81, 0xec, 0xa0, 2, 0, 0, 0x49, 0x89, 0xd7];
        code.extend_from_slice(&[0x8a, 1, 0x88, 0x84, 0x24, 0x98, 2, 0, 0]);
        let patch = idle_patch(code.len());
        code.extend_from_slice(IDLE);
        code.extend_from_slice(&[0x8a, 0x44, 0x24, 0x26, 0x88, 0x41, 4, 0x4c, 0x89, 0xf8]);
        code.extend_from_slice(&[0x48, 0x81, 0xc4, 0xa0, 2, 0, 0, 0x41, 0x5f, 0xc3]);
        let mut patched = code.clone();
        patched[patch.rva..patch.rva + patch.old.len()].copy_from_slice(&patch.new);
        for since in [0, 0x1234_5678_9abc] {
            for share in [0, 1] {
                let original = if since == 0 { share } else { 0 };
                assert_eq!(run(&code, [share, 0], since), ([share, original], since));
                assert_eq!(run(&patched, [share, 0], since), ([share, share], since));
            }
        }
    }

    #[test]
    fn only_the_timer_call_is_skipped() {
        // Count automatic and manual pauses separately. Pass a register value through both.
        let call = [0xe8, 10, 0, 0, 0];
        let patch = skip_call(4, &call);
        let mut code = vec![0x48, 0x83, 0xec, 0x28];
        code.extend_from_slice(&call);
        code.extend_from_slice(&[0xe8, 8, 0, 0, 0, 0x48, 0x83, 0xc4, 0x28, 0xc3]);
        code.extend_from_slice(&[0xff, 0x01, 0xc3]);
        code.extend_from_slice(&[0xff, 0x41, 4, 0x48, 0x89, 0xd0, 0xc3]);
        assert_eq!(run(&code, [0; 2], 0x1234_5678_9abc), ([1, 1], 0x1234_5678_9abc));
        code[patch.rva..patch.rva + patch.old.len()].copy_from_slice(&patch.new);
        assert_eq!(run(&code, [0; 2], 0x1234_5678_9abc), ([0, 1], 0x1234_5678_9abc));
    }

    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let mut s = crate::settings::Settings::default();
        for plugin in crate::settings::PLUGINS {
            s.plugins.set(plugin.id, false);
        }
        s.keep_spotify_activity_on_idle = true;
        assert!(crate::singles(&pe, &s).0.is_empty());
        s.plugins.spotify_crack = true;
        s.keep_spotify_activity_on_idle = false;
        s.no_spotify_auto_pause = false;
        // Listening along has no option, like in Vencord.
        let (along, report) = crate::singles(&pe, &s);
        assert_eq!(report, [("SpotifyCrack".into(), Ok(6))]);
        for (pair, len) in along.chunks(2).zip([LOAD_LEN, PLAY_LEN, PLAY_LEN]) {
            let at = pair[0].rva - 3;
            let check = pe.bytes(at, len).unwrap();
            let mut patched = check.to_vec();
            for p in pair {
                assert_eq!(&patched[p.rva - at..p.rva - at + 2], p.old);
                patched[p.rva - at..p.rva - at + 2].copy_from_slice(&p.new);
            }
            for (product, was) in [
                (Some((true, "premium")), 1),
                (Some((true, "free")), 0),
                (Some((true, "freemium")), 0),
                (Some((true, "premiun")), 0),
                (Some((false, "premium")), 0),
                (None, 0),
            ] {
                assert_eq!((premium(check, product), premium(&patched, product)), (was, 1), "{product:?}");
            }
        }
        s.keep_spotify_activity_on_idle = true;
        let (idle, report) = crate::singles(&pe, &s);
        assert_eq!(report, [("SpotifyCrack".into(), Ok(7))]);
        let [.., p] = idle.as_slice() else { panic!("expected one Spotify idle check") };
        assert_eq!(pe.bytes(p.rva, 3), Some(p.old.as_slice()));
        assert_eq!(pe.bytes(p.rva - 3, IDLE.len()), Some(IDLE));
        assert_eq!(p.new, [0xb0, 1, 0x90]);

        s.keep_spotify_activity_on_idle = false;
        s.no_spotify_auto_pause = true;
        let (patches, report) = crate::singles(&pe, &s);
        assert_eq!(report, [("SpotifyCrack".into(), Ok(8))]);
        let patches = &patches[6..];
        assert_ne!(pe.function_start(patches[0].rva).unwrap(), pe.function_start(patches[1].rva).unwrap());
        for p in patches {
            assert_eq!(p.old[0], 0xe8);
            assert_eq!(pe.bytes(p.rva, 5), Some(p.old.as_slice()));
            assert_eq!(p.new, [0x90; 5]);
            let (_, end) = pe.function_range(p.rva).unwrap();
            let mut code = pe.bytes(p.rva - 20, end - (p.rva - 20)).unwrap().to_vec();
            let repeats = timer(&code).unwrap();
            if repeats {
                let mut changed = code.clone();
                let n = 26 + memchr::memmem::find(&changed[26..], &[0x41, 0xb8, 0x30, 0x75, 0, 0]).unwrap();
                changed[n + 2] ^= 1;
                assert_eq!(timer(&changed), None);
            }
            assert_eq!(timer(&code[..26]), None);
            code[19] ^= 8;
            assert_eq!(timer(&code), None);
        }
    }
}
