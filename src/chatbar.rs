//! Buttons next to the message box, before Discord's own.
//!
//! Discord goes through a short list of kinds of buttons there and makes each one that this chat has. It gets a list with
//! our kinds first, whose buttons are made like Discord's own ones. Their icons are drawings that move, in files packed into the
//! program, so ours is added to those.
use crate::{
    launch,
    scan::{Patch, Pe},
    settings::Settings,
    shapes,
    sidebar::Extension,
};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

/// Shared memory: the thread to tell, the visibility and state of each button from byte 8, then the click counts.
pub const ROOM: usize = 0x1000;
const LOOK: usize = 8;
/// Translate left and right clicks have values 0 and 1.
pub const CLICK: u32 = 0x8000 + 55;
/// The button's id in Discord's window, and what it's called.
pub const ID: &str = "cutecord-translate";
pub const LABEL: &str = "Open Translate Modal";
pub const SILENT_CLICK: usize = 2;
const SILENT_ID: &str = "cutecord-silent-message";
const ENABLE: &str = "Enable Silent Message";
const DISABLE: &str = "Disable Silent Message";
const BELL: u8 = 0x11;
/// Discord's own kinds go up to 5.
const KIND: u8 = 0x10;
const FILE: &str = "lottie/icons/CutecordTranslate.json";
const FILES: [&str; 3] = [FILE, "lottie/icons/CutecordBellOff.json", "lottie/icons/CutecordBellOn.json"];
/// The most of Discord's colours that is copied, and the size of a button that there's room for.
const THEME: usize = 0x780;
const BUTTON: usize = 0x700;

core::arch::global_asm!(
    r#"
.globl cc_chat
.globl cc_chat_left
.globl cc_chat_silent
.globl cc_chat_right
.globl cc_chat_drop
.globl cc_chat_slots
.globl cc_chat_end
.p2align 4
// Instead of the function that says who makes a kind of button (rdx: the kind; returns that in rax, and the kind in dl).
cc_chat:
    cmp byte ptr [rdx], {kind}
    je 1f
    cmp byte ptr [rdx], {bell}
    jne 10f
    lea rax, [rip+cc_chat_make_bell]
    mov dl, {bell}
    ret
10: jmp [rip+cc_chat_slots+8]
1:  lea rax, [rip+cc_chat_make]
    mov dl, {kind}
    ret
.p2align 4
// Makes the button in rcx, or says there's none. r8: the colours, then what this chat has.
cc_chat_make_bell:
    mov eax, 1
    jmp 11f
cc_chat_make:
    xor eax, eax
11: push rbx
    push rsi
    push rdi
    sub rsp, 0xee0
    mov edi, eax
    mov rbx, rcx
    mov rsi, [rip+cc_chat_slots]
    cmp byte ptr [rsi+rdi*2+8], 0
    je 8f
    // Where there are no emojis, nothing can be written.
    mov rax, [rip+cc_chat_slots+40]
    cmp byte ptr [r8+rax], 0
    je 8f
    mov r10, [r8]
    test edi, edi
    jnz 12f
    cmp byte ptr [rsi+9], 0
    je 3f
    // The same colours, but green for icons.
    xor eax, eax
2:  mov rcx, [r10+rax]
    mov [rsp+rax+0x60], rcx
    add rax, 8
    cmp rax, [rip+cc_chat_slots+48]
    jb 2b
    mov rax, [rip+cc_chat_slots+56]
    mov dword ptr [rsp+rax+0x60], 0x2d7d46ff
    mov dword ptr [rsp+rax+0x64], 0x2d7d46ff
    lea r10, [rsp+0x60]
3:  lea rdx, [rip+16f]
    mov r8d, {id_len}
    lea r9, [rip+cc_chat_slots+88]
    lea rax, [rip+15f]
    mov r11d, {label_len}
    jmp 13f
12: lea rdx, [rip+17f]
    mov r8d, {silent_len}
    lea r9, [rip+cc_chat_slots+216]
    lea rax, [rip+18f]
    mov r11d, {enable_len}
    cmp byte ptr [rsi+11], 0
    je 13f
    add r9, 32
    lea rax, [rip+19f]
    mov r11d, {disable_len}
13: mov byte ptr [rsp+0x40], 0x18
    mov [rsp+0x48], rax
    mov [rsp+0x50], r11
    lea rax, [rsp+0x40]
    mov [rsp+0x20], rax
    mov byte ptr [rsp+0x28], 0
    mov [rsp+0x30], r10
    lea rcx, [rsp+0x7e0]
    call [rip+cc_chat_slots+16]
    // What a click does. Discord counts who uses it, and it must never reach none.
    mov rax, 0x10000000000
    cmp qword ptr [rsi+0x40], 0
    jne 4f
    mov [rsi+0x40], rax
    mov [rsi+0x48], rax
    mov [rsi+0x60], rax
    mov [rsi+0x68], rax
4:  mov rdx, [rip+cc_chat_slots+64]
    lea rcx, [rsp+rdx+0x7e0]
    lea r8, [rsi+0x40]
    inc qword ptr [r8]
    mov [rcx], r8
    lea rax, [rip+cc_chat_slots+120]
    test edi, edi
    jz 14f
    lea rax, [rip+cc_chat_slots+280]
    mov [rcx+8], rax
    jmp 20f
14: mov [rcx+8], rax
    lea r8, [rsi+0x60]
    inc qword ptr [r8]
    mov [rcx+0x20], r8
    lea rax, [rip+cc_chat_slots+168]
    mov [rcx+0x28], rax
20: mov rcx, rbx
    lea rdx, [rsp+0x7e0]
    call [rip+cc_chat_slots+24]
    jmp 9f
8:  mov qword ptr [rbx], 0
9:  mov rax, rbx
    add rsp, 0xee0
    pop rdi
    pop rsi
    pop rbx
    ret
.p2align 4
cc_chat_silent:
    mov r8d, {silent_click}
    jmp 5f
cc_chat_left:
    xor r8d, r8d
    jmp 5f
.p2align 4
// It ends here: the message box has a menu of its own.
cc_chat_right:
    mov rax, [rsp+0x28]
    mov rcx, [rip+cc_chat_slots+72]
    mov byte ptr [rax+rcx], 0
    mov r8d, 1
5:  sub rsp, 0x28
    mov rax, [rip+cc_chat_slots]
    mov ecx, [rax]
    mov edx, {click}
    xor r9d, r9d
    mov rax, [rip+cc_chat_slots+32]
    call [rax]
    add rsp, 0x28
    ret
.p2align 4
cc_chat_drop:
    ret
15: .ascii "Open Translate Modal"
16: .ascii "cutecord-translate"
17: .ascii "cutecord-silent-message"
18: .ascii "Enable Silent Message"
19: .ascii "Disable Silent Message"
.p2align 3
cc_chat_slots: .fill 41, 8, 0
cc_chat_end:
"#,
    kind = const KIND,
    bell = const BELL,
    id_len = const ID.len(),
    label_len = const LABEL.len(),
    silent_len = const SILENT_ID.len(),
    enable_len = const ENABLE.len(),
    disable_len = const DISABLE.len(),
    silent_click = const SILENT_CLICK,
    click = const CLICK,
);
extern "C" {
    fn cc_chat();
    fn cc_chat_left();
    fn cc_chat_silent();
    fn cc_chat_right();
    fn cc_chat_drop();
    static cc_chat_slots: u8;
    static cc_chat_end: u8;
}

/// What the instructions read, in this order: the shared memory's address, functions (who makes Discord's own kinds, what makes a
/// button, what turns it into part of the window, where the address of PostThreadMessageW is), and numbers (where it says
/// whether a chat has emojis, how much of the colours is copied, where an icon's are, where a click goes in a button and what
/// stops one). Then the icon's file with the parts it has, and what Discord knows about each click.
struct Slots {
    functions: [usize; 4],
    numbers: [u64; 5],
    parts: usize,
}
const ICONS: [usize; 3] = [88, 216, 248];
const CLICKS: [usize; 3] = [120, 168, 280];

fn at(p: *const u8) -> usize {
    p as usize - cc_chat as *const () as usize
}
impl Slots {
    /// The instructions, where the shared memory's address goes, Discord's functions and our own.
    #[allow(clippy::type_complexity)]
    fn code(&self) -> (Vec<u8>, usize, Vec<(usize, usize)>, Vec<(usize, usize)>) {
        let (n, slots) = (at(&raw const cc_chat_end), at(&raw const cc_chat_slots));
        let mut code = unsafe { std::slice::from_raw_parts(cc_chat as *const () as *const u8, n) }.to_vec();
        let mut put = |o: usize, n: u64| code[slots + o..][..8].copy_from_slice(&n.to_le_bytes());
        for (i, n) in self.numbers.iter().enumerate() {
            put(40 + i * 8, *n)
        }
        let mut functions: Vec<_> = self.functions.iter().enumerate().map(|(i, f)| (slots + 8 + i * 8, *f)).collect();
        for (o, name) in ICONS.into_iter().zip(FILES) {
            put(o + 8, name.len() as u64);
            put(o + 24, 2);
            functions.push((slots + o + 16, self.parts));
        }
        let mut own = vec![];
        for (o, f) in CLICKS.into_iter().zip([cc_chat_left as *const (), cc_chat_right as *const (), cc_chat_silent as *const ()]) {
            put(o + 8, 8);
            put(o + 16, 8);
            own.push((slots + o, at(cc_chat_drop as *const () as _)));
            own.extend((3..6).map(|i| (slots + o + i * 8, at(f as _))));
        }
        (code, slots, functions, own)
    }
}

/// The icon in the format of Discord's: Vencord's shape, in the middle and as large as theirs.
fn icon() -> Value {
    drawing("Translate", shapes::TRANSLATE.4)
}

// Vencord's bell in absolute coordinates. The two sides of its 5.99068-wide mask meet the curves at x+y = 24 +/- 4.23605.
pub const BELL_PATH: &str = concat!(
    "M18 10.7101C15.1085 9.84957 13 7.17102 13 4C13 3.69264 13.0198 3.3899 13.0582 3.093C12.7147 3.03189 12.3611 3 12 3",
    "C8.686 3 6 5.686 6 9L6 14C6 15.657 4.656 17 3 17L3 18L21 18L21 17C19.344 17 18 15.657 18 14Z",
    "M8.55493 19C9.24793 20.19 10.5239 21 11.9999 21C13.4759 21 14.7519 20.19 15.4449 19Z",
    "M18.2624 5.50209L21 2.5L21 1L16.0349 1L16.0349 2.49791L18.476 2.49791L16 5.61088L16 7L21 7L21 5.50209Z"
);
fn bell(enabled: bool) -> Value {
    if enabled {
        return drawing("SilentMessageToggle", BELL_PATH);
    }
    let mut icon = drawing(
        "SilentMessageToggle",
        concat!(
            "M13.4068 6.3572C13.1434 5.6206 13 4.8271 13 4C13 3.69264 13.0198 3.3899 13.0582 3.093C12.7147 3.03189 12.3611 3 12 3",
            "C8.686 3 6 5.686 6 9L6 13.764Z",
            "M17.6428 10.5932C17.7605 10.6353 17.8796 10.6743 18 10.7101L18 14C18 15.657 19.344 17 21 17L21 18L10.2361 18Z",
            "M8.8272 19.4089C9.5552 20.3717 10.7 21 11.9999 21C13.4759 21 14.7519 20.19 15.4449 19L9.2361 19Z",
            "M18.764 1L16.0349 1L16.0349 2.49791L17.266 2.49791Z"
        ),
    );
    let mut slash = drawing("Slash", "M21.178 1.70703L22.592 3.12103L4.12103 21.593L2.70703 20.178Z")["layers"][0]["shapes"][0].take();
    slash["it"][1]["c"]["k"] = json!([0.949, 0.247, 0.263, 1]);
    slash["nm"] = "Slash".into();
    slash["ix"] = 2.into();
    icon["layers"][0]["shapes"].as_array_mut().unwrap().push(slash);
    icon
}

fn drawings() -> [Value; 3] {
    [icon(), bell(false), bell(true)]
}

fn drawing(name: &str, path: &str) -> Value {
    let mut words = path.char_indices().peekable();
    let mut next = || -> Option<(char, Vec<f64>)> {
        let (_, c) = words.next()?;
        let from = words.peek().map_or(path.len(), |w| w.0);
        while words.next_if(|w| !w.1.is_ascii_alphabetic()).is_some() {}
        let to = words.peek().map_or(path.len(), |w| w.0);
        Some((c, path[from..to].split([' ', ',']).filter_map(|n| n.parse().ok()).collect()))
    };
    let round = |p: [f64; 2]| p.map(|n| (n * 1000.).round() / 1000.);
    // Corners, and how a line comes into and leaves each.
    type Line = Vec<[[f64; 2]; 3]>;
    let (mut lines, mut line): (Vec<Line>, Line) = (vec![], vec![]);
    while let Some((c, n)) = next() {
        match (c, &n[..]) {
            ('M' | 'L', &[x, y]) => line.push([[x, y], [0.; 2], [0.; 2]]),
            ('C', &[ax, ay, bx, by, x, y]) => {
                if let Some([p, _, out]) = line.last_mut() {
                    *out = [ax - p[0], ay - p[1]]
                }
                line.push([[x, y], [bx - x, by - y], [0.; 2]])
            }
            // A curve with one point beside it, as one with two.
            ('Q', &[cx, cy, x, y]) => {
                if let Some([p, _, out]) = line.last_mut() {
                    *out = [(cx - p[0]) * 2. / 3., (cy - p[1]) * 2. / 3.]
                }
                line.push([[x, y], [(cx - x) * 2. / 3., (cy - y) * 2. / 3.], [0.; 2]])
            }
            _ => {
                // The last corner is the first one again.
                if line.len() > 1 && line[0][0] == line[line.len() - 1][0] {
                    line[0][1] = line.pop().unwrap()[1]
                }
                lines.push(std::mem::take(&mut line))
            }
        }
    }
    let mut parts: Vec<Value> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let of = |k: usize| l.iter().map(|p| round(p[k])).collect::<Vec<_>>();
            json!({"ind": i, "ty": "sh", "ix": i + 1, "ks": {"a": 0, "k": {"i": of(1), "o": of(2), "v": of(0), "c": true}, "ix": 2},
                "nm": format!("Path {}", i + 1), "mn": "ADBE Vector Shape - Group", "hd": false})
        })
        .collect();
    let still = |k: Value, ix: u32| json!({"a": 0, "k": k, "ix": ix});
    parts.push(json!({"ty": "fl", "c": still(json!([1, 1, 1, 1]), 4), "o": still(json!(100), 5), "r": 1, "bm": 0, "nm": "Fill 1",
        "mn": "ADBE Vector Graphic - Fill", "hd": false}));
    parts.push(json!({"ty": "tr", "p": still(json!([0, 0]), 2), "a": still(json!([0, 0]), 1), "s": still(json!([100, 100]), 3),
        "r": still(json!(0), 6), "o": still(json!(100), 7), "sk": still(json!(0), 4), "sa": still(json!(0), 5), "nm": "Transform"}));
    json!({"v": "5.12.1", "fr": 60, "ip": 0, "op": 150, "w": 24, "h": 24, "nm": name, "ddd": 0, "assets": [],
        "layers": [{"ddd": 0, "ind": 1, "ty": 4, "nm": name, "sr": 1,
            "ks": {"o": still(json!(100), 11), "r": still(json!(0), 10), "p": still(json!([12, 12, 0]), 2), "a": still(json!([12, 12, 0]), 1),
                "s": still(json!([108.5, 108.5, 100]), 6)},
            "ao": 0,
            "shapes": [{"ty": "gr", "it": parts, "nm": "Group 1", "np": lines.len() + 1, "cix": 2, "bm": 0, "ix": 1, "mn": "ADBE Vector Group", "hd": false}],
            "ip": 0, "op": 180, "st": 0, "bm": 0}],
        "markers": [{"tm": 0, "cm": "click", "dr": 66}, {"tm": 90, "cm": "hover", "dr": 40}], "props": {}})
}

fn int(b: &[u8]) -> usize {
    i32::from_le_bytes(b.try_into().unwrap()) as isize as usize
}
fn regex(s: &str) -> Result<regex::bytes::Regex> {
    Ok(regex::bytes::RegexBuilder::new(&format!("(?s-u){s}")).size_limit(1 << 24).build()?)
}
fn code(pe: &Pe, f: usize) -> Result<(usize, &[u8])> {
    let (a, z) = pe.function_range(f)?;
    Ok((a, pe.bytes(a, z - a).context("chat bar: no code")?))
}
/// Where the offset that is group `i` of a match in the code at `a` leads.
fn to(a: usize, c: &regex::bytes::Captures, i: usize) -> usize {
    let m = c.get(i).unwrap();
    (a + m.end()).wrapping_add(int(m.as_bytes()))
}
fn one(v: Vec<usize>, what: &str) -> Result<usize> {
    let [x] = v[..] else { bail!("chat bar: found {} {what}", v.len()) };
    Ok(x)
}

/// What a right click on something has to change so that nothing below it gets the click too.
fn stop(pe: &Pe, right: usize) -> Result<u64> {
    let set = regex(&format!(r"\x48\x89\x82{}\x48\x8d\x05(....)\x48\x89\x82{}", hex(right), hex(right + 8)))?;
    // Its last argument, then where the mouse was, then that.
    let does = regex(concat!(
        r"^\x55\x41\x57\x41\x56\x56\x57\x53\x48\x81\xec\xc8\x00\x00\x00\x48\x8d\xac\x24\x80\x00\x00\x00.{8}\x48\x89\xcf\x48\x8b\xb5\xa0\x00\x00\x00",
        r"\xf3\x0f\x11\x4d.\xf3\x0f\x11\x55.\xc6\x86(....)\x00"
    ))?;
    let mut all = vec![];
    for m in pe.code_matches(&set)? {
        let c = pe.bytes(m, 21).and_then(|b| set.captures(b)).context("chat bar: no code")?;
        let t = to(m, &c, 1);
        let Some(f) = pe.u64_at(t + 40).and_then(|f| f.checked_sub(pe.base)) else { continue };
        if let Some(c) = pe.bytes(f, 80).and_then(|b| does.captures(b)) {
            all.push(int(&c[1]))
        }
    }
    all.sort_unstable();
    all.dedup();
    Ok(one(all, "ways to end a click")? as u64)
}
fn hex(n: usize) -> String {
    (n as u32).to_le_bytes().iter().map(|b| format!(r"\x{b:02x}")).collect()
}

/// The files packed into Discord with its moving icons, and ours with them.
fn pack(pe: &Pe, x: &mut Extension, memory: usize) -> Result<()> {
    const WHAT: &str = "chat bar's icon";
    // A file's name (address, length) and its number, sorted by name; and by number: from, to and unpacked size in the data,
    // whether it's packed, and with what dictionary.
    const NAMED: usize = 24;
    const ENTRY: usize = 16;
    let at = |rva: usize| ((pe.base + rva) as u64).to_le_bytes();
    let r = pe.section(".rdata")?.0.rva;
    let file = |a: usize| -> Option<(&[u8], usize, usize)> {
        let [p, n, i] = [0, 8, 16].map(|o| pe.u64_at(a + o));
        let (p, n) = (p?.checked_sub(pe.base)?, n?);
        let name = pe.bytes(p, (n < 256).then_some(n)?)?;
        (i? <= 4096 && name.contains(&b'/') && name.iter().all(|c| c.is_ascii_graphic())).then_some((name, i?, p))
    };
    let usual = b"lottie/icons/Sticker.json";
    let mut tables = vec![];
    for f in pe.find_rdata(usual)? {
        for p in pe.find_rdata(&[at(f), (usual.len() as u64).to_le_bytes()].concat())? {
            if p % 8 != 0 || file(p).is_none() {
                continue;
            }
            let (mut a, mut b) = (p, p);
            while a >= r + NAMED && file(a - NAMED).is_some() {
                a -= NAMED
            }
            while file(b).is_some() {
                b += NAMED
            }
            tables.push((a, (b - a) / NAMED))
        }
    }
    let [(files_at, n)] = tables[..] else { bail!("{WHAT}: found {} tables of files", tables.len()) };
    let files: Vec<_> = (0..n).filter_map(|i| file(files_at + i * NAMED)).collect();
    if !files.is_sorted() || files.iter().any(|f| FILES.iter().any(|name| f.0 == name.as_bytes())) {
        bail!("{WHAT}: the files look different")
    }
    // Files, entries, dictionaries and data, each an address and how many.
    let pack_at = one(pe.find_rdata(&[at(files_at), (n as u64).to_le_bytes()].concat())?, "lists of files")?;
    let pack: Vec<usize> = (0..8).filter_map(|i| pe.u64_at(pack_at + i * 8)).collect();
    let count = files.iter().map(|f| f.1).max().unwrap_or(0) + 1;
    if pack.len() != 8 || pack[3] != count {
        bail!("{WHAT}: the packed files look different")
    }
    let place = |i: usize| pack[i].checked_sub(pe.base).context("chat bar's icon: the packed files look different");
    let entries = pe.bytes(place(2)?, count * ENTRY).context("chat bar's icon: no packed files")?;
    let end = |e: &[u8]| (int(&e[..4]), int(&e[4..8]));
    if !entries.chunks(ENTRY).all(|e| end(e).0 < end(e).1 && end(e).1 <= pack[7] && e[12] <= 1 && e[13] as usize <= pack[5]) {
        bail!("{WHAT}: the packed files look different")
    }
    // Both are only read through the list.
    if !pe.lea_refs_any(vec![files_at, place(2)?])?.is_empty() {
        bail!("{WHAT}: the files are used differently")
    }

    let mut names: Vec<_> = files.iter().map(|&(name, i, p)| (name, i, p, false)).collect();
    let mut extra = vec![];
    for (i, ((file, slot), drawing)) in FILES.into_iter().zip(ICONS).zip(drawings()).enumerate() {
        let name = x.append(1, file.as_bytes());
        x.address(memory + slot, name, true);
        names.push((file.as_bytes(), count + i, name, true));
        let text = drawing.to_string();
        extra.push((x.append(1, text.as_bytes()), text.len()));
    }
    names.sort_unstable_by_key(|f| f.0);
    let table = x.append(8, &[]);
    for (name, index, p, own) in names {
        let o = x.append(8, &[0, name.len() as u64, index as u64].map(u64::to_le_bytes).concat());
        x.address(o, p, own)
    }
    // The data stays where it is, and ours is far behind it.
    let list = x.append(8, entries);
    for (drawing, len) in extra {
        let ours = x.append(8, &[0, 0, len as u32, 0].map(u32::to_le_bytes).concat());
        x.distance(ours, drawing, place(6)?);
        x.distance(ours + 4, drawing + len, place(6)?);
    }
    x.pointer(pack_at, files_at, table);
    x.pointer(pack_at + 16, place(2)?, list);
    // How long the data is only serves to refuse what's beyond it.
    for (o, old, new) in [(8, n, n + FILES.len()), (24, count, count + FILES.len()), (56, pack[7], u32::MAX as usize)] {
        x.change(Patch { what: WHAT.into(), rva: pack_at + o, old: old.to_le_bytes().into(), new: new.to_le_bytes().into() })
    }
    Ok(())
}

pub fn find(pe: &Pe) -> Result<Extension> {
    // The list of kinds, and the loop over it.
    let list = regex(r"\x4c\x8d\x35(....)\xb3\x01\x4c\x8d\xbd....\xf3\x44\x0f\x10\x15....\x48\x83\xff(\x06)\x0f\x84....\x49\x89\xfd[\x40-\x4f]?\x0f\xb6")?;
    let from = one(pe.code_matches(&list)?, "lists of buttons")?;
    let (a, z) = pe.function_range(from)?;
    let d = pe.bytes(from, z.saturating_sub(from).min(0x400)).context("chat bar: no code")?;
    let c = list.captures(d).filter(|c| c.get(0).unwrap().start() == 0 && a <= from).context("chat bar: no list of buttons")?;
    let (kinds, end) = (to(from, &c, 1), from + c.get(2).unwrap().start());
    let who = regex(r"\x4c\x89\xfa\xe8(....)\x90\x49\x8d\x7d\x01\x80\xfa\xff\x0f\x84")?;
    let last = regex(r"\x49\x83\xfd(\x05)\x0f\x85")?;
    let (Some(who), Some(last)) = (who.captures(d), last.captures(d)) else { bail!("chat bar: the buttons are made differently") };
    let old = pe.bytes(kinds, 6).context("chat bar: no list of buttons")?;
    if old.iter().any(|k| *k > 5) || (0..6).any(|k| !old.contains(&k)) {
        bail!("chat bar: other buttons")
    }

    // How the sticker button is made.
    const LABELS: [&[u8]; 2] = [b"STICKER_BUTTON_LABEL", b"GIF_BUTTON_LABEL"];
    let made = regex(concat!(
        r"\x41\x80\x78(.)\x00\x0f\x84.*\x8a\x43.\x48\x8b\x0b\x48\x89\x4c\x24\x30\x88\x44\x24\x28\x4c\x89\x74\x24\x20\x48\x8d\x15....\x4c\x8d\x0d(....)",
        r"\x48\x8d\x4d.\x41\xb8\x07\x00\x00\x00\xe8(....).*\x48\x8d\x8d....\x48\x8d\x55.\xe8(....)\x90\x4c\x8d\x05....\x48\x8d\x95....\x48\x89\xf1\xe8(....)\xeb"
    ))?;
    let mut stickers = vec![];
    for f in pe.users_of(LABELS[0])? {
        let (a, d) = code(pe, f)?;
        if let Some(c) = made.captures(d) {
            stickers.push((c[1][0], [2, 3, 4, 5].map(|i| to(a, &c, i))))
        }
    }
    let [(has, [file, button, click, part])] = stickers[..] else { bail!("chat bar: found {} sticker buttons", stickers.len()) };
    // Whether a chat has each comes in the order GIFs, stickers, emojis.
    let gif = regex(&format!(r"\x41\x80\x78\x{:02x}\x00\x0f\x84", has.wrapping_sub(1)))?;
    if !pe.users_of(LABELS[1])?.into_iter().any(|f| code(pe, f).is_ok_and(|(_, d)| gif.is_match(d))) {
        bail!("chat bar: no GIF button")
    }
    // The file, and the names of the two parts it has.
    let parts = (pe.u64_at(file + 8) == Some(25) && pe.u64_at(file + 24) == Some(2)).then(|| pe.u64_at(file + 16)).flatten();
    let parts = parts.and_then(|p| p.checked_sub(pe.base)).context("chat bar: another icon")?;

    // Where a button has what a click does, and how large it is.
    let (_, d) = code(pe, click)?;
    let c = regex(r"\x48\x89\x81(....)\x48\x8d\x05....\x48\x89\x81(....).*\x41\xb8(....)\x48\x89\xf1\xe8")?.captures(d).context("chat bar: another click")?;
    let (left, size) = (int(&c[1]), int(&c[3]));
    let (_, d) = code(pe, part)?;
    let whole = regex(r"^\x56\x48\x81\xec....\x48\x89\xce\x48\x8d\x4c\x24.\x41\xb8(....)\xe8")?.captures(d).context("chat bar: another button")?;
    if int(&c[2]) != left + 8 || int(&whole[1]) != size || size > BUTTON || left + 0x30 > size {
        bail!("chat bar: another button")
    }
    // Which colours an icon has.
    let (a, d) = code(pe, button)?;
    let c = regex(r"\x48\x89\x4c\x24\x30\x88\x5c\x24\x28\x48\x89\x44\x24\x20\x48\x8d\x7c\x24.\x48\x89\xf9\xe8(....)")?
        .captures(d)
        .context("chat bar: another button")?;
    let (_, d) = code(pe, to(a, &c, 1))?;
    let c = regex(r"\x48\x8b\x85(....).{14}\x8b\xb8(....)")?.captures(d).context("chat bar: other colours")?;
    let second = regex(r"\x48\x8b\x85(....)\x8b\x90(....)")?.captures(d).context("chat bar: other colours")?;
    let color = int(&c[2]);
    if c[1] != second[1] || int(&second[2]) != color + 4 || !color.is_multiple_of(4) || color + 8 > THEME {
        bail!("chat bar: other colours")
    }

    let slots = Slots {
        functions: [to(from, &who, 1), button, part, pe.import("PostThreadMessageW").context("chat bar: no way to tell")?],
        numbers: [has as u64 + 1, (color + 8).next_multiple_of(8) as u64, color as u64, left as u64, stop(pe, left + 0x20)?],
        parts,
    };
    let (b, memory, functions, own) = slots.code();
    let patch = |rva: usize, old: &[u8], new: &[u8]| Patch { what: "chat bar".into(), rva, old: old.into(), new: new.into() };
    let call = from + who.get(1).unwrap().start();
    let mut x = Extension::program(&b, memory, &own, functions, &[], vec![(patch(call, &who[1], &[]), 0)]);
    let ours = x.append(1, &[&[BELL, KIND], old].concat());
    x.lead(patch(from + 3, &c_bytes(pe, from + 3)?, &[]), ours);
    x.change(patch(end, &[6], &[8]));
    x.change(patch(from + last.get(1).unwrap().start(), &[5], &[7]));
    pack(pe, &mut x, memory)?;
    Ok(x)
}
fn c_bytes(pe: &Pe, at: usize) -> Result<Vec<u8>> {
    Ok(pe.bytes(at, 4).context("chat bar: no code")?.into())
}

/// Shows, hides or colours the buttons.
pub fn tell(pid: u32, at: usize, s: &Settings, silent: bool) {
    if at != 0 {
        launch::poke(pid, at + LOOK, &look(s, silent))
    }
}
fn look(s: &Settings, silent: bool) -> [u8; 4] {
    [
        (s.plugins.translate && s.translate_chat_button) as u8,
        s.auto_translate as u8,
        (s.plugins.silent_message_toggle && s.silent_message_button) as u8,
        silent as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Runs the instructions with functions of our own in place of Discord's.
    #[test]
    fn button() {
        #[derive(Default, Debug, PartialEq)]
        struct Seen {
            id: String,
            label: String,
            file: String,
            active: u8,
            colors: [u32; 3],
            told: Vec<[usize; 4]>,
        }
        static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
        const LEFT: usize = 0x6b0;
        fn text(p: *const u8, n: usize) -> String {
            unsafe { String::from_utf8(std::slice::from_raw_parts(p, n).to_vec()).unwrap() }
        }
        extern "C" fn who(_: usize, kind: *const u8) -> usize {
            unsafe { *kind as usize + 100 }
        }
        extern "C" fn make(out: *mut u8, id: *const u8, n: usize, file: *const usize, label: *const usize, active: u8, theme: *const u32) -> *mut u8 {
            unsafe {
                assert_eq!(out as usize % 16, 0);
                out.write_bytes(0, 0x6f8);
                assert_eq!((*(label as *const u8), *file.add(3)), (0x18, 2));
                *SEEN.lock().unwrap() = Some(Seen {
                    id: text(id, n),
                    label: text(*label.add(1) as _, *label.add(2)),
                    file: text(*file as _, *file.add(1)),
                    active,
                    colors: [*theme.add(0x698 / 4), *theme.add(0x6ac / 4), *theme.add(0x6b0 / 4)],
                    told: vec![],
                });
            }
            out
        }
        extern "C" fn part(out: *mut usize, b: *const u8) -> *mut usize {
            unsafe {
                for (i, o) in [LEFT, LEFT + 8, LEFT + 0x20, LEFT + 0x28].into_iter().enumerate() {
                    *out.add(i) = *(b.add(o) as *const usize)
                }
            }
            out
        }
        extern "C" fn post(thread: u32, m: u32, w: usize, l: usize) -> i32 {
            SEEN.lock().unwrap().as_mut().unwrap().told.push([thread as _, m as _, w, l]);
            1
        }
        let import = post as *const () as usize;
        let slots = Slots {
            functions: [who as *const () as _, make as *const () as _, part as *const () as _, &raw const import as _],
            numbers: [0x2d, 0x6b8, 0x6ac, LEFT as u64, 0x5f8],
            parts: 0,
        };
        let mut room = vec![0u64; ROOM / 8];
        let (mut b, memory, functions, own) = slots.code();
        extern "C" {
            fn cc_reacted_test(f: usize, regs: *const u64, out: *mut u64);
        }
        unsafe {
            use windows_sys::Win32::System::Memory::*;
            let p = VirtualAlloc(std::ptr::null(), b.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            let mut put = |o: usize, n: usize| b[o..o + 8].copy_from_slice(&n.to_le_bytes());
            put(memory, room.as_mut_ptr() as usize);
            functions.iter().for_each(|(o, f)| put(*o, *f));
            own.iter().for_each(|(o, f)| put(*o, p as usize + f));
            for (offset, file) in ICONS.into_iter().zip(FILES) {
                put(memory + offset, file.as_ptr() as usize);
            }
            p.copy_from(b.as_ptr(), b.len());

            // Discord's own kinds are left to it.
            let who: extern "C" fn(usize, *const u8) -> usize = std::mem::transmute(p);
            assert_eq!((0..6).map(|k| who(0, &k)).collect::<Vec<_>>(), [100, 101, 102, 103, 104, 105]);
            type Make = extern "C" fn(*mut usize, usize, *const usize, usize, usize) -> *mut usize;
            let ours: Make = std::mem::transmute(who(0, &KIND));
            let theme: Vec<u32> = (0..THEME as u32 / 4).collect();
            let mut has = [0usize; 6];
            has[0] = theme.as_ptr() as usize;
            let draw = |has: &[usize; 6]| {
                let mut out = [1usize; 4];
                assert_eq!(ours(out.as_mut_ptr(), 0, has.as_ptr(), 0, 0), out.as_mut_ptr());
                out
            };
            let poke = |at: usize, b: &[u8]| (room.as_ptr() as *mut u8).add(at).copy_from(b.as_ptr(), b.len());
            // Not wanted, or a chat without emojis.
            has[5] = 1 << 40;
            assert_eq!(draw(&has)[0], 0);
            poke(LOOK, &[1, 0]);
            has[5] = !(0xff << 40);
            assert_eq!(draw(&has)[0], 0);
            assert!(SEEN.lock().unwrap().is_none());

            has[5] = 1 << 40;
            poke(0, &77u32.to_le_bytes());
            let out = draw(&has);
            let plain = Seen { id: ID.into(), label: LABEL.into(), file: FILE.into(), colors: [0x698 / 4, 0x6ac / 4, 0x6b0 / 4], ..Default::default() };
            assert_eq!(SEEN.lock().unwrap().as_ref(), Some(&plain));
            // Clicks, as Discord delivers them; the right one goes no further.
            let table = |p: usize| std::slice::from_raw_parts(p as *const usize, 6);
            assert_eq!([table(out[1])[1], table(out[1])[2], table(out[3])[1], table(out[3])[2]], [8; 4]);
            let mut app = [1u8; 0x600];
            let press: extern "C" fn(usize, usize, usize, usize) = std::mem::transmute(table(out[1])[5]);
            press(out[0] + 16, 0, 0, app.as_mut_ptr() as _);
            assert_eq!(app[0x5f8], 1);
            let press: extern "C" fn(usize, f32, f32, usize, *mut u8) = std::mem::transmute(table(out[3])[5]);
            press(out[2] + 16, 1., 2., 0, app.as_mut_ptr());
            assert!(app[0x5f8] == 0 && app.iter().filter(|b| **b == 0).count() == 1);
            assert_eq!(SEEN.lock().unwrap().as_ref().unwrap().told, [[77, CLICK as usize, 0, 0], [77, CLICK as usize, 1, 0]]);
            // It's used once more each time, and never by nobody.
            assert_eq!([*(out[0] as *const u64), *(out[2] as *const u64)], [(1 << 40) + 1; 2]);
            poke(LOOK, &[1, 1]);
            assert_eq!(draw(&has), out);
            assert_eq!([*(out[0] as *const u64), *(out[2] as *const u64)], [(1 << 40) + 2; 2]);
            assert_eq!(SEEN.lock().unwrap().as_ref().unwrap().colors, [0x698 / 4, 0x2d7d46ff, 0x2d7d46ff]);
            let silent = who(0, &BELL);
            let mut button = [0usize; 4];
            let mut regs = std::array::from_fn::<u64, 17, _>(|i| 222 + i as u64);
            regs[2] = button.as_mut_ptr() as u64;
            regs[7] = has.as_ptr() as u64;
            for enabled in [false, true] {
                poke(LOOK, &[1, 1, 1, enabled as u8]);
                let mut saved = [0u64; 17];
                cc_reacted_test(silent, regs.as_ptr(), saved.as_mut_ptr());
                assert_eq!(saved[0], regs[2]);
                for i in [1, 4, 5, 6, 11, 12, 13, 14, 15, 16] {
                    assert_eq!(regs[i], saved[i])
                }
                assert_eq!(button[3], 0);
                let click: extern "C" fn(usize, usize, usize, usize) = std::mem::transmute(table(button[1])[5]);
                click(button[0] + 16, 0, 0, app.as_mut_ptr() as _);
                let seen = SEEN.lock().unwrap().take().unwrap();
                assert_eq!(seen.told, [[77, CLICK as usize, SILENT_CLICK, 0]]);
                assert_eq!(seen.id, SILENT_ID);
                assert_eq!(seen.label, if enabled { DISABLE } else { ENABLE });
                assert_eq!(seen.file, FILES[1 + enabled as usize]);
                assert_eq!(seen.colors, plain.colors);
            }
            poke(LOOK, &[1, 1, 0, 0]);
            let hidden: Make = std::mem::transmute(silent);
            hidden(button.as_mut_ptr(), 0, has.as_ptr(), 0, 0);
            assert_eq!(button[0], 0);
            assert!(SEEN.lock().unwrap().is_none());
            // Discord's own colours stay.
            assert!(theme.iter().enumerate().all(|(i, c)| *c == i as u32));
        }
    }
    #[test]
    fn the_button_follows_the_settings() {
        let mut s = Settings::default();
        assert_eq!(look(&s, false), [0, 0, 0, 0]);
        s.plugins.translate = true;
        assert_eq!(look(&s, false), [1, 0, 0, 0]);
        s.auto_translate = true;
        assert_eq!(look(&s, false), [1, 1, 0, 0]);
        s.translate_chat_button = false;
        assert_eq!(look(&s, false)[0], 0);
        s.plugins.silent_message_toggle = true;
        assert_eq!(look(&s, true), [0, 1, 1, 1]);
        s.silent_message_button = false;
        assert_eq!(look(&s, false), [0, 1, 0, 0]);
    }
    /// The icon covers what Vencord's does, with every line closed.
    #[test]
    fn icon_is_vencords() {
        assert_eq!(bell(true)["layers"][0]["shapes"].as_array().unwrap().len(), 1);
        assert_eq!(bell(false)["layers"][0]["shapes"][1]["nm"], "Slash");
        assert!(crate::draw::Draw::new(&[]).unwrap().outline(BELL_PATH).is_ok());
        let i = icon();
        let parts = i["layers"][0]["shapes"][0]["it"].as_array().unwrap();
        let lines: Vec<_> = parts.iter().filter(|p| p["ty"] == "sh").map(|p| &p["ks"]["k"]).collect();
        assert_eq!(lines.len(), 3);
        let mut edges = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for l in &lines {
            let n = l["v"].as_array().unwrap().len();
            assert!(n >= 3 && l["c"] == true && ["i", "o"].iter().all(|k| l[k].as_array().unwrap().len() == n));
            for v in l["v"].as_array().unwrap() {
                let (x, y) = (v[0].as_f64().unwrap(), v[1].as_f64().unwrap());
                edges = [edges[0].min(x), edges[1].min(y), edges[2].max(x), edges[3].max(y)]
            }
        }
        assert_eq!(edges.map(|e| e as f32), shapes::TRANSLATE.2);
        // From 7.725 12.525 past 6.775 11.425 to 6.0375 10.3125: two thirds of the way to the point beside it.
        let k = lines[2]["v"].as_array().unwrap().iter().position(|v| v[0] == 7.725).unwrap();
        assert_eq!((&lines[2]["o"][k], &lines[2]["i"][k + 1]), (&json!([-0.633, -0.733]), &json!([0.492, 0.742])));
    }
    /// Needs a real client: `CUTECORD_TEST_EXE=...\Discord.exe cargo test`.
    #[test]
    fn real_client() {
        let Some(p) = std::env::var_os("CUTECORD_TEST_EXE") else { return };
        let pe = Pe::open(std::path::Path::new(&p)).unwrap();
        let x = find(&pe).unwrap();
        // Loaded elsewhere than the file says.
        let (base, at) = (pe.base + 0x1234_0000, pe.base + 0x4000_0000);
        let (b, patches) = x.place(base, at).unwrap();
        assert_eq!(b.len(), x.len());
        for p in &patches {
            assert_eq!(p.old.len(), p.new.len());
            // Addresses in the file are for where it says.
            if p.old.len() != 8 || number(&p.old) < 1 << 32 {
                assert_eq!(pe.bytes(p.rva, p.old.len()).unwrap(), p.old)
            } else {
                assert_eq!(number(&p.old) - base, pe.u64_at(p.rva).unwrap() - pe.base)
            }
        }
        fn number(b: &[u8]) -> usize {
            u64::from_le_bytes(b.try_into().unwrap()) as usize
        }
        let read = |a: usize, n: usize| if a >= at { &b[a - at..][..n] } else { pe.bytes(a - base, n).unwrap() };
        // The files, looked up as Discord does it: all of its own as before, then ours.
        let new = |i: usize| number(&patches.iter().filter(|p| p.new.len() == 8).min_by_key(|p| p.rva.wrapping_sub(i)).unwrap().new);
        let start = patches.iter().filter(|p| p.new.len() == 8).map(|p| p.rva).min().unwrap();
        let [files, n, entries, count, len] = [0, 8, 16, 24, 56].map(|o| number(&patches.iter().find(|p| p.rva == start + o).unwrap().new));
        assert_eq!((new(start), len), (files, u32::MAX as usize));
        let old = |o: usize| pe.u64_at(start + o).unwrap();
        assert_eq!((n, count), (old(8) + FILES.len(), old(24) + FILES.len()));
        let data = old(48) - pe.base + base;
        let mut names = vec![];
        for i in 0..n {
            let f = read(files + i * 24, 24);
            let name = read(number(&f[..8]), number(&f[8..16]));
            let e = read(entries + number(&f[16..]) * 16, 16);
            let part = |i: usize| u32::from_le_bytes(e[i..i + 4].try_into().unwrap()) as usize;
            let (from, to) = (data + part(0), data + part(4));
            if let Some(j) = FILES.iter().position(|f| f.as_bytes() == name) {
                assert_eq!((e[12], part(8)), (0, to - from));
                assert_eq!(serde_json::from_slice::<Value>(read(from, to - from)).unwrap(), drawings()[j]);
            } else {
                assert!(to < at)
            }
            names.push(name);
        }
        assert!(names.is_sorted() && FILES.iter().all(|f| names.contains(&f.as_bytes())) && names.contains(&&b"lottie/icons/Sticker.json"[..]));
        // The list of buttons starts with ours.
        let lead = patches.iter().find(|p| p.old.len() == 4 && pe.bytes(p.rva - 3, 3) == Some(b"\x4c\x8d\x35")).unwrap();
        let list = (base + lead.rva + 4).wrapping_add(int(&lead.new));
        assert!(read(list, 2) == [BELL, KIND] && read(list + 2, 6).iter().all(|k| *k < 6));
        assert_eq!(patches.len(), 9);
    }
}
